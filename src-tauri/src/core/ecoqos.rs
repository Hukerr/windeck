use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::store::Store;
use crate::core::types::{
    ActionPreview, ActionSpec, EcoQosProcessItem, EcoQosSnapshot, ElevatedCommand, RiskLevel,
};
use crate::core::win_util::{self, is_protected_process_name};

pub const ECOQOS_WHITELIST_KEY: &str = "ecoqos_whitelist";
pub const ECOQOS_AUTO_KEY: &str = "ecoqos_auto_enabled";

const DEFAULT_WHITELIST: &[&str] = &[
    "explorer.exe",
    "dwm.exe",
    "audiodg.exe",
    "taskmgr.exe",
    "shellhost.exe",
    "searchhost.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "textinputhost.exe",
    "ctfmon.exe",
    "runtimebroker.exe",
    "applicationframehost.exe",
    "sihost.exe",
    "taskhostw.exe",
    "lockapp.exe",
    "dllhost.exe",
    "tabtip.exe",
    "obs64.exe",
    "obs32.exe",
    "cloudmusic.exe",
    "qqmusic.exe",
    "spotify.exe",
    "foobar2000.exe",
    "potplayermini64.exe",
    "clash-verge.exe",
    "mihomo.exe",
    "v2rayn.exe",
    "sunloginclient.exe",
    "gameviewer.exe",
    "magpie.exe",
    "losslessscaling.exe",
    "todesk.exe",
    "parsec.exe",
    "rustdesk.exe",
    "snipaste.exe",
    "everything.exe",
    "windeck.exe",
    "pc-control.exe",
];

struct EcoQosState {
    enabled: bool,
    /// Monotonically incremented whenever auto-throttling is toggled or stopped,
    /// serializing mid-flight worker passes against toggle-off / shutdown restores.
    generation: u64,
    whitelist: Vec<String>,
    /// PIDs currently set to EcoQoS by us (`pid -> process create time`).
    throttled_pids: HashMap<u32, Option<u64>>,
    /// Manually pinned PIDs (`pid -> process create time`, stay throttled even if auto is off).
    manual_pids: HashMap<u32, Option<u64>>,
    worker_started: bool,
}

static STATE: OnceLock<(Mutex<EcoQosState>, Condvar)> = OnceLock::new();
/// Original Win32 priority class saved before throttling (`pid -> (create_time, priority_class)`).
static ORIG_PRIORITIES: OnceLock<Mutex<HashMap<u32, (Option<u64>, u32)>>> = OnceLock::new();

fn shared() -> &'static (Mutex<EcoQosState>, Condvar) {
    STATE.get_or_init(|| {
        (
            Mutex::new(EcoQosState {
                enabled: false,
                generation: 0,
                whitelist: DEFAULT_WHITELIST.iter().map(|s| s.to_string()).collect(),
                throttled_pids: HashMap::new(),
                manual_pids: HashMap::new(),
                worker_started: false,
            }),
            Condvar::new(),
        )
    })
}

fn orig_priorities() -> &'static Mutex<HashMap<u32, (Option<u64>, u32)>> {
    ORIG_PRIORITIES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn live_process_image_name(pid: u32) -> Option<String> {
    if let Some(path) = win_util::query_process_exe_path(pid) {
        if let Some(name) = Path::new(&path).file_name().and_then(|s| s.to_str()) {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn live_process_image_name_checked(pid: u32) -> Option<String> {
    if let Some(name) = live_process_image_name(pid) {
        return Some(name);
    }
    win_util::list_processes_basic(false)
        .into_iter()
        .find(|p| p.pid == pid)
        .map(|p| p.name)
}

fn same_process_identity(pid: u32, saved_ct: Option<u64>) -> bool {
    match saved_ct {
        Some(expected) => win_util::process_create_time(pid) == Some(expected),
        None => true,
    }
}

fn snapshot_process_parents() -> HashMap<u32, u32> {
    #[cfg(windows)]
    {
        use std::mem::size_of;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };

        let mut map = HashMap::new();
        let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return map;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if unsafe { Process32FirstW(snap, &mut entry) }.is_ok() {
            loop {
                map.insert(entry.th32ProcessID, entry.th32ParentProcessID);
                if unsafe { Process32NextW(snap, &mut entry) }.is_err() {
                    break;
                }
            }
        }
        unsafe {
            let _ = CloseHandle(snap);
        }
        map
    }
    #[cfg(not(windows))]
    {
        HashMap::new()
    }
}

/// Computes the set of PIDs belonging to the foreground app family (the foreground PID,
/// its child/descendant sub-processes, and same-image sibling processes such as browser
/// GPU/renderer/audio helpers) so foreground UX never stutters.
fn collect_foreground_family(
    fg_pid: Option<u32>,
    procs: &[win_util::ProcessBasicInfo],
    ppid_map: &HashMap<u32, u32>,
) -> HashSet<u32> {
    let mut protected = HashSet::new();
    let Some(fg) = fg_pid else {
        return protected;
    };
    protected.insert(fg);

    let fg_exe_lower: Option<String> = procs
        .iter()
        .find(|p| p.pid == fg)
        .map(|p| p.name.to_ascii_lowercase())
        .or_else(|| live_process_image_name(fg).map(|n| n.to_ascii_lowercase()));

    // Protect same-executable sibling processes (e.g., Chrome/Edge/Electron/VSCode multi-process)
    if let Some(ref fg_name) = fg_exe_lower {
        for p in procs {
            if p.name.eq_ignore_ascii_case(fg_name) {
                protected.insert(p.pid);
            }
        }
    }

    // Protect direct parent if it shares the same exe (or is not a generic OS host)
    if let Some(&parent) = ppid_map.get(&fg) {
        if parent > 4 {
            let parent_name = procs
                .iter()
                .find(|p| p.pid == parent)
                .map(|p| p.name.to_ascii_lowercase());
            if let Some(ref pn) = parent_name {
                if !matches!(
                    pn.as_str(),
                    "explorer.exe" | "services.exe" | "svchost.exe" | "cmd.exe" | "powershell.exe" | "pwsh.exe"
                ) {
                    protected.insert(parent);
                }
            }
        }
    }

    // Protect children / descendants of any process already in the foreground family (up to 4 levels)
    for _ in 0..4 {
        let mut added = false;
        for (&pid, &ppid) in ppid_map {
            if protected.contains(&ppid) && protected.insert(pid) {
                added = true;
            }
        }
        if !added {
            break;
        }
    }

    protected
}

pub fn load_whitelist(store: &Store) -> Vec<String> {
    match store.get_kv(ECOQOS_WHITELIST_KEY) {
        Ok(Some(raw)) => serde_json::from_str::<Vec<String>>(&raw)
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| DEFAULT_WHITELIST.iter().map(|s| s.to_string()).collect()),
        _ => DEFAULT_WHITELIST.iter().map(|s| s.to_string()).collect(),
    }
}

pub fn save_whitelist_kv(store: &Store, list: &[String]) -> AppResult<Vec<String>> {
    let mut seen = HashSet::new();
    let mut clean = Vec::new();
    for item in list {
        let s = item.trim().to_ascii_lowercase();
        if s.is_empty() || s.len() > 128 {
            continue;
        }
        if s.chars().any(|c| c.is_control() || matches!(c, '\\' | '/' | ':' | '*')) {
            return Err(AppError::InvalidInput(format!("非法进程白名单项: {item}")));
        }
        if seen.insert(s.clone()) {
            clean.push(s);
        }
    }
    store.set_kv(ECOQOS_WHITELIST_KEY, &serde_json::to_string(&clean)?)?;
    let (lock, _) = shared();
    if let Ok(mut guard) = lock.lock() {
        guard.whitelist = clean.clone();
    }
    Ok(clean)
}

/// Both manual and automatic process policies would be undone during shutdown.
pub(crate) fn has_session_policy() -> bool {
    shared().0.lock().map_or(true, |state| {
        state.enabled || !state.manual_pids.is_empty() || !state.throttled_pids.is_empty()
    })
}

pub fn is_auto_enabled() -> bool {
    let (lock, _) = shared();
    lock.lock().map(|g| g.enabled).unwrap_or(false)
}

/// Applies or removes Windows 11 EcoQoS (`PROCESS_POWER_THROTTLING_EXECUTION_SPEED`) on `pid`.
pub fn set_process_ecoqos_direct(pid: u32, enabled: bool) -> AppResult<()> {
    if pid <= 4 || pid == std::process::id() {
        return Err(AppError::InvalidInput("不能对系统核心或本程序自身应用节流".into()));
    }
    if enabled {
        if let Some(live_name) = live_process_image_name_checked(pid) {
            if is_protected_process_name(&live_name) {
                return Err(AppError::InvalidInput(format!(
                    "受保护的系统关键进程 {live_name} (PID {pid}) 禁止节流"
                )));
            }
        }
    }
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use std::mem::size_of;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            GetPriorityClass, OpenProcess, ProcessPowerThrottling, SetPriorityClass,
            SetProcessInformation, IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
            PROCESS_CREATION_FLAGS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION,
        };

        let (handle, can_query) = match unsafe {
            OpenProcess(
                PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                pid,
            )
        } {
            Ok(h) => (h, true),
            Err(_) => {
                let h = unsafe { OpenProcess(PROCESS_SET_INFORMATION, false, pid) }.map_err(|e| {
                    let code = e.code().0 as u32 & 0xFFFF;
                    if code == 5 {
                        AppError::ElevationRequired(format!("调整进程 PID {pid} 的效率模式需要管理员权限"))
                    } else {
                        AppError::System(format!("无法打开进程 PID {pid}: {e}"))
                    }
                })?;
                (h, false)
            }
        };

        let proc_ct = win_util::process_create_time(pid);
        if enabled && can_query {
            let cur_prio = unsafe { GetPriorityClass(handle) };
            if cur_prio != 0 {
                if let Ok(mut map) = orig_priorities().lock() {
                    if map.len() > 512 {
                        map.retain(|&p, (ct, _)| same_process_identity(p, *ct));
                    }
                    let should_store = match map.get(&pid) {
                        Some((saved_ct, _)) => *saved_ct != proc_ct,
                        None => true,
                    };
                    if should_store {
                        map.insert(pid, (proc_ct, cur_prio));
                    }
                }
            }
        }

        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: if enabled {
                PROCESS_POWER_THROTTLING_EXECUTION_SPEED
            } else {
                0
            },
            StateMask: if enabled {
                PROCESS_POWER_THROTTLING_EXECUTION_SPEED
            } else {
                0
            },
        };

        let res = unsafe {
            SetProcessInformation(
                handle,
                ProcessPowerThrottling,
                (&state as *const PROCESS_POWER_THROTTLING_STATE).cast::<c_void>(),
                size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            )
        };
        if res.is_ok() {
            let prio = if enabled {
                IDLE_PRIORITY_CLASS
            } else {
                let saved = orig_priorities()
                    .lock()
                    .ok()
                    .and_then(|mut map| map.remove(&pid));
                match saved {
                    Some((saved_ct, orig)) if orig != 0 && (saved_ct.is_none() || saved_ct == proc_ct) => {
                        PROCESS_CREATION_FLAGS(orig)
                    }
                    _ => NORMAL_PRIORITY_CLASS,
                }
            };
            let _ = unsafe { SetPriorityClass(handle, prio) };
        }
        unsafe {
            let _ = CloseHandle(handle);
        }
        res.map_err(|e| AppError::System(format!("设置 EcoQoS 失败: {e}")))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, enabled);
        Err(AppError::System("仅支持 Windows".into()))
    }
}

fn foreground_pid() -> Option<u32> {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId,
        };
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if pid > 0 {
            Some(pid)
        } else {
            None
        }
    }
    #[cfg(not(windows))]
    None
}

fn ensure_worker_thread() {
    let (lock, cvar) = shared();
    let mut guard = match lock.lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    if guard.worker_started {
        return;
    }
    guard.worker_started = true;
    drop(guard);

    let _ = std::thread::Builder::new()
        .name("pccontrol-ecoqos".into())
        .spawn(move || loop {
            let (enabled, my_gen, whitelist, prev_throttled, manual) = {
                let mut g = match lock.lock() {
                    Ok(g) => g,
                    Err(_) => return,
                };
                // Park completely when disabled -> zero CPU & zero wakeups!
                while !g.enabled {
                    g = match cvar.wait(g) {
                        Ok(g) => g,
                        Err(_) => return,
                    };
                }
                (
                    g.enabled,
                    g.generation,
                    g.whitelist.clone(),
                    g.throttled_pids.clone(),
                    g.manual_pids.clone(),
                )
            };

            if !enabled {
                continue;
            }

            let fg = foreground_pid();
            let self_pid = std::process::id();
            let wl_set: HashSet<String> = whitelist
                .iter()
                .map(|s| s.trim().to_ascii_lowercase())
                .collect();
            let procs = win_util::list_processes_basic(false);
            let ppid_map = snapshot_process_parents();
            let fg_family = collect_foreground_family(fg, &procs, &ppid_map);
            let alive: HashSet<u32> = procs.iter().map(|p| p.pid).collect();
            let mut next_throttled: HashMap<u32, Option<u64>> = prev_throttled
                .into_iter()
                .filter(|(pid, ct)| alive.contains(pid) && same_process_identity(*pid, *ct))
                .collect();
            let mut newly_throttled: Vec<(u32, Option<u64>)> = Vec::new();

            for p in &procs {
                if p.pid <= 4 || p.pid == self_pid {
                    continue;
                }
                let lower = p.name.to_ascii_lowercase();
                let is_fg_family = fg_family.contains(&p.pid);
                // Always enforce non-removable protected process list regardless of user whitelist.
                let skip = is_protected_process_name(&lower) || wl_set.contains(&lower);

                if is_fg_family || skip {
                    if let Some(&saved_ct) = next_throttled.get(&p.pid) {
                        if !manual.contains_key(&p.pid) {
                            if same_process_identity(p.pid, saved_ct) {
                                let _ = set_process_ecoqos_direct(p.pid, false);
                            }
                            next_throttled.remove(&p.pid);
                        }
                    }
                    continue;
                }

                if !next_throttled.contains_key(&p.pid) {
                    let ct = win_util::process_create_time(p.pid);
                    if set_process_ecoqos_direct(p.pid, true).is_ok() {
                        next_throttled.insert(p.pid, ct);
                        newly_throttled.push((p.pid, ct));
                    }
                }
            }

            let stale_to_restore: Vec<(u32, Option<u64>)> = if let Ok(mut g) = lock.lock() {
                if g.enabled && g.generation == my_gen {
                    // Preserve any manually pinned processes updated concurrently during this pass.
                    for (&mpid, &mct) in &g.manual_pids {
                        next_throttled.entry(mpid).or_insert(mct);
                    }
                    g.throttled_pids = next_throttled;
                    let _ = cvar.wait_timeout(g, Duration::from_secs(2));
                    Vec::new()
                } else {
                    // Auto mode was toggled off or stopped while this pass was mid-flight:
                    // immediately undo any non-manual PIDs we just throttled.
                    newly_throttled
                        .into_iter()
                        .filter(|(pid, _)| !g.manual_pids.contains_key(pid) && !g.throttled_pids.contains_key(pid))
                        .collect()
                }
            } else {
                Vec::new()
            };

            for (pid, ct) in stale_to_restore {
                if same_process_identity(pid, ct) {
                    let _ = set_process_ecoqos_direct(pid, false);
                }
            }
        });
}

/// Switches automatic background EcoQoS throttling on or off.
/// Turning it off immediately restores every process throttled by the auto-watcher.
pub fn set_auto_enabled(store: &Store, enabled: bool) -> AppResult<usize> {
    let wl = load_whitelist(store);
    ensure_worker_thread();

    let (lock, cvar) = shared();
    let to_restore: Vec<(u32, Option<u64>)> = {
        let mut g = lock
            .lock()
            .map_err(|_| AppError::System("EcoQoS 状态锁异常".into()))?;
        g.whitelist = wl;
        g.enabled = enabled;
        g.generation = g.generation.wrapping_add(1);
        if !enabled {
            let manual = g.manual_pids.clone();
            let restore: Vec<(u32, Option<u64>)> = g
                .throttled_pids
                .iter()
                .filter(|(pid, _)| !manual.contains_key(pid))
                .map(|(&pid, &ct)| (pid, ct))
                .collect();
            g.throttled_pids.retain(|pid, _| manual.contains_key(pid));
            restore
        } else {
            Vec::new()
        }
    };

    let mut restored_count = 0usize;
    for (pid, saved_ct) in to_restore {
        if same_process_identity(pid, saved_ct) && set_process_ecoqos_direct(pid, false).is_ok() {
            restored_count += 1;
        }
    }

    store.set_kv(ECOQOS_AUTO_KEY, if enabled { "true" } else { "false" })?;
    cvar.notify_all();
    Ok(restored_count)
}

/// Immediately stops background EcoQoS throttling and restores ALL processes throttled
/// by WinDeck (both automatic and manually pinned). Intended for graceful application exit.
pub fn stop_and_restore() -> usize {
    let (lock, cvar) = shared();
    let mut to_restore: HashMap<u32, Option<u64>> = HashMap::new();
    if let Ok(mut g) = lock.lock() {
        g.enabled = false;
        g.generation = g.generation.wrapping_add(1);
        for (pid, ct) in g.throttled_pids.drain() {
            to_restore.insert(pid, ct);
        }
        for (pid, ct) in g.manual_pids.drain() {
            to_restore.entry(pid).or_insert(ct);
        }
    }
    cvar.notify_all();

    let mut restored = 0usize;
    for (pid, saved_ct) in to_restore {
        if same_process_identity(pid, saved_ct) && set_process_ecoqos_direct(pid, false).is_ok() {
            restored += 1;
        }
    }
    restored
}

pub fn get_ecoqos_snapshot(store: &Store) -> AppResult<EcoQosSnapshot> {
    let whitelist = load_whitelist(store);
    let wl_set: HashSet<String> = whitelist
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();
    let fg = foreground_pid();
    let (auto_enabled, throttled_set) = {
        let (lock, _) = shared();
        let g = lock
            .lock()
            .map_err(|_| AppError::System("EcoQoS 状态锁异常".into()))?;
        (g.enabled, g.throttled_pids.keys().copied().collect::<HashSet<u32>>())
    };

    let mut procs = win_util::list_processes_basic(false);
    procs.sort_by(|a, b| b.working_set_bytes.cmp(&a.working_set_bytes));

    let pid_names: HashMap<u32, String> = procs.iter().map(|p| (p.pid, p.name.clone())).collect();
    let foreground_name = fg.and_then(|id| pid_names.get(&id).cloned());

    let mut items = Vec::new();
    for p in procs.into_iter().take(60) {
        if p.pid <= 4 {
            continue;
        }
        let lower = p.name.to_ascii_lowercase();
        let is_protected = is_protected_process_name(&lower);
        let whitelisted = wl_set.contains(&lower);
        let throttled = throttled_set.contains(&p.pid);
        let is_foreground = fg == Some(p.pid);
        items.push(EcoQosProcessItem {
            pid: p.pid,
            name: p.name,
            working_set_bytes: p.working_set_bytes,
            throttled,
            whitelisted,
            is_protected,
            is_foreground,
        });
    }

    Ok(EcoQosSnapshot {
        auto_enabled,
        foreground_pid: fg,
        foreground_name,
        throttled_count: throttled_set.len(),
        whitelist,
        processes: items,
    })
}

pub struct EcoQosToggleAutoAction;

impl ActionHandler for EcoQosToggleAutoAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "power.ecoqos.toggle_auto".into(),
            module: "power".into(),
            title: "开关后台自动节流（效率模式）".into(),
            description: "自动将非前台后台进程切至 Win11 EcoQoS 效率模式省电降温，前台保持满血；关闭时立即恢复".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({ "enabled": is_auto_enabled() }))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let enabled = input
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled 布尔值".into()))?;
        let cur = is_auto_enabled();
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: if enabled {
                "开启后台进程自动节流（EcoQoS 效率模式）".into()
            } else {
                "关闭后台自动节流并立即恢复已节流进程".into()
            },
            requires_elevation: false,
            risk: RiskLevel::Safe,
            before: json!({ "enabled": cur }),
            after: json!({ "enabled": enabled }),
            changed: cur != enabled,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let enabled = input
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled 布尔值".into()))?;
        let restored = set_auto_enabled(ctx.store, enabled)?;
        let msg = if enabled {
            "已开启后台进程自动节流（前台与白名单进程保持满血）".into()
        } else {
            format!("已关闭后台自动节流，恢复 {restored} 个进程为正常调度")
        };
        Ok((msg, json!({ "enabled": enabled }), false))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let prev = snapshot
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let _ = set_auto_enabled(ctx.store, prev)?;
        Ok((
            format!("已回滚后台自动节流状态为：{}", if prev { "开启" } else { "关闭" }),
            json!({ "enabled": prev }),
            false,
        ))
    }
}

pub struct EcoQosWhitelistSaveAction;

impl ActionHandler for EcoQosWhitelistSaveAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "power.ecoqos.whitelist.save".into(),
            module: "power".into(),
            title: "保存效率模式进程白名单".into(),
            description: "白名单内的进程（如音乐播放器、录屏、远程工具）即使在后台也不会被节流".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({ "whitelist": load_whitelist(ctx.store) }))
    }

    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let next: Vec<String> = serde_json::from_value(
            input
                .get("whitelist")
                .cloned()
                .ok_or_else(|| AppError::InvalidInput("缺少 whitelist 数组".into()))?,
        )?;
        let cur = load_whitelist(ctx.store);
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("更新 EcoQoS 进程白名单（共 {} 项）", next.len()),
            requires_elevation: false,
            risk: RiskLevel::Safe,
            before: json!({ "whitelist": cur }),
            after: json!({ "whitelist": next }),
            changed: cur != next,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let next: Vec<String> = serde_json::from_value(
            input
                .get("whitelist")
                .cloned()
                .ok_or_else(|| AppError::InvalidInput("缺少 whitelist 数组".into()))?,
        )?;
        let saved = save_whitelist_kv(ctx.store, &next)?;
        Ok((
            format!("已保存效率模式白名单（{} 个进程）", saved.len()),
            json!({ "whitelist": saved }),
            false,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let prev: Vec<String> = serde_json::from_value(
            snapshot
                .get("whitelist")
                .cloned()
                .unwrap_or_else(|| json!([])),
        )?;
        let saved = save_whitelist_kv(ctx.store, &prev)?;
        Ok((
            format!("已还原效率模式白名单（{} 个进程）", saved.len()),
            json!({ "whitelist": saved }),
            false,
        ))
    }
}

pub struct EcoQosProcessSetAction;

impl ActionHandler for EcoQosProcessSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "power.ecoqos.process.set".into(),
            module: "power".into(),
            title: "设置单个进程效率模式".into(),
            description: "手动开启或关闭指定进程的 Win11 EcoQoS 节流".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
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
        let enabled = input
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled".into()))?;
        let caller_name = input
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("进程")
            .to_string();
        let live_name = live_process_image_name_checked(pid);
        let display_name = live_name.clone().unwrap_or_else(|| caller_name.clone());
        if pid <= 4
            || pid == std::process::id()
            || is_protected_process_name(&caller_name)
            || live_name.as_deref().map(is_protected_process_name).unwrap_or(false)
        {
            return Err(AppError::InvalidInput(format!(
                "受保护的系统进程 {display_name} (PID {pid}) 禁止手动节流"
            )));
        }
        let create_time = win_util::process_create_time(pid);
        let (was_throttled, was_manual) = shared()
            .0
            .lock()
            .map(|g| (g.throttled_pids.contains_key(&pid), g.manual_pids.contains_key(&pid)))
            .unwrap_or((!enabled, false));
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!(
                "{}进程 {} (PID {}) 的效率模式",
                if enabled { "开启" } else { "关闭" },
                display_name,
                pid
            ),
            requires_elevation: false,
            risk: RiskLevel::Safe,
            before: json!({
                "pid": pid,
                "name": display_name,
                "enabled": was_throttled,
                "wasManual": was_manual,
                "createTime": create_time,
            }),
            after: json!({ "pid": pid, "name": display_name, "enabled": enabled }),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let pid = input
            .get("pid")
            .and_then(Value::as_u64)
            .ok_or_else(|| AppError::InvalidInput("缺少 pid".into()))? as u32;
        let enabled = input
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled".into()))?;
        let caller_name = input
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("进程")
            .to_string();
        let live_name = live_process_image_name_checked(pid);
        let display_name = live_name.clone().unwrap_or_else(|| caller_name.clone());
        if pid <= 4
            || pid == std::process::id()
            || is_protected_process_name(&caller_name)
            || live_name.as_deref().map(is_protected_process_name).unwrap_or(false)
        {
            return Err(AppError::InvalidInput(format!(
                "受保护的系统进程 {display_name} (PID {pid}) 禁止手动节流"
            )));
        }

        let proc_ct = win_util::process_create_time(pid);
        let used_elev = match set_process_ecoqos_direct(pid, enabled) {
            Ok(()) => false,
            Err(AppError::ElevationRequired(_)) => {
                ctx.elevated
                    .execute(ElevatedCommand::SetProcessEcoQos { pid, enabled })?;
                true
            }
            Err(e) => return Err(e),
        };

        let (lock, _) = shared();
        if let Ok(mut g) = lock.lock() {
            if enabled {
                g.throttled_pids.insert(pid, proc_ct);
                g.manual_pids.insert(pid, proc_ct);
            } else {
                g.throttled_pids.remove(&pid);
                g.manual_pids.remove(&pid);
            }
        }

        Ok((
            format!(
                "已{} {} (PID {}) 的效率模式",
                if enabled { "开启" } else { "关闭" },
                display_name,
                pid
            ),
            json!({ "pid": pid, "name": display_name, "enabled": enabled }),
            used_elev,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let pid = snapshot
            .get("pid")
            .and_then(Value::as_u64)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 pid".into()))? as u32;
        if pid <= 4 || pid == std::process::id() {
            return Err(AppError::RollbackUnavailable("快照中的 PID 无效".into()));
        }
        let prev = snapshot
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let was_manual = snapshot
            .get("wasManual")
            .and_then(Value::as_bool)
            .unwrap_or(prev);
        let saved_ct = snapshot.get("createTime").and_then(Value::as_u64);

        if let Some(expected_ct) = saved_ct {
            if win_util::process_create_time(pid) != Some(expected_ct) {
                if let Ok(mut g) = shared().0.lock() {
                    if g.throttled_pids.get(&pid).copied().flatten() == Some(expected_ct) {
                        g.throttled_pids.remove(&pid);
                    }
                    if g.manual_pids.get(&pid).copied().flatten() == Some(expected_ct) {
                        g.manual_pids.remove(&pid);
                    }
                }
                return Ok((
                    format!("原进程 PID {pid} 已退出或 PID 已被复用，已跳过效率模式回滚"),
                    json!({ "pid": pid, "skipped": true }),
                    false,
                ));
            }
        }

        let used_elev = match set_process_ecoqos_direct(pid, prev) {
            Ok(()) => false,
            Err(AppError::ElevationRequired(_)) => {
                ctx.elevated
                    .execute(ElevatedCommand::SetProcessEcoQos { pid, enabled: prev })?;
                true
            }
            Err(e) => return Err(e),
        };

        if let Ok(mut g) = shared().0.lock() {
            if prev {
                g.throttled_pids.insert(pid, saved_ct);
                if was_manual {
                    g.manual_pids.insert(pid, saved_ct);
                } else {
                    g.manual_pids.remove(&pid);
                }
            } else {
                g.throttled_pids.remove(&pid);
                g.manual_pids.remove(&pid);
            }
        }

        Ok((
            format!("已恢复 PID {pid} 效率模式为 {}", if prev { "开启" } else { "关闭" }),
            json!({ "pid": pid, "enabled": prev }),
            used_elev,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_process_ecoqos_rejects_system_and_self_pids() {
        assert!(set_process_ecoqos_direct(0, true).is_err());
        assert!(set_process_ecoqos_direct(4, true).is_err());
        assert!(set_process_ecoqos_direct(std::process::id(), true).is_err());
    }

    #[test]
    fn collect_foreground_family_protects_siblings_and_children() {
        let procs = vec![
            win_util::ProcessBasicInfo {
                pid: 100,
                name: "chrome.exe".into(),
                working_set_bytes: 0,
                private_bytes: 0,
                exe_path: None,
            },
            win_util::ProcessBasicInfo {
                pid: 101,
                name: "chrome.exe".into(),
                working_set_bytes: 0,
                private_bytes: 0,
                exe_path: None,
            },
            win_util::ProcessBasicInfo {
                pid: 200,
                name: "helper.exe".into(),
                working_set_bytes: 0,
                private_bytes: 0,
                exe_path: None,
            },
            win_util::ProcessBasicInfo {
                pid: 300,
                name: "other.exe".into(),
                working_set_bytes: 0,
                private_bytes: 0,
                exe_path: None,
            },
        ];
        let mut ppids = HashMap::new();
        ppids.insert(100, 50);
        ppids.insert(101, 100);
        ppids.insert(200, 101);
        ppids.insert(300, 50);

        let fam = collect_foreground_family(Some(100), &procs, &ppids);
        assert!(fam.contains(&100));
        assert!(fam.contains(&101));
        assert!(fam.contains(&200));
        assert!(!fam.contains(&300));
    }

    #[test]
    fn stop_and_restore_disables_auto_state() {
        {
            let mut g = shared().0.lock().unwrap();
            g.enabled = true;
            g.throttled_pids.clear();
            g.manual_pids.clear();
        }
        let _ = stop_and_restore();
        assert!(!is_auto_enabled());
    }
}
