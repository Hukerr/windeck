//! User-initiated HMCL downloads. The webview cannot supply a URL, checksum,
//! filename or destination. These files never enter WinDeck's update queue.
use std::cell::Cell;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tauri::{ipc::Channel, Manager, WebviewWindow};
use windows::core::{HRESULT, PCWSTR};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS};
use windows::Win32::Storage::FileSystem::{MoveFileW, FILE_SHARE_READ};

use super::updater::{sha256_file_hex, validate_pe_file, winhttp_io};
use super::win_util;

pub(crate) mod environment;

const WEBSITE: &str = "https://hmcl.huangyuhui.net/download/";
const MAX_BYTES: u64 = 48 * 1024 * 1024;
static ACTIVE: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

struct Transfer(Arc<AtomicBool>);

impl Transfer {
    fn start() -> Result<Self> {
        let mut active = ACTIVE.lock();
        if active.is_some() {
            return Err(Failure::Busy);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *active = Some(cancel.clone());
        Ok(Self(cancel))
    }
}

impl Drop for Transfer {
    fn drop(&mut self) {
        ACTIVE.lock().take();
    }
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Failure {
    Busy,
    Cancelled,
    Network,
    Release,
    Integrity,
    Save,
}

type Result<T> = std::result::Result<T, Failure>;

#[derive(Deserialize)]
struct Manifest {
    stable: Release,
}

#[derive(Deserialize)]
struct Release {
    version: String,
    exe: Asset,
}

#[derive(Deserialize)]
struct Asset {
    url: String,
    sha256: String,
}

impl Release {
    fn parse(body: &[u8]) -> Result<Self> {
        let release = serde_json::from_slice::<Manifest>(body)
            .map_err(|_| Failure::Release)?
            .stable;
        let version = &release.version;
        let hash = &release.exe.sha256;
        if !(3..=4).contains(&version.split('.').count())
            || version
                .split('.')
                .any(|s| s.is_empty() || s.len() > 5 || !s.bytes().all(|b| b.is_ascii_digit()))
            || hash.len() != 64
            || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            || !release.is_release_url(&release.exe.url)
        {
            return Err(Failure::Release);
        }
        Ok(release)
    }

    fn is_release_url(&self, url: &str) -> bool {
        let v = &self.version;
        url == format!("https://hmcl.glavo.site/download/HMCL-{v}.exe")
            || url
                == format!("https://cnb.cool/HMCL-dev/HMCL/-/releases/download/v{v}/HMCL-{v}.exe")
            || url
                == format!("https://github.com/HMCL-dev/HMCL/releases/download/v{v}/HMCL-{v}.exe")
    }

    fn allows(&self, url: &str) -> bool {
        // CDN signatures live in the query string, never in the authority or path.
        let path = url.split('?').next().unwrap_or_default();
        if path.contains(['\\', '#', '%']) || path.contains("..") {
            return false;
        }
        self.is_release_url(path)
            || path.starts_with("https://asset.cnb.cool/assets/")
            || path.starts_with(
                "https://release-assets.githubusercontent.com/github-production-release-asset/37844001/",
            )
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Progress {
    version: String,
    bytes: u64,
    total: Option<u64>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Saved {
    path: PathBuf,
    sha256: String,
    bytes: u64,
}

struct Partial(PathBuf);
impl Drop for Partial {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

// MoveFileW, unlike std::fs::rename on Windows, never replaces a destination.
// Renaming within Downloads also preserves the file's Internet zone stream.
fn publish(part: &Path, dir: &Path, version: &str) -> Result<PathBuf> {
    let mut from = win_util::path_to_wide_no_nul(part);
    from.push(0);
    for i in 0..100 {
        let suffix = if i == 0 {
            String::new()
        } else {
            format!(" ({i})")
        };
        let dest = dir.join(format!("HMCL-{version}{suffix}.exe"));
        let mut to = win_util::path_to_wide_no_nul(&dest);
        to.push(0);
        match unsafe { MoveFileW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr())) } {
            Ok(()) => return Ok(dest),
            Err(e)
                if e.code() == HRESULT::from_win32(ERROR_ALREADY_EXISTS.0)
                    || e.code() == HRESULT::from_win32(ERROR_FILE_EXISTS.0) =>
            {
                continue
            }
            Err(_) => return Err(Failure::Save),
        }
    }
    Err(Failure::Save)
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(Failure::Cancelled)
    } else {
        Ok(())
    }
}

fn save(
    dir: &Path,
    release: &Release,
    cancel: &AtomicBool,
    write: impl FnOnce(&mut File) -> Result<()>,
) -> Result<Saved> {
    check_cancel(cancel)?;
    let temp = dir.join(format!("HMCL-{}.part", uuid::Uuid::new_v4()));
    let writer = OpenOptions::new()
        .create_new(true)
        .write(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(&temp)
        .map_err(|_| Failure::Save)?;
    let part = Partial(temp);
    // Drop the open writer before the cleanup guard on every early return.
    let mut file = writer;
    write(&mut file)?;
    check_cancel(cancel)?;
    file.sync_all().map_err(|_| Failure::Save)?;
    let bytes = file.metadata().map_err(|_| Failure::Save)?.len();
    validate_pe_file(&part.0, true).map_err(|_| Failure::Integrity)?;
    let sha256 = sha256_file_hex(&part.0).map_err(|_| Failure::Save)?;
    if !sha256.eq_ignore_ascii_case(&release.exe.sha256) {
        return Err(Failure::Integrity);
    }
    // Leave Windows' normal protection in place for files from the Internet.
    let mut zone = part.0.as_os_str().to_owned();
    zone.push(":Zone.Identifier");
    let mark = format!(
        "[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl={WEBSITE}\r\nHostUrl={}\r\n",
        release.exe.url
    );
    fs::write(zone, mark).map_err(|_| Failure::Save)?;
    drop(file);
    check_cancel(cancel)?;
    let path = publish(&part.0, dir, &release.version)?;
    Ok(Saved {
        path,
        sha256,
        bytes,
    })
}

fn download(
    dir: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Progress) -> bool,
) -> Result<Saved> {
    check_cancel(cancel)?;
    let response = winhttp_io::get_bytes(
        "hmcl.huangyuhui.net",
        443,
        "/api/download_link",
        "Accept: application/json\r\n",
        32 * 1024,
        8_000,
    );
    check_cancel(cancel)?;
    let (status, data) = response.map_err(|_| Failure::Network)?;
    if status != 200 {
        return Err(Failure::Network);
    }
    let release = Release::parse(&data)?;
    let mut report = |bytes, total| {
        progress(Progress {
            version: release.version.clone(),
            bytes,
            total,
        })
    };
    if !report(0, None) {
        return Err(Failure::Cancelled);
    }
    save(dir, &release, cancel, |file| {
        let total = Cell::new(None);
        let mut received = 0;
        let mut last = Instant::now();
        let mut failure = Failure::Network;
        let result = winhttp_io::stream_download_checked(
            &release.exe.url,
            |url| !cancel.load(Ordering::Relaxed) && release.allows(url),
            MAX_BYTES,
            |size| total.set(size),
            |chunk| {
                received += chunk.len() as u64;
                let notify =
                    last.elapsed() >= Duration::from_millis(120) || total.get() == Some(received);
                if cancel.load(Ordering::Relaxed) || (notify && !report(received, total.get())) {
                    failure = Failure::Cancelled;
                } else if file.write_all(chunk).is_err() {
                    failure = Failure::Save;
                } else {
                    if notify {
                        last = Instant::now();
                    }
                    return Ok(());
                }
                Err(super::error::AppError::System(
                    "HMCL download interrupted".into(),
                ))
            },
        );
        check_cancel(cancel)?;
        result.map_err(|_| failure)?;
        if total.get().is_some_and(|size| size != received) {
            return Err(Failure::Integrity);
        }
        Ok(())
    })
}

#[tauri::command]
pub(crate) async fn download_hmcl(
    window: WebviewWindow,
    on_progress: Channel<Progress>,
) -> Result<Saved> {
    if window.label() != crate::tray::MAIN_WINDOW_LABEL {
        return Err(Failure::Save);
    }
    let dir = window.path().download_dir().map_err(|_| Failure::Save)?;
    download_to(dir, on_progress).await
}

async fn download_to(dir: PathBuf, on_progress: Channel<Progress>) -> Result<Saved> {
    let _flight = crate::quietshift::Work::begin().map_err(|_| Failure::Save)?;
    let transfer = Transfer::start()?;
    tauri::async_runtime::spawn_blocking(move || {
        let dir = win_util::canonical_safe_path(dir.to_str().ok_or(Failure::Save)?, true)
            .map_err(|_| Failure::Save)?;
        download(&dir, &transfer.0, |p| on_progress.send(p).is_ok())
    })
    .await
    .map_err(|_| Failure::Save)?
}

#[tauri::command]
pub(crate) fn cancel_hmcl(window: WebviewWindow) {
    if window.label() == crate::tray::MAIN_WINDOW_LABEL {
        if let Some(cancel) = ACTIVE.lock().as_ref() {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

#[tauri::command]
pub(crate) fn open_hmcl_site(
    window: WebviewWindow,
    java: Option<bool>,
) -> super::error::AppResult<()> {
    if window.label() != crate::tray::MAIN_WINDOW_LABEL {
        return Err(super::error::AppError::InvalidInput(
            "请在主窗口打开官网".into(),
        ));
    }
    win_util::open_trusted_https(if java == Some(true) {
        environment::java_download_page()
    } else {
        WEBSITE
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    pub(super) struct Temp(pub(super) PathBuf);
    impl Temp {
        pub(super) fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("HMCL 下载 {}", uuid::Uuid::new_v4()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn manifest() -> serde_json::Value {
        json!({
            "stable": { "version": "3.17.3", "exe": {
                "sha256": "a".repeat(64),
                "url": "https://hmcl.glavo.site/download/HMCL-3.17.3.exe"
            }},
            "dev": { "version": "4.0.0" }
        })
    }

    #[test]
    fn a_second_request_never_starts_and_retry_has_a_fresh_token() {
        let first = Transfer::start().unwrap();
        assert!(matches!(Transfer::start(), Err(Failure::Busy)));
        first.0.store(true, Ordering::Relaxed);
        assert_eq!(check_cancel(&first.0), Err(Failure::Cancelled));
        drop(first);
        let retry = Transfer::start().unwrap();
        assert_eq!(check_cancel(&retry.0), Ok(()));
    }

    #[test]
    fn only_the_official_stable_windows_build_is_accepted() {
        let parse = |v: &serde_json::Value| Release::parse(v.to_string().as_bytes());
        let release = parse(&manifest()).unwrap();
        assert_eq!(release.version, "3.17.3");
        for good in [
            "https://hmcl.glavo.site/download/HMCL-3.17.3.exe",
            "https://cnb.cool/HMCL-dev/HMCL/-/releases/download/v3.17.3/HMCL-3.17.3.exe",
            "https://asset.cnb.cool/assets/t/id?token=x",
            "https://github.com/HMCL-dev/HMCL/releases/download/v3.17.3/HMCL-3.17.3.exe",
            "https://release-assets.githubusercontent.com/github-production-release-asset/37844001/id?sig=abcd",
        ] {
            assert!(release.allows(good));
            assert!(!super::super::updater::is_allowed_release_url(good));
        }
        for invalid in [
            "https://hmcl.glavo.site/download/HMCL-3.17.4.exe",
            "https://hmcl.glavo.site/download/HMCL-3.17.3.jar",
            "http://asset.cnb.cool/assets/t/id",
            "https://asset.cnb.cool.evil.example/assets/id",
            "https://asset.cnb.cool@invalid.example/assets/id",
            "https://asset.cnb.cool/assets/../other",
            "https://github.com/Other/HMCL/releases/download/v3.17.3/HMCL-3.17.3.exe",
            "https://release-assets.githubusercontent.com/github-production-release-asset/1/id",
        ] {
            assert!(!release.allows(invalid));
            let mut bad = manifest();
            bad["stable"]["exe"]["url"] = json!(invalid);
            assert!(matches!(parse(&bad), Err(Failure::Release)));
        }
        let mut bad = manifest();
        bad["stable"]["exe"]["sha256"] = json!("g".repeat(64));
        assert!(parse(&bad).is_err());
        bad = manifest();
        bad["stable"]["version"] = json!("../3");
        assert!(parse(&bad).is_err());
        assert!(Release::parse(br#"{"dev":{}}"#).is_err());
    }

    #[test]
    fn interrupted_or_invalid_download_leaves_no_partial_or_executable() {
        let temp = Temp::new();
        let release = Release::parse(manifest().to_string().as_bytes()).unwrap();
        let cancel = AtomicBool::new(false);
        for cause in [Failure::Network, Failure::Integrity, Failure::Cancelled] {
            let result = save(&temp.0, &release, &cancel, |file| {
                file.write_all(b"not a launcher").unwrap();
                if cause == Failure::Network {
                    return Err(Failure::Network);
                }
                cancel.store(cause == Failure::Cancelled, Ordering::Relaxed);
                Ok(())
            });
            assert_eq!(result.unwrap_err(), cause);
            assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 0);
        }
    }

    #[test]
    fn mismatched_hash_fails_and_a_valid_file_never_overwrites_an_existing_copy() {
        let temp = Temp::new();
        let existing = temp.0.join("HMCL-3.17.3.exe");
        fs::write(&existing, b"previous").unwrap();
        let mut release = Release::parse(manifest().to_string().as_bytes()).unwrap();
        let cancel = AtomicBool::new(false);
        // A header-only fixture with no program code.
        let mut data = vec![0; 65536];
        data[..2].copy_from_slice(b"MZ");
        data[60] = 128;
        data[128..134].copy_from_slice(b"PE\0\0\x4c\x01");
        data[152..154].copy_from_slice(b"\x0b\x01");
        let write = |file: &mut File| file.write_all(&data).map_err(|_| Failure::Save);
        assert_eq!(
            save(&temp.0, &release, &cancel, write).unwrap_err(),
            Failure::Integrity
        );
        let fixture = temp.0.join("fixture.bin");
        fs::write(&fixture, &data).unwrap();
        release.exe.sha256 = sha256_file_hex(&fixture).unwrap();
        let saved = save(&temp.0, &release, &cancel, write).unwrap();
        assert_eq!(saved.path, temp.0.join("HMCL-3.17.3 (1).exe"));
        assert_eq!(fs::read(&existing).unwrap(), b"previous");
        assert_eq!(fs::read(&saved.path).unwrap(), data);
        let zone = fs::read_to_string(format!("{}:Zone.Identifier", saved.path.display())).unwrap();
        assert!(zone.contains("ZoneId=3\r\n"));
        assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 3);
    }

    #[test]
    #[ignore = "downloads the official stable EXE to a temporary directory without running it"]
    fn live_windows_download() {
        let temp = Temp::new();
        let mut received = 0;
        let saved = download(&temp.0, &AtomicBool::new(false), |p| {
            assert!(p.bytes >= received);
            received = p.bytes;
            true
        })
        .unwrap();
        assert_eq!(sha256_file_hex(&saved.path).unwrap(), saved.sha256);
        assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 1);
        assert!(received > 0);
        eprintln!(
            "Verified {:?} {} bytes SHA-256 {}",
            saved.path.file_name().unwrap(),
            saved.bytes,
            saved.sha256
        );
    }
}
