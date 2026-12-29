//! Local, opt-in AirPlay video receiver. The only link to the independent
//! UxPlay process is its inherited, binary stdout. Never parse human logs.
use super::{Error, Result};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, VecDeque},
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

#[derive(Clone, Copy, Default, serde::Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum Quality {
    #[default]
    Smooth,
    Sharp,
    Compatible,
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
    pub fn launch(name: &str, quality: Quality) -> Result<(Self, ChildStdout)> {
        let dir = root()?;
        verify(&dir, PIN.ok_or("missing")?)?;
        Self::spawn(&dir, name, quality, false)
    }
    fn spawn(dir: &Path, name: &str, quality: Quality, check: bool) -> Result<(Self, ChildStdout)> {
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
            match quality {
                Quality::Smooth => "1600x900@60",
                Quality::Sharp => "1920x1080@60",
                Quality::Compatible => "1280x720@30",
            },
            "-fps",
            if quality == Quality::Compatible {
                "30"
            } else {
                "60"
            },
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
        if quality != Quality::Compatible {
            cmd.env("WINDECK_H264", "1");
        }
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
    Discontinuity,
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
        (b'X', 0) => Ok(Event::Discontinuity),
        (b'H', 4..=MAX_FRAME) => {
            let mut frame = vec![0; n];
            reader.read_exact(&mut frame)?;
            if !frame.starts_with(b"\0\0\0\x01") && !frame.starts_with(b"\0\0\x01") {
                return Ok(Event::Discontinuity);
            }
            Ok(Event::Frame(frame))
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

// H.264 delta frames are only meaningful in order. Drain consecutive
// access units together. A gap in serial numbers tells the viewer to
// restart at an IDR instead of drawing corrupted inter-frame predictions.
const MAX_PENDING: usize = 90;
const MAX_BYTES: usize = 12 * 1024 * 1024;
struct Packet {
    serial: u32,
    geometry: [u16; 6],
    bytes: Vec<u8>,
}

pub struct Screen {
    pub phase: &'static str,
    pending: VecDeque<Packet>,
    bytes: usize,
    serial: u32,
    geometry: [u16; 6],
    pub pin: Option<(String, Instant)>,
    started: Instant,
    last: Option<Instant>,
}
impl Default for Screen {
    fn default() -> Self {
        Self {
            phase: "starting",
            pending: VecDeque::new(),
            bytes: 0,
            serial: 0,
            geometry: [0; 6],
            pin: None,
            started: Instant::now(),
            last: None,
        }
    }
}
impl Screen {
    pub fn empty(&self) -> bool {
        self.pending.is_empty()
    }
    pub fn drain(&mut self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.bytes + 20 * self.pending.len());
        for p in self.pending.drain(..) {
            out.extend_from_slice(&p.serial.to_le_bytes());
            for n in p.geometry {
                out.extend_from_slice(&n.to_le_bytes());
            }
            out.extend_from_slice(&(p.bytes.len() as u32).to_le_bytes());
            out.extend_from_slice(&p.bytes);
        }
        self.bytes = 0;
        out
    }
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
            Event::Discontinuity => {
                self.serial = self.serial.wrapping_add(1).max(1);
            }
            Event::Frame(frame) => {
                self.phase = "live";
                self.serial = self.serial.wrapping_add(1).max(1);
                // Only the JPEG fallback has independent frames.
                if frame.starts_with(&[255, 216]) {
                    self.pending.clear();
                    self.bytes = 0;
                }
                while self.pending.len() >= MAX_PENDING || self.bytes + frame.len() > MAX_BYTES {
                    let Some(old) = self.pending.pop_front() else {
                        break;
                    };
                    self.bytes -= old.bytes.len();
                }
                self.bytes += frame.len();
                self.pending.push_back(Packet {
                    serial: self.serial,
                    geometry: self.geometry,
                    bytes: frame,
                });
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
    fn queue_preserves_dependencies_geometry_and_discontinuities() {
        let mut s = Screen::default();
        for n in 1..=3u16 {
            s.update(Event::Geometry([n; 6])).unwrap();
            let event = read(&mut &b"H\x05\0\0\0\0\0\0\x01\x41"[..]).unwrap();
            s.update(event).unwrap();
            if n == 1 {
                s.update(Event::Discontinuity).unwrap();
            }
        }
        let bytes = s.drain();
        assert!(s.empty());
        assert_eq!(bytes.len(), 75);
        for (i, p) in bytes.chunks_exact(25).enumerate() {
            assert_eq!(p[0], [1, 3, 4][i]);
            assert_eq!(p[4], (i + 1) as u8);
            assert_eq!(p[16], 5);
            assert_eq!(p[24], 0x41);
        }
        for _ in 0..100 {
            s.update(Event::Frame(vec![0; 4])).unwrap();
        }
        assert_eq!(s.pending.len(), MAX_PENDING);
        assert_eq!(s.bytes, 4 * MAX_PENDING);
        for _ in 0..5 {
            s.update(Event::Frame(vec![0; MAX_FRAME])).unwrap();
        }
        assert_eq!(s.bytes, MAX_BYTES);
        s.update(Event::Frame(vec![255, 216, 255, 217])).unwrap();
        assert_eq!(s.drain().len(), 24);
        assert!(s.empty());
        assert_eq!(
            read(&mut &b"H\x04\0\0\0oops"[..]).unwrap(),
            Event::Discontinuity
        );
    }

    #[test]
    #[ignore = "Requires a locally staged receiver, never advertises"]
    fn local_video_preflight() {
        let dir = PathBuf::from(std::env::var_os("WINDECK_TEST_RECEIVER").unwrap());
        verify(&dir, PIN.unwrap()).unwrap();
        let (mut job, mut pipe) =
            Receiver::spawn(&dir, "WinDeck-Check", Quality::Smooth, true).unwrap();
        let mut header = [0; 5];
        pipe.read_exact(&mut header).unwrap();
        assert_eq!(&header, b"T\0\0\0\0");
        assert!(job.child.wait().unwrap().success());
        verify(&dir, PIN.unwrap()).unwrap();
    }
}
