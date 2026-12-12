use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::core::actions::{ActionHandler, ElevatedExecutor, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::startup_meta::{enrich_startup_item, enrich_startup_item_with_name};
use crate::core::types::{
    ActionPreview, ActionSpec, ElevatedCommand, RegHive, RiskLevel, StartupInventory, StartupItem,
    StartupSource,
};
use crate::core::win_util::{
    bytes_to_hex, encode_utf16_le_bom, extract_target_path, hex_to_bytes,
    is_startup_approved_enabled, make_startup_approved_bytes, run_hidden_oem, run_powershell_utf8,
    validate_safe_name, xml_escape,
};

pub const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const RUN_ONCE_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
pub const POLICY_RUN_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run";
pub const APPROVED_RUN: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
pub const APPROVED_RUN32: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32";
pub const APPROVED_FOLDER: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";
const UWP_APP_DATA: &str =
    r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";
#[cfg(windows)]
const UWP_REPO_PACKAGES: &str =
    r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";

const UWP_SYSTEM_SUBKEYS: &[&str] = &[
    "HAM",
    "PSR",
    "Schemas",
    "SplashScreen",
    "ApplicationFrame",
    "PersistedTitleBarData",
    "StartupTask",
];

pub fn is_allowed_run_subkey(subkey: &str) -> bool {
    subkey.eq_ignore_ascii_case(RUN_SUBKEY)
        || subkey.eq_ignore_ascii_case(RUN_ONCE_SUBKEY)
        || subkey.eq_ignore_ascii_case(POLICY_RUN_SUBKEY)
}

fn is_uwp_system_subkey(name: &str) -> bool {
    UWP_SYSTEM_SUBKEYS
        .iter()
        .any(|s| name.eq_ignore_ascii_case(s))
}

/// Validates a UWP/MSIX `StartupTask` registry subkey under `HKCU\...\AppModel\SystemAppData`.
/// Accepts both the standard Windows 10/11 layout (`<PFN>\<TaskId>`) and legacy `<PFN>\StartupTask\<TaskId>`.
pub fn validate_uwp_task_key(raw_key: &str) -> AppResult<()> {
    let trimmed = raw_key.trim();
    if trimmed.len() > 512 || trimmed.contains("..") || trimmed.contains('/') || trimmed.chars().any(char::is_control) {
        return Err(AppError::InvalidInput("非法 UWP StartupTask 注册表路径".into()));
    }
    let Some(rest) = trimmed
        .strip_prefix(UWP_APP_DATA)
        .and_then(|s| s.strip_prefix('\\'))
    else {
        return Err(AppError::InvalidInput("非法 UWP StartupTask 注册表路径".into()));
    };
    let parts: Vec<&str> = rest.split('\\').collect();
    let valid_seg = |s: &str| !s.is_empty() && s != "." && s != "..";
    let ok = match parts.as_slice() {
        [pfn, task] => valid_seg(pfn) && valid_seg(task) && !is_uwp_system_subkey(task),
        [pfn, mid, task] => {
            valid_seg(pfn) && mid.eq_ignore_ascii_case("StartupTask") && valid_seg(task)
        }
        _ => false,
    };
    if !ok {
        return Err(AppError::InvalidInput("非法 UWP StartupTask 注册表路径".into()));
    }
    Ok(())
}

pub fn is_allowed_approved_subkey(subkey: &str) -> bool {
    subkey.eq_ignore_ascii_case(APPROVED_RUN)
        || subkey.eq_ignore_ascii_case(APPROVED_RUN32)
        || subkey.eq_ignore_ascii_case(APPROVED_FOLDER)
}

pub fn user_startup_dir() -> Option<PathBuf> {
    std::env::var("APPDATA")
        .ok()
        .map(|p| PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs\Startup"))
}

pub fn common_startup_dir() -> Option<PathBuf> {
    std::env::var("ProgramData")
        .ok()
        .map(|p| PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs\Startup"))
}

pub fn validate_single_filename(name: &str) -> AppResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.eq_ignore_ascii_case("desktop.ini")
        || trimmed.contains(['\\', '/', ':'])
        || trimmed.chars().any(char::is_control)
    {
        return Err(AppError::InvalidInput(format!("非法启动目录文件名: {name}")));
    }
    Ok(trimmed.to_string())
}

/// Critical Windows scheduled tasks that must never be disabled or deleted (case-insensitive).
pub const PROTECTED_SCHEDULED_TASKS: &[&str] = &[
    r"\microsoft\windows\textservicesframework\msctfmonitor",
    r"\microsoft\windows\windows defender\windows defender scheduled scan",
    r"\microsoft\windows\windows defender\windows defender verification",
    r"\microsoft\windows\windows defender\windows defender cleanup",
    r"\microsoft\windows\windows defender\windows defender cache maintenance",
    r"\microsoft\windows\plug and play\device install group policy",
    r"\microsoft\windows\shell\createobjecttask",
    r"\microsoft\windows\registry\regidlebackup",
    r"\microsoft\windows\time synchronization\synchronizetime",
    r"\microsoft\windows\time synchronization\forcesynchronizetime",
    r"\microsoft\windows\memorydiagnostic\processmemorydiagnosticevents",
    r"\microsoft\windows\windowsupdate\scheduled start",
    r"\microsoft\windows\systemrestore\sr",
    r"\microsoft\windows\chkdsk\proactivescan",
    r"\microsoft\windows\wininit\proxy",
    r"\microsoft\windows\tpm\tpm-maintenance",
    r"\microsoft\windows\tpm\tpm-hasc",
    r"\microsoft\windows\license manager\tempsignedlicenseexchange",
    r"\microsoft\windows\appxdeploymentclient\pre-staged app cleanup",
    r"\microsoft\windows\languagecomponentsinstaller\installation",
];

pub fn is_microsoft_windows_task(task_path: &str) -> bool {
    let lower = task_path.trim().to_ascii_lowercase();
    lower.starts_with(r"\microsoft\windows\")
}

pub fn is_protected_scheduled_task(task_path: &str) -> bool {
    let lower = task_path.trim().to_ascii_lowercase();
    PROTECTED_SCHEDULED_TASKS.iter().any(|&p| p == lower)
}

/// Parses `<Settings>..<Enabled>true|false</Enabled>..</Settings>` from Task Scheduler XML,
/// ignoring `<Enabled>` tags inside `<Triggers>` so multi-trigger tasks are never misclassified.
pub fn parse_task_settings_enabled_from_xml(xml: &str) -> Option<bool> {
    let lower = xml.to_ascii_lowercase();
    let settings_start = lower.find("<settings>")?;
    let rest = &lower[settings_start..];
    let settings_end = rest.find("</settings>")?;
    let block = &rest[..settings_end];
    if let Some(pos) = block.find("<enabled>") {
        let after = &block[pos + "<enabled>".len()..];
        let close = after.find("</enabled>")?;
        let val = after[..close].trim();
        return match val {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        };
    }
    // Per Task Scheduler XML schema, `<Settings>` without explicit `<Enabled>` defaults to true.
    Some(true)
}

#[cfg(windows)]
fn query_task_enabled_com(task_path: &str) -> Option<bool> {
    use windows::core::{BSTR, VARIANT};
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::System::TaskScheduler::{
        ITaskFolder, ITaskService, TaskScheduler, TASK_STATE_DISABLED,
    };

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let should_uninit = if hr.is_ok() {
        true
    } else if hr == RPC_E_CHANGED_MODE {
        false
    } else {
        return None;
    };
    let _com = ComGuard(should_uninit);

    let svc: ITaskService =
        unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let empty = VARIANT::default();
    unsafe { svc.Connect(&empty, &empty, &empty, &empty) }.ok()?;

    let (folder_path, task_name) = match task_path.rsplit_once('\\') {
        Some(("", name)) => (r"\", name),
        Some((dir, name)) => (dir, name),
        None => return None,
    };
    if task_name.is_empty() {
        return None;
    }
    let folder: ITaskFolder = unsafe { svc.GetFolder(&BSTR::from(folder_path)) }.ok()?;
    let task = unsafe { folder.GetTask(&BSTR::from(task_name)) }.ok()?;
    let enabled_prop = unsafe { task.Enabled() }.ok()?.as_bool();
    let state = unsafe { task.State() }.ok()?;
    Some(enabled_prop && state != TASK_STATE_DISABLED)
}

/// Queries the real enabled state of a Windows Scheduled Task via COM `ITaskService`, falling back
/// to un-elevated XML `<Settings><Enabled>` parse and finally elevated `export_xml` if needed.
pub(crate) fn query_scheduled_task_enabled(
    task_path: &str,
    elevated: Option<&dyn ElevatedExecutor>,
) -> AppResult<bool> {
    let tn = validate_task_path(task_path)?;
    #[cfg(windows)]
    if let Some(en) = query_task_enabled_com(&tn) {
        return Ok(en);
    }
    if let Ok(out) = run_hidden_oem("schtasks.exe", &["/Query", "/TN", &tn, "/XML"]) {
        if out.code == 0 {
            if let Some(en) = parse_task_settings_enabled_from_xml(&out.stdout) {
                return Ok(en);
            }
        }
    }
    if let Some(exec) = elevated {
        let val = exec.execute(ElevatedCommand::ScheduledTaskOp {
            op: "export_xml".into(),
            task_path: tn.clone(),
            xml_content: None,
        })?;
        if let Some(xml) = val.get("xml").and_then(Value::as_str) {
            if let Some(en) = parse_task_settings_enabled_from_xml(xml) {
                return Ok(en);
            }
        }
    }
    Err(AppError::System(format!(
        "无法读取计划任务 {tn} 的当前启用状态（可能需要管理员权限）"
    )))
}

/// Checks if a scheduled task currently exists and returns its XML (trying un-elevated first,
/// then elevated `export_xml`). Returns `Err` if the task exists or cannot be read.
pub(crate) fn export_scheduled_task_xml(
    task_path: &str,
    elevated: &dyn ElevatedExecutor,
) -> AppResult<String> {
    let tn = validate_task_path(task_path)?;
    if let Ok(out) = run_hidden_oem("schtasks.exe", &["/Query", "/TN", &tn, "/XML"]) {
        if out.code == 0 && !out.stdout.trim().is_empty() {
            return Ok(out.stdout);
        }
    }
    let val = elevated.execute(ElevatedCommand::ScheduledTaskOp {
        op: "export_xml".into(),
        task_path: tn.clone(),
        xml_content: None,
    })?;
    let xml = val
        .get("xml")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            AppError::System(format!(
                "无法导出计划任务 {tn} 的 XML 备份，已中止删除以保障可回滚"
            ))
        })?;
    Ok(xml.to_string())
}

/// Best-effort read of an existing task's XML (returns `Ok(Some(xml))` if it exists, `Ok(None)` if not found).
pub(crate) fn try_export_existing_task_xml(
    task_path: &str,
    elevated: Option<&dyn ElevatedExecutor>,
) -> Option<String> {
    let tn = validate_task_path(task_path).ok()?;
    if let Ok(out) = run_hidden_oem("schtasks.exe", &["/Query", "/TN", &tn, "/XML"]) {
        if out.code == 0 && !out.stdout.trim().is_empty() {
            return Some(out.stdout);
        }
    }
    if let Some(exec) = elevated {
        if let Ok(val) = exec.execute(ElevatedCommand::ScheduledTaskOp {
            op: "export_xml".into(),
            task_path: tn,
            xml_content: None,
        }) {
            if let Some(xml) = val.get("xml").and_then(Value::as_str).filter(|s| !s.trim().is_empty())
            {
                return Some(xml.to_string());
            }
        }
    }
    None
}

pub fn validate_task_path(path: &str) -> AppResult<String> {
    let t = path.trim();
    if !t.starts_with('\\')
        || t.len() < 2
        || t.len() > 260
        || t.contains("..")
        || t.chars().any(char::is_control)
    {
        return Err(AppError::InvalidInput(format!("非法计划任务路径: {path}")));
    }
    Ok(t.to_string())
}

fn source_label(src: StartupSource) -> &'static str {
    match src {
        StartupSource::HkcuRun => "注册表 · 当前用户 Run",
        StartupSource::HkcuRunOnce => "注册表 · 当前用户 RunOnce",
        StartupSource::HkcuRunWow64 => "注册表 · 当前用户 32位 Run",
        StartupSource::HkcuRunOnceWow64 => "注册表 · 当前用户 32位 RunOnce",
        StartupSource::HkcuPolicyRun => "组策略 · 当前用户 Run",
        StartupSource::HklmRun => "注册表 · 所有用户 Run",
        StartupSource::HklmRunOnce => "注册表 · 所有用户 RunOnce",
        StartupSource::HklmRunWow64 => "注册表 · 32位 WOW64 Run",
        StartupSource::HklmRunOnceWow64 => "注册表 · 32位 WOW64 RunOnce",
        StartupSource::HklmPolicyRun => "组策略 · 所有用户 Run",
        StartupSource::FolderUser => "启动文件夹 · 当前用户",
        StartupSource::FolderCommon => "启动文件夹 · 所有用户",
        StartupSource::ScheduledTask => "任务计划程序",
        StartupSource::UwpTask => "UWP / MSIX 应用",
    }
}

fn source_key(src: StartupSource) -> &'static str {
    match src {
        StartupSource::HkcuRun => "hkcu_run",
        StartupSource::HkcuRunOnce => "hkcu_run_once",
        StartupSource::HkcuRunWow64 => "hkcu_run_wow64",
        StartupSource::HkcuRunOnceWow64 => "hkcu_run_once_wow64",
        StartupSource::HkcuPolicyRun => "hkcu_policy_run",
        StartupSource::HklmRun => "hklm_run",
        StartupSource::HklmRunOnce => "hklm_run_once",
        StartupSource::HklmRunWow64 => "hklm_run_wow64",
        StartupSource::HklmRunOnceWow64 => "hklm_run_once_wow64",
        StartupSource::HklmPolicyRun => "hklm_policy_run",
        StartupSource::FolderUser => "folder_user",
        StartupSource::FolderCommon => "folder_common",
        StartupSource::ScheduledTask => "scheduled_task",
        StartupSource::UwpTask => "uwp_task",
    }
}

fn parse_source(s: &str) -> AppResult<StartupSource> {
    match s {
        "hkcu_run" => Ok(StartupSource::HkcuRun),
        "hkcu_run_once" => Ok(StartupSource::HkcuRunOnce),
        "hkcu_run_wow64" => Ok(StartupSource::HkcuRunWow64),
        "hkcu_run_once_wow64" => Ok(StartupSource::HkcuRunOnceWow64),
        "hkcu_policy_run" => Ok(StartupSource::HkcuPolicyRun),
        "hklm_run" => Ok(StartupSource::HklmRun),
        "hklm_run_once" => Ok(StartupSource::HklmRunOnce),
        "hklm_run_wow64" => Ok(StartupSource::HklmRunWow64),
        "hklm_run_once_wow64" => Ok(StartupSource::HklmRunOnceWow64),
        "hklm_policy_run" => Ok(StartupSource::HklmPolicyRun),
        "folder_user" => Ok(StartupSource::FolderUser),
        "folder_common" => Ok(StartupSource::FolderCommon),
        "scheduled_task" => Ok(StartupSource::ScheduledTask),
        "uwp_task" => Ok(StartupSource::UwpTask),
        _ => Err(AppError::InvalidInput(format!("未知启动项来源: {s}"))),
    }
}

fn registry_source_meta(src: StartupSource) -> Option<(RegHive, &'static str, bool, Option<&'static str>)> {
    match src {
        StartupSource::HkcuRun => Some((RegHive::Hkcu, RUN_SUBKEY, false, Some(APPROVED_RUN))),
        StartupSource::HkcuRunOnce => Some((RegHive::Hkcu, RUN_ONCE_SUBKEY, false, None)),
        StartupSource::HkcuRunWow64 => Some((RegHive::Hkcu, RUN_SUBKEY, true, Some(APPROVED_RUN32))),
        StartupSource::HkcuRunOnceWow64 => Some((RegHive::Hkcu, RUN_ONCE_SUBKEY, true, None)),
        StartupSource::HkcuPolicyRun => Some((RegHive::Hkcu, POLICY_RUN_SUBKEY, false, None)),
        StartupSource::HklmRun => Some((RegHive::Hklm, RUN_SUBKEY, false, Some(APPROVED_RUN))),
        StartupSource::HklmRunOnce => Some((RegHive::Hklm, RUN_ONCE_SUBKEY, false, None)),
        StartupSource::HklmRunWow64 => Some((RegHive::Hklm, RUN_SUBKEY, true, Some(APPROVED_RUN32))),
        StartupSource::HklmRunOnceWow64 => Some((RegHive::Hklm, RUN_ONCE_SUBKEY, true, None)),
        StartupSource::HklmPolicyRun => Some((RegHive::Hklm, POLICY_RUN_SUBKEY, false, None)),
        _ => None,
    }
}

/// Scans all Windows startup locations (Registry Run/RunOnce/WOW64/Policy, Startup Folders,
/// MSIX/UWP StartupTasks, and Task Scheduler Logon/Boot tasks) and merges `StartupApproved` states.
pub fn list_startup_items(include_system_tasks: bool) -> AppResult<StartupInventory> {
    // Launch Task Scheduler scan concurrently while registry/folder/UWP lookups execute locally.
    let task_handle =
        std::thread::spawn(move || scan_startup_scheduled_tasks(include_system_tasks));
    let mut items = Vec::new();

    #[cfg(windows)]
    {
        use crate::core::win_util::reg;

        // 1-3. Registry Run, RunOnce & Explorer Policy Run
        // Note: HKCU\Software\Microsoft\Windows\CurrentVersion\Run is a shared (non-redirected)
        // registry key on 64-bit Windows, so WOW6432Node scanning is strictly limited to HKLM.
        let reg_sources = [
            (StartupSource::HkcuRun, "HKCU\\...\\Run"),
            (StartupSource::HkcuRunOnce, "HKCU\\...\\RunOnce"),
            (StartupSource::HkcuPolicyRun, "HKCU\\...\\Policies\\Explorer\\Run"),
            (StartupSource::HklmRun, "HKLM\\...\\Run"),
            (StartupSource::HklmRunOnce, "HKLM\\...\\RunOnce"),
            (StartupSource::HklmRunWow64, "HKLM\\WOW6432Node\\...\\Run"),
            (StartupSource::HklmRunOnceWow64, "HKLM\\WOW6432Node\\...\\RunOnce"),
            (StartupSource::HklmPolicyRun, "HKLM\\...\\Policies\\Explorer\\Run"),
        ];

        for (src, loc_label) in reg_sources {
            let Some((hive, subkey, wow64, approved_key)) = registry_source_meta(src) else {
                continue;
            };
            let values = reg::enum_string_values(hive, subkey, wow64);
            for entry in values {
                let enabled = match approved_key {
                    Some(ak) => reg::read_binary(hive, ak, &entry.name, false)
                        .map(|b| is_startup_approved_enabled(&b))
                        .unwrap_or(true),
                    None => true,
                };
                let (target_path, target_exists) = extract_target_path(&entry.value);
                let meta = enrich_startup_item(
                    &entry.name,
                    loc_label,
                    &entry.value,
                    target_path.as_deref(),
                    target_exists,
                    false,
                    None,
                );
                items.push(StartupItem {
                    id: format!("{}:{}", source_key(src), entry.name),
                    name: entry.name.clone(),
                    display_name: meta.display_name,
                    friendly_desc: meta.friendly_desc,
                    category: meta.category,
                    advice: meta.advice,
                    advice_label: meta.advice_label,
                    source: src,
                    source_label: source_label(src).to_string(),
                    command: entry.value,
                    target_path,
                    target_exists,
                    enabled,
                    requires_elevation: hive == RegHive::Hklm,
                    location: loc_label.to_string(),
                    publisher_or_author: meta.publisher,
                    trigger_info: Some(match src {
                        StartupSource::HkcuRunOnce
                        | StartupSource::HkcuRunOnceWow64
                        | StartupSource::HklmRunOnce
                        | StartupSource::HklmRunOnceWow64 => "下次登录执行一次".into(),
                        StartupSource::HkcuPolicyRun | StartupSource::HklmPolicyRun => {
                            "登录时（组策略）".into()
                        }
                        _ => "登录时".into(),
                    }),
                    delay: None,
                    run_elevated: false,
                    is_system_task: false,
                    can_toggle: approved_key.is_some(),
                    can_delete: true,
                    raw_key: subkey.to_string(),
                    raw_name: entry.name,
                });
            }
        }

        // 4. Startup Folders (User & All Users)
        let folder_defs = [
            (StartupSource::FolderUser, user_startup_dir(), RegHive::Hkcu, "shell:startup"),
            (StartupSource::FolderCommon, common_startup_dir(), RegHive::Hklm, "shell:common startup"),
        ];
        for (src, dir_opt, hive, loc_label) in folder_defs {
            let Some(dir) = dir_opt else { continue };
            let Ok(rd) = fs::read_dir(&dir) else { continue };
            for ent in rd.flatten() {
                let path = ent.path();
                if !path.is_file() {
                    continue;
                }
                let fname = ent.file_name().to_string_lossy().into_owned();
                if fname.eq_ignore_ascii_case("desktop.ini") {
                    continue;
                }
                let enabled = reg::read_binary(hive, APPROVED_FOLDER, &fname, false)
                    .map(|b| is_startup_approved_enabled(&b))
                    .unwrap_or(true);
                let display = Path::new(&fname)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| fname.clone());
                let full_str = path.to_string_lossy().into_owned();
                let exists = path.exists();
                let meta = enrich_startup_item(
                    &display,
                    loc_label,
                    &full_str,
                    Some(&full_str),
                    exists,
                    false,
                    None,
                );
                items.push(StartupItem {
                    id: format!("{}:{fname}", source_key(src)),
                    name: display,
                    display_name: meta.display_name,
                    friendly_desc: meta.friendly_desc,
                    category: meta.category,
                    advice: meta.advice,
                    advice_label: meta.advice_label,
                    source: src,
                    source_label: source_label(src).to_string(),
                    command: full_str.clone(),
                    target_path: Some(full_str),
                    target_exists: exists,
                    enabled,
                    requires_elevation: src == StartupSource::FolderCommon,
                    location: loc_label.to_string(),
                    publisher_or_author: meta.publisher,
                    trigger_info: Some("登录时".into()),
                    delay: None,
                    run_elevated: false,
                    is_system_task: false,
                    can_toggle: true,
                    can_delete: true,
                    raw_key: dir.to_string_lossy().into_owned(),
                    raw_name: fname,
                });
            }
        }

        // 7. UWP / MSIX StartupTask entries (Windows 10/11 direct `SystemAppData\<PFN>\<TaskId>` + legacy `StartupTask\<TaskId>`)
        items.extend(scan_uwp_startup_tasks());
    }

    // 6. Task Scheduler Logon / Boot tasks (joined from concurrent thread)
    let (task_items, hidden_sys) = task_handle.join().unwrap_or_else(|_| (Vec::new(), 0));
    items.extend(task_items);

    // Sort: user/3rd-party first, enabled first, then by name
    items.sort_by(|a, b| {
        a.is_system_task
            .cmp(&b.is_system_task)
            .then_with(|| source_key(a.source).cmp(source_key(b.source)))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    let mut by_source: HashMap<String, usize> = HashMap::new();
    let mut enabled_count = 0usize;
    let mut broken_count = 0usize;
    for item in &items {
        *by_source
            .entry(source_key(item.source).to_string())
            .or_insert(0) += 1;
        if item.enabled {
            enabled_count += 1;
        }
        if !item.target_exists {
            broken_count += 1;
        }
    }
    let total_count = items.len();
    let disabled_count = total_count.saturating_sub(enabled_count);

    Ok(StartupInventory {
        items,
        total_count,
        enabled_count,
        disabled_count,
        broken_count,
        hidden_system_tasks_count: hidden_sys,
        by_source,
    })
}

#[derive(Debug, Default, PartialEq, Eq)]
struct AppxStartupMeta {
    app_display_name: Option<String>,
    publisher_display_name: Option<String>,
    task_display_name: Option<String>,
    executable: Option<String>,
    parameters: Option<String>,
}

fn xml_unescape(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_string();
    }
    raw.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn local_xml_name(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// Finds the byte index of the closing `>` of an XML tag starting at `tag_start` (`<`),
/// ignoring `>` characters that appear inside single- or double-quoted attribute values.
fn find_xml_tag_end(s: &str, tag_start: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = tag_start + 1;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(i),
            None => {}
        }
        i += 1;
    }
    None
}

/// Parses attributes inside an XML tag slice (excluding the leading `<tagName` and trailing `>` / `/>`).
fn parse_xml_attrs(attr_src: &str) -> Vec<(String, String)> {
    let bytes = attr_src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
            && bytes[i] != b'>'
        {
            i += 1;
        }
        let name = &attr_src[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let q = bytes[i];
        if q != b'"' && q != b'\'' {
            continue;
        }
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != q {
            i += 1;
        }
        let val = xml_unescape(&attr_src[val_start..i]);
        if !name.is_empty() {
            out.push((name.to_string(), val));
        }
        if i < bytes.len() {
            i += 1;
        }
    }
    out
}

fn get_xml_attr<'a>(attrs: &'a [(String, String)], local_key: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| local_xml_name(k).eq_ignore_ascii_case(local_key))
        .map(|(_, v)| v.as_str())
}

fn strip_xml_comments(xml: &str) -> String {
    let src = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    if !src.contains("<!--") {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 4..];
        if let Some(end) = after.find("-->") {
            rest = &after[end + 3..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn extract_xml_element_text(xml: &str, local_tag: &str) -> Option<String> {
    let mut pos = 0usize;
    while let Some(rel) = xml[pos..].find('<') {
        let start = pos + rel;
        let end = find_xml_tag_end(xml, start)?;
        let inner = xml[start + 1..end].trim();
        if inner.starts_with('/') || inner.starts_with('?') || inner.starts_with('!') || inner.ends_with('/') {
            pos = end + 1;
            continue;
        }
        let tag_name = inner.split_whitespace().next().unwrap_or("");
        if local_xml_name(tag_name).eq_ignore_ascii_case(local_tag) {
            let content_start = end + 1;
            let mut scan = content_start;
            while let Some(crel) = xml[scan..].find("</") {
                let cstart = scan + crel;
                let cend = find_xml_tag_end(xml, cstart)?;
                let cname = xml[cstart + 2..cend].trim();
                if local_xml_name(cname).eq_ignore_ascii_case(local_tag) {
                    let text = xml_unescape(xml[content_start..cstart].trim());
                    if !text.is_empty() {
                        return Some(text);
                    }
                    break;
                }
                scan = cend + 1;
            }
        }
        pos = end + 1;
    }
    None
}

fn parse_appx_startup_manifest(xml: &str, task_id: &str) -> AppxStartupMeta {
    let clean = strip_xml_comments(xml);
    let mut meta = AppxStartupMeta::default();

    // Extract app-level DisplayName & PublisherDisplayName from <Properties>...</Properties>.
    let mut pos = 0usize;
    while let Some(rel) = clean[pos..].find('<') {
        let start = pos + rel;
        let Some(end) = find_xml_tag_end(&clean, start) else {
            break;
        };
        let inner = clean[start + 1..end].trim();
        if inner.starts_with('/') || inner.starts_with('?') || inner.starts_with('!') || inner.ends_with('/') {
            pos = end + 1;
            continue;
        }
        let name_end = inner
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(inner.len());
        let tag_name = &inner[..name_end];
        let local = local_xml_name(tag_name);

        if local.eq_ignore_ascii_case("Properties") && meta.app_display_name.is_none() {
            let body_start = end + 1;
            let mut closed_end = None;
            let mut scan = body_start;
            while let Some(close_rel) = clean[scan..].find("</") {
                let cstart = scan + close_rel;
                let Some(cend) = find_xml_tag_end(&clean, cstart) else {
                    break;
                };
                let cname = clean[cstart + 2..cend].trim();
                if local_xml_name(cname).eq_ignore_ascii_case("Properties") {
                    let props = &clean[body_start..cstart];
                    meta.app_display_name = extract_xml_element_text(props, "DisplayName");
                    meta.publisher_display_name =
                        extract_xml_element_text(props, "PublisherDisplayName");
                    closed_end = Some(cend + 1);
                    break;
                }
                scan = cend + 1;
            }
            pos = closed_end.unwrap_or(end + 1);
            continue;
        }

        if local.eq_ignore_ascii_case("Extension") {
            let ext_attrs = parse_xml_attrs(&inner[name_end..]);
            let is_startup = get_xml_attr(&ext_attrs, "Category")
                .map(|c| c.eq_ignore_ascii_case("windows.startupTask"))
                .unwrap_or(false);
            if is_startup {
                let body_start = end + 1;
                let mut scan = body_start;
                let mut ext_end = None;
                while let Some(crel) = clean[scan..].find("</") {
                    let cstart = scan + crel;
                    let Some(cend) = find_xml_tag_end(&clean, cstart) else {
                        break;
                    };
                    let cname = clean[cstart + 2..cend].trim();
                    if local_xml_name(cname).eq_ignore_ascii_case("Extension") {
                        ext_end = Some((cstart, cend));
                        break;
                    }
                    scan = cend + 1;
                }
                if let Some((body_end, close_end)) = ext_end {
                    let body = &clean[body_start..body_end];
                    let mut bpos = 0usize;
                    while let Some(trel) = body[bpos..].find('<') {
                        let tstart = bpos + trel;
                        let Some(tend) = find_xml_tag_end(body, tstart) else {
                            break;
                        };
                        let tinner = body[tstart + 1..tend].trim();
                        if !tinner.starts_with('/') && !tinner.starts_with('!') && !tinner.starts_with('?') {
                            let tn_end = tinner
                                .find(|c: char| c.is_ascii_whitespace() || c == '/')
                                .unwrap_or(tinner.len());
                            if local_xml_name(&tinner[..tn_end]).eq_ignore_ascii_case("StartupTask") {
                                let tattrs = parse_xml_attrs(&tinner[tn_end..]);
                                let matches_id = get_xml_attr(&tattrs, "TaskId")
                                    .map(|id| id.eq_ignore_ascii_case(task_id))
                                    .unwrap_or(false);
                                if matches_id {
                                    meta.task_display_name = get_xml_attr(&tattrs, "DisplayName")
                                        .map(str::trim)
                                        .filter(|s| !s.is_empty())
                                        .map(str::to_string);
                                    meta.executable = get_xml_attr(&ext_attrs, "Executable")
                                        .map(str::trim)
                                        .filter(|s| !s.is_empty())
                                        .map(str::to_string);
                                    meta.parameters = get_xml_attr(&ext_attrs, "Parameters")
                                        .map(str::trim)
                                        .filter(|s| !s.is_empty())
                                        .map(str::to_string);
                                    break;
                                }
                            }
                        }
                        bpos = tend + 1;
                    }
                    pos = close_end + 1;
                    continue;
                }
            }
        }
        pos = end + 1;
    }

    meta
}

/// Builds `SHLoadIndirectString` candidate expressions for an MSIX `ms-resource:` reference.
fn msix_resource_candidates(
    raw: &str,
    package_full_name: &str,
    package_name: &str,
) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.len() < 12 || !trimmed[..12].eq_ignore_ascii_case("ms-resource:") {
        return Vec::new();
    }
    let rest = trimmed[12..].trim();
    if rest.is_empty() || package_full_name.trim().is_empty() || package_name.trim().is_empty() {
        return Vec::new();
    }
    if rest.starts_with("//") {
        vec![format!("@{{{package_full_name}?ms-resource:{rest}}}")]
    } else if rest.starts_with('/') {
        vec![format!("@{{{package_full_name}?ms-resource://{package_name}{rest}}}")]
    } else if rest.contains('/') {
        vec![
            format!("@{{{package_full_name}?ms-resource://{package_name}/{rest}}}"),
            format!("@{{{package_full_name}?ms-resource://{package_name}/Resources/{rest}}}"),
        ]
    } else {
        vec![
            format!("@{{{package_full_name}?ms-resource://{package_name}/Resources/{rest}}}"),
            format!("@{{{package_full_name}?ms-resource://{package_name}/{rest}}}"),
        ]
    }
}

#[cfg(windows)]
fn resolve_msix_resource(
    raw: Option<&str>,
    package_full_name: Option<&str>,
    package_name: &str,
) -> Option<String> {
    let text = raw?.trim();
    if text.is_empty() {
        return None;
    }
    if text.len() >= 12 && text[..12].eq_ignore_ascii_case("ms-resource:") {
        let full = package_full_name?;
        for expr in msix_resource_candidates(text, full, package_name) {
            if let Some(resolved) = crate::core::win_util::load_indirect_string(&expr) {
                if !resolved.to_ascii_lowercase().starts_with("ms-resource:") {
                    return Some(resolved);
                }
            }
        }
        return None;
    }
    Some(text.to_string())
}

#[cfg(windows)]
fn find_repo_package_by_family(repo_keys: &[String], pfn: &str) -> Option<String> {
    let (pkg_name, pub_id) = pfn.rsplit_once('_')?;
    let prefix = format!("{pkg_name}_");
    let suffix = format!("__{pub_id}");
    repo_keys
        .iter()
        .find(|k| {
            k.len() > prefix.len() + suffix.len()
                && k[..prefix.len()].eq_ignore_ascii_case(&prefix)
                && k[k.len() - suffix.len()..].eq_ignore_ascii_case(&suffix)
        })
        .cloned()
}

/// Scans Windows 10/11 MSIX / UWP `StartupTask` entries under `HKCU\...\AppModel\SystemAppData`.
/// Resolves localized app names, publishers, and executable paths via `Repository\Packages`,
/// `AppxManifest.xml`, and `SHLoadIndirectString` with zero PowerShell spawns.
#[cfg(windows)]
fn scan_uwp_startup_tasks() -> Vec<StartupItem> {
    use crate::core::win_util::reg;

    let mut out = Vec::new();
    let mut repo_keys_cache: Option<Vec<String>> = None;
    let windows_apps_dir = std::env::var("ProgramFiles")
        .ok()
        .map(|pf| PathBuf::from(pf).join("WindowsApps"))
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\WindowsApps"));

    for pkg in reg::enum_subkeys(RegHive::Hkcu, UWP_APP_DATA, false) {
        let pkg_root = format!(r"{UWP_APP_DATA}\{pkg}");
        let mut tasks: Vec<(String, String, u32)> = Vec::new();

        // Standard Windows 10/11 layout: SystemAppData\<PFN>\<TaskId> containing DWORD `State`.
        for sub in reg::enum_subkeys(RegHive::Hkcu, &pkg_root, false) {
            if is_uwp_system_subkey(&sub) {
                continue;
            }
            let full_key = format!(r"{pkg_root}\{sub}");
            if let Some(state) = reg::read_dword(RegHive::Hkcu, &full_key, "State", false) {
                tasks.push((sub, full_key, state));
            }
        }

        // Legacy fallback layout: SystemAppData\<PFN>\StartupTask\<TaskId>.
        let legacy_root = format!(r"{pkg_root}\StartupTask");
        for task_id in reg::enum_subkeys(RegHive::Hkcu, &legacy_root, false) {
            if tasks
                .iter()
                .any(|(existing, _, _)| existing.eq_ignore_ascii_case(&task_id))
            {
                continue;
            }
            let full_key = format!(r"{legacy_root}\{task_id}");
            if let Some(state) = reg::read_dword(RegHive::Hkcu, &full_key, "State", false) {
                tasks.push((task_id, full_key, state));
            }
        }

        if tasks.is_empty() {
            continue;
        }

        let short_pkg = pkg.split('_').next().unwrap_or(&pkg).to_string();
        let schemas_key = format!(r"{pkg_root}\Schemas");
        let mut full_name = reg::read_string(RegHive::Hkcu, &schemas_key, "PackageFullName", false)
            .map(|(s, _)| s)
            .filter(|s| !s.trim().is_empty());

        let mut repo_key = full_name
            .as_deref()
            .map(|f| format!(r"{UWP_REPO_PACKAGES}\{f}"));
        let mut repo_root = repo_key
            .as_deref()
            .and_then(|rk| reg::read_string(RegHive::Hkcu, rk, "PackageRootFolder", false))
            .map(|(s, _)| PathBuf::from(s));

        if repo_root.is_none() {
            let keys = repo_keys_cache
                .get_or_insert_with(|| reg::enum_subkeys(RegHive::Hkcu, UWP_REPO_PACKAGES, false));
            if let Some(matched) = find_repo_package_by_family(keys, &pkg) {
                let rk = format!(r"{UWP_REPO_PACKAGES}\{matched}");
                repo_root = reg::read_string(RegHive::Hkcu, &rk, "PackageRootFolder", false)
                    .map(|(s, _)| PathBuf::from(s));
                full_name = Some(matched);
                repo_key = Some(rk);
            }
        }

        let repo_display_raw = repo_key
            .as_deref()
            .and_then(|rk| reg::read_string(RegHive::Hkcu, rk, "DisplayName", false))
            .map(|(s, _)| s);

        let winapps_pkg_dir = full_name.as_deref().map(|f| windows_apps_dir.join(f));
        let manifest_pair = repo_root
            .as_ref()
            .map(|d| (d.clone(), d.join("AppxManifest.xml")))
            .filter(|(_, m)| m.is_file())
            .or_else(|| {
                winapps_pkg_dir
                    .as_ref()
                    .map(|d| (d.clone(), d.join("AppxManifest.xml")))
                    .filter(|(_, m)| m.is_file())
            });
        let manifest_xml = manifest_pair
            .as_ref()
            .and_then(|(_, m)| fs::read_to_string(m).ok());
        let manifest_dir = manifest_pair.as_ref().map(|(d, _)| d.clone());

        let pkg_installed = repo_root.as_ref().is_some_and(|d| d.exists())
            || manifest_dir.is_some();

        for (task_id, full_key, state) in tasks {
            // 0 = Disabled, 1 = DisabledByUser, 2 = Enabled, 3 = DisabledByPolicy, 4 = EnabledByPolicy
            let enabled = state == 2 || state == 4;
            let locked_by_policy = state == 3 || state == 4;

            // Skip orphaned disabled keys left behind by uninstalled MSIX apps (matches Task Manager).
            if !pkg_installed && !enabled {
                continue;
            }

            let parsed_manifest = manifest_xml
                .as_deref()
                .map(|xml| parse_appx_startup_manifest(xml, &task_id))
                .unwrap_or_default();

            let app_disp = resolve_msix_resource(
                parsed_manifest.app_display_name.as_deref(),
                full_name.as_deref(),
                &short_pkg,
            )
            .or_else(|| {
                resolve_msix_resource(
                    repo_display_raw.as_deref(),
                    full_name.as_deref(),
                    &short_pkg,
                )
            });
            let task_disp = resolve_msix_resource(
                parsed_manifest.task_display_name.as_deref(),
                full_name.as_deref(),
                &short_pkg,
            );
            let preferred_name = app_disp.or(task_disp);

            let (target_path, target_exists, command) =
                if let Some(ref rel_exe) = parsed_manifest.executable {
                    let norm_rel = rel_exe.replace('/', "\\");
                    let resolved = repo_root
                        .as_ref()
                        .map(|d| d.join(&norm_rel))
                        .filter(|p| p.is_file())
                        .or_else(|| {
                            manifest_dir
                                .as_ref()
                                .map(|d| d.join(&norm_rel))
                                .filter(|p| p.is_file())
                        })
                        .or_else(|| repo_root.as_ref().map(|d| d.join(&norm_rel)))
                        .or_else(|| manifest_dir.as_ref().map(|d| d.join(&norm_rel)));
                    if let Some(exe_path) = resolved {
                        let exists = exe_path.is_file();
                        let exe_str = exe_path.to_string_lossy().into_owned();
                        let cmd = match parsed_manifest.parameters.as_deref() {
                            Some(params) if !params.is_empty() => format!("\"{exe_str}\" {params}"),
                            _ => format!("\"{exe_str}\""),
                        };
                        (Some(exe_str), exists, cmd)
                    } else {
                        (None, pkg_installed, pkg.clone())
                    }
                } else {
                    (None, pkg_installed, pkg.clone())
                };

            let raw_name_display = if task_id.eq_ignore_ascii_case("StartupTask") {
                short_pkg.clone()
            } else {
                format!("{short_pkg} ({task_id})")
            };
            let loc_str = format!("MSIX\\{pkg}\\{task_id}");
            let meta = enrich_startup_item_with_name(
                &raw_name_display,
                &loc_str,
                &command,
                target_path.as_deref(),
                target_exists,
                false,
                parsed_manifest.publisher_display_name.as_deref(),
                preferred_name.as_deref(),
            );

            out.push(StartupItem {
                id: format!("uwp_task:{pkg}\\{task_id}"),
                name: raw_name_display,
                display_name: meta.display_name,
                friendly_desc: meta.friendly_desc,
                category: meta.category,
                advice: meta.advice,
                advice_label: meta.advice_label,
                source: StartupSource::UwpTask,
                source_label: source_label(StartupSource::UwpTask).to_string(),
                command,
                target_path,
                target_exists,
                enabled,
                requires_elevation: false,
                location: loc_str,
                publisher_or_author: meta.publisher,
                trigger_info: Some(if locked_by_policy {
                    "登录时（受策略锁定）".into()
                } else {
                    "登录时 (MSIX)".into()
                }),
                delay: None,
                run_elevated: false,
                is_system_task: false,
                can_toggle: !locked_by_policy,
                can_delete: false,
                raw_key: full_key,
                raw_name: task_id,
            });
        }
    }

    out
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PsStartupTask {
    task_name: String,
    task_path: String,
    enabled: bool,
    author: Option<String>,
    run_level: Option<String>,
    trigger_types: Option<String>,
    delay: Option<String>,
    execute: Option<String>,
    arguments: Option<String>,
}

#[cfg(windows)]
fn query_startup_tasks_com(include_system: bool) -> Option<(Vec<PsStartupTask>, usize)> {
    use std::collections::VecDeque;
    use windows::core::{Interface, BSTR, VARIANT};
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, VARIANT_BOOL};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::System::TaskScheduler::{
        IBootTrigger, IExecAction, ILogonTrigger, ITaskFolder, ITaskService, TaskScheduler,
        TASK_ACTION_EXEC, TASK_ACTION_TYPE, TASK_RUNLEVEL_HIGHEST, TASK_RUNLEVEL_TYPE,
        TASK_STATE_DISABLED, TASK_TRIGGER_BOOT, TASK_TRIGGER_LOGON, TASK_TRIGGER_TYPE2,
    };

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let should_uninit = if hr.is_ok() {
        true
    } else if hr == RPC_E_CHANGED_MODE {
        false
    } else {
        return None;
    };
    let _com = ComGuard(should_uninit);

    let svc: ITaskService =
        unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let empty = VARIANT::default();
    unsafe { svc.Connect(&empty, &empty, &empty, &empty) }.ok()?;
    let root: ITaskFolder = unsafe { svc.GetFolder(&BSTR::from(r"\")) }.ok()?;

    let mut queue = VecDeque::new();
    queue.push_back(root);
    let mut rows = Vec::new();
    let mut hidden_sys = 0usize;

    while let Some(folder) = queue.pop_front() {
        let folder_path_raw = unsafe { folder.Path() }
            .map(|b| b.to_string())
            .unwrap_or_else(|_| r"\".into());
        let folder_path = if folder_path_raw.ends_with('\\') {
            folder_path_raw
        } else {
            format!(r"{folder_path_raw}\")
        };
        let fp_lower = folder_path.to_ascii_lowercase();
        let is_sys_folder = fp_lower.starts_with(r"\microsoft\windows\")
            || fp_lower.starts_with(r"\microsoft\office\");

        if let Ok(tasks) = unsafe { folder.GetTasks(0) } {
            let count = unsafe { tasks.Count() }.unwrap_or(0);
            for i in 1..=count {
                let idx_var = VARIANT::from(i);
                let Ok(task) = (unsafe { tasks.get_Item(&idx_var) }) else {
                    continue;
                };
                let Ok(def) = (unsafe { task.Definition() }) else {
                    continue;
                };
                let Ok(triggers) = (unsafe { def.Triggers() }) else {
                    continue;
                };
                let mut t_count = 0i32;
                if unsafe { triggers.Count(&mut t_count) }.is_err() || t_count <= 0 {
                    continue;
                }

                let mut has_boot = false;
                let mut has_logon = false;
                let mut any_trig_enabled = false;
                let mut delay: Option<String> = None;

                for ti in 1..=t_count {
                    let Ok(trig) = (unsafe { triggers.get_Item(ti) }) else {
                        continue;
                    };
                    let mut t_type = TASK_TRIGGER_TYPE2(0);
                    if unsafe { trig.Type(&mut t_type) }.is_err() {
                        continue;
                    }
                    if t_type != TASK_TRIGGER_BOOT && t_type != TASK_TRIGGER_LOGON {
                        continue;
                    }
                    if t_type == TASK_TRIGGER_BOOT {
                        has_boot = true;
                    } else {
                        has_logon = true;
                    }
                    // For hidden Microsoft system tasks, skip extra COM calls once trigger matches.
                    if is_sys_folder && !include_system {
                        break;
                    }
                    let mut en = VARIANT_BOOL(0);
                    if unsafe { trig.Enabled(&mut en) }.is_ok() && en.as_bool() {
                        any_trig_enabled = true;
                    }
                    if delay.is_none() {
                        let mut d_bstr = BSTR::new();
                        let got = if t_type == TASK_TRIGGER_BOOT {
                            trig.cast::<IBootTrigger>()
                                .and_then(|bt| unsafe { bt.Delay(&mut d_bstr) })
                                .is_ok()
                        } else {
                            trig.cast::<ILogonTrigger>()
                                .and_then(|lt| unsafe { lt.Delay(&mut d_bstr) })
                                .is_ok()
                        };
                        if got {
                            let ds = d_bstr.to_string();
                            if !ds.trim().is_empty() {
                                delay = Some(ds);
                            }
                        }
                    }
                }

                if !has_boot && !has_logon {
                    continue;
                }
                if is_sys_folder && !include_system {
                    hidden_sys += 1;
                    continue;
                }

                let task_name = unsafe { task.Name() }
                    .map(|b| b.to_string())
                    .unwrap_or_default();
                let state = unsafe { task.State() }.unwrap_or(TASK_STATE_DISABLED);
                let task_enabled = unsafe { task.Enabled() }
                    .map(|v| v.as_bool())
                    .unwrap_or(true);
                let enabled = state != TASK_STATE_DISABLED && task_enabled && any_trig_enabled;

                let author = unsafe { def.RegistrationInfo() }.ok().and_then(|ri| {
                    let mut a = BSTR::new();
                    unsafe { ri.Author(&mut a) }.ok()?;
                    let s = a.to_string();
                    if s.is_empty() { None } else { Some(s) }
                });

                let run_level = unsafe { def.Principal() }.ok().and_then(|p| {
                    let mut rl = TASK_RUNLEVEL_TYPE(0);
                    unsafe { p.RunLevel(&mut rl) }.ok()?;
                    Some(if rl == TASK_RUNLEVEL_HIGHEST {
                        "Highest".to_string()
                    } else {
                        "Limited".to_string()
                    })
                });

                let mut execute = String::new();
                let mut arguments = String::new();
                if let Ok(actions) = unsafe { def.Actions() } {
                    let mut a_count = 0i32;
                    if unsafe { actions.Count(&mut a_count) }.is_ok() {
                        for ai in 1..=a_count {
                            let Ok(act) = (unsafe { actions.get_Item(ai) }) else {
                                continue;
                            };
                            let mut a_type = TASK_ACTION_TYPE(-1);
                            if unsafe { act.Type(&mut a_type) }.is_ok()
                                && a_type == TASK_ACTION_EXEC
                            {
                                if let Ok(ea) = act.cast::<IExecAction>() {
                                    let mut p = BSTR::new();
                                    if unsafe { ea.Path(&mut p) }.is_ok() {
                                        execute = p.to_string();
                                    }
                                    let mut arg = BSTR::new();
                                    if unsafe { ea.Arguments(&mut arg) }.is_ok() {
                                        arguments = arg.to_string();
                                    }
                                }
                                break;
                            }
                        }
                    }
                }

                let trigger_types = match (has_boot, has_logon) {
                    (true, true) => Some("开机时 / 登录时".to_string()),
                    (true, false) => Some("开机时".to_string()),
                    (false, true) => Some("登录时".to_string()),
                    (false, false) => None,
                };

                rows.push(PsStartupTask {
                    task_name,
                    task_path: folder_path.clone(),
                    enabled,
                    author,
                    run_level,
                    trigger_types,
                    delay,
                    execute: Some(execute),
                    arguments: Some(arguments),
                });
            }
        }

        if let Ok(subfolders) = unsafe { folder.GetFolders(0) } {
            let f_count = unsafe { subfolders.Count() }.unwrap_or(0);
            for fi in 1..=f_count {
                let idx_var = VARIANT::from(fi);
                if let Ok(sf) = unsafe { subfolders.get_Item(&idx_var) } {
                    queue.push_back(sf);
                }
            }
        }
    }

    Some((rows, hidden_sys))
}

fn query_startup_tasks_ps_fallback() -> Vec<PsStartupTask> {
    let script = r#"
$res = @(Get-ScheduledTask -ErrorAction SilentlyContinue | ForEach-Object {
  $trigs = @($_.Triggers | Where-Object { $_.CimClass.CimClassName -in @('MSFT_TaskLogonTrigger','MSFT_TaskBootTrigger') })
  if ($trigs.Count -eq 0) { return }
  $act = $_.Actions | Where-Object { $_.CimClass.CimClassName -eq 'MSFT_TaskExecAction' } | Select-Object -First 1
  $tNames = ($trigs | ForEach-Object { if ($_.CimClass.CimClassName -eq 'MSFT_TaskBootTrigger') { '开机时' } else { '登录时' } } | Select-Object -Unique) -join ' / '
  $delay = ($trigs | Where-Object { $_.Delay } | Select-Object -First 1 -ExpandProperty Delay)
  [PSCustomObject]@{
    taskName = $_.TaskName
    taskPath = $_.TaskPath
    enabled = [bool]($_.State -ne 'Disabled' -and $_.Settings.Enabled -and (@($trigs | Where-Object { $_.Enabled }).Count -gt 0))
    author = $_.Author
    runLevel = [string]$_.Principal.RunLevel
    triggerTypes = $tNames
    delay = if ($delay) { [string]$delay } else { $null }
    execute = if ($act) { [string]$act.Execute } else { '' }
    arguments = if ($act -and $act.Arguments) { [string]$act.Arguments } else { '' }
  }
})
if ($res.Count -eq 0) { '[]' } else { ConvertTo-Json -InputObject $res -Depth 3 -Compress }
"#;
    let Ok(out) = run_powershell_utf8(script) else {
        return Vec::new();
    };
    if out.code != 0 {
        return Vec::new();
    }
    let trimmed = out.stdout.trim();
    if trimmed.is_empty() || trimmed == "[]" {
        return Vec::new();
    }
    match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(_) => match serde_json::from_str::<PsStartupTask>(trimmed) {
            Ok(one) => vec![one],
            Err(_) => Vec::new(),
        },
    }
}

fn scan_startup_scheduled_tasks(include_system: bool) -> (Vec<StartupItem>, usize) {
    #[cfg(windows)]
    let (parsed, mut hidden) = match query_startup_tasks_com(include_system) {
        Some(res) => res,
        None => (query_startup_tasks_ps_fallback(), 0),
    };
    #[cfg(not(windows))]
    let (parsed, mut hidden) = (query_startup_tasks_ps_fallback(), 0);

    let mut items = Vec::with_capacity(parsed.len());
    for t in parsed {
        let tp_lower = t.task_path.to_ascii_lowercase();
        let is_sys = tp_lower.starts_with(r"\microsoft\windows\")
            || tp_lower.starts_with(r"\microsoft\office\");
        if is_sys && !include_system {
            hidden += 1;
            continue;
        }
        let full_path = if t.task_path.ends_with('\\') {
            format!("{}{}", t.task_path, t.task_name)
        } else {
            format!("{}\\{}", t.task_path, t.task_name)
        };
        let exec = t.execute.unwrap_or_default();
        let args = t.arguments.unwrap_or_default();
        let command = if args.is_empty() {
            exec.clone()
        } else if exec.is_empty() {
            "(COM/内置处理器)".into()
        } else {
            format!("{exec} {args}")
        };
        let (target_path, target_exists) = if exec.trim().is_empty() {
            (None, true)
        } else {
            extract_target_path(&exec)
        };
        let run_elevated = t
            .run_level
            .as_deref()
            .map(|r| r.eq_ignore_ascii_case("Highest"))
            .unwrap_or(false);
        let author = t
            .author
            .filter(|a| !a.trim().is_empty() && !a.starts_with("$(@"));

        let meta = enrich_startup_item(
            &t.task_name,
            &t.task_path,
            &command,
            target_path.as_deref(),
            target_exists,
            is_sys,
            author.as_deref(),
        );

        let is_protected = is_protected_scheduled_task(&full_path);
        items.push(StartupItem {
            id: format!("scheduled_task:{full_path}"),
            name: t.task_name.clone(),
            display_name: meta.display_name,
            friendly_desc: if is_protected {
                "Windows 核心系统计划任务（已加锁保护，禁止禁用或删除，防止输入法/安全等核心功能失效）。".into()
            } else {
                meta.friendly_desc
            },
            category: meta.category,
            advice: if is_protected {
                "recommend_keep".into()
            } else {
                meta.advice
            },
            advice_label: if is_protected {
                "核心保护".into()
            } else {
                meta.advice_label
            },
            source: StartupSource::ScheduledTask,
            source_label: source_label(StartupSource::ScheduledTask).to_string(),
            command,
            target_path,
            target_exists,
            enabled: t.enabled,
            requires_elevation: true,
            location: t.task_path,
            publisher_or_author: meta.publisher,
            trigger_info: t.trigger_types,
            delay: t.delay,
            run_elevated,
            is_system_task: is_sys,
            can_toggle: !is_protected,
            can_delete: !is_sys && !is_protected,
            raw_key: full_path,
            raw_name: t.task_name,
        });
    }

    (items, hidden)
}

/// Executes a whitelisted `schtasks.exe` operation (called directly or inside `--elevated-worker`).
pub fn execute_schtasks_op(
    op: &str,
    task_path: &str,
    xml_content: Option<&str>,
) -> AppResult<Value> {
    let tn = validate_task_path(task_path)?;
    match op {
        "enable" => {
            let out = run_hidden_oem("schtasks.exe", &["/Change", "/TN", &tn, "/ENABLE"])?;
            if out.code != 0 {
                return Err(AppError::System(format!(
                    "启用计划任务失败: {}",
                    first_err(&out.stderr, &out.stdout)
                )));
            }
            Ok(json!({ "taskPath": tn, "enabled": true }))
        }
        "disable" => {
            if is_protected_scheduled_task(&tn) {
                return Err(AppError::InvalidInput(format!(
                    "计划任务「{tn}」属于 Windows 核心系统任务，已加锁保护禁止禁用"
                )));
            }
            let out = run_hidden_oem("schtasks.exe", &["/Change", "/TN", &tn, "/DISABLE"])?;
            if out.code != 0 {
                return Err(AppError::System(format!(
                    "禁用计划任务失败: {}",
                    first_err(&out.stderr, &out.stdout)
                )));
            }
            Ok(json!({ "taskPath": tn, "enabled": false }))
        }
        "delete" => {
            if is_protected_scheduled_task(&tn) || is_microsoft_windows_task(&tn) {
                return Err(AppError::InvalidInput(format!(
                    "计划任务「{tn}」属于微软系统核心任务，禁止删除"
                )));
            }
            let out = run_hidden_oem("schtasks.exe", &["/Delete", "/TN", &tn, "/F"])?;
            if out.code != 0 {
                return Err(AppError::System(format!(
                    "删除计划任务失败: {}",
                    first_err(&out.stderr, &out.stdout)
                )));
            }
            Ok(json!({ "taskPath": tn, "deleted": true }))
        }
        "run" => {
            let out = run_hidden_oem("schtasks.exe", &["/Run", "/TN", &tn])?;
            if out.code != 0 {
                return Err(AppError::System(format!(
                    "立即运行计划任务失败: {}",
                    first_err(&out.stderr, &out.stdout)
                )));
            }
            Ok(json!({ "taskPath": tn, "triggered": true }))
        }
        "export_xml" => {
            let out = run_hidden_oem("schtasks.exe", &["/Query", "/TN", &tn, "/XML"])?;
            if out.code != 0 {
                return Err(AppError::System(format!(
                    "导出计划任务 XML 失败: {}",
                    first_err(&out.stderr, &out.stdout)
                )));
            }
            Ok(json!({ "taskPath": tn, "xml": out.stdout }))
        }
        "register_xml" => {
            let xml = xml_content
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| AppError::InvalidInput("缺少计划任务 XML 内容".into()))?;
            let tmp = std::env::temp_dir()
                .join(format!("pc-control-task-{}.xml", uuid::Uuid::new_v4()));
            fs::write(&tmp, encode_utf16_le_bom(xml))
                .map_err(|e| AppError::System(format!("写入临时 XML 失败: {e}")))?;
            let tmp_str = tmp.to_string_lossy().into_owned();
            let res = run_hidden_oem("schtasks.exe", &["/Create", "/TN", &tn, "/XML", &tmp_str, "/F"]);
            let _ = fs::remove_file(&tmp);
            let out = res?;
            if out.code != 0 {
                return Err(AppError::System(format!(
                    "注册计划任务失败: {}",
                    first_err(&out.stderr, &out.stdout)
                )));
            }
            Ok(json!({ "taskPath": tn, "registered": true }))
        }
        _ => Err(AppError::InvalidInput(format!("不支持的计划任务操作: {op}"))),
    }
}

fn first_err(stderr: &str, stdout: &str) -> String {
    let s = stderr.trim();
    if !s.is_empty() {
        s.to_string()
    } else {
        stdout.trim().to_string()
    }
}

/// Builds a clean Task Scheduler 1.2 XML for a custom logon startup task (with optional delay & admin).
pub fn build_logon_startup_task_xml(
    description: &str,
    exe_path: &str,
    arguments: &str,
    working_dir: &str,
    delay_secs: u32,
    run_elevated: bool,
) -> String {
    let delay_xml = if delay_secs > 0 {
        format!("\n      <Delay>PT{delay_secs}S</Delay>")
    } else {
        String::new()
    };
    let args_xml = if arguments.trim().is_empty() {
        String::new()
    } else {
        format!("\n      <Arguments>{}</Arguments>", xml_escape(arguments.trim()))
    };
    let wd_xml = if working_dir.trim().is_empty() {
        String::new()
    } else {
        format!(
            "\n      <WorkingDirectory>{}</WorkingDirectory>",
            xml_escape(working_dir.trim())
        )
    };
    let run_level = if run_elevated {
        "HighestAvailable"
    } else {
        "LeastPrivilege"
    };
    let user_id = match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
        (Ok(dom), Ok(u)) if !dom.is_empty() => format!("{dom}\\{u}"),
        (_, Ok(u)) => u,
        _ => String::new(),
    };
    let user_xml = if user_id.is_empty() {
        String::new()
    } else {
        format!("\n      <UserId>{}</UserId>", xml_escape(&user_id))
    };

    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Author>WinDeck</Author>
    <Description>{desc}</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>{delay_xml}
      <Enabled>true</Enabled>{user_xml}
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">{user_xml}
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>{run_level}</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{cmd}</Command>{args_xml}{wd_xml}
    </Exec>
  </Actions>
</Task>"#,
        desc = xml_escape(description),
        cmd = xml_escape(exe_path.trim()),
    )
}

// ---------------------------------------------------------------------------
// ActionEngine Handlers for Module A (Startup)
// ---------------------------------------------------------------------------

pub struct StartupToggleAction;

impl StartupToggleAction {
    fn parse_input(input: &Value) -> AppResult<(StartupSource, String, String, bool)> {
        let src = parse_source(
            input
                .get("source")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少 source".into()))?,
        )?;
        let raw_key = input
            .get("rawKey")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let raw_name = input
            .get("rawName")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少 rawName".into()))?
            .to_string();
        let enabled = input
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled 布尔值".into()))?;
        Ok((src, raw_key, raw_name, enabled))
    }

    #[cfg(windows)]
    fn read_item_snapshot(
        src: StartupSource,
        raw_key: &str,
        raw_name: &str,
        elevated: Option<&dyn ElevatedExecutor>,
    ) -> AppResult<(bool, Value)> {
        use crate::core::win_util::reg;
        match src {
            StartupSource::HkcuRun
            | StartupSource::HkcuRunWow64
            | StartupSource::HklmRun
            | StartupSource::HklmRunWow64 => {
                let (hive, _, _, approved) = registry_source_meta(src).unwrap();
                let ak = approved.unwrap();
                let prev = reg::read_binary(hive, ak, raw_name, false);
                let cur_enabled = prev
                    .as_deref()
                    .map(is_startup_approved_enabled)
                    .unwrap_or(true);
                Ok((
                    cur_enabled,
                    json!({
                        "source": source_key(src),
                        "rawKey": ak,
                        "rawName": raw_name,
                        "enabled": cur_enabled,
                        "prevBytesHex": prev.as_deref().map(bytes_to_hex),
                    }),
                ))
            }
            StartupSource::FolderUser | StartupSource::FolderCommon => {
                let hive = if src == StartupSource::FolderUser {
                    RegHive::Hkcu
                } else {
                    RegHive::Hklm
                };
                let fname = validate_single_filename(raw_name)?;
                let prev = reg::read_binary(hive, APPROVED_FOLDER, &fname, false);
                let cur_enabled = prev
                    .as_deref()
                    .map(is_startup_approved_enabled)
                    .unwrap_or(true);
                Ok((
                    cur_enabled,
                    json!({
                        "source": source_key(src),
                        "rawKey": APPROVED_FOLDER,
                        "rawName": fname,
                        "enabled": cur_enabled,
                        "prevBytesHex": prev.as_deref().map(bytes_to_hex),
                    }),
                ))
            }
            StartupSource::UwpTask => {
                validate_uwp_task_key(raw_key)?;
                let state = reg::read_dword(RegHive::Hkcu, raw_key, "State", false)
                    .ok_or_else(|| AppError::NotFound(format!("未找到 UWP 启动项状态: {raw_name}")))?;
                if state == 3 || state == 4 {
                    return Err(AppError::InvalidInput("该 UWP 启动项受系统策略锁定，无法修改".into()));
                }
                let cur_enabled = state == 2;
                Ok((
                    cur_enabled,
                    json!({
                        "source": "uwp_task",
                        "rawKey": raw_key,
                        "rawName": raw_name,
                        "enabled": cur_enabled,
                        "prevState": state,
                    }),
                ))
            }
            StartupSource::ScheduledTask => {
                let tn = validate_task_path(raw_key)?;
                let cur_enabled = query_scheduled_task_enabled(&tn, elevated)?;
                Ok((
                    cur_enabled,
                    json!({
                        "source": "scheduled_task",
                        "rawKey": tn,
                        "rawName": raw_name,
                        "enabled": cur_enabled,
                    }),
                ))
            }
            _ => Err(AppError::InvalidInput("RunOnce / 组策略启动项不支持软禁用，可直接删除（支持快照回滚）".into())),
        }
    }
}

impl ActionHandler for StartupToggleAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "startup.item.toggle".into(),
            module: "startup".into(),
            title: "启用 / 禁用开机自启动项".into(),
            description: "同步 Windows 任务管理器 StartupApproved / 计划任务状态，保留原始命令并支持一键回滚".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let (src, raw_key, raw_name, target_enabled) = Self::parse_input(input)?;
        if src == StartupSource::ScheduledTask
            && !target_enabled
            && is_protected_scheduled_task(&raw_key)
        {
            return Err(AppError::InvalidInput(format!(
                "计划任务「{raw_key}」属于 Windows 核心系统任务，已加锁保护禁止禁用"
            )));
        }
        #[cfg(windows)]
        let (cur_enabled, before) =
            Self::read_item_snapshot(src, &raw_key, &raw_name, Some(ctx.elevated))?;
        #[cfg(not(windows))]
        let (cur_enabled, before) = {
            let _ = ctx;
            (false, json!({}))
        };

        let needs_elev = matches!(
            src,
            StartupSource::HklmRun
                | StartupSource::HklmRunWow64
                | StartupSource::FolderCommon
                | StartupSource::ScheduledTask
        );
        let verb = if target_enabled { "启用" } else { "禁用" };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: format!("{verb}自启动：{raw_name}"),
            summary: format!("{verb}「{raw_name}」({})", source_label(src)),
            requires_elevation: needs_elev,
            risk: if needs_elev {
                RiskLevel::Elevated
            } else {
                RiskLevel::Safe
            },
            before,
            after: json!({
                "source": source_key(src),
                "rawKey": raw_key,
                "rawName": raw_name,
                "enabled": target_enabled,
            }),
            changed: cur_enabled != target_enabled,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let (src, raw_key, raw_name, target_enabled) = Self::parse_input(input)?;
        let verb = if target_enabled { "已启用" } else { "已禁用" };

        #[cfg(windows)]
        {
            use crate::core::win_util::reg;
            match src {
                StartupSource::HkcuRun | StartupSource::HkcuRunWow64 => {
                    let ak = if src == StartupSource::HkcuRun {
                        APPROVED_RUN
                    } else {
                        APPROVED_RUN32
                    };
                    let bytes = make_startup_approved_bytes(target_enabled);
                    reg::write_binary(RegHive::Hkcu, ak, &raw_name, &bytes, false)?;
                    Ok((
                        format!("{verb}「{raw_name}」({})", source_label(src)),
                        json!({ "source": source_key(src), "rawName": raw_name, "enabled": target_enabled }),
                        false,
                    ))
                }
                StartupSource::FolderUser => {
                    let fname = validate_single_filename(&raw_name)?;
                    let bytes = make_startup_approved_bytes(target_enabled);
                    reg::write_binary(RegHive::Hkcu, APPROVED_FOLDER, &fname, &bytes, false)?;
                    Ok((
                        format!("{verb}「{fname}」(用户启动目录)"),
                        json!({ "source": "folder_user", "rawName": fname, "enabled": target_enabled }),
                        false,
                    ))
                }
                StartupSource::HklmRun | StartupSource::HklmRunWow64 | StartupSource::FolderCommon => {
                    let subkey = match src {
                        StartupSource::HklmRun => APPROVED_RUN,
                        StartupSource::HklmRunWow64 => APPROVED_RUN32,
                        _ => APPROVED_FOLDER,
                    };
                    let bytes = make_startup_approved_bytes(target_enabled);
                    ctx.elevated.execute(ElevatedCommand::SetHklmStartupApproved {
                        subkey: subkey.into(),
                        value_name: raw_name.clone(),
                        bytes_hex: Some(bytes_to_hex(&bytes)),
                    })?;
                    Ok((
                        format!("{verb}「{raw_name}」({})", source_label(src)),
                        json!({ "source": source_key(src), "rawName": raw_name, "enabled": target_enabled }),
                        true,
                    ))
                }
                StartupSource::UwpTask => {
                    validate_uwp_task_key(&raw_key)?;
                    let cur_state = reg::read_dword(RegHive::Hkcu, &raw_key, "State", false)
                        .ok_or_else(|| AppError::NotFound(format!("未找到 UWP 启动项状态: {raw_name}")))?;
                    if cur_state == 3 || cur_state == 4 {
                        return Err(AppError::InvalidInput("该 UWP 启动项受系统策略锁定，无法修改".into()));
                    }
                    let new_state = if target_enabled { 2u32 } else { 1u32 };
                    reg::write_dword(RegHive::Hkcu, &raw_key, "State", new_state, false)?;
                    Ok((
                        format!("{verb}「{raw_name}」(MSIX/UWP)"),
                        json!({ "source": "uwp_task", "rawKey": raw_key, "enabled": target_enabled, "state": new_state }),
                        false,
                    ))
                }
                StartupSource::ScheduledTask => {
                    let tn = validate_task_path(&raw_key)?;
                    if !target_enabled && is_protected_scheduled_task(&tn) {
                        return Err(AppError::InvalidInput(format!(
                            "计划任务「{tn}」属于 Windows 核心系统任务，已加锁保护禁止禁用"
                        )));
                    }
                    let op = if target_enabled { "enable" } else { "disable" };
                    ctx.elevated.execute(ElevatedCommand::ScheduledTaskOp {
                        op: op.into(),
                        task_path: tn.clone(),
                        xml_content: None,
                    })?;
                    Ok((
                        format!("{verb}计划任务「{raw_name}」"),
                        json!({ "source": "scheduled_task", "rawKey": tn, "enabled": target_enabled }),
                        true,
                    ))
                }
                _ => Err(AppError::InvalidInput("不支持软禁用该来源".into())),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (ctx, verb, src, raw_key, raw_name, target_enabled);
            Err(AppError::System("仅支持 Windows".into()))
        }
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let src = parse_source(
            snapshot
                .get("source")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 source".into()))?,
        )?;
        let raw_key = snapshot
            .get("rawKey")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let raw_name = snapshot
            .get("rawName")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 rawName".into()))?;
        let prev_enabled = snapshot
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);

        #[cfg(windows)]
        {
            use crate::core::win_util::reg;
            match src {
                StartupSource::HkcuRun | StartupSource::HkcuRunWow64 | StartupSource::FolderUser => {
                    let ak = match src {
                        StartupSource::HkcuRun => APPROVED_RUN,
                        StartupSource::HkcuRunWow64 => APPROVED_RUN32,
                        _ => APPROVED_FOLDER,
                    };
                    if let Some(hex) = snapshot.get("prevBytesHex").and_then(Value::as_str) {
                        let bytes = hex_to_bytes(hex)?;
                        reg::write_binary(RegHive::Hkcu, ak, raw_name, &bytes, false)?;
                    } else {
                        reg::delete_value(RegHive::Hkcu, ak, raw_name, false)?;
                    }
                    Ok((
                        format!("已恢复「{raw_name}」的原始启用状态"),
                        json!({ "rawName": raw_name, "enabled": prev_enabled }),
                        false,
                    ))
                }
                StartupSource::HklmRun | StartupSource::HklmRunWow64 | StartupSource::FolderCommon => {
                    let ak = match src {
                        StartupSource::HklmRun => APPROVED_RUN,
                        StartupSource::HklmRunWow64 => APPROVED_RUN32,
                        _ => APPROVED_FOLDER,
                    };
                    let bytes_hex = snapshot
                        .get("prevBytesHex")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    ctx.elevated.execute(ElevatedCommand::SetHklmStartupApproved {
                        subkey: ak.into(),
                        value_name: raw_name.into(),
                        bytes_hex,
                    })?;
                    Ok((
                        format!("已恢复「{raw_name}」的原始启用状态"),
                        json!({ "rawName": raw_name, "enabled": prev_enabled }),
                        true,
                    ))
                }
                StartupSource::UwpTask => {
                    validate_uwp_task_key(raw_key)?;
                    let prev_state = snapshot
                        .get("prevState")
                        .and_then(Value::as_u64)
                        .unwrap_or(if prev_enabled { 2 } else { 1 })
                        as u32;
                    reg::write_dword(RegHive::Hkcu, raw_key, "State", prev_state, false)?;
                    Ok((
                        format!("已恢复 UWP「{raw_name}」原始状态 ({prev_state})"),
                        json!({ "rawName": raw_name, "state": prev_state }),
                        false,
                    ))
                }
                StartupSource::ScheduledTask => {
                    let op = if prev_enabled { "enable" } else { "disable" };
                    ctx.elevated.execute(ElevatedCommand::ScheduledTaskOp {
                        op: op.into(),
                        task_path: raw_key.into(),
                        xml_content: None,
                    })?;
                    Ok((
                        format!("已恢复计划任务「{raw_name}」状态"),
                        json!({ "rawName": raw_name, "enabled": prev_enabled }),
                        true,
                    ))
                }
                _ => Err(AppError::RollbackUnavailable("不支持回滚该来源".into())),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (ctx, src, raw_key, raw_name, prev_enabled);
            Err(AppError::System("仅支持 Windows".into()))
        }
    }
}

pub struct StartupAddAction;

impl StartupAddAction {
    fn parse(input: &Value) -> AppResult<(String, String, String, String, String, u32, bool)> {
        let target = input
            .get("target")
            .and_then(Value::as_str)
            .unwrap_or("hkcu_run")
            .to_string();
        if !matches!(target.as_str(), "hkcu_run" | "hklm_run" | "scheduled_task") {
            return Err(AppError::InvalidInput(format!("不支持的添加目标: {target}")));
        }
        let name = validate_safe_name(
            input
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("请输入启动项名称".into()))?,
            80,
        )?;
        let exe_path = input
            .get("exePath")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::InvalidInput("请输入程序路径".into()))?
            .to_string();
        let arguments = input
            .get("arguments")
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
        let delay_secs = input
            .get("delaySecs")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .min(3600) as u32;
        let run_elevated = input
            .get("runElevated")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok((
            target,
            name,
            exe_path,
            arguments,
            working_dir,
            delay_secs,
            run_elevated,
        ))
    }

    fn format_reg_command(exe_path: &str, arguments: &str) -> String {
        let quoted = if exe_path.starts_with('"') {
            exe_path.to_string()
        } else if exe_path.contains(' ') {
            format!("\"{exe_path}\"")
        } else {
            exe_path.to_string()
        };
        if arguments.is_empty() {
            quoted
        } else {
            format!("{quoted} {arguments}")
        }
    }
}

impl ActionHandler for StartupAddAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "startup.item.add".into(),
            module: "startup".into(),
            title: "新增自定义开机自启动项".into(),
            description: "支持写入 HKCU/HKLM Run 注册表，或创建支持延迟启动与管理员静默自启的计划任务".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let (target, name, exe_path, arguments, working_dir, delay_secs, run_elevated) =
            Self::parse(input)?;
        let effective_target = if delay_secs > 0 || run_elevated {
            "scheduled_task"
        } else {
            target.as_str()
        };
        let needs_elev = effective_target != "hkcu_run";
        let task_path = format!(r"\PCControl\Startup\{name}");

        #[cfg(windows)]
        let before = {
            use crate::core::win_util::reg;
            match effective_target {
                "hkcu_run" => {
                    let prev = reg::read_string(RegHive::Hkcu, RUN_SUBKEY, &name, false);
                    let prev_app = reg::read_binary(RegHive::Hkcu, APPROVED_RUN, &name, false)
                        .map(|b| bytes_to_hex(&b));
                    json!({
                        "existed": prev.is_some(),
                        "target": effective_target,
                        "name": name,
                        "taskPath": task_path,
                        "prevValue": prev.as_ref().map(|(v, _)| v.clone()),
                        "prevExpandSz": prev.as_ref().map(|(_, e)| *e).unwrap_or(false),
                        "prevApprovedHex": prev_app,
                    })
                }
                "hklm_run" => {
                    let prev = reg::read_string(RegHive::Hklm, RUN_SUBKEY, &name, false);
                    let prev_app = reg::read_binary(RegHive::Hklm, APPROVED_RUN, &name, false)
                        .map(|b| bytes_to_hex(&b));
                    json!({
                        "existed": prev.is_some(),
                        "target": effective_target,
                        "name": name,
                        "taskPath": task_path,
                        "prevValue": prev.as_ref().map(|(v, _)| v.clone()),
                        "prevExpandSz": prev.as_ref().map(|(_, e)| *e).unwrap_or(false),
                        "prevApprovedHex": prev_app,
                    })
                }
                _ => {
                    let prev_xml = try_export_existing_task_xml(&task_path, None);
                    json!({
                        "existed": prev_xml.is_some(),
                        "target": effective_target,
                        "name": name,
                        "taskPath": task_path,
                        "prevXml": prev_xml,
                    })
                }
            }
        };
        #[cfg(not(windows))]
        let before = json!({
            "existed": false,
            "target": effective_target,
            "name": name,
            "taskPath": task_path,
        });

        Ok(ActionPreview {
            action_id: self.spec().id,
            title: format!("新增自启动：{name}"),
            summary: format!("新增「{name}」至 {effective_target}"),
            requires_elevation: needs_elev,
            risk: if needs_elev {
                RiskLevel::Elevated
            } else {
                RiskLevel::Safe
            },
            before,
            after: json!({
                "target": effective_target,
                "name": name,
                "exePath": exe_path,
                "arguments": arguments,
                "workingDir": working_dir,
                "delaySecs": delay_secs,
                "runElevated": run_elevated,
            }),
            changed: true,
        })
    }

    fn capture_snapshot(
        &self,
        _input: &Value,
        preview: &ActionPreview,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<Value> {
        let mut snap = preview.before.clone();
        if snap.get("target").and_then(Value::as_str) == Some("scheduled_task")
            && snap.get("prevXml").and_then(Value::as_str).is_none()
        {
            if let Some(tp) = snap.get("taskPath").and_then(Value::as_str) {
                if let Some(xml) = try_export_existing_task_xml(tp, Some(ctx.elevated)) {
                    snap["existed"] = json!(true);
                    snap["prevXml"] = json!(xml);
                }
            }
        }
        Ok(snap)
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let (target, name, exe_path, arguments, working_dir, delay_secs, run_elevated) =
            Self::parse(input)?;
        let effective_target = if delay_secs > 0 || run_elevated {
            "scheduled_task"
        } else {
            target.as_str()
        };

        #[cfg(windows)]
        {
            use crate::core::win_util::reg;
            match effective_target {
                "hkcu_run" => {
                    let cmd = Self::format_reg_command(&exe_path, &arguments);
                    reg::write_string(RegHive::Hkcu, RUN_SUBKEY, &name, &cmd, false, false)?;
                    let _ = reg::delete_value(RegHive::Hkcu, APPROVED_RUN, &name, false);
                    Ok((
                        format!("已添加「{name}」到当前用户自启动 (HKCU Run)"),
                        json!({ "target": "hkcu_run", "name": name, "command": cmd }),
                        false,
                    ))
                }
                "hklm_run" => {
                    let cmd = Self::format_reg_command(&exe_path, &arguments);
                    ctx.elevated.execute(ElevatedCommand::SetHklmRunValue {
                        subkey: RUN_SUBKEY.into(),
                        wow64_32: false,
                        value_name: name.clone(),
                        value: Some(cmd.clone()),
                        is_expand_sz: false,
                    })?;
                    // Clear any stale disabled entry in HKLM StartupApproved\Run so the new item runs cleanly.
                    let _ = ctx.elevated.execute(ElevatedCommand::SetHklmStartupApproved {
                        subkey: APPROVED_RUN.into(),
                        value_name: name.clone(),
                        bytes_hex: None,
                    });
                    Ok((
                        format!("已添加「{name}」到所有用户自启动 (HKLM Run)"),
                        json!({ "target": "hklm_run", "name": name, "command": cmd }),
                        true,
                    ))
                }
                _ => {
                    let task_path = format!(r"\PCControl\Startup\{name}");
                    let xml = build_logon_startup_task_xml(
                        &format!("PC Control 托管自启动项：{name}"),
                        &exe_path,
                        &arguments,
                        &working_dir,
                        delay_secs,
                        run_elevated,
                    );
                    ctx.elevated.execute(ElevatedCommand::ScheduledTaskOp {
                        op: "register_xml".into(),
                        task_path: task_path.clone(),
                        xml_content: Some(xml),
                    })?;
                    let extra = match (delay_secs > 0, run_elevated) {
                        (true, true) => format!("延迟 {delay_secs}s · 管理员"),
                        (true, false) => format!("延迟 {delay_secs}s"),
                        (false, true) => "管理员静默自启".into(),
                        _ => "登录触发".into(),
                    };
                    Ok((
                        format!("已创建计划任务自启动「{name}」({extra})"),
                        json!({ "target": "scheduled_task", "taskPath": task_path, "delaySecs": delay_secs, "runElevated": run_elevated }),
                        true,
                    ))
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (ctx, effective_target, name, exe_path, arguments, working_dir, delay_secs, run_elevated);
            Err(AppError::System("仅支持 Windows".into()))
        }
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let target = snapshot
            .get("target")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 target".into()))?;
        let name = snapshot
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 name".into()))?;
        let existed = snapshot
            .get("existed")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        #[cfg(windows)]
        {
            use crate::core::win_util::reg;
            match target {
                "hkcu_run" => {
                    if existed {
                        if let Some(prev_val) = snapshot.get("prevValue").and_then(Value::as_str) {
                            let prev_exp = snapshot
                                .get("prevExpandSz")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            reg::write_string(RegHive::Hkcu, RUN_SUBKEY, name, prev_val, prev_exp, false)?;
                        }
                        if let Some(hex) = snapshot.get("prevApprovedHex").and_then(Value::as_str) {
                            let _ = reg::write_binary(
                                RegHive::Hkcu,
                                APPROVED_RUN,
                                name,
                                &hex_to_bytes(hex)?,
                                false,
                            );
                        }
                        Ok((
                            format!("已还原原有自启动项「{name}」"),
                            json!({ "restored": name }),
                            false,
                        ))
                    } else {
                        reg::delete_value(RegHive::Hkcu, RUN_SUBKEY, name, false)?;
                        Ok((
                            format!("已撤销新增的自启动项「{name}」"),
                            json!({ "removed": name }),
                            false,
                        ))
                    }
                }
                "hklm_run" => {
                    if existed {
                        if let Some(prev_val) = snapshot.get("prevValue").and_then(Value::as_str) {
                            let prev_exp = snapshot
                                .get("prevExpandSz")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            ctx.elevated.execute(ElevatedCommand::SetHklmRunValue {
                                subkey: RUN_SUBKEY.into(),
                                wow64_32: false,
                                value_name: name.into(),
                                value: Some(prev_val.to_string()),
                                is_expand_sz: prev_exp,
                            })?;
                        }
                        if let Some(hex) = snapshot.get("prevApprovedHex").and_then(Value::as_str) {
                            let _ = ctx.elevated.execute(ElevatedCommand::SetHklmStartupApproved {
                                subkey: APPROVED_RUN.into(),
                                value_name: name.into(),
                                bytes_hex: Some(hex.to_string()),
                            });
                        }
                        Ok((
                            format!("已还原原有系统自启动项「{name}」"),
                            json!({ "restored": name }),
                            true,
                        ))
                    } else {
                        ctx.elevated.execute(ElevatedCommand::SetHklmRunValue {
                            subkey: RUN_SUBKEY.into(),
                            wow64_32: false,
                            value_name: name.into(),
                            value: None,
                            is_expand_sz: false,
                        })?;
                        Ok((
                            format!("已撤销新增的系统自启动项「{name}」"),
                            json!({ "removed": name }),
                            true,
                        ))
                    }
                }
                "scheduled_task" => {
                    let tp = snapshot
                        .get("taskPath")
                        .and_then(Value::as_str)
                        .ok_or_else(|| AppError::RollbackUnavailable("缺少 taskPath".into()))?;
                    if existed {
                        if let Some(xml) = snapshot.get("prevXml").and_then(Value::as_str) {
                            ctx.elevated.execute(ElevatedCommand::ScheduledTaskOp {
                                op: "register_xml".into(),
                                task_path: tp.into(),
                                xml_content: Some(xml.to_string()),
                            })?;
                            return Ok((
                                format!("已还原原有计划任务自启动「{name}」"),
                                json!({ "restored": tp }),
                                true,
                            ));
                        }
                    }
                    ctx.elevated.execute(ElevatedCommand::ScheduledTaskOp {
                        op: "delete".into(),
                        task_path: tp.into(),
                        xml_content: None,
                    })?;
                    Ok((
                        format!("已删除新增的计划任务自启动「{name}」"),
                        json!({ "removed": tp }),
                        true,
                    ))
                }
                _ => Err(AppError::RollbackUnavailable("未知目标".into())),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (ctx, target, name, existed);
            Err(AppError::System("仅支持 Windows".into()))
        }
    }
}

pub struct StartupRemoveAction;

impl StartupRemoveAction {
    fn parse(input: &Value) -> AppResult<(StartupSource, String, String)> {
        let src = parse_source(
            input
                .get("source")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少 source".into()))?,
        )?;
        let raw_key = input
            .get("rawKey")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let raw_name = input
            .get("rawName")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少 rawName".into()))?
            .to_string();
        Ok((src, raw_key, raw_name))
    }
}

impl ActionHandler for StartupRemoveAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "startup.item.remove".into(),
            module: "startup".into(),
            title: "删除开机自启动项（自动备份快照）".into(),
            description: "删除前完整备份注册表值/快捷方式字节/任务 XML，支持在审计页一键还原".into(),
            risk: RiskLevel::High,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let (src, raw_key, raw_name) = Self::parse(input)?;
        #[cfg(windows)]
        let before = {
            use crate::core::win_util::reg;
            if let Some((hive, subkey, wow64, approved)) = registry_source_meta(src) {
                let (val, is_expand) = reg::read_string(hive, subkey, &raw_name, wow64)
                    .ok_or_else(|| AppError::NotFound(format!("启动项不存在: {raw_name}")))?;
                let approved_hex = approved
                    .and_then(|ak| reg::read_binary(hive, ak, &raw_name, false))
                    .map(|b| bytes_to_hex(&b));
                json!({
                    "source": source_key(src),
                    "subkey": subkey,
                    "wow64": wow64,
                    "rawName": raw_name,
                    "value": val,
                    "isExpandSz": is_expand,
                    "approvedSubkey": approved,
                    "approvedHex": approved_hex,
                })
            } else if matches!(src, StartupSource::FolderUser | StartupSource::FolderCommon) {
                let fname = validate_single_filename(&raw_name)?;
                let dir = if src == StartupSource::FolderUser {
                    user_startup_dir()
                } else {
                    common_startup_dir()
                }
                .ok_or_else(|| AppError::System("无法定位启动目录".into()))?;
                let full = dir.join(&fname);
                let data = fs::read(&full)
                    .map_err(|e| AppError::NotFound(format!("无法读取启动文件 {fname}: {e}")))?;
                if data.len() > 2 * 1024 * 1024 {
                    return Err(AppError::InvalidInput("启动文件大于 2MB，请手动处理".into()));
                }
                json!({
                    "source": source_key(src),
                    "rawName": fname,
                    "fileBytesHex": bytes_to_hex(&data),
                })
            } else if src == StartupSource::ScheduledTask {
                let tn = validate_task_path(&raw_key)?;
                if is_microsoft_windows_task(&tn) || is_protected_scheduled_task(&tn) {
                    return Err(AppError::InvalidInput("禁止直接删除微软核心系统计划任务，请使用禁用".into()));
                }
                let xml = try_export_existing_task_xml(&tn, None);
                json!({
                    "source": "scheduled_task",
                    "rawKey": tn,
                    "rawName": raw_name,
                    "xml": xml,
                })
            } else {
                return Err(AppError::InvalidInput("UWP 启动项不支持删除，请使用禁用开关".into()));
            }
        };
        #[cfg(not(windows))]
        let before = json!({});

        let needs_elev = matches!(
            src,
            StartupSource::HklmRun
                | StartupSource::HklmRunOnce
                | StartupSource::HklmRunWow64
                | StartupSource::HklmRunOnceWow64
                | StartupSource::HklmPolicyRun
                | StartupSource::FolderCommon
                | StartupSource::ScheduledTask
        );

        Ok(ActionPreview {
            action_id: self.spec().id,
            title: format!("删除自启动：{raw_name}"),
            summary: format!("删除「{raw_name}」({})，已完整备份快照", source_label(src)),
            requires_elevation: needs_elev,
            risk: RiskLevel::High,
            before,
            after: json!({ "deleted": true, "rawName": raw_name }),
            changed: true,
        })
    }

    fn capture_snapshot(
        &self,
        _input: &Value,
        preview: &ActionPreview,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<Value> {
        let mut snap = preview.before.clone();
        if snap.get("source").and_then(Value::as_str) == Some("scheduled_task")
            && snap.get("xml").and_then(Value::as_str).is_none()
        {
            let tn = snap
                .get("rawKey")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少计划任务路径".into()))?;
            // Capture XML via elevated export_xml before deletion; abort if backup fails.
            let xml = export_scheduled_task_xml(tn, ctx.elevated)?;
            snap["xml"] = json!(xml);
        }
        Ok(snap)
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let (src, raw_key, raw_name) = Self::parse(input)?;
        #[cfg(windows)]
        {
            use crate::core::win_util::reg;
            if let Some((hive, subkey, wow64, _approved)) = registry_source_meta(src) {
                if hive == RegHive::Hkcu {
                    reg::delete_value(RegHive::Hkcu, subkey, &raw_name, wow64)?;
                    Ok((
                        format!("已删除「{raw_name}」({})", source_label(src)),
                        json!({ "deleted": true, "rawName": raw_name }),
                        false,
                    ))
                } else {
                    ctx.elevated.execute(ElevatedCommand::SetHklmRunValue {
                        subkey: subkey.into(),
                        wow64_32: wow64,
                        value_name: raw_name.clone(),
                        value: None,
                        is_expand_sz: false,
                    })?;
                    Ok((
                        format!("已删除「{raw_name}」({})", source_label(src)),
                        json!({ "deleted": true, "rawName": raw_name }),
                        true,
                    ))
                }
            } else if src == StartupSource::FolderUser {
                let fname = validate_single_filename(&raw_name)?;
                let dir = user_startup_dir()
                    .ok_or_else(|| AppError::System("无法定位用户启动目录".into()))?;
                fs::remove_file(dir.join(&fname))
                    .map_err(|e| AppError::System(format!("删除启动文件失败: {e}")))?;
                Ok((
                    format!("已删除用户启动文件「{fname}」"),
                    json!({ "deleted": true, "rawName": fname }),
                    false,
                ))
            } else if src == StartupSource::FolderCommon {
                let fname = validate_single_filename(&raw_name)?;
                ctx.elevated
                    .execute(ElevatedCommand::ManageCommonStartupFile {
                        file_name: fname.clone(),
                        restore_bytes_hex: None,
                    })?;
                Ok((
                    format!("已删除公共启动文件「{fname}」"),
                    json!({ "deleted": true, "rawName": fname }),
                    true,
                ))
            } else if src == StartupSource::ScheduledTask {
                let tn = validate_task_path(&raw_key)?;
                if is_microsoft_windows_task(&tn) || is_protected_scheduled_task(&tn) {
                    return Err(AppError::InvalidInput("禁止删除微软核心系统计划任务".into()));
                }
                ctx.elevated.execute(ElevatedCommand::ScheduledTaskOp {
                    op: "delete".into(),
                    task_path: tn.clone(),
                    xml_content: None,
                })?;
                Ok((
                    format!("已删除计划任务「{raw_name}」"),
                    json!({ "deleted": true, "taskPath": tn }),
                    true,
                ))
            } else {
                Err(AppError::InvalidInput("UWP 启动项不支持删除".into()))
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (ctx, src, raw_key, raw_name);
            Err(AppError::System("仅支持 Windows".into()))
        }
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let src = parse_source(
            snapshot
                .get("source")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 source".into()))?,
        )?;
        let raw_name = snapshot
            .get("rawName")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 rawName".into()))?;

        #[cfg(windows)]
        {
            use crate::core::win_util::reg;
            if let Some((hive, subkey, wow64, approved)) = registry_source_meta(src) {
                let val = snapshot
                    .get("value")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AppError::RollbackUnavailable("快照缺少原值".into()))?;
                let is_expand = snapshot
                    .get("isExpandSz")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if hive == RegHive::Hkcu {
                    reg::write_string(RegHive::Hkcu, subkey, raw_name, val, is_expand, wow64)?;
                    if let (Some(ak), Some(hex)) = (
                        approved,
                        snapshot.get("approvedHex").and_then(Value::as_str),
                    ) {
                        let _ = reg::write_binary(
                            RegHive::Hkcu,
                            ak,
                            raw_name,
                            &hex_to_bytes(hex)?,
                            false,
                        );
                    }
                    Ok((
                        format!("已从快照还原自启动项「{raw_name}」"),
                        json!({ "restored": raw_name }),
                        false,
                    ))
                } else {
                    ctx.elevated.execute(ElevatedCommand::SetHklmRunValue {
                        subkey: subkey.into(),
                        wow64_32: wow64,
                        value_name: raw_name.into(),
                        value: Some(val.into()),
                        is_expand_sz: is_expand,
                    })?;
                    if let (Some(ak), Some(hex)) = (
                        approved,
                        snapshot.get("approvedHex").and_then(Value::as_str),
                    ) {
                        let _ = ctx.elevated.execute(ElevatedCommand::SetHklmStartupApproved {
                            subkey: ak.into(),
                            value_name: raw_name.into(),
                            bytes_hex: Some(hex.into()),
                        });
                    }
                    Ok((
                        format!("已从快照还原系统自启动项「{raw_name}」"),
                        json!({ "restored": raw_name }),
                        true,
                    ))
                }
            } else if src == StartupSource::FolderUser {
                let fname = validate_single_filename(raw_name)?;
                let hex = snapshot
                    .get("fileBytesHex")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AppError::RollbackUnavailable("快照缺少文件字节".into()))?;
                let dir = user_startup_dir()
                    .ok_or_else(|| AppError::System("无法定位用户启动目录".into()))?;
                fs::write(dir.join(&fname), hex_to_bytes(hex)?)
                    .map_err(|e| AppError::System(format!("还原启动文件失败: {e}")))?;
                Ok((
                    format!("已还原用户启动文件「{fname}」"),
                    json!({ "restored": fname }),
                    false,
                ))
            } else if src == StartupSource::FolderCommon {
                let fname = validate_single_filename(raw_name)?;
                let hex = snapshot
                    .get("fileBytesHex")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AppError::RollbackUnavailable("快照缺少文件字节".into()))?;
                ctx.elevated
                    .execute(ElevatedCommand::ManageCommonStartupFile {
                        file_name: fname.clone(),
                        restore_bytes_hex: Some(hex.into()),
                    })?;
                Ok((
                    format!("已还原公共启动文件「{fname}」"),
                    json!({ "restored": fname }),
                    true,
                ))
            } else if src == StartupSource::ScheduledTask {
                let tn = snapshot
                    .get("rawKey")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AppError::RollbackUnavailable("快照缺少任务路径".into()))?;
                let xml = snapshot
                    .get("xml")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        AppError::RollbackUnavailable("删除前未能读取该任务的 XML（需要管理员权限导出）".into())
                    })?;
                ctx.elevated.execute(ElevatedCommand::ScheduledTaskOp {
                    op: "register_xml".into(),
                    task_path: tn.into(),
                    xml_content: Some(xml.into()),
                })?;
                Ok((
                    format!("已从 XML 快照还原计划任务「{raw_name}」"),
                    json!({ "restored": tn }),
                    true,
                ))
            } else {
                Err(AppError::RollbackUnavailable("不支持回滚".into()))
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (ctx, src, raw_name);
            Err(AppError::System("仅支持 Windows".into()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlists_block_arbitrary_registry_and_paths() {
        assert!(is_allowed_run_subkey(RUN_SUBKEY));
        assert!(is_allowed_run_subkey(RUN_ONCE_SUBKEY));
        assert!(is_allowed_run_subkey(POLICY_RUN_SUBKEY));
        assert!(!is_allowed_run_subkey(r"SYSTEM\CurrentControlSet\Services"));

        assert!(is_allowed_approved_subkey(APPROVED_RUN));
        assert!(!is_allowed_approved_subkey(r"Software\Evil"));

        assert!(validate_uwp_task_key(&format!(r"{UWP_APP_DATA}\OpenAI.Codex_2p2nqsd0c76g0\App")).is_ok());
        assert!(validate_uwp_task_key(&format!(r"{UWP_APP_DATA}\Pkg_abc\StartupTask\MyTask")).is_ok());
        assert!(validate_uwp_task_key(&format!(r"{UWP_APP_DATA}\Pkg_abc\Schemas")).is_err());
        assert!(validate_uwp_task_key(&format!(r"{UWP_APP_DATA}\Pkg_abc")).is_err());
        assert!(validate_uwp_task_key(&format!(r"{UWP_APP_DATA}\Pkg_abc\..\Evil\App")).is_err());
        assert!(validate_uwp_task_key(&format!(r"{UWP_APP_DATA}\Pkg_abc\Other\App")).is_err());
        assert!(validate_uwp_task_key(r"Software\Evil\App").is_err());

        assert!(validate_single_filename("app.lnk").is_ok());
        assert!(validate_single_filename("desktop.ini").is_err());
        assert!(validate_single_filename("..\\evil.exe").is_err());

        assert!(validate_task_path(r"\PCControl\Startup\Test").is_ok());
        assert!(validate_task_path(r"PCControl\NoLeadingSlash").is_err());
        assert!(validate_task_path(r"\PCControl\..\Other").is_err());
    }

    #[test]
    fn logon_task_xml_escapes_special_chars() {
        let xml = build_logon_startup_task_xml(
            "A & B <test>",
            r"C:\Apps\My & Tool\app.exe",
            "--flag=\"1\"",
            r"C:\Apps",
            30,
            true,
        );
        assert!(xml.contains("A &amp; B &lt;test&gt;"));
        assert!(xml.contains("<Delay>PT30S</Delay>"));
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
    }

    #[test]
    fn protected_scheduled_tasks_and_xml_settings_parser() {
        assert!(is_protected_scheduled_task(
            r"\Microsoft\Windows\TextServicesFramework\MsCtfMonitor"
        ));
        assert!(is_protected_scheduled_task(
            r"\microsoft\windows\textservicesframework\msctfmonitor"
        ));
        assert!(is_microsoft_windows_task(
            r"\microsoft\windows\something\task"
        ));
        assert!(!is_protected_scheduled_task(r"\PCControl\Startup\MyApp"));
        assert!(execute_schtasks_op(
            "disable",
            r"\Microsoft\Windows\TextServicesFramework\MsCtfMonitor",
            None
        )
        .is_err());
        assert!(execute_schtasks_op(
            "delete",
            r"\microsoft\windows\custom\task",
            None
        )
        .is_err());

        // Multi-trigger task where one trigger is disabled, but <Settings><Enabled> is true!
        let xml_enabled_with_disabled_trigger = r#"<Task>
          <Triggers>
            <LogonTrigger><Enabled>false</Enabled></LogonTrigger>
            <BootTrigger><Enabled>true</Enabled></BootTrigger>
          </Triggers>
          <Settings>
            <Enabled>true</Enabled>
          </Settings>
        </Task>"#;
        assert_eq!(
            parse_task_settings_enabled_from_xml(xml_enabled_with_disabled_trigger),
            Some(true)
        );

        let xml_disabled = r#"<Task>
          <Triggers><LogonTrigger><Enabled>true</Enabled></LogonTrigger></Triggers>
          <Settings><Enabled>false</Enabled></Settings>
        </Task>"#;
        assert_eq!(parse_task_settings_enabled_from_xml(xml_disabled), Some(false));

        // Omitted <Enabled> inside <Settings> defaults to true per schema
        let xml_default_enabled = r#"<Task><Settings><Hidden>false</Hidden></Settings></Task>"#;
        assert_eq!(parse_task_settings_enabled_from_xml(xml_default_enabled), Some(true));
    }

    #[test]
    fn parse_appx_manifest_extracts_startup_task_metadata() {
        let chatgpt_xml = "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>
        <Package>
          <!-- <DisplayName>Ignored Comment</DisplayName> -->
          <Properties>
            <DisplayName>ChatGPT</DisplayName>
            <PublisherDisplayName>OpenAI &amp; Partners</PublisherDisplayName>
          </Properties>
          <Applications>
            <Application Id=\"App\">
              <Extensions>
                <uap5:Extension Category=\"windows.startupTask\" Executable=\"app/ChatGPT.exe\" EntryPoint=\"Windows.FullTrustApplication\">
                  <uap5:StartupTask TaskId=\"App\" Enabled=\"false\" DisplayName=\"ChatGPT\" />
                </uap5:Extension>
                <desktop:Extension
                    Category=\"windows.startupTask\"
                    Executable=\"app\\Helper.exe\"
                    uap10:Parameters=\"--startup\">
                  <desktop:StartupTask TaskId=\"HelperTask\" Enabled=\"true\" DisplayName=\"Helper\" />
                </desktop:Extension>
              </Extensions>
            </Application>
          </Applications>
        </Package>";

        let m = parse_appx_startup_manifest(chatgpt_xml, "App");
        assert_eq!(m.app_display_name.as_deref(), Some("ChatGPT"));
        assert_eq!(m.publisher_display_name.as_deref(), Some("OpenAI & Partners"));
        assert_eq!(m.task_display_name.as_deref(), Some("ChatGPT"));
        assert_eq!(m.executable.as_deref(), Some("app/ChatGPT.exe"));
        assert_eq!(m.parameters, None);

        let h = parse_appx_startup_manifest(chatgpt_xml, "helpertask");
        assert_eq!(h.task_display_name.as_deref(), Some("Helper"));
        assert_eq!(h.executable.as_deref(), Some(r"app\Helper.exe"));
        assert_eq!(h.parameters.as_deref(), Some("--startup"));

        let term_xml = r#"<Package><Properties><DisplayName>ms-resource:AppStoreName</DisplayName><PublisherDisplayName>Microsoft Corporation</PublisherDisplayName></Properties><uap5:Extension Category="windows.startupTask"><uap5:StartupTask TaskId="StartTerminalOnLoginTask" Enabled="false" DisplayName="ms-resource:AppName" /></uap5:Extension></Package>"#;
        let t = parse_appx_startup_manifest(term_xml, "StartTerminalOnLoginTask");
        assert_eq!(t.app_display_name.as_deref(), Some("ms-resource:AppStoreName"));
        assert_eq!(t.task_display_name.as_deref(), Some("ms-resource:AppName"));
        assert_eq!(t.executable, None);
    }

    #[test]
    fn msix_resource_candidate_formatting() {
        assert!(msix_resource_candidates("ChatGPT", "Pkg_1_x64__abc", "Pkg").is_empty());
        assert_eq!(
            msix_resource_candidates("ms-resource:AppDisplayName", "Pkg_1_x64__abc", "Pkg"),
            vec![
                "@{Pkg_1_x64__abc?ms-resource://Pkg/Resources/AppDisplayName}",
                "@{Pkg_1_x64__abc?ms-resource://Pkg/AppDisplayName}",
            ]
        );
        assert_eq!(
            msix_resource_candidates("ms-resource:Resources/Foo", "Pkg_1_x64__abc", "Pkg")[0],
            "@{Pkg_1_x64__abc?ms-resource://Pkg/Resources/Foo}"
        );
        assert_eq!(
            msix_resource_candidates("ms-resource://Other/Resources/Bar", "Pkg_1_x64__abc", "Pkg"),
            vec!["@{Pkg_1_x64__abc?ms-resource://Other/Resources/Bar}"]
        );
    }

    #[cfg(windows)]
    #[test]
    fn scan_uwp_startup_tasks_smoke_read_only() {
        let items = scan_uwp_startup_tasks();
        for it in &items {
            assert_eq!(it.source, StartupSource::UwpTask);
            assert!(validate_uwp_task_key(&it.raw_key).is_ok());
            assert!(!it.display_name.trim().is_empty());
            eprintln!(
                "MSIX startup: display='{}' raw='{}' enabled={} exists={} pub={:?} cmd='{}'",
                it.display_name,
                it.name,
                it.enabled,
                it.target_exists,
                it.publisher_or_author,
                it.command
            );
        }
    }
}
