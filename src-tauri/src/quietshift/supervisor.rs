//! Native Auto supervisor for WinDeck. The supervisor holds the singleton for
//! the lifetime of both slots. Snapshot contents are never written to disk.
use super::{peer::Peer, *};
use std::{
    fs,
    path::Path,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};
use tauri::RunEvent;
type Wake = Option<String>;
const TRIAL: &str = "trial.qsu";
const CURRENT: &str = "current.qsu";
const PREVIOUS: &str = "previous.qsu";
const INTERVAL: u64 = if cfg!(feature = "quietshift-local") {
    2
} else {
    24 * 3600
};

pub fn run(args: &[String]) {
    let initial = json!({"initial":true,"open":crate::extract_open_arg(args),"state":null,
        "bounds": if args.iter().any(|a|a=="--minimized"){Value::Null}else{json!({"visible":true,"focus":true})}});
    let (tx, rx) = mpsc::channel();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(move |_, argv, _| {
            let _ = tx.send(crate::extract_open_arg(&argv));
        }))
        .build(context())
        .expect("WinDeck supervisor");
    let handle = app.handle().clone();
    std::thread::spawn(move || {
        let result = serve(initial, rx);
        if let Err(e) = &result {
            trace(&format!("supervisor error {e}"));
        }
        handle.exit(if result.is_ok() { 0 } else { 70 });
    });
    app.run(|_, event| {
        if let RunEvent::ExitRequested {
            api, code: None, ..
        } = event
        {
            api.prevent_exit();
        }
    });
}

fn cached(root: &Path, slot: &str) -> Option<(u64, Vec<u8>)> {
    let raw = image::read(&root.join(slot), image::LIMIT).ok()?;
    let doc = image::decode(&raw).ok()?;
    (doc.version > serial()).then_some((doc.version, raw))
}
fn fetch(name: &str, max: usize) -> Result<Vec<u8>> {
    #[cfg(feature = "quietshift-local")]
    {
        image::read(&local_root().join("feed").join(name), max)
    }
    #[cfg(not(feature = "quietshift-local"))]
    {
        let path = format!("/Hukerr/windeck/quietshift-updates/{name}");
        let (status, data) = crate::core::updater::winhttp_io::get_bytes(
            "raw.githubusercontent.com",
            443,
            &path,
            "Accept-Encoding: identity\r\nCache-Control: no-cache\r\n",
            max,
            15000,
        )
        .map_err(err)?;
        require(status == 200)?;
        Ok(data)
    }
}
pub(super) fn eligible(version: u64, floor: u64) -> bool {
    version > floor && version > serial()
}
fn download(root: &Path, floor: u64, allowed: Arc<AtomicBool>) -> Result<Option<Vec<u8>>> {
    let enabled = || allowed.load(Ordering::Acquire) && platform::standard();
    require(enabled())?;
    let raw = fetch("latest.qsu", image::LIMIT)?;
    let doc = image::decode(&raw)?;
    if !eligible(doc.version, floor) {
        return Ok(None);
    }
    doc.stage(root, fetch, enabled)?;
    require(enabled())?;
    Ok(Some(raw))
}
fn launch(root: &Path, source: Option<&[u8]>, saved: Value) -> Result<Peer> {
    let mut peer = Peer::start(root, source)?;
    peer.ok("restore", saved.clone())?;
    peer.activate(saved)?;
    Ok(peer)
}
fn user_quit(p: &Peer) -> bool {
    p.quit.load(Ordering::Acquire)
}
fn forward(peer: &mut Peer, rx: &mpsc::Receiver<Wake>) {
    for route in rx.try_iter() {
        platform::allow_focus(peer.pid());
        let _ = peer.ok("wake", json!(route));
    }
}
fn backup(root: &Path) -> Result<()> {
    use rusqlite::{Connection, DatabaseName, OpenFlags};
    // Never copy a live WAL database or undo user changes on rollback.
    let db = Connection::open_with_flags(
        crate::profile_dir().join("windeck.db"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(err)?;
    let tmp = root.join(format!("{}.sqlite", uuid::Uuid::new_v4()));
    let result = db
        .backup(DatabaseName::Main, &tmp, None)
        .map_err(err)
        .and_then(|_| fs::rename(&tmp, root.join("before-switch.sqlite")).map_err(err));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn handover(
    old: &mut Peer,
    next: &mut Peer,
    rx: &mpsc::Receiver<Wake>,
    root: &Path,
    raw: &[u8],
) -> Result<Value> {
    old.phase("waiting");
    loop {
        forward(old, rx);
        require(
            old.alive() && next.alive() && old.consent.load(Ordering::Acquire) && !user_quit(old),
        )?;
        let saved = old.call("snapshot", Value::Null)?;
        if saved["busy"] == true {
            std::thread::sleep(Duration::from_millis(250));
            continue;
        }
        next.ok("restore", saved.clone())?;
        if old.call("snapshot", Value::Null)? != saved {
            continue;
        }
        backup(root)?;
        let check = old.call("snapshot", json!({"afterFocus":true}))?;
        if check != saved {
            old.ok("resume", Value::Null)?;
            continue;
        }
        require(old.consent.load(Ordering::Acquire) && !user_quit(old) && next.alive())?;
        // Closing the app while waiting is not a failed trial. Only persist
        // the probation record at the actual ownership boundary.
        image::commit(&root.join(TRIAL), raw)?;
        trace("switching");
        *old.checkpoint.lock() = saved.clone();
        *next.checkpoint.lock() = saved.clone();
        old.ok("handover", json!(next.pid()))?;
        require(old.wait(7000))?;
        return Ok(saved);
    }
}

fn record_check(root: &Path) {
    let _ = image::commit(
        &root.join("last-check"),
        chrono::Utc::now().timestamp().to_string().as_bytes(),
    );
}

fn observe(p: &mut Peer, rx: &mpsc::Receiver<Wake>) -> Result<()> {
    p.phase("observing");
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(450));
        if user_quit(p) {
            return Ok(());
        }
        forward(p, rx);
        p.ok("health", Value::Null)?;
    }
    Ok(())
}

fn serve(initial: Value, rx: mpsc::Receiver<Wake>) -> Result<()> {
    let root = cache_path();
    // If the pointer itself is damaged prefer a previously confirmed host.
    // Never promote an unconfirmed trial on boot.
    let current = cached(&root, CURRENT).or_else(|| cached(&root, PREVIOUS));
    let trial = cached(&root, TRIAL);
    let mut floor = serial()
        .max(current.as_ref().map_or(0, |v| v.0))
        .max(trial.as_ref().map_or(0, |v| v.0));
    let mut active_raw = current.map(|(_, r)| r);
    let mut active = match launch(&root, active_raw.as_deref(), initial.clone()) {
        Ok(peer) => peer,
        Err(e) if active_raw.is_some() => {
            trace(&format!("cold recovery {e}"));
            // Read-only or full storage must not prevent emergency recovery.
            let _ = image::commit(&root.join(TRIAL), active_raw.as_ref().unwrap());
            let mut fallback = None;
            if let Some((v, bytes)) = cached(&root, PREVIOUS) {
                if v < floor {
                    if let Ok(p) = launch(&root, Some(&bytes), initial.clone()) {
                        let _ = image::commit(&root.join(CURRENT), &bytes);
                        fallback = Some((p, Some(bytes)));
                    }
                }
            }
            let (mut p, source) = match fallback {
                Some(f) => f,
                None => {
                    let p = launch(&root, None, initial)?;
                    let _ = fs::remove_file(root.join(CURRENT));
                    (p, None)
                }
            };
            active_raw = source;
            p.phase("rolledBack");
            p
        }
        Err(e) => return Err(e),
    };
    if active.version < floor {
        active.phase("rolledBack");
    }
    // A confirmed update also needs to survive its next offline cold boot.
    // Only a genuine early process death qualifies, never an explicit Quit.
    let mut cold_deadline = Instant::now() + Duration::from_secs(30);
    let mut check_cold = active_raw.is_some();
    let mut due = Instant::now();
    let mut failures = 0u32;
    let mut enabled = false;
    let mut interval = INTERVAL;
    let mut policy_due = Instant::now();
    let mut in_flight = None;
    let (tx, completed) = mpsc::channel();
    loop {
        if user_quit(&active) {
            active.wait(5000);
            return Ok(());
        }
        if !active.alive() {
            if !check_cold || Instant::now() >= cold_deadline || user_quit(&active) {
                return Ok(());
            }
            check_cold = false;
            let saved = active.checkpoint.lock().clone();
            if let Some(raw) = active_raw.take() {
                let _ = image::commit(&root.join(TRIAL), &raw);
            }
            let previous = cached(&root, PREVIOUS).filter(|(v, _)| *v < active.version);
            let restored = previous.and_then(|(_, raw)| {
                launch(&root, Some(&raw), saved.clone())
                    .ok()
                    .map(|p| (p, raw))
            });
            if let Some((p, raw)) = restored {
                let _ = image::commit(&root.join(CURRENT), &raw);
                active_raw = Some(raw);
                active = p;
            } else {
                let _ = fs::remove_file(root.join(CURRENT));
                active = launch(&root, None, saved)?;
            }
            active.phase("rolledBack");
            policy_due = Instant::now();
            continue;
        }
        forward(&mut active, &rx);
        if Instant::now() >= policy_due {
            let Ok(p) = active.call("policy", Value::Null) else {
                // Failure to read policy never authorizes a check or kills a
                // live user task. Recheck process state on the next pass.
                enabled = false;
                std::thread::sleep(Duration::from_millis(250));
                continue;
            };
            let on = p["enabled"] == true;
            let period = p["hours"].as_u64().unwrap_or(24).clamp(24, 168) * 3600;
            if on && (!enabled || (!cfg!(feature = "quietshift-local") && interval != period)) {
                if !cfg!(feature = "quietshift-local") {
                    interval = period;
                }
                let last = image::read(&root.join("last-check"), 32)
                    .ok()
                    .and_then(|v| String::from_utf8(v).ok())
                    .and_then(|v| v.parse::<i64>().ok())
                    .unwrap_or(0);
                let elapsed = chrono::Utc::now().timestamp().saturating_sub(last);
                due = Instant::now()
                    + Duration::from_secs(if elapsed >= 0 {
                        interval.saturating_sub(elapsed as u64)
                    } else {
                        0
                    });
            }
            enabled = on;
            policy_due = Instant::now()
                + Duration::from_secs(if cfg!(feature = "quietshift-local") {
                    1
                } else {
                    5
                });
        }
        if enabled
            && active.consent.load(Ordering::Acquire)
            && in_flight.is_none()
            && Instant::now() >= due
        {
            active.phase("checking");
            let sender = tx.clone();
            let dir = root.clone();
            let token = active.consent.clone();
            in_flight = Some(());
            std::thread::spawn(move || {
                let r = image::folder(&dir).and_then(|_| download(&dir, floor, token));
                let _ = sender.send(r);
            });
        }
        let result = match completed.recv_timeout(Duration::from_millis(150)) {
            Ok(v) => v,
            Err(_) => continue,
        };
        in_flight = None;
        if !active.consent.load(Ordering::Acquire) {
            continue;
        }
        let raw = match result {
            Err(e) => {
                trace(&format!("check error {e}"));
                active.phase("offline");
                due = Instant::now() + Duration::from_secs(interval.min(5 << failures.min(12)));
                failures += 1;
                continue;
            }
            Ok(result) => {
                failures = 0;
                due = Instant::now() + Duration::from_secs(interval);
                let Some(raw) = result else {
                    record_check(&root);
                    active.phase(if floor > active.version {
                        "rolledBack"
                    } else {
                        "idle"
                    });
                    continue;
                };
                raw
            }
        };
        let doc = image::decode(&raw)?;
        if !eligible(doc.version, floor) || !platform::standard() {
            continue;
        }
        let mut candidate = match Peer::start(&root, Some(&raw)) {
            Ok(peer) => peer,
            Err(e) => {
                trace(&format!("preflight {e}"));
                let _ = image::commit(&root.join(TRIAL), &raw);
                floor = doc.version;
                active.phase("rolledBack");
                continue;
            }
        };
        let saved = match handover(&mut active, &mut candidate, &rx, &root, &raw) {
            Ok(v) => v,
            Err(e) => {
                trace(&format!("handover {e}"));
                if user_quit(&active) {
                    return Ok(());
                }
                if active.alive() {
                    let _ = active.ok("resume", Value::Null);
                    if !active.consent.load(Ordering::Acquire) {
                        active.phase("idle");
                    } else if !candidate.alive() {
                        let _ = image::commit(&root.join(TRIAL), &raw);
                        floor = doc.version;
                        active.phase("rolledBack");
                    } else {
                        // A transient snapshot/backup failure leaves the active
                        // instance alone. A later check can retry this release.
                        due = Instant::now() + Duration::from_secs(interval.min(300));
                        active.phase("offline");
                    }
                    continue;
                }
                active.checkpoint.lock().clone()
            }
        };
        check_cold = false;
        cold_deadline = Instant::now() + Duration::from_secs(30);
        floor = doc.version;
        // A candidate may fail after the foreground process exits. Recheck
        // for user input before giving the recovered window focus as well.
        let retired = cached(&root, PREVIOUS);
        let trial = candidate
            .activate(saved)
            .and_then(|_| observe(&mut candidate, &rx))
            .and_then(|_| {
                if let Some(previous) = &active_raw {
                    image::commit(&root.join(PREVIOUS), previous)?;
                }
                image::commit(&root.join(CURRENT), &raw)
            });
        match trial {
            Ok(()) => {
                let _ = fs::remove_file(root.join(TRIAL));
                record_check(&root);
                trace("confirmed");
                if let (Some((_, stale)), Some(prior)) = (retired, &active_raw) {
                    if let (Ok(stale), Ok(prior)) = (image::decode(&stale), image::decode(prior)) {
                        stale.retire(&root, [&prior, &doc]);
                    }
                }
                active = candidate;
                active_raw = Some(raw);
                check_cold = true;
                if !user_quit(&active) {
                    active.phase("idle");
                }
            }
            Err(e) => {
                trace(&format!("recovering {e}"));
                if user_quit(&candidate) {
                    return Ok(());
                }
                let checkpoint = candidate.checkpoint.lock().clone();
                drop(candidate);
                active = launch(&root, active_raw.as_deref(), checkpoint)?;
                active.phase("rolledBack");
            }
        }
    }
}
