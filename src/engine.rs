use anyhow::{anyhow, bail, ensure, Context, Result};
use flate2::read::GzDecoder;
use glob::{MatchOptions, Pattern};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ExitStatus},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tempfile::{Builder, NamedTempFile};
use walkdir::{DirEntry, WalkDir};

type Emit = Arc<dyn Fn(&str) + Send + Sync>;
const CHUNK: usize = 256 * 1024;
const MAX_MANIFEST: usize = 64 * 1024 * 1024;
const MAX_ARCHIVE: u64 = 32 * 1024 * 1024 * 1024;
const MAX_EXPANDED: u64 = 64 * 1024 * 1024 * 1024;
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize)]
struct SourceFile {
    name: String,
    size: u64,
    hash: String,
    exec: bool,
    #[serde(skip)]
    path: PathBuf,
}

fn cancelled(cancel: &AtomicBool) -> Result<()> {
    ensure!(!cancel.load(Ordering::Relaxed), "操作已取消");
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(DIGITS[(b >> 4) as usize] as char);
        s.push(DIGITS[(b & 15) as usize] as char);
    }
    s
}

fn stamp() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    format!(
        "{}-{}-{}",
        now,
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    )
}

fn project_id(project: &Path) -> String {
    let mut s = project.to_string_lossy().into_owned();
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        s = stripped.to_owned();
    }
    #[cfg(windows)]
    {
        s = s.to_lowercase();
    }
    format!("p-{}", &hex(&Sha256::digest(s.as_bytes()))[..20])
}

fn hash_file(path: &Path, cancel: &AtomicBool) -> Result<(String, bool)> {
    let mut file = File::open(path).with_context(|| format!("读取源码失败：{}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; CHUNK];
    let mut first = true;
    let mut script = false;
    loop {
        cancelled(cancel)?;
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        if first {
            script = n >= 2 && &buffer[..2] == b"#!";
            first = false;
        }
        hasher.update(&buffer[..n]);
    }
    Ok((hex(&hasher.finalize()), script))
}

const SKIP_DIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    ".idea",
    ".vs",
    ".vscode",
    ".ssh",
    ".aws",
    ".gnupg",
    ".venv",
    "__pycache__",
    "node_modules",
    "target",
    "build",
    "out",
    "dist",
    ".cache",
    "cmakefiles",
    "deriveddata",
    "xcuserdata",
    ".next",
    ".gradle",
    ".macbuild",
];
const SECRET_PATTERNS: &[&str] = &[
    ".env",
    ".env.*",
    "*.pem",
    "*.key",
    "*.p12",
    "*.p8",
    "*.mobileprovision",
    "*.provisionprofile",
    "*.ipa",
    "*.dmg",
    "*.pfx",
    "*.ppk",
    "id_rsa*",
    "id_ecdsa*",
    "id_ed25519*",
    ".npmrc",
    ".netrc",
    "_netrc",
    ".git-credentials",
    "credentials.toml",
    "credentials",
    "known_hosts",
    "authorized_keys",
    ".ds_store",
    "thumbs.db",
    "cmakecache.txt",
    ".ninja_deps",
    ".ninja_log",
    "*.o",
    "*.obj",
    "*.pdb",
    "*.exe",
    "*.dll",
];

struct Exclusions {
    extra: Vec<(Pattern, bool)>,
    builtin: Vec<Pattern>,
}
impl Exclusions {
    fn load(project: &Path) -> Result<Self> {
        let mut extra = Vec::new();
        let ignore = project.join(".macbuildignore");
        if ignore.exists() {
            ensure!(
                !is_reparse(&fs::symlink_metadata(&ignore)?),
                ".macbuildignore 不能是链接"
            );
            let text = fs::read_to_string(&ignore).context(".macbuildignore 必须是 UTF-8 文本")?;
            for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                ensure!(
                    !line.starts_with('!'),
                    ".macbuildignore 暂不支持 ! 反选规则"
                );
                let rule = line.trim_end_matches('/').to_lowercase();
                ensure!(!rule.is_empty(), ".macbuildignore 包含空规则");
                let full = rule.contains('/');
                extra.push((
                    Pattern::new(&rule).with_context(|| format!("无效排除规则：{line}"))?,
                    full,
                ));
            }
        }
        let builtin = SECRET_PATTERNS
            .iter()
            .map(|s| Pattern::new(s).expect("constant glob"))
            .collect();
        Ok(Self { extra, builtin })
    }
    fn skip(&self, entry: &DirEntry, project: &Path) -> bool {
        if entry.depth() == 0 {
            return false;
        }
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if entry.file_type().is_dir()
            && (SKIP_DIRS.contains(&name.as_str()) || name.starts_with("cmake-build-"))
        {
            return true;
        }
        if name == ".git" || name == ".macbuildignore" {
            return true;
        }
        let opts = MatchOptions {
            case_sensitive: false,
            require_literal_separator: false,
            require_literal_leading_dot: false,
        };
        if self.builtin.iter().any(|p| p.matches_with(&name, opts)) {
            return true;
        }
        let rel = entry
            .path()
            .strip_prefix(project)
            .unwrap_or(entry.path())
            .to_string_lossy()
            .replace('\\', "/")
            .to_lowercase();
        self.extra
            .iter()
            .any(|(p, full)| p.matches_with(if *full { &rel } else { &name }, opts))
    }
}

fn is_reparse(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}

fn scan(project: &Path, cancel: &AtomicBool) -> Result<Vec<SourceFile>> {
    let excludes = Exclusions::load(project)?;
    let mut names = HashSet::new();
    let mut files = Vec::new();
    let entries = WalkDir::new(project)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| !excludes.skip(e, project));
    for entry in entries {
        cancelled(cancel)?;
        let entry = entry.context("遍历项目文件失败")?;
        if entry.depth() == 0 {
            continue;
        }
        let md = fs::symlink_metadata(entry.path())?;
        ensure!(
            !is_reparse(&md),
            "请先排除链接或重解析点：{}",
            entry.path().display()
        );
        let rel = entry.path().strip_prefix(project)?;
        let name = rel
            .to_str()
            .ok_or_else(|| anyhow!("不支持非 UTF-8 文件名：{}", rel.display()))?
            .replace('\\', "/");
        ensure!(
            names.insert(name.to_lowercase()),
            "项目存在大小写重复路径：{name}"
        );
        ensure!(
            name.split('/').all(|p| !p.is_empty()
                && p != "."
                && p != ".."
                && !p.chars().any(|c| c == ':' || c < ' ')),
            "无效源码路径：{name}"
        );
        if md.is_dir() {
            continue;
        }
        ensure!(md.is_file(), "不支持的文件类型：{name}");
        ensure!(md.len() <= 9_007_199_254_740_991, "源码文件过大：{name}");
        let (hash, script) = hash_file(entry.path(), cancel)?;
        let extension = entry
            .path()
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");
        files.push(SourceFile {
            name,
            size: md.len(),
            hash,
            exec: script || ["sh", "zsh", "command"].contains(&extension),
            path: entry.into_path(),
        });
    }
    ensure!(!files.is_empty(), "项目为空或全部文件已被排除");
    Ok(files)
}

fn resolve_project(cfg: &crate::Config, out: &Path) -> Result<PathBuf> {
    ensure!(!cfg.project.trim().is_empty(), "请先选择项目文件夹");
    let project = fs::canonicalize(&cfg.project).context("找不到项目文件夹")?;
    ensure!(
        project.is_dir() && project.parent().is_some(),
        "请选择具体项目目录，不要选择整个磁盘"
    );
    for home_var in ["USERPROFILE", "HOME"] {
        if let Some(home) = std::env::var_os(home_var) {
            if let Ok(home) = fs::canonicalize(home) {
                ensure!(project != home, "不要将整个用户目录作为项目");
            }
        }
    }
    if let Ok(exe) = std::env::current_exe().and_then(fs::canonicalize) {
        ensure!(
            !exe.starts_with(&project),
            "项目目录包含当前程序，请改选具体源码目录"
        );
    }
    if let Ok(out) = fs::canonicalize(out) {
        ensure!(
            !out.starts_with(&project),
            "项目目录包含构建结果目录，请改选具体源码目录"
        );
    }
    Ok(project)
}

fn kind_for(cfg: &crate::Config, project: &Path, required: bool) -> Result<String> {
    if matches!(cfg.kind.as_str(), "macapp" | "ios" | "ioscheck") {
        return Ok(cfg.kind.clone());
    }
    let entries = [
        ("cmake", "CMakeLists.txt"),
        ("cargo", "Cargo.toml"),
        ("ninja", "build.ninja"),
    ];
    if cfg.kind == "auto" {
        if let Some((kind, _)) = entries.iter().find(|(_, f)| project.join(f).is_file()) {
            return Ok((*kind).into());
        }
        ensure!(
            !required,
            "项目根目录缺少 CMakeLists.txt、Cargo.toml 或 build.ninja"
        );
        return Ok("cmake".into());
    }
    let (_, file) = entries
        .iter()
        .find(|(kind, _)| *kind == cfg.kind)
        .ok_or_else(|| anyhow!("未知构建类型"))?;
    ensure!(
        !required || project.join(file).is_file(),
        "项目根目录缺少 {file}"
    );
    Ok(cfg.kind.clone())
}

struct Process {
    child: Arc<Mutex<Child>>,
    done: Arc<AtomicBool>,
    watcher: Option<JoinHandle<()>>,
}
impl Process {
    fn new(child: Child, cancel: Arc<AtomicBool>) -> Self {
        let child = Arc::new(Mutex::new(child));
        let c = child.clone();
        let done = Arc::new(AtomicBool::new(false));
        let d = done.clone();
        let watcher = thread::spawn(move || {
            while !d.load(Ordering::Relaxed) {
                if cancel.load(Ordering::Relaxed) {
                    if let Ok(mut child) = c.lock() {
                        let _ = child.kill();
                    }
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        });
        Self {
            child,
            done,
            watcher: Some(watcher),
        }
    }
    fn wait(&self, cancel: &AtomicBool) -> Result<ExitStatus> {
        loop {
            cancelled(cancel)?;
            if let Some(status) = self
                .child
                .lock()
                .map_err(|_| anyhow!("SSH 进程状态异常"))?
                .try_wait()?
            {
                return Ok(status);
            }
            thread::sleep(Duration::from_millis(40));
        }
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Relaxed);
        if let Ok(mut child) = self.child.lock() {
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
        if let Some(w) = self.watcher.take() {
            let _ = w.join();
        }
    }
}

fn pump<R: Read + Send + 'static>(
    mut input: R,
    emit: Emit,
    log: Arc<Mutex<File>>,
) -> JoinHandle<Result<()>> {
    thread::spawn(move || {
        let mut buf = [0; 8192];
        let mut pending = Vec::new();
        loop {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            {
                let mut file = log.lock().map_err(|_| anyhow!("日志锁异常"))?;
                file.write_all(&buf[..n])?;
                file.flush()?;
            }
            pending.extend_from_slice(&buf[..n]);
            loop {
                match std::str::from_utf8(&pending) {
                    Ok(s) => {
                        if !s.is_empty() {
                            emit(s);
                        }
                        pending.clear();
                        break;
                    }
                    Err(e) => {
                        let valid = e.valid_up_to();
                        if valid > 0 {
                            emit(std::str::from_utf8(&pending[..valid]).expect("valid prefix"));
                            pending.drain(..valid);
                        }
                        if let Some(invalid) = e.error_len() {
                            emit("�");
                            pending.drain(..invalid);
                        } else {
                            break;
                        }
                    }
                }
            }
        }
        if !pending.is_empty() {
            emit(&String::from_utf8_lossy(&pending));
        }
        Ok(())
    })
}

fn join_pump(handle: JoinHandle<Result<()>>) -> Result<()> {
    handle.join().map_err(|_| anyhow!("日志线程异常"))?
}

fn next_msg<R: BufRead>(stream: &mut R, emit: &Emit, cancel: &AtomicBool) -> Result<Value> {
    for _ in 0..32 {
        cancelled(cancel)?;
        let mut line = Vec::new();
        let n = (&mut *stream)
            .take((MAX_MANIFEST + 1) as u64)
            .read_until(b'\n', &mut line)?;
        ensure!(n > 0, "SSH 通道提前关闭，请查看日志或重新检查连接");
        ensure!(
            n <= MAX_MANIFEST && line.last() == Some(&b'\n'),
            "远程响应超出限制或未完整传输"
        );
        if let Some(payload) = line.strip_prefix(b"MB1 ") {
            let msg: Value = serde_json::from_slice(payload).context("远程响应不是有效 JSON")?;
            if msg["type"] == "error" {
                bail!("{}", msg["message"].as_str().unwrap_or("远程构建失败"));
            }
            return Ok(msg);
        }
        emit(&format!(
            "[SSH] {}\n",
            String::from_utf8_lossy(&line[..line.len().min(500)])
        ));
    }
    bail!("未收到构建协议响应")
}

fn upload<W: Write>(file: &SourceFile, stream: &mut W, cancel: &AtomicBool) -> Result<()> {
    let mut input = File::open(&file.path)?;
    let mut left = file.size;
    let mut buf = vec![0; CHUNK];
    let mut hash = Sha256::new();
    while left > 0 {
        cancelled(cancel)?;
        let cap = buf.len().min(left as usize);
        let n = input.read(&mut buf[..cap])?;
        ensure!(n > 0, "上传期间源码缩短：{}", file.name);
        stream.write_all(&buf[..n])?;
        hash.update(&buf[..n]);
        left -= n as u64;
    }
    ensure!(
        input.read(&mut buf[..1])? == 0 && hex(&hash.finalize()) == file.hash,
        "上传期间源码已改变：{}，请保存后重试",
        file.name
    );
    Ok(())
}

fn save_archive<R: Read>(
    stream: &mut R,
    meta: &Value,
    dest: &Path,
    cancel: &AtomicBool,
) -> Result<()> {
    let size = meta["size"]
        .as_u64()
        .ok_or_else(|| anyhow!("无效的产物包大小"))?;
    ensure!(
        size > 0 && size <= MAX_ARCHIVE,
        "产物包为空或超过 32 GiB 限制"
    );
    let expected = meta["sha256"]
        .as_str()
        .ok_or_else(|| anyhow!("缺少产物校验值"))?;
    ensure!(
        expected.len() == 64 && expected.bytes().all(|b| b.is_ascii_hexdigit()),
        "产物校验值无效"
    );
    let mut out = OpenOptions::new().write(true).create_new(true).open(dest)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; CHUNK];
    let mut left = size;
    while left > 0 {
        cancelled(cancel)?;
        let cap = buf.len().min(left as usize);
        let n = stream.read(&mut buf[..cap])?;
        ensure!(n > 0, "产物传输中断");
        hash.update(&buf[..n]);
        out.write_all(&buf[..n])?;
        left -= n as u64;
    }
    out.sync_all()?;
    ensure!(
        hex(&hash.finalize()).eq_ignore_ascii_case(expected),
        "产物 SHA-256 校验失败，未发布本轮结果"
    );
    Ok(())
}

fn safe_archive_name(raw: &[u8]) -> Result<Option<PathBuf>> {
    let mut s = std::str::from_utf8(raw).context("产物文件名不是 UTF-8")?;
    while let Some(tail) = s.strip_prefix("./") {
        s = tail;
    }
    s = s.trim_end_matches('/');
    if s.is_empty() || s == "." {
        return Ok(None);
    }
    let mut path = PathBuf::new();
    for part in s.split('/') {
        ensure!(
            !part.is_empty() && part != "." && part != "..",
            "不安全的产物路径：{s}"
        );
        ensure!(
            !part.ends_with([' ', '.'])
                && !part.chars().any(|c| c < ' ' || "\\:*?\"<>|".contains(c)),
            "产物文件名不适用于 Windows：{s}"
        );
        let stem = part.split('.').next().unwrap_or("").to_ascii_lowercase();
        let reserved = ["con", "prn", "aux", "nul"].contains(&stem.as_str())
            || ((stem.starts_with("com") || stem.starts_with("lpt"))
                && stem.len() == 4
                && matches!(stem.as_bytes()[3], b'1'..=b'9'));
        ensure!(!reserved, "产物文件名是 Windows 保留名称：{s}");
        path.push(part);
    }
    Ok(Some(path))
}

fn unpack(archive: &Path, dest: &Path, cancel: &AtomicBool) -> Result<Vec<String>> {
    fs::create_dir(dest)?;
    let decoder = GzDecoder::new(File::open(archive)?);
    let mut tar = tar::Archive::new(decoder);
    let mut count = 0_u64;
    let mut total = 0_u64;
    let mut skipped = Vec::new();
    let mut files = HashSet::new();
    for entry in tar.entries()? {
        cancelled(cancel)?;
        count += 1;
        ensure!(count <= 250_000, "产物项目超过 250000 条限制");
        let mut entry = entry?;
        let bytes = entry.path_bytes().into_owned();
        let Some(rel) = safe_archive_name(&bytes)? else {
            continue;
        };
        let path = dest.join(&rel);
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            fs::create_dir_all(&path)?;
            continue;
        }
        if !kind.is_file() {
            skipped.push(rel.to_string_lossy().into_owned());
            continue;
        }
        ensure!(
            files.insert(rel.to_string_lossy().to_lowercase()),
            "产物存在重复文件名：{}",
            rel.display()
        );
        total = total
            .checked_add(entry.size())
            .ok_or_else(|| anyhow!("产物大小溢出"))?;
        ensure!(total <= MAX_EXPANDED, "展开产物超过 64 GiB 限制");
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        let mut buf = vec![0; CHUNK];
        loop {
            cancelled(cancel)?;
            let n = entry.read(&mut buf)?;
            if n == 0 {
                break;
            }
            output.write_all(&buf[..n])?;
        }
    }
    Ok(skipped)
}

fn verify_end<R: Read>(stdout: &mut R, process: &Process, cancel: &AtomicBool) -> Result<()> {
    cancelled(cancel)?;
    let mut tail = [0];
    ensure!(
        stdout.read(&mut tail)? == 0,
        "SSH 传输有意外尾部数据，本轮结果未发布"
    );
    let status = process.wait(cancel)?;
    ensure!(
        status.success(),
        "SSH 或远程构建失败（退出码 {:?}）",
        status.code()
    );
    Ok(())
}

pub fn validate_target(cfg: &crate::Config) -> Result<()> {
    if matches!(cfg.kind.as_str(), "ios" | "ioscheck") {
        if !cfg.ios_min.is_empty() {
            let v: Vec<_> = cfg.ios_min.split('.').collect();
            ensure!(
                (2..=3).contains(&v.len())
                    && v.iter().all(
                        |x| (1..=2).contains(&x.len()) && x.bytes().all(|b| b.is_ascii_digit())
                    )
                    && v[0].parse::<u16>()? > 0,
                "最低 iOS 版本应为 15.0 等版本号，或留空使用项目设置"
            );
        }
        return Ok(());
    }
    ensure!(
        matches!(cfg.arch.as_str(), "x86_64" | "arm64"),
        "请选择 Intel 或 Apple Silicon 架构"
    );
    let segments: Vec<_> = cfg.min_os.split('.').collect();
    ensure!(
        (2..=3).contains(&segments.len())
            && segments.iter().all(|s| {
                (1..=2).contains(&s.len())
                    && s.bytes().all(|b| b.is_ascii_digit())
                    && (s.len() == 1 || !s.starts_with('0'))
            }),
        "最低 macOS 版本请用 13.0 或 13.1.2 的格式"
    );
    let major = segments[0].parse::<u16>()?;
    let minor = segments[1].parse::<u16>()?;
    ensure!(
        major >= 11 || (major == 10 && minor >= 12),
        "最低 macOS 版本不能早于 10.12"
    );
    ensure!(
        cfg.arch != "arm64" || major >= 11,
        "Apple Silicon 需要 macOS 11.0 或更高版本。"
    );
    Ok(())
}
fn validate_config(cfg: &crate::Config) -> Result<()> {
    ensure!(
        cfg.port > 0 && cfg.jobs > 0 && cfg.jobs <= 128,
        "端口或并发数无效"
    );
    ensure!(
        ["Debug", "Release"].contains(&cfg.profile.as_str()),
        "构建配置应为 Debug 或 Release"
    );
    ensure!(
        !cfg.host.is_empty()
            && !cfg.host.starts_with('-')
            && cfg
                .host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
        "主机名格式无效"
    );
    ensure!(
        !cfg.user.is_empty()
            && !cfg.user.starts_with('-')
            && cfg
                .user
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
        "用户名格式无效"
    );
    ensure!(
        !cfg.devkit.is_empty()
            && !cfg.devkit.starts_with('/')
            && cfg.devkit.split('/').all(|c| c != "..")
            && cfg
                .devkit
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._ /-".contains(&b)),
        "DevKit 应使用相对于 Mac 用户目录的路径"
    );
    for a in &cfg.artifacts {
        ensure!(
            !a.is_empty()
                && !a.starts_with('/')
                && !a.starts_with('\\')
                && !a.contains(':')
                && a.split(['/', '\\'])
                    .all(|c| !c.is_empty() && c != "." && c != ".."),
            "自定义产物应为构建目录内的相对路径：{a}"
        );
    }
    Ok(())
}

pub struct Control {
    pub device: Value,
    pub rx: std::sync::mpsc::Receiver<Value>,
    pub event: Box<dyn Fn(Value) + Send>,
}
fn device_request(action: &str, value: &Value) -> Result<Value> {
    if action == "devices" {
        return Ok(Value::Null);
    }
    let launch = value["launch"]
        .as_bool()
        .context("请选择是否在安装后启动")?;
    if action == "siminstall" {
        ensure!(
            value.as_object().is_some_and(|m| m.len() == 1),
            "模拟器安装不能接收真机参数"
        );
        return Ok(json!({"launch":launch}));
    }
    ensure!(action == "deploy", "未知安装方式");
    let id = value["id"].as_str().context("尚未选择真机")?;
    ensure!(
        id.strip_prefix("ios-")
            .is_some_and(|v| v.len() == 24 && v.bytes().all(|c| c.is_ascii_hexdigit())),
        "请从列表中选择真机"
    );
    let team = value["team"].as_str().unwrap_or("");
    let bundle = value["bundle"].as_str().unwrap_or("");
    ensure!(
        team.is_empty()
            || (team.len() == 10
                && team
                    .bytes()
                    .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())),
        "无效的 Team ID"
    );
    ensure!(
        bundle.is_empty()
            || (bundle.len() <= 255
                && bundle.contains('.')
                && bundle
                    .split('.')
                    .all(|c| !c.is_empty()
                        && c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))),
        "无效的 Bundle ID"
    );
    let provision = value["provision"]
        .as_bool()
        .context("没有提供签名配置选项")?;
    Ok(json!({"id":id,"team":team,"bundle":bundle,"launch":launch,"provision":provision}))
}

fn install_protocol<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
    action: &str,
    kind: &str,
    control: Control,
    emit: &Emit,
    cancel: &AtomicBool,
) -> Result<()> {
    let mut asked = false;
    let mut done = false;
    let mut approved = false;
    loop {
        let m = next_msg(reader, emit, cancel)?;
        if m["type"] == "sessionEnd" {
            ensure!(
                done && m["action"] == action && m["kind"] == kind,
                "未确认设备操作结果，请先核对设备状态再重试"
            );
            return Ok(());
        }
        ensure!(!done && m["type"] == "device", "收到未预期的设备消息");
        let mut data = m["data"].clone();
        match data["event"].as_str() {
            Some("devices") if action == "devices" && data["devices"].is_array() => {
                (control.event)(data);
                done = true;
            }
            Some("ready") if action == "deploy" && !asked => {
                let nonce = data["request"].as_str().context("确认请求缺失")?.to_owned();
                ensure!(
                    nonce.len() == 36
                        && nonce.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
                        && data["bundle"].is_string()
                        && data["team"].is_string(),
                    "无效签名确认请求"
                );
                asked = true;
                data.as_object_mut().unwrap().remove("request");
                (control.event)(data);
                let since = std::time::Instant::now();
                while since.elapsed() < Duration::from_secs(165) {
                    cancelled(cancel)?;
                    match control.rx.recv_timeout(Duration::from_millis(200)) {
                        Ok(c) => {
                            approved = c["op"] == "installDecision" && c["allow"] == true;
                            break;
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(_) => break,
                    }
                }
                writeln!(
                    writer,
                    "{}",
                    json!({"op":"installDecision","request":nonce,"allow":approved})
                )?;
                writer.flush()?;
            }
            Some("installed")
                if (action == "siminstall" && data["simulator"] == true)
                    || (action == "deploy" && approved && data["simulator"] != true) =>
            {
                ensure!(
                    data["bundle"].is_string() && data["launched"].is_boolean(),
                    "安装结果缺少标识"
                );
                done = true;
                (control.event)(data);
            }
            _ => bail!("设备响应与所选安装方式或确认状态不一致"),
        }
    }
}
pub fn debug_command(c: &Value) -> Result<Value> {
    let op = c["op"].as_str().context("缺少调试指令")?;
    match op {
        "step" | "next" | "out" | "continue" | "stop" | "pause" => Ok(json!({"op":op})),
        "break" => {
            let file = c["file"]
                .as_str()
                .context("缺少断点路径")?
                .replace('\\', "/");
            let line = c["line"].as_u64().context("断点行号必须为整数")?;
            ensure!(
                (1..=1_000_000).contains(&line)
                    && file.len() <= 4096
                    && !file.contains(':')
                    && !file.chars().any(char::is_control)
                    && file
                        .split('/')
                        .all(|s| !s.is_empty() && s != "." && s != ".."),
                "请使用相对于项目的文件路径和正整数行号"
            );
            Ok(json!({"op":"break","file":file,"line":line}))
        }
        _ => bail!("未知调试指令"),
    }
}
/// The transport owns host verification and authentication. This module never handles credentials.
pub fn run(
    cfg: &crate::Config,
    action: &str,
    out_dir: &Path,
    emit: Emit,
    cancel: Arc<AtomicBool>,
) -> Result<Option<PathBuf>> {
    run_live(cfg, action, out_dir, emit, cancel, None)
}
pub fn run_live(
    cfg: &crate::Config,
    action: &str,
    out_dir: &Path,
    emit: Emit,
    cancel: Arc<AtomicBool>,
    control: Option<Control>,
) -> Result<Option<PathBuf>> {
    validate_config(cfg)?;
    if !matches!(action, "doctor" | "devices") {
        validate_target(cfg)?;
    }
    cancelled(&cancel)?;
    ensure!(
        [
            "doctor",
            "list",
            "sync",
            "build",
            "preview",
            "debug",
            "logs",
            "devices",
            "deploy",
            "siminstall"
        ]
        .contains(&action),
        "未知操作：{action}"
    );
    fs::create_dir_all(out_dir)?;
    if action == "doctor" {
        let logdir = out_dir.join("logs");
        fs::create_dir_all(&logdir)?;
        let logpath = logdir.join(format!("doctor-{}.log", stamp()));
        let log = Arc::new(Mutex::new(
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&logpath)?,
        ));
        emit(&format!("[日志] {}\n", logpath.display()));
        let mut child = crate::transport::spawn(cfg, None)?;
        drop(child.stdin.take());
        let stdout = child.stdout.take().context("未创建 SSH stdout 管道")?;
        let stderr = child.stderr.take().context("未创建 SSH stderr 管道")?;
        let process = Process::new(child, cancel.clone());
        let a = pump(stdout, emit.clone(), log.clone());
        let b = pump(stderr, emit.clone(), log);
        let status = process.wait(&cancel);
        drop(process);
        join_pump(a)?;
        join_pump(b)?;
        ensure!(status?.success(), "SSH / DevKit 检查失败，请查看上方日志");
        emit("[完成] SSH 与 DevKit 检查通过\n");
        return Ok(None);
    }
    let installing = matches!(action, "devices" | "siminstall" | "deploy");
    let listing = action == "devices";
    let interactive = installing || matches!(action, "preview" | "debug" | "logs");
    let device = if installing {
        let ctl = control.as_ref().context("安装需要在应用界面操作")?;
        device_request(action, &ctl.device)?
    } else {
        Value::Null
    };
    if interactive {
        ensure!(
            matches!(cfg.kind.as_str(), "macapp" | "ios" | "ioscheck")
                && cfg.profile == "Debug"
                && control.is_some(),
            "预览和单步调试需要 Apple 项目的 Debug 构建与交互通道"
        );
        if action == "debug" && (cfg.break_line > 0 || !cfg.break_file.is_empty()) {
            debug_command(&json!({"op":"break","file":cfg.break_file,"line":cfg.break_line}))?;
        }
    }
    let project = if listing {
        PathBuf::new()
    } else {
        resolve_project(cfg, out_dir)?
    };
    let kind = kind_for(cfg, &project, action == "build")?;
    let mobile = matches!(kind.as_str(), "ios" | "ioscheck");
    let platform = if mobile { "iOS" } else { "macOS" };
    let arch = if mobile { "arm64" } else { cfg.arch.as_str() };
    let min_os = if mobile { &cfg.ios_min } else { &cfg.min_os };
    let version = if min_os.is_empty() {
        "project"
    } else {
        min_os.as_str()
    };
    let target = format!("{arch}-{platform}{version}");
    if listing {
        emit("[设备] 从 Mac 的 Xcode 读取配对设备，不上传项目。\n");
    } else if action == "deploy" {
        emit("[目标] iOS 真机 · 开发签名 Debug 构建，安装前需要确认。\n");
    } else if interactive {
        emit(if mobile {
            "[目标] Mac 上的专用 iOS 模拟器 · Debug\n"
        } else {
            "[目标] Mac 桌面 · 主机原生架构 · Debug\n"
        });
    } else {
        emit(&format!("[目标] {arch} · 最低 {platform} {version}\n"));
    }
    let id = if listing {
        "devices".to_owned()
    } else {
        project_id(&project)
    };
    if !listing {
        emit(&format!(
            "[项目] {}\n[模式] {kind} / {}\n",
            project.display(),
            cfg.profile
        ));
    }
    let files = if listing {
        Vec::new()
    } else {
        scan(&project, &cancel)?
    };
    if action == "list" {
        for file in &files {
            emit(&format!("{:>10}  {}\n", file.size, file.name));
        }
        emit(&format!(
            "合计 {} 个文件；仅预览，未连接 Mac。\n",
            files.len()
        ));
        return Ok(None);
    }
    let request = json!({ "id": id, "kind": kind, "profile": cfg.profile, "jobs": cfg.jobs,
        "targetArch":arch,"minOS":cfg.min_os,"iosMin":cfg.ios_min,
        "scheme":cfg.scheme,"projectFile":cfg.project_file,"exportPlist":cfg.export_plist,
        "breakFile":if action=="debug"{cfg.break_file.replace('\\',"/")}else{String::new()},
        "breakLine":if action=="debug"{cfg.break_line}else{0},
        "action": action, "device":device, "artifacts": cfg.artifacts, "files": files });
    let data = serde_json::to_vec(&request)?;
    ensure!(
        data.len() <= MAX_MANIFEST,
        "文件清单超过 64 MiB，请缩小项目范围"
    );
    let python = format!(
        "const vcPython={};\n",
        serde_json::to_string(include_str!("../assets/vcdebug.py"))?
    );
    let worker = [
        b"'use strict';\n".as_slice(),
        python.as_bytes(),
        include_bytes!("../assets/device.cjs"),
        b"\n",
        include_bytes!("../assets/debug.cjs"),
        b"\n",
        include_bytes!("../assets/target.cjs"),
        b"\n",
        include_bytes!("../assets/apple.cjs"),
        b"\n",
        include_bytes!("../assets/build.cjs"),
        b"\n",
        include_bytes!("../assets/worker.cjs"),
    ]
    .concat();
    let bootstrap = format!("const f=require('node:fs'),b=Buffer.alloc({});for(let i=0;i<b.length;){{let n=f.readSync(0,b,i,b.length-i,null);if(!n)throw Error('incomplete worker');i+=n}}Function('require',b.toString('utf8'))(require);", worker.len());
    let dest = out_dir.join(&id).join(format!(
        "{kind}-{}-{target}{}",
        cfg.profile,
        if interactive { "-session" } else { "" }
    ));
    fs::create_dir_all(&dest)?;
    let name = stamp();
    let logpath = dest.join(format!("{name}.log"));
    let log = Arc::new(Mutex::new(
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&logpath)?,
    ));
    emit(&format!("[日志] {}\n", logpath.display()));
    let mut child = crate::transport::spawn(cfg, Some(&bootstrap))?;
    let mut stdin = child.stdin.take().context("未创建 SSH stdin 管道")?;
    let stdout = child.stdout.take().context("未创建 SSH stdout 管道")?;
    let stderr = child.stderr.take().context("未创建 SSH stderr 管道")?;
    let process = Process::new(child, cancel.clone());
    let pump = pump(stderr, emit.clone(), log);
    let work = (|| -> Result<Option<PathBuf>> {
        let mut stdout = BufReader::with_capacity(CHUNK, stdout);
        stdin.write_all(&worker)?;
        stdin.write_all(&(data.len() as u32).to_be_bytes())?;
        stdin.write_all(&data)?;
        stdin.flush()?;
        if listing {
            install_protocol(
                &mut stdout,
                &mut stdin,
                action,
                &kind,
                control.context("设备通道未开启")?,
                &emit,
                &cancel,
            )?;
            drop(stdin);
            verify_end(&mut stdout, &process, &cancel)?;
            return Ok(None);
        }
        let response = next_msg(&mut stdout, &emit, &cancel)?;
        ensure!(response["type"] == "need", "远程未请求文件清单");
        let raw = response["need"].as_array().context("无效文件请求")?;
        let mut unique = HashSet::new();
        let mut indices = Vec::new();
        let mut bytes = 0_u64;
        for value in raw {
            let i = value
                .as_u64()
                .and_then(|x| usize::try_from(x).ok())
                .context("远程文件编号无效")?;
            ensure!(
                i < files.len() && unique.insert(i),
                "远程文件请求越界或重复"
            );
            bytes = bytes.checked_add(files[i].size).context("文件总大小溢出")?;
            indices.push(i);
        }
        emit(&format!(
            "[增量] {}/{} 个文件，上传 {} 字节\n",
            indices.len(),
            files.len(),
            bytes
        ));
        for &i in &indices {
            upload(&files[i], &mut stdin, &cancel)?;
        }
        stdin.flush()?;
        if installing {
            install_protocol(
                &mut stdout,
                &mut stdin,
                action,
                &kind,
                control.context("部署通道未开启")?,
                &emit,
                &cancel,
            )?;
            drop(stdin);
            verify_end(&mut stdout, &process, &cancel)?;
            return Ok(None);
        }
        if let Some(Control { rx, event, .. }) = control {
            let flag = cancel.clone();
            // Continue receiving while the Mac is stopped at a breakpoint.
            thread::spawn(move || {
                while !flag.load(Ordering::Relaxed) {
                    match rx.recv_timeout(Duration::from_millis(120)) {
                        Ok(c) => {
                            if writeln!(stdin, "{c}").and_then(|_| stdin.flush()).is_err() {
                                break;
                            }
                            if c["op"] == "stop" {
                                break;
                            }
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(_) => break,
                    }
                }
            });
            loop {
                let m = next_msg(&mut stdout, &emit, &cancel)?;
                match m["type"].as_str() {
                    Some("debug") if m["data"].is_object() => event(m["data"].clone()),
                    Some("sessionEnd") if m["action"] == action && m["kind"] == kind => break,
                    _ => bail!("收到非预期的调试响应"),
                }
            }
            verify_end(&mut stdout, &process, &cancel)?;
            return Ok(None);
        }
        drop(stdin);
        let mut meta = next_msg(&mut stdout, &emit, &cancel)?;
        if action == "sync" {
            ensure!(meta["type"] == "synced", "同步未收到完成确认");
            verify_end(&mut stdout, &process, &cancel)?;
            emit(&format!(
                "[同步完成] {}\n",
                meta["path"].as_str().unwrap_or("远程源码镜像")
            ));
            return Ok(None);
        }
        ensure!(meta["type"] == "archive", "远程未返回产物包");
        emit(&format!("[回传] 接收并校验产物包，{} 字节\n", meta["size"]));
        let stage = Builder::new().prefix(".partial-").tempdir_in(&dest)?;
        let archive = stage.path().join("artifacts.tar.gz");
        save_archive(&mut stdout, &meta, &archive, &cancel)?;
        verify_end(&mut stdout, &process, &cancel)?;
        let skipped = unpack(&archive, &stage.path().join("files"), &cancel)?;
        ensure!(
            meta["arch"] == arch
                && meta["minOS"] == *min_os
                && meta["kind"] == kind
                && meta["targetPlatform"] == platform,
            "回传的构建目标与请求不一致"
        );
        #[cfg(not(test))]
        ensure!(meta["platform"] == "darwin", "远程主机不是 macOS");
        if action == "build" && matches!(kind.as_str(), "macapp" | "ios" | "ioscheck") {
            let dir = stage.path().join("files");
            let ext = match kind.as_str() {
                "macapp" => "dmg",
                "ios" => "ipa",
                _ => "zip",
            };
            let mut count = 0usize;
            for entry in WalkDir::new(&dir).follow_links(false) {
                let entry = entry?;
                let path = entry.path();
                if entry.file_type().is_file()
                    && path.extension().and_then(|s| s.to_str()) == Some(ext)
                    && !path
                        .ancestors()
                        .any(|a| a.extension().is_some_and(|e| e == "app"))
                {
                    ensure!(entry.metadata()?.len() > 0, "返回的安装包为空");
                    let name = path.file_name().context("安装包名称缺失")?;
                    fs::copy(path, stage.path().join(name))?;
                    emit(&format!("[安装包] {}\n", name.to_string_lossy()));
                    meta["package"] = json!(name.to_string_lossy());
                    count += 1;
                }
            }
            ensure!(count == 1, "未能找到唯一的目标安装包：{ext}");
            if kind == "ioscheck" {
                emit("[未签名] 这是 iOS 编译检查包，不可安装到真机。\n");
            }
        }
        if meta["platform"] == "darwin" && !mobile {
            let summaries =
                crate::macho::verify(&stage.path().join("files"), &cfg.arch, &cfg.min_os)?;
            for summary in &summaries {
                emit(&format!("[产物检查] {summary}\n"));
            }
            meta["verifiedFiles"] = json!(summaries);
        }
        meta["links_kept_in_tar"] = json!(skipped);
        meta["project"] = json!(id);
        meta["uploaded"] = json!(indices.len());
        meta["bytesSent"] = json!(bytes);
        fs::write(
            stage.path().join("report.json"),
            serde_json::to_vec_pretty(&meta)?,
        )?;
        cancelled(&cancel)?;
        let published = dest.join(&name);
        fs::rename(stage.path(), &published).context("发布构建结果失败")?;
        let mut pointer = NamedTempFile::new_in(&dest)?;
        writeln!(pointer, "{name}")?;
        pointer.as_file().sync_all()?;
        pointer
            .persist(dest.join("LATEST.txt"))
            .map_err(|e| e.error)
            .context("更新最近成功记录失败；产物已保存在本轮目录")?;
        emit(&format!(
            "[成功] {}/{}\n[SHA-256] {}\n[产物] {}\n",
            platform,
            meta["arch"].as_str().unwrap_or("?"),
            meta["sha256"].as_str().unwrap_or("?"),
            published.display()
        ));
        if !skipped.is_empty() {
            emit("[提示] macOS 符号链接保留在 tar 包内，Windows 展开目录不创建链接。\n");
        }
        Ok(Some(published))
    })();
    drop(process);
    let logs = join_pump(pump);
    work.and_then(|result| {
        logs?;
        Ok(result)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deployment_requires_a_selected_destination() {
        assert!(device_request("deploy", &json!({"launch":true})).is_err());
        assert!(device_request("siminstall", &json!({"launch":false,"provision":true})).is_err());
        assert!(device_request("siminstall", &json!({"launch":true})).is_ok());
        assert!(device_request(
            "deploy",
            &json!({"id":"ios-aaaaaaaaaaaaaaaaaaaaaaaa","launch":false,"provision":false})
        )
        .is_ok());
        assert!(device_request("deploy",&json!({"id":"ios-aaaaaaaaaaaaaaaaaaaaaaaa","launch":false,"team":"bad","provision":false})).is_err());
    }
    #[test]
    fn device_confirmation_is_scoped_to_the_install() {
        let cancel = AtomicBool::new(false);
        let log: Emit = Arc::new(|_| {});
        let ready = json!({"type":"device","data":{"event":"ready","request":"12345678-1234-1234-1234-123456789012","team":"TEAM123456","bundle":"org.example.BuildCheck"}});
        let installed = json!({"type":"device","data":{"event":"installed","launched":false,"bundle":"org.example.BuildCheck"}});
        let end = json!({"type":"sessionEnd","action":"deploy","kind":"ios"});
        for (allow, ask) in [(true, true), (true, false), (false, true)] {
            let mut stream = Vec::new();
            if ask {
                writeln!(stream, "MB1 {ready}").unwrap();
            }
            writeln!(stream, "MB1 {installed}\nMB1 {end}").unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            tx.send(json!({"op":"installDecision","allow":allow}))
                .unwrap();
            let ctl = Control {
                device: Value::Null,
                rx,
                event: Box::new(|_| {}),
            };
            let mut writes = Vec::new();
            let r = install_protocol(
                &mut stream.as_slice(),
                &mut writes,
                "deploy",
                "ios",
                ctl,
                &log,
                &cancel,
            );
            assert_eq!(r.is_ok(), allow && ask);
            if ask {
                let sent: Value = serde_json::from_slice(&writes).unwrap();
                assert_eq!(sent["allow"], allow);
                assert_eq!(sent["request"], ready["data"]["request"]);
            } else {
                assert!(writes.is_empty());
            }
        }
    }
    #[test]
    fn debugger_commands_are_structured() {
        assert_eq!(
            debug_command(&json!({"op":"next","extra":"ignored"})).unwrap(),
            json!({"op":"next"})
        );
        assert!(debug_command(&json!({"op":"break","file":"src/main.m","line":24})).is_ok());
        for path in ["../x", "/etc/x", "c:/x", "a//b", ""] {
            assert!(debug_command(&json!({"op":"break","file":path,"line":1})).is_err());
        }
        assert!(debug_command(&json!({"op":"unknown"})).is_err());
    }
    #[test]
    fn real_apple_archives() -> Result<()> {
        let Some(folder) = std::env::var_os("MACBUILD_RETURNED") else {
            return Ok(());
        };
        let tmp = tempfile::tempdir()?;
        for (cpu, os, wrong) in [("arm64", "13.0", "x86_64"), ("x86_64", "14.0", "arm64")] {
            for kind in ["cmake", "cargo"] {
                let id = format!("{kind}-{cpu}-{os}");
                let file = PathBuf::from(&folder).join(format!("{id}.tar.gz"));
                let dest = tmp.path().join(&id);
                let skipped = unpack(&file, &dest, &AtomicBool::new(false))?;
                assert!(skipped.is_empty());
                let summaries = crate::macho::verify(&dest, cpu, os)?;
                assert_eq!(summaries.len(), 1);
                assert!(summaries[0].contains(&format!(" · {cpu} · macOS {os}")));
                assert!(crate::macho::verify(&dest, wrong, os).is_err());
                assert!(crate::macho::verify(&dest, cpu, "12.0").is_err());
                println!(
                    "PASS real archive {} + rejected wrong CPU and deployment version",
                    summaries[0]
                );
            }
        }
        Ok(())
    }
    #[test]
    fn apple_delivery_modes() -> Result<()> {
        let mut c = crate::Config::default();
        let tmp = tempfile::tempdir()?;
        let dir = PathBuf::from(crate::setup::sample(tmp.path())?);
        assert!(dir
            .join("BuildCheck.xcodeproj/xcshareddata/xcschemes/BuildCheck.xcscheme")
            .is_file());
        assert!(dir.join("BuildCheck.mm").is_file());
        assert_eq!(c.kind, "macapp");
        for k in ["macapp", "ios", "ioscheck"] {
            c.kind = k.into();
            assert_eq!(kind_for(&c, &dir, true)?, k);
            validate_target(&c)?;
        }
        c.ios_min = "15.0".into();
        validate_target(&c)?;
        c.ios_min = "15.0/..".into();
        assert!(validate_target(&c).is_err());
        c.ios_min.clear();
        c.project = dir.to_string_lossy().into_owned();
        let err = run(
            &c,
            "preview",
            &tmp.path().join("out"),
            Arc::new(|_| {}),
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap_err();
        assert!(err.to_string().contains("预览"));
        Ok(())
    }
    #[test]
    fn target_settings() {
        let mut c: crate::Config = serde_json::from_str(r#"{"jobs":4}"#).unwrap();
        assert_eq!(c.arch, "x86_64");
        assert_eq!(c.min_os, "13.0");
        for v in ["10.12", "11.0", "14.6.2", "26.7.5"] {
            c.min_os = v.into();
            validate_target(&c).unwrap();
        }
        c.arch = "arm64".into();
        for v in ["10.15", "11", "13.00", "00.2", "1.0.0.0", "12.3/", "11.2\n"] {
            c.min_os = v.into();
            assert!(validate_target(&c).is_err());
        }
        c.min_os = "11.0".into();
        validate_target(&c).unwrap();
        c.arch = "amd64".into();
        assert!(validate_target(&c).is_err());
    }
    #[test]
    fn archive_path_confinement() {
        for bad in [
            "../x",
            "/etc/passwd",
            "a/../../x",
            "C:/x",
            "a\\b",
            "nul.txt",
            "COM1",
            "a./b",
            "a//b",
            "a/*",
        ] {
            assert!(safe_archive_name(bad.as_bytes()).is_err(), "{bad}");
        }
        assert_eq!(
            safe_archive_name(b"./debug/app").unwrap(),
            Some(PathBuf::from("debug/app"))
        );
        assert_eq!(safe_archive_name(b"./").unwrap(), None);
    }
    #[test]
    fn exclusions_and_manifest() {
        let temp = tempfile::tempdir().unwrap();
        for name in ["main.rs", ".env", "secret.key", "keep.txt", "drop.tmp"] {
            fs::write(temp.path().join(name), "hello").unwrap();
        }
        fs::create_dir(temp.path().join("target")).unwrap();
        fs::write(temp.path().join("target/result"), "ignore").unwrap();
        fs::write(temp.path().join(".macbuildignore"), "*.tmp\n").unwrap();
        let files = scan(temp.path(), &AtomicBool::new(false)).unwrap();
        assert_eq!(
            files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
            ["keep.txt", "main.rs"]
        );
        assert_eq!(
            files[0].hash,
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
    }
    #[test]
    fn archive_transfer_rejects_truncation_and_hash() {
        let temp = tempfile::tempdir().unwrap();
        let stop = AtomicBool::new(false);
        let metadata = json!({"size":10, "sha256":"0".repeat(64)});
        assert!(save_archive(
            &mut &b"abc"[..],
            &metadata,
            &temp.path().join("short"),
            &stop
        )
        .is_err());
        let metadata = json!({"size":3, "sha256":"0".repeat(64)});
        assert!(
            save_archive(&mut &b"abc"[..], &metadata, &temp.path().join("bad"), &stop).is_err()
        );
    }

    #[test]
    fn local_node_full_protocol_three_builders() -> Result<()> {
        // The test transport is selected only by cfg(test); no SSH is attempted.
        // One test owns this environment variable for its entire lifetime.
        struct HomeEnv(Option<std::ffi::OsString>);
        impl Drop for HomeEnv {
            fn drop(&mut self) {
                match &self.0 {
                    Some(old) => std::env::set_var("MACBUILD_TEST_HOME", old),
                    None => std::env::remove_var("MACBUILD_TEST_HOME"),
                }
            }
        }
        let temp = tempfile::tempdir()?;
        let home = temp.path().join("mac-home");
        let project = temp.path().join("demo 中文 project");
        let out = temp.path().join("client-results");
        fs::create_dir_all(&home)?;
        fs::create_dir_all(project.join("src"))?;
        let example: &[(&str, &[u8])] = &[
            (
                "build.ninja",
                include_bytes!("../assets/example/build.ninja"),
            ),
            ("Cargo.lock", include_bytes!("../assets/example/Cargo.lock")),
            ("Cargo.toml", include_bytes!("../assets/example/Cargo.toml")),
            (
                "CMakeLists.txt",
                include_bytes!("../assets/example/CMakeLists.txt"),
            ),
            (
                "generate.cjs",
                include_bytes!("../assets/example/generate.cjs"),
            ),
            ("hello.in", include_bytes!("../assets/example/hello.in")),
            ("main.cpp", include_bytes!("../assets/example/main.cpp")),
            (
                "src/main.rs",
                include_bytes!("../assets/example/src/main.rs"),
            ),
        ];
        for (name, bytes) in example {
            fs::write(project.join(name), bytes)?;
        }
        fs::write(project.join(".env.local"), "DO_NOT_UPLOAD=example")?;
        fs::write(project.join("ignore.log"), "ignored")?;
        fs::write(project.join(".macbuildignore"), "*.log\n")?;
        let _restore = HomeEnv(std::env::var_os("MACBUILD_TEST_HOME"));
        std::env::set_var("MACBUILD_TEST_HOME", &home);
        let logs = Arc::new(Mutex::new(String::new()));
        let collected = logs.clone();
        let emit: Emit = Arc::new(move |s| {
            print!("{s}");
            collected.lock().unwrap().push_str(s);
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let mut cfg = crate::Config {
            project: project.to_string_lossy().into_owned(),
            host: "127.0.0.1".into(),
            port: 2222,
            user: "builder".into(),
            devkit: "Documents/DevKit".into(),
            jobs: 2,
            profile: "Debug".into(),
            ..Default::default()
        };
        run(&cfg, "list", &out, emit.clone(), cancel.clone())?;
        assert!(logs.lock().unwrap().contains("合计 8 个文件"));
        let report = |dir: &Path| -> Result<Value> {
            Ok(serde_json::from_slice(&fs::read(dir.join("report.json"))?)?)
        };
        let mut last_ninja = PathBuf::new();
        for (index, kind) in ["ninja", "cmake", "cargo"].into_iter().enumerate() {
            cfg.kind = kind.into();
            let first = run(&cfg, "build", &out, emit.clone(), cancel.clone())?.unwrap();
            let metadata = report(&first)?;
            assert_eq!(metadata["uploaded"], if index == 0 { 8 } else { 0 });
            assert_eq!(
                metadata["platform"],
                if cfg!(windows) {
                    "win32"
                } else {
                    std::env::consts::OS
                }
            );
            let binary = match kind {
                "cmake" => Some("mac_hello_cpp"),
                "cargo" => Some("debug/mac_hello_rust"),
                _ => None,
            };
            if let Some(binary) = binary {
                let mut bin = first.join("files").join(binary);
                if cfg!(windows) {
                    bin.set_extension("exe");
                }
                assert!(bin.is_file(), "{}", bin.display());
                let child = std::process::Command::new(&bin).output()?;
                assert!(child.status.success());
                assert!(String::from_utf8_lossy(&child.stdout).contains("hello from"));
            } else {
                assert!(fs::read_to_string(first.join("files/hello.txt"))?.contains("platform="));
            }
            logs.lock().unwrap().clear();
            let second = run(&cfg, "build", &out, emit.clone(), cancel.clone())?.unwrap();
            assert_eq!(report(&second)?["uploaded"], 0);
            let text = logs.lock().unwrap().clone();
            assert!(text.contains(if kind == "cargo" {
                "fresh"
            } else {
                "no work to do"
            }));
            assert_eq!(
                fs::read_to_string(second.parent().unwrap().join("LATEST.txt"))?.trim(),
                second.file_name().unwrap().to_str().unwrap()
            );
            if kind == "ninja" {
                last_ninja = second;
            }
        }
        cfg.kind = "ninja".into();
        fs::write(project.join("hello.in"), "changed one file")?;
        let changed = run(&cfg, "build", &out, emit.clone(), cancel.clone())?.unwrap();
        assert_eq!(report(&changed)?["uploaded"], 1);
        assert!(fs::read_to_string(changed.join("files/hello.txt"))?.contains("changed one file"));
        assert_ne!(changed, last_ninja);
        let latest = fs::read(changed.parent().unwrap().join("LATEST.txt"))?;
        fs::write(
            project.join("generate.cjs"),
            "throw Error('expected test failure')",
        )?;
        let err = run(&cfg, "build", &out, emit.clone(), cancel.clone()).unwrap_err();
        assert!(err.to_string().contains("ninja failed"), "{err:#}");
        assert_eq!(
            fs::read(changed.parent().unwrap().join("LATEST.txt"))?,
            latest
        );
        assert!(!fs::read_dir(changed.parent().unwrap())?.any(|p| p
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".partial-")));
        let canonical = fs::canonicalize(&project)?;
        let remote = home
            .join("Library/Caches/WinMacBuild-v1")
            .join(project_id(&canonical))
            .join("src");
        assert!(!remote.join(".env.local").exists());
        assert!(!remote.join("ignore.log").exists());
        fs::write(project.join("remove-me.txt"), "soon removed")?;
        run(&cfg, "sync", &out, emit.clone(), cancel.clone())?;
        assert!(remote.join("remove-me.txt").is_file());
        fs::remove_file(project.join("remove-me.txt"))?;
        run(&cfg, "sync", &out, emit, cancel)?;
        assert!(!remote.join("remove-me.txt").exists());
        Ok(())
    }
}
