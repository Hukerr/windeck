use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::types::{
    ActionPreview, ActionSpec, AppCacheItem, DiskHealthSnapshot, DiskSmartInfo, ElevatedCommand,
    LogicalVolumeTrimInfo, MemorySnapshot, ProcessMemoryItem, RiskLevel, SpaceAnalysisResult,
    SpaceEntry,
};
use crate::core::win_util::{self, is_protected_process_name};

// ==================== Disk SMART Health & SSD TRIM ====================

fn mask_serial(raw: &str) -> String {
    let t = raw.trim();
    if t.len() <= 6 {
        return t.to_string();
    }
    let head: String = t.chars().take(3).collect();
    let tail: String = t.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    format!("{head}••••{tail}")
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct NvmeHealthLog {
    critical_warning: u8,
    temperature_c: Option<i32>,
    available_spare_percent: Option<u32>,
    wear_percent: u32,
    data_read_bytes: Option<u64>,
    data_written_bytes: Option<u64>,
    power_cycles: Option<u64>,
    power_on_hours: Option<u64>,
    unsafe_shutdowns: Option<u64>,
    media_errors: u64,
}

fn read_u128_le(slice: &[u8], offset: usize) -> Option<u128> {
    let bytes: [u8; 16] = slice.get(offset..offset + 16)?.try_into().ok()?;
    Some(u128::from_le_bytes(bytes))
}

fn clamp_u128_to_u64(v: u128) -> u64 {
    u64::try_from(v).unwrap_or(u64::MAX)
}

/// Parses an NVMe SMART / Health Information Log Page (`Log Identifier = 0x02`, 512 bytes).
fn parse_nvme_health_log(log: &[u8]) -> Option<NvmeHealthLog> {
    if log.len() < 192 {
        return None;
    }
    let critical_warning = log[0];
    let temp_k = u16::from_le_bytes([log[1], log[2]]);
    // Accept plausible SSD temperature range (-100°C..=300°C in Kelvin) to reject zeroed/bogus buffers.
    let temperature_c = if (173..=573).contains(&temp_k) {
        Some(temp_k as i32 - 273)
    } else {
        None
    };
    let available_spare_percent = if log[3] <= 100 {
        Some(log[3] as u32)
    } else {
        None
    };
    let wear_percent = (log[5] as u32).min(100);

    // Per NVMe Base Spec, Data Units Read/Written are reported in thousands of 512-byte blocks (0 = unreported).
    const NVME_DATA_UNIT_BYTES: u128 = 512_000;
    let data_read_bytes = read_u128_le(log, 32)
        .filter(|&u| u > 0)
        .map(|u| clamp_u128_to_u64(u.saturating_mul(NVME_DATA_UNIT_BYTES)));
    let data_written_bytes = read_u128_le(log, 48)
        .filter(|&u| u > 0)
        .map(|u| clamp_u128_to_u64(u.saturating_mul(NVME_DATA_UNIT_BYTES)));
    let power_cycles = read_u128_le(log, 112).map(clamp_u128_to_u64);
    let power_on_hours = read_u128_le(log, 128).map(clamp_u128_to_u64);
    let unsafe_shutdowns = read_u128_le(log, 144).map(clamp_u128_to_u64);
    let media_errors = read_u128_le(log, 160).map(clamp_u128_to_u64).unwrap_or(0);

    Some(NvmeHealthLog {
        critical_warning,
        temperature_c,
        available_spare_percent,
        wear_percent,
        data_read_bytes,
        data_written_bytes,
        power_cycles,
        power_on_hours,
        unsafe_shutdowns,
        media_errors,
    })
}

#[cfg(windows)]
fn open_physical_drive_readonly_meta(device_index: u32) -> Option<windows::Win32::Foundation::HANDLE> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };

    let path: Vec<u16> = format!(r"\\.\PhysicalDrive{device_index}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // dwDesiredAccess = 0 opens a metadata/query handle without requiring Administrator privileges.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }
    .ok()?;
    if handle.is_invalid() || handle == INVALID_HANDLE_VALUE {
        return None;
    }
    Some(handle)
}

/// Queries NVMe Log Page `0x02` via `IOCTL_STORAGE_QUERY_PROPERTY` without needing elevation.
#[cfg(windows)]
fn query_nvme_health_log(device_index: u32) -> Option<NvmeHealthLog> {
    use std::ffi::c_void;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::IO::DeviceIoControl;

    const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
    const STORAGE_ADAPTER_PROTOCOL_SPECIFIC_PROPERTY: u32 = 49;
    const STORAGE_DEVICE_PROTOCOL_SPECIFIC_PROPERTY: u32 = 50;
    const PROPERTY_STANDARD_QUERY: u32 = 0;
    const PROTOCOL_TYPE_NVME: u32 = 3;
    const NVME_DATA_TYPE_LOG_PAGE: u32 = 2;
    const NVME_LOG_PAGE_HEALTH_INFO: u32 = 2;
    const HEADER_BYTES: usize = 8; // Version+Size / PropertyId+QueryType
    const PROTO_SPEC_BYTES: usize = 40; // sizeof(STORAGE_PROTOCOL_SPECIFIC_DATA)
    const LOG_PAGE_BYTES: usize = 512;
    const TOTAL_WORDS: usize = (HEADER_BYTES + PROTO_SPEC_BYTES + LOG_PAGE_BYTES) / 4; // 140 * 4 = 560

    struct HandleGuard(windows::Win32::Foundation::HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    let handle = HandleGuard(open_physical_drive_readonly_meta(device_index)?);

    for prop_id in [
        STORAGE_ADAPTER_PROTOCOL_SPECIFIC_PROPERTY,
        STORAGE_DEVICE_PROTOCOL_SPECIFIC_PROPERTY,
    ] {
        // 4-byte aligned buffer matching STORAGE_PROPERTY_QUERY + STORAGE_PROTOCOL_SPECIFIC_DATA + 512B payload.
        let mut words = [0u32; TOTAL_WORDS];
        words[0] = prop_id;
        words[1] = PROPERTY_STANDARD_QUERY;
        words[2] = PROTOCOL_TYPE_NVME;
        words[3] = NVME_DATA_TYPE_LOG_PAGE;
        words[4] = NVME_LOG_PAGE_HEALTH_INFO;
        words[5] = 0; // SubValue (namespace 0 = controller-wide)
        words[6] = PROTO_SPEC_BYTES as u32;
        words[7] = LOG_PAGE_BYTES as u32;

        let total_bytes = (TOTAL_WORDS * 4) as u32;
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle.0,
                IOCTL_STORAGE_QUERY_PROPERTY,
                Some(words.as_ptr() as *const c_void),
                total_bytes,
                Some(words.as_mut_ptr() as *mut c_void),
                total_bytes,
                Some(&mut returned),
                None,
            )
        }
        .is_ok();
        if !ok || (returned as usize) < HEADER_BYTES + PROTO_SPEC_BYTES {
            continue;
        }
        let ret_proto = words[2];
        let ret_dtype = words[3];
        let data_offset = words[6] as usize;
        let data_len = words[7] as usize;
        if ret_proto != PROTOCOL_TYPE_NVME || ret_dtype != NVME_DATA_TYPE_LOG_PAGE {
            continue;
        }
        if data_offset < PROTO_SPEC_BYTES || data_len < 192 {
            continue;
        }
        let Some(payload_start) = HEADER_BYTES.checked_add(data_offset) else {
            continue;
        };
        let Some(payload_end) = payload_start.checked_add(data_len) else {
            continue;
        };
        if payload_end > (returned as usize) || payload_end > TOTAL_WORDS * 4 {
            continue;
        }
        let bytes = unsafe {
            std::slice::from_raw_parts(words.as_ptr() as *const u8, TOTAL_WORDS * 4)
        };
        if let Some(parsed) = parse_nvme_health_log(&bytes[payload_start..payload_end]) {
            return Some(parsed);
        }
    }
    None
}

#[cfg(not(windows))]
fn query_nvme_health_log(_device_index: u32) -> Option<NvmeHealthLog> {
    None
}

/// Lightweight read-only probe returning the first available NVMe composite temperature (°C)
/// without spawning PowerShell or requiring Administrator privileges.
pub(crate) fn query_primary_nvme_temperature_c() -> Option<i32> {
    for idx in 0..4u32 {
        if let Some(t) = query_nvme_health_log(idx).and_then(|l| l.temperature_c) {
            return Some(t);
        }
    }
    None
}

/// Non-elevated temperature fallback via `StorageDeviceTemperatureProperty` (mainly for SATA/SAS/USB drivers that support it).
#[cfg(windows)]
fn query_storage_device_temperature(device_index: u32) -> Option<i32> {
    use std::ffi::c_void;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::IO::DeviceIoControl;

    const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
    const STORAGE_DEVICE_TEMPERATURE_PROPERTY: u32 = 15;

    let handle = open_physical_drive_readonly_meta(device_index)?;
    let query: [u32; 3] = [STORAGE_DEVICE_TEMPERATURE_PROPERTY, 0, 0];
    let mut out = [0u8; 256];
    let mut returned: u32 = 0;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(query.as_ptr() as *const c_void),
            std::mem::size_of_val(&query) as u32,
            Some(out.as_mut_ptr() as *mut c_void),
            out.len() as u32,
            Some(&mut returned),
            None,
        )
    }
    .is_ok();
    unsafe {
        let _ = CloseHandle(handle);
    }
    if !ok || returned < 40 {
        return None;
    }
    let desc_size = u32::from_le_bytes([out[4], out[5], out[6], out[7]]);
    let info_count = u16::from_le_bytes([out[12], out[13]]);
    if desc_size < 40 || info_count == 0 {
        return None;
    }
    let temp = i16::from_le_bytes([out[26], out[27]]) as i32;
    if (1..=150).contains(&temp) {
        Some(temp)
    } else {
        None
    }
}

#[cfg(not(windows))]
fn query_storage_device_temperature(_device_index: u32) -> Option<i32> {
    None
}

#[cfg(windows)]
fn read_cstr_at(buf: &[u8], offset: u32) -> String {
    let start = offset as usize;
    if start == 0 || start >= buf.len() {
        return String::new();
    }
    let slice = &buf[start..];
    let len = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..len]).trim().to_string()
}

#[cfg(windows)]
fn bus_type_name(code: u32) -> &'static str {
    match code {
        1 => "SCSI",
        2 => "ATAPI",
        3 => "ATA",
        4 => "1394",
        5 => "SSA",
        6 => "Fibre",
        7 => "USB",
        8 => "RAID",
        9 => "iSCSI",
        10 => "SAS",
        11 => "SATA",
        12 => "SD",
        13 => "MMC",
        14 => "Virtual",
        15 => "FileBackedVirtual",
        16 => "Spaces",
        17 => "NVMe",
        18 => "SCM",
        19 => "UFS",
        _ => "Unknown",
    }
}

#[cfg(windows)]
fn query_fixed_volumes_native() -> Vec<LogicalVolumeTrimInfo> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
    };

    const DRIVE_FIXED: u32 = 3;
    let mut buf = [0u16; 260];
    let len = unsafe { GetLogicalDriveStringsW(Some(&mut buf)) } as usize;
    if len == 0 || len >= buf.len() {
        return Vec::new();
    }
    let mut volumes = Vec::new();
    let mut pos = 0;
    while pos < len {
        let end = buf[pos..len]
            .iter()
            .position(|&c| c == 0)
            .map(|o| pos + o)
            .unwrap_or(len);
        if end == pos {
            break;
        }
        let root_w = &buf[pos..=end];
        pos = end + 1;
        if unsafe { GetDriveTypeW(PCWSTR(root_w.as_ptr())) } != DRIVE_FIXED {
            continue;
        }
        let letter_ch = char::from_u32(root_w[0] as u32)
            .map(|c| c.to_ascii_uppercase())
            .unwrap_or('?');
        if !letter_ch.is_ascii_alphabetic() {
            continue;
        }
        let mut avail = 0u64;
        let mut total = 0u64;
        let mut free_total = 0u64;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                PCWSTR(root_w.as_ptr()),
                Some(&mut avail),
                Some(&mut total),
                Some(&mut free_total),
            )
        }
        .is_ok();
        if !ok || total == 0 {
            continue;
        }
        let mut label_buf = [0u16; 128];
        let mut fs_buf = [0u16; 64];
        let _ = unsafe {
            GetVolumeInformationW(
                PCWSTR(root_w.as_ptr()),
                Some(&mut label_buf),
                None,
                None,
                None,
                Some(&mut fs_buf),
            )
        };
        let label_len = label_buf.iter().position(|&c| c == 0).unwrap_or(0);
        let fs_len = fs_buf.iter().position(|&c| c == 0).unwrap_or(0);
        let label_raw = String::from_utf16_lossy(&label_buf[..label_len])
            .trim()
            .to_string();
        let fs_raw = String::from_utf16_lossy(&fs_buf[..fs_len])
            .trim()
            .to_string();
        let used = total.saturating_sub(free_total);
        let used_percent = ((used as f64 / total as f64) * 100.0).round() as u32;
        volumes.push(LogicalVolumeTrimInfo {
            drive_letter: letter_ch.to_string(),
            label: if label_raw.is_empty() {
                "本地磁盘".into()
            } else {
                label_raw
            },
            file_system: if fs_raw.is_empty() {
                "NTFS".into()
            } else {
                fs_raw
            },
            total_bytes: total,
            free_bytes: free_total,
            used_percent,
        });
    }
    volumes.sort_by(|a, b| a.drive_letter.cmp(&b.drive_letter));
    volumes
}

/// Queries physical disk descriptors, size, SSD/HDD seek penalty and NVMe Log Page `0x02`
/// natively via `DeviceIoControl` with zero PowerShell subprocesses and no admin requirement.
#[cfg(windows)]
fn query_physical_disks_native() -> Vec<DiskSmartInfo> {
    use std::ffi::c_void;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::IO::DeviceIoControl;

    const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
    const IOCTL_DISK_GET_DRIVE_GEOMETRY_EX: u32 = 0x0007_00A0;
    const STORAGE_DEVICE_PROPERTY: u32 = 0;
    const STORAGE_DEVICE_SEEK_PENALTY_PROPERTY: u32 = 7;

    struct HandleGuard(windows::Win32::Foundation::HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    let mut out_disks = Vec::new();
    let mut consecutive_misses = 0u32;

    for idx in 0..16u32 {
        let Some(raw_handle) = open_physical_drive_readonly_meta(idx) else {
            consecutive_misses += 1;
            if idx >= 4 && consecutive_misses >= 4 {
                break;
            }
            continue;
        };
        consecutive_misses = 0;
        let handle = HandleGuard(raw_handle);

        // 1. StorageDeviceProperty (vendor, product, firmware, serial, bus type, removable flag)
        let dev_query: [u32; 3] = [STORAGE_DEVICE_PROPERTY, 0, 0];
        let mut dev_buf = [0u8; 1024];
        let mut dev_ret = 0u32;
        let dev_ok = unsafe {
            DeviceIoControl(
                handle.0,
                IOCTL_STORAGE_QUERY_PROPERTY,
                Some(dev_query.as_ptr() as *const c_void),
                std::mem::size_of_val(&dev_query) as u32,
                Some(dev_buf.as_mut_ptr() as *mut c_void),
                dev_buf.len() as u32,
                Some(&mut dev_ret),
                None,
            )
        }
        .is_ok();
        if !dev_ok || (dev_ret as usize) < 32 {
            continue;
        }
        let valid = &dev_buf[..(dev_ret as usize).min(dev_buf.len())];
        let removable = valid[10] != 0;
        let vendor_off = u32::from_le_bytes([valid[12], valid[13], valid[14], valid[15]]);
        let product_off = u32::from_le_bytes([valid[16], valid[17], valid[18], valid[19]]);
        let rev_off = u32::from_le_bytes([valid[20], valid[21], valid[22], valid[23]]);
        let serial_off = u32::from_le_bytes([valid[24], valid[25], valid[26], valid[27]]);
        let bus_code = u32::from_le_bytes([valid[28], valid[29], valid[30], valid[31]]);

        let vendor = read_cstr_at(valid, vendor_off);
        let product = read_cstr_at(valid, product_off);
        let friendly_name = match (vendor.is_empty(), product.is_empty()) {
            (false, false) => {
                if product
                    .to_ascii_lowercase()
                    .starts_with(&vendor.to_ascii_lowercase())
                {
                    product
                } else {
                    format!("{vendor} {product}")
                }
            }
            (true, false) => product,
            (false, true) => vendor,
            (true, true) => format!("PhysicalDrive{idx}"),
        };
        let firmware_version = {
            let r = read_cstr_at(valid, rev_off);
            if r.is_empty() { None } else { Some(r) }
        };
        let serial_raw = read_cstr_at(valid, serial_off);
        let bus_type = bus_type_name(bus_code).to_string();

        // 2. Disk capacity via IOCTL_DISK_GET_DRIVE_GEOMETRY_EX (works with dwDesiredAccess = 0)
        let mut geom_buf = [0u8; 64];
        let mut geom_ret = 0u32;
        let size_bytes = if unsafe {
            DeviceIoControl(
                handle.0,
                IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
                None,
                0,
                Some(geom_buf.as_mut_ptr() as *mut c_void),
                geom_buf.len() as u32,
                Some(&mut geom_ret),
                None,
            )
        }
        .is_ok()
            && (geom_ret as usize) >= 32
        {
            let raw_sz = i64::from_le_bytes([
                geom_buf[24],
                geom_buf[25],
                geom_buf[26],
                geom_buf[27],
                geom_buf[28],
                geom_buf[29],
                geom_buf[30],
                geom_buf[31],
            ]);
            raw_sz.max(0) as u64
        } else {
            0
        };
        if removable && size_bytes == 0 {
            continue;
        }

        // 3. SSD vs HDD via StorageDeviceSeekPenaltyProperty
        let media_type = if bus_type == "NVMe" {
            "SSD".to_string()
        } else {
            let sp_query: [u32; 3] = [STORAGE_DEVICE_SEEK_PENALTY_PROPERTY, 0, 0];
            let mut sp_buf = [0u8; 16];
            let mut sp_ret = 0u32;
            if unsafe {
                DeviceIoControl(
                    handle.0,
                    IOCTL_STORAGE_QUERY_PROPERTY,
                    Some(sp_query.as_ptr() as *const c_void),
                    std::mem::size_of_val(&sp_query) as u32,
                    Some(sp_buf.as_mut_ptr() as *mut c_void),
                    sp_buf.len() as u32,
                    Some(&mut sp_ret),
                    None,
                )
            }
            .is_ok()
                && (sp_ret as usize) >= 9
            {
                if sp_buf[8] == 0 {
                    "SSD".to_string()
                } else {
                    "HDD".to_string()
                }
            } else {
                "Unspecified".to_string()
            }
        };

        drop(handle);

        let mut health_status = "Healthy".to_string();
        let mut health_label = "健康良好".to_string();
        let nvme = if bus_type == "NVMe" || bus_type == "Unknown" {
            query_nvme_health_log(idx)
        } else {
            None
        };
        let (
            temperature_c,
            wear_percent,
            power_on_hours,
            available_spare_percent,
            data_read_bytes,
            data_written_bytes,
            power_cycles,
            unsafe_shutdowns,
            media_errors,
            critical_warning,
        ) = if let Some(ref n) = nvme {
            if n.critical_warning != 0 {
                health_status = "Warning".into();
                health_label = "SMART 告警".into();
            }
            (
                n.temperature_c,
                Some(n.wear_percent),
                n.power_on_hours,
                n.available_spare_percent,
                n.data_read_bytes,
                n.data_written_bytes,
                n.power_cycles,
                n.unsafe_shutdowns,
                Some(n.media_errors),
                Some(n.critical_warning),
            )
        } else {
            (
                query_storage_device_temperature(idx),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
            )
        };
        let remaining_life_percent = wear_percent.map(|w| 100u32.saturating_sub(w));
        let kind_cn = match (bus_type.as_str(), media_type.as_str()) {
            ("NVMe", _) => "NVMe 高速固态硬盘",
            (_, "SSD") => "SATA/其他固态硬盘",
            (_, "HDD") => "机械硬盘",
            _ => "存储设备",
        };
        let mut hints = vec![format!("{kind_cn}，状态：{health_label}")];
        if let Some(cw) = critical_warning.filter(|&c| c != 0) {
            hints.push(format!("SMART 临界告警 (0x{cw:02X})"));
        }
        if let Some(t) = temperature_c {
            if t >= 65 {
                hints.push(format!("温度偏高 ({t}°C)"));
            } else {
                hints.push(format!("温度正常 ({t}°C)"));
            }
        }
        if let Some(rem) = remaining_life_percent {
            hints.push(format!("剩余参考寿命约 {rem}%"));
        }
        out_disks.push(DiskSmartInfo {
            friendly_name,
            serial_masked: mask_serial(&serial_raw),
            serial_raw,
            media_type,
            bus_type,
            health_status,
            health_label,
            size_bytes,
            temperature_c,
            wear_percent,
            remaining_life_percent,
            power_on_hours,
            read_errors: None,
            write_errors: None,
            firmware_version,
            available_spare_percent,
            data_read_bytes,
            data_written_bytes,
            power_cycles,
            unsafe_shutdowns,
            media_errors,
            critical_warning,
            friendly_desc: hints.join(" · "),
        });
    }
    out_disks
}

pub fn get_disk_health() -> AppResult<DiskHealthSnapshot> {
    #[cfg(windows)]
    {
        let physical_disks = query_physical_disks_native();
        let volumes = query_fixed_volumes_native();
        if !physical_disks.is_empty() {
            return Ok(DiskHealthSnapshot {
                physical_disks,
                volumes,
            });
        }
        if let Ok(mut ps_snap) = get_disk_health_ps() {
            if ps_snap.volumes.is_empty() && !volumes.is_empty() {
                ps_snap.volumes = volumes;
            }
            return Ok(ps_snap);
        }
        return Ok(DiskHealthSnapshot {
            physical_disks,
            volumes,
        });
    }
    #[cfg(not(windows))]
    {
        get_disk_health_ps()
    }
}

fn get_disk_health_ps() -> AppResult<DiskHealthSnapshot> {
    let script = r#"
$disks = @(Get-PhysicalDisk | ForEach-Object {
  $rel = $null
  try { $rel = $_ | Get-StorageReliabilityCounter -ErrorAction SilentlyContinue } catch {}
  [PSCustomObject]@{
    DeviceId = [string]$_.DeviceId
    FriendlyName = [string]$_.FriendlyName
    SerialNumber = [string]$_.SerialNumber
    FirmwareVersion = [string]$_.FirmwareVersion
    MediaType = [string]$_.MediaType
    BusType = [string]$_.BusType
    HealthStatus = [string]$_.HealthStatus
    Size = [uint64]$_.Size
    Temperature = if ($rel -and $null -ne $rel.Temperature -and $rel.Temperature -gt 0) { [int]$rel.Temperature } else { $null }
    Wear = if ($rel -and $null -ne $rel.Wear) { [int]$rel.Wear } else { $null }
    PowerOnHours = if ($rel -and $null -ne $rel.PowerOnHours) { [uint64]$rel.PowerOnHours } else { $null }
    ReadErrorsTotal = if ($rel -and $null -ne $rel.ReadErrorsTotal) { [uint64]$rel.ReadErrorsTotal } else { $null }
    WriteErrorsTotal = if ($rel -and $null -ne $rel.WriteErrorsTotal) { [uint64]$rel.WriteErrorsTotal } else { $null }
  }
})
$vols = @(Get-Volume | Where-Object { $_.DriveLetter -and $_.DriveType -eq 'Fixed' } | ForEach-Object {
  [PSCustomObject]@{
    DriveLetter = [string]$_.DriveLetter
    FileSystemLabel = [string]$_.FileSystemLabel
    FileSystem = [string]$_.FileSystem
    Size = [uint64]$_.Size
    SizeRemaining = [uint64]$_.SizeRemaining
  }
})
[PSCustomObject]@{ disks = $disks; volumes = $vols } | ConvertTo-Json -Depth 4 -Compress
"#;

    let out = win_util::run_powershell_utf8(script)?;
    let trimmed = out.stdout.trim();
    let parsed: Value = if trimmed.is_empty() {
        json!({ "disks": [], "volumes": [] })
    } else {
        serde_json::from_str(trimmed).unwrap_or_else(|_| json!({ "disks": [], "volumes": [] }))
    };

    let disk_vals: Vec<Value> = match parsed.get("disks") {
        Some(Value::Array(a)) => a.clone(),
        Some(v @ Value::Object(_)) => vec![v.clone()],
        _ => Vec::new(),
    };

    let mut physical_disks = Vec::new();
    for d in disk_vals {
        let device_index = d
            .get("DeviceId")
            .and_then(Value::as_str)
            .and_then(|s| s.trim().parse::<u32>().ok());
        let friendly_name = d
            .get("FriendlyName")
            .and_then(Value::as_str)
            .unwrap_or("未知硬盘")
            .trim()
            .to_string();
        let serial_raw = d
            .get("SerialNumber")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let firmware_version = d
            .get("FirmwareVersion")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let media_type = d
            .get("MediaType")
            .and_then(Value::as_str)
            .unwrap_or("Unspecified")
            .to_string();
        let bus_type = d
            .get("BusType")
            .and_then(Value::as_str)
            .unwrap_or("Unknown")
            .to_string();
        let mut health_status = d
            .get("HealthStatus")
            .and_then(Value::as_str)
            .unwrap_or("Unknown")
            .to_string();
        let mut health_label = match health_status.as_str() {
            "Healthy" => "健康良好".into(),
            "Warning" => "需留意警告".into(),
            "Unhealthy" => "异常风险，请及时备份".into(),
            other => other.to_string(),
        };
        let size_bytes = d.get("Size").and_then(Value::as_u64).unwrap_or(0);
        let mut temperature_c = d.get("Temperature").and_then(Value::as_i64).map(|v| v as i32);
        let mut wear_percent = d
            .get("Wear")
            .and_then(Value::as_u64)
            .map(|v| v.min(100) as u32);
        let mut power_on_hours = d.get("PowerOnHours").and_then(Value::as_u64);
        let read_errors = d.get("ReadErrorsTotal").and_then(Value::as_u64);
        let write_errors = d.get("WriteErrorsTotal").and_then(Value::as_u64);

        // Windows denies standard users access to MSFT_StorageReliabilityCounter; query NVMe Log Page 0x02 natively.
        let nvme = match device_index {
            Some(idx) if bus_type.eq_ignore_ascii_case("NVMe") || bus_type.eq_ignore_ascii_case("Unknown") => {
                query_nvme_health_log(idx)
            }
            _ => None,
        };
        let (
            available_spare_percent,
            data_read_bytes,
            data_written_bytes,
            power_cycles,
            unsafe_shutdowns,
            media_errors,
            critical_warning,
        ) = if let Some(ref n) = nvme {
            if temperature_c.is_none() {
                temperature_c = n.temperature_c;
            }
            if wear_percent.is_none() {
                wear_percent = Some(n.wear_percent);
            }
            if power_on_hours.is_none() {
                power_on_hours = n.power_on_hours;
            }
            if n.critical_warning != 0 && health_status.eq_ignore_ascii_case("Healthy") {
                health_status = "Warning".into();
                health_label = "SMART 告警".into();
            }
            (
                n.available_spare_percent,
                n.data_read_bytes,
                n.data_written_bytes,
                n.power_cycles,
                n.unsafe_shutdowns,
                Some(n.media_errors),
                Some(n.critical_warning),
            )
        } else {
            if temperature_c.is_none() {
                if let Some(idx) = device_index {
                    temperature_c = query_storage_device_temperature(idx);
                }
            }
            (None, None, None, None, None, None, None)
        };
        let remaining_life_percent = wear_percent.map(|w| 100u32.saturating_sub(w));

        let kind_cn = match (bus_type.as_str(), media_type.as_str()) {
            ("NVMe", _) => "NVMe 高速固态硬盘",
            (_, "SSD") => "SATA/其他固态硬盘",
            (_, "HDD") => "机械硬盘",
            _ => "存储设备",
        };
        let mut hints = vec![format!("{kind_cn}，状态：{health_label}")];
        if let Some(cw) = critical_warning.filter(|&c| c != 0) {
            hints.push(format!("SMART 临界告警 (0x{cw:02X})"));
        }
        if let Some(t) = temperature_c {
            if t >= 65 {
                hints.push(format!("温度偏高 ({t}°C)"));
            } else {
                hints.push(format!("温度正常 ({t}°C)"));
            }
        }
        if let Some(rem) = remaining_life_percent {
            hints.push(format!("剩余参考寿命约 {rem}%"));
        }

        physical_disks.push(DiskSmartInfo {
            friendly_name,
            serial_masked: mask_serial(&serial_raw),
            serial_raw,
            media_type,
            bus_type,
            health_status,
            health_label,
            size_bytes,
            temperature_c,
            wear_percent,
            remaining_life_percent,
            power_on_hours,
            read_errors,
            write_errors,
            firmware_version,
            available_spare_percent,
            data_read_bytes,
            data_written_bytes,
            power_cycles,
            unsafe_shutdowns,
            media_errors,
            critical_warning,
            friendly_desc: hints.join(" · "),
        });
    }

    let vol_vals: Vec<Value> = match parsed.get("volumes") {
        Some(Value::Array(a)) => a.clone(),
        Some(v @ Value::Object(_)) => vec![v.clone()],
        _ => Vec::new(),
    };
    let mut volumes = Vec::new();
    for v in vol_vals {
        let dl = v
            .get("DriveLetter")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_uppercase();
        if dl.len() != 1 || !dl.chars().all(|c| c.is_ascii_alphabetic()) {
            continue;
        }
        let total = v.get("Size").and_then(Value::as_u64).unwrap_or(0);
        let free = v.get("SizeRemaining").and_then(Value::as_u64).unwrap_or(0);
        let used = total.saturating_sub(free);
        let used_percent = if total > 0 {
            ((used as f64 / total as f64) * 100.0).round() as u32
        } else {
            0
        };
        let label = v
            .get("FileSystemLabel")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let file_system = v
            .get("FileSystem")
            .and_then(Value::as_str)
            .unwrap_or("NTFS")
            .to_string();
        volumes.push(LogicalVolumeTrimInfo {
            drive_letter: dl,
            label: if label.is_empty() { "本地磁盘".into() } else { label },
            file_system,
            total_bytes: total,
            free_bytes: free,
            used_percent,
        });
    }
    volumes.sort_by(|a, b| a.drive_letter.cmp(&b.drive_letter));

    Ok(DiskHealthSnapshot {
        physical_disks,
        volumes,
    })
}

pub fn validate_drive_letter(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim().trim_end_matches(&[':', '\\', '/'][..]).to_uppercase();
    if trimmed.len() != 1 || !trimmed.chars().all(|c| c.is_ascii_alphabetic()) {
        return Err(AppError::InvalidInput(format!("非法盘符: {raw}")));
    }
    Ok(trimmed)
}

pub fn disk_trim_direct(drive_letter: &str) -> AppResult<Value> {
    let dl = validate_drive_letter(drive_letter)?;
    let arg = format!("{dl}:");
    let out = win_util::run_hidden_oem("defrag.exe", &[&arg, "/O"])?;
    if out.code != 0 {
        return Err(AppError::System(format!(
            "优化/TRIM {dl}: 失败: {} {}",
            out.stdout.trim(),
            out.stderr.trim()
        )));
    }
    Ok(json!({ "drive": dl, "output": out.stdout.trim() }))
}

pub struct DiskTrimAction;

impl ActionHandler for DiskTrimAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "hardware.disk.trim".into(),
            module: "hardware".into(),
            title: "执行磁盘优化（SSD TRIM）".into(),
            description: "对固态硬盘发送 TRIM 指令回收闲置闪存块保持高速，机械硬盘执行碎片整理".into(),
            risk: RiskLevel::Safe,
            requires_elevation: true,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let dl = validate_drive_letter(
            input
                .get("driveLetter")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少盘符 driveLetter".into()))?,
        )?;
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("对 {dl}: 盘执行 Windows 原生优化（SSD 自动走 ReTrim）"),
            requires_elevation: true,
            risk: RiskLevel::Safe,
            before: json!({ "drive": dl }),
            after: json!({ "trimmed": true }),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let dl = validate_drive_letter(
            input
                .get("driveLetter")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少盘符 driveLetter".into()))?,
        )?;
        let res = ctx
            .elevated
            .execute(ElevatedCommand::DiskTrim { drive_letter: dl.clone() })?;
        Ok((format!("已完成 {dl}: 盘优化（SSD TRIM）"), res, true))
    }
}

// ==================== Space Usage & Large File Analyzer ====================

#[derive(Eq, PartialEq)]
struct FileRank {
    size: u64,
    path: String,
    name: String,
    ext: String,
}

impl Ord for FileRank {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.size.cmp(&other.size).then_with(|| self.path.cmp(&other.path))
    }
}

impl PartialOrd for FileRank {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

pub fn analyze_disk_space(raw_root: &str) -> AppResult<SpaceAnalysisResult> {
    let clean = raw_root.trim().trim_matches('"');
    if clean.is_empty() {
        return Err(AppError::InvalidInput("请选择要分析的盘符或文件夹".into()));
    }
    let normalized = if clean.len() == 2 && clean.ends_with(':') {
        format!("{clean}\\")
    } else if clean.len() == 1 && clean.chars().all(|c| c.is_ascii_alphabetic()) {
        format!("{}:\\", clean.to_uppercase())
    } else {
        win_util::expand_env_vars(clean)
    };
    let root = PathBuf::from(&normalized);
    if !root.is_dir() {
        return Err(AppError::InvalidInput(format!("目录不存在: {normalized}")));
    }

    let started = Instant::now();
    let deadline = Duration::from_secs(8);
    let max_entries: usize = 400_000;
    let top_n_files: usize = 40;

    let mut total_bytes = 0u64;
    let mut total_files = 0u64;
    let mut top_heap: BinaryHeap<Reverse<FileRank>> = BinaryHeap::with_capacity(top_n_files + 1);

    let mut dir_entries: Vec<SpaceEntry> = Vec::new();
    let mut root_files_bytes = 0u64;
    let mut root_files_count = 0u64;

    let rd = std::fs::read_dir(&root)
        .map_err(|e| AppError::System(format!("无法读取目录 {normalized}: {e}")))?;

    let mut child_dirs: Vec<(String, PathBuf)> = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if (meta.file_attributes() & 0x0400) != 0 {
                continue;
            }
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if meta.is_dir() {
            child_dirs.push((name, p));
        } else {
            let sz = meta.len();
            root_files_bytes = root_files_bytes.saturating_add(sz);
            root_files_count = root_files_count.saturating_add(1);
            total_bytes = total_bytes.saturating_add(sz);
            total_files = total_files.saturating_add(1);
            let ext = p
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| format!(".{}", s.to_ascii_lowercase()))
                .unwrap_or_default();
            push_top_file(&mut top_heap, top_n_files, sz, p.to_string_lossy().into_owned(), name, ext);
        }
    }

    let truncated: bool;
    #[cfg(windows)]
    {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        const ATTR_DIR: u32 = 0x0010;
        const ATTR_REPARSE: u32 = 0x0400;

        let visited_global = AtomicUsize::new(0);
        let trunc_flag = AtomicBool::new(false);
        let cursor = AtomicUsize::new(0);
        let workers = child_dirs.len().clamp(1, 6);

        let worker_results: Vec<(Vec<SpaceEntry>, BinaryHeap<Reverse<FileRank>>)> =
            if child_dirs.is_empty() {
                Vec::new()
            } else {
                std::thread::scope(|s| {
                    let handles: Vec<_> = (0..workers)
                        .map(|_| {
                            let dirs_ref = &child_dirs;
                            let cur_ref = &cursor;
                            let vis_ref = &visited_global;
                            let tr_ref = &trunc_flag;
                            s.spawn(move || {
                                let mut local_dirs = Vec::new();
                                let mut local_heap: BinaryHeap<Reverse<FileRank>> =
                                    BinaryHeap::with_capacity(top_n_files + 1);
                                let mut query_buf = Vec::<u16>::with_capacity(384);
                                loop {
                                    if tr_ref.load(Ordering::Relaxed)
                                        || started.elapsed() >= deadline
                                    {
                                        tr_ref.store(true, Ordering::Relaxed);
                                        break;
                                    }
                                    let idx = cur_ref.fetch_add(1, Ordering::Relaxed);
                                    if idx >= dirs_ref.len() {
                                        break;
                                    }
                                    let (ref child_name, ref child_path) = dirs_ref[idx];
                                    let mut sub_bytes = 0u64;
                                    let mut sub_files = 0u64;
                                    let mut local_vis = 0usize;
                                    let mut stack =
                                        vec![(win_util::path_to_wide_no_nul(child_path), 0usize)];
                                    while let Some((dir, depth)) = stack.pop() {
                                        if tr_ref.load(Ordering::Relaxed) {
                                            break;
                                        }
                                        let has_slash = dir.last().copied() == Some(b'\\' as u16);
                                        win_util::walk_dir_entries_fast(
                                            &dir,
                                            &mut query_buf,
                                            |name, attrs, sz| {
                                                local_vis += 1;
                                                if (local_vis & 255) == 0 {
                                                    let total_v =
                                                        vis_ref.fetch_add(256, Ordering::Relaxed)
                                                            + 256;
                                                    if total_v >= max_entries
                                                        || started.elapsed() >= deadline
                                                    {
                                                        tr_ref.store(true, Ordering::Relaxed);
                                                        return false;
                                                    }
                                                }
                                                if (attrs & ATTR_REPARSE) != 0 {
                                                    return true;
                                                }
                                                if (attrs & ATTR_DIR) != 0 {
                                                    if depth < 14 {
                                                        let mut child = Vec::with_capacity(
                                                            dir.len() + name.len() + 2,
                                                        );
                                                        child.extend_from_slice(&dir);
                                                        if !has_slash {
                                                            child.push(b'\\' as u16);
                                                        }
                                                        child.extend_from_slice(name);
                                                        stack.push((child, depth + 1));
                                                    }
                                                } else {
                                                    sub_bytes = sub_bytes.saturating_add(sz);
                                                    sub_files = sub_files.saturating_add(1);
                                                    let min_in_heap = local_heap
                                                        .peek()
                                                        .map(|r| r.0.size)
                                                        .unwrap_or(0);
                                                    if (local_heap.len() < top_n_files
                                                        || sz > min_in_heap)
                                                        && (sz >= 10 * 1024 * 1024
                                                            || local_heap.len() < top_n_files)
                                                    {
                                                        let fname = String::from_utf16_lossy(name);
                                                        let mut full_dir =
                                                            String::from_utf16_lossy(&dir);
                                                        if let Some(stripped) =
                                                            full_dir.strip_prefix(r"\\?\UNC\")
                                                        {
                                                            full_dir = format!(r"\\{stripped}");
                                                        } else if let Some(stripped) =
                                                            full_dir.strip_prefix(r"\\?\")
                                                        {
                                                            full_dir = stripped.to_string();
                                                        }
                                                        let full_path = if has_slash {
                                                            format!("{full_dir}{fname}")
                                                        } else {
                                                            format!(r"{full_dir}\{fname}")
                                                        };
                                                        let ext = Path::new(&fname)
                                                            .extension()
                                                            .and_then(|s| s.to_str())
                                                            .map(|s| {
                                                                format!(
                                                                    ".{}",
                                                                    s.to_ascii_lowercase()
                                                                )
                                                            })
                                                            .unwrap_or_default();
                                                        push_top_file(
                                                            &mut local_heap,
                                                            top_n_files,
                                                            sz,
                                                            full_path,
                                                            fname,
                                                            ext,
                                                        );
                                                    }
                                                }
                                                true
                                            },
                                        );
                                    }
                                    let rem = local_vis & 255;
                                    if rem > 0 {
                                        vis_ref.fetch_add(rem, Ordering::Relaxed);
                                    }
                                    local_dirs.push(SpaceEntry {
                                        name: child_name.clone(),
                                        path: child_path.to_string_lossy().into_owned(),
                                        size_bytes: sub_bytes,
                                        file_count: sub_files,
                                        percent_of_parent: 0.0,
                                        is_dir: true,
                                        extension: String::new(),
                                    });
                                }
                                (local_dirs, local_heap)
                            })
                        })
                        .collect();
                    handles.into_iter().filter_map(|h| h.join().ok()).collect()
                })
            };

        truncated = trunc_flag.load(Ordering::Relaxed);
        for (l_dirs, l_heap) in worker_results {
            for d in l_dirs {
                total_bytes = total_bytes.saturating_add(d.size_bytes);
                total_files = total_files.saturating_add(d.file_count);
                dir_entries.push(d);
            }
            for Reverse(item) in l_heap {
                push_top_file(
                    &mut top_heap,
                    top_n_files,
                    item.size,
                    item.path,
                    item.name,
                    item.ext,
                );
            }
        }
    }

    #[cfg(not(windows))]
    {
        let mut visited = 0usize;
        let mut trunc_local = false;
        for (child_name, child_path) in child_dirs {
            if started.elapsed() >= deadline || visited >= max_entries {
                trunc_local = true;
                break;
            }
            let mut sub_bytes = 0u64;
            let mut sub_files = 0u64;
            let mut stack = vec![(child_path.clone(), 0usize)];
            while let Some((dir, depth)) = stack.pop() {
                if visited >= max_entries || (visited & 1023 == 0 && started.elapsed() >= deadline)
                {
                    trunc_local = true;
                    break;
                }
                let Ok(iter) = std::fs::read_dir(&dir) else {
                    continue;
                };
                for ent in iter.flatten() {
                    visited += 1;
                    if visited >= max_entries {
                        trunc_local = true;
                        break;
                    }
                    let ep = ent.path();
                    let Ok(meta) = std::fs::symlink_metadata(&ep) else {
                        continue;
                    };
                    if meta.file_type().is_symlink() {
                        continue;
                    }
                    if meta.is_dir() {
                        if depth < 14 {
                            stack.push((ep, depth + 1));
                        }
                    } else {
                        let sz = meta.len();
                        sub_bytes = sub_bytes.saturating_add(sz);
                        sub_files = sub_files.saturating_add(1);
                        if sz >= 10 * 1024 * 1024 || top_heap.len() < top_n_files {
                            let fname = ent.file_name().to_string_lossy().into_owned();
                            let ext = ep
                                .extension()
                                .and_then(|s| s.to_str())
                                .map(|s| format!(".{}", s.to_ascii_lowercase()))
                                .unwrap_or_default();
                            push_top_file(
                                &mut top_heap,
                                top_n_files,
                                sz,
                                ep.to_string_lossy().into_owned(),
                                fname,
                                ext,
                            );
                        }
                    }
                }
            }
            total_bytes = total_bytes.saturating_add(sub_bytes);
            total_files = total_files.saturating_add(sub_files);
            dir_entries.push(SpaceEntry {
                name: child_name,
                path: child_path.to_string_lossy().into_owned(),
                size_bytes: sub_bytes,
                file_count: sub_files,
                percent_of_parent: 0.0,
                is_dir: true,
                extension: String::new(),
            });
        }
        truncated = trunc_local;
    }

    if root_files_count > 0 {
        dir_entries.push(SpaceEntry {
            name: "（当前目录散落文件）".into(),
            path: normalized.clone(),
            size_bytes: root_files_bytes,
            file_count: root_files_count,
            percent_of_parent: 0.0,
            is_dir: false,
            extension: String::new(),
        });
    }

    dir_entries.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    dir_entries.truncate(50);
    for d in &mut dir_entries {
        d.percent_of_parent = if total_bytes > 0 {
            ((d.size_bytes as f64 / total_bytes as f64) * 100.0) as f32
        } else {
            0.0
        };
    }

    let mut largest_files: Vec<SpaceEntry> = top_heap
        .into_iter()
        .map(|Reverse(r)| SpaceEntry {
            name: r.name,
            path: r.path,
            size_bytes: r.size,
            file_count: 1,
            percent_of_parent: if total_bytes > 0 {
                ((r.size as f64 / total_bytes as f64) * 100.0) as f32
            } else {
                0.0
            },
            is_dir: false,
            extension: r.ext,
        })
        .collect();
    largest_files.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));

    Ok(SpaceAnalysisResult {
        root: normalized,
        total_scanned_bytes: total_bytes,
        total_files,
        elapsed_ms: started.elapsed().as_millis() as u64,
        truncated,
        directories: dir_entries,
        largest_files,
    })
}

fn push_top_file(
    heap: &mut BinaryHeap<Reverse<FileRank>>,
    cap: usize,
    size: u64,
    path: String,
    name: String,
    ext: String,
) {
    if heap.len() < cap {
        heap.push(Reverse(FileRank { size, path, name, ext }));
    } else if let Some(Reverse(min_item)) = heap.peek() {
        if size > min_item.size {
            heap.pop();
            heap.push(Reverse(FileRank { size, path, name, ext }));
        }
    }
}

// ==================== App Cache Scanner & Cleaner ====================

pub mod desktop_cache;

struct CacheRule {
    id: &'static str,
    category: &'static str,
    label: &'static str,
    friendly_desc: &'static str,
    paths: Vec<PathBuf>,
    can_clean: bool,
    needs_elevation: bool,
    safe_default: bool,
    advice: &'static str,
}

fn detect_steam_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use crate::core::types::RegHive;
        use crate::core::win_util::reg;
        if let Some((raw, _)) =
            reg::read_string(RegHive::Hkcu, r"Software\Valve\Steam", "SteamPath", false)
        {
            let p = PathBuf::from(raw.replace('/', "\\"));
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    let fallback = PathBuf::from(r"C:\Program Files (x86)\Steam");
    fallback.is_dir().then_some(fallback)
}

fn detect_wechat_files_dir(profile: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use crate::core::types::RegHive;
        use crate::core::win_util::reg;
        if let Some((raw, _)) =
            reg::read_string(RegHive::Hkcu, r"Software\Tencent\WeChat", "FileSavePath", false)
        {
            let trimmed = raw.trim();
            if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("MyDocument:") {
                let p = PathBuf::from(trimmed).join("WeChat Files");
                if p.is_dir() {
                    return Some(p);
                }
                let direct = PathBuf::from(trimmed);
                if direct.is_dir() {
                    return Some(direct);
                }
            }
        }
    }
    let docs = PathBuf::from(profile).join(r"Documents\WeChat Files");
    if docs.is_dir() {
        return Some(docs);
    }
    let xwechat = PathBuf::from(profile).join(r"Documents\xwechat_files");
    xwechat.is_dir().then_some(xwechat)
}

fn collect_wsl_vhdx_files(local: &str) -> (u64, u64, String) {
    let mut total = 0u64;
    let mut count = 0u64;
    let mut first_dir = String::new();

    let pkgs = PathBuf::from(local).join("Packages");
    if let Ok(rd) = std::fs::read_dir(&pkgs) {
        for ent in rd.flatten() {
            let ls = ent.path().join("LocalState");
            let vhdx = ls.join("ext4.vhdx");
            if vhdx.is_file() {
                if let Ok(m) = std::fs::metadata(&vhdx) {
                    total = total.saturating_add(m.len());
                    count += 1;
                    if first_dir.is_empty() {
                        first_dir = ls.to_string_lossy().into_owned();
                    }
                }
            }
        }
    }
    for sub in [r"Docker\wsl\disk", r"Docker\wsl\data", r"wsl"] {
        let dir = PathBuf::from(local).join(sub);
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.extension()
                    .and_then(|s| s.to_str())
                    .map(|e| e.eq_ignore_ascii_case("vhdx"))
                    .unwrap_or(false)
                {
                    if let Ok(m) = std::fs::metadata(&p) {
                        total = total.saturating_add(m.len());
                        count += 1;
                        if first_dir.is_empty() {
                            first_dir = dir.to_string_lossy().into_owned();
                        }
                    }
                }
            }
        }
    }
    (total, count, first_dir)
}

fn env_join(base: &str, rel: &str) -> Option<PathBuf> {
    let b = base.trim();
    if b.is_empty() {
        return None;
    }
    let bp = Path::new(b);
    if !bp.is_absolute() {
        return None;
    }
    if rel.is_empty() {
        Some(bp.to_path_buf())
    } else {
        Some(bp.join(rel))
    }
}

fn env_paths(pairs: &[(&str, &str)]) -> Vec<PathBuf> {
    pairs
        .iter()
        .filter_map(|(base, rel)| env_join(base, rel))
        .collect()
}

fn build_cache_rules() -> Vec<CacheRule> {
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let roaming = std::env::var("APPDATA").unwrap_or_default();
    let profile = std::env::var("USERPROFILE").unwrap_or_default();
    let temp = std::env::var("TEMP").unwrap_or_default();
    let sysroot = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let progdata = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into());

    let mut steam_paths = env_paths(&[(&local, r"Steam\htmlcache")]);
    if let Some(sd) = detect_steam_dir() {
        if sd.is_absolute() {
            steam_paths.push(sd.join(r"appcache\httpcache"));
            steam_paths.push(sd.join(r"depotcache"));
        }
    }

    vec![
        CacheRule {
            id: "user_temp",
            category: "system",
            label: "用户临时文件 (%TEMP%)",
            friendly_desc: "软件安装和运行留下的临时文件，清理不影响已安装程序与个人文档。",
            paths: env_paths(&[(&temp, "")]),
            can_clean: true,
            needs_elevation: false,
            safe_default: true,
            advice: "推荐安全清理",
        },
        CacheRule {
            id: "chrome_cache",
            category: "browser",
            label: "Chrome 网页与脚本缓存",
            friendly_desc: "仅清理网页图片/JS 缓存，不会删除书签、密码、登录状态与历史记录。",
            paths: env_paths(&[
                (&local, r"Google\Chrome\User Data\Default\Cache\Cache_Data"),
                (&local, r"Google\Chrome\User Data\Default\Code Cache"),
                (&local, r"Google\Chrome\User Data\Default\GPUCache"),
            ]),
            can_clean: true,
            needs_elevation: false,
            safe_default: true,
            advice: "推荐安全清理（建议先关 Chrome）",
        },
        CacheRule {
            id: "edge_cache",
            category: "browser",
            label: "Edge 网页与脚本缓存",
            friendly_desc: "仅清理网页图片/JS 缓存，不会删除收藏夹、密码与登录状态。",
            paths: env_paths(&[
                (&local, r"Microsoft\Edge\User Data\Default\Cache\Cache_Data"),
                (&local, r"Microsoft\Edge\User Data\Default\Code Cache"),
                (&local, r"Microsoft\Edge\User Data\Default\GPUCache"),
            ]),
            can_clean: true,
            needs_elevation: false,
            safe_default: true,
            advice: "推荐安全清理（建议先关 Edge）",
        },
        CacheRule {
            id: "vscode_cache",
            category: "dev",
            label: "VS Code 缓存与历史数据",
            friendly_desc: "编辑器界面与 V8 编译缓存，清理后不会丢失插件、代码和设置。",
            paths: env_paths(&[
                (&roaming, r"Code\Cache"),
                (&roaming, r"Code\CachedData"),
                (&roaming, r"Code\CachedExtensionVSIXs"),
                (&roaming, r"Code\GPUCache"),
            ]),
            can_clean: true,
            needs_elevation: false,
            safe_default: true,
            advice: "推荐安全清理",
        },
        CacheRule {
            id: "npm_cache",
            category: "dev",
            label: "npm 下载缓存",
            friendly_desc: "Node.js 安装依赖时缓存的压缩包，清理后下次装包会重新下载。",
            paths: env_paths(&[(&local, "npm-cache")]),
            can_clean: true,
            needs_elevation: false,
            safe_default: false,
            advice: "按需清理（不影响现有项目）",
        },
        CacheRule {
            id: "pip_cache",
            category: "dev",
            label: "Python pip 下载缓存",
            friendly_desc: "pip 安装 Python 库时缓存的 wheel 包，清理后不影响已装环境。",
            paths: env_paths(&[(&local, r"pip\cache")]),
            can_clean: true,
            needs_elevation: false,
            safe_default: false,
            advice: "按需清理",
        },
        CacheRule {
            id: "dx_shader",
            category: "game",
            label: "DirectX 着色器缓存",
            friendly_desc: "显卡预编译着色器，清理可释放空间或解决个别游戏花屏（首次进游戏会重建）。",
            paths: env_paths(&[(&local, "D3DSCache")]),
            can_clean: true,
            needs_elevation: false,
            safe_default: false,
            advice: "按需清理",
        },
        CacheRule {
            id: "nvidia_shader",
            category: "game",
            label: "NVIDIA 显卡着色器缓存",
            friendly_desc: "N 卡 DX/OpenGL/OptiX 预编译缓存，清理不影响驱动与设置（更新显卡驱动或游戏卡顿时可清）。",
            paths: env_paths(&[
                (&local, r"NVIDIA\DXCache"),
                (&local, r"NVIDIA\GLCache"),
                (&local, r"NVIDIA\OptixCache"),
            ]),
            can_clean: true,
            needs_elevation: false,
            safe_default: false,
            advice: "按需清理（游戏首次加载会重新编译）",
        },
        CacheRule {
            id: "steam_cache",
            category: "game",
            label: "Steam 商店网页与下载缓存",
            friendly_desc: "自动识别 Steam 安装路径，仅清理内置浏览器缓存与临时下载包，绝不删已装游戏与存档。",
            paths: steam_paths,
            can_clean: true,
            needs_elevation: false,
            safe_default: true,
            advice: "推荐安全清理",
        },
        CacheRule {
            id: "cursor_cache",
            category: "ai",
            label: "Cursor 编辑器界面缓存",
            friendly_desc: "仅清理 Electron 界面与编译缓存，不会删除对话记录、规则、插件或登录态。",
            paths: env_paths(&[
                (&roaming, r"Cursor\Cache"),
                (&roaming, r"Cursor\CachedData"),
                (&roaming, r"Cursor\Code Cache"),
                (&roaming, r"Cursor\GPUCache"),
            ]),
            can_clean: true,
            needs_elevation: false,
            safe_default: true,
            advice: "推荐安全清理（建议先关 Cursor）",
        },
        CacheRule {
            id: "claude_cache",
            category: "ai",
            label: "Claude 桌面端网页缓存",
            friendly_desc: "仅清理客户端界面与 GPU 缓存，不影响账号登录与云端对话。",
            paths: env_paths(&[
                (&roaming, r"Claude\Cache"),
                (&roaming, r"Claude\Code Cache"),
                (&roaming, r"Claude\GPUCache"),
            ]),
            can_clean: true,
            needs_elevation: false,
            safe_default: true,
            advice: "推荐安全清理",
        },
        CacheRule {
            id: "cargo_cache",
            category: "dev",
            label: "Rust Cargo 下载压缩包缓存",
            friendly_desc: "Cargo 拉取的 .crate 源码压缩包缓存，清理不影响已编译项目，下次离线编译需重新下载。",
            paths: env_paths(&[(&profile, r".cargo\registry\cache")]),
            can_clean: true,
            needs_elevation: false,
            safe_default: false,
            advice: "按需清理（适合 Rust 开发者）",
        },
        CacheRule {
            id: "wechat_logs",
            category: "social",
            label: "微信运行日志与临时缓存",
            friendly_desc: "仅清理微信运行日志，绝对不碰聊天记录、图片、视频和收发文件。",
            paths: env_paths(&[
                (&roaming, r"Tencent\WeChat\log"),
                (&roaming, r"Tencent\xwechat\log"),
            ]),
            can_clean: true,
            needs_elevation: false,
            safe_default: true,
            advice: "安全清理（仅日志，不动聊天记录）",
        },
        CacheRule {
            id: "dingtalk_cache",
            category: "social",
            label: "钉钉界面与网页缓存",
            friendly_desc: "仅清理钉钉浏览器与 GPU 缓存，不删除聊天记录与接收文件。",
            paths: env_paths(&[
                (&roaming, r"DingTalk\Cache"),
                (&roaming, r"DingTalk\GPUCache"),
            ]),
            can_clean: true,
            needs_elevation: false,
            safe_default: true,
            advice: "推荐安全清理",
        },
        CacheRule {
            id: "feishu_cache",
            category: "social",
            label: "飞书界面与网页缓存",
            friendly_desc: "仅清理飞书桌面端网页与 GPU 缓存，不删除云文档与聊天记录。",
            paths: env_paths(&[
                (&local, r"LarkShell\Cache"),
                (&roaming, r"LarkShell\Cache"),
                (&roaming, r"LarkShell\GPUCache"),
            ]),
            can_clean: true,
            needs_elevation: false,
            safe_default: true,
            advice: "推荐安全清理",
        },
        CacheRule {
            id: "netease_cache",
            category: "social",
            label: "网易云音乐试听缓存",
            friendly_desc: "在线听歌缓存的临时音频片段，不影响歌单与已下载的无损音乐。",
            paths: env_paths(&[(&local, r"Netease\CloudMusic\Cache")]),
            can_clean: true,
            needs_elevation: false,
            safe_default: false,
            advice: "按需清理",
        },
        CacheRule {
            id: "win_crash_user",
            category: "system",
            label: "应用崩溃转储与错误报告",
            friendly_desc: "程序闪退生成的 dump 和 WER 诊断日志，平时一般用不到。",
            paths: env_paths(&[
                (&local, "CrashDumps"),
                (&local, r"Microsoft\Windows\WER"),
            ]),
            can_clean: true,
            needs_elevation: false,
            safe_default: true,
            advice: "推荐安全清理",
        },
        CacheRule {
            id: "windows_temp",
            category: "system",
            label: "系统临时目录 (Windows\\Temp)",
            friendly_desc: "系统服务和驱动安装残留的临时文件，需要管理员权限。",
            paths: env_paths(&[(&sysroot, "Temp")]),
            can_clean: true,
            needs_elevation: true,
            safe_default: true,
            advice: "需管理员授权，可安全清理",
        },
        CacheRule {
            id: "wu_cache",
            category: "system",
            label: "Windows 更新下载缓存",
            friendly_desc: "已安装完毕的系统更新安装包残留（SoftwareDistribution\\Download）。",
            paths: env_paths(&[(&sysroot, r"SoftwareDistribution\Download")]),
            can_clean: true,
            needs_elevation: true,
            safe_default: false,
            advice: "需管理员授权（无进行中更新时可清）",
        },
        CacheRule {
            id: "delivery_opt",
            category: "system",
            label: "传递优化缓存 (Delivery Optimization)",
            friendly_desc: "Windows 商店与系统更新分片缓存，常堆积数百 MB 到数 GB。",
            paths: env_paths(&[(
                &sysroot,
                r"ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache",
            )]),
            can_clean: true,
            needs_elevation: true,
            safe_default: true,
            advice: "需管理员授权，可安全清理",
        },
        CacheRule {
            id: "wer_programdata",
            category: "system",
            label: "系统级错误报告队列",
            friendly_desc: "Windows 系统级 WER 报错报告归档。",
            paths: env_paths(&[(&progdata, r"Microsoft\Windows\WER")]),
            can_clean: true,
            needs_elevation: true,
            safe_default: true,
            advice: "需管理员授权，可安全清理",
        },
    ]
}

fn query_recycle_bin() -> (u64, u64) {
    #[cfg(windows)]
    {
        use std::mem::{size_of, zeroed};
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
        let mut info: SHQUERYRBINFO = unsafe { zeroed() };
        info.cbSize = size_of::<SHQUERYRBINFO>() as u32;
        if unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) }.is_ok() {
            return (info.i64Size.max(0) as u64, info.i64NumItems.max(0) as u64);
        }
    }
    (0, 0)
}

pub fn scan_app_caches() -> AppResult<Vec<AppCacheItem>> {
    scan_app_caches_with_options(true, None)
}

/// Scans application & system caches. Pass `include_readonly = false` during one-click health check
/// to avoid walking up to 200k+ personal chat/AI model/WSL files that are never marked cleanable.
pub fn scan_app_caches_with_options(
    include_readonly: bool,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> AppResult<Vec<AppCacheItem>> {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let rules = build_cache_rules();
    let profile = std::env::var("USERPROFILE").unwrap_or_default();
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let mut readonly_dirs: Vec<(&str, &str, &str, PathBuf, &str)> = Vec::new();
    if include_readonly {
        let ollama_dir = std::env::var("OLLAMA_MODELS")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(&profile).join(r".ollama\models"));
        let lmstudio_dir = {
            let a = PathBuf::from(&profile).join(r".lmstudio\models");
            if a.is_dir() {
                a
            } else {
                PathBuf::from(&profile).join(r".cache\lm-studio")
            }
        };
        readonly_dirs = vec![
            (
                "ollama_models",
                "Ollama 本地大模型权重（只读）",
                "本地下载的 LLM 模型文件（常占几十 GB）；如需删除请用 ollama rm 或手动打开目录。",
                ollama_dir,
                "只读展示 · 防误删模型",
            ),
            (
                "lmstudio_models",
                "LM Studio 本地模型目录（只读）",
                "LM Studio 下载的 GGUF/MLX 模型权重目录；仅统计体积供定位。",
                lmstudio_dir,
                "只读展示 · 防误删模型",
            ),
            (
                "antigravity_data",
                "Antigravity 对话与缓存目录（只读）",
                "包含本地会话记录、产物与插件缓存；请按需手动检查。",
                PathBuf::from(&profile).join(r".gemini\antigravity"),
                "只读展示 · 防误删记录",
            ),
            (
                "qq_files",
                "QQ 聊天记录与文件目录（只读）",
                "包含 QQ 接收的图片、视频与文件，建议在 QQ 设置 → 存储空间中清理。",
                PathBuf::from(&profile).join(r"Documents\Tencent Files"),
                "只读展示 · 绝不自动删除",
            ),
        ];
        if let Some(wc) = detect_wechat_files_dir(&profile) {
            readonly_dirs.push((
                "wechat_files",
                "微信聊天记录与文件目录（只读）",
                "自动识别微信存储路径（含聊天图片/视频/文档），建议在微信设置 → 文件管理内清理。",
                wc,
                "只读展示 · 绝不自动删除",
            ));
        }
    }

    // Parallel bounded NVMe directory scan (~4x-8x faster than serial traversal, capped at 6 workers).
    let rule_cursor = AtomicUsize::new(0);
    let (rb, rule_items, ro_items, wsl_res) = std::thread::scope(|s| {
        let h_rb = s.spawn(query_recycle_bin);
        let h_wsl = if include_readonly {
            Some(s.spawn(|| collect_wsl_vhdx_files(&local)))
        } else {
            None
        };

        let rule_workers = rules.len().clamp(1, 6);
        let rule_handles: Vec<_> = (0..rule_workers)
            .map(|_| {
                let rules_ref = &rules;
                let cur_ref = &rule_cursor;
                s.spawn(move || {
                    let mut local_out = Vec::new();
                    loop {
                        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                            break;
                        }
                        let idx = cur_ref.fetch_add(1, Ordering::Relaxed);
                        if idx >= rules_ref.len() {
                            break;
                        }
                        let rule = &rules_ref[idx];
                        let mut total = 0u64;
                        let mut count = 0u64;
                        let mut any_exists = false;
                        let mut primary_path = String::new();
                        for p in &rule.paths {
                            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                                break;
                            }
                            if primary_path.is_empty() {
                                primary_path = p.to_string_lossy().into_owned();
                            }
                            if p.exists() {
                                any_exists = true;
                                let (b, c) =
                                    win_util::dir_size_limited_cancelable(p, 8, 50_000, cancel);
                                total = total.saturating_add(b);
                                count = count.saturating_add(c);
                            }
                        }
                        local_out.push(AppCacheItem {
                            id: rule.id.into(),
                            category: rule.category.into(),
                            label: rule.label.into(),
                            friendly_desc: rule.friendly_desc.into(),
                            path: primary_path,
                            size_bytes: total,
                            file_count: count,
                            exists: any_exists,
                            can_clean: rule.can_clean && any_exists,
                            needs_elevation: rule.needs_elevation,
                            safe_default: rule.safe_default && total > 0,
                            advice: rule.advice.into(),
                        });
                    }
                    local_out
                })
            })
            .collect();

        let ro_handles: Vec<_> = readonly_dirs
            .iter()
            .filter(|(_, _, _, path, _)| path.is_dir())
            .map(|(id, label, desc, path, advice)| {
                let id = *id;
                let label = *label;
                let desc = *desc;
                let advice = *advice;
                s.spawn(move || {
                    let (sz, cnt) =
                        win_util::dir_size_limited_cancelable(path, 6, 40_000, cancel);
                    if sz >= 10 * 1024 * 1024 {
                        Some(AppCacheItem {
                            id: id.into(),
                            category: "readonly_app".into(),
                            label: label.into(),
                            friendly_desc: desc.into(),
                            path: path.to_string_lossy().into_owned(),
                            size_bytes: sz,
                            file_count: cnt,
                            exists: true,
                            can_clean: false,
                            needs_elevation: false,
                            safe_default: false,
                            advice: advice.into(),
                        })
                    } else {
                        None
                    }
                })
            })
            .collect();

        let mut all_rules = Vec::with_capacity(rules.len());
        for h in rule_handles {
            if let Ok(part) = h.join() {
                all_rules.extend(part);
            }
        }
        let mut all_ro = Vec::new();
        for h in ro_handles {
            if let Ok(Some(item)) = h.join() {
                all_ro.push(item);
            }
        }
        (
            h_rb.join().unwrap_or((0, 0)),
            all_rules,
            all_ro,
            h_wsl
                .and_then(|h| h.join().ok())
                .unwrap_or_else(|| (0, 0, String::new())),
        )
    });

    let mut items = Vec::with_capacity(rule_items.len() + ro_items.len() + 4);
    let (rb_bytes, rb_count) = rb;
    items.push(AppCacheItem {
        id: "recycle_bin".into(),
        category: "system".into(),
        label: "回收站".into(),
        friendly_desc: "已删除但尚未彻底释放空间的文件（清空后无法从回收站还原）。".into(),
        path: r"shell:RecycleBinFolder".into(),
        size_bytes: rb_bytes,
        file_count: rb_count,
        exists: true,
        can_clean: true,
        needs_elevation: false,
        safe_default: false,
        advice: "清空前请确认无误删文件".into(),
    });
    items.extend(rule_items);
    items.extend(ro_items);

    let (wsl_sz, wsl_cnt, wsl_dir) = wsl_res;
    if wsl_sz > 0 {
        items.push(AppCacheItem {
            id: "wsl_vhdx".into(),
            category: "readonly_app".into(),
            label: "WSL2 / Docker 虚拟磁盘 (.vhdx)".into(),
            friendly_desc: "Linux 子系统与 Docker 镜像虚拟磁盘（只增不减），可在「系统偏好 → WSL2」启用 sparseVhd 或压缩释放。".into(),
            path: wsl_dir,
            size_bytes: wsl_sz,
            file_count: wsl_cnt,
            exists: true,
            can_clean: false,
            needs_elevation: false,
            safe_default: false,
            advice: "只读展示 · 勿直接删除".into(),
        });
    }

    // Read-only system giant files hint
    for (id, label, desc, path, advice) in [
        (
            "hiberfil",
            "休眠文件 (hiberfil.sys)",
            "用于休眠和快速启动的系统镜像文件；如需释放请到「电源与休眠唤醒」关闭休眠。",
            r"C:\hiberfil.sys",
            "只读展示 · 不可直接删除",
        ),
        (
            "pagefile",
            "虚拟内存页面文件 (pagefile.sys)",
            "物理内存吃紧时的系统交换文件，由 Windows 自动托管。",
            r"C:\pagefile.sys",
            "只读展示 · 建议保持系统托管",
        ),
    ] {
        let sz = win_util::locked_file_size(path).unwrap_or(0);
        if sz > 0 {
            items.push(AppCacheItem {
                id: id.into(),
                category: "readonly".into(),
                label: label.into(),
                friendly_desc: desc.into(),
                path: path.into(),
                size_bytes: sz,
                file_count: 1,
                exists: true,
                can_clean: false,
                needs_elevation: false,
                safe_default: false,
                advice: advice.into(),
            });
        }
    }

    items.sort_by(|a, b| {
        b.can_clean
            .cmp(&a.can_clean)
            .then_with(|| b.size_bytes.cmp(&a.size_bytes))
    });
    Ok(items)
}

const MAX_CLEAN_DEPTH: usize = 16;

fn normalize_cmp_path(p: &Path) -> String {
    p.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

/// Validates that `dir` is a safe concrete cache directory root before recursively deleting its contents.
/// Rejects empty paths, relative paths, drive roots, `%USERPROFILE%`/system roots, `..`,
/// UNC/device paths, and symlinks / NTFS junctions / reparse points on the root directory itself.
pub(crate) fn is_safe_clean_root(dir: &Path) -> bool {
    let raw = dir.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c == '\0' || c.is_control()) {
        return false;
    }
    if !dir.is_absolute() {
        return false;
    }
    let slashed = trimmed.replace('/', "\\");
    if slashed.starts_with(r"\\") || slashed.starts_with(r"\??\") {
        return false;
    }
    if dir
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return false;
    }
    // Reject drive roots (e.g. `C:\`, `D:\`) and shallow 1-char roots.
    if dir.parent().is_none() {
        return false;
    }
    let norm = normalize_cmp_path(dir);
    if norm.len() <= 2 {
        return false;
    }

    // Never allow cleaning top-level user/system directories directly (e.g. if %TEMP% is misconfigured).
    for env_key in [
        "USERPROFILE",
        "SystemRoot",
        "WINDIR",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
        "LOCALAPPDATA",
        "APPDATA",
    ] {
        if let Ok(val) = std::env::var(env_key) {
            let vnorm = normalize_cmp_path(Path::new(val.trim()));
            if !vnorm.is_empty() && norm == vnorm {
                return false;
            }
        }
    }

    // Refuse symlinks, NTFS junctions, and any Windows reparse point on the root itself.
    if win_util::is_reparse_point_or_symlink(dir) {
        return false;
    }
    match std::fs::symlink_metadata(dir) {
        Ok(meta) => meta.is_dir(),
        Err(_) => false,
    }
}

fn clear_dir_contents_bounded(dir: &Path, canon_root: &Path, depth: usize) -> (u64, u64) {
    if depth > MAX_CLEAN_DEPTH || win_util::is_reparse_point_or_symlink(dir) {
        return (0, 1);
    }
    let mut freed = 0u64;
    let mut skipped = 0u64;
    let Ok(rd) = std::fs::read_dir(dir) else {
        return (0, 1);
    };
    for entry in rd {
        let Ok(ent) = entry else {
            skipped = skipped.saturating_add(1);
            continue;
        };
        let p = ent.path();
        if win_util::is_reparse_point_or_symlink(&p) {
            skipped = skipped.saturating_add(1);
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            skipped = skipped.saturating_add(1);
            continue;
        };
        if meta.is_dir() {
            if depth >= MAX_CLEAN_DEPTH {
                skipped = skipped.saturating_add(1);
                continue;
            }
            // Verify canonical containment inside `canon_root` before recursing.
            match std::fs::canonicalize(&p) {
                Ok(cp) if cp.starts_with(canon_root) => {
                    let (f, s) = clear_dir_contents_bounded(&p, canon_root, depth + 1);
                    freed = freed.saturating_add(f);
                    skipped = skipped.saturating_add(s);
                    let _ = std::fs::remove_dir(&p);
                }
                _ => {
                    skipped = skipped.saturating_add(1);
                }
            }
        } else {
            let sz = meta.len();
            if std::fs::remove_file(&p).is_ok() {
                freed = freed.saturating_add(sz);
            } else {
                skipped = skipped.saturating_add(1);
            }
        }
    }
    (freed, skipped)
}

fn clear_dir_contents(dir: &Path) -> (u64, u64) {
    if !is_safe_clean_root(dir) {
        return (0, 0);
    }
    let Ok(canon_root) = std::fs::canonicalize(dir) else {
        return (0, 0);
    };
    clear_dir_contents_bounded(dir, &canon_root, 0)
}

pub fn clean_extra_elevated_target(target: &str) -> Option<AppResult<Value>> {
    let sysroot = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let progdata = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into());
    let dir = match target {
        "delivery_opt" => env_join(
            &sysroot,
            r"ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache",
        )?,
        "wer_programdata" => env_join(&progdata, r"Microsoft\Windows\WER")?,
        _ => return None,
    };
    if dir.exists() && !is_safe_clean_root(&dir) {
        return Some(Err(AppError::InvalidInput(format!(
            "拒绝清理符号链接、重解析点或非法目录: {}",
            dir.display()
        ))));
    }
    let (freed, skipped) = clear_dir_contents(&dir);
    Some(Ok(json!({ "target": target, "freedBytes": freed, "skipped": skipped })))
}

pub struct AppCacheCleanAction;

impl ActionHandler for AppCacheCleanAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "hardware.cache.clean".into(),
            module: "hardware".into(),
            title: "批量清理应用与系统缓存".into(),
            description: "清理勾选的浏览器、开发工具、临时目录与系统缓存（自动跳过符号链接/重解析点与占用文件）".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: false,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let ids: Vec<String> = serde_json::from_value(
            input
                .get("ids")
                .cloned()
                .ok_or_else(|| AppError::InvalidInput("请至少勾选一项缓存".into()))?,
        )?;
        if ids.is_empty() {
            return Err(AppError::InvalidInput("请至少勾选一项缓存".into()));
        }
        let rules = build_cache_rules();
        for id in &ids {
            if id != "recycle_bin" && !rules.iter().any(|r| r.id == id) {
                return Err(AppError::InvalidInput(format!("不允许的缓存项: {id}")));
            }
        }
        let needs_elev = ids.iter().any(|id| {
            rules
                .iter()
                .find(|r| r.id == id)
                .map(|r| r.needs_elevation)
                .unwrap_or(false)
        });
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("清理勾选的 {} 项缓存目录（占用文件自动跳过）", ids.len()),
            requires_elevation: needs_elev,
            risk: RiskLevel::Elevated,
            before: json!({ "ids": ids }),
            after: json!({ "cleaned": true }),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let ids: Vec<String> = serde_json::from_value(
            input
                .get("ids")
                .cloned()
                .ok_or_else(|| AppError::InvalidInput("请至少勾选一项缓存".into()))?,
        )?;
        if ids.is_empty() {
            return Err(AppError::InvalidInput("请至少勾选一项缓存".into()));
        }
        let rules = build_cache_rules();
        // Validate ALL requested IDs up front BEFORE mutating the Recycle Bin or any directory.
        for id in &ids {
            if id != "recycle_bin" && !rules.iter().any(|r| r.id == id) {
                return Err(AppError::InvalidInput(format!("不允许的缓存项: {id}")));
            }
        }

        let mut total_freed = 0u64;
        let mut total_skipped = 0u64;
        let mut used_elev = false;
        let mut cleaned_names = Vec::new();

        for id in ids {
            if id == "recycle_bin" {
                let (before_b, before_items) = query_recycle_bin();
                if before_items > 0 || before_b > 0 {
                    #[cfg(windows)]
                    {
                        use windows::core::PCWSTR;
                        use windows::Win32::UI::Shell::{
                            SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI,
                            SHERB_NOSOUND,
                        };
                        const E_UNEXPECTED_HR: i32 = 0x8000_FFFFu32 as i32;
                        let res = unsafe {
                            SHEmptyRecycleBinW(
                                None,
                                PCWSTR::null(),
                                SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
                            )
                        };
                        if let Err(e) = res {
                            // E_UNEXPECTED is returned by Windows when the Recycle Bin is already empty.
                            if e.code().0 != E_UNEXPECTED_HR {
                                return Err(AppError::System(format!(
                                    "清空回收站失败 (hr=0x{:08X}): {e}",
                                    e.code().0 as u32
                                )));
                            }
                        }
                    }
                }
                let (after_b, _) = query_recycle_bin();
                total_freed = total_freed.saturating_add(before_b.saturating_sub(after_b));
                cleaned_names.push("回收站".to_string());
                continue;
            }
            let rule = rules
                .iter()
                .find(|r| r.id == id)
                .ok_or_else(|| AppError::InvalidInput(format!("不允许的缓存项: {id}")))?;
            if !rule.can_clean {
                continue;
            }
            if rule.needs_elevation {
                let val = ctx.elevated.execute(ElevatedCommand::CleanStorageTarget {
                    target: rule.id.into(),
                })?;
                used_elev = true;
                total_freed = total_freed
                    .saturating_add(val.get("freedBytes").and_then(Value::as_u64).unwrap_or(0));
                total_skipped = total_skipped
                    .saturating_add(val.get("skipped").and_then(Value::as_u64).unwrap_or(0));
                cleaned_names.push(rule.label.to_string());
            } else {
                for p in &rule.paths {
                    if p.exists() {
                        if !is_safe_clean_root(p) {
                            total_skipped = total_skipped.saturating_add(1);
                            continue;
                        }
                        let (f, s) = clear_dir_contents(p);
                        total_freed = total_freed.saturating_add(f);
                        total_skipped = total_skipped.saturating_add(s);
                    }
                }
                cleaned_names.push(rule.label.to_string());
            }
        }

        let mb = total_freed as f64 / (1024.0 * 1024.0);
        let msg = if mb >= 1024.0 {
            format!(
                "已清理 {} 项，共释放 {:.2} GB（跳过 {} 个正在使用中的文件）",
                cleaned_names.len(),
                mb / 1024.0,
                total_skipped
            )
        } else {
            format!(
                "已清理 {} 项，共释放 {:.1} MB（跳过 {} 个正在使用中的文件）",
                cleaned_names.len(),
                mb,
                total_skipped
            )
        };
        Ok((
            msg,
            json!({
                "cleaned": cleaned_names,
                "freedBytes": total_freed,
                "skipped": total_skipped
            }),
            used_elev,
        ))
    }
}

// ==================== Memory Manager (On-Demand) ====================

pub fn get_memory_snapshot() -> AppResult<MemorySnapshot> {
    #[cfg(windows)]
    {
        use std::mem::{size_of, zeroed};
        use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
        use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

        let mut ms: MEMORYSTATUSEX = unsafe { zeroed() };
        ms.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        let _ = unsafe { GlobalMemoryStatusEx(&mut ms) };

        let total = ms.ullTotalPhys;
        let avail = ms.ullAvailPhys;
        let used = total.saturating_sub(avail);

        let mut pi: PERFORMANCE_INFORMATION = unsafe { zeroed() };
        pi.cb = size_of::<PERFORMANCE_INFORMATION>() as u32;
        let mut commit_total = 0u64;
        let mut commit_limit = 0u64;
        let mut paged_pool = 0u64;
        let mut non_paged_pool = 0u64;
        if unsafe { GetPerformanceInfo(&mut pi, pi.cb) }.is_ok() {
            let page = pi.PageSize as u64;
            commit_total = (pi.CommitTotal as u64).saturating_mul(page);
            commit_limit = (pi.CommitLimit as u64).saturating_mul(page);
            paged_pool = (pi.KernelPaged as u64).saturating_mul(page);
            non_paged_pool = (pi.KernelNonpaged as u64).saturating_mul(page);
        }

        let mut procs = win_util::list_processes_basic(false);
        let process_count = procs.len();
        procs.sort_by(|a, b| b.working_set_bytes.cmp(&a.working_set_bytes));

        let top_processes = procs
            .into_iter()
            .filter(|p| p.pid > 0 && p.working_set_bytes > 0)
            .take(40)
            .map(|p| {
                let share = if total > 0 {
                    ((p.working_set_bytes as f64 / total as f64) * 100.0) as f32
                } else {
                    0.0
                };
                let is_protected = is_protected_process_name(&p.name) || p.pid <= 4;
                let exe_path = win_util::query_process_exe_path(p.pid);
                ProcessMemoryItem {
                    pid: p.pid,
                    name: p.name,
                    working_set_bytes: p.working_set_bytes,
                    private_bytes: p.private_bytes,
                    share_percent: share,
                    exe_path,
                    is_protected,
                }
            })
            .collect();

        Ok(MemorySnapshot {
            total_bytes: total,
            used_bytes: used,
            available_bytes: avail,
            load_percent: ms.dwMemoryLoad,
            commit_total_bytes: commit_total,
            commit_limit_bytes: commit_limit,
            paged_pool_bytes: paged_pool,
            non_paged_pool_bytes: non_paged_pool,
            process_count,
            top_processes,
        })
    }
    #[cfg(not(windows))]
    Ok(MemorySnapshot {
        total_bytes: 0,
        used_bytes: 0,
        available_bytes: 0,
        load_percent: 0,
        commit_total_bytes: 0,
        commit_limit_bytes: 0,
        paged_pool_bytes: 0,
        non_paged_pool_bytes: 0,
        process_count: 0,
        top_processes: Vec::new(),
    })
}

pub fn trim_user_working_sets_excluding(excluded: &[String]) -> usize {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId,
        };

        let self_pid = std::process::id();
        // Always protect the active foreground window's process against working-set trimming stutter.
        let mut fg_pid = 0u32;
        let fg_hwnd = unsafe { GetForegroundWindow() };
        if !fg_hwnd.0.is_null() {
            unsafe {
                GetWindowThreadProcessId(fg_hwnd, Some(&mut fg_pid));
            }
        }

        let mut trimmed = 0usize;
        for p in win_util::list_processes_basic(false) {
            if p.pid <= 4
                || p.pid == self_pid
                || (fg_pid > 4 && p.pid == fg_pid)
                || is_protected_process_name(&p.name)
            {
                continue;
            }
            if excluded.iter().any(|ex| {
                let clean = ex.trim();
                !clean.is_empty()
                    && (p.name.eq_ignore_ascii_case(clean)
                        || p.name
                            .strip_suffix(".exe")
                            .or_else(|| p.name.strip_suffix(".EXE"))
                            .is_some_and(|stem| stem.eq_ignore_ascii_case(clean)))
            }) {
                continue;
            }
            if let Ok(h) = unsafe {
                OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, false, p.pid)
            } {
                if unsafe { EmptyWorkingSet(h) }.is_ok() {
                    trimmed += 1;
                }
                unsafe {
                    let _ = CloseHandle(h);
                }
            }
        }
        trimmed
    }
    #[cfg(not(windows))]
    {
        let _ = excluded;
        0
    }
}

fn trim_user_working_sets() -> usize {
    trim_user_working_sets_excluding(&[])
}

/// Elevated call: enables `SeProfileSingleProcessPrivilege` and invokes `NtSetSystemInformation(SystemMemoryListInformation = 80, MemoryPurgeStandbyList = 4)`.
pub fn purge_standby_memory_direct() -> AppResult<Value> {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use std::mem::{size_of, zeroed};
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{CloseHandle, HANDLE, LUID};
        use windows::Win32::Security::{
            AdjustTokenPrivileges, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
            TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
        };
        use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

        #[link(name = "ntdll")]
        extern "system" {
            fn NtSetSystemInformation(
                system_information_class: u32,
                system_information: *mut c_void,
                system_information_length: u32,
            ) -> i32;
        }

        let mut token = HANDLE::default();
        unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
                &mut token,
            )
        }
        .map_err(|e| AppError::System(format!("打开进程令牌失败: {e}")))?;

        let priv_w = win_util::to_wide("SeProfileSingleProcessPrivilege");
        let mut luid: LUID = unsafe { zeroed() };
        let ok = unsafe { LookupPrivilegeValueW(PCWSTR::null(), PCWSTR(priv_w.as_ptr()), &mut luid) };
        if ok.is_ok() {
            let mut tp: TOKEN_PRIVILEGES = unsafe { zeroed() };
            tp.PrivilegeCount = 1;
            tp.Privileges[0].Luid = luid;
            tp.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
            let _ = unsafe {
                AdjustTokenPrivileges(
                    token,
                    false,
                    Some(&tp),
                    size_of::<TOKEN_PRIVILEGES>() as u32,
                    None,
                    None,
                )
            };
        }
        unsafe {
            let _ = CloseHandle(token);
        }

        let mut cmd: u32 = 4; // MemoryPurgeStandbyList
        let status = unsafe {
            NtSetSystemInformation(80, (&mut cmd as *mut u32).cast::<c_void>(), size_of::<u32>() as u32)
        };
        if status < 0 {
            return Err(AppError::System(format!(
                "清理备用内存列表失败（NTSTATUS 0x{:08X}）",
                status as u32
            )));
        }
        Ok(json!({ "purged": true }))
    }
    #[cfg(not(windows))]
    Err(AppError::System("仅支持 Windows".into()))
}

pub struct MemoryOptimizeAction;

impl ActionHandler for MemoryOptimizeAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "hardware.memory.optimize".into(),
            module: "hardware".into(),
            title: "按需整理内存 / 释放备用列表".into(),
            description: "手动整理用户进程工作集或清理 Windows 备用缓存列表（绝不做后台定时狂清）".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        let (_, used, load) = crate::core::system_info::memory_info();
        Ok(json!({ "usedBytes": used, "loadPercent": load }))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let mode = input
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("working_set");
        let (label, elev) = match mode {
            "working_set" => ("整理普通进程工作集（温和，无需提权）", false),
            "standby" => ("释放系统备用内存列表（Standby List，需管理员）", true),
            "both" => ("整理进程工作集 + 释放系统备用内存列表（需管理员）", true),
            _ => return Err(AppError::InvalidInput(format!("不支持的内存整理模式: {mode}"))),
        };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: label.into(),
            requires_elevation: elev,
            risk: RiskLevel::Safe,
            before: json!({ "mode": mode }),
            after: json!({ "optimized": true }),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let mode = input
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("working_set");
        let (_, before_used, _) = crate::core::system_info::memory_info();
        let mut trimmed = 0usize;
        let mut used_elev = false;
        let mut purged_standby = false;

        let excluded: Vec<String> = input
            .get("excludeProcesses")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_else(|| crate::core::mem_guard::load_config(ctx.store).exclude_processes);

        match mode {
            "working_set" => {
                trimmed = if excluded.is_empty() {
                    trim_user_working_sets()
                } else {
                    trim_user_working_sets_excluding(&excluded)
                };
            }
            "standby" => {
                ctx.elevated.execute(ElevatedCommand::PurgeStandbyMemory)?;
                used_elev = true;
                purged_standby = true;
            }
            "both" => {
                trimmed = if excluded.is_empty() {
                    trim_user_working_sets()
                } else {
                    trim_user_working_sets_excluding(&excluded)
                };
                ctx.elevated.execute(ElevatedCommand::PurgeStandbyMemory)?;
                used_elev = true;
                purged_standby = true;
            }
            _ => return Err(AppError::InvalidInput(format!("不支持的内存整理模式: {mode}"))),
        }

        let (_, after_used, after_load) = crate::core::system_info::memory_info();
        let freed_mb = before_used.saturating_sub(after_used) as f64 / (1024.0 * 1024.0);
        let msg = if purged_standby && trimmed > 0 {
            format!(
                "已整理 {trimmed} 个进程工作集并清空备用列表，物理内存回落约 {freed_mb:.0} MB（当前占用 {after_load}%）"
            )
        } else if purged_standby {
            format!("已清空系统备用内存列表（Standby List），当前物理内存占用 {after_load}%")
        } else {
            format!(
                "已整理 {trimmed} 个进程工作集，物理内存回落约 {freed_mb:.0} MB（当前占用 {after_load}%）"
            )
        };
        Ok((
            msg,
            json!({
                "mode": mode,
                "trimmedProcesses": trimmed,
                "purgedStandby": purged_standby,
                "beforeUsedBytes": before_used,
                "afterUsedBytes": after_used,
                "afterLoadPercent": after_load
            }),
            used_elev,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_drive_letter_and_masks_serial() {
        assert_eq!(validate_drive_letter("c:").unwrap(), "C");
        assert_eq!(validate_drive_letter("D:\\").unwrap(), "D");
        assert!(validate_drive_letter("CD").is_err());
        assert!(validate_drive_letter("1:").is_err());
        assert_eq!(mask_serial("50026B7685ABCDEF"), "500••••CDEF");
        assert_eq!(mask_serial("12345"), "12345");
    }

    #[test]
    fn parses_nvme_health_log_fields_and_bounds() {
        assert!(parse_nvme_health_log(&[0u8; 64]).is_none());

        let mut buf = [0u8; 512];
        buf[0] = 0x02; // thermal critical warning
        buf[1..3].copy_from_slice(&309u16.to_le_bytes()); // 36°C
        buf[3] = 100; // available spare 100%
        buf[5] = 2; // 2% used -> 98% remaining
        buf[32..48].copy_from_slice(&1000u128.to_le_bytes()); // 512_000_000 B
        buf[48..64].copy_from_slice(&2000u128.to_le_bytes()); // 1_024_000_000 B
        buf[112..128].copy_from_slice(&89u128.to_le_bytes());
        buf[128..144].copy_from_slice(&7116u128.to_le_bytes());
        buf[144..160].copy_from_slice(&5u128.to_le_bytes());
        buf[160..176].copy_from_slice(&3u128.to_le_bytes());

        let parsed = parse_nvme_health_log(&buf).unwrap();
        assert_eq!(parsed.critical_warning, 0x02);
        assert_eq!(parsed.temperature_c, Some(36));
        assert_eq!(parsed.available_spare_percent, Some(100));
        assert_eq!(parsed.wear_percent, 2);
        assert_eq!(parsed.data_read_bytes, Some(512_000_000));
        assert_eq!(parsed.data_written_bytes, Some(1_024_000_000));
        assert_eq!(parsed.power_cycles, Some(89));
        assert_eq!(parsed.power_on_hours, Some(7116));
        assert_eq!(parsed.unsafe_shutdowns, Some(5));
        assert_eq!(parsed.media_errors, 3);

        // Heavily worn drive (>100% used) clamps wear to 100%; 0 Kelvin is rejected as None.
        let mut worn = [0u8; 512];
        worn[3] = 150; // invalid spare > 100
        worn[5] = 128; // >100% used
        let parsed_worn = parse_nvme_health_log(&worn).unwrap();
        assert_eq!(parsed_worn.temperature_c, None);
        assert_eq!(parsed_worn.available_spare_percent, None);
        assert_eq!(parsed_worn.wear_percent, 100);
        assert_eq!(parsed_worn.data_read_bytes, None);
        assert_eq!(parsed_worn.data_written_bytes, None);
    }

    #[cfg(windows)]
    #[test]
    fn nvme_health_log_disk0_smoke_non_destructive() {
        if let Some(log) = query_nvme_health_log(0) {
            assert!(log.wear_percent <= 100);
            if let Some(t) = log.temperature_c {
                assert!((-40..=150).contains(&t), "unexpected temp {t}");
            }
        }
    }

    #[test]
    fn cache_cleaner_rejects_unsafe_roots_and_symlinks() {
        assert!(!is_safe_clean_root(Path::new("")));
        assert!(!is_safe_clean_root(Path::new("relative\\cache")));
        assert!(!is_safe_clean_root(Path::new(r"C:\")));
        assert!(!is_safe_clean_root(Path::new(r"\\server\share\temp")));
        assert!(!is_safe_clean_root(Path::new(r"C:\Temp\..\Windows")));
        if let Ok(profile) = std::env::var("USERPROFILE") {
            assert!(!is_safe_clean_root(Path::new(&profile)));
        }
        if let Ok(sysroot) = std::env::var("SystemRoot") {
            assert!(!is_safe_clean_root(Path::new(&sysroot)));
        }
        assert!(env_join("", r"Google\Chrome").is_none());
        assert!(env_join("relative", r"Cache").is_none());

        // Safe concrete nested temp dir cleans regular files cleanly.
        let base = std::env::temp_dir().join(format!("windeck_clean_test_{}", uuid::Uuid::new_v4().simple()));
        let target = base.join("cache_dir");
        std::fs::create_dir_all(&target).unwrap();
        let file = target.join("sample.tmp");
        std::fs::write(&file, b"hello").unwrap();
        assert!(is_safe_clean_root(&target));
        let (freed, _skipped) = clear_dir_contents(&target);
        assert_eq!(freed, 5);
        assert!(!file.exists());

        // On Windows, verify a junction/reparse point root is rejected and target file survives!
        #[cfg(windows)]
        {
            let real_victim = base.join("victim_dir");
            let junction_root = base.join("junction_cache");
            std::fs::create_dir_all(&real_victim).unwrap();
            let victim_file = real_victim.join("keep.txt");
            std::fs::write(&victim_file, b"important").unwrap();
            let mk_out = win_util::run_hidden_oem(
                "cmd.exe",
                &[
                    "/C",
                    "mklink",
                    "/J",
                    &junction_root.to_string_lossy(),
                    &real_victim.to_string_lossy(),
                ],
            );
            if mk_out.is_ok_and(|o| o.code == 0) && junction_root.exists() {
                assert!(!is_safe_clean_root(&junction_root));
                let (f2, _) = clear_dir_contents(&junction_root);
                assert_eq!(f2, 0);
                assert!(victim_file.exists(), "junction target file must NEVER be deleted");
                let _ = std::fs::remove_dir(&junction_root);
            }
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}
