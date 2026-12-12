use std::path::{Component, Path, PathBuf};

use crate::core::types::ElevationMode;
use crate::core::win_util;
use crate::elevation::protocol::is_valid_sid_string;

pub const WORKER_FLAG: &str = "--elevated-worker";

#[derive(Debug)]
pub struct WorkerArgs {
    pub pipe_name: String,
    pub parent_pid: u32,
    pub token_file: PathBuf,
    pub ttl_secs: u64,
    pub mode: ElevationMode,
    pub client_sid: Option<String>,
}

/// Checks CLI args before Tauri boots. Returns `Some(exit_code)` if invoked as worker.
pub fn maybe_run_from_args() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    if !args.iter().any(|a| a == WORKER_FLAG) {
        return None;
    }
    match parse_args(&args).and_then(run_worker) {
        Ok(()) => Some(0),
        Err(msg) => {
            eprintln!("[windeck-worker] error: {msg}");
            Some(1)
        }
    }
}

fn parse_args(args: &[String]) -> Result<WorkerArgs, String> {
    let mut pipe_name = None;
    let mut parent_pid = None;
    let mut token_file = None;
    let mut ttl_secs = 300u64;
    let mut mode = ElevationMode::Window;
    let mut client_sid = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            WORKER_FLAG => i += 1,
            "--pipe" => {
                pipe_name = args.get(i + 1).cloned();
                i += 2;
            }
            "--parent-pid" => {
                parent_pid = args.get(i + 1).and_then(|s| s.parse::<u32>().ok());
                i += 2;
            }
            "--token-file" => {
                token_file = args.get(i + 1).map(PathBuf::from);
                i += 2;
            }
            "--ttl-secs" => {
                ttl_secs = args
                    .get(i + 1)
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(300)
                    .clamp(30, 1800);
                i += 2;
            }
            "--mode" => {
                mode = args
                    .get(i + 1)
                    .map(|s| ElevationMode::from_str_lossy(s))
                    .unwrap_or(ElevationMode::Window);
                i += 2;
            }
            "--client-sid" => {
                client_sid = args.get(i + 1).cloned();
                i += 2;
            }
            _ => i += 1,
        }
    }

    let pipe_name = pipe_name.ok_or("missing --pipe")?;
    if !pipe_name.starts_with(r"\\.\pipe\windeck-elev-") {
        return Err("invalid pipe prefix".into());
    }
    let parent_pid = parent_pid.ok_or("missing --parent-pid")?;
    let token_file = token_file.ok_or("missing --token-file")?;

    Ok(WorkerArgs {
        pipe_name,
        parent_pid,
        token_file,
        ttl_secs,
        mode,
        client_sid,
    })
}

fn expected_run_dirs(client_sid: Option<&str>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(windows)]
    if let Some(sid) = client_sid.filter(|s| is_valid_sid_string(s)) {
        let profile_key = format!(
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\{sid}"
        );
        if let Some((raw_profile, _)) =
            win_util::reg::read_string(crate::core::types::RegHive::Hklm, &profile_key, "ProfileImagePath", false)
        {
            let expanded = win_util::expand_env_vars(&raw_profile);
            if !expanded.trim().is_empty() {
                dirs.push(
                    PathBuf::from(expanded)
                        .join("AppData")
                        .join("Local")
                        .join("WinDeck")
                        .join("run"),
                );
            }
        }
    }
    #[cfg(not(windows))]
    let _ = client_sid;

    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let p = PathBuf::from(local).join("WinDeck").join("run");
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        let p = cwd.join(".windeck-data").join("run");
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    }
    dirs
}

/// Strictly validates `--token-file` before reading, overwriting, and deleting it so an elevated
/// worker can never be abused via symlinks, NTFS junctions, hardlinks, or arbitrary paths.
pub(crate) fn read_and_burn_token_in_dirs(
    path: &Path,
    pipe_name: &str,
    expected_dirs: &[PathBuf],
) -> Result<String, String> {
    use std::io::{Read, Seek, SeekFrom, Write};

    let pipe_id = pipe_name
        .strip_prefix(r"\\.\pipe\windeck-elev-")
        .ok_or_else(|| "invalid pipe prefix".to_string())?;
    if pipe_id.is_empty()
        || pipe_id.len() > 64
        || !pipe_id.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("invalid pipe session id".into());
    }

    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("token file path must not contain parent directory traversal".into());
    }

    let ext_ok = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("tok"));
    if !ext_ok {
        return Err("token file must have .tok extension".into());
    }

    let expected_file_name = format!("{pipe_id}.tok");
    let file_name_ok = path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case(&expected_file_name));
    if !file_name_ok {
        return Err("token file name does not match pipe session id".into());
    }

    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| "token file missing parent directory".to_string())?;
    if win_util::is_reparse_point_or_symlink(parent) {
        return Err("token parent directory is a symlink or reparse point".into());
    }
    let canon_parent = std::fs::canonicalize(parent)
        .map_err(|e| format!("failed to canonicalize token parent dir: {e}"))?;
    let parent_allowed = expected_dirs.iter().any(|dir| {
        !win_util::is_reparse_point_or_symlink(dir)
            && std::fs::canonicalize(dir).is_ok_and(|c| c == canon_parent)
    });
    if !parent_allowed {
        return Err("token file is not a direct child of an allowed WinDeck run directory".into());
    }

    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| format!("failed to inspect token file metadata: {e}"))?;
    if meta.file_type().is_symlink() || win_util::is_reparse_point_or_symlink(path) {
        return Err("refusing to open symlink or reparse point token file".into());
    }
    if !meta.is_file() {
        return Err("token path is not a regular file".into());
    }
    if meta.len() > 256 {
        return Err("token file exceeds 256-byte limit".into());
    }

    #[cfg(windows)]
    let raw_bytes = {
        use std::ffi::c_void;
        use std::mem::{size_of, zeroed};
        use std::os::windows::fs::OpenOptionsExt;
        use std::os::windows::io::AsRawHandle;

        use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE};
        use windows::Win32::Storage::FileSystem::{
            FileDispositionInfo, GetFileInformationByHandle, SetFileInformationByHandle,
            BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
            FILE_DISPOSITION_INFO, FILE_FLAG_OPEN_REPARSE_POINT,
        };

        const DELETE_ACCESS: u32 = 0x0001_0000;

        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .access_mode(GENERIC_READ.0 | GENERIC_WRITE.0 | DELETE_ACCESS)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(path)
            .map_err(|e| format!("failed to securely open token file: {e}"))?;

        let raw_handle = HANDLE(file.as_raw_handle());
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { zeroed() };
        unsafe { GetFileInformationByHandle(raw_handle, &mut info) }
            .map_err(|e| format!("GetFileInformationByHandle failed on token file: {e}"))?;

        if (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 {
            return Err("opened token file handle is a reparse point".into());
        }
        if (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0 {
            return Err("opened token file handle is a directory".into());
        }
        if info.nNumberOfLinks != 1 {
            return Err("refusing to burn token file with multiple hard links".into());
        }
        let file_size = ((info.nFileSizeHigh as u64) << 32) | (info.nFileSizeLow as u64);
        if file_size > 256 {
            return Err("opened token file exceeds 256-byte limit".into());
        }

        let mut buf = Vec::with_capacity((file_size as usize).min(256));
        (&file)
            .take(257)
            .read_to_end(&mut buf)
            .map_err(|e| format!("failed to read token file: {e}"))?;
        if buf.len() > 256 {
            return Err("token content exceeds 256-byte limit".into());
        }

        // Overwrite and mark delete-on-close strictly on the verified handle (zero path TOCTOU).
        let zeros = vec![b'0'; buf.len().max(64)];
        let _ = file.seek(SeekFrom::Start(0));
        let _ = file.write_all(&zeros);
        let _ = file.sync_data();
        let disp = FILE_DISPOSITION_INFO {
            DeleteFile: true.into(),
        };
        let marked_delete = unsafe {
            SetFileInformationByHandle(
                raw_handle,
                FileDispositionInfo,
                (&disp as *const FILE_DISPOSITION_INFO).cast::<c_void>(),
                size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        }
        .is_ok();
        drop(file);
        if !marked_delete && !win_util::is_reparse_point_or_symlink(path) {
            let _ = std::fs::remove_file(path);
        }
        buf
    };

    #[cfg(not(windows))]
    let raw_bytes = {
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| format!("failed to open token file: {e}"))?;
        let mut buf = Vec::with_capacity(128);
        (&file)
            .take(257)
            .read_to_end(&mut buf)
            .map_err(|e| format!("failed to read token file: {e}"))?;
        if buf.len() > 256 {
            return Err("token content exceeds 256-byte limit".into());
        }
        let zeros = vec![b'0'; buf.len().max(64)];
        let _ = file.seek(SeekFrom::Start(0));
        let _ = file.write_all(&zeros);
        let _ = file.sync_data();
        drop(file);
        let _ = std::fs::remove_file(path);
        buf
    };

    let raw = String::from_utf8(raw_bytes).map_err(|_| "token file is not valid UTF-8".to_string())?;
    let token = raw.trim().to_string();
    if token.len() < 32 {
        return Err("invalid token length".into());
    }
    Ok(token)
}

fn read_and_burn_token(args: &WorkerArgs) -> Result<String, String> {
    let dirs = expected_run_dirs(args.client_sid.as_deref());
    read_and_burn_token_in_dirs(&args.token_file, &args.pipe_name, &dirs)
}

#[cfg(windows)]
fn run_worker(args: WorkerArgs) -> Result<(), String> {
    use std::mem::{size_of, zeroed};
    use std::time::{Duration, Instant};

    use serde_json::json;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, LocalFree, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE,
        HLOCAL, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    };
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows::Win32::Storage::FileSystem::{
        FlushFileBuffers, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
    };
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
        PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows::Win32::System::Threading::{
        CreateEventW, OpenProcess, ResetEvent, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };

    use crate::core::system_info;
    use crate::elevation::dispatch_elevated_command;
    use crate::elevation::protocol::{
        encode_frame, token_matches, validate_frame_len, WorkerPayload, WorkerRequest,
        WorkerResponse,
    };

    let token = read_and_burn_token(&args)?;

    if !system_info::is_current_process_elevated() {
        return Err("worker must execute with an elevated administrator token".into());
    }

    let to_wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };

    // Monitor parent process so we never leave an orphaned elevated worker behind.
    let parent_handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, args.parent_pid) }
        .map_err(|e| format!("failed to open parent process {}: {e}", args.parent_pid))?;

    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() && !self.0 .0.is_null() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }
    let _parent_guard = HandleGuard(parent_handle);

    // Restrict pipe DACL to SYSTEM, Builtin Administrators, and explicitly validated caller SID.
    let sddl = match args.client_sid.as_deref() {
        Some(sid) if is_valid_sid_string(sid) => {
            format!("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;{sid})")
        }
        _ => "D:(A;;GA;;;SY)(A;;GA;;;BA)".to_string(),
    };
    let sddl_w = to_wide(&sddl);
    let mut sd = PSECURITY_DESCRIPTOR::default();
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl_w.as_ptr()),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )
    }
    .map_err(|e| format!("failed to construct pipe security descriptor: {e}"))?;

    struct SdGuard(PSECURITY_DESCRIPTOR);
    impl Drop for SdGuard {
        fn drop(&mut self) {
            if !self.0 .0.is_null() {
                unsafe {
                    let _ = LocalFree(HLOCAL(self.0 .0));
                }
            }
        }
    }
    let _sd_guard = SdGuard(sd);

    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0,
        bInheritHandle: false.into(),
    };

    let pipe_w = to_wide(&args.pipe_name);
    let pipe = unsafe {
        CreateNamedPipeW(
            PCWSTR(pipe_w.as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            64 * 1024,
            64 * 1024,
            5_000,
            Some(&sa),
        )
    };
    if pipe == INVALID_HANDLE_VALUE {
        return Err(format!("CreateNamedPipeW failed: {:?}", unsafe {
            GetLastError()
        }));
    }
    let _pipe_guard = HandleGuard(pipe);

    let event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
        .map_err(|e| format!("CreateEventW failed: {e}"))?;
    let _event_guard = HandleGuard(event);

    let ttl = Duration::from_secs(args.ttl_secs);
    let mut last_activity = Instant::now();
    let mut actions_executed = 0u64;
    let self_pid = std::process::id();

    let parent_alive = || -> bool {
        unsafe { WaitForSingleObject(parent_handle, 0) != WAIT_OBJECT_0 }
    };

    let read_exact_timeout = |buf: &mut [u8], timeout_ms: u32| -> Result<(), String> {
        let mut offset = 0;
        let deadline = Instant::now() + Duration::from_millis(timeout_ms as u64);
        while offset < buf.len() {
            let rem = deadline
                .checked_duration_since(Instant::now())
                .ok_or("pipe read timeout")?;
            unsafe {
                let _ = ResetEvent(event);
            }
            let mut ov: OVERLAPPED = unsafe { zeroed() };
            ov.hEvent = event;
            let res = unsafe { ReadFile(pipe, Some(&mut buf[offset..]), None, Some(&mut ov)) };
            if let Err(err) = res {
                if err.code() != ERROR_IO_PENDING.to_hresult() {
                    return Err(format!("ReadFile error: {err}"));
                }
                let wait = unsafe { WaitForSingleObject(event, rem.as_millis().max(1) as u32) };
                if wait != WAIT_OBJECT_0 {
                    unsafe {
                        let _ = CancelIoEx(pipe, Some(&ov));
                        let mut _cancelled = 0u32;
                        let _ = GetOverlappedResult(pipe, &ov, &mut _cancelled, true);
                    }
                    return Err("pipe read timeout".into());
                }
            }
            let mut n = 0u32;
            unsafe { GetOverlappedResult(pipe, &ov, &mut n, true) }
                .map_err(|e| format!("GetOverlappedResult(read): {e}"))?;
            if n == 0 {
                return Err("client closed pipe".into());
            }
            offset += n as usize;
        }
        Ok(())
    };

    let write_all_timeout = |buf: &[u8], timeout_ms: u32| -> Result<(), String> {
        let mut offset = 0;
        let deadline = Instant::now() + Duration::from_millis(timeout_ms as u64);
        while offset < buf.len() {
            let rem = deadline
                .checked_duration_since(Instant::now())
                .ok_or("pipe write timeout")?;
            unsafe {
                let _ = ResetEvent(event);
            }
            let mut ov: OVERLAPPED = unsafe { zeroed() };
            ov.hEvent = event;
            let res = unsafe { WriteFile(pipe, Some(&buf[offset..]), None, Some(&mut ov)) };
            if let Err(err) = res {
                if err.code() != ERROR_IO_PENDING.to_hresult() {
                    return Err(format!("WriteFile error: {err}"));
                }
                let wait = unsafe { WaitForSingleObject(event, rem.as_millis().max(1) as u32) };
                if wait != WAIT_OBJECT_0 {
                    unsafe {
                        let _ = CancelIoEx(pipe, Some(&ov));
                        let mut _cancelled = 0u32;
                        let _ = GetOverlappedResult(pipe, &ov, &mut _cancelled, true);
                    }
                    return Err("pipe write timeout".into());
                }
            }
            let mut n = 0u32;
            unsafe { GetOverlappedResult(pipe, &ov, &mut n, true) }
                .map_err(|e| format!("GetOverlappedResult(write): {e}"))?;
            if n == 0 {
                return Err("zero-byte pipe write".into());
            }
            offset += n as usize;
        }
        unsafe {
            let _ = FlushFileBuffers(pipe);
        }
        Ok(())
    };

    loop {
        if !parent_alive() || last_activity.elapsed() >= ttl {
            break;
        }

        unsafe {
            let _ = ResetEvent(event);
        }
        let mut ov: OVERLAPPED = unsafe { zeroed() };
        ov.hEvent = event;

        let mut connected = false;
        match unsafe { ConnectNamedPipe(pipe, Some(&mut ov)) } {
            Ok(()) => connected = true,
            Err(err) => {
                if err.code() == ERROR_PIPE_CONNECTED.to_hresult() {
                    connected = true;
                } else if err.code() == ERROR_IO_PENDING.to_hresult() {
                    loop {
                        let wait = unsafe { WaitForSingleObject(event, 400) };
                        if wait == WAIT_OBJECT_0 {
                            let mut transferred = 0u32;
                            if unsafe { GetOverlappedResult(pipe, &ov, &mut transferred, false) }
                                .is_ok()
                            {
                                connected = true;
                            }
                            break;
                        }
                        if !parent_alive() || last_activity.elapsed() >= ttl {
                            unsafe {
                                let _ = CancelIoEx(pipe, Some(&ov));
                                let mut _cancelled = 0u32;
                                let _ = GetOverlappedResult(pipe, &ov, &mut _cancelled, true);
                            }
                            return Ok(());
                        }
                    }
                } else {
                    return Err(format!("ConnectNamedPipe failed: {err}"));
                }
            }
        }

        if !connected {
            continue;
        }

        let mut should_exit = false;

        // Verify connected peer PID matches spawning parent PID.
        let mut client_pid = 0u32;
        let pid_ok = unsafe { GetNamedPipeClientProcessId(pipe, &mut client_pid) }.is_ok()
            && client_pid == args.parent_pid;

        if pid_ok {
            let mut len_buf = [0u8; 4];
            if read_exact_timeout(&mut len_buf, 5_000).is_ok() {
                let raw_len = u32::from_le_bytes(len_buf);
                if let Ok(n) = validate_frame_len(raw_len) {
                    let mut body = vec![0u8; n];
                    if read_exact_timeout(&mut body, 10_000).is_ok() {
                        let resp = match serde_json::from_slice::<WorkerRequest>(&body) {
                            Ok(req) if token_matches(&req.token, &token) => match req.payload {
                                WorkerPayload::Status => WorkerResponse {
                                    ok: true,
                                    data: Some(json!({
                                        "mode": args.mode.as_str(),
                                        "ttlSecs": args.ttl_secs,
                                        "remainingSecs": ttl
                                            .saturating_sub(last_activity.elapsed())
                                            .as_secs(),
                                    })),
                                    error: None,
                                    pid: self_pid,
                                    is_elevated: true,
                                    actions_executed,
                                },
                                WorkerPayload::Shutdown => {
                                    should_exit = true;
                                    WorkerResponse {
                                        ok: true,
                                        data: Some(json!({ "shutdown": true })),
                                        error: None,
                                        pid: self_pid,
                                        is_elevated: true,
                                        actions_executed,
                                    }
                                }
                                WorkerPayload::Execute { command } => {
                                    actions_executed += 1;
                                    if args.mode == ElevationMode::Single {
                                        should_exit = true;
                                    }
                                    let dispatch_res = dispatch_elevated_command(command);
                                    // Refresh activity timestamp AFTER long-running commands complete
                                    // so DISM/SFC/WinGet ops do not expire the idle TTL immediately.
                                    last_activity = Instant::now();
                                    match dispatch_res {
                                        Ok(data) => WorkerResponse {
                                            ok: true,
                                            data: Some(data),
                                            error: None,
                                            pid: self_pid,
                                            is_elevated: true,
                                            actions_executed,
                                        },
                                        Err(err) => WorkerResponse {
                                            ok: false,
                                            data: None,
                                            error: Some(err.to_string()),
                                            pid: self_pid,
                                            is_elevated: true,
                                            actions_executed,
                                        },
                                    }
                                }
                            },
                            Ok(_) => WorkerResponse {
                                ok: false,
                                data: None,
                                error: Some("unauthorized session token".into()),
                                pid: self_pid,
                                is_elevated: true,
                                actions_executed,
                            },
                            Err(err) => WorkerResponse {
                                ok: false,
                                data: None,
                                error: Some(format!("malformed request: {err}")),
                                pid: self_pid,
                                is_elevated: true,
                                actions_executed,
                            },
                        };

                        if let Ok(encoded) = encode_frame(&resp) {
                            let _ = write_all_timeout(&encoded, 5_000);
                        }
                    }
                }
            }
        }

        unsafe {
            let _ = DisconnectNamedPipe(pipe);
        }

        if should_exit {
            break;
        }
    }

    Ok(())
}

#[cfg(not(windows))]
fn run_worker(_args: WorkerArgs) -> Result<(), String> {
    Err("elevated worker is only supported on Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_file_guard_accepts_valid_and_rejects_abuse() {
        let base = std::env::temp_dir().join(format!(
            "windeck_tok_test_{}_{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let run_dir = base.join("run");
        let other_dir = base.join("other");
        std::fs::create_dir_all(&run_dir).unwrap();
        std::fs::create_dir_all(&other_dir).unwrap();

        let id = "0123456789abcdef01234567";
        let pipe = format!(r"\\.\pipe\windeck-elev-{id}");
        let valid_tok = "a".repeat(64);
        let allowed = vec![run_dir.clone()];

        // 1. Valid token file inside allowed dir is read and burned (deleted).
        let tok_path = run_dir.join(format!("{id}.tok"));
        std::fs::write(&tok_path, &valid_tok).unwrap();
        let read = read_and_burn_token_in_dirs(&tok_path, &pipe, &allowed).unwrap();
        assert_eq!(read, valid_tok);
        assert!(!tok_path.exists(), "token file must be deleted after burn");

        // 2. Wrong parent directory is rejected WITHOUT modifying/deleting the file.
        let outside = other_dir.join(format!("{id}.tok"));
        std::fs::write(&outside, &valid_tok).unwrap();
        assert!(read_and_burn_token_in_dirs(&outside, &pipe, &allowed).is_err());
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), valid_tok);

        // 3. Wrong extension is rejected untouched.
        let wrong_ext = run_dir.join(format!("{id}.txt"));
        std::fs::write(&wrong_ext, &valid_tok).unwrap();
        assert!(read_and_burn_token_in_dirs(&wrong_ext, &pipe, &allowed).is_err());
        assert_eq!(std::fs::read_to_string(&wrong_ext).unwrap(), valid_tok);

        // 4. Mismatched filename is rejected untouched.
        let wrong_name = run_dir.join("ffffffffffffffffffffffff.tok");
        std::fs::write(&wrong_name, &valid_tok).unwrap();
        assert!(read_and_burn_token_in_dirs(&wrong_name, &pipe, &allowed).is_err());
        assert_eq!(std::fs::read_to_string(&wrong_name).unwrap(), valid_tok);

        // 5. Oversized file (> 256 bytes) is rejected untouched.
        let big = run_dir.join(format!("{id}.tok"));
        let big_body = "x".repeat(300);
        std::fs::write(&big, &big_body).unwrap();
        assert!(read_and_burn_token_in_dirs(&big, &pipe, &allowed).is_err());
        assert_eq!(std::fs::read_to_string(&big).unwrap(), big_body);

        // 6. Parent traversal path is rejected.
        let trav = run_dir.join("..").join("run").join(format!("{id}.tok"));
        assert!(read_and_burn_token_in_dirs(&trav, &pipe, &allowed).is_err());

        let _ = std::fs::remove_dir_all(&base);
    }
}
