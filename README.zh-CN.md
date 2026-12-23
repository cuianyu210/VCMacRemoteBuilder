# MacRemoteBuilder

[English](README.md) | 简体中文

在 Windows 编辑代码，把 macOS 当作远程编译机。MacBuild 通过 SSH 增量同步源码，调用 CMake + Ninja、Cargo 或独立 Ninja，实时显示日志，成功后自动取回产物。

## Windows 上的 macOS 虚拟机，推荐使用 [Reims-Go](https://github.com/Nwflower/Reims-Go)

如果你也想在一台 Windows 电脑上写代码、编译 Mac 程序，**推荐试试 [Reims-Go](https://github.com/Nwflower/Reims-Go)**。我们尤其喜欢它的「连接 → SSH」面板：转发地址直接列在那里，照着填进 MacBuild 就能用。不必反复查虚拟机的 IP，也不用把 SSH 端口开放给整个局域网。

这次我们就在 Reims-Go 的 Intel macOS 虚拟机上，用 C++20 和 Rust 分别构建了 **ARM64（最低 macOS 13.0）** 和 **Intel（最低 macOS 14.0）** 两个版本。四份产物回传后都核对了架构和最低系统版本，两个 Intel 程序也在虚拟机里跑通了。

感谢 **Nwflower 和 Reims-Go 的贡献者们**，把虚拟机和 Windows 之间的连接做得这么顺手。如果它也帮你省了事，欢迎去 [Reims-Go 仓库点个 Star](https://github.com/Nwflower/Reims-Go)。已有实体 Mac 的话，直接用 SSH 连接也可以。

## 下载与运行

- [下载 MacBuild.exe](https://github.com/cuianyu210/MacRemoteBuilder/releases/latest/download/MacBuild.exe)
- [下载 SHA-256 校验文件](https://github.com/cuianyu210/MacRemoteBuilder/releases/latest/download/MacBuild.exe.sha256)
- 本文对应版本：`v1.1.0`。上面的链接始终指向最新发布版。

发布版为未签名的 Windows x64 程序。Windows 需要系统 **OpenSSH 客户端**和 **Microsoft Edge WebView2 Runtime**；运行发布版不需要 Python、Node.js、Rust 或 VS Code。下载后可在 PowerShell 中执行 `Get-FileHash .\MacBuild.exe -Algorithm SHA256`，与校验文件核对。

## 先准备 Mac

只构建你信任的项目。CMake 配置、Cargo build script 和 Ninja 规则都能在 Mac 上执行命令；SSH 加密传输不等于构建沙箱。

1. 在 macOS「系统设置 → 通用 → 共享」开启「远程登录」，只允许需要的用户访问。
2. 确认 Windows 能访问 Mac 的 SSH 端口。虚拟机可将 Windows 的 `127.0.0.1:2222` 转发到来宾的 `22`；实体 Mac 或桥接网络则填写实际地址及端口。
3. 在 Mac 安装 Node.js 24、CMake、Ninja，以及项目所需的 Rust/Cargo、Zig 或 Apple 开发工具。
4. 准备可在**非交互式 zsh** 中加载的环境文件，例如 `~/DevKit/activate.zsh`：

```zsh
# 按实际安装位置调整；这里只设置当前会话的环境。
export PATH="$HOME/DevKit/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
```

该文件不能等待输入、启动交互 shell 或退出当前 shell。应用每次通过 `/bin/zsh -f` 显式 `source` 它，不依赖 `.zshrc`；不会修改现有 shell 配置或安装工具。

```zsh
/bin/zsh -f -c 'source "$HOME/DevKit/activate.zsh"; node --version; cmake --version; ninja --version; cargo --version'
```

设置里的 DevKit 目录相对于 Mac 用户主目录：填 `DevKit`，不要填 `~/DevKit` 或带引号的路径。目录含空格时直接填写原文；在终端命令中则用 `"$HOME/目录名"` 保护路径。

## 连接与第一次构建

1. 打开 `MacBuild.exe`，进入「设置」。公开默认值为主机 `127.0.0.1`、端口 `2222`、用户 `builder`、DevKit 目录 `DevKit`；按实际环境修改。
2. 点击「检查连接」。首次连接时，在系统 OpenSSH 窗口核对 Mac 的主机指纹，再登录。MacBuild 不接收或保存密码、私钥内容；密钥登录沿用系统 OpenSSH 和 ssh-agent。启用免交互模式前，先完成主机信任和密钥配置。
3. 选择本地项目目录，或载入示例；点击「预览文件」，检查将要上传的内容。预览不会连接 Mac。
4. 选择构建方式、Debug/Release、目标架构和最低 macOS 版本，点击「开始编译」。也可先用「仅同步」检查传输。
5. 查看实时日志。成功后点击「打开产物目录」，保留 `artifacts.tar.gz` 和 `report.json` 以便分发或核对。

自动识别顺序为 `CMakeLists.txt`、`Cargo.toml`、`build.ninja`。一个目录有多个入口时，请手动选择构建方式。

## 架构与工具链

目标支持 **Intel `x86_64`** 和 **Apple Silicon `arm64` 的 macOS**，不是 iOS、模拟器或 Windows。最低系统版本必须与依赖和工具链相容；`arm64` 至少为 macOS 11.0。

- **CMake + Ninja**：自动传入架构、最低系统版本和独立编译器驱动。DevKit 的 PATH 中有 Zig 时优先使用 Zig；否则通过 `xcrun --sdk macosx` 使用 Apple Clang。
- **Apple Clang**：需要可用的 Apple Command Line Tools 或 Xcode 与 macOS SDK。要走此路径，请让该 DevKit 会话的 PATH 不包含 Zig。涉及 Apple Framework、SDK 或签名的项目应按项目要求准备 Apple 工具，不能假设 Zig 替代全部 SDK。
- **Cargo**：构建整个 workspace，并按所选架构传入目标 triple。先在 Mac 激活 DevKit，再安装需要的标准库：

```zsh
source "$HOME/DevKit/activate.zsh"
rustup target add aarch64-apple-darwin
rustup target add x86_64-apple-darwin
```

若 Rust 不是由 rustup 管理，请使用对应发行方式提供目标标准库。C/C++ 原生依赖也必须支持目标架构；交叉编译不代表能在编译机上直接运行另一架构的程序。

- **独立 Ninja**：在独立的增量副本中运行根目录 `build.ninja`。规则应使用 `CC`、`CXX` 或 `MACBUILD_ARCH`，不要硬编码本机编译器或架构；相对路径比本地绝对路径更可靠。
- 产物默认自动识别；自定义输出可在设置中按构建目录相对路径填写，以分号分隔，例如 `bin/demo; lib/libdemo.a`。不能指向构建目录之外。

取回后会检查识别到的 Mach-O 及静态库成员的架构、平台和最低系统版本。这不是运行时兼容性测试，也不会自动完成代码签名、公证或打包依赖。macOS 可执行文件不能直接在 Windows 运行。

## 同步、日志与 VS Code

同步按文件内容哈希判断变化，只上传新增或变更文件，并从专用镜像移除已删除文件。未变文件保留时间信息，供 Ninja 和 Cargo 复用缓存；这是文件级增量，不是大文件的块级差分。

默认跳过 `.git`、常见构建目录和一批凭据文件。可在项目根目录添加 UTF-8 的 `.macbuildignore`，每行一个 glob；支持注释，不支持 `!` 反选，也不能用它取消内置排除。始终先预览，不要依赖排除规则识别所有秘密。

源码符号链接和 Windows 重解析点会被拒绝；请先排除或改为普通文件。脚本应使用 LF 换行，可在项目 `.gitattributes` 中加入：

```gitattributes
*.sh text eol=lf
*.zsh text eol=lf
*.command text eol=lf
```

点击「用 VS Code 打开」生成独立工作区，再按 **Ctrl+Shift+B** 构建并取回。工作区保存当时的构建设置；更改设置后再次点击该按钮更新。不会改写项目自己的 `.vscode`，当前日志也不提供远程路径到本地源码的诊断跳转。

- Windows 设置、工作区和默认产物根目录位于 `%LOCALAPPDATA%\WinMacBuild\Desktop`；默认产物在其 `Results` 子目录，也可在设置中另选位置。
- 连接检查日志在产物根目录的 `logs` 中；构建日志保存在对应目标的结果目录中，与每轮产物文件夹同级。每轮成功结果单独保存，`LATEST.txt` 指向最近成功的一轮；失败不覆盖已有成功结果。
- Mac 专用镜像和按构建方式、配置、架构、最低系统版本分开的缓存位于 `~/Library/Caches/WinMacBuild-v1`，不使用现有项目工作副本。
- Windows 展开时跳过符号链接等特殊条目；原始 tar 保留这些条目及 Unix 权限，交付到 Mac 时优先使用该归档。

## 从源码构建与测试

在 **Visual Studio Developer PowerShell** 中进入仓库根目录。准备 Rust、Visual C++、Windows SDK，并确认 `node`、`cmake`、`ninja`、`tar` 均在 PATH：

```powershell
cargo test --release --locked
cargo build --release --locked
```

生成的程序为 `target\release\macbuild.exe`，发布时命名为 `MacBuild.exe`。CI 也应在带 MSVC 开发环境和上述工具的 Windows runner 中运行同一测试命令。

测试包含三种构建方式的本地协议、增量同步、失败保留、路径约束和 Mach-O 格式校验；本地测试替换 SSH 传输，不能证明真实 Mac 的网络、认证或交叉工具链可用。发布前还应连接 Mac，用两种目标架构分别完成示例构建，并核对取回报告。

## 停用或回滚

关闭应用和 VS Code 构建任务后，可换回旧版 exe。需要重建缓存时，先确认 Mac 没有残留构建进程，再将 `~/Library/Caches/WinMacBuild-v1` 改名备份；下次构建会重新创建。若日志提示锁仍被占用，也应先确认任务已结束，不能直接删除活动锁。保留 Windows 的设置和结果目录即可保留历史产物；整个过程不要求更改或移除原有 DevKit。

## 许可证

本项目采用 [GNU GPL v3](LICENSE)。
