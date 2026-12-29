//! MIoT directory and dedicated device controls. All device IDs and action inputs originate
//! in the authenticated cloud response, never in a WebView command.
use super::cloud::{Cloud, Method};
use super::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

mod directory;
mod generic;
#[cfg(test)]
mod generic_tests;
mod spec;
mod washer;
use directory::enumerate;
pub(super) use generic::{Adjustment, Inventory};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Model {
    #[serde(rename = "midjd8.washer.43")]
    Washer,
    #[serde(rename = "xiaomi.kettle.mek01")]
    Mek01,
    #[serde(rename = "xiaomi.kettle.mek101")]
    Mek101,
    Generic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Operation {
    PowerOn,
    PowerOff,
    Pause,
    StopWash,
    StartWash,
    StartHeat,
    StopHeat,
    WarmOn,
    WarmOff,
    WarmTemp,
    WaterMode,
    WashSettings,
    TargetTemp,
    CoolOn,
    CoolOff,
    ChlorineOn,
    ChlorineOff,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Control {
    key: String,
    revision: String,
    op: Operation,
    value: Option<u16>,
    changes: Option<Map<String, Value>>,
}

impl Control {
    // Only accept controls that the last successful read actually offered.
    // Consume that view before doing I/O, even if the write has no clear reply.
    pub(super) fn take_offer(&self, devices: &mut Vec<Value>) -> Result<()> {
        let op = serde_json::to_value(self.op).map_err(|_| "unsupported")?;
        let index = devices
            .iter()
            .position(|view| {
                view["key"] == self.key
                    && view["revision"] == self.revision
                    && view["ops"].as_array().is_some_and(|ops| ops.contains(&op))
            })
            .ok_or("changed")?;
        devices.remove(index);
        Ok(())
    }
}

struct Device {
    key: String,
    did: String,
    name: String,
    model: Model,
    product: String,
    online: Option<bool>,
    room: String,
    home: String,
    shared: bool,
    readonly: bool,
    spec: Option<String>,
}

type Props = HashMap<(u8, u8), Value>;

fn properties(api: &impl Cloud, d: &Device) -> Result<Props> {
    let mut props = Props::new();
    if d.online == Some(false) {
        return Ok(props);
    }
    // Shared accounts may have access to only a subset of these properties.
    // Each batch stays within the cloud's 15-property limit.
    let keys: &[(u8, u8)] = match d.model {
        Model::Generic => return Err("unsupported"),
        Model::Washer => &[
            (2, 1),
            (2, 2),
            (2, 3),
            (2, 4),
            (2, 5),
            (2, 6),
            (2, 7),
            (2, 9),
            (2, 10),
            (2, 11),
            (2, 26),
            (2, 27),
            (3, 1),
            (5, 1),
            (6, 1),
        ],
        Model::Mek01 => &[
            (2, 1),
            (2, 3),
            (2, 4),
            (2, 5),
            (2, 6),
            (2, 7),
            (2, 8),
            (2, 10),
            (2, 12),
            (2, 13),
            (2, 14),
            (2, 17),
            (4, 2),
        ],
        Model::Mek101 => &[
            (2, 1),
            (2, 3),
            (2, 4),
            (2, 5),
            (2, 6),
            (2, 7),
            (2, 8),
            (2, 10),
            (2, 12),
            (2, 17),
            (2, 19),
            (2, 20),
            (4, 4),
        ],
    };
    if d.model == Model::Washer {
        for extra in washer::EXTRAS {
            match read_group(api, d, extra, &mut props) {
                Ok(()) | Err("denied" | "protocol") => (),
                Err(e) => return Err(e),
            }
        }
    }
    // The final request contains the safety interlocks and status.
    read_group(api, d, keys, &mut props)?;
    Ok(props)
}

fn read_group(api: &impl Cloud, d: &Device, keys: &[(u8, u8)], props: &mut Props) -> Result<()> {
    let params: Vec<_> = keys
        .iter()
        .map(|(s, p)| json!({"did":d.did,"siid":s,"piid":p}))
        .collect();
    let items = api.call(Method::Read, json!({"params":params}))?;
    let mut batch = Props::new();
    for item in items.as_array().ok_or("protocol")? {
        if !matches_device(item, &d.did) {
            continue;
        }
        let Some(s) = byte(&item["siid"]) else {
            continue;
        };
        let Some(p) = byte(&item["piid"]) else {
            continue;
        };
        if !keys.contains(&(s, p)) {
            continue;
        }
        // A duplicate response is ambiguous even if just one row claims
        // success. Discard the whole batch before exposing any settings.
        let value = if item["code"] == 0 {
            item["value"].clone()
        } else {
            Value::Null
        };
        if batch.insert((s, p), value).is_some() {
            return Err("protocol");
        }
    }
    props.extend(batch.into_iter().filter(|(_, value)| !value.is_null()));
    Ok(())
}

fn matches_device(item: &Value, did: &str) -> bool {
    item["did"].as_str() == Some(did) || item["did"].as_u64().is_some_and(|v| v.to_string() == did)
}
fn byte(v: &Value) -> Option<u8> {
    u8::try_from(v.as_u64()?).ok()
}

struct Reading<'a> {
    dev: &'a Device,
    props: Props,
}

impl Reading<'_> {
    fn val(&self, id: u8) -> &Value {
        self.props.get(&(2, id)).unwrap_or(&Value::Null)
    }
    fn num(&self, id: u8) -> Option<u8> {
        byte(self.val(id))
    }
    fn boolean(&self, id: u8) -> Option<bool> {
        self.val(id).as_bool()
    }
    fn wash(&self) -> bool {
        self.dev.model == Model::Washer
    }
    fn status(&self) -> Option<u8> {
        self.num(if self.wash() { 2 } else { 1 })
    }
    fn locked(&self) -> Option<bool> {
        self.props.get(&(3, 1))?.as_bool()
    }
    fn low(&self, s: u8) -> Option<bool> {
        match byte(self.props.get(&(s, 1))?)? {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }
    fn temp(&self, id: u8, min: f64, max: f64) -> Option<f64> {
        self.val(id).as_f64().filter(|v| (min..=max).contains(v))
    }

    // Heating uses the exact settings read from the appliance. The two 5 L
    // variants have different argument lists and cannot use each other's defaults.
    fn heat_args(&self) -> Option<Value> {
        let mode_id = self.val(17).as_str()?.trim();
        if mode_id.is_empty() || mode_id.len() > 128 || !matches!(self.num(3), Some(1..=3)) {
            return None;
        }
        self.boolean(7)?;
        self.boolean(10)?;
        self.boolean(12)?;
        let order: &[u8] = match self.dev.model {
            Model::Mek01 => {
                self.temp(5, 1., 100.)?;
                self.temp(8, 40., 95.)?;
                self.temp(13, 40., 90.)?;
                self.temp(14, 40., 90.)?;
                &[17, 5, 7, 8, 10, 12, 13, 14]
            }
            Model::Mek101 => {
                self.temp(8, 40., 90.)?;
                self.temp(20, 0., 100.)?;
                self.boolean(19)?;
                &[17, 20, 7, 8, 10, 12, 19]
            }
            Model::Washer | Model::Generic => return None,
        };
        Some(Value::Array(
            order.iter().map(|&p| self.val(p).clone()).collect(),
        ))
    }

    fn operations(&self) -> Vec<Operation> {
        use Operation::*;
        let mut ops = vec![];
        let Some(status) = self.status() else {
            return ops;
        };
        if self.dev.readonly || self.dev.online != Some(true) {
            return ops;
        }
        if self.wash() {
            if matches!(status, 2..=4) {
                ops.push(StopWash);
            }
            if status == 3 {
                ops.push(Pause);
            }
            if self.num(4) != Some(0)
                || self.locked() != Some(false)
                || self.boolean(27) != Some(false)
            {
                return ops;
            }
            match (status, self.boolean(1)) {
                (0, Some(false)) => ops.push(PowerOn),
                (1 | 5, Some(true)) => {
                    ops.push(PowerOff);
                    if !washer::settings(&self.props).is_empty() {
                        ops.push(WashSettings);
                    }
                }
                _ => (),
            }
            if matches!(status, 1 | 2)
                && self.boolean(1) == Some(true)
                && self
                    .num(3)
                    .is_some_and(|mode| washer::MODES.contains(&u16::from(mode)))
                && matches!(self.num(9), Some(2 | 3))
                && self.boolean(26).is_some()
                && matches!(self.num(5), Some(0 | 40 | 60 | 95))
                && matches!(self.num(6), Some(0..=5))
                && matches!(
                    self.val(7).as_u64(),
                    Some(0 | 400 | 600 | 800 | 1000 | 1200)
                )
            {
                ops.push(StartWash);
            }
        } else {
            if matches!(status, 2..=6 | 8) {
                ops.push(StopHeat);
            }
            if self.num(4) != Some(0) || !matches!(status, 1 | 3 | 6 | 7) {
                return ops;
            }
            if matches!(self.num(3), Some(1 | 2)) {
                if self.temp(8, 40., 95.).is_some() {
                    ops.push(WarmTemp);
                }
                if let Some(on) = self.boolean(7) {
                    ops.push(if on { WarmOff } else { WarmOn });
                }
            }
            if matches!(status, 1 | 7) && matches!(self.num(3), Some(1..=3)) {
                ops.push(WaterMode);
                if self.temp(5, 1., 100.).is_some() {
                    ops.push(TargetTemp);
                }
                if let Some(on) = self.boolean(12) {
                    ops.push(if on { CoolOff } else { CoolOn });
                }
                if self.num(3) == Some(1) {
                    if let Some(on) = self.boolean(10) {
                        ops.push(if on { ChlorineOff } else { ChlorineOn });
                    }
                }
            }
            if self.heat_args().is_some() {
                ops.push(StartHeat);
            }
        }
        ops
    }

    // Bind the UI confirmation to the device and its actionable settings. Water
    // temperature and minutes left may change without invalidating the selection.
    fn revision(&self) -> String {
        let state = if self.wash() {
            json!([
                self.status(),
                self.val(1),
                self.val(3),
                self.val(4),
                self.val(5),
                self.val(6),
                self.val(7),
                self.val(9),
                self.val(26),
                self.val(27),
                self.locked(),
                washer::settings(&self.props),
                self.props.get(&(6, 4))
            ])
        } else {
            json!([
                self.status(),
                self.val(3),
                self.val(4),
                self.val(5),
                self.val(7),
                self.val(8),
                self.val(10),
                self.val(12),
                self.heat_args()
            ])
        };
        format!(
            "{:x}",
            Sha256::digest(json!([self.dev.key, self.dev.model, self.dev.name, state]).to_string())
        )
    }

    fn view(&self, issue: Option<&str>) -> Value {
        let d = self.dev;
        let mut v = json!({"key":d.key,"name":d.name,"model":d.model,"online":d.online,"issue":issue,
            "status":self.status(),"mode":self.num(3),"fault":self.num(4),"revision":self.revision(),"ops":self.operations()});
        if self.wash() {
            v["washer"] = json!({"stage":self.num(11),
                "settings":washer::settings(&self.props), "cycles": self.val(13).as_u64().filter(|n| *n<=65535),
                "filterDirty":self.boolean(25), "remoteProtection":self.boolean(26),
                "reservation":self.num(16), "reservationTime":self.val(17).as_u64().filter(|n| *n<=2880),
                "shakeReminder":self.boolean(28), "disinfectant":self.props.get(&(6,4)).and_then(Value::as_bool),"minutes":self.val(10).as_u64().filter(|n| *n <= 1440),
                "door":self.num(9),"locked":self.locked(),"protected":self.boolean(27),
                "detergentLow":self.low(5),"softenerLow":self.low(6),"temperature":self.num(5),"rpm":self.val(7).as_u64(),"rinses":self.num(6)});
        } else {
            // The two revisions report the dispensing lock on different properties.
            // Read only. No output or unlock command is exposed.
            let lock = if d.model == Model::Mek01 { 2 } else { 4 };
            // MEK101 start-cook takes an outlet temperature and a boil flag
            // instead of the ordinary target temperature.
            let (outlet, boil) = if d.model == Model::Mek101 {
                (self.temp(20, 0., 100.), self.boolean(19))
            } else {
                (None, None)
            };
            v["kettle"] = json!({"outlet":outlet,"boil":boil,"childLock":self.props.get(&(4, lock)).and_then(Value::as_bool),"temperature":self.temp(6,0.,100.),"target":self.temp(5,1.,100.),
                "warm":self.boolean(7),"warmTemp":self.temp(8,40.,95.),"cooling":self.boolean(12),"dechlorination":self.boolean(10)});
        }
        v
    }

    fn command(&self, c: &Control) -> Result<(Method, Value)> {
        use Operation::*;
        if !self.operations().contains(&c.op) || self.revision() != c.revision {
            return Err("changed");
        }
        let did = &self.dev.did;
        if let Some(changes) = c.changes.as_ref() {
            if c.op != WashSettings || c.value.is_some() {
                return Err("unsupported");
            }
            return Ok((Method::Set, washer::patch(did, &self.props, changes)?));
        }
        let action = |id: u8, args: Value| {
            (
                Method::Action,
                json!({"params":{"did":did,"siid":2,"aiid":id,"in":args}}),
            )
        };
        let set = |id: u8, val: Value| {
            (
                Method::Set,
                json!({"params":[{"did":did,"siid":2,"piid":id,"value":val}]}),
            )
        };
        Ok(match (c.op, c.value) {
            (StopWash, None) => action(1, json!([])),
            (Pause, None) => action(3, json!([])),
            (StartWash, None) => action(2, json!([])),
            (StartHeat, None) => action(1, self.heat_args().ok_or("changed")?),
            (StopHeat, None) => action(2, json!([])),
            (PowerOn | PowerOff, None) => set(1, json!(c.op == PowerOn)),
            (WarmOn | WarmOff, None) => set(7, json!(c.op == WarmOn)),
            (WarmTemp, Some(t @ 40..=90)) => set(8, json!(t)),
            (TargetTemp, Some(t @ 40..=100)) => set(5, json!(t)),
            (CoolOn | CoolOff, None) => set(12, json!(c.op == CoolOn)),
            (ChlorineOn | ChlorineOff, None) => set(10, json!(c.op == ChlorineOn)),
            (WaterMode, Some(m @ 1..=3)) => set(3, json!(m)),
            _ => return Err("unsupported"),
        })
    }
}

fn dedicated(api: &impl Cloud, dev: &Device) -> Result<Value> {
    let (props, issue) = match properties(api, dev) {
        Ok(v) => (v, None),
        Err("session") => return Err("session"),
        Err(e) => (Props::new(), Some(e)),
    };
    Ok(Reading { dev, props }.view(issue))
}

#[cfg(test)]
pub(super) fn snapshot(api: &impl Cloud, salt: &[u8]) -> Result<Vec<Value>> {
    Inventory::default()
        .snapshot(api, salt, None)
        .map(|(v, _)| v)
}

pub(super) fn control(api: &impl Cloud, salt: &[u8], c: Control) -> Result<Value> {
    let dev = enumerate(api, salt, Some(&c.key))?
        .items
        .into_iter()
        .find(|d| d.key == c.key && d.model != Model::Generic)
        .ok_or("changed")?;
    let props = properties(api, &dev)?;
    let (method, body) = Reading { dev: &dev, props }.command(&c)?;
    let settings = (c.op == Operation::WashSettings).then(|| body.clone());
    let result = api.call(method, body).map_err(|e| match e {
        "network" | "timeout" | "protocol" => "uncertain",
        _ => e,
    })?;
    if let Some(request) = settings {
        return washer::check_ack(&dev.did, &request, &result);
    }
    let ack = if method == Method::Set {
        &result[0]
    } else {
        &result
    };
    if !ack["did"].is_null() && !matches_device(ack, &dev.did) {
        return Err("uncertain");
    }
    match ack["code"].as_i64() {
        Some(0 | 1) => Ok(json!(true)),
        Some(_) => Err("denied"),
        None => Err("uncertain"),
    }
}
