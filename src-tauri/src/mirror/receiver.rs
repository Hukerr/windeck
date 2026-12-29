//! Local, opt-in AirPlay video receiver. The only link to the independent
//! UxPlay process is its inherited, binary stdout. Never parse human logs.
use super::{Error, Result};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, Read},
    os::windows::{
        fs::MetadataExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    time::{Duration, Instant},
};
use windows::Win32::{Foundation::HANDLE, System::JobObjects::*};

// Local builds pin their own package. No PATH lookup, auto-download or
// execution of a user-supplied binary from the renderer.
const PIN: Option<&str> = option_env!("WINDECK_RECEIVER_SHA256");
const MAX_FRAME: usize = 4 * 1024 * 1024;
const ATTR_REPARSE: u32 = 0x400;

fn root() -> Result<PathBuf> {
    let entry = crate::quietshift::entry().map_err(|_| "missing")?;
    Ok(entry.parent().ok_or("missing")?.join("receiver"))
}
pub fn available() -> bool {
    PIN.is_some() && root().is_ok_and(|p| p.join("files.sha256").is_file())
}

fn regular(path: &Path, folder: bool) -> Result<()> {
    let m = fs::symlink_metadata(path).map_err(|_| "missing")?;
    if m.file_attributes() & ATTR_REPARSE != 0
        || m.is_dir() != folder
        || (!folder && (!m.is_file() || m.len() > 64 << 20))
    {
        return Err("integrity");
    }
    Ok(())
}
fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn verify(dir: &Path, pin: &str) -> Result<()> {
    regular(dir, true)?;
    let list = dir.join("files.sha256");
    regular(&list, false)?;
    let body = fs::read(&list).map_err(|_| "missing")?;
    if body.len() > 32768 || sha256(&body) != pin {
        return Err("integrity");
    }
    let mut expected = BTreeSet::new();
    for line in std::str::from_utf8(&body).map_err(|_| "integrity")?.lines() {
        let (hash, name) = line.split_once("  ").ok_or("integrity")?;
        let file = name.strip_prefix("plugins/").unwrap_or(name);
        if !file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b))
            || !matches!(file, "uxplay.exe" | "empty.conf") && !file.ends_with(".dll")
            || !expected.insert(name)
        {
            return Err("integrity");
        }
        let path = dir.join(name);
        regular(&path, false)?;
        if sha256(&fs::read(path).map_err(|_| "integrity")?) != hash {
            return Err("integrity");
        }
    }
    if !expected.contains("uxplay.exe") || !expected.contains("empty.conf") {
        return Err("integrity");
    }
    // GStreamer discovers every DLL in the plugin folder. Reject extras too.
    for prefix in ["", "plugins/"] {
        let sub = dir.join(prefix);
        regular(&sub, true)?;
        for entry in fs::read_dir(sub).map_err(|_| "integrity")? {
            let name = entry.map_err(|_| "integrity")?.file_name();
            let name = name.to_str().ok_or("integrity")?;
            if prefix.is_empty() && matches!(name, "plugins" | "files.sha256") {
                continue;
            }
            if !expected.remove(format!("{prefix}{name}").as_str()) {
                return Err("integrity");
            }
        }
    }
    if !expected.is_empty() {
        return Err("integrity");
    }
    Ok(())
}

// KILL_ON_JOB_CLOSE also covers an unclean WinDeck exit.
fn bind(child: &Child) -> windows::core::Result<OwnedHandle> {
    unsafe {
        let job = CreateJobObjectW(None, None)?;
        let owned = OwnedHandle::from_raw_handle(job.0);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&limits as *const _ as *const std::ffi::c_void).cast(),
            std::mem::size_of_val(&limits) as u32,
        )?;
        AssignProcessToJobObject(job, HANDLE(child.as_raw_handle()))?;
        Ok(owned)
    }
}

pub struct Receiver {
    child: Child,
    _job: OwnedHandle,
    registry: PathBuf,
}
impl Drop for Receiver {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_file(&self.registry);
    }
}
impl Receiver {
    pub fn launch(name: &str) -> Result<(Self, ChildStdout)> {
        let dir = root()?;
        verify(&dir, PIN.ok_or("missing")?)?;
        Self::spawn(&dir, name, false)
    }
    fn spawn(dir: &Path, name: &str, check: bool) -> Result<(Self, ChildStdout)> {
        let system = PathBuf::from(std::env::var_os("SystemRoot").ok_or("launch")?);
        let cache = std::env::temp_dir().join(format!("wd-gst-{}.bin", uuid::Uuid::new_v4()));
        let mut cmd = Command::new(dir.join("uxplay.exe"));
        cmd.args([
            "-rc",
            "empty.conf",
            "-n",
            name,
            "-nh",
            "-pw",
            "-m",
            "-a",
            "-s",
            "1920x1080",
            "-fps",
            "30",
            "-vsync",
            "no",
            "-vd",
            "openh264dec",
            "-vs",
            "appsink",
            "-nofreeze",
        ])
        .current_dir(dir)
        .env_clear()
        // Windows expands %SystemDrive% in its own cache paths. Omitting it
        // makes the shell create relative "%SystemDrive%" files in the bundle.
        .env(
            "SystemDrive",
            std::env::var_os("SystemDrive").ok_or("launch")?,
        )
        .env("SystemRoot", &system)
        .env("WINDIR", &system)
        .env(
            "PATH",
            std::env::join_paths([dir.to_path_buf(), system.join("System32")])
                .map_err(|_| "launch")?,
        )
        .env("TEMP", std::env::temp_dir())
        .env("TMP", std::env::temp_dir())
        .env("GST_PLUGIN_SYSTEM_PATH_1_0", dir.join("plugins"))
        .env("GST_REGISTRY_FORK", "no")
        .env("GST_REGISTRY_1_0", &cache)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(0x08000000);
        if check {
            cmd.env("WINDECK_RECEIVER_CHECK", "1");
        }
        let mut child = cmd.spawn().map_err(|_| "launch")?;
        let Ok(job) = bind(&child) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("launch");
        };
        let mut receiver = Self {
            child,
            _job: job,
            registry: cache,
        };
        let pipe = receiver.child.stdout.take().ok_or("launch")?;
        Ok((receiver, pipe))
    }
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Ready,
    Pin(String),
    Frame(Vec<u8>),
    Geometry([u16; 6]),
    Disconnect,
}
pub fn read(reader: &mut impl Read) -> io::Result<Event> {
    let mut header = [0; 5];
    reader.read_exact(&mut header)?;
    let n = u32::from_le_bytes([header[1], header[2], header[3], header[4]]) as usize;
    let invalid = || io::Error::from(io::ErrorKind::InvalidData);
    match (header[0], n) {
        (b'R', 0) => Ok(Event::Ready),
        (b'D', 0) => Ok(Event::Disconnect),
        (b'P', 4) => {
            let mut digits = [0; 4];
            reader.read_exact(&mut digits)?;
            if !digits.iter().all(u8::is_ascii_digit) {
                return Err(invalid());
            }
            Ok(Event::Pin(String::from_utf8_lossy(&digits).into_owned()))
        }
        (b'G', 12) => {
            let mut b = [0u8; 12];
            reader.read_exact(&mut b)?;
            Ok(Event::Geometry(std::array::from_fn(|i| {
                u16::from_le_bytes([b[2 * i], b[2 * i + 1]])
            })))
        }
        (b'J', 4..=MAX_FRAME) => {
            let mut frame = vec![0; n];
            reader.read_exact(&mut frame)?;
            if !frame.starts_with(&[255, 216]) || !frame.ends_with(&[255, 217]) {
                return Err(invalid());
            }
            Ok(Event::Frame(frame))
        }
        _ => Err(invalid()),
    }
}

pub struct Screen {
    pub phase: &'static str,
    pub frame: Vec<u8>,
    pub serial: u32,
    pub geometry: [u16; 6],
    pub pin: Option<(String, Instant)>,
    started: Instant,
    last: Option<Instant>,
}
impl Default for Screen {
    fn default() -> Self {
        Self {
            phase: "starting",
            frame: Vec::new(),
            serial: 0,
            geometry: [0; 6],
            pin: None,
            started: Instant::now(),
            last: None,
        }
    }
}
impl Screen {
    pub fn live(&self) -> bool {
        self.phase == "live"
            && self
                .last
                .is_some_and(|t| t.elapsed() < Duration::from_secs(8))
    }
    pub fn timeout(&self) -> Option<Error> {
        match self.phase {
            "starting" if self.started.elapsed().as_secs() >= 15 => Some("launch"),
            "waiting" if self.started.elapsed().as_secs() >= 300 => Some("timeout"),
            "live" if self.last.is_some_and(|t| t.elapsed().as_secs() >= 45) => Some("ended"),
            _ => None,
        }
    }
    pub fn update(&mut self, event: Event) -> Result<()> {
        match event {
            Event::Ready => self.phase = "waiting",
            Event::Pin(code) if self.serial == 0 => self.pin = Some((code, Instant::now())),
            Event::Pin(_) => return Err("ended"),
            Event::Geometry(g) => self.geometry = g,
            Event::Frame(frame) => {
                self.phase = "live";
                self.serial = self.serial.wrapping_add(1).max(1);
                self.frame = frame;
                self.last = Some(Instant::now());
                self.pin = None;
            }
            Event::Disconnect if self.serial > 0 => return Err("ended"),
            // A sender may close the challenge connection before entering the PIN.
            Event::Disconnect => (),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frame_limits_and_disconnect() {
        for bytes in [
            b"J\xff\xff\xff\xff".as_slice(),
            b"P\x04\0\0\0nope",
            b"R\x01\0\0\0x",
            b"J\x04\0\0\0oops",
            b"G\x0c\0\0\0",
        ] {
            assert!(read(&mut &bytes[..]).is_err());
        }
        let mut wire = &b"R\0\0\0\0P\x04\0\0\00096J\x04\0\0\0\xff\xd8\xff\xd9D\0\0\0\0"[..];
        let mut screen = Screen::default();
        for _ in 0..2 {
            screen.update(read(&mut wire).unwrap()).unwrap();
        }
        assert_eq!(screen.pin.as_ref().unwrap().0, "0096");
        assert!(!screen.live());
        screen.update(read(&mut wire).unwrap()).unwrap();
        assert!(screen.live() && screen.pin.is_none());
        assert_eq!(screen.update(read(&mut wire).unwrap()), Err("ended"));
    }
    #[test]
    #[ignore = "Requires a locally staged receiver, never advertises"]
    fn local_video_preflight() {
        let dir = PathBuf::from(std::env::var_os("WINDECK_TEST_RECEIVER").unwrap());
        verify(&dir, PIN.unwrap()).unwrap();
        let (mut job, mut pipe) = Receiver::spawn(&dir, "WinDeck-Check", true).unwrap();
        let mut header = [0; 5];
        pipe.read_exact(&mut header).unwrap();
        assert_eq!(&header, b"T\0\0\0\0");
        assert!(job.child.wait().unwrap().success());
        verify(&dir, PIN.unwrap()).unwrap();
    }
}
