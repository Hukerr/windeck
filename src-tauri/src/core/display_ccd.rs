//! Windows CCD (Connecting and Configuring Displays) topology engine and native
//! lightweight Win32 on-screen monitor identification overlays (`标识`).
//!
//! Strictly decoupled from the Tauri desktop shell layer.

use std::collections::{HashMap, HashSet};

use crate::core::error::{AppError, AppResult};
use crate::core::store::Store;
use crate::core::types::{DisplayPresetEntry, MonitorInfo, SavedTargetSignal};

const LAST_KNOWN_MODES_KV: &str = "display_last_known_modes";

/// Summary returned after applying a CCD multi-monitor layout.
#[derive(Debug, Clone)]
pub struct ApplyLayoutOutcome {
    pub active_count: usize,
    pub skipped_names: Vec<String>,
    pub used_fallback_timing: bool,
}

/// Canonical stable key for matching a physical/virtual display across disable/enable & reboots.
pub fn compute_monitor_key(
    monitor_device_path: &str,
    adapter_device_path: &str,
    target_id: u32,
    device_name: &str,
) -> String {
    let mp = monitor_device_path.trim();
    if !mp.is_empty() {
        return mp.to_ascii_lowercase();
    }
    let ap = adapter_device_path.trim();
    if !ap.is_empty() {
        return format!("{}#{}", ap.to_ascii_lowercase(), target_id);
    }
    device_name.trim().to_ascii_lowercase()
}

/// Converts a `MonitorInfo` snapshot into a persistable `DisplayPresetEntry`.
pub fn monitor_to_preset_entry(m: &MonitorInfo) -> DisplayPresetEntry {
    let key = if !m.monitor_key.is_empty() {
        m.monitor_key.clone()
    } else {
        compute_monitor_key(
            &m.monitor_device_path,
            &m.adapter_device_path,
            m.target_id,
            &m.device_name,
        )
    };
    DisplayPresetEntry {
        device_name: m.device_name.clone(),
        friendly_name: m.friendly_name.clone(),
        width: if m.width > 0 { m.width } else { m.preferred_width },
        height: if m.height > 0 { m.height } else { m.preferred_height },
        refresh_hz: m.refresh_hz,
        pos_x: m.pos_x,
        pos_y: m.pos_y,
        is_primary: m.attached && m.is_primary,
        monitor_key: key,
        monitor_device_path: m.monitor_device_path.clone(),
        adapter_device_path: m.adapter_device_path.clone(),
        target_id: m.target_id,
        source_id: m.source_id,
        edid_name: m.edid_name.clone(),
        output_tech: m.output_tech.clone(),
        display_number: m.display_number,
        enabled: m.attached,
        refresh_num: m.refresh_num,
        refresh_den: m.refresh_den,
        rotation: m.rotation,
        scaling: m.scaling,
        scan_line_ordering: m.scan_line_ordering,
        is_virtual: m.is_virtual,
        clone_group: m.clone_group,
        target_signal: m.target_signal.clone(),
    }
}

/// Ensures exactly one enabled entry is marked primary and shifted to `(0, 0)`,
/// preserving all relative `(dx, dy)` positions between every enabled screen.
pub fn normalize_primary_origin(entries: &mut [DisplayPresetEntry]) {
    let enabled_indices: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.enabled)
        .map(|(i, _)| i)
        .collect();
    if enabled_indices.is_empty() {
        return;
    }

    let primary_idx = enabled_indices
        .iter()
        .copied()
        .find(|&i| entries[i].is_primary)
        .or_else(|| {
            enabled_indices
                .iter()
                .copied()
                .find(|&i| entries[i].pos_x == 0 && entries[i].pos_y == 0)
        })
        .unwrap_or(enabled_indices[0]);

    let dx = -entries[primary_idx].pos_x;
    let dy = -entries[primary_idx].pos_y;

    for (i, e) in entries.iter_mut().enumerate() {
        if e.enabled {
            e.pos_x += dx;
            e.pos_y += dy;
            e.is_primary = i == primary_idx;
        } else {
            if e.width > 0 && e.height > 0 {
                e.pos_x += dx;
                e.pos_y += dy;
            }
            e.is_primary = false;
        }
    }
}

/// Assigns deterministic `1..=N` badge numbers to enabled entries (primary = `1`,
/// remaining ordered left-to-right, top-to-bottom); disabled entries keep `0`.
pub fn assign_preset_numbers(entries: &mut [DisplayPresetEntry]) {
    let mut active: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.enabled)
        .map(|(i, _)| i)
        .collect();
    active.sort_by(|&a, &b| {
        entries[b]
            .is_primary
            .cmp(&entries[a].is_primary)
            .then(entries[a].pos_x.cmp(&entries[b].pos_x))
            .then(entries[a].pos_y.cmp(&entries[b].pos_y))
            .then(entries[a].device_name.cmp(&entries[b].device_name))
            .then(entries[a].monitor_key.cmp(&entries[b].monitor_key))
    });
    for e in entries.iter_mut() {
        e.display_number = 0;
    }
    for (rank, idx) in active.into_iter().enumerate() {
        entries[idx].display_number = (rank + 1) as u32;
    }
}

/// Builds a preset from live monitors while allowing the user to check a subset of monitors
/// to keep ON (`selected_keys`) without turning off screens first. Preserves exact relative positions.
pub fn build_subset_preset_entries(
    monitors: &[MonitorInfo],
    last_known: &HashMap<String, DisplayPresetEntry>,
    selected_keys: &HashSet<String>,
    preferred_primary_key: Option<&str>,
) -> AppResult<Vec<DisplayPresetEntry>> {
    let norm_selected: HashSet<String> = selected_keys
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if norm_selected.is_empty() {
        return Err(AppError::InvalidInput("至少需要勾选 1 块要保持开启的显示器".into()));
    }

    let pref_primary = preferred_primary_key
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let mut entries = Vec::with_capacity(monitors.len());
    let mut enabled_count = 0usize;

    for m in monitors {
        let mut entry = monitor_to_preset_entry(m);
        let key_lc = entry.monitor_key.to_ascii_lowercase();
        let dev_lc = entry.device_name.to_ascii_lowercase();
        let want_on = norm_selected.contains(&key_lc) || (!dev_lc.is_empty() && norm_selected.contains(&dev_lc));
        if want_on && !m.attached {
            // Restore remembered position/mode for a currently-disabled screen when user checks it.
            if let Some(prev) = last_known.get(&key_lc) {
                if prev.width >= 640 && prev.height >= 480 {
                    entry.width = prev.width;
                    entry.height = prev.height;
                    entry.refresh_hz = prev.refresh_hz;
                    entry.refresh_num = prev.refresh_num;
                    entry.refresh_den = prev.refresh_den;
                    entry.pos_x = prev.pos_x;
                    entry.pos_y = prev.pos_y;
                    entry.rotation = prev.rotation;
                    entry.scaling = prev.scaling;
                    entry.scan_line_ordering = prev.scan_line_ordering;
                    entry.target_signal = prev.target_signal.clone();
                }
            } else {
                let (nx, ny) = find_re_enable_position(&entries);
                entry.pos_x = nx;
                entry.pos_y = ny;
            }
        } else if !want_on && !m.attached {
            // Preserve last known coordinates for ghost outline preview when available.
            if let Some(prev) = last_known.get(&key_lc) {
                entry.width = prev.width.max(entry.width);
                entry.height = prev.height.max(entry.height);
                entry.pos_x = prev.pos_x;
                entry.pos_y = prev.pos_y;
            }
        }

        entry.enabled = want_on;
        if want_on {
            enabled_count += 1;
            if let Some(ref pk) = pref_primary {
                entry.is_primary = &key_lc == pk || (!dev_lc.is_empty() && &dev_lc == pk);
            }
        } else {
            entry.is_primary = false;
        }
        entries.push(entry);
    }

    if enabled_count == 0 {
        return Err(AppError::InvalidInput("勾选的显示器均未在当前列表中找到，请刷新后重试".into()));
    }

    normalize_primary_origin(&mut entries);
    assign_preset_numbers(&mut entries);
    Ok(entries)
}

/// Checks whether `(x, y, w, h)` strictly overlaps any currently-enabled entry.
pub fn rect_overlaps_enabled(
    entries: &[DisplayPresetEntry],
    skip_key_lc: &str,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
) -> bool {
    let aw = w.max(1) as i64;
    let ah = h.max(1) as i64;
    let ax1 = x as i64;
    let ay1 = y as i64;
    let ax2 = ax1 + aw;
    let ay2 = ay1 + ah;
    entries.iter().any(|e| {
        if !e.enabled || e.width == 0 || e.height == 0 {
            return false;
        }
        if !skip_key_lc.is_empty() && e.monitor_key.eq_ignore_ascii_case(skip_key_lc) {
            return false;
        }
        let bx1 = e.pos_x as i64;
        let by1 = e.pos_y as i64;
        let bx2 = bx1 + e.width as i64;
        let by2 = by1 + e.height as i64;
        ax1 < bx2 && ax2 > bx1 && ay1 < by2 && ay2 > by1
    })
}

/// Computes a non-overlapping position immediately to the right of all currently-enabled entries.
pub fn find_re_enable_position(entries: &[DisplayPresetEntry]) -> (i32, i32) {
    let max_right = entries
        .iter()
        .filter(|e| e.enabled && e.width > 0)
        .map(|e| e.pos_x.saturating_add(e.width as i32))
        .max()
        .unwrap_or(0);
    (max_right, 0)
}

/// Generates a concise, readable Chinese summary for a preset card.
pub fn format_preset_summary(entries: &[DisplayPresetEntry]) -> String {
    let on: Vec<&DisplayPresetEntry> = entries.iter().filter(|e| e.enabled).collect();
    let off_count = entries.len().saturating_sub(on.len());
    let head = if off_count > 0 {
        format!("开 {} 屏 · 关 {} 屏", on.len(), off_count)
    } else {
        format!("开启 {} 屏", on.len())
    };
    let primary_part = on
        .iter()
        .find(|e| e.is_primary)
        .or_else(|| on.first())
        .map(|p| {
            let label = if !p.edid_name.is_empty() {
                p.edid_name.as_str()
            } else {
                p.friendly_name.as_str()
            };
            if p.width > 0 && p.height > 0 {
                if p.refresh_hz > 0 {
                    format!("主屏 {label} {}×{}@{}Hz", p.width, p.height, p.refresh_hz)
                } else {
                    format!("主屏 {label} {}×{}", p.width, p.height)
                }
            } else {
                format!("主屏 {label}")
            }
        })
        .unwrap_or_default();
    if primary_part.is_empty() {
        head
    } else {
        format!("{head} · {primary_part}")
    }
}

/// Short GPU brand/tag used only when two monitors have identical EDID model names & connectors.
fn short_gpu_tag(adapter: &str) -> String {
    let lower = adapter.to_ascii_lowercase();
    if lower.contains("nvidia") || lower.contains("rtx") || lower.contains("gtx") {
        "独显 NV".into()
    } else if lower.contains("intel") {
        "核显 Intel".into()
    } else if lower.contains("amd") || lower.contains("radeon") {
        "AMD".into()
    } else {
        adapter.split_whitespace().take(2).collect::<Vec<_>>().join(" ")
    }
}

/// Disambiguates duplicate `friendly_name` values (e.g., two identical `P27FBB-RA` monitors
/// on RTX 5060 DP vs Intel iGPU HDMI) so the user can tell them apart even before identifying.
pub fn disambiguate_monitor_names(monitors: &mut [MonitorInfo]) {
    let mut name_counts: HashMap<String, usize> = HashMap::new();
    for m in monitors.iter() {
        *name_counts.entry(m.friendly_name.clone()).or_insert(0) += 1;
    }

    let mut tech_counts: HashMap<(String, String), usize> = HashMap::new();
    for m in monitors.iter() {
        if name_counts.get(&m.friendly_name).copied().unwrap_or(0) > 1 {
            *tech_counts
                .entry((m.friendly_name.clone(), m.output_tech.clone()))
                .or_insert(0) += 1;
        }
    }

    for m in monitors.iter_mut() {
        if name_counts.get(&m.friendly_name).copied().unwrap_or(0) > 1 {
            let tech_dup = tech_counts
                .get(&(m.friendly_name.clone(), m.output_tech.clone()))
                .copied()
                .unwrap_or(0)
                > 1;
            let suffix = if !m.output_tech.is_empty() && !tech_dup {
                m.output_tech.clone()
            } else if !m.adapter_name.is_empty() {
                let gpu = short_gpu_tag(&m.adapter_name);
                if !m.output_tech.is_empty() {
                    format!("{gpu} {}", m.output_tech)
                } else {
                    gpu
                }
            } else if m.target_id > 0 {
                format!("ID {}", m.target_id)
            } else {
                m.device_name.trim_start_matches(r"\\.\").to_string()
            };
            if !suffix.is_empty() {
                m.friendly_name = format!("{}（{}）", m.friendly_name, suffix);
            }
        }
    }
}

/// Live candidate descriptor used for 3-tier matching (`monitorDevicePath` -> `adapter+targetId` -> `deviceName`).
#[derive(Debug, Clone)]
pub struct MatchCandidate {
    pub monitor_device_path: String,
    pub adapter_device_path: String,
    pub target_id: u32,
    pub device_name: String,
}

/// Finds the best unmatched candidate index for a saved preset entry.
pub fn match_saved_entry_index(
    entry: &DisplayPresetEntry,
    candidates: &[MatchCandidate],
    used_indices: &HashSet<usize>,
) -> Option<usize> {
    let mp = entry.monitor_device_path.trim();
    if !mp.is_empty() {
        if let Some(i) = candidates.iter().enumerate().find_map(|(i, c)| {
            (!used_indices.contains(&i)
                && !c.monitor_device_path.is_empty()
                && c.monitor_device_path.eq_ignore_ascii_case(mp))
            .then_some(i)
        }) {
            return Some(i);
        }
    }

    let mk = entry.monitor_key.trim();
    if !mk.is_empty() {
        if let Some(i) = candidates.iter().enumerate().find_map(|(i, c)| {
            let ck = compute_monitor_key(
                &c.monitor_device_path,
                &c.adapter_device_path,
                c.target_id,
                &c.device_name,
            );
            (!used_indices.contains(&i) && ck.eq_ignore_ascii_case(mk)).then_some(i)
        }) {
            return Some(i);
        }
    }

    let ap = entry.adapter_device_path.trim();
    if !ap.is_empty() && entry.target_id != 0 {
        if let Some(i) = candidates.iter().enumerate().find_map(|(i, c)| {
            (!used_indices.contains(&i)
                && c.target_id == entry.target_id
                && c.adapter_device_path.eq_ignore_ascii_case(ap))
            .then_some(i)
        }) {
            return Some(i);
        }
    }

    let dn = entry.device_name.trim();
    if !dn.is_empty() {
        if let Some(i) = candidates.iter().enumerate().find_map(|(i, c)| {
            (!used_indices.contains(&i)
                && !c.device_name.is_empty()
                && c.device_name.eq_ignore_ascii_case(dn))
            .then_some(i)
        }) {
            return Some(i);
        }
    }

    None
}

/// Loads persisted last-known active positions/modes keyed by `monitor_key` (lowercased).
pub fn load_last_known_modes(store: &Store) -> HashMap<String, DisplayPresetEntry> {
    store
        .get_kv(LAST_KNOWN_MODES_KV)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<HashMap<String, DisplayPresetEntry>>(&s).ok())
        .unwrap_or_default()
}

/// Records all currently-attached monitors' exact positions/modes so re-enabling later snaps them back.
pub fn remember_active_modes(store: &Store, monitors: &[MonitorInfo]) {
    let active: Vec<&MonitorInfo> = monitors
        .iter()
        .filter(|m| m.attached && m.width >= 640 && m.height >= 480)
        .collect();
    if active.is_empty() {
        return;
    }
    let mut map = load_last_known_modes(store);
    let mut changed = false;
    for m in active {
        let entry = monitor_to_preset_entry(m);
        let key = entry.monitor_key.to_ascii_lowercase();
        if key.is_empty() {
            continue;
        }
        let needs_update = match map.get(&key) {
            Some(old) => {
                old.width != entry.width
                    || old.height != entry.height
                    || old.refresh_hz != entry.refresh_hz
                    || old.pos_x != entry.pos_x
                    || old.pos_y != entry.pos_y
                    || old.rotation != entry.rotation
                    || old.scaling != entry.scaling
                    || old.source_id != entry.source_id
                    || old.target_signal != entry.target_signal
            }
            None => true,
        };
        if needs_update {
            map.insert(key, entry);
            changed = true;
        }
    }
    if changed {
        // Keep KV bounded even if many transient virtual monitors were ever attached.
        if map.len() > 32 {
            let live_keys: HashSet<String> = monitors
                .iter()
                .map(|m| m.monitor_key.to_ascii_lowercase())
                .collect();
            map.retain(|k, _| live_keys.contains(k));
        }
        if let Ok(raw) = serde_json::to_string(&map) {
            let _ = store.set_kv(LAST_KNOWN_MODES_KV, &raw);
        }
    }
}

#[cfg(windows)]
mod win_impl {
    use std::mem::size_of;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    use windows::core::PCWSTR;
    use windows::Win32::Devices::Display::{
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
        SetDisplayConfig, DISPLAYCONFIG_2DREGION, DISPLAYCONFIG_ADAPTER_NAME,
        DISPLAYCONFIG_DEVICE_INFO_GET_ADAPTER_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
        DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
        DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_PREFERRED_MODE, DISPLAYCONFIG_DEVICE_INFO_HEADER,
        DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
        DISPLAYCONFIG_MODE_INFO_TYPE_TARGET, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_USB_TUNNEL,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DVI, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HD15,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_WIRED, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_MIRACAST,
        DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_PIXELFORMAT_32BPP, DISPLAYCONFIG_RATIONAL,
        DISPLAYCONFIG_ROTATION, DISPLAYCONFIG_ROTATION_IDENTITY, DISPLAYCONFIG_ROTATION_ROTATE180,
        DISPLAYCONFIG_ROTATION_ROTATE270, DISPLAYCONFIG_ROTATION_ROTATE90, DISPLAYCONFIG_SCALING,
        DISPLAYCONFIG_SCALING_PREFERRED, DISPLAYCONFIG_SCANLINE_ORDERING,
        DISPLAYCONFIG_SCANLINE_ORDERING_UNSPECIFIED, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
        DISPLAYCONFIG_SOURCE_MODE, DISPLAYCONFIG_TARGET_DEVICE_NAME, DISPLAYCONFIG_TARGET_MODE,
        DISPLAYCONFIG_TARGET_PREFERRED_MODE, DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY,
        DISPLAYCONFIG_VIDEO_SIGNAL_INFO, QDC_ALL_PATHS, QDC_ONLY_ACTIVE_PATHS,
        QUERY_DISPLAY_CONFIG_FLAGS, SDC_ALLOW_CHANGES, SDC_APPLY, SDC_NO_OPTIMIZATION,
        SDC_SAVE_TO_DATABASE, SDC_USE_SUPPLIED_DISPLAY_CONFIG, SET_DISPLAY_CONFIG_FLAGS,
    };
    use windows::Win32::Foundation::{
        BOOL, COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINTL, RECT, WPARAM,
    };
    use windows::Win32::Graphics::Gdi::{
        BeginPaint, CreateFontW, CreatePen, CreateRoundRectRgn, CreateSolidBrush, DeleteObject,
        DrawTextW, EndPaint, EnumDisplayMonitors, FillRect, GetMonitorInfoW, RoundRect,
        SelectObject, SetBkMode, SetTextColor, SetWindowRgn, UpdateWindow, CLEARTYPE_QUALITY,
        CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DT_CENTER, DT_END_ELLIPSIS,
        DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FF_SWISS, FW_BOLD, FW_SEMIBOLD, HDC,
        HMONITOR, MONITORINFOEXW, OUT_TT_PRECIS, PAINTSTRUCT, PS_SOLID, TRANSPARENT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetWindowLongPtrW,
        PeekMessageW, RegisterClassW, SetLayeredWindowAttributes, SetWindowLongPtrW, ShowWindow,
        TranslateMessage, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, LWA_ALPHA, MSG, PM_REMOVE,
        SW_SHOWNOACTIVATE, WM_ERASEBKGND, WM_NCDESTROY, WM_PAINT, WNDCLASSW, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    use super::*;
    use crate::core::win_util::to_wide;

    const DISPLAYCONFIG_PATH_ACTIVE: u32 = 0x0000_0001;
    const DISPLAYCONFIG_PATH_MODE_IDX_INVALID: u32 = 0xFFFF_FFFF;
    const SDC_VALIDATE_FLAG: SET_DISPLAY_CONFIG_FLAGS = SET_DISPLAY_CONFIG_FLAGS(0x0000_0040);
    const ERROR_INSUFFICIENT_BUFFER_CODE: u32 = 122;

    static IDENTIFY_GEN: AtomicU64 = AtomicU64::new(0);
    static OVERLAY_CLASS_REGISTERED: OnceLock<bool> = OnceLock::new();

    fn utf16_z(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end]).trim().to_string()
    }

    fn luid_key(l: windows::Win32::Foundation::LUID) -> (u32, i32) {
        (l.LowPart, l.HighPart)
    }

    fn output_tech_label(tech: DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY) -> &'static str {
        if tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL {
            "DP"
        } else if tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_USB_TUNNEL {
            "USB-C"
        } else if tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED
            || tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
            || tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS
        {
            "内置屏"
        } else if tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI {
            "HDMI"
        } else if tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DVI {
            "DVI"
        } else if tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HD15 {
            "VGA"
        } else if tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_MIRACAST {
            "无线投屏"
        } else if tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL {
            "虚拟屏"
        } else if tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_WIRED {
            "USB 显示"
        } else {
            ""
        }
    }

    fn rotation_to_deg(rot: DISPLAYCONFIG_ROTATION) -> u32 {
        if rot == DISPLAYCONFIG_ROTATION_ROTATE90 {
            90
        } else if rot == DISPLAYCONFIG_ROTATION_ROTATE180 {
            180
        } else if rot == DISPLAYCONFIG_ROTATION_ROTATE270 {
            270
        } else {
            0
        }
    }

    fn deg_to_rotation(deg: u32) -> DISPLAYCONFIG_ROTATION {
        match deg % 360 {
            90 => DISPLAYCONFIG_ROTATION_ROTATE90,
            180 => DISPLAYCONFIG_ROTATION_ROTATE180,
            270 => DISPLAYCONFIG_ROTATION_ROTATE270,
            _ => DISPLAYCONFIG_ROTATION_IDENTITY,
        }
    }

    fn query_ccd(
        flags: QUERY_DISPLAY_CONFIG_FLAGS,
    ) -> AppResult<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)> {
        for _ in 0..4 {
            let mut num_paths = 0u32;
            let mut num_modes = 0u32;
            let sz_err = unsafe { GetDisplayConfigBufferSizes(flags, &mut num_paths, &mut num_modes) };
            if sz_err.0 != 0 {
                return Err(AppError::System(format!(
                    "查询 Windows 显示配置缓冲区失败 (code={})",
                    sz_err.0
                )));
            }
            if num_paths == 0 {
                return Ok((vec![], vec![]));
            }
            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); num_paths as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); num_modes.max(1) as usize];
            let q_err = unsafe {
                QueryDisplayConfig(
                    flags,
                    &mut num_paths,
                    paths.as_mut_ptr(),
                    &mut num_modes,
                    modes.as_mut_ptr(),
                    None,
                )
            };
            if q_err.0 == 0 {
                paths.truncate(num_paths as usize);
                modes.truncate(num_modes as usize);
                return Ok((paths, modes));
            }
            if q_err.0 != ERROR_INSUFFICIENT_BUFFER_CODE {
                return Err(AppError::System(format!(
                    "读取 Windows CCD 显示拓扑失败 (code={})",
                    q_err.0
                )));
            }
        }
        Err(AppError::System("显示拓扑正在变化，请稍后重试".into()))
    }

    fn get_source_gdi_name(
        adapter_id: windows::Win32::Foundation::LUID,
        source_id: u32,
    ) -> String {
        let mut req = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: adapter_id,
                id: source_id,
            },
            ..Default::default()
        };
        let r = unsafe { DisplayConfigGetDeviceInfo(&mut req.header) };
        if r == 0 {
            utf16_z(&req.viewGdiDeviceName)
        } else {
            String::new()
        }
    }

    fn get_target_name(
        adapter_id: windows::Win32::Foundation::LUID,
        target_id: u32,
    ) -> (String, String, DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY) {
        let mut req = DISPLAYCONFIG_TARGET_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                adapterId: adapter_id,
                id: target_id,
            },
            ..Default::default()
        };
        let r = unsafe { DisplayConfigGetDeviceInfo(&mut req.header) };
        if r == 0 {
            (
                utf16_z(&req.monitorFriendlyDeviceName),
                utf16_z(&req.monitorDevicePath),
                req.outputTechnology,
            )
        } else {
            (String::new(), String::new(), DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY(0))
        }
    }

    fn get_adapter_path(adapter_id: windows::Win32::Foundation::LUID) -> String {
        let mut req = DISPLAYCONFIG_ADAPTER_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADAPTER_NAME,
                size: size_of::<DISPLAYCONFIG_ADAPTER_NAME>() as u32,
                adapterId: adapter_id,
                id: 0,
            },
            ..Default::default()
        };
        let r = unsafe { DisplayConfigGetDeviceInfo(&mut req.header) };
        if r == 0 {
            utf16_z(&req.adapterDevicePath)
        } else {
            String::new()
        }
    }

    fn get_target_preferred_size(
        adapter_id: windows::Win32::Foundation::LUID,
        target_id: u32,
    ) -> (u32, u32) {
        let mut req = DISPLAYCONFIG_TARGET_PREFERRED_MODE {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_PREFERRED_MODE,
                size: size_of::<DISPLAYCONFIG_TARGET_PREFERRED_MODE>() as u32,
                adapterId: adapter_id,
                id: target_id,
            },
            ..Default::default()
        };
        let r = unsafe { DisplayConfigGetDeviceInfo(&mut req.header) };
        if r == 0 {
            (req.width, req.height)
        } else {
            (0, 0)
        }
    }

    fn extract_target_signal(tm: &DISPLAYCONFIG_TARGET_MODE) -> SavedTargetSignal {
        let vs = &tm.targetVideoSignalInfo;
        SavedTargetSignal {
            pixel_rate: vs.pixelRate,
            hsync_num: vs.hSyncFreq.Numerator,
            hsync_den: vs.hSyncFreq.Denominator,
            vsync_num: vs.vSyncFreq.Numerator,
            vsync_den: vs.vSyncFreq.Denominator,
            active_cx: vs.activeSize.cx,
            active_cy: vs.activeSize.cy,
            total_cx: vs.totalSize.cx,
            total_cy: vs.totalSize.cy,
            video_standard: unsafe { vs.Anonymous.videoStandard },
            scan_line_ordering: vs.scanLineOrdering.0,
        }
    }

    fn build_target_mode(sig: &SavedTargetSignal) -> DISPLAYCONFIG_TARGET_MODE {
        let mut vs = DISPLAYCONFIG_VIDEO_SIGNAL_INFO {
            pixelRate: sig.pixel_rate,
            hSyncFreq: DISPLAYCONFIG_RATIONAL {
                Numerator: sig.hsync_num,
                Denominator: sig.hsync_den,
            },
            vSyncFreq: DISPLAYCONFIG_RATIONAL {
                Numerator: sig.vsync_num,
                Denominator: sig.vsync_den,
            },
            activeSize: DISPLAYCONFIG_2DREGION {
                cx: sig.active_cx,
                cy: sig.active_cy,
            },
            totalSize: DISPLAYCONFIG_2DREGION {
                cx: sig.total_cx,
                cy: sig.total_cy,
            },
            scanLineOrdering: DISPLAYCONFIG_SCANLINE_ORDERING(sig.scan_line_ordering),
            ..Default::default()
        };
        vs.Anonymous.videoStandard = sig.video_standard;
        DISPLAYCONFIG_TARGET_MODE {
            targetVideoSignalInfo: vs,
        }
    }

    #[derive(Debug, Clone)]
    pub struct CcdDisplayRecord {
        pub monitor_key: String,
        pub active: bool,
        pub device_name: String,
        pub edid_name: String,
        pub output_tech: String,
        pub is_indirect_virtual: bool,
        pub monitor_device_path: String,
        pub adapter_device_path: String,
        pub target_id: u32,
        pub source_id: u32,
        pub width: u32,
        pub height: u32,
        pub pos_x: i32,
        pub pos_y: i32,
        pub refresh_num: u32,
        pub refresh_den: u32,
        pub refresh_hz: u32,
        pub rotation: u32,
        pub scaling: i32,
        pub scan_line_ordering: i32,
        pub preferred_width: u32,
        pub preferred_height: u32,
        pub clone_group: Option<u32>,
        pub target_signal: Option<SavedTargetSignal>,
    }

    /// Queries BOTH active monitors and currently-connected-but-disabled monitors via CCD.
    pub fn query_ccd_records() -> AppResult<Vec<CcdDisplayRecord>> {
        let (active_paths, active_modes) = query_ccd(QDC_ONLY_ACTIVE_PATHS)?;
        let mut adapter_cache: HashMap<(u32, i32), String> = HashMap::new();
        let mut records = Vec::new();
        let mut seen_keys: HashSet<String> = HashSet::new();

        // Detect cloned sources sharing `(adapterId, sourceId)`.
        let mut source_ref_counts: HashMap<((u32, i32), u32), usize> = HashMap::new();
        for p in &active_paths {
            *source_ref_counts
                .entry((luid_key(p.sourceInfo.adapterId), p.sourceInfo.id))
                .or_insert(0) += 1;
        }
        let mut clone_group_ids: HashMap<((u32, i32), u32), u32> = HashMap::new();
        let mut next_clone_group = 1u32;

        for p in &active_paths {
            let adap = p.sourceInfo.adapterId;
            let ak = luid_key(adap);
            let adapter_path = adapter_cache
                .entry(ak)
                .or_insert_with(|| get_adapter_path(adap))
                .clone();
            let gdi_name = get_source_gdi_name(adap, p.sourceInfo.id);
            let (edid_name, monitor_path, tech_from_info) =
                get_target_name(p.targetInfo.adapterId, p.targetInfo.id);
            let tech = if p.targetInfo.outputTechnology.0 != 0 {
                p.targetInfo.outputTechnology
            } else {
                tech_from_info
            };

            let src_idx = unsafe { p.sourceInfo.Anonymous.modeInfoIdx } as usize;
            let (width, height, pos_x, pos_y) = active_modes
                .get(src_idx)
                .filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE)
                .map(|m| unsafe {
                    let s = m.Anonymous.sourceMode;
                    (s.width, s.height, s.position.x, s.position.y)
                })
                .unwrap_or((0, 0, 0, 0));

            let tgt_idx = unsafe { p.targetInfo.Anonymous.modeInfoIdx } as usize;
            let target_signal = active_modes
                .get(tgt_idx)
                .filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET)
                .map(|m| unsafe { extract_target_signal(&m.Anonymous.targetMode) });

            let r_num = p.targetInfo.refreshRate.Numerator;
            let r_den = p.targetInfo.refreshRate.Denominator;
            let refresh_hz = if r_den > 0 && r_num > 0 {
                ((r_num as f64) / (r_den as f64)).round() as u32
            } else {
                0
            };
            let (pref_w, pref_h) = get_target_preferred_size(p.targetInfo.adapterId, p.targetInfo.id);
            let key = compute_monitor_key(&monitor_path, &adapter_path, p.targetInfo.id, &gdi_name);
            seen_keys.insert(key.clone());

            let clone_group = if source_ref_counts
                .get(&(ak, p.sourceInfo.id))
                .copied()
                .unwrap_or(0)
                > 1
            {
                let g = *clone_group_ids.entry((ak, p.sourceInfo.id)).or_insert_with(|| {
                    let v = next_clone_group;
                    next_clone_group += 1;
                    v
                });
                Some(g)
            } else {
                None
            };

            records.push(CcdDisplayRecord {
                monitor_key: key,
                active: true,
                device_name: gdi_name,
                edid_name,
                output_tech: output_tech_label(tech).into(),
                is_indirect_virtual: tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL,
                monitor_device_path: monitor_path,
                adapter_device_path: adapter_path,
                target_id: p.targetInfo.id,
                source_id: p.sourceInfo.id,
                width,
                height,
                pos_x,
                pos_y,
                refresh_num: r_num,
                refresh_den: r_den,
                refresh_hz,
                rotation: rotation_to_deg(p.targetInfo.rotation),
                scaling: p.targetInfo.scaling.0,
                scan_line_ordering: p.targetInfo.scanLineOrdering.0,
                preferred_width: pref_w,
                preferred_height: pref_h,
                clone_group,
                target_signal,
            });
        }

        // Also include connected-but-currently-disabled physical/virtual displays so the user
        // can re-enable individual screens or see which monitors are off.
        if let Ok((all_paths, _)) = query_ccd(QDC_ALL_PATHS) {
            let mut seen_target_pair: HashSet<((u32, i32), u32)> = HashSet::new();
            for p in &all_paths {
                let is_active = (p.flags & DISPLAYCONFIG_PATH_ACTIVE) != 0;
                if is_active || !p.targetInfo.targetAvailable.as_bool() {
                    continue;
                }
                let tak = luid_key(p.targetInfo.adapterId);
                if !seen_target_pair.insert((tak, p.targetInfo.id)) {
                    continue;
                }
                let adap = p.sourceInfo.adapterId;
                let adapter_path = adapter_cache
                    .entry(luid_key(adap))
                    .or_insert_with(|| get_adapter_path(adap))
                    .clone();
                let (edid_name, monitor_path, tech_from_info) =
                    get_target_name(p.targetInfo.adapterId, p.targetInfo.id);
                let gdi_name = get_source_gdi_name(adap, p.sourceInfo.id);
                let key =
                    compute_monitor_key(&monitor_path, &adapter_path, p.targetInfo.id, &gdi_name);
                if seen_keys.contains(&key) {
                    continue;
                }
                seen_keys.insert(key.clone());

                let tech = if p.targetInfo.outputTechnology.0 != 0 {
                    p.targetInfo.outputTechnology
                } else {
                    tech_from_info
                };
                let (pref_w, pref_h) =
                    get_target_preferred_size(p.targetInfo.adapterId, p.targetInfo.id);

                records.push(CcdDisplayRecord {
                    monitor_key: key,
                    active: false,
                    device_name: gdi_name,
                    edid_name,
                    output_tech: output_tech_label(tech).into(),
                    is_indirect_virtual: tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL,
                    monitor_device_path: monitor_path,
                    adapter_device_path: adapter_path,
                    target_id: p.targetInfo.id,
                    source_id: p.sourceInfo.id,
                    width: pref_w,
                    height: pref_h,
                    pos_x: 0,
                    pos_y: 0,
                    refresh_num: 0,
                    refresh_den: 0,
                    refresh_hz: 0,
                    rotation: 0,
                    scaling: DISPLAYCONFIG_SCALING_PREFERRED.0,
                    scan_line_ordering: DISPLAYCONFIG_SCANLINE_ORDERING_UNSPECIFIED.0,
                    preferred_width: pref_w,
                    preferred_height: pref_h,
                    clone_group: None,
                    target_signal: None,
                });
            }
        }

        Ok(records)
    }

    fn format_sdc_error(code: i32) -> String {
        match code {
            5 => "当前桌面会话无权修改显示拓扑（code=5，锁屏、远程会话断开或非交互桌面下会被系统拒绝）".into(),
            87 => "显示布局参数无效（code=87，可能显卡输出源或分辨率组合不受支持）".into(),
            31 => "显卡驱动拒绝了该显示组合（code=31，请确认显卡同时点亮屏幕数量未超上限）".into(),
            50 => "当前显卡或显示器不支持此布局/刷新率组合（code=50）".into(),
            _ => format!("应用多屏布局失败（SetDisplayConfig code={code}）"),
        }
    }

    struct LiveTargetGroup {
        adapter_id: windows::Win32::Foundation::LUID,
        target_id: u32,
        current_active_source: Option<u32>,
        available_sources: Vec<u32>,
        template_path: DISPLAYCONFIG_PATH_INFO,
        preferred_width: u32,
        preferred_height: u32,
    }

    /// Applies an exact multi-monitor topology using Windows CCD `SetDisplayConfig`.
    /// Omitted or `enabled: false` monitors are cleanly disabled; saved monitors are enabled
    /// at their exact relative `(pos_x, pos_y)` coordinates, resolution, refresh rate, and rotation.
    /// When `persist` is `false`, applies in-memory WITHOUT `SDC_SAVE_TO_DATABASE` so an unconfirmed
    /// layout never survives a crash or reboot until explicitly confirmed.
    pub fn apply_ccd_layout_with_persist(
        raw_entries: &[DisplayPresetEntry],
        persist: bool,
    ) -> AppResult<ApplyLayoutOutcome> {
        let mut enabled_entries: Vec<DisplayPresetEntry> = raw_entries
            .iter()
            .filter(|e| e.enabled)
            .cloned()
            .collect();
        if enabled_entries.is_empty() {
            return Err(AppError::InvalidInput(
                "该布局存档中没有启用的显示器，已阻止切换以防黑屏".into(),
            ));
        }

        let (all_paths, _) = query_ccd(QDC_ALL_PATHS)?;
        let (active_paths, _) = query_ccd(QDC_ONLY_ACTIVE_PATHS)?;

        let mut active_src_by_target: HashMap<((u32, i32), u32), u32> = HashMap::new();
        let mut active_gdi_by_target: HashMap<((u32, i32), u32), String> = HashMap::new();
        for ap in &active_paths {
            let tk = (luid_key(ap.targetInfo.adapterId), ap.targetInfo.id);
            active_src_by_target.insert(tk, ap.sourceInfo.id);
            active_gdi_by_target.insert(tk, get_source_gdi_name(ap.sourceInfo.adapterId, ap.sourceInfo.id));
        }

        // Group all available (or currently active) paths per `(adapterId, targetId)`.
        let mut adapter_paths_cache: HashMap<(u32, i32), String> = HashMap::new();
        let mut group_index: HashMap<((u32, i32), u32), usize> = HashMap::new();
        let mut groups: Vec<LiveTargetGroup> = Vec::new();
        let mut candidates: Vec<MatchCandidate> = Vec::new();

        for p in &all_paths {
            let is_active = (p.flags & DISPLAYCONFIG_PATH_ACTIVE) != 0;
            if !is_active && !p.targetInfo.targetAvailable.as_bool() {
                continue;
            }
            let tk = (luid_key(p.targetInfo.adapterId), p.targetInfo.id);
            if let Some(&gi) = group_index.get(&tk) {
                let g = &mut groups[gi];
                if !g.available_sources.contains(&p.sourceInfo.id) {
                    g.available_sources.push(p.sourceInfo.id);
                }
                if is_active {
                    g.template_path = *p;
                }
            } else {
                let adap = p.sourceInfo.adapterId;
                let adapter_device_path = adapter_paths_cache
                    .entry(luid_key(adap))
                    .or_insert_with(|| get_adapter_path(adap))
                    .clone();
                let (_, monitor_device_path, _) =
                    get_target_name(p.targetInfo.adapterId, p.targetInfo.id);
                let gdi = active_gdi_by_target
                    .get(&tk)
                    .cloned()
                    .unwrap_or_else(|| get_source_gdi_name(adap, p.sourceInfo.id));
                let (pref_w, pref_h) =
                    get_target_preferred_size(p.targetInfo.adapterId, p.targetInfo.id);

                let gi = groups.len();
                group_index.insert(tk, gi);
                groups.push(LiveTargetGroup {
                    adapter_id: p.sourceInfo.adapterId,
                    target_id: p.targetInfo.id,
                    current_active_source: active_src_by_target.get(&tk).copied(),
                    available_sources: vec![p.sourceInfo.id],
                    template_path: *p,
                    preferred_width: pref_w,
                    preferred_height: pref_h,
                });
                candidates.push(MatchCandidate {
                    monitor_device_path,
                    adapter_device_path,
                    target_id: p.targetInfo.id,
                    device_name: gdi,
                });
            }
        }
        for g in &mut groups {
            g.available_sources.sort_unstable();
        }

        // Match saved entries to live available targets.
        let mut used_groups: HashSet<usize> = HashSet::new();
        let mut matched: Vec<(DisplayPresetEntry, usize)> = Vec::new();
        let mut skipped_names: Vec<String> = Vec::new();

        for entry in enabled_entries.drain(..) {
            if let Some(gi) = match_saved_entry_index(&entry, &candidates, &used_groups) {
                used_groups.insert(gi);
                matched.push((entry, gi));
            } else {
                let label = if !entry.edid_name.is_empty() {
                    entry.edid_name.clone()
                } else {
                    entry.friendly_name.clone()
                };
                skipped_names.push(label);
            }
        }

        if matched.is_empty() {
            return Err(AppError::System(
                "存档中的显示器目前均未连接，已取消切换以防黑屏（请检查显示器电源或数据线）".into(),
            ));
        }

        // Re-normalize coordinates so the primary (or fallback primary if unplugged) is at `(0, 0)`.
        let mut norm_entries: Vec<DisplayPresetEntry> =
            matched.iter().map(|(e, _)| e.clone()).collect();
        normalize_primary_origin(&mut norm_entries);
        for (i, e) in norm_entries.into_iter().enumerate() {
            matched[i].0 = e;
        }

        // Build `paths` & `modes` helper under three strictness levels:
        //   mode_tier 0: exact sourceMode + exact saved targetMode timing (strict, no ALLOW_CHANGES)
        //   mode_tier 1: exact sourceMode + exact rational refreshRate, let WDDM pick targetMode
        //   mode_tier 2: exact sourceMode + automatic refreshRate & scaling (most permissive)
        let build_config = |tier: u8| -> AppResult<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)> {
            let mut paths = Vec::with_capacity(matched.len());
            let mut modes = Vec::with_capacity(matched.len() * 2);
            let mut used_sources: HashMap<(u32, i32), HashSet<u32>> = HashMap::new();
            let mut clone_sources: HashMap<((u32, i32), u32), (u32, u32)> = HashMap::new();

            for (entry, gi) in &matched {
                let g = &groups[*gi];
                let ak = luid_key(g.adapter_id);

                let (src_id, src_mode_idx) = if let Some(cg) = entry.clone_group {
                    if let Some(&existing) = clone_sources.get(&(ak, cg)) {
                        existing
                    } else {
                        let chosen = pick_source_id(g, entry.source_id, used_sources.entry(ak).or_default())?;
                        let sm_idx = push_source_mode(&mut modes, g, entry, chosen);
                        clone_sources.insert((ak, cg), (chosen, sm_idx));
                        (chosen, sm_idx)
                    }
                } else {
                    let chosen = pick_source_id(g, entry.source_id, used_sources.entry(ak).or_default())?;
                    let sm_idx = push_source_mode(&mut modes, g, entry, chosen);
                    (chosen, sm_idx)
                };

                let mut path = g.template_path;
                path.flags = DISPLAYCONFIG_PATH_ACTIVE;
                path.sourceInfo.adapterId = g.adapter_id;
                path.sourceInfo.id = src_id;
                path.sourceInfo.statusFlags = 0;
                path.sourceInfo.Anonymous.modeInfoIdx = src_mode_idx;

                path.targetInfo.adapterId = g.adapter_id;
                path.targetInfo.id = g.target_id;
                path.targetInfo.statusFlags = 0;
                path.targetInfo.rotation = deg_to_rotation(entry.rotation);

                if tier == 0 {
                    if let Some(ref sig) = entry.target_signal {
                        if sig.active_cx > 0 && sig.active_cy > 0 && sig.pixel_rate > 0 {
                            let tm_idx = modes.len() as u32;
                            let mut tm = DISPLAYCONFIG_MODE_INFO {
                                infoType: DISPLAYCONFIG_MODE_INFO_TYPE_TARGET,
                                id: g.target_id,
                                adapterId: g.adapter_id,
                                ..Default::default()
                            };
                            tm.Anonymous.targetMode = build_target_mode(sig);
                            modes.push(tm);
                            path.targetInfo.Anonymous.modeInfoIdx = tm_idx;
                        } else {
                            path.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
                        }
                    } else {
                        path.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
                    }
                    path.targetInfo.scaling = if entry.scaling > 0 {
                        DISPLAYCONFIG_SCALING(entry.scaling)
                    } else {
                        DISPLAYCONFIG_SCALING_PREFERRED
                    };
                    path.targetInfo.scanLineOrdering =
                        DISPLAYCONFIG_SCANLINE_ORDERING(entry.scan_line_ordering);
                    path.targetInfo.refreshRate = choose_refresh(entry);
                } else if tier == 1 {
                    path.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
                    path.targetInfo.scaling = if entry.scaling > 0 {
                        DISPLAYCONFIG_SCALING(entry.scaling)
                    } else {
                        DISPLAYCONFIG_SCALING_PREFERRED
                    };
                    path.targetInfo.scanLineOrdering =
                        DISPLAYCONFIG_SCANLINE_ORDERING(entry.scan_line_ordering);
                    path.targetInfo.refreshRate = choose_refresh(entry);
                } else {
                    path.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
                    path.targetInfo.scaling = DISPLAYCONFIG_SCALING_PREFERRED;
                    path.targetInfo.scanLineOrdering = DISPLAYCONFIG_SCANLINE_ORDERING_UNSPECIFIED;
                    path.targetInfo.refreshRate = DISPLAYCONFIG_RATIONAL {
                        Numerator: 0,
                        Denominator: 0,
                    };
                }

                paths.push(path);
            }
            Ok((paths, modes))
        };

        let all_have_signal = matched.iter().all(|(e, _)| {
            e.target_signal
                .as_ref()
                .map(|s| s.active_cx > 0 && s.pixel_rate > 0)
                .unwrap_or(false)
        });

        let save_flag = if persist {
            SDC_SAVE_TO_DATABASE
        } else {
            SET_DISPLAY_CONFIG_FLAGS(0)
        };

        // Tier 0: Exact hardware signal timing + exact positions (single atomic switch, zero mode guessing).
        if all_have_signal {
            let (paths, modes) = build_config(0)?;
            let vr = unsafe {
                SetDisplayConfig(
                    Some(&paths),
                    Some(&modes),
                    SDC_VALIDATE_FLAG | SDC_USE_SUPPLIED_DISPLAY_CONFIG,
                )
            };
            if vr == 0 {
                let ar = unsafe {
                    SetDisplayConfig(
                        Some(&paths),
                        Some(&modes),
                        SDC_APPLY
                            | SDC_USE_SUPPLIED_DISPLAY_CONFIG
                            | save_flag
                            | SDC_NO_OPTIMIZATION,
                    )
                };
                if ar == 0 {
                    return Ok(ApplyLayoutOutcome {
                        active_count: matched.len(),
                        skipped_names,
                        used_fallback_timing: false,
                    });
                }
                if ar == 5 {
                    return Err(AppError::System(format_sdc_error(ar)));
                }
            } else if vr == 5 {
                return Err(AppError::System(format_sdc_error(vr)));
            }
        }

        // Tier 1: Exact source resolution, exact (x, y) coordinates, exact refresh rate; WDDM solves target timing.
        {
            let (paths, modes) = build_config(1)?;
            let vr = unsafe {
                SetDisplayConfig(
                    Some(&paths),
                    Some(&modes),
                    SDC_VALIDATE_FLAG | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES,
                )
            };
            if vr == 0 {
                let ar = unsafe {
                    SetDisplayConfig(
                        Some(&paths),
                        Some(&modes),
                        SDC_APPLY
                            | SDC_USE_SUPPLIED_DISPLAY_CONFIG
                            | save_flag
                            | SDC_ALLOW_CHANGES,
                    )
                };
                if ar == 0 {
                    return Ok(ApplyLayoutOutcome {
                        active_count: matched.len(),
                        skipped_names,
                        used_fallback_timing: false,
                    });
                }
                if ar == 5 {
                    return Err(AppError::System(format_sdc_error(ar)));
                }
            } else if vr == 5 {
                return Err(AppError::System(format_sdc_error(vr)));
            }
        }

        // Tier 2: Exact source resolution & exact (x, y) coordinates; auto refresh rate / scaling fallback.
        // Always validate with SDC_VALIDATE before applying so invalid topologies are rejected cleanly.
        let (paths, modes) = build_config(2)?;
        let vr2 = unsafe {
            SetDisplayConfig(
                Some(&paths),
                Some(&modes),
                SDC_VALIDATE_FLAG | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES,
            )
        };
        if vr2 != 0 {
            return Err(AppError::System(format_sdc_error(vr2)));
        }
        let ar = unsafe {
            SetDisplayConfig(
                Some(&paths),
                Some(&modes),
                SDC_APPLY
                    | SDC_USE_SUPPLIED_DISPLAY_CONFIG
                    | save_flag
                    | SDC_ALLOW_CHANGES,
            )
        };
        if ar == 0 {
            return Ok(ApplyLayoutOutcome {
                active_count: matched.len(),
                skipped_names,
                used_fallback_timing: true,
            });
        }

        Err(AppError::System(format_sdc_error(ar)))
    }

    pub fn apply_ccd_layout(raw_entries: &[DisplayPresetEntry]) -> AppResult<ApplyLayoutOutcome> {
        apply_ccd_layout_with_persist(raw_entries, true)
    }

    fn pick_source_id(
        g: &LiveTargetGroup,
        preferred_saved: u32,
        used: &mut HashSet<u32>,
    ) -> AppResult<u32> {
        if g.available_sources.contains(&preferred_saved) && !used.contains(&preferred_saved) {
            used.insert(preferred_saved);
            return Ok(preferred_saved);
        }
        if let Some(cur) = g.current_active_source {
            if g.available_sources.contains(&cur) && !used.contains(&cur) {
                used.insert(cur);
                return Ok(cur);
            }
        }
        for &sid in &g.available_sources {
            if !used.contains(&sid) {
                used.insert(sid);
                return Ok(sid);
            }
        }
        Err(AppError::System(
            "该显卡同时可用的显示输出通道（Source）已满，无法同时点亮全部选定屏幕".into(),
        ))
    }

    fn push_source_mode(
        modes: &mut Vec<DISPLAYCONFIG_MODE_INFO>,
        g: &LiveTargetGroup,
        entry: &DisplayPresetEntry,
        src_id: u32,
    ) -> u32 {
        let mut w = if entry.width >= 640 {
            entry.width
        } else {
            g.preferred_width.max(1920)
        };
        let mut h = if entry.height >= 480 {
            entry.height
        } else {
            g.preferred_height.max(1080)
        };
        if entry.width == 0 && (entry.rotation == 90 || entry.rotation == 270) {
            std::mem::swap(&mut w, &mut h);
        }
        let idx = modes.len() as u32;
        let mut sm = DISPLAYCONFIG_MODE_INFO {
            infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
            id: src_id,
            adapterId: g.adapter_id,
            ..Default::default()
        };
        sm.Anonymous.sourceMode = DISPLAYCONFIG_SOURCE_MODE {
            width: w,
            height: h,
            pixelFormat: DISPLAYCONFIG_PIXELFORMAT_32BPP,
            position: POINTL {
                x: entry.pos_x,
                y: entry.pos_y,
            },
        };
        modes.push(sm);
        idx
    }

    fn choose_refresh(entry: &DisplayPresetEntry) -> DISPLAYCONFIG_RATIONAL {
        if entry.refresh_den > 0 && entry.refresh_num > 0 {
            DISPLAYCONFIG_RATIONAL {
                Numerator: entry.refresh_num,
                Denominator: entry.refresh_den,
            }
        } else if entry.refresh_hz >= 24 {
            DISPLAYCONFIG_RATIONAL {
                Numerator: entry.refresh_hz,
                Denominator: 1,
            }
        } else {
            DISPLAYCONFIG_RATIONAL {
                Numerator: 0,
                Denominator: 0,
            }
        }
    }

    // ==================== Native Win32 On-Screen Identify Overlay (`标识`) ====================

    struct BadgePaintData {
        big_label: String,
        title: String,
        subtitle: String,
        is_primary: bool,
        is_single_focus: bool,
    }

    fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
        COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
    }

    unsafe extern "system" fn badge_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const BadgePaintData;
                if !ptr.is_null() {
                    let data = &*ptr;
                    let rc = ps.rcPaint;
                    let w = (rc.right - rc.left).max(1);
                    let h = (rc.bottom - rc.top).max(1);

                    let (bg_col, border_col, tag_col) = if data.is_single_focus {
                        (rgb(14, 34, 46), rgb(34, 211, 238), rgb(103, 232, 249))
                    } else if data.is_primary {
                        (rgb(40, 21, 68), rgb(168, 85, 247), rgb(216, 180, 254))
                    } else {
                        (rgb(18, 25, 38), rgb(56, 189, 248), rgb(148, 163, 184))
                    };

                    let corner = (h / 5).clamp(18, 36);
                    let border_w = (h / 40).clamp(3, 6);

                    let bg_brush = CreateSolidBrush(bg_col);
                    let _ = FillRect(hdc, &rc, bg_brush);
                    let pen = CreatePen(PS_SOLID, border_w, border_col);
                    let old_brush = SelectObject(hdc, bg_brush);
                    let old_pen = SelectObject(hdc, pen);
                    let pad = border_w / 2;
                    let _ = RoundRect(hdc, pad, pad, w - pad, h - pad, corner, corner);
                    let _ = SelectObject(hdc, old_pen);
                    let _ = SelectObject(hdc, old_brush);
                    let _ = DeleteObject(pen);
                    let _ = DeleteObject(bg_brush);

                    let _ = SetBkMode(hdc, TRANSPARENT);
                    let segoe = to_wide("Segoe UI");
                    let yahei = to_wide("Microsoft YaHei UI");

                    // Left badge column for huge screen number (`1`..`5` or `1|2`).
                    let num_w = if data.big_label.len() > 2 {
                        (w * 46) / 100
                    } else {
                        (w * 38) / 100
                    };
                    let num_font_h = if data.big_label.len() > 2 {
                        -((h * 46) / 100)
                    } else {
                        -((h * 64) / 100)
                    };
                    let num_font = CreateFontW(
                        num_font_h,
                        0,
                        0,
                        0,
                        FW_BOLD.0 as i32,
                        0,
                        0,
                        0,
                        DEFAULT_CHARSET.0 as u32,
                        OUT_TT_PRECIS.0 as u32,
                        CLIP_DEFAULT_PRECIS.0 as u32,
                        CLEARTYPE_QUALITY.0 as u32,
                        (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
                        PCWSTR(segoe.as_ptr()),
                    );
                    let old_font = SelectObject(hdc, num_font);
                    let _ = SetTextColor(hdc, rgb(255, 255, 255));
                    let mut num_rc = RECT {
                        left: (w / 22).max(12),
                        top: 0,
                        right: num_w,
                        bottom: h,
                    };
                    let mut num_wstr = to_wide(&data.big_label);
                    let num_len = num_wstr.len().saturating_sub(1);
                    let _ = DrawTextW(
                        hdc,
                        &mut num_wstr[..num_len],
                        &mut num_rc,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );

                    // Subtle vertical divider line between number and details.
                    let div_x = num_w + (w / 40).max(6);
                    let div_brush = CreateSolidBrush(rgb(64, 78, 102));
                    let div_rc = RECT {
                        left: div_x,
                        top: (h * 22) / 100,
                        right: div_x + (border_w / 2).max(1),
                        bottom: (h * 78) / 100,
                    };
                    let _ = FillRect(hdc, &div_rc, div_brush);
                    let _ = DeleteObject(div_brush);

                    // Right details column: monitor model name + primary tag + resolution/Hz.
                    let text_left = div_x + (w / 22).max(14);
                    let text_right = w - (w / 20).max(14);

                    let title_font = CreateFontW(
                        -((h * 17) / 100).clamp(18, 42),
                        0,
                        0,
                        0,
                        FW_SEMIBOLD.0 as i32,
                        0,
                        0,
                        0,
                        DEFAULT_CHARSET.0 as u32,
                        OUT_TT_PRECIS.0 as u32,
                        CLIP_DEFAULT_PRECIS.0 as u32,
                        CLEARTYPE_QUALITY.0 as u32,
                        (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
                        PCWSTR(yahei.as_ptr()),
                    );
                    let _ = SelectObject(hdc, title_font);
                    let _ = SetTextColor(hdc, rgb(248, 250, 252));
                    let mut title_rc = RECT {
                        left: text_left,
                        top: (h * 25) / 100,
                        right: text_right,
                        bottom: (h * 54) / 100,
                    };
                    let mut title_wstr = to_wide(&data.title);
                    let title_len = title_wstr.len().saturating_sub(1);
                    let _ = DrawTextW(
                        hdc,
                        &mut title_wstr[..title_len],
                        &mut title_rc,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );

                    let sub_font = CreateFontW(
                        -((h * 12) / 100).clamp(13, 30),
                        0,
                        0,
                        0,
                        400,
                        0,
                        0,
                        0,
                        DEFAULT_CHARSET.0 as u32,
                        OUT_TT_PRECIS.0 as u32,
                        CLIP_DEFAULT_PRECIS.0 as u32,
                        CLEARTYPE_QUALITY.0 as u32,
                        (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
                        PCWSTR(yahei.as_ptr()),
                    );
                    let _ = SelectObject(hdc, sub_font);
                    let _ = SetTextColor(hdc, tag_col);
                    let mut sub_rc = RECT {
                        left: text_left,
                        top: (h * 53) / 100,
                        right: text_right,
                        bottom: (h * 77) / 100,
                    };
                    let mut sub_wstr = to_wide(&data.subtitle);
                    let sub_len = sub_wstr.len().saturating_sub(1);
                    let _ = DrawTextW(
                        hdc,
                        &mut sub_wstr[..sub_len],
                        &mut sub_rc,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );

                    let _ = SelectObject(hdc, old_font);
                    let _ = DeleteObject(sub_font);
                    let _ = DeleteObject(title_font);
                    let _ = DeleteObject(num_font);
                }
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_NCDESTROY => {
                let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut BadgePaintData;
                if !ptr.is_null() {
                    drop(Box::from_raw(ptr));
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    unsafe extern "system" fn collect_work_rects_cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let map = &mut *(lparam.0 as *mut HashMap<String, RECT>);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmon, &mut info.monitorInfo).as_bool() {
            let name = utf16_z(&info.szDevice).to_ascii_lowercase();
            map.insert(name, info.monitorInfo.rcWork);
        }
        BOOL(1)
    }

    fn ensure_overlay_class() -> bool {
        *OVERLAY_CLASS_REGISTERED.get_or_init(|| {
            let class_name = to_wide("WinDeckDisplayIdentifyBadge");
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(badge_wnd_proc),
                hInstance: HINSTANCE::default(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            unsafe { RegisterClassW(&wc) != 0 }
        })
    }

    /// Shows non-blocking, click-through, always-on-top native Win32 identification cards
    /// on all active monitors (or a single monitor if `target_key` is provided).
    pub fn show_identify_overlays(
        monitors: &[MonitorInfo],
        target_key: Option<&str>,
        duration_ms: u32,
    ) -> AppResult<usize> {
        let target_lc = target_key
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());
        let is_single = target_lc.is_some();

        let active: Vec<&MonitorInfo> = monitors
            .iter()
            .filter(|m| m.attached)
            .filter(|m| {
                if let Some(ref tk) = target_lc {
                    m.monitor_key.eq_ignore_ascii_case(tk) || m.device_name.eq_ignore_ascii_case(tk)
                } else {
                    true
                }
            })
            .collect();

        if active.is_empty() {
            return Err(AppError::NotFound(if is_single {
                "该显示器当前处于关闭状态，无法在屏幕上弹出标识".into()
            } else {
                "未检测到活跃显示器".into()
            }));
        }

        let mut rect_map: HashMap<String, RECT> = HashMap::new();
        unsafe {
            let _ = EnumDisplayMonitors(
                HDC::default(),
                None,
                Some(collect_work_rects_cb),
                LPARAM(&mut rect_map as *mut _ as isize),
            );
        }

        // Group cloned monitors sharing the same GDI device rect into one combined badge (`1 | 2`).
        let mut by_dev: Vec<(String, Vec<&MonitorInfo>)> = Vec::new();
        for m in active {
            let dk = m.device_name.to_ascii_lowercase();
            if let Some((_, list)) = by_dev.iter_mut().find(|(k, _)| k == &dk) {
                list.push(m);
            } else {
                by_dev.push((dk, vec![m]));
            }
        }

        struct PendingBadge {
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            data: BadgePaintData,
        }

        let mut pending = Vec::new();
        for (dk, group) in by_dev {
            let first = group[0];
            let rc = rect_map.get(&dk).copied().unwrap_or(RECT {
                left: first.pos_x,
                top: first.pos_y,
                right: first.pos_x + first.width.max(800) as i32,
                bottom: first.pos_y + first.height.max(600) as i32,
            });
            let mw = (rc.right - rc.left).max(640);
            let mh = (rc.bottom - rc.top).max(480);
            let short_side = mw.min(mh);

            let (w, h) = if is_single {
                let bh = (short_side / 5).clamp(176, 300);
                let bw = ((bh * 215) / 100).min(mw - 48).max(320);
                (bw, bh)
            } else {
                let bh = (short_side * 15 / 100).clamp(138, 250);
                let bw = ((bh * 220) / 100).min(mw - 48).max(290);
                (bw, bh)
            };

            let margin = (short_side / 28).clamp(28, 72);
            let (x, y) = if is_single {
                (rc.left + (mw - w) / 2, rc.top + (mh - h) / 2)
            } else {
                // Bottom-left corner, matching Windows 11 Settings -> 标识
                (rc.left + margin, rc.bottom - h - margin)
            };

            let big_label = group
                .iter()
                .map(|m| m.display_number.to_string())
                .collect::<Vec<_>>()
                .join("|");
            let is_primary = group.iter().any(|m| m.is_primary);
            let title = if group.len() > 1 {
                format!("复制屏 · {}", first.friendly_name)
            } else {
                first.friendly_name.clone()
            };
            let mut sub_parts = Vec::new();
            if is_primary {
                sub_parts.push("主屏".to_string());
            }
            if first.width > 0 && first.height > 0 {
                if first.refresh_hz > 0 {
                    sub_parts.push(format!("{}×{} @ {}Hz", first.width, first.height, first.refresh_hz));
                } else {
                    sub_parts.push(format!("{}×{}", first.width, first.height));
                }
            }
            if !first.output_tech.is_empty() && !title.contains(&first.output_tech) {
                sub_parts.push(first.output_tech.clone());
            }

            pending.push(PendingBadge {
                x,
                y,
                w,
                h,
                data: BadgePaintData {
                    big_label,
                    title,
                    subtitle: sub_parts.join(" · "),
                    is_primary,
                    is_single_focus: is_single,
                },
            });
        }

        let count = pending.len();
        let clamped_ms = duration_ms.clamp(1000, 8000) as u64;
        let my_gen = IDENTIFY_GEN.fetch_add(1, Ordering::SeqCst) + 1;

        std::thread::Builder::new()
            .name("windeck-disp-id".into())
            .spawn(move || {
                if !ensure_overlay_class() {
                    return;
                }
                let class_name = to_wide("WinDeckDisplayIdentifyBadge");
                let empty_title = to_wide("");
                let ex_style = WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TRANSPARENT
                    | WS_EX_NOACTIVATE
                    | WS_EX_LAYERED;
                let style = WS_POPUP;

                let mut hwnds = Vec::with_capacity(pending.len());
                for item in pending {
                    unsafe {
                        let Ok(hwnd) = CreateWindowExW(
                            ex_style,
                            PCWSTR(class_name.as_ptr()),
                            PCWSTR(empty_title.as_ptr()),
                            style,
                            item.x,
                            item.y,
                            item.w,
                            item.h,
                            None,
                            None,
                            HINSTANCE::default(),
                            None,
                        ) else {
                            continue;
                        };
                        let boxed = Box::into_raw(Box::new(item.data));
                        SetWindowLongPtrW(hwnd, GWLP_USERDATA, boxed as isize);
                        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 238, LWA_ALPHA);
                        let corner = (item.h / 5).clamp(18, 36);
                        let rgn = CreateRoundRectRgn(0, 0, item.w + 1, item.h + 1, corner, corner);
                        if !rgn.is_invalid() && SetWindowRgn(hwnd, rgn, true) == 0 {
                            let _ = DeleteObject(rgn);
                        }
                        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                        let _ = UpdateWindow(hwnd);
                        hwnds.push(hwnd);
                    }
                }

                if hwnds.is_empty() {
                    return;
                }

                let deadline = Instant::now() + Duration::from_millis(clamped_ms);
                let mut msg = MSG::default();
                while Instant::now() < deadline && IDENTIFY_GEN.load(Ordering::SeqCst) == my_gen {
                    unsafe {
                        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                            let _ = TranslateMessage(&msg);
                            let _ = DispatchMessageW(&msg);
                        }
                    }
                    std::thread::sleep(Duration::from_millis(35));
                }

                for hwnd in hwnds {
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                }
                unsafe {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        let _ = DispatchMessageW(&msg);
                    }
                }
            })
            .map_err(|e| AppError::System(format!("启动屏幕标识浮层线程失败: {e}")))?;

        Ok(count)
    }
}

#[cfg(windows)]
pub use win_impl::{
    apply_ccd_layout, apply_ccd_layout_with_persist, query_ccd_records, show_identify_overlays,
    CcdDisplayRecord,
};

#[cfg(not(windows))]
pub fn apply_ccd_layout_with_persist(
    _entries: &[DisplayPresetEntry],
    _persist: bool,
) -> AppResult<ApplyLayoutOutcome> {
    Err(AppError::System("仅支持 Windows".into()))
}

#[cfg(not(windows))]
pub fn apply_ccd_layout(_entries: &[DisplayPresetEntry]) -> AppResult<ApplyLayoutOutcome> {
    Err(AppError::System("仅支持 Windows".into()))
}

#[cfg(not(windows))]
pub fn show_identify_overlays(
    _monitors: &[MonitorInfo],
    _target_key: Option<&str>,
    _duration_ms: u32,
) -> AppResult<usize> {
    Err(AppError::System("仅支持 Windows".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::DisplayLayoutPreset;

    fn sample_entry(
        name: &str,
        dev: &str,
        path: &str,
        x: i32,
        y: i32,
        w: u32,
        h: u32,
        primary: bool,
        enabled: bool,
    ) -> DisplayPresetEntry {
        DisplayPresetEntry {
            device_name: dev.into(),
            friendly_name: name.into(),
            width: w,
            height: h,
            refresh_hz: 60,
            pos_x: x,
            pos_y: y,
            is_primary: primary,
            monitor_key: compute_monitor_key(path, "", 0, dev),
            monitor_device_path: path.into(),
            adapter_device_path: String::new(),
            target_id: 0,
            source_id: 0,
            edid_name: name.into(),
            output_tech: "DP".into(),
            display_number: 0,
            enabled,
            refresh_num: 60,
            refresh_den: 1,
            rotation: 0,
            scaling: 1,
            scan_line_ordering: 1,
            is_virtual: false,
            clone_group: None,
            target_signal: None,
        }
    }

    fn sample_monitor(
        name: &str,
        tech: &str,
        adapter: &str,
        path: &str,
        dev: &str,
        x: i32,
        y: i32,
        primary: bool,
        attached: bool,
    ) -> MonitorInfo {
        MonitorInfo {
            monitor_key: compute_monitor_key(path, "", 0, dev),
            display_number: 0,
            device_name: dev.into(),
            friendly_name: name.into(),
            edid_name: name.into(),
            output_tech: tech.into(),
            monitor_device_path: path.into(),
            adapter_device_path: String::new(),
            target_id: 1,
            source_id: 0,
            adapter_name: adapter.into(),
            is_virtual: false,
            virtual_hint: None,
            is_primary: primary,
            attached,
            width: 1920,
            height: 1080,
            refresh_hz: 100,
            refresh_num: 100,
            refresh_den: 1,
            rotation: 0,
            scaling: 1,
            scan_line_ordering: 1,
            preferred_width: 1920,
            preferred_height: 1080,
            clone_group: None,
            target_signal: None,
            pos_x: x,
            pos_y: y,
            available_modes: vec![],
            ddc_supported: false,
            brightness: None,
            brightness_min: 0,
            brightness_max: 100,
            contrast: None,
            contrast_min: 0,
            contrast_max: 100,
        }
    }

    #[test]
    fn normalize_origin_preserves_relative_offsets_when_primary_changes() {
        let mut entries = vec![
            sample_entry("Main", r"\\.\DISPLAY1", "p1", 0, 0, 3840, 2160, false, false),
            sample_entry("Top", r"\\.\DISPLAY6", "p4", 978, -1080, 1920, 1080, true, true),
            sample_entry("Right", r"\\.\DISPLAY2", "p2", 3840, 0, 1920, 1080, false, true),
        ];
        normalize_primary_origin(&mut entries);
        assert!(!entries[0].is_primary);
        assert!(entries[1].is_primary);
        assert_eq!((entries[1].pos_x, entries[1].pos_y), (0, 0));
        // Relative delta from Top(978, -1080) to Right(3840, 0) must stay (2862, 1080).
        assert_eq!((entries[2].pos_x, entries[2].pos_y), (2862, 1080));
    }

    #[test]
    fn duplicate_model_monitors_match_by_hardware_path_even_when_gdi_swaps() {
        let e_nv = sample_entry(
            "P27FBB-RA",
            r"\\.\DISPLAY3",
            r"\\?\DISPLAY#XMIB006#5&36a8c659&0&UID8453#{guid}",
            -1920,
            1080,
            1920,
            1080,
            false,
            true,
        );
        let e_intel = sample_entry(
            "P27FBB-RA",
            r"\\.\DISPLAY5",
            r"\\?\DISPLAY#XMIB006#4&26401a7e&0&UID32823#{guid}",
            3840,
            1080,
            1920,
            1080,
            false,
            true,
        );
        // Simulate GDI device names swapping after reboot/disable.
        let candidates = vec![
            MatchCandidate {
                monitor_device_path: r"\\?\DISPLAY#XMIB006#4&26401a7e&0&UID32823#{guid}".into(),
                adapter_device_path: "intel".into(),
                target_id: 32823,
                device_name: r"\\.\DISPLAY3".into(),
            },
            MatchCandidate {
                monitor_device_path: r"\\?\DISPLAY#XMIB006#5&36a8c659&0&UID8453#{guid}".into(),
                adapter_device_path: "nvidia".into(),
                target_id: 8453,
                device_name: r"\\.\DISPLAY5".into(),
            },
        ];
        let mut used = HashSet::new();
        let idx_nv = match_saved_entry_index(&e_nv, &candidates, &used).unwrap();
        used.insert(idx_nv);
        let idx_intel = match_saved_entry_index(&e_intel, &candidates, &used).unwrap();
        assert_eq!(idx_nv, 1);
        assert_eq!(idx_intel, 0);
    }

    #[test]
    fn disambiguate_appends_connector_for_identical_models() {
        let mut mons = vec![
            sample_monitor("P27FBB-RA", "DP", "NVIDIA RTX 5060", "p1", r"\\.\DISPLAY3", -1920, 1080, false, true),
            sample_monitor("P27FBB-RA", "HDMI", "Intel Graphics", "p2", r"\\.\DISPLAY5", 3840, 1080, false, true),
            sample_monitor("U32N10", "DP", "NVIDIA RTX 5060", "p3", r"\\.\DISPLAY1", 0, 0, true, true),
        ];
        disambiguate_monitor_names(&mut mons);
        assert_eq!(mons[0].friendly_name, "P27FBB-RA（DP）");
        assert_eq!(mons[1].friendly_name, "P27FBB-RA（HDMI）");
        assert_eq!(mons[2].friendly_name, "U32N10");
    }

    #[test]
    fn legacy_v1_preset_json_deserializes_with_enabled_true() {
        let legacy = r#"[{
            "id":"old-1",
            "name":"旧预设",
            "description":"主屏 3840×2160@60Hz",
            "createdAt":"2026-01-01T00:00:00Z",
            "monitors":[{
                "deviceName":"\\\\.\\DISPLAY1",
                "friendlyName":"屏幕 1",
                "width":3840,
                "height":2160,
                "refreshHz":60,
                "posX":0,
                "posY":0,
                "isPrimary":true
            }]
        }]"#;
        let parsed: Vec<DisplayLayoutPreset> = serde_json::from_str(legacy).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].schema_version, 0);
        assert!(parsed[0].monitors[0].enabled);
        assert_eq!(parsed[0].monitors[0].rotation, 0);
    }

    #[test]
    fn subset_preset_keeps_checked_and_marks_unchecked_disabled() {
        let mons = vec![
            sample_monitor("U32N10", "DP", "NVIDIA", "p1", r"\\.\DISPLAY1", 0, 0, true, true),
            sample_monitor("Left", "DP", "NVIDIA", "p2", r"\\.\DISPLAY3", -1920, 1080, false, true),
            sample_monitor("Top", "DP", "Intel", "p4", r"\\.\DISPLAY6", 978, -1080, false, true),
        ];
        let selected: HashSet<String> = ["p1".into(), "p4".into()].into_iter().collect();
        let entries = build_subset_preset_entries(&mons, &HashMap::new(), &selected, Some("p1")).unwrap();
        assert_eq!(entries.iter().filter(|e| e.enabled).count(), 2);
        assert_eq!(entries.iter().filter(|e| !e.enabled).count(), 1);
        assert_eq!(entries[2].pos_x, 978);
        assert_eq!(entries[2].pos_y, -1080);
        assert_eq!(format_preset_summary(&entries), "开 2 屏 · 关 1 屏 · 主屏 U32N10 1920×1080@100Hz");
    }
}
