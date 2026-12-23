use super::Config;
use anyhow::{ensure, Context, Result};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

pub fn save(path: &Path, c: &Config) -> Result<()> {
    let parent = path.parent().context("无效设置路径")?;
    fs::create_dir_all(parent)?;
    let mut f = tempfile::NamedTempFile::new_in(parent)?;
    f.write_all(&serde_json::to_vec_pretty(c)?)?;
    f.as_file().sync_all()?;
    f.persist(path).map_err(|e| e.error)?;
    Ok(())
}
pub fn sample(base: &Path) -> Result<String> {
    let dir = base.join("Example");
    let files: &[(&str, &[u8])] = &[
        (
            "CMakeLists.txt",
            include_bytes!("../assets/example/CMakeLists.txt"),
        ),
        ("main.cpp", include_bytes!("../assets/example/main.cpp")),
        ("Cargo.toml", include_bytes!("../assets/example/Cargo.toml")),
        ("Cargo.lock", include_bytes!("../assets/example/Cargo.lock")),
        (
            "src/main.rs",
            include_bytes!("../assets/example/src/main.rs"),
        ),
        (
            "build.ninja",
            include_bytes!("../assets/example/build.ninja"),
        ),
        (
            "generate.cjs",
            include_bytes!("../assets/example/generate.cjs"),
        ),
        ("hello.in", include_bytes!("../assets/example/hello.in")),
    ];
    if !dir.exists() {
        fs::create_dir_all(base)?;
        let tmp = tempfile::Builder::new().prefix("demo-").tempdir_in(base)?;
        fs::create_dir(tmp.path().join("src"))?;
        for (name, bytes) in files {
            fs::write(tmp.path().join(name), bytes)?;
        }
        fs::rename(tmp.path(), &dir)?;
    }
    Ok(dir.to_string_lossy().into_owned())
}
pub fn results(base: &Path, c: &Config) -> PathBuf {
    if c.output.trim().is_empty() {
        base.join("Results")
    } else {
        PathBuf::from(&c.output)
    }
}
pub fn open_vscode(base: &Path, c: &Config) -> Result<String> {
    let project = Path::new(&c.project);
    ensure!(
        project.is_absolute() && project.is_dir(),
        "请先选择项目目录"
    );
    let id = format!("{:x}", Sha256::digest(c.project.to_lowercase().as_bytes()))[..20].to_string();
    let d = base.join("Workspaces");
    fs::create_dir_all(&d)?;
    let file = d.join(format!("MacBuild-{id}.code-workspace"));
    let cmd = env::current_exe()?;
    let task = json!({"label":"MacBuild: 远程编译并取回","type":"process","command":cmd,
        "args":["--task",id],"problemMatcher":[],"group":{"kind":"build","isDefault":true},
        "presentation":{"reveal":"always","panel":"dedicated","focus":true},"runOptions":{"instanceLimit":1}});
    let mut ws = json!({"folders":[{"path":c.project}],"tasks":{"version":"2.0.0","tasks":[task]}});
    if file.exists() {
        let old: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)
            .context("此工作区已被手动改动；请先备份并改名")?;
        if old["tasks"]["tasks"][0]["args"] != ws["tasks"]["tasks"][0]["args"] {
            anyhow::bail!("同名工作区已被改动，请先备份并改名")
        }
        let exe_changed = old["tasks"]["tasks"][0]["command"] != ws["tasks"]["tasks"][0]["command"];
        ws = old;
        if exe_changed {
            ws["tasks"]["tasks"][0]["command"] = json!(cmd);
            let bak = d.join(format!(
                "MacBuild-{id}-{}.bak",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_nanos()
            ));
            fs::copy(&file, bak)?;
            fs::write(&file, serde_json::to_vec_pretty(&ws)?)?;
        }
    } else {
        fs::write(&file, serde_json::to_vec_pretty(&ws)?)?;
    }
    save(&d.join(format!("{id}.json")), c)?;
    let mut message = format!("[工作区] {}\n", file.display());
    for (var, path) in [
        ("LOCALAPPDATA", "Programs/Microsoft VS Code/Code.exe"),
        ("ProgramFiles", "Microsoft VS Code/Code.exe"),
        ("ProgramFiles(x86)", "Microsoft VS Code/Code.exe"),
    ] {
        if let Some(folder) = env::var_os(var) {
            let code = PathBuf::from(folder).join(path);
            if code.is_file() {
                Command::new(code).arg("--new-window").arg(&file).spawn()?;
                message += "在 VS Code 中按 Ctrl+Shift+B 开始远程编译。\n";
                return Ok(message);
            }
        }
    }
    message += "未找到 VS Code，请在编辑器中打开上面的工作区文件。\n";
    Ok(message)
}
