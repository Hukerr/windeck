//! One application timer per installed supervisor. The bridge calculates a
//! delay only when a check completes, a preference changes or connectivity returns.
use super::image;
use crate::core::types::MAX_UPDATE_SECONDS;
use serde_json::Value;
use std::{
    cell::OnceCell,
    path::Path,
    time::{Duration, Instant},
};

const CURRENT: &str = "last-check";
const PREVIOUS: &str = "last-check.previous";
const LEGACY_MIN: u64 = 24 * 3600;

fn hours(policy: &Value) -> u64 {
    policy["hours"].as_u64().unwrap_or(24).clamp(1, 168) * 3600
}

// None means no authority to run either channel. Some(0) disables only
// automatic application checks. The SDK clock does not inherit that interval.
pub(super) fn selection(p: &Value) -> Option<u32> {
    if p.get("authorized").unwrap_or(&p["enabled"]) != true {
        return None;
    }
    match p["enabled"].as_bool()? {
        false => Some(0),
        true if p.get("seconds").is_none() => Some(hours(p) as u32),
        true => u32::try_from(p["seconds"].as_u64()?)
            .ok()
            .filter(|s| (1..=MAX_UPDATE_SECONDS).contains(s)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Event {
    Startup,
    Normal,
    Online,
}
impl Event {
    pub fn name(self) -> &'static str {
        match self {
            Self::Startup => "startup",
            Self::Normal => "normal",
            Self::Online => "online",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sync {
    Initial,
    Edit,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Request {
    pub seconds: u32,
    pub event: Event,
    pub failures: u32,
    pub sync: Sync,
    revision: u64,
}
impl Request {
    // Same bounds as QuietShift Auto bootstrap/policy.cjs delayFor. Validate
    // returned plans and support the standalone signed portable executable.
    pub fn bounds(self) -> (u64, u64) {
        let ms = u64::from(self.seconds) * 1000;
        if ms == 0 {
            return (0, 0);
        }
        if self.event != Event::Normal {
            return (0, 2000.min(ms / 10));
        }
        let base = (ms << self.failures.min(17)).min(ms.max(86_400_000));
        (base, base + 60_000.min(base / 10))
    }

    pub fn portable(self) -> Option<Duration> {
        if self.seconds == 0 {
            return None;
        }
        let (lo, hi) = self.bounds();
        Some(Duration::from_millis(
            lo + (uuid::Uuid::new_v4().as_u128() % u128::from(hi - lo + 1)) as u64,
        ))
    }
}

// The installed QuietShift bridge supplies the SDK plan. This state machine shares
// the supervisor's serial worker with Clock but has no app preferences or jitter.
#[derive(Default)]
pub(super) enum SdkClock {
    #[default]
    Unplanned,
    Disabled,
    Waiting {
        interval: Duration,
        due: Instant,
    },
    Checking {
        interval: Duration,
        reconnected: bool,
    },
}

impl SdkClock {
    pub fn configure(&mut self, plan: Option<Duration>, now: Instant) {
        *self = match plan {
            Some(interval) => Self::Waiting { interval, due: now },
            None => Self::Disabled,
        };
    }

    // Only a false -> true transition calls this. Coalesce events while
    // waiting behind an application operation or an in-flight SDK check.
    pub fn reconnected(&mut self, now: Instant) {
        match self {
            Self::Waiting { due, .. } => *due = now,
            Self::Checking { reconnected, .. } => *reconnected = true,
            _ => {}
        }
    }

    pub fn take_due(&mut self, online: bool, now: Instant) -> bool {
        if let Self::Waiting { interval, due } = *self {
            if online && now >= due {
                *self = Self::Checking {
                    interval,
                    reconnected: false,
                };
                return true;
            }
        }
        false
    }

    pub fn finish(&mut self, success: bool, now: Instant) {
        if let Self::Checking {
            interval,
            reconnected,
        } = *self
        {
            let due = if reconnected && !success {
                now
            } else {
                now + interval
            };
            *self = Self::Waiting { interval, due };
        }
    }
}

pub(super) struct Clock {
    selection: Option<u32>,
    online: bool,
    failures: u32,
    last: Option<Instant>,
    next: Option<Instant>,
    pending: Option<Event>,
    sync: Sync,
    revision: u64,
    pub invalid: bool,
}

impl Clock {
    pub fn new(online: bool) -> Self {
        Self {
            selection: None,
            online,
            failures: 0,
            last: None,
            next: None,
            pending: None,
            sync: Sync::None,
            revision: 0,
            invalid: false,
        }
    }
    pub fn enabled(&self) -> bool {
        self.selection.is_some_and(|s| s > 0) && !self.invalid
    }
    pub fn authorized(&self) -> bool {
        self.selection.is_some()
    }
    pub fn online(&self) -> bool {
        self.online
    }

    fn reset(&mut self, event: Event) {
        self.next = None;
        self.revision = self.revision.wrapping_add(1);
        self.pending = Some(event);
    }

    pub fn select(&mut self, selection: Option<u32>) {
        if self.selection == selection {
            return;
        }
        let prev = self.selection;
        self.selection = selection;
        self.sync = if prev.is_none() {
            Sync::Initial
        } else {
            Sync::Edit
        };
        self.invalid = false;
        self.reset(if prev.is_some_and(|s| s > 0) && self.last.is_some() {
            Event::Normal
        } else {
            Event::Startup
        });
    }

    pub fn network(&mut self, online: bool) {
        if self.online == online {
            return;
        }
        self.online = online;
        self.reset(Event::Online);
    }

    // Only the supervisor's single worker may take a request. While it is
    // busy, edits replace pending plans and never start a parallel timer.
    pub fn request(&mut self) -> Option<Request> {
        let seconds = self.selection?;
        if self.invalid || (self.sync == Sync::None && (!self.online || seconds == 0)) {
            return None;
        }
        Some(Request {
            seconds,
            event: self.pending.take()?,
            failures: self.failures,
            sync: self.sync,
            revision: self.revision,
        })
    }

    pub fn apply(&mut self, req: Request, delay: super::Result<Option<Duration>>, now: Instant) {
        if self.revision != req.revision {
            return;
        }
        self.sync = Sync::None;
        let Ok(delay) = delay else {
            self.invalid = true;
            self.next = None;
            return;
        };
        self.invalid = false;
        if self.online && req.seconds != 0 {
            // An edit must not restart a full interval or redraw jitter on every UI poll.
            let anchor = if req.event == Event::Normal {
                self.last.unwrap_or(now)
            } else {
                now
            };
            self.next = delay.map(|d| anchor + d);
        }
    }

    pub fn take_due(&mut self, now: Instant) -> bool {
        if self.online
            && !self.invalid
            && self.selection.is_some_and(|s| s > 0)
            && self.next.is_some_and(|deadline| now >= deadline)
        {
            self.next = None;
            return true;
        }
        false
    }

    pub fn finish(&mut self, success: bool, now: Instant) {
        self.last = Some(now);
        self.failures = if success {
            0
        } else {
            (self.failures + 1).min(17)
        };
        let reconnected = self.pending == Some(Event::Online);
        self.reset(if reconnected && !success {
            Event::Online
        } else {
            Event::Normal
        });
    }
}

// Local network status only. Do not contact a probe service or change system
// settings. Unknown/hidden network status keeps the last observed state.
#[cfg(not(feature = "quietshift-local"))]
pub(super) fn connected() -> Option<bool> {
    use windows::Win32::{
        Foundation::NO_ERROR,
        NetworkManagement::IpHelper::GetNetworkConnectivityHint,
        Networking::WinSock::{
            NetworkConnectivityLevelHintHidden, NetworkConnectivityLevelHintNone,
            NetworkConnectivityLevelHintUnknown, NL_NETWORK_CONNECTIVITY_HINT,
        },
    };
    let mut hint = NL_NETWORK_CONNECTIVITY_HINT::default();
    if unsafe { GetNetworkConnectivityHint(&mut hint) } != NO_ERROR
        || hint.ConnectivityLevel == NetworkConnectivityLevelHintUnknown
        || hint.ConnectivityLevel == NetworkConnectivityLevelHintHidden
    {
        return None;
    }
    Some(hint.ConnectivityLevel != NetworkConnectivityLevelHintNone)
}

#[cfg(feature = "quietshift-local")]
pub(super) fn connected() -> Option<bool> {
    // The acceptance build has a local file feed and an isolated profile.
    Some(!super::local_root().join("network-down").exists())
}

fn read(root: &Path, file: &str) -> Option<i64> {
    let bytes = image::read(&root.join(file), 32).ok()?;
    std::str::from_utf8(&bytes)
        .ok()?
        .parse()
        .ok()
        .filter(|&n| n > 0)
}

pub(super) fn last_check(root: &Path) -> Option<i64> {
    read(root, CURRENT).or_else(|| read(root, PREVIOUS))
}

pub(super) fn remaining(period: u64, last: Option<i64>, now: i64) -> u64 {
    match last {
        Some(t) if t <= now => period.saturating_sub(now.saturating_sub(t) as u64),
        _ => 0,
    }
}

// v0.2.8 and v0.2.9 launchers stay installed after a host update. They poll
// policy every five seconds but enforce a 24 h floor whenever they read
// last-check. Cache the timestamp between phase notifications, including in
// the tray. Never change the user's consent event or the UI's policy.
#[derive(Default)]
pub(super) struct LegacyTimer(OnceCell<Option<i64>>);

impl LegacyTimer {
    pub(super) fn reset(&mut self) {
        self.0.take();
    }

    pub(super) fn apply(&mut self, policy: &mut Value, root: &Path, now: i64) {
        if policy["enabled"] != true {
            return;
        }
        let interval = hours(policy);
        let last = *self.0.get_or_init(|| last_check(root));
        if remaining(interval, last, now) > 0 {
            policy["enabled"] = false.into();
        } else if interval < LEGACY_MIN && remaining(LEGACY_MIN, last, now) > 0 {
            // Consume an expired short timer exactly once. Preserve the actual
            // success time for display, restarts and later interval changes.
            // One off/on poll rearms the old launcher even if the user just
            // shortened a running timer. Its download and retries stay native.
            if read(root, CURRENT) == last
                && std::fs::rename(root.join(CURRENT), root.join(PREVIOUS)).is_ok()
            {
                self.reset();
                policy["enabled"] = false.into();
            }
        }
    }
}
