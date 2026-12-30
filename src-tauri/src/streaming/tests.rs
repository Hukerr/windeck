use super::{
    local::{self, Session},
    machine::{self, Host},
    release::{self, Package, Source},
};
use serde_json::json;

#[test]
fn old_launchers_cannot_receive_streaming_jobs() {
    for version in [
        None,
        Some("invalid"),
        Some("0.2.9"),
        Some("0.2.10"),
        Some("0.2.11"),
        Some("0.2.12-rc.1"),
    ] {
        assert!(!super::worker_supported(version));
    }
    for version in ["0.2.12", "0.2.13", "0.3.0", "1.0.0"] {
        assert!(super::worker_supported(Some(version)));
    }
    assert!(super::worker_update().is_none());
    let legacy =
        "系统接口调用失败: malformed request: unknown variant `streaming`, expected one of `ping`";
    assert_eq!(
        super::maintenance_error(legacy.into()),
        super::UPDATE_HELPER
    );
    assert_eq!(super::maintenance_error("取消".into()), "取消");
}

#[test]
fn preferences_do_not_share_the_application_update_schedule() {
    use super::updates::Preferences;
    let store = crate::core::store::Store::open_in_memory().unwrap();
    let mut p = Preferences::load(&store);
    assert!(!p.daily && !p.automatic);
    p.select(true, true);
    p.completed(release::Release {
        version: "2026.914.233613".into(),
        digest: "1".repeat(64),
        bytes: 30000000,
        date: "".into(),
        notes: "".into(),
    });
    p.save(&store).unwrap();
    let mut p = Preferences::load(&store);
    assert!(p.newer("v2026.801.1") && !p.newer("2026.914.233613") && !p.newer("bad"));
    assert!(!p.due(p.checked + 86399) && p.due(p.checked + 86400));
    assert!(p.pending(p.checked));
    p.defer();
    assert!(!p.pending(p.checked));
    p.attempted();
    assert!(!p.pending(p.checked + 86400));
    p.select(false, true);
    assert!(!p.daily && !p.automatic && !p.due(p.checked + 86400))
}

#[test]
#[ignore = "Run with python tests/streaming-loopback.py. Local disposable TLS listener only."]
fn isolated_management() {
    use super::{admin::Admin, local::Client};
    let root = std::path::PathBuf::from(std::env::var_os("WINDECK_ISOLATED_TLS").unwrap());
    let port = std::env::var("WINDECK_ISOLATED_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let h = Host {
        standard: true,
        service_ok: true,
        root,
        config: true,
        service: "Running".into(),
        port,
        executable: true,
        steam: true,
        installed: true,
        ..Default::default()
    };
    let s = crate::core::store::Store::open_in_memory().unwrap();
    let a = Admin {
        store: &s,
        api: Client::new(&s, &h).unwrap(),
    };
    assert_eq!(a.status().unwrap().state, "new");
    a.initialize().unwrap();
    assert!(a.initialize().is_err());
    let value = a.status().unwrap();
    assert_eq!(value.state, "ready");
    assert!(value.generated);
    assert_eq!(value.vigem, Some(true));
    assert_eq!(value.licensed, Some(false));
    assert_eq!(h.session(), Session::Free);
    assert!(!serde_json::to_string(&value).unwrap().contains("sensitive"));
    assert_eq!(a.pending().unwrap().len(), 1);
    assert!(a.pair(&"7".repeat(32), "0201", "unknown").is_err());
    assert!(a.pair(&"1".repeat(32), " 201", "Deck").is_err());
    a.pair(&"1".repeat(32), "0201", "Deck").unwrap();
    assert!(a.pair(&"1".repeat(32), "0201", "Deck").is_err());
    assert_eq!(a.status().unwrap().clients.unwrap().len(), 2);
    a.add_defaults(&h).unwrap();
    a.add_defaults(&h).unwrap();
    assert_eq!(
        a.status().unwrap().apps.unwrap(),
        vec!["Existing", "Desktop", "Steam Big Picture"]
    );
    assert!(a.unpair(None, false, || Ok(())).is_err());
    assert!(a
        .unpair(Some("one"), true, || super::err(machine::BUSY))
        .is_err());
    a.unpair(Some("one"), true, || h.require_free()).unwrap();
    a.unpair(None, true, || h.require_free()).unwrap();
    assert!(a.status().unwrap().clients.unwrap().is_empty());
    let dummy = uuid::Uuid::new_v4().to_string();
    a.personalize("temporary-owner", &dummy).unwrap();
    assert!(a.sign_in("wrong", "wrong").is_err());
    a.sign_in("temporary-owner", &dummy).unwrap();
    assert!(!a.status().unwrap().generated);
    let saved = s.get_kv("streaming_login").unwrap().unwrap();
    assert!(!saved.contains(&dummy) && !saved.contains("temporary-owner"));
    // Pin the local identity, then replace that pin. The incorrect identity
    // must fail before the server can receive any request.
    let cert = Client::read_pin(&h).unwrap();
    Client::remember(&s, &h, &cert).unwrap();
    let path = h.root.join(r"config\credentials\cacert.pem");
    // The test server explicitly hands this directory to the child process.
    assert!(h.root.join("fixture-only").is_file());
    std::fs::rename(&path, h.root.join("fixture.pem")).unwrap();
    let trusted = Admin {
        store: &s,
        api: Client::new(&s, &h).unwrap(),
    };
    assert_eq!(trusted.status().unwrap().state, "ready");
    Client::remember(&s, &h, &"1".repeat(64)).unwrap();
    let other = Admin {
        store: &s,
        api: Client::new(&s, &h).unwrap(),
    };
    assert!(other.status().is_err());
}

#[test]
fn refuse_conflicts_unknown_network_and_nonlocal_exposure() {
    let mut h = Host {
        supported: true,
        standard: true,
        private_lan: true,
        connected: true,
        port: 47989,
        ports_known: true,
        firewall: "missing".into(),
        root: std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()),
        ..Default::default()
    };
    assert!(h.can_enable().is_ok());
    h.apollo = true;
    assert!(h.can_enable().is_err());
    h.apollo = false;
    h.foreign = true;
    assert!(h.can_enable().is_err());
    h.foreign = false;
    h.ports.push(47989);
    assert!(h.can_enable().is_err());
    h.ports.clear();
    h.private_lan = false;
    assert!(h.can_enable().is_err());
    h.private_lan = true;
    for mode in ["broad", "blocked", "disabled", "unknown", "policy"] {
        h.firewall = mode.into();
        assert!(h.can_enable().is_err());
    }
    h.firewall = "home".into();
    h.installed = true;
    assert!(h.can_enable().is_err());
    assert!(h.require_free().is_err());
    machine::configure(
        &mut h,
        "# note\nport = 47989\norigin_web_ui_allowed = pc\nupnp = disabled\ngamepad_driver = all\n",
    );
    assert!(h.config && !h.upnp && h.web_scope == "pc" && h.pad_policy == "all");
    machine::configure(&mut h, "port = 65535\ncert = other\nupnp = enabled\n");
    assert!(!h.config && h.custom_cert && h.upnp);
}
#[test]
fn reject_ambiguous_release_and_redirects() {
    let file = "Sunshine-Windows-AMD64-installer.msi";
    let mut j = json!({"tag_name":"v2026.914.233613","prerelease":false,"draft":false,"assets":[{
        "name":file,"state":"uploaded","size":33710080,"digest":format!("sha256:{}","4".repeat(64)),
        "browser_download_url":format!("https://github.com/SunshineStream/Sunshine/releases/download/v2026.914.233613/{file}")}]});
    let parse = |j: &serde_json::Value| release::parse(j.to_string().as_bytes());
    assert!(parse(&j).is_some());
    for key in ["prerelease", "draft"] {
        j[key] = json!(true);
        assert!(parse(&j).is_none());
        j[key] = json!(false)
    }
    let asset = j["assets"][0].clone();
    for (key, val) in [
        ("digest", json!("sha256:abcd")),
        ("size", json!(0)),
        ("browser_download_url", json!("https://localhost/setup.msi")),
    ] {
        j["assets"][0][key] = val;
        assert!(parse(&j).is_none());
        j["assets"][0] = asset.clone()
    }
    j["assets"] = json!([asset, asset]);
    assert!(parse(&j).is_none());
}
#[test]
fn status_refuses_incomplete_info_and_busy_desktop() {
    let read = |s: &str| {
        let body = format!("<root status_code=\"200\">{s}</root>");
        let raw = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        local::parse_info(local::receive(raw.as_bytes()).unwrap())
    };
    assert_eq!(
        read("<currentgame>0</currentgame><state>SUNSHINE_SERVER_FREE</state>"),
        Session::Free
    );
    assert_eq!(
        read("<currentgame>10</currentgame><state>SUNSHINE_SERVER_BUSY</state>"),
        Session::Busy
    );
    for s in ["","<state>SUNSHINE_SERVER_FREE</state>","<currentgame>1</currentgame><state>SUNSHINE_SERVER_FREE</state>",
        "<currentgame>0</currentgame><state>SUNSHINE_SERVER_FREE</state><state>SUNSHINE_SERVER_BUSY</state>"] {assert_eq!(read(s),Session::Unknown)}
    assert!(
        local::receive("HTTP/1.1 200 OK\r\nContent-Length: 1000000000\r\n\r\n".as_bytes()).is_err()
    );
    assert!(
        local::receive("HTTP/1.1 307 Temporary Redirect\r\nLocation: /welcome\r\n\r\n".as_bytes())
            .unwrap()
            .welcome
    )
}

#[test]
#[ignore = "Reads actual Windows inventory and verifies official packages. Does not run installers."]
fn official_packages_read_only() {
    let dir = std::path::PathBuf::from(std::env::var_os("WINDECK_SUNSHINE_TEST_DIR").unwrap());
    let r = release::parse(&std::fs::read(dir.join("latest.json")).unwrap()).unwrap();
    for (pkg, name) in [
        (Package::Sunshine, "Sunshine-Windows-AMD64-installer.msi"),
        (
            Package::VirtualHid,
            "libvirtualhid-Windows-AMD64-driver-installer.msi",
        ),
        (Package::ViGem, "ViGEmBus_1.22.0_x64_x86_arm64.exe"),
    ] {
        let src = Source::new(pkg, Some(&r)).unwrap();
        src.verify(&dir.join(name)).unwrap();
        assert!(src.verify(&dir.join("latest.json")).is_err());
    }
    if std::env::var_os("WINDECK_SUNSHINE_TEST_DOWNLOAD").is_some() {
        let published = release::latest().unwrap();
        let src = Source::new(Package::Sunshine, Some(&published)).unwrap();
        let mut got = 0;
        let temp = src.download(|n, _| got = n).unwrap();
        assert_eq!(got, published.bytes);
        assert_eq!(published.digest, r.digest);
        drop(temp);
    }
    let host = machine::inspect().unwrap();
    assert!(host.root.is_absolute() && !host.computer.is_empty());
}
