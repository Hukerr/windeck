//! Local-only Sunshine transport. Never consult proxies, redirect a request,
//! log a request body, or change Windows root certificate trust.
use super::{
    err,
    machine::{self, Host},
    Result,
};
use crate::core::{dpapi, store::Store};
use base64ct::{Base64, Encoding};
use schannel::{
    schannel_cred::{Direction, Protocol, SchannelCred},
    tls_stream::Builder,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    time::Duration,
};

pub(super) const OFFLINE: &str = "暂时无法连接本机串流服务，请等待几秒后重新检测。";
const TLS: &str =
    "无法核对本机 Sunshine 的身份证书。已停止发送账户和配对信息，请从官方管理页检查。";
const PROTOCOL: &str = "这个版本的管理接口未能返回有效结果，请使用官方管理页面。";
const MAX: usize = 2 * 1024 * 1024;
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Session {
    Stopped,
    Unknown,
    Busy,
    Free,
}
pub(super) struct Response {
    pub code: u16,
    pub welcome: bool,
    pub data: Vec<u8>,
}
fn tcp(port: u16, wait: u64) -> Result<TcpStream> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let socket =
        TcpStream::connect_timeout(&addr, Duration::from_millis(1250)).map_err(|_| OFFLINE)?;
    socket
        .set_read_timeout(Some(Duration::from_secs(wait)))
        .map_err(|_| OFFLINE)?;
    socket
        .set_write_timeout(Some(Duration::from_secs(3)))
        .map_err(|_| OFFLINE)?;
    Ok(socket)
}
pub(super) fn receive(mut input: impl Read) -> Result<Response> {
    let mut buf = Vec::new();
    let mut next = [0u8; 8192];
    let mut boundary = 0;
    loop {
        if buf.len() > 16384 {
            return err(PROTOCOL);
        }
        let n = input.read(&mut next).map_err(|_| OFFLINE)?;
        if n == 0 {
            return err(PROTOCOL);
        }
        buf.extend_from_slice(&next[..n]);
        if let Some(i) = buf[boundary..].windows(4).position(|v| v == b"\r\n\r\n") {
            boundary += i + 4;
            break;
        }
        boundary = buf.len().saturating_sub(3)
    }
    let mut lines = std::str::from_utf8(&buf[..boundary])
        .map_err(|_| PROTOCOL)?
        .lines();
    let line = lines.next().ok_or(PROTOCOL)?;
    if !line.starts_with("HTTP/1.") {
        return err(PROTOCOL);
    }
    let code = line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or(PROTOCOL)?;
    let mut length = None;
    let mut welcome = false;
    for line in lines.filter(|v| !v.is_empty()) {
        let (k, v) = line.split_once(':').ok_or(PROTOCOL)?;
        if k.eq_ignore_ascii_case("content-length") {
            let size = v.trim().parse::<usize>().map_err(|_| PROTOCOL)?;
            if size > MAX || length.is_some() {
                return err(PROTOCOL);
            }
            length = Some(size)
        }
        if k.eq_ignore_ascii_case("transfer-encoding") {
            return err(PROTOCOL);
        }
        if k.eq_ignore_ascii_case("location") && code == 307 && v.trim() == "/welcome" {
            welcome = true
        }
    }
    let mut data = buf.split_off(boundary);
    if let Some(len) = length {
        if data.len() > len {
            return err(PROTOCOL);
        }
        let offset = data.len();
        data.resize(len, 0);
        input.read_exact(&mut data[offset..]).map_err(|_| OFFLINE)?;
    } else if code == 200 {
        input
            .take(MAX as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| OFFLINE)?;
        if data.len() > MAX {
            return err(PROTOCOL);
        }
    }
    Ok(Response {
        code,
        welcome,
        data,
    })
}

pub(super) struct Client {
    port: u16,
    cert: String,
}
impl Client {
    pub fn read_pin(h: &Host) -> Result<String> {
        if !h.control() {
            return err(OFFLINE);
        }
        let path = h.root.join(r"config\credentials\cacert.pem");
        machine::plain_path(&path)?;
        let mut s = String::new();
        fs::File::open(path)
            .map_err(|_| TLS)?
            .take(32768)
            .read_to_string(&mut s)
            .map_err(|_| TLS)?;
        let data = s
            .trim()
            .strip_prefix("-----BEGIN CERTIFICATE-----")
            .and_then(|v| v.strip_suffix("-----END CERTIFICATE-----"))
            .ok_or(TLS)?;
        let cert = Base64::decode_vec(&data.split_ascii_whitespace().collect::<String>())
            .map_err(|_| TLS)?;
        if cert.len() < 128 {
            return err(TLS);
        }
        Ok(format!("{:x}", Sha256::digest(&cert)))
    }
    fn entropy(h: &Host) -> Vec<u8> {
        format!("WinDeck/Sunshine/identity/v1/{}", h.root.display()).into_bytes()
    }
    pub fn remember(store: &Store, h: &Host, cert: &str) -> Result<()> {
        if cert.len() != 64 || !cert.bytes().all(|v| v.is_ascii_hexdigit()) {
            return err(TLS);
        }
        let sealed = dpapi::protect(cert, &Self::entropy(h)).map_err(|_| TLS)?;
        store
            .set_kv("streaming_identity", &sealed)
            .map_err(|_| TLS.into())
    }
    pub fn new(store: &Store, h: &Host) -> Result<Self> {
        if !h.control() {
            return err(OFFLINE);
        }
        let cert = Self::read_pin(h)
            .ok()
            .or_else(|| {
                let raw = store.get_kv("streaming_identity").ok()??;
                dpapi::unprotect(&raw, &Self::entropy(h))
            })
            .ok_or(TLS)?;
        Ok(Self {
            port: h.port.checked_add(1).ok_or(TLS)?,
            cert,
        })
    }
    pub fn purpose(&self) -> Vec<u8> {
        Sha256::new()
            .chain_update(b"WinDeck/Sunshine/admin/v1")
            .chain_update(&self.cert)
            .finalize()
            .to_vec()
    }
    pub fn request(
        &self,
        path: &str,
        basic: &str,
        body: Option<&[u8]>,
        token: &str,
    ) -> Result<Response> {
        let socket = tcp(
            self.port,
            if path == "/api/pin" && body.is_some() {
                35
            } else {
                5
            },
        )?;
        let credentials = SchannelCred::builder()
            .enabled_protocols(&[Protocol::Tls12, Protocol::Tls13])
            .acquire(Direction::Outbound)
            .map_err(|_| TLS)?;
        let pinned = self.cert.clone();
        let mut tls =
            Builder::new()
                .domain("localhost")
                .verify_callback(move |info| {
                    if info.chain().and_then(|c| c.get(0)).is_some_and(|leaf| {
                        format!("{:x}", Sha256::digest(leaf.to_der())) == pinned
                    }) {
                        Ok(())
                    } else {
                        Err(io::Error::from(io::ErrorKind::PermissionDenied))
                    }
                })
                .connect(credentials, socket)
                .map_err(|_| TLS)?;
        if format!(
            "{:x}",
            Sha256::digest(tls.peer_certificate().map_err(|_| TLS)?.to_der())
        ) != self.cert
        {
            return err(TLS);
        }
        let method = if body.is_some() { "POST" } else { "GET" };
        let mut req=format!("{method} {path} HTTP/1.1\r\nHost: localhost:{}\r\nUser-Agent: WinDeck\r\nAccept: application/json\r\nConnection: close\r\n",self.port);
        if !basic.is_empty() {
            req.push_str(&format!("Authorization: Basic {basic}\r\n"))
        }
        if !token.is_empty() {
            if token.len() > 256 || !token.bytes().all(|b| b.is_ascii_graphic()) {
                return err(PROTOCOL);
            }
            req.push_str(&format!("X-CSRF-Token: {token}\r\n"))
        }
        if let Some(data) = body {
            req.push_str(&format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                data.len()
            ))
        }
        req.push_str("\r\n");
        tls.write_all(req.as_bytes()).map_err(|_| OFFLINE)?;
        if let Some(data) = body {
            tls.write_all(data).map_err(|_| OFFLINE)?;
        }
        tls.flush().map_err(|_| OFFLINE)?;
        receive(tls)
    }
}

pub(super) fn parse_info(reply: Response) -> Session {
    if reply.code != 200 {
        return Session::Unknown;
    }
    let Ok(body) = std::str::from_utf8(&reply.data) else {
        return Session::Unknown;
    };
    let field = |name: &str| {
        let key = format!("<{name}>");
        let (_, s) = body.split_once(&key)?;
        if s.contains(&key) {
            return None;
        }
        s.split_once(&format!("</{name}>")).map(|v| v.0)
    };
    if !body.contains("<root ")
        || !body.contains("status_code=\"200\"")
        || !body.contains("</root>")
    {
        return Session::Unknown;
    }
    match (field("state"), field("currentgame")) {
        (Some("SUNSHINE_SERVER_BUSY"), _) => Session::Busy,
        (Some("SUNSHINE_SERVER_FREE"), Some("0")) => Session::Free,
        _ => Session::Unknown,
    }
}
pub(super) fn session(port: u16) -> Session {
    let status = || -> Result<Session> {
        let mut stream = tcp(port, 2)?;
        write!(
            stream,
            "GET /serverinfo HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n"
        )
        .map_err(|_| OFFLINE)?;
        Ok(parse_info(receive(stream)?))
    };
    status().unwrap_or(Session::Unknown)
}
