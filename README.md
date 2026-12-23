# MacRemoteBuilder

[English](README.md) · [简体中文](README.zh-CN.md)

A single-file Windows desktop app for building macOS projects over SSH. Edit locally, choose a Mac target, and get the build results back without managing a folder of helper scripts.

## Recommended VM for Windows: [Reims-Go](https://github.com/Nwflower/Reims-Go)

If you want to keep your editor and your macOS build machine on the same Windows PC, **we recommend [Reims-Go](https://github.com/Nwflower/Reims-Go)**. One detail we especially appreciate is its **Connection → SSH** panel. It shows the forwarded address, so you can point MacBuild at the VM without looking up the guest IP or exposing SSH to the whole LAN.

We tested this setup on an Intel macOS guest. Both the C++20 and Rust examples built for **ARM64 (macOS 13.0)** and **Intel (macOS 14.0)**. We checked the architecture and deployment target in all four returned binaries and ran the two Intel builds on the guest.

Thanks to **Nwflower and the Reims-Go contributors** for making this workflow so convenient. If you find it useful too, [give Reims-Go a star](https://github.com/Nwflower/Reims-Go). A physical Mac reachable over SSH works as well.

## Download

**[Download MacBuild.exe](https://github.com/cuianyu210/MacRemoteBuilder/releases/latest/download/MacBuild.exe)** · [SHA-256 checksum](https://github.com/cuianyu210/MacRemoteBuilder/releases/latest/download/MacBuild.exe.sha256) · [v1.1.0 release](https://github.com/cuianyu210/MacRemoteBuilder/releases/tag/v1.1.0)

The Windows x64 executable is unsigned. Download it from this repository, check its checksum, and decide whether you trust it before running it. A matching checksum checks the download against the published file; it is not a code-signing certificate.

```powershell
Get-FileHash .\MacBuild.exe -Algorithm SHA256
```

## What it does

- Builds **CMake + Ninja**, **Cargo workspaces**, and standalone **Ninja** projects.
- Selects **Apple Silicon (`arm64`)** or **Intel (`x86_64`)**, a minimum macOS version, and Debug or Release.
- Uploads changed source files, preserves unchanged file timestamps, and mirrors source deletions.
- Streams build logs and downloads artifacts after a successful build, with SHA-256 verification.
- Checks returned Mach-O artifacts against the requested architecture and deployment version.
- Creates a separate VS Code workspace with a **Ctrl+Shift+B** build task.

The interface is in Simplified Chinese. The Windows client is written in Rust. Its UI and remote worker are embedded in the executable; Windows does not need Python, Node.js, or Rust to run the app.

## Requirements

**Windows:** x64 Windows with Microsoft Edge WebView2 Runtime and the Windows OpenSSH Client installed. VS Code is optional.

**Mac:** SSH Remote Login, Node.js 24, CMake, Ninja, and the toolchain required by your project. C/C++ needs a suitable compiler and SDK; Rust needs Cargo and the selected Apple target's standard library. Apple Command Line Tools or Xcode may be required. Zig is supported when available in the activated environment.

The selected minimum OS is a build setting, not a promise that every dependency supports it. ARM64 requires macOS 11.0 or later; Intel targets must be 10.12 or later. Compiler and dependency requirements may be newer. Targets are macOS only, not iOS or other Apple platforms.

## Set up the Mac once

1. Enable **System Settings → General → Sharing → Remote Login**, allowing your build account.
2. Ensure SSH reaches that account. For a VM, configure its host-to-guest SSH forwarding first.
3. Make the build tools available through a noninteractive activation script.

Public defaults are `127.0.0.1:2222`, user `builder`, and DevKit directory `DevKit` relative to the Mac user's home. Change them in the app to match your machine. A separate physical Mac normally needs its own hostname or IP and SSH port.

Here is a minimal activation file for tools already installed on the Mac. It **does not overwrite** an existing file or install any tools:

```zsh
mkdir -p "$HOME/DevKit"
if [[ ! -e "$HOME/DevKit/activate.zsh" ]]; then
  cat > "$HOME/DevKit/activate.zsh" <<'ZSH'
export PATH="/opt/homebrew/bin:/usr/local/bin:$HOME/.cargo/bin:$PATH"
ZSH
fi
/bin/zsh -f -c 'source "$HOME/DevKit/activate.zsh" </dev/null; node --version; cmake --version; ninja --version; cargo --version'
```

For Rust, install whichever target you will build. Run these on the Mac after activating its environment:

```zsh
source "$HOME/DevKit/activate.zsh"
rustup target add aarch64-apple-darwin
rustup target add x86_64-apple-darwin
```

The app sources `activate.zsh` for each SSH job using `/bin/zsh -f`; it does not change shell startup files. Keep this script noninteractive and free of password prompts.

## Build a project

1. Run `MacBuild.exe`, enter your SSH and DevKit settings, and choose **检查连接** (Check connection).
2. For a new host, compare the SSH fingerprint with the Mac's host key before accepting it. Password prompts belong to Windows OpenSSH; the app does not store passwords. Key-only mode uses your existing SSH credentials.
3. Choose a project folder, or select **载入示例** (Load example). Use **预览文件** to review the upload list.
4. Choose the build system, architecture, minimum OS, and build configuration. Click **开始编译** (Build).
5. Click **打开产物目录** (Open results) when the build finishes. It contains the archive, extracted files, and a result report; logs are saved separately beside the result.

Automatic detection checks the project root for `CMakeLists.txt`, then `Cargo.toml`, then `build.ninja`. Standalone Ninja rules must honor `CC`, `CXX`, or `MACBUILD_ARCH` for cross-architecture builds. The app verifies returned Mach-O files rather than assuming the rule used the requested target.

Custom artifact paths are relative to the remote build directory. Use them when automatic discovery cannot identify the outputs you want. macOS executables will not run on Windows. The archive preserves macOS links and permissions; the Windows extraction skips symbolic links.

## Source sync, storage, and trust

Only run trusted projects: build scripts execute on the Mac under the SSH account. The remote work directory is isolated for organization, **not a security sandbox**.

Common build directories, version-control data, and credential filenames are excluded. These filters are not a complete secret scanner and do not read `.gitignore`. Review the preview and add a UTF-8 `.macbuildignore` to the project for additional exclusions; glob patterns are supported, but `!` reinclusion is not. Source links and reparse points are rejected. Keep shell scripts in LF format.

Sync runs before a build or when requested; it is not a background watcher. Changed files are transferred in full, not as block-level patches. Mac-side changes are not copied back to the source project.

Settings, examples, logs, results, and workspace snapshots live under `%LOCALAPPDATA%\WinMacBuild\Desktop` unless you choose another result folder. Remote source and build caches live under `~/Library/Caches/WinMacBuild-v1`. A failed build or download does not replace the last successful result.

The VS Code action creates a workspace outside your project without replacing `.vscode/tasks.json`. Each workspace uses a saved settings snapshot; reopen it from the app after changing targets or connection settings. Keep the executable at a stable path, or reopen the workspace from its new location.

## Build from source

Use Windows x64 with the Rust MSVC toolchain and Visual Studio C++ Build Tools. The icon is embedded during compilation.

```powershell
cargo build --release --locked
```

The executable is `target\release\macbuild.exe`. To run the tests, open **Developer PowerShell for Visual Studio** with Node.js, CMake, Ninja, and Cargo on `PATH`:

```powershell
cargo test --release --locked -- --nocapture
```

Tests include local worker-protocol and build fixtures; they do not require access to your Mac. Compilation and local tests alone do not prove a particular remote toolchain or project works.

## License

GNU General Public License, version 3. See [LICENSE](LICENSE). This repository retains the inherited GPLv3 licensing.
