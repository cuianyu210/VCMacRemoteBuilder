use crate::Config;
use anyhow::{Context, Result};
use std::process::{Child, Command, Stdio};
#[cfg(not(test))]
use std::{os::windows::process::CommandExt, path::PathBuf};
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}
fn remote(cfg: &Config, bootstrap: Option<&str>) -> String {
    let mut s = r#"umask 077
cd "$HOME" || exit 70
[ "$(/usr/bin/uname -s)" = Darwin ] || { echo 'Expected macOS' >&2; exit 71; }
kit="$HOME"/"#
        .to_owned()
        + &quote(&cfg.devkit)
        + r#"
[ -r "$kit/activate.zsh" ] || { echo "Cannot read $kit/activate.zsh (path / Documents permission)" >&2; exit 72; }
source "$kit/activate.zsh" </dev/null >&2 || exit 73
command -v node >/dev/null || { echo 'DevKit node not found' >&2; exit 74; }
"#;
    if let Some(js) = bootstrap {
        s.push_str("exec node -e ");
        s.push_str(&quote(js));
    } else {
        s.push_str(
            r#"set -e
id -un
/usr/bin/sw_vers -productVersion
/usr/bin/uname -sm
node --version
if [[ -d /Applications/Xcode.app/Contents/Developer ]]; then
  export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
  /usr/bin/xcodebuild -version || echo 'Xcode not ready'
  /usr/bin/xcodebuild -showsdks | /usr/bin/grep -E 'iphoneos|macosx' || true
else
  echo 'Check Xcode path before packaging Apple apps.'
fi
for t in cmake ninja cargo rustc; do
  if command -v "$t"; then "$t" --version || true; else echo "$t: not installed (optional)";fi
done
echo 'DevKit ready'
"#,
        );
    }
    format!("/bin/zsh -f -c {}", quote(&s))
}
#[cfg(not(test))]
pub fn spawn(cfg: &Config, bootstrap: Option<&str>) -> Result<Child> {
    let ssh = PathBuf::from(std::env::var_os("SystemRoot").context("无法定位 Windows 系统目录")?)
        .join("System32/OpenSSH/ssh.exe");
    anyhow::ensure!(
        ssh.is_file(),
        "未找到 Windows OpenSSH 客户端，请从 Windows 可选功能安装。"
    );
    let mut c = Command::new(ssh);
    c.args([
        "-F",
        "none",
        "-T",
        "-p",
        &cfg.port.to_string(),
        "-o",
        "ConnectTimeout=10",
        "-o",
        "ForwardAgent=no",
        "-o",
        "ClearAllForwardings=yes",
        "-o",
        "UpdateHostKeys=no",
        "-o",
        "ServerAliveInterval=15",
        "-o",
        "ServerAliveCountMax=4",
        "-o",
        "NumberOfPasswordPrompts=1",
    ]);
    if cfg.batch {
        c.args(["-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes"]);
        c.creation_flags(0x0800_0000); // No console: key-only.
    } else {
        c.args([
            "-o",
            if bootstrap.is_none() {
                "StrictHostKeyChecking=ask"
            } else {
                "StrictHostKeyChecking=yes"
            },
        ]);
        // Only OpenSSH owns the prompt. The app never receives key strokes or credentials.
        if unsafe { windows::Win32::System::Console::GetConsoleCP() } == 0 {
            c.creation_flags(0x0000_0010); // CREATE_NEW_CONSOLE
        }
    }
    c.arg(format!("{}@{}", cfg.user, cfg.host))
        .arg(remote(cfg, bootstrap))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("未能启动系统 OpenSSH")
}
#[cfg(test)]
pub fn spawn(_cfg: &Config, bootstrap: Option<&str>) -> Result<Child> {
    let root = std::env::var("MACBUILD_TEST_HOME")?;
    anyhow::ensure!(!root.is_empty());
    let code = "require('node:os').homedir=()=>process.env.MACBUILD_TEST_HOME;".to_owned()
        + bootstrap.context("test transport needs bootstrap")?;
    Ok(Command::new("node")
        .args(["-e", &code])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?)
}
#[cfg(test)]
#[test]
fn quote_devkit_command() {
    let cmd = remote(&Config::default(), Some("require('node:fs');"));
    assert!(cmd.starts_with("/bin/zsh -f -c 'umask 077"));
    assert!(cmd.contains("DevKit"));
    assert!(cmd.contains("exec node -e "));
}
