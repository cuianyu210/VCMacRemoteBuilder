# VCMacRemoteBuilder

[Download v1.5.0-beta.2 for Windows x64](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/download/v1.5.0-beta.2/VCMacRemoteBuilder.exe) · [Beta release notes](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/tag/v1.5.0-beta.2) · [Latest stable release](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/latest) · [Chinese documentation](README.zh-CN.md)

**v1.5.0-beta.2 is a prerelease for testing, not the latest stable version.** Keep a known-working release available while trying it.

**Edit on Windows. Build on a Mac. Ask VC when you get stuck.**

VCMacRemoteBuilder is a single Windows executable for building, packaging and debugging Apple apps over SSH. Its right-hand panel is a conversation with **VC**, an original phosphor-green pixel companion. Build progress appears as compact task cards; raw logs and the debugger remain available when you need them. The interface and built-in prompts are currently in Simplified Chinese. **VC** comes from **V.Chord.Yu**, the author's online name.

The Mac does the Apple paperwork. You get to keep your keyboard. VC can explain a signing error; persuading Apple is still your department.

## Beta 2 changes

This beta focuses on making the controls agree with the task actually running:

- A pending assistant request blocks competing manual actions, preventing a task card for a build that never started.
- An output-folder error is reported separately and does not mark an active build as failed.
- Switching projects clears the previous scheme, Xcode path and export-options path.
- The output-folder hint is cleared when leaving the project that produced it.
- Invalid build settings no longer block questions about how to fix those settings; execution still validates them.
- Switching installation modes or targets clears permission to update provisioning and register a device.
- A rejected breakpoint command leaves a paused session available for correction and continuation.

LLDB Debug builds also pass `ENABLE_DEBUG_DYLIB=NO` to Xcode for SwiftUI entry-point compatibility. This applies only to the remote debugger build invocation. It does not edit project files or change packaging, preview, log and installation builds. Support still depends on the project's symbols, SDKs and dependencies; this is not a claim that every Apple framework or project layout is supported.

## One PC, two operating systems

For a Mac build VM on the same Windows PC, we recommend [Reims-Go](https://github.com/Nwflower/Reims-Go). Its SSH panel shows the forwarded address, so you can connect without tracking the guest IP or exposing SSH to the whole LAN.

We used an Intel macOS guest in Reims-Go to build Intel and Apple Silicon disk images, preview the Intel app and run the iOS example in Simulator. Thanks to Nwflower and the contributors who made this workflow convenient. If it helps you too, consider [giving Reims-Go a star](https://github.com/Nwflower/Reims-Go). A separate Mac works as well.

## Pick the workflow

| Goal | Result |
| --- | --- |
| Package a macOS app | An `.app` bundle and verified `.dmg`, for Intel or Apple Silicon |
| Export an iOS app | An `.ipa` using your project's signing configuration |
| Check an iOS device build | An unsigned `.app` in a ZIP; **not installable on a phone** |
| Try an app without a phone | A Debug build on a dedicated iPhone Simulator on the Mac |
| Install on your iPhone or iPad | A development-signed Debug build, after you confirm the device and app |
| Find a bug | Preview, bounded runtime logs or LLDB source stepping |
| Build a tool or library | CMake, Cargo or standalone Ninja outputs |

Installation builds from **source**. It does not accept an arbitrary IPA or turn an unsigned ZIP into a signed app. Simulator and phone builds target different platforms. **All manual features work without an AI key.**

## Prepare the build host

**Windows:** install the Windows OpenSSH Client and Microsoft Edge WebView2 Runtime. The release does not require Python, Node.js, Rust or VS Code on Windows. The EXE is unsigned; compare `Get-FileHash .\VCMacRemoteBuilder.exe -Algorithm SHA256` with the [v1.5.0-beta.2 checksum](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/download/v1.5.0-beta.2/VCMacRemoteBuilder.exe.sha256).

**Mac:** enable Remote Login for the build account. Install Xcode, open it once, finish setup and install the SDKs and simulator runtimes your project needs. Install Node.js 24 for the embedded worker. CMake, Cargo and Ninja are optional for Xcode projects.

The app loads `~/DevKit/activate.zsh` in a noninteractive shell. For tools already installed, that file might contain:

```zsh
export PATH="/opt/homebrew/bin:/usr/local/bin:$HOME/.cargo/bin:$PATH"
export DEVELOPER_DIR="/Applications/Xcode.app/Contents/Developer"
```

Check it on the Mac:

```zsh
/bin/zsh -f -c 'source "$HOME/DevKit/activate.zsh" </dev/null && node --version && xcodebuild -version && xcodebuild -showsdks'
```

Do not put prompts or automatic installations in this file. The app does not change your shell startup files. Public defaults are `127.0.0.1:2222`, user `builder`, and DevKit directory `DevKit` relative to the Mac user's home. Replace them in the upper-right settings panel. A separate Mac normally uses its hostname and port 22.

### Choose how to sign in

Open the upper-right settings panel and find **Mac login**. There are three modes:

| Mode | What happens |
| --- | --- |
| Ask each time | OpenSSH prompts for login in its own window. The app does not save what you type there. |
| Remember password | Enter the Mac account password in settings and save. Later connections use it without a password window. |
| Existing SSH key only | Use an SSH key in the default location or ssh-agent without password prompts. |

For the **first connection**, use Ask each time, run the connection check, and compare the host fingerprint with the Mac before accepting it. Remembered-password and key-only modes require an already trusted host; they do not accept an unknown or changed fingerprint for you.

Remembered-password mode stores **one password**, encrypted with current-user Windows DPAPI and bound to the host, port and username. Changing any of those requires a matching password. Leave the field blank to keep a password already saved for that connection. Entering a new password requires a separate replacement confirmation before the old entry is overwritten, including when you switch to another host or account. **Forget saved password** removes the stored entry after confirmation. It lives in `%LOCALAPPDATA%\WinMacBuild\Desktop\secure`, not in project files or exported workspaces. Saved passwords are not returned to the interface, sent to the AI provider or included in releases.

This mode supports ordinary SSH password authentication, not MFA, keyboard-interactive prompts or private-key passphrases. Use interactive login for those. DPAPI storage belongs to the current Windows account; copying its encrypted file to another user or PC is not a password migration method.

Connection settings come from the app; it does not load per-host rules from your SSH configuration file.

## Ask VC to help

Type in the right-hand conversation panel. Enter sends, Shift+Enter adds a line, and Stop ends generation. There is no microphone feature.

VC helps with this application's settings, errors and workflows. **Local Rust code selects operations from your current explicit message, not from model output, attached logs or chat history.** The model has no shell, source editor, arbitrary file reader, general network access or raw LLDB command interface.

Before an ordinary direct action, a task card names the operation and target, previews affected controls and gives you **four seconds to cancel**. Esc cancels a pending card, and its countdown pauses while the conversation is not visible. Relevant settings and status visibly update when execution begins. Questions do not silently launch builds. Ambiguous requests ask for a clearer choice; the same operation is not automatically retried. A pending action expires and is rejected if the project or settings have changed; opening an old conversation does not replay its operations.

After VC changes build parameters, the most recent eligible task card offers **Restore previous parameters**. This restores only those parameters, once no operation is running and the settings still match that card. It does **not** cancel or undo a remote task, delete returned artifacts, or roll back account and connection settings. A later settings change or action retires the old restore control.

Preview, debugging, runtime logs and signed IPA export require confirmation. An installation request can open the existing installation panel; it cannot select a device, grant signing permission or click the final installation confirmation. Completion comes from actual task events, never from the assistant's prose.

### Connect a model or relay

AI settings hold **one editable profile**: provider preset, protocol, API address, model ID and key. Enter the model ID your relay actually supports. Key prefixes do not determine the provider.

| Service | Protocol | Example API base |
| --- | --- | --- |
| OpenAI | Chat Completions or Responses | `https://api.openai.com/v1` |
| Claude | Anthropic Messages | `https://api.anthropic.com/v1` |
| DeepSeek | Chat Completions | `https://api.deepseek.com` |
| Doubao / Volcano Ark | Chat Completions | `https://ark.cn-beijing.volces.com/api/v3` |
| A relay | The protocol the relay implements | Its documented base or full endpoint |

Presets are starting points, not a guarantee that every model accepts every parameter. Test after changing the settings. **Connection tests send a model request and may consume tokens or credit.** Authentication failures, rate limits, network errors and incomplete streams are reported without automatic retries.

Use only a relay you trust with the text you send. Remote addresses require HTTPS; plain HTTP is limited to loopback gateways. Rust sends the requests, not the WebView. Redirects are not followed and keys are never put in URLs. Keys are encrypted with current-user Windows DPAPI. Changing the endpoint requires entering its key again; the previous key is not silently reused.

### Context and history

By default, VC receives a sanitized summary of the operation, platform and task state. **Log excerpts are opt-in:** preview and select the sanitized excerpt for that question. Source, debugger locals, device identifiers, signing documents and keys are not automatically attached. Redaction is a precaution, not a guarantee; review what you send.

The history button opens up to **30 recent sessions per project and endpoint**. Start fresh unless you choose to continue a session. History and the connection profile are encrypted in `%LOCALAPPDATA%\WinMacBuild\Desktop\Assistant` for the current Windows user. Raw logs are not stored as reusable attachments. Changing project or endpoint isolates history; old conversations are not automatically sent to a new relay. Sessions can be deleted or cleared locally.

## Build, install and debug

Drop in your project folder, or load the bundled **BuildCheck** Xcode app. Expand the build-options row to choose the scheme, architecture, minimum OS and upload preview. If multiple Xcode projects are present, specify the relative `.xcworkspace` or `.xcodeproj` in settings. **Ctrl+Shift+B** starts a build.

The iOS installation panel defaults to Simulator. It creates or reuses a project-owned device and can launch the app after installation. The same bundle identifier may replace a previous build; personal simulators are not reset.

For a phone or tablet, the **Mac must see it in Xcode**. Pair and trust it, enable Developer Mode and configure development signing. A device plugged into Windows is not automatically visible to a Mac VM. Refresh the list, choose one available device, then review the app, team and target before confirming. Provisioning updates and device registration with Apple are off by default. Installation and launch have separate results. Physical deployment requires your own paired hardware and valid signing setup.

Distribution uses signed iOS export with a project-relative `ExportOptions.plist` and local export destination. The app does not upload to App Store Connect. Signing failure never produces an unsigned package disguised as an IPA. macOS disk images are not automatically notarized.

Preview, logs and debugging use independent Debug builds. For iOS these run in Simulator, not on a phone. Log in to the Mac desktop using the SSH account and keep debug symbols. To try LLDB, set `BuildCheck.mm:33`: press **F5** at main, **F10** to step over, **F11** to step into and **Shift+F11** to step out. Clicking a source line number prepares another breakpoint.

Preview shows 12 seconds of startup output, logs run for up to 60 seconds, and debugging lasts up to five minutes. Objective-C method frames omit object inspection to avoid an Xcode 26 LLDB issue. Stop normally before force-cancelling; if exit is unconfirmed, check the target on the Mac. A reached breakpoint alone does not prove cleanup succeeded.

## Storage and other build systems

Only build trusted projects: build phases run as the Mac account, not in a sandbox. Changed files are uploaded in full, unchanged timestamps are preserved and deletions affect only the dedicated source copy. There is no background watcher or reverse sync. Add UTF-8 glob rules to `.macbuildignore`; `.gitignore` and `!` reinclusion are unsupported. Review the upload list even with credential filters enabled.

Settings, workspaces and default results remain in `%LOCALAPPDATA%\WinMacBuild\Desktop`; the original name is retained for upgrades. Mac caches remain in `~/Library/Caches/WinMacBuild-v1`. Keep returned archives for Unix permissions and links. A failed build does not replace successful results. The VS Code button creates a separate workspace, configuration snapshot and build shortcut.

General-project detection checks `CMakeLists.txt`, `Cargo.toml`, then `build.ninja`. CMake uses Ninja; Zig is preferred when available, otherwise Apple Clang. Standalone Ninja rules must honor target settings. Cargo needs the chosen standard library on the Mac, for example `rustup target add aarch64-apple-darwin`. A Mach-O header check does not prove every dependency supports the oldest requested OS.

## Build from source

Use Visual Studio Developer PowerShell with Rust MSVC, the Windows SDK and Visual C++ tools. Tests also need Node.js, CMake, Ninja and tar.

```powershell
cargo test --release --locked
cargo build --release --locked
```

The executable is `target\release\VCMacRemoteBuilder.exe`. Provider tests use local mock gateways, not real customer keys; they do not certify every relay. Remembered-password tests use isolated mock SSH/helper processes, not your Mac credentials. The macOS workflow tests Xcode fixtures and LLDB. Real SSH login, provider compatibility and physical deployment still need testing with your own setup. Release packages contain only the EXE and checksum, not credentials, chats, caches or logs.

## License

[GNU GPL v3](LICENSE), `GPL-3.0-only`.
