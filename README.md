# VCMacRemoteBuilder

[Download for Windows x64](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/latest/download/VCMacRemoteBuilder.exe) · [Release notes](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/tag/v1.4.0) · [Chinese documentation](README.zh-CN.md)

Edit on Windows. Build, run and debug on a Mac.

VCMacRemoteBuilder is a single Windows executable that sends your changes to a Mac over SSH. Xcode runs on the Mac, so the project uses the Mac's SDKs, signing identities and simulators. You see the build log in Windows and get the finished package back there.

**VC** stands for **V.Chord.Yu**, the author's online name.

## One PC, two operating systems

If you'd like to keep both halves of this workflow on the same Windows PC, we recommend [Reims-Go](https://github.com/Nwflower/Reims-Go). Our favorite detail is the SSH panel: it shows the forwarded address, so you can connect without tracking the guest's IP or opening SSH to the rest of your network.

We used an Intel macOS guest in Reims-Go to build Intel and Apple Silicon disk images, preview the Intel app and run the iOS example in Simulator. Thanks to Nwflower and the contributors who made that possible. If it works well for you too, consider [giving Reims-Go a star](https://github.com/Nwflower/Reims-Go).

A separate Mac works just as well. Use its hostname and SSH port instead.

## Pick the right workflow

| Goal | What to use | What you get |
| --- | --- | --- |
| Try an iOS app without a phone | Install on iOS, then Simulator | A Debug build installed on a dedicated simulated iPhone on the Mac |
| Run on your own iPhone or iPad | Install on iOS, then Physical Device | A development-signed Debug app installed on the device you confirm |
| Distribute a macOS app | macOS app | An `.app` bundle and a verified `.dmg` for Intel or Apple Silicon |
| Export an iOS app | Signed iOS app | An `.ipa` exported by Xcode using your project's signing settings and export options |
| Check that an iOS project compiles | iOS build check | An unsigned device `.app` in a ZIP, **not an installable app** |
| Build a command-line tool or library | CMake, Cargo or Ninja | The selected executable, library or custom output |

The two install options build from **source**. Neither installs an arbitrary IPA or converts a ZIP into an installable package. A simulator build and an iPhone build target different platforms, even when both use ARM64.

## Set up the build host

**On Windows**, run [VCMacRemoteBuilder.exe](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/latest/download/VCMacRemoteBuilder.exe). You need the Windows OpenSSH Client and Microsoft Edge WebView2 Runtime. You don't need Python, Rust, Node.js or VS Code on Windows to use the release.

The executable is unsigned. Compare `Get-FileHash .\VCMacRemoteBuilder.exe -Algorithm SHA256` with the [published checksum](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/latest/download/VCMacRemoteBuilder.exe.sha256).

**On the Mac:**

1. Enable Remote Login under **System Settings > General > Sharing** for the build account.
2. Install Xcode, open it once and finish setup. Install the SDKs and simulator runtimes your project needs. Make your project's scheme shared.
3. Install Node.js 24. The embedded build worker runs in Node on the Mac. CMake, Cargo and Ninja are optional for Xcode projects.
4. Provide a noninteractive activation script. The default location is `~/DevKit/activate.zsh`. For example, if your tools are already installed, the file might contain:

```zsh
export PATH="/opt/homebrew/bin:/usr/local/bin:$HOME/.cargo/bin:$PATH"
export DEVELOPER_DIR="/Applications/Xcode.app/Contents/Developer"
```

Check it from the Mac terminal:

```zsh
/bin/zsh -f -c 'source "$HOME/DevKit/activate.zsh" </dev/null && node --version && xcodebuild -version && xcodebuild -showsdks'
```

The desktop interface is currently in Simplified Chinese. Expand the row below the Debug and Release selector to change the architecture, deployment version or scheme, review the upload list, or sync without building. The instructions below describe controls by position and function. In the upper-right settings panel, enter the host, port, username and DevKit directory. The defaults are `127.0.0.1`, `2222`, `builder` and `DevKit`. The directory is relative to the Mac account's home. For a physical Mac the SSH port is usually 22.

Use the connection check next to settings. On first connection, compare the host fingerprint with the Mac before accepting it. Type your password only in the OpenSSH prompt. For key-only mode, configure your SSH key or agent first. The app does not save your password.

## Try the example

Use the sample link at the top of the left panel to load **BuildCheck**, a small native Xcode app written in Objective-C++. The sample uses the same source for AppKit and UIKit.

- **Mac:** Leave the first output type selected. Pick the CPU architecture and minimum macOS version, then press **Ctrl+Shift+B**. Open the results folder from the lower-right corner of the log panel.
- **Simulator:** Use the green iOS installation button. The first tab is Simulator. Leave launch enabled and start the build. The app appears in Simulator on the Mac, not in a video stream on Windows.
- **Your own project:** Drop the project folder onto the window. If it contains multiple workspaces or projects, specify the relative `.xcworkspace` or `.xcodeproj` path in settings and enter a shared scheme. Review the upload list before building.

## Install on iOS

### Simulator (default)

Log in to the Mac desktop with the same account you use for SSH. The app creates or reuses a dedicated simulator for the project. It prefers an iPhone 17 when creating a device if a compatible runtime and device type are available. It does not reset your personal simulators.

The worker builds for the simulator SDK, installs the bundle, then compares the installed bundle identifier, platform and executable hash with the build. Launch is optional. Reinstalling can replace a build with the same bundle identifier.

### Physical iPhone or iPad

The **Mac must see the device in Xcode**. Connecting a phone to Windows does not by itself make the phone available to a macOS VM. Pair and trust the device in Xcode, enable Developer Mode on the device and configure development signing on the Mac. A network connection must already be paired.

1. Open iOS installation and select the second tab. Refresh the device list and choose one available device. The app never selects a phone automatically.
2. Leave the team and bundle identifiers blank to use the project's settings. For BuildCheck, provide your own team and unique bundle identifier. The sample has no signing credentials.
3. Start the signed Debug build. Updating provisioning profiles and registering the selected device with Apple are **off by default**. Enable that option only if you want Xcode to make those changes.
4. Review the device, application, bundle identifier and signing team. Confirm to install, or cancel before the device is modified. An existing app with the same identifier may be replaced.

The worker checks the signature, profile, certificate, device eligibility and minimum OS, then rechecks the selected device. It reports installation and launch separately. Development installation does not require an IPA or an `ExportOptions.plist`.

For distribution, select **Signed iOS app** instead and supply a project-relative `ExportOptions.plist` with a local export destination. Export does not upload to App Store Connect. An export failure never produces an unsigned package disguised as an IPA. macOS disk images are not automatically notarized.

## Preview and debug

Preview, debugging and runtime logs use independent Debug builds. In iOS modes, these controls use **Simulator**, not a physical phone. The Mac desktop must be logged in. Give the app debug symbols and resolve developer-tool authorization prompts on the Mac.

For a first debugging session, load BuildCheck, open the debugger tab on the right and set a breakpoint in `BuildCheck.mm` at line `33`. Start debugging and press **F5** at `main` to continue to the breakpoint.

| Shortcut | Action |
| --- | --- |
| F5 | Continue |
| F10 | Step over |
| F11 | Step into |
| Shift+F11 | Step out |

Click a source line number to fill the breakpoint fields. The debugger displays source, locals and the call stack at each stop. Objective-C method frames omit object inspection to avoid a crash in Xcode 26's LLDB. There is no arbitrary debugger command prompt.

Preview captures the first 12 seconds of output. Runtime logs run for up to 60 seconds. Debug sessions last up to five minutes. Stop the session normally first. If it stops responding, the force-cancel option appears after five seconds and closes SSH. Check the Mac if the application exit was not confirmed.

## Source sync and results

Only build projects you trust. Build phases and scripts run as the Mac account, not in a security sandbox.

The worker uploads changed files before each build, preserves unchanged timestamps and mirrors deletions into its dedicated source copy. There is no background watcher. Mac-side edits are not synced back. The client skips common build and credential files, but does not read `.gitignore` or identify every secret. Review the file list. Add exclusions in a UTF-8 `.macbuildignore`, one glob per line. Re-inclusion with `!` is unsupported.

- Windows settings, workspaces and default results: `%LOCALAPPDATA%\WinMacBuild\Desktop`. The original folder name is retained for upgrades.
- Mac cache: `~/Library/Caches/WinMacBuild-v1`. Build caches are separated by project and target.
- A successful package includes a report and a SHA-256-checked archive. Keep the archive to preserve Mac permissions and links. A failed job does not replace the last successful result.
- The VS Code button creates a separate workspace with a **Ctrl+Shift+B** task. Reopen it from the app after changing the settings or moving the executable.

## Other build systems

Automatic detection looks for `CMakeLists.txt`, `Cargo.toml`, then `build.ninja` at the project root. CMake uses Ninja. The worker prefers Zig when available and otherwise uses Apple Clang. Standalone Ninja rules must honor the compiler and target settings. For Cargo, install the required target on the Mac with `rustup target add aarch64-apple-darwin` or `rustup target add x86_64-apple-darwin`.

The desktop client checks recognized Mach-O files for architecture, platform and minimum deployment version. Checking a binary header does not prove every dependency will work on the oldest supported OS.

## Build from source

Use a Visual Studio Developer PowerShell with the Rust MSVC toolchain, Visual C++ Build Tools and Windows SDK. The local integration tests also need Node.js, CMake, Ninja and tar.

```powershell
cargo test --release --locked
cargo build --release --locked
```

The result is `target\release\VCMacRemoteBuilder.exe`. Windows tests use a local worker transport. The separate macOS workflow tests Xcode packaging and LLDB. A physical-device test requires your own paired hardware and signing configuration.

## License

[GNU GPL v3](LICENSE) (`GPL-3.0-only`).
