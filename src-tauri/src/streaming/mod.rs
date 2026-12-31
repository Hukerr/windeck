//! Sunshine host integration. All privileged actions go through the existing
//! WinDeck worker and are revalidated there. No Moonlight traffic or account
//! credentials pass through the UI except for a user-entered login or PIN.
mod admin;
mod local;
mod machine;
pub(crate) mod maintenance;
mod release;
#[cfg(test)]
mod tests;
mod updates;

use crate::{
    core::{
        actions::ElevatedExecutor,
        store::Store,
        types::{ElevatedCommand, RiskLevel},
        updater, win_util,
    },
    AppState,
};
use admin::{Access, Admin};
use local::{Client, Session};
use machine::Host;
use maintenance::{Job, Op};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{sync::atomic::Ordering, thread, time::Duration};
use tauri::{AppHandle, Emitter, Manager};
use updates::{now, Preferences};

type Result<T> = std::result::Result<T, String>;
fn err<T>(message: &str) -> Result<T> {
    Err(message.to_owned())
}
const WAIT: &str = "正在处理另一项串流操作，请稍后重试。";
const AGAIN: &str = "请先重新检测本机串流环境。";
const CONFIRM: &str = "请先确认这次操作对电脑的影响。";
const PROGRESS: &str = "windeck://streaming-progress";
const UPDATE_HELPER: &str = "请先更新 WinDeck 的本机管理组件，再使用串流维护功能。";

// Resolve the signed, active worker. Only legacy hosts consult the original entry.
// This is only a compatibility check. The signed entry, UAC approval and
// worker-side checks remain mandatory for every privileged action.
fn worker_supported(version: Option<&str>) -> bool {
    version.is_some_and(|v| v == "0.2.12" || updater::compare_versions("0.2.12", v) > 0)
}

fn worker_update() -> Option<Value> {
    let version = crate::quietshift::entry_version();
    (!worker_supported(version.as_deref())).then(|| json!({
        "version": version, "mode": updater::detect_install_mode(),
        "release": format!("{}/tag/v{}",updater::GITHUB_RELEASES_URL,updater::current_app_version())
    }))
}

fn maintenance_error(message: String) -> String {
    if message.contains("unknown variant `streaming`") {
        UPDATE_HELPER.into()
    } else {
        message
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Request {
    Inspect,
    Session,
    Pending,
    Check,
    Preferences {
        daily: bool,
        automatic: bool,
        confirmed: bool,
    },
    Maintain {
        op: Op,
        confirmed: bool,
    },
    Initialize {
        confirmed: bool,
    },
    Login {
        user: String,
        secret: String,
    },
    Personalize {
        user: String,
        secret: String,
        confirmed: bool,
    },
    Pair {
        id: String,
        pin: String,
        name: String,
    },
    Revoke {
        id: String,
        confirmed: bool,
    },
    RevokeAll {
        confirmed: bool,
    },
    AddDefaults {
        confirmed: bool,
    },
    Open {
        page: Page,
    },
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Page {
    Console,
    Pin,
    Apps,
    Config,
    Logs,
    Release,
    Instructions,
}
#[derive(Default)]
struct ManagerState {
    operation: Mutex<()>,
    last: Mutex<Option<Host>>,
}
fn confirm(confirmed: bool) -> Result<()> {
    if !confirmed {
        return err(CONFIRM);
    }
    Ok(())
}
fn admin<'s>(store: &'s Store, h: &Host) -> Result<Admin<'s, Client>> {
    Ok(Admin {
        store,
        api: Client::new(store, h)?,
    })
}
fn status(store: &Store, h: &Host) -> Access {
    if !h.control() {
        return Access::flag("inactive", "");
    }
    match admin(store, h) {
        Ok(a) => a
            .status()
            .unwrap_or_else(|e| Access::flag("unavailable", &e)),
        Err(e) => Access::flag("trust", &e),
    }
}
fn snapshot(app: &AppHandle, h: Host, message: &str) -> Value {
    let state = app.state::<AppState>();
    let store = state.engine.store();
    let session = h.session();
    let access = status(store, &h);
    let mut prefs = Preferences::load(store);
    prefs.notice = maintenance_error(prefs.notice);
    let helper = worker_update();
    let can_upgrade = helper.is_none()
        && h.managed
        && h.service_ok
        && !h.custom_cert
        && !h.upnp
        && !h.apollo
        && !h.foreign
        && !h.external_state
        && h.config
        && h.running()
        && session == Session::Free
        && h.lan().is_ok()
        && !h.root.join(r"scripts\add-firewall-rule.bat").exists();
    let value = json!({"host":h,"access":access,"session":session,"message":message,"prefs":prefs,
        "hasUpdate":prefs.newer(&h.version),"canUpgrade":can_upgrade,"workerUpdate":helper});
    *app.state::<ManagerState>().last.lock() = Some(h);
    value
}
fn page_url(page: Page, h: Option<&Host>) -> Result<String> {
    let path = match page {
        Page::Release => {
            return Ok("https://github.com/SunshineStream/Sunshine/releases/latest".into())
        }
        Page::Instructions => {
            return Ok("https://docs.lizardbyte.dev/projects/sunshine/latest/".into())
        }
        Page::Console => "",
        Page::Pin => "pin",
        Page::Apps => "apps",
        Page::Config => "config",
        Page::Logs => "troubleshooting",
    };
    let h = h.ok_or(AGAIN)?;
    if h.foreign || h.apollo || !h.service_ok || !h.running() || !h.config || h.port > 65514 {
        return err(AGAIN);
    }
    Ok(format!("https://localhost:{}/{path}", h.port + 1))
}
fn progress(app: &AppHandle, phase: &str, received: u64, total: u64) {
    let _ = app.emit_to(
        crate::tray::MAIN_WINDOW_LABEL,
        PROGRESS,
        json!({"phase":phase,"received":received,"total":total}),
    );
}
fn maintain(app: &AppHandle, op: Op, h: Host, background: bool) -> Result<(Host, String)> {
    // Fail before downloading anything, even for direct IPC or background jobs.
    if worker_update().is_some() {
        return err(UPDATE_HELPER);
    }
    let state = app.state::<AppState>();
    let store = state.engine.store();
    let mut prefs = Preferences::load(store);
    let pkg = op.package();
    let mut release = None;
    if pkg == Some(release::Package::Sunshine) {
        if op == Op::Enable {
            h.can_enable()?
        }
        progress(app, "checking", 0, 0);
        let found = release::latest()?;
        if op == Op::Upgrade
            && prefs
                .latest
                .as_ref()
                .is_none_or(|r| r.version != found.version || r.digest != found.digest)
        {
            return err("官方发布内容有变化，请重新检查更新并查看版本说明。");
        }
        release = Some(found)
    }
    op.guard(&h, release.as_ref())?;
    let file = if let Some(package) = pkg {
        let src = release::Source::new(package, release.as_ref())?;
        Some(src.download(|n, total| {
            progress(
                app,
                if n == total {
                    "verifying"
                } else {
                    "downloading"
                },
                n,
                total,
            )
        })?)
    } else {
        None
    };
    if background && !idle_for_update() {
        return err("电脑正在全屏使用或被锁定，已保留原版本。");
    }
    if matches!(op, Op::Upgrade | Op::ViGem | Op::VirtualHid) && h.running() {
        h.require_free()?
    }
    progress(app, "authorizing", 0, 0);
    let job = Job {
        op,
        source: file.as_ref().map(|s| s.0.clone()),
        version: release.as_ref().map(|r| r.version.clone()),
    };
    let outcome = state.elevation.execute(ElevatedCommand::Streaming { job });
    // Audit only the operation and result; never send API bodies to the action engine.
    let _ = store.insert_audit(
        "streaming",
        "sunshine.maintenance",
        "串流服务维护",
        RiskLevel::Elevated,
        true,
        if outcome.is_ok() { "success" } else { "failed" },
        &format!("Sunshine {op:?}"),
        "{}",
        "{}",
        None,
        None,
    );
    let receipt = outcome.map_err(|e| maintenance_error(e.to_string()))?;
    progress(app, "verifyingService", 0, 0);
    let mut after = machine::inspect()?;
    if receipt["reboot"] == true {
        return Ok((
            after,
            "安装程序要求重启 Windows。请保存工作后自行重启。".into(),
        ));
    }
    if let Some(digest) = receipt["identity"].as_str() {
        if h.root != after.root {
            return err(AGAIN);
        }
        Client::remember(store, &after, digest)?;
    } else if op == Op::Trust {
        return err("无法读取本机服务的公开证书。请检查安装位置或使用官方管理页。");
    }
    if let Some(r) = release {
        if op == Op::Enable {
            prefs.enabled(r)
        } else {
            prefs.completed(r)
        }
        prefs.save(store)?;
    }
    if matches!(
        op,
        Op::Enable | Op::Start | Op::Repair | Op::Upgrade | Op::Trust
    ) {
        if !after.config || !after.running() {
            after = machine::inspect()?
        }
        if after.running() {
            for _ in 0..12 {
                if matches!(after.session(), Session::Busy | Session::Free) {
                    break;
                }
                thread::sleep(Duration::from_millis(500));
            }
        }
        if op == Op::Enable && after.managed && after.control() {
            let admin = admin(store, &after)?;
            if admin.status()?.state == "new" {
                admin.initialize()?
            }
            if after.session() == Session::Free {
                admin.add_defaults(&after)?
            }
        }
        if !matches!(after.session(), Session::Free | Session::Busy) {
            return err("服务尚未提供串流。请打开显示器，稍后点击检测并修复。");
        }
    }
    let msg = match op {
        Op::ViGem | Op::VirtualHid => "请在串流结束后重启串流服务，以便加载手柄驱动。",
        Op::Upgrade => "已升级 Sunshine 并保留原来的启动方式。",
        Op::Stop => "串流服务已关闭。",
        Op::Automatic => "已设置随 Windows 启动。",
        Op::Manual => "已关闭随 Windows 启动，当前串流不受影响。",
        _ => "",
    };
    Ok((after, msg.into()))
}

fn run(app: &AppHandle, req: Request) -> Result<Value> {
    let service = app.state::<ManagerState>();
    let _exclusive = service.operation.try_lock().ok_or(WAIT)?;
    let state = app.state::<AppState>();
    let store = state.engine.store();
    let cached = || service.last.lock().clone().ok_or_else(|| AGAIN.to_string());
    match req {
        Request::Inspect => Ok(snapshot(app, machine::inspect()?, "")),
        Request::Session => Ok(json!(cached()?.session())),
        Request::Pending => Ok(json!(admin(store, &cached()?)?.pending()?)),
        Request::Check => {
            Preferences::load(store).check(store)?;
            Ok(snapshot(app, cached()?, "已检查 Sunshine 官方稳定版。"))
        }
        Request::Preferences {
            daily,
            automatic,
            confirmed,
        } => {
            if automatic {
                if worker_update().is_some() {
                    return err(UPDATE_HELPER);
                }
                confirm(confirmed)?
            }
            let h = cached()?;
            if !h.installed || automatic && (!h.managed || !daily) {
                return err("只有 WinDeck 管理的安装可以开启自动安装。");
            }
            let mut prefs = Preferences::load(store);
            prefs.select(daily, automatic);
            prefs.save(store)?;
            Ok(snapshot(app, h, ""))
        }
        Request::Open { page } => {
            let target = page_url(page, service.last.lock().as_ref())?;
            win_util::open_trusted_https(&target).map_err(|_| "无法打开浏览器。")?;
            Ok(Value::Null)
        }
        Request::Maintain { op, confirmed } => {
            confirm(confirmed)?;
            let result = maintain(app, op, machine::inspect()?, false);
            progress(app, "idle", 0, 0);
            let (host, msg) = result?;
            Ok(snapshot(app, host, &msg))
        }
        request => {
            let h = cached()?;
            let a = admin(store, &h)?;
            let msg = match request {
                Request::Initialize { confirmed } => {
                    confirm(confirmed)?;
                    a.initialize()?;
                    "本机管理账户已由 Windows 加密保存。"
                }
                Request::Login { user, secret } => {
                    a.sign_in(&user, &secret)?;
                    "已连接原有管理账户。"
                }
                Request::Personalize {
                    user,
                    secret,
                    confirmed,
                } => {
                    confirm(confirmed)?;
                    a.personalize(&user, &secret)?;
                    "可以用新账户登录官方管理页面。"
                }
                Request::Pair { id, pin, name } => {
                    // The network may have changed while waiting for a PIN.
                    let current = machine::inspect()?;
                    if current.root != h.root
                        || current.port != h.port
                        || !current.control()
                        || !current.connected
                        || !current.private_lan
                        || !current.ports_known
                        || !current.ports.is_empty()
                    {
                        return err("请确认已连接家庭专用网络并重新检测。");
                    }
                    a.pair(&id, &pin, &name)?;
                    "配对成功。回到掌机，选择桌面或 Steam 大屏幕。"
                }
                Request::Revoke { id, confirmed } => {
                    a.unpair(Some(&id), confirmed, || h.require_free())?;
                    "这台设备下次连接需要重新配对。"
                }
                Request::RevokeAll { confirmed } => {
                    a.unpair(None, confirmed, || h.require_free())?;
                    "已解除全部设备授权。"
                }
                Request::AddDefaults { confirmed } => {
                    confirm(confirmed)?;
                    a.add_defaults(&h)?;
                    "已补齐串流入口，原有应用仍保留。"
                }
                _ => return err(AGAIN),
            };
            Ok(snapshot(app, h, msg))
        }
    }
}

#[tauri::command]
pub(crate) async fn streaming(
    window: tauri::WebviewWindow,
    request: Request,
    _flight: crate::quietshift::Work,
) -> Result<Value> {
    if window.label() != crate::tray::MAIN_WINDOW_LABEL {
        return err("仅限 WinDeck 主窗口。");
    }
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _work = _flight;
        run(&app, request)
    })
    .await
    .map_err(|_| "串流任务意外结束，请重新检测。".to_string())?
}

fn idle_for_update() -> bool {
    use windows::Win32::{
        System::SystemInformation::GetTickCount64,
        UI::{
            Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
            Shell::{SHQueryUserNotificationState, QUNS_ACCEPTS_NOTIFICATIONS},
        },
    };
    let mut last = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    unsafe {
        SHQueryUserNotificationState().ok() == Some(QUNS_ACCEPTS_NOTIFICATIONS)
            && GetLastInputInfo(&mut last).as_bool()
            && (GetTickCount64() as u32).wrapping_sub(last.dwTime) >= 60_000
    }
}
fn tick(app: &AppHandle) -> Result<()> {
    let state = app.state::<AppState>();
    let service = app.state::<ManagerState>();
    let _exclusive = service.operation.try_lock().ok_or(WAIT)?;
    let store = state.engine.store();
    let mut prefs = Preferences::load(store);
    let t = now();
    if !prefs.due(t) && !prefs.pending(t) {
        return Ok(());
    }
    let _work = crate::quietshift::Work::begin().map_err(|_| WAIT)?;
    if prefs.due(t) {
        prefs.check(store)?;
    }
    // Do not spend the one automatic attempt on an incompatible helper.
    if !prefs.pending(t) || worker_update().is_some() {
        return Ok(());
    }
    let h = machine::inspect()?;
    if !h.managed || !prefs.newer(&h.version) {
        prefs.attempted();
        prefs.notice.clear();
    } else if !idle_for_update()
        || !prefs
            .latest
            .as_ref()
            .is_some_and(|r| h.can_update(r).is_ok())
    {
        prefs.defer()
    } else {
        // At most one UAC attempt for this release. Cancellation never loops.
        prefs.attempted();
        prefs.save(store)?;
        let result = maintain(app, Op::Upgrade, h, true);
        prefs = Preferences::load(store);
        prefs.notice = match result {
            Ok((host, msg)) => {
                *service.last.lock() = Some(host);
                msg
            }
            Err(e) => e,
        };
        progress(app, "idle", 0, 0);
    }
    prefs.save(store)
}
pub(crate) fn activate(app: &AppHandle) {
    app.manage(ManagerState::default());
    let app = app.clone();
    let _ = thread::Builder::new()
        .name("streaming-updates".into())
        .spawn(move || {
            thread::sleep(Duration::from_secs(30));
            loop {
                if app.state::<AppState>().quitting.load(Ordering::Relaxed) {
                    break;
                }
                let _ = tick(&app);
                thread::sleep(Duration::from_secs(300))
            }
        });
}
