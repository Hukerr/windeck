//! Pure-Rust wireless peripheral battery reader & optional low-battery alert guard.
//!
//! Combines native Windows Bluetooth (`cfgmgr32.dll` `DEVPKEY_Bluetooth_Battery`, merged by
//! `DEVPKEY_Device_ContainerId`) with read-only 2.4G / USB HID probes (`wireless_hid.rs`:
//! Logitech HID++ 1.0/2.0, Razer HyperSpeed, XInput, Sony DualSense/DS4, standard HID battery).
//! Zero Tauri framework imports, zero external crates, zero kernel drivers, zero background wakeups
//! when disabled (`Condvar` parked).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Local, TimeZone, Utc};
use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::core::error::AppResult;
use crate::core::store::Store;
use crate::core::types::{
    BluetoothAlertEvent, BluetoothDeviceInfo, BluetoothGuardConfig, BluetoothGuardStatus,
    BluetoothGuardTick,
};
use crate::core::wireless_hid;

pub const BT_GUARD_CONFIG_KEY: &str = "bt_guard_config";
pub const BT_GUARD_EVENTS_KEY: &str = "bt_guard_events";
const BT_LAST_CACHE_KEY: &str = "bt_last_battery_cache";

const MAX_EVENTS: usize = 25;
const MAX_IGNORED: usize = 64;
const MAX_HIDDEN: usize = 128;
const MAX_CACHE_ENTRIES: usize = 64;
const ALERT_COOLDOWN_SECS: u64 = 30 * 60;
const HYSTERESIS_RECOVERY_PCT: u8 = 10;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CachedBattery {
    #[serde(default)]
    battery_percent: u8,
    #[serde(default)]
    seen_at: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    rechargeable: Option<bool>,
}

pub type BluetoothTickCallback = Arc<dyn Fn(&BluetoothGuardTick) + Send + Sync + 'static>;

fn sanitize_id_list(ids: Vec<String>, max_len: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for id in ids {
        let s = id.trim().to_ascii_lowercase();
        if s.is_empty() || s.len() > 128 || s.chars().any(char::is_control) {
            continue;
        }
        if seen.insert(s.clone()) {
            out.push(s);
            if out.len() >= max_len {
                break;
            }
        }
    }
    out
}

pub fn sanitize_config(mut cfg: BluetoothGuardConfig) -> BluetoothGuardConfig {
    cfg.interval_secs = cfg.interval_secs.clamp(60, 1_800);
    cfg.low_threshold_pct = cfg.low_threshold_pct.clamp(5, 50);
    cfg.ignored_ids = sanitize_id_list(cfg.ignored_ids, MAX_IGNORED);
    cfg.hidden_ids = sanitize_id_list(cfg.hidden_ids, MAX_HIDDEN);
    let hidden_set: HashSet<&str> = cfg.hidden_ids.iter().map(String::as_str).collect();
    let mut labels = HashMap::new();
    for (k, v) in cfg.hidden_labels {
        let lk = k.trim().to_ascii_lowercase();
        if !hidden_set.contains(lk.as_str()) {
            continue;
        }
        let cleaned: String = v
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(96)
            .collect();
        if !cleaned.is_empty() {
            labels.insert(lk, cleaned);
        }
    }
    cfg.hidden_labels = labels;
    cfg
}

fn filter_hidden_devices(devices: &mut Vec<BluetoothDeviceInfo>, hidden_ids: &[String]) {
    if hidden_ids.is_empty() {
        return;
    }
    let hidden_set: HashSet<&str> = hidden_ids.iter().map(String::as_str).collect();
    devices.retain(|d| !hidden_set.contains(d.id.to_ascii_lowercase().as_str()));
}

fn purge_hidden_cache(cache: &mut HashMap<String, CachedBattery>, hidden_ids: &[String]) -> bool {
    if hidden_ids.is_empty() || cache.is_empty() {
        return false;
    }
    let hidden_set: HashSet<&str> = hidden_ids.iter().map(String::as_str).collect();
    let before = cache.len();
    cache.retain(|k, _| !hidden_set.contains(k.to_ascii_lowercase().as_str()));
    cache.len() != before
}

pub fn load_config(store: &Store) -> BluetoothGuardConfig {
    store
        .get_kv(BT_GUARD_CONFIG_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<BluetoothGuardConfig>(&raw).ok())
        .map(sanitize_config)
        .unwrap_or_default()
}

pub fn save_config_to_store(
    store: &Store,
    cfg: BluetoothGuardConfig,
) -> AppResult<BluetoothGuardConfig> {
    let clean = sanitize_config(cfg);
    store.set_kv(BT_GUARD_CONFIG_KEY, &serde_json::to_string(&clean)?)?;
    Ok(clean)
}

fn load_events(store: &Store) -> Vec<BluetoothAlertEvent> {
    let mut list: Vec<BluetoothAlertEvent> = store
        .get_kv(BT_GUARD_EVENTS_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<BluetoothAlertEvent>>(&raw).ok())
        .unwrap_or_default();
    list.truncate(MAX_EVENTS);
    list
}

fn persist_events(store: &Store, events: &[BluetoothAlertEvent]) {
    if let Ok(raw) = serde_json::to_string(events) {
        let _ = store.set_kv(BT_GUARD_EVENTS_KEY, &raw);
    }
}

fn load_battery_cache(store: &Store) -> HashMap<String, CachedBattery> {
    store
        .get_kv(BT_LAST_CACHE_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<HashMap<String, CachedBattery>>(&raw).ok())
        .unwrap_or_default()
}

fn persist_battery_cache(store: &Store, cache: &HashMap<String, CachedBattery>) {
    if let Ok(raw) = serde_json::to_string(cache) {
        let _ = store.set_kv(BT_LAST_CACHE_KEY, &raw);
    }
}

fn transport_alert_label(transport: &str) -> &'static str {
    match transport {
        "2.4g" => "2.4G 外设",
        "xinput" => "无线手柄",
        "usb" => "USB 外设",
        _ => "蓝牙设备",
    }
}

fn apply_battery_cache(
    devices: &mut [BluetoothDeviceInfo],
    cache: &mut HashMap<String, CachedBattery>,
    now_stamp: &str,
    low_threshold_pct: u8,
) -> bool {
    let mut dirty = false;
    for d in devices.iter_mut() {
        if d.transport == "bluetooth" || d.transport == "ble" {
            continue;
        }
        let is_charging = d.charging_status == "charging" || d.charging_status == "full";
        if d.connected {
            if let Some(pct) = d.battery_percent {
                let entry = CachedBattery {
                    battery_percent: pct,
                    seen_at: now_stamp.to_string(),
                    name: d.name.clone(),
                    rechargeable: d.rechargeable,
                };
                let changed = cache.get(&d.id).map_or(true, |prev| {
                    prev.battery_percent != entry.battery_percent
                        || prev.name != entry.name
                        || prev.rechargeable != entry.rechargeable
                });
                if changed {
                    if cache.len() >= MAX_CACHE_ENTRIES && !cache.contains_key(&d.id) {
                        if let Some(old_k) = cache.keys().next().cloned() {
                            cache.remove(&old_k);
                        }
                    }
                    cache.insert(d.id.clone(), entry);
                    dirty = true;
                }
                d.last_connected = Some(now_stamp.to_string());
            } else if is_charging {
                if let Some(prev) = cache.get(&d.id) {
                    d.battery_percent = Some(prev.battery_percent);
                    d.last_connected = Some(prev.seen_at.clone());
                    d.is_low = false;
                }
            }
        } else if d.battery_percent.is_none() {
            if let Some(prev) = cache.get(&d.id) {
                d.battery_percent = Some(prev.battery_percent);
                d.last_connected = Some(prev.seen_at.clone());
                if d.rechargeable.is_none() {
                    d.rechargeable = prev.rechargeable;
                }
                if !prev.name.is_empty() && prev.name.len() > d.name.len() {
                    d.name = prev.name.clone();
                }
                d.is_low = !is_charging && prev.battery_percent <= low_threshold_pct;
            }
        }
    }
    dirty
}

/// Strips redundant Windows Bluetooth profile suffixes from secondary DevNode names.
pub fn clean_bt_device_name(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    for suffix in [
        " Hands-Free AG Audio",
        " Hands-Free AG",
        " Hands-Free",
        " Avrcp Transport",
        " Stereo",
        " Find My",
        " Battery Service",
        " Bluetooth LE Device",
    ] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            if !stripped.trim().is_empty() {
                s = stripped.trim().to_string();
            }
        }
    }
    s
}

/// Infers a coarse peripheral category from device name & PnP class hints.
pub fn infer_bt_kind(name: &str, class_hint: &str) -> &'static str {
    let n = name.to_ascii_lowercase();
    let c = class_hint.to_ascii_lowercase();
    if n.contains("mouse")
        || n.contains("鼠标")
        || n.contains("mx master")
        || n.contains("mx anywhere")
        || n.contains("g304")
        || n.contains("g305")
        || n.contains("g502")
        || n.contains("g703")
        || n.contains("g903")
        || n.contains("g pro")
        || n.contains("superlight")
        || n.contains("viper")
        || n.contains("deathadder")
        || n.contains("basilisk")
        || n.contains("orochi")
        || c == "mouse"
    {
        "mouse"
    } else if n.contains("keyboard")
        || n.contains("keychron")
        || n.contains("hhkb")
        || n.contains("nuphy")
        || n.contains("键盘")
        || c == "keyboard"
    {
        "keyboard"
    } else if n.contains("xbox")
        || n.contains("dualsense")
        || n.contains("dualshock")
        || n.contains("controller")
        || n.contains("pro controller")
        || n.contains("gamepad")
        || n.contains("8bitdo")
        || n.contains("手柄")
    {
        "gamepad"
    } else if n.contains("iphone")
        || n.contains("ipad")
        || n.contains("pixel")
        || n.contains("galaxy")
        || n.contains("xiaomi")
        || n.contains("huawei")
        || n.contains("oppo")
        || n.contains("vivo")
        || n.contains("oneplus")
        || n.contains("phone")
        || n.contains("手机")
    {
        "phone"
    } else if n.contains("airpods")
        || n.contains("buds")
        || n.contains("headphone")
        || n.contains("headset")
        || n.contains("earbud")
        || n.contains("earphone")
        || n.contains("speaker")
        || n.contains("wh-1000")
        || n.contains("wf-1000")
        || n.contains("bose")
        || n.contains("jbl")
        || n.contains("sony")
        || n.contains("beats")
        || n.contains("sennheiser")
        || n.contains("philips")
        || n.contains("marshall")
        || n.contains("hands-free")
        || n.contains("耳机")
        || n.contains("音箱")
        || c == "media"
        || c == "audioendpoint"
    {
        "audio"
    } else {
        "other"
    }
}

/// Converts a Windows FILETIME (100-ns ticks since 1601-01-01 UTC) to local formatted time.
pub fn format_filetime_local(ft_100ns: u64) -> Option<String> {
    const EPOCH_DIFF: u64 = 116_444_736_000_000_000;
    if ft_100ns <= EPOCH_DIFF {
        return None;
    }
    let unix_secs = ((ft_100ns - EPOCH_DIFF) / 10_000_000) as i64;
    let dt = Utc.timestamp_opt(unix_secs, 0).single()?;
    Some(dt.with_timezone(&Local).format("%m-%d %H:%M").to_string())
}

#[derive(Debug, Default)]
struct RawNode {
    container_id: String,
    instance_id: String,
    is_primary_dev: bool,
    is_ble: bool,
    name: String,
    class_name: String,
    connected: Option<bool>,
    battery: Option<u8>,
    last_connected_ft: Option<u64>,
}

fn is_generic_bt_service_name(name: &str) -> bool {
    let l = name.trim().to_ascii_lowercase();
    l.is_empty()
        || l.starts_with("bluetooth ")
        || l.starts_with("microsoft bluetooth")
        || l.starts_with("generic access")
        || l.starts_with("generic attribute")
        || l.starts_with("device information")
        || l == "bluetooth"
        || l == "avrcp transport"
        || l == "hid-compliant consumer control device"
        || l == "hid-compliant mouse"
        || l == "hid keyboard device"
        || l.starts_with("符合 hid")
        || l.starts_with("标准串行")
        || l.starts_with("服务发现")
}

fn merge_nodes(nodes: Vec<RawNode>, cfg: &BluetoothGuardConfig) -> Vec<BluetoothDeviceInfo> {
    let ignored: HashSet<&str> = cfg.ignored_ids.iter().map(String::as_str).collect();

    struct Acc {
        id: String,
        best_name: String,
        best_name_prio: u8,
        class_hint: String,
        has_primary: bool,
        is_ble: bool,
        connected: bool,
        battery: Option<u8>,
        last_ft: Option<u64>,
    }

    let mut map: HashMap<String, Acc> = HashMap::new();
    for n in nodes {
        if n.container_id.is_empty()
            || n.container_id == "00000000-0000-0000-0000-000000000000"
        {
            continue;
        }
        let key = n.container_id.to_ascii_lowercase();
        let acc = map.entry(key.clone()).or_insert_with(|| Acc {
            id: key,
            best_name: String::new(),
            best_name_prio: 0,
            class_hint: String::new(),
            has_primary: false,
            is_ble: false,
            connected: false,
            battery: None,
            last_ft: None,
        });

        acc.has_primary |= n.is_primary_dev;
        acc.is_ble |= n.is_ble;
        if n.connected == Some(true) {
            acc.connected = true;
        }
        if let Some(b) = n.battery.filter(|&v| v <= 100) {
            acc.battery = Some(match acc.battery {
                Some(prev) => prev.min(b),
                None => b,
            });
        }
        if let Some(ft) = n.last_connected_ft {
            acc.last_ft = Some(acc.last_ft.map_or(ft, |p| p.max(ft)));
        }
        if matches!(
            n.class_name.to_ascii_lowercase().as_str(),
            "mouse" | "keyboard" | "media" | "audioendpoint"
        ) || acc.class_hint.is_empty()
        {
            acc.class_hint = n.class_name.clone();
        }

        let cleaned = clean_bt_device_name(&n.name);
        if !cleaned.is_empty() && !is_generic_bt_service_name(&cleaned) {
            let prio = if n.is_primary_dev {
                3
            } else if n.battery.is_some() {
                2
            } else {
                1
            };
            if prio > acc.best_name_prio
                || (prio == acc.best_name_prio && cleaned.len() < acc.best_name.len())
            {
                acc.best_name = cleaned;
                acc.best_name_prio = prio;
            }
        }
        let _ = n.instance_id;
    }

    let threshold = cfg.low_threshold_pct as u8;
    let mut out: Vec<BluetoothDeviceInfo> = map
        .into_values()
        .filter(|a| (a.has_primary || a.battery.is_some()) && !a.best_name.is_empty())
        .map(|a| {
            let is_low = a.battery.is_some_and(|b| b <= threshold);
            let is_ignored = ignored.contains(a.id.as_str());
            let kind = infer_bt_kind(&a.best_name, &a.class_hint).to_string();
            BluetoothDeviceInfo {
                id: a.id,
                name: a.best_name,
                kind,
                connected: a.connected,
                battery_percent: a.battery,
                is_ble: a.is_ble,
                last_connected: a.last_ft.and_then(format_filetime_local),
                is_low,
                ignored: is_ignored,
                transport: if a.is_ble { "ble" } else { "bluetooth" }.to_string(),
                protocol: if a.is_ble {
                    "Win32 BLE GATT"
                } else {
                    "Win32 Bluetooth"
                }
                .to_string(),
                charging_status: "unknown".to_string(),
                rechargeable: None,
                voltage_mv: None,
                is_approximate: false,
                vid_pid: None,
                battery_note: None,
            }
        })
        .collect();

    out.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| b.battery_percent.is_some().cmp(&a.battery_percent.is_some()))
            .then_with(|| {
                a.battery_percent
                    .unwrap_or(200)
                    .cmp(&b.battery_percent.unwrap_or(200))
            })
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    out
}

/// Evaluates whether a device should emit a low-battery alert given cooldown & hysteresis state.
pub fn should_fire_low_alert(
    battery: u8,
    connected: bool,
    ignored: bool,
    cfg: &BluetoothGuardConfig,
    prev_state: Option<(Instant, u8)>,
    now: Instant,
) -> bool {
    if ignored {
        return false;
    }
    if cfg.only_connected && !connected {
        return false;
    }
    let thresh = cfg.low_threshold_pct as u8;
    if battery > thresh {
        return false;
    }
    match prev_state {
        None => true,
        Some((last_at, last_bat)) => {
            // Re-alert if battery dropped significantly further (>= 5%) after at least 2 min,
            // or if cooldown elapsed.
            let elapsed = now.duration_since(last_at).as_secs();
            elapsed >= ALERT_COOLDOWN_SECS
                || (elapsed >= 120 && battery.saturating_add(5) <= last_bat)
        }
    }
}

#[cfg(windows)]
mod win_bt {
    use super::*;
    use std::ffi::c_void;
    use windows::core::GUID;

    const CM_GETIDLIST_FILTER_PRESENT: u32 = 0x0000_0100;
    const CR_SUCCESS: u32 = 0;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct DevPropKey {
        fmtid: GUID,
        pid: u32,
    }

    const DEVPKEY_BT_BATTERY: DevPropKey = DevPropKey {
        fmtid: GUID::from_u128(0x104EA319_6EE2_4701_BD47_8DDBF425BBE5),
        pid: 2,
    };
    const DEVPKEY_DEVICE_FRIENDLY_NAME: DevPropKey = DevPropKey {
        fmtid: GUID::from_u128(0xA45C254E_DF1C_4EFD_8020_67D146A850E0),
        pid: 14,
    };
    const DEVPKEY_DEVICE_DESC: DevPropKey = DevPropKey {
        fmtid: GUID::from_u128(0xA45C254E_DF1C_4EFD_8020_67D146A850E0),
        pid: 2,
    };
    const DEVPKEY_DEVICE_CLASS: DevPropKey = DevPropKey {
        fmtid: GUID::from_u128(0xA45C254E_DF1C_4EFD_8020_67D146A850E0),
        pid: 9,
    };
    const DEVPKEY_DEVICE_IS_CONNECTED: DevPropKey = DevPropKey {
        fmtid: GUID::from_u128(0x83DA6326_97A6_4088_9453_A1923F573B29),
        pid: 15,
    };
    const DEVPKEY_DEVICE_CONTAINER_ID: DevPropKey = DevPropKey {
        fmtid: GUID::from_u128(0x8C7ED206_3F8A_4827_B3AB_AE9E1FAEFC6C),
        pid: 2,
    };
    const DEVPKEY_BT_LAST_CONNECTED: DevPropKey = DevPropKey {
        fmtid: GUID::from_u128(0x2BD67D8B_8BEB_48D5_87E0_6CDA3428040A),
        pid: 11,
    };

    #[link(name = "cfgmgr32")]
    extern "system" {
        fn CM_Get_Device_ID_List_SizeW(pul_len: *mut u32, psz_filter: *const u16, ul_flags: u32) -> u32;
        fn CM_Get_Device_ID_ListW(
            psz_filter: *const u16,
            buffer: *mut u16,
            buffer_len: u32,
            ul_flags: u32,
        ) -> u32;
        fn CM_Locate_DevNodeW(pdn_dev_inst: *mut u32, p_device_id: *const u16, ul_flags: u32) -> u32;
        fn CM_Get_DevNode_PropertyW(
            dn_dev_inst: u32,
            property_key: *const DevPropKey,
            property_type: *mut u32,
            property_buffer: *mut c_void,
            property_buffer_size: *mut u32,
            ul_flags: u32,
        ) -> u32;
    }

    fn prop_string(dn: u32, key: &DevPropKey) -> Option<String> {
        let mut ptype = 0u32;
        let mut buf = [0u16; 256];
        let mut sz = (buf.len() * 2) as u32;
        let cr = unsafe {
            CM_Get_DevNode_PropertyW(
                dn,
                key,
                &mut ptype,
                buf.as_mut_ptr().cast::<c_void>(),
                &mut sz,
                0,
            )
        };
        if cr != CR_SUCCESS || sz < 2 {
            return None;
        }
        let chars = ((sz as usize) / 2).min(buf.len());
        let end = buf[..chars].iter().position(|&c| c == 0).unwrap_or(chars);
        let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }

    fn prop_guid(dn: u32, key: &DevPropKey) -> Option<String> {
        let mut ptype = 0u32;
        let mut raw = [0u8; 16];
        let mut sz = 16u32;
        let cr = unsafe {
            CM_Get_DevNode_PropertyW(
                dn,
                key,
                &mut ptype,
                raw.as_mut_ptr().cast::<c_void>(),
                &mut sz,
                0,
            )
        };
        if cr != CR_SUCCESS || sz != 16 {
            return None;
        }
        Some(Uuid::from_bytes_le(raw).to_string())
    }

    fn prop_u8(dn: u32, key: &DevPropKey) -> Option<u8> {
        let mut ptype = 0u32;
        let mut val = 0u8;
        let mut sz = 1u32;
        let cr = unsafe {
            CM_Get_DevNode_PropertyW(
                dn,
                key,
                &mut ptype,
                (&mut val as *mut u8).cast::<c_void>(),
                &mut sz,
                0,
            )
        };
        if cr == CR_SUCCESS && sz == 1 {
            Some(val)
        } else {
            None
        }
    }

    fn prop_bool(dn: u32, key: &DevPropKey) -> Option<bool> {
        prop_u8(dn, key).map(|v| v != 0)
    }

    fn prop_u64(dn: u32, key: &DevPropKey) -> Option<u64> {
        let mut ptype = 0u32;
        let mut val = 0u64;
        let mut sz = 8u32;
        let cr = unsafe {
            CM_Get_DevNode_PropertyW(
                dn,
                key,
                &mut ptype,
                (&mut val as *mut u64).cast::<c_void>(),
                &mut sz,
                0,
            )
        };
        if cr == CR_SUCCESS && sz == 8 {
            Some(val)
        } else {
            None
        }
    }

    pub fn scan_raw_nodes() -> Vec<RawNode> {
        let mut len = 0u32;
        let cr = unsafe {
            CM_Get_Device_ID_List_SizeW(&mut len, std::ptr::null(), CM_GETIDLIST_FILTER_PRESENT)
        };
        if cr != CR_SUCCESS || len == 0 || len > 4_000_000 {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize];
        let cr2 = unsafe {
            CM_Get_Device_ID_ListW(
                std::ptr::null(),
                buf.as_mut_ptr(),
                len,
                CM_GETIDLIST_FILTER_PRESENT,
            )
        };
        if cr2 != CR_SUCCESS {
            return Vec::new();
        }

        let mut out = Vec::new();
        for slice in buf.split(|&c| c == 0) {
            if slice.is_empty() {
                continue;
            }
            let id = String::from_utf16_lossy(slice);
            let upper = id.to_ascii_uppercase();
            let is_bt = upper.starts_with("BTHENUM\\")
                || upper.starts_with("BTHLE\\")
                || upper.starts_with("BTHLEDEVICE\\");
            if !is_bt {
                continue;
            }
            let mut wide = Vec::with_capacity(slice.len() + 1);
            wide.extend_from_slice(slice);
            wide.push(0);
            let mut dn = 0u32;
            if unsafe { CM_Locate_DevNodeW(&mut dn, wide.as_ptr(), 0) } != CR_SUCCESS {
                continue;
            }
            let Some(container_id) = prop_guid(dn, &DEVPKEY_DEVICE_CONTAINER_ID) else {
                continue;
            };
            let is_primary_dev =
                upper.starts_with("BTHENUM\\DEV_") || upper.starts_with("BTHLE\\DEV_");
            let is_ble = upper.starts_with("BTHLE\\") || upper.starts_with("BTHLEDEVICE\\");
            let battery = prop_u8(dn, &DEVPKEY_BT_BATTERY);
            let connected = prop_bool(dn, &DEVPKEY_DEVICE_IS_CONNECTED);
            let name = prop_string(dn, &DEVPKEY_DEVICE_FRIENDLY_NAME)
                .or_else(|| prop_string(dn, &DEVPKEY_DEVICE_DESC))
                .unwrap_or_default();
            let class_name = prop_string(dn, &DEVPKEY_DEVICE_CLASS).unwrap_or_default();
            let last_connected_ft = prop_u64(dn, &DEVPKEY_BT_LAST_CONNECTED);

            out.push(RawNode {
                container_id,
                instance_id: id,
                is_primary_dev,
                is_ble,
                name,
                class_name,
                connected,
                battery,
                last_connected_ft,
            });
        }
        out
    }

    pub fn send_balloon(title: &str, body: &str) {
        let title_s = title.to_string();
        let body_s = body.to_string();
        std::thread::spawn(move || {
            use std::mem::size_of;
            use windows::core::PCWSTR;
            use windows::Win32::Foundation::HWND;
            use windows::Win32::System::LibraryLoader::GetModuleHandleW;
            use windows::Win32::UI::Shell::{
                Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE,
                NOTIFYICONDATAW, NOTIFYICONDATAW_0,
            };
            use windows::Win32::UI::WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, LoadIconW, IDI_WARNING, WINDOW_EX_STYLE,
                WINDOW_STYLE,
            };

            fn copy_u16(dst: &mut [u16], src: &str) {
                if dst.is_empty() {
                    return;
                }
                let mut i = 0usize;
                for unit in src.encode_utf16() {
                    if i + 1 >= dst.len() {
                        break;
                    }
                    dst[i] = unit;
                    i += 1;
                }
                dst[i] = 0;
            }

            let cls: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let hinst = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
            let Ok(hwnd) = (unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    PCWSTR(cls.as_ptr()),
                    PCWSTR::null(),
                    WINDOW_STYLE(0),
                    0,
                    0,
                    0,
                    0,
                    HWND::default(),
                    None,
                    hinst,
                    None,
                )
            }) else {
                return;
            };

            let mut nid = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 0x4254_01,
                uFlags: NIF_ICON | NIF_TIP | NIF_INFO,
                hIcon: unsafe { LoadIconW(None, IDI_WARNING) }.unwrap_or_default(),
                dwInfoFlags: NIIF_WARNING,
                Anonymous: NOTIFYICONDATAW_0 { uTimeout: 8000 },
                ..Default::default()
            };
            copy_u16(&mut nid.szTip, "WinDeck 外设电量提醒");
            copy_u16(&mut nid.szInfoTitle, &title_s);
            copy_u16(&mut nid.szInfo, &body_s);
            unsafe {
                let _ = Shell_NotifyIconW(NIM_ADD, &nid);
            }
            std::thread::sleep(Duration::from_secs(8));
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                let _ = DestroyWindow(hwnd);
            }
        });
    }
}

#[cfg(not(windows))]
mod win_bt {
    use super::*;
    pub fn scan_raw_nodes() -> Vec<RawNode> {
        Vec::new()
    }
    pub fn send_balloon(_title: &str, _body: &str) {}
}

struct GuardState {
    config: BluetoothGuardConfig,
    devices: Vec<BluetoothDeviceInfo>,
    sampled_at: String,
    events: Vec<BluetoothAlertEvent>,
    alerted: HashMap<String, (Instant, u8)>,
    battery_cache: HashMap<String, CachedBattery>,
}

struct Inner {
    store: Arc<Store>,
    state: Mutex<GuardState>,
    cvar: Condvar,
    stop: AtomicBool,
    guard_enabled: AtomicBool,
    panel_active: AtomicBool,
    hotplug_due: AtomicBool,
    hotplug_active: AtomicBool,
    hotplug_hwnd: Mutex<isize>,
    tick_cb: Mutex<Option<BluetoothTickCallback>>,
}

impl Inner {
    fn should_handle_hotplug(&self) -> bool {
        !self.stop.load(Ordering::Acquire)
            && (self.panel_active.load(Ordering::Acquire)
                || self.guard_enabled.load(Ordering::Acquire))
    }
}

fn device_fingerprint(list: &[BluetoothDeviceInfo]) -> Vec<(&str, bool, Option<u8>, &str)> {
    list.iter()
        .map(|d| (d.id.as_str(), d.connected, d.battery_percent, d.charging_status.as_str()))
        .collect()
}

#[cfg(windows)]
mod win_hotplug {
    use super::Inner;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Once};

    use windows::core::{GUID, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        GetWindowLongPtrW, KillTimer, PostMessageW, PostQuitMessage, RegisterClassW, SetTimer,
        SetWindowLongPtrW, TranslateMessage, GWLP_USERDATA, MSG, WINDOW_EX_STYLE, WINDOW_STYLE,
        WM_CLOSE, WM_DESTROY, WM_DEVICECHANGE, WM_NCDESTROY, WM_TIMER, WNDCLASSW,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };

    const DBT_DEVICEARRIVAL: usize = 0x8000;
    const DBT_DEVICEREMOVECOMPLETE: usize = 0x8004;
    const DBT_DEVTYP_DEVICEINTERFACE: u32 = 0x0000_0005;
    const DEVICE_NOTIFY_WINDOW_HANDLE: u32 = 0x0000_0000;
    const TIMER_DEBOUNCE_ID: usize = 1;
    const DEBOUNCE_MS: u32 = 1_200;

    const WATCH_GUIDS: [GUID; 3] = [
        // GUID_DEVINTERFACE_HID
        GUID::from_u128(0x4D1E55B2_F16F_11CF_88CB_001111000030),
        // GUID_DEVINTERFACE_USB_DEVICE
        GUID::from_u128(0xA5DCBF10_6530_11D2_901F_00C04FB951ED),
        // GUID_BTHPORT_DEVICE_INTERFACE
        GUID::from_u128(0x0850302A_B344_4FDA_9BE9_90576B8D46F0),
    ];

    #[repr(C)]
    struct DevBroadcastDeviceInterfaceW {
        dbcc_size: u32,
        dbcc_devicetype: u32,
        dbcc_reserved: u32,
        dbcc_classguid: GUID,
        dbcc_name: [u16; 1],
    }

    const _: () = assert!(size_of::<DevBroadcastDeviceInterfaceW>() == 32);

    #[link(name = "user32")]
    extern "system" {
        fn RegisterDeviceNotificationW(
            h_recipient: *mut c_void,
            notification_filter: *const c_void,
            flags: u32,
        ) -> *mut c_void;
        fn UnregisterDeviceNotification(handle: *mut c_void) -> i32;
    }

    static REG_CLASS: Once = Once::new();

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_DEVICECHANGE => {
                if wparam.0 == DBT_DEVICEARRIVAL || wparam.0 == DBT_DEVICEREMOVECOMPLETE {
                    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Inner;
                    if !ptr.is_null() && (*ptr).should_handle_hotplug() {
                        let _ = SetTimer(hwnd, TIMER_DEBOUNCE_ID, DEBOUNCE_MS, None);
                    }
                }
                LRESULT(1)
            }
            WM_TIMER if wparam.0 == TIMER_DEBOUNCE_ID => {
                let _ = KillTimer(hwnd, TIMER_DEBOUNCE_ID);
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Inner;
                if !ptr.is_null() && (*ptr).should_handle_hotplug() {
                    (*ptr).hotplug_due.store(true, Ordering::Release);
                    (*ptr).cvar.notify_all();
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = KillTimer(hwnd, TIMER_DEBOUNCE_ID);
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            WM_NCDESTROY => {
                let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *const Inner;
                if !ptr.is_null() {
                    drop(Arc::from_raw(ptr));
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    /// Event-driven blocking `GetMessageW` loop (zero CPU & zero wakeups while idle).
    pub fn run_loop(inner: Arc<Inner>) {
        let cls: Vec<u16> = "WinDeckPeripheralHotplugWnd\0".encode_utf16().collect();
        let hinst = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
        REG_CLASS.call_once(|| {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            unsafe {
                let _ = RegisterClassW(&wc);
            }
        });

        let Ok(hwnd) = (unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0),
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                HWND::default(),
                None,
                hinst,
                None,
            )
        }) else {
            return;
        };
        unsafe {
            SetWindowLongPtrW(
                hwnd,
                GWLP_USERDATA,
                Arc::into_raw(inner.clone()) as isize,
            );
        }

        let mut handles: Vec<*mut c_void> = Vec::with_capacity(WATCH_GUIDS.len());
        for g in WATCH_GUIDS {
            let filter = DevBroadcastDeviceInterfaceW {
                dbcc_size: size_of::<DevBroadcastDeviceInterfaceW>() as u32,
                dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE,
                dbcc_reserved: 0,
                dbcc_classguid: g,
                dbcc_name: [0],
            };
            let hnotify = unsafe {
                RegisterDeviceNotificationW(
                    hwnd.0,
                    (&filter as *const DevBroadcastDeviceInterfaceW).cast::<c_void>(),
                    DEVICE_NOTIFY_WINDOW_HANDLE,
                )
            };
            if !hnotify.is_null() {
                handles.push(hnotify);
            }
        }

        // Check `stop` atomically under the `hotplug_hwnd` lock before publishing `hwnd`
        // so `BluetoothGuard::stop()` can never miss the HWND and hang on `join()`.
        {
            let mut hwnd_guard = inner.hotplug_hwnd.lock();
            if inner.stop.load(Ordering::Acquire) {
                drop(hwnd_guard);
                for h in handles {
                    unsafe {
                        let _ = UnregisterDeviceNotification(h);
                    }
                }
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
            *hwnd_guard = hwnd.0 as isize;
        }
        inner
            .hotplug_active
            .store(!handles.is_empty(), Ordering::Release);

        let mut msg = MSG::default();
        while unsafe { GetMessageW(&mut msg, HWND::default(), 0, 0) }.0 > 0 {
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        inner.hotplug_active.store(false, Ordering::Release);
        *inner.hotplug_hwnd.lock() = 0;
        for h in handles {
            unsafe {
                let _ = UnregisterDeviceNotification(h);
            }
        }
    }

    pub fn close_window(hwnd_raw: isize) {
        if hwnd_raw != 0 {
            unsafe {
                let _ = PostMessageW(HWND(hwnd_raw as *mut c_void), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

#[cfg(not(windows))]
mod win_hotplug {
    use super::Inner;
    use std::sync::Arc;
    pub fn run_loop(_inner: Arc<Inner>) {}
    pub fn close_window(_hwnd_raw: isize) {}
}

pub struct BluetoothGuard {
    inner: Arc<Inner>,
    monitor_worker: Mutex<Option<std::thread::JoinHandle<()>>>,
    hotplug_worker: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl BluetoothGuard {
    pub fn new(store: Arc<Store>) -> Arc<Self> {
        let cfg = load_config(&store);
        let init_enabled = cfg.enabled;
        let events = load_events(&store);
        let battery_cache = load_battery_cache(&store);
        let inner = Arc::new(Inner {
            store,
            state: Mutex::new(GuardState {
                config: cfg,
                devices: Vec::new(),
                sampled_at: String::new(),
                events,
                alerted: HashMap::new(),
                battery_cache,
            }),
            cvar: Condvar::new(),
            stop: AtomicBool::new(false),
            guard_enabled: AtomicBool::new(init_enabled),
            panel_active: AtomicBool::new(false),
            hotplug_due: AtomicBool::new(false),
            hotplug_active: AtomicBool::new(false),
            hotplug_hwnd: Mutex::new(0),
            tick_cb: Mutex::new(None),
        });

        let mon = inner.clone();
        let monitor_handle = std::thread::Builder::new()
            .name("windeck-bt-guard".into())
            .spawn(move || monitor_loop(mon))
            .ok();

        let hp = inner.clone();
        let hotplug_handle = std::thread::Builder::new()
            .name("windeck-usb-hotplug".into())
            .spawn(move || win_hotplug::run_loop(hp))
            .ok();

        Arc::new(Self {
            inner,
            monitor_worker: Mutex::new(monitor_handle),
            hotplug_worker: Mutex::new(hotplug_handle),
        })
    }

    pub fn set_panel_active(&self, active: bool) {
        self.inner.panel_active.store(active, Ordering::Release);
    }

    pub fn set_tick_callback(&self, cb: BluetoothTickCallback) {
        *self.inner.tick_cb.lock() = Some(cb);
    }

    pub fn config_snapshot(&self) -> BluetoothGuardConfig {
        self.inner.state.lock().config.clone()
    }

    pub fn scan_and_status(&self, emit_alerts: bool) -> BluetoothGuardStatus {
        self.scan_and_status_inner(emit_alerts, false)
    }

    fn scan_and_status_inner(
        &self,
        emit_alerts: bool,
        emit_tick_on_change: bool,
    ) -> BluetoothGuardStatus {
        let cfg = self.config_snapshot();
        let raw = win_bt::scan_raw_nodes();
        let mut devices = merge_nodes(raw, &cfg);
        let thresh = cfg.low_threshold_pct as u8;

        if cfg.include_wireless_24g {
            let bt_with_bat_containers: HashSet<String> = devices
                .iter()
                .filter(|d| d.battery_percent.is_some())
                .map(|d| d.id.to_ascii_lowercase())
                .collect();
            let ignored: HashSet<&str> = cfg.ignored_ids.iter().map(String::as_str).collect();
            let extra =
                wireless_hid::scan_wireless_peripherals(&bt_with_bat_containers, thresh, &ignored);
            // If Sony DualSense/DS4 or Nintendo Switch read battery over BT HID, enrich matching BT entry.
            for dev in extra {
                if dev.transport == "bluetooth" {
                    let bt_cid = dev
                        .id
                        .strip_prefix("sony:")
                        .or_else(|| dev.id.strip_prefix("nintendo:"));
                    if let Some(cid) = bt_cid {
                        if let Some(existing) = devices.iter_mut().find(|d| d.id == cid) {
                            if existing.battery_percent.is_none() && dev.battery_percent.is_some() {
                                existing.battery_percent = dev.battery_percent;
                                existing.charging_status = dev.charging_status;
                                existing.rechargeable = dev.rechargeable;
                                existing.is_approximate = dev.is_approximate;
                                existing.protocol = dev.protocol;
                                existing.vid_pid = dev.vid_pid;
                                existing.battery_note = dev.battery_note;
                                existing.is_low = dev.is_low;
                                existing.connected = true;
                            }
                            continue;
                        }
                    }
                }
                devices.push(dev);
            }
        }

        // Filter user-hidden peripherals after BT/HID enrichment so neither side leaks into
        // battery cache, UI lists, homepage widgets, or low-battery alerts.
        filter_hidden_devices(&mut devices, &cfg.hidden_ids);

        let now_local = Local::now();
        let sampled_at = now_local.format("%H:%M:%S").to_string();
        let seen_stamp = now_local.format("%m-%d %H:%M").to_string();
        let now_inst = Instant::now();

        let mut new_events = Vec::new();
        let (low_count, with_bat, events_copy, running, changed) = {
            let mut g = self.inner.state.lock();
            let cache_dirty =
                apply_battery_cache(&mut devices, &mut g.battery_cache, &seen_stamp, thresh);
            if cache_dirty {
                persist_battery_cache(&self.inner.store, &g.battery_cache);
            }
            devices.sort_by(|a, b| {
                b.connected
                    .cmp(&a.connected)
                    .then_with(|| b.battery_percent.is_some().cmp(&a.battery_percent.is_some()))
                    .then_with(|| {
                        a.battery_percent
                            .unwrap_or(200)
                            .cmp(&b.battery_percent.unwrap_or(200))
                    })
                    .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
            });

            for d in &devices {
                let is_charging = d.charging_status == "charging" || d.charging_status == "full";
                if is_charging {
                    continue;
                }
                if let Some(bat) = d.battery_percent {
                    // Reset hysteresis memory once device charges safely above threshold.
                    if bat >= thresh.saturating_add(HYSTERESIS_RECOVERY_PCT) {
                        g.alerted.remove(&d.id);
                    } else if emit_alerts {
                        let prev = g.alerted.get(&d.id).copied();
                        if should_fire_low_alert(bat, d.connected, d.ignored, &cfg, prev, now_inst) {
                            g.alerted.insert(d.id.clone(), (now_inst, bat));
                            let tr_label = transport_alert_label(&d.transport);
                            let ev = BluetoothAlertEvent {
                                id: Uuid::new_v4().to_string(),
                                timestamp: Local::now().format("%m-%d %H:%M:%S").to_string(),
                                device_id: d.id.clone(),
                                device_name: d.name.clone(),
                                battery_percent: bat,
                                threshold_pct: cfg.low_threshold_pct,
                                connected: d.connected,
                                summary: format!(
                                    "{tr_label}「{}」电量仅剩 {}%（≤ {}% 提醒阈值）",
                                    d.name, bat, cfg.low_threshold_pct
                                ),
                            };
                            g.events.insert(0, ev.clone());
                            g.events.truncate(MAX_EVENTS);
                            new_events.push(ev);
                        }
                    }
                }
            }
            if !new_events.is_empty() {
                persist_events(&self.inner.store, &g.events);
            }
            let changed = device_fingerprint(&g.devices) != device_fingerprint(&devices);
            g.devices = devices.clone();
            g.sampled_at = sampled_at.clone();
            let low = devices
                .iter()
                .filter(|d| {
                    d.is_low
                        && d.charging_status != "charging"
                        && d.charging_status != "full"
                        && (!cfg.only_connected || d.connected)
                        && !d.ignored
                })
                .count();
            let wb = devices.iter().filter(|d| d.battery_percent.is_some()).count();
            let run = g.config.enabled && !self.inner.stop.load(Ordering::Acquire);
            (low, wb, g.events.clone(), run, changed)
        };

        if emit_alerts && cfg.notify_windows {
            for ev in &new_events {
                win_bt::send_balloon("WinDeck 外设低电量提醒", &ev.summary);
            }
        }
        if !new_events.is_empty() || (emit_tick_on_change && changed) {
            let tick = BluetoothGuardTick {
                running,
                sampled_at: sampled_at.clone(),
                devices: devices.clone(),
                low_count,
                new_events,
            };
            if let Some(cb) = self.inner.tick_cb.lock().clone() {
                cb(&tick);
            }
        }

        BluetoothGuardStatus {
            config: cfg,
            running,
            hotplug_active: self.inner.hotplug_active.load(Ordering::Acquire),
            sampled_at,
            devices,
            low_count,
            with_battery_count: with_bat,
            events: events_copy,
        }
    }

    pub fn update_config(&self, next: BluetoothGuardConfig) -> AppResult<BluetoothGuardStatus> {
        let saved = save_config_to_store(&self.inner.store, next)?;
        {
            let mut g = self.inner.state.lock();
            if g.config.low_threshold_pct != saved.low_threshold_pct
                || g.config.only_connected != saved.only_connected
            {
                g.alerted.clear();
            }
            if purge_hidden_cache(&mut g.battery_cache, &saved.hidden_ids) {
                persist_battery_cache(&self.inner.store, &g.battery_cache);
            }
            if !saved.hidden_ids.is_empty() {
                let hidden_set: HashSet<&str> =
                    saved.hidden_ids.iter().map(String::as_str).collect();
                g.alerted
                    .retain(|k, _| !hidden_set.contains(k.to_ascii_lowercase().as_str()));
            }
            g.config = saved.clone();
        }
        self.inner
            .guard_enabled
            .store(saved.enabled, Ordering::Release);
        self.inner.cvar.notify_all();
        Ok(self.scan_and_status(false))
    }

    pub fn clear_events(&self) -> AppResult<()> {
        let mut g = self.inner.state.lock();
        g.events.clear();
        g.alerted.clear();
        drop(g);
        self.inner.store.set_kv(BT_GUARD_EVENTS_KEY, "[]")?;
        Ok(())
    }

    pub fn stop(&self) {
        // Hold `hotplug_hwnd` lock while setting `stop` so `win_hotplug::run_loop` cannot
        // publish an HWND after we read 0.
        let hwnd = {
            let guard = self.inner.hotplug_hwnd.lock();
            self.inner.stop.store(true, Ordering::Release);
            *guard
        };
        self.inner.cvar.notify_all();
        win_hotplug::close_window(hwnd);
        let me = std::thread::current().id();
        if let Some(h) = self.hotplug_worker.lock().take() {
            if h.thread().id() != me {
                let _ = h.join();
            }
        }
        if let Some(h) = self.monitor_worker.lock().take() {
            if h.thread().id() != me {
                let _ = h.join();
            }
        }
    }
}

fn monitor_loop(inner: Arc<Inner>) {
    let helper = BluetoothGuard {
        inner: inner.clone(),
        monitor_worker: Mutex::new(None),
        hotplug_worker: Mutex::new(None),
    };
    loop {
        let (emit_alerts, interval_secs) = {
            let mut g = inner.state.lock();
            while !g.config.enabled
                && !inner.hotplug_due.load(Ordering::Acquire)
                && !inner.stop.load(Ordering::Acquire)
            {
                inner.cvar.wait(&mut g);
            }
            if inner.stop.load(Ordering::Acquire) {
                break;
            }
            inner.hotplug_due.store(false, Ordering::Release);
            (g.config.enabled, g.config.interval_secs)
        };

        let _ = helper.scan_and_status_inner(emit_alerts, true);

        let mut g = inner.state.lock();
        if !inner.stop.load(Ordering::Acquire)
            && g.config.enabled
            && !inner.hotplug_due.load(Ordering::Acquire)
        {
            let _ = inner
                .cvar
                .wait_for(&mut g, Duration::from_secs(interval_secs as u64));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_bt_name_and_infer_kind() {
        assert_eq!(
            clean_bt_device_name("Philips S1009 Hands-Free AG Audio"),
            "Philips S1009"
        );
        assert_eq!(clean_bt_device_name("Sony WH-1000XM5 Stereo"), "Sony WH-1000XM5");
        assert_eq!(infer_bt_kind("MX Master 3S", "Bluetooth"), "mouse");
        assert_eq!(infer_bt_kind("Keychron Q1 Pro", "Bluetooth"), "keyboard");
        assert_eq!(infer_bt_kind("Xbox Wireless Controller", "HIDClass"), "gamepad");
        assert_eq!(infer_bt_kind("iPhone", "Bluetooth"), "phone");
        assert_eq!(infer_bt_kind("Philips S1009", "Bluetooth"), "audio");
    }

    #[test]
    fn merge_nodes_combines_container_profiles() {
        let cid = "6b2f0702-1111-2222-3333-444444444444".to_string();
        let nodes = vec![
            RawNode {
                container_id: cid.clone(),
                instance_id: "BTHENUM\\Dev_1234".into(),
                is_primary_dev: true,
                is_ble: false,
                name: "Philips S1009".into(),
                class_name: "Bluetooth".into(),
                connected: Some(false),
                battery: None,
                last_connected_ft: None,
            },
            RawNode {
                container_id: cid,
                instance_id: "BTHENUM\\{0000111e}".into(),
                is_primary_dev: false,
                is_ble: false,
                name: "Philips S1009 Hands-Free AG".into(),
                class_name: "System".into(),
                connected: Some(true),
                battery: Some(15),
                last_connected_ft: None,
            },
        ];
        let cfg = BluetoothGuardConfig::default();
        let merged = merge_nodes(nodes, &cfg);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].name, "Philips S1009");
        assert_eq!(merged[0].battery_percent, Some(15));
        assert!(merged[0].connected);
        assert!(merged[0].is_low);
    }

    #[test]
    fn low_alert_respects_connected_ignored_and_cooldown() {
        let cfg = BluetoothGuardConfig {
            low_threshold_pct: 20,
            only_connected: true,
            ..Default::default()
        };
        let now = Instant::now();
        assert!(!should_fire_low_alert(10, false, false, &cfg, None, now));
        assert!(!should_fire_low_alert(10, true, true, &cfg, None, now));
        assert!(!should_fire_low_alert(25, true, false, &cfg, None, now));
        assert!(should_fire_low_alert(20, true, false, &cfg, None, now));
        assert!(!should_fire_low_alert(18, true, false, &cfg, Some((now, 20)), now));
        assert!(should_fire_low_alert(
            14,
            true,
            false,
            &cfg,
            Some((now - Duration::from_secs(180), 20)),
            now
        ));
    }

    #[test]
    fn sanitize_bt_config_bounds() {
        let mut labels = HashMap::new();
        labels.insert(" HIDPP:G304 ".into(), "  G304\nMouse  ".into());
        labels.insert("orphan".into(), "Should drop".into());
        let c = sanitize_config(BluetoothGuardConfig {
            enabled: true,
            interval_secs: 5,
            low_threshold_pct: 99,
            only_connected: false,
            notify_windows: true,
            notify_toast: true,
            include_wireless_24g: true,
            ignored_ids: vec![" ABC ".into(), "abc".into(), "".into()],
            hidden_ids: vec![" HIDPP:G304 ".into(), "hidpp:g304".into(), "bad\nid".into()],
            hidden_labels: labels,
        });
        assert_eq!(c.interval_secs, 60);
        assert_eq!(c.low_threshold_pct, 50);
        assert!(c.include_wireless_24g);
        assert_eq!(c.ignored_ids, vec!["abc".to_string()]);
        assert_eq!(c.hidden_ids, vec!["hidpp:g304".to_string()]);
        assert_eq!(c.hidden_labels.len(), 1);
        assert_eq!(
            c.hidden_labels.get("hidpp:g304").map(String::as_str),
            Some("G304Mouse")
        );
    }

    #[test]
    fn hidden_devices_filtered_and_cache_purged() {
        let mut cache = HashMap::new();
        cache.insert(
            "hidpp:demo:s01".into(),
            CachedBattery {
                battery_percent: 85,
                seen_at: "12-09 12:00".into(),
                name: "Old Mouse".into(),
                rechargeable: Some(false),
            },
        );
        cache.insert(
            "hidpp:keep:s01".into(),
            CachedBattery {
                battery_percent: 60,
                seen_at: "12-09 12:00".into(),
                name: "Active Mouse".into(),
                rechargeable: Some(true),
            },
        );
        let hidden = vec!["hidpp:demo:s01".to_string()];
        assert!(purge_hidden_cache(&mut cache, &hidden));
        assert!(!cache.contains_key("hidpp:demo:s01"));
        assert!(cache.contains_key("hidpp:keep:s01"));
        assert!(!purge_hidden_cache(&mut cache, &hidden));

        let mut list = vec![
            BluetoothDeviceInfo {
                id: "HIDPP:DEMO:S01".into(),
                name: "Old Mouse".into(),
                kind: "mouse".into(),
                connected: false,
                battery_percent: Some(85),
                is_ble: false,
                last_connected: None,
                is_low: false,
                ignored: false,
                transport: "2.4g".into(),
                protocol: "Logitech HID++".into(),
                charging_status: "unknown".into(),
                rechargeable: Some(false),
                voltage_mv: None,
                is_approximate: true,
                vid_pid: None,
                battery_note: None,
            },
            BluetoothDeviceInfo {
                id: "hidpp:keep:s01".into(),
                name: "Active Mouse".into(),
                kind: "mouse".into(),
                connected: true,
                battery_percent: Some(60),
                is_ble: false,
                last_connected: None,
                is_low: false,
                ignored: false,
                transport: "2.4g".into(),
                protocol: "Logitech HID++".into(),
                charging_status: "discharging".into(),
                rechargeable: Some(true),
                voltage_mv: None,
                is_approximate: false,
                vid_pid: None,
                battery_note: None,
            },
        ];
        filter_hidden_devices(&mut list, &hidden);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "hidpp:keep:s01");
    }

    #[test]
    fn battery_cache_restores_sleeping_24g_device() {
        let mut cache = HashMap::new();
        let mut online = vec![BluetoothDeviceInfo {
            id: "hidpp:demo:s01".into(),
            name: "G304 Lightspeed Wireless Gaming Mouse".into(),
            kind: "mouse".into(),
            connected: true,
            battery_percent: Some(90),
            is_ble: false,
            last_connected: None,
            is_low: false,
            ignored: false,
            transport: "2.4g".into(),
            protocol: "Logitech HID++ 4.2".into(),
            charging_status: "discharging".into(),
            rechargeable: Some(false),
            voltage_mv: None,
            is_approximate: true,
            vid_pid: Some("046D:C53F".into()),
            battery_note: None,
        }];
        assert!(apply_battery_cache(&mut online, &mut cache, "12-08 23:20", 20));
        assert!(!apply_battery_cache(&mut online, &mut cache, "12-08 23:25", 20));

        let mut sleeping = vec![BluetoothDeviceInfo {
            name: "G304".into(),
            connected: false,
            battery_percent: None,
            rechargeable: None,
            last_connected: None,
            ..online[0].clone()
        }];
        assert!(!apply_battery_cache(&mut sleeping, &mut cache, "12-08 23:30", 20));
        assert_eq!(sleeping[0].battery_percent, Some(90));
        assert_eq!(sleeping[0].name, "G304 Lightspeed Wireless Gaming Mouse");
        assert_eq!(sleeping[0].rechargeable, Some(false));
        assert_eq!(sleeping[0].last_connected.as_deref(), Some("12-08 23:20"));
    }
}
