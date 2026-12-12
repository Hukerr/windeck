use std::collections::HashSet;

use serde_json::{json, Value};

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::system_info;
use crate::core::types::{
    ActionPreview, ActionSpec, ElevatedCommand, KeepAwakeMode, PowerAcSettings, PowerDiagnostics,
    PowerPlanInfo, PowerStateSnapshot, RegHive, RiskLevel, WakeDeviceInfo,
};
use crate::core::win_util::{locked_file_size, run_hidden_oem};

// Standard Windows PowerProf GUIDs (locale-independent)
pub const SUB_NONE: &str = "fea3413e-7e05-4911-9a71-700331f1c294";
pub const SET_CONSOLELOCK: &str = "0e796bdb-100d-47d6-a2d5-f7d2daa51f51";

pub const SUB_VIDEO: &str = "7516b95f-f776-4464-8c53-06167f40cc99";
pub const SET_VIDEOIDLE: &str = "3c0bc021-c8a8-4e07-a973-6b14cbcb2b7e";

pub const SUB_SLEEP: &str = "238c9fa8-0aad-41ed-83f4-97be242c8f20";
pub const SET_STANDBYIDLE: &str = "29f6c1db-86da-48c5-9fdb-f2b67b1f44da";
pub const SET_HIBERNATEIDLE: &str = "9d7815a6-7ee4-497e-8888-515a05f02364";
pub const SET_RTCWAKE: &str = "bd3b718a-0680-4d9d-8ab2-e1d2b4ac806d";

pub const SUB_DISK: &str = "0012ee47-9041-4b5d-9b77-535fba8b1442";
pub const SET_DISKIDLE: &str = "6738e2c4-e8a5-4a42-b16a-e040e769756e";

pub const SUB_PROCESSOR: &str = "54533251-82be-4824-96c1-47b60b740d00";
pub const SET_PROCTHROTTLEMIN: &str = "893dee8e-2bef-41e0-89c6-b55d0929964c";
pub const SET_PROCTHROTTLEMAX: &str = "bc5038f7-23e0-4960-96da-33abaf5935ec";

pub const SUB_USB: &str = "2a737441-1930-4402-8d77-b2bebba308a3";
pub const SET_USBSELECTSUSPEND: &str = "48e6b7a6-50f5-4782-a5d4-53bb8f07e226";

pub const SUB_PCIE: &str = "501a4d13-42af-4429-9fd1-a8218c268e20";
pub const SET_ASPM: &str = "ee12f906-d277-404b-b6da-e5fa1a576df5";

pub const SUB_BUTTONS: &str = "4f971e89-eebd-4455-a8de-9e59040e7347";
pub const SET_PBUTTONACTION: &str = "7648efa3-dd9c-4e3e-b566-50f929386280";
pub const SET_SBUTTONACTION: &str = "96996bc0-ad50-47ec-923b-6f41874dd9eb";

pub const BALANCED_SCHEME_GUID: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
pub const HIGH_PERF_SCHEME_GUID: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
pub const POWER_SAVER_SCHEME_GUID: &str = "a1841308-3541-4fab-bc81-f71556f20b4a";
pub const ULTIMATE_TEMPLATE_GUID: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";

pub fn is_protected_scheme_guid(guid: &str) -> bool {
    guid.eq_ignore_ascii_case(BALANCED_SCHEME_GUID)
        || guid.eq_ignore_ascii_case(HIGH_PERF_SCHEME_GUID)
        || guid.eq_ignore_ascii_case(POWER_SAVER_SCHEME_GUID)
        || guid.eq_ignore_ascii_case(ULTIMATE_TEMPLATE_GUID)
}

pub(crate) fn validate_ac_cpu_bounds(min_pct: u64, max_pct: u64) -> AppResult<()> {
    if min_pct > 100 || max_pct > 100 {
        return Err(AppError::InvalidInput("处理器状态百分比必须在 0..=100 范围内".into()));
    }
    if min_pct > max_pct {
        return Err(AppError::InvalidInput(format!(
            "处理器最小状态 ({min_pct}%) 不能大于最大状态 ({max_pct}%)"
        )));
    }
    Ok(())
}

pub fn is_valid_guid_str(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    for (i, &b) in bytes.iter().enumerate() {
        if matches!(i, 8 | 13 | 18 | 23) {
            if b != b'-' {
                return false;
            }
        } else if !b.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

pub fn is_allowed_power_setting(subgroup: &str, setting: &str) -> bool {
    matches!(
        (subgroup.to_lowercase().as_str(), setting.to_lowercase().as_str()),
        (SUB_VIDEO, SET_VIDEOIDLE)
            | (SUB_SLEEP, SET_STANDBYIDLE)
            | (SUB_SLEEP, SET_HIBERNATEIDLE)
            | (SUB_SLEEP, SET_RTCWAKE)
            | (SUB_DISK, SET_DISKIDLE)
            | (SUB_PROCESSOR, SET_PROCTHROTTLEMIN)
            | (SUB_PROCESSOR, SET_PROCTHROTTLEMAX)
            | (SUB_USB, SET_USBSELECTSUSPEND)
            | (SUB_PCIE, SET_ASPM)
            | (SUB_BUTTONS, SET_PBUTTONACTION)
            | (SUB_BUTTONS, SET_SBUTTONACTION)
            | (SUB_NONE, SET_CONSOLELOCK)
    )
}

#[cfg(windows)]
mod win_pwr {
    use std::mem::size_of;

    use windows::core::GUID;
    use windows::Win32::Foundation::{
        LocalFree, ERROR_ACCESS_DENIED, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HLOCAL,
    };
    use windows::Win32::System::Power::{
        PowerEnumerate, PowerGetActiveScheme, PowerReadACValueIndex, PowerReadFriendlyName,
        PowerSetActiveScheme, PowerWriteACValueIndex, ACCESS_SCHEME,
    };

    use super::*;

    pub fn parse_guid(s: &str) -> AppResult<GUID> {
        if !is_valid_guid_str(s) {
            return Err(AppError::InvalidInput(format!("非法 GUID: {s}")));
        }
        let d1 = u32::from_str_radix(&s[0..8], 16).map_err(|_| AppError::InvalidInput(s.into()))?;
        let d2 = u16::from_str_radix(&s[9..13], 16).map_err(|_| AppError::InvalidInput(s.into()))?;
        let d3 =
            u16::from_str_radix(&s[14..18], 16).map_err(|_| AppError::InvalidInput(s.into()))?;
        let mut d4 = [0u8; 8];
        let hex4 = format!("{}{}", &s[19..23], &s[24..36]);
        for i in 0..8 {
            d4[i] = u8::from_str_radix(&hex4[i * 2..i * 2 + 2], 16)
                .map_err(|_| AppError::InvalidInput(s.into()))?;
        }
        Ok(GUID::from_values(d1, d2, d3, d4))
    }

    pub fn format_guid(g: &GUID) -> String {
        format!(
            "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            g.data1,
            g.data2,
            g.data3,
            g.data4[0],
            g.data4[1],
            g.data4[2],
            g.data4[3],
            g.data4[4],
            g.data4[5],
            g.data4[6],
            g.data4[7],
        )
    }

    pub fn get_active_scheme_guid() -> AppResult<GUID> {
        let mut ptr: *mut GUID = std::ptr::null_mut();
        let err = unsafe { PowerGetActiveScheme(None, &mut ptr) };
        if err != ERROR_SUCCESS || ptr.is_null() {
            return Err(AppError::System(format!("获取当前电源方案失败: {err:?}")));
        }
        let guid = unsafe { *ptr };
        unsafe {
            let _ = LocalFree(HLOCAL(ptr.cast()));
        }
        Ok(guid)
    }

    pub fn set_active_scheme(guid_str: &str) -> AppResult<()> {
        let g = parse_guid(guid_str)?;
        let err = unsafe { PowerSetActiveScheme(None, Some(&g)) };
        if err == ERROR_SUCCESS {
            Ok(())
        } else if err == ERROR_ACCESS_DENIED {
            Err(AppError::ElevationRequired("切换电源方案需要管理员权限".into()))
        } else {
            Err(AppError::System(format!("切换电源方案失败: {err:?}")))
        }
    }

    pub fn read_scheme_name(g: &GUID) -> String {
        let mut size = 0u32;
        let _ = unsafe { PowerReadFriendlyName(None, Some(g), None, None, None, &mut size) };
        if size == 0 {
            return format_guid(g);
        }
        let mut buf = vec![0u8; size as usize];
        let err = unsafe {
            PowerReadFriendlyName(None, Some(g), None, None, Some(buf.as_mut_ptr()), &mut size)
        };
        if err != ERROR_SUCCESS {
            return format_guid(g);
        }
        let wide: Vec<u16> = buf[..size as usize]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
        String::from_utf16_lossy(&wide[..end]).trim().to_string()
    }

    pub fn list_schemes() -> AppResult<Vec<PowerPlanInfo>> {
        let active = get_active_scheme_guid()?;
        let mut plans = Vec::new();
        let mut idx = 0u32;
        loop {
            let mut guid = GUID::default();
            let mut size = size_of::<GUID>() as u32;
            let err = unsafe {
                PowerEnumerate(
                    None,
                    None,
                    None,
                    ACCESS_SCHEME,
                    idx,
                    Some((&mut guid as *mut GUID).cast::<u8>()),
                    &mut size,
                )
            };
            if err == ERROR_NO_MORE_ITEMS {
                break;
            }
            if err != ERROR_SUCCESS {
                break;
            }
            let name = read_scheme_name(&guid);
            let guid_str = format_guid(&guid);
            let is_ultimate = guid_str.eq_ignore_ascii_case(ULTIMATE_TEMPLATE_GUID)
                || name.contains("卓越性能")
                || name.to_lowercase().contains("ultimate performance");
            plans.push(PowerPlanInfo {
                guid: guid_str,
                name,
                active: guid == active,
                is_ultimate,
            });
            idx += 1;
            if idx > 64 {
                break;
            }
        }
        Ok(plans)
    }

    pub fn read_ac_u32_checked(scheme: &GUID, subgroup: &str, setting: &str) -> Option<u32> {
        let (Ok(sg), Ok(st)) = (parse_guid(subgroup), parse_guid(setting)) else {
            return None;
        };
        let mut val = 0u32;
        let err = unsafe {
            PowerReadACValueIndex(None, Some(scheme), Some(&sg), Some(&st), &mut val)
        };
        if err == ERROR_SUCCESS {
            Some(val)
        } else {
            None
        }
    }

    pub fn read_ac_u32(scheme: &GUID, subgroup: &str, setting: &str, default: u32) -> u32 {
        read_ac_u32_checked(scheme, subgroup, setting).unwrap_or(default)
    }

    pub fn write_ac_u32(scheme_str: &str, subgroup: &str, setting: &str, val: u32) -> AppResult<()> {
        if !is_allowed_power_setting(subgroup, setting) {
            return Err(AppError::InvalidInput("不允许修改该电源设置 GUID".into()));
        }
        let sc = parse_guid(scheme_str)?;
        let sg = parse_guid(subgroup)?;
        let st = parse_guid(setting)?;
        let err = unsafe { PowerWriteACValueIndex(None, &sc, Some(&sg), Some(&st), val) };
        if err == ERROR_SUCCESS {
            // Re-apply active scheme so Windows immediately applies the updated value.
            if let Ok(active) = get_active_scheme_guid() {
                if active == sc {
                    let _ = unsafe { PowerSetActiveScheme(None, Some(&sc)) };
                }
            }
            Ok(())
        } else if err == ERROR_ACCESS_DENIED {
            Err(AppError::ElevationRequired("修改该电源参数需要管理员权限".into()))
        } else {
            Err(AppError::System(format!("写入电源参数失败: {err:?}")))
        }
    }
}

pub fn set_active_scheme_direct(guid: &str) -> AppResult<()> {
    #[cfg(windows)]
    {
        win_pwr::set_active_scheme(guid)
    }
    #[cfg(not(windows))]
    {
        let _ = guid;
        Err(AppError::System("仅支持 Windows".into()))
    }
}

pub(crate) fn scheme_exists(guid: &str) -> bool {
    if !is_valid_guid_str(guid) {
        return false;
    }
    #[cfg(windows)]
    {
        win_pwr::list_schemes()
            .map(|plans| plans.iter().any(|p| p.guid.eq_ignore_ascii_case(guid)))
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub(crate) fn read_ac_timeouts_for_scheme(scheme_guid: &str) -> Option<(u32, u32)> {
    #[cfg(windows)]
    {
        let g = win_pwr::parse_guid(scheme_guid).ok()?;
        let vs = win_pwr::read_ac_u32_checked(&g, SUB_VIDEO, SET_VIDEOIDLE)?;
        let ss = win_pwr::read_ac_u32_checked(&g, SUB_SLEEP, SET_STANDBYIDLE)?;
        Some((vs, ss))
    }
    #[cfg(not(windows))]
    {
        let _ = scheme_guid;
        None
    }
}

pub fn write_ac_setting_direct(
    scheme_guid: &str,
    subgroup_guid: &str,
    setting_guid: &str,
    value: u32,
) -> AppResult<()> {
    #[cfg(windows)]
    {
        win_pwr::write_ac_u32(scheme_guid, subgroup_guid, setting_guid, value)
    }
    #[cfg(not(windows))]
    {
        let _ = (scheme_guid, subgroup_guid, setting_guid, value);
        Err(AppError::System("仅支持 Windows".into()))
    }
}

pub fn read_current_ac_settings() -> AppResult<(String, PowerAcSettings)> {
    #[cfg(windows)]
    {
        let active = win_pwr::get_active_scheme_guid()?;
        let ac = PowerAcSettings {
            video_idle_secs: win_pwr::read_ac_u32(&active, SUB_VIDEO, SET_VIDEOIDLE, 600),
            standby_idle_secs: win_pwr::read_ac_u32(&active, SUB_SLEEP, SET_STANDBYIDLE, 0),
            hibernate_idle_secs: win_pwr::read_ac_u32(&active, SUB_SLEEP, SET_HIBERNATEIDLE, 0),
            disk_idle_secs: win_pwr::read_ac_u32(&active, SUB_DISK, SET_DISKIDLE, 1200),
            rtc_wake: win_pwr::read_ac_u32(&active, SUB_SLEEP, SET_RTCWAKE, 1),
            cpu_min_pct: win_pwr::read_ac_u32(&active, SUB_PROCESSOR, SET_PROCTHROTTLEMIN, 5),
            cpu_max_pct: win_pwr::read_ac_u32(&active, SUB_PROCESSOR, SET_PROCTHROTTLEMAX, 100),
            usb_selective_suspend: win_pwr::read_ac_u32(&active, SUB_USB, SET_USBSELECTSUSPEND, 1),
            pcie_aspm: win_pwr::read_ac_u32(&active, SUB_PCIE, SET_ASPM, 1),
            power_button_action: win_pwr::read_ac_u32(&active, SUB_BUTTONS, SET_PBUTTONACTION, 3),
            sleep_button_action: win_pwr::read_ac_u32(&active, SUB_BUTTONS, SET_SBUTTONACTION, 1),
            console_lock_on_wake: win_pwr::read_ac_u32(&active, SUB_NONE, SET_CONSOLELOCK, 1),
        };
        Ok((win_pwr::format_guid(&active), ac))
    }
    #[cfg(not(windows))]
    {
        Err(AppError::System("仅支持 Windows".into()))
    }
}

pub fn query_wake_device_lists() -> (Vec<String>, HashSet<String>) {
    let parse_lines = |raw: &str| -> Vec<String> {
        raw.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.eq_ignore_ascii_case("NONE") && *l != "无")
            .map(str::to_string)
            .collect()
    };

    let (programmable, armed) = std::thread::scope(|s| {
        let h_prog = s.spawn(|| {
            run_hidden_oem("powercfg.exe", &["/devicequery", "wake_programmable"])
                .ok()
                .filter(|o| o.code == 0)
                .map(|o| parse_lines(&o.stdout))
                .unwrap_or_default()
        });
        let h_armed = s.spawn(|| {
            run_hidden_oem("powercfg.exe", &["/devicequery", "wake_armed"])
                .ok()
                .filter(|o| o.code == 0)
                .map(|o| parse_lines(&o.stdout).into_iter().collect::<HashSet<_>>())
                .unwrap_or_default()
        });
        (
            h_prog.join().unwrap_or_default(),
            h_armed.join().unwrap_or_default(),
        )
    });

    (programmable, armed)
}

fn classify_wake_device(name: &str) -> &'static str {
    let lower = name.to_lowercase();
    if lower.contains("mouse") || name.contains("鼠标") {
        "鼠标"
    } else if lower.contains("keyboard") || name.contains("键盘") {
        "键盘"
    } else if lower.contains("ethernet")
        || lower.contains("wi-fi")
        || lower.contains("wifi")
        || lower.contains("wireless")
        || lower.contains("lan")
        || name.contains("网卡")
    {
        "网卡"
    } else if lower.contains("usb") {
        "USB / 雷电"
    } else if lower.contains("hid") {
        "HID 外设"
    } else {
        "其他硬件"
    }
}

pub fn query_power_requests_direct() -> AppResult<String> {
    let out = run_hidden_oem("powercfg.exe", &["/requests"])?;
    if out.code != 0 {
        return Err(AppError::ElevationRequired(
            "查看阻止睡眠的进程/驱动 (powercfg /requests) 需要管理员权限".into(),
        ));
    }
    Ok(out.stdout.trim().to_string())
}

pub fn set_hibernate_direct(enabled: bool, mode: Option<&str>) -> AppResult<Value> {
    let clean_mode = if enabled {
        match mode {
            Some("full") => Some("full"),
            Some("reduced") => Some("reduced"),
            Some(m) => return Err(AppError::InvalidInput(format!("不支持的休眠文件模式: {m}"))),
            None => None,
        }
    } else {
        None
    };

    let prev_present = system_info::power_caps().hiber_file_present;
    let prev_mode = read_hiber_file_mode();

    let flag = if enabled { "on" } else { "off" };
    let out = run_hidden_oem("powercfg.exe", &["/h", flag])?;
    if out.code != 0 {
        return Err(AppError::System(format!(
            "设置休眠开关失败: {} {}",
            out.stderr.trim(),
            out.stdout.trim()
        )));
    }
    if let Some(clean) = clean_mode {
        let out2 = run_hidden_oem("powercfg.exe", &["/h", "/type", clean])?;
        if out2.code != 0 {
            // Compensating rollback so a failed `/h /type` doesn't leave hibernate unexpectedly changed.
            if !prev_present {
                let _ = run_hidden_oem("powercfg.exe", &["/h", "off"]);
            } else if matches!(prev_mode.as_str(), "full" | "reduced") {
                let _ = run_hidden_oem("powercfg.exe", &["/h", "/type", &prev_mode]);
            }
            return Err(AppError::System(format!(
                "设置休眠文件模式失败（已回滚至原休眠状态）: {} {}",
                out2.stderr.trim(),
                out2.stdout.trim()
            )));
        }
    }
    Ok(json!({ "enabled": enabled, "mode": clean_mode }))
}

pub fn set_fast_startup_direct(enabled: bool) -> AppResult<Value> {
    if enabled && !system_info::power_caps().hiber_file_present {
        return Err(AppError::InvalidInput(
            "开启 Windows 快速启动需要先启用系统休眠 (hiberfil.sys)，请先开启休眠或精简休眠模式"
                .into(),
        ));
    }
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        reg::write_dword(
            RegHive::Hklm,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
            "HiberbootEnabled",
            if enabled { 1 } else { 0 },
            false,
        )?;
        Ok(json!({ "fastStartupEnabled": enabled }))
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Err(AppError::System("仅支持 Windows".into()))
    }
}

pub fn set_device_wake_direct(device_name: &str, enabled: bool) -> AppResult<Value> {
    let clean = device_name.trim();
    if clean.is_empty() || clean.chars().any(char::is_control) {
        return Err(AppError::InvalidInput("非法设备名称".into()));
    }
    // Validate against real wake_programmable list to block arbitrary flags/arguments.
    let (programmable, armed) = query_wake_device_lists();
    if !programmable.iter().any(|d| d == clean) && !armed.contains(clean) {
        return Err(AppError::NotFound(format!(
            "设备不在本机可唤醒列表中: {clean}"
        )));
    }
    let verb = if enabled {
        "/deviceenablewake"
    } else {
        "/devicedisablewake"
    };
    let out = run_hidden_oem("powercfg.exe", &[verb, clean])?;
    if out.code != 0 {
        return Err(AppError::System(format!(
            "修改设备唤醒权限失败: {} {}",
            out.stderr.trim(),
            out.stdout.trim()
        )));
    }
    Ok(json!({ "deviceName": clean, "armed": enabled }))
}

pub fn power_scheme_op_direct(op: &str, guid: &str) -> AppResult<Value> {
    if !is_valid_guid_str(guid) {
        return Err(AppError::InvalidInput(format!("非法方案 GUID: {guid}")));
    }
    match op {
        "duplicate_ultimate" => {
            if !guid.eq_ignore_ascii_case(ULTIMATE_TEMPLATE_GUID) {
                return Err(AppError::InvalidInput("仅允许复制卓越性能模板 GUID".into()));
            }
            let out = run_hidden_oem("powercfg.exe", &["/duplicatescheme", ULTIMATE_TEMPLATE_GUID])?;
            if out.code != 0 {
                return Err(AppError::System(format!(
                    "解锁卓越性能方案失败: {} {}",
                    out.stderr.trim(),
                    out.stdout.trim()
                )));
            }
            let created_guid = extract_first_guid(&out.stdout).unwrap_or_default();
            Ok(json!({ "createdGuid": created_guid, "raw": out.stdout.trim() }))
        }
        "delete" => {
            if is_protected_scheme_guid(guid) {
                return Err(AppError::InvalidInput(
                    "内置系统电源方案禁止删除".into(),
                ));
            }
            #[cfg(windows)]
            if let Ok(active) = win_pwr::get_active_scheme_guid() {
                if win_pwr::format_guid(&active).eq_ignore_ascii_case(guid) {
                    return Err(AppError::InvalidInput(
                        "当前正在使用的活动电源方案禁止删除，请先切换至其他方案".into(),
                    ));
                }
            }
            let out = run_hidden_oem("powercfg.exe", &["/delete", guid])?;
            if out.code != 0 {
                return Err(AppError::System(format!(
                    "删除电源方案失败: {} {}",
                    out.stderr.trim(),
                    out.stdout.trim()
                )));
            }
            Ok(json!({ "deletedGuid": guid }))
        }
        _ => Err(AppError::InvalidInput(format!("不支持的方案操作: {op}"))),
    }
}

pub fn extract_first_guid(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    if bytes.len() < 36 {
        return None;
    }
    for i in 0..=(bytes.len() - 36) {
        if let Ok(slice) = std::str::from_utf8(&bytes[i..i + 36]) {
            if is_valid_guid_str(slice) {
                return Some(slice.to_lowercase());
            }
        }
    }
    None
}

fn read_hiber_file_mode() -> String {
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        match reg::read_dword(
            RegHive::Hklm,
            r"SYSTEM\CurrentControlSet\Control\Power",
            "HiberFileType",
            false,
        ) {
            Some(1) => "reduced".into(),
            Some(2) => "full".into(),
            _ => "unknown".into(),
        }
    }
    #[cfg(not(windows))]
    {
        "unknown".into()
    }
}

/// Fast pure-Win32 lookup for only the active power scheme friendly name (`< 0.5 ms`, zero subprocesses).
pub fn get_active_plan_name() -> String {
    #[cfg(windows)]
    {
        if let Ok(g) = win_pwr::get_active_scheme_guid() {
            return win_pwr::read_scheme_name(&g);
        }
    }
    "平衡".into()
}

pub fn get_power_state(keep_awake_mode: KeepAwakeMode) -> AppResult<PowerStateSnapshot> {
    #[cfg(windows)]
    let plans = win_pwr::list_schemes()?;
    #[cfg(not(windows))]
    let plans: Vec<PowerPlanInfo> = Vec::new();

    let (active_plan_guid, ac) = read_current_ac_settings()?;
    let active_plan_name = plans
        .iter()
        .find(|p| p.active)
        .map(|p| p.name.clone())
        .unwrap_or_else(|| active_plan_guid.clone());
    let has_ultimate_plan = plans.iter().any(|p| p.is_ultimate);

    let caps = system_info::power_caps();
    let sys_drive = std::env::var("SystemDrive")
        .ok()
        .filter(|s| s.len() == 2 && s.ends_with(':'))
        .unwrap_or_else(|| "C:".into());
    let hiber_file_bytes = locked_file_size(&format!(r"{sys_drive}\hiberfil.sys"));
    let hiber_file_mode = read_hiber_file_mode();
    let self_elevated = system_info::is_current_process_elevated();

    // Run independent `powercfg.exe` queries concurrently instead of serially (~4x faster).
    let ((programmable, armed_set), last_wake, wake_timers, (requests, requests_elevated)) =
        std::thread::scope(|s| {
            let h_wake = s.spawn(query_wake_device_lists);
            let h_last = s.spawn(|| {
                run_hidden_oem("powercfg.exe", &["/lastwake"])
                    .ok()
                    .map(|o| o.stdout.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "无记录".into())
            });
            let h_timers = s.spawn(|| {
                run_hidden_oem("powercfg.exe", &["/waketimers"])
                    .ok()
                    .map(|o| o.stdout.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "当前无活动唤醒定时器".into())
            });
            let h_req = s.spawn(|| {
                if !self_elevated {
                    (
                        "查看阻止睡眠的进程与驱动（powercfg /requests）需要管理员权限，请点击右上角「扫描阻止睡眠项」通过按需 UAC 读取。".into(),
                        false,
                    )
                } else {
                    match query_power_requests_direct() {
                        Ok(txt) => (txt, true),
                        Err(_) => (
                            "查看阻止睡眠的进程与驱动（powercfg /requests）需要管理员权限，请点击右上角「扫描阻止睡眠项」通过按需 UAC 读取。".into(),
                            false,
                        ),
                    }
                }
            });
            (
                h_wake.join().unwrap_or_default(),
                h_last.join().unwrap_or_else(|_| "无记录".into()),
                h_timers.join().unwrap_or_else(|_| "当前无活动唤醒定时器".into()),
                h_req.join().unwrap_or_else(|_| (String::new(), false)),
            )
        });

    let mut seen = HashSet::new();
    let mut wake_devices = Vec::new();
    for dev in programmable.into_iter().chain(armed_set.iter().cloned()) {
        if !seen.insert(dev.clone()) {
            continue;
        }
        let is_armed = armed_set.contains(&dev);
        let category = classify_wake_device(&dev).to_string();
        wake_devices.push(WakeDeviceInfo {
            name: dev,
            armed: is_armed,
            category,
        });
    }
    // Armed devices first, then by category & name
    wake_devices.sort_by(|a, b| {
        b.armed
            .cmp(&a.armed)
            .then_with(|| a.category.cmp(&b.category))
            .then_with(|| a.name.cmp(&b.name))
    });

    let mut unsupported_notes = Vec::new();
    if !caps.has_battery {
        unsupported_notes.push("检测到台式机（无电池）：已自动隐藏电池超时策略与笔记本合盖动作。".into());
    }
    if !caps.supports_s0_modern_standby {
        unsupported_notes.push("固件不支持 S0 现代低电量待机（使用传统 S3 睡眠，功耗与唤醒更可控）。".into());
    }
    unsupported_notes.push("若已开启 WSL2 / VirtualMachinePlatform（Hypervisor），Windows 会自动禁用「混合睡眠」。".into());

    Ok(PowerStateSnapshot {
        plans,
        active_plan_guid,
        active_plan_name,
        has_ultimate_plan,
        ac,
        caps,
        hiber_file_bytes,
        hiber_file_mode,
        keep_awake_mode,
        wake_devices,
        diagnostics: PowerDiagnostics {
            last_wake,
            wake_timers,
            requests,
            requests_elevated,
        },
        unsupported_notes,
    })
}

// ---------------------------------------------------------------------------
// ActionEngine Handlers for Module B (Power)
// ---------------------------------------------------------------------------

pub struct PowerSchemeSetAction;

impl ActionHandler for PowerSchemeSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "power.scheme.set_active".into(),
            module: "power".into(),
            title: "切换活动电源方案".into(),
            description: "通过 Win32 PowerSetActiveScheme 即时切换电源方案，支持一键回滚".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        #[cfg(windows)]
        {
            let plans = win_pwr::list_schemes()?;
            let active = plans.into_iter().find(|p| p.active);
            Ok(json!({
                "guid": active.as_ref().map(|p| p.guid.clone()).unwrap_or_default(),
                "name": active.as_ref().map(|p| p.name.clone()).unwrap_or_default(),
            }))
        }
        #[cfg(not(windows))]
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let target_guid = input
            .get("guid")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少 guid".into()))?
            .to_lowercase();
        if !is_valid_guid_str(&target_guid) {
            return Err(AppError::InvalidInput("电源方案 GUID 格式无效".into()));
        }
        let before = self.read_state(ctx)?;
        let cur_guid = before
            .get("guid")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let cur_name = before
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(cur_guid);
        let target_name = input
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(&target_guid);
        let summary = format!("{cur_name} -> {target_name}");
        let changed = !cur_guid.eq_ignore_ascii_case(&target_guid);
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary,
            requires_elevation: false,
            risk: RiskLevel::Safe,
            before,
            after: json!({ "guid": target_guid, "name": target_name }),
            changed,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let target_guid = input
            .get("guid")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少 guid".into()))?
            .to_lowercase();
        let prev = self.read_state(ctx)?;
        let prev_name = prev.get("name").and_then(Value::as_str).unwrap_or("");
        let target_name = input
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(&target_guid);
        #[cfg(windows)]
        win_pwr::set_active_scheme(&target_guid)?;
        Ok((
            format!("电源方案：{prev_name} -> {target_name}"),
            json!({ "guid": target_guid, "name": target_name }),
            false,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        _ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let prev_guid = snapshot
            .get("guid")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 guid".into()))?;
        let prev_name = snapshot
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(prev_guid);
        #[cfg(windows)]
        win_pwr::set_active_scheme(prev_guid)?;
        Ok((
            format!("已恢复电源方案为「{prev_name}」"),
            json!({ "guid": prev_guid, "name": prev_name }),
            false,
        ))
    }
}

pub struct PowerUnlockUltimateAction;

impl ActionHandler for PowerUnlockUltimateAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "power.scheme.unlock_ultimate".into(),
            module: "power".into(),
            title: "解锁「卓越性能」电源方案".into(),
            description: "基于 Windows 内置模板 e9a42b02-... 复制出卓越性能方案（不支持自动回滚，可在系统电源选项中管理）".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        #[cfg(windows)]
        {
            let has = win_pwr::list_schemes()?.iter().any(|p| p.is_ultimate);
            Ok(json!({ "hasUltimatePlan": has }))
        }
        #[cfg(not(windows))]
        Ok(json!({ "hasUltimatePlan": false }))
    }

    fn preview(&self, _input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let before = self.read_state(ctx)?;
        let has = before
            .get("hasUltimatePlan")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: if has {
                "卓越性能方案已存在".into()
            } else {
                "复制 Windows 隐藏的「卓越性能」方案".into()
            },
            requires_elevation: true,
            risk: RiskLevel::Elevated,
            before,
            after: json!({ "hasUltimatePlan": true }),
            changed: !has,
        })
    }

    fn apply(&self, _input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let res = ctx.elevated.execute(ElevatedCommand::PowerSchemeOp {
            op: "duplicate_ultimate".into(),
            guid: ULTIMATE_TEMPLATE_GUID.into(),
        })?;
        let created = res
            .get("createdGuid")
            .and_then(Value::as_str)
            .unwrap_or("");
        Ok((format!("已解锁「卓越性能」电源方案 ({created})"), res, true))
    }
}

pub struct PowerAcSettingsSetAction;

impl PowerAcSettingsSetAction {
    fn field_defs() -> &'static [(&'static str, &'static str, &'static str, &'static str, u32)] {
        &[
            ("videoIdleSecs", SUB_VIDEO, SET_VIDEOIDLE, "息屏超时", 86400 * 7),
            ("standbyIdleSecs", SUB_SLEEP, SET_STANDBYIDLE, "S3 睡眠超时", 86400 * 7),
            ("hibernateIdleSecs", SUB_SLEEP, SET_HIBERNATEIDLE, "S4 休眠超时", 86400 * 7),
            ("diskIdleSecs", SUB_DISK, SET_DISKIDLE, "硬盘休眠超时", 86400 * 7),
            ("rtcWake", SUB_SLEEP, SET_RTCWAKE, "允许唤醒定时器", 2),
            ("cpuMinPct", SUB_PROCESSOR, SET_PROCTHROTTLEMIN, "CPU 最小状态%", 100),
            ("cpuMaxPct", SUB_PROCESSOR, SET_PROCTHROTTLEMAX, "CPU 最大状态%", 100),
            ("usbSelectiveSuspend", SUB_USB, SET_USBSELECTSUSPEND, "USB 选择性暂停", 1),
            ("pcieAspm", SUB_PCIE, SET_ASPM, "PCIe 节能 ASPM", 2),
            ("powerButtonAction", SUB_BUTTONS, SET_PBUTTONACTION, "电源按钮动作", 4),
            ("sleepButtonAction", SUB_BUTTONS, SET_SBUTTONACTION, "睡眠按钮动作", 4),
            ("consoleLockOnWake", SUB_NONE, SET_CONSOLELOCK, "唤醒后需密码", 1),
        ]
    }

    fn current_map(ac: &PowerAcSettings) -> serde_json::Map<String, Value> {
        let mut m = serde_json::Map::new();
        m.insert("videoIdleSecs".into(), json!(ac.video_idle_secs));
        m.insert("standbyIdleSecs".into(), json!(ac.standby_idle_secs));
        m.insert("hibernateIdleSecs".into(), json!(ac.hibernate_idle_secs));
        m.insert("diskIdleSecs".into(), json!(ac.disk_idle_secs));
        m.insert("rtcWake".into(), json!(ac.rtc_wake));
        m.insert("cpuMinPct".into(), json!(ac.cpu_min_pct));
        m.insert("cpuMaxPct".into(), json!(ac.cpu_max_pct));
        m.insert("usbSelectiveSuspend".into(), json!(ac.usb_selective_suspend));
        m.insert("pcieAspm".into(), json!(ac.pcie_aspm));
        m.insert("powerButtonAction".into(), json!(ac.power_button_action));
        m.insert("sleepButtonAction".into(), json!(ac.sleep_button_action));
        m.insert("consoleLockOnWake".into(), json!(ac.console_lock_on_wake));
        m
    }
}

impl ActionHandler for PowerAcSettingsSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "power.ac_settings.set".into(),
            module: "power".into(),
            title: "修改电源超时与高级 AC 参数".into(),
            description: "通过 Win32 PowerWriteACValueIndex 修改当前电源方案的息屏/睡眠/休眠/唤醒定时器/CPU/USB/PCIe/按钮动作".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        let (scheme, ac) = read_current_ac_settings()?;
        Ok(json!({ "schemeGuid": scheme, "values": Self::current_map(&ac) }))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let (scheme, ac) = read_current_ac_settings()?;
        let cur = Self::current_map(&ac);
        let eff_min = input
            .get("cpuMinPct")
            .and_then(Value::as_u64)
            .unwrap_or(ac.cpu_min_pct as u64);
        let eff_max = input
            .get("cpuMaxPct")
            .and_then(Value::as_u64)
            .unwrap_or(ac.cpu_max_pct as u64);
        validate_ac_cpu_bounds(eff_min, eff_max)?;

        let mut before_changed = serde_json::Map::new();
        let mut after_changed = serde_json::Map::new();
        let mut labels = Vec::new();

        for &(key, _, _, label, max_v) in Self::field_defs() {
            if let Some(raw) = input.get(key).and_then(Value::as_u64) {
                if raw > max_v as u64 {
                    return Err(AppError::InvalidInput(format!("{label} 超出允许范围 (0..={max_v})")));
                }
                let next_v = raw as u32;
                let prev_v = cur.get(key).and_then(Value::as_u64).unwrap_or(0) as u32;
                if prev_v != next_v {
                    before_changed.insert(key.into(), json!(prev_v));
                    after_changed.insert(key.into(), json!(next_v));
                    labels.push(format!("{label}: {prev_v}->{next_v}"));
                }
            }
        }

        let changed = !labels.is_empty();
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: if changed {
                labels.join("，")
            } else {
                "电源参数无变化".into()
            },
            requires_elevation: false,
            risk: RiskLevel::Safe,
            before: json!({ "schemeGuid": scheme, "values": before_changed }),
            after: json!({ "schemeGuid": scheme, "values": after_changed }),
            changed,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let (scheme, ac) = read_current_ac_settings()?;
        let cur = Self::current_map(&ac);
        let eff_min = input
            .get("cpuMinPct")
            .and_then(Value::as_u64)
            .unwrap_or(ac.cpu_min_pct as u64);
        let eff_max = input
            .get("cpuMaxPct")
            .and_then(Value::as_u64)
            .unwrap_or(ac.cpu_max_pct as u64);
        validate_ac_cpu_bounds(eff_min, eff_max)?;

        // Validate all requested fields before mutating any setting.
        let mut plan: Vec<(&'static str, &'static str, &'static str, &'static str, u32, u32)> =
            Vec::new();
        for &(key, sg, st, label, max_v) in Self::field_defs() {
            let Some(raw) = input.get(key).and_then(Value::as_u64) else {
                continue;
            };
            if raw > max_v as u64 {
                return Err(AppError::InvalidInput(format!("{label} 超出允许范围 (0..={max_v})")));
            }
            let next_v = raw as u32;
            let prev_v = cur.get(key).and_then(Value::as_u64).unwrap_or(0) as u32;
            if prev_v != next_v {
                plan.push((key, sg, st, label, prev_v, next_v));
            }
        }

        let mut applied = serde_json::Map::new();
        let mut applied_prev: Vec<(&'static str, &'static str, u32)> = Vec::new();
        let mut labels = Vec::new();
        let mut used_elev = false;

        for (key, sg, st, label, prev_v, next_v) in plan {
            let write_res = match write_ac_setting_direct(&scheme, sg, st, next_v) {
                Ok(()) => Ok(()),
                Err(AppError::ElevationRequired(_)) => {
                    used_elev = true;
                    ctx.elevated
                        .execute(ElevatedCommand::SetPowerAcValue {
                            scheme_guid: scheme.clone(),
                            subgroup_guid: sg.into(),
                            setting_guid: st.into(),
                            value: next_v,
                        })
                        .map(|_| ())
                }
                Err(e) => Err(e),
            };
            if let Err(e) = write_res {
                // Compensating rollback in reverse order for all earlier AC writes in this batch.
                for (r_sg, r_st, r_prev) in applied_prev.into_iter().rev() {
                    if let Err(AppError::ElevationRequired(_)) =
                        write_ac_setting_direct(&scheme, r_sg, r_st, r_prev)
                    {
                        let _ = ctx.elevated.execute(ElevatedCommand::SetPowerAcValue {
                            scheme_guid: scheme.clone(),
                            subgroup_guid: r_sg.into(),
                            setting_guid: r_st.into(),
                            value: r_prev,
                        });
                    }
                }
                return Err(e);
            }
            applied_prev.push((sg, st, prev_v));
            applied.insert(key.into(), json!(next_v));
            labels.push(format!("{label}: {prev_v} -> {next_v}"));
        }

        Ok((
            format!("已更新电源参数：{}", labels.join("；")),
            json!({ "schemeGuid": scheme, "values": applied }),
            used_elev,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let scheme = snapshot
            .get("schemeGuid")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 schemeGuid".into()))?;
        let vals = snapshot
            .get("values")
            .and_then(Value::as_object)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 values".into()))?;

        let mut used_elev = false;
        let mut restored = Vec::new();
        for &(key, sg, st, label, _) in Self::field_defs() {
            let Some(prev_v) = vals.get(key).and_then(Value::as_u64) else {
                continue;
            };
            let v = prev_v as u32;
            match write_ac_setting_direct(scheme, sg, st, v) {
                Ok(()) => {}
                Err(AppError::ElevationRequired(_)) => {
                    ctx.elevated.execute(ElevatedCommand::SetPowerAcValue {
                        scheme_guid: scheme.into(),
                        subgroup_guid: sg.into(),
                        setting_guid: st.into(),
                        value: v,
                    })?;
                    used_elev = true;
                }
                Err(e) => return Err(e),
            }
            restored.push(format!("{label}={v}"));
        }
        Ok((
            format!("已回滚电源参数：{}", restored.join("，")),
            snapshot.clone(),
            used_elev,
        ))
    }
}

pub struct PowerHibernateSetAction;

impl ActionHandler for PowerHibernateSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "power.hibernate.set".into(),
            module: "power".into(),
            title: "开关系统休眠 / hiberfil.sys 模式".into(),
            description: "启用或关闭休眠功能并切换 full（完整休眠）/ reduced（仅快速启动精简文件）".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        let caps = system_info::power_caps();
        Ok(json!({
            "enabled": caps.hiber_file_present,
            "mode": read_hiber_file_mode(),
            "fastStartupEnabled": caps.fast_startup_enabled,
        }))
    }

    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let enabled = input
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled".into()))?;
        let mode = input
            .get("mode")
            .and_then(Value::as_str)
            .map(str::to_string);
        if let Some(ref m) = mode {
            if !matches!(m.as_str(), "full" | "reduced") {
                return Err(AppError::InvalidInput("mode 仅支持 full 或 reduced".into()));
            }
        }
        let before = self.read_state(ctx)?;
        let cur_en = before
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let cur_mode = before.get("mode").and_then(Value::as_str).unwrap_or("unknown");
        let changed = cur_en != enabled
            || (enabled && mode.as_deref().map(|m| m != cur_mode).unwrap_or(false));
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: if enabled {
                format!(
                    "启用休眠{}",
                    mode.as_deref()
                        .map(|m| format!(" (模式: {m})"))
                        .unwrap_or_default()
                )
            } else {
                "关闭休眠（释放 C:\\hiberfil.sys 磁盘空间）".into()
            },
            requires_elevation: true,
            risk: RiskLevel::Elevated,
            before,
            after: json!({ "enabled": enabled, "mode": mode }),
            changed,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let enabled = input
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled".into()))?;
        let mode = input
            .get("mode")
            .and_then(Value::as_str)
            .map(str::to_string);
        let res = ctx.elevated.execute(ElevatedCommand::SetHibernate {
            enabled,
            mode: mode.clone(),
        })?;
        let msg = if enabled {
            format!(
                "已启用休眠{}",
                mode.as_deref()
                    .map(|m| format!("（hiberfil 模式：{m}）"))
                    .unwrap_or_default()
            )
        } else {
            "已关闭休眠并释放 hiberfil.sys".into()
        };
        Ok((msg, res, true))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let prev_en = snapshot
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 enabled".into()))?;
        let prev_mode = snapshot
            .get("mode")
            .and_then(Value::as_str)
            .filter(|m| matches!(*m, "full" | "reduced"))
            .map(str::to_string);
        let prev_fast_startup = snapshot
            .get("fastStartupEnabled")
            .and_then(Value::as_bool);
        let res = ctx.elevated.execute(ElevatedCommand::SetHibernate {
            enabled: prev_en,
            mode: if prev_en { prev_mode } else { None },
        })?;
        if prev_en && prev_fast_startup == Some(true) {
            ctx.elevated
                .execute(ElevatedCommand::SetFastStartup { enabled: true })?;
        }
        Ok((
            format!("已恢复休眠状态为：{}", if prev_en { "启用" } else { "关闭" }),
            res,
            true,
        ))
    }
}

pub struct PowerFastStartupSetAction;

impl ActionHandler for PowerFastStartupSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "power.fast_startup.set".into(),
            module: "power".into(),
            title: "开关 Windows 快速启动".into(),
            description: "修改 HiberbootEnabled；关闭快速启动可提升 WOL 远程开机与冷重启兼容性".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        let cur = system_info::power_caps().fast_startup_enabled.unwrap_or(false);
        Ok(json!({ "enabled": cur }))
    }

    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let enabled = input
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled".into()))?;
        if enabled && !system_info::power_caps().hiber_file_present {
            return Err(AppError::InvalidInput(
                "开启 Windows 快速启动需要先启用系统休眠 (hiberfil.sys)，请先开启休眠或精简休眠模式"
                    .into(),
            ));
        }
        let before = self.read_state(ctx)?;
        let cur = before.get("enabled").and_then(Value::as_bool).unwrap_or(false);
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("快速启动：{} -> {}", if cur { "开启" } else { "关闭" }, if enabled { "开启" } else { "关闭" }),
            requires_elevation: true,
            risk: RiskLevel::Elevated,
            before,
            after: json!({ "enabled": enabled }),
            changed: cur != enabled,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let enabled = input
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled".into()))?;
        if enabled && !system_info::power_caps().hiber_file_present {
            return Err(AppError::InvalidInput(
                "开启 Windows 快速启动需要先启用系统休眠 (hiberfil.sys)，请先开启休眠或精简休眠模式"
                    .into(),
            ));
        }
        ctx.elevated
            .execute(ElevatedCommand::SetFastStartup { enabled })?;
        Ok((
            format!("已{} Windows 快速启动", if enabled { "开启" } else { "关闭" }),
            json!({ "enabled": enabled }),
            true,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let prev = snapshot
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 enabled".into()))?;
        ctx.elevated
            .execute(ElevatedCommand::SetFastStartup { enabled: prev })?;
        Ok((
            format!("已恢复快速启动为：{}", if prev { "开启" } else { "关闭" }),
            json!({ "enabled": prev }),
            true,
        ))
    }
}

pub struct PowerDeviceWakeSetAction;

impl ActionHandler for PowerDeviceWakeSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "power.device_wake.set".into(),
            module: "power".into(),
            title: "开关硬件唤醒计算机权限".into(),
            description: "禁止鼠标/USB4/网卡等硬件误唤醒 S3 睡眠，或按需启用网卡唤醒".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let dev = input
            .get("deviceName")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::InvalidInput("缺少 deviceName".into()))?
            .to_string();
        let enabled = input
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled".into()))?;
        let (_, armed) = query_wake_device_lists();
        let cur = armed.contains(&dev);
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: format!("{}设备唤醒：{dev}", if enabled { "允许" } else { "禁止" }),
            summary: format!("{}「{dev}」唤醒电脑", if enabled { "允许" } else { "禁止" }),
            requires_elevation: true,
            risk: RiskLevel::Elevated,
            before: json!({ "deviceName": dev, "enabled": cur }),
            after: json!({ "deviceName": dev, "enabled": enabled }),
            changed: cur != enabled,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let dev = input
            .get("deviceName")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少 deviceName".into()))?
            .trim()
            .to_string();
        let enabled = input
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled".into()))?;
        ctx.elevated.execute(ElevatedCommand::SetDeviceWake {
            device_name: dev.clone(),
            enabled,
        })?;
        Ok((
            format!("已{}「{dev}」唤醒电脑", if enabled { "允许" } else { "禁止" }),
            json!({ "deviceName": dev, "enabled": enabled }),
            true,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let dev = snapshot
            .get("deviceName")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 deviceName".into()))?;
        let prev = snapshot
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 enabled".into()))?;
        ctx.elevated.execute(ElevatedCommand::SetDeviceWake {
            device_name: dev.into(),
            enabled: prev,
        })?;
        Ok((
            format!("已恢复「{dev}」唤醒权限为：{}", if prev { "允许" } else { "禁止" }),
            json!({ "deviceName": dev, "enabled": prev }),
            true,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_validation_and_extraction() {
        assert!(is_valid_guid_str(ULTIMATE_TEMPLATE_GUID));
        assert!(!is_valid_guid_str("not-a-guid"));
        assert!(!is_valid_guid_str("e9a42b02-d5df-448d-aa00-03f14749eb6z"));
        let sample = "电源方案 GUID: 12345678-9abc-def0-1234-56789abcdef0  (卓越性能)";
        assert_eq!(
            extract_first_guid(sample).as_deref(),
            Some("12345678-9abc-def0-1234-56789abcdef0")
        );
    }

    #[test]
    fn allowed_power_setting_rejects_unknown_guids() {
        assert!(is_allowed_power_setting(SUB_SLEEP, SET_RTCWAKE));
        assert!(!is_allowed_power_setting(SUB_SLEEP, "00000000-0000-0000-0000-000000000000"));
    }

    #[test]
    fn protected_builtin_schemes_cannot_be_deleted() {
        assert!(is_protected_scheme_guid(BALANCED_SCHEME_GUID));
        assert!(is_protected_scheme_guid(HIGH_PERF_SCHEME_GUID));
        assert!(is_protected_scheme_guid(POWER_SAVER_SCHEME_GUID));
        assert!(is_protected_scheme_guid(ULTIMATE_TEMPLATE_GUID));
        assert!(power_scheme_op_direct("delete", BALANCED_SCHEME_GUID).is_err());
        assert!(power_scheme_op_direct("delete", HIGH_PERF_SCHEME_GUID).is_err());
        assert!(power_scheme_op_direct("delete", POWER_SAVER_SCHEME_GUID).is_err());
    }

    #[test]
    fn ac_cpu_bounds_reject_min_greater_than_max() {
        assert!(validate_ac_cpu_bounds(5, 100).is_ok());
        assert!(validate_ac_cpu_bounds(100, 100).is_ok());
        assert!(validate_ac_cpu_bounds(80, 50).is_err());
        assert!(validate_ac_cpu_bounds(0, 101).is_err());
    }
}
