//! Local, current-user storage for the assistant. No API secret reaches WebView.
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use zeroize::{Zeroize, Zeroizing};

static STORE_LOCK: Mutex<()> = Mutex::new(());
const MAGIC: &[u8] = b"VCVAULT1\0";
const PROFILE_MAX: usize = 96 * 1024;
const HISTORY_MAX: usize = 512 * 1024;
const CIPHER_OVERHEAD: usize = 64 * 1024;
const MAX_MESSAGES: usize = 100;
const MAX_CONTENT: usize = 32 * 1024;
const MAX_SESSIONS: usize = 30;

#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    pub provider: String,
    pub protocol: String,
    pub base: String,
    pub model: String,
    pub key: String,
}
impl Drop for Profile {
    fn drop(&mut self) {
        self.key.zeroize();
    }
}

#[derive(Serialize, Deserialize)]
struct ProfileRecord {
    version: u32,
    profile: Profile,
}
#[derive(Serialize, Deserialize)]
struct Session {
    version: u32,
    scope: String,
    id: String,
    updated: u64,
    messages: Vec<Value>,
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        text.push(DIGITS[(byte >> 4) as usize] as char);
        text.push(DIGITS[(byte & 15) as usize] as char);
    }
    text
}
fn hex_id(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("系统时间早于历史记录的起点")?
        .as_millis()
        .try_into()
        .context("系统时间超出范围")?)
}
#[cfg(windows)]
fn reparse(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x400 != 0
}
#[cfg(not(windows))]
fn reparse(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}
fn directory(path: &Path, create: bool) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) => {
            ensure!(
                m.is_dir() && !reparse(&m),
                "助手存储目录不是普通目录，请检查本地数据目录"
            );
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !create => Ok(false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            match fs::create_dir(path) {
                Ok(()) => (),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(e) => return Err(e).context("创建助手存储目录失败"),
            }
            directory(path, false)
        }
        Err(e) => Err(e).context("读取助手存储目录失败"),
    }
}
fn root(base: &Path, create: bool) -> Result<Option<PathBuf>> {
    if !directory(base, false)? {
        if !create {
            return Ok(None);
        }
        fs::create_dir_all(base).context("创建本地应用数据目录失败")?;
        directory(base, false)?;
    }
    let path = base.join("Assistant");
    Ok(directory(&path, create)?.then_some(path))
}
fn history_dir(base: &Path, scope: &str, create: bool) -> Result<Option<PathBuf>> {
    ensure!(hex_id(scope, 64), "无效的会话范围");
    let Some(root) = root(base, create)? else {
        return Ok(None);
    };
    let history = root.join("history");
    if !directory(&history, create)? {
        return Ok(None);
    }
    let folder = history.join(scope);
    Ok(directory(&folder, create)?.then_some(folder))
}
fn ordinary_file(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(m) => {
            ensure!(
                m.is_file() && !reparse(&m),
                "助手数据文件不是普通文件，请检查本地数据目录"
            );
            Ok(Some(m))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).context("读取助手数据文件失败"),
    }
}

#[cfg(windows)]
pub(crate) fn protect(input: &[u8], purpose: &[u8], decrypt: bool) -> Result<Zeroizing<Vec<u8>>> {
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::{LocalFree, HLOCAL},
            Security::Cryptography::{
                CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
            },
        },
    };
    ensure!(input.len() <= u32::MAX as usize, "助手数据过大");
    ensure!(purpose.len() <= u32::MAX as usize, "助手数据范围过大");
    let source = CRYPT_INTEGER_BLOB {
        cbData: input.len() as u32,
        pbData: input.as_ptr() as *mut u8,
    };
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: purpose.len() as u32,
        pbData: purpose.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        let outcome = if decrypt {
            CryptUnprotectData(
                &source,
                None,
                Some(&entropy),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptProtectData(
                &source,
                PCWSTR::null(),
                Some(&entropy),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if outcome.is_err() {
            // DPAPI errors may describe the account environment, not the secret.
            // Present one stable recovery message rather than echoing API input.
            bail!(if decrypt {
                "无法解密本地助手数据；请使用保存它的 Windows 账户，或清除后重新配置"
            } else {
                "Windows 无法保护本地助手数据，请检查当前账户状态"
            });
        }
        if output.pbData.is_null() {
            bail!("Windows 返回了无效的助手加密数据");
        }
        let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let copy = Zeroizing::new(bytes.to_vec());
        // Clear the DPAPI-allocated plaintext before releasing it.
        bytes.zeroize();
        let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
        Ok(copy)
    }
}
#[cfg(not(windows))]
pub(crate) fn protect(
    _input: &[u8],
    _purpose: &[u8],
    _decrypt: bool,
) -> Result<Zeroizing<Vec<u8>>> {
    bail!("助手的本地安全存储需要 Windows DPAPI")
}

fn read_encrypted(
    path: &Path,
    purpose: &[u8],
    maximum: usize,
) -> Result<Option<Zeroizing<Vec<u8>>>> {
    let Some(meta) = ordinary_file(path)? else {
        return Ok(None);
    };
    ensure!(
        meta.len() <= (maximum + CIPHER_OVERHEAD) as u64,
        "助手数据文件过大，已停止读取"
    );
    let mut encrypted = Vec::with_capacity(meta.len() as usize);
    let mut open = OpenOptions::new();
    open.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        open.custom_flags(0x0020_0000); // Open the reparse point, never its target.
    }
    let file = open.open(path).context("打开助手数据文件失败")?;
    ensure!(
        file.metadata()?.is_file() && !reparse(&file.metadata()?),
        "助手数据路径被替换，已停止读取"
    );
    file.take((maximum + CIPHER_OVERHEAD + 1) as u64)
        .read_to_end(&mut encrypted)?;
    ensure!(
        encrypted.len() <= maximum + CIPHER_OVERHEAD && encrypted.starts_with(MAGIC),
        "助手数据文件格式无效"
    );
    let plain = protect(&encrypted[MAGIC.len()..], purpose, true)?;
    ensure!(plain.len() <= maximum, "解密后的助手数据过大");
    Ok(Some(plain))
}
fn write_encrypted(path: &Path, purpose: &[u8], plain: &[u8], maximum: usize) -> Result<()> {
    ensure!(plain.len() <= maximum, "助手数据过大，尚未保存");
    // This also stops replacement of a directory or link with a credential file.
    ordinary_file(path)?;
    let encrypted = protect(plain, purpose, false)?;
    let parent = path.parent().context("无效的助手数据目录")?;
    let mut file = tempfile::NamedTempFile::new_in(parent).context("创建助手临时文件失败")?;
    file.write_all(MAGIC)?;
    file.write_all(&encrypted)?;
    file.as_file().sync_all()?;
    file.persist(path)
        .map_err(|e| e.error)
        .context("保存助手数据失败")?;
    Ok(())
}
fn validate_profile(profile: &Profile) -> Result<()> {
    for (text, max) in [
        (&profile.provider, 64),
        (&profile.protocol, 32),
        (&profile.base, 4096),
        (&profile.model, 256),
        (&profile.key, 16 * 1024),
    ] {
        ensure!(
            text.len() <= max && !text.chars().any(char::is_control),
            "AI 接入字段过长或含控制字符"
        );
    }
    Ok(())
}

pub fn load(base: &Path) -> Result<Option<Profile>> {
    let _lock = STORE_LOCK.lock().map_err(|_| anyhow!("助手存储锁异常"))?;
    let Some(root) = root(base, false)? else {
        return Ok(None);
    };
    let Some(bytes) = read_encrypted(&root.join("profile.bin"), b"VC/Profile/1", PROFILE_MAX)?
    else {
        return Ok(None);
    };
    let record: ProfileRecord = serde_json::from_slice(&bytes)
        .map_err(|_| anyhow!("本地 AI 接入设置格式无效，请清除后重新配置"))?;
    ensure!(record.version == 1, "不支持的本地 AI 设置版本");
    validate_profile(&record.profile)?;
    Ok(Some(record.profile))
}
pub fn save(base: &Path, profile: &Profile) -> Result<()> {
    validate_profile(profile)?;
    let _lock = STORE_LOCK.lock().map_err(|_| anyhow!("助手存储锁异常"))?;
    let folder = root(base, true)?.context("未创建助手存储目录")?;
    let plain = Zeroizing::new(serde_json::to_vec(&ProfileRecord {
        version: 1,
        profile: profile.clone(),
    })?);
    write_encrypted(
        &folder.join("profile.bin"),
        b"VC/Profile/1",
        &plain,
        PROFILE_MAX,
    )
}
pub fn clear(base: &Path) -> Result<()> {
    let _lock = STORE_LOCK.lock().map_err(|_| anyhow!("助手存储锁异常"))?;
    if let Some(folder) = root(base, false)? {
        let path = folder.join("profile.bin");
        if ordinary_file(&path)?.is_some() {
            fs::remove_file(path).context("清除本地 AI 接入设置失败")?;
        }
    }
    Ok(())
}

/// The caller supplies its complete endpoint identity (provider + protocol + URL).
/// Windows project paths are case-insensitive; endpoint path casing is preserved.
pub fn scope(project: &str, endpoint: &str) -> String {
    let project = project.trim().replace('\\', "/");
    let project = project.strip_prefix("//?/").unwrap_or(&project);
    let project = if project.is_empty() {
        "<no-project>".to_owned()
    } else {
        project.trim_end_matches('/').to_lowercase()
    };
    let endpoint = endpoint.trim();
    let mut hash = Sha256::new();
    hash.update(b"VC/Scope/1\0");
    hash.update((project.len() as u64).to_be_bytes());
    hash.update(project.as_bytes());
    hash.update((endpoint.len() as u64).to_be_bytes());
    hash.update(endpoint.as_bytes());
    hex(&hash.finalize())
}

fn sanitize_messages(messages: &[Value]) -> Result<Vec<Value>> {
    ensure!(
        messages.len() <= MAX_MESSAGES,
        "单个会话最多保存 100 条消息，请开启新对话"
    );
    let mut clean = Vec::with_capacity(messages.len());
    let mut total = 0usize;
    for message in messages {
        let role = message["role"].as_str().context("历史消息缺少角色")?;
        ensure!(matches!(role, "user" | "assistant"), "历史消息角色无效");
        let content = message["content"].as_str().context("历史消息必须是文字")?;
        ensure!(
            content.len() <= MAX_CONTENT,
            "单条历史消息超过 32 KiB，请缩短内容"
        );
        total = total
            .checked_add(content.len())
            .context("历史记录大小溢出")?;
        ensure!(total <= 256 * 1024, "会话文字超过 256 KiB，请开启新对话");
        // Deliberately drop log attachments, tool results, settings and any extra keys.
        clean.push(json!({"role":role,"content":content}));
    }
    Ok(clean)
}
fn session_path(folder: &Path, id: &str) -> Result<PathBuf> {
    ensure!(hex_id(id, 32), "无效的历史会话编号");
    Ok(folder.join(format!("{id}.bin")))
}
fn session_purpose(scope: &str, id: &str) -> Vec<u8> {
    format!("VC/History/1/{scope}/{id}").into_bytes()
}
fn read_session(folder: &Path, expected_scope: &str, id: &str) -> Result<Option<Session>> {
    let path = session_path(folder, id)?;
    let Some(plain) = read_encrypted(&path, &session_purpose(expected_scope, id), HISTORY_MAX)?
    else {
        return Ok(None);
    };
    let session: Session = serde_json::from_slice(&plain)
        .map_err(|_| anyhow!("本地历史记录格式无效，请删除该会话后重试"))?;
    ensure!(
        session.version == 1 && session.id == id && session.scope == expected_scope,
        "历史记录不属于当前项目与中转站"
    );
    // Validate stored content as rigorously as content received from the view.
    sanitize_messages(&session.messages)?;
    Ok(Some(session))
}
fn sessions(folder: &Path, scope: &str) -> Result<Vec<Session>> {
    let mut result = Vec::new();
    for entry in fs::read_dir(folder).context("读取历史记录目录失败")? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("bin") {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if !hex_id(id, 32) {
            continue;
        }
        if let Some(session) = read_session(folder, scope, id)? {
            result.push(session);
        }
        ensure!(result.len() <= 1024, "历史文件过多，请检查本地历史目录");
    }
    result.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| b.id.cmp(&a.id)));
    Ok(result)
}
fn title(messages: &[Value]) -> String {
    let text = messages
        .iter()
        .find(|m| m["role"] == "user")
        .and_then(|m| m["content"].as_str())
        .unwrap_or("新对话");
    let mut compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.chars().count() > 48 {
        compact = compact.chars().take(48).collect::<String>() + "…";
    }
    if compact.is_empty() {
        "新对话".into()
    } else {
        compact
    }
}
#[cfg(windows)]
fn random_id() -> Result<String> {
    use windows::Win32::Security::Cryptography::{
        BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
    };
    let mut bytes = [0u8; 16];
    unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .context("创建历史会话编号失败")?;
    Ok(hex(&bytes))
}
#[cfg(not(windows))]
fn random_id() -> Result<String> {
    bail!("历史会话需要 Windows 安全随机数服务")
}

pub fn list(base: &Path, scope: &str) -> Result<Vec<Value>> {
    let _lock = STORE_LOCK.lock().map_err(|_| anyhow!("助手存储锁异常"))?;
    let Some(folder) = history_dir(base, scope, false)? else {
        return Ok(Vec::new());
    };
    Ok(sessions(&folder, scope)?
        .into_iter()
        .take(MAX_SESSIONS)
        .map(|session| {
            json!({
                "id":session.id,
                "title":title(&session.messages),
                "updated":session.updated
            })
        })
        .collect())
}
pub fn read(base: &Path, scope: &str, id: &str) -> Result<Vec<Value>> {
    let _lock = STORE_LOCK.lock().map_err(|_| anyhow!("助手存储锁异常"))?;
    // Validate even if no history folder exists, so traversal is never accepted.
    ensure!(hex_id(id, 32), "无效的历史会话编号");
    let folder = history_dir(base, scope, false)?.context("历史会话不存在")?;
    let session = read_session(&folder, scope, id)?.context("历史会话不存在")?;
    Ok(session.messages)
}
pub fn put(base: &Path, scope: &str, id: &str, messages: &[Value]) -> Result<String> {
    let clean = sanitize_messages(messages)?;
    ensure!(!clean.is_empty(), "不能保存空对话");
    let _lock = STORE_LOCK.lock().map_err(|_| anyhow!("助手存储锁异常"))?;
    let folder = history_dir(base, scope, true)?.context("未创建历史记录目录")?;
    // Refuse a corrupt existing index before publishing anything new. This
    // keeps a failed save from quietly leaving an extra, unlisted session.
    let mut existing = sessions(&folder, scope)?;
    let id = if id.is_empty() {
        let id = random_id()?;
        ensure!(
            !folder.join(format!("{id}.bin")).exists(),
            "会话编号冲突，请重试"
        );
        id
    } else {
        ensure!(hex_id(id, 32), "无效的历史会话编号");
        // A supplied ID can only update a session in the current scope.
        ensure!(
            read_session(&folder, scope, id)?.is_some(),
            "历史会话不存在，不能使用其他项目的会话编号"
        );
        id.to_owned()
    };
    let session = Session {
        version: 1,
        scope: scope.into(),
        id: id.clone(),
        updated: now()?,
        messages: clean,
    };
    let plain = Zeroizing::new(serde_json::to_vec(&session)?);
    write_encrypted(
        &session_path(&folder, &id)?,
        &session_purpose(scope, &id),
        &plain,
        HISTORY_MAX,
    )?;
    existing.retain(|old| old.id != id);
    existing.push(session);
    existing.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| b.id.cmp(&a.id)));
    for old in existing.into_iter().skip(MAX_SESSIONS) {
        let path = session_path(&folder, &old.id)?;
        ordinary_file(&path)?;
        fs::remove_file(path).context("清理较早的历史会话失败")?;
    }
    Ok(id)
}
pub fn delete(base: &Path, scope: &str, id: &str) -> Result<()> {
    let _lock = STORE_LOCK.lock().map_err(|_| anyhow!("助手存储锁异常"))?;
    if !id.is_empty() {
        ensure!(hex_id(id, 32), "无效的历史会话编号");
    }
    let Some(folder) = history_dir(base, scope, false)? else {
        return Ok(());
    };
    if !id.is_empty() {
        let path = session_path(&folder, id)?;
        if ordinary_file(&path)?.is_some() {
            fs::remove_file(path).context("删除历史会话失败")?;
        }
    } else {
        // Do not traverse recursively or remove files not owned by this format.
        for entry in fs::read_dir(&folder)? {
            let path = entry?.path();
            if path.extension().and_then(|s| s.to_str()) == Some("bin")
                && path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| hex_id(s, 32))
            {
                ordinary_file(&path)?;
                fs::remove_file(path).context("清除当前项目历史失败")?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile() -> Profile {
        Profile {
            provider: "custom".into(),
            protocol: "chat".into(),
            base: "https://relay.example/v1".into(),
            model: "example-model".into(),
            key: "test-secret-not-a-real-key".into(),
        }
    }
    #[test]
    fn scopes_are_project_and_site_isolated() {
        assert_eq!(
            scope(r"C:\Work\Project\", " relay/chat "),
            scope("c:/work/project", "relay/chat")
        );
        assert_ne!(
            scope("c:/work/project", "https://one.example"),
            scope("c:/work/project", "https://two.example")
        );
        assert_ne!(
            scope("c:/work/project", "same"),
            scope("c:/other/project", "same")
        );
        assert_ne!(scope("", "same"), scope("c:/work/project", "same"));
    }
    #[cfg(windows)]
    #[test]
    fn profile_dpapi_round_trip_and_corruption() -> Result<()> {
        let base = tempfile::tempdir()?;
        assert!(load(base.path())?.is_none());
        save(base.path(), &profile())?;
        let p = load(base.path())?.unwrap();
        assert_eq!(p.key, "test-secret-not-a-real-key");
        assert_eq!(p.model, "example-model");
        let path = base.path().join("Assistant/profile.bin");
        let bytes = fs::read(&path)?;
        assert!(!bytes.windows(p.key.len()).any(|s| s == p.key.as_bytes()));
        let mut replacement = profile();
        replacement.model = "replacement".into();
        save(base.path(), &replacement)?;
        assert_eq!(load(base.path())?.unwrap().model, "replacement");
        fs::write(&path, b"broken")?;
        assert!(load(base.path()).is_err());
        clear(base.path())?;
        assert!(load(base.path())?.is_none());
        Ok(())
    }
    #[cfg(windows)]
    #[test]
    fn history_round_trip_isolation_limit_and_clear() -> Result<()> {
        let base = tempfile::tempdir()?;
        let a = scope("c:/work/a", "endpoint1");
        let b = scope("c:/work/b", "endpoint1");
        let c = scope("c:/work/a", "endpoint2");
        let messages = vec![
            json!({"role":"user","content":"你好，帮我打包","attachment":"do not save"}),
            json!({"role":"assistant","content":"准备好了","tool":{"cmd":"do not save"}}),
        ];
        let id = put(base.path(), &a, "", &messages)?;
        let retrieved = read(base.path(), &a, &id)?;
        assert_eq!(
            retrieved[0],
            json!({"role":"user","content":"你好，帮我打包"})
        );
        assert_eq!(
            retrieved[1],
            json!({"role":"assistant","content":"准备好了"})
        );
        assert_eq!(list(base.path(), &a)?[0]["title"], "你好，帮我打包");
        assert!(list(base.path(), &b)?.is_empty());
        assert!(read(base.path(), &b, &id).is_err());
        assert!(read(base.path(), &c, &id).is_err());
        assert!(put(base.path(), &b, &id, &messages).is_err());
        let encrypted = fs::read(
            base.path()
                .join("Assistant/history")
                .join(&a)
                .join(format!("{id}.bin")),
        )?;
        assert!(!encrypted
            .windows("帮我打包".len())
            .any(|s| s == "帮我打包".as_bytes()));
        for n in 0..MAX_SESSIONS + 3 {
            put(
                base.path(),
                &a,
                "",
                &[json!({"role":"user","content":format!("message {n}")})],
            )?;
        }
        assert_eq!(list(base.path(), &a)?.len(), MAX_SESSIONS);
        let latest = list(base.path(), &a)?[0]["id"].as_str().unwrap().to_owned();
        put(
            base.path(),
            &a,
            &latest,
            &[json!({"role":"user","content":"changed"})],
        )?;
        assert_eq!(read(base.path(), &a, &latest)?[0]["content"], "changed");
        delete(base.path(), &a, &latest)?;
        assert!(read(base.path(), &a, &latest).is_err());
        assert_eq!(list(base.path(), &a)?.len(), MAX_SESSIONS - 1);
        delete(base.path(), &a, "")?;
        assert!(list(base.path(), &a)?.is_empty());
        Ok(())
    }
    #[cfg(windows)]
    #[test]
    fn history_rejects_tampering_and_cross_scope_copy() -> Result<()> {
        let base = tempfile::tempdir()?;
        let a = scope("a", "one");
        let b = scope("a", "two");
        let id = put(
            base.path(),
            &a,
            "",
            &[json!({"role":"user","content":"hello"})],
        )?;
        let source = base
            .path()
            .join("Assistant/history")
            .join(&a)
            .join(format!("{id}.bin"));
        let target = base.path().join("Assistant/history").join(&b);
        fs::create_dir(&target)?;
        fs::copy(&source, target.join(format!("{id}.bin")))?;
        assert!(read(base.path(), &b, &id).is_err());
        let mut corrupted = fs::read(&source)?;
        let last = corrupted.len() - 1;
        corrupted[last] ^= 0x80;
        fs::write(&source, &corrupted)?;
        assert!(read(base.path(), &a, &id).is_err());
        assert!(list(base.path(), &a).is_err());
        delete(base.path(), &a, &id)?;
        assert!(list(base.path(), &a)?.is_empty());
        Ok(())
    }
    #[test]
    fn identifiers_and_message_bounds() -> Result<()> {
        let base = tempfile::tempdir()?;
        assert!(list(base.path(), "../").is_err());
        assert!(read(base.path(), &scope("a", "b"), "../profile").is_err());
        assert!(put(
            base.path(),
            &scope("a", "b"),
            "",
            &[json!({"role":"system","content":"no"})]
        )
        .is_err());
        assert!(
            sanitize_messages(&[json!({"role":"user","content":"a".repeat(MAX_CONTENT+1)})])
                .is_err()
        );
        assert!(sanitize_messages(&vec![
            json!({"role":"user","content":"x"});
            MAX_MESSAGES + 1
        ])
        .is_err());
        let mut invalid = profile();
        invalid.key = "line\nbreak".into();
        assert!(validate_profile(&invalid).is_err());
        Ok(())
    }
}
