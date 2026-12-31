//! The final single-file host runs inside old (including pre-Node) supervisors.
//! It never elevates itself, its parent, or an executable under LOCALAPPDATA.
use super::{
    native::{
        components::ComponentSession,
        migration::{self, Migration},
    },
    peer::Peer,
    *,
};
use crate::core::{updater, win_util};
use std::{
    fs::{self, OpenOptions},
    io::{BufReader, Write},
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};
use tauri::Emitter;

static RETRY: AtomicBool = AtomicBool::new(false);
static REFUSED: AtomicBool = AtomicBool::new(false);
static PORTABLE: AtomicBool = AtomicBool::new(false);
static INSTALLING: AtomicBool = AtomicBool::new(false);
pub(super) fn declined() -> bool {
    REFUSED.load(Ordering::Acquire)
}
pub(super) fn portable_offer() -> bool {
    PORTABLE.load(Ordering::Acquire)
}
pub(super) fn request() -> Result<()> {
    require((declined() || portable_offer()) && !INSTALLING.load(Ordering::Acquire))?;
    RETRY.store(true, Ordering::Release);
    Ok(())
}

fn notify(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.emit("windeck://quietshift-phase", ());
    }
}

pub(super) fn watch(app: &AppHandle) {
    if sets::running() || !controlled() || !platform::standard() {
        return;
    }
    #[cfg(feature = "quietshift-local")]
    if !local_root().join("migration-test").is_file() {
        return;
    }
    #[cfg(not(feature = "quietshift-local"))]
    if platform::redirected_profile().is_some() {
        return;
    }
    let Ok(old) = entry() else { return };
    if old
        .parent()
        .is_none_or(|p| sets::layout(&p.join("qs-bridge")) || p == Path::new(sets::INSTALL))
    {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        #[cfg(not(feature = "quietshift-local"))]
        let portable = updater::detect_install_mode() == "portable";
        #[cfg(feature = "quietshift-local")]
        let portable = false;
        let dir = cache_path().join("migration-v1");
        PORTABLE.store(portable, Ordering::Release);
        REFUSED.store(
            dir.join("migration.requested").exists() && !dir.join("migration.installed").exists(),
            Ordering::Release,
        );
        notify(&app);
        // Never migrate during the legacy launcher's trial. Retry downloads
        // only after its next scheduled successful check, not on another timer.
        let mut prev = None;
        let mut retry = false;
        // Older shortcuts and login entries still point at the original
        // supervisor. A previously completed move is local only and must work
        // even with no network, or after turning off application checks.
        let mut installed = !portable && checked_target(floor()).is_ok();
        let mut pending = !portable;
        let start = Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(750));
            if host::stopping() || app.state::<AppState>().quitting.load(Ordering::Acquire) {
                return;
            }
            if installed
                && policy(&app.state::<AppState>())["authorized"] == true
                && !matches!(*PHASE.lock(), "observing" | "waiting")
                && start.elapsed() >= Duration::from_secs(2)
                && !sealed()
                && host::snapshot(&app, false).is_ok_and(|s| s["busy"] != true)
            {
                installed = false;
                if transfer(&app).is_ok() {
                    return;
                }
                REFUSED.store(true, Ordering::Release);
                notify(&app);
            }
            if start.elapsed() < Duration::from_secs(12)
                || matches!(*PHASE.lock(), "observing" | "waiting" | "checking")
            {
                continue;
            }
            let last = schedule::last_check(&cache_path());
            if prev != last {
                prev = last;
                pending |= !portable;
            }
            retry |= RETRY.swap(false, Ordering::AcqRel);
            if !retry && (!pending || declined()) {
                continue;
            }
            if !permitted(&app) || schedule::connected() == Some(false) {
                continue;
            }
            if host::snapshot(&app, false).map_or(true, |s| s["busy"] == true) {
                continue;
            }
            if image::folder(&cache_path())
                .and_then(|_| image::folder(&dir))
                .is_err()
            {
                continue;
            }
            pending = false;
            INSTALLING.store(true, Ordering::Release);
            let result = attempt(&app, &dir, retry);
            INSTALLING.store(false, Ordering::Release);
            match result {
                Ok(Migration::Installed | Migration::AlreadyInstalled) => {
                    trace("migration verified");
                    if transfer(&app).is_ok() {
                        return;
                    }
                    REFUSED.store(true, Ordering::Release);
                }
                Ok(Migration::Deferred) => pending = true,
                Ok(Migration::Declined) => REFUSED.store(true, Ordering::Release),
                Err(e) => {
                    trace(&format!("migration pending {e}"));
                    REFUSED.store(
                        portable || dir.join("migration.requested").exists(),
                        Ordering::Release,
                    );
                }
            }
            retry = false;
            notify(&app);
        }
    });
}

fn permitted(app: &AppHandle) -> bool {
    !host::stopping()
        && !sealed()
        && platform::standard()
        && app
            .try_state::<AppState>()
            .is_some_and(|s| !s.quitting.load(Ordering::Acquire) && policy(&s)["enabled"] == true)
}
fn floor() -> u64 {
    ["current.qsu", "previous.qsu", "trial.qsu"]
        .into_iter()
        .filter_map(|file| {
            image::decode(&image::read(&cache_path().join(file), image::LIMIT).ok()?)
                .ok()
                .map(|d| d.version)
        })
        .fold(serial(), u64::max)
}
fn target() -> PathBuf {
    #[cfg(feature = "quietshift-local")]
    return local_root().join("windeck.exe");
    #[cfg(not(feature = "quietshift-local"))]
    Path::new(sets::INSTALL).join("windeck.exe")
}
fn checked_target(minimum: u64) -> Result<std::fs::File> {
    let exe = target();
    image::plain(&exe)?;
    let file = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&exe)
        .map_err(err)?;
    let version = image::serial(&platform::file_version(&exe)?)?;
    require(
        version >= minimum
            && !updater::held_version(&image::display(version))
            && !updater::held_digest(&updater::sha256_file_hex(&exe).map_err(err)?),
    )?;
    platform::verify_host(&exe, version)?;
    let dir = exe.parent().ok_or("install root")?.join("qs-bridge");
    require(sets::can_install(&dir) && dir.join("component-base.qsu").is_file())?;
    #[cfg(not(feature = "quietshift-local"))]
    require(sets::protected(&exe))?;
    Ok(file)
}

// NSIS uses a 32-bit bootstrap even for the 64-bit payload.
pub(super) fn verified_setup(exe: &Path, version: u64, sha: &str) -> bool {
    !updater::held_digest(sha)
        && !updater::held_version(&image::display(version))
        && image::plain(exe).is_ok()
        && updater::validate_pe_file(exe, true).is_ok()
        && updater::sha256_file_hex(exe).is_ok_and(|s| s == sha)
        && platform::verify_host(exe, version).is_ok()
}

// Only bytes already verified against the signed manifest can enter the
// cache. Each retry rechecks every reused block, even after an interrupted write.
fn part(dir: &Path, name: &str, limit: usize) -> Result<Vec<u8>> {
    let digest = name
        .strip_prefix("blocks/")
        .and_then(|s| s.strip_suffix(".qsb"));
    if let Some(h) = digest {
        require(h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()) && limit <= 1 << 20)?;
        if let Ok(buf) = image::read(&dir.join(h), limit) {
            if buf.len() == limit && image::digest(&buf) == h {
                return Ok(buf);
            }
        }
    } else {
        require(name == "components.qsu")?
    }
    let bytes = supervisor::fetch(name, limit)?.ok_or("missing migration file")?;
    if let Some(h) = digest {
        require(bytes.len() == limit && image::digest(&bytes) == h)?;
        image::commit(&dir.join(h), &bytes)?;
    } else {
        let (id, _) = image::authority()?;
        let prefix = format!("quietshift/1\n{id}\n");
        let seq = bytes
            .get(64..)
            .and_then(|r| r.strip_prefix(prefix.as_bytes()))
            .and_then(|b| b.split(|v| *v == 10).next())
            .and_then(|n| std::str::from_utf8(n).ok()?.parse::<u64>().ok())
            .ok_or("missing serial")?;
        require(
            seq >= floor()
                && sets::receipt(&bytes, seq)?["components"]
                    .as_array()
                    .is_some_and(|c| c.len() == 3),
        )?;
    }
    Ok(bytes)
}

fn attempt(app: &AppHandle, dir: &Path, retry: bool) -> Result<Migration> {
    let minimum = floor();
    if checked_target(minimum).is_ok() {
        return Ok(Migration::AlreadyInstalled);
    }
    require(!dir.join("migration.installed").exists() || retry)?;
    if retry && dir.join("migration.installed").exists() {
        fs::remove_file(dir.join("migration.installed")).map_err(err)?;
    }
    let (id, key) = image::authority()?;
    migration::migrate(
        migration::Policy {
            id: &id,
            key: &key,
            home: dir,
            minimum,
            retry,
        },
        |name, limit| {
            if !permitted(app) {
                return Err(io::Error::other("paused"));
            }
            part(dir, name, limit).map_err(io::Error::other)
        },
        |path, seq, sha| Ok(verified_setup(path, seq, sha)),
        || {
            permitted(app)
                && host::snapshot(app, false).is_ok_and(|s| s["busy"] != true)
                && supervisor::backup(&cache_path()).is_ok()
        },
        |file, version, sha| {
            let _guard = Work::begin().map_err(io::Error::other)?;
            if !permitted(app) || floor() > version {
                return Ok(false);
            }
            let installed = install(file, version, sha).map_err(io::Error::other)?;
            Ok(installed && checked_target(version).is_ok())
        },
    )
    .map_err(err)
}

#[cfg(feature = "quietshift-local")]
fn install(_exe: &Path, _version: u64, _sha: &str) -> Result<bool> {
    let root = local_root();
    require(root.join("migration-test").is_file())?;
    trace("migration test permission");
    if root.join("decline").exists() {
        return Ok(false);
    }
    fs::rename(root.join("prepared"), root.join("qs-bridge")).map_err(err)?;
    Ok(true)
}

#[cfg(not(feature = "quietshift-local"))]
fn install(exe: &Path, version: u64, sha: &str) -> Result<bool> {
    use windows::{
        core::{w, HSTRING, PCWSTR},
        Win32::{
            Foundation::{CloseHandle, WAIT_OBJECT_0},
            System::{Com::*, Threading::*},
            UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
        },
    };
    // No already installed, possibly in-use machine entry is ever replaced
    // by this migration. Copies inherit the protected target's ACL.
    let root = Path::new(r"C:\Program Files");
    require(sets::protected(root) && !Path::new(sets::INSTALL).try_exists().map_err(err)?)?;
    let name = format!("WinDeck-Setup-{}.exe", uuid::Uuid::new_v4());
    let dest = root.join(&name);
    require(!dest.try_exists().map_err(err)? && verified_setup(exe, version, sha))?;
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(err)?;
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe { CoUninitialize() }
            }
        }
        let _guard = Com;
        let operation: IFileOperation =
            CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER).map_err(err)?;
        operation
            .SetOperationFlags(
                FOF_NOCOPYSECURITYATTRIBS
                    | FOF_NO_CONNECTED_ELEMENTS
                    | FOF_NORECURSEREPARSE
                    | FOFX_SHOWELEVATIONPROMPT
                    | FOFX_EARLYFAILURE,
            )
            .map_err(err)?;
        let source: IShellItem =
            SHCreateItemFromParsingName(&HSTRING::from(exe), None).map_err(err)?;
        let folder: IShellItem =
            SHCreateItemFromParsingName(&HSTRING::from(root), None).map_err(err)?;
        operation
            .CopyItem(&source, &folder, &HSTRING::from(&name), None)
            .map_err(err)?;
        operation.PerformOperations().map_err(err)?;
        if operation.GetAnyOperationsAborted().map_err(err)?.as_bool() {
            return Ok(false);
        }
        let _lock = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&dest)
            .map_err(err)?;
        require(
            sets::protected(&dest)
                && verified_setup(&dest, version, sha)
                && !Path::new(sets::INSTALL).try_exists().map_err(err)?,
        )?;
        let path = win_util::to_wide(dest.to_str().ok_or("install path")?);
        let mut op = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
            lpVerb: w!("runas"),
            lpFile: PCWSTR(path.as_ptr()),
            lpDirectory: w!(r"C:\Program Files"),
            lpParameters: w!("/S /UPDATE /WDTRANSFER"),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        if ShellExecuteExW(&mut op).is_err() {
            return Ok(false);
        }
        let mut code = 1;
        let ok = WaitForSingleObject(op.hProcess, 300000) == WAIT_OBJECT_0
            && GetExitCodeProcess(op.hProcess, &mut code).is_ok()
            && code == 0;
        let _ = CloseHandle(op.hProcess);
        Ok(ok)
    }
}

pub(super) struct Transfer {
    pub peer: Peer,
    pub session: ComponentSession,
    pub snapshot: Value,
}

// Both ends bind the inherited anonymous pipes to the publisher and the old
// supervisor's lifetime. No snapshot is placed in an argument, file or socket.
fn transfer(app: &AppHandle) -> Result<()> {
    let _file = checked_target(floor())?;
    let parent = entry_pid();
    let born = win_util::process_create_time(parent).ok_or("missing supervisor")?;
    let mut child = Command::new(target())
        .arg("--quietshift-import")
        .current_dir(target().parent().ok_or("install root")?)
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env_remove("QUIETSHIFT_SIGNING_KEY")
        .spawn()
        .map_err(err)?;
    let child_id = child.id();
    let mut send = child.stdin.take().ok_or("migration pipe")?;
    let mut input = BufReader::new(child.stdout.take().ok_or("migration pipe")?);
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        while let Ok(row) = read_line(&mut input) {
            if tx.send(row).is_err() {
                break;
            }
        }
    });
    let reply = || rx.recv_timeout(Duration::from_secs(40)).map_err(err);
    require(reply()?["ready"] == child_id)?;
    let result = (|| -> Result<()> {
        loop {
            require(
                !host::stopping()
                    && !sealed()
                    && policy(&app.state::<AppState>())["authorized"] == true
                    && platform::standard()
                    && child.try_wait().map_err(err)?.is_none(),
            )?;
            std::thread::sleep(Duration::from_millis(400));
            let original = host::snapshot(app, false)?;
            if original["busy"] == true {
                continue;
            }
            let mut saved = original.clone();
            let _lease = if let Some(id) = original["mijiaLive"].as_str() {
                let (lease, code) =
                    crate::mijia::continuity::Bridge::rebind(id, child_id).map_err(err)?;
                saved["mijiaLive"] = json!(code);
                saved["requireMijia"] = json!(true);
                Some(lease)
            } else {
                None
            };
            writeln!(
                send,
                "{}",
                json!({"snapshot":saved,"pid":parent,"born":born})
            )
            .map_err(err)?;
            let answer = reply()?;
            let pid = u32::try_from(answer["host"].as_u64().ok_or("new host")?).map_err(err)?;
            supervisor::backup(&cache_path())?;
            let checked = host::snapshot(app, true)?;
            if checked != original {
                unseal(app);
                continue;
            }
            require(child.try_wait().map_err(err)?.is_none())?;
            writeln!(send, "{}", json!({"accept":pid})).map_err(err)?;
            require(reply()?["accepted"] == pid)?;
            if platform::foreground() == std::process::id() {
                platform::allow_focus(pid)
            }
            quitting();
            host::stop(app);
            return Ok(());
        }
    })();
    if result.is_err() {
        unseal(app)
    }
    result
}
fn unseal(app: &AppHandle) {
    if WORK
        .compare_exchange(SEALED, 0, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
        && app.get_webview_window("main").is_some()
    {
        let _ = host::ui("resume", Value::Null);
    }
}

pub(super) fn receive() -> Result<()> {
    use windows::Win32::System::{Console::*, Pipes::GetNamedPipeServerProcessId};
    require(platform::standard() && std::env::current_exe().map_err(err)? == target())?;
    let mut sender = 0;
    for std in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE] {
        let mut id = 0;
        unsafe {
            GetNamedPipeServerProcessId(GetStdHandle(std).map_err(err)?, &mut id).map_err(err)?
        }
        require(id > 4 && (sender == 0 || id == sender))?;
        sender = id;
    }
    let host = PathBuf::from(win_util::query_process_exe_path(sender).ok_or("old host")?);
    let seq = image::serial(&platform::file_version(&host)?)?;
    require(seq >= image::serial("0.2.15")? && seq <= serial())?;
    platform::verify_host(&host, seq)?;
    let _file = checked_target(seq)?;
    let session = sets::open()?;
    let mut peer = Peer::grouped(&cache_path(), session.current(), false)?;
    let mut reader = BufReader::new(io::stdin());
    let say = |v: Value| writeln!(io::stdout().lock(), "{v}").map_err(err);
    say(json!({"ready":std::process::id()}))?;
    let mut pending = read_line(&mut reader)?;
    let pid = u32::try_from(pending["pid"].as_u64().ok_or("old supervisor")?).map_err(err)?;
    let born = pending["born"].as_u64().ok_or("old lifetime")?;
    require(pid > 4 && win_util::process_create_time(pid) == Some(born))?;
    loop {
        require(pending["pid"] == pid && pending["born"] == born)?;
        let saved = pending["snapshot"].clone();
        require(saved["state"].is_null() || saved["state"]["schema"] == 1)?;
        peer.ok("restore", saved.clone())?;
        say(json!({"host":peer.pid()}))?;
        pending = read_line(&mut reader)?;
        if pending["accept"] == peer.pid() {
            require(peer.alive())?;
            return resume_after_exit(pid, born, session, peer, saved, say);
        }
    }
}
fn resume_after_exit(
    pid: u32,
    born: u64,
    session: ComponentSession,
    peer: Peer,
    snapshot: Value,
    say: impl FnOnce(Value) -> Result<()>,
) -> Result<()> {
    // Creation times remain readable on a terminated process while another
    // process has an open handle. Wait on the actual supervisor, not its PID.
    use windows::Win32::{
        Foundation::{CloseHandle, WAIT_OBJECT_0},
        System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
    };
    let owner = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }.map_err(err)?;
    let stopped = (|| -> Result<()> {
        require(win_util::process_create_time(pid) == Some(born))?;
        say(json!({"accepted":peer.pid()}))?;
        require(unsafe { WaitForSingleObject(owner, 20000) } == WAIT_OBJECT_0)
    })();
    unsafe {
        let _ = CloseHandle(owner);
    }
    stopped?;
    trace("migration previous supervisor exited");
    supervisor::run(
        &[],
        Some(Transfer {
            peer,
            session,
            snapshot,
        }),
    );
    Ok(())
}
