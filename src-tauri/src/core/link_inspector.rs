use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::net::IpAddr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, Utc};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::core::error::{AppError, AppResult};
use crate::core::security_extra;
use crate::core::store::Store;
use crate::core::types::{
    FileDefenderScanResult, FileInspectReport, FileMotwInfo, FileSignatureInfo,
    InspectorConfigSaveInput, InspectorConfigStatus, InspectorFinding, InspectorHistoryItem,
    InspectorKeyTestResult, InspectorProgressEvent, LinkInspectReport, UrlOfflineAnalysis,
    UrlscanCloudReport, VirusTotalCloudReport, VtEngineHit,
};
use crate::core::updater::sha256_file_hex;

pub const INSPECTOR_SECRETS_KV_KEY: &str = "link_inspector_secrets_v1";
pub const INSPECTOR_HISTORY_KV_KEY: &str = "link_inspector_history_v1";

const MAX_HISTORY_ITEMS: usize = 30;
#[cfg(windows)]
const URLSCAN_HOST: &str = "urlscan.io";
#[cfg(windows)]
const VT_HOST: &str = "www.virustotal.com";
#[cfg(windows)]
const MAX_JSON_BYTES: usize = 2 * 1024 * 1024;
#[cfg(windows)]
const MAX_SCREENSHOT_BYTES: usize = 4 * 1024 * 1024;
const MAX_FILE_SCAN_BYTES: usize = 16 * 1024 * 1024;
const MAX_ZIP_ENTRIES: usize = 4096;

pub type InspectorProgressCallback = Arc<dyn Fn(&InspectorProgressEvent) + Send + Sync>;

static INSPECTOR_CANCEL: AtomicBool = AtomicBool::new(false);
static PROGRESS_CB: OnceLock<Mutex<Option<InspectorProgressCallback>>> = OnceLock::new();

pub fn set_progress_callback(cb: InspectorProgressCallback) {
    *PROGRESS_CB.get_or_init(|| Mutex::new(None)).lock() = Some(cb);
}

fn emit_progress(phase: &str, message: impl Into<String>, percent: u8) {
    let cb = PROGRESS_CB
        .get_or_init(|| Mutex::new(None))
        .lock()
        .clone();
    if let Some(f) = cb {
        f(&InspectorProgressEvent {
            phase: phase.to_string(),
            message: message.into(),
            percent,
        });
    }
}

pub fn cancel_active_inspect() {
    INSPECTOR_CANCEL.store(true, Ordering::SeqCst);
}

fn is_cancelled() -> bool {
    INSPECTOR_CANCEL.load(Ordering::SeqCst)
}

fn sleep_cancellable(ms: u64) -> bool {
    let step = 200u64;
    let mut waited = 0u64;
    while waited < ms {
        if is_cancelled() {
            return true;
        }
        let nap = step.min(ms - waited);
        std::thread::sleep(Duration::from_millis(nap));
        waited += nap;
    }
    is_cancelled()
}

// ---------------------------------------------------------------------------
// Base64 / Base64URL / Percent-Encoding (Zero External Crates)
// ---------------------------------------------------------------------------

const B64_STD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const B64_URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn encode_base64_table(input: &[u8], table: &[u8; 64], pad: bool) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i];
        let b1 = if i + 1 < input.len() { input[i + 1] } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] } else { 0 };
        let rem = input.len() - i;

        out.push(table[(b0 >> 2) as usize] as char);
        out.push(table[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if rem > 1 {
            out.push(table[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else if pad {
            out.push('=');
        }
        if rem > 2 {
            out.push(table[(b2 & 0x3f) as usize] as char);
        } else if pad {
            out.push('=');
        }
        i += 3;
    }
    out
}

pub fn base64_encode(input: &[u8]) -> String {
    encode_base64_table(input, B64_STD, true)
}

pub fn base64url_encode_no_pad(input: &[u8]) -> String {
    encode_base64_table(input, B64_URL, false)
}

pub fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if clean.is_empty() {
        return Some(Vec::new());
    }
    let val = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' | b'-' => Some(62),
            b'/' | b'_' => Some(63),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    let mut i = 0;
    while i < clean.len() {
        let a = val(*clean.get(i)?)?;
        let b = val(*clean.get(i + 1)?)?;
        out.push((a << 2) | (b >> 4));
        if i + 2 < clean.len() && clean[i + 2] != b'=' {
            let c = val(clean[i + 2])?;
            out.push((b << 4) | (c >> 2));
            if i + 3 < clean.len() && clean[i + 3] != b'=' {
                let d = val(clean[i + 3])?;
                out.push((c << 6) | d);
            }
        }
        i += 4;
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// Local DPAPI Secret Storage (Never Exported in Config Bundles)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct StoredInspectorSecrets {
    urlscan_dpapi_b64: String,
    virustotal_dpapi_b64: String,
    urlscan_visibility: String,
}

#[derive(Debug, Clone, Default)]
struct DecryptedSecrets {
    urlscan_key: String,
    virustotal_key: String,
    urlscan_visibility: String,
}

#[cfg(windows)]
const DPAPI_ENTROPY: &[u8] = b"WinDeck-LinkInspector-DPAPI-v1";

#[cfg(windows)]
fn dpapi_protect(plain: &str) -> AppResult<String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    if plain.is_empty() {
        return Ok(String::new());
    }
    let mut input_bytes = plain.as_bytes().to_vec();
    let mut entropy_bytes = DPAPI_ENTROPY.to_vec();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: input_bytes.len() as u32,
        pbData: input_bytes.as_mut_ptr(),
    };
    let entropy_blob = CRYPT_INTEGER_BLOB {
        cbData: entropy_bytes.len() as u32,
        pbData: entropy_bytes.as_mut_ptr(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &in_blob,
            PCWSTR::null(),
            Some(&entropy_blob),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| AppError::System(format!("Windows DPAPI 加密密钥失败: {e}")))?;
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let encoded = base64_encode(slice);
        let _ = LocalFree(HLOCAL(out_blob.pbData.cast()));
        Ok(encoded)
    }
}

#[cfg(not(windows))]
fn dpapi_protect(plain: &str) -> AppResult<String> {
    Ok(base64_encode(plain.as_bytes()))
}

#[cfg(windows)]
fn dpapi_unprotect(b64: &str) -> Option<String> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    if b64.trim().is_empty() {
        return Some(String::new());
    }
    let mut enc_bytes = base64_decode(b64)?;
    let mut entropy_bytes = DPAPI_ENTROPY.to_vec();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: enc_bytes.len() as u32,
        pbData: enc_bytes.as_mut_ptr(),
    };
    let entropy_blob = CRYPT_INTEGER_BLOB {
        cbData: entropy_bytes.len() as u32,
        pbData: entropy_bytes.as_mut_ptr(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if CryptUnprotectData(
            &in_blob,
            None,
            Some(&entropy_blob),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .is_err()
        {
            return None;
        }
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let plain = String::from_utf8(slice.to_vec()).ok();
        let _ = LocalFree(HLOCAL(out_blob.pbData.cast()));
        plain
    }
}

#[cfg(not(windows))]
fn dpapi_unprotect(b64: &str) -> Option<String> {
    if b64.trim().is_empty() {
        return Some(String::new());
    }
    String::from_utf8(base64_decode(b64)?).ok()
}

pub fn mask_api_key(key: &str) -> String {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 8 {
        return "••••••••".to_string();
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}••••••••{tail}")
}

fn normalize_visibility(v: &str) -> String {
    if v.eq_ignore_ascii_case("public") {
        "public".to_string()
    } else {
        "unlisted".to_string()
    }
}

fn validate_api_key_input(raw: &str, name: &str) -> AppResult<String> {
    let clean = raw.trim().to_string();
    if clean.is_empty() {
        return Ok(String::new());
    }
    if clean.len() < 12 || clean.len() > 256 {
        return Err(AppError::InvalidInput(format!(
            "{name} API Key 长度异常（通常为 32–64 位字符），请确认复制完整"
        )));
    }
    if clean.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(AppError::InvalidInput(format!(
            "{name} API Key 包含非法空格或换行符，请重新复制"
        )));
    }
    Ok(clean)
}

fn load_secrets(store: &Store) -> DecryptedSecrets {
    let stored: StoredInspectorSecrets = store
        .get_kv(INSPECTOR_SECRETS_KV_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    DecryptedSecrets {
        urlscan_key: dpapi_unprotect(&stored.urlscan_dpapi_b64).unwrap_or_default(),
        virustotal_key: dpapi_unprotect(&stored.virustotal_dpapi_b64).unwrap_or_default(),
        urlscan_visibility: normalize_visibility(&stored.urlscan_visibility),
    }
}

pub fn get_config_status(store: &Store) -> InspectorConfigStatus {
    let s = load_secrets(store);
    InspectorConfigStatus {
        urlscan_configured: !s.urlscan_key.is_empty(),
        urlscan_masked: mask_api_key(&s.urlscan_key),
        virustotal_configured: !s.virustotal_key.is_empty(),
        virustotal_masked: mask_api_key(&s.virustotal_key),
        urlscan_visibility: s.urlscan_visibility,
        dpapi_protected: cfg!(windows),
    }
}

pub fn save_config(
    store: &Store,
    input: InspectorConfigSaveInput,
) -> AppResult<InspectorConfigStatus> {
    let mut cur = load_secrets(store);
    if let Some(ref k) = input.urlscan_api_key {
        cur.urlscan_key = validate_api_key_input(k, "urlscan.io")?;
    }
    if let Some(ref k) = input.virustotal_api_key {
        cur.virustotal_key = validate_api_key_input(k, "VirusTotal")?;
    }
    if let Some(ref v) = input.urlscan_visibility {
        cur.urlscan_visibility = normalize_visibility(v);
    }

    let stored = StoredInspectorSecrets {
        urlscan_dpapi_b64: dpapi_protect(&cur.urlscan_key)?,
        virustotal_dpapi_b64: dpapi_protect(&cur.virustotal_key)?,
        urlscan_visibility: cur.urlscan_visibility.clone(),
    };
    let raw = serde_json::to_string(&stored)?;
    store.set_kv(INSPECTOR_SECRETS_KV_KEY, &raw)?;
    Ok(get_config_status(store))
}

// ---------------------------------------------------------------------------
// History Persistence (SQLite kv_store, lightweight metadata only)
// ---------------------------------------------------------------------------

pub fn list_history(store: &Store) -> Vec<InspectorHistoryItem> {
    store
        .get_kv(INSPECTOR_HISTORY_KV_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<InspectorHistoryItem>>(&raw).ok())
        .unwrap_or_default()
}

pub fn clear_history(store: &Store) -> AppResult<()> {
    store.set_kv(INSPECTOR_HISTORY_KV_KEY, "[]")
}

fn push_history(store: &Store, item: InspectorHistoryItem) {
    let mut items = list_history(store);
    items.retain(|x| x.id != item.id);
    items.insert(0, item);
    if items.len() > MAX_HISTORY_ITEMS {
        items.truncate(MAX_HISTORY_ITEMS);
    }
    if let Ok(raw) = serde_json::to_string(&items) {
        let _ = store.set_kv(INSPECTOR_HISTORY_KV_KEY, &raw);
    }
}

// ---------------------------------------------------------------------------
// Allowlisted External URL Opener (Strictly urlscan.io & virustotal.com ONLY)
// ---------------------------------------------------------------------------

pub fn is_allowed_inspector_external_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed.len() > 384
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
        || trimmed.contains(['\\', '"', '\'', '<', '>', '`', '@'])
        || trimmed.contains("..")
    {
        return false;
    }
    trimmed == "https://urlscan.io"
        || trimmed.starts_with("https://urlscan.io/")
        || trimmed == "https://www.virustotal.com"
        || trimmed.starts_with("https://www.virustotal.com/")
}

pub fn open_inspector_external_url(url: &str) -> AppResult<()> {
    let trimmed = url.trim();
    if !is_allowed_inspector_external_url(trimmed) {
        return Err(AppError::InvalidInput(
            "安全拦截：仅允许直接打开 urlscan.io 与 VirusTotal 官方页面，绝不从本机直接打开待查可疑链接".into(),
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
                "无法调用默认浏览器打开页面（ShellExecute 返回码 {code}）"
            )));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err(AppError::System("当前仅支持在 Windows 平台打开外部页面".into()))
    }
}

// ---------------------------------------------------------------------------
// Offline URL Intelligence (Zero Outbound Request to Target URL)
// ---------------------------------------------------------------------------

const IP_GRABBER_DOMAINS: &[&str] = &[
    "grabify.link",
    "grabify.icu",
    "iplogger.org",
    "iplogger.com",
    "iplogger.ru",
    "iplogger.co",
    "2no.co",
    "yip.su",
    "blasze.tk",
    "blasze.com",
    "ps3cfw.com",
    "canarytokens.org",
    "canarytokens.com",
    "bmwforum.co",
    "leancoding.co",
    "spottyfly.com",
    "stopify.co",
    "lovebird.guru",
    "trulove.guru",
    "dateing.club",
    "otherhalf.life",
    "shrekis.life",
    "headshot.monster",
    "gaming-at-my.best",
    "progaming.monster",
    "yourmy.monster",
    "imageshare.best",
    "screenshot.best",
    "gamingfun.me",
    "catsnthing.com",
    "catsnthings.fun",
    "curiouscat.club",
    "joinmy.site",
    "fortnitechat.site",
    "fortnight.space",
    "freegiftcards.co",
    "mymassive.store",
    "stonks.fun",
    "maper.info",
    "ezstat.ru",
    "wl.gl",
    "ed.tc",
    "bc.ax",
];

/// Legitimate request-capture / webhook / tunnel debugging domains commonly abused to capture
/// a victim's IP address & browser fingerprint without triggering mainstream AV/SafeBrowsing.
const REQUEST_LOGGER_DOMAINS: &[&str] = &[
    "webhook.site",
    "requestbin.com",
    "requestbin.net",
    "pipedream.net",
    "hookbin.com",
    "beeceptor.com",
    "requestcatcher.com",
    "postb.in",
    "ptsv2.com",
    "ptsv3.com",
    "httpdump.app",
    "oast.pro",
    "oast.live",
    "oast.site",
    "oast.online",
    "oast.fun",
    "oast.me",
    "oastify.com",
    "interact.sh",
    "interactsh.com",
    "burpcollaborator.net",
    "dnslog.cn",
    "ceye.io",
    "ngrok.io",
    "ngrok-free.app",
    "ngrok.app",
    "trycloudflare.com",
    "loca.lt",
    "localtunnel.me",
    "serveo.net",
    "pinggy.link",
    "cpolar.top",
    "cpolar.cn",
    "natappfree.cc",
    "freefrp.net",
];

const SHORTENER_DOMAINS: &[&str] = &[
    "bit.ly",
    "tinyurl.com",
    "t.co",
    "t.cn",
    "dwz.cn",
    "suo.im",
    "mrw.so",
    "goo.gl",
    "ow.ly",
    "is.gd",
    "v.gd",
    "rebrand.ly",
    "shorturl.at",
    "cutt.ly",
    "rb.gy",
    "tiny.cc",
    "s.id",
    "x.co",
    "buff.ly",
    "adf.ly",
    "url.cn",
    "u.nu",
    "kutt.it",
    "short.gy",
];

const EXEC_DOWNLOAD_EXTS: &[&str] = &[
    ".exe", ".msi", ".scr", ".bat", ".cmd", ".vbs", ".vbe", ".js", ".jse", ".hta", ".lnk", ".ps1",
    ".psm1", ".dll", ".com", ".pif", ".jar", ".iso", ".img", ".vhd", ".vhdx", ".apk", ".docm",
    ".xlsm", ".pptm", ".reg", ".inf", ".scf", ".wsf",
];

const HIGH_RISK_TLDS: &[&str] = &[".tk", ".ml", ".ga", ".cf", ".gq", ".zip", ".mov"];

const BRAND_IMPERSONATION_RULES: &[(&str, &[&str])] = &[
    ("apple", &["apple.com", "icloud.com", "apple.com.cn"]),
    ("microsoft", &["microsoft.com", "live.com", "office.com", "microsoftonline.com", "windows.com", "msn.com", "bing.com"]),
    ("google", &["google.com", "gmail.com", "googleapis.com", "gstatic.com", "youtube.com", "youtu.be"]),
    ("weixin", &["qq.com", "weixin.qq.com", "wechat.com"]),
    ("wechat", &["qq.com", "wechat.com"]),
    ("alipay", &["alipay.com", "alipayobjects.com", "antgroup.com"]),
    ("taobao", &["taobao.com", "tmall.com", "alicdn.com", "alibaba.com"]),
    ("paypal", &["paypal.com", "paypalobjects.com"]),
    ("steam", &["steampowered.com", "steamcommunity.com", "steamstatic.com"]),
    ("github", &["github.com", "githubusercontent.com", "github.io"]),
    ("binance", &["binance.com", "binance.us"]),
];

fn domain_matches_list(host_lower: &str, list: &[&'static str]) -> Option<&'static str> {
    let h = host_lower.trim_end_matches('.');
    for &d in list {
        if h == d || h.ends_with(&format!(".{d}")) {
            return Some(d);
        }
    }
    None
}

fn extract_registrable_domain(host_lower: &str) -> String {
    let h = host_lower.trim_end_matches('.');
    if h.parse::<IpAddr>().is_ok() {
        return h.to_string();
    }
    let parts: Vec<&str> = h.split('.').filter(|s| !s.is_empty()).collect();
    if parts.len() <= 2 {
        return h.to_string();
    }
    let last2 = format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1]);
    let multi_tlds = [
        "com.cn", "net.cn", "org.cn", "gov.cn", "edu.cn", "com.hk", "com.tw", "co.uk", "org.uk",
        "ac.uk", "co.jp", "ne.jp", "or.jp", "com.au", "com.sg", "com.br", "co.kr", "com.tr",
    ];
    if multi_tlds.contains(&last2.as_str()) && parts.len() >= 3 {
        return format!("{}.{last2}", parts[parts.len() - 3]);
    }
    last2
}

fn is_private_or_local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_unspecified()
                || v4.is_multicast()
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0xC0) == 64) // CGNAT 100.64.0.0/10
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (v6.segments()[0] & 0xfe00) == 0xfc00 // fc00::/7 ULA
                || (v6.segments()[0] & 0xffc0) == 0xfe80 // fe80::/10 link-local
        }
    }
}

fn is_local_hostname(host_lower: &str) -> bool {
    host_lower == "localhost"
        || host_lower.ends_with(".local")
        || host_lower.ends_with(".lan")
        || host_lower.ends_with(".internal")
        || host_lower.ends_with(".home.arpa")
        || !host_lower.contains('.')
}

pub fn analyze_url_offline(raw_input: &str) -> UrlOfflineAnalysis {
    let trimmed = raw_input.trim();
    let mut out = UrlOfflineAnalysis {
        raw_input: trimmed.to_string(),
        ..Default::default()
    };

    if trimmed.is_empty() {
        out.findings.push(InspectorFinding {
            severity: "warn".into(),
            title: "请输入待查验的链接".into(),
            detail: "链接为空，请粘贴完整网址（如 https://example.com/...）。".into(),
            source: "local".into(),
        });
        return out;
    }

    if trimmed.len() > 2048 {
        out.findings.push(InspectorFinding {
            severity: "warn".into(),
            title: "链接长度异常过长".into(),
            detail: format!("链接长度达到 {} 字符，部分钓鱼网址会用超长参数隐藏跳转目标。", trimmed.len()),
            source: "local".into(),
        });
    }

    // Check control chars or whitespace inside the URL (notice: accidental space can break or mask URLs)
    if trimmed.chars().any(|c| c.is_control()) {
        out.findings.push(InspectorFinding {
            severity: "danger".into(),
            title: "链接包含隐藏控制字符".into(),
            detail: "网址内含有不可见控制字符，可能存在伪装或注入风险。".into(),
            source: "local".into(),
        });
        return out;
    }

    // Detect scheme
    let (scheme, after_scheme, prepended_scheme) = if let Some(idx) = trimmed.find("://") {
        let sc = trimmed[..idx].to_ascii_lowercase();
        (sc, &trimmed[idx + 3..], false)
    } else if let Some(colon) = trimmed.find(':') {
        let prefix = &trimmed[..colon];
        let valid_scheme = !prefix.is_empty()
            && prefix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
        // Distinguish `example.com:8080/path` from `javascript:alert(1)`
        let looks_like_host_port = prefix.contains('.')
            && trimmed[colon + 1..]
                .chars()
                .next()
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false);
        if valid_scheme && !looks_like_host_port {
            let sc = prefix.to_ascii_lowercase();
            out.scheme = sc.clone();
            out.normalized_url = trimmed.to_string();
            out.findings.push(InspectorFinding {
                severity: "danger".into(),
                title: format!("危险的非网页协议（{sc}:）"),
                detail: "该链接不是正常的 http/https 网页，而是可执行脚本或本机系统协议（如 javascript / file / ms-msdt），切勿点击或打开！".into(),
                source: "local".into(),
            });
            return out;
        }
        ("https".to_string(), trimmed, true)
    } else {
        ("https".to_string(), trimmed, true)
    };

    out.scheme = scheme.clone();
    if scheme != "http" && scheme != "https" {
        out.normalized_url = trimmed.to_string();
        out.findings.push(InspectorFinding {
            severity: "danger".into(),
            title: format!("非常规协议（{scheme}://）"),
            detail: "仅 http:// 与 https:// 属于正常网页链接；非常规协议可能唤起本机程序或触发系统漏洞，切勿直接打开。".into(),
            source: "local".into(),
        });
        return out;
    }

    let cleaned_after = after_scheme.replace(' ', "%20");
    out.normalized_url = format!("{scheme}://{cleaned_after}");
    if prepended_scheme {
        out.findings.push(InspectorFinding {
            severity: "info".into(),
            title: "已自动补全 https:// 前缀".into(),
            detail: "你输入的链接未写明协议头，已按 https:// 解析，本机未发起任何访问。".into(),
            source: "local".into(),
        });
    } else if trimmed.contains(' ') {
        out.findings.push(InspectorFinding {
            severity: "info".into(),
            title: "链接中包含空格".into(),
            detail: "检测到链接内部含有空格（已转义为 %20）；请留意是否为复制残缺或刻意分段绕过拦截。".into(),
            source: "local".into(),
        });
    }

    // Split authority and path/query
    let without_frag = cleaned_after.split('#').next().unwrap_or(&cleaned_after);
    let split_idx = without_frag
        .find(['/', '?'])
        .unwrap_or(without_frag.len());
    let authority = &without_frag[..split_idx];
    let path_and_query = if split_idx < without_frag.len() {
        &without_frag[split_idx..]
    } else {
        "/"
    };
    out.path_preview = path_and_query.chars().take(180).collect();

    if authority.is_empty() {
        out.findings.push(InspectorFinding {
            severity: "danger".into(),
            title: "无效的网址格式".into(),
            detail: "未能解析出目标服务器域名，请核对链接是否完整。".into(),
            source: "local".into(),
        });
        return out;
    }

    // Check `@` credential spoofing in authority
    let host_port = if let Some((_user, right)) = authority.rsplit_once('@') {
        out.has_credentials = true;
        out.findings.push(InspectorFinding {
            severity: "danger".into(),
            title: "检测到「@」障眼法伪装链接".into(),
            detail: format!(
                "网址中包含“@”符号，浏览器会忽略“@”前面的假域名，实际访问的是后面的「{right}」，这是非常典型的钓鱼伪装手法！"
            ),
            source: "local".into(),
        });
        right
    } else {
        authority
    };

    // Extract host & optional port (handle IPv6 [::1]:8080)
    let (host_raw, port_opt) = if host_port.starts_with('[') {
        if let Some(end_bracket) = host_port.find(']') {
            let h = &host_port[1..end_bracket];
            let rest = &host_port[end_bracket + 1..];
            let p = rest.strip_prefix(':').and_then(|s| s.parse::<u16>().ok());
            (h, p)
        } else {
            (host_port, None)
        }
    } else if let Some((h, p_str)) = host_port.rsplit_once(':') {
        if let Ok(p) = p_str.parse::<u16>() {
            (h, Some(p))
        } else {
            (host_port, None)
        }
    } else {
        (host_port, None)
    };

    let host_lower = host_raw.trim().to_ascii_lowercase();
    if host_lower.is_empty() {
        out.findings.push(InspectorFinding {
            severity: "danger".into(),
            title: "无效的目标域名".into(),
            detail: "未能提取出有效域名或 IP 地址。".into(),
            source: "local".into(),
        });
        return out;
    }

    out.host = host_lower.clone();
    out.port = port_opt;
    out.registrable_domain = extract_registrable_domain(&host_lower);

    // Check IP literal & private/local address
    if let Ok(ip) = host_lower.parse::<IpAddr>() {
        out.is_ip_literal = true;
        if is_private_or_local_ip(ip) {
            out.is_private_or_local = true;
            out.findings.push(InspectorFinding {
                severity: "warn".into(),
                title: "指向本机或局域网内网地址".into(),
                detail: format!(
                    "目标地址 {ip} 属于本机/局域网私有 IP，外网云端无法访问，且陌生人发来内网链接可能试图探测你的路由器或本地端口。"
                ),
                source: "local".into(),
            });
        } else {
            out.findings.push(InspectorFinding {
                severity: "warn".into(),
                title: "直接使用裸 IP 地址而非域名".into(),
                detail: format!(
                    "正规网站极少直接发裸 IP（{ip}）给用户，裸 IP 链接常见于临时恶意服务器、木马下载或内网探测。"
                ),
                source: "local".into(),
            });
        }
    } else if is_local_hostname(&host_lower) {
        out.is_private_or_local = true;
        out.findings.push(InspectorFinding {
            severity: "warn".into(),
            title: "本地或无效域名".into(),
            detail: format!("「{host_lower}」不是有效的公网域名，云端扫描服务无法访问。"),
            source: "local".into(),
        });
    }

    out.valid_http_url = !out.host.is_empty() && !out.is_private_or_local;

    // 1. Known IP-grabber domains
    if let Some(matched) = domain_matches_list(&host_lower, IP_GRABBER_DOMAINS) {
        out.is_ip_grabber = true;
        out.findings.push(InspectorFinding {
            severity: "danger".into(),
            title: format!("高危：已知抓 IP / 追踪诱饵站（{matched}）"),
            detail: "该域名专门用于记录点击者的公网 IP、地理位置与设备指纹，一旦在本机直接打开就会立刻暴露你的真实 IP，切勿点击！".into(),
            source: "local".into(),
        });
    }

    // 2. Request-capture / webhook / tunnel debugging tools (e.g. webhook.site!)
    if let Some(matched) = domain_matches_list(&host_lower, REQUEST_LOGGER_DOMAINS) {
        out.is_request_logger = true;
        out.findings.push(InspectorFinding {
            severity: "danger".into(),
            title: format!("高危：请求捕获 / 抓 IP 工具站（{matched}）"),
            detail: "该站点本身是合法的程序员接口调试或内网穿透工具，因此普通杀毒引擎与浏览器安全检查通常不会报毒；但只要你点开链接，发链接者后台就会立即记录你的公网 IP、浏览器与系统信息！".into(),
            source: "local".into(),
        });
    }

    // 3. URL Shorteners
    if let Some(matched) = domain_matches_list(&host_lower, SHORTENER_DOMAINS) {
        out.is_shortener = true;
        out.findings.push(InspectorFinding {
            severity: "warn".into(),
            title: format!("短链接跳转（{matched}）"),
            detail: "短链接隐藏了最终目的地，可能背后藏着钓鱼网站或抓 IP 站；建议等待下方云端展开真实跳转地址后再做判断。".into(),
            source: "local".into(),
        });
    }

    // 4. Punycode / Homograph IDN check
    if host_lower.contains("xn--") || !host_raw.is_ascii() {
        out.has_punycode = true;
        out.findings.push(InspectorFinding {
            severity: "warn".into(),
            title: "检测到国际编码 / 同形异义字符域名".into(),
            detail: "域名包含非 ASCII 字符或 Punycode（xn--），钓鱼攻击常用形似拉丁字母的字符仿冒知名官网，请仔细核对真实主域名。".into(),
            source: "local".into(),
        });
    }

    // 5. Brand impersonation in subdomain or lookalike domain
    if !out.is_ip_literal && !out.is_private_or_local {
        let reg = out.registrable_domain.as_str();
        for &(brand, official_domains) in BRAND_IMPERSONATION_RULES {
            let is_official = official_domains
                .iter()
                .any(|&d| reg == d || host_lower.ends_with(&format!(".{d}")));
            if !is_official && host_lower.contains(brand) {
                // Only flag when combined with auth/verify/login/security/pay/account OR subdomain looks like `brand.com.evil.xyz`
                let low_path = path_and_query.to_ascii_lowercase();
                let suspicious_ctx = host_lower.contains(&format!("{brand}.com"))
                    || host_lower.contains(&format!("{brand}-"))
                    || host_lower.contains(&format!("-{brand}"))
                    || low_path.contains("login")
                    || low_path.contains("signin")
                    || low_path.contains("verify")
                    || low_path.contains("account")
                    || low_path.contains("password")
                    || low_path.contains("wallet");
                if suspicious_ctx {
                    out.findings.push(InspectorFinding {
                        severity: "danger".into(),
                        title: format!("疑似仿冒「{brand}」的钓鱼域名"),
                        detail: format!(
                            "网址中出现品牌名「{brand}」，但实际主域名是「{reg}」，并非官方域名，极可能是仿冒登录钓鱼页！"
                        ),
                        source: "local".into(),
                    });
                    break;
                }
            }
        }
    }

    // 6. Direct high-risk executable / script download URL
    let path_only = path_and_query
        .split('?')
        .next()
        .unwrap_or(path_and_query)
        .to_ascii_lowercase();
    if let Some(ext) = EXEC_DOWNLOAD_EXTS.iter().find(|&&e| path_only.ends_with(e)) {
        out.has_executable_ext = true;
        out.findings.push(InspectorFinding {
            severity: "warn".into(),
            title: format!("链接直接指向高危文件下载（{ext}）"),
            detail: "该网址末尾指向可执行程序、脚本、光盘镜像或含宏文档，切勿直接下载并双击运行。".into(),
            source: "local".into(),
        });
    }

    // 7. Non-standard port
    if let Some(p) = port_opt {
        if p != 80 && p != 443 {
            out.findings.push(InspectorFinding {
                severity: "warn".into(),
                title: format!("使用非常规端口（:{p}）"),
                detail: "正常网站几乎都使用 80/443 端口，非常规端口常见于临时自建服务、木马控制端或内网穿透。".into(),
                source: "local".into(),
            });
        }
    }

    // 8. High-risk TLD
    if HIGH_RISK_TLDS.iter().any(|&tld| host_lower.ends_with(tld)) {
        out.findings.push(InspectorFinding {
            severity: "warn".into(),
            title: "域名使用高风险/常被滥用后缀".into(),
            detail: format!("主域名「{}」属于历史上被钓鱼/诈骗滥用比例较高的免费或特殊后缀，请格外谨慎。", out.registrable_domain),
            source: "local".into(),
        });
    }

    // 9. Plain HTTP
    if scheme == "http" && !out.is_private_or_local {
        out.findings.push(InspectorFinding {
            severity: "info".into(),
            title: "未启用 HTTPS 加密传输（明文 HTTP）".into(),
            detail: "该链接使用不加密的 http://，传输内容容易被窃听或篡改，切勿在上面输入账号密码。".into(),
            source: "local".into(),
        });
    }

    out
}

// ---------------------------------------------------------------------------
// Chinese Translation Helpers (Country Codes, Categories, Timestamps)
// ---------------------------------------------------------------------------

pub fn translate_country_code(code: &str) -> String {
    match code.trim().to_ascii_uppercase().as_str() {
        "CN" => "中国",
        "HK" => "中国香港",
        "MO" => "中国澳门",
        "TW" => "中国台湾",
        "US" => "美国",
        "DE" => "德国",
        "JP" => "日本",
        "SG" => "新加坡",
        "GB" | "UK" => "英国",
        "FR" => "法国",
        "NL" => "荷兰",
        "RU" => "俄罗斯",
        "KR" => "韩国",
        "CA" => "加拿大",
        "AU" => "澳大利亚",
        "IN" => "印度",
        "BR" => "巴西",
        "IE" => "爱尔兰",
        "FI" => "芬兰",
        "SE" => "瑞典",
        "NO" => "挪威",
        "DK" => "丹麦",
        "CH" => "瑞士",
        "AT" => "奥地利",
        "BE" => "比利时",
        "IT" => "意大利",
        "ES" => "西班牙",
        "PT" => "葡萄牙",
        "PL" => "波兰",
        "CZ" => "捷克",
        "UA" => "乌克兰",
        "RO" => "罗马尼亚",
        "BG" => "保加利亚",
        "TR" => "土耳其",
        "VN" => "越南",
        "TH" => "泰国",
        "MY" => "马来西亚",
        "ID" => "印度尼西亚",
        "PH" => "菲律宾",
        "AE" => "阿联酋",
        "IL" => "以色列",
        "MX" => "墨西哥",
        "ZA" => "南非",
        "NZ" => "新西兰",
        other if !other.is_empty() => other,
        _ => "未知地区",
    }
    .to_string()
}

pub fn translate_threat_term(raw: &str) -> String {
    let low = raw.trim().to_ascii_lowercase();
    if low.is_empty() {
        return "未知".into();
    }
    if low.contains("phish") {
        "钓鱼诈骗".into()
    } else if low.contains("malware") || low.contains("trojan") || low.contains("ransom") {
        "恶意木马".into()
    } else if low.contains("malicious") {
        "高危恶意".into()
    } else if low.contains("scam") || low.contains("fraud") {
        "虚假诈骗".into()
    } else if low.contains("suspicious") || low.contains("risky") {
        "可疑风险".into()
    } else if low.contains("spam") {
        "垃圾推广".into()
    } else if low.contains("crypto") || low.contains("miner") {
        "挖矿脚本".into()
    } else if low.contains("social") {
        "社工诱导".into()
    } else if low.contains("defacement") {
        "网页篡改".into()
    } else if low.contains("botnet") || low.contains("c2") || low.contains("command") {
        "僵尸网络/远控".into()
    } else if low.contains("harmless") || low.contains("clean") {
        "未见异常".into()
    } else if low.contains("undetected") || low.contains("unrated") {
        "未检出".into()
    } else {
        raw.trim().to_string()
    }
}

fn format_unix_ts_local(ts: i64) -> Option<String> {
    DateTime::<Utc>::from_timestamp(ts, 0)
        .map(|dt| dt.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
}

// ---------------------------------------------------------------------------
// Native WinHTTP Client (Strictly HTTPS-443 Allowlisted to urlscan.io & VT)
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod cloud_http {
    use std::ffi::c_void;

    use crate::core::error::{AppError, AppResult};
    use crate::core::updater::current_app_version;
    use crate::core::win_util::to_wide;
    use windows::core::PCWSTR;
    use windows::Win32::Networking::WinHttp::{
        WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen,
        WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData,
        WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
        WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE,
        WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    };

    use super::{URLSCAN_HOST, VT_HOST};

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

    pub fn request_https(
        host: &str,
        method: &str,
        path: &str,
        headers: &str,
        body: Option<&[u8]>,
        max_bytes: usize,
        timeout_ms: i32,
    ) -> AppResult<(u16, Vec<u8>)> {
        // Hard security allowlist: ONLY urlscan.io and www.virustotal.com may ever be contacted.
        if host != URLSCAN_HOST && host != VT_HOST {
            return Err(AppError::InvalidInput(
                "安全拦截：禁止向非白名单域名发起云端查验请求".into(),
            ));
        }

        let ua_w = to_wide(&format!("WinDeck/{}", current_app_version()));
        let raw_sess = unsafe {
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
        if raw_sess.is_null() {
            return Err(AppError::System("无法初始化 Windows 网络组件 (WinHTTP)".into()));
        }
        let h_session = HandleGuard(raw_sess);
        unsafe {
            let _ = WinHttpSetTimeouts(h_session.0, 8_000, 8_000, 10_000, timeout_ms);
        }

        let host_w = to_wide(host);
        let raw_conn = unsafe { WinHttpConnect(h_session.0, PCWSTR(host_w.as_ptr()), 443, 0) };
        if raw_conn.is_null() {
            return Err(AppError::System(format!(
                "无法连接 {host}，请检查网络或代理设置"
            )));
        }
        let h_conn = HandleGuard(raw_conn);

        let verb_w = to_wide(method);
        let path_w = to_wide(path);
        let raw_req = unsafe {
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
        if raw_req.is_null() {
            return Err(AppError::System(format!("创建 {host} HTTPS 请求失败")));
        }
        let h_req = HandleGuard(raw_req);

        // Disable automatic redirects so captive portals cannot steal API keys.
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

        let body_slice = body.unwrap_or(&[]);
        let body_len = body_slice.len() as u32;
        let opt_ptr = if body_len > 0 {
            Some(body_slice.as_ptr().cast::<c_void>())
        } else {
            None
        };

        unsafe {
            WinHttpSendRequest(h_req.0, None, opt_ptr, body_len, body_len, 0).map_err(|e| {
                AppError::System(format!(
                    "连接 {host} 失败（请检查网络或系统代理，错误码 {}）",
                    e.code().0 as u32 & 0xFFFF
                ))
            })?;
            WinHttpReceiveResponse(h_req.0, std::ptr::null_mut()).map_err(|e| {
                AppError::System(format!(
                    "等待 {host} 响应超时或断开（错误码 {}）",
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
            .map_err(|e| AppError::System(format!("读取 {host} 状态码失败: {e}")))?;
        }

        let mut out = Vec::new();
        loop {
            let mut avail: u32 = 0;
            unsafe {
                WinHttpQueryDataAvailable(h_req.0, &mut avail)
                    .map_err(|e| AppError::System(format!("读取 {host} 响应失败: {e}")))?;
            }
            if avail == 0 {
                break;
            }
            let remaining = max_bytes.saturating_sub(out.len());
            if remaining == 0 {
                return Err(AppError::System(format!(
                    "{host} 返回内容超出安全上限 ({} KB)",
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
                .map_err(|e| AppError::System(format!("接收 {host} 数据失败: {e}")))?;
            }
            if read_bytes == 0 {
                break;
            }
            out.extend_from_slice(&chunk[..read_bytes as usize]);
        }

        Ok((status_code as u16, out))
    }
}

// ---------------------------------------------------------------------------
// Key Connectivity Test (Explicit User Action Only)
// ---------------------------------------------------------------------------

pub fn test_inspector_keys(store: &Store) -> InspectorKeyTestResult {
    let secrets = load_secrets(store);
    let mut res = InspectorKeyTestResult::default();

    #[cfg(windows)]
    {
        if secrets.urlscan_key.is_empty() {
            res.urlscan_ok = None;
            res.urlscan_message = "未配置密钥（可选）".into();
        } else {
            let hdrs = format!("API-Key: {}\r\nAccept: application/json\r\n", secrets.urlscan_key);
            match cloud_http::request_https(
                URLSCAN_HOST,
                "GET",
                "/user/quotas/",
                &hdrs,
                None,
                128 * 1024,
                10_000,
            ) {
                Ok((200, body)) => {
                    res.urlscan_ok = Some(true);
                    let remaining = serde_json::from_slice::<Value>(&body)
                        .ok()
                        .and_then(|v| {
                            v.pointer("/limits/unlisted/day/remaining")
                                .and_then(Value::as_i64)
                        });
                    res.urlscan_message = match remaining {
                        Some(rem) => format!("连接正常 · 今日剩余不公开扫描额度约 {rem} 次"),
                        None => "连接正常 · 密钥有效".into(),
                    };
                }
                Ok((401 | 403, _)) => {
                    res.urlscan_ok = Some(false);
                    res.urlscan_message = "密钥无效或已停用（HTTP 401/403）".into();
                }
                Ok((429, _)) => {
                    res.urlscan_ok = Some(false);
                    res.urlscan_message = "触发频率限制（HTTP 429），请稍后再试".into();
                }
                Ok((code, _)) => {
                    res.urlscan_ok = Some(false);
                    res.urlscan_message = format!("服务返回异常状态码 HTTP {code}");
                }
                Err(e) => {
                    res.urlscan_ok = Some(false);
                    res.urlscan_message = e.to_string();
                }
            }
        }

        if secrets.virustotal_key.is_empty() {
            res.virustotal_ok = None;
            res.virustotal_message = "未配置密钥（可选）".into();
        } else {
            let hdrs = format!("x-apikey: {}\r\nAccept: application/json\r\n", secrets.virustotal_key);
            match cloud_http::request_https(
                VT_HOST,
                "GET",
                "/api/v3/domains/example.com",
                &hdrs,
                None,
                256 * 1024,
                10_000,
            ) {
                Ok((200, _)) => {
                    res.virustotal_ok = Some(true);
                    res.virustotal_message = "连接正常 · 90+ 杀毒引擎接口就绪".into();
                }
                Ok((401 | 403, _)) => {
                    res.virustotal_ok = Some(false);
                    res.virustotal_message = "密钥无效或无权限（HTTP 401/403）".into();
                }
                Ok((429, _)) => {
                    res.virustotal_ok = Some(false);
                    res.virustotal_message = "免费接口每分钟限 4 次，请 1 分钟后再试（HTTP 429）".into();
                }
                Ok((code, _)) => {
                    res.virustotal_ok = Some(false);
                    res.virustotal_message = format!("服务返回异常状态码 HTTP {code}");
                }
                Err(e) => {
                    res.virustotal_ok = Some(false);
                    res.virustotal_message = e.to_string();
                }
            }
        }
    }

    #[cfg(not(windows))]
    {
        let _ = secrets;
        res.urlscan_message = "非 Windows 环境不支持 WinHTTP 探测".into();
        res.virustotal_message = "非 Windows 环境不支持 WinHTTP 探测".into();
    }

    res
}

// ---------------------------------------------------------------------------
// urlscan.io Cloud Engine & JSON Parser
// ---------------------------------------------------------------------------

fn is_safe_uuid_token(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() || b == b'-')
}

fn is_safe_vt_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 256
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'='))
}

pub fn parse_urlscan_result_json(
    body: &[u8],
    scan_id: &str,
    visibility: &str,
) -> AppResult<UrlscanCloudReport> {
    let v: Value = serde_json::from_slice(body)
        .map_err(|e| AppError::System(format!("解析 urlscan.io 返回 JSON 失败: {e}")))?;

    let str_at = |ptr: &str| -> Option<String> {
        v.pointer(ptr)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let u32_at = |ptr: &str| -> u32 {
        v.pointer(ptr).and_then(Value::as_u64).unwrap_or(0) as u32
    };

    let task_url = str_at("/task/url");
    let final_url = str_at("/page/url").or_else(|| task_url.clone());
    let final_domain = str_at("/page/domain").or_else(|| str_at("/task/domain"));
    let page_title = str_at("/page/title");
    let http_status = v
        .pointer("/page/status")
        .and_then(|val| {
            val.as_u64()
                .or_else(|| val.as_str().and_then(|s| s.parse::<u64>().ok()))
        })
        .map(|n| n as u16);
    let server_ip = str_at("/page/ip");
    let server_country_code = str_at("/page/country");
    let server_country_zh = server_country_code
        .as_deref()
        .map(translate_country_code);
    let server_city = str_at("/page/city");
    let asn_name = str_at("/page/asnname");
    let tls_issuer = str_at("/page/tlsIssuer");
    let tls_age_days = v.pointer("/page/tlsAgeDays").and_then(Value::as_i64);
    let scanned_from = str_at("/task/method")
        .or_else(|| str_at("/meta/processors/geoip/data/0/geoip/country"))
        .or_else(|| str_at("/task/source"));

    let unique_ips = u32_at("/stats/uniqIPs");
    let unique_countries = u32_at("/stats/uniqCountries");
    let unique_domains = v
        .pointer("/lists/domains")
        .and_then(Value::as_array)
        .map(|a| a.len() as u32)
        .unwrap_or(0);
    let requests_count = v
        .pointer("/data/requests")
        .and_then(Value::as_array)
        .map(|a| a.len() as u32)
        .unwrap_or_else(|| u32_at("/stats/requests"));

    // Extract redirect chain from initial task URL -> intermediate redirects -> final page URL
    let mut redirect_chain: Vec<String> = Vec::new();
    if let Some(ref u) = task_url {
        redirect_chain.push(u.clone());
    }
    if let Some(reqs) = v.pointer("/data/requests").and_then(Value::as_array) {
        for req in reqs.iter().take(12) {
            if let Some(redir_url) = req.pointer("/request/request/url").and_then(Value::as_str) {
                if req.pointer("/request/redirectResponse").is_some()
                    && !redirect_chain.iter().any(|x| x == redir_url)
                {
                    redirect_chain.push(redir_url.to_string());
                }
            }
        }
    }
    if let Some(ref fu) = final_url {
        if redirect_chain.last().map(String::as_str) != Some(fu.as_str()) {
            redirect_chain.push(fu.clone());
        }
    }

    let overall_score = v
        .pointer("/verdicts/overall/score")
        .and_then(Value::as_i64)
        .unwrap_or(0) as i32;
    let overall_malicious = v
        .pointer("/verdicts/overall/malicious")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || v.pointer("/verdicts/urlscan/malicious")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        || v.pointer("/verdicts/engines/malicious")
            .and_then(Value::as_bool)
            .unwrap_or(false);

    let mut categories_zh: Vec<String> = Vec::new();
    if let Some(cats) = v
        .pointer("/verdicts/overall/categories")
        .and_then(Value::as_array)
    {
        for c in cats {
            if let Some(s) = c.as_str() {
                let zh = translate_threat_term(s);
                if !categories_zh.contains(&zh) {
                    categories_zh.push(zh);
                }
            }
        }
    }
    let brands: Vec<String> = v
        .pointer("/verdicts/overall/brands")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|b| {
                    b.as_str()
                        .map(str::to_string)
                        .or_else(|| b.get("name").and_then(Value::as_str).map(str::to_string))
                })
                .collect()
        })
        .unwrap_or_default();

    let loc_desc = match (&server_country_zh, &asn_name) {
        (Some(c), Some(a)) => format!("{c}（{a}）"),
        (Some(c), None) => c.clone(),
        (None, Some(a)) => a.clone(),
        (None, None) => "未知机房".to_string(),
    };
    let domain_show = final_domain.as_deref().unwrap_or("未知域名");
    let summary_zh = if overall_malicious || overall_score >= 50 {
        let cat = if categories_zh.is_empty() {
            "恶意/钓鱼风险".to_string()
        } else {
            categories_zh.join("、")
        };
        format!("urlscan.io 判定高危（{cat}，风险分 {overall_score}），最终访问 {domain_show}，服务器位于 {loc_desc}。")
    } else if overall_score > 0 {
        format!("urlscan.io 提示轻度可疑（风险分 {overall_score}），最终访问 {domain_show}，共发起 {requests_count} 次请求，服务器位于 {loc_desc}。")
    } else {
        format!("urlscan.io 云端未见明确恶意定性，最终落地域名 {domain_show}，发起 {requests_count} 次请求（涉及 {unique_ips} 个 IP），服务器位于 {loc_desc}。")
    };

    let report_url = if is_safe_uuid_token(scan_id) {
        Some(format!("https://urlscan.io/result/{scan_id}/"))
    } else {
        None
    };

    Ok(UrlscanCloudReport {
        status: "ok".into(),
        message: "云端扫描完成".into(),
        scan_id: Some(scan_id.to_string()),
        visibility: Some(visibility.to_string()),
        report_url,
        scanned_from,
        final_url,
        final_domain,
        page_title,
        http_status,
        server_ip,
        server_country_code,
        server_country_zh,
        server_city,
        asn_name,
        tls_issuer,
        tls_age_days,
        requests_count,
        unique_ips,
        unique_countries,
        unique_domains,
        redirect_chain,
        overall_score,
        malicious: overall_malicious,
        categories_zh,
        brands,
        screenshot_data_url: None,
        summary_zh,
    })
}

#[cfg(windows)]
fn query_urlscan_cloud(url: &str, api_key: &str, visibility: &str) -> UrlscanCloudReport {
    if api_key.trim().is_empty() {
        return UrlscanCloudReport {
            status: "skipped".into(),
            message: "未配置 urlscan.io 免费 API Key，已跳过云端打开与网页截图".into(),
            ..Default::default()
        };
    }

    let vis = normalize_visibility(visibility);
    let payload = json!({
        "url": url,
        "visibility": vis,
    });
    let body_bytes = match serde_json::to_vec(&payload) {
        Ok(b) => b,
        Err(e) => {
            return UrlscanCloudReport {
                status: "error".into(),
                message: format!("构造 urlscan.io 请求失败: {e}"),
                ..Default::default()
            };
        }
    };

    let submit_hdrs = format!(
        "API-Key: {api_key}\r\nContent-Type: application/json\r\nAccept: application/json\r\n"
    );
    let (status, resp_bytes) = match cloud_http::request_https(
        URLSCAN_HOST,
        "POST",
        "/api/v1/scan/",
        &submit_hdrs,
        Some(&body_bytes),
        256 * 1024,
        15_000,
    ) {
        Ok(r) => r,
        Err(e) => {
            return UrlscanCloudReport {
                status: "error".into(),
                message: e.to_string(),
                ..Default::default()
            };
        }
    };

    if status == 401 || status == 403 {
        return UrlscanCloudReport {
            status: "error".into(),
            message: "urlscan.io API Key 无效或已失效，请在上方密钥设置中重新核对".into(),
            ..Default::default()
        };
    }
    if status == 429 {
        return UrlscanCloudReport {
            status: "error".into(),
            message: "urlscan.io 触发频率/每日配额限制（HTTP 429），请稍后再试".into(),
            ..Default::default()
        };
    }
    if status != 200 {
        let server_msg = serde_json::from_slice::<Value>(&resp_bytes)
            .ok()
            .and_then(|v| {
                v.get("description")
                    .or_else(|| v.get("message"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default();
        let zh_hint = if server_msg.to_ascii_lowercase().contains("prevented")
            || server_msg.to_ascii_lowercase().contains("blocked")
        {
            "该网址被 urlscan.io 拒绝扫描（可能是内网地址、不存在的域名，或站方受防扫描限制）"
                .to_string()
        } else if server_msg.to_ascii_lowercase().contains("dns")
            || server_msg.to_ascii_lowercase().contains("resolve")
        {
            "urlscan.io 云端无法解析该域名（域名可能已失效或拼写错误）".to_string()
        } else if !server_msg.is_empty() {
            format!("urlscan.io 提交失败（HTTP {status}：{server_msg}）")
        } else {
            format!("urlscan.io 提交失败（HTTP {status}）")
        };
        return UrlscanCloudReport {
            status: "error".into(),
            message: zh_hint,
            ..Default::default()
        };
    }

    let parsed_submit: Value = match serde_json::from_slice(&resp_bytes) {
        Ok(v) => v,
        Err(e) => {
            return UrlscanCloudReport {
                status: "error".into(),
                message: format!("解析 urlscan.io 提交响应失败: {e}"),
                ..Default::default()
            };
        }
    };
    let uuid = parsed_submit
        .get("uuid")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if !is_safe_uuid_token(&uuid) {
        return UrlscanCloudReport {
            status: "error".into(),
            message: "urlscan.io 未返回合法扫描编号".into(),
            ..Default::default()
        };
    }

    emit_progress(
        "urlscan_polling",
        "urlscan.io 云端浏览器正在打开网页并拍截图…（通常 5–15 秒）",
        45,
    );

    if sleep_cancellable(3_500) {
        return UrlscanCloudReport {
            status: "cancelled".into(),
            message: "已取消云端查验".into(),
            scan_id: Some(uuid),
            ..Default::default()
        };
    }

    let result_path = format!("/api/v1/result/{uuid}/");
    let poll_hdrs = format!("API-Key: {api_key}\r\nAccept: application/json\r\n");
    let poll_deadline = Instant::now() + Duration::from_secs(34);
    let mut result_body: Option<Vec<u8>> = None;

    while Instant::now() < poll_deadline {
        if is_cancelled() {
            return UrlscanCloudReport {
                status: "cancelled".into(),
                message: "已取消云端查验".into(),
                scan_id: Some(uuid),
                ..Default::default()
            };
        }
        match cloud_http::request_https(
            URLSCAN_HOST,
            "GET",
            &result_path,
            &poll_hdrs,
            None,
            MAX_JSON_BYTES,
            15_000,
        ) {
            Ok((200, body)) => {
                result_body = Some(body);
                break;
            }
            Ok((404, _)) => {
                if sleep_cancellable(2_500) {
                    return UrlscanCloudReport {
                        status: "cancelled".into(),
                        message: "已取消云端查验".into(),
                        scan_id: Some(uuid),
                        ..Default::default()
                    };
                }
            }
            Ok((410, _)) => {
                return UrlscanCloudReport {
                    status: "error".into(),
                    message: "urlscan.io 扫描记录已过期或被移除（HTTP 410）".into(),
                    scan_id: Some(uuid),
                    ..Default::default()
                };
            }
            Ok((code, _)) => {
                return UrlscanCloudReport {
                    status: "error".into(),
                    message: format!("拉取 urlscan.io 结果失败（HTTP {code}）"),
                    scan_id: Some(uuid.clone()),
                    report_url: Some(format!("https://urlscan.io/result/{uuid}/")),
                    ..Default::default()
                };
            }
            Err(e) => {
                return UrlscanCloudReport {
                    status: "error".into(),
                    message: e.to_string(),
                    scan_id: Some(uuid.clone()),
                    report_url: Some(format!("https://urlscan.io/result/{uuid}/")),
                    ..Default::default()
                };
            }
        }
    }

    let Some(body) = result_body else {
        return UrlscanCloudReport {
            status: "timeout".into(),
            message: "urlscan.io 云端渲染耗时较长，可点击下方链接直接查看完整报告".into(),
            scan_id: Some(uuid.clone()),
            visibility: Some(vis),
            report_url: Some(format!("https://urlscan.io/result/{uuid}/")),
            ..Default::default()
        };
    };

    let mut report = match parse_urlscan_result_json(&body, &uuid, &vis) {
        Ok(r) => r,
        Err(e) => {
            return UrlscanCloudReport {
                status: "error".into(),
                message: e.to_string(),
                scan_id: Some(uuid.clone()),
                report_url: Some(format!("https://urlscan.io/result/{uuid}/")),
                ..Default::default()
            };
        }
    };

    // Fetch rendered PNG screenshot directly from urlscan.io (verified PNG header, base64 embedded)
    if !is_cancelled() {
        emit_progress("screenshot", "正在拉取云端网页实拍截图…", 82);
        let shot_path = format!("/screenshots/{uuid}.png");
        let shot_hdrs = format!("API-Key: {api_key}\r\nAccept: image/png\r\n");
        for attempt in 0..2 {
            if let Ok((200, png)) = cloud_http::request_https(
                URLSCAN_HOST,
                "GET",
                &shot_path,
                &shot_hdrs,
                None,
                MAX_SCREENSHOT_BYTES,
                15_000,
            ) {
                if png.len() >= 16 && png.starts_with(b"\x89PNG\r\n\x1a\n") {
                    report.screenshot_data_url =
                        Some(format!("data:image/png;base64,{}", base64_encode(&png)));
                    break;
                }
            }
            if attempt == 0 {
                if sleep_cancellable(1_200) {
                    break;
                }
            }
        }
    }

    report
}

// ---------------------------------------------------------------------------
// VirusTotal v3 Cloud Engine & JSON Parser
// ---------------------------------------------------------------------------

pub fn parse_virustotal_json(
    body: &[u8],
    cached_hit: bool,
    report_url: Option<String>,
) -> AppResult<VirusTotalCloudReport> {
    let v: Value = serde_json::from_slice(body)
        .map_err(|e| AppError::System(format!("解析 VirusTotal 返回 JSON 失败: {e}")))?;

    let attrs = v
        .pointer("/data/attributes")
        .ok_or_else(|| AppError::System("VirusTotal 返回结构缺少 attributes 字段".into()))?;

    // Supports both `/api/v3/urls/{id}` / `/api/v3/files/{sha256}` (`last_analysis_stats`)
    // AND `/api/v3/analyses/{id}` (`stats`).
    let stats = attrs
        .get("last_analysis_stats")
        .or_else(|| attrs.get("stats"));
    let u32_stat = |k: &str| -> u32 {
        stats
            .and_then(|s| s.get(k))
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32
    };

    let malicious = u32_stat("malicious");
    let suspicious = u32_stat("suspicious");
    let harmless = u32_stat("harmless");
    let undetected = u32_stat("undetected");
    let timeout = u32_stat("timeout");
    let total_engines = malicious + suspicious + harmless + undetected + timeout;

    let results_obj = attrs
        .get("last_analysis_results")
        .or_else(|| attrs.get("results"))
        .and_then(Value::as_object);

    let mut flagged_engines: Vec<VtEngineHit> = Vec::new();
    if let Some(map) = results_obj {
        for (engine_name, val) in map {
            let cat = val
                .get("category")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if cat == "malicious" || cat == "suspicious" {
                let raw_res = val
                    .get("result")
                    .and_then(Value::as_str)
                    .unwrap_or(cat)
                    .trim();
                flagged_engines.push(VtEngineHit {
                    engine: engine_name.clone(),
                    category: cat.to_string(),
                    category_zh: translate_threat_term(cat),
                    result_raw: raw_res.to_string(),
                    result_zh: translate_threat_term(raw_res),
                });
            }
        }
    }
    flagged_engines.sort_by(|a, b| {
        let rank = |c: &str| if c == "malicious" { 0 } else { 1 };
        rank(&a.category)
            .cmp(&rank(&b.category))
            .then_with(|| a.engine.cmp(&b.engine))
    });
    if flagged_engines.len() > 24 {
        flagged_engines.truncate(24);
    }

    let reputation = attrs.get("reputation").and_then(Value::as_i64);
    let final_url = attrs
        .get("last_final_url")
        .or_else(|| v.pointer("/meta/url_info/url"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let page_title = attrs
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let threat_label = attrs
        .pointer("/popular_threat_classification/suggested_threat_label")
        .and_then(Value::as_str)
        .map(str::to_string);
    let last_analysis_date = attrs
        .get("last_analysis_date")
        .or_else(|| attrs.get("date"))
        .and_then(Value::as_i64)
        .and_then(format_unix_ts_local);

    let summary_zh = if malicious > 0 {
        format!(
            "VirusTotal 全球 {total_engines} 家安全引擎中，有 {malicious} 家判为恶意、{suspicious} 家判为可疑！"
        )
    } else if suspicious > 0 {
        format!(
            "VirusTotal 全球 {total_engines} 家安全引擎中，无明确报毒，但有 {suspicious} 家标记可疑，请谨慎核实。"
        )
    } else if total_engines > 0 {
        format!(
            "VirusTotal 全球 {total_engines} 家安全引擎均未检出恶意或钓鱼（安全 {harmless} / 未检出 {undetected}）。"
        )
    } else {
        "VirusTotal 返回结果暂无有效引擎计数。".into()
    };

    Ok(VirusTotalCloudReport {
        status: "ok".into(),
        message: if cached_hit {
            "命中云端分析缓存（极速返回）".into()
        } else {
            "云端实时查毒完成".into()
        },
        report_url,
        cached_hit,
        malicious,
        suspicious,
        harmless,
        undetected,
        timeout,
        total_engines,
        reputation,
        final_url,
        page_title,
        threat_label,
        last_analysis_date,
        flagged_engines,
        summary_zh,
    })
}

#[cfg(windows)]
fn query_virustotal_url_cloud(url: &str, api_key: &str, force_rescan: bool) -> VirusTotalCloudReport {
    if api_key.trim().is_empty() {
        return VirusTotalCloudReport {
            status: "skipped".into(),
            message: "未配置 VirusTotal 免费 API Key，已跳过全球 90+ 杀毒引擎复查".into(),
            ..Default::default()
        };
    }

    let url_id = base64url_encode_no_pad(url.as_bytes());
    let gui_url = format!("https://www.virustotal.com/gui/url/{url_id}");
    let auth_hdrs = format!("x-apikey: {api_key}\r\nAccept: application/json\r\n");

    // Step 1: Fast cached lookup first (saves API quota & returns in < 1s when available)
    if !force_rescan && is_safe_vt_id(&url_id) {
        let lookup_path = format!("/api/v3/urls/{url_id}");
        match cloud_http::request_https(
            VT_HOST,
            "GET",
            &lookup_path,
            &auth_hdrs,
            None,
            MAX_JSON_BYTES,
            15_000,
        ) {
            Ok((200, body)) => {
                if let Ok(rep) = parse_virustotal_json(&body, true, Some(gui_url.clone())) {
                    if rep.total_engines > 0 {
                        return rep;
                    }
                }
            }
            Ok((401 | 403, _)) => {
                return VirusTotalCloudReport {
                    status: "error".into(),
                    message: "VirusTotal API Key 无效或无权限，请在上方密钥设置中核对".into(),
                    ..Default::default()
                };
            }
            Ok((429, _)) => {
                return VirusTotalCloudReport {
                    status: "error".into(),
                    message: "VirusTotal 免费接口每分钟限 4 次（每日 500 次），请等待 1 分钟后再试".into(),
                    ..Default::default()
                };
            }
            Ok((404, _)) => {}
            Ok((code, _)) => {
                return VirusTotalCloudReport {
                    status: "error".into(),
                    message: format!("VirusTotal 查询失败（HTTP {code}）"),
                    ..Default::default()
                };
            }
            Err(e) => {
                return VirusTotalCloudReport {
                    status: "error".into(),
                    message: e.to_string(),
                    ..Default::default()
                };
            }
        }
    }

    if is_cancelled() {
        return VirusTotalCloudReport {
            status: "cancelled".into(),
            message: "已取消查验".into(),
            ..Default::default()
        };
    }

    // Step 2: Submit fresh URL analysis
    let form_body = format!("url={}", crate::core::win_util::encode_uri_component(url));
    let post_hdrs = format!(
        "x-apikey: {api_key}\r\nContent-Type: application/x-www-form-urlencoded\r\nAccept: application/json\r\n"
    );
    let (code, body) = match cloud_http::request_https(
        VT_HOST,
        "POST",
        "/api/v3/urls",
        &post_hdrs,
        Some(form_body.as_bytes()),
        256 * 1024,
        15_000,
    ) {
        Ok(r) => r,
        Err(e) => {
            return VirusTotalCloudReport {
                status: "error".into(),
                message: e.to_string(),
                ..Default::default()
            };
        }
    };

    if code == 401 || code == 403 {
        return VirusTotalCloudReport {
            status: "error".into(),
            message: "VirusTotal API Key 无效或已失效".into(),
            ..Default::default()
        };
    }
    if code == 429 {
        return VirusTotalCloudReport {
            status: "error".into(),
            message: "VirusTotal 免费接口触发限流（每分钟 4 次），请等待 1 分钟后再试".into(),
            ..Default::default()
        };
    }
    if code != 200 {
        return VirusTotalCloudReport {
            status: "error".into(),
            message: format!("提交 VirusTotal 扫描失败（HTTP {code}）"),
            ..Default::default()
        };
    }

    let analysis_id = serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|v| v.pointer("/data/id").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default();
    if !is_safe_vt_id(&analysis_id) {
        return VirusTotalCloudReport {
            status: "error".into(),
            message: "VirusTotal 未返回合法的分析任务 ID".into(),
            ..Default::default()
        };
    }

    // Step 3: Poll analysis status (respecting free tier rate limit — poll gently every 3.5s)
    let poll_path = format!("/api/v3/analyses/{analysis_id}");
    let deadline = Instant::now() + Duration::from_secs(26);
    if sleep_cancellable(2_500) {
        return VirusTotalCloudReport {
            status: "cancelled".into(),
            message: "已取消查验".into(),
            ..Default::default()
        };
    }

    while Instant::now() < deadline {
        if is_cancelled() {
            return VirusTotalCloudReport {
                status: "cancelled".into(),
                message: "已取消查验".into(),
                ..Default::default()
            };
        }
        match cloud_http::request_https(
            VT_HOST,
            "GET",
            &poll_path,
            &auth_hdrs,
            None,
            MAX_JSON_BYTES,
            15_000,
        ) {
            Ok((200, poll_body)) => {
                let status_str = serde_json::from_slice::<Value>(&poll_body)
                    .ok()
                    .and_then(|v| {
                        v.pointer("/data/attributes/status")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    })
                    .unwrap_or_default();
                if status_str == "completed" {
                    return match parse_virustotal_json(&poll_body, false, Some(gui_url.clone())) {
                        Ok(r) => r,
                        Err(e) => VirusTotalCloudReport {
                            status: "error".into(),
                            message: e.to_string(),
                            report_url: Some(gui_url),
                            ..Default::default()
                        },
                    };
                }
                if sleep_cancellable(3_500) {
                    return VirusTotalCloudReport {
                        status: "cancelled".into(),
                        message: "已取消查验".into(),
                        ..Default::default()
                    };
                }
            }
            Ok((429, _)) => {
                return VirusTotalCloudReport {
                    status: "timeout".into(),
                    message: "VirusTotal 任务已提交，但触发每分钟 4 次轮询限额；可稍后点查验或直接打开官网报告".into(),
                    report_url: Some(gui_url),
                    ..Default::default()
                };
            }
            Ok((c, _)) => {
                return VirusTotalCloudReport {
                    status: "error".into(),
                    message: format!("拉取 VirusTotal 结果失败（HTTP {c}）"),
                    report_url: Some(gui_url),
                    ..Default::default()
                };
            }
            Err(e) => {
                return VirusTotalCloudReport {
                    status: "error".into(),
                    message: e.to_string(),
                    report_url: Some(gui_url),
                    ..Default::default()
                };
            }
        }
    }

    VirusTotalCloudReport {
        status: "timeout".into(),
        message: "VirusTotal 云端仍在排队分析中，可点击下方链接直接查看最终结果".into(),
        report_url: Some(gui_url),
        ..Default::default()
    }
}

#[cfg(windows)]
fn query_virustotal_file_hash(sha256: &str, api_key: &str) -> VirusTotalCloudReport {
    if api_key.trim().is_empty() {
        return VirusTotalCloudReport {
            status: "skipped".into(),
            message: "未配置 VirusTotal 免费 API Key，已跳过云端指纹查毒".into(),
            ..Default::default()
        };
    }
    let clean = sha256.trim().to_ascii_lowercase();
    if clean.len() != 64 || !clean.bytes().all(|b| b.is_ascii_hexdigit()) {
        return VirusTotalCloudReport {
            status: "error".into(),
            message: "SHA-256 指纹格式异常".into(),
            ..Default::default()
        };
    }

    let gui_url = format!("https://www.virustotal.com/gui/file/{clean}");
    let path = format!("/api/v3/files/{clean}");
    let auth_hdrs = format!("x-apikey: {api_key}\r\nAccept: application/json\r\n");

    match cloud_http::request_https(
        VT_HOST,
        "GET",
        &path,
        &auth_hdrs,
        None,
        MAX_JSON_BYTES,
        15_000,
    ) {
        Ok((200, body)) => match parse_virustotal_json(&body, true, Some(gui_url.clone())) {
            Ok(mut rep) => {
                rep.message = "已通过 SHA-256 指纹命中全球杀毒库（原文件未上传）".into();
                rep
            }
            Err(e) => VirusTotalCloudReport {
                status: "error".into(),
                message: e.to_string(),
                report_url: Some(gui_url),
                ..Default::default()
            },
        },
        Ok((404, _)) => VirusTotalCloudReport {
            status: "not_found".into(),
            message: "VirusTotal 云端库尚未收录该文件指纹（原文件绝对未上传；请结合本地静态体检与 Windows 安全中心扫毒判断）".into(),
            summary_zh: "该文件很可能是全新或私密文件，全球云端样本库尚无记录（已严格保护隐私，未上传原文件）。".into(),
            ..Default::default()
        },
        Ok((401 | 403, _)) => VirusTotalCloudReport {
            status: "error".into(),
            message: "VirusTotal API Key 无效或无权限".into(),
            ..Default::default()
        },
        Ok((429, _)) => VirusTotalCloudReport {
            status: "error".into(),
            message: "VirusTotal 免费接口触发限流（每分钟 4 次），请等待 1 分钟后再试".into(),
            ..Default::default()
        },
        Ok((c, _)) => VirusTotalCloudReport {
            status: "error".into(),
            message: format!("VirusTotal 指纹查询失败（HTTP {c}）"),
            ..Default::default()
        },
        Err(e) => VirusTotalCloudReport {
            status: "error".into(),
            message: e.to_string(),
            ..Default::default()
        },
    }
}

// ---------------------------------------------------------------------------
// Unified Link Verdict Synthesizer (Offline + urlscan.io + VirusTotal)
// ---------------------------------------------------------------------------

pub fn synthesize_link_report(
    offline: UrlOfflineAnalysis,
    urlscan: UrlscanCloudReport,
    virustotal: VirusTotalCloudReport,
    elapsed_ms: u64,
) -> LinkInspectReport {
    let mut findings = offline.findings.clone();

    // Check final redirected URL from urlscan.io or VT against our offline IP-grabber/phishing rules!
    // This catches shorteners (e.g. bit.ly -> webhook.site / grabify.link) that hide IP-grabbers.
    let mut final_url_danger = false;
    let mut final_url_warn = false;
    let mut redirected_cross_domain = false;

    let candidate_final_url = urlscan
        .final_url
        .as_deref()
        .or(virustotal.final_url.as_deref());
    if let Some(fu) = candidate_final_url {
        let final_offline = analyze_url_offline(fu);
        if !offline.registrable_domain.is_empty()
            && !final_offline.registrable_domain.is_empty()
            && !offline
                .registrable_domain
                .eq_ignore_ascii_case(&final_offline.registrable_domain)
        {
            redirected_cross_domain = true;
            findings.push(InspectorFinding {
                severity: "warn".into(),
                title: format!(
                    "网页发生了跨域名跳转（{} → {}）",
                    offline.registrable_domain, final_offline.registrable_domain
                ),
                detail: format!("原始网址实际跳到了不同主域名「{}」，请确认是否与发送者所说一致。", final_offline.host),
                source: "urlscan".into(),
            });
        }
        for f in final_offline.findings {
            if f.severity == "danger" {
                final_url_danger = true;
                findings.push(InspectorFinding {
                    severity: "danger".into(),
                    title: format!("跳转终点命中高危规则：{}", f.title),
                    detail: f.detail,
                    source: "local".into(),
                });
            } else if f.severity == "warn"
                && !findings.iter().any(|x| x.title == f.title)
            {
                final_url_warn = true;
                findings.push(InspectorFinding {
                    severity: "warn".into(),
                    title: format!("跳转终点提示：{}", f.title),
                    detail: f.detail,
                    source: "local".into(),
                });
            }
        }
    }

    // Add urlscan.io findings
    if urlscan.status == "ok" {
        if urlscan.malicious || urlscan.overall_score >= 50 {
            findings.push(InspectorFinding {
                severity: "danger".into(),
                title: "urlscan.io 判定该网页存在高危恶意/钓鱼特征".into(),
                detail: urlscan.summary_zh.clone(),
                source: "urlscan".into(),
            });
        } else if urlscan.overall_score > 0 {
            findings.push(InspectorFinding {
                severity: "warn".into(),
                title: format!("urlscan.io 风险评分偏高（{} 分）", urlscan.overall_score),
                detail: urlscan.summary_zh.clone(),
                source: "urlscan".into(),
            });
        } else {
            findings.push(InspectorFinding {
                severity: "ok".into(),
                title: "urlscan.io 云端未见明确恶意定性".into(),
                detail: urlscan.summary_zh.clone(),
                source: "urlscan".into(),
            });
        }
    }

    // Add VirusTotal findings
    if virustotal.status == "ok" {
        if virustotal.malicious >= 2 || (virustotal.malicious >= 1 && virustotal.suspicious >= 2) {
            findings.push(InspectorFinding {
                severity: "danger".into(),
                title: format!(
                    "VirusTotal 有 {} 家杀毒/反钓鱼引擎报危！",
                    virustotal.malicious
                ),
                detail: virustotal.summary_zh.clone(),
                source: "virustotal".into(),
            });
        } else if virustotal.malicious == 1 || virustotal.suspicious > 0 {
            findings.push(InspectorFinding {
                severity: "warn".into(),
                title: format!(
                    "VirusTotal 存在少量引擎预警（恶意 {} / 可疑 {}）",
                    virustotal.malicious, virustotal.suspicious
                ),
                detail: virustotal.summary_zh.clone(),
                source: "virustotal".into(),
            });
        } else if virustotal.total_engines > 0 {
            findings.push(InspectorFinding {
                severity: "ok".into(),
                title: format!(
                    "VirusTotal {} 家安全引擎均未报毒",
                    virustotal.total_engines
                ),
                detail: virustotal.summary_zh.clone(),
                source: "virustotal".into(),
            });
        }
    }

    let local_danger = offline.findings.iter().any(|f| f.severity == "danger");
    let local_warn = offline.findings.iter().any(|f| f.severity == "warn");
    let urlscan_danger =
        urlscan.status == "ok" && (urlscan.malicious || urlscan.overall_score >= 50);
    let urlscan_warn = urlscan.status == "ok" && urlscan.overall_score > 0;
    let vt_danger = virustotal.status == "ok"
        && (virustotal.malicious >= 2 || (virustotal.malicious >= 1 && virustotal.suspicious >= 2));
    let vt_warn =
        virustotal.status == "ok" && (virustotal.malicious == 1 || virustotal.suspicious > 0);
    let any_cloud_ok = urlscan.status == "ok" || virustotal.status == "ok";

    let (verdict, verdict_title, verdict_summary, advice_zh) =
        if local_danger || final_url_danger || urlscan_danger || vt_danger {
            let reason = if offline.is_ip_grabber || offline.is_request_logger || final_url_danger {
                "命中抓 IP / 请求捕获或高危钓鱼规则（即使云端杀毒未报毒，点开也会立刻暴露你的公网 IP）"
            } else if vt_danger && urlscan_danger {
                "urlscan.io 与 VirusTotal 双云端均判定存在高危恶意或钓鱼风险"
            } else if vt_danger {
                "VirusTotal 多家全球安全引擎已将其标记为钓鱼或恶意网址"
            } else if urlscan_danger {
                "urlscan.io 云端实测发现高危恶意或仿冒钓鱼特征"
            } else {
                "网址结构存在严重伪装或危险协议风险"
            };
            (
                "danger".to_string(),
                "高危链接 · 切勿在本机直接打开".to_string(),
                reason.to_string(),
                "建议直接忽略并删除该链接；绝对不要点击、不要下载文件，也不要在其中输入任何账号密码。".to_string(),
            )
        } else if local_warn || final_url_warn || urlscan_warn || vt_warn || redirected_cross_domain {
            let reason = if offline.is_shortener && !any_cloud_ok {
                "该链接是短链接，隐藏了真实目标地址，且尚未完成云端展开查验"
            } else if redirected_cross_domain {
                "云端检测到该链接发生了跨域名跳转，请先对照网页截图确认目标身份"
            } else if vt_warn || urlscan_warn {
                "云端存在部分安全引擎预警，请结合网页截图与来源仔细甄别"
            } else {
                "链接存在一定可疑特征（如裸 IP、非常规端口、下载直链或高风险后缀）"
            };
            (
                "warn".to_string(),
                "存在可疑信号 · 请谨慎核实".to_string(),
                reason.to_string(),
                "先看下方云端实拍截图和最终落地域名，核对无误后再决定是否访问；切勿输入密码或运行下载文件。".to_string(),
            )
        } else if any_cloud_ok {
            let cloud_note = match (urlscan.status == "ok", virustotal.status == "ok") {
                (true, true) => "已通过 urlscan.io 云端实测与 VirusTotal 全球杀毒引擎双重查验，均未发现恶意或抓 IP 特征。",
                (true, false) => "已通过 urlscan.io 云端实测，未见恶意定性或抓 IP 特征（可再填 VirusTotal 密钥补充 90+ 杀毒引擎复查）。",
                (false, true) => "已通过 VirusTotal 全球杀毒引擎复查，未检出恶意或钓鱼（可再填 urlscan.io 密钥查看云端网页实拍截图）。",
                (false, false) => "",
            };
            (
                "safe".to_string(),
                "云端未见明显异常".to_string(),
                cloud_note.to_string(),
                "你的本机全程未接触该链接，真实 IP 未暴露；若后续需要打开，仍请勿在陌生网站随意填写个人敏感信息。".to_string(),
            )
        } else {
            (
                "unknown".to_string(),
                "仅完成本地离线初筛（未连云端）".to_string(),
                "本地离线规则未发现明显抓 IP 或伪装特征；配置免费 urlscan.io / VirusTotal 密钥后即可由云端替你打开看截图并查毒。".to_string(),
                "点右上角「配置云端免费密钥」填入任意一个免费 Key，即可启用全中文双云端安全研判。".to_string(),
            )
        };

    LinkInspectReport {
        id: Uuid::new_v4().to_string(),
        checked_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        elapsed_ms,
        verdict,
        verdict_title,
        verdict_summary,
        advice_zh,
        offline,
        urlscan,
        virustotal,
        combined_findings: findings,
    }
}

pub fn inspect_url(store: &Store, raw_url: &str, force_rescan: bool) -> AppResult<LinkInspectReport> {
    INSPECTOR_CANCEL.store(false, Ordering::SeqCst);
    let started = Instant::now();

    emit_progress("offline", "正在本地离线拆解链接与识别偷 IP 特征…", 10);
    let offline = analyze_url_offline(raw_url);
    if offline.raw_input.is_empty() {
        return Err(AppError::InvalidInput("请先输入或粘贴要查验的网址".into()));
    }

    let secrets = load_secrets(store);
    let can_cloud = offline.valid_http_url && !offline.is_private_or_local;

    let (urlscan, virustotal) = if !can_cloud {
        let skip_msg = if offline.is_private_or_local {
            "目标为本机/内网地址，已自动禁止发往外网云端（保护内网隐私）".to_string()
        } else {
            "链接不是合法的 http/https 网址，已跳过云端扫描".to_string()
        };
        (
            UrlscanCloudReport {
                status: "skipped".into(),
                message: skip_msg.clone(),
                ..Default::default()
            },
            VirusTotalCloudReport {
                status: "skipped".into(),
                message: skip_msg,
                ..Default::default()
            },
        )
    } else {
        #[cfg(windows)]
        {
            emit_progress(
                "cloud_submit",
                "正在通过双云端并行查验（你的本机绝不访问目标链接）…",
                28,
            );
            let target = offline.normalized_url.clone();
            let us_key = secrets.urlscan_key.clone();
            let us_vis = secrets.urlscan_visibility.clone();
            let vt_key = secrets.virustotal_key.clone();

            std::thread::scope(|s| {
                let t_url = target.clone();
                let h_us = s.spawn(move || query_urlscan_cloud(&t_url, &us_key, &us_vis));
                let h_vt = s.spawn(move || query_virustotal_url_cloud(&target, &vt_key, force_rescan));
                let us_res = h_us.join().unwrap_or_else(|_| UrlscanCloudReport {
                    status: "error".into(),
                    message: "urlscan.io 查验线程异常中断".into(),
                    ..Default::default()
                });
                let vt_res = h_vt.join().unwrap_or_else(|_| VirusTotalCloudReport {
                    status: "error".into(),
                    message: "VirusTotal 查验线程异常中断".into(),
                    ..Default::default()
                });
                (us_res, vt_res)
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (secrets, force_rescan);
            (
                UrlscanCloudReport {
                    status: "skipped".into(),
                    message: "非 Windows 环境跳过 WinHTTP".into(),
                    ..Default::default()
                },
                VirusTotalCloudReport {
                    status: "skipped".into(),
                    message: "非 Windows 环境跳过 WinHTTP".into(),
                    ..Default::default()
                },
            )
        }
    };

    emit_progress("done", "正在生成中文安全结论…", 100);
    let elapsed_ms = started.elapsed().as_millis() as u64;
    let report = synthesize_link_report(offline, urlscan, virustotal, elapsed_ms);

    push_history(
        store,
        InspectorHistoryItem {
            id: report.id.clone(),
            checked_at: report.checked_at.clone(),
            kind: "url".into(),
            target: report.offline.normalized_url.clone(),
            verdict: report.verdict.clone(),
            verdict_title: report.verdict_title.clone(),
            summary: report.verdict_summary.clone(),
            vt_malicious: report.virustotal.malicious,
            vt_total: report.virustotal.total_engines,
            urlscan_report_url: report.urlscan.report_url.clone(),
            vt_report_url: report.virustotal.report_url.clone(),
        },
    );

    Ok(report)
}

// ---------------------------------------------------------------------------
// Static Local File Inspector (Read-Only, Zero Execution, Hash-Only VT Lookup)
// ---------------------------------------------------------------------------

fn detect_magic_kind(head: &[u8]) -> (&'static str, &'static str) {
    if head.len() >= 2 && &head[..2] == b"MZ" {
        return ("pe", "Windows 可执行程序 / 动态库 (PE/MZ)");
    }
    if head.len() >= 4 && &head[..4] == b"\x7fELF" {
        return ("elf", "Linux 可执行文件 (ELF)");
    }
    if head.len() >= 5 && &head[..5] == b"%PDF-" {
        return ("pdf", "PDF 文档");
    }
    if head.len() >= 4
        && (&head[..4] == b"PK\x03\x04" || &head[..4] == b"PK\x05\x06" || &head[..4] == b"PK\x07\x08")
    {
        return ("zip", "ZIP 压缩包 / 新版 Office 文档 (OOXML)");
    }
    if head.len() >= 8 && &head[..8] == b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1" {
        return ("ole2", "旧版 Office / MSI 复合文档 (OLE2)");
    }
    if head.len() >= 5 && &head[..5] == b"{\\rtf" {
        return ("rtf", "RTF 富文本文档");
    }
    if head.len() >= 20
        && &head[..4] == b"\x4C\x00\x00\x00"
        && &head[4..20] == b"\x01\x14\x02\x00\x00\x00\x00\x00\xC0\x00\x00\x00\x00\x00\x00\x46"
    {
        return ("lnk", "Windows 快捷方式 (.lnk)");
    }
    if head.len() >= 8 && &head[..8] == b"\x89PNG\r\n\x1a\n" {
        return ("image", "PNG 图片");
    }
    if head.len() >= 3 && &head[..3] == b"\xFF\xD8\xFF" {
        return ("image", "JPEG 图片");
    }
    if head.len() >= 6 && (&head[..6] == b"GIF87a" || &head[..6] == b"GIF89a") {
        return ("image", "GIF 动图");
    }
    if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return ("image", "WebP 图片");
    }
    if head.len() >= 6 && &head[..6] == b"7z\xBC\xAF\x27\x1C" {
        return ("archive", "7-Zip 压缩包");
    }
    if head.len() >= 7 && (&head[..7] == b"Rar!\x1A\x07\x00" || &head[..7] == b"Rar!\x1A\x07\x01") {
        return ("archive", "RAR 压缩包");
    }
    if head.len() >= 2 && &head[..2] == b"\x1F\x8B" {
        return ("archive", "GZIP 压缩文件");
    }
    // Check script/HTML text signatures
    let sample = String::from_utf8_lossy(&head[..head.len().min(512)]).to_ascii_lowercase();
    let trimmed = sample.trim_start_matches('\u{feff}').trim_start();
    if trimmed.starts_with("<!doctype html") || trimmed.starts_with("<html") || trimmed.contains("<hta:application") {
        return ("html", "HTML / HTA 网页脚本");
    }
    if trimmed.starts_with("@echo off") || trimmed.starts_with("powershell") || trimmed.starts_with("#!") {
        return ("script", "脚本文件");
    }
    ("other", "常规数据 / 文本文件")
}

fn has_bidi_override(name: &str) -> bool {
    name.chars().any(|c| {
        matches!(
            c as u32,
            0x202A..=0x202E | 0x2066..=0x2069 | 0x200E | 0x200F
        )
    })
}

fn detect_double_extension_spoof(file_name: &str) -> Option<(String, String)> {
    let lower = file_name.to_ascii_lowercase();
    let parts: Vec<&str> = lower.split('.').filter(|s| !s.is_empty()).collect();
    if parts.len() < 3 {
        return None;
    }
    let final_ext = format!(".{}", parts[parts.len() - 1]);
    let fake_ext = format!(".{}", parts[parts.len() - 2]);
    let benign_decoys = [
        ".pdf", ".doc", ".docx", ".xls", ".xlsx", ".ppt", ".pptx", ".txt", ".jpg", ".jpeg", ".png",
        ".gif", ".mp4", ".mp3", ".zip", ".rar", ".csv",
    ];
    if EXEC_DOWNLOAD_EXTS.contains(&final_ext.as_str())
        && benign_decoys.contains(&fake_ext.as_str())
    {
        return Some((fake_ext, final_ext));
    }
    None
}

/// Safe, bounds-checked ZIP Central Directory filename reader (zero decompression, immune to ZIP bombs).
pub fn list_zip_entry_names(path: &Path) -> Vec<String> {
    let Ok(mut f) = File::open(path) else {
        return Vec::new();
    };
    let Ok(meta) = f.metadata() else {
        return Vec::new();
    };
    let file_len = meta.len();
    if file_len < 22 {
        return Vec::new();
    }

    // Search the last up-to-66 KiB for End of Central Directory (PK\x05\x06)
    let tail_len = file_len.min(66 * 1024) as usize;
    let tail_start = file_len - tail_len as u64;
    if f.seek(SeekFrom::Start(tail_start)).is_err() {
        return Vec::new();
    }
    let mut tail = vec![0u8; tail_len];
    if f.read_exact(&mut tail).is_err() {
        return Vec::new();
    }

    let mut eocd_pos = None;
    for i in (0..=tail.len().saturating_sub(22)).rev() {
        if &tail[i..i + 4] == b"PK\x05\x06" {
            eocd_pos = Some(i);
            break;
        }
    }
    let Some(pos) = eocd_pos else {
        return Vec::new();
    };

    let cd_size = u32::from_le_bytes([tail[pos + 12], tail[pos + 13], tail[pos + 14], tail[pos + 15]]) as u64;
    let cd_offset = u32::from_le_bytes([tail[pos + 16], tail[pos + 17], tail[pos + 18], tail[pos + 19]]) as u64;
    if cd_size == 0 || cd_size > 8 * 1024 * 1024 || cd_offset.saturating_add(cd_size) > file_len {
        return Vec::new();
    }

    if f.seek(SeekFrom::Start(cd_offset)).is_err() {
        return Vec::new();
    }
    let mut cd = vec![0u8; cd_size as usize];
    if f.read_exact(&mut cd).is_err() {
        return Vec::new();
    }

    let mut names = Vec::new();
    let mut cur = 0usize;
    while cur + 46 <= cd.len() && names.len() < MAX_ZIP_ENTRIES {
        if &cd[cur..cur + 4] != b"PK\x01\x02" {
            break;
        }
        let name_len = u16::from_le_bytes([cd[cur + 28], cd[cur + 29]]) as usize;
        let extra_len = u16::from_le_bytes([cd[cur + 30], cd[cur + 31]]) as usize;
        let comment_len = u16::from_le_bytes([cd[cur + 32], cd[cur + 33]]) as usize;
        let name_start = cur + 46;
        let name_end = name_start.saturating_add(name_len);
        if name_end > cd.len() {
            break;
        }
        let name = String::from_utf8_lossy(&cd[name_start..name_end]).into_owned();
        names.push(name);
        cur = name_end
            .saturating_add(extra_len)
            .saturating_add(comment_len);
    }
    names
}

fn extract_ascii_urls_from_bytes(bytes: &[u8], limit: usize) -> Vec<String> {
    let mut urls = Vec::new();
    let mut seen = HashSet::new();
    let mut i = 0;
    while i + 8 < bytes.len() && urls.len() < limit {
        let is_http = bytes[i..].starts_with(b"http://") || bytes[i..].starts_with(b"https://");
        if is_http {
            let start = i;
            let mut end = i + 7;
            while end < bytes.len() && end - start < 240 {
                let b = bytes[end];
                if b <= 0x20
                    || b >= 0x7f
                    || matches!(b, b')' | b'(' | b'<' | b'>' | b'"' | b'\'' | b'\\' | b']' | b'[')
                {
                    break;
                }
                end += 1;
            }
            if end > start + 10 {
                if let Ok(s) = std::str::from_utf8(&bytes[start..end]) {
                    let clean = s.trim_end_matches(['.', ',', ';']).to_string();
                    if seen.insert(clean.clone()) {
                        urls.push(clean);
                    }
                }
            }
            i = end;
        } else {
            i += 1;
        }
    }
    urls
}

fn contains_bytes_ci(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    haystack
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
}

fn read_motw_ads(path: &Path) -> FileMotwInfo {
    let mut info = FileMotwInfo {
        zone_label_zh: "未检测到互联网下载来源标记".into(),
        ..Default::default()
    };
    #[cfg(windows)]
    {
        let ads_path = format!("{}:Zone.Identifier", path.display());
        if let Ok(content) = fs::read_to_string(&ads_path) {
            info.present = true;
            for line in content.lines() {
                let l = line.trim();
                if let Some((k, v)) = l.split_once('=') {
                    let key = k.trim().to_ascii_lowercase();
                    let val = v.trim();
                    match key.as_str() {
                        "zoneid" => {
                            if let Ok(z) = val.parse::<u32>() {
                                info.zone_id = Some(z);
                                info.zone_label_zh = match z {
                                    0 => "本机区域 (Zone 0)".into(),
                                    1 => "本地局域网 (Zone 1)".into(),
                                    2 => "受信任站点 (Zone 2)".into(),
                                    3 => "来自互联网下载 (Zone 3)".into(),
                                    4 => "受限站点 (Zone 4)".into(),
                                    _ => format!("未知来源区域 (Zone {z})"),
                                };
                            }
                        }
                        "referrerurl" if !val.is_empty() => {
                            info.referrer_url = Some(val.chars().take(240).collect());
                        }
                        "hosturl" if !val.is_empty() => {
                            info.host_url = Some(val.chars().take(240).collect());
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
    info
}

fn translate_sig_status(status: &str) -> String {
    match status {
        "Valid" => "数字签名有效且受信任".into(),
        "NotSigned" => "文件未包含数字签名".into(),
        "HashMismatch" => "签名校验失败：文件已被篡改！".into(),
        "NotTrusted" => "签名证书不受系统信任（可能是自签或吊销证书）".into(),
        "UnknownError" => "签名状态异常".into(),
        other => format!("签名状态：{other}"),
    }
}

// A successful exit may also mean that Defender remediated a detection.
// Require an explicit result for the requested path and unchanged file contents.
fn defender_scan_result(
    code: i32,
    output: &str,
    path: &str,
    unchanged: bool,
    elapsed_ms: u64,
) -> FileDefenderScanResult {
    let expected = format!("Scanning {path} found no threats.");
    let mut clear = false;
    let mut detected = false;
    let mut unexpected = false;
    let mut names = Vec::new();
    for line in output.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if line.eq_ignore_ascii_case(&expected) {
            clear = true;
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("threat") || line.starts_with("威胁") {
            if let Some((_, name)) = line.split_once([':', '：']) {
                let name = name.trim();
                if !name.is_empty() && !names.iter().any(|n| n == name) {
                    names.push(name.to_owned());
                }
            }
            detected = true;
        } else if lower.starts_with("cleaning started")
            || (lower.starts_with("scanning ")
                && lower.rsplit_once(" found ").is_some_and(|(_, tail)| {
                    tail.split_whitespace()
                        .next()
                        .and_then(|v| v.parse::<u32>().ok())
                        .is_some_and(|n| n > 0)
                        && tail.contains("threat")
                }))
        {
            detected = true;
        } else if !matches!(lower.as_str(), "scan starting..." | "scan finished.") {
            unexpected = true;
        }
    }

    let (status, message) = if detected {
        ("threat", "Defender 报告了威胁或处置操作。请勿运行文件，请查看 Windows 安全中心的保护历史记录。")
    } else if !unchanged {
        ("error", "扫描期间文件发生变化、不可读或已被隔离。请勿运行，请查看保护历史记录。")
    } else if code == 0 && clear && !unexpected {
        ("clean", "本次 Defender 扫描未发现已知威胁。")
    } else {
        ("error", "无法确认 Defender 的扫描结果。请勿运行文件，请查看 Windows 安全中心的保护历史记录。")
    };
    FileDefenderScanResult {
        status: status.into(),
        message: message.into(),
        threat_names: names,
        elapsed_ms,
    }
}

pub fn scan_file_with_defender(raw_path: &str, expected_sha256: &str) -> FileDefenderScanResult {
    let started = Instant::now();
    let clean = raw_path.trim().trim_matches('"');
    let p = Path::new(clean);
    if !p.is_file() || !sha256_file_hex(p).is_ok_and(|h| h == expected_sha256) {
        return FileDefenderScanResult {
            status: "error".into(),
            message: "目标文件已变化或不可读。请先核对文件及保护历史记录。".into(),
            threat_names: Vec::new(),
            elapsed_ms: 0,
        };
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        let candidates = [
            std::env::var("ProgramFiles")
                .map(|pf| format!(r"{pf}\Windows Defender\MpCmdRun.exe"))
                .unwrap_or_else(|_| r"C:\Program Files\Windows Defender\MpCmdRun.exe".to_string()),
            r"C:\Program Files\Windows Defender\MpCmdRun.exe".to_string(),
        ];
        let Some(mpcmd) = candidates.into_iter().find(|c| Path::new(c).is_file()) else {
            return FileDefenderScanResult {
                status: "error".into(),
                message: "未找到系统自带 Windows Defender 扫描工具 (MpCmdRun.exe)".into(),
                threat_names: Vec::new(),
                elapsed_ms: started.elapsed().as_millis() as u64,
            };
        };

        let mut cmd = Command::new(&mpcmd);
        cmd.args(["-Scan", "-ScanType", "3", "-File", clean])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(0x0800_0000); // CREATE_NO_WINDOW

        match cmd.output() {
            Ok(out) => {
                let code = out.status.code().unwrap_or(-1);
                let stdout = crate::core::win_util::decode_oem(&out.stdout);
                let stderr = crate::core::win_util::decode_oem(&out.stderr);
                let combined = format!("{stdout}\n{stderr}");
                let unchanged = sha256_file_hex(p).is_ok_and(|h| h == expected_sha256);
                defender_scan_result(
                    code,
                    &combined,
                    clean,
                    unchanged,
                    started.elapsed().as_millis() as u64,
                )
            }
            Err(e) => FileDefenderScanResult {
                status: "error".into(),
                message: format!("调用 Windows Defender 失败: {e}"),
                threat_names: Vec::new(),
                elapsed_ms: started.elapsed().as_millis() as u64,
            },
        }
    }
    #[cfg(not(windows))]
    {
        FileDefenderScanResult {
            status: "skipped".into(),
            message: "非 Windows 环境跳过 Defender".into(),
            threat_names: Vec::new(),
            elapsed_ms: started.elapsed().as_millis() as u64,
        }
    }
}

pub fn inspect_local_file(
    store: &Store,
    raw_path: &str,
    run_cloud_hash: bool,
    run_defender: bool,
) -> AppResult<FileInspectReport> {
    let started = Instant::now();
    let clean = raw_path.trim().trim_matches('"');
    if clean.is_empty() {
        return Err(AppError::InvalidInput("请先选择或拖入要查验的本地文件".into()));
    }
    let path = Path::new(clean);
    let meta = fs::metadata(path)
        .map_err(|e| AppError::InvalidInput(format!("无法读取目标文件（可能不存在或无权访问）: {e}")))?;
    if !meta.is_file() {
        return Err(AppError::InvalidInput("仅支持查验单个文件，不支持直接查验文件夹".into()));
    }

    let size_bytes = meta.len();
    let file_name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| clean.to_string());
    let extension = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy().to_ascii_lowercase()))
        .unwrap_or_default();

    emit_progress("file_static", "正在只读体检文件结构与计算 SHA-256 指纹（绝不运行文件）…", 20);

    // 1. Read header + bounded sample for static inspection
    let mut f = File::open(path)
        .map_err(|e| AppError::System(format!("只读打开文件失败: {e}")))?;
    let sample_cap = (size_bytes as usize).min(MAX_FILE_SCAN_BYTES);
    let mut head_buf = vec![0u8; sample_cap.min(4096)];
    let head_read = f.read(&mut head_buf).unwrap_or(0);
    head_buf.truncate(head_read);

    let (magic_tag, magic_zh) = detect_magic_kind(&head_buf);
    let mut findings: Vec<InspectorFinding> = Vec::new();
    let mut extracted_urls: Vec<String> = Vec::new();
    let mut zip_entries_checked: u32 = 0;

    // 2. Filename BiDi / RLO spoofing
    if has_bidi_override(&file_name) {
        findings.push(InspectorFinding {
            severity: "danger".into(),
            title: "高危：文件名包含 Unicode 方向反转伪装字符！".into(),
            detail: "攻击者常利用隐藏的文字方向控制符把 .exe / .scr 伪装成 .pdf / .jpg 显示，这是典型的木马伪装手法！".into(),
            source: "local".into(),
        });
    }

    // 3. Double extension spoofing
    if let Some((fake, real)) = detect_double_extension_spoof(&file_name) {
        findings.push(InspectorFinding {
            severity: "danger".into(),
            title: format!("高危：双后缀伪装（假装 {fake}，实际是 {real}）"),
            detail: format!("该文件故意使用「{fake}{real}」双后缀欺骗用户，实际是一个可执行程序或脚本，切勿双击打开！"),
            source: "local".into(),
        });
    }

    // 4. Magic bytes vs claimed extension mismatch
    let claims_benign_doc_or_img = matches!(
        extension.as_str(),
        ".pdf" | ".txt" | ".jpg" | ".jpeg" | ".png" | ".gif" | ".webp" | ".bmp" | ".mp4" | ".mp3" | ".doc" | ".docx" | ".xls" | ".xlsx" | ".ppt" | ".pptx"
    );
    if claims_benign_doc_or_img && matches!(magic_tag, "pe" | "elf" | "lnk" | "html" | "script") {
        findings.push(InspectorFinding {
            severity: "danger".into(),
            title: format!("高危：文件真实格式与后缀严重不符！"),
            detail: format!(
                "后缀写着「{extension}」，但文件头实际是「{magic_zh}」，极可能是伪装成文档/图片的病毒程序！"
            ),
            source: "local".into(),
        });
    } else if EXEC_DOWNLOAD_EXTS.contains(&extension.as_str()) {
        findings.push(InspectorFinding {
            severity: "warn".into(),
            title: format!("可执行/脚本类文件（{extension}）"),
            detail: "此类文件一旦双击就会在系统上直接运行代码，请务必确认发布来源和数字签名完全可信。".into(),
            source: "local".into(),
        });
    }

    // 5. ZIP / OOXML Central Directory inspection (zero extraction, immune to zip bombs)
    if magic_tag == "zip" {
        let entries = list_zip_entry_names(path);
        zip_entries_checked = entries.len() as u32;
        let is_ooxml = matches!(
            extension.as_str(),
            ".docx" | ".xlsx" | ".pptx" | ".docm" | ".xlsm" | ".pptm" | ".dotm" | ".xltm"
        );
        let mut has_vba = false;
        let mut has_activex = false;
        let mut has_ext_links = false;
        let mut has_embeddings = false;
        let mut dangerous_in_zip: Vec<String> = Vec::new();

        for name in &entries {
            let low = name.to_ascii_lowercase();
            if low.ends_with("vbaproject.bin") {
                has_vba = true;
            }
            if low.contains("/activex/") {
                has_activex = true;
            }
            if low.contains("/externallinks/") {
                has_ext_links = true;
            }
            if low.contains("/embeddings/") {
                has_embeddings = true;
            }
            if !is_ooxml {
                if EXEC_DOWNLOAD_EXTS.iter().any(|&e| low.ends_with(e))
                    || detect_double_extension_spoof(name).is_some()
                {
                    if dangerous_in_zip.len() < 8 {
                        dangerous_in_zip.push(name.clone());
                    }
                }
            }
        }
        if has_vba {
            findings.push(InspectorFinding {
                severity: "danger".into(),
                title: "文档内藏有 VBA 宏代码 (vbaProject.bin)".into(),
                detail: "检测到该 Office 文档包含可执行的 VBA 宏程序；陌生人发来的带宏文档是常见木马载体，切勿点击「启用宏」！".into(),
                source: "local".into(),
            });
        }
        if has_activex {
            findings.push(InspectorFinding {
                severity: "warn".into(),
                title: "文档内包含 ActiveX 控件".into(),
                detail: "检测到内嵌 ActiveX 组件，陌生文档中较罕见，需谨慎核实来源。".into(),
                source: "local".into(),
            });
        }
        if has_ext_links {
            findings.push(InspectorFinding {
                severity: "warn".into(),
                title: "文档包含外部远程数据链接".into(),
                detail: "打开该文档时可能自动向外部服务器发起网络请求（可能暴露你的公网 IP 或拉取远程模板）。".into(),
                source: "local".into(),
            });
        }
        if has_embeddings {
            findings.push(InspectorFinding {
                severity: "warn".into(),
                title: "文档内嵌了其他隐藏文件 (embeddings)".into(),
                detail: "该文档内部打包了嵌入对象，可能藏有脚本或可执行附件。".into(),
                source: "local".into(),
            });
        }
        if !dangerous_in_zip.is_empty() {
            findings.push(InspectorFinding {
                severity: "danger".into(),
                title: format!(
                    "压缩包内藏有 {} 个高危可执行/脚本文件！",
                    dangerous_in_zip.len()
                ),
                detail: format!(
                    "未解压即扫描到压缩包内含：{}，请千万不要盲目解压双击！",
                    dangerous_in_zip.join("、")
                ),
                source: "local".into(),
            });
        }
    }

    // 6. Deep static byte scan for PDF / OLE2 / LNK / Script (bounded at 16 MB, read-only)
    if matches!(magic_tag, "pdf" | "ole2" | "lnk" | "rtf" | "html" | "script") {
        let mut content = head_buf.clone();
        if sample_cap > head_buf.len() {
            let mut rest = vec![0u8; sample_cap - head_buf.len()];
            if let Ok(n) = f.read(&mut rest) {
                rest.truncate(n);
                content.extend_from_slice(&rest);
            }
        }

        if magic_tag == "pdf" {
            let has_js = contains_bytes_ci(&content, b"/JavaScript") || contains_bytes_ci(&content, b"/JS");
            let has_launch = contains_bytes_ci(&content, b"/Launch");
            let has_open_action = contains_bytes_ci(&content, b"/OpenAction") || contains_bytes_ci(&content, b"/AA");
            let has_embedded = contains_bytes_ci(&content, b"/EmbeddedFile");
            if has_js || has_launch {
                findings.push(InspectorFinding {
                    severity: "danger".into(),
                    title: "PDF 内含可执行脚本或程序启动指令！".into(),
                    detail: format!(
                        "在 PDF 内部检测到 {}{}，普通阅读文档极少包含此类动态动作，切勿盲目允许执行！",
                        if has_js { "JavaScript 脚本" } else { "" },
                        if has_launch {
                            if has_js { "与 /Launch 外部启动指令" } else { "/Launch 外部启动指令" }
                        } else {
                            ""
                        }
                    ),
                    source: "local".into(),
                });
            } else if has_open_action || has_embedded {
                findings.push(InspectorFinding {
                    severity: "warn".into(),
                    title: "PDF 包含自动触发动作或内嵌附件".into(),
                    detail: "检测到 /OpenAction 或内嵌文件，打开时可能触发跳转或弹窗，请留意确认。".into(),
                    source: "local".into(),
                });
            }
        } else if magic_tag == "ole2" {
            if contains_bytes_ci(&content, b"_VBA_PROJECT")
                || contains_bytes_ci(&content, b"Macros")
                || contains_bytes_ci(&content, b"VBA")
            {
                findings.push(InspectorFinding {
                    severity: "danger".into(),
                    title: "旧版 Office 文档疑似包含 VBA 宏代码".into(),
                    detail: "检测到旧版复合文档内部含 VBA/Macros 标记，陌生文档请勿启用宏。".into(),
                    source: "local".into(),
                });
            }
        } else if magic_tag == "lnk" {
            let suspicious_cmds = ["powershell", "cmd.exe", "mshta", "certutil", "wscript", "cscript", "curl ", "bitsadmin"];
            let hit: Vec<&str> = suspicious_cmds
                .iter()
                .copied()
                .filter(|kw| contains_bytes_ci(&content, kw.as_bytes()))
                .collect();
            if !hit.is_empty() {
                findings.push(InspectorFinding {
                    severity: "danger".into(),
                    title: format!("高危快捷方式：内含系统命令行调用（{}）", hit.join(" / ")),
                    detail: "陌生人发来的 .lnk 快捷方式若调用 PowerShell/cmd/mshta，几乎 100% 是木马下载器，切勿双击！".into(),
                    source: "local".into(),
                });
            }
        }

        // Extract embedded URLs and check if any is an IP-grabber / webhook tracking link!
        extracted_urls = extract_ascii_urls_from_bytes(&content, 20);
        for u in &extracted_urls {
            let ua = analyze_url_offline(u);
            if ua.is_ip_grabber || ua.is_request_logger {
                findings.push(InspectorFinding {
                    severity: "danger".into(),
                    title: format!("文件内部暗藏偷 IP / 请求追踪链接（{}）", ua.host),
                    detail: format!("静态扫描在文件内提取出可疑外联「{u}」，一旦打开或点击可能会暴露你的本机 IP！"),
                    source: "local".into(),
                });
            }
        }
    }

    // 7. Mark-of-the-Web (MOTW)
    let motw = read_motw_ads(path);

    // 8. Digital signature check (for signable executables/installers/scripts)
    let mut signature = FileSignatureInfo::default();
    let signable_exts = [".exe", ".msi", ".dll", ".sys", ".scr", ".cab", ".ps1", ".ocx"];
    if signable_exts.contains(&extension.as_str()) || magic_tag == "pe" {
        if let Ok(cert) = security_extra::inspect_file_cert(clean) {
            let valid = cert.signed && cert.status.eq_ignore_ascii_case("Valid");
            signature = FileSignatureInfo {
                checked: true,
                signed: cert.signed,
                valid,
                status_zh: translate_sig_status(&cert.status),
                status: cert.status,
                publisher: cert.friendly_publisher,
                issuer: cert.issuer,
                not_after: cert.not_after,
            };
            if signature.status == "HashMismatch" {
                findings.push(InspectorFinding {
                    severity: "danger".into(),
                    title: "数字签名校验失败：程序已被篡改！".into(),
                    detail: "该可执行文件的数字签名与当前内容不匹配，极可能被植入了恶意代码。".into(),
                    source: "local".into(),
                });
            } else if !signature.signed {
                findings.push(InspectorFinding {
                    severity: "warn".into(),
                    title: "可执行文件无数字签名".into(),
                    detail: "该程序没有正规软件厂商的 Authenticode 数字签名，运行前务必核实来源。".into(),
                    source: "local".into(),
                });
            } else if signature.valid {
                findings.push(InspectorFinding {
                    severity: "ok".into(),
                    title: format!("已通过数字签名校验（{}）", signature.publisher),
                    detail: format!("由受信任证书签发，有效期至 {}。", signature.not_after),
                    source: "local".into(),
                });
            }
        }
    }

    // 9. Compute SHA-256 fingerprint locally
    let sha256 = sha256_file_hex(path)?;

    // 10. Optional VirusTotal Hash-Only Lookup (NEVER uploads the file!)
    let secrets = load_secrets(store);
    let virustotal = if run_cloud_hash {
        emit_progress(
            "file_vt",
            "正在仅凭 SHA-256 指纹查询 VirusTotal（绝不上传原文件）…",
            60,
        );
        #[cfg(windows)]
        {
            query_virustotal_file_hash(&sha256, &secrets.virustotal_key)
        }
        #[cfg(not(windows))]
        {
            let _ = secrets;
            VirusTotalCloudReport {
                status: "skipped".into(),
                message: "非 Windows 环境跳过 WinHTTP".into(),
                ..Default::default()
            }
        }
    } else {
        VirusTotalCloudReport {
            status: "skipped".into(),
            message: "未开启云端指纹查毒".into(),
            ..Default::default()
        }
    };

    if virustotal.status == "ok" {
        if virustotal.malicious >= 2 || (virustotal.malicious >= 1 && virustotal.suspicious >= 2) {
            findings.push(InspectorFinding {
                severity: "danger".into(),
                title: format!(
                    "VirusTotal 全球 {} 家杀毒引擎报毒！",
                    virustotal.malicious
                ),
                detail: virustotal.summary_zh.clone(),
                source: "virustotal".into(),
            });
        } else if virustotal.malicious == 1 || virustotal.suspicious > 0 {
            findings.push(InspectorFinding {
                severity: "warn".into(),
                title: format!(
                    "VirusTotal 存在少量引擎预警（恶意 {} / 可疑 {}）",
                    virustotal.malicious, virustotal.suspicious
                ),
                detail: virustotal.summary_zh.clone(),
                source: "virustotal".into(),
            });
        } else if virustotal.total_engines > 0 {
            findings.push(InspectorFinding {
                severity: "ok".into(),
                title: format!(
                    "VirusTotal {} 家杀毒引擎均未报毒",
                    virustotal.total_engines
                ),
                detail: virustotal.summary_zh.clone(),
                source: "virustotal".into(),
            });
        }
    }

    // 11. Optional Local Windows Defender Single-File Scan
    let defender = if run_defender {
        emit_progress("file_defender", "正在调用本机 Windows 安全中心单独扫毒…", 82);
        scan_file_with_defender(clean, &sha256)
    } else {
        FileDefenderScanResult {
            status: "skipped".into(),
            message: "未执行本机 Defender 扫毒（可随时点击下方按钮单独扫一遍）".into(),
            threat_names: Vec::new(),
            elapsed_ms: 0,
        }
    };

    if defender.status == "threat" {
        findings.push(InspectorFinding {
            severity: "danger".into(),
            title: "Windows 安全中心 (Defender) 检出威胁！".into(),
            detail: defender.message.clone(),
            source: "defender".into(),
        });
    } else if defender.status == "clean" {
        findings.push(InspectorFinding {
            severity: "ok".into(),
            title: "Windows 安全中心本机扫毒未见威胁".into(),
            detail: defender.message.clone(),
            source: "defender".into(),
        });
    } else if run_defender {
        findings.push(InspectorFinding {
            severity: "warn".into(),
            title: "未能确认 Defender 扫描结果".into(),
            detail: defender.message.clone(),
            source: "defender".into(),
        });
    }

    // 12. Synthesize file verdict
    let has_danger = findings.iter().any(|f| f.severity == "danger");
    let has_warn = findings.iter().any(|f| f.severity == "warn");
    let has_clean_av =
        (virustotal.status == "ok" && virustotal.malicious == 0 && virustotal.suspicious == 0 && virustotal.total_engines > 0)
            || defender.status == "clean";

    let (verdict, verdict_title, verdict_summary, advice_zh) = if has_danger {
        (
            "danger".to_string(),
            "高危文件 · 切勿双击打开或运行！".to_string(),
            "检测到严重伪装、恶意宏/脚本、隐藏木马或杀毒引擎报毒信号。".to_string(),
            "请勿打开文件、启用宏或解除隔离。请核对来源并查看保护历史记录。".to_string(),
        )
    } else if run_defender && defender.status != "clean" {
        (
            "warn".to_string(),
            "未能确认 Defender 扫描结果".to_string(),
            defender.message.clone(),
            "请在 Windows 安全中心核对保护历史记录，确认前请勿打开文件。".to_string(),
        )
    } else if has_warn {
        (
            "warn".to_string(),
            "存在风险信号 · 打开前请务必核实来源".to_string(),
            if virustotal.status == "not_found" {
                "文件含需留意特征，且全球云端库尚无该文件指纹记录（原文件未上传）。".to_string()
            } else {
                "检测到无签名可执行文件、外链或轻度可疑标记，请先与发送者二次确认。".to_string()
            },
            "请核实来源和风险提示。使用 Defender 复查时，系统可能隔离文件。".to_string(),
        )
    } else if has_clean_av {
        (
            "safe".to_string(),
            "静态体检与查毒未见异常".to_string(),
            "文件格式与后缀一致，未发现伪装、宏代码或暗链，查毒引擎均未报毒。".to_string(),
            "WinDeck 没有运行该文件。扫描未发现威胁也不能保证文件安全，请核实来源。".to_string(),
        )
    } else {
        (
            "unknown".to_string(),
            "本地静态初筛未见伪装（尚未命中云端样本库）".to_string(),
            "初筛未发现明显伪装。可用 Defender 扫描文件，或配置 VirusTotal 密钥查询指纹。".to_string(),
            "请核实文件来源。使用 Defender 扫描时，系统可能隔离文件。".to_string(),
        )
    };

    emit_progress("done", "文件安全体检完成", 100);
    let report = FileInspectReport {
        id: Uuid::new_v4().to_string(),
        checked_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        elapsed_ms: started.elapsed().as_millis() as u64,
        file_path: clean.to_string(),
        file_name,
        size_bytes,
        extension,
        detected_magic_zh: magic_zh.to_string(),
        sha256,
        verdict,
        verdict_title,
        verdict_summary,
        advice_zh,
        motw,
        signature,
        zip_entries_checked,
        extracted_urls,
        virustotal,
        defender,
        findings,
    };

    push_history(
        store,
        InspectorHistoryItem {
            id: report.id.clone(),
            checked_at: report.checked_at.clone(),
            kind: "file".into(),
            target: report.file_name.clone(),
            verdict: report.verdict.clone(),
            verdict_title: report.verdict_title.clone(),
            summary: report.verdict_summary.clone(),
            vt_malicious: report.virustotal.malicious,
            vt_total: report.virustotal.total_engines,
            urlscan_report_url: None,
            vt_report_url: report.virustotal.report_url.clone(),
        },
    );

    Ok(report)
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn defender_clean_requires_explicit_success_on_the_same_file() {
        let path = r"C:\tests\file.txt";
        let output = format!("Scan starting...\r\nScan finished.\r\nScanning {path} found no threats.\r\n");
        let classify = |code, text: &str, same| defender_scan_result(code, text, path, same, 1).status;
        assert_eq!(classify(0, &output, true), "clean");
        assert_eq!(classify(0, &output, false), "error");
        assert_eq!(classify(0, "", true), "error");
        assert_eq!(classify(0, "Scan finished.", true), "error");
        assert_eq!(classify(0, &output.replace("file.txt", "other.txt"), true), "error");
        assert_eq!(classify(0, &format!("{output}Scan failed"), true), "error");
        assert_eq!(classify(2, &output, true), "error");
        assert_eq!(classify(0, &format!("{output}Cleaning started..."), false), "threat");
        assert_eq!(classify(0, "Scanning example found 1 threats.", true), "threat");
        assert_eq!(classify(0, "威胁：测试结果", false), "threat");
        let result = defender_scan_result(2, "Threat : Test\nThreat : Test", path, true, 5);
        assert_eq!(result.status, "threat");
        assert_eq!(result.threat_names, ["Test"]);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "scans only a generated plain-text sample with local Microsoft Defender"]
    fn defender_plain_text_integration() {
        let file = std::env::temp_dir().join(format!("wd inspect {}.txt", Uuid::new_v4()));
        fs::write(&file, b"WinDeck plain text diagnostic.").unwrap();
        let digest = sha256_file_hex(&file).unwrap();
        let result = scan_file_with_defender(file.to_str().unwrap(), &digest);
        let after = sha256_file_hex(&file).unwrap();
        fs::write(&file, b"different text").unwrap();
        let changed = scan_file_with_defender(file.to_str().unwrap(), &digest);
        fs::remove_file(&file).unwrap();
        assert_eq!(result.status, "clean", "{}", result.message);
        assert_eq!(after, digest);
        assert_eq!(changed.status, "error");
    }

    #[test]
    fn offline_detects_webhook_site_and_ip_grabbers() {
        let wh = analyze_url_offline("https://webhook.site/00000000-1111-2222-3333 444444444444");
        assert!(wh.valid_http_url);
        assert!(wh.is_request_logger);
        assert!(wh.findings.iter().any(|f| f.severity == "danger"));

        let grab = analyze_url_offline("https://grabify.link/ABC123");
        assert!(grab.is_ip_grabber);
        assert!(grab.findings.iter().any(|f| f.severity == "danger"));

        let iplog = analyze_url_offline("iplogger.org/2abc");
        assert!(iplog.is_ip_grabber);
        assert_eq!(iplog.scheme, "https");

        let canary = analyze_url_offline("http://canarytokens.com/tags/abc/index.html");
        assert!(canary.is_ip_grabber);
    }

    #[test]
    fn offline_detects_phishing_tricks_and_blocks_private_ips() {
        let creds = analyze_url_offline("https://apple.com@evil-login.xyz/signin");
        assert!(creds.has_credentials);
        assert!(creds.findings.iter().any(|f| f.severity == "danger"));

        let puny = analyze_url_offline("https://xn--pple-43d.com/login");
        assert!(puny.has_punycode);
        assert!(puny.findings.iter().any(|f| f.severity == "warn"));

        let js = analyze_url_offline("javascript:alert(document.cookie)");
        assert!(!js.valid_http_url);
        assert!(js.findings.iter().any(|f| f.severity == "danger"));

        let lan = analyze_url_offline("http://192.168.1.1/admin");
        assert!(lan.is_private_or_local);
        assert!(!lan.valid_http_url);

        let brand = analyze_url_offline("https://apple.com.verify-account.xyz/login");
        assert!(brand.findings.iter().any(|f| f.severity == "danger"));

        let dl = analyze_url_offline("https://files.example.org/invoice.exe");
        assert!(dl.has_executable_ext);
        assert!(dl.findings.iter().any(|f| f.severity == "warn"));
    }

    #[test]
    fn shortener_redirecting_to_webhook_upgrades_to_danger() {
        let offline = analyze_url_offline("https://bit.ly/3fakeLink");
        assert!(offline.is_shortener);
        assert!(!offline.is_request_logger);

        let urlscan_json = br#"{
          "task": { "url": "https://bit.ly/3fakeLink", "domain": "bit.ly" },
          "page": {
            "url": "https://webhook.site/12345678",
            "domain": "webhook.site",
            "ip": "178.63.67.153",
            "country": "DE",
            "asnname": "HETZNER-AS",
            "title": "Webhook.site"
          },
          "stats": { "uniqIPs": 1, "uniqCountries": 1, "requests": 5 },
          "lists": { "domains": ["bit.ly", "webhook.site"] },
          "verdicts": { "overall": { "score": 0, "malicious": false, "categories": [], "brands": [] } }
        }"#;
        let us = parse_urlscan_result_json(urlscan_json, "01950000-1111-2222-3333-444455556666", "unlisted").unwrap();
        assert_eq!(us.server_country_zh.as_deref(), Some("德国"));
        assert!(!us.malicious);

        let vt = VirusTotalCloudReport {
            status: "ok".into(),
            total_engines: 90,
            harmless: 85,
            undetected: 5,
            ..Default::default()
        };
        let rep = synthesize_link_report(offline, us, vt, 1200);
        // Even though both urlscan and VT said clean, the final redirected domain is webhook.site -> DANGER!
        assert_eq!(rep.verdict, "danger");
        assert!(rep.combined_findings.iter().any(|f| f.title.contains("跳转终点命中高危规则")));
    }

    #[test]
    fn base64_and_virustotal_json_parsing_work() {
        assert_eq!(base64url_encode_no_pad(b"https://example.com/"), "aHR0cHM6Ly9leGFtcGxlLmNvbS8");
        let rt = base64_decode(&base64_encode(b"hello WinDeck DPAPI!")).unwrap();
        assert_eq!(rt, b"hello WinDeck DPAPI!");

        let vt_body = br#"{
          "data": {
            "attributes": {
              "last_analysis_stats": { "malicious": 7, "suspicious": 1, "harmless": 72, "undetected": 10, "timeout": 0 },
              "last_analysis_results": {
                "Google Safebrowsing": { "category": "malicious", "result": "phishing" },
                "BitDefender": { "category": "suspicious", "result": "suspicious" },
                "ESET": { "category": "harmless", "result": "clean" }
              },
              "title": "Fake Login",
              "last_final_url": "https://evil.example/login"
            }
          }
        }"#;
        let vt = parse_virustotal_json(vt_body, true, Some("https://www.virustotal.com/gui/url/x".into())).unwrap();
        assert_eq!(vt.malicious, 7);
        assert_eq!(vt.total_engines, 90);
        assert_eq!(vt.flagged_engines.len(), 2);
        assert_eq!(vt.flagged_engines[0].engine, "Google Safebrowsing");
        assert_eq!(vt.flagged_engines[0].result_zh, "钓鱼诈骗");
    }

    #[test]
    fn dpapi_secret_storage_roundtrip_and_never_exported_in_config_bundle() {
        let store = Store::open_in_memory().unwrap();
        let st0 = get_config_status(&store);
        assert!(!st0.urlscan_configured);
        assert!(!st0.virustotal_configured);
        assert_eq!(st0.urlscan_visibility, "unlisted");

        let st1 = save_config(
            &store,
            InspectorConfigSaveInput {
                urlscan_api_key: Some("us-secret-key-1234567890abcdef".into()),
                virustotal_api_key: Some("vt-secret-key-abcdef1234567890".into()),
                urlscan_visibility: Some("unlisted".into()),
            },
        )
        .unwrap();
        assert!(st1.urlscan_configured);
        assert!(st1.virustotal_configured);
        assert_eq!(st1.urlscan_masked, "us-s••••••••cdef");
        assert_eq!(st1.virustotal_masked, "vt-s••••••••7890");

        let loaded = load_secrets(&store);
        assert_eq!(loaded.urlscan_key, "us-secret-key-1234567890abcdef");
        assert_eq!(loaded.virustotal_key, "vt-secret-key-abcdef1234567890");

        // Security invariant: config bundle export MUST NEVER leak API keys or DPAPI blobs
        let exported = crate::core::toolbox::export_config_bundle(&store).unwrap();
        assert!(!exported.contains("us-secret-key"));
        assert!(!exported.contains("vt-secret-key"));
        assert!(!exported.contains(INSPECTOR_SECRETS_KV_KEY));
    }

    #[test]
    fn external_url_allowlist_blocks_arbitrary_targets() {
        assert!(is_allowed_inspector_external_url("https://urlscan.io/user/profile/"));
        assert!(is_allowed_inspector_external_url("https://urlscan.io/result/1234/"));
        assert!(is_allowed_inspector_external_url("https://www.virustotal.com/gui/my-apikey"));
        assert!(!is_allowed_inspector_external_url("https://webhook.site/abc"));
        assert!(!is_allowed_inspector_external_url("https://urlscan.io@evil.com/x"));
        assert!(!is_allowed_inspector_external_url("http://urlscan.io/"));
    }

    #[test]
    fn file_inspector_catches_pe_disguised_as_pdf_and_pdf_webhook_link() {
        let store = Store::open_in_memory().unwrap();
        let tmp = std::env::temp_dir().join(format!("windeck_test_spoof_{}.pdf", Uuid::new_v4()));
        {
            let mut f = File::create(&tmp).unwrap();
            f.write_all(b"MZ\x90\x00\x03\x00\x00\x00fake pe payload").unwrap();
        }
        let rep = inspect_local_file(&store, tmp.to_str().unwrap(), false, false).unwrap();
        let _ = fs::remove_file(&tmp);
        assert_eq!(rep.verdict, "danger");
        assert!(rep.findings.iter().any(|f| f.title.contains("真实格式与后缀严重不符")));

        let tmp_pdf = std::env::temp_dir().join(format!("windeck_test_js_{}.pdf", Uuid::new_v4()));
        {
            let mut f = File::create(&tmp_pdf).unwrap();
            f.write_all(b"%PDF-1.7\n1 0 obj << /OpenAction << /S /JavaScript /JS (app.alert(1)) >> /URI (https://webhook.site/track-123) >> endobj").unwrap();
        }
        let rep2 = inspect_local_file(&store, tmp_pdf.to_str().unwrap(), false, false).unwrap();
        let _ = fs::remove_file(&tmp_pdf);
        assert_eq!(rep2.verdict, "danger");
        assert!(rep2.findings.iter().any(|f| f.title.contains("可执行脚本")));
        assert!(rep2.findings.iter().any(|f| f.title.contains("偷 IP")));
    }

    #[test]
    fn zip_central_directory_detects_vba_macro_and_hidden_exe() {
        // Build a minimal valid ZIP file with Central Directory containing `word/vbaProject.bin` and `invoice.pdf.exe`
        fn make_minimal_zip(names: &[&str]) -> Vec<u8> {
            let mut buf = Vec::new();
            let mut cd = Vec::new();
            for &name in names {
                let offset = buf.len() as u32;
                let nb = name.as_bytes();
                // Local file header
                buf.extend_from_slice(b"PK\x03\x04");
                buf.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
                buf.extend_from_slice(&[0u8; 12]); // crc + sizes
                buf.extend_from_slice(&(nb.len() as u16).to_le_bytes());
                buf.extend_from_slice(&0u16.to_le_bytes());
                buf.extend_from_slice(nb);

                // Central directory header
                cd.extend_from_slice(b"PK\x01\x02");
                cd.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
                cd.extend_from_slice(&[0u8; 12]);
                cd.extend_from_slice(&(nb.len() as u16).to_le_bytes());
                cd.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
                cd.extend_from_slice(&[0, 0, 0, 0]);
                cd.extend_from_slice(&offset.to_le_bytes());
                cd.extend_from_slice(nb);
            }
            let cd_offset = buf.len() as u32;
            let cd_size = cd.len() as u32;
            buf.extend_from_slice(&cd);
            // EOCD
            buf.extend_from_slice(b"PK\x05\x06");
            buf.extend_from_slice(&[0, 0, 0, 0]);
            buf.extend_from_slice(&(names.len() as u16).to_le_bytes());
            buf.extend_from_slice(&(names.len() as u16).to_le_bytes());
            buf.extend_from_slice(&cd_size.to_le_bytes());
            buf.extend_from_slice(&cd_offset.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf
        }

        let store = Store::open_in_memory().unwrap();
        let tmp_docx = std::env::temp_dir().join(format!("windeck_test_macro_{}.docx", Uuid::new_v4()));
        fs::write(&tmp_docx, make_minimal_zip(&["[Content_Types].xml", "word/vbaProject.bin"])).unwrap();
        let rep = inspect_local_file(&store, tmp_docx.to_str().unwrap(), false, false).unwrap();
        let _ = fs::remove_file(&tmp_docx);
        assert_eq!(rep.verdict, "danger");
        assert!(rep.findings.iter().any(|f| f.title.contains("VBA 宏")));

        let tmp_zip = std::env::temp_dir().join(format!("windeck_test_archive_{}.zip", Uuid::new_v4()));
        fs::write(&tmp_zip, make_minimal_zip(&["readme.txt", "合同报价单.pdf.exe"])).unwrap();
        let rep2 = inspect_local_file(&store, tmp_zip.to_str().unwrap(), false, false).unwrap();
        let _ = fs::remove_file(&tmp_zip);
        assert_eq!(rep2.verdict, "danger");
        assert!(rep2.findings.iter().any(|f| f.title.contains("高危可执行")));
    }
}
