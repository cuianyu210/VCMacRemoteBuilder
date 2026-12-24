use anyhow::{anyhow, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Instant,
};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::windows::WindowBuilderExtWindows,
    window::{Icon, WindowBuilder},
};
use windows::{
    core::{w, HSTRING},
    Win32::{
        System::Console::{AttachConsole, ATTACH_PARENT_PROCESS},
        UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR},
    },
};
use wry::{DragDropEvent, NewWindowResponse, WebContext, WebViewBuilder};
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    project: String,
    kind: String,
    scheme: String,
    project_file: String,
    export_plist: String,
    ios_min: String,
    break_file: String,
    break_line: u32,
    profile: String,
    arch: String,
    min_os: String,
    jobs: u32,
    artifacts: Vec<String>,
    host: String,
    port: u16,
    user: String,
    devkit: String,
    batch: bool,
    remember_password: bool,
    output: String,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            project: String::new(),
            kind: "macapp".into(),
            scheme: String::new(),
            project_file: String::new(),
            export_plist: "ExportOptions.plist".into(),
            ios_min: String::new(),
            break_file: String::new(),
            break_line: 0,
            profile: "Release".into(),
            arch: "x86_64".into(),
            min_os: "13.0".into(),
            jobs: 6,
            artifacts: vec![],
            host: "127.0.0.1".into(),
            port: 2222,
            user: "builder".into(),
            devkit: "DevKit".into(),
            batch: false,
            remember_password: false,
            output: String::new(),
        }
    }
}
enum Ui {
    Ipc(String),
    Assistant(Value),
    Show(Value),
    Finished(Value),
    Drag(String),
    Fatal,
}
fn notify_error(s: &str) {
    unsafe {
        let _ = MessageBoxW(
            None,
            &HSTRING::from(s),
            w!("VCMacRemoteBuilder"),
            MB_ICONERROR,
        );
    }
}
fn launch() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if let Some(code) = ssh_login::entry(&args) {
        std::process::exit(code);
    }
    let test = args.first().map(String::as_str) == Some("--ui-check");
    let _scratch = if test {
        Some(
            tempfile::Builder::new()
                .prefix("gui-test-")
                .tempdir_in(env::current_dir()?)?,
        )
    } else {
        None
    };
    let base = if let Some(t) = &_scratch {
        t.path().to_path_buf()
    } else {
        PathBuf::from(env::var_os("LOCALAPPDATA").context("无法定位本地应用目录")?)
            .join("WinMacBuild")
            .join("Desktop")
    };
    fs::create_dir_all(&base)?;
    let settings = base.join("settings.json");
    if args.first().map(String::as_str) == Some("--task") {
        let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
        let id = args.get(1).context("缺少工作区编号")?;
        ensure!(
            id.len() == 20 && id.bytes().all(|b| b.is_ascii_hexdigit()),
            "无效工作区"
        );
        let cfg: Config = serde_json::from_slice(&fs::read(
            base.join("Workspaces").join(format!("{id}.json")),
        )?)?;
        let send: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(|s| {
            use std::io::Write;
            let _ = std::io::stdout().write_all(s.as_bytes());
            let _ = std::io::stdout().flush();
        });
        let result = engine::run(
            &cfg,
            "build",
            &setup::results(&base, &cfg),
            send,
            Arc::new(AtomicBool::new(false)),
        );
        if let Err(e) = result {
            eprintln!("[VCMacRemoteBuilder] {e:#}");
            std::process::exit(1)
        }
        return Ok(());
    }
    let mut config: Config = if settings.exists() {
        serde_json::from_slice(&fs::read(&settings)?).context("本地设置文件有误")?
    } else {
        Config::default()
    };
    if let Some(folder) = args.first().filter(|a| Path::new(a).is_dir()) {
        config.project = folder.clone();
        config.scheme.clear();
        config.project_file.clear();
        config.export_plist = "ExportOptions.plist".into();
        config.artifacts.clear();
    }
    let ev = EventLoopBuilder::<Ui>::with_user_event().build();
    let proxy = ev.create_proxy();
    let icon = Icon::from_rgba(include_bytes!("../assets/icon.rgba").to_vec(), 64, 64).ok();
    let window = WindowBuilder::new()
        .with_title(concat!(
            "VCMacRemoteBuilder  ·  v",
            env!("CARGO_PKG_VERSION")
        ))
        .with_theme(Some(tao::window::Theme::Dark))
        .with_inner_size(LogicalSize::new(1140., 775.))
        .with_min_inner_size(LogicalSize::new(800., 575.))
        .with_window_icon(icon.clone())
        .with_taskbar_icon(icon)
        .with_visible(!test)
        .with_drag_and_drop(false)
        .build(&ev)?;
    let mut context = WebContext::new(Some(base.join("WebView")));
    let ipc = proxy.clone();
    let drag = proxy.clone();
    let opening = std::cell::Cell::new(true);
    let view = WebViewBuilder::new_with_web_context(&mut context)
        .with_background_color((8, 11, 12, 255))
        .with_html(
            include_str!("../assets/ui.html")
                .replace("/* VC_STYLE */", include_str!("../assets/chat.css"))
                .replace(
                    "<!-- VC_SETTINGS -->",
                    include_str!("../assets/ai-settings.html"),
                )
                .replace("<!-- VC_DIALOGS -->", include_str!("../assets/chat.html"))
                .replace(
                    "/* VC_SETTINGS_JS */",
                    include_str!("../assets/ai-settings.js"),
                )
                .replace("/* VC_CHAT_JS */", include_str!("../assets/chat.js")),
        )
        .with_devtools(false)
        .with_navigation_handler(move |uri| {
            (uri.starts_with("data:text/html;charset=utf-8;base64,") || uri == "about:blank")
                && opening.replace(false)
        })
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_drag_drop_handler(move |e| {
            if let DragDropEvent::Drop { paths, .. } = e {
                if let Some(path) = paths.into_iter().find(|p| p.is_dir()) {
                    let _ = drag.send_event(Ui::Drag(path.to_string_lossy().to_string()));
                }
            }
            true
        })
        .with_ipc_handler(move |r| {
            let _ = ipc.send_event(Ui::Ipc(r.body().clone()));
        })
        .build(&window)
        .context("启动界面失败，请确认系统已安装 Microsoft Edge WebView2")?;
    let mut active: Option<Arc<AtomicBool>> = None;
    let mut commands: Option<std::sync::mpsc::SyncSender<Value>> = None;
    let mut pending_install = false;
    let mut agent = assistant::Agent::new(base.clone());
    let mut project = config.project.clone();
    let mut debugging = false;
    let mut latest: Option<PathBuf> = None;
    let mut closing = false;
    if test {
        let p = proxy.clone();
        thread::spawn(move || {
            thread::sleep(std::time::Duration::from_secs(16));
            let _ = p.send_event(Ui::Fatal);
        });
    }
    ev.run(move |event,_,flow|{
        let _keep=(&window,&context,&_scratch);
        *flow=ControlFlow::Wait;
        let send=|v:Value|{let _=view.evaluate_script(&format!("window.receive({});",v));};
        match event{
            Event::WindowEvent{event:WindowEvent::CloseRequested,..}=>{
                agent.shutdown();
                if let Some(flag)=&active{closing=true;flag.store(true,Ordering::Relaxed);}else{*flow=ControlFlow::Exit;}
            }
            Event::UserEvent(Ui::Assistant(v))=>agent.callback(v,&send),
            Event::UserEvent(Ui::Show(v))=>{
                if v["op"]=="deviceEvent" && v["data"]["event"]=="ready" {pending_install=true;}
                send(v)
            }
            Event::UserEvent(Ui::Finished(v))=>{
                debugging=false;agent.complete(&v);
                active=None;commands=None;pending_install=false;
                if let Some(path)=v["dir"].as_str(){latest=Some(PathBuf::from(path));}
                send(v);
                if closing{*flow=ControlFlow::Exit;}
            }
            Event::UserEvent(Ui::Drag(s))=>if active.is_none()&&!agent.busy()&&!agent.running(){
                latest=None;project=s.clone();agent.project(&project);send(json!({"op":"project","path":s}))
            }else{send(json!({"op":"aiNotice","text":"请先结束当前请求，再切换项目。"}))},
            Event::UserEvent(Ui::Ipc(s))=>{
                let s=zeroize::Zeroizing::new(s);
                let mut error_op="error";
                let handle=(||->Result<()>{
                    let mut msg:Value=serde_json::from_str(&s).context("界面请求格式有误")?;
                    let new_password=zeroize::Zeroizing::new(match msg.get_mut("sshPassword") {
                        Some(Value::String(value)) => std::mem::take(value),
                        _ => String::new()
                    });
                    let initial_op=msg["op"].as_str().context("未知请求")?;
                    let from_chat=initial_op.starts_with("ai");
                    if matches!(initial_op,"results"|"outputs") { error_op="outputsError"; }
                    if matches!(initial_op,"run"|"choose"|"sample"|"save"|"vscode"|"forgetPassword"|"results"|"outputs")
                        && (agent.running() || agent.busy()) {
                        return Err(anyhow!("助手指令仍在处理，请等它显示操作预览后再操作。"));
                    }
                    if from_chat {
                        error_op=if matches!(initial_op,"aiSave"|"aiTest"|"aiClear"){"aiSettingsError"}else{"aiError"};
                        let p=proxy.clone();
                        let result=agent.handle(&msg,active.is_some(),debugging,&project,&send,Arc::new(move|v|{let _=p.send_event(Ui::Assistant(v));}));
                        if let Some(Value::String(key))=msg.get_mut("profile").and_then(|v|v.get_mut("key")){zeroize::Zeroize::zeroize(key);}
                        let Some(next)=result? else{return Ok(())};
                        msg=next;
                    }else if agent.busy() && matches!(initial_op,"run"|"choose"|"sample"|"save"|"vscode"|"forgetPassword"){
                        send(json!({"op":"aiNotice","text":"有一张操作卡正在等待处理。请先确认或取消。"}));return Ok(())
                    }
                    let acknowledge=||{if from_chat{send(msg["receipt"].clone());}};
                    let op=msg["op"].as_str().context("未知请求")?;
                    match op{
                        "ready"=>{
                            send(json!({"op":"init","cfg":config,"test":test,"sshSaved":ssh_login::has(&base,&config),"sshStored":ssh_login::stored(&base)}));
                            match agent.initial(&config){
                                Ok(v)=>send(v),Err(_)=>send(json!({"op":"aiNotice","text":"本机 AI 配置未能解密。请在接入设置中重新配置，手动功能不受影响。"}))
                            }
                        }
                        "openInstall" if from_chat=>{acknowledge();send(json!({"op":"aiOpenInstall"}));},
                        "forgetPassword" if active.is_none() && msg["confirmed"]==true=>{
                            ssh_login::clear(&base)?;config.remember_password=false;
                            setup::save(&settings,&config)?;
                            send(json!({"op":"forgotPassword"}));
                        }
                        "verified" if test=>{
                            if msg["ok"]==true {*flow=ControlFlow::Exit;}
                            else {*flow=ControlFlow::ExitWithCode(6);}
                        }
                        "cancel"=>if let Some(f)=&active {f.store(true,Ordering::Relaxed);},
                        "installDecision"=>{
                            if pending_install {
                                pending_install=false;
                                if let Some(tx)=&commands {
                                    let _=tx.try_send(json!({"op":"installDecision","allow":msg["allow"].as_bool()==Some(true)}));
                                }
                            }
                        }
                        "debugCommand"=>{
                            if let Some(tx)=&commands {
                                match engine::debug_command(&msg["cmd"]) {
                                    Ok(c)=>if tx.try_send(c).is_err(){send(json!({"op":"log","text":"指令未发送，调试会话已结束或正在处理上一条指令。\n"}));},
                                    Err(e)=>{
                                        let op=msg["cmd"]["op"].as_str().unwrap_or("");
                                        let recoverable=matches!(op,"break"|"pause"|"continue"|"next"|"step"|"out");
                                        send(json!({"op":"debugEvent","data":{"event":"error","recoverable":recoverable,"command":op,"text":e.to_string()}}))
                                    }
                                }
                            }
                        }
                        "results"|"outputs"=>{
                            let path=latest.clone().unwrap_or_else(||setup::results(&base,&config));
                            fs::create_dir_all(&path)?;native::reveal(&path)?;
                            acknowledge();
                            if from_chat { send(json!({"op":"aiOpenedOutputs"})); }
                        }
                        "choose"|"output"|"sample" if active.is_none() && !agent.running()=>{
                            let path=if op=="sample"{Some(setup::sample(&base)?)}else{native::pick_folder()?};
                            if let Some(path)=path{
                                if op!="output"{latest=None;project=path.clone();agent.project(&project);}
                                send(json!({"op":if op=="output"{"output"}else{"project"},"path":path}));
                            }
                        }
                        "run"|"save"|"vscode" if active.is_none()=>{
                            let cfg:Config=serde_json::from_value(msg["cfg"].clone()).context("请填写正确的设置")?;
                            ensure!((1..=128).contains(&cfg.jobs)&&cfg.port>0,"请检查端口和并行任务数");
                            ensure!(cfg.output.is_empty()||Path::new(&cfg.output).is_absolute(),"产物目录需要是绝对路径");
                            let action=msg["action"].as_str().unwrap_or("").to_string();
                            if test && !(op=="run"&&action=="list" || op=="save"){return Err(anyhow!("测试模式不允许启动远端任务"))}
                            if op!="run" || action=="build" { engine::validate_target(&cfg)?; }
                            ensure!(cfg.project==project,"项目已切换，请重新选择当前项目。");
                            ensure!(!(cfg.remember_password && cfg.batch),"记住密码与仅密钥登录不能同时使用。");
                            if op=="save"&&!from_chat && cfg.remember_password{
                                if !new_password.is_empty(){
                                    ensure!(!ssh_login::stored(&base)||msg["replaceConfirmed"]==true,"请确认替换本机已保存的密码。");
                                    ssh_login::save(&base,&cfg,&new_password)?
                                }
                                else{ensure!(ssh_login::has(&base,&cfg),"请为当前主机、端口和用户名输入登录密码。");}
                            }
                            if config.project!=cfg.project||config.output!=cfg.output||config.profile!=cfg.profile||config.kind!=cfg.kind||config.arch!=cfg.arch||config.min_os!=cfg.min_os||config.ios_min!=cfg.ios_min||config.scheme!=cfg.scheme||config.project_file!=cfg.project_file{latest=None;}
                            setup::save(&settings,&cfg)?;
                            config=cfg.clone();
                            if op=="save"{acknowledge();send(json!({"op":"saved","assistant":from_chat,"sshSaved":ssh_login::has(&base,&cfg),"sshStored":ssh_login::stored(&base)}));return Ok(());}
                            if op=="vscode"{let t=setup::open_vscode(&base,&cfg)?;send(json!({"op":"info","text":t}));return Ok(());}
                            ensure!(["doctor","build","list","sync","preview","debug","logs","devices","deploy","siminstall"].contains(&action.as_str()),"未知操作");
                            acknowledge();
                            debugging=action=="debug";
                            let p=proxy.clone();let p2=proxy.clone();let token=Arc::new(AtomicBool::new(false));active=Some(token.clone());
                            let mut cfg=cfg;
                            let mut live=None;
                            if matches!(action.as_str(),"preview"|"debug"|"logs"|"devices"|"deploy"|"siminstall") {
                                cfg.profile="Debug".into();
                                let installing=matches!(action.as_str(),"devices"|"deploy"|"siminstall");
                                if installing {cfg.kind=if action=="deploy"{"ios".into()}else{"ioscheck".into()};}
                                let(tx,rx)=std::sync::mpsc::sync_channel(24);
                                commands=Some(tx);
                                let pe=proxy.clone();
                                live=Some(engine::Control{rx,device:msg["device"].clone(),event:Box::new(move|data| {
                                    let op=if installing{"deviceEvent"}else{"debugEvent"};
                                    let _=pe.send_event(Ui::Show(json!({"op":op,"data":data})));
                                })});
                            }
                            let out=setup::results(&base,&cfg);
                            thread::spawn(move||{
                                let start=Instant::now();
                                let emit:Arc<dyn Fn(&str)+Send+Sync>=Arc::new(move |s|{
                                    let _=p.send_event(Ui::Show(json!({"op":"log","text":s})));
                                });
                                let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||engine::run_live(&cfg,&action,&out,emit,token.clone(),live))).unwrap_or_else(|_|Err(anyhow!("构建任务异常结束")));
                                let ok=result.is_ok();let error=result.as_ref().err().map(|e|format!("{e:#}"));
                                let dir=result.ok().flatten();
                                let _=p2.send_event(Ui::Finished(json!({"op":"done","action":action,"ok":ok,"error":error,"dir":dir,"cancelled":token.load(Ordering::Relaxed),"seconds":start.elapsed().as_secs_f64()})));
                            });
                        }
                        _=>{}
                    } Ok(())
                })();
                if let Err(e)=handle{send(json!({"op":error_op,"text":format!("{e:#}")}));}
            }
            Event::UserEvent(Ui::Fatal) if test=>*flow=ControlFlow::ExitWithCode(8),
            _=>{}
        }
    });
}
fn main() {
    if let Err(e) = launch() {
        if !env::args().any(|a| a == "--ui-check") {
            notify_error(&format!("{e:#}"));
        }
        std::process::exit(1);
    }
}
