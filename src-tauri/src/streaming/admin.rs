//! Sunshine's authenticated native API. Only presentation fields can leave
//! this module. In particular, the configuration, launch commands, license
//! holder, authentication headers and approval codes never go into snapshots.
use super::{
    err,
    local::{Client, Response},
    machine::Host,
    Result,
};
use crate::core::{dpapi, store::Store};
use base64ct::{Base64, Encoding};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::net::IpAddr;

const AUTH: &str = "请使用已有的 Sunshine 管理账户登录。不会更改原密码。";
const REQUEST: &str = "本机管理接口未确认这次请求。请先刷新核对结果，或打开官方管理页。";
const VAULT: &str = "Windows 无法安全保存本机管理信息，已停止操作。";
const KEY: &str = "streaming_login";
const PENDING: &str = "streaming_new_login";
const ACCOUNT: &str = "/api/password";
const CONFIG: &str = "/api/config";

pub(super) trait Transport {
    fn call(&self, path: &str, basic: &str, body: Option<&[u8]>, token: &str) -> Result<Response>;
    fn purpose(&self) -> Vec<u8>;
}
impl Transport for Client {
    fn call(&self, path: &str, basic: &str, body: Option<&[u8]>, token: &str) -> Result<Response> {
        self.request(path, basic, body, token)
    }
    fn purpose(&self) -> Vec<u8> {
        self.purpose()
    }
}

#[derive(Serialize, Deserialize)]
struct Login {
    user: String,
    secret: String,
    generated: bool,
}
impl Login {
    fn basic(&self) -> String {
        Base64::encode_string(format!("{}:{}", self.user, self.secret).as_bytes())
    }
    fn from_form(user: &str, secret: &str) -> Result<Self> {
        let user = user.trim();
        if user.is_empty()
            || user.len() > 128
            || user.contains(':')
            || user.chars().any(char::is_control)
            || secret.is_empty()
            || secret.len() > 1024
            || secret.chars().any(char::is_control)
        {
            return err("请输入有效的管理用户名和密码。");
        }
        Ok(Self {
            user: user.into(),
            secret: secret.into(),
            generated: false,
        })
    }
    fn generated() -> Result<Self> {
        let mut bytes = [0u8; 30];
        getrandom::getrandom(&mut bytes).map_err(|_| VAULT)?;
        Ok(Self {
            user: format!("deck-{}", uuid::Uuid::new_v4().simple()),
            secret: Base64::encode_string(&bytes),
            generated: true,
        })
    }
}
#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub(super) struct Access {
    pub state: &'static str,
    pub message: String,
    pub generated: bool,
    pub host_name: String,
    pub clients: Option<Vec<Device>>,
    pub apps: Option<Vec<String>>,
    pub vigem: Option<bool>,
    pub hid: Option<bool>,
    pub licensed: Option<bool>,
}
impl Access {
    pub fn flag(state: &'static str, message: &str) -> Self {
        Self {
            state,
            message: message.into(),
            ..Self::default()
        }
    }
}
#[derive(Serialize, Deserialize)]
pub(super) struct Device {
    uuid: String,
    name: String,
    enabled: bool,
}
#[derive(Serialize, Deserialize)]
pub(super) struct Pending {
    id: String,
    name: String,
    #[serde(skip_serializing)]
    address: String,
}
fn local_address(address: &str) -> bool {
    match address.parse::<IpAddr>().map(|v| v.to_canonical()) {
        Ok(IpAddr::V4(v)) => v.is_private() || v.is_link_local(),
        Ok(IpAddr::V6(v)) => v.is_unique_local() || v.is_unicast_link_local(),
        Err(_) => false,
    }
}
fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(128)
        .collect::<String>()
        .trim()
        .to_owned()
}
fn content(resp: Response) -> Result<Value> {
    match resp.code {
        200 => serde_json::from_slice(&resp.data).map_err(|_| REQUEST.into()),
        401 => err(AUTH),
        _ => err(REQUEST),
    }
}
pub(super) struct Admin<'s, T> {
    pub store: &'s Store,
    pub api: T,
}
impl<T: Transport> Admin<'_, T> {
    fn read(&self, key: &str) -> Option<Login> {
        let raw = self.store.get_kv(key).ok()??;
        serde_json::from_str(&dpapi::unprotect(&raw, &self.api.purpose())?).ok()
    }
    fn save(&self, key: &str, login: &Login) -> Result<()> {
        let data = serde_json::to_string(login).map_err(|_| VAULT)?;
        let enc = dpapi::protect(&data, &self.api.purpose()).map_err(|_| VAULT)?;
        self.store.set_kv(key, &enc).map_err(|_| VAULT.into())
    }
    fn get(&self, auth: &str, path: &str) -> Result<Value> {
        content(self.api.call(path, auth, None, "")?)
    }
    fn post(&self, auth: &str, path: &str, arg: Value) -> Result<()> {
        let token = if auth.is_empty() {
            if path != ACCOUNT {
                return err(AUTH);
            }
            String::new()
        } else {
            self.get(auth, "/api/csrf-token")?["csrf_token"]
                .as_str()
                .filter(|v| !v.is_empty())
                .ok_or(REQUEST)?
                .to_owned()
        };
        let body = serde_json::to_vec(&arg).map_err(|_| REQUEST)?;
        let reply = content(self.api.call(path, auth, Some(&body), &token)?)?;
        if reply["status"] == true {
            return Ok(());
        }
        if path == "/api/pin" {
            return err("配对未完成，请在掌机上重新发起配对并输入新码。");
        }
        err(REQUEST)
    }
    fn config(&self, auth: &str) -> Result<Value> {
        let config = self.get(auth, CONFIG)?;
        if config["status"] != true || config["version"].as_str().is_none() {
            return err(REQUEST);
        }
        Ok(config)
    }
    fn authenticated(&self) -> Result<(Login, Value)> {
        // Failed credentials are never retried against a different certificate.
        for key in [PENDING, KEY] {
            if let Some(login) = self.read(key) {
                match self.config(&login.basic()) {
                    Ok(config) => {
                        if key == PENDING {
                            self.save(KEY, &login)?;
                            self.store.set_kv(PENDING, "").map_err(|_| VAULT)?;
                        }
                        return Ok((login, config));
                    }
                    Err(e) if e == AUTH => continue,
                    Err(e) => return Err(e),
                }
            }
        }
        err(AUTH)
    }
    pub fn sign_in(&self, user: &str, secret: &str) -> Result<()> {
        let login = Login::from_form(user, secret)?;
        self.config(&login.basic())?;
        self.save(KEY, &login)?;
        self.store.set_kv(PENDING, "").map_err(|_| VAULT.into())
    }
    pub fn initialize(&self) -> Result<()> {
        let check = self.api.call(CONFIG, "", None, "")?;
        if !check.welcome || check.code != 307 {
            return err("已有管理账户或无法确认是否初次使用，已保留原设置。");
        }
        self.create(None, Login::generated()?)
    }
    pub fn personalize(&self, user: &str, secret: &str) -> Result<()> {
        let (old, _) = self.authenticated()?;
        if !old.generated || secret.chars().count() < 12 {
            return err("仅能为 WinDeck 新建的管理账户设置至少 12 位的密码。");
        }
        self.create(Some(old), Login::from_form(user, secret)?)
    }
    fn create(&self, old: Option<Login>, new: Login) -> Result<()> {
        // Persist the candidate under DPAPI before posting. A lost response
        // must not lock the owner out or cause a second password change.
        self.save(PENDING, &new)?;
        let basic = old.as_ref().map(Login::basic).unwrap_or_default();
        let (user, secret) = old.map(|v| (v.user, v.secret)).unwrap_or_default();
        self.post(
            &basic,
            ACCOUNT,
            json!({"currentUsername":user,"currentPassword":secret,
            "newUsername":new.user,"newPassword":new.secret,"confirmNewPassword":new.secret}),
        )?;
        self.config(&new.basic())?;
        self.save(KEY, &new)?;
        self.store.set_kv(PENDING, "").map_err(|_| VAULT.into())
    }
    fn clients(&self, auth: &str) -> Result<Vec<Device>> {
        let mut items: Vec<Device> =
            serde_json::from_value(self.get(auth, "/api/clients/list")?["named_certs"].take())
                .map_err(|_| REQUEST)?;
        for item in &mut items {
            item.name = clean(&item.name)
        }
        Ok(items)
    }
    fn apps(&self, auth: &str) -> Result<Vec<String>> {
        let v = self.get(auth, "/api/apps")?;
        v["apps"]
            .as_array()
            .ok_or(REQUEST)?
            .iter()
            .map(|v| v["name"].as_str().map(clean).ok_or_else(|| REQUEST.into()))
            .collect()
    }
    pub fn status(&self) -> Result<Access> {
        let (account, config) = match self.authenticated() {
            Ok(v) => v,
            Err(e) if e == AUTH => {
                let probe = self.api.call(CONFIG, "", None, "")?;
                if probe.welcome && probe.code == 307 {
                    return Ok(Access::flag("new", ""));
                }
                if probe.code == 401 {
                    return Ok(Access::flag("login", AUTH));
                }
                return err(REQUEST);
            }
            Err(e) => return Err(e),
        };
        let basic = account.basic();
        let drivers = self
            .get(&basic, "/api/virtual-input/status")
            .unwrap_or_default();
        let licensed = if drivers["virtualhid"]["installed"] == true {
            self.get(&basic, "/api/virtual-input/license")
                .ok()
                .and_then(|l| l["licensed"].as_bool())
        } else {
            None
        };
        Ok(Access {
            state: "ready",
            generated: account.generated,
            host_name: clean(config["sunshine_name"].as_str().unwrap_or("")),
            clients: self.clients(&basic).ok(),
            apps: self.apps(&basic).ok(),
            vigem: drivers["vigembus"]["version_compatible"].as_bool(),
            hid: drivers["virtualhid"]["version_compatible"].as_bool(),
            licensed,
            message: String::new(),
        })
    }
    fn pending_for(&self, auth: &str) -> Result<Vec<Pending>> {
        let mut items: Vec<Pending> =
            serde_json::from_value(self.get(auth, "/api/pin")?["pairings"].take())
                .map_err(|_| REQUEST)?;
        items.retain(|v| {
            v.id.len() == 32
                && v.id.bytes().all(|b| b.is_ascii_hexdigit())
                && local_address(&v.address)
        });
        for item in &mut items {
            item.name = clean(&item.name)
        }
        Ok(items)
    }
    pub fn pending(&self) -> Result<Vec<Pending>> {
        let login = self.read(KEY).ok_or(AUTH)?;
        self.pending_for(&login.basic())
    }
    pub fn pair(&self, id: &str, pin: &str, name: &str) -> Result<()> {
        if pin.len() != 4 || !pin.bytes().all(|b| b.is_ascii_digit()) {
            return err("请输入掌机上显示的四位数字。");
        }
        let label = clean(name);
        if label.is_empty() || label.len() > 128 {
            return err("请为这台掌机取一个简短的名称。");
        }
        let auth = self.read(KEY).ok_or(AUTH)?.basic();
        if self
            .pending_for(&auth)?
            .iter()
            .filter(|v| v.id == id)
            .count()
            != 1
        {
            return err("掌机的配对请求已过期或来源不明确。请在同一家庭网络重新发起。");
        }
        self.post(
            &auth,
            "/api/pin",
            json!({"pairing_id":id,"pin":pin,"name":label}),
        )
    }
    pub fn unpair(
        &self,
        id: Option<&str>,
        confirmed: bool,
        free: impl Fn() -> Result<()>,
    ) -> Result<()> {
        if !confirmed {
            return err("请先确认需要解除的设备。");
        }
        let auth = self.read(KEY).ok_or(AUTH)?.basic();
        let devices = self.clients(&auth)?;
        if devices.is_empty()
            || id.is_some_and(|id| {
                id.is_empty() || devices.iter().filter(|v| v.uuid == id).count() != 1
            })
        {
            return err("设备列表已改变，请刷新后重试。");
        }
        free()?;
        if let Some(id) = id {
            self.post(&auth, "/api/clients/unpair", json!({"uuid":id}))?
        } else {
            self.post(&auth, "/api/clients/unpair-all", json!({}))?
        }
        if self
            .clients(&auth)?
            .iter()
            .any(|v| id.is_none_or(|id| v.uuid == id))
        {
            return err(REQUEST);
        }
        Ok(())
    }
    pub fn add_defaults(&self, h: &Host) -> Result<()> {
        let auth = self.read(KEY).ok_or(AUTH)?.basic();
        for app in [
            json!({"index":-1,"name":"Desktop","image-path":"desktop.png"}),
            json!({"index":-1,"name":"Steam Big Picture","cmd":"steam://open/bigpicture","prep-cmd":[{"do":"","undo":"steam://close/bigpicture"}],
            "auto-detach":true,"wait-all":true,"image-path":"steam.png"}),
        ] {
            let name = app["name"].as_str().ok_or(REQUEST)?;
            if name == "Steam Big Picture" && !h.steam {
                continue;
            }
            let found = |v: &String| v.eq_ignore_ascii_case(name);
            if self.apps(&auth)?.iter().any(found) {
                continue;
            }
            h.require_free()?;
            self.post(&auth, "/api/apps", app.clone())?;
            if !self.apps(&auth)?.iter().any(found) {
                return err(REQUEST);
            }
        }
        Ok(())
    }
}
