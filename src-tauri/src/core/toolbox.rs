use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

use chrono::Utc;
use parking_lot::Mutex;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::ecoqos::ECOQOS_WHITELIST_KEY;
use crate::core::error::{AppError, AppResult};
use crate::core::store::Store;
use crate::core::types::{
    default_dashboard_section_order, ActionPreview, ActionSpec, AppSettings,
    ConfigImportSummary, DashboardLayoutConfig, DashboardWidgetItem, ElevatedCommand,
    ExeMetaPreview, ExternalToolEntry, FavoriteItem, FileLockHolder, FileLockReport, HistoryItem,
    ManagedWindowInfo, RiskLevel, SceneProfile, WindowManagerSnapshot,
};
use crate::core::win_util::{self, is_protected_process_name};

pub const EXTERNAL_TOOLS_KEY: &str = "external_tools";
pub const FAVORITES_KEY: &str = "favorite_tools";
pub const HISTORY_KEY: &str = "launch_history";
pub const DASHBOARD_LAYOUT_KEY: &str = "dashboard_widgets";

// ==================== File Locksmith (Win32 Restart Manager) ====================

fn collect_target_files(target: &Path, limit: usize) -> (bool, Vec<String>) {
    if target.is_file() {
        return (false, vec![target.to_string_lossy().into_owned()]);
    }
    let mut files = Vec::new();
    let mut stack = vec![(target.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if files.len() >= limit {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            if files.len() >= limit {
                break;
            }
            let p = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if (meta.file_attributes() & 0x0400) != 0 {
                    continue;
                }
            }
            if meta.is_dir() {
                if depth < 4 {
                    stack.push((p, depth + 1));
                }
            } else {
                files.push(p.to_string_lossy().into_owned());
            }
        }
    }
    (true, files)
}

pub fn find_file_locks(raw_path: &str) -> AppResult<FileLockReport> {
    let clean = raw_path.trim().trim_matches('"');
    if clean.is_empty() {
        return Err(AppError::InvalidInput("请先选择或输入要检查的文件或文件夹路径".into()));
    }
    let expanded = win_util::expand_env_vars(clean);
    let path = Path::new(&expanded);
    if !path.exists() {
        return Err(AppError::InvalidInput(format!("路径不存在: {expanded}")));
    }

    let (is_dir, files) = collect_target_files(path, 256);
    if files.is_empty() {
        return Ok(FileLockReport {
            target_path: expanded,
            is_dir,
            scanned_files: 0,
            holders: Vec::new(),
            note: Some("该文件夹为空或无可读常规文件。若仍无法删除，可能是资源管理器/终端当前工作目录停留在此文件夹。".into()),
        });
    }

    #[cfg(windows)]
    {
        use windows::core::{PCWSTR, PWSTR};
        use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
        use windows::Win32::System::RestartManager::{
            RmConsole, RmCritical, RmEndSession, RmExplorer, RmGetList, RmMainWindow,
            RmOtherWindow, RmRegisterResources, RmService, RmStartSession,
            CCH_RM_SESSION_KEY, RM_PROCESS_INFO,
        };

        let mut session_handle = 0u32;
        let mut session_key = [0u16; (CCH_RM_SESSION_KEY as usize) + 1];
        let start_err = unsafe {
            RmStartSession(
                &mut session_handle,
                0,
                PWSTR(session_key.as_mut_ptr()),
            )
        };
        if start_err != ERROR_SUCCESS {
            return Err(AppError::System(format!(
                "启动 Restart Manager 会话失败: {start_err:?}"
            )));
        }

        struct RmGuard(u32);
        impl Drop for RmGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = RmEndSession(self.0);
                }
            }
        }
        let _guard = RmGuard(session_handle);

        let wide_paths: Vec<Vec<u16>> = files.iter().map(|f| win_util::to_wide(f)).collect();
        let ptrs: Vec<PCWSTR> = wide_paths.iter().map(|w| PCWSTR(w.as_ptr())).collect();
        let reg_err = unsafe {
            RmRegisterResources(session_handle, Some(&ptrs), None, None)
        };
        if reg_err != ERROR_SUCCESS {
            return Err(AppError::System(format!(
                "注册检查路径失败: {reg_err:?}"
            )));
        }

        let mut needed = 0u32;
        let mut count = 0u32;
        let mut reboot_reasons = 0u32;
        let first = unsafe {
            RmGetList(
                session_handle,
                &mut needed,
                &mut count,
                None,
                &mut reboot_reasons,
            )
        };

        let mut raw_infos: Vec<RM_PROCESS_INFO> = Vec::new();
        if first == ERROR_MORE_DATA && needed > 0 {
            for _ in 0..3 {
                let cap = (needed as usize).saturating_add(16);
                let mut buf: Vec<RM_PROCESS_INFO> = vec![unsafe { std::mem::zeroed() }; cap];
                count = cap as u32;
                let err = unsafe {
                    RmGetList(
                        session_handle,
                        &mut needed,
                        &mut count,
                        Some(buf.as_mut_ptr()),
                        &mut reboot_reasons,
                    )
                };
                if err == ERROR_SUCCESS {
                    buf.truncate(count as usize);
                    raw_infos = buf;
                    break;
                } else if err == ERROR_MORE_DATA && needed > 0 {
                    continue;
                } else {
                    return Err(AppError::System(format!(
                        "获取文件占用进程列表失败: {err:?}"
                    )));
                }
            }
        } else if first != ERROR_SUCCESS {
            return Err(AppError::System(format!(
                "查询文件占用状态失败: {first:?}"
            )));
        }

        let proc_map: HashMap<u32, win_util::ProcessBasicInfo> = win_util::list_processes_basic(false)
            .into_iter()
            .map(|p| (p.pid, p))
            .collect();

        let mut seen_pids = std::collections::HashSet::new();
        let mut holders = Vec::new();
        for info in raw_infos {
            let pid = info.Process.dwProcessId;
            if pid == 0 || !seen_pids.insert(pid) {
                continue;
            }
            let app_end = info
                .strAppName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(info.strAppName.len());
            let app_name = String::from_utf16_lossy(&info.strAppName[..app_end]).trim().to_string();

            let svc_end = info
                .strServiceShortName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(info.strServiceShortName.len());
            let svc_raw = String::from_utf16_lossy(&info.strServiceShortName[..svc_end]).trim().to_string();
            let service_name = if svc_raw.is_empty() { None } else { Some(svc_raw) };

            let pinfo = proc_map.get(&pid);
            let process_name = pinfo
                .map(|p| p.name.clone())
                .unwrap_or_else(|| if app_name.is_empty() { format!("PID {pid}") } else { app_name.clone() });
            let working_set_bytes = pinfo.map(|p| p.working_set_bytes).unwrap_or(0);
            let exe_path = win_util::query_process_exe_path(pid);

            let app_type = match info.ApplicationType {
                t if t == RmMainWindow => "主窗口应用",
                t if t == RmOtherWindow => "窗口应用",
                t if t == RmService => "系统服务",
                t if t == RmExplorer => "资源管理器",
                t if t == RmConsole => "命令行程序",
                t if t == RmCritical => "关键系统进程",
                _ => "其他进程",
            }
            .to_string();

            let is_protected = info.ApplicationType == RmCritical
                || info.ApplicationType == RmService
                || is_protected_process_name(&process_name)
                || pid <= 4
                || pid == std::process::id();

            holders.push(FileLockHolder {
                pid,
                process_name,
                app_name: if app_name.is_empty() {
                    "未知程序".into()
                } else {
                    app_name
                },
                service_name,
                app_type,
                exe_path,
                working_set_bytes,
                restartable: info.bRestartable.as_bool(),
                is_protected,
            });
        }

        let note = if is_dir && files.len() >= 256 {
            Some("文件夹内文件较多，已优先扫描前 256 个文件（如需精确定位，可直接选择报错的那个具体文件）。".into())
        } else if holders.is_empty() {
            Some("当前未检测到常规文件句柄占用。若由管理员/内核驱动占用，可先点击右上角解锁管理员权限后重试，或关闭停留在当前目录的终端/窗口。".into())
        } else {
            None
        };

        Ok(FileLockReport {
            target_path: expanded,
            is_dir,
            scanned_files: files.len(),
            holders,
            note,
        })
    }
    #[cfg(not(windows))]
    {
        Ok(FileLockReport {
            target_path: expanded,
            is_dir,
            scanned_files: files.len(),
            holders: Vec::new(),
            note: None,
        })
    }
}

fn resolve_live_process_name(pid: u32) -> Option<String> {
    if let Some(path) = win_util::query_process_exe_path(pid) {
        if let Some(name) = Path::new(&path).file_name().and_then(|s| s.to_str()) {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    win_util::list_processes_basic(false)
        .into_iter()
        .find(|p| p.pid == pid)
        .map(|p| p.name)
}

fn verify_kill_target(pid: u32, input: &Value) -> AppResult<(String, Option<u64>)> {
    if pid <= 4 || pid == std::process::id() {
        return Err(AppError::InvalidInput(format!(
            "受保护的系统核心或本程序自身进程 (PID {pid}) 禁止终止"
        )));
    }
    // Reject Windows services reported by Restart Manager — direct TerminateProcess risks state corruption.
    let caller_app_type = input.get("appType").and_then(Value::as_str).unwrap_or("");
    let caller_service = input
        .get("serviceName")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if caller_app_type == "系统服务"
        || caller_app_type.eq_ignore_ascii_case("RmService")
        || caller_service.is_some()
    {
        let svc_hint = caller_service.unwrap_or("对应服务");
        return Err(AppError::InvalidInput(format!(
            "PID {pid} 属于 Windows 系统服务（{svc_hint}），禁止直接强杀，请前往「服务管理」安全停止该服务"
        )));
    }

    // Always resolve the LIVE process image name & creation timestamp from the OS
    // (never trust caller-supplied `processName` for safety checks).
    let live_name = resolve_live_process_name(pid)
        .ok_or_else(|| AppError::NotFound(format!("进程 PID {pid} 已退出或无法识别")))?;
    let live_ct = win_util::process_create_time(pid);

    if let Some(expected_ct) = input.get("createTime").and_then(Value::as_u64) {
        if live_ct != Some(expected_ct) {
            return Err(AppError::InvalidInput(format!(
                "目标进程 PID {pid} 已退出或 PID 已被新进程复用，请重新扫描占用列表"
            )));
        }
    }

    if live_name.eq_ignore_ascii_case("explorer.exe") {
        return Err(AppError::InvalidInput(
            "禁止直接强杀 explorer.exe（请使用「重启资源管理器」功能安全释放目录/文件占用）"
                .into(),
        ));
    }
    if is_protected_process_name(&live_name) {
        return Err(AppError::InvalidInput(format!(
            "受保护的系统关键进程 {live_name} (PID {pid}) 禁止终止"
        )));
    }
    Ok((live_name, live_ct))
}

fn try_terminate_user_pid(pid: u32, expected_ct: Option<u64>) -> AppResult<()> {
    if let Some(ct) = expected_ct {
        if win_util::process_create_time(pid) != Some(ct) {
            return Err(AppError::InvalidInput(format!(
                "目标进程 PID {pid} 已变更或退出，已取消终止"
            )));
        }
    }
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
        let handle = unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) }.map_err(|e| {
            let code = e.code().0 as u32 & 0xFFFF;
            if code == 5 {
                AppError::ElevationRequired(format!("结束进程 PID {pid} 需要管理员权限"))
            } else {
                AppError::System(format!("无法打开进程 PID {pid}: {e}"))
            }
        })?;
        let res = unsafe { TerminateProcess(handle, 1) };
        unsafe {
            let _ = CloseHandle(handle);
        }
        res.map_err(|e| AppError::System(format!("结束进程失败: {e}")))
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        Err(AppError::System("仅支持 Windows".into()))
    }
}

pub struct FileLockKillAction;

impl ActionHandler for FileLockKillAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "toolbox.file_lock.kill".into(),
            module: "toolbox".into(),
            title: "结束占用文件的进程".into(),
            description: "终止锁定目标文件或文件夹的非受保护进程以解除占用".into(),
            risk: RiskLevel::High,
            requires_elevation: false,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let pid = input
            .get("pid")
            .and_then(Value::as_u64)
            .ok_or_else(|| AppError::InvalidInput("缺少 pid".into()))? as u32;
        let (live_name, live_ct) = verify_kill_target(pid, input)?;
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("结束占用进程 {live_name} (PID {pid})"),
            requires_elevation: false,
            risk: RiskLevel::High,
            before: json!({ "pid": pid, "processName": live_name, "createTime": live_ct }),
            after: json!({ "terminated": true }),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let pid = input
            .get("pid")
            .and_then(Value::as_u64)
            .ok_or_else(|| AppError::InvalidInput("缺少 pid".into()))? as u32;
        let (live_name, live_ct) = verify_kill_target(pid, input)?;
        let used_elev = match try_terminate_user_pid(pid, live_ct) {
            Ok(()) => false,
            Err(AppError::ElevationRequired(_)) => {
                // Re-verify process identity immediately before crossing elevation boundary.
                let (_, recheck_ct) = verify_kill_target(pid, input)?;
                if live_ct.is_some() && recheck_ct != live_ct {
                    return Err(AppError::InvalidInput(format!(
                        "目标进程 PID {pid} 在提权前已变化，已取消终止"
                    )));
                }
                ctx.elevated.execute(ElevatedCommand::KillProcess { pid })?;
                true
            }
            Err(e) => return Err(e),
        };
        Ok((
            format!("已结束进程 {live_name} (PID {pid})，现在可重新尝试删除/移动文件"),
            json!({ "pid": pid, "processName": live_name, "terminated": true }),
            used_elev,
        ))
    }
}

// ==================== Window Manager (Pure Win32) ====================

const PROTECTED_WINDOW_CLASSES: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "NotifyIconOverflowWindow",
    "TaskListThumbnailWnd",
];

pub(crate) fn is_protected_window_class(class_name: &str) -> bool {
    let trimmed = class_name.trim();
    PROTECTED_WINDOW_CLASSES
        .iter()
        .any(|c| c.eq_ignore_ascii_case(trimmed))
}

#[derive(Debug, Clone)]
struct SavedWindowStyle {
    style: isize,
    ex_style: isize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

#[derive(Debug, Clone)]
struct SavedClickThrough {
    had_layered: bool,
    alpha: u8,
    color_key: u32,
    flags: u32,
}

#[derive(Default)]
struct WindowTracker {
    hidden_by_us: std::collections::HashSet<isize>,
    borderless_saved: HashMap<isize, SavedWindowStyle>,
    click_through_saved: HashMap<isize, SavedClickThrough>,
}

static WIN_TRACKER: OnceLock<Mutex<WindowTracker>> = OnceLock::new();

fn tracker() -> &'static Mutex<WindowTracker> {
    WIN_TRACKER.get_or_init(|| Mutex::new(WindowTracker::default()))
}

#[cfg(windows)]
fn set_window_long_checked(
    hwnd: windows::Win32::Foundation::HWND,
    index: windows::Win32::UI::WindowsAndMessaging::WINDOW_LONG_PTR_INDEX,
    new_long: isize,
) -> AppResult<isize> {
    use windows::Win32::Foundation::{
        GetLastError, SetLastError, ERROR_ACCESS_DENIED, ERROR_SUCCESS,
    };
    use windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW;

    unsafe {
        SetLastError(ERROR_SUCCESS);
        let prev = SetWindowLongPtrW(hwnd, index, new_long);
        if prev == 0 {
            let err = GetLastError();
            if err != ERROR_SUCCESS {
                if err == ERROR_ACCESS_DENIED {
                    return Err(AppError::ElevationRequired(
                        "修改该窗口样式被系统拒绝（目标窗口可能运行在管理员权限下）".into(),
                    ));
                }
                return Err(AppError::System(format!("修改窗口样式失败: {err:?}")));
            }
        }
        Ok(prev)
    }
}

#[cfg(windows)]
fn window_monitor_rects(
    hwnd: windows::Win32::Foundation::HWND,
) -> Option<(windows::Win32::Foundation::RECT, windows::Win32::Foundation::RECT)> {
    use std::mem::size_of;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if hmon.is_invalid() {
        return None;
    }
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(hmon, &mut mi).as_bool() } {
        Some((mi.rcMonitor, mi.rcWork))
    } else {
        None
    }
}

#[cfg(windows)]
fn validate_target_window(hwnd: windows::Win32::Foundation::HWND) -> AppResult<()> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetWindowThreadProcessId, IsWindow,
    };
    if !unsafe { IsWindow(hwnd).as_bool() } {
        return Err(AppError::InvalidInput("该窗口已关闭或不存在，请刷新列表".into()));
    }
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 || pid == std::process::id() {
        return Err(AppError::InvalidInput("禁止对 WinDeck 自身窗口执行此操作".into()));
    }
    let mut cbuf = [0u16; 128];
    let clen = unsafe { GetClassNameW(hwnd, &mut cbuf) };
    if clen > 0 {
        let class_name = String::from_utf16_lossy(&cbuf[..clen as usize]);
        if is_protected_window_class(&class_name) {
            return Err(AppError::InvalidInput(format!(
                "受保护的系统外壳窗口 ({class_name}) 禁止修改"
            )));
        }
    }
    Ok(())
}

/// Restores every window modified by WinDeck (hidden, click-through, and borderless fullscreen).
/// Intended to be invoked during graceful application exit so no managed windows are left stranded.
pub fn has_managed_windows() -> bool {
    let t=tracker().lock();
    !(t.hidden_by_us.is_empty() && t.borderless_saved.is_empty() && t.click_through_saved.is_empty())
}

pub fn restore_all_managed_windows() -> usize {
    let (hidden, borderless, click_through) = {
        let mut tr = tracker().lock();
        let h: Vec<isize> = tr.hidden_by_us.drain().collect();
        let b: Vec<(isize, SavedWindowStyle)> = tr.borderless_saved.drain().collect();
        let c: Vec<(isize, SavedClickThrough)> = tr.click_through_saved.drain().collect();
        (h, b, c)
    };

    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use windows::Win32::Foundation::{COLORREF, HWND};
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowLongPtrW, IsWindow, SetLayeredWindowAttributes, SetWindowLongPtrW,
            SetWindowPos, ShowWindow, GWL_EXSTYLE, GWL_STYLE, LAYERED_WINDOW_ATTRIBUTES_FLAGS,
            SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_SHOW,
            WS_EX_LAYERED, WS_EX_TRANSPARENT,
        };

        let mut restored_hwnds = std::collections::HashSet::new();

        for (h_val, s) in borderless {
            let hwnd = HWND(h_val as *mut c_void);
            if unsafe { IsWindow(hwnd).as_bool() } {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWL_STYLE, s.style);
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, s.ex_style);
                    let _ = SetWindowPos(
                        hwnd,
                        HWND::default(),
                        s.x,
                        s.y,
                        s.w,
                        s.h,
                        SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE,
                    );
                }
                restored_hwnds.insert(h_val);
            }
        }

        for (h_val, s) in click_through {
            let hwnd = HWND(h_val as *mut c_void);
            if unsafe { IsWindow(hwnd).as_bool() } {
                let cur_ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
                let mut next_ex = cur_ex & !WS_EX_TRANSPARENT.0;
                if !s.had_layered {
                    next_ex &= !WS_EX_LAYERED.0;
                }
                unsafe {
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_ex as isize);
                    if s.had_layered && s.flags != 0 {
                        let _ = SetLayeredWindowAttributes(
                            hwnd,
                            COLORREF(s.color_key),
                            s.alpha,
                            LAYERED_WINDOW_ATTRIBUTES_FLAGS(s.flags),
                        );
                    }
                    let _ = SetWindowPos(
                        hwnd,
                        HWND::default(),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE,
                    );
                }
                restored_hwnds.insert(h_val);
            }
        }

        for h_val in hidden {
            let hwnd = HWND(h_val as *mut c_void);
            if unsafe { IsWindow(hwnd).as_bool() } {
                let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
                restored_hwnds.insert(h_val);
            }
        }

        restored_hwnds.len()
    }
    #[cfg(not(windows))]
    {
        let _ = (hidden, borderless, click_through);
        0
    }
}

pub fn list_windows() -> AppResult<WindowManagerSnapshot> {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
        use windows::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetClassNameW, GetLayeredWindowAttributes, GetSystemMetrics,
            GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
            GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, IsZoomed,
            GWL_EXSTYLE, LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, SM_CXSCREEN, SM_CYSCREEN,
            WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
        };

        let screen_width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let screen_height = unsafe { GetSystemMetrics(SM_CYSCREEN) };

        let proc_names: HashMap<u32, String> = win_util::list_processes_basic(false)
            .into_iter()
            .map(|p| (p.pid, p.name))
            .collect();

        // Prune dead HWNDs from tracker first
        {
            let mut tr = tracker().lock();
            tr.hidden_by_us
                .retain(|&h| unsafe { IsWindow(HWND(h as *mut c_void)).as_bool() });
            tr.borderless_saved
                .retain(|&h, _| unsafe { IsWindow(HWND(h as *mut c_void)).as_bool() });
            tr.click_through_saved
                .retain(|&h, _| unsafe { IsWindow(HWND(h as *mut c_void)).as_bool() });
        }

        let (hidden_set, borderless_keys) = {
            let tr = tracker().lock();
            (
                tr.hidden_by_us.clone(),
                tr.borderless_saved
                    .keys()
                    .copied()
                    .collect::<std::collections::HashSet<isize>>(),
            )
        };

        struct EnumCtx {
            hwnds: Vec<HWND>,
        }
        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut EnumCtx);
            ctx.hwnds.push(hwnd);
            BOOL(1)
        }

        let mut ectx = EnumCtx { hwnds: Vec::new() };
        unsafe {
            let _ = EnumWindows(Some(enum_proc), LPARAM((&mut ectx as *mut EnumCtx) as isize));
        }

        let mut windows = Vec::new();
        for hwnd in ectx.hwnds {
            let h_val = hwnd.0 as isize;
            let visible = unsafe { IsWindowVisible(hwnd).as_bool() };
            let hidden_by_us = hidden_set.contains(&h_val);
            if !visible && !hidden_by_us {
                continue;
            }
            let title_len = unsafe { GetWindowTextLengthW(hwnd) };
            if title_len <= 0 {
                continue;
            }
            let mut tbuf = vec![0u16; (title_len as usize) + 1];
            let got = unsafe { GetWindowTextW(hwnd, &mut tbuf) };
            let title = String::from_utf16_lossy(&tbuf[..got as usize]).trim().to_string();
            if title.is_empty() || title == "Program Manager" || title == "Windows Input Experience"
            {
                continue;
            }

            let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
            if (ex & WS_EX_TOOLWINDOW.0) != 0 && !hidden_by_us {
                continue;
            }

            let mut cbuf = [0u16; 128];
            let clen = unsafe { GetClassNameW(hwnd, &mut cbuf) };
            let class_name = String::from_utf16_lossy(&cbuf[..clen as usize]);
            if is_protected_window_class(&class_name) {
                continue;
            }

            let mut rect = RECT::default();
            let _ = unsafe { GetWindowRect(hwnd, &mut rect) };
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            let minimized = unsafe { IsIconic(hwnd).as_bool() };
            if !minimized && !hidden_by_us && (width < 80 || height < 40) {
                continue;
            }

            let mut pid = 0u32;
            unsafe {
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
            }
            let process_name = proc_names
                .get(&pid)
                .cloned()
                .unwrap_or_else(|| format!("PID {pid}"));

            let mut opacity_pct = 100u8;
            if (ex & WS_EX_LAYERED.0) != 0 {
                let mut alpha = 255u8;
                let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
                if unsafe { GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)) }
                    .is_ok()
                    && (flags.0 & LWA_ALPHA.0) != 0
                {
                    opacity_pct = ((alpha as u32 * 100 + 127) / 255).clamp(10, 100) as u8;
                }
            }

            windows.push(ManagedWindowInfo {
                hwnd: h_val,
                title,
                class_name,
                pid,
                process_name,
                visible,
                hidden_by_us,
                minimized,
                maximized: unsafe { IsZoomed(hwnd).as_bool() },
                topmost: (ex & WS_EX_TOPMOST.0) != 0,
                click_through: (ex & WS_EX_TRANSPARENT.0) != 0 && (ex & WS_EX_LAYERED.0) != 0,
                borderless: borderless_keys.contains(&h_val),
                opacity_pct,
                x: rect.left,
                y: rect.top,
                width,
                height,
            });
        }

        windows.sort_by(|a, b| {
            b.hidden_by_us
                .cmp(&a.hidden_by_us)
                .then_with(|| b.topmost.cmp(&a.topmost))
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });

        Ok(WindowManagerSnapshot {
            hidden_by_us_count: hidden_set.len(),
            windows,
            screen_width,
            screen_height,
        })
    }
    #[cfg(not(windows))]
    Ok(WindowManagerSnapshot {
        windows: Vec::new(),
        screen_width: 1920,
        screen_height: 1080,
        hidden_by_us_count: 0,
    })
}

pub fn control_window(input: &Value) -> AppResult<String> {
    let hwnd_val = input
        .get("hwnd")
        .and_then(Value::as_i64)
        .ok_or_else(|| AppError::InvalidInput("缺少窗口句柄 hwnd".into()))? as isize;
    let op = input
        .get("op")
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::InvalidInput("缺少窗口操作 op".into()))?;

    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use windows::Win32::Foundation::{COLORREF, HWND, RECT};
        use windows::Win32::UI::WindowsAndMessaging::{
            GetLayeredWindowAttributes, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect,
            IsWindow, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowPos, ShowWindow,
            GWL_EXSTYLE, GWL_STYLE, HWND_NOTOPMOST, HWND_TOPMOST, LAYERED_WINDOW_ATTRIBUTES_FLAGS,
            LWA_ALPHA, SM_CXSCREEN, SM_CYSCREEN, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
            SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_RESTORE, SW_SHOW, WS_BORDER, WS_CAPTION,
            WS_DLGFRAME, WS_EX_LAYERED, WS_EX_TRANSPARENT, WS_THICKFRAME,
        };

        let hwnd = HWND(hwnd_val as *mut c_void);
        if !unsafe { IsWindow(hwnd).as_bool() } {
            let mut tr = tracker().lock();
            tr.hidden_by_us.remove(&hwnd_val);
            tr.borderless_saved.remove(&hwnd_val);
            tr.click_through_saved.remove(&hwnd_val);
            return Err(AppError::InvalidInput("该窗口已关闭或不存在，请刷新列表".into()));
        }
        validate_target_window(hwnd)?;

        match op {
            "topmost" => {
                let enabled = input.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                let insert_after = if enabled { HWND_TOPMOST } else { HWND_NOTOPMOST };
                unsafe {
                    SetWindowPos(hwnd, insert_after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)
                }
                .map_err(|e| AppError::System(format!("设置窗口置顶失败（若为管理员窗口需提权）: {e}")))?;
                Ok(if enabled { "已将窗口置顶" } else { "已取消窗口置顶" }.into())
            }
            "opacity" => {
                let pct = input
                    .get("opacityPct")
                    .and_then(Value::as_u64)
                    .unwrap_or(100)
                    .clamp(25, 100) as u8;
                let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
                let alpha = ((pct as u32 * 255 + 50) / 100).min(255) as u8;
                set_window_long_checked(hwnd, GWL_EXSTYLE, (ex | WS_EX_LAYERED.0) as isize)?;
                unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA) }
                    .map_err(|e| AppError::System(format!("调整透明度失败: {e}")))?;
                Ok(format!("已将窗口不透明度设为 {pct}%"))
            }
            "click_through" => {
                let enabled = input.get("enabled").and_then(Value::as_bool).unwrap_or(false);
                let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
                if enabled {
                    let had_layered = (ex & WS_EX_LAYERED.0) != 0;
                    let mut orig_cr = COLORREF(0);
                    let mut orig_alpha = 255u8;
                    let mut orig_flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
                    if had_layered {
                        let _ = unsafe {
                            GetLayeredWindowAttributes(
                                hwnd,
                                Some(&mut orig_cr),
                                Some(&mut orig_alpha),
                                Some(&mut orig_flags),
                            )
                        };
                    }
                    let next = (ex | WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize;
                    set_window_long_checked(hwnd, GWL_EXSTYLE, next)?;
                    if !had_layered {
                        if let Err(e) =
                            unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 220, LWA_ALPHA) }
                        {
                            // Roll back ex_style on failure
                            let _ = set_window_long_checked(hwnd, GWL_EXSTYLE, ex as isize);
                            return Err(AppError::System(format!("开启鼠标穿透失败: {e}")));
                        }
                    }
                    tracker().lock().click_through_saved.entry(hwnd_val).or_insert(
                        SavedClickThrough {
                            had_layered,
                            alpha: orig_alpha,
                            color_key: orig_cr.0,
                            flags: orig_flags.0,
                        },
                    );
                    unsafe {
                        let _ = SetWindowPos(
                            hwnd,
                            HWND::default(),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE,
                        );
                    }
                    Ok("已开启鼠标穿透（可随时在本页点击关闭恢复交互）".into())
                } else {
                    let saved = tracker().lock().click_through_saved.remove(&hwnd_val);
                    let mut next = ex & !WS_EX_TRANSPARENT.0;
                    if let Some(ref s) = saved {
                        if !s.had_layered {
                            next &= !WS_EX_LAYERED.0;
                        }
                    }
                    set_window_long_checked(hwnd, GWL_EXSTYLE, next as isize)?;
                    if let Some(s) = saved {
                        if s.had_layered && s.flags != 0 {
                            let _ = unsafe {
                                SetLayeredWindowAttributes(
                                    hwnd,
                                    COLORREF(s.color_key),
                                    s.alpha,
                                    LAYERED_WINDOW_ATTRIBUTES_FLAGS(s.flags),
                                )
                            };
                        }
                    }
                    unsafe {
                        let _ = SetWindowPos(
                            hwnd,
                            HWND::default(),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE,
                        );
                    }
                    Ok("已关闭鼠标穿透".into())
                }
            }
            "center" => {
                let _ = unsafe { ShowWindow(hwnd, SW_RESTORE) };
                let mut rect = RECT::default();
                let _ = unsafe { GetWindowRect(hwnd, &mut rect) };
                let w = (rect.right - rect.left).max(200);
                let h = (rect.bottom - rect.top).max(150);
                let (x, y) = if let Some((_, work)) = window_monitor_rects(hwnd) {
                    let mw = work.right - work.left;
                    let mh = work.bottom - work.top;
                    (
                        work.left + ((mw - w) / 2).max(0),
                        work.top + ((mh - h) / 2).max(0),
                    )
                } else {
                    let sw = unsafe { GetSystemMetrics(SM_CXSCREEN) };
                    let sh = unsafe { GetSystemMetrics(SM_CYSCREEN) };
                    (((sw - w) / 2).max(0), ((sh - h) / 2).max(0))
                };
                unsafe { SetWindowPos(hwnd, HWND::default(), x, y, w, h, SWP_NOZORDER) }
                    .map_err(|e| AppError::System(format!("居中窗口失败: {e}")))?;
                Ok("已将窗口居中显示".into())
            }
            "resize" => {
                let w = input
                    .get("width")
                    .and_then(Value::as_i64)
                    .unwrap_or(1280)
                    .clamp(320, 7680) as i32;
                let h = input
                    .get("height")
                    .and_then(Value::as_i64)
                    .unwrap_or(720)
                    .clamp(240, 4320) as i32;
                let _ = unsafe { ShowWindow(hwnd, SW_RESTORE) };
                let (x, y) = if let Some((_, work)) = window_monitor_rects(hwnd) {
                    let mw = work.right - work.left;
                    let mh = work.bottom - work.top;
                    (
                        work.left + ((mw - w) / 2).max(0),
                        work.top + ((mh - h) / 2).max(0),
                    )
                } else {
                    let sw = unsafe { GetSystemMetrics(SM_CXSCREEN) };
                    let sh = unsafe { GetSystemMetrics(SM_CYSCREEN) };
                    (((sw - w) / 2).max(0), ((sh - h) / 2).max(0))
                };
                unsafe { SetWindowPos(hwnd, HWND::default(), x, y, w, h, SWP_NOZORDER) }
                    .map_err(|e| AppError::System(format!("调整窗口尺寸失败: {e}")))?;
                Ok(format!("已调整窗口尺寸为 {w}×{h} 并居中"))
            }
            "borderless" => {
                let enabled = input.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                if enabled {
                    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
                    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
                    let mut rect = RECT::default();
                    let _ = unsafe { GetWindowRect(hwnd, &mut rect) };
                    let mask = (WS_CAPTION.0 | WS_THICKFRAME.0 | WS_BORDER.0 | WS_DLGFRAME.0) as isize;
                    set_window_long_checked(hwnd, GWL_STYLE, style & !mask)?;
                    let (mx, my, mw, mh) = if let Some((mon, _)) = window_monitor_rects(hwnd) {
                        (mon.left, mon.top, mon.right - mon.left, mon.bottom - mon.top)
                    } else {
                        (
                            0,
                            0,
                            unsafe { GetSystemMetrics(SM_CXSCREEN) },
                            unsafe { GetSystemMetrics(SM_CYSCREEN) },
                        )
                    };
                    if let Err(e) = unsafe {
                        SetWindowPos(
                            hwnd,
                            HWND::default(),
                            mx,
                            my,
                            mw,
                            mh,
                            SWP_NOZORDER | SWP_FRAMECHANGED,
                        )
                    } {
                        let _ = set_window_long_checked(hwnd, GWL_STYLE, style);
                        return Err(AppError::System(format!("切换无边框全屏失败: {e}")));
                    }
                    tracker().lock().borderless_saved.entry(hwnd_val).or_insert(
                        SavedWindowStyle {
                            style,
                            ex_style,
                            x: rect.left,
                            y: rect.top,
                            w: (rect.right - rect.left).max(400),
                            h: (rect.bottom - rect.top).max(300),
                        },
                    );
                    Ok("已切换为无边框全屏（可随时一键还原）".into())
                } else {
                    let saved = tracker().lock().borderless_saved.remove(&hwnd_val);
                    if let Some(s) = saved {
                        set_window_long_checked(hwnd, GWL_STYLE, s.style)?;
                        set_window_long_checked(hwnd, GWL_EXSTYLE, s.ex_style)?;
                        unsafe {
                            let _ = SetWindowPos(
                                hwnd,
                                HWND::default(),
                                s.x,
                                s.y,
                                s.w,
                                s.h,
                                SWP_NOZORDER | SWP_FRAMECHANGED,
                            );
                        }
                        Ok("已还原窗口边框与尺寸".into())
                    } else {
                        Ok("该窗口未记录无边框前状态".into())
                    }
                }
            }
            "hide" => {
                let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
                tracker().lock().hidden_by_us.insert(hwnd_val);
                Ok("已隐藏窗口（可在本页顶部随时恢复显示）".into())
            }
            "show" | "activate" => {
                let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
                let _ = unsafe { ShowWindow(hwnd, SW_RESTORE) };
                let _ = unsafe { SetForegroundWindow(hwnd) };
                tracker().lock().hidden_by_us.remove(&hwnd_val);
                Ok("已恢复并切到该窗口".into())
            }
            _ => Err(AppError::InvalidInput(format!("不支持的窗口操作: {op}"))),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd_val, op);
        Err(AppError::System("仅支持 Windows".into()))
    }
}

pub struct WindowControlAction;

impl ActionHandler for WindowControlAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "toolbox.window.control".into(),
            module: "toolbox".into(),
            title: "调整窗口状态".into(),
            description: "设置窗口置顶、透明度、尺寸居中、无边框全屏、鼠标穿透或隐藏/恢复".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let op = input.get("op").and_then(Value::as_str).unwrap_or("control");
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("执行窗口操作: {op}"),
            requires_elevation: false,
            risk: RiskLevel::Safe,
            before: json!({}),
            after: input.clone(),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let msg = control_window(input)?;
        Ok((msg, input.clone(), false))
    }
}

// ==================== External Green Tools Launcher ====================

pub fn list_external_tools(store: &Store) -> Vec<ExternalToolEntry> {
    let mut list: Vec<ExternalToolEntry> = store
        .get_kv(EXTERNAL_TOOLS_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    for t in &mut list {
        let exp = win_util::expand_env_vars(&t.exe_path);
        t.exists = Path::new(&exp).is_file();
    }
    list
}

pub fn inspect_exe_meta(path: &str) -> ExeMetaPreview {
    let clean = path.trim().trim_matches('"');
    let expanded = win_util::expand_env_vars(clean);
    let p = Path::new(&expanded);
    let exists = p.is_file();
    let stem = p
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("外部工具")
        .to_string();
    let info = if exists {
        win_util::read_exe_version_info(&expanded)
    } else {
        win_util::ExeVersionInfo::default()
    };
    let suggested_name = info
        .product_name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(stem);
    let description = info
        .file_description
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "用户自定义收录的便携/绿色工具".into());
    ExeMetaPreview {
        path: expanded,
        suggested_name,
        description,
        publisher: info.company_name.filter(|s| !s.trim().is_empty()),
        exists,
    }
}

pub struct ExtToolSaveAction;

impl ActionHandler for ExtToolSaveAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "toolbox.ext_tool.save".into(),
            module: "toolbox".into(),
            title: "保存外部绿色工具".into(),
            description: "将本机已有的绿色工具/常用软件收录进统一工具箱，支持全局搜索和一键启动".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({ "tools": list_external_tools(ctx.store) }))
    }

    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let name = input
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::InvalidInput("请输入工具名称".into()))?;
        let exe_path = input
            .get("exePath")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::InvalidInput("请选择或输入程序路径".into()))?;
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("收录外部工具「{name}」"),
            requires_elevation: false,
            risk: RiskLevel::Safe,
            before: json!({ "tools": list_external_tools(ctx.store) }),
            after: json!({ "name": name, "exePath": exe_path }),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let name = input
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::InvalidInput("请输入工具名称".into()))?
            .to_string();
        let exe_path = input
            .get("exePath")
            .and_then(Value::as_str)
            .map(|s| s.trim().trim_matches('"'))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::InvalidInput("请选择或输入程序路径".into()))?
            .to_string();
        let meta = inspect_exe_meta(&exe_path);
        let id = input
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("ext_{}", Uuid::new_v4().simple()));
        let category = input
            .get("category")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("常用工具")
            .to_string();
        let description = input
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or(meta.description);
        let args = input
            .get("args")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let working_dir = input
            .get("workingDir")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let run_as_admin = input
            .get("runAsAdmin")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let entry = ExternalToolEntry {
            id: id.clone(),
            name: name.clone(),
            category,
            description,
            exe_path,
            args,
            working_dir,
            run_as_admin,
            exists: meta.exists,
            publisher: meta.publisher,
        };

        let mut list = list_external_tools(ctx.store);
        if let Some(slot) = list.iter_mut().find(|t| t.id == id) {
            *slot = entry;
        } else {
            list.push(entry);
        }
        ctx.store
            .set_kv(EXTERNAL_TOOLS_KEY, &serde_json::to_string(&list)?)?;
        Ok((
            format!("已保存外部工具「{name}」"),
            json!({ "id": id, "name": name }),
            false,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let prev: Vec<ExternalToolEntry> = serde_json::from_value(
            snapshot.get("tools").cloned().unwrap_or_else(|| json!([])),
        )?;
        ctx.store
            .set_kv(EXTERNAL_TOOLS_KEY, &serde_json::to_string(&prev)?)?;
        Ok(("已还原外部工具列表".into(), json!({ "count": prev.len() }), false))
    }
}

pub struct ExtToolDeleteAction;

impl ActionHandler for ExtToolDeleteAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "toolbox.ext_tool.delete".into(),
            module: "toolbox".into(),
            title: "移除外部工具收录".into(),
            description: "仅从工具箱卡片移除，不会删除磁盘上的原程序文件".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({ "tools": list_external_tools(ctx.store) }))
    }

    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let id = input
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少工具 id".into()))?;
        let cur = list_external_tools(ctx.store);
        let found = cur.iter().find(|t| t.id == id);
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!(
                "从工具箱移除「{}」（不删除原文件）",
                found.map(|t| t.name.as_str()).unwrap_or(id)
            ),
            requires_elevation: false,
            risk: RiskLevel::Safe,
            before: json!({ "tools": cur }),
            after: json!({ "deletedId": id }),
            changed: found.is_some(),
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let id = input
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少工具 id".into()))?;
        let mut cur = list_external_tools(ctx.store);
        let name = cur
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.name.clone())
            .unwrap_or_else(|| id.to_string());
        cur.retain(|t| t.id != id);
        ctx.store
            .set_kv(EXTERNAL_TOOLS_KEY, &serde_json::to_string(&cur)?)?;
        Ok((format!("已移除工具卡片「{name}」"), json!({ "id": id }), false))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let prev: Vec<ExternalToolEntry> = serde_json::from_value(
            snapshot.get("tools").cloned().unwrap_or_else(|| json!([])),
        )?;
        ctx.store
            .set_kv(EXTERNAL_TOOLS_KEY, &serde_json::to_string(&prev)?)?;
        Ok(("已恢复被移除的外部工具".into(), json!({ "count": prev.len() }), false))
    }
}

pub fn launch_registered_tool(store: &Store, id: &str, force_admin: Option<bool>) -> AppResult<String> {
    let list = list_external_tools(store);
    let tool = list
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| AppError::InvalidInput("未找到指定的外部工具".into()))?;
    let admin = force_admin.unwrap_or(tool.run_as_admin);
    win_util::launch_external_exe(
        &tool.exe_path,
        &tool.args,
        if tool.working_dir.is_empty() {
            None
        } else {
            Some(&tool.working_dir)
        },
        admin,
    )?;
    Ok(tool.name)
}

// ==================== Favorites, Recent History & Config Backup ====================

pub fn list_favorites(store: &Store) -> Vec<FavoriteItem> {
    store
        .get_kv(FAVORITES_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save_favorites(store: &Store, items: Vec<FavoriteItem>) -> AppResult<Vec<FavoriteItem>> {
    if items.len() > 64 {
        return Err(AppError::InvalidInput("收藏数量不能超过 64 项".into()));
    }
    store.set_kv(FAVORITES_KEY, &serde_json::to_string(&items)?)?;
    Ok(items)
}

const VALID_DASHBOARD_WIDGET_KINDS: &[&str] = &[
    "ext_tool",
    "ext_tools_group",
    "sub_tool",
    "native_tool",
    "peripheral_battery",
    "proxy_traffic",
    "cursor_guard",
    "quick_tools",
    "all_disks",
    "power_actions",
    "system_brief",
    "favorites_grid",
    "calendar",
    "mijia",
    "weather",
    "note",
];

const VALID_DASHBOARD_WIDGET_SIZES: &[&str] = &["sm", "md", "lg"];

const VALID_DASHBOARD_WIDGET_ACCENTS: &[&str] = &[
    "auto", "blue", "green", "purple", "amber", "teal", "rose",
];

const MAX_DASHBOARD_WIDGETS: usize = 48;

// A fixed widget ID was shipped in the local preview's template DB. Manually
// added widgets always get a new ID, even if the user removed and re-added it.
const PREVIEW_MI_WIDGET: &str = "dw_39be471aa8134811852cd6dc2946ed38";

fn cap_chars(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

fn normalize_dashboard_layout(mut cfg: DashboardLayoutConfig) -> DashboardLayoutConfig {
    let known = default_dashboard_section_order();
    let mut order = Vec::with_capacity(known.len());
    for sec in cfg.section_order.drain(..) {
        let s = sec.trim();
        if known.iter().any(|k| k == s) && !order.iter().any(|o| o == s) {
            order.push(s.to_string());
        }
    }
    // Only upgrade the old factory order in place. Keep custom layouts first.
    if order == known[1..] && cfg.hidden_sections.is_empty() {
        order.insert(0, known[0].clone());
    }
    for k in &known {
        if !order.iter().any(|o| o == k) {
            order.push(k.clone());
        }
    }

    let mut hidden = Vec::new();
    for sec in cfg.hidden_sections.drain(..) {
        let s = sec.trim();
        if known.iter().any(|k| k == s) && !hidden.iter().any(|h| h == s) {
            hidden.push(s.to_string());
        }
    }

    let mut seen_ids = std::collections::HashSet::new();
    let mut widgets = Vec::with_capacity(cfg.widgets.len().min(MAX_DASHBOARD_WIDGETS));
    for w in cfg.widgets.into_iter().take(MAX_DASHBOARD_WIDGETS) {
        let kind = w.kind.trim().to_string();
        if !VALID_DASHBOARD_WIDGET_KINDS.contains(&kind.as_str()) {
            continue;
        }
        if kind == "sub_tool" && w.target.trim().split(':').next() == Some("mijia") {
            continue; // The preview's standalone route was retired.
        }
        if kind == "mijia"
            && (w.id.trim() == PREVIEW_MI_WIDGET
                || widgets.iter().any(|v: &DashboardWidgetItem| v.kind == "mijia"))
        {
            continue;
        }
        let mut id = cap_chars(w.id.trim(), 64);
        if id.is_empty() || !seen_ids.insert(id.clone()) {
            id = format!("dw_{}", Uuid::new_v4().simple());
            seen_ids.insert(id.clone());
        }
        // A weather target can hold eight city tuples and the selected index.
        let target_limit = match kind.as_str() {
            "weather" => 4096,
            "mijia" => 0,
            _ => 160,
        };
        let target = cap_chars(w.target.trim(), target_limit);
        let size = if VALID_DASHBOARD_WIDGET_SIZES.contains(&w.size.trim()) {
            w.size.trim().to_string()
        } else {
            "sm".into()
        };
        let accent = if VALID_DASHBOARD_WIDGET_ACCENTS.contains(&w.accent.trim()) {
            w.accent.trim().to_string()
        } else {
            "auto".into()
        };
        let custom_title = w
            .custom_title
            .map(|t| cap_chars(t.trim(), 60))
            .filter(|t| !t.is_empty());
        let note_text = w
            .note_text
            .filter(|_| kind != "mijia")
            .map(|t| cap_chars(t.trim_end(), 2000))
            .filter(|t| !t.trim().is_empty() || kind == "note");
        widgets.push(DashboardWidgetItem {
            id,
            kind,
            target,
            size,
            accent,
            custom_title,
            note_text,
        });
    }

    DashboardLayoutConfig {
        section_order: order,
        hidden_sections: hidden,
        widgets,
    }
}

pub fn get_dashboard_layout(store: &Store) -> DashboardLayoutConfig {
    let raw: DashboardLayoutConfig = store
        .get_kv(DASHBOARD_LAYOUT_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    normalize_dashboard_layout(raw)
}

pub fn save_dashboard_layout(
    store: &Store,
    layout: DashboardLayoutConfig,
) -> AppResult<DashboardLayoutConfig> {
    if layout.widgets.len() > MAX_DASHBOARD_WIDGETS {
        return Err(AppError::InvalidInput(format!(
            "首页自定义组件数量不能超过 {MAX_DASHBOARD_WIDGETS} 项"
        )));
    }
    let normalized = normalize_dashboard_layout(layout);
    store.set_kv(DASHBOARD_LAYOUT_KEY, &serde_json::to_string(&normalized)?)?;
    Ok(normalized)
}

pub fn list_history(store: &Store) -> Vec<HistoryItem> {
    store
        .get_kv(HISTORY_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn record_history(
    store: &Store,
    route: &str,
    tab: Option<&str>,
    label: &str,
) -> AppResult<Vec<HistoryItem>> {
    if route == "overview" && tab.is_none() {
        return Ok(list_history(store));
    }
    let mut items = list_history(store);
    items.retain(|h| !(h.route == route && h.tab.as_deref() == tab));
    items.insert(
        0,
        HistoryItem {
            route: route.to_string(),
            tab: tab.map(str::to_string),
            label: label.to_string(),
            visited_at: Utc::now().to_rfc3339(),
        },
    );
    items.truncate(8);
    store.set_kv(HISTORY_KEY, &serde_json::to_string(&items)?)?;
    Ok(items)
}

const BACKUP_KV_KEYS: &[&str] = &[
    FAVORITES_KEY,
    EXTERNAL_TOOLS_KEY,
    DASHBOARD_LAYOUT_KEY,
    ECOQOS_WHITELIST_KEY,
    "wol_saved_targets",
    "display_layout_presets",
    crate::core::mem_guard::MEMORY_GUARD_CONFIG_KEY,
    crate::core::commit_guard::CONFIG_KEY,
    crate::core::float_ball::FLOAT_BALL_CONFIG_KEY,
    crate::core::ip_guard::IP_GUARD_CONFIG_KEY,
];

pub fn export_config_bundle(store: &Store) -> AppResult<String> {
    let settings = store.get_settings()?;
    let profiles = store.list_custom_profiles()?;
    let mut kv = serde_json::Map::new();
    for &key in BACKUP_KV_KEYS {
        if let Some(raw) = store.get_kv(key)? {
            if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                kv.insert(key.to_string(), val);
            }
        }
    }
    let bundle = json!({
        "schema": "windeck-config-v1",
        "exportedAt": Utc::now().to_rfc3339(),
        "settings": settings,
        "customProfiles": profiles,
        "kv": kv,
    });
    Ok(serde_json::to_string_pretty(&bundle)?)
}

fn normalize_imported_settings(mut settings: AppSettings) -> AppSettings {
    settings.elevation_ttl_secs = settings.elevation_ttl_secs.clamp(60, 1800);
    if !matches!(settings.theme.as_str(), "system" | "light" | "dark") {
        settings.theme = "system".to_string();
    }
    if !matches!(settings.glass_tint.as_str(), "dusk" | "titanium" | "warm") {
        settings.glass_tint = "dusk".to_string();
    }
    if !matches!(settings.window_backdrop.as_str(), "acrylic" | "mica" | "solid") {
        settings.window_backdrop = "acrylic".to_string();
    }
    if !matches!(settings.ui_mode.as_str(), "simple" | "expert") {
        settings.ui_mode = "simple".to_string();
    }
    if !matches!(settings.language.as_str(), "zh-CN" | "en-US") {
        settings.language = "zh-CN".to_string();
    }
    settings.lan_api_enabled = false;
    if settings.lan_api_port < 1024 {
        settings.lan_api_port = 17390;
    }
    settings
}

fn import_config_bundle_inner(
    store: &Store,
    raw_json: &str,
    replace_existing: bool,
) -> AppResult<ConfigImportSummary> {
    if raw_json.len() > 2 * 1024 * 1024 {
        return Err(AppError::InvalidInput("配置文件超过 2 MB 上限".into()));
    }
    let val: Value = serde_json::from_str(raw_json)
        .map_err(|e| AppError::InvalidInput(format!("JSON 格式无效: {e}")))?;
    let schema = val.get("schema").and_then(Value::as_str).unwrap_or("");
    if schema != "windeck-config-v1" && schema != "pc-control-config-v1" {
        return Err(AppError::InvalidInput(
            "不是有效的 WinDeck 配置备份文件（缺少 schema: windeck-config-v1）".into(),
        ));
    }

    // Validate & deserialize ALL fields before mutating SQLite so malformed payloads never partially apply.
    let parsed_settings: Option<String> = if let Some(s_val) = val.get("settings") {
        let settings: AppSettings = serde_json::from_value(s_val.clone())
            .map_err(|e| AppError::InvalidInput(format!("settings 字段无效: {e}")))?;
        let clean = normalize_imported_settings(settings);
        Some(serde_json::to_string(&clean)?)
    } else {
        None
    };

    let parsed_profiles: Option<Vec<SceneProfile>> = if let Some(p_val) = val.get("customProfiles") {
        if p_val.is_null() {
            None
        } else {
            let p_arr = p_val
                .as_array()
                .ok_or_else(|| AppError::InvalidInput("customProfiles 字段必须为数组".into()))?;
            if p_arr.len() > 64 {
                return Err(AppError::InvalidInput("自定义场景数量超过 64 上限".into()));
            }
            let mut list = Vec::with_capacity(p_arr.len());
            for pv in p_arr {
                let prof: SceneProfile = serde_json::from_value(pv.clone())
                    .map_err(|e| AppError::InvalidInput(format!("场景配置无效: {e}")))?;
                if prof.name.trim().is_empty() {
                    return Err(AppError::InvalidInput("场景配置缺少有效的名称字段".into()));
                }
                list.push(prof);
            }
            Some(list)
        }
    } else {
        None
    };

    let mut kv_writes: Vec<(&'static str, String, &'static str)> = Vec::new();
    let mut kv_present_keys: std::collections::HashSet<&'static str> =
        std::collections::HashSet::new();
    if let Some(kv_obj) = val.get("kv").and_then(Value::as_object) {
        for &allowed in BACKUP_KV_KEYS {
            if let Some(v) = kv_obj.get(allowed) {
                let serialized = serde_json::to_string(v)?;
                let label = match allowed {
                    FAVORITES_KEY => "常用收藏",
                    EXTERNAL_TOOLS_KEY => "外部绿色工具",
                    DASHBOARD_LAYOUT_KEY => "首页自定义组件与布局",
                    ECOQOS_WHITELIST_KEY => "效率模式白名单",
                    "wol_saved_targets" => "WOL 唤醒目标",
                    "display_layout_presets" => "显示器布局预设",
                    crate::core::mem_guard::MEMORY_GUARD_CONFIG_KEY => "内存监控与自动释放规则",
                    crate::core::commit_guard::CONFIG_KEY => "提交内存异常守护设置",
                    crate::core::float_ball::FLOAT_BALL_CONFIG_KEY => "桌面状态悬浮球配置",
                    crate::core::ip_guard::IP_GUARD_CONFIG_KEY => "IP 变更监控规则",
                    _ => allowed,
                };
                kv_present_keys.insert(allowed);
                kv_writes.push((allowed, serialized, label));
            }
        }
    }

    let mut imported_keys = Vec::new();
    let profiles_count = parsed_profiles.as_ref().map(|v| v.len()).unwrap_or(0);

    // Apply all writes atomically in a single SQLite transaction.
    store.with_transaction(|tx| {
        let now = Utc::now().to_rfc3339();
        if let Some(ref settings_json) = parsed_settings {
            tx.execute(
                r#"
                INSERT INTO kv_store(key, value_json, updated_at)
                VALUES (?1, ?2, ?3)
                ON CONFLICT(key) DO UPDATE SET
                    value_json = excluded.value_json,
                    updated_at = excluded.updated_at
                "#,
                rusqlite::params!["app_settings", settings_json, now],
            )?;
        }

        if let Some(ref profiles) = parsed_profiles {
            if replace_existing {
                tx.execute("DELETE FROM profiles", [])?;
            }
            for prof in profiles {
                let mut p = prof.clone();
                if p.id.trim().is_empty() {
                    p.id = format!("custom_{}", Uuid::new_v4().simple());
                }
                p.builtin = false;
                p.updated_at = Some(now.clone());
                let actions_json = serde_json::to_string(&p)?;
                tx.execute(
                    r#"
                    INSERT INTO profiles(id, name, description, actions_json, created_at, updated_at)
                    VALUES (?1, ?2, ?3, ?4, ?5, ?5)
                    ON CONFLICT(id) DO UPDATE SET
                        name = excluded.name,
                        description = excluded.description,
                        actions_json = excluded.actions_json,
                        updated_at = excluded.updated_at
                    "#,
                    rusqlite::params![p.id, p.name, p.description, actions_json, now],
                )?;
            }
        }

        if replace_existing && val.get("kv").is_some() {
            for &allowed in BACKUP_KV_KEYS {
                if !kv_present_keys.contains(allowed) {
                    tx.execute("DELETE FROM kv_store WHERE key = ?1", rusqlite::params![allowed])?;
                }
            }
        }

        for &(key, ref val_json, _) in &kv_writes {
            tx.execute(
                r#"
                INSERT INTO kv_store(key, value_json, updated_at)
                VALUES (?1, ?2, ?3)
                ON CONFLICT(key) DO UPDATE SET
                    value_json = excluded.value_json,
                    updated_at = excluded.updated_at
                "#,
                rusqlite::params![key, val_json, now],
            )?;
        }

        Ok(())
    })?;

    if parsed_settings.is_some() {
        imported_keys.push("应用设置".into());
    }
    if profiles_count > 0 {
        imported_keys.push(format!("自定义场景 ({profiles_count})"));
    }
    for &(_, _, label) in &kv_writes {
        imported_keys.push(label.into());
    }

    let message = format!("配置导入完成：{}", imported_keys.join("、"));
    Ok(ConfigImportSummary {
        imported_keys,
        profiles_count,
        message,
    })
}

pub fn import_config_bundle(store: &Store, raw_json: &str) -> AppResult<ConfigImportSummary> {
    import_config_bundle_inner(store, raw_json, false)
}

pub struct ConfigImportAction;

impl ActionHandler for ConfigImportAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "settings.config.import".into(),
            module: "settings".into(),
            title: "导入 WinDeck 配置备份".into(),
            description: "还原设置、常用收藏、外部工具、场景方案、WOL 目标与显示预设（支持一键回滚）".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        let cur = export_config_bundle(ctx.store)?;
        Ok(json!({ "bundleJson": cur }))
    }

    fn capture_snapshot(
        &self,
        _input: &Value,
        _preview: &ActionPreview,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<Value> {
        self.read_state(ctx)
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let raw = input
            .get("bundleJson")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少 bundleJson 内容".into()))?;
        let val: Value = serde_json::from_str(raw)
            .map_err(|e| AppError::InvalidInput(format!("JSON 格式无效: {e}")))?;
        let schema = val.get("schema").and_then(Value::as_str).unwrap_or("");
        if schema != "windeck-config-v1" && schema != "pc-control-config-v1" {
            return Err(AppError::InvalidInput("不是有效的 WinDeck 配置备份文件".into()));
        }
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: "导入 JSON 配置备份并覆盖对应条目（自动备份当前配置以便回滚）".into(),
            requires_elevation: false,
            risk: RiskLevel::Elevated,
            before: json!({ "hasBackup": true }),
            after: json!({ "exportedAt": val.get("exportedAt") }),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let raw = input
            .get("bundleJson")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少 bundleJson 内容".into()))?;
        let summary = import_config_bundle(ctx.store, raw)?;
        Ok((summary.message.clone(), serde_json::to_value(summary)?, false))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let prev = snapshot
            .get("bundleJson")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少原配置内容".into()))?;
        let summary = import_config_bundle_inner(ctx.store, prev, true)?;
        Ok(("已回滚至导入前的全部配置".into(), serde_json::to_value(summary)?, false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_intervals_survive_save_and_backup_without_enabling_checks() {
        let source = Store::open_in_memory().unwrap();
        let restored = Store::open_in_memory().unwrap();
        for seconds in [60, 300, 900, 1800, 3600, 6 * 3600, 37 * 3600, 168 * 3600, 125] {
            let settings = AppSettings {
                update_check_interval_seconds: seconds,
                auto_check_updates: false,
                ..AppSettings::default()
            };
            let saved = source.save_settings(settings).unwrap();
            assert_eq!(saved.update_check_interval_seconds, seconds);
            import_config_bundle(&restored, &export_config_bundle(&source).unwrap()).unwrap();
            let saved = restored.get_settings().unwrap();
            assert_eq!(saved.update_check_interval_seconds, seconds);
            assert!(!saved.auto_check_updates);
        }

        // Backups made before the introduction of seconds, including old
        // non-preset values and profiles with automatic checks disabled.
        let mut bundle: Value = serde_json::from_str(&export_config_bundle(&source).unwrap()).unwrap();
        for (settings, seconds, enabled) in [
            (json!({"updateCheckIntervalHours":24, "autoCheckUpdates":true}), 86400, true),
            (json!({"update_check_interval_hours":37, "auto_check_updates":false}), 37 * 3600, false),
            (json!({"updateCheckIntervalHours":3, "updateCheckIntervalSeconds":60, "autoCheckUpdates":false}), 60, false),
        ] {
            bundle["settings"] = settings;
            import_config_bundle(&restored, &bundle.to_string()).unwrap();
            let saved = restored.get_settings().unwrap();
            assert_eq!(saved.update_check_interval_seconds, seconds);
            assert_eq!(saved.auto_check_updates, enabled);
        }
    }

    #[test]
    fn config_export_and_import_roundtrip() {
        let store = Store::open_in_memory().unwrap();
        save_favorites(
            &store,
            vec![FavoriteItem {
                id: "power".into(),
                route: "power".into(),
                tab: None,
                label: "性能与省电".into(),
                desc: "desc".into(),
            }],
        )
        .unwrap();
        save_dashboard_layout(
            &store,
            DashboardLayoutConfig {
                section_order: vec!["widgets".into(), "telemetry".into()],
                hidden_sections: vec!["recent".into()],
                widgets: vec![DashboardWidgetItem {
                    id: "w1".into(),
                    kind: "ext_tool".into(),
                    target: "ext_123".into(),
                    size: "md".into(),
                    accent: "teal".into(),
                    custom_title: Some("绿色工具".into()),
                    note_text: None,
                }],
            },
        )
        .unwrap();
        let exported = export_config_bundle(&store).unwrap();

        let store2 = Store::open_in_memory().unwrap();
        let sum = import_config_bundle(&store2, &exported).unwrap();
        assert!(!sum.imported_keys.is_empty());
        assert_eq!(list_favorites(&store2).len(), 1);
        assert_eq!(list_favorites(&store2)[0].route, "power");
        let restored = get_dashboard_layout(&store2);
        assert_eq!(restored.section_order[0], "widgets");
        assert_eq!(restored.hidden_sections, vec!["recent".to_string()]);
        assert_eq!(restored.widgets.len(), 1);
        assert_eq!(restored.widgets[0].target, "ext_123");

        assert!(import_config_bundle(&store2, r#"{"schema":"wrong"}"#).is_err());
    }

    #[test]
    fn mijia_requires_an_explicit_dashboard_widget() {
        let store = Store::open_in_memory().unwrap();
        let layout = serde_json::json!({
            "widgets": [
                {"id": PREVIEW_MI_WIDGET, "kind": "mijia"},
                {"id": "pin", "kind": "sub_tool", "target": "mijia"},
                {"id": "other", "kind": "sub_tool", "target": "hardware"}
            ]
        });
        store.set_kv(DASHBOARD_LAYOUT_KEY, &layout.to_string()).unwrap();
        let mut current = get_dashboard_layout(&store);
        assert_eq!(current.widgets.len(), 1);
        assert_eq!(current.widgets[0].id, "other");
        current.widgets.push(serde_json::from_value(serde_json::json!({
            "id": "chosen", "kind": "mijia", "size": "md", "accent": "teal"
        })).unwrap());
        save_dashboard_layout(&store, current.clone()).unwrap();
        assert_eq!(get_dashboard_layout(&store).widgets, current.widgets);
        current.widgets.pop();
        save_dashboard_layout(&store, current.clone()).unwrap();
        assert_eq!(get_dashboard_layout(&store).widgets, current.widgets);
    }

    #[test]
    fn dashboard_layout_defaults_and_normalization() {
        let store = Store::open_in_memory().unwrap();
        let def = get_dashboard_layout(&store);
        assert_eq!(def.section_order, default_dashboard_section_order());
        let mut previous = def.clone();
        previous.section_order.retain(|s| s != "shortcuts");
        assert_eq!(normalize_dashboard_layout(previous.clone()).section_order, def.section_order);
        previous.section_order.swap(0, 1);
        let custom = normalize_dashboard_layout(previous);
        assert_eq!(custom.section_order.first().unwrap(), "guards");
        assert_eq!(custom.section_order.last().unwrap(), "shortcuts");
        assert!(def.hidden_sections.is_empty());
        assert!(def.widgets.is_empty());

        // Partial legacy JSON deserializes cleanly via #[serde(default)]
        store.set_kv(DASHBOARD_LAYOUT_KEY, "{}").unwrap();
        let legacy = get_dashboard_layout(&store);
        assert_eq!(legacy.section_order, default_dashboard_section_order());

        // Normalization strips unknown kinds/sections, deduplicates ids, repairs sizes/accents
        let saved = save_dashboard_layout(
            &store,
            DashboardLayoutConfig {
                section_order: vec!["widgets".into(), "bogus".into(), "widgets".into()],
                hidden_sections: vec!["keep_awake".into(), "bogus".into()],
                widgets: vec![
                    DashboardWidgetItem {
                        id: "dup".into(),
                        kind: "ext_tool".into(),
                        target: "ext_a".into(),
                        size: "xl".into(),
                        accent: "neon".into(),
                        custom_title: Some("  测试工具  ".into()),
                        note_text: None,
                    },
                    DashboardWidgetItem {
                        id: "dup".into(),
                        kind: "note".into(),
                        target: String::new(),
                        size: "lg".into(),
                        accent: "amber".into(),
                        custom_title: Some("便签".into()),
                        note_text: Some("第一行\n第二行".into()),
                    },
                    DashboardWidgetItem {
                        id: "forecast".into(),
                        kind: "weather".into(),
                        target: r#"["杭州",30.29365,120.16142,"浙江 · 中国"]"#.into(),
                        size: "md".into(),
                        accent: "auto".into(),
                        custom_title: None,
                        note_text: None,
                    },
                    DashboardWidgetItem {
                        id: "bad".into(),
                        kind: "unknown_kind".into(),
                        target: String::new(),
                        size: "sm".into(),
                        accent: "auto".into(),
                        custom_title: None,
                        note_text: None,
                    },
                ],
            },
        )
        .unwrap();
        assert_eq!(saved.section_order.len(), default_dashboard_section_order().len());
        assert_eq!(saved.section_order[0], "widgets");
        assert_eq!(saved.hidden_sections, vec!["keep_awake".to_string()]);
        assert_eq!(saved.widgets.len(), 3);
        let restored = get_dashboard_layout(&store);
        assert_eq!(restored.widgets[2].kind, "weather");
        assert_eq!(
            restored.widgets[2].target,
            r#"["杭州",30.29365,120.16142,"浙江 · 中国"]"#
        );
        assert_eq!(saved.widgets[0].size, "sm");
        assert_eq!(saved.widgets[0].accent, "auto");
        assert_eq!(saved.widgets[0].custom_title.as_deref(), Some("测试工具"));
        assert_ne!(saved.widgets[0].id, saved.widgets[1].id);
        assert_eq!(saved.widgets[1].size, "lg");

        // The Xiaomi Home widget stores no identity or connection data in layouts.
        let mut home = restored.widgets[2].clone();
        home.kind = "mijia".into();
        home.note_text = Some("not part of the layout".into());
        let mut imported = restored.clone();
        imported.widgets = vec![home.clone(), home];
        let normalized = normalize_dashboard_layout(imported);
        assert_eq!(normalized.widgets.len(), 1);
        assert_eq!(normalized.widgets[0].kind, "mijia");
        assert!(normalized.widgets[0].target.is_empty());
        assert!(normalized.widgets[0].note_text.is_none());

        // Enforce upper bound
        let too_many = (0..=MAX_DASHBOARD_WIDGETS)
            .map(|i| DashboardWidgetItem {
                id: format!("w_{i}"),
                kind: "note".into(),
                target: String::new(),
                size: "sm".into(),
                accent: "auto".into(),
                custom_title: None,
                note_text: None,
            })
            .collect();
        assert!(save_dashboard_layout(
            &store,
            DashboardLayoutConfig {
                widgets: too_many,
                ..Default::default()
            }
        )
        .is_err());
    }

    #[test]
    fn config_import_action_capture_snapshot_and_rollback_roundtrip() {
        use crate::core::actions::ElevatedExecutor;
        use crate::core::types::KeepAwakeMode;
        use parking_lot::RwLock;

        struct NoopElevated;
        impl ElevatedExecutor for NoopElevated {
            fn execute(&self, _cmd: ElevatedCommand) -> AppResult<Value> {
                Err(AppError::ElevationRequired("test noop".into()))
            }
        }

        let store = Store::open_in_memory().unwrap();
        let mut orig_settings = store.get_settings().unwrap();
        orig_settings.theme = "light".into();
        store.save_settings(orig_settings).unwrap();
        save_favorites(
            &store,
            vec![FavoriteItem {
                id: "orig".into(),
                route: "power".into(),
                tab: None,
                label: "原收藏".into(),
                desc: "orig".into(),
            }],
        )
        .unwrap();

        // Build incoming bundle with different settings, profile, and favorites.
        let src_store = Store::open_in_memory().unwrap();
        let mut new_settings = src_store.get_settings().unwrap();
        new_settings.theme = "dark".into();
        src_store.save_settings(new_settings).unwrap();
        save_favorites(
            &src_store,
            vec![FavoriteItem {
                id: "new".into(),
                route: "network".into(),
                tab: None,
                label: "新收藏".into(),
                desc: "new".into(),
            }],
        )
        .unwrap();
        src_store
            .upsert_custom_profile(SceneProfile {
                id: "custom_imported".into(),
                name: "导入场景".into(),
                description: "d".into(),
                badge: "自定义".into(),
                icon: "sparkles".into(),
                builtin: false,
                power_plan: Some("balanced".into()),
                keep_awake: None,
                video_idle_secs: None,
                standby_idle_secs: None,
                windows_theme: None,
                ecoqos_auto: None,
                updated_at: None,
            })
            .unwrap();
        let incoming_json = export_config_bundle(&src_store).unwrap();

        let elevated = NoopElevated;
        let keep_awake = RwLock::new(KeepAwakeMode::Off);
        let pending_power = RwLock::new(None);
        let ctx = ExecutionContext {
            store: &store,
            elevated: &elevated,
            keep_awake: &keep_awake,
            pending_power: &pending_power,
        };

        let input = json!({ "bundleJson": incoming_json });
        let preview = ConfigImportAction.preview(&input, &ctx).unwrap();
        let snap = ConfigImportAction
            .capture_snapshot(&input, &preview, &ctx)
            .unwrap();
        assert!(snap.get("bundleJson").and_then(Value::as_str).is_some());

        // Atomic failure check: valid settings + bad customProfiles must NOT modify settings!
        let mut bad_settings = store.get_settings().unwrap();
        bad_settings.theme = "dark".into();
        let bad_bundle = json!({
            "schema": "windeck-config-v1",
            "settings": bad_settings,
            "customProfiles": [ { "bad": 123 } ]
        })
        .to_string();
        assert!(import_config_bundle(&store, &bad_bundle).is_err());
        assert_eq!(store.get_settings().unwrap().theme, "light");

        // Apply valid bundle then rollback using captured snapshot.
        ConfigImportAction.apply(&input, &ctx).unwrap();
        assert_eq!(store.get_settings().unwrap().theme, "dark");
        assert_eq!(list_favorites(&store)[0].id, "new");
        assert_eq!(store.list_custom_profiles().unwrap().len(), 1);

        ConfigImportAction.rollback(&snap, &ctx).unwrap();
        assert_eq!(store.get_settings().unwrap().theme, "light");
        assert_eq!(list_favorites(&store)[0].id, "orig");
        assert!(store.list_custom_profiles().unwrap().is_empty());
    }

    #[test]
    fn protected_window_classes_and_kill_guards() {
        assert!(is_protected_window_class("Shell_TrayWnd"));
        assert!(is_protected_window_class("progman"));
        assert!(is_protected_window_class("WorkerW"));
        assert!(!is_protected_window_class("Notepad"));

        assert!(verify_kill_target(0, &json!({})).is_err());
        assert!(verify_kill_target(4, &json!({})).is_err());
        assert!(verify_kill_target(std::process::id(), &json!({})).is_err());
        assert!(verify_kill_target(99999, &json!({ "appType": "系统服务", "serviceName": "Spooler" })).is_err());
    }
}
