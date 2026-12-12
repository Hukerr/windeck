use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::types::{
    ActionPreview, ActionSpec, AppearanceTweaks, ElevatedCommand, PathEntry, RegHive, RiskLevel,
    StorageItem, SystemPerfTweaks, TweaksSnapshot, WslConfigData, WslDistro, WslSnapshot,
};
use crate::core::win_util::{
    broadcast_setting_change, dir_size_limited, locked_file_size, run_hidden_oem,
};

const CLASSIC_MENU_CLSID: &str =
    r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}";
const CLASSIC_MENU_INPROC: &str =
    r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\InprocServer32";
/// Windows 11 26H2 (Build 26300+, Feature 60813048) introduced a second COM CLSID in
/// `Windows.UI.FileExplorer.dll` for the redesigned customizable context menu. Both CLSIDs must
/// be overridden with an empty `InprocServer32` default value so Explorer falls back cleanly to
/// the classic Win10 right-click menu on 21H2 through 26H2+.
const CLASSIC_MENU_26H2_CLSID: &str =
    r"Software\Classes\CLSID\{51668040-5e31-4023-bbe3-149163bd80f1}";
const CLASSIC_MENU_26H2_INPROC: &str =
    r"Software\Classes\CLSID\{51668040-5e31-4023-bbe3-149163bd80f1}\InprocServer32";
const CONTEXT_MENU_PREFS_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\ContextMenu\Preferences";
const CLASSIC_TERMINAL_VERB_KEYS: &[&str] = &[
    r"Software\Classes\Directory\Background\shell\WinDeckOpenTerminal",
    r"Software\Classes\Directory\shell\WinDeckOpenTerminal",
    r"Software\Classes\Drive\shell\WinDeckOpenTerminal",
];
const EXPLORER_ADV_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const TASKBAR_DEV_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\TaskbarDeveloperSettings";
const PERSONALIZE_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const CABINET_STATE_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\CabinetState";
const GAMEBAR_KEY: &str = r"Software\Microsoft\GameBar";
const GRAPHICS_DRIVERS_KEY: &str =
    r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers";
const DWM_KEY: &str = r"SOFTWARE\Microsoft\Windows\Dwm";
const DEVICE_GUARD_KEY: &str = r"SYSTEM\CurrentControlSet\Control\DeviceGuard";
const HVCI_KEY: &str =
    r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity";
const SYSTEM_ENV_KEY: &str =
    r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";

fn normalize_path_for_compare(p: &str) -> String {
    p.trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

/// Validates that a System PATH string is non-empty, within 32767 chars, and retains
/// `%SystemRoot%\system32` (or its expanded equivalent) so core Windows binaries keep working.
pub fn validate_system_path_safe(value: &str) -> AppResult<()> {
    if value.len() > 32767 {
        return Err(AppError::InvalidInput("系统 PATH 长度不能超过 32767 字符".into()));
    }
    if value.trim().is_empty() {
        return Err(AppError::InvalidInput("禁止将系统 PATH 清空".into()));
    }
    let env_map = crate::core::tweaks_extra::read_fresh_env_map();
    let sys_root = env_map
        .get("SYSTEMROOT")
        .or_else(|| env_map.get("WINDIR"))
        .cloned()
        .unwrap_or_else(|| r"C:\Windows".to_string());
    let expected_sys32 = normalize_path_for_compare(&format!(r"{sys_root}\system32"));

    let has_system32 = value.split(';').any(|part| {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            return false;
        }
        let raw_norm = normalize_path_for_compare(trimmed);
        if raw_norm == r"%systemroot%\system32" || raw_norm == r"%windir%\system32" {
            return true;
        }
        let expanded = crate::core::tweaks_extra::expand_env_vars_with_map(trimmed, &env_map);
        normalize_path_for_compare(&expanded) == expected_sys32
    });

    if !has_system32 {
        return Err(AppError::InvalidInput(
            "安全保护：系统 PATH 必须保留 %SystemRoot%\\system32（否则将导致命令行与系统组件无法运行），已拒绝保存"
                .into(),
        ));
    }
    Ok(())
}

pub fn parse_path_entries(raw_path: &str) -> Vec<PathEntry> {
    let env_map = crate::core::tweaks_extra::read_fresh_env_map();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for part in raw_path.split(';') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let expanded = crate::core::tweaks_extra::expand_env_vars_with_map(trimmed, &env_map);
        let norm = normalize_path_for_compare(&expanded);
        let is_duplicate = !seen.insert(norm);
        // Treat PermissionDenied as existing so restricted directories are not falsely flagged broken.
        let exists = match std::fs::metadata(&expanded) {
            Ok(_) => true,
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => true,
            Err(_) => false,
        };
        out.push(PathEntry {
            raw: trimmed.to_string(),
            expanded,
            exists,
            is_duplicate,
        });
    }
    out
}

fn read_raw_path_opt(scope: &str) -> Option<String> {
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        match scope {
            "system" => reg::read_string(RegHive::Hklm, SYSTEM_ENV_KEY, "Path", false).map(|(s, _)| s),
            _ => reg::read_string(RegHive::Hkcu, "Environment", "Path", false).map(|(s, _)| s),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = scope;
        None
    }
}

fn read_raw_path(scope: &str) -> String {
    read_raw_path_opt(scope).unwrap_or_default()
}

pub fn set_system_path_direct(value: &str) -> AppResult<Value> {
    validate_system_path_safe(value)?;
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        reg::write_string(RegHive::Hklm, SYSTEM_ENV_KEY, "Path", value, true, false)?;
        broadcast_setting_change("Environment");
        Ok(json!({ "scope": "system", "len": value.len() }))
    }
    #[cfg(not(windows))]
    {
        Err(AppError::System("仅支持 Windows".into()))
    }
}

/// Pure helper evaluating classic context-menu effective state across Win11 21H2–26H2.
/// Returns `(fully_enabled, partial_only_legacy)`.
pub(crate) fn evaluate_classic_menu_state(
    has_26h2_engine: bool,
    legacy_overridden: bool,
    modern_26h2_overridden: bool,
) -> (bool, bool) {
    if has_26h2_engine {
        let full = legacy_overridden && modern_26h2_overridden;
        let partial = legacy_overridden ^ modern_26h2_overridden;
        (full, partial)
    } else {
        (legacy_overridden, false)
    }
}

/// Builds the command line for opening Windows Terminal in a folder or drive root.
/// Using `"%V."` prevents a trailing backslash (e.g. `C:\`) from escaping the closing quote.
pub(crate) fn build_classic_terminal_command() -> String {
    r#""%LOCALAPPDATA%\Microsoft\WindowsApps\wt.exe" -d "%V.""#.to_string()
}

#[cfg(windows)]
fn is_windows_terminal_installed() -> bool {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let wt = Path::new(&local)
            .join("Microsoft")
            .join("WindowsApps")
            .join("wt.exe");
        if wt.exists() {
            return true;
        }
    }
    false
}

#[cfg(windows)]
fn resolve_windows_terminal_icon() -> String {
    use crate::core::win_util::reg;
    const PKG_REPO: &str =
        r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
    // Works both standard-user and elevated without requiring WindowsApps folder listing permissions.
    for pkg in reg::enum_subkeys(RegHive::Hkcu, PKG_REPO, false) {
        if pkg.starts_with("Microsoft.WindowsTerminal_") {
            let sub = format!(r"{PKG_REPO}\{pkg}");
            if let Some((root, _)) = reg::read_string(RegHive::Hkcu, &sub, "PackageRootFolder", false) {
                let exe = Path::new(&root).join("WindowsTerminal.exe");
                if exe.exists() {
                    return exe.display().to_string();
                }
            }
        }
    }
    if let Ok(pf) = std::env::var("ProgramFiles") {
        let apps = Path::new(&pf).join("WindowsApps");
        if let Ok(rd) = std::fs::read_dir(&apps) {
            let mut candidates: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|s| s.to_str())
                        .is_some_and(|n| n.starts_with("Microsoft.WindowsTerminal_"))
                })
                .collect();
            candidates.sort();
            if let Some(exe) = candidates
                .into_iter()
                .rev()
                .map(|d| d.join("WindowsTerminal.exe"))
                .find(|p| p.exists())
            {
                return exe.display().to_string();
            }
        }
    }
    r"%LOCALAPPDATA%\Microsoft\WindowsApps\wt.exe".to_string()
}

#[cfg(windows)]
fn has_empty_inproc_override(inproc_subkey: &str) -> bool {
    use crate::core::win_util::reg;
    reg::read_string(RegHive::Hkcu, inproc_subkey, "", false)
        .is_some_and(|(val, _)| val.trim().is_empty())
}

#[cfg(windows)]
fn read_context_menu_pref(rel_subkey: &str, fallback_default: bool) -> bool {
    use crate::core::win_util::reg;
    let subkey = format!(r"{CONTEXT_MENU_PREFS_KEY}\{rel_subkey}");
    if let Some(v) = reg::read_dword(RegHive::Hkcu, &subkey, "Enabled", false) {
        return v != 0;
    }
    if let Some(v) = reg::read_dword(RegHive::Hklm, &subkey, "DefaultEnabled", false) {
        return v != 0;
    }
    fallback_default
}

#[cfg(windows)]
fn write_context_menu_pref(rel_subkey: &str, enabled: bool) -> AppResult<()> {
    use crate::core::win_util::reg;
    let subkey = format!(r"{CONTEXT_MENU_PREFS_KEY}\{rel_subkey}");
    reg::write_dword(
        RegHive::Hkcu,
        &subkey,
        "Enabled",
        if enabled { 1 } else { 0 },
        false,
    )?;
    broadcast_setting_change("ShellState");
    Ok(())
}

#[cfg(windows)]
fn sync_explorer_shell_state(show_extensions: Option<bool>, show_hidden: Option<bool>) {
    use windows::Win32::UI::Shell::{
        SHChangeNotify, SHGetSetSettings, SHELLSTATEA, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
        SSF_MASK, SSF_SHOWALLOBJECTS, SSF_SHOWEXTENSIONS,
    };
    let mut mask = SSF_MASK(0);
    if show_hidden.is_some() {
        mask.0 |= SSF_SHOWALLOBJECTS.0;
    }
    if show_extensions.is_some() {
        mask.0 |= SSF_SHOWEXTENSIONS.0;
    }
    if mask.0 != 0 {
        let mut state = SHELLSTATEA::default();
        unsafe {
            SHGetSetSettings(Some(&mut state), mask, false);
            if let Some(sh) = show_hidden {
                if sh {
                    state._bitfield1 |= 1 << 0;
                } else {
                    state._bitfield1 &= !(1 << 0);
                }
            }
            if let Some(ext) = show_extensions {
                if ext {
                    state._bitfield1 |= 1 << 1;
                } else {
                    state._bitfield1 &= !(1 << 1);
                }
            }
            SHGetSetSettings(Some(&mut state), mask, true);
        }
    }
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
    broadcast_setting_change("ShellState");
}

#[cfg(windows)]
fn write_classic_terminal_menu(enabled: bool) -> AppResult<()> {
    use crate::core::win_util::reg;
    if enabled {
        if !is_windows_terminal_installed() {
            return Err(AppError::System(
                "未在本机检测到 Windows 终端 (wt.exe)，请先从 Microsoft Store 安装 Windows Terminal"
                    .into(),
            ));
        }
        let icon = resolve_windows_terminal_icon();
        let cmd = build_classic_terminal_command();
        let mut created: Vec<&str> = Vec::new();
        for &base in CLASSIC_TERMINAL_VERB_KEYS {
            let existed = reg::key_exists(RegHive::Hkcu, base, false);
            let step: AppResult<()> = (|| {
                reg::write_string(RegHive::Hkcu, base, "", "在终端中打开", false, false)?;
                reg::write_string(RegHive::Hkcu, base, "Icon", &icon, true, false)?;
                let cmd_key = format!(r"{base}\command");
                reg::write_string(RegHive::Hkcu, &cmd_key, "", &cmd, true, false)?;
                Ok(())
            })();
            if let Err(err) = step {
                if !existed {
                    let _ = reg::delete_tree(RegHive::Hkcu, base);
                }
                for prev in created.iter().rev() {
                    let _ = reg::delete_tree(RegHive::Hkcu, prev);
                }
                return Err(err);
            }
            if !existed {
                created.push(base);
            }
        }
    } else {
        for &base in CLASSIC_TERMINAL_VERB_KEYS {
            reg::delete_tree(RegHive::Hkcu, base)?;
        }
    }
    unsafe {
        use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
    Ok(())
}

/// Safely restarts `explorer.exe` strictly in the current Windows session and NEVER spawns an
/// elevated High-IL Explorer shell:
/// 1. Terminates only `explorer.exe` PIDs belonging to `current_session_id()` (protecting other users' sessions).
/// 2. Waits up to 6 seconds for Winlogon `AutoRestartShell` to recreate Medium-IL `Shell_TrayWnd`.
/// 3. Falls back to `win_util::launch_explorer_medium_il()` (never raw `Command::new("explorer.exe")`).
pub fn restart_explorer_safely() -> AppResult<()> {
    #[cfg(windows)]
    {
        use std::collections::HashSet;
        use std::time::{Duration, Instant};
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
        use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

        let my_session = crate::core::win_util::current_session_id();
        let old_pids: HashSet<u32> = crate::core::win_util::list_processes_basic(false)
            .into_iter()
            .filter(|p| {
                p.name.eq_ignore_ascii_case("explorer.exe")
                    && match my_session {
                        Some(sid) => crate::core::win_util::process_session_id(p.pid) == Some(sid),
                        None => true,
                    }
            })
            .map(|p| p.pid)
            .collect();

        for &pid in &old_pids {
            if let Ok(h) = unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) } {
                unsafe {
                    let _ = TerminateProcess(h, 1);
                    let _ = CloseHandle(h);
                }
            }
        }

        let auto_restart = crate::core::win_util::reg::read_dword(
            RegHive::Hklm,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon",
            "AutoRestartShell",
            false,
        )
        .unwrap_or(1)
            != 0;
        let wait_ms = if auto_restart { 6_000 } else { 500 };

        let tray_cls = crate::core::win_util::to_wide("Shell_TrayWnd");
        let deadline = Instant::now() + Duration::from_millis(wait_ms);
        let mut restarted = false;

        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(150));
            let has_new_proc = crate::core::win_util::list_processes_basic(false)
                .into_iter()
                .any(|p| {
                    p.name.eq_ignore_ascii_case("explorer.exe")
                        && !old_pids.contains(&p.pid)
                        && match my_session {
                            Some(sid) => {
                                crate::core::win_util::process_session_id(p.pid) == Some(sid)
                            }
                            None => true,
                        }
                });
            let tray_ready = unsafe { FindWindowW(PCWSTR(tray_cls.as_ptr()), PCWSTR::null()) }
                .is_ok_and(|h| !h.0.is_null());
            if has_new_proc && tray_ready {
                restarted = true;
                break;
            }
        }

        if !restarted {
            // Strictly launch at Medium IL even when WinDeck itself is elevated.
            crate::core::win_util::launch_explorer_medium_il()?;
            std::thread::sleep(Duration::from_millis(400));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err(AppError::System("仅支持 Windows".into()))
    }
}

pub fn read_appearance_tweaks() -> AppearanceTweaks {
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        let has_26h2_engine = reg::key_exists(RegHive::Hklm, CLASSIC_MENU_26H2_CLSID, false);
        let legacy_classic = has_empty_inproc_override(CLASSIC_MENU_INPROC);
        let modern_26h2_classic = has_empty_inproc_override(CLASSIC_MENU_26H2_INPROC);
        let (classic, classic_partial) =
            evaluate_classic_menu_state(has_26h2_engine, legacy_classic, modern_26h2_classic);
        let classic_terminal_menu = CLASSIC_TERMINAL_VERB_KEYS
            .iter()
            .take(2)
            .all(|k| reg::key_exists(RegHive::Hkcu, k, false));
        let windows_terminal_installed = is_windows_terminal_installed();
        let modern_menu_demote_top_bar = read_context_menu_pref("DemoteTopBar", false);
        let modern_menu_move_properties = read_context_menu_pref("MoveProperties", false);
        let modern_menu_show_more = read_context_menu_pref("ShowMore", false);
        let modern_menu_show_sendto = read_context_menu_pref(r"verbs\sendto", false);

        let hide_ext = reg::read_dword(RegHive::Hkcu, EXPLORER_ADV_KEY, "HideFileExt", false).unwrap_or(1);
        let hidden = reg::read_dword(RegHive::Hkcu, EXPLORER_ADV_KEY, "Hidden", false).unwrap_or(2);
        let app_light = reg::read_dword(RegHive::Hkcu, PERSONALIZE_KEY, "AppsUseLightTheme", false).unwrap_or(1);
        let sys_light = reg::read_dword(RegHive::Hkcu, PERSONALIZE_KEY, "SystemUsesLightTheme", false).unwrap_or(1);
        let tb_al = reg::read_dword(RegHive::Hkcu, EXPLORER_ADV_KEY, "TaskbarAl", false).unwrap_or(1);
        let end_task = reg::read_dword(RegHive::Hkcu, TASKBAR_DEV_KEY, "TaskbarEndTask", false).unwrap_or(0);
        let launch_to = reg::read_dword(RegHive::Hkcu, EXPLORER_ADV_KEY, "LaunchTo", false).unwrap_or(2);
        let full_path = reg::read_dword(RegHive::Hkcu, CABINET_STATE_KEY, "FullPath", false).unwrap_or(0);
        let game_mode = reg::read_dword(RegHive::Hkcu, GAMEBAR_KEY, "AutoGameModeEnabled", false).unwrap_or(1);
        AppearanceTweaks {
            classic_context_menu: classic,
            classic_context_menu_partial: classic_partial,
            win11_26h2_menu_engine: has_26h2_engine,
            classic_terminal_menu,
            windows_terminal_installed,
            modern_menu_demote_top_bar,
            modern_menu_move_properties,
            modern_menu_show_more,
            modern_menu_show_sendto,
            show_file_extensions: hide_ext == 0,
            show_hidden_files: hidden == 1,
            app_light_theme: app_light != 0,
            system_light_theme: sys_light != 0,
            taskbar_align_left: tb_al == 0,
            taskbar_end_task: end_task == 1,
            explorer_launch_to_pc: launch_to == 1,
            explorer_full_path: full_path == 1,
            game_mode_enabled: game_mode != 0,
        }
    }
    #[cfg(not(windows))]
    {
        AppearanceTweaks {
            classic_context_menu: false,
            classic_context_menu_partial: false,
            win11_26h2_menu_engine: false,
            classic_terminal_menu: false,
            windows_terminal_installed: false,
            modern_menu_demote_top_bar: false,
            modern_menu_move_properties: false,
            modern_menu_show_more: false,
            modern_menu_show_sendto: false,
            show_file_extensions: false,
            show_hidden_files: false,
            app_light_theme: true,
            system_light_theme: true,
            taskbar_align_left: false,
            taskbar_end_task: false,
            explorer_launch_to_pc: false,
            explorer_full_path: false,
            game_mode_enabled: true,
        }
    }
}

pub fn read_system_perf_tweaks() -> SystemPerfTweaks {
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        let hags = reg::read_dword(RegHive::Hklm, GRAPHICS_DRIVERS_KEY, "HwSchMode", false)
            .unwrap_or(2)
            == 2;
        let mpo_off = reg::read_dword(RegHive::Hklm, DWM_KEY, "OverlayTestMode", false)
            .unwrap_or(0)
            == 5;
        let vbs = reg::read_dword(
            RegHive::Hklm,
            DEVICE_GUARD_KEY,
            "EnableVirtualizationBasedSecurity",
            false,
        )
        .map(|v| v != 0);
        let hvci = reg::read_dword(RegHive::Hklm, HVCI_KEY, "Enabled", false).map(|v| v != 0);
        SystemPerfTweaks {
            hags_enabled: hags,
            mpo_disabled: mpo_off,
            vbs_enabled: vbs,
            hvci_enabled: hvci,
        }
    }
    #[cfg(not(windows))]
    {
        SystemPerfTweaks {
            hags_enabled: true,
            mpo_disabled: false,
            vbs_enabled: None,
            hvci_enabled: None,
        }
    }
}

pub fn set_system_tweak_direct(key: &str, value: &Value) -> AppResult<Value> {
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        let enabled = value["enabled"]
            .as_bool()
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled 布尔值".into()))?;
        match key {
            "hagsEnabled" => {
                if value["delete"].as_bool().unwrap_or(false) {
                    reg::delete_value(RegHive::Hklm, GRAPHICS_DRIVERS_KEY, "HwSchMode", false)?;
                } else {
                    let raw = if enabled { 2u32 } else { 1u32 };
                    reg::write_dword(RegHive::Hklm, GRAPHICS_DRIVERS_KEY, "HwSchMode", raw, false)?;
                }
                Ok(json!({ "key": key, "enabled": enabled, "rebootRecommended": true }))
            }
            "mpoDisabled" => {
                if enabled {
                    reg::write_dword(RegHive::Hklm, DWM_KEY, "OverlayTestMode", 5, false)?;
                } else {
                    reg::delete_value(RegHive::Hklm, DWM_KEY, "OverlayTestMode", false)?;
                }
                Ok(json!({ "key": key, "enabled": enabled, "rebootRecommended": true }))
            }
            _ => Err(AppError::InvalidInput(format!("不允许的系统性能微调键: {key}"))),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (key, value);
        Err(AppError::System("仅支持 Windows".into()))
    }
}

pub fn write_appearance_tweak(key: &str, enabled: bool) -> AppResult<&'static str> {
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        let label = match key {
            "classicContextMenu" => {
                if enabled {
                    let prev_legacy = has_empty_inproc_override(CLASSIC_MENU_INPROC);
                    reg::write_string(RegHive::Hkcu, CLASSIC_MENU_INPROC, "", "", false, false)?;
                    if let Err(err) = reg::write_string(
                        RegHive::Hkcu,
                        CLASSIC_MENU_26H2_INPROC,
                        "",
                        "",
                        false,
                        false,
                    ) {
                        if !prev_legacy {
                            let _ = reg::delete_tree(RegHive::Hkcu, CLASSIC_MENU_CLSID);
                        }
                        return Err(err);
                    }
                } else {
                    let prev_legacy = has_empty_inproc_override(CLASSIC_MENU_INPROC);
                    reg::delete_tree(RegHive::Hkcu, CLASSIC_MENU_CLSID)?;
                    if let Err(err) = reg::delete_tree(RegHive::Hkcu, CLASSIC_MENU_26H2_CLSID) {
                        if prev_legacy {
                            let _ = reg::write_string(
                                RegHive::Hkcu,
                                CLASSIC_MENU_INPROC,
                                "",
                                "",
                                false,
                                false,
                            );
                        }
                        return Err(err);
                    }
                }
                "Win10 经典完整右键菜单（兼容 Win11 21H2–26H2 双引擎）"
            }
            "classicTerminalMenu" => {
                write_classic_terminal_menu(enabled)?;
                "右键固定显示「在终端中打开 (Windows Terminal)」"
            }
            "modernMenuDemoteTopBar" => {
                write_context_menu_pref("DemoteTopBar", enabled)?;
                "Win11 26H2 右键顶部图标栏改为常规文字项"
            }
            "modernMenuMoveProperties" => {
                write_context_menu_pref("MoveProperties", enabled)?;
                "Win11 26H2 右键「属性」固定在菜单底部"
            }
            "modernMenuShowMore" => {
                write_context_menu_pref("ShowMore", enabled)?;
                "Win11 26H2 右键保留「显示更多选项」入口"
            }
            "modernMenuShowSendTo" => {
                write_context_menu_pref(r"verbs\sendto", enabled)?;
                "Win11 26H2 右键一级菜单直接显示「发送到」"
            }
            "showFileExtensions" => {
                reg::write_dword(
                    RegHive::Hkcu,
                    EXPLORER_ADV_KEY,
                    "HideFileExt",
                    if enabled { 0 } else { 1 },
                    false,
                )?;
                sync_explorer_shell_state(Some(enabled), None);
                "显示已知文件扩展名"
            }
            "showHiddenFiles" => {
                reg::write_dword(
                    RegHive::Hkcu,
                    EXPLORER_ADV_KEY,
                    "Hidden",
                    if enabled { 1 } else { 2 },
                    false,
                )?;
                sync_explorer_shell_state(None, Some(enabled));
                "显示隐藏的文件和文件夹"
            }
            "appLightTheme" => {
                reg::write_dword(
                    RegHive::Hkcu,
                    PERSONALIZE_KEY,
                    "AppsUseLightTheme",
                    if enabled { 1 } else { 0 },
                    false,
                )?;
                broadcast_setting_change("ImmersiveColorSet");
                "Windows 应用浅色主题"
            }
            "systemLightTheme" => {
                reg::write_dword(
                    RegHive::Hkcu,
                    PERSONALIZE_KEY,
                    "SystemUsesLightTheme",
                    if enabled { 1 } else { 0 },
                    false,
                )?;
                broadcast_setting_change("ImmersiveColorSet");
                "Windows 任务栏与系统浅色主题"
            }
            "windowsThemeLight" => {
                let v = if enabled { 1 } else { 0 };
                let prev_app = reg::read_dword(RegHive::Hkcu, PERSONALIZE_KEY, "AppsUseLightTheme", false);
                reg::write_dword(RegHive::Hkcu, PERSONALIZE_KEY, "AppsUseLightTheme", v, false)?;
                if let Err(err) = reg::write_dword(
                    RegHive::Hkcu,
                    PERSONALIZE_KEY,
                    "SystemUsesLightTheme",
                    v,
                    false,
                ) {
                    if let Some(orig) = prev_app {
                        let _ = reg::write_dword(
                            RegHive::Hkcu,
                            PERSONALIZE_KEY,
                            "AppsUseLightTheme",
                            orig,
                            false,
                        );
                    }
                    return Err(err);
                }
                broadcast_setting_change("ImmersiveColorSet");
                "Windows 系统与应用主题"
            }
            "taskbarAlignLeft" => {
                reg::write_dword(
                    RegHive::Hkcu,
                    EXPLORER_ADV_KEY,
                    "TaskbarAl",
                    if enabled { 0 } else { 1 },
                    false,
                )?;
                broadcast_setting_change("TraySettings");
                "任务栏图标靠左对齐"
            }
            "taskbarEndTask" => {
                reg::write_dword(
                    RegHive::Hkcu,
                    TASKBAR_DEV_KEY,
                    "TaskbarEndTask",
                    if enabled { 1 } else { 0 },
                    false,
                )?;
                broadcast_setting_change("TraySettings");
                "任务栏右键直接「结束任务」"
            }
            "explorerLaunchToPc" => {
                reg::write_dword(
                    RegHive::Hkcu,
                    EXPLORER_ADV_KEY,
                    "LaunchTo",
                    if enabled { 1 } else { 2 },
                    false,
                )?;
                sync_explorer_shell_state(None, None);
                "打开资源管理器默认进入「此电脑」"
            }
            "explorerFullPath" => {
                reg::write_dword(
                    RegHive::Hkcu,
                    CABINET_STATE_KEY,
                    "FullPath",
                    if enabled { 1 } else { 0 },
                    false,
                )?;
                sync_explorer_shell_state(None, None);
                "资源管理器标题栏显示完整路径"
            }
            "gameModeEnabled" => {
                reg::write_dword(
                    RegHive::Hkcu,
                    GAMEBAR_KEY,
                    "AutoGameModeEnabled",
                    if enabled { 1 } else { 0 },
                    false,
                )?;
                "Windows 游戏模式"
            }
            _ => return Err(AppError::InvalidInput(format!("不支持的外观选项: {key}"))),
        };
        Ok(label)
    }
    #[cfg(not(windows))]
    {
        let _ = (key, enabled);
        Err(AppError::System("仅支持 Windows".into()))
    }
}

fn query_recycle_bin() -> (u64, u64) {
    #[cfg(windows)]
    {
        use std::mem::size_of;
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
        let mut info = SHQUERYRBINFO {
            cbSize: size_of::<SHQUERYRBINFO>() as u32,
            ..Default::default()
        };
        let hr = unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) };
        if hr.is_ok() {
            (info.i64Size.max(0) as u64, info.i64NumItems.max(0) as u64)
        } else {
            (0, 0)
        }
    }
    #[cfg(not(windows))]
    {
        (0, 0)
    }
}

fn clean_dir_contents(dir: &Path) -> (u64, u64, u64) {
    // Defense-in-depth entry guard: never touch empty, relative, drive-root, or symlink/junction directories.
    if dir.as_os_str().is_empty()
        || !dir.is_absolute()
        || dir.parent().is_none()
        || crate::core::win_util::is_reparse_point_or_symlink(dir)
    {
        return (0, 0, 0);
    }
    let mut freed_bytes = 0u64;
    let mut removed = 0u64;
    let mut skipped = 0u64;
    let Ok(rd) = std::fs::read_dir(dir) else {
        return (0, 0, 0);
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if crate::core::win_util::is_reparse_point_or_symlink(&p) {
            skipped += 1;
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.is_dir() {
            let (sub_b, sub_r, sub_s) = clean_dir_contents(&p);
            freed_bytes = freed_bytes.saturating_add(sub_b);
            removed = removed.saturating_add(sub_r);
            skipped = skipped.saturating_add(sub_s);
            if std::fs::remove_dir(&p).is_ok() {
                removed = removed.saturating_add(1);
            } else {
                skipped = skipped.saturating_add(1);
            }
        } else {
            let sz = meta.len();
            if std::fs::remove_file(&p).is_ok() {
                freed_bytes = freed_bytes.saturating_add(sz);
                removed = removed.saturating_add(1);
            } else {
                skipped = skipped.saturating_add(1);
            }
        }
    }
    (freed_bytes, removed, skipped)
}

pub fn clean_storage_target_direct(target: &str) -> AppResult<Value> {
    let win_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    match target {
        "windows_temp" => {
            let dir = PathBuf::from(&win_root).join("Temp");
            let (freed, removed, skipped) = clean_dir_contents(&dir);
            Ok(json!({ "target": target, "freedBytes": freed, "removed": removed, "skipped": skipped }))
        }
        "wu_cache" => {
            // Abort if TrustedInstaller is actively servicing updates.
            if let Ok(Some(ti_state)) =
                crate::core::services::query_service_state_native("TrustedInstaller")
            {
                if ti_state.eq_ignore_ascii_case("running")
                    || ti_state.eq_ignore_ascii_case("start pending")
                {
                    return Err(AppError::System(
                        "Windows 模块安装程序 (TrustedInstaller) 正在安装更新，为避免损坏系统更新，已中止清理缓存"
                            .into(),
                    ));
                }
            }

            let orig_wu_state = crate::core::services::query_service_state_native("wuauserv")
                .ok()
                .flatten()
                .unwrap_or_else(|| "Stopped".to_string());
            let was_running = orig_wu_state.eq_ignore_ascii_case("running")
                || orig_wu_state.eq_ignore_ascii_case("start pending")
                || orig_wu_state.eq_ignore_ascii_case("continue pending");

            if was_running {
                let stop_out = run_hidden_oem("sc.exe", &["stop", "wuauserv"])?;
                if stop_out.code != 0 && !stop_out.stdout.contains("1062") {
                    return Err(AppError::System(format!(
                        "无法停止 Windows Update 服务 (wuauserv)，已中止清理缓存: {} {}",
                        stop_out.stdout.trim(),
                        stop_out.stderr.trim()
                    )));
                }
                let mut stopped = false;
                for _ in 0..32 {
                    if let Ok(Some(st)) = crate::core::services::query_service_state_native("wuauserv") {
                        if st.eq_ignore_ascii_case("stopped") {
                            stopped = true;
                            break;
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
                if !stopped {
                    return Err(AppError::System(
                        "等待 Windows Update 服务 (wuauserv) 停止超时，已安全中止清理缓存".into(),
                    ));
                }
            }

            let dir = PathBuf::from(&win_root)
                .join("SoftwareDistribution")
                .join("Download");
            let (freed, removed, skipped) = clean_dir_contents(&dir);

            if was_running {
                let _ = run_hidden_oem("sc.exe", &["start", "wuauserv"]);
            }
            Ok(json!({ "target": target, "freedBytes": freed, "removed": removed, "skipped": skipped }))
        }
        _ => {
            if let Some(res) = crate::core::hardware::clean_extra_elevated_target(target) {
                res
            } else {
                Err(AppError::InvalidInput(format!("不允许的清理目标: {target}")))
            }
        }
    }
}

fn inspect_storage() -> Vec<StorageItem> {
    let user_temp = std::env::temp_dir();
    let (ut_bytes, ut_files) = dir_size_limited(&user_temp, 4, 15_000);

    let (rb_bytes, rb_count) = query_recycle_bin();

    let win_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let win_temp = PathBuf::from(&win_root).join("Temp");
    let (wt_bytes, wt_files) = dir_size_limited(&win_temp, 3, 10_000);

    let wu_dl = PathBuf::from(&win_root)
        .join("SoftwareDistribution")
        .join("Download");
    let (wu_bytes, wu_files) = dir_size_limited(&wu_dl, 4, 10_000);

    let sys_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let pagefile_path = format!(r"{sys_drive}\pagefile.sys");
    let hiber_path = format!(r"{sys_drive}\hiberfil.sys");
    let pagefile_bytes = locked_file_size(&pagefile_path).unwrap_or(0);
    let hiber_bytes = locked_file_size(&hiber_path).unwrap_or(0);

    vec![
        StorageItem {
            id: "user_temp".into(),
            label: "用户临时文件 (%TEMP%)".into(),
            friendly_desc: "日常安装软件、解压或运行程序留下的临时垃圾，正在使用的文件会自动跳过。".into(),
            path: user_temp.display().to_string(),
            size_bytes: ut_bytes,
            file_count: ut_files,
            can_clean: true,
            needs_elevation: false,
            advice: "可放心清理".into(),
        },
        StorageItem {
            id: "recycle_bin".into(),
            label: "Windows 回收站".into(),
            friendly_desc: "平时删除但尚未彻底清空的文件；清空后无法直接从回收站还原。".into(),
            path: "shell:RecycleBinFolder".into(),
            size_bytes: rb_bytes,
            file_count: rb_count,
            can_clean: true,
            needs_elevation: false,
            advice: "确认无误后清空".into(),
        },
        StorageItem {
            id: "windows_temp".into(),
            label: "系统临时目录".into(),
            friendly_desc: "系统服务和驱动安装程序产生的临时文件，清理需要管理员权限。".into(),
            path: win_temp.display().to_string(),
            size_bytes: wt_bytes,
            file_count: wt_files,
            can_clean: true,
            needs_elevation: true,
            advice: "可放心清理".into(),
        },
        StorageItem {
            id: "wu_cache".into(),
            label: "Windows 更新下载缓存".into(),
            friendly_desc: "系统更新已下载的安装包缓存；清理时会短暂重启更新服务。".into(),
            path: wu_dl.display().to_string(),
            size_bytes: wu_bytes,
            file_count: wu_files,
            can_clean: true,
            needs_elevation: true,
            advice: "空间紧张时清理".into(),
        },
        StorageItem {
            id: "pagefile".into(),
            label: "虚拟内存文件 (pagefile.sys)".into(),
            friendly_desc: "内存不够时 Windows 用来救急的交换文件，仅作体积展示，不建议手动关闭。".into(),
            path: pagefile_path,
            size_bytes: pagefile_bytes,
            file_count: if pagefile_bytes > 0 { 1 } else { 0 },
            can_clean: false,
            needs_elevation: false,
            advice: "仅查看".into(),
        },
        StorageItem {
            id: "hiberfil".into(),
            label: "深度休眠文件 (hiberfil.sys)".into(),
            friendly_desc: "如需释放这部分空间，请到左侧「电源与休眠唤醒」关闭深度休眠功能。".into(),
            path: hiber_path,
            size_bytes: hiber_bytes,
            file_count: if hiber_bytes > 0 { 1 } else { 0 },
            can_clean: false,
            needs_elevation: false,
            advice: "前往电源页管理".into(),
        },
    ]
}

fn wslconfig_path_checked() -> AppResult<PathBuf> {
    if let Ok(home) = std::env::var("USERPROFILE") {
        let trimmed = home.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed).join(".wslconfig"));
        }
    }
    if let (Ok(drive), Ok(path)) = (std::env::var("HOMEDRIVE"), std::env::var("HOMEPATH")) {
        let combined = format!("{}{}", drive.trim(), path.trim());
        if !combined.is_empty() {
            return Ok(PathBuf::from(combined).join(".wslconfig"));
        }
    }
    Err(AppError::System(
        "无法定位当前用户目录 (USERPROFILE)，已拒绝读写 .wslconfig".into(),
    ))
}

fn wslconfig_path() -> PathBuf {
    wslconfig_path_checked().unwrap_or_else(|_| PathBuf::from(".wslconfig"))
}

fn validate_wsl_size_value(raw: &str, allow_zero: bool, field_label: &str) -> AppResult<()> {
    let s = raw.trim();
    if s.is_empty() {
        return Ok(());
    }
    if s.chars().any(|c| c.is_control()) {
        return Err(AppError::InvalidInput(format!("{field_label} 包含非法控制字符")));
    }
    if allow_zero && s == "0" {
        return Ok(());
    }
    let digits_end = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits_end == 0 {
        return Err(AppError::InvalidInput(format!(
            "{field_label} 格式非法（示例：8GB / 4096MB）: {s}"
        )));
    }
    let num: u64 = s[..digits_end]
        .parse()
        .map_err(|_| AppError::InvalidInput(format!("{field_label} 数值超出范围: {s}")))?;
    if num == 0 && !allow_zero {
        return Err(AppError::InvalidInput(format!("{field_label} 必须大于 0")));
    }
    let unit = s[digits_end..].trim().to_ascii_uppercase();
    if !matches!(unit.as_str(), "" | "B" | "KB" | "MB" | "GB" | "TB") {
        return Err(AppError::InvalidInput(format!(
            "{field_label} 单位非法（仅支持 B / KB / MB / GB / TB）: {s}"
        )));
    }
    Ok(())
}

/// Strictly validates structured `.wslconfig` fields and blocks newline / control-char injection.
pub fn validate_wslconfig(data: &WslConfigData) -> AppResult<()> {
    for (val, lbl) in [
        (&data.memory, "memory"),
        (&data.processors, "processors"),
        (&data.swap, "swap"),
        (&data.networking_mode, "networkingMode"),
        (&data.auto_memory_reclaim, "autoMemoryReclaim"),
    ] {
        if val
            .chars()
            .any(|c| c == '\r' || c == '\n' || c == '\0' || c.is_control())
        {
            return Err(AppError::InvalidInput(format!(
                ".wslconfig 字段 {lbl} 不能包含换行或控制字符"
            )));
        }
    }
    validate_wsl_size_value(&data.memory, false, "memory (内存上限)")?;
    validate_wsl_size_value(&data.swap, true, "swap (交换空间)")?;
    let procs = data.processors.trim();
    if !procs.is_empty() {
        let n: u32 = procs.parse().map_err(|_| {
            AppError::InvalidInput(format!("processors 必须为 1–256 的正整数: {procs}"))
        })?;
        if n == 0 || n > 256 {
            return Err(AppError::InvalidInput("processors 必须在 1 到 256 之间".into()));
        }
    }
    let net = data.networking_mode.trim().to_ascii_lowercase();
    if !net.is_empty() && !matches!(net.as_str(), "nat" | "mirrored" | "none" | "virtioproxy") {
        return Err(AppError::InvalidInput(format!(
            "不支持的 networkingMode（仅支持 nat / mirrored / none / virtioproxy）: {}",
            data.networking_mode
        )));
    }
    let reclaim = data.auto_memory_reclaim.trim().to_ascii_lowercase();
    if !reclaim.is_empty() && !matches!(reclaim.as_str(), "disabled" | "gradual" | "dropcache") {
        return Err(AppError::InvalidInput(format!(
            "不支持的 autoMemoryReclaim（仅支持 disabled / gradual / dropcache）: {}",
            data.auto_memory_reclaim
        )));
    }
    Ok(())
}

pub fn parse_wslconfig(raw: &str) -> WslConfigData {
    let mut cfg = WslConfigData {
        memory: String::new(),
        processors: String::new(),
        swap: String::new(),
        auto_memory_reclaim: "disabled".into(),
        networking_mode: "nat".into(),
        dns_tunneling: true,
        sparse_vhd: false,
        gui_applications: true,
        raw_content: raw.to_string(),
    };
    let mut section = String::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with(';') {
            continue;
        }
        if t.starts_with('[') && t.ends_with(']') {
            section = t[1..t.len() - 1].trim().to_lowercase();
            continue;
        }
        let Some((k, v)) = t.split_once('=') else {
            continue;
        };
        let key = k.trim().to_lowercase();
        let val = v.trim().to_string();
        if section == "wsl2" || section == "experimental" || section.is_empty() {
            match key.as_str() {
                "memory" => cfg.memory = val,
                "processors" => cfg.processors = val,
                "swap" => cfg.swap = val,
                "automemoryreclaim" => cfg.auto_memory_reclaim = val.to_lowercase(),
                "networkingmode" => cfg.networking_mode = val.to_lowercase(),
                "dnstunneling" => cfg.dns_tunneling = val.eq_ignore_ascii_case("true"),
                "sparsevhd" => cfg.sparse_vhd = val.eq_ignore_ascii_case("true"),
                "guiapplications" => cfg.gui_applications = val.eq_ignore_ascii_case("true"),
                _ => {}
            }
        }
    }
    cfg
}

/// INI-preserving patcher for `.wslconfig`: updates ONLY the managed keys in-place inside
/// `[wsl2]` and `[experimental]`, preserving all unknown keys, other sections (`[boot]`, `[interop]`),
/// blank lines, and comments verbatim.
pub fn patch_wslconfig_preserving(existing: &str, data: &WslConfigData) -> AppResult<String> {
    validate_wslconfig(data)?;

    let eol = if existing.contains('\n') && !existing.contains("\r\n") {
        "\n"
    } else {
        "\r\n"
    };

    let non_empty = |s: &str| {
        let t = s.trim();
        if t.is_empty() {
            None
        } else {
            Some(t.to_string())
        }
    };
    let net_mode = {
        let t = data.networking_mode.trim().to_ascii_lowercase();
        if t.is_empty() { None } else { Some(t) }
    };
    let reclaim_val = {
        let t = data.auto_memory_reclaim.trim().to_ascii_lowercase();
        if t.is_empty() || t == "disabled" {
            None
        } else {
            Some(t)
        }
    };

    let wsl2_specs: [(&str, &str, Option<String>); 6] = [
        ("memory", "memory", non_empty(&data.memory)),
        ("processors", "processors", non_empty(&data.processors)),
        ("swap", "swap", non_empty(&data.swap)),
        ("networkingmode", "networkingMode", net_mode),
        ("dnstunneling", "dnsTunneling", Some(data.dns_tunneling.to_string())),
        ("guiapplications", "guiApplications", Some(data.gui_applications.to_string())),
    ];
    let exp_specs: [(&str, &str, Option<String>); 2] = [
        ("automemoryreclaim", "autoMemoryReclaim", reclaim_val),
        (
            "sparsevhd",
            "sparseVhd",
            if data.sparse_vhd { Some("true".to_string()) } else { None },
        ),
    ];

    if existing.trim().is_empty() {
        let mut lines = vec![
            "# Managed by WinDeck — 需执行 wsl --shutdown 后重启发行版生效".to_string(),
            "[wsl2]".to_string(),
        ];
        for (_, canon, val) in &wsl2_specs {
            if let Some(v) = val {
                lines.push(format!("{canon}={v}"));
            }
        }
        if exp_specs.iter().any(|(_, _, v)| v.is_some()) {
            lines.push(String::new());
            lines.push("[experimental]".to_string());
            for (_, canon, val) in &exp_specs {
                if let Some(v) = val {
                    lines.push(format!("{canon}={v}"));
                }
            }
        }
        lines.push(String::new());
        return Ok(lines.join(eol));
    }

    let flush_missing = |out_lines: &mut Vec<String>,
                         specs: &[(&str, &str, Option<String>)],
                         patched: &mut HashSet<&str>| {
        let mut to_insert = Vec::new();
        for &(lk, canon, ref val) in specs {
            if !patched.contains(lk) {
                if let Some(v) = val {
                    to_insert.push(format!("{canon}={v}"));
                }
                patched.insert(lk);
            }
        }
        if to_insert.is_empty() {
            return;
        }
        // Insert before any trailing blank separator lines at the end of the section.
        let mut insert_at = out_lines.len();
        while insert_at > 0 && out_lines[insert_at - 1].trim().is_empty() {
            insert_at -= 1;
        }
        for (i, line) in to_insert.into_iter().enumerate() {
            out_lines.insert(insert_at + i, line);
        }
    };

    let mut out_lines: Vec<String> = Vec::new();
    let mut current_section = String::new();
    let mut seen_wsl2 = false;
    let mut seen_exp = false;
    let mut patched_wsl2: HashSet<&str> = HashSet::new();
    let mut patched_exp: HashSet<&str> = HashSet::new();

    for raw_line in existing.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let trimmed = line.trim();

        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if current_section == "wsl2" {
                flush_missing(&mut out_lines, &wsl2_specs, &mut patched_wsl2);
            } else if current_section == "experimental" {
                flush_missing(&mut out_lines, &exp_specs, &mut patched_exp);
            }
            current_section = trimmed[1..trimmed.len() - 1].trim().to_ascii_lowercase();
            if current_section == "wsl2" {
                seen_wsl2 = true;
            } else if current_section == "experimental" {
                seen_exp = true;
            }
            out_lines.push(line.to_string());
            continue;
        }

        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            out_lines.push(line.to_string());
            continue;
        }

        if let Some((k, _)) = trimmed.split_once('=') {
            let kl = k.trim().to_ascii_lowercase();
            if current_section == "wsl2" {
                if let Some(&(lk, canon, ref val)) = wsl2_specs.iter().find(|(lk, _, _)| *lk == kl) {
                    if patched_wsl2.insert(lk) {
                        if let Some(v) = val {
                            out_lines.push(format!("{canon}={v}"));
                        }
                    }
                    continue;
                }
            } else if current_section == "experimental" {
                if let Some(&(lk, canon, ref val)) = exp_specs.iter().find(|(lk, _, _)| *lk == kl) {
                    if patched_exp.insert(lk) {
                        if let Some(v) = val {
                            out_lines.push(format!("{canon}={v}"));
                        }
                    }
                    continue;
                }
            }
        }

        out_lines.push(line.to_string());
    }

    if current_section == "wsl2" {
        flush_missing(&mut out_lines, &wsl2_specs, &mut patched_wsl2);
    } else if current_section == "experimental" {
        flush_missing(&mut out_lines, &exp_specs, &mut patched_exp);
    }

    if !seen_wsl2 {
        if out_lines.last().is_some_and(|l| !l.trim().is_empty()) {
            out_lines.push(String::new());
        }
        out_lines.push("[wsl2]".to_string());
        for (_, canon, val) in &wsl2_specs {
            if let Some(v) = val {
                out_lines.push(format!("{canon}={v}"));
            }
        }
    }

    if !seen_exp && exp_specs.iter().any(|(_, _, v)| v.is_some()) {
        if out_lines.last().is_some_and(|l| !l.trim().is_empty()) {
            out_lines.push(String::new());
        }
        out_lines.push("[experimental]".to_string());
        for (_, canon, val) in &exp_specs {
            if let Some(v) = val {
                out_lines.push(format!("{canon}={v}"));
            }
        }
    }

    let mut result = out_lines.join(eol);
    if !result.ends_with(eol) {
        result.push_str(eol);
    }
    Ok(result)
}

pub fn render_wslconfig(data: &WslConfigData) -> String {
    patch_wslconfig_preserving(&data.raw_content, data).unwrap_or_else(|_| data.raw_content.clone())
}

fn inspect_wsl() -> WslSnapshot {
    let cfg_path = wslconfig_path();
    let cfg_exists = cfg_path.exists();
    let raw = std::fs::read_to_string(&cfg_path).unwrap_or_default();
    let config = parse_wslconfig(&raw);

    let mut installed = false;
    let mut distros = Vec::new();
    let mut cmd = std::process::Command::new("wsl.exe");
    cmd.args(["--list", "--verbose"]).env("WSL_UTF8", "1");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    if let Ok(out) = cmd.output() {
        if out.status.code() == Some(0) {
            installed = true;
            let text = String::from_utf8_lossy(&out.stdout).replace('\0', "");
            for (idx, line) in text.lines().enumerate() {
                if idx == 0 {
                    continue; // header row: NAME STATE VERSION
                }
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let is_default = trimmed.starts_with('*');
                let rest = trimmed.trim_start_matches('*').trim();
                let parts: Vec<&str> = rest.split_whitespace().collect();
                if parts.len() >= 3 {
                    let version = parts[parts.len() - 1].to_string();
                    let state = parts[parts.len() - 2].to_string();
                    let name = parts[..parts.len() - 2].join(" ");
                    distros.push(WslDistro {
                        name,
                        state,
                        version,
                        is_default,
                    });
                }
            }
        } else {
            // Check if wsl.exe exists but has 0 distros
            let err_txt = String::from_utf8_lossy(&out.stdout);
            if !err_txt.is_empty() {
                installed = true;
            }
        }
    }

    WslSnapshot {
        installed,
        distros,
        config_path: cfg_path.display().to_string(),
        config_exists: cfg_exists,
        config,
    }
}

pub fn get_tweaks_snapshot() -> AppResult<TweaksSnapshot> {
    let user_raw = read_raw_path("user");
    let sys_raw = read_raw_path("system");
    Ok(TweaksSnapshot {
        user_path: parse_path_entries(&user_raw),
        system_path: parse_path_entries(&sys_raw),
        appearance: read_appearance_tweaks(),
        perf: read_system_perf_tweaks(),
        storage: inspect_storage(),
        wsl: inspect_wsl(),
    })
}

// ==================== Action Handlers ====================

pub struct TweaksPathSetAction;
impl ActionHandler for TweaksPathSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "tweaks.path.set".into(),
            module: "system".into(),
            title: "保存 PATH 环境变量".into(),
            description: "更新当前用户或系统全局 PATH 环境变量并广播刷新（自动备份原值可回滚）".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({
            "user": read_raw_path("user"),
            "system": read_raw_path("system"),
        }))
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let scope = match input["scope"].as_str().unwrap_or("user") {
            "system" => "system",
            _ => "user",
        };
        let entries: Vec<String> = input["entries"]
            .as_array()
            .ok_or_else(|| AppError::InvalidInput("缺少 entries 列表".into()))?
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
            .collect();
        if scope == "system" && entries.is_empty() {
            return Err(AppError::InvalidInput("禁止清空系统 PATH".into()));
        }
        let next = entries.join(";");
        if scope == "system" {
            validate_system_path_safe(&next)?;
        } else if next.len() > 32767 {
            return Err(AppError::InvalidInput("PATH 总长度不能超过 32767 字符".into()));
        }
        let before_opt = read_raw_path_opt(scope);
        let before = before_opt.clone().unwrap_or_default();
        let label = if scope == "system" { "系统 PATH" } else { "用户 PATH" };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("更新{label}（共 {} 条路径）", entries.len()),
            risk: if scope == "system" { RiskLevel::High } else { RiskLevel::Elevated },
            requires_elevation: scope == "system",
            changed: before != next,
            before: json!({ "scope": scope, "raw": before, "existed": before_opt.is_some() }),
            after: json!({ "scope": scope, "raw": next, "count": entries.len() }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let scope = match input["scope"].as_str().unwrap_or("user") {
            "system" => "system",
            _ => "user",
        };
        let entries: Vec<String> = input["entries"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let next = entries.join(";");
        if scope == "system" {
            validate_system_path_safe(&next)?;
        } else if next.len() > 32767 {
            return Err(AppError::InvalidInput("PATH 总长度不能超过 32767 字符".into()));
        }
        let used_elev = if scope == "system" {
            ctx.elevated.execute(ElevatedCommand::SetSystemPath { value: next.clone() })?;
            true
        } else {
            #[cfg(windows)]
            {
                use crate::core::win_util::reg;
                reg::write_string(RegHive::Hkcu, "Environment", "Path", &next, true, false)?;
                broadcast_setting_change("Environment");
            }
            false
        };
        let label = if scope == "system" { "系统 PATH" } else { "用户 PATH" };
        Ok((
            format!("已保存{label}（{} 条，新打开的终端立即生效）", entries.len()),
            json!({ "scope": scope, "count": entries.len() }),
            used_elev,
        ))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let scope = snap["scope"].as_str().unwrap_or("user");
        let existed = snap["existed"].as_bool().unwrap_or(true);
        let raw = snap["raw"]
            .as_str()
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少原 PATH 内容".into()))?;
        let used_elev = if scope == "system" {
            ctx.elevated.execute(ElevatedCommand::SetSystemPath {
                value: raw.to_string(),
            })?;
            true
        } else {
            #[cfg(windows)]
            {
                use crate::core::win_util::reg;
                if existed {
                    reg::write_string(RegHive::Hkcu, "Environment", "Path", raw, true, false)?;
                } else {
                    reg::delete_value(RegHive::Hkcu, "Environment", "Path", false)?;
                }
                broadcast_setting_change("Environment");
            }
            false
        };
        Ok((
            format!("已还原{}环境变量", if scope == "system" { "系统 PATH" } else { "用户 PATH" }),
            json!({ "scope": scope }),
            used_elev,
        ))
    }
}

pub struct TweaksAppearanceSetAction;
impl ActionHandler for TweaksAppearanceSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "tweaks.appearance.set".into(),
            module: "system".into(),
            title: "调整 Win11 外观与交互偏好".into(),
            description: "开关经典右键菜单、文件扩展名、隐藏文件、浅/深色主题与任务栏习惯".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(serde_json::to_value(read_appearance_tweaks())?)
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let key = input["key"]
            .as_str()
            .ok_or_else(|| AppError::InvalidInput("缺少 key".into()))?;
        let enabled = input["enabled"]
            .as_bool()
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled".into()))?;
        let cur = read_appearance_tweaks();
        let prev = match key {
            "classicContextMenu" => cur.classic_context_menu,
            "classicTerminalMenu" => cur.classic_terminal_menu,
            "modernMenuDemoteTopBar" => cur.modern_menu_demote_top_bar,
            "modernMenuMoveProperties" => cur.modern_menu_move_properties,
            "modernMenuShowMore" => cur.modern_menu_show_more,
            "modernMenuShowSendTo" => cur.modern_menu_show_sendto,
            "showFileExtensions" => cur.show_file_extensions,
            "showHiddenFiles" => cur.show_hidden_files,
            "appLightTheme" => cur.app_light_theme,
            "systemLightTheme" => cur.system_light_theme,
            "windowsThemeLight" => cur.app_light_theme && cur.system_light_theme,
            "taskbarAlignLeft" => cur.taskbar_align_left,
            "taskbarEndTask" => cur.taskbar_end_task,
            "explorerLaunchToPc" => cur.explorer_launch_to_pc,
            "explorerFullPath" => cur.explorer_full_path,
            "gameModeEnabled" => cur.game_mode_enabled,
            _ => return Err(AppError::InvalidInput(format!("不支持的外观项: {key}"))),
        };
        let force_repair = key == "classicContextMenu" && enabled && cur.classic_context_menu_partial;
        let restart_explorer = input["restartExplorer"].as_bool().unwrap_or(false);
        #[cfg(windows)]
        let (legacy_overridden, modern_26h2_overridden, prev_pref_raw) = {
            use crate::core::win_util::reg;
            let pref_rel = match key {
                "modernMenuDemoteTopBar" => Some("DemoteTopBar"),
                "modernMenuMoveProperties" => Some("MoveProperties"),
                "modernMenuShowMore" => Some("ShowMore"),
                "modernMenuShowSendTo" => Some(r"verbs\sendto"),
                _ => None,
            };
            let pref_raw = pref_rel.and_then(|rel| {
                reg::read_dword(
                    RegHive::Hkcu,
                    &format!(r"{CONTEXT_MENU_PREFS_KEY}\{rel}"),
                    "Enabled",
                    false,
                )
            });
            (
                has_empty_inproc_override(CLASSIC_MENU_INPROC),
                has_empty_inproc_override(CLASSIC_MENU_26H2_INPROC),
                pref_raw,
            )
        };
        #[cfg(not(windows))]
        let (legacy_overridden, modern_26h2_overridden, prev_pref_raw): (bool, bool, Option<u32>) =
            (false, false, None);

        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("{} {key}", if enabled { "开启" } else { "关闭" }),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed: prev != enabled || force_repair,
            before: json!({
                "key": key,
                "enabled": prev,
                "appLight": cur.app_light_theme,
                "sysLight": cur.system_light_theme,
                "legacyOverridden": legacy_overridden,
                "modern26h2Overridden": modern_26h2_overridden,
                "prevPrefRaw": prev_pref_raw,
                "restartExplorer": restart_explorer,
            }),
            after: json!({ "key": key, "enabled": enabled }),
        })
    }
    fn apply(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let key = input["key"].as_str().unwrap_or("");
        let enabled = input["enabled"].as_bool().unwrap_or(false);
        let restart_explorer = input["restartExplorer"].as_bool().unwrap_or(false);
        let label = write_appearance_tweak(key, enabled)?;
        let suffix = if restart_explorer {
            restart_explorer_safely()?;
            "并已自动刷新桌面"
        } else {
            ""
        };
        Ok((
            format!("已{}「{label}」{suffix}", if enabled { "开启" } else { "关闭" }),
            json!({ "key": key, "enabled": enabled, "restartedExplorer": restart_explorer }),
            false,
        ))
    }
    fn rollback(&self, snap: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let key = snap["key"].as_str().unwrap_or("");
        if key == "windowsThemeLight" {
            let app_l = snap["appLight"].as_bool().unwrap_or(true);
            let sys_l = snap["sysLight"].as_bool().unwrap_or(true);
            write_appearance_tweak("appLightTheme", app_l)?;
            write_appearance_tweak("systemLightTheme", sys_l)?;
            return Ok(("已还原 Windows 系统与应用主题".into(), snap.clone(), false));
        }
        #[cfg(windows)]
        if key == "classicContextMenu" && snap.get("legacyOverridden").is_some() {
            use crate::core::win_util::reg;
            let prev_leg = snap["legacyOverridden"].as_bool().unwrap_or(false);
            let prev_26h2 = snap["modern26h2Overridden"].as_bool().unwrap_or(false);
            if prev_leg {
                reg::write_string(RegHive::Hkcu, CLASSIC_MENU_INPROC, "", "", false, false)?;
            } else {
                reg::delete_tree(RegHive::Hkcu, CLASSIC_MENU_CLSID)?;
            }
            if prev_26h2 {
                reg::write_string(RegHive::Hkcu, CLASSIC_MENU_26H2_INPROC, "", "", false, false)?;
            } else {
                reg::delete_tree(RegHive::Hkcu, CLASSIC_MENU_26H2_CLSID)?;
            }
            if snap["restartExplorer"].as_bool().unwrap_or(true) {
                restart_explorer_safely()?;
            }
            return Ok((
                "已还原右键菜单引擎配置并刷新桌面".into(),
                snap.clone(),
                false,
            ));
        }
        #[cfg(windows)]
        if matches!(
            key,
            "modernMenuDemoteTopBar"
                | "modernMenuMoveProperties"
                | "modernMenuShowMore"
                | "modernMenuShowSendTo"
        ) && snap.get("prevPrefRaw").is_some()
        {
            use crate::core::win_util::reg;
            let rel = match key {
                "modernMenuDemoteTopBar" => "DemoteTopBar",
                "modernMenuMoveProperties" => "MoveProperties",
                "modernMenuShowMore" => "ShowMore",
                _ => r"verbs\sendto",
            };
            let subkey = format!(r"{CONTEXT_MENU_PREFS_KEY}\{rel}");
            if let Some(raw) = snap["prevPrefRaw"].as_u64() {
                reg::write_dword(RegHive::Hkcu, &subkey, "Enabled", raw as u32, false)?;
            } else {
                reg::delete_value(RegHive::Hkcu, &subkey, "Enabled", false)?;
            }
            broadcast_setting_change("ShellState");
            return Ok((format!("已还原「{key}」"), snap.clone(), false));
        }
        let prev = snap["enabled"].as_bool().unwrap_or(false);
        let label = write_appearance_tweak(key, prev)?;
        Ok((format!("已还原「{label}」"), json!({ "key": key, "enabled": prev }), false))
    }
}

pub struct TweaksPerfSetAction;
impl ActionHandler for TweaksPerfSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "tweaks.perf.set".into(),
            module: "system".into(),
            title: "调整显卡与游戏底层开关 (HAGS / MPO)".into(),
            description: "开关硬件加速 GPU 计划 (HAGS) 或禁用多平面叠加 (MPO，修复双屏/N卡闪屏黑屏)，支持一键回滚".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(serde_json::to_value(read_system_perf_tweaks())?)
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let key = input["key"]
            .as_str()
            .ok_or_else(|| AppError::InvalidInput("缺少 key".into()))?;
        let enabled = input["enabled"]
            .as_bool()
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled".into()))?;
        let cur = read_system_perf_tweaks();
        let (prev, label) = match key {
            "hagsEnabled" => (cur.hags_enabled, "硬件加速 GPU 计划 (HAGS)"),
            "mpoDisabled" => (cur.mpo_disabled, "禁用多平面叠加 (MPO 防闪屏)"),
            _ => return Err(AppError::InvalidInput(format!("不支持的性能微调项: {key}"))),
        };
        #[cfg(windows)]
        let prev_existed = {
            use crate::core::win_util::reg;
            match key {
                "hagsEnabled" => reg::read_dword(RegHive::Hklm, GRAPHICS_DRIVERS_KEY, "HwSchMode", false).is_some(),
                "mpoDisabled" => reg::read_dword(RegHive::Hklm, DWM_KEY, "OverlayTestMode", false).is_some(),
                _ => true,
            }
        };
        #[cfg(not(windows))]
        let prev_existed = true;
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("{}「{label}」（重启电脑后生效）", if enabled { "开启" } else { "关闭" }),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            changed: prev != enabled,
            before: json!({ "key": key, "enabled": prev, "existed": prev_existed }),
            after: json!({ "key": key, "enabled": enabled }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let key = input["key"].as_str().unwrap_or("");
        let enabled = input["enabled"].as_bool().unwrap_or(false);
        let label = match key {
            "hagsEnabled" => "硬件加速 GPU 计划 (HAGS)",
            "mpoDisabled" => "禁用多平面叠加 (MPO 防闪屏)",
            _ => return Err(AppError::InvalidInput(format!("不支持的性能微调项: {key}"))),
        };
        ctx.elevated.execute(ElevatedCommand::SetSystemTweak {
            key: key.into(),
            value: json!({ "enabled": enabled }),
        })?;
        Ok((
            format!("已{}「{label}」（重启电脑后生效）", if enabled { "开启" } else { "关闭" }),
            json!({ "key": key, "enabled": enabled }),
            true,
        ))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let key = snap["key"].as_str().unwrap_or("");
        let prev = snap["enabled"].as_bool().unwrap_or(false);
        let existed = snap["existed"].as_bool().unwrap_or(true);
        ctx.elevated.execute(ElevatedCommand::SetSystemTweak {
            key: key.into(),
            value: json!({ "enabled": prev, "delete": !existed }),
        })?;
        Ok((format!("已还原 {key}（重启后生效）"), json!({ "key": key, "enabled": prev }), true))
    }
}

pub struct TweaksExplorerRestartAction;
impl ActionHandler for TweaksExplorerRestartAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "tweaks.explorer.restart".into(),
            module: "system".into(),
            title: "重启桌面与资源管理器".into(),
            description: "安全重启 explorer.exe，使经典右键菜单或任务栏改动立刻生效".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: false,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }
    fn preview(&self, _input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: "重启 Windows 资源管理器 (explorer.exe)".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed: true,
            before: json!({}),
            after: json!({ "restarted": true }),
        })
    }
    fn apply(&self, _input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        restart_explorer_safely()?;
        Ok(("已安全重启桌面与资源管理器".into(), json!({ "restarted": true }), false))
    }
}

pub struct TweaksStorageCleanAction;
impl ActionHandler for TweaksStorageCleanAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "tweaks.storage.clean".into(),
            module: "system".into(),
            title: "清理系统临时缓存 / 回收站".into(),
            description: "清理用户临时目录、回收站、系统临时目录或 Windows 更新缓存（自动跳过占用文件）".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: false,
            reversible: false,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let target = input["target"].as_str().unwrap_or("");
        let (label, elev) = match target {
            "user_temp" => ("用户临时文件 (%TEMP%)", false),
            "recycle_bin" => ("Windows 回收站", false),
            "windows_temp" => ("系统临时目录", true),
            "wu_cache" => ("Windows 更新下载缓存", true),
            _ => return Err(AppError::InvalidInput("不支持的清理目标".into())),
        };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("清理 {label}"),
            risk: if elev { RiskLevel::Elevated } else { RiskLevel::Safe },
            requires_elevation: elev,
            changed: true,
            before: json!({ "target": target }),
            after: json!({ "target": target, "cleaned": true }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let target = input["target"].as_str().unwrap_or("");
        match target {
            "user_temp" => {
                let (freed, removed, skipped) = clean_dir_contents(&std::env::temp_dir());
                let mb = freed as f64 / (1024.0 * 1024.0);
                Ok((
                    format!("已清理用户临时文件：释放 {mb:.1} MB（删除 {removed} 项，跳过占用 {skipped} 项）"),
                    json!({ "freedBytes": freed, "removed": removed, "skipped": skipped }),
                    false,
                ))
            }
            "recycle_bin" => {
                #[cfg(windows)]
                {
                    use windows::core::PCWSTR;
                    use windows::Win32::Foundation::HWND;
                    use windows::Win32::UI::Shell::{
                        SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND,
                    };
                    let (before_b, _) = query_recycle_bin();
                    if let Err(e) = unsafe {
                        SHEmptyRecycleBinW(
                            HWND::default(),
                            PCWSTR::null(),
                            SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
                        )
                    } {
                        // Windows returns E_UNEXPECTED (0x8000FFFF) when the Recycle Bin is already empty.
                        if (e.code().0 as u32) != 0x8000_FFFF {
                            return Err(AppError::System(format!("清空回收站失败: {e}")));
                        }
                    }
                    let mb = before_b as f64 / (1024.0 * 1024.0);
                    Ok((
                        format!("已清空回收站（约释放 {mb:.1} MB）"),
                        json!({ "freedBytes": before_b }),
                        false,
                    ))
                }
                #[cfg(not(windows))]
                Err(AppError::System("仅支持 Windows".into()))
            }
            "windows_temp" | "wu_cache" => {
                let res = ctx.elevated.execute(ElevatedCommand::CleanStorageTarget {
                    target: target.to_string(),
                })?;
                let freed = res["freedBytes"].as_u64().unwrap_or(0);
                let removed = res["removed"].as_u64().unwrap_or(0);
                let mb = freed as f64 / (1024.0 * 1024.0);
                let lbl = if target == "windows_temp" { "系统临时目录" } else { "Windows 更新缓存" };
                Ok((
                    format!("已清理{lbl}：释放 {mb:.1} MB（删除 {removed} 项）"),
                    res,
                    true,
                ))
            }
            _ => Err(AppError::InvalidInput("不支持的清理目标".into())),
        }
    }
}

pub struct TweaksWslShutdownAction;
impl ActionHandler for TweaksWslShutdownAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "tweaks.wsl.shutdown".into(),
            module: "system".into(),
            title: "关闭全部 WSL2 发行版并释放内存".into(),
            description: "执行 wsl --shutdown 停止 Linux 子系统轻量虚拟机，立即回收 vmmem 内存".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: false,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }
    fn preview(&self, _input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: "执行 wsl --shutdown 释放 WSL2 内存".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed: true,
            before: json!({}),
            after: json!({ "shutdown": true }),
        })
    }
    fn apply(&self, _input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let out = run_hidden_oem("wsl.exe", &["--shutdown"])?;
        if out.code != 0 {
            return Err(AppError::System(format!(
                "执行 wsl --shutdown 失败: {} {}",
                out.stdout.trim(),
                out.stderr.trim()
            )));
        }
        Ok(("已关闭所有运行中的 WSL2 实例，内存将很快释放".into(), json!({ "shutdown": true }), false))
    }
}

pub struct TweaksWslConfigSaveAction;
impl ActionHandler for TweaksWslConfigSaveAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "tweaks.wsl.config.save".into(),
            module: "system".into(),
            title: "保存 .wslconfig 配置".into(),
            description: "备份并更新 %USERPROFILE%\\.wslconfig（内存/CPU 上限、自动内存回收与网络模式）".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        let p = wslconfig_path_checked()?;
        let existed = p.exists();
        let content = std::fs::read_to_string(&p).unwrap_or_default();
        Ok(json!({ "existed": existed, "content": content }))
    }
    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let before = self.read_state(ctx)?;
        let old = before["content"].as_str().unwrap_or("");
        let next = if let Some(raw) = input["rawContent"].as_str() {
            if raw.len() > 256 * 1024 || raw.contains('\0') {
                return Err(AppError::InvalidInput(".wslconfig 内容过大或包含非法 NUL 字符".into()));
            }
            raw.to_string()
        } else {
            let cfg: WslConfigData = serde_json::from_value(input["config"].clone())?;
            patch_wslconfig_preserving(old, &cfg)?
        };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: "保存 .wslconfig 虚拟机资源配置".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed: old != next || !before["existed"].as_bool().unwrap_or(false),
            before,
            after: json!({ "content": next }),
        })
    }
    fn apply(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let p = wslconfig_path_checked()?;
        let existing = std::fs::read_to_string(&p).unwrap_or_default();
        let next = if let Some(raw) = input["rawContent"].as_str() {
            if raw.len() > 256 * 1024 || raw.contains('\0') {
                return Err(AppError::InvalidInput(".wslconfig 内容过大或包含非法 NUL 字符".into()));
            }
            raw.to_string()
        } else {
            let cfg: WslConfigData = serde_json::from_value(input["config"].clone())?;
            patch_wslconfig_preserving(&existing, &cfg)?
        };
        crate::core::win_util::atomic_write_str(&p, &next)?;
        Ok((
            "已保存 .wslconfig（保留其余自定义配置；点击「关闭 WSL2 释放内存」后下次启动生效）".into(),
            json!({ "path": p.display().to_string(), "bytes": next.len() }),
            false,
        ))
    }
    fn rollback(&self, snap: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let p = wslconfig_path_checked()?;
        if snap["existed"].as_bool().unwrap_or(false) {
            let prev = snap["content"].as_str().unwrap_or("");
            crate::core::win_util::atomic_write_str(&p, prev)?;
        } else if p.exists() && !crate::core::win_util::is_reparse_point_or_symlink(&p) {
            let _ = std::fs::remove_file(&p);
        }
        Ok(("已还原 .wslconfig 文件".into(), snap.clone(), false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_dedupe_detection() {
        let entries = parse_path_entries(r"C:\Windows;c:\windows\;C:\NonExistent_XYZ_12345");
        assert_eq!(entries.len(), 3);
        assert!(!entries[0].is_duplicate);
        assert!(entries[1].is_duplicate);
        assert!(!entries[2].exists);
    }

    #[test]
    fn wslconfig_roundtrip() {
        let src = "[wsl2]\nmemory=8GB\nprocessors=6\nswap=2GB\nnetworkingMode=mirrored\ndnsTunneling=true\n[experimental]\nautoMemoryReclaim=gradual\nsparseVhd=true\n";
        let parsed = parse_wslconfig(src);
        assert_eq!(parsed.memory, "8GB");
        assert_eq!(parsed.processors, "6");
        assert_eq!(parsed.networking_mode, "mirrored");
        assert_eq!(parsed.auto_memory_reclaim, "gradual");
        assert!(parsed.sparse_vhd);
        let rendered = render_wslconfig(&parsed);
        let again = parse_wslconfig(&rendered);
        assert_eq!(again.memory, "8GB");
        assert_eq!(again.auto_memory_reclaim, "gradual");
    }

    #[test]
    fn classic_menu_state_detects_win11_26h2_partial_override() {
        // Legacy Win11 (21H2–25H2): single CLSID suffices
        assert_eq!(evaluate_classic_menu_state(false, true, false), (true, false));
        assert_eq!(evaluate_classic_menu_state(false, false, false), (false, false));
        // Win11 26H2 (Build 26300+): requires BOTH 86ca1aa0 and 51668040
        assert_eq!(evaluate_classic_menu_state(true, true, false), (false, true));
        assert_eq!(evaluate_classic_menu_state(true, false, true), (false, true));
        assert_eq!(evaluate_classic_menu_state(true, true, true), (true, false));
        assert_eq!(evaluate_classic_menu_state(true, false, false), (false, false));
    }

    #[test]
    fn classic_terminal_command_guards_drive_root_backslash() {
        let cmd = build_classic_terminal_command();
        assert!(cmd.contains("wt.exe"));
        assert!(cmd.contains(r#"-d "%V.""#));
    }

    #[test]
    fn wslconfig_ini_patcher_preserves_unknown_keys_sections_and_comments() {
        let existing = "\
# Custom header comment
[wsl2]
# Keep my memory comment
memory=4GB
nestedVirtualization=true
kernel=C:\\wsl\\bzImage
localhostForwarding=true

[experimental]
autoMemoryReclaim=gradual
hostAddressLoopback=true

[boot]
systemd=true

[interop]
appendWindowsPath=false
";
        let mut cfg = parse_wslconfig(existing);
        cfg.memory = "12GB".into();
        cfg.processors = "8".into();
        cfg.networking_mode = "mirrored".into();
        cfg.auto_memory_reclaim = "dropcache".into();
        cfg.sparse_vhd = true;

        let patched = patch_wslconfig_preserving(existing, &cfg).unwrap();
        assert!(patched.contains("# Custom header comment"));
        assert!(patched.contains("# Keep my memory comment"));
        assert!(patched.contains("memory=12GB"));
        assert!(!patched.contains("memory=4GB"));
        assert!(patched.contains("processors=8"));
        assert!(patched.contains("nestedVirtualization=true"));
        assert!(patched.contains("kernel=C:\\wsl\\bzImage"));
        assert!(patched.contains("localhostForwarding=true"));
        assert!(patched.contains("autoMemoryReclaim=dropcache"));
        assert!(patched.contains("sparseVhd=true"));
        assert!(patched.contains("hostAddressLoopback=true"));
        assert!(patched.contains("[boot]\nsystemd=true"));
        assert!(patched.contains("[interop]\nappendWindowsPath=false"));
    }

    #[test]
    fn wslconfig_validation_rejects_injection_and_bad_values() {
        let base = parse_wslconfig("[wsl2]\nmemory=8GB\nprocessors=4\n");
        let mut bad_nl = base.clone();
        bad_nl.memory = "8GB\nkernel=evil.bin".into();
        assert!(validate_wslconfig(&bad_nl).is_err());

        let mut bad_procs = base.clone();
        bad_procs.processors = "0".into();
        assert!(validate_wslconfig(&bad_procs).is_err());

        let mut bad_mem = base.clone();
        bad_mem.memory = "8PB".into();
        assert!(validate_wslconfig(&bad_mem).is_err());

        let mut bad_net = base.clone();
        bad_net.networking_mode = "evil".into();
        assert!(validate_wslconfig(&bad_net).is_err());

        let mut bad_reclaim = base;
        bad_reclaim.auto_memory_reclaim = "invalid".into();
        assert!(validate_wslconfig(&bad_reclaim).is_err());
    }

    #[test]
    fn system_path_validator_requires_system32() {
        assert!(validate_system_path_safe(r"%SystemRoot%\system32;%SystemRoot%").is_ok());
        assert!(validate_system_path_safe(r"C:\Windows\System32;C:\Tools").is_ok());
        assert!(validate_system_path_safe(r"C:\Tools;D:\Bin").is_err());
        assert!(validate_system_path_safe("").is_err());
    }

    #[test]
    fn clean_dir_contents_rejects_drive_root_and_empty_path() {
        assert_eq!(clean_dir_contents(Path::new("")), (0, 0, 0));
        assert_eq!(clean_dir_contents(Path::new("relative_dir")), (0, 0, 0));
        assert_eq!(clean_dir_contents(Path::new(r"C:\")), (0, 0, 0));
    }
}
