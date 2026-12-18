use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Local;
use parking_lot::Mutex;
use serde_json::Value;

use crate::core::error::{AppError, AppResult};
use crate::core::types::{
    AppCacheItem, CrashLogSnapshot, DiskHealthSnapshot, DiskSpecItem, DriverStoreSnapshot,
    GpuSpecItem, HardwareSpecSheet, HealthCheckItem, HealthCheckReport, HealthCheckStatus,
    HealthCheckStepState, MonitorSpecItem, NicSpecItem, RamModuleSpec, StartupInventory,
    WingetUpgradeItem,
};
use crate::core::{hardware, software, startup, sys_repair, system_info, win_util};

fn fmt_bytes_human(bytes: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= GIB {
        format!("{:.1} GB", bytes as f64 / GIB)
    } else if bytes as f64 >= MIB {
        format!("{:.0} MB", bytes as f64 / MIB)
    } else {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    }
}

fn memory_type_label(smbios: u32) -> &'static str {
    match smbios {
        20 => "DDR",
        21 => "DDR2",
        24 => "DDR3",
        26 => "DDR4",
        27 | 28 | 29 => "LPDDR3",
        30 => "LPDDR4",
        34 => "DDR5",
        35 => "LPDDR5",
        _ => "RAM",
    }
}

pub fn format_spec_texts(sheet: &HardwareSpecSheet) -> (String, String) {
    let mut plain = Vec::new();
    plain.push(format!("=== 电脑硬件配置单 ({}) ===", sheet.computer_name));
    plain.push(format!("生成时间: {}", sheet.generated_at));
    plain.push(format!(
        "操作系统: {} {} (Build {}, {})",
        sheet.os_name, sheet.os_version, sheet.os_build, sheet.os_arch
    ));
    if !sheet.install_date.is_empty() {
        plain.push(format!("安装日期: {}", sheet.install_date));
    }
    plain.push(format!(
        "处理器  : {} ({} 核 {} 线程, 基准/标称 {} MHz)",
        sheet.cpu_name, sheet.cpu_cores, sheet.cpu_threads, sheet.cpu_max_mhz
    ));
    plain.push(format!(
        "主板    : {} {} | BIOS: {} ({})",
        sheet.board_vendor, sheet.board_product, sheet.bios_version, sheet.bios_date
    ));
    plain.push(format!(
        "内存总计: {} ({} 根)",
        fmt_bytes_human(sheet.total_ram_bytes),
        sheet.ram_modules.len()
    ));
    for m in &sheet.ram_modules {
        plain.push(format!(
            "  - [{}] {} {} {} {} MHz {}",
            m.slot,
            fmt_bytes_human(m.capacity_bytes),
            m.memory_type,
            m.manufacturer,
            m.speed_mhz,
            m.part_number
        ));
    }
    for (i, g) in sheet.gpus.iter().enumerate() {
        let tag = if g.is_virtual { " [虚拟屏]" } else { "" };
        plain.push(format!(
            "显卡 #{}: {}{} ({}, 驱动 {})",
            i + 1,
            g.name,
            tag,
            g.vram_text,
            g.driver_version
        ));
    }
    for (i, mon) in sheet.monitors.iter().enumerate() {
        plain.push(format!(
            "显示器 #{}: {} {} {}",
            i + 1,
            mon.manufacturer,
            mon.model,
            mon.resolution
        ));
    }
    for (i, d) in sheet.disks.iter().enumerate() {
        plain.push(format!(
            "硬盘 #{}: {} ({}, {}, {})",
            i + 1,
            d.model,
            fmt_bytes_human(d.size_bytes),
            d.media_type,
            d.interface_type
        ));
    }
    for n in &sheet.nics {
        plain.push(format!(
            "网卡    : {} - {} ({}, {}, MAC {})",
            n.name, n.description, n.speed_label, n.status, n.mac_address
        ));
    }

    let mut md = Vec::new();
    md.push(format!("# 硬件配置单 · {}", sheet.computer_name));
    md.push(String::new());
    md.push(format!("> 生成时间：{}", sheet.generated_at));
    md.push(String::new());
    md.push("| 项目 | 配置详情 |".into());
    md.push("| --- | --- |".into());
    md.push(format!(
        "| 操作系统 | {} {} (Build {}, {}) |",
        sheet.os_name, sheet.os_version, sheet.os_build, sheet.os_arch
    ));
    md.push(format!(
        "| 处理器 | {} ({} 核 / {} 线程) |",
        sheet.cpu_name, sheet.cpu_cores, sheet.cpu_threads
    ));
    md.push(format!(
        "| 主板 | {} {} |",
        sheet.board_vendor, sheet.board_product
    ));
    md.push(format!(
        "| BIOS | {} {} ({}) |",
        sheet.bios_vendor, sheet.bios_version, sheet.bios_date
    ));
    let ram_desc = if sheet.ram_modules.is_empty() {
        fmt_bytes_human(sheet.total_ram_bytes)
    } else {
        let items: Vec<String> = sheet
            .ram_modules
            .iter()
            .map(|m| {
                format!(
                    "{} {} {} {}MHz",
                    fmt_bytes_human(m.capacity_bytes),
                    m.memory_type,
                    m.manufacturer,
                    m.speed_mhz
                )
            })
            .collect();
        format!("{} ({})", fmt_bytes_human(sheet.total_ram_bytes), items.join(" + "))
    };
    md.push(format!("| 内存 | {ram_desc} |"));
    for (i, g) in sheet.gpus.iter().enumerate() {
        let tag = if g.is_virtual { " (虚拟)" } else { "" };
        md.push(format!(
            "| 显卡 {} | {}{} · {} · 驱动 `{}` |",
            i + 1,
            g.name,
            tag,
            g.vram_text,
            g.driver_version
        ));
    }
    for (i, mon) in sheet.monitors.iter().enumerate() {
        md.push(format!(
            "| 显示器 {} | {} {} {} |",
            i + 1,
            mon.manufacturer,
            mon.model,
            mon.resolution
        ));
    }
    for (i, d) in sheet.disks.iter().enumerate() {
        md.push(format!(
            "| 硬盘 {} | {} ({}, {}) |",
            i + 1,
            d.model,
            fmt_bytes_human(d.size_bytes),
            d.media_type
        ));
    }
    for n in &sheet.nics {
        md.push(format!(
            "| 网卡 ({}) | {} · {} · `{}` |",
            n.name, n.description, n.speed_label, n.mac_address
        ));
    }

    (plain.join("\n"), md.join("\n"))
}

pub fn get_hardware_specs() -> AppResult<HardwareSpecSheet> {
    let (computer_name, os_name, os_version, os_build, reg_vendor, reg_board, reg_cpu) =
        system_info::os_and_hardware();
    let (mem_total, _, _) = system_info::memory_info();

    let ps = r#"
$os = Get-CimInstance Win32_OperatingSystem -ErrorAction SilentlyContinue | Select-Object -First 1
$cpu = Get-CimInstance Win32_Processor -ErrorAction SilentlyContinue | Select-Object -First 1
$bb = Get-CimInstance Win32_BaseBoard -ErrorAction SilentlyContinue | Select-Object -First 1
$bios = Get-CimInstance Win32_BIOS -ErrorAction SilentlyContinue | Select-Object -First 1

$rams = @(Get-CimInstance Win32_PhysicalMemory -ErrorAction SilentlyContinue | ForEach-Object {
  [pscustomobject]@{
    slot = [string]$_.DeviceLocator
    mfg  = ([string]$_.Manufacturer).Trim()
    part = ([string]$_.PartNumber).Trim()
    cap  = [uint64]$_.Capacity
    spd  = [uint32]($(if ($_.ConfiguredClockSpeed) { $_.ConfiguredClockSpeed } else { $_.Speed }))
    typ  = [uint32]$_.SMBIOSMemoryType
  }
})

# Read 64-bit VRAM sizes from registry to bypass Win32_VideoController 4GB UInt32 overflow
$vramMap = @{}
try {
  Get-ItemProperty 'HKLM:\SYSTEM\ControlSet001\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0*' -ErrorAction SilentlyContinue | ForEach-Object {
    $desc = [string]$_.DriverDesc
    $qw = $_.'HardwareInformation.qwMemorySize'
    if ($desc -and $qw -is [long] -and $qw -gt 0) {
      $vramMap[$desc.ToLower()] = [uint64]$qw
    } elseif ($desc -and $_.'HardwareInformation.MemorySize' -is [byte[]]) {
      $b = $_.'HardwareInformation.MemorySize'
      if ($b.Length -ge 4) { $vramMap[$desc.ToLower()] = [uint64][BitConverter]::ToUInt32($b, 0) }
    }
  }
} catch {}

$gpus = @(Get-CimInstance Win32_VideoController -ErrorAction SilentlyContinue | ForEach-Object {
  $n = ([string]$_.Name).Trim()
  $vram = [uint64]0
  if ($vramMap.ContainsKey($n.ToLower())) { $vram = $vramMap[$n.ToLower()] }
  elseif ($_.AdapterRAM) { $vram = [uint64]$_.AdapterRAM }
  $res = if ($_.CurrentHorizontalResolution -and $_.CurrentVerticalResolution) {
    "$($_.CurrentHorizontalResolution)x$($_.CurrentVerticalResolution) @ $($_.CurrentRefreshRate)Hz"
  } else { '' }
  $dd = if ($_.DriverDate) { try { ([datetime]$_.DriverDate).ToString('yyyy-MM-dd') } catch { '' } } else { '' }
  [pscustomobject]@{
    name = $n
    drv  = [string]$_.DriverVersion
    date = $dd
    vram = $vram
    res  = $res
  }
})

function Decode-WmiChars($arr) {
  if (-not $arr) { return '' }
  $chars = @($arr | Where-Object { $_ -gt 0 } | ForEach-Object { [char]$_ })
  return (-join $chars).Trim()
}

$mons = @()
try {
  $mons = @(Get-CimInstance -Namespace root\wmi -ClassName WmiMonitorID -ErrorAction Stop | ForEach-Object {
    [pscustomobject]@{
      mfg   = Decode-WmiChars $_.ManufacturerName
      model = Decode-WmiChars $_.UserFriendlyName
      year  = [int]$_.YearOfManufacture
    }
  })
} catch {}

$disks = @()
try {
  $disks = @(Get-PhysicalDisk -ErrorAction Stop | ForEach-Object {
    [pscustomobject]@{
      model = ([string]$_.FriendlyName).Trim()
      size  = [uint64]$_.Size
      iface = [string]$_.BusType
      media = [string]$_.MediaType
      fw    = ([string]$_.FirmwareVersion).Trim()
    }
  })
} catch {
  $disks = @(Get-CimInstance Win32_DiskDrive -ErrorAction SilentlyContinue | ForEach-Object {
    [pscustomobject]@{
      model = ([string]$_.Model).Trim()
      size  = [uint64]$_.Size
      iface = [string]$_.InterfaceType
      media = [string]$_.MediaType
      fw    = ([string]$_.FirmwareRevision).Trim()
    }
  })
}

$nics = @(Get-NetAdapter -Physical -ErrorAction SilentlyContinue | ForEach-Object {
  [pscustomobject]@{
    name = [string]$_.Name
    desc = ([string]$_.InterfaceDescription).Trim()
    mac  = [string]$_.MacAddress
    spd  = [string]$_.LinkSpeed
    st   = [string]$_.Status
  }
})

$instDate = ''
if ($os -and $os.InstallDate) { try { $instDate = ([datetime]$os.InstallDate).ToString('yyyy-MM-dd') } catch {} }
$biosDate = ''
if ($bios -and $bios.ReleaseDate) { try { $biosDate = ([datetime]$bios.ReleaseDate).ToString('yyyy-MM-dd') } catch {} }

[pscustomobject]@{
  arch = if ($os) { [string]$os.OSArchitecture } else { '64-bit' }
  installDate = $instDate
  cpuName = if ($cpu) { ([string]$cpu.Name).Trim() } else { '' }
  cpuCores = if ($cpu) { [uint32]$cpu.NumberOfCores } else { 0 }
  cpuThreads = if ($cpu) { [uint32]$cpu.NumberOfLogicalProcessors } else { 0 }
  cpuMaxMhz = if ($cpu) { [uint32]$cpu.MaxClockSpeed } else { 0 }
  boardVendor = if ($bb) { ([string]$bb.Manufacturer).Trim() } else { '' }
  boardProduct = if ($bb) { ([string]$bb.Product).Trim() } else { '' }
  biosVendor = if ($bios) { ([string]$bios.Manufacturer).Trim() } else { '' }
  biosVersion = if ($bios) { ([string]$bios.SMBIOSBIOSVersion).Trim() } else { '' }
  biosDate = $biosDate
  rams = $rams
  gpus = $gpus
  mons = $mons
  disks = $disks
  nics = $nics
} | ConvertTo-Json -Compress -Depth 4
"#;

    let out = win_util::run_powershell_utf8(ps)?;
    let v: Value = serde_json::from_str(out.stdout.trim())
        .map_err(|e| AppError::System(format!("解析硬件配置单失败: {e}")))?;

    let to_arr = |field: &str| -> Vec<Value> {
        match &v[field] {
            Value::Array(a) => a.clone(),
            o @ Value::Object(_) => vec![o.clone()],
            _ => vec![],
        }
    };

    let ram_modules: Vec<RamModuleSpec> = to_arr("rams")
        .into_iter()
        .map(|r| {
            let mfg = r["mfg"].as_str().unwrap_or("").trim();
            RamModuleSpec {
                slot: r["slot"].as_str().unwrap_or("DIMM").trim().to_string(),
                manufacturer: if mfg.is_empty() || mfg.eq_ignore_ascii_case("unknown") {
                    "未知厂商".into()
                } else {
                    mfg.to_string()
                },
                part_number: r["part"].as_str().unwrap_or("").trim().to_string(),
                capacity_bytes: r["cap"].as_u64().unwrap_or(0),
                speed_mhz: r["spd"].as_u64().unwrap_or(0) as u32,
                memory_type: memory_type_label(r["typ"].as_u64().unwrap_or(0) as u32).into(),
            }
        })
        .collect();

    let gpus: Vec<GpuSpecItem> = to_arr("gpus")
        .into_iter()
        .map(|g| {
            let name = g["name"].as_str().unwrap_or("").trim().to_string();
            let lower = name.to_ascii_lowercase();
            let is_virtual = lower.contains("virtual")
                || lower.contains("idd")
                || lower.contains("oray")
                || lower.contains("gameviewer")
                || lower.contains("parsec")
                || lower.contains("todesk")
                || lower.contains("sunlogin")
                || lower.contains("spacedesk")
                || lower.contains("basic display");
            let vram = g["vram"].as_u64().unwrap_or(0);
            let vram_text = if vram >= 1024 * 1024 * 1024 {
                format!("{:.0} GB 显存", vram as f64 / (1024.0 * 1024.0 * 1024.0))
            } else if vram >= 1024 * 1024 {
                format!("{} MB 显存", vram / (1024 * 1024))
            } else if is_virtual {
                "虚拟显示驱动".into()
            } else {
                "共享系统内存".into()
            };
            GpuSpecItem {
                name,
                driver_version: g["drv"].as_str().unwrap_or("").to_string(),
                driver_date: g["date"].as_str().unwrap_or("").to_string(),
                vram_text,
                resolution: g["res"].as_str().unwrap_or("").to_string(),
                is_virtual,
            }
        })
        .collect();

    let monitors: Vec<MonitorSpecItem> = to_arr("mons")
        .into_iter()
        .filter_map(|m| {
            let mfg = m["mfg"].as_str().unwrap_or("").trim().to_string();
            let model = m["model"].as_str().unwrap_or("").trim().to_string();
            if mfg.is_empty() && model.is_empty() {
                return None;
            }
            let year = m["year"].as_u64().filter(|&y| y >= 1995 && y <= 2100).map(|y| y as u32);
            Some(MonitorSpecItem {
                manufacturer: mfg,
                model: if model.is_empty() { "标准显示器".into() } else { model },
                year,
                resolution: String::new(),
            })
        })
        .collect();

    let disks: Vec<DiskSpecItem> = to_arr("disks")
        .into_iter()
        .map(|d| DiskSpecItem {
            model: d["model"].as_str().unwrap_or("未知硬盘").trim().to_string(),
            size_bytes: d["size"].as_u64().unwrap_or(0),
            interface_type: d["iface"].as_str().unwrap_or("").to_string(),
            media_type: d["media"].as_str().unwrap_or("").to_string(),
            firmware: d["fw"].as_str().unwrap_or("").to_string(),
        })
        .collect();

    let nics: Vec<NicSpecItem> = to_arr("nics")
        .into_iter()
        .map(|n| NicSpecItem {
            name: n["name"].as_str().unwrap_or("").to_string(),
            description: n["desc"].as_str().unwrap_or("").to_string(),
            mac_address: n["mac"].as_str().unwrap_or("").to_string(),
            speed_label: n["spd"].as_str().unwrap_or("").to_string(),
            status: n["st"].as_str().unwrap_or("").to_string(),
        })
        .collect();

    let cpu_name = v["cpuName"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or(reg_cpu);
    let board_vendor = v["boardVendor"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or(reg_vendor);
    let board_product = v["boardProduct"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or(reg_board);

    let sum_ram: u64 = ram_modules.iter().map(|m| m.capacity_bytes).sum();
    let total_ram_bytes = if sum_ram > 0 { sum_ram } else { mem_total };

    let mut sheet = HardwareSpecSheet {
        generated_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        computer_name,
        os_name,
        os_version,
        os_build,
        os_arch: v["arch"].as_str().unwrap_or("64-bit").to_string(),
        install_date: v["installDate"].as_str().unwrap_or("").to_string(),
        cpu_name,
        cpu_cores: v["cpuCores"].as_u64().unwrap_or(0) as u32,
        cpu_threads: v["cpuThreads"].as_u64().unwrap_or(0) as u32,
        cpu_max_mhz: v["cpuMaxMhz"].as_u64().unwrap_or(0) as u32,
        board_vendor,
        board_product,
        bios_vendor: v["biosVendor"].as_str().unwrap_or("").to_string(),
        bios_version: v["biosVersion"].as_str().unwrap_or("").to_string(),
        bios_date: v["biosDate"].as_str().unwrap_or("").to_string(),
        total_ram_bytes,
        ram_modules,
        gpus,
        monitors,
        disks,
        nics,
        plain_text: String::new(),
        markdown_text: String::new(),
    };
    let (plain, md) = format_spec_texts(&sheet);
    sheet.plain_text = plain;
    sheet.markdown_text = md;
    Ok(sheet)
}

// ==================== One-Click Comprehensive Health Check (Strictly On-Demand) ====================

/// Parses a WMI DMTF datetime string (`YYYYMMDDHHMMSS.mmmmmm±OOO`) into `(days_ago, "YYYY-MM-DD HH:MM")`.
fn parse_wmi_dmtf_local(raw: &str) -> Option<(i64, String)> {
    use chrono::TimeZone;
    let trimmed = raw.trim();
    if trimmed.len() < 14 || !trimmed[..14].bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let y: i32 = trimmed[0..4].parse().ok()?;
    let mo: u32 = trimmed[4..6].parse().ok()?;
    let d: u32 = trimmed[6..8].parse().ok()?;
    let h: u32 = trimmed[8..10].parse().ok()?;
    let mi: u32 = trimmed[10..12].parse().ok()?;
    let s: u32 = trimmed[12..14].parse().ok()?;
    let naive = chrono::NaiveDate::from_ymd_opt(y, mo, d)?.and_hms_opt(h, mi, s)?;

    // Check optional timezone offset suffix (`+480` / `-300` in minutes from UTC)
    let dt_local: Option<chrono::DateTime<Local>> =
        if let Some(sign_pos) = trimmed[14..].find(['+', '-']).map(|p| p + 14) {
            let sign = if trimmed.as_bytes()[sign_pos] == b'-' {
                -1
            } else {
                1
            };
            let off_mins: i32 = trimmed.get(sign_pos + 1..sign_pos + 4)?.parse().ok()?;
            let tz = chrono::FixedOffset::east_opt(sign * off_mins * 60)?;
            tz.from_local_datetime(&naive)
                .single()
                .map(|dt| dt.with_timezone(&Local))
        } else {
            Local.from_local_datetime(&naive).earliest()
        };
    let dt = dt_local.unwrap_or_else(|| {
        Local
            .from_local_datetime(&naive)
            .earliest()
            .unwrap_or_else(Local::now)
    });
    let days = Local::now().signed_duration_since(dt).num_days().max(0);
    Some((days, dt.format("%Y-%m-%d %H:%M").to_string()))
}

#[cfg(windows)]
fn query_latest_restore_point_wmi() -> Option<Option<(i64, String, String)>> {
    use windows::core::{BSTR, VARIANT};
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
    };
    use windows::Win32::System::Wmi::{
        IWbemClassObject, IWbemLocator, WbemLocator, WBEM_FLAG_FORWARD_ONLY,
        WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE,
    };

    const RPC_C_AUTHN_WINNT: u32 = 10;
    const RPC_C_AUTHZ_NONE: u32 = 0;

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

    let locator: IWbemLocator =
        unsafe { CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let services = unsafe {
        locator.ConnectServer(
            &BSTR::from(r"ROOT\DEFAULT"),
            &BSTR::new(),
            &BSTR::new(),
            &BSTR::new(),
            0,
            &BSTR::new(),
            None,
        )
    }
    .ok()?;
    let _ = unsafe {
        CoSetProxyBlanket(
            &services,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )
    };
    let enumerator = unsafe {
        services.ExecQuery(
            &BSTR::from("WQL"),
            &BSTR::from("SELECT SequenceNumber, CreationTime, Description FROM SystemRestore"),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )
    }
    .ok()?;

    let mut latest: Option<(u64, String, String)> = None;
    let mut objs: [Option<IWbemClassObject>; 1] = [None];
    loop {
        objs[0] = None;
        let mut returned = 0u32;
        let next_hr = unsafe { enumerator.Next(WBEM_INFINITE, &mut objs, &mut returned) };
        if next_hr.is_err() || returned == 0 {
            break;
        }
        let Some(obj) = objs[0].take() else {
            break;
        };
        let mut seq_v = VARIANT::default();
        let seq = if unsafe {
            obj.Get(
                windows::core::w!("SequenceNumber"),
                0,
                &mut seq_v,
                None,
                None,
            )
        }
        .is_ok()
        {
            u32::try_from(&seq_v)
                .map(u64::from)
                .or_else(|_| i32::try_from(&seq_v).map(|v| v.max(0) as u64))
                .unwrap_or(0)
        } else {
            0
        };
        if latest.as_ref().is_some_and(|(best, _, _)| seq <= *best) {
            continue;
        }
        let mut ct_v = VARIANT::default();
        let ct = if unsafe {
            obj.Get(windows::core::w!("CreationTime"), 0, &mut ct_v, None, None)
        }
        .is_ok()
        {
            BSTR::try_from(&ct_v)
                .map(|b| b.to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let mut desc_v = VARIANT::default();
        let desc = if unsafe {
            obj.Get(windows::core::w!("Description"), 0, &mut desc_v, None, None)
        }
        .is_ok()
        {
            BSTR::try_from(&desc_v)
                .map(|b| b.to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        latest = Some((seq, ct, desc));
    }

    match latest {
        Some((_, ct, desc)) => {
            let (days, date_str) =
                parse_wmi_dmtf_local(&ct).unwrap_or_else(|| (0, ct.chars().take(16).collect()));
            Some(Some((days, date_str, desc)))
        }
        None => Some(None),
    }
}

fn format_restore_point_tuple(rp: Option<(i64, String, String)>) -> (String, String, String, String) {
    match rp {
        Some((days, date, desc)) => {
            if days > 30 {
                (
                    "warn".into(),
                    "建议更新".into(),
                    format!("最近一次系统还原点已过去 {days} 天"),
                    format!("上次备份：{date}（{desc}）。建议在做重大系统改动前顺手新建一个还原点。"),
                )
            } else {
                (
                    "ok".into(),
                    "正常".into(),
                    format!("{days} 天前已创建系统还原点"),
                    format!("最近还原点：{date}（{desc}）。"),
                )
            }
        }
        None => (
            "warn".into(),
            "未备份".into(),
            "未检测到 Windows 系统还原点".into(),
            "可在「审计与快照回滚」中一键创建系统还原点，作为重大改动的兜底后悔药。".into(),
        ),
    }
}

fn check_restore_point_readonly() -> (String, String, String, String) {
    // Windows strictly denies non-elevated reads of `root/default:SystemRestore`.
    // Return immediately (0 subprocesses, ~0.001 ms) instead of spawning PowerShell just to fail.
    if !system_info::is_current_process_elevated() {
        return (
            "info".into(),
            "需管理员查看".into(),
            "非管理员状态下 Windows 默认隐藏还原点列表".into(),
            "本次体检不会弹出 UAC；如需新建还原点，可前往「审计与快照回滚」。".into(),
        );
    }

    #[cfg(windows)]
    if let Some(rp) = query_latest_restore_point_wmi() {
        return format_restore_point_tuple(rp);
    }

    let ps = r#"
try {
  $rp = Get-CimInstance -Namespace root/default -ClassName SystemRestore -ErrorAction Stop |
    Sort-Object SequenceNumber -Descending | Select-Object -First 1
  if ($rp) {
    $dt = [System.Management.ManagementDateTimeConverter]::ToDateTime($rp.CreationTime)
    $days = [int]((Get-Date) - $dt).TotalDays
    [pscustomobject]@{ ok=$true; exists=$true; days=$days; date=$dt.ToString('yyyy-MM-dd HH:mm'); desc=[string]$rp.Description } | ConvertTo-Json -Compress
  } else {
    [pscustomobject]@{ ok=$true; exists=$false } | ConvertTo-Json -Compress
  }
} catch {
  [pscustomobject]@{ ok=$false; err='need_admin' } | ConvertTo-Json -Compress
}
"#;
    if let Ok(out) = win_util::run_powershell_utf8(ps) {
        if let Ok(v) = serde_json::from_str::<Value>(out.stdout.trim()) {
            if v["ok"].as_bool() == Some(true) {
                if v["exists"].as_bool() == Some(true) {
                    let days = v["days"].as_i64().unwrap_or(0).max(0);
                    let date = v["date"].as_str().unwrap_or("").to_string();
                    let desc = v["desc"].as_str().unwrap_or("").to_string();
                    return format_restore_point_tuple(Some((days, date, desc)));
                }
                return format_restore_point_tuple(None);
            }
        }
    }
    (
        "info".into(),
        "需管理员查看".into(),
        "非管理员状态下 Windows 默认隐藏还原点列表".into(),
        "本次体检不会弹出 UAC；如需新建还原点，可前往「审计与快照回滚」。".into(),
    )
}

fn status_rank(s: &str) -> u8 {
    match s {
        "danger" => 0,
        "warn" => 1,
        "info" => 2,
        _ => 3,
    }
}

fn build_startup_item(st: &StartupInventory) -> HealthCheckItem {
    if st.broken_count > 0 {
        HealthCheckItem {
            id: "hc_startup_broken".into(),
            category: "开机速度".into(),
            title: "失效的开机自启动项".into(),
            status: "warn".into(),
            status_label: format!("{} 项失效", st.broken_count),
            summary: format!(
                "发现 {} 个目标程序已不存在的僵尸启动项（当前共启用 {} 项）",
                st.broken_count, st.enabled_count
            ),
            detail: "清理失效启动项可避免开机时系统无效寻址与报错提示。".into(),
            action_label: Some("去清理自启动".into()),
            target_route: Some("startup".into()),
            target_tab: None,
            reclaimable_bytes: 0,
        }
    } else if st.enabled_count >= 15 {
        HealthCheckItem {
            id: "hc_startup_many".into(),
            category: "开机速度".into(),
            title: "开机自启动项偏多".into(),
            status: "warn".into(),
            status_label: format!("已启用 {} 项", st.enabled_count),
            summary: format!("当前有 {} 个程序随开机启动，未发现失效残留。", st.enabled_count),
            detail: "建议检查并软禁用不常用的软件自启，减少开机后 CPU 与内存争抢。".into(),
            action_label: Some("去精简自启动".into()),
            target_route: Some("startup".into()),
            target_tab: None,
            reclaimable_bytes: 0,
        }
    } else {
        HealthCheckItem {
            id: "hc_startup_ok".into(),
            category: "开机速度".into(),
            title: "开机自启动状态良好".into(),
            status: "ok".into(),
            status_label: "正常".into(),
            summary: format!("共启用 {} 个启动项，0 个失效残留。", st.enabled_count),
            detail: "所有自启目标路径均有效。".into(),
            action_label: Some("查看自启动".into()),
            target_route: Some("startup".into()),
            target_tab: None,
            reclaimable_bytes: 0,
        }
    }
}

fn build_caches_item(caches: &[AppCacheItem]) -> (HealthCheckItem, u64, Vec<String>, u64) {
    let total_clean: u64 = caches
        .iter()
        .filter(|c| c.can_clean)
        .map(|c| c.size_bytes)
        .sum();
    let mut safe_ids = Vec::new();
    let mut safe_bytes = 0u64;
    for c in caches {
        if c.can_clean && c.safe_default && !c.needs_elevation && c.size_bytes > 0 {
            safe_ids.push(c.id.clone());
            safe_bytes = safe_bytes.saturating_add(c.size_bytes);
        }
    }
    let non_empty_count = caches
        .iter()
        .filter(|c| c.can_clean && c.size_bytes > 1024 * 1024)
        .count();
    let status = if total_clean >= 2 * 1024 * 1024 * 1024 {
        "warn"
    } else {
        "ok"
    };
    let item = HealthCheckItem {
        id: "hc_caches".into(),
        category: "空间清理".into(),
        title: "应用与系统缓存".into(),
        status: status.into(),
        status_label: if total_clean >= 1024 * 1024 {
            fmt_bytes_human(total_clean)
        } else {
            "很干净".into()
        },
        summary: format!(
            "可清理缓存总计 {}（{non_empty_count} 项超过 1 MB，其中免管理员安全项 {}）",
            fmt_bytes_human(total_clean),
            fmt_bytes_human(safe_bytes)
        ),
        detail: "不包含微信/QQ 聊天记录、本地 AI 模型权重或 WSL 虚拟磁盘等个人数据。".into(),
        action_label: Some("去勾选清理".into()),
        target_route: Some("hardware".into()),
        target_tab: Some("caches".into()),
        reclaimable_bytes: total_clean,
    };
    (item, total_clean, safe_ids, safe_bytes)
}

fn build_drivers_item(drv: &DriverStoreSnapshot) -> (HealthCheckItem, u64) {
    let status = if drv.reclaimable_bytes >= 1024 * 1024 * 1024 || drv.unused_count >= 10 {
        "warn"
    } else {
        "ok"
    };
    let item = HealthCheckItem {
        id: "hc_drivers".into(),
        category: "空间清理".into(),
        title: "旧版驱动安装包残留".into(),
        status: status.into(),
        status_label: if drv.unused_count > 0 {
            format!(
                "{} 个 ({})",
                drv.unused_count,
                fmt_bytes_human(drv.reclaimable_bytes)
            )
        } else {
            "无残留".into()
        },
        summary: if drv.unused_count > 0 {
            format!(
                "DriverStore 中有 {} 个未被当前硬件使用的旧驱动包，约占 {}",
                drv.unused_count,
                fmt_bytes_human(drv.reclaimable_bytes)
            )
        } else {
            "未发现未使用的旧版第三方驱动包。".into()
        },
        detail: "正在使用的驱动已硬锁定保护，清理前也可以先一键备份全部驱动。".into(),
        action_label: Some("管理驱动包".into()),
        target_route: Some("software".into()),
        target_tab: Some("drivers".into()),
        reclaimable_bytes: drv.reclaimable_bytes,
    };
    (item, drv.reclaimable_bytes)
}

fn build_disk_items(dk: &DiskHealthSnapshot) -> Vec<HealthCheckItem> {
    let mut out = Vec::with_capacity(2);
    let unhealthy: Vec<String> = dk
        .physical_disks
        .iter()
        .filter(|d| {
            !d.health_status.eq_ignore_ascii_case("healthy")
                || d.temperature_c.unwrap_or(0) >= 68
                || d.wear_percent.unwrap_or(0) >= 85
        })
        .map(|d| {
            format!(
                "{}（{}，温度 {}，损耗 {}）",
                d.friendly_name,
                d.health_label,
                d.temperature_c
                    .map(|t| format!("{t}°C"))
                    .unwrap_or_else(|| "-".into()),
                d.wear_percent
                    .map(|w| format!("{w}%"))
                    .unwrap_or_else(|| "-".into())
            )
        })
        .collect();
    if !unhealthy.is_empty() {
        out.push(HealthCheckItem {
            id: "hc_smart".into(),
            category: "硬件健康".into(),
            title: "硬盘 SMART 异常或偏热".into(),
            status: "danger".into(),
            status_label: "需关注".into(),
            summary: unhealthy.join("；"),
            detail: "请及时备份重要数据，并检查机箱风道或 NVMe 散热片。".into(),
            action_label: Some("查看 SMART".into()),
            target_route: Some("hardware".into()),
            target_tab: Some("smart".into()),
            reclaimable_bytes: 0,
        });
    } else {
        let max_temp = dk
            .physical_disks
            .iter()
            .filter_map(|d| d.temperature_c)
            .max();
        out.push(HealthCheckItem {
            id: "hc_smart".into(),
            category: "硬件健康".into(),
            title: "硬盘 SMART 健康良好".into(),
            status: "ok".into(),
            status_label: max_temp
                .map(|t| format!("健康 · {t}°C"))
                .unwrap_or_else(|| "健康".into()),
            summary: format!("已检测 {} 块物理硬盘，健康状态均为正常。", dk.physical_disks.len()),
            detail: "无异常温度或高损耗告警。".into(),
            action_label: Some("查看硬盘".into()),
            target_route: Some("hardware".into()),
            target_tab: Some("smart".into()),
            reclaimable_bytes: 0,
        });
    }
    if let Some(c_vol) = dk
        .volumes
        .iter()
        .find(|v| v.drive_letter.eq_ignore_ascii_case("C"))
    {
        let low_danger = c_vol.free_bytes < 15 * 1024 * 1024 * 1024 || c_vol.used_percent >= 92;
        let low_warn = c_vol.free_bytes < 35 * 1024 * 1024 * 1024 || c_vol.used_percent >= 85;
        out.push(HealthCheckItem {
            id: "hc_c_space".into(),
            category: "空间清理".into(),
            title: "C 盘剩余可用空间".into(),
            status: if low_danger {
                "danger"
            } else if low_warn {
                "warn"
            } else {
                "ok"
            }
            .into(),
            status_label: format!("剩余 {}", fmt_bytes_human(c_vol.free_bytes)),
            summary: format!(
                "C 盘已用 {}%（总容量 {}，可用 {}）",
                c_vol.used_percent,
                fmt_bytes_human(c_vol.total_bytes),
                fmt_bytes_human(c_vol.free_bytes)
            ),
            detail: if low_warn {
                "SSD 建议保留至少 15% 可用空间以维持主控写入性能与系统更新顺利。".into()
            } else {
                "系统盘剩余空间充裕。".into()
            },
            action_label: Some("分析大文件".into()),
            target_route: Some("hardware".into()),
            target_tab: Some("space".into()),
            reclaimable_bytes: 0,
        });
    }
    out
}

fn build_crash_item(cr: &CrashLogSnapshot) -> HealthCheckItem {
    let status = if cr.bsod_count > 0 || cr.hardware_err_count > 0 || cr.memory_exhaustion_count > 0 {
        "danger"
    } else if cr.power_loss_count > 0 || cr.gpu_reset_count > 0 || cr.memory_diagnostic_count > 0 || cr.note.is_some() {
        "warn"
    } else {
        "ok"
    };
    HealthCheckItem {
        id: "hc_crash".into(),
        category: "系统稳定".into(),
        title: "近 30 天蓝屏与异常崩溃".into(),
        status: status.into(),
        status_label: if cr.memory_exhaustion_count > 0 {
            format!("{} 次内存耗尽", cr.memory_exhaustion_count)
        } else if cr.bsod_count > 0 {
            format!("{} 次蓝屏", cr.bsod_count)
        } else if cr.hardware_err_count > 0 {
            format!("{} 次硬件告警", cr.hardware_err_count)
        } else if cr.memory_diagnostic_count > 0 {
            "内存诊断失败".into()
        } else if cr.note.is_some() {
            "日志不完整".into()
        } else if cr.gpu_reset_count > 0 {
            format!("{} 次显卡重置", cr.gpu_reset_count)
        } else if cr.power_loss_count > 0 {
            format!("{} 次异常断电", cr.power_loss_count)
        } else {
            "稳定".into()
        },
        summary: cr.summary_text.clone(),
        detail: if cr.memory_exhaustion_count > 0 {
            "可在崩溃日志查看当时的提交量和 Windows 留下的进程排名。".into()
        } else {
            cr.note.clone().unwrap_or_else(|| format!("Minidump 目录现存 {} 个转储文件。", cr.dump_files.len()))
        },
        action_label: Some("查看崩溃解读".into()),
        target_route: Some("audit".into()),
        target_tab: Some("crash".into()),
        reclaimable_bytes: 0,
    }
}

fn build_restore_item(rp_res: (String, String, String, String)) -> HealthCheckItem {
    HealthCheckItem {
        id: "hc_restore_point".into(),
        category: "安全兜底".into(),
        title: "Windows 系统还原点".into(),
        status: rp_res.0,
        status_label: rp_res.1,
        summary: rp_res.2,
        detail: rp_res.3,
        action_label: Some("前往备份".into()),
        target_route: Some("audit".into()),
        target_tab: Some("logs".into()),
        reclaimable_bytes: 0,
    }
}

fn build_winget_item(upgs: &[WingetUpgradeItem]) -> HealthCheckItem {
    HealthCheckItem {
        id: "hc_winget".into(),
        category: "软件更新".into(),
        title: "可升级的已安装软件 (WinGet)".into(),
        status: if upgs.is_empty() { "ok" } else { "info" }.into(),
        status_label: if upgs.is_empty() {
            "已是最新".into()
        } else {
            format!("{} 个可升级", upgs.len())
        },
        summary: if upgs.is_empty() {
            "通过 WinGet 托管的软件目前均为最新版本。".into()
        } else {
            let sample: Vec<&str> = upgs.iter().take(4).map(|u| u.name.as_str()).collect();
            format!(
                "检测到 {} 个软件有新版本（含 {} 等）。",
                upgs.len(),
                sample.join("、")
            )
        },
        detail: "更新非强制，按需前往软件页勾选升级即可。".into(),
        action_label: Some("去升级软件".into()),
        target_route: Some("software".into()),
        target_tab: Some("apps".into()),
        reclaimable_bytes: 0,
    }
}

pub fn run_health_check(include_winget: bool) -> AppResult<HealthCheckReport> {
    let started = Instant::now();

    let (startup_res, caches_res, drivers_res, disk_res, crash_res, rp_res, winget_res) =
        std::thread::scope(|s| {
            let h_start = s.spawn(|| startup::list_startup_items(false));
            // Skip read-only personal chat/AI model/WSL folders (never marked cleanable in health check).
            let h_cache = s.spawn(|| hardware::scan_app_caches_with_options(false, None));
            let h_drv = s.spawn(software::list_driver_store);
            let h_disk = s.spawn(hardware::get_disk_health);
            let h_crash = s.spawn(|| sys_repair::read_crash_logs(30));
            let h_rp = s.spawn(check_restore_point_readonly);
            let h_wg = if include_winget {
                Some(s.spawn(software::list_winget_upgrades))
            } else {
                None
            };
            (
                h_start.join().ok().and_then(Result::ok),
                h_cache.join().ok().and_then(Result::ok),
                h_drv.join().ok().and_then(Result::ok),
                h_disk.join().ok().and_then(Result::ok),
                h_crash.join().ok().and_then(Result::ok),
                h_rp.join().unwrap_or_else(|_| {
                    ("info".into(), "跳过".into(), "未能检查还原点".into(), String::new())
                }),
                h_wg.and_then(|h| h.join().ok().and_then(Result::ok)),
            )
        });

    let mut items = Vec::with_capacity(8);
    let mut total_reclaimable = 0u64;
    let mut safe_cache_ids = Vec::new();
    let mut safe_cache_bytes = 0u64;

    if let Some(ref st) = startup_res {
        items.push(build_startup_item(st));
    }
    if let Some(ref caches) = caches_res {
        let (it, clean, s_ids, s_bytes) = build_caches_item(caches);
        total_reclaimable = total_reclaimable.saturating_add(clean);
        safe_cache_ids = s_ids;
        safe_cache_bytes = s_bytes;
        items.push(it);
    }
    if let Some(ref drv) = drivers_res {
        let (it, recl) = build_drivers_item(drv);
        total_reclaimable = total_reclaimable.saturating_add(recl);
        items.push(it);
    }
    if let Some(ref dk) = disk_res {
        items.extend(build_disk_items(dk));
    }
    if let Some(ref cr) = crash_res {
        items.push(build_crash_item(cr));
    }
    items.push(build_restore_item(rp_res));
    if let Some(ref upgs) = winget_res {
        items.push(build_winget_item(upgs));
    }

    items.sort_by_key(|i| status_rank(&i.status));
    let ok_count = items.iter().filter(|i| i.status == "ok").count();
    let warn_count = items.iter().filter(|i| i.status == "warn").count();
    let danger_count = items.iter().filter(|i| i.status == "danger").count();
    let info_count = items.iter().filter(|i| i.status == "info").count();

    Ok(HealthCheckReport {
        scanned_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        elapsed_ms: started.elapsed().as_millis() as u64,
        ok_count,
        warn_count,
        danger_count,
        info_count,
        total_reclaimable_bytes: total_reclaimable,
        safe_cache_ids,
        safe_cache_bytes,
        winget_checked: include_winget,
        items,
    })
}

const WARM_CACHE_TTL: Duration = Duration::from_secs(45);

#[derive(Default)]
struct WarmSubSnapshots {
    startup: Option<(Instant, StartupInventory)>,
    drivers: Option<(Instant, DriverStoreSnapshot)>,
    disk: Option<(Instant, DiskHealthSnapshot)>,
    crash_30: Option<(Instant, CrashLogSnapshot)>,
}

struct RunnerInner {
    next_run_id: u64,
    started_at: Option<Instant>,
    cancel_flag: Option<Arc<AtomicBool>>,
    status: HealthCheckStatus,
    accum_reclaimable: u64,
    accum_safe_ids: Vec<String>,
    accum_safe_bytes: u64,
}

impl Default for RunnerInner {
    fn default() -> Self {
        Self {
            next_run_id: 0,
            started_at: None,
            cancel_flag: None,
            status: HealthCheckStatus {
                run_id: 0,
                running: false,
                include_winget: false,
                completed_steps: 0,
                total_steps: 0,
                elapsed_ms: 0,
                steps: Vec::new(),
                partial_items: Vec::new(),
                report: None,
                error: None,
                cancelled: false,
            },
            accum_reclaimable: 0,
            accum_safe_ids: Vec::new(),
            accum_safe_bytes: 0,
        }
    }
}

pub type HealthProgressCallback = Arc<dyn Fn(&HealthCheckStatus) + Send + Sync>;

/// Pure-Rust single-flight background runner for one-click health check:
/// - Survives frontend route switches AND WebView2 close-to-tray destroy/recreate.
/// - Deduplicates concurrent start clicks (zero duplicate scan storms).
/// - Streams per-step completion progress & partial items as each thread finishes.
/// - Supports cooperative cancellation.
/// - Stores one-shot short-TTL (`45s`) raw sub-snapshots so follow-up route clicks open in ~0 ms,
///   cleared automatically on mutating actions or tray release.
pub struct HealthCheckRunner {
    inner: Mutex<RunnerInner>,
    warm: Mutex<WarmSubSnapshots>,
}

impl Default for HealthCheckRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl HealthCheckRunner {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(RunnerInner::default()),
            warm: Mutex::new(WarmSubSnapshots::default()),
        }
    }

    pub fn status(&self) -> HealthCheckStatus {
        let guard = self.inner.lock();
        let mut snap = guard.status.clone();
        if snap.running {
            if let Some(st) = guard.started_at {
                snap.elapsed_ms = st.elapsed().as_millis() as u64;
            }
        }
        snap
    }

    pub fn clear_warm_caches(&self) {
        let mut w = self.warm.lock();
        w.startup = None;
        w.drivers = None;
        w.disk = None;
        w.crash_30 = None;
    }

    pub fn take_warm_startup(&self) -> Option<StartupInventory> {
        let mut w = self.warm.lock();
        let (ts, val) = w.startup.take()?;
        (ts.elapsed() <= WARM_CACHE_TTL).then_some(val)
    }

    pub fn take_warm_drivers(&self) -> Option<DriverStoreSnapshot> {
        let mut w = self.warm.lock();
        let (ts, val) = w.drivers.take()?;
        (ts.elapsed() <= WARM_CACHE_TTL).then_some(val)
    }

    pub fn take_warm_disk_health(&self) -> Option<DiskHealthSnapshot> {
        let mut w = self.warm.lock();
        let (ts, val) = w.disk.take()?;
        (ts.elapsed() <= WARM_CACHE_TTL).then_some(val)
    }

    pub fn take_warm_crash_logs_30(&self) -> Option<CrashLogSnapshot> {
        let mut w = self.warm.lock();
        let (ts, val) = w.crash_30.take()?;
        (ts.elapsed() <= WARM_CACHE_TTL).then_some(val)
    }

    pub fn cancel(&self, on_progress: Option<&HealthProgressCallback>) -> HealthCheckStatus {
        let snap = {
            let mut g = self.inner.lock();
            if let Some(ref flag) = g.cancel_flag {
                flag.store(true, Ordering::Relaxed);
            }
            if g.status.running {
                let elapsed = g
                    .started_at
                    .map(|s| s.elapsed().as_millis() as u64)
                    .unwrap_or(0);
                g.status.running = false;
                g.status.cancelled = true;
                g.status.elapsed_ms = elapsed;
                for st in &mut g.status.steps {
                    if st.state == "running" {
                        st.state = "cancelled".into();
                    }
                }
                g.started_at = None;
            }
            g.status.clone()
        };
        if let Some(cb) = on_progress {
            cb(&snap);
        }
        snap
    }

    pub fn start(
        self: &Arc<Self>,
        include_winget: bool,
        on_progress: Option<HealthProgressCallback>,
    ) -> HealthCheckStatus {
        let (run_id, cancel_flag, initial_snap) = {
            let mut g = self.inner.lock();
            if g.status.running {
                let mut snap = g.status.clone();
                if let Some(st) = g.started_at {
                    snap.elapsed_ms = st.elapsed().as_millis() as u64;
                }
                return snap;
            }
            g.next_run_id += 1;
            let run_id = g.next_run_id;
            let cancel = Arc::new(AtomicBool::new(false));
            let mut steps = vec![
                HealthCheckStepState {
                    id: "restore".into(),
                    label: "系统还原点".into(),
                    state: "running".into(),
                    elapsed_ms: None,
                },
                HealthCheckStepState {
                    id: "disk".into(),
                    label: "硬盘 SMART 与 C 盘".into(),
                    state: "running".into(),
                    elapsed_ms: None,
                },
                HealthCheckStepState {
                    id: "startup".into(),
                    label: "开机自启动项".into(),
                    state: "running".into(),
                    elapsed_ms: None,
                },
                HealthCheckStepState {
                    id: "crash".into(),
                    label: "近 30 天崩溃日志".into(),
                    state: "running".into(),
                    elapsed_ms: None,
                },
                HealthCheckStepState {
                    id: "drivers".into(),
                    label: "DriverStore 旧驱动".into(),
                    state: "running".into(),
                    elapsed_ms: None,
                },
                HealthCheckStepState {
                    id: "caches".into(),
                    label: "应用与系统缓存".into(),
                    state: "running".into(),
                    elapsed_ms: None,
                },
            ];
            if include_winget {
                steps.push(HealthCheckStepState {
                    id: "winget".into(),
                    label: "WinGet 软件更新".into(),
                    state: "running".into(),
                    elapsed_ms: None,
                });
            }
            let total_steps = steps.len();
            g.started_at = Some(Instant::now());
            g.cancel_flag = Some(cancel.clone());
            g.accum_reclaimable = 0;
            g.accum_safe_ids.clear();
            g.accum_safe_bytes = 0;
            g.status = HealthCheckStatus {
                run_id,
                running: true,
                include_winget,
                completed_steps: 0,
                total_steps,
                elapsed_ms: 0,
                steps,
                partial_items: Vec::new(),
                report: g.status.report.clone(),
                error: None,
                cancelled: false,
            };
            (run_id, cancel, g.status.clone())
        };

        if let Some(ref cb) = on_progress {
            cb(&initial_snap);
        }

        let runner = Arc::clone(self);
        let spawn_res = std::thread::Builder::new()
            .name(format!("wd-health-{run_id}"))
            .spawn(move || {
                runner.execute_run(run_id, include_winget, cancel_flag, on_progress);
            });

        if let Err(e) = spawn_res {
            let mut g = self.inner.lock();
            if g.status.run_id == run_id {
                g.status.running = false;
                g.status.error = Some(format!("无法启动体检线程: {e}"));
                g.started_at = None;
            }
            return g.status.clone();
        }

        initial_snap
    }

    fn record_step(
        &self,
        run_id: u64,
        step_id: &str,
        step_ms: u64,
        ok: bool,
        new_items: Vec<HealthCheckItem>,
        add_reclaimable: u64,
        safe_cache: Option<(Vec<String>, u64)>,
        on_progress: &Option<HealthProgressCallback>,
    ) {
        let maybe_snap = {
            let mut g = self.inner.lock();
            if g.status.run_id != run_id || !g.status.running {
                return;
            }
            if let Some(st) = g.status.steps.iter_mut().find(|s| s.id == step_id) {
                st.state = if ok { "done" } else { "error" }.into();
                st.elapsed_ms = Some(step_ms);
            }
            g.status.completed_steps = g
                .status
                .steps
                .iter()
                .filter(|s| s.state == "done" || s.state == "error")
                .count();
            if let Some(started) = g.started_at {
                g.status.elapsed_ms = started.elapsed().as_millis() as u64;
            }
            g.accum_reclaimable = g.accum_reclaimable.saturating_add(add_reclaimable);
            if let Some((ids, bytes)) = safe_cache {
                g.accum_safe_ids = ids;
                g.accum_safe_bytes = bytes;
            }
            if !new_items.is_empty() {
                g.status.partial_items.extend(new_items);
                g.status
                    .partial_items
                    .sort_by_key(|i| status_rank(&i.status));
            }
            Some(g.status.clone())
        };
        if let (Some(snap), Some(cb)) = (maybe_snap, on_progress) {
            cb(&snap);
        }
    }

    fn execute_run(
        &self,
        run_id: u64,
        include_winget: bool,
        cancel: Arc<AtomicBool>,
        on_progress: Option<HealthProgressCallback>,
    ) {
        let started = Instant::now();
        let cb_ref = &on_progress;
        let cancel_ref = cancel.as_ref();

        std::thread::scope(|s| {
            s.spawn(move || {
                let t = Instant::now();
                let rp = check_restore_point_readonly();
                if cancel_ref.load(Ordering::Relaxed) {
                    return;
                }
                self.record_step(
                    run_id,
                    "restore",
                    t.elapsed().as_millis() as u64,
                    true,
                    vec![build_restore_item(rp)],
                    0,
                    None,
                    cb_ref,
                );
            });
            s.spawn(move || {
                let t = Instant::now();
                let res = hardware::get_disk_health();
                if cancel_ref.load(Ordering::Relaxed) {
                    return;
                }
                match res {
                    Ok(dk) => {
                        let items = build_disk_items(&dk);
                        self.warm.lock().disk = Some((Instant::now(), dk));
                        self.record_step(
                            run_id,
                            "disk",
                            t.elapsed().as_millis() as u64,
                            true,
                            items,
                            0,
                            None,
                            cb_ref,
                        );
                    }
                    Err(_) => {
                        self.record_step(
                            run_id,
                            "disk",
                            t.elapsed().as_millis() as u64,
                            false,
                            Vec::new(),
                            0,
                            None,
                            cb_ref,
                        );
                    }
                }
            });
            s.spawn(move || {
                let t = Instant::now();
                let res = startup::list_startup_items(false);
                if cancel_ref.load(Ordering::Relaxed) {
                    return;
                }
                match res {
                    Ok(st) => {
                        let item = build_startup_item(&st);
                        self.warm.lock().startup = Some((Instant::now(), st));
                        self.record_step(
                            run_id,
                            "startup",
                            t.elapsed().as_millis() as u64,
                            true,
                            vec![item],
                            0,
                            None,
                            cb_ref,
                        );
                    }
                    Err(_) => {
                        self.record_step(
                            run_id,
                            "startup",
                            t.elapsed().as_millis() as u64,
                            false,
                            Vec::new(),
                            0,
                            None,
                            cb_ref,
                        );
                    }
                }
            });
            s.spawn(move || {
                let t = Instant::now();
                let res = sys_repair::read_crash_logs(30);
                if cancel_ref.load(Ordering::Relaxed) {
                    return;
                }
                match res {
                    Ok(cr) => {
                        let item = build_crash_item(&cr);
                        self.warm.lock().crash_30 = Some((Instant::now(), cr));
                        self.record_step(
                            run_id,
                            "crash",
                            t.elapsed().as_millis() as u64,
                            true,
                            vec![item],
                            0,
                            None,
                            cb_ref,
                        );
                    }
                    Err(_) => {
                        self.record_step(
                            run_id,
                            "crash",
                            t.elapsed().as_millis() as u64,
                            false,
                            Vec::new(),
                            0,
                            None,
                            cb_ref,
                        );
                    }
                }
            });
            s.spawn(move || {
                let t = Instant::now();
                let res = software::list_driver_store();
                if cancel_ref.load(Ordering::Relaxed) {
                    return;
                }
                match res {
                    Ok(drv) => {
                        let (item, recl) = build_drivers_item(&drv);
                        self.warm.lock().drivers = Some((Instant::now(), drv));
                        self.record_step(
                            run_id,
                            "drivers",
                            t.elapsed().as_millis() as u64,
                            true,
                            vec![item],
                            recl,
                            None,
                            cb_ref,
                        );
                    }
                    Err(_) => {
                        self.record_step(
                            run_id,
                            "drivers",
                            t.elapsed().as_millis() as u64,
                            false,
                            Vec::new(),
                            0,
                            None,
                            cb_ref,
                        );
                    }
                }
            });
            s.spawn(move || {
                let t = Instant::now();
                let res = hardware::scan_app_caches_with_options(false, Some(cancel_ref));
                if cancel_ref.load(Ordering::Relaxed) {
                    return;
                }
                match res {
                    Ok(caches) => {
                        let (item, clean, s_ids, s_bytes) = build_caches_item(&caches);
                        self.record_step(
                            run_id,
                            "caches",
                            t.elapsed().as_millis() as u64,
                            true,
                            vec![item],
                            clean,
                            Some((s_ids, s_bytes)),
                            cb_ref,
                        );
                    }
                    Err(_) => {
                        self.record_step(
                            run_id,
                            "caches",
                            t.elapsed().as_millis() as u64,
                            false,
                            Vec::new(),
                            0,
                            None,
                            cb_ref,
                        );
                    }
                }
            });
            if include_winget {
                s.spawn(move || {
                    let t = Instant::now();
                    let res = software::list_winget_upgrades();
                    if cancel_ref.load(Ordering::Relaxed) {
                        return;
                    }
                    match res {
                        Ok(upgs) => {
                            let item = build_winget_item(&upgs);
                            self.record_step(
                                run_id,
                                "winget",
                                t.elapsed().as_millis() as u64,
                                true,
                                vec![item],
                                0,
                                None,
                                cb_ref,
                            );
                        }
                        Err(_) => {
                            self.record_step(
                                run_id,
                                "winget",
                                t.elapsed().as_millis() as u64,
                                false,
                                Vec::new(),
                                0,
                                None,
                                cb_ref,
                            );
                        }
                    }
                });
            }
        });

        if cancel.load(Ordering::Relaxed) {
            return;
        }

        let final_snap = {
            let mut g = self.inner.lock();
            if g.status.run_id != run_id || !g.status.running {
                return;
            }
            let elapsed_ms = started.elapsed().as_millis() as u64;
            let mut items = std::mem::take(&mut g.status.partial_items);
            items.sort_by_key(|i| status_rank(&i.status));
            let ok_count = items.iter().filter(|i| i.status == "ok").count();
            let warn_count = items.iter().filter(|i| i.status == "warn").count();
            let danger_count = items.iter().filter(|i| i.status == "danger").count();
            let info_count = items.iter().filter(|i| i.status == "info").count();
            let report = HealthCheckReport {
                scanned_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                elapsed_ms,
                ok_count,
                warn_count,
                danger_count,
                info_count,
                total_reclaimable_bytes: g.accum_reclaimable,
                safe_cache_ids: std::mem::take(&mut g.accum_safe_ids),
                safe_cache_bytes: g.accum_safe_bytes,
                winget_checked: include_winget,
                items,
            };
            g.status.running = false;
            g.status.elapsed_ms = elapsed_ms;
            g.status.completed_steps = g.status.total_steps;
            g.status.report = Some(report);
            g.started_at = None;
            g.status.clone()
        };

        if let Some(ref cb) = on_progress {
            cb(&final_snap);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_exhaustion_changes_health_even_without_a_bsod() {
        let mut log = CrashLogSnapshot {
            days: 30, minidump_dir: String::new(), dump_files: vec![], events: vec![],
            bsod_count: 0, power_loss_count: 0, gpu_reset_count: 0, hardware_err_count: 0,
            app_crash_count: 0, memory_exhaustion_count: 0, memory_diagnostic_count: 0,
            summary_text: String::new(), note: None,
        };
        assert_eq!(build_crash_item(&log).status, "ok");
        log.memory_diagnostic_count = 1;
        assert_eq!(build_crash_item(&log).status, "warn");
        log.memory_exhaustion_count = 2;
        let item = build_crash_item(&log);
        assert_eq!(item.status, "danger");
        assert_eq!(item.status_label, "2 次内存耗尽");
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "Read-only smoke test for the local Windows Event Log"]
    fn inspect_local_commit_events() {
        let cr = sys_repair::read_crash_logs(30).unwrap();
        println!("{} · {} · {:?}", build_crash_item(&cr).status, cr.summary_text, cr.note);
        for event in cr.events.iter().filter(|ev| ev.memory.is_some()).take(5) {
            println!("{} {}", event.timestamp, serde_json::to_string(&event.memory).unwrap());
        }
    }

    #[test]
    fn spec_formatter_generates_plain_and_markdown() {
        let s = HardwareSpecSheet {
            generated_at: "2026-12-07 16:00:00".into(),
            computer_name: "DESKTOP-TEST".into(),
            os_name: "Windows 11 Pro".into(),
            os_version: "24H2".into(),
            os_build: "26300".into(),
            os_arch: "64-bit".into(),
            install_date: "2026-01-01".into(),
            cpu_name: "Intel Core Ultra 9 285K".into(),
            cpu_cores: 24,
            cpu_threads: 24,
            cpu_max_mhz: 3700,
            board_vendor: "ASUSTeK".into(),
            board_product: "TUF GAMING Z890-PLUS WIFI".into(),
            bios_vendor: "AMI".into(),
            bios_version: "1203".into(),
            bios_date: "2025-06-01".into(),
            total_ram_bytes: 32 * 1024 * 1024 * 1024,
            ram_modules: vec![],
            gpus: vec![],
            monitors: vec![],
            disks: vec![],
            nics: vec![],
            plain_text: String::new(),
            markdown_text: String::new(),
        };
        let (plain, md) = format_spec_texts(&s);
        assert!(plain.contains("Intel Core Ultra 9 285K"));
        assert!(md.contains("| 处理器 | Intel Core Ultra 9 285K"));
    }

    #[test]
    fn parses_wmi_dmtf_datetime() {
        let parsed = parse_wmi_dmtf_local("20261201103045.000000+480");
        assert!(parsed.is_some());
        let (_days, label) = parsed.unwrap();
        assert_eq!(label.len(), 16);
        assert!(label.starts_with("2026-12-01 "));
        assert!(parse_wmi_dmtf_local("invalid").is_none());
    }

    #[test]
    fn health_runner_initial_status_and_cancel_are_safe() {
        let runner = Arc::new(HealthCheckRunner::new());
        let st = runner.status();
        assert!(!st.running);
        assert_eq!(st.run_id, 0);
        assert!(st.report.is_none());
        let after_cancel = runner.cancel(None);
        assert!(!after_cancel.running);
        assert!(!after_cancel.cancelled);
    }

    #[test]
    fn health_check_native_smoke_and_timing() {
        let runner = Arc::new(HealthCheckRunner::new());
        let st = runner.start(false, None);
        assert!(st.running);
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let cur = runner.status();
            if !cur.running {
                let rep = cur.report.expect("health check report missing");
                for step in &cur.steps {
                    eprintln!(
                        "[bench-step] {:<10} {:>6} ms  ({})",
                        step.id,
                        step.elapsed_ms.unwrap_or(0),
                        step.state
                    );
                }
                eprintln!(
                    "[bench] total wall: {} ms ({} items: {} danger, {} warn, {} info, {} ok)",
                    rep.elapsed_ms,
                    rep.items.len(),
                    rep.danger_count,
                    rep.warn_count,
                    rep.info_count,
                    rep.ok_count
                );
                assert!(
                    rep.items.len() >= 5,
                    "expected at least 5 items, got {}",
                    rep.items.len()
                );
                break;
            }
            assert!(Instant::now() < deadline, "health check timed out");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
