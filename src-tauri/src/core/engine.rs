use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::{Mutex, RwLock};
use serde_json::Value;

use crate::core::actions::{
    build_registry, ActionHandler, ElevatedExecutor, ExecutionContext, PendingPowerSlot,
};
use crate::core::display;
use crate::core::error::{AppError, AppResult};
use crate::core::network;
use crate::core::power;
use crate::core::profiles;
use crate::core::schedule;
use crate::core::security;
use crate::core::services;
use crate::core::startup;
use crate::core::store::Store;
use crate::core::system_info;
use crate::core::tweaks;
use crate::core::types::{
    ActionPreview, ActionResult, ActionSpec, AppSettings, AuditEntry, DashboardExtra, DbStats,
    DefenderInfo, DisplayAudioSnapshot, ElevatedCommand, KeepAwakeMode, NetworkSnapshot,
    PowerStateSnapshot, ScheduleStateSnapshot, SecuritySnapshot, ServicesSnapshot,
    StartupInventory, SystemOverview, TweaksSnapshot,
};

/// Decoupled application core. Contains zero Tauri dependencies so it can serve
/// both native IPC and an optional future local/LAN HTTP (axum) adapter.
pub struct ActionEngine {
    store: Arc<Store>,
    elevated: Arc<dyn ElevatedExecutor>,
    handlers: HashMap<String, Arc<dyn ActionHandler>>,
    keep_awake: RwLock<KeepAwakeMode>,
    pending_power: RwLock<PendingPowerSlot>,
    exec_lock: Mutex<()>,
}

impl ActionEngine {
    pub fn new(store: Arc<Store>, elevated: Arc<dyn ElevatedExecutor>) -> Self {
        let mut handlers = HashMap::new();
        for handler in build_registry() {
            handlers.insert(handler.spec().id, handler);
        }
        Self {
            store,
            elevated,
            handlers,
            keep_awake: RwLock::new(KeepAwakeMode::Off),
            pending_power: RwLock::new(None),
            exec_lock: Mutex::new(()),
        }
    }

    #[cfg(test)]
    pub(crate) fn register_handler_for_test(&mut self, handler: Arc<dyn ActionHandler>) {
        self.handlers.insert(handler.spec().id, handler);
    }

    fn ctx(&self) -> ExecutionContext<'_> {
        ExecutionContext {
            store: &self.store,
            keep_awake: &self.keep_awake,
            pending_power: &self.pending_power,
            elevated: self.elevated.as_ref(),
        }
    }

    fn get_handler(&self, action_id: &str) -> AppResult<&Arc<dyn ActionHandler>> {
        self.handlers
            .get(action_id)
            .ok_or_else(|| AppError::UnknownAction(action_id.to_string()))
    }

    pub fn list_actions(&self) -> Vec<ActionSpec> {
        let mut specs: Vec<ActionSpec> = self.handlers.values().map(|h| h.spec()).collect();
        specs.sort_by(|a, b| a.module.cmp(&b.module).then(a.id.cmp(&b.id)));
        specs
    }

    pub fn preview_action(&self, action_id: &str, input: &Value) -> AppResult<ActionPreview> {
        let handler = self.get_handler(action_id)?;
        handler.preview(input, &self.ctx())
    }

    /// Unified pipeline: `read -> diff -> backup(snapshot) -> apply -> audit`.
    /// Serialized with `exec_lock` to prevent concurrent snapshot/apply/rollback interleaving.
    pub fn execute_action(&self, action_id: &str, input: &Value) -> AppResult<ActionResult> {
        let _exec_guard = self.exec_lock.lock();
        let handler = self.get_handler(action_id)?;
        let spec = handler.spec();
        let ctx = self.ctx();

        let preview = handler.preview(input, &ctx)?;
        let before_json = serde_json::to_string(&preview.before)?;

        if !preview.changed {
            let audit = self.store.insert_audit(
                &spec.module,
                &spec.id,
                &spec.title,
                spec.risk,
                false,
                "noop",
                "目标状态与当前一致，未执行变更",
                &before_json,
                &before_json,
                None,
                None,
            )?;
            return Ok(ActionResult {
                audit_id: audit.id,
                snapshot_id: None,
                action_id: spec.id,
                status: "noop".to_string(),
                message: "状态未发生变化，已跳过".to_string(),
                elevated: false,
                before: preview.before.clone(),
                after: preview.before,
                rollback_available: false,
            });
        }

        let snapshot_pair = if spec.reversible {
            let snap_payload = handler.capture_snapshot(input, &preview, &ctx)?;
            let snap_json = serde_json::to_string(&snap_payload)?;
            let snap = self
                .store
                .insert_snapshot(&spec.module, &spec.id, &spec.title, &snap_json)?;
            Some((snap.id, snap_payload))
        } else {
            None
        };
        let snapshot_id = snapshot_pair.as_ref().map(|(id, _)| id.clone());

        match handler.apply(input, &ctx) {
            Ok((summary, after, used_elevation)) => {
                let after_json = serde_json::to_string(&after)?;
                let audit = self.store.insert_audit(
                    &spec.module,
                    &spec.id,
                    &spec.title,
                    spec.risk,
                    used_elevation,
                    "success",
                    &summary,
                    &before_json,
                    &after_json,
                    snapshot_id.as_deref(),
                    None,
                )?;
                Ok(ActionResult {
                    audit_id: audit.id,
                    snapshot_id: snapshot_id.clone(),
                    action_id: spec.id,
                    status: "success".to_string(),
                    message: summary,
                    elevated: used_elevation,
                    before: preview.before,
                    after,
                    rollback_available: snapshot_id.is_some(),
                })
            }
            Err(err) => {
                let err_msg = err.to_string();
                let logged_elevated = preview.requires_elevation
                    && !matches!(err, AppError::ElevationCancelled(_));
                let is_pre_mutation_err = matches!(
                    err,
                    AppError::InvalidInput(_)
                        | AppError::ElevationCancelled(_)
                        | AppError::UnknownAction(_)
                        | AppError::ElevationRequired(_)
                );

                if let Some((ref snap_id, ref snap_payload)) = snapshot_pair {
                    if !is_pre_mutation_err {
                        match handler.rollback(snap_payload, &ctx) {
                            Ok((rb_summary, rb_after, _rb_elev)) => {
                                let after_json = serde_json::to_string(&rb_after)
                                    .unwrap_or_else(|_| "null".to_string());
                                let _ = self.store.insert_audit_failed_reverted(
                                    snap_id,
                                    &spec.module,
                                    &spec.id,
                                    &spec.title,
                                    spec.risk,
                                    logged_elevated,
                                    &format!(
                                        "执行失败，已自动回滚部分变更（{rb_summary}）: {err_msg}"
                                    ),
                                    &before_json,
                                    &after_json,
                                    Some(&err_msg),
                                );
                                return Err(append_reverted_note(err));
                            }
                            Err(rb_err) => {
                                let actual_after =
                                    handler.read_state(&ctx).unwrap_or(Value::Null);
                                let after_json = serde_json::to_string(&actual_after)
                                    .unwrap_or_else(|_| "null".to_string());
                                let combined_err = format!(
                                    "{err_msg}（自动补偿回滚未完成: {rb_err}，请在审计日志中手动回滚）"
                                );
                                let _ = self.store.insert_audit(
                                    &spec.module,
                                    &spec.id,
                                    &spec.title,
                                    spec.risk,
                                    logged_elevated,
                                    "partial_failed",
                                    &format!("部分执行失败（可回滚）: {err_msg}"),
                                    &before_json,
                                    &after_json,
                                    Some(snap_id.as_str()),
                                    Some(&combined_err),
                                );
                                return Err(err);
                            }
                        }
                    } else if matches!(err, AppError::ElevationRequired(_)) {
                        // A multi-step handler may have written an un-elevated step before hitting
                        // ElevationRequired; preserve the snapshot as `partial_failed` with real state.
                        let actual_after = handler.read_state(&ctx).unwrap_or(Value::Null);
                        let after_json = serde_json::to_string(&actual_after)
                            .unwrap_or_else(|_| "null".to_string());
                        let _ = self.store.insert_audit(
                            &spec.module,
                            &spec.id,
                            &spec.title,
                            spec.risk,
                            logged_elevated,
                            "partial_failed",
                            &format!("权限不足导致中止（可回滚）: {err_msg}"),
                            &before_json,
                            &after_json,
                            Some(snap_id.as_str()),
                            Some(&err_msg),
                        );
                        return Err(err);
                    }
                }

                let actual_after = handler.read_state(&ctx).unwrap_or(Value::Null);
                let after_json = serde_json::to_string(&actual_after)
                    .unwrap_or_else(|_| "null".to_string());
                let _ = self.store.insert_audit(
                    &spec.module,
                    &spec.id,
                    &spec.title,
                    spec.risk,
                    logged_elevated,
                    "failed",
                    &format!("执行失败: {err_msg}"),
                    &before_json,
                    &after_json,
                    snapshot_id.as_deref(),
                    Some(&err_msg),
                );
                Err(err)
            }
        }
    }

    pub fn rollback_audit(&self, audit_id: &str) -> AppResult<ActionResult> {
        let _exec_guard = self.exec_lock.lock();
        let entry = self
            .store
            .get_audit(audit_id)?
            .ok_or_else(|| AppError::NotFound(format!("审计记录 {audit_id}")))?;
        if entry.rolled_back {
            return Err(AppError::RollbackUnavailable("该记录已回滚过".into()));
        }
        if entry.status != "success" && entry.status != "partial_failed" {
            return Err(AppError::RollbackUnavailable(
                "仅支持回滚执行成功或部分失败的记录".into(),
            ));
        }
        let snap_id = entry
            .snapshot_id
            .as_deref()
            .ok_or_else(|| AppError::RollbackUnavailable("该记录无关联快照".into()))?;
        let snap = self
            .store
            .get_snapshot(snap_id)?
            .ok_or_else(|| AppError::NotFound(format!("快照 {snap_id}")))?;
        let snap_payload: Value = serde_json::from_str(&snap.payload_json)?;

        let handler = self.get_handler(&entry.action_id)?;
        let spec = handler.spec();
        let ctx = self.ctx();
        let current_before = handler.read_state(&ctx).unwrap_or(Value::Null);
        let current_before_json =
            serde_json::to_string(&current_before).unwrap_or_else(|_| "null".to_string());

        let (summary, after, used_elevation) = match handler.rollback(&snap_payload, &ctx) {
            Ok(v) => v,
            Err(err) => {
                let err_msg = err.to_string();
                let after_failed = handler.read_state(&ctx).unwrap_or(Value::Null);
                let after_failed_json = serde_json::to_string(&after_failed)
                    .unwrap_or_else(|_| "null".to_string());
                let _ = self.store.insert_audit(
                    &spec.module,
                    &spec.id,
                    &format!("回滚失败：{}", spec.title),
                    spec.risk,
                    (spec.requires_elevation || entry.elevated)
                        && !matches!(err, AppError::ElevationCancelled(_)),
                    "rollback_failed",
                    &format!("回滚失败: {err_msg}"),
                    &current_before_json,
                    &after_failed_json,
                    Some(&snap.id),
                    Some(&err_msg),
                );
                return Err(err);
            }
        };
        let after_json = serde_json::to_string(&after)?;

        let rollback_audit = self.store.commit_rollback(
            &entry.id,
            &snap.id,
            &spec.module,
            &spec.id,
            &format!("回滚：{}", spec.title),
            spec.risk,
            used_elevation,
            &summary,
            &current_before_json,
            &after_json,
        )?;

        Ok(ActionResult {
            audit_id: rollback_audit.id,
            snapshot_id: Some(snap.id),
            action_id: spec.id,
            status: "rolled_back".to_string(),
            message: summary,
            elevated: used_elevation,
            before: current_before,
            after,
            rollback_available: false,
        })
    }

    pub fn list_audits(
        &self,
        limit: usize,
        module_filter: Option<&str>,
        query: Option<&str>,
    ) -> AppResult<Vec<AuditEntry>> {
        self.store.list_audits(limit, module_filter, query)
    }

    pub fn get_settings(&self) -> AppResult<AppSettings> {
        self.store.get_settings()
    }

    pub fn save_settings(&self, settings: AppSettings) -> AppResult<AppSettings> {
        self.store.save_settings(settings)
    }

    pub fn transfer_busy(&self) -> bool {
        self.exec_lock.try_lock().is_none()
            || self.pending_power.read().is_some()
            || self.keep_awake_mode() != KeepAwakeMode::Off
    }

    pub fn keep_awake_mode(&self) -> KeepAwakeMode {
        *self.keep_awake.read()
    }

    pub fn db_stats(&self) -> AppResult<DbStats> {
        self.store.stats()
    }

    pub fn get_overview(&self) -> AppResult<SystemOverview> {
        let (
            computer_name,
            os_product_name,
            os_display_version,
            os_build,
            board_vendor,
            board_product,
            cpu_name,
        ) = system_info::os_and_hardware();
        let (mem_total, mem_used, mem_load) = system_info::memory_info();
        let stats = self.store.stats()?;
        let sandbox_note = self.store.get_sandbox_note()?;

        Ok(SystemOverview {
            app_version: crate::core::updater::current_app_version().to_string(),
            app_install_mode: crate::core::updater::detect_install_mode().to_string(),
            computer_name,
            os_product_name,
            os_display_version,
            os_build,
            board_vendor,
            board_product,
            cpu_name,
            uptime_secs: system_info::uptime_secs(),
            memory_total_bytes: mem_total,
            memory_used_bytes: mem_used,
            memory_load_percent: mem_load,
            app_working_set_bytes: system_info::self_working_set_bytes(),
            is_process_elevated: system_info::is_current_process_elevated(),
            keep_awake_mode: self.keep_awake_mode(),
            power: system_info::power_caps(),
            startup_counts: system_info::startup_counts(),
            db_path: stats.path,
            db_size_bytes: stats.size_bytes,
            audit_count: stats.audit_count,
            snapshot_count: stats.snapshot_count,
            sandbox_note,
        })
    }

    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }

    pub fn get_startup_inventory(&self, include_system_tasks: bool) -> AppResult<StartupInventory> {
        startup::list_startup_items(include_system_tasks)
    }

    pub fn get_power_state(&self) -> AppResult<PowerStateSnapshot> {
        power::get_power_state(self.keep_awake_mode())
    }

    pub fn query_power_requests_elevated(&self) -> AppResult<String> {
        let val = self.elevated.execute(ElevatedCommand::QueryPowerRequests)?;
        Ok(val
            .get("output")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string())
    }

    pub fn get_schedule_state(&self) -> ScheduleStateSnapshot {
        let snap = self.pending_power.read().clone();
        schedule::build_schedule_state(snap)
    }

    pub fn get_services_snapshot(
        &self,
        include_microsoft: bool,
        include_ms_tasks: bool,
    ) -> AppResult<ServicesSnapshot> {
        services::get_services_snapshot(include_microsoft, include_ms_tasks)
    }

    pub fn get_network_snapshot(&self, include_ports: bool) -> AppResult<NetworkSnapshot> {
        network::get_network_snapshot(&self.store, include_ports)
    }

    pub fn get_display_audio_snapshot(&self) -> AppResult<DisplayAudioSnapshot> {
        display::get_display_audio_snapshot(&self.store)
    }

    pub fn identify_monitors(
        &self,
        target_key: Option<&str>,
        duration_ms: u32,
    ) -> AppResult<usize> {
        display::identify_monitors(target_key, duration_ms)
    }

    pub fn get_tweaks_snapshot(&self) -> AppResult<TweaksSnapshot> {
        tweaks::get_tweaks_snapshot()
    }

    pub fn get_security_snapshot(&self) -> AppResult<SecuritySnapshot> {
        security::get_security_snapshot()
    }

    pub fn query_defender_elevated(&self) -> AppResult<DefenderInfo> {
        let val = self.elevated.execute(ElevatedCommand::QueryDefender)?;
        Ok(serde_json::from_value(val)?)
    }

    pub fn get_dashboard_extra(&self) -> AppResult<DashboardExtra> {
        profiles::get_dashboard_extra(&self.store, self.keep_awake_mode())
    }

    pub fn get_ecoqos_snapshot(&self) -> AppResult<crate::core::types::EcoQosSnapshot> {
        crate::core::ecoqos::get_ecoqos_snapshot(&self.store)
    }

    pub fn get_timesync_snapshot(&self) -> AppResult<crate::core::types::TimeSyncSnapshot> {
        crate::core::timesync::get_timesync_snapshot()
    }

    pub fn probe_ntp_servers(
        &self,
        extra_host: Option<&str>,
    ) -> Vec<crate::core::types::NtpProbeResult> {
        crate::core::timesync::probe_ntp_servers(extra_host)
    }

    pub fn list_wifi_passwords(&self) -> AppResult<Vec<crate::core::types::WifiProfileSecret>> {
        crate::core::network_extra::list_wifi_passwords()
    }

    pub fn benchmark_dns(&self) -> AppResult<Vec<crate::core::types::DnsBenchResult>> {
        crate::core::network_extra::benchmark_dns()
    }

    pub fn query_public_ip(&self) -> AppResult<crate::core::types::PublicIpInfo> {
        crate::core::network_extra::query_public_ip()
    }

    pub fn sample_network_traffic(
        &self,
        include_connections: bool,
    ) -> AppResult<crate::core::types::TrafficSample> {
        crate::core::network_extra::sample_network_traffic(include_connections)
    }

    pub fn list_all_env_vars(&self) -> AppResult<Vec<crate::core::types::EnvVarEntry>> {
        crate::core::tweaks_extra::list_all_env_vars()
    }

    pub fn list_context_menu_items(&self) -> AppResult<Vec<crate::core::types::ContextMenuItem>> {
        crate::core::tweaks_extra::list_context_menu_items(&self.store)
    }

    pub fn list_disallowed_certs(&self) -> AppResult<Vec<crate::core::types::DisallowedCertInfo>> {
        crate::core::security_extra::list_disallowed_certs()
    }

    pub fn inspect_file_cert(
        &self,
        path: &str,
    ) -> AppResult<crate::core::types::FileCertPreview> {
        crate::core::security_extra::inspect_file_cert(path)
    }

    pub fn list_installed_apps(&self) -> AppResult<Vec<crate::core::types::InstalledAppItem>> {
        crate::core::software::list_installed_apps()
    }

    pub fn list_winget_upgrades(&self) -> AppResult<Vec<crate::core::types::WingetUpgradeItem>> {
        crate::core::software::list_winget_upgrades()
    }

    pub fn search_winget_packages(
        &self,
        query: &str,
    ) -> AppResult<Vec<crate::core::types::WingetSearchItem>> {
        crate::core::software::search_winget_packages(query)
    }

    pub fn list_driver_store(&self) -> AppResult<crate::core::types::DriverStoreSnapshot> {
        crate::core::software::list_driver_store()
    }

    pub fn get_features_and_runtimes(
        &self,
    ) -> AppResult<crate::core::types::FeaturesRuntimesSnapshot> {
        crate::core::software::get_features_and_runtimes()
    }

    pub fn get_disk_health(&self) -> AppResult<crate::core::types::DiskHealthSnapshot> {
        crate::core::hardware::get_disk_health()
    }

    pub fn scan_app_caches(&self, drive: &str) -> AppResult<Vec<crate::core::types::AppCacheItem>> {
        crate::core::hardware::scan_app_caches(drive)
    }

    pub fn get_memory_snapshot(&self) -> AppResult<crate::core::types::MemorySnapshot> {
        crate::core::hardware::get_memory_snapshot()
    }

    pub fn find_file_locks(&self, path: &str) -> AppResult<crate::core::types::FileLockReport> {
        crate::core::toolbox::find_file_locks(path)
    }

    pub fn list_windows(&self) -> AppResult<crate::core::types::WindowManagerSnapshot> {
        crate::core::toolbox::list_windows()
    }

    pub fn list_external_tools(&self) -> Vec<crate::core::types::ExternalToolEntry> {
        crate::core::toolbox::list_external_tools(&self.store)
    }

    pub fn inspect_exe_meta(&self, path: &str) -> crate::core::types::ExeMetaPreview {
        crate::core::toolbox::inspect_exe_meta(path)
    }

    pub fn launch_external_tool(&self, id: &str, force_admin: Option<bool>) -> AppResult<String> {
        crate::core::toolbox::launch_registered_tool(&self.store, id, force_admin)
    }

    pub fn list_favorites(&self) -> Vec<crate::core::types::FavoriteItem> {
        crate::core::toolbox::list_favorites(&self.store)
    }

    pub fn save_favorites(
        &self,
        items: Vec<crate::core::types::FavoriteItem>,
    ) -> AppResult<Vec<crate::core::types::FavoriteItem>> {
        crate::core::toolbox::save_favorites(&self.store, items)
    }

    pub fn get_dashboard_layout(&self) -> crate::core::types::DashboardLayoutConfig {
        crate::core::toolbox::get_dashboard_layout(&self.store)
    }

    pub fn save_dashboard_layout(
        &self,
        layout: crate::core::types::DashboardLayoutConfig,
    ) -> AppResult<crate::core::types::DashboardLayoutConfig> {
        crate::core::toolbox::save_dashboard_layout(&self.store, layout)
    }

    pub fn list_history(&self) -> Vec<crate::core::types::HistoryItem> {
        crate::core::toolbox::list_history(&self.store)
    }

    pub fn record_history(
        &self,
        route: &str,
        tab: Option<&str>,
        label: &str,
    ) -> AppResult<Vec<crate::core::types::HistoryItem>> {
        crate::core::toolbox::record_history(&self.store, route, tab, label)
    }

    pub fn export_config_bundle(&self) -> AppResult<String> {
        crate::core::toolbox::export_config_bundle(&self.store)
    }

    pub fn read_crash_logs(&self, days: u32) -> AppResult<crate::core::types::CrashLogSnapshot> {
        crate::core::sys_repair::read_crash_logs(days)
    }

    pub fn get_hardware_specs(&self) -> AppResult<crate::core::types::HardwareSpecSheet> {
        crate::core::specs::get_hardware_specs()
    }

    pub fn export_hardware_specs_file(&self, dest_dir: &str, format: &str) -> AppResult<String> {
        let dir = crate::core::software_extra::validate_export_dir(dest_dir)?;
        let sheet = crate::core::specs::get_hardware_specs()?;
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let (ext, content) = if format == "txt" {
            ("txt", sheet.plain_text)
        } else {
            ("md", sheet.markdown_text)
        };
        let path = std::path::PathBuf::from(&dir).join(format!("pc-specs-{stamp}.{ext}"));
        crate::core::win_util::atomic_write_str(&path, &content)?;
        Ok(path.to_string_lossy().into_owned())
    }

    pub fn run_health_check(
        &self,
        include_winget: bool,
    ) -> AppResult<crate::core::types::HealthCheckReport> {
        crate::core::specs::run_health_check(include_winget)
    }

    pub fn list_uwp_apps(&self) -> AppResult<Vec<crate::core::types::UwpAppItem>> {
        crate::core::software_extra::list_uwp_apps()
    }

    pub fn inspect_winget_export_file(
        &self,
        path: &str,
    ) -> AppResult<crate::core::types::WingetExportPreview> {
        crate::core::software_extra::inspect_winget_export_file(path)
    }

    pub fn list_speedtest_nodes(&self) -> Vec<crate::core::types::SpeedTestNode> {
        crate::core::speedtest::list_speedtest_nodes()
    }

    pub fn get_active_net_route(&self) -> AppResult<crate::core::types::ActiveNetRouteInfo> {
        crate::core::speedtest::detect_active_connection_info()
    }

    pub fn run_speed_test(
        &self,
        node_id: &str,
        duration_secs: u32,
        include_upload: bool,
    ) -> AppResult<crate::core::types::SpeedTestResult> {
        crate::core::speedtest::run_speed_test(&self.store, node_id, duration_secs, include_upload)
    }

    pub fn list_speedtest_history(&self) -> Vec<crate::core::types::SpeedTestResult> {
        crate::core::speedtest::list_speedtest_history(&self.store)
    }

    pub fn clear_speedtest_history(&self) -> AppResult<()> {
        crate::core::speedtest::clear_speedtest_history(&self.store)
    }

    pub fn check_app_update(&self) -> AppResult<crate::core::types::UpdateCheckResult> {
        let data_dir = self.data_dir_path()?;
        let _channel = crate::quietshift::legacy_access()
            .ok_or_else(|| AppError::System("另一个更新任务正在运行".into()))?;
        crate::core::updater::check_latest_release_and_record(&self.store, &data_dir)
    }

    pub fn get_update_overview(&self) -> crate::core::types::UpdateOverviewStatus {
        let data_dir = self.data_dir_path().ok();
        crate::core::updater::get_update_overview(&self.store, data_dir.as_deref())
    }

    pub fn trigger_auto_update_check(&self) -> crate::core::types::UpdateOverviewStatus {
        if !crate::quietshift::allow_legacy_background(&self.store) {
            return self.get_update_overview();
        }
        let Some(_channel) = crate::quietshift::legacy_access() else {
            return self.get_update_overview();
        };
        match self.data_dir_path() {
            Ok(data_dir) => {
                crate::core::updater::maybe_auto_check_and_predownload(&self.store, &data_dir)
            }
            Err(_) => crate::core::updater::get_update_overview(&self.store, None),
        }
    }

    pub fn dismiss_update_banner(
        &self,
        tag: &str,
    ) -> AppResult<crate::core::types::UpdateOverviewStatus> {
        let data_dir = self.data_dir_path()?;
        crate::core::updater::dismiss_update_banner(&self.store, &data_dir, tag)
    }

    pub fn snooze_update_reminder(
        &self,
        tag: &str,
        days: u32,
    ) -> AppResult<crate::core::types::UpdateOverviewStatus> {
        let data_dir = self.data_dir_path()?;
        crate::core::updater::snooze_update_reminder(&self.store, &data_dir, tag, days)
    }

    pub fn clear_update_snooze(&self) -> AppResult<crate::core::types::UpdateOverviewStatus> {
        let data_dir = self.data_dir_path()?;
        crate::core::updater::clear_update_snooze(&self.store, &data_dir)
    }

    pub fn skip_update_version(
        &self,
        tag: Option<&str>,
    ) -> AppResult<crate::core::types::UpdateOverviewStatus> {
        let data_dir = self.data_dir_path()?;
        crate::core::updater::skip_update_version(&self.store, &data_dir, tag)
    }

    pub fn open_release_url(&self, url: &str) -> AppResult<()> {
        crate::core::updater::open_allowed_release_url(url)
    }

    fn data_dir_path(&self) -> AppResult<std::path::PathBuf> {
        let stats = self.store.stats()?;
        std::path::PathBuf::from(stats.path)
            .parent()
            .map(std::path::Path::to_path_buf)
            .ok_or_else(|| AppError::System("无法定位 WinDeck 本地数据目录".into()))
    }

    pub fn start_update_download(
        &self,
        tag: String,
        asset_name: String,
        download_url: String,
        checksum_url: Option<String>,
        expected_size: Option<u64>,
    ) -> AppResult<crate::core::types::UpdateDownloadStatus> {
        let data_dir = self.data_dir_path()?;
        let _channel = crate::quietshift::legacy_access()
            .ok_or_else(|| AppError::System("另一个更新任务正在运行".into()))?;
        crate::core::updater::start_update_download(
            data_dir,
            Some(self.store.clone()),
            tag,
            asset_name,
            download_url,
            checksum_url,
            expected_size,
        )
    }

    pub fn get_update_download_status(&self) -> crate::core::types::UpdateDownloadStatus {
        crate::core::updater::get_update_download_status()
    }

    pub fn cancel_update_download(&self) -> crate::core::types::UpdateDownloadStatus {
        let data_dir = self.data_dir_path().ok();
        crate::core::updater::cancel_update_download_and_notify(
            Some(&self.store),
            data_dir.as_deref(),
        )
    }

    pub fn launch_downloaded_update(&self, switch_to_standard: bool) -> AppResult<String> {
        let data_dir = self.data_dir_path()?;
        let _channel = crate::quietshift::legacy_access()
            .ok_or_else(|| AppError::System("另一个更新任务正在运行".into()))?;
        crate::core::updater::launch_downloaded_update(&self.store, &data_dir, switch_to_standard)
    }

    pub fn reveal_downloaded_update(&self) -> AppResult<()> {
        crate::core::updater::reveal_downloaded_update(&self.store, &self.data_dir_path()?)
    }

    pub fn get_inspector_config(&self) -> crate::core::types::InspectorConfigStatus {
        crate::core::link_inspector::get_config_status(&self.store)
    }

    pub fn save_inspector_config(
        &self,
        input: crate::core::types::InspectorConfigSaveInput,
    ) -> AppResult<crate::core::types::InspectorConfigStatus> {
        crate::core::link_inspector::save_config(&self.store, input)
    }

    pub fn test_inspector_keys(&self) -> crate::core::types::InspectorKeyTestResult {
        crate::core::link_inspector::test_inspector_keys(&self.store)
    }

    pub fn inspect_suspicious_url(
        &self,
        url: &str,
        force_rescan: bool,
    ) -> AppResult<crate::core::types::LinkInspectReport> {
        crate::core::link_inspector::inspect_url(&self.store, url, force_rescan)
    }

    pub fn inspect_suspicious_file(
        &self,
        path: &str,
        run_cloud_hash: bool,
        run_defender: bool,
    ) -> AppResult<crate::core::types::FileInspectReport> {
        crate::core::link_inspector::inspect_local_file(
            &self.store,
            path,
            run_cloud_hash,
            run_defender,
        )
    }

    pub fn scan_file_defender_now(
        &self,
        path: &str,
        expected_sha256: &str,
    ) -> crate::core::types::FileDefenderScanResult {
        crate::core::link_inspector::scan_file_with_defender(path, expected_sha256)
    }

    pub fn list_inspector_history(&self) -> Vec<crate::core::types::InspectorHistoryItem> {
        crate::core::link_inspector::list_history(&self.store)
    }

    pub fn clear_inspector_history(&self) -> AppResult<()> {
        crate::core::link_inspector::clear_history(&self.store)
    }

    pub fn open_inspector_external_url(&self, url: &str) -> AppResult<()> {
        crate::core::link_inspector::open_inspector_external_url(url)
    }
}

fn append_reverted_note(err: AppError) -> AppError {
    const NOTE: &str = "（已自动回滚部分变更）";
    match err {
        AppError::System(m) => AppError::System(format!("{m}{NOTE}")),
        AppError::Storage(m) => AppError::Storage(format!("{m}{NOTE}")),
        AppError::ElevationIpc(m) => AppError::ElevationIpc(format!("{m}{NOTE}")),
        AppError::NotFound(m) => AppError::NotFound(format!("{m}{NOTE}")),
        AppError::RollbackUnavailable(m) => AppError::RollbackUnavailable(format!("{m}{NOTE}")),
        AppError::InvalidInput(m) => AppError::InvalidInput(format!("{m}{NOTE}")),
        AppError::ElevationRequired(m) => AppError::ElevationRequired(format!("{m}{NOTE}")),
        AppError::ElevationCancelled(m) => AppError::ElevationCancelled(format!("{m}{NOTE}")),
        AppError::UnknownAction(m) => AppError::UnknownAction(format!("{m}{NOTE}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::ElevatedCommand;
    use serde_json::json;

    struct MockElevated;
    impl ElevatedExecutor for MockElevated {
        fn execute(&self, cmd: ElevatedCommand) -> AppResult<Value> {
            match cmd {
                ElevatedCommand::Ping => Ok(json!({ "pid": 4242, "isElevated": true })),
                _ => Ok(json!({ "ok": true })),
            }
        }
    }

    #[test]
    fn sandbox_action_preview_apply_and_rollback() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let engine = ActionEngine::new(store.clone(), Arc::new(MockElevated));

        let prev = engine
            .preview_action("audit.sandbox_note.set", &json!({ "note": "Phase 0 OK" }))
            .unwrap();
        assert!(prev.changed);

        let res = engine
            .execute_action("audit.sandbox_note.set", &json!({ "note": "Phase 0 OK" }))
            .unwrap();
        assert_eq!(res.status, "success");
        assert!(res.rollback_available);
        assert_eq!(store.get_sandbox_note().unwrap(), "Phase 0 OK");

        // Second identical apply should record noop
        let noop = engine
            .execute_action("audit.sandbox_note.set", &json!({ "note": "Phase 0 OK" }))
            .unwrap();
        assert_eq!(noop.status, "noop");

        // Rollback restores original default
        let rb = engine.rollback_audit(&res.audit_id).unwrap();
        assert_eq!(rb.status, "rolled_back");
        assert_eq!(store.get_sandbox_note().unwrap(), "默认初始值（未修改）");

        // Double rollback rejected
        assert!(engine.rollback_audit(&res.audit_id).is_err());
    }

    #[test]
    fn elevated_ping_dispatches_and_records_audit() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let engine = ActionEngine::new(store, Arc::new(MockElevated));

        let res = engine
            .execute_action("system.elevation.ping", &json!({}))
            .unwrap();
        assert!(res.elevated);
        assert!(!res.rollback_available);
        let audits = engine.list_audits(10, None, None).unwrap();
        assert_eq!(audits.len(), 1);
        assert!(audits[0].elevated);
    }

    #[test]
    fn previous_defender_action_cannot_execute_or_replay() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let engine = ActionEngine::new(store, Arc::new(MockElevated));
        // Execution and snapshot rollback both resolve handlers via get_handler.
        assert!(matches!(
            engine.get_handler("security.defender.exclusion"),
            Err(AppError::UnknownAction(_))
        ));
    }

    #[test]
    fn unknown_action_returns_error() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let engine = ActionEngine::new(store, Arc::new(MockElevated));
        assert!(matches!(
            engine.execute_action("shell.exec", &json!({ "cmd": "whoami" })),
            Err(AppError::UnknownAction(_))
        ));
    }

    struct PartialFailHandler {
        state: parking_lot::Mutex<(i32, i32)>,
        fail_rollback_once: std::sync::atomic::AtomicBool,
        fail_read_state: std::sync::atomic::AtomicBool,
    }

    impl ActionHandler for PartialFailHandler {
        fn spec(&self) -> ActionSpec {
            ActionSpec {
                id: "test.partial_fail".into(),
                module: "test".into(),
                title: "测试部分失败补偿回滚".into(),
                description: "模拟两步写操作在第二步失败".into(),
                risk: crate::core::types::RiskLevel::Safe,
                requires_elevation: false,
                reversible: true,
            }
        }

        fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
            if self.fail_read_state.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(AppError::System("transient read failure".into()));
            }
            let (a, b) = *self.state.lock();
            Ok(json!({ "step1": a, "step2": b }))
        }

        fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
            let (a, b) = *self.state.lock();
            let target = input["step1"].as_i64().unwrap_or(1) as i32;
            Ok(ActionPreview {
                action_id: self.spec().id,
                title: self.spec().title,
                summary: "partial fail preview".into(),
                requires_elevation: false,
                risk: crate::core::types::RiskLevel::Safe,
                before: json!({ "compact": true }),
                after: json!({ "step1": target, "step2": target }),
                changed: a != target || b != target,
            })
        }

        fn capture_snapshot(
            &self,
            _input: &Value,
            _preview: &ActionPreview,
            _ctx: &ExecutionContext<'_>,
        ) -> AppResult<Value> {
            let (a, b) = *self.state.lock();
            Ok(json!({ "fullStep1": a, "fullStep2": b }))
        }

        fn apply(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
            let target = input["step1"].as_i64().unwrap_or(1) as i32;
            // Step 1 mutates state before Step 2 fails.
            self.state.lock().0 = target;
            if input["failStep2"].as_bool().unwrap_or(false) {
                return Err(AppError::System("step 2 blocked by UCPD".into()));
            }
            self.state.lock().1 = target;
            Ok(("ok".into(), json!({ "step1": target, "step2": target }), false))
        }

        fn rollback(
            &self,
            snapshot: &Value,
            _ctx: &ExecutionContext<'_>,
        ) -> AppResult<(String, Value, bool)> {
            if self
                .fail_rollback_once
                .swap(false, std::sync::atomic::Ordering::SeqCst)
            {
                return Err(AppError::System("temporary rollback error".into()));
            }
            let a = snapshot["fullStep1"]
                .as_i64()
                .ok_or_else(|| AppError::RollbackUnavailable("missing fullStep1".into()))?
                as i32;
            let b = snapshot["fullStep2"]
                .as_i64()
                .ok_or_else(|| AppError::RollbackUnavailable("missing fullStep2".into()))?
                as i32;
            *self.state.lock() = (a, b);
            Ok(("restored full snapshot".into(), json!({ "step1": a, "step2": b }), false))
        }
    }

    #[test]
    fn partial_failure_triggers_compensating_rollback_and_uses_capture_snapshot() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let mut engine = ActionEngine::new(store.clone(), Arc::new(MockElevated));
        let handler = Arc::new(PartialFailHandler {
            state: parking_lot::Mutex::new((10, 20)),
            fail_rollback_once: std::sync::atomic::AtomicBool::new(false),
            fail_read_state: std::sync::atomic::AtomicBool::new(false),
        });
        engine.register_handler_for_test(handler.clone());

        let err = engine
            .execute_action("test.partial_fail", &json!({ "step1": 99, "failStep2": true }))
            .unwrap_err();
        assert!(err.to_string().contains("已自动回滚部分变更"));
        assert_eq!(*handler.state.lock(), (10, 20));

        let audits = engine.list_audits(10, Some("test"), None).unwrap();
        assert_eq!(audits.len(), 1);
        assert_eq!(audits[0].status, "failed_reverted");
        assert!(audits[0].rolled_back);
        let snap_id = audits[0].snapshot_id.as_deref().unwrap();
        assert!(store.get_snapshot(snap_id).unwrap().unwrap().restored_at.is_some());
        // Cannot manually roll back an already auto-reverted entry.
        assert!(engine.rollback_audit(&audits[0].id).is_err());
    }

    #[test]
    fn partial_failed_entry_records_real_after_state_and_allows_manual_rollback() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let mut engine = ActionEngine::new(store.clone(), Arc::new(MockElevated));
        let handler = Arc::new(PartialFailHandler {
            state: parking_lot::Mutex::new((10, 20)),
            fail_rollback_once: std::sync::atomic::AtomicBool::new(true),
            fail_read_state: std::sync::atomic::AtomicBool::new(false),
        });
        engine.register_handler_for_test(handler.clone());

        let err = engine
            .execute_action("test.partial_fail", &json!({ "step1": 77, "failStep2": true }))
            .unwrap_err();
        assert!(matches!(err, AppError::System(_)));
        // Dirty step 1 remained because compensating rollback failed once.
        assert_eq!(*handler.state.lock(), (77, 20));

        let audits = engine.list_audits(10, Some("test"), None).unwrap();
        assert_eq!(audits.len(), 1);
        assert_eq!(audits[0].status, "partial_failed");
        assert!(!audits[0].rolled_back);
        assert!(audits[0].after_json.contains("77"));
        assert_ne!(audits[0].after_json, audits[0].before_json);

        // Even if read_state transiently fails, manual rollback of partial_failed MUST succeed.
        handler
            .fail_read_state
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let rb = engine.rollback_audit(&audits[0].id).unwrap();
        assert_eq!(rb.status, "rolled_back");
        assert_eq!(*handler.state.lock(), (10, 20));

        // Double rollback must be rejected atomically.
        assert!(engine.rollback_audit(&audits[0].id).is_err());
    }

    #[test]
    fn failed_rollback_records_rollback_failed_audit() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let mut engine = ActionEngine::new(store.clone(), Arc::new(MockElevated));
        let handler = Arc::new(PartialFailHandler {
            state: parking_lot::Mutex::new((1, 1)),
            fail_rollback_once: std::sync::atomic::AtomicBool::new(false),
            fail_read_state: std::sync::atomic::AtomicBool::new(false),
        });
        engine.register_handler_for_test(handler.clone());

        let ok = engine
            .execute_action("test.partial_fail", &json!({ "step1": 2, "failStep2": false }))
            .unwrap();
        handler
            .fail_rollback_once
            .store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(engine.rollback_audit(&ok.audit_id).is_err());

        let audits = engine.list_audits(10, Some("test"), None).unwrap();
        assert!(audits.iter().any(|a| a.status == "rollback_failed"));
        // Original audit remains un-rolled-back so user can retry rollback.
        assert!(!store.get_audit(&ok.audit_id).unwrap().unwrap().rolled_back);
    }

    struct NonReversibleNoopHandler;
    impl ActionHandler for NonReversibleNoopHandler {
        fn spec(&self) -> ActionSpec {
            ActionSpec {
                id: "test.idempotent_non_rev".into(),
                module: "test".into(),
                title: "幂等不可逆测试".into(),
                description: "测试 !preview.changed 对不可逆动作生效".into(),
                risk: crate::core::types::RiskLevel::Elevated,
                requires_elevation: true,
                reversible: false,
            }
        }
        fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
            Ok(json!({ "unlocked": true }))
        }
        fn preview(&self, _input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
            Ok(ActionPreview {
                action_id: self.spec().id,
                title: self.spec().title,
                summary: "already unlocked".into(),
                requires_elevation: true,
                risk: crate::core::types::RiskLevel::Elevated,
                before: json!({ "unlocked": true }),
                after: json!({ "unlocked": true }),
                changed: false,
            })
        }
        fn apply(&self, _input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
            panic!("apply must not run when preview.changed == false");
        }
    }

    #[test]
    fn non_reversible_action_honors_preview_changed_false() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let mut engine = ActionEngine::new(store, Arc::new(MockElevated));
        engine.register_handler_for_test(Arc::new(NonReversibleNoopHandler));

        let res = engine
            .execute_action("test.idempotent_non_rev", &json!({}))
            .unwrap();
        assert_eq!(res.status, "noop");
        assert!(!res.elevated);
    }
}
