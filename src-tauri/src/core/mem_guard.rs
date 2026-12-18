use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::Local;
use parking_lot::{Condvar, Mutex};
use uuid::Uuid;

use crate::core::error::AppResult;
use crate::core::hardware;
use crate::core::store::Store;
use crate::core::system_info;
use crate::core::types::{
    MemoryGuardConfig, MemoryGuardEvent, MemoryGuardStatus, MemoryGuardTick, MemorySamplePoint,
};

pub const MEMORY_GUARD_CONFIG_KEY: &str = "memory_guard_config";
pub const MEMORY_GUARD_EVENTS_KEY: &str = "memory_guard_events";

const MAX_HISTORY_SAMPLES: usize = 120;
const MAX_EVENTS: usize = 20;
const MAX_EXCLUDE_ENTRIES: usize = 64;

/// Sanitizes and clamps user-supplied memory guard configuration values.
pub fn sanitize_config(mut cfg: MemoryGuardConfig) -> MemoryGuardConfig {
    cfg.sample_interval_secs = cfg.sample_interval_secs.clamp(1, 60);
    cfg.threshold_percent = cfg.threshold_percent.clamp(50, 95);
    cfg.sustain_secs = cfg.sustain_secs.clamp(0, 120);
    cfg.cooldown_secs = cfg.cooldown_secs.clamp(30, 3600);
    if !matches!(
        cfg.release_mode.as_str(),
        "both" | "working_set" | "standby"
    ) {
        cfg.release_mode = "both".into();
    }
    let mut cleaned: Vec<String> = Vec::new();
    for raw in cfg.exclude_processes {
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || trimmed.len() > 100
            || trimmed.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
            || trimmed.chars().any(char::is_control)
        {
            continue;
        }
        if !cleaned.iter().any(|x| x.eq_ignore_ascii_case(trimmed)) {
            cleaned.push(trimmed.to_string());
            if cleaned.len() >= MAX_EXCLUDE_ENTRIES {
                break;
            }
        }
    }
    cfg.exclude_processes = cleaned;
    // Auto-release implies monitoring must be active so the background guard actually checks thresholds.
    if cfg.auto_release_enabled {
        cfg.monitor_enabled = true;
    }
    cfg
}

pub fn load_config(store: &Store) -> MemoryGuardConfig {
    store
        .get_kv(MEMORY_GUARD_CONFIG_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<MemoryGuardConfig>(&raw).ok())
        .map(sanitize_config)
        .unwrap_or_default()
}

pub fn save_config_to_store(store: &Store, cfg: MemoryGuardConfig) -> AppResult<MemoryGuardConfig> {
    let clean = sanitize_config(cfg);
    store.set_kv(MEMORY_GUARD_CONFIG_KEY, &serde_json::to_string(&clean)?)?;
    Ok(clean)
}

fn load_events(store: &Store) -> Vec<MemoryGuardEvent> {
    let mut list: Vec<MemoryGuardEvent> = store
        .get_kv(MEMORY_GUARD_EVENTS_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    list.truncate(MAX_EVENTS);
    list
}

fn persist_events(store: &Store, events: &[MemoryGuardEvent]) {
    if let Ok(raw) = serde_json::to_string(events) {
        let _ = store.set_kv(MEMORY_GUARD_EVENTS_KEY, &raw);
    }
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Ultra-lightweight native memory sample (`GlobalMemoryStatusEx` + `GetPerformanceInfo`).
/// Takes microseconds with zero heap churn or subprocesses; safe for continuous tray monitoring.
pub fn sample_memory_point() -> MemorySamplePoint {
    let ts_ms = now_unix_ms();
    #[cfg(windows)]
    {
        use std::mem::{size_of, zeroed};
        use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
        use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

        let mut ms: MEMORYSTATUSEX = unsafe { zeroed() };
        ms.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        let _ = unsafe { GlobalMemoryStatusEx(&mut ms) };

        let total = ms.ullTotalPhys;
        let avail = ms.ullAvailPhys;
        let used = total.saturating_sub(avail);

        let mut pi: PERFORMANCE_INFORMATION = unsafe { zeroed() };
        pi.cb = size_of::<PERFORMANCE_INFORMATION>() as u32;
        let mut commit_bytes = 0u64;
        let mut commit_limit_bytes = 0u64;
        let mut cache_bytes = 0u64;
        let mut commit_peak_bytes = 0u64;
        let mut paged_pool_bytes = 0u64;
        let mut non_paged_pool_bytes = 0u64;
        if unsafe { GetPerformanceInfo(&mut pi, pi.cb) }.is_ok() {
            let page = pi.PageSize as u64;
            commit_bytes = (pi.CommitTotal as u64).saturating_mul(page);
            commit_limit_bytes = (pi.CommitLimit as u64).saturating_mul(page);
            cache_bytes = (pi.SystemCache as u64).saturating_mul(page);
            commit_peak_bytes = (pi.CommitPeak as u64).saturating_mul(page);
            paged_pool_bytes = (pi.KernelPaged as u64).saturating_mul(page);
            non_paged_pool_bytes = (pi.KernelNonpaged as u64).saturating_mul(page);
        }

        MemorySamplePoint {
            ts_ms,
            load_percent: ms.dwMemoryLoad,
            used_bytes: used,
            available_bytes: avail,
            total_bytes: total,
            commit_bytes,
            commit_limit_bytes,
            commit_peak_bytes,
            paged_pool_bytes,
            non_paged_pool_bytes,
            cache_bytes,
            released: false,
        }
    }
    #[cfg(not(windows))]
    {
        MemorySamplePoint {
            ts_ms,
            load_percent: 0,
            used_bytes: 0,
            available_bytes: 0,
            total_bytes: 0,
            commit_bytes: 0,
            commit_limit_bytes: 0,
            commit_peak_bytes: 0,
            paged_pool_bytes: 0,
            non_paged_pool_bytes: 0,
            cache_bytes: 0,
            released: false,
        }
    }
}

/// Pure, deterministic anti-spike debounce and anti-thrashing cooldown tracker.
#[derive(Debug, Default, Clone)]
pub struct AutoReleaseTracker {
    above_since_ms: Option<u64>,
    cooldown_until_ms: u64,
}

impl AutoReleaseTracker {
    pub fn reset(&mut self) {
        self.above_since_ms = None;
        self.cooldown_until_ms = 0;
    }

    pub fn evaluate(
        &mut self,
        now_ms: u64,
        load_percent: u32,
        cfg: &MemoryGuardConfig,
    ) -> (bool, u32, u32) {
        if !cfg.auto_release_enabled {
            self.above_since_ms = None;
            return (false, 0, 0);
        }

        if now_ms < self.cooldown_until_ms {
            self.above_since_ms = None;
            let rem = self
                .cooldown_until_ms
                .saturating_sub(now_ms)
                .div_ceil(1000) as u32;
            return (false, 0, rem);
        }

        if load_percent < cfg.threshold_percent {
            self.above_since_ms = None;
            return (false, 0, 0);
        }

        let start = *self.above_since_ms.get_or_insert(now_ms);
        let held_ms = now_ms.saturating_sub(start);
        let held_secs = (held_ms / 1000) as u32;
        let need_ms = (cfg.sustain_secs as u64) * 1000;
        if held_ms >= need_ms {
            self.above_since_ms = None;
            self.cooldown_until_ms = now_ms.saturating_add((cfg.cooldown_secs as u64) * 1000);
            (true, cfg.sustain_secs, cfg.cooldown_secs)
        } else {
            (false, held_secs, 0)
        }
    }

    pub fn progress_secs(&self, now_ms: u64) -> (u32, u32) {
        let cooldown = if now_ms < self.cooldown_until_ms {
            self.cooldown_until_ms
                .saturating_sub(now_ms)
                .div_ceil(1000) as u32
        } else {
            0
        };
        let above = self
            .above_since_ms
            .map(|s| (now_ms.saturating_sub(s) / 1000) as u32)
            .unwrap_or(0);
        (above, cooldown)
    }
}

/// Decides the safe non-intrusive release plan given the current privilege state.
/// Never triggers an unsolicited interactive UAC popup during background monitoring.
pub fn decide_auto_release_plan(
    requested_mode: &str,
    can_silent_elevate: bool,
    fallback_to_working_set: bool,
) -> (&'static str, bool, bool) {
    match requested_mode {
        "working_set" => ("working_set", true, false),
        "standby" => {
            if can_silent_elevate {
                ("standby", false, true)
            } else {
                ("skipped", false, false)
            }
        }
        _ => {
            // "both" (深度释放)
            if can_silent_elevate {
                ("both", true, true)
            } else if fallback_to_working_set {
                ("working_set", true, false)
            } else {
                ("skipped", false, false)
            }
        }
    }
}

/// Formats a compact tray tooltip line reflecting live memory state when enabled.
pub fn format_tray_tooltip(tick: &MemoryGuardTick) -> String {
    if !tick.monitor_enabled || !tick.show_tray_percent || tick.current.total_bytes == 0 {
        return "WinDeck — 系统控制中心（低占用托盘常驻）".into();
    }
    let used_gb = tick.current.used_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    let total_gb = tick.current.total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    if tick.auto_release_enabled {
        format!(
            "WinDeck — 内存 {}% ({used_gb:.1}/{total_gb:.1} GB) · 自动释放 ≥{}%",
            tick.current.load_percent, tick.threshold_percent
        )
    } else {
        format!(
            "WinDeck — 内存 {}% ({used_gb:.1}/{total_gb:.1} GB)",
            tick.current.load_percent
        )
    }
}

pub type SilentElevationCheck = Arc<dyn Fn() -> bool + Send + Sync>;
pub type PurgeStandbyFn = Arc<dyn Fn() -> AppResult<()> + Send + Sync>;
pub type TickCallback = Arc<dyn Fn(&MemoryGuardTick) + Send + Sync>;

struct Inner {
    config: MemoryGuardConfig,
    samples: VecDeque<MemorySamplePoint>,
    events: Vec<MemoryGuardEvent>,
    tracker: AutoReleaseTracker,
    total_auto_releases: u64,
    total_freed_bytes: u64,
    worker_running: bool,
    worker_handle: Option<std::thread::JoinHandle<()>>,
    on_tick: Option<TickCallback>,
}

/// Pure-Rust continuous memory monitor and threshold auto-release guard.
/// Remains completely dormant (zero background wakeups) when `monitor_enabled == false`.
pub struct MemoryGuard {
    store: Arc<Store>,
    can_silent_elevate: SilentElevationCheck,
    purge_standby: PurgeStandbyFn,
    inner: Mutex<Inner>,
    wake_cv: Condvar,
    shutdown: AtomicBool,
}

impl MemoryGuard {
    pub fn new(
        store: Arc<Store>,
        can_silent_elevate: SilentElevationCheck,
        purge_standby: PurgeStandbyFn,
    ) -> Arc<Self> {
        let config = load_config(&store);
        let events = load_events(&store);
        let total_auto_releases = events
            .iter()
            .filter(|e| e.actual_mode != "skipped")
            .count() as u64;
        let total_freed_bytes = events.iter().map(|e| e.freed_bytes).sum();
        let initial_sample = sample_memory_point();
        let mut samples = VecDeque::with_capacity(MAX_HISTORY_SAMPLES);
        samples.push_back(initial_sample);

        Arc::new(Self {
            store,
            can_silent_elevate,
            purge_standby,
            inner: Mutex::new(Inner {
                config,
                samples,
                events,
                tracker: AutoReleaseTracker::default(),
                total_auto_releases,
                total_freed_bytes,
                worker_running: false,
                worker_handle: None,
                on_tick: None,
            }),
            wake_cv: Condvar::new(),
            shutdown: AtomicBool::new(false),
        })
    }

    pub fn set_tick_callback(self: &Arc<Self>, cb: TickCallback) {
        let should_spawn = {
            let mut g = self.inner.lock();
            g.on_tick = Some(cb);
            g.config.monitor_enabled && !g.worker_running
        };
        if should_spawn {
            self.spawn_worker();
        }
    }

    pub fn ensure_started_if_enabled(self: &Arc<Self>) {
        let should_spawn = {
            let g = self.inner.lock();
            g.config.monitor_enabled && !g.worker_running
        };
        if should_spawn {
            self.spawn_worker();
        }
    }

    pub fn stop(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let handle = {
            let mut g = self.inner.lock();
            g.worker_handle.take()
        };
        self.wake_cv.notify_all();
        if let Some(h) = handle {
            if h.thread().id() != std::thread::current().id() {
                let _ = h.join();
            }
        }
    }

    pub fn update_config(
        self: &Arc<Self>,
        next_cfg: MemoryGuardConfig,
    ) -> AppResult<MemoryGuardStatus> {
        let saved = save_config_to_store(&self.store, next_cfg)?;
        let (should_spawn, cb_opt, tick_opt) = {
            let mut g = self.inner.lock();
            let prev_threshold = g.config.threshold_percent;
            let prev_auto = g.config.auto_release_enabled;
            g.config = saved.clone();
            if !saved.auto_release_enabled
                || saved.threshold_percent != prev_threshold
                || !prev_auto
            {
                g.tracker.reset();
            }
            let spawn = saved.monitor_enabled && !g.worker_running;
            let cur = g
                .samples
                .back()
                .cloned()
                .unwrap_or_else(sample_memory_point);
            let tick = if !saved.monitor_enabled {
                Some(MemoryGuardTick {
                    running: false,
                    monitor_enabled: false,
                    auto_release_enabled: saved.auto_release_enabled,
                    threshold_percent: saved.threshold_percent,
                    show_topbar_pill: saved.show_topbar_pill,
                    show_tray_percent: saved.show_tray_percent,
                    can_silent_deep_release: (self.can_silent_elevate)(),
                    is_self_elevated: system_info::is_current_process_elevated(),
                    current: cur,
                    above_threshold_secs: 0,
                    cooldown_remaining_secs: 0,
                    total_auto_releases: g.total_auto_releases,
                    total_freed_bytes: g.total_freed_bytes,
                    new_event: None,
                })
            } else {
                None
            };
            (spawn, g.on_tick.clone(), tick)
        };

        self.wake_cv.notify_all();
        if should_spawn {
            self.spawn_worker();
        } else if let (Some(cb), Some(t)) = (cb_opt, tick_opt) {
            cb(&t);
        }
        Ok(self.status())
    }

    pub fn toggle_monitor(self: &Arc<Self>, enabled: bool) -> AppResult<MemoryGuardStatus> {
        let mut cfg = self.inner.lock().config.clone();
        cfg.monitor_enabled = enabled;
        if !enabled {
            cfg.auto_release_enabled = false;
        }
        self.update_config(cfg)
    }

    pub fn clear_events(&self) -> AppResult<()> {
        let mut g = self.inner.lock();
        g.events.clear();
        g.total_auto_releases = 0;
        g.total_freed_bytes = 0;
        persist_events(&self.store, &g.events);
        Ok(())
    }

    pub fn record_manual_release_point(&self) {
        let mut pt = sample_memory_point();
        pt.released = true;
        let mut g = self.inner.lock();
        if g.samples.len() >= MAX_HISTORY_SAMPLES {
            g.samples.pop_front();
        }
        g.samples.push_back(pt);
    }

    pub fn status(&self) -> MemoryGuardStatus {
        let fresh = sample_memory_point();
        let can_silent = (self.can_silent_elevate)();
        let is_self = system_info::is_current_process_elevated();
        let now = fresh.ts_ms;
        let g = self.inner.lock();
        let (above, cooldown) = g.tracker.progress_secs(now);
        let current = if g.worker_running {
            g.samples.back().cloned().unwrap_or(fresh)
        } else {
            fresh
        };
        MemoryGuardStatus {
            config: g.config.clone(),
            running: g.worker_running && g.config.monitor_enabled,
            can_silent_deep_release: can_silent,
            is_self_elevated: is_self,
            current,
            samples: g.samples.iter().cloned().collect(),
            above_threshold_secs: above,
            cooldown_remaining_secs: cooldown,
            total_auto_releases: g.total_auto_releases,
            total_freed_bytes: g.total_freed_bytes,
            last_event: g.events.first().cloned(),
            events: g.events.clone(),
        }
    }

    fn spawn_worker(self: &Arc<Self>) {
        let guard_arc = Arc::clone(self);
        let old_handle = {
            let mut g = self.inner.lock();
            if g.worker_running || !g.config.monitor_enabled || self.shutdown.load(Ordering::SeqCst)
            {
                return;
            }
            g.worker_running = true;
            g.worker_handle.take()
        };
        if let Some(oh) = old_handle {
            if oh.thread().id() != std::thread::current().id() {
                let _ = oh.join();
            }
        }

        match std::thread::Builder::new()
            .name("windeck-mem-guard".into())
            .spawn(move || {
                guard_arc.worker_loop();
            }) {
            Ok(h) => {
                let mut g = self.inner.lock();
                if self.shutdown.load(Ordering::SeqCst) {
                    drop(g);
                    let _ = h.join();
                } else {
                    g.worker_handle = Some(h);
                }
            }
            Err(_) => {
                let mut g = self.inner.lock();
                g.worker_running = false;
            }
        }
    }

    fn worker_loop(&self) {
        loop {
            if self.shutdown.load(Ordering::SeqCst) {
                break;
            }
            let cfg = {
                let mut g = self.inner.lock();
                if !g.config.monitor_enabled {
                    g.worker_running = false;
                    return;
                }
                g.config.clone()
            };

            let mut pt = sample_memory_point();
            let can_silent = (self.can_silent_elevate)();
            let is_self = system_info::is_current_process_elevated();

            let (should_fire, mut above_secs, mut cooldown_secs) = {
                let mut g = self.inner.lock();
                g.tracker.evaluate(pt.ts_ms, pt.load_percent, &cfg)
            };

            let mut new_event: Option<MemoryGuardEvent> = None;
            if should_fire {
                let ev = self.execute_auto_release(&pt, &cfg, can_silent);
                if ev.actual_mode != "skipped" {
                    let after_pt = sample_memory_point();
                    pt = MemorySamplePoint {
                        released: true,
                        ..after_pt
                    };
                }
                let mut g = self.inner.lock();
                if ev.actual_mode != "skipped" {
                    g.total_auto_releases = g.total_auto_releases.saturating_add(1);
                    g.total_freed_bytes = g.total_freed_bytes.saturating_add(ev.freed_bytes);
                }
                g.events.insert(0, ev.clone());
                g.events.truncate(MAX_EVENTS);
                persist_events(&self.store, &g.events);
                let (a, c) = g.tracker.progress_secs(pt.ts_ms);
                above_secs = a;
                cooldown_secs = c;
                new_event = Some(ev);
            }

            let (tick, cb_opt) = {
                let mut g = self.inner.lock();
                if g.samples.len() >= MAX_HISTORY_SAMPLES {
                    g.samples.pop_front();
                }
                g.samples.push_back(pt.clone());
                let t = MemoryGuardTick {
                    running: true,
                    monitor_enabled: g.config.monitor_enabled,
                    auto_release_enabled: g.config.auto_release_enabled,
                    threshold_percent: g.config.threshold_percent,
                    show_topbar_pill: g.config.show_topbar_pill,
                    show_tray_percent: g.config.show_tray_percent,
                    can_silent_deep_release: can_silent,
                    is_self_elevated: is_self,
                    current: pt,
                    above_threshold_secs: above_secs,
                    cooldown_remaining_secs: cooldown_secs,
                    total_auto_releases: g.total_auto_releases,
                    total_freed_bytes: g.total_freed_bytes,
                    new_event,
                };
                (t, g.on_tick.clone())
            };

            if let Some(cb) = cb_opt {
                cb(&tick);
            }

            // Sleep until next sample interval or immediate wakeup on config change / shutdown.
            let wait_dur = Duration::from_secs(cfg.sample_interval_secs.max(1) as u64);
            let mut g = self.inner.lock();
            if self.shutdown.load(Ordering::SeqCst) || !g.config.monitor_enabled {
                g.worker_running = false;
                return;
            }
            let _ = self.wake_cv.wait_for(&mut g, wait_dur);
        }

        let mut g = self.inner.lock();
        g.worker_running = false;
    }

    fn execute_auto_release(
        &self,
        before: &MemorySamplePoint,
        cfg: &MemoryGuardConfig,
        can_silent: bool,
    ) -> MemoryGuardEvent {
        let (plan_mode, do_ws, do_standby) = decide_auto_release_plan(
            &cfg.release_mode,
            can_silent,
            cfg.fallback_to_working_set,
        );
        let timestamp = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();

        if plan_mode == "skipped" {
            return MemoryGuardEvent {
                id: Uuid::new_v4().to_string(),
                timestamp,
                trigger_load_percent: before.load_percent,
                after_load_percent: before.load_percent,
                before_used_bytes: before.used_bytes,
                after_used_bytes: before.used_bytes,
                freed_bytes: 0,
                requested_mode: cfg.release_mode.clone(),
                actual_mode: "skipped".into(),
                trimmed_processes: 0,
                purged_standby: false,
                note: "达到阈值但当前无管理员权限，为避免突然弹 UAC 已跳过；请以管理员身份重启 WinDeck 或开启降级整理".into(),
            };
        }

        let mut trimmed = 0usize;
        if do_ws {
            trimmed = hardware::trim_user_working_sets_excluding(&cfg.exclude_processes);
        }

        let mut purged_standby = false;
        let mut standby_err: Option<String> = None;
        if do_standby {
            match (self.purge_standby)() {
                Ok(()) => purged_standby = true,
                Err(e) => standby_err = Some(e.to_string()),
            }
        }

        let after = sample_memory_point();
        let freed = before.used_bytes.saturating_sub(after.used_bytes);
        let freed_mb = freed as f64 / (1024.0 * 1024.0);

        let actual_mode = match (do_ws, purged_standby) {
            (true, true) => "both",
            (true, false) => "working_set",
            (false, true) => "standby",
            (false, false) => "skipped",
        };

        let note = match (cfg.release_mode.as_str(), actual_mode, standby_err) {
            (_, "both", _) => format!(
                "已自动深度释放：整理 {trimmed} 个进程工作集并清空备用列表，回落约 {freed_mb:.0} MB"
            ),
            (_, "standby", _) => {
                format!("已自动清空系统备用列表（Standby List），回落约 {freed_mb:.0} MB")
            }
            ("both", "working_set", Some(err)) => format!(
                "已整理 {trimmed} 个进程工作集（回落约 {freed_mb:.0} MB）；备用列表清理失败：{err}"
            ),
            ("both", "working_set", None) => format!(
                "当前无管理员权限，已静默降级为整理 {trimmed} 个进程工作集（回落约 {freed_mb:.0} MB，未弹 UAC）"
            ),
            ("working_set", "working_set", _) => {
                format!("已自动整理 {trimmed} 个进程工作集，回落约 {freed_mb:.0} MB")
            }
            (_, _, Some(err)) => format!("自动释放备用列表失败：{err}"),
            _ => "未执行释放".into(),
        };

        MemoryGuardEvent {
            id: Uuid::new_v4().to_string(),
            timestamp,
            trigger_load_percent: before.load_percent,
            after_load_percent: after.load_percent,
            before_used_bytes: before.used_bytes,
            after_used_bytes: after.used_bytes,
            freed_bytes: freed,
            requested_mode: cfg.release_mode.clone(),
            actual_mode: actual_mode.into(),
            trimmed_processes: trimmed,
            purged_standby,
            note,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_config_clamps_bounds_and_cleans_excludes() {
        let raw = MemoryGuardConfig {
            monitor_enabled: false,
            sample_interval_secs: 0,
            auto_release_enabled: true,
            threshold_percent: 120,
            release_mode: "invalid".into(),
            sustain_secs: 999,
            cooldown_secs: 5,
            fallback_to_working_set: true,
            exclude_processes: vec![
                " cs2.exe ".into(),
                "CS2.EXE".into(),
                "../evil.exe".into(),
                "".into(),
                "ollama.exe".into(),
            ],
            show_tray_percent: true,
            show_topbar_pill: true,
        };
        let clean = sanitize_config(raw);
        assert!(clean.monitor_enabled);
        assert_eq!(clean.sample_interval_secs, 1);
        assert_eq!(clean.threshold_percent, 95);
        assert_eq!(clean.release_mode, "both");
        assert_eq!(clean.sustain_secs, 120);
        assert_eq!(clean.cooldown_secs, 30);
        assert_eq!(clean.exclude_processes, vec!["cs2.exe", "ollama.exe"]);
    }

    #[test]
    fn tracker_enforces_sustain_debounce_and_cooldown() {
        let cfg = MemoryGuardConfig {
            monitor_enabled: true,
            auto_release_enabled: true,
            threshold_percent: 85,
            sustain_secs: 6,
            cooldown_secs: 60,
            ..Default::default()
        };
        let mut tr = AutoReleaseTracker::default();

        // Transient spike resets when dropping below threshold.
        assert_eq!(tr.evaluate(1_000, 88, &cfg), (false, 0, 0));
        assert_eq!(tr.evaluate(5_000, 89, &cfg), (false, 4, 0));
        assert_eq!(tr.evaluate(7_000, 80, &cfg), (false, 0, 0));

        // Sustained >= 85% for 6s triggers once and starts 60s cooldown.
        assert_eq!(tr.evaluate(10_000, 85, &cfg), (false, 0, 0));
        assert_eq!(tr.evaluate(14_000, 90, &cfg), (false, 4, 0));
        assert_eq!(tr.evaluate(16_000, 91, &cfg), (true, 6, 60));

        // During cooldown, stays blocked even at 95%.
        assert_eq!(tr.evaluate(46_000, 95, &cfg), (false, 0, 30));

        // After cooldown expires, debounce begins fresh.
        assert_eq!(tr.evaluate(76_000, 92, &cfg), (false, 0, 0));
        assert_eq!(tr.evaluate(82_000, 92, &cfg), (true, 6, 60));
    }

    #[test]
    fn decide_plan_respects_elevation_without_surprise_uac() {
        assert_eq!(decide_auto_release_plan("both", true, true), ("both", true, true));
        assert_eq!(
            decide_auto_release_plan("both", false, true),
            ("working_set", true, false)
        );
        assert_eq!(
            decide_auto_release_plan("both", false, false),
            ("skipped", false, false)
        );
        assert_eq!(
            decide_auto_release_plan("standby", false, true),
            ("skipped", false, false)
        );
        assert_eq!(
            decide_auto_release_plan("standby", true, false),
            ("standby", false, true)
        );
        assert_eq!(
            decide_auto_release_plan("working_set", false, false),
            ("working_set", true, false)
        );
    }

    #[cfg(windows)]
    #[test]
    fn sample_memory_point_reads_valid_host_memory() {
        let pt = sample_memory_point();
        assert!(pt.total_bytes > 0);
        assert!(pt.load_percent <= 100);
        assert!(pt.used_bytes <= pt.total_bytes);
    }
}
