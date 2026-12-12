use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::types::{
    ActionPreview, ActionSpec, ActiveNetConnection, DnsBenchResult, ElevatedCommand,
    NicTrafficCounter, PublicIpInfo, RiskLevel, TrafficSample, WifiProfileSecret,
};
use crate::core::win_util;

// ==================== Saved Wi-Fi Passwords ====================

pub fn list_wifi_passwords() -> AppResult<Vec<WifiProfileSecret>> {
    let list_out = win_util::run_hidden_oem("netsh.exe", &["wlan", "show", "profiles"])?;
    if list_out.code != 0 && list_out.stdout.trim().is_empty() {
        return Ok(Vec::new());
    }

    let mut ssids = Vec::new();
    for line in list_out.stdout.lines() {
        let trimmed = line.trim();
        let is_profile = trimmed.contains("所有用户配置文件")
            || trimmed.contains("All User Profile")
            || trimmed.contains("当前用户配置文件")
            || trimmed.contains("Current User Profile");
        if !is_profile {
            continue;
        }
        if let Some((_, val)) = trimmed.split_once(':').or_else(|| trimmed.split_once('：')) {
            let ssid = val.trim().to_string();
            if !ssid.is_empty() && !ssids.contains(&ssid) {
                ssids.push(ssid);
            }
        }
    }

    let mut results = Vec::new();
    for ssid in ssids {
        let name_arg = format!("name={ssid}");
        let detail = win_util::run_hidden_oem(
            "netsh.exe",
            &["wlan", "show", "profile", &name_arg, "key=clear"],
        );
        let mut auth = "未知".to_string();
        let mut cipher = String::new();
        let mut password: Option<String> = None;
        let mut note: Option<String> = None;

        if let Ok(o) = detail {
            for line in o.stdout.lines() {
                let t = line.trim();
                let Some((k, v)) = t.split_once(':').or_else(|| t.split_once('：')) else {
                    continue;
                };
                let key = k.trim();
                let val = v.trim().to_string();
                if key == "身份验证" || key.eq_ignore_ascii_case("Authentication") {
                    auth = val;
                } else if key == "密码" && cipher.is_empty() && matches!(
                    val.as_str(),
                    "CCMP" | "TKIP" | "GCMP" | "GCMP-256" | "无" | "None" | "WEP"
                ) || key.eq_ignore_ascii_case("Cipher")
                {
                    cipher = val;
                } else if key == "关键内容" || key.eq_ignore_ascii_case("Key Content") {
                    if !val.is_empty() {
                        password = Some(val);
                    }
                }
            }
            if password.is_none() {
                if auth.contains("开放") || auth.eq_ignore_ascii_case("Open") {
                    note = Some("开放热点（无密码）".into());
                } else if auth.contains("企业") || auth.contains("Enterprise") || auth.contains("802.1X") {
                    note = Some("企业/校园网认证（无共享密码）".into());
                } else {
                    note = Some("未读取到明文密码（部分系统策略需管理员权限）".into());
                }
            }
        }
        results.push(WifiProfileSecret {
            ssid,
            auth,
            cipher,
            password,
            note,
        });
    }
    Ok(results)
}

// ==================== Pure-Rust UDP DNS Latency Benchmark ====================

fn build_dns_query_packet(tx_id: u16, domain: &str) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(64);
    pkt.extend_from_slice(&tx_id.to_be_bytes());
    pkt.extend_from_slice(&[0x01, 0x00]); // standard recursive query
    pkt.extend_from_slice(&[0x00, 0x01]); // QDCOUNT = 1
    pkt.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x00, 0x00]); // AN/NS/AR = 0
    for label in domain.split('.') {
        if !label.is_empty() && label.len() <= 63 {
            pkt.push(label.len() as u8);
            pkt.extend_from_slice(label.as_bytes());
        }
    }
    pkt.push(0x00); // root label
    pkt.extend_from_slice(&[0x00, 0x01]); // QTYPE = A
    pkt.extend_from_slice(&[0x00, 0x01]); // QCLASS = IN
    pkt
}

fn probe_dns_once(ip: &str, domain: &str, tx_id: u16) -> Option<u32> {
    let addr: SocketAddr = format!("{ip}:53").parse().ok()?;
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    let _ = sock.set_read_timeout(Some(Duration::from_millis(1200)));
    let _ = sock.set_write_timeout(Some(Duration::from_millis(800)));
    let query = build_dns_query_packet(tx_id, domain);
    let start = Instant::now();
    sock.send_to(&query, addr).ok()?;
    let mut buf = [0u8; 512];
    let n = sock.recv(&mut buf).ok()?;
    if n < 12 || u16::from_be_bytes([buf[0], buf[1]]) != tx_id {
        return None;
    }
    Some(start.elapsed().as_millis().max(1) as u32)
}

pub fn benchmark_dns() -> AppResult<Vec<DnsBenchResult>> {
    let presets: Vec<(&str, &str, &str, &str)> = vec![
        ("阿里 AliDNS", "国内全网低延迟，解析稳定", "223.5.5.5", "223.6.6.6"),
        ("腾讯 DNSPod", "国内高速公共 DNS，微信/游戏常用", "119.29.29.29", "182.254.116.116"),
        ("114 DNS", "传统三大运营商通用公共 DNS", "114.114.114.114", "114.114.115.115"),
        ("百度公共 DNS", "国内解析快，防劫持", "180.76.76.76", "223.5.5.5"),
        ("Cloudflare", "全球最快隐私 DNS（国内直连延迟略高）", "1.1.1.1", "1.0.0.1"),
        ("Google DNS", "海外开发常用 DNS（国内直连可能较慢）", "8.8.8.8", "8.8.4.4"),
        ("Quad9 安全 DNS", "自动拦截已知恶意域名", "9.9.9.9", "149.112.112.112"),
    ];

    let handles: Vec<_> = presets
        .into_iter()
        .enumerate()
        .map(|(i, (label, desc, primary, secondary))| {
            std::thread::spawn(move || {
                let mut samples = Vec::new();
                for round in 0..3u16 {
                    let tx = 0x5100u16.wrapping_add((i as u16) * 16 + round);
                    let domain = if round % 2 == 0 {
                        "www.qq.com"
                    } else {
                        "www.baidu.com"
                    };
                    if let Some(ms) = probe_dns_once(primary, domain, tx) {
                        samples.push(ms);
                    }
                }
                let reachable = !samples.is_empty();
                let avg_ms = if reachable {
                    Some((samples.iter().copied().map(u64::from).sum::<u64>() / samples.len() as u64) as u32)
                } else {
                    None
                };
                let min_ms = samples.into_iter().min();
                DnsBenchResult {
                    label: label.to_string(),
                    desc: desc.to_string(),
                    primary: primary.to_string(),
                    secondary: secondary.to_string(),
                    reachable,
                    avg_ms,
                    min_ms,
                }
            })
        })
        .collect();

    let mut out: Vec<DnsBenchResult> = handles
        .into_iter()
        .filter_map(|h| h.join().ok())
        .collect();
    out.sort_by_key(|r| (if r.reachable { 0u8 } else { 1u8 }, r.avg_ms.unwrap_or(u32::MAX)));
    Ok(out)
}

// ==================== Opt-In Public IP Lookup ====================

pub fn query_public_ip() -> AppResult<PublicIpInfo> {
    let script = r#"
$ErrorActionPreference = 'Stop'
try {
  $r = Invoke-RestMethod -Uri 'https://myip.ipip.net/json' -TimeoutSec 4 -Headers @{ 'User-Agent' = 'WinDeck/1.0' }
  if ($r -and $r.data -and $r.data.ip) {
    $loc = ($r.data.location | Where-Object { $_ -and $_.Trim() -ne '' }) -join ' '
    [PSCustomObject]@{ ip = [string]$r.data.ip; location = $loc; source = 'ipip.net' } | ConvertTo-Json -Compress
    exit 0
  }
} catch {}
try {
  $r2 = Invoke-RestMethod -Uri 'https://api.ipify.org?format=json' -TimeoutSec 4 -Headers @{ 'User-Agent' = 'WinDeck/1.0' }
  if ($r2 -and $r2.ip) {
    [PSCustomObject]@{ ip = [string]$r2.ip; location = '未知归属地'; source = 'ipify.org' } | ConvertTo-Json -Compress
    exit 0
  }
} catch {}
throw '无法连接公网 IP 查询服务（请检查网络或代理）'
"#;
    let out = win_util::run_powershell_utf8(script)?;
    if out.code != 0 || out.stdout.trim().is_empty() {
        return Err(AppError::System(format!(
            "查询公网 IP 失败: {}",
            out.stderr.trim()
        )));
    }
    let info: PublicIpInfo = serde_json::from_str(out.stdout.trim())
        .map_err(|e| AppError::System(format!("解析公网 IP 响应失败: {e}")))?;
    Ok(info)
}

// ==================== Pure-Rust Live Traffic Counter (On-Demand While Tab Open) ====================

pub fn sample_network_traffic(include_connections: bool) -> AppResult<TrafficSample> {
    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;

    let mut interfaces = Vec::new();
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::NO_ERROR;
        use windows::Win32::NetworkManagement::IpHelper::{
            FreeMibTable, GetIfTable2, MIB_IF_TABLE2,
        };
        use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;

        let mut table_ptr: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        let err = unsafe { GetIfTable2(&mut table_ptr) };
        if err == NO_ERROR && !table_ptr.is_null() {
            let num = unsafe { (*table_ptr).NumEntries } as usize;
            let rows = unsafe { std::slice::from_raw_parts((*table_ptr).Table.as_ptr(), num) };
            for row in rows {
                // Skip software loopback (24) & tunnel (131) unless it carries real traffic; filter hardware/active NICs
                let is_up = row.OperStatus == IfOperStatusUp;
                if row.Type == 24 || row.InterfaceAndOperStatusFlags._bitfield & 0x01 == 0 && !is_up {
                    continue;
                }
                if row.InOctets == 0 && row.OutOctets == 0 && !is_up {
                    continue;
                }
                let alias_end = row
                    .Alias
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(row.Alias.len());
                let alias = String::from_utf16_lossy(&row.Alias[..alias_end]).trim().to_string();
                let desc_end = row
                    .Description
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(row.Description.len());
                let description = String::from_utf16_lossy(&row.Description[..desc_end])
                    .trim()
                    .to_string();
                if alias.is_empty()
                    || description.contains("WFP ")
                    || description.contains("QoS Packet")
                    || description.contains("Filter")
                    || description.contains("Kernel Debug")
                {
                    continue;
                }
                interfaces.push(NicTrafficCounter {
                    alias,
                    description,
                    in_octets: row.InOctets,
                    out_octets: row.OutOctets,
                    link_speed_bps: row.ReceiveLinkSpeed.max(row.TransmitLinkSpeed),
                    is_up,
                });
            }
            unsafe {
                FreeMibTable(table_ptr.cast());
            }
        }
    }
    interfaces.sort_by(|a, b| {
        b.is_up
            .cmp(&a.is_up)
            .then_with(|| (b.in_octets + b.out_octets).cmp(&(a.in_octets + a.out_octets)))
    });
    // Deduplicate same alias keeping highest counter
    let mut seen_alias = std::collections::HashSet::new();
    interfaces.retain(|i| seen_alias.insert(i.alias.clone()));

    let mut connections = Vec::new();
    if include_connections {
        let proc_names: HashMap<u32, String> = win_util::list_processes_basic(false)
            .into_iter()
            .map(|p| (p.pid, p.name))
            .collect();
        if let Ok(out) = win_util::run_hidden_oem("netstat.exe", &["-ano", "-p", "TCP"]) {
            for line in out.stdout.lines() {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() >= 5 && parts[0].eq_ignore_ascii_case("TCP") {
                    let state = parts[3].to_string();
                    if state != "ESTABLISHED" && state != "CLOSE_WAIT" && state != "SYN_SENT" {
                        continue;
                    }
                    let pid = parts[4].parse::<u32>().unwrap_or(0);
                    let process_name = proc_names
                        .get(&pid)
                        .cloned()
                        .unwrap_or_else(|| format!("PID {pid}"));
                    connections.push(ActiveNetConnection {
                        protocol: "TCP".into(),
                        local_addr: parts[1].to_string(),
                        remote_addr: parts[2].to_string(),
                        state,
                        pid,
                        process_name,
                    });
                }
            }
        }
        connections.sort_by(|a, b| a.process_name.to_lowercase().cmp(&b.process_name.to_lowercase()));
        connections.truncate(120);
    }

    Ok(TrafficSample {
        timestamp_ms,
        interfaces,
        connections,
    })
}

// ==================== Whitelisted Network Repair Action ====================

fn snapshot_static_ip_dns_config() -> Value {
    let script = r#"
$items = @(Get-NetAdapter -IncludeHidden:$false -ErrorAction SilentlyContinue | ForEach-Object {
  $a = $_
  $idx = [uint32]$a.ifIndex
  $guid = [string]$a.InterfaceGuid
  $ips = @(Get-NetIPAddress -InterfaceIndex $idx -AddressFamily IPv4 -ErrorAction SilentlyContinue | Where-Object { $_.PrefixOrigin -eq 'Manual' } | ForEach-Object { "$($_.IPAddress)/$($_.PrefixLength)" })
  $gws = @(Get-NetRoute -InterfaceIndex $idx -AddressFamily IPv4 -DestinationPrefix '0.0.0.0/0' -ErrorAction SilentlyContinue | ForEach-Object { [string]$_.NextHop })
  $v4Reg = ''
  try { $v4Reg = [string](Get-ItemPropertyValue -Path "HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\$guid" -Name NameServer -ErrorAction SilentlyContinue) } catch {}
  $v6Reg = ''
  try { $v6Reg = [string](Get-ItemPropertyValue -Path "HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip6\Parameters\Interfaces\$guid" -Name NameServer -ErrorAction SilentlyContinue) } catch {}
  if ($ips.Count -gt 0 -or -not [string]::IsNullOrWhiteSpace($v4Reg) -or -not [string]::IsNullOrWhiteSpace($v6Reg)) {
    [pscustomobject]@{
      alias = [string]$a.Name
      staticIpv4 = $ips
      gateways = $gws
      staticDnsV4 = $v4Reg
      staticDnsV6 = $v6Reg
    }
  }
})
$items | ConvertTo-Json -Compress -Depth 4
"#;
    match win_util::run_powershell_utf8(script) {
        Ok(out) if out.code == 0 && !out.stdout.trim().is_empty() => {
            match serde_json::from_str::<Value>(out.stdout.trim()) {
                Ok(Value::Array(arr)) => Value::Array(arr),
                Ok(v) if !v.is_null() => Value::Array(vec![v]),
                _ => json!([]),
            }
        }
        _ => json!([]),
    }
}

pub fn network_repair_direct(op: &str) -> AppResult<Value> {
    match op {
        "dhcp_renew" => {
            let out = win_util::run_hidden_oem("ipconfig.exe", &["/renew"])?;
            if out.code != 0 {
                let detail = if !out.stderr.trim().is_empty() {
                    out.stderr.trim()
                } else {
                    out.stdout.trim()
                };
                return Err(AppError::System(format!(
                    "DHCP 续约失败 (code={}): {detail}",
                    out.code
                )));
            }
            let _ = win_util::run_hidden_oem("ipconfig.exe", &["/flushdns"]);
            Ok(json!({ "op": op, "code": out.code, "output": out.stdout.trim() }))
        }
        "winsock_reset" => {
            let out = win_util::run_hidden_oem("netsh.exe", &["winsock", "reset"])?;
            if out.code != 0 {
                let detail = if !out.stderr.trim().is_empty() {
                    out.stderr.trim()
                } else {
                    out.stdout.trim()
                };
                return Err(AppError::System(format!(
                    "重置 Winsock 失败 (code={}): {detail}",
                    out.code
                )));
            }
            Ok(json!({ "op": op, "rebootRecommended": true, "output": out.stdout.trim() }))
        }
        "ip_reset" => {
            let out = win_util::run_hidden_oem("netsh.exe", &["int", "ip", "reset"])?;
            if out.code != 0 {
                let detail = if !out.stderr.trim().is_empty() {
                    out.stderr.trim()
                } else {
                    out.stdout.trim()
                };
                return Err(AppError::System(format!(
                    "重置 TCP/IP 协议栈失败 (code={}): {detail}",
                    out.code
                )));
            }
            let _ = win_util::run_hidden_oem("ipconfig.exe", &["/flushdns"]);
            Ok(json!({
                "op": op,
                "code": out.code,
                "rebootRecommended": true,
                "output": out.stdout.trim(),
            }))
        }
        _ => Err(AppError::InvalidInput(format!("不支持的网络修复操作: {op}"))),
    }
}

pub struct NetRepairAction;

impl ActionHandler for NetRepairAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "network.repair".into(),
            module: "network".into(),
            title: "执行网络诊断修复".into(),
            description: "执行 DHCP 重新获取 IP、重置 Winsock 协议栈或重置 TCP/IP（重置 TCP/IP 前自动将静态 IP/DNS 备份至审计日志）".into(),
            risk: RiskLevel::High,
            requires_elevation: true,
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
        let (summary, before) = match op {
            "dhcp_renew" => (
                "执行 DHCP 续约（ipconfig /renew + 刷新 DNS）".to_string(),
                json!({ "op": op }),
            ),
            "winsock_reset" => (
                "重置 Winsock 网络套接字目录（修复代理残留/断网，建议重启）".to_string(),
                json!({ "op": op }),
            ),
            "ip_reset" => {
                let static_backup = snapshot_static_ip_dns_config();
                let count = static_backup.as_array().map(|a| a.len()).unwrap_or(0);
                let msg = if count > 0 {
                    format!(
                        "⚠️ 重置 TCP/IP 网络栈将清空 {count} 块网卡的静态 IP / 静态 DNS 配置（已备份至审计日志以便参考，重启后生效）"
                    )
                } else {
                    "重置 TCP/IP 网络栈（会清空静态 IP/DNS 设置，建议重启后生效）".to_string()
                };
                (
                    msg,
                    json!({ "op": op, "staticConfigBackup": static_backup }),
                )
            }
            _ => return Err(AppError::InvalidInput(format!("不支持的网络修复操作: {op}"))),
        };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary,
            requires_elevation: true,
            risk: if op == "dhcp_renew" {
                RiskLevel::Elevated
            } else {
                RiskLevel::High
            },
            before,
            after: json!({ "repaired": true }),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let op = input
            .get("op")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少 op".into()))?;
        let res = ctx.elevated.execute(ElevatedCommand::NetworkRepairOp {
            op: op.to_string(),
        })?;
        let msg = match op {
            "dhcp_renew" => "已完成 DHCP IP 续约与 DNS 缓存刷新",
            "winsock_reset" => "已重置 Winsock 协议栈（重启电脑后完全生效）",
            "ip_reset" => "已重置 TCP/IP 协议栈（重启电脑后完全生效）",
            _ => "已完成网络修复",
        };
        Ok((msg.into(), res, true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_rfc1035_dns_query() {
        let pkt = build_dns_query_packet(0x1234, "www.qq.com");
        assert_eq!(&pkt[0..2], &[0x12, 0x34]);
        assert_eq!(&pkt[2..4], &[0x01, 0x00]); // RD=1
        assert_eq!(pkt[12], 3); // "www"
        assert_eq!(&pkt[13..16], b"www");
        assert_eq!(pkt[16], 2); // "qq"
        assert_eq!(&pkt[pkt.len() - 4..], &[0x00, 0x01, 0x00, 0x01]);
    }
}
