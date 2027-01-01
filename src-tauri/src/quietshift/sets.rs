//! The signed entry alone owns the component session. All paths used for
//! elevation are re-derived from the active receipt, never from WebView data.
use super::{
    image,
    native::{admin, components::ComponentSession},
    platform, publisher, *,
};
use crate::core::updater;
use ed25519_dalek::Signature;
use std::{
    fs::{File, OpenOptions},
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub(super) const INSTALL: &str = r"C:\Program Files\WinDeck";
#[cfg(not(feature = "quietshift-local"))]
pub(super) const BRIDGE: &str = r"C:\Program Files\WinDeck\qs-bridge";
const MINIMUM: [u32; 3] = [0, 2, 15];
// Set once after verifying the complete receipt. UI queries must not hash the
// entire running image on the UI thread. Privileged launches recheck it below.
static RUNNING: OnceLock<(Value, u64)> = OnceLock::new();
static CONFIRMED: AtomicBool = AtomicBool::new(false);
pub(super) static DECLINED: AtomicBool = AtomicBool::new(false);
pub(super) static RETRY: AtomicBool = AtomicBool::new(false);

fn text<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str().ok_or_else(|| "missing field".into())
}
fn hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn version(s: &str) -> Result<u64> {
    image::serial(s.strip_prefix('v').ok_or("invalid tag")?)
}

pub(super) fn home() -> Result<PathBuf> {
    let (id, _) = image::authority()?;
    let c: Value = serde_json::from_str(image::CONFIG).map_err(err)?;
    let token =
        image::digest(format!("{}{}", text(&c, "publicKey")?, text(&c, "target")?).as_bytes());
    #[cfg(feature = "quietshift-local")]
    let base = local_root().join("profile");
    #[cfg(not(feature = "quietshift-local"))]
    let base = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("no profile")?);
    require(base.is_absolute())?;
    Ok(base
        .join("QuietShift/Auto")
        .join(format!("app-{id}-{}", &token[..12]))
        .join("components"))
}

// Missing or unreadable seed metadata must never turn a component install
// into a legacy single-file updater or let it elevate the original entry.
pub(super) fn layout(dir: &Path) -> bool {
    [
        "component-base.qsu",
        "component-lock.sig",
        "component-policy.json",
        "qs-gate.exe",
        "component-machine",
    ]
    .iter()
    .any(|name| dir.join(name).try_exists().unwrap_or(true))
        || dir.parent() == Some(Path::new(INSTALL))
}

pub(super) fn slot_path(path: &Path) -> bool {
    let Ok(folder) = home() else { return false };
    let Some(name) = path
        .strip_prefix(folder.join("sets"))
        .ok()
        .and_then(|p| p.components().next())
        .and_then(|x| x.as_os_str().to_str())
    else {
        return false;
    };
    hash(name) && folder.join("sets").join(name).join("app/windeck.exe") == path
}

// Verify the exact immutable files as an additional domain under the existing
// application key. The variable slots have their own signed receipts.
pub(super) fn verify_seed(dir: &Path) -> Result<()> {
    let (id, key) = image::authority()?;
    let raw = image::read(&dir.join("component-base.qsu"), 16 << 20)?;
    let doc = receipt(&raw, super::serial())?;
    let host = dir.parent().ok_or("no entry")?.join("windeck.exe");
    let exe = updater::sha256_file_hex(&host).map_err(err)?;
    require(doc["image"]["entries"][0][1]["sha256"] == exe)?;
    #[cfg(feature = "quietshift-local")]
    if dir == local_root().join("qs-bridge") && id == "local.windeck.acceptance" {
        return Ok(());
    }
    let gate = dir.join("qs-gate.exe");
    let pin = image::read(&dir.join("component-policy.json"), 1024)?;
    let policy: Value = serde_json::from_slice(&pin).map_err(err)?;
    let digest = updater::sha256_file_hex(&gate).map_err(err)?;
    require(policy["gateSha256"] == digest && publisher::verify(&gate))?;
    let sig = image::read(&dir.join("component-lock.sig"), 64)?;
    let body = format!(
        "windeck/install/1\n{id}\n{}\n{exe}\n{}\n{digest}\n{}",
        super::serial(),
        image::digest(&raw),
        image::digest(&pin)
    );
    key.verify_strict(body.as_bytes(), &Signature::from_slice(&sig).map_err(err)?)
        .map_err(err)
}

// The SDK validates the full generic schema. Independently restrict WinDeck
// to its reviewed layout, target, minimum worker capability and held list.
pub(super) fn receipt(raw: &[u8], serial: u64) -> Result<Value> {
    require((65..=16 << 20).contains(&raw.len()) && serial > 0 && serial <= 9_007_199_254_740_991)?;
    let (id, key) = image::authority()?;
    let verified = native::verification::verify(raw, &id, &key).map_err(err)?;
    require(verified.version() == serial && verified.digest() == image::digest(raw))?;
    let (sig, msg) = raw.split_at(64);
    key.verify_strict(msg, &Signature::from_slice(sig).map_err(err)?)
        .map_err(err)?;
    let prefix = format!("quietshift/1\n{id}\n{serial}\n");
    let doc: Value =
        serde_json::from_slice(msg.strip_prefix(prefix.as_bytes()).ok_or("wrong channel")?)
            .map_err(err)?;
    let img = &doc["image"];
    let items = doc["components"].as_array().ok_or("components")?;
    let files = img["entries"].as_array().ok_or("files")?;
    require(
        doc["format"] == "quietshift/components/1"
            && doc["launch"] == "app"
            && img["format"] == "quietshift/native/1"
            && img["framework"] == "tauri"
            && img["version"] == serial
            && img["origin"] == serial
            && img["os"] == "win32"
            && img["arch"] == "x64"
            && img["entry"] == "windeck.exe"
            && (2..=3).contains(&items.len())
            && files.len() == items.len()
            && verified.components().len() == items.len(),
    )?;
    for (i, (id, role, scope, name)) in [
        ("desktop", "app", "user", "windeck.exe"),
        ("worker", "admin", "machine", "admin/worker.exe"),
        ("setup", "migration", "user", "setup.exe"),
    ]
    .iter()
    .take(items.len())
    .enumerate()
    {
        let row = &items[i];
        let v = version(text(row, "version")?)?;
        let spec = &files[i][1];
        let h = text(spec, "sha256")?;
        require(
            row["id"] == *id
                && row["role"] == *role
                && row["scope"] == *scope
                && row["files"] == json!([name])
                && files[i][0] == *name
                && (i == 1 || v == serial)
                && !updater::held_version(&image::display(v))
                && hash(h)
                && !updater::held_digest(h)
                && (65536..=128 << 20).contains(&spec["size"].as_u64().unwrap_or(0)),
        )?;
    }
    let min = version(text(&items[0]["requires"], "worker")?)?;
    require(min >= image::serial("0.2.15")? && version(text(&items[1], "version")?)? >= min)?;
    Ok(doc)
}

fn checked_file(file: &Path, ver: u64, spec: &Value) -> Result<File> {
    image::plain(file)?;
    let guard = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(file)
        .map_err(err)?;
    require(
        spec["size"] == guard.metadata().map_err(err)?.len()
            && spec["sha256"] == updater::sha256_file_hex(file).map_err(err)?,
    )?;
    updater::validate_pe_file(file, false).map_err(err)?;
    platform::verify_host(file, ver)?;
    Ok(guard)
}
pub(super) fn preflight(v: &Value) -> bool {
    let check = || -> Result<()> {
        let file = PathBuf::from(text(v, "file")?);
        let folder = file.parent().and_then(Path::parent).ok_or("preflight")?;
        require(
            folder.parent() == Some(home()?.as_path())
                && folder
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(".verify-"))
                && file == folder.join("admin/worker.exe"),
        )?;
        image::plain(&file)?;
        let serial = version(text(v, "tag")?)?;
        require(
            serial >= image::serial("0.2.15")?
                && !updater::held_version(&image::display(serial))
                && !updater::held_digest(&updater::sha256_file_hex(&file).map_err(err)?),
        )?;
        updater::validate_pe_file(&file, false).map_err(err)?;
        platform::verify_host(&file, serial)
    };
    check().is_ok()
}

pub(super) fn can_install(dir: &Path) -> bool {
    #[cfg(feature = "quietshift-local")]
    return dir == local_root().join("qs-bridge") && platform::standard();
    #[cfg(not(feature = "quietshift-local"))]
    {
        dir == Path::new(BRIDGE)
            && platform::standard()
            && image::plain(dir).is_ok()
            && [dir, Path::new(INSTALL), Path::new(r"C:\Program Files")]
                .into_iter()
                .all(protected)
            && protected(&dir.join("qs-gate.exe"))
            && (!dir.join("component-machine").exists()
                || protected(&dir.join("component-machine")))
    }
}
// A non-mutating access check under the caller's actual, non-elevated token.
// The installer supplies the protected inherited Program Files ACL.
pub(super) fn protected(path: &Path) -> bool {
    if image::plain(path).is_err() {
        return false;
    }
    let dir = path.is_dir();
    [
        2,
        4,
        0x10000,
        0x40000,
        0x80000,
        if dir { 0x40 } else { 0x100 },
    ]
    .into_iter()
    .all(|mask| {
        matches!(OpenOptions::new().read(true).access_mode(mask).share_mode(7)
          .custom_flags(0x02000000).open(path), Err(e) if e.kind()==io::ErrorKind::PermissionDenied)
    })
}

pub(super) struct Binding {
    pub exe: PathBuf,
    pub host: File,
    pub version: u64,
    pub worker: PathBuf,
    pub worker_version: u64,
    _lock: File,
}
fn binding(dir: &Path, set: &Value) -> Result<Binding> {
    let digest = text(set, "hash")?;
    let seq = set["version"].as_u64().ok_or("version")?;
    require(hash(digest) && seq >= super::serial() && platform::standard())?;
    let base = home()?.join("sets").join(digest);
    let file = base.join("receipt.qsu");
    let exe = base.join("app/windeck.exe");
    require(Path::new(text(set, "receipt")?) == file && Path::new(text(set, "entry")?) == exe)?;
    let bytes = image::read(&file, 16 << 20)?;
    require(image::digest(&bytes) == digest)?;
    let doc = receipt(&bytes, seq)?;
    let files = &doc["image"]["entries"];
    let host = checked_file(&exe, seq, &files[0][1])?;
    let w = version(text(&doc["components"][1], "version")?)?;
    let (id, key) = image::authority()?;
    image::plain(dir)?;
    let worker = admin::verified_admin(dir, &id, &key, set, "worker", MINIMUM, |p, tag| {
        version(tag) == Ok(w) && platform::verify_host(p, w).is_ok()
    })
    .map_err(err)?;
    // Windows ShellExecute expects a drive path, not the verbatim path
    // returned by canonicalize. Only convert this verified descendant.
    let relative = worker
        .strip_prefix(dir.canonicalize().map_err(err)?)
        .map_err(err)?;
    let worker = dir.join(relative);
    let lock = checked_file(&worker, w, &files[1][1])?;
    Ok(Binding {
        exe,
        host,
        version: seq,
        worker,
        worker_version: w,
        _lock: lock,
    })
}

fn probe(binding: &Binding) -> Result<()> {
    let mut child = Command::new(&binding.worker)
        .arg("--windeck-worker-check")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .current_dir(binding.worker.parent().ok_or("worker")?)
        .creation_flags(0x08000000)
        .spawn()
        .map_err(err)?;
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        if let Some(status) = child.try_wait().map_err(err)? {
            require(status.success())?;
            break;
        }
        if Instant::now() >= end {
            let _ = child.kill();
            let _ = child.wait();
            return Err("worker health timeout".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut reply = String::new();
    child
        .stdout
        .take()
        .ok_or("worker")?
        .take(256)
        .read_to_string(&mut reply)
        .map_err(err)?;
    require(
        reply.trim()
            == format!(
                "windeck/admin/1 {} streaming",
                image::display(binding.worker_version)
            ),
    )?;
    trace(&format!("worker healthy {}", binding.worker_version));
    Ok(())
}

pub(super) fn resolve(set: &Value) -> Result<Binding> {
    let dir = qs_bridge::installed().ok_or("no component entry")?;
    let b = binding(&dir, set)?;
    probe(&b)?;
    Ok(b)
}

pub(super) fn attach(set: &Value, trial: bool) -> Result<()> {
    let me = std::env::current_exe().map_err(err)?;
    if set.is_null() {
        return require(!slot_path(&me));
    }
    let dir = entry()
        .map_err(err)?
        .parent()
        .ok_or("entry")?
        .join("qs-bridge");
    let b = binding(&dir, set)?;
    require(b.exe == me && b.version == serial())?;
    RUNNING
        .set((set.clone(), b.worker_version))
        .map_err(|_| "duplicate group")?;
    CONFIRMED.store(!trial, Ordering::Release);
    Ok(())
}
pub(super) fn confirm() -> Result<()> {
    require(RUNNING.get().is_some())?;
    CONFIRMED.store(true, Ordering::Release);
    Ok(())
}
pub(super) fn running() -> bool {
    RUNNING.get().is_some()
}
pub(super) fn worker_version() -> Option<String> {
    RUNNING.get().map(|(_, version)| image::display(*version))
}

pub(crate) fn worker() -> io::Result<(PathBuf, Option<File>)> {
    let fail = || io::Error::other("WinDeck 管理组件未就绪，请稍后重试。");
    let stable = entry()?;
    if let Some((set, _)) = RUNNING.get() {
        if !CONFIRMED.load(Ordering::Acquire) {
            return Err(fail());
        }
        let dir = stable.parent().ok_or_else(fail)?.join("qs-bridge");
        if cfg!(feature = "quietshift-local") || !can_install(&dir) {
            return Err(fail());
        }
        let b = binding(&dir, set).map_err(|_| fail())?;
        if std::env::current_exe()? != b.exe
            || b.version != serial()
            || !b
                .worker
                .ancestors()
                .take_while(|p| *p != dir)
                .all(protected)
        {
            return Err(fail());
        }
        return Ok((b.worker, Some(b._lock)));
    }
    // A damaged component installation cannot fall back to an older worker.
    if stable.starts_with(cache_path())
        || slot_path(&stable)
        || stable
            .parent()
            .is_some_and(|p| layout(&p.join("qs-bridge")))
    {
        return Err(fail());
    }
    Ok((stable, None))
}

pub(super) fn open() -> Result<ComponentSession> {
    let dir = qs_bridge::installed().ok_or("no bridge")?;
    require(platform::standard() && dir.join("component-base.qsu").is_file())?;
    let session = ComponentSession::open(&dir, None).map_err(err)?;
    Ok(session)
}
