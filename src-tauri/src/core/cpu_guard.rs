use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chrono::Local;
use parking_lot::{Condvar, Mutex};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::mem_guard;
use crate::core::store::Store;
use crate::core::system_info;
use crate::core::types::{
    default_cpu_whitelist, ActionPreview, ActionSpec, ActiveThrottledGroup, CargoJobsStatus,
    CpuGuardConfig, CpuGuardEvent, CpuGuardStatus, CpuGuardTick, CpuSamplePoint,
    GroupedProcessStat, HookSuspectItem, RiskLevel, StutterDiagnosisSnapshot, StutterFinding,
};
use crate::core::win_util::{self, is_protected_process_name};

pub const CPU_GUARD_CONFIG_KEY: &str = "cpu_guard_config";
pub const CPU_GUARD_EVENTS_KEY: &str = "cpu_guard_events";

const MAX_HISTORY_SAMPLES: usize = 120;
const MAX_EVENTS: usize = 25;
const MAX_LIST_ENTRIES: usize = 96;
const RELEASE_CALM_MS: u64 = 2_000;
const MAX_CARGO_BACKUP_BYTES: usize = 65_536;

pub type CpuTickCallback = Arc<dyn Fn(&CpuGuardTick) + Send + Sync + 'static>;

pub fn logical_core_count() -> u32 {
    std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(4)
        .max(1)
}

pub fn recommended_reserve_cores(cores: u32) -> u32 {
    if cores >= 20 {
        4
    } else if cores >= 12 {
        3
    } else if cores >= 8 {
        2
    } else if cores >= 4 {
        1
    } else {
        0
    }
}

pub fn recommended_cargo_jobs(cores: u32) -> u32 {
    if cores >= 20 {
        cores.saturating_sub(6)
    } else if cores >= 12 {
        cores.saturating_sub(4)
    } else if cores >= 6 {
        cores.saturating_sub(2)
    } else if cores >= 4 {
        cores.saturating_sub(1)
    } else {
        1
    }
}

fn clean_proc_name_list(raw: Vec<String>) -> Vec<String> {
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
            if out.len() >= MAX_LIST_ENTRIES {
                break;
            }
        }
    }
    out
}

pub fn sanitize_config(mut cfg: CpuGuardConfig) -> CpuGuardConfig {
    let cores = logical_core_count();
    cfg.sample_interval_ms = cfg.sample_interval_ms.clamp(500, 5_000);
    cfg.trigger_cpu_percent = cfg.trigger_cpu_percent.clamp(55, 98);
    let max_release = cfg.trigger_cpu_percent.saturating_sub(10).max(30);
    cfg.release_cpu_percent = cfg.release_cpu_percent.clamp(30, max_release);
    cfg.sustain_secs = cfg.sustain_secs.clamp(0, 30);
    cfg.group_min_cpu_percent = cfg.group_min_cpu_percent.clamp(3, 60);
    if !matches!(
        cfg.throttle_mode.as_str(),
        "below_normal" | "ecoqos" | "idle"
    ) {
        cfg.throttle_mode = "below_normal".into();
    }
    let max_reserve = cores.saturating_sub(2).min((usize::BITS - 2) as u32);
    cfg.reserve_cores = cfg.reserve_cores.min(max_reserve);
    cfg.always_throttle_rules = clean_proc_name_list(cfg.always_throttle_rules);
    let wl = clean_proc_name_list(cfg.whitelist);
    cfg.whitelist = if wl.is_empty() {
        default_cpu_whitelist()
    } else {
        wl
    };
    // Ensure a protected critical process cannot be placed into always-throttle rules.
    cfg.always_throttle_rules
        .retain(|n| !is_protected_process_name(n));
    cfg
}

pub fn load_config(store: &Store) -> CpuGuardConfig {
    store
        .get_kv(CPU_GUARD_CONFIG_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<CpuGuardConfig>(&raw).ok())
        .map(sanitize_config)
        .unwrap_or_default()
}

pub fn save_config_to_store(store: &Store, cfg: CpuGuardConfig) -> AppResult<CpuGuardConfig> {
    let clean = sanitize_config(cfg);
    store.set_kv(CPU_GUARD_CONFIG_KEY, &serde_json::to_string(&clean)?)?;
    Ok(clean)
}

fn load_events(store: &Store) -> Vec<CpuGuardEvent> {
    let mut list: Vec<CpuGuardEvent> = store
        .get_kv(CPU_GUARD_EVENTS_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<CpuGuardEvent>>(&raw).ok())
        .unwrap_or_default();
    list.truncate(MAX_EVENTS);
    list
}

fn persist_events(store: &Store, events: &[CpuGuardEvent]) {
    if let Ok(raw) = serde_json::to_string(events) {
        let _ = store.set_kv(CPU_GUARD_EVENTS_KEY, &raw);
    }
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Computes a safe restricted affinity mask that clears the first `reserve_cores` set bits of
/// `system_mask` (reserving the lowest-numbered logical cores — typically fast P-cores on Intel
/// hybrid CPUs — for `dwm.exe`, input threads, and foreground apps) while leaving at least 2 cores.
pub fn compute_affinity_mask(
    orig_proc_mask: usize,
    system_mask: usize,
    reserve_cores: u32,
) -> Option<usize> {
    if reserve_cores == 0 || system_mask == 0 || orig_proc_mask == 0 {
        return None;
    }
    if system_mask.count_ones() <= reserve_cores.saturating_add(1) {
        return None;
    }
    let mut reserved_bits: usize = 0;
    let mut cleared = 0u32;
    for bit in 0..usize::BITS {
        let m = 1usize << bit;
        if (system_mask & m) != 0 {
            reserved_bits |= m;
            cleared += 1;
            if cleared >= reserve_cores {
                break;
            }
        }
    }
    let candidate = orig_proc_mask & !reserved_bits;
    if candidate.count_ones() >= 2 && candidate != orig_proc_mask {
        Some(candidate)
    } else {
        None
    }
}

/// Deterministic hysteresis tracker for ProBalance CPU anti-stutter engagement.
#[derive(Debug, Default, Clone)]
pub struct CpuEngageTracker {
    engaged: bool,
    above_since_ms: Option<u64>,
    below_since_ms: Option<u64>,
}

impl CpuEngageTracker {
    pub fn reset(&mut self) {
        self.engaged = false;
        self.above_since_ms = None;
        self.below_since_ms = None;
    }

    pub fn is_engaged(&self) -> bool {
        self.engaged
    }

    /// Returns `(engaged_now, transitioned_to_engaged, transitioned_to_released, above_sustain_secs)`.
    pub fn evaluate(
        &mut self,
        now_ms: u64,
        cpu_percent: u32,
        cfg: &CpuGuardConfig,
    ) -> (bool, bool, bool, u32) {
        if !cfg.enabled {
            let was = self.engaged;
            self.reset();
            return (false, false, was, 0);
        }
        if !self.engaged {
            self.below_since_ms = None;
            if cpu_percent >= cfg.trigger_cpu_percent {
                let start = *self.above_since_ms.get_or_insert(now_ms);
                let held_ms = now_ms.saturating_sub(start);
                let need_ms = (cfg.sustain_secs as u64).saturating_mul(1000);
                if held_ms >= need_ms {
                    self.engaged = true;
                    self.above_since_ms = None;
                    return (true, true, false, cfg.sustain_secs);
                }
                return (false, false, false, (held_ms / 1000) as u32);
            } else {
                self.above_since_ms = None;
                return (false, false, false, 0);
            }
        } else {
            self.above_since_ms = None;
            if cpu_percent <= cfg.release_cpu_percent {
                let start = *self.below_since_ms.get_or_insert(now_ms);
                if now_ms.saturating_sub(start) >= RELEASE_CALM_MS {
                    self.engaged = false;
                    self.below_since_ms = None;
                    return (false, false, true, 0);
                }
            } else {
                self.below_since_ms = None;
            }
            (true, false, false, 0)
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct SysTimes {
    idle: u64,
    kernel: u64,
    user: u64,
}

fn read_system_times() -> Option<SysTimes> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::GetSystemTimes;
        let to_u64 = |ft: FILETIME| ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
        Some(SysTimes {
            idle: to_u64(idle),
            kernel: to_u64(kernel),
            user: to_u64(user),
        })
    }
    #[cfg(not(windows))]
    None
}

fn calc_sys_cpu(prev: SysTimes, cur: SysTimes) -> (f64, u64) {
    let idle_d = cur.idle.saturating_sub(prev.idle);
    let kernel_d = cur.kernel.saturating_sub(prev.kernel);
    let user_d = cur.user.saturating_sub(prev.user);
    // In Win32 GetSystemTimes, kernel time includes idle time.
    let total_d = kernel_d.saturating_add(user_d);
    if total_d == 0 {
        return (0.0, 0);
    }
    let busy_d = total_d.saturating_sub(idle_d);
    let pct = ((busy_d as f64) / (total_d as f64) * 100.0).clamp(0.0, 100.0);
    (pct, total_d)
}

#[derive(Debug, Clone)]
pub(crate) struct RawProcSample {
    pub pid: u32,
    pub name: String,
    pub create_time: u64,
    pub cpu_time_100ns: u64,
    pub working_set_bytes: u64,
    pub working_set_private_bytes: u64,
    pub commit_bytes: u64,
    pub io_bytes: u64,
}

/// Fast single-syscall snapshot of every Windows process (including PPL `MsMpEng.exe` and
/// `Memory Compression` without requiring `OpenProcess` or elevation).
#[cfg(all(windows, target_pointer_width = "64"))]
fn capture_processes_nt() -> Option<Vec<RawProcSample>> {
    use std::ffi::c_void;
    use std::mem::size_of;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct UnicodeString {
        length: u16,
        maximum_length: u16,
        buffer: *const u16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SystemProcessInfo {
        next_entry_offset: u32,
        number_of_threads: u32,
        working_set_private_size: i64,
        hard_fault_count: u32,
        number_of_threads_high_watermark: u32,
        cycle_time: u64,
        create_time: i64,
        user_time: i64,
        kernel_time: i64,
        image_name: UnicodeString,
        base_priority: i32,
        unique_process_id: usize,
        inherited_from_unique_process_id: usize,
        handle_count: u32,
        session_id: u32,
        unique_process_key: usize,
        peak_virtual_size: usize,
        virtual_size: usize,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_page_count: usize,
        read_operation_count: i64,
        write_operation_count: i64,
        other_operation_count: i64,
        read_transfer_count: i64,
        write_transfer_count: i64,
        other_transfer_count: i64,
    }

    const _: () = assert!(size_of::<SystemProcessInfo>() == 256);
    const SYSTEM_PROCESS_INFORMATION: u32 = 5;
    const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;
    const MAX_BUF_BYTES: usize = 64 * 1024 * 1024;

    #[link(name = "ntdll")]
    extern "system" {
        fn NtQuerySystemInformation(
            system_information_class: u32,
            system_information: *mut c_void,
            system_information_length: u32,
            return_length: *mut u32,
        ) -> i32;
    }

    let mut byte_len: usize = 512 * 1024;
    let mut buf: Vec<u64> = Vec::new();
    let mut ok = false;
    for _ in 0..8 {
        if byte_len > MAX_BUF_BYTES {
            return None;
        }
        let words = byte_len.div_ceil(8);
        buf.resize(words, 0u64);
        let mut needed: u32 = 0;
        let status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_PROCESS_INFORMATION,
                buf.as_mut_ptr().cast::<c_void>(),
                (buf.len() * 8) as u32,
                &mut needed,
            )
        };
        if status == 0 {
            ok = true;
            break;
        }
        if status == STATUS_INFO_LENGTH_MISMATCH {
            let next = (needed as usize).saturating_add(128 * 1024);
            byte_len = next.max(byte_len.saturating_mul(2));
        } else {
            return None;
        }
    }
    if !ok {
        return None;
    }

    let raw_bytes_len = buf.len() * 8;
    let base_ptr = buf.as_ptr().cast::<u8>();
    let base_addr = base_ptr as usize;
    let end_addr = base_addr.saturating_add(raw_bytes_len);

    let mut out = Vec::with_capacity(320);
    let mut offset: usize = 0;
    loop {
        if offset.saturating_add(size_of::<SystemProcessInfo>()) > raw_bytes_len {
            break;
        }
        let info = unsafe {
            std::ptr::read_unaligned(base_ptr.add(offset).cast::<SystemProcessInfo>())
        };
        let pid = info.unique_process_id as u32;
        let name = if pid == 0 {
            "System Idle Process".to_string()
        } else if !info.image_name.buffer.is_null()
            && info.image_name.length > 0
            && (info.image_name.length % 2) == 0
        {
            let s_addr = info.image_name.buffer as usize;
            let s_bytes = info.image_name.length as usize;
            if s_addr >= base_addr && s_addr.saturating_add(s_bytes) <= end_addr {
                let slice = unsafe {
                    std::slice::from_raw_parts(info.image_name.buffer, s_bytes / 2)
                };
                String::from_utf16_lossy(slice)
            } else {
                format!("pid-{pid}")
            }
        } else if pid == 4 {
            "System".to_string()
        } else {
            format!("pid-{pid}")
        };

        let user_t = info.user_time.max(0) as u64;
        let kern_t = info.kernel_time.max(0) as u64;
        let read_b = info.read_transfer_count.max(0) as u64;
        let write_b = info.write_transfer_count.max(0) as u64;
        let ws_priv = info.working_set_private_size.max(0) as u64;
        let commit = if info.pagefile_usage > 0 {
            info.pagefile_usage as u64
        } else {
            info.private_page_count as u64
        };

        out.push(RawProcSample {
            pid,
            name,
            create_time: info.create_time.max(0) as u64,
            cpu_time_100ns: user_t.saturating_add(kern_t),
            working_set_bytes: info.working_set_size as u64,
            working_set_private_bytes: ws_priv,
            commit_bytes: commit,
            io_bytes: read_b.saturating_add(write_b),
        });

        if info.next_entry_offset == 0 {
            break;
        }
        match offset.checked_add(info.next_entry_offset as usize) {
            Some(next) if next > offset && next < raw_bytes_len => offset = next,
            _ => break,
        }
    }
    Some(out)
}

fn capture_processes_fallback() -> Vec<RawProcSample> {
    #[cfg(windows)]
    {
        use std::mem::zeroed;
        use windows::Win32::Foundation::{CloseHandle, FILETIME};
        use windows::Win32::System::Threading::{
            GetProcessIoCounters, GetProcessTimes, OpenProcess, IO_COUNTERS,
            PROCESS_QUERY_LIMITED_INFORMATION,
        };
        let to_u64 = |ft: FILETIME| ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
        let basic = win_util::list_processes_basic(false);
        let mut out = Vec::with_capacity(basic.len());
        for p in basic {
            let mut create_time = 0u64;
            let mut cpu_time = 0u64;
            let mut io_bytes = 0u64;
            if p.pid > 4 {
                if let Ok(h) =
                    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, p.pid) }
                {
                    let (mut cr, mut ex, mut kn, mut us) = (
                        FILETIME::default(),
                        FILETIME::default(),
                        FILETIME::default(),
                        FILETIME::default(),
                    );
                    if unsafe { GetProcessTimes(h, &mut cr, &mut ex, &mut kn, &mut us) }.is_ok() {
                        create_time = to_u64(cr);
                        cpu_time = to_u64(kn).saturating_add(to_u64(us));
                    }
                    let mut io: IO_COUNTERS = unsafe { zeroed() };
                    if unsafe { GetProcessIoCounters(h, &mut io) }.is_ok() {
                        io_bytes = io.ReadTransferCount.saturating_add(io.WriteTransferCount);
                    }
                    unsafe {
                        let _ = CloseHandle(h);
                    }
                }
            }
            out.push(RawProcSample {
                pid: p.pid,
                name: p.name,
                create_time,
                cpu_time_100ns: cpu_time,
                working_set_bytes: p.working_set_bytes,
                working_set_private_bytes: p.private_bytes,
                commit_bytes: p.private_bytes,
                io_bytes,
            });
        }
        out
    }
    #[cfg(not(windows))]
    Vec::new()
}

pub(crate) fn capture_processes() -> (Vec<RawProcSample>, bool) {
    #[cfg(all(windows, target_pointer_width = "64"))]
    if let Some(list) = capture_processes_nt() {
        return (list, true);
    }
    (capture_processes_fallback(), false)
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

fn classify_process_tag(lower_name: &str) -> Option<&'static str> {
    if matches!(
        lower_name,
        "rustc.exe"
            | "cargo.exe"
            | "rust-analyzer.exe"
            | "rust-analyzer-proc-macro-srv.exe"
            | "cl.exe"
            | "link.exe"
            | "lld-link.exe"
            | "lld.exe"
            | "clang.exe"
            | "clang++.exe"
            | "gcc.exe"
            | "g++.exe"
            | "msbuild.exe"
            | "cmake.exe"
            | "ninja.exe"
            | "mspdbsrv.exe"
            | "esbuild.exe"
            | "swc.exe"
            | "tsc.exe"
            | "node.exe"
            | "bun.exe"
            | "deno.exe"
            | "javac.exe"
            | "gradle.exe"
            | "go.exe"
            | "dotnet.exe"
            | "makensis.exe"
            | "ffmpeg.exe"
            | "handbrakecli.exe"
            | "7z.exe"
            | "7zg.exe"
            | "winrar.exe"
    ) {
        return Some("编译/批处理");
    }
    if matches!(
        lower_name,
        "msmpeng.exe" | "mpdefendercoreservice.exe" | "nissrv.exe" | "mpcmdrun.exe"
    ) {
        return Some("杀毒扫描");
    }
    if lower_name == "memory compression" {
        return Some("内存压缩");
    }
    if known_hook_info(lower_name).is_some() {
        return Some("可能含鼠标钩子");
    }
    if matches!(
        lower_name,
        "firefox.exe"
            | "chrome.exe"
            | "msedge.exe"
            | "msedgewebview2.exe"
            | "brave.exe"
            | "arc.exe"
            | "opera.exe"
    ) {
        return Some("浏览器/WebView");
    }
    if matches!(
        lower_name,
        "code.exe"
            | "cursor.exe"
            | "windsurf.exe"
            | "antigravity.exe"
            | "devenv.exe"
            | "idea64.exe"
            | "clion64.exe"
            | "rustrover64.exe"
            | "pycharm64.exe"
            | "webstorm64.exe"
    ) {
        return Some("IDE/编辑器");
    }
    None
}

fn known_hook_info(lower_name: &str) -> Option<(&'static str, &'static str)> {
    match lower_name {
        "gameviewer.exe" | "sunloginclient.exe" | "todesk.exe" | "parsec.exe" | "rustdesk.exe"
        | "teamviewer.exe" | "anydesk.exe" | "moonlight.exe" | "sunshine.exe" => Some((
            "远程控制 / 串流",
            "常挂载全局键鼠钩子以捕获输入；不用远程时可退出，或保持在白名单内防被降权。",
        )),
        "magpie.exe" | "losslessscaling.exe" => Some((
            "窗口缩放 / 补帧",
            "常挂载全局鼠标钩子以映射指针坐标；高 CPU 或内存换页时可能放大鼠标卡顿感。",
        )),
        "quicker.exe" | "snipaste.exe" | "listary.exe" | "utools.exe" | "everything.exe"
        | "xmousebuttoncontrol.exe" | "wgrest.exe" | "strokesplus.net.exe" | "mouseinc.exe" => {
            Some((
                "效率 / 手势 / 截图",
                "常驻监听全局快捷键或鼠标手势；正常开销极低，仅在内存剧烈换页时可能延迟响应。",
            ))
        }
        "lghub_agent.exe" | "razercentral.exe" | "razersynapse3.exe" | "icue.exe"
        | "armourycrate.exe" => Some((
            "外设驱动 / 高回报率",
            "外设管理驻留程序；如开启 1000Hz–4000Hz 鼠标回报率，CPU 满载时中断竞争会更明显。",
        )),
        n if n.starts_with("autohotkey") => Some((
            "脚本热键 (AHK)",
            "自定义脚本通常使用 WH_MOUSE_LL / WH_KEYBOARD_LL 底层钩子。",
        )),
        n if n.starts_with("powertoys") => Some((
            "PowerToys 工具",
            "部分模块（查找鼠标/快捷键映射/FancyZones）会监听全局输入事件。",
        )),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThrottleReason {
    Auto,
    Rule,
}

#[derive(Debug, Clone)]
struct ThrottledRecord {
    name_lower: String,
    display_name: String,
    create_time: u64,
    orig_priority: u32,
    orig_affinity: Option<usize>,
    applied_affinity: bool,
    applied_ecoqos: bool,
    mode: String,
    reason: ThrottleReason,
    last_cpu_pct: f32,
}

enum ApplyOutcome {
    Applied(ThrottledRecord),
    SkippedHighPriority,
    AccessDenied,
    Failed,
}

fn apply_throttle_to_pid(
    pid: u32,
    display_name: &str,
    name_lower: &str,
    create_time: u64,
    mode: &str,
    reserve_cores: u32,
    reason: ThrottleReason,
) -> ApplyOutcome {
    if pid <= 4 || pid == std::process::id() {
        return ApplyOutcome::Failed;
    }
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use std::mem::size_of;
        use windows::Win32::Foundation::{CloseHandle, FILETIME};
        use windows::Win32::System::Threading::{
            GetPriorityClass, GetProcessAffinityMask, GetProcessTimes, OpenProcess,
            ProcessPowerThrottling, SetPriorityClass, SetProcessAffinityMask,
            SetProcessInformation, BELOW_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS,
            IDLE_PRIORITY_CLASS, PROCESS_CREATION_FLAGS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, REALTIME_PRIORITY_CLASS,
        };

        let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION;
        let handle = match unsafe { OpenProcess(access, false, pid) } {
            Ok(h) => h,
            Err(e) => {
                let code = e.code().0 as u32 & 0xFFFF;
                return if code == 5 {
                    ApplyOutcome::AccessDenied
                } else {
                    ApplyOutcome::Failed
                };
            }
        };

        // Guard against PID reuse if we have a known creation timestamp.
        if create_time > 0 {
            let (mut cr, mut ex, mut kn, mut us) = (
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
            );
            if unsafe { GetProcessTimes(handle, &mut cr, &mut ex, &mut kn, &mut us) }.is_ok() {
                let actual_ct = ((cr.dwHighDateTime as u64) << 32) | (cr.dwLowDateTime as u64);
                if actual_ct != 0 && actual_ct != create_time {
                    unsafe {
                        let _ = CloseHandle(handle);
                    }
                    return ApplyOutcome::Failed;
                }
            }
        }

        let orig_prio = unsafe { GetPriorityClass(handle) };
        if orig_prio == 0 {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return ApplyOutcome::Failed;
        }
        // Never touch REALTIME processes; in automatic ProBalance mode also skip HIGH priority.
        if orig_prio == REALTIME_PRIORITY_CLASS.0
            || (reason == ThrottleReason::Auto && orig_prio == HIGH_PRIORITY_CLASS.0)
        {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return ApplyOutcome::SkippedHighPriority;
        }

        let target_prio = match mode {
            "idle" => IDLE_PRIORITY_CLASS,
            _ => BELOW_NORMAL_PRIORITY_CLASS,
        };
        let want_ecoqos = matches!(mode, "ecoqos" | "idle");

        let mut changed_any = false;
        if orig_prio != target_prio.0
            && orig_prio != IDLE_PRIORITY_CLASS.0
            && unsafe { SetPriorityClass(handle, PROCESS_CREATION_FLAGS(target_prio.0)) }.is_ok()
        {
            changed_any = true;
        }

        let mut applied_ecoqos = false;
        if want_ecoqos {
            let state = PROCESS_POWER_THROTTLING_STATE {
                Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
                StateMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            };
            if unsafe {
                SetProcessInformation(
                    handle,
                    ProcessPowerThrottling,
                    (&state as *const PROCESS_POWER_THROTTLING_STATE).cast::<c_void>(),
                    size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
                )
            }
            .is_ok()
            {
                applied_ecoqos = true;
                changed_any = true;
            }
        }

        let mut orig_affinity = None;
        let mut applied_affinity = false;
        if reserve_cores > 0 {
            let mut proc_mask: usize = 0;
            let mut sys_mask: usize = 0;
            if unsafe { GetProcessAffinityMask(handle, &mut proc_mask, &mut sys_mask) }.is_ok() {
                if let Some(new_mask) = compute_affinity_mask(proc_mask, sys_mask, reserve_cores) {
                    if unsafe { SetProcessAffinityMask(handle, new_mask) }.is_ok() {
                        orig_affinity = Some(proc_mask);
                        applied_affinity = true;
                        changed_any = true;
                    }
                }
            }
        }

        unsafe {
            let _ = CloseHandle(handle);
        }

        if changed_any || orig_prio == target_prio.0 {
            ApplyOutcome::Applied(ThrottledRecord {
                name_lower: name_lower.to_string(),
                display_name: display_name.to_string(),
                create_time,
                orig_priority: orig_prio,
                orig_affinity,
                applied_affinity,
                applied_ecoqos,
                mode: mode.to_string(),
                reason,
                last_cpu_pct: 0.0,
            })
        } else {
            ApplyOutcome::Failed
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (
            pid,
            display_name,
            name_lower,
            create_time,
            mode,
            reserve_cores,
            reason,
        );
        ApplyOutcome::Failed
    }
}

fn restore_pid(pid: u32, rec: &ThrottledRecord) {
    if pid <= 4 || pid == std::process::id() {
        return;
    }
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use std::mem::size_of;
        use windows::Win32::Foundation::{CloseHandle, FILETIME};
        use windows::Win32::System::Threading::{
            GetProcessTimes, OpenProcess, ProcessPowerThrottling, SetPriorityClass,
            SetProcessAffinityMask, SetProcessInformation, PROCESS_CREATION_FLAGS,
            PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_STATE,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION,
        };
        let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION;
        let Ok(handle) = (unsafe { OpenProcess(access, false, pid) }) else {
            return;
        };
        // Never restore an unrelated process if Windows reused this PID.
        if rec.create_time > 0 {
            let (mut cr, mut ex, mut kn, mut us) = (
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
            );
            if unsafe { GetProcessTimes(handle, &mut cr, &mut ex, &mut kn, &mut us) }.is_ok() {
                let actual_ct = ((cr.dwHighDateTime as u64) << 32) | (cr.dwLowDateTime as u64);
                if actual_ct != 0 && actual_ct != rec.create_time {
                    unsafe {
                        let _ = CloseHandle(handle);
                    }
                    return;
                }
            }
        }
        if rec.applied_ecoqos {
            let state = PROCESS_POWER_THROTTLING_STATE {
                Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                ControlMask: 0,
                StateMask: 0,
            };
            let _ = unsafe {
                SetProcessInformation(
                    handle,
                    ProcessPowerThrottling,
                    (&state as *const PROCESS_POWER_THROTTLING_STATE).cast::<c_void>(),
                    size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
                )
            };
        }
        if let Some(orig_mask) = rec.orig_affinity {
            let _ = unsafe { SetProcessAffinityMask(handle, orig_mask) };
        }
        if rec.orig_priority != 0 {
            let _ = unsafe { SetPriorityClass(handle, PROCESS_CREATION_FLAGS(rec.orig_priority)) };
        }
        unsafe {
            let _ = CloseHandle(handle);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, rec);
    }
}

fn summarize_active_groups(throttled: &HashMap<u32, ThrottledRecord>) -> Vec<ActiveThrottledGroup> {
    let mut by_name: HashMap<String, ActiveThrottledGroup> = HashMap::new();
    for rec in throttled.values() {
        let entry = by_name
            .entry(rec.name_lower.clone())
            .or_insert_with(|| ActiveThrottledGroup {
                name: rec.display_name.clone(),
                pid_count: 0,
                cpu_percent: 0.0,
                reason: match rec.reason {
                    ThrottleReason::Rule => "rule".into(),
                    ThrottleReason::Auto => "auto".into(),
                },
                mode: rec.mode.clone(),
                affinity_limited: false,
            });
        entry.pid_count += 1;
        entry.cpu_percent += rec.last_cpu_pct;
        if rec.reason == ThrottleReason::Rule {
            entry.reason = "rule".into();
        }
        if rec.applied_affinity {
            entry.affinity_limited = true;
        }
    }
    let mut out: Vec<ActiveThrottledGroup> = by_name.into_values().collect();
    for g in &mut out {
        g.cpu_percent = (g.cpu_percent * 10.0).round() / 10.0;
    }
    out.sort_by(|a, b| {
        b.cpu_percent
            .partial_cmp(&a.cpu_percent)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.pid_count.cmp(&a.pid_count))
    });
    out
}

fn current_commit_ratio_pct() -> u32 {
    let m = mem_guard::sample_memory_point();
    if m.total_bytes == 0 {
        return 0;
    }
    ((m.commit_bytes as f64 / m.total_bytes as f64) * 100.0).round() as u32
}

struct GuardState {
    config: CpuGuardConfig,
    tracker: CpuEngageTracker,
    above_sustain_secs: u32,
    throttled: HashMap<u32, ThrottledRecord>,
    skipped_elevated_pids: u32,
    total_interventions: u64,
    current: CpuSamplePoint,
    samples: VecDeque<CpuSamplePoint>,
    events: Vec<CpuGuardEvent>,
    config_epoch: u64,
}

struct Inner {
    store: Arc<Store>,
    state: Mutex<GuardState>,
    cvar: Condvar,
    stop: AtomicBool,
    tick_cb: Mutex<Option<CpuTickCallback>>,
}

/// Pure-Rust continuous smart CPU anti-stutter guard (ProBalance + optional P-core reservation).
/// Parks completely on a `Condvar` when disabled (zero wakeups, zero CPU overhead).
/// Restores all throttled processes on release, disable, or clean shutdown.
pub struct CpuGuard {
    inner: Arc<Inner>,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl CpuGuard {
    pub fn new(store: Arc<Store>) -> Arc<Self> {
        let cfg = load_config(&store);
        let events = load_events(&store);
        let total_interventions = events
            .iter()
            .filter(|e| e.kind == "engage" || e.kind == "rule")
            .count() as u64;
        let initial_pt = CpuSamplePoint {
            ts_ms: now_unix_ms(),
            cpu_percent: 0,
            engaged: false,
            throttled_count: 0,
            commit_ratio_pct: current_commit_ratio_pct(),
        };
        let inner = Arc::new(Inner {
            store,
            state: Mutex::new(GuardState {
                config: cfg,
                tracker: CpuEngageTracker::default(),
                above_sustain_secs: 0,
                throttled: HashMap::new(),
                skipped_elevated_pids: 0,
                total_interventions,
                current: initial_pt,
                samples: VecDeque::with_capacity(MAX_HISTORY_SAMPLES + 1),
                events,
                config_epoch: 0,
            }),
            cvar: Condvar::new(),
            stop: AtomicBool::new(false),
            tick_cb: Mutex::new(None),
        });
        let worker_inner = inner.clone();
        let handle = std::thread::Builder::new()
            .name("windeck-cpu-guard".into())
            .spawn(move || run_worker(worker_inner))
            .ok();
        Arc::new(Self {
            inner,
            worker: Mutex::new(handle),
        })
    }

    pub fn set_tick_callback(&self, cb: CpuTickCallback) {
        *self.inner.tick_cb.lock() = Some(cb);
    }

    pub fn config_snapshot(&self) -> CpuGuardConfig {
        self.inner.state.lock().config.clone()
    }

    pub fn throttled_pid_set(&self) -> HashSet<u32> {
        self.inner.state.lock().throttled.keys().copied().collect()
    }

    pub fn status(&self) -> CpuGuardStatus {
        let cores = logical_core_count();
        let g = self.inner.state.lock();
        CpuGuardStatus {
            config: g.config.clone(),
            running: g.config.enabled && !self.inner.stop.load(Ordering::Acquire),
            engaged: g.tracker.is_engaged(),
            logical_cores: cores,
            recommended_reserve_cores: recommended_reserve_cores(cores),
            is_self_elevated: system_info::is_current_process_elevated(),
            above_sustain_secs: g.above_sustain_secs,
            active_throttled_pids: g.throttled.len() as u32,
            skipped_elevated_pids: g.skipped_elevated_pids,
            active_groups: summarize_active_groups(&g.throttled),
            total_interventions: g.total_interventions,
            current: g.current.clone(),
            samples: g.samples.iter().cloned().collect(),
            events: g.events.clone(),
        }
    }

    pub fn update_config(&self, cfg: CpuGuardConfig) -> AppResult<CpuGuardStatus> {
        let saved = save_config_to_store(&self.inner.store, cfg)?;
        let to_restore: Vec<(u32, ThrottledRecord)> = {
            let mut g = self.inner.state.lock();
            let mode_or_cores_changed = g.config.throttle_mode != saved.throttle_mode
                || g.config.reserve_cores != saved.reserve_cores;
            g.config = saved.clone();
            g.config_epoch = g.config_epoch.wrapping_add(1);
            if !saved.enabled || mode_or_cores_changed {
                if !saved.enabled {
                    g.tracker.reset();
                    g.above_sustain_secs = 0;
                    g.skipped_elevated_pids = 0;
                    g.current.engaged = false;
                    g.current.throttled_count = 0;
                }
                g.throttled.drain().collect()
            } else {
                let wl: HashSet<String> = saved.whitelist.iter().cloned().collect();
                let rules: HashSet<String> = saved.always_throttle_rules.iter().cloned().collect();
                let engaged = g.tracker.is_engaged();
                let drop_pids: Vec<u32> = g
                    .throttled
                    .iter()
                    .filter(|(_, r)| {
                        wl.contains(&r.name_lower)
                            || (r.reason == ThrottleReason::Rule
                                && !rules.contains(&r.name_lower)
                                && !engaged)
                    })
                    .map(|(pid, _)| *pid)
                    .collect();
                let mut released = Vec::with_capacity(drop_pids.len());
                for pid in drop_pids {
                    if let Some(rec) = g.throttled.remove(&pid) {
                        released.push((pid, rec));
                    }
                }
                released
            }
        };
        for (pid, rec) in to_restore {
            restore_pid(pid, &rec);
        }
        self.inner.cvar.notify_all();
        Ok(self.status())
    }

    pub fn toggle_enabled(&self, enabled: bool) -> AppResult<CpuGuardStatus> {
        let mut cfg = self.config_snapshot();
        cfg.enabled = enabled;
        self.update_config(cfg)
    }

    /// Manually releases all currently throttled processes immediately (e.g. "立即全部恢复").
    pub fn release_all_now(&self) -> u32 {
        let to_restore: Vec<(u32, ThrottledRecord)> = {
            let mut g = self.inner.state.lock();
            g.tracker.reset();
            g.above_sustain_secs = 0;
            g.current.engaged = false;
            g.current.throttled_count = 0;
            g.throttled.drain().collect()
        };
        let count = to_restore.len() as u32;
        for (pid, rec) in to_restore {
            restore_pid(pid, &rec);
        }
        count
    }

    pub fn clear_events(&self) -> AppResult<()> {
        let mut g = self.inner.state.lock();
        g.events.clear();
        persist_events(&self.inner.store, &g.events);
        Ok(())
    }

    /// Cleanly stops the background worker (joining it first so no mid-scan throttle is orphaned)
    /// and then restores every throttled process's original Windows priority, EcoQoS state, and CPU affinity mask.
    pub fn stop(&self) {
        self.inner.stop.store(true, Ordering::Release);
        self.inner.cvar.notify_all();
        if let Some(handle) = self.worker.lock().take() {
            if handle.thread().id() != std::thread::current().id() {
                let _ = handle.join();
            }
        }
        let _ = self.release_all_now();
    }
}

fn push_event(store: &Store, g: &mut GuardState, ev: CpuGuardEvent) {
    g.events.insert(0, ev);
    g.events.truncate(MAX_EVENTS);
    persist_events(store, &g.events);
}

fn mode_label_zh(mode: &str) -> &'static str {
    match mode {
        "idle" => "低优先级+EcoQoS",
        "ecoqos" => "低于正常+EcoQoS",
        _ => "低于正常优先级",
    }
}

fn run_worker(inner: Arc<Inner>) {
    let mut prev_sys: Option<SysTimes> = None;
    let mut prev_procs: HashMap<u32, (u64, u64)> = HashMap::new(); // pid -> (create_time, cpu_100ns)
    let mut prev_wall_ft: u64 = 0;
    let mut last_epoch: u64 = 0;
    let mut last_rule_event_ms: u64 = 0;
    let mut tick_count: u64 = 0;

    loop {
        let (cfg, epoch) = {
            let mut g = inner.state.lock();
            while !g.config.enabled && !inner.stop.load(Ordering::Acquire) {
                prev_sys = None;
                prev_procs.clear();
                inner.cvar.wait(&mut g);
            }
            if inner.stop.load(Ordering::Acquire) {
                break;
            }
            (g.config.clone(), g.config_epoch)
        };

        if epoch != last_epoch {
            last_epoch = epoch;
        }

        let Some(cur_sys) = read_system_times() else {
            let mut g = inner.state.lock();
            let _ = inner.cvar.wait_for(&mut g, Duration::from_millis(1000));
            continue;
        };

        let Some(p_sys) = prev_sys.replace(cur_sys) else {
            // Prime baseline before first delta tick.
            prev_wall_ft = win_util::current_windows_filetime();
            if !cfg.always_throttle_rules.is_empty() {
                let (snap, _) = capture_processes();
                prev_procs = snap
                    .into_iter()
                    .map(|p| (p.pid, (p.create_time, p.cpu_time_100ns)))
                    .collect();
            }
            let mut g = inner.state.lock();
            let _ = inner
                .cvar
                .wait_for(&mut g, Duration::from_millis(cfg.sample_interval_ms.min(500) as u64));
            continue;
        };

        let now_ms = now_unix_ms();
        let cur_wall_ft = win_util::current_windows_filetime();
        let (cpu_f64, sys_total_d) = calc_sys_cpu(p_sys, cur_sys);
        let cpu_pct = cpu_f64.round().clamp(0.0, 100.0) as u32;
        tick_count = tick_count.wrapping_add(1);

        let (has_throttled, was_engaged) = {
            let g = inner.state.lock();
            (!g.throttled.is_empty(), g.tracker.is_engaged())
        };

        // Microsecond idle fast-path: skip process enumeration when calm & no persistent rules active.
        let warm_margin = cfg.trigger_cpu_percent.saturating_sub(15);
        let need_proc_scan = cpu_pct >= warm_margin
            || was_engaged
            || has_throttled
            || !cfg.always_throttle_rules.is_empty();

        let (engaged, became_engaged, became_released, above_secs) = {
            let mut g = inner.state.lock();
            let res = g.tracker.evaluate(now_ms, cpu_pct, &cfg);
            g.above_sustain_secs = res.3;
            res
        };

        let mut new_event: Option<CpuGuardEvent> = None;
        let mut skipped_elev: u32 = 0;

        if need_proc_scan && !inner.stop.load(Ordering::Acquire) {
            let (procs, _) = capture_processes();
            let fg_pid = if cfg.protect_foreground {
                foreground_pid()
            } else {
                None
            };
            let self_pid = std::process::id();
            let wl_set: HashSet<&str> = cfg.whitelist.iter().map(String::as_str).collect();
            let rule_set: HashSet<&str> =
                cfg.always_throttle_rules.iter().map(String::as_str).collect();

            // Resolve foreground image name so multi-process UI apps (browsers/IDEs) stay smooth.
            let fg_name_lower: Option<String> = fg_pid.and_then(|fp| {
                procs
                    .iter()
                    .find(|p| p.pid == fp)
                    .map(|p| p.name.to_ascii_lowercase())
            });

            let mut alive_pids: HashSet<u32> = HashSet::with_capacity(procs.len());
            let mut next_prev: HashMap<u32, (u64, u64)> = HashMap::with_capacity(procs.len());
            let mut per_pid_cpu: HashMap<u32, f32> = HashMap::with_capacity(procs.len());
            let mut group_cpu: HashMap<String, f32> = HashMap::new();

            for p in &procs {
                alive_pids.insert(p.pid);
                next_prev.insert(p.pid, (p.create_time, p.cpu_time_100ns));
                if p.pid <= 4 || sys_total_d == 0 {
                    continue;
                }
                let delta = match prev_procs.get(&p.pid) {
                    Some(&(old_ct, old_cpu)) if old_ct == p.create_time => {
                        p.cpu_time_100ns.saturating_sub(old_cpu)
                    }
                    _ if p.create_time >= prev_wall_ft && prev_wall_ft > 0 => {
                        // Brand-new short-lived process spawned during this sample window (e.g. rustc.exe).
                        p.cpu_time_100ns.min(sys_total_d)
                    }
                    _ => 0,
                };
                let pct = ((delta as f64 / sys_total_d as f64) * 100.0).clamp(0.0, 100.0) as f32;
                per_pid_cpu.insert(p.pid, pct);
                let lower = p.name.to_ascii_lowercase();
                *group_cpu.entry(lower).or_insert(0.0) += pct;
            }
            prev_procs = next_prev;

            // Prune exited PIDs and release auto-throttled or newly foregrounded PIDs.
            let mut to_restore: Vec<(u32, ThrottledRecord)> = Vec::new();
            let mut released_group_names: Vec<String> = Vec::new();
            {
                let mut g = inner.state.lock();
                g.throttled.retain(|pid, _| alive_pids.contains(pid));
                let mut drop_list: Vec<u32> = Vec::new();
                for (&pid, rec) in g.throttled.iter_mut() {
                    rec.last_cpu_pct = per_pid_cpu.get(&pid).copied().unwrap_or(0.0);
                    let is_fg = fg_pid == Some(pid)
                        || (rec.reason == ThrottleReason::Auto
                            && fg_name_lower.as_deref() == Some(rec.name_lower.as_str()));
                    let is_wl = wl_set.contains(rec.name_lower.as_str())
                        || is_protected_process_name(&rec.name_lower);
                    let release_auto = !engaged && rec.reason == ThrottleReason::Auto;
                    if is_fg || is_wl || release_auto {
                        drop_list.push(pid);
                    }
                }
                for pid in drop_list {
                    if let Some(rec) = g.throttled.remove(&pid) {
                        if !released_group_names.contains(&rec.display_name) {
                            released_group_names.push(rec.display_name.clone());
                        }
                        to_restore.push((pid, rec));
                    }
                }
            }
            let restored_count = to_restore.len() as u32;
            for (pid, rec) in to_restore {
                restore_pid(pid, &rec);
            }
            if became_released && restored_count > 0 {
                let mut g = inner.state.lock();
                let ev = CpuGuardEvent {
                    id: Uuid::new_v4().to_string(),
                    timestamp: Local::now().format("%H:%M:%S").to_string(),
                    kind: "release".into(),
                    cpu_percent: cpu_pct,
                    summary: format!(
                        "CPU 回落至 {cpu_pct}%，已自动恢复 {restored_count} 个进程原始调度"
                    ),
                    groups: released_group_names.into_iter().take(6).collect(),
                    affected_pids: restored_count,
                    reserved_cores: 0,
                    mode: cfg.throttle_mode.clone(),
                };
                push_event(&inner.store, &mut g, ev.clone());
                new_event = Some(ev);
            }

            // Decide which groups qualify for automatic ProBalance throttling when engaged.
            let mut auto_target_groups: HashSet<String> = HashSet::new();
            if engaged {
                let min_g = cfg.group_min_cpu_percent as f32;
                let mut ranked: Vec<(String, f32)> = group_cpu
                    .iter()
                    .filter(|(lower, _)| {
                        !is_protected_process_name(lower)
                            && !wl_set.contains(lower.as_str())
                            && fg_name_lower.as_deref() != Some(lower.as_str())
                    })
                    .map(|(k, &v)| (k.clone(), v))
                    .collect();
                ranked.sort_by(|a, b| {
                    b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal)
                });
                for (name, sum_pct) in &ranked {
                    if *sum_pct >= min_g {
                        auto_target_groups.insert(name.clone());
                    }
                }
                // Fallback when total CPU is pegged across many medium processes: throttle top 2 hogs >= 6%.
                if auto_target_groups.is_empty() {
                    let floor = (min_g * 0.5).max(5.0);
                    for (name, sum_pct) in ranked.into_iter().take(2) {
                        if sum_pct >= floor {
                            auto_target_groups.insert(name);
                        }
                    }
                }
            }

            // Identify already-tracked PIDs before performing Win32 handle calls outside the lock.
            let already_tracked: HashSet<u32> = {
                let g = inner.state.lock();
                g.throttled.keys().copied().collect()
            };

            let mut newly_applied_auto: Vec<(u32, ThrottledRecord)> = Vec::new();
            let mut newly_applied_rule: Vec<(u32, ThrottledRecord)> = Vec::new();

            for p in &procs {
                if p.pid <= 4 || p.pid == self_pid || already_tracked.contains(&p.pid) {
                    continue;
                }
                let lower = p.name.to_ascii_lowercase();
                if is_protected_process_name(&lower) || wl_set.contains(lower.as_str()) {
                    continue;
                }
                if fg_pid == Some(p.pid) {
                    continue;
                }
                let reason = if rule_set.contains(lower.as_str()) {
                    ThrottleReason::Rule
                } else if engaged
                    && auto_target_groups.contains(&lower)
                    && fg_name_lower.as_deref() != Some(lower.as_str())
                {
                    ThrottleReason::Auto
                } else {
                    continue;
                };

                match apply_throttle_to_pid(
                    p.pid,
                    &p.name,
                    &lower,
                    p.create_time,
                    &cfg.throttle_mode,
                    cfg.reserve_cores,
                    reason,
                ) {
                    ApplyOutcome::Applied(mut rec) => {
                        rec.last_cpu_pct = per_pid_cpu.get(&p.pid).copied().unwrap_or(0.0);
                        match reason {
                            ThrottleReason::Auto => newly_applied_auto.push((p.pid, rec)),
                            ThrottleReason::Rule => newly_applied_rule.push((p.pid, rec)),
                        }
                    }
                    ApplyOutcome::AccessDenied => {
                        skipped_elev += 1;
                    }
                    ApplyOutcome::SkippedHighPriority | ApplyOutcome::Failed => {}
                }
            }

            let auto_added = newly_applied_auto.len() as u32;
            let rule_added = newly_applied_rule.len() as u32;
            let mut auto_names: Vec<String> = Vec::new();
            for (_, r) in &newly_applied_auto {
                if !auto_names.contains(&r.display_name) {
                    auto_names.push(r.display_name.clone());
                }
            }
            let mut rule_names: Vec<String> = Vec::new();
            for (_, r) in &newly_applied_rule {
                if !rule_names.contains(&r.display_name) {
                    rule_names.push(r.display_name.clone());
                }
            }

            {
                let mut g = inner.state.lock();
                if !inner.stop.load(Ordering::Acquire)
                    && g.config.enabled
                    && g.config_epoch == epoch
                {
                    for (pid, rec) in newly_applied_auto {
                        g.throttled.insert(pid, rec);
                    }
                    for (pid, rec) in newly_applied_rule {
                        g.throttled.insert(pid, rec);
                    }
                    g.skipped_elevated_pids = skipped_elev;

                    if (became_engaged && !g.throttled.is_empty()) || (engaged && auto_added > 0) {
                        g.total_interventions += 1;
                        let total_now = g.throttled.len() as u32;
                        let show_groups = if !auto_names.is_empty() {
                            auto_names
                        } else {
                            summarize_active_groups(&g.throttled)
                                .into_iter()
                                .map(|x| x.name)
                                .collect()
                        };
                        let aff_hint = if cfg.reserve_cores > 0 {
                            format!("并预留 {} 核给桌面/鼠标", cfg.reserve_cores)
                        } else {
                            "未改核心亲和性".into()
                        };
                        let ev = CpuGuardEvent {
                            id: Uuid::new_v4().to_string(),
                            timestamp: Local::now().format("%H:%M:%S").to_string(),
                            kind: "engage".into(),
                            cpu_percent: cpu_pct,
                            summary: format!(
                                "CPU 达 {cpu_pct}%，已按「{}」限流 {total_now} 个后台进程（{aff_hint}）",
                                mode_label_zh(&cfg.throttle_mode)
                            ),
                            groups: show_groups.into_iter().take(6).collect(),
                            affected_pids: if auto_added > 0 { auto_added } else { total_now },
                            reserved_cores: cfg.reserve_cores,
                            mode: cfg.throttle_mode.clone(),
                        };
                        push_event(&inner.store, &mut g, ev.clone());
                        new_event = Some(ev);
                    } else if rule_added > 0 && now_ms.saturating_sub(last_rule_event_ms) >= 15_000 {
                        last_rule_event_ms = now_ms;
                        g.total_interventions += 1;
                        let ev = CpuGuardEvent {
                            id: Uuid::new_v4().to_string(),
                            timestamp: Local::now().format("%H:%M:%S").to_string(),
                            kind: "rule".into(),
                            cpu_percent: cpu_pct,
                            summary: format!(
                                "命中常驻限流规则：已接管 {rule_added} 个新启动进程（{}）",
                                mode_label_zh(&cfg.throttle_mode)
                            ),
                            groups: rule_names.into_iter().take(6).collect(),
                            affected_pids: rule_added,
                            reserved_cores: cfg.reserve_cores,
                            mode: cfg.throttle_mode.clone(),
                        };
                        push_event(&inner.store, &mut g, ev.clone());
                        new_event = Some(ev);
                    }
                } else {
                    // Guard was turned off mid-scan; immediately roll back what we just touched.
                    drop(g);
                    for (pid, rec) in newly_applied_auto {
                        restore_pid(pid, &rec);
                    }
                    for (pid, rec) in newly_applied_rule {
                        restore_pid(pid, &rec);
                    }
                }
            }
        } else {
            prev_procs.clear();
            let mut g = inner.state.lock();
            g.skipped_elevated_pids = 0;
        }
        prev_wall_ft = cur_wall_ft;

        // Refresh commit ratio every 3 ticks (still microseconds via GetPerformanceInfo).
        let commit_ratio_pct = if tick_count % 3 == 1 {
            current_commit_ratio_pct()
        } else {
            inner.state.lock().current.commit_ratio_pct
        };

        let tick_payload = {
            let mut g = inner.state.lock();
            let pt = CpuSamplePoint {
                ts_ms: now_ms,
                cpu_percent: cpu_pct,
                engaged,
                throttled_count: g.throttled.len() as u32,
                commit_ratio_pct,
            };
            g.current = pt.clone();
            if g.samples.len() >= MAX_HISTORY_SAMPLES {
                g.samples.pop_front();
            }
            g.samples.push_back(pt.clone());
            CpuGuardTick {
                running: g.config.enabled && !inner.stop.load(Ordering::Acquire),
                engaged,
                above_sustain_secs: above_secs,
                active_throttled_pids: g.throttled.len() as u32,
                skipped_elevated_pids: g.skipped_elevated_pids,
                active_groups: summarize_active_groups(&g.throttled),
                total_interventions: g.total_interventions,
                current: pt,
                new_event,
            }
        };

        if let Some(cb) = inner.tick_cb.lock().clone() {
            cb(&tick_payload);
        }

        let wait_ms = {
            let g = inner.state.lock();
            g.config.sample_interval_ms.clamp(500, 5_000) as u64
        };
        let mut g = inner.state.lock();
        if g.config.enabled && !inner.stop.load(Ordering::Acquire) {
            let _ = inner.cvar.wait_for(&mut g, Duration::from_millis(wait_ms));
        }
    }
}

/// On-demand pure-Win32 stutter culprit diagnosis (~450 ms real delta sample, zero PowerShell).
/// Aggregates multi-instance processes (e.g. `24× rustc.exe`, `32× msedgewebview2.exe`), reads
/// `Memory Compression` and `MsMpEng.exe` via `NtQuerySystemInformation`, checks known global
/// mouse-hook software, and evaluates Memory Guard anti-thrashing settings.
pub fn diagnose_stutter_snapshot(
    store: &Store,
    cpu_guard: &CpuGuard,
    window_ms: u32,
) -> AppResult<StutterDiagnosisSnapshot> {
    let win_ms = window_ms.clamp(250, 1_500);
    let cores = logical_core_count();
    let cfg = cpu_guard.config_snapshot();
    let throttled_set = cpu_guard.throttled_pid_set();
    let wl_set: HashSet<&str> = cfg.whitelist.iter().map(String::as_str).collect();
    let rule_set: HashSet<&str> = cfg.always_throttle_rules.iter().map(String::as_str).collect();

    let t0 = Instant::now();
    let ft0 = win_util::current_windows_filetime();
    let sys0 = read_system_times().unwrap_or_default();
    let (p0, _) = capture_processes();

    std::thread::sleep(Duration::from_millis(win_ms as u64));

    let sys1 = read_system_times().unwrap_or_default();
    let (p1, used_nt) = capture_processes();
    let elapsed_ms = t0.elapsed().as_millis().max(1) as u64;
    let elapsed_secs = (elapsed_ms as f64) / 1000.0;
    let (total_cpu_f64, sys_total_d) = calc_sys_cpu(sys0, sys1);

    let prev_map: HashMap<u32, (u64, u64, u64)> = p0
        .into_iter()
        .map(|p| (p.pid, (p.create_time, p.cpu_time_100ns, p.io_bytes)))
        .collect();

    let mut compressed_bytes = 0u64;
    let proc_count = p1.iter().filter(|p| p.pid > 0).count() as u32;

    struct GroupAcc {
        display: String,
        count: u32,
        pids: Vec<u32>,
        cpu_sum: f64,
        ws_sum: u64,
        commit_sum: u64,
        io_delta: u64,
        any_throttled: bool,
    }
    let mut groups: HashMap<String, GroupAcc> = HashMap::new();

    for p in p1 {
        if p.pid == 0 {
            continue;
        }
        let lower = p.name.to_ascii_lowercase();
        if lower == "memory compression" {
            compressed_bytes = if p.working_set_private_bytes > 0 {
                p.working_set_private_bytes
            } else {
                p.working_set_bytes
            };
        }

        let (cpu_d, io_d) = match prev_map.get(&p.pid) {
            Some(&(old_ct, old_cpu, old_io)) if old_ct == p.create_time => (
                p.cpu_time_100ns.saturating_sub(old_cpu),
                p.io_bytes.saturating_sub(old_io),
            ),
            _ if p.create_time >= ft0 && ft0 > 0 => (p.cpu_time_100ns.min(sys_total_d), p.io_bytes),
            _ => (0, 0),
        };
        let cpu_pct = if sys_total_d > 0 {
            ((cpu_d as f64 / sys_total_d as f64) * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };

        let acc = groups.entry(lower).or_insert_with(|| GroupAcc {
            display: p.name.clone(),
            count: 0,
            pids: Vec::new(),
            cpu_sum: 0.0,
            ws_sum: 0,
            commit_sum: 0,
            io_delta: 0,
            any_throttled: false,
        });
        acc.count += 1;
        if acc.pids.len() < 32 {
            acc.pids.push(p.pid);
        }
        acc.cpu_sum += cpu_pct;
        acc.ws_sum = acc.ws_sum.saturating_add(p.working_set_bytes);
        acc.commit_sum = acc.commit_sum.saturating_add(p.commit_bytes);
        acc.io_delta = acc.io_delta.saturating_add(io_d);
        if throttled_set.contains(&p.pid) {
            acc.any_throttled = true;
        }
    }

    let mut hook_suspects: Vec<HookSuspectItem> = Vec::new();
    let mut all_stats: Vec<GroupedProcessStat> = Vec::with_capacity(groups.len());
    for (lower, acc) in groups {
        if let Some((cat, note)) = known_hook_info(&lower) {
            hook_suspects.push(HookSuspectItem {
                name: acc.display.clone(),
                instance_count: acc.count,
                category: cat.into(),
                note: note.into(),
                working_set_bytes: acc.ws_sum,
                whitelisted: wl_set.contains(lower.as_str()),
            });
        }
        all_stats.push(GroupedProcessStat {
            name: acc.display,
            instance_count: acc.count,
            pids: acc.pids,
            cpu_percent: ((acc.cpu_sum * 10.0).round() / 10.0) as f32,
            working_set_bytes: acc.ws_sum,
            commit_bytes: acc.commit_sum,
            io_bytes_per_sec: ((acc.io_delta as f64) / elapsed_secs).round() as u64,
            is_protected: is_protected_process_name(&lower),
            is_throttled: acc.any_throttled,
            is_whitelisted: wl_set.contains(lower.as_str()),
            is_rule_target: rule_set.contains(lower.as_str()),
            tag: classify_process_tag(&lower).map(str::to_string),
        });
    }
    hook_suspects.sort_by(|a, b| b.working_set_bytes.cmp(&a.working_set_bytes));

    // Keep union of top CPU, top commit, top working set, and top I/O groups (max 40 rows).
    let mut keep_names: HashSet<String> = HashSet::new();
    let mut idx_cpu: Vec<usize> = (0..all_stats.len()).collect();
    idx_cpu.sort_by(|&a, &b| {
        all_stats[b]
            .cpu_percent
            .partial_cmp(&all_stats[a].cpu_percent)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| all_stats[b].commit_bytes.cmp(&all_stats[a].commit_bytes))
    });
    for &i in idx_cpu.iter().take(20) {
        keep_names.insert(all_stats[i].name.to_ascii_lowercase());
    }
    let mut idx_commit: Vec<usize> = (0..all_stats.len()).collect();
    idx_commit.sort_by(|&a, &b| all_stats[b].commit_bytes.cmp(&all_stats[a].commit_bytes));
    for &i in idx_commit.iter().take(15) {
        keep_names.insert(all_stats[i].name.to_ascii_lowercase());
    }
    let mut idx_io: Vec<usize> = (0..all_stats.len()).collect();
    idx_io.sort_by(|&a, &b| all_stats[b].io_bytes_per_sec.cmp(&all_stats[a].io_bytes_per_sec));
    for &i in idx_io.iter().take(10) {
        if all_stats[i].io_bytes_per_sec > 0 {
            keep_names.insert(all_stats[i].name.to_ascii_lowercase());
        }
    }
    let mut grouped_processes: Vec<GroupedProcessStat> = all_stats
        .into_iter()
        .filter(|g| keep_names.contains(&g.name.to_ascii_lowercase()))
        .collect();
    grouped_processes.sort_by(|a, b| {
        b.cpu_percent
            .partial_cmp(&a.cpu_percent)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.commit_bytes.cmp(&a.commit_bytes))
    });
    grouped_processes.truncate(40);

    let mem = mem_guard::sample_memory_point();
    let commit_ratio = if mem.total_bytes > 0 {
        (mem.commit_bytes as f64 / mem.total_bytes as f64) as f32
    } else {
        0.0
    };

    // Synthesize honest, actionable findings.
    let mut findings: Vec<StutterFinding> = Vec::new();
    let total_cpu_rounded = ((total_cpu_f64 * 10.0).round() / 10.0) as f32;

    if total_cpu_rounded >= 80.0 {
        let top_summary: String = grouped_processes
            .iter()
            .take(3)
            .filter(|g| g.cpu_percent >= 5.0)
            .map(|g| {
                if g.instance_count > 1 {
                    format!("{} ×{} ({:.1}%)", g.name, g.instance_count, g.cpu_percent)
                } else {
                    format!("{} ({:.1}%)", g.name, g.cpu_percent)
                }
            })
            .collect::<Vec<_>>()
            .join("、");
        findings.push(StutterFinding {
            id: "cpu_spike".into(),
            severity: "high".into(),
            title: format!("当前 CPU 总占用高达 {total_cpu_rounded:.0}%"),
            detail: if top_summary.is_empty() {
                "系统核心接近满载，桌面合成器与鼠标输入可能排队掉帧。".into()
            } else {
                format!("主要占用分组：{top_summary}。开启智能 CPU 防卡顿守护可自动对后台大户降权并预留核心。")
            },
            action_label: if !cfg.enabled {
                Some("开启 CPU 防卡顿".into())
            } else {
                None
            },
            action_target: if !cfg.enabled {
                Some("enable_cpu_guard".into())
            } else {
                None
            },
        });
    } else if total_cpu_rounded >= 55.0 {
        findings.push(StutterFinding {
            id: "cpu_busy".into(),
            severity: "warn".into(),
            title: format!("当前 CPU 中高负载（{total_cpu_rounded:.0}%）"),
            detail: "尚未堵死全部核心；若后台常跑编译或转码，建议保持 CPU 防卡顿守护开启。".into(),
            action_label: None,
            action_target: None,
        });
    }

    if let Some(def) = grouped_processes
        .iter()
        .find(|g| g.name.eq_ignore_ascii_case("msmpeng.exe"))
    {
        if def.cpu_percent >= 6.0 || def.io_bytes_per_sec >= 25 * 1024 * 1024 {
            findings.push(StutterFinding {
                id: "defender_scan".into(),
                severity: "warn".into(),
                title: format!(
                    "Windows Defender 正在高频扫描（{:.1}% CPU）",
                    def.cpu_percent
                ),
                detail: "受系统 PPL 保护，用户态无法直接降低 MsMpEng.exe 优先级；将代码仓库与编译缓存加入排除目录最有效。".into(),
                action_label: Some("去配白名单目录".into()),
                action_target: Some("nav:security:defender".into()),
            });
        }
    }

    let comp_gib = compressed_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    if commit_ratio >= 1.45 || comp_gib >= 4.0 {
        let commit_gib = mem.commit_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        let phys_gib = mem.total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        findings.push(StutterFinding {
            id: "high_commit".into(),
            severity: if commit_ratio >= 1.7 || comp_gib >= 6.5 {
                "high".into()
            } else {
                "warn".into()
            },
            title: format!(
                "虚拟内存提交偏高（{commit_gib:.1} / {phys_gib:.0} GB · 压缩 {comp_gib:.1} GB）"
            ),
            detail: "后台进程申请的提交内存显著超过物理内存，高负载时容易触发内存压缩与页面文件换页抖动；建议按「提交内存」排序关闭长期闲置的标签页或软件。".into(),
            action_label: Some("按提交内存排序".into()),
            action_target: Some("sort:commit".into()),
        });
    }

    let mem_cfg = mem_guard::load_config(store);
    if mem_cfg.auto_release_enabled
        && mem_cfg.threshold_percent <= 75
        && (mem_cfg.release_mode == "both" || mem_cfg.release_mode == "working_set")
    {
        findings.push(StutterFinding {
            id: "mem_guard_low_threshold".into(),
            severity: "warn".into(),
            title: format!(
                "内存自动释放阈值偏低（{}% · {}）",
                mem_cfg.threshold_percent,
                if mem_cfg.release_mode == "both" {
                    "深度释放"
                } else {
                    "工作集整理"
                }
            ),
            detail: "当日常内存占用接近阈值且虚拟内存提交较高时，频繁清空工作集与备用列表会把活跃页赶进压缩内存或硬盘，反而容易加重鼠标微卡顿。建议调至 85%–90%。".into(),
            action_label: Some("去调整内存阈值".into()),
            action_target: Some("nav:hardware:memory".into()),
        });
    }

    let cargo_st = get_cargo_jobs_status();
    if cargo_st.cargo_installed && cargo_st.current_jobs.is_none() && cores >= 8 {
        findings.push(StutterFinding {
            id: "cargo_unbounded".into(),
            severity: "warn".into(),
            title: format!("检测到 Cargo 未限制并发核数（默认吃满 {cores} 核）"),
            detail: format!(
                "在 .cargo/config.toml 中设置 jobs = {}，可在 Rust 编译启动瞬间就预留 {} 个核心给桌面与鼠标。",
                cargo_st.recommended_jobs,
                cores.saturating_sub(cargo_st.recommended_jobs)
            ),
            action_label: None,
            action_target: None,
        });
    }

    let unwhitelisted_hooks: Vec<&str> = hook_suspects
        .iter()
        .filter(|h| !h.whitelisted)
        .map(|h| h.name.as_str())
        .collect();
    if !unwhitelisted_hooks.is_empty() {
        findings.push(StutterFinding {
            id: "hook_not_whitelisted".into(),
            severity: "warn".into(),
            title: format!(
                "{} 个常见输入/缩放驻留程序不在 CPU 白名单中",
                unwhitelisted_hooks.len()
            ),
            detail: format!(
                "例如：{}。建议保持在免降权白名单内，避免被节流后拖慢全局鼠标响应。",
                unwhitelisted_hooks
                    .into_iter()
                    .take(4)
                    .collect::<Vec<_>>()
                    .join("、")
            ),
            action_label: None,
            action_target: None,
        });
    }

    if findings.is_empty() {
        findings.push(StutterFinding {
            id: "all_calm".into(),
            severity: "ok".into(),
            title: format!("当前系统调度平稳（CPU {total_cpu_rounded:.0}% · 内存 {}%）", mem.load_percent),
            detail: if cfg.enabled {
                "智能 CPU 防卡顿守护正在后台待命，正常低载时仅做微秒级总 CPU 采样。".into()
            } else {
                "如需在下次编译/转码突发满载时自动护航，可开启上方「智能 CPU 防卡顿守护」。".into()
            },
            action_label: None,
            action_target: None,
        });
    }

    Ok(StutterDiagnosisSnapshot {
        sampled_at: Local::now().format("%H:%M:%S").to_string(),
        sample_window_ms: elapsed_ms as u32,
        logical_cores: cores,
        total_cpu_percent: total_cpu_rounded,
        ram_load_percent: mem.load_percent,
        ram_used_bytes: mem.used_bytes,
        ram_total_bytes: mem.total_bytes,
        commit_bytes: mem.commit_bytes,
        commit_limit_bytes: mem.commit_limit_bytes,
        commit_ratio_to_phys: ((commit_ratio * 100.0).round() / 100.0),
        compressed_memory_bytes: compressed_bytes,
        process_count: proc_count,
        used_nt_query: used_nt,
        grouped_processes,
        hook_suspects,
        findings,
    })
}

// ==================== Cargo `.cargo/config.toml` Concurrency Helper ====================

fn resolve_cargo_home() -> Option<PathBuf> {
    if let Ok(ch) = std::env::var("CARGO_HOME") {
        let trimmed = ch.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    std::env::var("USERPROFILE")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(|u| PathBuf::from(u).join(".cargo"))
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_single && !in_double => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn parse_toml_section(line: &str) -> Option<&str> {
    let clean = strip_toml_comment(line).trim();
    if clean.starts_with('[') && !clean.starts_with("[[") && clean.ends_with(']') {
        Some(clean[1..clean.len() - 1].trim())
    } else {
        None
    }
}

pub fn parse_cargo_build_jobs(content: &str) -> Option<u32> {
    let mut in_build = false;
    for raw_line in content.lines() {
        if let Some(sec) = parse_toml_section(raw_line) {
            in_build = sec == "build";
            continue;
        }
        if !in_build {
            continue;
        }
        let clean = strip_toml_comment(raw_line).trim();
        if let Some((k, v)) = clean.split_once('=') {
            if k.trim() == "jobs" {
                if let Ok(n) = v.trim().parse::<u32>() {
                    if n >= 1 {
                        return Some(n);
                    }
                }
            }
        }
    }
    None
}

/// Non-destructively sets or removes `[build] jobs = N` inside Cargo's `config.toml`,
/// preserving all other sections, mirrors, comments, and keys.
pub fn update_cargo_config_toml_content(existing: &str, jobs: Option<u32>) -> String {
    let eol = if existing.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines: Vec<String> = existing
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
        .collect();
    if existing.is_empty() {
        lines.clear();
    } else if existing.ends_with('\n') && lines.last().is_some_and(|s| s.is_empty()) {
        lines.pop();
    }

    let mut build_header_idx: Option<usize> = None;
    let mut build_end_idx: usize = lines.len();
    let mut jobs_line_idx: Option<usize> = None;

    for (i, line) in lines.iter().enumerate() {
        if let Some(sec) = parse_toml_section(line) {
            if build_header_idx.is_some() {
                build_end_idx = i;
                break;
            }
            if sec == "build" {
                build_header_idx = Some(i);
            }
            continue;
        }
        if build_header_idx.is_some() {
            let clean = strip_toml_comment(line).trim();
            if let Some((k, _)) = clean.split_once('=') {
                if k.trim() == "jobs" {
                    jobs_line_idx = Some(i);
                }
            }
        }
    }

    match (jobs, build_header_idx, jobs_line_idx) {
        (Some(n), _, Some(j_idx)) => {
            lines[j_idx] = format!("jobs = {n}");
        }
        (Some(n), Some(h_idx), None) => {
            let insert_at = (h_idx + 1).min(build_end_idx);
            lines.insert(insert_at, format!("jobs = {n}"));
        }
        (Some(n), None, None) => {
            if !lines.is_empty() && !lines.last().is_some_and(|s| s.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push("# Managed by WinDeck: keep logical cores free for desktop & mouse".into());
            lines.push("[build]".into());
            lines.push(format!("jobs = {n}"));
        }
        (None, _, Some(j_idx)) => {
            lines.remove(j_idx);
        }
        (None, _, None) => {}
    }

    if lines.is_empty() {
        String::new()
    } else {
        format!("{}{eol}", lines.join(eol))
    }
}

pub fn get_cargo_jobs_status() -> CargoJobsStatus {
    let cores = logical_core_count();
    let rec = recommended_cargo_jobs(cores);
    let Some(home) = resolve_cargo_home() else {
        return CargoJobsStatus {
            cargo_installed: false,
            config_path: String::new(),
            config_exists: false,
            current_jobs: None,
            logical_cores: cores,
            recommended_jobs: rec,
        };
    };
    let cfg_path = home.join("config.toml");
    let cargo_bin = home.join("bin").join("cargo.exe");
    let installed = home.is_dir() && (cargo_bin.is_file() || cfg_path.is_file());
    let exists = cfg_path.is_file();
    let current_jobs = if exists {
        std::fs::read_to_string(&cfg_path)
            .ok()
            .and_then(|s| parse_cargo_build_jobs(&s))
    } else {
        None
    };
    CargoJobsStatus {
        cargo_installed: installed,
        config_path: cfg_path.to_string_lossy().into_owned(),
        config_exists: exists,
        current_jobs,
        logical_cores: cores,
        recommended_jobs: rec,
    }
}

pub struct CargoJobsSaveAction;

impl ActionHandler for CargoJobsSaveAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "power.cargo.jobs.save".into(),
            module: "hardware".into(),
            title: "设置 Rust Cargo 编译并发核数".into(),
            description: "在 .cargo/config.toml 中写入或清除 [build] jobs，避免编译时瞬间占满全部核心导致鼠标卡顿".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        let st = get_cargo_jobs_status();
        let raw = if st.config_exists {
            std::fs::read_to_string(&st.config_path)
                .ok()
                .filter(|s| s.len() <= MAX_CARGO_BACKUP_BYTES)
        } else {
            None
        };
        Ok(json!({
            "path": st.config_path,
            "existed": st.config_exists,
            "jobs": st.current_jobs,
            "raw": raw,
        }))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let cores = logical_core_count();
        let next_jobs: Option<u32> = match input.get("jobs") {
            Some(Value::Null) | None => None,
            Some(v) => {
                let n = v
                    .as_u64()
                    .ok_or_else(|| AppError::InvalidInput("jobs 必须为正整数或 null".into()))?
                    as u32;
                if n == 0 || n > cores.saturating_mul(2) {
                    return Err(AppError::InvalidInput(format!(
                        "jobs 范围不合法（应为 1..={}）",
                        cores.saturating_mul(2)
                    )));
                }
                Some(n)
            }
        };
        let st = get_cargo_jobs_status();
        if st.config_path.is_empty() {
            return Err(AppError::System("无法定位 .cargo 目录路径".into()));
        }
        let raw = if st.config_exists {
            std::fs::read_to_string(&st.config_path)
                .ok()
                .filter(|s| s.len() <= MAX_CARGO_BACKUP_BYTES)
        } else {
            None
        };
        let summary = match next_jobs {
            Some(n) => format!(
                "将 Cargo 编译并发数设为 {n}（预留 {} / {cores} 核给系统与鼠标）",
                cores.saturating_sub(n)
            ),
            None => "清除 .cargo/config.toml 中的 jobs 限制（恢复 Cargo 默认全核）".into(),
        };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary,
            requires_elevation: false,
            risk: RiskLevel::Safe,
            before: json!({
                "path": st.config_path,
                "existed": st.config_exists,
                "jobs": st.current_jobs,
                "raw": raw,
            }),
            after: json!({
                "path": st.config_path,
                "jobs": next_jobs,
            }),
            changed: st.current_jobs != next_jobs,
        })
    }

    fn apply(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let cores = logical_core_count();
        let next_jobs: Option<u32> = match input.get("jobs") {
            Some(Value::Null) | None => None,
            Some(v) => {
                let n = v
                    .as_u64()
                    .ok_or_else(|| AppError::InvalidInput("jobs 必须为正整数或 null".into()))?
                    as u32;
                if n == 0 || n > cores.saturating_mul(2) {
                    return Err(AppError::InvalidInput("jobs 数值超出允许范围".into()));
                }
                Some(n)
            }
        };
        let home = resolve_cargo_home()
            .ok_or_else(|| AppError::System("无法定位 .cargo 目录路径".into()))?;
        std::fs::create_dir_all(&home)
            .map_err(|e| AppError::System(format!("创建 .cargo 目录失败: {e}")))?;
        let cfg_path = home.join("config.toml");
        let existing = if cfg_path.is_file() {
            std::fs::read_to_string(&cfg_path)
                .map_err(|e| AppError::System(format!("读取 .cargo/config.toml 失败: {e}")))?
        } else {
            String::new()
        };
        let updated = update_cargo_config_toml_content(&existing, next_jobs);
        win_util::atomic_write_str(&cfg_path, &updated)?;
        let msg = match next_jobs {
            Some(n) => format!("已保存 Cargo 编译并发数 jobs = {n}（保留 {} 核）", cores.saturating_sub(n)),
            None => "已清除 Cargo jobs 限制，恢复默认并发".into(),
        };
        Ok((
            msg,
            json!({ "path": cfg_path.to_string_lossy(), "jobs": next_jobs }),
            false,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        _ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let home = resolve_cargo_home()
            .ok_or_else(|| AppError::RollbackUnavailable("无法定位 .cargo 目录".into()))?;
        let cfg_path = home.join("config.toml");
        let existed = snapshot
            .get("existed")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        if !existed {
            if cfg_path.is_file() {
                let _ = std::fs::remove_file(&cfg_path);
            }
            return Ok(("已回滚：移除新建的 .cargo/config.toml".into(), json!({ "jobs": null }), false));
        }
        if let Some(raw) = snapshot.get("raw").and_then(Value::as_str) {
            win_util::atomic_write_str(&cfg_path, raw)?;
            let prev_jobs = snapshot.get("jobs").and_then(Value::as_u64);
            return Ok((
                "已还原 .cargo/config.toml 先前内容".into(),
                json!({ "jobs": prev_jobs }),
                false,
            ));
        }
        let prev_jobs = snapshot
            .get("jobs")
            .and_then(Value::as_u64)
            .map(|n| n as u32);
        let cur = std::fs::read_to_string(&cfg_path).unwrap_or_default();
        let restored = update_cargo_config_toml_content(&cur, prev_jobs);
        win_util::atomic_write_str(&cfg_path, &restored)?;
        Ok((
            format!("已回滚 Cargo jobs 为 {:?}", prev_jobs),
            json!({ "jobs": prev_jobs }),
            false,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affinity_mask_reserves_lowest_cores_safely() {
        // 24 logical cores: bits 0..24 set -> reserve 4 clears bits 0..4 (0xF).
        let sys_24: usize = (1usize << 24) - 1;
        assert_eq!(
            compute_affinity_mask(sys_24, sys_24, 4),
            Some(sys_24 & !0b1111)
        );
        // Reserve 0 -> no-op.
        assert_eq!(compute_affinity_mask(sys_24, sys_24, 0), None);
        // Never leave fewer than 2 cores.
        assert_eq!(compute_affinity_mask(0b1111, 0b1111, 3), None);
        assert_eq!(compute_affinity_mask(0b1111, 0b1111, 2), Some(0b1100));
        // Respect custom sparse system mask.
        assert_eq!(
            compute_affinity_mask(0b10101010, 0b10101010, 2),
            Some(0b10100000)
        );
    }

    #[test]
    fn engage_tracker_applies_sustain_and_hysteresis() {
        let mut tr = CpuEngageTracker::default();
        let cfg = CpuGuardConfig {
            enabled: true,
            trigger_cpu_percent: 80,
            release_cpu_percent: 60,
            sustain_secs: 2,
            ..CpuGuardConfig::default()
        };
        assert_eq!(tr.evaluate(1_000, 85, &cfg), (false, false, false, 0));
        assert_eq!(tr.evaluate(2_000, 88, &cfg), (false, false, false, 1));
        assert_eq!(tr.evaluate(3_000, 91, &cfg), (true, true, false, 2));
        // Dip inside hysteresis band (61..79) keeps engaged.
        assert_eq!(tr.evaluate(4_500, 70, &cfg), (true, false, false, 0));
        // Brief dip below 60 doesn't release immediately.
        assert_eq!(tr.evaluate(5_000, 45, &cfg), (true, false, false, 0));
        // Spike resets calm timer.
        assert_eq!(tr.evaluate(6_000, 68, &cfg), (true, false, false, 0));
        // Calm for 2s releases cleanly.
        assert_eq!(tr.evaluate(7_000, 40, &cfg), (true, false, false, 0));
        assert_eq!(tr.evaluate(9_000, 35, &cfg), (false, false, true, 0));
    }

    #[test]
    fn cargo_toml_updater_preserves_other_sections_and_keys() {
        let orig = "[source.crates-io]\nreplace-with = 'rsproxy'\n\n[build]\ntarget-dir = \"target\" # keep\njobs = 24\n";
        assert_eq!(parse_cargo_build_jobs(orig), Some(24));

        let updated = update_cargo_config_toml_content(orig, Some(18));
        assert!(updated.contains("replace-with = 'rsproxy'"));
        assert!(updated.contains("target-dir = \"target\" # keep"));
        assert_eq!(parse_cargo_build_jobs(&updated), Some(18));

        let cleared = update_cargo_config_toml_content(&updated, None);
        assert!(cleared.contains("target-dir = \"target\" # keep"));
        assert_eq!(parse_cargo_build_jobs(&cleared), None);

        let from_empty = update_cargo_config_toml_content("", Some(16));
        assert_eq!(parse_cargo_build_jobs(&from_empty), Some(16));

        let no_build = "[net]\ngit-fetch-with-cli = true\n";
        let added = update_cargo_config_toml_content(no_build, Some(12));
        assert!(added.contains("git-fetch-with-cli = true"));
        assert_eq!(parse_cargo_build_jobs(&added), Some(12));
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    fn nt_process_snapshot_matches_self_and_is_fast() {
        let t0 = Instant::now();
        let (procs, used_nt) = capture_processes();
        let elapsed = t0.elapsed();
        assert!(used_nt, "expected NtQuerySystemInformation(5) to succeed on x64 Windows");
        assert!(procs.len() > 20, "expected realistic process list, got {}", procs.len());
        let me = std::process::id();
        let self_rec = procs.iter().find(|p| p.pid == me).expect("current test process missing");
        assert!(self_rec.working_set_bytes > 512 * 1024, "unexpected WS: {}", self_rec.working_set_bytes);
        assert!(self_rec.commit_bytes > 512 * 1024, "unexpected commit: {}", self_rec.commit_bytes);
        assert!(self_rec.create_time > 0, "expected non-zero FILETIME create_time");
        // Verify reasonable latency (< 250 ms even under debug build load).
        assert!(elapsed.as_millis() < 250, "NtQuerySystemInformation too slow: {elapsed:?}");
    }

    #[test]
    fn sanitize_config_strips_win11_26h2_shell_and_ime_processes() {
        let dirty = CpuGuardConfig {
            always_throttle_rules: vec![
                "explorer.exe".into(),
                "ShellHost.exe".into(),
                "SearchHost.exe".into(),
                "TextInputHost.exe".into(),
                "ctfmon.exe".into(),
                "StartMenuExperienceHost.exe".into(),
                "rustc.exe".into(),
                "clang.exe".into(),
            ],
            ..CpuGuardConfig::default()
        };
        let clean = sanitize_config(dirty);
        assert_eq!(clean.always_throttle_rules, vec!["rustc.exe", "clang.exe"]);
    }
}
