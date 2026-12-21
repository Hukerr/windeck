use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::core::error::{AppError, AppResult};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Escape a single URI component as UTF-8, including spaces and literal '+'.
#[cfg(any(windows, test))]
pub(crate) fn encode_uri_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                use std::fmt::Write;
                let _ = write!(&mut out, "%{b:02X}");
            }
        }
    }
    out
}

/// Resolves a Windows indirect / PRI resource string (such as
/// `@{PackageFullName?ms-resource://Pkg/Resources/AppDisplayName}`) via `SHLoadIndirectString`.
pub fn load_indirect_string(source: &str) -> Option<String> {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::SHLoadIndirectString;
        let src_w = to_wide(source);
        let mut buf = vec![0u16; 512];
        let res = unsafe { SHLoadIndirectString(PCWSTR(src_w.as_ptr()), &mut buf, None) };
        if res.is_ok() {
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let decoded = String::from_utf16_lossy(&buf[..end]).trim().to_string();
            if !decoded.is_empty() {
                return Some(decoded);
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        let _ = source;
        None
    }
}

/// Converts current UTC time into Windows FILETIME (100-ns intervals since 1601-01-01).
pub fn current_windows_filetime() -> u64 {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let unix_100ns = dur
        .as_secs()
        .saturating_mul(10_000_000)
        .saturating_add((dur.subsec_nanos() / 100) as u64);
    unix_100ns.saturating_add(116_444_736_000_000_000)
}

/// Builds a 12-byte `StartupApproved` value compatible with Windows 11 Task Manager.
pub fn make_startup_approved_bytes(enabled: bool) -> Vec<u8> {
    let mut out = vec![0u8; 12];
    if enabled {
        out[0] = 0x02;
    } else {
        out[0] = 0x03;
        let ft = current_windows_filetime().to_le_bytes();
        out[4..12].copy_from_slice(&ft);
    }
    out
}

/// Interprets a Windows `StartupApproved` binary entry (`byte[0]` odd = disabled, even = enabled).
pub fn is_startup_approved_enabled(bytes: &[u8]) -> bool {
    match bytes.first() {
        Some(&b) => (b & 0x01) == 0,
        None => true,
    }
}

/// Decodes raw bytes emitted by native Windows CLI tools using the active OEM codepage (e.g. CP936 on zh-CN).
pub fn decode_oem(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    #[cfg(windows)]
    {
        use windows::Win32::Globalization::{
            MultiByteToWideChar, CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS,
        };
        if let Ok(utf8) = std::str::from_utf8(bytes) {
            return utf8.to_string();
        }
        unsafe {
            let needed = MultiByteToWideChar(
                CP_OEMCP,
                MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
                bytes,
                None,
            );
            if needed > 0 {
                let mut wide = vec![0u16; needed as usize];
                let written = MultiByteToWideChar(
                    CP_OEMCP,
                    MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
                    bytes,
                    Some(&mut wide),
                );
                if written > 0 {
                    return String::from_utf16_lossy(&wide[..written as usize]);
                }
            }
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// Decodes UTF-8 bytes directly, falling back to CP936 (GBK) for legacy Chinese HTTP endpoints
/// (e.g. `whois.pconline.com.cn`) regardless of the host Windows OEM codepage.
pub fn decode_utf8_or_gbk(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    if let Ok(utf8) = std::str::from_utf8(bytes) {
        return utf8.to_string();
    }
    #[cfg(windows)]
    {
        use windows::Win32::Globalization::{MultiByteToWideChar, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
        const CP_GBK: u32 = 936;
        unsafe {
            let needed =
                MultiByteToWideChar(CP_GBK, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None);
            if needed > 0 {
                let mut wide = vec![0u16; needed as usize];
                let written = MultiByteToWideChar(
                    CP_GBK,
                    MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
                    bytes,
                    Some(&mut wide),
                );
                if written > 0 {
                    return String::from_utf16_lossy(&wide[..written as usize]);
                }
            }
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

pub struct CmdOutput {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Gently trims the current process's Windows working set when returning to pure-Rust tray mode.
pub fn trim_process_memory() {
    #[cfg(windows)]
    {
        use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
        use windows::Win32::System::Threading::GetCurrentProcess;
        unsafe {
            let _ = EmptyWorkingSet(GetCurrentProcess());
        }
    }
}

/// Formats an interface link speed in bits/sec into a concise human string (`2.5 Gbps`, `1 Gbps`, `100 Mbps`).
pub fn format_link_speed_bps(bps: u64) -> String {
    if bps == 0 || bps == u64::MAX {
        return String::new();
    }
    if bps >= 1_000_000_000 {
        let g = (bps as f64) / 1_000_000_000.0;
        if (g - g.round()).abs() < 0.05 {
            format!("{:.0} Gbps", g.round())
        } else {
            format!("{g:.1} Gbps")
        }
    } else if bps >= 1_000_000 {
        format!("{:.0} Mbps", (bps as f64) / 1_000_000.0)
    } else if bps >= 1_000 {
        format!("{:.0} Kbps", (bps as f64) / 1_000.0)
    } else {
        format!("{bps} bps")
    }
}

#[derive(Debug, Clone)]
pub struct ActiveIpv4Adapter {
    pub alias: String,
    pub if_type: u32,
    pub is_virtual: bool,
    pub link_speed_bps: u64,
    pub ipv4: String,
    pub prefix_len: u8,
}

/// Identifies virtual / TUN / VPN / hypervisor network interfaces from NDIS metadata and name/desc.
pub fn is_virtual_adapter_meta(is_hardware: bool, if_type: u32, lower_alias_and_desc: &str) -> bool {
    if !is_hardware || matches!(if_type, 24 | 53 | 131) {
        return true;
    }
    let hay = lower_alias_and_desc;
    [
        "wintun",
        "wireguard",
        "singbox",
        "sing-box",
        "clash",
        "mihomo",
        "easytier",
        "flclash",
        "hiddify",
        "nekoray",
        "v2ray",
        "xray",
        "openvpn",
        "tailscale",
        "zerotier",
        "hamachi",
        "radmin",
        "vmware",
        "virtualbox",
        "hyper-v",
        "vethernet",
        "wsl",
        "docker",
        "podman",
        "bluetooth",
        "loopback",
        "pseudo",
        "tunnel",
        "tap-windows",
        "vpn",
        "_tun",
        "-tun",
        " tun",
        "tun ",
        "_tap",
        "-tap",
        " tap",
        "tap ",
    ]
    .iter()
    .any(|kw| hay.contains(kw))
}

/// Enumerates active IPv4 adapters via pure Win32 (`GetIfTable2` + `GetIpAddrTable`, `< 1 ms`,
/// zero subprocesses, zero outbound packets).
pub fn enumerate_active_ipv4_adapters_native() -> Vec<ActiveIpv4Adapter> {
    #[cfg(windows)]
    {
        use std::collections::HashMap;
        use windows::Win32::Foundation::NO_ERROR;
        use windows::Win32::NetworkManagement::IpHelper::{
            FreeMibTable, GetIfTable2, GetIpAddrTable, MIB_IF_TABLE2, MIB_IPADDRTABLE,
        };
        use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;

        let mut addrs_by_idx: HashMap<u32, Vec<(String, u8)>> = HashMap::new();
        let mut ip_buf_size = 0u32;
        unsafe {
            let _ = GetIpAddrTable(None, &mut ip_buf_size, false);
        }
        if ip_buf_size > 0 {
            let mut raw = vec![0u8; ip_buf_size as usize];
            let tbl_ptr = raw.as_mut_ptr() as *mut MIB_IPADDRTABLE;
            if unsafe { GetIpAddrTable(Some(tbl_ptr), &mut ip_buf_size, false) } == 0 {
                let count = unsafe { (*tbl_ptr).dwNumEntries } as usize;
                let rows = unsafe { std::slice::from_raw_parts((*tbl_ptr).table.as_ptr(), count) };
                for r in rows {
                    let b = r.dwAddr.to_le_bytes();
                    if b[0] == 0 || b[0] == 127 || (b[0] == 169 && b[1] == 254) {
                        continue;
                    }
                    let ip = format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]);
                    let prefix_len = r.dwMask.count_ones() as u8;
                    addrs_by_idx
                        .entry(r.dwIndex)
                        .or_default()
                        .push((ip, prefix_len));
                }
            }
        }
        if addrs_by_idx.is_empty() {
            return Vec::new();
        }

        let mut table_ptr: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if unsafe { GetIfTable2(&mut table_ptr) } != NO_ERROR || table_ptr.is_null() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let num = unsafe { (*table_ptr).NumEntries } as usize;
        let rows = unsafe { std::slice::from_raw_parts((*table_ptr).Table.as_ptr(), num) };
        for row in rows {
            if row.OperStatus != IfOperStatusUp || row.Type == 24 {
                continue;
            }
            let Some(ips) = addrs_by_idx.get(&row.InterfaceIndex) else {
                continue;
            };
            let alias_end = row
                .Alias
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(row.Alias.len());
            let alias = String::from_utf16_lossy(&row.Alias[..alias_end])
                .trim()
                .to_string();
            let desc_end = row
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(row.Description.len());
            let desc = String::from_utf16_lossy(&row.Description[..desc_end])
                .trim()
                .to_string();
            if alias.is_empty()
                || desc.contains("WFP ")
                || desc.contains("QoS Packet")
                || desc.contains("Filter")
                || desc.contains("Kernel Debug")
                || desc.contains("Virtual Switch")
            {
                continue;
            }
            let hay = format!("{alias} {desc}").to_ascii_lowercase();
            let is_virtual = is_virtual_adapter_meta(
                (row.InterfaceAndOperStatusFlags._bitfield & 0x01) != 0,
                row.Type,
                &hay,
            );
            let bps = row.TransmitLinkSpeed.max(row.ReceiveLinkSpeed);
            for (ip, prefix_len) in ips {
                out.push(ActiveIpv4Adapter {
                    alias: alias.clone(),
                    if_type: row.Type,
                    is_virtual,
                    link_speed_bps: bps,
                    ipv4: ip.clone(),
                    prefix_len: *prefix_len,
                });
            }
        }
        unsafe {
            FreeMibTable(table_ptr.cast());
        }
        out
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Fast pure-Win32 (`GetIfTable2` + `GetIpAddrTable`) active NIC summary (`< 1 ms`, zero subprocesses).
/// Prefers physical non-virtual Ethernet/Wi-Fi adapters with a valid non-APIPA IPv4 address.
pub fn active_network_summary_native() -> Option<(String, String, String)> {
    #[cfg(windows)]
    {
        use std::collections::HashMap;
        use windows::Win32::Foundation::NO_ERROR;
        use windows::Win32::NetworkManagement::IpHelper::{
            FreeMibTable, GetIfTable2, GetIpAddrTable, MIB_IF_TABLE2, MIB_IPADDRTABLE,
        };
        use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;

        // 1. Collect IPv4 addresses keyed by interface index.
        let mut ipv4_by_idx: HashMap<u32, String> = HashMap::new();
        let mut ip_buf_size = 0u32;
        unsafe {
            let _ = GetIpAddrTable(None, &mut ip_buf_size, false);
        }
        if ip_buf_size > 0 {
            let mut raw = vec![0u8; ip_buf_size as usize];
            let tbl_ptr = raw.as_mut_ptr() as *mut MIB_IPADDRTABLE;
            if unsafe { GetIpAddrTable(Some(tbl_ptr), &mut ip_buf_size, false) } == 0 {
                let count = unsafe { (*tbl_ptr).dwNumEntries } as usize;
                let rows = unsafe { std::slice::from_raw_parts((*tbl_ptr).table.as_ptr(), count) };
                for r in rows {
                    let b = r.dwAddr.to_le_bytes();
                    if b[0] == 0 || b[0] == 127 {
                        continue;
                    }
                    let ip = format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]);
                    let is_apipa = b[0] == 169 && b[1] == 254;
                    ipv4_by_idx
                        .entry(r.dwIndex)
                        .and_modify(|cur| {
                            if cur.starts_with("169.254.") && !is_apipa {
                                *cur = ip.clone();
                            }
                        })
                        .or_insert(ip);
                }
            }
        }

        // 2. Scan MIB_IF_TABLE2 for active adapters.
        let mut table_ptr: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if unsafe { GetIfTable2(&mut table_ptr) } != NO_ERROR || table_ptr.is_null() {
            return None;
        }
        let mut best: Option<(u8, u64, String, String, String)> = None;
        let num = unsafe { (*table_ptr).NumEntries } as usize;
        let rows = unsafe { std::slice::from_raw_parts((*table_ptr).Table.as_ptr(), num) };
        for row in rows {
            if row.OperStatus != IfOperStatusUp || row.Type == 24 {
                continue;
            }
            let alias_end = row.Alias.iter().position(|&c| c == 0).unwrap_or(row.Alias.len());
            let alias = String::from_utf16_lossy(&row.Alias[..alias_end]).trim().to_string();
            let desc_end = row
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(row.Description.len());
            let desc = String::from_utf16_lossy(&row.Description[..desc_end])
                .trim()
                .to_string();
            if alias.is_empty()
                || desc.contains("WFP ")
                || desc.contains("QoS Packet")
                || desc.contains("Filter")
                || desc.contains("Kernel Debug")
                || desc.contains("Virtual Switch")
            {
                continue;
            }
            let hay = format!("{alias} {desc}").to_ascii_lowercase();
            let is_virtual = is_virtual_adapter_meta(
                (row.InterfaceAndOperStatusFlags._bitfield & 0x01) != 0,
                row.Type,
                &hay,
            );

            let ip = ipv4_by_idx
                .get(&row.InterfaceIndex)
                .cloned()
                .unwrap_or_else(|| "—".into());
            let has_real_ip = ip != "—" && !ip.starts_with("169.254.");
            let is_phys_lan_wifi = !is_virtual && (row.Type == 6 || row.Type == 71);
            let rank: u8 = match (is_phys_lan_wifi, !is_virtual, has_real_ip, row.Type == 6) {
                (true, _, true, true) => 0,
                (true, _, true, false) => 1,
                (_, true, true, _) => 2,
                (true, _, false, _) => 3,
                (_, false, true, _) => 4,
                _ => 5,
            };
            let bps = row.TransmitLinkSpeed.max(row.ReceiveLinkSpeed);
            let speed = if is_virtual && bps >= 100_000_000_000 {
                String::new()
            } else {
                format_link_speed_bps(bps)
            };
            let better = match &best {
                None => true,
                Some((br, b_bps, _, _, _)) => rank < *br || (rank == *br && bps > *b_bps),
            };
            if better {
                best = Some((rank, bps, alias, speed, ip));
            }
        }
        unsafe {
            FreeMibTable(table_ptr.cast());
        }
        best.map(|(_, _, n, s, ip)| (n, s, ip))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Default safety ceiling for general hidden CLI helpers (`DISM` / `SFC` / `WinGet` may take 10-20+ min).
const DEFAULT_CLI_TIMEOUT: Duration = Duration::from_secs(1800);
/// Default timeout for PowerShell snippets so a hung script never deadlocks the elevated worker.
const DEFAULT_POWERSHELL_TIMEOUT: Duration = Duration::from_secs(120);

/// Resolves the canonical Windows PowerShell 5.1 binary under `%SystemRoot%` to avoid PATH hijacking.
pub fn resolve_powershell_exe() -> PathBuf {
    if let Ok(root) = std::env::var("SystemRoot") {
        let full = Path::new(&root)
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        if full.is_file() {
            return full;
        }
    }
    let fallback = PathBuf::from(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe");
    if fallback.is_file() {
        fallback
    } else {
        PathBuf::from("powershell.exe")
    }
}

fn run_command_bounded(
    mut cmd: std::process::Command,
    exe_label: &str,
    timeout: Option<Duration>,
) -> AppResult<(i32, Vec<u8>, Vec<u8>)> {
    use std::io::Read;

    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd
        .spawn()
        .map_err(|e| AppError::System(format!("无法执行 {exe_label}: {e}")))?;

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();

    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut p) = stdout_pipe {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut p) = stderr_pipe {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });

    if let Some(dur) = timeout {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
            use windows::Win32::System::Threading::WaitForSingleObject;

            let wait_ms = dur.as_millis().min((u32::MAX - 1) as u128) as u32;
            let waited = unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), wait_ms) };
            if waited != WAIT_OBJECT_0 {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AppError::System(format!(
                    "执行 {exe_label} 超时（超过 {} 秒），已中止子进程",
                    dur.as_secs()
                )));
            }
        }
        #[cfg(not(windows))]
        {
            let deadline = std::time::Instant::now() + dur;
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) => {
                        if std::time::Instant::now() >= deadline {
                            let _ = child.kill();
                            let _ = child.wait();
                            return Err(AppError::System(format!(
                                "执行 {exe_label} 超时（超过 {} 秒），已中止子进程",
                                dur.as_secs()
                            )));
                        }
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    Err(e) => {
                        let _ = child.kill();
                        return Err(AppError::System(format!("等待 {exe_label} 失败: {e}")));
                    }
                }
            }
        }
    }

    let status = child
        .wait()
        .map_err(|e| AppError::System(format!("等待 {exe_label} 退出失败: {e}")))?;
    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();
    Ok((status.code().unwrap_or(-1), stdout, stderr))
}

/// Runs a fixed Windows executable with zero console window flicker and an explicit timeout,
/// decoding OEM output cleanly.
pub fn run_hidden_oem_timeout(exe: &str, args: &[&str], timeout: Duration) -> AppResult<CmdOutput> {
    let mut cmd = std::process::Command::new(exe);
    cmd.args(args);
    let (code, stdout, stderr) = run_command_bounded(cmd, exe, Some(timeout))?;
    Ok(CmdOutput {
        code,
        stdout: decode_oem(&stdout),
        stderr: decode_oem(&stderr),
    })
}

/// Runs a fixed Windows executable with zero console window flicker, decoding OEM output cleanly.
pub fn run_hidden_oem(exe: &str, args: &[&str]) -> AppResult<CmdOutput> {
    run_hidden_oem_timeout(exe, args, DEFAULT_CLI_TIMEOUT)
}

/// Runs a fixed Windows executable with zero console window flicker and an explicit timeout,
/// decoding stdout as UTF-8 and stderr with UTF-8-first / OEM fallback.
pub fn run_hidden_utf8_timeout(
    exe: &str,
    args: &[&str],
    timeout: Duration,
) -> AppResult<CmdOutput> {
    let mut cmd = std::process::Command::new(exe);
    cmd.args(args);
    let (code, stdout, stderr) = run_command_bounded(cmd, exe, Some(timeout))?;
    Ok(CmdOutput {
        code,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: decode_oem(&stderr),
    })
}

/// Runs a fixed Windows executable with zero console window flicker, decoding stdout as UTF-8
/// and stderr with UTF-8-first / OEM fallback.
pub fn run_hidden_utf8(exe: &str, args: &[&str]) -> AppResult<CmdOutput> {
    run_hidden_utf8_timeout(exe, args, DEFAULT_CLI_TIMEOUT)
}

/// Returns `true` if `path` exists as a symlink, NTFS junction, or any Windows reparse point
/// (`FILE_ATTRIBUTE_REPARSE_POINT`). Never follows the link itself.
pub fn is_reparse_point_or_symlink(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT_BIT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT_BIT) != 0 {
            return true;
        }
    }
    false
}

/// Validates and normalizes an absolute Windows drive path (`C:\...`), blocking path-filter
/// bypasses (`C:/Windows`, `..`, `\\?\C:\`, `\\.\`, UNC shares, control chars).
/// When `require_exists` is true, canonicalizes via the OS (resolving any intermediate junctions
/// or symlinks) and strips the verbatim `\\?\` prefix for consistent prefix comparisons.
pub fn canonical_safe_path(raw: &str, require_exists: bool) -> AppResult<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput("路径不能为空".into()));
    }
    if trimmed.chars().any(|c| c == '\0' || c.is_control()) {
        return Err(AppError::InvalidInput("路径包含非法控制字符".into()));
    }
    let slashed = trimmed.replace('/', "\\");
    if slashed.starts_with(r"\\?\")
        || slashed.starts_with(r"\\.\")
        || slashed.starts_with(r"\??\")
        || slashed.starts_with(r"\\")
    {
        return Err(AppError::InvalidInput(
            "不支持设备路径、长路径前缀 (\\\\?\\) 或网络共享路径".into(),
        ));
    }

    let bytes = slashed.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        return Err(AppError::InvalidInput(format!(
            "请输入完整的绝对磁盘路径（例如 C:\\Folder）: {trimmed}"
        )));
    }

    let drive = (bytes[0] as char).to_ascii_uppercase();
    let rest = &slashed[3..];
    let mut parts: Vec<&str> = Vec::new();
    for seg in rest.split('\\') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(AppError::InvalidInput(
                "路径不允许包含上级目录跳转 (..)".into(),
            ));
        }
        if seg.chars().any(|c| matches!(c, '<' | '>' | '"' | '|' | '?' | '*')) {
            return Err(AppError::InvalidInput("路径包含非法文件名字符".into()));
        }
        parts.push(seg);
    }

    let mut normalized = PathBuf::from(format!("{drive}:\\"));
    for seg in parts {
        normalized.push(seg);
    }

    if !require_exists {
        return Ok(normalized);
    }

    let canon = std::fs::canonicalize(&normalized)
        .map_err(|e| AppError::InvalidInput(format!("路径不存在或无法访问 ({trimmed}): {e}")))?;
    let canon_str = canon.to_string_lossy();
    if canon_str.starts_with(r"\\?\UNC\") {
        return Err(AppError::InvalidInput("不支持网络共享路径".into()));
    }
    if let Some(stripped) = canon_str.strip_prefix(r"\\?\") {
        let sb = stripped.as_bytes();
        if sb.len() >= 3 && sb[0].is_ascii_alphabetic() && sb[1] == b':' && sb[2] == b'\\' {
            return Ok(PathBuf::from(stripped));
        }
    }
    Ok(canon)
}

#[cfg(windows)]
fn path_to_wide_nul(path: &Path) -> Vec<u16> {
    let mut w = path_to_wide_no_nul(path);
    w.push(0);
    w
}

/// Atomically writes bytes to `target` (same-directory temp file -> `sync_all` -> replace).
/// Prevents truncated/corrupted critical files like `hosts` or `.wslconfig` on crash or power loss.
/// Rejects symlinks/junctions on both parent directory and target file, uses a UUID temp nonce,
/// and preserves existing NTFS DACLs/attributes via `ReplaceFileW`.
pub fn atomic_write_bytes(target: &Path, data: &[u8]) -> AppResult<()> {
    use std::io::Write;
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| AppError::InvalidInput("目标文件路径缺少父目录".into()))?;
    if is_reparse_point_or_symlink(parent) {
        return Err(AppError::InvalidInput(format!(
            "拒绝写入符号链接或重解析点目录: {}",
            parent.display()
        )));
    }
    if !parent.exists() {
        std::fs::create_dir_all(parent)
            .map_err(|e| AppError::System(format!("创建目录失败: {e}")))?;
        if is_reparse_point_or_symlink(parent) {
            return Err(AppError::InvalidInput(format!(
                "拒绝写入符号链接或重解析点目录: {}",
                parent.display()
            )));
        }
    }
    if let Ok(meta) = std::fs::symlink_metadata(target) {
        if is_reparse_point_or_symlink(target) {
            return Err(AppError::InvalidInput(format!(
                "拒绝覆盖符号链接或重解析点文件: {}",
                target.display()
            )));
        }
        if meta.is_dir() {
            return Err(AppError::InvalidInput(format!(
                "目标路径是目录而非文件: {}",
                target.display()
            )));
        }
    }

    let file_name = target
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let nonce = format!(
        ".{file_name}.windeck.{}.{}.tmp",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    );
    let tmp_path = parent.join(nonce);

    let mut created_tmp = false;
    let write_res = (|| -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        created_tmp = true;
        f.write_all(data)?;
        f.sync_all()?;
        Ok(())
    })();

    if let Err(e) = write_res {
        if created_tmp {
            let _ = std::fs::remove_file(&tmp_path);
        }
        return Err(if e.kind() == std::io::ErrorKind::PermissionDenied {
            if crate::core::system_info::is_current_process_elevated() {
                AppError::System(format!(
                    "系统安全策略或文件只读/占用状态拒绝写入 {}",
                    target.display()
                ))
            } else {
                AppError::ElevationRequired(format!("写入 {} 需要管理员权限", target.display()))
            }
        } else {
            AppError::System(format!("写入临时文件失败: {e}"))
        });
    }

    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{
            MoveFileExW, ReplaceFileW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
            REPLACEFILE_IGNORE_MERGE_ERRORS, REPLACEFILE_WRITE_THROUGH,
        };
        let src_w = path_to_wide_nul(&tmp_path);
        let dst_w = path_to_wide_nul(target);
        let target_exists = std::fs::symlink_metadata(target).is_ok();

        let res = if target_exists {
            // Re-check target is still not a reparse point right before replacement.
            if is_reparse_point_or_symlink(target) {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(AppError::InvalidInput(format!(
                    "拒绝覆盖符号链接或重解析点文件: {}",
                    target.display()
                )));
            }
            let replace_res = unsafe {
                ReplaceFileW(
                    PCWSTR(dst_w.as_ptr()),
                    PCWSTR(src_w.as_ptr()),
                    PCWSTR::null(),
                    REPLACEFILE_WRITE_THROUGH | REPLACEFILE_IGNORE_MERGE_ERRORS,
                    None,
                    None,
                )
            };
            match replace_res {
                Ok(()) => Ok(()),
                Err(e) => {
                    let code = e.code().0 as u32 & 0xFFFF;
                    // Fallback to MoveFileExW if target vanished or filesystem lacks ReplaceFileW support.
                    if matches!(code, 1 | 2 | 50 | 1176) {
                        unsafe {
                            MoveFileExW(
                                PCWSTR(src_w.as_ptr()),
                                PCWSTR(dst_w.as_ptr()),
                                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                            )
                        }
                    } else {
                        Err(e)
                    }
                }
            }
        } else {
            unsafe {
                MoveFileExW(
                    PCWSTR(src_w.as_ptr()),
                    PCWSTR(dst_w.as_ptr()),
                    MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                )
            }
        };

        if let Err(e) = res {
            let _ = std::fs::remove_file(&tmp_path);
            let code = e.code().0 as u32 & 0xFFFF;
            if code == 5 {
                if crate::core::system_info::is_current_process_elevated() {
                    return Err(AppError::System(format!(
                        "系统安全策略、只读属性或占用状态拒绝替换 {}",
                        target.display()
                    )));
                }
                return Err(AppError::ElevationRequired(format!(
                    "替换 {} 需要管理员权限",
                    target.display()
                )));
            }
            return Err(AppError::System(format!("原子替换文件失败: {e}")));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        if let Err(e) = std::fs::rename(&tmp_path, target) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(AppError::System(format!("原子替换文件失败: {e}")));
        }
        Ok(())
    }
}

pub fn atomic_write_str(target: &Path, content: &str) -> AppResult<()> {
    atomic_write_bytes(target, content.as_bytes())
}

/// Shared hard-lock guard protecting critical Windows kernel, session, AV, Win11 26H2 shell/search/IME/broker
/// processes, and WinDeck itself against accidental termination, throttling, or aggressive memory trimming.
pub fn is_protected_process_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "system"
            | "registry"
            | "idle"
            | "system idle process"
            | "memory compression"
            | "secure system"
            | "smss.exe"
            | "csrss.exe"
            | "wininit.exe"
            | "services.exe"
            | "lsass.exe"
            | "lsaiso.exe"
            | "svchost.exe"
            | "winlogon.exe"
            | "dwm.exe"
            | "fontdrvhost.exe"
            | "sihost.exe"
            | "audiodg.exe"
            | "msmpeng.exe"
            | "mpdefendercoreservice.exe"
            | "securityhealthservice.exe"
            | "nissrv.exe"
            | "dashost.exe"
            | "wudfhost.exe"
            | "ntoskrnl.exe"
            | "windeck.exe"
            | "pc-control.exe"
            | "explorer.exe"
            | "searchhost.exe"
            | "startmenuexperiencehost.exe"
            | "shellhost.exe"
            | "shellexperiencehost.exe"
            | "textinputhost.exe"
            | "ctfmon.exe"
            | "runtimebroker.exe"
            | "searchindexer.exe"
            | "applicationframehost.exe"
            | "taskhostw.exe"
            | "lockapp.exe"
            | "consent.exe"
            | "credentialuibroker.exe"
            | "dllhost.exe"
            | "tabtip.exe"
    )
}

/// Explicit alias emphasizing coverage of both Windows kernel and Win11 shell/search/IME/broker processes.
pub fn is_protected_shell_or_kernel_process(name: &str) -> bool {
    is_protected_process_name(name)
}

/// Returns `true` for processes that must NEVER be terminated or restarted by generic tools.
/// Excludes `explorer.exe` ONLY so dedicated callers (such as File Locksmith) can offer a
/// controlled, Medium-IL Explorer restart instead of raw `TerminateProcess`.
/// Callers performing raw termination, CPU throttling, EcoQoS, or working-set trimming MUST use
/// `is_protected_process_name()` instead.
pub fn is_hard_protected_kill_process(name: &str) -> bool {
    is_protected_process_name(name) && !name.trim().eq_ignore_ascii_case("explorer.exe")
}

/// Returns the Terminal Services session ID for the current process.
pub fn current_session_id() -> Option<u32> {
    process_session_id(std::process::id())
}

/// Returns the Terminal Services session ID for `pid`.
pub fn process_session_id(pid: u32) -> Option<u32> {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn ProcessIdToSessionId(dw_process_id: u32, p_session_id: *mut u32) -> i32;
        }
        let mut session_id = 0u32;
        if unsafe { ProcessIdToSessionId(pid, &mut session_id) } != 0 {
            Some(session_id)
        } else {
            None
        }
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        None
    }
}

/// Returns the process creation timestamp as a 64-bit Windows FILETIME (100-ns ticks since 1601-01-01).
/// Used to verify PID identity and prevent PID-reuse TOCTOU across terminate/rollback operations.
pub fn process_create_time(pid: u32) -> Option<u64> {
    if pid <= 4 {
        return None;
    }
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{CloseHandle, FILETIME};
        use windows::Win32::System::Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let ok = unsafe {
            GetProcessTimes(
                handle,
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        }
        .is_ok();
        unsafe {
            let _ = CloseHandle(handle);
        }
        if ok {
            Some(((creation.dwHighDateTime as u64) << 32) | (creation.dwLowDateTime as u64))
        } else {
            None
        }
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        None
    }
}

/// Returns the current process user SID string (e.g. `S-1-5-21-...`).
pub fn current_user_sid_string() -> Option<String> {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use std::mem::size_of;

        use windows::core::PWSTR;
        use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL};
        use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
        use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
        use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

        unsafe {
            let mut token = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
                return None;
            }
            let mut needed = 0u32;
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut needed);
            if needed < size_of::<TOKEN_USER>() as u32 {
                let _ = CloseHandle(token);
                return None;
            }
            let mut buf = vec![0u8; needed as usize];
            let ok = GetTokenInformation(
                token,
                TokenUser,
                Some(buf.as_mut_ptr().cast::<c_void>()),
                needed,
                &mut needed,
            )
            .is_ok();
            let _ = CloseHandle(token);
            if !ok {
                return None;
            }
            let tu = &*(buf.as_ptr().cast::<TOKEN_USER>());
            let mut sid_ptr = PWSTR::null();
            if ConvertSidToStringSidW(tu.User.Sid, &mut sid_ptr).is_err() || sid_ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while *sid_ptr.0.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(sid_ptr.0, len);
            let result = String::from_utf16_lossy(slice);
            let _ = LocalFree(HLOCAL(sid_ptr.0.cast::<c_void>()));
            Some(result)
        }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Launches `exe_path` strictly at Medium Integrity Level (standard user token), even when
/// the current process is elevated as Administrator. Never falls back to spawning an elevated shell.
pub fn launch_process_medium_il(exe_path: &Path, args: Option<&str>) -> AppResult<()> {
    if !crate::core::system_info::is_current_process_elevated() {
        let mut cmd = std::process::Command::new(exe_path);
        if let Some(a) = args.map(str::trim).filter(|s| !s.is_empty()) {
            #[cfg(windows)]
            cmd.raw_arg(a);
            #[cfg(not(windows))]
            cmd.arg(a);
        }
        cmd.spawn()
            .map_err(|e| AppError::System(format!("启动进程失败 ({}): {e}", exe_path.display())))?;
        return Ok(());
    }

    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use std::mem::{size_of, zeroed};

        use windows::core::{PCWSTR, PWSTR};
        use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL, LUID};
        use windows::Win32::Security::Authorization::ConvertStringSidToSidW;
        use windows::Win32::Security::{
            AdjustTokenPrivileges, CreateRestrictedToken, DuplicateTokenEx, GetTokenInformation,
            LookupPrivilegeValueW, SecurityImpersonation, SetTokenInformation, TokenIntegrityLevel,
            TokenLinkedToken, TokenPrimary, LUA_TOKEN, LUID_AND_ATTRIBUTES, PSID,
            SE_PRIVILEGE_ENABLED, SID_AND_ATTRIBUTES, TOKEN_ADJUST_DEFAULT,
            TOKEN_ADJUST_PRIVILEGES, TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY,
            TOKEN_DUPLICATE, TOKEN_LINKED_TOKEN, TOKEN_MANDATORY_LABEL, TOKEN_PRIVILEGES,
            TOKEN_QUERY,
        };
        const SE_GROUP_INTEGRITY_ATTR: u32 = 0x0000_0020;
        use windows::Win32::System::Threading::{
            CreateProcessWithTokenW, GetCurrentProcess, OpenProcess, OpenProcessToken,
            CREATE_DEFAULT_ERROR_MODE, CREATE_PROCESS_LOGON_FLAGS,
            PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW,
        };
        use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};

        struct OwnedHandle(HANDLE);
        impl Drop for OwnedHandle {
            fn drop(&mut self) {
                if !self.0.is_invalid() && !self.0 .0.is_null() {
                    unsafe {
                        let _ = CloseHandle(self.0);
                    }
                }
            }
        }

        let spawn_with_primary_token = |primary: HANDLE| -> Result<(), windows::core::Error> {
            let app_w = to_wide(&exe_path.to_string_lossy());
            let mut cmd_w: Vec<u16> = match args.map(str::trim).filter(|s| !s.is_empty()) {
                Some(a) => to_wide(&format!("\"{}\" {a}", exe_path.display())),
                None => Vec::new(),
            };
            let cmd_ptr = if cmd_w.is_empty() {
                PWSTR::null()
            } else {
                PWSTR(cmd_w.as_mut_ptr())
            };
            let mut si: STARTUPINFOW = unsafe { zeroed() };
            si.cb = size_of::<STARTUPINFOW>() as u32;
            let mut pi: PROCESS_INFORMATION = unsafe { zeroed() };
            unsafe {
                CreateProcessWithTokenW(
                    primary,
                    CREATE_PROCESS_LOGON_FLAGS(0),
                    PCWSTR(app_w.as_ptr()),
                    cmd_ptr,
                    CREATE_DEFAULT_ERROR_MODE,
                    None,
                    PCWSTR::null(),
                    &si,
                    &mut pi,
                )?;
                let _ = CloseHandle(pi.hThread);
                let _ = CloseHandle(pi.hProcess);
            }
            Ok(())
        };

        let mut self_tok = HANDLE::default();
        unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ADJUST_PRIVILEGES,
                &mut self_tok,
            )
        }
        .map_err(|e| AppError::System(format!("无法打开当前进程令牌: {e}")))?;
        let self_tok = OwnedHandle(self_tok);

        // Best-effort enable SeImpersonatePrivilege required by CreateProcessWithTokenW.
        let priv_w = to_wide("SeImpersonatePrivilege");
        let mut luid = LUID::default();
        if unsafe { LookupPrivilegeValueW(PCWSTR::null(), PCWSTR(priv_w.as_ptr()), &mut luid) }
            .is_ok()
        {
            let tp = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: luid,
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            unsafe {
                let _ = AdjustTokenPrivileges(self_tok.0, false, Some(&tp), 0, None, None);
            }
        }

        let dup_access = TOKEN_ASSIGN_PRIMARY
            | TOKEN_DUPLICATE
            | TOKEN_QUERY
            | TOKEN_ADJUST_DEFAULT
            | TOKEN_ADJUST_SESSIONID;

        // Strategy 1: UAC split-token linked Medium-IL user token (works even when explorer.exe is dead).
        let mut linked = TOKEN_LINKED_TOKEN::default();
        let mut ret_len = 0u32;
        if unsafe {
            GetTokenInformation(
                self_tok.0,
                TokenLinkedToken,
                Some((&mut linked as *mut TOKEN_LINKED_TOKEN).cast::<c_void>()),
                size_of::<TOKEN_LINKED_TOKEN>() as u32,
                &mut ret_len,
            )
        }
        .is_ok()
            && !linked.LinkedToken.is_invalid()
            && !linked.LinkedToken.0.is_null()
        {
            let linked_guard = OwnedHandle(linked.LinkedToken);
            let mut primary = HANDLE::default();
            if unsafe {
                DuplicateTokenEx(
                    linked_guard.0,
                    dup_access,
                    None,
                    SecurityImpersonation,
                    TokenPrimary,
                    &mut primary,
                )
            }
            .is_ok()
            {
                let primary_guard = OwnedHandle(primary);
                if spawn_with_primary_token(primary_guard.0).is_ok() {
                    return Ok(());
                }
            }
        }

        // Strategy 2: Duplicate existing Explorer shell token (when shell window is alive).
        let shell_hwnd = unsafe { GetShellWindow() };
        if !shell_hwnd.0.is_null() {
            let mut shell_pid = 0u32;
            unsafe { GetWindowThreadProcessId(shell_hwnd, Some(&mut shell_pid)) };
            if shell_pid > 4 {
                if let Ok(shell_proc) =
                    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, shell_pid) }
                {
                    let shell_proc_guard = OwnedHandle(shell_proc);
                    let mut shell_tok = HANDLE::default();
                    if unsafe {
                        OpenProcessToken(
                            shell_proc_guard.0,
                            TOKEN_DUPLICATE | TOKEN_QUERY,
                            &mut shell_tok,
                        )
                    }
                    .is_ok()
                    {
                        let shell_tok_guard = OwnedHandle(shell_tok);
                        let mut primary = HANDLE::default();
                        if unsafe {
                            DuplicateTokenEx(
                                shell_tok_guard.0,
                                dup_access,
                                None,
                                SecurityImpersonation,
                                TokenPrimary,
                                &mut primary,
                            )
                        }
                        .is_ok()
                        {
                            let primary_guard = OwnedHandle(primary);
                            if spawn_with_primary_token(primary_guard.0).is_ok() {
                                return Ok(());
                            }
                        }
                    }
                }
            }
        }

        // Strategy 3: Create LUA restricted token lowered to Medium IL (S-1-16-8192).
        let mut restricted = HANDLE::default();
        unsafe {
            CreateRestrictedToken(self_tok.0, LUA_TOKEN, None, None, None, &mut restricted)
        }
        .map_err(|e| AppError::System(format!("创建降权令牌失败: {e}")))?;
        let restricted_guard = OwnedHandle(restricted);

        let med_sid_w = to_wide("S-1-16-8192");
        let mut med_sid = PSID::default();
        unsafe { ConvertStringSidToSidW(PCWSTR(med_sid_w.as_ptr()), &mut med_sid) }
            .map_err(|e| AppError::System(format!("构造 Medium IL SID 失败: {e}")))?;

        let label = TOKEN_MANDATORY_LABEL {
            Label: SID_AND_ATTRIBUTES {
                Sid: med_sid,
                Attributes: SE_GROUP_INTEGRITY_ATTR,
            },
        };
        let set_res = unsafe {
            SetTokenInformation(
                restricted_guard.0,
                TokenIntegrityLevel,
                (&label as *const TOKEN_MANDATORY_LABEL).cast::<c_void>(),
                size_of::<TOKEN_MANDATORY_LABEL>() as u32,
            )
        };
        unsafe {
            let _ = LocalFree(HLOCAL(med_sid.0));
        }
        set_res.map_err(|e| AppError::System(format!("设置 Medium IL 失败: {e}")))?;

        spawn_with_primary_token(restricted_guard.0).map_err(|e| {
            AppError::System(format!(
                "无法以标准权限 (Medium IL) 启动 {}: {e}",
                exe_path.display()
            ))
        })
    }
    #[cfg(not(windows))]
    {
        let _ = (exe_path, args);
        Err(AppError::System("仅支持 Windows 平台".into()))
    }
}

/// Launches `explorer.exe` at Medium Integrity Level (never spawning a High-IL Admin Explorer shell).
pub fn launch_explorer_medium_il() -> AppResult<()> {
    let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let explorer = Path::new(&sys_root).join("explorer.exe");
    launch_process_medium_il(&explorer, None)
}

#[derive(Debug, Clone)]
pub struct ProcessBasicInfo {
    pub pid: u32,
    pub name: String,
    pub working_set_bytes: u64,
    pub private_bytes: u64,
    pub exe_path: Option<String>,
}

/// Queries the full image path of a process when accessible.
pub fn query_process_exe_path(pid: u32) -> Option<String> {
    if pid <= 4 {
        return None;
    }
    #[cfg(windows)]
    {
        use windows::core::PWSTR;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION,
        };
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
        let mut buf = vec![0u16; 512];
        let mut len = buf.len() as u32;
        let ok = unsafe {
            QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
        }
        .is_ok();
        unsafe {
            let _ = CloseHandle(handle);
        }
        if ok && len > 0 {
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        } else {
            None
        }
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        None
    }
}

/// Fast pure-Win32 snapshot of running processes with memory counters (ToolHelp32 + K32GetProcessMemoryInfo).
pub fn list_processes_basic(with_paths: bool) -> Vec<ProcessBasicInfo> {
    #[cfg(windows)]
    {
        use std::mem::{size_of, zeroed};
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };
        use windows::Win32::System::ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
        };
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

        let mut out = Vec::new();
        let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return out;
        };
        let mut entry: PROCESSENTRY32W = unsafe { zeroed() };
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        if unsafe { Process32FirstW(snap, &mut entry) }.is_ok() {
            loop {
                let pid = entry.th32ProcessID;
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                let mut ws = 0u64;
                let mut priv_b = 0u64;
                if pid > 0 {
                    if let Ok(h) =
                        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
                    {
                        let mut pmc: PROCESS_MEMORY_COUNTERS_EX = unsafe { zeroed() };
                        pmc.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
                        let ok = unsafe {
                            GetProcessMemoryInfo(
                                h,
                                (&mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
                                pmc.cb,
                            )
                        };
                        if ok.is_ok() {
                            ws = pmc.WorkingSetSize as u64;
                            priv_b = pmc.PrivateUsage as u64;
                        }
                        unsafe {
                            let _ = CloseHandle(h);
                        }
                    }
                }
                let exe_path = if with_paths && pid > 4 {
                    query_process_exe_path(pid)
                } else {
                    None
                };
                out.push(ProcessBasicInfo {
                    pid,
                    name,
                    working_set_bytes: ws,
                    private_bytes: priv_b,
                    exe_path,
                });
                if unsafe { Process32NextW(snap, &mut entry) }.is_err() {
                    break;
                }
            }
        }
        unsafe {
            let _ = CloseHandle(snap);
        }
        out
    }
    #[cfg(not(windows))]
    {
        let _ = with_paths;
        Vec::new()
    }
}

/// Opens the native Win11 Fluent `IFileOpenDialog` to select a file or folder.
pub fn pick_path_dialog(
    pick_folder: bool,
    title: &str,
    filter_label: Option<&str>,
    filter_spec: Option<&str>,
) -> AppResult<Option<String>> {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::ERROR_CANCELLED;
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        };
        use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
        use windows::Win32::UI::Shell::{
            FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
            FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
        };

        let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        let should_uninit = com_hr.is_ok();

        let res = (|| -> AppResult<Option<String>> {
            let dialog: IFileOpenDialog =
                unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }
                    .map_err(|e| AppError::System(format!("无法打开系统选择框: {e}")))?;

            let mut opts = unsafe { dialog.GetOptions() }
                .map_err(|e| AppError::System(format!("读取选择框选项失败: {e}")))?;
            opts |= FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR;
            if pick_folder {
                opts |= FOS_PICKFOLDERS;
            }
            unsafe { dialog.SetOptions(opts) }
                .map_err(|e| AppError::System(format!("配置选择框选项失败: {e}")))?;

            let title_w = to_wide(title);
            let _ = unsafe { dialog.SetTitle(PCWSTR(title_w.as_ptr())) };

            if !pick_folder {
                if let (Some(lbl), Some(spec)) = (filter_label, filter_spec) {
                    let lbl_w = to_wide(lbl);
                    let spec_w = to_wide(spec);
                    let all_lbl = to_wide("所有文件 (*.*)");
                    let all_spec = to_wide("*.*");
                    let specs = [
                        COMDLG_FILTERSPEC {
                            pszName: PCWSTR(lbl_w.as_ptr()),
                            pszSpec: PCWSTR(spec_w.as_ptr()),
                        },
                        COMDLG_FILTERSPEC {
                            pszName: PCWSTR(all_lbl.as_ptr()),
                            pszSpec: PCWSTR(all_spec.as_ptr()),
                        },
                    ];
                    let _ = unsafe { dialog.SetFileTypes(&specs) };
                }
            }

            match unsafe { dialog.Show(None) } {
                Ok(()) => {}
                Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
                Err(e) => return Err(AppError::System(format!("选择框返回异常: {e}"))),
            }

            let item = unsafe { dialog.GetResult() }
                .map_err(|e| AppError::System(format!("读取选择结果失败: {e}")))?;
            let pwstr = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }
                .map_err(|e| AppError::System(format!("解析文件路径失败: {e}")))?;
            let path = unsafe { pwstr.to_string() }.unwrap_or_default();
            unsafe { CoTaskMemFree(Some(pwstr.0.cast())) };
            if path.is_empty() {
                Ok(None)
            } else {
                Ok(Some(path))
            }
        })();

        if should_uninit {
            unsafe { CoUninitialize() };
        }
        res
    }
    #[cfg(not(windows))]
    {
        let _ = (pick_folder, title, filter_label, filter_spec);
        Ok(None)
    }
}

/// Creates a `.lnk` desktop shortcut targeting the current `pc-control.exe` via COM `IShellLinkW`.
pub fn create_desktop_shortcut(
    shortcut_name: &str,
    arguments: &str,
    description: &str,
) -> AppResult<String> {
    let safe_name = validate_safe_name(shortcut_name, 64)?;
    #[cfg(windows)]
    {
        use windows::core::{Interface, PCWSTR};
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
        };
        use windows::Win32::UI::Shell::{
            FOLDERID_Desktop, IShellLinkW, SHGetKnownFolderPath, ShellLink, KNOWN_FOLDER_FLAG,
        };

        let exe = std::env::current_exe()
            .map_err(|e| AppError::System(format!("无法获取当前程序路径: {e}")))?;
        let exe_str = exe.to_string_lossy().into_owned();
        let work_dir = exe
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();

        let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let should_uninit = com_hr.is_ok();

        let res = (|| -> AppResult<String> {
            let desktop_pwstr =
                unsafe { SHGetKnownFolderPath(&FOLDERID_Desktop, KNOWN_FOLDER_FLAG(0), None) }
                    .map_err(|e| AppError::System(format!("无法定位桌面目录: {e}")))?;
            let desktop_dir = unsafe { desktop_pwstr.to_string() }.unwrap_or_default();
            unsafe { CoTaskMemFree(Some(desktop_pwstr.0.cast())) };
            if desktop_dir.is_empty() {
                return Err(AppError::System("无法定位桌面目录".into()));
            }
            let lnk_path = Path::new(&desktop_dir).join(format!("{safe_name}.lnk"));
            let lnk_str = lnk_path.to_string_lossy().into_owned();

            let link: IShellLinkW =
                unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
                    .map_err(|e| AppError::System(format!("初始化 ShellLink 失败: {e}")))?;

            let exe_w = to_wide(&exe_str);
            let args_w = to_wide(arguments);
            let desc_w = to_wide(description);
            let dir_w = to_wide(&work_dir);
            let lnk_w = to_wide(&lnk_str);

            unsafe {
                link.SetPath(PCWSTR(exe_w.as_ptr()))
                    .map_err(|e| AppError::System(format!("设置快捷方式路径失败: {e}")))?;
                link.SetArguments(PCWSTR(args_w.as_ptr()))
                    .map_err(|e| AppError::System(format!("设置快捷方式参数失败: {e}")))?;
                link.SetDescription(PCWSTR(desc_w.as_ptr()))
                    .map_err(|e| AppError::System(format!("设置快捷方式说明失败: {e}")))?;
                if !work_dir.is_empty() {
                    let _ = link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr()));
                }
                let _ = link.SetIconLocation(PCWSTR(exe_w.as_ptr()), 0);
                let persist: IPersistFile = link
                    .cast()
                    .map_err(|e| AppError::System(format!("获取 IPersistFile 失败: {e}")))?;
                persist
                    .Save(PCWSTR(lnk_w.as_ptr()), true)
                    .map_err(|e| AppError::System(format!("保存桌面快捷方式失败: {e}")))?;
            }
            Ok(lnk_str)
        })();

        if should_uninit {
            unsafe { CoUninitialize() };
        }
        res
    }
    #[cfg(not(windows))]
    {
        let _ = (safe_name, arguments, description);
        Err(AppError::System("仅支持 Windows".into()))
    }
}

/// Launches a user-registered local executable via `ShellExecuteW` (`open` or `runas`).
pub fn launch_external_exe(
    exe_path: &str,
    args: &str,
    working_dir: Option<&str>,
    run_as_admin: bool,
) -> AppResult<()> {
    let expanded = expand_env_vars(exe_path.trim());
    let path = Path::new(&expanded);
    if !path.is_file() {
        return Err(AppError::InvalidInput(format!(
            "目标程序不存在: {expanded}"
        )));
    }
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let verb_w = to_wide(if run_as_admin { "runas" } else { "open" });
        let file_w = to_wide(&expanded);
        let args_w = to_wide(args.trim());
        let default_dir = path
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let dir_str = working_dir
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(expand_env_vars)
            .unwrap_or(default_dir);
        let dir_w = to_wide(&dir_str);

        let ret = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(verb_w.as_ptr()),
                PCWSTR(file_w.as_ptr()),
                if args.trim().is_empty() {
                    PCWSTR::null()
                } else {
                    PCWSTR(args_w.as_ptr())
                },
                if dir_str.is_empty() {
                    PCWSTR::null()
                } else {
                    PCWSTR(dir_w.as_ptr())
                },
                SW_SHOWNORMAL,
            )
        };
        let code = ret.0 as isize;
        if code <= 32 {
            return Err(AppError::System(format!(
                "启动程序失败（ShellExecute 返回码 {code}，若需管理员可能已取消 UAC）"
            )));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (args, working_dir, run_as_admin);
        Err(AppError::System("仅支持 Windows".into()))
    }
}

/// Runs a read-only or controlled PowerShell snippet with an explicit timeout, UTF-8 stdout,
/// UTF-8/OEM stderr decoding, `Stdio::null()`, and zero console window.
pub fn run_powershell_utf8_timeout(script: &str, timeout: Duration) -> AppResult<CmdOutput> {
    let wrapped = format!(
        "$OutputEncoding = [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); \
         $ErrorActionPreference = 'Stop'; {script}"
    );
    let ps_exe = resolve_powershell_exe();
    let mut cmd = std::process::Command::new(&ps_exe);
    cmd.args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        &wrapped,
    ]);
    let (code, stdout, stderr) = run_command_bounded(cmd, "PowerShell", Some(timeout))?;
    Ok(CmdOutput {
        code,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: decode_oem(&stderr),
    })
}

/// Runs a read-only or controlled PowerShell snippet with UTF-8 stdout, UTF-8/OEM stderr decoding,
/// bounded default timeout (120s), and zero console window.
pub fn run_powershell_utf8(script: &str) -> AppResult<CmdOutput> {
    run_powershell_utf8_timeout(script, DEFAULT_POWERSHELL_TIMEOUT)
}

/// Encodes raw bytes into standard RFC 4648 Base64 (no external dependency required).
pub fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Returns a PowerShell expression that safely reconstructs `s` from UTF-8 Base64 at runtime,
/// eliminating all quoting / Unicode smart-quote command-injection vectors for untrusted strings.
pub fn ps_utf8_expr(s: &str) -> String {
    format!(
        "[System.Text.Encoding]::UTF8.GetString([System.Convert]::FromBase64String('{}'))",
        encode_base64(s.as_bytes())
    )
}

/// Wraps a sanitized string in a PowerShell single-quoted literal, doubling ALL 5 PowerShell 5.1
/// single-quote delimiters (`'`, `\u{2018}`, `\u{2019}`, `\u{201A}`, `\u{201B}`) and rejecting control chars.
pub fn ps_quote(input: &str) -> AppResult<String> {
    if input.chars().any(|c| c == '\0' || (c.is_control() && c != '\t')) {
        return Err(AppError::InvalidInput("参数包含非法控制字符".into()));
    }
    let mut out = String::with_capacity(input.len() + 2);
    out.push('\'');
    for c in input.chars() {
        match c {
            '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => {
                out.push(c);
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out.push('\'');
    Ok(out)
}

/// Broadcasts `WM_SETTINGCHANGE` so Explorer & new processes pick up PATH / theme updates.
pub fn broadcast_setting_change(area: &str) {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
        };
        let wide = to_wide(area);
        let mut _result = 0usize;
        unsafe {
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(wide.as_ptr() as isize),
                SMTO_ABORTIFHUNG,
                1500,
                Some(&mut _result),
            );
        }
    }
    #[cfg(not(windows))]
    {
        let _ = area;
    }
}

/// Notifies Windows Explorer that shell file associations, `ShellNew` templates,
/// or context menu verbs changed so menus refresh immediately.
pub fn notify_shell_assoc_changed() {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }
    }
}

/// Converts a Windows path into UTF-16 code units (without trailing NUL), using `\\?\` when long.
#[cfg(windows)]
pub(crate) fn path_to_wide_no_nul(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let raw: Vec<u16> = path.as_os_str().encode_wide().collect();
    if raw.len() <= 235
        || (raw.len() >= 4
            && raw[0] == b'\\' as u16
            && raw[1] == b'\\' as u16
            && (raw[2] == b'?' as u16 || raw[2] == b'.' as u16)
            && raw[3] == b'\\' as u16)
    {
        return raw;
    }
    if raw.len() >= 2 && raw[0] == b'\\' as u16 && raw[1] == b'\\' as u16 {
        // UNC path: \\server\share -> \\?\UNC\server\share
        let mut out = Vec::with_capacity(raw.len() + 6);
        for &c in &[b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16, b'U' as u16, b'N' as u16, b'C' as u16] {
            out.push(c);
        }
        out.extend_from_slice(&raw[1..]);
        out
    } else {
        let mut out = Vec::with_capacity(raw.len() + 4);
        out.extend_from_slice(&[b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16]);
        out.extend_from_slice(&raw);
        out
    }
}

/// Enumerates immediate entries of a Windows directory using `FindFirstFileExW` with
/// `FindExInfoBasic` (skips 8.3 short names) and `FIND_FIRST_EX_LARGE_FETCH` (64 KB batch buffer),
/// avoiding extra `symlink_metadata` / `CreateFileW` syscalls per file.
/// Callback receives `(name_utf16, file_attributes, file_size_bytes)` and returns `false` to stop early.
#[cfg(windows)]
pub(crate) fn walk_dir_entries_fast<F>(dir_wide: &[u16], query_buf: &mut Vec<u16>, mut on_entry: F)
where
    F: FnMut(&[u16], u32, u64) -> bool,
{
    use std::ffi::c_void;
    use std::mem::MaybeUninit;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows::Win32::Storage::FileSystem::{
        FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
        FIND_FIRST_EX_LARGE_FETCH, WIN32_FIND_DATAW,
    };

    struct FindGuard(HANDLE);
    impl Drop for FindGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = FindClose(self.0);
            }
        }
    }

    if dir_wide.is_empty() {
        return;
    }
    query_buf.clear();
    query_buf.reserve(dir_wide.len() + 3);
    query_buf.extend_from_slice(dir_wide);
    if *dir_wide.last().unwrap_or(&0) != b'\\' as u16 {
        query_buf.push(b'\\' as u16);
    }
    query_buf.push(b'*' as u16);
    query_buf.push(0);

    let mut data = MaybeUninit::<WIN32_FIND_DATAW>::uninit();
    let handle = match unsafe {
        FindFirstFileExW(
            PCWSTR(query_buf.as_ptr()),
            FindExInfoBasic,
            data.as_mut_ptr() as *mut c_void,
            FindExSearchNameMatch,
            None,
            FIND_FIRST_EX_LARGE_FETCH,
        )
    } {
        Ok(h) if !h.is_invalid() && h != INVALID_HANDLE_VALUE => h,
        _ => return,
    };
    let _guard = FindGuard(handle);
    let data = unsafe { data.assume_init_mut() };

    loop {
        let name_arr = &data.cFileName;
        let is_dot = name_arr[0] == b'.' as u16
            && (name_arr[1] == 0 || (name_arr[1] == b'.' as u16 && name_arr[2] == 0));
        if !is_dot {
            let name_len = name_arr
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(name_arr.len());
            let size = ((data.nFileSizeHigh as u64) << 32) | (data.nFileSizeLow as u64);
            if !on_entry(&name_arr[..name_len], data.dwFileAttributes, size) {
                break;
            }
        }
        if unsafe { FindNextFileW(handle, data) }.is_err() {
            break;
        }
    }
}

/// Sums regular file sizes under `root` without following symlinks/reparse points,
/// supporting optional cooperative cancellation via `AtomicBool`.
pub fn dir_size_limited_cancelable(
    root: &Path,
    max_depth: usize,
    max_entries: usize,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> (u64, u64) {
    use std::sync::atomic::Ordering;

    #[cfg(windows)]
    {
        const ATTR_DIR: u32 = 0x0010;
        const ATTR_REPARSE: u32 = 0x0400;

        let mut total_bytes = 0u64;
        let mut file_count = 0u64;
        let mut visited = 0usize;
        let mut stack = vec![(path_to_wide_no_nul(root), 0usize)];
        let mut query_buf = Vec::<u16>::with_capacity(320);

        while let Some((dir, depth)) = stack.pop() {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                return (total_bytes, file_count);
            }
            let mut stopped = false;
            let has_slash = dir.last().copied() == Some(b'\\' as u16);
            walk_dir_entries_fast(&dir, &mut query_buf, |name, attrs, size| {
                visited += 1;
                if visited > max_entries
                    || ((visited & 255) == 0 && cancel.is_some_and(|c| c.load(Ordering::Relaxed)))
                {
                    stopped = true;
                    return false;
                }
                if (attrs & ATTR_REPARSE) != 0 {
                    return true;
                }
                if (attrs & ATTR_DIR) != 0 {
                    if depth < max_depth {
                        let mut child = Vec::with_capacity(dir.len() + name.len() + 2);
                        child.extend_from_slice(&dir);
                        if !has_slash {
                            child.push(b'\\' as u16);
                        }
                        child.extend_from_slice(name);
                        stack.push((child, depth + 1));
                    }
                } else {
                    total_bytes = total_bytes.saturating_add(size);
                    file_count = file_count.saturating_add(1);
                }
                true
            });
            if stopped {
                return (total_bytes, file_count);
            }
        }
        (total_bytes, file_count)
    }

    #[cfg(not(windows))]
    {
        let mut total_bytes = 0u64;
        let mut file_count = 0u64;
        let mut visited = 0usize;
        let mut stack = vec![(root.to_path_buf(), 0usize)];
        while let Some((dir, depth)) = stack.pop() {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                return (total_bytes, file_count);
            }
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in rd.flatten() {
                visited += 1;
                if visited > max_entries {
                    return (total_bytes, file_count);
                }
                let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                    continue;
                };
                if meta.file_type().is_symlink() {
                    continue;
                }
                if meta.is_dir() {
                    if depth < max_depth {
                        stack.push((entry.path(), depth + 1));
                    }
                } else {
                    total_bytes = total_bytes.saturating_add(meta.len());
                    file_count = file_count.saturating_add(1);
                }
            }
        }
        (total_bytes, file_count)
    }
}

/// Sums regular file sizes under `root` without following symlinks/reparse points.
pub fn dir_size_limited(root: &Path, max_depth: usize, max_entries: usize) -> (u64, u64) {
    dir_size_limited_cancelable(root, max_depth, max_entries, None)
}

/// Escapes special characters for safe embedding inside Task Scheduler XML text nodes.
pub fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() && c != '\n' && c != '\r' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

/// Encodes a string as UTF-16LE with BOM (preferred by Windows `schtasks /Create /XML`).
pub fn encode_utf16_le_bom(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + s.len() * 2);
    out.extend_from_slice(&[0xFF, 0xFE]);
    for u in s.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

/// Minimal safe hex encoder/decoder for storing arbitrary binary snapshots in JSON.
pub fn bytes_to_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

pub fn hex_to_bytes(hex: &str) -> AppResult<Vec<u8>> {
    let clean = hex.trim();
    if clean.len() % 2 != 0 {
        return Err(AppError::InvalidInput("十六进制字节串长度非法".into()));
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    let bytes = clean.as_bytes();
    for i in (0..bytes.len()).step_by(2) {
        let pair = std::str::from_utf8(&bytes[i..i + 2])
            .map_err(|_| AppError::InvalidInput("十六进制包含非法字符".into()))?;
        let val = u8::from_str_radix(pair, 16)
            .map_err(|_| AppError::InvalidInput(format!("非法十六进制字节: {pair}")))?;
        out.push(val);
    }
    Ok(out)
}

/// Expands `%VAR%` Windows environment variables in a path/command string.
pub fn expand_env_vars(input: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('%') {
        result.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('%') {
            let var_name = &after[..end];
            if !var_name.is_empty() {
                if let Ok(val) = std::env::var(var_name) {
                    result.push_str(&val);
                    rest = &after[end + 1..];
                    continue;
                }
            }
            result.push('%');
            result.push_str(var_name);
            result.push('%');
            rest = &after[end + 1..];
        } else {
            result.push('%');
            result.push_str(after);
            rest = "";
        }
    }
    result.push_str(rest);
    result
}

/// Extracts the target executable path from a Windows startup command line and checks existence.
pub fn extract_target_path(command: &str) -> (Option<String>, bool) {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return (None, false);
    }
    let candidate = if let Some(after_quote) = trimmed.strip_prefix('"') {
        after_quote
            .find('"')
            .map(|end| after_quote[..end].trim().to_string())
            .unwrap_or_else(|| after_quote.trim().to_string())
    } else {
        // Handle unquoted paths that may contain spaces before `.exe` / `.bat` / `.cmd` / `.msc` / `.lnk`.
        // Use ASCII lowercasing so UTF-8 byte indices stay identical to `trimmed` (avoids panic on `İ`/`K`).
        let lower = trimmed.to_ascii_lowercase();
        let mut found = None;
        for ext in [".exe", ".bat", ".cmd", ".vbs", ".ps1", ".msc", ".lnk", ".com"] {
            if let Some(pos) = lower.find(ext) {
                let end = pos + ext.len();
                let next_ok = trimmed
                    .as_bytes()
                    .get(end)
                    .map(|b| b.is_ascii_whitespace())
                    .unwrap_or(true);
                if next_ok {
                    found = Some(trimmed[..end].trim().to_string());
                    break;
                }
            }
        }
        found.unwrap_or_else(|| {
            trimmed
                .split_whitespace()
                .next()
                .unwrap_or(trimmed)
                .to_string()
        })
    };

    let expanded = expand_env_vars(&candidate);
    let path = Path::new(&expanded);
    if path.exists() {
        return (Some(expanded), true);
    }

    // Bare system binary like `cmd.exe` / `rundll32.exe` — check System32 and Windows dir.
    if !expanded.contains('\\') && !expanded.contains('/') {
        if let Ok(windir) = std::env::var("SystemRoot") {
            let sys32 = Path::new(&windir).join("System32").join(&expanded);
            if sys32.exists() {
                return (Some(sys32.to_string_lossy().into_owned()), true);
            }
            let root = Path::new(&windir).join(&expanded);
            if root.exists() {
                return (Some(root.to_string_lossy().into_owned()), true);
            }
        }
    }

    (Some(expanded), false)
}

/// Validates a registry Run value name, shortcut name, or managed task name against path/shell/DOS abuse.
pub fn validate_safe_name(name: &str, max_len: usize) -> AppResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().count() > max_len {
        return Err(AppError::InvalidInput(format!(
            "名称不能为空且长度不能超过 {max_len} 个字符"
        )));
    }
    if name.ends_with(' ') || name.ends_with('.') || trimmed.ends_with('.') {
        return Err(AppError::InvalidInput("名称不能以空格或句点结尾".into()));
    }
    if trimmed == "." || trimmed == ".." {
        return Err(AppError::InvalidInput("名称不能为 . 或 ..".into()));
    }
    if trimmed.chars().any(|c| {
        c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    }) {
        return Err(AppError::InvalidInput(
            "名称不能包含 \\ / : * ? \" < > | 或控制字符".into(),
        ));
    }
    let stem = trimmed.split('.').next().unwrap_or(trimmed).to_ascii_uppercase();
    let is_dos_reserved = matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if is_dos_reserved {
        return Err(AppError::InvalidInput(format!(
            "名称不能使用 Windows 系统保留设备名 ({stem})"
        )));
    }
    Ok(trimmed.to_string())
}

/// Reads the size of a locked system file (like `C:\hiberfil.sys`) via `FindFirstFileW`.
pub fn locked_file_size(path: &str) -> Option<u64> {
    #[cfg(windows)]
    {
        use std::mem::zeroed;
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{FindClose, FindFirstFileW, WIN32_FIND_DATAW};

        let w = to_wide(path);
        let mut data: WIN32_FIND_DATAW = unsafe { zeroed() };
        let handle = unsafe { FindFirstFileW(PCWSTR(w.as_ptr()), &mut data) }.ok()?;
        unsafe {
            let _ = FindClose(handle);
        }
        let size = ((data.nFileSizeHigh as u64) << 32) | (data.nFileSizeLow as u64);
        Some(size)
    }
    #[cfg(not(windows))]
    {
        std::fs::metadata(path).ok().map(|m| m.len())
    }
}

/// Checks whether any process matching the given image names (case-insensitive) is currently running.
pub fn find_running_guard_processes(targets: &[String]) -> Vec<String> {
    let normalized: Vec<String> = targets
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if normalized.is_empty() {
        return Vec::new();
    }

    #[cfg(windows)]
    {
        use std::mem::{size_of, zeroed};
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };

        let mut matched = Vec::new();
        let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return matched;
        };
        let mut entry: PROCESSENTRY32W = unsafe { zeroed() };
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        if unsafe { Process32FirstW(snap, &mut entry) }.is_ok() {
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let exe = String::from_utf16_lossy(&entry.szExeFile[..end]);
                let exe_lower = exe.to_lowercase();
                let exe_stem = exe_lower.strip_suffix(".exe").unwrap_or(&exe_lower);
                if normalized.iter().any(|t| {
                    let t_stem = t.strip_suffix(".exe").unwrap_or(t);
                    t == &exe_lower || t_stem == exe_stem
                }) && !matched.iter().any(|m: &String| m.eq_ignore_ascii_case(&exe))
                {
                    matched.push(exe);
                }
                if unsafe { Process32NextW(snap, &mut entry) }.is_err() {
                    break;
                }
            }
        }
        unsafe {
            let _ = CloseHandle(snap);
        }
        matched
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Basic metadata extracted from a Windows PE executable's version resource.
#[derive(Debug, Clone, Default)]
pub struct ExeVersionInfo {
    pub product_name: Option<String>,
    pub file_description: Option<String>,
    pub company_name: Option<String>,
}

/// Reads `ProductName`, `FileDescription`, and `CompanyName` from a local `.exe` via Win32 Version API.
pub fn read_exe_version_info(path: &str) -> ExeVersionInfo {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{
            GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
        };

        let p = Path::new(path);
        if !p.is_file() {
            return ExeVersionInfo::default();
        }
        let lower = path.to_lowercase();
        if !lower.ends_with(".exe") && !lower.ends_with(".dll") {
            return ExeVersionInfo::default();
        }

        let wide_path = to_wide(path);
        let mut handle = 0u32;
        let size = unsafe { GetFileVersionInfoSizeW(PCWSTR(wide_path.as_ptr()), Some(&mut handle)) };
        if size == 0 || size > 4 * 1024 * 1024 {
            return ExeVersionInfo::default();
        }
        let mut buf = vec![0u8; size as usize];
        let ok = unsafe {
            GetFileVersionInfoW(
                PCWSTR(wide_path.as_ptr()),
                handle,
                size,
                buf.as_mut_ptr().cast::<c_void>(),
            )
        };
        if ok.is_err() {
            return ExeVersionInfo::default();
        }

        // Collect (lang, codepage) pairs with zh-CN / en-US fallbacks.
        let mut pairs: Vec<(u16, u16)> = Vec::new();
        let trans_q = to_wide(r"\VarFileInfo\Translation");
        let mut lp_trans: *mut c_void = std::ptr::null_mut();
        let mut cb_trans = 0u32;
        if unsafe {
            VerQueryValueW(
                buf.as_ptr().cast::<c_void>(),
                PCWSTR(trans_q.as_ptr()),
                &mut lp_trans,
                &mut cb_trans,
            )
        }
        .as_bool()
            && !lp_trans.is_null()
            && cb_trans >= 4
        {
            let count = (cb_trans as usize) / 4;
            let raw = unsafe { std::slice::from_raw_parts(lp_trans.cast::<u16>(), count * 2) };
            for i in 0..count {
                let pair = (raw[i * 2], raw[i * 2 + 1]);
                if !pairs.contains(&pair) {
                    pairs.push(pair);
                }
            }
        }
        // Prefer Chinese (0804) first if present.
        pairs.sort_by_key(|&(lang, _)| if lang == 0x0804 { 0 } else if lang == 0x0409 { 1 } else { 2 });
        for fallback in [(0x0804u16, 0x04B0u16), (0x0409, 0x04B0), (0x0409, 0x04E4)] {
            if !pairs.contains(&fallback) {
                pairs.push(fallback);
            }
        }

        let query_str = |field: &str| -> Option<String> {
            for &(lang, cp) in &pairs {
                let sub = to_wide(&format!(r"\StringFileInfo\{lang:04x}{cp:04x}\{field}"));
                let mut lp_val: *mut c_void = std::ptr::null_mut();
                let mut len = 0u32;
                let found = unsafe {
                    VerQueryValueW(
                        buf.as_ptr().cast::<c_void>(),
                        PCWSTR(sub.as_ptr()),
                        &mut lp_val,
                        &mut len,
                    )
                }
                .as_bool();
                if found && !lp_val.is_null() && len > 0 {
                    let slice = unsafe { std::slice::from_raw_parts(lp_val.cast::<u16>(), len as usize) };
                    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                    let s = String::from_utf16_lossy(&slice[..end]).trim().to_string();
                    if !s.is_empty() && !s.eq_ignore_ascii_case("TODO") {
                        return Some(s);
                    }
                }
            }
            None
        };

        ExeVersionInfo {
            product_name: query_str("ProductName"),
            file_description: query_str("FileDescription"),
            company_name: query_str("CompanyName"),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        ExeVersionInfo::default()
    }
}

/// Reveals a local file or folder in Windows Explorer via `SHOpenFolderAndSelectItems`
/// (handles spaces/commas safely and delegates to the existing Medium-IL Explorer shell).
pub fn reveal_in_explorer(path: &str) -> AppResult<()> {
    let expanded = expand_env_vars(path.trim());
    let p = Path::new(&expanded);
    if !p.exists() {
        return Err(AppError::NotFound(format!("文件不存在: {expanded}")));
    }
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        };
        use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};

        let com_hr =
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        let should_uninit = com_hr.is_ok();
        let wide = to_wide(&p.to_string_lossy());
        let pidl = unsafe { ILCreateFromPathW(PCWSTR(wide.as_ptr())) };
        let res = if !pidl.is_null() {
            let hr = unsafe { SHOpenFolderAndSelectItems(pidl, None, 0) };
            unsafe { ILFree(Some(pidl)) };
            hr.map_err(|e| AppError::System(format!("无法在资源管理器中定位文件: {e}")))
        } else {
            Err(AppError::System("无法解析目标路径的 Shell 项目标识".into()))
        };
        if should_uninit {
            unsafe { CoUninitialize() };
        }
        res
    }
    #[cfg(not(windows))]
    {
        Err(AppError::System("仅支持 Windows 平台".into()))
    }
}

#[cfg(windows)]
pub mod reg {
    use std::mem::size_of;

    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS,
        ERROR_SUCCESS,
    };
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteKeyExW, RegDeleteTreeW, RegDeleteValueW,
        RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW, RegRenameKey,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, HKEY_USERS, KEY_READ,
        KEY_SET_VALUE, KEY_WOW64_32KEY, KEY_WOW64_64KEY, KEY_WRITE, REG_BINARY,
        REG_CREATED_NEW_KEY, REG_CREATE_KEY_DISPOSITION, REG_DWORD, REG_EXPAND_SZ, REG_MULTI_SZ,
        REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE,
    };

    use super::to_wide;
    use crate::core::error::{AppError, AppResult};
    use crate::core::types::RegHive;

    pub struct KeyGuard(pub HKEY);
    impl Drop for KeyGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    pub fn hive_to_hkey(hive: RegHive) -> HKEY {
        match hive {
            RegHive::Hkcu => HKEY_CURRENT_USER,
            RegHive::Hklm => HKEY_LOCAL_MACHINE,
            RegHive::Hku => HKEY_USERS,
        }
    }

    pub fn view_flag(wow64_32: bool) -> REG_SAM_FLAGS {
        if wow64_32 {
            KEY_WOW64_32KEY
        } else {
            KEY_WOW64_64KEY
        }
    }

    fn reject_nul(s: &str, label: &str) -> AppResult<()> {
        if s.contains('\0') {
            return Err(AppError::InvalidInput(format!(
                "{label} 不允许包含 NUL (\\0) 字符"
            )));
        }
        Ok(())
    }

    fn map_access_denied(target_desc: &str) -> AppError {
        if crate::core::system_info::is_current_process_elevated() {
            AppError::System(format!(
                "系统安全策略或驱动 (如 UCPD / TrustedInstaller) 拒绝修改此项 ({target_desc})，即使在管理员权限下也无法写入"
            ))
        } else {
            AppError::ElevationRequired(format!("{target_desc} 需要管理员权限"))
        }
    }

    /// Validates a `delete_tree` subkey to guarantee it can NEVER delete a root hive or top-level OS tree.
    /// Returns `(parent_subkey, leaf_name)` on success.
    pub fn validate_delete_tree_subkey<'a>(
        hive: RegHive,
        subkey: &'a str,
    ) -> AppResult<(&'a str, &'a str)> {
        reject_nul(subkey, "注册表键路径")?;
        if subkey.trim().is_empty() {
            return Err(AppError::InvalidInput("注册表键路径不能为空".into()));
        }
        if subkey.starts_with('\\')
            || subkey.ends_with('\\')
            || subkey.starts_with('/')
            || subkey.ends_with('/')
            || subkey.contains('/')
        {
            return Err(AppError::InvalidInput(
                "注册表键路径不能以反斜杠开头/结尾或包含正斜杠".into(),
            ));
        }
        if subkey.contains(r"\\") {
            return Err(AppError::InvalidInput(
                "注册表键路径包含空段 (\\\\)".into(),
            ));
        }
        let segments: Vec<&str> = subkey.split('\\').collect();
        let min_segments = if hive == RegHive::Hku { 3 } else { 2 };
        if segments.len() < min_segments || segments.iter().any(|s| s.trim().is_empty()) {
            return Err(AppError::InvalidInput(format!(
                "拒绝删除过浅的注册表根路径: {subkey}"
            )));
        }
        let norm_lower = if hive == RegHive::Hku {
            segments[1..].join("\\").to_ascii_lowercase()
        } else {
            subkey.to_ascii_lowercase()
        };
        let is_protected_root = matches!(
            norm_lower.as_str(),
            "software\\microsoft"
                | "software\\classes"
                | "software\\policies"
                | "software\\wow6432node"
                | "system\\currentcontrolset"
                | "system\\controlset001"
                | "system\\controlset002"
        );
        if is_protected_root {
            return Err(AppError::InvalidInput(format!(
                "拒绝删除受保护的系统级注册表根路径: {subkey}"
            )));
        }
        let (parent, leaf) = subkey
            .rsplit_once('\\')
            .ok_or_else(|| AppError::InvalidInput(format!("注册表键路径缺少父路径: {subkey}")))?;
        Ok((parent, leaf))
    }

    /// Validates `rename_subkey` arguments so an empty `old_name` can never rename `parent_subkey` itself.
    pub fn validate_rename_subkey_args(
        parent_subkey: &str,
        old_name: &str,
        new_name: &str,
    ) -> AppResult<()> {
        reject_nul(parent_subkey, "父注册表键")?;
        reject_nul(old_name, "原注册表子键名")?;
        reject_nul(new_name, "新注册表子键名")?;
        if parent_subkey.trim().is_empty()
            || parent_subkey.starts_with('\\')
            || parent_subkey.ends_with('\\')
            || parent_subkey.contains(r"\\")
        {
            return Err(AppError::InvalidInput(format!(
                "非法父注册表键路径: {parent_subkey}"
            )));
        }
        if old_name.trim().is_empty() || new_name.trim().is_empty() {
            return Err(AppError::InvalidInput("子键名称不能为空".into()));
        }
        if old_name.contains('\\')
            || old_name.contains('/')
            || new_name.contains('\\')
            || new_name.contains('/')
        {
            return Err(AppError::InvalidInput("子键名称不能包含路径分隔符".into()));
        }
        if old_name.eq_ignore_ascii_case(new_name) {
            return Err(AppError::InvalidInput("新旧子键名称不能相同".into()));
        }
        Ok(())
    }

    fn validate_hkuser_sid_subkey(sid: &str, subkey: &str) -> AppResult<String> {
        reject_nul(sid, "用户 SID")?;
        reject_nul(subkey, "注册表键路径")?;
        let valid_sid = sid.starts_with("S-1-")
            && sid.len() >= 7
            && sid.len() <= 128
            && sid[4..]
                .split('-')
                .all(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()));
        if !valid_sid {
            return Err(AppError::InvalidInput(format!("非法用户 SID: {sid}")));
        }
        let clean_sub = subkey.trim();
        if clean_sub.is_empty() || clean_sub.starts_with('\\') || clean_sub.ends_with('\\') {
            return Err(AppError::InvalidInput(format!("非法用户注册表子路径: {subkey}")));
        }
        Ok(format!("{sid}\\{clean_sub}"))
    }

    pub fn open_read_checked(
        hive: RegHive,
        subkey: &str,
        wow64_32: bool,
    ) -> AppResult<Option<KeyGuard>> {
        reject_nul(subkey, "注册表键路径")?;
        let sub = to_wide(subkey);
        let mut hkey = HKEY::default();
        let err = unsafe {
            RegOpenKeyExW(
                hive_to_hkey(hive),
                PCWSTR(sub.as_ptr()),
                0,
                KEY_READ | view_flag(wow64_32),
                &mut hkey,
            )
        };
        if err == ERROR_SUCCESS {
            Ok(Some(KeyGuard(hkey)))
        } else if err == ERROR_FILE_NOT_FOUND {
            Ok(None)
        } else if err == ERROR_ACCESS_DENIED {
            Err(map_access_denied(&format!("读取注册表 {subkey}")))
        } else {
            Err(AppError::System(format!("读取注册表 {subkey} 失败: {err:?}")))
        }
    }

    pub fn open_read(hive: RegHive, subkey: &str, wow64_32: bool) -> Option<KeyGuard> {
        open_read_checked(hive, subkey, wow64_32).ok().flatten()
    }

    fn open_or_create_write(
        hive: RegHive,
        subkey: &str,
        wow64_32: bool,
    ) -> AppResult<(KeyGuard, bool)> {
        reject_nul(subkey, "注册表键路径")?;
        let sub = to_wide(subkey);
        let mut hkey = HKEY::default();
        let mut disp = REG_CREATE_KEY_DISPOSITION(0);
        let err = unsafe {
            RegCreateKeyExW(
                hive_to_hkey(hive),
                PCWSTR(sub.as_ptr()),
                0,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE | KEY_READ | view_flag(wow64_32),
                None,
                &mut hkey,
                Some(&mut disp),
            )
        };
        if err == ERROR_SUCCESS {
            Ok((KeyGuard(hkey), disp == REG_CREATED_NEW_KEY))
        } else if err == ERROR_ACCESS_DENIED {
            Err(map_access_denied(&format!("写入注册表 {subkey}")))
        } else {
            Err(AppError::System(format!(
                "打开注册表 {subkey} 失败: {err:?}"
            )))
        }
    }

    fn cleanup_empty_new_leaf(hive: RegHive, subkey: &str, wow64_32: bool) {
        let sub = to_wide(subkey);
        unsafe {
            let _ = RegDeleteKeyExW(
                hive_to_hkey(hive),
                PCWSTR(sub.as_ptr()),
                view_flag(wow64_32).0,
                0,
            );
        }
    }

    #[derive(Debug, Clone)]
    pub struct RawRegString {
        pub name: String,
        pub value: String,
        pub is_expand_sz: bool,
    }

    pub fn enum_string_values(
        hive: RegHive,
        subkey: &str,
        wow64_32: bool,
    ) -> Vec<RawRegString> {
        let Some(guard) = open_read(hive, subkey, wow64_32) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut idx = 0u32;
        let mut name_buf = vec![0u16; 1024];
        loop {
            let mut name_len = name_buf.len() as u32;
            let mut ty = 0u32;
            let mut data_len = 0u32;
            let mut err = unsafe {
                RegEnumValueW(
                    guard.0,
                    idx,
                    PWSTR(name_buf.as_mut_ptr()),
                    &mut name_len,
                    None,
                    Some(&mut ty),
                    None,
                    Some(&mut data_len),
                )
            };
            if err == ERROR_MORE_DATA && name_buf.len() < 16_384 {
                name_buf.resize(16_384, 0);
                name_len = name_buf.len() as u32;
                data_len = 0;
                err = unsafe {
                    RegEnumValueW(
                        guard.0,
                        idx,
                        PWSTR(name_buf.as_mut_ptr()),
                        &mut name_len,
                        None,
                        Some(&mut ty),
                        None,
                        Some(&mut data_len),
                    )
                };
            }
            if err == ERROR_NO_MORE_ITEMS {
                break;
            }
            if err != ERROR_SUCCESS {
                idx += 1;
                if idx > 4096 {
                    break;
                }
                continue;
            }
            if ty == REG_SZ.0 || ty == REG_EXPAND_SZ.0 {
                if data_len == 0 {
                    let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                    out.push(RawRegString {
                        name,
                        value: String::new(),
                        is_expand_sz: ty == REG_EXPAND_SZ.0,
                    });
                } else {
                    let mut data = vec![0u8; data_len as usize];
                    let mut name_len2 = name_buf.len() as u32;
                    let mut ty2 = 0u32;
                    let mut data_len2 = data_len;
                    let err2 = unsafe {
                        RegEnumValueW(
                            guard.0,
                            idx,
                            PWSTR(name_buf.as_mut_ptr()),
                            &mut name_len2,
                            None,
                            Some(&mut ty2),
                            Some(data.as_mut_ptr()),
                            Some(&mut data_len2),
                        )
                    };
                    if err2 == ERROR_SUCCESS && (ty2 == REG_SZ.0 || ty2 == REG_EXPAND_SZ.0) {
                        let name2 = String::from_utf16_lossy(&name_buf[..name_len2 as usize]);
                        let wide: Vec<u16> = data[..(data_len2 as usize).min(data.len())]
                            .chunks_exact(2)
                            .map(|c| u16::from_le_bytes([c[0], c[1]]))
                            .collect();
                        let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
                        let val = String::from_utf16_lossy(&wide[..end]);
                        out.push(RawRegString {
                            name: name2,
                            value: val,
                            is_expand_sz: ty2 == REG_EXPAND_SZ.0,
                        });
                    }
                }
            }
            idx += 1;
        }
        out
    }

    pub fn enum_subkeys(hive: RegHive, subkey: &str, wow64_32: bool) -> Vec<String> {
        let Some(guard) = open_read(hive, subkey, wow64_32) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut idx = 0u32;
        let mut buf = vec![0u16; 512];
        loop {
            let mut len = buf.len() as u32;
            let err = unsafe {
                RegEnumKeyExW(
                    guard.0,
                    idx,
                    PWSTR(buf.as_mut_ptr()),
                    &mut len,
                    None,
                    PWSTR::null(),
                    None,
                    None,
                )
            };
            if err == ERROR_NO_MORE_ITEMS {
                break;
            }
            if err == ERROR_SUCCESS {
                out.push(String::from_utf16_lossy(&buf[..len as usize]));
            }
            idx += 1;
            if idx > 8192 {
                break;
            }
        }
        out
    }

    /// Reads a `REG_SZ` / `REG_EXPAND_SZ` value, distinguishing missing (`Ok(None)`) from ACL/system errors (`Err`).
    pub fn read_string_checked(
        hive: RegHive,
        subkey: &str,
        value_name: &str,
        wow64_32: bool,
    ) -> AppResult<Option<(String, bool)>> {
        reject_nul(value_name, "注册表值名")?;
        let Some(guard) = open_read_checked(hive, subkey, wow64_32)? else {
            return Ok(None);
        };
        let name = to_wide(value_name);
        let mut ty = REG_VALUE_TYPE::default();
        let mut len = 0u32;
        let err = unsafe {
            RegQueryValueExW(
                guard.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut ty),
                None,
                Some(&mut len),
            )
        };
        if err == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if err == ERROR_ACCESS_DENIED {
            return Err(map_access_denied(&format!(
                "读取 {subkey}\\{value_name}"
            )));
        }
        if err != ERROR_SUCCESS {
            return Err(AppError::System(format!(
                "读取注册表字符串失败 ({subkey}\\{value_name}): {err:?}"
            )));
        }
        if ty != REG_SZ && ty != REG_EXPAND_SZ {
            return Ok(None);
        }
        if len == 0 {
            return Ok(Some((String::new(), ty == REG_EXPAND_SZ)));
        }
        let mut data = vec![0u8; len as usize];
        for _ in 0..3 {
            let mut cur_len = data.len() as u32;
            let err2 = unsafe {
                RegQueryValueExW(
                    guard.0,
                    PCWSTR(name.as_ptr()),
                    None,
                    Some(&mut ty),
                    Some(data.as_mut_ptr()),
                    Some(&mut cur_len),
                )
            };
            if err2 == ERROR_MORE_DATA && (cur_len as usize) > data.len() && cur_len <= 4 * 1024 * 1024 {
                data.resize(cur_len as usize, 0);
                continue;
            }
            if err2 == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            if err2 == ERROR_ACCESS_DENIED {
                return Err(map_access_denied(&format!(
                    "读取 {subkey}\\{value_name}"
                )));
            }
            if err2 != ERROR_SUCCESS {
                return Err(AppError::System(format!(
                    "读取注册表字符串失败 ({subkey}\\{value_name}): {err2:?}"
                )));
            }
            if ty != REG_SZ && ty != REG_EXPAND_SZ {
                return Ok(None);
            }
            let wide: Vec<u16> = data[..(cur_len as usize).min(data.len())]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
            return Ok(Some((
                String::from_utf16_lossy(&wide[..end]),
                ty == REG_EXPAND_SZ,
            )));
        }
        Err(AppError::System(format!(
            "读取注册表字符串时数据持续变更 ({subkey}\\{value_name})"
        )))
    }

    pub fn read_string(
        hive: RegHive,
        subkey: &str,
        value_name: &str,
        wow64_32: bool,
    ) -> Option<(String, bool)> {
        read_string_checked(hive, subkey, value_name, wow64_32)
            .ok()
            .flatten()
    }

    /// Reads a `REG_DWORD` value, distinguishing missing (`Ok(None)`) from ACL/system errors (`Err`).
    pub fn read_dword_checked(
        hive: RegHive,
        subkey: &str,
        value_name: &str,
        wow64_32: bool,
    ) -> AppResult<Option<u32>> {
        reject_nul(value_name, "注册表值名")?;
        let Some(guard) = open_read_checked(hive, subkey, wow64_32)? else {
            return Ok(None);
        };
        let name = to_wide(value_name);
        let mut ty = REG_VALUE_TYPE::default();
        let mut val = 0u32;
        let mut len = size_of::<u32>() as u32;
        let err = unsafe {
            RegQueryValueExW(
                guard.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut ty),
                Some((&mut val as *mut u32).cast::<u8>()),
                Some(&mut len),
            )
        };
        if err == ERROR_FILE_NOT_FOUND {
            Ok(None)
        } else if err == ERROR_ACCESS_DENIED {
            Err(map_access_denied(&format!(
                "读取 {subkey}\\{value_name}"
            )))
        } else if err == ERROR_SUCCESS {
            if ty == REG_DWORD {
                Ok(Some(val))
            } else {
                Ok(None)
            }
        } else {
            Err(AppError::System(format!(
                "读取 DWORD 注册表项失败 ({subkey}\\{value_name}): {err:?}"
            )))
        }
    }

    pub fn read_dword(hive: RegHive, subkey: &str, value_name: &str, wow64_32: bool) -> Option<u32> {
        read_dword_checked(hive, subkey, value_name, wow64_32)
            .ok()
            .flatten()
    }

    /// Reads a `REG_BINARY` value, distinguishing missing (`Ok(None)`) from ACL/system errors (`Err`).
    pub fn read_binary_checked(
        hive: RegHive,
        subkey: &str,
        value_name: &str,
        wow64_32: bool,
    ) -> AppResult<Option<Vec<u8>>> {
        reject_nul(value_name, "注册表值名")?;
        let Some(guard) = open_read_checked(hive, subkey, wow64_32)? else {
            return Ok(None);
        };
        let name = to_wide(value_name);
        let mut ty = REG_VALUE_TYPE::default();
        let mut len = 0u32;
        let err = unsafe {
            RegQueryValueExW(
                guard.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut ty),
                None,
                Some(&mut len),
            )
        };
        if err == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if err == ERROR_ACCESS_DENIED {
            return Err(map_access_denied(&format!(
                "读取 {subkey}\\{value_name}"
            )));
        }
        if err != ERROR_SUCCESS {
            return Err(AppError::System(format!(
                "读取 BINARY 注册表项失败 ({subkey}\\{value_name}): {err:?}"
            )));
        }
        if ty != REG_BINARY {
            return Ok(None);
        }
        let mut buf = vec![0u8; len as usize];
        for _ in 0..3 {
            let mut cur_len = buf.len() as u32;
            let err2 = unsafe {
                RegQueryValueExW(
                    guard.0,
                    PCWSTR(name.as_ptr()),
                    None,
                    Some(&mut ty),
                    if buf.is_empty() {
                        None
                    } else {
                        Some(buf.as_mut_ptr())
                    },
                    Some(&mut cur_len),
                )
            };
            if err2 == ERROR_MORE_DATA && (cur_len as usize) > buf.len() && cur_len <= 16 * 1024 * 1024 {
                buf.resize(cur_len as usize, 0);
                continue;
            }
            if err2 == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            if err2 == ERROR_ACCESS_DENIED {
                return Err(map_access_denied(&format!(
                    "读取 {subkey}\\{value_name}"
                )));
            }
            if err2 == ERROR_SUCCESS && ty == REG_BINARY {
                buf.truncate(cur_len as usize);
                return Ok(Some(buf));
            }
            return Err(AppError::System(format!(
                "读取 BINARY 注册表项失败 ({subkey}\\{value_name}): {err2:?}"
            )));
        }
        Err(AppError::System(format!(
            "读取 BINARY 注册表项时数据持续变更 ({subkey}\\{value_name})"
        )))
    }

    pub fn read_binary(
        hive: RegHive,
        subkey: &str,
        value_name: &str,
        wow64_32: bool,
    ) -> Option<Vec<u8>> {
        read_binary_checked(hive, subkey, value_name, wow64_32)
            .ok()
            .flatten()
    }

    pub fn write_string(
        hive: RegHive,
        subkey: &str,
        value_name: &str,
        value: &str,
        is_expand_sz: bool,
        wow64_32: bool,
    ) -> AppResult<()> {
        reject_nul(value_name, "注册表值名")?;
        reject_nul(value, "注册表字符串值")?;
        let (guard, created_new) = open_or_create_write(hive, subkey, wow64_32)?;
        let name = to_wide(value_name);
        let wide = to_wide(value);
        let bytes: Vec<u8> = wide.iter().flat_map(|u| u.to_le_bytes()).collect();
        let ty = if is_expand_sz { REG_EXPAND_SZ } else { REG_SZ };
        let err = unsafe { RegSetValueExW(guard.0, PCWSTR(name.as_ptr()), 0, ty, Some(&bytes)) };
        if err == ERROR_SUCCESS {
            Ok(())
        } else {
            drop(guard);
            if created_new {
                cleanup_empty_new_leaf(hive, subkey, wow64_32);
            }
            if err == ERROR_ACCESS_DENIED {
                Err(map_access_denied(&format!("修改 {subkey}\\{value_name}")))
            } else {
                Err(AppError::System(format!("写入字符串注册表项失败: {err:?}")))
            }
        }
    }

    pub fn write_dword(
        hive: RegHive,
        subkey: &str,
        value_name: &str,
        value: u32,
        wow64_32: bool,
    ) -> AppResult<()> {
        reject_nul(value_name, "注册表值名")?;
        let (guard, created_new) = open_or_create_write(hive, subkey, wow64_32)?;
        let name = to_wide(value_name);
        let bytes = value.to_le_bytes();
        let err =
            unsafe { RegSetValueExW(guard.0, PCWSTR(name.as_ptr()), 0, REG_DWORD, Some(&bytes)) };
        if err == ERROR_SUCCESS {
            Ok(())
        } else {
            drop(guard);
            if created_new {
                cleanup_empty_new_leaf(hive, subkey, wow64_32);
            }
            if err == ERROR_ACCESS_DENIED {
                Err(map_access_denied(&format!("修改 {subkey}\\{value_name}")))
            } else {
                Err(AppError::System(format!("写入 DWORD 注册表项失败: {err:?}")))
            }
        }
    }

    pub fn write_binary(
        hive: RegHive,
        subkey: &str,
        value_name: &str,
        data: &[u8],
        wow64_32: bool,
    ) -> AppResult<()> {
        reject_nul(value_name, "注册表值名")?;
        let (guard, created_new) = open_or_create_write(hive, subkey, wow64_32)?;
        let name = to_wide(value_name);
        let err =
            unsafe { RegSetValueExW(guard.0, PCWSTR(name.as_ptr()), 0, REG_BINARY, Some(data)) };
        if err == ERROR_SUCCESS {
            Ok(())
        } else {
            drop(guard);
            if created_new {
                cleanup_empty_new_leaf(hive, subkey, wow64_32);
            }
            if err == ERROR_ACCESS_DENIED {
                Err(map_access_denied(&format!("修改 {subkey}\\{value_name}")))
            } else {
                Err(AppError::System(format!("写入 BINARY 注册表项失败: {err:?}")))
            }
        }
    }

    pub fn delete_value(
        hive: RegHive,
        subkey: &str,
        value_name: &str,
        wow64_32: bool,
    ) -> AppResult<()> {
        reject_nul(subkey, "注册表键路径")?;
        reject_nul(value_name, "注册表值名")?;
        let sub = to_wide(subkey);
        let mut hkey = HKEY::default();
        let open_err = unsafe {
            RegOpenKeyExW(
                hive_to_hkey(hive),
                PCWSTR(sub.as_ptr()),
                0,
                KEY_SET_VALUE | view_flag(wow64_32),
                &mut hkey,
            )
        };
        if open_err == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if open_err == ERROR_ACCESS_DENIED {
            return Err(map_access_denied(&format!("删除 {subkey}\\{value_name}")));
        }
        if open_err != ERROR_SUCCESS {
            return Err(AppError::System(format!("打开注册表失败: {open_err:?}")));
        }
        let guard = KeyGuard(hkey);
        let name = to_wide(value_name);
        let err = unsafe { RegDeleteValueW(guard.0, PCWSTR(name.as_ptr())) };
        if err == ERROR_SUCCESS || err == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else if err == ERROR_ACCESS_DENIED {
            Err(map_access_denied(&format!("删除 {subkey}\\{value_name}")))
        } else {
            Err(AppError::System(format!("删除注册表值失败: {err:?}")))
        }
    }

    /// Safely deletes a value under `HKEY_USERS\<sid>\<subkey>` (used by elevated workers
    /// to target the invoking user's hive under Over-the-Shoulder UAC).
    pub fn delete_value_hkuser(sid: &str, subkey: &str, value_name: &str) -> AppResult<()> {
        let full = validate_hkuser_sid_subkey(sid, subkey)?;
        delete_value(RegHive::Hku, &full, value_name, false)
    }

    /// Safely reads a DWORD under `HKEY_USERS\<sid>\<subkey>`.
    pub fn read_dword_hkuser(sid: &str, subkey: &str, value_name: &str) -> AppResult<Option<u32>> {
        let full = validate_hkuser_sid_subkey(sid, subkey)?;
        read_dword_checked(RegHive::Hku, &full, value_name, false)
    }

    /// Safely writes a DWORD under `HKEY_USERS\<sid>\<subkey>`.
    pub fn write_dword_hkuser(
        sid: &str,
        subkey: &str,
        value_name: &str,
        value: u32,
    ) -> AppResult<()> {
        let full = validate_hkuser_sid_subkey(sid, subkey)?;
        write_dword(RegHive::Hku, &full, value_name, value, false)
    }

    /// Safely reads a string value under `HKEY_USERS\<sid>\<subkey>`.
    pub fn read_string_hkuser(
        sid: &str,
        subkey: &str,
        value_name: &str,
    ) -> AppResult<Option<(String, bool)>> {
        let full = validate_hkuser_sid_subkey(sid, subkey)?;
        read_string_checked(RegHive::Hku, &full, value_name, false)
    }

    /// Safely writes a string value under `HKEY_USERS\<sid>\<subkey>`.
    pub fn write_string_hkuser(
        sid: &str,
        subkey: &str,
        value_name: &str,
        value: &str,
        is_expand_sz: bool,
    ) -> AppResult<()> {
        let full = validate_hkuser_sid_subkey(sid, subkey)?;
        write_string(RegHive::Hku, &full, value_name, value, is_expand_sz, false)
    }

    pub fn key_exists(hive: RegHive, subkey: &str, wow64_32: bool) -> bool {
        open_read(hive, subkey, wow64_32).is_some()
    }

    pub fn value_exists(hive: RegHive, subkey: &str, value_name: &str, wow64_32: bool) -> bool {
        if subkey.contains('\0') || value_name.contains('\0') {
            return false;
        }
        let Some(guard) = open_read(hive, subkey, wow64_32) else {
            return false;
        };
        let name = to_wide(value_name);
        let err = unsafe {
            RegQueryValueExW(
                guard.0,
                PCWSTR(name.as_ptr()),
                None,
                None,
                None,
                None,
            )
        };
        err == ERROR_SUCCESS
    }

    pub fn read_multi_sz(
        hive: RegHive,
        subkey: &str,
        value_name: &str,
        wow64_32: bool,
    ) -> Vec<String> {
        if subkey.contains('\0') || value_name.contains('\0') {
            return Vec::new();
        }
        let Some(guard) = open_read(hive, subkey, wow64_32) else {
            return Vec::new();
        };
        let name = to_wide(value_name);
        let mut rtype = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let err = unsafe {
            RegQueryValueExW(
                guard.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut rtype),
                None,
                Some(&mut size),
            )
        };
        if err != ERROR_SUCCESS || size == 0 || rtype != REG_MULTI_SZ {
            return Vec::new();
        }
        let mut bytes = vec![0u8; size as usize];
        let mut actual_size = 0usize;
        let mut ok = false;
        for _ in 0..3 {
            let mut cur_len = bytes.len() as u32;
            let err2 = unsafe {
                RegQueryValueExW(
                    guard.0,
                    PCWSTR(name.as_ptr()),
                    None,
                    Some(&mut rtype),
                    Some(bytes.as_mut_ptr()),
                    Some(&mut cur_len),
                )
            };
            if err2 == ERROR_MORE_DATA && (cur_len as usize) > bytes.len() && cur_len <= 4 * 1024 * 1024 {
                bytes.resize(cur_len as usize, 0);
                continue;
            }
            if err2 == ERROR_SUCCESS && rtype == REG_MULTI_SZ {
                actual_size = (cur_len as usize).min(bytes.len());
                ok = true;
            }
            break;
        }
        if !ok {
            return Vec::new();
        }
        let u16s: Vec<u16> = bytes[..actual_size]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        // Per Win32 REG_MULTI_SZ format, stop at the first double-NUL terminator.
        let mut out = Vec::new();
        for seg in u16s.split(|&c| c == 0) {
            if seg.is_empty() {
                break;
            }
            out.push(String::from_utf16_lossy(seg));
        }
        out
    }

    pub fn rename_subkey(
        hive: RegHive,
        parent_subkey: &str,
        old_name: &str,
        new_name: &str,
        wow64_32: bool,
    ) -> AppResult<()> {
        validate_rename_subkey_args(parent_subkey, old_name, new_name)?;
        let parent_w = to_wide(parent_subkey);
        let mut hparent = HKEY::default();
        let open_err = unsafe {
            RegOpenKeyExW(
                hive_to_hkey(hive),
                PCWSTR(parent_w.as_ptr()),
                0,
                KEY_WRITE | REG_SAM_FLAGS(0x0001_0000) | view_flag(wow64_32),
                &mut hparent,
            )
        };
        if open_err == ERROR_FILE_NOT_FOUND {
            return Err(AppError::NotFound(format!(
                "父注册表键不存在: {parent_subkey}"
            )));
        }
        if open_err == ERROR_ACCESS_DENIED {
            return Err(map_access_denied(&format!(
                "修改注册表键 {parent_subkey}\\{old_name}"
            )));
        }
        if open_err != ERROR_SUCCESS {
            return Err(AppError::System(format!(
                "打开父注册表键失败 ({parent_subkey}): {open_err:?}"
            )));
        }
        let guard = KeyGuard(hparent);
        let old_w = to_wide(old_name);
        let new_w = to_wide(new_name);
        let err = unsafe {
            RegRenameKey(
                guard.0,
                PCWSTR(old_w.as_ptr()),
                PCWSTR(new_w.as_ptr()),
            )
        };
        if err == ERROR_SUCCESS {
            Ok(())
        } else if err == ERROR_FILE_NOT_FOUND {
            Err(AppError::NotFound(format!(
                "待重命名的注册表键不存在: {parent_subkey}\\{old_name}"
            )))
        } else if err == ERROR_ACCESS_DENIED {
            Err(map_access_denied(&format!(
                "重命名注册表键 {parent_subkey}\\{old_name}"
            )))
        } else {
            Err(AppError::System(format!(
                "重命名注册表键失败 ({old_name} -> {new_name}): {err:?}"
            )))
        }
    }

    pub fn delete_tree_wow64(hive: RegHive, subkey: &str, wow64_32: bool) -> AppResult<()> {
        let (parent_subkey, leaf_name) = validate_delete_tree_subkey(hive, subkey)?;
        let parent_w = to_wide(parent_subkey);
        let mut hparent = HKEY::default();
        let open_err = unsafe {
            RegOpenKeyExW(
                hive_to_hkey(hive),
                PCWSTR(parent_w.as_ptr()),
                0,
                KEY_READ | KEY_WRITE | REG_SAM_FLAGS(0x0001_0000) | view_flag(wow64_32),
                &mut hparent,
            )
        };
        if open_err == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if open_err == ERROR_ACCESS_DENIED {
            return Err(map_access_denied(&format!("删除注册表键 {subkey}")));
        }
        if open_err != ERROR_SUCCESS {
            return Err(AppError::System(format!(
                "打开父注册表键失败 ({parent_subkey}): {open_err:?}"
            )));
        }
        let guard = KeyGuard(hparent);
        let leaf_w = to_wide(leaf_name);
        let err = unsafe { RegDeleteTreeW(guard.0, PCWSTR(leaf_w.as_ptr())) };
        if err == ERROR_SUCCESS || err == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else if err == ERROR_ACCESS_DENIED {
            Err(map_access_denied(&format!("删除注册表键 {subkey}")))
        } else {
            Err(AppError::System(format!("删除注册表键失败: {err:?}")))
        }
    }

    pub fn delete_tree(hive: RegHive, subkey: &str) -> AppResult<()> {
        delete_tree_wow64(hive, subkey, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_approved_parity_matches_win11() {
        assert!(!is_startup_approved_enabled(&[0x01, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]));
        assert!(is_startup_approved_enabled(&[0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        assert!(!is_startup_approved_enabled(&[0x03, 0, 0, 0, 9, 9, 9, 9, 9, 9, 9, 9]));
        assert!(is_startup_approved_enabled(&[0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        assert!(is_startup_approved_enabled(&make_startup_approved_bytes(true)));
        assert!(!is_startup_approved_enabled(&make_startup_approved_bytes(false)));
    }

    #[test]
    fn hex_roundtrip_and_xml_escape() {
        let data = vec![0x00, 0x03, 0xab, 0xff];
        let h = bytes_to_hex(&data);
        assert_eq!(h, "0003abff");
        assert_eq!(hex_to_bytes(&h).unwrap(), data);
        assert!(hex_to_bytes("abc").is_err());

        assert_eq!(
            xml_escape(r#"a & "b" <c> 'd'"#),
            "a &amp; &quot;b&quot; &lt;c&gt; &apos;d&apos;"
        );
    }

    #[test]
    fn extract_quoted_and_unquoted_command_paths() {
        let (p1, _) = extract_target_path(r#""C:\Program Files\My App\app.exe" --minimized"#);
        assert_eq!(p1.as_deref(), Some(r"C:\Program Files\My App\app.exe"));

        let (p2, _) = extract_target_path(r"C:\Program Files\Tool\tool.exe /silent");
        assert_eq!(p2.as_deref(), Some(r"C:\Program Files\Tool\tool.exe"));
    }

    #[test]
    fn safe_name_rejects_traversal() {
        assert!(validate_safe_name("MyApp_AutoStart-1", 64).is_ok());
        assert!(validate_safe_name("..\\bad", 64).is_err());
        assert!(validate_safe_name("foo/bar", 64).is_err());
        assert!(validate_safe_name("", 64).is_err());
    }

    #[test]
    fn format_link_speed_bps_formats_human_units() {
        assert_eq!(format_link_speed_bps(0), "");
        assert_eq!(format_link_speed_bps(2_500_000_000), "2.5 Gbps");
        assert_eq!(format_link_speed_bps(1_000_000_000), "1 Gbps");
        assert_eq!(format_link_speed_bps(100_000_000), "100 Mbps");
    }

    #[cfg(windows)]
    #[test]
    fn native_win32_fast_paths_succeed() {
        use std::time::Instant;
        let t_net = Instant::now();
        let net = active_network_summary_native();
        let net_ms = t_net.elapsed().as_secs_f64() * 1000.0;

        let t_proc = Instant::now();
        let procs = list_processes_basic(false);
        let proc_ms = t_proc.elapsed().as_secs_f64() * 1000.0;

        let t_pwr = Instant::now();
        let plan = crate::core::power::get_active_plan_name();
        let pwr_ms = t_pwr.elapsed().as_secs_f64() * 1000.0;

        let t_svc = Instant::now();
        let svcs = crate::core::services::enum_services_native().unwrap();
        let svc_ms = t_svc.elapsed().as_secs_f64() * 1000.0;

        println!(
            "NATIVE_BENCH: net={net_ms:.2}ms ({net:?}) | procs={proc_ms:.2}ms (n={}) | power_plan={pwr_ms:.2}ms ({plan}) | services_scm={svc_ms:.2}ms (n={})",
            procs.len(),
            svcs.len()
        );
        assert!(!procs.is_empty());
        assert!(!plan.is_empty());
        assert!(!svcs.is_empty());
    }

    #[test]
    fn dir_size_fast_counts_accurately_and_respects_cancel() {
        use std::sync::atomic::AtomicBool;
        let root = std::env::temp_dir().join(format!("windeck_dirsize_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let sub = root.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(root.join("a.bin"), vec![1u8; 123]).unwrap();
        std::fs::write(sub.join("b.bin"), vec![2u8; 456]).unwrap();

        let (bytes, count) = dir_size_limited(&root, 4, 1000);
        assert_eq!(bytes, 579);
        assert_eq!(count, 2);

        let cancelled = AtomicBool::new(true);
        let (c_bytes, c_count) = dir_size_limited_cancelable(&root, 4, 1000, Some(&cancelled));
        assert_eq!(c_bytes, 0);
        assert_eq!(c_count, 0);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ps_quote_escapes_all_five_powershell_single_quotes() {
        let q = ps_quote("a'b\u{2018}c\u{2019}d\u{201A}e\u{201B}f").unwrap();
        assert_eq!(
            q,
            "'a''b\u{2018}\u{2018}c\u{2019}\u{2019}d\u{201A}\u{201A}e\u{201B}\u{201B}f'"
        );
        assert!(ps_quote("bad\0nul").is_err());
        assert!(ps_quote("bad\nnewline").is_err());
        assert!(ps_quote("ok\ttab").is_ok());
    }

    #[test]
    fn ps_utf8_expr_and_base64_roundtrip_safety() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");

        let hostile = "C:\\Users\\hello\u{2019} ; Write-Output INJECTED ; \u{2018}\\中文.exe";
        let expr = ps_utf8_expr(hostile);
        assert!(expr.starts_with(
            "[System.Text.Encoding]::UTF8.GetString([System.Convert]::FromBase64String('"
        ));
        assert!(expr.ends_with("'))"));
        let b64_inner = &expr
            ["[System.Text.Encoding]::UTF8.GetString([System.Convert]::FromBase64String('".len()
                ..expr.len() - 3];
        assert!(b64_inner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'='));
    }

    #[test]
    fn protected_process_list_covers_win11_26h2_shell_and_kernel() {
        for proc_name in [
            "explorer.exe",
            "SearchHost.exe",
            "StartMenuExperienceHost.exe",
            "ShellHost.exe",
            "ShellExperienceHost.exe",
            "TextInputHost.exe",
            "ctfmon.exe",
            "RuntimeBroker.exe",
            "SearchIndexer.exe",
            "ApplicationFrameHost.exe",
            "taskhostw.exe",
            "LockApp.exe",
            "consent.exe",
            "CredentialUIBroker.exe",
            "sihost.exe",
            "dllhost.exe",
            "windeck.exe",
            "pc-control.exe",
            "MpDefenderCoreService.exe",
            "dasHost.exe",
            "WUDFHost.exe",
            "TabTip.exe",
            "lsass.exe",
            "dwm.exe",
        ] {
            assert!(
                is_protected_process_name(proc_name),
                "expected {proc_name} to be protected"
            );
            assert!(is_protected_shell_or_kernel_process(proc_name));
        }
        assert!(!is_protected_process_name("notepad.exe"));
        assert!(!is_hard_protected_kill_process("explorer.exe"));
        assert!(is_hard_protected_kill_process("SearchHost.exe"));
        assert!(is_hard_protected_kill_process("lsass.exe"));
    }

    #[test]
    fn safe_name_and_extract_target_path_edge_cases() {
        assert!(validate_safe_name(".", 64).is_err());
        assert!(validate_safe_name("..", 64).is_err());
        assert!(validate_safe_name("bad.", 64).is_err());
        assert!(validate_safe_name("bad ", 64).is_err());
        assert!(validate_safe_name("CON", 64).is_err());
        assert!(validate_safe_name("nul.txt", 64).is_err());
        assert!(validate_safe_name("com1", 64).is_err());
        assert!(validate_safe_name("LPT9.lnk", 64).is_err());
        assert!(validate_safe_name("ValidApp.2026", 64).is_ok());

        // Must not panic on characters whose Unicode lowercase changes UTF-8 byte length (`İ`, `K`).
        let (p_uni, _) = extract_target_path("C:\\Tools\\\u{0130}stanbul\\\u{212A}elvin.exe --flag");
        assert_eq!(
            p_uni.as_deref(),
            Some("C:\\Tools\\\u{0130}stanbul\\\u{212A}elvin.exe")
        );
    }

    #[test]
    fn canonical_safe_path_blocks_bypasses_and_normalizes() {
        assert!(canonical_safe_path("", false).is_err());
        assert!(canonical_safe_path(r"relative\dir", false).is_err());
        assert!(canonical_safe_path("C:", false).is_err());
        assert!(canonical_safe_path(r"\\?\C:\Windows", false).is_err());
        assert!(canonical_safe_path(r"\\.\PhysicalDrive0", false).is_err());
        assert!(canonical_safe_path(r"\\server\share\dir", false).is_err());
        assert!(canonical_safe_path(r"C:\Users\..\Windows", false).is_err());
        assert!(canonical_safe_path("C:\\Bad\0Path", false).is_err());

        let norm = canonical_safe_path("c:/Windows/System32/", false).unwrap();
        assert_eq!(norm, PathBuf::from(r"C:\Windows\System32"));
        let root = canonical_safe_path("d:/", false).unwrap();
        assert_eq!(root, PathBuf::from(r"D:\"));
    }

    #[test]
    fn atomic_write_bytes_creates_and_replaces_cleanly() {
        let dir = std::env::temp_dir().join(format!(
            "windeck_atomic_test_{}_{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.txt");

        atomic_write_str(&file, "first-version").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "first-version");

        atomic_write_str(&file, "second-version-replaced").unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "second-version-replaced"
        );

        let entries: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        assert_eq!(entries.len(), 1, "no temp files should remain");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn reg_delete_tree_and_rename_subkey_guards_reject_dangerous_inputs() {
        use crate::core::types::RegHive;

        // delete_tree guards (pure validation — never touches live registry)
        assert!(reg::validate_delete_tree_subkey(RegHive::Hkcu, "").is_err());
        assert!(reg::validate_delete_tree_subkey(RegHive::Hkcu, "   ").is_err());
        assert!(reg::validate_delete_tree_subkey(RegHive::Hkcu, "Software").is_err());
        assert!(reg::validate_delete_tree_subkey(RegHive::Hkcu, r"\Software\Foo").is_err());
        assert!(reg::validate_delete_tree_subkey(RegHive::Hkcu, r"Software\Foo\").is_err());
        assert!(reg::validate_delete_tree_subkey(RegHive::Hkcu, r"Software\\Foo").is_err());
        assert!(reg::validate_delete_tree_subkey(RegHive::Hkcu, "Software\\Foo\0Bar").is_err());
        assert!(reg::validate_delete_tree_subkey(RegHive::Hkcu, r"Software\Microsoft").is_err());
        assert!(reg::validate_delete_tree_subkey(RegHive::Hkcu, r"Software\Classes").is_err());
        assert!(reg::validate_delete_tree_subkey(RegHive::Hklm, r"SYSTEM\CurrentControlSet").is_err());
        assert!(reg::validate_delete_tree_subkey(RegHive::Hku, r"S-1-5-21-1001\Software").is_err());
        assert!(reg::validate_delete_tree_subkey(RegHive::Hku, r"S-1-5-21-1001\Software\Microsoft").is_err());

        let (parent, leaf) =
            reg::validate_delete_tree_subkey(RegHive::Hkcu, r"Software\Classes\.md\ShellNew")
                .unwrap();
        assert_eq!(parent, r"Software\Classes\.md");
        assert_eq!(leaf, "ShellNew");

        let (hku_parent, hku_leaf) = reg::validate_delete_tree_subkey(
            RegHive::Hku,
            r"S-1-5-21-1001\Software\Classes\.md\ShellNew",
        )
        .unwrap();
        assert_eq!(hku_parent, r"S-1-5-21-1001\Software\Classes\.md");
        assert_eq!(hku_leaf, "ShellNew");

        // rename_subkey guards
        assert!(reg::validate_rename_subkey_args(r"Software\Classes\.txt", "", "ShellNew.Off").is_err());
        assert!(reg::validate_rename_subkey_args(r"Software\Classes\.txt", "ShellNew", "").is_err());
        assert!(reg::validate_rename_subkey_args("", "ShellNew", "ShellNew.Off").is_err());
        assert!(reg::validate_rename_subkey_args(r"Software\Classes\.txt", r"a\b", "c").is_err());
        assert!(reg::validate_rename_subkey_args(r"Software\Classes\.txt", "a", r"b\c").is_err());
        assert!(reg::validate_rename_subkey_args(r"Software\Classes\.txt", "a\0", "b").is_err());
        assert!(reg::validate_rename_subkey_args(r"Software\Classes\.txt", "ShellNew", "shellnew").is_err());
        assert!(
            reg::validate_rename_subkey_args(r"Software\Classes\.txt", "ShellNew", "ShellNew.WinDeckOff")
                .is_ok()
        );
    }
}
