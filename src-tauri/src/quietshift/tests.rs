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
        let period = schedule::period(&json!({"hours":h}));
        assert_eq!(period, h * 3600);
        let due = last + period as i64;
        assert_eq!(schedule::remaining(period, Some(last), due - 1), 1);
        assert_eq!(schedule::remaining(period, Some(last), due), 0);
        assert_eq!(schedule::remaining(period, Some(last), due + 1), 0);
        assert_eq!(schedule::remaining(period, None, last), 0);
        assert_eq!(schedule::remaining(period, Some(last), last - 1), 0);
    }
    assert_eq!(schedule::period(&json!({})), 24 * 3600);
    assert_eq!(schedule::period(&json!({"hours":0})), 3600);
    assert_eq!(schedule::period(&json!({"hours":999})), 168 * 3600);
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
