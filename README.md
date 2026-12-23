# VCMacRemoteBuilder

[English](README.md) · [简体中文](README.zh-CN.md)

Build and package Apple apps from Windows, with a Mac doing the actual work. **VC stands for V.Chord.Yu.** The Rust client is one executable: choose a project, watch the build log, and retrieve the app package.

## A good companion: [Reims-Go](https://github.com/Nwflower/Reims-Go)

For an editor and macOS build VM on the same Windows PC, we recommend **Reims-Go**. Its **Connection → SSH** panel makes the forwarded address easy to find. A physical Mac reachable over SSH works too.

Our earlier Reims-Go tests built both C++20 and Rust examples for **ARM64 / macOS 13.0** and **Intel / macOS 14.0**. We checked the architecture and deployment target of all four returned binaries and ran the two Intel builds on the guest. Those results cover the C++/Rust workflow, not iOS signing or App Store distribution.

Thanks to **Nwflower and the Reims-Go contributors** for making this setup convenient. If it helps you too, consider [giving Reims-Go a star](https://github.com/Nwflower/Reims-Go).

For v1.2, Xcode 26.6 in an Intel Reims-Go guest produced verified ARM64 and Intel DMGs, a visible Intel app preview, and an unsigned iPhoneOS ARM64 bundle. The demo was not signed for an iPhone or tested on a physical device. These packaging results are separate from the v1.3 debugging workflow.

## Download

**[VCMacRemoteBuilder.exe](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/latest/download/VCMacRemoteBuilder.exe)** · [SHA-256 checksum](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/latest/download/VCMacRemoteBuilder.exe.sha256) · [v1.3.0 release](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/tag/v1.3.0)

This is an **unsigned Windows x64 executable**. Download from this repository, compare the published checksum, and decide whether you trust the binary before running it. A checksum is not a code-signing certificate.

```powershell
Get-FileHash .\VCMacRemoteBuilder.exe -Algorithm SHA256
```

The interface is in Simplified Chinese. Windows needs **OpenSSH Client** and **Microsoft Edge WebView2 Runtime**; it does not need Python, Node.js, Rust, or a directory of companion scripts to run the release.

## Choose the output you need

| Mode | Result | Requirements |
|---|---|---|
| **macOS app** (`macapp`, default) | Xcode `.app` and a verified compressed `.dmg` | Full Xcode, macOS SDK, a shared scheme |
| **Signed iOS app** (`ios`) | Exported `.ipa`, checked for device platform and team signature | Full Xcode, iPhoneOS SDK, valid project signing, certificates/profiles, and `ExportOptions.plist` |
| **iOS build check** (`ioscheck`) | Unsigned iPhoneOS `.app` and `-unsigned.zip` | Full Xcode and iPhoneOS SDK; for build validation |
| **CMake / Cargo / Ninja** | Executables, libraries, or selected build outputs | The chosen build system and toolchain |

**An unsigned ZIP is not an IPA and cannot be installed on an iPhone or iPad.** Signed export must succeed; the app does not substitute an unsigned package when signing fails. It does not upload to App Store Connect, install on physical devices, or notarize macOS apps.

For macOS, select ARM64 or Intel and a minimum OS version. iOS **packaging** targets **ARM64 devices**, not the simulator or Mac Catalyst; leave the minimum iOS version empty to use the project setting. A deployment target cannot make incompatible dependencies work on older systems.

## Prepare the Mac

1. Enable **System Settings → General → Sharing → Remote Login** for the build account.
2. Install full **Xcode**, launch it once, accept the license, and finish installing the required platform components. Select Xcode as the developer directory, not Command Line Tools.
3. Install **Node.js 24** and provide a noninteractive `activate.zsh` that puts it on `PATH`. Xcode-only builds do **not** require CMake, Ninja, Cargo, or Zig.
4. For signed iOS export, configure the project's team and signing on the Mac first. Use an `ExportOptions.plist` appropriate to that Xcode version and distribution method.

Check Xcode on the Mac:

```zsh
xcode-select -p
xcodebuild -version
xcodebuild -showsdks
```

Public defaults are `127.0.0.1:2222`, user `builder`, and DevKit directory `DevKit` relative to the Mac user's home. Change them to your actual address and account. A physical Mac usually uses its own hostname/IP and port 22.

This optional example creates an activation file **only if it does not already exist**. It does not install tools:

```zsh
mkdir -p "$HOME/DevKit"
if [[ ! -e "$HOME/DevKit/activate.zsh" && ! -L "$HOME/DevKit/activate.zsh" ]]; then
  cat > "$HOME/DevKit/activate.zsh" <<'ZSH'
export PATH="/opt/homebrew/bin:/usr/local/bin:$HOME/.cargo/bin:$PATH"
ZSH
fi
/bin/zsh -f -c 'source "$HOME/DevKit/activate.zsh" </dev/null; node --version; xcrun --find xcodebuild'
```

Every SSH job sources this file with `/bin/zsh -f`. Do not put prompts, interactive shells, or installers in it. Existing shell startup files and global developer settings are not rewritten.

## Build and package

1. Run `VCMacRemoteBuilder.exe`, enter the connection settings, and click **检查连接** (Check connection). Compare a new host's fingerprint before accepting it. Password entry belongs to OpenSSH; the app does not store passwords.
2. Choose the **folder containing your project**, then **上传清单** (Preview files). In settings, specify a relative `.xcworkspace` or `.xcodeproj` path if discovery is ambiguous.
3. Select a shared **Scheme**, or leave it empty for automatic selection. Choose the output mode, configuration, and platform settings. For signed IPA, set the relative export-plist path; its default is `ExportOptions.plist`.
4. Click **构建并打包** (Build and package). Logs stream to the window. After success, open the result folder for the returned archive, extracted files, and report.

**载入示例** loads **BuildCheck**, a real Xcode project with a shared `BuildCheck` scheme and an Objective-C++/C++20 app. It selects `macapp` / Release. Switch to `ioscheck` to check its unsigned device build. The sample does not supply a signing team or distribution credentials for IPA export.

CMake, Cargo, and standalone Ninja remain available. Their **Auto** mode checks `CMakeLists.txt`, `Cargo.toml`, then `build.ninja`; it does not select Xcode projects. For Rust macOS targets, activate the Mac environment and install the required standard libraries:

```zsh
rustup target add aarch64-apple-darwin
rustup target add x86_64-apple-darwin
```

## Preview, source debugging, and runtime logs

The three runtime actions are separate from packaging and are available for the Xcode modes:

| Action | What it does |
|---|---|
| **预览** — Preview | Builds a separate Debug app and launches it on the Mac desktop or in iOS Simulator. |
| **调试** — Debug | Starts an LLDB session; stopped events populate the source location, locals, and stack in **调试现场**. |
| **运行日志** — Runtime logs | Runs the Debug app and streams its output for a bounded observation session, without starting an interactive debugger. |

For both `ios` and `ioscheck`, these actions use **iOS Simulator, never a connected iPhone or iPad**. The worker creates or reuses an app-managed simulator; install a compatible iOS Simulator runtime in Xcode first. Simulator builds are distinct from the device app/IPA used for packaging.

Log in to the Mac graphical desktop with the SSH account. Mac preview/debugging needs a runnable host-architecture build; the Debug configuration must include usable symbols. If macOS requests developer-tool authorization, resolve that on the Mac. A failed launch or denied debugger attachment is reported as an error, not a successful preview.

Open **调试现场** before starting to optionally enter a source path relative to the project root and a line number, for example `BuildCheck.mm` and `33`. During a stop, inspect the returned source, current position, locals, and stack; use **继续**, **单步跳过**, **单步进入**, **跳出**, **暂停**, or **设断点**. Missing source or optimized-out variables can limit what LLDB reports. The UI does not accept arbitrary LLDB commands or expressions.

**Try it:** load the example and set the file and line above. Start debugging, then press **F5** at main. After line 33 is hit, use **F10** (step over), **F11** (step into) and **Shift+F11** (step out). Click a line number to populate the breakpoint controls, then confirm with **设断点**. Sessions are bounded: 5 minutes for debugging, 60 seconds for logs and 12 seconds of startup output for preview. Objective-C method frames show source and stack only to avoid an Xcode 26 LLDB object-inspection issue.

**停止** asks the debugger to end cleanly. If it remains unresponsive, **强制取消** becomes available after five seconds and closes the current SSH task. Debugging does not publish a new distributable archive or replace the last successful package. To make a DMG or signed IPA, finish the runtime session and use **构建并打包**.

## Sync, results, and VS Code

Only build **trusted projects**: Xcode build phases and other build scripts execute under the Mac account. The separate build directory is not a security sandbox. Preview first; exclusions are not a complete secret scanner.

Sync sends changed files in full, preserves unchanged timestamps, and removes deleted source files from the dedicated mirror. It is not a watcher or block-delta transfer. Add UTF-8 `.macbuildignore` patterns for exclusions; `.gitignore` is not read and `!` reinclusion is unsupported. Source links/reparse points are rejected; use LF for shell scripts.

Settings and workspace snapshots stay at `%LOCALAPPDATA%\WinMacBuild\Desktop` **for compatibility with earlier releases**. Default results are under its `Results` directory. Remote caches stay at `~/Library/Caches/WinMacBuild-v1`. Failed builds or transfers do not replace the last successful result. The tar archive preserves macOS links and permissions; Windows extraction skips links.

**用 VS Code 打开** creates a separate workspace with a settings snapshot and **Ctrl+Shift+B** task. It does not replace the project's `.vscode`. Reopen it from the app after changing settings or moving the EXE. After upgrading, review saved modes: an older Auto setting does not silently become Xcode mode.

## Build from source

Use Windows x64, the Rust MSVC toolchain, and Visual Studio C++ Build Tools. The icon is embedded at build time.

```powershell
cargo build --release --locked
```

Output: `target\release\VCMacRemoteBuilder.exe`. For tests, use **Developer PowerShell for Visual Studio** with Node.js, CMake, Ninja, Cargo, and `tar` on `PATH`:

```powershell
cargo test --release --locked -- --nocapture
```

Local tests cover protocol and artifact checks; they do not prove a specific Mac SDK, signing identity, or distribution configuration works. Test those on your Mac before distributing an app.

## License

[GNU GPL v3](LICENSE), `GPL-3.0-only`.
