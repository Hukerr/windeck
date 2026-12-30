use super::cloud::{Cloud, Method};
use super::http::{allowed, Request, Response, Transport};
use super::*;
use std::cell::{Cell, RefCell};
use url::Url;

struct Login;
impl Transport for Login {
    fn send(&self, url: &Url, request: Request<'_>) -> Result<Response> {
        assert!(allowed(url, &request));
        let mut response = Response {
            status: 200,
            ..Default::default()
        };
        response.body = match request {
            Request::Login if url.path().starts_with("/pass/qr/") => b"\x89PNG\r\n\x1a\n".to_vec(),
            Request::Login => br#"&&&START&&&{"qr":"https://account.xiaomi.com/pass/qr/login","lp":"https://ak.lp.account.xiaomi.com/lp/s","timeout":600}"#.to_vec(),
            Request::Poll => br#"{"userId":100,"passToken":"never-store","ssecurity":"c2FtcGxl","location":"https://sts.api.io.mi.com/sts"}"#.to_vec(),
            Request::PublicSpec => panic!("no public requests during login"),
            Request::Exchange => {
                response.status = 302;
                response.ticket = Some("synthetic-test-ticket".into());
                vec![]
            }
            Request::Cloud {cookie,form} => {
                assert!(cookie.contains("synthetic-test-ticket") && !cookie.contains("never-store"));
                assert!(form.contains("signature="));
                if url.path() == "/app/v2/home/device_list_page" {
                    response.body = br#"{"code":0,"result":{"list":[]}}"#.to_vec();
                    return Ok(response);
                }
                assert!(form.contains("fetch_share_dev"));
                if url.path() == "/app/v2/homeroom/gethome_merged" {
                    response.body = br#"{"code":0,"result":{"homelist":[]}}"#.to_vec();
                    return Ok(response);
                }
                assert_eq!(url.path(),"/app/home/device_list");
                br#"{"code":0,"result":{"list":[]}}"#.to_vec()
            }
        };
        Ok(response)
    }
}

fn temporary() -> Controller {
    Controller {
        data: Mutex::default(),
        alerts: Mutex::default(),
        file: std::env::temp_dir().join(format!("wd-test-{}.dpapi", Uuid::new_v4())),
    }
}

#[test]
fn rejects_untrusted_redirects_and_cross_purpose_urls() {
    for raw in [
        "https://sts.api.io.mi.com.example.com/sts",
        "http://sts.api.io.mi.com/sts",
        "https://a@sts.api.io.mi.com/",
        "https://sts.api.io.mi.com:444/sts",
        "https://localhost/",
    ] {
        assert!(!allowed(&Url::parse(raw).unwrap(), &Request::Exchange));
    }
    assert!(!allowed(
        &Url::parse("https://account.xiaomi.com/pass/qr/login").unwrap(),
        &Request::Cloud {
            cookie: "",
            form: ""
        }
    ));
    assert!(!allowed(
        &Url::parse("https://evillp.account.xiaomi.com/lp/s").unwrap(),
        &Request::Poll
    ));
    assert!(!allowed(
        &Url::parse("https://account.xiaomi.com/other").unwrap(),
        &Request::Login
    ));
}

#[test]
fn abandoned_or_replaced_login_cannot_commit() {
    let ctrl = temporary();
    let old = ctrl.run(Command::Begin, &Login).unwrap();
    let old_id = old["id"].as_str().unwrap().to_string();
    assert!(!old.to_string().contains("xiaomi.com"));
    assert!(old["seconds"].as_u64().unwrap() <= 300);
    assert_eq!(
        ctrl.run(Command::Poll { id: old_id.clone() }, &Login),
        Ok(json!(true))
    );
    assert_eq!(ctrl.run(Command::Snapshot, &Login), Ok(Value::Null));
    let next = ctrl.run(Command::Begin, &Login).unwrap();
    assert_eq!(
        ctrl.run(
            Command::Finish {
                id: old_id,
                remember: true
            },
            &Login
        ),
        Err("expired")
    );
    let id = next["id"].as_str().unwrap().to_string();
    ctrl.run(Command::Cancel { id: id.clone() }, &Login)
        .unwrap();
    assert_eq!(ctrl.run(Command::Poll { id }, &Login), Err("expired"));
    assert!(!ctrl.file.exists());
}

#[test]
fn remember_is_optional_and_disconnect_deletes_local_session() {
    let ctrl = temporary();
    for remember in [false, cfg!(windows)] {
        let view = ctrl.run(Command::Begin, &Login).unwrap();
        let id = view["id"].as_str().unwrap().to_string();
        ctrl.run(Command::Poll { id: id.clone() }, &Login).unwrap();
        ctrl.run(Command::Finish { id, remember }, &Login).unwrap();
        assert_eq!(ctrl.file.exists(), remember);
        #[cfg(windows)]
        if remember {
            let saved = std::fs::read_to_string(&ctrl.file).unwrap();
            assert!(!saved.contains("synthetic-test-ticket"));
            assert!(crate::core::dpapi::unprotect(&saved, b"another-purpose").is_none());
            let plain = crate::core::dpapi::unprotect(&saved, PURPOSE).unwrap();
            assert!(!plain.contains("never-store"));
            *ctrl.data.lock() = StateData::default();
        }
        assert_eq!(
            ctrl.run(Command::Snapshot, &Login),
            Ok(json!({"devices":[],"remembered":remember,"alerts":false,"partial":false}))
        );
        ctrl.run(Command::Disconnect, &Login).unwrap();
        assert!(!ctrl.file.exists());
        assert_eq!(ctrl.run(Command::Snapshot, &Login), Ok(Value::Null));
    }
}

fn signed_in(remember: bool) -> Arc<Controller> {
    let ctrl = Arc::new(temporary());
    let start = ctrl.run(Command::Begin, &Login).unwrap();
    let id = start["id"].as_str().unwrap().to_owned();
    ctrl.run(Command::Poll { id: id.clone() }, &Login).unwrap();
    ctrl.run(Command::Finish { id, remember }, &Login).unwrap();
    let mut state = ctrl.data.lock();
    state
        .session
        .as_mut()
        .unwrap()
        .favorites
        .push("one".to_owned());
    state
        .last_view
        .push(json!({"key":"obsolete","revision":"old"}));
    drop(state);
    ctrl
}

#[test]
fn temporary_login_moves_with_the_live_run_but_never_becomes_a_saved_login() {
    let old = signed_in(false);
    let old_salt = old.data.lock().salt;
    old.set_alerts(true, false).unwrap();
    let id = old.offer().unwrap().unwrap();
    assert!(Uuid::parse_str(&id).is_ok());
    assert_eq!(old.offer().unwrap().unwrap(), id);
    let pending = continuity::Bridge::open(&id).unwrap();
    let mut next = temporary();
    next.file = old.file.clone();
    let next = Arc::new(next);
    assert!(!next.file.exists());
    assert!(next.run(Command::Connection, &Login).unwrap().is_null());
    drop(old);
    next.accept(pending, true).unwrap();
    assert_eq!(
        next.run(Command::Connection, &Login),
        Ok(json!({"remembered":false,"alerts":true}))
    );
    {
        let state = next.data.lock();
        assert_ne!(old_salt, state.salt);
        assert!(state.last_view.is_empty());
        assert!(state.challenge.is_none() && state.polling.is_none());
        assert_eq!(state.session.as_ref().unwrap().favorites, ["one"]);
    }
    assert_eq!(
        next.run(Command::Snapshot, &Login).unwrap()["remembered"],
        false
    );
    assert!(!next.file.exists());
    drop(next);
    assert!(continuity::Bridge::open(&id).is_err());
}

#[test]
fn early_recovery_can_resume_but_sign_out_revokes_all_outstanding_handles() {
    let old = signed_in(false);
    old.set_alerts(true, true).unwrap();
    let id = old.offer().unwrap().unwrap();
    let keeper = continuity::Bridge::open(&id).unwrap();
    let revoked = continuity::Bridge::open(&id).unwrap();
    drop(old);
    let recovery = Arc::new(temporary());
    recovery
        .accept(continuity::Bridge::open(&id).unwrap(), false)
        .unwrap();
    assert_eq!(recovery.alert_language(), None);
    assert!(recovery.run(Command::Snapshot, &Login).unwrap().is_object());
    recovery.run(Command::Disconnect, &Login).unwrap();
    assert!(recovery.offer().unwrap().is_none());
    let late = Arc::new(temporary());
    assert!(late.accept(revoked, true).is_err());
    assert!(late.accept(keeper, true).is_err());
    assert!(late.run(Command::Connection, &Login).unwrap().is_null());
    assert!(!late.file.exists());
}

#[test]
fn remember_can_change_without_qr_and_a_network_failure_does_not_sign_out() {
    struct Offline;
    impl Transport for Offline {
        fn send(&self, _: &Url, _: Request<'_>) -> Result<Response> {
            Err("timeout")
        }
    }
    let origin = signed_in(false);
    let id = origin.offer().unwrap().unwrap();
    let stale = continuity::Bridge::open(&id).unwrap();
    origin
        .run(Command::Remember { enabled: true }, &Offline)
        .unwrap();
    assert!(origin.offer().unwrap().is_none());
    assert!(Arc::new(temporary()).accept(stale, true).is_err());
    let mut next = temporary();
    next.file = origin.file.clone();
    let raw = std::fs::read(&next.file).unwrap();
    drop(origin);
    assert_eq!(
        next.run(Command::Connection, &Offline),
        Ok(json!({"remembered":true,"alerts":false}))
    );
    assert_eq!(next.run(Command::Snapshot, &Offline), Err("timeout"));
    assert_eq!(std::fs::read(&next.file).unwrap(), raw);
    assert_eq!(
        next.run(Command::Snapshot, &Login).unwrap()["remembered"],
        true
    );
    assert_eq!(
        next.data.lock().session.as_ref().unwrap().favorites,
        ["one"]
    );
    next.run(Command::Remember { enabled: false }, &Offline)
        .unwrap();
    assert!(!next.file.exists());
    assert_eq!(
        next.run(Command::Snapshot, &Login).unwrap()["remembered"],
        false
    );
    assert!(next.offer().unwrap().is_some());
    next.run(Command::Disconnect, &Offline).unwrap();
    assert!(next.run(Command::Connection, &Offline).unwrap().is_null());
}

#[test]
fn remembered_alerts_resume_only_with_a_valid_saved_session() {
    let old = signed_in(true);
    old.set_alerts(true, true).unwrap();
    let id = old.offer().unwrap().unwrap();
    let pending = continuity::Bridge::open(&id).unwrap();
    let alternate = continuity::Bridge::open(&id).unwrap();
    assert!(Arc::new(temporary()).accept(alternate, true).is_err());
    let mut next = temporary();
    next.file = old.file.clone();
    drop(old);
    let next = Arc::new(next);
    next.accept(pending, true).unwrap();
    assert_eq!(next.alert_language(), Some(true));
    assert_eq!(
        next.run(Command::Connection, &Login),
        Ok(json!({"remembered":true,"alerts":true}))
    );
    next.run(Command::Disconnect, &Login).unwrap();
    assert!(!next.file.exists());
}

struct Fixture {
    model: &'static str,
    online: Cell<bool>,
    fields: RefCell<Value>,
    writes: RefCell<Vec<(Method, Value)>>,
    ack: Result<Value>,
}
impl Fixture {
    fn new(model: &'static str) -> Self {
        let fields = if model == "midjd8.washer.43" {
            json!({"2.1":true,"2.2":1,"2.3":3,"2.4":0,"2.5":40,"2.6":2,"2.7":800,"2.9":2,"2.10":31,"2.11":5,"2.12":0,"2.13":84,"2.16":1,"2.17":0,"2.18":false,"2.19":true,
            "2.21":33,"2.23":false,"2.24":120,"2.25":false,"2.26":true,"2.27":false,"2.28":false,"2.29":false,"2.30":false,"4.1":true,"5.2":true,"5.3":1,"6.2":false,"6.3":2,"3.1":false,"5.1":1,"6.1":2})
        } else {
            json!({"2.1":1,"2.3":1,"2.4":0,"2.5":100,"2.6":81.5,"2.7":true,"2.8":60,"2.10":false,"2.12":true,"2.13":70,"2.14":65,"2.17":"current","2.19":true,"2.20":75,"4.2":true,"4.4":false})
        };
        Self {
            model,
            online: Cell::new(true),
            fields: RefCell::new(fields),
            writes: RefCell::default(),
            ack: Ok(json!({"code":0})),
        }
    }
    fn view(&self) -> Value {
        device::snapshot(self, b"fixture").unwrap().remove(0)
    }
    fn settings(&self, view: &Value, changes: Value) -> Result<Value> {
        let input = json!({"op":"washSettings", "changes":changes, "key":view["key"], "revision":view["revision"]});
        device::control(self, b"fixture", serde_json::from_value(input).unwrap())
    }
    fn control(&self, view: &Value, op: &str, val: Value) -> Result<Value> {
        let input = json!({"op":op,"value":val,"key":view["key"],"revision":view["revision"]});
        device::control(self, b"fixture", serde_json::from_value(input).unwrap())
    }
}
impl Cloud for Fixture {
    fn call(&self, method: Method, data: Value) -> Result<Value> {
        match method {
            Method::List => Ok(json!({"list":[
                {"name":"Shared appliance","model":self.model,"did":"private-id","token":"local-key","owner":{"userid":10},"isOnline":self.online.get()},
                {"name":"other","did":"skip","model":"unknown.model"}
            ]})),
            Method::SharedDevices => Ok(json!({"list":[]})),
            Method::Homes => Ok(json!({"homelist":[]})),
            Method::HomeDevices => panic!("no homes were returned"),
            Method::Read => {
                let mut rows = data["params"].as_array().unwrap().clone();
                assert!(rows.len() <= 15);
                for row in &mut rows {
                    let key = format!("{}.{}", row["siid"], row["piid"]);
                    row["value"] = self.fields.borrow()[key].clone();
                    row["code"] = json!(if row["value"].is_null() { -1 } else { 0 });
                }
                rows.reverse();
                rows.push(json!({"siid":2,"piid":6,"did":"someone-else","code":0,"value":999}));
                Ok(json!(rows))
            }
            _ => {
                self.writes.borrow_mut().push((method, data));
                self.ack.clone()
            }
        }
    }
}

#[test]
fn all_devices_are_listed_and_sensitive_fields_stay_native() {
    let f = Fixture::new("midjd8.washer.43");
    let views = device::snapshot(&f, b"fixture").unwrap();
    assert_eq!(views.len(), 2);
    assert!(views[1]["generic"].is_object());
    let text = json!(views).to_string();
    for raw in ["private-id", "local-key", "userid", "skip"] {
        assert!(!text.contains(raw));
    }
    assert_eq!(views[0]["washer"]["minutes"], 31);
    assert_eq!(views[0]["washer"]["detergentLow"], true);
    assert_eq!(views[0]["washer"]["softenerLow"], false);
    assert!(f.writes.borrow().is_empty());
    assert!(
        device::snapshot(&Fixture::new("xiaomi.kettle.mek21"), b"test").unwrap()[0]["generic"]
            .is_object()
    );
}

#[test]
fn individually_shared_and_family_devices_merge_without_exposing_their_ids() {
    struct Shared {
        lookups: RefCell<Vec<u64>>,
        primary_error: Option<&'static str>,
        session_expired: bool,
    }
    impl Cloud for Shared {
        fn call(&self, method: Method, data: Value) -> Result<Value> {
            match method {
                Method::List => match self.primary_error {
                    Some(e) => Err(e),
                    None => Ok(json!({"list":[]})),
                },
                Method::SharedDevices => {
                    assert!(self.primary_error.is_none());
                    assert_eq!(data["dids"], json!([]));
                    Ok(
                        json!({"list":[{"did":"341","model":"midjd8.washer.43","isOnline":false,
                        "owner":{"userid":11},"token":"secret-local-key"}]}),
                    )
                }
                Method::Homes if self.session_expired => Err("session"),
                Method::Homes => Ok(json!({
                    "share_home_list":[{"id":"bad","uid":12},{"id":"80","uid":"12"},{"id":80,"uid":12}],
                    "homelist":[{"id":81,"uid":"12"},{"id":82,"uid":12}]
                })),
                Method::HomeDevices => {
                    assert_eq!(data["home_owner"], 12);
                    let id = data["home_id"].as_u64().unwrap();
                    self.lookups.borrow_mut().push(id);
                    match id {
                        80 => Err("denied"),
                        81 => Ok(json!({"device_info":[
                            {"did":341,"model":"midjd8.washer.43","isOnline":false},
                            {"did":342,"model":"xiaomi.kettle.mek101","isOnline":0},
                            {"did":"343","model":"other.device","isOnline":true}
                        ]})),
                        82 => {
                            Ok(json!({"device_info":[{"did":"344","model":"sample.new.device"}]}))
                        }
                        _ => panic!("unknown home request"),
                    }
                }
                _ => panic!("offline devices must not be read or controlled"),
            }
        }
    }
    let mut api = Shared {
        lookups: RefCell::default(),
        primary_error: None,
        session_expired: false,
    };
    let v = device::snapshot(&api, b"fixture").unwrap();
    assert_eq!(v.len(), 4);
    assert_eq!(*api.lookups.borrow(), [80, 81, 82]);
    assert!(v[0]["washer"].is_object() && v[1]["kettle"].is_object());
    assert!(v.iter().all(|d| d["ops"] == json!([])));
    assert!(!serde_json::to_string(&v)
        .unwrap()
        .contains("secret-local-key"));
    api.session_expired = true;
    assert_eq!(device::snapshot(&api, b"fixture"), Err("session"));
    api.primary_error = Some("denied");
    assert_eq!(device::snapshot(&api, b"fixture"), Err("denied"));
}

#[test]
fn cancelled_in_flight_poll_never_saves_or_reactivates_a_login() {
    struct Cancelling<'a> {
        ctrl: &'a Controller,
        id: String,
    }
    impl Transport for Cancelling<'_> {
        fn send(&self, url: &Url, req: Request<'_>) -> Result<Response> {
            if matches!(req, Request::Poll) {
                self.ctrl
                    .run(
                        Command::Cancel {
                            id: self.id.clone(),
                        },
                        &Login,
                    )
                    .unwrap();
            }
            Login.send(url, req)
        }
    }
    let ctrl = temporary();
    let begin = ctrl.run(Command::Begin, &Login).unwrap();
    let id = begin["id"].as_str().unwrap().to_owned();
    let transport = Cancelling {
        ctrl: &ctrl,
        id: id.clone(),
    };
    assert_eq!(
        ctrl.run(Command::Poll { id: id.clone() }, &transport),
        Err("expired")
    );
    assert_eq!(
        ctrl.run(Command::Finish { id, remember: true }, &Login),
        Err("expired")
    );
    assert_eq!(ctrl.run(Command::Snapshot, &Login), Ok(Value::Null));
    assert!(!ctrl.file.exists());
}

#[test]
fn washer_rechecks_door_lock_and_remote_protection_before_start() {
    for (id, unsafe_value) in [
        ("2.9", json!(0)),
        ("2.9", json!(6)),
        ("2.27", json!(true)),
        ("2.27", Value::Null),
        ("2.26", Value::Null),
        ("2.5", Value::Null),
        ("2.6", json!(6)),
        ("2.7", json!(1600)),
        ("3.1", json!(true)),
        ("2.3", json!(1)),
        ("2.4", json!(2)),
    ] {
        let f = Fixture::new("midjd8.washer.43");
        let view = f.view();
        f.fields.borrow_mut()[id] = unsafe_value;
        assert_eq!(f.control(&view, "startWash", Value::Null), Err("changed"));
        assert!(f.writes.borrow().is_empty());
    }
    let f = Fixture::new("midjd8.washer.43");
    let view = f.view();
    f.control(&view, "startWash", Value::Null).unwrap();
    assert_eq!(f.writes.borrow()[0].1["params"]["aiid"], 2);
    assert_eq!(f.control(&view, "startHeat", Value::Null), Err("changed"));
    f.online.set(false);
    assert_eq!(f.control(&view, "startWash", Value::Null), Err("changed"));
    assert_eq!(f.view()["ops"], json!([]));
    assert_eq!(f.writes.borrow().len(), 1);
}

#[test]
fn require_a_fresh_visible_offer_before_each_command() {
    let f = Fixture::new("midjd8.washer.43");
    let view = f.view();
    let command = |op: &str| {
        serde_json::from_value::<device::Control>(
            json!({"op":op,"key":view["key"],"revision":view["revision"]}),
        )
        .unwrap()
    };
    let mut offered = vec![view.clone()];
    assert_eq!(
        command("startHeat").take_offer(&mut offered),
        Err("changed")
    );
    assert_eq!(command("startWash").take_offer(&mut offered), Ok(()));
    assert_eq!(
        command("startWash").take_offer(&mut offered),
        Err("changed")
    );
    assert_eq!(command("powerOff").take_offer(&mut offered), Err("changed"));
}

fn washer_fixture() -> Fixture {
    Fixture::new("midjd8.washer.43")
}

#[test]
fn washer_off_never_receives_edits_and_protection_changes_cancel_writes() {
    let f = washer_fixture();
    let before = f.view();
    assert_eq!(before["washer"]["settings"]["detergentDose"], 1);
    assert_eq!(before["washer"]["settings"]["steam"], false);
    assert_eq!(before["washer"]["cycles"], 84);
    assert_eq!(before["washer"]["settings"].as_object().unwrap().len(), 17);
    for (id, new) in [
        ("2.1", json!(false)),
        ("2.2", json!(2)),
        ("2.4", json!(1)),
        ("3.1", json!(true)),
        ("2.27", json!(true)),
        ("2.18", json!(true)),
        ("5.3", json!(3)),
    ] {
        let original = f.fields.borrow()[id].clone();
        f.fields.borrow_mut()[id] = new;
        assert_eq!(f.settings(&before, json!({"steam":true})), Err("changed"));
        f.fields.borrow_mut()[id] = original;
    }
    f.fields.borrow_mut()["2.1"] = json!(false);
    f.fields.borrow_mut()["2.2"] = json!(0);
    let off = f.view();
    assert_eq!(off["ops"], json!(["powerOn"]));
    assert_eq!(off["washer"]["settings"]["washTemp"], 40);
    assert_eq!(f.settings(&off, json!({"washMode":24})), Err("changed"));
    assert!(f.writes.borrow().is_empty());
}

#[test]
fn washer_programs_match_the_writable_miot_list_and_do_not_start_a_cycle() {
    let mut f = washer_fixture();
    f.ack = Ok(json!([{"did":"private-id","siid":2,"piid":3,"code":0}]));
    let modes = [
        1, 3, 4, 5, 6, 7, 10, 11, 12, 13, 15, 16, 18, 19, 20, 21, 22, 24, 25, 27, 28, 29, 55, 57,
        59, 62,
    ];
    for m in modes {
        f.fields.borrow_mut()["2.3"] = json!(if m == 1 { 24 } else { 1 });
        assert_eq!(
            f.settings(&f.view(), json!({"washMode":m})),
            Ok(json!(true))
        );
        assert_eq!(
            f.writes.borrow().last().unwrap(),
            &(
                Method::Set,
                json!({"params":[{"did":"private-id","siid":2,"piid":3,"value":m}]})
            )
        );
    }
    assert_eq!(f.writes.borrow().len(), modes.len());
}

#[test]
fn washer_validates_all_requested_properties_before_one_write() {
    let f = washer_fixture();
    let v = f.view();
    for changes in [
        json!({}),
        json!({"washMode":2}),
        json!({"washMode":24,"spin":1000}),
        json!({"washTemp":30}),
        json!({"spin":1600}),
        json!({"rinses":6}),
        json!({"soakTime":5}),
        json!({"washTime":121}),
        json!({"shakeTime":721}),
        json!({"steam":1}),
        json!({"detergentDose":4}),
        json!({"sound":0}),
        json!({"soakTime":10,"unlock":true}),
        json!({"siid":3,"piid":1}),
        json!({"protected":false}),
    ] {
        assert_eq!(f.settings(&v, changes), Err("unsupported"));
    }
    f.fields.borrow_mut()["2.21"] = Value::Null;
    f.fields.borrow_mut()["6.4"] = json!(true);
    let v = f.view();
    assert!(v["washer"]["settings"].get("washTime").is_none());
    assert!(v["washer"]["settings"].get("softenerAuto").is_none());
    assert_eq!(f.settings(&v, json!({"washTime":35})), Err("changed"));
    assert_eq!(f.settings(&v, json!({"softenerAuto":true})), Err("changed"));
    assert!(f.writes.borrow().is_empty());
}

#[test]
fn washer_requires_a_matching_ack_per_property_and_never_retries() {
    let mut f = washer_fixture();
    let view = f.view();
    let patch = json!({"soakTime":20,"steam":true,"softenerAuto":true,"detergentDose":3});
    let mut rows = json!([
        {"did":"private-id","siid":6,"piid":2,"code":0},
        {"did":"private-id","siid":5,"piid":3,"code":0},
        {"did":"private-id","siid":2,"piid":18,"code":0},
        {"did":"private-id","siid":2,"piid":12,"code":0}
    ]);
    f.ack = Ok(rows.clone());
    assert_eq!(f.settings(&view, patch.clone()), Ok(json!(true)));
    assert_eq!(
        f.writes.borrow()[0],
        (
            Method::Set,
            json!({"params":[
                {"did":"private-id","siid":2,"piid":12,"value":20},
                {"did":"private-id","siid":2,"piid":18,"value":true},
                {"did":"private-id","siid":5,"piid":3,"value":3},
                {"did":"private-id","siid":6,"piid":2,"value":true}
            ]})
        )
    );
    rows[1]["code"] = json!(-1);
    f.ack = Ok(rows.clone());
    assert_eq!(f.settings(&view, patch.clone()), Err("partial"));
    rows[2] = rows[1].clone();
    f.ack = Ok(rows);
    assert_eq!(f.settings(&view, patch.clone()), Err("uncertain"));
    f.ack = Err("timeout");
    assert_eq!(f.settings(&view, patch), Err("uncertain"));
    assert_eq!(f.writes.borrow().len(), 4);
}

#[test]
fn both_kettles_use_device_settings_in_their_own_order() {
    for (model, args) in [
        (
            "xiaomi.kettle.mek01",
            json!(["current", 100, true, 60, false, true, 70, 65]),
        ),
        (
            "xiaomi.kettle.mek101",
            json!(["current", 75, true, 60, false, true, true]),
        ),
    ] {
        let f = Fixture::new(model);
        let view = f.view();
        assert_eq!(view["kettle"]["temperature"], 81.5);
        assert_eq!(view["kettle"]["childLock"], model == "xiaomi.kettle.mek01");
        if model == "xiaomi.kettle.mek101" {
            assert_eq!(view["kettle"]["outlet"], 75.0);
            assert_eq!(view["kettle"]["boil"], true);
        } else {
            assert!(view["kettle"]["outlet"].is_null());
        }
        assert!(!view.to_string().contains("current"));
        f.control(&view, "startHeat", Value::Null).unwrap();
        assert_eq!(f.writes.borrow()[0].1["params"]["in"], args);
        f.fields.borrow_mut()["2.17"] = Value::Null;
        assert_eq!(f.control(&view, "startHeat", Value::Null), Err("changed"));
        assert_eq!(f.writes.borrow().len(), 1);
    }
}

#[test]
fn no_arbitrary_writes_or_retries_on_partial_failure() {
    assert!(serde_json::from_value::<Command>(
        json!({"kind":"control","control":{"op":"unlock","did":"x","key":"k","revision":"v"}})
    )
    .is_err());
    let mut f = Fixture::new("xiaomi.kettle.mek01");
    let v = f.view();
    for t in [0, 39, 91, 200] {
        assert_eq!(f.control(&v, "warmTemp", json!(t)), Err("unsupported"));
    }
    assert!(f.writes.borrow().is_empty());
    f.ack = Ok(json!([{"code":-1}]));
    assert_eq!(f.control(&v, "warmTemp", json!(60)), Err("denied"));
    f.ack = Err("timeout");
    assert_eq!(f.control(&v, "startHeat", Value::Null), Err("uncertain"));
    assert_eq!(f.writes.borrow().len(), 2);
}

#[test]
#[ignore = "anonymous Xiaomi HTTPS smoke test; never confirms a login"]
fn anonymous_qr() {
    let (challenge, view) = cloud::begin(&http::System).unwrap();
    assert!(challenge.valid(view["id"].as_str().unwrap()));
    assert!(view["png"].as_str().unwrap().len() > 512);
    assert!(challenge.session.is_none());
}
