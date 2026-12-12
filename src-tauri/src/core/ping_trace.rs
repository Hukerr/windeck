//! Pure-Rust native ICMP Ping & Traceroute (`iphlpapi.dll` `IcmpSendEcho`).
//!
//! Zero child processes (`ping.exe` / `tracert.exe`), zero background automatic traffic
//! (strictly triggered on user action), zero Tauri framework imports, zero new crates.

use std::net::{Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::core::error::{AppError, AppResult};
use crate::core::types::{PingProbeResult, TraceHopInfo, TracerouteResult};

static TRACE_CANCEL: AtomicBool = AtomicBool::new(false);

pub fn cancel_traceroute() {
    TRACE_CANCEL.store(true, Ordering::Release);
}

/// Validates a hostname or IPv4 address strictly (rejects whitespace, shell chars, schemes).
pub fn validate_ping_target(raw: &str) -> AppResult<String> {
    let s = raw.trim();
    if s.is_empty() || s.len() > 253 {
        return Err(AppError::InvalidInput("请输入有效的 IPv4 地址或域名".into()));
    }
    if s.starts_with('-') || s.starts_with('.') || s.ends_with("..") {
        return Err(AppError::InvalidInput("目标主机格式不合法".into()));
    }
    if !s
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
    {
        return Err(AppError::InvalidInput(
            "目标主机仅支持英文字母、数字、点号与连字符（IPv4 或域名）".into(),
        ));
    }
    Ok(s.to_string())
}

pub fn resolve_ipv4(target: &str) -> AppResult<Ipv4Addr> {
    if let Ok(ip) = target.parse::<Ipv4Addr>() {
        return Ok(ip);
    }
    let addrs = (target, 0u16)
        .to_socket_addrs()
        .map_err(|e| AppError::System(format!("域名解析失败 ({target}): {e}")))?;
    for a in addrs {
        if let SocketAddr::V4(v4) = a {
            return Ok(*v4.ip());
        }
    }
    Err(AppError::System(format!(
        "未能解析出 {target} 的 IPv4 地址（当前原生 ICMP 探测支持 IPv4）"
    )))
}

pub fn is_private_or_local_v4(ip: Ipv4Addr) -> bool {
    ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || (ip.octets()[0] == 100 && (ip.octets()[1] & 0b1100_0000) == 64) // CGNAT 100.64.0.0/10
}

/// Computes mean absolute adjacent RTT delta (simple jitter in ms).
pub fn compute_jitter_ms(rtts: &[f64]) -> Option<f64> {
    if rtts.len() < 2 {
        return Some(0.0).filter(|_| rtts.len() == 1);
    }
    let mut sum = 0.0;
    for pair in rtts.windows(2) {
        sum += (pair[1] - pair[0]).abs();
    }
    Some((sum / (rtts.len() - 1) as f64 * 100.0).round() / 100.0)
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn icmp_status_text(code: u32) -> &'static str {
    match code {
        0 => "正常响应",
        11002 => "目标网络不可达",
        11003 => "目标主机不可达",
        11004 => "协议不可达",
        11005 => "端口不可达",
        11010 => "请求超时",
        11013 => "TTL 传输过期",
        11014 => "TTL 重组过期",
        11050 => "一般传输失败",
        _ => "探测失败",
    }
}

#[derive(Debug, Clone, Copy)]
struct RawEcho {
    status: u32,
    reply_ip: Option<Ipv4Addr>,
    rtt_ms: f64,
    reply_ttl: u8,
}

#[cfg(windows)]
fn send_icmp_echo(dest: Ipv4Addr, ttl: u8, timeout_ms: u32) -> AppResult<RawEcho> {
    use std::ffi::c_void;

    const INVALID_HANDLE: isize = -1;
    const IP_SUCCESS: u32 = 0;
    const IP_TTL_EXPIRED_TRANSIT: u32 = 11013;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct IpOptionInformation {
        ttl: u8,
        tos: u8,
        flags: u8,
        options_size: u8,
        options_data: *mut u8,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct IcmpEchoReply {
        address: u32,
        status: u32,
        round_trip_time: u32,
        data_size: u16,
        reserved: u16,
        data: *mut c_void,
        options: IpOptionInformation,
    }

    #[link(name = "iphlpapi")]
    extern "system" {
        fn IcmpCreateFile() -> isize;
        fn IcmpCloseHandle(icmp_handle: isize) -> i32;
        fn IcmpSendEcho(
            icmp_handle: isize,
            destination_address: u32,
            request_data: *const c_void,
            request_size: u16,
            request_options: *const IpOptionInformation,
            reply_buffer: *mut c_void,
            reply_size: u32,
            timeout: u32,
        ) -> u32;
    }

    let handle = unsafe { IcmpCreateFile() };
    if handle == 0 || handle == INVALID_HANDLE {
        return Err(AppError::System("无法创建 Windows ICMP 句柄".into()));
    }
    struct HandleGuard(isize);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = IcmpCloseHandle(self.0);
            }
        }
    }
    let _guard = HandleGuard(handle);

    let payload = b"WinDeck-ICMP-Probe-Payload-00001"; // 32 bytes
    let dest_u32 = u32::from_ne_bytes(dest.octets());
    let opts = IpOptionInformation {
        ttl: ttl.max(1),
        tos: 0,
        flags: 0,
        options_size: 0,
        options_data: std::ptr::null_mut(),
    };

    let reply_size = std::mem::size_of::<IcmpEchoReply>() + payload.len() + 64;
    let words = reply_size.div_ceil(std::mem::size_of::<u64>());
    let mut reply_buf = vec![0u64; words];
    let alloc_bytes = words * std::mem::size_of::<u64>();

    let t0 = Instant::now();
    let count = unsafe {
        IcmpSendEcho(
            handle,
            dest_u32,
            payload.as_ptr().cast::<c_void>(),
            payload.len() as u16,
            &opts,
            reply_buf.as_mut_ptr().cast::<c_void>(),
            alloc_bytes as u32,
            timeout_ms.clamp(150, 8_000),
        )
    };
    let wall_ms = t0.elapsed().as_secs_f64() * 1000.0;

    if count == 0 {
        let last_err = std::io::Error::last_os_error()
            .raw_os_error()
            .map(|x| x as u32)
            .unwrap_or(11010);
        let code = if last_err >= 11000 { last_err } else { 11010 };
        return Ok(RawEcho {
            status: code,
            reply_ip: None,
            rtt_ms: 0.0,
            reply_ttl: 0,
        });
    }

    let reply = unsafe { &*(reply_buf.as_ptr().cast::<IcmpEchoReply>()) };
    let has_ip = reply.status == IP_SUCCESS || reply.status == IP_TTL_EXPIRED_TRANSIT;
    let reply_ip = if has_ip && reply.address != 0 {
        Some(Ipv4Addr::from(reply.address.to_ne_bytes()))
    } else {
        None
    };
    // IcmpSendEcho reports integer ms; use sub-ms wall clock when kernel reports 0 ms.
    let precise_ms = if reply.round_trip_time == 0 {
        (wall_ms.min(0.99) * 100.0).round() / 100.0
    } else if (wall_ms - reply.round_trip_time as f64).abs() < 2.5 {
        (wall_ms * 10.0).round() / 10.0
    } else {
        reply.round_trip_time as f64
    };

    Ok(RawEcho {
        status: reply.status,
        reply_ip,
        rtt_ms: precise_ms.max(0.05),
        reply_ttl: reply.options.ttl,
    })
}

#[cfg(not(windows))]
fn send_icmp_echo(_dest: Ipv4Addr, _ttl: u8, _timeout_ms: u32) -> AppResult<RawEcho> {
    Err(AppError::System("原生 ICMP 仅支持 Windows".into()))
}

pub fn probe_ping(raw_host: &str, timeout_ms: u32) -> AppResult<PingProbeResult> {
    let host = validate_ping_target(raw_host)?;
    let ts_ms = now_unix_ms();
    let ip = match resolve_ipv4(&host) {
        Ok(v) => v,
        Err(e) => {
            return Ok(PingProbeResult {
                ts_ms,
                host,
                resolved_ip: None,
                ok: false,
                rtt_ms: None,
                ttl: None,
                status_code: 11050,
                status_text: e.to_string(),
            });
        }
    };
    let echo = send_icmp_echo(ip, 128, timeout_ms)?;
    let ok = echo.status == 0;
    Ok(PingProbeResult {
        ts_ms,
        host,
        resolved_ip: Some(ip.to_string()),
        ok,
        rtt_ms: ok.then_some(echo.rtt_ms),
        ttl: ok.then_some(echo.reply_ttl),
        status_code: echo.status,
        status_text: icmp_status_text(echo.status).into(),
    })
}

pub fn run_traceroute(
    raw_host: &str,
    max_hops: u8,
    timeout_ms: u32,
    probes_per_hop: u8,
) -> AppResult<TracerouteResult> {
    TRACE_CANCEL.store(false, Ordering::Release);
    let host = validate_ping_target(raw_host)?;
    let dest = resolve_ipv4(&host)?;
    let max_h = max_hops.clamp(1, 30);
    let probes = probes_per_hop.clamp(1, 5) as u32;
    let tout = timeout_ms.clamp(250, 3_000);

    let t0 = Instant::now();
    let mut hops = Vec::new();
    let mut reached = false;
    let mut cancelled = false;
    let mut consecutive_timeouts = 0u32;

    for ttl in 1..=max_h {
        if TRACE_CANCEL.load(Ordering::Acquire) {
            cancelled = true;
            break;
        }
        let mut hop_ip: Option<Ipv4Addr> = None;
        let mut rtts: Vec<f64> = Vec::new();
        let mut reached_here = false;
        let mut sent = 0u32;

        for _ in 0..probes {
            if TRACE_CANCEL.load(Ordering::Acquire) {
                cancelled = true;
                break;
            }
            sent += 1;
            if let Ok(echo) = send_icmp_echo(dest, ttl, tout) {
                if let Some(ip) = echo.reply_ip {
                    hop_ip.get_or_insert(ip);
                    rtts.push(echo.rtt_ms);
                    if echo.status == 0 || ip == dest {
                        reached_here = true;
                    }
                }
            }
        }
        if sent == 0 {
            break;
        }
        let received = rtts.len() as u32;
        let loss_pct = (((sent - received) as f64 / sent as f64) * 1000.0).round() / 10.0;
        let last_ms = rtts.last().copied();
        let min_ms = rtts.iter().copied().reduce(f64::min);
        let max_ms = rtts.iter().copied().reduce(f64::max);
        let avg_ms = if rtts.is_empty() {
            None
        } else {
            let avg = rtts.iter().sum::<f64>() / rtts.len() as f64;
            Some((avg * 10.0).round() / 10.0)
        };
        let jitter_ms = compute_jitter_ms(&rtts);

        hops.push(TraceHopInfo {
            hop: ttl,
            ip: hop_ip.map(|x| x.to_string()),
            is_private: hop_ip.is_some_and(is_private_or_local_v4),
            reached_target: reached_here,
            sent,
            received,
            loss_pct,
            last_ms,
            min_ms,
            avg_ms,
            max_ms,
            jitter_ms,
        });

        if reached_here {
            reached = true;
            break;
        }
        if received == 0 {
            consecutive_timeouts += 1;
            if consecutive_timeouts >= 5 && ttl >= 8 {
                break;
            }
        } else {
            consecutive_timeouts = 0;
        }
    }

    Ok(TracerouteResult {
        host,
        resolved_ip: dest.to_string(),
        reached,
        cancelled,
        elapsed_ms: t0.elapsed().as_millis() as u64,
        hops,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_ping_target_accepts_ip_and_domains_and_blocks_injection() {
        assert_eq!(validate_ping_target(" 223.5.5.5 ").unwrap(), "223.5.5.5");
        assert_eq!(validate_ping_target("dns.alidns.com").unwrap(), "dns.alidns.com");
        assert!(validate_ping_target("").is_err());
        assert!(validate_ping_target("1.1.1.1 & calc").is_err());
        assert!(validate_ping_target("https://1.1.1.1").is_err());
        assert!(validate_ping_target("-n 1 1.1.1.1").is_err());
    }

    #[test]
    fn jitter_calculation_and_private_v4_check() {
        assert_eq!(compute_jitter_ms(&[]), None);
        assert_eq!(compute_jitter_ms(&[10.0]), Some(0.0));
        assert_eq!(compute_jitter_ms(&[10.0, 14.0, 12.0, 18.0]), Some(4.0));
        assert!(is_private_or_local_v4(Ipv4Addr::new(192, 168, 1, 1)));
        assert!(is_private_or_local_v4(Ipv4Addr::new(100, 64, 0, 1)));
        assert!(!is_private_or_local_v4(Ipv4Addr::new(223, 5, 5, 5)));
    }
}
