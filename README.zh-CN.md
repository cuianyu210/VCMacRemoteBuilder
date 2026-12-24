# VCMacRemoteBuilder

[下载 Windows x64 v1.5.0](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/download/v1.5.0/VCMacRemoteBuilder.exe) · [v1.5.0 更新日志](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/tag/v1.5.0) · [历史版本](https://github.com/cuianyu210/VCMacRemoteBuilder/releases) · [English](README.md)

VCMacRemoteBuilder 是一个 Windows 单文件工作台：在 Windows 编辑项目，由 Mac 调用 Xcode、CMake、Cargo 或 Ninja 构建，实时回传日志并取回产物。右侧是 VC 对话区，可咨询设置、分析报错或发起软件内操作；终端日志和 LLDB 调试现场可随时切换。

VC 取自作者网名 V.Chord.Yu。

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
- 切换项目时，清空旧 Scheme、工程路径和导出配置。
- 切换项目后，产物目录提示不再保留上一个项目的路径。
- 构建参数无效时仍可询问如何修复；执行前继续校验参数。
- 切换安装模式或目标后，清除更新描述文件及注册设备的授权勾选。
- 断点命令失败后保留当前停点，可以修改断点后继续调试。

SwiftUI 调试构建会向 Xcode 传入 `ENABLE_DEBUG_DYLIB=NO`。该参数只用于 LLDB 调试构建，不修改项目文件。

### 已验证

- Windows 测试：54 passed，0 failed。
- WebView2 界面联动：73/73 通过。
- macOS Intel 和 iOS Simulator 远程 LLDB：均完成断点、继续、单步并正常退出。
- Mac 虚拟机构建：Intel DMG、ARM64 DMG、iOS ARM64 未签名检查包、增量同步和保存密码登录。

### 已知限制

- iOS 真机安装需要配对设备、开发者模式、有效证书和描述文件。未签名 ZIP 不能直接安装。
- 真机调试、签名 IPA 导出和 App Store Connect 上传需按项目配置验证。
- SwiftUI、CocoaPods、Flutter、React Native、watchOS、tvOS 和 visionOS 依赖项目及 Xcode 配置；目前未逐项适配。
- macOS DMG 不自动公证。

## 推荐的 Mac 虚拟机

在同一台 Windows 电脑上运行 Mac 虚拟机时，推荐 [Reims-Go](https://github.com/Nwflower/Reims-Go)。它的 SSH 面板会显示转发地址。Reims-Go 的 Intel macOS 虚拟机已用于 Intel 和 Apple Silicon DMG 构建及 iOS Simulator 示例。感谢 Nwflower 和贡献者维护这款工具。也可通过 SSH 连接实体 Mac。

## 支持的工作流

| 目标 | 得到什么 |
|---|---|
| 打包 macOS 应用 | Intel 或 Apple Silicon 的 `.app` 和经过校验的 `.dmg` |
| 导出 iOS 应用 | 使用项目签名配置导出的 `.ipa` |
| 检查 iOS 真机编译 | 未签名 `.app` 与 ZIP，**不能直接安装到手机** |
| 不接手机先看效果 | 安装到 Mac 上的项目专用 iPhone 模拟器 |
| 安装到自己的 iPhone / iPad | 开发签名的 Debug 应用，核对设备后确认安装 |
| 找 Bug | 预览、运行日志或 LLDB 源码单步调试 |
| 构建工具或库 | CMake、Cargo、独立 Ninja 的产物 |

安装流程从源码构建。未签名 ZIP 不能安装到真机。模拟器与真机是不同构建目标。所有手动功能都不需要 AI Key。

## 准备构建环境

**Windows：**需要 Windows OpenSSH Client 和 Microsoft Edge WebView2 Runtime。运行版不依赖 Python、Node.js、Rust 或 VS Code。EXE 未签名，可用 `Get-FileHash .\VCMacRemoteBuilder.exe -Algorithm SHA256` 与[v1.5.0 校验文件](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/download/v1.5.0/VCMacRemoteBuilder.exe.sha256)核对。

**Mac：**为构建账户开启 Remote Login；安装完整 Xcode、项目所需 SDK 和模拟器运行时，并完成首次启动设置。安装 Node.js 24。CMake、Ninja 和 Cargo 只在对应项目需要时安装。

应用会在非交互式终端中加载 `~/DevKit/activate.zsh`。示例：

```zsh
export PATH="/opt/homebrew/bin:/usr/local/bin:$HOME/.cargo/bin:$PATH"
export DEVELOPER_DIR="/Applications/Xcode.app/Contents/Developer"
```

检查工具链：

```zsh
/bin/zsh -f -c 'source "$HOME/DevKit/activate.zsh" </dev/null && node --version && xcodebuild -version && xcodebuild -showsdks'
```

不要在该脚本中等待输入或自动安装工具。默认连接是 `127.0.0.1:2222`，用户名为 `builder`，DevKit 目录为 `DevKit`。可在右上角设置中修改。DevKit 路径相对于 Mac 用户主目录；实体 Mac 通常使用主机名和 22 端口。

### 选择登录方式

右上角「设置」里的「Mac 登录」提供三种方式：

| 方式 | 行为 |
|---|---|
| 每次由 OpenSSH 提示登录 | 在 OpenSSH 自己的窗口输入，程序不保存这里输入的密码 |
| 记住密码 · 本机加密 | 在设置中填写 Mac 账户密码并保存，后续连接不用重复输入 |
| 仅使用现有 SSH 密钥 | 使用默认位置的 SSH 密钥或 ssh-agent，不弹密码窗口 |

首次连接时选择交互登录，运行连接检查并对照 Mac 核对主机指纹。记住密码和密钥模式要求主机指纹已受信任；指纹未知或发生变化时，先用交互方式确认。

应用使用 Windows 当前用户的 DPAPI 加密保存一份密码，并绑定主机、端口和用户名。更换连接信息后需填写对应密码。留空可沿用已保存密码；输入新密码后要再次确认替换。「忘记已存密码」需再次确认。密码保存在 `%LOCALAPPDATA%\WinMacBuild\Desktop\secure`，不写入项目、工作区、聊天记录或发布包。

记住密码模式支持普通 SSH 密码认证，不支持 MFA、keyboard-interactive 或私钥口令。密码记录绑定当前 Windows 用户。应用连接参数以设置页面为准，不读取 SSH 配置文件的主机规则。

## 和 VC 说要做什么

在右侧输入问题或指令。Enter 发送，Shift+Enter 换行，停止按钮可中断回答；不支持语音输入。

VC 只处理本软件的设置、构建、安装、预览、日志和调试。模型回复、日志附件和历史消息不会触发操作。

任务卡会列出项目、目标和参数变化，普通操作留有 **4 秒取消时间**。按 Esc 可取消；离开对话页时倒计时暂停。执行期间，左侧控件、终端和状态栏同步显示进度。项目或设置变化后，旧任务卡失效。打开历史对话不会重放操作。

助手修改构建参数后，任务卡提供「恢复上次参数」。没有任务运行且设置未变化时可恢复参数。

预览、调试、运行日志、签名 IPA 等需要额外决策的动作，会先要求确认。要求安装时，VC 最多打开现有安装面板，不能替你选设备、授予签名权限或点最终确认。任务状态和结果由软件回报。

### 配置模型和中转站

「AI 助手」只维护**一份可修改的接入配置**：提供商预设、接口协议、API 地址、模型 ID 和 API Key。模型名按中转站实际支持填写，不根据 Key 前缀猜厂商。

| 服务 | 协议 | API Base 示例 |
|---|---|---|
| OpenAI | Chat Completions 或 Responses | `https://api.openai.com/v1` |
| Claude | Anthropic Messages | `https://api.anthropic.com/v1` |
| DeepSeek | Chat Completions | `https://api.deepseek.com` |
| 豆包 / 火山方舟 | Chat Completions | `https://ark.cn-beijing.volces.com/api/v3` |
| 自定义中转站 | 选择该站实现的协议 | 站点文档中的 Base URL 或完整接口地址 |

模型参数由各中转站决定，换站或换模型后请先测试连接。**连接测试会发出模型请求，可能消耗额度或 Token。**鉴权失败、限流、网络错误和中断的回答会单独提示，不会自动重试。

只使用你愿意托付对话内容的中转站。远程接口要求 HTTPS，仅本机回环网关允许 HTTP。请求由 Rust 后端发送，WebView 不直接联网；不跟随重定向，不把密钥放进 URL。Key 使用 Windows 当前用户的 DPAPI 加密保存。换 API 地址时要重新填写 Key，不会偷偷把旧 Key 带到新站。

### 上下文和历史

默认只附上当前操作、平台和任务状态的脱敏摘要。**详细日志需逐次选择：**先预览脱敏片段，再决定这次是否发送。不自动附源码、局部变量、设备标识、签名资料或 API Key。发送前请核对已选的日志片段。

历史按钮显示每个**项目与接入端点下最近 30 个会话**。默认新建对话，点历史才继续旧会话。接入配置和历史按 Windows 当前用户加密，位于 `%LOCALAPPDATA%\WinMacBuild\Desktop\Assistant`；不保存可重复使用的原始日志附件。换项目或中转站会隔离历史，不自动把旧对话发给新站。支持删除会话和清空本地历史。

## 构建、安装和调试

拖入项目目录，或点「载入示例」使用内嵌的 **BuildCheck** Xcode 应用。展开「构建选项」设置 Scheme、架构、最低系统版本以及查看上传清单。找到多个 Xcode 项目时，在设置中指定相对路径 `.xcworkspace` 或 `.xcodeproj`。**Ctrl+Shift+B** 开始构建。

「安装到 iOS」默认选择模拟器。在 Mac 上创建或复用项目专用设备，可选择安装后启动。同 Bundle ID 的应用可能被替换，不会重置个人模拟器。

真机安装要求 **Mac 的 Xcode 实际能看到设备**。先配对、信任、开启开发者模式，并在 Mac 上配置开发签名。手机插在 Windows USB 上，不代表虚拟机可见。刷新列表、手动选择可用设备，构建后再核对应用、Team 和目标设备。自动更新描述文件、向 Apple 注册设备默认关闭，必须主动同意。安装与启动分别报告；真机验证仍需要你的硬件和有效签名配置。

分发 IPA 使用独立的签名导出流程，需要项目内的 `ExportOptions.plist`，并指定本地导出目的地。不上传 App Store Connect；签名失败不会生成“假 IPA”。macOS DMG 不会自动公证。

预览、运行日志和调试使用独立的 Debug 构建；iOS 目标为 Simulator。使用 SSH 对应的账户登录 Mac 桌面，并保留调试符号。可在 `BuildCheck.mm:33` 设置断点：到达 `main` 后按 **F5** 继续、**F10** 单步跳过、**F11** 单步进入、**Shift+F11** 跳出。点击源码行号可设置新断点。

预览显示前 12 秒启动输出，运行日志最长 60 秒，调试最长 5 分钟。Xcode 26 下的 Objective-C 方法帧不展开对象。若调试退出状态未确认，请在 Mac 检查目标进程。

## 存储和其他构建方式

Xcode Build Phase 等构建脚本以 Mac 登录账户运行。只构建可信项目。同步只上传变化文件，删除仅应用到专用远端源码副本；不会后台监听或反向同步。可在 UTF-8 `.macbuildignore` 中用 glob 排除文件，不读取 `.gitignore`，不支持 `!` 反选。请在上传前检查清单。

设置、工作区和默认产物保存在 `%LOCALAPPDATA%\WinMacBuild\Desktop`；Mac 缓存位于 `~/Library/Caches/WinMacBuild-v1`。回传的 tar 保留 Unix 权限和链接。构建失败不会替换最近一次成功结果。VS Code 按钮会创建独立工作区、配置快照和构建快捷键。

通用项目自动检测顺序是 `CMakeLists.txt`、`Cargo.toml`、`build.ninja`。CMake 使用 Ninja；worker 优先使用可用的 Zig，否则使用 Apple Clang。独立 Ninja 规则须遵守目标设置。Cargo 需要在 Mac 装好目标标准库，例如 `rustup target add aarch64-apple-darwin`。请同时确认项目依赖支持所选的最低系统版本。

## 从源码构建

使用 Visual Studio Developer PowerShell，准备 Rust MSVC、Windows SDK 和 Visual C++ 工具。测试还需要 Node.js、CMake、Ninja 和 tar。

```powershell
cargo test --release --locked
cargo build --release --locked
```

产物位于 `target\release\VCMacRemoteBuilder.exe`。模型测试使用本地模拟网关，密码测试使用隔离的模拟 SSH。它们不能代表所有中转站、Mac 环境或 Apple 项目均已验证。发布包仅含 EXE 和校验文件。

## 许可证

[GNU GPL v3](LICENSE)，`GPL-3.0-only`。
