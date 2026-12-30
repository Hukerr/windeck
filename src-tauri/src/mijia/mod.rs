//! Optional, user-initiated Xiaomi Home widget. This is the only IPC boundary.
mod alerts;
mod cloud;
pub(crate) mod continuity;
mod device;
mod http;
#[cfg(test)]
mod tests;

use cloud::{Challenge, Session};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::State;
use uuid::Uuid;

type Result<T> = std::result::Result<T, &'static str>;
const PURPOSE: &[u8] = b"WinDeck-Mijia-Session-v1";

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Command {
    Begin,
    Poll {
        id: String,
    },
    Finish {
        id: String,
        remember: bool,
    },
    Cancel {
        id: String,
    },
    Disconnect,
    Connection,
    Remember {
        enabled: bool,
    },
    Snapshot,
    Inspect {
        key: String,
    },
    Favorite {
        key: String,
        enabled: bool,
    },
    Adjust {
        change: device::Adjustment,
    },
    Alerts {
        enabled: bool,
        english: bool,
    },
    #[serde(skip)]
    Monitor(Uuid),
    Control {
        control: device::Control,
    },
}

#[derive(Default)]
struct StateData {
    session: Option<Session>,
    challenge: Option<Challenge>,
    polling: Option<String>,
    remembered: bool,
    salt: [u8; 16],
    last_view: Vec<Value>,
    inventory: device::Inventory,
    bridge: Option<continuity::Bridge>,
}

impl StateData {
    fn restore(&mut self, path: &Path) -> Result<bool> {
        if self.session.is_none() {
            self.session = load(path)?;
            self.remembered = self.session.is_some();
            self.salt = *Uuid::new_v4().as_bytes();
        }
        Ok(self.session.is_some())
    }

    fn invalidate_bridge(&mut self) {
        if let Some(bridge) = self.bridge.take() {
            bridge.revoke();
        }
    }
}

pub(crate) struct Controller {
    data: Mutex<StateData>,
    alerts: Mutex<Option<alerts::Watch>>,
    file: PathBuf,
}

impl Default for Controller {
    fn default() -> Self {
        Self {
            data: Mutex::default(),
            alerts: Mutex::default(),
            file: crate::profile_dir().join("mijia-session.dpapi"),
        }
    }
}

fn remove(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("storage"),
    }
}

#[cfg(windows)]
fn save(path: &Path, session: &Session) -> Result<()> {
    let text = serde_json::to_string(session).map_err(|_| "storage")?;
    let encrypted = crate::core::dpapi::protect(&text, PURPOSE).map_err(|_| "storage")?;
    crate::core::win_util::atomic_write_str(path, &encrypted).map_err(|_| "storage")
}

#[cfg(windows)]
fn load(path: &Path) -> Result<Option<Session>> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("storage"),
    };
    if !meta.is_file()
        || meta.len() > 32768
        || crate::core::win_util::is_reparse_point_or_symlink(path)
    {
        return Err("storage");
    }
    let raw = std::fs::read_to_string(path).map_err(|_| "storage")?;
    let text = crate::core::dpapi::unprotect(&raw, PURPOSE).ok_or("storage")?;
    let session: Session = serde_json::from_str(&text).map_err(|_| "storage")?;
    session.validate().map_err(|_| "storage")?;
    Ok(Some(session))
}

#[cfg(not(windows))]
fn load(_: &Path) -> Result<Option<Session>> {
    Ok(None)
}
#[cfg(not(windows))]
fn save(_: &Path, _: &Session) -> Result<()> {
    Err("platform")
}

impl Controller {
    fn run(&self, request: Command, http: &impl http::Transport) -> Result<Value> {
        // Never queue a second appliance command. Polling only stages a login;
        // the still-mounted widget must acknowledge it before it can be used.
        let mut state = if matches!(request, Command::Cancel { .. } | Command::Disconnect) {
            self.data.lock()
        } else {
            self.data.try_lock().ok_or("busy")?
        };
        if state.challenge.as_ref().is_some_and(|c| !c.valid(&c.id)) {
            state.challenge = None;
        }
        match request {
            Command::Begin => {
                state.challenge = None;
                state.polling = None;
                let (challenge, view) = cloud::begin(http)?;
                state.challenge = Some(challenge);
                Ok(view)
            }
            Command::Poll { id } => {
                if !state.challenge.as_ref().is_some_and(|q| q.valid(&id)) {
                    return Err("expired");
                }
                // A long poll can outlive the dialog. Cancel, disconnect and a
                // replacement login must be able to invalidate it immediately.
                let mut pending = state.challenge.take().ok_or("expired")?;
                state.polling = Some(id.clone());
                drop(state);
                let ready = pending.poll(http);
                let mut state = self.data.lock();
                if state.polling.as_ref() != Some(&id) {
                    return Err("expired");
                }
                state.polling = None;
                let ready = ready?;
                if !pending.valid(&id) {
                    return Err("expired");
                }
                state.challenge = Some(pending);
                Ok(json!(ready))
            }
            Command::Finish { id, remember } => {
                let ready = state
                    .challenge
                    .as_mut()
                    .filter(|q| q.valid(&id))
                    .ok_or("expired")?;
                let session = ready.session.take().ok_or("login")?;
                if remember {
                    save(&self.file, &session)?;
                } else {
                    remove(&self.file)?;
                }
                state.invalidate_bridge();
                self.stop_alerts();
                *state = StateData {
                    session: Some(session),
                    remembered: remember,
                    salt: *Uuid::new_v4().as_bytes(),
                    ..Default::default()
                };
                Ok(Value::Null)
            }
            Command::Cancel { id } => {
                if state.polling.as_ref() == Some(&id) {
                    state.polling = None;
                }
                if state.challenge.as_ref().is_some_and(|q| q.id == id) {
                    state.challenge = None;
                }
                Ok(Value::Null)
            }
            Command::Disconnect => {
                remove(&self.file)?;
                state.invalidate_bridge();
                self.stop_alerts();
                *state = StateData::default();
                Ok(Value::Null)
            }
            // This read is local. A failed cloud request must not be
            // interpreted as evidence that the user has signed out.
            Command::Connection => {
                if !state.restore(&self.file)? {
                    return Ok(Value::Null);
                }
                Ok(json!({"remembered":state.remembered,"alerts":self.alerts.lock().is_some()}))
            }
            Command::Remember { enabled } => {
                if state.polling.is_some() || state.challenge.is_some() {
                    return Err("busy");
                }
                let session = state.session.as_ref().ok_or("session")?;
                if enabled {
                    save(&self.file, session)?;
                } else {
                    remove(&self.file)?;
                }
                state.invalidate_bridge();
                state.remembered = enabled;
                Ok(Value::Null)
            }
            Command::Alerts { .. } => Err("unsupported"),
            Command::Snapshot | Command::Monitor(_) => {
                if let Command::Monitor(id) = request {
                    if state.session.is_none() {
                        return Err("stopped");
                    }
                    if !self.due(id)? || state.challenge.is_some() || state.polling.is_some() {
                        return Ok(Value::Null);
                    }
                }
                state.restore(&self.file)?;
                let state = &mut *state;
                let Some(session) = &state.session else {
                    return Ok(Value::Null);
                };
                let (devices, partial) = match state.inventory.snapshot(
                    &cloud::Connection(session, http),
                    &state.salt,
                    Some(session),
                ) {
                    Err("session") => {
                        state.invalidate_bridge();
                        self.stop_alerts();
                        state.last_view.clear();
                        return Err("session");
                    }
                    Err(e) => {
                        state.last_view.clear();
                        return Err(e);
                    }
                    Ok(devices) => devices,
                };
                let alerts = self.observe(&devices);
                if matches!(request, Command::Monitor(_)) {
                    return Ok(Value::Null);
                }
                state.last_view = devices;
                Ok(
                    json!({"remembered":state.remembered,"alerts":alerts,"devices":state.last_view,"partial":partial}),
                )
            }
            Command::Inspect { key } => {
                let state = &mut *state;
                let row = state
                    .last_view
                    .iter_mut()
                    .find(|r| r["key"] == key && r["generic"].is_object())
                    .ok_or("changed")?;
                row["revision"] = json!("");
                let session = state.session.as_ref().ok_or("session")?;
                let item =
                    state
                        .inventory
                        .inspect(&cloud::Connection(session, http), &key, session)?;
                *row = item.clone();
                Ok(item)
            }
            Command::Favorite { key, enabled } => {
                let state = &mut *state;
                let item = state
                    .last_view
                    .iter_mut()
                    .find(|r| r["key"] == key)
                    .ok_or("changed")?;
                let session = state.session.as_mut().ok_or("session")?;
                let token = state.inventory.favorite_key(&key, session)?;
                let old = session.favorites.clone();
                if enabled && !old.contains(&token) && old.len() >= 64 {
                    return Err("capacity");
                }
                session.favorites.retain(|v| v != &token);
                if enabled {
                    session.favorites.push(token);
                }
                if state.remembered && save(&self.file, session).is_err() {
                    session.favorites = old;
                    return Err("storage");
                }
                item["favorite"] = json!(enabled);
                state.invalidate_bridge();
                Ok(Value::Null)
            }
            Command::Adjust { change } => {
                if state.polling.is_some() || state.challenge.is_some() {
                    return Err("busy");
                }
                let state = &mut *state;
                let session = state.session.as_ref().ok_or("session")?;
                state.inventory.adjust(
                    &cloud::Connection(session, http),
                    &state.salt,
                    &mut state.last_view,
                    change,
                )
            }
            Command::Control { control } => {
                if state.polling.is_some() || state.challenge.is_some() {
                    return Err("busy");
                }
                control.take_offer(&mut state.last_view)?;
                let session = state.session.as_ref().ok_or("session")?;
                device::control(&cloud::Connection(session, http), &state.salt, control)
            }
        }
    }
}

#[tauri::command]
pub(crate) async fn mijia(
    window: tauri::WebviewWindow,
    state: State<'_, Arc<Controller>>,
    request: Command,
    _flight: crate::quietshift::Work,
) -> std::result::Result<Value, &'static str> {
    if window.label() != crate::tray::MAIN_WINDOW_LABEL {
        return Err("denied");
    }
    let controller = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _work = _flight;
        if let Command::Alerts { enabled, english } = request {
            return controller.set_alerts(enabled, english);
        }
        controller.run(request, &http::System)
    })
    .await
    .map_err(|_| "system")?
}
