use serde_json::{json, Value};

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::types::{
    ActionPreview, ActionSpec, ElevatedCommand, RiskLevel, ScheduledTaskEntry, ServiceEntry,
    ServicesSnapshot,
};
use crate::core::win_util::{run_hidden_oem, run_powershell_utf8};

/// Core Windows services that must never be stopped or disabled via WinDeck.
pub const PROTECTED_SERVICES: &[&str] = &[
    "rpcss",
    "rpceptmapper",
    "dcomlaunch",
    "lsm",
    "samss",
    "windefend",
    "mdcoresvc",
    "wdnisdrv",
    "sense",
    "securityhealthservice",
    "wscsvc",
    "bfe",
    "mpssvc",
    "eventlog",
    "schedule",
    "plugplay",
    "power",
    "profsvc",
    "cryptsvc",
    "dhcp",
    "dnscache",
    "nsi",
    "netprofm",
    "nlasvc",
    "lanmanworkstation",
    "winmgmt",
    "brokerinfrastructure",
    "coremessagingregistrar",
    "staterepository",
    "systemeventsbroker",
    "usermanager",
    "gpsvc",
    "trustedinstaller",
    "vaultsvc",
    "keyiso",
    "audiosrv",
    "audioendpointbuilder",
    "sppsvc",
    "vds",
    "deviceinstall",
    "systemsettingsbroker",
    "ncbservice",
    "timebrokersvc",
    "textinputmanagementservice",
    "cbdhsvc",
    "themes",
    "uxsms",
    // Critical Win11 UAC, MSIX/Store/Start, Windows Hello, Shell, Network & Storage services
    "appinfo",
    "appxsvc",
    "clipsvc",
    "tokenbroker",
    "installservice",
    "licensemanager",
    "ngcsvc",
    "ngcctnrsvc",
    "seclogon",
    "dispbrokerdesktopsvc",
    "camsvc",
    "eventsystem",
    "sens",
    "wlansvc",
    "netman",
    "dsmsvc",
    "storsvc",
    "wsearch",
];

struct KnownServiceRule {
    needle: &'static str,
    desc: &'static str,
    advice: &'static str,
    label: &'static str,
}

const KNOWN_SERVICE_RULES: &[KnownServiceRule] = &[
    KnownServiceRule {
        needle: "armoury",
        desc: "华硕 Armoury Crate 奥创控制中心后台服务（灯光/风扇/驱动）",
        advice: "neutral",
        label: "按需保留",
    },
    KnownServiceRule {
        needle: "asus",
        desc: "华硕主板或外设配套后台服务",
        advice: "safe_to_manual",
        label: "可改手动",
    },
    KnownServiceRule {
        needle: "nvdisplay",
        desc: "NVIDIA 显卡驱动核心显示服务（关闭会影响控制面板与分辨率）",
        advice: "recommend_keep",
        label: "建议保留",
    },
    KnownServiceRule {
        needle: "nvidia",
        desc: "NVIDIA 显卡或 GeForce/App 配套后台服务",
        advice: "neutral",
        label: "按需保留",
    },
    KnownServiceRule {
        needle: "nvcontainer",
        desc: "NVIDIA 驱动容器服务（承载浮层/录屏/控制面板）",
        advice: "recommend_keep",
        label: "建议保留",
    },
    KnownServiceRule {
        needle: "igfx",
        desc: "Intel 核显配套控制与显示服务",
        advice: "neutral",
        label: "按需保留",
    },
    KnownServiceRule {
        needle: "intel",
        desc: "Intel 芯片组 / 网卡 / 平台驱动配套服务",
        advice: "recommend_keep",
        label: "建议保留",
    },
    KnownServiceRule {
        needle: "realtek",
        desc: "Realtek 声卡或网卡驱动后台服务",
        advice: "recommend_keep",
        label: "建议保留",
    },
    KnownServiceRule {
        needle: "gameviewer",
        desc: "网易 UU 远程（GameViewer）后台服务（关闭后将无法远程连入本机）",
        advice: "recommend_keep",
        label: "远程软件",
    },
    KnownServiceRule {
        needle: "sunlogin",
        desc: "向日葵远程控制后台服务（关闭后将无法远程连入本机）",
        advice: "recommend_keep",
        label: "远程软件",
    },
    KnownServiceRule {
        needle: "oray",
        desc: "贝锐 / 向日葵虚拟屏或远程连接服务",
        advice: "recommend_keep",
        label: "远程软件",
    },
    KnownServiceRule {
        needle: "todesk",
        desc: "ToDesk 远程控制后台服务（关闭后无法远程连入）",
        advice: "recommend_keep",
        label: "远程软件",
    },
    KnownServiceRule {
        needle: "steam",
        desc: "Steam 客户端辅助服务（游戏安装/反作弊修复，一般保持手动）",
        advice: "safe_to_manual",
        label: "可改手动",
    },
    KnownServiceRule {
        needle: "epic",
        desc: "Epic Games 在线辅助服务",
        advice: "safe_to_manual",
        label: "可改手动",
    },
    KnownServiceRule {
        needle: "googleupdate",
        desc: "Google Chrome 后台静默更新服务",
        advice: "safe_to_manual",
        label: "可改手动",
    },
    KnownServiceRule {
        needle: "gupdate",
        desc: "Google 软件后台自动更新服务",
        advice: "safe_to_manual",
        label: "可改手动",
    },
    KnownServiceRule {
        needle: "edgeupdate",
        desc: "Microsoft Edge 浏览器后台自动更新服务",
        advice: "safe_to_manual",
        label: "可改手动",
    },
    KnownServiceRule {
        needle: "adobe",
        desc: "Adobe 创意软件后台更新或正版校验服务",
        advice: "safe_to_manual",
        label: "可改手动",
    },
    KnownServiceRule {
        needle: "wps",
        desc: "WPS Office 云同步/后台更新驻留服务",
        advice: "recommend_disable",
        label: "建议改手动/禁",
    },
    KnownServiceRule {
        needle: "kingsoft",
        desc: "金山 / WPS 后台辅助服务",
        advice: "safe_to_manual",
        label: "可改手动",
    },
    KnownServiceRule {
        needle: "quark",
        desc: "夸克网盘/浏览器后台更新服务",
        advice: "recommend_disable",
        label: "建议关闭",
    },
    KnownServiceRule {
        needle: "baidu",
        desc: "百度系软件后台更新/传输驻留服务",
        advice: "recommend_disable",
        label: "建议关闭",
    },
    KnownServiceRule {
        needle: "everything",
        desc: "Everything 文件秒搜的 NTFS 索引服务（极低占用，推荐保留）",
        advice: "recommend_keep",
        label: "建议保留",
    },
    KnownServiceRule {
        needle: "tailscale",
        desc: "Tailscale 异地组网 VPN 后台服务",
        advice: "recommend_keep",
        label: "组网服务",
    },
    KnownServiceRule {
        needle: "zerotier",
        desc: "ZeroTier 虚拟局域网后台服务",
        advice: "recommend_keep",
        label: "组网服务",
    },
    KnownServiceRule {
        needle: "docker",
        desc: "Docker Desktop 容器引擎后台服务",
        advice: "safe_to_manual",
        label: "按需启用",
    },
    KnownServiceRule {
        needle: "wslservice",
        desc: "Windows Linux 子系统 (WSL2) 核心管理服务",
        advice: "safe_to_manual",
        label: "按需启用",
    },
    KnownServiceRule {
        needle: "clash",
        desc: "代理客户端虚拟网卡 / TUN 核心服务",
        advice: "neutral",
        label: "网络代理",
    },
    KnownServiceRule {
        needle: "mihomo",
        desc: "Mihomo (Clash Meta) 代理内核服务",
        advice: "neutral",
        label: "网络代理",
    },
    KnownServiceRule {
        needle: "verykuai",
        desc: "VeryKuai 加速器 / 虚拟网卡服务",
        advice: "safe_to_manual",
        label: "可改手动",
    },
    KnownServiceRule {
        needle: "spooler",
        desc: "Windows 打印后台处理服务（没有打印机时可改为手动）",
        advice: "safe_to_manual",
        label: "可改手动",
    },
    KnownServiceRule {
        needle: "sysmain",
        desc: "Windows 内存预读加速服务（NVMe 固态硬盘通常影响不大）",
        advice: "neutral",
        label: "系统可选",
    },
    KnownServiceRule {
        needle: "wsearch",
        desc: "Windows 核心搜索索引服务（停止或禁用会导致 Win11 开始菜单与资源管理器搜索异常，已锁定保护）",
        advice: "recommend_keep",
        label: "系统保护",
    },
    KnownServiceRule {
        needle: "termservice",
        desc: "Windows 远程桌面 (RDP) 核心服务",
        advice: "neutral",
        label: "远程桌面",
    },
    KnownServiceRule {
        needle: "diagtrack",
        desc: "Windows 诊断数据与遥测收集服务",
        advice: "safe_to_manual",
        label: "可改手动",
    },
    KnownServiceRule {
        needle: "wuauserv",
        desc: "Windows 更新服务（建议通过「安全与更新」页暂停更新而非硬禁）",
        advice: "recommend_keep",
        label: "建议保留",
    },
    KnownServiceRule {
        needle: "usosvc",
        desc: "Windows 更新编排器系统服务（建议通过「安全与更新」页管理更新策略）",
        advice: "recommend_keep",
        label: "系统服务",
    },
    KnownServiceRule {
        needle: "waasmedicsvc",
        desc: "Windows 更新修复系统服务（保障更新组件完整）",
        advice: "recommend_keep",
        label: "系统服务",
    },
    KnownServiceRule {
        needle: "uhssvc",
        desc: "Microsoft Update Health 更新健康辅助系统服务",
        advice: "recommend_keep",
        label: "系统服务",
    },
];

pub fn validate_service_name(name: &str) -> AppResult<String> {
    let clean = name.trim();
    if clean.is_empty() || clean.len() > 128 {
        return Err(AppError::InvalidInput("服务名称长度不合法".into()));
    }
    if clean.starts_with('-') || clean.starts_with('/') || clean.contains("..") {
        return Err(AppError::InvalidInput("服务名称包含非法前缀或路径字符".into()));
    }
    if !clean
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ' ' | '$'))
    {
        return Err(AppError::InvalidInput("服务名称包含不允许的字符".into()));
    }
    Ok(clean.to_string())
}

pub fn is_protected_service(name: &str) -> bool {
    let lower = name.trim().to_lowercase();
    // Per-user Windows services often look like `CDPUserSvc_4a2f1`.
    let base = lower.split('_').next().unwrap_or(&lower);
    PROTECTED_SERVICES.iter().any(|&p| p == lower || p == base)
}

pub fn normalize_start_mode(mode: &str, delayed: bool) -> String {
    match mode.trim().to_lowercase().as_str() {
        "auto" | "automatic" => {
            if delayed {
                "delayed".into()
            } else {
                "auto".into()
            }
        }
        "delayed" | "delayed-auto" | "automatic (delayed start)" => "delayed".into(),
        "manual" | "demand" => "manual".into(),
        "disabled" => "disabled".into(),
        other => other.to_string(),
    }
}

fn is_microsoft_service(path_name: &str, name: &str) -> bool {
    if is_protected_service(name) {
        return true;
    }
    let name_lower = name.trim().to_ascii_lowercase();
    if matches!(
        name_lower.as_str(),
        "usosvc" | "waasmedicsvc" | "uhssvc" | "wuauserv" | "dosvc" | "bits"
    ) {
        return true;
    }
    let lower = path_name.to_lowercase();
    if lower.is_empty() {
        return true;
    }
    let in_sys = lower.contains(r"\windows\system32\")
        || lower.contains(r"\windows\syswow64\")
        || lower.contains(r"\windows\servicing\")
        || lower.contains(r"\windows\winsxs\")
        || lower.contains(r"\windows\immersivecontrolpanel\")
        || lower.contains(r"\program files\windows ")
        || lower.contains(r"\program files\windowsapps\microsoft.")
        || lower.contains(r"\programdata\microsoft\windows defender\");

    if !in_sys {
        return false;
    }
    // 3rd-party driver containers placed inside System32\DriverStore should still count as third-party if non-MS vendor.
    if lower.contains("driverstore\\filerepository\\")
        && (lower.contains("nv")
            || lower.contains("igfx")
            || lower.contains("intel")
            || lower.contains("amd")
            || lower.contains("ati")
            || lower.contains("asus")
            || lower.contains("realtek")
            || lower.contains("oray")
            || lower.contains("mediatek"))
    {
        return false;
    }
    true
}

fn classify_service(
    name: &str,
    display_name: &str,
    raw_desc: &str,
    path_name: &str,
    vendor_group: &str,
    protected: bool,
) -> (String, String, String) {
    if protected {
        let d = if !raw_desc.trim().is_empty() {
            truncate_chars(raw_desc.trim(), 90)
        } else {
            "Windows 核心系统服务，已自动锁定保护，禁止停用或禁用。".into()
        };
        return (d, "recommend_keep".into(), "系统保护".into());
    }

    let hay = format!("{} {} {}", name, display_name, path_name).to_lowercase();
    for r in KNOWN_SERVICE_RULES {
        if hay.contains(r.needle) {
            return (r.desc.into(), r.advice.into(), r.label.into());
        }
    }

    if vendor_group != "microsoft"
        && (hay.contains("updater") || hay.contains("update") || display_name.contains("更新"))
    {
        return (
            "第三方软件后台自动更新服务，平时不用时可改为手动。".into(),
            "safe_to_manual".into(),
            "更新服务".into(),
        );
    }

    let fallback_desc = if !raw_desc.trim().is_empty() {
        truncate_chars(raw_desc.trim(), 90)
    } else if vendor_group == "third_party" {
        "第三方软件安装的后台服务，不确定用途时建议先改「手动」而非直接禁用。".into()
    } else {
        "Windows 自带系统服务，非必要建议保持默认配置。".into()
    };

    if vendor_group == "microsoft" {
        (fallback_desc, "neutral".into(), "系统服务".into())
    } else {
        (fallback_desc, "neutral".into(), "第三方".into())
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut it = s.chars();
    let collected: String = it.by_ref().take(max_chars).collect();
    if it.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

/// Fast pure-Win32 SCM single-service live state query (`QueryServiceStatusEx`, zero child processes).
#[cfg(windows)]
pub(crate) fn query_service_state_native(name: &str) -> AppResult<Option<String>> {
    use std::mem::{size_of, zeroed};
    use windows::core::PCWSTR;
    use windows::Win32::System::Services::{
        CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx, SC_MANAGER_CONNECT,
        SC_STATUS_PROCESS_INFO, SERVICE_CONTINUE_PENDING, SERVICE_PAUSED, SERVICE_PAUSE_PENDING,
        SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STATUS_PROCESS,
        SERVICE_STOPPED, SERVICE_STOP_PENDING,
    };

    let scm = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }
        .map_err(|e| AppError::System(format!("打开服务控制管理器失败: {e}")))?;
    let name_w = crate::core::win_util::to_wide(name);
    let svc = match unsafe { OpenServiceW(scm, PCWSTR(name_w.as_ptr()), SERVICE_QUERY_STATUS) } {
        Ok(h) => h,
        Err(e) => {
            unsafe {
                let _ = CloseServiceHandle(scm);
            }
            let code = e.code().0 as u32 & 0xFFFF;
            if code == 1060 {
                return Ok(None);
            }
            return Err(AppError::System(format!("打开服务 {name} 失败: {e}")));
        }
    };
    let mut ssp: SERVICE_STATUS_PROCESS = unsafe { zeroed() };
    let mut bytes_needed = 0u32;
    let buf = unsafe {
        std::slice::from_raw_parts_mut(
            (&mut ssp as *mut SERVICE_STATUS_PROCESS).cast::<u8>(),
            size_of::<SERVICE_STATUS_PROCESS>(),
        )
    };
    let ok = unsafe {
        QueryServiceStatusEx(svc, SC_STATUS_PROCESS_INFO, Some(buf), &mut bytes_needed)
    };
    unsafe {
        let _ = CloseServiceHandle(svc);
        let _ = CloseServiceHandle(scm);
    }
    ok.map_err(|e| AppError::System(format!("查询服务 {name} 状态失败: {e}")))?;
    let state = match ssp.dwCurrentState {
        SERVICE_RUNNING => "Running",
        SERVICE_STOPPED => "Stopped",
        SERVICE_PAUSED => "Paused",
        SERVICE_START_PENDING => "Start Pending",
        SERVICE_STOP_PENDING => "Stop Pending",
        SERVICE_CONTINUE_PENDING => "Continue Pending",
        SERVICE_PAUSE_PENDING => "Pause Pending",
        _ => "Unknown",
    };
    Ok(Some(state.to_string()))
}

#[cfg(not(windows))]
pub(crate) fn query_service_state_native(_name: &str) -> AppResult<Option<String>> {
    Ok(None)
}

pub(crate) fn query_service_start_mode_reg(name: &str) -> String {
    #[cfg(windows)]
    {
        use crate::core::types::RegHive;
        use crate::core::win_util::reg;
        let subkey = format!(r"SYSTEM\CurrentControlSet\Services\{name}");
        let start_dw = reg::read_dword(RegHive::Hklm, &subkey, "Start", false).unwrap_or(3);
        let start_raw = match start_dw {
            0 | 1 | 2 => "Auto",
            3 => "Manual",
            4 => "Disabled",
            _ => "Manual",
        };
        let delayed =
            reg::read_dword(RegHive::Hklm, &subkey, "DelayedAutostart", false).unwrap_or(0) != 0;
        normalize_start_mode(start_raw, delayed)
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        "manual".to_string()
    }
}

fn query_single_service(name: &str) -> AppResult<Option<(String, String)>> {
    let clean = validate_service_name(name)?;
    #[cfg(windows)]
    {
        let Some(state) = query_service_state_native(&clean)? else {
            return Ok(None);
        };
        let mode = query_service_start_mode_reg(&clean);
        Ok(Some((state, mode)))
    }
    #[cfg(not(windows))]
    {
        let _ = clean;
        Ok(None)
    }
}

#[cfg(windows)]
pub(crate) fn enum_services_native() -> AppResult<Vec<(String, String, String, String, String, bool, String, String, u32)>> {
    use std::mem::size_of;
    use windows::core::PCWSTR;
    use windows::Win32::System::Services::{
        CloseServiceHandle, EnumServicesStatusExW, OpenSCManagerW, ENUM_SERVICE_STATUS_PROCESSW,
        SC_ENUM_PROCESS_INFO, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_CONTINUE_PENDING,
        SERVICE_PAUSED, SERVICE_PAUSE_PENDING, SERVICE_RUNNING, SERVICE_START_PENDING,
        SERVICE_STATE_ALL, SERVICE_STOPPED, SERVICE_STOP_PENDING, SERVICE_WIN32,
    };
    use crate::core::types::RegHive;
    use crate::core::win_util::reg;

    let scm = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ENUMERATE_SERVICE) }
        .map_err(|e| AppError::System(format!("打开 Windows 服务控制管理器失败: {e}")))?;

    let mut bytes_needed = 0u32;
    let mut returned = 0u32;
    let mut resume = 0u32;
    let _ = unsafe {
        EnumServicesStatusExW(
            scm,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_STATE_ALL,
            None,
            &mut bytes_needed,
            &mut returned,
            Some(&mut resume),
            PCWSTR::null(),
        )
    };
    if bytes_needed == 0 {
        unsafe {
            let _ = CloseServiceHandle(scm);
        }
        return Ok(vec![]);
    }

    let mut buf = vec![0u8; bytes_needed as usize + 4096];
    let ok = unsafe {
        EnumServicesStatusExW(
            scm,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_STATE_ALL,
            Some(&mut buf),
            &mut bytes_needed,
            &mut returned,
            Some(&mut resume),
            PCWSTR::null(),
        )
    };
    unsafe {
        let _ = CloseServiceHandle(scm);
    }
    ok.map_err(|e| AppError::System(format!("枚举 Windows 服务失败: {e}")))?;

    let count = (returned as usize).min(buf.len() / size_of::<ENUM_SERVICE_STATUS_PROCESSW>());
    let entries = unsafe {
        std::slice::from_raw_parts(buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW, count)
    };

    let mut out = Vec::with_capacity(count);
    for ent in entries {
        let name = unsafe { ent.lpServiceName.to_string().unwrap_or_default() };
        if name.is_empty() {
            continue;
        }
        let display_name = unsafe {
            ent.lpDisplayName
                .to_string()
                .ok()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| name.clone())
        };
        let ssp = ent.ServiceStatusProcess;
        let state = match ssp.dwCurrentState {
            SERVICE_RUNNING => "Running",
            SERVICE_STOPPED => "Stopped",
            SERVICE_PAUSED => "Paused",
            SERVICE_START_PENDING => "Start Pending",
            SERVICE_STOP_PENDING => "Stop Pending",
            SERVICE_CONTINUE_PENDING => "Continue Pending",
            SERVICE_PAUSE_PENDING => "Pause Pending",
            _ => "Unknown",
        }
        .to_string();
        let pid = ssp.dwProcessId;

        let subkey = format!(r"SYSTEM\CurrentControlSet\Services\{name}");
        let start_dw = reg::read_dword(RegHive::Hklm, &subkey, "Start", false).unwrap_or(3);
        let start_raw = match start_dw {
            0 | 1 | 2 => "Auto",
            3 => "Manual",
            4 => "Disabled",
            _ => "Manual",
        }
        .to_string();
        let delayed =
            reg::read_dword(RegHive::Hklm, &subkey, "DelayedAutostart", false).unwrap_or(0) != 0;
        let path_name = reg::read_string(RegHive::Hklm, &subkey, "ImagePath", false)
            .map(|(s, _)| s)
            .unwrap_or_default();
        let start_name = reg::read_string(RegHive::Hklm, &subkey, "ObjectName", false)
            .map(|(s, _)| s)
            .unwrap_or_default();
        let raw_desc = reg::read_string(RegHive::Hklm, &subkey, "Description", false)
            .map(|(s, _)| s)
            .filter(|s| !s.starts_with('@'))
            .unwrap_or_default();

        out.push((
            name,
            display_name,
            raw_desc,
            state,
            start_raw,
            delayed,
            path_name,
            start_name,
            pid,
        ));
    }
    Ok(out)
}

pub fn get_services_snapshot(
    include_microsoft: bool,
    include_ms_tasks: bool,
) -> AppResult<ServicesSnapshot> {
    // Run pure-Win32 SCM service enumeration (~10 ms, 0 MB child RAM) in parallel with
    // pre-filtered Scheduled Tasks query (skips ~160 WMI Get-ScheduledTaskInfo calls on hidden \Microsoft\* tasks!).
    let task_script = format!(
        r#"
$incMs = {}
$hiddenMs = 0
$items = [System.Collections.Generic.List[object]]::new()
Get-ScheduledTask -ErrorAction SilentlyContinue | ForEach-Object {{
  $tp = [string]$_.TaskPath
  if (-not $incMs -and $tp.ToLowerInvariant().StartsWith('\microsoft\')) {{
    $hiddenMs++
    return
  }}
  $info = $null
  try {{ $info = Get-ScheduledTaskInfo -TaskName $_.TaskName -TaskPath $tp -ErrorAction SilentlyContinue }} catch {{}}
  $act = ($_.Actions | Select-Object -First 1)
  $cmd = if ($act -and $act.Execute) {{ "$($act.Execute) $($act.Arguments)".Trim() }} else {{ '' }}
  $trig = @($_.Triggers | ForEach-Object {{ $_.CimClass.CimClassName -replace '^MSFT_Task','' -replace 'Trigger$','' }}) -join ', '
  $nextStr = if ($info -and $info.NextRunTime -and $info.NextRunTime.Year -gt 1999) {{ $info.NextRunTime.ToString('yyyy-MM-dd HH:mm') }} else {{ $null }}
  $lastStr = if ($info -and $info.LastRunTime -and $info.LastRunTime.Year -gt 1999) {{ $info.LastRunTime.ToString('yyyy-MM-dd HH:mm') }} else {{ $null }}
  $items.Add([pscustomobject]@{{
    name = [string]$_.TaskName
    taskPath = $tp
    enabled = ($_.State.ToString() -ne 'Disabled')
    state = $_.State.ToString()
    description = [string]$_.Description
    author = [string]$_.Author
    triggerSummary = $trig
    nextRunTime = $nextStr
    lastRunTime = $lastStr
    lastTaskResult = if ($info) {{ [int64]$info.LastTaskResult }} else {{ $null }}
    actionCommand = $cmd
  }})
}}
[pscustomobject]@{{ hiddenMs = $hiddenMs; tasks = @($items) }} | ConvertTo-Json -Compress -Depth 4
"#,
        if include_ms_tasks { "$true" } else { "$false" }
    );

    let (raw_svcs_res, task_out_res) = std::thread::scope(|s| {
        let h_tasks = s.spawn(|| run_powershell_utf8(&task_script));
        #[cfg(windows)]
        let svcs = enum_services_native();
        #[cfg(not(windows))]
        let svcs: AppResult<Vec<(String, String, String, String, String, bool, String, String, u32)>> =
            Ok(vec![]);
        (
            svcs,
            h_tasks
                .join()
                .unwrap_or_else(|_| Err(AppError::System("读取计划任务线程异常".into()))),
        )
    });

    let raw_svcs = raw_svcs_res?;
    let mut all_services = Vec::with_capacity(raw_svcs.len());
    let mut hidden_ms = 0usize;
    let mut running_3p = 0usize;

    for (name, display_name, raw_desc, state, start_raw, delayed, path_name, start_name, pid) in
        raw_svcs
    {
        let start_mode = normalize_start_mode(&start_raw, delayed);
        let protected = is_protected_service(&name);
        let is_ms = is_microsoft_service(&path_name, &name);
        let vendor_group = if is_ms { "microsoft" } else { "third_party" }.to_string();

        if !is_ms && state.eq_ignore_ascii_case("running") {
            running_3p += 1;
        }
        if is_ms && !include_microsoft {
            hidden_ms += 1;
            continue;
        }

        let (friendly_desc, advice, advice_label) =
            classify_service(&name, &display_name, &raw_desc, &path_name, &vendor_group, protected);

        all_services.push(ServiceEntry {
            name,
            display_name,
            friendly_desc,
            vendor_group,
            state,
            start_mode,
            path_name,
            start_name,
            pid,
            protected,
            advice,
            advice_label,
        });
    }

    // Sort: 3rd-party running first, then 3rd-party stopped, then Microsoft running/stopped.
    all_services.sort_by(|a, b| {
        let ga = if a.vendor_group == "third_party" { 0 } else { 1 };
        let gb = if b.vendor_group == "third_party" { 0 } else { 1 };
        let ra = if a.state.eq_ignore_ascii_case("running") { 0 } else { 1 };
        let rb = if b.state.eq_ignore_ascii_case("running") { 0 } else { 1 };
        ga.cmp(&gb)
            .then(ra.cmp(&rb))
            .then(a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
    });

    let task_out = task_out_res?;
    let (raw_tasks, pre_hidden_ms): (Vec<Value>, usize) =
        if task_out.code == 0 && !task_out.stdout.trim().is_empty() {
            let root: Value = serde_json::from_str(task_out.stdout.trim()).unwrap_or(json!({}));
            let hm = root["hiddenMs"].as_u64().unwrap_or(0) as usize;
            let list = match root.get("tasks").cloned() {
                Some(Value::Array(arr)) => arr,
                Some(obj @ Value::Object(_)) => vec![obj],
                _ => vec![],
            };
            (list, hm)
        } else {
            (vec![], 0)
        };

    let mut tasks = Vec::new();
    let mut hidden_ms_tasks = pre_hidden_ms;
    for v in raw_tasks {
        let name = v["name"].as_str().unwrap_or("").to_string();
        let task_path = v["taskPath"].as_str().unwrap_or("\\").to_string();
        if name.is_empty() {
            continue;
        }
        let full_path = if task_path.ends_with('\\') {
            format!("{task_path}{name}")
        } else {
            format!("{task_path}\\{name}")
        };
        let lower_path = task_path.to_lowercase();
        let group = if lower_path.starts_with(r"\pccontrol\") {
            "pccontrol"
        } else if lower_path.starts_with(r"\microsoft\") {
            "microsoft"
        } else {
            "third_party"
        };
        if group == "microsoft" && !include_ms_tasks {
            hidden_ms_tasks += 1;
            continue;
        }
        let desc = v["description"].as_str().unwrap_or("").trim().to_string();
        let trigger_raw = v["triggerSummary"].as_str().unwrap_or("").trim();
        let friendly_trigger = friendly_trigger_label(trigger_raw);
        let friendly_desc = if !desc.is_empty() {
            truncate_chars(&desc, 85)
        } else if group == "pccontrol" {
            "由 WinDeck 托管创建的自动化定时任务".into()
        } else if name.to_lowercase().contains("update") || name.contains("更新") {
            "软件自带的定时检查更新任务，不需要自动更新时可关闭".into()
        } else {
            format!("后台计划任务（触发时机：{friendly_trigger}）")
        };

        tasks.push(ScheduledTaskEntry {
            name,
            task_path,
            full_path,
            group: group.into(),
            enabled: v["enabled"].as_bool().unwrap_or(true),
            state: v["state"].as_str().unwrap_or("Ready").to_string(),
            description: desc,
            friendly_desc,
            author: v["author"].as_str().unwrap_or("").to_string(),
            trigger_summary: friendly_trigger,
            next_run_time: v["nextRunTime"].as_str().map(str::to_string),
            last_run_time: v["lastRunTime"].as_str().map(str::to_string),
            last_task_result: v["lastTaskResult"].as_i64(),
            action_command: v["actionCommand"].as_str().unwrap_or("").to_string(),
        });
    }

    tasks.sort_by(|a, b| {
        let ord = |g: &str| match g {
            "pccontrol" => 0,
            "third_party" => 1,
            _ => 2,
        };
        ord(&a.group)
            .cmp(&ord(&b.group))
            .then(b.enabled.cmp(&a.enabled))
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    Ok(ServicesSnapshot {
        total_services: all_services.len() + hidden_ms,
        running_third_party: running_3p,
        hidden_microsoft_services: hidden_ms,
        services: all_services,
        tasks,
        hidden_microsoft_tasks: hidden_ms_tasks,
    })
}

fn friendly_trigger_label(raw: &str) -> String {
    if raw.is_empty() {
        return "手动/事件触发".into();
    }
    let parts: Vec<String> = raw
        .split(',')
        .map(|p| match p.trim() {
            "Logon" => "登录时".into(),
            "Boot" => "开机时".into(),
            "Daily" => "每天定时".into(),
            "Weekly" => "每周定时".into(),
            "Monthly" => "每月定时".into(),
            "Time" => "指定时间".into(),
            "Idle" => "电脑空闲时".into(),
            "Event" => "系统事件".into(),
            "Registration" => "注册时".into(),
            "SessionStateChange" => "解锁/切换会话".into(),
            other if !other.is_empty() => other.into(),
            _ => String::new(),
        })
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        "按需触发".into()
    } else {
        parts.join(" · ")
    }
}

/// Server-side elevated implementation called by `elevation/mod.rs`.
pub fn service_op_direct(name: &str, op: &str, start_mode: Option<&str>) -> AppResult<Value> {
    let clean = validate_service_name(name)?;
    if is_protected_service(&clean) && op != "start" {
        return Err(AppError::InvalidInput(format!(
            "服务「{clean}」属于 Windows 核心保护服务，禁止停止或修改启动方式"
        )));
    }

    match op {
        "start" => {
            let out = run_hidden_oem("sc.exe", &["start", &clean])?;
            // 1056 = already running
            if out.code != 0 && !out.stdout.contains("1056") {
                return Err(AppError::System(format!(
                    "启动服务 {clean} 失败: {} {}",
                    out.stdout.trim(),
                    out.stderr.trim()
                )));
            }
            Ok(json!({ "name": clean, "op": "start" }))
        }
        "stop" => {
            let out = run_hidden_oem("sc.exe", &["stop", &clean])?;
            // 1062 = not started
            if out.code != 0 && !out.stdout.contains("1062") {
                return Err(AppError::System(format!(
                    "停止服务 {clean} 失败: {} {}",
                    out.stdout.trim(),
                    out.stderr.trim()
                )));
            }
            Ok(json!({ "name": clean, "op": "stop" }))
        }
        "restart" => {
            let stop_out = run_hidden_oem("sc.exe", &["stop", &clean])?;
            // 1062 = service has not been started
            if stop_out.code != 0 && !stop_out.stdout.contains("1062") {
                return Err(AppError::System(format!(
                    "重启服务 {clean} 时停止阶段失败: {} {}",
                    stop_out.stdout.trim(),
                    stop_out.stderr.trim()
                )));
            }
            // Poll via pure Win32 QueryServiceStatusEx (zero PowerShell processes spawned).
            let mut stopped = false;
            for _ in 0..32 {
                if let Ok(Some(st)) = query_service_state_native(&clean) {
                    if st.eq_ignore_ascii_case("stopped") {
                        stopped = true;
                        break;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            if !stopped {
                return Err(AppError::System(format!(
                    "重启服务 {clean} 超时：服务未在 8 秒内完全停止，已中止启动阶段"
                )));
            }
            let out = run_hidden_oem("sc.exe", &["start", &clean])?;
            if out.code != 0 && !out.stdout.contains("1056") {
                return Err(AppError::System(format!(
                    "服务 {clean} 已停止，但重新启动失败（当前可能处于停止状态）: {} {}",
                    out.stdout.trim(),
                    out.stderr.trim()
                )));
            }
            Ok(json!({ "name": clean, "op": "restart" }))
        }
        "set_start_mode" => {
            let raw_mode = start_mode.unwrap_or("");
            let sc_arg = match raw_mode {
                "auto" => "auto",
                "delayed" => "delayed-auto",
                "manual" => "demand",
                "disabled" => "disabled",
                _ => {
                    return Err(AppError::InvalidInput(format!(
                        "不支持的启动类型: {raw_mode}"
                    )))
                }
            };
            let out = run_hidden_oem("sc.exe", &["config", &clean, "start=", sc_arg])?;
            if out.code != 0 {
                return Err(AppError::System(format!(
                    "修改服务 {clean} 启动类型失败: {} {}",
                    out.stdout.trim(),
                    out.stderr.trim()
                )));
            }
            Ok(json!({ "name": clean, "startMode": raw_mode }))
        }
        _ => Err(AppError::InvalidInput(format!("不支持的服务操作: {op}"))),
    }
}

pub fn start_mode_label(mode: &str) -> &'static str {
    match mode {
        "auto" => "开机自动",
        "delayed" => "延迟自动",
        "manual" => "手动（按需）",
        "disabled" => "已禁用",
        _ => "未知",
    }
}

// ==================== Action Handlers ====================

pub struct ServiceControlAction;

impl ActionHandler for ServiceControlAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "service.control".into(),
            module: "services".into(),
            title: "启停 / 重启系统服务".into(),
            description: "启动、停止或重启非受保护的 Windows 后台服务（自动记录状态快照）".into(),
            risk: RiskLevel::High,
            requires_elevation: true,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({ "note": "per-service state captured on preview" }))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let name = validate_service_name(
            input["name"]
                .as_str()
                .ok_or_else(|| AppError::InvalidInput("缺少服务名 name".into()))?,
        )?;
        let op = input["op"]
            .as_str()
            .ok_or_else(|| AppError::InvalidInput("缺少操作 op".into()))?;
        if !matches!(op, "start" | "stop" | "restart") {
            return Err(AppError::InvalidInput(format!("不支持的服务操作: {op}")));
        }
        if is_protected_service(&name) && op != "start" {
            return Err(AppError::InvalidInput(format!(
                "「{name}」是 Windows 核心保护服务，已禁止停止或重启"
            )));
        }
        let (cur_state, cur_mode) = query_single_service(&name)?
            .ok_or_else(|| AppError::NotFound(format!("未找到服务 {name}")))?;
        let target_state = match op {
            "start" => "Running",
            "stop" => "Stopped",
            _ => "Running",
        };
        let changed = op == "restart" || !cur_state.eq_ignore_ascii_case(target_state);
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("服务 {name}: {op}（当前 {cur_state}）"),
            risk: RiskLevel::High,
            requires_elevation: true,
            changed,
            before: json!({ "name": name, "state": cur_state, "startMode": cur_mode }),
            after: json!({ "name": name, "op": op, "state": target_state }),
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let name = validate_service_name(input["name"].as_str().unwrap_or(""))?;
        let op = input["op"].as_str().unwrap_or("");
        ctx.elevated.execute(ElevatedCommand::ServiceOp {
            name: name.clone(),
            op: op.to_string(),
            start_mode: None,
        })?;
        let verb = match op {
            "start" => "启动",
            "stop" => "停止",
            _ => "重启",
        };
        let after_state = query_single_service(&name)
            .ok()
            .flatten()
            .map(|(s, _)| s)
            .unwrap_or_else(|| if op == "stop" { "Stopped".into() } else { "Running".into() });
        Ok((
            format!("已{verb}服务「{name}」"),
            json!({ "name": name, "state": after_state }),
            true,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let name = validate_service_name(
            snapshot["name"]
                .as_str()
                .ok_or_else(|| AppError::RollbackUnavailable("快照缺少服务名".into()))?,
        )?;
        let prev_state = snapshot["state"].as_str().unwrap_or("Stopped");
        let op = if prev_state.eq_ignore_ascii_case("running")
            || prev_state.eq_ignore_ascii_case("paused")
            || prev_state.eq_ignore_ascii_case("start pending")
        {
            "start"
        } else {
            "stop"
        };
        ctx.elevated.execute(ElevatedCommand::ServiceOp {
            name: name.clone(),
            op: op.into(),
            start_mode: None,
        })?;
        Ok((
            format!("已将服务「{name}」恢复为 {prev_state}"),
            json!({ "name": name, "state": prev_state }),
            true,
        ))
    }
}

pub struct ServiceStartModeSetAction;

impl ActionHandler for ServiceStartModeSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "service.start_mode.set".into(),
            module: "services".into(),
            title: "修改服务启动方式".into(),
            description: "将后台服务切换为开机自动、延迟自动、手动或禁用（支持一键回滚）".into(),
            risk: RiskLevel::High,
            requires_elevation: true,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({ "note": "per-service startMode captured on preview" }))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let name = validate_service_name(
            input["name"]
                .as_str()
                .ok_or_else(|| AppError::InvalidInput("缺少服务名 name".into()))?,
        )?;
        let mode = input["startMode"]
            .as_str()
            .ok_or_else(|| AppError::InvalidInput("缺少 startMode".into()))?;
        if !matches!(mode, "auto" | "delayed" | "manual" | "disabled") {
            return Err(AppError::InvalidInput(format!("不支持的启动方式: {mode}")));
        }
        if is_protected_service(&name) {
            return Err(AppError::InvalidInput(format!(
                "「{name}」是 Windows 核心保护服务，已禁止修改启动方式"
            )));
        }
        let (cur_state, cur_mode) = query_single_service(&name)?
            .ok_or_else(|| AppError::NotFound(format!("未找到服务 {name}")))?;
        let changed = cur_mode != mode;
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!(
                "服务 {name} 启动方式：{} → {}",
                start_mode_label(&cur_mode),
                start_mode_label(mode)
            ),
            risk: RiskLevel::High,
            requires_elevation: true,
            changed,
            before: json!({ "name": name, "startMode": cur_mode, "state": cur_state }),
            after: json!({ "name": name, "startMode": mode }),
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let name = validate_service_name(input["name"].as_str().unwrap_or(""))?;
        let mode = input["startMode"].as_str().unwrap_or("manual");
        ctx.elevated.execute(ElevatedCommand::ServiceOp {
            name: name.clone(),
            op: "set_start_mode".into(),
            start_mode: Some(mode.to_string()),
        })?;
        Ok((
            format!("已将服务「{name}」启动方式改为「{}」", start_mode_label(mode)),
            json!({ "name": name, "startMode": mode }),
            true,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let name = validate_service_name(
            snapshot["name"]
                .as_str()
                .ok_or_else(|| AppError::RollbackUnavailable("快照缺少服务名".into()))?,
        )?;
        let prev = snapshot["startMode"]
            .as_str()
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少原启动方式".into()))?;
        ctx.elevated.execute(ElevatedCommand::ServiceOp {
            name: name.clone(),
            op: "set_start_mode".into(),
            start_mode: Some(prev.to_string()),
        })?;
        Ok((
            format!("已恢复服务「{name}」启动方式为「{}」", start_mode_label(prev)),
            json!({ "name": name, "startMode": prev }),
            true,
        ))
    }
}

pub struct TaskToggleAction;

impl ActionHandler for TaskToggleAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "task.toggle".into(),
            module: "services".into(),
            title: "启用 / 禁用计划任务".into(),
            description: "切换 Windows 计划任务的启用状态（支持一键回滚）".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({ "note": "per-task state captured on preview" }))
    }

    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let full_path = crate::core::startup::validate_task_path(
            input["fullPath"]
                .as_str()
                .ok_or_else(|| AppError::InvalidInput("缺少任务路径 fullPath".into()))?,
        )?;
        let enabled = input["enabled"]
            .as_bool()
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled 参数".into()))?;
        if !enabled && crate::core::startup::is_protected_scheduled_task(&full_path) {
            return Err(AppError::InvalidInput(format!(
                "计划任务「{full_path}」属于 Windows 核心系统任务，已加锁保护禁止禁用"
            )));
        }
        let prev_enabled = match crate::core::startup::query_scheduled_task_enabled(
            &full_path,
            Some(ctx.elevated),
        ) {
            Ok(real) => real,
            Err(err) => match input["currentEnabled"].as_bool() {
                Some(hint) => hint,
                None => return Err(err),
            },
        };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("{}计划任务 {}", if enabled { "启用" } else { "禁用" }, full_path),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            changed: prev_enabled != enabled,
            before: json!({ "fullPath": full_path, "enabled": prev_enabled }),
            after: json!({ "fullPath": full_path, "enabled": enabled }),
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let full_path = crate::core::startup::validate_task_path(
            input["fullPath"].as_str().unwrap_or(""),
        )?;
        let enabled = input["enabled"].as_bool().unwrap_or(true);
        if !enabled && crate::core::startup::is_protected_scheduled_task(&full_path) {
            return Err(AppError::InvalidInput(format!(
                "计划任务「{full_path}」属于 Windows 核心系统任务，已加锁保护禁止禁用"
            )));
        }
        ctx.elevated.execute(ElevatedCommand::ScheduledTaskOp {
            op: if enabled { "enable" } else { "disable" }.into(),
            task_path: full_path.clone(),
            xml_content: None,
        })?;
        Ok((
            format!("已{}计划任务「{full_path}」", if enabled { "启用" } else { "禁用" }),
            json!({ "fullPath": full_path, "enabled": enabled }),
            true,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let full_path = snapshot["fullPath"]
            .as_str()
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少任务路径".into()))?
            .to_string();
        let prev = snapshot["enabled"].as_bool().unwrap_or(true);
        ctx.elevated.execute(ElevatedCommand::ScheduledTaskOp {
            op: if prev { "enable" } else { "disable" }.into(),
            task_path: full_path.clone(),
            xml_content: None,
        })?;
        Ok((
            format!("已恢复计划任务「{full_path}」为{}", if prev { "启用" } else { "禁用" }),
            json!({ "fullPath": full_path, "enabled": prev }),
            true,
        ))
    }
}

pub struct TaskRunNowAction;

impl ActionHandler for TaskRunNowAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "task.run_now".into(),
            module: "services".into(),
            title: "立即运行计划任务".into(),
            description: "手动触发一次指定的 Windows 计划任务".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let full_path = input["fullPath"]
            .as_str()
            .ok_or_else(|| AppError::InvalidInput("缺少 fullPath".into()))?
            .trim()
            .to_string();
        if !full_path.starts_with('\\') || full_path.contains("..") {
            return Err(AppError::InvalidInput("非法计划任务路径".into()));
        }
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("立即运行计划任务 {full_path}"),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            changed: true,
            before: json!({ "fullPath": full_path }),
            after: json!({ "fullPath": full_path, "triggered": true }),
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let full_path = input["fullPath"].as_str().unwrap_or("").trim().to_string();
        ctx.elevated.execute(ElevatedCommand::ScheduledTaskOp {
            op: "run".into(),
            task_path: full_path.clone(),
            xml_content: None,
        })?;
        Ok((
            format!("已触发计划任务「{full_path}」立即运行"),
            json!({ "fullPath": full_path, "triggered": true }),
            true,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_name_validation_and_protection() {
        assert!(validate_service_name("Spooler").is_ok());
        assert!(validate_service_name("NVDisplay.ContainerLocalSystem").is_ok());
        assert!(validate_service_name("..\\bad").is_err());
        assert!(validate_service_name("-flag").is_err());
        assert!(validate_service_name("foo;calc").is_err());
        assert!(is_protected_service("RpcSs"));
        assert!(is_protected_service("WinDefend"));
        assert!(is_protected_service("UserManager"));
        // Newly hardened Win11 critical services (UAC, MSIX/Store, Hello, Search, Network, Storage)
        for svc in [
            "Appinfo",
            "AppXSvc",
            "ClipSVC",
            "TokenBroker",
            "InstallService",
            "LicenseManager",
            "NgcSvc",
            "NgcCtnrSvc",
            "seclogon",
            "DispBrokerDesktopSvc",
            "camsvc",
            "EventSystem",
            "SENS",
            "WlanSvc",
            "Netman",
            "DsmSvc",
            "StorSvc",
            "WSearch",
        ] {
            assert!(is_protected_service(svc), "expected {svc} to be protected");
            assert!(service_op_direct(svc, "stop", None).is_err());
            assert!(service_op_direct(svc, "set_start_mode", Some("disabled")).is_err());
        }
        assert!(!is_protected_service("Spooler"));
    }

    #[test]
    fn microsoft_update_services_are_not_classified_as_third_party_updaters() {
        for svc in ["UsoSvc", "WaaSMedicSvc", "uhssvc"] {
            assert!(is_microsoft_service("", svc));
            let (desc, advice, _) = classify_service(svc, "Update Service", "", "", "microsoft", false);
            assert_eq!(advice, "recommend_keep", "unexpected advice for {svc}");
            assert!(!desc.contains("第三方"), "misclassified {svc}: {desc}");
        }
        // Generic Microsoft update service also must not get 3rd-party updater label
        let (desc, _, _) = classify_service("MsCustomUpdate", "Windows 更新测试", "", "", "microsoft", false);
        assert!(!desc.contains("第三方"));
    }

    #[test]
    fn start_mode_normalization() {
        assert_eq!(normalize_start_mode("Auto", false), "auto");
        assert_eq!(normalize_start_mode("Auto", true), "delayed");
        assert_eq!(normalize_start_mode("Manual", false), "manual");
        assert_eq!(normalize_start_mode("Disabled", false), "disabled");
    }
}
