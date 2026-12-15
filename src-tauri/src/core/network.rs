use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::path::PathBuf;

use serde_json::{json, Value};
use uuid::Uuid;

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::power;
use crate::core::store::Store;
use crate::core::types::{
    ActionPreview, ActionSpec, ElevatedCommand, FirewallRuleInfo, FirewallSummary, HostsGroup,
    HostsInfo, HostsRuleLine, NetAdapterInfo, NetworkSnapshot, PortEntry, RegHive, RiskLevel,
    SystemProxyInfo, WolTarget,
};
use crate::core::win_util::{self, ps_utf8_expr, run_hidden_oem, run_powershell_utf8};

const WOL_TARGETS_KV: &str = "wol_saved_targets";
const MAX_HOSTS_BYTES: usize = 1024 * 1024;
/// Internal sentinel prefix allowing `ElevatedCommand::NetHostsWrite` to restore exact raw bytes
/// (e.g. original GBK/CP936 hosts files) on rollback without altering `ElevatedCommand`'s schema.
const HOSTS_RAW_HEX_PREFIX: &str = "\0WINDECK_HOSTS_RAW_HEX:";
const ALLOWED_WOL_KEYWORDS: &[&str] = &[
    "*WakeOnMagicPacket",
    "*WakeOnPattern",
    "WakeOnMagicPacketFromS5",
    "*EEE",
];

pub fn hosts_file_path() -> PathBuf {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    PathBuf::from(root)
        .join("System32")
        .join("drivers")
        .join("etc")
        .join("hosts")
}

/// Reads raw bytes from `%SystemRoot%\System32\drivers\etc\hosts` and decodes UTF-8 or CP936 (GBK).
/// Fails loudly on read/permission errors instead of silently returning `""` (which would wipe hosts).
pub fn read_hosts_raw_and_decoded() -> AppResult<(Vec<u8>, String)> {
    let p = hosts_file_path();
    match std::fs::read(&p) {
        Ok(raw) => {
            if raw.len() > MAX_HOSTS_BYTES * 2 {
                return Err(AppError::System("hosts 文件异常过大，已拒绝加载".into()));
            }
            let decoded_full = win_util::decode_utf8_or_gbk(&raw);
            let decoded = decoded_full
                .strip_prefix('\u{FEFF}')
                .unwrap_or(&decoded_full)
                .to_string();
            Ok((raw, decoded))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((Vec::new(), String::new())),
        Err(e) => Err(AppError::System(format!(
            "读取 hosts 文件失败 ({}): {e}",
            p.display()
        ))),
    }
}

pub fn parse_mac_bytes(mac: &str) -> AppResult<[u8; 6]> {
    let hex: String = mac.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 12 {
        return Err(AppError::InvalidInput(
            "MAC 地址格式无效，应为 6 组十六进制（例如 00-11-22-33-44-55）".into(),
        ));
    }
    let mut out = [0u8; 6];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)
            .map_err(|_| AppError::InvalidInput("MAC 地址解析失败".into()))?;
    }
    Ok(out)
}

pub fn format_mac(bytes: &[u8; 6]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join("-")
}

pub fn build_wol_magic_packet(mac: [u8; 6]) -> [u8; 102] {
    let mut pkt = [0u8; 102];
    pkt[..6].fill(0xFF);
    for i in 0..16 {
        let start = 6 + i * 6;
        pkt[start..start + 6].copy_from_slice(&mac);
    }
    pkt
}

pub fn send_wol_magic_packet(mac: &str, broadcast: &str, port: u16) -> AppResult<String> {
    let mac_bytes = parse_mac_bytes(mac)?;
    let addr: Ipv4Addr = if broadcast.trim().is_empty() {
        Ipv4Addr::BROADCAST
    } else {
        broadcast
            .trim()
            .parse()
            .map_err(|_| AppError::InvalidInput("广播 IPv4 地址格式无效".into()))?
    };
    let port = if port == 0 { 9 } else { port };
    let pkt = build_wol_magic_packet(mac_bytes);
    let sock = UdpSocket::bind("0.0.0.0:0")
        .map_err(|e| AppError::System(format!("创建 UDP 套接字失败: {e}")))?;
    sock.set_broadcast(true)
        .map_err(|e| AppError::System(format!("开启 UDP 广播权限失败: {e}")))?;
    sock.send_to(&pkt, (addr, port))
        .map_err(|e| AppError::System(format!("发送 WOL 魔术包失败: {e}")))?;
    Ok(format_mac(&mac_bytes))
}

fn is_managed_section_start(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("# added by ")
        || lower.starts_with("# begin ")
        || lower.starts_with("# >>>")
        || lower.starts_with("# start of ")
        || lower.starts_with("# wsl ")
}

fn is_managed_section_end(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("# end of ")
        || lower.starts_with("# end ")
        || lower == "# end"
        || lower.starts_with("# <<<")
}

fn is_windeck_banner_comment(trimmed: &str) -> bool {
    trimmed.starts_with("# Managed by WinDeck")
        || trimmed == "# Standard Windows hosts file"
        || trimmed.starts_with("# === [PCControl:")
}

fn try_parse_hosts_rule_line(trimmed: &str) -> Option<HostsRuleLine> {
    if trimmed.is_empty() {
        return None;
    }
    let (enabled, body) = if let Some(after) = trimmed.strip_prefix('#') {
        (false, after.trim())
    } else {
        (true, trimmed)
    };
    let (mapping, comment) = match body.find('#') {
        Some(idx) => (body[..idx].trim(), body[idx + 1..].trim().to_string()),
        None => (body, String::new()),
    };
    let mut parts = mapping.split_whitespace();
    let ip = parts.next()?;
    let host = parts.next()?;
    if ip.parse::<IpAddr>().is_err() {
        return None;
    }
    let host_rest: Vec<&str> = std::iter::once(host).chain(parts).collect();
    Some(HostsRuleLine {
        ip: ip.to_string(),
        host: host_rest.join(" "),
        comment,
        enabled,
    })
}

pub fn validate_hosts_hostname(host: &str) -> AppResult<()> {
    if host.is_empty() || host.len() > 253 {
        return Err(AppError::InvalidInput(format!("非法主机名长度: {host}")));
    }
    if host.chars().any(|c| c.is_control() || c == '#') {
        return Err(AppError::InvalidInput(format!("主机名包含非法字符: {host}")));
    }
    for label in host.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(AppError::InvalidInput(format!("非法主机名格式: {host}")));
        }
    }
    Ok(())
}

pub fn validate_hosts_rule(rule: &HostsRuleLine) -> AppResult<()> {
    for (label, field) in [
        ("IP 地址", rule.ip.as_str()),
        ("主机名", rule.host.as_str()),
        ("备注", rule.comment.as_str()),
    ] {
        if field.chars().any(|c| matches!(c, '\r' | '\n' | '\0')) {
            return Err(AppError::InvalidInput(format!(
                "Hosts 规则中的{label}不允许包含换行符或空字符"
            )));
        }
    }
    let ip = rule.ip.trim();
    if ip.parse::<IpAddr>().is_err() {
        return Err(AppError::InvalidInput(format!(
            "Hosts 规则包含非法 IP 地址: {ip}"
        )));
    }
    let hosts: Vec<&str> = rule.host.split_whitespace().collect();
    if hosts.is_empty() {
        return Err(AppError::InvalidInput("Hosts 规则缺少目标域名".into()));
    }
    for h in hosts {
        validate_hosts_hostname(h)?;
    }
    Ok(())
}

pub fn validate_hosts_raw_content(content: &str) -> AppResult<()> {
    if content.len() > MAX_HOSTS_BYTES {
        return Err(AppError::InvalidInput("hosts 内容超过 1 MiB 限制".into()));
    }
    if content.contains('\0') {
        return Err(AppError::InvalidInput("hosts 内容不允许包含空字符 (NUL)".into()));
    }
    for (idx, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let body = match trimmed.find('#') {
            Some(pos) => trimmed[..pos].trim(),
            None => trimmed,
        };
        let mut parts = body.split_whitespace();
        let Some(ip) = parts.next() else {
            continue;
        };
        if ip.parse::<IpAddr>().is_err() {
            return Err(AppError::InvalidInput(format!(
                "hosts 第 {} 行包含无效 IP 地址: {ip}",
                idx + 1
            )));
        }
        let hosts: Vec<&str> = parts.collect();
        if hosts.is_empty() {
            return Err(AppError::InvalidInput(format!(
                "hosts 第 {} 行缺少域名映射",
                idx + 1
            )));
        }
        for h in hosts {
            validate_hosts_hostname(h).map_err(|_| {
                AppError::InvalidInput(format!("hosts 第 {} 行包含非法域名: {h}", idx + 1))
            })?;
        }
    }
    Ok(())
}

pub fn parse_hosts_groups(content: &str) -> Vec<HostsGroup> {
    let mut groups: Vec<HostsGroup> = Vec::new();
    let mut current_name = "默认规则".to_string();
    let mut current_rules: Vec<HostsRuleLine> = Vec::new();
    let mut in_managed_block = false;

    let flush = |groups: &mut Vec<HostsGroup>, name: &str, rules: &mut Vec<HostsRuleLine>| {
        if !rules.is_empty() || name != "默认规则" {
            groups.push(HostsGroup {
                name: name.to_string(),
                rules: std::mem::take(rules),
            });
        }
    };

    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if in_managed_block {
            if is_managed_section_end(trimmed) {
                in_managed_block = false;
            }
            continue;
        }
        if is_managed_section_start(trimmed) {
            in_managed_block = true;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("# === [PCControl:") {
            if let Some(end) = rest.find(']') {
                flush(&mut groups, &current_name, &mut current_rules);
                current_name = rest[..end].trim().to_string();
                if current_name.is_empty() {
                    current_name = "未命名分组".into();
                }
                continue;
            }
        }
        if let Some(rule) = try_parse_hosts_rule_line(trimmed) {
            current_rules.push(rule);
        }
    }
    flush(&mut groups, &current_name, &mut current_rules);
    groups
}

/// Extracts non-IP comments and externally managed blocks (Docker Desktop / WSL / VPN)
/// from an existing hosts file so grouped-mode edits preserve them verbatim.
fn extract_preserved_hosts_sections(existing_raw: &str) -> (Vec<String>, Vec<Vec<String>>) {
    let mut comments: Vec<String> = Vec::new();
    let mut managed_blocks: Vec<Vec<String>> = Vec::new();
    let mut cur_block: Option<Vec<String>> = None;

    for raw_line in existing_raw.lines() {
        let trimmed = raw_line.trim();
        if let Some(ref mut blk) = cur_block {
            blk.push(raw_line.trim_end_matches('\r').to_string());
            if is_managed_section_end(trimmed) {
                managed_blocks.push(cur_block.take().unwrap_or_default());
            }
            continue;
        }
        if is_managed_section_start(trimmed) {
            cur_block = Some(vec![raw_line.trim_end_matches('\r').to_string()]);
            continue;
        }
        if trimmed.is_empty() || is_windeck_banner_comment(trimmed) {
            continue;
        }
        if trimmed.starts_with('#') && try_parse_hosts_rule_line(trimmed).is_none() {
            comments.push(raw_line.trim_end_matches('\r').to_string());
        }
    }
    if let Some(unclosed) = cur_block {
        managed_blocks.push(unclosed);
    }
    (comments, managed_blocks)
}

/// Renders grouped hosts rules while validating every IP/hostname/newline and preserving
/// existing comments and Docker Desktop / WSL / VPN managed sections verbatim.
pub fn render_hosts_groups_preserving(
    existing_raw: &str,
    groups: &[HostsGroup],
) -> AppResult<String> {
    for g in groups {
        if g.name.chars().any(|c| matches!(c, '\r' | '\n' | '\0')) {
            return Err(AppError::InvalidInput("Hosts 分组名称不允许包含换行符".into()));
        }
        for r in &g.rules {
            if r.ip.trim().is_empty() && r.host.trim().is_empty() {
                continue;
            }
            validate_hosts_rule(r)?;
        }
    }

    let (preserved_comments, preserved_blocks) = extract_preserved_hosts_sections(existing_raw);
    let mut lines = vec![
        "# Managed by WinDeck (rollback snapshots saved automatically in SQLite)".to_string(),
        "# Standard Windows hosts file".to_string(),
    ];
    if !preserved_comments.is_empty() {
        lines.extend(preserved_comments);
    }
    lines.push(String::new());

    for g in groups {
        let safe_name = g.name.replace(['\r', '\n', ']', '\0'], "").trim().to_string();
        if !safe_name.is_empty() && safe_name != "默认规则" {
            lines.push(format!("# === [PCControl:{safe_name}] ==="));
        }
        for r in &g.rules {
            let ip = r.ip.trim();
            let host = r.host.split_whitespace().collect::<Vec<_>>().join(" ");
            if ip.is_empty() || host.is_empty() {
                continue;
            }
            let prefix = if r.enabled { "" } else { "# " };
            let cmt = r.comment.replace(['\r', '\n', '\0'], "").trim().to_string();
            if cmt.is_empty() {
                lines.push(format!("{prefix}{ip}\t{host}"));
            } else {
                lines.push(format!("{prefix}{ip}\t{host}\t# {cmt}"));
            }
        }
        lines.push(String::new());
    }

    for blk in preserved_blocks {
        lines.extend(blk);
        lines.push(String::new());
    }

    Ok(lines.join("\r\n"))
}

pub fn render_hosts_groups(groups: &[HostsGroup]) -> String {
    render_hosts_groups_preserving("", groups).unwrap_or_else(|_| {
        let mut lines = vec![
            "# Managed by WinDeck (rollback snapshots saved automatically in SQLite)".to_string(),
            "# Standard Windows hosts file".to_string(),
            String::new(),
        ];
        for g in groups {
            let safe_name = g.name.replace(['\r', '\n', ']', '\0'], "").trim().to_string();
            if !safe_name.is_empty() && safe_name != "默认规则" {
                lines.push(format!("# === [PCControl:{safe_name}] ==="));
            }
            for r in &g.rules {
                let ip = r.ip.replace(['\r', '\n', '\0'], "").trim().to_string();
                let host = r.host.replace(['\r', '\n', '\0'], "").trim().to_string();
                if ip.is_empty() || host.is_empty() || ip.parse::<IpAddr>().is_err() {
                    continue;
                }
                let prefix = if r.enabled { "" } else { "# " };
                let cmt = r.comment.replace(['\r', '\n', '\0'], "").trim().to_string();
                if cmt.is_empty() {
                    lines.push(format!("{prefix}{ip}\t{host}"));
                } else {
                    lines.push(format!("{prefix}{ip}\t{host}\t# {cmt}"));
                }
            }
            lines.push(String::new());
        }
        lines.join("\r\n")
    })
}

pub(crate) fn read_system_proxy() -> SystemProxyInfo {
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        let sub = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
        let enabled = reg::read_dword(RegHive::Hkcu, sub, "ProxyEnable", false).unwrap_or(0) != 0;
        let server = reg::read_string(RegHive::Hkcu, sub, "ProxyServer", false)
            .map(|(s, _)| s)
            .unwrap_or_default();
        let override_list = reg::read_string(RegHive::Hkcu, sub, "ProxyOverride", false)
            .map(|(s, _)| s)
            .unwrap_or_default();
        SystemProxyInfo {
            enabled,
            server,
            override_list,
        }
    }
    #[cfg(not(windows))]
    {
        SystemProxyInfo {
            enabled: false,
            server: String::new(),
            override_list: String::new(),
        }
    }
}

fn read_rdp_info() -> (bool, u32) {
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        let deny = reg::read_dword(
            RegHive::Hklm,
            r"SYSTEM\CurrentControlSet\Control\Terminal Server",
            "fDenyTSConnections",
            false,
        )
        .unwrap_or(1);
        let port = reg::read_dword(
            RegHive::Hklm,
            r"SYSTEM\CurrentControlSet\Control\Terminal Server\WinStations\RDP-Tcp",
            "PortNumber",
            false,
        )
        .unwrap_or(3389);
        (deny == 0, port)
    }
    #[cfg(not(windows))]
    {
        (false, 3389)
    }
}

fn load_wol_targets(store: &Store) -> Vec<WolTarget> {
    store
        .get_kv(WOL_TARGETS_KV)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<WolTarget>>(&raw).ok())
        .unwrap_or_default()
}

fn save_wol_targets(store: &Store, targets: &[WolTarget]) -> AppResult<()> {
    let raw = serde_json::to_string(targets)?;
    store.set_kv(WOL_TARGETS_KV, &raw)
}

fn classify_adapter_type(name: &str, desc: &str) -> String {
    let hay = format!("{name} {desc}").to_lowercase();
    if hay.contains("bluetooth") || name.contains("蓝牙") {
        "蓝牙网络".into()
    } else if hay.contains("wi-fi")
        || hay.contains("wifi")
        || hay.contains("wireless")
        || hay.contains("wlan")
        || name.contains("无线")
    {
        "无线网卡".into()
    } else if hay.contains("tap")
        || hay.contains("tun")
        || hay.contains("virtual")
        || hay.contains("hyper-v")
        || hay.contains("wsl")
        || hay.contains("vethernet")
        || hay.contains("vmware")
        || hay.contains("tailscale")
        || hay.contains("wireguard")
        || hay.contains("zerotier")
        || hay.contains("wintun")
        || hay.contains("verykuai")
    {
        "虚拟网卡".into()
    } else {
        "有线网卡".into()
    }
}

fn query_listening_ports() -> Vec<PortEntry> {
    // Pure Win32 ToolHelp32 PID->name map (~2 ms, 0 MB child RAM) running in parallel with `netstat -ano`.
    let (netstat_out, name_by_pid) = std::thread::scope(|s| {
        let h_procs = s.spawn(|| {
            crate::core::win_util::list_processes_basic(false)
                .into_iter()
                .map(|p| (p.pid, p.name))
                .collect::<HashMap<u32, String>>()
        });
        let ns = match run_hidden_oem("netstat.exe", &["-ano"]) {
            Ok(o) if o.code == 0 => o.stdout,
            _ => String::new(),
        };
        (ns, h_procs.join().unwrap_or_default())
    });
    if netstat_out.is_empty() {
        return vec![];
    }

    let mut path_cache: HashMap<u32, Option<String>> = HashMap::new();
    let mut entries = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for line in netstat_out.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 4 {
            continue;
        }
        let proto = cols[0].to_uppercase();
        if proto != "TCP" && proto != "UDP" {
            continue;
        }
        let (state, pid_str) = if proto == "TCP" {
            if cols.len() < 5 {
                continue;
            }
            if cols[3] != "LISTENING" {
                continue;
            }
            ("LISTENING".to_string(), cols[4])
        } else {
            ("UDP".to_string(), cols[3])
        };
        let Ok(pid) = pid_str.parse::<u32>() else {
            continue;
        };
        let local = cols[1];
        let Some(colon) = local.rfind(':') else {
            continue;
        };
        let Ok(port) = local[colon + 1..].parse::<u16>() else {
            continue;
        };
        let addr = local[..colon].to_string();
        if !seen.insert((proto.clone(), port, pid)) {
            continue;
        }
        let (pname, exe) = if pid == 0 {
            ("System Idle".into(), None)
        } else if pid == 4 {
            ("System".into(), None)
        } else {
            let nm = name_by_pid
                .get(&pid)
                .cloned()
                .unwrap_or_else(|| format!("PID {pid}"));
            let pt = path_cache
                .entry(pid)
                .or_insert_with(|| crate::core::win_util::query_process_exe_path(pid))
                .clone();
            (nm, pt)
        };
        let is_protected = pid <= 4
            || pid == std::process::id()
            || win_util::is_protected_process_name(&pname);

        entries.push(PortEntry {
            protocol: proto,
            local_addr: addr,
            local_port: port,
            state,
            pid,
            process_name: pname,
            exe_path: exe,
            is_protected,
        });
    }
    entries.sort_by(|a, b| a.local_port.cmp(&b.local_port).then(a.protocol.cmp(&b.protocol)));
    entries
}

pub fn get_network_snapshot(store: &Store, include_ports: bool) -> AppResult<NetworkSnapshot> {
    // Batch CIM queries ONCE outside the loop (eliminates N*4 roundtrips) and run ports/WOL/hosts concurrently.
    let script = r#"
$ipMap = @{}
Get-NetIPAddress -AddressFamily IPv4 -ErrorAction SilentlyContinue | ForEach-Object {
  $k = [uint32]$_.InterfaceIndex
  if (-not $ipMap.ContainsKey($k)) { $ipMap[$k] = [System.Collections.Generic.List[string]]::new() }
  $ipMap[$k].Add([string]$_.IPAddress)
}
$gwMap = @{}
Get-NetRoute -AddressFamily IPv4 -DestinationPrefix '0.0.0.0/0' -ErrorAction SilentlyContinue | ForEach-Object {
  $k = [uint32]$_.InterfaceIndex
  $nh = [string]$_.NextHop
  if ($nh -and $nh -ne '0.0.0.0') {
    if (-not $gwMap.ContainsKey($k)) { $gwMap[$k] = [System.Collections.Generic.List[string]]::new() }
    if (-not $gwMap[$k].Contains($nh)) { $gwMap[$k].Add($nh) }
  }
}
$dnsMap = @{}
Get-DnsClientServerAddress -AddressFamily IPv4 -ErrorAction SilentlyContinue | ForEach-Object {
  $dnsMap[[uint32]$_.InterfaceIndex] = @($_.ServerAddresses)
}
$advMap = @{}
try {
  Get-NetAdapterAdvancedProperty -RegistryKeyword '*WakeOnMagicPacket','WakeOnMagicPacketFromS5','*WakeOnPattern','*EEE' -ErrorAction SilentlyContinue | ForEach-Object {
    $n = [string]$_.Name
    if (-not $advMap.ContainsKey($n)) { $advMap[$n] = @{} }
    $advMap[$n][[string]$_.RegistryKeyword] = [string]$_.DisplayValue
  }
} catch {}
$adapters = @(Get-NetAdapter -IncludeHidden:$false -ErrorAction SilentlyContinue | ForEach-Object {
  $a = $_
  $idx = [uint32]$a.ifIndex
  $ips = if ($ipMap.ContainsKey($idx)) { @($ipMap[$idx]) } else { @() }
  $gws = if ($gwMap.ContainsKey($idx)) { @($gwMap[$idx]) } else { @() }
  $dns = if ($dnsMap.ContainsKey($idx)) { @($dnsMap[$idx]) } else { @() }
  $regPath = "HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\$($a.InterfaceGuid)"
  $staticNs = ''
  try { $staticNs = [string](Get-ItemPropertyValue -Path $regPath -Name NameServer -ErrorAction SilentlyContinue) } catch {}
  $props = if ($advMap.ContainsKey([string]$a.Name)) { $advMap[[string]$a.Name] } else { @{} }
  [pscustomobject]@{
    name = [string]$a.Name
    description = [string]$a.InterfaceDescription
    status = [string]$a.Status
    adminStatus = [string]$a.AdminStatus
    mac = [string]$a.MacAddress
    linkSpeed = [string]$a.LinkSpeed
    ifIndex = $idx
    ipv4 = $ips
    gateway = $gws
    dns = $dns
    dnsIsDhcp = [string]::IsNullOrWhiteSpace($staticNs)
    magicPacket = $props['*WakeOnMagicPacket']
    magicPacketS5 = $props['WakeOnMagicPacketFromS5']
    wakeOnPattern = $props['*WakeOnPattern']
    eee = $props['*EEE']
  }
})
$fwProfiles = @{}
Get-NetFirewallProfile -ErrorAction SilentlyContinue | ForEach-Object {
  $fwProfiles[$_.Name.ToLower()] = [bool]$_.Enabled
}
$fwRules = @(Get-NetFirewallRule -Name 'PCControl_*' -ErrorAction SilentlyContinue | ForEach-Object {
  $pf = $_ | Get-NetFirewallPortFilter -ErrorAction SilentlyContinue
  [pscustomobject]@{
    name = [string]$_.Name
    displayName = [string]$_.DisplayName
    enabled = ($_.Enabled.ToString() -eq 'True')
    protocol = if ($pf) { [string]$pf.Protocol } else { 'Any' }
    localPort = if ($pf) { (@($pf.LocalPort) -join ',') } else { 'Any' }
  }
})
$bt = @(Get-PnpDevice -Class Bluetooth -ErrorAction SilentlyContinue)
$btOk = @($bt | Where-Object { $_.Status -eq 'OK' }).Count
[pscustomobject]@{
  adapters = $adapters
  fwDomain = $fwProfiles['domain']
  fwPrivate = $fwProfiles['private']
  fwPublic = $fwProfiles['public']
  fwRules = $fwRules
  btTotal = $bt.Count
  btOk = $btOk
} | ConvertTo-Json -Compress -Depth 5
"#;

    let (armed_set, ps_res, ports, (hpath, raw_hosts, groups), (rdp_enabled, rdp_port)) =
        std::thread::scope(|s| {
            let h_wol = s.spawn(|| power::query_wake_device_lists().1);
            let h_ports = s.spawn(|| {
                if include_ports {
                    query_listening_ports()
                } else {
                    vec![]
                }
            });
            let h_ps = s.spawn(|| run_powershell_utf8(script));
            let hp = hosts_file_path();
            let raw = read_hosts_raw_and_decoded()
                .map(|(_, decoded)| decoded)
                .unwrap_or_default();
            let grp = parse_hosts_groups(&raw);
            let rdp = read_rdp_info();
            (
                h_wol.join().unwrap_or_default(),
                h_ps.join().unwrap_or_else(|_| Err(AppError::System("读取网络信息线程异常".into()))),
                h_ports.join().unwrap_or_default(),
                (hp, raw, grp),
                rdp,
            )
        });
    let out = ps_res?;
    let root: Value = if out.code == 0 && !out.stdout.trim().is_empty() {
        serde_json::from_str(out.stdout.trim()).unwrap_or(json!({}))
    } else {
        json!({})
    };

    let mut adapters = Vec::new();
    if let Some(arr) = root["adapters"].as_array() {
        for v in arr {
            let name = v["name"].as_str().unwrap_or("").to_string();
            let desc = v["description"].as_str().unwrap_or("").to_string();
            let status = v["status"].as_str().unwrap_or("Unknown").to_string();
            let admin = v["adminStatus"].as_str().unwrap_or("Up");
            let enabled = !status.eq_ignore_ascii_case("disabled")
                && !admin.eq_ignore_ascii_case("down");
            let wake_armed = armed_set.iter().any(|d| d.eq_ignore_ascii_case(&desc));
            adapters.push(NetAdapterInfo {
                friendly_type: classify_adapter_type(&name, &desc),
                name,
                description: desc,
                status,
                enabled,
                mac_address: v["mac"].as_str().unwrap_or("").to_string(),
                link_speed: v["linkSpeed"].as_str().unwrap_or("").to_string(),
                if_index: v["ifIndex"].as_u64().unwrap_or(0) as u32,
                ipv4: json_str_vec(&v["ipv4"]),
                gateway: json_str_vec(&v["gateway"]),
                dns_servers: json_str_vec(&v["dns"]),
                dns_is_dhcp: v["dnsIsDhcp"].as_bool().unwrap_or(true),
                wake_armed,
                magic_packet: v["magicPacket"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
                magic_packet_s5: v["magicPacketS5"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
                wake_on_pattern: v["wakeOnPattern"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
                eee: v["eee"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
            });
        }
    }
    adapters.sort_by(|a, b| {
        let up_a = if a.status.eq_ignore_ascii_case("up") { 0 } else { 1 };
        let up_b = if b.status.eq_ignore_ascii_case("up") { 0 } else { 1 };
        let t_ord = |t: &str| match t {
            "有线网卡" => 0,
            "无线网卡" => 1,
            "虚拟网卡" => 2,
            _ => 3,
        };
        up_a.cmp(&up_b)
            .then(t_ord(&a.friendly_type).cmp(&t_ord(&b.friendly_type)))
            .then(a.name.cmp(&b.name))
    });

    let managed_rules: Vec<FirewallRuleInfo> = root["fwRules"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|r| FirewallRuleInfo {
                    name: r["name"].as_str().unwrap_or("").to_string(),
                    display_name: r["displayName"].as_str().unwrap_or("").to_string(),
                    enabled: r["enabled"].as_bool().unwrap_or(true),
                    protocol: r["protocol"].as_str().unwrap_or("TCP").to_string(),
                    local_port: r["localPort"].as_str().unwrap_or("").to_string(),
                })
                .collect()
        })
        .unwrap_or_default();

    let bt_total = root["btTotal"].as_u64().unwrap_or(0) as usize;
    let bt_ok = root["btOk"].as_u64().unwrap_or(0) as usize;
    let bluetooth_status = if bt_total == 0 {
        "未检测到蓝牙适配器".into()
    } else if bt_ok > 0 {
        format!("已就绪（{bt_ok} 个活跃蓝牙节点）")
    } else {
        "蓝牙已关闭或未连接".into()
    };

    Ok(NetworkSnapshot {
        adapters,
        proxy: read_system_proxy(),
        hosts: HostsInfo {
            path: hpath.display().to_string(),
            raw_content: raw_hosts,
            groups,
        },
        ports,
        rdp_enabled,
        rdp_port,
        firewall: FirewallSummary {
            domain_enabled: root["fwDomain"].as_bool(),
            private_enabled: root["fwPrivate"].as_bool(),
            public_enabled: root["fwPublic"].as_bool(),
            managed_rules,
        },
        bluetooth_status,
        bluetooth_devices: bt_ok,
        wol_targets: load_wol_targets(store),
    })
}

fn json_str_vec(v: &Value) -> Vec<String> {
    match v {
        Value::Array(arr) => arr
            .iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect(),
        Value::String(s) if !s.is_empty() => vec![s.clone()],
        _ => vec![],
    }
}

fn validate_adapter_name(name: &str) -> AppResult<String> {
    let clean = name.trim();
    if clean.is_empty() || clean.len() > 128 || clean.chars().any(char::is_control) {
        return Err(AppError::InvalidInput("网卡名称不合法".into()));
    }
    Ok(clean.to_string())
}

#[derive(Debug, Clone)]
struct AdapterLiveState {
    enabled: bool,
    description: String,
    is_virtual_tun: bool,
    is_default_route: bool,
    ipv4_is_dhcp: bool,
    ipv4_dns: Vec<String>,
    ipv6_is_dhcp: bool,
    ipv6_dns: Vec<String>,
}

fn inspect_adapter_live(alias: &str) -> AppResult<AdapterLiveState> {
    let alias_expr = ps_utf8_expr(alias);
    let script = format!(
        r#"$alias = {alias_expr}
$a = Get-NetAdapter -Name $alias -ErrorAction Stop
$idx = [uint32]$a.ifIndex
$guid = [string]$a.InterfaceGuid
$defV4 = @(Get-NetRoute -InterfaceIndex $idx -AddressFamily IPv4 -DestinationPrefix '0.0.0.0/0' -ErrorAction SilentlyContinue | Where-Object {{ $_.NextHop -and $_.NextHop -ne '0.0.0.0' }})
$defV6 = @(Get-NetRoute -InterfaceIndex $idx -AddressFamily IPv6 -DestinationPrefix '::/0' -ErrorAction SilentlyContinue | Where-Object {{ $_.NextHop -and $_.NextHop -ne '::' }})
$v4Dns = @((Get-DnsClientServerAddress -InterfaceIndex $idx -AddressFamily IPv4 -ErrorAction SilentlyContinue).ServerAddresses)
$v6Dns = @((Get-DnsClientServerAddress -InterfaceIndex $idx -AddressFamily IPv6 -ErrorAction SilentlyContinue).ServerAddresses)
$v4Reg = ''
try {{ $v4Reg = [string](Get-ItemPropertyValue -Path "HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\$guid" -Name NameServer -ErrorAction SilentlyContinue) }} catch {{}}
$v6Reg = ''
try {{ $v6Reg = [string](Get-ItemPropertyValue -Path "HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip6\Parameters\Interfaces\$guid" -Name NameServer -ErrorAction SilentlyContinue) }} catch {{}}
[pscustomobject]@{{
  status = [string]$a.Status
  adminStatus = [string]$a.AdminStatus
  description = [string]$a.InterfaceDescription
  ifType = [uint32]$a.ifType
  hardwareInterface = [bool]$a.HardwareInterface
  isDefaultRoute = (($defV4.Count -gt 0) -or ($defV6.Count -gt 0))
  ipv4IsDhcp = [string]::IsNullOrWhiteSpace($v4Reg)
  ipv4Dns = $v4Dns
  ipv6IsDhcp = [string]::IsNullOrWhiteSpace($v6Reg)
  ipv6Dns = $v6Dns
}} | ConvertTo-Json -Compress -Depth 4"#
    );
    let out = run_powershell_utf8(&script)?;
    if out.code != 0 || out.stdout.trim().is_empty() {
        return Err(AppError::NotFound(format!(
            "未找到网卡「{alias}」或读取状态失败: {}",
            out.stderr.trim()
        )));
    }
    let v: Value = serde_json::from_str(out.stdout.trim())
        .map_err(|e| AppError::System(format!("解析网卡「{alias}」状态失败: {e}")))?;
    let status = v["status"].as_str().unwrap_or("Unknown");
    let admin = v["adminStatus"].as_str().unwrap_or("Up");
    let enabled = !status.eq_ignore_ascii_case("disabled") && !admin.eq_ignore_ascii_case("down");
    let description = v["description"].as_str().unwrap_or("").to_string();
    let if_type = v["ifType"].as_u64().unwrap_or(0) as u32;
    let is_hw = v["hardwareInterface"].as_bool().unwrap_or(true);
    let hay = format!("{alias} {description}").to_ascii_lowercase();
    let is_virtual_tun = win_util::is_virtual_adapter_meta(is_hw, if_type, &hay);
    Ok(AdapterLiveState {
        enabled,
        description,
        is_virtual_tun,
        is_default_route: v["isDefaultRoute"].as_bool().unwrap_or(false),
        ipv4_is_dhcp: v["ipv4IsDhcp"].as_bool().unwrap_or(true),
        ipv4_dns: json_str_vec(&v["ipv4Dns"]),
        ipv6_is_dhcp: v["ipv6IsDhcp"].as_bool().unwrap_or(true),
        ipv6_dns: json_str_vec(&v["ipv6Dns"]),
    })
}

#[derive(Debug, Clone)]
struct LiveFirewallRule {
    port: u16,
    protocol: String,
    display_name: String,
}

fn query_firewall_rule_live(name: &str) -> AppResult<Option<LiveFirewallRule>> {
    let name_expr = ps_utf8_expr(name);
    let script = format!(
        r#"$name = {name_expr}
$r = Get-NetFirewallRule -Name $name -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $r) {{ Write-Output 'null'; exit 0 }}
$pf = $r | Get-NetFirewallPortFilter -ErrorAction SilentlyContinue
[pscustomobject]@{{
  displayName = [string]$r.DisplayName
  protocol = if ($pf) {{ [string]$pf.Protocol }} else {{ 'TCP' }}
  localPort = if ($pf) {{ (@($pf.LocalPort) -join ',') }} else {{ '' }}
}} | ConvertTo-Json -Compress"#
    );
    let out = run_powershell_utf8(&script)?;
    if out.code != 0 {
        return Err(AppError::System(format!(
            "读取防火墙规则「{name}」当前状态失败: {}",
            out.stderr.trim()
        )));
    }
    let trimmed = out.stdout.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Ok(None);
    }
    let v: Value = serde_json::from_str(trimmed)
        .map_err(|e| AppError::System(format!("解析防火墙规则状态失败: {e}")))?;
    let port = v["localPort"]
        .as_str()
        .and_then(|s| s.split(',').next())
        .and_then(|s| s.trim().parse::<u16>().ok())
        .unwrap_or(0);
    let protocol = v["protocol"].as_str().unwrap_or("TCP").to_uppercase();
    let display_name = v["displayName"].as_str().unwrap_or("").to_string();
    Ok(Some(LiveFirewallRule {
        port,
        protocol,
        display_name,
    }))
}

fn query_nic_wol_prop_live(alias: &str, keyword: &str) -> AppResult<String> {
    let alias_expr = ps_utf8_expr(alias);
    let kw_expr = ps_utf8_expr(keyword);
    let script = format!(
        r#"$alias = {alias_expr}
$kw = {kw_expr}
$p = Get-NetAdapterAdvancedProperty -Name $alias -RegistryKeyword $kw -ErrorAction Stop | Select-Object -First 1
$rv = @($p.RegistryValue)[0]
[pscustomobject]@{{ registryValue = [string]$rv; displayValue = [string]$p.DisplayValue }} | ConvertTo-Json -Compress"#
    );
    let out = run_powershell_utf8(&script)?;
    if out.code != 0 || out.stdout.trim().is_empty() {
        return Err(AppError::NotFound(format!(
            "读取网卡「{alias}」属性 {keyword} 失败: {}",
            out.stderr.trim()
        )));
    }
    let v: Value = serde_json::from_str(out.stdout.trim())
        .map_err(|e| AppError::System(format!("解析网卡属性状态失败: {e}")))?;
    let rv = v["registryValue"].as_str().unwrap_or("").trim().to_string();
    if rv.is_empty() {
        return Err(AppError::System(format!(
            "网卡「{alias}」属性 {keyword} 当前注册表值为空"
        )));
    }
    Ok(rv)
}

// ==================== Direct Elevated Implementations ====================

pub fn net_adapter_toggle_direct(name: &str, enabled: bool) -> AppResult<Value> {
    let clean = validate_adapter_name(name)?;
    let name_expr = ps_utf8_expr(&clean);
    let cmd = if enabled {
        format!("$n = {name_expr}; Enable-NetAdapter -Name $n -Confirm:$false")
    } else {
        format!("$n = {name_expr}; Disable-NetAdapter -Name $n -Confirm:$false")
    };
    let out = run_powershell_utf8(&cmd)?;
    if out.code != 0 {
        return Err(AppError::System(format!(
            "{}网卡「{clean}」失败: {}",
            if enabled { "启用" } else { "禁用" },
            out.stderr.trim()
        )));
    }
    Ok(json!({ "name": clean, "enabled": enabled }))
}

pub fn net_dns_set_direct(interface_alias: &str, mode: &str, servers: &[String]) -> AppResult<Value> {
    let clean = validate_adapter_name(interface_alias)?;
    let alias_expr = ps_utf8_expr(&clean);
    let script = if mode == "dhcp" {
        // Reset IPv4 DNS to DHCP while preserving any existing static IPv6 DNS configuration.
        format!(
            r#"$alias = {alias_expr}
$nic = Get-NetAdapter -Name $alias -ErrorAction Stop
$v6Before = @((Get-DnsClientServerAddress -InterfaceIndex $nic.ifIndex -AddressFamily IPv6 -ErrorAction SilentlyContinue).ServerAddresses)
$v6Reg = ''
try {{ $v6Reg = [string](Get-ItemPropertyValue -Path "HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip6\Parameters\Interfaces\$($nic.InterfaceGuid)" -Name NameServer -ErrorAction SilentlyContinue) }} catch {{}}
Set-DnsClientServerAddress -InterfaceAlias $alias -ResetServerAddresses -ErrorAction Stop
if (-not [string]::IsNullOrWhiteSpace($v6Reg) -and $v6Before.Count -gt 0) {{
  Set-DnsClientServerAddress -InterfaceAlias $alias -ServerAddresses $v6Before -ErrorAction Stop
}}"#
        )
    } else if mode == "static" {
        if servers.is_empty() || servers.len() > 8 {
            return Err(AppError::InvalidInput("请提供 1 到 8 个合法 DNS 地址".into()));
        }
        let mut validated = Vec::with_capacity(servers.len());
        for s in servers {
            let ip: IpAddr = s
                .trim()
                .parse()
                .map_err(|_| AppError::InvalidInput(format!("非法 DNS 地址: {s}")))?;
            validated.push(format!("'{ip}'"));
        }
        format!(
            "$alias = {alias_expr}; Set-DnsClientServerAddress -InterfaceAlias $alias -ServerAddresses @({}) -ErrorAction Stop",
            validated.join(",")
        )
    } else if let Some(rest) = mode.strip_prefix("restore:") {
        // Dual-stack rollback format: `restore:<v4mode>:<v6mode>` where each mode is `dhcp` or `static`.
        let mut parts = rest.split(':');
        let v4_mode = parts.next().unwrap_or("dhcp");
        let v6_mode = parts.next().unwrap_or("dhcp");
        if !matches!(v4_mode, "dhcp" | "static") || !matches!(v6_mode, "dhcp" | "static") {
            return Err(AppError::InvalidInput(format!("非法 DNS 还原模式: {mode}")));
        }
        let mut restore_addrs = Vec::new();
        for s in servers {
            let ip: IpAddr = s
                .trim()
                .parse()
                .map_err(|_| AppError::InvalidInput(format!("非法 DNS 地址: {s}")))?;
            match ip {
                IpAddr::V4(_) if v4_mode == "static" => restore_addrs.push(format!("'{ip}'")),
                IpAddr::V6(_) if v6_mode == "static" => restore_addrs.push(format!("'{ip}'")),
                _ => {}
            }
        }
        if restore_addrs.is_empty() {
            format!(
                "$alias = {alias_expr}; Set-DnsClientServerAddress -InterfaceAlias $alias -ResetServerAddresses -ErrorAction Stop"
            )
        } else {
            format!(
                "$alias = {alias_expr}; \
                 Set-DnsClientServerAddress -InterfaceAlias $alias -ResetServerAddresses -ErrorAction Stop; \
                 Set-DnsClientServerAddress -InterfaceAlias $alias -ServerAddresses @({}) -ErrorAction Stop",
                restore_addrs.join(",")
            )
        }
    } else {
        return Err(AppError::InvalidInput(format!("不支持的 DNS 模式: {mode}")));
    };

    let out = run_powershell_utf8(&script)?;
    if out.code != 0 {
        return Err(AppError::System(format!(
            "修改网卡「{clean}」DNS 失败: {}",
            out.stderr.trim()
        )));
    }
    let _ = run_hidden_oem("ipconfig.exe", &["/flushdns"]);
    Ok(json!({ "interfaceAlias": clean, "mode": mode, "servers": servers }))
}

pub fn net_hosts_write_direct(content: &str) -> AppResult<Value> {
    let p = hosts_file_path();
    if let Some(raw_hex) = content.strip_prefix(HOSTS_RAW_HEX_PREFIX) {
        let bytes = win_util::hex_to_bytes(raw_hex)?;
        if bytes.len() > MAX_HOSTS_BYTES {
            return Err(AppError::InvalidInput("hosts 备份文件超过 1 MiB 大小限制".into()));
        }
        win_util::atomic_write_bytes(&p, &bytes)?;
        let _ = run_hidden_oem("ipconfig.exe", &["/flushdns"]);
        return Ok(json!({ "bytes": bytes.len(), "path": p.display().to_string(), "rawRestored": true }));
    }
    validate_hosts_raw_content(content)?;
    win_util::atomic_write_str(&p, content)?;
    let _ = run_hidden_oem("ipconfig.exe", &["/flushdns"]);
    Ok(json!({ "bytes": content.len(), "path": p.display().to_string() }))
}

/// Terminates a non-protected process directly via `OpenProcess` + `TerminateProcess`,
/// failing closed if the PID cannot be resolved and verifying process name + creation time
/// on the open handle to eliminate PID-reuse TOCTOU races.
pub fn kill_process_verified_direct(
    pid: u32,
    expected_name: Option<&str>,
    expected_create_time: Option<u64>,
) -> AppResult<Value> {
    if pid <= 4 || pid == std::process::id() {
        return Err(AppError::InvalidInput("禁止结束关键系统进程或本程序自身".into()));
    }
    // Fail closed if PID lookup misses (never blindly terminate an unidentified process).
    let live = win_util::list_processes_basic(false)
        .into_iter()
        .find(|x| x.pid == pid)
        .ok_or_else(|| AppError::NotFound(format!("未找到进程 PID {pid}（可能已退出）")))?;
    if win_util::is_protected_process_name(&live.name) {
        return Err(AppError::InvalidInput(format!(
            "进程 {} (PID {pid}) 为受保护的系统核心进程，禁止结束",
            live.name
        )));
    }
    if let Some(exp) = expected_name.map(str::trim).filter(|s| !s.is_empty()) {
        if !live.name.eq_ignore_ascii_case(exp) {
            return Err(AppError::InvalidInput(format!(
                "PID {pid} 当前对应进程（{}）与目标（{exp}）不符，可能发生 PID 复用，已中止结束",
                live.name
            )));
        }
    }

    #[cfg(windows)]
    {
        use windows::core::PWSTR;
        use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, FILETIME};
        use windows::Win32::System::Threading::{
            GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
            PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
        };

        let handle = match unsafe {
            OpenProcess(
                PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                pid,
            )
        } {
            Ok(h) => h,
            Err(e) => {
                let code = e.code().0 as u32 & 0xFFFF;
                if code == ERROR_ACCESS_DENIED.0 && !crate::core::system_info::is_current_process_elevated() {
                    return Err(AppError::ElevationRequired(format!(
                        "结束进程 {} (PID {pid}) 需要管理员权限",
                        live.name
                    )));
                }
                return Err(AppError::System(format!(
                    "无法打开进程 {} (PID {pid}) 句柄: {e}",
                    live.name
                )));
            }
        };

        struct HandleGuard(windows::Win32::Foundation::HANDLE);
        impl Drop for HandleGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
        let guard = HandleGuard(handle);

        // Re-verify process creation timestamp directly on the open handle (zero TOCTOU).
        if let Some(exp_ct) = expected_create_time {
            let mut creation = FILETIME::default();
            let mut exit = FILETIME::default();
            let mut kernel = FILETIME::default();
            let mut user = FILETIME::default();
            let ok = unsafe {
                GetProcessTimes(guard.0, &mut creation, &mut exit, &mut kernel, &mut user)
            }
            .is_ok();
            if !ok {
                return Err(AppError::System(format!(
                    "校验进程 PID {pid} 创建时间失败，已中止结束"
                )));
            }
            let actual_ct =
                ((creation.dwHighDateTime as u64) << 32) | (creation.dwLowDateTime as u64);
            if actual_ct != exp_ct {
                return Err(AppError::InvalidInput(format!(
                    "PID {pid} 的进程创建时间已变化（发生 PID 复用），已中止结束"
                )));
            }
        }

        // Re-verify image filename directly on the open handle against protected list.
        let mut img_buf = vec![0u16; 512];
        let mut img_len = img_buf.len() as u32;
        if unsafe {
            QueryFullProcessImageNameW(
                guard.0,
                PROCESS_NAME_WIN32,
                PWSTR(img_buf.as_mut_ptr()),
                &mut img_len,
            )
        }
        .is_ok()
            && img_len > 0
        {
            let full = String::from_utf16_lossy(&img_buf[..img_len as usize]);
            if let Some(fname) = std::path::Path::new(&full)
                .file_name()
                .and_then(|s| s.to_str())
            {
                if win_util::is_protected_process_name(fname) {
                    return Err(AppError::InvalidInput(format!(
                        "进程 {fname} (PID {pid}) 为受保护的系统核心进程，禁止结束"
                    )));
                }
                if let Some(exp) = expected_name.map(str::trim).filter(|s| !s.is_empty()) {
                    if !fname.eq_ignore_ascii_case(exp) {
                        return Err(AppError::InvalidInput(format!(
                            "PID {pid} 句柄镜像名（{fname}）与预期（{exp}）不符，已中止结束"
                        )));
                    }
                }
            }
        }

        unsafe { TerminateProcess(guard.0, 1) }.map_err(|e| {
            AppError::System(format!("结束进程 {} (PID {pid}) 失败: {e}", live.name))
        })?;
        Ok(json!({ "pid": pid, "processName": live.name, "killed": true }))
    }
    #[cfg(not(windows))]
    {
        let _ = expected_create_time;
        Err(AppError::System("仅支持 Windows".into()))
    }
}

pub fn kill_process_direct(pid: u32) -> AppResult<Value> {
    kill_process_verified_direct(pid, None, None)
}

pub fn set_rdp_enabled_direct(enabled: bool) -> AppResult<Value> {
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        let sub = r"SYSTEM\CurrentControlSet\Control\Terminal Server";
        let prev_deny = reg::read_dword(RegHive::Hklm, sub, "fDenyTSConnections", false);
        reg::write_dword(
            RegHive::Hklm,
            sub,
            "fDenyTSConnections",
            if enabled { 0 } else { 1 },
            false,
        )?;
        // Locale-independent built-in Windows Firewall resource group for Remote Desktop.
        let fw_cmd = if enabled {
            "Enable-NetFirewallRule -Group '@FirewallAPI.dll,-28752' -ErrorAction Stop"
        } else {
            "Disable-NetFirewallRule -Group '@FirewallAPI.dll,-28752' -ErrorAction Stop"
        };
        let fw_res = run_powershell_utf8(fw_cmd);
        let fw_failed = match &fw_res {
            Ok(out) => out.code != 0,
            Err(_) => true,
        };
        if fw_failed {
            // Roll back fDenyTSConnections so RDP registry and firewall state never diverge.
            if let Some(old_val) = prev_deny {
                let _ = reg::write_dword(RegHive::Hklm, sub, "fDenyTSConnections", old_val, false);
            } else {
                let _ = reg::delete_value(RegHive::Hklm, sub, "fDenyTSConnections", false);
            }
            let detail = match fw_res {
                Ok(out) => out.stderr.trim().to_string(),
                Err(e) => e.to_string(),
            };
            return Err(AppError::System(format!(
                "切换远程桌面防火墙规则失败，已自动回滚 fDenyTSConnections: {detail}"
            )));
        }
        Ok(json!({ "rdpEnabled": enabled }))
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Err(AppError::System("仅支持 Windows".into()))
    }
}

pub fn firewall_quick_rule_direct(
    name: &str,
    port: u16,
    protocol: &str,
    action: &str,
) -> AppResult<Value> {
    let clean_name = name.trim();
    if !clean_name.starts_with("PCControl_")
        || clean_name.len() > 80
        || !clean_name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        return Err(AppError::InvalidInput(
            "防火墙规则名必须以 PCControl_ 开头且仅含字母数字/下划线/短横线".into(),
        ));
    }
    let name_expr = ps_utf8_expr(clean_name);
    match action {
        "allow" => {
            if port == 0 {
                return Err(AppError::InvalidInput("端口号必须在 1–65535 之间".into()));
            }
            let proto = match protocol.to_uppercase().as_str() {
                "TCP" => "TCP",
                "UDP" => "UDP",
                _ => return Err(AppError::InvalidInput("协议仅支持 TCP 或 UDP".into())),
            };
            let disp = format!("WinDeck 放行 {proto} {port} ({clean_name})");
            let disp_expr = ps_utf8_expr(&disp);
            // Update existing rule atomically in place; if recreating is needed, restore prior rule on error.
            let ps = format!(
                r#"$name = {name_expr}
$disp = {disp_expr}
$existing = Get-NetFirewallRule -Name $name -ErrorAction SilentlyContinue | Select-Object -First 1
if ($existing) {{
  $oldDisp = [string]$existing.DisplayName
  $oldPf = $existing | Get-NetFirewallPortFilter -ErrorAction SilentlyContinue
  $oldProto = if ($oldPf) {{ [string]$oldPf.Protocol }} else {{ 'Any' }}
  $oldPort = if ($oldPf) {{ @($oldPf.LocalPort) }} else {{ @('Any') }}
  try {{
    Set-NetFirewallRule -Name $name -DisplayName $disp -Direction Inbound -Action Allow -Enabled True -ErrorAction Stop | Out-Null
    $existing | Get-NetFirewallPortFilter -ErrorAction Stop | Set-NetFirewallPortFilter -Protocol {proto} -LocalPort {port} -ErrorAction Stop | Out-Null
  }} catch {{
    try {{
      Remove-NetFirewallRule -Name $name -ErrorAction SilentlyContinue
      New-NetFirewallRule -Name $name -DisplayName $disp -Direction Inbound -Action Allow -Protocol {proto} -LocalPort {port} -ErrorAction Stop | Out-Null
    }} catch {{
      $err = $_
      if (-not (Get-NetFirewallRule -Name $name -ErrorAction SilentlyContinue)) {{
        try {{
          New-NetFirewallRule -Name $name -DisplayName $oldDisp -Direction Inbound -Action Allow -Protocol $oldProto -LocalPort $oldPort -ErrorAction SilentlyContinue | Out-Null
        }} catch {{}}
      }}
      throw $err
    }}
  }}
}} else {{
  New-NetFirewallRule -Name $name -DisplayName $disp -Direction Inbound -Action Allow -Protocol {proto} -LocalPort {port} -ErrorAction Stop | Out-Null
}}"#
            );
            let out = run_powershell_utf8(&ps)?;
            if out.code != 0 {
                return Err(AppError::System(format!(
                    "添加防火墙规则失败: {}",
                    out.stderr.trim()
                )));
            }
            Ok(json!({ "name": clean_name, "port": port, "protocol": proto, "action": "allow" }))
        }
        "remove" => {
            let ps = format!("$name = {name_expr}; Remove-NetFirewallRule -Name $name -ErrorAction SilentlyContinue");
            let out = run_powershell_utf8(&ps)?;
            if out.code != 0 {
                return Err(AppError::System(format!(
                    "移除防火墙规则失败: {}",
                    out.stderr.trim()
                )));
            }
            Ok(json!({ "name": clean_name, "action": "remove" }))
        }
        _ => Err(AppError::InvalidInput(format!("不支持的防火墙操作: {action}"))),
    }
}

pub fn set_nic_wol_property_direct(
    interface_alias: &str,
    keyword: &str,
    value: &str,
) -> AppResult<Value> {
    let clean = validate_adapter_name(interface_alias)?;
    if !ALLOWED_WOL_KEYWORDS.contains(&keyword) {
        return Err(AppError::InvalidInput(format!(
            "不允许修改的网卡高级属性: {keyword}"
        )));
    }
    if value != "0" && value != "1" {
        return Err(AppError::InvalidInput("属性值仅允许 0（关闭）或 1（开启）".into()));
    }
    let name_expr = ps_utf8_expr(&clean);
    let kw_expr = ps_utf8_expr(keyword);
    let ps = format!(
        "$n = {name_expr}; $kw = {kw_expr}; Set-NetAdapterAdvancedProperty -Name $n -RegistryKeyword $kw -RegistryValue '{value}' -ErrorAction Stop"
    );
    let out = run_powershell_utf8(&ps)?;
    if out.code != 0 {
        return Err(AppError::System(format!(
            "修改网卡属性 {keyword} 失败: {}",
            out.stderr.trim()
        )));
    }
    Ok(json!({ "interfaceAlias": clean, "keyword": keyword, "value": value }))
}

// ==================== Action Handlers ====================

pub struct NetAdapterToggleAction;
impl ActionHandler for NetAdapterToggleAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "network.adapter.toggle".into(),
            module: "network".into(),
            title: "启用 / 禁用网络适配器".into(),
            description: "开关指定有线、无线或虚拟网卡（支持一键回滚，内置 TUN/VPN 与默认路由保护）".into(),
            risk: RiskLevel::High,
            requires_elevation: true,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let name = validate_adapter_name(input["name"].as_str().unwrap_or(""))?;
        let enabled = input["enabled"]
            .as_bool()
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled".into()))?;
        let allow_virtual = input["allowVirtual"].as_bool().unwrap_or(false);
        let live = inspect_adapter_live(&name)?;
        if !enabled && live.enabled && live.is_virtual_tun && !allow_virtual {
            return Err(AppError::InvalidInput(format!(
                "检测到「{name}」为活跃虚拟/TUN/VPN 网卡（{}），直接禁用可能导致代理断网或路由异常；请在对应软件中断开，或二次确认后再禁用",
                live.description
            )));
        }
        let summary = if !enabled && live.is_default_route {
            format!("⚠️ 禁用当前默认上网网卡「{name}」（将立即断开网络连接）")
        } else {
            format!("{}网卡「{name}」", if enabled { "启用" } else { "禁用" })
        };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary,
            risk: RiskLevel::High,
            requires_elevation: true,
            changed: live.enabled != enabled,
            before: json!({
                "name": name,
                "enabled": live.enabled,
                "isVirtualTun": live.is_virtual_tun,
                "isDefaultRoute": live.is_default_route,
            }),
            after: json!({ "name": name, "enabled": enabled }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let name = validate_adapter_name(input["name"].as_str().unwrap_or(""))?;
        let enabled = input["enabled"].as_bool().unwrap_or(true);
        ctx.elevated.execute(ElevatedCommand::NetAdapterToggle {
            name: name.clone(),
            enabled,
        })?;
        Ok((
            format!("已{}网卡「{name}」", if enabled { "启用" } else { "禁用" }),
            json!({ "name": name, "enabled": enabled }),
            true,
        ))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let name = validate_adapter_name(snap["name"].as_str().unwrap_or(""))?;
        let prev = snap["enabled"].as_bool().unwrap_or(true);
        ctx.elevated.execute(ElevatedCommand::NetAdapterToggle {
            name: name.clone(),
            enabled: prev,
        })?;
        Ok((
            format!("已恢复网卡「{name}」为{}", if prev { "启用" } else { "禁用" }),
            json!({ "name": name, "enabled": prev }),
            true,
        ))
    }
}

pub struct NetDnsSetAction;
impl ActionHandler for NetDnsSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "network.dns.set".into(),
            module: "network".into(),
            title: "切换网卡 DNS 服务器".into(),
            description: "将网卡 DNS 切换为自动 (DHCP) 或静态 DNS（快照并完整还原 IPv4 + IPv6 DNS，保护活跃 TUN/VPN 网卡）".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let alias = validate_adapter_name(input["interfaceAlias"].as_str().unwrap_or(""))?;
        let mode = input["mode"].as_str().unwrap_or("dhcp").to_string();
        let allow_virtual = input["allowVirtual"].as_bool().unwrap_or(false);
        let servers: Vec<String> = input["servers"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        if mode == "static" {
            if servers.is_empty() || servers.len() > 8 {
                return Err(AppError::InvalidInput("静态 DNS 需提供 1 到 8 个合法 IP 地址".into()));
            }
            for s in &servers {
                let _: IpAddr = s
                    .parse()
                    .map_err(|_| AppError::InvalidInput(format!("非法 DNS 地址: {s}")))?;
            }
        } else if mode != "dhcp" {
            return Err(AppError::InvalidInput(format!("不支持的 DNS 模式: {mode}")));
        }

        let live = inspect_adapter_live(&alias)?;
        if live.enabled && live.is_virtual_tun && !allow_virtual {
            return Err(AppError::InvalidInput(format!(
                "检测到「{alias}」为活跃虚拟/TUN/VPN 网卡（{}），直接修改其 DNS 会破坏代理 Fake-IP/隧道解析；请改为修改物理网卡或二次确认后再操作",
                live.description
            )));
        }

        let prev_v4_mode = if live.ipv4_is_dhcp { "dhcp" } else { "static" };
        let prev_v6_mode = if live.ipv6_is_dhcp { "dhcp" } else { "static" };
        let changed = prev_v4_mode != mode || (mode == "static" && live.ipv4_dns != servers);
        let label = if mode == "dhcp" {
            "自动获取 (DHCP)".into()
        } else {
            servers.join(", ")
        };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("网卡「{alias}」DNS 设为 {label}"),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            changed,
            before: json!({
                "interfaceAlias": alias,
                "mode": prev_v4_mode,
                "servers": live.ipv4_dns,
                "ipv4Mode": prev_v4_mode,
                "ipv4Servers": live.ipv4_dns,
                "ipv6Mode": prev_v6_mode,
                "ipv6Servers": live.ipv6_dns,
            }),
            after: json!({ "interfaceAlias": alias, "mode": mode, "servers": servers }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let alias = validate_adapter_name(input["interfaceAlias"].as_str().unwrap_or(""))?;
        let mode = input["mode"].as_str().unwrap_or("dhcp").to_string();
        let servers = json_str_vec(&input["servers"]);
        ctx.elevated.execute(ElevatedCommand::NetDnsSet {
            interface_alias: alias.clone(),
            mode: mode.clone(),
            servers: servers.clone(),
        })?;
        let desc = if mode == "dhcp" {
            "自动获取 (DHCP)".into()
        } else {
            servers.join(" / ")
        };
        Ok((
            format!("已将「{alias}」DNS 切换为 {desc} 并刷新缓存"),
            json!({ "interfaceAlias": alias, "mode": mode, "servers": servers }),
            true,
        ))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let alias = validate_adapter_name(snap["interfaceAlias"].as_str().unwrap_or(""))?;
        let v4_mode = snap["ipv4Mode"]
            .as_str()
            .or_else(|| snap["mode"].as_str())
            .unwrap_or("dhcp");
        let v6_mode = snap["ipv6Mode"].as_str().unwrap_or("dhcp");
        let v4_servers = if snap.get("ipv4Servers").is_some() {
            json_str_vec(&snap["ipv4Servers"])
        } else {
            json_str_vec(&snap["servers"])
        };
        let v6_servers = json_str_vec(&snap["ipv6Servers"]);

        let eff_v4 = if v4_mode == "static" && !v4_servers.is_empty() {
            "static"
        } else {
            "dhcp"
        };
        let eff_v6 = if v6_mode == "static" && !v6_servers.is_empty() {
            "static"
        } else {
            "dhcp"
        };
        let mut combined = Vec::new();
        if eff_v4 == "static" {
            combined.extend(v4_servers.clone());
        }
        if eff_v6 == "static" {
            combined.extend(v6_servers.clone());
        }
        let restore_mode = format!("restore:{eff_v4}:{eff_v6}");
        ctx.elevated.execute(ElevatedCommand::NetDnsSet {
            interface_alias: alias.clone(),
            mode: restore_mode,
            servers: combined,
        })?;
        Ok((
            format!("已完整还原网卡「{alias}」的 IPv4/IPv6 DNS 设置"),
            json!({
                "interfaceAlias": alias,
                "ipv4Mode": eff_v4,
                "ipv4Servers": v4_servers,
                "ipv6Mode": eff_v6,
                "ipv6Servers": v6_servers,
            }),
            true,
        ))
    }
}

pub struct NetDnsFlushAction;
impl ActionHandler for NetDnsFlushAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "network.dns.flush".into(),
            module: "network".into(),
            title: "刷新 DNS 解析缓存".into(),
            description: "清空 Windows 本地 DNS 缓存，解决网页打不开或域名解析过期".into(),
            risk: RiskLevel::Safe,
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
            summary: "执行 ipconfig /flushdns 清空本地 DNS 缓存".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed: true,
            before: json!({}),
            after: json!({ "flushed": true }),
        })
    }
    fn apply(&self, _input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let out = run_hidden_oem("ipconfig.exe", &["/flushdns"])?;
        if out.code != 0 {
            return Err(AppError::System(format!("刷新 DNS 缓存失败: {}", out.stderr.trim())));
        }
        Ok(("已清空本机 DNS 解析缓存".into(), json!({ "flushed": true }), false))
    }
}

pub struct NetProxySetAction;
impl ActionHandler for NetProxySetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "network.proxy.set".into(),
            module: "network".into(),
            title: "设置系统代理".into(),
            description: "开关当前用户的 Windows HTTP/HTTPS 系统代理及地址（免管理员）".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(serde_json::to_value(read_system_proxy())?)
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let cur = read_system_proxy();
        let enabled = input["enabled"].as_bool().unwrap_or(cur.enabled);
        let server = input["server"]
            .as_str()
            .unwrap_or(&cur.server)
            .trim()
            .to_string();
        let override_list = input["overrideList"]
            .as_str()
            .unwrap_or(&cur.override_list)
            .trim()
            .to_string();
        if enabled && server.is_empty() {
            return Err(AppError::InvalidInput("开启系统代理前请填写代理地址（如 127.0.0.1:7890）".into()));
        }
        let next = SystemProxyInfo {
            enabled,
            server,
            override_list,
        };
        let changed = cur.enabled != next.enabled
            || cur.server != next.server
            || cur.override_list != next.override_list;
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: if next.enabled {
                format!("开启系统代理：{}", next.server)
            } else {
                "关闭系统代理".into()
            },
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed,
            before: serde_json::to_value(&cur)?,
            after: serde_json::to_value(&next)?,
        })
    }
    fn apply(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let cur = read_system_proxy();
        let enabled = input["enabled"].as_bool().unwrap_or(cur.enabled);
        let server = input["server"].as_str().unwrap_or(&cur.server).trim().to_string();
        let override_list = input["overrideList"]
            .as_str()
            .unwrap_or(&cur.override_list)
            .trim()
            .to_string();
        write_system_proxy(enabled, &server, &override_list)?;
        let msg = if enabled {
            format!("已开启系统代理（{server}）")
        } else {
            "已关闭系统代理".into()
        };
        Ok((
            msg,
            serde_json::to_value(SystemProxyInfo {
                enabled,
                server,
                override_list,
            })?,
            false,
        ))
    }
    fn rollback(&self, snap: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let prev: SystemProxyInfo = serde_json::from_value(snap.clone())?;
        write_system_proxy(prev.enabled, &prev.server, &prev.override_list)?;
        Ok(("已还原系统代理设置".into(), snap.clone(), false))
    }
}

#[cfg(windows)]
fn notify_wininet_proxy_changed() {
    use std::ffi::c_void;
    use windows::core::{PCSTR, PCWSTR};
    use windows::Win32::Foundation::FreeLibrary;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    const INTERNET_OPTION_REFRESH: u32 = 37;
    const INTERNET_OPTION_SETTINGS_CHANGED: u32 = 39;

    type FnInternetSetOptionW = unsafe extern "system" fn(*mut c_void, u32, *mut c_void, u32) -> i32;
    let dll = win_util::to_wide("wininet.dll");
    unsafe {
        if let Ok(hmod) = LoadLibraryW(PCWSTR(dll.as_ptr())) {
            if let Some(proc) = GetProcAddress(hmod, PCSTR(b"InternetSetOptionW\0".as_ptr())) {
                let set_opt: FnInternetSetOptionW =
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, FnInternetSetOptionW>(
                        proc,
                    );
                let _ = set_opt(std::ptr::null_mut(), INTERNET_OPTION_SETTINGS_CHANGED, std::ptr::null_mut(), 0);
                let _ = set_opt(std::ptr::null_mut(), INTERNET_OPTION_REFRESH, std::ptr::null_mut(), 0);
            }
            let _ = FreeLibrary(hmod);
        }
    }
}

fn write_system_proxy(enabled: bool, server: &str, override_list: &str) -> AppResult<()> {
    #[cfg(windows)]
    {
        use crate::core::win_util::reg;
        let sub = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
        let prev_server = reg::read_string(RegHive::Hkcu, sub, "ProxyServer", false);
        let prev_override = reg::read_string(RegHive::Hkcu, sub, "ProxyOverride", false);

        let restore_str = |name: &str, prev: Option<(String, bool)>| {
            match prev {
                Some((v, exp)) => {
                    let _ = reg::write_string(RegHive::Hkcu, sub, name, &v, exp, false);
                }
                None => {
                    let _ = reg::delete_value(RegHive::Hkcu, sub, name, false);
                }
            }
        };

        // Write ProxyServer and ProxyOverride BEFORE ProxyEnable so WinINet readers never see
        // an enabled flag pointing to stale/partial proxy settings.
        if server.is_empty() {
            reg::delete_value(RegHive::Hkcu, sub, "ProxyServer", false)?;
        } else {
            reg::write_string(RegHive::Hkcu, sub, "ProxyServer", server, false, false)?;
        }

        let ovr_res = if override_list.is_empty() {
            reg::delete_value(RegHive::Hkcu, sub, "ProxyOverride", false)
        } else {
            reg::write_string(RegHive::Hkcu, sub, "ProxyOverride", override_list, false, false)
        };
        if let Err(e) = ovr_res {
            restore_str("ProxyServer", prev_server);
            return Err(e);
        }

        if let Err(e) = reg::write_dword(
            RegHive::Hkcu,
            sub,
            "ProxyEnable",
            if enabled { 1 } else { 0 },
            false,
        ) {
            restore_str("ProxyServer", prev_server);
            restore_str("ProxyOverride", prev_override);
            return Err(e);
        }

        notify_wininet_proxy_changed();
        win_util::broadcast_setting_change("Internet Settings");
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (enabled, server, override_list);
        Err(AppError::System("仅支持 Windows".into()))
    }
}

pub struct NetHostsSaveAction;
impl ActionHandler for NetHostsSaveAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "network.hosts.save".into(),
            module: "network".into(),
            title: "保存 Hosts 文件".into(),
            description: "完整备份原始 hosts 字节（兼容 GBK/UTF-8，自动保留 Docker/WSL/注释）后写入新规则并刷新 DNS 缓存".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        let (raw_bytes, decoded) = read_hosts_raw_and_decoded()?;
        Ok(json!({
            "content": decoded,
            "rawBytesHex": win_util::bytes_to_hex(&raw_bytes),
        }))
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let (raw_bytes, before_decoded) = read_hosts_raw_and_decoded()?;
        let next = if let Some(raw) = input["rawContent"].as_str() {
            validate_hosts_raw_content(raw)?;
            raw.to_string()
        } else if let Ok(groups) = serde_json::from_value::<Vec<HostsGroup>>(input["groups"].clone()) {
            render_hosts_groups_preserving(&before_decoded, &groups)?
        } else {
            return Err(AppError::InvalidInput("缺少 rawContent 或 groups".into()));
        };
        if next.len() > MAX_HOSTS_BYTES {
            return Err(AppError::InvalidInput("hosts 内容超过 1 MiB 限制".into()));
        }
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("更新 hosts 文件（{} → {} 字节）", raw_bytes.len(), next.len()),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            changed: before_decoded != next,
            before: json!({
                "content": before_decoded,
                "rawBytesHex": win_util::bytes_to_hex(&raw_bytes),
            }),
            after: json!({ "content": next }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let (_, before_decoded) = read_hosts_raw_and_decoded()?;
        let next = if let Some(raw) = input["rawContent"].as_str() {
            validate_hosts_raw_content(raw)?;
            raw.to_string()
        } else {
            let groups: Vec<HostsGroup> = serde_json::from_value(input["groups"].clone())?;
            render_hosts_groups_preserving(&before_decoded, &groups)?
        };
        ctx.elevated.execute(ElevatedCommand::NetHostsWrite {
            content: next.clone(),
        })?;
        Ok((
            "已保存 hosts 文件并自动刷新 DNS（原始字节已存入快照）".into(),
            json!({ "bytes": next.len() }),
            true,
        ))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        if let Some(raw_hex) = snap["rawBytesHex"].as_str().filter(|s| !s.trim().is_empty()) {
            let byte_len = raw_hex.trim().len() / 2;
            ctx.elevated.execute(ElevatedCommand::NetHostsWrite {
                content: format!("{HOSTS_RAW_HEX_PREFIX}{raw_hex}"),
            })?;
            return Ok((
                "已按原始字节无损还原 hosts 文件".into(),
                json!({ "bytes": byte_len, "rawRestored": true }),
                true,
            ));
        }
        let prev = snap["content"]
            .as_str()
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少原 hosts 内容".into()))?
            .to_string();
        ctx.elevated.execute(ElevatedCommand::NetHostsWrite {
            content: prev.clone(),
        })?;
        Ok((
            "已将 hosts 文件还原为修改前备份".into(),
            json!({ "bytes": prev.len() }),
            true,
        ))
    }
}

pub struct NetPortKillAction;
impl ActionHandler for NetPortKillAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "network.port.kill".into(),
            module: "network".into(),
            title: "结束占用端口的进程".into(),
            description: "强制终止指定非受保护进程 PID 以释放本地端口（校验进程名与创建时间防 PID 复用）".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: false,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let pid = input["pid"]
            .as_u64()
            .ok_or_else(|| AppError::InvalidInput("缺少 pid".into()))? as u32;
        if pid <= 4 || pid == std::process::id() {
            return Err(AppError::InvalidInput("禁止结束关键系统进程或本程序自身".into()));
        }
        let live = win_util::list_processes_basic(false)
            .into_iter()
            .find(|p| p.pid == pid)
            .ok_or_else(|| AppError::NotFound(format!("未找到进程 PID {pid}（可能已退出）")))?;
        if win_util::is_protected_process_name(&live.name) {
            return Err(AppError::InvalidInput(format!(
                "进程 {} (PID {pid}) 为受保护的系统核心进程，禁止结束",
                live.name
            )));
        }
        let expected_name = input["processName"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(exp) = expected_name {
            if !live.name.eq_ignore_ascii_case(exp) {
                return Err(AppError::InvalidInput(format!(
                    "PID {pid} 当前对应进程（{}）与预期（{exp}）不一致，请刷新端口列表后重试",
                    live.name
                )));
            }
        }
        let create_time = win_util::process_create_time(pid);
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("结束进程 {} (PID {pid})", live.name),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            changed: true,
            before: json!({
                "pid": pid,
                "processName": live.name,
                "createTime": create_time,
            }),
            after: json!({ "pid": pid, "killed": true }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let pid = input["pid"]
            .as_u64()
            .ok_or_else(|| AppError::InvalidInput("缺少 pid".into()))? as u32;
        let expected_name = input["processName"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let expected_ct = input["createTime"].as_u64();

        // Re-verify live identity right before termination and try verified direct termination first
        // (falls through to elevated worker if target belongs to another privilege level).
        let live = win_util::list_processes_basic(false)
            .into_iter()
            .find(|p| p.pid == pid)
            .ok_or_else(|| AppError::NotFound(format!("未找到进程 PID {pid}（可能已退出）")))?;
        if win_util::is_protected_process_name(&live.name) {
            return Err(AppError::InvalidInput(format!(
                "进程 {} (PID {pid}) 为受保护的系统核心进程，禁止结束",
                live.name
            )));
        }
        if let Some(exp) = expected_name {
            if !live.name.eq_ignore_ascii_case(exp) {
                return Err(AppError::InvalidInput(format!(
                    "PID {pid} 已变更为其他进程（{}），已中止结束",
                    live.name
                )));
            }
        }
        let live_ct = win_util::process_create_time(pid);
        if let Some(exp_ct) = expected_ct {
            if live_ct != Some(exp_ct) {
                return Err(AppError::InvalidInput(format!(
                    "PID {pid} 创建时间发生变化（疑似 PID 复用），已中止结束"
                )));
            }
        }

        match kill_process_verified_direct(pid, Some(&live.name), live_ct) {
            Ok(_) => Ok((
                format!("已结束进程「{}」(PID {pid})", live.name),
                json!({ "pid": pid, "processName": live.name, "killed": true }),
                crate::core::system_info::is_current_process_elevated(),
            )),
            Err(AppError::ElevationRequired(_)) => {
                ctx.elevated.execute(ElevatedCommand::KillProcess { pid })?;
                Ok((
                    format!("已结束进程「{}」(PID {pid})", live.name),
                    json!({ "pid": pid, "processName": live.name, "killed": true }),
                    true,
                ))
            }
            Err(e) => Err(e),
        }
    }
}

pub struct NetRdpSetAction;
impl ActionHandler for NetRdpSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "network.rdp.set".into(),
            module: "network".into(),
            title: "开关 Windows 远程桌面 (RDP)".into(),
            description: "修改 fDenyTSConnections 并同步放行/关闭系统自带远程桌面防火墙规则".into(),
            risk: RiskLevel::High,
            requires_elevation: true,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        let (en, port) = read_rdp_info();
        Ok(json!({ "enabled": en, "port": port }))
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let (cur, port) = read_rdp_info();
        let enabled = input["enabled"]
            .as_bool()
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled".into()))?;
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("{} Windows 远程桌面 (端口 {port})", if enabled { "开启" } else { "关闭" }),
            risk: RiskLevel::High,
            requires_elevation: true,
            changed: cur != enabled,
            before: json!({ "enabled": cur, "port": port }),
            after: json!({ "enabled": enabled, "port": port }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let enabled = input["enabled"].as_bool().unwrap_or(false);
        ctx.elevated.execute(ElevatedCommand::SetRdpEnabled { enabled })?;
        Ok((
            format!("已{} Windows 远程桌面 (RDP)", if enabled { "开启" } else { "关闭" }),
            json!({ "enabled": enabled }),
            true,
        ))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let prev = snap["enabled"].as_bool().unwrap_or(false);
        ctx.elevated.execute(ElevatedCommand::SetRdpEnabled { enabled: prev })?;
        Ok((
            format!("已将远程桌面恢复为{}", if prev { "开启" } else { "关闭" }),
            json!({ "enabled": prev }),
            true,
        ))
    }
}

pub struct NetFirewallRuleAction;
impl ActionHandler for NetFirewallRuleAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "network.firewall.rule".into(),
            module: "network".into(),
            title: "防火墙快捷放行端口".into(),
            description: "添加或移除由 WinDeck 托管的入站端口放行规则".into(),
            risk: RiskLevel::High,
            requires_elevation: true,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let action = input["action"].as_str().unwrap_or("allow").to_string();
        if action != "allow" && action != "remove" {
            return Err(AppError::InvalidInput(format!("不支持的防火墙操作: {action}")));
        }
        let port = input["port"].as_u64().unwrap_or(0) as u16;
        let proto = input["protocol"].as_str().unwrap_or("TCP").to_uppercase();
        if action == "allow" {
            if port == 0 {
                return Err(AppError::InvalidInput("端口号必须在 1–65535 之间".into()));
            }
            if proto != "TCP" && proto != "UDP" {
                return Err(AppError::InvalidInput("协议仅支持 TCP 或 UDP".into()));
            }
        }
        let raw_name = input["name"].as_str().unwrap_or("").trim();
        let name = if raw_name.is_empty() {
            format!("PCControl_{proto}_{port}")
        } else if raw_name.starts_with("PCControl_") {
            raw_name.to_string()
        } else {
            let safe: String = raw_name
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' })
                .collect();
            format!("PCControl_{safe}")
        };
        let live_rule = query_firewall_rule_live(&name)?;
        let (existed, before_port, before_proto, before_disp) = match live_rule {
            Some(r) => (true, r.port, r.protocol, r.display_name),
            None => (false, 0u16, String::new(), String::new()),
        };
        let changed = match action.as_str() {
            "remove" => existed,
            "allow" => !existed || before_port != port || !before_proto.eq_ignore_ascii_case(&proto),
            _ => true,
        };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: if action == "allow" {
                format!("防火墙放行入站 {proto} 端口 {port}")
            } else {
                format!("移除防火墙规则 {name}")
            },
            risk: RiskLevel::High,
            requires_elevation: true,
            changed,
            before: json!({
                "name": name,
                "existed": existed,
                "port": before_port,
                "protocol": before_proto,
                "displayName": before_disp,
            }),
            after: json!({ "name": name, "port": port, "protocol": proto, "action": action }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let prev = self.preview(input, ctx)?;
        let name = prev.after["name"].as_str().unwrap_or("").to_string();
        let port = prev.after["port"].as_u64().unwrap_or(0) as u16;
        let proto = prev.after["protocol"].as_str().unwrap_or("TCP").to_string();
        let action = prev.after["action"].as_str().unwrap_or("allow").to_string();
        ctx.elevated.execute(ElevatedCommand::FirewallQuickRule {
            name: name.clone(),
            port,
            protocol: proto.clone(),
            action: action.clone(),
        })?;
        let msg = if action == "allow" {
            format!("已放行入站 {proto} 端口 {port}")
        } else {
            format!("已移除防火墙规则「{name}」")
        };
        Ok((msg, prev.after, true))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let name = snap["name"].as_str().unwrap_or("").to_string();
        let port = snap["port"].as_u64().unwrap_or(0) as u16;
        let proto = snap["protocol"].as_str().unwrap_or("TCP").to_string();
        let existed = snap["existed"].as_bool().unwrap_or(false);
        if existed && (port == 0 || (proto != "TCP" && proto != "UDP")) {
            return Err(AppError::RollbackUnavailable(
                "快照未记录原规则的有效端口与协议，无法自动重建".into(),
            ));
        }
        let op = if existed { "allow" } else { "remove" };
        ctx.elevated.execute(ElevatedCommand::FirewallQuickRule {
            name: name.clone(),
            port,
            protocol: if existed { proto } else { "TCP".into() },
            action: op.into(),
        })?;
        Ok((
            format!("已回滚防火墙规则「{name}」"),
            json!({ "name": name, "restored": op }),
            true,
        ))
    }
}

pub struct NetWolNicPropAction;
impl ActionHandler for NetWolNicPropAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "network.wol.nic_prop".into(),
            module: "network".into(),
            title: "调整网卡 WOL / 节能属性".into(),
            description: "开关网卡的魔术封包唤醒、S5 关机唤醒、模式匹配或节能以太网 (EEE)".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: true,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let alias = validate_adapter_name(input["interfaceAlias"].as_str().unwrap_or(""))?;
        let keyword = input["keyword"].as_str().unwrap_or("").to_string();
        if !ALLOWED_WOL_KEYWORDS.contains(&keyword.as_str()) {
            return Err(AppError::InvalidInput("不支持的网卡属性".into()));
        }
        let enabled = input["enabled"].as_bool().unwrap_or(true);
        let val = if enabled { "1" } else { "0" };
        let live_prev = query_nic_wol_prop_live(&alias, &keyword)?;
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("网卡「{alias}」{keyword} → {}", if enabled { "开启" } else { "关闭" }),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            changed: live_prev != val,
            before: json!({ "interfaceAlias": alias, "keyword": keyword, "value": live_prev }),
            after: json!({ "interfaceAlias": alias, "keyword": keyword, "value": val }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let alias = validate_adapter_name(input["interfaceAlias"].as_str().unwrap_or(""))?;
        let keyword = input["keyword"].as_str().unwrap_or("").to_string();
        let enabled = input["enabled"].as_bool().unwrap_or(true);
        let value = if enabled { "1" } else { "0" }.to_string();
        ctx.elevated.execute(ElevatedCommand::SetNicWolProperty {
            interface_alias: alias.clone(),
            keyword: keyword.clone(),
            value: value.clone(),
        })?;
        Ok((
            format!("已将「{alias}」的 {keyword} 设为{}", if enabled { "开启" } else { "关闭" }),
            json!({ "interfaceAlias": alias, "keyword": keyword, "value": value }),
            true,
        ))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let alias = validate_adapter_name(snap["interfaceAlias"].as_str().unwrap_or(""))?;
        let keyword = snap["keyword"].as_str().unwrap_or("").to_string();
        let value = snap["value"].as_str().unwrap_or("1").to_string();
        ctx.elevated.execute(ElevatedCommand::SetNicWolProperty {
            interface_alias: alias.clone(),
            keyword: keyword.clone(),
            value: value.clone(),
        })?;
        Ok((
            format!("已还原网卡「{alias}」的 {keyword}"),
            snap.clone(),
            true,
        ))
    }
}

pub struct NetWolSendAction;
impl ActionHandler for NetWolSendAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "network.wol.send".into(),
            module: "network".into(),
            title: "发送局域网 WOL 唤醒包".into(),
            description: "向局域网内指定 MAC 地址的设备广播魔术封包以远程开机".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: false,
        }
    }
    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }
    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let mac_bytes = parse_mac_bytes(input["mac"].as_str().unwrap_or(""))?;
        let formatted = format_mac(&mac_bytes);
        let broadcast = input["broadcast"].as_str().unwrap_or("255.255.255.255").trim();
        let port = input["port"].as_u64().unwrap_or(9) as u16;
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("向 {formatted} 发送 WOL 魔术包 ({broadcast}:{port})"),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed: true,
            before: json!({}),
            after: json!({ "mac": formatted, "broadcast": broadcast, "port": port }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let mac = input["mac"].as_str().unwrap_or("");
        let broadcast = input["broadcast"].as_str().unwrap_or("255.255.255.255").trim();
        let port = input["port"].as_u64().unwrap_or(9) as u16;
        let formatted = send_wol_magic_packet(mac, broadcast, port)?;
        if input["save"].as_bool().unwrap_or(false) {
            let label = input["name"].as_str().unwrap_or("局域网设备").trim();
            let mut list = load_wol_targets(ctx.store);
            if let Some(existing) = list.iter_mut().find(|t| t.mac.eq_ignore_ascii_case(&formatted)) {
                existing.name = if label.is_empty() { existing.name.clone() } else { label.into() };
                existing.broadcast = if broadcast.is_empty() { "255.255.255.255".into() } else { broadcast.into() };
                existing.port = if port == 0 { 9 } else { port };
            } else {
                list.push(WolTarget {
                    id: Uuid::new_v4().to_string(),
                    name: if label.is_empty() { formatted.clone() } else { label.into() },
                    mac: formatted.clone(),
                    broadcast: if broadcast.is_empty() { "255.255.255.255".into() } else { broadcast.into() },
                    port: if port == 0 { 9 } else { port },
                });
            }
            let _ = save_wol_targets(ctx.store, &list);
        }
        Ok((
            format!("已向 {formatted} 发送远程开机唤醒包"),
            json!({ "mac": formatted, "broadcast": broadcast, "port": port }),
            false,
        ))
    }
}

pub struct NetWolTargetDeleteAction;
impl ActionHandler for NetWolTargetDeleteAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "network.wol.target_delete".into(),
            module: "network".into(),
            title: "删除已保存的 WOL 设备".into(),
            description: "从常用远程开机列表中移除一条记录".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(serde_json::to_value(load_wol_targets(ctx.store))?)
    }
    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let id = input["id"].as_str().unwrap_or("");
        let list = load_wol_targets(ctx.store);
        let changed = list.iter().any(|t| t.id == id);
        let after: Vec<WolTarget> = list.iter().filter(|t| t.id != id).cloned().collect();
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("删除常用唤醒设备 {id}"),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed,
            before: json!({ "targets": list }),
            after: json!({ "targets": after }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let id = input["id"].as_str().unwrap_or("");
        let mut list = load_wol_targets(ctx.store);
        list.retain(|t| t.id != id);
        save_wol_targets(ctx.store, &list)?;
        Ok(("已移除常用远程开机设备".into(), json!({ "count": list.len() }), false))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let list: Vec<WolTarget> = serde_json::from_value(snap["targets"].clone())?;
        save_wol_targets(ctx.store, &list)?;
        Ok(("已恢复常用远程开机设备".into(), json!({ "count": list.len() }), false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wol_magic_packet_format() {
        let mac = parse_mac_bytes("00-11-22-33-44-55").unwrap();
        assert_eq!(format_mac(&mac), "00-11-22-33-44-55");
        assert_eq!(parse_mac_bytes("00:11:22:33:44:55").unwrap(), mac);
        assert!(parse_mac_bytes("invalid").is_err());

        let pkt = build_wol_magic_packet(mac);
        assert_eq!(pkt.len(), 102);
        assert_eq!(&pkt[..6], &[0xFF; 6]);
        assert_eq!(&pkt[6..12], &mac);
        assert_eq!(&pkt[96..102], &mac);
    }

    #[test]
    fn hosts_group_parse_and_render() {
        let raw = "\
# comment
127.0.0.1 localhost
# === [PCControl:开发测试] ===
127.0.0.1 api.local # local api
# 10.0.0.5 db.local
";
        let groups = parse_hosts_groups(raw);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].name, "默认规则");
        assert_eq!(groups[0].rules.len(), 1);
        assert_eq!(groups[1].name, "开发测试");
        assert_eq!(groups[1].rules.len(), 2);
        assert!(groups[1].rules[0].enabled);
        assert!(!groups[1].rules[1].enabled);

        let rendered = render_hosts_groups(&groups);
        let reparsed = parse_hosts_groups(&rendered);
        assert_eq!(reparsed.len(), 2);
        assert_eq!(reparsed[1].rules[0].host, "api.local");
    }

    #[test]
    fn hosts_preserving_keeps_comments_and_docker_wsl_blocks() {
        let existing = "\
# Copyright (c) 1993-2009 Microsoft Corp.
# Custom user note about corp VPN
127.0.0.1 localhost
# === [PCControl:开发] ===
127.0.0.1 api.dev # local
# Added by Docker Desktop
192.168.1.50 host.docker.internal
192.168.1.50 gateway.docker.internal
# To allow the same kube context to work on the host and the container:
127.0.0.1 kubernetes.docker.internal
# End of section
";
        let groups = parse_hosts_groups(existing);
        // Docker Desktop block must NOT be flattened into editable groups.
        assert_eq!(groups.len(), 2);
        assert!(groups.iter().all(|g| !g.rules.iter().any(|r| r.host.contains("docker.internal"))));

        let rendered = render_hosts_groups_preserving(existing, &groups).unwrap();
        assert!(rendered.contains("# Copyright (c) 1993-2009 Microsoft Corp."));
        assert!(rendered.contains("# Custom user note about corp VPN"));
        assert!(rendered.contains("# Added by Docker Desktop"));
        assert!(rendered.contains("192.168.1.50 host.docker.internal"));
        assert!(rendered.contains("# End of section"));
    }

    #[test]
    fn hosts_validation_rejects_crlf_injection_and_bad_ip_host() {
        let bad_crlf = HostsGroup {
            name: "Dev".into(),
            rules: vec![HostsRuleLine {
                ip: "127.0.0.1".into(),
                host: "good.local\r\n1.2.3.4 evil.com".into(),
                comment: String::new(),
                enabled: true,
            }],
        };
        assert!(render_hosts_groups_preserving("", &[bad_crlf]).is_err());

        let bad_ip = HostsGroup {
            name: "Dev".into(),
            rules: vec![HostsRuleLine {
                ip: "not-an-ip".into(),
                host: "example.local".into(),
                comment: String::new(),
                enabled: true,
            }],
        };
        assert!(render_hosts_groups_preserving("", &[bad_ip]).is_err());

        let bad_host = HostsGroup {
            name: "Dev".into(),
            rules: vec![HostsRuleLine {
                ip: "127.0.0.1".into(),
                host: "-bad..host".into(),
                comment: String::new(),
                enabled: true,
            }],
        };
        assert!(render_hosts_groups_preserving("", &[bad_host]).is_err());

        assert!(validate_hosts_raw_content("127.0.0.1 valid.local\r\n# comment\r\n").is_ok());
        assert!(validate_hosts_raw_content("bad_ip valid.local\r\n").is_err());
    }

    #[test]
    fn hosts_gbk_bytes_decode_without_wiping() {
        // GBK bytes for "# 中文注释\r\n127.0.0.1 test.local\r\n"
        // 中文注释 in CP936/GBK: D6 D0 CE C4 D7 A2 CA CD
        let gbk_bytes: Vec<u8> = [
            b"# ".as_slice(),
            &[0xD6, 0xD0, 0xCE, 0xC4, 0xD7, 0xA2, 0xCA, 0xCD],
            b"\r\n127.0.0.1 test.local\r\n".as_slice(),
        ]
        .concat();
        assert!(std::str::from_utf8(&gbk_bytes).is_err());
        let decoded = win_util::decode_utf8_or_gbk(&gbk_bytes);
        assert!(decoded.contains("127.0.0.1 test.local"));
        #[cfg(windows)]
        assert!(decoded.contains("中文注释"));
        let groups = parse_hosts_groups(&decoded);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].rules[0].host, "test.local");
    }
}
