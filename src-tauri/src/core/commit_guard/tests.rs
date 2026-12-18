use super::*;

fn reading(ts_ms: u64, pct: u64) -> Reading {
    Reading {
        ts_ms,
        commit: pct * 1024 * MIB,
        limit: 100 * 1024 * MIB,
        ..Default::default()
    }
}

#[test]
fn pressure_and_sampling_are_independent_of_physical_load() {
    let cfg = Config::default();
    assert!(!cfg.enabled && cfg.valid());
    assert!(!Config {
        thresholds: [75, 90, 90, 100],
        ..Config::default()
    }
    .valid());
    let mut r = Recorder::default();
    for (sec, pct, level, due) in [
        (0, 74, 0, true),
        (1, 74, 0, false),
        (15, 75, 1, true),
        (16, 85, 2, true),
        (17, 85, 2, false),
        (19, 85, 2, true),
        (20, 95, 3, true),
        (21, 95, 3, true),
        (22, 98, 4, true),
    ] {
        let (point, save) = r.check(&cfg, reading(sec * 1000, pct));
        assert_eq!((point.level, save), (level, due));
    }
    let (unavailable, save) = r.check(&cfg, Reading::default());
    assert!(!save && unavailable.reason == "unavailable");
    let mut p = reading(0, 80);
    p.classify(&cfg, Some(&reading(0, 70)));
    assert_eq!(p.level, 1);
    p.ts_ms = 15_000;
    p.classify(&cfg, Some(&reading(0, 70)));
    assert_eq!((p.level, p.reason.as_str()), (2, "rapid"));
    let mut small = Reading {
        limit: 8000 * MIB,
        commit: 7600 * MIB,
        ..Default::default()
    };
    small.classify(
        &Config {
            thresholds: [80, 90, 96, 99],
            ..Config::default()
        },
        None,
    );
    assert_eq!((small.level, small.reason.as_str()), (3, "remaining"));
}

#[test]
fn notifications_escalate_immediately_and_rearm_after_recovery() {
    let mut tracker = Alerts::default();
    for (sec, level, notify) in [
        (1, 2, true),
        (2, 2, false),
        (3, 3, true),
        (4, 4, true),
        (5, 1, false),
        (6, 2, false),
        (7, 1, false),
        (67, 1, false),
        (68, 2, true),
    ] {
        let mut sample = Snapshot::default();
        sample.reading.level = level;
        sample.reading.ts_ms = sec * 1000;
        assert_eq!(tracker.evaluate(&mut sample), notify);
        assert_eq!(sample.event, notify);
    }
}

#[cfg(windows)]
#[test]
fn records_on_opt_in_only_and_survives_a_restart() {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let store = Arc::new(Store::open(dir.join("test.db")).unwrap());
    let guard = CommitGuard::new(store.clone());
    guard.start();
    assert!(guard.state.lock().worker.is_none() && !dir.join("memory-history.db").exists());
    let (now, members) = guard.inspect();
    assert!(now.reading.limit > 0 && !members.is_empty());
    let own = members
        .iter()
        .find(|p| p.pid == Some(std::process::id()))
        .unwrap();
    assert!(own.bytes > 0 && own.started.is_some());
    assert_eq!(
        now.low_integrity,
        crate::core::system_info::is_low_integrity()
    );
    println!(
        "Captured {} / {} processes, low integrity = {}",
        now.measured, now.total, now.low_integrity
    );
    assert!(guard.status().latest.is_none() && !dir.join("memory-history.db").exists());
    let mut cfg = Config {
        enabled: true,
        notify: false,
        ..Config::default()
    };
    guard.configure(cfg.clone()).unwrap();
    for _ in 0..100 {
        if guard.status().latest.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let st = guard.status();
    assert!(st.error.is_none(), "{:?}", st.error);
    let s = st.latest.unwrap();
    assert!(s.reading.commit > 0 && s.reading.limit > 0 && s.reading.peak > 0);
    assert_eq!(s.processes.len(), s.measured.min(12));
    assert!((1..=6).contains(&s.apps.len()));
    assert_eq!(
        guard
            .members(&s.apps[0].name)
            .iter()
            .map(|p| p.bytes)
            .sum::<u64>(),
        s.apps[0].bytes
    );
    cfg.enabled = false;
    guard.configure(cfg).unwrap();
    guard.stop();
    drop(guard);
    let guard = CommitGuard::new(store);
    guard.start();
    assert!(!guard.status().config.enabled);
    assert_eq!(
        guard.history.page(None, false).unwrap()[0].reading.ts_ms,
        s.reading.ts_ms
    );
    guard.clear().unwrap();
    guard.stop();
    drop(guard);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Run alone so process-wide CPU and memory deltas exclude unrelated tests.
#[cfg(windows)]
#[test]
#[ignore = "Local benchmark with a disposable history and real native counters"]
fn measure_commit_recording() {
    use std::time::Instant;
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    fn counters() -> (f64, f64, f64) {
        let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
        m.cb = std::mem::size_of_val(&m) as u32;
        let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
        unsafe {
            let h = GetCurrentProcess();
            GetProcessMemoryInfo(h, std::ptr::addr_of_mut!(m).cast(), m.cb).unwrap();
            GetProcessTimes(h, &mut start, &mut end, &mut kernel, &mut user).unwrap();
        }
        let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        (
            (ticks(kernel) + ticks(user)) as f64 / 10000.0,
            m.PrivateUsage as f64 / MIB as f64,
            m.WorkingSetSize as f64 / MIB as f64,
        )
    }

    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let guard = CommitGuard::new(Arc::new(Store::open(dir.join("test.db")).unwrap()));
    guard.start();
    let base = counters();
    let real = Instant::now();
    let mut cfg = Config {
        enabled: true,
        notify: false,
        ..Config::default()
    };
    guard.configure(cfg.clone()).unwrap();
    std::thread::sleep(Duration::from_secs(17));
    let normal = guard.history.page(None, false).unwrap();
    println!(
        "Normal mode, {} samples in {:?}, {} / {} processes, low integrity = {}, private +{:.2} MiB",
        normal.len(),
        real.elapsed(),
        normal[0].measured,
        normal[0].total,
        normal[0].low_integrity,
        counters().1 - base.1
    );
    // Exercise 1s cadence by changing test-only thresholds. Never allocate memory to cause pressure.
    cfg.thresholds = [1, 2, 3, 4];
    guard.configure(cfg).unwrap();
    std::thread::sleep(Duration::from_millis(5300));
    guard.stop();
    let stressed = guard.history.page(None, false).unwrap();
    let extra = stressed.len() - normal.len();
    println!(
        "Low thresholds: {extra} more samples in 5.3s, level {}",
        stressed[0].reading.level
    );
    assert!(extra >= 4 && stressed[0].reading.level == 4);
    assert!(!guard.history.page(None, true).unwrap().is_empty());
    guard.clear().unwrap();
    drop(stressed);
    drop(normal);
    drop(guard);

    // Replay 32 minutes with just the clock advanced. Include 15 system checks per
    // process enumeration, trend calculation and durable SQLite transaction.
    let mut recorder = Recorder::default();
    let db = History::new(dir.clone());
    let epoch = Reading::sample().ts_ms;
    let start = Instant::now();
    let cpu = counters().0;
    let mut saves = 0;
    let mut count = 0;
    for sec in 0..1920 {
        let mut r = Reading::sample();
        r.ts_ms = epoch + sec * 1000;
        let (r, due) = recorder.check(&Config::default(), r);
        if due {
            let (mut s, _) = recorder
                .trends
                .snapshot(r, cpu_guard::capture_processes().0);
            recorder.alerts.evaluate(&mut s);
            db.save(&s).unwrap();
            count = s.measured;
            saves += 1;
        }
    }
    let end = counters();
    let elapsed = start.elapsed().as_secs_f64();
    println!("Replay: {saves} saves, {count} processes, {:.3} ms wall/sample, {:.3} ms CPU/sample, private +{:.2} MiB, working set +{:.2} MiB",
        elapsed * 1000.0 / saves as f64, (end.0 - cpu) / saves as f64, end.1 - base.1, end.2 - base.2);
    assert!(db.page(None, false).unwrap()[0].delta30.is_some());
    drop(db);
    println!(
        "History file: {} bytes",
        std::fs::metadata(dir.join("memory-history.db"))
            .unwrap()
            .len()
    );
    std::fs::remove_dir_all(dir).unwrap();
}
