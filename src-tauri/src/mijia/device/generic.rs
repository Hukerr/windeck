//! Bind every UI selection to one verified model, schema and fresh read.
//! A field number is just an index in this schema, never a service or property ID.
use super::spec::{Catalog, Field, Schema};
use super::{
    dedicated, enumerate, matches_device, read_group, washer, Cloud, Device, Method, Model, Props,
    Result,
};
use crate::mijia::cloud::Session;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

#[derive(Default)]
pub(in crate::mijia) struct Inventory {
    items: Vec<Device>,
    catalog: Catalog,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Adjustment {
    key: String,
    revision: String,
    field: usize,
    value: Value,
}

fn base(d: &Device) -> Value {
    json!({"key":d.key,"model":d.product,"name":d.name,"online":d.online,
        "ops":[],"revision":"","issue":null,"status":null,"mode":null,"fault":null,
        "generic":{"type":null,"fields":[],"loaded":false}})
}

fn decorate(d: &Device, view: &mut Value, session: Option<&Session>) {
    view["room"] = json!(d.room);
    view["home"] = json!(d.home);
    view["shared"] = json!(d.shared);
    view["readonly"] = json!(d.readonly);
    view["favorite"] = json!(session.is_some_and(|s| s.favorites.contains(&s.favorite_id(&d.did))));
}

impl Inventory {
    pub(in crate::mijia) fn favorite_key(&self, key: &str, session: &Session) -> Result<String> {
        let d = self.items.iter().find(|d| d.key == key).ok_or("changed")?;
        Ok(session.favorite_id(&d.did))
    }

    pub(in crate::mijia) fn snapshot(
        &mut self,
        api: &impl Cloud,
        salt: &[u8],
        session: Option<&Session>,
    ) -> Result<(Vec<Value>, bool)> {
        let dir = enumerate(api, salt, None)?;
        self.items = dir.items;
        // Keep the dashboard favorites inside the refresh budget even when
        // there are many other appliances of the same product type.
        if let Some(login) = session.filter(|s| !s.favorites.is_empty()) {
            self.items
                .sort_by_cached_key(|d| !login.favorites.contains(&login.favorite_id(&d.did)));
        }
        let mut views = Vec::new();
        // Avoid a burst of one public request per device at login. New product
        // types resolve when opened. Sample recently resolved types on refresh.
        let mut budget = 6usize;
        for d in &self.items {
            let mut view = if d.model != Model::Generic {
                dedicated(api, d)?
            } else if d.online != Some(false) && budget > 0 {
                if let Some(schema) = self.catalog.cached(d) {
                    budget -= 1;
                    as_view(d, read(api, d, schema))?
                } else {
                    base(d)
                }
            } else {
                base(d)
            };
            decorate(d, &mut view, session);
            views.push(view);
        }
        Ok((views, dir.partial))
    }

    pub(in crate::mijia) fn inspect(
        &mut self,
        api: &impl Cloud,
        key: &str,
        session: &Session,
    ) -> Result<Value> {
        let d = self
            .items
            .iter()
            .find(|d| d.key == key && d.model == Model::Generic)
            .ok_or("changed")?;
        let mut view = if d.online == Some(false) {
            base(d)
        } else {
            let result = self.catalog.resolve(api, d).and_then(|s| read(api, d, s));
            as_view(d, result)?
        };
        decorate(d, &mut view, Some(session));
        Ok(view)
    }

    pub(in crate::mijia) fn adjust(
        &self,
        api: &impl Cloud,
        salt: &[u8],
        views: &mut Vec<Value>,
        c: Adjustment,
    ) -> Result<Value> {
        let index = views
            .iter()
            .position(|v| {
                v["key"] == c.key
                    && v["revision"] == c.revision
                    && !c.revision.is_empty()
                    && v["generic"]["fields"].as_array().is_some_and(|fs| {
                        fs.iter()
                            .any(|f| f["id"] == c.field && f["writable"] == true)
                    })
            })
            .ok_or("changed")?;
        let prior = views.remove(index);
        let dir = enumerate(api, salt, Some(&c.key))?;
        let d = dir
            .items
            .iter()
            .find(|d| {
                d.key == c.key
                    && d.online == Some(true)
                    && !d.readonly
                    && d.model == Model::Generic
                    && prior["model"] == d.product
            })
            .ok_or("changed")?;
        let schema = self.catalog.cached(d).ok_or("changed")?;
        let field = schema.fields.get(c.field).ok_or("changed")?;
        if !field.editable || !field.accepts(&c.value) {
            return Err("range");
        }
        let fresh = read(api, d, schema)?;
        if fresh["revision"] != c.revision {
            return Err("changed");
        }
        let row = fresh["generic"]["fields"]
            .as_array()
            .and_then(|fs| {
                fs.iter()
                    .find(|f| f["id"] == c.field && f["writable"] == true)
            })
            .ok_or("changed")?;
        if row["value"] == c.value {
            return Err("changed");
        }
        if field.name == "mode" && !allowed_mode(&schema.kind, field, &c.value) {
            return Err("unsupported");
        }
        let (s, p) = field.address;
        let (method, request) = if field.action {
            (
                Method::Action,
                json!({"params":{"did":d.did,"siid":s,"aiid":p,"in":[]}}),
            )
        } else {
            (
                Method::Set,
                json!({"params":[{"did":d.did,"siid":s,"piid":p,"value":c.value}]}),
            )
        };
        let reply = api.call(method, request.clone()).map_err(|e| match e {
            "timeout" | "protocol" | "network" => "uncertain",
            _ => e,
        })?;
        if !field.action {
            return washer::check_ack(&d.did, &request, &reply);
        }
        if !matches_device(&reply, &d.did) || reply["siid"] != s || reply["aiid"] != p {
            return Err("uncertain");
        }
        match reply["code"].as_i64() {
            Some(0 | 1) => Ok(json!(true)),
            Some(_) => Err("denied"),
            None => Err("uncertain"),
        }
    }
}

fn as_view(d: &Device, result: Result<Value>) -> Result<Value> {
    match result {
        Ok(view) => Ok(view),
        Err("session") => Err("session"),
        Err(code) => {
            let mut view = base(d);
            view["generic"]["loaded"] = json!(true);
            view["issue"] = json!(code);
            Ok(view)
        }
    }
}

// The same numeric mode can have different meanings on different models.
// Unknown presets and modes that activate heat or other functions stay read-only.
fn allowed_mode(kind: &str, f: &Field, v: &Value) -> bool {
    f.choices.iter().any(|(n, label)| {
        if v != *n {
            return false;
        }
        let mode = label.trim().to_ascii_lowercase();
        match kind {
            "air-conditioner" => matches!(
                mode.as_str(),
                "cool"
                    | "cooling"
                    | "dry"
                    | "dehumidify"
                    | "fan"
                    | "fan only"
                    | "制冷"
                    | "除湿"
                    | "送风"
            ),
            "light" => matches!(
                mode.as_str(),
                "reading"
                    | "computer"
                    | "night reading"
                    | "anti-blue"
                    | "effective work"
                    | "normal"
                    | "night light"
                    | "daylight"
                    | "阅读"
                    | "电脑"
                    | "夜读"
                    | "防蓝光"
                    | "日光"
                    | "夜灯"
            ),
            "fan" => matches!(
                mode.as_str(),
                "straight wind"
                    | "natural wind"
                    | "normal"
                    | "natural"
                    | "sleep"
                    | "直吹风"
                    | "自然风"
                    | "睡眠"
            ),
            "humidifier" | "air-purifier" => matches!(
                mode.as_str(),
                "auto"
                    | "sleep"
                    | "favorite"
                    | "silent"
                    | "low"
                    | "medium"
                    | "high"
                    | "normal"
                    | "consthumidity"
                    | "自动"
                    | "睡眠"
                    | "最爱"
                    | "静音"
                    | "恒湿"
            ),
            _ => false,
        }
    })
}

fn read(api: &impl Cloud, d: &Device, schema: &Schema) -> Result<Value> {
    let mut view = base(d);
    let mut props = Props::new();
    let keys: Vec<_> = schema
        .fields
        .iter()
        .filter(|f| !f.action)
        .map(|f| f.address)
        .collect();
    for chunk in keys.chunks(15) {
        read_group(api, d, chunk, &mut props)?;
    }
    let mut guarded = schema.guarded || d.readonly || d.online != Some(true);
    let mut cooling = None;
    let mut fault = None;
    for f in &schema.fields {
        let v = props.get(&f.address).unwrap_or(&Value::Null);
        match f.name.as_str() {
            "physical-controls-locked" | "child-lock" => guarded |= v != false,
            "fault" => {
                guarded |= v != 0;
                if fault.is_none() || v != 0 {
                    fault = v.as_u64();
                }
            }
            "mode" if f.service == "air-conditioner" => {
                cooling = Some(cooling.unwrap_or(true) && allowed_mode(&schema.kind, f, v));
            }
            "heater" => guarded |= v != false,
            _ => (),
        }
    }
    let mut fields = Vec::new();
    let mut state = Vec::new();
    for (id, f) in schema.fields.iter().enumerate() {
        let v = if f.action {
            let Some(play) = schema
                .fields
                .iter()
                .find(|a| a.name == "playing-state" && a.address.0 == f.address.0)
            else {
                continue;
            };
            let Some(value) = props.get(&play.address) else {
                continue;
            };
            if !play.choices.iter().any(|(n, label)| {
                value == *n
                    && matches!(
                        (f.name.as_str(), label.to_ascii_lowercase().as_str()),
                        ("play", "pause" | "paused" | "stop" | "stopped") | ("pause", "playing")
                    )
            }) {
                continue;
            }
            &Value::Null
        } else {
            let Some(value) = props.get(&f.address) else {
                continue;
            };
            if !value.is_number() && !value.is_boolean() {
                continue;
            }
            value
        };
        let mut writable = f.editable && !guarded && (f.action || f.accepts(v));
        if schema.kind == "air-conditioner"
            && cooling != Some(true)
            && !(f.name == "on" && v == true)
        {
            writable = false;
        }
        let mut row = serde_json::to_value(f).map_err(|_| "spec")?;
        if f.name == "mode" && writable {
            if let Some(choices) = row["choices"].as_array_mut() {
                if allowed_mode(&schema.kind, f, v) {
                    choices.retain(|opt| allowed_mode(&schema.kind, f, &opt[0]));
                    writable = choices.len() > 1;
                } else {
                    writable = false;
                }
            }
        }
        row["id"] = json!(id);
        row["value"] = v.clone();
        row["writable"] = json!(writable);
        row["action"] = json!(f.action);
        if f.editable
            || matches!(
                f.name.as_str(),
                "mode"
                    | "status"
                    | "playing-state"
                    | "fault"
                    | "physical-controls-locked"
                    | "child-lock"
                    | "heater"
            )
        {
            state.push(json!([id, v, writable]));
        }
        fields.push(row);
    }
    view["revision"] = json!(format!(
        "{:x}",
        Sha256::digest(json!([d.key, d.name, d.product, schema.urn, guarded, state]).to_string())
    ));
    view["fault"] = json!(fault);
    view["generic"] = json!({"type":schema.kind,"fields":fields,"loaded":true,"guarded":guarded});
    if !keys.is_empty() && props.is_empty() {
        view["issue"] = json!("unreadable");
    }
    Ok(view)
}
