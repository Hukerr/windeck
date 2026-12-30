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

// One writer for the SDK cache. The two clocks share a worker slot, never
// their deadlines, retry state or user-facing application progress.
enum Completion {
    Plan(schedule::Request, Result<Option<Duration>>),
    SdkPlan(Option<Duration>),
    Sdk(bool),
    Application(Result<Option<Vec<u8>>>),
}
const TRIAL: &str = "trial.qsu";
const CURRENT: &str = "current.qsu";
const PREVIOUS: &str = "previous.qsu";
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
pub(super) fn response(name: &str, status: u16, data: Vec<u8>) -> Result<Option<Vec<u8>>> {
    match status {
        200 => Ok(Some(data)),
        304 if name == "latest.qsu" && data.is_empty() => Ok(None),
        _ => Err("unexpected QuietShift response".into()),
    }
}
fn fetch(name: &str, max: usize) -> Result<Option<Vec<u8>>> {
    #[cfg(feature = "quietshift-local")]
    {
        if name == "latest.qsu" && local_root().join("not-modified").exists() {
            return response(name, 304, vec![]);
        }
        response(
            name,
            200,
            image::read(&local_root().join("feed").join(name), max)?,
        )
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
        response(name, status, data)
    }
}
pub(super) fn eligible(version: u64, floor: u64) -> bool {
    version > floor && version > serial()
}
fn download(
    root: &Path,
    floor: u64,
    current: u64,
    allowed: Arc<AtomicBool>,
) -> Result<Option<Vec<u8>>> {
    let enabled = || allowed.load(Ordering::Acquire) && platform::standard();
    require(enabled())?;
    let Some(raw) = fetch("latest.qsu", image::LIMIT)? else {
        return Ok(None);
    };
    let doc = image::decode(&raw)?;
    require(enabled())?;
    // Always cross-check the original signed bytes, including an unchanged
    // offer. The running version may be lower than a failed trial's floor.
    qs_bridge::inspect(root, current, &raw, &doc, &allowed)?;
    require(enabled())?;
    if !eligible(doc.version, floor) {
        return Ok(None);
    }
    doc.stage(
        root,
        |name, max| fetch(name, max)?.ok_or_else(|| "missing block".into()),
        enabled,
    )?;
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
    recovery: &mut Option<(String, crate::mijia::continuity::Bridge)>,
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
        // During a live switch we can still retain the old host if the
        // candidate cannot acquire the mapping. Recovery must work without it.
        let mut transfer = saved.clone();
        if transfer["mijiaLive"].is_string() {
            transfer["requireMijia"] = json!(true);
        }
        next.ok("restore", transfer)?;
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
        // A crash may close both host handles. Keep the encrypted mapping
        // alive during probation even when UI checkpoints are replaced.
        *recovery = saved["mijiaLive"]
            .as_str()
            .map(|id| {
                crate::mijia::continuity::Bridge::open(id).map(|bridge| (id.to_owned(), bridge))
            })
            .transpose()
            .map_err(err)?;
        image::commit(&root.join(TRIAL), raw)?;
        trace("switching");
        *old.checkpoint.lock() = saved.clone();
        *next.checkpoint.lock() = saved.clone();
        old.ok("handover", json!(next.pid()))?;
        require(old.wait(7000))?;
        return Ok(saved);
    }
}

fn recovery_snapshot(
    p: &Peer,
    recovery: &Option<(String, crate::mijia::continuity::Bridge)>,
) -> Value {
    let mut saved = p.checkpoint.lock().clone();
    if let Some((id, _)) = recovery {
        saved["mijiaLive"] = json!(id);
    }
    saved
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
    let mut recovery = None;
    let mut clock = schedule::Clock::new(schedule::connected().unwrap_or(true));
    let mut network_due = Instant::now();
    let mut sdk = schedule::SdkClock::default();
    let mut policy_due = Instant::now();
    let mut in_flight = None;
    let (tx, completed) = mpsc::channel();
    loop {
        if user_quit(&active) {
            active.wait(5000);
            return Ok(());
        }
        if !check_cold || Instant::now() >= cold_deadline {
            recovery = None;
        }
        if !active.alive() {
            if !check_cold || Instant::now() >= cold_deadline || user_quit(&active) {
                return Ok(());
            }
            check_cold = false;
            let saved = recovery_snapshot(&active, &recovery);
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
        if active.policy_dirty.swap(false, Ordering::AcqRel) || Instant::now() >= policy_due {
            // Wake immediately on a save/import. Also recover lost notifications.
            let Ok(p) = active.call("policy", json!({"minSeconds":1,"minHours":1})) else {
                clock.select(None);
                policy_due = Instant::now();
                std::thread::sleep(Duration::from_millis(250));
                continue;
            };
            clock.select(schedule::selection(&p));
            policy_due = Instant::now() + Duration::from_secs(5);
        }
        if Instant::now() >= network_due {
            if let Some(online) = schedule::connected() {
                #[cfg(feature = "quietshift-local")]
                if online != clock.online() {
                    trace(if online { "network up" } else { "network down" });
                }
                if online && !clock.online() {
                    sdk.reconnected(Instant::now());
                }
                clock.network(online);
            }
            // The local Windows connectivity hint also drives an SDK-only
            // session, including while the application interval is off.
            network_due = Instant::now() + Duration::from_secs(1);
        }
        let allowed = clock.authorized()
            && active.consent.load(Ordering::Acquire)
            && !active.policy_dirty.load(Ordering::Acquire);
        if allowed && in_flight.is_none() {
            if let Some(req) = clock.request() {
                let sender = tx.clone();
                let token = active.consent.clone();
                in_flight = Some(());
                std::thread::spawn(move || {
                    let delay = qs_bridge::plan_checks(req, &token);
                    let _ = sender.send(Completion::Plan(req, delay));
                });
            }
        }
        if allowed && in_flight.is_none() {
            let plan = matches!(sdk, schedule::SdkClock::Unplanned);
            if plan || sdk.take_due(clock.online(), Instant::now()) {
                #[cfg(feature = "quietshift-local")]
                if !plan {
                    trace("sdk start");
                }
                let sender = tx.clone();
                let dir = root.clone();
                let token = active.consent.clone();
                in_flight = Some(());
                std::thread::spawn(move || {
                    let done = if plan {
                        Completion::SdkPlan(qs_bridge::sdk_plan(&dir, &token))
                    } else {
                        let ok =
                            image::folder(&dir).is_ok() && qs_bridge::refresh_sdk(&dir, &token);
                        Completion::Sdk(ok)
                    };
                    let _ = sender.send(done);
                });
            }
        }
        if allowed && in_flight.is_none() && clock.take_due(Instant::now()) {
            active.phase("checking");
            let sender = tx.clone();
            let dir = root.clone();
            let token = active.consent.clone();
            in_flight = Some(());
            let current = active.version;
            std::thread::spawn(move || {
                let r = image::folder(&dir).and_then(|_| download(&dir, floor, current, token));
                let _ = sender.send(Completion::Application(r));
            });
        }
        let result = match completed.recv_timeout(Duration::from_millis(150)) {
            Ok(Completion::Plan(req, delay)) => {
                in_flight = None;
                #[cfg(feature = "quietshift-local")]
                trace(&format!(
                    "clock {} {}s failures={} {delay:?}",
                    req.event.name(),
                    req.seconds,
                    req.failures
                ));
                clock.apply(req, delay, Instant::now());
                if clock.invalid {
                    active.phase("scheduleError");
                } else if req.sync == schedule::Sync::Edit {
                    active.phase(if floor > active.version {
                        "rolledBack"
                    } else {
                        "idle"
                    });
                }
                continue;
            }
            Ok(Completion::SdkPlan(plan)) => {
                in_flight = None;
                // A cancelled probe is not a decision to disable the SDK.
                if active.consent.load(Ordering::Acquire) {
                    sdk.configure(plan, Instant::now());
                    #[cfg(feature = "quietshift-local")]
                    trace(&format!("sdk plan {plan:?}"));
                }
                continue;
            }
            Ok(Completion::Sdk(success)) => {
                in_flight = None;
                sdk.finish(success, Instant::now());
                #[cfg(feature = "quietshift-local")]
                trace("sdk finish");
                continue;
            }
            Ok(Completion::Application(v)) => v,
            Err(_) => continue,
        };
        in_flight = None;
        if !active.consent.load(Ordering::Acquire) {
            continue;
        }
        clock.finish(result.is_ok(), Instant::now());
        let raw = match result {
            Err(e) => {
                trace(&format!("check error {e}"));
                active.phase("offline");
                continue;
            }
            Ok(result) => {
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
        let saved = match handover(&mut active, &mut candidate, &rx, &root, &raw, &mut recovery) {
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
                        clock.finish(false, Instant::now());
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
                // Waiting for the user may have outlasted the interval.
                clock.finish(true, Instant::now());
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
                let checkpoint = recovery_snapshot(&candidate, &recovery);
                drop(candidate);
                active = launch(&root, active_raw.as_deref(), checkpoint)?;
                active.phase("rolledBack");
            }
        }
    }
}
