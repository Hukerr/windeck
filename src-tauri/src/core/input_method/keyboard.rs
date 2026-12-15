use std::mem::size_of;

use serde::{Deserialize, Serialize};
use windows::core::Interface;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Accessibility::{
    FILTERKEYS, SKF_HOTKEYACTIVE, SKF_STICKYKEYSON, STICKYKEYS, TOGGLEKEYS,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardLayout, GetKeyboardLayoutNameW, MapVirtualKeyW,
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC,
    VIRTUAL_KEY, VK_CAPITAL, VK_CONTROL, VK_LSHIFT, VK_LWIN, VK_MENU, VK_NUMLOCK, VK_RSHIFT,
    VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::TextServices::{
    CLSID_TF_InputProcessorProfiles, ITfInputProcessorProfileMgr, ITfInputProcessorProfiles,
    GUID_TFCAT_TIP_KEYBOARD, TF_INPUTPROCESSORPROFILE, TF_IPPMF_FORSESSION, TF_IPP_FLAG_ENABLED,
    TF_IPP_FLAG_SUBSTITUTEDBYINPUTPROCESSOR, TF_PROFILETYPE_INPUTPROCESSOR,
    TF_PROFILETYPE_KEYBOARDLAYOUT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, SystemParametersInfoW, FKF_FILTERKEYSON,
    FKF_HOTKEYACTIVE, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_GETFILTERKEYS, SPI_GETSTICKYKEYS,
    SPI_GETTOGGLEKEYS, SPI_SETFILTERKEYS, SPI_SETSTICKYKEYS, SPI_SETTOGGLEKEYS,
    SYSTEM_PARAMETERS_INFO_ACTION, TKF_TOGGLEKEYSON,
};

use super::Preference;
use crate::core::error::{AppError, AppResult};
use crate::core::types::RegHive;
use crate::core::win_util::reg;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveState {
    active_tip: Option<String>,
    caps: bool,
    num: bool,
    left_shift: bool,
    right_shift: bool,
    ctrl: bool,
    alt: bool,
}

fn down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(key.0.into()) < 0 }
}

fn locked(key: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(key.0.into()) & 1 != 0 }
}

fn require_foreground() -> AppResult<()> {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
    if pid != std::process::id() {
        return Err(AppError::InvalidInput("请先将 WinDeck 切到前台".into()));
    }
    Ok(())
}

// Key state, keyboard layout and TSF are associated with the UI thread. Call these
// short commands synchronously on Tauri's Windows event loop (already COM-initialized).
pub fn live_state() -> AppResult<LiveState> {
    require_foreground()?;
    Ok(LiveState {
        active_tip: active_tip(),
        caps: locked(VK_CAPITAL),
        num: locked(VK_NUMLOCK),
        left_shift: down(VK_LSHIFT),
        right_shift: down(VK_RSHIFT),
        ctrl: down(VK_CONTROL),
        alt: down(VK_MENU),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InputKey {
    CapsOff,
    ToggleMode,
}

pub fn send_key(action: InputKey) -> AppResult<()> {
    require_foreground()?;
    let key = match action {
        InputKey::CapsOff if !locked(VK_CAPITAL) => return Ok(()),
        InputKey::CapsOff => VK_CAPITAL,
        InputKey::ToggleMode => VK_LSHIFT,
    };
    if [VK_SHIFT, VK_MENU, VK_CONTROL, VK_LWIN, VK_RWIN, VK_CAPITAL]
        .into_iter()
        .any(down)
    {
        return Err(AppError::InvalidInput(
            "请先松开 Shift、Ctrl、Alt、Win 和 Caps Lock 键".into(),
        ));
    }
    let scan = unsafe { MapVirtualKeyW(key.0.into(), MAPVK_VK_TO_VSC) } as u16;
    let event = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                wScan: scan,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let input = [event(Default::default()), event(KEYEVENTF_KEYUP)];
    let sent = unsafe { SendInput(&input, size_of::<INPUT>() as i32) };
    if sent == 1 {
        unsafe { SendInput(&input[1..], size_of::<INPUT>() as i32) };
    }
    if sent != 2 {
        return Err(AppError::System(
            "Windows 未能发送完整的按键，请用键盘重试".into(),
        ));
    }
    Ok(())
}

fn manager() -> windows::core::Result<ITfInputProcessorProfileMgr> {
    unsafe { CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER) }
}

fn text_tip(profile: &TF_INPUTPROCESSORPROFILE) -> String {
    format!(
        "{:04X}:{{{:?}}}{{{:?}}}",
        profile.langid, profile.clsid, profile.guidProfile
    )
}

fn active_tip() -> Option<String> {
    let mut profile = TF_INPUTPROCESSORPROFILE::default();
    if let Ok(manager) = manager() {
        if unsafe { manager.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut profile) }.is_ok()
            && profile.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR
        {
            return Some(text_tip(&profile));
        }
    }
    let mut name = [0; 9];
    unsafe { GetKeyboardLayoutNameW(&mut name) }.ok()?;
    let lang = unsafe { GetKeyboardLayout(0) }.0 as usize as u16;
    Some(format!(
        "{lang:04X}:{}",
        String::from_utf16_lossy(&name[..8])
    ))
}

fn matches_profile(profile: &TF_INPUTPROCESSORPROFILE, id: &str) -> bool {
    if profile.dwFlags & TF_IPP_FLAG_ENABLED == 0
        || profile.dwFlags & TF_IPP_FLAG_SUBSTITUTEDBYINPUTPROCESSOR != 0
    {
        return false;
    }
    if profile.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR {
        return profile.catid == GUID_TFCAT_TIP_KEYBOARD && text_tip(profile) == id;
    }
    if profile.dwProfileType != TF_PROFILETYPE_KEYBOARDLAYOUT
        || id.len() != 13
        || profile.hkl.0.is_null()
    {
        return false;
    }
    // A standard HKL uses the layout's language in the high word. Variant layouts
    // carry an Fxxx device ID instead, identified by the registry's "Layout Id".
    let layout = &id[5..];
    let device = (profile.hkl.0 as usize >> 16) as u16;
    if let Some(code) = layout.strip_prefix("0000") {
        return u16::from_str_radix(code, 16) == Ok(device);
    }
    let subkey = format!(r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts\{layout}");
    reg::read_string(RegHive::Hklm, &subkey, "Layout Id", false)
        .and_then(|(s, _)| u16::from_str_radix(&s, 16).ok())
        .is_some_and(|variant| device == (0xF000 | variant))
}

pub fn switch_profile(id: &str) -> AppResult<()> {
    require_foreground()?;
    if !super::valid_tip(id) {
        return Err(AppError::InvalidInput("输入法标识无效".into()));
    }
    let lang = u16::from_str_radix(&id[..4], 16)
        .map_err(|_| AppError::InvalidInput("输入语言无效".into()))?;
    let failed = |e| AppError::System(format!("Windows 拒绝切换输入法：{e}"));
    let manager = manager().map_err(failed)?;
    let profiles: ITfInputProcessorProfiles = manager.cast().map_err(failed)?;
    let list = unsafe { manager.EnumProfiles(lang) }.map_err(failed)?;
    let mut item = [TF_INPUTPROCESSORPROFILE::default()];
    loop {
        let mut fetched = 0;
        unsafe { list.Next(&mut item, &mut fetched) }.map_err(failed)?;
        if fetched == 0 {
            return Err(AppError::InvalidInput(
                "找不到已启用的输入法，请重新检测或按 Win + 空格切换".into(),
            ));
        }
        let p = item[0];
        if p.langid != lang || !matches_profile(&p, id) {
            continue;
        }
        require_foreground()?;
        let previous = unsafe { profiles.GetCurrentLanguage() }.map_err(failed)?;
        if previous != lang {
            unsafe { profiles.ChangeCurrentLanguage(lang) }.map_err(failed)?;
        }
        // Preserve S_FALSE (profile disabled) which the generated Result<()> maps to Ok.
        let result = unsafe {
            (manager.vtable().ActivateProfile)(
                manager.as_raw(),
                p.dwProfileType,
                p.langid,
                &p.clsid,
                &p.guidProfile,
                p.hkl,
                TF_IPPMF_FORSESSION,
            )
        };
        if result.0 != 0 {
            if previous != lang {
                let _ = unsafe { profiles.ChangeCurrentLanguage(previous) };
            }
            return Err(AppError::System(format!(
                "切换输入法失败 ({result:?})，请按 Win + 空格重试"
            )));
        }
        return Ok(());
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    toggle_tone: Option<bool>,
    sticky: Option<bool>,
    sticky_shortcut: Option<bool>,
    filter: Option<bool>,
    filter_shortcut: Option<bool>,
}

fn parameters<T>(action: SYSTEM_PARAMETERS_INFO_ACTION, data: &mut T, save: bool) -> AppResult<()> {
    let flags = if save {
        SPIF_UPDATEINIFILE | SPIF_SENDCHANGE
    } else {
        Default::default()
    };
    unsafe {
        SystemParametersInfoW(
            action,
            size_of::<T>() as u32,
            Some(std::ptr::from_mut(data).cast()),
            flags,
        )
    }
    .map_err(|e| AppError::System(format!("访问键盘辅助选项失败：{e}")))
}

fn sticky_keys() -> AppResult<STICKYKEYS> {
    let mut data = STICKYKEYS {
        cbSize: size_of::<STICKYKEYS>() as u32,
        ..Default::default()
    };
    parameters(SPI_GETSTICKYKEYS, &mut data, false)?;
    Ok(data)
}

fn filter_keys() -> AppResult<FILTERKEYS> {
    let mut data = FILTERKEYS {
        cbSize: size_of::<FILTERKEYS>() as u32,
        ..Default::default()
    };
    parameters(SPI_GETFILTERKEYS, &mut data, false)?;
    Ok(data)
}

fn toggle_keys() -> AppResult<TOGGLEKEYS> {
    let mut data = TOGGLEKEYS {
        cbSize: size_of::<TOGGLEKEYS>() as u32,
        ..Default::default()
    };
    parameters(SPI_GETTOGGLEKEYS, &mut data, false)?;
    Ok(data)
}

pub fn options() -> Options {
    let sticky = sticky_keys().ok().map(|k| k.dwFlags);
    let filter = filter_keys().ok().map(|k| k.dwFlags);
    Options {
        toggle_tone: toggle_keys()
            .ok()
            .map(|k| k.dwFlags & TKF_TOGGLEKEYSON != 0),
        sticky: sticky.map(|flags| flags.contains(SKF_STICKYKEYSON)),
        sticky_shortcut: sticky.map(|flags| flags.contains(SKF_HOTKEYACTIVE)),
        filter: filter.map(|flags| flags & FKF_FILTERKEYSON != 0),
        filter_shortcut: filter.map(|flags| flags & FKF_HOTKEYACTIVE != 0),
    }
}

pub(super) fn read_option(pref: &Preference) -> AppResult<Preference> {
    let state = options();
    match pref {
        Preference::ToggleTone(_) => state.toggle_tone.map(Preference::ToggleTone),
        Preference::Sticky(_) => state.sticky.map(Preference::Sticky),
        Preference::StickyShortcut(_) => state.sticky_shortcut.map(Preference::StickyShortcut),
        Preference::Filter(_) => state.filter.map(Preference::Filter),
        Preference::FilterShortcut(_) => state.filter_shortcut.map(Preference::FilterShortcut),
        _ => None,
    }
    .ok_or_else(|| AppError::System("无法读取该键盘辅助选项".into()))
}

fn update_flag(flags: &mut u32, mask: u32, on: bool) {
    if on {
        *flags |= mask;
    } else {
        *flags &= !mask;
    }
}

pub(super) fn write_option(pref: &Preference) -> AppResult<()> {
    match pref {
        Preference::ToggleTone(on) => {
            let mut data = toggle_keys()?;
            update_flag(&mut data.dwFlags, TKF_TOGGLEKEYSON, *on);
            parameters(SPI_SETTOGGLEKEYS, &mut data, true)
        }
        Preference::Sticky(on) | Preference::StickyShortcut(on) => {
            let mut data = sticky_keys()?;
            let mask = if matches!(pref, Preference::Sticky(_)) {
                SKF_STICKYKEYSON
            } else {
                SKF_HOTKEYACTIVE
            };
            update_flag(&mut data.dwFlags.0, mask.0, *on);
            parameters(SPI_SETSTICKYKEYS, &mut data, true)
        }
        Preference::Filter(on) | Preference::FilterShortcut(on) => {
            let mut data = filter_keys()?;
            let mask = if matches!(pref, Preference::Filter(_)) {
                FKF_FILTERKEYSON
            } else {
                FKF_HOTKEYACTIVE
            };
            update_flag(&mut data.dwFlags, mask, *on);
            parameters(SPI_SETFILTERKEYS, &mut data, true)
        }
        _ => Err(AppError::InvalidInput("未知键盘辅助选项".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_enabled_keyboard_profiles_are_selectable() {
        let mut profile = TF_INPUTPROCESSORPROFILE {
            langid: 0x804,
            dwProfileType: TF_PROFILETYPE_INPUTPROCESSOR,
            catid: GUID_TFCAT_TIP_KEYBOARD,
            dwFlags: TF_IPP_FLAG_ENABLED,
            ..Default::default()
        };
        let tip = text_tip(&profile);
        assert!(super::super::valid_tip(&tip));
        assert!(matches_profile(&profile, &tip));
        profile.dwFlags = 0;
        assert!(!matches_profile(&profile, &tip));
        profile.dwFlags = TF_IPP_FLAG_ENABLED | TF_IPP_FLAG_SUBSTITUTEDBYINPUTPROCESSOR;
        assert!(!matches_profile(&profile, &tip));
        profile.dwFlags = TF_IPP_FLAG_ENABLED;
        profile.catid = Default::default();
        assert!(!matches_profile(&profile, &tip));
    }

    #[test]
    fn changing_shortcut_preserves_accessibility_flags() {
        let mut flags = 0x10003;
        update_flag(&mut flags, SKF_HOTKEYACTIVE.0, true);
        assert_eq!(flags, 0x10007);
        update_flag(&mut flags, SKF_HOTKEYACTIVE.0, false);
        assert_eq!(flags, 0x10003);
        update_flag(&mut flags, SKF_HOTKEYACTIVE.0, false);
        assert_eq!(flags, 0x10003);
    }
}
