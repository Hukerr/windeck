//! Mainland China only. Protocol interoperability reference: lxhyl/mijia-skill
//! (MIT, see THIRD_PARTY_LICENSE). No Home Assistant/Miloco application keys.
use super::http::{allowed, Request, Transport};
use super::Result;
use base64ct::{Base64, Encoding};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};
use url::Url;
use uuid::Uuid;

pub(super) struct Challenge {
    pub id: String,
    pub expires: Instant,
    poll: Url,
    pub session: Option<Session>,
}

// Deliberately omit passToken, login URL, local device keys, and the QR image.
#[derive(Serialize, Deserialize)]
pub(super) struct Session {
    user: String,
    ticket: String,
    security: String,
    client: String,
    #[serde(default)]
    pub(super) favorites: Vec<String>,
}

fn url(raw: &str, kind: Request<'_>) -> Result<Url> {
    let u = Url::parse(raw).map_err(|_| "address")?;
    allowed(&u, &kind).then_some(u).ok_or("address")
}

fn account_json(body: &[u8]) -> Result<Value> {
    let body = body.strip_prefix(b"&&&START&&&").unwrap_or(body);
    serde_json::from_slice(body).map_err(|_| "protocol")
}

pub(super) fn begin(http: &impl Transport) -> Result<(Challenge, Value)> {
    let endpoint = url(&format!("https://account.xiaomi.com/longPolling/loginUrl?_qrsize=360&qs=%253Fsid%253Dxiaomiio%2526_json%253Dtrue&callback=https://sts.api.io.mi.com/sts&_hasLogo=false&sid=xiaomiio&serviceParam=&_locale=zh_CN&_dc={}", chrono::Utc::now().timestamp_millis()), Request::Login)?;
    let init = http.send(&endpoint, Request::Login)?;
    if init.status != 200 {
        return Err("login");
    }
    let data = account_json(&init.body)?;
    let poll = url(data["lp"].as_str().ok_or("login")?, Request::Poll)?;
    let qr = url(data["qr"].as_str().ok_or("login")?, Request::Login)?;
    let ttl = data["timeout"].as_u64().unwrap_or(300).min(300);
    let expires = Instant::now() + Duration::from_secs(ttl);
    let image = http.send(&qr, Request::Login)?;
    if image.status != 200
        || image.body.len() > 192 * 1024
        || !image.body.starts_with(b"\x89PNG\r\n\x1a\n")
    {
        return Err("login");
    }
    let id = Uuid::new_v4().to_string();
    let view = json!({"id":id, "seconds":expires.saturating_duration_since(Instant::now()).as_secs(), "png":Base64::encode_string(&image.body)});
    Ok((
        Challenge {
            id,
            expires,
            poll,
            session: None,
        },
        view,
    ))
}

fn exchange(http: &impl Transport, location: &str) -> Result<String> {
    let mut next = url(location, Request::Exchange)?;
    for _ in 0..4 {
        let response = http.send(&next, Request::Exchange)?;
        if !(200..400).contains(&response.status) {
            break;
        }
        if let Some(t) = response.ticket {
            return Ok(t);
        }
        if !(300..400).contains(&response.status) {
            break;
        }
        let location = response.location.ok_or("login")?;
        next = next.join(&location).map_err(|_| "address")?;
        if !allowed(&next, &Request::Exchange) {
            return Err("address");
        }
    }
    Err("login")
}

impl Challenge {
    pub fn valid(&self, id: &str) -> bool {
        self.id == id && Instant::now() < self.expires
    }

    pub fn poll(&mut self, http: &impl Transport) -> Result<bool> {
        if self.session.is_some() {
            return Ok(true);
        }
        let reply = match http.send(&self.poll, Request::Poll) {
            Err("timeout") => return Ok(false),
            result => result?,
        };
        if matches!(reply.status, 204 | 408 | 504) {
            return Ok(false);
        }
        if reply.status != 200 {
            return Err("login");
        }
        let data = account_json(&reply.body)?;
        let user = match &data["userId"] {
            Value::Number(n) => n.to_string(),
            Value::String(s) => s.clone(),
            _ => return Err("login"),
        };
        let location = data["location"].as_str().ok_or("login")?;
        let session = Session {
            security: data["ssecurity"].as_str().ok_or("login")?.into(),
            user,
            ticket: exchange(http, location)?,
            favorites: Vec::new(),
            client: Uuid::new_v4().simple().to_string()[..16].to_ascii_uppercase(),
        };
        session.validate()?;
        self.session = Some(session);
        Ok(true)
    }
}

pub(super) trait Cloud {
    fn call(&self, method: Method, data: Value) -> Result<Value>;
    fn spec(&self, _urn: Option<&str>) -> Result<Vec<u8>> {
        Err("spec")
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Method {
    List,
    SharedDevices,
    Homes,
    HomeDevices,
    Read,
    Set,
    Action,
}

impl Method {
    fn path(self) -> &'static str {
        match self {
            Self::List => "/home/device_list",
            Self::SharedDevices => "/v2/home/device_list_page",
            Self::Homes => "/v2/homeroom/gethome_merged",
            Self::HomeDevices => "/v2/home/home_device_list",
            Self::Read => "/miotspec/prop/get",
            Self::Set => "/miotspec/prop/set",
            Self::Action => "/miotspec/action",
        }
    }
}

// Use RustCrypto for the standard Mi Home request MAC. Sign unescaped JSON,
// then form-encode exactly that serialization. Every call has a new nonce.
fn form(path: &str, data: &str, secret: &[u8], nonce: &[u8; 12]) -> Result<String> {
    let key = Sha256::new()
        .chain_update(secret)
        .chain_update(nonce)
        .finalize();
    let n = Base64::encode_string(nonce);
    let k = Base64::encode_string(&key);
    let mut mac = Hmac::<Sha256>::new_from_slice(&key).map_err(|_| "session")?;
    mac.update(format!("{path}&{k}&{n}&data={data}").as_bytes());
    let signature = Base64::encode_string(&mac.finalize().into_bytes());
    Ok(url::form_urlencoded::Serializer::new(String::new())
        .append_pair("_nonce", &n)
        .append_pair("data", data)
        .append_pair("signature", &signature)
        .finish())
}

impl Session {
    // Stable only for this remembered login. A fresh scan starts a new collection.
    pub(super) fn favorite_id(&self, did: &str) -> String {
        format!(
            "{:x}",
            Sha256::new()
                .chain_update(self.client.as_bytes())
                .chain_update(did.as_bytes())
                .finalize()
        )
    }
    pub fn validate(&self) -> Result<()> {
        if self.user.is_empty()
            || self.user.len() > 32
            || !self.user.bytes().all(|c| c.is_ascii_digit())
            || self.ticket.is_empty()
            || self.ticket.len() > 4096
            || !self
                .ticket
                .bytes()
                .all(|c| c.is_ascii_graphic() && c != b';')
            || self.client.len() != 16
            || !self.client.bytes().all(|c| c.is_ascii_alphanumeric())
            || self.security.len() > 256
            || !Base64::decode_vec(&self.security).is_ok_and(|v| !v.is_empty())
        {
            return Err("session");
        }
        Ok(())
    }

    pub fn request(&self, http: &impl Transport, method: Method, data: Value) -> Result<Value> {
        self.validate()?;
        let path = method.path();
        let mut nonce = [0u8; 12];
        getrandom::getrandom(&mut nonce[..8]).map_err(|_| "system")?;
        nonce[8..].copy_from_slice(&((chrono::Utc::now().timestamp() / 60) as u32).to_be_bytes());
        let secret = Base64::decode_vec(&self.security).map_err(|_| "session")?;
        let form = form(path, &data.to_string(), &secret, &nonce)?;
        let cookie = format!(
            "userId={}; serviceToken={}; PassportDeviceId={}",
            self.user, self.ticket, self.client
        );
        let endpoint =
            Url::parse(&format!("https://api.io.mi.com/app{path}")).map_err(|_| "address")?;
        // Never retry a write, even if the server closes without acknowledging it.
        let reply = http.send(
            &endpoint,
            Request::Cloud {
                cookie: &cookie,
                form: &form,
            },
        )?;
        match reply.status {
            401 => return Err("session"),
            403 => return Err("denied"),
            429 => return Err("limited"),
            200 => (),
            _ => return Err("network"),
        }
        let mut body: Value = serde_json::from_slice(&reply.body).map_err(|_| "protocol")?;
        match body["code"].as_i64() {
            Some(0) if !body["result"].is_null() => Ok(body["result"].take()),
            Some(-3 | -6 | 401) => Err("session"),
            Some(_) => Err("denied"),
            _ => Err("protocol"),
        }
    }
}

pub(super) struct Connection<'a, T>(pub &'a Session, pub &'a T);
impl<T: Transport> Cloud for Connection<'_, T> {
    fn call(&self, method: Method, data: Value) -> Result<Value> {
        self.0.request(self.1, method, data)
    }

    fn spec(&self, urn: Option<&str>) -> Result<Vec<u8>> {
        // This public request carries only a released product type, never a
        // device/account ID, name, room, session cookie or cloud signature.
        let raw = match urn {
            Some(urn)
                if urn.len() <= 180
                    && urn
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b":-._".contains(&c)) =>
            {
                format!("https://miot-spec.org/miot-spec-v2/instance?type={urn}")
            }
            None => "https://miot-spec.org/miot-spec-v2/instances?status=released".to_owned(),
            _ => return Err("spec"),
        };
        let response = self
            .1
            .send(&url(&raw, Request::PublicSpec)?, Request::PublicSpec)
            .map_err(|_| "spec")?;
        if response.status != 200 {
            return Err("spec");
        }
        Ok(response.body)
    }
}

#[test]
fn form_matches_independent_urlencoded_sample() {
    let result = form(
        "/miotspec/prop/get",
        r#"{"params":[{"name":"A&B + 茶"}]}"#,
        b"sample",
        &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    )
    .unwrap();
    assert_eq!(result, "_nonce=AAECAwQFBgcICQoL&data=%7B%22params%22%3A%5B%7B%22name%22%3A%22A%26B+%2B+%E8%8C%B6%22%7D%5D%7D&signature=FTFh116dX6wzn1XbsW5p1ZQ2bCpco7mvyU1LNWgqp%2Bc%3D");
}
