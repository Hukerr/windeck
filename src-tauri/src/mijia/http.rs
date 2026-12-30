//! Synchronous HTTPS on a blocking worker. No WebView cookies, automatic
//! redirects, ambient Windows credentials, or server-provided error text.
use super::Result;
use url::Url;

pub(super) enum Request<'a> {
    Login,
    Poll,
    Exchange,
    PublicSpec,
    Cloud { cookie: &'a str, form: &'a str },
}

#[derive(Default)]
pub(super) struct Response {
    pub status: u32,
    pub body: Vec<u8>,
    pub location: Option<String>,
    pub ticket: Option<String>,
}

pub(super) trait Transport {
    fn send(&self, url: &Url, request: Request<'_>) -> Result<Response>;
}

pub(super) struct System;

pub(super) fn allowed(url: &Url, request: &Request<'_>) -> bool {
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.fragment().is_some()
    {
        return false;
    }
    let host = url.host_str().unwrap_or_default();
    match request {
        Request::Cloud { .. } => host == "api.io.mi.com" && url.path().starts_with("/app/"),
        Request::PublicSpec => {
            host == "miot-spec.org"
                && matches!(
                    url.path(),
                    "/miot-spec-v2/instances" | "/miot-spec-v2/instance"
                )
        }
        Request::Login => {
            host == "account.xiaomi.com"
                && (url.path() == "/longPolling/loginUrl" || url.path().starts_with("/pass/qr/"))
        }
        Request::Poll => {
            (host == "lp.account.xiaomi.com" || host.ends_with(".lp.account.xiaomi.com"))
                && url.path().starts_with("/lp/")
        }
        Request::Exchange => matches!(
            host,
            "sts.api.io.mi.com" | "api.io.mi.com" | "account.xiaomi.com"
        ),
    }
}

#[cfg(windows)]
impl Transport for System {
    fn send(&self, url: &Url, request: Request<'_>) -> Result<Response> {
        if !allowed(url, &request) {
            return Err("address");
        }
        windows_http::send(url, request).map_err(|e| match e.code().0 & 0xffff {
            12002 => "timeout",
            _ => "network",
        })
    }
}

#[cfg(not(windows))]
impl Transport for System {
    fn send(&self, _: &Url, _: Request<'_>) -> Result<Response> {
        Err("platform")
    }
}

#[cfg(windows)]
mod windows_http {
    use super::*;
    use crate::core::win_util::to_wide;
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use std::time::{Duration, Instant};
    use windows::core::{Error, Result as WinResult, PCWSTR};
    use windows::Win32::Foundation::E_FAIL;
    use windows::Win32::Networking::WinHttp::*;

    struct Handle(*mut c_void);
    impl Handle {
        fn new(raw: *mut c_void) -> WinResult<Self> {
            if raw.is_null() {
                return Err(Error::from_win32());
            }
            Ok(Self(raw))
        }
        fn header(&self, field: u32, index: &mut u32) -> Option<String> {
            let mut buf = vec![0u16; 8192];
            let mut size = (buf.len() * 2) as u32;
            unsafe {
                WinHttpQueryHeaders(
                    self.0,
                    field,
                    PCWSTR::null(),
                    Some(buf.as_mut_ptr().cast()),
                    &mut size,
                    index,
                )
                .ok()?;
            }
            String::from_utf16(&buf[..size as usize / 2]).ok()
        }
    }
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }

    pub(super) fn send(url: &Url, request: Request<'_>) -> WinResult<Response> {
        // A host update must not change the client identity of a live sign-in.
        let agent = to_wide("WinDeck (Windows; Xiaomi Home)");
        let host = to_wide(url.host_str().unwrap_or_default());
        let path = to_wide(&url[url::Position::BeforePath..]);
        let exchange = matches!(request, Request::Exchange);
        let max_bytes = if matches!(request, Request::PublicSpec) {
            if url.path().ends_with("/instances") {
                6 * 1024 * 1024
            } else {
                384 * 1024
            }
        } else {
            2 * 1024 * 1024
        };
        let timeout = if matches!(request, Request::Poll) {
            12_000
        } else {
            8_000
        };
        let (verb, headers, body) = match request {
            Request::Cloud { cookie, form } => ("POST", format!("Content-Type: application/x-www-form-urlencoded\r\nx-xiaomi-protocal-flag-cli: PROTOCAL-HTTP2\r\nCookie: {cookie}\r\n"), form.as_bytes()),
            _ => ("GET", String::new(), &[][..]),
        };
        let verb = to_wide(verb);
        let headers: Vec<_> = headers.encode_utf16().collect();
        let len = body.len() as u32;
        let null = PCWSTR::null();
        let start = Instant::now();
        // Handles close in reverse order and the request buffers outlive the response.
        unsafe {
            let session = Handle::new(WinHttpOpen(
                PCWSTR(agent.as_ptr()),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                null,
                null,
                0,
            ))?;
            WinHttpSetTimeouts(session.0, 3000, 4000, 4000, timeout)?;
            let conn = Handle::new(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), 443, 0))?;
            let req = Handle::new(WinHttpOpenRequest(
                conn.0,
                PCWSTR(verb.as_ptr()),
                PCWSTR(path.as_ptr()),
                null,
                null,
                std::ptr::null(),
                WINHTTP_FLAG_SECURE | WINHTTP_FLAG_ESCAPE_DISABLE,
            ))?;
            let off = WINHTTP_DISABLE_REDIRECTS
                | WINHTTP_DISABLE_COOKIES
                | WINHTTP_DISABLE_AUTHENTICATION;
            WinHttpSetOption(
                Some(req.0),
                WINHTTP_OPTION_DISABLE_FEATURE,
                Some(&off.to_ne_bytes()),
            )?;
            WinHttpSendRequest(
                req.0,
                (!headers.is_empty()).then_some(headers.as_slice()),
                (!body.is_empty()).then_some(body.as_ptr().cast()),
                len,
                len,
                0,
            )?;
            WinHttpReceiveResponse(req.0, null_mut())?;
            let mut result = Response::default();
            let mut size = 4;
            WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null,
                Some((&mut result.status as *mut u32).cast()),
                &mut size,
                null_mut(),
            )?;
            if exchange {
                let mut index = 0;
                result.location = req.header(WINHTTP_QUERY_LOCATION, &mut 0);
                for _ in 0..32 {
                    let Some(header) = req.header(WINHTTP_QUERY_SET_COOKIE, &mut index) else {
                        break;
                    };
                    if let Some(ticket) = header
                        .split(';')
                        .next()
                        .and_then(|v| v.trim().strip_prefix("serviceToken="))
                    {
                        let ticket = ticket.trim_matches('"');
                        if !ticket.is_empty() {
                            result.ticket = Some(ticket.into());
                            break;
                        }
                    }
                }
            } else if result.status == 200 {
                let mut buf = [0u8; 8192];
                loop {
                    let mut read = 0;
                    WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut read)?;
                    if read == 0 {
                        break;
                    }
                    if result.body.len() + read as usize > max_bytes
                        || start.elapsed() > Duration::from_secs(25)
                    {
                        return Err(Error::from_hresult(E_FAIL));
                    }
                    result.body.extend_from_slice(&buf[..read as usize]);
                }
            }
            Ok(result)
        }
    }
}
