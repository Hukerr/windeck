use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use chrono::{DateTime, Local, Utc};
use parking_lot::Mutex;
use serde::Deserialize;
use subtle::ConstantTimeEq;

use crate::core::error::{AppError, AppResult};
use crate::core::store::Store;
use crate::core::types::{
    ReleaseAssetInfo, StagedUpdateMeta, UpdateAccess, UpdateCheckResult, UpdateDownloadStatus,
    UpdateOverviewStatus, UpdateReminderState,
};

pub const GITHUB_REPO_URL: &str = "https://github.com/Hukerr/windeck";
pub const GITHUB_RELEASES_URL: &str = "https://github.com/Hukerr/windeck/releases";
pub const GITHUB_LATEST_API_URL: &str =
    "https://api.github.com/repos/Hukerr/windeck/releases/latest";

#[cfg(windows)]
const GITHUB_API_HOST: &str = "api.github.com";
#[cfg(windows)]
const GITHUB_API_PATH: &str = "/repos/Hukerr/windeck/releases/latest";
#[cfg(windows)]
const MAX_API_RESPONSE_BYTES: usize = 256 * 1024;
#[cfg(windows)]
const MAX_CHECKSUM_BYTES: usize = 64 * 1024;
#[cfg(windows)]
const MAX_ASSET_DOWNLOAD_BYTES: u64 = 100 * 1024 * 1024;
#[cfg(windows)]
const MAX_REDIRECT_HOPS: usize = 6;
const MAX_NOTES_CHARS: usize = 4000;
pub const UPDATE_REMINDER_KV_KEY: &str = "update_reminder_state";
const AUTO_FAIL_BACKOFF_SECS: i64 = 1800;

pub type UpdateStateCallback = Arc<dyn Fn(&UpdateOverviewStatus) + Send + Sync>;

static DOWNLOAD_STATE: OnceLock<Mutex<UpdateDownloadStatus>> = OnceLock::new();
static DOWNLOAD_GEN: AtomicU64 = AtomicU64::new(0);
static DOWNLOAD_CANCEL: AtomicBool = AtomicBool::new(false);
static CHECK_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static APPLY_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static LAST_AUTO_FAIL_TS: AtomicI64 = AtomicI64::new(0);
static AUTO_PREDL_TRIED_TAG: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static UPDATE_CALLBACK: OnceLock<Mutex<Option<UpdateStateCallback>>> = OnceLock::new();

pub fn set_update_state_callback(cb: UpdateStateCallback) {
    *UPDATE_CALLBACK
        .get_or_init(|| Mutex::new(None))
        .lock() = Some(cb);
}

fn emit_update_state(status: &UpdateOverviewStatus) {
    let cb = UPDATE_CALLBACK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .clone();
    if let Some(f) = cb {
        f(status);
    }
}

fn auto_predl_tried() -> &'static Mutex<Option<String>> {
    AUTO_PREDL_TRIED_TAG.get_or_init(|| Mutex::new(None))
}

struct InFlightGuard(&'static AtomicBool);
impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn strip_tag_v(tag: &str) -> &str {
    tag.trim()
        .strip_prefix('v')
        .or_else(|| tag.trim().strip_prefix('V'))
        .unwrap_or(tag.trim())
        .trim()
}

fn validate_tag(tag: &str) -> AppResult<String> {
    let clean = tag.trim().to_string();
    if clean.is_empty() || clean.len() > 48 || clean.chars().any(char::is_control) {
        return Err(AppError::InvalidInput("非法的版本号标签".into()));
    }
    Ok(clean)
}

// See SECURITY.md. Pause the entire release while the detection in its
// installed executable is unresolved, including older staged copies.
const HELD_RELEASE: &str = "v0.1.34 因 Microsoft Defender 检测已暂停更新。请保留隔离并等待后续安全公告。";
const HELD_SHA256: [&str; 3] = [
    "58a924bbe51f3494d3a25eb47e35a7b08dbcf3d288e8491a35a234a5dd878414",
    "36112cf94f850919658ecd7ebfc564fd7a648893c798774936a2b7b3bd79aba9",
    "c4ed20f243df2f5eaa4213a83c5e4cfa4553cd9634dd7641bcd03a4624f3c306",
];

fn held_version(tag: &str) -> bool {
    matches!(parse_semver(strip_tag_v(tag)), Some((0, 1, 34, _)))
}

fn held_digest(hash: &str) -> bool {
    HELD_SHA256.iter().any(|v| v.eq_ignore_ascii_case(hash.trim()))
}

// Only pair a release with its own named Windows artifacts and manifest.
// The renderer and saved state must not select an arbitrary URL or an older build.
fn check_package(tag: &str, name: &str, current_version: &str) -> AppResult<()> {
    if held_version(tag) {
        return Err(AppError::InvalidInput(HELD_RELEASE.into()));
    }
    let version = strip_tag_v(tag);
    if !version.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        || version.split('.').count() != 3
        || parse_semver(version).is_none()
        || tag != format!("v{version}")
        || compare_versions(current_version, version) < 0
        || (name != format!("WinDeck-{version}-x64-setup.exe")
            && name != format!("WinDeck-{version}-x64-portable.exe"))
    {
        return Err(AppError::InvalidInput(
            "更新包名称或版本不符合正式发行规则，已取消操作".into(),
        ));
    }
    Ok(())
}

fn release_download_urls(tag: &str, name: &str) -> (String, String) {
    let base = format!("{GITHUB_RELEASES_URL}/download/{tag}");
    (format!("{base}/{name}"), format!("{base}/SHA256SUMS.txt"))
}

fn check_download_urls(
    tag: &str,
    name: &str,
    url: &str,
    manifest: Option<&str>,
) -> AppResult<(String, String)> {
    let expected = release_download_urls(tag, name);
    if manifest.is_none() {
        return Err(AppError::InvalidInput(
            "该发行版缺少官方 SHA256SUMS.txt，已取消下载".into(),
        ));
    }
    if !is_allowed_release_url(url)
        || expected.0 != url.trim()
        || manifest.map(str::trim) != Some(expected.1.as_str())
    {
        return Err(AppError::InvalidInput(
            "更新包和校验清单必须来自同一官方发行版".into(),
        ));
    }
    Ok(expected)
}

fn load_reminder_state(store: &Store) -> UpdateReminderState {
    store
        .get_kv(UPDATE_REMINDER_KV_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<UpdateReminderState>(&raw).ok())
        .unwrap_or_default()
}

fn save_reminder_state(store: &Store, state: &UpdateReminderState) -> AppResult<()> {
    let raw = serde_json::to_string(state)?;
    store.set_kv(UPDATE_REMINDER_KV_KEY, &raw)
}

fn access_for(
    elevated: Option<bool>,
    already_reopened: bool,
    linked: impl FnOnce() -> bool,
) -> UpdateAccess {
    match elevated {
        Some(false) => UpdateAccess::Direct,
        // A compatibility rule can force every launch back into administrator mode.
        Some(true) if !already_reopened && linked() => UpdateAccess::SwitchToStandard,
        _ => UpdateAccess::Manual,
    }
}

fn current_access() -> UpdateAccess {
    #[cfg(windows)]
    {
        access_for(
            crate::core::system_info::current_process_elevation(),
            std::env::args_os().any(|s| s == "--update-reopen"),
            crate::core::win_util::can_reopen_for_update,
        )
    }
    #[cfg(not(windows))]
    {
        UpdateAccess::Manual
    }
}

impl UpdateDownloadStatus {
    fn is_verified_package(&self) -> bool {
        self.phase == "ready" && self.sha256_verified
    }

    fn set_access(&mut self, access: UpdateAccess) {
        self.access = access;
        self.can_apply = self.is_verified_package() && access == UpdateAccess::Direct;
    }
}

fn idle_download_status() -> UpdateDownloadStatus {
    UpdateDownloadStatus {
        phase: "idle".into(),
        tag: None,
        asset_name: None,
        asset_kind: None,
        downloaded_bytes: 0,
        total_bytes: 0,
        speed_bytes_per_sec: 0,
        sha256_verified: false,
        sha256_actual: None,
        sha256_expected: None,
        saved_path: None,
        error: None,
        access: current_access(),
        can_apply: false,
        apply_mode: None,
    }
}

fn dl_state() -> &'static Mutex<UpdateDownloadStatus> {
    DOWNLOAD_STATE.get_or_init(|| Mutex::new(idle_download_status()))
}

pub fn get_update_download_status() -> UpdateDownloadStatus {
    dl_state().lock().clone()
}

pub fn cancel_update_download_and_notify(
    store: Option<&Store>,
    data_dir: Option<&Path>,
) -> UpdateDownloadStatus {
    DOWNLOAD_CANCEL.store(true, Ordering::SeqCst);
    let snapshot = {
        let mut st = dl_state().lock();
        if let Some(ref tag) = st.tag {
            *auto_predl_tried().lock() = Some(tag.clone());
        }
        if matches!(
            st.phase.as_str(),
            "fetching_checksum" | "downloading" | "verifying"
        ) {
            st.phase = "cancelled".into();
            st.speed_bytes_per_sec = 0;
            st.can_apply = false;
            st.error = Some("已取消下载".into());
        }
        st.clone()
    };
    if let Some(s) = store {
        let overview = get_update_overview(s, data_dir);
        emit_update_state(&overview);
    }
    snapshot
}

pub fn cancel_update_download() -> UpdateDownloadStatus {
    cancel_update_download_and_notify(None, None)
}

pub fn current_app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Only a registered installation may be overwritten silently. A portable copy can
/// sit beside another program's uninstall.exe, including in a shared tools folder.
fn nsis_install_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use crate::core::types::RegHive;
        use crate::core::win_util::reg;

        let exe = std::env::current_exe().ok()?;
        if !exe.file_name()?.eq_ignore_ascii_case("windeck.exe") {
            return None;
        }
        let dir = exe.parent()?;
        // Tauri writes InstallLocation with surrounding quotes. Older NSIS installs
        // also save the plain directory in the per-product key.
        let key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\WinDeck";
        for (hive, wow64) in [
            (RegHive::Hkcu, false),
            (RegHive::Hklm, false),
            (RegHive::Hklm, true),
        ] {
            let location = reg::read_string(hive, key, "InstallLocation", wow64);
            if location.is_some_and(|(path, _)| matches_install_dir(dir, &path)) {
                return Some(dir.to_owned());
            }
        }
        if dir.join("uninstall.exe").is_file()
            && reg::read_string(RegHive::Hkcu, r"Software\windeck\WinDeck", "", false)
                .is_some_and(|(path, _)| matches_install_dir(dir, &path))
        {
            return Some(dir.to_owned());
        }
    }
    None
}

fn matches_install_dir(dir: &Path, registered: &str) -> bool {
    let location = registered
        .trim()
        .trim_matches('"')
        .trim_end_matches(['\\', '/']);
    !location.is_empty() && dir.as_os_str().eq_ignore_ascii_case(location)
}

pub fn detect_install_mode() -> &'static str {
    if nsis_install_dir().is_some() {
        "nsis"
    } else {
        "portable"
    }
}

/// Strictly allowlists official WinDeck GitHub repository and release download URLs.
pub fn is_allowed_release_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed.len() > 320
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
        || trimmed.contains(['\\', '"', '\'', '<', '>', '`', '@'])
        || trimmed.contains("..")
    {
        return false;
    }
    if trimmed == GITHUB_REPO_URL || trimmed == GITHUB_RELEASES_URL {
        return true;
    }
    let Some(path) = trimmed.strip_prefix("https://github.com/Hukerr/windeck/releases/") else {
        return false;
    };
    let mut parts = path.split('/');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some("tag"), Some(tag), None, None) => parse_semver(tag).is_some() && !held_version(tag),
        (Some("download"), Some(tag), Some(name), None) => {
            (name == "SHA256SUMS.txt" && parse_semver(tag).is_some() && !held_version(tag))
                || check_package(tag, name, "0.0.0").is_ok()
        }
        _ => false,
    }
}

/// Parses an `https://` URL into `(host, port, path_and_query)`. Rejects userinfo (`@`),
/// non-HTTPS schemes, whitespace, and control characters.
fn parse_https_url(url: &str) -> Option<(String, u16, String)> {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed.len() > 4096
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let rest = trimmed.strip_prefix("https://")?;
    let without_frag = rest.split('#').next().unwrap_or(rest);
    let (authority, path) = match without_frag.find('/') {
        Some(idx) => (&without_frag[..idx], &without_frag[idx..]),
        None => (without_frag, "/"),
    };
    if authority.is_empty() || authority.contains('@') || authority.contains('\\') {
        return None;
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok()?),
        None => (authority, 443),
    };
    if host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
    {
        return None;
    }
    Some((host.to_ascii_lowercase(), port, path.to_string()))
}

/// Allowlists HTTPS redirect targets that GitHub Releases uses for serving release assets.
pub fn is_allowed_download_redirect_url(url: &str) -> bool {
    let Some((host, port, path)) = parse_https_url(url) else {
        return false;
    };
    if port != 443 {
        return false;
    }
    match host.as_str() {
        "github.com" => {
            path.starts_with("/Hukerr/windeck/releases/") && !path.contains("..")
        }
        "objects.githubusercontent.com"
        | "release-assets.githubusercontent.com"
        | "github-releases.githubusercontent.com" => true,
        _ => false,
    }
}

/// Validates a single release executable filename to prevent path traversal.
pub fn validate_release_asset_name(name: &str) -> AppResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.len() > 120
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains("..")
        || trimmed.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
        || trimmed.chars().any(char::is_control)
        || !trimmed.to_ascii_lowercase().ends_with(".exe")
    {
        return Err(AppError::InvalidInput(format!(
            "非法的更新包文件名: {name}"
        )));
    }
    Ok(trimmed.to_string())
}

/// Opens an allowlisted WinDeck GitHub URL in the user's default browser via `ShellExecuteW`.
pub fn open_allowed_release_url(url: &str) -> AppResult<()> {
    let trimmed = url.trim();
    if !is_allowed_release_url(trimmed) {
        return Err(AppError::InvalidInput(
            "仅允许打开 WinDeck 官方 GitHub 仓库或发行版页面链接".into(),
        ));
    }

    #[cfg(windows)]
    {
        use crate::core::win_util::to_wide;
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let verb_w = to_wide("open");
        let url_w = to_wide(trimmed);
        let hinst = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(verb_w.as_ptr()),
                PCWSTR(url_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        let code = hinst.0 as isize;
        if code <= 32 {
            return Err(AppError::System(format!(
                "无法调用默认浏览器打开链接（ShellExecute 返回码 {code}）"
            )));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err(AppError::System("仅支持 Windows".into()))
    }
}

// ---------------------------------------------------------------------------
// Minimal Pure-Rust FIPS 180-4 SHA-256 (zero external crates, zero unsafe)
// ---------------------------------------------------------------------------

pub(crate) struct Sha256 {
    h: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_bits: u64,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    pub(crate) fn new() -> Self {
        Self {
            h: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c,
                0x1f83d9ab, 0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_bits: 0,
        }
    }

    fn compress(h: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (i, chunk) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(Self::K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bits = self.total_bits.wrapping_add((data.len() as u64) * 8);
        if self.buf_len > 0 {
            let need = 64 - self.buf_len;
            let take = need.min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                Self::compress(&mut self.h, &block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            Self::compress(&mut self.h, &block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize_hex(mut self) -> String {
        let bit_len = self.total_bits;
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..64].fill(0);
            let block = self.buf;
            Self::compress(&mut self.h, &block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        Self::compress(&mut self.h, &block);

        let mut out = String::with_capacity(64);
        for word in self.h {
            use std::fmt::Write;
            let _ = write!(&mut out, "{word:08x}");
        }
        out
    }
}

pub(crate) fn sha256_file_hex(path: &Path) -> AppResult<String> {
    use std::io::Read;
    let mut f =
        fs::File::open(path).map_err(|e| AppError::System(format!("读取更新文件失败: {e}")))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| AppError::System(format!("校验更新文件失败: {e}")))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize_hex())
}

/// Extracts the expected lowercase 64-hex SHA-256 digest for `file_name` from a `SHA256SUMS.txt` payload.
pub fn parse_sha256sums_for_file(text: &str, file_name: &str) -> Option<String> {
    let target = file_name.trim();
    if target.is_empty() {
        return None;
    }
    for raw_line in text.strip_prefix('\u{feff}').unwrap_or(text).lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(2, char::is_whitespace);
        let hash = parts.next()?.trim();
        let rest = parts.next()?.trim().trim_start_matches('*');
        let rest_base = rest
            .strip_prefix("./")
            .or_else(|| rest.strip_prefix(".\\"))
            .unwrap_or(rest)
            .trim();
        if hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && rest_base.eq_ignore_ascii_case(target)
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn hashes_equal_ct(expected: &str, actual: &str) -> bool {
    let e = expected.trim().to_ascii_lowercase();
    let a = actual.trim().to_ascii_lowercase();
    e.len() == 64 && a.len() == 64 && bool::from(e.as_bytes().ct_eq(a.as_bytes()))
}

/// Validates a Windows PE executable header (`MZ` -> `e_lfanew` -> `PE\0\0` -> COFF `Machine` ->
/// Optional Header `Magic`). Portable binaries must be PE32+ x64 (`0x8664` + `0x020B`); NSIS
/// installers may also be PE32 x86 (`0x014C` + `0x010B`).
pub fn validate_pe_header_bytes(
    header: &[u8],
    total_size: u64,
    allow_x86_nsis: bool,
) -> AppResult<()> {
    if total_size < 64 * 1024 {
        return Err(AppError::System(
            "下载的文件体积过小，不是有效的 Windows 可执行程序（PE 校验失败）".into(),
        ));
    }
    if header.len() < 0x40 || &header[0..2] != b"MZ" {
        return Err(AppError::System(
            "下载的文件缺少有效 DOS/MZ 文件头（PE 校验失败）".into(),
        ));
    }
    let e_lfanew =
        u32::from_le_bytes([header[0x3C], header[0x3D], header[0x3E], header[0x3F]]) as usize;
    // PE signature (4 bytes) + COFF header (20 bytes) + Optional Header magic (2 bytes) = 26 bytes.
    if e_lfanew < 0x40
        || e_lfanew > 4096
        || e_lfanew.checked_add(26).map_or(true, |end| end > header.len())
    {
        return Err(AppError::System(
            "下载的文件 PE 头偏移异常（PE 校验失败）".into(),
        ));
    }
    if &header[e_lfanew..e_lfanew + 4] != b"PE\0\0" {
        return Err(AppError::System(
            "下载的文件缺少有效 PE 签名（PE 校验失败）".into(),
        ));
    }
    let machine = u16::from_le_bytes([header[e_lfanew + 4], header[e_lfanew + 5]]);
    let opt_magic = u16::from_le_bytes([header[e_lfanew + 24], header[e_lfanew + 25]]);
    let valid_arch = match (machine, opt_magic) {
        (0x8664, 0x020B) => true,
        (0x014C, 0x010B) if allow_x86_nsis => true,
        _ => false,
    };
    if !valid_arch {
        return Err(AppError::System(format!(
            "下载的文件架构或 PE 格式不符合要求（machine=0x{machine:04X}, magic=0x{opt_magic:04X}）"
        )));
    }
    Ok(())
}

fn validate_pe_file(path: &Path, allow_x86_nsis: bool) -> AppResult<()> {
    use std::io::Read;
    let mut f =
        fs::File::open(path).map_err(|e| AppError::System(format!("读取更新文件头失败: {e}")))?;
    let total_size = f
        .metadata()
        .map_err(|e| AppError::System(format!("获取更新文件大小失败: {e}")))?
        .len();
    let mut header = vec![0u8; 8192];
    let mut filled = 0usize;
    while filled < header.len() {
        let n = f
            .read(&mut header[filled..])
            .map_err(|e| AppError::System(format!("读取更新文件头失败: {e}")))?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    validate_pe_header_bytes(&header[..filled], total_size, allow_x86_nsis)
}

// ---------------------------------------------------------------------------
// SemVer & GitHub Release JSON Parsing
// ---------------------------------------------------------------------------

fn parse_semver(raw: &str) -> Option<(u64, u64, u64, Option<String>)> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let without_build = stripped.split('+').next()?.trim();
    if without_build.is_empty() {
        return None;
    }
    let (core, pre) = match without_build.split_once('-') {
        Some((c, p)) => (c, Some(p.trim().to_string()).filter(|s| !s.is_empty())),
        None => (without_build, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch, pre))
}

fn cmp_prerelease(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let mut ia = a.split('.');
    let mut ib = b.split('.');
    loop {
        match (ia.next(), ib.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(pa), Some(pb)) => {
                let ord = match (pa.parse::<u64>(), pb.parse::<u64>()) {
                    (Ok(na), Ok(nb)) => na.cmp(&nb),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => pa.to_ascii_lowercase().cmp(&pb.to_ascii_lowercase()),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

/// Returns `1` when `latest > current`, `0` when equal, `-1` when `current > latest`.
pub fn compare_versions(current: &str, latest: &str) -> i8 {
    use std::cmp::Ordering;
    let Some((c_maj, c_min, c_pat, c_pre)) = parse_semver(current) else {
        return 0;
    };
    let Some((l_maj, l_min, l_pat, l_pre)) = parse_semver(latest) else {
        return 0;
    };
    let ord = (l_maj, l_min, l_pat).cmp(&(c_maj, c_min, c_pat));
    let final_ord = if ord != Ordering::Equal {
        ord
    } else {
        match (l_pre.as_deref(), c_pre.as_deref()) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(lp), Some(cp)) => cmp_prerelease(lp, cp),
        }
    };
    match final_ord {
        Ordering::Greater => 1,
        Ordering::Equal => 0,
        Ordering::Less => -1,
    }
}

fn format_published_local(iso: Option<&str>) -> Option<String> {
    let raw = iso?.trim();
    if raw.is_empty() {
        return None;
    }
    DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
        .ok()
        .or_else(|| Some(raw.to_string()))
}

pub fn classify_asset_kind(name: &str) -> &'static str {
    let low = name.to_ascii_lowercase();
    if low.ends_with("-setup.exe") || low.ends_with("_setup.exe") || low.ends_with(".msi") {
        "installer"
    } else if low.ends_with(".exe") {
        "portable"
    } else if low.contains("sha256") || low.ends_with(".txt") {
        "checksum"
    } else {
        "other"
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let trimmed = s.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max_chars).collect();
    out.push_str("\n…（完整更新日志请打开发行版页面查看）");
    out
}

#[derive(Debug, Deserialize)]
struct GitHubReleasePayload {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<GitHubAssetPayload>,
}

#[derive(Debug, Deserialize)]
struct GitHubAssetPayload {
    name: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    browser_download_url: String,
}

fn pick_recommended_asset(assets: &[ReleaseAssetInfo], install_mode: &str) -> Option<String> {
    let preferred = if install_mode == "nsis" {
        "installer"
    } else {
        "portable"
    };
    let fallback = if preferred == "nsis" || preferred == "installer" {
        "portable"
    } else {
        "installer"
    };
    assets
        .iter()
        .find(|a| a.kind == preferred)
        .or_else(|| assets.iter().find(|a| a.kind == fallback))
        .map(|a| a.name.clone())
}

fn parse_github_release_json(
    body: &[u8],
    current_version: &str,
    checked_at: &str,
    install_mode: &str,
) -> AppResult<UpdateCheckResult> {
    let payload: GitHubReleasePayload = serde_json::from_slice(body)
        .map_err(|e| AppError::System(format!("解析 GitHub 发行版信息失败: {e}")))?;

    let latest_tag = payload.tag_name.trim().to_string();
    if latest_tag.is_empty() {
        return Err(AppError::System("GitHub 发行版缺少版本号标签".into()));
    }
    if held_version(&latest_tag) {
        return Err(AppError::System(HELD_RELEASE.into()));
    }
    let latest_version = latest_tag
        .strip_prefix('v')
        .or_else(|| latest_tag.strip_prefix('V'))
        .unwrap_or(&latest_tag)
        .trim()
        .to_string();

    let cmp = compare_versions(current_version, &latest_version);
    let release_url = payload
        .html_url
        .as_deref()
        .map(str::trim)
        .filter(|u| is_allowed_release_url(u))
        .unwrap_or(GITHUB_RELEASES_URL)
        .to_string();

    let release_name = payload
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("WinDeck {latest_tag}"));

    let release_notes = payload
        .body
        .as_deref()
        .map(|b| truncate_chars(b, MAX_NOTES_CHARS))
        .unwrap_or_default();

    let assets: Vec<ReleaseAssetInfo> = payload
        .assets
        .into_iter()
        .filter(|a| !a.name.trim().is_empty() && is_allowed_release_url(&a.browser_download_url))
        .map(|a| ReleaseAssetInfo {
            kind: classify_asset_kind(&a.name).to_string(),
            name: a.name,
            size_bytes: a.size,
            download_url: a.browser_download_url.trim().to_string(),
        })
        .collect();

    let recommended_asset_name = pick_recommended_asset(&assets, install_mode);

    Ok(UpdateCheckResult {
        current_version: current_version.to_string(),
        latest_version,
        latest_tag,
        has_update: cmp > 0,
        is_ahead: cmp < 0,
        release_name,
        published_at: format_published_local(payload.published_at.as_deref()),
        release_notes,
        release_url,
        repo_url: GITHUB_REPO_URL.to_string(),
        assets,
        checked_at: checked_at.to_string(),
        source_url: GITHUB_LATEST_API_URL.to_string(),
        install_mode: install_mode.to_string(),
        recommended_asset_name,
    })
}

// ---------------------------------------------------------------------------
// Native WinHTTP Transport (with strict per-hop redirect allowlisting)
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod winhttp_io {
    use std::ffi::c_void;

    use crate::core::error::{AppError, AppResult};
    use crate::core::win_util::to_wide;
    use windows::core::PCWSTR;
    use windows::Win32::Networking::WinHttp::{
        WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen,
        WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData,
        WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
        WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE,
        WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE,
    };

    use super::{
        current_app_version, is_allowed_download_redirect_url, parse_https_url, MAX_REDIRECT_HOPS,
    };

    struct HandleGuard(*mut c_void);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    fn open_session(
        connect_ms: i32,
        send_ms: i32,
        recv_ms: i32,
    ) -> AppResult<HandleGuard> {
        let ua_w = to_wide(&format!("WinDeck/{}", current_app_version()));
        let raw = unsafe {
            let h = WinHttpOpen(
                PCWSTR(ua_w.as_ptr()),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            );
            if h.is_null() {
                WinHttpOpen(
                    PCWSTR(ua_w.as_ptr()),
                    WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    0,
                )
            } else {
                h
            }
        };
        if raw.is_null() {
            return Err(AppError::System(
                "无法初始化 Windows 网络请求组件 (WinHTTP)".into(),
            ));
        }
        let guard = HandleGuard(raw);
        unsafe {
            let _ = WinHttpSetTimeouts(guard.0, connect_ms, connect_ms, send_ms, recv_ms);
        }
        Ok(guard)
    }

    fn query_header_string(h_req: *mut c_void, info_level: u32) -> Option<String> {
        let mut buf_bytes: u32 = 0;
        let _ = unsafe {
            WinHttpQueryHeaders(
                h_req,
                info_level,
                PCWSTR::null(),
                None,
                &mut buf_bytes,
                std::ptr::null_mut(),
            )
        };
        if buf_bytes == 0 || buf_bytes > 16 * 1024 {
            return None;
        }
        let word_len = (buf_bytes as usize).div_ceil(2);
        let mut buf = vec![0u16; word_len];
        let ok = unsafe {
            WinHttpQueryHeaders(
                h_req,
                info_level,
                PCWSTR::null(),
                Some(buf.as_mut_ptr().cast()),
                &mut buf_bytes,
                std::ptr::null_mut(),
            )
            .is_ok()
        };
        if !ok {
            return None;
        }
        let used_words = (buf_bytes as usize) / 2;
        let slice = &buf[..used_words.min(buf.len())];
        let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        let s = String::from_utf16_lossy(&slice[..end]).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }

    pub fn get_bytes(
        host: &str,
        port: u16,
        path: &str,
        headers: &str,
        max_bytes: usize,
        timeout_ms: i32,
    ) -> AppResult<(u16, Vec<u8>)> {
        let h_session = open_session(6_000, 6_000, timeout_ms)?;
        let host_w = to_wide(host);
        let h_conn_raw = unsafe { WinHttpConnect(h_session.0, PCWSTR(host_w.as_ptr()), port, 0) };
        if h_conn_raw.is_null() {
            return Err(AppError::System(
                "无法连接 GitHub 服务器，请检查网络或代理设置".into(),
            ));
        }
        let h_conn = HandleGuard(h_conn_raw);

        let verb_w = to_wide("GET");
        let path_w = to_wide(path);
        let h_req_raw = unsafe {
            WinHttpOpenRequest(
                h_conn.0,
                PCWSTR(verb_w.as_ptr()),
                PCWSTR(path_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            )
        };
        if h_req_raw.is_null() {
            return Err(AppError::System("创建 HTTPS 请求失败".into()));
        }
        let h_req = HandleGuard(h_req_raw);

        // Disable automatic redirects on API/metadata fetches so captive portals or unexpected
        // 3xx responses cannot silently redirect requests off `api.github.com`.
        let disable_flag = WINHTTP_DISABLE_REDIRECTS.to_ne_bytes();
        unsafe {
            let _ = WinHttpSetOption(
                Some(h_req.0),
                WINHTTP_OPTION_DISABLE_FEATURE,
                Some(&disable_flag),
            );
        }

        if !headers.is_empty() {
            let headers_w: Vec<u16> = headers.encode_utf16().collect();
            unsafe {
                let _ = WinHttpAddRequestHeaders(h_req.0, &headers_w, WINHTTP_ADDREQ_FLAG_ADD);
            }
        }

        unsafe {
            WinHttpSendRequest(h_req.0, None, None, 0, 0, 0).map_err(|e| {
                AppError::System(format!(
                    "无法连接 GitHub（请检查网络或系统代理，code={}）",
                    e.code().0 as u32 & 0xFFFF
                ))
            })?;
            WinHttpReceiveResponse(h_req.0, std::ptr::null_mut()).map_err(|e| {
                AppError::System(format!(
                    "等待 GitHub 响应超时或失败（请检查网络或系统代理，code={}）",
                    e.code().0 as u32 & 0xFFFF
                ))
            })?;
        }

        let mut status_code: u32 = 0;
        let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
        unsafe {
            WinHttpQueryHeaders(
                h_req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&mut status_code as *mut u32).cast()),
                &mut status_len,
                std::ptr::null_mut(),
            )
            .map_err(|e| AppError::System(format!("读取 HTTP 状态码失败: {e}")))?;
        }

        let mut body = Vec::new();
        loop {
            let mut avail: u32 = 0;
            unsafe {
                WinHttpQueryDataAvailable(h_req.0, &mut avail)
                    .map_err(|e| AppError::System(format!("读取 GitHub 响应失败: {e}")))?;
            }
            if avail == 0 {
                break;
            }
            let remaining = max_bytes.saturating_sub(body.len());
            if remaining == 0 {
                return Err(AppError::System(format!(
                    "响应体积超出安全上限 ({} KB)",
                    max_bytes / 1024
                )));
            }
            let to_read = (avail as usize).min(remaining).min(16 * 1024);
            let mut chunk = vec![0u8; to_read];
            let mut read_bytes: u32 = 0;
            unsafe {
                WinHttpReadData(
                    h_req.0,
                    chunk.as_mut_ptr().cast(),
                    to_read as u32,
                    &mut read_bytes,
                )
                .map_err(|e| AppError::System(format!("接收 GitHub 响应数据失败: {e}")))?;
            }
            if read_bytes == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read_bytes as usize]);
        }

        Ok((status_code as u16, body))
    }

    /// Streams an HTTPS GET download across validated GitHub release redirect hops.
    pub fn stream_download_checked<F>(
        initial_url: &str,
        max_bytes: u64,
        on_start: impl FnOnce(Option<u64>),
        mut on_chunk: F,
    ) -> AppResult<u64>
    where
        F: FnMut(&[u8]) -> AppResult<()>,
    {
        let h_session = open_session(10_000, 10_000, 30_000)?;
        let mut current_url = initial_url.trim().to_string();

        for _hop in 0..=MAX_REDIRECT_HOPS {
            if !is_allowed_download_redirect_url(&current_url) {
                return Err(AppError::InvalidInput(
                    "已拦截非官方白名单域名的下载重定向".into(),
                ));
            }
            let (host, port, path) = parse_https_url(&current_url)
                .ok_or_else(|| AppError::InvalidInput("非法的 HTTPS 下载链接".into()))?;

            let host_w = to_wide(&host);
            let h_conn_raw =
                unsafe { WinHttpConnect(h_session.0, PCWSTR(host_w.as_ptr()), port, 0) };
            if h_conn_raw.is_null() {
                return Err(AppError::System(
                    "无法连接下载服务器，请检查网络或代理设置".into(),
                ));
            }
            let h_conn = HandleGuard(h_conn_raw);

            let verb_w = to_wide("GET");
            let path_w = to_wide(&path);
            let h_req_raw = unsafe {
                WinHttpOpenRequest(
                    h_conn.0,
                    PCWSTR(verb_w.as_ptr()),
                    PCWSTR(path_w.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    std::ptr::null(),
                    WINHTTP_FLAG_SECURE,
                )
            };
            if h_req_raw.is_null() {
                return Err(AppError::System("创建 HTTPS 下载请求失败".into()));
            }
            let h_req = HandleGuard(h_req_raw);

            // Disable automatic redirects so we can validate every redirect host against our allowlist.
            let disable_flag = WINHTTP_DISABLE_REDIRECTS.to_ne_bytes();
            unsafe {
                let _ = WinHttpSetOption(
                    Some(h_req.0),
                    WINHTTP_OPTION_DISABLE_FEATURE,
                    Some(&disable_flag),
                );
            }

            let headers_w: Vec<u16> = "Accept: */*\r\n".encode_utf16().collect();
            unsafe {
                let _ = WinHttpAddRequestHeaders(h_req.0, &headers_w, WINHTTP_ADDREQ_FLAG_ADD);
                WinHttpSendRequest(h_req.0, None, None, 0, 0, 0).map_err(|e| {
                    AppError::System(format!(
                        "下载连接失败（请检查网络或代理，code={}）",
                        e.code().0 as u32 & 0xFFFF
                    ))
                })?;
                WinHttpReceiveResponse(h_req.0, std::ptr::null_mut()).map_err(|e| {
                    AppError::System(format!(
                        "等待下载服务器响应超时或失败（code={}）",
                        e.code().0 as u32 & 0xFFFF
                    ))
                })?;
            }

            let mut status_code: u32 = 0;
            let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
            unsafe {
                WinHttpQueryHeaders(
                    h_req.0,
                    WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                    PCWSTR::null(),
                    Some((&mut status_code as *mut u32).cast()),
                    &mut status_len,
                    std::ptr::null_mut(),
                )
                .map_err(|e| AppError::System(format!("读取下载状态码失败: {e}")))?;
            }

            if matches!(status_code, 301 | 302 | 303 | 307 | 308) {
                let loc = query_header_string(h_req.0, WINHTTP_QUERY_LOCATION)
                    .ok_or_else(|| AppError::System("下载重定向缺少 Location 头".into()))?;
                current_url = if loc.starts_with('/') {
                    format!("https://{host}{loc}")
                } else {
                    loc
                };
                continue;
            }

            if status_code != 200 {
                return Err(AppError::System(format!(
                    "下载服务器返回异常状态码 HTTP {status_code}"
                )));
            }

            let content_len = query_header_string(h_req.0, WINHTTP_QUERY_CONTENT_LENGTH)
                .and_then(|s| s.parse::<u64>().ok());
            if let Some(len) = content_len {
                if len > max_bytes {
                    return Err(AppError::System(format!(
                        "更新包体积 ({:.1} MB) 超出安全上限 ({:.0} MB)",
                        len as f64 / (1024.0 * 1024.0),
                        max_bytes as f64 / (1024.0 * 1024.0)
                    )));
                }
            }
            on_start(content_len);

            let mut total: u64 = 0;
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let mut avail: u32 = 0;
                unsafe {
                    WinHttpQueryDataAvailable(h_req.0, &mut avail)
                        .map_err(|e| AppError::System(format!("读取下载数据流失败: {e}")))?;
                }
                if avail == 0 {
                    break;
                }
                let to_read = (avail as usize).min(buf.len());
                let mut read_bytes: u32 = 0;
                unsafe {
                    WinHttpReadData(
                        h_req.0,
                        buf.as_mut_ptr().cast(),
                        to_read as u32,
                        &mut read_bytes,
                    )
                    .map_err(|e| AppError::System(format!("接收下载数据中断: {e}")))?;
                }
                if read_bytes == 0 {
                    break;
                }
                total = total.saturating_add(read_bytes as u64);
                if total > max_bytes {
                    return Err(AppError::System("下载体积超出安全上限，已中止".into()));
                }
                on_chunk(&buf[..read_bytes as usize])?;
            }

            return Ok(total);
        }

        Err(AppError::System("下载重定向次数过多，已中止".into()))
    }
}

// ---------------------------------------------------------------------------
// Public Update Operations (Opt-in Manual Only)
// ---------------------------------------------------------------------------

/// Checks `https://api.github.com/repos/Hukerr/windeck/releases/latest` for a newer release.
pub fn check_latest_release() -> AppResult<UpdateCheckResult> {
    #[cfg(windows)]
    {
        let headers =
            "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n";
        let (status, body) = winhttp_io::get_bytes(
            GITHUB_API_HOST,
            443,
            GITHUB_API_PATH,
            headers,
            MAX_API_RESPONSE_BYTES,
            8_000,
        )?;
        match status {
            200 => {
                let checked_at = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
                let mode = detect_install_mode();
                parse_github_release_json(&body, current_app_version(), &checked_at, mode)
            }
            404 => Err(AppError::NotFound(
                "GitHub 仓库暂未发布正式发行版，可点击下方按钮查看仓库页面".into(),
            )),
            403 | 429 => Err(AppError::System(
                "GitHub API 匿名请求频率受限，请稍后再试或直接打开浏览器查看发行版页面".into(),
            )),
            other => Err(AppError::System(format!(
                "GitHub 返回异常状态码 HTTP {other}，请稍后再试"
            ))),
        }
    }
    #[cfg(not(windows))]
    {
        Err(AppError::System("仅支持 Windows".into()))
    }
}

fn cleanup_stale_update_files(updates_dir: &Path) {
    let Ok(rd) = fs::read_dir(updates_dir) else {
        return;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        if !p.is_file() {
            continue;
        }
        let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
        if name.ends_with(".part")
            || name.ends_with(".ps1")
            || name.ends_with(".bak")
            || name.ends_with(".new.tmp")
        {
            let _ = fs::remove_file(p);
        }
    }
}

fn cleanup_other_update_exes(updates_dir: &Path, keep_file_name: &str) {
    let Ok(rd) = fs::read_dir(updates_dir) else {
        return;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        if !p.is_file() {
            continue;
        }
        let name = ent.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some((version, _)) = name.strip_prefix("WinDeck-").and_then(|n| n.split_once("-x64-")) else {
            continue;
        };
        if !name.eq_ignore_ascii_case(keep_file_name)
            && check_package(&format!("v{version}"), name, "0.0.0").is_ok()
        {
            let _ = fs::remove_file(p);
        }
    }
}

/// Pure deterministic computation of update badges, staged readiness, and gentle banner visibility.
pub fn build_update_overview(
    state: &UpdateReminderState,
    download: &UpdateDownloadStatus,
    current_version: &str,
    install_mode: &str,
    now_ts: i64,
    checking: bool,
) -> UpdateOverviewStatus {
    let cached = state.cached_result.as_ref().filter(|r| {
        !held_version(&r.latest_tag) && !held_version(&r.latest_version)
    });
    let latest = cached.cloned().map(|mut r| {
        let cmp = compare_versions(current_version, &r.latest_version);
        r.current_version = current_version.to_string();
        // Portable and installed copies share the update cache.
        r.install_mode = install_mode.to_string();
        r.recommended_asset_name = pick_recommended_asset(&r.assets, install_mode);
        r.has_update = cmp > 0;
        r.is_ahead = cmp < 0;
        r
    });

    let latest_newer = latest.as_ref().is_some_and(|r| r.has_update);
    let latest_tag = latest.as_ref().map(|r| r.latest_tag.as_str());
    let is_skipped = latest_tag.is_some() && state.skipped_tag.as_deref() == latest_tag;
    let has_available_update = latest_newer && !is_skipped;

    // Already downloaded and verified does not imply the process can install.
    let is_staged_ready = has_available_update
        && download.is_verified_package()
        && download.tag.as_deref() == latest_tag;

    let is_snoozed = latest_tag.is_some()
        && state.snoozed_tag.as_deref() == latest_tag
        && state.snoozed_until_ts > now_ts;
    let is_seen = latest_tag.is_some() && state.banner_seen_tag.as_deref() == latest_tag;
    let should_show_banner = has_available_update && !is_snoozed && !is_seen;

    let effective_snooze = if is_snoozed { state.snoozed_until_ts } else { 0 };

    UpdateOverviewStatus {
        current_version: current_version.to_string(),
        install_mode: install_mode.to_string(),
        latest,
        download: download.clone(),
        last_check_ts: state.last_check_ts,
        snoozed_until_ts: effective_snooze,
        skipped_tag: state.skipped_tag.clone(),
        has_available_update,
        is_staged_ready,
        should_show_banner,
        checking,
    }
}

fn is_path_inside_updates_dir(saved: &Path, data_dir: Option<&Path>) -> bool {
    if !saved.is_file() {
        return false;
    }
    // Fail closed when `data_dir` is unknown instead of trusting arbitrary paths.
    let Some(dir) = data_dir else {
        return false;
    };
    let Ok(canon_updates) = fs::canonicalize(dir.join("updates")) else {
        return false;
    };
    let Ok(canon_saved) = fs::canonicalize(saved) else {
        return false;
    };
    saved.file_name().is_some_and(|name| {
        saved == dir.join("updates").join(name) && canon_saved == canon_updates.join(name)
    })
}

fn hydrate_and_build_overview(
    store: &Store,
    data_dir: Option<&Path>,
    current_version: &str,
    install_mode: &str,
    now_ts: i64,
    checking: bool,
) -> UpdateOverviewStatus {
    let mut state = load_reminder_state(store);
    let mut dirty = false;

    if let Some(ref mut cached) = state.cached_result {
        let cmp = compare_versions(current_version, &cached.latest_version);
        let want_has = cmp > 0;
        let want_ahead = cmp < 0;
        if cached.current_version != current_version
            || cached.has_update != want_has
            || cached.is_ahead != want_ahead
        {
            cached.current_version = current_version.to_string();
            cached.has_update = want_has;
            cached.is_ahead = want_ahead;
            dirty = true;
        }
    }

    if let Some(staged) = state.staged_update.clone() {
        let newer = compare_versions(current_version, &staged.version) > 0;
        let held = held_version(&staged.tag)
            || held_version(&staged.version)
            || staged.sha256_expected.as_deref().is_some_and(held_digest)
            || staged.sha256_actual.as_deref().is_some_and(held_digest);
        let verified_ok = !held
            && staged.sha256_verified
            && staged
                .sha256_actual
                .as_deref()
                .zip(staged.sha256_expected.as_deref())
                .is_some_and(|(actual, expected)| actual.eq_ignore_ascii_case(expected))
            && matches!(
                (staged.asset_kind.as_str(), staged.apply_mode.as_str()),
                ("installer", "nsis") | ("portable", "portable")
            )
            && strip_tag_v(&staged.tag) == staged.version
            && check_package(&staged.tag, &staged.asset_name, "0.0.0").is_ok()
            && staged.asset_kind == classify_asset_kind(&staged.asset_name)
            && staged
                .sha256_expected
                .as_deref()
                .is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()));
        let saved_path = PathBuf::from(&staged.saved_path);
        let path_ok = verified_ok
            && saved_path.file_name().and_then(|s| s.to_str()) == Some(staged.asset_name.as_str())
            && is_path_inside_updates_dir(&saved_path, data_dir);
        let file_ok = newer && verified_ok && path_ok;
        // Only restore matching packages from the shared cache. Leave another
        // copy's verified package alone, even when it has the same release tag.
        if file_ok && staged.apply_mode == install_mode {
            let mut dl = dl_state().lock();
            let active = matches!(
                dl.phase.as_str(),
                "fetching_checksum" | "downloading" | "verifying"
            );
            if !active && (dl.phase == "idle" || dl.tag.as_deref() != Some(staged.tag.as_str())) {
                let access = current_access();
                *dl = UpdateDownloadStatus {
                    phase: "ready".into(),
                    tag: Some(staged.tag.clone()),
                    asset_name: Some(staged.asset_name.clone()),
                    asset_kind: Some(staged.asset_kind.clone()),
                    downloaded_bytes: staged.total_bytes,
                    total_bytes: staged.total_bytes,
                    speed_bytes_per_sec: 0,
                    sha256_verified: true,
                    sha256_actual: staged.sha256_actual.clone(),
                    sha256_expected: staged.sha256_expected.clone(),
                    saved_path: Some(staged.saved_path.clone()),
                    error: None,
                    access,
                    can_apply: access == UpdateAccess::Direct,
                    apply_mode: Some(staged.apply_mode.clone()),
                };
            }
        } else if !file_ok && (!newer || !verified_ok || data_dir.is_some()) {
            // Already upgraded to >= staged version, unverified legacy metadata, or cached file
            // was deleted; clean up cleanly.
            if !newer && path_ok {
                let _ = fs::remove_file(&saved_path);
            }
            state.staged_update = None;
            dirty = true;
            let mut dl = dl_state().lock();
            if dl.phase == "ready" && dl.tag.as_deref() == Some(staged.tag.as_str()) {
                *dl = idle_download_status();
            }
        }
    }

    if dirty {
        let _ = save_reminder_state(store, &state);
    }

    let dl_snapshot = dl_state().lock().clone();
    build_update_overview(
        &state,
        &dl_snapshot,
        current_version,
        install_mode,
        now_ts,
        checking,
    )
}

pub fn get_update_overview(store: &Store, data_dir: Option<&Path>) -> UpdateOverviewStatus {
    hydrate_and_build_overview(
        store,
        data_dir,
        current_app_version(),
        detect_install_mode(),
        Utc::now().timestamp(),
        CHECK_IN_FLIGHT.load(Ordering::Relaxed),
    )
}

pub fn check_latest_release_and_record(
    store: &Store,
    data_dir: &Path,
) -> AppResult<UpdateCheckResult> {
    let res = check_latest_release()?;
    let now_ts = Utc::now().timestamp();
    let mut state = load_reminder_state(store);
    state.last_check_ts = now_ts;
    state.cached_result = Some(res.clone());
    let _ = save_reminder_state(store, &state);
    LAST_AUTO_FAIL_TS.store(0, Ordering::Relaxed);

    let overview = hydrate_and_build_overview(
        store,
        Some(data_dir),
        current_app_version(),
        detect_install_mode(),
        now_ts,
        false,
    );
    emit_update_state(&overview);
    Ok(res)
}

pub fn dismiss_update_banner(
    store: &Store,
    data_dir: &Path,
    tag: &str,
) -> AppResult<UpdateOverviewStatus> {
    let clean_tag = validate_tag(tag)?;
    let mut state = load_reminder_state(store);
    state.banner_seen_tag = Some(clean_tag);
    save_reminder_state(store, &state)?;
    let overview = get_update_overview(store, Some(data_dir));
    emit_update_state(&overview);
    Ok(overview)
}

pub fn snooze_update_reminder(
    store: &Store,
    data_dir: &Path,
    tag: &str,
    days: u32,
) -> AppResult<UpdateOverviewStatus> {
    let clean_tag = validate_tag(tag)?;
    let clamped_days = days.clamp(1, 30) as i64;
    let now_ts = Utc::now().timestamp();
    let mut state = load_reminder_state(store);
    state.snoozed_tag = Some(clean_tag.clone());
    state.snoozed_until_ts = now_ts.saturating_add(clamped_days * 86_400);
    // Clear permanent dismiss for this tag so the gentle banner can return after snooze expires.
    if state.banner_seen_tag.as_deref() == Some(clean_tag.as_str()) {
        state.banner_seen_tag = None;
    }
    save_reminder_state(store, &state)?;
    let overview = get_update_overview(store, Some(data_dir));
    emit_update_state(&overview);
    Ok(overview)
}

pub fn clear_update_snooze(store: &Store, data_dir: &Path) -> AppResult<UpdateOverviewStatus> {
    let mut state = load_reminder_state(store);
    state.snoozed_until_ts = 0;
    state.snoozed_tag = None;
    save_reminder_state(store, &state)?;
    let overview = get_update_overview(store, Some(data_dir));
    emit_update_state(&overview);
    Ok(overview)
}

pub fn skip_update_version(
    store: &Store,
    data_dir: &Path,
    tag: Option<&str>,
) -> AppResult<UpdateOverviewStatus> {
    let mut state = load_reminder_state(store);
    match tag.map(str::trim).filter(|s| !s.is_empty()) {
        Some(t) => {
            let clean = validate_tag(t)?;
            state.skipped_tag = Some(clean);
        }
        None => {
            state.skipped_tag = None;
            state.snoozed_tag = None;
            state.snoozed_until_ts = 0;
        }
    }
    save_reminder_state(store, &state)?;
    let overview = get_update_overview(store, Some(data_dir));
    emit_update_state(&overview);
    Ok(overview)
}

/// Cooldown-gated quiet update check and optional verified background pre-download.
/// Respects `auto_check_updates`, `update_check_interval_hours`, `background_download_opt_in`,
/// and single-flight + failure backoff so it never spams GitHub or interrupts the user.
pub fn maybe_auto_check_and_predownload(
    store: &Arc<Store>,
    data_dir: &Path,
) -> UpdateOverviewStatus {
    let now_ts = Utc::now().timestamp();
    if CHECK_IN_FLIGHT
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return get_update_overview(store, Some(data_dir));
    }
    let guard = InFlightGuard(&CHECK_IN_FLIGHT);

    let settings = store.get_settings().unwrap_or_default();
    let initial = hydrate_and_build_overview(
        store,
        Some(data_dir),
        current_app_version(),
        detect_install_mode(),
        now_ts,
        true,
    );

    if !settings.auto_check_updates {
        drop(guard);
        let out = get_update_overview(store, Some(data_dir));
        emit_update_state(&out);
        return out;
    }

    let interval_secs = i64::from(settings.update_check_interval_hours.clamp(24, 168)) * 3600;
    let cooldown_elapsed =
        initial.last_check_ts <= 0 || now_ts.saturating_sub(initial.last_check_ts) >= interval_secs;
    let last_fail = LAST_AUTO_FAIL_TS.load(Ordering::Relaxed);
    let fail_backoff_ok = last_fail == 0 || now_ts.saturating_sub(last_fail) >= AUTO_FAIL_BACKOFF_SECS;

    if cooldown_elapsed && fail_backoff_ok {
        match check_latest_release() {
            Ok(res) => {
                let checked_ts = Utc::now().timestamp();
                let mut st = load_reminder_state(store);
                st.last_check_ts = checked_ts;
                st.cached_result = Some(res);
                let _ = save_reminder_state(store, &st);
                LAST_AUTO_FAIL_TS.store(0, Ordering::Relaxed);
            }
            Err(_) => {
                LAST_AUTO_FAIL_TS.store(Utc::now().timestamp(), Ordering::Relaxed);
            }
        }
    }

    let post_check = hydrate_and_build_overview(
        store,
        Some(data_dir),
        current_app_version(),
        detect_install_mode(),
        Utc::now().timestamp(),
        false,
    );

    // Silent verified background pre-download (only when SHA256SUMS.txt is present).
    // The user may have turned off downloads during the network check.
    if settings.background_download_opt_in
        && store.get_settings().is_ok_and(|s| s.auto_check_updates && s.background_download_opt_in)
        && post_check.has_available_update
        && !post_check.is_staged_ready
        && !matches!(
            post_check.download.phase.as_str(),
            "fetching_checksum" | "downloading" | "verifying"
        )
    {
        if let Some(ref latest) = post_check.latest {
            let already_tried = auto_predl_tried()
                .lock()
                .as_deref()
                == Some(latest.latest_tag.as_str());
            if !already_tried {
                let rec = latest
                    .recommended_asset_name
                    .as_deref()
                    .and_then(|n| latest.assets.iter().find(|a| a.name == n))
                    .or_else(|| {
                        latest
                            .assets
                            .iter()
                            .find(|a| a.kind == "portable" || a.kind == "installer")
                    });
                let checksum = latest.assets.iter().find(|a| a.kind == "checksum");
                if let (Some(asset), Some(sum_asset)) = (rec, checksum) {
                    *auto_predl_tried().lock() = Some(latest.latest_tag.clone());
                    let _ = start_update_download(
                        data_dir.to_path_buf(),
                        Some(store.clone()),
                        latest.latest_tag.clone(),
                        asset.name.clone(),
                        asset.download_url.clone(),
                        Some(sum_asset.download_url.clone()),
                        Some(asset.size_bytes),
                    );
                }
            }
        }
    }

    drop(guard);
    let final_overview = get_update_overview(store, Some(data_dir));
    emit_update_state(&final_overview);
    final_overview
}

/// Starts a background in-app download of an allowlisted GitHub Release `.exe` asset,
/// verifying its SHA-256 against the same release's mandatory SHA256SUMS.txt.
pub fn start_update_download(
    data_dir: PathBuf,
    store: Option<Arc<Store>>,
    tag: String,
    asset_name: String,
    download_url: String,
    checksum_url: Option<String>,
    expected_size: Option<u64>,
) -> AppResult<UpdateDownloadStatus> {
    let clean_name = validate_release_asset_name(&asset_name)?;
    let clean_tag = validate_tag(&tag)?;
    check_package(&clean_tag, &clean_name, current_app_version())?;
    let (clean_url, clean_sum_url) = check_download_urls(
        &clean_tag,
        &clean_name,
        &download_url,
        checksum_url.as_deref(),
    )?;

    let asset_kind = classify_asset_kind(&clean_name).to_string();
    let apply_mode = if asset_kind == "installer" {
        "nsis".to_string()
    } else {
        "portable".to_string()
    };

    let initial = UpdateDownloadStatus {
        phase: "fetching_checksum".into(),
        tag: Some(clean_tag.clone()),
        asset_name: Some(clean_name.clone()),
        asset_kind: Some(asset_kind.clone()),
        downloaded_bytes: 0,
        total_bytes: expected_size.unwrap_or(0),
        speed_bytes_per_sec: 0,
        sha256_verified: false,
        sha256_actual: None,
        sha256_expected: None,
        saved_path: None,
        error: None,
        access: current_access(),
        can_apply: false,
        apply_mode: Some(apply_mode.clone()),
    };
    let my_gen = {
        let mut st = dl_state().lock();
        if APPLY_IN_FLIGHT.load(Ordering::SeqCst) {
            return Err(AppError::InvalidInput("正在应用更新，请稍候".into()));
        }
        if matches!(
            st.phase.as_str(),
            "fetching_checksum" | "downloading" | "verifying"
        ) {
            if st.tag.as_deref() == Some(clean_tag.as_str())
                && st.asset_name.as_deref() == Some(clean_name.as_str())
            {
                return Ok(st.clone());
            }
            return Err(AppError::InvalidInput(
                "已有更新包正在下载中，请等待完成或先取消".into(),
            ));
        }
        DOWNLOAD_CANCEL.store(false, Ordering::SeqCst);
        *st = initial.clone();
        DOWNLOAD_GEN.fetch_add(1, Ordering::SeqCst) + 1
    };

    if let Some(ref s) = store {
        let ov = get_update_overview(s, Some(&data_dir));
        emit_update_state(&ov);
    }

    #[cfg(windows)]
    std::thread::spawn(move || {
        run_download_worker(
            my_gen,
            data_dir,
            store,
            clean_tag,
            clean_name,
            asset_kind,
            apply_mode,
            clean_url,
            clean_sum_url,
            expected_size.unwrap_or(0),
        );
    });
    #[cfg(not(windows))]
    {
        let _ = (my_gen, data_dir, store, clean_url, clean_sum_url);
        let mut st = dl_state().lock();
        st.phase = "failed".into();
        st.error = Some("仅支持 Windows".into());
    }

    Ok(initial)
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn run_download_worker(
    my_gen: u64,
    data_dir: PathBuf,
    store: Option<Arc<Store>>,
    tag: String,
    file_name: String,
    asset_kind: String,
    apply_mode: String,
    download_url: String,
    checksum_url: String,
    expected_size: u64,
) {
    use std::io::{BufWriter, Write};
    use std::time::Instant;

    let is_cancelled = || {
        DOWNLOAD_CANCEL.load(Ordering::Relaxed) || DOWNLOAD_GEN.load(Ordering::Relaxed) != my_gen
    };

    let notify_store = |s_opt: &Option<Arc<Store>>| {
        if let Some(ref s) = s_opt {
            let ov = get_update_overview(s, Some(&data_dir));
            emit_update_state(&ov);
        }
    };

    let set_failed = |msg: String| {
        if DOWNLOAD_GEN.load(Ordering::Relaxed) != my_gen {
            return;
        }
        {
            let mut st = dl_state().lock();
            if st.phase == "cancelled" {
                return;
            }
            st.phase = "failed".into();
            st.speed_bytes_per_sec = 0;
            st.can_apply = false;
            st.error = Some(msg);
        }
        notify_store(&store);
    };

    let updates_dir = data_dir.join("updates");
    if let Err(e) = fs::create_dir_all(&updates_dir) {
        set_failed(format!("无法创建更新缓存目录: {e}"));
        return;
    }
    cleanup_stale_update_files(&updates_dir);

    // 1. Fetch & parse mandatory SHA256SUMS.txt from the official release.
    let mut sum_bytes = Vec::new();
    let sum_res = winhttp_io::stream_download_checked(
        &checksum_url,
        MAX_CHECKSUM_BYTES as u64,
        |_| {},
        |chunk| {
            if is_cancelled() {
                return Err(AppError::System("CANCELLED".into()));
            }
            sum_bytes.extend_from_slice(chunk);
            Ok(())
        },
    );
    if is_cancelled() {
        return;
    }
    let expected_sha = match sum_res {
        Ok(_) => {
            let text = String::from_utf8_lossy(&sum_bytes);
            match parse_sha256sums_for_file(&text, &file_name) {
                Some(h) if held_digest(&h) => {
                    set_failed(HELD_RELEASE.into());
                    return;
                }
                Some(h) => {
                    let mut st = dl_state().lock();
                    if DOWNLOAD_GEN.load(Ordering::Relaxed) == my_gen {
                        st.sha256_expected = Some(h.clone());
                    }
                    h
                }
                None => {
                    set_failed(format!(
                        "SHA256SUMS.txt 中未找到 {file_name} 的校验值，已中止下载"
                    ));
                    return;
                }
            }
        }
        Err(e) => {
            set_failed(format!("获取 SHA256SUMS.txt 校验文件失败：{e}"));
            return;
        }
    };

    if is_cancelled() {
        return;
    }

    {
        let mut st = dl_state().lock();
        if DOWNLOAD_GEN.load(Ordering::Relaxed) == my_gen {
            st.phase = "downloading".into();
        }
    }

    let part_path = updates_dir.join(format!("{file_name}.{my_gen}.part"));
    let final_path = updates_dir.join(&file_name);

    let file = match fs::File::create(&part_path) {
        Ok(f) => f,
        Err(e) => {
            set_failed(format!("创建临时更新文件失败: {e}"));
            return;
        }
    };
    let mut writer = BufWriter::with_capacity(64 * 1024, file);
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let started = Instant::now();
    let mut last_tick = started;
    let mut last_bytes: u64 = 0;

    let dl_res = winhttp_io::stream_download_checked(
        &download_url,
        MAX_ASSET_DOWNLOAD_BYTES,
        |content_len| {
            let total = content_len.unwrap_or(expected_size);
            if total > 0 && DOWNLOAD_GEN.load(Ordering::Relaxed) == my_gen {
                dl_state().lock().total_bytes = total;
            }
        },
        |chunk| {
            if is_cancelled() {
                return Err(AppError::System("CANCELLED".into()));
            }
            writer
                .write_all(chunk)
                .map_err(|e| AppError::System(format!("写入临时更新文件失败: {e}")))?;
            hasher.update(chunk);
            downloaded = downloaded.saturating_add(chunk.len() as u64);

            let now = Instant::now();
            let elapsed = now.duration_since(last_tick);
            if elapsed.as_millis() >= 150 {
                let delta = downloaded.saturating_sub(last_bytes);
                let secs = elapsed.as_secs_f64().max(0.05);
                let speed = (delta as f64 / secs) as u64;
                last_tick = now;
                last_bytes = downloaded;
                if DOWNLOAD_GEN.load(Ordering::Relaxed) == my_gen {
                    let mut st = dl_state().lock();
                    st.downloaded_bytes = downloaded;
                    st.speed_bytes_per_sec = speed;
                }
            }
            Ok(())
        },
    );

    if let Err(e) = dl_res {
        drop(writer);
        let _ = fs::remove_file(&part_path);
        if !is_cancelled() {
            set_failed(e.to_string());
        }
        return;
    }

    if let Err(e) = writer.flush().and_then(|_| writer.get_ref().sync_all()) {
        drop(writer);
        let _ = fs::remove_file(&part_path);
        set_failed(format!("落盘保存更新文件失败: {e}"));
        return;
    }
    drop(writer);

    if is_cancelled() {
        let _ = fs::remove_file(&part_path);
        return;
    }

    {
        let mut st = dl_state().lock();
        if DOWNLOAD_GEN.load(Ordering::Relaxed) == my_gen {
            st.phase = "verifying".into();
            st.downloaded_bytes = downloaded;
            if st.total_bytes == 0 {
                st.total_bytes = downloaded;
            }
            st.speed_bytes_per_sec = 0;
        }
    }

    // 2. Verify full Windows PE32+/PE32 header (MZ -> e_lfanew -> PE\0\0 -> Machine/Magic).
    let allow_x86_nsis = asset_kind == "installer";
    if let Err(e) = validate_pe_file(&part_path, allow_x86_nsis) {
        let _ = fs::remove_file(&part_path);
        set_failed(format!("{e}，已自动删除"));
        return;
    }

    // 3. Verify mandatory SHA-256 digest against official SHA256SUMS.txt.
    let actual_sha = hasher.finalize_hex();
    if !hashes_equal_ct(&expected_sha, &actual_sha) {
        let _ = fs::remove_file(&part_path);
        set_failed(format!(
            "SHA-256 校验失败，已自动删除异常文件（期望 {}…，实际 {}…）",
            &expected_sha[..12],
            &actual_sha[..12]
        ));
        return;
    }
    let verified = true;

    // 4. Replace target cached executable cleanly.
    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    if let Err(e) = fs::rename(&part_path, &final_path) {
        let _ = fs::remove_file(&part_path);
        set_failed(format!("保存更新包失败: {e}"));
        return;
    }

    if DOWNLOAD_GEN.load(Ordering::Relaxed) != my_gen {
        return;
    }
    cleanup_other_update_exes(&updates_dir, &file_name);

    let saved_path_str = final_path.to_string_lossy().into_owned();
    // A standard-user restart can only resume a package that this exact
    // installation will hydrate from the shared cache. Save before advertising it.
    let mut resumable = false;
    if let Some(ref s) = store {
        let ver = strip_tag_v(&tag).to_string();
        if compare_versions(current_app_version(), &ver) > 0 {
            let mut rem = load_reminder_state(s);
            rem.staged_update = Some(StagedUpdateMeta {
                tag: tag.clone(),
                version: ver,
                asset_name: file_name.clone(),
                asset_kind: asset_kind.clone(),
                apply_mode: apply_mode.clone(),
                saved_path: saved_path_str.clone(),
                total_bytes: downloaded,
                sha256_verified: verified,
                sha256_actual: Some(actual_sha.clone()),
                sha256_expected: Some(expected_sha),
                staged_at_ts: Utc::now().timestamp(),
            });
            resumable = save_reminder_state(s, &rem).is_ok() && apply_mode == detect_install_mode();
        }
    }
    {
        let mut st = dl_state().lock();
        if DOWNLOAD_GEN.load(Ordering::Relaxed) != my_gen {
            return;
        }
        st.phase = "ready".into();
        st.downloaded_bytes = downloaded;
        st.total_bytes = downloaded;
        st.speed_bytes_per_sec = 0;
        st.sha256_verified = verified;
        st.sha256_actual = Some(actual_sha);
        st.saved_path = Some(saved_path_str);
        st.error = None;
        let access = match current_access() {
            UpdateAccess::SwitchToStandard if !resumable => UpdateAccess::Manual,
            access => access,
        };
        st.set_access(access);
    }
    notify_store(&store);
}

// ---------------------------------------------------------------------------
// Detached Helper Script for Safe Portable Self-Replace / NSIS Handoff
// ---------------------------------------------------------------------------

fn ps_single_quote(raw: &str) -> AppResult<String> {
    crate::core::win_util::ps_quote(raw)
}

// Windows PowerShell installations without the optional Get-FileHash cmdlet
// still have .NET's SHA-256 provider. Keep hashing the exact stream we opened.
const PS_HASH_STREAM: &str = r#"function Get-WinDeckSha256([System.IO.Stream] $stream) {
  $sha = [System.Security.Cryptography.SHA256]::Create()
  try {
    return [System.BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '').ToLowerInvariant()
  } finally {
    $sha.Dispose()
  }
}"#;

fn build_portable_apply_script(
    pid: u32,
    staged_exe: &str,
    target_exe: &str,
    expected_sha256: &str,
    expected_len: u64,
) -> AppResult<String> {
    let clean_sha = expected_sha256.trim().to_ascii_lowercase();
    if clean_sha.len() != 64 || !clean_sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(AppError::InvalidInput("更新脚本缺少合法的 SHA-256 校验值".into()));
    }
    let q_src = ps_single_quote(staged_exe)?;
    let q_dst = ps_single_quote(target_exe)?;
    let q_sha = ps_single_quote(&clean_sha)?;
    Ok(format!(
        r#"$ErrorActionPreference = 'Stop'
{PS_HASH_STREAM}
$oldPid = {pid}
$src = {q_src}
$dst = {q_dst}
$tmp = "$dst.new.tmp"
$bak = "$dst.windeck-old.bak"
$expectedSha = {q_sha}
$expectedLen = {expected_len}
$workDir = Split-Path -Parent $dst

$oldExited = $false
for ($i = 0; $i -lt 150; $i++) {{
  $proc = Get-Process -Id $oldPid -ErrorAction SilentlyContinue
  if (-not $proc) {{ $oldExited = $true; break }}
  if ($proc.ProcessName -notmatch '^(?i)(windeck|pc-control)') {{ $oldExited = $true; break }}
  Start-Sleep -Milliseconds 200
}}
if (-not $oldExited) {{
  Remove-Item -LiteralPath $MyInvocation.MyCommand.Path -Force -ErrorAction SilentlyContinue
  exit 1
}}
Start-Sleep -Milliseconds 300

$replaced = $false
for ($try = 0; $try -lt 20; $try++) {{
  try {{
    if (Test-Path -LiteralPath $tmp) {{
      Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue
    }}
    [System.IO.File]::Copy($src, $tmp, $true)
    $tmpItem = Get-Item -LiteralPath $tmp
    if ($expectedLen -gt 0 -and $tmpItem.Length -ne $expectedLen) {{
      throw "Staged temp file length mismatch"
    }}
    $tmpStream = [System.IO.File]::OpenRead($tmp)
    try {{ $tmpHash = Get-WinDeckSha256 $tmpStream }} finally {{ $tmpStream.Dispose() }}
    if ($tmpHash -ne $expectedSha) {{
      throw "Staged temp file SHA-256 mismatch"
    }}

    if ((-not (Test-Path -LiteralPath $bak)) -and (Test-Path -LiteralPath $dst)) {{
      [System.IO.File]::Move($dst, $bak)
    }} elseif (Test-Path -LiteralPath $dst) {{
      Remove-Item -LiteralPath $dst -Force
    }}
    [System.IO.File]::Move($tmp, $dst)
    $replaced = $true
    break
  }} catch {{
    if (Test-Path -LiteralPath $tmp) {{
      Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue
    }}
    if (Test-Path -LiteralPath $bak) {{
      if (Test-Path -LiteralPath $dst) {{
        Remove-Item -LiteralPath $dst -Force -ErrorAction SilentlyContinue
      }}
      try {{ [System.IO.File]::Move($bak, $dst) }} catch {{}}
    }}
    Start-Sleep -Milliseconds 400
  }}
}}

if ($replaced) {{
  Start-Process -FilePath $dst -ArgumentList '--open','settings:updated' -WorkingDirectory $workDir
  Remove-Item -LiteralPath $bak -Force -ErrorAction SilentlyContinue
  Remove-Item -LiteralPath $src -Force -ErrorAction SilentlyContinue
}} elseif (Test-Path -LiteralPath $dst) {{
  Start-Process -FilePath $dst -WorkingDirectory $workDir
}}
Remove-Item -LiteralPath $MyInvocation.MyCommand.Path -Force -ErrorAction SilentlyContinue
"#
    ))
}

fn build_nsis_apply_script(
    pid: u32,
    setup_exe: &str,
    expected_sha256: &str,
    install_dir: Option<&Path>,
) -> AppResult<String> {
    let q_setup = ps_single_quote(setup_exe)?;
    let q_sha = ps_single_quote(expected_sha256)?;
    let launch = match install_dir {
        Some(dir) => {
            // NSIS requires /D= to be the last argument, unquoted even for paths
            // containing spaces. /UPDATE preserves shortcuts. Only the installer
            // restarts WinDeck (/R) and only on success.
            let path = dir
                .to_str()
                .ok_or_else(|| AppError::InvalidInput("安装路径无效".into()))?;
            let args = ps_single_quote(&format!(
                "/S /UPDATE /R /ARGS --open=settings:updated /D={path}"
            ))?;
            format!(
                r#"$installer = Start-Process -FilePath $setup -ArgumentList {args} -PassThru
  # Keep the process handle so Windows PowerShell can read the exit code.
  $null = $installer.Handle
  $installer.WaitForExit()
  if ($installer.ExitCode -ne 0) {{ throw "安装程序返回错误代码 $($installer.ExitCode)。" }}"#
            )
        }
        // A portable user explicitly choosing the setup asset still needs to
        // choose an installation directory in the localized wizard.
        None => "Start-Process -FilePath $setup".to_string(),
    };
    Ok(format!(
        r#"$ErrorActionPreference = 'Stop'
{PS_HASH_STREAM}
$setup = {q_setup}
try {{
  $old = Get-Process -Id {pid} -ErrorAction SilentlyContinue
  if ($old -and -not $old.WaitForExit(30000)) {{ throw "等待 WinDeck 退出超时，请先从托盘退出程序。" }}
  # Keep the verified file open read-only until the installer has opened it.
  $package = [System.IO.File]::OpenRead($setup)
  if ((Get-WinDeckSha256 $package) -ne {q_sha}) {{
    throw "安装包的 SHA-256 校验值不匹配。"
  }}
  {launch}
}} catch {{
  Add-Type -AssemblyName System.Windows.Forms
  [void][System.Windows.Forms.MessageBox]::Show(
    "更新未完成。请重新打开 WinDeck 下载更新，或从官方发布页手动下载安装包。`r`n$($_.Exception.Message)",
    'WinDeck 更新失败')
}} finally {{
  if ($package) {{ $package.Dispose() }}
  Remove-Item -LiteralPath $MyInvocation.MyCommand.Path -Force -ErrorAction SilentlyContinue
}}
"#
    ))
}

fn check_update_privileges(elevated: Option<bool>) -> AppResult<()> {
    match elevated {
        Some(false) => Ok(()),
        Some(true) => Err(AppError::System(
            "管理员模式下不能执行更新脚本，请在软件设置中选择更新方式".into(),
        )),
        None => Err(AppError::System(
            "无法确认 WinDeck 的运行权限，已停止更新".into(),
        )),
    }
}

fn check_update_policy(code: i32, policy: &str) -> AppResult<()> {
    if code == 0 && matches!(policy.trim(), "RemoteSigned" | "Unrestricted" | "Bypass") {
        return Ok(());
    }
    Err(AppError::InvalidInput(
        "系统脚本策略不允许应用内更新或无法确认策略，已停止。请保留安全策略并联系管理员。".into(),
    ))
}

#[cfg(windows)]
fn ensure_update_script_allowed() -> AppResult<()> {
    // Read the effective policy from the system module before quitting.
    let policy = crate::core::win_util::run_powershell_utf8(
        r#"Import-Module "$PSHOME\Modules\Microsoft.PowerShell.Security\Microsoft.PowerShell.Security.psd1" -ErrorAction Stop
Microsoft.PowerShell.Security\Get-ExecutionPolicy"#,
    )?;
    check_update_policy(policy.code, &policy.stdout)
}

#[cfg(windows)]
fn is_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".windeck-upd-probe-{}.tmp", std::process::id()));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(f) => {
            drop(f);
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

// Settings, the banner and the native tray share this gate. The old process
// exits after a successful handoff. Until then no second helper may be spawned.
fn apply_once(busy: &AtomicBool, launch: impl FnOnce() -> AppResult<String>) -> AppResult<String> {
    if busy.swap(true, Ordering::SeqCst) {
        return Err(AppError::InvalidInput("正在应用更新，请勿重复操作".into()));
    }
    let result = launch();
    if result.is_err() {
        busy.store(false, Ordering::SeqCst);
    }
    result
}

/// A validated local package can also be shown in Explorer. Both routes must
/// recheck the same file, including after restoring metadata from SQLite.
struct VerifiedUpdate {
    path: PathBuf,
    sha256: String,
    installer: bool,
    len: u64,
}

fn verify_staged(data_dir: &Path, snapshot: &UpdateDownloadStatus) -> AppResult<VerifiedUpdate> {
    if !snapshot.is_verified_package() {
        return Err(AppError::InvalidInput(
            "请先下载更新包并完成官方 SHA-256 校验".into(),
        ));
    }
    let expected = snapshot
        .sha256_expected
        .as_deref()
        .map(str::trim)
        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| AppError::System("更新包缺少官方 SHA256SUMS.txt 校验值".into()))?;
    if held_digest(expected) {
        return Err(AppError::InvalidInput(HELD_RELEASE.into()));
    }
    let name = snapshot.asset_name.as_deref().unwrap_or_default();
    check_package(
        snapshot.tag.as_deref().unwrap_or_default(),
        name,
        current_app_version(),
    )?;
    let saved = snapshot
        .saved_path
        .as_deref()
        .ok_or_else(|| AppError::NotFound("找不到更新文件路径".into()))?;
    let path = data_dir.join("updates").join(name);
    let root = fs::canonicalize(data_dir.join("updates"))
        .map_err(|e| AppError::NotFound(format!("更新目录不存在: {e}")))?;
    let canonical = fs::canonicalize(&path)
        .map_err(|e| AppError::NotFound(format!("更新文件不存在或已被移除: {e}")))?;
    let installer = classify_asset_kind(name) == "installer";
    if path != Path::new(saved)
        || canonical != root.join(name)
        || snapshot.asset_kind.as_deref() != Some(classify_asset_kind(name))
        || snapshot.apply_mode.as_deref() != Some(if installer { "nsis" } else { "portable" })
    {
        return Err(AppError::InvalidInput(
            "更新文件路径或类型不符，请重新下载".into(),
        ));
    }

    validate_pe_file(&path, installer)?;
    let sha256 = sha256_file_hex(&path)?;
    if !hashes_equal_ct(expected, &sha256) {
        return Err(AppError::System(
            "更新包的 SHA-256 校验不一致，请重新下载".into(),
        ));
    }
    let len = fs::metadata(&path)
        .map_err(|e| AppError::System(format!("无法读取更新文件大小: {e}")))?
        .len();
    Ok(VerifiedUpdate {
        path,
        sha256,
        installer,
        len,
    })
}

// A second copy of WinDeck can share this cache. Do not close the current
// process if the standard-user copy would no longer find the same package.
fn can_resume_after_switch(
    staged: Option<&StagedUpdateMeta>,
    snapshot: &UpdateDownloadStatus,
    install_mode: &str,
) -> bool {
    staged.is_some_and(|item| {
        item.sha256_verified
            && item.apply_mode == install_mode
            && Some(&item.tag) == snapshot.tag.as_ref()
            && strip_tag_v(&item.tag) == item.version
            && Some(&item.saved_path) == snapshot.saved_path.as_ref()
            && Some(&item.asset_name) == snapshot.asset_name.as_ref()
            && Some(&item.asset_kind) == snapshot.asset_kind.as_ref()
            && Some(&item.apply_mode) == snapshot.apply_mode.as_ref()
            && item.sha256_expected == snapshot.sha256_expected
            && item.sha256_actual == snapshot.sha256_actual
    })
}

fn forget_invalid_download(store: &Store, live: &mut UpdateDownloadStatus) {
    // Leave the file alone. Forget only matching metadata so an invalid
    // download cannot stay "ready" after a restart.
    live.phase = "failed".into();
    live.sha256_verified = false;
    live.can_apply = false;
    live.error = Some("更新包已移动或未通过复核，请重新下载".into());
    let mut state = load_reminder_state(store);
    if state.staged_update.as_ref().is_some_and(|staged| {
        Some(&staged.saved_path) == live.saved_path.as_ref()
            && staged.sha256_expected == live.sha256_expected
    }) {
        state.staged_update = None;
        let _ = save_reminder_state(store, &state);
    }
}

fn verified_download(
    store: &Store,
    data_dir: &Path,
) -> AppResult<(UpdateDownloadStatus, VerifiedUpdate)> {
    let generation = DOWNLOAD_GEN.load(Ordering::SeqCst);
    let snapshot = get_update_download_status();
    let result = verify_staged(data_dir, &snapshot);
    let mut live = dl_state().lock();
    if DOWNLOAD_GEN.load(Ordering::SeqCst) != generation
        || snapshot.saved_path != live.saved_path
        || snapshot.sha256_expected != live.sha256_expected
        || snapshot.phase != live.phase
    {
        return Err(AppError::System("更新包已变更，请重新确认".into()));
    }
    if result.is_err() && snapshot.is_verified_package() {
        forget_invalid_download(store, &mut live);
    }
    result.map(|package| (snapshot, package))
}

pub fn reveal_downloaded_update(store: &Store, data_dir: &Path) -> AppResult<()> {
    let (_, package) = verified_download(store, data_dir).inspect_err(|_| {
        emit_update_state(&get_update_overview(store, Some(data_dir)));
    })?;
    crate::core::win_util::reveal_literal_path(&package.path)
}

// Only a verified exit handoff can keep APPLY_IN_FLIGHT set. Remember a
// recoverable block for this download so all three entry points offer help.
fn manual_update(access: UpdateAccess) -> AppError {
    dl_state().lock().set_access(access);
    AppError::System("无法自动更新。更新包已保留，请在软件设置中查看手动更新步骤。".into())
}

pub fn launch_downloaded_update(
    store: &Store,
    data_dir: &Path,
    switch_to_standard: bool,
) -> AppResult<String> {
    let result = apply_once(&APPLY_IN_FLIGHT, || {
        launch_update_helper(store, data_dir, switch_to_standard)
    });
    if result.is_err() {
        emit_update_state(&get_update_overview(store, Some(data_dir)));
    }
    result
}

fn launch_update_helper(
    store: &Store,
    data_dir: &Path,
    switch_to_standard: bool,
) -> AppResult<String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let (snapshot, package) = verified_download(store, data_dir)?;
        if switch_to_standard {
            if snapshot.access != UpdateAccess::SwitchToStandard
                || current_access() != UpdateAccess::SwitchToStandard
                || !can_resume_after_switch(
                    load_reminder_state(store).staged_update.as_ref(),
                    &snapshot,
                    detect_install_mode(),
                )
            {
                return Err(manual_update(UpdateAccess::Manual));
            }
            crate::core::win_util::reopen_for_update()
                .map_err(|_| manual_update(UpdateAccess::Manual))?;
            return Ok("正在以普通权限打开更新页，请确认后安装。".into());
        }

        // Only the standard process may write or launch an update script.
        if !snapshot.can_apply || snapshot.access != UpdateAccess::Direct {
            return Err(AppError::System("请在软件设置中选择可用的更新方式".into()));
        }
        check_update_privileges(crate::core::system_info::current_process_elevation())
            .map_err(|_| manual_update(UpdateAccess::Manual))?;
        ensure_update_script_allowed().map_err(|_| manual_update(UpdateAccess::Policy))?;

        let pid = std::process::id();
        let updates_dir = data_dir.join("updates");
        let saved_path = package.path;
        let exp_sha = &package.sha256;
        let saved_len = package.len;
        let (script_path, script_body, message) = if package.installer {
            let sp = updates_dir.join(format!("apply-nsis-{pid}.ps1"));
            let dir = nsis_install_dir();
            if dir.as_deref().is_some_and(|d| !is_dir_writable(d)) {
                return Err(manual_update(UpdateAccess::ReadOnly));
            }
            let body = build_nsis_apply_script(
                pid,
                &saved_path.to_string_lossy(),
                exp_sha,
                dir.as_deref(),
            )?;
            let message = if dir.is_some() {
                "正在原目录更新，完成后将自动重启 WinDeck…"
            } else {
                "正在退出 WinDeck 并打开安装程序…"
            };
            (sp, body, message.to_string())
        } else {
            let target_exe = std::env::current_exe()
                .map_err(|e| AppError::System(format!("无法获取当前程序路径: {e}")))?;
            let target_dir = target_exe
                .parent()
                .ok_or_else(|| AppError::System("无法确定当前程序所在目录".into()))?;
            if !is_dir_writable(target_dir) {
                return Err(manual_update(UpdateAccess::ReadOnly));
            }
            let sp = updates_dir.join(format!("apply-update-{pid}.ps1"));
            let body = build_portable_apply_script(
                pid,
                &saved_path.to_string_lossy(),
                &target_exe.to_string_lossy(),
                exp_sha,
                saved_len,
            )?;
            (
                sp,
                body,
                "正在退出、替换新版程序并自动重启 WinDeck…".to_string(),
            )
        };

        // Write UTF-8 with BOM via safe atomic writer (rejects reparse points on parent/target).
        let mut bom_bytes = Vec::with_capacity(3 + script_body.len());
        bom_bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
        bom_bytes.extend_from_slice(script_body.as_bytes());
        crate::core::win_util::atomic_write_bytes(&script_path, &bom_bytes)
            .map_err(|_| manual_update(UpdateAccess::LaunchFailed))?;

        let ps_exe = crate::core::win_util::resolve_powershell_exe();
        let script_str = script_path.to_string_lossy().into_owned();
        let mut cmd = std::process::Command::new(&ps_exe);
        cmd.args(["-NoProfile", "-NonInteractive", "-File", &script_str]);
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.spawn().map_err(|_| {
            let _ = fs::remove_file(&script_path);
            manual_update(UpdateAccess::LaunchFailed)
        })?;

        Ok(message)
    }
    #[cfg(not(windows))]
    {
        let _ = (store, data_dir, switch_to_standard);
        Err(AppError::System("仅支持 Windows".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nsis_handoff_uses_original_directory_and_restarts_only_on_success() {
        let dir = Path::new(r"C:\程序\Sam's Apps\WinDeck");
        let checksum = "a".repeat(64);
        let setup = r"C:\用户\Sam's PC\WinDeck-setup.exe";
        let body = build_nsis_apply_script(123, setup, &checksum, Some(dir)).unwrap();
        let wait = body.find("$old.WaitForExit(30000)").unwrap();
        let hash = body.find("Get-WinDeckSha256 $package").unwrap();
        let launch = body.find("Start-Process -FilePath $setup").unwrap();
        assert!(wait < hash && hash < launch);
        assert!(body.contains(&checksum));
        assert!(body.contains(r"$setup = 'C:\用户\Sam''s PC\WinDeck-setup.exe'"));
        assert!(body.contains(
            r"'/S /UPDATE /R /ARGS --open=settings:updated /D=C:\程序\Sam''s Apps\WinDeck'"
        ));
        assert_eq!(body.matches("Start-Process").count(), 1);
        assert!(body.contains("$installer.ExitCode -ne 0"));
        assert!(!body.contains("-Verb RunAs"));
        assert!(build_nsis_apply_script(123, setup, &checksum, Some(Path::new("a\nb"))).is_err());

        // A portable user who chose the installer must still be asked where to install.
        let manual = build_nsis_apply_script(123, setup, &checksum, None).unwrap();
        assert!(manual.contains("Get-WinDeckSha256 $package"));
        assert!(!manual.contains("-ArgumentList"));
        assert!(!manual.contains("/UPDATE"));
    }

    #[test]
    fn nsis_registration_requires_the_exact_running_directory() {
        let dir = Path::new(r"C:\Program Files\WinDeck");
        assert!(matches_install_dir(dir, r#""c:\PROGRAM files\WinDeck\""#));
        for invalid in ["", r"C:\Program Files", r"C:\Program Files\WinDeck-bak", r"D:\WinDeck"] {
            assert!(!matches_install_dir(dir, invalid));
        }
    }

    #[test]
    fn portable_session_does_not_resume_an_installer_from_shared_cache() {
        let store = Store::open_in_memory().unwrap();
        let dir = std::env::temp_dir().join(format!("windeck-staged-{}", uuid::Uuid::new_v4()));
        let name = "WinDeck-0.9.9-x64-setup.exe";
        let path = dir.join("updates").join(name);
        fs::create_dir_all(dir.join("updates")).unwrap();
        fs::write(&path, b"test fixture").unwrap();
        let state = UpdateReminderState {
            staged_update: Some(StagedUpdateMeta {
                tag: "v0.9.9".into(),
                version: "0.9.9".into(),
                asset_name: name.into(),
                asset_kind: "installer".into(),
                apply_mode: "nsis".into(),
                saved_path: path.to_string_lossy().into_owned(),
                total_bytes: 12,
                sha256_verified: true,
                sha256_expected: Some(sha256_file_hex(&path).unwrap()),
                sha256_actual: Some(sha256_file_hex(&path).unwrap()),
                staged_at_ts: 0,
            }),
            ..Default::default()
        };
        save_reminder_state(&store, &state).unwrap();
        let ov = hydrate_and_build_overview(&store, Some(&dir), "0.1.0", "portable", 0, false);
        assert!(!ov.download.can_apply);
        assert!(load_reminder_state(&store).staged_update.is_some());
        assert!(path.is_file());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn update_handoff_retries_errors_but_deduplicates_success() {
        let busy = AtomicBool::new(false);
        assert!(apply_once(&busy, || Err(AppError::InvalidInput("not ready".into()))).is_err());
        let first = apply_once(&busy, || {
            assert!(apply_once(&busy, || panic!("overlapping handoff")).is_err());
            Ok("ok".into())
        });
        assert_eq!(first.unwrap(), "ok");
        assert!(apply_once(&busy, || panic!("second handoff before exit")).is_err());
    }

    #[test]
    fn sha256_matches_nist_test_vectors() {
        let h_empty = Sha256::new().finalize_hex();
        assert_eq!(
            h_empty,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        let mut h_abc = Sha256::new();
        h_abc.update(b"abc");
        assert_eq!(
            h_abc.finalize_hex(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let mut h_long = Sha256::new();
        h_long.update(b"abcdbcdecdefdefgefghfghighij");
        h_long.update(b"hijkijkljklmklmnlmnomnopnopq");
        assert_eq!(
            h_long.finalize_hex(),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );

        // Multi-block streaming boundary check (1000 * "a")
        let mut h_a = Sha256::new();
        for _ in 0..10 {
            h_a.update(&[b'a'; 100]);
        }
        assert_eq!(
            h_a.finalize_hex(),
            "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3"
        );
    }

    #[test]
    fn parse_sha256sums_handles_standard_and_star_formats() {
        let txt = "\u{feff}ce60d691c440175653d79f5f35121d5e50a650ab241c631fc2d31869fcd2f70b  WinDeck-0.1.1-x64-setup.exe\n\
                   25D383D3AF984553F960CE2BE9AE7247BF04B1D8BACE5209AF2978C7ACD64A3E *./WinDeck-0.1.1-x64-portable.exe\n";
        assert_eq!(
            parse_sha256sums_for_file(txt, "WinDeck-0.1.1-x64-setup.exe").as_deref(),
            Some("ce60d691c440175653d79f5f35121d5e50a650ab241c631fc2d31869fcd2f70b")
        );
        assert_eq!(
            parse_sha256sums_for_file(txt, "windeck-0.1.1-x64-portable.exe").as_deref(),
            Some("25d383d3af984553f960ce2be9ae7247bf04b1d8bace5209af2978c7acd64a3e")
        );
        assert_eq!(parse_sha256sums_for_file(txt, "missing.exe"), None);
        assert!(hashes_equal_ct(
            "25D383D3AF984553F960CE2BE9AE7247BF04B1D8BACE5209AF2978C7ACD64A3E",
            "25d383d3af984553f960ce2be9ae7247bf04b1d8bace5209af2978c7acd64a3e"
        ));
        assert!(!hashes_equal_ct(
            "0000000000000000000000000000000000000000000000000000000000000000",
            "25d383d3af984553f960ce2be9ae7247bf04b1d8bace5209af2978c7acd64a3e"
        ));
    }

    #[test]
    fn semver_comparison_handles_v_prefix_and_prerelease() {
        assert_eq!(compare_versions("0.1.0", "0.1.0"), 0);
        assert_eq!(compare_versions("v0.1.0", "0.1.0"), 0);
        assert_eq!(compare_versions("0.1.0", "v0.1.1"), 1);
        assert_eq!(compare_versions("0.1.0", "0.2.0"), 1);
        assert_eq!(compare_versions("0.1.0", "1.0.0"), 1);
        assert_eq!(compare_versions("0.2.0", "0.1.9"), -1);
        assert_eq!(compare_versions("0.2.0-beta.1", "0.2.0"), 1);
        assert_eq!(compare_versions("0.2.0", "0.2.0-beta.1"), -1);
        assert_eq!(compare_versions("0.2.0-beta.2", "0.2.0-beta.10"), 1);
        assert_eq!(compare_versions("0.2.0-beta.1", "0.2.0-rc.1"), 1);
        assert_eq!(compare_versions("0.1.0+build1", "v0.1.0+build2"), 0);
    }

    #[test]
    fn release_url_and_redirect_allowlists_block_ssrf() {
        assert!(is_allowed_release_url(GITHUB_REPO_URL));
        assert!(is_allowed_release_url(GITHUB_RELEASES_URL));
        assert!(is_allowed_release_url(
            "https://github.com/Hukerr/windeck/releases/tag/v0.1.0"
        ));
        assert!(is_allowed_release_url(
            "https://github.com/Hukerr/windeck/releases/download/v0.1.0/WinDeck-0.1.0-x64-setup.exe"
        ));
        assert!(!is_allowed_release_url("http://github.com/Hukerr/windeck/releases"));
        assert!(!is_allowed_release_url("https://evil.example.com/setup.exe"));
        assert!(!is_allowed_release_url(
            "https://github.com/Hukerr/windeck/releases/../../../other/repo"
        ));
        assert!(!is_allowed_release_url(
            "https://github.com/Hukerr/windeck/releases/tag/v1 \"calc.exe\""
        ));
        assert!(!is_allowed_release_url("file:///C:/Windows/system32/cmd.exe"));

        assert!(is_allowed_download_redirect_url(
            "https://objects.githubusercontent.com/github-production-release-asset-2e65be/123?sig=abc"
        ));
        assert!(is_allowed_download_redirect_url(
            "https://release-assets.githubusercontent.com/some/path?jwt=xyz"
        ));
        assert!(!is_allowed_download_redirect_url(
            "https://github.com/other/repo/releases/download/v1/x.exe"
        ));
        assert!(!is_allowed_download_redirect_url(
            "https://objects.githubusercontent.com:8443/x"
        ));
        assert!(!is_allowed_download_redirect_url(
            "https://github.com@evil.com/Hukerr/windeck/releases/download/v1/x.exe"
        ));
        assert!(!is_allowed_download_redirect_url(
            "http://objects.githubusercontent.com/x"
        ));
    }

    #[test]
    fn asset_name_and_ps_quoting_guard_against_injection() {
        assert!(validate_release_asset_name("WinDeck-0.1.2-x64-portable.exe").is_ok());
        assert!(validate_release_asset_name("..\\evil.exe").is_err());
        assert!(validate_release_asset_name("a/b.exe").is_err());
        assert!(validate_release_asset_name("notes.txt").is_err());
        assert!(validate_release_asset_name("bad|name.exe").is_err());

        let sha = "25d383d3af984553f960ce2be9ae7247bf04b1d8bace5209af2978c7acd64a3e";
        let script = build_portable_apply_script(
            1234,
            r"C:\Temp\WinDeck's $new.exe",
            r"C:\妙妙工具\windeck.exe",
            sha,
            9_800_000,
        )
        .unwrap();
        assert!(script.contains(r"'C:\Temp\WinDeck''s $new.exe'"));
        assert!(script.contains(r"'C:\妙妙工具\windeck.exe'"));
        assert!(script.contains("$tmp = \"$dst.new.tmp\""));
        assert!(script.contains("Get-WinDeckSha256 $tmpStream"));
        assert!(script.contains("[System.Security.Cryptography.SHA256]::Create()"));
        assert!(script.contains("(-not (Test-Path -LiteralPath $bak))"));
        assert!(script.contains("windeck|pc-control"));
        assert!(build_portable_apply_script(
            1234,
            r"C:\Temp\a.exe",
            r"C:\Temp\b.exe",
            "not-a-hash",
            100
        )
        .is_err());
        assert!(ps_single_quote("bad\npath").is_err());
        // PowerShell 5.1 treats Unicode smart single quotes (U+2018..U+201B) as string delimiters.
        let smart_q = ps_single_quote("C:\\Users\\O\u{2019}Neil\\WinDeck\u{2018}test\u{201B}.exe").unwrap();
        assert_eq!(
            smart_q,
            "'C:\\Users\\O\u{2019}\u{2019}Neil\\WinDeck\u{2018}\u{2018}test\u{201B}\u{201B}.exe'"
        );
    }

    #[test]
    fn pe_header_validation_enforces_pe32plus_x64_and_allows_x86_nsis() {
        let mut pe64 = vec![0u8; 512];
        pe64[0..2].copy_from_slice(b"MZ");
        pe64[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        pe64[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe64[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        pe64[0x80 + 24..0x80 + 26].copy_from_slice(&0x020Bu16.to_le_bytes());
        assert!(validate_pe_header_bytes(&pe64, 128 * 1024, false).is_ok());
        // Too small body rejected.
        assert!(validate_pe_header_bytes(&pe64, 1024, false).is_err());

        // x86 PE32 (NSIS stub) accepted only when `allow_x86_nsis == true`.
        let mut pe32 = pe64.clone();
        pe32[0x84..0x86].copy_from_slice(&0x014Cu16.to_le_bytes());
        pe32[0x80 + 24..0x80 + 26].copy_from_slice(&0x010Bu16.to_le_bytes());
        assert!(validate_pe_header_bytes(&pe32, 128 * 1024, false).is_err());
        assert!(validate_pe_header_bytes(&pe32, 128 * 1024, true).is_ok());

        // Raw MZ-prefixed garbage rejected.
        let mut fake = vec![0u8; 512];
        fake[0..2].copy_from_slice(b"MZ");
        assert!(validate_pe_header_bytes(&fake, 128 * 1024, true).is_err());

        // Corrupt PE signature rejected.
        let mut bad_sig = pe64.clone();
        bad_sig[0x80..0x84].copy_from_slice(b"NOPE");
        assert!(validate_pe_header_bytes(&bad_sig, 128 * 1024, true).is_err());
    }

    #[test]
    fn updater_fails_closed_without_data_dir_or_sha256_verification() {
        let exe = std::env::current_exe().unwrap();
        assert!(!is_path_inside_updates_dir(&exe, None));

        // Unverified ready download must never report `is_staged_ready == true`.
        let sample = br#"{
          "tag_name": "v0.9.9",
          "name": "WinDeck v0.9.9",
          "html_url": "https://github.com/Hukerr/windeck/releases/tag/v0.9.9",
          "assets": []
        }"#;
        let check =
            parse_github_release_json(sample, "0.1.0", "2026-12-09 16:00:00", "portable").unwrap();
        let st = UpdateReminderState {
            last_check_ts: 1_700_000_000,
            cached_result: Some(check),
            ..Default::default()
        };
        let unverified_dl = UpdateDownloadStatus {
            phase: "ready".into(),
            tag: Some("v0.9.9".into()),
            can_apply: true,
            sha256_verified: false,
            ..idle_download_status()
        };
        let ov = build_update_overview(&st, &unverified_dl, "0.1.0", "portable", 1_700_000_100, false);
        assert!(!ov.is_staged_ready);

        // Missing checksum_url must be rejected up front.
        let tmp_dir = std::env::temp_dir();
        let res = start_update_download(
            tmp_dir,
            None,
            "v0.9.9".into(),
            "WinDeck-0.9.9-x64-portable.exe".into(),
            "https://github.com/Hukerr/windeck/releases/download/v0.9.9/WinDeck-0.9.9-x64-portable.exe".into(),
            None,
            None,
        );
        assert!(res.is_err());
    }

    #[test]
    fn elevated_update_can_switch_once_but_cannot_run_a_script() {
        use UpdateAccess::*;
        assert_eq!(access_for(Some(true), false, || true), SwitchToStandard);
        assert_eq!(access_for(Some(true), false, || false), Manual);
        assert_eq!(access_for(Some(true), true, || panic!("loop")), Manual);
        assert_eq!(access_for(None, false, || panic!("unknown token")), Manual);
        for reopened in [false, true] {
            assert_eq!(
                access_for(Some(false), reopened, || panic!("standard")),
                Direct
            );
        }
        assert_eq!(
            serde_json::to_string(&SwitchToStandard).unwrap(),
            "\"switchToStandard\""
        );
    }

    #[test]
    fn recheck_rejects_wrong_mode_path_missing_or_changed_file() {
        // Local inert headers exercise the production verifier without starting
        // a shell or the updater and without mutating process-global state.
        let store = Store::open_in_memory().unwrap();
        let root = std::env::temp_dir().join(format!("WinDeck 复核 {}", uuid::Uuid::new_v4()));
        let dir = root.join("updates");
        fs::create_dir_all(&dir).unwrap();
        let mut bytes = vec![0u8; 65536];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[0x3c] = 0x80;
        bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
        bytes[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        bytes[0x98..0x9a].copy_from_slice(&0x020bu16.to_le_bytes());
        for (kind, suffix, mode) in [
            ("installer", "setup", "nsis"),
            ("portable", "portable", "portable"),
        ] {
            let name = format!("WinDeck-99.0.0-x64-{suffix}.exe");
            let path = dir.join(&name);
            fs::write(&path, &bytes).unwrap();
            let hash = sha256_file_hex(&path).unwrap();
            let mut dl = UpdateDownloadStatus {
                phase: "ready".into(),
                tag: Some("v99.0.0".into()),
                asset_name: Some(name),
                asset_kind: Some(kind.into()),
                apply_mode: Some(mode.into()),
                sha256_verified: true,
                sha256_expected: Some(hash.clone()),
                sha256_actual: Some(hash.clone()),
                saved_path: Some(path.to_string_lossy().into_owned()),
                ..idle_download_status()
            };
            dl.set_access(UpdateAccess::Manual);
            let package = verify_staged(&root, &dl).unwrap();
            assert_eq!(package.installer, kind == "installer");
            assert_eq!(package.path, path);
            assert!(!dl.can_apply);

            let mut wrong = dl.clone();
            wrong.apply_mode = None;
            assert!(verify_staged(&root, &wrong).is_err());
            wrong = dl.clone();
            wrong.saved_path = Some(dir.join("other.exe").to_string_lossy().into_owned());
            assert!(verify_staged(&root, &wrong).is_err());
            let mut changed = bytes.clone();
            changed[510] = 1;
            fs::write(&path, &changed).unwrap();
            assert!(verify_staged(&root, &dl).is_err());
            let staged = StagedUpdateMeta {
                tag: "v99.0.0".into(),
                version: "99.0.0".into(),
                asset_name: dl.asset_name.clone().unwrap(),
                asset_kind: kind.into(),
                apply_mode: mode.into(),
                saved_path: dl.saved_path.clone().unwrap(),
                total_bytes: bytes.len() as u64,
                sha256_verified: true,
                sha256_actual: Some(hash.clone()),
                sha256_expected: Some(hash),
                staged_at_ts: 0,
            };
            assert!(can_resume_after_switch(Some(&staged), &dl, mode));
            assert!(!can_resume_after_switch(Some(&staged), &wrong, mode));
            assert!(!can_resume_after_switch(Some(&staged), &dl, "other"));
            assert!(!can_resume_after_switch(None, &dl, mode));
            let state = UpdateReminderState {
                staged_update: Some(staged),
                ..Default::default()
            };
            save_reminder_state(&store, &state).unwrap();
            forget_invalid_download(&store, &mut wrong);
            assert!(load_reminder_state(&store).staged_update.is_some());
            let mut invalid = dl.clone();
            forget_invalid_download(&store, &mut invalid);
            assert!(load_reminder_state(&store).staged_update.is_none());
            assert!(!invalid.is_verified_package() && !invalid.can_apply);
            assert_eq!(fs::read(&path).unwrap(), changed);
            fs::remove_file(&path).unwrap();
            assert!(verify_staged(&root, &dl).is_err());
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn update_requires_confirmed_standard_privileges() {
        assert!(check_update_privileges(None).is_err());
        assert!(check_update_privileges(Some(true)).is_err());
        assert!(check_update_privileges(Some(false)).is_ok());
    }

    #[test]
    fn update_respects_effective_script_policy() {
        for value in ["Restricted", "AllSigned", "Undefined", "", "unknown"] {
            assert!(check_update_policy(0, value).is_err());
        }
        assert!(check_update_policy(1, "RemoteSigned").is_err());
        assert!(check_update_policy(0, "RemoteSigned\r\n").is_ok());
    }

    #[test]
    fn held_release_is_never_offered_or_downloaded() {
        let body = br#"{"tag_name":"v0.1.34","assets":[]}"#;
        assert!(parse_github_release_json(body, "0.1.33", "", "nsis").is_err());
        for tag in ["v0.1.34", "0.1.34", "V0.1.34+build", "v0.1.34-rc.1"] {
            assert!(held_version(tag));
        }
        for hash in HELD_SHA256 {
            assert!(held_digest(&hash.to_ascii_uppercase()));
        }
        assert!(!held_digest(&"a".repeat(64)));
        let mut cached = parse_github_release_json(
            br#"{"tag_name":"v0.9.0"}"#, "0.1.33", "", "portable",
        ).unwrap();
        cached.latest_tag = "v0.1.34".into();
        cached.latest_version = "0.1.34".into();
        let state = UpdateReminderState {
            cached_result: Some(cached),
            ..Default::default()
        };
        let ov = build_update_overview(
            &state, &idle_download_status(), "0.1.33", "portable", 0, false,
        );
        assert!(ov.latest.is_none() && !ov.has_available_update && !ov.should_show_banner);
    }

    #[test]
    fn package_and_manifest_must_belong_to_the_same_release() {
        let name = "WinDeck-0.9.9-x64-portable.exe";
        let tag = "v0.9.9";
        let (url, manifest) = release_download_urls(tag, name);
        let held = "WinDeck-0.1.34-x64-portable.exe";
        let (held_url, held_manifest) = release_download_urls("v0.1.34", held);
        assert!(check_package(tag, name, "0.1.35").is_ok());
        assert!(check_package(tag, name, "0.9.9").is_ok());
        assert!(check_package(tag, name, "1.0.0").is_err());
        assert!(check_package(tag, held, "0.1.33").is_err());
        assert!(check_package("v0.1.34", held, "0.1.33").is_err());
        assert!(!is_allowed_release_url(&held_url));
        assert!(!is_allowed_release_url(&held_manifest));
        assert!(check_download_urls(tag, name, &url, Some(&manifest)).is_ok());
        assert!(check_download_urls(tag, name, &held_url, Some(&manifest)).is_err());
        assert!(check_download_urls(tag, name, &url, Some(&held_manifest)).is_err());
        assert!(check_download_urls(tag, name, &url, None).is_err());
    }

    #[test]
    fn cache_cleanup_leaves_held_and_unrelated_files_untouched() {
        let dir = std::env::temp_dir().join(format!("windeck-clean-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let keep = "WinDeck-0.9.9-x64-setup.exe";
        let old = "WinDeck-0.9.8-x64-setup.exe";
        let retained = [keep, "WinDeck-0.1.34-x64-setup.exe", "unrelated.exe"];
        for name in retained.into_iter().chain([old]) {
            fs::write(dir.join(name), b"inert").unwrap();
        }
        cleanup_other_update_exes(&dir, keep);
        for name in retained {
            assert!(dir.join(name).is_file());
        }
        assert!(!dir.join(old).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn held_staged_package_is_forgotten_without_touching_the_file() {
        let store = Store::open_in_memory().unwrap();
        let dir = std::env::temp_dir().join(format!("windeck-hold-{}", uuid::Uuid::new_v4()));
        let updates = dir.join("updates");
        fs::create_dir_all(&updates).unwrap();
        for (version, expected, actual) in [
            ("0.1.34", "a".repeat(64), "a".repeat(64)),
            ("0.9.9", HELD_SHA256[0].to_owned(), HELD_SHA256[0].to_owned()),
            ("0.9.8", "a".repeat(64), "b".repeat(64)),
        ] {
            let asset_name = format!("WinDeck-{version}-x64-setup.exe");
            let path = updates.join(&asset_name);
            fs::write(&path, b"inert fixture").unwrap();
            let staged = StagedUpdateMeta {
                tag: format!("v{version}"),
                version: version.into(),
                asset_name,
                asset_kind: "installer".into(),
                apply_mode: "nsis".into(),
                saved_path: path.to_string_lossy().into_owned(),
                sha256_verified: true,
                sha256_expected: Some(expected),
                total_bytes: 13,
                sha256_actual: Some(actual),
                staged_at_ts: 0,
            };
            let state = UpdateReminderState {
                staged_update: Some(staged),
                ..Default::default()
            };
            save_reminder_state(&store, &state).unwrap();
            let ov = hydrate_and_build_overview(&store, Some(&dir), "0.1.33", "nsis", 0, false);
            assert!(!ov.is_staged_ready && !ov.download.can_apply);
            assert!(load_reminder_state(&store).staged_update.is_none());
            assert_eq!(fs::read(&path).unwrap(), b"inert fixture");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn parse_github_release_payload_detects_update_and_recommends_asset() {
        let sample = br#"{
          "tag_name": "v0.2.0",
          "name": "WinDeck v0.2.0",
          "body": "- Fix MSIX startup detection\n- Add update check",
          "html_url": "https://github.com/Hukerr/windeck/releases/tag/v0.2.0",
          "published_at": "2026-12-07T10:30:00Z",
          "assets": [
            {
              "name": "WinDeck-0.2.0-x64-setup.exe",
              "size": 4300000,
              "browser_download_url": "https://github.com/Hukerr/windeck/releases/download/v0.2.0/WinDeck-0.2.0-x64-setup.exe"
            },
            {
              "name": "WinDeck-0.2.0-x64-portable.exe",
              "size": 9800000,
              "browser_download_url": "https://github.com/Hukerr/windeck/releases/download/v0.2.0/WinDeck-0.2.0-x64-portable.exe"
            },
            {
              "name": "SHA256SUMS.txt",
              "size": 192,
              "browser_download_url": "https://github.com/Hukerr/windeck/releases/download/v0.2.0/SHA256SUMS.txt"
            },
            {
              "name": "spoof.exe",
              "size": 123,
              "browser_download_url": "https://evil.example.com/spoof.exe"
            }
          ]
        }"#;

        let res =
            parse_github_release_json(sample, "0.1.0", "2026-12-07 19:25:00", "portable").unwrap();
        assert!(res.has_update);
        assert!(!res.is_ahead);
        assert_eq!(res.latest_version, "0.2.0");
        assert_eq!(res.assets.len(), 3);
        assert_eq!(res.install_mode, "portable");
        assert_eq!(
            res.recommended_asset_name.as_deref(),
            Some("WinDeck-0.2.0-x64-portable.exe")
        );

        let nsis =
            parse_github_release_json(sample, "0.2.0", "2026-12-07 19:25:00", "nsis").unwrap();
        assert!(!nsis.has_update);
        let cached = UpdateReminderState {
            cached_result: Some(nsis.clone()),
            ..Default::default()
        };
        let portable = build_update_overview(
            &cached, &idle_download_status(), "0.1.0", "portable", 0, false,
        ).latest.unwrap();
        assert_eq!(portable.install_mode, "portable");
        assert_eq!(portable.recommended_asset_name, res.recommended_asset_name);
        assert_eq!(
            nsis.recommended_asset_name.as_deref(),
            Some("WinDeck-0.2.0-x64-setup.exe")
        );

        let ahead =
            parse_github_release_json(sample, "0.3.0", "2026-12-07 19:25:00", "portable").unwrap();
        assert!(!ahead.has_update);
        assert!(ahead.is_ahead);
    }

    #[test]
    fn update_reminder_snooze_skip_dismiss_and_staged_lifecycle() {
        let sample = br#"{
          "tag_name": "v0.9.0",
          "name": "WinDeck v0.9.0",
          "body": "- Smart reminder",
          "html_url": "https://github.com/Hukerr/windeck/releases/tag/v0.9.0",
          "assets": [
            {
              "name": "WinDeck-0.9.0-x64-portable.exe",
              "size": 9400000,
              "browser_download_url": "https://github.com/Hukerr/windeck/releases/download/v0.9.0/WinDeck-0.9.0-x64-portable.exe"
            }
          ]
        }"#;
        let check =
            parse_github_release_json(sample, "0.1.14", "2026-12-09 16:00:00", "portable").unwrap();
        let mut st = UpdateReminderState {
            last_check_ts: 1_700_000_000,
            cached_result: Some(check),
            ..Default::default()
        };
        let idle = idle_download_status();

        // 1. Fresh update discovered -> quiet badge + first-time gentle banner shown.
        let ov1 = build_update_overview(&st, &idle, "0.1.14", "portable", 1_700_000_100, false);
        assert!(ov1.has_available_update);
        assert!(!ov1.is_staged_ready);
        assert!(ov1.should_show_banner);

        // 2. Dismiss banner ("x") -> banner permanently gone for v0.9.0, quiet badge remains.
        st.banner_seen_tag = Some("v0.9.0".into());
        let ov2 = build_update_overview(&st, &idle, "0.1.14", "portable", 1_700_000_200, false);
        assert!(ov2.has_available_update);
        assert!(!ov2.should_show_banner);

        // 3. Snooze 3 days -> silent during snooze, banner re-appears once expired.
        st.banner_seen_tag = None;
        st.snoozed_tag = Some("v0.9.0".into());
        st.snoozed_until_ts = 1_700_000_000 + 3 * 86_400;
        let ov3a = build_update_overview(
            &st,
            &idle,
            "0.1.14",
            "portable",
            1_700_000_000 + 86_400,
            false,
        );
        assert!(ov3a.has_available_update);
        assert!(!ov3a.should_show_banner);
        assert!(ov3a.snoozed_until_ts > 0);
        let ov3b = build_update_overview(
            &st,
            &idle,
            "0.1.14",
            "portable",
            1_700_000_000 + 3 * 86_400 + 10,
            false,
        );
        assert!(ov3b.should_show_banner);
        assert_eq!(ov3b.snoozed_until_ts, 0);

        // 4. Skip v0.9.0 -> both badge and banner suppressed; newer v0.9.1 resets automatically.
        st.skipped_tag = Some("v0.9.0".into());
        let ov4 = build_update_overview(&st, &idle, "0.1.14", "portable", 1_700_500_000, false);
        assert!(!ov4.has_available_update);
        assert!(!ov4.should_show_banner);

        st.cached_result.as_mut().unwrap().latest_tag = "v0.9.1".into();
        st.cached_result.as_mut().unwrap().latest_version = "0.9.1".into();
        let ov5 = build_update_overview(&st, &idle, "0.1.14", "portable", 1_700_500_000, false);
        assert!(ov5.has_available_update);
        assert!(ov5.should_show_banner);

        // 5. Verified staged download ready -> is_staged_ready == true; after upgrade -> cleared.
        let ready_dl = UpdateDownloadStatus {
            phase: "ready".into(),
            tag: Some("v0.9.1".into()),
            can_apply: true,
            sha256_verified: true,
            ..idle_download_status()
        };
        let ov6 = build_update_overview(&st, &ready_dl, "0.1.14", "portable", 1_700_500_000, false);
        assert!(ov6.is_staged_ready);
        for access in [
            UpdateAccess::SwitchToStandard,
            UpdateAccess::Manual,
            UpdateAccess::Policy,
            UpdateAccess::ReadOnly,
            UpdateAccess::LaunchFailed,
        ] {
            let mut blocked = ready_dl.clone();
            blocked.set_access(access);
            let ov =
                build_update_overview(&st, &blocked, "0.1.14", "portable", 1_700_500_000, false);
            assert!(ov.is_staged_ready && !ov.download.can_apply);
            blocked.set_access(UpdateAccess::Direct);
            assert!(blocked.can_apply);
        }

        let ov7 = build_update_overview(&st, &ready_dl, "0.9.1", "portable", 1_700_500_000, false);
        assert!(!ov7.has_available_update);
        assert!(!ov7.is_staged_ready);
        assert!(!ov7.should_show_banner);
    }
}
