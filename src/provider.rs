//! Text-only model transport. It has no filesystem, process, or tool-execution API.
//!
//! Requests stay on the configured origin: redirects and environment proxies are
//! disabled. Credentials are headers, never URL parameters or diagnostic text.
use anyhow::{anyhow, bail, ensure, Result};
use reqwest::{header::HeaderValue, redirect::Policy, Client, StatusCode};
use serde_json::{json, Value};
use std::{
    future::Future,
    net::IpAddr,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use url::Url;
use zeroize::Zeroizing;

const MAX_INPUT: usize = 256 * 1024;
const MAX_OUTPUT: usize = 128 * 1024;
const MAX_BODY: usize = 2 * 1024 * 1024;
const MAX_EVENT: usize = 256 * 1024;
const OUTPUT_TOKENS: u32 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Protocol {
    Chat,
    Responses,
    Messages,
}

impl Protocol {
    fn parse(value: &str) -> Result<Self> {
        match value {
            "chat" => Ok(Self::Chat),
            "responses" => Ok(Self::Responses),
            "messages" => Ok(Self::Messages),
            _ => bail!("请选择 Chat Completions、Responses 或 Anthropic Messages 协议。"),
        }
    }
    fn suffix(self) -> &'static str {
        match self {
            Self::Chat => "/chat/completions",
            Self::Responses => "/responses",
            Self::Messages => "/messages",
        }
    }
}

/// Accept an API base or the exact endpoint; do not silently change protocols.
pub fn endpoint(protocol: &str, base: &str) -> Result<String> {
    let protocol = Protocol::parse(protocol)?;
    let base = base.trim();
    ensure!(
        !base.is_empty() && base.len() <= 2048 && !base.chars().any(char::is_control),
        "API 地址为空或格式无效。地址中不要填写密钥。"
    );
    let mut url =
        Url::parse(base).map_err(|_| anyhow!("API 地址格式无效，请填写完整的 https:// 地址。"))?;
    ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "API 地址不能包含账号、密码、查询参数或片段。密钥请填写在独立字段。"
    );
    let host = url
        .host_str()
        .ok_or_else(|| anyhow!("API 地址缺少主机名。"))?;
    let local = host.eq_ignore_ascii_case("localhost")
        || host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    ensure!(
        url.scheme() == "https" || (url.scheme() == "http" && local),
        "中转站必须使用 HTTPS；只有本机回环地址允许 HTTP。"
    );
    ensure!(url.port() != Some(0), "API 端口不能为 0。");
    let path = url.path().trim_end_matches('/');
    let suffix = protocol.suffix();
    let normalized = if path.ends_with(suffix) {
        path.to_owned()
    } else {
        ensure!(
            !["/chat/completions", "/responses", "/messages"]
                .iter()
                .any(|other| path.ends_with(other)),
            "地址中的接口路径与所选协议不一致，请修改地址或协议。"
        );
        let prefix = if path.is_empty() {
            if host.eq_ignore_ascii_case("api.deepseek.com") {
                ""
            } else {
                "/v1"
            }
        } else {
            path
        };
        format!("{prefix}{suffix}")
    };
    url.set_path(&normalized);
    Ok(url.into())
}

fn payload(protocol: Protocol, model: &str, system: &str, messages: &[Value]) -> Result<Value> {
    ensure!(
        !model.trim().is_empty() && model.len() <= 256 && !model.chars().any(char::is_control),
        "请填写有效的模型 ID。"
    );
    ensure!(
        !messages.is_empty() && messages.len() <= 80 && system.len() <= 64 * 1024,
        "对话过长，请新建一个会话。"
    );
    let mut size = system.len();
    let mut clean = Vec::with_capacity(messages.len());
    for message in messages {
        let role = message["role"].as_str().unwrap_or("");
        let content = message["content"]
            .as_str()
            .ok_or_else(|| anyhow!("聊天消息必须是纯文本。"))?;
        ensure!(
            matches!(role, "user" | "assistant") && content.len() <= 64 * 1024,
            "聊天消息类型无效或单条消息过长。"
        );
        size = size
            .checked_add(content.len())
            .ok_or_else(|| anyhow!("对话过长。"))?;
        ensure!(size <= MAX_INPUT, "对话超过大小限制，请新建会话。");
        clean.push(json!({"role":role, "content":content}));
    }
    Ok(match protocol {
        Protocol::Chat => {
            clean.insert(0, json!({"role":"system", "content":system}));
            json!({"model":model, "messages":clean, "stream":true, "max_tokens":OUTPUT_TOKENS, "store":false})
        }
        Protocol::Responses => {
            json!({"model":model, "instructions":system, "input":clean, "stream":true, "max_output_tokens":OUTPUT_TOKENS, "store":false})
        }
        Protocol::Messages => {
            json!({"model":model, "system":system, "messages":clean, "stream":true, "max_tokens":OUTPUT_TOKENS})
        }
    })
}

#[derive(Clone, Copy)]
struct Limits {
    connect: Duration,
    idle: Duration,
    total: Duration,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(15),
            idle: Duration::from_secs(45),
            total: Duration::from_secs(180),
        }
    }
}

async fn cancellable<T: Future>(future: T, cancel: &AtomicBool) -> Result<T::Output> {
    tokio::pin!(future);
    loop {
        ensure!(!cancel.load(Ordering::Acquire), "已停止生成。");
        tokio::select! {
            result = &mut future => return Ok(result),
            _ = tokio::time::sleep(Duration::from_millis(75)) => {}
        }
    }
}

/// No raw API failure body is surfaced: gateways sometimes echo their headers.
fn http_error(status: StatusCode) -> anyhow::Error {
    let detail = match status.as_u16() {
        301..=399 => "接口返回了重定向；为保护密钥没有继续跟随，请填写最终 API 地址。",
        400 | 422 => "请求参数不被接口接受，请核对协议和模型 ID。",
        401 | 403 => "鉴权未通过，请检查此站点的 API Key 和模型权限。",
        404 => "接口或模型不存在，请检查 API 地址、协议和模型 ID。",
        408 | 504 => "模型服务请求超时，请稍后重试。",
        413 => "模型服务拒绝了过大的请求，请缩短对话。",
        429 => "模型服务限流或额度不足，请检查账户后重试。",
        500..=599 => "模型服务暂时不可用，请稍后重试。",
        _ => "模型接口未接受请求，请核对接入配置。",
    };
    anyhow!("HTTP {}：{detail}", status.as_u16())
}

/// Streaming secret filtering retains only a suffix that could start the key.
/// Even a credential echoed across two network chunks is not sent to the UI.
struct Output<'a, F: Fn(&str)> {
    secret: &'a str,
    emit: F,
    answer: String,
    pending: String,
    raw_size: usize,
}
impl<'a, F: Fn(&str)> Output<'a, F> {
    fn new(secret: &'a str, emit: F) -> Self {
        Self {
            secret,
            emit,
            answer: String::new(),
            pending: String::new(),
            raw_size: 0,
        }
    }
    fn push(&mut self, text: &str) -> Result<()> {
        self.raw_size = self
            .raw_size
            .checked_add(text.len())
            .ok_or_else(|| anyhow!("模型输出超出限制。"))?;
        ensure!(
            self.raw_size <= MAX_OUTPUT,
            "模型输出超出限制，已停止接收。"
        );
        self.pending.push_str(text);
        if !self.secret.is_empty() {
            self.pending = self.pending.replace(self.secret, "[已隐藏密钥]");
        }
        let keep = (1..self.secret.len().min(self.pending.len() + 1))
            .rev()
            .find(|&n| self.secret.is_char_boundary(n) && self.pending.ends_with(&self.secret[..n]))
            .unwrap_or(0);
        let safe = self.pending.len() - keep;
        if safe > 0 {
            let text = self.pending[..safe].to_owned();
            (self.emit)(&text);
            self.answer.push_str(&text);
            self.pending.drain(..safe);
        }
        Ok(())
    }
    fn finish(mut self) -> Result<String> {
        if !self.pending.is_empty() {
            (self.emit)(&self.pending);
            self.answer.push_str(&self.pending);
        }
        ensure!(
            !self.answer.trim().is_empty(),
            "模型没有返回可显示的文字，请核对模型类型。"
        );
        Ok(self.answer)
    }
}

fn content_text(value: &Value) -> String {
    if let Some(s) = value.as_str() {
        return s.into();
    }
    value
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .filter_map(|part| match part["type"].as_str() {
                    Some("text" | "output_text") => part["text"].as_str(),
                    Some("refusal") => part["refusal"].as_str(),
                    _ => None,
                })
                .collect::<String>()
        })
        .unwrap_or_default()
}

fn has_tool_calls(message: &Value) -> bool {
    ["tool_calls", "function_call"].iter().any(|name| {
        message.get(*name).is_some_and(|v| match v {
            Value::Null => false,
            Value::Array(items) => !items.is_empty(),
            _ => true,
        })
    })
}

fn whole_text(protocol: Protocol, v: &Value) -> Result<String> {
    ensure!(
        v.get("error").is_none() || v["error"].is_null(),
        "模型服务返回错误，未执行任何操作。"
    );
    let result = match protocol {
        Protocol::Chat => {
            let choice = &v["choices"][0];
            check_finish(choice["finish_reason"].as_str())?;
            ensure!(
                !has_tool_calls(&choice["message"]),
                "模型返回了未支持的工具调用，未执行任何操作。"
            );
            content_text(&choice["message"]["content"])
        }
        Protocol::Messages => {
            check_finish(v["stop_reason"].as_str())?;
            ensure!(
                !v["content"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|b| b["type"] == "tool_use")),
                "模型返回了未支持的工具调用，未执行任何操作。"
            );
            content_text(&v["content"])
        }
        Protocol::Responses => {
            ensure!(
                !matches!(
                    v["status"].as_str(),
                    Some("failed" | "incomplete" | "cancelled")
                ),
                "模型未能完整生成回答，请重试。"
            );
            ensure!(
                !v["output"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|b| b["type"] == "function_call")),
                "模型返回了未支持的工具调用，未执行任何操作。"
            );
            if let Some(text) = v["output_text"].as_str() {
                text.into()
            } else {
                v["output"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|item| content_text(&item["content"]))
                            .collect::<String>()
                    })
                    .unwrap_or_default()
            }
        }
    };
    Ok(result)
}

fn check_finish(reason: Option<&str>) -> Result<()> {
    match reason {
        Some("length" | "max_tokens") => bail!("回答达到模型长度限制，当前内容可能不完整。"),
        Some("tool_calls" | "function_call" | "tool_use") => {
            bail!("模型返回了未支持的工具调用，未执行任何操作。")
        }
        Some("content_filter") => bail!("模型服务过滤了回答。"),
        _ => Ok(()),
    }
}

struct Sse {
    line: Vec<u8>,
    data: String,
    event: String,
    first_line: bool,
    done: bool,
}
impl Sse {
    fn new() -> Self {
        Self {
            line: Vec::new(),
            data: String::new(),
            event: String::new(),
            first_line: true,
            done: false,
        }
    }
    fn feed<F: Fn(&str)>(
        &mut self,
        bytes: &[u8],
        protocol: Protocol,
        out: &mut Output<'_, F>,
    ) -> Result<()> {
        for &byte in bytes {
            if byte == b'\n' {
                self.flush_line(protocol, out)?;
            } else {
                ensure!(self.line.len() < MAX_EVENT, "模型事件超出大小限制。");
                self.line.push(byte);
            }
        }
        Ok(())
    }
    fn flush_line<F: Fn(&str)>(
        &mut self,
        protocol: Protocol,
        out: &mut Output<'_, F>,
    ) -> Result<()> {
        let line = std::mem::take(&mut self.line);
        let mut text = std::str::from_utf8(&line)
            .map_err(|_| anyhow!("模型流不是有效 UTF-8 文本。"))?
            .trim_end_matches('\r');
        if self.first_line {
            text = text.trim_start_matches('\u{feff}');
            self.first_line = false;
        }
        if text.is_empty() {
            return self.event(protocol, out);
        }
        if let Some(data) = text.strip_prefix("data:") {
            if !self.data.is_empty() {
                self.data.push('\n');
            }
            self.data.push_str(data.strip_prefix(' ').unwrap_or(data));
            ensure!(self.data.len() <= MAX_EVENT, "模型事件超出大小限制。");
        } else if let Some(event) = text.strip_prefix("event:") {
            self.event = event.trim().to_owned();
        }
        Ok(())
    }
    fn event<F: Fn(&str)>(&mut self, protocol: Protocol, out: &mut Output<'_, F>) -> Result<()> {
        let data = std::mem::take(&mut self.data);
        let event = std::mem::take(&mut self.event);
        if data.is_empty() {
            return Ok(());
        }
        if data.trim() == "[DONE]" {
            self.done = true;
            return Ok(());
        }
        let v: Value =
            serde_json::from_str(&data).map_err(|_| anyhow!("模型返回了无效的流式事件。"))?;
        ensure!(
            !matches!(
                v["type"].as_str(),
                Some("error" | "response.failed" | "response.incomplete" | "response.error")
            ) && event != "error"
                && (v.get("error").is_none() || v["error"].is_null()),
            "模型服务中断了回答，请重试。未执行任何操作。"
        );
        match protocol {
            Protocol::Chat => {
                if let Some(choice) = v["choices"].as_array().and_then(|a| a.first()) {
                    ensure!(
                        !has_tool_calls(&choice["delta"]),
                        "模型返回了未支持的工具调用，未执行任何操作。"
                    );
                    out.push(&content_text(&choice["delta"]["content"]))?;
                    if let Some(reason) = choice["finish_reason"].as_str() {
                        check_finish(Some(reason))?;
                        self.done = true;
                    }
                }
            }
            Protocol::Messages => match v["type"].as_str().unwrap_or(&event) {
                "content_block_start" => {
                    ensure!(
                        v["content_block"]["type"] != "tool_use",
                        "模型返回了未支持的工具调用，未执行任何操作。"
                    );
                    if v["content_block"]["type"] == "text" {
                        out.push(v["content_block"]["text"].as_str().unwrap_or(""))?;
                    }
                }
                "content_block_delta" if v["delta"]["type"] == "text_delta" => {
                    out.push(v["delta"]["text"].as_str().unwrap_or(""))?
                }
                "message_delta" => check_finish(v["delta"]["stop_reason"].as_str())?,
                "message_stop" => self.done = true,
                _ => {}
            },
            Protocol::Responses => match v["type"].as_str().unwrap_or(&event) {
                "response.output_text.delta" | "response.refusal.delta" => {
                    out.push(v["delta"].as_str().unwrap_or(""))?
                }
                "response.output_item.added" if v["item"]["type"] == "function_call" => {
                    bail!("模型返回了未支持的工具调用，未执行任何操作。")
                }
                "response.completed" => {
                    if out.raw_size == 0 {
                        out.push(&whole_text(protocol, &v["response"])?)?;
                    }
                    self.done = true;
                }
                _ => {}
            },
        }
        Ok(())
    }
    fn finish<F: Fn(&str)>(&mut self, protocol: Protocol, out: &mut Output<'_, F>) -> Result<()> {
        if !self.line.is_empty() {
            self.flush_line(protocol, out)?;
        }
        if !self.data.is_empty() {
            self.event(protocol, out)?;
        }
        ensure!(self.done, "模型连接提前结束，当前回答可能不完整，请重试。");
        Ok(())
    }
}

fn looks_like_sse(bytes: &[u8]) -> bool {
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let first = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let bytes = &bytes[first..];
    bytes.starts_with(b"data:") || bytes.starts_with(b"event:") || bytes.starts_with(b":")
}

async fn exchange<F: Fn(&str)>(
    protocol: Protocol,
    address: String,
    body: Value,
    key: &str,
    cancel: &AtomicBool,
    emit: F,
    limits: Limits,
) -> Result<String> {
    let client = Client::builder()
        .redirect(Policy::none())
        .no_proxy()
        .connect_timeout(limits.connect)
        .build()
        .map_err(|_| anyhow!("无法初始化安全网络连接。"))?;
    let mut request = client
        .post(address)
        .header("accept", "text/event-stream")
        .header("content-type", "application/json")
        .json(&body);
    let header_text = Zeroizing::new(if protocol == Protocol::Messages {
        key.to_owned()
    } else {
        format!("Bearer {key}")
    });
    let mut credential =
        HeaderValue::from_str(&header_text).map_err(|_| anyhow!("API Key 格式无效。"))?;
    credential.set_sensitive(true);
    if protocol == Protocol::Messages {
        request = request
            .header("x-api-key", credential)
            .header("anthropic-version", "2023-06-01");
    } else {
        request = request.header("authorization", credential);
    }
    let mut response = cancellable(request.send(), cancel)
        .await?
        .map_err(|_| anyhow!("连接模型接口失败，请检查地址、网络和证书。"))?;
    if !response.status().is_success() {
        return Err(http_error(response.status()));
    }
    ensure!(
        response.content_length().unwrap_or(0) <= MAX_BODY as u64,
        "模型响应超过大小限制。"
    );
    let mut stream_mode = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.to_ascii_lowercase().contains("text/event-stream"));
    let mut pending = Vec::new();
    let mut total = 0usize;
    let mut parser = Sse::new();
    let mut output = Output::new(key, emit);
    loop {
        let part = cancellable(tokio::time::timeout(limits.idle, response.chunk()), cancel)
            .await?
            .map_err(|_| anyhow!("模型长时间没有响应，已停止接收。"))?
            .map_err(|_| anyhow!("模型连接中断，当前回答可能不完整。"))?;
        let Some(bytes) = part else {
            break;
        };
        total = total
            .checked_add(bytes.len())
            .ok_or_else(|| anyhow!("模型响应超过大小限制。"))?;
        ensure!(total <= MAX_BODY, "模型响应超过大小限制。");
        if stream_mode {
            parser.feed(&bytes, protocol, &mut output)?;
        } else {
            pending.extend_from_slice(&bytes);
            if looks_like_sse(&pending) {
                stream_mode = true;
                parser.feed(&pending, protocol, &mut output)?;
                pending.clear();
            }
        }
        if parser.done {
            break;
        }
    }
    if stream_mode {
        parser.finish(protocol, &mut output)?;
    } else {
        let v = serde_json::from_slice(&pending)
            .map_err(|_| anyhow!("模型接口没有返回有效 JSON，请检查协议。"))?;
        output.push(&whole_text(protocol, &v)?)?;
    }
    ensure!(!cancel.load(Ordering::Acquire), "已停止生成。");
    output.finish()
}

/// Call on a worker thread, not from inside an existing Tokio runtime.
/// Emits only text. Actions described by the model remain untrusted text.
pub fn stream(
    protocol: &str,
    base: &str,
    model: &str,
    key: &str,
    system: &str,
    messages: &[Value],
    cancel: Arc<AtomicBool>,
    emit: impl Fn(&str),
) -> Result<String> {
    stream_with_limits(
        protocol,
        base,
        model,
        key,
        system,
        messages,
        cancel,
        emit,
        Limits::default(),
    )
}
fn stream_with_limits(
    protocol: &str,
    base: &str,
    model: &str,
    key: &str,
    system: &str,
    messages: &[Value],
    cancel: Arc<AtomicBool>,
    emit: impl Fn(&str),
    limits: Limits,
) -> Result<String> {
    ensure!(!cancel.load(Ordering::Acquire), "已停止生成。");
    ensure!(
        !key.is_empty() && key.len() <= 4096 && key.bytes().all(|b| b.is_ascii_graphic()),
        "请填写有效的 API Key。"
    );
    ensure!(
        tokio::runtime::Handle::try_current().is_err(),
        "模型请求需要在独立后台线程执行。"
    );
    let address = endpoint(protocol, base)?;
    let protocol = Protocol::parse(protocol)?;
    let body = payload(protocol, model, system, messages)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| anyhow!("无法启动模型请求线程。"))?;
    runtime.block_on(async {
        cancellable(
            tokio::time::timeout(
                limits.total,
                exchange(protocol, address, body, key, &cancel, emit, limits),
            ),
            &cancel,
        )
        .await?
        .map_err(|_| anyhow!("模型请求超过总时限，请稍后重试。"))?
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        sync::Mutex,
        thread,
    };

    #[test]
    fn provider_endpoints_are_normalized_and_isolated() {
        for (protocol, base, expected) in [
            (
                "chat",
                "https://api.openai.com",
                "https://api.openai.com/v1/chat/completions",
            ),
            (
                "messages",
                "https://api.anthropic.com/",
                "https://api.anthropic.com/v1/messages",
            ),
            (
                "chat",
                "https://api.deepseek.com",
                "https://api.deepseek.com/chat/completions",
            ),
            (
                "chat",
                "https://ark.cn-beijing.volces.com/api/v3/",
                "https://ark.cn-beijing.volces.com/api/v3/chat/completions",
            ),
            (
                "responses",
                "https://relay.example/v1",
                "https://relay.example/v1/responses",
            ),
            (
                "messages",
                "https://relay.example/proxy/v1/messages/",
                "https://relay.example/proxy/v1/messages",
            ),
            (
                "chat",
                "http://127.0.0.1:9123",
                "http://127.0.0.1:9123/v1/chat/completions",
            ),
            (
                "responses",
                "http://[::1]:9123/v1",
                "http://[::1]:9123/v1/responses",
            ),
        ] {
            assert_eq!(endpoint(protocol, base).unwrap(), expected);
        }
        for base in [
            "https://name:secret@example.com/v1",
            "https://example.com/v1?key=x",
            "https://example.com/#x",
            "file:///tmp/key",
            "http://example.com/v1",
            "http://127.0.0.1.example.com",
            "https://example.com:0",
            "https://example.com/v1/responses",
        ] {
            assert!(endpoint("chat", base).is_err(), "{base}");
        }
        assert!(endpoint("unsupported", "https://example.com").is_err());
    }

    #[test]
    fn payloads_have_only_text_no_tools_and_bounded_tokens() {
        let messages = vec![json!({"role":"user","content":"hello","tool_calls":"ignored"})];
        for p in [Protocol::Chat, Protocol::Responses, Protocol::Messages] {
            let value = payload(p, "model", "system", &messages).unwrap();
            assert_eq!(value["stream"], true);
            assert!(value.get("tools").is_none());
            assert!(!value.to_string().contains("tool_calls"));
        }
        assert!(payload(
            Protocol::Chat,
            "m",
            "s",
            &[json!({"role":"system","content":"bad"})]
        )
        .is_err());
        assert!(payload(
            Protocol::Chat,
            "m",
            "s",
            &[json!({"role":"user","content":"x".repeat(MAX_INPUT)})]
        )
        .is_err());
    }

    #[test]
    fn parser_survives_utf8_fragmentation_and_redacts_split_keys() {
        let got = Mutex::new(String::new());
        let mut out = Output::new("secret-key", |s| got.lock().unwrap().push_str(s));
        let mut parser = Sse::new();
        let chunks = "data: {\"choices\":[{\"delta\":{\"content\":\"你好 sec\"}}]}\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"ret-key。\"}}]}\n\ndata: [DONE]\n\n";
        for byte in chunks.as_bytes() {
            parser.feed(&[*byte], Protocol::Chat, &mut out).unwrap();
        }
        parser.finish(Protocol::Chat, &mut out).unwrap();
        let result = out.finish().unwrap();
        assert_eq!(result, "你好 [已隐藏密钥]。");
        assert_eq!(*got.lock().unwrap(), result);
    }

    fn read_request(stream: &mut TcpStream) -> (String, Value) {
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut data = Vec::new();
        let mut buffer = [0; 1024];
        let end = loop {
            let n = stream.read(&mut buffer).unwrap();
            assert!(n > 0);
            data.extend_from_slice(&buffer[..n]);
            if let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                break at + 4;
            }
        };
        let headers = String::from_utf8(data[..end].to_vec()).unwrap();
        let length = headers
            .lines()
            .find_map(|s| {
                s.to_ascii_lowercase()
                    .strip_prefix("content-length:")
                    .map(|v| v.trim().parse::<usize>().unwrap())
            })
            .unwrap();
        while data.len() - end < length {
            let n = stream.read(&mut buffer).unwrap();
            assert!(n > 0);
            data.extend_from_slice(&buffer[..n]);
        }
        (
            headers,
            serde_json::from_slice(&data[end..end + length]).unwrap(),
        )
    }

    pub(crate) fn server(
        status: &str,
        content_type: &str,
        chunks: Vec<Vec<u8>>,
        wait: Duration,
    ) -> (String, thread::JoinHandle<(String, Value)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let header=format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",chunks.iter().map(Vec::len).sum::<usize>());
        let worker = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let request = read_request(&mut socket);
            let _ = socket.write_all(header.as_bytes());
            for chunk in chunks {
                thread::sleep(wait);
                if socket.write_all(&chunk).is_err() {
                    break;
                }
                let _ = socket.flush();
            }
            request
        });
        (url, worker)
    }
    fn request(protocol: &str, url: &str, emit: impl Fn(&str)) -> Result<String> {
        stream(
            protocol,
            url,
            "test-model",
            "TEST-KEY",
            "bounded system",
            &[json!({"role":"user","content":"hello"})],
            Arc::new(AtomicBool::new(false)),
            emit,
        )
    }

    #[test]
    fn all_three_protocols_stream_with_correct_headers() {
        for (protocol,wire,text) in [
            ("chat","data: {\"choices\":[{\"delta\":{\"content\":\"chat response\"}}]}\n\ndata: [DONE]\n\n","chat response"),
            ("responses","event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"response text\"}\n\nevent: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\"}}\n\n","response text"),
            ("messages","event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Claude text\"}}\n\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n","Claude text"),
        ] {
            let (url,worker)=server("200 OK","text/event-stream",wire.as_bytes().chunks(3).map(|b|b.to_vec()).collect(),Duration::ZERO);
            let shown=Mutex::new(String::new());
            assert_eq!(request(protocol,&url,|s|shown.lock().unwrap().push_str(s)).unwrap(),text);
            assert_eq!(*shown.lock().unwrap(),text);
            let (header,body)=worker.join().unwrap();
            assert_eq!(body["model"],"test-model");
            assert_eq!(body["stream"],true);
            let header=header.to_ascii_lowercase();
            if protocol=="messages" { assert!(header.contains("x-api-key: test-key"));assert!(header.contains("anthropic-version: 2023-06-01"));assert!(!header.contains("authorization:")); }
            else { assert!(header.contains("authorization: bearer test-key"));assert!(!header.contains("x-api-key:")); }
        }
    }

    #[test]
    fn compatible_gateways_may_return_json_or_mistyped_sse() {
        for (protocol, body) in [
            (
                "chat",
                json!({"choices":[{"message":{"content":"answer"},"finish_reason":"stop"}]}),
            ),
            (
                "responses",
                json!({"status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"answer"}]}]}),
            ),
            (
                "messages",
                json!({"content":[{"type":"text","text":"answer"}],"stop_reason":"end_turn"}),
            ),
        ] {
            let (url, worker) = server(
                "200 OK",
                "application/json",
                vec![serde_json::to_vec(&body).unwrap()],
                Duration::ZERO,
            );
            assert_eq!(request(protocol, &url, |_| {}).unwrap(), "answer");
            worker.join().unwrap();
        }
        let (url, worker) = server(
            "200 OK",
            "application/json",
            vec![
                b"data: {\"choices\":[{\"delta\":{\"content\":\"yes\"}}]}\n\ndata: [DONE]\n\n"
                    .to_vec(),
            ],
            Duration::ZERO,
        );
        assert_eq!(request("chat", &url, |_| {}).unwrap(), "yes");
        worker.join().unwrap();
    }

    #[test]
    fn failures_do_not_leak_response_body_or_follow_redirects() {
        for status in [
            "401 Unauthorized",
            "429 Too Many Requests",
            "302 Found",
            "503 Unavailable",
        ] {
            let (url, worker) = server(
                status,
                "application/json",
                vec![b"{\"error\":\"TEST-KEY password secret server detail\"}".to_vec()],
                Duration::ZERO,
            );
            let error = request("chat", &url, |_| panic!("error body was rendered"))
                .unwrap_err()
                .to_string();
            assert!(
                !error.contains("TEST-KEY")
                    && !error.contains("password")
                    && !error.contains("server detail")
            );
            worker.join().unwrap();
        }
        let (url, worker) = server(
            "200 OK",
            "text/event-stream",
            vec![b"data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n".to_vec()],
            Duration::ZERO,
        );
        assert!(request("chat", &url, |_| {})
            .unwrap_err()
            .to_string()
            .contains("不完整"));
        worker.join().unwrap();
        let (url, worker) = server(
            "200 OK",
            "text/event-stream",
            vec![b"data: {\"type\":\"error\",\"error\":{\"message\":\"TEST-KEY\"}}\n\n".to_vec()],
            Duration::ZERO,
        );
        assert!(
            !request("messages", &url, |_| panic!("error body was rendered"))
                .unwrap_err()
                .to_string()
                .contains("TEST-KEY")
        );
        worker.join().unwrap();
    }

    #[test]
    fn cancellation_and_idle_timeout_interrupt_blocked_reads() {
        let (url, worker) = server(
            "200 OK",
            "text/event-stream",
            vec![b"data: [DONE]\n\n".to_vec()],
            Duration::from_millis(450),
        );
        let flag = Arc::new(AtomicBool::new(false));
        let f = flag.clone();
        let stopper = thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            f.store(true, Ordering::Release);
        });
        let error = stream(
            "chat",
            &url,
            "model",
            "KEY",
            "system",
            &[json!({"role":"user","content":"hello"})],
            flag,
            |_| {},
        )
        .unwrap_err();
        assert!(error.to_string().contains("停止"));
        stopper.join().unwrap();
        worker.join().unwrap();
        let (url, worker) = server(
            "200 OK",
            "text/event-stream",
            vec![b"data: [DONE]\n\n".to_vec()],
            Duration::from_millis(450),
        );
        let error = stream_with_limits(
            "chat",
            &url,
            "model",
            "KEY",
            "system",
            &[json!({"role":"user","content":"hello"})],
            Arc::new(AtomicBool::new(false)),
            |_| {},
            Limits {
                connect: Duration::from_secs(2),
                idle: Duration::from_millis(80),
                total: Duration::from_secs(2),
            },
        )
        .unwrap_err();
        assert!(error.to_string().contains("没有响应"));
        worker.join().unwrap();
    }

    #[test]
    fn unsupported_tools_and_truncation_are_errors() {
        for v in [
            json!({"choices":[{"message":{"content":"partial"},"finish_reason":"length"}]}),
            json!({"choices":[{"message":{"tool_calls":[]},"finish_reason":"tool_calls"}]}),
        ] {
            assert!(whole_text(Protocol::Chat, &v).is_err());
        }
        assert!(whole_text(Protocol::Responses, &json!({"status":"incomplete"})).is_err());
        let mut parser = Sse::new();
        let mut output = Output::new("KEY", |_| {});
        assert!(parser
            .feed(&vec![b'x'; MAX_EVENT + 1], Protocol::Chat, &mut output)
            .is_err());
        let mut output = Output::new("KEY", |_| {});
        assert!(output.push(&"x".repeat(MAX_OUTPUT + 1)).is_err());
    }
}
