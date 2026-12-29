//! MIoT WF43M, service 2 mode list (not the much broader data-logging list).
//! Property addresses never come from IPC. A session may see only a subset.
use super::{matches_device, Props, Result};
use serde_json::{json, Map, Value};

pub(super) const MODES: &[u16] = &[
    1, 3, 4, 5, 6, 7, 10, 11, 12, 13, 15, 16, 18, 19, 20, 21, 22, 24, 25, 27, 28, 29, 55, 57, 59,
    62,
];

// Read extensions separately so an older firmware or a limited share cannot
// make the basic door, protection, fault and program readings disappear.
pub(super) const EXTRAS: &[&[(u8, u8)]] = &[
    &[
        (2, 12),
        (2, 13),
        (2, 16),
        (2, 17),
        (2, 18),
        (2, 19),
        (2, 21),
        (2, 23),
        (2, 24),
        (2, 25),
        (2, 28),
        (2, 29),
        (2, 30),
        (4, 1),
    ],
    &[(5, 2), (5, 3), (6, 2), (6, 3), (6, 4)],
];

enum Domain {
    Switch,
    Choices(&'static [u16]),
    UpTo(u16),
}

impl Domain {
    fn accepts(&self, value: &Value) -> bool {
        match self {
            Self::Switch => value.is_boolean(),
            Self::Choices(values) => value
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .is_some_and(|n| values.contains(&n)),
            Self::UpTo(max) => value.as_u64().is_some_and(|n| n <= u64::from(*max)),
        }
    }
}

use Domain::{Choices, Switch, UpTo};
const SETTINGS: &[(&str, (u8, u8), Domain)] = &[
    ("washMode", (2, 3), Choices(MODES)),
    ("washTemp", (2, 5), Choices(&[0, 40, 60, 95])),
    ("rinses", (2, 6), UpTo(5)),
    ("spin", (2, 7), Choices(&[0, 400, 600, 800, 1000, 1200])),
    ("soakTime", (2, 12), Choices(&[0, 10, 20, 30])),
    ("washTime", (2, 21), UpTo(120)),
    ("steam", (2, 18), Switch),
    ("highWater", (2, 19), Switch),
    ("sleep", (2, 23), Switch),
    ("shakeTime", (2, 24), UpTo(720)),
    ("beads", (2, 29), Switch),
    ("recommend", (2, 30), Switch),
    ("sound", (4, 1), Switch),
    ("detergentAuto", (5, 2), Switch),
    ("detergentDose", (5, 3), UpTo(3)),
    ("softenerAuto", (6, 2), Switch),
    ("softenerDose", (6, 3), UpTo(3)),
];

pub(super) fn settings(props: &Props) -> Map<String, Value> {
    SETTINGS
        .iter()
        .filter_map(|(key, address, domain)| {
            // On newer firmware the second compartment can contain disinfectant.
            // Never present it as softener or change its contents in that mode.
            if address.0 == 6 && props.get(&(6, 4)) == Some(&Value::Bool(true)) {
                return None;
            }
            let value = props.get(address)?;
            domain
                .accepts(value)
                .then(|| ((*key).into(), value.clone()))
        })
        .collect()
}

pub(super) fn patch(did: &str, props: &Props, changes: &Map<String, Value>) -> Result<Value> {
    // A program switch can replace every preset. Always read it back before
    // letting the user review further changes to that program.
    if changes.is_empty()
        || changes.len() > 15
        || (changes.contains_key("washMode") && changes.len() != 1)
    {
        return Err("unsupported");
    }
    let current = settings(props);
    let mut params = Vec::new();
    for (key, (s, p), domain) in SETTINGS {
        let Some(value) = changes.get(*key) else {
            continue;
        };
        if !domain.accepts(value) {
            return Err("unsupported");
        }
        if current.get(*key).is_none_or(|old| old == value) {
            return Err("changed");
        }
        params.push(json!({"did":did, "siid":s, "piid":p, "value":value}));
    }
    if params.len() != changes.len() {
        return Err("unsupported");
    }
    Ok(json!({"params":params}))
}

// The cloud can accept some fields and reject others. Do not infer success
// from the first row or replay any part of a write after an unclear response.
pub(super) fn check_ack(did: &str, request: &Value, reply: &Value) -> Result<Value> {
    let expected = request["params"].as_array().ok_or("uncertain")?;
    let rows = reply
        .as_array()
        .filter(|x| x.len() == expected.len())
        .ok_or("uncertain")?;
    let mut accepted = 0;
    for item in expected {
        let mut found = rows
            .iter()
            .filter(|a| a["siid"] == item["siid"] && a["piid"] == item["piid"]);
        let ack = found.next().ok_or("uncertain")?;
        if found.next().is_some() || !matches_device(ack, did) {
            return Err("uncertain");
        }
        if matches!(ack["code"].as_i64().ok_or("uncertain")?, 0 | 1) {
            accepted += 1;
        }
    }
    match accepted {
        0 => Err("denied"),
        n if n == rows.len() => Ok(json!(true)),
        _ => Err("partial"),
    }
}
