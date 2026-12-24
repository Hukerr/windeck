//! Restart only the interactive desktop. Folder windows can run in separate
//! explorer.exe processes and are not evidence that the taskbar has recovered.
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::core::{w, Owned, PCWSTR};
use windows::Win32::Foundation::{HWND, WAIT_OBJECT_0};
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::Win32::System::Threading::{
    OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetShellWindow, GetWindowThreadProcessId,
};

use super::{medium_il::Launcher, AppError, AppResult, ExplorerRestart};
use crate::core::types::RegHive;

fn explorer_path() -> AppResult<PathBuf> {
    let mut buf = [0u16; 260];
    let len = unsafe { GetSystemWindowsDirectoryW(Some(&mut buf)) } as usize;
    if len == 0 || len >= buf.len() {
        return Err(AppError::System("无法获取 Windows 目录".into()));
    }
    let exe = PathBuf::from(String::from_utf16_lossy(&buf[..len])).join("explorer.exe");
    if !exe.is_file() {
        return Err(AppError::NotFound(exe.display().to_string()));
    }
    Ok(exe)
}

fn window_pid(window: HWND) -> Option<u32> {
    if window.0.is_null() {
        return None;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    (pid > 4).then_some(pid)
}

pub(super) fn shell_pid() -> Option<u32> {
    window_pid(unsafe { GetShellWindow() })
}

fn tray_pid() -> Option<u32> {
    unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }
        .ok()
        .and_then(window_pid)
}

fn is_desktop_explorer(pid: u32, session: u32, exe: &Path) -> bool {
    super::process_session_id(pid) == Some(session)
        && super::query_process_exe_path(pid)
            .is_some_and(|path| path.eq_ignore_ascii_case(&exe.to_string_lossy()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Desktop {
    Missing,
    Starting,
    Ready,
}

fn desktop_state(session: u32, exe: &Path) -> Desktop {
    match (shell_pid(), tray_pid()) {
        (None, None) => Desktop::Missing,
        (Some(shell), Some(tray)) if shell == tray && is_desktop_explorer(shell, session, exe) => {
            Desktop::Ready
        }
        _ => Desktop::Starting,
    }
}

fn wait_for_desktop(session: u32, exe: &Path, timeout: Duration) -> Desktop {
    let deadline = Instant::now() + timeout;
    loop {
        let state = desktop_state(session, exe);
        if state == Desktop::Ready || Instant::now() >= deadline {
            return state;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

// Never launch a second Explorer while Winlogon is still building the taskbar.
// Even a successful process creation is provisional until both windows exist.
fn restore(
    auto_wait: Duration,
    mut wait: impl FnMut(Duration) -> Desktop,
    launch: impl FnOnce() -> AppResult<()>,
) -> AppResult<ExplorerRestart> {
    let mut state = wait(auto_wait);
    if state == Desktop::Starting {
        // A partially initialized shell can still exit before creating its taskbar.
        state = wait(Duration::from_secs(4));
    }
    match state {
        Desktop::Ready => return Ok(ExplorerRestart::Automatic),
        Desktop::Starting => (),
        Desktop::Missing => {
            let result = launch();
            if wait(Duration::from_secs(10)) == Desktop::Ready {
                return Ok(if result.is_ok() {
                    ExplorerRestart::Launched
                } else {
                    ExplorerRestart::Automatic
                });
            }
            result?;
        }
    }
    Err(AppError::System("等待桌面和任务栏恢复超时".into()))
}

pub(crate) fn restart_explorer(while_stopped: impl FnOnce()) -> AppResult<ExplorerRestart> {
    static LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    let _guard = LOCK.lock();
    let session = super::current_session_id()
        .filter(|id| *id != 0)
        .ok_or_else(|| AppError::System("无法确认当前桌面会话，已取消重启".into()))?;
    let exe = explorer_path()?;
    let old = shell_pid().or_else(tray_pid);
    let auto_restart = super::reg::read_dword(
        RegHive::Hklm,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon",
        "AutoRestartShell",
        false,
    )
    .unwrap_or(1)
        != 0;
    let auto_wait = if old.is_some() && auto_restart {
        Duration::from_secs(6)
    } else {
        Duration::from_millis(500)
    };

    // Keep a handle open across validation and termination, so a reused PID
    // or a replacement desktop cannot be mistaken for the original shell.
    let process = if let Some(pid) = old {
        let handle = unsafe {
            Owned::new(
                OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE,
                    false,
                    pid,
                )
                .map_err(|e| AppError::System(format!("无法打开桌面进程，已取消重启（{e}）")))?,
            )
        };
        if !is_desktop_explorer(pid, session, &exe) || shell_pid().or_else(tray_pid) != Some(pid) {
            return Err(AppError::System("无法核实当前桌面进程，已取消重启".into()));
        }
        Some(handle)
    } else {
        None
    };

    // Do all fallible preparation before stopping Explorer, especially when elevated.
    let launcher = Launcher::prepare(old)?;
    let stopped = if let Some(process) = process {
        unsafe { TerminateProcess(*process, 1) }
            .map_err(|e| AppError::System(format!("无法停止桌面进程（{e}）")))?;
        unsafe { WaitForSingleObject(*process, 3000) == WAIT_OBJECT_0 }
    } else {
        true
    };
    if stopped {
        while_stopped();
    }

    // After TerminateProcess succeeds, always try to restore the desktop, even
    // if the wait timed out or the cache files were locked.
    let result = restore(
        auto_wait,
        |timeout| wait_for_desktop(session, &exe, timeout),
        || launcher.launch(&exe, None),
    )
    .map_err(|err| AppError::System(format!(
        "未能确认桌面恢复（{err}）。若桌面仍未出现，请按 Ctrl+Shift+Esc，在任务管理器中运行 explorer.exe"
    )))?;
    if !stopped {
        return Err(AppError::System(
            "等待资源管理器退出超时，已跳过操作".into(),
        ));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[test]
    #[ignore = "requires an interactive Windows desktop with the standard Explorer shell"]
    fn verify_live_desktop_read_only() {
        let session = super::super::current_session_id().unwrap();
        let exe = explorer_path().unwrap();
        assert_eq!(desktop_state(session, &exe), Desktop::Ready);
        let pid = shell_pid().unwrap();
        assert!(!is_desktop_explorer(pid, session.wrapping_add(1), &exe));
        assert!(!is_desktop_explorer(
            pid,
            session,
            Path::new("not-explorer.exe")
        ));
        let _launcher = Launcher::prepare(Some(pid)).unwrap();
    }

    #[test]
    fn restores_only_when_the_desktop_is_missing() {
        use Desktop::*;
        use ExplorerRestart::*;
        for (states, expected_launches, expected_result) in [
            (vec![Ready], 0, Some(Automatic)),
            (vec![Starting, Ready], 0, Some(Automatic)),
            (vec![Starting, Missing, Ready], 1, Some(Launched)),
            (vec![Missing, Ready], 1, Some(Launched)),
            (vec![Missing, Starting], 1, None),
            (vec![Missing, Missing], 1, None),
            (vec![Starting, Starting], 0, None),
        ] {
            let mut observations = VecDeque::from(states);
            let mut launches = 0;
            let outcome = restore(
                Duration::ZERO,
                |_| observations.pop_front().unwrap(),
                || {
                    launches += 1;
                    Ok(())
                },
            );
            assert_eq!(launches, expected_launches);
            assert_eq!(outcome.ok(), expected_result);
            assert!(observations.is_empty());
        }
    }

    #[test]
    fn failed_launch_allows_late_windows_recovery_but_keeps_real_errors() {
        for last in [Desktop::Ready, Desktop::Missing] {
            let mut states = [Desktop::Missing, last].into_iter();
            let result = restore(
                Duration::ZERO,
                |_| states.next().unwrap(),
                || Err(AppError::System("0x80070005".into())),
            );
            if last == Desktop::Ready {
                assert_eq!(result.unwrap(), ExplorerRestart::Automatic);
            } else {
                assert!(result.unwrap_err().to_string().contains("0x80070005"));
            }
        }
    }
}
