//! Pure-Rust native Win32 floating desktop status ball (`UpdateLayeredWindow` per-pixel alpha).
//!
//! Renders either a sleek glassmorphic Dynamic-Island-style **capsule** or a classic dual-ring
//! **orb** using analytical anti-aliased SDF geometry (Gaussian drop shadow, frosted glass
//! luminance gradient, specular rim highlight, angular-gradient rounded progress arcs, and
//! glowing thermometer tube) overlaid with GDI+ premultiplied anti-aliased typography.
//!
//! Keeps zero Tauri framework imports, zero external crates, zero kernel drivers (`WinRing0`), and
//! zero background overhead when disabled (thread & window are destroyed cleanly).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::core::error::{AppError, AppResult};
use crate::core::store::Store;
use crate::core::types::{
    AppSettings, DecorationMode, FloatBallConfig, FloatBallStatus, FloatBallTelemetry, IpGuardSnapshot,
};

pub const FLOAT_BALL_CONFIG_KEY: &str = "float_ball_config";

pub const CPU_TEMP_HONEST_NOTE: &str =
    "为保持零内核驱动（不使用 WinRing0，避免与 Windows HVCI 及游戏反作弊冲突），悬浮球不读取假 ACPI 常量，而是实时显示免提权的 GPU（NVIDIA NVML）与 NVMe SSD 真实温度。";

#[derive(Debug, Clone)]
pub enum FloatBallEvent {
    OpenRoute(String),
    TrimMemoryNow,
    CheckIpNow,
    ConfigChanged(FloatBallConfig),
}

pub type FloatBallCallback = Arc<dyn Fn(FloatBallEvent) + Send + Sync>;

pub fn sanitize_config(mut cfg: FloatBallConfig) -> FloatBallConfig {
    cfg.style = match cfg.style.trim().to_ascii_lowercase().as_str() {
        "orb" => "orb".into(),
        _ => "capsule".into(),
    };
    cfg.theme = match cfg.theme.trim().to_ascii_lowercase().as_str() {
        "dark" => "dark".into(),
        "light" => "light".into(),
        _ => "auto".into(),
    };
    cfg.temp_source = match cfg.temp_source.trim().to_ascii_lowercase().as_str() {
        "gpu" => "gpu".into(),
        "ssd" => "ssd".into(),
        _ => "auto".into(),
    };
    cfg.ip_display = match cfg.ip_display.trim().to_ascii_lowercase().as_str() {
        "cn" | "direct" => "cn".into(),
        "public" | "global" | "proxy" => "public".into(),
        "lan" => "lan".into(),
        _ => "auto".into(),
    };
    cfg.double_click_action = match cfg.double_click_action.trim().to_ascii_lowercase().as_str() {
        "trim_memory" => "trim_memory".into(),
        "open_overview" => "open_overview".into(),
        "open_ip" => "open_ip".into(),
        _ => "open_memory".into(),
    };
    cfg.interval_secs = cfg.interval_secs.clamp(1, 5);
    cfg.opacity_percent = cfg.opacity_percent.clamp(60, 100);
    cfg.scale_percent = cfg.scale_percent.clamp(75, 200);
    if cfg.pos_x.is_none() || cfg.pos_y.is_none() {
        cfg.pos_x = None;
        cfg.pos_y = None;
    }
    cfg
}

pub fn load_config(store: &Store) -> FloatBallConfig {
    store
        .get_kv(FLOAT_BALL_CONFIG_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<FloatBallConfig>(&raw).ok())
        .map(sanitize_config)
        .unwrap_or_default()
}

pub fn save_config_to_store(store: &Store, cfg: &FloatBallConfig) -> AppResult<()> {
    let raw = serde_json::to_string(cfg)
        .map_err(|e| AppError::System(format!("序列化悬浮球配置失败: {e}")))?;
    store.set_kv(FLOAT_BALL_CONFIG_KEY, &raw)
}

pub fn pick_display_temp(
    source: &str,
    gpu_temp: Option<i32>,
    ssd_temp: Option<i32>,
) -> (Option<i32>, &'static str) {
    match source {
        "gpu" => (gpu_temp, "GPU"),
        "ssd" => (ssd_temp, "SSD"),
        _ => {
            if let Some(t) = gpu_temp {
                (Some(t), "GPU")
            } else if let Some(t) = ssd_temp {
                (Some(t), "SSD")
            } else {
                (None, "TEMP")
            }
        }
    }
}

/// Selects `(formatted_ip, compact_label, channel_online, channel_mismatch)` for the floating ball.
pub fn pick_display_ip(
    mode: &str,
    snap: &IpGuardSnapshot,
    lan_ip: Option<&str>,
    lan_is_tun: bool,
    mask: bool,
    flash_active: bool,
) -> (Option<String>, String, bool, bool) {
    let same_exit = matches!(
        (snap.cn_ip.as_deref(), snap.public_ip.as_deref()),
        (Some(c), Some(p)) if c == p
    );
    let cn_lbl = || match snap.cn_country.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(cc) if cc.eq_ignore_ascii_case("CN") => "直连 · CN".to_string(),
        Some(cc) => format!("直连 · {cc}"),
        None => "直连".to_string(),
    };
    let pub_lbl = || {
        let prefix = if same_exit { "公网" } else { "代理" };
        match snap
            .public_country
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(cc) => format!("{prefix} · {cc}"),
            None => prefix.to_string(),
        }
    };
    let lan_lbl = || {
        if lan_is_tun {
            "TUN".to_string()
        } else {
            "LAN".to_string()
        }
    };

    let (raw, label, online, mismatch) = match mode {
        "cn" => (
            snap.cn_ip.clone(),
            cn_lbl(),
            snap.cn_online,
            snap.cn_expected_mismatch,
        ),
        "public" => (
            snap.public_ip.clone(),
            pub_lbl(),
            snap.public_online,
            snap.expected_mismatch,
        ),
        "lan" => (
            lan_ip.map(ToString::to_string),
            lan_lbl(),
            lan_ip.is_some(),
            false,
        ),
        _ => {
            let any_mismatch = snap.cn_expected_mismatch || snap.expected_mismatch;
            let override_pick = if flash_active {
                match snap.last_changed_kind.as_deref() {
                    Some("cn") if snap.cn_ip.is_some() => Some((
                        snap.cn_ip.clone(),
                        cn_lbl(),
                        snap.cn_online,
                        snap.cn_expected_mismatch,
                    )),
                    Some("public") if snap.public_ip.is_some() => Some((
                        snap.public_ip.clone(),
                        pub_lbl(),
                        snap.public_online,
                        snap.expected_mismatch,
                    )),
                    Some("lan") if lan_ip.is_some() => {
                        Some((lan_ip.map(ToString::to_string), lan_lbl(), true, false))
                    }
                    _ => None,
                }
            } else {
                None
            };
            if let Some(hit) = override_pick {
                hit
            } else if let Some(ref cip) = snap.cn_ip {
                (Some(cip.clone()), cn_lbl(), snap.cn_online, any_mismatch)
            } else if let Some(ref pip) = snap.public_ip {
                (Some(pip.clone()), pub_lbl(), snap.public_online, any_mismatch)
            } else if let Some(lip) = lan_ip {
                (Some(lip.to_string()), lan_lbl(), snap.online, any_mismatch)
            } else {
                (None, "IP".to_string(), snap.online, false)
            }
        }
    };
    let formatted = raw.map(|s| {
        if mask {
            crate::core::ip_guard::mask_ip_addr(&s)
        } else {
            s
        }
    });
    (formatted, label, online, mismatch)
}

fn ip_change_alert_text(kind: Option<&str>, compact: bool) -> &'static str {
    match (kind, compact) {
        (Some("cn"), true) => "直连已变",
        (Some("cn"), false) => "直连已变更",
        (Some("public"), true) => "代理已变",
        (Some("public"), false) => "代理已变更",
        (Some("lan"), true) => "内网已变",
        (Some("lan"), false) => "内网已变更",
        (_, _) => "IP 已变更",
    }
}

/// Computes effective pixel scale (`render_px / logical_dip`) for a monitor.
///
/// When `auto_scale` is enabled, uses `max(dpi_scale, short_side / 1080.0)` so the floating ball
/// maintains a consistent, comfortable visual proportion across mixed 1080p / 2K / 4K / 5K screens
/// (e.g. `1.00×` on 1080p@100%, `1.33×` on 1440p@100%, `2.00×` on 4K@100%/150%/200%), then applies
/// the user's `scale_percent` multiplier (`75..=200`).
pub fn compute_effective_scale(
    mon_width_px: i32,
    mon_height_px: i32,
    mon_dpi: u32,
    auto_scale: bool,
    scale_percent: u32,
    canvas_width_dip: f32,
) -> f32 {
    let dpi_scale = if mon_dpi >= 72 {
        (mon_dpi as f32 / 96.0).clamp(0.75, 3.5)
    } else {
        1.0
    };
    let base_scale = if auto_scale && mon_width_px > 0 && mon_height_px > 0 {
        let short_side = mon_width_px.min(mon_height_px) as f32;
        let res_scale = (short_side / 1080.0).clamp(1.0, 3.0);
        dpi_scale.max(res_scale)
    } else {
        dpi_scale
    };
    let user_mult = (scale_percent.clamp(75, 200) as f32) / 100.0;
    let mut eff = (base_scale * user_mult).clamp(0.75, 4.5);
    if mon_width_px > 0 && canvas_width_dip > 1.0 {
        let max_by_width = ((mon_width_px as f32) * 0.85 / canvas_width_dip).max(0.75);
        eff = eff.min(max_by_width);
    }
    eff
}

/// Computes logical DIP canvas `(width, height)` including generous drop-shadow margin.
pub fn canvas_dip_size(style: &str, show_ip: bool) -> (f32, f32) {
    if style == "orb" {
        if show_ip {
            (154.0, 132.0)
        } else {
            (104.0, 106.0)
        }
    } else if show_ip {
        (354.0, 78.0)
    } else {
        (258.0, 78.0)
    }
}

/// Primary body rect `(left, top, right, bottom)` in logical DIP inside the canvas.
fn body_dip_rect(style: &str, show_ip: bool) -> (f32, f32, f32, f32) {
    if style == "orb" {
        if show_ip {
            // 72 x 72 circle centered horizontally at x=77 with docked mini IP pill below.
            (41.0, 12.0, 113.0, 84.0)
        } else {
            // 72 x 72 circle centered at (52, 48) -> top pad 12, bottom pad 22 for soft drop shadow.
            (16.0, 12.0, 88.0, 84.0)
        }
    } else if show_ip {
        // 326 x 50 4-slot pill (RAM | CPU | TEMP | IP) with balanced left/right arc margins.
        (14.0, 10.0, 340.0, 60.0)
    } else {
        // 230 x 50 3-slot pill -> left/right pad 14, top pad 10, bottom pad 18 for soft drop shadow.
        (14.0, 10.0, 244.0, 60.0)
    }
}

/// Outer visible bounds `(left, top, right, bottom)` used for work-area clamping & magnetic snap.
fn outer_visible_dip_rect(style: &str, show_ip: bool) -> (f32, f32, f32, f32) {
    if style == "orb" && show_ip {
        (14.0, 12.0, 140.0, 112.0)
    } else {
        body_dip_rect(style, show_ip)
    }
}

/// Docked mini glass IP pill rect below the orb when `style == "orb" && show_ip`.
fn orb_ip_pill_rect() -> (f32, f32, f32, f32) {
    (14.0, 90.0, 140.0, 112.0)
}

/// Pure magnetic clamp/snap helper (multi-monitor virtual desktop safe, supports negative coordinates).
pub fn clamp_and_snap_pos(
    x: i32,
    y: i32,
    win_w: i32,
    win_h: i32,
    pad_l: i32,
    pad_t: i32,
    pad_r: i32,
    pad_b: i32,
    work_l: i32,
    work_t: i32,
    work_r: i32,
    work_b: i32,
    snap_to_edge: bool,
    snap_dist: i32,
) -> (i32, i32) {
    let margin = 6;
    let min_x = work_l + margin - pad_l;
    let max_x = (work_r - margin - (win_w - pad_r)).max(min_x);
    let min_y = work_t + margin - pad_t;
    let max_y = (work_b - margin - (win_h - pad_b)).max(min_y);

    let mut nx = x.clamp(min_x, max_x);
    let mut ny = y.clamp(min_y, max_y);

    if snap_to_edge && snap_dist > 0 {
        if (nx - min_x).abs() <= snap_dist {
            nx = min_x;
        } else if (max_x - nx).abs() <= snap_dist {
            nx = max_x;
        }
        if (ny - min_y).abs() <= snap_dist {
            ny = min_y;
        } else if (max_y - ny).abs() <= snap_dist {
            ny = max_y;
        }
    }
    (nx, ny)
}

// ==================== Dynamic Telemetry Samplers (0 admin, 0 kernel driver) ====================

#[cfg(windows)]
mod sensors {
    use std::ffi::c_void;
    use std::sync::OnceLock;

    use windows::core::{PCSTR, PCWSTR};
    use windows::Win32::Foundation::{FreeLibrary, FILETIME, HMODULE};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::Win32::System::Threading::GetSystemTimes;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct NvmlUtilization {
        gpu: u32,
        memory: u32,
    }

    type FnInitV2 = unsafe extern "C" fn() -> i32;
    type FnShutdown = unsafe extern "C" fn() -> i32;
    type FnGetCount = unsafe extern "C" fn(*mut u32) -> i32;
    type FnGetHandle = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
    type FnGetTemp = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
    type FnGetUtil = unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> i32;
    type FnGetName = unsafe extern "C" fn(*mut c_void, *mut u8, u32) -> i32;

    pub struct NvmlSession {
        module: HMODULE,
        shutdown: FnShutdown,
        device: *mut c_void,
        get_temp: FnGetTemp,
        get_util: Option<FnGetUtil>,
        pub gpu_name: Option<String>,
    }

    unsafe impl Send for NvmlSession {}

    impl NvmlSession {
        pub fn try_open() -> Option<Self> {
            let candidates = [
                r"C:\Windows\System32\nvml.dll".to_string(),
                format!(
                    r"{}\NVIDIA Corporation\NVSMI\nvml.dll",
                    std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into())
                ),
            ];
            let mut module = HMODULE::default();
            for path in &candidates {
                if !std::path::Path::new(path).is_file() {
                    continue;
                }
                let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
                if let Ok(m) = unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) } {
                    if !m.is_invalid() {
                        module = m;
                        break;
                    }
                }
            }
            if module.is_invalid() {
                return None;
            }

            unsafe {
                let Some(p_init) = GetProcAddress(module, PCSTR(b"nvmlInit_v2\0".as_ptr())) else {
                    let _ = FreeLibrary(module);
                    return None;
                };
                let Some(p_shut) = GetProcAddress(module, PCSTR(b"nvmlShutdown\0".as_ptr())) else {
                    let _ = FreeLibrary(module);
                    return None;
                };
                let Some(p_cnt) =
                    GetProcAddress(module, PCSTR(b"nvmlDeviceGetCount_v2\0".as_ptr()))
                else {
                    let _ = FreeLibrary(module);
                    return None;
                };
                let Some(p_hdl) =
                    GetProcAddress(module, PCSTR(b"nvmlDeviceGetHandleByIndex_v2\0".as_ptr()))
                else {
                    let _ = FreeLibrary(module);
                    return None;
                };
                let Some(p_temp) =
                    GetProcAddress(module, PCSTR(b"nvmlDeviceGetTemperature\0".as_ptr()))
                else {
                    let _ = FreeLibrary(module);
                    return None;
                };

                let init: FnInitV2 = std::mem::transmute(p_init);
                let shutdown: FnShutdown = std::mem::transmute(p_shut);
                let get_count: FnGetCount = std::mem::transmute(p_cnt);
                let get_handle: FnGetHandle = std::mem::transmute(p_hdl);
                let get_temp: FnGetTemp = std::mem::transmute(p_temp);
                let get_util: Option<FnGetUtil> =
                    GetProcAddress(module, PCSTR(b"nvmlDeviceGetUtilizationRates\0".as_ptr()))
                        .map(|f| std::mem::transmute(f));
                let get_name: Option<FnGetName> =
                    GetProcAddress(module, PCSTR(b"nvmlDeviceGetName\0".as_ptr()))
                        .map(|f| std::mem::transmute(f));

                if init() != 0 {
                    let _ = FreeLibrary(module);
                    return None;
                }
                let mut count: u32 = 0;
                if get_count(&mut count) != 0 || count == 0 {
                    let _ = shutdown();
                    let _ = FreeLibrary(module);
                    return None;
                }
                let mut device: *mut c_void = std::ptr::null_mut();
                if get_handle(0, &mut device) != 0 || device.is_null() {
                    let _ = shutdown();
                    let _ = FreeLibrary(module);
                    return None;
                }
                let gpu_name = get_name.and_then(|f| {
                    let mut buf = [0u8; 96];
                    if f(device, buf.as_mut_ptr(), buf.len() as u32) == 0 {
                        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
                        let s = String::from_utf8_lossy(&buf[..end]).trim().to_string();
                        if s.is_empty() { None } else { Some(s) }
                    } else {
                        None
                    }
                });
                Some(Self {
                    module,
                    shutdown,
                    device,
                    get_temp,
                    get_util,
                    gpu_name,
                })
            }
        }

        pub fn sample(&self) -> (Option<i32>, Option<u32>) {
            unsafe {
                let mut temp: u32 = 0;
                let temp_c = if (self.get_temp)(self.device, 0, &mut temp) == 0
                    && (1..=140).contains(&temp)
                {
                    Some(temp as i32)
                } else {
                    None
                };
                let util_pct = self.get_util.and_then(|f| {
                    let mut u = NvmlUtilization::default();
                    if f(self.device, &mut u) == 0 {
                        Some(u.gpu.min(100))
                    } else {
                        None
                    }
                });
                (temp_c, util_pct)
            }
        }
    }

    impl Drop for NvmlSession {
        fn drop(&mut self) {
            unsafe {
                let _ = (self.shutdown)();
                let _ = FreeLibrary(self.module);
            }
        }
    }

    /// Cached one-shot availability check for the Settings UI when the floating ball is off.
    pub fn probe_nvml_once() -> (bool, Option<i32>, Option<u32>, Option<String>) {
        static HAS_DLL: OnceLock<bool> = OnceLock::new();
        let exists = *HAS_DLL.get_or_init(|| {
            let p1 = r"C:\Windows\System32\nvml.dll";
            let p2 = format!(
                r"{}\NVIDIA Corporation\NVSMI\nvml.dll",
                std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into())
            );
            std::path::Path::new(p1).is_file() || std::path::Path::new(&p2).is_file()
        });
        if !exists {
            return (false, None, None, None);
        }
        if let Some(sess) = NvmlSession::try_open() {
            let (t, u) = sess.sample();
            let name = sess.gpu_name.clone();
            (true, t, u, name)
        } else {
            (false, None, None, None)
        }
    }

    #[inline]
    fn ft_to_u64(ft: FILETIME) -> u64 {
        ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
    }

    #[derive(Default)]
    pub struct CpuSampler {
        prev: Option<(u64, u64, u64)>,
        last_pct: u32,
    }

    impl CpuSampler {
        pub fn sample(&mut self) -> u32 {
            let mut idle = FILETIME::default();
            let mut kernel = FILETIME::default();
            let mut user = FILETIME::default();
            let ok = unsafe {
                GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_ok()
            };
            if !ok {
                return self.last_pct;
            }
            let cur = (ft_to_u64(idle), ft_to_u64(kernel), ft_to_u64(user));
            if let Some((pi, pk, pu)) = self.prev {
                let di = cur.0.saturating_sub(pi);
                let dk = cur.1.saturating_sub(pk);
                let du = cur.2.saturating_sub(pu);
                let total = dk.saturating_add(du);
                if total > 0 {
                    let busy = total.saturating_sub(di);
                    let pct = ((busy as f64 / total as f64) * 100.0).round() as u32;
                    self.last_pct = pct.min(100);
                }
            }
            self.prev = Some(cur);
            self.last_pct
        }
    }

    pub fn system_prefers_light() -> bool {
        use crate::core::types::RegHive;
        crate::core::win_util::reg::read_dword(
            RegHive::Hkcu,
            r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "AppsUseLightTheme",
            false,
        )
        .map(|v| v != 0)
        .unwrap_or(false)
    }
}

// ==================== Pure-Rust Analytical SDF Glass Renderer + GDI+ Text ====================

#[derive(Clone, Copy)]
struct Rgba {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

impl Rgba {
    const fn from_hex(rgb: u32, a: f32) -> Self {
        Self {
            r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
            g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
            b: (rgb & 0xFF) as f32 / 255.0,
            a,
        }
    }

    fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (other.r - self.r) * t,
            g: self.g + (other.g - self.g) * t,
            b: self.b + (other.b - self.b) * t,
            a: self.a + (other.a - self.a) * t,
        }
    }
}

/// Premultiplied Porter-Duff `src OVER dst`.
#[inline]
fn over_premul(dst: &mut [f32; 4], src: Rgba) {
    let sa = src.a.clamp(0.0, 1.0);
    if sa <= 1e-5 {
        return;
    }
    let inv = 1.0 - sa;
    dst[0] = src.r * sa + dst[0] * inv;
    dst[1] = src.g * sa + dst[1] * inv;
    dst[2] = src.b * sa + dst[2] * inv;
    dst[3] = sa + dst[3] * inv;
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn sd_rounded_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    let out = qx.max(0.0).hypot(qy.max(0.0));
    let inn = qx.max(qy).min(0.0);
    out + inn - r
}

#[inline]
fn sd_segment_y(px: f32, py: f32, x0: f32, y_top: f32, y_bot: f32) -> f32 {
    let cy = py.clamp(y_top, y_bot);
    (px - x0).hypot(py - cy)
}

fn ram_gradient(pct: u32, light: bool, flash: f32) -> (Rgba, Rgba) {
    let base = if pct >= 85 {
        if light {
            (Rgba::from_hex(0xE11D48, 1.0), Rgba::from_hex(0xF43F5E, 1.0))
        } else {
            (Rgba::from_hex(0xFB7185, 1.0), Rgba::from_hex(0xF43F5E, 1.0))
        }
    } else if pct >= 70 {
        if light {
            (Rgba::from_hex(0xD97706, 1.0), Rgba::from_hex(0xF59E0B, 1.0))
        } else {
            (Rgba::from_hex(0xF59E0B, 1.0), Rgba::from_hex(0xFDE047, 1.0))
        }
    } else if light {
        (Rgba::from_hex(0x0284C7, 1.0), Rgba::from_hex(0x0D9488, 1.0))
    } else {
        (Rgba::from_hex(0x38BDF8, 1.0), Rgba::from_hex(0x2DD4BF, 1.0))
    };
    if flash > 0.01 {
        let em0 = Rgba::from_hex(0x10B981, 1.0);
        let em1 = Rgba::from_hex(0x34D399, 1.0);
        (base.0.lerp(em0, flash), base.1.lerp(em1, flash))
    } else {
        base
    }
}

fn cpu_gradient(pct: u32, light: bool) -> (Rgba, Rgba) {
    if pct >= 85 {
        if light {
            (Rgba::from_hex(0xE11D48, 1.0), Rgba::from_hex(0xF43F5E, 1.0))
        } else {
            (Rgba::from_hex(0xFB7185, 1.0), Rgba::from_hex(0xF43F5E, 1.0))
        }
    } else if pct >= 65 {
        if light {
            (Rgba::from_hex(0xD97706, 1.0), Rgba::from_hex(0xF59E0B, 1.0))
        } else {
            (Rgba::from_hex(0xF59E0B, 1.0), Rgba::from_hex(0xFBBF24, 1.0))
        }
    } else if light {
        (Rgba::from_hex(0x6366F1, 1.0), Rgba::from_hex(0x0EA5E9, 1.0))
    } else {
        (Rgba::from_hex(0xA78BFA, 1.0), Rgba::from_hex(0x38BDF8, 1.0))
    }
}

fn temp_colors(temp_c: Option<i32>, light: bool) -> (Rgba, Rgba) {
    match temp_c {
        None => {
            let m = if light {
                Rgba::from_hex(0x94A3B8, 1.0)
            } else {
                Rgba::from_hex(0x64748B, 1.0)
            };
            (m, m)
        }
        Some(t) if t >= 75 => {
            if light {
                (Rgba::from_hex(0xDC2626, 1.0), Rgba::from_hex(0xF97316, 1.0))
            } else {
                (Rgba::from_hex(0xFB7185, 1.0), Rgba::from_hex(0xFB923C, 1.0))
            }
        }
        Some(t) if t >= 58 => {
            if light {
                (Rgba::from_hex(0xD97706, 1.0), Rgba::from_hex(0xF59E0B, 1.0))
            } else {
                (Rgba::from_hex(0xF59E0B, 1.0), Rgba::from_hex(0xFDE047, 1.0))
            }
        }
        Some(_) => {
            if light {
                (Rgba::from_hex(0x059669, 1.0), Rgba::from_hex(0x0EA5E9, 1.0))
            } else {
                (Rgba::from_hex(0x34D399, 1.0), Rgba::from_hex(0x2DD4BF, 1.0))
            }
        }
    }
}

/// Evaluates an anti-aliased circular progress ring starting at 12 o'clock clockwise with
/// mathematically exact circular rounded end-caps, angular sweep gradient, and soft neon halo.
#[inline]
fn blend_ring(
    dst: &mut [f32; 4],
    px: f32,
    py: f32,
    cx: f32,
    cy: f32,
    radius: f32,
    stroke: f32,
    frac: f32,
    c0: Rgba,
    c1: Rgba,
    light: bool,
    aa: f32,
) {
    let dx = px - cx;
    let dy = py - cy;
    let r = dx.hypot(dy);
    let half_w = stroke * 0.5;
    let ring_d = (r - radius).abs() - half_w;

    // Early reject outside halo radius for speed.
    if ring_d > 7.0 {
        return;
    }

    // Track ring
    let track_a = smoothstep(aa, -aa, ring_d);
    if track_a > 0.0 {
        let track_col = if light {
            Rgba::from_hex(0x0F172A, 0.10 * track_a)
        } else {
            Rgba::from_hex(0xE2E8F0, 0.11 * track_a)
        };
        over_premul(dst, track_col);
    }

    let frac = frac.clamp(0.0, 1.0);
    if frac <= 0.005 {
        return;
    }

    let tau = std::f32::consts::TAU;
    let sweep = (frac * tau).max(0.04);
    // Angle clockwise from 12 o'clock (0..TAU).
    let mut ang = dx.atan2(-dy);
    if ang < 0.0 {
        ang += tau;
    }

    let (arc_d, grad_t) = if frac >= 0.995 {
        (ring_d, ang / tau)
    } else if ang <= sweep {
        (ring_d, (ang / sweep).clamp(0.0, 1.0))
    } else {
        // Distance to start cap (0, -radius) and end cap (radius*sin(sweep), -radius*cos(sweep)).
        let d_start = dx.hypot(dy + radius) - half_w;
        let ex = radius * sweep.sin();
        let ey = -radius * sweep.cos();
        let d_end = (dx - ex).hypot(dy - ey) - half_w;
        if d_start <= d_end {
            (d_start, 0.0)
        } else {
            (d_end, 1.0)
        }
    };

    let col = c0.lerp(c1, grad_t);

    // Soft outer glow aura (stronger on obsidian dark glass, gentler on frosted porcelain).
    if arc_d > -0.2 && arc_d < 6.5 {
        let g = arc_d.max(0.0);
        let sigma = if light { 2.0 } else { 2.6 };
        let strength = if light { 0.11 } else { 0.24 };
        let ga = strength * (-g * g / (2.0 * sigma * sigma)).exp();
        over_premul(dst, Rgba { a: ga, ..col });
    }

    // Crisp anti-aliased active arc stroke.
    let fill_a = smoothstep(aa, -aa, arc_d);
    if fill_a > 0.0 {
        over_premul(dst, Rgba { a: fill_a, ..col });
    }
}

/// Evaluates a sleek glowing thermometer glyph for the capsule temperature slot.
#[inline]
fn blend_thermometer(
    dst: &mut [f32; 4],
    px: f32,
    py: f32,
    cx: f32,
    top_y: f32,
    bulb_y: f32,
    temp_c: Option<i32>,
    c0: Rgba,
    c1: Rgba,
    light: bool,
    aa: f32,
) {
    if (px - cx).abs() > 11.0 || py < top_y - 8.0 || py > bulb_y + 11.0 {
        return;
    }
    let stem_r = 2.65;
    let bulb_r = 4.55;
    let d_stem = sd_segment_y(px, py, cx, top_y, bulb_y) - stem_r;
    let d_bulb = (px - cx).hypot(py - bulb_y) - bulb_r;
    let d_outer = d_stem.min(d_bulb);

    // Glass track outline / cavity
    let outer_a = smoothstep(aa, -aa, d_outer);
    if outer_a > 0.0 {
        let track = if light {
            Rgba::from_hex(0x0F172A, 0.12 * outer_a)
        } else {
            Rgba::from_hex(0xE2E8F0, 0.13 * outer_a)
        };
        over_premul(dst, track);
    }

    // Inner glowing mercury column + bulb
    let level = temp_c
        .map(|t| ((t as f32 - 22.0) / 66.0).clamp(0.18, 1.0))
        .unwrap_or(0.0);
    let inner_bulb_r = 2.95;
    let d_ibulb = (px - cx).hypot(py - bulb_y) - inner_bulb_r;
    let d_fill = if level > 0.0 {
        let fill_top = bulb_y - 2.0 - level * ((bulb_y - 2.0) - (top_y + 0.6));
        let d_istem = sd_segment_y(px, py, cx, fill_top, bulb_y) - 1.35;
        d_ibulb.min(d_istem)
    } else {
        d_ibulb
    };

    let t_grad = ((bulb_y - py) / (bulb_y - top_y).max(1.0)).clamp(0.0, 1.0);
    let col = c0.lerp(c1, t_grad);

    if temp_c.is_some() && d_fill > -0.2 && d_fill < 6.0 {
        let g = d_fill.max(0.0);
        let ga = (if light { 0.12 } else { 0.28 }) * (-g * g / (2.0 * 2.4 * 2.4)).exp();
        over_premul(dst, Rgba { a: ga, ..col });
    }
    let fa = smoothstep(aa, -aa, d_fill);
    if fa > 0.0 {
        over_premul(dst, Rgba { a: fa, ..col });
    }
}

pub struct RenderOptions<'a> {
    pub glass_tint: Option<u32>,
    pub style: &'a str,
    pub show_ip: bool,
    pub light: bool,
    pub hovered: bool,
    /// `0.0..=1.0` emerald pulse after manual/quick memory trim.
    pub trim_flash: f32,
    /// `0.0..=1.0` amber pulse when IP just changed.
    pub ip_flash: f32,
    pub dpi_scale: f32,
    pub telemetry: &'a FloatBallTelemetry,
}

/// Renders the entire glassmorphic floating widget into a top-down premultiplied BGRA buffer
/// (`width * height * 4` bytes, matching both `CreateDIBSection` and GDI+ `PixelFormat32bppPARGB`).
pub fn render_widget_bgra(opts: &RenderOptions<'_>) -> (i32, i32, Vec<u8>) {
    let scale = opts.dpi_scale.clamp(0.75, 4.5);
    let (cw_dip, ch_dip) = canvas_dip_size(opts.style, opts.show_ip);
    let width = (cw_dip * scale).round().max(16.0) as i32;
    let height = (ch_dip * scale).round().max(16.0) as i32;
    let mut buf = vec![0u8; (width as usize) * (height as usize) * 4];
    render_widget_into(&mut buf, width, height, opts);
    (width, height, buf)
}

fn ip_status_dot_color(
    online: bool,
    mismatch: bool,
    ip_flash: f32,
    has_ip: bool,
    light: bool,
) -> Rgba {
    if !online || mismatch {
        return if light {
            Rgba::from_hex(0xDC2626, 1.0)
        } else {
            Rgba::from_hex(0xFB7185, 1.0)
        };
    }
    if ip_flash > 0.05 {
        return if light {
            Rgba::from_hex(0xD97706, 1.0)
        } else {
            Rgba::from_hex(0xFBBF24, 1.0)
        };
    }
    if !has_ip {
        return if light {
            Rgba::from_hex(0x94A3B8, 1.0)
        } else {
            Rgba::from_hex(0x64748B, 1.0)
        };
    }
    if light {
        Rgba::from_hex(0x0284C7, 1.0)
    } else {
        Rgba::from_hex(0x38BDF8, 1.0)
    }
}

fn render_widget_into(buf: &mut [u8], width: i32, height: i32, opts: &RenderOptions<'_>) {
    let scale = opts.dpi_scale.clamp(0.75, 4.5);
    let inv_scale = 1.0 / scale;
    let aa = 0.65 * inv_scale;
    let is_orb = opts.style == "orb";
    let show_ip = opts.show_ip;
    let light = opts.light;
    let flash = opts.trim_flash.clamp(0.0, 1.0);
    let ip_flash = opts.ip_flash.clamp(0.0, 1.0);

    let (bl, bt, br, bb) = body_dip_rect(opts.style, show_ip);
    let bw = br - bl;
    let bh = bb - bt;
    let bcx = (bl + br) * 0.5;
    let bcy = (bt + bb) * 0.5;
    let hx = bw * 0.5;
    let hy = bh * 0.5;
    let corner_r = if is_orb { hx } else { hy };

    let (pl, pt_y, pr, pb_y) = orb_ip_pill_rect();
    let pcx = (pl + pr) * 0.5;
    let pcy = (pt_y + pb_y) * 0.5;
    let phx = (pr - pl) * 0.5;
    let phy = (pb_y - pt_y) * 0.5;

    let tel = opts.telemetry;
    let (ram_c0, ram_c1) = ram_gradient(tel.ram_percent, light, flash);
    let (cpu_c0, cpu_c1) = cpu_gradient(tel.cpu_percent, light);
    let (tmp_c0, tmp_c1) = temp_colors(tel.display_temp_c, light);
    let ip_dot = ip_status_dot_color(
        tel.ip_online,
        tel.ip_mismatch,
        ip_flash,
        tel.display_ip.is_some(),
        light,
    );
    let ip_alert_hex = 0xF59E0B;
    let ip_alert_rim = 0xFBBF24;

    let ram_frac = tel.ram_percent.min(100) as f32 / 100.0;
    let cpu_frac = tel.cpu_percent.min(100) as f32 / 100.0;

    // Glass surface palette
    let (bg_top, bg_bot) = if light {
        (
            Rgba::from_hex(0xFCFDFF, 0.94),
            Rgba::from_hex(0xE9F0F8, 0.92),
        )
    } else {
        (
            Rgba::from_hex(0x1C2536, 0.91),
            Rgba::from_hex(0x0C111B, 0.93),
        )
    };

    let bg_top = match opts.glass_tint {
        Some(rgb) => bg_top.lerp(Rgba::from_hex(rgb, bg_top.a), if light { 0.14 } else { 0.19 }),
        None => bg_top,
    };
    let w_usize = width as usize;
    for y in 0..height {
        let py = (y as f32 + 0.5) * inv_scale;
        let row_off = (y as usize) * w_usize * 4;
        for x in 0..width {
            let px = (x as f32 + 0.5) * inv_scale;
            let mut acc = [0.0f32; 4];

            let d_body = sd_rounded_box(px, py, bcx, bcy, hx, hy, corner_r);

            // 1. Dual-layer realistic drop shadow (outside the shape).
            if d_body > -1.0 {
                let d_contact = sd_rounded_box(px, py - 1.5, bcx, bcy, hx, hy, corner_r).max(0.0);
                let d_ambient = sd_rounded_box(px, py - 4.2, bcx, bcy, hx - 0.5, hy - 0.5, corner_r - 0.5).max(0.0);
                let sh_c = (if light { 0.14 } else { 0.30 })
                    * (-d_contact * d_contact / (2.0 * 2.0 * 2.0)).exp();
                let sh_a = (if light { 0.16 } else { 0.32 })
                    * (-d_ambient * d_ambient / (2.0 * 5.8 * 5.8)).exp();
                let sh_col = if light {
                    Rgba::from_hex(0x0F172A, (sh_c + sh_a).min(0.42))
                } else {
                    Rgba::from_hex(0x020617, (sh_c + sh_a).min(0.62))
                };
                over_premul(&mut acc, sh_col);
            }

            // Soft emerald trim pulse halo outside edge.
            if flash > 0.01 && d_body > -0.5 && d_body < 8.5 {
                let g = d_body.max(0.0);
                let fa = 0.42 * flash * (-g * g / (2.0 * 3.2 * 3.2)).exp();
                over_premul(&mut acc, Rgba::from_hex(0x10B981, fa));
            }
            // Amber IP-change alert halo outside capsule/orb edge.
            let alert_glow = ip_flash.max(if tel.ip_mismatch && show_ip { 0.35 } else { 0.0 });
            if alert_glow > 0.01 && d_body > -0.5 && d_body < 8.5 {
                let g = d_body.max(0.0);
                let fa = 0.42 * alert_glow * (-g * g / (2.0 * 3.3 * 3.3)).exp();
                over_premul(&mut acc, Rgba::from_hex(ip_alert_hex, fa));
            }

            // 2. Frosted glass body fill + subtle directional sheen + ambient accent tint.
            let body_cov = smoothstep(aa, -aa, d_body);
            if body_cov > 0.0 {
                let v_t = ((py - bt) / bh).clamp(0.0, 1.0);
                let mut fill = bg_top.lerp(bg_bot, v_t);
                fill.a *= body_cov;
                over_premul(&mut acc, fill);

                // Subtle top-center curved glass specular reflection.
                let sheen_dx = (px - bcx) / (hx * 1.15);
                let sheen_dy = (py - (bt - hy * 0.25)) / (hy * 1.10);
                let sheen_r2 = sheen_dx * sheen_dx + sheen_dy * sheen_dy;
                let sheen_a = (-sheen_r2 * 1.6).exp()
                    * (if light { 0.38 } else if opts.hovered { 0.16 } else { 0.11 })
                    * body_cov;
                let sheen_col = if light {
                    Rgba::from_hex(0xFFFFFF, sheen_a)
                } else {
                    Rgba::from_hex(0x93C5FD, sheen_a)
                };
                over_premul(&mut acc, sheen_col);

                // Subtle ambient tint behind RAM gauge reflecting live load hue.
                let aura_cx = if is_orb { bcx } else { bl + 28.0 };
                let aura_cy = if is_orb { bcy } else { bcy };
                let aura_r = if is_orb { 34.0 } else { 42.0 };
                let adx = (px - aura_cx) / aura_r;
                let ady = (py - aura_cy) / aura_r;
                let aura_a = (-(adx * adx + ady * ady) * 1.9).exp()
                    * (if light { 0.06 } else { 0.09 + 0.10 * flash })
                    * body_cov;
                over_premul(&mut acc, Rgba { a: aura_a, ..ram_c0 });

                // 3. Gauges inside the body.
                if is_orb {
                    // Outer glowing RAM arc + inner thin CPU arc.
                    blend_ring(
                        &mut acc,
                        px,
                        py,
                        bcx,
                        bcy,
                        29.8,
                        3.5,
                        ram_frac,
                        ram_c0,
                        ram_c1,
                        light,
                        aa,
                    );
                    blend_ring(
                        &mut acc,
                        px,
                        py,
                        bcx,
                        bcy,
                        24.2,
                        2.05,
                        cpu_frac,
                        cpu_c0,
                        cpu_c1,
                        light,
                        aa,
                    );
                } else {
                    // RAM ring (left slot)
                    blend_ring(
                        &mut acc,
                        px,
                        py,
                        bl + 26.0,
                        bcy,
                        12.0,
                        3.0,
                        ram_frac,
                        ram_c0,
                        ram_c1,
                        light,
                        aa,
                    );

                    // CPU ring (middle slot)
                    blend_ring(
                        &mut acc,
                        px,
                        py,
                        bl + 104.5,
                        bcy,
                        12.0,
                        3.0,
                        cpu_frac,
                        cpu_c0,
                        cpu_c1,
                        light,
                        aa,
                    );

                    // Glowing capsule thermometer (right slot)
                    blend_thermometer(
                        &mut acc,
                        px,
                        py,
                        bl + 178.0,
                        bcy - 10.5,
                        bcy + 7.5,
                        tel.display_temp_c,
                        tmp_c0,
                        tmp_c1,
                        light,
                        aa,
                    );

                    // Subtle tapered vertical glass dividers between slots.
                    if py >= bt + 12.0 && py <= bb - 12.0 {
                        let dt = ((py - (bt + 12.0)) / (bh - 24.0)).clamp(0.0, 1.0);
                        let taper = (dt * std::f32::consts::PI).sin();
                        let divs: &[f32] = if show_ip {
                            &[bl + 84.5, bl + 162.5, bl + 228.5]
                        } else {
                            &[bl + 84.5, bl + 162.5]
                        };
                        for &div_x in divs {
                            let dd = (px - div_x).abs();
                            if dd < 1.2 {
                                let da = smoothstep(0.55 + aa * 0.4, 0.0, dd)
                                    * taper
                                    * (if light { 0.13 } else { 0.11 });
                                let dc = if light {
                                    Rgba::from_hex(0x0F172A, da)
                                } else {
                                    Rgba::from_hex(0xE2E8F0, da)
                                };
                                over_premul(&mut acc, dc);
                            }
                        }
                    }

                    // Glowing status indicator dot in the 4th IP slot.
                    if show_ip {
                        let dcx = bl + 240.0;
                        let dcy = bt + 33.4;
                        let dd = (px - dcx).hypot(py - dcy) - 2.35;
                        if dd < 6.0 {
                            if dd > -0.2 {
                                let g = dd.max(0.0);
                                let ga = (if light { 0.16 } else { 0.36 })
                                    * (-g * g / (2.0 * 2.1 * 2.1)).exp();
                                over_premul(&mut acc, Rgba { a: ga, ..ip_dot });
                            }
                            let da = smoothstep(aa, -aa, dd);
                            if da > 0.0 {
                                over_premul(&mut acc, Rgba { a: da, ..ip_dot });
                            }
                        }
                    }
                }

                // 4. Crisp top-bright specular inner hairline border (gives tactile glass rim).
                let rim_dist = (d_body + 0.65).abs();
                let rim_cov = smoothstep(0.60 + aa * 0.5, 0.0, rim_dist) * body_cov;
                if rim_cov > 0.0 {
                    let top_weight = (1.0 - v_t).powf(1.55);
                    let base_rim = if light {
                        let a = (0.14 + 0.72 * top_weight) * rim_cov;
                        let col = Rgba::from_hex(0x64748B, a)
                            .lerp(Rgba::from_hex(0xFFFFFF, a), top_weight);
                        Rgba { a, ..col }
                    } else {
                        let hover_boost = if opts.hovered { 0.14 } else { 0.0 };
                        let a = (0.08 + 0.25 * top_weight + hover_boost) * rim_cov;
                        Rgba::from_hex(0xDBEAFE, a.min(0.65))
                    };
                    let rim = if flash > 0.01 {
                        base_rim.lerp(Rgba::from_hex(0x34D399, (0.78 * rim_cov).min(0.88)), flash)
                    } else if alert_glow > 0.01 {
                        base_rim.lerp(
                            Rgba::from_hex(ip_alert_rim, (0.82 * rim_cov).min(0.90)),
                            alert_glow,
                        )
                    } else {
                        base_rim
                    };
                    over_premul(&mut acc, rim);
                }

                // Light mode subtle dark crisp outer 0.8px contour so white pill pops on white wallpapers.
                if light {
                    let out_d = (d_body + 0.1).abs();
                    let out_cov = smoothstep(0.45 + aa * 0.5, 0.0, out_d);
                    if out_cov > 0.0 {
                        over_premul(&mut acc, Rgba::from_hex(0x0F172A, 0.14 * out_cov));
                    }
                }
            }

            // 5. Docked mini frosted glass IP pill directly beneath the dual-ring orb.
            if is_orb && show_ip && py >= pt_y - 10.0 {
                let d_pill = sd_rounded_box(px, py, pcx, pcy, phx, phy, phy);
                if d_pill > -1.0 && d_pill < 15.0 {
                    let dc = sd_rounded_box(px, py - 1.2, pcx, pcy, phx, phy, phy).max(0.0);
                    let da = sd_rounded_box(px, py - 3.2, pcx, pcy, phx - 0.3, phy - 0.3, phy - 0.3)
                        .max(0.0);
                    let sh_c =
                        (if light { 0.12 } else { 0.26 }) * (-dc * dc / (2.0 * 1.8 * 1.8)).exp();
                    let sh_a =
                        (if light { 0.14 } else { 0.28 }) * (-da * da / (2.0 * 4.6 * 4.6)).exp();
                    let sc = if light {
                        Rgba::from_hex(0x0F172A, (sh_c + sh_a).min(0.36))
                    } else {
                        Rgba::from_hex(0x020617, (sh_c + sh_a).min(0.55))
                    };
                    over_premul(&mut acc, sc);
                }
                if alert_glow > 0.01 && d_pill > -0.5 && d_pill < 7.0 {
                    let g = d_pill.max(0.0);
                    let fa = 0.45 * alert_glow * (-g * g / (2.0 * 2.6 * 2.6)).exp();
                    over_premul(&mut acc, Rgba::from_hex(ip_alert_hex, fa));
                }
                let pill_cov = smoothstep(aa, -aa, d_pill);
                if pill_cov > 0.0 {
                    let p_vt = ((py - pt_y) / (pb_y - pt_y)).clamp(0.0, 1.0);
                    let mut pfill = bg_top.lerp(bg_bot, p_vt);
                    pfill.a *= pill_cov;
                    over_premul(&mut acc, pfill);

                    // Glowing live IP dot at left end of docked pill.
                    let pdx = pl + 11.5;
                    let pdd = (px - pdx).hypot(py - pcy) - 2.3;
                    if pdd < 5.5 {
                        if pdd > -0.2 {
                            let g = pdd.max(0.0);
                            let ga = (if light { 0.16 } else { 0.36 })
                                * (-g * g / (2.0 * 1.9 * 1.9)).exp();
                            over_premul(&mut acc, Rgba { a: ga, ..ip_dot });
                        }
                        let da = smoothstep(aa, -aa, pdd);
                        if da > 0.0 {
                            over_premul(&mut acc, Rgba { a: da, ..ip_dot });
                        }
                    }

                    let prim_d = (d_pill + 0.55).abs();
                    let prim_c = smoothstep(0.55 + aa * 0.45, 0.0, prim_d) * pill_cov;
                    if prim_c > 0.0 {
                        let tw = (1.0 - p_vt).powf(1.4);
                        let base_pr = if light {
                            Rgba::from_hex(0xFFFFFF, (0.25 + 0.60 * tw) * prim_c)
                        } else {
                            let hb = if opts.hovered { 0.12 } else { 0.0 };
                            Rgba::from_hex(0xDBEAFE, (0.10 + 0.22 * tw + hb) * prim_c)
                        };
                        let pr_col = if alert_glow > 0.01 {
                            base_pr.lerp(
                                Rgba::from_hex(ip_alert_rim, (0.85 * prim_c).min(0.92)),
                                alert_glow,
                            )
                        } else {
                            base_pr
                        };
                        over_premul(&mut acc, pr_col);
                    }
                    if light {
                        let od = (d_pill + 0.1).abs();
                        let oc = smoothstep(0.45 + aa * 0.5, 0.0, od);
                        if oc > 0.0 {
                            over_premul(&mut acc, Rgba::from_hex(0x0F172A, 0.14 * oc));
                        }
                    }
                }
            }

            // Convert premultiplied linear-ish sRGB floats to clamped premultiplied BGRA u8.
            let a_u8 = (acc[3].clamp(0.0, 1.0) * 255.0).round() as u8;
            let r_u8 = ((acc[0].clamp(0.0, 1.0) * 255.0).round() as u8).min(a_u8);
            let g_u8 = ((acc[1].clamp(0.0, 1.0) * 255.0).round() as u8).min(a_u8);
            let b_u8 = ((acc[2].clamp(0.0, 1.0) * 255.0).round() as u8).min(a_u8);
            let idx = row_off + (x as usize) * 4;
            buf[idx] = b_u8;
            buf[idx + 1] = g_u8;
            buf[idx + 2] = r_u8;
            buf[idx + 3] = a_u8;
        }
    }

    #[cfg(windows)]
    paint_gdiplus_text(buf, width, height, opts, (bl, bt, br, bb));
}

#[cfg(windows)]
thread_local! {
    static THREAD_GDIPLUS_READY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(windows)]
struct GdiplusThreadGuard {
    token: Option<usize>,
}

#[cfg(windows)]
impl GdiplusThreadGuard {
    fn start() -> Self {
        use windows::Win32::Graphics::GdiPlus::{GdiplusStartup, GdiplusStartupInput, Status};
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: windows::Win32::Foundation::FALSE,
            SuppressExternalCodecs: windows::Win32::Foundation::FALSE,
        };
        let mut token: usize = 0;
        let ok = unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) == Status(0) };
        if ok {
            THREAD_GDIPLUS_READY.with(|c| c.set(true));
            Self { token: Some(token) }
        } else {
            Self { token: None }
        }
    }
}

#[cfg(windows)]
impl Drop for GdiplusThreadGuard {
    fn drop(&mut self) {
        if let Some(token) = self.token.take() {
            THREAD_GDIPLUS_READY.with(|c| c.set(false));
            unsafe {
                windows::Win32::Graphics::GdiPlus::GdiplusShutdown(token);
            }
        }
    }
}

#[cfg(windows)]
fn paint_gdiplus_text(
    buf: &mut [u8],
    width: i32,
    height: i32,
    opts: &RenderOptions<'_>,
    body: (f32, f32, f32, f32),
) {
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::GdiPlus::{
        GdipCreateBitmapFromScan0, GdipCreateFont, GdipCreateFontFamilyFromName,
        GdipCreateSolidFill, GdipCreateStringFormat, GdipDeleteBrush, GdipDeleteFont,
        GdipDeleteFontFamily, GdipDeleteGraphics, GdipDeleteStringFormat, GdipDisposeImage,
        GdipDrawString, GdipGetImageGraphicsContext, GdipSetPixelOffsetMode,
        GdipSetSmoothingMode, GdipSetStringFormatAlign, GdipSetStringFormatFlags,
        GdipSetStringFormatLineAlign, GdipSetTextRenderingHint, GpBitmap, GpFont, GpFontFamily,
        GpGraphics, GpSolidFill, GpStringFormat, PixelOffsetModeHighQuality, RectF,
        SmoothingModeHighQuality, Status, StringAlignmentCenter, StringAlignmentNear,
        TextRenderingHintAntiAliasGridFit, UnitPixel,
    };

    const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E_200B;

    let scale = opts.dpi_scale.clamp(0.75, 4.5);
    let (bl, bt, br, bb) = body;
    let bcx = (bl + br) * 0.5;
    let bcy = (bt + bb) * 0.5;
    let light = opts.light;
    let flash = opts.trim_flash.clamp(0.0, 1.0);
    let tel = opts.telemetry;

    // GDI+ ARGB colors (0xAARRGGBB).
    let ink_primary: u32 = if light { 0xFF0F172A } else { 0xFFF8FAFC };
    let ink_muted: u32 = if light { 0xFF526075 } else { 0xFF94A3B8 };
    let ink_emerald: u32 = if light { 0xFF059669 } else { 0xFF34D399 };
    let ink_temp: u32 = match tel.display_temp_c {
        None => ink_muted,
        Some(t) if t >= 75 => {
            if light { 0xFFDC2626 } else { 0xFFFB7185 }
        }
        Some(t) if t >= 58 => {
            if light { 0xFFD97706 } else { 0xFFFBBF24 }
        }
        Some(_) => {
            if light { 0xFF059669 } else { 0xFF34D399 }
        }
    };

    unsafe {
        // Reuse the window thread's persistent GDI+ session; fall back to a scoped one-shot
        // startup only when called outside the window thread (e.g. unit tests).
        let _one_shot_guard = if THREAD_GDIPLUS_READY.with(|c| c.get()) {
            None
        } else {
            let g = GdiplusThreadGuard::start();
            if g.token.is_none() {
                return;
            }
            Some(g)
        };

        let mut bmp: *mut GpBitmap = std::ptr::null_mut();
        let st_bmp = GdipCreateBitmapFromScan0(
            width,
            height,
            width * 4,
            PIXEL_FORMAT_32BPP_PARGB,
            Some(buf.as_ptr()),
            &mut bmp,
        );
        if st_bmp != Status(0) || bmp.is_null() {
            return;
        }

        let mut gfx: *mut GpGraphics = std::ptr::null_mut();
        if GdipGetImageGraphicsContext(bmp.cast(), &mut gfx) == Status(0) && !gfx.is_null() {
            let _ = GdipSetSmoothingMode(gfx, SmoothingModeHighQuality);
            let _ = GdipSetPixelOffsetMode(gfx, PixelOffsetModeHighQuality);
            let _ = GdipSetTextRenderingHint(gfx, TextRenderingHintAntiAliasGridFit);

            let make_family = |names: &[&str]| -> *mut GpFontFamily {
                for name in names {
                    let w: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
                    let mut fam: *mut GpFontFamily = std::ptr::null_mut();
                    if GdipCreateFontFamilyFromName(
                        PCWSTR(w.as_ptr()),
                        std::ptr::null_mut(),
                        &mut fam,
                    ) == Status(0)
                        && !fam.is_null()
                    {
                        return fam;
                    }
                }
                std::ptr::null_mut()
            };

            let fam_latin = make_family(&[
                "Segoe UI Variable Display",
                "Segoe UI Variable Text",
                "Segoe UI",
                "Arial",
            ]);
            let fam_cjk = make_family(&["Microsoft YaHei UI", "Segoe UI"]);

            let draw_text = |fam: *mut GpFontFamily,
                             text: &str,
                             size_dip: f32,
                             bold: bool,
                             argb: u32,
                             x_dip: f32,
                             y_dip: f32,
                             w_dip: f32,
                             h_dip: f32,
                             center: bool| {
                if fam.is_null() {
                    return;
                }
                let mut font: *mut GpFont = std::ptr::null_mut();
                let style_flags = if bold { 1 } else { 0 }; // FontStyleBold = 1
                if GdipCreateFont(fam, size_dip * scale, style_flags, UnitPixel, &mut font)
                    != Status(0)
                    || font.is_null()
                {
                    return;
                }
                let mut fmt: *mut GpStringFormat = std::ptr::null_mut();
                // 0x00001000 = NoWrap, 0x00004000 = NoClip
                if GdipCreateStringFormat(0, 0, &mut fmt) == Status(0) && !fmt.is_null() {
                    let _ = GdipSetStringFormatFlags(fmt, 0x0000_1000 | 0x0000_4000);
                    let _ = GdipSetStringFormatAlign(
                        fmt,
                        if center {
                            StringAlignmentCenter
                        } else {
                            StringAlignmentNear
                        },
                    );
                    let _ = GdipSetStringFormatLineAlign(fmt, StringAlignmentCenter);
                }
                let mut brush: *mut GpSolidFill = std::ptr::null_mut();
                if GdipCreateSolidFill(argb, &mut brush) == Status(0) && !brush.is_null() {
                    let wtext: Vec<u16> = text.encode_utf16().collect();
                    let rect = RectF {
                        X: x_dip * scale,
                        Y: y_dip * scale,
                        Width: w_dip * scale,
                        Height: h_dip * scale,
                    };
                    let _ = GdipDrawString(
                        gfx,
                        PCWSTR(wtext.as_ptr()),
                        wtext.len() as i32,
                        font,
                        &rect,
                        fmt,
                        brush.cast(),
                    );
                    let _ = GdipDeleteBrush(brush.cast());
                }
                if !fmt.is_null() {
                    let _ = GdipDeleteStringFormat(fmt);
                }
                let _ = GdipDeleteFont(font);
            };

            let ram_str = format!("{}%", tel.ram_percent.min(100));
            let cpu_str = format!("{}%", tel.cpu_percent.min(100));
            let tmp_str = tel
                .display_temp_c
                .map(|t| format!("{t}°"))
                .unwrap_or_else(|| "—°".into());
            let show_flash_label = flash > 0.15;

            if opts.style == "orb" {
                // Center stacked typography inside 72x72 dual-ring orb.
                if show_flash_label {
                    draw_text(
                        fam_cjk,
                        "已释放",
                        7.6,
                        true,
                        ink_emerald,
                        bcx - 22.0,
                        bcy - 18.0,
                        44.0,
                        11.0,
                        true,
                    );
                } else {
                    draw_text(
                        fam_latin,
                        "RAM",
                        7.4,
                        true,
                        ink_muted,
                        bcx - 20.0,
                        bcy - 17.5,
                        40.0,
                        10.0,
                        true,
                    );
                }
                let orb_num_size = if tel.ram_percent >= 100 { 13.4 } else { 15.8 };
                draw_text(
                    fam_latin,
                    &ram_str,
                    orb_num_size,
                    true,
                    ink_primary,
                    bcx - 23.0,
                    bcy - 9.5,
                    46.0,
                    19.0,
                    true,
                );
                let sub = if let Some(t) = tel.display_temp_c {
                    format!("{t}°")
                } else {
                    format!("C{}", tel.cpu_percent.min(100))
                };
                draw_text(
                    fam_latin,
                    &sub,
                    8.6,
                    true,
                    if tel.display_temp_c.is_some() {
                        ink_temp
                    } else {
                        ink_muted
                    },
                    bcx - 20.0,
                    bcy + 7.5,
                    40.0,
                    11.0,
                    true,
                );

                // Docked mini IP pill text beneath the orb.
                if opts.show_ip {
                    let (pl, pt_y, pr, pb_y) = orb_ip_pill_rect();
                    let ip_alert_col: u32 = if light { 0xFFD97706 } else { 0xFFFBBF24 };
                    let ip_err_col: u32 = if light { 0xFFDC2626 } else { 0xFFFB7185 };
                    if opts.ip_flash > 0.62 {
                        draw_text(
                            fam_cjk,
                            ip_change_alert_text(tel.last_changed_kind.as_deref(), true),
                            9.2,
                            true,
                            ip_alert_col,
                            pl + 17.0,
                            pt_y + 1.0,
                            (pr - pl) - 23.0,
                            pb_y - pt_y - 2.0,
                            true,
                        );
                    } else if !tel.ip_online && tel.display_ip.is_none() {
                        draw_text(
                            fam_cjk,
                            "网络离线",
                            9.0,
                            true,
                            ip_err_col,
                            pl + 17.0,
                            pt_y + 1.0,
                            (pr - pl) - 23.0,
                            pb_y - pt_y - 2.0,
                            true,
                        );
                    } else {
                        let ip_text = tel.display_ip.as_deref().unwrap_or("待检测");
                        let is_cjk = tel.display_ip.is_none();
                        let sz = if ip_text.len() >= 15 {
                            8.9
                        } else if ip_text.len() >= 13 {
                            9.4
                        } else {
                            9.9
                        };
                        let col = if tel.ip_mismatch {
                            ip_err_col
                        } else if opts.ip_flash > 0.08 {
                            ip_alert_col
                        } else if tel.display_ip.is_some() {
                            ink_primary
                        } else {
                            ink_muted
                        };
                        draw_text(
                            if is_cjk { fam_cjk } else { fam_latin },
                            ip_text,
                            sz,
                            true,
                            col,
                            pl + 17.0,
                            pt_y + 1.0,
                            (pr - pl) - 23.0,
                            pb_y - pt_y - 2.0,
                            true,
                        );
                    }
                }
            } else {
                // Capsule 3-slot side-by-side labels next to rings / thermometer.
                // Slot 1: RAM
                let ram_sz = if tel.ram_percent >= 100 { 12.4 } else { 13.6 };
                draw_text(
                    fam_latin,
                    &ram_str,
                    ram_sz,
                    true,
                    ink_primary,
                    bl + 42.5,
                    bt + 9.0,
                    41.0,
                    18.0,
                    false,
                );
                if show_flash_label {
                    draw_text(
                        fam_cjk,
                        "已释放",
                        8.4,
                        true,
                        ink_emerald,
                        bl + 42.5,
                        bt + 27.0,
                        41.0,
                        13.0,
                        false,
                    );
                } else {
                    draw_text(
                        fam_latin,
                        "RAM",
                        8.3,
                        true,
                        ink_muted,
                        bl + 43.0,
                        bt + 27.0,
                        40.0,
                        13.0,
                        false,
                    );
                }

                // Slot 2: CPU
                let cpu_sz = if tel.cpu_percent >= 100 { 12.4 } else { 13.6 };
                draw_text(
                    fam_latin,
                    &cpu_str,
                    cpu_sz,
                    true,
                    ink_primary,
                    bl + 121.0,
                    bt + 9.0,
                    40.0,
                    18.0,
                    false,
                );
                draw_text(
                    fam_latin,
                    "CPU",
                    8.3,
                    true,
                    ink_muted,
                    bl + 121.5,
                    bt + 27.0,
                    40.0,
                    13.0,
                    false,
                );

                // Slot 3: TEMP (GPU or SSD)
                draw_text(
                    fam_latin,
                    &tmp_str,
                    13.6,
                    true,
                    ink_primary,
                    bl + 186.5,
                    bt + 9.0,
                    38.0,
                    18.0,
                    false,
                );
                let label = if tel.display_temp_label.is_empty() {
                    "TEMP"
                } else {
                    tel.display_temp_label.as_str()
                };
                draw_text(
                    fam_latin,
                    label,
                    8.3,
                    true,
                    ink_temp,
                    bl + 187.0,
                    bt + 27.0,
                    38.0,
                    13.0,
                    false,
                );

                // Slot 4: Live IP (when show_ip is enabled)
                if opts.show_ip {
                    let ip_alert_col: u32 = if light { 0xFFD97706 } else { 0xFFFBBF24 };
                    let ip_err_col: u32 = if light { 0xFFDC2626 } else { 0xFFFB7185 };
                    let ip_accent_col: u32 = if light { 0xFF0284C7 } else { 0xFF38BDF8 };
                    let ip_text = tel.display_ip.as_deref().unwrap_or("待检测");
                    let is_cjk_ip = tel.display_ip.is_none();
                    let ip_sz = if is_cjk_ip {
                        10.8
                    } else if ip_text.len() >= 15 {
                        9.9
                    } else if ip_text.len() >= 13 {
                        10.6
                    } else {
                        11.5
                    };
                    let ip_top_col = if tel.display_ip.is_none() {
                        ink_muted
                    } else if opts.ip_flash > 0.08 {
                        ip_alert_col
                    } else {
                        ink_primary
                    };
                    draw_text(
                        if is_cjk_ip { fam_cjk } else { fam_latin },
                        ip_text,
                        ip_sz,
                        true,
                        ip_top_col,
                        bl + 236.5,
                        bt + 9.0,
                        100.0,
                        18.0,
                        false,
                    );

                    if opts.ip_flash > 0.08 {
                        draw_text(
                            fam_cjk,
                            ip_change_alert_text(tel.last_changed_kind.as_deref(), false),
                            8.2,
                            true,
                            ip_alert_col,
                            bl + 245.5,
                            bt + 27.0,
                            88.0,
                            13.0,
                            false,
                        );
                    } else if !tel.ip_online {
                        draw_text(
                            fam_cjk,
                            "检测离线",
                            8.2,
                            true,
                            ip_err_col,
                            bl + 245.5,
                            bt + 27.0,
                            88.0,
                            13.0,
                            false,
                        );
                    } else if tel.ip_mismatch {
                        draw_text(
                            fam_cjk,
                            "偏离预期",
                            8.2,
                            true,
                            ip_err_col,
                            bl + 245.5,
                            bt + 27.0,
                            88.0,
                            13.0,
                            false,
                        );
                    } else {
                        let sub_lbl = if tel.display_ip_label.is_empty() {
                            "IP"
                        } else {
                            tel.display_ip_label.as_str()
                        };
                        let has_non_ascii = !sub_lbl.is_ascii();
                        draw_text(
                            if has_non_ascii { fam_cjk } else { fam_latin },
                            sub_lbl,
                            8.0,
                            true,
                            if tel.display_ip.is_some() {
                                ip_accent_col
                            } else {
                                ink_muted
                            },
                            bl + 245.5,
                            bt + 27.0,
                            88.0,
                            13.0,
                            false,
                        );
                    }
                }
            }

            if !fam_latin.is_null() {
                let _ = GdipDeleteFontFamily(fam_latin);
            }
            if !fam_cjk.is_null() {
                let _ = GdipDeleteFontFamily(fam_cjk);
            }
            let _ = GdipDeleteGraphics(gfx);
        }

        let _ = GdipDisposeImage(bmp.cast());
    }

    // Defensive premultiplied invariant clamp for UpdateLayeredWindow (B,G,R <= A).
    for px in buf.chunks_exact_mut(4) {
        let a = px[3];
        if px[0] > a {
            px[0] = a;
        }
        if px[1] > a {
            px[1] = a;
        }
        if px[2] > a {
            px[2] = a;
        }
    }
}

// ==================== Win32 Layered Window Thread & Manager ====================

#[cfg(windows)]
mod win_window {
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Once};
    use std::time::{Duration, Instant};

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW,
        MonitorFromPoint, MonitorFromWindow, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER,
        BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC,
        HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{
        GetDpiForMonitor, GetDpiForWindow, SetThreadDpiAwarenessContext,
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
        DispatchMessageW, EndMenu, GetCursorPos, GetMessageW, GetWindowLongPtrW, GetWindowRect,
        KillTimer, LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow,
        SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, SystemParametersInfoW,
        TrackPopupMenuEx, TranslateMessage, UpdateLayeredWindow, CS_DBLCLKS, GWL_EXSTYLE,
        GWLP_USERDATA, HMENU, HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW, IDC_HAND, MF_CHECKED,
        MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, SPI_GETWORKAREA,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_SHOWNOACTIVATE,
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD,
        TPM_RIGHTBUTTON, ULW_ALPHA, WM_APP, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED,
        WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_NULL,
        WM_RBUTTONUP, WM_SETCURSOR, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    use super::sensors::{system_prefers_light, CpuSampler, NvmlSession};
    use super::{
        canvas_dip_size, clamp_and_snap_pos, compute_effective_scale, outer_visible_dip_rect,
        pick_display_ip, pick_display_temp, render_widget_into, save_config_to_store,
        FloatBallEvent, RenderOptions, SharedState,
    };
    const WM_MOUSELEAVE: u32 = 0x02A3;
    const WM_MOUSEWHEEL: u32 = 0x020A;
    const WM_CAPTURECHANGED: u32 = 0x0215;
    const WM_CANCELMODE: u32 = 0x001F;
    const MK_CONTROL_MASK: usize = 0x0008;
    use crate::core::store::Store;
    use crate::core::types::{FloatBallConfig, FloatBallTelemetry};

    pub const MSG_APPLY_CONFIG: u32 = WM_APP + 1;
    pub const MSG_TRIM_FLASH: u32 = WM_APP + 2;
    pub const MSG_RESET_POS: u32 = WM_APP + 3;
    pub const MSG_IP_UPDATED: u32 = WM_APP + 4;
    pub const MSG_IP_ALERT: u32 = WM_APP + 5;

    const TIMER_SAMPLE: usize = 1;
    const TIMER_FLASH: usize = 2;

    const CMD_STYLE_CAPSULE: i32 = 1001;
    const CMD_STYLE_ORB: i32 = 1002;
    const CMD_TEMP_AUTO: i32 = 1010;
    const CMD_TEMP_GPU: i32 = 1011;
    const CMD_TEMP_SSD: i32 = 1012;
    const CMD_THEME_AUTO: i32 = 1020;
    const CMD_THEME_DARK: i32 = 1021;
    const CMD_THEME_LIGHT: i32 = 1022;
    const CMD_TRIM_NOW: i32 = 1030;
    const CMD_OPEN_MEMORY: i32 = 1031;
    const CMD_COPY_IP: i32 = 1032;
    const CMD_CHECK_IP_NOW: i32 = 1033;
    const CMD_OPEN_IP: i32 = 1034;
    const CMD_TOGGLE_SHOW_IP: i32 = 1035;
    const CMD_IP_AUTO: i32 = 1036;
    const CMD_IP_CN: i32 = 1044;
    const CMD_IP_PUBLIC: i32 = 1037;
    const CMD_IP_LAN: i32 = 1038;
    const CMD_TOGGLE_MASK_IP: i32 = 1039;
    const CMD_COPY_CN_IP: i32 = 1045;
    const CMD_COPY_PUB_IP: i32 = 1046;
    const CMD_TOGGLE_TOPMOST: i32 = 1040;
    const CMD_TOGGLE_LOCK: i32 = 1041;
    const CMD_TOGGLE_SNAP: i32 = 1042;
    const CMD_TOGGLE_AUTO_SCALE: i32 = 1050;
    const CMD_SCALE_85: i32 = 1051;
    const CMD_SCALE_100: i32 = 1052;
    const CMD_SCALE_125: i32 = 1053;
    const CMD_SCALE_150: i32 = 1054;
    const CMD_SCALE_175: i32 = 1055;
    const CMD_SCALE_200: i32 = 1056;
    const CMD_RESET_POS: i32 = 1043;
    const CMD_HIDE: i32 = 1099;

    const CLASS_NAME: &str = "WinDeckFloatingStatusBall";
    static REGISTER_ONCE: Once = Once::new();

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn copy_text_to_clipboard(text: &str) {
        use windows::Win32::Foundation::{GlobalFree, HANDLE};
        use windows::Win32::System::DataExchange::{
            CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
        };
        use windows::Win32::System::Memory::{
            GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
        };
        const CF_UNICODETEXT: u32 = 13;

        let wide = to_wide(text);
        let bytes = wide.len() * std::mem::size_of::<u16>();
        unsafe {
            if OpenClipboard(HWND::default()).is_err() {
                return;
            }
            let _ = EmptyClipboard();
            if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
                let ptr = GlobalLock(hmem);
                if !ptr.is_null() {
                    std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr.cast::<u16>(), wide.len());
                    let _ = GlobalUnlock(hmem);
                    if SetClipboardData(CF_UNICODETEXT, HANDLE(hmem.0)).is_err() {
                        let _ = GlobalFree(hmem);
                    }
                } else {
                    let _ = GlobalFree(hmem);
                }
            }
            let _ = CloseClipboard();
        }
    }

    struct DibSurface {
        mem_dc: HDC,
        bmp: HBITMAP,
        old_obj: windows::Win32::Graphics::Gdi::HGDIOBJ,
        bits: *mut u8,
        width: i32,
        height: i32,
    }

    impl DibSurface {
        fn create(width: i32, height: i32) -> Option<Self> {
            unsafe {
                let screen_dc = GetDC(HWND::default());
                let mem_dc = CreateCompatibleDC(screen_dc);
                ReleaseDC(HWND::default(), screen_dc);
                if mem_dc.is_invalid() {
                    return None;
                }
                let mut bmi: BITMAPINFO = zeroed();
                bmi.bmiHeader = BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height, // top-down DIB matches GDI+ PixelFormat32bppPARGB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..zeroed()
                };
                let mut bits: *mut c_void = std::ptr::null_mut();
                let bmp =
                    CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
                if bmp.is_invalid() || bits.is_null() {
                    let _ = DeleteDC(mem_dc);
                    return None;
                }
                let old_obj = SelectObject(mem_dc, bmp);
                Some(Self {
                    mem_dc,
                    bmp,
                    old_obj,
                    bits: bits.cast::<u8>(),
                    width,
                    height,
                })
            }
        }

        fn slice_mut(&mut self) -> &mut [u8] {
            unsafe {
                std::slice::from_raw_parts_mut(
                    self.bits,
                    (self.width as usize) * (self.height as usize) * 4,
                )
            }
        }
    }

    impl Drop for DibSurface {
        fn drop(&mut self) {
            unsafe {
                if !self.mem_dc.is_invalid() {
                    let _ = SelectObject(self.mem_dc, self.old_obj);
                    let _ = DeleteObject(self.bmp);
                    let _ = DeleteDC(self.mem_dc);
                }
            }
        }
    }

    fn query_monitor_scale_for_hmon(hmon: HMONITOR, cfg: &FloatBallConfig, fallback_dpi: u32) -> f32 {
        unsafe {
            let mut mi: MONITORINFO = zeroed();
            mi.cbSize = size_of::<MONITORINFO>() as u32;
            let (mw, mh) = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                (
                    (mi.rcMonitor.right - mi.rcMonitor.left).max(1),
                    (mi.rcMonitor.bottom - mi.rcMonitor.top).max(1),
                )
            } else {
                (1920, 1080)
            };
            let mut dpi_x: u32 = 0;
            let mut dpi_y: u32 = 0;
            let dpi = if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
                && dpi_x >= 72
            {
                dpi_x
            } else if fallback_dpi >= 72 {
                fallback_dpi
            } else {
                96
            };
            let (cw_dip, _) = canvas_dip_size(&cfg.style, cfg.show_ip);
            compute_effective_scale(mw, mh, dpi, cfg.auto_scale, cfg.scale_percent, cw_dip)
        }
    }

    pub fn preview_effective_scale_percent(cfg: &FloatBallConfig) -> u32 {
        unsafe {
            let hmon = match (cfg.pos_x, cfg.pos_y) {
                (Some(x), Some(y)) => {
                    MonitorFromPoint(POINT { x: x + 60, y: y + 30 }, MONITOR_DEFAULTTONEAREST)
                }
                _ => MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY),
            };
            (query_monitor_scale_for_hmon(hmon, cfg, 96) * 100.0).round() as u32
        }
    }

    struct WindowCtx {
        shared: Arc<SharedState>,
        store: Arc<Store>,
        config: FloatBallConfig,
        telemetry: FloatBallTelemetry,
        cpu: CpuSampler,
        nvml: Option<NvmlSession>,
        last_ssd_poll: Option<Instant>,
        last_ssd_temp: Option<i32>,
        last_lan_poll: Option<Instant>,
        local_net: crate::core::ip_guard::LocalIpv4Detection,
        dpi_scale: f32,
        dib: Option<DibSurface>,
        hovered: bool,
        tracking_leave: bool,
        mouse_down: bool,
        dragging: bool,
        drag_cursor_start: POINT,
        drag_win_start: POINT,
        flash_until: Option<Instant>,
        ip_flash_until: Option<Instant>,
        last_interval_ms: u32,
        in_menu: bool,
        pending_close: bool,
    }

    impl WindowCtx {
        fn current_px_size(&self) -> (i32, i32) {
            let (cw, ch) = canvas_dip_size(&self.config.style, self.config.show_ip);
            (
                (cw * self.dpi_scale).round().max(16.0) as i32,
                (ch * self.dpi_scale).round().max(16.0) as i32,
            )
        }

        fn padding_px(&self) -> (i32, i32, i32, i32) {
            let (cw, ch) = canvas_dip_size(&self.config.style, self.config.show_ip);
            let (bl, bt, br, bb) = outer_visible_dip_rect(&self.config.style, self.config.show_ip);
            (
                (bl * self.dpi_scale).round() as i32,
                (bt * self.dpi_scale).round() as i32,
                ((cw - br) * self.dpi_scale).round() as i32,
                ((ch - bb) * self.dpi_scale).round() as i32,
            )
        }

        fn default_origin(&self) -> (i32, i32) {
            let mut work = RECT::default();
            unsafe {
                let _ = SystemParametersInfoW(
                    SPI_GETWORKAREA,
                    0,
                    Some((&mut work as *mut RECT).cast::<c_void>()),
                    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
                );
            }
            if work.right <= work.left || work.bottom <= work.top {
                work = RECT {
                    left: 0,
                    top: 0,
                    right: 1920,
                    bottom: 1040,
                };
            }
            let (w, h) = self.current_px_size();
            let (_, _, pad_r, pad_b) = self.padding_px();
            let margin = (22.0 * self.dpi_scale).round() as i32;
            (
                work.right - margin - (w - pad_r),
                work.bottom - margin - (h - pad_b),
            )
        }

        fn clamp_to_nearest_monitor(&self, x: i32, y: i32, allow_snap: bool) -> (i32, i32) {
            let (w, h) = self.current_px_size();
            let (pl, pt, pr, pb) = self.padding_px();
            let center = POINT {
                x: x + w / 2,
                y: y + h / 2,
            };
            let work = unsafe {
                let hmon = MonitorFromPoint(center, MONITOR_DEFAULTTOPRIMARY);
                let mut mi: MONITORINFO = zeroed();
                mi.cbSize = size_of::<MONITORINFO>() as u32;
                if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    mi.rcWork
                } else {
                    RECT {
                        left: 0,
                        top: 0,
                        right: 1920,
                        bottom: 1040,
                    }
                }
            };
            let snap_dist = (18.0 * self.dpi_scale).round() as i32;
            clamp_and_snap_pos(
                x,
                y,
                w,
                h,
                pl,
                pt,
                pr,
                pb,
                work.left,
                work.top,
                work.right,
                work.bottom,
                allow_snap && self.config.snap_to_edge,
                snap_dist,
            )
        }

        fn sync_scale_for_hmon(&mut self, hmon: HMONITOR, fallback_dpi: u32) -> bool {
            let next = query_monitor_scale_for_hmon(hmon, &self.config, fallback_dpi);
            let changed = (next - self.dpi_scale).abs() > 0.005;
            self.dpi_scale = next;
            let eff_pct = (next * 100.0).round() as u32;
            if self.telemetry.effective_scale_percent != eff_pct {
                self.telemetry.effective_scale_percent = eff_pct;
                self.shared.telemetry.lock().effective_scale_percent = eff_pct;
            }
            changed
        }

        fn sync_scale_for_window(&mut self, hwnd: HWND) -> bool {
            unsafe {
                let mut wr = RECT::default();
                let hmon = if GetWindowRect(hwnd, &mut wr).is_ok() {
                    let center = POINT {
                        x: (wr.left + wr.right) / 2,
                        y: (wr.top + wr.bottom) / 2,
                    };
                    MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST)
                } else {
                    MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY)
                };
                let fb_dpi = GetDpiForWindow(hwnd);
                self.sync_scale_for_hmon(hmon, fb_dpi)
            }
        }

        fn ensure_visible_after_display_change(&mut self, hwnd: HWND) {
            let mut wr = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut wr).is_err() } {
                return;
            }
            let (old_w, old_h) = ((wr.right - wr.left).max(1), (wr.bottom - wr.top).max(1));
            let scale_changed = self.sync_scale_for_window(hwnd);
            let (new_w, new_h) = self.current_px_size();
            let cand_x = wr.left - (new_w - old_w) / 2;
            let cand_y = wr.top - (new_h - old_h) / 2;
            let (nx, ny) = self.clamp_to_nearest_monitor(cand_x, cand_y, false);
            if scale_changed || nx != wr.left || ny != wr.top {
                self.paint_at(hwnd, Some(POINT { x: nx, y: ny }));
                self.config.pos_x = Some(nx);
                self.config.pos_y = Some(ny);
                self.persist_and_notify();
            }
        }

        fn resize_keep_center_and_paint(&mut self, hwnd: HWND, old_w: i32, old_h: i32, allow_snap: bool) {
            let mut wr = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut wr).is_ok() } {
                let (new_w, new_h) = self.current_px_size();
                let cand_x = wr.left - (new_w - old_w) / 2;
                let cand_y = wr.top - (new_h - old_h) / 2;
                let (nx, ny) = self.clamp_to_nearest_monitor(cand_x, cand_y, allow_snap);
                self.paint_at(hwnd, Some(POINT { x: nx, y: ny }));
                self.config.pos_x = Some(nx);
                self.config.pos_y = Some(ny);
            } else {
                self.paint(hwnd);
            }
        }

        /// Resolves `is_light` from float-ball theme or WinDeck's active app theme.
        fn resolve_is_light(&self) -> bool {
            match self.config.theme.as_str() {
                "light" => true,
                "dark" => false,
                _ => {
                    let app_theme = self.shared.app_theme.lock().theme.clone();
                    match app_theme.as_str() {
                        "light" => true,
                        "dark" => false,
                        _ => system_prefers_light(),
                    }
                }
            }
        }

        fn sample_telemetry(&mut self, force_ssd: bool) {
            let (total, used, ram_pct) = crate::core::system_info::memory_info();
            let cpu_pct = self.cpu.sample();
            let (gpu_temp, gpu_util, gpu_name) = if let Some(ref nv) = self.nvml {
                let (t, u) = nv.sample();
                (t, u, nv.gpu_name.clone())
            } else {
                (None, None, None)
            };

            let should_poll_ssd = force_ssd
                || self
                    .last_ssd_poll
                    .map(|t| t.elapsed() >= Duration::from_secs(10))
                    .unwrap_or(true);
            if should_poll_ssd {
                self.last_ssd_temp = crate::core::hardware::query_primary_nvme_temperature_c();
                self.last_ssd_poll = Some(Instant::now());
            }

            // Pure local zero-packet physical LAN / TUN IP refresh every 5s (no outbound traffic).
            let should_poll_lan = force_ssd
                || self
                    .last_lan_poll
                    .map(|t| t.elapsed() >= Duration::from_secs(5))
                    .unwrap_or(true);
            if should_poll_lan {
                self.local_net = crate::core::ip_guard::detect_local_ipv4_detailed();
                self.last_lan_poll = Some(Instant::now());
            }

            let ip_snap = self.shared.ip_snapshot.lock().clone();
            let has_local = self.local_net.lan_ip.is_some();
            let eff_lan = if has_local {
                self.local_net.lan_ip.clone()
            } else {
                ip_snap.lan_ip.clone()
            };
            let eff_adapter = if has_local {
                self.local_net.lan_adapter.clone()
            } else {
                ip_snap.lan_adapter.clone()
            };
            let eff_tun = if has_local {
                self.local_net.lan_is_tun
            } else {
                ip_snap.lan_is_tun
            };
            let eff_tun_ip = if has_local {
                self.local_net.tun_ip.clone()
            } else {
                ip_snap.tun_ip.clone()
            };
            let eff_tun_adapter = if has_local {
                self.local_net.tun_adapter.clone()
            } else {
                ip_snap.tun_adapter.clone()
            };
            let flash_active = self
                .ip_flash_until
                .map(|u| Instant::now() < u)
                .unwrap_or(false);

            let (disp_t, disp_lbl) =
                pick_display_temp(&self.config.temp_source, gpu_temp, self.last_ssd_temp);
            let (disp_ip, disp_ip_lbl, ip_online, ip_mismatch) = pick_display_ip(
                &self.config.ip_display,
                &ip_snap,
                eff_lan.as_deref(),
                eff_tun,
                self.config.mask_ip,
                flash_active,
            );

            self.telemetry = FloatBallTelemetry {
                ram_percent: ram_pct.min(100),
                ram_used_bytes: used,
                ram_total_bytes: total,
                cpu_percent: cpu_pct.min(100),
                gpu_temp_c: gpu_temp,
                gpu_util_percent: gpu_util,
                gpu_name,
                ssd_temp_c: self.last_ssd_temp,
                display_temp_c: disp_t,
                display_temp_label: disp_lbl.to_string(),
                cn_ip: ip_snap.cn_ip,
                cn_ip_country: ip_snap.cn_country,
                cn_ip_location: if ip_snap.cn_location.is_empty() {
                    None
                } else {
                    Some(ip_snap.cn_location)
                },
                public_ip: ip_snap.public_ip,
                public_ip_country: ip_snap.public_country,
                public_ip_location: if ip_snap.public_location.is_empty() {
                    None
                } else {
                    Some(ip_snap.public_location)
                },
                lan_ip: eff_lan,
                lan_adapter: eff_adapter,
                tun_ip: eff_tun_ip,
                tun_adapter: eff_tun_adapter,
                last_changed_kind: ip_snap.last_changed_kind,
                display_ip: disp_ip,
                display_ip_label: disp_ip_lbl,
                ip_online,
                ip_mismatch,
                effective_scale_percent: (self.dpi_scale * 100.0).round() as u32,
            };
            *self.shared.telemetry.lock() = self.telemetry.clone();
            self.shared
                .nvml_available
                .store(self.nvml.is_some(), Ordering::Relaxed);
            self.shared
                .nvme_temp_available
                .store(self.last_ssd_temp.is_some(), Ordering::Relaxed);
        }

        fn refresh_ip_fields_only(&mut self) {
            let ip_snap = self.shared.ip_snapshot.lock().clone();
            let has_snap_lan = ip_snap.lan_ip.is_some();
            let eff_lan = if has_snap_lan {
                ip_snap.lan_ip.clone()
            } else {
                self.local_net.lan_ip.clone()
            };
            let eff_adapter = if has_snap_lan {
                ip_snap.lan_adapter.clone()
            } else {
                self.local_net.lan_adapter.clone()
            };
            let eff_tun = if has_snap_lan {
                ip_snap.lan_is_tun
            } else {
                self.local_net.lan_is_tun
            };
            let eff_tun_ip = if has_snap_lan {
                ip_snap.tun_ip.clone()
            } else {
                self.local_net.tun_ip.clone()
            };
            let eff_tun_adapter = if has_snap_lan {
                ip_snap.tun_adapter.clone()
            } else {
                self.local_net.tun_adapter.clone()
            };
            let flash_active = self
                .ip_flash_until
                .map(|u| Instant::now() < u)
                .unwrap_or(false);
            let (disp_ip, disp_ip_lbl, ip_online, ip_mismatch) = pick_display_ip(
                &self.config.ip_display,
                &ip_snap,
                eff_lan.as_deref(),
                eff_tun,
                self.config.mask_ip,
                flash_active,
            );
            self.telemetry.cn_ip = ip_snap.cn_ip;
            self.telemetry.cn_ip_country = ip_snap.cn_country;
            self.telemetry.cn_ip_location = if ip_snap.cn_location.is_empty() {
                None
            } else {
                Some(ip_snap.cn_location)
            };
            self.telemetry.public_ip = ip_snap.public_ip;
            self.telemetry.public_ip_country = ip_snap.public_country;
            self.telemetry.public_ip_location = if ip_snap.public_location.is_empty() {
                None
            } else {
                Some(ip_snap.public_location)
            };
            self.telemetry.lan_ip = eff_lan;
            self.telemetry.lan_adapter = eff_adapter;
            self.telemetry.tun_ip = eff_tun_ip;
            self.telemetry.tun_adapter = eff_tun_adapter;
            self.telemetry.last_changed_kind = ip_snap.last_changed_kind;
            self.telemetry.display_ip = disp_ip;
            self.telemetry.display_ip_label = disp_ip_lbl;
            self.telemetry.ip_online = ip_online;
            self.telemetry.ip_mismatch = ip_mismatch;
            *self.shared.telemetry.lock() = self.telemetry.clone();
        }

        fn active_flash_strengths(&mut self, hwnd: HWND) -> (f32, f32) {
            let now = Instant::now();
            let trim_s = match self.flash_until {
                Some(until) if now < until => {
                    let rem = (until - now).as_secs_f32();
                    (rem / 1.35).clamp(0.0, 1.0).powf(0.75)
                }
                Some(_) => {
                    self.flash_until = None;
                    0.0
                }
                None => 0.0,
            };
            let ip_s = match self.ip_flash_until {
                Some(until) if now < until => {
                    let rem = (until - now).as_secs_f32();
                    let env = (rem / 6.0).clamp(0.0, 1.0).powf(0.65);
                    let pulse = 0.65 + 0.35 * (rem * 4.2).sin().abs();
                    (env * pulse).clamp(0.0, 1.0)
                }
                Some(_) => {
                    self.ip_flash_until = None;
                    self.refresh_ip_fields_only();
                    0.0
                }
                None => 0.0,
            };
            if self.flash_until.is_none() && self.ip_flash_until.is_none() {
                unsafe {
                    let _ = KillTimer(hwnd, TIMER_FLASH);
                }
            }
            (trim_s, ip_s)
        }

        fn paint(&mut self, hwnd: HWND) {
            self.paint_at(hwnd, None);
        }

        fn paint_at(&mut self, hwnd: HWND, dst_pos: Option<POINT>) {
            let (w, h) = self.current_px_size();
            let recreate = match self.dib {
                Some(ref d) => d.width != w || d.height != h,
                None => true,
            };
            if recreate {
                self.dib = DibSurface::create(w, h);
            }
            let (flash, ip_flash) = self.active_flash_strengths(hwnd);
            let light = self.resolve_is_light();
            let opts = RenderOptions {
                glass_tint: self.shared.app_theme.lock().tint(chrono::Local::now().date_naive()),
                style: &self.config.style,
                show_ip: self.config.show_ip,
                light,
                hovered: self.hovered,
                trim_flash: flash,
                ip_flash,
                dpi_scale: self.dpi_scale,
                telemetry: &self.telemetry,
            };
            let Some(ref mut dib) = self.dib else {
                return;
            };
            render_widget_into(dib.slice_mut(), w, h, &opts);

            let alpha = ((self.config.opacity_percent.clamp(60, 100) as f32 / 100.0) * 255.0)
                .round() as u8;
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: alpha,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let pt_src = POINT { x: 0, y: 0 };
            let size = SIZE { cx: w, cy: h };
            unsafe {
                let screen_dc = GetDC(HWND::default());
                let _ = UpdateLayeredWindow(
                    hwnd,
                    screen_dc,
                    dst_pos.as_ref().map(|p| p as *const POINT),
                    Some(&size),
                    dib.mem_dc,
                    Some(&pt_src),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
                ReleaseDC(HWND::default(), screen_dc);
            }
        }

        fn apply_window_styles(&mut self, hwnd: HWND) {
            unsafe {
                let mut ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                ex |= WS_EX_LAYERED.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0;
                if self.config.click_through {
                    ex |= WS_EX_TRANSPARENT.0;
                } else {
                    ex &= !WS_EX_TRANSPARENT.0;
                }
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex as isize);

                let z = if self.config.always_on_top {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                };
                let _ = SetWindowPos(hwnd, z, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);

                let want_ms = self.config.interval_secs.clamp(1, 5) * 1000;
                if want_ms != self.last_interval_ms {
                    let _ = SetTimer(hwnd, TIMER_SAMPLE, want_ms, None);
                    self.last_interval_ms = want_ms;
                }
            }
        }

        fn persist_and_notify(&self) {
            *self.shared.config.lock() = self.config.clone();
            let _ = save_config_to_store(&self.store, &self.config);
            if let Some(cb) = self.shared.callback.lock().clone() {
                let cfg = self.config.clone();
                std::thread::spawn(move || cb(FloatBallEvent::ConfigChanged(cfg)));
            }
        }

        fn emit_event(&self, ev: FloatBallEvent) {
            if let Some(cb) = self.shared.callback.lock().clone() {
                std::thread::spawn(move || cb(ev));
            }
        }

        fn prepare_context_menu(
            &self,
        ) -> Option<(HMENU, Option<String>, Option<String>, Option<String>)> {
            unsafe {
                let Ok(hmenu) = CreatePopupMenu() else {
                    return None;
                };
                let add_info = |label: &str| {
                    let w = to_wide(label);
                    let _ = AppendMenuW(hmenu, MF_STRING | MF_GRAYED, 0, PCWSTR(w.as_ptr()));
                };
                let add_item = |id: i32, label: &str, checked: bool| {
                    let w = to_wide(label);
                    let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
                    let _ = AppendMenuW(hmenu, flags, id as usize, PCWSTR(w.as_ptr()));
                };
                let add_sep = || {
                    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
                };

                let used_gb = self.telemetry.ram_used_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
                let total_gb = self.telemetry.ram_total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
                add_info(&format!(
                    "内存 {}%  ({used_gb:.1} / {total_gb:.1} GB)",
                    self.telemetry.ram_percent
                ));
                add_info(&format!("CPU 占用 {}%", self.telemetry.cpu_percent));
                if let Some(gt) = self.telemetry.gpu_temp_c {
                    let util = self
                        .telemetry
                        .gpu_util_percent
                        .map(|u| format!(" · {u}%"))
                        .unwrap_or_default();
                    add_info(&format!("GPU 温度 {gt}°C{util}"));
                }
                if let Some(st) = self.telemetry.ssd_temp_c {
                    add_info(&format!("SSD 温度 {st}°C (NVMe)"));
                }
                if let Some(ref cip) = self.telemetry.cn_ip {
                    let shown = if self.config.mask_ip {
                        crate::core::ip_guard::mask_ip_addr(cip)
                    } else {
                        cip.clone()
                    };
                    let loc = self
                        .telemetry
                        .cn_ip_location
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .map(|s| format!(" ({s})"))
                        .unwrap_or_default();
                    add_info(&format!("国内直连  {shown}{loc}"));
                }
                if let Some(ref pip) = self.telemetry.public_ip {
                    let shown = if self.config.mask_ip {
                        crate::core::ip_guard::mask_ip_addr(pip)
                    } else {
                        pip.clone()
                    };
                    let loc = self
                        .telemetry
                        .public_ip_location
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .map(|s| format!(" ({s})"))
                        .unwrap_or_default();
                    add_info(&format!("海外/代理  {shown}{loc}"));
                }
                if let Some(ref lip) = self.telemetry.lan_ip {
                    let shown = if self.config.mask_ip {
                        crate::core::ip_guard::mask_ip_addr(lip)
                    } else {
                        lip.clone()
                    };
                    let nic = self
                        .telemetry
                        .lan_adapter
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .map(|s| format!(" ({s})"))
                        .unwrap_or_default();
                    add_info(&format!("局域网  {shown}{nic}"));
                }
                if let Some(ref tip) = self.telemetry.tun_ip {
                    if self.telemetry.lan_ip.as_deref() != Some(tip.as_str()) {
                        let shown = if self.config.mask_ip {
                            crate::core::ip_guard::mask_ip_addr(tip)
                        } else {
                            tip.clone()
                        };
                        let nic = self
                            .telemetry
                            .tun_adapter
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .map(|s| format!(" ({s})"))
                            .unwrap_or_default();
                        add_info(&format!("TUN 路由  {shown}{nic}"));
                    }
                }
                add_sep();

                add_item(CMD_TRIM_NOW, "一键整理内存（温和工作集）", false);
                add_item(CMD_OPEN_MEMORY, "打开内存实时监控面板", false);
                add_sep();

                let raw_copy_ip = match self.config.ip_display.as_str() {
                    "cn" => self.telemetry.cn_ip.clone(),
                    "public" => self.telemetry.public_ip.clone(),
                    "lan" => self.telemetry.lan_ip.clone(),
                    _ => self
                        .telemetry
                        .cn_ip
                        .clone()
                        .or_else(|| self.telemetry.public_ip.clone())
                        .or_else(|| self.telemetry.lan_ip.clone()),
                };
                let copy_cn_ip = self.telemetry.cn_ip.clone();
                let copy_pub_ip = self.telemetry.public_ip.clone();
                let has_distinct_dual = matches!(
                    (copy_cn_ip.as_deref(), copy_pub_ip.as_deref()),
                    (Some(c), Some(p)) if c != p
                );
                if has_distinct_dual {
                    add_item(CMD_COPY_CN_IP, "复制国内直连 IP", false);
                    add_item(CMD_COPY_PUB_IP, "复制海外/代理 IP", false);
                } else if raw_copy_ip.is_some() {
                    add_item(CMD_COPY_IP, "复制当前完整 IP", false);
                }
                add_item(CMD_CHECK_IP_NOW, "立即检测公网 IP", false);
                add_item(CMD_OPEN_IP, "打开 IP 变更监控面板", false);
                add_item(CMD_TOGGLE_SHOW_IP, "显示实时 IP 栏", self.config.show_ip);
                add_item(
                    CMD_IP_AUTO,
                    "IP 来源：自动（优先直连）",
                    self.config.ip_display == "auto",
                );
                add_item(
                    CMD_IP_CN,
                    "IP 来源：仅国内直连",
                    self.config.ip_display == "cn",
                );
                add_item(
                    CMD_IP_PUBLIC,
                    "IP 来源：仅海外/代理出口",
                    self.config.ip_display == "public",
                );
                add_item(
                    CMD_IP_LAN,
                    "IP 来源：仅物理局域网",
                    self.config.ip_display == "lan",
                );
                add_item(CMD_TOGGLE_MASK_IP, "IP 隐私打码", self.config.mask_ip);
                add_sep();

                add_item(
                    CMD_STYLE_CAPSULE,
                    "形态：毛玻璃胶囊条",
                    self.config.style == "capsule",
                );
                add_item(CMD_STYLE_ORB, "形态：双环发光圆球", self.config.style == "orb");
                if let Ok(sub_scale) = CreatePopupMenu() {
                    let add_sub = |id: i32, label: &str, checked: bool| {
                        let w = to_wide(label);
                        let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
                        let _ = AppendMenuW(sub_scale, flags, id as usize, PCWSTR(w.as_ptr()));
                    };
                    add_sub(
                        CMD_TOGGLE_AUTO_SCALE,
                        "按屏幕分辨率与 DPI 自动适配",
                        self.config.auto_scale,
                    );
                    let _ = AppendMenuW(sub_scale, MF_SEPARATOR, 0, PCWSTR::null());
                    for (id, pct, lbl) in [
                        (CMD_SCALE_85, 85, "85%  小巧"),
                        (CMD_SCALE_100, 100, "100%  标准"),
                        (CMD_SCALE_125, 125, "125%  偏大"),
                        (CMD_SCALE_150, 150, "150%  大号"),
                        (CMD_SCALE_175, 175, "175%  特大"),
                        (CMD_SCALE_200, 200, "200%  超大"),
                    ] {
                        add_sub(id, lbl, self.config.scale_percent == pct);
                    }
                    let _ = AppendMenuW(sub_scale, MF_SEPARATOR, 0, PCWSTR::null());
                    let hint = to_wide("提示：悬停时 Ctrl + 滚轮可微调");
                    let _ = AppendMenuW(
                        sub_scale,
                        MF_STRING | MF_GRAYED,
                        0,
                        PCWSTR(hint.as_ptr()),
                    );
                    let title = to_wide(&format!(
                        "尺寸缩放  ({}% · 实际 {:.2}×)",
                        self.config.scale_percent, self.dpi_scale
                    ));
                    let _ = AppendMenuW(
                        hmenu,
                        MF_POPUP,
                        sub_scale.0 as usize,
                        PCWSTR(title.as_ptr()),
                    );
                }
                add_sep();

                add_item(
                    CMD_TEMP_AUTO,
                    "温度：自动（优先 GPU）",
                    self.config.temp_source == "auto",
                );
                add_item(
                    CMD_TEMP_GPU,
                    "温度：仅 GPU (NVML)",
                    self.config.temp_source == "gpu",
                );
                add_item(
                    CMD_TEMP_SSD,
                    "温度：仅 SSD (NVMe)",
                    self.config.temp_source == "ssd",
                );
                add_sep();

                add_item(
                    CMD_THEME_AUTO,
                    "外观：跟随系统 / 应用",
                    self.config.theme == "auto",
                );
                add_item(CMD_THEME_DARK, "外观：曜石深色玻璃", self.config.theme == "dark");
                add_item(CMD_THEME_LIGHT, "外观：云雾浅色玻璃", self.config.theme == "light");
                add_sep();

                add_item(CMD_TOGGLE_TOPMOST, "始终置顶", self.config.always_on_top);
                add_item(CMD_TOGGLE_SNAP, "拖动贴边吸附", self.config.snap_to_edge);
                add_item(CMD_TOGGLE_LOCK, "锁定位置", self.config.locked);
                add_item(CMD_RESET_POS, "重置到主屏右下角", false);
                add_sep();
                add_item(CMD_HIDE, "隐藏悬浮球", false);

                Some((hmenu, raw_copy_ip, copy_cn_ip, copy_pub_ip))
            }
        }

        fn apply_context_menu_cmd(
            &mut self,
            hwnd: HWND,
            cmd: i32,
            raw_copy_ip: Option<String>,
            copy_cn_ip: Option<String>,
            copy_pub_ip: Option<String>,
        ) {
            unsafe {
                let (old_w, old_h) = self.current_px_size();
                let mut changed = false;
                let mut re_clamp = false;
                match cmd {
                    CMD_TRIM_NOW => {
                        self.start_flash(hwnd);
                        self.emit_event(FloatBallEvent::TrimMemoryNow);
                    }
                    CMD_OPEN_MEMORY => {
                        self.emit_event(FloatBallEvent::OpenRoute("hardware:memory".into()));
                    }
                    CMD_COPY_IP => {
                        if let Some(ip) = raw_copy_ip {
                            copy_text_to_clipboard(&ip);
                        }
                    }
                    CMD_COPY_CN_IP => {
                        if let Some(ip) = copy_cn_ip {
                            copy_text_to_clipboard(&ip);
                        }
                    }
                    CMD_COPY_PUB_IP => {
                        if let Some(ip) = copy_pub_ip {
                            copy_text_to_clipboard(&ip);
                        }
                    }
                    CMD_CHECK_IP_NOW => {
                        self.emit_event(FloatBallEvent::CheckIpNow);
                    }
                    CMD_OPEN_IP => {
                        self.emit_event(FloatBallEvent::OpenRoute("network:ip".into()));
                    }
                    CMD_TOGGLE_SHOW_IP => {
                        self.config.show_ip = !self.config.show_ip;
                        changed = true;
                        re_clamp = true;
                    }
                    CMD_IP_AUTO => {
                        self.config.ip_display = "auto".into();
                        changed = true;
                    }
                    CMD_IP_CN => {
                        self.config.ip_display = "cn".into();
                        changed = true;
                    }
                    CMD_IP_PUBLIC => {
                        self.config.ip_display = "public".into();
                        changed = true;
                    }
                    CMD_IP_LAN => {
                        self.config.ip_display = "lan".into();
                        changed = true;
                    }
                    CMD_TOGGLE_MASK_IP => {
                        self.config.mask_ip = !self.config.mask_ip;
                        changed = true;
                    }
                    CMD_STYLE_CAPSULE => {
                        if self.config.style != "capsule" {
                            self.config.style = "capsule".into();
                            changed = true;
                            re_clamp = true;
                        }
                    }
                    CMD_STYLE_ORB => {
                        if self.config.style != "orb" {
                            self.config.style = "orb".into();
                            changed = true;
                            re_clamp = true;
                        }
                    }
                    CMD_TEMP_AUTO => {
                        self.config.temp_source = "auto".into();
                        changed = true;
                    }
                    CMD_TEMP_GPU => {
                        self.config.temp_source = "gpu".into();
                        changed = true;
                    }
                    CMD_TEMP_SSD => {
                        self.config.temp_source = "ssd".into();
                        changed = true;
                    }
                    CMD_THEME_AUTO => {
                        self.config.theme = "auto".into();
                        changed = true;
                    }
                    CMD_THEME_DARK => {
                        self.config.theme = "dark".into();
                        changed = true;
                    }
                    CMD_THEME_LIGHT => {
                        self.config.theme = "light".into();
                        changed = true;
                    }
                    CMD_TOGGLE_TOPMOST => {
                        self.config.always_on_top = !self.config.always_on_top;
                        changed = true;
                    }
                    CMD_TOGGLE_SNAP => {
                        self.config.snap_to_edge = !self.config.snap_to_edge;
                        changed = true;
                    }
                    CMD_TOGGLE_LOCK => {
                        self.config.locked = !self.config.locked;
                        changed = true;
                    }
                    CMD_TOGGLE_AUTO_SCALE => {
                        self.config.auto_scale = !self.config.auto_scale;
                        changed = true;
                        re_clamp = true;
                    }
                    CMD_SCALE_85 => {
                        self.config.scale_percent = 85;
                        changed = true;
                        re_clamp = true;
                    }
                    CMD_SCALE_100 => {
                        self.config.scale_percent = 100;
                        changed = true;
                        re_clamp = true;
                    }
                    CMD_SCALE_125 => {
                        self.config.scale_percent = 125;
                        changed = true;
                        re_clamp = true;
                    }
                    CMD_SCALE_150 => {
                        self.config.scale_percent = 150;
                        changed = true;
                        re_clamp = true;
                    }
                    CMD_SCALE_175 => {
                        self.config.scale_percent = 175;
                        changed = true;
                        re_clamp = true;
                    }
                    CMD_SCALE_200 => {
                        self.config.scale_percent = 200;
                        changed = true;
                        re_clamp = true;
                    }
                    CMD_RESET_POS => {
                        let hmon_primary =
                            MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
                        self.sync_scale_for_hmon(hmon_primary, GetDpiForWindow(hwnd));
                        let (dx, dy) = self.default_origin();
                        self.paint_at(hwnd, Some(POINT { x: dx, y: dy }));
                        self.config.pos_x = Some(dx);
                        self.config.pos_y = Some(dy);
                        self.apply_window_styles(hwnd);
                        self.persist_and_notify();
                        return;
                    }
                    CMD_HIDE => {
                        self.config.enabled = false;
                        self.persist_and_notify();
                        let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                        return;
                    }
                    _ => {}
                }
                if changed {
                    let (dt, dl) = pick_display_temp(
                        &self.config.temp_source,
                        self.telemetry.gpu_temp_c,
                        self.telemetry.ssd_temp_c,
                    );
                    self.telemetry.display_temp_c = dt;
                    self.telemetry.display_temp_label = dl.to_string();
                    self.refresh_ip_fields_only();
                    let scale_changed = self.sync_scale_for_window(hwnd);
                    self.apply_window_styles(hwnd);
                    if re_clamp || scale_changed {
                        self.resize_keep_center_and_paint(hwnd, old_w, old_h, false);
                    } else {
                        self.paint(hwnd);
                    }
                    self.persist_and_notify();
                }
            }
        }

        fn start_flash(&mut self, hwnd: HWND) {
            self.flash_until = Some(Instant::now() + Duration::from_millis(1350));
            unsafe {
                let _ = SetTimer(hwnd, TIMER_FLASH, 55, None);
            }
            self.paint(hwnd);
        }

        fn start_ip_flash(&mut self, hwnd: HWND) {
            self.ip_flash_until = Some(Instant::now() + Duration::from_secs(6));
            unsafe {
                let _ = SetTimer(hwnd, TIMER_FLASH, 80, None);
            }
            self.paint(hwnd);
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowCtx;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }

        // Handle WM_NCDESTROY before creating `&mut WindowCtx` so `Box::from_raw` never aliases.
        if msg == WM_NCDESTROY {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ptr));
            return LRESULT(0);
        }

        // Handle WM_RBUTTONUP without holding `&mut WindowCtx` across TrackPopupMenuEx's nested
        // modal loop — prevents both `&mut` aliasing UB (from re-entrant WM_TIMER/WM_PAINT) and
        // UAF if WM_CLOSE arrives while the context menu is open.
        if msg == WM_RBUTTONUP {
            let prepared = {
                let ctx = &mut *ptr;
                if ctx.in_menu {
                    return LRESULT(0);
                }
                ctx.in_menu = true;
                ctx.prepare_context_menu()
            };
            let Some((hmenu, raw_copy_ip, copy_cn_ip, copy_pub_ip)) = prepared else {
                let ptr2 = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowCtx;
                if !ptr2.is_null() {
                    (&mut *ptr2).in_menu = false;
                }
                return LRESULT(0);
            };

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);
            let cmd = TrackPopupMenuEx(
                hmenu,
                (TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
                pt.x,
                pt.y,
                hwnd,
                None,
            )
            .0;
            let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(hmenu);

            let ptr2 = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowCtx;
            if !ptr2.is_null() {
                let ctx = &mut *ptr2;
                ctx.in_menu = false;
                if ctx.pending_close {
                    ctx.pending_close = false;
                    let _ = KillTimer(hwnd, TIMER_SAMPLE);
                    let _ = KillTimer(hwnd, TIMER_FLASH);
                    let _ = DestroyWindow(hwnd);
                    return LRESULT(0);
                }
                ctx.apply_context_menu_cmd(hwnd, cmd, raw_copy_ip, copy_cn_ip, copy_pub_ip);
            }
            return LRESULT(0);
        }

        let ctx = &mut *ptr;

        match msg {
            WM_TIMER => {
                if wparam.0 == TIMER_SAMPLE {
                    ctx.sample_telemetry(false);
                    ctx.paint(hwnd);
                } else if wparam.0 == TIMER_FLASH {
                    ctx.paint(hwnd);
                }
                LRESULT(0)
            }
            MSG_APPLY_CONFIG => {
                let next = ctx.shared.config.lock().clone();
                if !next.enabled {
                    let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                    return LRESULT(0);
                }
                let (old_w, old_h) = ctx.current_px_size();
                let size_changed = next.style != ctx.config.style
                    || next.show_ip != ctx.config.show_ip
                    || next.auto_scale != ctx.config.auto_scale
                    || next.scale_percent != ctx.config.scale_percent;
                ctx.config = next;
                let (dt, dl) = pick_display_temp(
                    &ctx.config.temp_source,
                    ctx.telemetry.gpu_temp_c,
                    ctx.telemetry.ssd_temp_c,
                );
                ctx.telemetry.display_temp_c = dt;
                ctx.telemetry.display_temp_label = dl.to_string();
                ctx.refresh_ip_fields_only();
                let scale_changed = ctx.sync_scale_for_window(hwnd);
                ctx.apply_window_styles(hwnd);
                if size_changed || scale_changed {
                    ctx.resize_keep_center_and_paint(hwnd, old_w, old_h, false);
                    *ctx.shared.config.lock() = ctx.config.clone();
                    let _ = save_config_to_store(&ctx.store, &ctx.config);
                } else {
                    ctx.paint(hwnd);
                }
                LRESULT(0)
            }
            MSG_TRIM_FLASH => {
                ctx.sample_telemetry(false);
                ctx.start_flash(hwnd);
                LRESULT(0)
            }
            MSG_IP_UPDATED => {
                ctx.refresh_ip_fields_only();
                ctx.paint(hwnd);
                LRESULT(0)
            }
            MSG_IP_ALERT => {
                ctx.ip_flash_until = Some(Instant::now() + Duration::from_secs(6));
                ctx.refresh_ip_fields_only();
                ctx.start_ip_flash(hwnd);
                LRESULT(0)
            }
            MSG_RESET_POS => {
                let hmon_primary =
                    MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
                ctx.sync_scale_for_hmon(hmon_primary, GetDpiForWindow(hwnd));
                let (dx, dy) = ctx.default_origin();
                ctx.paint_at(hwnd, Some(POINT { x: dx, y: dy }));
                ctx.config.pos_x = Some(dx);
                ctx.config.pos_y = Some(dy);
                ctx.persist_and_notify();
                LRESULT(0)
            }
            WM_SETCURSOR => {
                let cursor_id = if ctx.config.locked {
                    IDC_ARROW
                } else {
                    IDC_HAND
                };
                if let Ok(hcur) = LoadCursorW(HINSTANCE::default(), cursor_id) {
                    windows::Win32::UI::WindowsAndMessaging::SetCursor(hcur);
                    return LRESULT(1);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_LBUTTONDOWN => {
                if !ctx.config.locked {
                    let mut pt = POINT::default();
                    let mut wr = RECT::default();
                    if GetCursorPos(&mut pt).is_ok() && GetWindowRect(hwnd, &mut wr).is_ok() {
                        ctx.mouse_down = true;
                        ctx.dragging = false;
                        ctx.drag_cursor_start = pt;
                        ctx.drag_win_start = POINT {
                            x: wr.left,
                            y: wr.top,
                        };
                        SetCapture(hwnd);
                    }
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                if ctx.mouse_down {
                    let mut pt = POINT::default();
                    if GetCursorPos(&mut pt).is_ok() {
                        let dx = pt.x - ctx.drag_cursor_start.x;
                        let dy = pt.y - ctx.drag_cursor_start.y;
                        if !ctx.dragging && (dx.abs() > 3 || dy.abs() > 3) {
                            ctx.dragging = true;
                        }
                        if ctx.dragging {
                            let cur_x = ctx.drag_win_start.x + dx;
                            let cur_y = ctx.drag_win_start.y + dy;
                            let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
                            let (old_w, old_h) = ctx.current_px_size();
                            if ctx.sync_scale_for_hmon(hmon, GetDpiForWindow(hwnd)) {
                                // Smoothly scale right under the cursor when crossing monitors.
                                let rx = ((pt.x - cur_x) as f32 / old_w.max(1) as f32)
                                    .clamp(0.12, 0.88);
                                let ry = ((pt.y - cur_y) as f32 / old_h.max(1) as f32)
                                    .clamp(0.12, 0.88);
                                let (new_w, new_h) = ctx.current_px_size();
                                let nl = pt.x - (rx * new_w as f32).round() as i32;
                                let nt = pt.y - (ry * new_h as f32).round() as i32;
                                ctx.drag_cursor_start = pt;
                                ctx.drag_win_start = POINT { x: nl, y: nt };
                                ctx.paint_at(hwnd, Some(POINT { x: nl, y: nt }));
                            } else {
                                let _ = SetWindowPos(
                                    hwnd,
                                    HWND::default(),
                                    cur_x,
                                    cur_y,
                                    0,
                                    0,
                                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                                );
                            }
                        }
                    }
                } else {
                    if !ctx.tracking_leave {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        if TrackMouseEvent(&mut tme).is_ok() {
                            ctx.tracking_leave = true;
                        }
                    }
                    if !ctx.hovered {
                        ctx.hovered = true;
                        ctx.paint(hwnd);
                    }
                }
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                ctx.tracking_leave = false;
                if ctx.hovered {
                    ctx.hovered = false;
                    ctx.paint(hwnd);
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                if ctx.mouse_down {
                    let was_drag = ctx.dragging;
                    ctx.mouse_down = false;
                    ctx.dragging = false;
                    let _ = ReleaseCapture();
                    if was_drag {
                        let mut wr = RECT::default();
                        if GetWindowRect(hwnd, &mut wr).is_ok() {
                            let (old_w, old_h) =
                                ((wr.right - wr.left).max(1), (wr.bottom - wr.top).max(1));
                            let scaled = ctx.sync_scale_for_window(hwnd);
                            let (new_w, new_h) = ctx.current_px_size();
                            let cand_x = if scaled {
                                wr.left - (new_w - old_w) / 2
                            } else {
                                wr.left
                            };
                            let cand_y = if scaled {
                                wr.top - (new_h - old_h) / 2
                            } else {
                                wr.top
                            };
                            let (nx, ny) = ctx.clamp_to_nearest_monitor(cand_x, cand_y, true);
                            if scaled {
                                ctx.paint_at(hwnd, Some(POINT { x: nx, y: ny }));
                            } else if nx != wr.left || ny != wr.top {
                                let _ = SetWindowPos(
                                    hwnd,
                                    HWND::default(),
                                    nx,
                                    ny,
                                    0,
                                    0,
                                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                                );
                            }
                            ctx.config.pos_x = Some(nx);
                            ctx.config.pos_y = Some(ny);
                            ctx.persist_and_notify();
                        }
                    }
                }
                LRESULT(0)
            }
            WM_LBUTTONDBLCLK => {
                if ctx.mouse_down {
                    ctx.mouse_down = false;
                    ctx.dragging = false;
                    let _ = ReleaseCapture();
                }
                match ctx.config.double_click_action.as_str() {
                    "trim_memory" => {
                        ctx.start_flash(hwnd);
                        ctx.emit_event(FloatBallEvent::TrimMemoryNow);
                    }
                    "open_overview" => {
                        ctx.emit_event(FloatBallEvent::OpenRoute("overview".into()));
                    }
                    "open_ip" => {
                        ctx.emit_event(FloatBallEvent::OpenRoute("network:ip".into()));
                    }
                    _ => {
                        ctx.emit_event(FloatBallEvent::OpenRoute("hardware:memory".into()));
                    }
                }
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                ctx.mouse_down = false;
                ctx.dragging = false;
                LRESULT(0)
            }
            WM_CANCELMODE => {
                if ctx.mouse_down || ctx.dragging {
                    ctx.mouse_down = false;
                    ctx.dragging = false;
                    let _ = ReleaseCapture();
                }
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                if (wparam.0 & MK_CONTROL_MASK) != 0 {
                    let delta = ((wparam.0 >> 16) as u16) as i16;
                    let step: i32 = if delta > 0 { 5 } else if delta < 0 { -5 } else { 0 };
                    if step != 0 {
                        let next = (ctx.config.scale_percent as i32 + step).clamp(75, 200) as u32;
                        if next != ctx.config.scale_percent {
                            let (old_w, old_h) = ctx.current_px_size();
                            ctx.config.scale_percent = next;
                            ctx.sync_scale_for_window(hwnd);
                            ctx.resize_keep_center_and_paint(hwnd, old_w, old_h, false);
                            ctx.persist_and_notify();
                        }
                    }
                    LRESULT(0)
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            WM_DPICHANGED => {
                let new_dpi = ((wparam.0 >> 16) & 0xFFFF) as u32;
                let (old_w, old_h) = ctx.current_px_size();
                let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                if ctx.sync_scale_for_hmon(hmon, new_dpi) {
                    if !ctx.dragging {
                        ctx.resize_keep_center_and_paint(hwnd, old_w, old_h, false);
                        ctx.persist_and_notify();
                    } else {
                        ctx.paint(hwnd);
                    }
                }
                LRESULT(0)
            }
            WM_DISPLAYCHANGE => {
                ctx.ensure_visible_after_display_change(hwnd);
                LRESULT(0)
            }
            WM_SETTINGCHANGE => {
                if ctx.config.theme == "auto" {
                    ctx.paint(hwnd);
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                if ctx.in_menu {
                    // Defer DestroyWindow until TrackPopupMenuEx unwinds, and dismiss the popup
                    // immediately so shutdown never blocks waiting for user interaction.
                    ctx.pending_close = true;
                    let _ = EndMenu();
                    return LRESULT(0);
                }
                let _ = KillTimer(hwnd, TIMER_SAMPLE);
                let _ = KillTimer(hwnd, TIMER_FLASH);
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub fn run_window_loop(shared: Arc<SharedState>, store: Arc<Store>) {
        // Initialize GDI+ once for this dedicated window thread instead of every frame.
        let _gdiplus_guard = super::GdiplusThreadGuard::start();
        unsafe {
            // Ensure this dedicated Win32 thread receives true physical monitor coordinates & DPI.
            let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let hinst: HINSTANCE = GetModuleHandleW(PCWSTR::null())
                .map(Into::into)
                .unwrap_or_default();
            let class_w = to_wide(CLASS_NAME);
            REGISTER_ONCE.call_once(|| {
                let wc = WNDCLASSW {
                    style: CS_DBLCLKS,
                    lpfnWndProc: Some(wnd_proc),
                    hInstance: hinst,
                    hCursor: LoadCursorW(HINSTANCE::default(), IDC_ARROW).unwrap_or_default(),
                    lpszClassName: PCWSTR(class_w.as_ptr()),
                    ..zeroed()
                };
                let _ = RegisterClassW(&wc);
            });

            let cfg = shared.config.lock().clone();
            let mut ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            if cfg.always_on_top {
                ex |= WS_EX_TOPMOST;
            }
            if cfg.click_through {
                ex |= WS_EX_TRANSPARENT;
            }
            let title_w = to_wide("WinDeck 状态悬浮球");
            let Ok(hwnd) = CreateWindowExW(
                ex,
                PCWSTR(class_w.as_ptr()),
                PCWSTR(title_w.as_ptr()),
                WS_POPUP,
                -32000,
                -32000,
                258,
                78,
                HWND::default(),
                None,
                hinst,
                None,
            ) else {
                shared.running.store(false, Ordering::SeqCst);
                return;
            };
            if hwnd.is_invalid() {
                shared.running.store(false, Ordering::SeqCst);
                return;
            }

            let target_hmon = match (cfg.pos_x, cfg.pos_y) {
                (Some(x), Some(y)) => {
                    MonitorFromPoint(POINT { x: x + 60, y: y + 30 }, MONITOR_DEFAULTTONEAREST)
                }
                _ => MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY),
            };
            let dpi_scale =
                query_monitor_scale_for_hmon(target_hmon, &cfg, GetDpiForWindow(hwnd));

            let nvml = NvmlSession::try_open();
            let mut cpu = CpuSampler::default();
            // Seed baseline tick for GetSystemTimes delta.
            let _ = cpu.sample();

            let interval_ms = cfg.interval_secs.clamp(1, 5) * 1000;
            let mut ctx = Box::new(WindowCtx {
                shared: shared.clone(),
                store,
                config: cfg,
                telemetry: FloatBallTelemetry::default(),
                cpu,
                nvml,
                last_ssd_poll: None,
                last_ssd_temp: None,
                last_lan_poll: None,
                local_net: crate::core::ip_guard::LocalIpv4Detection::default(),
                dpi_scale,
                dib: None,
                hovered: false,
                tracking_leave: false,
                mouse_down: false,
                dragging: false,
                drag_cursor_start: POINT::default(),
                drag_win_start: POINT::default(),
                flash_until: None,
                ip_flash_until: None,
                last_interval_ms: interval_ms,
                in_menu: false,
                pending_close: false,
            });

            // Compute initial origin using the target monitor's real DPI & resolution scale.
            let (init_x, init_y) = match (ctx.config.pos_x, ctx.config.pos_y) {
                (Some(x), Some(y)) => ctx.clamp_to_nearest_monitor(x, y, false),
                _ => ctx.default_origin(),
            };
            let _ = SetWindowPos(
                hwnd,
                if ctx.config.always_on_top {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                },
                init_x,
                init_y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            );
            ctx.sync_scale_for_window(hwnd);
            let (final_x, final_y) = match (ctx.config.pos_x, ctx.config.pos_y) {
                (Some(_), Some(_)) => ctx.clamp_to_nearest_monitor(init_x, init_y, false),
                _ => ctx.default_origin(),
            };

            ctx.sample_telemetry(true);
            ctx.paint_at(hwnd, Some(POINT { x: final_x, y: final_y }));

            let raw_ptr = Box::into_raw(ctx);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw_ptr as isize);

            // Check stop_requested atomically under the hwnd lock before publishing `hwnd`
            // so `stop_window()` can never race ahead and hang on `worker.join()`.
            let aborted_before_show = {
                let mut hwnd_guard = shared.hwnd.lock();
                if shared.stop_requested.load(Ordering::SeqCst) || !shared.config.lock().enabled {
                    *hwnd_guard = None;
                    shared.running.store(false, Ordering::SeqCst);
                    true
                } else {
                    *hwnd_guard = Some(hwnd.0 as isize);
                    shared.running.store(true, Ordering::SeqCst);
                    false
                }
            };
            if aborted_before_show {
                let _ = DestroyWindow(hwnd);
                return;
            }

            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = SetTimer(hwnd, TIMER_SAMPLE, interval_ms, None);

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, HWND::default(), 0, 0).0 > 0 {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            *shared.hwnd.lock() = None;
            shared.running.store(false, Ordering::SeqCst);
        }
    }

    pub fn post_hwnd(shared: &SharedState, msg: u32) {
        if let Some(raw) = *shared.hwnd.lock() {
            if raw != 0 {
                unsafe {
                    let _ = PostMessageW(HWND(raw as *mut c_void), msg, WPARAM(0), LPARAM(0));
                }
            }
        }
    }
}

struct SharedState {
    config: Mutex<FloatBallConfig>,
    telemetry: Mutex<FloatBallTelemetry>,
    ip_snapshot: Mutex<IpGuardSnapshot>,
    app_theme: Mutex<GlassAppearance>,
    callback: Mutex<Option<FloatBallCallback>>,
    running: AtomicBool,
    stop_requested: AtomicBool,
    nvml_available: AtomicBool,
    nvme_temp_available: AtomicBool,
    #[cfg(windows)]
    hwnd: Mutex<Option<isize>>,
}

// The native floating monitor can outlive both WebViews. Keep a small calendar in
// memory and fall back to the local season on tray-only starts or after a long sleep.
struct GlassAppearance {
    theme: String,
    mode: DecorationMode,
    calendar: Option<(chrono::NaiveDate, [u32; 32])>,
}

impl GlassAppearance {
    fn tint(&self, date: chrono::NaiveDate) -> Option<u32> {
        use chrono::Datelike;
        if self.mode == DecorationMode::Off {
            return None;
        }
        if self.mode == DecorationMode::Auto {
            if let Some((start, colors)) = &self.calendar {
                let index = (date - *start).num_days();
                if (0..32).contains(&index) {
                    return Some(colors[index as usize]);
                }
            }
        }
        Some(match date.month() {
            3..=5 => 0x62CBAB,
            6..=8 => 0x34C9D3,
            9..=11 => 0xEC9250,
            _ => 0x80BDF3,
        })
    }
}

pub struct FloatBallManager {
    store: Arc<Store>,
    shared: Arc<SharedState>,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl FloatBallManager {
    pub fn new(
        store: Arc<Store>,
        settings: AppSettings,
        initial_ip: IpGuardSnapshot,
    ) -> Arc<Self> {
        let cfg = load_config(&store);
        let mgr = Arc::new(Self {
            store,
            shared: Arc::new(SharedState {
                config: Mutex::new(cfg),
                telemetry: Mutex::new(FloatBallTelemetry::default()),
                ip_snapshot: Mutex::new(initial_ip),
                app_theme: Mutex::new(GlassAppearance {
                    theme: settings.theme,
                    mode: settings.decoration_mode,
                    calendar: None,
                }),
                callback: Mutex::new(None),
                running: AtomicBool::new(false),
                stop_requested: AtomicBool::new(false),
                nvml_available: AtomicBool::new(false),
                nvme_temp_available: AtomicBool::new(false),
                #[cfg(windows)]
                hwnd: Mutex::new(None),
            }),
            worker: Mutex::new(None),
        });
        if mgr.shared.config.lock().enabled {
            mgr.ensure_started();
        }
        mgr
    }

    pub fn set_callback(&self, cb: FloatBallCallback) {
        *self.shared.callback.lock() = Some(cb);
    }

    /// Zero-I/O snapshot of current config (avoids touching NVML / NVMe during tray startup).
    pub fn config_snapshot(&self) -> FloatBallConfig {
        self.shared.config.lock().clone()
    }

    pub fn sync_glass_tints(&self, start: chrono::NaiveDate, tints: [u32; 32]) {
        self.shared.app_theme.lock().calendar = Some((start, tints));
    }

    pub fn sync_app_theme(&self, settings: &AppSettings) {
        {
            let mut appearance = self.shared.app_theme.lock();
            appearance.theme.clone_from(&settings.theme);
            appearance.mode = settings.decoration_mode;
        }
        #[cfg(windows)]
        win_window::post_hwnd(&self.shared, win_window::MSG_APPLY_CONFIG);
    }

    pub fn trigger_trim_flash(&self) {
        #[cfg(windows)]
        win_window::post_hwnd(&self.shared, win_window::MSG_TRIM_FLASH);
    }

    pub fn sync_ip_snapshot(&self, snap: IpGuardSnapshot, trigger_alert: bool) {
        *self.shared.ip_snapshot.lock() = snap;
        #[cfg(windows)]
        {
            let msg = if trigger_alert {
                win_window::MSG_IP_ALERT
            } else {
                win_window::MSG_IP_UPDATED
            };
            win_window::post_hwnd(&self.shared, msg);
        }
    }

    pub fn update_config(&self, incoming: FloatBallConfig) -> AppResult<FloatBallStatus> {
        let clean = sanitize_config(incoming);
        save_config_to_store(&self.store, &clean)?;
        let want_enabled = clean.enabled;
        #[cfg(windows)]
        let est_scale = if want_enabled {
            Some(win_window::preview_effective_scale_percent(&clean))
        } else {
            None
        };
        *self.shared.config.lock() = clean;

        if want_enabled {
            #[cfg(windows)]
            if let Some(est) = est_scale {
                self.shared.telemetry.lock().effective_scale_percent = est;
            }
            if self.shared.running.load(Ordering::SeqCst) {
                #[cfg(windows)]
                win_window::post_hwnd(&self.shared, win_window::MSG_APPLY_CONFIG);
            } else {
                self.join_finished_worker();
                self.ensure_started();
            }
        } else {
            self.stop_window();
        }
        Ok(self.status())
    }

    pub fn toggle_enabled(&self, enabled: bool) -> AppResult<FloatBallStatus> {
        let mut cfg = self.shared.config.lock().clone();
        cfg.enabled = enabled;
        self.update_config(cfg)
    }

    pub fn disable_click_through(&self) -> AppResult<FloatBallStatus> {
        let mut cfg = self.shared.config.lock().clone();
        cfg.click_through = false;
        self.update_config(cfg)
    }

    pub fn reset_position(&self) -> AppResult<FloatBallStatus> {
        {
            let mut cfg = self.shared.config.lock();
            cfg.pos_x = None;
            cfg.pos_y = None;
            save_config_to_store(&self.store, &cfg)?;
        }
        #[cfg(windows)]
        if self.shared.running.load(Ordering::SeqCst) {
            win_window::post_hwnd(&self.shared, win_window::MSG_RESET_POS);
        }
        Ok(self.status())
    }

    pub fn status(&self) -> FloatBallStatus {
        let cfg = self.shared.config.lock().clone();
        let running = self.shared.running.load(Ordering::SeqCst);
        let (telemetry, nvml_ok, nvme_ok) = if running {
            (
                self.shared.telemetry.lock().clone(),
                self.shared.nvml_available.load(Ordering::Relaxed),
                self.shared.nvme_temp_available.load(Ordering::Relaxed),
            )
        } else {
            // Live one-shot snapshot when UI inspects settings while ball is off (no polling!).
            let (total, used, ram_pct) = crate::core::system_info::memory_info();
            #[cfg(windows)]
            let (nvml_ok, gpu_t, gpu_u, gpu_name) = sensors::probe_nvml_once();
            #[cfg(not(windows))]
            let (nvml_ok, gpu_t, gpu_u, gpu_name) = (false, None, None, None);
            let ssd_t = crate::core::hardware::query_primary_nvme_temperature_c();
            let (disp_t, disp_lbl) = pick_display_temp(&cfg.temp_source, gpu_t, ssd_t);
            let ip_snap = self.shared.ip_snapshot.lock().clone();
            let loc = crate::core::ip_guard::detect_local_ipv4_detailed();
            let has_local = loc.lan_ip.is_some();
            let eff_lan = if has_local {
                loc.lan_ip
            } else {
                ip_snap.lan_ip.clone()
            };
            let eff_adapter = if has_local {
                loc.lan_adapter
            } else {
                ip_snap.lan_adapter.clone()
            };
            let eff_tun = if has_local {
                loc.lan_is_tun
            } else {
                ip_snap.lan_is_tun
            };
            let eff_tun_ip = if has_local {
                loc.tun_ip
            } else {
                ip_snap.tun_ip.clone()
            };
            let eff_tun_adapter = if has_local {
                loc.tun_adapter
            } else {
                ip_snap.tun_adapter.clone()
            };
            let (disp_ip, disp_ip_lbl, ip_online, ip_mismatch) = pick_display_ip(
                &cfg.ip_display,
                &ip_snap,
                eff_lan.as_deref(),
                eff_tun,
                cfg.mask_ip,
                false,
            );
            let tel = FloatBallTelemetry {
                ram_percent: ram_pct.min(100),
                ram_used_bytes: used,
                ram_total_bytes: total,
                cpu_percent: 0,
                gpu_temp_c: gpu_t,
                gpu_util_percent: gpu_u,
                gpu_name,
                ssd_temp_c: ssd_t,
                display_temp_c: disp_t,
                display_temp_label: disp_lbl.to_string(),
                cn_ip: ip_snap.cn_ip,
                cn_ip_country: ip_snap.cn_country,
                cn_ip_location: if ip_snap.cn_location.is_empty() {
                    None
                } else {
                    Some(ip_snap.cn_location)
                },
                public_ip: ip_snap.public_ip,
                public_ip_country: ip_snap.public_country,
                public_ip_location: if ip_snap.public_location.is_empty() {
                    None
                } else {
                    Some(ip_snap.public_location)
                },
                lan_ip: eff_lan,
                lan_adapter: eff_adapter,
                tun_ip: eff_tun_ip,
                tun_adapter: eff_tun_adapter,
                last_changed_kind: ip_snap.last_changed_kind,
                display_ip: disp_ip,
                display_ip_label: disp_ip_lbl,
                ip_online,
                ip_mismatch,
                #[cfg(windows)]
                effective_scale_percent: win_window::preview_effective_scale_percent(&cfg),
                #[cfg(not(windows))]
                effective_scale_percent: cfg.scale_percent,
            };
            (tel, nvml_ok, ssd_t.is_some())
        };

        FloatBallStatus {
            config: cfg,
            running,
            telemetry,
            nvml_available: nvml_ok,
            nvme_temp_available: nvme_ok,
            cpu_temp_note: CPU_TEMP_HONEST_NOTE.to_string(),
        }
    }

    pub fn stop(&self) {
        self.stop_window();
    }

    fn join_finished_worker(&self) {
        let mut guard = self.worker.lock();
        if let Some(handle) = guard.as_ref() {
            if handle.is_finished() {
                if let Some(h) = guard.take() {
                    let _ = h.join();
                }
            }
        }
    }

    fn ensure_started(&self) {
        #[cfg(windows)]
        {
            let mut guard = self.worker.lock();
            if let Some(ref h) = *guard {
                if !h.is_finished() {
                    return;
                }
            }
            if let Some(h) = guard.take() {
                let _ = h.join();
            }
            self.shared.stop_requested.store(false, Ordering::SeqCst);
            let shared = self.shared.clone();
            let store = self.store.clone();
            let handle = std::thread::Builder::new()
                .name("windeck-float-ball".into())
                .spawn(move || win_window::run_window_loop(shared, store))
                .ok();
            *guard = handle;
            drop(guard);

            // Brief bounded wait (<= 400ms) so `status().running` reflects the newly created HWND.
            let deadline = Instant::now() + Duration::from_millis(400);
            while !self.shared.running.load(Ordering::SeqCst)
                && !self.shared.stop_requested.load(Ordering::SeqCst)
                && Instant::now() < deadline
            {
                std::thread::sleep(Duration::from_millis(12));
            }
        }
    }

    fn stop_window(&self) {
        #[cfg(windows)]
        {
            use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
            use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
            let hwnd_opt = {
                let guard = self.shared.hwnd.lock();
                self.shared.stop_requested.store(true, Ordering::SeqCst);
                *guard
            };
            if let Some(raw) = hwnd_opt {
                if raw != 0 {
                    unsafe {
                        let _ = PostMessageW(
                            HWND(raw as *mut std::ffi::c_void),
                            WM_CLOSE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
            }
        }
        #[cfg(not(windows))]
        {
            self.shared.stop_requested.store(true, Ordering::SeqCst);
        }
        if let Some(h) = self.worker.lock().take() {
            if h.thread().id() != std::thread::current().id() {
                let _ = h.join();
            }
        }
        self.shared.running.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_config_clamps_and_normalizes() {
        let dirty = FloatBallConfig {
            enabled: true,
            style: "HEXAGON".into(),
            theme: "neon".into(),
            temp_source: "CPU".into(),
            double_click_action: "explode".into(),
            interval_secs: 99,
            opacity_percent: 10,
            auto_scale: true,
            scale_percent: 999,
            always_on_top: false,
            snap_to_edge: true,
            locked: true,
            click_through: false,
            show_ip: true,
            ip_display: "satellite".into(),
            mask_ip: false,
            pos_x: Some(100),
            pos_y: None,
        };
        let clean = sanitize_config(dirty);
        assert_eq!(clean.style, "capsule");
        assert_eq!(clean.theme, "auto");
        assert_eq!(clean.temp_source, "auto");
        assert_eq!(clean.ip_display, "auto");
        assert_eq!(clean.double_click_action, "open_memory");
        assert_eq!(clean.interval_secs, 5);
        assert_eq!(clean.opacity_percent, 60);
        assert_eq!(clean.scale_percent, 200);
        assert_eq!(clean.pos_x, None);
        assert_eq!(clean.pos_y, None);
    }

    #[test]
    fn pick_display_temp_respects_priority_and_override() {
        assert_eq!(pick_display_temp("auto", Some(45), Some(36)), (Some(45), "GPU"));
        assert_eq!(pick_display_temp("auto", None, Some(36)), (Some(36), "SSD"));
        assert_eq!(pick_display_temp("auto", None, None), (None, "TEMP"));
        assert_eq!(pick_display_temp("gpu", None, Some(36)), (None, "GPU"));
        assert_eq!(pick_display_temp("ssd", Some(45), Some(36)), (Some(36), "SSD"));
    }

    #[test]
    fn pick_display_ip_supports_dual_channels_and_flash_override() {
        let snap = IpGuardSnapshot {
            cn_ip: Some("223.104.1.8".into()),
            cn_country: Some("CN".into()),
            cn_online: true,
            cn_expected_mismatch: false,
            public_ip: Some("104.28.14.9".into()),
            public_country: Some("US".into()),
            public_online: true,
            expected_mismatch: true,
            last_changed_kind: Some("public".into()),
            online: true,
            ..Default::default()
        };
        // Auto prefers domestic CN direct IP at rest, bubbling any mismatch.
        let (ip, lbl, on, mis) =
            pick_display_ip("auto", &snap, Some("192.0.2.10"), false, false, false);
        assert_eq!(ip.as_deref(), Some("223.104.1.8"));
        assert_eq!(lbl, "直连 · CN");
        assert!(on);
        assert!(mis);

        // During 6s change alert flash, auto highlights whichever channel just changed.
        let (fip, flbl, _, fmis) =
            pick_display_ip("auto", &snap, Some("192.0.2.10"), false, false, true);
        assert_eq!(fip.as_deref(), Some("104.28.14.9"));
        assert_eq!(flbl, "代理 · US");
        assert!(fmis);

        // Explicit modes isolate their own channel's online/mismatch state.
        let (cip, clbl, _, cmis) =
            pick_display_ip("cn", &snap, Some("192.0.2.10"), false, true, false);
        assert_eq!(cip.as_deref(), Some("223.104.*.8"));
        assert_eq!(clbl, "直连 · CN");
        assert!(!cmis);

        let (pip, plbl, _, pmis) =
            pick_display_ip("public", &snap, Some("192.0.2.10"), false, false, false);
        assert_eq!(pip.as_deref(), Some("104.28.14.9"));
        assert_eq!(plbl, "代理 · US");
        assert!(pmis);

        let (lip, llbl, lon, lmis) =
            pick_display_ip("lan", &snap, Some("192.0.2.10"), false, false, false);
        assert_eq!(lip.as_deref(), Some("192.0.2.10"));
        assert_eq!(llbl, "LAN");
        assert!(lon);
        assert!(!lmis);
    }

    #[test]
    fn compute_effective_scale_adapts_across_mixed_monitors() {
        let cw = 354.0;
        // 1080p @ 100% -> 1.00x
        assert!((compute_effective_scale(1920, 1080, 96, true, 100, cw) - 1.0).abs() < 0.01);
        // 1080p laptop @ 125% -> honors Windows DPI (never shrinks below 1.25x)
        assert!((compute_effective_scale(1920, 1080, 120, true, 100, cw) - 1.25).abs() < 0.01);
        // 1440p @ 100% -> 1.333x
        assert!((compute_effective_scale(2560, 1440, 96, true, 100, cw) - 1.333).abs() < 0.01);
        // 4K @ 150% -> scales up to 2.00x to preserve identical screen-height ratio as 1080p
        assert!((compute_effective_scale(3840, 2160, 144, true, 100, cw) - 2.0).abs() < 0.01);
        // 4K @ 100% -> also 2.00x with auto_scale, drops to 1.00x when auto_scale is off
        assert!((compute_effective_scale(3840, 2160, 96, true, 100, cw) - 2.0).abs() < 0.01);
        assert!((compute_effective_scale(3840, 2160, 96, false, 100, cw) - 1.0).abs() < 0.01);
        // 4K @ 150% with user 150% multiplier -> 3.00x crisp vector scaling
        assert!((compute_effective_scale(3840, 2160, 144, true, 150, cw) - 3.0).abs() < 0.01);
        // Narrow portrait 1080x1920 at user 200% -> capped at 85% of screen width so it never overflows
        let narrow = compute_effective_scale(1080, 1920, 96, true, 200, cw);
        assert!(narrow * cw <= 1080.0 * 0.85 + 0.5);

        // Verify 2.0x and 3.0x 4K vector renders preserve premultiplied alpha & crisp glyphs.
        let sample = FloatBallTelemetry {
            ram_percent: 48,
            cpu_percent: 22,
            gpu_temp_c: Some(46),
            display_temp_c: Some(46),
            display_temp_label: "GPU".into(),
            display_ip: Some("223.104.189.251".into()),
            display_ip_label: "直连 · CN".into(),
            ip_online: true,
            effective_scale_percent: 200,
            ..Default::default()
        };
        for s in [2.0_f32, 3.0_f32] {
            let (w, h, buf) = render_widget_bgra(&RenderOptions {
                glass_tint: None,
                style: "capsule",
                show_ip: true,
                light: false,
                hovered: false,
                trim_flash: 0.0,
                ip_flash: 0.0,
                dpi_scale: s,
                telemetry: &sample,
            });
            assert_eq!(w, (354.0 * s).round() as i32);
            assert_eq!(h, (78.0 * s).round() as i32);
            let mut bright = 0usize;
            for px in buf.chunks_exact(4) {
                assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
                if px[3] > 200 && px[0] > 220 && px[1] > 220 && px[2] > 220 {
                    bright += 1;
                }
            }
            assert!(bright > 200, "missing crisp glyphs at {s}x: {bright}");
            assert!(buf[3] < 4, "shadow clipped at corner at {s}x");
        }
    }

    #[test]
    fn clamp_and_snap_supports_negative_multimonitor_coords() {
        // Left secondary monitor: [-1920..0, 0..1040]
        let (x, y) = clamp_and_snap_pos(
            -1915, 500, 258, 78, 14, 10, 14, 18, -1920, 0, 0, 1040, true, 18,
        );
        // Should snap tightly to left work-area margin (-1920 + 6 - 14 = -1928)
        assert_eq!(x, -1928);
        assert_eq!(y, 500);

        // Far off-screen right clamps cleanly to right work-area margin
        let (rx, ry) = clamp_and_snap_pos(
            500, 1200, 258, 78, 14, 10, 14, 18, -1920, 0, 0, 1040, true, 18,
        );
        assert_eq!(rx, -6 - (258 - 14));
        assert_eq!(ry, 1040 - 6 - (78 - 18));
    }

    #[test]
    fn native_glass_respects_mode_and_calendar_rollover() {
        let christmas = chrono::NaiveDate::from_ymd_opt(2026, 12, 25).unwrap();
        let mut colors = [0x80BDF3; 32];
        colors[0] = 0x42CBA3;
        let mut appearance = GlassAppearance {
            theme: "dark".into(),
            mode: DecorationMode::Auto,
            calendar: Some((christmas, colors)),
        };
        assert_eq!(appearance.tint(christmas), Some(0x42CBA3));
        assert_eq!(appearance.tint(christmas.succ_opt().unwrap()), Some(0x80BDF3));
        assert_eq!(appearance.tint(christmas.pred_opt().unwrap()), Some(0x80BDF3));
        let march = chrono::NaiveDate::from_ymd_opt(2027, 3, 1).unwrap();
        assert_eq!(appearance.tint(march), Some(0x62CBAB));
        appearance.mode = DecorationMode::Seasons;
        assert_eq!(appearance.tint(christmas), Some(0x80BDF3));
        appearance.mode = DecorationMode::Off;
        assert_eq!(appearance.tint(christmas), None);
    }

    #[test]
    fn renders_valid_premultiplied_bgra_for_all_variants() {
        let sample = FloatBallTelemetry {
            ram_percent: 46,
            ram_used_bytes: 15_461_882_266,
            ram_total_bytes: 33_608_114_176,
            cpu_percent: 18,
            gpu_temp_c: Some(45),
            gpu_util_percent: Some(11),
            gpu_name: Some("NVIDIA GeForce RTX 5060".into()),
            ssd_temp_c: Some(36),
            display_temp_c: Some(45),
            display_temp_label: "GPU".into(),
            cn_ip: Some("223.104.189.251".into()),
            cn_ip_country: Some("CN".into()),
            cn_ip_location: Some("中国 上海 电信".into()),
            public_ip: Some("104.28.14.9".into()),
            public_ip_country: Some("JP".into()),
            public_ip_location: Some("JP Tokyo · Cloudflare".into()),
            lan_ip: Some("192.0.2.12".into()),
            lan_adapter: Some("以太网".into()),
            tun_ip: Some("172.18.0.1".into()),
            tun_adapter: Some("singbox_tun".into()),
            last_changed_kind: Some("cn".into()),
            display_ip: Some("104.28.14.9".into()),
            display_ip_label: "代理 · JP".into(),
            ip_online: true,
            ip_mismatch: false,
            effective_scale_percent: 150,
        };
        let high_ip = FloatBallTelemetry {
            ram_percent: 82,
            cpu_percent: 68,
            gpu_temp_c: Some(71),
            display_temp_c: Some(71),
            display_ip: Some("223.104.189.251".into()),
            display_ip_label: "直连 · CN".into(),
            last_changed_kind: Some("cn".into()),
            ..sample.clone()
        };

        let cases = [
            ("capsule_dark_ip", "capsule", true, false, false, 0.0, 0.0, &sample),
            ("capsule_light_ip", "capsule", true, true, false, 0.0, 0.0, &sample),
            ("capsule_dark_ip_chg", "capsule", true, false, false, 0.0, 0.85, &high_ip),
            ("orb_dark_ip", "orb", true, false, false, 0.0, 0.0, &sample),
            ("orb_light_ip", "orb", true, true, false, 0.0, 0.0, &sample),
            ("capsule_compact", "capsule", false, false, false, 0.0, 0.0, &sample),
        ];

        let dump_dir = std::env::var("WINDECK_DUMP_PREVIEW_DIR").ok();
        let mut sheet_tiles: Vec<(String, i32, i32, Vec<u8>, bool)> = Vec::new();

        for (name, style, show_ip, light, hovered, flash, ip_flash, tel) in cases {
            let (w, h, buf) = render_widget_bgra(&RenderOptions {
                glass_tint: Some(0x42CBA3),
                style,
                show_ip,
                light,
                hovered,
                trim_flash: flash,
                ip_flash,
                dpi_scale: 1.5,
                telemetry: tel,
            });
            assert_eq!(buf.len(), (w as usize) * (h as usize) * 4);
            // Verify strict premultiplied alpha invariant required by UpdateLayeredWindow
            // AND verify GDI+ actually painted bright/dark text glyphs inside the canvas.
            let mut opaque_count = 0usize;
            let mut text_contrast_px = 0usize;
            for px in buf.chunks_exact(4) {
                assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3], "invalid premul in {name}");
                if px[3] > 200 {
                    opaque_count += 1;
                    if !light && px[0] > 220 && px[1] > 220 && px[2] > 220 {
                        text_contrast_px += 1;
                    } else if light && px[0] < 65 && px[1] < 65 && px[2] < 65 {
                        text_contrast_px += 1;
                    }
                }
            }
            assert!(opaque_count > 1000, "empty render in {name}");
            assert!(text_contrast_px > 40, "missing GDI+ text glyphs in {name}: {text_contrast_px}");
            // Corner pixel (0,0) must be transparent so shadow never clips harshly.
            assert!(buf[3] < 4, "shadow clipped at corner in {name}: alpha={}", buf[3]);
            if dump_dir.is_some() {
                sheet_tiles.push((name.to_string(), w, h, buf, light));
            }
        }

        if let Some(dir) = dump_dir {
            let _ = std::fs::create_dir_all(&dir);
            let sw = 1220usize;
            let sh = 740usize;
            let mut rgba = vec![0u8; sw * sh * 4];
            // Left half dark desktop wallpaper gradient, right half light wallpaper gradient.
            for y in 0..sh {
                let vy = y as f32 / sh as f32;
                for x in 0..sw {
                    let vx = x as f32 / sw as f32;
                    let idx = (y * sw + x) * 4;
                    if x < sw / 2 {
                        rgba[idx] = (14.0 + 18.0 * vx + 10.0 * vy) as u8;
                        rgba[idx + 1] = (20.0 + 26.0 * (1.0 - vy)) as u8;
                        rgba[idx + 2] = (34.0 + 38.0 * vx + 16.0 * (1.0 - vy)) as u8;
                    } else {
                        rgba[idx] = (218.0 + 24.0 * (1.0 - vy)) as u8;
                        rgba[idx + 1] = (228.0 + 18.0 * (1.0 - vy)) as u8;
                        rgba[idx + 2] = (242.0 + 10.0 * vy) as u8;
                    }
                    rgba[idx + 3] = 255;
                }
            }
            let positions = [
                (26, 28),   // capsule_dark_ip
                (636, 28),  // capsule_light_ip
                (26, 224),  // capsule_dark_ip_chg
                (44, 420),  // orb_dark_ip
                (680, 196), // orb_light_ip
                (660, 440), // capsule_compact
            ];
            for ((_, tw, th, tbuf, _), (ox, oy)) in sheet_tiles.iter().zip(positions.iter()) {
                for y in 0..(*th as usize) {
                    let dy = *oy + y;
                    if dy >= sh {
                        continue;
                    }
                    for x in 0..(*tw as usize) {
                        let dx = *ox + x;
                        if dx >= sw {
                            continue;
                        }
                        let si = (y * (*tw as usize) + x) * 4;
                        let di = (dy * sw + dx) * 4;
                        let sb = tbuf[si] as f32 / 255.0;
                        let sg = tbuf[si + 1] as f32 / 255.0;
                        let sr = tbuf[si + 2] as f32 / 255.0;
                        let sa = tbuf[si + 3] as f32 / 255.0;
                        let inv = 1.0 - sa;
                        rgba[di] = ((sr + rgba[di] as f32 / 255.0 * inv).clamp(0.0, 1.0) * 255.0) as u8;
                        rgba[di + 1] = ((sg + rgba[di + 1] as f32 / 255.0 * inv).clamp(0.0, 1.0) * 255.0) as u8;
                        rgba[di + 2] = ((sb + rgba[di + 2] as f32 / 255.0 * inv).clamp(0.0, 1.0) * 255.0) as u8;
                        rgba[di + 3] = 255;
                    }
                }
            }
            let png_bytes = encode_uncompressed_png(sw as u32, sh as u32, &rgba);
            let out_path = std::path::Path::new(&dir).join("float_ball_preview.png");
            std::fs::write(out_path, png_bytes).expect("write preview png");
        }
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if (c & 1) != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
            }
        }
        !c
    }

    fn push_chunk(out: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]) {
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(tag);
        out.extend_from_slice(payload);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }

    fn encode_uncompressed_png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
        let mut raw = Vec::with_capacity((h as usize) * (1 + (w as usize) * 4));
        for y in 0..(h as usize) {
            raw.push(0); // filter type None
            let start = y * (w as usize) * 4;
            raw.extend_from_slice(&rgba[start..start + (w as usize) * 4]);
        }
        // Minimal zlib wrapper with stored deflate blocks (0 external crates).
        let mut zlib = Vec::with_capacity(raw.len() + 64);
        zlib.push(0x78);
        zlib.push(0x01);
        let mut offset = 0usize;
        while offset < raw.len() {
            let chunk = (raw.len() - offset).min(65535);
            let is_last = offset + chunk >= raw.len();
            zlib.push(if is_last { 0x01 } else { 0x00 });
            let len = chunk as u16;
            zlib.extend_from_slice(&len.to_le_bytes());
            zlib.extend_from_slice(&(!len).to_le_bytes());
            zlib.extend_from_slice(&raw[offset..offset + chunk]);
            offset += chunk;
        }
        // Adler-32 checksum
        let mut s1 = 1u32;
        let mut s2 = 0u32;
        for &b in &raw {
            s1 = (s1 + b as u32) % 65521;
            s2 = (s2 + s1) % 65521;
        }
        zlib.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());

        let mut png = Vec::with_capacity(zlib.len() + 64);
        png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&w.to_be_bytes());
        ihdr.extend_from_slice(&h.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
        push_chunk(&mut png, b"IHDR", &ihdr);
        push_chunk(&mut png, b"IDAT", &zlib);
        push_chunk(&mut png, b"IEND", &[]);
        png
    }
}
