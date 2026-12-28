//! Check times are shared by the signed launcher and the replaceable host.
use super::image;
use crate::core::types::{update_hours, DEFAULT_UPDATE_HOURS};
use serde_json::Value;
use std::{cell::OnceCell, path::Path};

const CURRENT: &str = "last-check";
const PREVIOUS: &str = "last-check.previous";
const LEGACY_MIN: u64 = 24 * 3600;

pub(super) fn period(policy: &Value) -> u64 {
    let hours = policy["hours"]
        .as_u64()
        .and_then(|h| u32::try_from(h).ok())
        .unwrap_or(DEFAULT_UPDATE_HOURS);
    u64::from(update_hours(hours)) * 3600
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
        let interval = period(policy);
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
