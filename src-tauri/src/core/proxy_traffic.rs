//! Pure-Rust real-time proxy / VPN per-application traffic monitor and historical recorder.
//!
//! Architecture:
//! - Strictly opt-in (`enabled` defaults to `false`): parks on a `Condvar` with zero ETW
//!   sessions and zero background wakeups while disabled.
//! - Zero third-party kernel drivers and zero surprise UAC prompts.
//! - Three complementary capture modes:
//!   1. `split` (default): Native Windows ETW (`Microsoft-Windows-Kernel-Network`, private named
//!      session `"WinDeckProxyTrafficTrace"`, never collides with `"NT Kernel Logger"`). Captures
//!      exact per-PID IPv4/IPv6 TCP + UDP bytes; attributes TUN overseas/Fake-IP traffic and local
//!      proxy port traffic to `proxy`, while routing TUN China-mainland IPs (via offline APNIC
//!      binary tables in `cn_ip.rs`) to `direct`, and tracking proxy core upstream separately to
//!      prevent double counting.
//!   2. `global`: Same native ETW engine, counting all non-LAN TUN and local proxy port traffic as
//!      `proxy`.
//!   3. `controller`: Standard local loopback-only Clash / Mihomo / sing-box External Controller
//!      API (`http://127.0.0.1:<port>/connections`) via WinHTTP (`WINHTTP_ACCESS_TYPE_NO_PROXY`).
//!      Works without Administrator privileges and reads ground-truth rule `chains` (`PROXY` vs
//!      `DIRECT` vs `REJECT`) + proxy node attribution.
//! - Unprivileged fallback: If ETW returns `ERROR_ACCESS_DENIED` (standard user without
//!   `Performance Log Users`), gracefully falls back to `GetIfTable2` TUN interface counters +
//!   `GetExtendedTcpTable` active connection counts without ever prompting UAC.
//! - Persists per-app daily totals and hourly rollups in SQLite (`proxy_traffic_daily`,
//!   `proxy_traffic_hourly`) in batched 15-second transactions.

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chrono::{Datelike, Local, NaiveDate};
use parking_lot::{Condvar, Mutex};
use serde_json::Value;

use crate::core::cn_ip;
use crate::core::error::{AppError, AppResult};
use crate::core::ip_guard;
use crate::core::store::{ProxyTrafficAppDelta, ProxyTrafficHourlyDelta, Store};
use crate::core::system_info;
use crate::core::types::{
    ProxyControllerTestResult, ProxyTrafficAppStat, ProxyTrafficConfig, ProxyTrafficNodeStat,
    ProxyTrafficRatePoint, ProxyTrafficReport, ProxyTrafficStatus, ProxyTrafficSummary,
    ProxyTrafficTick, ProxyTrafficTopology, RegHive,
};
use crate::core::win_util;

pub const PROXY_TRAFFIC_CONFIG_KEY: &str = "proxy_traffic_config";
const PROXY_TRAFFIC_QUOTA_ALERT_KEY: &str = "proxy_traffic_quota_alert_state";

const TICK_INTERVAL: Duration = Duration::from_millis(1500);
const FLUSH_INTERVAL: Duration = Duration::from_secs(15);
const TOPOLOGY_REFRESH_INTERVAL: Duration = Duration::from_secs(5);
const MAX_HISTORY_POINTS: usize = 60;
const MAX_CONTROLLER_BODY_BYTES: usize = 4 * 1024 * 1024;
const BYTES_PER_GIB: f64 = 1024.0 * 1024.0 * 1024.0;

#[cfg(windows)]
const ETW_SESSION_NAME: &str = "WinDeckProxyTrafficTrace";

/// Built-in proxy kernel processes whose physical-NIC traffic represents the upstream relay
/// (tracked as `core_rx`/`core_tx` and excluded from normal app ranking to prevent double counting).
const DEFAULT_PROXY_CORES: &[&str] = &[
    "mihomo.exe",
    "verge-mihomo.exe",
    "clash.exe",
    "clash-meta.exe",
    "clash-verge-service.exe",
    "flclashcore.exe",
    "sing-box.exe",
    "xray.exe",
    "v2ray.exe",
    "nekobox_core.exe",
    "nekoray_core.exe",
    "hiddifycli.exe",
    "tun2socks.exe",
    "ss-local.exe",
    "sslocal.exe",
    "trojan.exe",
    "trojan-go.exe",
    "naive.exe",
    "hysteria.exe",
    "hysteria2.exe",
    "tuic-client.exe",
    "privoxy.exe",
    "wireguard.exe",
    "tailscaled.exe",
    "openvpn.exe",
];

/// GUI frontends that may also own local proxy listening ports (we discover their ports,
/// without hiding them if they ever browse directly, unless also listed as core).
const DEFAULT_PROXY_PORT_OWNERS: &[&str] = &[
    "v2rayn.exe",
    "clash-verge.exe",
    "clash-nyanpasu.exe",
    "clash-party.exe",
    "mihomo-party.exe",
    "flclash.exe",
    "hiddify.exe",
    "nekoray.exe",
    "nekobox.exe",
    "cfw.exe",
    "sparkle.exe",
];

pub type ProxyTrafficTickCallback = Arc<dyn Fn(&ProxyTrafficTick, Option<&str>) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrafficBucket {
    Proxy,
    Direct,
    Lan,
    CoreProxy,
    CoreDirect,
    Ignore,
}

#[derive(Debug, Clone, Default)]
pub struct TopologyMatcher {
    pub tun_ips: HashSet<IpAddr>,
    pub lan_ips: HashSet<IpAddr>,
    pub proxy_ports: HashSet<u16>,
    pub proxy_core_pids: HashSet<u32>,
    pub tun_adapter: Option<String>,
    pub system_proxy_enabled: bool,
    pub system_proxy_server: String,
    pub detected_proxy_processes: Vec<String>,
    pub detected_proxy_ports: Vec<u16>,
    pub available_tun_adapters: Vec<String>,
    pub is_elevated: bool,
}

impl TopologyMatcher {
    pub fn to_public(&self, etw_capable: bool) -> ProxyTrafficTopology {
        let mut tun_ips: Vec<String> = self.tun_ips.iter().map(|ip| ip.to_string()).collect();
        tun_ips.sort();
        ProxyTrafficTopology {
            tun_adapter: self.tun_adapter.clone(),
            tun_ips,
            system_proxy_enabled: self.system_proxy_enabled,
            system_proxy_server: self.system_proxy_server.clone(),
            detected_proxy_processes: self.detected_proxy_processes.clone(),
            detected_proxy_ports: self.detected_proxy_ports.clone(),
            available_tun_adapters: self.available_tun_adapters.clone(),
            is_elevated: self.is_elevated,
            etw_capable,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct RawPidBucketDelta {
    proxy_rx: u64,
    proxy_tx: u64,
    direct_rx: u64,
    direct_tx: u64,
    lan_rx: u64,
    lan_tx: u64,
}

#[derive(Debug, Default)]
struct EtwAccumulator {
    by_pid: HashMap<u32, RawPidBucketDelta>,
    core_proxy_rx: u64,
    core_proxy_tx: u64,
    core_direct_rx: u64,
    core_direct_tx: u64,
}

struct EtwSharedState {
    topology: Mutex<Arc<TopologyMatcher>>,
    mode_global: AtomicBool,
    self_pid: u32,
    acc: Mutex<EtwAccumulator>,
}

#[derive(Debug, Clone)]
struct CachedProcInfo {
    app_key: String,
    app_name: String,
    app_path: String,
    resolved_at: Instant,
}

#[derive(Debug, Clone, Default)]
struct LiveAppTracker {
    app_key: String,
    app_name: String,
    app_path: String,
    today_proxy_rx: u64,
    today_proxy_tx: u64,
    today_direct_rx: u64,
    today_direct_tx: u64,
    today_lan_rx: u64,
    today_lan_tx: u64,
    live_proxy_rx_bps: u64,
    live_proxy_tx_bps: u64,
    live_direct_rx_bps: u64,
    live_direct_tx_bps: u64,
    active_conns: u32,
    top_nodes: Vec<String>,
    last_seen_at: String,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct QuotaAlertState {
    #[serde(default)]
    last_daily_alert_day: String,
    #[serde(default)]
    last_monthly_alert_month: String,
}

#[derive(Debug, Default)]
struct GuardInner {
    config: ProxyTrafficConfig,
    running: bool,
    capture_mode: String,
    status_note: String,
    last_error: Option<String>,
    topology: ProxyTrafficTopology,
    live_proxy_rx_bps: u64,
    live_proxy_tx_bps: u64,
    live_direct_rx_bps: u64,
    live_direct_tx_bps: u64,
    live_core_rx_bps: u64,
    live_core_tx_bps: u64,
    today: ProxyTrafficSummary,
    month: ProxyTrafficSummary,
    current_day: String,
    current_month: String,
    history: VecDeque<ProxyTrafficRatePoint>,
    live_apps: HashMap<String, LiveAppTracker>,
    top_nodes: HashMap<String, (u64, u64)>,
    pending_app_deltas: HashMap<(String, String), ProxyTrafficAppDelta>,
    pending_hourly_deltas: HashMap<String, ProxyTrafficHourlyDelta>,
    quota_alert: Option<String>,
    generation: u64,
    shutdown: bool,
}

pub struct ProxyTrafficGuard {
    store: Arc<Store>,
    state: Arc<(Mutex<GuardInner>, Condvar)>,
    tick_cb: Mutex<Option<ProxyTrafficTickCallback>>,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
    worker_done: Arc<(Mutex<bool>, Condvar)>,
}

// ==================== Pure Helpers & Classification (Unit-Tested) ====================

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn local_day_str() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

fn local_month_str() -> String {
    Local::now().format("%Y-%m").to_string()
}

fn local_hour_key() -> String {
    Local::now().format("%Y-%m-%d %H:00").to_string()
}

fn local_month_start_day() -> String {
    let today = Local::now().date_naive();
    let first = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap_or(today);
    first.format("%Y-%m-%d").to_string()
}

fn clean_proc_list(raw: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in raw {
        let s = item.trim().to_ascii_lowercase();
        if s.is_empty()
            || s.len() > 128
            || s.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
            || s.chars().any(char::is_control)
        {
            continue;
        }
        if seen.insert(s.clone()) {
            out.push(s);
            if out.len() >= 32 {
                break;
            }
        }
    }
    out
}

fn clean_port_list(raw: Vec<u16>) -> Vec<u16> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for p in raw {
        if p == 0 {
            continue;
        }
        if seen.insert(p) {
            out.push(p);
            if out.len() >= 32 {
                break;
            }
        }
    }
    out.sort_unstable();
    out
}

pub fn sanitize_config(mut cfg: ProxyTrafficConfig) -> ProxyTrafficConfig {
    cfg.mode = match cfg.mode.trim().to_ascii_lowercase().as_str() {
        "global" => "global".into(),
        "controller" => "controller".into(),
        _ => "split".into(),
    };
    cfg.controller_url = cfg
        .controller_url
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect();
    cfg.controller_secret = cfg
        .controller_secret
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(256)
        .collect();
    cfg.pinned_tun_adapter = cfg
        .pinned_tun_adapter
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(128)
        .collect();
    cfg.custom_proxy_ports = clean_port_list(cfg.custom_proxy_ports);
    cfg.custom_proxy_processes = clean_proc_list(cfg.custom_proxy_processes);
    if !cfg.daily_quota_gb.is_finite() || cfg.daily_quota_gb < 0.0 {
        cfg.daily_quota_gb = 0.0;
    } else if cfg.daily_quota_gb > 100_000.0 {
        cfg.daily_quota_gb = 100_000.0;
    }
    if !cfg.monthly_quota_gb.is_finite() || cfg.monthly_quota_gb < 0.0 {
        cfg.monthly_quota_gb = 0.0;
    } else if cfg.monthly_quota_gb > 100_000.0 {
        cfg.monthly_quota_gb = 100_000.0;
    }
    cfg.retention_days = cfg.retention_days.clamp(7, 365);
    cfg
}

pub fn load_config(store: &Store) -> ProxyTrafficConfig {
    store
        .get_kv(PROXY_TRAFFIC_CONFIG_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<ProxyTrafficConfig>(&raw).ok())
        .map(sanitize_config)
        .unwrap_or_default()
}

fn save_config_to_store(store: &Store, cfg: &ProxyTrafficConfig) -> AppResult<()> {
    let raw = serde_json::to_string(cfg)?;
    store.set_kv(PROXY_TRAFFIC_CONFIG_KEY, &raw)
}

fn load_quota_alert_state(store: &Store) -> QuotaAlertState {
    store
        .get_kv(PROXY_TRAFFIC_QUOTA_ALERT_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<QuotaAlertState>(&raw).ok())
        .unwrap_or_default()
}

fn save_quota_alert_state(store: &Store, st: &QuotaAlertState) {
    if let Ok(raw) = serde_json::to_string(st) {
        let _ = store.set_kv(PROXY_TRAFFIC_QUOTA_ALERT_KEY, &raw);
    }
}

/// Strictly validates that a Clash/Mihomo/sing-box controller URL targets loopback HTTP only.
/// Returns `(host, port)`. Rejects any remote/non-loopback host or invalid port.
pub fn parse_loopback_controller_url(raw: &str) -> AppResult<(String, u16)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput(
            "请先填写本地控制器地址（如 http://127.0.0.1:9090）".into(),
        ));
    }
    let without_scheme = if let Some(rest) = trimmed.strip_prefix("http://") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("HTTP://") {
        rest
    } else if trimmed.to_ascii_lowercase().starts_with("https://") {
        return Err(AppError::InvalidInput(
            "本地控制器仅支持本机 HTTP 回环地址（如 http://127.0.0.1:9090）".into(),
        ));
    } else if trimmed.contains("://") {
        return Err(AppError::InvalidInput("仅支持 http:// 回环控制器地址".into()));
    } else {
        trimmed
    };

    let authority = without_scheme.split('/').next().unwrap_or("").trim();
    if authority.is_empty() || authority.contains('@') || authority.contains('?') {
        return Err(AppError::InvalidInput("控制器地址格式无效".into()));
    }

    let (host, port_str) = if let Some(rest) = authority.strip_prefix('[') {
        let Some((h, after)) = rest.split_once(']') else {
            return Err(AppError::InvalidInput("IPv6 回环地址缺少右括号".into()));
        };
        let port = after.strip_prefix(':').unwrap_or("9090");
        (h.to_string(), port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        (h.to_string(), p)
    } else {
        (authority.to_string(), "9090")
    };

    let host_l = host.trim().to_ascii_lowercase();
    let is_loopback = host_l == "127.0.0.1" || host_l == "localhost" || host_l == "::1";
    if !is_loopback {
        return Err(AppError::InvalidInput(
            "出于安全与零外联原则，控制器地址仅允许本机回环（127.0.0.1 / localhost / ::1）".into(),
        ));
    }
    let port: u16 = port_str
        .trim()
        .parse()
        .ok()
        .filter(|&p| p >= 1)
        .ok_or_else(|| AppError::InvalidInput("控制器端口号无效（应为 1–65535）".into()))?;
    let connect_host = if host_l == "localhost" {
        "127.0.0.1".to_string()
    } else {
        host_l
    };
    Ok((connect_host, port))
}

/// Extracts local proxy ports from a Windows `ProxyServer` registry string, e.g.
/// `"127.0.0.1:7897"` or `"http=127.0.0.1:7890;https=127.0.0.1:7890;socks=127.0.0.1:7891"`.
pub fn parse_system_proxy_ports(proxy_server: &str) -> Vec<u16> {
    let mut ports = Vec::new();
    for entry in proxy_server.split(';') {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            continue;
        }
        let target = trimmed.split_once('=').map(|(_, v)| v).unwrap_or(trimmed).trim();
        let target = target
            .strip_prefix("http://")
            .or_else(|| target.strip_prefix("https://"))
            .or_else(|| target.strip_prefix("socks5://"))
            .or_else(|| target.strip_prefix("socks://"))
            .unwrap_or(target);
        if let Some((host, port_s)) = target.rsplit_once(':') {
            let h = host.trim().trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
            if h == "127.0.0.1" || h == "localhost" || h == "::1" {
                if let Ok(port) = port_s.trim().parse::<u16>() {
                    if port > 0 && !ports.contains(&port) {
                        ports.push(port);
                    }
                }
            }
        }
    }
    ports
}

/// Heuristic for identifying virtual TUN / VPN adapters from alias/description or CIDR.
pub fn is_likely_tun_adapter(alias: &str, desc: &str, ipv4: Option<Ipv4Addr>, prefix_len: u8) -> bool {
    let a = alias.to_ascii_lowercase();
    let d = desc.to_ascii_lowercase();
    // Explicitly skip WSL / Hyper-V / VMware / VirtualBox host-only virtual switches
    for exclude in [
        "wsl",
        "hyper-v",
        "vmware",
        "virtualbox",
        "bluetooth",
        "蓝牙",
        "loopback",
        "teredo",
    ] {
        if a.contains(exclude) || d.contains(exclude) {
            return false;
        }
    }
    for kw in [
        "singbox",
        "sing-tun",
        "wintun",
        "mihomo",
        "clash",
        "meta",
        "utun",
        "wireguard",
        "tailscale",
        "v2ray",
        "nekobox",
        "hiddify",
        "flclash",
        "tun2socks",
        "tap-windows",
        "openvpn",
        "shadowsocks",
        "vpn",
    ] {
        if a.contains(kw) || d.contains(kw) {
            return true;
        }
    }
    if a == "tun" || a.ends_with("_tun") || a.ends_with("-tun") || a.starts_with("tun") {
        return true;
    }
    if let Some(v4) = ipv4 {
        if ip_guard::is_virtual_tun_cidr(v4, prefix_len) {
            return true;
        }
    }
    false
}

/// Pure, allocation-free packet classifier invoked on every ETW TCP/UDP Send/Recv event.
#[allow(clippy::too_many_arguments)]
pub fn classify_etw_event(
    pid: u32,
    self_pid: u32,
    is_send: bool,
    saddr: IpAddr,
    daddr: IpAddr,
    sport: u16,
    dport: u16,
    topo: &TopologyMatcher,
    mode_global: bool,
) -> TrafficBucket {
    // 1. Loopback traffic (System Proxy / SOCKS5 / HTTP proxy on 127.0.0.1 / ::1)
    if saddr.is_loopback() && daddr.is_loopback() {
        if pid == self_pid || topo.proxy_core_pids.contains(&pid) {
            return TrafficBucket::Ignore;
        }
        if topo.proxy_ports.contains(&dport) || topo.proxy_ports.contains(&sport) {
            return TrafficBucket::Proxy;
        }
        return TrafficBucket::Lan;
    }

    // 2. Endpoint-invariant local vs remote resolution (works even if Windows swaps saddr/daddr on Recv)
    let (via_tun, remote_ip) = if topo.tun_ips.contains(&saddr) {
        (true, daddr)
    } else if topo.tun_ips.contains(&daddr) {
        (true, saddr)
    } else if topo.lan_ips.contains(&saddr) {
        (false, daddr)
    } else if topo.lan_ips.contains(&daddr) {
        (false, saddr)
    } else {
        let remote = if is_send { daddr } else { saddr };
        (cn_ip::is_fake_ip(remote), remote)
    };

    // 3. Proxy kernel upstream traffic (never double-counted into app rows)
    if topo.proxy_core_pids.contains(&pid) {
        if cn_ip::is_local_or_lan_ip(remote_ip) {
            return TrafficBucket::Ignore;
        }
        if cn_ip::is_china_ip(remote_ip) {
            return TrafficBucket::CoreDirect;
        }
        return TrafficBucket::CoreProxy;
    }

    // 4. Normal user applications
    if cn_ip::is_local_or_lan_ip(remote_ip) {
        return TrafficBucket::Lan;
    }

    if via_tun || cn_ip::is_fake_ip(remote_ip) {
        if mode_global || cn_ip::is_fake_ip(remote_ip) {
            return TrafficBucket::Proxy;
        }
        if cn_ip::is_china_ip(remote_ip) {
            return TrafficBucket::Direct;
        }
        return TrafficBucket::Proxy;
    }

    TrafficBucket::Direct
}

/// Parses Clash / Mihomo / sing-box `GET /connections` JSON into clean per-connection entries.
#[derive(Debug, Clone)]
pub struct ControllerConnItem {
    pub id: String,
    pub app_key: String,
    pub app_name: String,
    pub app_path: String,
    pub upload: u64,
    pub download: u64,
    pub is_proxy: bool,
    pub is_reject: bool,
    pub node_name: Option<String>,
}

pub fn parse_clash_connections_json(body: &[u8]) -> AppResult<Vec<ControllerConnItem>> {
    let root: Value = serde_json::from_slice(body)
        .map_err(|e| AppError::System(format!("解析控制器 /connections JSON 失败: {e}")))?;
    let Some(arr) = root.get("connections").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(id) = item.get("id").and_then(Value::as_str) else {
            continue;
        };
        let upload = item.get("upload").and_then(Value::as_u64).unwrap_or(0);
        let download = item.get("download").and_then(Value::as_u64).unwrap_or(0);
        let chains: Vec<&str> = item
            .get("chains")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();

        let first_upper = chains.first().map(|s| s.trim().to_ascii_uppercase());
        let is_reject = chains.iter().any(|c| {
            let u = c.trim().to_ascii_uppercase();
            u == "REJECT" || u == "REJECT-DROP" || u == "BLOCK"
        });
        let is_direct = !is_reject
            && (chains.is_empty()
                || chains.iter().any(|c| {
                    let u = c.trim().to_ascii_uppercase();
                    u == "DIRECT" || u == "COMPATIBLE" || u == "PASS"
                }));
        let is_proxy = !is_reject && !is_direct;
        let node_name = if is_proxy {
            chains
                .first()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        } else {
            let _ = first_upper;
            None
        };

        let meta = item.get("metadata");
        let proc_path = meta
            .and_then(|m| m.get("processPath"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let raw_proc = meta
            .and_then(|m| m.get("process"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let app_name = if !raw_proc.is_empty() {
            raw_proc.to_string()
        } else if !proc_path.is_empty() {
            std::path::Path::new(&proc_path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("未知进程")
                .to_string()
        } else {
            "未知进程".to_string()
        };
        let app_key = app_name.to_ascii_lowercase();

        out.push(ControllerConnItem {
            id: id.to_string(),
            app_key,
            app_name,
            app_path: proc_path,
            upload,
            download,
            is_proxy,
            is_reject,
            node_name,
        });
    }
    Ok(out)
}

// ==================== Windows Native Helpers (Topology, WinHTTP, ETW) ====================

#[cfg(windows)]
fn query_process_image_info(pid: u32) -> (String, String, String) {
    if pid == 0 {
        return ("system_idle".into(), "系统内核".into(), String::new());
    }
    if pid == 4 {
        return ("system".into(), "System".into(), String::new());
    }
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    if let Ok(handle) = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = unsafe {
            QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_FORMAT(0),
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
        };
        unsafe {
            let _ = CloseHandle(handle);
        }
        if ok.is_ok() && len > 0 {
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            let name = std::path::Path::new(&full)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&full)
                .to_string();
            return (name.to_ascii_lowercase(), name, full);
        }
    }
    let fallback = format!("pid_{pid}");
    (fallback, format!("PID {pid}"), String::new())
}

#[cfg(not(windows))]
fn query_process_image_info(pid: u32) -> (String, String, String) {
    (format!("pid_{pid}"), format!("PID {pid}"), String::new())
}

#[cfg(windows)]
fn enumerate_loopback_listen_ports_by_pids(owner_pids: &HashSet<u32>) -> Vec<u16> {
    use windows::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6TABLE_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
        TCP_TABLE_OWNER_PID_LISTENER,
    };

    if owner_pids.is_empty() {
        return Vec::new();
    }
    let mut ports = Vec::new();

    // IPv4 listeners (AF_INET = 2)
    let mut sz = 0u32;
    let _ = unsafe { GetExtendedTcpTable(None, &mut sz, false, 2, TCP_TABLE_OWNER_PID_LISTENER, 0) };
    if sz > 0 && sz < 8 * 1024 * 1024 {
        let words = (sz as usize).div_ceil(std::mem::size_of::<u64>());
        let mut buf = vec![0u64; words];
        let alloc_bytes = words * std::mem::size_of::<u64>();
        let mut actual_sz = alloc_bytes as u32;
        let r = unsafe {
            GetExtendedTcpTable(
                Some(buf.as_mut_ptr().cast()),
                &mut actual_sz,
                false,
                2,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        let valid_bytes = (actual_sz as usize).min(alloc_bytes);
        if r == 0 && valid_bytes >= std::mem::size_of::<u32>() {
            let tbl = unsafe { &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID) };
            let rows_ptr = tbl.table.as_ptr();
            let header_bytes = (rows_ptr as usize).saturating_sub(buf.as_ptr() as usize);
            let row_size = std::mem::size_of_val(&tbl.table[0]);
            let max_rows = valid_bytes.saturating_sub(header_bytes) / row_size;
            let count = (tbl.dwNumEntries as usize).min(max_rows);
            for i in 0..count {
                let row = unsafe { &*rows_ptr.add(i) };
                if !owner_pids.contains(&row.dwOwningPid) {
                    continue;
                }
                let local_ip = Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes());
                if local_ip.is_loopback() || local_ip.is_unspecified() {
                    let port = u16::from_be_bytes((row.dwLocalPort as u16).to_ne_bytes());
                    if port > 0 && !ports.contains(&port) {
                        ports.push(port);
                    }
                }
            }
        }
    }

    // IPv6 listeners (AF_INET6 = 23)
    let mut sz6 = 0u32;
    let _ = unsafe { GetExtendedTcpTable(None, &mut sz6, false, 23, TCP_TABLE_OWNER_PID_LISTENER, 0) };
    if sz6 > 0 && sz6 < 8 * 1024 * 1024 {
        let words = (sz6 as usize).div_ceil(std::mem::size_of::<u64>());
        let mut buf = vec![0u64; words];
        let alloc_bytes = words * std::mem::size_of::<u64>();
        let mut actual_sz = alloc_bytes as u32;
        let r = unsafe {
            GetExtendedTcpTable(
                Some(buf.as_mut_ptr().cast()),
                &mut actual_sz,
                false,
                23,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        let valid_bytes = (actual_sz as usize).min(alloc_bytes);
        if r == 0 && valid_bytes >= std::mem::size_of::<u32>() {
            let tbl = unsafe { &*(buf.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID) };
            let rows_ptr = tbl.table.as_ptr();
            let header_bytes = (rows_ptr as usize).saturating_sub(buf.as_ptr() as usize);
            let row_size = std::mem::size_of_val(&tbl.table[0]);
            let max_rows = valid_bytes.saturating_sub(header_bytes) / row_size;
            let count = (tbl.dwNumEntries as usize).min(max_rows);
            for i in 0..count {
                let row = unsafe { &*rows_ptr.add(i) };
                if !owner_pids.contains(&row.dwOwningPid) {
                    continue;
                }
                let local_ip = Ipv6Addr::from(row.ucLocalAddr);
                if local_ip.is_loopback() || local_ip.is_unspecified() {
                    let port = u16::from_be_bytes((row.dwLocalPort as u16).to_ne_bytes());
                    if port > 0 && !ports.contains(&port) {
                        ports.push(port);
                    }
                }
            }
        }
    }

    ports.sort_unstable();
    ports
}

#[cfg(not(windows))]
fn enumerate_loopback_listen_ports_by_pids(_owner_pids: &HashSet<u32>) -> Vec<u16> {
    Vec::new()
}

/// Counts active TCP connections per PID that are currently traversing TUN or local proxy ports.
/// Used both to enrich active connection counts and in unprivileged fallback mode.
#[cfg(windows)]
fn count_active_proxy_connections_by_pid(topo: &TopologyMatcher) -> HashMap<u32, u32> {
    use windows::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_CONNECTIONS,
    };

    let mut counts: HashMap<u32, u32> = HashMap::new();
    let mut sz = 0u32;
    let _ = unsafe {
        GetExtendedTcpTable(None, &mut sz, false, 2, TCP_TABLE_OWNER_PID_CONNECTIONS, 0)
    };
    if sz == 0 || sz > 16 * 1024 * 1024 {
        return counts;
    }
    let words = (sz as usize).div_ceil(std::mem::size_of::<u64>());
    let mut buf = vec![0u64; words];
    let alloc_bytes = words * std::mem::size_of::<u64>();
    let mut actual_sz = alloc_bytes as u32;
    let r = unsafe {
        GetExtendedTcpTable(
            Some(buf.as_mut_ptr().cast()),
            &mut actual_sz,
            false,
            2,
            TCP_TABLE_OWNER_PID_CONNECTIONS,
            0,
        )
    };
    let valid_bytes = (actual_sz as usize).min(alloc_bytes);
    if r != 0 || valid_bytes < std::mem::size_of::<u32>() {
        return counts;
    }
    let tbl = unsafe { &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID) };
    let rows_ptr = tbl.table.as_ptr();
    let header_bytes = (rows_ptr as usize).saturating_sub(buf.as_ptr() as usize);
    let row_size = std::mem::size_of_val(&tbl.table[0]);
    let max_rows = valid_bytes.saturating_sub(header_bytes) / row_size;
    let count = (tbl.dwNumEntries as usize).min(max_rows);
    let self_pid = std::process::id();
    for i in 0..count {
        let row = unsafe { &*rows_ptr.add(i) };
        // MIB_TCP_STATE_ESTAB (5) or SYN_SENT (3)
        if row.dwState != 5 && row.dwState != 3 {
            continue;
        }
        let pid = row.dwOwningPid;
        if pid == 0 || pid == self_pid || topo.proxy_core_pids.contains(&pid) {
            continue;
        }
        let local = IpAddr::V4(Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()));
        let remote = IpAddr::V4(Ipv4Addr::from(row.dwRemoteAddr.to_ne_bytes()));
        let rport = u16::from_be_bytes((row.dwRemotePort as u16).to_ne_bytes());
        let is_proxy_conn = (local.is_loopback()
            && remote.is_loopback()
            && topo.proxy_ports.contains(&rport))
            || (topo.tun_ips.contains(&local) && !cn_ip::is_local_or_lan_ip(remote));
        if is_proxy_conn {
            *counts.entry(pid).or_insert(0) += 1;
        }
    }
    counts
}

#[cfg(not(windows))]
fn count_active_proxy_connections_by_pid(_topo: &TopologyMatcher) -> HashMap<u32, u32> {
    HashMap::new()
}

/// Reads current TUN and physical NIC cumulative byte counters via `GetIfTable2`.
#[cfg(windows)]
fn read_tun_and_phys_octets(tun_alias: Option<&str>) -> (u64, u64, u64, u64) {
    use windows::Win32::Foundation::NO_ERROR;
    use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;

    let mut tun_rx = 0u64;
    let mut tun_tx = 0u64;
    let mut phys_rx = 0u64;
    let mut phys_tx = 0u64;

    let mut table_ptr: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    let err = unsafe { GetIfTable2(&mut table_ptr) };
    if err != NO_ERROR || table_ptr.is_null() {
        return (0, 0, 0, 0);
    }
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
        if desc.contains("WFP ") || desc.contains("QoS Packet") || desc.contains("Filter") {
            continue;
        }
        if let Some(target) = tun_alias {
            if alias.eq_ignore_ascii_case(target) {
                tun_rx = tun_rx.saturating_add(row.InOctets);
                tun_tx = tun_tx.saturating_add(row.OutOctets);
                continue;
            }
        }
        if !is_likely_tun_adapter(&alias, &desc, None, 0) && (row.Type == 6 || row.Type == 71) {
            phys_rx = phys_rx.saturating_add(row.InOctets);
            phys_tx = phys_tx.saturating_add(row.OutOctets);
        }
    }
    unsafe {
        FreeMibTable(table_ptr.cast());
    }
    (tun_rx, tun_tx, phys_rx, phys_tx)
}

#[cfg(not(windows))]
fn read_tun_and_phys_octets(_tun_alias: Option<&str>) -> (u64, u64, u64, u64) {
    (0, 0, 0, 0)
}

/// Detects active TUN adapter/IPs, physical LAN IPs, running proxy cores, and local proxy ports.
pub fn detect_topology(cfg: &ProxyTrafficConfig) -> TopologyMatcher {
    let mut matcher = TopologyMatcher {
        is_elevated: system_info::is_current_process_elevated(),
        ..Default::default()
    };

    // 1. Active adapters (IPv4)
    let adapters = win_util::enumerate_active_ipv4_adapters_native();
    let mut tun_candidates: Vec<(String, IpAddr)> = Vec::new();
    for a in &adapters {
        let Ok(v4) = a.ipv4.parse::<Ipv4Addr>() else {
            continue;
        };
        let ip = IpAddr::V4(v4);
        let is_tun = is_likely_tun_adapter(&a.alias, "", Some(v4), a.prefix_len);
        if is_tun {
            if !matcher.available_tun_adapters.contains(&a.alias) {
                matcher.available_tun_adapters.push(a.alias.clone());
            }
            tun_candidates.push((a.alias.clone(), ip));
        } else if !a.is_virtual {
            matcher.lan_ips.insert(ip);
        }
    }

    // Apply manual pinned TUN adapter if selected, else use all detected TUN adapters
    let pinned = cfg.pinned_tun_adapter.trim();
    if !pinned.is_empty() {
        for a in &adapters {
            if a.alias.eq_ignore_ascii_case(pinned) {
                if let Ok(v4) = a.ipv4.parse::<Ipv4Addr>() {
                    matcher.tun_ips.insert(IpAddr::V4(v4));
                    matcher.tun_adapter = Some(a.alias.clone());
                }
            }
        }
    }
    if matcher.tun_ips.is_empty() {
        for (alias, ip) in tun_candidates {
            if matcher.tun_adapter.is_none() {
                matcher.tun_adapter = Some(alias);
            }
            matcher.tun_ips.insert(ip);
        }
    }

    // 2. Windows System Proxy registry settings
    #[cfg(windows)]
    {
        let proxy_en = win_util::reg::read_dword(
            RegHive::Hkcu,
            r"Software\Microsoft\Windows\CurrentVersion\Internet Settings",
            "ProxyEnable",
            false,
        )
        .unwrap_or(0);
        let proxy_srv = win_util::reg::read_string(
            RegHive::Hkcu,
            r"Software\Microsoft\Windows\CurrentVersion\Internet Settings",
            "ProxyServer",
            false,
        )
        .map(|(s, _)| s)
        .unwrap_or_default();
        matcher.system_proxy_enabled = proxy_en != 0 && !proxy_srv.trim().is_empty();
        matcher.system_proxy_server = proxy_srv.trim().to_string();
        if matcher.system_proxy_enabled {
            for p in parse_system_proxy_ports(&matcher.system_proxy_server) {
                matcher.proxy_ports.insert(p);
            }
        }
    }

    // 3. Running proxy core processes & their listening loopback ports
    let mut core_names: HashSet<String> = DEFAULT_PROXY_CORES
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    for custom in &cfg.custom_proxy_processes {
        core_names.insert(custom.to_ascii_lowercase());
    }
    let mut port_owner_names = core_names.clone();
    for gui in DEFAULT_PROXY_PORT_OWNERS {
        port_owner_names.insert((*gui).to_string());
    }

    let mut port_owner_pids = HashSet::new();
    let mut detected_names = Vec::new();
    for proc_item in win_util::list_processes_basic(false) {
        let lower = proc_item.name.to_ascii_lowercase();
        if core_names.contains(&lower) {
            matcher.proxy_core_pids.insert(proc_item.pid);
            port_owner_pids.insert(proc_item.pid);
            if !detected_names.contains(&proc_item.name) {
                detected_names.push(proc_item.name.clone());
            }
        } else if port_owner_names.contains(&lower) {
            port_owner_pids.insert(proc_item.pid);
            if !detected_names.contains(&proc_item.name) {
                detected_names.push(proc_item.name.clone());
            }
        }
    }
    detected_names.sort();
    matcher.detected_proxy_processes = detected_names;

    // Exclude the user's configured controller port from proxy traffic ports
    let controller_port = parse_loopback_controller_url(&cfg.controller_url)
        .ok()
        .map(|(_, p)| p);

    for p in enumerate_loopback_listen_ports_by_pids(&port_owner_pids) {
        if Some(p) != controller_port {
            matcher.proxy_ports.insert(p);
        }
    }
    for &p in &cfg.custom_proxy_ports {
        if p > 0 {
            matcher.proxy_ports.insert(p);
        }
    }

    let mut ports_vec: Vec<u16> = matcher.proxy_ports.iter().copied().collect();
    ports_vec.sort_unstable();
    matcher.detected_proxy_ports = ports_vec;

    matcher
}

/// Loopback-only WinHTTP GET (`WINHTTP_ACCESS_TYPE_NO_PROXY`, zero redirects, strict timeout/cap).
#[cfg(windows)]
fn winhttp_loopback_get(
    host: &str,
    port: u16,
    path: &str,
    secret: &str,
    timeout_ms: i32,
) -> AppResult<Vec<u8>> {
    use std::ffi::c_void;
    use windows::core::PCWSTR;
    use windows::Win32::Networking::WinHttp::{
        WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen,
        WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData,
        WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
        WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_DISABLE_REDIRECTS,
        WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_STATUS_CODE,
    };

    struct HandleGuard(*mut c_void);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    let ua_w = win_util::to_wide("WinDeck/1.0");
    let session = unsafe {
        WinHttpOpen(
            PCWSTR(ua_w.as_ptr()),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    };
    if session.is_null() {
        return Err(AppError::System("初始化 WinHTTP 失败".into()));
    }
    let _session_guard = HandleGuard(session);
    unsafe {
        let _ = WinHttpSetTimeouts(session, timeout_ms, timeout_ms, timeout_ms, timeout_ms);
    }

    let host_w = win_util::to_wide(host);
    let conn = unsafe { WinHttpConnect(session, PCWSTR(host_w.as_ptr()), port, 0) };
    if conn.is_null() {
        return Err(AppError::System(format!("无法连接到本地控制器 {host}:{port}")));
    }
    let _conn_guard = HandleGuard(conn);

    let verb_w = win_util::to_wide("GET");
    let path_w = win_util::to_wide(path);
    let req = unsafe {
        WinHttpOpenRequest(
            conn,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_OPEN_REQUEST_FLAGS(0),
        )
    };
    if req.is_null() {
        return Err(AppError::System("创建本地控制器 HTTP 请求失败".into()));
    }
    let _req_guard = HandleGuard(req);

    let disable_redir: u32 = WINHTTP_DISABLE_REDIRECTS;
    let disable_bytes = disable_redir.to_ne_bytes();
    unsafe {
        let _ = WinHttpSetOption(
            Some(req),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&disable_bytes),
        );
    }

    let mut headers = String::from("Accept: application/json\r\nConnection: close\r\n");
    let clean_secret: String = secret.trim().chars().filter(|c| !c.is_control()).collect();
    if !clean_secret.is_empty() {
        headers.push_str(&format!("Authorization: Bearer {clean_secret}\r\n"));
    }
    let headers_w: Vec<u16> = headers.encode_utf16().collect();
    unsafe {
        let _ = WinHttpAddRequestHeaders(req, &headers_w, WINHTTP_ADDREQ_FLAG_ADD);
    }

    let sent = unsafe { WinHttpSendRequest(req, None, None, 0, 0, 0) };
    if sent.is_err() {
        return Err(AppError::System(format!(
            "连接本地控制器 {host}:{port} 失败（请确认代理软件已开启 External Controller / Clash API）"
        )));
    }
    if unsafe { WinHttpReceiveResponse(req, std::ptr::null_mut()) }.is_err() {
        return Err(AppError::System("等待本地控制器响应超时".into()));
    }

    let mut status_code: u32 = 0;
    let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
    let _ = unsafe {
        WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(std::ptr::addr_of_mut!(status_code).cast()),
            &mut status_len,
            std::ptr::null_mut(),
        )
    };
    if status_code == 401 || status_code == 403 {
        return Err(AppError::System(
            "本地控制器鉴权失败（HTTP 401/403），请检查 Secret 密钥".into(),
        ));
    }
    if !(200..300).contains(&status_code) {
        return Err(AppError::System(format!(
            "本地控制器返回 HTTP {status_code}"
        )));
    }

    let mut body = Vec::new();
    loop {
        let mut avail = 0u32;
        if unsafe { WinHttpQueryDataAvailable(req, &mut avail) }.is_err() || avail == 0 {
            break;
        }
        let to_read = (avail as usize).min(64 * 1024);
        if body.len().saturating_add(to_read) > MAX_CONTROLLER_BODY_BYTES {
            return Err(AppError::System("控制器响应体积超出安全上限".into()));
        }
        let old_len = body.len();
        body.resize(old_len + to_read, 0);
        let mut read = 0u32;
        if unsafe {
            WinHttpReadData(
                req,
                body[old_len..].as_mut_ptr().cast(),
                to_read as u32,
                &mut read,
            )
        }
        .is_err()
        {
            body.truncate(old_len);
            break;
        }
        body.truncate(old_len + read as usize);
        if read == 0 {
            break;
        }
    }
    Ok(body)
}

#[cfg(not(windows))]
fn winhttp_loopback_get(
    _host: &str,
    _port: u16,
    _path: &str,
    _secret: &str,
    _timeout_ms: i32,
) -> AppResult<Vec<u8>> {
    Err(AppError::Unsupported("仅支持 Windows 平台".into()))
}

pub fn test_proxy_controller(url: &str, secret: &str) -> AppResult<ProxyControllerTestResult> {
    let (host, port) = parse_loopback_controller_url(url)?;
    let ver_body = winhttp_loopback_get(&host, port, "/version", secret, 2000)?;
    let ver_json: Value = serde_json::from_slice(&ver_body).unwrap_or_default();
    let version = ver_json
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let conn_body = winhttp_loopback_get(&host, port, "/connections", secret, 2000)?;
    let conns = parse_clash_connections_json(&conn_body)?;
    Ok(ProxyControllerTestResult {
        ok: true,
        version: version.clone(),
        active_connections: conns.len(),
        message: format!(
            "连接成功（内核 {version}，当前活动连接 {} 条）",
            conns.len()
        ),
    })
}

// ==================== Windows Native ETW Session Manager ====================

#[cfg(windows)]
mod etw_session {
    use super::*;
    use std::ffi::c_void;
    use windows::core::{GUID, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SUCCESS, WIN32_ERROR};
    use windows::Win32::System::Diagnostics::Etw::{
        CloseTrace, ControlTraceW, EnableTraceEx2, OpenTraceW, ProcessTrace, StartTraceW,
        CONTROLTRACE_HANDLE, EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_RECORD,
        EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES,
        EVENT_TRACE_REAL_TIME_MODE, PROCESSTRACE_HANDLE, PROCESS_TRACE_MODE_EVENT_RECORD,
        PROCESS_TRACE_MODE_REAL_TIME, TRACE_LEVEL_INFORMATION, WNODE_FLAG_TRACED_GUID,
    };

    /// Official Microsoft-Windows-Kernel-Network provider GUID `{7dd42a49-5329-4832-8dfd-43d979153a88}`.
    const KERNEL_NETWORK_GUID: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88);
    /// `KERNEL_NETWORK_KEYWORD_IPV4 (0x10) | KERNEL_NETWORK_KEYWORD_IPV6 (0x20)`.
    const KERNEL_NETWORK_KEYWORDS: u64 = 0x10 | 0x20;
    const INVALID_TRACE_HANDLE_VAL: u64 = u64::MAX;

    pub struct ActiveEtwSession {
        session_handle: CONTROLTRACE_HANDLE,
        trace_handle: PROCESSTRACE_HANDLE,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl ActiveEtwSession {
        pub fn stop(mut self) {
            stop_session_by_name(self.session_handle);
            if self.trace_handle.Value != 0 && self.trace_handle.Value != INVALID_TRACE_HANDLE_VAL {
                unsafe {
                    let _ = CloseTrace(self.trace_handle);
                }
                self.trace_handle.Value = 0;
            }
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    impl Drop for ActiveEtwSession {
        fn drop(&mut self) {
            stop_session_by_name(self.session_handle);
            if self.trace_handle.Value != 0 && self.trace_handle.Value != INVALID_TRACE_HANDLE_VAL {
                unsafe {
                    let _ = CloseTrace(self.trace_handle);
                }
                self.trace_handle.Value = 0;
            }
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    fn alloc_trace_properties_buf() -> Vec<u64> {
        let name_bytes = (ETW_SESSION_NAME.encode_utf16().count() + 1) * 2;
        let prop_size = std::mem::size_of::<EVENT_TRACE_PROPERTIES>();
        let total = prop_size + name_bytes + 64;
        let words = total.div_ceil(std::mem::size_of::<u64>());
        let mut buf = vec![0u64; words];
        let alloc_bytes = words * std::mem::size_of::<u64>();
        let props = unsafe { &mut *(buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES) };
        props.Wnode.BufferSize = alloc_bytes as u32;
        props.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        props.Wnode.ClientContext = 1; // QPC high-resolution timer
        props.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        props.BufferSize = 64; // 64 KB per buffer
        props.MinimumBuffers = 4;
        props.MaximumBuffers = 16;
        props.FlushTimer = 1; // 1 second batch flush
        props.LoggerNameOffset = prop_size as u32;
        buf
    }

    fn stop_session_by_name(handle: CONTROLTRACE_HANDLE) {
        let mut buf = alloc_trace_properties_buf();
        let props = buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
        let name_w = win_util::to_wide(ETW_SESSION_NAME);
        unsafe {
            let _ = ControlTraceW(handle, PCWSTR(name_w.as_ptr()), props, EVENT_TRACE_CONTROL_STOP);
        }
    }

    pub fn stop_session_by_name_now() {
        stop_session_by_name(CONTROLTRACE_HANDLE { Value: 0 });
    }

    unsafe extern "system" fn event_record_callback(record: *mut EVENT_RECORD) {
        if record.is_null() {
            return;
        }
        let rec = &*record;
        if rec.EventHeader.ProviderId != KERNEL_NETWORK_GUID {
            return;
        }
        let ctx_ptr = rec.UserContext as *const EtwSharedState;
        if ctx_ptr.is_null() {
            return;
        }
        let data_len = rec.UserDataLength as usize;
        if rec.UserData.is_null() || data_len < 20 {
            return;
        }
        let event_id = rec.EventHeader.EventDescriptor.Id;
        let (is_send, is_v6) = match event_id {
            10 | 42 => (true, false),
            11 | 43 => (false, false),
            26 | 58 => (true, true),
            27 | 59 => (false, true),
            _ => return,
        };
        let bytes = std::slice::from_raw_parts(rec.UserData as *const u8, data_len);

        let user_pid = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let pid = if user_pid != 0 {
            user_pid
        } else if rec.EventHeader.ProcessId != u32::MAX {
            rec.EventHeader.ProcessId
        } else {
            0
        };
        let size = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as u64;
        if size == 0 {
            return;
        }

        let (daddr, saddr, dport, sport) = if !is_v6 {
            let da = IpAddr::V4(Ipv4Addr::new(bytes[8], bytes[9], bytes[10], bytes[11]));
            let sa = IpAddr::V4(Ipv4Addr::new(bytes[12], bytes[13], bytes[14], bytes[15]));
            let dp = u16::from_be_bytes([bytes[16], bytes[17]]);
            let sp = u16::from_be_bytes([bytes[18], bytes[19]]);
            (da, sa, dp, sp)
        } else {
            if data_len < 44 {
                return;
            }
            let mut d16 = [0u8; 16];
            let mut s16 = [0u8; 16];
            d16.copy_from_slice(&bytes[8..24]);
            s16.copy_from_slice(&bytes[24..40]);
            let da = IpAddr::V6(Ipv6Addr::from(d16));
            let sa = IpAddr::V6(Ipv6Addr::from(s16));
            let dp = u16::from_be_bytes([bytes[40], bytes[41]]);
            let sp = u16::from_be_bytes([bytes[42], bytes[43]]);
            (da, sa, dp, sp)
        };

        let shared = &*ctx_ptr;
        let topo = shared.topology.lock().clone();
        let mode_global = shared.mode_global.load(Ordering::Relaxed);
        let bucket = classify_etw_event(
            pid,
            shared.self_pid,
            is_send,
            saddr,
            daddr,
            sport,
            dport,
            &topo,
            mode_global,
        );
        if bucket == TrafficBucket::Ignore {
            return;
        }

        let mut acc = shared.acc.lock();
        match bucket {
            TrafficBucket::Proxy => {
                let entry = acc.by_pid.entry(pid).or_default();
                if is_send {
                    entry.proxy_tx = entry.proxy_tx.saturating_add(size);
                } else {
                    entry.proxy_rx = entry.proxy_rx.saturating_add(size);
                }
            }
            TrafficBucket::Direct => {
                let entry = acc.by_pid.entry(pid).or_default();
                if is_send {
                    entry.direct_tx = entry.direct_tx.saturating_add(size);
                } else {
                    entry.direct_rx = entry.direct_rx.saturating_add(size);
                }
            }
            TrafficBucket::Lan => {
                let entry = acc.by_pid.entry(pid).or_default();
                if is_send {
                    entry.lan_tx = entry.lan_tx.saturating_add(size);
                } else {
                    entry.lan_rx = entry.lan_rx.saturating_add(size);
                }
            }
            TrafficBucket::CoreProxy => {
                if is_send {
                    acc.core_proxy_tx = acc.core_proxy_tx.saturating_add(size);
                } else {
                    acc.core_proxy_rx = acc.core_proxy_rx.saturating_add(size);
                }
            }
            TrafficBucket::CoreDirect => {
                if is_send {
                    acc.core_direct_tx = acc.core_direct_tx.saturating_add(size);
                } else {
                    acc.core_direct_rx = acc.core_direct_rx.saturating_add(size);
                }
            }
            TrafficBucket::Ignore => {}
        }
    }

    pub enum EtwStartOutcome {
        Started(ActiveEtwSession),
        AccessDenied,
        Failed(String),
    }

    pub fn start(shared: Arc<EtwSharedState>) -> EtwStartOutcome {
        // Stop any stale orphaned session left by an unclean previous shutdown
        stop_session_by_name(CONTROLTRACE_HANDLE { Value: 0 });

        let mut prop_buf = alloc_trace_properties_buf();
        let props = prop_buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
        let name_w = win_util::to_wide(ETW_SESSION_NAME);
        let mut session_handle = CONTROLTRACE_HANDLE { Value: 0 };

        let start_err = unsafe { StartTraceW(&mut session_handle, PCWSTR(name_w.as_ptr()), props) };
        if start_err == ERROR_ACCESS_DENIED {
            return EtwStartOutcome::AccessDenied;
        }
        if start_err != ERROR_SUCCESS {
            return EtwStartOutcome::Failed(format!(
                "启动 Windows ETW 网络会话失败 (Win32 error {})",
                start_err.0
            ));
        }

        let enable_err = unsafe {
            EnableTraceEx2(
                session_handle,
                &KERNEL_NETWORK_GUID,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
                TRACE_LEVEL_INFORMATION as u8,
                KERNEL_NETWORK_KEYWORDS,
                0,
                0,
                None,
            )
        };
        if enable_err != ERROR_SUCCESS {
            stop_session_by_name(session_handle);
            if enable_err == ERROR_ACCESS_DENIED {
                return EtwStartOutcome::AccessDenied;
            }
            return EtwStartOutcome::Failed(format!(
                "启用 Kernel-Network ETW 提供程序失败 (Win32 error {})",
                enable_err.0
            ));
        }

        let mut logger_name_buf = win_util::to_wide(ETW_SESSION_NAME);
        let raw_ctx = Arc::into_raw(shared);
        let mut logfile: EVENT_TRACE_LOGFILEW = unsafe { std::mem::zeroed() };
        logfile.LoggerName = PWSTR(logger_name_buf.as_mut_ptr());
        logfile.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        logfile.Anonymous2.EventRecordCallback = Some(event_record_callback);
        logfile.Context = raw_ctx as *mut c_void;

        let trace_handle = unsafe { OpenTraceW(&mut logfile) };
        if trace_handle.Value == INVALID_TRACE_HANDLE_VAL || trace_handle.Value == 0 {
            unsafe {
                let _ = Arc::from_raw(raw_ctx);
            }
            stop_session_by_name(session_handle);
            return EtwStartOutcome::Failed("OpenTraceW 打开实时 ETW 流失败".into());
        }

        // Spawn consumer thread; Arc::from_raw reclaims `raw_ctx` strictly AFTER ProcessTrace returns.
        let raw_ctx_addr = raw_ctx as usize;
        let handle_val = trace_handle.Value;
        let thread = std::thread::Builder::new()
            .name("windeck-etw-net".into())
            .spawn(move || {
                let handles = [PROCESSTRACE_HANDLE { Value: handle_val }];
                let res: WIN32_ERROR = unsafe { ProcessTrace(&handles, None, None) };
                let _ = res;
                unsafe {
                    let _ = Arc::from_raw(raw_ctx_addr as *const EtwSharedState);
                }
            });

        match thread {
            Ok(handle) => EtwStartOutcome::Started(ActiveEtwSession {
                session_handle,
                trace_handle,
                thread: Some(handle),
            }),
            Err(e) => {
                unsafe {
                    let _ = CloseTrace(trace_handle);
                    let _ = Arc::from_raw(raw_ctx);
                }
                stop_session_by_name(session_handle);
                EtwStartOutcome::Failed(format!("创建 ETW 采集线程失败: {e}"))
            }
        }
    }
}

// ==================== ProxyTrafficGuard Implementation ====================

impl ProxyTrafficGuard {
    pub fn new(store: Arc<Store>) -> Arc<Self> {
        let cfg = load_config(&store);
        let today_day = local_day_str();
        let month_str = local_month_str();
        let month_start = local_month_start_day();
        let today = store
            .query_proxy_traffic_summary(&today_day, &today_day)
            .unwrap_or_default();
        let month = store
            .query_proxy_traffic_summary(&month_start, &today_day)
            .unwrap_or_default();
        let topo = detect_topology(&cfg);
        let topo_pub = topo.to_public(topo.is_elevated);

        let mut live_apps = HashMap::new();
        if let Ok(rep) = store.query_proxy_traffic_report("today") {
            for a in rep.apps {
                live_apps.insert(
                    a.app_key.clone(),
                    LiveAppTracker {
                        app_key: a.app_key,
                        app_name: a.app_name,
                        app_path: a.app_path,
                        today_proxy_rx: a.proxy_rx,
                        today_proxy_tx: a.proxy_tx,
                        today_direct_rx: a.direct_rx,
                        today_direct_tx: a.direct_tx,
                        today_lan_rx: a.lan_rx,
                        today_lan_tx: a.lan_tx,
                        last_seen_at: a.last_seen_at,
                        ..Default::default()
                    },
                );
            }
        }

        let inner = GuardInner {
            config: cfg.clone(),
            running: false,
            capture_mode: "idle".into(),
            status_note: "监控未开启（开启后自动记录每个软件消耗的梯子流量与历史记录）".into(),
            last_error: None,
            topology: topo_pub,
            today,
            month,
            current_day: today_day,
            current_month: month_str,
            live_apps,
            ..Default::default()
        };

        let worker_done = Arc::new((Mutex::new(false), Condvar::new()));
        let guard = Arc::new(Self {
            store,
            state: Arc::new((Mutex::new(inner), Condvar::new())),
            tick_cb: Mutex::new(None),
            worker: Mutex::new(None),
            worker_done: Arc::clone(&worker_done),
        });

        let worker = Arc::clone(&guard);
        let done_flag = worker_done;
        let handle = std::thread::Builder::new()
            .name("windeck-proxy-traffic".into())
            .spawn(move || {
                struct DoneNotifier(Arc<(Mutex<bool>, Condvar)>);
                impl Drop for DoneNotifier {
                    fn drop(&mut self) {
                        let mut done = self.0 .0.lock();
                        *done = true;
                        self.0 .1.notify_all();
                    }
                }
                let _notifier = DoneNotifier(done_flag);
                worker.worker_loop();
            })
            .ok();
        *guard.worker.lock() = handle;

        guard
    }

    pub fn set_tick_callback(&self, cb: ProxyTrafficTickCallback) {
        *self.tick_cb.lock() = Some(cb);
    }

    pub fn config(&self) -> ProxyTrafficConfig {
        self.state.0.lock().config.clone()
    }

    pub fn status(&self) -> ProxyTrafficStatus {
        let mut inner = self.state.0.lock();
        if !inner.running {
            let topo = detect_topology(&inner.config);
            inner.topology = topo.to_public(topo.is_elevated);
        }
        let top_live_apps = Self::collect_top_live_apps(&inner.live_apps, 24);
        let top_nodes = Self::collect_top_nodes(&inner.top_nodes, 8);
        ProxyTrafficStatus {
            config: inner.config.clone(),
            running: inner.running,
            capture_mode: inner.capture_mode.clone(),
            status_note: inner.status_note.clone(),
            last_error: inner.last_error.clone(),
            topology: inner.topology.clone(),
            live_proxy_rx_bps: inner.live_proxy_rx_bps,
            live_proxy_tx_bps: inner.live_proxy_tx_bps,
            live_direct_rx_bps: inner.live_direct_rx_bps,
            live_direct_tx_bps: inner.live_direct_tx_bps,
            live_core_rx_bps: inner.live_core_rx_bps,
            live_core_tx_bps: inner.live_core_tx_bps,
            today: inner.today.clone(),
            month: inner.month.clone(),
            history: inner.history.iter().cloned().collect(),
            top_live_apps,
            top_nodes,
            quota_alert: inner.quota_alert.clone(),
        }
    }

    pub fn save_config(&self, cfg: ProxyTrafficConfig) -> AppResult<ProxyTrafficStatus> {
        let clean = sanitize_config(cfg);
        if clean.mode == "controller" && clean.enabled {
            let _ = parse_loopback_controller_url(&clean.controller_url)?;
        }
        save_config_to_store(&self.store, &clean)?;

        let (lock, cv) = &*self.state;
        {
            let mut inner = lock.lock();
            inner.config = clean;
            inner.generation = inner.generation.wrapping_add(1);
            if !inner.config.enabled {
                inner.live_proxy_rx_bps = 0;
                inner.live_proxy_tx_bps = 0;
                inner.live_direct_rx_bps = 0;
                inner.live_direct_tx_bps = 0;
                inner.live_core_rx_bps = 0;
                inner.live_core_tx_bps = 0;
                for app in inner.live_apps.values_mut() {
                    app.live_proxy_rx_bps = 0;
                    app.live_proxy_tx_bps = 0;
                    app.live_direct_rx_bps = 0;
                    app.live_direct_tx_bps = 0;
                    app.active_conns = 0;
                }
            }
            cv.notify_all();
        }
        // Flush any dirty deltas before returning updated status
        self.flush_pending_to_store();
        Ok(self.status())
    }

    pub fn query_report(&self, range: &str) -> AppResult<ProxyTrafficReport> {
        self.flush_pending_to_store();
        let mut rep = self.store.query_proxy_traffic_report(range)?;
        let inner = self.state.0.lock();
        // Overlay real-time speed & active connections onto the SQLite report rows
        for app in &mut rep.apps {
            if let Some(live) = inner.live_apps.get(&app.app_key) {
                app.live_proxy_rx_bps = live.live_proxy_rx_bps;
                app.live_proxy_tx_bps = live.live_proxy_tx_bps;
                app.live_direct_rx_bps = live.live_direct_rx_bps;
                app.live_direct_tx_bps = live.live_direct_tx_bps;
                app.active_conns = live.active_conns;
                if app.top_nodes.is_empty() && !live.top_nodes.is_empty() {
                    app.top_nodes = live.top_nodes.clone();
                }
            }
        }
        Ok(rep)
    }

    pub fn clear_history(&self) -> AppResult<ProxyTrafficStatus> {
        let (lock, _) = &*self.state;
        {
            let mut inner = lock.lock();
            inner.pending_app_deltas.clear();
            inner.pending_hourly_deltas.clear();
            inner.today = ProxyTrafficSummary::default();
            inner.month = ProxyTrafficSummary::default();
            inner.top_nodes.clear();
            inner.quota_alert = None;
            for app in inner.live_apps.values_mut() {
                app.today_proxy_rx = 0;
                app.today_proxy_tx = 0;
                app.today_direct_rx = 0;
                app.today_direct_tx = 0;
                app.today_lan_rx = 0;
                app.today_lan_tx = 0;
            }
            inner.live_apps.retain(|_, v| {
                v.live_proxy_rx_bps > 0 || v.live_proxy_tx_bps > 0 || v.active_conns > 0
            });
        }
        self.store.clear_proxy_traffic_history()?;
        save_quota_alert_state(&self.store, &QuotaAlertState::default());
        Ok(self.status())
    }

    pub fn stop(&self) {
        let (lock, cv) = &*self.state;
        {
            let mut inner = lock.lock();
            inner.shutdown = true;
            inner.generation = inner.generation.wrapping_add(1);
            cv.notify_all();
        }
        // Synchronously terminate the kernel-global ETW session so it NEVER leaks on exit
        // and any blocked `ProcessTrace` call unblocks immediately.
        #[cfg(windows)]
        etw_session::stop_session_by_name_now();

        if let Some(handle) = self.worker.lock().take() {
            if handle.thread().id() != std::thread::current().id() {
                let (done_lock, done_cv) = &*self.worker_done;
                let mut done = done_lock.lock();
                if !*done {
                    let _ = done_cv.wait_for(&mut done, Duration::from_secs(3));
                }
                let finished = *done;
                drop(done);
                if finished {
                    let _ = handle.join();
                }
            }
        }
        self.flush_pending_to_store();
    }

    fn flush_pending_to_store(&self) {
        let (apps, hours) = {
            let mut inner = self.state.0.lock();
            if inner.pending_app_deltas.is_empty() && inner.pending_hourly_deltas.is_empty() {
                return;
            }
            let apps: Vec<ProxyTrafficAppDelta> =
                inner.pending_app_deltas.drain().map(|(_, v)| v).collect();
            let hours: Vec<ProxyTrafficHourlyDelta> =
                inner.pending_hourly_deltas.drain().map(|(_, v)| v).collect();
            (apps, hours)
        };
        let _ = self.store.record_proxy_traffic_deltas(&apps, &hours);
    }

    fn collect_top_live_apps(
        live_apps: &HashMap<String, LiveAppTracker>,
        limit: usize,
    ) -> Vec<ProxyTrafficAppStat> {
        let mut items: Vec<ProxyTrafficAppStat> = live_apps
            .values()
            .filter(|a| {
                a.today_proxy_rx + a.today_proxy_tx > 0
                    || a.live_proxy_rx_bps + a.live_proxy_tx_bps > 0
                    || a.active_conns > 0
            })
            .map(|a| ProxyTrafficAppStat {
                app_key: a.app_key.clone(),
                app_name: a.app_name.clone(),
                app_path: a.app_path.clone(),
                proxy_rx: a.today_proxy_rx,
                proxy_tx: a.today_proxy_tx,
                direct_rx: a.today_direct_rx,
                direct_tx: a.today_direct_tx,
                lan_rx: a.today_lan_rx,
                lan_tx: a.today_lan_tx,
                live_proxy_rx_bps: a.live_proxy_rx_bps,
                live_proxy_tx_bps: a.live_proxy_tx_bps,
                live_direct_rx_bps: a.live_direct_rx_bps,
                live_direct_tx_bps: a.live_direct_tx_bps,
                active_conns: a.active_conns,
                top_nodes: a.top_nodes.clone(),
                last_seen_at: a.last_seen_at.clone(),
            })
            .collect();
        items.sort_by(|a, b| {
            (b.proxy_rx + b.proxy_tx)
                .cmp(&(a.proxy_rx + a.proxy_tx))
                .then_with(|| {
                    (b.live_proxy_rx_bps + b.live_proxy_tx_bps)
                        .cmp(&(a.live_proxy_rx_bps + a.live_proxy_tx_bps))
                })
        });
        items.truncate(limit);
        items
    }

    fn collect_top_nodes(
        nodes: &HashMap<String, (u64, u64)>,
        limit: usize,
    ) -> Vec<ProxyTrafficNodeStat> {
        let mut out: Vec<ProxyTrafficNodeStat> = nodes
            .iter()
            .filter(|(_, (rx, tx))| *rx + *tx > 0)
            .map(|(name, &(rx, tx))| ProxyTrafficNodeStat {
                name: name.clone(),
                rx,
                tx,
            })
            .collect();
        out.sort_by(|a, b| (b.rx + b.tx).cmp(&(a.rx + a.tx)));
        out.truncate(limit);
        out
    }

    fn worker_loop(self: Arc<Self>) {
        let mut proc_cache: HashMap<u32, CachedProcInfo> = HashMap::new();
        let mut last_prune_day = String::new();

        loop {
            // 1. Park silently on Condvar when disabled
            let (cfg, generation) = {
                let (lock, cv) = &*self.state;
                let mut inner = lock.lock();
                while !inner.shutdown && !inner.config.enabled {
                    inner.running = false;
                    inner.capture_mode = "idle".into();
                    inner.status_note =
                        "监控未开启（开启后自动记录每个软件消耗的梯子流量与历史记录）".into();
                    inner.last_error = None;
                    cv.wait(&mut inner);
                }
                if inner.shutdown {
                    return;
                }
                (inner.config.clone(), inner.generation)
            };

            // 2. Refresh topology and start capture engine for this generation
            let initial_topo = Arc::new(detect_topology(&cfg));
            #[cfg(windows)]
            let etw_shared = Arc::new(EtwSharedState {
                topology: Mutex::new(Arc::clone(&initial_topo)),
                mode_global: AtomicBool::new(cfg.mode == "global"),
                self_pid: std::process::id(),
                acc: Mutex::new(EtwAccumulator::default()),
            });

            #[cfg(windows)]
            let mut active_etw: Option<etw_session::ActiveEtwSession> = None;
            let mut last_error: Option<String> = None;
            let mut etw_capable = initial_topo.is_elevated;

            let (capture_mode, status_note) = if cfg.mode == "controller" {
                match parse_loopback_controller_url(&cfg.controller_url) {
                    Ok((host, port)) => (
                        "controller_api".to_string(),
                        format!("已接入本地控制器 {host}:{port}（规则级精准区分代理/直连）"),
                    ),
                    Err(e) => {
                        last_error = Some(e.to_string());
                        (
                            "controller_api".to_string(),
                            "控制器地址未配置或无效".to_string(),
                        )
                    }
                }
            } else {
                #[cfg(windows)]
                {
                    match etw_session::start(Arc::clone(&etw_shared)) {
                        etw_session::EtwStartOutcome::Started(sess) => {
                            active_etw = Some(sess);
                            etw_capable = true;
                            if cfg.mode == "global" {
                                (
                                    "etw_global".to_string(),
                                    "Windows 内核 ETW 采集中（全局模式：TUN 与本地代理流量全量计入）".to_string(),
                                )
                            } else {
                                (
                                    "etw_split".to_string(),
                                    "Windows 内核 ETW 采集中（分流模式：自动排除大陆直连 IP）".to_string(),
                                )
                            }
                        }
                        etw_session::EtwStartOutcome::AccessDenied => {
                            etw_capable = false;
                            (
                                "fallback_nic".to_string(),
                                "标准用户降级模式：仅统计 TUN 网卡总流量与活动连接（以管理员运行或启用 Clash 控制器 API 可精确到每个软件字节数）".to_string(),
                            )
                        }
                        etw_session::EtwStartOutcome::Failed(msg) => {
                            last_error = Some(msg);
                            (
                                "fallback_nic".to_string(),
                                "ETW 启动异常，已自动降级为 TUN 网卡总流量采集".to_string(),
                            )
                        }
                    }
                }
                #[cfg(not(windows))]
                {
                    (
                        "fallback_nic".to_string(),
                        "非 Windows 平台降级模式".to_string(),
                    )
                }
            };

            {
                let mut inner = self.state.0.lock();
                inner.running = true;
                inner.capture_mode = capture_mode.clone();
                inner.status_note = status_note.clone();
                inner.last_error = last_error.clone();
                inner.topology = initial_topo.to_public(etw_capable);
            }

            // State scoped to one active session generation
            let mut last_tick = Instant::now();
            let mut last_flush = Instant::now();
            let mut last_topo_refresh = Instant::now();
            let mut current_topo = initial_topo;
            let mut prev_ctrl_conns: HashMap<String, (u64, u64)> = HashMap::new();
            let mut prev_nic_octets = read_tun_and_phys_octets(current_topo.tun_adapter.as_deref());
            let mut quota_state = load_quota_alert_state(&self.store);

            // 3. Active sampling loop
            loop {
                let stop_now = {
                    let (lock, cv) = &*self.state;
                    let mut inner = lock.lock();
                    if !inner.shutdown && inner.generation == generation && inner.config.enabled {
                        let _ = cv.wait_for(&mut inner, TICK_INTERVAL);
                    }
                    inner.shutdown || inner.generation != generation || !inner.config.enabled
                };
                if stop_now {
                    break;
                }

                let now_inst = Instant::now();
                let dt_secs = now_inst.duration_since(last_tick).as_secs_f64().max(0.25);
                last_tick = now_inst;

                // Refresh topology every 5 seconds
                if now_inst.duration_since(last_topo_refresh) >= TOPOLOGY_REFRESH_INTERVAL {
                    let next_topo = Arc::new(detect_topology(&cfg));
                    #[cfg(windows)]
                    {
                        *etw_shared.topology.lock() = Arc::clone(&next_topo);
                    }
                    current_topo = next_topo;
                    last_topo_refresh = now_inst;
                    // Prune stale PID cache entries older than 90s
                    proc_cache.retain(|_, v| now_inst.duration_since(v.resolved_at) < Duration::from_secs(90));
                }

                let today_day = local_day_str();
                let month_str = local_month_str();
                let hour_key = local_hour_key();
                let now_iso = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();

                // Per-tick normalized app deltas
                let mut tick_apps: HashMap<String, (String, String, u64, u64, u64, u64, u64, u64, Vec<String>)> =
                    HashMap::new();
                let mut tick_proxy_rx = 0u64;
                let mut tick_proxy_tx = 0u64;
                let mut tick_direct_rx = 0u64;
                let mut tick_direct_tx = 0u64;
                let mut tick_core_rx = 0u64;
                let mut tick_core_tx = 0u64;
                let mut tick_active_conns_by_app: HashMap<String, u32> = HashMap::new();
                let mut tick_node_deltas: HashMap<String, (u64, u64)> = HashMap::new();
                let mut tick_err: Option<String> = None;

                if capture_mode == "controller_api" {
                    match parse_loopback_controller_url(&cfg.controller_url).and_then(|(h, p)| {
                        let body = winhttp_loopback_get(&h, p, "/connections", &cfg.controller_secret, 1500)?;
                        parse_clash_connections_json(&body)
                    }) {
                        Ok(conns) => {
                            let mut next_prev = HashMap::with_capacity(conns.len());
                            for c in conns {
                                if c.is_reject {
                                    continue;
                                }
                                let (du, dd) = match prev_ctrl_conns.get(&c.id) {
                                    Some(&(pu, pd)) => {
                                        (c.upload.saturating_sub(pu), c.download.saturating_sub(pd))
                                    }
                                    None => {
                                        // First time seeing this connection: if small (< 2 MB) count as fresh connection bytes;
                                        // if huge pre-existing connection from before monitoring started, baseline it to avoid spike!
                                        if prev_ctrl_conns.is_empty() && (c.upload + c.download) > 2 * 1024 * 1024 {
                                            (0, 0)
                                        } else {
                                            (c.upload, c.download)
                                        }
                                    }
                                };
                                next_prev.insert(c.id.clone(), (c.upload, c.download));
                                if c.is_proxy {
                                    *tick_active_conns_by_app.entry(c.app_key.clone()).or_insert(0) += 1;
                                }
                                if du == 0 && dd == 0 {
                                    continue;
                                }
                                let entry = tick_apps.entry(c.app_key.clone()).or_insert_with(|| {
                                    (c.app_name.clone(), c.app_path.clone(), 0, 0, 0, 0, 0, 0, Vec::new())
                                });
                                if c.is_proxy {
                                    entry.2 = entry.2.saturating_add(dd);
                                    entry.3 = entry.3.saturating_add(du);
                                    tick_proxy_rx = tick_proxy_rx.saturating_add(dd);
                                    tick_proxy_tx = tick_proxy_tx.saturating_add(du);
                                    if let Some(node) = c.node_name {
                                        if !entry.8.contains(&node) && entry.8.len() < 4 {
                                            entry.8.push(node.clone());
                                        }
                                        let ne = tick_node_deltas.entry(node).or_insert((0, 0));
                                        ne.0 = ne.0.saturating_add(dd);
                                        ne.1 = ne.1.saturating_add(du);
                                    }
                                } else {
                                    entry.4 = entry.4.saturating_add(dd);
                                    entry.5 = entry.5.saturating_add(du);
                                    tick_direct_rx = tick_direct_rx.saturating_add(dd);
                                    tick_direct_tx = tick_direct_tx.saturating_add(du);
                                }
                            }
                            prev_ctrl_conns = next_prev;
                        }
                        Err(e) => {
                            tick_err = Some(e.to_string());
                        }
                    }
                } else if capture_mode == "etw_split" || capture_mode == "etw_global" {
                    #[cfg(windows)]
                    {
                        let drained = {
                            let mut acc = etw_shared.acc.lock();
                            std::mem::take(&mut *acc)
                        };
                        tick_core_rx = drained.core_proxy_rx;
                        tick_core_tx = drained.core_proxy_tx;

                        for (pid, d) in drained.by_pid {
                            let info = proc_cache.entry(pid).or_insert_with(|| {
                                let (k, n, p) = query_process_image_info(pid);
                                CachedProcInfo {
                                    app_key: k,
                                    app_name: n,
                                    app_path: p,
                                    resolved_at: now_inst,
                                }
                            });
                            let entry = tick_apps.entry(info.app_key.clone()).or_insert_with(|| {
                                (
                                    info.app_name.clone(),
                                    info.app_path.clone(),
                                    0,
                                    0,
                                    0,
                                    0,
                                    0,
                                    0,
                                    Vec::new(),
                                )
                            });
                            entry.2 = entry.2.saturating_add(d.proxy_rx);
                            entry.3 = entry.3.saturating_add(d.proxy_tx);
                            entry.4 = entry.4.saturating_add(d.direct_rx);
                            entry.5 = entry.5.saturating_add(d.direct_tx);
                            entry.6 = entry.6.saturating_add(d.lan_rx);
                            entry.7 = entry.7.saturating_add(d.lan_tx);

                            tick_proxy_rx = tick_proxy_rx.saturating_add(d.proxy_rx);
                            tick_proxy_tx = tick_proxy_tx.saturating_add(d.proxy_tx);
                            tick_direct_rx = tick_direct_rx.saturating_add(d.direct_rx);
                            tick_direct_tx = tick_direct_tx.saturating_add(d.direct_tx);
                        }

                        // Refresh active proxy TCP connection counts per app
                        for (pid, cnt) in count_active_proxy_connections_by_pid(&current_topo) {
                            let info = proc_cache.entry(pid).or_insert_with(|| {
                                let (k, n, p) = query_process_image_info(pid);
                                CachedProcInfo {
                                    app_key: k,
                                    app_name: n,
                                    app_path: p,
                                    resolved_at: now_inst,
                                }
                            });
                            *tick_active_conns_by_app.entry(info.app_key.clone()).or_insert(0) += cnt;
                        }
                    }
                } else {
                    // Fallback unprivileged NIC counter mode
                    let cur = read_tun_and_phys_octets(current_topo.tun_adapter.as_deref());
                    let d_tun_rx = cur.0.saturating_sub(prev_nic_octets.0);
                    let d_tun_tx = cur.1.saturating_sub(prev_nic_octets.1);
                    let d_phys_rx = cur.2.saturating_sub(prev_nic_octets.2);
                    let d_phys_tx = cur.3.saturating_sub(prev_nic_octets.3);
                    prev_nic_octets = cur;

                    tick_proxy_rx = d_tun_rx;
                    tick_proxy_tx = d_tun_tx;
                    tick_direct_rx = d_phys_rx.saturating_sub(d_tun_rx);
                    tick_direct_tx = d_phys_tx.saturating_sub(d_tun_tx);
                    tick_core_rx = d_tun_rx;
                    tick_core_tx = d_tun_tx;

                    for (pid, cnt) in count_active_proxy_connections_by_pid(&current_topo) {
                        let info = proc_cache.entry(pid).or_insert_with(|| {
                            let (k, n, p) = query_process_image_info(pid);
                            CachedProcInfo {
                                app_key: k,
                                app_name: n,
                                app_path: p,
                                resolved_at: now_inst,
                            }
                        });
                        *tick_active_conns_by_app.entry(info.app_key.clone()).or_insert(0) += cnt;
                        tick_apps.entry(info.app_key.clone()).or_insert_with(|| {
                            (
                                info.app_name.clone(),
                                info.app_path.clone(),
                                0,
                                0,
                                0,
                                0,
                                0,
                                0,
                                Vec::new(),
                            )
                        });
                    }
                }

                // Compute live rates
                let live_proxy_rx_bps = (tick_proxy_rx as f64 / dt_secs).round() as u64;
                let live_proxy_tx_bps = (tick_proxy_tx as f64 / dt_secs).round() as u64;
                let live_direct_rx_bps = (tick_direct_rx as f64 / dt_secs).round() as u64;
                let live_direct_tx_bps = (tick_direct_tx as f64 / dt_secs).round() as u64;
                let live_core_rx_bps = (tick_core_rx as f64 / dt_secs).round() as u64;
                let live_core_tx_bps = (tick_core_tx as f64 / dt_secs).round() as u64;

                let rate_point = ProxyTrafficRatePoint {
                    ts_ms: now_unix_ms(),
                    proxy_rx_bps: live_proxy_rx_bps,
                    proxy_tx_bps: live_proxy_tx_bps,
                    direct_rx_bps: live_direct_rx_bps,
                    direct_tx_bps: live_direct_tx_bps,
                };

                // Update shared GuardInner and check quota alerts
                let mut new_quota_notify: Option<String> = None;
                let tick_payload = {
                    let mut inner = self.state.0.lock();

                    // Handle calendar day / month rollover seamlessly
                    if inner.current_day != today_day {
                        inner.current_day = today_day.clone();
                        inner.today = ProxyTrafficSummary::default();
                        inner.top_nodes.clear();
                        inner.quota_alert = None;
                        for app in inner.live_apps.values_mut() {
                            app.today_proxy_rx = 0;
                            app.today_proxy_tx = 0;
                            app.today_direct_rx = 0;
                            app.today_direct_tx = 0;
                            app.today_lan_rx = 0;
                            app.today_lan_tx = 0;
                        }
                    }
                    if inner.current_month != month_str {
                        inner.current_month = month_str.clone();
                        inner.month = ProxyTrafficSummary::default();
                    }

                    // Decay previous tick rates before applying this tick
                    for app in inner.live_apps.values_mut() {
                        app.live_proxy_rx_bps = 0;
                        app.live_proxy_tx_bps = 0;
                        app.live_direct_rx_bps = 0;
                        app.live_direct_tx_bps = 0;
                        app.active_conns = tick_active_conns_by_app
                            .get(&app.app_key)
                            .copied()
                            .unwrap_or(0);
                    }

                    for (app_key, (app_name, app_path, prx, ptx, drx, dtx, lrx, ltx, nodes)) in tick_apps {
                        let conns = tick_active_conns_by_app.get(&app_key).copied().unwrap_or(0);
                        let live = inner.live_apps.entry(app_key.clone()).or_insert_with(|| {
                            LiveAppTracker {
                                app_key: app_key.clone(),
                                app_name: app_name.clone(),
                                app_path: app_path.clone(),
                                ..Default::default()
                            }
                        });
                        if !app_name.is_empty() {
                            live.app_name = app_name.clone();
                        }
                        if !app_path.is_empty() {
                            live.app_path = app_path.clone();
                        }
                        live.today_proxy_rx = live.today_proxy_rx.saturating_add(prx);
                        live.today_proxy_tx = live.today_proxy_tx.saturating_add(ptx);
                        live.today_direct_rx = live.today_direct_rx.saturating_add(drx);
                        live.today_direct_tx = live.today_direct_tx.saturating_add(dtx);
                        live.today_lan_rx = live.today_lan_rx.saturating_add(lrx);
                        live.today_lan_tx = live.today_lan_tx.saturating_add(ltx);
                        live.live_proxy_rx_bps = (prx as f64 / dt_secs).round() as u64;
                        live.live_proxy_tx_bps = (ptx as f64 / dt_secs).round() as u64;
                        live.live_direct_rx_bps = (drx as f64 / dt_secs).round() as u64;
                        live.live_direct_tx_bps = (dtx as f64 / dt_secs).round() as u64;
                        live.active_conns = conns;
                        for n in nodes {
                            if !live.top_nodes.contains(&n) && live.top_nodes.len() < 4 {
                                live.top_nodes.push(n);
                            }
                        }
                        if prx + ptx + drx + dtx + lrx + ltx > 0 {
                            live.last_seen_at = now_iso.clone();
                            let pend = inner
                                .pending_app_deltas
                                .entry((today_day.clone(), app_key.clone()))
                                .or_insert_with(|| ProxyTrafficAppDelta {
                                    day: today_day.clone(),
                                    app_key: app_key.clone(),
                                    app_name: app_name.clone(),
                                    app_path: app_path.clone(),
                                    last_seen_at: now_iso.clone(),
                                    ..Default::default()
                                });
                            if !app_path.is_empty() {
                                pend.app_path = app_path;
                            }
                            pend.proxy_rx = pend.proxy_rx.saturating_add(prx);
                            pend.proxy_tx = pend.proxy_tx.saturating_add(ptx);
                            pend.direct_rx = pend.direct_rx.saturating_add(drx);
                            pend.direct_tx = pend.direct_tx.saturating_add(dtx);
                            pend.lan_rx = pend.lan_rx.saturating_add(lrx);
                            pend.lan_tx = pend.lan_tx.saturating_add(ltx);
                            pend.last_seen_at = now_iso.clone();
                        }
                    }

                    for (node, (nrx, ntx)) in tick_node_deltas {
                        let e = inner.top_nodes.entry(node).or_insert((0, 0));
                        e.0 = e.0.saturating_add(nrx);
                        e.1 = e.1.saturating_add(ntx);
                    }

                    if tick_proxy_rx + tick_proxy_tx + tick_direct_rx + tick_direct_tx + tick_core_rx + tick_core_tx > 0 {
                        let h = inner
                            .pending_hourly_deltas
                            .entry(hour_key.clone())
                            .or_insert_with(|| ProxyTrafficHourlyDelta {
                                hour_key: hour_key.clone(),
                                ..Default::default()
                            });
                        h.proxy_rx = h.proxy_rx.saturating_add(tick_proxy_rx);
                        h.proxy_tx = h.proxy_tx.saturating_add(tick_proxy_tx);
                        h.direct_rx = h.direct_rx.saturating_add(tick_direct_rx);
                        h.direct_tx = h.direct_tx.saturating_add(tick_direct_tx);
                        h.core_rx = h.core_rx.saturating_add(tick_core_rx);
                        h.core_tx = h.core_tx.saturating_add(tick_core_tx);
                    }

                    inner.today.proxy_rx = inner.today.proxy_rx.saturating_add(tick_proxy_rx);
                    inner.today.proxy_tx = inner.today.proxy_tx.saturating_add(tick_proxy_tx);
                    inner.today.direct_rx = inner.today.direct_rx.saturating_add(tick_direct_rx);
                    inner.today.direct_tx = inner.today.direct_tx.saturating_add(tick_direct_tx);
                    inner.today.core_rx = inner.today.core_rx.saturating_add(tick_core_rx);
                    inner.today.core_tx = inner.today.core_tx.saturating_add(tick_core_tx);
                    inner.today.app_count = inner
                        .live_apps
                        .values()
                        .filter(|a| a.today_proxy_rx + a.today_proxy_tx > 0)
                        .count();

                    inner.month.proxy_rx = inner.month.proxy_rx.saturating_add(tick_proxy_rx);
                    inner.month.proxy_tx = inner.month.proxy_tx.saturating_add(tick_proxy_tx);
                    inner.month.direct_rx = inner.month.direct_rx.saturating_add(tick_direct_rx);
                    inner.month.direct_tx = inner.month.direct_tx.saturating_add(tick_direct_tx);
                    inner.month.core_rx = inner.month.core_rx.saturating_add(tick_core_rx);
                    inner.month.core_tx = inner.month.core_tx.saturating_add(tick_core_tx);

                    inner.live_proxy_rx_bps = live_proxy_rx_bps;
                    inner.live_proxy_tx_bps = live_proxy_tx_bps;
                    inner.live_direct_rx_bps = live_direct_rx_bps;
                    inner.live_direct_tx_bps = live_direct_tx_bps;
                    inner.live_core_rx_bps = live_core_rx_bps;
                    inner.live_core_tx_bps = live_core_tx_bps;
                    inner.topology = current_topo.to_public(etw_capable);
                    inner.last_error = tick_err;

                    inner.history.push_back(rate_point.clone());
                    while inner.history.len() > MAX_HISTORY_POINTS {
                        inner.history.pop_front();
                    }

                    // Check optional daily / monthly quota thresholds (max 1 alert per day/month)
                    let today_proxy_total = inner.today.proxy_rx + inner.today.proxy_tx;
                    let month_proxy_total = inner.month.proxy_rx + inner.month.proxy_tx;
                    if cfg.daily_quota_gb > 0.0
                        && (today_proxy_total as f64) >= cfg.daily_quota_gb * BYTES_PER_GIB
                    {
                        let msg = format!(
                            "今日梯子流量已达 {:.2} GB（超过设定的 {:.1} GB 警戒线）",
                            today_proxy_total as f64 / BYTES_PER_GIB,
                            cfg.daily_quota_gb
                        );
                        inner.quota_alert = Some(msg.clone());
                        if cfg.notify_on_quota && quota_state.last_daily_alert_day != today_day {
                            quota_state.last_daily_alert_day = today_day.clone();
                            new_quota_notify = Some(msg);
                        }
                    } else if cfg.monthly_quota_gb > 0.0
                        && (month_proxy_total as f64) >= cfg.monthly_quota_gb * BYTES_PER_GIB
                    {
                        let msg = format!(
                            "本月梯子流量已达 {:.2} GB（超过设定的 {:.1} GB 配额）",
                            month_proxy_total as f64 / BYTES_PER_GIB,
                            cfg.monthly_quota_gb
                        );
                        inner.quota_alert = Some(msg.clone());
                        if cfg.notify_on_quota && quota_state.last_monthly_alert_month != month_str {
                            quota_state.last_monthly_alert_month = month_str.clone();
                            new_quota_notify = Some(msg);
                        }
                    } else {
                        inner.quota_alert = None;
                    }

                    ProxyTrafficTick {
                        running: true,
                        capture_mode: inner.capture_mode.clone(),
                        status_note: inner.status_note.clone(),
                        last_error: inner.last_error.clone(),
                        topology: inner.topology.clone(),
                        live_proxy_rx_bps,
                        live_proxy_tx_bps,
                        live_direct_rx_bps,
                        live_direct_tx_bps,
                        live_core_rx_bps,
                        live_core_tx_bps,
                        today: inner.today.clone(),
                        month: inner.month.clone(),
                        point: rate_point,
                        top_live_apps: Self::collect_top_live_apps(&inner.live_apps, 24),
                        top_nodes: Self::collect_top_nodes(&inner.top_nodes, 8),
                        quota_alert: inner.quota_alert.clone(),
                    }
                };

                if let Some(ref msg) = new_quota_notify {
                    save_quota_alert_state(&self.store, &quota_state);
                    crate::core::ip_guard::send_windows_balloon(
                        "WinDeck 梯子流量配额提醒",
                        msg,
                        true,
                        false,
                    );
                }

                // Notify frontend / tray listener
                if let Some(cb) = self.tick_cb.lock().clone() {
                    cb(&tick_payload, new_quota_notify.as_deref());
                }

                // Periodic SQLite flush + daily retention pruning
                if now_inst.duration_since(last_flush) >= FLUSH_INTERVAL {
                    self.flush_pending_to_store();
                    last_flush = now_inst;
                    if last_prune_day != today_day {
                        let _ = self.store.prune_proxy_traffic_older_than(cfg.retention_days);
                        last_prune_day = today_day;
                    }
                }
            }

            // 4. Clean teardown of ETW session & final SQLite flush on config change or shutdown
            #[cfg(windows)]
            if let Some(sess) = active_etw.take() {
                sess.stop();
            }
            self.flush_pending_to_store();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_topology() -> TopologyMatcher {
        let mut topo = TopologyMatcher::default();
        topo.tun_ips.insert("172.18.0.1".parse().unwrap());
        topo.lan_ips.insert("192.168.1.50".parse().unwrap());
        topo.proxy_ports.insert(10808);
        topo.proxy_ports.insert(7897);
        topo.proxy_core_pids.insert(11464); // sing-box.exe
        topo.proxy_core_pids.insert(36408); // xray.exe
        topo
    }

    #[test]
    fn classifies_tun_split_global_loopback_and_core_without_double_counting() {
        let topo = sample_topology();
        let self_pid = 9999;

        // 1. Chrome -> YouTube overseas via TUN (split mode) => Proxy
        assert_eq!(
            classify_etw_event(
                2001,
                self_pid,
                true,
                "172.18.0.1".parse().unwrap(),
                "142.250.190.46".parse().unwrap(),
                54321,
                443,
                &topo,
                false,
            ),
            TrafficBucket::Proxy
        );

        // 2. Recv event with swapped saddr/daddr (remote -> TUN) => still Proxy
        assert_eq!(
            classify_etw_event(
                2001,
                self_pid,
                false,
                "142.250.190.46".parse().unwrap(),
                "172.18.0.1".parse().unwrap(),
                443,
                54321,
                &topo,
                false,
            ),
            TrafficBucket::Proxy
        );

        // 3. WeChat -> China Mainland IP via TUN (split mode) => Direct (excluded from proxy!)
        assert_eq!(
            classify_etw_event(
                2002,
                self_pid,
                true,
                "172.18.0.1".parse().unwrap(),
                "223.5.5.5".parse().unwrap(),
                55000,
                443,
                &topo,
                false,
            ),
            TrafficBucket::Direct
        );

        // 4. WeChat -> China Mainland IP via TUN (global mode) => Proxy
        assert_eq!(
            classify_etw_event(
                2002,
                self_pid,
                true,
                "172.18.0.1".parse().unwrap(),
                "223.5.5.5".parse().unwrap(),
                55000,
                443,
                &topo,
                true,
            ),
            TrafficBucket::Proxy
        );

        // 5. App -> Mihomo Fake-IP (198.18.0.55) => Proxy
        assert_eq!(
            classify_etw_event(
                2003,
                self_pid,
                true,
                "172.18.0.1".parse().unwrap(),
                "198.18.0.55".parse().unwrap(),
                51000,
                443,
                &topo,
                false,
            ),
            TrafficBucket::Proxy
        );

        // 6. App -> local proxy port 127.0.0.1:10808 => Proxy
        assert_eq!(
            classify_etw_event(
                2004,
                self_pid,
                true,
                "127.0.0.1".parse().unwrap(),
                "127.0.0.1".parse().unwrap(),
                52000,
                10808,
                &topo,
                false,
            ),
            TrafficBucket::Proxy
        );

        // 7. Proxy core sing-box -> xray on loopback => Ignore (no double counting!)
        assert_eq!(
            classify_etw_event(
                11464,
                self_pid,
                true,
                "127.0.0.1".parse().unwrap(),
                "127.0.0.1".parse().unwrap(),
                53000,
                10808,
                &topo,
                false,
            ),
            TrafficBucket::Ignore
        );

        // 8. Proxy core xray -> overseas server on physical NIC => CoreProxy
        assert_eq!(
            classify_etw_event(
                36408,
                self_pid,
                true,
                "192.168.1.50".parse().unwrap(),
                "1.1.1.1".parse().unwrap(),
                53001,
                443,
                &topo,
                false,
            ),
            TrafficBucket::CoreProxy
        );

        // 9. App -> unrelated localhost IPC port 5173 => Lan
        assert_eq!(
            classify_etw_event(
                2005,
                self_pid,
                true,
                "127.0.0.1".parse().unwrap(),
                "127.0.0.1".parse().unwrap(),
                54000,
                5173,
                &topo,
                false,
            ),
            TrafficBucket::Lan
        );

        // 10. App -> LAN router 192.168.1.1 => Lan
        assert_eq!(
            classify_etw_event(
                2005,
                self_pid,
                true,
                "192.168.1.50".parse().unwrap(),
                "192.168.1.1".parse().unwrap(),
                54001,
                80,
                &topo,
                false,
            ),
            TrafficBucket::Lan
        );
    }

    #[test]
    fn loopback_controller_url_validation_blocks_remote_hosts() {
        assert_eq!(
            parse_loopback_controller_url("http://127.0.0.1:9090").unwrap(),
            ("127.0.0.1".into(), 9090)
        );
        assert_eq!(
            parse_loopback_controller_url("localhost:9097/").unwrap(),
            ("127.0.0.1".into(), 9097)
        );
        assert_eq!(
            parse_loopback_controller_url("http://[::1]:9090").unwrap(),
            ("::1".into(), 9090)
        );
        assert!(parse_loopback_controller_url("http://192.168.1.10:9090").is_err());
        assert!(parse_loopback_controller_url("https://127.0.0.1:9090").is_err());
        assert!(parse_loopback_controller_url("http://example.com:9090").is_err());
    }

    #[test]
    fn parses_system_proxy_ports_and_clash_connections() {
        assert_eq!(
            parse_system_proxy_ports("http=127.0.0.1:7897;https=127.0.0.1:7897;socks=127.0.0.1:7898"),
            vec![7897, 7898]
        );
        assert_eq!(parse_system_proxy_ports("127.0.0.1:10809"), vec![10809]);
        assert!(parse_system_proxy_ports("10.0.0.5:8080").is_empty());

        let sample = br#"{
            "connections": [
                {
                    "id": "c1",
                    "upload": 1200,
                    "download": 95000,
                    "chains": ["HK-01", "Proxy"],
                    "metadata": { "process": "chrome.exe", "processPath": "C:\\Chrome\\chrome.exe" }
                },
                {
                    "id": "c2",
                    "upload": 300,
                    "download": 40000,
                    "chains": ["DIRECT"],
                    "metadata": { "process": "WeChat.exe" }
                },
                {
                    "id": "c3",
                    "upload": 0,
                    "download": 0,
                    "chains": ["REJECT"],
                    "metadata": { "process": "ad.exe" }
                }
            ]
        }"#;
        let parsed = parse_clash_connections_json(sample).unwrap();
        assert_eq!(parsed.len(), 3);
        assert!(parsed[0].is_proxy);
        assert_eq!(parsed[0].node_name.as_deref(), Some("HK-01"));
        assert!(!parsed[1].is_proxy && !parsed[1].is_reject);
        assert!(parsed[2].is_reject);
    }

    #[test]
    fn tun_adapter_heuristic_distinguishes_tun_from_wsl() {
        assert!(is_likely_tun_adapter(
            "singbox_tun",
            "sing-tun Tunnel",
            Some(Ipv4Addr::new(172, 18, 0, 1)),
            30
        ));
        assert!(is_likely_tun_adapter(
            "Meta",
            "Wintun Userspace Tunnel",
            Some(Ipv4Addr::new(198, 18, 0, 1)),
            16
        ));
        assert!(!is_likely_tun_adapter(
            "vEthernet (WSL (Hyper-V firewall))",
            "Hyper-V Virtual Ethernet Adapter",
            Some(Ipv4Addr::new(172, 24, 0, 1)),
            20
        ));
        assert!(!is_likely_tun_adapter(
            "以太网",
            "Intel(R) Ethernet Controller I226-V",
            Some(Ipv4Addr::new(192, 168, 1, 50)),
            24
        ));
    }

    #[test]
    fn sanitize_config_strips_crlf_and_control_chars_from_secret() {
        let raw = ProxyTrafficConfig {
            controller_secret: "tok123\r\nX-Injected: evil\0\n".into(),
            controller_url: "http://127.0.0.1:9090\r\n".into(),
            pinned_tun_adapter: "Meta\r\n".into(),
            ..Default::default()
        };
        let clean = sanitize_config(raw);
        assert_eq!(clean.controller_secret, "tok123X-Injected: evil");
        assert!(!clean.controller_secret.contains('\r'));
        assert!(!clean.controller_secret.contains('\n'));
        assert!(!clean.controller_secret.contains('\0'));
        assert_eq!(clean.controller_url, "http://127.0.0.1:9090");
        assert_eq!(clean.pinned_tun_adapter, "Meta");
    }
}
