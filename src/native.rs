use std::{env, path::Path, process::Command};

use anyhow::{bail, Context, Result};
use windows::{
    core::{w, HRESULT, PWSTR},
    Win32::{
        Foundation::{ERROR_CANCELLED, RPC_E_CHANGED_MODE},
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED,
        },
        UI::{
            Shell::{
                FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
                FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
            },
            WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
        },
    },
};

struct ComApartment;

impl Drop for ComApartment {
    fn drop(&mut self) {
        // Every successful CoInitializeEx, including S_FALSE, owns one reference.
        unsafe { CoUninitialize() }
    }
}

struct ShellText(PWSTR);

impl Drop for ShellText {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.as_ptr().cast())) }
    }
}

/// Call on the application's UI thread. Cancel is a normal `Ok(None)` result.
pub fn pick_folder() -> Result<Option<String>> {
    unsafe {
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if initialized == RPC_E_CHANGED_MODE {
            bail!("文件夹选择器必须在 STA 界面线程调用；当前线程使用了不兼容的 COM 模式。");
        }
        initialized.ok().context("初始化文件夹选择器失败")?;
        let _apartment = ComApartment;

        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
            .context("创建文件夹选择器失败")?;
        let options = dialog.GetOptions().context("读取选择器设置失败")?;
        dialog
            .SetOptions(
                options
                    | FOS_PICKFOLDERS
                    | FOS_FORCEFILESYSTEM
                    | FOS_PATHMUSTEXIST
                    | FOS_NOCHANGEDIR,
            )
            .context("设置文件夹选择器失败")?;
        dialog.SetTitle(w!("选择项目文件夹"))?;
        dialog.SetOkButtonLabel(w!("选择此文件夹"))?;

        // Do not accidentally make an unrelated foreground app our modal owner.
        let foreground = GetForegroundWindow();
        let mut process_id = 0;
        if !foreground.is_invalid() {
            GetWindowThreadProcessId(foreground, Some(&mut process_id));
        }
        let owner = (process_id == std::process::id()).then_some(foreground);
        if let Err(error) = dialog.Show(owner) {
            if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
                return Ok(None);
            }
            return Err(error).context("显示文件夹选择器失败");
        }

        let item = dialog.GetResult().context("读取选择的文件夹失败")?;
        let text = ShellText(item.GetDisplayName(SIGDN_FILESYSPATH)?);
        let selected = text.0.to_string().context("文件夹路径不是有效 Unicode")?;
        if !Path::new(&selected).is_dir() {
            bail!("选择的路径不是可访问的文件夹。");
        }
        Ok(Some(selected))
    }
}

/// Open an existing directory without invoking a command shell.
pub fn reveal(dir: &Path) -> Result<()> {
    let path = if dir.is_absolute() {
        dir.to_path_buf()
    } else {
        env::current_dir()?.join(dir)
    };
    if !path.is_dir() {
        bail!("文件夹不存在：{}", path.display());
    }
    let explorer = env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .context("找不到 Windows 系统目录")?
        .join("explorer.exe");
    Command::new(explorer)
        .arg(path)
        .spawn()
        .context("打开资源管理器失败")?;
    Ok(())
}
