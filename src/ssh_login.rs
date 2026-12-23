//! Opt-in remembered SSH password with a one-use, authenticated askpass pipe.
//! The GUI never receives a saved password and only OpenSSH's own child can ask.
use crate::Config;
use anyhow::{anyhow, bail, ensure, Context, Result};
use sha2::{Digest, Sha256};
#[cfg(windows)]
use std::os::windows::{
    fs::{MetadataExt, OpenOptionsExt},
    io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process::CommandExt,
};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};
#[cfg(windows)]
use windows::{
    core::{HSTRING, PWSTR},
    Win32::{
        Foundation::{
            LocalFree, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING, HANDLE, HLOCAL,
            STILL_ACTIVE,
        },
        Security::{
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            },
            Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG},
            GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
            TOKEN_USER,
        },
        Storage::FileSystem::{
            GetFileType, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_TYPE_PIPE,
            PIPE_ACCESS_DUPLEX,
        },
        System::{
            Console::{GetStdHandle, STD_OUTPUT_HANDLE},
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                TH32CS_SNAPPROCESS,
            },
            Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe,
                GetNamedPipeClientProcessId, GetNamedPipeServerProcessId, PIPE_NOWAIT,
                PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE,
            },
            Threading::{
                GetCurrentProcess, GetExitCodeProcess, OpenProcess, OpenProcessToken,
                QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
    },
};
use zeroize::{Zeroize, Zeroizing};

static STORE: Mutex<()> = Mutex::new(());
const MAGIC: &[u8] = b"VCSSH1\0";
const PREFIX: &str = r"\\.\pipe\VCMacRemoteBuilder-askpass-";
const MAX_PASSWORD: usize = 4096;
const PIPE_ENV: &str = "VCMRB_SSH_PIPE";
const NONCE_ENV: &str = "VCMRB_SSH_NONCE";
const HELPER_ENV: &str = "VCMRB_SSH_ASKPASS";

fn digest(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}
fn binding(cfg: &Config) -> Result<String> {
    ensure!(
        cfg.port > 0 && !cfg.host.is_empty() && !cfg.user.is_empty(),
        "请先填写 SSH 地址、端口和用户名"
    );
    ensure!(
        cfg.host
            .bytes()
            .all(|x| x.is_ascii_alphanumeric() || b"._-".contains(&x))
            && cfg
                .user
                .bytes()
                .all(|x| x.is_ascii_alphanumeric() || b"._-".contains(&x)),
        "SSH 地址或用户名格式无效"
    );
    Ok(format!(
        "VC/SSHPassword/1/{}",
        serde_json::to_string(&(cfg.host.to_ascii_lowercase(), cfg.port, &cfg.user))?
    ))
}
#[cfg(windows)]
fn ordinary(meta: &fs::Metadata, directory: bool) -> bool {
    meta.file_attributes() & 0x400 == 0
        && if directory {
            meta.is_dir()
        } else {
            meta.is_file()
        }
}
#[cfg(not(windows))]
fn ordinary(meta: &fs::Metadata, directory: bool) -> bool {
    !meta.file_type().is_symlink()
        && if directory {
            meta.is_dir()
        } else {
            meta.is_file()
        }
}
fn location(base: &Path, create: bool) -> Result<Option<PathBuf>> {
    match fs::symlink_metadata(base) {
        Ok(meta) => ensure!(ordinary(&meta, true), "本地应用数据目录不能是链接或非目录"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if !create {
                return Ok(None);
            }
            fs::create_dir_all(base)?;
            ensure!(
                ordinary(&fs::symlink_metadata(base)?, true),
                "本地应用数据目录不能是链接或非目录"
            );
        }
        Err(e) => return Err(e).context("无法访问本地应用数据目录"),
    }
    let root = base.join("secure");
    match fs::symlink_metadata(&root) {
        Ok(meta) => ensure!(ordinary(&meta, true), "SSH 密码目录不能是链接或非目录"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if !create {
                return Ok(None);
            }
            match fs::create_dir(&root) {
                Ok(()) => (),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(e) => return Err(e).context("无法创建 SSH 密码目录"),
            }
            ensure!(
                ordinary(&fs::symlink_metadata(&root)?, true),
                "SSH 密码目录不能是链接或非目录"
            );
        }
        Err(e) => return Err(e).context("无法访问 SSH 密码目录"),
    }
    Ok(Some(root.join("ssh-password.bin")))
}
fn validate_password(secret: &str) -> Result<()> {
    ensure!(
        !secret.is_empty()
            && secret.len() <= MAX_PASSWORD
            && !secret.chars().any(|c| matches!(c, '\0' | '\r' | '\n')),
        "密码为空、过长或包含无效换行"
    );
    Ok(())
}
pub fn save(base: &Path, cfg: &Config, secret: &str) -> Result<()> {
    validate_password(secret)?;
    let purpose = binding(cfg)?;
    let _lock = STORE.lock().map_err(|_| anyhow!("SSH 密码存储状态异常"))?;
    let file = location(base, true)?.context("密码目录不存在")?;
    if let Ok(meta) = fs::symlink_metadata(&file) {
        ensure!(ordinary(&meta, false), "密码文件不能是链接");
    }
    let encrypted = crate::vault::protect(secret.as_bytes(), purpose.as_bytes(), false)?;
    let hash = digest(purpose.as_bytes());
    let mut tmp = tempfile::NamedTempFile::new_in(file.parent().unwrap())?;
    tmp.write_all(MAGIC)?;
    tmp.write_all(hash.as_bytes())?;
    tmp.write_all(&encrypted)?;
    tmp.as_file().sync_all()?;
    tmp.persist(file)
        .map_err(|e| e.error)
        .context("保存 SSH 密码失败")?;
    Ok(())
}
fn load(base: &Path, cfg: &Config) -> Result<Zeroizing<String>> {
    let purpose = binding(cfg)?;
    let _lock = STORE.lock().map_err(|_| anyhow!("SSH 密码存储状态异常"))?;
    let file = location(base, false)?.context("此 SSH 连接尚未保存密码")?;
    let meta = fs::symlink_metadata(&file).context("此 SSH 连接尚未保存密码")?;
    ensure!(
        ordinary(&meta, false) && meta.len() < 64 * 1024,
        "SSH 密码文件无效"
    );
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    options.custom_flags(0x0020_0000);
    let open = options.open(file)?;
    ensure!(ordinary(&open.metadata()?, false), "SSH 密码文件不能是链接");
    let mut bytes = Vec::new();
    open.take(65537).read_to_end(&mut bytes)?;
    let header = MAGIC.len() + 64;
    ensure!(
        bytes.len() > header
            && bytes.len() <= 65536
            && bytes.starts_with(MAGIC)
            && &bytes[MAGIC.len()..header] == digest(purpose.as_bytes()).as_bytes(),
        "保存的密码不属于此地址、端口和用户名，请重新保存"
    );
    let plain = crate::vault::protect(&bytes[header..], purpose.as_bytes(), true)?;
    let secret = Zeroizing::new(
        std::str::from_utf8(&plain)
            .map_err(|_| anyhow!("保存的 SSH 密码无效"))?
            .to_owned(),
    );
    validate_password(&secret)?;
    Ok(secret)
}
pub fn has(base: &Path, cfg: &Config) -> bool {
    load(base, cfg).is_ok()
}
// A record for another host is still removable without disclosing its identity.
pub fn stored(base: &Path) -> bool {
    location(base, false)
        .ok()
        .flatten()
        .and_then(|path| fs::symlink_metadata(path).ok())
        .is_some_and(|m| ordinary(&m, false))
}
pub fn clear(base: &Path) -> Result<()> {
    let _lock = STORE.lock().map_err(|_| anyhow!("SSH 密码存储状态异常"))?;
    if let Some(path) = location(base, false)? {
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                ensure!(ordinary(&meta, false), "密码文件不能是链接");
                fs::remove_file(path)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e).context("清除密码失败"),
        }
    }
    Ok(())
}
#[cfg(not(test))]
fn default_base() -> Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("LOCALAPPDATA").context("无法定位本地用户数据目录")?)
            .join("WinMacBuild")
            .join("Desktop"),
    )
}
fn valid_hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn prompt_matches(prompt: &str, user: &str, host: &str) -> bool {
    // Reject passphrase, host-trust, keyboard-interactive and arbitrary prompts.
    prompt == format!("{user}@{host}'s password: ")
}

#[cfg(windows)]
fn as_handle(h: &OwnedHandle) -> HANDLE {
    HANDLE(h.as_raw_handle())
}
#[cfg(windows)]
fn owned(h: HANDLE) -> OwnedHandle {
    // The handle is newly created and transferred exactly once.
    unsafe { OwnedHandle::from_raw_handle(h.0) }
}
#[cfg(windows)]
fn current_exe_name() -> Result<String> {
    let path = fs::canonicalize(std::env::current_exe()?)?;
    Ok(path.to_string_lossy().to_lowercase())
}
#[cfg(windows)]
fn image_of(pid: u32) -> Result<String> {
    unsafe {
        let handle = owned(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?);
        let mut text = vec![0u16; 32768];
        let mut length = text.len() as u32;
        QueryFullProcessImageNameW(
            as_handle(&handle),
            PROCESS_NAME_WIN32,
            PWSTR(text.as_mut_ptr()),
            &mut length,
        )?;
        Ok(
            fs::canonicalize(PathBuf::from(String::from_utf16(&text[..length as usize])?))?
                .to_string_lossy()
                .to_lowercase(),
        )
    }
}
#[cfg(windows)]
fn parent_of(pid: u32) -> Result<u32> {
    unsafe {
        let snapshot = owned(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?);
        let mut entry = PROCESSENTRY32W::default();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        Process32FirstW(as_handle(&snapshot), &mut entry)?;
        loop {
            if entry.th32ProcessID == pid {
                return Ok(entry.th32ParentProcessID);
            }
            if Process32NextW(as_handle(&snapshot), &mut entry).is_err() {
                break;
            }
        }
    }
    bail!("无法核对 SSH 提示进程")
}
#[cfg(windows)]
fn process_alive(handle: &OwnedHandle) -> bool {
    let mut exit = 0;
    unsafe {
        GetExitCodeProcess(as_handle(handle), &mut exit).is_ok() && exit == STILL_ACTIVE.0 as u32
    }
}
#[cfg(windows)]
fn private_pipe(name: &str) -> Result<OwnedHandle> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let token = owned(token);
        let mut length = 0;
        let _ = GetTokenInformation(as_handle(&token), TokenUser, None, 0, &mut length);
        ensure!(length > 0 && length < 65536, "无法获取本地账户权限");
        // usize storage guarantees TOKEN_USER alignment.
        let mut storage = vec![
            0usize;
            (length as usize + std::mem::size_of::<usize>() - 1)
                / std::mem::size_of::<usize>()
        ];
        GetTokenInformation(
            as_handle(&token),
            TokenUser,
            Some(storage.as_mut_ptr().cast()),
            length,
            &mut length,
        )?;
        let user = &*(storage.as_ptr().cast::<TOKEN_USER>());
        let mut sid = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut sid)?;
        let sid_text = sid.to_string();
        let _ = LocalFree(Some(HLOCAL(sid.as_ptr().cast())));
        let sid_text = sid_text?;
        let descriptor = HSTRING::from(format!("D:P(A;;GA;;;{sid_text})"));
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(&descriptor, 1, &mut sd, None)?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };
        let h = CreateNamedPipeW(
            &HSTRING::from(name),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            16384,
            16384,
            0,
            Some(&attributes),
        );
        let _ = LocalFree(Some(HLOCAL(sd.0)));
        ensure!(!h.is_invalid(), "无法创建专用 SSH 提示通道");
        Ok(owned(h))
    }
}

#[cfg(windows)]
struct AskpassServer {
    pipe: OwnedHandle,
    name: String,
    nonce: String,
    secret: Zeroizing<String>,
    user: String,
    host: String,
    app_image: String,
}
#[cfg(windows)]
impl AskpassServer {
    #[cfg(not(test))]
    fn prepare(cfg: &Config) -> Result<Self> {
        Self::with_secret(cfg, load(&default_base()?, cfg)?)
    }
    fn with_secret(cfg: &Config, secret: Zeroizing<String>) -> Result<Self> {
        binding(cfg)?;
        validate_password(&secret)?;
        let mut random = [0u8; 32];
        unsafe {
            BCryptGenRandom(None, &mut random, BCRYPT_USE_SYSTEM_PREFERRED_RNG).ok()?;
        }
        let nonce = digest(&random);
        random.zeroize();
        let name = PREFIX.to_owned() + &nonce;
        let pipe = private_pipe(&name)?;
        Ok(Self {
            pipe,
            name,
            nonce,
            secret,
            user: cfg.user.clone(),
            host: cfg.host.clone(),
            app_image: current_exe_name()?,
        })
    }
    fn serve(self, ssh_pid: u32, ssh_handle: OwnedHandle) {
        // Timeout/child-exit leaves no background endpoint or resident password.
        let end = Instant::now() + Duration::from_secs(40);
        while Instant::now() < end && process_alive(&ssh_handle) {
            let connected = unsafe { ConnectNamedPipe(as_handle(&self.pipe), None) };
            if let Err(e) = connected {
                if e.code() != windows::core::HRESULT::from_win32(ERROR_PIPE_CONNECTED.0) {
                    if e.code() != windows::core::HRESULT::from_win32(ERROR_PIPE_LISTENING.0) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(25));
                    continue;
                }
            }
            if self.exchange(ssh_pid).is_ok() {
                return;
            }
            let _ = unsafe { DisconnectNamedPipe(as_handle(&self.pipe)) };
            thread::sleep(Duration::from_millis(20));
        }
    }
    fn exchange(&self, ssh_pid: u32) -> Result<()> {
        let mut peer = 0;
        unsafe {
            GetNamedPipeClientProcessId(as_handle(&self.pipe), &mut peer)?;
        }
        ensure!(
            parent_of(peer)? == ssh_pid && image_of(peer)? == self.app_image,
            "未授权的 SSH 提示进程"
        );
        let mut buffer = Zeroizing::new(vec![0u8; 8192]);
        let start = Instant::now();
        let count = loop {
            let mut got = 0;
            match unsafe {
                ReadFile(
                    as_handle(&self.pipe),
                    Some(buffer.as_mut_slice()),
                    Some(&mut got),
                    None,
                )
            } {
                Ok(()) if got > 0 => break got as usize,
                Ok(()) => (),
                Err(e) if e.code() == windows::core::HRESULT::from_win32(ERROR_NO_DATA.0) => (),
                Err(_) => bail!("SSH 提示通道不可用"),
            }
            ensure!(start.elapsed() < Duration::from_secs(5), "SSH 提示超时");
            thread::sleep(Duration::from_millis(20));
        };
        let value: serde_json::Value = serde_json::from_slice(&buffer[..count])?;
        ensure!(
            value["nonce"].as_str() == Some(self.nonce.as_str())
                && value["prompt"]
                    .as_str()
                    .is_some_and(|s| prompt_matches(s, &self.user, &self.host)),
            "SSH 提示验证失败"
        );
        let mut packet = Zeroizing::new(Vec::with_capacity(self.secret.len() + 4));
        packet.extend_from_slice(&(self.secret.len() as u32).to_be_bytes());
        packet.extend_from_slice(self.secret.as_bytes());
        let mut sent = 0;
        unsafe {
            WriteFile(
                as_handle(&self.pipe),
                Some(packet.as_slice()),
                Some(&mut sent),
                None,
            )?;
        }
        ensure!(sent as usize == packet.len(), "SSH 密码传递未完成");
        // Wait for a non-secret acknowledgement so CloseHandle cannot discard a queued reply.
        let start = Instant::now();
        loop {
            let mut got = 0;
            let mut ack = [0u8; 1];
            match unsafe { ReadFile(as_handle(&self.pipe), Some(&mut ack), Some(&mut got), None) } {
                Ok(()) if got == 1 && ack[0] == 1 => return Ok(()),
                Ok(()) => (),
                Err(e) if e.code() == windows::core::HRESULT::from_win32(ERROR_NO_DATA.0) => (),
                Err(_) => bail!("SSH 提示未确认接收"),
            }
            ensure!(start.elapsed() < Duration::from_secs(5), "SSH 提示确认超时");
            thread::sleep(Duration::from_millis(20));
        }
    }
}
#[cfg(all(windows, not(test)))]
pub(crate) fn spawn(mut command: Command, cfg: &Config) -> Result<Child> {
    let helper = AskpassServer::prepare(cfg)?;
    command
        .env(HELPER_ENV, "1")
        .env(PIPE_ENV, &helper.name)
        .env(NONCE_ENV, &helper.nonce)
        .env("SSH_ASKPASS", std::env::current_exe()?)
        .env("SSH_ASKPASS_REQUIRE", "force")
        .env("DISPLAY", "vcmrb-askpass")
        .creation_flags(0x0800_0000);
    let mut child = command.spawn().context("未能启动已保存密码的 SSH 会话")?;
    let ssh_pid = child.id();
    let handle = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, ssh_pid) } {
        Ok(h) => owned(h),
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            bail!("无法核对 SSH 会话");
        }
    };
    thread::spawn(move || helper.serve(ssh_pid, handle));
    Ok(child)
}
#[cfg(all(not(windows), not(test)))]
pub(crate) fn spawn(_command: Command, _cfg: &Config) -> Result<Child> {
    bail!("记住 SSH 密码仅支持 Windows")
}

/// Must run before constructing the GUI. The prompt text is a normal OpenSSH
/// command-line argument; password bytes are accepted only from our private pipe.
pub fn entry(args: &[String]) -> Option<i32> {
    if std::env::var(HELPER_ENV).as_deref() != Ok("1") {
        return None;
    }
    #[cfg(windows)]
    return Some(if askpass(args).is_ok() { 0 } else { 1 });
    #[cfg(not(windows))]
    {
        let _ = args;
        Some(1)
    }
}
#[cfg(windows)]
fn askpass(args: &[String]) -> Result<()> {
    ensure!(args.len() == 1, "无效 SSH 提示");
    ensure!(
        std::env::var("SSH_ASKPASS_PROMPT")
            .unwrap_or_default()
            .is_empty(),
        "不接受其他类型的 SSH 提示"
    );
    // A Windows-subsystem EXE may have no console, but OpenSSH supplies its own
    // inherited output pipe. Do not silently lose the password via Rust stdout,
    // or write it into a console/file if a helper was launched incorrectly.
    let stdout = unsafe { GetStdHandle(STD_OUTPUT_HANDLE)? };
    ensure_password_pipe(stdout)?;
    let ssh = fs::canonicalize(
        PathBuf::from(std::env::var_os("SystemRoot").context("缺少系统目录")?)
            .join("System32/OpenSSH/ssh.exe"),
    )?
    .to_string_lossy()
    .to_lowercase();
    let bytes = receive_secret(&args[0], &ssh)?;
    write_password_pipe(stdout, &bytes)
}
#[cfg(windows)]
fn ensure_password_pipe(handle: HANDLE) -> Result<()> {
    ensure!(
        !handle.is_invalid() && unsafe { GetFileType(handle) } == FILE_TYPE_PIPE,
        "SSH 密码输出必须是继承的管道"
    );
    Ok(())
}
#[cfg(windows)]
fn write_password_pipe(handle: HANDLE, bytes: &[u8]) -> Result<()> {
    ensure_password_pipe(handle)?;
    validate_password(std::str::from_utf8(bytes).map_err(|_| anyhow!("SSH 密码无效"))?)?;
    let mut output = Zeroizing::new(Vec::with_capacity(bytes.len() + 1));
    output.extend_from_slice(bytes);
    output.push(b'\n');
    let mut offset = 0;
    while offset < output.len() {
        let mut written = 0;
        unsafe {
            WriteFile(handle, Some(&output[offset..]), Some(&mut written), None)?;
        }
        ensure!(written > 0, "SSH 密码输出未完成");
        offset += written as usize;
    }
    Ok(())
}
#[cfg(windows)]
fn receive_secret(prompt: &str, expected_parent_image: &str) -> Result<Zeroizing<Vec<u8>>> {
    let name = std::env::var(PIPE_ENV)?;
    let nonce = std::env::var(NONCE_ENV)?;
    ensure!(
        valid_hex(&nonce) && name == PREFIX.to_owned() + &nonce,
        "无效 SSH 提示通道"
    );
    let parent = parent_of(std::process::id())?;
    ensure!(
        image_of(parent)? == expected_parent_image,
        "密码提示不来自系统 OpenSSH"
    );
    let grandparent = parent_of(parent)?;
    ensure!(
        image_of(grandparent)? == current_exe_name()?,
        "密码提示不属于此工作台"
    );
    let mut pipe = OpenOptions::new().read(true).write(true).open(&name)?;
    let mut server = 0;
    unsafe {
        GetNamedPipeServerProcessId(HANDLE(pipe.as_raw_handle()), &mut server)?;
    }
    ensure!(server == grandparent, "密码提示服务器不属于此会话");
    let request = serde_json::to_vec(&serde_json::json!({"nonce":nonce,"prompt":prompt}))?;
    ensure!(request.len() < 8192, "SSH 提示过长");
    pipe.write_all(&request)?;
    let mut header = [0u8; 4];
    pipe.read_exact(&mut header)?;
    let len = u32::from_be_bytes(header) as usize;
    ensure!(len > 0 && len <= MAX_PASSWORD, "SSH 密码长度无效");
    let mut bytes = Zeroizing::new(vec![0u8; len]);
    pipe.read_exact(&mut bytes)?;
    validate_password(std::str::from_utf8(&bytes).map_err(|_| anyhow!("SSH 密码无效"))?)?;
    pipe.write_all(&[1])?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prompts_are_password_only() {
        assert!(prompt_matches(
            "builder@127.0.0.1's password: ",
            "builder",
            "127.0.0.1"
        ));
        for x in [
            "Enter passphrase for key '/x': ",
            "Are you sure you want to continue connecting? ",
            "builder@evil.example's password: ",
            "Password: ",
            "builder@127.0.0.1's password:\n",
        ] {
            assert!(!prompt_matches(x, "builder", "127.0.0.1"));
        }
    }
    #[test]
    fn credentials_are_bound_and_encrypted() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut cfg = Config::default();
        cfg.host = "127.0.0.1".into();
        cfg.port = 2222;
        cfg.user = "builder".into();
        save(dir.path(), &cfg, "a test password, not a real credential")?;
        assert!(has(dir.path(), &cfg));
        assert_eq!(
            load(dir.path(), &cfg)?.as_str(),
            "a test password, not a real credential"
        );
        let path = location(dir.path(), false)?.unwrap();
        let encrypted = fs::read(&path)?;
        assert!(!encrypted.windows(15).any(|w| w == b"a test password"));
        cfg.port = 22;
        assert!(!has(dir.path(), &cfg));
        cfg.port = 2222;
        cfg.host = "elsewhere".into();
        assert!(!has(dir.path(), &cfg));
        cfg.host = "127.0.0.1".into();
        cfg.user = "other".into();
        assert!(!has(dir.path(), &cfg));
        clear(dir.path())?;
        assert!(!has(dir.path(), &cfg));
        Ok(())
    }
    #[test]
    fn refuses_control_chars_and_bad_fields() {
        assert!(validate_password("bad\npassword").is_err());
        assert!(validate_password("").is_err());
        assert!(validate_password("bad\0password").is_err());
        assert!(validate_password("bad\rpassword").is_err());
        assert!(validate_password(&"x".repeat(MAX_PASSWORD)).is_ok());
        assert!(validate_password(&"x".repeat(MAX_PASSWORD + 1)).is_err());
        assert!(validate_password("a fixture 密码 with spaces").is_ok());
        let mut cfg = Config::default();
        cfg.host = "host -oStrictHostKeyChecking=no".into();
        assert!(binding(&cfg).is_err());
        assert!(!valid_hex("../secret"));
    }

    #[test]
    fn corrupt_password_files_fail_closed_and_can_be_replaced() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut cfg = Config::default();
        cfg.host = "BUILD.EXAMPLE".into();
        cfg.user = "builder".into();
        save(dir.path(), &cfg, "first fixture password")?;
        cfg.host = "build.example".into();
        assert!(has(dir.path(), &cfg));
        let path = location(dir.path(), false)?.unwrap();
        let intact = fs::read(&path)?;
        fs::write(&path, &intact[..MAGIC.len()])?;
        assert!(!has(dir.path(), &cfg));
        let mut damaged = intact;
        let last = damaged.len() - 1;
        damaged[last] ^= 0x80;
        fs::write(&path, damaged)?;
        assert!(!has(dir.path(), &cfg));
        save(dir.path(), &cfg, "replacement fixture password")?;
        ensure!(
            load(dir.path(), &cfg)?.as_str() == "replacement fixture password",
            "替换的测试密码不符"
        );
        clear(dir.path())?;
        clear(dir.path())?;
        assert!(!has(dir.path(), &cfg));
        Ok(())
    }

    #[test]
    fn password_storage_rejects_non_directory_paths_without_overwriting() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cfg = Config::default();
        let base_file = dir.path().join("not-a-directory");
        fs::write(&base_file, b"preserve-base")?;
        assert!(save(&base_file, &cfg, "fixture").is_err());
        assert!(clear(&base_file).is_err());
        assert_eq!(fs::read(&base_file)?, b"preserve-base");
        let secure_file = dir.path().join("secure");
        fs::write(&secure_file, b"preserve-secure")?;
        assert!(save(dir.path(), &cfg, "fixture").is_err());
        assert!(clear(dir.path()).is_err());
        assert_eq!(fs::read(&secure_file)?, b"preserve-secure");
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn password_output_requires_a_pipe_and_writes_exact_bytes() -> Result<()> {
        use windows::Win32::System::Pipes::CreatePipe;

        assert!(write_password_pipe(HANDLE::default(), b"fixture").is_err());
        let file = tempfile::tempfile()?;
        assert!(write_password_pipe(HANDLE(file.as_raw_handle()), b"fixture").is_err());
        assert_eq!(file.metadata()?.len(), 0);

        let mut input = HANDLE::default();
        let mut output = HANDLE::default();
        unsafe { CreatePipe(&mut input, &mut output, None, 0)? };
        let input = owned(input);
        let output = owned(output);
        let fixture = "fake-only-密码";
        write_password_pipe(as_handle(&output), fixture.as_bytes())?;
        drop(output);
        let mut received = Zeroizing::new(Vec::new());
        fs::File::from(input).read_to_end(&mut received)?;
        // Do not let assertion formatting echo password-shaped values.
        ensure!(
            received.as_slice() == format!("{fixture}\n").as_bytes(),
            "管道输出与测试样本不符"
        );
        Ok(())
    }

    // Three local test-harness processes stand in for app -> ssh -> askpass.
    // No real SSH process, network connection, vault or saved credential is used.
    #[cfg(windows)]
    const MOCK_ROLE: &str = "VCMRB_ASKPASS_MOCK_ROLE";
    #[cfg(windows)]
    const MOCK_CASE: &str = "VCMRB_ASKPASS_MOCK_CASE";
    #[cfg(windows)]
    const FIXTURE_PASSWORD: &str = "fake-pipe-test-only-密码";

    #[cfg(windows)]
    fn mock_command(role: &str, case: &str) -> Result<Command> {
        let test = match role {
            "parent" => "ssh_login::tests::mock_ssh_parent",
            "helper" => "ssh_login::tests::mock_askpass_child",
            _ => bail!("未知测试进程"),
        };
        let mut command = Command::new(std::env::current_exe()?);
        command
            .args([
                "--exact",
                test,
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(MOCK_ROLE, role)
            .env(MOCK_CASE, case)
            .env_remove(HELPER_ENV)
            .env_remove("SSH_ASKPASS_PROMPT")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x0800_0000);
        Ok(command)
    }

    #[cfg(windows)]
    fn wait_mock(child: &mut Child) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            if let Some(status) = child.try_wait()? {
                ensure!(status.success(), "本地 SSH 提示测试进程失败");
                return Ok(());
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
        bail!("本地 SSH 提示测试超时")
    }

    #[cfg(windows)]
    #[test]
    fn authenticated_pipe_round_trip_uses_only_mock_processes() -> Result<()> {
        for case in ["roundtrip", "wrong-prompt", "wrong-parent"] {
            let mut cfg = Config::default();
            cfg.host = "127.0.0.1".into();
            cfg.user = "builder".into();
            cfg.port = 2222;
            let server =
                AskpassServer::with_secret(&cfg, Zeroizing::new(FIXTURE_PASSWORD.to_owned()))?;
            let mut command = mock_command("parent", case)?;
            command
                .env(PIPE_ENV, &server.name)
                .env(NONCE_ENV, &server.nonce);
            let mut child = command.spawn()?;
            let pid = child.id();
            let handle = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            {
                Ok(handle) => owned(handle),
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(error.into());
                }
            };
            let broker = thread::spawn(move || server.serve(pid, handle));
            let result = wait_mock(&mut child);
            broker
                .join()
                .map_err(|_| anyhow!("本地提示通道测试线程失败"))?;
            result?;
        }
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "Launched only by the isolated askpass protocol test"]
    fn mock_ssh_parent() -> Result<()> {
        if std::env::var(MOCK_ROLE).as_deref() != Ok("parent") {
            return Ok(());
        }
        let case = std::env::var(MOCK_CASE)?;
        let mut child = mock_command("helper", &case)?.spawn()?;
        wait_mock(&mut child)
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "Launched only by the isolated askpass protocol test"]
    fn mock_askpass_child() -> Result<()> {
        if std::env::var(MOCK_ROLE).as_deref() != Ok("helper") {
            return Ok(());
        }
        let case = std::env::var(MOCK_CASE)?;
        let expected_parent = if case == "wrong-parent" {
            "not-the-running-test-image".to_owned()
        } else {
            current_exe_name()?
        };
        let prompt = if case == "wrong-prompt" {
            "builder@elsewhere.invalid's password: "
        } else {
            "builder@127.0.0.1's password: "
        };
        let result = receive_secret(prompt, &expected_parent);
        match case.as_str() {
            "roundtrip" => ensure!(
                result?.as_slice() == FIXTURE_PASSWORD.as_bytes(),
                "测试样本接收错误"
            ),
            "wrong-prompt" | "wrong-parent" => {
                ensure!(result.is_err(), "无效测试请求不应收到密码")
            }
            _ => bail!("未知测试场景"),
        }
        Ok(())
    }
}
