//! Standalone weather card. Its lifetime is independent of the dashboard WebView.
use std::sync::atomic::Ordering;

use serde::{Deserialize, Serialize};
use tauri::{
    window::Color, AppHandle, Emitter, Manager, PhysicalPosition, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};

use crate::core::error::{AppError, AppResult};
use crate::core::store::Store;
use crate::core::toolbox::{get_dashboard_layout, save_dashboard_layout};
use crate::core::types::{DashboardLayoutConfig, DashboardWidgetItem};
use crate::{tray, AppState};

const LABEL: &str = "weather";
const KEY: &str = "weather_window";
const WIDTH: f64 = 336.0;
const HEIGHT: f64 = 398.0;

// WebView2's locale default can differ from the user's Windows short-time pattern.
#[tauri::command]
pub(crate) fn weather_clock_hour12() -> Option<bool> {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SSHORTTIME};

        let mut pattern = [0u16; 128];
        // Null selects LOCALE_NAME_USER_DEFAULT, including user customizations.
        let size =
            unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_SSHORTTIME, Some(&mut pattern)) };
        if size <= 1 {
            return None;
        }
        short_time_hour12(&String::from_utf16_lossy(&pattern[..size as usize - 1]))
    }
    #[cfg(not(windows))]
    None
}

#[cfg(any(windows, test))]
fn short_time_hour12(pattern: &str) -> Option<bool> {
    let mut quoted = false;
    for ch in pattern.chars() {
        match ch {
            '\'' => quoted = !quoted,
            'h' | 'H' if !quoted => return Some(ch == 'h'),
            _ => {}
        }
    }
    None
}

#[derive(Default, Serialize, Deserialize)]
struct Placement {
    open: bool,
    position: Option<(i32, i32)>,
}

impl Placement {
    fn load(store: &Store) -> Self {
        store
            .get_kv(KEY)
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn save(&self, store: &Store) -> AppResult<()> {
        store.set_kv(KEY, &serde_json::to_string(self)?)
    }
}

fn weather(layout: &DashboardLayoutConfig) -> Option<&DashboardWidgetItem> {
    layout.widgets.iter().find(|w| w.kind == "weather")
}

// Work areas are physical pixels, including negative coordinates on secondary displays.
fn fit(
    origin: (i32, i32),
    area: (u32, u32),
    size: (u32, u32),
    desired: Option<(i32, i32)>,
) -> (i32, i32) {
    let right = origin.0 + area.0.saturating_sub(size.0) as i32;
    let bottom = origin.1 + area.1.saturating_sub(size.1) as i32;
    let (x, y) = desired.unwrap_or((right - 20, origin.1 + 20));
    (x.clamp(origin.0, right), y.clamp(origin.1, bottom))
}

fn position(win: &WebviewWindow, saved: Option<(i32, i32)>, drag: bool) -> tauri::Result<()> {
    // Windows can refuse GetCursorPos on a locked or inactive desktop.
    // Restoring an existing window must not depend on the input desktop.
    let cursor = if drag || saved.is_none() {
        win.cursor_position().ok()
    } else {
        None
    };
    let drag = drag && cursor.is_some();
    let anchor = if drag { None } else { saved };
    let monitor = match (anchor, cursor.as_ref()) {
        (Some((x, y)), _) => win.monitor_from_point(x as f64, y as f64)?,
        (_, Some(p)) => win.monitor_from_point(p.x, p.y)?,
        _ => None,
    };
    // If a monitor was unplugged, fall back to the primary work area.
    let restored = anchor.filter(|_| monitor.is_some());
    let Some(screen) = monitor.or(win.primary_monitor()?) else {
        return win.center();
    };
    let area = screen.work_area();
    let scale = screen.scale_factor();
    let size = (
        (WIDTH * scale).round() as u32,
        (HEIGHT * scale).round() as u32,
    );
    let desired = cursor
        .filter(|_| drag)
        .map(|p| {
            (
                p.x as i32 - size.0 as i32 / 2,
                p.y as i32 - size.1 as i32 / 3,
            )
        })
        .or(restored);
    let (x, y) = fit(
        (area.position.x, area.position.y),
        (area.size.width, area.size.height),
        size,
        desired,
    );
    win.set_position(PhysicalPosition::new(x, y))
}

// Only write the location when opening, closing or quitting, never on every mouse move.
pub(crate) fn remember(app: &AppHandle, open: bool) {
    if let Some(win) = app.get_webview_window(LABEL) {
        let placement = Placement {
            open,
            position: win.outer_position().ok().map(|p| (p.x, p.y)),
        };
        let _ = placement.save(app.state::<AppState>().engine.store());
    }
}

fn build_hidden(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let win = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .title("WinDeck · Weather")
        .inner_size(WIDTH, HEIGHT)
        .decorations(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .transparent(true)
        .shadow(false)
        .background_color(Color(0, 0, 0, 0))
        .additional_browser_args(tray::LEAN_WEBVIEW2_ARGS)
        .focused(false)
        .visible(false)
        .build()?;
    #[cfg(windows)]
    crate::taskbar::install(&win, crate::taskbar::Role::Weather)?;
    Ok(win)
}

fn show(app: &AppHandle, saved: Option<(i32, i32)>, drag: bool) -> tauri::Result<()> {
    let win = if let Some(existing) = app.get_webview_window(LABEL) {
        existing
    } else {
        let win = build_hidden(app)?;
        let handle = app.clone();
        win.on_window_event(move |event| {
            if matches!(event, WindowEvent::CloseRequested { .. })
                && !handle.state::<AppState>().quitting.load(Ordering::SeqCst)
            {
                remember(&handle, false);
            }
        });
        win
    };
    position(&win, saved, drag)?;
    win.show()?;
    remember(app, true);
    // WebView2 initialization can outlast a quick drop. Start the native move
    // loop only while the button is still down, otherwise leave the card here.
    #[cfg(windows)]
    if drag {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
        if unsafe { GetAsyncKeyState(VK_LBUTTON.0.into()) } < 0 {
            win.start_dragging()?;
        }
    }
    Ok(())
}

pub(crate) fn restore(app: &AppHandle) {
    let state = app.state::<AppState>();
    let placement = Placement::load(state.engine.store());
    if placement.open && weather(&state.engine.get_dashboard_layout()).is_some() {
        let _ = show(app, placement.position, false);
    }
}

// Window creation must not run in a synchronous WebView2 command on Windows.
#[tauri::command]
pub(crate) async fn open_weather_window(
    _flight: crate::quietshift::Work,
    app: AppHandle,
    drag: bool,
) -> AppResult<()> {
    let state = app.state::<AppState>();
    if weather(&state.engine.get_dashboard_layout()).is_none() {
        return Err(AppError::NotFound("像素天气".into()));
    }
    let saved = if let Some(win) = app.get_webview_window(LABEL) {
        win.outer_position().ok().map(|p| (p.x, p.y))
    } else {
        Placement::load(state.engine.store()).position
    };
    show(&app, saved, drag).map_err(|e| AppError::System(e.to_string()))
}

pub(crate) fn sync(app: &AppHandle, layout: Option<&DashboardLayoutConfig>) {
    if let Some(win) = app.get_webview_window(LABEL) {
        if layout.is_some_and(|cfg| weather(cfg).is_none()) {
            let _ = win.close();
        } else {
            let _ = app.emit("windeck://weather-sync", ());
        }
    }
}

// A detached window never writes a stale copy of the other dashboard cards.
fn update_city(store: &Store, id: &str, target: String) -> AppResult<DashboardWidgetItem> {
    let mut layout = get_dashboard_layout(store);
    let item = layout
        .widgets
        .iter_mut()
        .find(|w| w.kind == "weather" && w.id == id)
        .ok_or_else(|| AppError::NotFound("像素天气".into()))?;
    item.target = target;
    let saved = save_dashboard_layout(store, layout)?;
    weather(&saved)
        .cloned()
        .ok_or_else(|| AppError::NotFound("像素天气".into()))
}

#[tauri::command]
pub(crate) fn set_weather_city(
    _flight: crate::quietshift::Work,
    app: AppHandle,
    id: String,
    target: String,
) -> AppResult<DashboardWidgetItem> {
    let item = update_city(app.state::<AppState>().engine.store(), &id, target)?;
    let _ = app.emit("windeck://weather-city", &item);
    Ok(item)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_short_time_uses_the_unquoted_hour_marker() {
        assert_eq!(short_time_hour12("H:mm"), Some(false));
        assert_eq!(short_time_hour12("tt hh:mm"), Some(true));
        assert_eq!(short_time_hour12("'hour' HH:mm"), Some(false));
        assert_eq!(short_time_hour12("HH'时'mm'分'"), Some(false));
        assert_eq!(short_time_hour12("'H' mm"), None);
    }

    // Exercise the production builder in isolation, without starting guards, a tray or a user database.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs WebView2 and the WinDeck dev server on port 1420"]
    #[allow(deprecated)] // Pump the hidden test window with a bounded timeout.
    fn native_weather_window() {
        use crate::core::ip_guard::weather::Source;
        use std::time::{Duration, Instant};
        use tauri::webview::PageLoadEvent;

        #[tauri::command]
        fn get_settings() -> crate::core::types::AppSettings {
            Default::default()
        }

        #[tauri::command]
        fn get_dashboard_layout() -> DashboardLayoutConfig {
            serde_json::from_str(r#"{"widgets":[{"kind":"weather","id":"test"}]}"#).unwrap()
        }

        #[tauri::command]
        fn locate_weather_city(source: Source) -> serde_json::Value {
            match source {
                Source::Ipip => serde_json::Value::Null,
                Source::Ipsb => {
                    serde_json::json!({"country":"CN", "region":"Shanghai", "city":"Pudong"})
                }
            }
        }

        #[tauri::command(rename = "set_weather_city")]
        fn mock_city_selection(id: String, target: String) -> DashboardWidgetItem {
            let mut widget = get_dashboard_layout().widgets.remove(0);
            assert_eq!(id, widget.id);
            widget.target = target;
            widget
        }

        #[tauri::command]
        fn weather_probe(
            result: String,
            sender: tauri::State<'_, std::sync::mpsc::Sender<String>>,
        ) {
            let _ = sender.send(result);
        }

        let (sender, receiver) = std::sync::mpsc::channel::<String>();
        let mut context = tauri::generate_context!();
        context.config_mut().identifier = "local.windeck.weather-test".into();
        let mut app = tauri::Builder::default()
            .any_thread()
            .manage(sender)
            .invoke_handler(tauri::generate_handler![
                get_settings,
                get_dashboard_layout,
                locate_weather_city,
                mock_city_selection,
                weather_clock_hour12,
                weather_probe
            ])
            .on_page_load(|webview, payload| {
                if payload.event() == PageLoadEvent::Finished {
                    let _ = webview.eval(r#"(() => {
                      const timer = setInterval(async () => {
                        if (!document.querySelector('time') && !document.body.innerText.trim()) return;
                        clearInterval(timer);
                        const root = document.querySelector('.weather');
                        const motion = root?.querySelector('button.motion');
                        const label = () => motion?.getAttribute('aria-label');
                        const initial = label();
                        motion?.click();
                        await Promise.resolve();
                        const toggled = label();
                        motion?.click();
                        await Promise.resolve();
                        const click = async selector => {
                          root?.querySelector(selector)?.click();
                          await new Promise(resolve => setTimeout(resolve, 32));
                        };
                        const calendar = () => root?.querySelector('dialog.weather-calendar[open]');
                        await click('.almanac time');
                        const clockOnly = !calendar();
                        const menu = '.almanac .formats button';
                        const choices = [...root.querySelectorAll(menu)];
                        const original = choices.findIndex(btn => btn.getAttribute('aria-pressed') === 'true');
                        const system = await window.__TAURI_INTERNALS__.invoke('weather_clock_hour12');
                        const clock = [root.querySelectorAll('.plate').length, choices.length,
                          root.querySelector('.beat')?.getAnimations()[0]?.effect.getTiming().duration];
                        await click(menu + ':nth-child(3)');
                        clock.push(!!root.querySelector('.period'));
                        await click('.almanac time');
                        await click(menu + ':nth-child(2)');
                        clock.push(!root.querySelector('.period'));
                        await click('.almanac time');
                        await click(menu + ':nth-child(' + (original + 1) + ')');
                        clock.push(!root.querySelector('.formats'));
                        await click('.almanac .solar');
                        const solar = calendar()?.querySelectorAll('.day').length;
                        const fits = calendar()?.getBoundingClientRect().bottom <= window.innerHeight;
                        await click('.weather-calendar .dismiss');
                        await click('.almanac .lunar');
                        const lunar = calendar()?.querySelectorAll('.day.today.selected').length;
                        await click('.weather-calendar .tools button:last-child');
                        const year = calendar()?.querySelectorAll('.mini').length;
                        await click('.weather-calendar .dismiss');
                        const snapshot = {text:document.body.innerText, time:root?.querySelector('time')?.dateTime,
                          clock, system, calendar:[clockOnly, solar, fits, lunar, year, !calendar()],
                          season:document.documentElement.dataset.season, motif:document.documentElement.dataset.motif,
                          motion:[initial, toggled, label()],
                          bars:root?.querySelectorAll('.column').length, drag:!!root?.querySelector('.handle'),
                          close:!!root?.querySelector('.close'), shell:!!document.querySelector('.wd-shell')};
                        // Keep the hidden surface offline. Verify both IPC lookups, the city
                        // selection and the fallback skyline even when no forecast can load.
                        window.fetch = () => Promise.reject(new Error('offline fixture'));
                        await click('.caption button');
                        await click('dialog[open] [aria-live] button');
                        for (let i = 0; i < 50 && !root?.querySelector('.caption button')?.title.startsWith('上海'); i++) {
                          await new Promise(resolve => setTimeout(resolve, 30));
                        }
                        snapshot.city = root?.querySelector('.caption button')?.title;
                        snapshot.pickerClosed = !root?.querySelector('dialog[open]');
                        window.__TAURI_INTERNALS__.invoke('weather_probe',{result:JSON.stringify(snapshot)});
                      }, 60);
                    })()"#);
                }
            })
            .build(context).unwrap();
        app.run_iteration(|_, _| {});
        let win = build_hidden(app.handle()).unwrap();
        position(&win, None, false).unwrap();
        assert!(win.is_always_on_top().unwrap());
        assert!(!win.is_visible().unwrap());
        assert!(!win.is_decorated().unwrap());
        assert!(!win.is_resizable().unwrap());
        let hwnd = windows::Win32::Foundation::HWND(win.hwnd().unwrap().0.cast());
        crate::taskbar::assert_window_icons(hwnd);
        {
            use windows::Win32::UI::WindowsAndMessaging::{
                GetWindowLongW, GWL_EXSTYLE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
            };
            let style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
            assert_eq!(style & WS_EX_APPWINDOW.0, 0);
            assert_ne!(style & WS_EX_TOOLWINDOW.0, 0);
        }
        let started = Instant::now();
        let data = loop {
            app.run_iteration(|_, _| {});
            if let Ok(snapshot) = receiver.try_recv() {
                break snapshot;
            }
            assert!(
                started.elapsed() < Duration::from_secs(15),
                "weather WebView did not report readiness"
            );
            std::thread::sleep(Duration::from_millis(15));
        };
        println!("Hidden WebView2: {data}");
        win.destroy().unwrap();
        app.cleanup_before_exit();
        let result: serde_json::Value = serde_json::from_str(&data).unwrap();
        assert_eq!(result["bars"], 24);
        assert!(matches!(
            result["season"].as_str(),
            Some("spring" | "summer" | "autumn" | "winter")
        ));
        assert!(result["motif"].as_str().is_some_and(|s| !s.is_empty()));
        assert_eq!(result["system"], serde_json::json!(weather_clock_hour12()));
        assert_eq!(
            result["clock"],
            serde_json::json!([4, 3, 1000, true, true, true])
        );
        assert_eq!(result["city"], "上海 · 中国");
        assert_eq!(result["pickerClosed"], true);
        assert_eq!(
            result["calendar"],
            serde_json::json!([true, 42, true, 1, 12, true])
        );
        let motion = &result["motion"];
        assert_eq!(motion[0], motion[2]);
        assert_ne!(motion[0], motion[1]);
        assert!(motion[0].as_str().is_some_and(|s| s.contains("天气动画")));
        assert_eq!(result["drag"], true);
        assert_eq!(result["close"], true);
        assert_eq!(result["shell"], false);
        assert!(result["time"].as_str().is_some_and(|s| s.contains('T')));
        assert!(data.contains("农历"));
        assert!(data.contains("星期"));
    }

    #[test]
    fn fit_keeps_card_above_taskbar_and_on_negative_monitor() {
        assert_eq!(fit((0, 0), (1920, 1040), (336, 398), None), (1564, 20));
        assert_eq!(
            fit((-1920, -280), (1920, 1040), (504, 597), Some((-30, 710))),
            (-504, 163)
        );
        assert_eq!(
            fit((0, 40), (320, 320), (336, 398), Some((-90, -80))),
            (0, 40)
        );
    }

    #[test]
    fn restoring_and_closing_preserves_location() {
        let store = Store::open_in_memory().unwrap();
        assert!(!Placement::load(&store).open);
        for open in [true, false] {
            let position = Some((-1370, 100));
            Placement { open, position }.save(&store).unwrap();
            let restored = Placement::load(&store);
            assert_eq!((restored.open, restored.position), (open, position));
        }
    }

    #[test]
    fn city_changes_preserve_other_widgets_and_cannot_restore_removed_cards() {
        let store = Store::open_in_memory().unwrap();
        let mut layout = DashboardLayoutConfig::default();
        layout.widgets = serde_json::from_str(
            r#"[{"kind":"weather","id":"w"},{"kind":"note","id":"n","noteText":"hello"}]"#,
        )
        .unwrap();
        let mut saved = save_dashboard_layout(&store, layout).unwrap();
        let target = r#"["杭州",30,120,"浙江"]"#.to_string();
        let updated = update_city(&store, "w", target.clone()).unwrap();
        assert_eq!(updated.target, target);
        saved.widgets[0] = updated;
        assert_eq!(get_dashboard_layout(&store), saved);
        let cities: Vec<_> = (0..8)
            .map(|i| serde_json::json!([format!("城市{i}"), 36.2, 117.0 + i as f64, "山东 · 中国"]))
            .collect();
        let target = serde_json::json!({"cities": cities, "active": 6}).to_string();
        assert!(target.chars().count() > 160);
        saved.widgets[0] = update_city(&store, "w", target.clone()).unwrap();
        assert_eq!(saved.widgets[0].target, target);
        assert_eq!(get_dashboard_layout(&store), saved);
        assert!(update_city(&store, "n", String::new()).is_err());
        saved.widgets.remove(0);
        save_dashboard_layout(&store, saved).unwrap();
        assert!(update_city(&store, "w", String::new()).is_err());
    }
}
