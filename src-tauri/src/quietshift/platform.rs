use super::{err, image, require, Result};
use crate::core::{system_info, win_util};
use std::{
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::HWND,
        Storage::FileSystem::*,
        System::{
            Console::{GetStdHandle, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
            Pipes::GetNamedPipeServerProcessId,
        },
        UI::WindowsAndMessaging::*,
    },
};

pub fn standard() -> bool {
    system_info::current_process_elevation() == Some(false)
}

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain(Some(0)).collect()
}

pub(super) fn file_version(path: &Path) -> Result<String> {
    let path16 = wide(path);
    unsafe {
        let n = GetFileVersionInfoSizeW(PCWSTR(path16.as_ptr()), None);
        require((1..=1048576).contains(&n))?;
        let mut buf = vec![0u32; n.div_ceil(4) as usize];
        GetFileVersionInfoW(PCWSTR(path16.as_ptr()), 0, n, buf.as_mut_ptr().cast()).map_err(err)?;
        let mut info = std::ptr::null_mut();
        let mut len = 0;
        require(
            VerQueryValueW(buf.as_ptr().cast(), w!("\\"), &mut info, &mut len).as_bool()
                && !info.is_null()
                && len as usize >= std::mem::size_of::<VS_FIXEDFILEINFO>(),
        )?;
        let x = info.cast::<VS_FIXEDFILEINFO>().read_unaligned();
        let version = format!(
            "{}.{}.{}",
            x.dwFileVersionMS >> 16,
            x.dwFileVersionMS & 65535,
            x.dwFileVersionLS >> 16
        );
        require(x.dwSignature == 0xFEEF04BD)?;
        Ok(version)
    }
}

pub fn verify_host(path: &Path, serial: u64) -> Result<()> {
    require(image::serial(&file_version(path)?)? == serial)?;
    require(standard() && (cfg!(feature = "quietshift-local") || super::publisher::verify(path)))
}

pub fn parent() -> Result<(u32, PathBuf)> {
    require(standard())?;
    let mut pid = 0;
    // Both inherited stdio transports must be owned by the stable executable.
    for handle in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE] {
        let mut owner = 0;
        unsafe {
            GetNamedPipeServerProcessId(GetStdHandle(handle).map_err(err)?, &mut owner)
                .map_err(err)?;
        }
        require(owner > 4 && owner != std::process::id() && (pid == 0 || pid == owner))?;
        pid = owner;
    }
    let path = PathBuf::from(win_util::query_process_exe_path(pid).ok_or("missing parent")?);
    let me = std::env::current_exe().map_err(err)?;
    let cache = super::cache_path();
    let slot = super::sets::slot_path(&me);
    require(
        !path.starts_with(&cache)
            && !super::sets::slot_path(&path)
            && (path == me || me.starts_with(&cache) || slot),
    )?;
    if slot {
        require(
            path.parent()
                .is_some_and(|p| p.join("qs-bridge/component-base.qsu").is_file()),
        )?;
    }
    require(if cfg!(feature = "quietshift-local") {
        path.starts_with(super::local_root())
    } else {
        super::publisher::verify(&path) && (path == me || super::publisher::verify(&me))
    })?;
    Ok((pid, path))
}

#[cfg(not(feature = "quietshift-local"))]
pub fn redirected_profile() -> Option<String> {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    let normal = unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None).ok()?;
        let path = std::ffi::OsString::from_wide(raw.as_wide());
        CoTaskMemFree(Some(raw.0.cast()));
        PathBuf::from(path)
    };
    if !local.is_absolute() || local == normal {
        return None;
    }
    let local = local.canonicalize().ok()?;
    if local == normal.canonicalize().ok()? {
        return None;
    }
    Some(image::digest(local.as_os_str().as_encoded_bytes())[..24].into())
}

pub fn foreground() -> u32 {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
    }
    pid
}
// Only compare the Windows input timestamp, never capture keys or pointer data.
pub fn last_input() -> Option<u32> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    unsafe { GetLastInputInfo(&mut info).as_bool().then_some(info.dwTime) }
}
pub fn allow_focus(pid: u32) {
    unsafe {
        let _ = AllowSetForegroundWindow(pid);
    }
}
pub fn show_in_background(w: &tauri::WebviewWindow) -> Result<()> {
    let h = w.hwnd().map_err(err)?;
    unsafe {
        let _ = ShowWindow(HWND(h.0), SW_SHOWNOACTIVATE);
    }
    Ok(())
}
