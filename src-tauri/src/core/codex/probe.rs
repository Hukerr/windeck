use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpStream};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::core::{network, proxy_traffic, win_util};

#[derive(Clone, Copy)]
enum Target {
    Domestic,
    Overseas,
    Web,
    WithoutProxy,
    WebSocket,
    Status,
}

impl Target {
    fn endpoint(self) -> (&'static str, &'static str) {
        match self {
            Self::Domestic => ("www.baidu.com", "/robots.txt"),
            Self::Overseas => ("www.gstatic.com", "/generate_204"),
            Self::Web | Self::WithoutProxy => ("chatgpt.com", "/codex"),
            Self::WebSocket => ("chatgpt.com", "/backend-api/codex/responses"),
            Self::Status => ("status.openai.com", "/api/v2/components.json"),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Probe {
    pub http: Option<u16>,
    pub error: Option<u32>,
    pub ms: u64,
}

impl Probe {
    pub fn responded(&self) -> bool {
        self.http.is_some_and(|code| code != 407)
    }

    pub fn success(&self) -> bool {
        matches!(self.http, Some(200..=399))
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Official {
    pub desktop: Option<bool>,
    pub web: Option<bool>,
    pub api: Option<bool>,
}

impl Official {
    fn parse(body: &[u8]) -> Option<Self> {
        let data: serde_json::Value = serde_json::from_slice(body).ok()?;
        let mut official = Self::default();
        for entry in data.get("components")?.as_array()? {
            let status = match entry["status"].as_str() {
                Some("operational") => Some(true),
                Some(
                    "degraded_performance"
                    | "partial_outage"
                    | "major_outage"
                    | "under_maintenance",
                ) => Some(false),
                _ => None,
            };
            match entry["name"].as_str() {
                Some("Codex in ChatGPT Desktop") => official.desktop = status,
                Some("Codex on Web") => official.web = status,
                Some("Codex API") => official.api = status,
                _ => (),
            }
        }
        Some(official)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    pub tun: bool,
    pub system_proxy: bool,
    pub local_proxy_ok: Option<bool>,
    pub domestic: Probe,
    pub overseas: Probe,
    pub web: Probe,
    pub without_proxy: Option<Probe>,
    pub websocket: Option<Probe>,
    pub status: Probe,
    pub official: Official,
}

fn check(target: Target) -> (Probe, Vec<u8>) {
    let start = Instant::now();
    let (http, error, body) = match request(target) {
        Ok((status, bytes)) => (Some(status), None, bytes),
        Err(code) => (None, Some(code), vec![]),
    };
    let ms = start.elapsed().as_millis() as u64;
    (Probe { http, error, ms }, body)
}

fn local_proxy_reachable(server: &str) -> Option<bool> {
    let https = if server.contains('=') {
        server.split(';').find_map(|entry| {
            let (protocol, value) = entry.split_once('=')?;
            protocol
                .trim()
                .eq_ignore_ascii_case("https")
                .then_some(value.trim())
        })?
    } else {
        server
    };
    let port = *proxy_traffic::parse_system_proxy_ports(https).first()?;
    let available =
        |ip| TcpStream::connect_timeout(&(ip, port).into(), Duration::from_millis(500)).is_ok();
    let ipv4 = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let ipv6 = IpAddr::V6(Ipv6Addr::LOCALHOST);
    if https.contains("::1") {
        return Some(available(ipv6));
    }
    Some(available(ipv4) || (https.to_ascii_lowercase().contains("localhost") && available(ipv6)))
}

pub(super) fn collect(include_websocket: bool) -> Evidence {
    let proxy = network::read_system_proxy();
    let tun = win_util::enumerate_active_ipv4_adapters_native()
        .iter()
        .any(|a| {
            proxy_traffic::is_likely_tun_adapter(&a.alias, "", a.ipv4.parse().ok(), a.prefix_len)
        });
    // NO_PROXY only skips WinHTTP proxy selection. A VPN/TUN may still route both paths.
    std::thread::scope(|scope| {
        let domestic = scope.spawn(|| check(Target::Domestic).0);
        let overseas = scope.spawn(|| check(Target::Overseas).0);
        let web = scope.spawn(|| check(Target::Web).0);
        let without_proxy = proxy
            .enabled
            .then(|| scope.spawn(|| check(Target::WithoutProxy).0));
        let websocket = include_websocket.then(|| scope.spawn(|| check(Target::WebSocket).0));
        let status = scope.spawn(|| check(Target::Status));
        let local_proxy_ok = if proxy.enabled {
            local_proxy_reachable(&proxy.server)
        } else {
            None
        };
        let (status, body) = status.join().unwrap();
        Evidence {
            tun,
            system_proxy: proxy.enabled,
            local_proxy_ok,
            domestic: domestic.join().unwrap(),
            overseas: overseas.join().unwrap(),
            web: web.join().unwrap(),
            without_proxy: without_proxy.map(|p| p.join().unwrap()),
            websocket: websocket.map(|p| p.join().unwrap()),
            status,
            official: Official::parse(&body).unwrap_or_default(),
        }
    })
}

#[cfg(windows)]
fn request(target: Target) -> Result<(u16, Vec<u8>), u32> {
    use std::ffi::c_void;
    use windows::core::{Error, PCWSTR};
    use windows::Win32::Networking::WinHttp::*;

    struct Handle(*mut c_void);
    impl Handle {
        fn new(raw: *mut c_void) -> windows::core::Result<Self> {
            if raw.is_null() {
                return Err(Error::from_win32());
            }
            Ok(Self(raw))
        }
    }
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }

    fn send(target: Target) -> windows::core::Result<(u16, Vec<u8>)> {
        let (host, path) = target.endpoint();
        let access = match target {
            Target::Domestic | Target::WithoutProxy => WINHTTP_ACCESS_TYPE_NO_PROXY,
            _ => WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        };
        let method = match target {
            Target::WebSocket | Target::Status => "GET",
            _ => "HEAD",
        };
        let agent = win_util::to_wide(concat!("WinDeck/", env!("CARGO_PKG_VERSION")));
        let host = win_util::to_wide(host);
        let path = win_util::to_wide(path);
        let verb = win_util::to_wide(method);
        let null = PCWSTR::null();
        // Synchronous WinHTTP. All pointer-backed arguments outlive the call, and the
        // handles close in reverse order. No session, token or body is sent to Codex.
        unsafe {
            let session = Handle::new(WinHttpOpen(PCWSTR(agent.as_ptr()), access, null, null, 0))?;
            WinHttpSetTimeouts(session.0, 3000, 4000, 4000, 5000)?;
            let connection = Handle::new(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), 443, 0))?;
            let req = Handle::new(WinHttpOpenRequest(
                connection.0,
                PCWSTR(verb.as_ptr()),
                PCWSTR(path.as_ptr()),
                null,
                null,
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            ))?;
            let off = WINHTTP_DISABLE_REDIRECTS
                | WINHTTP_DISABLE_AUTHENTICATION
                | WINHTTP_DISABLE_COOKIES;
            WinHttpSetOption(
                Some(req.0),
                WINHTTP_OPTION_DISABLE_FEATURE,
                Some(&off.to_ne_bytes()),
            )?;
            if matches!(target, Target::WebSocket) {
                WinHttpSetOption(Some(req.0), WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET, None)?;
            }
            WinHttpSendRequest(req.0, None, None, 0, 0, 0)?;
            WinHttpReceiveResponse(req.0, std::ptr::null_mut())?;
            let mut code = 0u32;
            let mut size = std::mem::size_of::<u32>() as u32;
            WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null,
                Some((&mut code as *mut u32).cast()),
                &mut size,
                std::ptr::null_mut(),
            )?;
            if matches!(target, Target::WebSocket) && code == 101 {
                let socket = Handle::new(WinHttpWebSocketCompleteUpgrade(req.0, 0))?;
                let _ = WinHttpWebSocketShutdown(socket.0, 1000, None, 0);
            }
            let mut body = Vec::new();
            if matches!(target, Target::Status) && code == 200 {
                let mut buf = [0u8; 4096];
                let start = Instant::now();
                while body.len() < 128 * 1024 && start.elapsed() < Duration::from_secs(6) {
                    let mut read = 0;
                    WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut read)?;
                    if read == 0 {
                        break;
                    }
                    body.extend_from_slice(&buf[..read as usize]);
                }
            }
            Ok((code as u16, body))
        }
    }
    send(target).map_err(|error| error.code().0 as u32 & 0xffff)
}

#[cfg(not(windows))]
fn request(_target: Target) -> Result<(u16, Vec<u8>), u32> {
    Err(50)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_known_codex_components() {
        let body = br#"{"components":[
            {"name":"File uploads","status":"major_outage"},
            {"name":"Codex in ChatGPT Desktop","status":"operational"},
            {"name":"Codex on Web","status":"partial_outage"},
            {"name":"Codex API","status":"unexpected"}]}"#;
        let official = Official::parse(body).unwrap();
        assert_eq!(official.desktop, Some(true));
        assert_eq!(official.web, Some(false));
        assert_eq!(official.api, None);
        assert!(Official::parse(b"{}").is_none());
    }
}
