# VCMacRemoteBuilder

[English](README.md) · [简体中文](README.zh-CN.md)

在 Windows 写代码，让 Mac 完成应用构建和打包。**VC 代表 V.Chord.Yu。** 客户端用 Rust 编写，只需一个 EXE：选择项目、查看日志，成功后取回应用包。

## Windows 上的 macOS 虚拟机，推荐 [Reims-Go](https://github.com/Nwflower/Reims-Go)

如果想在同一台 Windows 电脑上编辑代码、使用 macOS 编译环境，推荐试试 **Reims-Go**。它的「连接 → SSH」面板会直接显示转发地址，配置起来很方便。已有实体 Mac 的话，通过 SSH 连接也可以。

之前我们在 Reims-Go 的 Intel macOS 虚拟机中，分别用 C++20 和 Rust 构建了 **ARM64 / macOS 13.0** 与 **Intel / macOS 14.0** 两个版本。四份回传产物都检查了架构和最低系统版本，两个 Intel 程序也在虚拟机里运行通过。这里验证的是 C++/Rust 流程，不能据此声称 iOS 签名或商店分发已通过。

感谢 **Nwflower 和 Reims-Go 的贡献者们**。如果它也帮你省了事，欢迎去 [Reims-Go 仓库点个 Star](https://github.com/Nwflower/Reims-Go)。

v1.2 中，我们在 Reims-Go 的 Intel 客户机上用 Xcode 26.6 实测了 BuildCheck：ARM64 和 Intel 的 DMG 均通过校验，Intel 桌面预览可见，iPhoneOS ARM64 未签名包已回传。没有验证示例的真机签名或安装；这些打包结果不代表 v1.3 的 LLDB 流程已通过同样验证。

## 下载

**[下载 VCMacRemoteBuilder.exe](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/latest/download/VCMacRemoteBuilder.exe)** · [SHA-256 校验文件](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/latest/download/VCMacRemoteBuilder.exe.sha256) · [v1.3.0 发布页](https://github.com/cuianyu210/VCMacRemoteBuilder/releases/tag/v1.3.0)

发布版是**未签名的 Windows x64 程序**。请从本仓库下载、核对校验值，再自行判断是否信任该程序。校验值可以核对下载内容，不等同于代码签名证书。

```powershell
Get-FileHash .\VCMacRemoteBuilder.exe -Algorithm SHA256
```

界面为简体中文。Windows 需要系统 **OpenSSH 客户端**和 **Microsoft Edge WebView2 Runtime**；运行发布版不需要安装 Python、Node.js、Rust，也不用带着一堆配套脚本。

## 先选清楚要交付什么

| 模式 | 产物 | 前提 |
|---|---|---|
| **macOS 应用**（`macapp`，默认） | Xcode `.app` 与经过校验的压缩 `.dmg` | 完整 Xcode、macOS SDK、共享 Scheme |
| **签名 iOS 应用**（`ios`） | 导出的 `.ipa`，检查真机平台及团队签名 | 完整 Xcode、iPhoneOS SDK、正确的项目签名、证书/描述文件和 `ExportOptions.plist` |
| **iOS 编译检查**（`ioscheck`） | 未签名的 iPhoneOS `.app` 与 `-unsigned.zip` | 完整 Xcode、iPhoneOS SDK；用于验证编译 |
| **CMake / Cargo / Ninja** | 可执行文件、库或指定的构建输出 | 所选构建系统及项目工具链 |

**未签名 ZIP 不是 IPA，不能安装到 iPhone 或 iPad。** 签名导出失败就会报错，不会拿未签名包冒充 IPA。程序不上传 App Store Connect、不安装到真机，也不执行 macOS 公证。

macOS 模式可选择 ARM64、Intel 和最低系统版本。iOS **打包模式**固定构建 **ARM64 真机**版本，不是模拟器或 Mac Catalyst；最低 iOS 版本留空时沿用项目设置。设置部署版本并不能让不兼容的依赖自动支持旧系统。

## 准备 Mac

1. 在「系统设置 → 通用 → 共享」开启「远程登录」，只允许需要的构建账户。
2. 安装**完整 Xcode**，启动一次，完成许可确认和所需平台组件安装。确认当前开发者目录指向 Xcode，而不是仅有 Command Line Tools。
3. 安装 **Node.js 24**，提供能在非交互式终端中加载的 `activate.zsh`。只做 Xcode 构建时，**不要求安装 CMake、Ninja、Cargo 或 Zig**。
4. 要导出签名 IPA，先在 Mac 上配置好项目的团队及签名，并准备与当前 Xcode 和分发方式匹配的 `ExportOptions.plist`。

可以先在 Mac 终端检查：

```zsh
xcode-select -p
xcodebuild -version
xcodebuild -showsdks
```

公开默认值为 `127.0.0.1:2222`、用户 `builder`、DevKit 目录 `DevKit`（相对于 Mac 用户主目录）。请改成自己的地址和账户；实体 Mac 通常填写其主机名/IP，端口为 22。

以下示例只在文件**尚不存在**时创建激活脚本，不覆盖旧文件，也不安装工具：

```zsh
mkdir -p "$HOME/DevKit"
if [[ ! -e "$HOME/DevKit/activate.zsh" && ! -L "$HOME/DevKit/activate.zsh" ]]; then
  cat > "$HOME/DevKit/activate.zsh" <<'ZSH'
export PATH="/opt/homebrew/bin:/usr/local/bin:$HOME/.cargo/bin:$PATH"
ZSH
fi
/bin/zsh -f -c 'source "$HOME/DevKit/activate.zsh" </dev/null; node --version; xcrun --find xcodebuild'
```

每条 SSH 构建任务都会通过 `/bin/zsh -f` 加载该文件。不要在其中等待输入、启动交互 shell 或自动安装软件。应用不会改写原有 shell 启动文件或全局开发者设置。

## 构建与打包

1. 打开 `VCMacRemoteBuilder.exe`，填写连接信息并点「检查连接」。首次连接先核对 Mac 主机指纹。密码只在 OpenSSH 窗口输入，程序不保存密码。
2. 选择**包含工程的文件夹**，点「上传清单」。如果自动发现结果不唯一，在设置中填写相对于项目目录的 `.xcworkspace` 或 `.xcodeproj` 路径。
3. 填写共享 **Scheme**，或留空自动选择。选好产物类型、构建配置和平台设置；签名 IPA 还需填写导出配置的相对路径，默认 `ExportOptions.plist`。
4. 点击「构建并打包」，观察实时日志。完成后打开产物目录，其中包含回传归档、展开文件和报告。

「载入示例」提供真实的 **BuildCheck** Xcode 工程，内含共享的 `BuildCheck` Scheme 和 Objective-C++/C++20 应用，默认选择 `macapp / Release`。切到 `ioscheck` 可以检查未签名真机编译。示例不附带签名团队或 IPA 分发凭据。

CMake、Cargo 和独立 Ninja 仍然保留。其中「自动识别」只按 `CMakeLists.txt`、`Cargo.toml`、`build.ninja` 的顺序识别，不自动选择 Xcode 工程。Rust macOS 目标需要先在 Mac 激活环境，再安装所需标准库：

```zsh
rustup target add aarch64-apple-darwin
rustup target add x86_64-apple-darwin
```

## 预览、源码调试和运行日志

Xcode 模式提供三个独立入口，与应用打包分开：

| 操作 | 用途 |
|---|---|
| **预览** | 单独构建 Debug 应用，在 Mac 桌面或 iOS 模拟器中启动。 |
| **调试** | 启动 LLDB 会话；收到停止事件后，在「调试现场」显示源码位置、局部变量和调用栈。 |
| **运行日志** | 运行 Debug 应用，在有时间上限的观察会话中回传输出，不进入交互调试。 |

`ios` 和 `ioscheck` 的这三个入口都使用 **iOS 模拟器，不连接或安装到 iPhone/iPad 真机**。程序会创建或复用自己管理的模拟器；请先在 Xcode 中安装兼容的 iOS Simulator runtime。模拟器构建与打包用的真机 App、IPA 是两条独立流程。

请先用 SSH 对应的账户登录 Mac 图形桌面。Mac 预览和调试需要当前主机能够运行的架构；Debug 配置也应保留可用的调试符号。若 macOS 提示授权开发者工具，请在 Mac 上处理。启动失败或调试器附加被拒绝时会明确报错，不会显示为预览成功。

启动前可打开「调试现场」，填写相对于项目根目录的源码路径和行号，例如 `BuildCheck.mm`、`33`。停止后查看返回的源码、当前位置、变量和调用栈，使用「继续」「单步跳过」「单步进入」「跳出」「暂停」或「设断点」。源码缺失、变量被优化等情况会影响 LLDB 返回的内容；界面不接受任意 LLDB 命令或表达式。

**快速上手**：载入示例，在「调试现场」填入上面的文件和行号，点击「调试」。停在 main 后按 **F5** 继续，命中第 33 行后试试 **F10**（单步跳过）、**F11**（单步进入）和 **Shift+F11**（跳出）。点击源码行号可填入断点栏，再点「设断点」确认。调试会话最长 5 分钟，运行日志最长 60 秒，预览显示前 12 秒的启动输出。为兼容 Xcode 26，Objective-C 方法帧只显示源码和调用栈，不自动展开对象。

「停止」先请求正常结束调试；五秒后仍无响应，会出现「强制取消」，用于关闭当前 SSH 任务。调试不会发布新的分发归档，也不替换上次成功的应用包。要制作 DMG 或签名 IPA，请结束运行会话后使用「构建并打包」。

## 同步、产物与 VS Code

只构建**可信项目**：Xcode Build Phase 和其他构建脚本都在 Mac 账户下执行。独立构建目录不是安全沙箱。首次上传前请查看上传清单；内置排除规则不能识别所有敏感内容。

同步时上传发生变化的完整文件，保留未变文件的时间信息，并从专用镜像移除已删除的源码。它不是后台监听，也不是块级差分。额外排除项可写入 UTF-8 的 `.macbuildignore`；不读取 `.gitignore`，不支持 `!` 反选。源码符号链接和重解析点会被拒绝；Shell 脚本请使用 LF 换行。

为兼容旧版，设置与工作区快照仍保存在 `%LOCALAPPDATA%\WinMacBuild\Desktop`，默认产物位于其中的 `Results`。Mac 缓存仍为 `~/Library/Caches/WinMacBuild-v1`。本次构建或传输失败不会替换上次成功结果。原始 tar 保留 macOS 链接和权限，Windows 展开时跳过链接。

「用 VS Code 打开」会创建独立工作区，保存当时的构建设置，并提供 **Ctrl+Shift+B** 任务；不会替换项目自己的 `.vscode`。改过设置或移动 EXE 后，请从应用重新打开工作区。升级后也请检查保存的模式：旧版的「自动识别」不会悄悄变成 Xcode 模式。

## 从源码构建

Windows x64 需要 Rust MSVC 工具链和 Visual Studio C++ Build Tools，图标会在编译时嵌入。

```powershell
cargo build --release --locked
```

输出为 `target\release\VCMacRemoteBuilder.exe`。测试请在 **Visual Studio Developer PowerShell** 中执行，并确保 Node.js、CMake、Ninja、Cargo、`tar` 都在 `PATH`：

```powershell
cargo test --release --locked -- --nocapture
```

本地测试覆盖协议和产物检查，不能代替对实际 Mac SDK、签名身份及分发配置的验证。正式分发应用前，请在自己的 Mac 上完成相应测试。

## 许可证

[GNU GPL v3](LICENSE)，`GPL-3.0-only`。
