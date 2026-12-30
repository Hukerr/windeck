use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    Safe,
    Elevated,
    High,
}

impl RiskLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Safe => "safe",
            Self::Elevated => "elevated",
            Self::High => "high",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "elevated" => Self::Elevated,
            "high" => Self::High,
            _ => Self::Safe,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElevationMode {
    /// Keep the elevated worker alive for a short sliding idle window (default 300s).
    Window,
    /// Terminate the elevated worker immediately after executing a single action.
    Single,
}

impl Default for ElevationMode {
    fn default() -> Self {
        Self::Window
    }
}

impl ElevationMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Window => "window",
            Self::Single => "single",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "single" => Self::Single,
            _ => Self::Window,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElevationStatus {
    pub active: bool,
    pub is_self_elevated: bool,
    pub mode: ElevationMode,
    pub ttl_secs: u64,
    pub remaining_secs: u64,
    pub worker_pid: Option<u32>,
    pub actions_executed: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeepAwakeMode {
    Off,
    SystemOnly,
    SystemAndDisplay,
}

impl Default for KeepAwakeMode {
    fn default() -> Self {
        Self::Off
    }
}

impl KeepAwakeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::SystemOnly => "system_only",
            Self::SystemAndDisplay => "system_and_display",
        }
    }

    pub fn from_str_checked(s: &str) -> Option<Self> {
        match s {
            "off" => Some(Self::Off),
            "system_only" => Some(Self::SystemOnly),
            "system_and_display" => Some(Self::SystemAndDisplay),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭",
            Self::SystemOnly => "保持唤醒（允许息屏）",
            Self::SystemAndDisplay => "屏幕常亮",
        }
    }
}

fn default_ui_mode() -> String {
    "simple".to_string()
}

fn default_glass_tint() -> String {
    "dusk".to_string()
}

fn default_window_backdrop() -> String {
    "acrylic".to_string()
}

pub(crate) const DEFAULT_UPDATE_SECONDS: u32 = 15 * 60;
pub(crate) const MAX_UPDATE_SECONDS: u32 = 168 * 3600;

// New settings are always expressed in seconds. An existing profile or backup
// without an interval previously used 24 h. Keep an hours projection for a
// rollback to an older WinDeck that cannot represent a sub-hour interval.
fn read_interval<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Interval {
        #[serde(alias = "update_check_interval_seconds")]
        update_check_interval_seconds: Option<u32>,
        #[serde(alias = "update_check_interval_hours")]
        update_check_interval_hours: Option<u32>,
    }
    let old = Interval::deserialize(d)?;
    match old.update_check_interval_seconds {
        Some(seconds @ 1..=MAX_UPDATE_SECONDS) => Ok(seconds),
        Some(_) => Err(serde::de::Error::custom("invalid update interval")),
        None => Ok(old.update_check_interval_hours.unwrap_or(24).clamp(1, 168) * 3600),
    }
}

fn write_interval<S: serde::Serializer>(seconds: &u32, s: S) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeMap;
    let mut fields = s.serialize_map(Some(2))?;
    fields.serialize_entry("updateCheckIntervalSeconds", seconds)?;
    fields.serialize_entry("updateCheckIntervalHours", &seconds.div_ceil(3600))?;
    fields.end()
}

fn default_language() -> String {
    "zh-CN".to_string()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DecorationMode {
    Seasons,
    Off,
    #[default]
    #[serde(other)]
    Auto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppSettings {
    /// "system" | "light" | "dark"
    pub theme: String,
    /// "dusk" | "titanium" | "warm" — dark Liquid Glass ambient tint flavor.
    #[serde(default = "default_glass_tint")]
    pub glass_tint: String,
    pub decoration_mode: DecorationMode,
    /// "acrylic" | "mica" | "solid" — Windows 11 native DWM window backdrop mode.
    #[serde(default = "default_window_backdrop")]
    pub window_backdrop: String,
    /// "simple" | "expert" — controls beginner-friendly vs full technical UI across modules.
    #[serde(default = "default_ui_mode")]
    pub ui_mode: String,
    /// "zh-CN" | "en-US" — UI and system tray display language (default "zh-CN").
    #[serde(default = "default_language")]
    pub language: String,
    /// When closing the main window, keep running in system tray.
    pub close_to_tray: bool,
    /// Destroy the WebView2 instance when closing to tray so only ~10 MB Rust remains resident.
    pub destroy_webview_on_close: bool,
    /// UAC elevation worker lifecycle mode.
    pub elevation_mode: ElevationMode,
    /// Idle timeout (seconds) for short-lived elevation window (60..=1800, default 300).
    pub elevation_ttl_secs: u64,
    /// Reserved for future optional axum LAN Web API (always disabled in Phase 0).
    pub lan_api_enabled: bool,
    pub lan_api_port: u16,
    /// Permit automatic application checks. QuietShift enrollment is independent.
    #[serde(default = "default_true", alias = "auto_check_updates")]
    pub auto_check_updates: bool,
    /// New opt-in key: older builds saved an implicit true for autoPredownloadUpdates.
    #[serde(default)]
    pub background_download_opt_in: bool,
    #[serde(flatten, deserialize_with = "read_interval", serialize_with = "write_interval")]
    pub update_check_interval_seconds: u32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "system".to_string(),
            glass_tint: "dusk".to_string(),
            decoration_mode: DecorationMode::Auto,
            window_backdrop: "acrylic".to_string(),
            ui_mode: "simple".to_string(),
            language: "zh-CN".to_string(),
            close_to_tray: true,
            destroy_webview_on_close: true,
            elevation_mode: ElevationMode::Window,
            elevation_ttl_secs: 300,
            lan_api_enabled: false,
            lan_api_port: 17390,
            auto_check_updates: true,
            background_download_opt_in: false,
            update_check_interval_seconds: DEFAULT_UPDATE_SECONDS,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionSpec {
    pub id: String,
    pub module: String,
    pub title: String,
    pub description: String,
    pub risk: RiskLevel,
    pub requires_elevation: bool,
    pub reversible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionPreview {
    pub action_id: String,
    pub title: String,
    pub summary: String,
    pub requires_elevation: bool,
    pub risk: RiskLevel,
    pub before: Value,
    pub after: Value,
    pub changed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionResult {
    pub audit_id: String,
    pub snapshot_id: Option<String>,
    pub action_id: String,
    pub status: String,
    pub message: String,
    pub elevated: bool,
    pub before: Value,
    pub after: Value,
    pub rollback_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    pub id: String,
    pub timestamp: String,
    pub module: String,
    pub action_id: String,
    pub title: String,
    pub risk: RiskLevel,
    pub elevated: bool,
    pub status: String,
    pub summary: String,
    pub before_json: String,
    pub after_json: String,
    pub snapshot_id: Option<String>,
    pub rolled_back: bool,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotRecord {
    pub id: String,
    pub created_at: String,
    pub module: String,
    pub action_id: String,
    pub title: String,
    pub payload_json: String,
    pub restored_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupCounts {
    pub hkcu_run: u32,
    pub hklm_run: u32,
    pub hklm_run_wow64: u32,
    pub total_registry_run: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerCapabilitiesSummary {
    pub supports_s3: bool,
    pub supports_hibernate: bool,
    pub hiber_file_present: bool,
    pub fast_startup_enabled: Option<bool>,
    pub has_battery: bool,
    pub supports_s0_modern_standby: bool,
    pub rdp_enabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemOverview {
    pub app_version: String,
    pub app_install_mode: String,
    pub computer_name: String,
    pub os_product_name: String,
    pub os_display_version: String,
    pub os_build: String,
    pub board_vendor: String,
    pub board_product: String,
    pub cpu_name: String,
    pub uptime_secs: u64,
    pub memory_total_bytes: u64,
    pub memory_used_bytes: u64,
    pub memory_load_percent: u32,
    pub app_working_set_bytes: u64,
    pub is_process_elevated: bool,
    pub keep_awake_mode: KeepAwakeMode,
    pub power: PowerCapabilitiesSummary,
    pub startup_counts: StartupCounts,
    pub db_path: String,
    pub db_size_bytes: u64,
    pub audit_count: u64,
    pub snapshot_count: u64,
    pub sandbox_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbStats {
    pub path: String,
    pub size_bytes: u64,
    pub audit_count: u64,
    pub snapshot_count: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeToolId {
    TaskManager,
    TaskScheduler,
    Services,
    DeviceManager,
    DiskManagement,
    EventViewer,
    ResourceMonitor,
    GroupPolicy,
    RegistryEditor,
    PowerOptions,
    NetworkAdapters,
    Firewall,
    SystemProperties,
    EnvironmentVariables,
    SoundSettings,
    DisplaySettings,
    WindowsUpdate,
    WindowsSecurity,
    BluetoothSettings,
    InstalledApps,
    RecycleBin,
    StorageSettings,
    InputLanguages,
    AdvancedKeyboard,
    KeyboardAccessibility,
    PinyinKeys,
    StartupFolderUser,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegHive {
    Hkcu,
    Hklm,
    Hku,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupSource {
    HkcuRun,
    HkcuRunOnce,
    HkcuRunWow64,
    HkcuRunOnceWow64,
    HkcuPolicyRun,
    HklmRun,
    HklmRunOnce,
    HklmRunWow64,
    HklmRunOnceWow64,
    HklmPolicyRun,
    FolderUser,
    FolderCommon,
    ScheduledTask,
    UwpTask,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupItem {
    pub id: String,
    pub name: String,
    /// Human-friendly display title (cleaned of hashes/GUIDs + exe ProductName / CN aliases).
    pub display_name: String,
    /// Plain-Chinese one-line explanation of what this startup entry does.
    pub friendly_desc: String,
    /// "app" | "updater" | "hardware" | "system"
    pub category: String,
    /// "safe_to_disable" | "recommend_disable" | "recommend_keep" | "neutral"
    pub advice: String,
    pub advice_label: String,
    pub source: StartupSource,
    pub source_label: String,
    pub command: String,
    pub target_path: Option<String>,
    pub target_exists: bool,
    pub enabled: bool,
    pub requires_elevation: bool,
    pub location: String,
    pub publisher_or_author: Option<String>,
    pub trigger_info: Option<String>,
    pub delay: Option<String>,
    pub run_elevated: bool,
    pub is_system_task: bool,
    pub can_toggle: bool,
    pub can_delete: bool,
    /// Registry value name, folder file name, full scheduled task path, or UWP key path.
    pub raw_key: String,
    pub raw_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupInventory {
    pub items: Vec<StartupItem>,
    pub total_count: usize,
    pub enabled_count: usize,
    pub disabled_count: usize,
    pub broken_count: usize,
    pub hidden_system_tasks_count: usize,
    pub by_source: std::collections::HashMap<String, usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerPlanInfo {
    pub guid: String,
    pub name: String,
    pub active: bool,
    pub is_ultimate: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerAcSettings {
    pub video_idle_secs: u32,
    pub standby_idle_secs: u32,
    pub hibernate_idle_secs: u32,
    pub disk_idle_secs: u32,
    /// 0 = disable, 1 = enable, 2 = important wake timers only
    pub rtc_wake: u32,
    pub cpu_min_pct: u32,
    pub cpu_max_pct: u32,
    /// 0 = disabled, 1 = enabled
    pub usb_selective_suspend: u32,
    /// 0 = off, 1 = moderate power savings, 2 = maximum power savings
    pub pcie_aspm: u32,
    /// 0 = nothing, 1 = sleep, 2 = hibernate, 3 = shut down, 4 = turn off display
    pub power_button_action: u32,
    pub sleep_button_action: u32,
    /// 0 = no password on wakeup, 1 = require password
    pub console_lock_on_wake: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WakeDeviceInfo {
    pub name: String,
    pub armed: bool,
    pub category: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerDiagnostics {
    pub last_wake: String,
    pub wake_timers: String,
    pub requests: String,
    pub requests_elevated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerStateSnapshot {
    pub plans: Vec<PowerPlanInfo>,
    pub active_plan_guid: String,
    pub active_plan_name: String,
    pub has_ultimate_plan: bool,
    pub ac: PowerAcSettings,
    pub caps: PowerCapabilitiesSummary,
    pub hiber_file_bytes: Option<u64>,
    /// "full" | "reduced" | "unknown"
    pub hiber_file_mode: String,
    pub keep_awake_mode: KeepAwakeMode,
    pub wake_devices: Vec<WakeDeviceInfo>,
    pub diagnostics: PowerDiagnostics,
    pub unsupported_notes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduledActionKind {
    Shutdown,
    Restart,
    Sleep,
    Hibernate,
    DisplayOff,
    WakeOnly,
}

impl ScheduledActionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Shutdown => "shutdown",
            Self::Restart => "restart",
            Self::Sleep => "sleep",
            Self::Hibernate => "hibernate",
            Self::DisplayOff => "display_off",
            Self::WakeOnly => "wake_only",
        }
    }

    pub fn from_str_checked(s: &str) -> Option<Self> {
        match s {
            "shutdown" => Some(Self::Shutdown),
            "restart" => Some(Self::Restart),
            "sleep" => Some(Self::Sleep),
            "hibernate" => Some(Self::Hibernate),
            "display_off" => Some(Self::DisplayOff),
            "wake_only" => Some(Self::WakeOnly),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Shutdown => "定时关机",
            Self::Restart => "定时重启",
            Self::Sleep => "定时睡眠 (S3)",
            Self::Hibernate => "定时休眠 (S4)",
            Self::DisplayOff => "定时熄屏",
            Self::WakeOnly => "定时唤醒 (S3/S4)",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedScheduleTask {
    pub name: String,
    pub full_path: String,
    pub enabled: bool,
    pub state: String,
    pub description: String,
    pub trigger_summary: String,
    pub wake_to_run: bool,
    pub run_only_if_idle: bool,
    pub next_run_time: Option<String>,
    pub last_run_time: Option<String>,
    pub last_task_result: Option<i64>,
    pub action_command: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingPowerCountdown {
    pub action: String,
    pub label: String,
    pub target_epoch_secs: u64,
    pub remaining_secs: u64,
    pub force: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NicWolStatus {
    pub name: String,
    pub description: String,
    pub status: String,
    pub mac_address: String,
    pub link_speed: String,
    pub ipv4: Vec<String>,
    pub wake_armed: bool,
    pub magic_packet: Option<String>,
    pub magic_packet_s5: Option<String>,
    pub wake_on_pattern: Option<String>,
    pub eee: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WolReadinessAudit {
    pub board_label: String,
    pub fast_startup_enabled: Option<bool>,
    pub rtc_wake_ac: u32,
    pub hibernate_enabled: bool,
    pub supports_s3: bool,
    pub nics: Vec<NicWolStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleStateSnapshot {
    pub tasks: Vec<ManagedScheduleTask>,
    pub pending_countdown: Option<PendingPowerCountdown>,
    pub wol: WolReadinessAudit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstantPowerAction {
    Lock,
    DisplayOff,
    Sleep,
    Hibernate,
    SignOut,
    Shutdown,
    Restart,
    RestartUefi,
    RestartRecovery,
    CancelShutdown,
}

/// Strict allowlist of elevated operations accepted by the `--elevated-worker` process.
/// Arbitrary shell commands are intentionally forbidden.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ElevatedCommand {
    Ping,
    Streaming { job: crate::streaming::maintenance::Job },
    /// Write or restore a `StartupApproved` binary entry under HKLM.
    SetHklmStartupApproved {
        subkey: String,
        value_name: String,
        bytes_hex: Option<String>,
    },
    /// Write or delete a value under HKLM `Run` / `RunOnce` (64-bit or WOW6432Node).
    SetHklmRunValue {
        subkey: String,
        wow64_32: bool,
        value_name: String,
        value: Option<String>,
        is_expand_sz: bool,
    },
    /// Remove or restore a file strictly inside `%ProgramData%\Microsoft\Windows\Start Menu\Programs\Startup`.
    ManageCommonStartupFile {
        file_name: String,
        restore_bytes_hex: Option<String>,
    },
    /// Enable, disable, delete, run, export XML, or register from XML a Windows Scheduled Task.
    ScheduledTaskOp {
        op: String,
        task_path: String,
        xml_content: Option<String>,
    },
    /// Enable/disable hibernate (`powercfg /h on|off`) and optional type (`full` | `reduced`).
    SetHibernate {
        enabled: bool,
        mode: Option<String>,
    },
    /// Toggle Windows Fast Startup (`HiberbootEnabled`).
    SetFastStartup {
        enabled: bool,
    },
    /// Toggle wake permission for a verified wake-programmable hardware device.
    SetDeviceWake {
        device_name: String,
        enabled: bool,
    },
    /// Write a PowerProf AC value index on a validated GUID scheme/subgroup/setting.
    SetPowerAcValue {
        scheme_guid: String,
        subgroup_guid: String,
        setting_guid: String,
        value: u32,
    },
    /// Duplicate or delete Ultimate Performance scheme.
    PowerSchemeOp {
        op: String,
        guid: String,
    },
    /// Read elevated `powercfg /requests` diagnostic output.
    QueryPowerRequests,
    /// Execute a whitelisted `shutdown.exe` operation (e.g. `/r /fw` into UEFI BIOS).
    ShutdownOp {
        mode: String,
        delay_secs: u32,
        force: bool,
    },
    /// Create a Windows System Restore Point with a sanitized description.
    CreateRestorePoint {
        description: String,
    },
    /// Module D: Start, stop, restart, or change start mode of a validated non-protected Windows service.
    ServiceOp {
        name: String,
        op: String,
        start_mode: Option<String>,
    },
    /// Module E: Enable or disable a validated network adapter.
    NetAdapterToggle {
        name: String,
        enabled: bool,
    },
    /// Module E: Set IPv4 DNS to DHCP or validated static IPv4 addresses.
    NetDnsSet {
        interface_alias: String,
        mode: String,
        servers: Vec<String>,
    },
    /// Module E: Overwrite strictly `%SystemRoot%\System32\drivers\etc\hosts`.
    NetHostsWrite {
        content: String,
    },
    /// Module E: Terminate a non-protected process PID occupying a network port.
    KillProcess {
        pid: u32,
    },
    /// Module E: Toggle Windows Remote Desktop (`fDenyTSConnections` + built-in firewall group).
    SetRdpEnabled {
        enabled: bool,
    },
    /// Module E: Add or remove a `PCControl_`-prefixed Windows Firewall inbound allow rule.
    FirewallQuickRule {
        name: String,
        port: u16,
        protocol: String,
        action: String,
    },
    /// Module E: Set a whitelisted NIC advanced WOL/EEE registry property (`0` or `1`).
    SetNicWolProperty {
        interface_alias: String,
        keyword: String,
        value: String,
    },
    /// Module H: Update machine-wide `HKLM\...\Environment\Path` (`REG_EXPAND_SZ`).
    SetSystemPath {
        value: String,
    },
    /// Module H: Clean a strictly whitelisted elevated cache directory (`windows_temp` | `wu_cache` | `delivery_opt` | `wer_programdata`).
    CleanStorageTarget {
        target: String,
        reviewed_path: String,
    },
    /// Module H: Create, update, or delete a system environment variable under `HKLM\...\Environment`.
    SetSystemEnvVar {
        name: String,
        value: Option<String>,
        is_expand_sz: bool,
    },
    /// Module H: Set mode (`visible` / `shift` / `hidden`) on a validated HKLM Explorer context menu key.
    ContextMenuOp {
        subkey: String,
        enabled: bool,
        #[serde(default)]
        extended: Option<bool>,
    },
    /// Module H+: Block or unblock a validated COM shell extension CLSID via official `Shell Extensions\Blocked`.
    ContextMenuBlockClsid {
        clsid: String,
        blocked: bool,
    },
    /// Module H+: Atomically rename `ShellNew` <-> `ShellNew.WinDeckOff` under a validated HKLM extension key.
    ContextMenuShellNewOp {
        subkey: String,
        enabled: bool,
    },
    /// Module B: Apply or lift Windows 11 EcoQoS background throttling on a non-protected process PID.
    SetProcessEcoQos {
        pid: u32,
        enabled: bool,
    },
    /// Module C: Configure NTP server, force resync, repair `w32time`, or reset to Windows default.
    TimeSyncOp {
        op: String,
        server: Option<String>,
    },
    /// Module E: Run a whitelisted network repair (`dhcp_renew` | `winsock_reset` | `ip_reset`).
    NetworkRepairOp {
        op: String,
    },
    /// Module K: Delete a verified unused `oem*.inf` package from Windows DriverStore.
    DriverStoreDelete {
        published_name: String,
    },
    /// Module K: Enable or disable a validated Windows Optional Feature via DISM.
    WindowsFeatureToggle {
        feature_name: String,
        enable: bool,
    },
    /// Module K: Run a validated WinGet operation (`upgrade` | `uninstall` | `install`).
    WingetOp {
        op: String,
        package_id: String,
    },
    /// Module L: Trigger SSD TRIM / optimize on a validated single drive letter.
    DiskTrim {
        drive_letter: String,
    },
    /// Module L: Purge Windows Standby Memory List on demand (`NtSetSystemInformation`).
    PurgeStandbyMemory,
    /// Module G: Add or remove a certificate strictly inside `LocalMachine\Disallowed`.
    CertDisallowedOp {
        op: String,
        thumbprint: Option<String>,
        cert_base64: Option<String>,
    },
    /// Read Defender real-time protection and exclusion paths on explicit request.
    QueryDefender,
    /// Module G: Apply a strictly whitelisted security / update setting.
    SetSecurityPolicy {
        key: String,
        value: serde_json::Value,
    },
    /// Module H: Run a strictly whitelisted Windows health/repair command (DISM / SFC / WinSxS / WU reset).
    SystemRepairOp {
        op: String,
    },
    /// Module K: Remove a validated non-core UWP Appx package.
    UwpRemove {
        package_full_name: String,
        all_users: bool,
    },
    /// Module K: Export all installed third-party drivers via `pnputil /export-driver * <dest_dir>`.
    DriverStoreExport {
        dest_dir: String,
    },
    /// Module H: Apply a strictly whitelisted machine-wide performance/graphics registry tweak (HAGS / MPO).
    SetSystemTweak {
        key: String,
        value: serde_json::Value,
    },
}

// ==================== Module D: Services & Task Scheduler ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceEntry {
    pub name: String,
    pub display_name: String,
    pub friendly_desc: String,
    /// "third_party" | "microsoft"
    pub vendor_group: String,
    /// "Running" | "Stopped" | "Paused" | other
    pub state: String,
    /// "auto" | "delayed" | "manual" | "disabled"
    pub start_mode: String,
    pub path_name: String,
    pub start_name: String,
    pub pid: u32,
    pub protected: bool,
    /// "recommend_keep" | "safe_to_manual" | "recommend_disable" | "neutral"
    pub advice: String,
    pub advice_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledTaskEntry {
    pub name: String,
    pub task_path: String,
    pub full_path: String,
    /// "pccontrol" | "third_party" | "microsoft"
    pub group: String,
    pub enabled: bool,
    pub state: String,
    pub description: String,
    pub friendly_desc: String,
    pub author: String,
    pub trigger_summary: String,
    pub next_run_time: Option<String>,
    pub last_run_time: Option<String>,
    pub last_task_result: Option<i64>,
    pub action_command: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServicesSnapshot {
    pub services: Vec<ServiceEntry>,
    pub total_services: usize,
    pub running_third_party: usize,
    pub hidden_microsoft_services: usize,
    pub tasks: Vec<ScheduledTaskEntry>,
    pub hidden_microsoft_tasks: usize,
}

// ==================== Module E: Network & Remote ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetAdapterInfo {
    pub name: String,
    pub description: String,
    pub friendly_type: String,
    pub status: String,
    pub enabled: bool,
    pub mac_address: String,
    pub link_speed: String,
    pub if_index: u32,
    pub ipv4: Vec<String>,
    pub gateway: Vec<String>,
    pub dns_servers: Vec<String>,
    pub dns_is_dhcp: bool,
    pub wake_armed: bool,
    pub magic_packet: Option<String>,
    pub magic_packet_s5: Option<String>,
    pub wake_on_pattern: Option<String>,
    pub eee: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemProxyInfo {
    pub enabled: bool,
    pub server: String,
    pub override_list: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostsRuleLine {
    pub ip: String,
    pub host: String,
    pub comment: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostsGroup {
    pub name: String,
    pub rules: Vec<HostsRuleLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostsInfo {
    pub path: String,
    pub raw_content: String,
    pub groups: Vec<HostsGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortEntry {
    pub protocol: String,
    pub local_addr: String,
    pub local_port: u16,
    pub state: String,
    pub pid: u32,
    pub process_name: String,
    pub exe_path: Option<String>,
    pub is_protected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirewallRuleInfo {
    pub name: String,
    pub display_name: String,
    pub enabled: bool,
    pub protocol: String,
    pub local_port: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirewallSummary {
    pub domain_enabled: Option<bool>,
    pub private_enabled: Option<bool>,
    pub public_enabled: Option<bool>,
    pub managed_rules: Vec<FirewallRuleInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WolTarget {
    pub id: String,
    pub name: String,
    pub mac: String,
    pub broadcast: String,
    pub port: u16,
}

impl Default for WolTarget {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            mac: String::new(),
            broadcast: "255.255.255.255".to_string(),
            port: 9,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkSnapshot {
    pub adapters: Vec<NetAdapterInfo>,
    pub proxy: SystemProxyInfo,
    pub hosts: HostsInfo,
    pub ports: Vec<PortEntry>,
    pub rdp_enabled: bool,
    pub rdp_port: u32,
    pub firewall: FirewallSummary,
    pub bluetooth_status: String,
    pub bluetooth_devices: usize,
    pub wol_targets: Vec<WolTarget>,
}

// ==================== Module F: Display & Audio ====================

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SavedTargetSignal {
    #[serde(default)]
    pub pixel_rate: u64,
    #[serde(default)]
    pub hsync_num: u32,
    #[serde(default)]
    pub hsync_den: u32,
    #[serde(default)]
    pub vsync_num: u32,
    #[serde(default)]
    pub vsync_den: u32,
    #[serde(default)]
    pub active_cx: u32,
    #[serde(default)]
    pub active_cy: u32,
    #[serde(default)]
    pub total_cx: u32,
    #[serde(default)]
    pub total_cy: u32,
    #[serde(default)]
    pub video_standard: u32,
    #[serde(default)]
    pub scan_line_ordering: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayModeOption {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorInfo {
    /// Stable hardware identity across disable/re-enable and reboot (`monitorDevicePath`, or fallback).
    #[serde(default)]
    pub monitor_key: String,
    /// On-screen identification badge number (`1` = primary, `2..N` = active secondary, `0` = connected but disabled).
    #[serde(default)]
    pub display_number: u32,
    pub device_name: String,
    pub friendly_name: String,
    #[serde(default)]
    pub edid_name: String,
    #[serde(default)]
    pub output_tech: String,
    #[serde(default)]
    pub monitor_device_path: String,
    #[serde(default)]
    pub adapter_device_path: String,
    #[serde(default)]
    pub target_id: u32,
    #[serde(default)]
    pub source_id: u32,
    pub adapter_name: String,
    pub is_virtual: bool,
    pub virtual_hint: Option<String>,
    pub is_primary: bool,
    pub attached: bool,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    #[serde(default)]
    pub refresh_num: u32,
    #[serde(default)]
    pub refresh_den: u32,
    /// Clockwise desktop rotation in degrees: `0 | 90 | 180 | 270`.
    #[serde(default)]
    pub rotation: u32,
    #[serde(default)]
    pub scaling: i32,
    #[serde(default)]
    pub scan_line_ordering: i32,
    #[serde(default)]
    pub preferred_width: u32,
    #[serde(default)]
    pub preferred_height: u32,
    #[serde(default)]
    pub clone_group: Option<u32>,
    #[serde(default)]
    pub target_signal: Option<SavedTargetSignal>,
    pub pos_x: i32,
    pub pos_y: i32,
    pub available_modes: Vec<DisplayModeOption>,
    pub ddc_supported: bool,
    pub brightness: Option<u32>,
    pub brightness_min: u32,
    pub brightness_max: u32,
    pub contrast: Option<u32>,
    pub contrast_min: u32,
    pub contrast_max: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DisplayPresetEntry {
    pub device_name: String,
    pub friendly_name: String,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub pos_x: i32,
    pub pos_y: i32,
    pub is_primary: bool,
    #[serde(default)]
    pub monitor_key: String,
    #[serde(default)]
    pub monitor_device_path: String,
    #[serde(default)]
    pub adapter_device_path: String,
    #[serde(default)]
    pub target_id: u32,
    #[serde(default)]
    pub source_id: u32,
    #[serde(default)]
    pub edid_name: String,
    #[serde(default)]
    pub output_tech: String,
    #[serde(default)]
    pub display_number: u32,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub refresh_num: u32,
    #[serde(default)]
    pub refresh_den: u32,
    #[serde(default)]
    pub rotation: u32,
    #[serde(default)]
    pub scaling: i32,
    #[serde(default)]
    pub scan_line_ordering: i32,
    #[serde(default)]
    pub is_virtual: bool,
    #[serde(default)]
    pub clone_group: Option<u32>,
    #[serde(default)]
    pub target_signal: Option<SavedTargetSignal>,
}

impl Default for DisplayPresetEntry {
    fn default() -> Self {
        Self {
            device_name: String::new(),
            friendly_name: String::new(),
            width: 0,
            height: 0,
            refresh_hz: 0,
            pos_x: 0,
            pos_y: 0,
            is_primary: false,
            monitor_key: String::new(),
            monitor_device_path: String::new(),
            adapter_device_path: String::new(),
            target_id: 0,
            source_id: 0,
            edid_name: String::new(),
            output_tech: String::new(),
            display_number: 0,
            enabled: true,
            refresh_num: 0,
            refresh_den: 0,
            rotation: 0,
            scaling: 0,
            scan_line_ordering: 0,
            is_virtual: false,
            clone_group: None,
            target_signal: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DisplayLayoutPreset {
    pub id: String,
    pub name: String,
    pub description: String,
    pub created_at: String,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub note: String,
    pub monitors: Vec<DisplayPresetEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub volume_pct: u32,
    pub muted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioAppSession {
    pub pid: u32,
    pub session_key: String,
    pub display_name: String,
    pub process_name: String,
    pub volume_pct: u32,
    pub muted: bool,
    pub is_system_sounds: bool,
    #[serde(default)]
    pub device_id: String,
    #[serde(default)]
    pub device_name: String,
    #[serde(default)]
    pub routed_device_id: Option<String>,
    #[serde(default)]
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayAudioSnapshot {
    pub monitors: Vec<MonitorInfo>,
    pub presets: Vec<DisplayLayoutPreset>,
    pub night_light_enabled: Option<bool>,
    pub hdr_hint: String,
    pub audio_outputs: Vec<AudioDeviceInfo>,
    pub audio_inputs: Vec<AudioDeviceInfo>,
    pub app_sessions: Vec<AudioAppSession>,
    #[serde(default)]
    pub app_routing_supported: bool,
}

// ==================== Module H: System Tweaks & WSL2 ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathEntry {
    pub raw: String,
    pub expanded: String,
    pub exists: bool,
    pub is_duplicate: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceTweaks {
    pub classic_context_menu: bool,
    #[serde(default)]
    pub classic_context_menu_partial: bool,
    #[serde(default)]
    pub win11_26h2_menu_engine: bool,
    #[serde(default)]
    pub classic_terminal_menu: bool,
    #[serde(default)]
    pub windows_terminal_installed: bool,
    #[serde(default)]
    pub modern_menu_demote_top_bar: bool,
    #[serde(default)]
    pub modern_menu_move_properties: bool,
    #[serde(default)]
    pub modern_menu_show_more: bool,
    #[serde(default)]
    pub modern_menu_show_sendto: bool,
    pub show_file_extensions: bool,
    pub show_hidden_files: bool,
    pub app_light_theme: bool,
    pub system_light_theme: bool,
    pub taskbar_align_left: bool,
    pub taskbar_end_task: bool,
    #[serde(default)]
    pub explorer_launch_to_pc: bool,
    #[serde(default)]
    pub explorer_full_path: bool,
    #[serde(default)]
    pub game_mode_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemPerfTweaks {
    pub hags_enabled: bool,
    pub mpo_disabled: bool,
    pub vbs_enabled: Option<bool>,
    pub hvci_enabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WslDistro {
    pub name: String,
    pub state: String,
    pub version: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WslConfigData {
    pub memory: String,
    pub processors: String,
    pub swap: String,
    pub auto_memory_reclaim: String,
    pub networking_mode: String,
    pub dns_tunneling: bool,
    pub sparse_vhd: bool,
    pub gui_applications: bool,
    pub raw_content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WslSnapshot {
    pub installed: bool,
    pub distros: Vec<WslDistro>,
    pub config_path: String,
    pub config_exists: bool,
    pub config: WslConfigData,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TweaksSnapshot {
    pub user_path: Vec<PathEntry>,
    pub system_path: Vec<PathEntry>,
    pub appearance: AppearanceTweaks,
    pub perf: SystemPerfTweaks,
    pub wsl: WslSnapshot,
}

// ==================== Module G: Security & Windows Update ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginSecurityInfo {
    pub require_password_on_wake: bool,
    pub screen_lock_timeout_secs: u32,
    pub screen_saver_secure: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UacInfo {
    /// 0 = never, 1 = notify no dim, 2 = default recommended, 3 = always notify
    pub level: u8,
    pub consent_prompt_admin: u32,
    pub prompt_on_secure_desktop: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsUpdateInfo {
    pub paused_until: Option<String>,
    pub active_hours_start: u32,
    pub active_hours_end: u32,
    pub no_auto_reboot_with_users: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefenderInfo {
    pub available: bool,
    pub real_time_enabled: Option<bool>,
    pub exclusion_paths: Vec<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivacyTweaks {
    pub clipboard_history: bool,
    pub advertising_id: bool,
    pub start_recommendations: bool,
    pub lock_screen_tips: bool,
    pub windows_tips: bool,
    pub game_bar_enabled: bool,
    pub quiet_notifications: bool,
    #[serde(default)]
    pub bing_search_enabled: bool,
    #[serde(default)]
    pub copilot_enabled: bool,
    #[serde(default)]
    pub recall_enabled: bool,
    #[serde(default)]
    pub explorer_sync_ads: bool,
    #[serde(default)]
    pub settings_ads: bool,
    #[serde(default)]
    pub tailored_experiences: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityPolicyTweaks {
    pub telemetry_minimal: bool,
    pub device_metadata_blocked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecuritySnapshot {
    pub login: LoginSecurityInfo,
    pub uac: UacInfo,
    pub windows_update: WindowsUpdateInfo,
    pub defender: DefenderInfo,
    pub privacy: PrivacyTweaks,
    pub policy_tweaks: SecurityPolicyTweaks,
}

// ==================== Module I: Telemetry & Scene Profiles ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskUsageInfo {
    pub drive: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub used_bytes: u64,
    pub used_percent: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveTelemetry {
    pub cpu_usage_percent: u32,
    pub logical_cores: u32,
    pub memory_total_bytes: u64,
    pub memory_used_bytes: u64,
    pub memory_load_percent: u32,
    pub disks: Vec<DiskUsageInfo>,
    pub gpu_names: Vec<String>,
    pub active_net_label: String,
    pub active_net_speed: String,
    pub active_net_ipv4: String,
    pub active_power_plan: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SceneProfile {
    pub id: String,
    pub name: String,
    pub description: String,
    pub badge: String,
    pub icon: String,
    pub builtin: bool,
    /// Optional power scheme hint: "balanced" | "high" | "saver" | explicit GUID
    pub power_plan: Option<String>,
    pub keep_awake: Option<KeepAwakeMode>,
    pub video_idle_secs: Option<u32>,
    pub standby_idle_secs: Option<u32>,
    /// Optional Windows theme: "light" | "dark"
    pub windows_theme: Option<String>,
    /// Optional Win11 EcoQoS auto-throttling state
    #[serde(default)]
    pub ecoqos_auto: Option<bool>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardExtra {
    pub telemetry: LiveTelemetry,
    pub profiles: Vec<SceneProfile>,
    pub last_applied_profile_id: Option<String>,
    #[serde(default)]
    pub favorites: Vec<FavoriteItem>,
    #[serde(default)]
    pub recent: Vec<HistoryItem>,
    #[serde(default)]
    pub external_tools: Vec<ExternalToolEntry>,
    #[serde(default)]
    pub ecoqos_active: bool,
}

// ==================== Module B+: EcoQoS Background Throttler ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EcoQosProcessItem {
    pub pid: u32,
    pub name: String,
    pub working_set_bytes: u64,
    pub throttled: bool,
    pub whitelisted: bool,
    pub is_protected: bool,
    pub is_foreground: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EcoQosSnapshot {
    pub auto_enabled: bool,
    pub foreground_pid: Option<u32>,
    pub foreground_name: Option<String>,
    pub throttled_count: usize,
    pub whitelist: Vec<String>,
    pub processes: Vec<EcoQosProcessItem>,
}

// ==================== Module C+: NTP Time Sync ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NtpPresetServer {
    pub host: String,
    pub label: String,
    pub desc: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NtpProbeResult {
    pub host: String,
    pub label: String,
    pub reachable: bool,
    pub rtt_ms: Option<u32>,
    pub offset_ms: Option<i64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeSyncSnapshot {
    pub current_server: String,
    pub service_running: bool,
    pub service_start_type: String,
    pub local_time_iso: String,
    pub status_summary: String,
    pub raw_status: String,
    pub presets: Vec<NtpPresetServer>,
}

// ==================== Module E+: Wi-Fi, DNS Bench, Public IP & Live Traffic ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WifiProfileSecret {
    pub ssid: String,
    pub auth: String,
    pub cipher: String,
    pub password: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DnsBenchResult {
    pub label: String,
    pub desc: String,
    pub primary: String,
    pub secondary: String,
    pub reachable: bool,
    pub avg_ms: Option<u32>,
    pub min_ms: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicIpInfo {
    pub ip: String,
    pub location: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NicTrafficCounter {
    pub alias: String,
    pub description: String,
    pub in_octets: u64,
    pub out_octets: u64,
    pub link_speed_bps: u64,
    pub is_up: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveNetConnection {
    pub protocol: String,
    pub local_addr: String,
    pub remote_addr: String,
    pub state: String,
    pub pid: u32,
    pub process_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrafficSample {
    pub timestamp_ms: u64,
    pub interfaces: Vec<NicTrafficCounter>,
    pub connections: Vec<ActiveNetConnection>,
}

// ==================== Module H+: Full Env Vars & Context Menu ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvVarEntry {
    pub name: String,
    pub value: String,
    pub expanded: String,
    pub is_expand_sz: bool,
    /// "user" | "system"
    pub scope: String,
    pub overrides_system: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextMenuItem {
    pub id: String,
    /// "file" | "folder" | "background" | "drive" | "desktop" | "shellex" | "shellnew" | "sendto" | "winx"
    pub group: String,
    pub group_label: String,
    /// "shell" | "shellex" | "shellnew" | "sendto" | "winx"
    #[serde(default)]
    pub kind: String,
    pub label: String,
    pub friendly_desc: String,
    pub enabled: bool,
    /// "visible" | "shift" | "hidden"
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub supports_shift: bool,
    #[serde(default)]
    pub contexts: Vec<String>,
    #[serde(default)]
    pub publisher: String,
    #[serde(default)]
    pub clsid: String,
    pub command: String,
    pub location: String,
    pub scope: String,
    pub requires_elevation: bool,
    pub is_system_builtin: bool,
    #[serde(default)]
    pub recommended_hide: bool,
    #[serde(default)]
    pub is_custom: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub restore_mode: Option<String>,
}

// ==================== Module G+: Untrusted Cert Blocker ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisallowedCertInfo {
    pub thumbprint: String,
    pub subject: String,
    pub friendly_publisher: String,
    pub issuer: String,
    pub not_after: String,
    /// "machine" | "user"
    pub scope: String,
    pub cert_base64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileCertPreview {
    pub path: String,
    pub signed: bool,
    pub status: String,
    pub subject: String,
    pub friendly_publisher: String,
    pub issuer: String,
    pub thumbprint: String,
    pub not_after: String,
    pub cert_base64: String,
    pub is_microsoft_warning: bool,
    pub already_blocked: bool,
}

// ==================== Module K: Software (WinGet), DriverStore, Features & Runtimes ====================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UninstallMethod {
    Winget,
    Windows,
    Protected,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledAppItem {
    pub registration_id: String,
    pub estimated_bytes: Option<u64>,
    pub uninstall: UninstallMethod,
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub install_date: String,
    pub install_location: String,
    pub winget_id: Option<String>,
    pub available_version: Option<String>,
    pub scope: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WingetUpgradeItem {
    pub name: String,
    pub id: String,
    pub current_version: String,
    pub available_version: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WingetSearchItem {
    pub name: String,
    pub id: String,
    pub version: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverPackageItem {
    pub published_name: String,
    pub original_name: String,
    pub provider: String,
    pub class_name: String,
    pub class_label: String,
    pub version: String,
    pub date: String,
    pub is_in_use: bool,
    pub active_devices: Vec<String>,
    pub size_bytes: u64,
    pub superseded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverStoreSnapshot {
    pub drivers: Vec<DriverPackageItem>,
    pub total_size_bytes: u64,
    pub reclaimable_bytes: u64,
    pub unused_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsOptionalFeature {
    pub name: String,
    pub label: String,
    pub friendly_desc: String,
    pub enabled: bool,
    pub raw_state: String,
    pub needs_reboot: bool,
    pub safe_toggle: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeCheckItem {
    pub id: String,
    pub label: String,
    pub category: String,
    pub installed: bool,
    pub version_detail: String,
    pub friendly_desc: String,
    pub winget_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeaturesRuntimesSnapshot {
    pub features: Vec<WindowsOptionalFeature>,
    pub runtimes: Vec<RuntimeCheckItem>,
    pub winget_available: bool,
}

// ==================== Module L: Disk SMART, Space Analyzer, App Caches & Memory ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskSmartInfo {
    pub friendly_name: String,
    pub serial_masked: String,
    pub serial_raw: String,
    pub media_type: String,
    pub bus_type: String,
    pub health_status: String,
    pub health_label: String,
    pub size_bytes: u64,
    pub temperature_c: Option<i32>,
    pub wear_percent: Option<u32>,
    pub remaining_life_percent: Option<u32>,
    pub power_on_hours: Option<u64>,
    pub read_errors: Option<u64>,
    pub write_errors: Option<u64>,
    #[serde(default)]
    pub firmware_version: Option<String>,
    #[serde(default)]
    pub available_spare_percent: Option<u32>,
    #[serde(default)]
    pub data_read_bytes: Option<u64>,
    #[serde(default)]
    pub data_written_bytes: Option<u64>,
    #[serde(default)]
    pub power_cycles: Option<u64>,
    #[serde(default)]
    pub unsafe_shutdowns: Option<u64>,
    #[serde(default)]
    pub media_errors: Option<u64>,
    #[serde(default)]
    pub critical_warning: Option<u8>,
    pub friendly_desc: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogicalVolumeTrimInfo {
    pub drive_letter: String,
    pub label: String,
    pub file_system: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub used_percent: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskHealthSnapshot {
    pub physical_disks: Vec<DiskSmartInfo>,
    pub volumes: Vec<LogicalVolumeTrimInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceGroup {
    pub category: crate::core::hardware::space::Kind,
    pub size_bytes: u64,
    pub locations: Vec<SpaceEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceEntry {
    pub category: crate::core::hardware::space::Kind,
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub percent_of_parent: f32,
    pub is_dir: bool,
    pub extension: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceAnalysisResult {
    pub root: String,
    pub total_scanned_bytes: u64,
    pub total_files: u64,
    pub elapsed_ms: u64,
    pub truncated: bool,
    pub cancelled: bool,
    pub skipped: u64,
    pub linked: u64,
    pub hardlinks: u64,
    pub logical: bool,
    pub categories: Vec<SpaceGroup>,
    pub directories: Vec<SpaceEntry>,
    pub largest_files: Vec<SpaceEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppCacheItem {
    pub paths: Vec<String>,
    pub partial: bool,
    pub id: String,
    pub category: String,
    pub label: String,
    pub friendly_desc: String,
    pub path: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub exists: bool,
    pub can_clean: bool,
    pub needs_elevation: bool,
    pub safe_default: bool,
    pub advice: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessMemoryItem {
    pub pid: u32,
    pub name: String,
    pub working_set_bytes: u64,
    pub private_bytes: u64,
    pub share_percent: f32,
    pub exe_path: Option<String>,
    pub is_protected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemorySnapshot {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub load_percent: u32,
    pub commit_total_bytes: u64,
    pub commit_limit_bytes: u64,
    pub paged_pool_bytes: u64,
    pub non_paged_pool_bytes: u64,
    pub process_count: usize,
    pub top_processes: Vec<ProcessMemoryItem>,
}

// ==================== Module M: File Locksmith, Window Manager, External Tools & UX ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileLockHolder {
    pub pid: u32,
    pub process_name: String,
    pub app_name: String,
    pub service_name: Option<String>,
    pub app_type: String,
    pub exe_path: Option<String>,
    pub working_set_bytes: u64,
    pub restartable: bool,
    pub is_protected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileLockReport {
    pub target_path: String,
    pub is_dir: bool,
    pub scanned_files: usize,
    pub holders: Vec<FileLockHolder>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedWindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub class_name: String,
    pub pid: u32,
    pub process_name: String,
    pub visible: bool,
    pub hidden_by_us: bool,
    pub minimized: bool,
    pub maximized: bool,
    pub topmost: bool,
    pub click_through: bool,
    pub borderless: bool,
    pub opacity_pct: u8,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowManagerSnapshot {
    pub windows: Vec<ManagedWindowInfo>,
    pub screen_width: i32,
    pub screen_height: i32,
    pub hidden_by_us_count: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExternalToolEntry {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub exe_path: String,
    pub args: String,
    pub working_dir: String,
    pub run_as_admin: bool,
    pub exists: bool,
    pub publisher: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExeMetaPreview {
    pub path: String,
    pub suggested_name: String,
    pub description: String,
    pub publisher: Option<String>,
    pub exists: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FavoriteItem {
    pub id: String,
    pub route: String,
    pub tab: Option<String>,
    pub label: String,
    pub desc: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HistoryItem {
    pub route: String,
    pub tab: Option<String>,
    pub label: String,
    pub visited_at: String,
}

fn default_dashboard_widget_size() -> String {
    "sm".into()
}

fn default_dashboard_widget_accent() -> String {
    "auto".into()
}

pub fn default_dashboard_section_order() -> Vec<String> {
    vec![
        "shortcuts".into(),
        "telemetry".into(),
        "guards".into(),
        "widgets".into(),
        "scenes".into(),
        "keep_awake".into(),
        "recent".into(),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DashboardWidgetItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub target: String,
    #[serde(default = "default_dashboard_widget_size")]
    pub size: String,
    #[serde(default = "default_dashboard_widget_accent")]
    pub accent: String,
    #[serde(default)]
    pub custom_title: Option<String>,
    #[serde(default)]
    pub note_text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DashboardLayoutConfig {
    #[serde(default = "default_dashboard_section_order")]
    pub section_order: Vec<String>,
    #[serde(default)]
    pub hidden_sections: Vec<String>,
    #[serde(default)]
    pub widgets: Vec<DashboardWidgetItem>,
}

impl Default for DashboardLayoutConfig {
    fn default() -> Self {
        Self {
            section_order: default_dashboard_section_order(),
            hidden_sections: Vec::new(),
            widgets: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigImportSummary {
    pub imported_keys: Vec<String>,
    pub profiles_count: usize,
    pub message: String,
}

// ==================== Tier-1 Expansion: Repair, Crash Logs, Specs, UWP, Migration, Health, SpeedTest ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemRepairResult {
    pub op: String,
    pub label: String,
    pub exit_code: i32,
    pub elapsed_secs: u64,
    pub summary: String,
    pub output: String,
    pub reboot_recommended: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MinidumpFileInfo {
    pub file_name: String,
    pub path: String,
    pub size_bytes: u64,
    pub modified_at: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExhaustionProcess {
    pub name: String,
    pub pid: u32,
    pub bytes: u64,
    pub started: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExhaustionDetails {
    pub ids: Vec<u32>,
    pub ts_ms: Option<i64>,
    pub commit: Option<u64>,
    pub limit: Option<u64>,
    pub error_code: Option<u64>,
    pub processes: Vec<ExhaustionProcess>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrashEventEntry {
    pub id: String,
    pub timestamp: String,
    /// "bsod" | "power" | "gpu_tdr" | "hardware" | "app" | "memory"
    pub category: String,
    pub category_label: String,
    pub event_id: u32,
    pub source: String,
    pub title: String,
    pub stop_code: Option<String>,
    pub stop_name: Option<String>,
    pub suspected_module: Option<String>,
    pub friendly_advice: String,
    pub raw_message: String,
    pub memory: Option<ExhaustionDetails>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrashLogSnapshot {
    pub days: u32,
    pub minidump_dir: String,
    pub dump_files: Vec<MinidumpFileInfo>,
    pub events: Vec<CrashEventEntry>,
    pub bsod_count: usize,
    pub power_loss_count: usize,
    pub gpu_reset_count: usize,
    pub hardware_err_count: usize,
    pub app_crash_count: usize,
    pub memory_exhaustion_count: usize,
    pub memory_diagnostic_count: usize,
    pub summary_text: String,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RamModuleSpec {
    pub slot: String,
    pub manufacturer: String,
    pub part_number: String,
    pub capacity_bytes: u64,
    pub speed_mhz: u32,
    pub memory_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuSpecItem {
    pub name: String,
    pub driver_version: String,
    pub driver_date: String,
    pub vram_text: String,
    pub resolution: String,
    pub is_virtual: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorSpecItem {
    pub manufacturer: String,
    pub model: String,
    pub year: Option<u32>,
    pub resolution: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskSpecItem {
    pub model: String,
    pub size_bytes: u64,
    pub interface_type: String,
    pub media_type: String,
    pub firmware: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NicSpecItem {
    pub name: String,
    pub description: String,
    pub mac_address: String,
    pub speed_label: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareSpecSheet {
    pub generated_at: String,
    pub computer_name: String,
    pub os_name: String,
    pub os_version: String,
    pub os_build: String,
    pub os_arch: String,
    pub install_date: String,
    pub cpu_name: String,
    pub cpu_cores: u32,
    pub cpu_threads: u32,
    pub cpu_max_mhz: u32,
    pub board_vendor: String,
    pub board_product: String,
    pub bios_vendor: String,
    pub bios_version: String,
    pub bios_date: String,
    pub total_ram_bytes: u64,
    pub ram_modules: Vec<RamModuleSpec>,
    pub gpus: Vec<GpuSpecItem>,
    pub monitors: Vec<MonitorSpecItem>,
    pub disks: Vec<DiskSpecItem>,
    pub nics: Vec<NicSpecItem>,
    pub plain_text: String,
    pub markdown_text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UwpAppItem {
    pub name: String,
    pub package_full_name: String,
    pub display_name: String,
    pub publisher: String,
    pub version: String,
    pub friendly_desc: String,
    /// "safe" | "caution" | "locked"
    pub tier: String,
    pub tier_label: String,
    pub category: String,
    pub non_removable: bool,
    pub is_system_core: bool,
    pub store_url: Option<String>,
    pub reinstall_hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WingetExportPreviewItem {
    pub package_id: String,
    pub version: Option<String>,
    pub source: String,
    pub already_installed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WingetExportPreview {
    pub file_path: String,
    pub exported_at: Option<String>,
    pub packages: Vec<WingetExportPreviewItem>,
    pub total_count: usize,
    pub missing_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthCheckItem {
    pub id: String,
    pub category: String,
    pub title: String,
    /// "ok" | "warn" | "danger" | "info"
    pub status: String,
    pub status_label: String,
    pub summary: String,
    pub detail: String,
    pub action_label: Option<String>,
    pub target_route: Option<String>,
    pub target_tab: Option<String>,
    pub reclaimable_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthCheckReport {
    pub scanned_at: String,
    pub elapsed_ms: u64,
    pub ok_count: usize,
    pub warn_count: usize,
    pub danger_count: usize,
    pub info_count: usize,
    pub total_reclaimable_bytes: u64,
    pub safe_cache_ids: Vec<String>,
    pub safe_cache_bytes: u64,
    pub winget_checked: bool,
    pub items: Vec<HealthCheckItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthCheckStepState {
    pub id: String,
    pub label: String,
    /// "running" | "done" | "cancelled" | "error"
    pub state: String,
    #[serde(default)]
    pub elapsed_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthCheckStatus {
    pub run_id: u64,
    pub running: bool,
    pub include_winget: bool,
    pub completed_steps: usize,
    pub total_steps: usize,
    pub elapsed_ms: u64,
    pub steps: Vec<HealthCheckStepState>,
    pub partial_items: Vec<HealthCheckItem>,
    pub report: Option<HealthCheckReport>,
    pub error: Option<String>,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedTestNode {
    pub id: String,
    pub label: String,
    pub region: String,
    pub desc: String,
    pub supports_upload: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveNetRouteInfo {
    /// "ethernet" | "wifi" | "vpn" | "other" | "offline"
    pub kind: String,
    pub kind_label: String,
    pub adapter_name: String,
    pub adapter_desc: String,
    pub link_speed: String,
    pub link_speed_mbps: Option<u64>,
    pub ipv4: String,
    pub gateway: String,
    pub wifi_ssid: Option<String>,
    pub wifi_signal_pct: Option<u32>,
    pub wifi_standard: Option<String>,
    pub underlying_label: Option<String>,
    pub proxy_enabled: bool,
    pub proxy_server: String,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SpeedTestResult {
    pub id: String,
    pub tested_at: String,
    pub node_id: String,
    pub node_label: String,
    pub endpoint_host: String,
    pub latency_ms: f64,
    pub jitter_ms: f64,
    pub download_mbps: f64,
    pub download_peak_mbps: f64,
    pub download_mb_per_sec: f64,
    pub download_bytes: u64,
    pub download_secs: f64,
    pub upload_mbps: Option<f64>,
    pub upload_mb_per_sec: Option<f64>,
    pub upload_bytes: u64,
    pub samples_mbps: Vec<f64>,
    pub bandwidth_tier: String,
    pub friendly_verdict: String,
    pub note: Option<String>,
    #[serde(default)]
    pub connection_kind: Option<String>,
    #[serde(default)]
    pub connection_summary: Option<String>,
    #[serde(default)]
    pub proxy_enabled: Option<bool>,
}

// ==================== App Update Checker (Opt-in Manual GitHub Release Check) ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseAssetInfo {
    pub name: String,
    pub size_bytes: u64,
    pub download_url: String,
    /// "installer" | "portable" | "checksum" | "other"
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub latest_tag: String,
    pub has_update: bool,
    pub is_ahead: bool,
    pub release_name: String,
    pub published_at: Option<String>,
    pub release_notes: String,
    pub release_url: String,
    pub repo_url: String,
    pub assets: Vec<ReleaseAssetInfo>,
    pub checked_at: String,
    pub source_url: String,
    /// "portable" | "nsis"
    pub install_mode: String,
    pub recommended_asset_name: Option<String>,
}

/// Session-only, never restored from a previous process's staged metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateAccess {
    Direct,
    SwitchToStandard,
    Manual,
    Policy,
    ReadOnly,
    LaunchFailed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateDownloadStatus {
    /// "idle" | "fetching_checksum" | "downloading" | "verifying" | "ready" | "failed" | "cancelled"
    pub phase: String,
    pub tag: Option<String>,
    pub asset_name: Option<String>,
    /// "installer" | "portable"
    pub asset_kind: Option<String>,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bytes_per_sec: u64,
    pub sha256_verified: bool,
    pub sha256_actual: Option<String>,
    pub sha256_expected: Option<String>,
    pub saved_path: Option<String>,
    pub error: Option<String>,
    pub access: UpdateAccess,
    pub can_apply: bool,
    pub apply_mode: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StagedUpdateMeta {
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub asset_name: String,
    #[serde(default)]
    pub asset_kind: String,
    #[serde(default)]
    pub apply_mode: String,
    #[serde(default)]
    pub saved_path: String,
    #[serde(default)]
    pub total_bytes: u64,
    #[serde(default)]
    pub sha256_verified: bool,
    #[serde(default)]
    pub sha256_actual: Option<String>,
    #[serde(default)]
    pub sha256_expected: Option<String>,
    #[serde(default)]
    pub staged_at_ts: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateReminderState {
    #[serde(default)]
    pub last_check_ts: i64,
    #[serde(default)]
    pub cached_result: Option<UpdateCheckResult>,
    #[serde(default)]
    pub banner_seen_tag: Option<String>,
    #[serde(default)]
    pub snoozed_until_ts: i64,
    #[serde(default)]
    pub snoozed_tag: Option<String>,
    #[serde(default)]
    pub skipped_tag: Option<String>,
    #[serde(default)]
    pub staged_update: Option<StagedUpdateMeta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateOverviewStatus {
    pub current_version: String,
    pub install_mode: String,
    pub latest: Option<UpdateCheckResult>,
    pub download: UpdateDownloadStatus,
    pub last_check_ts: i64,
    pub snoozed_until_ts: i64,
    pub skipped_tag: Option<String>,
    pub has_available_update: bool,
    pub is_staged_ready: bool,
    pub should_show_banner: bool,
    pub checking: bool,
}

// ==================== Continuous Memory Monitor & Auto-Release Guard ====================

fn default_mem_interval() -> u32 {
    2
}
fn default_mem_threshold() -> u32 {
    85
}
fn default_mem_mode() -> String {
    "both".into()
}
fn default_mem_sustain() -> u32 {
    6
}
fn default_mem_cooldown() -> u32 {
    180
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryGuardConfig {
    #[serde(default)]
    pub monitor_enabled: bool,
    #[serde(default = "default_mem_interval")]
    pub sample_interval_secs: u32,
    #[serde(default)]
    pub auto_release_enabled: bool,
    #[serde(default = "default_mem_threshold")]
    pub threshold_percent: u32,
    /// "both" (工作集 + Standby List 深度释放) | "working_set" | "standby"
    #[serde(default = "default_mem_mode")]
    pub release_mode: String,
    #[serde(default = "default_mem_sustain")]
    pub sustain_secs: u32,
    #[serde(default = "default_mem_cooldown")]
    pub cooldown_secs: u32,
    /// When mode needs elevation (`both`) and app is not currently elevated, fall back to
    /// working-set trim silently instead of popping a surprise UAC prompt.
    #[serde(default = "default_true")]
    pub fallback_to_working_set: bool,
    #[serde(default)]
    pub exclude_processes: Vec<String>,
    #[serde(default = "default_true")]
    pub show_tray_percent: bool,
    #[serde(default = "default_true")]
    pub show_topbar_pill: bool,
}

impl Default for MemoryGuardConfig {
    fn default() -> Self {
        Self {
            monitor_enabled: false,
            sample_interval_secs: default_mem_interval(),
            auto_release_enabled: false,
            threshold_percent: default_mem_threshold(),
            release_mode: default_mem_mode(),
            sustain_secs: default_mem_sustain(),
            cooldown_secs: default_mem_cooldown(),
            fallback_to_working_set: true,
            exclude_processes: Vec::new(),
            show_tray_percent: true,
            show_topbar_pill: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemorySamplePoint {
    pub ts_ms: u64,
    pub load_percent: u32,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub total_bytes: u64,
    pub commit_bytes: u64,
    pub commit_limit_bytes: u64,
    pub commit_peak_bytes: u64,
    pub paged_pool_bytes: u64,
    pub non_paged_pool_bytes: u64,
    pub cache_bytes: u64,
    #[serde(default)]
    pub released: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MemoryGuardEvent {
    pub id: String,
    pub timestamp: String,
    pub trigger_load_percent: u32,
    pub after_load_percent: u32,
    pub before_used_bytes: u64,
    pub after_used_bytes: u64,
    pub freed_bytes: u64,
    pub requested_mode: String,
    /// "both" | "working_set" | "standby" | "skipped"
    pub actual_mode: String,
    pub trimmed_processes: usize,
    pub purged_standby: bool,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryGuardStatus {
    pub config: MemoryGuardConfig,
    pub running: bool,
    pub can_silent_deep_release: bool,
    pub is_self_elevated: bool,
    pub current: MemorySamplePoint,
    pub samples: Vec<MemorySamplePoint>,
    pub above_threshold_secs: u32,
    pub cooldown_remaining_secs: u32,
    pub total_auto_releases: u64,
    pub total_freed_bytes: u64,
    pub last_event: Option<MemoryGuardEvent>,
    pub events: Vec<MemoryGuardEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryGuardTick {
    pub running: bool,
    pub monitor_enabled: bool,
    pub auto_release_enabled: bool,
    pub threshold_percent: u32,
    pub show_topbar_pill: bool,
    pub show_tray_percent: bool,
    pub can_silent_deep_release: bool,
    pub is_self_elevated: bool,
    pub current: MemorySamplePoint,
    pub above_threshold_secs: u32,
    pub cooldown_remaining_secs: u32,
    pub total_auto_releases: u64,
    pub total_freed_bytes: u64,
    pub new_event: Option<MemoryGuardEvent>,
}

// ==================== Floating Desktop Status Ball ====================

fn default_fb_style() -> String {
    "capsule".into()
}

fn default_fb_theme() -> String {
    "auto".into()
}

fn default_fb_temp_source() -> String {
    "auto".into()
}

fn default_fb_dblclick() -> String {
    "open_memory".into()
}

fn default_fb_interval() -> u32 {
    1
}

fn default_fb_opacity() -> u32 {
    94
}

fn default_fb_ip_display() -> String {
    "auto".into()
}

fn default_fb_scale_percent() -> u32 {
    100
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FloatBallConfig {
    #[serde(default)]
    pub enabled: bool,
    /// "capsule" (sleek glass pill) | "orb" (classic circular dual-ring ball)
    #[serde(default = "default_fb_style")]
    pub style: String,
    /// "auto" | "dark" | "light"
    #[serde(default = "default_fb_theme")]
    pub theme: String,
    /// "auto" (GPU first, fallback SSD) | "gpu" | "ssd"
    #[serde(default = "default_fb_temp_source")]
    pub temp_source: String,
    /// "open_memory" | "trim_memory" | "open_overview" | "open_ip"
    #[serde(default = "default_fb_dblclick")]
    pub double_click_action: String,
    /// Sampling interval in seconds (1..=5).
    #[serde(default = "default_fb_interval")]
    pub interval_secs: u32,
    /// Master window opacity percent (60..=100).
    #[serde(default = "default_fb_opacity")]
    pub opacity_percent: u32,
    /// Automatically scale with both monitor DPI and high-resolution screen size (`short_side / 1080`).
    #[serde(default = "default_true")]
    pub auto_scale: bool,
    /// Additional user size multiplier percent (75..=200, default 100).
    #[serde(default = "default_fb_scale_percent")]
    pub scale_percent: u32,
    #[serde(default = "default_true")]
    pub always_on_top: bool,
    #[serde(default = "default_true")]
    pub snap_to_edge: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub click_through: bool,
    /// Whether to display the live IP slot / pill on the floating ball.
    #[serde(default = "default_true")]
    pub show_ip: bool,
    /// "auto" (prefers domestic CN direct IP, else overseas/proxy IP, else physical LAN IPv4;
    /// temporarily shows whichever channel just changed during a 6s alert flash)
    /// | "cn" (domestic direct only) | "public" (overseas/proxy exit only) | "lan" (physical LAN only)
    #[serde(default = "default_fb_ip_display")]
    pub ip_display: String,
    /// Masks middle octet on the floating ball (`104.28.*.9`) for screenshots/screen-sharing.
    #[serde(default)]
    pub mask_ip: bool,
    #[serde(default)]
    pub pos_x: Option<i32>,
    #[serde(default)]
    pub pos_y: Option<i32>,
}

impl Default for FloatBallConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            style: default_fb_style(),
            theme: default_fb_theme(),
            temp_source: default_fb_temp_source(),
            double_click_action: default_fb_dblclick(),
            interval_secs: default_fb_interval(),
            opacity_percent: default_fb_opacity(),
            auto_scale: true,
            scale_percent: default_fb_scale_percent(),
            always_on_top: true,
            snap_to_edge: true,
            locked: false,
            click_through: false,
            show_ip: true,
            ip_display: default_fb_ip_display(),
            mask_ip: false,
            pos_x: None,
            pos_y: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FloatBallTelemetry {
    pub ram_percent: u32,
    pub ram_used_bytes: u64,
    pub ram_total_bytes: u64,
    pub cpu_percent: u32,
    pub gpu_temp_c: Option<i32>,
    pub gpu_util_percent: Option<u32>,
    pub gpu_name: Option<String>,
    pub ssd_temp_c: Option<i32>,
    pub display_temp_c: Option<i32>,
    pub display_temp_label: String,
    #[serde(default)]
    pub cn_ip: Option<String>,
    #[serde(default)]
    pub cn_ip_country: Option<String>,
    #[serde(default)]
    pub cn_ip_location: Option<String>,
    #[serde(default)]
    pub public_ip: Option<String>,
    #[serde(default)]
    pub public_ip_country: Option<String>,
    #[serde(default)]
    pub public_ip_location: Option<String>,
    #[serde(default)]
    pub lan_ip: Option<String>,
    #[serde(default)]
    pub lan_adapter: Option<String>,
    #[serde(default)]
    pub tun_ip: Option<String>,
    #[serde(default)]
    pub tun_adapter: Option<String>,
    #[serde(default)]
    pub last_changed_kind: Option<String>,
    #[serde(default)]
    pub display_ip: Option<String>,
    #[serde(default)]
    pub display_ip_label: String,
    #[serde(default = "default_true")]
    pub ip_online: bool,
    #[serde(default)]
    pub ip_mismatch: bool,
    /// Effective render scale percent currently applied on the active monitor (e.g. 200 = 2.00x).
    #[serde(default)]
    pub effective_scale_percent: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FloatBallStatus {
    pub config: FloatBallConfig,
    pub running: bool,
    pub telemetry: FloatBallTelemetry,
    pub nvml_available: bool,
    pub nvme_temp_available: bool,
    pub cpu_temp_note: String,
}

// ==================== Continuous IP Change Monitor (IpGuard) ====================

fn default_ip_interval() -> u32 {
    60
}

fn default_ip_probe_mode() -> String {
    "both".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IpGuardConfig {
    /// Default false — zero automatic outbound network calls until user opts in.
    #[serde(default)]
    pub enabled: bool,
    /// Polling interval in seconds (10..=3600, default 60).
    #[serde(default = "default_ip_interval")]
    pub interval_secs: u32,
    #[serde(default = "default_true")]
    pub watch_public: bool,
    #[serde(default = "default_true")]
    pub watch_lan: bool,
    /// "both" (parallel CN direct + overseas/proxy exit, strictly isolated with zero cross-zone fallback)
    /// | "cn" (domestic direct endpoints only: ipip.net -> pconline -> oray -> 3322)
    /// | "global" (overseas/proxy endpoints only: ipinfo.io -> ip.sb -> ipify)
    #[serde(default = "default_ip_probe_mode")]
    pub probe_mode: String,
    #[serde(default = "default_true")]
    pub notify_windows: bool,
    #[serde(default = "default_true")]
    pub notify_float_ball: bool,
    #[serde(default = "default_true")]
    pub notify_toast: bool,
    #[serde(default)]
    pub sound_on_change: bool,
    #[serde(default)]
    pub mask_ip_in_ui: bool,
    /// Optional expected domestic direct public IP baseline; triggers mismatch warning when different.
    #[serde(default)]
    pub expected_cn_ip: String,
    /// Optional expected overseas/proxy public IP baseline; triggers mismatch warning when different.
    #[serde(default)]
    pub expected_public_ip: String,
}

impl Default for IpGuardConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_secs: default_ip_interval(),
            watch_public: true,
            watch_lan: true,
            probe_mode: default_ip_probe_mode(),
            notify_windows: true,
            notify_float_ball: true,
            notify_toast: true,
            sound_on_change: false,
            mask_ip_in_ui: false,
            expected_cn_ip: String::new(),
            expected_public_ip: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct IpChangeEvent {
    pub id: String,
    pub timestamp: String,
    /// "cn" (domestic direct) | "public" (overseas/proxy exit) | "lan" (local IPv4)
    pub kind: String,
    pub old_ip: Option<String>,
    pub new_ip: String,
    #[serde(default)]
    pub old_location: String,
    #[serde(default)]
    pub new_location: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub prev_duration_secs: Option<u64>,
    #[serde(default)]
    pub expected_mismatch: bool,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpGuardSnapshot {
    #[serde(default)]
    pub cn_ip: Option<String>,
    #[serde(default)]
    pub cn_location: String,
    #[serde(default)]
    pub cn_country: Option<String>,
    #[serde(default)]
    pub cn_source: Option<String>,
    #[serde(default)]
    pub cn_since: Option<String>,
    #[serde(default = "default_true")]
    pub cn_online: bool,
    #[serde(default)]
    pub cn_error: Option<String>,
    #[serde(default)]
    pub cn_consecutive_failures: u32,
    #[serde(default)]
    pub cn_expected_mismatch: bool,
    #[serde(default)]
    pub public_ip: Option<String>,
    #[serde(default)]
    pub public_location: String,
    #[serde(default)]
    pub public_country: Option<String>,
    #[serde(default)]
    pub public_source: Option<String>,
    #[serde(default)]
    pub public_since: Option<String>,
    #[serde(default = "default_true")]
    pub public_online: bool,
    #[serde(default)]
    pub public_error: Option<String>,
    #[serde(default)]
    pub lan_ip: Option<String>,
    #[serde(default)]
    pub lan_adapter: Option<String>,
    #[serde(default)]
    pub lan_is_tun: bool,
    #[serde(default)]
    pub lan_since: Option<String>,
    #[serde(default)]
    pub tun_ip: Option<String>,
    #[serde(default)]
    pub tun_adapter: Option<String>,
    #[serde(default)]
    pub last_changed_kind: Option<String>,
    #[serde(default)]
    pub last_checked_at: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub consecutive_failures: u32,
    #[serde(default = "default_true")]
    pub online: bool,
    #[serde(default)]
    pub expected_mismatch: bool,
    #[serde(default)]
    pub unread_changes: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpGuardStatus {
    pub config: IpGuardConfig,
    pub running: bool,
    pub next_check_in_secs: u32,
    pub snapshot: IpGuardSnapshot,
    pub total_changes: u64,
    pub events: Vec<IpChangeEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpGuardTick {
    pub running: bool,
    pub next_check_in_secs: u32,
    pub snapshot: IpGuardSnapshot,
    pub total_changes: u64,
    pub new_events: Vec<IpChangeEvent>,
}

// ==================== Smart CPU Anti-Stutter Guard & Stutter Diagnosis ====================

fn default_cpu_interval_ms() -> u32 {
    1000
}
fn default_cpu_trigger() -> u32 {
    80
}
fn default_cpu_release() -> u32 {
    60
}
fn default_cpu_sustain_secs() -> u32 {
    1
}
fn default_cpu_group_min() -> u32 {
    12
}
fn default_cpu_throttle_mode() -> String {
    "below_normal".into()
}
fn default_cpu_reserve_cores() -> u32 {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(4);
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
pub fn default_cpu_whitelist() -> Vec<String> {
    [
        "explorer.exe",
        "dwm.exe",
        "audiodg.exe",
        "taskmgr.exe",
        "searchhost.exe",
        "startmenuexperiencehost.exe",
        "shellhost.exe",
        "shellexperiencehost.exe",
        "textinputhost.exe",
        "ctfmon.exe",
        "runtimebroker.exe",
        "searchindexer.exe",
        "applicationframehost.exe",
        "taskhostw.exe",
        "lockapp.exe",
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
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuGuardConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_cpu_interval_ms")]
    pub sample_interval_ms: u32,
    #[serde(default = "default_cpu_trigger")]
    pub trigger_cpu_percent: u32,
    #[serde(default = "default_cpu_release")]
    pub release_cpu_percent: u32,
    #[serde(default = "default_cpu_sustain_secs")]
    pub sustain_secs: u32,
    #[serde(default = "default_cpu_group_min")]
    pub group_min_cpu_percent: u32,
    /// "below_normal" | "ecoqos" | "idle"
    #[serde(default = "default_cpu_throttle_mode")]
    pub throttle_mode: String,
    #[serde(default = "default_cpu_reserve_cores")]
    pub reserve_cores: u32,
    #[serde(default = "default_true")]
    pub protect_foreground: bool,
    #[serde(default)]
    pub always_throttle_rules: Vec<String>,
    #[serde(default = "default_cpu_whitelist")]
    pub whitelist: Vec<String>,
}

impl Default for CpuGuardConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            sample_interval_ms: default_cpu_interval_ms(),
            trigger_cpu_percent: default_cpu_trigger(),
            release_cpu_percent: default_cpu_release(),
            sustain_secs: default_cpu_sustain_secs(),
            group_min_cpu_percent: default_cpu_group_min(),
            throttle_mode: default_cpu_throttle_mode(),
            reserve_cores: default_cpu_reserve_cores(),
            protect_foreground: true,
            always_throttle_rules: Vec::new(),
            whitelist: default_cpu_whitelist(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuSamplePoint {
    pub ts_ms: u64,
    pub cpu_percent: u32,
    pub engaged: bool,
    pub throttled_count: u32,
    pub commit_ratio_pct: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveThrottledGroup {
    pub name: String,
    pub pid_count: u32,
    pub cpu_percent: f32,
    /// "auto" | "rule"
    pub reason: String,
    pub mode: String,
    pub affinity_limited: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CpuGuardEvent {
    pub id: String,
    pub timestamp: String,
    /// "engage" | "release" | "rule"
    pub kind: String,
    pub cpu_percent: u32,
    pub summary: String,
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default)]
    pub affected_pids: u32,
    #[serde(default)]
    pub reserved_cores: u32,
    #[serde(default)]
    pub mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuGuardStatus {
    pub config: CpuGuardConfig,
    pub running: bool,
    pub engaged: bool,
    pub logical_cores: u32,
    pub recommended_reserve_cores: u32,
    pub is_self_elevated: bool,
    pub above_sustain_secs: u32,
    pub active_throttled_pids: u32,
    pub skipped_elevated_pids: u32,
    pub active_groups: Vec<ActiveThrottledGroup>,
    pub total_interventions: u64,
    pub current: CpuSamplePoint,
    pub samples: Vec<CpuSamplePoint>,
    pub events: Vec<CpuGuardEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuGuardTick {
    pub running: bool,
    pub engaged: bool,
    pub above_sustain_secs: u32,
    pub active_throttled_pids: u32,
    pub skipped_elevated_pids: u32,
    pub active_groups: Vec<ActiveThrottledGroup>,
    pub total_interventions: u64,
    pub current: CpuSamplePoint,
    pub new_event: Option<CpuGuardEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupedProcessStat {
    pub name: String,
    pub instance_count: u32,
    pub pids: Vec<u32>,
    pub cpu_percent: f32,
    pub working_set_bytes: u64,
    pub commit_bytes: u64,
    pub io_bytes_per_sec: u64,
    pub is_protected: bool,
    pub is_throttled: bool,
    pub is_whitelisted: bool,
    pub is_rule_target: bool,
    pub tag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HookSuspectItem {
    pub name: String,
    pub instance_count: u32,
    pub category: String,
    pub note: String,
    pub working_set_bytes: u64,
    pub whitelisted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StutterFinding {
    pub id: String,
    /// "ok" | "warn" | "high"
    pub severity: String,
    pub title: String,
    pub detail: String,
    pub action_label: Option<String>,
    pub action_target: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StutterDiagnosisSnapshot {
    pub sampled_at: String,
    pub sample_window_ms: u32,
    pub logical_cores: u32,
    pub total_cpu_percent: f32,
    pub ram_load_percent: u32,
    pub ram_used_bytes: u64,
    pub ram_total_bytes: u64,
    pub commit_bytes: u64,
    pub commit_limit_bytes: u64,
    pub commit_ratio_to_phys: f32,
    pub compressed_memory_bytes: u64,
    pub process_count: u32,
    pub used_nt_query: bool,
    pub grouped_processes: Vec<GroupedProcessStat>,
    pub hook_suspects: Vec<HookSuspectItem>,
    pub findings: Vec<StutterFinding>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoJobsStatus {
    pub cargo_installed: bool,
    pub config_path: String,
    pub config_exists: bool,
    pub current_jobs: Option<u32>,
    pub logical_cores: u32,
    pub recommended_jobs: u32,
}

// ==================== Cursor Clip Guard & Unlocker ====================

fn default_cursor_poll_ms() -> u32 {
    150
}

fn default_cursor_unlock_delay_ms() -> u32 {
    400
}

fn default_cursor_hotkey_preset() -> String {
    "ctrl_alt_shift_u".into()
}

fn default_repeat_one() -> u32 {
    1
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenRect {
    #[serde(default)]
    pub left: i32,
    #[serde(default)]
    pub top: i32,
    #[serde(default)]
    pub right: i32,
    #[serde(default)]
    pub bottom: i32,
    #[serde(default)]
    pub width: i32,
    #[serde(default)]
    pub height: i32,
}

impl ScreenRect {
    pub fn from_ltrb(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
            width: right.saturating_sub(left),
            height: bottom.saturating_sub(top),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorRectInfo {
    #[serde(default)]
    pub device_name: String,
    #[serde(default)]
    pub is_primary: bool,
    #[serde(default)]
    pub monitor: ScreenRect,
    #[serde(default)]
    pub work: ScreenRect,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorWindowMatch {
    #[serde(default)]
    pub hwnd: i64,
    #[serde(default)]
    pub pid: u32,
    #[serde(default)]
    pub process_name: String,
    #[serde(default)]
    pub exe_path: String,
    #[serde(default)]
    pub class_name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub visible: bool,
    #[serde(default)]
    pub cloaked: bool,
    #[serde(default)]
    pub is_child: bool,
    #[serde(default)]
    pub window_rect: ScreenRect,
    #[serde(default)]
    pub client_rect: Option<ScreenRect>,
    /// "foreground" | "capture" | "under_cursor" | "exact_rect" | "exact_client"
    /// | "near_rect" | "near_client" | "same_size" | "contains_clip" | "child_exact" | "size_scan"
    #[serde(default)]
    pub match_kind: String,
    #[serde(default)]
    pub score: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorGuardConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_cursor_poll_ms")]
    pub poll_interval_ms: u32,
    #[serde(default)]
    pub auto_unlock: bool,
    #[serde(default = "default_cursor_unlock_delay_ms")]
    pub auto_unlock_delay_ms: u32,
    #[serde(default = "default_true")]
    pub ignore_fullscreen_foreground: bool,
    #[serde(default)]
    pub hotkey_enabled: bool,
    /// "ctrl_alt_shift_u" | "ctrl_alt_u" | "ctrl_alt_f12" | "ctrl_alt_home"
    #[serde(default = "default_cursor_hotkey_preset")]
    pub hotkey_preset: String,
    #[serde(default)]
    pub beep_on_unlock: bool,
    #[serde(default)]
    pub whitelist: Vec<String>,
}

impl Default for CursorGuardConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            poll_interval_ms: default_cursor_poll_ms(),
            auto_unlock: false,
            auto_unlock_delay_ms: default_cursor_unlock_delay_ms(),
            ignore_fullscreen_foreground: true,
            hotkey_enabled: false,
            hotkey_preset: default_cursor_hotkey_preset(),
            beep_on_unlock: false,
            whitelist: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorLockEvent {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub timestamp: String,
    #[serde(default)]
    pub date_time: String,
    /// "detected" | "auto_unlocked" | "manual_unlocked" | "hotkey_unlocked" | "tray_unlocked" | "released"
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub clip_rect: ScreenRect,
    #[serde(default)]
    pub virtual_rect: ScreenRect,
    #[serde(default)]
    pub cursor_x: i32,
    #[serde(default)]
    pub cursor_y: i32,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default = "default_repeat_one")]
    pub repeat_count: u32,
    #[serde(default)]
    pub unlocked: bool,
    #[serde(default)]
    pub skipped_reason: Option<String>,
    #[serde(default)]
    pub suspect_process: Option<String>,
    #[serde(default)]
    pub suspect_pid: Option<u32>,
    /// "high" | "medium" | "low" | "unknown"
    #[serde(default)]
    pub suspect_confidence: String,
    #[serde(default)]
    pub foreground: Option<CursorWindowMatch>,
    #[serde(default)]
    pub capture_window: Option<CursorWindowMatch>,
    #[serde(default)]
    pub under_cursor: Option<CursorWindowMatch>,
    #[serde(default)]
    pub matched_windows: Vec<CursorWindowMatch>,
    #[serde(default)]
    pub summary: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorSnapshot {
    #[serde(default)]
    pub sampled_at: String,
    #[serde(default)]
    pub is_clipped: bool,
    #[serde(default)]
    pub is_full_monitor_clip: bool,
    #[serde(default)]
    pub clip_rect: ScreenRect,
    #[serde(default)]
    pub virtual_rect: ScreenRect,
    #[serde(default)]
    pub cursor_x: i32,
    #[serde(default)]
    pub cursor_y: i32,
    #[serde(default)]
    pub monitors: Vec<MonitorRectInfo>,
    #[serde(default)]
    pub foreground: Option<CursorWindowMatch>,
    #[serde(default)]
    pub capture_window: Option<CursorWindowMatch>,
    #[serde(default)]
    pub under_cursor: Option<CursorWindowMatch>,
    #[serde(default)]
    pub matched_windows: Vec<CursorWindowMatch>,
    #[serde(default)]
    pub suspect_process: Option<String>,
    #[serde(default)]
    pub suspect_pid: Option<u32>,
    #[serde(default)]
    pub suspect_confidence: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorGuardStatus {
    pub config: CursorGuardConfig,
    pub running: bool,
    pub hotkey_active: bool,
    pub hotkey_label: String,
    pub hotkey_error: Option<String>,
    pub is_self_elevated: bool,
    pub total_detections: u64,
    pub total_unlocks: u64,
    pub snapshot: CursorSnapshot,
    pub events: Vec<CursorLockEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorGuardTick {
    pub running: bool,
    pub hotkey_active: bool,
    pub hotkey_error: Option<String>,
    pub total_detections: u64,
    pub total_unlocks: u64,
    pub snapshot: CursorSnapshot,
    pub new_event: Option<CursorLockEvent>,
    pub updated_events: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorBinarySuspect {
    pub process_name: String,
    pub instance_count: u32,
    pub pids: Vec<u32>,
    pub has_clip_cursor: bool,
    pub has_windows_hook: bool,
    pub matched_dlls: Vec<String>,
    pub category: String,
    pub whitelisted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorUnlockResult {
    pub was_clipped: bool,
    pub unlocked: bool,
    pub still_clipped: bool,
    pub before_rect: ScreenRect,
    pub after_rect: ScreenRect,
    pub virtual_rect: ScreenRect,
    pub suspect_process: Option<String>,
    pub suspect_pid: Option<u32>,
    pub message: String,
    pub event: Option<CursorLockEvent>,
}

// ==================== Wireless Peripheral Battery & Low-Battery Guard (BT + 2.4G/USB) ====================

fn default_bt_interval_secs() -> u32 {
    180
}

fn default_bt_threshold() -> u32 {
    20
}

fn default_transport_bt() -> String {
    "bluetooth".into()
}

fn default_charging_unknown() -> String {
    "unknown".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BluetoothDeviceInfo {
    pub id: String,
    pub name: String,
    /// "audio" | "phone" | "mouse" | "keyboard" | "gamepad" | "other"
    pub kind: String,
    pub connected: bool,
    pub battery_percent: Option<u8>,
    pub is_ble: bool,
    pub last_connected: Option<String>,
    pub is_low: bool,
    pub ignored: bool,
    /// "bluetooth" | "ble" | "2.4g" | "usb" | "xinput"
    #[serde(default = "default_transport_bt")]
    pub transport: String,
    /// Human-readable protocol source, e.g. "Logitech HID++ 2.0", "Win32 Bluetooth".
    #[serde(default)]
    pub protocol: String,
    /// "unknown" | "discharging" | "charging" | "full" | "error"
    #[serde(default = "default_charging_unknown")]
    pub charging_status: String,
    /// `Some(false)` for replaceable AA/AAA batteries, `Some(true)` for rechargeable.
    #[serde(default)]
    pub rechargeable: Option<bool>,
    /// Raw battery voltage in mV when available (e.g. HID++ 0x1001).
    #[serde(default)]
    pub voltage_mv: Option<u32>,
    /// True when percentage is mapped from coarse bars or a voltage curve.
    #[serde(default)]
    pub is_approximate: bool,
    /// USB VID:PID string (e.g. "046D:C53F") for 2.4G/USB peripherals.
    #[serde(default)]
    pub vid_pid: Option<String>,
    /// Extra detail or honest explanation when battery cannot be read.
    #[serde(default)]
    pub battery_note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BluetoothGuardConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_bt_interval_secs")]
    pub interval_secs: u32,
    #[serde(default = "default_bt_threshold")]
    pub low_threshold_pct: u32,
    #[serde(default = "default_true")]
    pub only_connected: bool,
    #[serde(default = "default_true")]
    pub notify_windows: bool,
    #[serde(default = "default_true")]
    pub notify_toast: bool,
    #[serde(default = "default_true")]
    pub include_wireless_24g: bool,
    #[serde(default)]
    pub ignored_ids: Vec<String>,
    #[serde(default)]
    pub hidden_ids: Vec<String>,
    #[serde(default)]
    pub hidden_labels: std::collections::HashMap<String, String>,
}

impl Default for BluetoothGuardConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_secs: default_bt_interval_secs(),
            low_threshold_pct: default_bt_threshold(),
            only_connected: true,
            notify_windows: true,
            notify_toast: true,
            include_wireless_24g: true,
            ignored_ids: Vec::new(),
            hidden_ids: Vec::new(),
            hidden_labels: std::collections::HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BluetoothAlertEvent {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub timestamp: String,
    #[serde(default)]
    pub device_id: String,
    #[serde(default)]
    pub device_name: String,
    #[serde(default)]
    pub battery_percent: u8,
    #[serde(default)]
    pub threshold_pct: u32,
    #[serde(default)]
    pub connected: bool,
    #[serde(default)]
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BluetoothGuardStatus {
    pub config: BluetoothGuardConfig,
    pub running: bool,
    #[serde(default)]
    pub hotplug_active: bool,
    pub sampled_at: String,
    pub devices: Vec<BluetoothDeviceInfo>,
    pub low_count: usize,
    pub with_battery_count: usize,
    pub events: Vec<BluetoothAlertEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BluetoothGuardTick {
    pub running: bool,
    pub sampled_at: String,
    pub devices: Vec<BluetoothDeviceInfo>,
    pub low_count: usize,
    pub new_events: Vec<BluetoothAlertEvent>,
}

// ==================== Continuous ICMP Ping & Traceroute ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PingProbeResult {
    pub ts_ms: u64,
    pub host: String,
    pub resolved_ip: Option<String>,
    pub ok: bool,
    pub rtt_ms: Option<f64>,
    pub ttl: Option<u8>,
    pub status_code: u32,
    pub status_text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceHopInfo {
    pub hop: u8,
    pub ip: Option<String>,
    pub is_private: bool,
    pub reached_target: bool,
    pub sent: u32,
    pub received: u32,
    pub loss_pct: f64,
    pub last_ms: Option<f64>,
    pub min_ms: Option<f64>,
    pub avg_ms: Option<f64>,
    pub max_ms: Option<f64>,
    pub jitter_ms: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TracerouteResult {
    pub host: String,
    pub resolved_ip: String,
    pub reached: bool,
    pub cancelled: bool,
    pub elapsed_ms: u64,
    pub hops: Vec<TraceHopInfo>,
}

// ==================== On-Demand Quick Tools (Color Picker / Fonts / Clipboard) ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorSampleResult {
    pub x: i32,
    pub y: i32,
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub hex: String,
    pub rgb_css: String,
    pub hsl_css: String,
    pub hsv_css: String,
    pub prefer_dark_text: bool,
    pub grid_size: u32,
    pub pixels: Vec<String>,
    pub capture_hotkey_pressed: bool,
    pub cancel_key_pressed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemFontEntry {
    pub family: String,
    pub is_monospace: bool,
    pub supports_cjk: bool,
    /// "TrueType" | "OpenType" | "Raster" | "Vector"
    pub font_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardActionResult {
    pub ok: bool,
    pub message: String,
    pub char_count: usize,
}

// ==================== Proxy / VPN Per-App Traffic Monitor & History ====================

fn default_proxy_traffic_mode() -> String {
    "split".into()
}

fn default_proxy_retention_days() -> u32 {
    90
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProxyTrafficConfig {
    /// Strictly opt-in (`false` by default): zero ETW session / background wakeups when off.
    #[serde(default)]
    pub enabled: bool,
    /// "split" (TUN overseas/Fake-IP + local proxy ports; excludes CN direct IPs)
    /// | "global" (all non-LAN TUN + local proxy port traffic counts as proxy)
    /// | "controller" (reads local 127.0.0.1 Clash/Mihomo/sing-box /connections API)
    #[serde(default = "default_proxy_traffic_mode")]
    pub mode: String,
    /// Optional loopback-only Clash/Mihomo/sing-box External Controller URL (e.g. "http://127.0.0.1:9090").
    #[serde(default)]
    pub controller_url: String,
    /// Optional controller Bearer secret (stored locally in SQLite).
    #[serde(default)]
    pub controller_secret: String,
    /// Optional manual TUN adapter alias override (empty = auto-detect).
    #[serde(default)]
    pub pinned_tun_adapter: String,
    /// Extra local proxy listening ports to treat as proxy traffic.
    #[serde(default)]
    pub custom_proxy_ports: Vec<u16>,
    /// Extra proxy kernel exe names to exclude from app double-counting & track as core upstream.
    #[serde(default)]
    pub custom_proxy_processes: Vec<String>,
    /// Optional daily proxy quota threshold in GB (0 = disabled).
    #[serde(default)]
    pub daily_quota_gb: f64,
    /// Optional monthly proxy quota threshold in GB (0 = disabled).
    #[serde(default)]
    pub monthly_quota_gb: f64,
    /// History retention window in days (7..=365, default 90).
    #[serde(default = "default_proxy_retention_days")]
    pub retention_days: u32,
    #[serde(default = "default_true")]
    pub notify_on_quota: bool,
}

impl Default for ProxyTrafficConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: default_proxy_traffic_mode(),
            controller_url: String::new(),
            controller_secret: String::new(),
            pinned_tun_adapter: String::new(),
            custom_proxy_ports: Vec::new(),
            custom_proxy_processes: Vec::new(),
            daily_quota_gb: 0.0,
            monthly_quota_gb: 0.0,
            retention_days: default_proxy_retention_days(),
            notify_on_quota: true,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyTrafficTopology {
    #[serde(default)]
    pub tun_adapter: Option<String>,
    #[serde(default)]
    pub tun_ips: Vec<String>,
    #[serde(default)]
    pub system_proxy_enabled: bool,
    #[serde(default)]
    pub system_proxy_server: String,
    #[serde(default)]
    pub detected_proxy_processes: Vec<String>,
    #[serde(default)]
    pub detected_proxy_ports: Vec<u16>,
    #[serde(default)]
    pub available_tun_adapters: Vec<String>,
    #[serde(default)]
    pub is_elevated: bool,
    #[serde(default)]
    pub etw_capable: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyTrafficRatePoint {
    pub ts_ms: u64,
    pub proxy_rx_bps: u64,
    pub proxy_tx_bps: u64,
    pub direct_rx_bps: u64,
    pub direct_tx_bps: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyTrafficAppStat {
    pub app_key: String,
    pub app_name: String,
    #[serde(default)]
    pub app_path: String,
    pub proxy_rx: u64,
    pub proxy_tx: u64,
    pub direct_rx: u64,
    pub direct_tx: u64,
    #[serde(default)]
    pub lan_rx: u64,
    #[serde(default)]
    pub lan_tx: u64,
    #[serde(default)]
    pub live_proxy_rx_bps: u64,
    #[serde(default)]
    pub live_proxy_tx_bps: u64,
    #[serde(default)]
    pub live_direct_rx_bps: u64,
    #[serde(default)]
    pub live_direct_tx_bps: u64,
    #[serde(default)]
    pub active_conns: u32,
    #[serde(default)]
    pub top_nodes: Vec<String>,
    #[serde(default)]
    pub last_seen_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyTrafficNodeStat {
    pub name: String,
    pub rx: u64,
    pub tx: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyTrafficBucket {
    pub label: String,
    pub key: String,
    pub proxy_rx: u64,
    pub proxy_tx: u64,
    pub direct_rx: u64,
    pub direct_tx: u64,
    pub core_rx: u64,
    pub core_tx: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyTrafficSummary {
    pub proxy_rx: u64,
    pub proxy_tx: u64,
    pub direct_rx: u64,
    pub direct_tx: u64,
    pub core_rx: u64,
    pub core_tx: u64,
    pub app_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyTrafficReport {
    /// "today" | "yesterday" | "7d" | "30d" | "month" | "all"
    pub range: String,
    pub from_day: String,
    pub to_day: String,
    pub summary: ProxyTrafficSummary,
    pub apps: Vec<ProxyTrafficAppStat>,
    pub series: Vec<ProxyTrafficBucket>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyTrafficStatus {
    pub config: ProxyTrafficConfig,
    pub running: bool,
    /// "idle" | "etw_split" | "etw_global" | "controller_api" | "fallback_nic"
    pub capture_mode: String,
    pub status_note: String,
    pub last_error: Option<String>,
    pub topology: ProxyTrafficTopology,
    pub live_proxy_rx_bps: u64,
    pub live_proxy_tx_bps: u64,
    pub live_direct_rx_bps: u64,
    pub live_direct_tx_bps: u64,
    pub live_core_rx_bps: u64,
    pub live_core_tx_bps: u64,
    pub today: ProxyTrafficSummary,
    pub month: ProxyTrafficSummary,
    pub history: Vec<ProxyTrafficRatePoint>,
    pub top_live_apps: Vec<ProxyTrafficAppStat>,
    pub top_nodes: Vec<ProxyTrafficNodeStat>,
    pub quota_alert: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyTrafficTick {
    pub running: bool,
    pub capture_mode: String,
    pub status_note: String,
    pub last_error: Option<String>,
    pub topology: ProxyTrafficTopology,
    pub live_proxy_rx_bps: u64,
    pub live_proxy_tx_bps: u64,
    pub live_direct_rx_bps: u64,
    pub live_direct_tx_bps: u64,
    pub live_core_rx_bps: u64,
    pub live_core_tx_bps: u64,
    pub today: ProxyTrafficSummary,
    pub month: ProxyTrafficSummary,
    pub point: ProxyTrafficRatePoint,
    pub top_live_apps: Vec<ProxyTrafficAppStat>,
    pub top_nodes: Vec<ProxyTrafficNodeStat>,
    pub quota_alert: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyControllerTestResult {
    pub ok: bool,
    pub version: String,
    pub active_connections: usize,
    pub message: String,
}

// ==================== Cloud Link & File Security Inspector ====================

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InspectorConfigStatus {
    pub urlscan_configured: bool,
    pub urlscan_masked: String,
    pub virustotal_configured: bool,
    pub virustotal_masked: String,
    /// "unlisted" (default) | "public"
    pub urlscan_visibility: String,
    pub dpapi_protected: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InspectorConfigSaveInput {
    /// None = keep existing; Some("") = clear; Some(key) = replace.
    pub urlscan_api_key: Option<String>,
    /// None = keep existing; Some("") = clear; Some(key) = replace.
    pub virustotal_api_key: Option<String>,
    /// Optional: "unlisted" | "public"
    pub urlscan_visibility: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InspectorKeyTestResult {
    pub urlscan_ok: Option<bool>,
    pub urlscan_message: String,
    pub virustotal_ok: Option<bool>,
    pub virustotal_message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectorFinding {
    /// "danger" | "warn" | "info" | "ok"
    pub severity: String,
    pub title: String,
    pub detail: String,
    /// "local" | "urlscan" | "virustotal" | "defender"
    pub source: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UrlOfflineAnalysis {
    pub raw_input: String,
    pub normalized_url: String,
    pub valid_http_url: bool,
    pub scheme: String,
    pub host: String,
    pub registrable_domain: String,
    pub port: Option<u16>,
    pub path_preview: String,
    pub is_ip_literal: bool,
    pub is_private_or_local: bool,
    pub is_shortener: bool,
    pub is_ip_grabber: bool,
    pub is_request_logger: bool,
    pub has_punycode: bool,
    pub has_credentials: bool,
    pub has_executable_ext: bool,
    pub findings: Vec<InspectorFinding>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UrlscanCloudReport {
    /// "ok" | "skipped" | "error" | "timeout" | "cancelled"
    pub status: String,
    pub message: String,
    pub scan_id: Option<String>,
    pub visibility: Option<String>,
    pub report_url: Option<String>,
    pub scanned_from: Option<String>,
    pub final_url: Option<String>,
    pub final_domain: Option<String>,
    pub page_title: Option<String>,
    pub http_status: Option<u16>,
    pub server_ip: Option<String>,
    pub server_country_code: Option<String>,
    pub server_country_zh: Option<String>,
    pub server_city: Option<String>,
    pub asn_name: Option<String>,
    pub tls_issuer: Option<String>,
    pub tls_age_days: Option<i64>,
    pub requests_count: u32,
    pub unique_ips: u32,
    pub unique_countries: u32,
    pub unique_domains: u32,
    pub redirect_chain: Vec<String>,
    pub overall_score: i32,
    pub malicious: bool,
    pub categories_zh: Vec<String>,
    pub brands: Vec<String>,
    pub screenshot_data_url: Option<String>,
    pub summary_zh: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VtEngineHit {
    pub engine: String,
    pub category: String,
    pub category_zh: String,
    pub result_raw: String,
    pub result_zh: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VirusTotalCloudReport {
    /// "ok" | "not_found" | "skipped" | "error" | "timeout" | "cancelled"
    pub status: String,
    pub message: String,
    pub report_url: Option<String>,
    pub cached_hit: bool,
    pub malicious: u32,
    pub suspicious: u32,
    pub harmless: u32,
    pub undetected: u32,
    pub timeout: u32,
    pub total_engines: u32,
    pub reputation: Option<i64>,
    pub final_url: Option<String>,
    pub page_title: Option<String>,
    pub threat_label: Option<String>,
    pub last_analysis_date: Option<String>,
    pub flagged_engines: Vec<VtEngineHit>,
    pub summary_zh: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkInspectReport {
    pub id: String,
    pub checked_at: String,
    pub elapsed_ms: u64,
    /// "danger" | "warn" | "safe" | "unknown"
    pub verdict: String,
    pub verdict_title: String,
    pub verdict_summary: String,
    pub advice_zh: String,
    pub offline: UrlOfflineAnalysis,
    pub urlscan: UrlscanCloudReport,
    pub virustotal: VirusTotalCloudReport,
    pub combined_findings: Vec<InspectorFinding>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FileMotwInfo {
    pub present: bool,
    pub zone_id: Option<u32>,
    pub zone_label_zh: String,
    pub referrer_url: Option<String>,
    pub host_url: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FileSignatureInfo {
    pub checked: bool,
    pub signed: bool,
    pub valid: bool,
    pub status: String,
    pub status_zh: String,
    pub publisher: String,
    pub issuer: String,
    pub not_after: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FileDefenderScanResult {
    /// "clean" | "threat" | "skipped" | "error"
    pub status: String,
    pub message: String,
    pub threat_names: Vec<String>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileInspectReport {
    pub id: String,
    pub checked_at: String,
    pub elapsed_ms: u64,
    pub file_path: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub extension: String,
    pub detected_magic_zh: String,
    pub sha256: String,
    /// "danger" | "warn" | "safe" | "unknown"
    pub verdict: String,
    pub verdict_title: String,
    pub verdict_summary: String,
    pub advice_zh: String,
    pub motw: FileMotwInfo,
    pub signature: FileSignatureInfo,
    pub zip_entries_checked: u32,
    pub extracted_urls: Vec<String>,
    pub virustotal: VirusTotalCloudReport,
    pub defender: FileDefenderScanResult,
    pub findings: Vec<InspectorFinding>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InspectorHistoryItem {
    pub id: String,
    pub checked_at: String,
    /// "url" | "file"
    pub kind: String,
    pub target: String,
    /// "danger" | "warn" | "safe" | "unknown"
    pub verdict: String,
    pub verdict_title: String,
    pub summary: String,
    pub vt_malicious: u32,
    pub vt_total: u32,
    pub urlscan_report_url: Option<String>,
    pub vt_report_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectorProgressEvent {
    pub phase: String,
    pub message: String,
    pub percent: u8,
}
