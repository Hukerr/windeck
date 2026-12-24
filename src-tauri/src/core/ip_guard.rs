//! Pure-Rust continuous IP change monitor (`IpGuard`).
//!
//! - Strictly opt-in (`enabled` defaults to `false`): zero automatic outbound requests and zero
//!   background wakeups (`Condvar`-parked thread) when disabled.
//! - Local LAN IPv4 detection uses a zero-packet UDP route lookup (`<0.1 ms`, offline-safe).
//! - Public exit IP lookup uses native WinHTTP (`WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY`, so Windows
//!   system proxy and VPN/TUN routes are honored accurately) against fixed HTTPS-443 read-only
//!   endpoints with redirects disabled, strict 16 KB response cap, and `IpAddr::from_str` validation.
//! - Persists baseline IP state & last 100 change events in SQLite `kv_store`, catching overnight
//!   ISP/node changes even across reboots.
//! - Fires native Windows tray balloon notifications (`Shell_NotifyIconW` `NIF_INFO`) when an IP
//!   changes, even after the main WebView2 window has been destroyed to tray.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Local};
use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::core::error::{AppError, AppResult};
use crate::core::store::Store;
use crate::core::types::{
    IpChangeEvent, IpGuardConfig, IpGuardSnapshot, IpGuardStatus, IpGuardTick,
};

pub mod weather;

pub const IP_GUARD_CONFIG_KEY: &str = "ip_guard_config";
pub const IP_GUARD_EVENTS_KEY: &str = "ip_guard_events";
const IP_GUARD_STATE_KEY: &str = "ip_guard_state";
const MAX_STORED_EVENTS: usize = 100;
#[cfg(windows)]
const MAX_IP_RESPONSE_BYTES: usize = 16 * 1024;

pub type IpGuardTickCallback = Arc<dyn Fn(&IpGuardTick, bool) + Send + Sync>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedIpState {
    #[serde(default)]
    cn_ip: Option<String>,
    #[serde(default)]
    cn_location: String,
    #[serde(default)]
    cn_country: Option<String>,
    #[serde(default)]
    cn_source: Option<String>,
    #[serde(default)]
    cn_since: Option<String>,
    #[serde(default)]
    public_ip: Option<String>,
    #[serde(default)]
    public_location: String,
    #[serde(default)]
    public_country: Option<String>,
    #[serde(default)]
    public_source: Option<String>,
    #[serde(default)]
    public_since: Option<String>,
    #[serde(default)]
    lan_ip: Option<String>,
    #[serde(default)]
    lan_adapter: Option<String>,
    #[serde(default)]
    lan_is_tun: bool,
    #[serde(default)]
    lan_since: Option<String>,
    #[serde(default)]
    tun_ip: Option<String>,
    #[serde(default)]
    tun_adapter: Option<String>,
    #[serde(default)]
    last_changed_kind: Option<String>,
    #[serde(default)]
    total_changes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicProbeResult {
    pub ip: String,
    pub location: String,
    pub country: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalIpv4Detection {
    pub lan_ip: Option<String>,
    pub lan_adapter: Option<String>,
    pub lan_is_tun: bool,
    pub tun_ip: Option<String>,
    pub tun_adapter: Option<String>,
}

fn sanitize_optional_ip(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    IpAddr::from_str(trimmed)
        .map(|p| p.to_string())
        .unwrap_or_default()
}

pub fn sanitize_config(mut cfg: IpGuardConfig) -> IpGuardConfig {
    cfg.interval_secs = cfg.interval_secs.clamp(10, 3600);
    cfg.probe_mode = match cfg.probe_mode.trim().to_ascii_lowercase().as_str() {
        "cn" => "cn".into(),
        "global" => "global".into(),
        _ => "both".into(),
    };
    cfg.expected_cn_ip = sanitize_optional_ip(&cfg.expected_cn_ip);
    cfg.expected_public_ip = sanitize_optional_ip(&cfg.expected_public_ip);
    if cfg.enabled && !cfg.watch_public && !cfg.watch_lan {
        cfg.watch_lan = true;
    }
    cfg
}

pub fn load_config(store: &Store) -> IpGuardConfig {
    store
        .get_kv(IP_GUARD_CONFIG_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<IpGuardConfig>(&raw).ok())
        .map(sanitize_config)
        .unwrap_or_default()
}

fn save_config(store: &Store, cfg: &IpGuardConfig) -> AppResult<()> {
    let raw = serde_json::to_string(cfg)
        .map_err(|e| AppError::System(format!("序列化 IP 监控配置失败: {e}")))?;
    store.set_kv(IP_GUARD_CONFIG_KEY, &raw)
}

fn load_events(store: &Store) -> Vec<IpChangeEvent> {
    store
        .get_kv(IP_GUARD_EVENTS_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<IpChangeEvent>>(&raw).ok())
        .map(|mut v| {
            v.truncate(MAX_STORED_EVENTS);
            v
        })
        .unwrap_or_default()
}

fn save_events(store: &Store, events: &[IpChangeEvent]) {
    if let Ok(raw) = serde_json::to_string(events) {
        let _ = store.set_kv(IP_GUARD_EVENTS_KEY, &raw);
    }
}

fn load_state(store: &Store) -> PersistedIpState {
    store
        .get_kv(IP_GUARD_STATE_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<PersistedIpState>(&raw).ok())
        .unwrap_or_default()
}

fn save_state(store: &Store, snap: &IpGuardSnapshot, total_changes: u64) {
    let st = PersistedIpState {
        cn_ip: snap.cn_ip.clone(),
        cn_location: snap.cn_location.clone(),
        cn_country: snap.cn_country.clone(),
        cn_source: snap.cn_source.clone(),
        cn_since: snap.cn_since.clone(),
        public_ip: snap.public_ip.clone(),
        public_location: snap.public_location.clone(),
        public_country: snap.public_country.clone(),
        public_source: snap.public_source.clone(),
        public_since: snap.public_since.clone(),
        lan_ip: snap.lan_ip.clone(),
        lan_adapter: snap.lan_adapter.clone(),
        lan_is_tun: snap.lan_is_tun,
        lan_since: snap.lan_since.clone(),
        tun_ip: snap.tun_ip.clone(),
        tun_adapter: snap.tun_adapter.clone(),
        last_changed_kind: snap.last_changed_kind.clone(),
        total_changes,
    };
    if let Ok(raw) = serde_json::to_string(&st) {
        let _ = store.set_kv(IP_GUARD_STATE_KEY, &raw);
    }
}

/// Masks middle host segment for screenshots/screen sharing while preserving change visibility.
/// E.g. `104.28.14.9` -> `104.28.*.9`, IPv6 `2408:8207::1234` -> `2408:8207:*:1234`.
pub fn mask_ip_addr(ip: &str) -> String {
    let t = ip.trim();
    if let Ok(IpAddr::V4(v4)) = IpAddr::from_str(t) {
        let [a, b, _, d] = v4.octets();
        return format!("{a}.{b}.*.{d}");
    }
    if let Ok(IpAddr::V6(v6)) = IpAddr::from_str(t) {
        let segs = v6.segments();
        return format!("{:x}:{:x}:*:{:x}", segs[0], segs[1], segs[7]);
    }
    t.to_string()
}

/// Detects whether an IPv4 belongs to common virtual TUN / overlay ranges
/// (`198.18.0.0/15` Clash/Meta fake-ip TUN or `100.64.0.0/10` Tailscale/CGNAT).
pub fn is_virtual_tun_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    (a == 198 && (b == 18 || b == 19)) || (a == 100 && (64..=127).contains(&b))
}

/// Also flags `/30`–`/32` point-to-point `172.16.0.0/12` interfaces commonly assigned by
/// `sing-box` / Clash / Mihomo TUN stacks (e.g. `172.18.0.1/30`, `172.19.0.1/30`).
pub fn is_virtual_tun_cidr(ip: Ipv4Addr, prefix_len: u8) -> bool {
    if is_virtual_tun_ipv4(ip) {
        return true;
    }
    let [a, b, _, _] = ip.octets();
    a == 172 && (16..=31).contains(&b) && prefix_len >= 30
}

fn is_virtual_tun_cidr_str(ip: &str, prefix_len: u8) -> bool {
    ip.parse::<Ipv4Addr>()
        .map(|v4| is_virtual_tun_cidr(v4, prefix_len))
        .unwrap_or(false)
}

fn detect_default_route_ipv4() -> Option<String> {
    for target in ["223.5.5.5:80", "1.1.1.1:80", "8.8.8.8:80"] {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
            if sock.connect(target).is_ok() {
                if let Ok(addr) = sock.local_addr() {
                    if let IpAddr::V4(v4) = addr.ip() {
                        if !v4.is_loopback() && !v4.is_unspecified() && !v4.is_link_local() {
                            return Some(v4.to_string());
                        }
                    }
                }
            }
        }
    }
    None
}

/// Resolves the preferred physical LAN IPv4 plus any active TUN/virtual default-route overlay.
pub fn select_local_ipv4_from_adapters(
    route_ip: Option<&str>,
    adapters: &[crate::core::win_util::ActiveIpv4Adapter],
) -> LocalIpv4Detection {
    let route_match = route_ip.and_then(|rip| adapters.iter().find(|a| a.ipv4 == rip));
    let route_is_virtual = match route_match {
        Some(a) => a.is_virtual || is_virtual_tun_cidr_str(&a.ipv4, a.prefix_len),
        None => route_ip
            .and_then(|s| s.parse::<Ipv4Addr>().ok())
            .map(is_virtual_tun_ipv4)
            .unwrap_or(false),
    };

    // Fast path: default route directly traverses a real physical NIC (no TUN hijack).
    if let Some(rm) = route_match {
        if !route_is_virtual {
            return LocalIpv4Detection {
                lan_ip: Some(rm.ipv4.clone()),
                lan_adapter: Some(rm.alias.clone()),
                lan_is_tun: false,
                tun_ip: None,
                tun_adapter: None,
            };
        }
    }

    // Prefer a real physical hardware adapter (Ethernet > Wi-Fi > other; tie-break by link speed).
    let mut best_phys: Option<(u8, u64, &crate::core::win_util::ActiveIpv4Adapter)> = None;
    for a in adapters {
        if a.is_virtual || is_virtual_tun_cidr_str(&a.ipv4, a.prefix_len) {
            continue;
        }
        let rank: u8 = match a.if_type {
            6 => 0,  // Ethernet
            71 => 1, // Wi-Fi
            _ => 2,
        };
        let better = match best_phys {
            None => true,
            Some((br, b_bps, _)) => rank < br || (rank == br && a.link_speed_bps > b_bps),
        };
        if better {
            best_phys = Some((rank, a.link_speed_bps, a));
        }
    }

    let (tun_ip, tun_adapter) = if route_is_virtual {
        (
            route_ip.map(str::to_string),
            route_match.map(|a| a.alias.clone()),
        )
    } else {
        (None, None)
    };

    if let Some((_, _, phys)) = best_phys {
        return LocalIpv4Detection {
            lan_ip: Some(phys.ipv4.clone()),
            lan_adapter: Some(phys.alias.clone()),
            lan_is_tun: false,
            tun_ip,
            tun_adapter,
        };
    }

    // Fallback when no physical adapter is up (e.g. VM/TUN-only environment).
    if let Some(rip) = route_ip {
        return LocalIpv4Detection {
            lan_ip: Some(rip.to_string()),
            lan_adapter: route_match.map(|a| a.alias.clone()),
            lan_is_tun: route_is_virtual,
            tun_ip,
            tun_adapter,
        };
    }
    if let Some(first) = adapters.first() {
        let is_v = first.is_virtual || is_virtual_tun_cidr_str(&first.ipv4, first.prefix_len);
        return LocalIpv4Detection {
            lan_ip: Some(first.ipv4.clone()),
            lan_adapter: Some(first.alias.clone()),
            lan_is_tun: is_v,
            tun_ip: if is_v { Some(first.ipv4.clone()) } else { None },
            tun_adapter: if is_v {
                Some(first.alias.clone())
            } else {
                None
            },
        };
    }
    LocalIpv4Detection::default()
}

/// Zero-packet pure-Win32 physical LAN + TUN route lookup (`< 1 ms`, offline-safe).
pub fn detect_local_ipv4_detailed() -> LocalIpv4Detection {
    let route_ip = detect_default_route_ipv4();
    let adapters = crate::core::win_util::enumerate_active_ipv4_adapters_native();
    select_local_ipv4_from_adapters(route_ip.as_deref(), &adapters)
}

fn validate_public_ip_str(raw: &str) -> Option<String> {
    let parsed = IpAddr::from_str(raw.trim()).ok()?;
    if parsed.is_loopback() || parsed.is_unspecified() || parsed.is_multicast() {
        return None;
    }
    Some(parsed.to_string())
}

fn sanitize_short_tag(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if t == "中国" || t.eq_ignore_ascii_case("China") {
        return Some("CN".into());
    }
    if t.len() <= 3 && t.chars().all(|c| c.is_ascii_alphabetic()) {
        return Some(t.to_ascii_uppercase());
    }
    let short: String = t.chars().take(4).collect();
    Some(short)
}

pub fn parse_ipinfo_json(body: &[u8]) -> Option<PublicProbeResult> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let ip = validate_public_ip_str(v.get("ip").and_then(Value::as_str)?)?;
    let country = v
        .get("country")
        .and_then(Value::as_str)
        .and_then(sanitize_short_tag);
    let city = v
        .get("city")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let region = v
        .get("region")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let org = v
        .get("org")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            // Strip leading "AS13335 " for a cleaner compact location line.
            if let Some(rest) = s.strip_prefix("AS") {
                if let Some(idx) = rest.find(' ') {
                    if rest[..idx].chars().all(|c| c.is_ascii_digit()) {
                        return rest[idx + 1..].trim();
                    }
                }
            }
            s
        });

    let mut place = Vec::new();
    if let Some(ref c) = country {
        place.push(c.as_str());
    }
    if let Some(ct) = city {
        place.push(ct);
    } else if let Some(rg) = region {
        place.push(rg);
    }
    let mut loc = place.join(" ");
    if let Some(o) = org {
        let short_org: String = o.chars().take(36).collect();
        if loc.is_empty() {
            loc = short_org;
        } else {
            loc = format!("{loc} · {short_org}");
        }
    }
    Some(PublicProbeResult {
        ip,
        location: loc,
        country,
        source: "ipinfo.io".into(),
    })
}

pub fn parse_ipip_json(body: &[u8]) -> Option<PublicProbeResult> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let data = v.get("data")?;
    let ip = validate_public_ip_str(data.get("ip").and_then(Value::as_str)?)?;
    let parts: Vec<&str> = data
        .get("location")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let country = parts.first().and_then(|s| sanitize_short_tag(s));
    Some(PublicProbeResult {
        ip,
        location: parts.join(" "),
        country,
        source: "myip.ipip.net".into(),
    })
}

pub fn parse_ipify_json(body: &[u8]) -> Option<PublicProbeResult> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let ip = validate_public_ip_str(v.get("ip").and_then(Value::as_str)?)?;
    Some(PublicProbeResult {
        ip,
        location: String::new(),
        country: None,
        source: "api4.ipify.org".into(),
    })
}

pub fn parse_ipsb_json(body: &[u8]) -> Option<PublicProbeResult> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let ip = validate_public_ip_str(v.get("ip").and_then(Value::as_str)?)?;
    let country = v
        .get("country_code")
        .and_then(Value::as_str)
        .and_then(sanitize_short_tag);
    let city = v
        .get("city")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let region = v
        .get("region")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let org = v
        .get("organization")
        .or_else(|| v.get("isp"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut place = Vec::new();
    if let Some(ref c) = country {
        place.push(c.as_str());
    }
    if let Some(ct) = city {
        place.push(ct);
    } else if let Some(rg) = region {
        place.push(rg);
    }
    let mut loc = place.join(" ");
    if let Some(o) = org {
        let short_org: String = o.chars().take(36).collect();
        if loc.is_empty() {
            loc = short_org;
        } else {
            loc = format!("{loc} · {short_org}");
        }
    }
    Some(PublicProbeResult {
        ip,
        location: loc,
        country,
        source: "api-ipv4.ip.sb".into(),
    })
}

pub fn parse_pconline_json(body: &[u8]) -> Option<PublicProbeResult> {
    let decoded = crate::core::win_util::decode_utf8_or_gbk(body);
    let v: Value = serde_json::from_str(decoded.trim()).ok()?;
    let ip = validate_public_ip_str(v.get("ip").and_then(Value::as_str)?)?;
    let pro = v
        .get("pro")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let city = v
        .get("city")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let addr = v
        .get("addr")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let is_cn = pro.is_some();
    let country = if is_cn { Some("CN".into()) } else { None };
    let location = match addr {
        Some(a) => {
            let norm = a.split_whitespace().collect::<Vec<_>>().join(" ");
            if is_cn && !norm.starts_with("中国") {
                format!("中国 {norm}")
            } else {
                norm
            }
        }
        None => {
            let mut parts = Vec::new();
            if is_cn {
                parts.push("中国");
            }
            if let Some(p) = pro {
                parts.push(p);
            }
            if let Some(c) = city {
                if pro != Some(c) {
                    parts.push(c);
                }
            }
            parts.join(" ")
        }
    };
    Some(PublicProbeResult {
        ip,
        location,
        country,
        source: "whois.pconline.com.cn".into(),
    })
}

pub fn parse_oray_text(body: &[u8]) -> Option<PublicProbeResult> {
    let text = std::str::from_utf8(body).ok()?;
    // Supports `Current IP Address: 203.0.113.10` (plain or lightly wrapped in HTML).
    let stripped = text
        .split(':')
        .last()
        .unwrap_or(text)
        .split('<')
        .next()
        .unwrap_or("")
        .trim();
    let ip = validate_public_ip_str(stripped)?;
    Some(PublicProbeResult {
        ip,
        location: String::new(),
        country: None,
        source: "ddns.oray.com".into(),
    })
}

pub fn parse_3322_text(body: &[u8]) -> Option<PublicProbeResult> {
    let text = std::str::from_utf8(body).ok()?;
    let ip = validate_public_ip_str(text.trim())?;
    Some(PublicProbeResult {
        ip,
        location: String::new(),
        country: None,
        source: "ip.3322.net".into(),
    })
}

/// Cooperative cancellation handle for in-flight WinHTTP probe requests so app shutdown
/// returns promptly even when offline (never blocking 18-72s across serial endpoint timeouts).
struct ProbeCancel {
    stopped: AtomicBool,
    #[cfg(windows)]
    active_handles: Mutex<Vec<Arc<Mutex<Option<usize>>>>>,
}

impl ProbeCancel {
    fn new() -> Self {
        Self {
            stopped: AtomicBool::new(false),
            #[cfg(windows)]
            active_handles: Mutex::new(Vec::new()),
        }
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    #[cfg(windows)]
    fn register(&self, raw: *mut std::ffi::c_void) -> Option<Arc<Mutex<Option<usize>>>> {
        let slot = Arc::new(Mutex::new(Some(raw as usize)));
        let mut list = self.active_handles.lock();
        if self.stopped.load(Ordering::Acquire) {
            drop(list);
            if let Some(addr) = slot.lock().take() {
                if addr != 0 {
                    unsafe {
                        let _ = windows::Win32::Networking::WinHttp::WinHttpCloseHandle(
                            addr as *mut std::ffi::c_void,
                        );
                    }
                }
            }
            return None;
        }
        list.retain(|s| s.lock().is_some());
        list.push(slot.clone());
        Some(slot)
    }

    fn abort_all(&self) {
        self.stopped.store(true, Ordering::Release);
        #[cfg(windows)]
        {
            let slots: Vec<Arc<Mutex<Option<usize>>>> = {
                let mut list = self.active_handles.lock();
                std::mem::take(&mut *list)
            };
            // Close in reverse registration order (request -> connection -> session) to unblock
            // any synchronous WinHttpSendRequest/WinHttpReceiveResponse call immediately.
            for slot in slots.into_iter().rev() {
                if let Some(addr) = slot.lock().take() {
                    if addr != 0 {
                        unsafe {
                            let _ = windows::Win32::Networking::WinHttp::WinHttpCloseHandle(
                                addr as *mut std::ffi::c_void,
                            );
                        }
                    }
                }
            }
        }
    }
}

#[cfg(windows)]
fn winhttp_https_get_no_redirect(
    host: &str,
    path: &str,
    timeout_ms: i32,
    cancel: Option<&ProbeCancel>,
) -> AppResult<Vec<u8>> {
    use std::ffi::c_void;
    use windows::core::PCWSTR;
    use windows::Win32::Networking::WinHttp::{
        WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen,
        WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData,
        WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
        WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE,
        WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    };

    use crate::core::win_util::to_wide;

    if cancel.is_some_and(ProbeCancel::is_stopped) {
        return Err(AppError::System("IP 检测已取消（正在退出）".into()));
    }

    struct HandleGuard {
        slot: Arc<Mutex<Option<usize>>>,
    }
    impl HandleGuard {
        fn new(raw: *mut c_void, cancel: Option<&ProbeCancel>) -> AppResult<Self> {
            if let Some(c) = cancel {
                match c.register(raw) {
                    Some(slot) => Ok(Self { slot }),
                    None => Err(AppError::System("IP 检测已取消（正在退出）".into())),
                }
            } else {
                Ok(Self {
                    slot: Arc::new(Mutex::new(Some(raw as usize))),
                })
            }
        }
        fn raw(&self) -> AppResult<*mut c_void> {
            match *self.slot.lock() {
                Some(addr) if addr != 0 => Ok(addr as *mut c_void),
                _ => Err(AppError::System("IP 检测已取消（正在退出）".into())),
            }
        }
    }
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if let Some(addr) = self.slot.lock().take() {
                if addr != 0 {
                    unsafe {
                        let _ = WinHttpCloseHandle(addr as *mut c_void);
                    }
                }
            }
        }
    }

    let ua_w = to_wide(&format!("WinDeck/{}", env!("CARGO_PKG_VERSION")));
    let h_sess_raw = unsafe {
        let h = WinHttpOpen(
            PCWSTR(ua_w.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h.is_null() {
            WinHttpOpen(
                PCWSTR(ua_w.as_ptr()),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            )
        } else {
            h
        }
    };
    if h_sess_raw.is_null() {
        return Err(AppError::System("无法初始化 WinHTTP".into()));
    }
    let h_sess = HandleGuard::new(h_sess_raw, cancel)?;
    unsafe {
        let _ = WinHttpSetTimeouts(
            h_sess.raw()?,
            timeout_ms,
            timeout_ms,
            timeout_ms,
            timeout_ms,
        );
    }

    let host_w = to_wide(host);
    let h_conn_raw = unsafe { WinHttpConnect(h_sess.raw()?, PCWSTR(host_w.as_ptr()), 443, 0) };
    if h_conn_raw.is_null() {
        return Err(AppError::System(format!("无法连接 {host}")));
    }
    let h_conn = HandleGuard::new(h_conn_raw, cancel)?;

    let verb_w = to_wide("GET");
    let path_w = to_wide(path);
    let h_req_raw = unsafe {
        WinHttpOpenRequest(
            h_conn.raw()?,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    };
    if h_req_raw.is_null() {
        return Err(AppError::System(format!("创建请求失败: {host}")));
    }
    let h_req = HandleGuard::new(h_req_raw, cancel)?;

    // Reject redirects strictly so captive portals cannot redirect to unexpected hosts.
    let mut disable_redir: u32 = WINHTTP_DISABLE_REDIRECTS;
    unsafe {
        let _ = WinHttpSetOption(
            Some(h_req.raw()?),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(std::slice::from_raw_parts(
                (&mut disable_redir as *mut u32).cast::<u8>(),
                std::mem::size_of::<u32>(),
            )),
        );
    }

    let hdr_w: Vec<u16> =
        "Accept: application/json, text/plain;q=0.9, */*;q=0.8\r\nCache-Control: no-cache\r\n"
            .encode_utf16()
            .collect();
    unsafe {
        let req = h_req.raw()?;
        let _ = WinHttpAddRequestHeaders(req, &hdr_w, WINHTTP_ADDREQ_FLAG_ADD);
        WinHttpSendRequest(req, None, None, 0, 0, 0)
            .map_err(|_| AppError::System(format!("{host} 连接超时或失败")))?;
        if cancel.is_some_and(ProbeCancel::is_stopped) {
            return Err(AppError::System("IP 检测已取消（正在退出）".into()));
        }
        WinHttpReceiveResponse(h_req.raw()?, std::ptr::null_mut())
            .map_err(|_| AppError::System(format!("{host} 响应超时")))?;
    }

    let mut status_code: u32 = 0;
    let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
    unsafe {
        WinHttpQueryHeaders(
            h_req.raw()?,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status_code as *mut u32).cast()),
            &mut status_len,
            std::ptr::null_mut(),
        )
        .map_err(|_| AppError::System(format!("{host} 状态码读取失败")))?;
    }
    if status_code != 200 {
        return Err(AppError::System(format!("{host} 返回 HTTP {status_code}")));
    }

    let mut body = Vec::new();
    loop {
        if cancel.is_some_and(ProbeCancel::is_stopped) {
            return Err(AppError::System("IP 检测已取消（正在退出）".into()));
        }
        let mut avail: u32 = 0;
        unsafe {
            WinHttpQueryDataAvailable(h_req.raw()?, &mut avail)
                .map_err(|_| AppError::System(format!("{host} 读取响应失败")))?;
        }
        if avail == 0 {
            break;
        }
        let rem = MAX_IP_RESPONSE_BYTES.saturating_sub(body.len());
        if rem == 0 {
            return Err(AppError::System(format!("{host} 响应超过 16 KB 安全上限")));
        }
        let want = (avail as usize).min(rem).min(4096);
        let mut chunk = vec![0u8; want];
        let mut got: u32 = 0;
        unsafe {
            WinHttpReadData(h_req.raw()?, chunk.as_mut_ptr().cast(), want as u32, &mut got)
                .map_err(|_| AppError::System(format!("{host} 读取数据失败")))?;
        }
        if got == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..got as usize]);
    }
    Ok(body)
}

#[cfg(not(windows))]
fn winhttp_https_get_no_redirect(
    _host: &str,
    _path: &str,
    _timeout_ms: i32,
    _cancel: Option<&ProbeCancel>,
) -> AppResult<Vec<u8>> {
    Err(AppError::System("当前平台不支持 WinHTTP".into()))
}

type ProbeParser = fn(&[u8]) -> Option<PublicProbeResult>;

fn probe_endpoint_list(
    endpoints: &[(&str, &str, ProbeParser)],
    channel_label: &str,
    cancel: Option<&ProbeCancel>,
) -> AppResult<PublicProbeResult> {
    let mut last_err = String::new();
    for &(host, path, parser) in endpoints {
        if cancel.is_some_and(ProbeCancel::is_stopped) {
            return Err(AppError::System("IP 检测已取消（正在退出）".into()));
        }
        match winhttp_https_get_no_redirect(host, path, 4_500, cancel) {
            Ok(bytes) => {
                if let Some(res) = parser(&bytes) {
                    return Ok(res);
                }
                last_err = format!("{host} 返回内容格式无法识别");
            }
            Err(e) => {
                last_err = e.to_string();
                if cancel.is_some_and(ProbeCancel::is_stopped) {
                    return Err(e);
                }
            }
        }
    }
    Err(AppError::System(if last_err.is_empty() {
        format!("无法连接{channel_label} IP 查询服务")
    } else {
        format!("{channel_label}检测失败：{last_err}")
    }))
}

fn probe_cn_public_ip_with_cancel(cancel: Option<&ProbeCancel>) -> AppResult<PublicProbeResult> {
    const CN_ENDPOINTS: &[(&str, &str, ProbeParser)] = &[
        ("myip.ipip.net", "/json", parse_ipip_json),
        (
            "whois.pconline.com.cn",
            "/ipJson.jsp?json=true",
            parse_pconline_json,
        ),
        ("ddns.oray.com", "/checkip", parse_oray_text),
        ("ip.3322.net", "/", parse_3322_text),
    ];
    probe_endpoint_list(CN_ENDPOINTS, "国内直连", cancel)
}

fn probe_global_public_ip_with_cancel(cancel: Option<&ProbeCancel>) -> AppResult<PublicProbeResult> {
    const GLOBAL_ENDPOINTS: &[(&str, &str, ProbeParser)] = &[
        ("ipinfo.io", "/json", parse_ipinfo_json),
        ("api-ipv4.ip.sb", "/geoip", parse_ipsb_json),
        ("api4.ipify.org", "/?format=json", parse_ipify_json),
    ];
    probe_endpoint_list(GLOBAL_ENDPOINTS, "海外/代理", cancel)
}

/// Strictly domestic China HTTPS-443 endpoints. Never falls back to overseas hosts, so a
/// transient timeout under split-routing VPN/TUN cannot trigger a false IP-change alert.
pub fn probe_cn_public_ip() -> AppResult<PublicProbeResult> {
    probe_cn_public_ip_with_cancel(None)
}

/// Strictly international/overseas HTTPS-443 endpoints (honors system proxy & TUN/VPN).
/// Never falls back to domestic hosts to prevent cross-zone false alerts.
pub fn probe_global_public_ip() -> AppResult<PublicProbeResult> {
    probe_global_public_ip_with_cancel(None)
}

fn elapsed_since_iso(iso: Option<&str>, now: DateTime<Local>) -> Option<u64> {
    let parsed = DateTime::parse_from_rfc3339(iso?).ok()?;
    let diff = now.signed_duration_since(parsed.with_timezone(&Local));
    if diff.num_seconds() >= 0 {
        Some(diff.num_seconds() as u64)
    } else {
        None
    }
}

/// Fires a native Windows balloon/toast notification via `Shell_NotifyIconW` (`NIF_INFO`) on a
/// detached short-lived thread so it works even after the main WebView2 window is destroyed.
#[cfg(windows)]
pub(crate) fn send_windows_balloon(title: &str, body: &str, warning: bool, play_sound: bool) {
    let title_s = title.to_string();
    let body_s = body.to_string();
    let _ = std::thread::Builder::new()
        .name("windeck-notify".into())
        .spawn(move || unsafe {
            use std::mem::{size_of, zeroed};
            use windows::core::PCWSTR;
            use windows::Win32::Foundation::HINSTANCE;
            use windows::Win32::System::LibraryLoader::GetModuleHandleW;
            use windows::Win32::UI::Shell::{
                Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_TIP, NIIF_INFO, NIIF_NOSOUND,
                NIIF_WARNING, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, NOTIFYICONDATAW_0,
            };
            use windows::Win32::UI::WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, LoadIconW, HWND_MESSAGE, IDI_INFORMATION,
                IDI_WARNING, WINDOW_EX_STYLE, WINDOW_STYLE,
            };

            fn copy_utf16(dst: &mut [u16], src: &str) {
                dst.fill(0);
                let max = dst.len().saturating_sub(1);
                for (i, ch) in src.encode_utf16().take(max).enumerate() {
                    dst[i] = ch;
                }
            }

            let hinst: HINSTANCE = GetModuleHandleW(PCWSTR::null())
                .map(Into::into)
                .unwrap_or_default();
            let cls: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let Ok(hwnd) = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                None,
                hinst,
                None,
            ) else {
                return;
            };
            if hwnd.is_invalid() {
                return;
            }

            let mut nid: NOTIFYICONDATAW = zeroed();
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = 0x5744_4950;
            nid.uFlags = NIF_ICON | NIF_TIP | NIF_INFO;
            nid.hIcon = LoadIconW(
                HINSTANCE::default(),
                if warning { IDI_WARNING } else { IDI_INFORMATION },
            )
            .unwrap_or_default();
            copy_utf16(&mut nid.szTip, &title_s);
            copy_utf16(&mut nid.szInfoTitle, &title_s);
            copy_utf16(&mut nid.szInfo, &body_s);
            nid.dwInfoFlags = if warning { NIIF_WARNING } else { NIIF_INFO };
            if !play_sound {
                nid.dwInfoFlags |= NIIF_NOSOUND;
            }
            nid.Anonymous = NOTIFYICONDATAW_0 { uTimeout: 8000 };

            let added = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
            if added {
                std::thread::sleep(Duration::from_secs(9));
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            let _ = DestroyWindow(hwnd);
        });
}

#[cfg(not(windows))]
pub(crate) fn send_windows_balloon(_title: &str, _body: &str, _warning: bool, _play_sound: bool) {}

fn format_notification_body(ev: &IpChangeEvent) -> (String, String, bool) {
    let kind_label = match ev.kind.as_str() {
        "cn" => "国内直连 IP",
        "public" => "海外/代理出口 IP",
        _ => "局域网 IP",
    };
    let title = if ev.expected_mismatch {
        format!("WinDeck · {kind_label}偏离预期")
    } else {
        format!("WinDeck · {kind_label}已变更")
    };
    let transition = match ev.old_ip.as_deref() {
        Some(old) => format!("{old} → {}", ev.new_ip),
        None => ev.new_ip.clone(),
    };
    let body = if !ev.new_location.is_empty() {
        format!("{transition}\n归属地：{}", ev.new_location)
    } else {
        transition
    };
    (title, body, ev.expected_mismatch)
}

struct Inner {
    config: IpGuardConfig,
    snapshot: IpGuardSnapshot,
    events: Vec<IpChangeEvent>,
    total_changes: u64,
    next_due: Option<Instant>,
    stopping: bool,
    force_check: bool,
    callback: Option<IpGuardTickCallback>,
}

pub struct IpGuard {
    store: Arc<Store>,
    state: Arc<(Mutex<Inner>, Condvar)>,
    cancel: Arc<ProbeCancel>,
    worker_done: Arc<(Mutex<bool>, Condvar)>,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl IpGuard {
    pub fn new(store: Arc<Store>) -> Arc<Self> {
        let config = load_config(&store);
        let mut persisted = load_state(&store);
        // Clean migration from v0.1.6: if user previously probed domestic `myip.ipip.net`,
        // move that single baseline into `cn_*` so it doesn't sit in the overseas slot.
        if persisted.cn_ip.is_none()
            && persisted.public_source.as_deref() == Some("myip.ipip.net")
        {
            persisted.cn_ip = persisted.public_ip.take();
            persisted.cn_location = std::mem::take(&mut persisted.public_location);
            persisted.cn_country = persisted.public_country.take();
            persisted.cn_source = persisted.public_source.take();
            persisted.cn_since = persisted.public_since.take();
        }
        let events = load_events(&store);
        let loc = detect_local_ipv4_detailed();
        let cn_expected_mismatch = match (
            persisted.cn_ip.as_deref(),
            config.expected_cn_ip.trim(),
        ) {
            (Some(cur), exp) if !exp.is_empty() => cur != exp,
            _ => false,
        };
        let expected_mismatch = match (
            persisted.public_ip.as_deref(),
            config.expected_public_ip.trim(),
        ) {
            (Some(cur), exp) if !exp.is_empty() => cur != exp,
            _ => false,
        };
        let has_live_lan = loc.lan_ip.is_some();
        let snapshot = IpGuardSnapshot {
            cn_ip: persisted.cn_ip,
            cn_location: persisted.cn_location,
            cn_country: persisted.cn_country,
            cn_source: persisted.cn_source,
            cn_since: persisted.cn_since,
            cn_online: true,
            cn_error: None,
            cn_consecutive_failures: 0,
            cn_expected_mismatch,
            public_ip: persisted.public_ip,
            public_location: persisted.public_location,
            public_country: persisted.public_country,
            public_source: persisted.public_source,
            public_since: persisted.public_since,
            public_online: true,
            public_error: None,
            lan_ip: loc.lan_ip.or(persisted.lan_ip),
            lan_adapter: if has_live_lan {
                loc.lan_adapter
            } else {
                persisted.lan_adapter
            },
            lan_is_tun: if has_live_lan {
                loc.lan_is_tun
            } else {
                persisted.lan_is_tun
            },
            lan_since: persisted.lan_since,
            tun_ip: if has_live_lan {
                loc.tun_ip
            } else {
                persisted.tun_ip
            },
            tun_adapter: if has_live_lan {
                loc.tun_adapter
            } else {
                persisted.tun_adapter
            },
            last_changed_kind: persisted.last_changed_kind,
            last_checked_at: None,
            last_error: None,
            consecutive_failures: 0,
            online: true,
            expected_mismatch,
            unread_changes: 0,
        };
        let next_due = if config.enabled {
            // Delay initial auto check slightly (1.2s) so startup tray settles cleanly.
            Some(Instant::now() + Duration::from_millis(1200))
        } else {
            None
        };
        let inner = Inner {
            config,
            snapshot,
            events,
            total_changes: persisted.total_changes,
            next_due,
            stopping: false,
            force_check: false,
            callback: None,
        };
        let state = Arc::new((Mutex::new(inner), Condvar::new()));
        let cancel = Arc::new(ProbeCancel::new());
        let worker_done = Arc::new((Mutex::new(false), Condvar::new()));
        let guard = Arc::new(Self {
            store: store.clone(),
            state: state.clone(),
            cancel,
            worker_done: worker_done.clone(),
            worker: Mutex::new(None),
        });

        let weak = Arc::downgrade(&guard);
        let done_signal = worker_done;
        let handle = std::thread::Builder::new()
            .name("windeck-ip-guard".into())
            .spawn(move || {
                Self::worker_loop(weak, state);
                let (d_lock, d_cvar) = &*done_signal;
                *d_lock.lock() = true;
                d_cvar.notify_all();
            })
            .ok();
        if handle.is_none() {
            *guard.worker_done.0.lock() = true;
        }
        *guard.worker.lock() = handle;
        guard
    }

    pub fn set_tick_callback(&self, cb: IpGuardTickCallback) {
        self.state.0.lock().callback = Some(cb);
    }

    pub fn config_snapshot(&self) -> IpGuardConfig {
        self.state.0.lock().config.clone()
    }

    pub fn snapshot_only(&self) -> IpGuardSnapshot {
        self.state.0.lock().snapshot.clone()
    }

    pub fn status(&self) -> IpGuardStatus {
        let g = self.state.0.lock();
        let next_secs = g
            .next_due
            .filter(|_| g.config.enabled)
            .map(|d| d.saturating_duration_since(Instant::now()).as_secs() as u32)
            .unwrap_or(0);
        IpGuardStatus {
            config: g.config.clone(),
            running: g.config.enabled && !g.stopping,
            next_check_in_secs: next_secs,
            snapshot: g.snapshot.clone(),
            total_changes: g.total_changes,
            events: g.events.clone(),
        }
    }

    pub fn update_config(&self, incoming: IpGuardConfig) -> AppResult<IpGuardStatus> {
        let clean = sanitize_config(incoming);
        save_config(&self.store, &clean)?;

        let (lock, cvar) = &*self.state;
        {
            let mut g = lock.lock();
            let was_enabled = g.config.enabled;
            let mode_changed = g.config.probe_mode != clean.probe_mode;
            g.config = clean.clone();
            g.snapshot.cn_expected_mismatch = match (
                g.snapshot.cn_ip.as_deref(),
                clean.expected_cn_ip.trim(),
            ) {
                (Some(cur), exp) if !exp.is_empty() => cur != exp,
                _ => false,
            };
            g.snapshot.expected_mismatch = match (
                g.snapshot.public_ip.as_deref(),
                clean.expected_public_ip.trim(),
            ) {
                (Some(cur), exp) if !exp.is_empty() => cur != exp,
                _ => false,
            };
            if clean.enabled {
                if !was_enabled || mode_changed {
                    g.force_check = true;
                    g.next_due = Some(Instant::now());
                } else {
                    g.next_due =
                        Some(Instant::now() + Duration::from_secs(clean.interval_secs as u64));
                }
            } else {
                g.force_check = false;
                g.next_due = None;
            }
        }
        cvar.notify_all();
        Ok(self.status())
    }

    pub fn toggle_enabled(&self, enabled: bool) -> AppResult<IpGuardStatus> {
        let mut cfg = self.config_snapshot();
        cfg.enabled = enabled;
        self.update_config(cfg)
    }

    pub fn clear_events(&self) -> AppResult<()> {
        let mut g = self.state.0.lock();
        g.events.clear();
        g.snapshot.unread_changes = 0;
        save_events(&self.store, &g.events);
        Ok(())
    }

    pub fn ack_unread(&self) {
        self.state.0.lock().snapshot.unread_changes = 0;
    }

    /// Executes an immediate IP check (always probes public IP when `force_public` is true,
    /// e.g. explicit user click on "立即检测一次"). Safe to call from blocking thread.
    pub fn check_now(&self, force_public: bool) -> IpGuardStatus {
        let cfg = self.config_snapshot();
        let do_public = force_public || cfg.watch_public;
        let do_lan = true;
        self.run_probe_cycle(&cfg, do_public, do_lan);
        self.status()
    }

    pub fn stop(&self) {
        {
            let mut g = self.state.0.lock();
            g.stopping = true;
        }
        self.cancel.abort_all();
        self.state.1.notify_all();
        // Bound the join wait so a wedged offline DNS resolver can never stall app exit for 18-72s.
        let (d_lock, d_cvar) = &*self.worker_done;
        let finished = {
            let mut done = d_lock.lock();
            if !*done {
                let _ = d_cvar.wait_for(&mut done, Duration::from_secs(2));
            }
            *done
        };
        if finished {
            if let Some(h) = self.worker.lock().take() {
                if h.thread().id() != std::thread::current().id() {
                    let _ = h.join();
                }
            }
        }
    }

    fn worker_loop(weak: std::sync::Weak<Self>, state: Arc<(Mutex<Inner>, Condvar)>) {
        let (lock, cvar) = &*state;
        loop {
            let cfg_opt = {
                let mut g = lock.lock();
                loop {
                    if g.stopping {
                        return;
                    }
                    if !g.config.enabled {
                        // Zero wakeups when disabled!
                        cvar.wait(&mut g);
                        continue;
                    }
                    if g.force_check {
                        g.force_check = false;
                        break Some(g.config.clone());
                    }
                    let now = Instant::now();
                    let due = g.next_due.unwrap_or(now);
                    if now >= due {
                        break Some(g.config.clone());
                    }
                    let wait_for = due.saturating_duration_since(now);
                    let _ = cvar.wait_for(&mut g, wait_for);
                }
            };
            let Some(cfg) = cfg_opt else {
                return;
            };
            let Some(this) = weak.upgrade() else {
                return;
            };
            this.run_probe_cycle(&cfg, cfg.watch_public, cfg.watch_lan);
        }
    }

    fn run_probe_cycle(&self, cfg: &IpGuardConfig, do_public: bool, do_lan: bool) {
        if self.cancel.is_stopped() {
            return;
        }
        let lan_res = if do_lan {
            Some(detect_local_ipv4_detailed())
        } else {
            None
        };
        if self.cancel.is_stopped() {
            return;
        }
        let do_cn = do_public && matches!(cfg.probe_mode.as_str(), "both" | "cn");
        let do_global = do_public && matches!(cfg.probe_mode.as_str(), "both" | "global");

        // Probe domestic direct and overseas/proxy channels in parallel so dual checks stay fast.
        let cancel_ref = self.cancel.as_ref();
        let (cn_res, global_res) = if do_cn && do_global {
            std::thread::scope(|s| {
                let h_cn = s.spawn(|| probe_cn_public_ip_with_cancel(Some(cancel_ref)));
                let h_gl = s.spawn(|| probe_global_public_ip_with_cancel(Some(cancel_ref)));
                let r_cn = h_cn
                    .join()
                    .unwrap_or_else(|_| Err(AppError::System("国内直连检测线程异常".into())));
                let r_gl = h_gl
                    .join()
                    .unwrap_or_else(|_| Err(AppError::System("海外/代理检测线程异常".into())));
                (Some(r_cn), Some(r_gl))
            })
        } else {
            (
                if do_cn {
                    Some(probe_cn_public_ip_with_cancel(Some(cancel_ref)))
                } else {
                    None
                },
                if do_global {
                    Some(probe_global_public_ip_with_cancel(Some(cancel_ref)))
                } else {
                    None
                },
            )
        };

        if self.cancel.is_stopped() {
            return;
        }

        let now = Local::now();
        let now_iso = now.to_rfc3339();
        let mut notify_list: Vec<IpChangeEvent> = Vec::new();

        let (tick, cb_opt, should_flash_ball) = {
            let mut g = self.state.0.lock();
            let live_cfg = g.config.clone();
            let mut new_events: Vec<IpChangeEvent> = Vec::new();
            let mut changed_kind: Option<&'static str> = None;

            if let Some(loc) = lan_res {
                g.snapshot.lan_is_tun = loc.lan_is_tun;
                g.snapshot.tun_ip = loc.tun_ip;
                g.snapshot.tun_adapter = loc.tun_adapter;
                if let Some(new_lan) = loc.lan_ip {
                    let adapter_desc = loc.lan_adapter.clone().unwrap_or_default();
                    match g.snapshot.lan_ip.clone() {
                        None => {
                            g.snapshot.lan_ip = Some(new_lan);
                            g.snapshot.lan_adapter = loc.lan_adapter;
                            g.snapshot.lan_since = Some(now_iso.clone());
                        }
                        Some(old_lan) if old_lan != new_lan => {
                            let dur = elapsed_since_iso(g.snapshot.lan_since.as_deref(), now);
                            let loc_label = if loc.lan_is_tun {
                                if adapter_desc.is_empty() {
                                    "虚拟网卡 / TUN 路由".into()
                                } else {
                                    format!("虚拟网卡 · {adapter_desc}")
                                }
                            } else if adapter_desc.is_empty() {
                                "物理局域网".into()
                            } else {
                                format!("物理网卡 · {adapter_desc}")
                            };
                            let ev = IpChangeEvent {
                                id: Uuid::new_v4().to_string(),
                                timestamp: now_iso.clone(),
                                kind: "lan".into(),
                                old_ip: Some(old_lan),
                                new_ip: new_lan.clone(),
                                old_location: g
                                    .snapshot
                                    .lan_adapter
                                    .clone()
                                    .unwrap_or_default(),
                                new_location: loc_label,
                                source: "local-nic".into(),
                                prev_duration_secs: dur,
                                expected_mismatch: false,
                                note: if loc.lan_is_tun {
                                    "仅检测到 TUN / 虚拟网卡地址".into()
                                } else {
                                    "物理局域网 IPv4 发生变更".into()
                                },
                            };
                            g.snapshot.lan_ip = Some(new_lan);
                            g.snapshot.lan_adapter = loc.lan_adapter;
                            g.snapshot.lan_since = Some(now_iso.clone());
                            if live_cfg.watch_lan {
                                g.total_changes += 1;
                                g.snapshot.unread_changes =
                                    g.snapshot.unread_changes.saturating_add(1);
                                changed_kind = Some("lan");
                                new_events.push(ev.clone());
                                notify_list.push(ev);
                            }
                        }
                        Some(_) => {
                            g.snapshot.lan_adapter = loc.lan_adapter;
                            if g.snapshot.lan_since.is_none() {
                                g.snapshot.lan_since = Some(now_iso.clone());
                            }
                        }
                    }
                }
            }

            // Apply overseas / proxy exit result first so if both change simultaneously,
            // domestic direct (`cn`) takes priority in `last_changed_kind`.
            if let Some(res) = global_res {
                match res {
                    Ok(pr) => {
                        g.snapshot.public_online = true;
                        g.snapshot.public_error = None;
                        g.snapshot.consecutive_failures = 0;
                        let exp = live_cfg.expected_public_ip.trim();
                        let mismatch = !exp.is_empty() && pr.ip != exp;
                        g.snapshot.expected_mismatch = mismatch;

                        match g.snapshot.public_ip.clone() {
                            None => {
                                let ev = IpChangeEvent {
                                    id: Uuid::new_v4().to_string(),
                                    timestamp: now_iso.clone(),
                                    kind: "public".into(),
                                    old_ip: None,
                                    new_ip: pr.ip.clone(),
                                    old_location: String::new(),
                                    new_location: pr.location.clone(),
                                    source: pr.source.clone(),
                                    prev_duration_secs: None,
                                    expected_mismatch: mismatch,
                                    note: if mismatch {
                                        format!("首次记录海外/代理 IP（偏离预期 {exp}）")
                                    } else {
                                        "首次记录基准海外/代理出口 IP".into()
                                    },
                                };
                                g.snapshot.public_ip = Some(pr.ip);
                                g.snapshot.public_location = pr.location;
                                g.snapshot.public_country = pr.country;
                                g.snapshot.public_source = Some(pr.source);
                                g.snapshot.public_since = Some(now_iso.clone());
                                new_events.push(ev);
                            }
                            Some(old_ip) if old_ip != pr.ip => {
                                let dur =
                                    elapsed_since_iso(g.snapshot.public_since.as_deref(), now);
                                let old_loc = g.snapshot.public_location.clone();
                                let ev = IpChangeEvent {
                                    id: Uuid::new_v4().to_string(),
                                    timestamp: now_iso.clone(),
                                    kind: "public".into(),
                                    old_ip: Some(old_ip),
                                    new_ip: pr.ip.clone(),
                                    old_location: old_loc,
                                    new_location: pr.location.clone(),
                                    source: pr.source.clone(),
                                    prev_duration_secs: dur,
                                    expected_mismatch: mismatch,
                                    note: if mismatch {
                                        format!("海外/代理 IP 已变更且偏离预期 ({exp})")
                                    } else {
                                        "海外/代理出口 IP 已变更".into()
                                    },
                                };
                                g.snapshot.public_ip = Some(pr.ip);
                                g.snapshot.public_location = pr.location;
                                g.snapshot.public_country = pr.country;
                                g.snapshot.public_source = Some(pr.source);
                                g.snapshot.public_since = Some(now_iso.clone());
                                g.total_changes += 1;
                                g.snapshot.unread_changes =
                                    g.snapshot.unread_changes.saturating_add(1);
                                changed_kind = Some("public");
                                new_events.push(ev.clone());
                                notify_list.push(ev);
                            }
                            Some(_) => {
                                if !pr.location.is_empty() {
                                    g.snapshot.public_location = pr.location;
                                }
                                if pr.country.is_some() {
                                    g.snapshot.public_country = pr.country;
                                }
                                g.snapshot.public_source = Some(pr.source);
                                if g.snapshot.public_since.is_none() {
                                    g.snapshot.public_since = Some(now_iso.clone());
                                }
                            }
                        }
                    }
                    Err(e) => {
                        g.snapshot.public_online = false;
                        g.snapshot.public_error = Some(e.to_string());
                        g.snapshot.consecutive_failures =
                            g.snapshot.consecutive_failures.saturating_add(1);
                    }
                }
            }

            if let Some(res) = cn_res {
                match res {
                    Ok(pr) => {
                        g.snapshot.cn_online = true;
                        g.snapshot.cn_error = None;
                        g.snapshot.cn_consecutive_failures = 0;
                        let exp = live_cfg.expected_cn_ip.trim();
                        let mismatch = !exp.is_empty() && pr.ip != exp;
                        g.snapshot.cn_expected_mismatch = mismatch;

                        match g.snapshot.cn_ip.clone() {
                            None => {
                                let ev = IpChangeEvent {
                                    id: Uuid::new_v4().to_string(),
                                    timestamp: now_iso.clone(),
                                    kind: "cn".into(),
                                    old_ip: None,
                                    new_ip: pr.ip.clone(),
                                    old_location: String::new(),
                                    new_location: pr.location.clone(),
                                    source: pr.source.clone(),
                                    prev_duration_secs: None,
                                    expected_mismatch: mismatch,
                                    note: if mismatch {
                                        format!("首次记录国内直连 IP（偏离预期 {exp}）")
                                    } else {
                                        "首次记录基准国内直连公网 IP".into()
                                    },
                                };
                                g.snapshot.cn_ip = Some(pr.ip);
                                g.snapshot.cn_location = pr.location;
                                g.snapshot.cn_country = pr.country;
                                g.snapshot.cn_source = Some(pr.source);
                                g.snapshot.cn_since = Some(now_iso.clone());
                                new_events.push(ev);
                            }
                            Some(old_ip) if old_ip != pr.ip => {
                                let dur = elapsed_since_iso(g.snapshot.cn_since.as_deref(), now);
                                let old_loc = g.snapshot.cn_location.clone();
                                let ev = IpChangeEvent {
                                    id: Uuid::new_v4().to_string(),
                                    timestamp: now_iso.clone(),
                                    kind: "cn".into(),
                                    old_ip: Some(old_ip),
                                    new_ip: pr.ip.clone(),
                                    old_location: old_loc,
                                    new_location: pr.location.clone(),
                                    source: pr.source.clone(),
                                    prev_duration_secs: dur,
                                    expected_mismatch: mismatch,
                                    note: if mismatch {
                                        format!("国内直连 IP 已变更且偏离预期 ({exp})")
                                    } else {
                                        "国内直连公网 IP 已变更".into()
                                    },
                                };
                                g.snapshot.cn_ip = Some(pr.ip);
                                g.snapshot.cn_location = pr.location;
                                g.snapshot.cn_country = pr.country;
                                g.snapshot.cn_source = Some(pr.source);
                                g.snapshot.cn_since = Some(now_iso.clone());
                                g.total_changes += 1;
                                g.snapshot.unread_changes =
                                    g.snapshot.unread_changes.saturating_add(1);
                                changed_kind = Some("cn");
                                new_events.push(ev.clone());
                                notify_list.push(ev);
                            }
                            Some(_) => {
                                if !pr.location.is_empty() {
                                    g.snapshot.cn_location = pr.location;
                                }
                                if pr.country.is_some() {
                                    g.snapshot.cn_country = pr.country;
                                }
                                g.snapshot.cn_source = Some(pr.source);
                                if g.snapshot.cn_since.is_none() {
                                    g.snapshot.cn_since = Some(now_iso.clone());
                                }
                            }
                        }
                    }
                    Err(e) => {
                        g.snapshot.cn_online = false;
                        g.snapshot.cn_error = Some(e.to_string());
                        g.snapshot.cn_consecutive_failures =
                            g.snapshot.cn_consecutive_failures.saturating_add(1);
                    }
                }
            }

            if do_cn && do_global {
                g.snapshot.online = g.snapshot.cn_online || g.snapshot.public_online;
                let mut errs = Vec::new();
                if let Some(ref ce) = g.snapshot.cn_error {
                    errs.push(ce.as_str());
                }
                if let Some(ref pe) = g.snapshot.public_error {
                    errs.push(pe.as_str());
                }
                g.snapshot.last_error = if errs.is_empty() {
                    None
                } else {
                    Some(errs.join("；"))
                };
                if g.snapshot.online {
                    // Only report overall offline counter when both channels fail together.
                    if g.snapshot.public_online {
                        g.snapshot.consecutive_failures = 0;
                    }
                }
            } else if do_cn {
                g.snapshot.online = g.snapshot.cn_online;
                g.snapshot.last_error = g.snapshot.cn_error.clone();
                g.snapshot.consecutive_failures = g.snapshot.cn_consecutive_failures;
            } else if do_global {
                g.snapshot.online = g.snapshot.public_online;
                g.snapshot.last_error = g.snapshot.public_error.clone();
            }

            if let Some(k) = changed_kind {
                g.snapshot.last_changed_kind = Some(k.to_string());
            }

            g.snapshot.last_checked_at = Some(now_iso);
            if !new_events.is_empty() {
                for ev in new_events.iter().rev() {
                    g.events.insert(0, ev.clone());
                }
                g.events.truncate(MAX_STORED_EVENTS);
                save_events(&self.store, &g.events);
            }
            save_state(&self.store, &g.snapshot, g.total_changes);

            if g.config.enabled {
                g.next_due =
                    Some(Instant::now() + Duration::from_secs(g.config.interval_secs as u64));
            }
            let next_secs = if g.config.enabled {
                g.config.interval_secs
            } else {
                0
            };
            let tick = IpGuardTick {
                running: g.config.enabled && !g.stopping,
                next_check_in_secs: next_secs,
                snapshot: g.snapshot.clone(),
                total_changes: g.total_changes,
                new_events,
            };
            let flash = changed_kind.is_some() && live_cfg.notify_float_ball;
            (tick, g.callback.clone(), flash)
        };

        if cfg.notify_windows {
            for ev in &notify_list {
                let (title, body, warn) = format_notification_body(ev);
                send_windows_balloon(&title, &body, warn, cfg.sound_on_change);
            }
        }
        if let Some(cb) = cb_opt {
            cb(&tick, should_flash_ball);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_ip_guard_config_clamps_and_validates_ip() {
        let dirty = IpGuardConfig {
            enabled: true,
            interval_secs: 2,
            watch_public: false,
            watch_lan: false,
            probe_mode: "mars".into(),
            notify_windows: true,
            notify_float_ball: true,
            notify_toast: true,
            sound_on_change: false,
            mask_ip_in_ui: false,
            expected_cn_ip: "bad-cn".into(),
            expected_public_ip: "not-an-ip".into(),
        };
        let clean = sanitize_config(dirty);
        assert_eq!(clean.interval_secs, 10);
        assert_eq!(clean.probe_mode, "both");
        assert!(clean.watch_lan);
        assert_eq!(clean.expected_cn_ip, "");
        assert_eq!(clean.expected_public_ip, "");

        let valid = sanitize_config(IpGuardConfig {
            expected_cn_ip: " 223.104.1.8 ".into(),
            expected_public_ip: " 1.2.3.4 ".into(),
            probe_mode: "CN".into(),
            interval_secs: 99999,
            ..Default::default()
        });
        assert_eq!(valid.expected_cn_ip, "223.104.1.8");
        assert_eq!(valid.expected_public_ip, "1.2.3.4");
        assert_eq!(valid.probe_mode, "cn");
        assert_eq!(valid.interval_secs, 3600);

        let gl = sanitize_config(IpGuardConfig {
            probe_mode: "GLOBAL".into(),
            ..Default::default()
        });
        assert_eq!(gl.probe_mode, "global");
    }

    #[test]
    fn parses_all_cn_and_global_ip_formats() {
        let ipinfo = br#"{"ip":"104.28.14.9","city":"Tokyo","region":"Tokyo","country":"JP","org":"AS13335 Cloudflare, Inc."}"#;
        let r1 = parse_ipinfo_json(ipinfo).unwrap();
        assert_eq!(r1.ip, "104.28.14.9");
        assert_eq!(r1.country.as_deref(), Some("JP"));
        assert_eq!(r1.location, "JP Tokyo · Cloudflare, Inc.");
        assert_eq!(r1.source, "ipinfo.io");

        let ipsb = br#"{"ip":"198.51.100.2","country_code":"US","city":"Los Angeles","region":"California","organization":"Example Net"}"#;
        let r_sb = parse_ipsb_json(ipsb).unwrap();
        assert_eq!(r_sb.ip, "198.51.100.2");
        assert_eq!(r_sb.country.as_deref(), Some("US"));
        assert_eq!(r_sb.location, "US Los Angeles · Example Net");
        assert_eq!(r_sb.source, "api-ipv4.ip.sb");

        let ipip = r#"{"ret":"ok","data":{"ip":"223.104.1.8","location":["中国","上海","上海","","移动"]}}"#.as_bytes();
        let r2 = parse_ipip_json(ipip).unwrap();
        assert_eq!(r2.ip, "223.104.1.8");
        assert_eq!(r2.country.as_deref(), Some("CN"));
        assert_eq!(r2.location, "中国 上海 上海 移动");

        let pconline = r#"   {"ip":"223.104.1.8","pro":"上海市","city":"上海市","addr":"上海市 电信","err":""}   "#.as_bytes();
        let r_pc = parse_pconline_json(pconline).unwrap();
        assert_eq!(r_pc.ip, "223.104.1.8");
        assert_eq!(r_pc.country.as_deref(), Some("CN"));
        assert_eq!(r_pc.location, "中国 上海市 电信");

        let oray = b"Current IP Address: 223.104.1.8\r\n";
        assert_eq!(parse_oray_text(oray).unwrap().ip, "223.104.1.8");
        let oray_html = b"<html><body>Current IP Address: 223.104.1.8</body></html>";
        assert_eq!(parse_oray_text(oray_html).unwrap().ip, "223.104.1.8");

        assert_eq!(parse_3322_text(b"223.104.1.8 \n").unwrap().ip, "223.104.1.8");

        let ipify = br#"{"ip":"1.1.1.1"}"#;
        let r3 = parse_ipify_json(ipify).unwrap();
        assert_eq!(r3.ip, "1.1.1.1");

        // Reject bogus / loopback / captive-portal payloads.
        assert!(parse_ipify_json(br#"{"ip":"127.0.0.1"}"#).is_none());
        assert!(parse_ipify_json(br#"{"ip":"<html>login</html>"}"#).is_none());
        assert!(parse_oray_text(b"<html>Captive Portal</html>").is_none());
        assert!(parse_3322_text(b"127.0.0.1").is_none());
    }

    #[test]
    fn masks_ipv4_and_ipv6_and_detects_tun_and_physical_lan() {
        use crate::core::win_util::ActiveIpv4Adapter;

        assert_eq!(mask_ip_addr("104.28.14.9"), "104.28.*.9");
        assert_eq!(mask_ip_addr("2408:8207::1234"), "2408:8207:*:1234");
        assert!(is_virtual_tun_ipv4(Ipv4Addr::new(198, 18, 0, 1)));
        assert!(is_virtual_tun_ipv4(Ipv4Addr::new(100, 100, 1, 2)));
        assert!(is_virtual_tun_cidr(Ipv4Addr::new(172, 18, 0, 1), 30));
        assert!(!is_virtual_tun_cidr(Ipv4Addr::new(172, 18, 0, 10), 24));
        assert!(!is_virtual_tun_ipv4(Ipv4Addr::new(192, 0, 2, 10)));

        // Reproduces split-route sing-box TUN default route alongside physical Ethernet & Wi-Fi.
        let adapters = vec![
            ActiveIpv4Adapter {
                alias: "vEthernet (WSL)".into(),
                if_type: 6,
                is_virtual: true,
                link_speed_bps: 10_000_000_000,
                ipv4: "172.24.0.1".into(),
                prefix_len: 20,
            },
            ActiveIpv4Adapter {
                alias: "singbox_tun".into(),
                if_type: 53,
                is_virtual: true,
                link_speed_bps: 100_000_000_000,
                ipv4: "172.18.0.1".into(),
                prefix_len: 30,
            },
            ActiveIpv4Adapter {
                alias: "WLAN".into(),
                if_type: 71,
                is_virtual: false,
                link_speed_bps: 1_200_000_000,
                ipv4: "198.51.100.21".into(),
                prefix_len: 24,
            },
            ActiveIpv4Adapter {
                alias: "以太网".into(),
                if_type: 6,
                is_virtual: false,
                link_speed_bps: 2_500_000_000,
                ipv4: "198.51.100.10".into(),
                prefix_len: 24,
            },
        ];
        let det = select_local_ipv4_from_adapters(Some("172.18.0.1"), &adapters);
        assert_eq!(det.lan_ip.as_deref(), Some("198.51.100.10"));
        assert_eq!(det.lan_adapter.as_deref(), Some("以太网"));
        assert!(!det.lan_is_tun);
        assert_eq!(det.tun_ip.as_deref(), Some("172.18.0.1"));
        assert_eq!(det.tun_adapter.as_deref(), Some("singbox_tun"));

        // When no TUN hijacks the default route, honor the actively routed physical NIC (WLAN).
        let direct = select_local_ipv4_from_adapters(Some("198.51.100.21"), &adapters);
        assert_eq!(direct.lan_ip.as_deref(), Some("198.51.100.21"));
        assert_eq!(direct.lan_adapter.as_deref(), Some("WLAN"));
        assert!(!direct.lan_is_tun);
        assert!(direct.tun_ip.is_none());

        // TUN-only fallback marks `lan_is_tun = true`.
        let tun_only = select_local_ipv4_from_adapters(Some("172.18.0.1"), &adapters[1..2]);
        assert_eq!(tun_only.lan_ip.as_deref(), Some("172.18.0.1"));
        assert!(tun_only.lan_is_tun);
    }
}
