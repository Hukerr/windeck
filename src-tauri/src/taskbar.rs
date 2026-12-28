//! Windows taskbar identity for the dashboard and its independent weather window.
use std::sync::LazyLock;
use tauri::utils::platform::WINDOWS_APP_ICON_RESOURCE_ID;
use tauri::{Manager, WebviewWindow};
use windows::core::{w, HSTRING, PCWSTR, PROPVARIANT};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_AppUserModel_ID, PKEY_AppUserModel_RelaunchCommand,
    PKEY_AppUserModel_RelaunchDisplayNameResource, PKEY_AppUserModel_RelaunchIconResource,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantChangeType, PVCHF_DEFAULT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{
    DefSubclassProc, RemoveWindowSubclass, SetCurrentProcessExplicitAppUserModelID,
    SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongW, LoadImageW, RegisterWindowMessageW, SendMessageW, SetWindowLongW, GWL_EXSTYLE,
    ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_SHARED, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
    STYLESTRUCT, WM_DESTROY, WM_DPICHANGED, WM_NCDESTROY, WM_SETICON, WM_STYLECHANGING,
    WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    Main,
    Weather,
}

pub(crate) fn identify_process(identifier: &str) {
    // Use the same ID as the installer even when starting from a portable exe or via UAC.
    let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(identifier)) };
}

pub(crate) fn install(win: &WebviewWindow, role: Role) -> tauri::Result<()> {
    // Window subclassing must run on the HWND's thread, including for async weather commands.
    let window = win.clone();
    win.run_on_main_thread(move || {
        if let Ok(hwnd) = window.hwnd() {
            let hwnd = HWND(hwnd.0.cast());
            attach(hwnd, role, &window.config().identifier);
        }
    })
}

// Shared executable resources remain valid across WebView destruction and recreation.
// Tauri normally assigns only ICON_SMALL. Explorer can request either size.
fn set_icons(hwnd: HWND) {
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return;
        };
        let resource = PCWSTR(WINDOWS_APP_ICON_RESOURCE_ID as usize as *const u16);
        let dpi = GetDpiForWindow(hwnd);
        for (kind, width, height) in [
            (ICON_BIG, SM_CXICON, SM_CYICON),
            (ICON_SMALL, SM_CXSMICON, SM_CYSMICON),
        ] {
            if let Ok(icon) = LoadImageW(
                HINSTANCE(module.0),
                resource,
                IMAGE_ICON,
                GetSystemMetricsForDpi(width, dpi),
                GetSystemMetricsForDpi(height, dpi),
                LR_SHARED,
            ) {
                SendMessageW(
                    hwnd,
                    WM_SETICON,
                    WPARAM(kind as usize),
                    LPARAM(icon.0 as isize),
                );
            }
        }
    }
}

// The shell otherwise guesses a shortcut, which can have a stale or blocked icon.
// Set ID last so the taskbar sees a complete set of relaunch properties.
fn set_identity(hwnd: HWND, identifier: Option<&str>) -> windows::core::Result<()> {
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(hwnd)? };
    let keys = [
        PKEY_AppUserModel_RelaunchCommand,
        PKEY_AppUserModel_RelaunchDisplayNameResource,
        PKEY_AppUserModel_RelaunchIconResource,
        PKEY_AppUserModel_ID,
    ];
    if let Some(id) = identifier {
        let Ok(exe) = crate::quietshift::entry() else {
            return Ok(());
        };
        let command = format!("\"{}\"", exe.display());
        let icon = format!("{},-{WINDOWS_APP_ICON_RESOURCE_ID}", exe.display());
        for (key, value) in keys
            .iter()
            .zip([command.as_str(), "WinDeck", icon.as_str(), id])
        {
            let mut string = PROPVARIANT::default();
            unsafe {
                PropVariantChangeType(
                    &mut string,
                    &PROPVARIANT::from(value),
                    PVCHF_DEFAULT,
                    VT_LPWSTR,
                )?;
                store.SetValue(key, &string)?;
            }
        }
    } else {
        // Window property stores require explicit VT_EMPTY cleanup before destruction.
        for key in keys.iter().rev() {
            let _ = unsafe { store.SetValue(key, &PROPVARIANT::default()) };
        }
    }
    Ok(())
}

fn weather_style(style: u32) -> u32 {
    (style & !WS_EX_APPWINDOW.0) | WS_EX_TOOLWINDOW.0
}

static TASKBAR_CREATED: LazyLock<u32> =
    LazyLock::new(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });

fn attach(hwnd: HWND, role: Role, identifier: &str) {
    set_icons(hwnd);
    unsafe {
        let hooked = SetWindowSubclass(hwnd, Some(window_proc), 1, role as usize).as_bool();
        if role == Role::Weather {
            let style = GetWindowLongW(hwnd, GWL_EXSTYLE);
            SetWindowLongW(hwnd, GWL_EXSTYLE, weather_style(style as u32) as i32);
        } else if hooked {
            // Install only when we can also release the window properties on WM_DESTROY.
            if set_identity(hwnd, Some(identifier)).is_err() {
                let _ = set_identity(hwnd, None);
            }
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    subclass: usize,
    role: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(window_proc), subclass);
    } else if msg == WM_DESTROY && role == Role::Main as usize {
        let _ = set_identity(hwnd, None);
    } else if msg == WM_STYLECHANGING
        && role == Role::Weather as usize
        && wparam.0 as i32 == GWL_EXSTYLE.0
    {
        // Tao rewrites the full style on show/hide. Its skip_taskbar calls DeleteTab,
        // which alone cannot prevent Explorer rediscovering this window after restart.
        if let Some(change) = (lparam.0 as *mut STYLESTRUCT).as_mut() {
            change.styleNew = weather_style(change.styleNew);
        }
    } else if msg == WM_DPICHANGED || (msg != 0 && msg == *TASKBAR_CREATED) {
        set_icons(hwnd);
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

#[cfg(test)]
pub(crate) fn assert_window_icons(hwnd: HWND) {
    use windows::Win32::Graphics::Gdi::DeleteObject;
    use windows::Win32::UI::WindowsAndMessaging::{GetIconInfoExW, HICON, ICONINFOEXW, WM_GETICON};
    for kind in [ICON_BIG, ICON_SMALL] {
        unsafe {
            let icon = SendMessageW(hwnd, WM_GETICON, WPARAM(kind as usize), LPARAM(0));
            assert_ne!(icon.0, 0, "missing icon {kind}");
            let mut info = ICONINFOEXW {
                cbSize: std::mem::size_of::<ICONINFOEXW>() as u32,
                ..Default::default()
            };
            assert!(GetIconInfoExW(HICON(icon.0 as _), &mut info).as_bool());
            let _ = DeleteObject(info.hbmMask);
            let _ = DeleteObject(info.hbmColor);
            assert_eq!(info.wResID, WINDOWS_APP_ICON_RESOURCE_ID);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::BSTR;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};

    // A hidden HWND exercises Explorer-facing metadata without touching the live shell.
    #[test]
    fn taskbar_icon_is_set_on_each_new_window() {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let exe = std::env::current_exe().unwrap();
            let id = "local.windeck.icon-test";
            for role in [Role::Weather, Role::Main, Role::Main] {
                let hwnd = CreateWindowExW(
                    WS_EX_APPWINDOW,
                    w!("STATIC"),
                    w!(""),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                attach(hwnd, role, id);
                assert_window_icons(hwnd);
                let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).unwrap();
                if role == Role::Weather {
                    // Simulate Tao replacing extended styles on show.
                    SetWindowLongW(hwnd, GWL_EXSTYLE, WS_EX_APPWINDOW.0 as i32);
                    let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                    assert_eq!(style & WS_EX_APPWINDOW.0, 0);
                    assert_ne!(style & WS_EX_TOOLWINDOW.0, 0);
                    assert!(store.GetValue(&PKEY_AppUserModel_ID).unwrap().is_empty());
                } else {
                    let read = |key| {
                        BSTR::try_from(&store.GetValue(key).unwrap())
                            .unwrap()
                            .to_string()
                    };
                    assert_eq!(read(&PKEY_AppUserModel_ID), id);
                    assert_eq!(
                        read(&PKEY_AppUserModel_RelaunchDisplayNameResource),
                        "WinDeck"
                    );
                    assert_eq!(
                        read(&PKEY_AppUserModel_RelaunchCommand),
                        format!("\"{}\"", exe.display())
                    );
                    assert_eq!(
                        read(&PKEY_AppUserModel_RelaunchIconResource),
                        format!("{},-{WINDOWS_APP_ICON_RESOURCE_ID}", exe.display())
                    );
                }
                SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_BIG as usize), LPARAM(0));
                SendMessageW(hwnd, *TASKBAR_CREATED, WPARAM(0), LPARAM(0));
                assert_window_icons(hwnd);
                DestroyWindow(hwnd).unwrap();
            }
            CoUninitialize();
        }
    }
}
