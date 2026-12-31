use super::*;
use ed25519_dalek::{Signer, SigningKey};
use std::io::Cursor;

fn signed(key: &SigningKey, id: &str, version: u64, content: &Value) -> Vec<u8> {
    let message = format!("quietshift/1\n{id}\n{version}\n{content}");
    let mut raw = key.sign(message.as_bytes()).to_bytes().to_vec();
    raw.extend_from_slice(message.as_bytes());
    raw
}

#[test]
fn intervals_start_at_the_last_success_and_include_the_due_second() {
    let last = 1_800_000_000;
    for h in [1, 3, 4, 5, 8, 12, 24, 72, 168] {
        let period = u64::from(schedule::selection(&json!({"enabled":true,"hours":h})).unwrap());
        assert_eq!(period, h * 3600);
        let due = last + period as i64;
        assert_eq!(schedule::remaining(period, Some(last), due - 1), 1);
        assert_eq!(schedule::remaining(period, Some(last), due), 0);
        assert_eq!(schedule::remaining(period, Some(last), due + 1), 0);
        assert_eq!(schedule::remaining(period, None, last), 0);
        assert_eq!(schedule::remaining(period, Some(last), last - 1), 0);
    }
    let selected = |p| schedule::selection(&p);
    assert_eq!(selected(json!({"enabled":true})), Some(24 * 3600));
    assert_eq!(selected(json!({"enabled":true,"hours":0})), Some(3600));
    assert_eq!(
        selected(json!({"enabled":true,"hours":999})),
        Some(168 * 3600)
    );
    assert_eq!(
        selected(json!({"enabled":true,"hours":24,"seconds":60})),
        Some(60)
    );
    assert_eq!(selected(json!({"enabled":true,"seconds":0})), None);
    assert_eq!(
        selected(json!({"authorized":true,"enabled":false})),
        Some(0)
    );
    assert_eq!(selected(json!({"authorized":false,"enabled":true})), None);
}

#[test]
fn sdk_startup_and_interval_follow_only_the_verified_plan() {
    use schedule::SdkClock;
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let at = |millis| start + Duration::from_millis(millis);
    let mut sdk = SdkClock::default();
    assert!(!sdk.take_due(true, start));
    sdk.configure(None, start);
    sdk.reconnected(at(50));
    assert!(!sdk.take_due(true, at(5_000_000)));
    for ms in [1_000, 34_567, 3_600_000, 604_800_000] {
        sdk.configure(Some(Duration::from_millis(ms)), start);
        assert!(!sdk.take_due(false, start));
        assert!(sdk.take_due(true, at(100)));
        assert!(!sdk.take_due(true, at(ms + 100)));
        let done = ms + 600;
        sdk.finish(true, at(done));
        assert!(!sdk.take_due(true, at(done + ms - 1)));
        assert!(sdk.take_due(true, at(done + ms)));
        assert!(!sdk.take_due(true, at(done + ms)));
    }
}

#[test]
fn sdk_reconnect_coalesces_and_only_retries_a_failed_inflight_check() {
    use schedule::SdkClock;
    use std::time::{Duration, Instant};
    let mut sdk = SdkClock::default();
    let now = Instant::now();
    let interval = Duration::from_secs(3600);
    sdk.configure(Some(interval), now);
    assert!(sdk.take_due(true, now));
    sdk.finish(false, now);
    assert!(!sdk.take_due(true, now));
    sdk.reconnected(now);
    sdk.reconnected(now);
    assert!(!sdk.take_due(false, now));
    assert!(sdk.take_due(true, now));
    sdk.reconnected(now);
    sdk.finish(true, now);
    assert!(!sdk.take_due(true, now));
    assert!(sdk.take_due(true, now + interval));
    let later = now + interval;
    sdk.reconnected(later);
    sdk.reconnected(later);
    sdk.finish(false, later);
    assert!(sdk.take_due(true, later));
    sdk.finish(false, later);
    assert!(!sdk.take_due(true, later));
    assert!(sdk.take_due(true, later + interval));
}

#[test]
fn clock_uses_completion_time_and_cancels_stale_deadlines() {
    use schedule::{Clock, Event};
    let start = std::time::Instant::now();
    let t = |s| start + std::time::Duration::from_secs(s);
    let mut clock = Clock::new(true);
    assert!(clock.request().is_none());
    clock.select(Some(900));
    let req = clock.request().unwrap();
    assert_eq!(req.event, Event::Startup);
    clock.apply(req, Ok(Some(std::time::Duration::ZERO)), t(0));
    assert!(clock.take_due(t(0)));
    assert!(!clock.take_due(t(0)));
    clock.select(Some(60)); // Changed while downloading
    clock.finish(true, t(20));
    let next = clock.request().unwrap();
    assert_eq!(next.bounds(), (60000, 66000));
    clock.apply(next, Ok(Some(std::time::Duration::from_secs(60))), t(24));
    assert!(!clock.take_due(t(79)));
    clock.select(Some(3600));
    let stale = clock.request().unwrap();
    clock.select(Some(300));
    clock.apply(stale, Ok(stale.portable()), t(79));
    let req = clock.request().unwrap();
    clock.apply(req, Ok(req.portable()), t(80));
    assert!(!clock.take_due(t(100)));
    clock.select(Some(60));
    let short = clock.request().unwrap();
    clock.apply(short, Ok(short.portable()), t(100));
    clock.select(Some(60));
    assert!(clock.request().is_none());
    assert!(clock.take_due(t(100)));
    clock.finish(true, t(105));
    clock.select(Some(0));
    let off = clock.request().unwrap();
    assert!(off.portable().is_none());
    clock.apply(off, Ok(None), t(110));
    assert!(!clock.take_due(t(10000)) && clock.authorized());
    clock.select(Some(900));
    let resumed = clock.request().unwrap();
    assert_eq!(resumed.event, Event::Startup);
    clock.select(None);
    clock.apply(resumed, Ok(resumed.portable()), t(120));
    assert!(!clock.authorized() && !clock.take_due(t(10000)));
}

#[test]
fn clock_backoff_connectivity_and_invalid_plan() {
    use schedule::{Clock, Event};
    let t = std::time::Instant::now();
    let mut clock = Clock::new(false);
    clock.select(Some(60));
    let req = clock.request().unwrap();
    clock.apply(req, Ok(req.portable()), t);
    assert!(!clock.take_due(t + std::time::Duration::from_secs(300)));
    clock.network(true);
    let req = clock.request().unwrap();
    assert_eq!(req.event, Event::Online);
    clock.apply(req, Ok(req.portable()), t);
    assert!(clock.take_due(t + std::time::Duration::from_secs(2)));
    for n in 1..=20 {
        clock.finish(false, t);
        let req = clock.request().unwrap();
        let base = (60000u64 << n).min(86400000);
        assert_eq!(req.bounds(), (base, base + 60000.min(base / 10)));
    }
    let unchanged = supervisor::response("latest.qsu", 304, vec![]);
    assert_eq!(unchanged, Ok(None));
    for (name, code, body) in [
        ("latest.qsu", 304, vec![1]),
        ("blocks/x.qsb", 304, vec![]),
        ("latest.qsu", 503, vec![]),
    ] {
        assert!(supervisor::response(name, code, body).is_err());
    }
    clock.finish(unchanged.is_ok(), t);
    let req = clock.request().unwrap();
    assert_eq!(req.failures, 0);
    clock.apply(req, Err("bad plan".into()), t);
    clock.network(false);
    clock.network(true);
    assert!(clock.invalid && clock.request().is_none() && !clock.take_due(t));
    clock.select(Some(604800));
    clock.finish(false, t);
    assert_eq!(clock.request().unwrap().bounds(), (604800000, 604860000));
}

#[test]
fn legacy_launcher_rearms_once_without_losing_the_success_time() {
    let root = std::env::temp_dir().join(format!("wd-schedule-{}", uuid::Uuid::new_v4()));
    image::folder(&root).unwrap();
    let file = root.join("last-check");
    let last = 1_800_000_000;
    let now = last + 4 * 3600;
    image::commit(&file, last.to_string().as_bytes()).unwrap();
    let poll = |timer: &mut schedule::LegacyTimer, hours: u32, enabled: bool| {
        let mut p = json!({"enabled":enabled,"hours":hours});
        timer.apply(&mut p, &root, now);
        p["enabled"] == true
    };
    let mut timer = schedule::LegacyTimer::default();
    assert!(!poll(&mut timer, 5, true));
    assert!(!poll(&mut timer, 1, false));
    assert!(file.exists());
    // Shortening to three hours expires the old timer immediately.
    assert!(!poll(&mut timer, 3, true));
    assert!(!file.exists());
    assert_eq!(schedule::last_check(&root), Some(last));
    // An intervening restart or a longer interval must not lose the cooldown.
    let mut timer = schedule::LegacyTimer::default();
    assert!(!poll(&mut timer, 24, true));
    assert!(poll(&mut timer, 3, true));
    timer.reset();
    assert!(poll(&mut timer, 3, true)); // leave failure backoff to the launcher
    image::commit(&file, now.to_string().as_bytes()).unwrap();
    timer.reset();
    assert_eq!(schedule::last_check(&root), Some(now));
    assert!(!poll(&mut timer, 3, true));
    assert!(file.exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_component_slot_does_not_imply_update_consent() {
    assert!(!managed_session(false, true, true));
    assert!(!managed_session(false, false, false));
    assert!(managed_session(false, false, true));
    for grouped in [false, true] {
        assert!(managed_session(true, grouped, true));
    }
}

#[test]
fn incomplete_component_installs_cannot_revert_to_legacy_elevation() {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&dir).unwrap();
    assert!(!sets::layout(&dir));
    for name in [
        "component-lock.sig",
        "component-base.qsu",
        "qs-gate.exe",
        "component-policy.json",
    ] {
        let f = dir.join(name);
        std::fs::write(&f, []).unwrap();
        assert!(sets::layout(&dir));
        std::fs::remove_file(&f).unwrap();
    }
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn stopping_automatic_updates_does_not_revive_legacy_downloads() {
    let store = crate::core::store::Store::open_in_memory().unwrap();
    let choose = |v| {
        store
            .set_kv(CHOICE, Preference::read(&store).next(v))
            .unwrap()
    };
    assert_eq!(Preference::read(&store), Preference::Undecided);
    choose(false);
    assert!(allow_legacy_background(&store));
    choose(true);
    assert!(!allow_legacy_background(&store));
    choose(false);
    assert_eq!(Preference::read(&store), Preference::Paused);
    assert!(!allow_legacy_background(&store));
    choose(true);
    assert_eq!(Preference::read(&store), Preference::Active);
    store.set_kv(CHOICE, "??").unwrap();
    assert!(!allow_legacy_background(&store));
}

fn example() -> Value {
    json!({"format":"quietshift/native/1","version":2000008,"origin":2000008,
        "framework":"tauri","entry":"windeck.exe","os":"win32","arch":"x64",
        "entries":[["windeck.exe",{"size":131072,"sha256":"a".repeat(64),"blocks":[[131072,"b".repeat(64)]]}]]})
}

#[test]
fn wire_is_bound_to_channel_signature_and_serial() {
    let key = SigningKey::from_bytes(&[0x1f; 32]);
    let verify = |r: &[u8]| image::parse(r, "local.windeck.test", &key.verifying_key());
    let mut packet = signed(&key, "local.windeck.test", 2000008, &example());
    assert_eq!(verify(&packet).unwrap().version, 2000008);
    packet[24] ^= 1;
    assert!(verify(&packet).is_err());
    assert!(verify(&signed(&key, "other", 2000008, &example())).is_err());
    assert!(verify(&signed(&key, "local.windeck.test", 2000009, &example())).is_err());
    assert!(verify(&packet[..60]).is_err());
    assert!(verify(&vec![0; image::LIMIT + 1]).is_err());
}

#[test]
fn even_signed_data_must_describe_exactly_one_allowed_host() {
    let key = SigningKey::from_bytes(&[0x1f; 32]);
    let denied = |d: Value| {
        let raw = signed(
            &key,
            "local.windeck.test",
            d["version"].as_u64().unwrap(),
            &d,
        );
        assert!(image::parse(&raw, "local.windeck.test", &key.verifying_key()).is_err());
    };
    for (field, value) in [
        ("os", "linux"),
        ("arch", "arm64"),
        ("entry", "../windeck.exe"),
        ("entry", "WinDeck-0.2.7-x64-setup.exe"),
        ("framework", "electron"),
        ("args", "--open=toolbox"),
    ] {
        let mut d = example();
        d[field] = json!(value);
        denied(d);
    }
    let mut d = example();
    d["version"] = json!(1000035);
    d["origin"] = d["version"].clone();
    denied(d);
    let mut d = example();
    d["origin"] = json!(2);
    denied(d);
    let mut d = example();
    d["entries"][0][1]["sha256"] =
        json!("36112cf94f850919658ecd7ebfc564fd7a648893c798774936a2b7b3bd79aba9");
    denied(d);
    let mut d = example();
    d["entries"][0][0] = json!("other.exe");
    denied(d);
    let mut d = example();
    d["entries"][0][1]["blocks"][0][0] = json!(131071);
    denied(d);
    let mut d = example();
    d["entries"][0][1]["blocks"][0][1] = json!("../blocks");
    denied(d);
    let mut d = example();
    let first = d["entries"][0].clone();
    d["entries"].as_array_mut().unwrap().push(first);
    denied(d);
}

#[test]
fn signed_sequence_cannot_downgrade_or_reuse_the_same_version() {
    for v in ["0.0.0", "0.2.6", "0.2.7", "15.312.55"] {
        assert_eq!(image::display(image::serial(v).unwrap()), v);
    }
    for v in [
        "0.2.07",
        "0.2.-1",
        "0.2.6-beta",
        "1.2",
        "1.0.0.1",
        "0.1000000.1",
        "9999.0.1",
    ] {
        assert!(image::serial(v).is_err());
    }
    let current = serial().max(image::serial("0.2.7").unwrap());
    assert!(!supervisor::eligible(
        image::serial("0.2.6").unwrap(),
        current
    ));
    assert!(!supervisor::eligible(current, current));
    assert!(supervisor::eligible(current + 1, current));
}

#[test]
fn desktop_transport_requires_bounded_complete_lines() {
    assert_eq!(
        read_line(&mut Cursor::new(b"\n{\"id\":1}\n")).unwrap()["id"],
        1
    );
    for bytes in [
        vec![],
        b"{}".to_vec(),
        vec![b' '; LIMIT + 2],
        b"oops\n".to_vec(),
    ] {
        assert!(read_line(&mut Cursor::new(bytes)).is_err());
    }
}

#[test]
fn only_retired_content_is_pruned_after_confirmation() {
    let root = std::env::temp_dir().join(format!("wd-qs-{}", uuid::Uuid::new_v4()));
    let blocks = root.join("blocks");
    image::folder(&root).unwrap();
    image::folder(&blocks).unwrap();
    let make = |version, name: &str, hashes: &[&str]| -> image::Image {
        let mut data = example();
        data["version"] = json!(version);
        data["entries"][0][1]["sha256"] = json!(name.repeat(64));
        data["entries"][0][1]["blocks"] = json!(hashes
            .iter()
            .map(|h| (131072, h.repeat(64)))
            .collect::<Vec<_>>());
        serde_json::from_value(data).unwrap()
    };
    let a = make(1, "a", &["1", "2", "3"]);
    let b = make(2, "b", &["2"]);
    let c = make(3, "c", &["3", "4"]);
    for item in [&a, &b, &c] {
        let file = item.path(&root);
        image::folder(file.parent().unwrap()).unwrap();
        std::fs::write(file, b"fixture").unwrap();
    }
    let unrelated = a.path(&root).with_file_name("notes.txt");
    std::fs::write(&unrelated, b"user file").unwrap();
    let block = |h: &str| blocks.join(format!("{}.qsb", h.repeat(64)));
    for name in ["1", "2", "3", "4", "5"] {
        std::fs::write(block(name), b"fixture").unwrap();
    }
    a.retire(&root, [&b, &c]);
    assert!(!a.path(&root).exists() && !block("1").exists());
    assert!(b.path(&root).exists() && c.path(&root).exists() && unrelated.exists());
    assert!(["2", "3", "4", "5"].iter().all(|s| block(s).exists()));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn unrelated_system_signature_and_unsigned_test_binary_are_not_publishers() {
    assert!(!publisher::verify(&std::env::current_exe().unwrap()));
    let system = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join("System32")
        .join("cmd.exe");
    assert!(system.is_file());
    assert!(!publisher::verify(&system));
}

/// A maintainer supplies an offline, release-signed pair of manifests. This
/// probe never runs setup, issues an elevation request or opens a real profile.
#[test]
#[ignore = "requires the signed local distribution folder in WINDECK_SIGNED_FEED"]
fn signed_migration_stops_before_elevation() {
    use super::native::migration::{migrate, Migration, Policy};
    let feed = PathBuf::from(std::env::var_os("WINDECK_SIGNED_FEED").unwrap());
    let dir = std::env::temp_dir().join(format!("wd-migrate-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&dir).unwrap();
    // Check actual access rights without creating, replacing or launching
    // anything in the installation root. A user-owned directory must fail.
    assert!(!sets::protected(&dir));
    if platform::standard() {
        assert!(sets::protected(std::path::Path::new(r"C:\Program Files")));
    }
    let (id, key) = image::authority().unwrap();
    assert_eq!(id, "local.windeck.desktop");
    let group = image::read(&feed.join("components.qsu"), 16 << 20).unwrap();
    let doc = sets::receipt(&group, serial()).unwrap();
    let setup = &doc["image"]["entries"][2];
    assert_eq!(setup[0], "setup.exe");
    let old = image::decode(&image::read(&feed.join("latest.qsu"), image::LIMIT).unwrap()).unwrap();
    assert!(old.version <= serial());
    old.stage(
        &dir,
        |name, limit| image::read(&feed.join(name), limit),
        || true,
    )
    .unwrap();
    let _held = old.lock_host(&dir).unwrap();
    let policy = |retry| Policy {
        id: &id,
        key: &key,
        minimum: old.version,
        home: &dir,
        retry,
    };
    let run = |ready, retry, corrupt| {
        migrate(
            policy(retry),
            |name, limit| {
                let mut bytes = image::read(&feed.join(name), limit).map_err(io::Error::other)?;
                if corrupt && name.starts_with("blocks/") {
                    bytes[0] ^= 1;
                }
                Ok(bytes)
            },
            |path, seq, hash| {
                assert_eq!(seq, serial());
                assert_eq!(hash, setup[1]["sha256"]);
                assert!(upgrade::verified_setup(path, seq, hash));
                assert!(!upgrade::verified_setup(path, seq + 1, hash));
                Ok(true)
            },
            || ready,
            |path, _, _| {
                assert!(ready);
                assert!(std::fs::OpenOptions::new().write(true).open(path).is_err());
                Ok(false)
            },
        )
    };
    assert!(run(true, false, true).is_err());
    assert_eq!(run(false, false, false).unwrap(), Migration::Deferred);
    assert!(!dir.join("migration.requested").exists());
    assert_eq!(run(true, false, false).unwrap(), Migration::Declined);
    assert_eq!(
        migrate(
            policy(false),
            |_, _| panic!("automatic retry"),
            |_, _, _| unreachable!(),
            || unreachable!(),
            |_, _, _| unreachable!()
        )
        .unwrap(),
        Migration::Declined
    );
    assert_eq!(run(true, true, false).unwrap(), Migration::Declined);
    assert!(!dir.join("migration.installed").exists());
    assert!(std::fs::read_dir(&dir).unwrap().all(|e| !e
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with("stage-")));
    println!(
        "Verified legacy host and {} setup bytes from {} signed blocks before authorization",
        setup[1]["size"],
        setup[1]["blocks"].as_array().unwrap().len()
    );
    drop(_held);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn revoked_policy_or_damaged_block_cannot_create_a_host() {
    let root = std::env::temp_dir().join(format!("wd-qs-{}", uuid::Uuid::new_v4()));
    image::folder(&root).unwrap();
    let doc: image::Image = serde_json::from_value(example()).unwrap();
    let mut requests = 0;
    assert!(doc
        .stage(&root, |_, _| panic!("disabled must not fetch"), || false)
        .is_err());
    assert!(doc
        .stage(
            &root,
            |_, n| {
                requests += 1;
                Ok(vec![1; n])
            },
            || true
        )
        .is_err());
    assert_eq!(requests, 1);
    assert!(!doc.path(&root).exists());
    assert_eq!(std::fs::read_dir(root.join("blocks")).unwrap().count(), 0);
    std::fs::remove_dir_all(root).unwrap();
}
