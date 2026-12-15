//! Local Codex retry history and opt-in connectivity checks for WinDeck.
mod logs;
mod probe;

use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};

use crate::core::error::AppResult;
use crate::core::store::Store;
use probe::Evidence;

const ENABLED_KEY: &str = "codex_monitor_enabled";
const DAY: i64 = 86_400;
const INTERVAL: Duration = Duration::from_secs(60);
const LOG_INTERVAL: Duration = Duration::from_secs(5);
const RETRY_COOLDOWN: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Trigger {
    Manual,
    Web,
    Periodic,
    Retry,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Finding {
    Reachable,
    Proxy,
    Network,
    Overseas,
    Dns,
    Tls,
    Official,
    Gateway,
    Access,
    WebSocket,
    Route,
    Limited,
}

fn diagnose(e: &Evidence) -> Finding {
    let ws = e.websocket;
    let blocked = !e.web.responded();
    let proxy_auth = e.web.http == Some(407) || ws.is_some_and(|p| p.http == Some(407));
    if proxy_auth || (blocked && e.without_proxy.is_some_and(|p| p.success())) {
        return Finding::Proxy;
    }
    if blocked && !e.domestic.responded() && !e.overseas.responded() && !e.status.responded() {
        return Finding::Network;
    }
    if blocked && e.local_proxy_ok == Some(false) && !e.overseas.responded() {
        return Finding::Proxy;
    }
    let error = e.web.error.or_else(|| ws.and_then(|p| p.error));
    if matches!(error, Some(12166 | 12167 | 12178 | 12180 | 12187 | 12188)) {
        return Finding::Proxy;
    }
    if error == Some(12007) {
        return Finding::Dns;
    }
    if matches!(
        error,
        Some(12037 | 12038 | 12044 | 12045 | 12157 | 12169 | 12170 | 12175)
    ) {
        return Finding::Tls;
    }
    if blocked && e.domestic.success() && !e.overseas.responded() {
        return Finding::Overseas;
    }
    let official = e.official;
    if [official.desktop, official.web, official.api].contains(&Some(false)) {
        return Finding::Official;
    }
    if matches!(e.web.http, Some(500..)) || ws.is_some_and(|p| matches!(p.http, Some(500..))) {
        return Finding::Gateway;
    }
    if blocked {
        return Finding::Route;
    }
    if !e.web.success() {
        return Finding::Access;
    }
    if ws.is_some_and(|p| !p.responded()) {
        return Finding::WebSocket;
    }
    // An anonymous upgrade can end at authentication. A response proves reachability
    // only. In particular a 401/403 here says nothing about the user's own session.
    if !e.domestic.success() || !e.overseas.success() || official == Default::default() {
        return Finding::Limited;
    }
    Finding::Reachable
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sample {
    at: i64,
    trigger: Trigger,
    marked_at: Option<i64>,
    finding: Finding,
    evidence: Evidence,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Event {
    start: i64,
    end: i64,
    retries: u32,
    fallbacks: u32,
    web: bool,
    sample: Option<Sample>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    enabled: bool,
    checking: bool,
    error: Option<String>,
    logs_available: bool,
    events: Vec<Event>,
    total: usize,
    failed: usize,
    recent: Vec<Sample>,
}

// Match by time, never by the last known state. Only use a sample within 30 seconds
// of the recorded interval, preferring the first check during a retry burst.
fn correlate(episodes: Vec<logs::Episode>, history: &[Sample]) -> Vec<Event> {
    let mut events = Vec::new();
    for episode in episodes {
        let index = history.partition_point(|s| s.at < episode.start);
        let before = index.checked_sub(1).map(|i| &history[i]);
        let distance = |at: i64| (episode.start - at).max(at - episode.end).max(0);
        let sample = history[index..]
            .iter()
            .take_while(|s| s.at <= episode.end + 30)
            .chain(before)
            .filter(|s| distance(s.at) <= 30)
            .min_by_key(|s| (distance(s.at), s.trigger != Trigger::Retry));
        events.push(Event {
            start: episode.start,
            end: episode.end,
            retries: episode.retries,
            fallbacks: episode.fallbacks,
            web: false,
            sample: sample.cloned(),
        });
    }
    for sample in history.iter().filter(|s| s.trigger == Trigger::Web) {
        let marked_at = sample.marked_at.unwrap_or(sample.at);
        events.push(Event {
            start: marked_at,
            end: marked_at,
            retries: 0,
            fallbacks: 0,
            web: true,
            sample: Some(sample.clone()),
        });
    }
    events.sort_by_key(|event| std::cmp::Reverse(event.start));
    events
}

impl Store {
    fn expire_codex_checks(tx: &rusqlite::Transaction<'_>, now: i64) -> AppResult<()> {
        tx.execute(
            "DELETE FROM codex_checks WHERE checked_at < ?1",
            [now - DAY],
        )?;
        tx.execute("DELETE FROM codex_stream_events WHERE at < ?1", [now - DAY])?;
        Ok(())
    }

    fn save_codex_check(&self, sample: &Sample, entries: &logs::Timeline) -> AppResult<()> {
        let result = serde_json::to_string(sample)?;
        self.with_transaction(|tx| {
            Self::expire_codex_checks(tx, sample.at)?;
            Self::record_stream_events(tx, entries)?;
            tx.execute(
                "INSERT INTO codex_checks (checked_at, result) VALUES (?1, ?2)",
                (sample.at, result),
            )?;
            Ok(())
        })
    }

    fn codex_history(&self, now: i64) -> AppResult<Vec<Sample>> {
        let rows = self.with_transaction(|tx| {
            Self::expire_codex_checks(tx, now)?;
            let mut statement = tx.prepare(
                "SELECT result FROM codex_checks WHERE checked_at <= ?1 ORDER BY checked_at, id",
            )?;
            let rows = statement.query_map([now], |row| row.get::<_, String>(0))?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })?;
        rows.into_iter()
            .map(|s| Ok(serde_json::from_str(&s)?))
            .collect()
    }
}

#[derive(Default)]
struct Control {
    enabled: bool,
    shutdown: bool,
    checking: bool,
    pending: Option<(Trigger, i64)>,
    error: Option<String>,
    cleared: u64,
}

pub struct CodexMonitor {
    store: Arc<Store>,
    control: Mutex<Control>,
    wake: Condvar,
}

impl CodexMonitor {
    pub fn new(store: Arc<Store>) -> Arc<Self> {
        let enabled = matches!(store.get_kv(ENABLED_KEY), Ok(Some(value)) if value == "true");
        Arc::new(Self {
            store,
            control: Mutex::new(Control {
                enabled,
                ..Default::default()
            }),
            wake: Condvar::new(),
        })
    }

    pub fn report(&self) -> AppResult<Report> {
        let now = Utc::now().timestamp();
        let observed = logs::read(now - DAY, now);
        let logs_available = observed.is_some();
        let episodes = self
            .store
            .stream_episodes(observed.unwrap_or_default(), now)?;
        let mut history = self.store.codex_history(now)?;
        let events = correlate(episodes, &history);
        let total = history.len();
        let failed = history
            .iter()
            .filter(|sample| !sample.evidence.web.responded())
            .count();
        history.reverse();
        history.truncate(60);
        let control = self.control.lock();
        Ok(Report {
            enabled: control.enabled,
            checking: control.checking || control.pending.is_some(),
            error: control.error.clone(),
            logs_available,
            events,
            total,
            failed,
            recent: history,
        })
    }

    pub fn set_enabled(&self, enabled: bool) -> AppResult<()> {
        let mut control = self.control.lock();
        self.store
            .set_kv(ENABLED_KEY, if enabled { "true" } else { "false" })?;
        control.enabled = enabled;
        self.wake.notify_one();
        Ok(())
    }

    pub fn check_now(&self, web: bool) {
        let mut control = self.control.lock();
        if !matches!(control.pending, Some((Trigger::Web, _))) {
            let trigger = if web { Trigger::Web } else { Trigger::Manual };
            control.pending = Some((trigger, Utc::now().timestamp()));
        }
        self.wake.notify_one();
    }

    pub fn clear(&self) -> AppResult<()> {
        let mut control = self.control.lock();
        self.store.with_transaction(|tx| {
            tx.execute_batch("DELETE FROM codex_checks; DELETE FROM codex_stream_events;")?;
            Ok(())
        })?;
        control.cleared += 1;
        control.pending = None;
        control.error = None;
        Ok(())
    }

    pub fn stop(&self) {
        self.control.lock().shutdown = true;
        self.wake.notify_one();
    }

    pub fn start(self: &Arc<Self>, on_update: impl Fn() + Send + 'static) -> std::io::Result<()> {
        let monitor = self.clone();
        std::thread::Builder::new()
            .name("windeck-codex".into())
            .spawn(move || monitor.worker(on_update))?;
        Ok(())
    }

    fn worker(&self, on_update: impl Fn()) {
        let mut next = Instant::now();
        let mut last_seen = Utc::now().timestamp();
        let mut retry_after = Instant::now();
        let mut capture_since = None;
        loop {
            let mut control = self.control.lock();
            while !control.shutdown && !control.enabled && control.pending.is_none() {
                self.wake.wait(&mut control);
                next = Instant::now();
                last_seen = Utc::now().timestamp();
                capture_since = None;
            }
            if control.shutdown {
                return;
            }
            let now = Utc::now().timestamp();
            let cleared = control.cleared;
            let mut entries = logs::Timeline::new();
            let (trigger, marked_at) = if let Some((trigger, requested_at)) = control.pending.take()
            {
                (trigger, (trigger == Trigger::Web).then_some(requested_at))
            } else if Instant::now() >= next {
                (Trigger::Periodic, None)
            } else if Instant::now() < retry_after {
                self.wake.wait_for(
                    &mut control,
                    retry_after
                        .min(next)
                        .saturating_duration_since(Instant::now()),
                );
                continue;
            } else {
                drop(control);
                let since = last_seen.max(now - 30);
                entries = logs::read(since, now).unwrap_or_default();
                let new_retry = entries
                    .keys()
                    .next_back()
                    .copied()
                    .filter(|&at| at > last_seen);
                control = self.control.lock();
                if control.shutdown
                    || !control.enabled
                    || control.pending.is_some()
                    || cleared != control.cleared
                {
                    continue;
                }
                let Some(end) = new_retry else {
                    self.wake.wait_for(
                        &mut control,
                        LOG_INTERVAL.min(next.saturating_duration_since(Instant::now())),
                    );
                    continue;
                };
                last_seen = end;
                retry_after = Instant::now() + RETRY_COOLDOWN;
                (Trigger::Retry, None)
            };
            let capture = control.enabled;
            control.checking = true;
            drop(control);

            next = Instant::now() + INTERVAL;
            if capture && trigger != Trigger::Retry {
                let since = capture_since.unwrap_or(now - DAY).max(now - DAY);
                if let Some(events) = logs::read(since, now) {
                    entries = events;
                    capture_since = Some(now - 30);
                }
            }
            let evidence = probe::collect(trigger != Trigger::Periodic);
            let sample = Sample {
                at: now,
                trigger,
                marked_at,
                finding: diagnose(&evidence),
                evidence,
            };
            let mut control = self.control.lock();
            if control.shutdown {
                return;
            }
            if cleared == control.cleared {
                control.error = self
                    .store
                    .save_codex_check(&sample, &entries)
                    .err()
                    .map(|err| err.to_string());
                if control.error.is_some() {
                    capture_since = None;
                }
            }
            control.checking = false;
            drop(control);
            on_update();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use probe::{Official, Probe};

    const DOWN: Probe = Probe {
        http: None,
        error: Some(12002),
        ms: 4000,
    };

    fn response(code: u16) -> Probe {
        Probe {
            http: Some(code),
            error: None,
            ms: 100,
        }
    }

    fn normal() -> Evidence {
        Evidence {
            tun: true,
            system_proxy: false,
            local_proxy_ok: None,
            domestic: response(200),
            overseas: response(204),
            web: response(302),
            without_proxy: None,
            websocket: Some(response(401)),
            status: response(200),
            official: Official {
                desktop: Some(true),
                web: Some(true),
                api: Some(true),
            },
        }
    }

    fn sample(at: i64, trigger: Trigger) -> Sample {
        Sample {
            at,
            trigger,
            marked_at: None,
            finding: Finding::Reachable,
            evidence: normal(),
        }
    }

    #[test]
    fn distinguishes_anonymous_auth_from_failed_upgrade_and_service_errors() {
        let mut e = normal();
        assert_eq!(diagnose(&e), Finding::Reachable);
        e.websocket = Some(response(403));
        assert_eq!(diagnose(&e), Finding::Reachable);
        e.websocket = Some(DOWN);
        assert_eq!(diagnose(&e), Finding::WebSocket);
        e.websocket = Some(response(502));
        assert_eq!(diagnose(&e), Finding::Gateway);
        e.websocket = None;
        e.web = response(429);
        assert_eq!(diagnose(&e), Finding::Access);
        e.web = response(407);
        assert_eq!(diagnose(&e), Finding::Proxy);
    }

    #[test]
    fn requires_evidence_before_blame_is_assigned() {
        let mut e = normal();
        e.web = DOWN;
        e.websocket = Some(DOWN);
        assert_eq!(diagnose(&e), Finding::Route);
        e.web.error = Some(12007);
        assert_eq!(diagnose(&e), Finding::Dns);
        e.web.error = Some(12175);
        assert_eq!(diagnose(&e), Finding::Tls);
        e.web = DOWN;
        e.overseas = DOWN;
        assert_eq!(diagnose(&e), Finding::Overseas);
        e.system_proxy = true;
        e.local_proxy_ok = Some(false);
        assert_eq!(diagnose(&e), Finding::Proxy);
        e.domestic = DOWN;
        e.status = DOWN;
        e.official = Official::default();
        assert_eq!(diagnose(&e), Finding::Network);
        e.without_proxy = Some(response(302));
        assert_eq!(diagnose(&e), Finding::Proxy);
    }

    #[test]
    fn missing_status_is_unknown_and_outages_are_distinct() {
        let mut e = normal();
        e.status = DOWN;
        e.official = Official::default();
        assert_eq!(diagnose(&e), Finding::Limited);
        e.status = response(200);
        e.official.web = Some(false);
        assert_eq!(diagnose(&e), Finding::Official);
    }

    #[test]
    fn correlates_in_time_without_backfilling_old_outages() {
        let episode = |start| logs::Episode {
            start,
            end: start + 10,
            retries: 3,
            fallbacks: 1,
        };
        let mut web = sample(200, Trigger::Web);
        web.marked_at = Some(197);
        let history = [
            sample(100, Trigger::Periodic),
            sample(103, Trigger::Retry),
            web,
        ];
        let events = correlate(vec![episode(10), episode(100), episode(230)], &history);
        assert_eq!(events.len(), 4);
        assert_eq!(events[0].sample.as_ref().unwrap().at, 200);
        assert!(events[1].web);
        assert_eq!(events[1].start, 197);
        assert_eq!(events[2].sample.as_ref().unwrap().at, 103);
        assert!(events[3].sample.is_none());
    }

    #[test]
    fn opt_in_survives_restart_and_history_can_expire_or_be_cleared() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let monitor = CodexMonitor::new(store.clone());
        assert!(!monitor.control.lock().enabled);
        monitor.set_enabled(true).unwrap();
        assert!(CodexMonitor::new(store.clone()).control.lock().enabled);
        let now = DAY * 2;
        for at in [now - DAY - 1, now - DAY, now] {
            store
                .save_codex_check(&sample(at, Trigger::Manual), &logs::Timeline::new())
                .unwrap();
        }
        let history = store.codex_history(now).unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].at, now - DAY);
        assert_eq!(history[1].evidence.web.http, Some(302));
        monitor.clear().unwrap();
        assert!(store.codex_history(now).unwrap().is_empty());
    }
}
