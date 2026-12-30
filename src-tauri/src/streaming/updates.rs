//! Sunshine has a separate release channel. No checks until the user opts
//! in or sets up a new managed host. No unattended service changes by default.
use super::{
    release::{self, Release},
    Result,
};
use crate::core::store::Store;
use serde::{Deserialize, Serialize};

const KEY: &str = "streaming_update_settings";
const STORAGE: &str = "无法保存串流更新设置。";
#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Preferences {
    pub daily: bool,
    pub automatic: bool,
    pub checked: i64,
    pub latest: Option<Release>,
    pub notice: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    attempted: Option<String>,
    retry_after: i64,
    decided: bool,
}
pub(super) fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
impl Preferences {
    pub fn load(store: &Store) -> Self {
        store
            .get_kv(KEY)
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, store: &Store) -> Result<()> {
        let s = serde_json::to_string(self).map_err(|_| STORAGE)?;
        store.set_kv(KEY, &s).map_err(|_| STORAGE.into())
    }
    pub fn select(&mut self, daily: bool, automatic: bool) {
        self.daily = daily;
        self.automatic = daily && automatic;
        self.decided = true;
        self.retry_after = 0;
        self.attempted = None;
        self.notice.clear()
    }
    pub fn enabled(&mut self, r: Release) {
        if !self.decided {
            self.select(true, false)
        }
        self.completed(r)
    }
    pub fn completed(&mut self, r: Release) {
        self.checked = now();
        self.latest = Some(r);
        self.retry_after = 0;
        self.notice.clear()
    }
    pub fn check(&mut self, store: &Store) -> Result<()> {
        match release::latest() {
            Ok(r) => {
                self.completed(r);
                self.save(store)
            }
            Err(e) => {
                self.retry_after = now() + 3600;
                self.notice = e.clone();
                self.save(store)?;
                Err(e)
            }
        }
    }
    pub fn due(&self, t: i64) -> bool {
        self.daily
            && (self.checked > t || t.saturating_sub(self.checked) >= 86400)
            && self.retry_after <= t
    }
    pub fn newer(&self, version: &str) -> bool {
        self.latest
            .as_ref()
            .and_then(|r| release::version(&r.version))
            .zip(release::version(version))
            .is_some_and(|(remote, local)| remote > local)
    }
    pub fn pending(&self, t: i64) -> bool {
        self.daily
            && self.automatic
            && t >= self.retry_after
            && self
                .latest
                .as_ref()
                .is_some_and(|r| self.attempted.as_ref() != Some(&r.version))
    }
    pub fn defer(&mut self) {
        self.retry_after = now() + 900;
        self.notice = "串流结束且电脑空闲后会再次尝试更新。".into()
    }
    pub fn attempted(&mut self) {
        self.attempted = self.latest.as_ref().map(|r| r.version.clone());
        self.notice = "已开始更新。如遇中断，请先重新检测。".into()
    }
}
