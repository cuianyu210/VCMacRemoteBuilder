# VCMacRemoteBuilder

[Download v1.5.0 for Windows x64](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/download/v1.5.0/VCMacRemoteBuilder.exe) · [Release notes](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/tag/v1.5.0) · [Chinese documentation](README.zh-CN.md)

**Edit on Windows. Let the Mac deal with Xcode's moods.**

VCMacRemoteBuilder lets you edit Apple projects on Windows and build them on a Mac over SSH. It syncs changed files, streams build output and brings the finished artifacts back to Windows.

The interface is currently in Simplified Chinese.

## Supported workflows

| Task | Result |
| --- | --- |
| macOS application | APP bundle and verified DMG for Intel or Apple Silicon |
| iOS application | Signed IPA using the project's signing configuration |
| iOS build check | Unsigned app bundle in a ZIP; device installation requires signing |
| Simulator preview | Debug build on a project-owned iPhone Simulator |
| Device deployment | Development-signed Debug build after device and app confirmation |
| macOS and iOS Simulator debugging | LLDB breakpoints, continue, step over, step into and step out |
| General projects | CMake, Ninja and Cargo builds |

Device installation and IPA export use the project's signing configuration. Manual build workflows do not require an AI key.

## Recommended Mac VM

We recommend [Reims-Go](https://github.com/Nwflower/Reims-Go) for running a Mac VM on Windows. Its SSH panel shows the forwarded address. We used an Intel macOS guest to verify DMG builds for both Mac architectures, macOS preview and an iOS Simulator build. Thanks to Nwflower and the Reims-Go community for maintaining it.

A separate Mac works over the same SSH connection.

## v1.5.0 change log

### Added

- Conversation panel with a pixel-art assistant.
- OpenAI, Claude, DeepSeek, Doubao and custom relay profiles.
- Chat Completions, Responses and Anthropic Messages protocols.
- Streaming replies and encrypted history scoped by project and endpoint.
- Optional remembered Mac password protected by Windows DPAPI and bound to host, port and username.
- Operation cards with previews, cancellation, visible state changes and parameter restore.
- Opt-in sanitized log excerpts for AI diagnosis.
- SwiftUI debug compatibility through the debug-only Xcode setting ENABLE_DEBUG_DYLIB=NO.

### Fixed

- Assistant requests no longer conflict with build controls.
- Changing the output folder no longer interrupts an active build.
- Switching projects resets the previous scheme, project path, export settings and artifact hint.
- Switching installation mode or device clears the previous provisioning and registration consent.
- You can ask how to fix invalid build settings before retrying the operation.
- A recoverable breakpoint error leaves the paused LLDB session ready to retry.
- Device installation status no longer shows duplicate prompts when events arrive late.

### Verification

- 54 Rust tests passed; 2 isolated SSH helper entry points are intentionally ignored.
- 73 WebView2 interaction checks passed.
- macOS Intel LLDB session passed five stops and clean shutdown.
- iOS Simulator LLDB session passed five stops and clean shutdown.
- Reims-Go builds produced Intel and Apple Silicon DMGs and an unsigned iOS ARM64 check package; incremental sync and remembered-password login were also verified.
- Windows release and GitHub Actions publication passed.

### Known limitations

- Physical iPhone debugging and installation require a device visible to Xcode, Developer Mode and valid Apple signing.
- Flutter, React Native, Unity, Unreal, watchOS, tvOS and visionOS do not have dedicated project orchestration.
- CocoaPods and Swift Package Manager dependencies must be prepared by the project or Xcode.
- SwiftUI and other projects need usable debug symbols and compatible SDKs.
- Provider tests use local mock gateways, so compatibility may vary across relay services.

## Prepare the hosts

### Windows

Install the Windows OpenSSH Client and Microsoft Edge WebView2 Runtime. The release does not require Python, Node.js, Rust or VS Code on Windows. The executable is unsigned; compare its SHA-256 value with the checksum file attached to the release.

### Mac

Enable Remote Login for the build account. Install Xcode, open it once, and add the SDKs and Simulator runtimes required by the project. Install Node.js 24 for the embedded worker. CMake, Ninja and Cargo are only needed for projects that use them.

The application loads `~/DevKit/activate.zsh` in a noninteractive shell. Set `PATH` and, if needed, `DEVELOPER_DIR` there. Check the environment on the Mac with `xcodebuild -version`, `xcodebuild -showsdks` and `node --version` after sourcing the file.

The default connection values are 127.0.0.1:2222, user builder and DevKit directory DevKit relative to the Mac user's home. Change them in the settings panel. A separate Mac normally uses its hostname and port 22.

## SSH login

The settings panel provides three modes:

| Mode | Behavior |
| --- | --- |
| Ask each time | OpenSSH prompts for the password in its own window |
| Remember password | The application stores one encrypted password for the selected host, port and user |
| Existing SSH key only | Uses the default SSH key location or ssh-agent |

For the first connection, use interactive login, run the connection check and verify the host fingerprint. Remembered-password and key-only modes require a trusted host.

Remembered-password mode supports standard SSH password authentication, but not MFA, keyboard-interactive prompts or private-key passphrases. Windows DPAPI encrypts the password for the current Windows account.

## Assistant and privacy

The assistant can answer questions about the app and request supported operations, including settings, sync, builds, installs, previews, logs and debugging. Each action shows its project and settings before it runs; you can cancel it, and higher-impact actions ask for confirmation. Opening a saved conversation does not repeat its actions.

The app stores one AI connection profile at a time. API keys are encrypted with Windows DPAPI. Remote endpoints must use HTTPS; HTTP is allowed for loopback gateways. A connection test sends a real model request and may use your provider quota.

Log excerpts are optional. Review the sanitized preview before sending; source files, credentials, signing files, device identifiers and debugger locals are not attached automatically. The app keeps up to 30 encrypted conversations per project and endpoint. You can delete conversations or clear local history.

## Build, install and debug

Drop in a project folder or load the embedded BuildCheck example. Select the scheme, architecture, minimum OS and upload list in the build options. If a project contains multiple Xcode workspaces or projects, set the relative workspace or project path in settings. Press Ctrl+Shift+B to build.

The iOS installation panel opens in Simulator mode. It creates or reuses a simulator for the project and can launch the app after installation.

For a physical iPhone or iPad, the Mac must see the device in Xcode. Pair and trust it, enable Developer Mode, and configure development signing on the Mac. Then refresh the device list, select the device and review the app, Team ID and Bundle ID before confirming installation. Provisioning updates and device registration are off by default and require confirmation.

Signed IPA export uses the project's `ExportOptions.plist` and a local output folder. App Store Connect upload is not included. macOS DMGs are not automatically notarized.

Preview, runtime logs and debugging use separate Debug builds. iOS debugging runs in Simulator. Keep debug symbols available on the Mac.

For the embedded BuildCheck project, set BuildCheck.mm line 33 as the first source breakpoint. F5 continues, F10 steps over, F11 steps into and Shift+F11 steps out.

## Storage and other build systems

Xcode build phases and project scripts run as the Mac build account. Only build projects you trust.

Changed files are uploaded to a dedicated Mac mirror; unchanged files are skipped. There is no background watcher or reverse sync. Use UTF-8 glob rules in `.macbuildignore` to exclude files; negation rules are unsupported. Review the upload list before a build.

Windows settings, workspaces and default results are stored under the local application data directory. Mac caches are stored under `~/Library/Caches/WinMacBuild-v1`. A failed build does not replace the last successful result. The VS Code shortcut creates a separate workspace with its own settings snapshot.

General project detection checks `CMakeLists.txt`, `Cargo.toml` and `build.ninja` in that order. CMake uses Ninja. The worker uses Zig when available, otherwise Apple Clang. Cargo targets must be installed on the Mac, for example `rustup target add aarch64-apple-darwin`. Check that dependencies support the selected minimum OS.

## Build from source

Use Visual Studio Developer PowerShell with Rust MSVC, the Windows SDK and Visual C++ tools.

    cargo test --release --locked
    cargo build --release --locked

The executable is `target/release/VCMacRemoteBuilder.exe`.

## License

[GNU GPL v3](LICENSE), GPL-3.0-only.
