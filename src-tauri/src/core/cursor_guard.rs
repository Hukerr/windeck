//! Pure-Rust Windows `ClipCursor` monitor, culprit window inspector, and emergency unlocker.
//!
//! Architecture & safety guarantees:
//! - Zero Tauri framework imports, zero new external crates, zero network traffic, zero UAC prompts.
//! - Zero kernel drivers and zero global keyboard/mouse hooks (`WH_KEYBOARD_LL` / `WH_MOUSE_LL`);
//!   optional emergency unlock shortcut uses standard Win32 `RegisterHotKey` on a dedicated
//!   blocking `GetMessageW` thread.
//! - When disabled (`enabled == false`), the monitor thread parks on a `Condvar` with zero wakeups.
//! - When enabled and the cursor is unclipped (full virtual desktop), each tick only performs
//!   microsecond `GetClipCursor` + `GetSystemMetrics` reads without enumerating windows/processes.
//! - All coordinate queries run under temporary `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2`.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Local;
use parking_lot::{Condvar, Mutex};
use uuid::Uuid;

use crate::core::error::AppResult;
use crate::core::store::Store;
use crate::core::system_info;
use crate::core::types::{
    CursorBinarySuspect, CursorGuardConfig, CursorGuardStatus, CursorGuardTick, CursorLockEvent,
    CursorSnapshot, CursorUnlockResult, CursorWindowMatch, MonitorRectInfo, ScreenRect,
};

pub const CURSOR_GUARD_CONFIG_KEY: &str = "cursor_guard_config";
pub const CURSOR_GUARD_EVENTS_KEY: &str = "cursor_guard_events";

const MAX_EVENTS: usize = 40;
const MAX_WHITELIST: usize = 96;
const MAX_MATCHED_WINDOWS: usize = 8;
const MERGE_WINDOW_SECS: u64 = 8;
const HOTKEY_ID: i32 = 0x5744; // 'WD'

pub type CursorTickCallback = Arc<dyn Fn(&CursorGuardTick) + Send + Sync + 'static>;

/// Resolves a preset id to `(human_label, mod_bits, vk_code)`.
/// `mod_bits`: `MOD_ALT = 0x1`, `MOD_CONTROL = 0x2`, `MOD_SHIFT = 0x4`, `MOD_NOREPEAT = 0x4000`.
pub fn hotkey_spec(preset: &str) -> (&'static str, u32, u32) {
    const MOD_ALT: u32 = 0x0001;
    const MOD_CTRL: u32 = 0x0002;
    const MOD_SHIFT: u32 = 0x0004;
    const MOD_NOREPEAT: u32 = 0x4000;
    match preset {
        "ctrl_alt_u" => ("Ctrl + Alt + U", MOD_CTRL | MOD_ALT | MOD_NOREPEAT, 0x55),
        "ctrl_alt_f12" => ("Ctrl + Alt + F12", MOD_CTRL | MOD_ALT | MOD_NOREPEAT, 0x7B),
        "ctrl_alt_home" => ("Ctrl + Alt + Home", MOD_CTRL | MOD_ALT | MOD_NOREPEAT, 0x24),
        _ => (
            "Ctrl + Alt + Shift + U",
            MOD_CTRL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
            0x55,
        ),
    }
}

fn clean_proc_list(raw: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in raw {
        let s = item.trim().to_ascii_lowercase();
        if s.is_empty()
            || s.len() > 128
            || s.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
            || s.chars().any(char::is_control)
        {
            continue;
        }
        if seen.insert(s.clone()) {
            out.push(s);
            if out.len() >= MAX_WHITELIST {
                break;
            }
        }
    }
    out
}

pub fn sanitize_config(mut cfg: CursorGuardConfig) -> CursorGuardConfig {
    cfg.poll_interval_ms = cfg.poll_interval_ms.clamp(80, 2_000);
    cfg.auto_unlock_delay_ms = cfg.auto_unlock_delay_ms.clamp(0, 5_000);
    if !matches!(
        cfg.hotkey_preset.as_str(),
        "ctrl_alt_shift_u" | "ctrl_alt_u" | "ctrl_alt_f12" | "ctrl_alt_home"
    ) {
        cfg.hotkey_preset = "ctrl_alt_shift_u".into();
    }
    cfg.whitelist = clean_proc_list(cfg.whitelist);
    cfg
}

pub fn load_config(store: &Store) -> CursorGuardConfig {
    store
        .get_kv(CURSOR_GUARD_CONFIG_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<CursorGuardConfig>(&raw).ok())
        .map(sanitize_config)
        .unwrap_or_default()
}

pub fn save_config_to_store(
    store: &Store,
    cfg: CursorGuardConfig,
) -> AppResult<CursorGuardConfig> {
    let clean = sanitize_config(cfg);
    store.set_kv(CURSOR_GUARD_CONFIG_KEY, &serde_json::to_string(&clean)?)?;
    Ok(clean)
}

fn load_events(store: &Store) -> Vec<CursorLockEvent> {
    let mut list: Vec<CursorLockEvent> = store
        .get_kv(CURSOR_GUARD_EVENTS_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<CursorLockEvent>>(&raw).ok())
        .unwrap_or_default();
    list.truncate(MAX_EVENTS);
    list
}

fn persist_events(store: &Store, events: &[CursorLockEvent]) {
    if let Ok(raw) = serde_json::to_string(events) {
        let _ = store.set_kv(CURSOR_GUARD_EVENTS_KEY, &raw);
    }
}

/// Replaces `C:\Users\<username>\...` with `%USERPROFILE%\...` for safe sharing/logging.
pub fn mask_user_profile_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.len() >= 10 && lower.as_bytes()[1] == b':' && lower[2..].starts_with("\\users\\") {
        let rest = &trimmed[9..];
        if let Some(sep) = rest.find('\\') {
            return format!("%USERPROFILE%{}", &rest[sep..]);
        }
        return "%USERPROFILE%".into();
    }
    trimmed.to_string()
}

/// Returns `true` when `clip` is strictly narrower than `virt` on any edge beyond a 1 px tolerance.
pub fn is_rect_clipped(clip: ScreenRect, virt: ScreenRect) -> bool {
    if virt.width <= 0 || virt.height <= 0 || clip.width <= 0 || clip.height <= 0 {
        return false;
    }
    clip.left > virt.left.saturating_add(1)
        || clip.top > virt.top.saturating_add(1)
        || clip.right < virt.right.saturating_sub(1)
        || clip.bottom < virt.bottom.saturating_sub(1)
}

fn rects_close(a: ScreenRect, b: ScreenRect, edge_tol: i32) -> bool {
    (a.left - b.left).abs() <= edge_tol
        && (a.top - b.top).abs() <= edge_tol
        && (a.right - b.right).abs() <= edge_tol
        && (a.bottom - b.bottom).abs() <= edge_tol
}

pub fn is_full_monitor_rect(r: ScreenRect, monitors: &[MonitorRectInfo]) -> bool {
    monitors
        .iter()
        .any(|m| rects_close(r, m.monitor, 4) || rects_close(r, m.work, 4))
}

pub fn is_fullscreen_on_any_monitor(
    win: &CursorWindowMatch,
    monitors: &[MonitorRectInfo],
) -> bool {
    if !win.visible || win.cloaked || is_shell_class(&win.class_name) {
        return false;
    }
    let r = win.window_rect;
    monitors.iter().any(|m| {
        let mr = m.monitor;
        r.left <= mr.left + 4
            && r.top <= mr.top + 4
            && r.right >= mr.right - 4
            && r.bottom >= mr.bottom - 4
            && r.width >= mr.width - 8
            && r.height >= mr.height - 8
    })
}

fn is_shell_class(class_name: &str) -> bool {
    matches!(
        class_name,
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Windows.UI.Core.CoreWindow"
            | "EdgeUiInputTopWndClass"
            | "NativeHWNDHost"
    )
}

fn is_shell_process_window(class_name: &str, proc_name: &str) -> bool {
    is_shell_class(class_name)
        && proc_name.eq_ignore_ascii_case("explorer.exe")
}

/// Scores how well a candidate window matches `clip`.
/// Returns `Some((match_kind, score))`.
pub fn classify_window_match(
    win_rect: ScreenRect,
    client_rect: Option<ScreenRect>,
    clip: ScreenRect,
    visible: bool,
    cloaked: bool,
    class_name: &str,
    proc_name: &str,
) -> Option<(&'static str, u32)> {
    if win_rect.width <= 0 || win_rect.height <= 0 || clip.width <= 0 || clip.height <= 0 {
        return None;
    }
    if is_shell_process_window(class_name, proc_name) {
        return None;
    }

    let vis_penalty: u32 = if !visible {
        26
    } else if cloaked {
        48
    } else {
        0
    };

    if let Some(cr) = client_rect {
        if cr.width > 0 && cr.height > 0 && rects_close(cr, clip, 6) {
            return Some(("exact_client", 100u32.saturating_sub(vis_penalty)));
        }
    }
    if rects_close(win_rect, clip, 6) {
        return Some(("exact_rect", 98u32.saturating_sub(vis_penalty)));
    }
    if let Some(cr) = client_rect {
        if cr.width > 0 && cr.height > 0 && rects_close(cr, clip, 32) {
            return Some(("near_client", 82u32.saturating_sub(vis_penalty)));
        }
    }
    if rects_close(win_rect, clip, 32) {
        return Some(("near_rect", 80u32.saturating_sub(vis_penalty)));
    }

    let same_win_size = clip.width >= 120
        && clip.height >= 80
        && (win_rect.width - clip.width).abs() <= 24
        && (win_rect.height - clip.height).abs() <= 24;
    let same_client_size = client_rect.is_some_and(|cr| {
        clip.width >= 120
            && clip.height >= 80
            && (cr.width - clip.width).abs() <= 24
            && (cr.height - clip.height).abs() <= 24
    });
    if same_win_size || same_client_size {
        return Some(("same_size", 58u32.saturating_sub(vis_penalty / 2)));
    }

    // Tight container check (visible non-cloaked only)
    if visible
        && !cloaked
        && clip.width >= 64
        && clip.height >= 64
        && win_rect.left <= clip.left + 4
        && win_rect.top <= clip.top + 4
        && win_rect.right >= clip.right - 4
        && win_rect.bottom >= clip.bottom - 4
    {
        let clip_area = (clip.width as u64).saturating_mul(clip.height as u64).max(1);
        let win_area = (win_rect.width as u64).saturating_mul(win_rect.height as u64);
        if win_area.saturating_mul(10) <= clip_area.saturating_mul(16) {
            return Some(("contains_clip", 46));
        }
    }

    None
}

/// Picks the most likely `(process_name, pid, confidence)` from captured window clues.
pub fn pick_primary_suspect(
    foreground: Option<&CursorWindowMatch>,
    capture: Option<&CursorWindowMatch>,
    under_cursor: Option<&CursorWindowMatch>,
    matched: &[CursorWindowMatch],
) -> (Option<String>, Option<u32>, String) {
    let fg_pid = foreground.map(|w| w.pid);
    let cap_pid = capture.map(|w| w.pid);

    if let Some(best) = matched.first() {
        let is_exact = matches!(
            best.match_kind.as_str(),
            "exact_client" | "exact_rect" | "child_exact"
        );
        let corroborated = Some(best.pid) == fg_pid || Some(best.pid) == cap_pid;
        if is_exact && ((best.visible && !best.cloaked) || corroborated) {
            return (
                Some(best.process_name.clone()),
                Some(best.pid),
                "high".into(),
            );
        }
        if is_exact || (best.score >= 70 && corroborated) || best.score >= 78 {
            return (
                Some(best.process_name.clone()),
                Some(best.pid),
                "medium".into(),
            );
        }
    }

    if let Some(cap) = capture {
        if !cap.process_name.is_empty() && !is_shell_process_window(&cap.class_name, &cap.process_name) {
            return (
                Some(cap.process_name.clone()),
                Some(cap.pid),
                "medium".into(),
            );
        }
    }

    if let Some(best) = matched.first() {
        if best.score >= 46 {
            return (
                Some(best.process_name.clone()),
                Some(best.pid),
                "low".into(),
            );
        }
    }

    if let Some(fg) = foreground {
        if !fg.process_name.is_empty() && !is_shell_process_window(&fg.class_name, &fg.process_name) {
            return (
                Some(fg.process_name.clone()),
                Some(fg.pid),
                "low".into(),
            );
        }
    }

    if let Some(uc) = under_cursor {
        if !uc.process_name.is_empty() && !is_shell_process_window(&uc.class_name, &uc.process_name) {
            return (
                Some(uc.process_name.clone()),
                Some(uc.pid),
                "low".into(),
            );
        }
    }

    (None, None, "unknown".into())
}

fn fmt_rect(r: ScreenRect) -> String {
    format!(
        "({},{})→({},{}) [{}×{}]",
        r.left, r.top, r.right, r.bottom, r.width, r.height
    )
}

fn build_event_summary(
    kind: &str,
    clip: ScreenRect,
    suspect_proc: Option<&str>,
    suspect_pid: Option<u32>,
    skipped_reason: Option<&str>,
    still_clipped: bool,
) -> String {
    let target = match (suspect_proc, suspect_pid) {
        (Some(p), Some(pid)) => format!("嫌疑：{p} (PID {pid})"),
        (Some(p), None) => format!("嫌疑：{p}"),
        _ => "未匹配到明确窗口（可能为隐藏/无框或刚失焦）".into(),
    };
    let rect_s = format!("{}×{}", clip.width, clip.height);
    match kind {
        "auto_unlocked" => {
            if still_clipped {
                format!("检测到 {rect_s} 锁定并尝试自动解锁，但被对方立即重新锁定 · {target}")
            } else {
                format!("已自动解除 {rect_s} 鼠标锁定 · {target}")
            }
        }
        "hotkey_unlocked" => {
            if still_clipped {
                format!("热键触发解锁 {rect_s}，但目标仍重新锁定 · {target}")
            } else {
                format!("热键已解除 {rect_s} 鼠标锁定 · {target}")
            }
        }
        "tray_unlocked" => {
            if still_clipped {
                format!("托盘触发解锁 {rect_s}，但目标仍重新锁定 · {target}")
            } else {
                format!("托盘已解除 {rect_s} 鼠标锁定 · {target}")
            }
        }
        "manual_unlocked" => {
            if still_clipped {
                format!("手动触发解锁 {rect_s}，但目标仍重新锁定 · {target}")
            } else {
                format!("已手动解除 {rect_s} 鼠标锁定 · {target}")
            }
        }
        "released" => format!("鼠标锁定 {rect_s} 已自行解除 · {target}"),
        _ => match skipped_reason {
            Some("whitelist") => format!("捕获 {rect_s} 锁定（白名单放行） · {target}"),
            Some("fullscreen") => format!("捕获 {rect_s} 锁定（全屏前台放行） · {target}"),
            _ => format!("捕获 {rect_s} 鼠标锁定 · {target}"),
        },
    }
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::ffi::c_void;
    use std::mem::size_of;
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM, POINT, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::Graphics::Gdi::{
        ClientToScreen, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
    };
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::HiDpi::{
        SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT,
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        ClipCursor, EnumChildWindows, EnumWindows, GetAncestor, GetClassNameW, GetClientRect,
        GetClipCursor, GetCursorPos, GetForegroundWindow, GetGUIThreadInfo, GetSystemMetrics,
        GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
        IsWindowVisible, WindowFromPoint, GA_ROOT, GUITHREADINFO, SM_CXVIRTUALSCREEN,
        SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    };

    #[link(name = "user32")]
    extern "system" {
        fn MessageBeep(u_type: u32) -> i32;
    }

    pub fn play_soft_beep() {
        unsafe {
            let _ = MessageBeep(0x0000_0040); // MB_ICONASTERISK
        }
    }

    pub struct DpiGuard {
        prev: DPI_AWARENESS_CONTEXT,
    }

    impl DpiGuard {
        pub fn enter_pmv2() -> Self {
            let prev = unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
            };
            Self { prev }
        }
    }

    impl Drop for DpiGuard {
        fn drop(&mut self) {
            if !self.prev.0.is_null() {
                unsafe {
                    let _ = SetThreadDpiAwarenessContext(self.prev);
                }
            }
        }
    }

    pub fn read_clip_and_virtual_fast() -> (ScreenRect, ScreenRect) {
        let mut r = RECT::default();
        let clip = if unsafe { GetClipCursor(&mut r) }.is_ok() {
            ScreenRect::from_ltrb(r.left, r.top, r.right, r.bottom)
        } else {
            ScreenRect::default()
        };
        let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
        let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
        let vw = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
        let vh = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
        let virt = ScreenRect::from_ltrb(vx, vy, vx.saturating_add(vw), vy.saturating_add(vh));
        (clip, virt)
    }

    pub fn read_cursor_pos() -> (i32, i32) {
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_ok() {
            (pt.x, pt.y)
        } else {
            (0, 0)
        }
    }

    pub fn release_clip_cursor() -> bool {
        unsafe { ClipCursor(None).is_ok() }
    }

    pub fn list_monitors() -> Vec<MonitorRectInfo> {
        unsafe extern "system" fn cb(
            hmon: HMONITOR,
            _hdc: HDC,
            _rect: *mut RECT,
            lparam: LPARAM,
        ) -> BOOL {
            let out = &mut *(lparam.0 as *mut Vec<MonitorRectInfo>);
            let mut mi = MONITORINFOEXW::default();
            mi.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(hmon, (&mut mi as *mut MONITORINFOEXW).cast()).as_bool() {
                let end = mi
                    .szDevice
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(mi.szDevice.len());
                let raw_name = String::from_utf16_lossy(&mi.szDevice[..end]);
                let short_name = raw_name
                    .strip_prefix(r"\\.\")
                    .unwrap_or(&raw_name)
                    .to_string();
                let mr = mi.monitorInfo.rcMonitor;
                let wr = mi.monitorInfo.rcWork;
                out.push(MonitorRectInfo {
                    device_name: short_name,
                    is_primary: (mi.monitorInfo.dwFlags & 1) != 0,
                    monitor: ScreenRect::from_ltrb(mr.left, mr.top, mr.right, mr.bottom),
                    work: ScreenRect::from_ltrb(wr.left, wr.top, wr.right, wr.bottom),
                });
            }
            BOOL(1)
        }

        let mut list: Vec<MonitorRectInfo> = Vec::new();
        unsafe {
            let _ = EnumDisplayMonitors(
                HDC::default(),
                None,
                Some(cb),
                LPARAM((&mut list as *mut Vec<MonitorRectInfo>) as isize),
            );
        }
        list.sort_by(|a, b| {
            b.is_primary
                .cmp(&a.is_primary)
                .then_with(|| a.monitor.left.cmp(&b.monitor.left))
                .then_with(|| a.monitor.top.cmp(&b.monitor.top))
        });
        list
    }

    fn build_pid_name_map() -> HashMap<u32, String> {
        let mut map = HashMap::new();
        let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return map;
        };
        let mut pe = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if unsafe { Process32FirstW(snap, &mut pe) }.is_ok() {
            loop {
                let end = pe
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(pe.szExeFile.len());
                let name = String::from_utf16_lossy(&pe.szExeFile[..end]);
                if !name.is_empty() {
                    map.insert(pe.th32ProcessID, name);
                }
                if unsafe { Process32NextW(snap, &mut pe) }.is_err() {
                    break;
                }
            }
        }
        unsafe {
            let _ = CloseHandle(snap);
        }
        map
    }

    fn query_pid_exe_path(pid: u32, cache: &mut HashMap<u32, String>) -> String {
        if let Some(p) = cache.get(&pid) {
            return p.clone();
        }
        let mut path = String::new();
        if pid > 4 {
            if let Ok(h) = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
                let mut buf = vec![0u16; 1024];
                let mut len = buf.len() as u32;
                if unsafe {
                    QueryFullProcessImageNameW(
                        h,
                        PROCESS_NAME_WIN32,
                        PWSTR(buf.as_mut_ptr()),
                        &mut len,
                    )
                }
                .is_ok()
                {
                    path = String::from_utf16_lossy(&buf[..len as usize]);
                }
                unsafe {
                    let _ = CloseHandle(h);
                }
            }
        }
        cache.insert(pid, path.clone());
        path
    }

    fn window_client_screen_rect(hwnd: HWND) -> Option<ScreenRect> {
        let mut cr = RECT::default();
        if unsafe { GetClientRect(hwnd, &mut cr) }.is_err() {
            return None;
        }
        let w = cr.right.saturating_sub(cr.left);
        let h = cr.bottom.saturating_sub(cr.top);
        if w <= 0 || h <= 0 {
            return None;
        }
        let mut tl = POINT {
            x: cr.left,
            y: cr.top,
        };
        if !unsafe { ClientToScreen(hwnd, &mut tl) }.as_bool() {
            return None;
        }
        Some(ScreenRect::from_ltrb(
            tl.x,
            tl.y,
            tl.x.saturating_add(w),
            tl.y.saturating_add(h),
        ))
    }

    fn is_window_cloaked(hwnd: HWND) -> bool {
        let mut cloaked: u32 = 0;
        let ok = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                (&mut cloaked as *mut u32).cast::<c_void>(),
                size_of::<u32>() as u32,
            )
            .is_ok()
        };
        ok && cloaked != 0
    }

    fn describe_window(
        hwnd: HWND,
        match_kind: &str,
        score: u32,
        is_child: bool,
        pid_names: &HashMap<u32, String>,
        path_cache: &mut HashMap<u32, String>,
    ) -> Option<CursorWindowMatch> {
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid: u32 = 0;
        unsafe {
            let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if pid == 0 {
            return None;
        }
        let raw_path = query_pid_exe_path(pid, path_cache);
        let process_name = pid_names
            .get(&pid)
            .cloned()
            .or_else(|| {
                Path::new(&raw_path)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_string())
            })
            .unwrap_or_else(|| format!("PID {pid}"));

        let mut cbuf = [0u16; 128];
        let clen = unsafe { GetClassNameW(hwnd, &mut cbuf) };
        let class_name = if clen > 0 {
            String::from_utf16_lossy(&cbuf[..clen as usize])
        } else {
            String::new()
        };

        let tlen = unsafe { GetWindowTextLengthW(hwnd) };
        let title = if tlen > 0 {
            let cap = (tlen as usize).min(200) + 1;
            let mut tbuf = vec![0u16; cap];
            let got = unsafe { GetWindowTextW(hwnd, &mut tbuf) };
            String::from_utf16_lossy(&tbuf[..got as usize])
                .trim()
                .to_string()
        } else {
            String::new()
        };

        let mut wr = RECT::default();
        let win_rect = if unsafe { GetWindowRect(hwnd, &mut wr) }.is_ok() {
            ScreenRect::from_ltrb(wr.left, wr.top, wr.right, wr.bottom)
        } else {
            ScreenRect::default()
        };
        let client_rect = window_client_screen_rect(hwnd);
        let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
        let cloaked = if is_child {
            false
        } else {
            is_window_cloaked(hwnd)
        };

        Some(CursorWindowMatch {
            hwnd: hwnd.0 as isize as i64,
            pid,
            process_name,
            exe_path: mask_user_profile_path(&raw_path),
            class_name,
            title,
            visible,
            cloaked,
            is_child,
            window_rect: win_rect,
            client_rect,
            match_kind: match_kind.to_string(),
            score,
        })
    }

    fn enum_top_windows() -> Vec<HWND> {
        unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let out = &mut *(lparam.0 as *mut Vec<HWND>);
            out.push(hwnd);
            BOOL(1)
        }
        let mut hwnds = Vec::with_capacity(256);
        unsafe {
            let _ = EnumWindows(Some(cb), LPARAM((&mut hwnds as *mut Vec<HWND>) as isize));
        }
        hwnds
    }

    fn enum_child_windows(parent: HWND, cap: usize) -> Vec<HWND> {
        struct Ctx {
            out: Vec<HWND>,
            cap: usize,
        }
        unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut Ctx);
            if ctx.out.len() >= ctx.cap {
                return BOOL(0);
            }
            ctx.out.push(hwnd);
            BOOL(1)
        }
        let mut ctx = Ctx {
            out: Vec::new(),
            cap,
        };
        unsafe {
            let _ = EnumChildWindows(parent, Some(cb), LPARAM((&mut ctx as *mut Ctx) as isize));
        }
        ctx.out
    }

    pub fn capture_snapshot(include_windows_always: bool) -> CursorSnapshot {
        let _dpi = DpiGuard::enter_pmv2();
        let (clip, virt) = read_clip_and_virtual_fast();
        let (cx, cy) = read_cursor_pos();
        let monitors = list_monitors();
        let is_clipped = is_rect_clipped(clip, virt);
        let is_full_monitor_clip = is_clipped && is_full_monitor_rect(clip, &monitors);
        let sampled_at = Local::now().format("%H:%M:%S%.3f").to_string();

        if !is_clipped && !include_windows_always {
            return CursorSnapshot {
                sampled_at,
                is_clipped: false,
                is_full_monitor_clip: false,
                clip_rect: clip,
                virtual_rect: virt,
                cursor_x: cx,
                cursor_y: cy,
                monitors,
                foreground: None,
                capture_window: None,
                under_cursor: None,
                matched_windows: Vec::new(),
                suspect_process: None,
                suspect_pid: None,
                suspect_confidence: "unknown".into(),
            };
        }

        let pid_names = build_pid_name_map();
        let mut path_cache = HashMap::new();

        let fg_hwnd = unsafe { GetForegroundWindow() };
        let foreground = describe_window(
            fg_hwnd,
            "foreground",
            0,
            false,
            &pid_names,
            &mut path_cache,
        );

        let mut gti = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        let capture_window = if unsafe { GetGUIThreadInfo(0, &mut gti) }.is_ok()
            && !gti.hwndCapture.0.is_null()
        {
            describe_window(
                gti.hwndCapture,
                "capture",
                0,
                false,
                &pid_names,
                &mut path_cache,
            )
        } else {
            None
        };

        let pt_hwnd = unsafe { WindowFromPoint(POINT { x: cx, y: cy }) };
        let under_root = if !pt_hwnd.0.is_null() {
            let root = unsafe { GetAncestor(pt_hwnd, GA_ROOT) };
            if !root.0.is_null() {
                root
            } else {
                pt_hwnd
            }
        } else {
            HWND::default()
        };
        let under_cursor = describe_window(
            under_root,
            "under_cursor",
            0,
            false,
            &pid_names,
            &mut path_cache,
        );

        let mut matched = Vec::new();
        if is_clipped {
            for hwnd in enum_top_windows() {
                let mut wr = RECT::default();
                if unsafe { GetWindowRect(hwnd, &mut wr) }.is_err() {
                    continue;
                }
                let win_rect = ScreenRect::from_ltrb(wr.left, wr.top, wr.right, wr.bottom);
                if win_rect.width <= 0 || win_rect.height <= 0 {
                    continue;
                }
                let client_rect = window_client_screen_rect(hwnd);
                let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
                let cloaked = is_window_cloaked(hwnd);

                let mut cbuf = [0u16; 128];
                let clen = unsafe { GetClassNameW(hwnd, &mut cbuf) };
                let class_name = if clen > 0 {
                    String::from_utf16_lossy(&cbuf[..clen as usize])
                } else {
                    String::new()
                };
                let mut pid: u32 = 0;
                unsafe {
                    let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
                }
                let pname = pid_names.get(&pid).map(String::as_str).unwrap_or("");

                if let Some((kind, mut score)) = classify_window_match(
                    win_rect,
                    client_rect,
                    clip,
                    visible,
                    cloaked,
                    &class_name,
                    pname,
                ) {
                    if hwnd == fg_hwnd {
                        score = score.saturating_add(12);
                    }
                    if capture_window
                        .as_ref()
                        .is_some_and(|c| c.pid == pid && pid != 0)
                    {
                        score = score.saturating_add(10);
                    }
                    if let Some(m) =
                        describe_window(hwnd, kind, score, false, &pid_names, &mut path_cache)
                    {
                        matched.push(m);
                    }
                }
            }

            // Inspect immediate/descendant child windows of foreground window (catches embedded viewports/WebViews).
            if !fg_hwnd.0.is_null() {
                for ch in enum_child_windows(fg_hwnd, 128) {
                    let mut wr = RECT::default();
                    if unsafe { GetWindowRect(ch, &mut wr) }.is_err() {
                        continue;
                    }
                    let r = ScreenRect::from_ltrb(wr.left, wr.top, wr.right, wr.bottom);
                    if r.width > 0 && r.height > 0 && rects_close(r, clip, 6) {
                        let visible = unsafe { IsWindowVisible(ch) }.as_bool();
                        let score = if visible { 95 } else { 65 };
                        if let Some(m) = describe_window(
                            ch,
                            "child_exact",
                            score,
                            true,
                            &pid_names,
                            &mut path_cache,
                        ) {
                            let dup = matched
                                .iter()
                                .any(|e| e.hwnd == m.hwnd || (e.pid == m.pid && e.score >= m.score && rects_close(e.window_rect, m.window_rect, 4)));
                            if !dup {
                                matched.push(m);
                            }
                        }
                    }
                }
            }

            matched.sort_by(|a, b| {
                b.score
                    .cmp(&a.score)
                    .then_with(|| b.visible.cmp(&a.visible))
                    .then_with(|| a.cloaked.cmp(&b.cloaked))
            });
            matched.truncate(MAX_MATCHED_WINDOWS);
        }

        let (suspect_process, suspect_pid, suspect_confidence) = if is_clipped {
            pick_primary_suspect(
                foreground.as_ref(),
                capture_window.as_ref(),
                under_cursor.as_ref(),
                &matched,
            )
        } else {
            (None, None, "unknown".into())
        };

        CursorSnapshot {
            sampled_at,
            is_clipped,
            is_full_monitor_clip,
            clip_rect: clip,
            virtual_rect: virt,
            cursor_x: cx,
            cursor_y: cy,
            monitors,
            foreground,
            capture_window,
            under_cursor,
            matched_windows: matched,
            suspect_process,
            suspect_pid,
            suspect_confidence,
        }
    }

    /// Finds top-level windows whose outer or client dimensions match `target_w × target_h ± tolerance`.
    /// Passing `target_w == 0 || target_h == 0` scans for windows roughly centered on any monitor's work area.
    pub fn scan_windows_by_size(
        target_w: i32,
        target_h: i32,
        tolerance: i32,
        include_hidden: bool,
    ) -> Vec<CursorWindowMatch> {
        let _dpi = DpiGuard::enter_pmv2();
        let tol = tolerance.clamp(0, 400);
        let centered_mode = target_w <= 0 || target_h <= 0;
        let monitors = if centered_mode {
            list_monitors()
        } else {
            Vec::new()
        };
        let pid_names = build_pid_name_map();
        let mut path_cache = HashMap::new();
        let mut out = Vec::new();

        for hwnd in enum_top_windows() {
            let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
            if !include_hidden && !visible {
                continue;
            }
            let mut wr = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut wr) }.is_err() {
                continue;
            }
            let r = ScreenRect::from_ltrb(wr.left, wr.top, wr.right, wr.bottom);
            if r.width < 120 || r.height < 80 {
                continue;
            }
            let cr = window_client_screen_rect(hwnd);

            let hit_score = if centered_mode {
                let cx = r.left + r.width / 2;
                let cy = r.top + r.height / 2;
                let mut best: Option<u32> = None;
                for m in &monitors {
                    let mw = m.work;
                    // Exclude full-monitor / maximized windows
                    if r.width >= mw.width - 16 && r.height >= mw.height - 16 {
                        continue;
                    }
                    let mcx = mw.left + mw.width / 2;
                    let mcy = mw.top + mw.height / 2;
                    let dx = (cx - mcx).abs();
                    let dy = (cy - mcy).abs();
                    let m_tol = tol.max(16);
                    if dx <= m_tol && dy <= m_tol {
                        let s = 100u32.saturating_sub(((dx + dy) / 2) as u32);
                        best = Some(best.map_or(s, |prev| prev.max(s)));
                    }
                }
                best
            } else {
                let dw = (r.width - target_w).abs();
                let dh = (r.height - target_h).abs();
                let outer_ok = dw <= tol && dh <= tol;
                let client_diff = cr.and_then(|c| {
                    let cdw = (c.width - target_w).abs();
                    let cdh = (c.height - target_h).abs();
                    if cdw <= tol && cdh <= tol {
                        Some((cdw + cdh) as u32)
                    } else {
                        None
                    }
                });
                if outer_ok || client_diff.is_some() {
                    let err = if outer_ok {
                        ((dw + dh) as u32).min(client_diff.unwrap_or(u32::MAX))
                    } else {
                        client_diff.unwrap_or(tol as u32)
                    };
                    Some(100u32.saturating_sub(err.min(80)))
                } else {
                    None
                }
            };

            if let Some(mut score) = hit_score {
                if !visible {
                    score = score.saturating_sub(15);
                }
                if let Some(m) =
                    describe_window(hwnd, "size_scan", score, false, &pid_names, &mut path_cache)
                {
                    if !is_shell_process_window(&m.class_name, &m.process_name) {
                        out.push(m);
                    }
                }
            }
        }

        out.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| b.visible.cmp(&a.visible))
                .then_with(|| a.process_name.cmp(&b.process_name))
        });
        out.truncate(40);
        out
    }

    fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
        if needle.is_empty() || haystack.len() < needle.len() {
            return false;
        }
        haystack.windows(needle.len()).any(|w| w == needle)
    }

    fn scan_binary_markers(path: &Path, max_bytes: u64) -> Option<(bool, bool, u64)> {
        let meta = std::fs::metadata(path).ok()?;
        let len = meta.len();
        if len == 0 || len > max_bytes {
            return None;
        }
        let data = std::fs::read(path).ok()?;
        let has_clip = contains_bytes(&data, b"ClipCursor");
        let has_hook = contains_bytes(&data, b"SetWindowsHookEx");
        Some((has_clip, has_hook, len))
    }

    fn categorize_proc(lower: &str) -> &'static str {
        if matches!(
            lower,
            "gameviewer.exe"
                | "airpane.exe"
                | "sunloginclient.exe"
                | "todesk.exe"
                | "parsec.exe"
                | "rustdesk.exe"
                | "teamviewer.exe"
                | "anydesk.exe"
                | "moonlight.exe"
                | "sunshine.exe"
                | "mstsc.exe"
                | "kdeconnectd.exe"
                | "kdeconnect-indicator.exe"
        ) {
            "远程桌面 / 串流 / 跨屏"
        } else if matches!(
            lower,
            "pixpin.exe" | "snipaste.exe" | "sharex.exe" | "obs64.exe" | "bandicam.exe"
        ) {
            "截图 / 录屏"
        } else if matches!(
            lower,
            "magpie.exe" | "losslessscaling.exe" | "nvidia overlay.exe"
        ) {
            "缩放 / 游戏覆盖层"
        } else if matches!(
            lower,
            "armouryswagent.exe"
                | "lghub_agent.exe"
                | "razercentral.exe"
                | "icue.exe"
                | "quicker.exe"
                | "listary.exe"
                | "utools.exe"
        ) {
            "外设 / 效率 / 快捷键"
        } else if lower.contains("windeck") {
            "本程序（Tauri/tao 仅在 GRABBED=true 时调用，已验证恒为 false）"
        } else if matches!(
            lower,
            "oneup-notebook.exe" | "apifoxappagent.exe" | "apifox.exe"
        ) {
            "桌面应用（Tauri / Electron）"
        } else {
            "第三方应用"
        }
    }

    /// On-demand (never automatic) binary marker scan of currently running non-Windows processes.
    pub fn scan_suspect_processes(whitelist: &[String]) -> Vec<CursorBinarySuspect> {
        let wl: HashSet<&str> = whitelist.iter().map(String::as_str).collect();
        let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return Vec::new();
        };

        struct Group {
            display_name: String,
            exe_path: String,
            pids: Vec<u32>,
        }
        let mut groups: HashMap<String, Group> = HashMap::new();
        let mut path_cache = HashMap::new();

        let mut pe = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if unsafe { Process32FirstW(snap, &mut pe) }.is_ok() {
            loop {
                let pid = pe.th32ProcessID;
                if pid > 4 {
                    let end = pe
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(pe.szExeFile.len());
                    let name = String::from_utf16_lossy(&pe.szExeFile[..end]);
                    if !name.is_empty() {
                        let p = query_pid_exe_path(pid, &mut path_cache);
                        let p_lower = p.to_ascii_lowercase();
                        if !p.is_empty() && !p_lower.starts_with(r"c:\windows\") {
                            let key = name.to_ascii_lowercase();
                            let entry = groups.entry(key).or_insert_with(|| Group {
                                display_name: name,
                                exe_path: p,
                                pids: Vec::new(),
                            });
                            entry.pids.push(pid);
                        }
                    }
                }
                if unsafe { Process32NextW(snap, &mut pe) }.is_err() {
                    break;
                }
            }
        }
        unsafe {
            let _ = CloseHandle(snap);
        }

        const MAX_EXE_BYTES: u64 = 96 * 1024 * 1024;
        const MAX_DLL_BYTES: u64 = 16 * 1024 * 1024;
        const MAX_TOTAL_BYTES: u64 = 480 * 1024 * 1024;
        let mut total_read: u64 = 0;
        let mut scanned_dirs: HashMap<String, (bool, bool, Vec<String>)> = HashMap::new();
        let mut out = Vec::new();

        let mut items: Vec<(String, Group)> = groups.into_iter().collect();
        items.sort_by(|a, b| a.0.cmp(&b.0));

        for (lower, grp) in items {
            if total_read >= MAX_TOTAL_BYTES {
                break;
            }
            let exe = Path::new(&grp.exe_path);
            let (mut has_clip, mut has_hook) = (false, false);
            if let Some((hc, hh, n)) = scan_binary_markers(exe, MAX_EXE_BYTES) {
                has_clip = hc;
                has_hook = hh;
                total_read = total_read.saturating_add(n);
            }

            let mut matched_dlls = Vec::new();
            let check_sibling_dlls = matches!(
                lower.as_str(),
                "gameviewer.exe"
                    | "airpane.exe"
                    | "pixpin.exe"
                    | "snipaste.exe"
                    | "magpie.exe"
                    | "losslessscaling.exe"
                    | "nvidia overlay.exe"
                    | "kdeconnect-indicator.exe"
                    | "kdeconnectd.exe"
                    | "wps.exe"
                    | "rustdesk.exe"
                    | "todesk.exe"
                    | "sunloginclient.exe"
                    | "parsec.exe"
            );
            if check_sibling_dlls && total_read < MAX_TOTAL_BYTES {
                if let Some(dir) = exe.parent() {
                    let dk = dir.to_string_lossy().to_ascii_lowercase();
                    let (dc, dh, dlist) = if let Some(cached) = scanned_dirs.get(&dk) {
                        cached.clone()
                    } else {
                        let mut c_hit = false;
                        let mut h_hit = false;
                        let mut names = Vec::new();
                        if let Ok(rd) = std::fs::read_dir(dir) {
                            let mut count = 0usize;
                            for entry in rd.flatten() {
                                if count >= 32 || total_read >= MAX_TOTAL_BYTES {
                                    break;
                                }
                                let p = entry.path();
                                let is_dll = p
                                    .extension()
                                    .and_then(|s| s.to_str())
                                    .is_some_and(|e| e.eq_ignore_ascii_case("dll"));
                                if !is_dll {
                                    continue;
                                }
                                count += 1;
                                if let Some((fc, fh, n)) = scan_binary_markers(&p, MAX_DLL_BYTES) {
                                    total_read = total_read.saturating_add(n);
                                    if fc || fh {
                                        c_hit |= fc;
                                        h_hit |= fh;
                                        if let Some(fn_s) = p.file_name().and_then(|s| s.to_str()) {
                                            let tag = match (fc, fh) {
                                                (true, true) => "Clip+Hook",
                                                (true, false) => "Clip",
                                                _ => "Hook",
                                            };
                                            if names.len() < 8 {
                                                names.push(format!("{fn_s} ({tag})"));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        scanned_dirs.insert(dk, (c_hit, h_hit, names.clone()));
                        (c_hit, h_hit, names)
                    };
                    has_clip |= dc;
                    has_hook |= dh;
                    matched_dlls = dlist;
                }
            }

            if has_clip || has_hook {
                out.push(CursorBinarySuspect {
                    process_name: grp.display_name,
                    instance_count: grp.pids.len() as u32,
                    pids: grp.pids.into_iter().take(8).collect(),
                    has_clip_cursor: has_clip,
                    has_windows_hook: has_hook,
                    matched_dlls,
                    category: categorize_proc(&lower).into(),
                    whitelisted: wl.contains(lower.as_str()),
                });
            }
        }

        out.sort_by(|a, b| {
            let rank = |x: &CursorBinarySuspect| -> u8 {
                if x.process_name.eq_ignore_ascii_case("windeck.exe") {
                    0
                } else if x.has_clip_cursor && x.has_windows_hook {
                    3
                } else if x.has_clip_cursor {
                    2
                } else {
                    1
                }
            };
            rank(b)
                .cmp(&rank(a))
                .then_with(|| a.process_name.to_ascii_lowercase().cmp(&b.process_name.to_ascii_lowercase()))
        });
        out
    }

    pub const WM_APP_RELOAD_HOTKEY: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 11;

    pub fn post_reload_hotkey(tid: u32) {
        if tid == 0 {
            return;
        }
        use windows::Win32::Foundation::WPARAM;
        use windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW;
        unsafe {
            let _ = PostThreadMessageW(tid, WM_APP_RELOAD_HOTKEY, WPARAM(0), LPARAM(0));
        }
    }
}

#[cfg(not(windows))]
mod win_impl {
    use super::*;
    pub fn play_soft_beep() {}
    pub struct DpiGuard;
    impl DpiGuard {
        pub fn enter_pmv2() -> Self {
            Self
        }
    }
    pub fn read_clip_and_virtual_fast() -> (ScreenRect, ScreenRect) {
        (ScreenRect::default(), ScreenRect::default())
    }
    pub fn release_clip_cursor() -> bool {
        false
    }
    pub fn capture_snapshot(_include_windows_always: bool) -> CursorSnapshot {
        CursorSnapshot {
            sampled_at: Local::now().format("%H:%M:%S%.3f").to_string(),
            suspect_confidence: "unknown".into(),
            ..Default::default()
        }
    }
    pub fn scan_windows_by_size(
        _target_w: i32,
        _target_h: i32,
        _tolerance: i32,
        _include_hidden: bool,
    ) -> Vec<CursorWindowMatch> {
        Vec::new()
    }
    pub fn scan_suspect_processes(_whitelist: &[String]) -> Vec<CursorBinarySuspect> {
        Vec::new()
    }
    pub fn post_reload_hotkey(_tid: u32) {}
}

struct GuardState {
    config: CursorGuardConfig,
    events: Vec<CursorLockEvent>,
    last_event_instant: Option<Instant>,
    total_detections: u64,
    total_unlocks: u64,
    hotkey_active: bool,
    hotkey_error: Option<String>,
    hotkey_applied_gen: u64,
    hotkey_target_gen: u64,
    last_snapshot: CursorSnapshot,
}

struct Inner {
    store: Arc<Store>,
    state: Mutex<GuardState>,
    cvar: Condvar,
    hotkey_cvar: Condvar,
    hotkey_tid: AtomicU32,
    stop: AtomicBool,
    tick_cb: Mutex<Option<CursorTickCallback>>,
}

pub struct CursorGuard {
    inner: Arc<Inner>,
}

impl CursorGuard {
    pub fn new(store: Arc<Store>) -> Arc<Self> {
        let cfg = load_config(&store);
        let events = load_events(&store);
        let init_snap = win_impl::capture_snapshot(false);
        let inner = Arc::new(Inner {
            store,
            state: Mutex::new(GuardState {
                config: cfg,
                events,
                last_event_instant: None,
                total_detections: 0,
                total_unlocks: 0,
                hotkey_active: false,
                hotkey_error: None,
                hotkey_applied_gen: 0,
                hotkey_target_gen: 1,
                last_snapshot: init_snap,
            }),
            cvar: Condvar::new(),
            hotkey_cvar: Condvar::new(),
            hotkey_tid: AtomicU32::new(0),
            stop: AtomicBool::new(false),
            tick_cb: Mutex::new(None),
        });

        let guard = Arc::new(Self {
            inner: inner.clone(),
        });

        let mon_inner = inner.clone();
        let _ = std::thread::Builder::new()
            .name("windeck-cursor-guard".into())
            .spawn(move || monitor_loop(mon_inner));

        let hk_guard = guard.clone();
        let _ = std::thread::Builder::new()
            .name("windeck-cursor-hotkey".into())
            .spawn(move || hotkey_loop(hk_guard));

        guard
    }

    pub fn set_tick_callback(&self, cb: CursorTickCallback) {
        *self.inner.tick_cb.lock() = Some(cb);
    }

    pub fn config_snapshot(&self) -> CursorGuardConfig {
        self.inner.state.lock().config.clone()
    }

    pub fn status(&self) -> CursorGuardStatus {
        let snap = win_impl::capture_snapshot(true);
        let mut g = self.inner.state.lock();
        g.last_snapshot = snap.clone();
        let (label, _, _) = hotkey_spec(&g.config.hotkey_preset);
        CursorGuardStatus {
            running: g.config.enabled && !self.inner.stop.load(Ordering::Acquire),
            hotkey_active: g.hotkey_active,
            hotkey_label: label.into(),
            hotkey_error: g.hotkey_error.clone(),
            is_self_elevated: system_info::is_current_process_elevated(),
            total_detections: g.total_detections,
            total_unlocks: g.total_unlocks,
            config: g.config.clone(),
            snapshot: snap,
            events: g.events.clone(),
        }
    }

    pub fn inspect_now(&self) -> CursorSnapshot {
        let snap = win_impl::capture_snapshot(true);
        self.inner.state.lock().last_snapshot = snap.clone();
        snap
    }

    pub fn update_config(&self, next: CursorGuardConfig) -> AppResult<CursorGuardStatus> {
        let saved = save_config_to_store(&self.inner.store, next)?;
        let target_gen = {
            let mut g = self.inner.state.lock();
            g.config = saved;
            g.hotkey_target_gen = g.hotkey_target_gen.saturating_add(1);
            g.hotkey_target_gen
        };
        self.inner.cvar.notify_all();
        self.inner.hotkey_cvar.notify_all();
        win_impl::post_reload_hotkey(self.inner.hotkey_tid.load(Ordering::Acquire));

        // Briefly wait (up to 250ms) so the returned status reflects actual RegisterHotKey success/conflict.
        let deadline = Instant::now() + Duration::from_millis(250);
        {
            let mut g = self.inner.state.lock();
            while g.hotkey_applied_gen < target_gen && !self.inner.stop.load(Ordering::Acquire) {
                if self.inner.hotkey_cvar.wait_until(&mut g, deadline).timed_out() {
                    break;
                }
            }
        }
        Ok(self.status())
    }

    pub fn toggle_enabled(&self, enabled: bool) -> AppResult<CursorGuardStatus> {
        let mut cfg = self.config_snapshot();
        cfg.enabled = enabled;
        self.update_config(cfg)
    }

    pub fn clear_events(&self) -> AppResult<()> {
        let mut g = self.inner.state.lock();
        g.events.clear();
        g.last_event_instant = None;
        g.total_detections = 0;
        g.total_unlocks = 0;
        drop(g);
        self.inner.store.set_kv(CURSOR_GUARD_EVENTS_KEY, "[]")?;
        Ok(())
    }

    /// Captures full diagnostic context first, then calls `ClipCursor(NULL)` and verifies release.
    /// `trigger`: `"manual" | "tray" | "hotkey"`.
    pub fn unlock_now(&self, trigger: &str) -> CursorUnlockResult {
        let before = win_impl::capture_snapshot(true);
        let was_clipped = before.is_clipped;
        let called_ok = win_impl::release_clip_cursor();
        if was_clipped {
            std::thread::sleep(Duration::from_millis(18));
        }
        let after = win_impl::capture_snapshot(false);
        let still_clipped = after.is_clipped;
        let unlocked = called_ok && !still_clipped;

        let beep = self.inner.state.lock().config.beep_on_unlock;
        if beep && was_clipped && unlocked {
            win_impl::play_soft_beep();
        }

        let kind = match trigger {
            "hotkey" => "hotkey_unlocked",
            "tray" => "tray_unlocked",
            _ => "manual_unlocked",
        };

        let event = if was_clipped {
            let now = Local::now();
            let ev = CursorLockEvent {
                id: Uuid::new_v4().to_string(),
                timestamp: now.format("%H:%M:%S%.3f").to_string(),
                date_time: now.format("%Y-%m-%d %H:%M:%S").to_string(),
                kind: kind.into(),
                clip_rect: before.clip_rect,
                virtual_rect: before.virtual_rect,
                cursor_x: before.cursor_x,
                cursor_y: before.cursor_y,
                duration_ms: None,
                repeat_count: 1,
                unlocked,
                skipped_reason: None,
                suspect_process: before.suspect_process.clone(),
                suspect_pid: before.suspect_pid,
                suspect_confidence: before.suspect_confidence.clone(),
                foreground: before.foreground.clone(),
                capture_window: before.capture_window.clone(),
                under_cursor: before.under_cursor.clone(),
                matched_windows: before.matched_windows.clone(),
                summary: build_event_summary(
                    kind,
                    before.clip_rect,
                    before.suspect_process.as_deref(),
                    before.suspect_pid,
                    None,
                    still_clipped,
                ),
            };
            let tick = {
                let mut g = self.inner.state.lock();
                if unlocked {
                    g.total_unlocks = g.total_unlocks.saturating_add(1);
                }
                g.last_snapshot = after.clone();
                let stored = push_or_merge_event(&self.inner.store, &mut g, ev);
                make_tick(&self.inner, &g, after.clone(), Some(stored.clone()), true)
            };
            emit_tick(&self.inner, &tick);
            tick.new_event
        } else {
            let tick = {
                let mut g = self.inner.state.lock();
                g.last_snapshot = after.clone();
                make_tick(&self.inner, &g, after.clone(), None, false)
            };
            emit_tick(&self.inner, &tick);
            None
        };

        let message = if !was_clipped {
            if called_ok {
                format!(
                    "已重置 ClipCursor（当前本就处于完整虚拟桌面 {}）",
                    fmt_rect(after.virtual_rect)
                )
            } else {
                "当前未检测到 ClipCursor 限制（若鼠标仍被卡住，可能为底层鼠标钩子拦截）".into()
            }
        } else if still_clipped {
            let who = before
                .suspect_process
                .as_deref()
                .unwrap_or("未知进程");
            format!(
                "已执行 ClipCursor(NULL)，但被 {who} 立即重新锁回 {}",
                fmt_rect(after.clip_rect)
            )
        } else {
            let who = match (before.suspect_process.as_deref(), before.suspect_pid) {
                (Some(p), Some(pid)) => format!(" · 嫌疑：{p} (PID {pid})"),
                (Some(p), None) => format!(" · 嫌疑：{p}"),
                _ => String::new(),
            };
            format!(
                "已解除 {} 鼠标锁定，恢复完整虚拟桌面{who}",
                fmt_rect(before.clip_rect)
            )
        };

        CursorUnlockResult {
            was_clipped,
            unlocked,
            still_clipped,
            before_rect: before.clip_rect,
            after_rect: after.clip_rect,
            virtual_rect: after.virtual_rect,
            suspect_process: before.suspect_process,
            suspect_pid: before.suspect_pid,
            message,
            event,
        }
    }

    pub fn scan_windows_by_size(
        &self,
        target_w: i32,
        target_h: i32,
        tolerance: i32,
        include_hidden: bool,
    ) -> Vec<CursorWindowMatch> {
        win_impl::scan_windows_by_size(target_w, target_h, tolerance, include_hidden)
    }

    pub fn scan_suspect_processes(&self) -> Vec<CursorBinarySuspect> {
        let wl = self.inner.state.lock().config.whitelist.clone();
        win_impl::scan_suspect_processes(&wl)
    }

    pub fn stop(&self) {
        self.inner.stop.store(true, Ordering::Release);
        self.inner.cvar.notify_all();
        self.inner.hotkey_cvar.notify_all();
        win_impl::post_reload_hotkey(self.inner.hotkey_tid.load(Ordering::Acquire));
    }
}

fn make_tick(
    inner: &Inner,
    g: &GuardState,
    snapshot: CursorSnapshot,
    new_event: Option<CursorLockEvent>,
    updated_events: bool,
) -> CursorGuardTick {
    CursorGuardTick {
        running: g.config.enabled && !inner.stop.load(Ordering::Acquire),
        hotkey_active: g.hotkey_active,
        hotkey_error: g.hotkey_error.clone(),
        total_detections: g.total_detections,
        total_unlocks: g.total_unlocks,
        snapshot,
        new_event,
        updated_events,
    }
}

fn emit_tick(inner: &Inner, tick: &CursorGuardTick) {
    let cb = inner.tick_cb.lock().clone();
    if let Some(f) = cb {
        f(tick);
    }
}

fn push_or_merge_event(
    store: &Store,
    g: &mut GuardState,
    ev: CursorLockEvent,
) -> CursorLockEvent {
    let now_inst = Instant::now();
    let can_merge = g
        .last_event_instant
        .is_some_and(|t| now_inst.duration_since(t) <= Duration::from_secs(MERGE_WINDOW_SECS))
        && g.events.first().is_some_and(|prev| {
            prev.kind == ev.kind
                && prev.suspect_process == ev.suspect_process
                && prev.suspect_pid == ev.suspect_pid
                && rects_close(prev.clip_rect, ev.clip_rect, 4)
        });

    if can_merge {
        if let Some(first) = g.events.first_mut() {
            first.repeat_count = first.repeat_count.saturating_add(1);
            first.timestamp = ev.timestamp;
            first.date_time = ev.date_time;
            first.cursor_x = ev.cursor_x;
            first.cursor_y = ev.cursor_y;
            first.unlocked = ev.unlocked;
            let cloned = first.clone();
            g.last_event_instant = Some(now_inst);
            persist_events(store, &g.events);
            return cloned;
        }
    }

    g.events.insert(0, ev.clone());
    g.events.truncate(MAX_EVENTS);
    g.last_event_instant = Some(now_inst);
    persist_events(store, &g.events);
    ev
}

fn update_event_duration(store: &Store, g: &mut GuardState, event_id: &str, duration_ms: u64) {
    if let Some(ev) = g.events.iter_mut().find(|e| e.id == event_id) {
        ev.duration_ms = Some(duration_ms);
        persist_events(store, &g.events);
    }
}

struct ActiveClipEpisode {
    rect: ScreenRect,
    started_at: Instant,
    event_id: String,
    unlocked_attempted: bool,
    last_unlock_attempt: Option<Instant>,
}

fn monitor_loop(inner: Arc<Inner>) {
    let _dpi = win_impl::DpiGuard::enter_pmv2();
    let mut active: Option<ActiveClipEpisode> = None;

    loop {
        let cfg = {
            let mut g = inner.state.lock();
            while !g.config.enabled && !inner.stop.load(Ordering::Acquire) {
                active = None;
                inner.cvar.wait(&mut g);
            }
            if inner.stop.load(Ordering::Acquire) {
                break;
            }
            g.config.clone()
        };

        // Fast path: 4 microsecond Win32 calls; no EnumWindows / ToolHelp when unclipped.
        let (clip, virt) = win_impl::read_clip_and_virtual_fast();
        let clipped = is_rect_clipped(clip, virt);
        let now_inst = Instant::now();

        if clipped {
            let rect_changed = active
                .as_ref()
                .is_none_or(|ep| !rects_close(ep.rect, clip, 4));

            if rect_changed {
                let snap = win_impl::capture_snapshot(true);
                let wl_hit = snap
                    .suspect_process
                    .as_deref()
                    .is_some_and(|p| cfg.whitelist.iter().any(|w| w.eq_ignore_ascii_case(p)));
                let fs_hit = cfg.ignore_fullscreen_foreground
                    && snap
                        .foreground
                        .as_ref()
                        .is_some_and(|fg| is_fullscreen_on_any_monitor(fg, &snap.monitors));

                let skipped_reason = if !cfg.auto_unlock {
                    None
                } else if wl_hit {
                    Some("whitelist".to_string())
                } else if fs_hit {
                    Some("fullscreen".to_string())
                } else {
                    None
                };

                let now_dt = Local::now();
                let mut kind = "detected".to_string();
                let mut unlocked = false;
                let mut still_clipped = true;
                let mut unlock_attempted = false;
                let mut last_attempt = None;

                if cfg.auto_unlock && skipped_reason.is_none() && cfg.auto_unlock_delay_ms == 0 {
                    unlock_attempted = true;
                    last_attempt = Some(now_inst);
                    let ok = win_impl::release_clip_cursor();
                    std::thread::sleep(Duration::from_millis(12));
                    let (ac, av) = win_impl::read_clip_and_virtual_fast();
                    still_clipped = is_rect_clipped(ac, av);
                    unlocked = ok && !still_clipped;
                    kind = "auto_unlocked".into();
                    if cfg.beep_on_unlock && unlocked {
                        win_impl::play_soft_beep();
                    }
                }

                let ev = CursorLockEvent {
                    id: Uuid::new_v4().to_string(),
                    timestamp: now_dt.format("%H:%M:%S%.3f").to_string(),
                    date_time: now_dt.format("%Y-%m-%d %H:%M:%S").to_string(),
                    kind: kind.clone(),
                    clip_rect: snap.clip_rect,
                    virtual_rect: snap.virtual_rect,
                    cursor_x: snap.cursor_x,
                    cursor_y: snap.cursor_y,
                    duration_ms: if unlocked { Some(0) } else { None },
                    repeat_count: 1,
                    unlocked,
                    skipped_reason: skipped_reason.clone(),
                    suspect_process: snap.suspect_process.clone(),
                    suspect_pid: snap.suspect_pid,
                    suspect_confidence: snap.suspect_confidence.clone(),
                    foreground: snap.foreground.clone(),
                    capture_window: snap.capture_window.clone(),
                    under_cursor: snap.under_cursor.clone(),
                    matched_windows: snap.matched_windows.clone(),
                    summary: build_event_summary(
                        &kind,
                        snap.clip_rect,
                        snap.suspect_process.as_deref(),
                        snap.suspect_pid,
                        skipped_reason.as_deref(),
                        still_clipped,
                    ),
                };

                let (stored, tick) = {
                    let mut g = inner.state.lock();
                    g.total_detections = g.total_detections.saturating_add(1);
                    if unlocked {
                        g.total_unlocks = g.total_unlocks.saturating_add(1);
                    }
                    let final_snap = if unlocked {
                        win_impl::capture_snapshot(false)
                    } else {
                        snap
                    };
                    g.last_snapshot = final_snap.clone();
                    let stored = push_or_merge_event(&inner.store, &mut g, ev);
                    let tick = make_tick(&inner, &g, final_snap, Some(stored.clone()), true);
                    (stored, tick)
                };
                emit_tick(&inner, &tick);

                active = if unlocked {
                    None
                } else {
                    Some(ActiveClipEpisode {
                        rect: clip,
                        started_at: now_inst,
                        event_id: stored.id,
                        unlocked_attempted: unlock_attempted,
                        last_unlock_attempt: last_attempt,
                    })
                };
            } else if cfg.auto_unlock {
                // Existing clip episode: check if auto-unlock delay has elapsed (with >=1.5s retry backoff).
                if let Some(ep) = active.as_mut() {
                    let held_ms = now_inst.duration_since(ep.started_at).as_millis() as u64;
                    let backoff_ok = ep
                        .last_unlock_attempt
                        .is_none_or(|t| now_inst.duration_since(t) >= Duration::from_millis(1_500));
                    if held_ms >= cfg.auto_unlock_delay_ms as u64
                        && (!ep.unlocked_attempted || backoff_ok)
                    {
                        let snap = win_impl::capture_snapshot(true);
                        let wl_hit = snap
                            .suspect_process
                            .as_deref()
                            .is_some_and(|p| cfg.whitelist.iter().any(|w| w.eq_ignore_ascii_case(p)));
                        let fs_hit = cfg.ignore_fullscreen_foreground
                            && snap
                                .foreground
                                .as_ref()
                                .is_some_and(|fg| is_fullscreen_on_any_monitor(fg, &snap.monitors));

                        if !wl_hit && !fs_hit {
                            ep.unlocked_attempted = true;
                            ep.last_unlock_attempt = Some(now_inst);
                            let ok = win_impl::release_clip_cursor();
                            std::thread::sleep(Duration::from_millis(12));
                            let (ac, av) = win_impl::read_clip_and_virtual_fast();
                            let still = is_rect_clipped(ac, av);
                            let unlocked = ok && !still;
                            if cfg.beep_on_unlock && unlocked {
                                win_impl::play_soft_beep();
                            }
                            let now_dt = Local::now();
                            let ev = CursorLockEvent {
                                id: Uuid::new_v4().to_string(),
                                timestamp: now_dt.format("%H:%M:%S%.3f").to_string(),
                                date_time: now_dt.format("%Y-%m-%d %H:%M:%S").to_string(),
                                kind: "auto_unlocked".into(),
                                clip_rect: snap.clip_rect,
                                virtual_rect: snap.virtual_rect,
                                cursor_x: snap.cursor_x,
                                cursor_y: snap.cursor_y,
                                duration_ms: Some(held_ms),
                                repeat_count: 1,
                                unlocked,
                                skipped_reason: None,
                                suspect_process: snap.suspect_process.clone(),
                                suspect_pid: snap.suspect_pid,
                                suspect_confidence: snap.suspect_confidence.clone(),
                                foreground: snap.foreground.clone(),
                                capture_window: snap.capture_window.clone(),
                                under_cursor: snap.under_cursor.clone(),
                                matched_windows: snap.matched_windows.clone(),
                                summary: build_event_summary(
                                    "auto_unlocked",
                                    snap.clip_rect,
                                    snap.suspect_process.as_deref(),
                                    snap.suspect_pid,
                                    None,
                                    still,
                                ),
                            };
                            let tick = {
                                let mut g = inner.state.lock();
                                if unlocked {
                                    g.total_unlocks = g.total_unlocks.saturating_add(1);
                                }
                                let final_snap = if unlocked {
                                    win_impl::capture_snapshot(false)
                                } else {
                                    snap
                                };
                                g.last_snapshot = final_snap.clone();
                                let stored = push_or_merge_event(&inner.store, &mut g, ev);
                                make_tick(&inner, &g, final_snap, Some(stored), true)
                            };
                            emit_tick(&inner, &tick);
                            if unlocked {
                                active = None;
                            }
                        } else {
                            // Mark checked so we don't re-enumerate every 150ms for whitelisted/fullscreen clips.
                            ep.unlocked_attempted = true;
                            ep.last_unlock_attempt = Some(now_inst);
                        }
                    }
                }
            }
        } else if let Some(ep) = active.take() {
            let dur_ms = now_inst.duration_since(ep.started_at).as_millis() as u64;
            let snap = win_impl::capture_snapshot(false);
            let tick = {
                let mut g = inner.state.lock();
                update_event_duration(&inner.store, &mut g, &ep.event_id, dur_ms);
                g.last_snapshot = snap.clone();
                make_tick(&inner, &g, snap, None, true)
            };
            emit_tick(&inner, &tick);
        }

        let mut g = inner.state.lock();
        if !inner.stop.load(Ordering::Acquire) && g.config.enabled {
            let _ = inner
                .cvar
                .wait_for(&mut g, Duration::from_millis(cfg.poll_interval_ms as u64));
        }
    }
}

#[cfg(windows)]
fn hotkey_loop(guard: Arc<CursorGuard>) {
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetMessageW, PeekMessageW, MSG, PM_NOREMOVE, WM_HOTKEY,
    };

    let inner = guard.inner.clone();
    loop {
        let (enabled, preset, target_gen) = {
            let mut g = inner.state.lock();
            loop {
                if inner.stop.load(Ordering::Acquire) {
                    return;
                }
                if g.config.hotkey_enabled {
                    break (
                        true,
                        g.config.hotkey_preset.clone(),
                        g.hotkey_target_gen,
                    );
                }
                g.hotkey_active = false;
                g.hotkey_error = None;
                g.hotkey_applied_gen = g.hotkey_target_gen;
                inner.hotkey_cvar.notify_all();
                inner.hotkey_cvar.wait(&mut g);
            }
        };
        if !enabled {
            continue;
        }

        // Ensure Win32 message queue exists before exposing our thread id.
        let mut init_msg = MSG::default();
        unsafe {
            let _ = PeekMessageW(&mut init_msg, None, 0, 0, PM_NOREMOVE);
        }
        let tid = unsafe { GetCurrentThreadId() };
        inner.hotkey_tid.store(tid, Ordering::Release);

        let (label, mods, vk) = hotkey_spec(&preset);
        let reg_res = unsafe { RegisterHotKey(None, HOTKEY_ID, HOT_KEY_MODIFIERS(mods), vk) };
        let registered = reg_res.is_ok();
        let err_msg = match reg_res {
            Ok(()) => None,
            Err(_) => Some(format!(
                "热键 {label} 已被其他程序占用，请切换另一组快捷键"
            )),
        };

        let should_reload_immediately = {
            let mut g = inner.state.lock();
            g.hotkey_active = registered;
            g.hotkey_error = err_msg;
            g.hotkey_applied_gen = target_gen;
            inner.hotkey_cvar.notify_all();
            // Re-check generation/enabled/stop AFTER publishing `hotkey_tid` so a concurrent
            // config change or stop() that ran before `hotkey_tid` became visible never stalls
            // `GetMessageW`.
            g.hotkey_target_gen != target_gen
                || !g.config.hotkey_enabled
                || inner.stop.load(Ordering::Acquire)
        };

        if registered {
            if !should_reload_immediately {
                let mut msg = MSG::default();
                loop {
                    if inner.stop.load(Ordering::Acquire) {
                        break;
                    }
                    let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
                    if ret.0 <= 0 {
                        break;
                    }
                    if msg.message == win_impl::WM_APP_RELOAD_HOTKEY {
                        break;
                    }
                    if msg.message == WM_HOTKEY && msg.wParam.0 as i32 == HOTKEY_ID {
                        let _ = guard.unlock_now("hotkey");
                    }
                }
            }
            unsafe {
                let _ = UnregisterHotKey(None, HOTKEY_ID);
            }
        } else {
            // Registration failed: park until user changes preset / toggles switch / exits.
            let mut g = inner.state.lock();
            while g.hotkey_target_gen == target_gen && !inner.stop.load(Ordering::Acquire) {
                inner.hotkey_cvar.wait(&mut g);
            }
        }

        inner.hotkey_tid.store(0, Ordering::Release);
        {
            let mut g = inner.state.lock();
            if inner.stop.load(Ordering::Acquire) || !g.config.hotkey_enabled {
                g.hotkey_active = false;
                if !g.config.hotkey_enabled {
                    g.hotkey_error = None;
                }
            }
        }
    }
}

#[cfg(not(windows))]
fn hotkey_loop(guard: Arc<CursorGuard>) {
    let inner = guard.inner.clone();
    let mut g = inner.state.lock();
    while !inner.stop.load(Ordering::Acquire) {
        g.hotkey_active = false;
        g.hotkey_applied_gen = g.hotkey_target_gen;
        inner.hotkey_cvar.notify_all();
        inner.hotkey_cvar.wait(&mut g);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_win(
        pid: u32,
        proc_name: &str,
        class_name: &str,
        r: ScreenRect,
        visible: bool,
        kind: &str,
        score: u32,
    ) -> CursorWindowMatch {
        CursorWindowMatch {
            hwnd: pid as i64 * 16,
            pid,
            process_name: proc_name.into(),
            exe_path: String::new(),
            class_name: class_name.into(),
            title: String::new(),
            visible,
            cloaked: false,
            is_child: false,
            window_rect: r,
            client_rect: Some(r),
            match_kind: kind.into(),
            score,
        }
    }

    #[test]
    fn rect_clip_detection_handles_multi_monitor_and_centered_720p() {
        let virt = ScreenRect::from_ltrb(-1920, -1080, 5760, 2160);
        assert!(!is_rect_clipped(virt, virt));
        // 1px tolerance should not report false clip
        assert!(!is_rect_clipped(
            ScreenRect::from_ltrb(-1919, -1079, 5759, 2159),
            virt
        ));
        // Centered 1280x720 on 4K primary work area
        let centered = ScreenRect::from_ltrb(1280, 684, 2560, 1404);
        assert!(is_rect_clipped(centered, virt));
        // Single monitor clip
        let primary = ScreenRect::from_ltrb(0, 0, 3840, 2160);
        assert!(is_rect_clipped(primary, virt));
        // 1x1 pointer lock clip
        let lock_1x1 = ScreenRect::from_ltrb(1920, 1080, 1921, 1081);
        assert!(is_rect_clipped(lock_1x1, virt));
        // Empty rect guard
        assert!(!is_rect_clipped(ScreenRect::default(), virt));
    }

    #[test]
    fn classify_window_match_ranks_client_and_outer_and_ignores_shell() {
        let clip = ScreenRect::from_ltrb(1280, 684, 2560, 1404);
        let shell = classify_window_match(
            clip,
            Some(clip),
            clip,
            true,
            false,
            "WorkerW",
            "explorer.exe",
        );
        assert!(shell.is_none());

        let exact_client = classify_window_match(
            ScreenRect::from_ltrb(1272, 650, 2568, 1412),
            Some(clip),
            clip,
            true,
            false,
            "Chrome_WidgetWin_1",
            "GameViewer.exe",
        );
        assert_eq!(exact_client, Some(("exact_client", 100)));

        let hidden_exact = classify_window_match(
            clip,
            None,
            clip,
            false,
            false,
            "HiddenProxy",
            "foo.exe",
        );
        assert_eq!(hidden_exact, Some(("exact_rect", 72)));

        let same_size = classify_window_match(
            ScreenRect::from_ltrb(100, 100, 1380, 820),
            None,
            clip,
            true,
            false,
            "AppWnd",
            "bar.exe",
        );
        assert_eq!(same_size, Some(("same_size", 58)));
    }

    #[test]
    fn pick_primary_suspect_prioritizes_exact_and_capture() {
        let clip = ScreenRect::from_ltrb(1280, 684, 2560, 1404);
        let fg = mk_win(100, "Antigravity.exe", "Chrome_WidgetWin_1", ScreenRect::from_ltrb(0, 0, 3840, 2088), true, "foreground", 0);
        let hit = mk_win(200, "GameViewer.exe", "GVWnd", clip, true, "exact_rect", 98);
        let (proc_n, pid, conf) = pick_primary_suspect(Some(&fg), None, None, &[hit]);
        assert_eq!(proc_n.as_deref(), Some("GameViewer.exe"));
        assert_eq!(pid, Some(200));
        assert_eq!(conf, "high");

        // Fallback to capture window when no exact match
        let cap = mk_win(300, "AirPane.exe", "AirWnd", ScreenRect::from_ltrb(0, 0, 400, 400), true, "capture", 0);
        let (proc_n2, pid2, conf2) = pick_primary_suspect(Some(&fg), Some(&cap), None, &[]);
        assert_eq!(proc_n2.as_deref(), Some("AirPane.exe"));
        assert_eq!(pid2, Some(300));
        assert_eq!(conf2, "medium");

        // Fallback to foreground at low confidence
        let (proc_n3, pid3, conf3) = pick_primary_suspect(Some(&fg), None, None, &[]);
        assert_eq!(proc_n3.as_deref(), Some("Antigravity.exe"));
        assert_eq!(pid3, Some(100));
        assert_eq!(conf3, "low");
    }

    #[test]
    fn fullscreen_detection_works_across_monitors() {
        let mons = vec![
            MonitorRectInfo {
                device_name: "DISPLAY1".into(),
                is_primary: true,
                monitor: ScreenRect::from_ltrb(0, 0, 3840, 2160),
                work: ScreenRect::from_ltrb(0, 0, 3840, 2088),
            },
            MonitorRectInfo {
                device_name: "DISPLAY2".into(),
                is_primary: false,
                monitor: ScreenRect::from_ltrb(3840, 0, 5760, 1080),
                work: ScreenRect::from_ltrb(3840, 0, 5760, 1032),
            },
        ];
        let fs_game = mk_win(1, "game.exe", "GameWnd", ScreenRect::from_ltrb(0, 0, 3840, 2160), true, "foreground", 0);
        assert!(is_fullscreen_on_any_monitor(&fs_game, &mons));

        let centered_720 = mk_win(2, "suspect.exe", "SubWnd", ScreenRect::from_ltrb(1280, 684, 2560, 1404), true, "foreground", 0);
        assert!(!is_fullscreen_on_any_monitor(&centered_720, &mons));
        assert!(is_full_monitor_rect(ScreenRect::from_ltrb(3840, 0, 5760, 1080), &mons));
    }

    #[test]
    fn sanitize_config_clamps_and_cleans_whitelist() {
        let raw = CursorGuardConfig {
            enabled: true,
            poll_interval_ms: 10,
            auto_unlock: true,
            auto_unlock_delay_ms: 99_999,
            ignore_fullscreen_foreground: false,
            hotkey_enabled: true,
            hotkey_preset: "invalid".into(),
            beep_on_unlock: true,
            whitelist: vec![
                "  Game.EXE ".into(),
                "game.exe".into(),
                "bad\\path.exe".into(),
                "".into(),
            ],
        };
        let clean = sanitize_config(raw);
        assert_eq!(clean.poll_interval_ms, 80);
        assert_eq!(clean.auto_unlock_delay_ms, 5_000);
        assert_eq!(clean.hotkey_preset, "ctrl_alt_shift_u");
        assert_eq!(clean.whitelist, vec!["game.exe".to_string()]);
    }

    #[test]
    fn mask_user_profile_path_strips_username() {
        assert_eq!(
            mask_user_profile_path(r"C:\Users\alice\AppData\Local\App\demo.exe"),
            r"%USERPROFILE%\AppData\Local\App\demo.exe"
        );
        assert_eq!(
            mask_user_profile_path(r"D:\Program Files\Tool\tool.exe"),
            r"D:\Program Files\Tool\tool.exe"
        );
        assert_eq!(mask_user_profile_path(r"C:\Users\bob"), r"%USERPROFILE%");
    }

    #[test]
    fn hotkey_spec_resolves_all_presets() {
        assert_eq!(hotkey_spec("ctrl_alt_shift_u").0, "Ctrl + Alt + Shift + U");
        assert_eq!(hotkey_spec("ctrl_alt_u").0, "Ctrl + Alt + U");
        assert_eq!(hotkey_spec("ctrl_alt_f12").0, "Ctrl + Alt + F12");
        assert_eq!(hotkey_spec("ctrl_alt_home").0, "Ctrl + Alt + Home");
        assert_eq!(hotkey_spec("unknown").0, "Ctrl + Alt + Shift + U");
    }
}
