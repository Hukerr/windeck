use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde_json::Value;

use crate::core::actions::ElevatedExecutor;
use crate::core::error::{AppError, AppResult};
use crate::core::store::Store;
use crate::core::system_info;
use crate::core::types::{ElevatedCommand, ElevationMode, ElevationStatus};
use crate::elevation::dispatch_elevated_command;
use crate::elevation::protocol::{
    encode_frame, generate_random_hex, validate_frame_len, WorkerPayload, WorkerRequest,
    WorkerResponse,
};
use crate::elevation::worker::WORKER_FLAG;

struct ActiveSession {
    pipe_name: String,
    token: String,
    worker_pid: u32,
    mode: ElevationMode,
    ttl_secs: u64,
    last_used: Instant,
    actions_executed: u64,
    in_flight: bool,
}

impl ActiveSession {
    fn remaining_secs(&self) -> u64 {
        let rem = Duration::from_secs(self.ttl_secs)
            .saturating_sub(self.last_used.elapsed())
            .as_secs();
        if self.in_flight {
            rem.max(1)
        } else {
            rem
        }
    }

    fn is_expired(&self) -> bool {
        !self.in_flight && self.last_used.elapsed() >= Duration::from_secs(self.ttl_secs)
    }
}

enum SendError {
    /// Failed before establishing the pipe connection; command was definitely never delivered.
    ConnectFailed(AppError),
    /// Pipe connected and request write/read failed; command may have already started/completed.
    IoAfterWrite(AppError),
}

impl SendError {
    fn into_app_error(self) -> AppError {
        match self {
            Self::ConnectFailed(e) | Self::IoAfterWrite(e) => e,
        }
    }
}

pub struct ElevationManager {
    store: Arc<Store>,
    run_dir: PathBuf,
    /// Serializes blocking pipe IPC and worker spawn/shutdown without blocking lock-free status queries.
    ipc_lock: Mutex<()>,
    /// Short-lived metadata lock ONLY — never held across blocking pipe I/O or UAC prompts.
    session: Mutex<Option<ActiveSession>>,
}

impl ElevationManager {
    pub fn new(store: Arc<Store>, run_dir: PathBuf) -> Self {
        Self {
            store,
            run_dir,
            ipc_lock: Mutex::new(()),
            session: Mutex::new(None),
        }
    }

    /// Lock-free (wrt blocking IPC) fast check of whether elevated execution is currently active.
    pub fn is_active(&self) -> bool {
        if system_info::is_current_process_elevated() {
            return true;
        }
        let mut guard = self.session.lock();
        if let Some(sess) = guard.as_ref() {
            if sess.is_expired() {
                *guard = None;
                false
            } else {
                true
            }
        } else {
            false
        }
    }

    pub fn status(&self) -> ElevationStatus {
        let settings = self.store.get_settings().unwrap_or_default();
        let self_elev = system_info::is_current_process_elevated();
        if self_elev {
            return ElevationStatus {
                active: true,
                is_self_elevated: true,
                mode: settings.elevation_mode,
                ttl_secs: settings.elevation_ttl_secs,
                remaining_secs: settings.elevation_ttl_secs,
                worker_pid: Some(std::process::id()),
                actions_executed: 0,
            };
        }

        let mut guard = self.session.lock();
        if let Some(sess) = guard.as_ref() {
            if sess.is_expired() {
                *guard = None;
            } else {
                return ElevationStatus {
                    active: true,
                    is_self_elevated: false,
                    mode: sess.mode,
                    ttl_secs: sess.ttl_secs,
                    remaining_secs: sess.remaining_secs(),
                    worker_pid: Some(sess.worker_pid),
                    actions_executed: sess.actions_executed,
                };
            }
        }

        ElevationStatus {
            active: false,
            is_self_elevated: false,
            mode: settings.elevation_mode,
            ttl_secs: settings.elevation_ttl_secs,
            remaining_secs: 0,
            worker_pid: None,
            actions_executed: 0,
        }
    }

    /// Proactively opens a short-lived elevated worker session (triggers UAC once).
    pub fn unlock(&self) -> AppResult<ElevationStatus> {
        if system_info::is_current_process_elevated() {
            return Ok(self.status());
        }
        let settings = self.store.get_settings().unwrap_or_default();
        let _ipc = self.ipc_lock.lock();

        let existing = {
            let mut guard = self.session.lock();
            match guard.as_ref() {
                Some(sess) if !sess.is_expired() => Some((sess.pipe_name.clone(), sess.token.clone())),
                _ => {
                    *guard = None;
                    None
                }
            }
        };

        if let Some((pipe_name, token)) = existing {
            if send_request(&pipe_name, &token, WorkerPayload::Status).is_ok() {
                return Ok(self.status());
            }
            *self.session.lock() = None;
        }

        let sess = spawn_worker(
            &self.run_dir,
            settings.elevation_mode,
            settings.elevation_ttl_secs,
        )?;
        *self.session.lock() = Some(sess);
        Ok(self.status())
    }

    /// Immediately shuts down any active elevated worker and discards its session token.
    pub fn lock(&self) -> ElevationStatus {
        let _ipc = self.ipc_lock.lock();
        let prev = self.session.lock().take();
        if let Some(sess) = prev {
            let _ = send_request(&sess.pipe_name, &sess.token, WorkerPayload::Shutdown);
        }
        self.status()
    }
}

impl ElevatedExecutor for ElevationManager {
    fn execute(&self, cmd: ElevatedCommand) -> AppResult<Value> {
        if system_info::is_current_process_elevated() {
            return dispatch_elevated_command(cmd);
        }

        let settings = self.store.get_settings().unwrap_or_default();
        let _ipc = self.ipc_lock.lock();

        // Inspect existing session under short metadata lock, then release before any pipe I/O or UAC.
        let (existing_active, stale_to_shutdown) = {
            let mut guard = self.session.lock();
            match guard.as_mut() {
                Some(sess) if !sess.is_expired() && sess.mode == settings.elevation_mode => {
                    sess.in_flight = true;
                    (Some((sess.pipe_name.clone(), sess.token.clone())), None)
                }
                Some(_) => {
                    let stale = guard.take();
                    (None, stale)
                }
                None => (None, None),
            }
        };

        if let Some(stale) = stale_to_shutdown {
            let _ = send_request(&stale.pipe_name, &stale.token, WorkerPayload::Shutdown);
        }

        let (mut pipe_name, mut token, need_spawn) = if let Some((p, t)) = existing_active {
            (p, t, false)
        } else {
            let mut sess = spawn_worker(
                &self.run_dir,
                settings.elevation_mode,
                settings.elevation_ttl_secs,
            )?;
            sess.in_flight = true;
            let p = sess.pipe_name.clone();
            let t = sess.token.clone();
            *self.session.lock() = Some(sess);
            (p, t, true)
        };

        // Ensure `in_flight` is always cleared even on panic or early error return.
        struct InFlightGuard<'a>(&'a Mutex<Option<ActiveSession>>);
        impl Drop for InFlightGuard<'_> {
            fn drop(&mut self) {
                if let Some(sess) = self.0.lock().as_mut() {
                    sess.in_flight = false;
                }
            }
        }
        let _in_flight_guard = InFlightGuard(&self.session);

        let resp = match send_request(
            &pipe_name,
            &token,
            WorkerPayload::Execute {
                command: cmd.clone(),
            },
        ) {
            Ok(r) => r,
            Err(SendError::ConnectFailed(_)) if !need_spawn => {
                // Worker exited before accepting the connection — safe to respawn and execute once.
                *self.session.lock() = None;
                let mut fresh = spawn_worker(
                    &self.run_dir,
                    settings.elevation_mode,
                    settings.elevation_ttl_secs,
                )?;
                fresh.in_flight = true;
                pipe_name = fresh.pipe_name.clone();
                token = fresh.token.clone();
                *self.session.lock() = Some(fresh);

                match send_request(
                    &pipe_name,
                    &token,
                    WorkerPayload::Execute { command: cmd },
                ) {
                    Ok(r) => r,
                    Err(e) => {
                        *self.session.lock() = None;
                        return Err(e.into_app_error());
                    }
                }
            }
            Err(e) => {
                // Never blindly retry after ConnectFailed on a fresh worker or after IoAfterWrite,
                // because non-idempotent commands may have already executed.
                *self.session.lock() = None;
                return Err(e.into_app_error());
            }
        };

        {
            let mut guard = self.session.lock();
            if let Some(sess) = guard.as_mut() {
                sess.in_flight = false;
                sess.last_used = Instant::now();
                sess.actions_executed = resp.actions_executed;
                if sess.mode == ElevationMode::Single {
                    *guard = None;
                }
            }
        }

        if resp.ok {
            Ok(resp.data.unwrap_or(Value::Null))
        } else {
            Err(AppError::System(
                resp.error
                    .unwrap_or_else(|| "提权操作返回未知错误".to_string()),
            ))
        }
    }
}

impl Drop for ElevationManager {
    fn drop(&mut self) {
        let _ = self.lock();
    }
}

#[cfg(windows)]
fn spawn_worker(
    run_dir: &PathBuf,
    mode: ElevationMode,
    ttl_secs: u64,
) -> AppResult<ActiveSession> {
    use std::mem::{size_of, zeroed};

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{TerminateProcess, WaitForSingleObject};
    use windows::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

    fs::create_dir_all(run_dir)
        .map_err(|e| AppError::ElevationIpc(format!("无法创建临时运行目录: {e}")))?;

    let id = generate_random_hex(12)?;
    let token = generate_random_hex(32)?;
    let pipe_name = format!(r"\\.\pipe\windeck-elev-{id}");
    let token_file = run_dir.join(format!("{id}.tok"));

    fs::write(&token_file, &token)
        .map_err(|e| AppError::ElevationIpc(format!("无法写入一次性令牌文件: {e}")))?;

    let cleanup_token = || {
        let _ = fs::write(&token_file, "0".repeat(64));
        let _ = fs::remove_file(&token_file);
    };

    let (exe_path, _verified_worker) = crate::quietshift::worker().map_err(|e| {
        cleanup_token();
        AppError::System(format!("无法获取当前可执行文件路径: {e}"))
    })?;

    let mut params = format!(
        "{WORKER_FLAG} --pipe \"{pipe_name}\" --parent-pid {} --token-file \"{}\" --ttl-secs {ttl_secs} --mode {}",
        std::process::id(),
        token_file.display(),
        mode.as_str()
    );
    if let Some(sid) = crate::core::win_util::current_user_sid_string() {
        params.push_str(&format!(" --client-sid {sid}"));
    }

    let to_wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let verb_w = to_wide("runas");
    let file_w = to_wide(&exe_path.to_string_lossy());
    let params_w = to_wide(&params);
    let cwd = to_wide(&exe_path.parent().unwrap_or(&exe_path).to_string_lossy());

    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: PCWSTR(verb_w.as_ptr()),
        lpFile: PCWSTR(file_w.as_ptr()),
        lpDirectory: PCWSTR(cwd.as_ptr()),
        lpParameters: PCWSTR(params_w.as_ptr()),
        nShow: SW_HIDE.0,
        ..unsafe { zeroed() }
    };

    if let Err(err) = unsafe { ShellExecuteExW(&mut info) } {
        cleanup_token();
        return Err(AppError::ElevationCancelled(err.message()));
    }

    let hproc = info.hProcess;
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut last_err = None;

    while Instant::now() < deadline {
        match send_request(&pipe_name, &token, WorkerPayload::Status) {
            Ok(resp) if resp.ok && resp.is_elevated => {
                cleanup_token();
                if !hproc.is_invalid() && !hproc.0.is_null() {
                    unsafe {
                        let _ = CloseHandle(hproc);
                    }
                }
                return Ok(ActiveSession {
                    pipe_name,
                    token,
                    worker_pid: resp.pid,
                    mode,
                    ttl_secs,
                    last_used: Instant::now(),
                    actions_executed: resp.actions_executed,
                    in_flight: false,
                });
            }
            Ok(resp) => {
                last_err = Some(resp.error.unwrap_or_else(|| "提权握手校验失败".into()));
                break;
            }
            Err(e) => {
                last_err = Some(e.into_app_error().to_string());
                if !hproc.is_invalid() && !hproc.0.is_null() {
                    let exited = unsafe { WaitForSingleObject(hproc, 0) == WAIT_OBJECT_0 };
                    if exited {
                        last_err = Some("提权 Worker 启动后提前退出".into());
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(80));
            }
        }
    }

    // Handshake timed out or failed: attempt graceful shutdown + force terminate so no orphan
    // elevated worker lingers until TTL expiry.
    let _ = send_request(&pipe_name, &token, WorkerPayload::Shutdown);
    cleanup_token();
    if !hproc.is_invalid() && !hproc.0.is_null() {
        unsafe {
            if WaitForSingleObject(hproc, 0) != WAIT_OBJECT_0 {
                let _ = TerminateProcess(hproc, 1);
            }
            let _ = CloseHandle(hproc);
        }
    }
    Err(AppError::ElevationIpc(
        last_err.unwrap_or_else(|| "等待提权 Worker 就绪超时".into()),
    ))
}

#[cfg(windows)]
fn send_request(
    pipe_name: &str,
    token: &str,
    payload: WorkerPayload,
) -> Result<WorkerResponse, SendError> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FlushFileBuffers, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_NONE,
        OPEN_EXISTING,
    };
    use windows::Win32::System::Pipes::WaitNamedPipeW;

    let pipe_w: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
    let _ = unsafe { WaitNamedPipeW(PCWSTR(pipe_w.as_ptr()), 1_000) };

    let handle = unsafe {
        CreateFileW(
            PCWSTR(pipe_w.as_ptr()),
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            HANDLE::default(),
        )
    }
    .map_err(|e| {
        SendError::ConnectFailed(AppError::ElevationIpc(format!("无法连接提权命名管道: {e}")))
    })?;

    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    let _guard = HandleGuard(handle);

    let req = WorkerRequest {
        token: token.to_string(),
        payload,
    };
    let frame = encode_frame(&req).map_err(SendError::ConnectFailed)?;

    let mut written_total = 0;
    while written_total < frame.len() {
        let mut n = 0u32;
        unsafe { WriteFile(handle, Some(&frame[written_total..]), Some(&mut n), None) }.map_err(
            |e| {
                let err = AppError::ElevationIpc(format!("写入提权请求失败: {e}"));
                if written_total == 0 {
                    SendError::ConnectFailed(err)
                } else {
                    SendError::IoAfterWrite(err)
                }
            },
        )?;
        if n == 0 {
            return Err(SendError::IoAfterWrite(AppError::ElevationIpc(
                "写入提权请求返回 0 字节".into(),
            )));
        }
        written_total += n as usize;
    }
    unsafe {
        let _ = FlushFileBuffers(handle);
    }

    let mut len_buf = [0u8; 4];
    read_exact_sync(handle, &mut len_buf).map_err(SendError::IoAfterWrite)?;
    let resp_len = validate_frame_len(u32::from_le_bytes(len_buf)).map_err(SendError::IoAfterWrite)?;
    let mut resp_buf = vec![0u8; resp_len];
    read_exact_sync(handle, &mut resp_buf).map_err(SendError::IoAfterWrite)?;

    let resp: WorkerResponse = serde_json::from_slice(&resp_buf).map_err(|e| {
        SendError::IoAfterWrite(AppError::ElevationIpc(format!("解析提权响应失败: {e}")))
    })?;
    Ok(resp)
}

#[cfg(windows)]
fn read_exact_sync(handle: windows::Win32::Foundation::HANDLE, buf: &mut [u8]) -> AppResult<()> {
    use windows::Win32::Storage::FileSystem::ReadFile;

    let mut offset = 0;
    while offset < buf.len() {
        let mut n = 0u32;
        unsafe { ReadFile(handle, Some(&mut buf[offset..]), Some(&mut n), None) }
            .map_err(|e| AppError::ElevationIpc(format!("读取提权响应失败: {e}")))?;
        if n == 0 {
            return Err(AppError::ElevationIpc("提权通道意外关闭".into()));
        }
        offset += n as usize;
    }
    Ok(())
}

#[cfg(not(windows))]
fn spawn_worker(
    _run_dir: &PathBuf,
    _mode: ElevationMode,
    _ttl_secs: u64,
) -> AppResult<ActiveSession> {
    Err(AppError::System("仅支持 Windows 平台".into()))
}

#[cfg(not(windows))]
fn send_request(
    _pipe_name: &str,
    _token: &str,
    _payload: WorkerPayload,
) -> Result<WorkerResponse, SendError> {
    Err(SendError::ConnectFailed(AppError::System(
        "仅支持 Windows 平台".into(),
    )))
}
