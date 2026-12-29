//! Read-only public MIoT metadata. A product definition describes possible
//! values. It cannot add a new actuator to the native control policy.
use super::directory::label;
use super::{byte, Cloud, Device, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

#[derive(Deserialize)]
struct Index {
    instances: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    model: String,
    version: u32,
    #[serde(rename = "type")]
    urn: String,
}

#[derive(Default)]
pub(super) struct Catalog {
    index: HashMap<String, Vec<(u32, String)>>,
    schemas: HashMap<String, Schema>,
    retry: Option<Instant>,
}

impl Catalog {
    fn load(&mut self, api: &impl Cloud) -> Result<()> {
        if !self.index.is_empty() {
            return Ok(());
        }
        if self.retry.is_some_and(|t| t > Instant::now()) {
            return Err("spec");
        }
        self.retry = Some(Instant::now() + Duration::from_secs(30));
        let index: Index = serde_json::from_slice(&api.spec(None)?).map_err(|_| "spec")?;
        for entry in index.instances {
            if entry.model.len() <= 96
                && entry.urn.len() <= 180
                && part(&entry.urn, "device").is_some()
            {
                self.index
                    .entry(entry.model)
                    .or_default()
                    .push((entry.version, entry.urn));
            }
        }
        if self.index.is_empty() {
            return Err("spec");
        }
        self.retry = None;
        Ok(())
    }
    fn product(&self, d: &Device) -> Option<&str> {
        let entries = self.index.get(&d.product)?;
        let matched = entries
            .iter()
            .filter(|(_, t)| d.spec.as_ref().is_none_or(|s| s == t));
        matched.max_by_key(|(v, _)| v).map(|(_, s)| s.as_str())
    }
    pub(super) fn cached(&self, d: &Device) -> Option<&Schema> {
        self.schemas.get(self.product(d)?)
    }
    pub(super) fn resolve(&mut self, api: &impl Cloud, d: &Device) -> Result<&Schema> {
        self.load(api)?;
        let urn = self.product(d).ok_or("unknownModel")?.to_owned();
        if !self.schemas.contains_key(&urn) {
            let raw: Value = serde_json::from_slice(&api.spec(Some(&urn))?).map_err(|_| "spec")?;
            let schema = Schema::parse(&urn, &raw)?;
            if self.schemas.len() >= 128 {
                self.schemas.clear();
            }
            self.schemas.insert(urn.clone(), schema);
        }
        self.schemas.get(&urn).ok_or("spec")
    }
}

fn part<'a>(urn: &'a str, expected: &str) -> Option<(&'a str, &'a str)> {
    let mut p = urn.strip_prefix("urn:miot-spec-v2:")?.split(':');
    if p.next()? != expected {
        return None;
    }
    let name = p.next()?;
    let code = p.next()?;
    if name.len() > 48
        || name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-".contains(&b))
        || code.len() != 8
        || !code.bytes().all(|b| b.is_ascii_hexdigit())
        || p.next()?.is_empty()
        || p.next()?.is_empty()
    {
        return None;
    }
    Some((name, code))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Field {
    #[serde(skip)]
    pub address: (u8, u8),
    #[serde(skip)]
    pub action: bool,
    #[serde(skip)]
    pub editable: bool,
    #[serde(skip)]
    pub boolean: bool,
    #[serde(skip)]
    integral: bool,
    pub name: String,
    pub service: String,
    pub unit: String,
    pub range: Option<[f64; 3]>,
    pub choices: Vec<(i64, String)>,
}

pub(super) struct Schema {
    pub kind: String,
    pub urn: String,
    pub fields: Vec<Field>,
    pub guarded: bool,
}

fn address(item: &Value) -> Result<u8> {
    byte(&item["iid"]).filter(|id| *id != 0).ok_or("spec")
}

type Term<'a> = (&'a str, &'a str);

// Only these exact triples may produce writable controls. A sub-service
// (e.g. microphone mute, heater or indicator light) never inherits access.
fn writable(device: Term, service: Term, prop: Term) -> bool {
    match (device, service) {
        (("light", "0000A001"), ("light", "00007802")) => matches!(
            prop,
            ("on", "00000006")
                | ("brightness", "0000000D")
                | ("color-temperature", "0000000F")
                | ("color", "0000000E")
                | ("mode", "00000008")
        ),
        (("fan", "0000A005"), ("fan", "00007808"))
        | (("air-purifier", "0000A007"), ("air-purifier", "00007811"))
        | (("humidifier", "0000A00E"), ("humidifier", "00007818")) => {
            matches!(
                prop,
                ("on", "00000006") | ("mode", "00000008") | ("fan-level", "00000016")
            ) || (device.0 == "fan"
                && matches!(
                    prop,
                    ("horizontal-swing", "00000017") | ("vertical-swing", "00000018")
                ))
                || (device.0 == "humidifier" && prop == ("target-humidity", "00000022"))
        }
        (("air-conditioner", "0000A004"), ("air-conditioner", "0000780F")) => matches!(
            prop,
            ("on", "00000006") | ("mode", "00000008") | ("target-temperature", "00000021")
        ),
        (
            ("fan", "0000A005") | ("air-conditioner", "0000A004") | ("air-purifier", "0000A007"),
            ("fan-control", "00007809"),
        ) => matches!(
            prop,
            ("fan-level", "00000016")
                | ("horizontal-swing", "00000017")
                | ("vertical-swing", "00000018")
        ),
        (("speaker", "0000A015"), ("speaker", "0000781C")) => {
            matches!(prop, ("volume", "00000013") | ("mute", "00000040"))
        }
        _ => false,
    }
}

// No opaque strings, network properties, raw manufacturer values or private
// events. Numeric and boolean state works across many device categories.
fn visible(name: &str) -> bool {
    matches!(
        name,
        "on" | "status"
            | "fault"
            | "mode"
            | "brightness"
            | "color-temperature"
            | "color"
            | "fan-level"
            | "speed-level"
            | "horizontal-swing"
            | "vertical-swing"
            | "target-temperature"
            | "temperature"
            | "target-humidity"
            | "relative-humidity"
            | "pm2.5-density"
            | "pm10-density"
            | "co2-density"
            | "tvoc-density"
            | "air-quality"
            | "atmospheric-pressure"
            | "illumination"
            | "battery-level"
            | "charging-state"
            | "filter-life-level"
            | "filter-used-time"
            | "water-level"
            | "power-consumption"
            | "electric-power"
            | "power"
            | "voltage"
            | "electric-current"
            | "current-position"
            | "target-position"
            | "volume"
            | "mute"
            | "playing-state"
            | "physical-controls-locked"
            | "child-lock"
            | "left-time"
            | "remaining-time"
            | "countdown-time"
            | "speed"
            | "heat-level"
            | "eco"
            | "sleep-mode"
            | "heater"
            | "drying-level"
            | "tds-in"
            | "tds-out"
    )
}

fn access(item: &Value, mode: &str) -> bool {
    item["access"]
        .as_array()
        .is_some_and(|v| v.iter().any(|s| s == mode))
}

impl Field {
    fn parse(device: Term, service: Term, address: (u8, u8), item: &Value) -> Option<Self> {
        let prop = part(item["type"].as_str()?, "property")?;
        if !visible(prop.0)
            || !access(item, "read")
            || matches!(
                service.0,
                "microphone" | "camera" | "device-information" | "indicator-light" | "privacy"
            )
        {
            return None;
        }
        let format = item["format"].as_str()?;
        let boolean = format == "bool";
        let integral = matches!(
            format,
            "uint8" | "uint16" | "uint32" | "int8" | "int16" | "int32"
        );
        if !boolean && !integral && format != "float" {
            return None;
        }
        let mut choices = vec![];
        let mut range = None;
        if !item["value-list"].is_null() {
            let list = item["value-list"].as_array()?;
            if boolean || list.is_empty() || list.len() > 80 || !item["value-range"].is_null() {
                return None;
            }
            for opt in list {
                let n = opt["value"].as_i64()?;
                if i32::try_from(n).is_err() || choices.iter().any(|(v, _)| *v == n) {
                    return None;
                }
                choices.push((n, label(&opt["description"])));
            }
        } else if !item["value-range"].is_null() {
            let [low, high, step] =
                serde_json::from_value::<[f64; 3]>(item["value-range"].clone()).ok()?;
            if boolean
                || low > high
                || step <= 0.
                || low < -1e12
                || high > 1e12
                || (integral && [low, high, step].iter().any(|n| n.fract() != 0.))
            {
                return None;
            }
            range = Some([low, high, step]);
        }
        let mut f = Self {
            address,
            boolean,
            integral,
            choices,
            range,
            service: service.0.into(),
            unit: label(&item["unit"]),
            name: prop.0.into(),
            editable: false,
            action: false,
        };
        f.editable = access(item, "write") && writable(device, service, prop) && f.safe_domain();
        Some(f)
    }
    fn safe_domain(&self) -> bool {
        let (lo, hi) = match self.name.as_str() {
            "on" | "mute" | "horizontal-swing" | "vertical-swing" => return self.boolean,
            "mode" => {
                return !self.choices.is_empty()
                    && self
                        .choices
                        .iter()
                        .all(|(v, s)| (0..=255).contains(v) && !s.is_empty())
            }
            "brightness" | "volume" => (0., 100.),
            "color" if self.integral && self.unit == "rgb" => (0., 16777215.),
            "color-temperature" if self.unit == "kelvin" => (1000., 12000.),
            "target-temperature" if self.unit == "celsius" => (10., 35.),
            "target-humidity" if self.unit == "percentage" => (20., 90.),
            "fan-level" => (0., 255.),
            _ => return false,
        };
        match self.range {
            Some([a, b, step]) => a >= lo && b <= hi && a < b && step >= 0.01 && step <= b - a,
            None => {
                !self.choices.is_empty()
                    && self
                        .choices
                        .iter()
                        .all(|(n, _)| (*n as f64) >= lo && (*n as f64) <= hi)
            }
        }
    }
    pub fn accepts(&self, v: &Value) -> bool {
        if self.action {
            return v == true;
        }
        if self.boolean {
            return v.is_boolean();
        }
        let Some(n) = v.as_f64() else {
            return false;
        };
        if self.integral && v.as_i64().is_none() {
            return false;
        }
        if !self.choices.is_empty() {
            return self.choices.iter().any(|(value, _)| n == *value as f64);
        }
        self.range.is_none_or(|[lo, hi, step]| {
            let pos = (n - lo) / step;
            n >= lo && n <= hi && (pos - pos.round()).abs() < 1e-6
        })
    }
}

impl Schema {
    pub(super) fn parse(urn: &str, raw: &Value) -> Result<Self> {
        if raw["type"] != urn {
            return Err("spec");
        }
        let device = part(urn, "device").ok_or("spec")?;
        let mut seen = HashSet::new();
        let mut fields = Vec::new();
        let mut guarded = false;
        for s in raw["services"].as_array().ok_or("spec")? {
            let siid = address(s)?;
            if !seen.insert(siid) {
                return Err("spec");
            }
            let Some(service) = s["type"].as_str().and_then(|u| part(u, "service")) else {
                continue;
            };
            let mut ids = HashSet::new();
            for p in s["properties"].as_array().into_iter().flatten() {
                let piid = address(p)?;
                if !ids.insert(piid) {
                    return Err("spec");
                }
                let field = Field::parse(device, service, (siid, piid), p);
                let safety = p["type"]
                    .as_str()
                    .and_then(|u| part(u, "property"))
                    .is_some_and(|(n, _)| {
                        matches!(
                            n,
                            "physical-controls-locked" | "child-lock" | "fault" | "heater"
                        )
                    });
                if let Some(f) = field {
                    fields.push(f);
                } else if safety {
                    guarded = true;
                }
            }
            // These are the only parameterless actions reviewed for generic use.
            if device == ("speaker", "0000A015") && service == ("play-control", "0000781D") {
                ids.clear();
                for a in s["actions"].as_array().into_iter().flatten() {
                    let aiid = address(a)?;
                    if !ids.insert(aiid) {
                        return Err("spec");
                    }
                    let Some(action) = a["type"].as_str().and_then(|u| part(u, "action")) else {
                        continue;
                    };
                    if matches!(action, ("play", "0000280B") | ("pause", "0000280C"))
                        && a["in"].as_array().is_some_and(|args| args.is_empty())
                    {
                        fields.push(Field {
                            address: (siid, aiid),
                            action: true,
                            editable: true,
                            name: action.0.into(),
                            service: service.0.into(),
                            unit: String::new(),
                            choices: vec![],
                            range: None,
                            integral: false,
                            boolean: false,
                        });
                    }
                }
            }
        }
        // Never enable a write if a protection property may have been truncated.
        if fields.len() > 60 {
            fields.truncate(60);
            guarded = true;
        }
        Ok(Self {
            kind: device.0.into(),
            urn: urn.into(),
            fields,
            guarded,
        })
    }
}
