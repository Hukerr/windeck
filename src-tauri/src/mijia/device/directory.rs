//! Resolve account-owned, individually shared and shared-home entries into
//! opaque keys. None of the query selectors comes from the UI.
use super::{Cloud, Device, Method, Model, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct Directory {
    pub items: Vec<Device>,
    pub partial: bool,
    rooms: HashMap<String, (String, String, bool)>,
}

fn id(v: &Value) -> Option<String> {
    match v {
        Value::String(s)
            if !s.is_empty() && s.len() <= 96 && s.bytes().all(|b| b.is_ascii_graphic()) =>
        {
            Some(s.clone())
        }
        Value::Number(n) if n.is_u64() => Some(n.to_string()),
        _ => None,
    }
}

fn number(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|id| *id > 0)
}

pub(super) fn label(v: &Value) -> String {
    v.as_str()
        .unwrap_or_default()
        .trim()
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(64)
        .collect()
}

fn flag(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        v if v == 1 || v == "1" => Some(true),
        v if v == 0 || v == "0" => Some(false),
        _ => None,
    }
}

impl Directory {
    fn collect(&mut self, rows: &[Value], salt: &[u8], home: &str, shared: bool) {
        for row in rows {
            let Some(did) = id(&row["did"]) else { continue };
            let model = row["model"]
                .as_str()
                .filter(|s| {
                    s.len() <= 96
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                })
                .unwrap_or("");
            let online = flag(&row["isOnline"]).or_else(|| flag(&row["is_online"]));
            let room = label(&row["room_name"]);
            let shared = shared
                || row["owner"].is_object()
                || flag(&row["isShared"]) == Some(true)
                || flag(&row["is_shared"]) == Some(true);
            let readonly = flag(&row["read_only"]) == Some(true)
                || flag(&row["isReadOnly"]) == Some(true)
                || flag(&row["canControl"]) == Some(false)
                || flag(&row["can_control"]) == Some(false);
            let spec = row["spec_type"]
                .as_str()
                .or_else(|| row["specType"].as_str())
                .filter(|t| !t.is_empty() && t.len() <= 180)
                .map(str::to_owned);
            if let Some(d) = self.items.iter_mut().find(|d| d.did == did) {
                if d.room.is_empty() {
                    d.room = room;
                }
                if d.home.is_empty() {
                    d.home = home.to_owned();
                }
                // A duplicate listing cannot override a negative connection or permission flag.
                d.online = match (d.online, online) {
                    (Some(false), _) | (_, Some(false)) => Some(false),
                    (known, alternate) => known.or(alternate),
                };
                d.shared |= shared;
                d.readonly |= readonly
                    || (!model.is_empty() && model != d.product)
                    || (d.spec.is_some() && spec.is_some() && d.spec != spec);
                if d.spec.is_none() {
                    d.spec = spec;
                }
                continue;
            }
            if self.items.len() >= 512 {
                self.partial = true;
                break;
            }
            let key = format!(
                "{:x}",
                Sha256::new()
                    .chain_update(salt)
                    .chain_update(did.as_bytes())
                    .finalize()
            );
            self.items.push(Device {
                key,
                did,
                model: serde_json::from_value(row["model"].clone()).unwrap_or(Model::Generic),
                name: label(&row["name"]),
                product: model.to_owned(),
                online,
                room,
                home: if home.is_empty() {
                    label(&row["home_name"])
                } else {
                    home.to_owned()
                },
                shared,
                readonly,
                spec,
            });
        }
    }

    fn homes(&mut self, api: &impl Cloud, salt: &[u8]) -> Result<()> {
        match api.call(
            Method::SharedDevices,
            json!({
                "limit":200, "dids":[], "get_split_device":false, "get_third_device":false
            }),
        ) {
            Ok(page) => {
                if let Some(rows) = page["list"].as_array() {
                    self.collect(rows, salt, "", false);
                }
                self.partial |= flag(&page["has_more"]) == Some(true);
            }
            Err("denied") => (),
            Err(e) => return Err(e),
        }
        let data = api.call(Method::Homes, json!({
            "fg":true, "fetch_share":true, "fetch_share_dev":true, "limit":300, "app_ver":7, "plat_form":0
        }))?;
        if !data["share_home_list"].is_array() && !data["homelist"].is_array() {
            return Err("protocol");
        }
        let mut seen = HashSet::new();
        for group in ["share_home_list", "homelist"] {
            let shared = group == "share_home_list";
            for home in data[group].as_array().into_iter().flatten() {
                let name = label(&home["name"]);
                for room in home["roomlist"]
                    .as_array()
                    .or_else(|| home["rooms"].as_array())
                    .into_iter()
                    .flatten()
                {
                    let title = label(&room["name"]);
                    for did in room["dids"].as_array().into_iter().flatten().filter_map(id) {
                        self.rooms
                            .entry(did)
                            .or_insert_with(|| (name.clone(), title.clone(), shared));
                    }
                }
                let (Some(hid), Some(owner)) = (number(&home["id"]), number(&home["uid"])) else {
                    continue;
                };
                if !seen.insert((hid, owner)) {
                    continue;
                }
                if seen.len() > 8 {
                    self.partial = true;
                    continue;
                }
                let page = match api.call(Method::HomeDevices, json!({
                    "home_owner":owner, "home_id":hid, "limit":300, "get_split_device":false, "support_smart_home":true
                })) {
                    Err("denied") => { self.partial = true; continue; },
                    result => result?,
                };
                self.partial |= flag(&page["has_more"]) == Some(true);
                if let Some(rows) = page["device_info"]
                    .as_array()
                    .or_else(|| page["list"].as_array())
                {
                    self.collect(rows, salt, &name, shared);
                }
            }
        }
        Ok(())
    }
}

pub(super) fn enumerate(api: &impl Cloud, salt: &[u8], wanted: Option<&str>) -> Result<Directory> {
    let data = api.call(
        Method::List,
        json!({
            "getVirtualModel": false, "getHuamiDevices": 0, "get_split_device": false,
            "support_smart_home": true, "fetch_share": true, "fetch_share_dev": true
        }),
    )?;
    let mut dir = Directory::default();
    dir.collect(data["list"].as_array().ok_or("protocol")?, salt, "", false);
    // Re-check all sources before writes too. Another listing of the same
    // device may carry a read-only restriction absent from the first result.
    match dir.homes(api, salt) {
        Err("session") => return Err("session"),
        Err(e) if dir.items.is_empty() || wanted.is_some() => return Err(e),
        Err(_) => dir.partial = true,
        Ok(()) => (),
    }
    for device in &mut dir.items {
        if let Some((home, room, shared)) = dir.rooms.remove(&device.did) {
            device.home = home;
            device.room = room;
            device.shared |= shared;
        }
    }
    Ok(dir)
}
