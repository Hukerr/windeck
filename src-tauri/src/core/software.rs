use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde_json::{json, Value};

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::types::{
    ActionPreview, ActionSpec, DriverPackageItem, DriverStoreSnapshot, ElevatedCommand,
    FeaturesRuntimesSnapshot, InstalledAppItem, RegHive, RiskLevel, RuntimeCheckItem,
    WindowsOptionalFeature, WingetSearchItem, WingetUpgradeItem,
};
use crate::core::win_util::{self, reg};

pub mod desktop;

// ==================== WinGet & Installed Software ====================

pub fn check_winget_available() -> bool {
    win_util::run_hidden_utf8("winget.exe", &["--version"])
        .map(|o| o.code == 0 && !o.stdout.trim().is_empty())
        .unwrap_or(false)
}

pub fn validate_winget_id(id: &str) -> AppResult<String> {
    let clean = id.trim();
    if clean.is_empty() || clean.len() > 160 {
        return Err(AppError::InvalidInput("软件包 ID 不能为空且不超过 160 字符".into()));
    }
    if !clean
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
        || clean.starts_with('-')
    {
        return Err(AppError::InvalidInput(format!("软件包 ID 包含非法字符: {id}")));
    }
    Ok(clean.to_string())
}

/// Blocks uninstalling critical Windows / desktop runtimes whose removal would break WinDeck,
/// WebView2 apps, WinGet itself, or system/game C++ binaries.
pub fn is_protected_winget_uninstall(package_id: &str) -> bool {
    let lower = package_id.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "microsoft.edgewebview2runtime" | "microsoft.appinstaller"
    ) || lower.starts_with("microsoft.vcredist.")
        || lower.starts_with("microsoft.windowsappruntime.")
        || lower.starts_with("microsoft.ui.xaml.")
}

/// Fast registry enumeration of installed desktop software (HKLM 64/32 + HKCU).
pub fn list_installed_apps() -> AppResult<Vec<InstalledAppItem>> {
    let roots = [
        (
            RegHive::Hklm,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            false,
            "系统 (64位)",
        ),
        (
            RegHive::Hklm,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            true,
            "系统 (32位)",
        ),
        (
            RegHive::Hkcu,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            false,
            "当前用户",
        ),
    ];

    let mut codes = HashSet::new();
    let mut ambiguous = HashSet::new();
    let mut out = Vec::new();
    for (hive, base, wow32, scope) in roots {
        let origin = match (hive, wow32) {
            (RegHive::Hkcu, _) => "user",
            (_, true) => "machine32",
            _ => "machine64",
        };
        for sub in reg::enum_subkeys(hive, base, wow32) {
            let code = sub.to_lowercase();
            if !codes.insert(code.clone()) {
                ambiguous.insert(code);
            }
            let full = format!("{base}\\{sub}");
            if reg::read_dword(hive, &full, "SystemComponent", wow32) == Some(1) {
                continue;
            }
            let Some((name, _)) = reg::read_string(hive, &full, "DisplayName", wow32) else {
                continue;
            };
            let name = name.trim().to_string();
            if name.is_empty() {
                continue;
            }
            let version = reg::read_string(hive, &full, "DisplayVersion", wow32)
                .map(|(v, _)| v.trim().to_string())
                .unwrap_or_default();
            let estimated_bytes = reg::read_dword(hive, &full, "EstimatedSize", wow32)
                .filter(|n| *n > 0 && *n != u32::MAX)
                .map(|kb| u64::from(kb) * 1024);
            let uninstall = desktop::uninstall_method(
                &name,
                &sub,
                reg::read_dword(hive, &full, "NoRemove", wow32) == Some(1),
                reg::read_string(hive, &full, "UninstallString", wow32)
                    .is_some_and(|(s, _)| !s.trim().is_empty()),
            );
            let publisher = reg::read_string(hive, &full, "Publisher", wow32)
                .map(|(v, _)| v.trim().to_string())
                .unwrap_or_default();
            let install_date = reg::read_string(hive, &full, "InstallDate", wow32)
                .map(|(v, _)| v.trim().to_string())
                .unwrap_or_default();
            let install_location = reg::read_string(hive, &full, "InstallLocation", wow32)
                .map(|(v, _)| v.trim().to_string())
                .unwrap_or_default();
            out.push(InstalledAppItem {
                registration_id: format!("{origin}/{sub}"),
                estimated_bytes,
                uninstall,
                name,
                version,
                publisher,
                install_date,
                install_location,
                winget_id: None,
                available_version: None,
                scope: scope.to_string(),
            });
        }
    }
    desktop::restrict_ambiguous(&mut out, &ambiguous);
    desktop::restrict_unavailable(&mut out);
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(out)
}

/// Parses WinGet ASCII/UTF-8 column tables using the `---...---` separator row.
fn parse_winget_table(stdout: &str) -> Vec<Vec<String>> {
    let lines: Vec<&str> = stdout
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .map(|l| {
            // Strip spinner lines containing '\r' overwrites if any leaked
            l.rsplit('\r').next().unwrap_or(l)
        })
        .collect();

    let sep_idx = lines.iter().position(|l| {
        let t = l.trim();
        t.len() >= 20 && t.chars().all(|c| c == '-')
    });
    let Some(idx) = sep_idx else {
        return Vec::new();
    };
    if idx == 0 {
        return Vec::new();
    }

    let mut rows = Vec::new();
    for line in &lines[idx + 1..] {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.contains("可用升级")
            || trimmed.contains("upgrades available")
            || trimmed.contains("个程序包")
            || trimmed.contains("package(s) have")
            || trimmed.starts_with("以下")
            || trimmed.starts_with("The following")
        {
            continue;
        }
        // Split by 2+ consecutive spaces (resilient to CJK double-width alignment quirks in winget CLI!)
        let cols = split_by_multi_space(trimmed);
        if cols.len() >= 3 {
            rows.push(cols);
        }
    }
    rows
}

fn split_by_multi_space(line: &str) -> Vec<String> {
    let mut cols = Vec::new();
    let mut cur = String::new();
    let mut spaces = 0usize;
    for ch in line.chars() {
        if ch == ' ' {
            spaces += 1;
        } else {
            if spaces >= 2 && !cur.is_empty() {
                cols.push(cur.trim().to_string());
                cur.clear();
            } else if spaces == 1 && !cur.is_empty() {
                cur.push(' ');
            }
            spaces = 0;
            cur.push(ch);
        }
    }
    if !cur.trim().is_empty() {
        cols.push(cur.trim().to_string());
    }
    cols
}

pub fn list_winget_upgrades() -> AppResult<Vec<WingetUpgradeItem>> {
    if !check_winget_available() {
        return Err(AppError::System("当前系统未检测到 winget（应用安装程序）".into()));
    }
    let out = win_util::run_hidden_utf8(
        "winget.exe",
        &[
            "upgrade",
            "--accept-source-agreements",
            "--disable-interactivity",
        ],
    )?;
    let rows = parse_winget_table(&out.stdout);
    let mut items = Vec::new();
    for cols in rows {
        // Expect: [Name, Id, Version, Available, Source?] (5 or 4 cols)
        if cols.len() >= 5 {
            let n = cols.len();
            let source = cols[n - 1].clone();
            let avail = cols[n - 2].clone();
            let cur = cols[n - 3].clone();
            let id = cols[n - 4].clone();
            let name = cols[..n - 4].join(" ");
            if !id.is_empty() && validate_winget_id(&id).is_ok() {
                items.push(WingetUpgradeItem {
                    name,
                    id,
                    current_version: cur,
                    available_version: avail,
                    source,
                });
            }
        } else if cols.len() == 4 {
            let id = cols[1].clone();
            if validate_winget_id(&id).is_ok() {
                items.push(WingetUpgradeItem {
                    name: cols[0].clone(),
                    id,
                    current_version: cols[2].clone(),
                    available_version: cols[3].clone(),
                    source: "winget".into(),
                });
            }
        }
    }
    Ok(items)
}

pub fn search_winget_packages(query: &str) -> AppResult<Vec<WingetSearchItem>> {
    let q = query.trim();
    if q.is_empty() || q.len() > 80 {
        return Err(AppError::InvalidInput("请输入 1~80 字的软件搜索关键词".into()));
    }
    if q.chars().any(|c| c.is_control() || matches!(c, '|' | '&' | ';' | '`' | '$')) {
        return Err(AppError::InvalidInput("搜索词包含非法字符".into()));
    }
    if !check_winget_available() {
        return Err(AppError::System("当前系统未检测到 winget".into()));
    }
    let out = win_util::run_hidden_utf8(
        "winget.exe",
        &[
            "search",
            "--query",
            q,
            "--source",
            "winget",
            "--count",
            "20",
            "--accept-source-agreements",
            "--disable-interactivity",
        ],
    )?;
    let mut items = Vec::new();
    for cols in parse_winget_table(&out.stdout) {
        if cols.len() >= 3 {
            // Try [Name, Id, Version, (Match)?]
            let name = cols[0].clone();
            let id = cols[1].clone();
            let version = cols[2].clone();
            if validate_winget_id(&id).is_ok() && id.contains('.') {
                items.push(WingetSearchItem {
                    name,
                    id,
                    version,
                    source: "winget".into(),
                });
            }
        }
    }
    Ok(items)
}

pub fn winget_op_direct(op: &str, package_id: &str) -> AppResult<Value> {
    let id = validate_winget_id(package_id)?;
    if op == "uninstall" && is_protected_winget_uninstall(&id) {
        return Err(AppError::InvalidInput(format!(
            "安全保护：{id} 属于系统关键运行库或核心组件（WebView2 / WinGet / VC++），已禁止通过 WinGet 卸载"
        )));
    }
    let args: Vec<&str> = match op {
        "upgrade" => vec![
            "upgrade",
            "--id",
            &id,
            "-e",
            "--silent",
            "--accept-package-agreements",
            "--accept-source-agreements",
            "--disable-interactivity",
        ],
        "install" => vec![
            "install",
            "--id",
            &id,
            "-e",
            "--silent",
            "--accept-package-agreements",
            "--accept-source-agreements",
            "--disable-interactivity",
        ],
        "uninstall" => vec![
            "uninstall",
            "--id",
            &id,
            "-e",
            "--silent",
            "--accept-source-agreements",
            "--disable-interactivity",
        ],
        _ => return Err(AppError::InvalidInput(format!("不支持的 WinGet 操作: {op}"))),
    };
    let out = win_util::run_hidden_utf8("winget.exe", &args)?;
    // 3010 = ERROR_SUCCESS_REBOOT_REQUIRED
    if out.code != 0 && out.code != 3010 {
        let detail = if !out.stderr.trim().is_empty() {
            out.stderr.trim()
        } else {
            out.stdout.trim()
        };
        let tail: String = detail
            .lines()
            .rev()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ");
        return Err(AppError::System(format!(
            "WinGet {op} {id} 返回码 {}：{}",
            out.code, tail
        )));
    }
    Ok(json!({
        "op": op,
        "id": id,
        "ok": true,
        "rebootRequired": out.code == 3010
    }))
}

pub struct WingetManageAction;

impl ActionHandler for WingetManageAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "software.winget.op".into(),
            module: "software".into(),
            title: "WinGet 软件安装/升级/卸载".into(),
            description: "调用微软官方 WinGet 静默升级、安装或卸载指定软件".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: false,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let op = input
            .get("op")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少 op".into()))?;
        let id = validate_winget_id(
            input
                .get("packageId")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少 packageId".into()))?,
        )?;
        let label = match op {
            "upgrade" => "升级",
            "install" => "安装",
            "uninstall" => {
                if is_protected_winget_uninstall(&id) {
                    return Err(AppError::InvalidInput(format!(
                        "安全保护：{id} 属于系统关键运行库或核心组件（WebView2 / WinGet / VC++），已禁止通过 WinGet 卸载"
                    )));
                }
                "卸载"
            }
            _ => return Err(AppError::InvalidInput(format!("不支持的 op: {op}"))),
        };
        let elevate = input.get("elevate").and_then(Value::as_bool).unwrap_or(false);
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("通过 WinGet {label} {id}"),
            requires_elevation: elevate,
            risk: if op == "uninstall" {
                RiskLevel::High
            } else {
                RiskLevel::Elevated
            },
            before: json!({ "id": id, "op": op }),
            after: json!({ "done": true }),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let op = input
            .get("op")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少 op".into()))?;
        let id = validate_winget_id(
            input
                .get("packageId")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少 packageId".into()))?,
        )?;
        let name = input
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&id);
        if op == "uninstall" && is_protected_winget_uninstall(&id) {
            return Err(AppError::InvalidInput(format!(
                "安全保护：{id} 属于系统关键运行库或核心组件（WebView2 / WinGet / VC++），已禁止通过 WinGet 卸载"
            )));
        }
        let elevate = input.get("elevate").and_then(Value::as_bool).unwrap_or(false);
        let res = if elevate {
            ctx.elevated.execute(ElevatedCommand::WingetOp {
                op: op.into(),
                package_id: id.clone(),
            })?
        } else {
            winget_op_direct(op, &id)?
        };
        let verb = match op {
            "upgrade" => "升级",
            "install" => "安装",
            "uninstall" => "卸载",
            _ => op,
        };
        let reboot = res
            .get("rebootRequired")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok((
            format!(
                "已完成{verb}：{name}{}",
                if reboot { "（需要重启电脑以完成生效）" } else { "" }
            ),
            res,
            elevate,
        ))
    }
}

// ==================== DriverStore Old Driver Cleaner ====================

pub fn validate_oem_inf(name: &str) -> AppResult<String> {
    let lower = name.trim().to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("oem").and_then(|s| s.strip_suffix(".inf")) {
        if !rest.is_empty() && rest.len() <= 6 && rest.chars().all(|c| c.is_ascii_digit()) {
            return Ok(lower);
        }
    }
    Err(AppError::InvalidInput(format!(
        "仅允许操作第三方 oemXX.inf 驱动包，拒绝: {name}"
    )))
}

fn active_driver_map_ps_fallback() -> HashMap<String, Vec<String>> {
    let script = r#"
@(Get-CimInstance Win32_PnPSignedDriver -ErrorAction SilentlyContinue |
  Where-Object { $_.InfName -like 'oem*.inf' } |
  ForEach-Object {
    [PSCustomObject]@{ Inf = ([string]$_.InfName).ToLowerInvariant(); Dev = [string]$_.DeviceName }
  }) | ConvertTo-Json -Compress
"#;
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    let Ok(out) = win_util::run_powershell_utf8(script) else {
        return map;
    };
    let trimmed = out.stdout.trim();
    if trimmed.is_empty() {
        return map;
    }
    let vals: Vec<Value> = match serde_json::from_str::<Value>(trimmed) {
        Ok(Value::Array(a)) => a,
        Ok(v @ Value::Object(_)) => vec![v],
        _ => return map,
    };
    for v in vals {
        let Some(inf) = v.get("Inf").and_then(Value::as_str) else {
            continue;
        };
        let dev = v
            .get("Dev")
            .and_then(Value::as_str)
            .unwrap_or("活动设备")
            .trim()
            .to_string();
        let entry = map.entry(inf.to_string()).or_default();
        if !dev.is_empty() && !entry.contains(&dev) {
            entry.push(dev);
        }
    }
    map
}

/// Returns `true` for Win11 DCH extension, software component, and firmware driver classes
/// that are attached indirectly (not stored in base `Control\Class\...\InfPath`) and must never
/// be marked unused or auto-deleted.
pub fn is_protected_driver_class(class_name: &str) -> bool {
    matches!(
        class_name.trim().to_ascii_lowercase().as_str(),
        "extension" | "softwarecomponent" | "firmware"
    )
}

fn protected_driver_class_reason(class_name: &str) -> &'static str {
    match class_name.trim().to_ascii_lowercase().as_str() {
        "extension" => "DCH 扩展驱动组件（系统保护，避免破坏关联硬件功能）",
        "softwarecomponent" => "驱动软件组件（系统保护，避免控制面板或辅助服务失灵）",
        "firmware" => "设备/主板固件驱动包（系统保护）",
        _ => "受保护系统驱动组件",
    }
}

/// Parses `pnputil /enum-devices /drivers` output to collect every `oem*.inf` referenced as either
/// a base driver (`Driver Name`) or an extension driver (`Extension Driver Names`) across all devices.
fn parse_pnputil_device_driver_refs(stdout: &str) -> HashSet<String> {
    let mut refs = HashSet::new();
    for line in stdout.lines() {
        let lower = line.to_ascii_lowercase();
        for tok in lower.split(|c: char| {
            c.is_whitespace() || matches!(c, ':' | '：' | ',' | ';' | '(' | ')' | '[' | ']')
        }) {
            if let Some(rest) = tok.strip_prefix("oem").and_then(|s| s.strip_suffix(".inf")) {
                if !rest.is_empty() && rest.len() <= 6 && rest.chars().all(|c| c.is_ascii_digit()) {
                    refs.insert(tok.to_string());
                }
            }
        }
    }
    refs
}

/// Reads `HKLM\SYSTEM\DriverDatabase\DriverInfFiles\oem*.inf` -> `Active` folder name in `FileRepository`
/// so each `oem*.inf` gets its exact package folder size (avoiding max-size collisions across versions).
fn driver_db_active_folders() -> HashMap<String, String> {
    #[allow(unused_mut)]
    let mut map = HashMap::new();
    #[cfg(windows)]
    {
        const INF_ROOT: &str = r"SYSTEM\DriverDatabase\DriverInfFiles";
        for sub in reg::enum_subkeys(RegHive::Hklm, INF_ROOT, false) {
            let lower = sub.trim().to_ascii_lowercase();
            if !lower.starts_with("oem") || !lower.ends_with(".inf") {
                continue;
            }
            let key = format!(r"{INF_ROOT}\{sub}");
            if let Some((active, _)) = reg::read_string(RegHive::Hklm, &key, "Active", false) {
                let clean = active.trim().to_ascii_lowercase();
                if !clean.is_empty() {
                    map.insert(lower, clean);
                }
            }
        }
    }
    map
}

/// Reads bound third-party `oem*.inf` class keys directly from `HKLM\SYSTEM\CurrentControlSet\Control\Class`
/// (Base `InfPath` + `IncludedInfs` + `ExtendedInfs`) plus `Control\Print` drivers
/// (~2 ms, zero PowerShell/WMI CLR overhead, superset of `Win32_PnPSignedDriver` for strict active-driver safety).
fn active_driver_map() -> HashMap<String, Vec<String>> {
    #[cfg(windows)]
    {
        const CLASS_ROOT: &str = r"SYSTEM\CurrentControlSet\Control\Class";
        let guids = reg::enum_subkeys(RegHive::Hklm, CLASS_ROOT, false);
        if guids.is_empty() {
            // Fallback only when registry ACL denies enumeration.
            return active_driver_map_ps_fallback();
        }
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        let mut record_inf = |inf_raw: &str, dev_label: &str| {
            let inf_lower = inf_raw.trim().to_ascii_lowercase();
            if !inf_lower.starts_with("oem") || !inf_lower.ends_with(".inf") {
                return;
            }
            let entry = map.entry(inf_lower).or_default();
            let label = dev_label.to_string();
            if !entry.contains(&label) {
                entry.push(label);
            }
        };

        for guid in guids {
            let guid_key = format!(r"{CLASS_ROOT}\{guid}");
            for sub in reg::enum_subkeys(RegHive::Hklm, &guid_key, false) {
                if sub.len() != 4 || !sub.bytes().all(|b| b.is_ascii_digit()) {
                    continue;
                }
                let inst_key = format!(r"{guid_key}\{sub}");
                let dev = reg::read_string(RegHive::Hklm, &inst_key, "DriverDesc", false)
                    .map(|(s, _)| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "活动设备".into());

                if let Some((inf_raw, _)) =
                    reg::read_string(RegHive::Hklm, &inst_key, "InfPath", false)
                {
                    record_inf(&inf_raw, &dev);
                }

                // Also capture DCH IncludedInfs / ExtendedInfs referenced by this active device class key.
                for multi_val in ["IncludedInfs", "ExtendedInfs"] {
                    for extra_inf in reg::read_multi_sz(RegHive::Hklm, &inst_key, multi_val, false)
                    {
                        record_inf(&extra_inf, &format!("{dev}（扩展/关联 INF）"));
                    }
                }
            }
        }

        // Also inspect installed printer drivers under Control\Print so active printer INFs are protected.
        for print_base in [
            r"SYSTEM\CurrentControlSet\Control\Print\Environments\Windows x64\Drivers\Version-3",
            r"SYSTEM\CurrentControlSet\Control\Print\Environments\Windows x64\Drivers\Version-4",
        ] {
            for drv_name in reg::enum_subkeys(RegHive::Hklm, print_base, false) {
                let drv_key = format!(r"{print_base}\{drv_name}");
                if let Some((inf_path, _)) =
                    reg::read_string(RegHive::Hklm, &drv_key, "InfPath", false)
                {
                    let file_only = inf_path.rsplit(['\\', '/']).next().unwrap_or(&inf_path);
                    record_inf(file_only, &format!("打印机驱动 ({drv_name})"));
                }
            }
        }

        map
    }
    #[cfg(not(windows))]
    {
        active_driver_map_ps_fallback()
    }
}

fn driver_class_cn(class_name: &str) -> &'static str {
    match class_name.to_ascii_lowercase().as_str() {
        "display" => "显卡驱动",
        "net" => "网卡/Wi-Fi 驱动",
        "bluetooth" => "蓝牙驱动",
        "media" | "audioendpoint" | "audioprocessingobject" => "声卡/音频驱动",
        "usb" | "usbdevice" | "usb4" => "USB 接口驱动",
        "system" => "主板芯片组/系统设备",
        "hidclass" | "keyboard" | "mouse" => "键鼠/外设驱动",
        "hdc" | "scsiadapter" | "diskdrive" => "硬盘/存储控制器",
        "printer" | "printqueue" => "打印机驱动",
        "camera" | "image" => "摄像头/扫描仪",
        "softwarecomponent" | "extension" => "驱动扩展组件",
        "firmware" => "主板/设备固件",
        _ => "其他驱动",
    }
}

/// Measures `DriverStore\FileRepository` folders for third-party `oem*.inf` packages.
/// Prefers exact per-`oem*.inf` folder names from `DriverDatabase\DriverInfFiles` and falls back to
/// `original_name` prefix matching only when unavailable.
fn find_repo_sizes_for(
    needed_infs: &HashSet<String>,
    exact_folders: &HashSet<String>,
) -> (HashMap<String, u64>, HashMap<String, u64>) {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let mut by_folder: HashMap<String, u64> = HashMap::new();
    let mut by_inf: HashMap<String, u64> = HashMap::new();
    if needed_infs.is_empty() && exact_folders.is_empty() {
        return (by_folder, by_inf);
    }
    let sysroot = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let repo = Path::new(&sysroot).join(r"System32\DriverStore\FileRepository");
    let Ok(rd) = std::fs::read_dir(repo) else {
        return (by_folder, by_inf);
    };
    let mut targets: Vec<(String, Option<String>, std::path::PathBuf)> =
        Vec::with_capacity(needed_infs.len().max(exact_folders.len()) * 2);
    for ent in rd.flatten() {
        let fname = ent.file_name().to_string_lossy().to_ascii_lowercase();
        let match_exact = exact_folders.contains(&fname);
        let inf_key = fname.find(".inf_").and_then(|pos| {
            let k = &fname[..pos + 4];
            if needed_infs.contains(k) {
                Some(k.to_string())
            } else {
                None
            }
        });
        if match_exact || inf_key.is_some() {
            targets.push((fname, inf_key, ent.path()));
        }
    }
    if targets.is_empty() {
        return (by_folder, by_inf);
    }
    let workers = targets.len().clamp(1, 4);
    let measured: Vec<(String, Option<String>, u64)> = if workers == 1 {
        targets
            .into_iter()
            .map(|(fname, inf_key, path)| {
                let (sz, _) = win_util::dir_size_limited(&path, 4, 4000);
                (fname, inf_key, sz)
            })
            .collect()
    } else {
        let cursor = AtomicUsize::new(0);
        let partials: Vec<Vec<(String, Option<String>, u64)>> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..workers)
                .map(|_| {
                    let targets_ref = &targets;
                    let cur_ref = &cursor;
                    s.spawn(move || {
                        let mut out = Vec::new();
                        loop {
                            let i = cur_ref.fetch_add(1, Ordering::Relaxed);
                            if i >= targets_ref.len() {
                                break;
                            }
                            let (ref fname, ref inf_key, ref path) = targets_ref[i];
                            let (sz, _) = win_util::dir_size_limited(path, 4, 4000);
                            out.push((fname.clone(), inf_key.clone(), sz));
                        }
                        out
                    })
                })
                .collect();
            handles
                .into_iter()
                .filter_map(|h| h.join().ok())
                .collect()
        });
        partials.into_iter().flatten().collect()
    };

    for (fname, inf_key, sz) in measured {
        by_folder.insert(fname, sz);
        if let Some(k) = inf_key {
            let slot = by_inf.entry(k).or_insert(0);
            if sz > *slot {
                *slot = sz;
            }
        }
    }
    (by_folder, by_inf)
}

pub fn list_driver_store() -> AppResult<DriverStoreSnapshot> {
    let (out_res, active, db_folders) = std::thread::scope(|s| {
        let h_pnp = s.spawn(|| win_util::run_hidden_oem("pnputil.exe", &["/enum-drivers"]));
        let h_act = s.spawn(active_driver_map);
        let h_db = s.spawn(driver_db_active_folders);
        (
            h_pnp
                .join()
                .map_err(|_| AppError::System("pnputil 枚举线程异常".into()))
                .and_then(|r| r),
            h_act.join().unwrap_or_default(),
            h_db.join().unwrap_or_default(),
        )
    });
    let out = out_res?;

    let mut raw_items: Vec<DriverPackageItem> = Vec::new();
    let mut cur: HashMap<&'static str, String> = HashMap::new();

    let flush = |cur: &mut HashMap<&'static str, String>, list: &mut Vec<DriverPackageItem>| {
        let Some(pub_name) = cur.remove("published") else {
            cur.clear();
            return;
        };
        let pub_lower = pub_name.trim().to_ascii_lowercase();
        if !pub_lower.starts_with("oem") || !pub_lower.ends_with(".inf") {
            cur.clear();
            return;
        }
        let orig = cur.remove("original").unwrap_or_default();
        let provider = cur.remove("provider").unwrap_or_else(|| "未知厂商".into());
        let class_name = cur.remove("class").unwrap_or_else(|| "Other".into());
        let ver_raw = cur.remove("version").unwrap_or_default();
        // pnputil emits "MM/DD/YYYY 1.2.3.4"
        let (date, version) = match ver_raw.split_once(' ') {
            Some((d, v)) => (d.trim().to_string(), v.trim().to_string()),
            None => (String::new(), ver_raw.trim().to_string()),
        };
        let mut active_devices = active.get(&pub_lower).cloned().unwrap_or_default();
        let class_protected = is_protected_driver_class(&class_name);
        if class_protected && active_devices.is_empty() {
            active_devices.push(protected_driver_class_reason(&class_name).to_string());
        }
        let is_in_use = !active_devices.is_empty() || class_protected;
        let class_label = driver_class_cn(&class_name).to_string();
        list.push(DriverPackageItem {
            published_name: pub_lower,
            original_name: orig,
            provider,
            class_name,
            class_label,
            version,
            date,
            is_in_use,
            active_devices,
            size_bytes: 0,
            superseded: false,
        });
        cur.clear();
    };

    for line in out.stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if cur.contains_key("published") {
                flush(&mut cur, &mut raw_items);
            }
            continue;
        }
        let Some((k, v)) = trimmed.split_once(':').or_else(|| trimmed.split_once('：')) else {
            continue;
        };
        let key = k.trim();
        let val = v.trim().to_string();
        if key.contains("发布名称") || key.eq_ignore_ascii_case("Published Name") {
            if cur.contains_key("published") {
                flush(&mut cur, &mut raw_items);
            }
            cur.insert("published", val);
        } else if key.contains("原始名称") || key.eq_ignore_ascii_case("Original Name") {
            cur.insert("original", val);
        } else if key.contains("提供程序名称") || key.eq_ignore_ascii_case("Provider Name") {
            cur.insert("provider", val);
        } else if key.contains("类名") || key.eq_ignore_ascii_case("Class Name") {
            cur.insert("class", val);
        } else if key.contains("驱动程序版本") || key.eq_ignore_ascii_case("Driver Version") {
            cur.insert("version", val);
        }
    }
    if cur.contains_key("published") {
        flush(&mut cur, &mut raw_items);
    }

    let exact_folders: HashSet<String> = raw_items
        .iter()
        .filter_map(|d| db_folders.get(&d.published_name).cloned())
        .collect();
    let needed_infs: HashSet<String> = raw_items
        .iter()
        .filter(|d| !db_folders.contains_key(&d.published_name) && !d.original_name.is_empty())
        .map(|d| d.original_name.to_ascii_lowercase())
        .collect();
    let (sizes_by_folder, sizes_by_inf) = find_repo_sizes_for(&needed_infs, &exact_folders);
    for d in &mut raw_items {
        if let Some(folder) = db_folders.get(&d.published_name) {
            if let Some(&sz) = sizes_by_folder.get(folder) {
                d.size_bytes = sz;
                continue;
            }
        }
        if !d.original_name.is_empty() {
            d.size_bytes = sizes_by_inf
                .get(&d.original_name.to_ascii_lowercase())
                .copied()
                .unwrap_or(0);
        }
    }

    // Mark unused copies sharing (original_name, provider, class_name) with an active version as `superseded`.
    let active_tuples: HashSet<(String, String, String)> = raw_items
        .iter()
        .filter(|d| d.is_in_use && !d.original_name.is_empty())
        .map(|d| {
            (
                d.original_name.to_ascii_lowercase(),
                d.provider.to_ascii_lowercase(),
                d.class_name.to_ascii_lowercase(),
            )
        })
        .collect();
    for d in &mut raw_items {
        if !d.is_in_use
            && active_tuples.contains(&(
                d.original_name.to_ascii_lowercase(),
                d.provider.to_ascii_lowercase(),
                d.class_name.to_ascii_lowercase(),
            ))
        {
            d.superseded = true;
        }
    }

    raw_items.sort_by(|a, b| {
        b.superseded
            .cmp(&a.superseded)
            .then_with(|| a.is_in_use.cmp(&b.is_in_use))
            .then_with(|| b.size_bytes.cmp(&a.size_bytes))
    });

    let total_size_bytes: u64 = raw_items.iter().map(|d| d.size_bytes).sum();
    let reclaimable_bytes: u64 = raw_items
        .iter()
        .filter(|d| !d.is_in_use)
        .map(|d| d.size_bytes)
        .sum();
    let unused_count = raw_items.iter().filter(|d| !d.is_in_use).count();

    Ok(DriverStoreSnapshot {
        drivers: raw_items,
        total_size_bytes,
        reclaimable_bytes,
        unused_count,
    })
}

fn find_driver_class_by_published_name(inf_lower: &str) -> Option<String> {
    let out = win_util::run_hidden_oem("pnputil.exe", &["/enum-drivers"]).ok()?;
    let mut cur_pub: Option<String> = None;
    let mut cur_class: Option<String> = None;
    for line in out.stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if cur_pub.as_deref() == Some(inf_lower) {
                return cur_class;
            }
            cur_pub = None;
            cur_class = None;
            continue;
        }
        let Some((k, v)) = trimmed.split_once(':').or_else(|| trimmed.split_once('：')) else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if key.contains("发布名称") || key.eq_ignore_ascii_case("Published Name") {
            if cur_pub.as_deref() == Some(inf_lower) {
                return cur_class;
            }
            cur_pub = Some(val.to_ascii_lowercase());
            cur_class = None;
        } else if key.contains("类名") || key.eq_ignore_ascii_case("Class Name") {
            cur_class = Some(val.to_string());
        }
    }
    if cur_pub.as_deref() == Some(inf_lower) {
        return cur_class;
    }
    None
}

pub fn delete_driver_store_direct(published_name: &str) -> AppResult<Value> {
    let inf = validate_oem_inf(published_name)?;
    let active = active_driver_map();
    if let Some(devs) = active.get(&inf) {
        return Err(AppError::InvalidInput(format!(
            "驱动 {inf} 正被活动设备使用（{}），为防蓝屏/黑屏已拒绝删除",
            devs.join(", ")
        )));
    }
    if let Some(cls) = find_driver_class_by_published_name(&inf) {
        if is_protected_driver_class(&cls) {
            return Err(AppError::InvalidInput(format!(
                "安全保护：{inf} 属于 {cls} 类型（{}），已禁止删除以免破坏关联硬件",
                protected_driver_class_reason(&cls)
            )));
        }
    }
    // Cross-check `pnputil /enum-devices /drivers` so DCH Extension / ExtendedInfs drivers
    // attached to any present or non-present device are never removed.
    if let Ok(dev_out) = win_util::run_hidden_oem("pnputil.exe", &["/enum-devices", "/drivers"]) {
        if dev_out.code == 0 {
            let refs = parse_pnputil_device_driver_refs(&dev_out.stdout);
            if refs.contains(&inf) {
                return Err(AppError::InvalidInput(format!(
                    "安全保护：驱动 {inf} 仍被系统设备引用（含 DCH 扩展驱动），已拒绝删除"
                )));
            }
        }
    }
    // Intentionally omit `/force` so Windows itself acts as a second safety net against removing active drivers.
    let out = win_util::run_hidden_oem("pnputil.exe", &["/delete-driver", &inf])?;
    if out.code != 0 {
        return Err(AppError::System(format!(
            "删除驱动包 {inf} 失败（可能仍被某设备占用）: {} {}",
            out.stdout.trim(),
            out.stderr.trim()
        )));
    }
    Ok(json!({ "deleted": inf, "output": out.stdout.trim() }))
}

pub struct DriverDeleteAction;

impl ActionHandler for DriverDeleteAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "software.driver.delete".into(),
            module: "software".into(),
            title: "清理旧版未使用驱动包".into(),
            description: "通过 pnputil 安全移除 DriverStore 中未在使用的第三方 oem*.inf 旧驱动（不强制删活动驱动）".into(),
            risk: RiskLevel::High,
            requires_elevation: true,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let inf = validate_oem_inf(
            input
                .get("publishedName")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少 publishedName".into()))?,
        )?;
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("从 DriverStore 删除未使用的驱动包 {inf}"),
            requires_elevation: true,
            risk: RiskLevel::High,
            before: json!({ "publishedName": inf }),
            after: json!({ "deleted": true }),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let inf = validate_oem_inf(
            input
                .get("publishedName")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少 publishedName".into()))?,
        )?;
        let res = ctx.elevated.execute(ElevatedCommand::DriverStoreDelete {
            published_name: inf.clone(),
        })?;
        Ok((format!("已安全移除旧驱动包 {inf}"), res, true))
    }
}

// ==================== Windows Optional Features & Runtimes ====================

struct CuratedFeature {
    name: &'static str,
    label: &'static str,
    desc: &'static str,
}

const CURATED_FEATURES: &[CuratedFeature] = &[
    CuratedFeature {
        name: "Microsoft-Windows-Subsystem-Linux",
        label: "适用于 Linux 的 Windows 子系统 (WSL)",
        desc: "在 Windows 里原生运行 Ubuntu 等 Linux 环境，开发常用。",
    },
    CuratedFeature {
        name: "VirtualMachinePlatform",
        label: "虚拟机平台 (WSL2 核心依赖)",
        desc: "WSL2、Android 子系统等轻量虚拟化功能的基础开关。",
    },
    CuratedFeature {
        name: "Microsoft-Hyper-V-All",
        label: "Hyper-V 虚拟机全套",
        desc: "微软自带专业虚拟机管理器（开启后会启用 Hypervisor，可能影响部分老安卓模拟器）。",
    },
    CuratedFeature {
        name: "Containers-DisposableClientVM",
        label: "Windows 沙盒 (Sandbox)",
        desc: "一键启动一次性的干净 Windows 桌面，用来测试可疑安装包，关掉即销毁。",
    },
    CuratedFeature {
        name: "NetFx3",
        label: ".NET Framework 3.5（含 2.0 / 3.0）",
        desc: "部分经典老游戏和传统办公软件依赖此老版运行库。",
    },
    CuratedFeature {
        name: "Containers",
        label: "Windows 容器",
        desc: "运行 Windows 原生容器（一般用 Docker Desktop/WSL2 Linux 容器时无需开启）。",
    },
    CuratedFeature {
        name: "TelnetClient",
        label: "Telnet 客户端",
        desc: "用于命令行快速测试远程 TCP 端口连通性的小工具。",
    },
    CuratedFeature {
        name: "TFTP",
        label: "TFTP 客户端",
        desc: "用于路由器刷机或局域网简易文件传输的命令行工具。",
    },
];

pub fn validate_optional_feature(name: &str) -> AppResult<String> {
    let clean = name.trim();
    if CURATED_FEATURES.iter().any(|f| f.name == clean) {
        return Ok(clean.to_string());
    }
    Err(AppError::InvalidInput(format!(
        "仅允许操作白名单内的安全 Windows 可选功能: {clean}"
    )))
}

fn check_runtimes() -> Vec<RuntimeCheckItem> {
    let apps = list_installed_apps().unwrap_or_default();
    let find_vc = |years: &[&str], arch: &str| -> (bool, String) {
        let mut matches: Vec<String> = apps
            .iter()
            .filter(|a| {
                let l = a.name.to_ascii_lowercase();
                l.contains("visual c++")
                    && (l.contains("redistributable") || l.contains("可再发行"))
                    && years.iter().any(|y| l.contains(y))
                    && l.contains(arch)
            })
            .map(|a| {
                if a.version.is_empty() {
                    a.name.clone()
                } else {
                    a.version.clone()
                }
            })
            .collect();
        matches.sort();
        matches.dedup();
        if matches.is_empty() {
            (false, "未检测到".into())
        } else {
            (true, matches.into_iter().last().unwrap_or_default())
        }
    };

    let (vc22_x64, vc22_x64_v) = find_vc(&["2015-2022", "2015-2019", "2022", "2017", "2026"], "x64");
    let (vc22_x86, vc22_x86_v) = find_vc(&["2015-2022", "2015-2019", "2022", "2017", "2026"], "x86");
    let (vc13_x64, vc13_x64_v) = find_vc(&["2013"], "x64");
    let (vc12_x64, vc12_x64_v) = find_vc(&["2012"], "x64");
    let (vc10_x64, vc10_x64_v) = find_vc(&["2010"], "x64");

    // .NET Framework 4.x release DWORD
    let nfx_rel = reg::read_dword(
        RegHive::Hklm,
        r"SOFTWARE\Microsoft\NET Framework Setup\NDP\v4\Full",
        "Release",
        false,
    );
    let (nfx_ok, nfx_ver) = match nfx_rel {
        Some(r) if r >= 533320 => (true, format!("4.8.1 (Release {r})")),
        Some(r) if r >= 528040 => (true, format!("4.8 (Release {r})")),
        Some(r) => (true, format!("4.x (Release {r})")),
        None => (false, "未检测到".into()),
    };

    // Modern .NET runtimes
    let dotnet_out = win_util::run_hidden_utf8("dotnet.exe", &["--list-runtimes"])
        .ok()
        .filter(|o| o.code == 0)
        .map(|o| o.stdout)
        .unwrap_or_default();
    let has_net8 = dotnet_out.lines().any(|l| l.contains("WindowsDesktop.App 8."));
    let net8_ver = dotnet_out
        .lines()
        .rev()
        .find(|l| l.contains("WindowsDesktop.App 8."))
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("未安装")
        .to_string();
    let has_net9 = dotnet_out
        .lines()
        .any(|l| l.contains("WindowsDesktop.App 9.") || l.contains("WindowsDesktop.App 10."));
    let net9_ver = dotnet_out
        .lines()
        .rev()
        .find(|l| l.contains("WindowsDesktop.App 9.") || l.contains("WindowsDesktop.App 10."))
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("未安装")
        .to_string();

    let sysroot = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let sys32 = Path::new(&sysroot).join("System32");
    let has_dx9 = sys32.join("d3dx9_43.dll").is_file();
    let has_dx12 = sys32.join("d3d12.dll").is_file();

    vec![
        RuntimeCheckItem {
            id: "vc_2022_x64".into(),
            label: "Visual C++ 2015–2022 (64位)".into(),
            category: "C++ 运行库".into(),
            installed: vc22_x64,
            version_detail: vc22_x64_v,
            friendly_desc: "绝大多数现代软件与 64 位 3A 游戏必装运行库。".into(),
            winget_id: Some("Microsoft.VCRedist.2015+.x64".into()),
        },
        RuntimeCheckItem {
            id: "vc_2022_x86".into(),
            label: "Visual C++ 2015–2022 (32位)".into(),
            category: "C++ 运行库".into(),
            installed: vc22_x86,
            version_detail: vc22_x86_v,
            friendly_desc: "32 位客户端、插件和游戏启动器常依赖此组件。".into(),
            winget_id: Some("Microsoft.VCRedist.2015+.x86".into()),
        },
        RuntimeCheckItem {
            id: "vc_2013_x64".into(),
            label: "Visual C++ 2013 (64位)".into(),
            category: "C++ 运行库".into(),
            installed: vc13_x64,
            version_detail: vc13_x64_v,
            friendly_desc: "缺少时老游戏常报 msvcr120.dll / msvcp120.dll 丢失。".into(),
            winget_id: Some("Microsoft.VCRedist.2013.x64".into()),
        },
        RuntimeCheckItem {
            id: "vc_2012_x64".into(),
            label: "Visual C++ 2012 (64位)".into(),
            category: "C++ 运行库".into(),
            installed: vc12_x64,
            version_detail: vc12_x64_v,
            friendly_desc: "缺少时部分软件报 msvcr110.dll 丢失。".into(),
            winget_id: Some("Microsoft.VCRedist.2012.x64".into()),
        },
        RuntimeCheckItem {
            id: "vc_2010_x64".into(),
            label: "Visual C++ 2010 (64位)".into(),
            category: "C++ 运行库".into(),
            installed: vc10_x64,
            version_detail: vc10_x64_v,
            friendly_desc: "经典老游戏/工具依赖（msvcr100.dll）。".into(),
            winget_id: Some("Microsoft.VCRedist.2010.x64".into()),
        },
        RuntimeCheckItem {
            id: "netfx_48".into(),
            label: ".NET Framework 4.8 / 4.8.1".into(),
            category: ".NET 环境".into(),
            installed: nfx_ok,
            version_detail: nfx_ver,
            friendly_desc: "Windows 11 内置桌面软件运行环境。".into(),
            winget_id: None,
        },
        RuntimeCheckItem {
            id: "dotnet_8_desktop".into(),
            label: ".NET 8 桌面运行时 (LTS)".into(),
            category: ".NET 环境".into(),
            installed: has_net8,
            version_detail: net8_ver,
            friendly_desc: "大量开源 WinUI / WPF 桌面工具使用的长期支持版本。".into(),
            winget_id: Some("Microsoft.DotNet.DesktopRuntime.8".into()),
        },
        RuntimeCheckItem {
            id: "dotnet_9_desktop".into(),
            label: ".NET 9 / 10 桌面运行时".into(),
            category: ".NET 环境".into(),
            installed: has_net9,
            version_detail: net9_ver,
            friendly_desc: "较新 C# 桌面工具（如新版图吧工具箱）所需运行环境。".into(),
            winget_id: Some("Microsoft.DotNet.DesktopRuntime.9".into()),
        },
        RuntimeCheckItem {
            id: "dx12".into(),
            label: "DirectX 12 核心运行库".into(),
            category: "图形组件".into(),
            installed: has_dx12,
            version_detail: if has_dx12 { "系统内置正常".into() } else { "缺失 d3d12.dll".into() },
            friendly_desc: "Windows 11 现代游戏图形接口。".into(),
            winget_id: None,
        },
        RuntimeCheckItem {
            id: "dx9_legacy".into(),
            label: "DirectX 9.0c 扩展组件 (d3dx9_43)".into(),
            category: "图形组件".into(),
            installed: has_dx9,
            version_detail: if has_dx9 { "已就绪".into() } else { "未检测到（老游戏报 d3dx9_43.dll 缺失时需补装）".into() },
            friendly_desc: "部分 DX9 经典老游戏需要的旧版扩展 DLL。".into(),
            winget_id: Some("Microsoft.DirectX".into()),
        },
    ]
}

pub fn get_features_and_runtimes() -> AppResult<FeaturesRuntimesSnapshot> {
    // Query DISM optional features via WMI Win32_OptionalFeature (fast & works WITHOUT admin!)
    let names_ps: Vec<String> = CURATED_FEATURES
        .iter()
        .map(|f| format!("'{}'", f.name))
        .collect();
    let script = format!(
        "@(Get-CimInstance Win32_OptionalFeature -ErrorAction SilentlyContinue | \
         Where-Object {{ $_.Name -in @({}) }} | \
         ForEach-Object {{ [PSCustomObject]@{{ Name = [string]$_.Name; State = [int]$_.InstallState }} }}) | \
         ConvertTo-Json -Compress",
        names_ps.join(",")
    );
    let mut state_map: HashMap<String, i64> = HashMap::new();
    if let Ok(out) = win_util::run_powershell_utf8(&script) {
        let t = out.stdout.trim();
        if !t.is_empty() {
            let vals: Vec<Value> = match serde_json::from_str::<Value>(t) {
                Ok(Value::Array(a)) => a,
                Ok(v @ Value::Object(_)) => vec![v],
                _ => Vec::new(),
            };
            for v in vals {
                if let (Some(n), Some(s)) = (
                    v.get("Name").and_then(Value::as_str),
                    v.get("State").and_then(Value::as_i64),
                ) {
                    state_map.insert(n.to_string(), s);
                }
            }
        }
    }

    let features = CURATED_FEATURES
        .iter()
        .map(|f| {
            // Win32_OptionalFeature InstallState: 1 = Enabled, 2 = Disabled, 3 = Absent
            let st = state_map.get(f.name).copied().unwrap_or(0);
            let enabled = st == 1;
            let raw_state = match st {
                1 => "已启用".into(),
                2 => "未启用".into(),
                3 => "未安装载荷".into(),
                _ => "当前系统不可用/未知".into(),
            };
            WindowsOptionalFeature {
                name: f.name.to_string(),
                label: f.label.to_string(),
                friendly_desc: f.desc.to_string(),
                enabled,
                raw_state,
                needs_reboot: matches!(
                    f.name,
                    "Microsoft-Hyper-V-All"
                        | "Containers-DisposableClientVM"
                        | "Microsoft-Windows-Subsystem-Linux"
                        | "VirtualMachinePlatform"
                ),
                safe_toggle: st == 1 || st == 2 || (st == 3 && f.name == "NetFx3"),
            }
        })
        .collect();

    Ok(FeaturesRuntimesSnapshot {
        features,
        runtimes: check_runtimes(),
        winget_available: check_winget_available(),
    })
}

/// Queries live `Win32_OptionalFeature` `InstallState` for a single validated feature name
/// (`1` = Enabled, `2` = Disabled, `3` = Absent; works without Admin).
fn query_optional_feature_state(feature_name: &str) -> AppResult<Option<i64>> {
    let fname = validate_optional_feature(feature_name)?;
    let name_expr = win_util::ps_utf8_expr(&fname);
    let script = format!(
        "$n = {name_expr}; \
         $f = Get-CimInstance Win32_OptionalFeature -ErrorAction SilentlyContinue | \
           Where-Object {{ $_.Name -eq $n }} | Select-Object -First 1; \
         if ($null -eq $f) {{ 'null' }} else {{ [string][int]$f.InstallState }}"
    );
    let out = win_util::run_powershell_utf8(&script)?;
    let t = out.stdout.trim();
    if t.is_empty() || t == "null" {
        return Ok(None);
    }
    Ok(t.parse::<i64>().ok())
}

pub fn toggle_windows_feature_direct(feature_name: &str, enable: bool) -> AppResult<Value> {
    let fname = validate_optional_feature(feature_name)?;
    let flag = if enable {
        "/Enable-Feature"
    } else {
        "/Disable-Feature"
    };
    let feat_arg = format!("/FeatureName:{fname}");
    let args: Vec<&str> = if enable {
        vec!["/Online", flag, &feat_arg, "/All", "/NoRestart"]
    } else {
        vec!["/Online", flag, &feat_arg, "/NoRestart"]
    };
    let out = win_util::run_hidden_oem("dism.exe", &args)?;
    // 3010 = ERROR_SUCCESS_REBOOT_REQUIRED
    if out.code != 0 && out.code != 3010 {
        return Err(AppError::System(format!(
            "DISM 切换 {fname} 失败（返回码 {}）: {}",
            out.code,
            out.stdout.trim()
        )));
    }
    Ok(json!({
        "feature": fname,
        "enabled": enable,
        "rebootRequired": out.code == 3010
    }))
}

pub struct WindowsFeatureToggleAction;

impl ActionHandler for WindowsFeatureToggleAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "software.feature.toggle".into(),
            module: "software".into(),
            title: "开关 Windows 可选功能".into(),
            description: "通过 DISM 启用或关闭 WSL、沙盒、Hyper-V、.NET 3.5 等系统功能（支持回滚）".into(),
            risk: RiskLevel::High,
            requires_elevation: true,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let fname = validate_optional_feature(
            input
                .get("featureName")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少 featureName".into()))?,
        )?;
        let enable = input
            .get("enable")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::InvalidInput("缺少 enable".into()))?;
        let label = CURATED_FEATURES
            .iter()
            .find(|f| f.name == fname)
            .map(|f| f.label)
            .unwrap_or(&fname);
        let raw_state = query_optional_feature_state(&fname)?;
        let Some(st) = raw_state else {
            return Err(AppError::NotFound(format!(
                "当前 Windows 版本未检测到可选功能「{label}」({fname})"
            )));
        };
        let cur_enabled = st == 1;
        let impact_note = if !enable
            && matches!(
                fname.as_str(),
                "VirtualMachinePlatform" | "Microsoft-Hyper-V-All"
            ) {
            "（警告：关闭后可能影响 WSL2、Docker Desktop、Windows 沙盒及内核隔离/HVCI）"
        } else {
            "（部分功能需重启生效）"
        };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!(
                "{} Windows 可选功能「{label}」{impact_note}",
                if enable { "启用" } else { "关闭" }
            ),
            requires_elevation: true,
            risk: RiskLevel::High,
            before: json!({
                "featureName": fname,
                "enabled": cur_enabled,
                "installState": st
            }),
            after: json!({
                "featureName": fname,
                "enabled": enable
            }),
            changed: cur_enabled != enable,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let fname = validate_optional_feature(
            input
                .get("featureName")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少 featureName".into()))?,
        )?;
        let enable = input
            .get("enable")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::InvalidInput("缺少 enable".into()))?;
        let res = ctx.elevated.execute(ElevatedCommand::WindowsFeatureToggle {
            feature_name: fname.clone(),
            enable,
        })?;
        let reboot = res.get("rebootRequired").and_then(Value::as_bool).unwrap_or(false);
        let msg = format!(
            "已{} {fname}{}",
            if enable { "启用" } else { "关闭" },
            if reboot { "（重启电脑后完全生效）" } else { "" }
        );
        Ok((msg, res, true))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let fname = snapshot
            .get("featureName")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 featureName".into()))?;
        let prev = snapshot
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 enabled".into()))?;
        let res = ctx.elevated.execute(ElevatedCommand::WindowsFeatureToggle {
            feature_name: fname.to_string(),
            enable: prev,
        })?;
        Ok((
            format!("已回滚可选功能 {fname} 为 {}", if prev { "启用" } else { "关闭" }),
            res,
            true,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_oem_inf_and_winget_ids() {
        assert_eq!(validate_oem_inf("OEM42.INF").unwrap(), "oem42.inf");
        assert!(validate_oem_inf("disk.inf").is_err());
        assert!(validate_oem_inf("oem1.inf & calc").is_err());
        assert!(validate_oem_inf("oem.inf").is_err());

        assert_eq!(validate_winget_id("Microsoft.PowerToys").unwrap(), "Microsoft.PowerToys");
        assert!(validate_winget_id("--bad").is_err());
        assert!(validate_winget_id("a;b").is_err());
        assert!(validate_winget_id(r"Foo\Bar").is_err());

        assert!(is_protected_winget_uninstall("Microsoft.EdgeWebView2Runtime"));
        assert!(is_protected_winget_uninstall("Microsoft.AppInstaller"));
        assert!(is_protected_winget_uninstall("Microsoft.VCRedist.2015+.x64"));
        assert!(is_protected_winget_uninstall("Microsoft.VCRedist.2013.x86"));
        assert!(!is_protected_winget_uninstall("7zip.7zip"));
        assert!(!is_protected_winget_uninstall("Microsoft.VisualStudioCode"));
    }

    #[test]
    fn protects_dch_extension_softwarecomponent_firmware_and_parses_device_refs() {
        assert!(is_protected_driver_class("Extension"));
        assert!(is_protected_driver_class("SoftwareComponent"));
        assert!(is_protected_driver_class("Firmware"));
        assert!(!is_protected_driver_class("Display"));
        assert!(!is_protected_driver_class("Net"));

        let sample = "\
Instance ID:                PCI\\VEN_8086&DEV_7D55
Driver Name:                oem40.inf
Extension Driver Names:     oem52.inf
    Driver Name:            oem55.inf
";
        let refs = parse_pnputil_device_driver_refs(sample);
        assert!(refs.contains("oem40.inf"));
        assert!(refs.contains("oem52.inf"));
        assert!(refs.contains("oem55.inf"));
        assert!(!refs.contains("oem99.inf"));
    }

    #[test]
    fn splits_winget_table_columns() {
        let sample = "\
名称                 ID                      版本      可用      源
-----------------------------------------------------------------------
Visual Studio Code   Microsoft.VisualStudioCode  1.95.0  1.96.1  winget
7-Zip 24.08          7zip.7zip               24.08     24.09     winget
2 个可用升级。
";
        let rows = parse_winget_table(sample);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][1], "Microsoft.VisualStudioCode");
        assert_eq!(rows[1][3], "24.09");
    }
}
