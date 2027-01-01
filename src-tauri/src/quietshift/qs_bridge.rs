//! Native Auto worker, adapted from Hukerr/QuietShift auto/native/quietshift.rs (MIT).
//! Only the installed, signed, non-elevated supervisor calls this module. Neither
//! the application feed nor the replaceable WebView host selects a runtime.
use super::{image, platform, trace};
use crate::core::{updater, win_util};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use windows::Win32::{Foundation::HANDLE, System::JobObjects::*};

const LOCK: &str = include_str!(concat!(env!("OUT_DIR"), "/bridge.lock.json"));
const BUNDLED: &str = env!("WINDECK_QS_BUNDLED");
const MAX_OUTPUT: u64 = 8192;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Failure {
    Unavailable,
    Rejected,
}
use Failure::*;
type Check<T> = std::result::Result<T, Failure>;

pub(super) fn installed() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    if !exe.is_absolute() || exe.starts_with(super::cache_path()) {
        return None;
    }
    Some(exe.parent()?.join("qs-bridge"))
}

// Check all installed sources, including the immutable trust root, before
// starting Node. Reject unlisted files (including DLLs) and reparse points.
// Keep deny-write/delete file handles open until the child has exited.
pub(super) fn verify(dir: &Path) -> Option<Vec<File>> {
    if !dir.is_absolute() {
        return None;
    }
    image::plain(dir).ok()?;
    let mut expected: BTreeMap<String, String> = serde_json::from_str(LOCK).ok()?;
    #[cfg(feature = "quietshift-local")]
    {
        // Only an isolated acceptance build can use a disposable local source.
        let root = super::local_root();
        if dir != root.join("qs-bridge") {
            return None;
        }
        let trusted = image::read(&root.join("sdk-test-trust.json"), 4096).ok()?;
        let trust: Value = serde_json::from_slice(&trusted).ok()?;
        if Path::new(trust["source"].as_str()?) != root.join("auto-v1.qsu") {
            return None;
        }
        if dir.join("local.cjs").exists() {
            expected.insert(
                "local.cjs".into(),
                image::digest(include_bytes!(
                    "../../../tests/quietshift-components-local.cjs"
                )),
            );
        }
        expected.insert("bootstrap/trust.json".into(), image::digest(&trusted));
        expected.insert(
            "quietshift.auto.json".into(),
            image::digest(image::CONFIG.as_bytes()),
        );
    }
    let grouped = dir.join("component-base.qsu").try_exists().ok()?;
    if grouped {
        super::sets::verify_seed(dir).ok()?;
    }
    let mut files = Vec::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(parent) = pending.pop() {
        for item in fs::read_dir(parent).ok()? {
            let file = item.ok()?.path();
            image::plain(&file).ok()?;
            let name = file.strip_prefix(dir).ok()?.to_str()?.replace('\\', "/");
            if grouped && matches!(name.as_str(), "component-base.blocks" | "component-machine") {
                if !file.is_dir() {
                    return None;
                }
                continue;
            }
            if grouped
                && matches!(
                    name.as_str(),
                    "component-policy.json"
                        | "component-base.qsu"
                        | "qs-gate.exe"
                        | "component-lock.sig"
                )
            {
                files.push(
                    OpenOptions::new()
                        .read(true)
                        .share_mode(1)
                        .open(&file)
                        .ok()?,
                );
                continue;
            }
            if file.is_dir() {
                let prefix = format!("{name}/");
                if !expected.keys().any(|key| key.starts_with(&prefix)) {
                    return None;
                }
                pending.push(file);
                continue;
            }
            let hash = expected.remove(&name)?;
            let guard = OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(&file)
                .ok()?;
            let info = guard.metadata().ok()?;
            let max = if name == "runtime/node.exe" {
                128 << 20
            } else {
                1 << 20
            };
            if !info.is_file() || info.len() > max || updater::sha256_file_hex(&file).ok()? != hash
            {
                return None;
            }
            files.push(guard);
        }
    }
    expected.is_empty().then_some(files)
}

// A probe spawned by Node must not outlive the timeout or the supervisor.
pub(super) fn bind(child: &Child) -> windows::core::Result<OwnedHandle> {
    unsafe {
        let job = CreateJobObjectW(None, None)?;
        let owner = OwnedHandle::from_raw_handle(job.0);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&limits as *const _ as *const std::ffi::c_void).cast(),
            std::mem::size_of_val(&limits) as u32,
        )?;
        AssignProcessToJobObject(job, HANDLE(child.as_raw_handle()))?;
        Ok(owner)
    }
}

fn permitted(token: &AtomicBool) -> bool {
    token.load(Ordering::Acquire)
        && platform::standard()
        && win_util::current_session_id().is_some_and(|id| id != 0)
}

fn invoke(args: &[&str], raw: &[u8], token: &AtomicBool) -> Check<Value> {
    if !permitted(token) || raw.len() > image::LIMIT {
        return Err(Unavailable);
    }
    let dir = installed().ok_or(Unavailable)?;
    let _files = verify(&dir).ok_or(Unavailable)?;
    let mut command = Command::new(dir.join("runtime/node.exe"));
    command
        .current_dir(&dir)
        .arg("--no-global-search-paths")
        .arg(dir.join("start.cjs"))
        .args(args)
        .creation_flags(0x08000000)
        .env_clear()
        .env("QUIETSHIFT_NO_PROMPT", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for name in [
        "SystemRoot",
        "SystemDrive",
        "USERPROFILE",
        "TEMP",
        "TMP",
        "LANG",
    ] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    // Never let an absent profile redirect a cache to a service or another user.
    #[cfg(not(feature = "quietshift-local"))]
    let profile = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(Unavailable)?);
    #[cfg(feature = "quietshift-local")]
    let profile = super::local_root().join("profile");
    if !profile.is_absolute() || image::plain(&profile).is_err() || !permitted(token) {
        return Err(Unavailable);
    }
    command.env("LOCALAPPDATA", profile);
    let mut child = command.spawn().map_err(|_| Unavailable)?;
    let job = bind(&child).map_err(|_| {
        let _ = child.kill();
        let _ = child.wait();
        Unavailable
    })?;
    let mut input = child.stdin.take().ok_or(Unavailable)?;
    let output = child.stdout.take().ok_or(Unavailable)?;
    let bytes = raw.to_owned();
    let writer = std::thread::spawn(move || input.write_all(&bytes));
    // Drain concurrently: the Windows pipe can be smaller than the response.
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        output
            .take(MAX_OUTPUT + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if token.load(Ordering::Acquire) && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(40));
            }
            _ => {
                drop(job);
                let _ = child.kill();
                let _ = child.wait();
                return Err(Unavailable);
            }
        }
    };
    drop(job);
    // A running verifier explicitly rejecting an offer cannot be treated as
    // a missing installation. Never fall back on disagreement or malformed data.
    if !status.success() {
        return Err(Rejected);
    }
    writer.join().ok().and_then(Result::ok).ok_or(Unavailable)?;
    let bytes = reader.join().ok().and_then(Result::ok).ok_or(Unavailable)?;
    if bytes.len() > MAX_OUTPUT as usize {
        return Err(Rejected);
    }
    serde_json::from_slice(&bytes).map_err(|_| Rejected)
}

// WinDeck SQLite owns the UI choice and backup. Mirror an edit once, or a
// different saved value on the first migration. Never schedule the reply to
// "checks <value>" itself. Only "checks plan" supplies a delay.
fn plan_interval(v: &Value) -> Option<u64> {
    let choice = v["choice"].as_str()?;
    let ms = match choice {
        "default" => u64::from(crate::core::types::DEFAULT_UPDATE_SECONDS) * 1000,
        "off" => 0,
        text if text.is_ascii() && (2..=7).contains(&text.len()) && !text.starts_with('0') => {
            let (digits, unit) = text.split_at(text.len() - 1);
            if !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            digits.parse::<u64>().ok()?
                * match unit {
                    "s" => 1000,
                    "m" => 60000,
                    "h" => 3600000,
                    _ => return None,
                }
        }
        _ => return None,
    };
    (v["defaultInterval"] == "15m"
        && v["intervalMs"] == ms
        && v["enabled"] == (ms != 0)
        && ms <= 604_800_000)
        .then_some(ms)
}

fn checked_delay(req: super::schedule::Request, row: &Value) -> super::Result<Option<Duration>> {
    super::require(plan_interval(row) == Some(u64::from(req.seconds) * 1000))?;
    match row.get("delayMs") {
        Some(Value::Null) if req.seconds == 0 => Ok(None),
        Some(v) if req.seconds != 0 => {
            let ms = v.as_u64().ok_or("invalid QuietShift delay")?;
            let (lo, hi) = req.bounds();
            super::require((lo..=hi).contains(&ms))?;
            Ok(Some(Duration::from_millis(ms)))
        }
        _ => Err("invalid QuietShift clock".into()),
    }
}

pub(super) fn plan_checks(
    req: super::schedule::Request,
    token: &AtomicBool,
) -> super::Result<Option<Duration>> {
    use super::schedule::Sync;
    super::require(permitted(token))?;
    let dir = installed().ok_or("no launcher")?;
    // Only a single-file distribution may use the equivalent Rust timer.
    // Never turn a broken installation or unreadable preference into permission.
    if !dir.try_exists().map_err(super::err)? {
        super::require(updater::detect_install_mode() == "portable")?;
        return Ok(req.portable());
    }
    let read = || {
        invoke(
            &[
                "checks",
                "plan",
                &req.failures.to_string(),
                req.event.name(),
            ],
            &[],
            token,
        )
        .map_err(|_| "QuietShift plan unavailable")
    };
    let choice = if req.seconds == 0 {
        "off".to_string()
    } else {
        format!("{}s", req.seconds)
    };
    if req.sync != Sync::Edit {
        let row = read()?;
        let actual = plan_interval(&row).ok_or("invalid QuietShift interval")?;
        if req.sync != Sync::Initial || actual == u64::from(req.seconds) * 1000 {
            return checked_delay(req, &row);
        }
    }
    let saved =
        invoke(&["checks", &choice], &[], token).map_err(|_| "QuietShift interval not saved")?;
    super::require(
        saved["choice"] == choice
            && saved.get("delayMs").is_none()
            && plan_interval(&saved) == Some(u64::from(req.seconds) * 1000),
    )?;
    checked_delay(req, &read()?)
}

fn version(value: &Value) -> Option<&str> {
    let s = value.as_str()?;
    (s == BUNDLED
        || (s.split('.').next() == BUNDLED.split('.').next()
            && s.split('.').all(|p| p.len() <= 4)
            && image::serial(s).is_ok()
            && image::serial(s).ok()? > image::serial(BUNDLED).ok()?))
    .then_some(s)
}

// Only fixed result codes and canonical version numbers enter local diagnostics.
fn record(root: &Path, file: &str, outcome: &str, active: Option<&str>) {
    let report = json!({"time":chrono::Utc::now().timestamp(), "result":outcome,"active":active});
    trace(&format!("{file} {report}"));
    // The first installed-plan probe runs before either downloader creates
    // the cache. Keep its failure observable even on an empty profile.
    let _ = image::folder(root)
        .and_then(|_| image::commit(&root.join(file), report.to_string().as_bytes()));
}

// SDK scheduling is an installation policy. It never consumes the app's
// settings, the output of "checks plan", or a value from the WebView.
fn checked_sdk_plan(row: &Value) -> Check<Option<Duration>> {
    match (
        row["format"].as_str(),
        row["enabled"].as_bool(),
        row["intervalMs"].as_u64(),
    ) {
        (Some("quietshift/sdk-plan/1"), Some(false), Some(0)) => Ok(None),
        (Some("quietshift/sdk-plan/1"), Some(true), Some(ms @ 1_000..=604_800_000)) => {
            Ok(Some(Duration::from_millis(ms)))
        }
        _ => Err(Rejected),
    }
}

pub(super) fn sdk_plan(root: &Path, token: &AtomicBool) -> Option<Duration> {
    // Single-file portable entries have no SDK installation.
    if installed().is_some_and(|dir| matches!(dir.try_exists(), Ok(false))) {
        return None;
    }
    match invoke(&["native", "--sdk-plan"], &[], token).and_then(|v| checked_sdk_plan(&v)) {
        Ok(plan) => plan,
        Err(err) => {
            let result = if err == Unavailable {
                "unavailable"
            } else {
                "invalid-plan"
            };
            record(root, "sdk-check.json", result, None);
            None
        }
    }
}

pub(super) fn refresh_sdk(root: &Path, token: &AtomicBool) -> bool {
    let response = invoke(&["sdk", "check"], &[], token);
    let (result, active) = match &response {
        Ok(s)
            if s["policy"] == "compatible"
                && s["enabled"] == true
                && s["bundled"] == BUNDLED
                && version(&s["active"]).is_some() =>
        {
            ("checked", version(&s["active"]))
        }
        Err(Unavailable) => ("unavailable", None),
        _ => ("failed", None),
    };
    record(root, "sdk-check.json", result, active);
    active.is_some()
}

fn compare<'a>(v: &'a Value, current: u64, raw: &[u8], doc: &image::Image) -> Check<&'a str> {
    let (entry, size, hash) = doc.entry_info();
    let status = if doc.version > current {
        "available"
    } else {
        "unchanged"
    };
    let cfg: Value = serde_json::from_str(image::CONFIG).map_err(|_| Rejected)?;
    if v["format"] != "quietshift/offer/1"
        || v["id"] != cfg["id"]
        || v["digest"] != image::digest(raw)
        || v["status"] != status
        || v["version"] != doc.version
        || v["tag"] != format!("v{}", image::display(doc.version))
        || v["entry"] != entry
        || v["resources"] != 1
        || v["size"] != size
        || v["sha256"] != hash
    {
        return Err(Rejected);
    }
    version(&v["sdk"]).ok_or(Rejected)
}

pub(super) fn inspect(
    root: &Path,
    current: u64,
    raw: &[u8],
    doc: &image::Image,
    token: &AtomicBool,
) -> super::Result<()> {
    let tag = format!("v{}", image::display(current));
    let result = invoke(&["native", &tag, "--stdin", "--cached-sdk"], raw, token);
    let (code, active) = match result
        .as_ref()
        .map_err(|e| *e)
        .and_then(|v| compare(v, current, raw, doc))
    {
        Ok(sdk) => ("matched", Some(sdk)),
        Err(Unavailable) => ("unavailable", None),
        Err(Rejected) => {
            record(root, "sdk-inspect.json", "rejected", None);
            return Err("QuietShift offer rejected".into());
        }
    };
    record(root, "sdk-inspect.json", code, active);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_bytes_and_all_offer_fields_must_match() {
        let cfg: Value = serde_json::from_str(image::CONFIG).unwrap();
        let hash = "a".repeat(64);
        let doc: image::Image = serde_json::from_value(json!({
            "format":"quietshift/native/1","version":2000012,"origin":2000012,
            "framework":"tauri","entry":"windeck.exe","os":"win32","arch":"x64",
            "entries":[["windeck.exe",{"size":131072,"sha256":hash,"blocks":[[131072,hash]]}]]
        }))
        .unwrap();
        let bytes = b"original signed bytes";
        let mut offer = json!({"format":"quietshift/offer/1","id":cfg["id"],"version":2000012,
            "tag":"v0.2.11","size":131072,"sha256":hash,"resources":1,"entry":"windeck.exe",
            "digest":image::digest(bytes),"sdk":BUNDLED,"status":"available"});
        let check = |v: &Value| compare(v, 2000011, bytes, &doc).map(|_| ());
        assert!(check(&offer).is_ok());
        assert!(compare(&offer, 2000011, b"other", &doc).is_err());
        for key in offer.as_object().unwrap().keys() {
            let mut changed = offer.clone();
            changed[key] = Value::Null;
            assert_eq!(check(&changed), Err(Rejected), "{key}");
        }
        for sdk in [
            "",
            "1.0.0-rc.5",
            "1.2.0-rc.6",
            "2.0.0",
            "1.0.01",
            "1.10000.1",
        ] {
            offer["sdk"] = sdk.into();
            assert_eq!(check(&offer), Err(Rejected));
        }
        offer["sdk"] = BUNDLED.into();
        offer["status"] = "unchanged".into();
        assert_eq!(check(&offer), Err(Rejected));
        assert_eq!(compare(&offer, 2000012, bytes, &doc), Ok(BUNDLED));
        assert_eq!(compare(&offer, 2000013, bytes, &doc), Ok(BUNDLED));
    }

    #[test]
    fn only_a_valid_matching_plan_can_start_a_clock() {
        let mut c = super::super::schedule::Clock::new(true);
        c.select(Some(60));
        let req = c.request().unwrap();
        let mut plan = json!({"choice":"60s","intervalMs":60000,"defaultInterval":"15m","enabled":true,"delayMs":0});
        assert_eq!(checked_delay(req, &plan), Ok(Some(Duration::ZERO)));
        for k in [
            "choice",
            "intervalMs",
            "defaultInterval",
            "enabled",
            "delayMs",
        ] {
            let mut bad = plan.clone();
            bad.as_object_mut().unwrap().remove(k);
            assert!(checked_delay(req, &bad).is_err());
        }
        for v in [json!(2001), json!(-1), json!(false), Value::Null] {
            plan["delayMs"] = v;
            assert!(checked_delay(req, &plan).is_err());
        }
        c.select(Some(0));
        let off = c.request().unwrap();
        let row = json!({"choice":"off","intervalMs":0,"defaultInterval":"15m","enabled":false,"delayMs":null});
        assert_eq!(checked_delay(off, &row), Ok(None));
        assert!(checked_delay(req, &row).is_err());
    }

    #[test]
    fn failed_first_plan_records_only_a_local_diagnostic() {
        let root = std::env::temp_dir().join(format!("wd-sdk-{}", uuid::Uuid::new_v4()));
        record(&root, "sdk-check.json", "invalid-plan", None);
        let raw = image::read(&root.join("sdk-check.json"), 1024).unwrap();
        let row: Value = serde_json::from_slice(&raw).unwrap();
        assert_eq!(row["result"], "invalid-plan");
        assert!(row["active"].is_null());
        assert!(!root.join("last-check").exists());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn sdk_plan_requires_the_installed_handshake_and_integer_milliseconds() {
        let row = |enabled: bool, ms: u64| {
            json!({
                "format":"quietshift/sdk-plan/1", "enabled":enabled, "intervalMs":ms
            })
        };
        assert_eq!(checked_sdk_plan(&row(false, 0)), Ok(None));
        for ms in [1_000, 1_234, 3_600_000, 604_800_000] {
            assert_eq!(
                checked_sdk_plan(&row(true, ms)),
                Ok(Some(Duration::from_millis(ms)))
            );
        }
        for invalid in [
            row(true, 0),
            row(false, 1_000),
            row(true, 999),
            row(true, 604_800_001),
        ] {
            assert_eq!(checked_sdk_plan(&invalid), Err(Rejected));
        }
        for (key, value) in [
            ("format", json!("quietshift/sdk-plan/2")),
            ("enabled", json!(1)),
            ("intervalMs", json!("1000")),
            ("intervalMs", json!(1000.5)),
            ("intervalMs", json!(-1000)),
        ] {
            let mut plan = row(true, 1000);
            plan[key] = value;
            assert_eq!(checked_sdk_plan(&plan), Err(Rejected));
            plan.as_object_mut().unwrap().remove(key);
            assert_eq!(checked_sdk_plan(&plan), Err(Rejected));
        }
    }

    #[test]
    fn sdk_clock_and_authority_are_separate() {
        assert!(!permitted(&AtomicBool::new(false)));
        assert_eq!(
            invoke(&["sdk", "check"], &[], &AtomicBool::new(false)),
            Err(Unavailable)
        );
        let pkg: Value =
            serde_json::from_str(include_str!("../../../vendor/quietshift-auto/package.json"))
                .unwrap();
        assert!(
            image::serial(BUNDLED).unwrap()
                >= image::serial(pkg["version"].as_str().unwrap()).unwrap()
        );
        let config: Value = serde_json::from_str(image::CONFIG).unwrap();
        assert_eq!(config["sdk"], "compatible");
        assert_eq!(config["checkInterval"], "15m");
        let lock: BTreeMap<String, String> = serde_json::from_str(LOCK).unwrap();
        for path in [
            "start.cjs",
            "bootstrap/trust.json",
            "bootstrap/policy.cjs",
            "bootstrap/clock.cjs",
            "bootstrap/sdk-clock.cjs",
            "runtime/node.exe",
            "runtime/LICENSE",
            "sdk/quietshift-native/image.cjs",
            "diagnostics/journal.cjs",
            "quietshift.auto.json",
        ] {
            assert!(lock.contains_key(path));
        }
    }
}
