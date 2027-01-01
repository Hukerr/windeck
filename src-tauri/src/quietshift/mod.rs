//! WinDeck's composable native adapter to QuietShift Auto.
//! The signed entry owns the single-instance listener. Only the engaged child
//! may open SQLite, register a tray or accept business commands.
#[cfg(feature = "quietshift-local")]
#[path = "../../../tests/quietshift-desktop.rs"]
mod acceptance;
pub(crate) mod host;
mod image;
mod sets;
pub(crate) use sets::worker;
mod upgrade;
mod native {
    // The generated modules are copied from a verified, immutable selection.
    include!(concat!(env!("OUT_DIR"), "/windeck_qs.rs"));
    // Only this transport needs the bidirectional WinDeck permission handshake.
    pub(super) mod components;
}
mod peer;
mod platform;
mod publisher;
mod qs_bridge;
mod schedule;
mod supervisor;
#[cfg(test)]
mod tests;

use crate::{core::types::DEFAULT_UPDATE_SECONDS, AppState};
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, Read},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        OnceLock,
    },
};
use tauri::{AppHandle, Manager, WebviewWindow};

type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn require(ok: bool) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err("QuietShift validation failed".into())
    }
}
const PROTOCOL: &str = "quietshift/desktop/1";
const LIMIT: usize = 1024 * 1024;
const CHOICE: &str = "quietshift.enabled.v1";
const SEALED: usize = usize::MAX;
// Serialize channel selection with the previous updater's check/start entry
// points. Downloads that outlive a call also set legacy_busy() until finished.
static CHANNEL: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
pub fn legacy_access() -> Option<parking_lot::MutexGuard<'static, ()>> {
    let guard = CHANNEL.try_lock()?;
    (!managed()).then_some(guard)
}
// Only the installed supervisor advertises its clock capabilities.
static SECOND_CLOCK: AtomicBool = AtomicBool::new(false);
static WORK: AtomicUsize = AtomicUsize::new(0);
static PARENT: OnceLock<(u32, PathBuf)> = OnceLock::new();
static ENROLLED: AtomicBool = AtomicBool::new(false);
static PHASE: parking_lot::Mutex<&'static str> = parking_lot::Mutex::new("idle");

pub fn entry() -> io::Result<PathBuf> {
    match PARENT.get() {
        Some((_, p)) => Ok(p.clone()),
        None => std::env::current_exe(),
    }
}
/// A legacy launcher still hosts the worker. A component installation uses
/// only the worker identified by this process's independently verified set.
pub(crate) fn entry_version() -> Option<String> {
    if sets::running() {
        return sets::worker_version();
    }
    if sets::layout(&entry().ok()?.parent()?.join("qs-bridge")) {
        return None;
    }
    match PARENT.get() {
        Some((_, path)) => platform::file_version(path).ok(),
        None => Some(env!("CARGO_PKG_VERSION").into()),
    }
}
pub fn entry_pid() -> u32 {
    PARENT.get().map_or_else(std::process::id, |p| p.0)
}
pub fn controlled() -> bool {
    PARENT.get().is_some()
}
fn managed_session(enrolled: bool, grouped: bool, alternate_host: bool) -> bool {
    // A fresh installation already boots a component slot. That does not
    // imply consent or take the legacy "check manually" UI away from users
    // who elected to keep their existing preferences.
    enrolled || (!grouped && alternate_host)
}
pub fn managed() -> bool {
    controlled()
        && managed_session(
            ENROLLED.load(Ordering::Acquire),
            sets::running(),
            entry().ok() != std::env::current_exe().ok(),
        )
}
pub fn sealed() -> bool {
    WORK.load(Ordering::Acquire) == SEALED
}

pub fn local_root() -> PathBuf {
    #[cfg(feature = "quietshift-local")]
    return PathBuf::from(env!("WINDECK_LOCAL_CONFIG"))
        .parent()
        .unwrap()
        .to_owned();
    #[cfg(not(feature = "quietshift-local"))]
    PathBuf::new()
}
fn cache_path() -> PathBuf {
    crate::profile_dir().join("quietshift")
}
fn serial() -> u64 {
    image::serial(env!("CARGO_PKG_VERSION")).expect("canonical package version")
}

pub fn context() -> tauri::Context<tauri::Wry> {
    let c = tauri::generate_context!();
    #[cfg(feature = "quietshift-local")]
    let c = {
        let mut c = c;
        c.config_mut().identifier = "local.windeck.acceptance".into();
        c
    };
    // A launcher with a redirected local profile must not forward windows or
    // WebView state to an instance using a different database. Retain the
    // existing identity for normal profiles (including upgrades from 0.2.7).
    #[cfg(not(feature = "quietshift-local"))]
    let c = {
        let mut c = c;
        if let Some(suffix) = platform::redirected_profile() {
            c.config_mut()
                .identifier
                .push_str(&format!(".profile-{suffix}"));
        }
        c
    };
    c
}

pub fn start(args: &[String]) -> bool {
    let Ok(me) = std::env::current_exe() else {
        return false;
    };
    if args.get(1).map(String::as_str) == Some("--quietshift-host") {
        let Ok(parent) = platform::parent() else {
            std::process::exit(71)
        };
        let _ = PARENT.set(parent);
        return false;
    }
    // A cache image is never a persistent entry point, including on double click.
    if me.starts_with(cache_path()) || sets::slot_path(&me) {
        std::process::exit(72)
    }
    if cfg!(feature = "quietshift-local")
        && (!platform::standard() || !me.starts_with(local_root()))
    {
        std::process::exit(73)
    }
    if !platform::standard()
        || (!cfg!(feature = "quietshift-local")
            && (cfg!(debug_assertions) || !publisher::verify(&me)))
    {
        return false;
    }
    if args.get(1).map(String::as_str) == Some("--quietshift-import") {
        if let Err(e) = upgrade::receive() {
            trace(&format!("migration {e}"));
            std::process::exit(74)
        }
        return true;
    }
    supervisor::run(args, None);
    true
}

fn read_line(input: &mut impl BufRead) -> Result<Value> {
    loop {
        let mut line = Vec::new();
        let len = input
            .by_ref()
            .take(LIMIT as u64 + 2)
            .read_until(b'\n', &mut line)
            .map_err(err)?;
        require(len > 0 && len <= LIMIT + 1 && line.last() == Some(&b'\n'))?;
        if len > 1 {
            return serde_json::from_slice(&line).map_err(err);
        }
    }
}

// A command guard lives across async awaits, even when the original WebView
// goes away. Admission and the last snapshot share one atomic boundary.
pub(crate) struct Work;
impl Work {
    pub fn begin() -> Result<Self> {
        WORK.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1))
            .map_err(|_| "handoff in progress")?;
        Ok(Self)
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        WORK.fetch_sub(1, Ordering::Release);
    }
}
impl<'a> tauri::ipc::CommandArg<'a, tauri::Wry> for Work {
    fn from_command(
        _: tauri::ipc::CommandItem<'a, tauri::Wry>,
    ) -> std::result::Result<Self, tauri::ipc::InvokeError> {
        Self::begin().map_err(Into::into)
    }
}

// A decline leaves legacy preferences alone. Switching off after opt-in
// must not quietly revive a previously enabled legacy background download.
#[derive(Debug, PartialEq, Eq)]
enum Preference {
    Undecided,
    Legacy,
    Active,
    Paused,
}
impl Preference {
    fn read(store: &crate::core::store::Store) -> Self {
        match store.get_kv(CHOICE) {
            Ok(None) => Self::Undecided,
            Ok(Some(v)) if v == "true" => Self::Active,
            Ok(Some(v)) if v == "false" => Self::Legacy,
            _ => Self::Paused, // also fail closed on an unreadable choice
        }
    }
    fn enrolled(&self) -> bool {
        matches!(self, Self::Active | Self::Paused)
    }
    fn next(&self, enabled: bool) -> &'static str {
        match (enabled, self.enrolled()) {
            (true, _) => "true",
            (false, true) => r#""paused""#,
            (false, false) => "false",
        }
    }
}
pub fn allow_legacy_background(store: &crate::core::store::Store) -> bool {
    let pref = Preference::read(store);
    !pref.enrolled() && !(controlled() && pref == Preference::Undecided)
}

fn policy(state: &AppState) -> Value {
    let pref = Preference::read(state.engine.store());
    let choice = (pref != Preference::Undecided).then_some(pref == Preference::Active);
    let settings = state.engine.get_settings().ok();
    let authorized = controlled() && choice == Some(true) && settings.is_some();
    let enabled = authorized && settings.as_ref().is_some_and(|s| s.auto_check_updates);
    let seconds = settings.map_or(DEFAULT_UPDATE_SECONDS, |s| s.update_check_interval_seconds);
    ENROLLED.store(pref.enrolled(), Ordering::Release);
    json!({"available":controlled(),"choice":choice,"enabled":enabled,"managed":managed(),
        "authorized":authorized, "seconds":seconds, "hours":seconds.div_ceil(3600),
        "supportsSeconds":SECOND_CLOCK.load(Ordering::Acquire),
        "retryRequired": sets::DECLINED.load(Ordering::Acquire) || upgrade::declined(),
        "portableInstall":upgrade::portable_offer(), "phase":*PHASE.lock()})
}
#[tauri::command]
pub fn quietshift_status(
    window: WebviewWindow,
    state: tauri::State<'_, AppState>,
) -> Result<Value> {
    require(window.label() == "main")?;
    let mut status = policy(&state);
    if status["authorized"] == true {
        let checked =
            schedule::last_check(&cache_path()).filter(|&t| t <= chrono::Utc::now().timestamp());
        status["lastCheck"] = json!(checked);
    }
    Ok(status)
}
#[tauri::command]
pub fn quietshift_choose(
    window: WebviewWindow,
    state: tauri::State<'_, AppState>,
    enabled: bool,
    _work: Work,
) -> Result<Value> {
    require(window.label() == "main" && controlled() && platform::standard())?;
    let _channel = CHANNEL.try_lock().ok_or("update check in progress")?;
    if enabled {
        state.engine.get_settings().map_err(err)?;
        require(!crate::core::updater::legacy_busy())?;
    }
    let store = state.engine.store();
    store
        .set_kv(CHOICE, Preference::read(store).next(enabled))
        .map_err(err)?;
    let p = policy(&state);
    host::event("policy", p.clone());
    crate::tray::sync_tray_update_status(window.app_handle(), &state.engine.get_update_overview());
    Ok(p)
}
#[tauri::command]
pub fn quietshift_retry(
    window: WebviewWindow,
    state: tauri::State<'_, AppState>,
    _work: Work,
) -> Result<()> {
    require(
        window.label() == "main"
            && controlled()
            && platform::standard()
            && policy(&state)["enabled"] == true,
    )?;
    if sets::running() {
        require(sets::DECLINED.load(Ordering::Acquire))?;
        sets::RETRY.store(true, Ordering::Release);
        changed(window.app_handle());
    } else {
        upgrade::request()?;
    }
    Ok(())
}
pub fn changed(app: &AppHandle) {
    if controlled() {
        if let Some(state) = app.try_state::<AppState>() {
            host::event("policy", policy(&state));
        }
    }
}
pub fn quitting() {
    if controlled() {
        host::event("quit", Value::Null)
    }
}
pub fn trace(line: &str) {
    #[cfg(feature = "quietshift-local")]
    {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(local_root().join("acceptance.log"))
        {
            let _ = writeln!(
                f,
                "{} {} {}",
                chrono::Utc::now().timestamp_millis(),
                std::process::id(),
                line
            );
        }
    }
    #[cfg(not(feature = "quietshift-local"))]
    let _ = line;
}
