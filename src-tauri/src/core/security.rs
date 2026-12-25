use std::path::Path;

use chrono::{Duration, Utc};
use serde_json::{json, Value};

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::power;
use crate::core::types::{
    ActionPreview, ActionSpec, DefenderInfo, ElevatedCommand, KeepAwakeMode, LoginSecurityInfo,
    PrivacyTweaks, RegHive, RiskLevel, SecurityPolicyTweaks, SecuritySnapshot, UacInfo,
    WindowsUpdateInfo,
};
use crate::core::win_util::{current_user_sid_string, run_powershell_utf8};

const UAC_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
const WU_UX_KEY: &str = r"SOFTWARE\Microsoft\WindowsUpdate\UX\Settings";
const WU_AU_POLICY_KEY: &str = r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU";
const DESKTOP_KEY: &str = r"Control Panel\Desktop";
const CDM_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
const EXPLORER_ADV_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const EXPLORER_POLICY_KEY: &str = r"Software\Policies\Microsoft\Windows\Explorer";
const COPILOT_POLICY_KEY: &str = r"Software\Policies\Microsoft\Windows\WindowsCopilot";
const WINDOWS_AI_POLICY_KEY: &str = r"Software\Policies\Microsoft\Windows\WindowsAI";
const PRIVACY_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Privacy";
const TELEMETRY_POLICY_KEY: &str = r"SOFTWARE\Policies\Microsoft\Windows\DataCollection";
const DEVICE_METADATA_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Device Metadata";

const WU_PAUSE_VALUE_NAMES: [&str; 6] = [
    "PauseUpdatesStartTime",
    "PauseUpdatesExpiryTime",
    "PauseFeatureUpdatesStartTime",
    "PauseFeatureUpdatesEndTime",
    "PauseQualityUpdatesStartTime",
    "PauseQualityUpdatesEndTime",
];

const LOCK_SCREEN_TIP_KEYS: [&str; 2] = [
    "RotatingLockScreenOverlayEnabled",
    "SubscribedContent-338387Enabled",
];

const WINDOWS_TIP_KEYS: [&str; 2] = ["SoftLandingEnabled", "SubscribedContent-338389Enabled"];

const SETTINGS_AD_KEYS: [&str; 3] = [
    "SubscribedContent-338393Enabled",
    "SubscribedContent-353694Enabled",
    "SubscribedContent-353696Enabled",
];

/// Returns the current Windows build number from `HKLM\...\CurrentVersion\CurrentBuildNumber` (0 on non-Windows).
pub fn current_windows_build_number() -> u32 {
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        reg::read_string(
            RegHive::Hklm,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "CurrentBuildNumber",
            false,
        )
        .and_then(|(s, _)| s.trim().parse::<u32>().ok())
        .unwrap_or(0)
    }
    #[cfg(not(windows))]
    {
        0
    }
}

/// Returns `true` for Windows 11 24H2 / 25H2 / 26H2+ builds (`>= 26100`), where writing
/// `DisableSearchBoxSuggestions = 1` conflicts with SearchHost / taskbar search.
pub fn is_win11_24h2_or_newer_build(build: u32) -> bool {
    build >= 26100
}

fn check_bing_search_disable_allowed(build: u32) -> AppResult<()> {
    if is_win11_24h2_or_newer_build(build) {
        return Err(AppError::InvalidInput(format!(
            "安全拦截：Windows 11 24H2/26H2（Build {build}）写入 DisableSearchBoxSuggestions=1 易与任务栏 SearchHost 冲突导致搜索失灵，已禁止写入该策略。请前往 Windows 原生「设置 → 隐私和安全性 → 搜索权限」(ms-settings:search-permissions) 关闭云内容搜索与搜索亮点。"
        )));
    }
    Ok(())
}

/// Returns `true` for `HKCU\Software\Policies\Microsoft\Windows\*` keys that require Admin ACLs on Win11.
pub fn is_admin_policy_privacy_key(key: &str) -> bool {
    matches!(key, "bingSearchEnabled" | "copilotEnabled" | "recallEnabled")
}

/// Validates Windows 11 Active Hours (`0..=23`, `start != end`, wrap-around span `1..=18` hours).
pub fn validate_active_hours(start: u32, end: u32) -> AppResult<()> {
    if start > 23 || end > 23 {
        return Err(AppError::InvalidInput(
            "活跃时间起止小时必须在 0–23 之间".into(),
        ));
    }
    if start == end {
        return Err(AppError::InvalidInput(
            "活跃时间的开始与结束小时不能相同（跨度须在 1–18 小时之间）".into(),
        ));
    }
    let span = (end + 24 - start) % 24;
    if !(1..=18).contains(&span) {
        return Err(AppError::InvalidInput(format!(
            "Windows 11 更新活跃时间跨度限制为 1–18 小时（当前设置跨度为 {span} 小时，请调整起止时段）"
        )));
    }
    Ok(())
}

fn uac_level_from_pair(consent: u32, secure_desktop: u32) -> u8 {
    match (consent, secure_desktop) {
        (0, _) => 0,
        (2, _) => 3,
        (_, 0) => 1,
        _ => 2,
    }
}

fn checked_uac_level(input: &Value) -> AppResult<u8> {
    input["level"]
        .as_u64()
        .filter(|level| *level <= 3)
        .map(|level| level as u8)
        .ok_or_else(|| AppError::InvalidInput("UAC 等级必须在 0–3 之间".into()))
}

pub fn uac_pair_from_level(level: u8) -> (u32, u32) {
    match level {
        0 => (0, 0),
        1 => (5, 0),
        3 => (2, 1),
        _ => (5, 1),
    }
}

fn uac_level_label(level: u8) -> &'static str {
    match level {
        0 => "从不通知（风险高，不推荐）",
        1 => "仅提示不暗屏",
        2 => "默认推荐（应用改系统时暗屏确认）",
        3 => "始终通知（最严格）",
        _ => "默认推荐",
    }
}

fn read_uac_info() -> UacInfo {
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        let consent =
            reg::read_dword(RegHive::Hklm, UAC_KEY, "ConsentPromptBehaviorAdmin", false)
                .unwrap_or(5);
        let sd =
            reg::read_dword(RegHive::Hklm, UAC_KEY, "PromptOnSecureDesktop", false).unwrap_or(1);
        UacInfo {
            level: uac_level_from_pair(consent, sd),
            consent_prompt_admin: consent,
            prompt_on_secure_desktop: sd,
        }
    }
    #[cfg(not(windows))]
    {
        UacInfo {
            level: 2,
            consent_prompt_admin: 5,
            prompt_on_secure_desktop: 1,
        }
    }
}

fn read_wu_info() -> WindowsUpdateInfo {
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        let paused_raw =
            reg::read_string(RegHive::Hklm, WU_UX_KEY, "PauseUpdatesExpiryTime", false)
                .map(|(s, _)| s)
                .filter(|s| !s.trim().is_empty());
        // Only show active future pause expiry dates.
        let paused_until = paused_raw.and_then(|s| {
            chrono::DateTime::parse_from_rfc3339(&s)
                .ok()
                .filter(|dt| dt.with_timezone(&Utc) > Utc::now())
                .map(|dt| {
                    dt.with_timezone(&chrono::Local)
                        .format("%Y-%m-%d %H:%M")
                        .to_string()
                })
        });
        let start = reg::read_dword(RegHive::Hklm, WU_UX_KEY, "ActiveHoursStart", false)
            .unwrap_or(8)
            .min(23);
        let end = reg::read_dword(RegHive::Hklm, WU_UX_KEY, "ActiveHoursEnd", false)
            .unwrap_or(23)
            .min(23);
        let no_reboot = reg::read_dword(
            RegHive::Hklm,
            WU_AU_POLICY_KEY,
            "NoAutoRebootWithLoggedOnUsers",
            false,
        )
        .unwrap_or(0)
            != 0;
        WindowsUpdateInfo {
            paused_until,
            active_hours_start: start,
            active_hours_end: end,
            no_auto_reboot_with_users: no_reboot,
        }
    }
    #[cfg(not(windows))]
    {
        WindowsUpdateInfo {
            paused_until: None,
            active_hours_start: 8,
            active_hours_end: 23,
            no_auto_reboot_with_users: false,
        }
    }
}

fn read_raw_wu_pause_values() -> serde_json::Map<String, Value> {
    let mut map = serde_json::Map::new();
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        for name in WU_PAUSE_VALUE_NAMES {
            let val = reg::read_string(RegHive::Hklm, WU_UX_KEY, name, false)
                .map(|(s, _)| Value::String(s))
                .unwrap_or(Value::Null);
            map.insert(name.to_string(), val);
        }
    }
    map
}

fn read_login_info() -> LoginSecurityInfo {
    let wake_pw = power::get_power_state(KeepAwakeMode::Off)
        .map(|s| s.ac.console_lock_on_wake != 0)
        .unwrap_or(true);
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        let active = reg::read_string(RegHive::Hkcu, DESKTOP_KEY, "ScreenSaveActive", false)
            .map(|(s, _)| s.trim() == "1")
            .unwrap_or(false);
        let timeout = if active {
            reg::read_string(RegHive::Hkcu, DESKTOP_KEY, "ScreenSaveTimeOut", false)
                .and_then(|(s, _)| s.trim().parse::<u32>().ok())
                .unwrap_or(0)
        } else {
            0
        };
        let secure = reg::read_string(RegHive::Hkcu, DESKTOP_KEY, "ScreenSaverIsSecure", false)
            .map(|(s, _)| s.trim() == "1")
            .unwrap_or(true);
        LoginSecurityInfo {
            require_password_on_wake: wake_pw,
            screen_lock_timeout_secs: timeout,
            screen_saver_secure: secure,
        }
    }
    #[cfg(not(windows))]
    {
        LoginSecurityInfo {
            require_password_on_wake: wake_pw,
            screen_lock_timeout_secs: 0,
            screen_saver_secure: true,
        }
    }
}

pub(crate) fn read_defender_info(include_paths: bool) -> DefenderInfo {
    let status = r#"
$res = [pscustomobject]@{ ok = $false; rt = $null; paths = @(); note = '' }
try {
  $st = Get-MpComputerStatus -ErrorAction Stop
  $res.ok = $true
  if ($null -ne $st.RealTimeProtectionEnabled) { $res.rt = [bool]$st.RealTimeProtectionEnabled }
} catch {
  $res.note = '读取实时防护状态受限（可能使用了第三方杀毒软件或需管理员权限）'
}
"#;
    // Only the explicit, read-only request needs potentially sensitive paths.
    let paths = if include_paths {
        r#"
try {
  $pref = Get-MpPreference -ErrorAction Stop
  if ($pref -and $pref.ExclusionPath) {
    $res.paths = @($pref.ExclusionPath | ForEach-Object { [string]$_ })
  }
  $res.ok = $true
} catch {
  if (-not $res.note) { $res.note = 'Windows 11 默认保护排除项列表，需管理员权限查看完整清单' }
}
"#
    } else {
        ""
    };
    let ps = format!("{status}{paths}$res | ConvertTo-Json -Compress -Depth 3");
    if let Ok(out) = run_powershell_utf8(&ps) {
        if let Ok(v) = serde_json::from_str::<Value>(out.stdout.trim()) {
            let paths = match &v["paths"] {
                Value::Array(a) => a
                    .iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .filter(|s| !s.is_empty())
                    .collect(),
                Value::String(s) if !s.is_empty() => vec![s.clone()],
                _ => vec![],
            };
            let note = v["note"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string);
            return DefenderInfo {
                available: v["ok"].as_bool().unwrap_or(false),
                real_time_enabled: v["rt"].as_bool(),
                exclusion_paths: paths,
                note,
            };
        }
    }
    DefenderInfo {
        available: false,
        real_time_enabled: None,
        exclusion_paths: vec![],
        note: Some("暂无法读取 Microsoft Defender 状态".into()),
    }
}

pub fn read_privacy_tweaks() -> PrivacyTweaks {
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        let clip = reg::read_dword(
            RegHive::Hkcu,
            r"Software\Microsoft\Clipboard",
            "EnableClipboardHistory",
            false,
        )
        .unwrap_or(0)
            != 0;
        let ad = reg::read_dword(
            RegHive::Hkcu,
            r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo",
            "Enabled",
            false,
        )
        .unwrap_or(1)
            != 0;
        let start_rec = reg::read_dword(
            RegHive::Hkcu,
            EXPLORER_ADV_KEY,
            "Start_IrisRecommendations",
            false,
        )
        .unwrap_or(1)
            != 0;
        let lock_tips = reg::read_dword(
            RegHive::Hkcu,
            CDM_KEY,
            "RotatingLockScreenOverlayEnabled",
            false,
        )
        .unwrap_or(1)
            != 0;
        let win_tips =
            reg::read_dword(RegHive::Hkcu, CDM_KEY, "SoftLandingEnabled", false).unwrap_or(1) != 0;
        let game_bar = reg::read_dword(
            RegHive::Hkcu,
            r"Software\Microsoft\Windows\CurrentVersion\GameDVR",
            "AppCaptureEnabled",
            false,
        )
        .unwrap_or(1)
            != 0;
        let toast_on = reg::read_dword(
            RegHive::Hkcu,
            r"Software\Microsoft\Windows\CurrentVersion\PushNotifications",
            "ToastEnabled",
            false,
        )
        .unwrap_or(1)
            != 0;
        // Never touch or depend on UCPD-protected `Search\BingSearchEnabled`.
        let disable_bing_pol = reg::read_dword(
            RegHive::Hkcu,
            EXPLORER_POLICY_KEY,
            "DisableSearchBoxSuggestions",
            false,
        )
        .unwrap_or(0);
        let copilot_off = reg::read_dword(
            RegHive::Hkcu,
            COPILOT_POLICY_KEY,
            "TurnOffWindowsCopilot",
            false,
        )
        .unwrap_or(0)
            != 0;
        let recall_off = reg::read_dword(
            RegHive::Hkcu,
            WINDOWS_AI_POLICY_KEY,
            "DisableAIDataAnalysis",
            false,
        )
        .unwrap_or(0)
            != 0;
        let sync_ads = reg::read_dword(
            RegHive::Hkcu,
            EXPLORER_ADV_KEY,
            "ShowSyncProviderNotifications",
            false,
        )
        .unwrap_or(1)
            != 0;
        let settings_ads = reg::read_dword(
            RegHive::Hkcu,
            CDM_KEY,
            "SubscribedContent-338393Enabled",
            false,
        )
        .unwrap_or(1)
            != 0;
        let tailored = reg::read_dword(
            RegHive::Hkcu,
            PRIVACY_KEY,
            "TailoredExperiencesWithDiagnosticDataEnabled",
            false,
        )
        .unwrap_or(1)
            != 0;
        PrivacyTweaks {
            clipboard_history: clip,
            advertising_id: ad,
            start_recommendations: start_rec,
            lock_screen_tips: lock_tips,
            windows_tips: win_tips,
            game_bar_enabled: game_bar,
            quiet_notifications: !toast_on,
            bing_search_enabled: disable_bing_pol == 0,
            copilot_enabled: !copilot_off,
            recall_enabled: !recall_off,
            explorer_sync_ads: sync_ads,
            settings_ads,
            tailored_experiences: tailored,
        }
    }
    #[cfg(not(windows))]
    {
        PrivacyTweaks {
            clipboard_history: false,
            advertising_id: false,
            start_recommendations: false,
            lock_screen_tips: false,
            windows_tips: false,
            game_bar_enabled: true,
            quiet_notifications: false,
            bing_search_enabled: true,
            copilot_enabled: true,
            recall_enabled: true,
            explorer_sync_ads: true,
            settings_ads: true,
            tailored_experiences: true,
        }
    }
}

pub fn read_security_policy_tweaks() -> SecurityPolicyTweaks {
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        let telem = reg::read_dword(RegHive::Hklm, TELEMETRY_POLICY_KEY, "AllowTelemetry", false)
            .map(|v| v == 0)
            .unwrap_or(false);
        let dev_meta = reg::read_dword(
            RegHive::Hklm,
            DEVICE_METADATA_KEY,
            "PreventDeviceMetadataFromNetwork",
            false,
        )
        .unwrap_or(0)
            != 0;
        SecurityPolicyTweaks {
            telemetry_minimal: telem,
            device_metadata_blocked: dev_meta,
        }
    }
    #[cfg(not(windows))]
    {
        SecurityPolicyTweaks {
            telemetry_minimal: false,
            device_metadata_blocked: false,
        }
    }
}

#[cfg(windows)]
fn write_dwords_atomic(hive: RegHive, subkey: &str, writes: &[(&str, Option<u32>)]) -> AppResult<()> {
    use crate::core::win_util::reg;
    let mut prev: Vec<(&str, Option<u32>)> = Vec::with_capacity(writes.len());
    for &(name, _) in writes {
        prev.push((name, reg::read_dword_checked(hive, subkey, name, false)?));
    }
    let mut applied = 0usize;
    for &(name, val_opt) in writes {
        let res = match val_opt {
            Some(v) => reg::write_dword(hive, subkey, name, v, false),
            None => reg::delete_value(hive, subkey, name, false),
        };
        if let Err(e) = res {
            for &(prev_name, prev_val) in prev[..applied].iter().rev() {
                match prev_val {
                    Some(v) => {
                        let _ = reg::write_dword(hive, subkey, prev_name, v, false);
                    }
                    None => {
                        let _ = reg::delete_value(hive, subkey, prev_name, false);
                    }
                }
            }
            return Err(e);
        }
        applied += 1;
    }
    Ok(())
}

#[cfg(windows)]
fn write_strings_atomic(
    hive: RegHive,
    subkey: &str,
    writes: &[(&str, Option<&str>)],
) -> AppResult<()> {
    use crate::core::win_util::reg;
    let mut prev: Vec<(&str, Option<(String, bool)>)> = Vec::with_capacity(writes.len());
    for &(name, _) in writes {
        prev.push((name, reg::read_string_checked(hive, subkey, name, false)?));
    }
    let mut applied = 0usize;
    for &(name, val_opt) in writes {
        let res = match val_opt {
            Some(s) => reg::write_string(hive, subkey, name, s, false, false),
            None => reg::delete_value(hive, subkey, name, false),
        };
        if let Err(e) = res {
            for (prev_name, prev_val) in prev[..applied].iter().rev() {
                match prev_val {
                    Some((s, expand)) => {
                        let _ = reg::write_string(hive, subkey, prev_name, s, *expand, false);
                    }
                    None => {
                        let _ = reg::delete_value(hive, subkey, prev_name, false);
                    }
                }
            }
            return Err(e);
        }
        applied += 1;
    }
    Ok(())
}

fn privacy_tweak_label(key: &str) -> AppResult<&'static str> {
    match key {
        "clipboardHistory" => Ok("剪贴板历史记录 (Win+V)"),
        "advertisingId" => Ok("个性化广告 ID"),
        "startRecommendations" => Ok("开始菜单推荐与提示"),
        "lockScreenTips" => Ok("锁屏界面趣闻与提示"),
        "windowsTips" => Ok("Windows 使用技巧与弹窗建议"),
        "gameBarEnabled" => Ok("Xbox Game Bar 后台录制"),
        "quietNotifications" => Ok("系统横幅通知静音（勿扰）"),
        "bingSearchEnabled" => Ok("开始菜单 Bing 网页搜索策略"),
        "copilotEnabled" => Ok("Windows Copilot 侧边栏策略"),
        "recallEnabled" => Ok("Windows Recall AI 屏幕快照策略"),
        "explorerSyncAds" => Ok("资源管理器 OneDrive 推广横幅"),
        "settingsAds" => Ok("Windows 设置页推荐与广告"),
        "tailoredExperiences" => Ok("基于诊断数据的个性化推荐"),
        _ => Err(AppError::InvalidInput(format!("不支持的隐私开关: {key}"))),
    }
}

fn snapshot_cdm_prev_values(key: &str) -> Option<Value> {
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        let names: &[&str] = match key {
            "lockScreenTips" => &LOCK_SCREEN_TIP_KEYS,
            "windowsTips" => &WINDOWS_TIP_KEYS,
            "settingsAds" => &SETTINGS_AD_KEYS,
            _ => return None,
        };
        let mut map = serde_json::Map::new();
        for &n in names {
            let v = reg::read_dword(RegHive::Hkcu, CDM_KEY, n, false)
                .map(Value::from)
                .unwrap_or(Value::Null);
            map.insert(n.to_string(), v);
        }
        Some(Value::Object(map))
    }
    #[cfg(not(windows))]
    {
        let _ = key;
        None
    }
}

fn write_privacy_tweak(key: &str, enabled: bool) -> AppResult<&'static str> {
    if is_admin_policy_privacy_key(key) {
        return Err(AppError::ElevationRequired(format!(
            "{key} 属于受保护的组策略注册表键，必须通过提权通道修改"
        )));
    }
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        let v = if enabled { 1 } else { 0 };
        let label = privacy_tweak_label(key)?;
        match key {
            "clipboardHistory" => {
                reg::write_dword(
                    RegHive::Hkcu,
                    r"Software\Microsoft\Clipboard",
                    "EnableClipboardHistory",
                    v,
                    false,
                )?;
            }
            "advertisingId" => {
                reg::write_dword(
                    RegHive::Hkcu,
                    r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo",
                    "Enabled",
                    v,
                    false,
                )?;
            }
            "startRecommendations" => {
                reg::write_dword(
                    RegHive::Hkcu,
                    EXPLORER_ADV_KEY,
                    "Start_IrisRecommendations",
                    v,
                    false,
                )?;
            }
            "lockScreenTips" => {
                let writes = [
                    (LOCK_SCREEN_TIP_KEYS[0], Some(v)),
                    (LOCK_SCREEN_TIP_KEYS[1], Some(v)),
                ];
                write_dwords_atomic(RegHive::Hkcu, CDM_KEY, &writes)?;
            }
            "windowsTips" => {
                let writes = [
                    (WINDOWS_TIP_KEYS[0], Some(v)),
                    (WINDOWS_TIP_KEYS[1], Some(v)),
                ];
                write_dwords_atomic(RegHive::Hkcu, CDM_KEY, &writes)?;
            }
            "gameBarEnabled" => {
                reg::write_dword(
                    RegHive::Hkcu,
                    r"Software\Microsoft\Windows\CurrentVersion\GameDVR",
                    "AppCaptureEnabled",
                    v,
                    false,
                )?;
            }
            "quietNotifications" => {
                reg::write_dword(
                    RegHive::Hkcu,
                    r"Software\Microsoft\Windows\CurrentVersion\PushNotifications",
                    "ToastEnabled",
                    if enabled { 0 } else { 1 },
                    false,
                )?;
            }
            "explorerSyncAds" => {
                reg::write_dword(
                    RegHive::Hkcu,
                    EXPLORER_ADV_KEY,
                    "ShowSyncProviderNotifications",
                    v,
                    false,
                )?;
            }
            "settingsAds" => {
                let writes = [
                    (SETTINGS_AD_KEYS[0], Some(v)),
                    (SETTINGS_AD_KEYS[1], Some(v)),
                    (SETTINGS_AD_KEYS[2], Some(v)),
                ];
                write_dwords_atomic(RegHive::Hkcu, CDM_KEY, &writes)?;
            }
            "tailoredExperiences" => {
                reg::write_dword(
                    RegHive::Hkcu,
                    PRIVACY_KEY,
                    "TailoredExperiencesWithDiagnosticDataEnabled",
                    v,
                    false,
                )?;
            }
            _ => return Err(AppError::InvalidInput(format!("不支持的隐私开关: {key}"))),
        }
        Ok(label)
    }
    #[cfg(not(windows))]
    {
        let _ = (key, enabled);
        Err(AppError::System("仅支持 Windows".into()))
    }
}

fn restore_cdm_tweak_from_snapshot(key: &str, prev_values: &serde_json::Map<String, Value>) -> AppResult<&'static str> {
    let label = privacy_tweak_label(key)?;
    #[cfg(windows)]
    {
        let allowed: &[&str] = match key {
            "lockScreenTips" => &LOCK_SCREEN_TIP_KEYS,
            "windowsTips" => &WINDOWS_TIP_KEYS,
            "settingsAds" => &SETTINGS_AD_KEYS,
            _ => return Err(AppError::InvalidInput(format!("非多键 CDM 项: {key}"))),
        };
        let mut writes: Vec<(&str, Option<u32>)> = Vec::with_capacity(allowed.len());
        for &name in allowed {
            let val = prev_values
                .get(name)
                .and_then(Value::as_u64)
                .map(|n| n as u32);
            writes.push((name, val));
        }
        write_dwords_atomic(RegHive::Hkcu, CDM_KEY, &writes)?;
        Ok(label)
    }
    #[cfg(not(windows))]
    {
        let _ = (label, prev_values);
        Err(AppError::System("仅支持 Windows".into()))
    }
}

pub fn get_security_snapshot() -> AppResult<SecuritySnapshot> {
    Ok(SecuritySnapshot {
        login: read_login_info(),
        uac: read_uac_info(),
        windows_update: read_wu_info(),
        defender: read_defender_info(false),
        privacy: read_privacy_tweaks(),
        policy_tweaks: read_security_policy_tweaks(),
    })
}

#[cfg(windows)]
fn apply_hkcu_policy_value(
    user_sid: Option<&str>,
    subkey: &str,
    value_name: &str,
    write_one: bool,
) -> AppResult<()> {
    use crate::core::win_util::reg;
    let worker_sid = current_user_sid_string();
    let use_hkuser = user_sid
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter(|sid| worker_sid.as_deref() != Some(*sid));

    match (use_hkuser, write_one) {
        (Some(sid), true) => reg::write_dword_hkuser(sid, subkey, value_name, 1),
        (Some(sid), false) => reg::delete_value_hkuser(sid, subkey, value_name),
        (None, true) => reg::write_dword(RegHive::Hkcu, subkey, value_name, 1, false),
        (None, false) => reg::delete_value(RegHive::Hkcu, subkey, value_name, false),
    }
}

#[cfg(windows)]
fn notify_screen_saver_params(timeout: u32, active: bool, secure: bool) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_SETSCREENSAVEACTIVE,
        SPI_SETSCREENSAVESECURE, SPI_SETSCREENSAVETIMEOUT,
    };
    let flags = SPIF_UPDATEINIFILE | SPIF_SENDCHANGE;
    unsafe {
        let _ = SystemParametersInfoW(SPI_SETSCREENSAVETIMEOUT, timeout, None, flags);
        let _ = SystemParametersInfoW(
            SPI_SETSCREENSAVESECURE,
            if secure { 1 } else { 0 },
            None,
            flags,
        );
        let _ = SystemParametersInfoW(
            SPI_SETSCREENSAVEACTIVE,
            if active { 1 } else { 0 },
            None,
            flags,
        );
    }
}

/// Direct elevated policy writer strictly validated inside `elevation/mod.rs`.
pub fn set_security_policy_direct(key: &str, value: &Value) -> AppResult<Value> {
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        match key {
            "uac_level" => {
                let (consent, sd, level) = match (
                    value.get("consent").and_then(Value::as_u64),
                    value.get("secureDesktop").and_then(Value::as_u64),
                ) {
                    (Some(c), Some(s)) => {
                        if c > 5 || s > 1 {
                            return Err(AppError::InvalidInput(
                                "UAC 原始策略值超出允许范围 (consent 0–5, secureDesktop 0–1)".into(),
                            ));
                        }
                        let c = c as u32;
                        let s = s as u32;
                        (c, s, uac_level_from_pair(c, s))
                    }
                    _ => {
                        let lvl = checked_uac_level(value)?;
                        let (c, s) = uac_pair_from_level(lvl);
                        (c, s, lvl)
                    }
                };
                write_dwords_atomic(
                    RegHive::Hklm,
                    UAC_KEY,
                    &[
                        ("ConsentPromptBehaviorAdmin", Some(consent)),
                        ("PromptOnSecureDesktop", Some(sd)),
                    ],
                )?;
                Ok(json!({ "level": level, "consent": consent, "secureDesktop": sd }))
            }
            "wu_pause_days" => {
                let days = value["days"].as_u64().unwrap_or(0).min(35) as i64;
                if days == 0 {
                    let deletes: Vec<(&str, Option<&str>)> =
                        WU_PAUSE_VALUE_NAMES.iter().map(|&n| (n, None)).collect();
                    write_strings_atomic(RegHive::Hklm, WU_UX_KEY, &deletes)?;
                    Ok(json!({ "pausedUntil": null }))
                } else {
                    let now = Utc::now();
                    let until = now + Duration::days(days);
                    let start_s = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
                    let end_s = until.format("%Y-%m-%dT%H:%M:%SZ").to_string();
                    let writes = [
                        ("PauseUpdatesStartTime", Some(start_s.as_str())),
                        ("PauseUpdatesExpiryTime", Some(end_s.as_str())),
                        ("PauseFeatureUpdatesStartTime", Some(start_s.as_str())),
                        ("PauseFeatureUpdatesEndTime", Some(end_s.as_str())),
                        ("PauseQualityUpdatesStartTime", Some(start_s.as_str())),
                        ("PauseQualityUpdatesEndTime", Some(end_s.as_str())),
                    ];
                    write_strings_atomic(RegHive::Hklm, WU_UX_KEY, &writes)?;
                    Ok(json!({ "pausedUntil": end_s, "days": days }))
                }
            }
            "wu_pause_restore" => {
                let raw_obj = value["rawValues"]
                    .as_object()
                    .ok_or_else(|| AppError::InvalidInput("缺少 rawValues 快照".into()))?;
                let mut owned_vals: Vec<(&str, Option<String>)> =
                    Vec::with_capacity(WU_PAUSE_VALUE_NAMES.len());
                for &name in &WU_PAUSE_VALUE_NAMES {
                    let val_opt = match raw_obj.get(name) {
                        Some(Value::String(s)) if !s.trim().is_empty() => {
                            if s.len() > 64 || s.chars().any(char::is_control) {
                                return Err(AppError::InvalidInput(format!(
                                    "非法的暂停时间戳值: {name}"
                                )));
                            }
                            Some(s.clone())
                        }
                        _ => None,
                    };
                    owned_vals.push((name, val_opt));
                }
                let borrowed: Vec<(&str, Option<&str>)> = owned_vals
                    .iter()
                    .map(|(n, v)| (*n, v.as_deref()))
                    .collect();
                write_strings_atomic(RegHive::Hklm, WU_UX_KEY, &borrowed)?;
                Ok(json!({ "restored": true }))
            }
            "wu_policy" => {
                let start = value["activeHoursStart"]
                    .as_u64()
                    .ok_or_else(|| AppError::InvalidInput("缺少 activeHoursStart".into()))?
                    as u32;
                let end = value["activeHoursEnd"]
                    .as_u64()
                    .ok_or_else(|| AppError::InvalidInput("缺少 activeHoursEnd".into()))?
                    as u32;
                let skip_span = value["isRollback"].as_bool().unwrap_or(false);
                if skip_span {
                    if start > 23 || end > 23 {
                        return Err(AppError::InvalidInput("活跃时间起止小时必须在 0–23 之间".into()));
                    }
                } else {
                    validate_active_hours(start, end)?;
                }
                let no_reboot = value["noAutoRebootWithUsers"].as_bool().unwrap_or(false);
                let is_ah_enabled: Option<u32> = match value.get("isActiveHoursEnabled") {
                    Some(Value::Null) => None,
                    Some(Value::Number(n)) => Some(n.as_u64().unwrap_or(1).min(1) as u32),
                    _ => Some(1),
                };

                // Pre-read UX + AU values so mid-way errors never leave partial state.
                let prev_ux_start =
                    reg::read_dword_checked(RegHive::Hklm, WU_UX_KEY, "ActiveHoursStart", false)?;
                let prev_ux_end =
                    reg::read_dword_checked(RegHive::Hklm, WU_UX_KEY, "ActiveHoursEnd", false)?;
                let prev_ux_en = reg::read_dword_checked(
                    RegHive::Hklm,
                    WU_UX_KEY,
                    "IsActiveHoursEnabled",
                    false,
                )?;

                write_dwords_atomic(
                    RegHive::Hklm,
                    WU_UX_KEY,
                    &[
                        ("ActiveHoursStart", Some(start)),
                        ("ActiveHoursEnd", Some(end)),
                        ("IsActiveHoursEnabled", is_ah_enabled),
                    ],
                )?;

                // Delete `NoAutoRebootWithLoggedOnUsers` when unchecked (or when rolling back to absent)
                // so Windows Update never displays a permanent "managed by your organization" banner.
                let au_target: Option<u32> = if skip_span && value.get("noAutoRebootRaw").is_some()
                {
                    value["noAutoRebootRaw"].as_u64().map(|n| n as u32)
                } else if no_reboot {
                    Some(1)
                } else {
                    None
                };
                let au_res = match au_target {
                    Some(v) => reg::write_dword(
                        RegHive::Hklm,
                        WU_AU_POLICY_KEY,
                        "NoAutoRebootWithLoggedOnUsers",
                        v,
                        false,
                    ),
                    None => reg::delete_value(
                        RegHive::Hklm,
                        WU_AU_POLICY_KEY,
                        "NoAutoRebootWithLoggedOnUsers",
                        false,
                    ),
                };
                if let Err(e) = au_res {
                    let _ = write_dwords_atomic(
                        RegHive::Hklm,
                        WU_UX_KEY,
                        &[
                            ("ActiveHoursStart", prev_ux_start),
                            ("ActiveHoursEnd", prev_ux_end),
                            ("IsActiveHoursEnabled", prev_ux_en),
                        ],
                    );
                    return Err(e);
                }
                Ok(json!({
                    "activeHoursStart": start,
                    "activeHoursEnd": end,
                    "noAutoRebootWithUsers": no_reboot
                }))
            }
            "hkcu_policy_tweak" => {
                let tweak_key = value["tweakKey"]
                    .as_str()
                    .ok_or_else(|| AppError::InvalidInput("缺少 tweakKey".into()))?;
                let enabled = value["enabled"]
                    .as_bool()
                    .ok_or_else(|| AppError::InvalidInput("缺少 enabled".into()))?;
                let user_sid = value.get("userSid").and_then(Value::as_str);

                let (subkey, val_name) = match tweak_key {
                    "bingSearchEnabled" => {
                        if !enabled {
                            check_bing_search_disable_allowed(current_windows_build_number())?;
                        }
                        (EXPLORER_POLICY_KEY, "DisableSearchBoxSuggestions")
                    }
                    "copilotEnabled" => (COPILOT_POLICY_KEY, "TurnOffWindowsCopilot"),
                    "recallEnabled" => (WINDOWS_AI_POLICY_KEY, "DisableAIDataAnalysis"),
                    _ => {
                        return Err(AppError::InvalidInput(format!(
                            "不允许的用户策略键: {tweak_key}"
                        )));
                    }
                };

                // On enable/restore, ALWAYS delete the policy value rather than writing 0.
                apply_hkcu_policy_value(user_sid, subkey, val_name, !enabled)?;
                Ok(json!({ "tweakKey": tweak_key, "enabled": enabled }))
            }
            "telemetry_minimal" => {
                if let Some(raw_val) = value.get("restoreRaw") {
                    match raw_val {
                        Value::Number(n) => {
                            let v = n.as_u64().ok_or_else(|| {
                                AppError::InvalidInput("非法的 AllowTelemetry 数值".into())
                            })?;
                            if v > 3 {
                                return Err(AppError::InvalidInput(
                                    "AllowTelemetry 数值仅支持 0–3".into(),
                                ));
                            }
                            reg::write_dword(
                                RegHive::Hklm,
                                TELEMETRY_POLICY_KEY,
                                "AllowTelemetry",
                                v as u32,
                                false,
                            )?;
                            Ok(json!({ "telemetryMinimal": v == 0, "allowTelemetry": v }))
                        }
                        Value::Null => {
                            reg::delete_value(
                                RegHive::Hklm,
                                TELEMETRY_POLICY_KEY,
                                "AllowTelemetry",
                                false,
                            )?;
                            Ok(json!({ "telemetryMinimal": false, "allowTelemetry": null }))
                        }
                        _ => Err(AppError::InvalidInput(
                            "restoreRaw 必须为数字或 null".into(),
                        )),
                    }
                } else {
                    let enabled = value["enabled"].as_bool().unwrap_or(false);
                    if enabled {
                        reg::write_dword(
                            RegHive::Hklm,
                            TELEMETRY_POLICY_KEY,
                            "AllowTelemetry",
                            0,
                            false,
                        )?;
                    } else {
                        reg::delete_value(
                            RegHive::Hklm,
                            TELEMETRY_POLICY_KEY,
                            "AllowTelemetry",
                            false,
                        )?;
                    }
                    Ok(json!({ "telemetryMinimal": enabled }))
                }
            }
            "device_metadata_blocked" => {
                if let Some(raw_val) = value.get("restoreRaw") {
                    match raw_val {
                        Value::Number(n) => {
                            let v = n.as_u64().unwrap_or(0).min(1) as u32;
                            reg::write_dword(
                                RegHive::Hklm,
                                DEVICE_METADATA_KEY,
                                "PreventDeviceMetadataFromNetwork",
                                v,
                                false,
                            )?;
                            Ok(json!({ "deviceMetadataBlocked": v != 0 }))
                        }
                        Value::Null => {
                            reg::delete_value(
                                RegHive::Hklm,
                                DEVICE_METADATA_KEY,
                                "PreventDeviceMetadataFromNetwork",
                                false,
                            )?;
                            Ok(json!({ "deviceMetadataBlocked": false }))
                        }
                        _ => Err(AppError::InvalidInput(
                            "restoreRaw 必须为数字或 null".into(),
                        )),
                    }
                } else {
                    let enabled = value["enabled"].as_bool().unwrap_or(false);
                    reg::write_dword(
                        RegHive::Hklm,
                        DEVICE_METADATA_KEY,
                        "PreventDeviceMetadataFromNetwork",
                        if enabled { 1 } else { 0 },
                        false,
                    )?;
                    Ok(json!({ "deviceMetadataBlocked": enabled }))
                }
            }
            _ => Err(AppError::InvalidInput(format!(
                "不允许的安全策略键: {key}"
            ))),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (key, value);
        Err(AppError::System("仅支持 Windows".into()))
    }
}

// ==================== Action Handlers ====================

pub struct SecurityUacSetAction;
impl ActionHandler for SecurityUacSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "security.uac.set".into(),
            module: "security".into(),
            title: "调整 UAC 管理员确认弹窗等级".into(),
            description: "设置 Windows 用户账户控制 (UAC) 通知严格程度（支持一键回滚）".into(),
            risk: RiskLevel::High,
            requires_elevation: true,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(serde_json::to_value(read_uac_info())?)
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let level = checked_uac_level(input)?;
        let cur = read_uac_info();
        let (target_c, target_s) = uac_pair_from_level(level);
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!(
                "UAC 等级：{} → {}",
                uac_level_label(cur.level),
                uac_level_label(level)
            ),
            risk: RiskLevel::High,
            requires_elevation: true,
            changed: cur.consent_prompt_admin != target_c
                || cur.prompt_on_secure_desktop != target_s,
            before: json!({
                "level": cur.level,
                "consent": cur.consent_prompt_admin,
                "secureDesktop": cur.prompt_on_secure_desktop,
            }),
            after: json!({
                "level": level,
                "consent": target_c,
                "secureDesktop": target_s,
            }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let level = checked_uac_level(input)?;
        let res = ctx.elevated.execute(ElevatedCommand::SetSecurityPolicy {
            key: "uac_level".into(),
            value: json!({ "level": level }),
        })?;
        Ok((
            format!("已将管理员确认等级调整为「{}」", uac_level_label(level)),
            res,
            true,
        ))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let prev = checked_uac_level(snap)?;
        let payload = match (
            snap.get("consent").and_then(Value::as_u64),
            snap.get("secureDesktop").and_then(Value::as_u64),
        ) {
            (Some(c), Some(s)) => json!({ "level": prev, "consent": c, "secureDesktop": s }),
            _ => json!({ "level": prev }),
        };
        let res = ctx.elevated.execute(ElevatedCommand::SetSecurityPolicy {
            key: "uac_level".into(),
            value: payload,
        })?;
        Ok((
            format!("已还原 UAC 等级为「{}」", uac_level_label(prev)),
            res,
            true,
        ))
    }
}

pub struct SecurityUpdatePauseAction;
impl ActionHandler for SecurityUpdatePauseAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "security.update.pause".into(),
            module: "security".into(),
            title: "暂停 / 恢复 Windows 更新".into(),
            description: "安全暂停系统自动更新 7 / 14 / 35 天，或随时恢复更新".into(),
            risk: RiskLevel::High,
            requires_elevation: true,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(serde_json::to_value(read_wu_info())?)
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let days = input["days"].as_u64().unwrap_or(0).min(35);
        let cur = read_wu_info();
        let raw_values = read_raw_wu_pause_values();
        let has_any_raw = raw_values.values().any(|v| !v.is_null());
        let changed = if days == 0 {
            cur.paused_until.is_some() || has_any_raw
        } else {
            true
        };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: if days == 0 {
                "恢复 Windows 自动更新".into()
            } else {
                format!("暂停 Windows 更新 {days} 天")
            },
            risk: RiskLevel::High,
            requires_elevation: true,
            changed,
            before: json!({
                "wasPaused": cur.paused_until.is_some(),
                "pausedUntil": cur.paused_until,
                "rawValues": raw_values,
            }),
            after: json!({ "days": days }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let days = input["days"].as_u64().unwrap_or(0).min(35);
        let res = ctx.elevated.execute(ElevatedCommand::SetSecurityPolicy {
            key: "wu_pause_days".into(),
            value: json!({ "days": days }),
        })?;
        let msg = if days == 0 {
            "已恢复 Windows 自动更新".into()
        } else {
            format!("已暂停 Windows 更新 {days} 天")
        };
        Ok((msg, res, true))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        if let Some(raw_values) = snap.get("rawValues").filter(|v| v.is_object()) {
            ctx.elevated.execute(ElevatedCommand::SetSecurityPolicy {
                key: "wu_pause_restore".into(),
                value: json!({ "rawValues": raw_values }),
            })?;
            Ok((
                "已精确还原变更前的 Windows 更新暂停状态".into(),
                serde_json::to_value(read_wu_info())?,
                true,
            ))
        } else {
            ctx.elevated.execute(ElevatedCommand::SetSecurityPolicy {
                key: "wu_pause_days".into(),
                value: json!({ "days": 0 }),
            })?;
            Ok(("已恢复 Windows 更新状态".into(), json!({ "days": 0 }), true))
        }
    }
}

pub struct SecurityUpdatePolicyAction;
impl ActionHandler for SecurityUpdatePolicyAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "security.update.policy".into(),
            module: "security".into(),
            title: "保存更新活跃时间与防重启策略".into(),
            description: "设置日常使用时段，禁止更新后在已登录时擅自自动重启电脑".into(),
            risk: RiskLevel::High,
            requires_elevation: true,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(serde_json::to_value(read_wu_info())?)
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let cur = read_wu_info();
        let start = input["activeHoursStart"]
            .as_u64()
            .unwrap_or(cur.active_hours_start as u64) as u32;
        let end = input["activeHoursEnd"]
            .as_u64()
            .unwrap_or(cur.active_hours_end as u64) as u32;
        validate_active_hours(start, end)?;
        let no_reboot = input["noAutoRebootWithUsers"]
            .as_bool()
            .unwrap_or(cur.no_auto_reboot_with_users);

        #[cfg(windows)]
        let (prev_ah_enabled, prev_no_reboot_raw) = {
            use crate::core::win_util::reg;
            (
                reg::read_dword(RegHive::Hklm, WU_UX_KEY, "IsActiveHoursEnabled", false),
                reg::read_dword(
                    RegHive::Hklm,
                    WU_AU_POLICY_KEY,
                    "NoAutoRebootWithLoggedOnUsers",
                    false,
                ),
            )
        };
        #[cfg(not(windows))]
        let (prev_ah_enabled, prev_no_reboot_raw): (Option<u32>, Option<u32>) = (None, None);

        let changed = start != cur.active_hours_start
            || end != cur.active_hours_end
            || no_reboot != cur.no_auto_reboot_with_users
            || (!no_reboot && prev_no_reboot_raw.is_some());

        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!(
                "活跃时间 {start:02}:00–{end:02}:00，防自动重启：{}",
                if no_reboot { "开启" } else { "关闭（移除组策略值）" }
            ),
            risk: RiskLevel::High,
            requires_elevation: true,
            changed,
            before: json!({
                "activeHoursStart": cur.active_hours_start,
                "activeHoursEnd": cur.active_hours_end,
                "noAutoRebootWithUsers": cur.no_auto_reboot_with_users,
                "isActiveHoursEnabled": prev_ah_enabled,
                "noAutoRebootRaw": prev_no_reboot_raw,
            }),
            after: json!({
                "activeHoursStart": start,
                "activeHoursEnd": end,
                "noAutoRebootWithUsers": no_reboot,
            }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let cur = read_wu_info();
        let start = input["activeHoursStart"]
            .as_u64()
            .unwrap_or(cur.active_hours_start as u64) as u32;
        let end = input["activeHoursEnd"]
            .as_u64()
            .unwrap_or(cur.active_hours_end as u64) as u32;
        validate_active_hours(start, end)?;
        let no_reboot = input["noAutoRebootWithUsers"]
            .as_bool()
            .unwrap_or(cur.no_auto_reboot_with_users);
        let payload = json!({
            "activeHoursStart": start,
            "activeHoursEnd": end,
            "noAutoRebootWithUsers": no_reboot,
        });
        ctx.elevated.execute(ElevatedCommand::SetSecurityPolicy {
            key: "wu_policy".into(),
            value: payload.clone(),
        })?;
        Ok(("已保存 Windows 更新时段与防自动重启策略".into(), payload, true))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let mut payload = snap.clone();
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("isRollback".into(), Value::Bool(true));
        }
        ctx.elevated.execute(ElevatedCommand::SetSecurityPolicy {
            key: "wu_policy".into(),
            value: payload,
        })?;
        Ok(("已还原 Windows 更新策略".into(), snap.clone(), true))
    }
}

pub struct SecurityPrivacySetAction;
impl ActionHandler for SecurityPrivacySetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "security.privacy.set".into(),
            module: "security".into(),
            title: "调整隐私与通知勿扰开关".into(),
            description:
                "开关剪贴板历史、广告 ID、开始菜单/锁屏推荐、提示弹窗、Game Bar、通知静音及用户组策略（策略项自动提权）"
                    .into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(serde_json::to_value(read_privacy_tweaks())?)
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let key = input["key"]
            .as_str()
            .ok_or_else(|| AppError::InvalidInput("缺少 key".into()))?;
        let enabled = input["enabled"]
            .as_bool()
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled".into()))?;
        let label = privacy_tweak_label(key)?;

        if key == "bingSearchEnabled" && !enabled {
            check_bing_search_disable_allowed(current_windows_build_number())?;
        }

        let cur = read_privacy_tweaks();
        let prev = match key {
            "clipboardHistory" => cur.clipboard_history,
            "advertisingId" => cur.advertising_id,
            "startRecommendations" => cur.start_recommendations,
            "lockScreenTips" => cur.lock_screen_tips,
            "windowsTips" => cur.windows_tips,
            "gameBarEnabled" => cur.game_bar_enabled,
            "quietNotifications" => cur.quiet_notifications,
            "bingSearchEnabled" => cur.bing_search_enabled,
            "copilotEnabled" => cur.copilot_enabled,
            "recallEnabled" => cur.recall_enabled,
            "explorerSyncAds" => cur.explorer_sync_ads,
            "settingsAds" => cur.settings_ads,
            "tailoredExperiences" => cur.tailored_experiences,
            _ => return Err(AppError::InvalidInput(format!("不支持的隐私项: {key}"))),
        };
        let needs_elev = is_admin_policy_privacy_key(key);
        let mut before = json!({ "key": key, "enabled": prev });
        if let Some(prev_vals) = snapshot_cdm_prev_values(key) {
            if let Some(obj) = before.as_object_mut() {
                obj.insert("prevValues".into(), prev_vals);
            }
        }
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("{}「{label}」", if enabled { "开启" } else { "关闭" }),
            risk: if needs_elev {
                RiskLevel::Elevated
            } else {
                RiskLevel::Safe
            },
            requires_elevation: needs_elev,
            changed: prev != enabled,
            before,
            after: json!({ "key": key, "enabled": enabled }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let key = input["key"]
            .as_str()
            .ok_or_else(|| AppError::InvalidInput("缺少 key".into()))?;
        let enabled = input["enabled"]
            .as_bool()
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled".into()))?;
        let label = privacy_tweak_label(key)?;

        if is_admin_policy_privacy_key(key) {
            if key == "bingSearchEnabled" && !enabled {
                check_bing_search_disable_allowed(current_windows_build_number())?;
            }
            ctx.elevated.execute(ElevatedCommand::SetSecurityPolicy {
                key: "hkcu_policy_tweak".into(),
                value: json!({
                    "tweakKey": key,
                    "enabled": enabled,
                    "userSid": current_user_sid_string(),
                }),
            })?;
            let msg = if key == "bingSearchEnabled" && enabled {
                "已移除残留的搜索禁用策略（DisableSearchBoxSuggestions）".into()
            } else {
                format!("已{}「{label}」", if enabled { "恢复" } else { "关闭" })
            };
            return Ok((msg, json!({ "key": key, "enabled": enabled }), true));
        }

        let label = write_privacy_tweak(key, enabled)?;
        Ok((
            format!("已{}「{label}」", if enabled { "开启" } else { "关闭" }),
            json!({ "key": key, "enabled": enabled }),
            false,
        ))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let key = snap["key"]
            .as_str()
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 key".into()))?;
        let prev = snap["enabled"]
            .as_bool()
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 enabled".into()))?;
        let label = privacy_tweak_label(key)?;

        if is_admin_policy_privacy_key(key) {
            if key == "bingSearchEnabled" && !prev {
                check_bing_search_disable_allowed(current_windows_build_number())?;
            }
            ctx.elevated.execute(ElevatedCommand::SetSecurityPolicy {
                key: "hkcu_policy_tweak".into(),
                value: json!({
                    "tweakKey": key,
                    "enabled": prev,
                    "userSid": current_user_sid_string(),
                }),
            })?;
            return Ok((
                format!("已还原「{label}」"),
                json!({ "key": key, "enabled": prev }),
                true,
            ));
        }

        if let Some(prev_vals) = snap.get("prevValues").and_then(Value::as_object) {
            let label = restore_cdm_tweak_from_snapshot(key, prev_vals)?;
            return Ok((
                format!("已还原「{label}」"),
                json!({ "key": key, "enabled": prev }),
                false,
            ));
        }

        let label = write_privacy_tweak(key, prev)?;
        Ok((
            format!("已还原「{label}」"),
            json!({ "key": key, "enabled": prev }),
            false,
        ))
    }
}

pub struct SecurityPolicyTweakAction;
impl ActionHandler for SecurityPolicyTweakAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "security.policy_tweak.set".into(),
            module: "security".into(),
            title: "调整系统级遥测与设备安装策略".into(),
            description:
                "最小化 Windows 诊断遥测上报或禁止接入硬件时自动下载厂商推广应用（支持一键回滚）"
                    .into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(serde_json::to_value(read_security_policy_tweaks())?)
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let key = input["key"]
            .as_str()
            .ok_or_else(|| AppError::InvalidInput("缺少 key".into()))?;
        let enabled = input["enabled"]
            .as_bool()
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled".into()))?;
        let cur = read_security_policy_tweaks();
        let (prev, label, prev_raw) = match key {
            "telemetryMinimal" => {
                #[cfg(windows)]
                let raw = crate::core::win_util::reg::read_dword(
                    RegHive::Hklm,
                    TELEMETRY_POLICY_KEY,
                    "AllowTelemetry",
                    false,
                );
                #[cfg(not(windows))]
                let raw: Option<u32> = None;
                (cur.telemetry_minimal, "将诊断数据遥测降至最低", raw)
            }
            "deviceMetadataBlocked" => {
                #[cfg(windows)]
                let raw = crate::core::win_util::reg::read_dword(
                    RegHive::Hklm,
                    DEVICE_METADATA_KEY,
                    "PreventDeviceMetadataFromNetwork",
                    false,
                );
                #[cfg(not(windows))]
                let raw: Option<u32> = None;
                (
                    cur.device_metadata_blocked,
                    "禁止插硬件时自动安装厂商应用",
                    raw,
                )
            }
            _ => return Err(AppError::InvalidInput(format!("不支持的策略项: {key}"))),
        };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("{}「{label}」", if enabled { "开启" } else { "关闭" }),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            changed: prev != enabled,
            before: json!({ "key": key, "enabled": prev, "prevRaw": prev_raw }),
            after: json!({ "key": key, "enabled": enabled }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let key = input["key"]
            .as_str()
            .ok_or_else(|| AppError::InvalidInput("缺少 key".into()))?;
        let enabled = input["enabled"]
            .as_bool()
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled".into()))?;
        let (policy_key, label) = match key {
            "telemetryMinimal" => ("telemetry_minimal", "将诊断数据遥测降至最低"),
            "deviceMetadataBlocked" => ("device_metadata_blocked", "禁止插硬件时自动安装厂商应用"),
            _ => return Err(AppError::InvalidInput(format!("不支持的策略项: {key}"))),
        };
        ctx.elevated.execute(ElevatedCommand::SetSecurityPolicy {
            key: policy_key.into(),
            value: json!({ "enabled": enabled }),
        })?;
        Ok((
            format!("已{}「{label}」", if enabled { "开启" } else { "关闭" }),
            json!({ "key": key, "enabled": enabled }),
            true,
        ))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let key = snap["key"]
            .as_str()
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 key".into()))?;
        let prev = snap["enabled"].as_bool().unwrap_or(false);
        let policy_key = match key {
            "telemetryMinimal" => "telemetry_minimal",
            "deviceMetadataBlocked" => "device_metadata_blocked",
            _ => return Err(AppError::InvalidInput(format!("不支持的策略项: {key}"))),
        };
        let payload = if let Some(prev_raw) = snap.get("prevRaw") {
            json!({ "restoreRaw": prev_raw })
        } else {
            json!({ "enabled": prev })
        };
        ctx.elevated.execute(ElevatedCommand::SetSecurityPolicy {
            key: policy_key.into(),
            value: payload,
        })?;
        Ok((
            format!("已还原策略项 {key}"),
            json!({ "key": key, "enabled": prev }),
            true,
        ))
    }
}

pub struct SecurityScreenLockSetAction;
impl ActionHandler for SecurityScreenLockSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "security.screen_lock.set".into(),
            module: "security".into(),
            title: "设置离开自动锁屏超时".into(),
            description: "调整空闲后自动锁屏等待时间及唤醒保护设置".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(serde_json::to_value(read_login_info())?)
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let cur = read_login_info();
        let timeout = input["timeoutSecs"]
            .as_u64()
            .unwrap_or(cur.screen_lock_timeout_secs as u64)
            .min(86400) as u32;
        let secure = input["secure"].as_bool().unwrap_or(cur.screen_saver_secure);
        let target_active = timeout > 0;

        #[cfg(windows)]
        let (raw_timeout, raw_secure, raw_active, raw_exe) = {
            use crate::core::win_util::reg;
            (
                reg::read_string(RegHive::Hkcu, DESKTOP_KEY, "ScreenSaveTimeOut", false)
                    .map(|(s, _)| s),
                reg::read_string(RegHive::Hkcu, DESKTOP_KEY, "ScreenSaverIsSecure", false)
                    .map(|(s, _)| s),
                reg::read_string(RegHive::Hkcu, DESKTOP_KEY, "ScreenSaveActive", false)
                    .map(|(s, _)| s),
                reg::read_string(RegHive::Hkcu, DESKTOP_KEY, "SCRNSAVE.EXE", false)
                    .map(|(s, _)| s),
            )
        };
        #[cfg(not(windows))]
        let (raw_timeout, raw_secure, raw_active, raw_exe): (
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        ) = (None, None, None, None);

        let cur_active = raw_active.as_deref().map(str::trim) == Some("1");
        let cur_raw_timeout = raw_timeout
            .as_deref()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(0);
        let needs_scrnsave_exe = target_active
            && raw_exe
                .as_deref()
                .map(str::trim)
                .map(str::is_empty)
                .unwrap_or(true);
        let changed = timeout != cur_raw_timeout
            || secure != cur.screen_saver_secure
            || target_active != cur_active
            || needs_scrnsave_exe;

        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: if timeout == 0 {
                "关闭空闲自动屏保锁屏".into()
            } else {
                format!("空闲 {} 分钟后自动锁屏", (timeout / 60).max(1))
            },
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed,
            before: json!({
                "timeoutSecs": cur_raw_timeout,
                "secure": cur.screen_saver_secure,
                "active": cur_active,
                "rawTimeout": raw_timeout,
                "rawSecure": raw_secure,
                "rawActive": raw_active,
                "rawExe": raw_exe,
            }),
            after: json!({
                "timeoutSecs": timeout,
                "secure": secure,
                "active": target_active,
            }),
        })
    }
    fn apply(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let timeout = input["timeoutSecs"].as_u64().unwrap_or(0).min(86400) as u32;
        let secure = input["secure"].as_bool().unwrap_or(true);
        let active = timeout > 0;
        #[cfg(windows)]
        {
            use crate::core::win_util::reg;
            let timeout_str = timeout.to_string();
            let secure_str = if secure { "1" } else { "0" };
            let active_str = if active { "1" } else { "0" };

            // On fresh Win11 installs, SCRNSAVE.EXE is often absent; without a screensaver binary,
            // ScreenSaveActive=1 never actually triggers lock. Fall back to built-in blank scrnsave.scr.
            let mut default_exe: Option<String> = None;
            if active {
                let existing_exe =
                    reg::read_string(RegHive::Hkcu, DESKTOP_KEY, "SCRNSAVE.EXE", false)
                        .map(|(s, _)| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                if existing_exe.is_none() {
                    let sysroot =
                        std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
                    let blank = Path::new(&sysroot).join(r"System32\scrnsave.scr");
                    if blank.is_file() {
                        default_exe = Some(blank.to_string_lossy().into_owned());
                    }
                }
            }

            let mut writes: Vec<(&str, Option<&str>)> = vec![
                ("ScreenSaveTimeOut", Some(timeout_str.as_str())),
                ("ScreenSaverIsSecure", Some(secure_str)),
                ("ScreenSaveActive", Some(active_str)),
            ];
            if let Some(ref exe) = default_exe {
                writes.push(("SCRNSAVE.EXE", Some(exe.as_str())));
            }
            write_strings_atomic(RegHive::Hkcu, DESKTOP_KEY, &writes)?;
            notify_screen_saver_params(timeout, active, secure);
        }
        let msg = if timeout == 0 {
            "已关闭空闲屏保锁屏".into()
        } else {
            format!("已设置空闲 {} 分钟后自动锁屏", (timeout / 60).max(1))
        };
        Ok((
            msg,
            json!({ "timeoutSecs": timeout, "secure": secure, "active": active }),
            false,
        ))
    }
    fn rollback(&self, snap: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let timeout = snap["timeoutSecs"].as_u64().unwrap_or(0).min(86400) as u32;
        let secure = snap["secure"].as_bool().unwrap_or(true);
        let active = snap
            .get("active")
            .and_then(Value::as_bool)
            .unwrap_or(timeout > 0);
        #[cfg(windows)]
        {
            let timeout_fallback = timeout.to_string();
            let raw_timeout = match snap.get("rawTimeout") {
                Some(Value::String(s)) => Some(s.as_str()),
                Some(Value::Null) => None,
                _ => Some(timeout_fallback.as_str()),
            };
            let raw_secure = match snap.get("rawSecure") {
                Some(Value::String(s)) => Some(s.as_str()),
                Some(Value::Null) => None,
                _ => Some(if secure { "1" } else { "0" }),
            };
            let raw_active = match snap.get("rawActive") {
                Some(Value::String(s)) => Some(s.as_str()),
                Some(Value::Null) => None,
                _ => Some(if active { "1" } else { "0" }),
            };
            let mut writes: Vec<(&str, Option<&str>)> = vec![
                ("ScreenSaveTimeOut", raw_timeout),
                ("ScreenSaverIsSecure", raw_secure),
                ("ScreenSaveActive", raw_active),
            ];
            if snap.get("rawExe").is_some() {
                let raw_exe = snap["rawExe"].as_str();
                writes.push(("SCRNSAVE.EXE", raw_exe));
            }
            write_strings_atomic(RegHive::Hkcu, DESKTOP_KEY, &writes)?;
            notify_screen_saver_params(timeout, active, secure);
        }
        Ok(("已还原自动锁屏设置".into(), snap.clone(), false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn retired_defender_policy_keys_are_rejected_by_the_worker() {
        for key in ["defender_add_excl", "defender_remove_excl", "defender_list"] {
            assert!(matches!(
                set_security_policy_direct(key, &Value::Null),
                Err(AppError::InvalidInput(msg)) if msg.contains("不允许的安全策略键")
            ));
        }
    }

    #[test]
    fn invalid_uac_values_cannot_wrap_into_another_level() {
        for value in [json!(4), json!(256), json!(u64::MAX), json!(-1), Value::Null] {
            assert!(checked_uac_level(&json!({ "level": value })).is_err());
        }
        assert_eq!(checked_uac_level(&json!({ "level": 2 })).unwrap(), 2);
    }

    #[test]
    fn uac_level_mapping_roundtrip() {
        for lvl in 0..=3u8 {
            let (c, s) = uac_pair_from_level(lvl);
            assert_eq!(uac_level_from_pair(c, s), lvl);
        }
    }

    #[test]
    fn bing_search_policy_guard_blocks_win11_24h2_and_26h2() {
        assert!(is_win11_24h2_or_newer_build(26100));
        assert!(is_win11_24h2_or_newer_build(26300));
        assert!(!is_win11_24h2_or_newer_build(22631));
        assert!(!is_win11_24h2_or_newer_build(19045));

        assert!(check_bing_search_disable_allowed(26100).is_err());
        assert!(check_bing_search_disable_allowed(26300).is_err());
        assert!(check_bing_search_disable_allowed(22631).is_ok());

        assert!(is_admin_policy_privacy_key("bingSearchEnabled"));
        assert!(is_admin_policy_privacy_key("copilotEnabled"));
        assert!(is_admin_policy_privacy_key("recallEnabled"));
        assert!(!is_admin_policy_privacy_key("clipboardHistory"));
        assert!(!is_admin_policy_privacy_key("windowsTips"));
    }

    #[test]
    fn active_hours_validator_enforces_win11_1_to_18_hour_span() {
        assert!(validate_active_hours(8, 23).is_ok()); // 15h
        assert!(validate_active_hours(8, 9).is_ok()); // 1h
        assert!(validate_active_hours(0, 18).is_ok()); // 18h
        assert!(validate_active_hours(22, 10).is_ok()); // 12h overnight
        assert!(validate_active_hours(8, 8).is_err()); // 0h
        assert!(validate_active_hours(0, 19).is_err()); // 19h
        assert!(validate_active_hours(23, 18).is_err()); // 19h overnight
        assert!(validate_active_hours(24, 10).is_err()); // out of range
    }
}
