use super::*;
use std::{
    fs::File,
    io::{BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

pub struct Peer {
    child: Child,
    input: Option<ChildStdin>,
    replies: mpsc::Receiver<Value>,
    ticket: u64,
    pub checkpoint: Arc<parking_lot::Mutex<Value>>,
    pub consent: Arc<AtomicBool>,
    pub policy_dirty: Arc<AtomicBool>,
    pub quit: Arc<AtomicBool>,
    pub version: u64,
    _image: File,
}
impl Peer {
    pub fn pid(&self) -> u32 {
        self.child.id()
    }
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
    pub fn wait(&mut self, ms: u64) -> bool {
        let deadline = Instant::now() + Duration::from_millis(ms);
        while self.alive() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(15));
        }
        !self.alive()
    }
    pub fn start(cache: &Path, raw: Option<&[u8]>) -> Result<Self> {
        Self::spawn(cache, raw, None, false)
    }
    pub fn grouped(cache: &Path, set: &Value, trial: bool) -> Result<Self> {
        Self::spawn(cache, None, Some(set), trial)
    }
    fn spawn(cache: &Path, raw: Option<&[u8]>, set: Option<&Value>, trial: bool) -> Result<Self> {
        require(platform::standard())?;
        let (path, version, guard) = if let Some(set) = set {
            let b = sets::resolve(set)?;
            (b.exe, b.version, b.host)
        } else if let Some(raw) = raw {
            let doc = image::decode(raw)?;
            require(doc.version > serial())?;
            (doc.path(cache), doc.version, doc.lock_host(cache)?)
        } else {
            let path = entry().map_err(err)?;
            let guard = File::open(&path).map_err(err)?;
            (path, serial(), guard)
        };
        let mut child = Command::new(&path)
            .arg("--quietshift-host")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .env_remove("QS_NATIVE_BOOT")
            .env_remove("QUIETSHIFT_SIGNING_KEY")
            .spawn()
            .map_err(err)?;
        trace(&format!("spawn pid={} version={version}", child.id()));
        let mut rd = BufReader::new(child.stdout.take().ok_or("pipe")?);
        let input = child.stdin.take();
        let (tx, replies) = mpsc::sync_channel(8);
        let consent = Arc::new(AtomicBool::new(false));
        let policy_dirty = Arc::new(AtomicBool::new(true));
        let quit = Arc::new(AtomicBool::new(false));
        let checkpoint = Arc::new(parking_lot::Mutex::new(Value::Null));
        {
            let consent = consent.clone();
            let policy_dirty = policy_dirty.clone();
            let quit = quit.clone();
            let cp = checkpoint.clone();
            std::thread::spawn(move || {
                while let Ok(msg) = read_line(&mut rd) {
                    let data = &msg["data"];
                    match msg["event"].as_str() {
                        Some("state")
                            if data["state"]["schema"] == 1 && data["bounds"].is_object() =>
                        {
                            *cp.lock() = data.clone();
                        }
                        Some("detached") => {
                            *cp.lock() = json!({"state":null,"bounds":null});
                        }
                        Some("policy") => {
                            // The interval's "off" leaves the authorized SDK clock and
                            // in-progress handoffs intact. Revoking consent stops both.
                            let authorized = data.get("authorized").unwrap_or(&data["enabled"]);
                            consent.store(authorized == true, Ordering::Release);
                            policy_dirty.store(true, Ordering::Release);
                        }
                        Some("quit") => {
                            quit.store(true, Ordering::Release);
                            consent.store(false, Ordering::Release);
                        }
                        None if msg["id"].is_u64() => {
                            if tx.send(msg).is_err() {
                                break;
                            }
                        }
                        _ => break,
                    }
                }
                consent.store(false, Ordering::Release);
            });
        }
        let mut p = Self {
            child,
            input,
            replies,
            ticket: 0,
            checkpoint,
            quit,
            consent,
            policy_dirty,
            version,
            _image: guard,
        };
        let hi = p.call(
            "hello",
            json!({"protocol":PROTOCOL,"minSeconds":1,"set":set,"trial":trial}),
        )?;
        require(hi["pid"] == p.pid() && hi["version"] == version && hi["protocol"] == PROTOCOL)?;
        Ok(p)
    }
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.ticket += 1;
        let mut data =
            serde_json::to_vec(&json!({"id":self.ticket,"method":method,"params":params}))
                .map_err(err)?;
        require(data.len() <= LIMIT)?;
        data.push(b'\n');
        self.input
            .as_mut()
            .ok_or("host closed")?
            .write_all(&data)
            .map_err(err)?;
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let msg = self
                .replies
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .map_err(|e| format!("{method}: {e}"))?;
            if msg["id"].as_u64().unwrap_or(0) < self.ticket {
                continue;
            }
            require(msg["id"] == self.ticket && msg.get("error").is_none())?;
            return msg
                .get("result")
                .cloned()
                .ok_or_else(|| "no response".into());
        }
    }
    pub fn ok(&mut self, op: &str, data: Value) -> Result<()> {
        require(self.call(op, data)? == true)
    }
    pub fn phase(&mut self, name: &str) {
        trace(name);
        let _ = self.ok("phase", json!(name));
    }
    pub fn activate(&mut self, saved: Value) -> Result<()> {
        *self.checkpoint.lock() = saved.clone();
        if saved["bounds"]["focus"] == true {
            platform::allow_focus(self.pid());
        }
        self.ok("show", json!({"takeFocus":saved["bounds"]["focus"]}))?;
        self.ok("engage", Value::Null)?;
        self.ok("health", Value::Null)?;
        trace(&format!(
            "healthy pid={} version={}",
            self.pid(),
            self.version
        ));
        Ok(())
    }
}
impl Drop for Peer {
    fn drop(&mut self) {
        self.input.take(); // EOF requests orderly shutdown, including a retired host.
        if !self.wait(5200) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
