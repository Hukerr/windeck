//! Adapted from QuietShift v1.0.0 auto/native/components.rs (MIT).
//! Run on a supervisor worker. Keep this session private to the fixed parent.
//! The host must validate its own publisher, PE and capabilities before use.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{sync_channel, Receiver};
use std::time::Duration;

fn invalid() -> io::Error {
    io::Error::other("incomplete QuietShift component transaction")
}

fn checked(set: &Value) -> io::Result<()> {
    let hash = set["hash"].as_str().ok_or_else(invalid)?;
    let receipt = Path::new(set["receipt"].as_str().ok_or_else(invalid)?);
    if hash.len() != 64 || !receipt.is_absolute() || set["version"].as_u64().unwrap_or(0) == 0 {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(receipt)?
        .take((16 << 20) + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 16 << 20 || hash != format!("{:x}", Sha256::digest(&bytes)) {
        return Err(invalid());
    }
    Ok(())
}

/// This is an IPC client, not the source of privilege. Never pass a user path
/// to runas. Derive machine paths from your trusted install root and verify them.
pub struct ComponentSession {
    child: Child,
    _files: Vec<std::fs::File>,
    _job: std::os::windows::io::OwnedHandle,
    pub refused: bool,
    input: Option<ChildStdin>,
    output: Receiver<Value>,
    current: Value,
    pending: Option<String>,
}

impl ComponentSession {
    /// Use None for a component bundle. Only the old, verified supervisor may
    /// supply the actually running version during a bridge migration.
    pub fn open(dir: &Path, legacy: Option<&str>) -> io::Result<Self> {
        if !dir.is_absolute() {
            return Err(invalid());
        }
        let node = if cfg!(windows) { "node.exe" } else { "node" };
        let files = super::super::qs_bridge::verify(dir).ok_or_else(invalid)?;
        let mut command = Command::new(dir.join("runtime").join(node));
        command
            .current_dir(dir)
            .arg("--no-global-search-paths")
            .arg(dir.join(if cfg!(feature = "quietshift-local") {
                "local.cjs"
            } else {
                "windeck-session.cjs"
            }))
            .arg(format!("v{}", env!("CARGO_PKG_VERSION")))
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for name in [
            "SystemRoot",
            "SystemDrive",
            "USERPROFILE",
            "LOCALAPPDATA",
            "TEMP",
            "TMP",
            "HOME",
            "LANG",
            "DISPLAY",
            "XAUTHORITY",
            "DBUS_SESSION_BUS_ADDRESS",
        ] {
            if let Some(v) = std::env::var_os(name) {
                command.env(name, v);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        #[cfg(feature = "quietshift-local")]
        command
            .env("WINDECK_ACCEPTANCE", "1")
            .env("LOCALAPPDATA", super::super::local_root().join("profile"));
        command.env("QUIETSHIFT_NO_PROMPT", "1");
        let mut child = command.spawn()?;
        let job = super::super::qs_bridge::bind(&child).map_err(|_| {
            let _ = child.kill();
            let _ = child.wait();
            invalid()
        })?;
        let input = child.stdin.take();
        let mut reader = BufReader::new(child.stdout.take().ok_or_else(invalid)?);
        let (tx, output) = sync_channel(1);
        std::thread::spawn(move || loop {
            let mut line = Vec::new();
            if reader
                .by_ref()
                .take(2 << 20)
                .read_until(b'\n', &mut line)
                .is_err()
                || line.last() != Some(&b'\n')
            {
                break;
            }
            let Ok(msg) = serde_json::from_slice(&line) else {
                break;
            };
            if tx.send(msg).is_err() {
                break;
            }
        });
        let mut session = Self {
            child,
            _files: files,
            _job: job,
            refused: false,
            input,
            output,
            current: Value::Null,
            pending: None,
        };
        let hello = session.receive(Duration::from_secs(30))?;
        if hello["format"] != "quietshift/component-bridge/1" {
            return Err(invalid());
        }
        session.refused = hello["refused"] == true;
        session.current = hello["current"].clone();
        if session.current["legacy"] != true {
            checked(&session.current)?;
        } else if legacy.is_none() {
            return Err(invalid());
        }
        Ok(session)
    }

    fn receive(&mut self, timeout: Duration) -> io::Result<Value> {
        self.output.recv_timeout(timeout).map_err(|reason| {
            // A late response must never be mistaken for the next decision.
            self.input.take();
            let _ = self.child.kill();
            io::Error::other(format!("QuietShift IPC lost: {reason}"))
        })
    }

    fn command(&mut self, op: &str) -> io::Result<Value> {
        self.request(op, |_| false)
    }
    fn request(&mut self, op: &str, mut ask: impl FnMut(&Value) -> bool) -> io::Result<Value> {
        let line = json!({"op":op,"hash":self.pending});
        let out = self.input.as_mut().ok_or_else(invalid)?;
        writeln!(out, "{line}")?;
        out.flush()?;
        let deadline = Duration::from_secs(if matches!(op, "stage" | "retry-authorization") {
            600
        } else {
            30
        });
        let mut msg = self.receive(deadline)?;
        for _ in 0..4 {
            if msg.get("request").is_none() {
                break;
            }
            let answer = json!({"allow":ask(&msg)});
            let out = self.input.as_mut().ok_or_else(invalid)?;
            writeln!(out, "{answer}")?;
            out.flush()?;
            msg = self.receive(deadline)?;
        }
        if msg["ok"] != true {
            self.refused |= msg["code"] == "AUTHORIZATION";
            let code = msg["code"].as_str().unwrap_or("");
            if code.is_empty()
                || code.len() > 40
                || !code.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')
            {
                return Err(invalid());
            }
            return Err(io::Error::other(format!(
                "QuietShift component update: {code}"
            )));
        }
        Ok(msg["value"].clone())
    }

    pub fn current(&self) -> &Value {
        &self.current
    }

    /// retry_authorization is reserved for an explicit user retry.
    pub fn stage(
        &mut self,
        retry_authorization: bool,
        ask: impl FnMut(&Value) -> bool,
    ) -> io::Result<Value> {
        if self.pending.is_some() {
            return Err(invalid());
        }
        let reply = self.request(
            if retry_authorization {
                "retry-authorization"
            } else {
                "stage"
            },
            ask,
        )?;
        self.refused = reply["status"] == "declined";
        if reply["status"] == "trial" {
            if let Err(error) = checked(&reply["set"]) {
                self.input.take();
                return Err(io::Error::other(format!(
                    "QuietShift trial receipt: {}",
                    error.kind()
                )));
            }
            self.pending = Some(
                reply["set"]["hash"]
                    .as_str()
                    .ok_or_else(invalid)?
                    .to_owned(),
            );
        }
        Ok(reply)
    }

    /// Call after the real window, worker and service probes, with the old
    /// instance retained until the durable confirmation is acknowledged.
    pub fn finish(&mut self, healthy: bool) -> io::Result<&Value> {
        if self.pending.is_none() {
            return Err(invalid());
        }
        let value = self.command(if healthy { "confirm" } else { "rollback" })?;
        if healthy && value["hash"].as_str() != self.pending.as_deref() {
            return Err(invalid());
        }
        if value["legacy"] != true {
            checked(&value)?;
        }
        self.current = value;
        self.pending = None;
        Ok(&self.current)
    }

    pub fn failed_boot(&mut self) -> io::Result<&Value> {
        let value = self.command("failed-boot")?;
        if value["legacy"] != true {
            checked(&value)?;
        }
        self.current = value;
        Ok(&self.current)
    }
}

impl Drop for ComponentSession {
    fn drop(&mut self) {
        self.input.take();
        for _ in 0..50 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
