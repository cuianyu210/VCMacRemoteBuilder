# VCMacRemoteBuilder

[下载 Windows x64 v1.5.0](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/download/v1.5.0/VCMacRemoteBuilder.exe) · [v1.5.0 更新日志](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/tag/v1.5.0) · [历史版本](https://github.com/cuianyu210/VCMacRemoteBuilder/releases) · [English](README.md)

VCMacRemoteBuilder 让你在 Windows 上编辑 Apple 项目，再通过 SSH 交给 Mac 构建、打包和调试。源码增量同步，构建日志实时回传，产物自动取回。CMake、Ninja 和 Cargo 项目也可使用同一套连接。

![VCMacRemoteBuilder 对话工作台](docs/desktop-zh.png)

## v1.5.0 更新日志

### 新增

- VC 对话工作区和荧光绿像素界面。
- OpenAI、Claude、DeepSeek、豆包及自定义中转站配置，支持 Chat Completions、Responses 和 Anthropic Messages。
- 加密保存 API Key、会话历史和可选的 Mac SSH 密码。
- 按项目和接入端点隔离历史，最多保存 30 个会话。
- 助手操作预览、4 秒取消、参数恢复和界面状态反馈。
- macOS Intel / Apple Silicon 构建、iOS 未签名检查包和 iOS Simulator 安装。
- LLDB 源码断点、单步调试、调用栈和局部变量查看。
- CMake、Ninja、Cargo 和 VS Code 构建入口。

### 修复

- 助手指令等待处理时阻止冲突的手动操作。
- 产物目录错误单独提示，不误报构建失败。
- 切换项目时重置 Scheme、工程路径、导出配置和产物目录提示。
- 构建参数有误时仍可先咨询修改方式；执行操作前会重新校验。
- 切换安装模式或设备后，重新确认描述文件更新和设备注册权限。
- 可恢复的断点错误不会结束调试会话，修正后可以继续。

SwiftUI 调试构建会向 Xcode 传入 `ENABLE_DEBUG_DYLIB=NO`。该参数只用于 LLDB 调试构建，不修改项目文件。

### 已验证

- Windows 测试：54 passed，0 failed；另有 2 个隔离 SSH 辅助入口按设计跳过。
- WebView2 界面联动：73/73 通过。
- macOS Intel 和 iOS Simulator 远程 LLDB：均完成断点、继续、单步并正常退出。
- Reims-Go 虚拟机：Intel 和 ARM64 DMG、iOS ARM64 未签名检查包、增量同步及保存密码登录。

### 已知限制

- iOS 真机安装需要配对设备、开发者模式、有效证书和描述文件。未签名 ZIP 不能直接安装。
- 真机调试、签名 IPA 导出和 App Store Connect 上传需按项目配置验证。
- SwiftUI、CocoaPods、Swift Package Manager、Flutter、React Native、watchOS、tvOS 和 visionOS 依赖项目及 Xcode 配置；目前未逐项适配。
- macOS DMG 不自动公证。

## 推荐的 Mac 虚拟机

在 Windows 上运行 Mac 虚拟机，推荐 [Reims-Go](https://github.com/Nwflower/Reims-Go)。它的 SSH 面板可以查看转发地址。我们用 Intel macOS 虚拟机验证了两种架构的 DMG 构建、macOS 预览和 iOS 模拟器构建。感谢 Nwflower 和 Reims-Go 社区维护这款工具。也可以通过 SSH 连接实体 Mac。

## 支持的工作流

| 目标 | 得到什么 |
|---|---|
| 打包 macOS 应用 | Intel 或 Apple Silicon 的 `.app` 和经过校验的 `.dmg` |
| 导出 iOS 应用 | 使用项目签名配置导出的 `.ipa` |
| 检查 iOS 构建 | 未签名 `.app` 与 ZIP；安装到真机需要签名 |
| 不接手机先看效果 | 安装到 Mac 上的项目专用 iPhone 模拟器 |
| 安装到自己的 iPhone / iPad | 开发签名的 Debug 应用，核对设备后确认安装 |
| 找 Bug | 预览、运行日志或 LLDB 源码单步调试 |
| 构建工具或库 | CMake、Cargo、独立 Ninja 的产物 |

构建从源码开始。模拟器、真机安装和 IPA 导出是不同流程；手动构建不需要 AI Key。

## 准备构建环境

**Windows：**需要 Windows OpenSSH Client 和 Microsoft Edge WebView2 Runtime。运行版不依赖 Python、Node.js、Rust 或 VS Code。EXE 未签名，可用 `Get-FileHash .\VCMacRemoteBuilder.exe -Algorithm SHA256` 与[v1.5.0 校验文件](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/download/v1.5.0/VCMacRemoteBuilder.exe.sha256)核对。

**Mac：**为构建账户开启 Remote Login；安装 Xcode 并完成首次启动设置，再添加项目所需 SDK 和模拟器运行时。内嵌 worker 需要 Node.js 24。CMake、Ninja 和 Cargo 按项目需要安装。

应用会在非交互式终端中加载 `~/DevKit/activate.zsh`。可在其中设置工具路径和 Xcode 目录：

```zsh
export PATH="/opt/homebrew/bin:/usr/local/bin:$HOME/.cargo/bin:$PATH"
export DEVELOPER_DIR="/Applications/Xcode.app/Contents/Developer"
```

在 Mac 上检查工具链：

```zsh
/bin/zsh -f -c 'source "$HOME/DevKit/activate.zsh" </dev/null && node --version && xcodebuild -version && xcodebuild -showsdks'
```

默认连接是 `127.0.0.1:2222`，用户名为 `builder`，DevKit 目录为 `DevKit`；都可在设置中修改。DevKit 路径相对于 Mac 用户主目录，实体 Mac 通常使用主机名和 22 端口。激活脚本应直接设置环境，不要等待交互输入或自动安装工具。

### 选择登录方式

右上角「设置」里的「Mac 登录」提供三种方式：

| 方式 | 行为 |
|---|---|
| 每次由 OpenSSH 提示登录 | 在 OpenSSH 自己的窗口输入，程序不保存这里输入的密码 |
| 记住密码 · 本机加密 | 在设置中填写 Mac 账户密码并保存，后续连接不用重复输入 |
| 仅使用现有 SSH 密钥 | 使用默认位置的 SSH 密钥或 ssh-agent，不弹密码窗口 |

首次连接选择交互登录，运行连接检查并核对主机指纹。之后使用记住密码或 SSH 密钥时，主机指纹必须已受信任。

记住密码使用 Windows DPAPI 加密，并绑定当前 Windows 用户、主机、端口和用户名。修改连接信息后需输入对应密码；更换已存密码或删除密码时会再次确认。

该模式支持普通 SSH 密码认证，不支持 MFA、keyboard-interactive 或私钥口令。连接参数以应用设置为准，不读取 SSH 配置文件中的主机规则。

## AI 助手

在右侧输入问题或操作指令。Enter 发送，Shift+Enter 换行；生成过程中可随时停止。

助手可解答本软件相关问题，并发起设置、同步、构建、安装、预览、日志和调试操作。每项操作会先显示项目和参数；普通操作可取消，安装、签名等需要额外确认。历史对话只供查看，不会重新执行操作。

任务卡显示执行状态，可用 Esc 取消待执行操作。修改构建参数后可从任务卡恢复上次参数。

### 配置模型和中转站

当前保存一份 AI 接入配置，包含服务预设、协议、API 地址、模型 ID 和 API Key。模型 ID 按中转站文档填写。

| 服务 | 协议 | API Base 示例 |
|---|---|---|
| OpenAI | Chat Completions 或 Responses | `https://api.openai.com/v1` |
| Claude | Anthropic Messages | `https://api.anthropic.com/v1` |
| DeepSeek | Chat Completions | `https://api.deepseek.com` |
| 豆包 / 火山方舟 | Chat Completions | `https://ark.cn-beijing.volces.com/api/v3` |
| 自定义中转站 | 选择该站实现的协议 | 站点文档中的 Base URL 或完整接口地址 |

各中转站支持的模型参数可能不同。连接测试会发送真实模型请求，可能消耗额度或 Token；错误和中断会显示在界面中，不会自动重试。

API Key 由 Windows DPAPI 加密保存在本机。远程接口必须使用 HTTPS，本机回环地址可使用 HTTP；请求不会把 Key 放进 URL。更换 API 地址后需重新填写 Key。

### 上下文和历史

默认上下文只包含当前操作、平台和任务状态的脱敏摘要。发送详细日志前，可先查看脱敏预览再决定是否附上；源码、局部变量、设备标识、签名资料和 API Key 不会自动附加。

每组项目和中转站最多保留 30 个加密会话。默认新建对话，也可以删除单个会话或清空本机记录。

## 构建、安装和调试

拖入项目目录，或点「载入示例」打开内嵌的 **BuildCheck** Xcode 项目。可设置 Scheme、架构和最低系统版本，并在构建前查看上传清单。项目中有多个 `.xcworkspace` 或 `.xcodeproj` 时，在设置里指定相对路径。按 **Ctrl+Shift+B** 开始构建。

「安装到 iOS」默认选择模拟器。在 Mac 上创建或复用项目专用设备，可选择安装后启动。同 Bundle ID 的应用可能被替换，不会重置个人模拟器。

真机安装要求 Mac 或 Mac 虚拟机能在 Xcode 中识别设备。先配对并信任设备、开启开发者模式，再配置开发证书和描述文件。选择设备后，核对应用、Team 和 Bundle ID，再确认安装。更新描述文件和向 Apple 注册设备默认关闭，需单独确认。

导出签名 IPA 需要项目中的 `ExportOptions.plist` 和本地导出目录；不包含 App Store Connect 上传。macOS DMG 不会自动公证。

预览、运行日志和调试使用独立的 Debug 构建；iOS 目标为 Simulator。使用 SSH 对应的账户登录 Mac 桌面，并保留调试符号。可在 `BuildCheck.mm:33` 设置断点：到达 `main` 后按 **F5** 继续、**F10** 单步跳过、**F11** 单步进入、**Shift+F11** 跳出。点击源码行号可设置新断点。

## 存储和其他构建方式

Xcode Build Phase 和项目脚本以 Mac 登录账户运行，请只构建可信项目。同步只上传变化文件到专用远端目录，不做后台监听或反向同步。可用 UTF-8 `.macbuildignore` 中的 glob 规则排除文件；不读取 `.gitignore`，也不支持 `!` 反选。构建前可检查上传清单。

设置、工作区和默认产物位于 `%LOCALAPPDATA%\WinMacBuild\Desktop`；Mac 缓存位于 `~/Library/Caches/WinMacBuild-v1`。构建失败不会覆盖最近一次成功产物。VS Code 入口会创建独立工作区和配置快照。

通用项目按 `CMakeLists.txt`、`Cargo.toml`、`build.ninja` 的顺序检测。CMake 使用 Ninja；worker 优先使用 Zig，否则使用 Apple Clang。Cargo 需要在 Mac 安装对应目标，例如 `rustup target add aarch64-apple-darwin`。依赖也必须支持所选的最低系统版本。

## 从源码构建

使用 Visual Studio Developer PowerShell，准备 Rust MSVC、Windows SDK 和 Visual C++ 工具。测试还需要 Node.js、CMake、Ninja 和 tar。

```powershell
cargo test --release --locked
cargo build --release --locked
```

产物位于 `target\release\VCMacRemoteBuilder.exe`。测试使用本地模拟网关和隔离 SSH 环境，未覆盖所有中转站、Mac 配置和 Apple 项目。发布包仅含 EXE 和校验文件。

## 许可证

[GNU GPL v3](LICENSE)，`GPL-3.0-only`。
