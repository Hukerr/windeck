//! On-demand lightweight native Win32 quick tools:
//! - Screen Color Picker with 11×11 physical-pixel magnifier grid (PMv2 DPI, zero mouse hooks)
//! - System Font Inventory via GDI `EnumFontFamiliesExW` (monospace & CJK script detection)
//! - Quick Clipboard sanitizer (strip rich formatting to plain text / empty clipboard)
//!
//! Zero Tauri framework imports, zero new external crates, zero background threads.

use std::collections::BTreeMap;

use crate::core::error::{AppError, AppResult};
use crate::core::types::{ClipboardActionResult, ColorSampleResult, SystemFontEntry};

/// Converts `sRGB (0..=255)` to `(h_deg 0..=360, s_pct 0..=100, l_pct 0..=100)`.
pub fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (u16, u8, u8) {
    let rf = r as f64 / 255.0;
    let gf = g as f64 / 255.0;
    let bf = b as f64 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;
    let l = (max + min) / 2.0;

    let (h, s) = if delta.abs() < f64::EPSILON {
        (0.0, 0.0)
    } else {
        let s = delta / (1.0 - (2.0 * l - 1.0).abs());
        let mut h = if (max - rf).abs() < f64::EPSILON {
            ((gf - bf) / delta) % 6.0
        } else if (max - gf).abs() < f64::EPSILON {
            (bf - rf) / delta + 2.0
        } else {
            (rf - gf) / delta + 4.0
        };
        h *= 60.0;
        if h < 0.0 {
            h += 360.0;
        }
        (h, s)
    };

    (
        (h.round() as u16) % 360,
        (s * 100.0).round().clamp(0.0, 100.0) as u8,
        (l * 100.0).round().clamp(0.0, 100.0) as u8,
    )
}

/// Converts `sRGB (0..=255)` to `(h_deg 0..=360, s_pct 0..=100, v_pct 0..=100)`.
pub fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (u16, u8, u8) {
    let rf = r as f64 / 255.0;
    let gf = g as f64 / 255.0;
    let bf = b as f64 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;
    let s = if max <= f64::EPSILON { 0.0 } else { delta / max };
    let (h, _, _) = rgb_to_hsl(r, g, b);
    (
        h,
        (s * 100.0).round().clamp(0.0, 100.0) as u8,
        (max * 100.0).round().clamp(0.0, 100.0) as u8,
    )
}

/// Returns `true` when dark foreground text has higher contrast over `(r, g, b)` (WCAG 2.1).
pub fn prefer_dark_text_on(r: u8, g: u8, b: u8) -> bool {
    let lin = |c: u8| {
        let v = c as f64 / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let lum = 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
    lum > 0.179
}

pub fn sample_cursor_color(grid_radius: u32) -> AppResult<ColorSampleResult> {
    let radius = grid_radius.clamp(0, 7) as i32;
    let size = (radius * 2 + 1) as usize;

    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use std::mem::size_of;
        use windows::Win32::Foundation::{HWND, POINT};
        use windows::Win32::Graphics::Gdi::{
            BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
            GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
            DIB_RGB_COLORS, SRCCOPY,
        };
        use windows::Win32::UI::HiDpi::{
            SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

        let prev_dpi = unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
        };
        struct DpiReset(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT);
        impl Drop for DpiReset {
            fn drop(&mut self) {
                if !self.0 .0.is_null() {
                    unsafe {
                        let _ = SetThreadDpiAwarenessContext(self.0);
                    }
                }
            }
        }
        let _reset = DpiReset(prev_dpi);

        let mut pt = POINT::default();
        unsafe { GetCursorPos(&mut pt) }
            .map_err(|e| AppError::System(format!("读取鼠标坐标失败: {e}")))?;

        // Check cross-window capture keys without installing any keyboard/mouse hook:
        // Alt+C (0x12 + 0x43) or F2 (0x71) captures current pixel; Esc (0x1B) exits live mode.
        let alt_down = unsafe { (GetAsyncKeyState(0x12) as u16 & 0x8000) != 0 };
        let c_down = unsafe { (GetAsyncKeyState(0x43) as u16 & 0x8000) != 0 };
        let f2_down = unsafe { (GetAsyncKeyState(0x71) as u16 & 0x8000) != 0 };
        let esc_down = unsafe { (GetAsyncKeyState(0x1B) as u16 & 0x8000) != 0 };

        let screen_dc = unsafe { GetDC(HWND::default()) };
        if screen_dc.is_invalid() {
            return Err(AppError::System("无法获取屏幕 DC".into()));
        }
        let mem_dc = unsafe { CreateCompatibleDC(screen_dc) };
        let bmp = unsafe { CreateCompatibleBitmap(screen_dc, size as i32, size as i32) };
        let old = unsafe { SelectObject(mem_dc, bmp) };

        let _ = unsafe {
            BitBlt(
                mem_dc,
                0,
                0,
                size as i32,
                size as i32,
                screen_dc,
                pt.x - radius,
                pt.y - radius,
                SRCCOPY,
            )
        };

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size as i32,
                biHeight: -(size as i32), // top-down rows
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; size * size * 4];
        unsafe {
            let _ = GetDIBits(
                mem_dc,
                bmp,
                0,
                size as u32,
                Some(bgra.as_mut_ptr().cast::<c_void>()),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            let _ = SelectObject(mem_dc, old);
            let _ = DeleteObject(bmp);
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(HWND::default(), screen_dc);
        }

        let mut pixels = Vec::with_capacity(size * size);
        for chunk in bgra.chunks_exact(4) {
            let (b, g, r) = (chunk[0], chunk[1], chunk[2]);
            pixels.push(format!("#{r:02X}{g:02X}{b:02X}"));
        }
        let center_idx = (radius as usize) * size + (radius as usize);
        let off = center_idx * 4;
        let (b, g, r) = (bgra[off], bgra[off + 1], bgra[off + 2]);
        let (hh, hs, hl) = rgb_to_hsl(r, g, b);
        let (vh, vs, vv) = rgb_to_hsv(r, g, b);

        Ok(ColorSampleResult {
            x: pt.x,
            y: pt.y,
            r,
            g,
            b,
            hex: format!("#{r:02X}{g:02X}{b:02X}"),
            rgb_css: format!("rgb({r}, {g}, {b})"),
            hsl_css: format!("hsl({hh}, {hs}%, {hl}%)"),
            hsv_css: format!("hsv({vh}, {vs}%, {vv}%)"),
            prefer_dark_text: prefer_dark_text_on(r, g, b),
            grid_size: size as u32,
            pixels,
            capture_hotkey_pressed: f2_down || (alt_down && c_down),
            cancel_key_pressed: esc_down,
        })
    }
    #[cfg(not(windows))]
    {
        let _ = size;
        Err(AppError::System("屏幕取色器仅支持 Windows".into()))
    }
}

pub fn list_system_fonts() -> AppResult<Vec<SystemFontEntry>> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{HWND, LPARAM};
        use windows::Win32::Graphics::Gdi::{
            EnumFontFamiliesExW, GetDC, ReleaseDC, DEFAULT_CHARSET, FIXED_PITCH, FONT_CHARSET,
            LOGFONTW, TEXTMETRICW, TRUETYPE_FONTTYPE,
        };

        struct FontAcc {
            family: String,
            is_monospace: bool,
            supports_cjk: bool,
            font_type: String,
        }

        unsafe extern "system" fn cb(
            lf: *const LOGFONTW,
            _tm: *const TEXTMETRICW,
            font_type: u32,
            lparam: LPARAM,
        ) -> i32 {
            if lf.is_null() {
                return 1;
            }
            let map = &mut *(lparam.0 as *mut BTreeMap<String, FontAcc>);
            let lf_ref = &*lf;
            let end = lf_ref
                .lfFaceName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(lf_ref.lfFaceName.len());
            let name = String::from_utf16_lossy(&lf_ref.lfFaceName[..end])
                .trim()
                .to_string();
            // Skip vertical writing `@` aliases.
            if name.is_empty() || name.starts_with('@') {
                return 1;
            }
            let charset = lf_ref.lfCharSet.0;
            // GB2312 (134), CHINESEBIG5 (136), SHIFTJIS (128), HANGEUL (129)
            let is_cjk = matches!(charset, 128 | 129 | 134 | 136);
            let is_mono = (lf_ref.lfPitchAndFamily & 0x03) == FIXED_PITCH.0;
            let kind = if (font_type & TRUETYPE_FONTTYPE) != 0 {
                "TrueType"
            } else if (font_type & 0x0001) != 0 {
                "Raster"
            } else {
                "OpenType / Vector"
            };

            let key = name.to_ascii_lowercase();
            let entry = map.entry(key).or_insert_with(|| FontAcc {
                family: name,
                is_monospace: is_mono,
                supports_cjk: is_cjk,
                font_type: kind.to_string(),
            });
            entry.is_monospace |= is_mono;
            entry.supports_cjk |= is_cjk;
            if kind == "TrueType" {
                entry.font_type = "TrueType".into();
            }
            1
        }

        let hdc = unsafe { GetDC(HWND::default()) };
        if hdc.is_invalid() {
            return Err(AppError::System("无法获取屏幕 DC 枚举字体".into()));
        }
        let mut lf = LOGFONTW {
            lfCharSet: FONT_CHARSET(DEFAULT_CHARSET.0),
            ..Default::default()
        };
        let mut map: BTreeMap<String, FontAcc> = BTreeMap::new();
        unsafe {
            let _ = EnumFontFamiliesExW(
                hdc,
                &mut lf,
                Some(cb),
                LPARAM((&mut map as *mut BTreeMap<String, FontAcc>) as isize),
                0,
            );
            let _ = ReleaseDC(HWND::default(), hdc);
        }

        let mut list: Vec<SystemFontEntry> = map
            .into_values()
            .map(|a| SystemFontEntry {
                family: a.family,
                is_monospace: a.is_monospace,
                supports_cjk: a.supports_cjk,
                font_type: a.font_type,
            })
            .collect();
        list.sort_by(|a, b| a.family.to_lowercase().cmp(&b.family.to_lowercase()));
        Ok(list)
    }
    #[cfg(not(windows))]
    {
        Ok(Vec::new())
    }
}

/// `"clear"` empties the Windows clipboard; `"plain"` strips rich HTML/RTF formatting and keeps UTF-16 text.
pub fn clipboard_quick_action(mode: &str) -> AppResult<ClipboardActionResult> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
        use windows::Win32::System::DataExchange::{
            CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
        };
        use windows::Win32::System::Memory::{
            GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
        };
        const CF_UNICODETEXT: u32 = 13;

        unsafe { OpenClipboard(HWND::default()) }
            .map_err(|_| AppError::System("剪贴板正被其他程序占用，请稍后重试".into()))?;
        struct ClipGuard;
        impl Drop for ClipGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = CloseClipboard();
                }
            }
        }
        let _cg = ClipGuard;

        if mode == "clear" {
            unsafe { EmptyClipboard() }
                .map_err(|e| AppError::System(format!("清空剪贴板失败: {e}")))?;
            return Ok(ClipboardActionResult {
                ok: true,
                message: "已清空系统剪贴板（防误粘贴敏感内容）".into(),
                char_count: 0,
            });
        }

        if mode == "plain" {
            let Ok(hdata) = (unsafe { GetClipboardData(CF_UNICODETEXT) }) else {
                return Ok(ClipboardActionResult {
                    ok: false,
                    message: "当前剪贴板中没有文本内容".into(),
                    char_count: 0,
                });
            };
            let hglob = HGLOBAL(hdata.0);
            let byte_size = unsafe { GlobalSize(hglob) };
            if byte_size < 2 {
                return Ok(ClipboardActionResult {
                    ok: false,
                    message: "当前剪贴板中没有有效文本内容".into(),
                    char_count: 0,
                });
            }
            const MAX_CHARS: usize = 2 * 1024 * 1024;
            let max_u16 = (byte_size / 2).min(MAX_CHARS);

            let ptr = unsafe { GlobalLock(hglob) } as *const u16;
            if ptr.is_null() {
                return Ok(ClipboardActionResult {
                    ok: false,
                    message: "读取剪贴板文本失败".into(),
                    char_count: 0,
                });
            }
            let mut len = 0usize;
            unsafe {
                while len < max_u16 && *ptr.add(len) != 0 {
                    len += 1;
                }
            }
            let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
            let text = String::from_utf16_lossy(slice);
            unsafe {
                let _ = GlobalUnlock(hglob);
            }
            let char_count = text.chars().count();
            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = wide.len() * 2;

            // Allocate and populate the replacement buffer BEFORE calling EmptyClipboard()
            // so allocation/lock failures never wipe the user's existing clipboard contents.
            let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes) }
                .map_err(|e| AppError::System(format!("分配剪贴板内存失败: {e}")))?;
            let dst = unsafe { GlobalLock(hmem) } as *mut u16;
            if dst.is_null() {
                unsafe {
                    let _ = GlobalFree(hmem);
                }
                return Err(AppError::System("锁定剪贴板内存失败".into()));
            }
            unsafe {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
                let _ = GlobalUnlock(hmem);
            }

            if let Err(e) = unsafe { EmptyClipboard() } {
                unsafe {
                    let _ = GlobalFree(hmem);
                }
                return Err(AppError::System(format!("重置剪贴板失败: {e}")));
            }
            if let Err(e) = unsafe { SetClipboardData(CF_UNICODETEXT, HANDLE(hmem.0)) } {
                // Ownership only transfers to Windows on SetClipboardData success.
                unsafe {
                    let _ = GlobalFree(hmem);
                }
                return Err(AppError::System(format!("写入纯文本剪贴板失败: {e}")));
            }
            return Ok(ClipboardActionResult {
                ok: true,
                message: format!("已剥离富文本格式，保留 {char_count} 个纯文本字符"),
                char_count,
            });
        }

        Err(AppError::InvalidInput(format!("不支持的剪贴板操作: {mode}")))
    }
    #[cfg(not(windows))]
    {
        let _ = mode;
        Err(AppError::System("仅支持 Windows".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_conversions_and_contrast() {
        assert_eq!(rgb_to_hsl(0, 113, 227), (210, 100, 45));
        assert_eq!(rgb_to_hsl(255, 255, 255), (0, 0, 100));
        assert_eq!(rgb_to_hsl(0, 0, 0), (0, 0, 0));
        assert_eq!(rgb_to_hsv(255, 0, 0), (0, 100, 100));
        assert_eq!(rgb_to_hsv(0, 0, 0), (0, 0, 0));
        assert!(prefer_dark_text_on(245, 247, 250));
        assert!(!prefer_dark_text_on(15, 22, 36));
    }

    #[test]
    fn list_system_fonts_smoke() {
        let fonts = list_system_fonts().unwrap();
        #[cfg(windows)]
        assert!(!fonts.is_empty());
        assert!(fonts.iter().all(|f| !f.family.starts_with('@')));
    }
}
