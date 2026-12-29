use super::super::cloud::{Connection, Session};
use super::super::http::System;
use super::spec::Catalog;
use super::*;
use std::cell::{Cell, RefCell};

fn session() -> Session {
    serde_json::from_value(
        json!({"client":"fixture-client01","user":"1","ticket":"fixture","security":"YQ=="}),
    )
    .unwrap()
}
const LAMP: &str = "urn:miot-spec-v2:device:light:0000A001:demo-a:1";

struct Stub {
    spec: Value,
    values: RefCell<Value>,
    loads: Cell<usize>,
    writes: RefCell<Vec<Value>>,
    readonly: Cell<bool>,
    shared_readonly: Cell<bool>,
    fail: bool,
    duplicate: Cell<bool>,
}
impl Default for Stub {
    fn default() -> Self {
        Self {
            spec: json!({"type":LAMP,"services":[
                {"iid":5,"type":"urn:miot-spec-v2:service:light:00007802:demo-a:1","properties":[
                    {"iid":8,"type":"urn:miot-spec-v2:property:on:00000006:demo-a:1","access":["read","write"],"format":"bool"},
                    {"iid":4,"type":"urn:miot-spec-v2:property:brightness:0000000D:demo-a:1","access":["read","write"],"format":"uint8","unit":"percentage","value-range":[10,100,5]},
                    {"iid":6,"type":"urn:miot-spec-v2:property:color-temperature:0000000F:demo-a:1","access":["read"],"format":"uint32","unit":"kelvin","value-range":[2700,6000,1]},
                    {"iid":12,"type":"urn:miot-spec-v2:property:secret:00001000:demo-a:1","access":["read","write"],"format":"string"}
                ]},
                {"iid":6,"type":"urn:miot-spec-v2:service:physical-controls-locked:00007807:demo-a:1","properties":[
                    {"iid":1,"type":"urn:miot-spec-v2:property:physical-controls-locked:0000001D:demo-a:1","access":["read","write"],"format":"bool"}
                ]}
            ]}),
            values: RefCell::new(json!({"5.8":true,"5.4":40,"5.6":3500,"6.1":false})),
            loads: Cell::new(0),
            writes: RefCell::default(),
            readonly: Cell::new(false),
            shared_readonly: Cell::new(false),
            fail: false,
            duplicate: Cell::new(false),
        }
    }
}
impl Cloud for Stub {
    fn call(&self, m: Method, data: Value) -> Result<Value> {
        match m {
            Method::List => Ok(
                json!({"list":[{"did":"native-only","model":"demo.light.a","name":"Lamp","isOnline":true,"canControl":!self.readonly.get()}]}),
            ),
            Method::SharedDevices => Ok(json!({"list":[]})),
            Method::Homes => Ok(
                json!({"share_home_list":[{"name":"Family","id":3,"uid":1,"roomlist":[{"name":"Studio","dids":["native-only"]}]}]}),
            ),
            Method::HomeDevices => Ok(
                json!({"device_info":[{"did":"native-only","model":"demo.light.a","read_only":self.shared_readonly.get()}]}),
            ),
            Method::Read => {
                let mut rows = data["params"].as_array().unwrap().clone();
                for r in &mut rows {
                    assert_eq!(r["did"], "native-only");
                    assert_ne!(r["piid"], 12);
                    let k = format!("{}.{}", r["siid"], r["piid"]);
                    r["value"] = self.values.borrow()[k].clone();
                    r["code"] = json!(if r["value"].is_null() { -2 } else { 0 });
                }
                if self.duplicate.get() {
                    let mut other = rows.last().unwrap().clone();
                    other["value"] = json!(true);
                    rows.insert(0, other);
                }
                Ok(json!(rows))
            }
            Method::Set | Method::Action => {
                self.writes.borrow_mut().push(data.clone());
                if self.fail {
                    return Err("timeout");
                }
                let mut ack = data["params"].clone();
                if m == Method::Action {
                    ack["code"] = json!(0);
                } else {
                    ack[0]["code"] = json!(0);
                }
                Ok(ack)
            }
        }
    }
    fn spec(&self, urn: Option<&str>) -> Result<Vec<u8>> {
        self.loads.set(self.loads.get() + 1);
        if let Some(t) = urn {
            assert_eq!(t, self.spec["type"]);
            Ok(self.spec.to_string().into_bytes())
        } else {
            Ok(json!({"instances":[{"model":"demo.light.a","type":self.spec["type"],"version":1}]}).to_string().into_bytes())
        }
    }
}
fn setup(api: &Stub) -> (Inventory, Vec<Value>) {
    let before = (api.loads.get(), api.writes.borrow().len());
    let mut inventory = Inventory::default();
    let mut login = session();
    let (items, partial) = inventory.snapshot(api, b"demo", Some(&login)).unwrap();
    assert!(!partial);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["room"], "Studio");
    assert_eq!(items[0]["home"], "Family");
    assert_eq!(items[0]["shared"], true);
    let key = items[0]["key"].as_str().unwrap();
    let pin = inventory.favorite_key(key, &login).unwrap();
    assert!(!pin.contains("native-only"));
    login.favorites.push(pin);
    assert_eq!(api.loads.get(), before.0);
    let view = inventory.inspect(api, key, &login).unwrap();
    assert!(!view.to_string().contains("native-only"));
    assert_eq!(view["favorite"], true);
    assert_eq!(api.writes.borrow().len(), before.1);
    (inventory, vec![view])
}
fn request(v: &Value, field: usize, value: Value) -> Adjustment {
    serde_json::from_value(
        json!({"key":v["key"],"field":field,"revision":v["revision"],"value":value}),
    )
    .unwrap()
}

#[test]
fn real_addresses_are_native_and_offers_are_consumed_once() {
    let api = Stub::default();
    let (inv, mut items) = setup(&api);
    let v = items[0].clone();
    assert_eq!(v["generic"]["fields"][2]["writable"], false);
    for attempt in 0..2 {
        let change = request(&v, 1, json!(55));
        let r = inv.adjust(&api, b"demo", &mut items, change);
        assert_eq!(
            r,
            if attempt == 0 {
                Ok(json!(true))
            } else {
                Err("changed")
            }
        );
    }
    assert_eq!(
        *api.writes.borrow(),
        [json!({"params":[{"siid":5,"piid":4,"did":"native-only","value":55}]})]
    );
    assert_eq!(api.loads.get(), 2);
}
#[test]
fn missing_lock_stale_view_permission_change_and_tampering_do_not_write() {
    for (id, value) in [
        (0, json!(1)),
        (1, json!(42)),
        (1, json!(105)),
        (2, json!(3000)),
        (3, json!(true)),
        (400, json!(true)),
    ] {
        let api = Stub::default();
        let (inv, mut v) = setup(&api);
        let req = request(&v[0], id, value);
        assert!(inv.adjust(&api, b"demo", &mut v, req).is_err());
        assert!(api.writes.borrow().is_empty());
    }
    for (name, val) in [
        ("5.4", json!(65)),
        ("6.1", json!(true)),
        ("6.1", Value::Null),
        ("5.4", Value::Null),
        ("access", json!(false)),
        ("family_access", json!(false)),
    ] {
        let api = Stub::default();
        let (inv, mut v) = setup(&api);
        let req = request(&v[0], 1, json!(55));
        if name == "access" {
            api.readonly.set(true);
        } else if name == "family_access" {
            api.shared_readonly.set(true);
        } else {
            api.values.borrow_mut()[name] = val;
        }
        assert_eq!(inv.adjust(&api, b"demo", &mut v, req), Err("changed"));
        assert!(api.writes.borrow().is_empty());
    }
}
#[test]
fn conflicting_protection_readings_invalidate_the_whole_batch() {
    let api = Stub::default();
    let (inv, mut v) = setup(&api);
    let req = request(&v[0], 1, json!(55));
    api.duplicate.set(true);
    assert_eq!(inv.adjust(&api, b"demo", &mut v, req), Err("protocol"));
    assert!(api.writes.borrow().is_empty());
    assert_eq!(setup(&api).1[0]["issue"], "protocol");
}

#[test]
fn unconfirmed_command_is_not_retried() {
    let api = Stub {
        fail: true,
        ..Default::default()
    };
    let (inv, mut v) = setup(&api);
    let req = request(&v[0], 0, json!(false));
    assert_eq!(inv.adjust(&api, b"demo", &mut v, req), Err("uncertain"));
    assert!(v.is_empty());
    assert_eq!(api.writes.borrow().len(), 1);
}
#[test]
fn ambiguous_specs_or_other_device_classes_cannot_expose_controls() {
    let mut api = Stub::default();
    api.spec["services"][0]["properties"][1]["iid"] = json!(8);
    assert_eq!(setup(&api).1[0]["issue"], "spec");
    for kind in [
        "lock:0000A019",
        "outlet:0000A002",
        "light:0000ABCD",
        "heater:0000A010",
    ] {
        let mut api = Stub::default();
        api.spec["type"] = json!(format!("urn:miot-spec-v2:device:{kind}:demo-a:1"));
        let (_, v) = setup(&api);
        assert!(v[0]["generic"]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["writable"] == false));
    }
    assert!(serde_json::from_value::<Adjustment>(
        json!({"field":1,"revision":"a","key":"b","value":10,"siid":2})
    )
    .is_err());
}
#[test]
fn air_conditioner_respects_step_safety_and_mode_choices() {
    let mut api = Stub::default();
    api.spec = json!({"type":"urn:miot-spec-v2:device:air-conditioner:0000A004:demo-a:1","services":[
        {"iid":5,"type":"urn:miot-spec-v2:service:air-conditioner:0000780F:demo-a:1","properties":[
        {"iid":8,"type":"urn:miot-spec-v2:property:on:00000006:demo-a:1","access":["read","write"],"format":"bool"},
        {"iid":4,"type":"urn:miot-spec-v2:property:mode:00000008:demo-a:1","access":["read","write"],"format":"uint8","value-list":[{"value":40,"description":"Cool"},{"value":41,"description":"Dry"},{"value":42,"description":"Heat"},{"value":43,"description":"Unverified"}]},
        {"iid":6,"type":"urn:miot-spec-v2:property:target-temperature:00000021:demo-a:1","access":["read","write"],"format":"float","unit":"celsius","value-range":[16,31,0.5]},
        {"iid":2,"type":"urn:miot-spec-v2:property:heater:00000026:demo-a:1","access":["read","write"],"format":"bool"}
    ]}]});
    api.values.borrow_mut()["5.6"] = json!(24.5);
    api.values.borrow_mut()["5.2"] = json!(false);
    for (id, value, expected) in [
        (1, json!(42), Err("unsupported")),
        (1, json!(43), Err("unsupported")),
        (2, json!(25.2), Err("range")),
        (2, json!(25.5), Ok(json!(true))),
    ] {
        let (inv, mut views) = setup(&api);
        let fields = &views[0]["generic"]["fields"];
        assert_eq!(fields[1]["choices"], json!([[40, "Cool"], [41, "Dry"]]));
        assert_eq!(fields[3]["writable"], false);
        let change = request(&views[0], id, value);
        assert_eq!(inv.adjust(&api, b"demo", &mut views, change), expected);
    }
    assert_eq!(api.writes.borrow().len(), 1);
    api.values.borrow_mut()["5.4"] = json!(42);
    let (_, views) = setup(&api);
    let fields = &views[0]["generic"]["fields"];
    assert_eq!(fields[0]["writable"], true); // May switch off
    assert_eq!(fields[1]["writable"], false);
    assert_eq!(fields[2]["writable"], false);
    api.values.borrow_mut()["5.2"] = Value::Null;
    assert_eq!(setup(&api).1[0]["generic"]["guarded"], true);
}

#[test]
fn speaker_only_exposes_reviewed_actions_for_observed_playback_state() {
    let mut api = Stub::default();
    api.spec = json!({"type":"urn:miot-spec-v2:device:speaker:0000A015:demo-a:1","services":[
        {"iid":5,"type":"urn:miot-spec-v2:service:play-control:0000781D:demo-a:1",
        "properties":[{"iid":8,"type":"urn:miot-spec-v2:property:playing-state:00000041:demo-a:1","access":["read"],"format":"uint8","value-list":[{"value":1,"description":"Playing"},{"value":0,"description":"Stop"},{"value":2,"description":"Pause"}]}],
        "actions":[{"iid":3,"type":"urn:miot-spec-v2:action:pause:0000280C:demo-a:1","in":[]},
        {"iid":5,"type":"urn:miot-spec-v2:action:play:0000280B:demo-a:1","in":[]},
        {"iid":6,"type":"urn:miot-spec-v2:action:execute:00002811:demo-a:1","in":[]}]},
        {"iid":8,"type":"urn:miot-spec-v2:service:microphone:00007826:demo-a:1",
        "properties":[{"iid":1,"type":"urn:miot-spec-v2:property:mute:00000040:demo-a:1","access":["read","write"],"format":"bool"}]}
    ]});
    api.values.borrow_mut()["8.1"] = json!(false);
    api.values.borrow_mut()["5.8"] = json!(1);
    let (inv, mut v) = setup(&api);
    assert_eq!(v[0]["generic"]["fields"].as_array().unwrap().len(), 2);
    let req = request(&v[0], 1, json!(true));
    inv.adjust(&api, b"demo", &mut v, req).unwrap();
    assert_eq!(api.writes.borrow()[0]["params"]["aiid"], 3);
    for value in [0, 2] {
        api.values.borrow_mut()["5.8"] = json!(value);
        let (_, views) = setup(&api);
        let fields = views[0]["generic"]["fields"].as_array().unwrap();
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[1]["name"], "play");
    }
    api.values.borrow_mut()["5.8"] = json!(44);
    assert_eq!(
        setup(&api).1[0]["generic"]["fields"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
#[ignore = "public anonymous HTTPS check, no Xiaomi account access"]
fn public_spec_examples() {
    let fake = session();
    let api = Connection(&fake, &System);
    let mut catalog = Catalog::default();
    let mut dev = enumerate(&Stub::default(), b"demo", None)
        .unwrap()
        .items
        .remove(0);
    for (model, property, control) in [
        ("yeelink.light.lamp1", "brightness", true),
        ("yeelink.light.strip2", "color", true),
        ("zhimi.fan.za4", "fan-level", true),
        ("xiaomi.aircondition.ma2", "target-temperature", true),
        ("zhimi.airpurifier.v7", "pm2.5-density", false),
        ("deerma.humidifier.mjjsq", "target-humidity", true),
        ("xiaomi.wifispeaker.lx5a", "volume", true),
        ("xiaomi.wifispeaker.oh2p", "mute", true),
        ("lumi.weather.v1", "temperature", false),
        ("chuangmi.plug.hmi208", "on", false),
        ("lumi.curtain.aq2", "current-position", false),
        ("rockrobo.vacuum.v1", "battery-level", false),
    ] {
        dev.product = model.into();
        let s = catalog
            .resolve(&api, &dev)
            .unwrap_or_else(|e| panic!("{model}: {e}"));
        assert!(
            s.fields
                .iter()
                .any(|f| f.name == property && f.editable == control),
            "{model}"
        );
        assert!(!s.fields.iter().any(|f| f.service == "microphone"));
        if model == "xiaomi.wifispeaker.oh2p" {
            assert!(s.fields.iter().any(|f| f.name == "play" && f.action));
            assert_eq!(s.fields.iter().filter(|f| f.name == "mute").count(), 1);
        }
        if model == "xiaomi.aircondition.ma2" {
            assert!(s.fields.iter().any(|f| f.range == Some([16., 31., 0.5])));
        }
    }
}
