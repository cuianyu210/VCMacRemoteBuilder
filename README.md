# VCMacRemoteBuilder

[Download v1.5.0 for Windows x64](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/download/v1.5.0/VCMacRemoteBuilder.exe) · [Release notes](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/tag/v1.5.0) · [Chinese documentation](README.zh-CN.md)

**Edit on Windows. Build, package and debug on a Mac.**

VCMacRemoteBuilder is a Windows desktop application for remote Apple development over SSH. It synchronizes projects to a Mac, runs the selected build system, streams logs, verifies returned artifacts and opens the result directory.

The interface is currently in Simplified Chinese. VC comes from V.Chord.Yu.

## Supported workflows

| Task | Result |
| --- | --- |
| macOS application | APP bundle and verified DMG for Intel or Apple Silicon |
| iOS application | Signed IPA using the project's signing configuration |
| iOS device build check | Unsigned APP in a ZIP; not installable on a phone |
| Simulator preview | Debug build on a project-owned iPhone Simulator |
| Device deployment | Development-signed Debug build after device and app confirmation |
| Source debugging | LLDB breakpoints, continue, step over, step into and step out |
| General projects | CMake, Ninja and Cargo outputs |

Builds start from source. The application does not accept arbitrary IPA files or turn an unsigned ZIP into a signed application. Manual workflows do not require an AI key.

## Recommended Mac VM

For a Mac build VM on Windows, we recommend [Reims-Go](https://github.com/Nwflower/Reims-Go). Its SSH panel displays the forwarded address and keeps the guest connection on the local machine.

The tested Reims-Go workflow produced Intel and Apple Silicon DMGs, previewed a macOS application and ran an iOS Simulator build from an Intel macOS guest. A separate Mac works with the same SSH workflow.

## v1.5.0 change log

### Added

- Conversation panel with the VC pixel companion.
- OpenAI, Claude, DeepSeek, Doubao and custom relay profiles.
- Chat Completions, Responses and Anthropic Messages protocols.
- Streaming replies and encrypted history scoped by project and endpoint.
- Optional remembered Mac password protected by Windows DPAPI and bound to host, port and username.
- Operation cards with previews, cancellation, visible state changes and parameter restore.
- Opt-in sanitized log excerpts for AI diagnosis.
- SwiftUI debug compatibility through the debug-only Xcode setting ENABLE_DEBUG_DYLIB=NO.

### Fixed

- Assistant dispatch no longer races manual build controls.
- Output-folder errors no longer mark an active build as failed.
- Project changes clear the previous scheme, project path, export configuration and artifact hint.
- Installation mode changes clear provisioning and device-registration permission.
- Invalid build settings no longer block questions about how to correct them.
- Recoverable breakpoint errors keep the paused LLDB session usable.
- Duplicate installation confirmations and late device events are ignored.

### Verification

- 54 Rust tests passed; 2 isolated SSH helper entry points are intentionally ignored.
- 73 WebView2 interaction checks passed.
- macOS Intel LLDB session passed five stops and clean shutdown.
- iOS Simulator LLDB session passed five stops and clean shutdown.
- Windows release and GitHub Actions publication passed.

### Known limitations

- Physical iPhone debugging and signed device installation require a paired device, Developer Mode and valid Apple signing.
- Flutter, React Native, Unity, Unreal, watchOS, tvOS and visionOS do not have dedicated project orchestration.
- CocoaPods and Swift Package Manager dependencies must be prepared by the project or Xcode.
- SwiftUI and other projects need usable debug symbols and compatible SDKs.
- Provider tests use local mock gateways; they do not certify every relay.

## Prepare the hosts

### Windows

Install the Windows OpenSSH Client and Microsoft Edge WebView2 Runtime. The release does not require Python, Node.js, Rust or VS Code on Windows. The executable is unsigned; compare its SHA-256 value with the checksum file attached to the release.

### Mac

Enable Remote Login for the build account. Install Xcode, open it once, and install the SDKs and Simulator runtimes required by the project. Install Node.js 24 for the embedded worker. CMake, Ninja and Cargo are optional for Xcode projects.

The application loads ~/DevKit/activate.zsh in a noninteractive shell. A typical file sets PATH and DEVELOPER_DIR. Verify the environment on the Mac with xcodebuild -version, xcodebuild -showsdks and node --version after sourcing that file.

The default connection values are 127.0.0.1:2222, user builder and DevKit directory DevKit relative to the Mac user's home. Change them in the settings panel. A separate Mac normally uses its hostname and port 22.

## SSH login

The settings panel provides three modes:

| Mode | Behavior |
| --- | --- |
| Ask each time | OpenSSH prompts for the password in its own window |
| Remember password | The application stores one encrypted password for the selected host, port and user |
| Existing SSH key only | Uses the default SSH key location or ssh-agent |

Use interactive login for the first connection. Run the connection check and compare the host fingerprint before accepting it. Remembered-password and key-only modes require an already trusted host.

Remembered-password mode supports ordinary SSH password authentication. It does not handle MFA, keyboard-interactive prompts or private-key passphrases. The encrypted record belongs to the current Windows account and is stored under the local application secure directory.

## Assistant and privacy

The assistant is limited to VCMacRemoteBuilder settings, synchronization, builds, packaging, installation, preview, logs and debugging.

Local Rust rules select operations from the current user message. Model output, attached logs and conversation history cannot invoke commands. The model has no shell, arbitrary file reader, source editor or raw LLDB command interface.

A direct action shows a task card with the operation, project and affected settings. Sensitive operations require confirmation. Esc cancels a pending card. Opening an old conversation never replays its actions.

AI settings store one relay profile. Remote endpoints require HTTPS; HTTP is allowed only for loopback gateways. Keys are encrypted with the current Windows user's DPAPI and are not placed in URLs or logs.

Log excerpts are attached only when selected. Paths, credentials, device identifiers, signing files and debugger locals are not attached by default. Review the excerpt before sending it.

History is encrypted and limited to the latest 30 sessions for each project and endpoint. Changing the project or relay isolates the history.

## Build, install and debug

Drop in a project folder or load the embedded BuildCheck example. Select the scheme, architecture, minimum OS and upload list in the build options. If a project contains multiple Xcode workspaces or projects, set the relative workspace or project path in settings. Press Ctrl+Shift+B to build.

The iOS installation panel opens in Simulator mode. It creates or reuses a project-owned simulator and can launch the application after installation.

For a physical iPhone or iPad:

1. Pair and trust the device in Xcode on the Mac.
2. Enable Developer Mode.
3. Configure the development team, certificate and provisioning settings.
4. Refresh the device list and choose the target device.
5. Review the application, Team ID and Bundle ID.
6. Confirm the installation.

Provisioning updates and device registration are disabled by default. Installation and launch have separate status results.

Signed IPA export uses a project-relative ExportOptions.plist. The application does not upload to App Store Connect. macOS DMGs are not automatically notarized.

Preview, logs and debugging use independent Debug builds. iOS debugging runs in Simulator. Keep debug symbols available on the Mac.

For the embedded BuildCheck project, set BuildCheck.mm line 33 as the first source breakpoint. F5 continues, F10 steps over, F11 steps into and Shift+F11 steps out.

Preview captures up to 12 seconds of startup output. Runtime logs run for up to 60 seconds. A debug session runs for up to five minutes. Objective-C method frames keep source and stack information but do not expand objects.

## Storage and other build systems

The Mac build account runs Xcode build phases and scripts. The project is not sandboxed.

Changed files are uploaded to a dedicated Mac mirror. Unchanged files retain their timestamps. There is no background watcher or reverse sync. Add UTF-8 glob rules to .macbuildignore; negation rules are unsupported. Review the upload list before starting a build.

Windows settings, workspaces and default results are stored under the local application data directory. Mac caches are stored under ~/Library/Caches/WinMacBuild-v1.

General project detection checks CMakeLists.txt, Cargo.toml and build.ninja in that order. CMake uses Ninja. Cargo requires the selected Rust target to be installed on the Mac, for example rustup target add aarch64-apple-darwin.

A Mach-O header check does not prove that every dependency supports the selected minimum OS.

## Build from source

Use Visual Studio Developer PowerShell with Rust MSVC, the Windows SDK and Visual C++ tools.

    cargo test --release --locked
    cargo build --release --locked

The executable is target/release/VCMacRemoteBuilder.exe.

## License

[GNU GPL v3](LICENSE), GPL-3.0-only.
