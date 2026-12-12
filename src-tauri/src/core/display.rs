use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use chrono::Utc;
use parking_lot::{Condvar, Mutex};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::display_ccd;
use crate::core::error::{AppError, AppResult};
use crate::core::store::Store;
use crate::core::types::{
    ActionPreview, ActionSpec, AudioAppSession, AudioDeviceInfo, DisplayAudioSnapshot,
    DisplayLayoutPreset, DisplayModeOption, DisplayPresetEntry, MonitorInfo, RegHive, RiskLevel,
};
use crate::core::win_util::{self, run_hidden_oem};

const DISPLAY_PRESETS_KV: &str = "display_layout_presets";
const NIGHT_LIGHT_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate";
const DISPLAY_WATCHDOG_TIMEOUT_SECS: u64 = 15;

fn detect_virtual_screen(adapter: &str, monitor_name: &str) -> (bool, Option<String>) {
    let hay = format!("{adapter} {monitor_name}").to_lowercase();
    if hay.contains("gameviewer") {
        (true, Some("网易 UU 远程虚拟屏".into()))
    } else if hay.contains("oray") || hay.contains("sunlogin") {
        (true, Some("向日葵远程虚拟屏".into()))
    } else if hay.contains("parsec") {
        (true, Some("Parsec 虚拟屏".into()))
    } else if hay.contains("spacedesk") {
        (true, Some("Spacedesk 扩展虚拟屏".into()))
    } else if hay.contains("virtual") || hay.contains("idd") || hay.contains("indirect") {
        (true, Some("软件虚拟显示器".into()))
    } else {
        (false, None)
    }
}

pub fn load_presets(store: &Store) -> Vec<DisplayLayoutPreset> {
    store
        .get_kv(DISPLAY_PRESETS_KV)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<Vec<DisplayLayoutPreset>>(&s).ok())
        .unwrap_or_default()
}

fn save_presets(store: &Store, presets: &[DisplayLayoutPreset]) -> AppResult<()> {
    let raw = serde_json::to_string(presets)?;
    store.set_kv(DISPLAY_PRESETS_KV, &raw)
}

/// Decodes an unsigned protobuf base-128 varint (LEB128) from `bytes`, returning `(value, bytes_consumed)`.
pub(crate) fn decode_varint(bytes: &[u8]) -> Option<(u64, usize)> {
    let mut value = 0u64;
    let mut shift = 0u32;
    for (i, &b) in bytes.iter().enumerate().take(10) {
        let low = (b & 0x7F) as u64;
        if shift >= 64 || (shift == 63 && low > 1) {
            return None;
        }
        value |= low << shift;
        if (b & 0x80) == 0 {
            return Some((value, i + 1));
        }
        shift += 7;
    }
    None
}

/// Encodes an unsigned integer as a protobuf base-128 varint (LEB128).
pub(crate) fn encode_varint(mut value: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(10);
    loop {
        let mut byte = (value & 0x7F) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
            out.push(byte);
        } else {
            out.push(byte);
            break;
        }
    }
    out
}

/// Parses a Windows CloudStore Night Light `Data` blob, validating header & marker offsets.
/// Returns `(currently_on, ts_value, ts_len, len_idx, inner_hdr_idx, toggle_idx)`.
fn parse_night_light_blob(data: &[u8]) -> Option<(bool, u64, usize, usize, usize, usize)> {
    const CB_HDR: [u8; 4] = [0x43, 0x42, 0x01, 0x00];
    if data.len() < 20 || data[..4] != CB_HDR {
        return None;
    }
    let (ts, ts_len) = decode_varint(&data[10..])?;
    let tail_start = 10 + ts_len;
    let len_idx = tail_start + 3;
    let inner_hdr = len_idx + 1;
    let toggle_idx = inner_hdr + 4;
    if data.len() < toggle_idx || data[inner_hdr..toggle_idx] != CB_HDR {
        return None;
    }
    match data[len_idx] {
        0x15 => {
            if data.len() < toggle_idx + 2 || data[toggle_idx] != 0x10 || data[toggle_idx + 1] != 0x00 {
                return None;
            }
            Some((true, ts, ts_len, len_idx, inner_hdr, toggle_idx))
        }
        0x13 => {
            if data.len() >= toggle_idx + 2 && data[toggle_idx] == 0x10 && data[toggle_idx + 1] == 0x00 {
                return None;
            }
            Some((false, ts, ts_len, len_idx, inner_hdr, toggle_idx))
        }
        _ => None,
    }
}

/// Safely transforms a Windows CloudStore Night Light `Data` blob to `target_on`, verifying the
/// exact `[0x10, 0x00]` toggle marker before splicing and properly decoding/re-encoding the
/// protobuf base-128 varint timestamp without corrupting `0x7F -> 0x80` boundaries.
pub(crate) fn transform_night_light_blob(data: &[u8], target_on: bool) -> AppResult<Vec<u8>> {
    let Some((currently_on, ts, ts_len, len_idx, inner_hdr, toggle_idx)) = parse_night_light_blob(data) else {
        return Err(AppError::System(
            "当前 Windows 版本的夜间模式数据结构不受直接改写，已中止写入以防损坏配置，请点右侧「Windows 显示设置」切换"
                .into(),
        ));
    };
    if currently_on == target_on {
        return Ok(data.to_vec());
    }
    let next_ts = ts
        .checked_add(1)
        .ok_or_else(|| AppError::System("夜间模式时间戳 varint 溢出，无法安全更新".into()))?;
    let new_ts_bytes = encode_varint(next_ts);
    let tail_start = 10 + ts_len;

    let mut out = Vec::with_capacity(data.len() + new_ts_bytes.len() + 2);
    out.extend_from_slice(&data[..10]);
    out.extend_from_slice(&new_ts_bytes);
    out.extend_from_slice(&data[tail_start..len_idx]);
    out.push(if target_on { 0x15 } else { 0x13 });
    out.extend_from_slice(&data[inner_hdr..toggle_idx]);
    if target_on {
        out.push(0x10);
        out.push(0x00);
        out.extend_from_slice(&data[toggle_idx..]);
    } else {
        // Guaranteed by `parse_night_light_blob` above that `data[toggle_idx..toggle_idx+2] == [0x10, 0x00]`.
        out.extend_from_slice(&data[toggle_idx + 2..]);
    }
    Ok(out)
}

fn read_night_light_raw() -> Option<Vec<u8>> {
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        reg::read_binary(RegHive::Hkcu, NIGHT_LIGHT_SUBKEY, "Data", false)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn read_night_light_enabled() -> Option<bool> {
    let data = read_night_light_raw()?;
    if let Some((enabled, _, _, _, _, _)) = parse_night_light_blob(&data) {
        return Some(enabled);
    }
    // Fallback read-only scan for Windows 11 marker bytes `0x43, 0x42, 0x01, 0x00, 0x10, 0x00`.
    let enabled = data
        .windows(6)
        .any(|w| w == [0x43, 0x42, 0x01, 0x00, 0x10, 0x00]);
    Some(enabled)
}

fn write_night_light_raw(raw: &[u8]) -> AppResult<()> {
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        reg::write_binary(RegHive::Hkcu, NIGHT_LIGHT_SUBKEY, "Data", raw, false)
    }
    #[cfg(not(windows))]
    {
        let _ = raw;
        Err(AppError::System("仅支持 Windows".into()))
    }
}

fn write_night_light_enabled(target_on: bool) -> AppResult<()> {
    #[cfg(windows)]
    {
        let data = read_night_light_raw().ok_or_else(|| {
            AppError::System(
                "未找到系统夜间模式配置，请先在 Windows 显示设置中打开一次夜间模式".into(),
            )
        })?;
        let out = transform_night_light_blob(&data, target_on)?;
        if out == data {
            return Ok(());
        }
        write_night_light_raw(&out)
    }
    #[cfg(not(windows))]
    {
        let _ = target_on;
        Err(AppError::System("仅支持 Windows".into()))
    }
}

// ==================== Backend 15s Anti-Black-Screen Watchdog ====================

#[derive(Debug, Clone)]
enum PendingPersistTarget {
    MonitorMode {
        device_name: String,
        width: u32,
        height: u32,
        refresh_hz: u32,
        set_primary: bool,
    },
    CcdEntries(Vec<DisplayPresetEntry>),
    TopologySwitch,
}

struct PendingDisplayGuard {
    token: u64,
    rollback_entries: Vec<DisplayPresetEntry>,
    persist_target: PendingPersistTarget,
    deadline: Instant,
}

#[derive(Default)]
struct DisplayWatchdogState {
    next_token: u64,
    pending: Option<PendingDisplayGuard>,
}

fn display_watchdog() -> &'static (Mutex<DisplayWatchdogState>, Condvar) {
    static CELL: OnceLock<(Mutex<DisplayWatchdogState>, Condvar)> = OnceLock::new();
    CELL.get_or_init(|| (Mutex::new(DisplayWatchdogState::default()), Condvar::new()))
}

fn disarm_display_watchdog() -> Option<PendingDisplayGuard> {
    let (lock, cvar) = display_watchdog();
    let mut state = lock.lock();
    let taken = state.pending.take();
    if taken.is_some() {
        cvar.notify_all();
    }
    taken
}

fn apply_watchdog_rollback(entries: &[DisplayPresetEntry]) -> AppResult<()> {
    if entries.is_empty() {
        return Ok(());
    }
    #[cfg(windows)]
    {
        let _ = win_disp::apply_preset_entries_with_persist(entries, true)?;
    }
    #[cfg(not(windows))]
    {
        let _ = entries;
    }
    Ok(())
}

fn arm_display_watchdog(
    rollback_entries: Vec<DisplayPresetEntry>,
    persist_target: PendingPersistTarget,
) {
    let (lock, cvar) = display_watchdog();
    let token = {
        let mut state = lock.lock();
        state.next_token = state.next_token.wrapping_add(1).max(1);
        let token = state.next_token;
        // Preserve the last confirmed good layout if a second unconfirmed change is applied mid-countdown.
        let safe_rollback = match state.pending.take() {
            Some(prev) if !prev.rollback_entries.is_empty() => prev.rollback_entries,
            _ => rollback_entries,
        };
        state.pending = Some(PendingDisplayGuard {
            token,
            rollback_entries: safe_rollback,
            persist_target,
            deadline: Instant::now() + Duration::from_secs(DISPLAY_WATCHDOG_TIMEOUT_SECS),
        });
        cvar.notify_all();
        token
    };

    let _ = std::thread::Builder::new()
        .name("windeck-disp-watchdog".into())
        .spawn(move || {
            let (lock, cvar) = display_watchdog();
            loop {
                let mut state = lock.lock();
                match state.pending.as_ref() {
                    Some(p) if p.token == token => {
                        let now = Instant::now();
                        if now >= p.deadline {
                            let expired = state.pending.take();
                            drop(state);
                            if let Some(pending) = expired {
                                let _ = apply_watchdog_rollback(&pending.rollback_entries);
                            }
                            break;
                        }
                        let wait_dur = p.deadline.saturating_duration_since(now);
                        cvar.wait_for(&mut state, wait_dur);
                    }
                    _ => break,
                }
            }
        });
}

/// Persists a pending volatile display change (`CDS_UPDATEREGISTRY` / `SDC_SAVE_TO_DATABASE`)
/// and disarms the 15-second anti-black-screen watchdog. Returns `Ok(true)` if a pending change
/// was confirmed, or `Ok(false)` if none was active (already confirmed or already auto-reverted).
pub fn confirm_pending_display_change() -> AppResult<bool> {
    let Some(pending) = disarm_display_watchdog() else {
        return Ok(false);
    };
    #[cfg(windows)]
    match pending.persist_target {
        PendingPersistTarget::MonitorMode {
            device_name,
            width,
            height,
            refresh_hz,
            set_primary,
        } => {
            win_disp::apply_monitor_mode(&device_name, width, height, refresh_hz, set_primary, true)?;
        }
        PendingPersistTarget::CcdEntries(entries) => {
            let _ = win_disp::apply_preset_entries_with_persist(&entries, true)?;
        }
        PendingPersistTarget::TopologySwitch => {}
    }
    #[cfg(not(windows))]
    {
        let _ = pending;
    }
    Ok(true)
}

/// Immediately reverts any pending unconfirmed display change back to the pre-change layout
/// and disarms the 15-second watchdog. Returns `Ok(true)` if a pending change was reverted.
pub fn revert_pending_display_change() -> AppResult<bool> {
    let Some(pending) = disarm_display_watchdog() else {
        return Ok(false);
    };
    apply_watchdog_rollback(&pending.rollback_entries)?;
    Ok(true)
}

/// Infallible shutdown hook (intended for `request_full_exit`) that reverts any unconfirmed
/// display layout change before the process exits.
pub fn revert_pending_display_change_if_any() {
    let _ = revert_pending_display_change();
}

/// Returns remaining seconds on the backend anti-black-screen watchdog if a display change
/// is currently awaiting user confirmation.
pub fn pending_display_change_remaining_secs() -> Option<u64> {
    let (lock, _) = display_watchdog();
    let state = lock.lock();
    state
        .pending
        .as_ref()
        .map(|p| p.deadline.saturating_duration_since(Instant::now()).as_secs())
}

#[cfg(windows)]
mod win_disp {
    use std::mem::size_of;

    use windows::core::PCWSTR;
    use windows::Win32::Devices::Display::{
        DestroyPhysicalMonitors, GetMonitorBrightness, GetMonitorContrast,
        GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR,
        SetMonitorBrightness, SetMonitorContrast, PHYSICAL_MONITOR,
    };
    use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        ChangeDisplaySettingsExW, EnumDisplayDevicesW, EnumDisplayMonitors, EnumDisplaySettingsW,
        GetMonitorInfoW, CDS_NORESET, CDS_RESET, CDS_SET_PRIMARY, CDS_TEST, CDS_UPDATEREGISTRY,
        DEVMODEW, DISPLAY_DEVICEW, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP,
        DISPLAY_DEVICE_PRIMARY_DEVICE, DISP_CHANGE_SUCCESSFUL, DM_DISPLAYFREQUENCY, DM_PELSHEIGHT,
        DM_PELSWIDTH, DM_POSITION, ENUM_CURRENT_SETTINGS, HDC, HMONITOR, MONITORINFOEXW,
    };

    use super::*;
    use crate::core::win_util::to_wide;

    fn utf16_z(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end]).trim().to_string()
    }

    pub(super) struct DdcVals {
        pub(super) supported: bool,
        pub(super) brightness: Option<u32>,
        pub(super) b_min: u32,
        pub(super) b_max: u32,
        pub(super) contrast: Option<u32>,
        pub(super) c_min: u32,
        pub(super) c_max: u32,
    }

    unsafe extern "system" fn enum_mon_cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let map = &mut *(lparam.0 as *mut HashMap<String, HMONITOR>);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmon, &mut info.monitorInfo).as_bool() {
            let name = utf16_z(&info.szDevice);
            map.insert(name, hmon);
        }
        BOOL(1)
    }

    fn map_hmonitors() -> HashMap<String, HMONITOR> {
        let mut map = HashMap::new();
        unsafe {
            let _ = EnumDisplayMonitors(
                HDC::default(),
                None,
                Some(enum_mon_cb),
                LPARAM(&mut map as *mut _ as isize),
            );
        }
        map
    }

    fn read_ddc(hmon: HMONITOR) -> DdcVals {
        let mut count = 0u32;
        if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count) }.is_err() || count == 0 {
            return DdcVals {
                supported: false,
                brightness: None,
                b_min: 0,
                b_max: 100,
                contrast: None,
                c_min: 0,
                c_max: 100,
            };
        }
        let mut phys = vec![PHYSICAL_MONITOR::default(); count as usize];
        if unsafe { GetPhysicalMonitorsFromHMONITOR(hmon, &mut phys) }.is_err() {
            return DdcVals {
                supported: false,
                brightness: None,
                b_min: 0,
                b_max: 100,
                contrast: None,
                c_min: 0,
                c_max: 100,
            };
        }
        let h = phys[0].hPhysicalMonitor;
        let (mut bmin, mut bcur, mut bmax) = (0u32, 0u32, 100u32);
        let b_ok = unsafe { GetMonitorBrightness(h, &mut bmin, &mut bcur, &mut bmax) } != 0;
        let (mut cmin, mut ccur, mut cmax) = (0u32, 0u32, 100u32);
        let c_ok = unsafe { GetMonitorContrast(h, &mut cmin, &mut ccur, &mut cmax) } != 0;
        unsafe {
            let _ = DestroyPhysicalMonitors(&phys);
        }
        DdcVals {
            supported: b_ok || c_ok,
            brightness: if b_ok { Some(bcur) } else { None },
            b_min: bmin,
            b_max: bmax.max(1),
            contrast: if c_ok { Some(ccur) } else { None },
            c_min: cmin,
            c_max: cmax.max(1),
        }
    }

    fn find_hmonitor(map: &HashMap<String, HMONITOR>, device_name: &str) -> Option<HMONITOR> {
        map.get(device_name).copied().or_else(|| {
            map.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(device_name))
                .map(|(_, &v)| v)
        })
    }

    pub(super) fn read_ddc_for_device(device_name: &str) -> AppResult<DdcVals> {
        let map = map_hmonitors();
        let hmon = find_hmonitor(&map, device_name)
            .ok_or_else(|| AppError::NotFound(format!("未找到活跃显示器 {device_name}")))?;
        Ok(read_ddc(hmon))
    }

    pub fn set_ddc(device_name: &str, brightness: Option<u32>, contrast: Option<u32>) -> AppResult<()> {
        if brightness.is_none() && contrast.is_none() {
            return Err(AppError::InvalidInput("未指定要调整的亮度或对比度参数".into()));
        }
        let map = map_hmonitors();
        let hmon = find_hmonitor(&map, device_name)
            .ok_or_else(|| AppError::NotFound(format!("未找到活跃显示器 {device_name}")))?;
        let mut count = 0u32;
        unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count) }
            .map_err(|_| AppError::System("该显示器不支持 DDC/CI 硬件调节".into()))?;
        if count == 0 {
            return Err(AppError::System("未检测到物理显示器句柄".into()));
        }
        let mut phys = vec![PHYSICAL_MONITOR::default(); count as usize];
        unsafe { GetPhysicalMonitorsFromHMONITOR(hmon, &mut phys) }
            .map_err(|_| AppError::System("获取物理显示器 DDC/CI 句柄失败".into()))?;
        let h = phys[0].hPhysicalMonitor;

        // Read true live DDC bounds & current values before mutating so we clamp accurately
        // and can roll back brightness if contrast subsequently fails.
        let (mut bmin, mut bcur, mut bmax) = (0u32, 0u32, 100u32);
        let b_ok = unsafe { GetMonitorBrightness(h, &mut bmin, &mut bcur, &mut bmax) } != 0;
        let (mut cmin, mut ccur, mut cmax) = (0u32, 0u32, 100u32);
        let c_ok = unsafe { GetMonitorContrast(h, &mut cmin, &mut ccur, &mut cmax) } != 0;

        let mut err_msg: Option<&'static str> = None;
        let mut brightness_applied = false;

        if let Some(b) = brightness {
            let clamped_b = if b_ok {
                b.clamp(bmin, bmax.max(bmin))
            } else {
                b.min(100)
            };
            if unsafe { SetMonitorBrightness(h, clamped_b) } == 0 {
                err_msg = Some("该显示器未响应 DDC/CI 亮度指令（请检查显示器 OSD 中是否开启 DDC/CI）");
            } else {
                brightness_applied = true;
            }
        }
        if err_msg.is_none() {
            if let Some(c) = contrast {
                let clamped_c = if c_ok {
                    c.clamp(cmin, cmax.max(cmin))
                } else {
                    c.min(100)
                };
                if unsafe { SetMonitorContrast(h, clamped_c) } == 0 {
                    // Compensating rollback of brightness if we already mutated it in the same call.
                    if brightness_applied && b_ok {
                        let _ = unsafe { SetMonitorBrightness(h, bcur) };
                    }
                    err_msg = Some("该显示器未响应 DDC/CI 对比度指令");
                }
            }
        }
        unsafe {
            let _ = DestroyPhysicalMonitors(&phys);
        }
        if let Some(m) = err_msg {
            Err(AppError::System(m.into()))
        } else {
            Ok(())
        }
    }

    pub fn list_gpu_names() -> Vec<String> {
        let mut set = BTreeSet::new();
        let mut idx = 0u32;
        loop {
            let mut dd = DISPLAY_DEVICEW {
                cb: size_of::<DISPLAY_DEVICEW>() as u32,
                ..Default::default()
            };
            if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), idx, &mut dd, 0) }.as_bool() {
                break;
            }
            let adapter = utf16_z(&dd.DeviceString);
            if !adapter.is_empty() && !adapter.to_lowercase().contains("basic render") {
                set.insert(adapter);
            }
            idx += 1;
            if idx > 64 {
                break;
            }
        }
        set.into_iter().collect()
    }

    fn enum_available_modes(dev_name: &str) -> Vec<DisplayModeOption> {
        if dev_name.is_empty() {
            return vec![];
        }
        let dev_wide = to_wide(dev_name);
        let mut mode_set = BTreeSet::new();
        let mut m_idx = 0u32;
        loop {
            let mut dm = DEVMODEW {
                dmSize: size_of::<DEVMODEW>() as u16,
                ..Default::default()
            };
            if !unsafe {
                EnumDisplaySettingsW(
                    PCWSTR(dev_wide.as_ptr()),
                    windows::Win32::Graphics::Gdi::ENUM_DISPLAY_SETTINGS_MODE(m_idx),
                    &mut dm,
                )
            }
            .as_bool()
            {
                break;
            }
            m_idx += 1;
            if dm.dmBitsPerPel >= 32 && dm.dmPelsWidth >= 1024 && dm.dmPelsHeight >= 720 {
                mode_set.insert((dm.dmPelsWidth, dm.dmPelsHeight, dm.dmDisplayFrequency));
            }
            if m_idx > 2048 {
                break;
            }
        }
        let mut available_modes: Vec<DisplayModeOption> = mode_set
            .into_iter()
            .map(|(w, h, r)| DisplayModeOption {
                width: w,
                height: h,
                refresh_hz: r,
            })
            .collect();
        available_modes.sort_by(|a, b| {
            (b.width * b.height)
                .cmp(&(a.width * a.height))
                .then(b.width.cmp(&a.width))
                .then(b.refresh_hz.cmp(&a.refresh_hz))
        });
        available_modes.truncate(40);
        available_modes
    }

    struct GdiDevMeta {
        adapter_name: String,
        mon_string: String,
        is_primary: bool,
        attached: bool,
    }

    fn collect_gdi_meta() -> HashMap<String, GdiDevMeta> {
        let mut map = HashMap::new();
        let mut idx = 0u32;
        loop {
            let mut dd = DISPLAY_DEVICEW {
                cb: size_of::<DISPLAY_DEVICEW>() as u32,
                ..Default::default()
            };
            if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), idx, &mut dd, 0) }.as_bool() {
                break;
            }
            idx += 1;
            let dev_name = utf16_z(&dd.DeviceName);
            if dev_name.is_empty() {
                continue;
            }
            let adapter_name = utf16_z(&dd.DeviceString);
            let attached = (dd.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP) != 0;
            let is_primary = (dd.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE) != 0;
            let dev_wide = to_wide(&dev_name);
            let mut mon_dd = DISPLAY_DEVICEW {
                cb: size_of::<DISPLAY_DEVICEW>() as u32,
                ..Default::default()
            };
            let mon_string = if unsafe {
                EnumDisplayDevicesW(PCWSTR(dev_wide.as_ptr()), 0, &mut mon_dd, 0)
            }
            .as_bool()
            {
                utf16_z(&mon_dd.DeviceString)
            } else {
                String::new()
            };
            map.insert(
                dev_name.to_ascii_lowercase(),
                GdiDevMeta {
                    adapter_name,
                    mon_string,
                    is_primary,
                    attached,
                },
            );
            if idx > 64 {
                break;
            }
        }
        map
    }

    fn finalize_monitor_order_and_numbers(out: &mut [MonitorInfo]) {
        out.sort_by(|a, b| {
            b.attached
                .cmp(&a.attached)
                .then(b.is_primary.cmp(&a.is_primary))
                .then(a.pos_x.cmp(&b.pos_x))
                .then(a.pos_y.cmp(&b.pos_y))
                .then(a.device_name.cmp(&b.device_name))
                .then(a.monitor_key.cmp(&b.monitor_key))
        });
        let mut next_num = 1u32;
        for m in out.iter_mut() {
            if m.attached {
                m.display_number = next_num;
                next_num += 1;
            } else {
                m.display_number = 0;
            }
        }
        display_ccd::disambiguate_monitor_names(out);
    }

    pub fn list_monitors() -> Vec<MonitorInfo> {
        list_monitors_ex(true)
    }

    pub fn list_monitors_fast() -> Vec<MonitorInfo> {
        list_monitors_ex(false)
    }

    fn list_monitors_ex(include_modes_and_ddc: bool) -> Vec<MonitorInfo> {
        let hmap = if include_modes_and_ddc {
            map_hmonitors()
        } else {
            HashMap::new()
        };
        let gdi_meta = collect_gdi_meta();

        if let Ok(records) = display_ccd::query_ccd_records() {
            if !records.is_empty() {
                // Query slow I2C DDC/CI brightness/contrast across physical monitors in parallel (~5x faster on 5-screen setups).
                let ddc_map: HashMap<String, DdcVals> = if include_modes_and_ddc {
                    let mut targets: Vec<(String, isize)> = Vec::new();
                    let mut seen_dev: HashSet<String> = HashSet::new();
                    for rec in &records {
                        if !rec.active || rec.is_indirect_virtual || rec.device_name.is_empty() {
                            continue;
                        }
                        let gdi_key = rec.device_name.to_ascii_lowercase();
                        if !seen_dev.insert(gdi_key.clone()) {
                            continue;
                        }
                        let meta = gdi_meta.get(&gdi_key);
                        let adapter_name = meta.map(|g| g.adapter_name.as_str()).unwrap_or("");
                        let mon_string = meta.map(|g| g.mon_string.as_str()).unwrap_or("");
                        let (det_virtual, _) = detect_virtual_screen(
                            adapter_name,
                            &format!("{} {}", rec.edid_name, mon_string),
                        );
                        if det_virtual {
                            continue;
                        }
                        if let Some(&hm) = hmap.get(&rec.device_name) {
                            targets.push((gdi_key, hm.0 as isize));
                        }
                    }
                    std::thread::scope(|s| {
                        let handles: Vec<_> = targets
                            .into_iter()
                            .map(|(key, raw_hm)| {
                                s.spawn(move || (key, read_ddc(HMONITOR(raw_hm as *mut _))))
                            })
                            .collect();
                        handles
                            .into_iter()
                            .filter_map(|h| h.join().ok())
                            .collect()
                    })
                } else {
                    HashMap::new()
                };

                let mut out = Vec::with_capacity(records.len());
                let mut modes_cache: HashMap<String, Vec<DisplayModeOption>> = HashMap::new();
                let mut ddc_claimed: HashSet<String> = HashSet::new();

                for rec in records {
                    let gdi_key = rec.device_name.to_ascii_lowercase();
                    let meta = gdi_meta.get(&gdi_key);
                    let adapter_name = meta
                        .map(|g| g.adapter_name.clone())
                        .unwrap_or_default();
                    let mon_string = meta
                        .map(|g| g.mon_string.clone())
                        .unwrap_or_default();

                    let (det_virtual, virtual_hint) =
                        detect_virtual_screen(&adapter_name, &format!("{} {}", rec.edid_name, mon_string));
                    let is_virtual = det_virtual || rec.is_indirect_virtual;
                    let virtual_hint = virtual_hint.or_else(|| {
                        if rec.is_indirect_virtual {
                            Some("软件虚拟显示器".into())
                        } else {
                            None
                        }
                    });

                    let short_num = rec.device_name.trim_start_matches(r"\\.\DISPLAY");
                    let friendly_name = if let Some(ref vh) = virtual_hint {
                        if !rec.edid_name.is_empty() {
                            format!("{} · {vh}", rec.edid_name)
                        } else {
                            vh.clone()
                        }
                    } else if !rec.edid_name.is_empty() {
                        rec.edid_name.clone()
                    } else if !mon_string.is_empty()
                        && !mon_string.contains("Generic PnP")
                        && !mon_string.contains("通用即插即用")
                    {
                        mon_string.clone()
                    } else if !short_num.is_empty() {
                        format!("显示器 {short_num}")
                    } else {
                        "外接显示器".into()
                    };

                    let is_primary = rec.active
                        && (meta.map(|g| g.attached && g.is_primary).unwrap_or(false)
                            || (rec.pos_x == 0 && rec.pos_y == 0));

                    let (width, height, refresh_hz, pos_x, pos_y) = if rec.active {
                        if rec.width > 0 && rec.height > 0 {
                            (rec.width, rec.height, rec.refresh_hz, rec.pos_x, rec.pos_y)
                        } else {
                            let dev_wide = to_wide(&rec.device_name);
                            let mut cur_dm = DEVMODEW {
                                dmSize: size_of::<DEVMODEW>() as u16,
                                ..Default::default()
                            };
                            if unsafe {
                                EnumDisplaySettingsW(PCWSTR(dev_wide.as_ptr()), ENUM_CURRENT_SETTINGS, &mut cur_dm)
                            }
                            .as_bool()
                            {
                                let pos = unsafe { cur_dm.Anonymous1.Anonymous2.dmPosition };
                                (
                                    cur_dm.dmPelsWidth,
                                    cur_dm.dmPelsHeight,
                                    cur_dm.dmDisplayFrequency,
                                    pos.x,
                                    pos.y,
                                )
                            } else {
                                (rec.preferred_width, rec.preferred_height, rec.refresh_hz, rec.pos_x, rec.pos_y)
                            }
                        }
                    } else {
                        (rec.preferred_width, rec.preferred_height, 0, 0, 0)
                    };

                    let available_modes = if include_modes_and_ddc && rec.active && !rec.device_name.is_empty() {
                        modes_cache
                            .entry(gdi_key.clone())
                            .or_insert_with(|| enum_available_modes(&rec.device_name))
                            .clone()
                    } else {
                        vec![]
                    };

                    let ddc = if !include_modes_and_ddc || !rec.active || is_virtual || !ddc_claimed.insert(gdi_key.clone()) {
                        DdcVals {
                            supported: false,
                            brightness: None,
                            b_min: 0,
                            b_max: 100,
                            contrast: None,
                            c_min: 0,
                            c_max: 100,
                        }
                    } else if let Some(v) = ddc_map.get(&gdi_key) {
                        DdcVals {
                            supported: v.supported,
                            brightness: v.brightness,
                            b_min: v.b_min,
                            b_max: v.b_max,
                            contrast: v.contrast,
                            c_min: v.c_min,
                            c_max: v.c_max,
                        }
                    } else {
                        DdcVals {
                            supported: false,
                            brightness: None,
                            b_min: 0,
                            b_max: 100,
                            contrast: None,
                            c_min: 0,
                            c_max: 100,
                        }
                    };

                    out.push(MonitorInfo {
                        monitor_key: rec.monitor_key,
                        display_number: 0,
                        device_name: rec.device_name,
                        friendly_name,
                        edid_name: rec.edid_name,
                        output_tech: rec.output_tech,
                        monitor_device_path: rec.monitor_device_path,
                        adapter_device_path: rec.adapter_device_path,
                        target_id: rec.target_id,
                        source_id: rec.source_id,
                        adapter_name,
                        is_virtual,
                        virtual_hint,
                        is_primary,
                        attached: rec.active,
                        width,
                        height,
                        refresh_hz,
                        refresh_num: rec.refresh_num,
                        refresh_den: rec.refresh_den,
                        rotation: rec.rotation,
                        scaling: rec.scaling,
                        scan_line_ordering: rec.scan_line_ordering,
                        preferred_width: rec.preferred_width,
                        preferred_height: rec.preferred_height,
                        clone_group: rec.clone_group,
                        target_signal: rec.target_signal,
                        pos_x,
                        pos_y,
                        available_modes,
                        ddc_supported: ddc.supported,
                        brightness: ddc.brightness,
                        brightness_min: ddc.b_min,
                        brightness_max: ddc.b_max,
                        contrast: ddc.contrast,
                        contrast_min: ddc.c_min,
                        contrast_max: ddc.c_max,
                    });
                }

                // Ensure at most one primary monitor is flagged even on duplicate clone setups.
                if let Some(first_pri) = out.iter().position(|m| m.attached && m.is_primary) {
                    for (i, m) in out.iter_mut().enumerate() {
                        m.is_primary = i == first_pri;
                    }
                } else if let Some(first_act) = out.iter().position(|m| m.attached) {
                    out[first_act].is_primary = true;
                }

                finalize_monitor_order_and_numbers(&mut out);
                return out;
            }
        }

        // Legacy GDI fallback if CCD query is unavailable.
        let mut out = Vec::new();
        let mut idx = 0u32;
        loop {
            let mut dd = DISPLAY_DEVICEW {
                cb: size_of::<DISPLAY_DEVICEW>() as u32,
                ..Default::default()
            };
            if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), idx, &mut dd, 0) }.as_bool() {
                break;
            }
            idx += 1;
            let attached = (dd.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP) != 0;
            if !attached {
                continue;
            }
            let dev_name = utf16_z(&dd.DeviceName);
            let adapter_name = utf16_z(&dd.DeviceString);
            let is_primary = (dd.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE) != 0;

            let dev_wide = to_wide(&dev_name);
            let mut mon_dd = DISPLAY_DEVICEW {
                cb: size_of::<DISPLAY_DEVICEW>() as u32,
                ..Default::default()
            };
            let mon_name = if unsafe {
                EnumDisplayDevicesW(PCWSTR(dev_wide.as_ptr()), 0, &mut mon_dd, 0)
            }
            .as_bool()
            {
                utf16_z(&mon_dd.DeviceString)
            } else {
                String::new()
            };

            let (is_virtual, virtual_hint) = detect_virtual_screen(&adapter_name, &mon_name);
            let short_num = dev_name.trim_start_matches(r"\\.\DISPLAY");
            let friendly_name = if let Some(ref vh) = virtual_hint {
                format!("屏幕 {short_num} · {vh}")
            } else if !mon_name.is_empty() && !mon_name.contains("Generic PnP") && !mon_name.contains("通用即插即用") {
                mon_name.clone()
            } else {
                format!("屏幕 {short_num}（{adapter_name}）")
            };

            let mut cur_dm = DEVMODEW {
                dmSize: size_of::<DEVMODEW>() as u16,
                ..Default::default()
            };
            let (width, height, refresh_hz, pos_x, pos_y) = if unsafe {
                EnumDisplaySettingsW(PCWSTR(dev_wide.as_ptr()), ENUM_CURRENT_SETTINGS, &mut cur_dm)
            }
            .as_bool()
            {
                let pos = unsafe { cur_dm.Anonymous1.Anonymous2.dmPosition };
                (
                    cur_dm.dmPelsWidth,
                    cur_dm.dmPelsHeight,
                    cur_dm.dmDisplayFrequency,
                    pos.x,
                    pos.y,
                )
            } else {
                (0, 0, 0, 0, 0)
            };

            let available_modes = enum_available_modes(&dev_name);

            let ddc = if is_virtual {
                DdcVals {
                    supported: false,
                    brightness: None,
                    b_min: 0,
                    b_max: 100,
                    contrast: None,
                    c_min: 0,
                    c_max: 100,
                }
            } else if let Some(&hm) = hmap.get(&dev_name) {
                read_ddc(hm)
            } else {
                DdcVals {
                    supported: false,
                    brightness: None,
                    b_min: 0,
                    b_max: 100,
                    contrast: None,
                    c_min: 0,
                    c_max: 100,
                }
            };

            let key = display_ccd::compute_monitor_key("", "", 0, &dev_name);
            out.push(MonitorInfo {
                monitor_key: key,
                display_number: 0,
                device_name: dev_name,
                friendly_name,
                edid_name: String::new(),
                output_tech: String::new(),
                monitor_device_path: String::new(),
                adapter_device_path: String::new(),
                target_id: 0,
                source_id: 0,
                adapter_name,
                is_virtual,
                virtual_hint,
                is_primary,
                attached,
                width,
                height,
                refresh_hz,
                refresh_num: refresh_hz,
                refresh_den: 1,
                rotation: 0,
                scaling: 128,
                scan_line_ordering: 0,
                preferred_width: width,
                preferred_height: height,
                clone_group: None,
                target_signal: None,
                pos_x,
                pos_y,
                available_modes,
                ddc_supported: ddc.supported,
                brightness: ddc.brightness,
                brightness_min: ddc.b_min,
                brightness_max: ddc.b_max,
                contrast: ddc.contrast,
                contrast_min: ddc.c_min,
                contrast_max: ddc.c_max,
            });
        }
        finalize_monitor_order_and_numbers(&mut out);
        out
    }

    pub fn apply_monitor_mode(
        device_name: &str,
        width: u32,
        height: u32,
        refresh_hz: u32,
        set_primary: bool,
        persist: bool,
    ) -> AppResult<()> {
        super::validate_monitor_mode_args(device_name, width, height, refresh_hz, set_primary)?;

        let dev_wide = to_wide(device_name);
        let mut dm = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        if !unsafe { EnumDisplaySettingsW(PCWSTR(dev_wide.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm) }
            .as_bool()
        {
            return Err(AppError::NotFound(format!("未找到活跃显示器 {device_name}")));
        }

        if set_primary {
            let cur_pos = unsafe { dm.Anonymous1.Anonymous2.dmPosition };
            let dx = -cur_pos.x;
            let dy = -cur_pos.y;
            if dx != 0 || dy != 0 {
                // Prefer atomic CCD layout switch so multi-monitor primary changes are validated
                // via SDC_VALIDATE and applied WITHOUT SDC_SAVE_TO_DATABASE until confirmed.
                let live_mons = list_monitors_fast();
                let mut entries: Vec<DisplayPresetEntry> = live_mons
                    .iter()
                    .map(display_ccd::monitor_to_preset_entry)
                    .collect();
                if let Some(target_idx) = entries
                    .iter()
                    .position(|e| e.enabled && e.device_name.eq_ignore_ascii_case(device_name))
                {
                    for e in &mut entries {
                        e.is_primary = false;
                    }
                    let target_entry = &mut entries[target_idx];
                    target_entry.is_primary = true;
                    if width >= 640 && height >= 480 {
                        if target_entry.width != width || target_entry.height != height {
                            target_entry.target_signal = None;
                        }
                        target_entry.width = width;
                        target_entry.height = height;
                    }
                    if refresh_hz >= 23 {
                        if target_entry.refresh_hz != refresh_hz {
                            target_entry.target_signal = None;
                        }
                        target_entry.refresh_hz = refresh_hz;
                        target_entry.refresh_num = refresh_hz;
                        target_entry.refresh_den = 1;
                    }
                    display_ccd::normalize_primary_origin(&mut entries);
                    if display_ccd::apply_ccd_layout_with_persist(&entries, persist).is_ok() {
                        return Ok(());
                    }
                }

                // Legacy GDI fallback if CCD is unavailable: pre-validate with CDS_TEST, check
                // every per-monitor staging result, and revert staged registry entries on failure.
                let mut staged_originals: Vec<(Vec<u16>, DEVMODEW, bool)> = Vec::new();
                let mut staged_plans: Vec<(Vec<u16>, DEVMODEW, windows::Win32::Graphics::Gdi::CDS_TYPE)> =
                    Vec::new();
                let mut shifted_devs: HashSet<String> = HashSet::new();
                for m in live_mons.into_iter().filter(|m| m.attached) {
                    if !shifted_devs.insert(m.device_name.to_ascii_lowercase()) {
                        continue;
                    }
                    let mw = to_wide(&m.device_name);
                    let mut orig_dm = DEVMODEW {
                        dmSize: size_of::<DEVMODEW>() as u16,
                        ..Default::default()
                    };
                    if !unsafe {
                        EnumDisplaySettingsW(PCWSTR(mw.as_ptr()), ENUM_CURRENT_SETTINGS, &mut orig_dm)
                    }
                    .as_bool()
                    {
                        continue;
                    }
                    let mut mdm = orig_dm;
                    mdm.dmFields = DM_POSITION;
                    mdm.Anonymous1.Anonymous2.dmPosition.x = m.pos_x + dx;
                    mdm.Anonymous1.Anonymous2.dmPosition.y = m.pos_y + dy;
                    let mut flags = CDS_UPDATEREGISTRY | CDS_NORESET;
                    if m.device_name.eq_ignore_ascii_case(device_name) {
                        flags |= CDS_SET_PRIMARY;
                        if width >= 640 && height >= 480 {
                            mdm.dmPelsWidth = width;
                            mdm.dmPelsHeight = height;
                            mdm.dmFields |= DM_PELSWIDTH | DM_PELSHEIGHT;
                        }
                        if refresh_hz >= 23 {
                            mdm.dmDisplayFrequency = refresh_hz;
                            mdm.dmFields |= DM_DISPLAYFREQUENCY;
                        }
                        let test_r = unsafe {
                            ChangeDisplaySettingsExW(PCWSTR(mw.as_ptr()), Some(&mdm), None, CDS_TEST, None)
                        };
                        if test_r != DISP_CHANGE_SUCCESSFUL {
                            return Err(AppError::System(format!(
                                "显示模式校验失败 (code={})，显示器不支持 {width}×{height}@{refresh_hz}Hz",
                                test_r.0
                            )));
                        }
                    }
                    staged_originals.push((mw.clone(), orig_dm, m.is_primary));
                    staged_plans.push((mw, mdm, flags));
                }

                let mut applied_count = 0usize;
                for (mw, mdm, flags) in &staged_plans {
                    let sr = unsafe {
                        ChangeDisplaySettingsExW(PCWSTR(mw.as_ptr()), Some(mdm), None, *flags, None)
                    };
                    if sr != DISP_CHANGE_SUCCESSFUL {
                        // Roll back already-staged registry updates so registry is never left dirty.
                        for (rmw, rorig, was_primary) in staged_originals.iter().take(applied_count) {
                            let mut rflags = CDS_UPDATEREGISTRY | CDS_NORESET;
                            if *was_primary {
                                rflags |= CDS_SET_PRIMARY;
                            }
                            let _ = unsafe {
                                ChangeDisplaySettingsExW(
                                    PCWSTR(rmw.as_ptr()),
                                    Some(rorig),
                                    None,
                                    rflags,
                                    None,
                                )
                            };
                        }
                        return Err(AppError::System(format!(
                            "写入显示器主屏布局失败 (code={})，已回退暂存配置",
                            sr.0
                        )));
                    }
                    applied_count += 1;
                }
                let r = unsafe {
                    ChangeDisplaySettingsExW(PCWSTR::null(), None, None, Default::default(), None)
                };
                if r != DISP_CHANGE_SUCCESSFUL {
                    for (rmw, rorig, was_primary) in &staged_originals {
                        let mut rflags = CDS_UPDATEREGISTRY | CDS_NORESET;
                        if *was_primary {
                            rflags |= CDS_SET_PRIMARY;
                        }
                        let _ = unsafe {
                            ChangeDisplaySettingsExW(
                                PCWSTR(rmw.as_ptr()),
                                Some(rorig),
                                None,
                                rflags,
                                None,
                            )
                        };
                    }
                    let _ = unsafe {
                        ChangeDisplaySettingsExW(PCWSTR::null(), None, None, Default::default(), None)
                    };
                    return Err(AppError::System(format!("切换主屏布局失败 (code={})", r.0)));
                }
                return Ok(());
            }
        }

        dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
        dm.dmPelsWidth = width;
        dm.dmPelsHeight = height;
        dm.dmDisplayFrequency = refresh_hz;
        let test_res = unsafe {
            ChangeDisplaySettingsExW(PCWSTR(dev_wide.as_ptr()), Some(&dm), None, CDS_TEST, None)
        };
        if test_res != DISP_CHANGE_SUCCESSFUL {
            return Err(AppError::System(format!(
                "显示模式预检未通过 (code={})，请确认显示器支持 {width}×{height}@{refresh_hz}Hz",
                test_res.0
            )));
        }
        let flags = if persist {
            CDS_UPDATEREGISTRY | CDS_RESET
        } else {
            CDS_RESET
        };
        let res = unsafe {
            ChangeDisplaySettingsExW(PCWSTR(dev_wide.as_ptr()), Some(&dm), None, flags, None)
        };
        if res != DISP_CHANGE_SUCCESSFUL {
            return Err(AppError::System(format!(
                "设置分辨率/刷新率失败 (code={})，请确认显示器支持 {width}×{height}@{refresh_hz}Hz",
                res.0
            )));
        }
        Ok(())
    }

    pub fn apply_preset_entries_with_persist(
        entries: &[DisplayPresetEntry],
        persist: bool,
    ) -> AppResult<display_ccd::ApplyLayoutOutcome> {
        if entries.is_empty() {
            return Err(AppError::InvalidInput("预设中没有显示器条目".into()));
        }
        match display_ccd::apply_ccd_layout_with_persist(entries, persist) {
            Ok(outcome) => Ok(outcome),
            Err(ccd_err) => {
                // If this is a legacy v1 preset without hardware paths AND no monitor is being disabled,
                // keep the GDI fallback path as a last resort.
                let is_legacy = entries
                    .iter()
                    .all(|e| e.monitor_device_path.is_empty() && e.adapter_device_path.is_empty() && e.enabled);
                if !is_legacy {
                    return Err(ccd_err);
                }
                let mut staged_originals: Vec<(Vec<u16>, DEVMODEW, bool)> = Vec::new();
                let mut staged_plans: Vec<(Vec<u16>, DEVMODEW, windows::Win32::Graphics::Gdi::CDS_TYPE)> =
                    Vec::new();
                for e in entries {
                    let mw = to_wide(&e.device_name);
                    let mut orig_dm = DEVMODEW {
                        dmSize: size_of::<DEVMODEW>() as u16,
                        ..Default::default()
                    };
                    if !unsafe { EnumDisplaySettingsW(PCWSTR(mw.as_ptr()), ENUM_CURRENT_SETTINGS, &mut orig_dm) }
                        .as_bool()
                    {
                        continue;
                    }
                    let orig_pos = unsafe { orig_dm.Anonymous1.Anonymous2.dmPosition };
                    let mut dm = orig_dm;
                    dm.dmPelsWidth = e.width;
                    dm.dmPelsHeight = e.height;
                    dm.dmDisplayFrequency = e.refresh_hz;
                    dm.Anonymous1.Anonymous2.dmPosition.x = e.pos_x;
                    dm.Anonymous1.Anonymous2.dmPosition.y = e.pos_y;
                    dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY | DM_POSITION;
                    let tr = unsafe {
                        ChangeDisplaySettingsExW(PCWSTR(mw.as_ptr()), Some(&dm), None, CDS_TEST, None)
                    };
                    if tr != DISP_CHANGE_SUCCESSFUL {
                        return Err(ccd_err);
                    }
                    let mut flags = CDS_UPDATEREGISTRY | CDS_NORESET;
                    if e.is_primary {
                        flags |= CDS_SET_PRIMARY;
                    }
                    staged_originals.push((mw.clone(), orig_dm, orig_pos.x == 0 && orig_pos.y == 0));
                    staged_plans.push((mw, dm, flags));
                }
                if staged_plans.is_empty() {
                    return Err(ccd_err);
                }
                if staged_plans.len() == 1 && !persist {
                    let (mw, dm, _) = &staged_plans[0];
                    let r = unsafe {
                        ChangeDisplaySettingsExW(PCWSTR(mw.as_ptr()), Some(dm), None, CDS_RESET, None)
                    };
                    if r != DISP_CHANGE_SUCCESSFUL {
                        return Err(ccd_err);
                    }
                    return Ok(display_ccd::ApplyLayoutOutcome {
                        active_count: 1,
                        skipped_names: vec![],
                        used_fallback_timing: true,
                    });
                }
                let mut applied = 0usize;
                for (mw, dm, flags) in &staged_plans {
                    let sr = unsafe {
                        ChangeDisplaySettingsExW(PCWSTR(mw.as_ptr()), Some(dm), None, *flags, None)
                    };
                    if sr != DISP_CHANGE_SUCCESSFUL {
                        for (rmw, rorig, was_pri) in staged_originals.iter().take(applied) {
                            let mut rflags = CDS_UPDATEREGISTRY | CDS_NORESET;
                            if *was_pri {
                                rflags |= CDS_SET_PRIMARY;
                            }
                            let _ = unsafe {
                                ChangeDisplaySettingsExW(PCWSTR(rmw.as_ptr()), Some(rorig), None, rflags, None)
                            };
                        }
                        return Err(ccd_err);
                    }
                    applied += 1;
                }
                let r = unsafe {
                    ChangeDisplaySettingsExW(PCWSTR::null(), None, None, Default::default(), None)
                };
                if r != DISP_CHANGE_SUCCESSFUL {
                    for (rmw, rorig, was_pri) in &staged_originals {
                        let mut rflags = CDS_UPDATEREGISTRY | CDS_NORESET;
                        if *was_pri {
                            rflags |= CDS_SET_PRIMARY;
                        }
                        let _ = unsafe {
                            ChangeDisplaySettingsExW(PCWSTR(rmw.as_ptr()), Some(rorig), None, rflags, None)
                        };
                    }
                    let _ = unsafe {
                        ChangeDisplaySettingsExW(PCWSTR::null(), None, None, Default::default(), None)
                    };
                    return Err(ccd_err);
                }
                Ok(display_ccd::ApplyLayoutOutcome {
                    active_count: applied,
                    skipped_names: vec![],
                    used_fallback_timing: true,
                })
            }
        }
    }
}

#[cfg(windows)]
mod win_audio {
    use std::ffi::c_void;

    use windows::core::{GUID, HRESULT, Interface, PCWSTR};
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        eCapture, eCommunications, eConsole, eMultimedia, eRender, EDataFlow, ERole,
        IAudioSessionControl2, IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator,
        ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED, STGM_READ,
    };
    use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

    use super::*;
    use crate::core::win_util::to_wide;

    // PKEY_Device_FriendlyName = {a45c254e-df1c-4efd-8020-67d146a850e0}, 14
    const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
        pid: 14,
    };

    // Standard Windows PolicyConfigClient COM class for switching default audio endpoint.
    const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    const IID_IPOLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

    #[repr(C)]
    struct IPolicyConfigVtbl {
        query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        _pad: [*const c_void; 10], // GetMixFormat..SetEndpointVisibility (10 methods)
        set_default_endpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT,
    }

    struct ComGuard(bool);
    impl ComGuard {
        fn init() -> Self {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if hr.is_ok() {
                Self(true)
            } else if hr == RPC_E_CHANGED_MODE {
                Self(false)
            } else {
                Self(false)
            }
        }
    }
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    fn device_id(dev: &IMMDevice) -> String {
        unsafe {
            match dev.GetId() {
                Ok(pw) => {
                    let s = pw.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(pw.0.cast()));
                    s
                }
                Err(_) => String::new(),
            }
        }
    }

    fn device_friendly_name(dev: &IMMDevice) -> String {
        unsafe {
            let Ok(store) = dev.OpenPropertyStore(STGM_READ) else {
                return "音频设备".into();
            };
            let Ok(mut pv) = store.GetValue(&PKEY_DEVICE_FRIENDLY_NAME) else {
                return "音频设备".into();
            };
            let text = pv.to_string();
            let _ = PropVariantClear(&mut pv);
            if text.trim().is_empty() {
                "音频设备".into()
            } else {
                text
            }
        }
    }

    fn enum_flow(en: &IMMDeviceEnumerator, flow: EDataFlow) -> Vec<AudioDeviceInfo> {
        let default_id = unsafe { en.GetDefaultAudioEndpoint(flow, eConsole) }
            .ok()
            .map(|d| device_id(&d))
            .unwrap_or_default();
        let Ok(coll) = (unsafe { en.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) }) else {
            return vec![];
        };
        let count = unsafe { coll.GetCount() }.unwrap_or(0);
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count {
            let Ok(dev) = (unsafe { coll.Item(i) }) else {
                continue;
            };
            let id = device_id(&dev);
            let name = device_friendly_name(&dev);
            let (volume_pct, muted) = unsafe {
                match dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    Ok(vol) => {
                        let s = vol.GetMasterVolumeLevelScalar().unwrap_or(0.5);
                        let m = vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                        ((s * 100.0).round().clamp(0.0, 100.0) as u32, m)
                    }
                    Err(_) => (100, false),
                }
            };
            out.push(AudioDeviceInfo {
                is_default: !default_id.is_empty() && id == default_id,
                id,
                name,
                volume_pct,
                muted,
            });
        }
        out.sort_by(|a, b| b.is_default.cmp(&a.is_default).then(a.name.cmp(&b.name)));
        out
    }

    pub(super) fn pid_process_name(pid: u32) -> String {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
            PROCESS_QUERY_LIMITED_INFORMATION,
        };
        if pid == 0 {
            return "系统声音".into();
        }
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return format!("应用 (PID {pid})");
            };
            let mut buf = vec![0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                h,
                PROCESS_NAME_FORMAT(0),
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(h);
            if ok && len > 0 {
                let full = String::from_utf16_lossy(&buf[..len as usize]);
                std::path::Path::new(&full)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&full)
                    .to_string()
            } else {
                format!("应用 (PID {pid})")
            }
        }
    }

    const HRESULT_E_INVALIDARG: i32 = -2147024809; // 0x80070057 (PROCESS_NO_AUDIO)

    const IID_AUDIO_POLICY_21H2: windows::core::GUID =
        windows::core::GUID::from_u128(0xab3d4648_e242_459f_b02f_541c70306324);
    const IID_AUDIO_POLICY_DOWNLEVEL: windows::core::GUID =
        windows::core::GUID::from_u128(0x2a59116d_6c4f_45e0_a74f_707e3fef9258);

    type FnWinCreateString = unsafe extern "system" fn(*const u16, u32, *mut *mut c_void) -> i32;
    type FnWinDeleteString = unsafe extern "system" fn(*mut c_void) -> i32;
    type FnWinGetRawBuf = unsafe extern "system" fn(*mut c_void, *mut u32) -> *const u16;
    type FnRoGetFactory =
        unsafe extern "system" fn(*mut c_void, *const windows::core::GUID, *mut *mut c_void) -> i32;

    struct CombaseApi {
        create_str: FnWinCreateString,
        delete_str: FnWinDeleteString,
        get_raw: FnWinGetRawBuf,
        ro_get_factory: FnRoGetFactory,
    }

    fn combase_api() -> Option<&'static CombaseApi> {
        use std::sync::OnceLock;
        use windows::core::PCSTR;
        use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        static CACHE: OnceLock<Option<CombaseApi>> = OnceLock::new();
        CACHE
            .get_or_init(|| unsafe {
                let dll = to_wide("combase.dll");
                let hmod = LoadLibraryW(PCWSTR(dll.as_ptr())).ok()?;
                let p_create = GetProcAddress(hmod, PCSTR(b"WindowsCreateString\0".as_ptr()))?;
                let p_delete = GetProcAddress(hmod, PCSTR(b"WindowsDeleteString\0".as_ptr()))?;
                let p_raw = GetProcAddress(hmod, PCSTR(b"WindowsGetStringRawBuffer\0".as_ptr()))?;
                let p_ro = GetProcAddress(hmod, PCSTR(b"RoGetActivationFactory\0".as_ptr()))?;
                Some(CombaseApi {
                    create_str: std::mem::transmute::<unsafe extern "system" fn() -> isize, FnWinCreateString>(p_create),
                    delete_str: std::mem::transmute::<unsafe extern "system" fn() -> isize, FnWinDeleteString>(p_delete),
                    get_raw: std::mem::transmute::<unsafe extern "system" fn() -> isize, FnWinGetRawBuf>(p_raw),
                    ro_get_factory: std::mem::transmute::<unsafe extern "system" fn() -> isize, FnRoGetFactory>(p_ro),
                })
            })
            .as_ref()
    }

    struct RawHString(*mut c_void);
    impl RawHString {
        fn from_str(s: &str) -> Option<Self> {
            if s.is_empty() {
                return Some(Self(std::ptr::null_mut()));
            }
            let api = combase_api()?;
            let wide: Vec<u16> = s.encode_utf16().collect();
            let mut h: *mut c_void = std::ptr::null_mut();
            let hr = unsafe { (api.create_str)(wide.as_ptr(), wide.len() as u32, &mut h) };
            if hr >= 0 {
                Some(Self(h))
            } else {
                None
            }
        }
        fn read_to_string(h: *mut c_void) -> String {
            if h.is_null() {
                return String::new();
            }
            let Some(api) = combase_api() else {
                return String::new();
            };
            let mut len: u32 = 0;
            let ptr = unsafe { (api.get_raw)(h, &mut len) };
            if ptr.is_null() || len == 0 {
                return String::new();
            }
            let slice = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
            String::from_utf16_lossy(slice)
        }
    }
    impl Drop for RawHString {
        fn drop(&mut self) {
            if !self.0.is_null() {
                if let Some(api) = combase_api() {
                    unsafe {
                        let _ = (api.delete_str)(self.0);
                    }
                }
            }
        }
    }

    struct AudioPolicyHandle(*mut c_void);
    impl AudioPolicyHandle {
        fn open() -> Option<Self> {
            let api = combase_api()?;
            let class_h = RawHString::from_str("Windows.Media.Internal.AudioPolicyConfig")?;
            for iid in [&IID_AUDIO_POLICY_21H2, &IID_AUDIO_POLICY_DOWNLEVEL] {
                let mut ptr: *mut c_void = std::ptr::null_mut();
                let hr = unsafe { (api.ro_get_factory)(class_h.0, iid, &mut ptr) };
                if hr >= 0 && !ptr.is_null() {
                    return Some(Self(ptr));
                }
            }
            None
        }

        fn vtbl(&self) -> *const *const c_void {
            unsafe { *(self.0 as *const *const *const c_void) }
        }

        fn get_persisted_render(&self, pid: u32) -> Option<String> {
            if pid == 0 {
                return None;
            }
            let api = combase_api()?;
            type GetFn = unsafe extern "system" fn(
                *mut c_void,
                u32,
                i32,
                i32,
                *mut *mut c_void,
            ) -> i32;
            let fn_ptr: GetFn = unsafe { std::mem::transmute(*self.vtbl().add(26)) };
            // eRender = 0; check eMultimedia (1) -> eConsole (0) -> eCommunications (2).
            for role in [1i32, 0, 2] {
                let mut out_h: *mut c_void = std::ptr::null_mut();
                let hr = unsafe { fn_ptr(self.0, pid, 0, role, &mut out_h) };
                if hr >= 0 && !out_h.is_null() {
                    let raw = RawHString::read_to_string(out_h);
                    unsafe {
                        let _ = (api.delete_str)(out_h);
                    }
                    if let Some(id) = super::unpack_audio_endpoint_id(&raw) {
                        return Some(id);
                    }
                } else if !out_h.is_null() {
                    unsafe {
                        let _ = (api.delete_str)(out_h);
                    }
                }
            }
            None
        }

        fn set_persisted_render(&self, pid: u32, mm_device_id: Option<&str>) -> AppResult<()> {
            if pid == 0 {
                return Err(AppError::InvalidInput("无效的应用 PID".into()));
            }
            type SetFn =
                unsafe extern "system" fn(*mut c_void, u32, i32, i32, *mut c_void) -> i32;
            let fn_ptr: SetFn = unsafe { std::mem::transmute(*self.vtbl().add(25)) };
            let packed = mm_device_id
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|id| super::pack_audio_endpoint_id(id, false));
            let hs = match packed.as_deref() {
                Some(s) => RawHString::from_str(s)
                    .ok_or_else(|| AppError::System("创建 WinRT 设备 ID 字符串失败".into()))?,
                None => RawHString(std::ptr::null_mut()),
            };
            let hr_m = unsafe { fn_ptr(self.0, pid, 0, 1, hs.0) }; // eMultimedia
            let hr_c = unsafe { fn_ptr(self.0, pid, 0, 0, hs.0) }; // eConsole
            let hr_comm = unsafe { fn_ptr(self.0, pid, 0, 2, hs.0) }; // eCommunications
            if hr_m >= 0 && hr_c >= 0 && (hr_comm >= 0 || hr_comm == HRESULT_E_INVALIDARG) {
                Ok(())
            } else if hr_m == HRESULT_E_INVALIDARG && hr_c == HRESULT_E_INVALIDARG {
                Err(AppError::NotFound(
                    "该进程当前无活跃音频会话（或已退出），请先让它播放声音并点刷新后再切换".into(),
                ))
            } else {
                Err(AppError::System(format!(
                    "设置单应用输出设备未完全成功 (eMultimedia=0x{:08X}, eConsole=0x{:08X}, eCommunications=0x{:08X})",
                    hr_m as u32, hr_c as u32, hr_comm as u32
                )))
            }
        }

        fn clear_all_persisted(&self) -> AppResult<()> {
            type ClearFn = unsafe extern "system" fn(*mut c_void) -> i32;
            let fn_ptr: ClearFn = unsafe { std::mem::transmute(*self.vtbl().add(27)) };
            let hr = unsafe { fn_ptr(self.0) };
            if hr >= 0 {
                Ok(())
            } else {
                Err(AppError::System(format!(
                    "重置全部应用音频路由失败 (hr=0x{:08X})",
                    hr as u32
                )))
            }
        }
    }
    impl Drop for AudioPolicyHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                type RelFn = unsafe extern "system" fn(*mut c_void) -> u32;
                let rel: RelFn = unsafe { std::mem::transmute(*self.vtbl().add(2)) };
                unsafe {
                    let _ = rel(self.0);
                }
            }
        }
    }

    pub fn set_app_route(pid: u32, target_device_id: Option<&str>) -> AppResult<()> {
        let _com = ComGuard::init();
        let apc = AudioPolicyHandle::open().ok_or_else(|| {
            AppError::System(
                "当前 Windows 版本暂不支持内部 AudioPolicyConfig 接口，请在「系统 → 声音 → 音量合成器」中切换".into(),
            )
        })?;
        apc.set_persisted_render(pid, target_device_id)
    }

    pub fn get_app_route(pid: u32) -> Option<String> {
        let _com = ComGuard::init();
        let apc = AudioPolicyHandle::open()?;
        apc.get_persisted_render(pid)
    }

    pub fn clear_all_app_routes() -> AppResult<()> {
        let _com = ComGuard::init();
        let apc = AudioPolicyHandle::open().ok_or_else(|| {
            AppError::System("当前 Windows 版本暂不支持内部 AudioPolicyConfig 接口".into())
        })?;
        apc.clear_all_persisted()
    }

    fn enum_app_sessions(en: &IMMDeviceEnumerator) -> (Vec<AudioAppSession>, bool) {
        let apc = AudioPolicyHandle::open();
        let routing_ok = apc.is_some();
        let mut devices_to_scan: Vec<IMMDevice> = Vec::new();
        if let Ok(coll) = unsafe { en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) } {
            let dc = unsafe { coll.GetCount() }.unwrap_or(0);
            for i in 0..dc {
                if let Ok(d) = unsafe { coll.Item(i) } {
                    devices_to_scan.push(d);
                }
            }
        }
        if devices_to_scan.is_empty() {
            if let Ok(def) = unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole) } {
                devices_to_scan.push(def);
            }
        }
        let default_id = unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole) }
            .ok()
            .map(|d| device_id(&d))
            .unwrap_or_default();

        let mut by_key: HashMap<String, AudioAppSession> = HashMap::new();
        for dev in devices_to_scan {
            let dev_id = device_id(&dev);
            let dev_name = device_friendly_name(&dev);
            let is_def_dev = !default_id.is_empty() && dev_id == default_id;
            let Ok(mgr) = (unsafe { dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) }) else {
                continue;
            };
            let Ok(sess_enum) = (unsafe { mgr.GetSessionEnumerator() }) else {
                continue;
            };
            let count = unsafe { sess_enum.GetCount() }.unwrap_or(0);
            for i in 0..count {
                let Ok(ctrl) = (unsafe { sess_enum.GetSession(i) }) else {
                    continue;
                };
                let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                    continue;
                };
                let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>() else {
                    continue;
                };
                let is_sys = unsafe { ctrl2.IsSystemSoundsSession() }.is_ok();
                if is_sys && !is_def_dev && by_key.contains_key("sys") {
                    continue;
                }
                let pid = unsafe { ctrl2.GetProcessId() }.unwrap_or(0);
                let state_raw = unsafe { ctrl2.GetState() }.map(|s| s.0).unwrap_or(0);
                // 0 = Inactive, 1 = Active, 2 = Expired
                if !is_sys && state_raw == 2 {
                    continue;
                }
                let is_active = state_raw == 1;
                let key = if is_sys {
                    "sys".to_string()
                } else {
                    format!("pid:{pid}")
                };
                let routed_device_id = if is_sys {
                    None
                } else {
                    apc.as_ref().and_then(|a| a.get_persisted_render(pid))
                };

                if let Some(existing) = by_key.get(&key) {
                    let existing_matches_route = existing
                        .routed_device_id
                        .as_deref()
                        .is_some_and(|r| r.eq_ignore_ascii_case(&existing.device_id));
                    let cand_matches_route = routed_device_id
                        .as_deref()
                        .is_some_and(|r| r.eq_ignore_ascii_case(&dev_id));
                    let prefer_new = (is_active && !existing.is_active)
                        || (cand_matches_route && !existing_matches_route)
                        || (is_sys && is_def_dev);
                    if !prefer_new {
                        continue;
                    }
                }

                let proc_name = if is_sys {
                    "系统提示音".into()
                } else {
                    pid_process_name(pid)
                };
                let raw_disp = unsafe {
                    ctrl2.GetDisplayName().ok().map(|pw| {
                        let s = pw.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(pw.0.cast()));
                        s
                    })
                }
                .unwrap_or_default();
                let display_name = if is_sys {
                    "Windows 系统提示音".into()
                } else if !raw_disp.trim().is_empty() && !raw_disp.starts_with('@') {
                    raw_disp.trim().to_string()
                } else {
                    proc_name.clone()
                };
                let scalar = unsafe { vol.GetMasterVolume() }.unwrap_or(1.0);
                let muted = unsafe { vol.GetMute() }.map(|b| b.as_bool()).unwrap_or(false);
                by_key.insert(
                    key.clone(),
                    AudioAppSession {
                        pid,
                        session_key: key,
                        display_name,
                        process_name: proc_name,
                        volume_pct: (scalar * 100.0).round().clamp(0.0, 100.0) as u32,
                        muted,
                        is_system_sounds: is_sys,
                        device_id: dev_id.clone(),
                        device_name: dev_name.clone(),
                        routed_device_id,
                        is_active,
                    },
                );
            }
        }

        let mut out: Vec<AudioAppSession> = by_key.into_values().collect();
        out.sort_by(|a, b| {
            b.is_system_sounds
                .cmp(&a.is_system_sounds)
                .then(b.is_active.cmp(&a.is_active))
                .then(b.routed_device_id.is_some().cmp(&a.routed_device_id.is_some()))
                .then(a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
        });
        (out, routing_ok)
    }

    pub fn read_default_device_ids() -> (Option<String>, Option<String>) {
        let _com = ComGuard::init();
        let Ok(en) = (unsafe {
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        }) else {
            return (None, None);
        };
        let render = unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole) }
            .ok()
            .map(|d| device_id(&d))
            .filter(|s| !s.is_empty());
        let capture = unsafe { en.GetDefaultAudioEndpoint(eCapture, eConsole) }
            .ok()
            .map(|d| device_id(&d))
            .filter(|s| !s.is_empty());
        (render, capture)
    }

    pub fn get_default_device_for_id(target_id: &str) -> Option<String> {
        let _com = ComGuard::init();
        let en = unsafe {
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        }
        .ok()?;
        for flow in [eRender, eCapture] {
            let devs = enum_flow(&en, flow);
            if devs.iter().any(|d| d.id.eq_ignore_ascii_case(target_id)) {
                return devs.into_iter().find(|d| d.is_default).map(|d| d.id);
            }
        }
        None
    }

    pub fn read_audio() -> (
        Vec<AudioDeviceInfo>,
        Vec<AudioDeviceInfo>,
        Vec<AudioAppSession>,
        bool,
    ) {
        let _com = ComGuard::init();
        let Ok(en) = (unsafe { CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) }) else {
            return (vec![], vec![], vec![], false);
        };
        let (sessions, routing_ok) = enum_app_sessions(&en);
        (
            enum_flow(&en, eRender),
            enum_flow(&en, eCapture),
            sessions,
            routing_ok,
        )
    }

    pub fn set_default_device(id: &str) -> AppResult<()> {
        let _com = ComGuard::init();
        let mut raw: *mut c_void = std::ptr::null_mut();
        unsafe {
            let hr = windows::Win32::System::Com::CoCreateInstance(
                &CLSID_POLICY_CONFIG_CLIENT,
                None,
                CLSCTX_ALL,
            )
            .map(|unk: windows::core::IUnknown| {
                let r = unk.query(&IID_IPOLICY_CONFIG, &mut raw);
                drop(unk);
                r
            });
            match hr {
                Ok(qhr) if qhr.is_ok() && !raw.is_null() => {
                    let vtbl = &*(*(raw as *const *const IPolicyConfigVtbl));
                    let w = to_wide(id);
                    let r1 = (vtbl.set_default_endpoint)(raw, PCWSTR(w.as_ptr()), eConsole);
                    let _ = (vtbl.set_default_endpoint)(raw, PCWSTR(w.as_ptr()), eMultimedia);
                    let _ = (vtbl.set_default_endpoint)(raw, PCWSTR(w.as_ptr()), eCommunications);
                    let _ = (vtbl.release)(raw);
                    if r1.is_ok() {
                        Ok(())
                    } else {
                        Err(AppError::System(format!("切换默认音频设备失败: {r1:?}")))
                    }
                }
                _ => Err(AppError::System("系统音频策略接口初始化失败，请通过声音面板切换".into())),
            }
        }
    }

    pub fn set_device_volume(id: &str, volume_pct: Option<u32>, muted: Option<bool>) -> AppResult<()> {
        let _com = ComGuard::init();
        let en: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                .map_err(|e| AppError::System(format!("初始化 WASAPI 失败: {e}")))?;
        let w = to_wide(id);
        let dev = unsafe { en.GetDevice(PCWSTR(w.as_ptr())) }
            .map_err(|_| AppError::NotFound("未找到指定音频设备".into()))?;
        let vol = unsafe { dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) }
            .map_err(|e| AppError::System(format!("无法访问音量接口: {e}")))?;
        if let Some(pct) = volume_pct {
            let scalar = (pct.min(100) as f32) / 100.0;
            unsafe { vol.SetMasterVolumeLevelScalar(scalar, std::ptr::null()) }
                .map_err(|e| AppError::System(format!("设置音量失败: {e}")))?;
        }
        if let Some(m) = muted {
            unsafe { vol.SetMute(m, std::ptr::null()) }
                .map_err(|e| AppError::System(format!("设置静音失败: {e}")))?;
        }
        Ok(())
    }

    pub fn set_app_volume(session_key: &str, volume_pct: Option<u32>, muted: Option<bool>) -> AppResult<()> {
        let _com = ComGuard::init();
        let en: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                .map_err(|e| AppError::System(format!("初始化 WASAPI 失败: {e}")))?;
        let mut devices: Vec<IMMDevice> = Vec::new();
        if let Ok(coll) = unsafe { en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) } {
            let dc = unsafe { coll.GetCount() }.unwrap_or(0);
            for i in 0..dc {
                if let Ok(d) = unsafe { coll.Item(i) } {
                    devices.push(d);
                }
            }
        }
        if devices.is_empty() {
            if let Ok(def) = unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole) } {
                devices.push(def);
            }
        }
        let mut matched = false;
        for dev in devices {
            let Ok(mgr) = (unsafe { dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) }) else {
                continue;
            };
            let Ok(sess_enum) = (unsafe { mgr.GetSessionEnumerator() }) else {
                continue;
            };
            let count = unsafe { sess_enum.GetCount() }.unwrap_or(0);
            for i in 0..count {
                let Ok(ctrl) = (unsafe { sess_enum.GetSession(i) }) else {
                    continue;
                };
                let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                    continue;
                };
                let is_sys = unsafe { ctrl2.IsSystemSoundsSession() }.is_ok();
                let pid = unsafe { ctrl2.GetProcessId() }.unwrap_or(0);
                let key = if is_sys {
                    "sys".to_string()
                } else {
                    format!("pid:{pid}")
                };
                if key != session_key {
                    continue;
                }
                if let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>() {
                    if let Some(pct) = volume_pct {
                        let _ = unsafe {
                            vol.SetMasterVolume((pct.min(100) as f32) / 100.0, std::ptr::null())
                        };
                    }
                    if let Some(m) = muted {
                        let _ = unsafe { vol.SetMute(m, std::ptr::null()) };
                    }
                    matched = true;
                }
            }
        }
        if matched {
            Ok(())
        } else {
            Err(AppError::NotFound("该应用已退出或暂无活跃音频会话".into()))
        }
    }
}

/// Formats a WASAPI MMDevice ID (`{0.0.0.00000000}.{guid}`) into the WinRT SWD interface ID
/// required by `Windows.Media.Internal.AudioPolicyConfig`.
pub fn pack_audio_endpoint_id(mm_id: &str, is_capture: bool) -> String {
    let trimmed = mm_id.trim();
    if trimmed.starts_with(r"\\?\SWD#MMDEVAPI#") {
        return trimmed.to_string();
    }
    let suffix = if is_capture {
        "#{2eef81be-33fa-4800-9670-1cd474972c3f}"
    } else {
        "#{e6327cad-dcec-4949-ae8a-991e976a79d2}"
    };
    format!(r"\\?\SWD#MMDEVAPI#{trimmed}{suffix}")
}

/// Extracts a WASAPI MMDevice ID from a WinRT SWD audio endpoint interface ID.
pub fn unpack_audio_endpoint_id(raw: &str) -> Option<String> {
    let mut s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(rest) = s.strip_prefix(r"\\?\SWD#MMDEVAPI#") {
        s = rest;
    }
    if let Some(rest) = s
        .strip_suffix("#{e6327cad-dcec-4949-ae8a-991e976a79d2}")
        .or_else(|| s.strip_suffix("#{2eef81be-33fa-4800-9670-1cd474972c3f}"))
        .or_else(|| s.strip_suffix("#{E6327CAD-DCEC-4949-AE8A-991E976A79D2}"))
        .or_else(|| s.strip_suffix("#{2EEF81BE-33FA-4800-9670-1CD474972C3F}"))
    {
        s = rest;
    }
    let clean = s.trim();
    if clean.is_empty() {
        None
    } else {
        Some(clean.to_string())
    }
}

pub fn list_gpu_names() -> Vec<String> {
    #[cfg(windows)]
    {
        win_disp::list_gpu_names()
    }
    #[cfg(not(windows))]
    {
        vec![]
    }
}

pub fn identify_monitors(target_key: Option<&str>, duration_ms: u32) -> AppResult<usize> {
    #[cfg(windows)]
    let monitors = win_disp::list_monitors_fast();
    #[cfg(not(windows))]
    let monitors: Vec<MonitorInfo> = vec![];
    display_ccd::show_identify_overlays(&monitors, target_key, duration_ms)
}

pub fn get_display_audio_snapshot(store: &Store) -> AppResult<DisplayAudioSnapshot> {
    #[cfg(windows)]
    let (monitors, (audio_outputs, audio_inputs, app_sessions, app_routing_supported)) =
        std::thread::scope(|s| {
            let h_audio = s.spawn(win_audio::read_audio);
            let mons = win_disp::list_monitors();
            let audio = h_audio
                .join()
                .unwrap_or_else(|_| (vec![], vec![], vec![], false));
            (mons, audio)
        });
    #[cfg(not(windows))]
    let (monitors, (audio_outputs, audio_inputs, app_sessions, app_routing_supported)) =
        (vec![], (vec![], vec![], vec![], false));

    display_ccd::remember_active_modes(store, &monitors);

    let vcount = monitors.iter().filter(|m| m.attached && m.is_virtual).count();
    let off_count = monitors.iter().filter(|m| !m.attached).count();
    let hdr_hint = if vcount > 0 {
        format!("检测到 {vcount} 块活跃远程虚拟屏；HDR 开关由 Windows 图形子系统托管，可点下方快捷入口直达设置。")
    } else if off_count > 0 {
        format!("当前有 {off_count} 块已连接但关闭的屏幕，可随时在上方一键重新开启或通过布局存档切回。")
    } else {
        "HDR 开关由 Windows 显示设置直接托管（快捷键 Win+Alt+B 可一键切换 HDR）。".into()
    };

    Ok(DisplayAudioSnapshot {
        monitors,
        presets: load_presets(store),
        night_light_enabled: read_night_light_enabled(),
        hdr_hint,
        audio_outputs,
        audio_inputs,
        app_sessions,
        app_routing_supported,
    })
}

fn capture_current_entries(store: &Store) -> Vec<DisplayPresetEntry> {
    #[cfg(windows)]
    let list = win_disp::list_monitors_fast();
    #[cfg(not(windows))]
    let list: Vec<MonitorInfo> = vec![];
    let last_known = display_ccd::load_last_known_modes(store);
    let mut entries: Vec<DisplayPresetEntry> = list
        .iter()
        .map(|m| {
            let mut e = display_ccd::monitor_to_preset_entry(m);
            if !e.enabled {
                if let Some(prev) = last_known.get(&e.monitor_key.to_ascii_lowercase()) {
                    if prev.width >= 640 && prev.height >= 480 {
                        e.width = prev.width;
                        e.height = prev.height;
                        e.pos_x = prev.pos_x;
                        e.pos_y = prev.pos_y;
                        e.refresh_hz = prev.refresh_hz;
                        e.rotation = prev.rotation;
                    }
                }
            }
            e
        })
        .collect();
    display_ccd::assign_preset_numbers(&mut entries);
    entries
}

fn validate_monitor_mode_args(
    device_name: &str,
    width: u32,
    height: u32,
    refresh_hz: u32,
    set_primary: bool,
) -> AppResult<()> {
    if device_name.trim().is_empty() {
        return Err(AppError::InvalidInput("缺少有效的显示器设备名".into()));
    }
    if !set_primary || width > 0 || height > 0 {
        if !(640..=16384).contains(&width) || !(480..=16384).contains(&height) {
            return Err(AppError::InvalidInput(format!(
                "分辨率 {width}×{height} 超出合法范围（需 640×480 至 16384×16384）"
            )));
        }
    }
    if !set_primary || refresh_hz > 0 {
        if !(23..=1000).contains(&refresh_hz) {
            return Err(AppError::InvalidInput(format!(
                "刷新率 {refresh_hz}Hz 超出合法范围（需 23–1000Hz）"
            )));
        }
    }
    Ok(())
}

// ==================== Action Handlers ====================

pub struct DisplayModeSetAction;
impl ActionHandler for DisplayModeSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "display.mode.set".into(),
            module: "display".into(),
            title: "调整显示器分辨率 / 刷新率 / 主屏".into(),
            description: "修改指定显示器的分辨率、刷新率或设为主显示器（内置 15 秒后端防黑屏自动回滚）".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        let snap = capture_current_entries(ctx.store);
        Ok(json!({ "monitors": snap }))
    }
    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let dev = input["deviceName"]
            .as_str()
            .ok_or_else(|| AppError::InvalidInput("缺少 deviceName".into()))?;
        let width = input["width"].as_u64().unwrap_or(0) as u32;
        let height = input["height"].as_u64().unwrap_or(0) as u32;
        let hz = input["refreshHz"].as_u64().unwrap_or(60) as u32;
        let set_primary = input["setPrimary"].as_bool().unwrap_or(false);
        validate_monitor_mode_args(dev, width, height, hz, set_primary)?;
        let before = self.read_state(ctx)?;
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: if set_primary {
                format!("将 {dev} 设为主屏（{width}×{height} @ {hz}Hz）")
            } else {
                format!("调整 {dev} 为 {width}×{height} @ {hz}Hz")
            },
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed: true,
            before,
            after: json!({ "deviceName": dev, "width": width, "height": height, "refreshHz": hz, "setPrimary": set_primary }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let dev = input["deviceName"].as_str().unwrap_or("");
        let width = input["width"].as_u64().unwrap_or(0) as u32;
        let height = input["height"].as_u64().unwrap_or(0) as u32;
        let hz = input["refreshHz"].as_u64().unwrap_or(60) as u32;
        let set_primary = input["setPrimary"].as_bool().unwrap_or(false);
        validate_monitor_mode_args(dev, width, height, hz, set_primary)?;
        let rollback_entries = capture_current_entries(ctx.store);
        #[cfg(windows)]
        win_disp::apply_monitor_mode(dev, width, height, hz, set_primary, false)?;
        arm_display_watchdog(
            rollback_entries,
            PendingPersistTarget::MonitorMode {
                device_name: dev.to_string(),
                width,
                height,
                refresh_hz: hz,
                set_primary,
            },
        );
        let msg = if set_primary {
            format!("已将显示器设为主屏（{width}×{height} @ {hz}Hz，15 秒内未确认将自动还原）")
        } else {
            format!("已应用显示模式 {width}×{height} @ {hz}Hz（15 秒内未确认将自动还原）")
        };
        Ok((
            msg,
            json!({
                "deviceName": dev,
                "width": width,
                "height": height,
                "refreshHz": hz,
                "pendingConfirmSecs": DISPLAY_WATCHDOG_TIMEOUT_SECS,
            }),
            false,
        ))
    }
    fn rollback(&self, snap: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let _ = disarm_display_watchdog();
        let entries: Vec<DisplayPresetEntry> = serde_json::from_value(snap["monitors"].clone())?;
        #[cfg(windows)]
        let _ = win_disp::apply_preset_entries_with_persist(&entries, true)?;
        Ok(("已还原之前的显示器布局、开关状态与分辨率".into(), snap.clone(), false))
    }
}

pub struct DisplayMonitorToggleAction;
impl ActionHandler for DisplayMonitorToggleAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "display.monitor.toggle".into(),
            module: "display".into(),
            title: "开启 / 关闭单个显示器".into(),
            description: "通过 Windows CCD 拓扑安全断开或重新点亮指定屏幕，自动保留其余屏幕相对位置并支持 15 秒自动还原".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        DisplayModeSetAction.read_state(ctx)
    }
    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let target_key = input["monitorKey"]
            .as_str()
            .or_else(|| input["deviceName"].as_str())
            .unwrap_or("")
            .trim();
        if target_key.is_empty() {
            return Err(AppError::InvalidInput("缺少 monitorKey".into()));
        }
        let want_enable = input["enabled"]
            .as_bool()
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled 布尔参数".into()))?;
        #[cfg(windows)]
        let mons = win_disp::list_monitors();
        #[cfg(not(windows))]
        let mons: Vec<MonitorInfo> = vec![];

        let target = mons
            .iter()
            .find(|m| {
                m.monitor_key.eq_ignore_ascii_case(target_key)
                    || (!m.device_name.is_empty() && m.device_name.eq_ignore_ascii_case(target_key))
            })
            .ok_or_else(|| AppError::NotFound("未找到指定的显示器，请刷新后重试".into()))?;

        let active_count = mons.iter().filter(|m| m.attached).count();
        if !want_enable && target.attached && active_count <= 1 {
            return Err(AppError::InvalidInput(
                "至少需要保留 1 块活跃显示器，已阻止关闭最后一块屏幕以防黑屏".into(),
            ));
        }

        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!(
                "{}显示器「{}」",
                if want_enable { "开启" } else { "关闭" },
                target.friendly_name
            ),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed: target.attached != want_enable,
            before: self.read_state(ctx)?,
            after: json!({
                "monitorKey": target.monitor_key,
                "friendlyName": target.friendly_name,
                "enabled": want_enable
            }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let target_key = input["monitorKey"]
            .as_str()
            .or_else(|| input["deviceName"].as_str())
            .unwrap_or("")
            .trim();
        let want_enable = input["enabled"].as_bool().unwrap_or(true);
        #[cfg(windows)]
        let mons = win_disp::list_monitors();
        #[cfg(not(windows))]
        let mons: Vec<MonitorInfo> = vec![];

        display_ccd::remember_active_modes(ctx.store, &mons);
        let last_known = display_ccd::load_last_known_modes(ctx.store);

        let target_idx = mons
            .iter()
            .position(|m| {
                m.monitor_key.eq_ignore_ascii_case(target_key)
                    || (!m.device_name.is_empty() && m.device_name.eq_ignore_ascii_case(target_key))
            })
            .ok_or_else(|| AppError::NotFound("未找到指定的显示器".into()))?;
        let target_name = mons[target_idx].friendly_name.clone();
        let active_count = mons.iter().filter(|m| m.attached).count();
        if !want_enable && mons[target_idx].attached && active_count <= 1 {
            return Err(AppError::InvalidInput(
                "至少需要保留 1 块活跃显示器，已阻止关闭最后一块屏幕以防黑屏".into(),
            ));
        }

        let mut entries: Vec<DisplayPresetEntry> =
            mons.iter().map(display_ccd::monitor_to_preset_entry).collect();

        if want_enable {
            let tk_lc = entries[target_idx].monitor_key.to_ascii_lowercase();
            let mut restored_pos = false;
            if let Some(prev) = last_known.get(&tk_lc) {
                if prev.width >= 640 && prev.height >= 480 {
                    entries[target_idx].width = prev.width;
                    entries[target_idx].height = prev.height;
                    entries[target_idx].refresh_hz = prev.refresh_hz;
                    entries[target_idx].refresh_num = prev.refresh_num;
                    entries[target_idx].refresh_den = prev.refresh_den;
                    entries[target_idx].rotation = prev.rotation;
                    entries[target_idx].scaling = prev.scaling;
                    entries[target_idx].scan_line_ordering = prev.scan_line_ordering;
                    entries[target_idx].target_signal = prev.target_signal.clone();
                    if !display_ccd::rect_overlaps_enabled(
                        &entries,
                        &tk_lc,
                        prev.pos_x,
                        prev.pos_y,
                        prev.width,
                        prev.height,
                    ) {
                        entries[target_idx].pos_x = prev.pos_x;
                        entries[target_idx].pos_y = prev.pos_y;
                        restored_pos = true;
                    }
                }
            }
            if !restored_pos {
                let (nx, ny) = display_ccd::find_re_enable_position(&entries);
                entries[target_idx].pos_x = nx;
                entries[target_idx].pos_y = ny;
            }
            entries[target_idx].enabled = true;
            entries[target_idx].is_primary = false;
        } else {
            entries[target_idx].enabled = false;
            entries[target_idx].is_primary = false;
        }

        let rollback_entries = capture_current_entries(ctx.store);
        display_ccd::normalize_primary_origin(&mut entries);
        #[cfg(windows)]
        let outcome = win_disp::apply_preset_entries_with_persist(&entries, false)?;
        #[cfg(not(windows))]
        let outcome = display_ccd::ApplyLayoutOutcome {
            active_count: entries.iter().filter(|e| e.enabled).count(),
            skipped_names: vec![],
            used_fallback_timing: false,
        };
        arm_display_watchdog(rollback_entries, PendingPersistTarget::CcdEntries(entries));

        let msg = if want_enable {
            format!(
                "已开启显示器「{target_name}」（当前共 {} 块活跃屏幕）",
                outcome.active_count
            )
        } else {
            format!(
                "已关闭显示器「{target_name}」（保留 {} 块活跃屏幕）",
                outcome.active_count
            )
        };
        Ok((
            msg,
            json!({
                "friendlyName": target_name,
                "enabled": want_enable,
                "activeCount": outcome.active_count,
                "pendingConfirmSecs": DISPLAY_WATCHDOG_TIMEOUT_SECS,
            }),
            false,
        ))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        DisplayModeSetAction.rollback(snap, ctx)
    }
}

pub struct DisplayTopologySetAction;
impl ActionHandler for DisplayTopologySetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "display.topology.set".into(),
            module: "display".into(),
            title: "切换多屏投影模式".into(),
            description: "在仅主屏、复制、扩展、仅第二屏之间一键切换（等效 Win+P，内置 15 秒后端防黑屏自动还原）".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        DisplayModeSetAction.read_state(ctx)
    }
    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let mode = input["mode"].as_str().unwrap_or("extend");
        let label = match mode {
            "internal" => "仅电脑屏幕（单屏）",
            "clone" => "复制（双屏同步画面）",
            "extend" => "扩展（双屏拼接工作区）",
            "external" => "仅第二屏幕（适合远程虚拟屏）",
            _ => return Err(AppError::InvalidInput("不支持的投影模式".into())),
        };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("切换多屏模式为「{label}」"),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed: true,
            before: self.read_state(ctx)?,
            after: json!({ "mode": mode, "label": label }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let mode = input["mode"].as_str().unwrap_or("extend");
        let flag = match mode {
            "internal" => "/internal",
            "clone" => "/clone",
            "extend" => "/extend",
            "external" => "/external",
            _ => return Err(AppError::InvalidInput("不支持的投影模式".into())),
        };
        let rollback_entries = capture_current_entries(ctx.store);
        let out = run_hidden_oem("DisplaySwitch.exe", &[flag])?;
        if out.code != 0 {
            let detail = if !out.stderr.trim().is_empty() {
                out.stderr.trim()
            } else {
                out.stdout.trim()
            };
            return Err(AppError::System(format!(
                "切换多屏投影模式失败 (code={}): {detail}",
                out.code
            )));
        }
        arm_display_watchdog(rollback_entries, PendingPersistTarget::TopologySwitch);
        Ok((
            format!("已切换多屏模式为 {mode}（15 秒内未确认将自动还原原布局）"),
            json!({ "mode": mode, "pendingConfirmSecs": DISPLAY_WATCHDOG_TIMEOUT_SECS }),
            false,
        ))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        DisplayModeSetAction.rollback(snap, ctx)
    }
}

pub struct DisplayPresetSaveAction;
impl ActionHandler for DisplayPresetSaveAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "display.preset.save".into(),
            module: "display".into(),
            title: "保存 / 更新多屏布局存档".into(),
            description: "将当前（或勾选的）显示器开关状态、相对位置、主屏、分辨率、刷新率与旋转方向保存为一键切换存档".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({ "presets": load_presets(ctx.store) }))
    }
    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let overwrite_id = input["overwriteId"].as_str().unwrap_or("").trim();
        let rename_only = input["renameOnly"].as_bool().unwrap_or(false);
        let name = input["name"].as_str().unwrap_or("").trim();
        let char_len = name.chars().count();
        if overwrite_id.is_empty() || rename_only || !name.is_empty() {
            if char_len == 0 || char_len > 48 {
                return Err(AppError::InvalidInput("请填写 1–48 字的存档名称".into()));
            }
        }
        let summary = if rename_only {
            format!("重命名多屏布局存档为「{name}」")
        } else if !overwrite_id.is_empty() {
            if name.is_empty() {
                "用当前屏幕布局覆盖已有存档".into()
            } else {
                format!("更新多屏布局存档「{name}」")
            }
        } else {
            format!("保存多屏布局存档「{name}」")
        };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary,
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed: true,
            before: self.read_state(ctx)?,
            after: json!({ "name": name, "overwriteId": overwrite_id, "renameOnly": rename_only }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let overwrite_id = input["overwriteId"].as_str().unwrap_or("").trim().to_string();
        let rename_only = input["renameOnly"].as_bool().unwrap_or(false);
        let raw_name = input["name"].as_str().unwrap_or("").trim().to_string();
        let note = input["note"]
            .as_str()
            .or_else(|| input["description"].as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let now = Utc::now().to_rfc3339();
        let mut presets = load_presets(ctx.store);

        if rename_only {
            let p = presets
                .iter_mut()
                .find(|x| x.id == overwrite_id)
                .ok_or_else(|| AppError::NotFound("未找到要重命名的布局存档".into()))?;
            p.name = raw_name.clone();
            if input.get("note").is_some() {
                p.note = note;
            }
            p.updated_at = Some(now);
            save_presets(ctx.store, &presets)?;
            return Ok((
                format!("已将布局存档重命名为「{raw_name}」"),
                json!({ "count": presets.len() }),
                false,
            ));
        }

        let selected_keys: Option<HashSet<String>> = input
            .get("selectedKeys")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            });
        let primary_key = input["primaryKey"].as_str();

        let entries = if let Some(sel) = selected_keys {
            #[cfg(windows)]
            let mons = win_disp::list_monitors();
            #[cfg(not(windows))]
            let mons: Vec<MonitorInfo> = vec![];
            display_ccd::remember_active_modes(ctx.store, &mons);
            let last_known = display_ccd::load_last_known_modes(ctx.store);
            display_ccd::build_subset_preset_entries(&mons, &last_known, &sel, primary_key)?
        } else {
            let mut cur = capture_current_entries(ctx.store);
            if !cur.iter().any(|e| e.enabled) {
                return Err(AppError::System("未检测到活跃显示器，无法保存存档".into()));
            }
            display_ccd::normalize_primary_origin(&mut cur);
            display_ccd::assign_preset_numbers(&mut cur);
            cur
        };

        let summary_desc = display_ccd::format_preset_summary(&entries);

        if !overwrite_id.is_empty() {
            if let Some(existing) = presets.iter_mut().find(|p| p.id == overwrite_id) {
                if !raw_name.is_empty() {
                    existing.name = raw_name;
                }
                let final_name = existing.name.clone();
                existing.description = summary_desc;
                existing.monitors = entries;
                existing.updated_at = Some(now);
                existing.schema_version = 2;
                if input.get("note").is_some() {
                    existing.note = note;
                }
                save_presets(ctx.store, &presets)?;
                return Ok((
                    format!("已用最新布局覆盖存档「{final_name}」"),
                    json!({ "count": presets.len(), "name": final_name }),
                    false,
                ));
            }
        }

        if raw_name.is_empty() {
            return Err(AppError::InvalidInput("请填写存档名称".into()));
        }
        presets.retain(|p| p.name != raw_name);
        presets.insert(
            0,
            DisplayLayoutPreset {
                id: Uuid::new_v4().to_string(),
                name: raw_name.clone(),
                description: summary_desc,
                created_at: now.clone(),
                updated_at: Some(now),
                schema_version: 2,
                note,
                monitors: entries,
            },
        );
        save_presets(ctx.store, &presets)?;
        Ok((
            format!("已保存屏幕布局存档「{raw_name}」"),
            json!({ "count": presets.len(), "name": raw_name }),
            false,
        ))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let prev: Vec<DisplayLayoutPreset> = serde_json::from_value(snap["presets"].clone())?;
        save_presets(ctx.store, &prev)?;
        Ok(("已还原多屏预设列表".into(), json!({ "count": prev.len() }), false))
    }
}

pub struct DisplayPresetApplyAction;
impl ActionHandler for DisplayPresetApplyAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "display.preset.apply".into(),
            module: "display".into(),
            title: "应用多屏布局预设".into(),
            description: "一键切换已保存的多屏主副屏位置、分辨率与刷新率".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        DisplayModeSetAction.read_state(ctx)
    }
    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let id = input["id"].as_str().unwrap_or("");
        let presets = load_presets(ctx.store);
        let p = presets
            .iter()
            .find(|x| x.id == id)
            .ok_or_else(|| AppError::NotFound("未找到该多屏预设".into()))?;
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("应用多屏预设「{}」", p.name),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed: true,
            before: self.read_state(ctx)?,
            after: json!({ "id": p.id, "name": p.name }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let id = input["id"].as_str().unwrap_or("");
        let presets = load_presets(ctx.store);
        let p = presets
            .into_iter()
            .find(|x| x.id == id)
            .ok_or_else(|| AppError::NotFound("未找到该屏幕布局存档".into()))?;
        let rollback_entries = capture_current_entries(ctx.store);
        #[cfg(windows)]
        {
            let cur = win_disp::list_monitors();
            display_ccd::remember_active_modes(ctx.store, &cur);
        }
        #[cfg(windows)]
        let outcome = win_disp::apply_preset_entries_with_persist(&p.monitors, false)?;
        #[cfg(not(windows))]
        let outcome = display_ccd::ApplyLayoutOutcome {
            active_count: p.monitors.iter().filter(|e| e.enabled).count(),
            skipped_names: vec![],
            used_fallback_timing: false,
        };
        arm_display_watchdog(rollback_entries, PendingPersistTarget::CcdEntries(p.monitors));
        let mut msg = format!(
            "已切换至「{}」（点亮 {} 块屏幕）",
            p.name, outcome.active_count
        );
        if !outcome.skipped_names.is_empty() {
            msg.push_str(&format!(
                "；{} 块未连接已跳过：{}",
                outcome.skipped_names.len(),
                outcome.skipped_names.join("、")
            ));
        }
        Ok((
            msg,
            json!({
                "name": p.name,
                "activeCount": outcome.active_count,
                "skipped": outcome.skipped_names,
                "usedFallbackTiming": outcome.used_fallback_timing,
                "pendingConfirmSecs": DISPLAY_WATCHDOG_TIMEOUT_SECS,
            }),
            false,
        ))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        DisplayModeSetAction.rollback(snap, ctx)
    }
}

pub struct DisplayPresetDeleteAction;
impl ActionHandler for DisplayPresetDeleteAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "display.preset.delete".into(),
            module: "display".into(),
            title: "删除多屏布局预设".into(),
            description: "从本地删除一条已保存的多屏预设".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({ "presets": load_presets(ctx.store) }))
    }
    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let id = input["id"].as_str().unwrap_or("");
        let list = load_presets(ctx.store);
        let changed = list.iter().any(|p| p.id == id);
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: "删除多屏布局预设".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed,
            before: json!({ "presets": list }),
            after: json!({ "deletedId": id }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let id = input["id"].as_str().unwrap_or("");
        let mut list = load_presets(ctx.store);
        list.retain(|p| p.id != id);
        save_presets(ctx.store, &list)?;
        Ok(("已删除多屏预设".into(), json!({ "count": list.len() }), false))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let prev: Vec<DisplayLayoutPreset> = serde_json::from_value(snap["presets"].clone())?;
        save_presets(ctx.store, &prev)?;
        Ok(("已恢复被删除的多屏预设".into(), json!({ "count": prev.len() }), false))
    }
}

pub struct DisplayDdcSetAction;
impl ActionHandler for DisplayDdcSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "display.ddc.set".into(),
            module: "display".into(),
            title: "调节显示器硬件亮度 / 对比度".into(),
            description: "通过 DDC/CI 协议直接调节外接物理显示器的亮度与对比度".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let dev = input["deviceName"].as_str().unwrap_or("").trim();
        if dev.is_empty() {
            return Err(AppError::InvalidInput("缺少 deviceName".into()));
        }
        let raw_b = input["brightness"].as_u64().map(|x| x as u32);
        let raw_c = input["contrast"].as_u64().map(|x| x as u32);
        if raw_b.is_none() && raw_c.is_none() {
            return Err(AppError::InvalidInput("至少需要指定亮度或对比度之一".into()));
        }
        #[cfg(windows)]
        let (b, c, live_b, live_c) = {
            let live = win_disp::read_ddc_for_device(dev)?;
            if !live.supported {
                return Err(AppError::System("该显示器不支持 DDC/CI 硬件调节".into()));
            }
            let clamped_b = raw_b.map(|v| v.clamp(live.b_min, live.b_max.max(live.b_min)));
            let clamped_c = raw_c.map(|v| v.clamp(live.c_min, live.c_max.max(live.c_min)));
            (clamped_b, clamped_c, live.brightness, live.contrast)
        };
        #[cfg(not(windows))]
        let (b, c, live_b, live_c) = (
            raw_b.map(|v| v.min(100)),
            raw_c.map(|v| v.min(100)),
            None::<u32>,
            None::<u32>,
        );
        let changed = (b.is_some() && b != live_b) || (c.is_some() && c != live_c);
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("调节 {dev} 亮度={b:?} 对比度={c:?}"),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed,
            before: json!({
                "deviceName": dev,
                "brightness": live_b,
                "contrast": live_c,
            }),
            after: json!({ "deviceName": dev, "brightness": b, "contrast": c }),
        })
    }
    fn apply(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let dev = input["deviceName"].as_str().unwrap_or("").trim();
        let b = input["brightness"].as_u64().map(|x| x as u32);
        let c = input["contrast"].as_u64().map(|x| x as u32);
        #[cfg(windows)]
        win_disp::set_ddc(dev, b, c)?;
        Ok(("已更新显示器硬件亮度/对比度".into(), json!({ "brightness": b, "contrast": c }), false))
    }
    fn rollback(&self, snap: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let dev = snap["deviceName"].as_str().unwrap_or("").trim();
        let b = snap["brightness"].as_u64().map(|x| x as u32);
        let c = snap["contrast"].as_u64().map(|x| x as u32);
        if dev.is_empty() || (b.is_none() && c.is_none()) {
            return Err(AppError::RollbackUnavailable("快照未记录有效的原亮度/对比度数值".into()));
        }
        #[cfg(windows)]
        win_disp::set_ddc(dev, b, c)?;
        Ok(("已还原显示器亮度/对比度".into(), snap.clone(), false))
    }
}

pub struct DisplayNightLightSetAction;
impl ActionHandler for DisplayNightLightSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "display.night_light.set".into(),
            module: "display".into(),
            title: "开关护眼夜间模式".into(),
            description: "切换 Windows 夜间模式（降低蓝光，夜间看屏更护眼；快照保存完整原始 CloudStore 二进制以保障无损回滚）".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        let raw = read_night_light_raw();
        let enabled = read_night_light_enabled();
        Ok(json!({
            "enabled": enabled,
            "rawDataHex": raw.as_deref().map(win_util::bytes_to_hex),
        }))
    }
    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let before = self.read_state(ctx)?;
        let cur = before["enabled"].as_bool().unwrap_or(false);
        let next = input["enabled"].as_bool().unwrap_or(!cur);
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("{}夜间护眼模式", if next { "开启" } else { "关闭" }),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed: cur != next,
            before,
            after: json!({ "enabled": next }),
        })
    }
    fn apply(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let next = input["enabled"].as_bool().unwrap_or(false);
        write_night_light_enabled(next)?;
        Ok((
            format!("已{}夜间护眼模式", if next { "开启" } else { "关闭" }),
            json!({ "enabled": next }),
            false,
        ))
    }
    fn rollback(&self, snap: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        if let Some(hex) = snap["rawDataHex"].as_str().filter(|s| !s.trim().is_empty()) {
            let bytes = win_util::hex_to_bytes(hex)?;
            write_night_light_raw(&bytes)?;
            let restored_on = parse_night_light_blob(&bytes)
                .map(|(on, _, _, _, _, _)| on)
                .or_else(|| snap["enabled"].as_bool())
                .unwrap_or(false);
            return Ok((
                "已按原始 CloudStore 字节无损还原夜间模式状态".into(),
                json!({ "enabled": restored_on, "restoredRawBytes": bytes.len() }),
                false,
            ));
        }
        let prev = snap["enabled"].as_bool().unwrap_or(false);
        write_night_light_enabled(prev)?;
        Ok(("已还原夜间模式状态".into(), json!({ "enabled": prev }), false))
    }
}

pub struct AudioDefaultSetAction;
impl ActionHandler for AudioDefaultSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "audio.device.set_default".into(),
            module: "display".into(),
            title: "切换默认音频设备".into(),
            description: "一键切换默认扬声器/耳机或麦克风输入设备".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        #[cfg(windows)]
        let (render, capture) = win_audio::read_default_device_ids();
        #[cfg(not(windows))]
        let (render, capture): (Option<String>, Option<String>) = (None, None);
        Ok(json!({ "defaultRenderId": render, "defaultCaptureId": capture }))
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let id = input["id"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::InvalidInput("缺少音频设备 id".into()))?;
        let name = input["name"].as_str().unwrap_or("音频设备");
        #[cfg(windows)]
        let live_prev = win_audio::get_default_device_for_id(id).unwrap_or_default();
        #[cfg(not(windows))]
        let live_prev = String::new();
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("将「{name}」设为默认音频设备"),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed: !live_prev.eq_ignore_ascii_case(id),
            before: json!({ "id": live_prev }),
            after: json!({ "id": id, "name": name }),
        })
    }
    fn apply(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let id = input["id"].as_str().unwrap_or("");
        let name = input["name"].as_str().unwrap_or("音频设备");
        #[cfg(windows)]
        win_audio::set_default_device(id)?;
        Ok((format!("已切换默认设备为「{name}」"), json!({ "id": id, "name": name }), false))
    }
    fn rollback(&self, snap: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let prev_id = snap["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::RollbackUnavailable("快照未记录原默认设备".into()))?;
        #[cfg(windows)]
        win_audio::set_default_device(prev_id)?;
        Ok(("已切回原默认音频设备".into(), json!({ "id": prev_id }), false))
    }
}

pub struct AudioDeviceVolumeSetAction;
impl ActionHandler for AudioDeviceVolumeSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "audio.device.volume.set".into(),
            module: "display".into(),
            title: "调节音频设备音量 / 静音".into(),
            description: "调节指定扬声器或麦克风的主音量和静音状态".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: false,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: "更新音频设备音量/静音".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed: true,
            before: json!({}),
            after: input.clone(),
        })
    }
    fn apply(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let id = input["id"].as_str().unwrap_or("");
        let vol = input["volumePct"].as_u64().map(|x| x as u32);
        let muted = input["muted"].as_bool();
        #[cfg(windows)]
        win_audio::set_device_volume(id, vol, muted)?;
        Ok(("已更新设备音量".into(), json!({ "volumePct": vol, "muted": muted }), false))
    }
}

pub struct AudioAppVolumeSetAction;
impl ActionHandler for AudioAppVolumeSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "audio.app.volume.set".into(),
            module: "display".into(),
            title: "调节单应用音量 / 静音".into(),
            description: "独立调节某个正在发声应用的音量或静音".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: false,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: "更新应用音量".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed: true,
            before: json!({}),
            after: input.clone(),
        })
    }
    fn apply(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let key = input["sessionKey"].as_str().unwrap_or("");
        let vol = input["volumePct"].as_u64().map(|x| x as u32);
        let muted = input["muted"].as_bool();
        #[cfg(windows)]
        win_audio::set_app_volume(key, vol, muted)?;
        Ok(("已更新应用音量".into(), json!({ "sessionKey": key, "volumePct": vol, "muted": muted }), false))
    }
}

pub struct AudioAppRouteSetAction;
impl ActionHandler for AudioAppRouteSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "audio.app.route.set".into(),
            module: "display".into(),
            title: "设置单应用音频输出设备".into(),
            description: "将指定进程的声音单独路由到耳机/音箱，或恢复跟随系统默认（支持回滚并校验进程身份防 PID 复用）".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let pid = input["pid"]
            .as_u64()
            .filter(|&p| p > 4)
            .ok_or_else(|| AppError::InvalidInput("缺少有效的应用 PID".into()))? as u32;
        let app_name = input["appName"].as_str().unwrap_or("应用");
        let dev_name = input["deviceName"].as_str().unwrap_or("跟随系统默认");
        let target_id = input["deviceId"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        // Query true live OS route, process name, and creation timestamp BEFORE snapshot capture.
        #[cfg(windows)]
        let (live_prev, proc_name, create_time) = (
            win_audio::get_app_route(pid),
            win_audio::pid_process_name(pid),
            win_util::process_create_time(pid),
        );
        #[cfg(not(windows))]
        let (live_prev, proc_name, create_time): (Option<String>, String, Option<u64>) =
            (None, app_name.to_string(), None);

        let changed = match (live_prev.as_deref(), target_id) {
            (Some(a), Some(b)) => !a.eq_ignore_ascii_case(b),
            (None, None) => false,
            _ => true,
        };
        let summary = if target_id.is_some() {
            format!("将「{app_name}」(PID {pid}) 声音输出路由到「{dev_name}」")
        } else {
            format!("恢复「{app_name}」(PID {pid}) 声音输出为跟随系统默认")
        };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary,
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed,
            before: json!({
                "pid": pid,
                "appName": app_name,
                "processName": proc_name,
                "createTime": create_time,
                "prevDeviceId": live_prev,
            }),
            after: json!({ "pid": pid, "deviceId": target_id, "deviceName": dev_name }),
        })
    }
    fn apply(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let pid = input["pid"]
            .as_u64()
            .filter(|&p| p > 4)
            .ok_or_else(|| AppError::InvalidInput("缺少有效的应用 PID".into()))? as u32;
        let app_name = input["appName"].as_str().unwrap_or("应用").to_string();
        let target_id = input["deviceId"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let dev_name = input["deviceName"]
            .as_str()
            .unwrap_or("跟随系统默认")
            .to_string();
        #[cfg(windows)]
        let prev_id = win_audio::get_app_route(pid);
        #[cfg(not(windows))]
        let prev_id: Option<String> = None;

        #[cfg(windows)]
        win_audio::set_app_route(pid, target_id.as_deref())?;

        let msg = if target_id.is_some() {
            format!("已将「{app_name}」输出路由到「{dev_name}」")
        } else {
            format!("已恢复「{app_name}」跟随系统默认输出")
        };
        Ok((
            msg,
            json!({
                "pid": pid,
                "appName": app_name,
                "deviceId": target_id,
                "deviceName": dev_name,
                "prevDeviceId": prev_id,
            }),
            false,
        ))
    }
    fn rollback(
        &self,
        snapshot: &Value,
        _ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let pid = snapshot["pid"]
            .as_u64()
            .or_else(|| snapshot["after"]["pid"].as_u64())
            .unwrap_or(0) as u32;
        if pid <= 4 {
            return Err(AppError::RollbackUnavailable("快照缺少有效 PID".into()));
        }
        #[cfg(windows)]
        {
            let expected_ct = snapshot["createTime"].as_u64();
            let expected_proc = snapshot["processName"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let cur_ct = win_util::process_create_time(pid);
            if cur_ct.is_none() {
                return Err(AppError::RollbackUnavailable(
                    "目标进程已退出，无法回滚其音频路由".into(),
                ));
            }
            if let Some(exp_ct) = expected_ct {
                if cur_ct != Some(exp_ct) {
                    return Err(AppError::RollbackUnavailable(
                        "检测到该 PID 已被其他新进程复用，已阻止误修改其他应用的音频路由".into(),
                    ));
                }
            }
            if let Some(exp_name) = expected_proc {
                let cur_name = win_audio::pid_process_name(pid);
                if !cur_name.eq_ignore_ascii_case(exp_name) {
                    return Err(AppError::RollbackUnavailable(format!(
                        "PID {pid} 当前对应进程（{cur_name}）与快照记录（{exp_name}）不一致，已阻止误修改"
                    )));
                }
            }
        }
        let prev = snapshot["prevDeviceId"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        #[cfg(windows)]
        win_audio::set_app_route(pid, prev)?;
        Ok((
            format!("已回滚 PID {pid} 的音频输出设备"),
            json!({ "pid": pid, "deviceId": prev }),
            false,
        ))
    }
}

pub struct AudioAppRouteResetAllAction;
impl ActionHandler for AudioAppRouteResetAllAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "audio.app.route.reset_all".into(),
            module: "display".into(),
            title: "重置全部应用音频路由".into(),
            description: "清除所有单应用持久化输出设备覆写，恢复全部程序跟随系统默认（此操作不可撤销，请确认后执行）".into(),
            risk: RiskLevel::Elevated,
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
            summary: "将全部应用的音频输出恢复为跟随系统默认设备（不可撤销）".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: false,
            changed: true,
            before: json!({}),
            after: json!({ "resetAll": true }),
        })
    }
    fn apply(&self, _input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        #[cfg(windows)]
        win_audio::clear_all_app_routes()?;
        Ok((
            "已清除全部单应用输出设备指定，所有程序恢复跟随系统默认".into(),
            json!({ "resetAll": true }),
            false,
        ))
    }
}

#[cfg(test)]
mod audio_route_tests {
    use super::*;

    #[test]
    fn pack_and_unpack_audio_endpoint_id_roundtrip() {
        let mm = "{0.0.0.00000000}.{37ebd38f-6f51-4c7f-bd76-724ee7a7f8fd}";
        let packed = pack_audio_endpoint_id(mm, false);
        assert_eq!(
            packed,
            r"\\?\SWD#MMDEVAPI#{0.0.0.00000000}.{37ebd38f-6f51-4c7f-bd76-724ee7a7f8fd}#{e6327cad-dcec-4949-ae8a-991e976a79d2}"
        );
        // Idempotent when already packed
        assert_eq!(pack_audio_endpoint_id(&packed, false), packed);
        assert_eq!(unpack_audio_endpoint_id(&packed).as_deref(), Some(mm));
        assert_eq!(unpack_audio_endpoint_id("   "), None);
    }

    #[test]
    fn varint_roundtrip_and_7f_to_80_boundary() {
        for v in [0u64, 1, 0x7E, 0x7F, 0x80, 0x3FFF, 0x4000, 1_770_000_000, u64::MAX / 2] {
            let enc = encode_varint(v);
            let (dec, consumed) = decode_varint(&enc).expect("decode varint");
            assert_eq!(dec, v);
            assert_eq!(consumed, enc.len());
        }
        assert_eq!(encode_varint(0x7F), vec![0x7F]);
        assert_eq!(encode_varint(0x80), vec![0x80, 0x01]);
    }

    fn make_cloudstore_blob(ts: u64, on: bool) -> Vec<u8> {
        let mut blob = vec![0x43, 0x42, 0x01, 0x00, 0x0A, 0x02, 0x01, 0x00, 0x2A, 0x06];
        blob.extend_from_slice(&encode_varint(ts));
        blob.extend_from_slice(&[0x2A, 0x2B, 0x0E, if on { 0x15 } else { 0x13 }]);
        blob.extend_from_slice(&[0x43, 0x42, 0x01, 0x00]);
        if on {
            blob.extend_from_slice(&[0x10, 0x00]);
        }
        blob.extend_from_slice(&[0xD0, 0x0A, 0x02, 0xC6, 0x14, 0xAA, 0xBB]);
        blob
    }

    #[test]
    fn night_light_blob_roundtrip_and_varint_boundary() {
        // Real-world 5-byte timestamp crossing low-byte 0x7F -> 0x80 carry.
        let ts_carry = (6u64 << 28) | 0x7F;
        let off_blob = make_cloudstore_blob(ts_carry, false);
        let on_blob = transform_night_light_blob(&off_blob, true).expect("enable night light");
        let (is_on, ts_after_on, _, _, _, _) = parse_night_light_blob(&on_blob).expect("parse enabled");
        assert!(is_on);
        assert_eq!(ts_after_on, ts_carry + 1);
        let off_again = transform_night_light_blob(&on_blob, false).expect("disable night light");
        let (is_on2, ts_after_off, _, _, _, _) = parse_night_light_blob(&off_again).expect("parse disabled");
        assert!(!is_on2);
        assert_eq!(ts_after_off, ts_carry + 2);

        // Edge case: 1-byte varint 0x7F -> 2-byte varint 0x80 0x01 without corrupting continuation bits.
        let edge_off = make_cloudstore_blob(0x7F, false);
        let edge_on = transform_night_light_blob(&edge_off, true).expect("enable at 0x7F");
        let (edge_enabled, edge_ts, edge_len, _, _, _) =
            parse_night_light_blob(&edge_on).expect("parse 0x80 varint blob");
        assert!(edge_enabled);
        assert_eq!(edge_ts, 0x80);
        assert_eq!(edge_len, 2);
    }

    #[test]
    fn night_light_blob_rejects_missing_marker_or_shifted_layout() {
        let mut corrupt = make_cloudstore_blob(1_770_000_000, true);
        // Corrupt the [0x10, 0x00] marker at offset 23..25.
        corrupt[23] = 0x99;
        assert!(transform_night_light_blob(&corrupt, false).is_err());

        // Shifted / unknown Win11 26H2 CloudStore layout must fail safely.
        let unknown = vec![0x43, 0x42, 0x02, 0x00, 0x00, 0x01, 0x02, 0x03];
        assert!(transform_night_light_blob(&unknown, true).is_err());
    }

    #[test]
    fn validate_monitor_mode_rejects_out_of_range() {
        assert!(validate_monitor_mode_args("", 1920, 1080, 60, false).is_err());
        assert!(validate_monitor_mode_args(r"\\.\DISPLAY1", 0, 0, 60, false).is_err());
        assert!(validate_monitor_mode_args(r"\\.\DISPLAY1", 1920, 1080, 5, false).is_err());
        assert!(validate_monitor_mode_args(r"\\.\DISPLAY1", 3840, 2160, 144, false).is_ok());
        assert!(validate_monitor_mode_args(r"\\.\DISPLAY1", 0, 0, 0, true).is_ok());
    }
}
