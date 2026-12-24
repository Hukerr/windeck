pub mod diagnostic;

use std::sync::Arc;

use parking_lot::RwLock;
use serde_json::Value;

use crate::core::context_menu;
use crate::core::cpu_guard;
use crate::core::display;
use crate::core::ecoqos;
use crate::core::error::{AppError, AppResult};
use crate::core::hardware;
use crate::core::network;
use crate::core::network_extra;
use crate::core::power;
use crate::core::profiles;
use crate::core::schedule;
use crate::core::security;
use crate::core::security_extra;
use crate::core::services;
use crate::core::software;
use crate::core::software_extra;
use crate::core::startup;
use crate::core::store::Store;
use crate::core::sys_repair;
use crate::core::timesync;
use crate::core::toolbox;
use crate::core::tweaks;
use crate::core::tweaks_extra;
use crate::core::types::{ActionPreview, ActionSpec, ElevatedCommand, KeepAwakeMode};

pub type PendingPowerSlot = Option<(String, String, u64, bool)>;

/// Decoupled broker for executing strictly whitelisted elevated commands.
pub trait ElevatedExecutor: Send + Sync {
    fn execute(&self, cmd: ElevatedCommand) -> AppResult<Value>;
}

pub struct ExecutionContext<'a> {
    pub store: &'a Store,
    pub keep_awake: &'a RwLock<KeepAwakeMode>,
    pub pending_power: &'a RwLock<PendingPowerSlot>,
    pub elevated: &'a dyn ElevatedExecutor,
}

pub trait ActionHandler: Send + Sync {
    fn spec(&self) -> ActionSpec;

    fn read_state(&self, ctx: &ExecutionContext<'_>) -> AppResult<Value>;

    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview>;

    /// Captures the full rollback snapshot payload before `apply`.
    /// Defaults to `preview.before.clone()` so lightweight handlers reuse the preview payload
    /// without double-calling `preview()`, while handlers whose full backup is larger than the
    /// preview summary (e.g. `settings.config.import`) can override this cleanly.
    fn capture_snapshot(
        &self,
        _input: &Value,
        preview: &ActionPreview,
        _ctx: &ExecutionContext<'_>,
    ) -> AppResult<Value> {
        Ok(preview.before.clone())
    }

    /// Executes the action and returns `(summary, new_state, used_elevation)`.
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)>;

    /// Restores from the saved snapshot captured right before `apply`.
    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let _ = (snapshot, ctx);
        Err(AppError::RollbackUnavailable(format!(
            "{} 为只读或不可逆操作",
            self.spec().id
        )))
    }
}

pub fn build_registry() -> Vec<Arc<dyn ActionHandler>> {
    vec![
        // Phase 0: Core / Diagnostic / Audit
        Arc::new(diagnostic::KeepAwakeSetAction),
        Arc::new(diagnostic::SandboxNoteSetAction),
        Arc::new(diagnostic::ElevationPingAction),
        // Module A: Startup
        Arc::new(startup::StartupToggleAction),
        Arc::new(startup::StartupAddAction),
        Arc::new(startup::StartupRemoveAction),
        // Module B: Power, Sleep, Hibernate & Wake
        Arc::new(power::PowerSchemeSetAction),
        Arc::new(power::PowerUnlockUltimateAction),
        Arc::new(power::PowerAcSettingsSetAction),
        Arc::new(power::PowerHibernateSetAction),
        Arc::new(power::PowerFastStartupSetAction),
        Arc::new(power::PowerDeviceWakeSetAction),
        // Module C: Scheduled Power & Instant Actions
        Arc::new(schedule::InstantPowerExecAction),
        Arc::new(schedule::ScheduleTaskCreateAction),
        Arc::new(schedule::ScheduleTaskToggleAction),
        Arc::new(schedule::ScheduleTaskDeleteAction),
        Arc::new(schedule::ScheduleTaskRunNowAction),
        // Module J: System Restore Point
        Arc::new(schedule::CreateRestorePointAction),
        // Module D: Services & Task Scheduler
        Arc::new(services::ServiceControlAction),
        Arc::new(services::ServiceStartModeSetAction),
        Arc::new(services::TaskToggleAction),
        Arc::new(services::TaskRunNowAction),
        // Module E: Network & Remote
        Arc::new(network::NetAdapterToggleAction),
        Arc::new(network::NetDnsSetAction),
        Arc::new(network::NetDnsFlushAction),
        Arc::new(network::NetProxySetAction),
        Arc::new(network::NetHostsSaveAction),
        Arc::new(network::NetPortKillAction),
        Arc::new(network::NetRdpSetAction),
        Arc::new(network::NetFirewallRuleAction),
        Arc::new(network::NetWolNicPropAction),
        Arc::new(network::NetWolSendAction),
        Arc::new(network::NetWolTargetDeleteAction),
        // Module F: Display & Audio
        Arc::new(display::DisplayModeSetAction),
        Arc::new(display::DisplayMonitorToggleAction),
        Arc::new(display::DisplayTopologySetAction),
        Arc::new(display::DisplayPresetSaveAction),
        Arc::new(display::DisplayPresetApplyAction),
        Arc::new(display::DisplayPresetDeleteAction),
        Arc::new(display::DisplayDdcSetAction),
        Arc::new(display::DisplayNightLightSetAction),
        Arc::new(display::AudioDefaultSetAction),
        Arc::new(display::AudioDeviceVolumeSetAction),
        Arc::new(display::AudioAppVolumeSetAction),
        Arc::new(display::AudioAppRouteSetAction),
        Arc::new(display::AudioAppRouteResetAllAction),
        // Module H: System Tweaks & WSL2
        #[cfg(windows)]
        Arc::new(crate::core::input_method::InputPreferenceAction),
        Arc::new(tweaks::TweaksPathSetAction),
        Arc::new(tweaks::TweaksAppearanceSetAction),
        Arc::new(tweaks::TweaksExplorerRestartAction),
        Arc::new(tweaks::TweaksStorageCleanAction),
        Arc::new(tweaks::TweaksWslShutdownAction),
        Arc::new(tweaks::TweaksWslConfigSaveAction),
        // Module G: Security & Windows Update
        Arc::new(security::SecurityUacSetAction),
        Arc::new(security::SecurityUpdatePauseAction),
        Arc::new(security::SecurityUpdatePolicyAction),
        Arc::new(security::SecurityDefenderExclAction),
        Arc::new(security::SecurityPrivacySetAction),
        Arc::new(security::SecurityScreenLockSetAction),
        // Module I: Scene Profiles
        Arc::new(profiles::ProfileApplyAction),
        Arc::new(profiles::ProfileSaveAction),
        Arc::new(profiles::ProfileDeleteAction),
        // Module B+: Win11 EcoQoS Background Throttler & Cargo build concurrency
        Arc::new(ecoqos::EcoQosToggleAutoAction),
        Arc::new(ecoqos::EcoQosWhitelistSaveAction),
        Arc::new(ecoqos::EcoQosProcessSetAction),
        Arc::new(cpu_guard::CargoJobsSaveAction),
        // Module C+: NTP Time Sync
        Arc::new(timesync::NtpSetServerAction),
        Arc::new(timesync::NtpSyncNowAction),
        Arc::new(timesync::NtpRepairAction),
        // Module E+: Network Repair
        Arc::new(network_extra::NetRepairAction),
        // Module H+: Full Env Vars & Context Menu Studio
        Arc::new(tweaks_extra::EnvVarSetAction),
        Arc::new(tweaks_extra::EnvVarDeleteAction),
        Arc::new(context_menu::ContextMenuToggleAction),
        Arc::new(context_menu::ContextMenuCustomAddAction),
        Arc::new(context_menu::ContextMenuCustomDeleteAction),
        Arc::new(context_menu::ContextMenuBatchPresetAction),
        // Module G+: Untrusted Certificate Blocker
        Arc::new(security_extra::CertBlockAction),
        Arc::new(security_extra::CertUnblockAction),
        // Module K: Software (WinGet), DriverStore & Windows Optional Features
        Arc::new(software::WingetManageAction),
        Arc::new(software::desktop::UninstallAction),
        Arc::new(software::DriverDeleteAction),
        Arc::new(software::WindowsFeatureToggleAction),
        // Module L: Disk TRIM, App Cache Clean & On-Demand Memory Optimize
        Arc::new(hardware::DiskTrimAction),
        Arc::new(hardware::AppCacheCleanAction),
        Arc::new(hardware::desktop_cache::CleanAction),
        Arc::new(hardware::MemoryOptimizeAction),
        // Module M: File Locksmith, Window Manager, External Green Tools & Config Backup
        Arc::new(toolbox::FileLockKillAction),
        Arc::new(toolbox::WindowControlAction),
        Arc::new(toolbox::ExtToolSaveAction),
        Arc::new(toolbox::ExtToolDeleteAction),
        Arc::new(toolbox::ConfigImportAction),
        // Tier-1 Expansion: System Repair, UWP Debloat, Driver Backup, WinGet Export, Perf & Policy Tweaks
        Arc::new(sys_repair::SystemRepairAction),
        Arc::new(software_extra::UwpRemoveAction),
        Arc::new(software_extra::DriverExportAction),
        Arc::new(software_extra::WingetExportAction),
        Arc::new(tweaks::TweaksPerfSetAction),
        Arc::new(security::SecurityPolicyTweakAction),
    ]
}
