//! A session belongs to one local, short-lived viewer. The dashboard can
//! start/stop it but cannot read a frame, receive a PIN or forward input.
mod hid;
mod map;
mod receiver;

use crate::{quietshift::Work, tray};
use parking_lot::{Condvar, Mutex};
use receiver::{Receiver, Screen};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    sync::{Arc, Weak},
    thread,
    time::Duration,
};
use tauri::{Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

type Error = &'static str;
type Result<T> = std::result::Result<T, Error>;
const LABEL: &str = "phone-mirror";
static CURRENT: Mutex<Option<Arc<Session>>> = Mutex::new(None);
static OPENING: Mutex<()> = Mutex::new(());

struct Session {
    name: String,
    english: bool,
    hwnd: usize,
    screen: Mutex<Screen>,
    frame_ready: Condvar,
    control: Mutex<Option<hid::Control>>,
    receiver: Mutex<Option<(Receiver, Work)>>,
}
impl Session {
    fn stop(&self, reason: Error) {
        {
            let mut s = self.screen.lock();
            if !matches!(s.phase, "live" | "waiting" | "starting") {
                return;
            }
            *s = Screen::default();
            s.phase = reason;
            self.frame_ready.notify_all();
        }
        self.control.lock().take();
        self.receiver.lock().take();
    }
    fn focused(&self) -> bool {
        unsafe { GetForegroundWindow().0 as usize == self.hwnd }
    }
    fn allowed(&self) -> bool {
        self.focused() && self.screen.lock().live()
    }
    fn status(&self) -> Value {
        let ble = self
            .control
            .lock()
            .as_ref()
            .map(|c| c.status())
            .unwrap_or_else(|| hid::Status::new("off"));
        let s = self.screen.lock();
        let pin = s
            .pin
            .as_ref()
            .filter(|(_, t)| t.elapsed().as_secs() < 90)
            .map(|(code, _)| code);
        json!({"phase":s.phase,"name":self.name,"english":self.english,"pin":pin,"live":s.live(),"ble":ble,
          "computer":std::env::var("COMPUTERNAME").unwrap_or_default()})
    }
}
fn current() -> Result<Arc<Session>> {
    CURRENT.lock().clone().ok_or("closed")
}
pub fn shutdown() {
    let old = CURRENT.lock().take();
    if let Some(old) = old {
        old.stop("closed");
    }
}
fn idle_check(weak: Weak<Session>) {
    while let Some(s) = weak.upgrade() {
        let timeout = s.screen.lock().timeout();
        if let Some(reason) = timeout {
            s.stop(reason);
            break;
        }
        if s.receiver.lock().is_none() {
            break;
        }
        drop(s);
        thread::sleep(Duration::from_millis(500));
    }
}
fn receive(weak: Weak<Session>, mut pipe: std::process::ChildStdout) {
    loop {
        let event = receiver::read(&mut pipe);
        let Some(session) = weak.upgrade() else { break };
        let error = {
            let mut screen = session.screen.lock();
            if !matches!(screen.phase, "starting" | "waiting" | "live") {
                break;
            }
            match event {
                Ok(e) => screen.update(e).err(),
                Err(_) => Some(if screen.phase == "starting" {
                    "launch"
                } else {
                    "interrupted"
                }),
            }
        };
        session.frame_ready.notify_one();
        if let Some(reason) = error {
            session.stop(reason);
            break;
        }
    }
}
fn open(window: &WebviewWindow, work: Work, quality: receiver::Quality) -> Result<()> {
    let _guard = OPENING.try_lock().ok_or("busy")?;
    let app = window.app_handle();
    if let Some(existing) = app.get_webview_window(LABEL) {
        let _ = existing.unminimize();
        return existing.set_focus().map_err(|_| "window");
    }
    if crate::core::system_info::is_current_process_elevated() {
        return Err("elevated");
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let name = format!("WinDeck-{}", id[..4].to_uppercase());
    let english = app
        .state::<crate::AppState>()
        .engine
        .get_settings()
        .is_ok_and(|s| s.language == "en-US");
    let (receiver, pipe) = Receiver::launch(&name, quality)?;
    let win = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .title("WinDeck · iPhone")
        .inner_size(430., 760.)
        .min_inner_size(320., 460.)
        .resizable(true)
        .center()
        .visible(false)
        .background_color(tauri::window::Color(16, 21, 30, 255))
        .additional_browser_args(tray::LEAN_WEBVIEW2_ARGS)
        .build()
        .map_err(|_| "window")?;
    let Ok(handle) = win.hwnd() else {
        let _ = win.destroy();
        return Err("window");
    };
    let hwnd = handle.0 as usize;
    let session = Arc::new(Session {
        name,
        english,
        hwnd,
        screen: Mutex::new(Screen::default()),
        frame_ready: Condvar::new(),
        control: Mutex::new(None),
        receiver: Mutex::new(Some((receiver, work))),
    });
    *CURRENT.lock() = Some(session.clone());
    let weak = Arc::downgrade(&session);
    win.on_window_event(move |event| {
        let Some(s) = weak.upgrade() else {
            return;
        };
        match event {
            WindowEvent::Focused(false) => {
                if let Some(c) = s.control.lock().as_ref() {
                    c.release();
                }
            }
            WindowEvent::Destroyed | WindowEvent::CloseRequested { .. } => {
                let mut current = CURRENT.lock();
                if current.as_ref().is_some_and(|old| Arc::ptr_eq(old, &s)) {
                    current.take();
                }
                drop(current);
                s.stop("closed");
            }
            _ => (),
        }
    });
    let weak = Arc::downgrade(&session);
    let read = thread::Builder::new()
        .name("mirror-video".into())
        .spawn(move || receive(weak, pipe));
    let weak = Arc::downgrade(&session);
    let watch = thread::Builder::new()
        .name("mirror-watch".into())
        .spawn(move || idle_check(weak));
    if read.is_err() || watch.is_err() || win.show().is_err() {
        shutdown();
        let _ = win.destroy();
        return Err("window");
    }
    let _ = win.set_focus();
    Ok(())
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Action {
    Probe,
    Status,
    Open {
        #[serde(default)]
        quality: receiver::Quality,
    },
    Stop,
    Bluetooth {
        enabled: bool,
    },
    Rebroadcast,
    ConnectPaired {
        key: String,
    },
    Arm {
        epoch: u32,
    },
    Release,
    Pin {
        enabled: bool,
    },
    Fit {
        wide: bool,
    },
}
#[tauri::command]
pub(crate) async fn mirror_action(
    window: WebviewWindow,
    request: Action,
    _flight: Work,
) -> Result<Value> {
    let main = window.label() == tray::MAIN_WINDOW_LABEL;
    if !main && window.label() != LABEL {
        return Err("denied");
    }
    match request {
        Action::Probe if main => {
            return tauri::async_runtime::spawn_blocking(move || {
                let _work = _flight;
                json!({
                    "receiver": receiver::available(),
                    "adapter": hid::probe(),
                    "elevated": crate::core::system_info::is_current_process_elevated()
                })
            })
            .await
            .map_err(|_| "probe");
        }
        Action::Status if main => {
            return Ok(json!({
                "open": window.get_webview_window(LABEL).is_some(),
                "phase": current().map_or("off", |s| s.screen.lock().phase)
            }))
        }
        Action::Open { quality } if main => {
            tauri::async_runtime::spawn_blocking(move || open(&window, _flight, quality))
                .await
                .map_err(|_| "launch")??;
        }
        Action::Stop => {
            shutdown();
            if let Some(w) = window.get_webview_window(LABEL) {
                w.destroy().map_err(|_| "window")?;
            }
        }
        _ if main => return Err("denied"),
        Action::Status => return Ok(current()?.status()),
        Action::Pin { enabled } => window.set_always_on_top(enabled).map_err(|_| "window")?,
        Action::Fit { wide } => {
            let monitor = window.current_monitor().ok().flatten();
            let (mw, mh) = monitor.map_or((1280., 860.), |m| {
                (
                    m.size().width as f64 / m.scale_factor(),
                    m.size().height as f64 / m.scale_factor(),
                )
            });
            let size = if wide {
                (920_f64.min(mw * 0.87), 540_f64.min(mh * 0.84))
            } else {
                (430., 800_f64.min(mh * 0.84))
            };
            window
                .set_size(tauri::LogicalSize::new(size.0, size.1))
                .map_err(|_| "window")?;
            let _ = window.center();
        }
        Action::Bluetooth { enabled } => {
            let session = current()?;
            let mut slot = session.control.lock();
            if enabled {
                if !session.focused() || !matches!(session.screen.lock().phase, "waiting" | "live")
                {
                    return Err("notReady");
                }
                if slot.is_none() {
                    let weak = Arc::downgrade(&session);
                    *slot = Some(hid::Control::start(move || {
                        weak.upgrade().is_some_and(|s| s.allowed())
                    })?);
                }
            } else {
                slot.take();
            }
        }
        Action::ConnectPaired { key } => {
            let session = current()?;
            if !session.focused() || !matches!(session.screen.lock().phase, "waiting" | "live") {
                return Err("notReady");
            }
            session
                .control
                .lock()
                .as_ref()
                .ok_or("notReady")?
                .connect_paired(&key)?;
        }
        Action::Rebroadcast => {
            let session = current()?;
            if !session.focused() || !matches!(session.screen.lock().phase, "waiting" | "live") {
                return Err("notReady");
            }
            session
                .control
                .lock()
                .as_ref()
                .ok_or("notReady")?
                .rebroadcast()?;
        }
        Action::Arm { epoch } => {
            let s = current()?;
            if !s.allowed() {
                return Err("notReady");
            }
            s.control.lock().as_ref().ok_or("pairing")?.arm(epoch)?;
        }
        Action::Release => {
            if let Some(c) = current()?.control.lock().as_ref() {
                c.release();
            }
        }
        _ => return Err("denied"),
    }
    Ok(Value::Null)
}

#[tauri::command]
pub(crate) async fn mirror_input(
    window: WebviewWindow,
    epoch: u32,
    input: hid::Input,
) -> Result<()> {
    if window.label() != LABEL {
        return Err("denied");
    }
    let s = current()?;
    if !s.allowed() {
        return Err("notReady");
    }
    let completion = s
        .control
        .lock()
        .as_ref()
        .ok_or("pairing")?
        .input(epoch, input)?;
    tauri::async_runtime::spawn_blocking(move || {
        completion
            .recv_timeout(Duration::from_millis(500))
            .map_err(|_| "notArmed")
    })
    .await
    .map_err(|_| "notArmed")?
}

#[tauri::command]
pub(crate) async fn mirror_frame(window: WebviewWindow) -> Result<tauri::ipc::Response> {
    if window.label() != LABEL {
        return Err("denied");
    }
    let session = current()?;
    // Only the viewer has a single outstanding request. Wake on frame arrival
    // without polling on a timer or blocking the WebView's message pump.
    tauri::async_runtime::spawn_blocking(move || {
        let mut screen = session.screen.lock();
        if screen.empty() && matches!(screen.phase, "starting" | "waiting" | "live") {
            session
                .frame_ready
                .wait_for(&mut screen, Duration::from_millis(120));
        }
        tauri::ipc::Response::new(screen.drain())
    })
    .await
    .map_err(|_| "closed")
}
