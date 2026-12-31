//! The pipe lifetime belongs to Rust. A main WebView can be destroyed and
//! reattached independently. No renderer is given access to the pipe itself.
use super::*;
use parking_lot::Mutex;
use std::{
    io::{BufReader, Write},
    sync::{atomic::AtomicU64, mpsc},
    time::{Duration, Instant},
};
use tauri::{ipc::Channel, Emitter, PhysicalPosition, PhysicalSize};

static STOPPING: AtomicBool = AtomicBool::new(false);
static TICKET: AtomicU64 = AtomicU64::new(1);
static PIPE: Mutex<Option<Channel<Value>>> = Mutex::new(None);
static REPLY: Mutex<Option<(u64, mpsc::SyncSender<Value>)>> = Mutex::new(None);
static OUTPUT: Mutex<()> = Mutex::new(());

pub fn detach() {
    PIPE.lock().take();
    REPLY.lock().take();
    if controlled() && !stopping() {
        event("detached", Value::Null);
    }
}
pub fn stopping() -> bool {
    STOPPING.load(Ordering::Acquire)
}
fn send(v: &Value) -> Result<()> {
    let mut buf = serde_json::to_vec(v).map_err(err)?;
    require(buf.len() <= LIMIT)?;
    buf.push(b'\n');
    let _serial = OUTPUT.lock();
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(&buf)
        .and_then(|_| stdout.flush())
        .map_err(err)
}
pub fn event(name: &str, data: Value) {
    let _ = send(&json!({"event":name,"data":data}));
}

#[tauri::command]
pub(crate) fn quietshift_attach(
    window: WebviewWindow,
    pipe: Channel<Value>,
) -> Result<&'static str> {
    require(window.label() == "main")?;
    if !controlled() {
        return Ok("standalone");
    }
    *PIPE.lock() = Some(pipe);
    Ok(if window.try_state::<AppState>().is_some() {
        "live"
    } else {
        "warm"
    })
}
#[tauri::command]
pub(crate) fn quietshift_reply(window: WebviewWindow, id: u64, value: Value) -> Result<()> {
    require(
        controlled()
            && window.label() == "main"
            && serde_json::to_vec(&value).map_err(err)?.len() < LIMIT / 2,
    )?;
    #[cfg(feature = "quietshift-local")]
    if id == 2147483647 {
        return super::acceptance::report(&window, value);
    }
    if id == 0 {
        if !sealed() && window.try_state::<AppState>().is_some() {
            let placement = bounds(&window)?;
            if placement["min"] != true && value["schema"] == 1 {
                event("state", json!({"state":value,"bounds":placement}));
            }
        }
    } else {
        let mut slot = REPLY.lock();
        if slot.as_ref().is_some_and(|(n, _)| *n == id) {
            if let Some((_, tx)) = slot.take() {
                let _ = tx.send(value);
            }
        }
    }
    Ok(())
}
pub(super) fn ui(method: &str, params: Value) -> Result<Value> {
    let id = TICKET.fetch_add(1, Ordering::Relaxed);
    let start = Instant::now();
    let channel = loop {
        if let Some(c) = PIPE.lock().clone() {
            break c;
        }
        if start.elapsed() > Duration::from_secs(10) {
            return Err("main window not ready".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let (tx, rx) = mpsc::sync_channel(1);
    *REPLY.lock() = Some((id, tx));
    channel
        .send(json!({"id":id,"method":method,"params":params}))
        .map_err(err)?;
    rx.recv_timeout(Duration::from_secs(12)).map_err(err)
}
fn on_main(
    app: &AppHandle,
    op: impl FnOnce(&AppHandle) -> Result<()> + Send + 'static,
) -> Result<()> {
    let handle = app.clone();
    let (tx, rx) = mpsc::sync_channel(1);
    app.run_on_main_thread(move || {
        let _ = tx.send(op(&handle));
    })
    .map_err(err)?;
    rx.recv_timeout(Duration::from_secs(15)).map_err(err)?
}
fn busy(state: &AppState) -> bool {
    state.quitting.load(Ordering::Acquire)
        || state.elevation.is_active()
        || state.health_runner.status().running
        || state.engine.transfer_busy()
        || state.pending_open_route.lock().is_some()
        || crate::core::display::pending_display_change_remaining_secs().is_some()
        || crate::core::ecoqos::has_session_policy()
        || crate::core::toolbox::has_managed_windows()
        || crate::core::updater::legacy_busy()
}
fn bounds(w: &WebviewWindow) -> Result<Value> {
    let p = w.outer_position().map_err(err)?;
    let s = w.inner_size().map_err(err)?;
    let focus = platform::foreground() == std::process::id();
    Ok(json!({"x":p.x,"y":p.y,"width":s.width,"height":s.height,
      "visible":w.is_visible().map_err(err)?,"max":w.is_maximized().map_err(err)?,
      "min":w.is_minimized().map_err(err)?, "input":focus.then(platform::last_input).flatten(),"focus":focus}))
}
pub(super) fn snapshot(app: &AppHandle, final_read: bool) -> Result<Value> {
    let state = app.state::<AppState>();
    if WORK.load(Ordering::Acquire) != 0
        || busy(&state)
        || app
            .get_webview_window("weather")
            .is_some_and(|w| w.is_focused().unwrap_or(true))
    {
        return Ok(json!({"busy":true}));
    }
    let mut snap = if let Some(w) = app.get_webview_window("main") {
        let b = bounds(&w)?;
        // Windows reports (-32000, -32000) and the icon size when minimized.
        // Wait for restore instead of replacing the saved normal placement.
        if b["min"] == true {
            return Ok(json!({"busy":true}));
        }
        let data = match ui("snapshot", json!({"seal":final_read})) {
            Ok(s) => s,
            Err(_) if app.get_webview_window("main").is_none() => return Ok(json!({"busy":true})),
            Err(e) => return Err(e),
        };
        if data["busy"] == true || data["schema"] != 1 || b != bounds(&w)? {
            if final_read {
                let _ = ui("resume", Value::Null);
            }
            return Ok(json!({"busy":true}));
        }
        json!({"state":data,"bounds":b})
    } else {
        json!({"state":null,"bounds":null})
    };
    // Keep the native rendezvous outside the renderer's whitelisted state.
    // A busy controller or failed allocation must leave the old host running.
    match app
        .state::<std::sync::Arc<crate::mijia::Controller>>()
        .offer()
    {
        Ok(Some(id)) => snap["mijiaLive"] = json!(id),
        Ok(None) => (),
        Err(e) => {
            if final_read && PIPE.lock().is_some() {
                let _ = ui("resume", Value::Null);
            }
            return if e == "busy" {
                Ok(json!({"busy":true}))
            } else {
                Err(err(e))
            };
        }
    }
    if final_read
        && (busy(&state)
            || !policy(&state)["authorized"].as_bool().unwrap_or(false)
            || WORK
                .compare_exchange(0, SEALED, Ordering::AcqRel, Ordering::Acquire)
                .is_err())
    {
        if PIPE.lock().is_some() {
            let _ = ui("resume", Value::Null);
        }
        return Ok(json!({"busy":true}));
    }
    Ok(snap)
}
fn prepare(app: &AppHandle, snapshot: &Value) -> Result<()> {
    let b = &snapshot["bounds"];
    if b.is_null() {
        return Ok(());
    }
    if app.get_webview_window("main").is_none() {
        on_main(app, |a| {
            crate::tray::build_main_window(a, Default::default(), false).map_err(err)
        })?;
    }
    let w = app.get_webview_window("main").ok_or("missing window")?;
    // Move to the original monitor before maximizing, including displays
    // left of the primary monitor with negative desktop coordinates.
    if b["min"] != true {
        if let (Some(x), Some(y), Some(width), Some(height)) = (
            b["x"].as_i64(),
            b["y"].as_i64(),
            b["width"].as_u64(),
            b["height"].as_u64(),
        ) {
            require(
                x.abs_diff(0) < 200000
                    && y.abs_diff(0) < 200000
                    && (1..=32768).contains(&width)
                    && (1..=32768).contains(&height),
            )?;
            w.set_position(PhysicalPosition::new(x as i32, y as i32))
                .map_err(err)?;
            w.set_size(PhysicalSize::new(width as u32, height as u32))
                .map_err(err)?;
        }
    }
    require(ui("restore", snapshot["state"].clone())? == true)
}
fn engage(
    app: &AppHandle,
    saved: &Value,
    incoming: Option<crate::mijia::continuity::Bridge>,
) -> Result<()> {
    let route = saved["open"].as_str().map(String::from);
    on_main(app, move |a| crate::activate(a, route).map_err(err))?;
    if let Some(bridge) = incoming {
        let layout = app.state::<AppState>().engine.get_dashboard_layout();
        let enabled = layout.widgets.iter().any(|w| w.kind == "mijia");
        // A revoked session during rollback stays revoked. Normal remembered
        // logins can always reload from DPAPI on the first dashboard read.
        let _ = app
            .state::<std::sync::Arc<crate::mijia::Controller>>()
            .accept(bridge, enabled);
    }
    #[cfg(feature = "quietshift-local")]
    super::acceptance::listen(app);
    super::upgrade::watch(app);
    let b = &saved["bounds"];
    if b.is_null() {
        if let Some(w) = app.get_webview_window("main") {
            w.destroy().map_err(err)?;
        }
        return Ok(());
    }
    let state = app.state::<AppState>();
    let s = state.engine.get_settings().map_err(err)?;
    crate::tray::sync_main_window_backdrop(app, &s.theme, &s.window_backdrop);
    require(ui("engage", saved["state"].clone())? == true)?;
    let w = app.get_webview_window("main").ok_or("missing window")?;
    if b["visible"] == true {
        // The user may have switched to another app while this renderer was
        // loading. Never take focus back from that app on a handoff.
        let focus = b["focus"] == true
            && (saved["initial"] == true
                || (b["input"].is_u64() && b["input"] == json!(platform::last_input())));
        if focus && b["min"] != true {
            w.show().map_err(err)?;
            w.set_focus().map_err(err)?;
        } else {
            platform::show_in_background(&w)?;
        }
        if b["max"] == true {
            w.maximize().map_err(err)?
        }
        if b["min"] == true {
            w.minimize().map_err(err)?
        }
        if focus && !saved["initial"].as_bool().unwrap_or(false) {
            require(
                ui("focus", Value::Null)? == true && platform::foreground() == std::process::id(),
            )?;
        }
    }
    Ok(())
}
pub(super) fn stop(app: &AppHandle) {
    STOPPING.store(true, Ordering::Release);
    if app.try_state::<AppState>().is_some() {
        crate::tray::request_full_exit(app)
    } else {
        app.exit(0)
    }
}
#[derive(Default)]
struct Session {
    hello: bool,
    shown: bool,
    saved: Option<Value>,
    incoming: Option<crate::mijia::continuity::Bridge>,
    legacy_timer: schedule::LegacyTimer,
}
impl Session {
    fn call(&mut self, app: &AppHandle, method: &str, args: Value) -> Result<Value> {
        let live = app.try_state::<AppState>().is_some();
        require(self.hello || method == "hello")?;
        match method {
            "hello" if !self.hello => {
                require(args["protocol"] == PROTOCOL)?;
                SECOND_CLOCK.store(args["minSeconds"] == 1, Ordering::Release);
                sets::attach(&args["set"], args["trial"] == true)?;
                self.hello = true;
                return Ok(
                    json!({"protocol":PROTOCOL,"version":serial(),"pid":std::process::id()}),
                );
            }
            "restore" if !live => {
                // Acquire a handle before the old host releases its own.
                // The stable launcher forwards this field even on 0.2.10.
                // On older launchers a crashed candidate may have held the
                // last handle. Never let a missing lease prevent rollback.
                self.incoming = args["mijiaLive"]
                    .as_str()
                    .and_then(|id| crate::mijia::continuity::Bridge::open(id).ok());
                if args["requireMijia"] == true {
                    require(self.incoming.is_some())?;
                }
                prepare(app, &args)?;
                self.saved = Some(args);
            }
            "confirmed" if live => sets::confirm()?,
            "snapshot" if live => return snapshot(app, args["afterFocus"] == true),
            // show arms the window. Actual visibility waits for exclusive ownership.
            "show" if !live && self.saved.is_some() => self.shown = true,
            "engage" if !live && self.shown => {
                engage(app, self.saved.as_ref().unwrap(), self.incoming.take())?
            }
            "resume" if live => {
                let _ = WORK.compare_exchange(SEALED, 0, Ordering::AcqRel, Ordering::Acquire);
                if app.get_webview_window("main").is_some() {
                    require(ui("resume", Value::Null)? == true)?;
                }
            }
            "health" if live => {
                let state = app.state::<AppState>();
                require(
                    !state.quitting.load(Ordering::Acquire)
                        && state.tray.lock().is_some()
                        && state.engine.get_settings().is_ok(),
                )?;
                if app.get_webview_window("main").is_some() {
                    // A renderer deliberately closed to tray may have dropped
                    // the reply channel while the health request was pending.
                    let healthy = ui("health", Value::Null);
                    require(
                        matches!(healthy, Ok(Value::Bool(true)))
                            || app.get_webview_window("main").is_none(),
                    )?;
                }
            }
            "policy" if live => {
                let declined = args["declined"] == true;
                if sets::DECLINED.swap(declined, Ordering::AcqRel) != declined {
                    if let Some(w) = app.get_webview_window("main") {
                        let _ = w.emit("windeck://quietshift-phase", ());
                    }
                }
                let mut p = policy(&app.state::<AppState>());
                // Older launchers send null and cannot time sub-day checks.
                if args.is_null() {
                    self.legacy_timer
                        .apply(&mut p, &cache_path(), chrono::Utc::now().timestamp());
                }
                if sets::RETRY.swap(false, Ordering::AcqRel) {
                    p["retry"] = json!(true);
                }
                return Ok(p);
            }
            "phase" if live => {
                self.legacy_timer.reset();
                *PHASE.lock() = match args.as_str() {
                    Some("declined") => "declined",
                    Some("waiting") => "waiting",
                    Some("checking") => "checking",
                    Some("offline") => "offline",
                    Some("scheduleError") => "scheduleError",
                    Some("rolledBack") => "rolledBack",
                    Some("observing") => "observing",
                    _ => "idle",
                };
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.emit("windeck://quietshift-phase", ());
                }
            }
            "wake" if live && !sealed() => {
                let target = args.as_str().map(String::from);
                on_main(app, move |a| {
                    crate::wake(a, target);
                    Ok(())
                })?;
            }
            "handover" if live && sealed() => {
                let pid = args.as_u64().ok_or("missing peer")? as u32;
                if platform::foreground() == std::process::id() {
                    platform::allow_focus(pid);
                }
                stop(app);
            }
            _ => return Err("unexpected desktop phase".into()),
        }
        Ok(Value::Bool(true))
    }
}

pub fn listen(app: AppHandle) -> io::Result<()> {
    std::thread::Builder::new()
        .name("quietshift-host".into())
        .spawn(move || {
            let mut reader = BufReader::new(io::stdin());
            let mut last = 0;
            let mut session = Session::default();
            while let Ok(req) = read_line(&mut reader) {
                let Some(id) = req["id"].as_u64().filter(|i| *i > last) else {
                    break;
                };
                last = id;
                let Some(method) = req["method"].as_str() else {
                    break;
                };
                let answer = match session.call(&app, method, req["params"].clone()) {
                    Ok(r) => json!({"id":id,"result":r}),
                    Err(e) => {
                        trace(&format!("reject {method}: {e}"));
                        json!({"id":id,"error":"host rejected request"})
                    }
                };
                if send(&answer).is_err() || stopping() {
                    break;
                }
            }
            if !stopping() {
                stop(&app);
            }
        })?;
    Ok(())
}
