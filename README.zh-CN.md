# VCMacRemoteBuilder

[下载 Windows x64 测试版 v1.5.0-beta.2](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/download/v1.5.0-beta.2/VCMacRemoteBuilder.exe) · [Beta 更新说明](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/tag/v1.5.0-beta.2) · [最新稳定版](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/latest) · [English](README.md)

**v1.5.0-beta.2 是供测试的预发布版，不是最新稳定版。**试用时请保留一个已验证可用的旧版本。

**在 Windows 写代码，让 Mac 构建；遇到问题，直接问 VC。**

这是一个单 EXE 的 Apple 开发工作台。左侧保留手动操作，右侧直接聊天：问设置、分析报错，也可以说出要做的事。原创荧光绿像素搭档 **VC** 会随思考、构建和结果改变状态；任务进度收在卡片里，原始日志和调试现场仍能展开。**VC** 取自作者网名 **V.Chord.Yu**。

![VCMacRemoteBuilder 对话工作台](docs/desktop-zh.png)

## Beta 2 更新

这一版重点修正界面与实际任务状态不一致的问题：

- 助手请求等待处理时，阻止冲突的手动操作，避免后台没启动、卡片却显示正在构建。
- 打开产物目录失败单独提示，不把正在运行的构建误判为失败。
- 切换项目时，清空旧 Scheme、工程路径和导出配置。
- 切换项目后，产物目录提示不再保留上一个项目的路径。
- 构建参数无效时仍可询问如何修复；真正执行任务前继续校验参数。
- 切换安装模式或目标后，清除更新描述文件及注册设备的授权勾选。
- 断点命令被拒绝后，保留暂停的调试会话，可以修正断点后继续。

为兼容 SwiftUI 的调试入口，LLDB Debug 构建会向 Xcode 临时传入 `ENABLE_DEBUG_DYLIB=NO`。它只作用于这次远端调试构建，不改项目文件，不影响打包、预览、运行日志和安装构建。实际兼容性仍取决于项目的调试符号、SDK 和依赖，不能据此认定所有 Apple 开发框架和工程布局都能直接使用。

## Windows 上的 Mac 虚拟机，推荐 Reims-Go

想在一台 Windows 电脑上完成编辑与 Mac 编译，推荐 [Reims-Go](https://github.com/Nwflower/Reims-Go)。它的 SSH 面板直接显示转发地址，不必反复查来宾 IP，也不用向整个局域网开放 SSH。

我们曾在 Reims-Go 的 Intel macOS 来宾中构建 Intel、Apple Silicon 的 DMG，预览 Intel 应用，并运行 iOS 模拟器示例。感谢 Nwflower 和贡献者把这套连接做得这么顺手。如果它也帮你省了事，欢迎去 [点个 Star](https://github.com/Nwflower/Reims-Go)。已有实体 Mac 的话，直接用 SSH 连接也可以。

## 先选要做的事

| 目标 | 得到什么 |
|---|---|
| 打包 macOS 应用 | Intel 或 Apple Silicon 的 `.app` 和经过校验的 `.dmg` |
| 导出 iOS 应用 | 使用项目签名配置导出的 `.ipa` |
| 检查 iOS 真机编译 | 未签名 `.app` 与 ZIP，**不能直接安装到手机** |
| 不接手机先看效果 | 安装到 Mac 上的项目专用 iPhone 模拟器 |
| 安装到自己的 iPhone / iPad | 开发签名的 Debug 应用，核对设备后确认安装 |
| 找 Bug | 预览、运行日志或 LLDB 源码单步调试 |
| 构建工具或库 | CMake、Cargo、独立 Ninja 的产物 |

安装流程从**源码**构建，不接收任意 IPA，也不会把未签名 ZIP 变成可安装应用。模拟器与真机是不同目标，即使都使用 ARM64。**不配置 AI Key，也能使用全部手动功能。**

## 准备构建环境

**Windows：**需要系统 OpenSSH 客户端和 Microsoft Edge WebView2 Runtime。运行发布版不需要 Python、Node.js、Rust 或 VS Code。EXE 未签名，可用 `Get-FileHash .\VCMacRemoteBuilder.exe -Algorithm SHA256` 与[v1.5.0-beta.2 校验文件](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/download/v1.5.0-beta.2/VCMacRemoteBuilder.exe.sha256)核对。

**Mac：**为构建账户开启「远程登录」；安装完整 Xcode，首次打开后完成设置，并安装需要的 SDK 和模拟器运行时。安装 Node.js 24，用来运行内嵌 worker。只做 Xcode 项目时，CMake、Ninja 和 Cargo 不是必需项。

应用在非交互式终端中加载 `~/DevKit/activate.zsh`。如果工具已经装好，该文件可以类似这样：

```zsh
export PATH="/opt/homebrew/bin:/usr/local/bin:$HOME/.cargo/bin:$PATH"
export DEVELOPER_DIR="/Applications/Xcode.app/Contents/Developer"
```

在 Mac 上验证：

```zsh
/bin/zsh -f -c 'source "$HOME/DevKit/activate.zsh" </dev/null && node --version && xcodebuild -version && xcodebuild -showsdks'
```

不要在该脚本中等待输入或自动安装工具。程序不改写 shell 启动文件。公开默认连接为 `127.0.0.1:2222`、用户 `builder`、DevKit 目录 `DevKit`，请在右上角设置中改成自己的值；DevKit 路径相对于 Mac 用户主目录，实体 Mac 通常使用实际主机名和 22 端口。

### 选择登录方式

右上角「设置」里的「Mac 登录」提供三种方式：

| 方式 | 行为 |
|---|---|
| 每次由 OpenSSH 提示登录 | 在 OpenSSH 自己的窗口输入，程序不保存这里输入的密码 |
| 记住密码 · 本机加密 | 在设置中填写 Mac 账户密码并保存，后续连接不用重复输入 |
| 仅使用现有 SSH 密钥 | 使用默认位置的 SSH 密钥或 ssh-agent，不弹密码窗口 |

**首次连接先选交互登录**，点「检查连接」，对照 Mac 核对主机指纹后再接受。记住密码和密钥模式只连接已经信任的主机，不会代替你接受陌生或发生变化的指纹。

程序只保存**一份密码**，使用 Windows 当前用户的 DPAPI 加密，并绑定主机、端口和用户名。更换其中任一项，都需要对应密码。同一连接已有密码时，输入框留空可沿用；填写新密码时，必须再次确认替换才会覆盖旧记录，换主机或账户时也一样。「忘记已存密码」经确认后删除本机记录。密码文件位于 `%LOCALAPPDATA%\WinMacBuild\Desktop\secure`，不写进项目或导出的工作区，不回显给界面、不发送给 AI，也不进入发布包。

记住密码模式只处理普通 SSH 密码认证，不处理二次验证、keyboard-interactive 或私钥口令；遇到这些情况请使用交互登录。加密记录属于当前 Windows 账户，复制到另一用户或电脑不能用来迁移密码。

连接参数以应用设置为准，不加载 SSH 配置文件中的主机规则。

## 和 VC 说要做什么

在右侧对话框打字，Enter 发送、Shift+Enter 换行；可随时停止生成。**不接入麦克风或语音识别。**

VC 的范围仅限本软件：解释设置、分析错误、帮助构建和调试。**实际操作由 Rust 本地规则识别你当前明确输入的指令，不由模型回复、日志附件或历史消息触发。**模型没有任意 Shell、源码编辑、任意文件读取、任意网络请求或原始 LLDB 命令的能力。

普通直接操作开始前会显示任务卡：列出动作、项目和受影响的设置，留出 **4 秒取消时间**。按 Esc 可取消待执行卡片，离开对话视图时暂停倒计时。执行时对应控件与状态会给出反馈，不会只在聊天里说“做了”。咨询性问题不启动构建；指令有歧义时先澄清，也不自动重试同一操作。卡片超时或项目、设置发生变化后，原操作不再有效；打开历史对话不会重放其中的操作。

VC 改过构建参数后，最近一次仍有效的任务卡会提供「恢复上次参数」。没有任务运行、设置仍与该卡片一致时，可以恢复这次改动的参数；**不撤销远端任务、不删除已取回的产物，也不回滚账户或连接设置**。后续操作或设置变化后，旧卡片的恢复入口会失效。

预览、调试、运行日志、签名 IPA 等需要额外决策的动作，会先要求确认。要求安装时，VC 最多打开现有安装面板，不能替你选设备、授予签名权限或点最终确认。构建是否成功以真实任务事件为准，不以 AI 的措辞为准。

### 配置模型和中转站

「AI 助手」只维护**一份可修改的接入配置**：提供商预设、接口协议、API 地址、模型 ID 和 API Key。模型名按中转站实际支持填写，不根据 Key 前缀猜厂商。

| 服务 | 协议 | API Base 示例 |
|---|---|---|
| OpenAI | Chat Completions 或 Responses | `https://api.openai.com/v1` |
| Claude | Anthropic Messages | `https://api.anthropic.com/v1` |
| DeepSeek | Chat Completions | `https://api.deepseek.com` |
| 豆包 / 火山方舟 | Chat Completions | `https://ark.cn-beijing.volces.com/api/v3` |
| 自定义中转站 | 选择该站实现的协议 | 站点文档中的 Base URL 或完整接口地址 |

预设只是起点，不保证每个站点、模型都接受相同参数。换站或换模型后先测试连接。**连接测试会发出模型请求，可能消耗额度或 Token。**鉴权失败、限流、网络错误和中断的回答会单独提示，不盲目重发。

只使用你愿意托付对话内容的中转站。远程接口要求 HTTPS，仅本机回环网关允许 HTTP。请求由 Rust 后端发送，WebView 不直接联网；不跟随重定向，不把密钥放进 URL。Key 使用 Windows 当前用户的 DPAPI 加密保存。换 API 地址时要重新填写 Key，不会偷偷把旧 Key 带到新站。

### 上下文和历史

默认只附上当前操作、平台和任务状态的脱敏摘要。**详细日志需逐次选择：**先预览脱敏片段，再决定这次是否发送。不自动附源码、局部变量、设备标识、签名资料或 API Key。脱敏只是防护，发送前仍应自己看一眼。

历史按钮显示每个**项目与接入端点下最近 30 个会话**。默认新建对话，点历史才继续旧会话。接入配置和历史按 Windows 当前用户加密，位于 `%LOCALAPPDATA%\WinMacBuild\Desktop\Assistant`；不保存可重复使用的原始日志附件。换项目或中转站会隔离历史，不自动把旧对话发给新站。支持删除会话和清空本地历史。

## 构建、安装和调试

拖入项目目录，或点「载入示例」使用内嵌的 **BuildCheck** Xcode 应用。展开「构建选项」设置 Scheme、架构、最低系统版本以及查看上传清单。找到多个 Xcode 项目时，在设置中指定相对路径 `.xcworkspace` 或 `.xcodeproj`。**Ctrl+Shift+B** 开始构建。

「安装到 iOS」默认选择模拟器。在 Mac 上创建或复用项目专用设备，可选择安装后启动。同 Bundle ID 的应用可能被替换，不会重置个人模拟器。

真机安装要求 **Mac 的 Xcode 实际能看到设备**。先配对、信任、开启开发者模式，并在 Mac 上配置开发签名。手机插在 Windows USB 上，不代表虚拟机可见。刷新列表、手动选择可用设备，构建后再核对应用、Team 和目标设备。自动更新描述文件、向 Apple 注册设备默认关闭，必须主动同意。安装与启动分别报告；真机验证仍需要你的硬件和有效签名配置。

分发 IPA 使用独立的签名导出流程，需要项目内的 `ExportOptions.plist`，并指定本地导出目的地。不上传 App Store Connect；签名失败不会生成“假 IPA”。macOS DMG 不会自动公证。

预览、运行日志、源码调试分别使用独立 Debug 构建；iOS 对应模拟器，不对应真机。使用与 SSH 相同的账户登录 Mac 桌面，并保留调试符号。试用 LLDB 时可设断点 `BuildCheck.mm:33`：停在 `main` 后按 **F5** 继续，**F10** 单步跳过，**F11** 单步进入，**Shift+F11** 跳出。点源码行号可以填写新断点。

预览显示前 12 秒启动输出，运行日志最长 60 秒，调试最长 5 分钟。为规避 Xcode 26 的 LLDB 问题，Objective-C 方法帧不自动展开对象。先正常停止再强制取消；若退出未确认，应在 Mac 检查目标进程。命中断点不代表清理已经成功。

## 存储和其他构建方式

只构建可信项目：Xcode Build Phase 等脚本以 Mac 账户执行，不是安全沙箱。同步上传变化文件、保留未变时间戳，只把删除映射到专用源码副本；无后台监听，不反向同步。可在 UTF-8 `.macbuildignore` 中增加 glob 排除项，不读取 `.gitignore`，不支持 `!` 反选。内置凭据过滤不能代替上传前检查。

设置、工作区和默认产物保留在 `%LOCALAPPDATA%\WinMacBuild\Desktop`，沿用原目录以兼容升级；Mac 缓存位于 `~/Library/Caches/WinMacBuild-v1`。保留回传 tar 以保存 Unix 权限和链接，构建失败不会覆盖成功结果。VS Code 按钮生成独立工作区、配置快照和构建快捷键。

通用项目自动检测顺序是 `CMakeLists.txt`、`Cargo.toml`、`build.ninja`。CMake 使用 Ninja；worker 优先使用可用的 Zig，否则使用 Apple Clang。独立 Ninja 规则须遵守目标设置。Cargo 需要在 Mac 装好目标标准库，例如 `rustup target add aarch64-apple-darwin`。检查 Mach-O 文件头不等于证明所有依赖支持所选的最旧系统。

## 从源码构建

使用 Visual Studio Developer PowerShell，准备 Rust MSVC、Windows SDK 和 Visual C++ 工具。测试还需要 Node.js、CMake、Ninja 和 tar。

```powershell
cargo test --release --locked
cargo build --release --locked
```

产物为 `target\release\VCMacRemoteBuilder.exe`。模型适配测试使用本地模拟网关，不使用真实客户 Key，不能据此保证每个中转站都兼容。记住密码测试使用隔离的模拟 SSH 和 helper 进程，不读取你的 Mac 凭据。macOS 工作流检查 Xcode 示例与 LLDB；实际 SSH 登录、中转站兼容性和真机部署仍需结合自己的环境验证。发布包仅含 EXE 与校验文件，不带缓存、凭据、对话或构建日志。

## 许可证

[GNU GPL v3](LICENSE)，`GPL-3.0-only`。
