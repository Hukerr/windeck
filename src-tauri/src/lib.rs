pub mod core;
pub mod elevation;
mod mijia;
mod streaming;
#[cfg(windows)]
mod mirror;
mod quietshift;
#[cfg(windows)]
mod taskbar;
pub mod tray;
mod weather_window;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};

use crate::core::actions::ElevatedExecutor;
use crate::core::bluetooth::BluetoothGuard;
use crate::core::codex::{CodexMonitor, Report as CodexReport};
use crate::core::commit_guard::{self, CommitGuard};
use crate::core::cpu_guard::CpuGuard;
use crate::core::cursor_guard::CursorGuard;
use crate::core::engine::ActionEngine;
use crate::core::error::{AppError, AppResult};
use crate::core::float_ball::{FloatBallEvent, FloatBallManager};
#[cfg(windows)]
use crate::core::input_method;
use crate::core::ip_guard::IpGuard;
use crate::core::mem_guard::MemoryGuard;
use crate::core::proxy_traffic::ProxyTrafficGuard;
use crate::core::store::Store;
use crate::core::system_info;
use crate::core::types::{
    ActionPreview, ActionResult, ActionSpec, AppSettings, AuditEntry, BluetoothGuardConfig,
    BluetoothGuardStatus, CargoJobsStatus, ClipboardActionResult, ColorSampleResult,
    CpuGuardConfig, CpuGuardStatus, CursorBinarySuspect, CursorGuardConfig, CursorGuardStatus,
    CursorSnapshot, CursorUnlockResult, CursorWindowMatch, DashboardExtra, DefenderInfo,
    DisplayAudioSnapshot, ElevatedCommand, ElevationStatus, FloatBallConfig, FloatBallStatus,
    IpGuardConfig, IpGuardStatus, MemoryGuardConfig, MemoryGuardStatus, NativeToolId,
    NetworkSnapshot, PingProbeResult, PowerStateSnapshot, ProxyControllerTestResult,
    ProxyTrafficConfig, ProxyTrafficReport, ProxyTrafficStatus, ScheduleStateSnapshot,
    SecuritySnapshot, ServicesSnapshot, StartupInventory, StutterDiagnosisSnapshot,
    SystemFontEntry, SystemOverview, TracerouteResult, TweaksSnapshot,
};
use crate::core::win_util;
use crate::elevation::client::ElevationManager;
use crate::tray::TrayHandles;

pub struct AppState {
    pub engine: Arc<ActionEngine>,
    pub elevation: Arc<ElevationManager>,
    pub mem_guard: Arc<MemoryGuard>,
    pub commit_guard: Arc<CommitGuard>,
    pub cpu_guard: Arc<CpuGuard>,
    pub cursor_guard: Arc<CursorGuard>,
    pub bt_guard: Arc<BluetoothGuard>,
    pub ip_guard: Arc<IpGuard>,
    pub codex_monitor: Arc<CodexMonitor>,
    pub proxy_traffic: Arc<ProxyTrafficGuard>,
    pub float_ball: Arc<FloatBallManager>,
    pub health_runner: Arc<crate::core::specs::HealthCheckRunner>,
    pub quitting: AtomicBool,
    pub exit_ready: AtomicBool,
    pub native_backdrop_active: AtomicBool,
    pub tray: Mutex<Option<TrayHandles>>,
    pub pending_open_route: Mutex<Option<String>>,
    weather_intro: AtomicBool,
}

/// Wait for the old instance when switching privilege levels in either direction.
fn wait_for_previous_pid_if_requested(args: &[String]) {
    let mut target_pid: Option<u32> = None;
    for (i, a) in args.iter().enumerate() {
        if a == "--wait-pid" {
            if let Some(p) = args.get(i + 1).and_then(|s| s.trim().parse::<u32>().ok()) {
                target_pid = Some(p);
                break;
            }
        } else if let Some(rest) = a.strip_prefix("--wait-pid=") {
            if let Ok(p) = rest.trim().parse::<u32>() {
                target_pid = Some(p);
                break;
            }
        }
    }
    let Some(pid) = target_pid.filter(|&p| p > 4 && p != std::process::id()) else {
        return;
    };
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
        };
        if let Ok(h) = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
            unsafe {
                let _ = WaitForSingleObject(h, 5_000);
                let _ = CloseHandle(h);
            }
        } else if args.iter().any(|a| a == "--update-reopen") {
            // Some medium integrity sessions cannot open an elevated PID.
            // Allow the bounded tray cleanup to finish before taking the lock.
            std::thread::sleep(std::time::Duration::from_millis(4_000));
        }
        std::thread::sleep(std::time::Duration::from_millis(120));
    }
}

fn extract_open_arg(args: &[String]) -> Option<String> {
    for (i, a) in args.iter().enumerate() {
        if a == "--open" {
            if let Some(next) = args.get(i + 1) {
                let clean = next.trim();
                if !clean.is_empty() && clean.len() <= 64 {
                    return Some(clean.to_string());
                }
            }
        } else if let Some(rest) = a.strip_prefix("--open=") {
            let clean = rest.trim();
            if !clean.is_empty() && clean.len() <= 64 {
                return Some(clean.to_string());
            }
        }
    }
    None
}

fn profile_dir() -> PathBuf {
    if cfg!(feature = "quietshift-local") {
        return quietshift::local_root().join("profile");
    }
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("WinDeck"))
        .unwrap_or_else(|| {
            std::env::current_dir()
                .unwrap_or_else(|_| PathBuf::from("."))
                .join(".windeck-data")
        })
}

fn resolve_data_dir() -> PathBuf {
    if cfg!(feature = "quietshift-local") {
        return profile_dir();
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let base = PathBuf::from(&local);
        let new_dir = base.join("WinDeck");
        let new_db = new_dir.join("windeck.db");
        let old_dir = base.join("PCControl");
        let old_db = old_dir.join("pc_control.db");
        // Seamless one-time migration from legacy PCControl data directory (keeps old files as backup).
        if !new_db.exists() && old_db.exists() && std::fs::create_dir_all(&new_dir).is_ok() {
            if std::fs::copy(&old_db, &new_db).is_ok() {
                for suffix in ["-wal", "-shm"] {
                    let old_side = old_dir.join(format!("pc_control.db{suffix}"));
                    if old_side.exists() {
                        let _ =
                            std::fs::copy(&old_side, new_dir.join(format!("windeck.db{suffix}")));
                    }
                }
            }
        }
        return new_dir;
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".windeck-data")
}

#[tauri::command]
async fn get_overview(state: State<'_, AppState>) -> AppResult<SystemOverview> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.get_overview())
        .await
        .map_err(|e| AppError::System(format!("读取系统概览异常: {e}")))?
}

#[tauri::command]
fn list_actions(state: State<'_, AppState>) -> Vec<ActionSpec> {
    state.engine.list_actions()
}

#[tauri::command]
async fn preview_action(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    action_id: String,
    input: Value,
) -> AppResult<ActionPreview> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.preview_action(&action_id, &input))
        .await
        .map_err(|e| AppError::System(format!("预览动作异常: {e}")))?
}

#[tauri::command]
async fn execute_action(
    _flight: quietshift::Work,
    app: AppHandle,
    state: State<'_, AppState>,
    action_id: String,
    input: Value,
) -> AppResult<ActionResult> {
    let engine = state.engine.clone();
    let is_mem_opt = action_id == "hardware.memory.optimize";
    let exec_res =
        tauri::async_runtime::spawn_blocking(move || engine.execute_action(&action_id, &input))
            .await
            .map_err(|e| AppError::System(format!("后台任务执行异常: {e}")))?;

    state.health_runner.clear_warm_caches();
    if let Some(handles) = app.state::<AppState>().tray.lock().as_ref() {
        handles.sync_keep_awake(app.state::<AppState>().engine.keep_awake_mode());
    }
    let result = exec_res?;
    if result.action_id == "settings.config.import" {
        sync_imported_theme(&app);
    }

    if is_mem_opt {
        let st = app.state::<AppState>();
        st.mem_guard.record_manual_release_point();
        st.float_ball.trigger_trim_flash();
    }
    Ok(result)
}

#[tauri::command]
async fn rollback_audit(
    _flight: quietshift::Work,
    app: AppHandle,
    state: State<'_, AppState>,
    audit_id: String,
) -> AppResult<ActionResult> {
    let engine = state.engine.clone();
    let rb_res = tauri::async_runtime::spawn_blocking(move || engine.rollback_audit(&audit_id))
        .await
        .map_err(|e| AppError::System(format!("回滚任务执行异常: {e}")))?;

    state.health_runner.clear_warm_caches();
    if let Some(handles) = app.state::<AppState>().tray.lock().as_ref() {
        handles.sync_keep_awake(app.state::<AppState>().engine.keep_awake_mode());
    }
    let result = rb_res?;
    if result.action_id == "settings.config.import" {
        sync_imported_theme(&app);
    }
    Ok(result)
}

fn sync_imported_theme(app: &AppHandle) {
    quietshift::changed(app);
    let state = app.state::<AppState>();
    if let Ok(settings) = state.engine.get_settings() {
        state.float_ball.sync_app_theme(&settings);
    }
    app.state::<Arc<mijia::Controller>>()
        .sync_layout(&state.engine.get_dashboard_layout());
    weather_window::sync(app, None);
}

#[tauri::command]
fn list_audits(
    state: State<'_, AppState>,
    limit: Option<usize>,
    module_filter: Option<String>,
    query: Option<String>,
) -> AppResult<Vec<AuditEntry>> {
    state.engine.list_audits(
        limit.unwrap_or(100),
        module_filter.as_deref(),
        query.as_deref(),
    )
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> AppResult<AppSettings> {
    state.engine.get_settings()
}

#[tauri::command]
fn save_settings(
    _flight: quietshift::Work,
    app: AppHandle,
    state: State<'_, AppState>,
    settings: AppSettings,
) -> AppResult<AppSettings> {
    let saved = state.engine.save_settings(settings)?;
    quietshift::changed(&app);
    state.float_ball.sync_app_theme(&saved);
    tray::sync_main_window_backdrop(&app, &saved.theme, &saved.window_backdrop);
    tray::sync_tray_language(&app, &saved.language);
    weather_window::sync(&app, None);
    Ok(saved)
}

#[tauri::command]
fn get_native_backdrop_active(state: State<'_, AppState>) -> bool {
    state.native_backdrop_active.load(Ordering::SeqCst)
}

#[tauri::command]
fn get_elevation_status(state: State<'_, AppState>) -> ElevationStatus {
    state.elevation.status()
}

#[tauri::command]
async fn unlock_elevation(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<ElevationStatus> {
    let elevation = state.elevation.clone();
    tauri::async_runtime::spawn_blocking(move || elevation.unlock())
        .await
        .map_err(|e| AppError::System(format!("提权任务异常: {e}")))?
}

#[tauri::command]
async fn lock_elevation(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<ElevationStatus> {
    let elevation = state.elevation.clone();
    tauri::async_runtime::spawn_blocking(move || elevation.lock())
        .await
        .map_err(|e| AppError::System(format!("锁定任务异常: {e}")))
}

#[tauri::command]
fn open_native_tool(tool: NativeToolId) -> AppResult<()> {
    system_info::open_native_tool(tool)
}

#[tauri::command]
fn reveal_in_explorer(path: String) -> AppResult<()> {
    win_util::reveal_in_explorer(&path)
}

#[tauri::command]
async fn get_startup_inventory(
    state: State<'_, AppState>,
    include_system_tasks: Option<bool>,
) -> AppResult<StartupInventory> {
    let inc = include_system_tasks.unwrap_or(false);
    if !inc {
        if let Some(warm) = state.health_runner.take_warm_startup() {
            return Ok(warm);
        }
    }
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.get_startup_inventory(inc))
        .await
        .map_err(|e| AppError::System(format!("扫描自启动项异常: {e}")))?
}

#[tauri::command]
async fn get_power_state(state: State<'_, AppState>) -> AppResult<PowerStateSnapshot> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.get_power_state())
        .await
        .map_err(|e| AppError::System(format!("读取电源状态异常: {e}")))?
}

#[tauri::command]
async fn query_power_requests_elevated(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<String> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.query_power_requests_elevated())
        .await
        .map_err(|e| AppError::System(format!("扫描阻止睡眠项异常: {e}")))?
}

#[tauri::command]
async fn get_schedule_state(state: State<'_, AppState>) -> AppResult<ScheduleStateSnapshot> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.get_schedule_state())
        .await
        .map_err(|e| AppError::System(format!("读取定时与 WOL 状态异常: {e}")))
}

#[tauri::command]
async fn get_services_snapshot(
    state: State<'_, AppState>,
    include_microsoft: Option<bool>,
    include_ms_tasks: Option<bool>,
) -> AppResult<ServicesSnapshot> {
    let engine = state.engine.clone();
    let inc_ms = include_microsoft.unwrap_or(false);
    let inc_tasks = include_ms_tasks.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || engine.get_services_snapshot(inc_ms, inc_tasks))
        .await
        .map_err(|e| AppError::System(format!("扫描服务与计划任务异常: {e}")))?
}

#[tauri::command]
async fn get_network_snapshot(
    state: State<'_, AppState>,
    include_ports: Option<bool>,
) -> AppResult<NetworkSnapshot> {
    let engine = state.engine.clone();
    let ports = include_ports.unwrap_or(true);
    tauri::async_runtime::spawn_blocking(move || engine.get_network_snapshot(ports))
        .await
        .map_err(|e| AppError::System(format!("读取网络与远程状态异常: {e}")))?
}

#[tauri::command]
async fn get_display_audio_snapshot(state: State<'_, AppState>) -> AppResult<DisplayAudioSnapshot> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.get_display_audio_snapshot())
        .await
        .map_err(|e| AppError::System(format!("读取显示与音频状态异常: {e}")))?
}

#[tauri::command]
async fn identify_monitors(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    target_key: Option<String>,
    duration_ms: Option<u32>,
) -> AppResult<usize> {
    let engine = state.engine.clone();
    let dur = duration_ms.unwrap_or(3200);
    tauri::async_runtime::spawn_blocking(move || {
        engine.identify_monitors(target_key.as_deref(), dur)
    })
    .await
    .map_err(|e| AppError::System(format!("弹出屏幕标识异常: {e}")))?
}

#[tauri::command]
async fn confirm_display_change(_flight: quietshift::Work) -> AppResult<bool> {
    tauri::async_runtime::spawn_blocking(crate::core::display::confirm_pending_display_change)
        .await
        .map_err(|e| AppError::System(format!("确认显示设置异常: {e}")))?
}

#[tauri::command]
async fn revert_display_change(_flight: quietshift::Work) -> AppResult<bool> {
    tauri::async_runtime::spawn_blocking(crate::core::display::revert_pending_display_change)
        .await
        .map_err(|e| AppError::System(format!("恢复显示设置异常: {e}")))?
}

#[tauri::command]
fn get_pending_display_change_secs() -> Option<u64> {
    crate::core::display::pending_display_change_remaining_secs()
}

#[tauri::command]
async fn get_tweaks_snapshot(state: State<'_, AppState>) -> AppResult<TweaksSnapshot> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.get_tweaks_snapshot())
        .await
        .map_err(|e| AppError::System(format!("读取系统偏好与 WSL2 异常: {e}")))?
}

#[cfg(windows)]
#[tauri::command]
async fn get_input_method_snapshot() -> AppResult<input_method::Snapshot> {
    tauri::async_runtime::spawn_blocking(input_method::snapshot)
        .await
        .map_err(|e| AppError::System(format!("读取输入法状态失败：{e}")))
}

// TSF profiles and the Caps Lock toggle bit belong to the UI thread's input queue.
#[cfg(windows)]
async fn on_input_thread<T: Send + 'static>(
    app: AppHandle,
    task: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    let (send, mut receive) = tauri::async_runtime::channel(1);
    app.run_on_main_thread(move || {
        let _ = send.try_send(task());
    })
    .map_err(|e| AppError::System(format!("无法访问输入线程：{e}")))?;
    receive
        .recv()
        .await
        .ok_or_else(|| AppError::System("输入窗口已关闭".into()))?
}

#[cfg(windows)]
#[tauri::command]
async fn input_method_live_state(app: AppHandle) -> AppResult<input_method::LiveState> {
    on_input_thread(app, input_method::live_state).await
}

#[cfg(windows)]
#[tauri::command]
async fn input_method_key(
    _flight: quietshift::Work,
    app: AppHandle,
    action: input_method::InputKey,
) -> AppResult<()> {
    on_input_thread(app, move || input_method::send_key(action)).await
}

#[cfg(windows)]
#[tauri::command]
async fn switch_input_method(
    _flight: quietshift::Work,
    app: AppHandle,
    id: String,
) -> AppResult<()> {
    on_input_thread(app, move || input_method::switch_profile(&id)).await
}

#[cfg(windows)]
#[tauri::command]
async fn start_input_process(_flight: quietshift::Work) -> AppResult<()> {
    tauri::async_runtime::spawn_blocking(input_method::start_ctfmon)
        .await
        .map_err(|e| AppError::System(format!("启动输入进程失败：{e}")))?
}

#[cfg(windows)]
#[tauri::command]
async fn open_wetype_settings() -> AppResult<()> {
    tauri::async_runtime::spawn_blocking(input_method::open_wetype_settings)
        .await
        .map_err(|e| AppError::System(format!("打开微信输入法设置失败：{e}")))?
}

#[tauri::command]
async fn get_security_snapshot(state: State<'_, AppState>) -> AppResult<SecuritySnapshot> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.get_security_snapshot())
        .await
        .map_err(|e| AppError::System(format!("读取安全与更新策略异常: {e}")))?
}

#[tauri::command]
async fn query_defender_elevated(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<DefenderInfo> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.query_defender_elevated())
        .await
        .map_err(|e| AppError::System(format!("读取 Defender 排除项异常: {e}")))?
}

#[tauri::command]
async fn get_dashboard_extra(state: State<'_, AppState>) -> AppResult<DashboardExtra> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.get_dashboard_extra())
        .await
        .map_err(|e| AppError::System(format!("读取实时遥测与场景方案异常: {e}")))?
}

#[tauri::command]
fn take_pending_open_route(state: State<'_, AppState>) -> Option<String> {
    state.pending_open_route.lock().take()
}

#[tauri::command]
async fn get_ecoqos_snapshot(
    state: State<'_, AppState>,
) -> AppResult<crate::core::types::EcoQosSnapshot> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.get_ecoqos_snapshot())
        .await
        .map_err(|e| AppError::System(format!("读取效率模式状态异常: {e}")))?
}

#[tauri::command]
async fn get_timesync_snapshot(
    state: State<'_, AppState>,
) -> AppResult<crate::core::types::TimeSyncSnapshot> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.get_timesync_snapshot())
        .await
        .map_err(|e| AppError::System(format!("读取时间同步状态异常: {e}")))?
}

#[tauri::command]
async fn probe_ntp_servers(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    extra_host: Option<String>,
) -> AppResult<Vec<crate::core::types::NtpProbeResult>> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.probe_ntp_servers(extra_host.as_deref()))
        .await
        .map_err(|e| AppError::System(format!("NTP 测速异常: {e}")))
}

#[tauri::command]
async fn list_wifi_passwords(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<Vec<crate::core::types::WifiProfileSecret>> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.list_wifi_passwords())
        .await
        .map_err(|e| AppError::System(format!("读取已存 Wi-Fi 失败: {e}")))?
}

#[tauri::command]
async fn benchmark_dns(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<Vec<crate::core::types::DnsBenchResult>> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.benchmark_dns())
        .await
        .map_err(|e| AppError::System(format!("DNS 测速异常: {e}")))?
}

#[tauri::command]
async fn query_public_ip(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<crate::core::types::PublicIpInfo> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.query_public_ip())
        .await
        .map_err(|e| AppError::System(format!("查询公网 IP 异常: {e}")))?
}

#[tauri::command]
async fn sample_network_traffic(
    state: State<'_, AppState>,
    include_connections: Option<bool>,
) -> AppResult<crate::core::types::TrafficSample> {
    let engine = state.engine.clone();
    let inc = include_connections.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || engine.sample_network_traffic(inc))
        .await
        .map_err(|e| AppError::System(format!("采样实时流量异常: {e}")))?
}

#[tauri::command]
async fn list_all_env_vars(
    state: State<'_, AppState>,
) -> AppResult<Vec<crate::core::types::EnvVarEntry>> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.list_all_env_vars())
        .await
        .map_err(|e| AppError::System(format!("读取环境变量异常: {e}")))?
}

#[tauri::command]
async fn list_context_menu_items(
    state: State<'_, AppState>,
) -> AppResult<Vec<crate::core::types::ContextMenuItem>> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.list_context_menu_items())
        .await
        .map_err(|e| AppError::System(format!("扫描右键菜单异常: {e}")))?
}

#[tauri::command]
async fn list_disallowed_certs(
    state: State<'_, AppState>,
) -> AppResult<Vec<crate::core::types::DisallowedCertInfo>> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.list_disallowed_certs())
        .await
        .map_err(|e| AppError::System(format!("读取拦截证书列表异常: {e}")))?
}

#[tauri::command]
async fn inspect_file_cert(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    path: String,
) -> AppResult<crate::core::types::FileCertPreview> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.inspect_file_cert(&path))
        .await
        .map_err(|e| AppError::System(format!("读取文件签名异常: {e}")))?
}

#[cfg(windows)]
#[tauri::command]
async fn get_default_browser_snapshot() -> AppResult<crate::core::default_browser::Snapshot> {
    tauri::async_runtime::spawn_blocking(crate::core::default_browser::snapshot)
        .await
        .map_err(|e| AppError::System(format!("读取默认浏览器异常: {e}")))
}

#[cfg(windows)]
#[tauri::command]
async fn open_default_browser_settings(browser_id: Option<String>) -> AppResult<()> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::core::default_browser::open_settings(browser_id.as_deref())
    })
    .await
    .map_err(|e| AppError::System(format!("打开默认应用设置异常: {e}")))?
}

#[tauri::command]
async fn list_installed_apps(
    state: State<'_, AppState>,
) -> AppResult<Vec<crate::core::types::InstalledAppItem>> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.list_installed_apps())
        .await
        .map_err(|e| AppError::System(format!("扫描已装软件异常: {e}")))?
}

#[tauri::command]
async fn scan_desktop_caches(
    _flight: quietshift::Work,
) -> AppResult<Vec<crate::core::hardware::desktop_cache::CacheGroup>> {
    tauri::async_runtime::spawn_blocking(crate::core::hardware::desktop_cache::scan)
        .await
        .map_err(|e| AppError::System(format!("扫描应用缓存异常: {e}")))
}

#[tauri::command]
async fn list_winget_upgrades(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<Vec<crate::core::types::WingetUpgradeItem>> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.list_winget_upgrades())
        .await
        .map_err(|e| AppError::System(format!("检查 WinGet 更新异常: {e}")))?
}

#[tauri::command]
async fn search_winget_packages(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    query: String,
) -> AppResult<Vec<crate::core::types::WingetSearchItem>> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.search_winget_packages(&query))
        .await
        .map_err(|e| AppError::System(format!("搜索 WinGet 软件异常: {e}")))?
}

#[tauri::command]
async fn list_driver_store(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<crate::core::types::DriverStoreSnapshot> {
    if let Some(warm) = state.health_runner.take_warm_drivers() {
        return Ok(warm);
    }
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.list_driver_store())
        .await
        .map_err(|e| AppError::System(format!("扫描驱动仓库异常: {e}")))?
}

#[tauri::command]
async fn get_features_and_runtimes(
    state: State<'_, AppState>,
) -> AppResult<crate::core::types::FeaturesRuntimesSnapshot> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.get_features_and_runtimes())
        .await
        .map_err(|e| AppError::System(format!("检测可选功能与运行库异常: {e}")))?
}

#[tauri::command]
async fn get_disk_health(
    state: State<'_, AppState>,
) -> AppResult<crate::core::types::DiskHealthSnapshot> {
    if let Some(warm) = state.health_runner.take_warm_disk_health() {
        return Ok(warm);
    }
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.get_disk_health())
        .await
        .map_err(|e| AppError::System(format!("读取硬盘 SMART 健康度异常: {e}")))?
}

#[tauri::command]
async fn storage_drives() -> AppResult<Vec<crate::core::types::DiskUsageInfo>> {
    tauri::async_runtime::spawn_blocking(|| {
        let mut drives = crate::core::profiles::list_fixed_disks();
        if let Ok(system) = std::env::var("SystemDrive") {
            drives.sort_by_key(|d| !d.drive.eq_ignore_ascii_case(&system));
        }
        drives
    })
    .await
    .map_err(|e| AppError::System(format!("读取本地磁盘异常: {e}")))
}

#[tauri::command]
fn cancel_disk_space(
    _flight: quietshift::Work,
    scanner: State<'_, Arc<crate::core::hardware::space::Controller>>,
) {
    scanner.cancel();
}

#[tauri::command]
async fn analyze_disk_space(
    _flight: quietshift::Work,
    scanner: State<'_, Arc<crate::core::hardware::space::Controller>>,
    root: String,
    on_progress: tauri::ipc::Channel<crate::core::hardware::space::Progress>,
) -> AppResult<crate::core::types::SpaceAnalysisResult> {
    let runner = scanner.inner().clone();
    tauri::async_runtime::spawn_blocking(move || runner.run(&root, |p| on_progress.send(p).is_ok()))
        .await
        .map_err(|e| AppError::System(format!("分析空间占用异常: {e}")))?
}

#[tauri::command]
async fn scan_app_caches(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    drive: String,
) -> AppResult<Vec<crate::core::types::AppCacheItem>> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.scan_app_caches(&drive))
        .await
        .map_err(|e| AppError::System(format!("扫描应用缓存异常: {e}")))?
}

#[tauri::command]
async fn get_memory_snapshot(
    state: State<'_, AppState>,
) -> AppResult<crate::core::types::MemorySnapshot> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.get_memory_snapshot())
        .await
        .map_err(|e| AppError::System(format!("读取内存快照异常: {e}")))?
}

#[tauri::command]
async fn find_file_locks(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    path: String,
) -> AppResult<crate::core::types::FileLockReport> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.find_file_locks(&path))
        .await
        .map_err(|e| AppError::System(format!("扫描文件占用异常: {e}")))?
}

#[tauri::command]
async fn list_windows(
    state: State<'_, AppState>,
) -> AppResult<crate::core::types::WindowManagerSnapshot> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.list_windows())
        .await
        .map_err(|e| AppError::System(format!("枚举窗口异常: {e}")))?
}

#[tauri::command]
fn list_external_tools(state: State<'_, AppState>) -> Vec<crate::core::types::ExternalToolEntry> {
    state.engine.list_external_tools()
}

#[tauri::command]
async fn inspect_exe_meta(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    path: String,
) -> AppResult<crate::core::types::ExeMetaPreview> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.inspect_exe_meta(&path))
        .await
        .map_err(|e| AppError::System(format!("读取程序信息异常: {e}")))
}

#[tauri::command]
async fn launch_external_tool(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    id: String,
    force_admin: Option<bool>,
) -> AppResult<String> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.launch_external_tool(&id, force_admin))
        .await
        .map_err(|e| AppError::System(format!("启动外部工具异常: {e}")))?
}

#[tauri::command]
fn list_favorites(state: State<'_, AppState>) -> Vec<crate::core::types::FavoriteItem> {
    state.engine.list_favorites()
}

#[tauri::command]
fn save_favorites(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    items: Vec<crate::core::types::FavoriteItem>,
) -> AppResult<Vec<crate::core::types::FavoriteItem>> {
    state.engine.save_favorites(items)
}

// Only a new local profile gets the invitation. Opening the invitation itself
// performs no lookup, including after the main WebView is recreated from tray.
#[tauri::command]
fn take_weather_intro(state: State<'_, AppState>) -> bool {
    state.weather_intro.swap(false, Ordering::Relaxed)
}

#[tauri::command]
fn get_dashboard_layout(state: State<'_, AppState>) -> crate::core::types::DashboardLayoutConfig {
    state.engine.get_dashboard_layout()
}

#[tauri::command]
fn save_dashboard_layout(
    _flight: quietshift::Work,
    app: AppHandle,
    state: State<'_, AppState>,
    layout: crate::core::types::DashboardLayoutConfig,
) -> AppResult<crate::core::types::DashboardLayoutConfig> {
    let saved = state.engine.save_dashboard_layout(layout)?;
    app.state::<Arc<mijia::Controller>>().sync_layout(&saved);
    weather_window::sync(&app, Some(&saved));
    Ok(saved)
}

#[tauri::command]
fn list_history(state: State<'_, AppState>) -> Vec<crate::core::types::HistoryItem> {
    state.engine.list_history()
}

#[tauri::command]
fn record_history(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    route: String,
    tab: Option<String>,
    label: String,
) -> AppResult<Vec<crate::core::types::HistoryItem>> {
    state.engine.record_history(&route, tab.as_deref(), &label)
}

#[tauri::command]
fn export_config_bundle(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<String> {
    state.engine.export_config_bundle()
}

#[tauri::command]
async fn read_crash_logs(
    state: State<'_, AppState>,
    days: u32,
    force: Option<bool>,
) -> AppResult<crate::core::types::CrashLogSnapshot> {
    if days == 30 && force != Some(true) {
        if let Some(warm) = state.health_runner.take_warm_crash_logs_30() {
            return Ok(warm);
        }
    }
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.read_crash_logs(days))
        .await
        .map_err(|e| AppError::System(format!("读取崩溃日志异常: {e}")))?
}

#[tauri::command]
async fn get_hardware_specs(
    state: State<'_, AppState>,
) -> AppResult<crate::core::types::HardwareSpecSheet> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.get_hardware_specs())
        .await
        .map_err(|e| AppError::System(format!("读取硬件配置单异常: {e}")))?
}

#[tauri::command]
async fn export_hardware_specs_file(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    dest_dir: String,
    format: String,
) -> AppResult<String> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || {
        engine.export_hardware_specs_file(&dest_dir, &format)
    })
    .await
    .map_err(|e| AppError::System(format!("导出硬件配置单异常: {e}")))?
}

#[tauri::command]
async fn run_health_check(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    include_winget: bool,
) -> AppResult<crate::core::types::HealthCheckReport> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.run_health_check(include_winget))
        .await
        .map_err(|e| AppError::System(format!("一键体检异常: {e}")))?
}

fn make_health_progress_cb(app: AppHandle) -> crate::core::specs::HealthProgressCallback {
    Arc::new(move |status| {
        if app.get_webview_window(tray::MAIN_WINDOW_LABEL).is_some() {
            let _ = app.emit("windeck://health-progress", status);
        }
    })
}

#[tauri::command]
fn start_health_check(
    _flight: quietshift::Work,
    app: AppHandle,
    state: State<'_, AppState>,
    include_winget: bool,
) -> crate::core::types::HealthCheckStatus {
    state
        .health_runner
        .start(include_winget, Some(make_health_progress_cb(app)))
}

#[tauri::command]
fn get_health_check_status(state: State<'_, AppState>) -> crate::core::types::HealthCheckStatus {
    state.health_runner.status()
}

#[tauri::command]
fn cancel_health_check(
    _flight: quietshift::Work,
    app: AppHandle,
    state: State<'_, AppState>,
) -> crate::core::types::HealthCheckStatus {
    let cb = make_health_progress_cb(app);
    state.health_runner.cancel(Some(&cb))
}

#[tauri::command]
async fn list_uwp_apps(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<Vec<crate::core::types::UwpAppItem>> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.list_uwp_apps())
        .await
        .map_err(|e| AppError::System(format!("读取预装 UWP 应用异常: {e}")))?
}

#[tauri::command]
async fn inspect_winget_export_file(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    path: String,
) -> AppResult<crate::core::types::WingetExportPreview> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.inspect_winget_export_file(&path))
        .await
        .map_err(|e| AppError::System(format!("解析软件清单异常: {e}")))?
}

#[tauri::command]
fn list_speedtest_nodes(state: State<'_, AppState>) -> Vec<crate::core::types::SpeedTestNode> {
    state.engine.list_speedtest_nodes()
}

#[tauri::command]
async fn get_active_net_route(
    state: State<'_, AppState>,
) -> AppResult<crate::core::types::ActiveNetRouteInfo> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.get_active_net_route())
        .await
        .map_err(|e| AppError::System(format!("检测当前上网方式异常: {e}")))?
}

#[tauri::command]
async fn run_speed_test(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    node_id: String,
    duration_secs: u32,
    include_upload: bool,
) -> AppResult<crate::core::types::SpeedTestResult> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || {
        engine.run_speed_test(&node_id, duration_secs, include_upload)
    })
    .await
    .map_err(|e| AppError::System(format!("网络测速任务异常: {e}")))?
}

#[tauri::command]
fn list_speedtest_history(state: State<'_, AppState>) -> Vec<crate::core::types::SpeedTestResult> {
    state.engine.list_speedtest_history()
}

#[tauri::command]
fn clear_speedtest_history(_flight: quietshift::Work, state: State<'_, AppState>) -> AppResult<()> {
    state.engine.clear_speedtest_history()
}

#[tauri::command]
async fn pick_path_dialog(
    _flight: quietshift::Work,
    pick_folder: bool,
    title: String,
    filter_label: Option<String>,
    filter_spec: Option<String>,
) -> AppResult<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        win_util::pick_path_dialog(
            pick_folder,
            &title,
            filter_label.as_deref(),
            filter_spec.as_deref(),
        )
    })
    .await
    .map_err(|e| AppError::System(format!("文件选择框异常: {e}")))?
}

#[tauri::command]
async fn create_desktop_shortcut(
    _flight: quietshift::Work,
    name: String,
    route_target: String,
    description: String,
) -> AppResult<String> {
    let clean_target = route_target.trim().to_string();
    if clean_target.is_empty()
        || clean_target.len() > 64
        || !clean_target
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':'))
    {
        return Err(AppError::InvalidInput("非法的快捷方式目标路由".into()));
    }
    tauri::async_runtime::spawn_blocking(move || {
        let args = format!("--open {clean_target}");
        win_util::create_desktop_shortcut(&name, &args, &description)
    })
    .await
    .map_err(|e| AppError::System(format!("创建桌面快捷方式异常: {e}")))?
}

#[tauri::command]
async fn check_app_update(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<crate::core::types::UpdateCheckResult> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.check_app_update())
        .await
        .map_err(|e| AppError::System(format!("检查更新任务异常: {e}")))?
}

#[tauri::command]
fn get_update_overview(state: State<'_, AppState>) -> crate::core::types::UpdateOverviewStatus {
    state.engine.get_update_overview()
}

#[tauri::command]
async fn trigger_auto_update_check(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<crate::core::types::UpdateOverviewStatus> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.trigger_auto_update_check())
        .await
        .map_err(|e| AppError::System(format!("后台检查更新任务异常: {e}")))
}

#[tauri::command]
fn dismiss_update_banner(
    state: State<'_, AppState>,
    tag: String,
) -> AppResult<crate::core::types::UpdateOverviewStatus> {
    state.engine.dismiss_update_banner(&tag)
}

#[tauri::command]
fn snooze_update_reminder(
    state: State<'_, AppState>,
    tag: String,
    days: u32,
) -> AppResult<crate::core::types::UpdateOverviewStatus> {
    if days == 0 {
        state.engine.clear_update_snooze()
    } else {
        state.engine.snooze_update_reminder(&tag, days)
    }
}

#[tauri::command]
fn skip_update_version(
    state: State<'_, AppState>,
    tag: Option<String>,
) -> AppResult<crate::core::types::UpdateOverviewStatus> {
    state.engine.skip_update_version(tag.as_deref())
}

#[tauri::command]
fn open_release_url(state: State<'_, AppState>, url: String) -> AppResult<()> {
    state.engine.open_release_url(&url)
}

#[tauri::command]
fn start_update_download(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    tag: String,
    asset_name: String,
    download_url: String,
    checksum_url: Option<String>,
    expected_size: Option<u64>,
) -> AppResult<crate::core::types::UpdateDownloadStatus> {
    state
        .engine
        .start_update_download(tag, asset_name, download_url, checksum_url, expected_size)
}

#[tauri::command]
fn get_update_download_status(
    state: State<'_, AppState>,
) -> crate::core::types::UpdateDownloadStatus {
    state.engine.get_update_download_status()
}

#[tauri::command]
fn cancel_update_download(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> crate::core::types::UpdateDownloadStatus {
    state.engine.cancel_update_download()
}

#[tauri::command]
async fn reveal_downloaded_update(state: State<'_, AppState>) -> AppResult<()> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.reveal_downloaded_update())
        .await
        .map_err(|e| AppError::System(format!("定位更新包异常: {e}")))?
}

#[tauri::command]
async fn apply_downloaded_update(
    _flight: quietshift::Work,
    app: AppHandle,
    state: State<'_, AppState>,
    switch_to_standard: bool,
) -> AppResult<String> {
    let engine = state.engine.clone();
    let msg = tauri::async_runtime::spawn_blocking(move || {
        engine.launch_downloaded_update(switch_to_standard)
    })
    .await
    .map_err(|e| AppError::System(format!("应用更新任务异常: {e}")))??;

    // Delay exit briefly so the IPC Ok(msg) response flushes cleanly to the UI before shutdown.
    let app_handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(180));
        tray::request_full_exit(&app_handle);
    });
    Ok(msg)
}

#[tauri::command]
async fn get_commit_guard_status(state: State<'_, AppState>) -> AppResult<commit_guard::Status> {
    Ok(state.commit_guard.status())
}

#[tauri::command]
async fn save_commit_guard_config(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    config: commit_guard::Config,
) -> AppResult<commit_guard::Status> {
    state.commit_guard.configure(config)
}

#[tauri::command]
async fn inspect_commit_now(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<(commit_guard::Snapshot, Vec<commit_guard::Usage>)> {
    let guard = state.commit_guard.clone();
    tauri::async_runtime::spawn_blocking(move || guard.inspect())
        .await
        .map_err(|e| AppError::System(e.to_string()))
}

#[tauri::command]
async fn get_commit_members(
    state: State<'_, AppState>,
    name: String,
) -> AppResult<Vec<commit_guard::Usage>> {
    Ok(state.commit_guard.members(&name))
}

#[tauri::command]
async fn get_commit_history(
    state: State<'_, AppState>,
    before: Option<i64>,
    events_only: bool,
) -> AppResult<Vec<commit_guard::Snapshot>> {
    let guard = state.commit_guard.clone();
    tauri::async_runtime::spawn_blocking(move || {
        guard.history.expire()?;
        guard.history.page(before, events_only)
    })
    .await
    .map_err(|e| AppError::System(e.to_string()))?
}

#[tauri::command]
async fn export_commit_history(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    events_only: bool,
) -> AppResult<String> {
    let guard = state.commit_guard.clone();
    tauri::async_runtime::spawn_blocking(move || guard.history.export(events_only))
        .await
        .map_err(|e| AppError::System(e.to_string()))?
}

#[tauri::command]
async fn clear_commit_history(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let guard = state.commit_guard.clone();
    tauri::async_runtime::spawn_blocking(move || guard.clear())
        .await
        .map_err(|e| AppError::System(e.to_string()))?
}

#[tauri::command]
fn get_memory_guard_status(state: State<'_, AppState>) -> MemoryGuardStatus {
    state.mem_guard.status()
}

#[tauri::command]
fn save_memory_guard_config(
    _flight: quietshift::Work,
    app: AppHandle,
    state: State<'_, AppState>,
    config: MemoryGuardConfig,
) -> AppResult<MemoryGuardStatus> {
    let status = state.mem_guard.update_config(config)?;
    if let Some(handles) = app.state::<AppState>().tray.lock().as_ref() {
        handles.sync_mem_monitor(status.config.monitor_enabled);
    }
    if app.get_webview_window(tray::MAIN_WINDOW_LABEL).is_some() {
        let _ = app.emit("windeck://mem-config", &status.config);
    }
    Ok(status)
}

#[tauri::command]
fn clear_memory_guard_events(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<()> {
    state.mem_guard.clear_events()
}

#[tauri::command]
fn sync_glass_tints(state: State<'_, AppState>, start: chrono::NaiveDate, tints: [u32; 32]) {
    state.float_ball.sync_glass_tints(start, tints);
}

#[tauri::command]
async fn get_float_ball_status(state: State<'_, AppState>) -> AppResult<FloatBallStatus> {
    let fb = state.float_ball.clone();
    tauri::async_runtime::spawn_blocking(move || fb.status())
        .await
        .map_err(|e| AppError::System(format!("读取悬浮球状态失败: {e}")))
}

#[tauri::command]
async fn save_float_ball_config(
    _flight: quietshift::Work,
    app: AppHandle,
    state: State<'_, AppState>,
    config: FloatBallConfig,
) -> AppResult<FloatBallStatus> {
    let fb = state.float_ball.clone();
    let status = tauri::async_runtime::spawn_blocking(move || fb.update_config(config))
        .await
        .map_err(|e| AppError::System(format!("保存悬浮球配置失败: {e}")))??;
    if let Some(handles) = app.state::<AppState>().tray.lock().as_ref() {
        handles.sync_float_ball(status.config.enabled);
    }
    Ok(status)
}

#[tauri::command]
async fn reset_float_ball_position(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<FloatBallStatus> {
    let fb = state.float_ball.clone();
    tauri::async_runtime::spawn_blocking(move || fb.reset_position())
        .await
        .map_err(|e| AppError::System(format!("重置悬浮球位置失败: {e}")))?
}

#[tauri::command]
fn get_ip_guard_status(state: State<'_, AppState>) -> IpGuardStatus {
    state.ip_guard.status()
}

#[tauri::command]
fn save_ip_guard_config(
    _flight: quietshift::Work,
    app: AppHandle,
    state: State<'_, AppState>,
    config: IpGuardConfig,
) -> AppResult<IpGuardStatus> {
    let status = state.ip_guard.update_config(config)?;
    if let Some(handles) = app.state::<AppState>().tray.lock().as_ref() {
        handles.sync_ip_monitor(status.config.enabled);
    }
    state
        .float_ball
        .sync_ip_snapshot(status.snapshot.clone(), false);
    if app.get_webview_window(tray::MAIN_WINDOW_LABEL).is_some() {
        let _ = app.emit("windeck://ip-config", &status.config);
    }
    Ok(status)
}

#[tauri::command]
async fn check_ip_now(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<IpGuardStatus> {
    let ig = state.ip_guard.clone();
    tauri::async_runtime::spawn_blocking(move || ig.check_now(true))
        .await
        .map_err(|e| AppError::System(format!("检测 IP 失败: {e}")))
}

#[tauri::command]
fn clear_ip_guard_events(_flight: quietshift::Work, state: State<'_, AppState>) -> AppResult<()> {
    state.ip_guard.clear_events()
}

#[tauri::command]
fn ack_ip_guard_unread(_flight: quietshift::Work, state: State<'_, AppState>) {
    state.ip_guard.ack_unread();
}

#[tauri::command]
fn get_cpu_guard_status(state: State<'_, AppState>) -> CpuGuardStatus {
    state.cpu_guard.status()
}

#[tauri::command]
fn save_cpu_guard_config(
    _flight: quietshift::Work,
    app: AppHandle,
    state: State<'_, AppState>,
    config: CpuGuardConfig,
) -> AppResult<CpuGuardStatus> {
    let status = state.cpu_guard.update_config(config)?;
    if let Some(handles) = app.state::<AppState>().tray.lock().as_ref() {
        handles.sync_cpu_guard(status.config.enabled);
    }
    if app.get_webview_window(tray::MAIN_WINDOW_LABEL).is_some() {
        let _ = app.emit("windeck://cpu-config", &status.config);
    }
    Ok(status)
}

#[tauri::command]
fn release_cpu_guard_now(_flight: quietshift::Work, state: State<'_, AppState>) -> u32 {
    state.cpu_guard.release_all_now()
}

#[tauri::command]
fn clear_cpu_guard_events(_flight: quietshift::Work, state: State<'_, AppState>) -> AppResult<()> {
    state.cpu_guard.clear_events()
}

#[tauri::command]
async fn diagnose_stutter_now(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    window_ms: Option<u32>,
) -> AppResult<StutterDiagnosisSnapshot> {
    let store = state.engine.store().clone();
    let cg = state.cpu_guard.clone();
    let win = window_ms.unwrap_or(450);
    tauri::async_runtime::spawn_blocking(move || {
        crate::core::cpu_guard::diagnose_stutter_snapshot(&store, &cg, win)
    })
    .await
    .map_err(|e| AppError::System(format!("卡顿诊断采样失败: {e}")))?
}

#[tauri::command]
fn get_cargo_jobs_status() -> CargoJobsStatus {
    crate::core::cpu_guard::get_cargo_jobs_status()
}

#[tauri::command]
async fn get_cursor_guard_status(state: State<'_, AppState>) -> AppResult<CursorGuardStatus> {
    let cg = state.cursor_guard.clone();
    tauri::async_runtime::spawn_blocking(move || cg.status())
        .await
        .map_err(|e| AppError::System(format!("读取鼠标锁定监控状态失败: {e}")))
}

#[tauri::command]
async fn save_cursor_guard_config(
    _flight: quietshift::Work,
    app: AppHandle,
    state: State<'_, AppState>,
    config: CursorGuardConfig,
) -> AppResult<CursorGuardStatus> {
    let cg = state.cursor_guard.clone();
    let status = tauri::async_runtime::spawn_blocking(move || cg.update_config(config))
        .await
        .map_err(|e| AppError::System(format!("保存鼠标锁定监控配置失败: {e}")))??;
    if let Some(handles) = app.state::<AppState>().tray.lock().as_ref() {
        handles.sync_cursor_guard(status.config.enabled);
    }
    if app.get_webview_window(tray::MAIN_WINDOW_LABEL).is_some() {
        let _ = app.emit("windeck://cursor-config", &status.config);
    }
    Ok(status)
}

#[tauri::command]
async fn unlock_cursor_now(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<CursorUnlockResult> {
    let cg = state.cursor_guard.clone();
    tauri::async_runtime::spawn_blocking(move || cg.unlock_now("manual"))
        .await
        .map_err(|e| AppError::System(format!("解除鼠标锁定失败: {e}")))
}

#[tauri::command]
async fn inspect_cursor_now(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<CursorSnapshot> {
    let cg = state.cursor_guard.clone();
    tauri::async_runtime::spawn_blocking(move || cg.inspect_now())
        .await
        .map_err(|e| AppError::System(format!("读取光标限制快照失败: {e}")))
}

#[tauri::command]
async fn scan_windows_by_size(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    target_w: i32,
    target_h: i32,
    tolerance: Option<i32>,
    include_hidden: Option<bool>,
) -> AppResult<Vec<CursorWindowMatch>> {
    let cg = state.cursor_guard.clone();
    let tol = tolerance.unwrap_or(40);
    let hidden = include_hidden.unwrap_or(true);
    tauri::async_runtime::spawn_blocking(move || {
        cg.scan_windows_by_size(target_w, target_h, tol, hidden)
    })
    .await
    .map_err(|e| AppError::System(format!("扫描桌面窗口尺寸失败: {e}")))
}

#[tauri::command]
async fn scan_cursor_suspect_processes(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<Vec<CursorBinarySuspect>> {
    let cg = state.cursor_guard.clone();
    tauri::async_runtime::spawn_blocking(move || cg.scan_suspect_processes())
        .await
        .map_err(|e| AppError::System(format!("扫描嫌疑进程特征失败: {e}")))
}

#[tauri::command]
fn clear_cursor_guard_events(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<()> {
    state.cursor_guard.clear_events()
}

#[tauri::command]
async fn get_bluetooth_status(state: State<'_, AppState>) -> AppResult<BluetoothGuardStatus> {
    let bt = state.bt_guard.clone();
    tauri::async_runtime::spawn_blocking(move || bt.scan_and_status(false))
        .await
        .map_err(|e| AppError::System(format!("读取无线外设电量失败: {e}")))
}

#[tauri::command]
async fn refresh_bluetooth_devices(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    emit_alerts: Option<bool>,
) -> AppResult<BluetoothGuardStatus> {
    let bt = state.bt_guard.clone();
    let emit = emit_alerts.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || bt.scan_and_status(emit))
        .await
        .map_err(|e| AppError::System(format!("刷新无线外设电量失败: {e}")))
}

#[tauri::command]
async fn save_bluetooth_config(
    _flight: quietshift::Work,
    app: AppHandle,
    state: State<'_, AppState>,
    config: BluetoothGuardConfig,
) -> AppResult<BluetoothGuardStatus> {
    let bt = state.bt_guard.clone();
    let st = tauri::async_runtime::spawn_blocking(move || bt.update_config(config))
        .await
        .map_err(|e| AppError::System(format!("保存外设低电提醒配置失败: {e}")))??;
    if app.get_webview_window(tray::MAIN_WINDOW_LABEL).is_some() {
        let _ = app.emit("windeck://bt-config", &st.config);
    }
    Ok(st)
}

#[tauri::command]
fn clear_bluetooth_events(_flight: quietshift::Work, state: State<'_, AppState>) -> AppResult<()> {
    state.bt_guard.clear_events()
}

#[tauri::command]
fn set_bluetooth_panel_active(_flight: quietshift::Work, state: State<'_, AppState>, active: bool) {
    state.bt_guard.set_panel_active(active);
}

#[tauri::command]
async fn probe_icmp_ping(
    _flight: quietshift::Work,
    host: String,
    timeout_ms: Option<u32>,
) -> AppResult<PingProbeResult> {
    let t = timeout_ms.unwrap_or(1_500);
    tauri::async_runtime::spawn_blocking(move || crate::core::ping_trace::probe_ping(&host, t))
        .await
        .map_err(|e| AppError::System(format!("Ping 探测异常: {e}")))?
}

#[tauri::command]
async fn run_icmp_traceroute(
    _flight: quietshift::Work,
    host: String,
    max_hops: Option<u8>,
    timeout_ms: Option<u32>,
    probes_per_hop: Option<u8>,
) -> AppResult<TracerouteResult> {
    let mh = max_hops.unwrap_or(20);
    let t = timeout_ms.unwrap_or(1_000);
    let p = probes_per_hop.unwrap_or(3);
    tauri::async_runtime::spawn_blocking(move || {
        crate::core::ping_trace::run_traceroute(&host, mh, t, p)
    })
    .await
    .map_err(|e| AppError::System(format!("路由追踪异常: {e}")))?
}

#[tauri::command]
fn cancel_icmp_traceroute(_flight: quietshift::Work) {
    crate::core::ping_trace::cancel_traceroute();
}

#[tauri::command]
fn sample_cursor_color(grid_radius: Option<u32>) -> AppResult<ColorSampleResult> {
    crate::core::quick_tools::sample_cursor_color(grid_radius.unwrap_or(5))
}

#[tauri::command]
async fn list_system_fonts() -> AppResult<Vec<SystemFontEntry>> {
    tauri::async_runtime::spawn_blocking(crate::core::quick_tools::list_system_fonts)
        .await
        .map_err(|e| AppError::System(format!("枚举系统字体失败: {e}")))?
}

#[tauri::command]
fn clipboard_quick_action(mode: String) -> AppResult<ClipboardActionResult> {
    crate::core::quick_tools::clipboard_quick_action(&mode)
}

#[tauri::command]
async fn get_codex_report(state: State<'_, AppState>) -> AppResult<CodexReport> {
    let monitor = state.codex_monitor.clone();
    tauri::async_runtime::spawn_blocking(move || monitor.report())
        .await
        .map_err(|e| AppError::System(format!("读取 Codex 诊断记录失败: {e}")))?
}

#[tauri::command]
fn check_codex_now(_flight: quietshift::Work, state: State<'_, AppState>, web: bool) {
    state.codex_monitor.check_now(web);
}

#[tauri::command]
async fn set_codex_monitor(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    enabled: bool,
) -> AppResult<()> {
    let monitor = state.codex_monitor.clone();
    tauri::async_runtime::spawn_blocking(move || monitor.set_enabled(enabled))
        .await
        .map_err(|e| AppError::System(format!("更新 Codex 监测设置失败: {e}")))?
}

#[tauri::command]
async fn clear_codex_history(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let monitor = state.codex_monitor.clone();
    tauri::async_runtime::spawn_blocking(move || monitor.clear())
        .await
        .map_err(|e| AppError::System(format!("清除 Codex 采样失败: {e}")))?
}

#[tauri::command]
async fn get_proxy_traffic_status(state: State<'_, AppState>) -> AppResult<ProxyTrafficStatus> {
    let pt = state.proxy_traffic.clone();
    tauri::async_runtime::spawn_blocking(move || pt.status())
        .await
        .map_err(|e| AppError::System(format!("读取梯子流量监控状态失败: {e}")))
}

#[tauri::command]
async fn save_proxy_traffic_config(
    _flight: quietshift::Work,
    app: AppHandle,
    state: State<'_, AppState>,
    config: ProxyTrafficConfig,
) -> AppResult<ProxyTrafficStatus> {
    let pt = state.proxy_traffic.clone();
    let status = tauri::async_runtime::spawn_blocking(move || pt.save_config(config))
        .await
        .map_err(|e| AppError::System(format!("保存梯子流量监控配置失败: {e}")))??;
    if let Some(handles) = app.state::<AppState>().tray.lock().as_ref() {
        handles.sync_proxy_traffic(status.config.enabled);
    }
    if app.get_webview_window(tray::MAIN_WINDOW_LABEL).is_some() {
        let _ = app.emit("windeck://proxy-traffic-config", &status.config);
    }
    Ok(status)
}

#[tauri::command]
async fn get_proxy_traffic_report(
    state: State<'_, AppState>,
    range: Option<String>,
) -> AppResult<ProxyTrafficReport> {
    let pt = state.proxy_traffic.clone();
    let r = range.unwrap_or_else(|| "today".into());
    tauri::async_runtime::spawn_blocking(move || pt.query_report(&r))
        .await
        .map_err(|e| AppError::System(format!("查询梯子流量统计记录失败: {e}")))?
}

#[tauri::command]
async fn test_proxy_controller(
    _flight: quietshift::Work,
    url: String,
    secret: Option<String>,
) -> AppResult<ProxyControllerTestResult> {
    let sec = secret.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        crate::core::proxy_traffic::test_proxy_controller(&url, &sec)
    })
    .await
    .map_err(|e| AppError::System(format!("测试本地控制器连接异常: {e}")))?
}

#[tauri::command]
async fn clear_proxy_traffic_history(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<ProxyTrafficStatus> {
    let pt = state.proxy_traffic.clone();
    tauri::async_runtime::spawn_blocking(move || pt.clear_history())
        .await
        .map_err(|e| AppError::System(format!("清空梯子流量历史记录失败: {e}")))?
}

#[tauri::command]
async fn restart_as_admin(
    _flight: quietshift::Work,
    app: AppHandle,
    open_route: Option<String>,
) -> AppResult<String> {
    if system_info::is_current_process_elevated() {
        return Ok("当前已处于管理员权限运行".into());
    }
    let clean_route = match open_route
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(r) => {
            if r.len() > 64
                || !r
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':'))
            {
                return Err(AppError::InvalidInput("非法的重启目标页面参数".into()));
            }
            Some(r.to_string())
        }
        None => None,
    };

    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(move || -> AppResult<()> {
            use windows::core::PCWSTR;
            use windows::Win32::UI::Shell::ShellExecuteW;
            use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

            let exe = quietshift::entry()
                .map_err(|e| AppError::System(format!("无法获取当前程序路径: {e}")))?;
            let pid = quietshift::entry_pid();
            let params = match clean_route {
                Some(r) => format!("--wait-pid {pid} --open {r}"),
                None => format!("--wait-pid {pid}"),
            };
            let verb_w = win_util::to_wide("runas");
            let exe_w = win_util::to_wide(&exe.to_string_lossy());
            let params_w = win_util::to_wide(&params);
            let hinst = unsafe {
                ShellExecuteW(
                    None,
                    PCWSTR(verb_w.as_ptr()),
                    PCWSTR(exe_w.as_ptr()),
                    PCWSTR(params_w.as_ptr()),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                )
            };
            let code = hinst.0 as isize;
            if code <= 32 {
                return Err(AppError::System(format!(
                    "未能以管理员身份重启（可能已取消 UAC 授权，code={code}）"
                )));
            }
            Ok(())
        })
        .await
        .map_err(|e| AppError::System(format!("以管理员身份重启异常: {e}")))??;

        let app_handle = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(140));
            tray::request_full_exit(&app_handle);
        });
        Ok("正在以管理员身份重启 WinDeck…".into())
    }
    #[cfg(not(windows))]
    {
        let _ = (app, clean_route);
        Err(AppError::System("仅支持 Windows".into()))
    }
}

#[tauri::command]
fn get_inspector_config(state: State<'_, AppState>) -> crate::core::types::InspectorConfigStatus {
    state.engine.get_inspector_config()
}

#[tauri::command]
fn save_inspector_config(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    input: crate::core::types::InspectorConfigSaveInput,
) -> AppResult<crate::core::types::InspectorConfigStatus> {
    state.engine.save_inspector_config(input)
}

#[tauri::command]
async fn test_inspector_keys(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
) -> AppResult<crate::core::types::InspectorKeyTestResult> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.test_inspector_keys())
        .await
        .map_err(|e| AppError::System(format!("密钥测试任务异常: {e}")))
}

#[tauri::command]
async fn inspect_suspicious_url(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    url: String,
    force_rescan: Option<bool>,
) -> AppResult<crate::core::types::LinkInspectReport> {
    let engine = state.engine.clone();
    let force = force_rescan.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || engine.inspect_suspicious_url(&url, force))
        .await
        .map_err(|e| AppError::System(format!("链接查验任务异常: {e}")))?
}

#[tauri::command]
async fn inspect_suspicious_file(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    path: String,
    run_cloud_hash: Option<bool>,
    run_defender: Option<bool>,
) -> AppResult<crate::core::types::FileInspectReport> {
    let engine = state.engine.clone();
    let cloud = run_cloud_hash.unwrap_or(true);
    let defender = run_defender.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        engine.inspect_suspicious_file(&path, cloud, defender)
    })
    .await
    .map_err(|e| AppError::System(format!("文件查验任务异常: {e}")))?
}

#[tauri::command]
async fn scan_file_defender_now(
    _flight: quietshift::Work,
    state: State<'_, AppState>,
    path: String,
    expected_sha256: String,
) -> AppResult<crate::core::types::FileDefenderScanResult> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || {
        engine.scan_file_defender_now(&path, &expected_sha256)
    })
    .await
    .map_err(|e| AppError::System(format!("Windows 安全中心扫毒异常: {e}")))
}

#[tauri::command]
fn cancel_inspector_scan(_flight: quietshift::Work) {
    crate::core::link_inspector::cancel_active_inspect();
}

#[tauri::command]
fn list_inspector_history(
    state: State<'_, AppState>,
) -> Vec<crate::core::types::InspectorHistoryItem> {
    state.engine.list_inspector_history()
}

#[tauri::command]
fn clear_inspector_history(_flight: quietshift::Work, state: State<'_, AppState>) -> AppResult<()> {
    state.engine.clear_inspector_history()
}

#[tauri::command]
fn open_inspector_external_url(state: State<'_, AppState>, url: String) -> AppResult<()> {
    state.engine.open_inspector_external_url(&url)
}

#[tauri::command]
fn minimize_to_tray_only(app: AppHandle, state: State<'_, AppState>) {
    state.health_runner.clear_warm_caches();
    tray::release_main_window(&app);
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    tray::request_full_exit(&app);
}

// The WebView and tray do not exist yet if the storage layer cannot start.
fn should_retry_database_open(path: &std::path::Path, error: &AppError) -> bool {
    let message = format!(
        "WinDeck 无法初始化本地数据库。\n\n{}\n\n{error}",
        path.display()
    );
    eprintln!("{message}");
    #[cfg(windows)]
    {
        use windows::core::{w, PCWSTR};
        use windows::Win32::UI::WindowsAndMessaging::{
            MessageBoxW, IDRETRY, MB_ICONERROR, MB_OK, MB_RETRYCANCEL,
        };
        let (buttons, hint) = if system_info::is_low_integrity() {
            (
                MB_OK,
                "Windows 正以低完整性运行 WinDeck，无法写入普通用户目录。请使用安装版，或将程序重新构建到普通用户目录后再启动。",
            )
        } else {
            (
                MB_RETRYCANCEL,
                "解决问题后可重试。请勿删除数据库或其日志文件。",
            )
        };
        let text = win_util::to_wide(&format!("{message}\n\n{hint}"));
        unsafe {
            MessageBoxW(
                None,
                PCWSTR(text.as_ptr()),
                w!("WinDeck 启动失败"),
                MB_ICONERROR | buttons,
            ) == IDRETRY
        }
    }
    #[cfg(not(windows))]
    false
}

fn activate(
    app: &AppHandle,
    initial_open: Option<String>,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    use std::os::windows::fs::OpenOptionsExt;
    let base = profile_dir();
    std::fs::create_dir_all(&base)?;
    // Hidden candidates have no access to the writer lease or monitors.
    let lease = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(base.join("session.lock"))?;
    app.manage(lease);
    let data_dir = resolve_data_dir();
    let db_path = data_dir.join("windeck.db");
    let new_profile = matches!(db_path.try_exists(), Ok(false));
    let run_dir = data_dir.join("run");

    let store = loop {
        match Store::open(&db_path) {
            Ok(store) => break Arc::new(store),
            Err(err) if !quietshift::controlled() && should_retry_database_open(&db_path, &err) => {
                continue
            }
            Err(e) => return Err(e.into()),
        }
    };
    let elevation = Arc::new(ElevationManager::new(store.clone(), run_dir));
    let engine = Arc::new(ActionEngine::new(store.clone(), elevation.clone()));

    let elev_check = elevation.clone();
    let can_silent_fn: crate::core::mem_guard::SilentElevationCheck =
        Arc::new(move || elev_check.status().active);
    let elev_purge = elevation.clone();
    let purge_standby_fn: crate::core::mem_guard::PurgeStandbyFn = Arc::new(move || {
        let st = elev_purge.status();
        if !st.active {
            return Err(AppError::ElevationRequired(
                "管理员授权窗已过期，已跳过自动清空备用列表以避免弹出 UAC".into(),
            ));
        }
        if st.is_self_elevated {
            crate::core::hardware::purge_standby_memory_direct().map(|_| ())
        } else {
            elev_purge
                .execute(ElevatedCommand::PurgeStandbyMemory)
                .map(|_| ())
        }
    });
    let initial_settings = store.get_settings().unwrap_or_default();
    let mem_guard = MemoryGuard::new(store.clone(), can_silent_fn, purge_standby_fn);
    let commit_guard = CommitGuard::new(store.clone());
    let cpu_guard = CpuGuard::new(store.clone());
    let cursor_guard = CursorGuard::new(store.clone());
    let bt_guard = BluetoothGuard::new(store.clone());
    let ip_guard = IpGuard::new(store.clone());
    let codex_monitor = CodexMonitor::new(store.clone());
    let proxy_traffic = ProxyTrafficGuard::new(store.clone());
    let float_ball = FloatBallManager::new(store, initial_settings, ip_guard.snapshot_only());
    let health_runner = Arc::new(crate::core::specs::HealthCheckRunner::new());

    let state = AppState {
        engine,
        elevation,
        mem_guard,
        commit_guard,
        cpu_guard,
        cursor_guard,
        bt_guard,
        ip_guard,
        codex_monitor,
        proxy_traffic,
        float_ball,
        health_runner,
        quitting: AtomicBool::new(false),
        exit_ready: AtomicBool::new(false),
        native_backdrop_active: AtomicBool::new(false),
        tray: Mutex::new(None),
        pending_open_route: Mutex::new(initial_open),
        weather_intro: AtomicBool::new(new_profile),
    };

    app.manage(state);
    streaming::activate(app);
    quietshift::changed(app);
    let handles = tray::setup_tray(app)?;
    *app.state::<AppState>().tray.lock() = Some(handles);
    let h_codex = app.clone();
    app.state::<AppState>().codex_monitor.start(move || {
        if h_codex
            .get_webview_window(tray::MAIN_WINDOW_LABEL)
            .is_some()
        {
            let _ = h_codex.emit("windeck://codex-check", ());
        }
    })?;
    app.state::<AppState>().commit_guard.start();
    let h_tick = app.clone();
    app.state::<AppState>()
        .mem_guard
        .set_tick_callback(Arc::new(move |tick| {
            let tip = crate::core::mem_guard::format_tray_tooltip(tick);
            tray::update_tray_tooltip(&h_tick, &tip);
            if tick
                .new_event
                .as_ref()
                .is_some_and(|ev| ev.actual_mode != "skipped")
            {
                h_tick.state::<AppState>().float_ball.trigger_trim_flash();
            }
            if h_tick.get_webview_window(tray::MAIN_WINDOW_LABEL).is_some() {
                let _ = h_tick.emit("windeck://mem-tick", tick);
            }
        }));
    let h_fb = app.clone();
    app.state::<AppState>()
        .float_ball
        .set_callback(Arc::new(move |ev| {
            let Ok(_flight) = quietshift::Work::begin() else {
                return;
            };
            match ev {
                FloatBallEvent::OpenRoute(route) => {
                    *h_fb.state::<AppState>().pending_open_route.lock() = Some(route.clone());
                    let _ = tray::ensure_main_window(&h_fb);
                    let _ = h_fb.emit("windeck://navigate", route);
                }
                FloatBallEvent::TrimMemoryNow => {
                    let st = h_fb.state::<AppState>();
                    let res = st.engine.execute_action(
                        "hardware.memory.optimize",
                        &serde_json::json!({ "mode": "working_set" }),
                    );
                    st.health_runner.clear_warm_caches();
                    if res.is_ok() {
                        st.mem_guard.record_manual_release_point();
                        st.float_ball.trigger_trim_flash();
                    }
                }
                FloatBallEvent::CheckIpNow => {
                    let _ = h_fb.state::<AppState>().ip_guard.check_now(true);
                }
                FloatBallEvent::ConfigChanged(cfg) => {
                    if let Some(handles) = h_fb.state::<AppState>().tray.lock().as_ref() {
                        handles.sync_float_ball(cfg.enabled);
                    }
                    if h_fb.get_webview_window(tray::MAIN_WINDOW_LABEL).is_some() {
                        let _ = h_fb.emit("windeck://float-ball-config", &cfg);
                    }
                }
            }
        }));
    let h_ip = app.clone();
    app.state::<AppState>()
        .ip_guard
        .set_tick_callback(Arc::new(move |tick, should_flash| {
            h_ip.state::<AppState>()
                .float_ball
                .sync_ip_snapshot(tick.snapshot.clone(), should_flash);
            if h_ip.get_webview_window(tray::MAIN_WINDOW_LABEL).is_some() {
                let _ = h_ip.emit("windeck://ip-tick", tick);
            }
        }));
    let h_cpu = app.clone();
    app.state::<AppState>()
        .cpu_guard
        .set_tick_callback(Arc::new(move |tick| {
            if h_cpu.get_webview_window(tray::MAIN_WINDOW_LABEL).is_some() {
                let _ = h_cpu.emit("windeck://cpu-tick", tick);
            }
        }));
    let h_cursor = app.clone();
    app.state::<AppState>()
        .cursor_guard
        .set_tick_callback(Arc::new(move |tick| {
            if h_cursor
                .get_webview_window(tray::MAIN_WINDOW_LABEL)
                .is_some()
            {
                let _ = h_cursor.emit("windeck://cursor-tick", tick);
            }
        }));
    let h_bt = app.clone();
    app.state::<AppState>()
        .bt_guard
        .set_tick_callback(Arc::new(move |tick| {
            if h_bt.get_webview_window(tray::MAIN_WINDOW_LABEL).is_some() {
                let _ = h_bt.emit("windeck://bt-tick", tick);
            }
        }));
    let h_pt = app.clone();
    app.state::<AppState>()
        .proxy_traffic
        .set_tick_callback(Arc::new(move |tick, _quota_alert| {
            if h_pt.get_webview_window(tray::MAIN_WINDOW_LABEL).is_some() {
                let _ = h_pt.emit("windeck://proxy-traffic-tick", tick);
            }
        }));
    let h_upd = app.clone();
    crate::core::updater::set_update_state_callback(Arc::new(move |status| {
        tray::sync_tray_update_status(&h_upd, status);
        if h_upd.get_webview_window(tray::MAIN_WINDOW_LABEL).is_some() {
            let _ = h_upd.emit("windeck://update-state", status);
        }
    }));
    let h_insp = app.clone();
    crate::core::link_inspector::set_progress_callback(Arc::new(move |ev| {
        if h_insp.get_webview_window(tray::MAIN_WINDOW_LABEL).is_some() {
            let _ = h_insp.emit("windeck://inspector-progress", ev);
        }
    }));
    weather_window::restore(app);
    Ok(())
}

fn wake(app: &AppHandle, target: Option<String>) {
    if let Some(ref t) = target {
        *app.state::<AppState>().pending_open_route.lock() = Some(t.clone());
    }
    let _ = tray::ensure_main_window(app);
    if let Some(t) = target {
        let _ = app.emit("windeck://navigate", t);
    }
}

fn typed(
    f: impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static,
) -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static {
    f
}

pub fn run() {
    let raw_args: Vec<String> = std::env::args().collect();
    wait_for_previous_pid_if_requested(&raw_args);
    if quietshift::start(&raw_args) {
        return;
    }
    let start_minimized = raw_args.iter().any(|a| a == "--minimized");
    let initial_open = extract_open_arg(&raw_args);
    let context = quietshift::context();
    taskbar::identify_process(&context.config().identifier);
    let mut builder = tauri::Builder::default();
    if !quietshift::controlled() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if app.try_state::<AppState>().is_some() {
                wake(app, extract_open_arg(&args))
            }
        }));
    }
    let handler = typed(tauri::generate_handler![
        quietshift::host::quietshift_attach,
        quietshift::host::quietshift_reply,
        quietshift::quietshift_status,
        quietshift::quietshift_choose,
        quietshift::quietshift_retry,
        mijia::mijia,
        streaming::streaming,
        #[cfg(windows)]
        mirror::mirror_action,
        #[cfg(windows)]
        mirror::mirror_frame,
        #[cfg(windows)]
        mirror::mirror_input,
        get_overview,
        list_actions,
        preview_action,
        execute_action,
        rollback_audit,
        list_audits,
        get_settings,
        save_settings,
        get_native_backdrop_active,
        get_elevation_status,
        unlock_elevation,
        lock_elevation,
        open_native_tool,
        reveal_in_explorer,
        get_startup_inventory,
        get_power_state,
        query_power_requests_elevated,
        get_schedule_state,
        get_services_snapshot,
        get_network_snapshot,
        get_display_audio_snapshot,
        identify_monitors,
        confirm_display_change,
        revert_display_change,
        get_pending_display_change_secs,
        get_tweaks_snapshot,
        #[cfg(windows)]
        get_input_method_snapshot,
        #[cfg(windows)]
        input_method_live_state,
        #[cfg(windows)]
        input_method_key,
        #[cfg(windows)]
        switch_input_method,
        #[cfg(windows)]
        start_input_process,
        #[cfg(windows)]
        open_wetype_settings,
        get_security_snapshot,
        query_defender_elevated,
        get_dashboard_extra,
        take_pending_open_route,
        get_ecoqos_snapshot,
        get_timesync_snapshot,
        probe_ntp_servers,
        list_wifi_passwords,
        benchmark_dns,
        query_public_ip,
        sample_network_traffic,
        list_all_env_vars,
        list_context_menu_items,
        list_disallowed_certs,
        inspect_file_cert,
        #[cfg(windows)]
        get_default_browser_snapshot,
        #[cfg(windows)]
        open_default_browser_settings,
        list_installed_apps,
        scan_desktop_caches,
        list_winget_upgrades,
        search_winget_packages,
        list_driver_store,
        get_features_and_runtimes,
        get_disk_health,
        storage_drives,
        cancel_disk_space,
        analyze_disk_space,
        scan_app_caches,
        get_memory_snapshot,
        find_file_locks,
        list_windows,
        #[cfg(windows)]
        crate::core::hmcl::environment::inspect_hmcl_environment,
        #[cfg(windows)]
        crate::core::hmcl::download_hmcl,
        #[cfg(windows)]
        crate::core::hmcl::cancel_hmcl,
        #[cfg(windows)]
        crate::core::hmcl::open_hmcl_site,
        list_external_tools,
        inspect_exe_meta,
        launch_external_tool,
        list_favorites,
        save_favorites,
        take_weather_intro,
        get_dashboard_layout,
        save_dashboard_layout,
        weather_window::weather_clock_hour12,
        weather_window::open_weather_window,
        weather_window::set_weather_city,
        crate::core::ip_guard::weather::locate_weather_city,
        list_history,
        record_history,
        export_config_bundle,
        read_crash_logs,
        get_hardware_specs,
        export_hardware_specs_file,
        run_health_check,
        start_health_check,
        get_health_check_status,
        cancel_health_check,
        list_uwp_apps,
        inspect_winget_export_file,
        list_speedtest_nodes,
        get_active_net_route,
        run_speed_test,
        list_speedtest_history,
        clear_speedtest_history,
        pick_path_dialog,
        create_desktop_shortcut,
        check_app_update,
        get_update_overview,
        trigger_auto_update_check,
        dismiss_update_banner,
        snooze_update_reminder,
        skip_update_version,
        open_release_url,
        start_update_download,
        get_update_download_status,
        cancel_update_download,
        apply_downloaded_update,
        reveal_downloaded_update,
        get_commit_guard_status,
        save_commit_guard_config,
        inspect_commit_now,
        get_commit_members,
        get_commit_history,
        export_commit_history,
        clear_commit_history,
        get_memory_guard_status,
        save_memory_guard_config,
        clear_memory_guard_events,
        sync_glass_tints,
        get_float_ball_status,
        save_float_ball_config,
        reset_float_ball_position,
        get_ip_guard_status,
        save_ip_guard_config,
        check_ip_now,
        clear_ip_guard_events,
        ack_ip_guard_unread,
        get_cpu_guard_status,
        save_cpu_guard_config,
        release_cpu_guard_now,
        clear_cpu_guard_events,
        diagnose_stutter_now,
        get_cargo_jobs_status,
        get_cursor_guard_status,
        save_cursor_guard_config,
        unlock_cursor_now,
        inspect_cursor_now,
        scan_windows_by_size,
        scan_cursor_suspect_processes,
        clear_cursor_guard_events,
        get_bluetooth_status,
        refresh_bluetooth_devices,
        save_bluetooth_config,
        clear_bluetooth_events,
        set_bluetooth_panel_active,
        probe_icmp_ping,
        run_icmp_traceroute,
        cancel_icmp_traceroute,
        sample_cursor_color,
        list_system_fonts,
        clipboard_quick_action,
        get_codex_report,
        check_codex_now,
        set_codex_monitor,
        clear_codex_history,
        get_proxy_traffic_status,
        save_proxy_traffic_config,
        get_proxy_traffic_report,
        test_proxy_controller,
        clear_proxy_traffic_history,
        get_inspector_config,
        save_inspector_config,
        test_inspector_keys,
        inspect_suspicious_url,
        inspect_suspicious_file,
        scan_file_defender_now,
        cancel_inspector_scan,
        list_inspector_history,
        clear_inspector_history,
        open_inspector_external_url,
        restart_as_admin,
        minimize_to_tray_only,
        quit_app,
    ]);
    let app = builder
        .manage(Arc::new(crate::core::hardware::space::Controller::default()))
        .manage(Arc::new(mijia::Controller::default()))
        .setup(move |app| {
            if quietshift::controlled() {
                quietshift::host::listen(app.handle().clone())?;
            } else {
                activate(app.handle(), initial_open)?;
                if !start_minimized {
                    tray::ensure_main_window(app.handle())?;
                } else {
                    tray::reclaim_idle_memory(app.handle());
                }
            }
            Ok(())
        })
        .invoke_handler(move |req: tauri::ipc::Invoke<tauri::Wry>| {
            let name = req.message.command();
            if req.message.webview().label() == "phone-mirror"
                && !matches!(name, "mirror_action" | "mirror_frame" | "mirror_input")
            {
                req.resolver.reject("denied");
                return true;
            }
            if !matches!(name, "quietshift_attach" | "quietshift_reply")
                && (quietshift::sealed() || req.message.webview().try_state::<AppState>().is_none())
            {
                req.resolver.reject("WinDeck is transferring ownership");
                return true;
            }
            handler(req)
        })
        .build(context)
        .expect("error while building WinDeck application");

    app.run(|app_handle, event| {
        if let RunEvent::ExitRequested { api, .. } = event {
            let Some(state) = app_handle.try_state::<AppState>() else {
                if !quietshift::host::stopping() {
                    api.prevent_exit();
                }
                return;
            };
            if !state.exit_ready.load(Ordering::SeqCst) {
                // Keep pure Rust tray resident after the WebView2 window is destroyed,
                // and hold exit open until `request_full_exit` completes bounded cleanup.
                api.prevent_exit();
            }
        }
    });
}
