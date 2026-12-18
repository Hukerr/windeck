//! Commit pressure is independent of physical RAM load. This guard only observes and notifies.
mod history;
#[cfg(test)]
mod tests;
mod trend;

use std::collections::VecDeque;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};

use crate::core::error::{AppError, AppResult};
use crate::core::{cpu_guard, ip_guard, mem_guard, store::Store};
use history::History;
use trend::Trends;

pub const CONFIG_KEY: &str = "commit_guard_config";
const MIB: u64 = 1 << 20;

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub enabled: bool,
    pub notify: bool,
    pub thresholds: [u8; 4],
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            notify: true,
            thresholds: [75, 85, 95, 98],
        }
    }
}

impl Config {
    fn valid(&self) -> bool {
        self.thresholds[0] >= 1
            && self.thresholds[3] <= 100
            && self.thresholds.windows(2).all(|w| w[0] < w[1])
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    ts_ms: u64,
    commit: u64,
    limit: u64,
    peak: u64,
    available: u64,
    paged: u64,
    non_paged: u64,
    level: u8,
    reason: String,
}

impl Reading {
    fn sample() -> Self {
        let p = mem_guard::sample_memory_point();
        Self {
            ts_ms: p.ts_ms,
            commit: p.commit_bytes,
            limit: p.commit_limit_bytes,
            peak: p.commit_peak_bytes,
            available: p.available_bytes,
            paged: p.paged_pool_bytes,
            non_paged: p.non_paged_pool_bytes,
            ..Default::default()
        }
    }

    fn remaining(&self) -> u64 {
        self.limit.saturating_sub(self.commit)
    }
    fn percent(&self) -> f64 {
        self.commit as f64 * 100.0 / self.limit.max(1) as f64
    }

    fn classify(&mut self, config: &Config, previous: Option<&Reading>) {
        if self.limit == 0 {
            self.reason = "unavailable".into();
            return;
        }
        self.level = config
            .thresholds
            .iter()
            .filter(|&&pct| self.percent() >= f64::from(pct))
            .count() as u8;
        self.reason = "percent".into();
        let free = self.remaining();
        // Cap absolute thresholds on small systems. Use the current, possibly resized limit.
        let min_level = if free <= (256 * MIB).min(self.limit / 50) {
            4
        } else if free <= (1024 * MIB).min(self.limit / 20) {
            3
        } else if free <= (2048 * MIB).min(self.limit / 10) {
            2
        } else {
            0
        };
        if min_level > self.level {
            self.level = min_level;
            self.reason = "remaining".into();
        }
        if let Some(old) = previous {
            let dt = self.ts_ms.saturating_sub(old.ts_ms);
            let growth = self.commit.saturating_sub(old.commit);
            // Early warning only when already elevated and recent growth would consume the
            // remaining budget within a minute. A single spike isn't a leak diagnosis.
            if self.level == 1
                && (15_000..=20_000).contains(&dt)
                && growth >= 512 * MIB
                && growth as f64 * 60_000.0 / dt as f64 >= free as f64
            {
                self.level = 2;
                self.reason = "rapid".into();
            }
        }
    }

    fn interval(&self) -> u64 {
        match self.level {
            3.. => 1000,
            2 => 3000,
            _ => 15_000,
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    name: String,
    pid: Option<u32>,
    // FILETIME has more significant digits than a JavaScript number.
    started: Option<String>,
    count: u32,
    bytes: u64,
    delta5: Option<i64>,
    delta30: Option<i64>,
    growing: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    reading: Reading,
    delta5: Option<i64>,
    delta30: Option<i64>,
    total: usize,
    measured: usize,
    // Windows filters even the reported process count for low-integrity callers.
    #[serde(default)]
    low_integrity: bool,
    visible: u64,
    processes: Vec<Usage>,
    apps: Vec<Usage>,
    suspects: Vec<Usage>,
    event: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    config: Config,
    current: Reading,
    latest: Option<Snapshot>,
    error: Option<String>,
}

#[derive(Default)]
struct Alerts {
    highest: u8,
    recovered: Option<u64>,
    growth: bool,
    last_event: u64,
}

impl Alerts {
    fn evaluate(&mut self, sample: &mut Snapshot) -> bool {
        let r = &sample.reading;
        if r.level < 2 {
            let since = self.recovered.get_or_insert(r.ts_ms);
            if r.ts_ms.saturating_sub(*since) >= 60_000 {
                self.highest = 0;
            }
        } else {
            self.recovered = None;
        }
        let warn = r.level >= 2 && r.level > self.highest;
        let growing = !sample.suspects.is_empty();
        let elapsed = r.ts_ms.saturating_sub(self.last_event);
        sample.event =
            warn || (growing && !self.growth) || ((r.level >= 2 || growing) && elapsed >= 300_000);
        if sample.event {
            self.last_event = r.ts_ms;
        }
        self.highest = self.highest.max(r.level);
        self.growth = growing;
        warn
    }
}

#[derive(Default)]
struct Recorder {
    baseline: VecDeque<Reading>,
    trends: Trends,
    alerts: Alerts,
    last: Option<(u64, u8)>,
}

impl Recorder {
    fn check(&mut self, config: &Config, mut r: Reading) -> (Reading, bool) {
        if self
            .baseline
            .back()
            .is_some_and(|b| b.ts_ms > r.ts_ms || r.ts_ms - b.ts_ms > 20_000)
        {
            *self = Self::default();
        }
        while self
            .baseline
            .front()
            .is_some_and(|b| r.ts_ms - b.ts_ms > 20_000)
        {
            self.baseline.pop_front();
        }
        let previous = self
            .baseline
            .iter()
            .rev()
            .find(|b| r.ts_ms - b.ts_ms >= 15_000);
        r.classify(config, previous);
        if r.limit == 0 {
            return (r, false);
        }
        let due = self.last.is_none_or(|(at, level)| {
            r.level > level || r.ts_ms.saturating_sub(at) >= r.interval()
        });
        if due {
            self.last = Some((r.ts_ms, r.level));
        }
        self.baseline.push_back(r.clone());
        (r, due)
    }
}

struct State {
    status: Status,
    members: Vec<Usage>,
    worker: Option<JoinHandle<()>>,
    revision: u64,
    stop: bool,
}

pub struct CommitGuard {
    store: Arc<Store>,
    pub history: History,
    state: Mutex<State>,
    wake: Condvar,
}

impl CommitGuard {
    pub fn new(store: Arc<Store>) -> Arc<Self> {
        let config = store
            .get_kv(CONFIG_KEY)
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_str::<Config>(&v).ok())
            .filter(Config::valid)
            .unwrap_or_default();
        let history = History::new(
            store
                .path()
                .parent()
                .unwrap_or_else(|| std::path::Path::new("."))
                .to_owned(),
        );
        Arc::new(Self {
            store,
            history,
            wake: Condvar::new(),
            state: Mutex::new(State {
                status: Status {
                    config,
                    current: Reading::default(),
                    latest: None,
                    error: None,
                },
                members: Vec::new(),
                worker: None,
                revision: 0,
                stop: false,
            }),
        })
    }

    fn ensure_worker(self: &Arc<Self>, state: &mut State) -> AppResult<()> {
        if state.worker.is_none() && !state.stop {
            let guard = self.clone();
            state.worker = Some(
                std::thread::Builder::new()
                    .name("windeck-commit-guard".into())
                    .spawn(move || guard.run())
                    .map_err(|e| AppError::System(e.to_string()))?,
            );
        }
        Ok(())
    }

    pub fn start(self: &Arc<Self>) {
        let mut state = self.state.lock();
        let result = if state.status.config.enabled {
            self.ensure_worker(&mut state)
        } else {
            self.history.expire()
        };
        if let Err(e) = result {
            state.status.error = Some(e.to_string());
        }
    }

    pub fn configure(self: &Arc<Self>, config: Config) -> AppResult<Status> {
        if !config.valid() {
            return Err(AppError::InvalidInput(
                "请按递增顺序填写 1–100 的四个百分比".into(),
            ));
        }
        let mut state = self.state.lock();
        if config.enabled {
            self.ensure_worker(&mut state)?;
        }
        self.store
            .set_kv(CONFIG_KEY, &serde_json::to_string(&config)?)?;
        if state.status.config.enabled != config.enabled {
            state.status.latest = None;
            state.members = Vec::new();
        }
        state.status.config = config;
        state.status.error = None;
        state.revision += 1;
        drop(state);
        self.wake.notify_one();
        Ok(self.status())
    }

    pub fn status(&self) -> Status {
        let mut status = self.state.lock().status.clone();
        if !status.config.enabled || status.latest.is_none() {
            status.current = Reading::sample();
            status.current.classify(&status.config, None);
        }
        status
    }

    /// One user-requested capture. No baseline, persistence or notification.
    pub fn inspect(&self) -> (Snapshot, Vec<Usage>) {
        let mut reading = Reading::sample();
        reading.classify(&self.state.lock().status.config, None);
        Trends::default().snapshot(reading, cpu_guard::capture_processes().0)
    }

    pub fn members(&self, name: &str) -> Vec<Usage> {
        let key = name.to_lowercase();
        self.state
            .lock()
            .members
            .iter()
            .filter(|p| p.name.to_lowercase() == key)
            .cloned()
            .collect()
    }

    pub fn clear(&self) -> AppResult<()> {
        let mut state = self.state.lock();
        self.history.clear()?;
        state.revision += 1;
        state.status.latest = None;
        state.status.error = None;
        state.members.clear();
        self.wake.notify_one();
        Ok(())
    }

    pub fn stop(&self) {
        let handle = {
            let mut state = self.state.lock();
            state.stop = true;
            state.worker.take()
        };
        self.wake.notify_one();
        if let Some(join) = handle {
            let _ = join.join();
        }
    }

    fn run(&self) {
        let mut recorder = Recorder::default();
        let mut revision = 0;
        loop {
            let config = {
                let mut state = self.state.lock();
                while !state.stop && !state.status.config.enabled {
                    recorder = Recorder::default();
                    self.wake.wait(&mut state);
                }
                if state.stop {
                    return;
                }
                if revision != state.revision {
                    if state.status.latest.is_none() {
                        recorder = Recorder::default();
                    }
                    recorder.last = None;
                    revision = state.revision;
                }
                state.status.config.clone()
            };
            let (current, due) = recorder.check(&config, Reading::sample());
            let data = due.then(|| {
                recorder
                    .trends
                    .snapshot(current.clone(), cpu_guard::capture_processes().0)
            });
            let mut state = self.state.lock();
            if state.stop {
                return;
            }
            if state.revision != revision {
                continue;
            }
            state.status.current = current;
            if let Some((mut sample, members)) = data {
                let warn = recorder.alerts.evaluate(&mut sample);
                // Commit before notifying. Do not depend on the WebView being alive.
                state.status.error = self.history.save(&sample).err().map(|e| e.to_string());
                if warn && config.notify {
                    self.notify(&sample);
                }
                state.status.latest = Some(sample);
                state.members = members;
            }
            self.wake.wait_for(&mut state, Duration::from_secs(1));
        }
    }

    fn notify(&self, s: &Snapshot) {
        let en = self
            .store
            .get_settings()
            .is_ok_and(|cfg| cfg.language == "en-US");
        let r = &s.reading;
        let level = match (en, r.level) {
            (true, 4) => "Urgent",
            (true, 3) => "Danger",
            (true, _) => "Warning",
            (false, 4) => "紧急",
            (false, 3) => "危险",
            _ => "警告",
        };
        let title = if en {
            format!("WinDeck · {level} · Commit {:.2}%", r.percent())
        } else {
            format!("WinDeck · {level} · 提交内存 {:.2}%", r.percent())
        };
        let free = r.remaining() as f64 / MIB as f64;
        let mut body = if en {
            format!("Save your work now. {free:.0} MiB left.")
        } else {
            format!("请立即保存工作，剩余可提交 {free:.0} MiB。")
        };
        if let Some(p) = s.processes.first() {
            body.push_str(if en {
                " Largest visible process: "
            } else {
                " 当前可见的最大进程为 "
            });
            body.push_str(&format!(
                "{} (PID {}) · {:.2} GiB",
                p.name,
                p.pid.unwrap_or_default(),
                p.bytes as f64 / (1024 * MIB) as f64
            ));
        }
        ip_guard::send_windows_balloon(&title, &body, true, true);
    }
}
