use crate::core::error::{AppError, AppResult};
use crate::core::types::{
    KeepAwakeMode, NativeToolId, PowerCapabilitiesSummary, StartupCounts,
};

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::sync::{Arc, OnceLock};
    use std::time::Duration;

    use parking_lot::{Condvar, Mutex};

    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HANDLE,
    };
    use windows::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows::Win32::System::Power::{
        GetPwrCapabilities, SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED,
        ES_SYSTEM_REQUIRED, SYSTEM_POWER_CAPABILITIES,
    };
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
        HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_DWORD, REG_EXPAND_SZ,
        REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE,
    };
    use windows::Win32::System::SystemInformation::{
        GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    use super::*;

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct RegKeyGuard(HKEY);
    impl Drop for RegKeyGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    fn open_reg(root: HKEY, subkey: &str, access: REG_SAM_FLAGS) -> Option<RegKeyGuard> {
        let sub = to_wide(subkey);
        let mut hkey = HKEY::default();
        let err = unsafe { RegOpenKeyExW(root, PCWSTR(sub.as_ptr()), 0, access, &mut hkey) };
        if err == ERROR_SUCCESS {
            Some(RegKeyGuard(hkey))
        } else {
            None
        }
    }

    pub fn read_reg_string(root: HKEY, subkey: &str, value_name: &str) -> Option<String> {
        let guard = open_reg(root, subkey, KEY_READ | KEY_WOW64_64KEY)?;
        let name = to_wide(value_name);
        let mut ty = REG_VALUE_TYPE::default();
        let mut bytes: u32 = 0;
        let err = unsafe {
            RegQueryValueExW(
                guard.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut ty),
                None,
                Some(&mut bytes),
            )
        };
        if err != ERROR_SUCCESS || bytes == 0 || (ty != REG_SZ && ty != REG_EXPAND_SZ) {
            return None;
        }
        let mut buf = vec![0u8; bytes as usize];
        let err = unsafe {
            RegQueryValueExW(
                guard.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut ty),
                Some(buf.as_mut_ptr()),
                Some(&mut bytes),
            )
        };
        if err != ERROR_SUCCESS {
            return None;
        }
        let wide: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
        Some(String::from_utf16_lossy(&wide[..end]).trim().to_string())
    }

    pub fn read_reg_dword(root: HKEY, subkey: &str, value_name: &str) -> Option<u32> {
        let guard = open_reg(root, subkey, KEY_READ | KEY_WOW64_64KEY)?;
        let name = to_wide(value_name);
        let mut ty = REG_VALUE_TYPE::default();
        let mut val: u32 = 0;
        let mut bytes = size_of::<u32>() as u32;
        let err = unsafe {
            RegQueryValueExW(
                guard.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut ty),
                Some((&mut val as *mut u32).cast::<u8>()),
                Some(&mut bytes),
            )
        };
        if err == ERROR_SUCCESS && ty == REG_DWORD {
            Some(val)
        } else {
            None
        }
    }

    pub fn count_reg_values(root: HKEY, subkey: &str, wow64_32: bool) -> u32 {
        let view = if wow64_32 {
            KEY_WOW64_32KEY
        } else {
            KEY_WOW64_64KEY
        };
        let Some(guard) = open_reg(root, subkey, KEY_READ | view) else {
            return 0;
        };
        let mut count = 0u32;
        let mut name_buf = vec![0u16; 512];
        loop {
            let mut len = name_buf.len() as u32;
            let err = unsafe {
                RegEnumValueW(
                    guard.0,
                    count,
                    PWSTR(name_buf.as_mut_ptr()),
                    &mut len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if err == ERROR_NO_MORE_ITEMS {
                break;
            }
            if err != ERROR_SUCCESS {
                break;
            }
            count += 1;
        }
        count
    }

    pub fn current_process_elevation() -> Option<bool> {
        unsafe {
            let mut token = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
                return None;
            }
            let mut elev = TOKEN_ELEVATION::default();
            let mut returned = 0u32;
            let ok = GetTokenInformation(
                token,
                TokenElevation,
                Some((&mut elev as *mut TOKEN_ELEVATION).cast::<c_void>()),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut returned,
            )
            .is_ok();
            let _ = CloseHandle(token);
            (ok && returned as usize == size_of::<TOKEN_ELEVATION>())
                .then_some(elev.TokenIsElevated != 0)
        }
    }

    pub(crate) fn is_low_integrity() -> bool {
        use windows::Win32::Security::{
            IsWellKnownSid, TokenIntegrityLevel, WinLowLabelSid, WinUntrustedLabelSid,
            SECURITY_MAX_SID_SIZE, TOKEN_MANDATORY_LABEL,
        };

        // GetTokenInformation writes both the label and its SID into this buffer.
        #[repr(C)]
        struct LabelBuffer {
            label: TOKEN_MANDATORY_LABEL,
            sid: [u8; SECURITY_MAX_SID_SIZE as usize],
        }
        unsafe {
            let mut token = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
                return false;
            }
            let mut info: LabelBuffer = zeroed();
            let mut returned = 0;
            let result = GetTokenInformation(
                token,
                TokenIntegrityLevel,
                Some((&mut info as *mut LabelBuffer).cast()),
                size_of::<LabelBuffer>() as u32,
                &mut returned,
            );
            let _ = CloseHandle(token);
            let sid = info.label.Label.Sid;
            result.is_ok()
                && (IsWellKnownSid(sid, WinLowLabelSid).as_bool()
                    || IsWellKnownSid(sid, WinUntrustedLabelSid).as_bool())
        }
    }

    pub fn uptime_secs() -> u64 {
        unsafe { GetTickCount64() / 1000 }
    }

    pub fn memory_info() -> (u64, u64, u32) {
        unsafe {
            let mut st = MEMORYSTATUSEX {
                dwLength: size_of::<MEMORYSTATUSEX>() as u32,
                ..zeroed()
            };
            if GlobalMemoryStatusEx(&mut st).is_ok() {
                let total = st.ullTotalPhys;
                let used = total.saturating_sub(st.ullAvailPhys);
                (total, used, st.dwMemoryLoad)
            } else {
                (0, 0, 0)
            }
        }
    }

    pub fn self_working_set_bytes() -> u64 {
        unsafe {
            let mut pmc = PROCESS_MEMORY_COUNTERS {
                cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                ..zeroed()
            };
            if GetProcessMemoryInfo(
                GetCurrentProcess(),
                &mut pmc,
                size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            )
            .is_ok()
            {
                pmc.WorkingSetSize as u64
            } else {
                0
            }
        }
    }

    pub fn power_caps() -> PowerCapabilitiesSummary {
        let mut caps: SYSTEM_POWER_CAPABILITIES = unsafe { zeroed() };
        let ok = unsafe { GetPwrCapabilities(&mut caps) }.as_bool();
        let fast_startup = read_reg_dword(
            HKEY_LOCAL_MACHINE,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
            "HiberbootEnabled",
        )
        .map(|v| v != 0);
        let rdp_enabled = read_reg_dword(
            HKEY_LOCAL_MACHINE,
            r"SYSTEM\CurrentControlSet\Control\Terminal Server",
            "fDenyTSConnections",
        )
        .map(|v| v == 0);

        if ok {
            PowerCapabilitiesSummary {
                supports_s3: caps.SystemS3.as_bool(),
                supports_hibernate: caps.SystemS4.as_bool(),
                hiber_file_present: caps.HiberFilePresent.as_bool(),
                fast_startup_enabled: fast_startup,
                has_battery: caps.SystemBatteriesPresent.as_bool(),
                supports_s0_modern_standby: caps.AoAc.as_bool(),
                rdp_enabled,
            }
        } else {
            PowerCapabilitiesSummary {
                supports_s3: false,
                supports_hibernate: false,
                hiber_file_present: false,
                fast_startup_enabled: fast_startup,
                has_battery: false,
                supports_s0_modern_standby: false,
                rdp_enabled,
            }
        }
    }

    pub fn startup_counts() -> StartupCounts {
        let run_path = r"Software\Microsoft\Windows\CurrentVersion\Run";
        let hkcu_run = count_reg_values(HKEY_CURRENT_USER, run_path, false);
        let hklm_run = count_reg_values(HKEY_LOCAL_MACHINE, run_path, false);
        let hklm_run_wow64 = count_reg_values(HKEY_LOCAL_MACHINE, run_path, true);
        StartupCounts {
            hkcu_run,
            hklm_run,
            hklm_run_wow64,
            total_registry_run: hkcu_run + hklm_run + hklm_run_wow64,
        }
    }

    pub fn os_and_hardware() -> (String, String, String, String, String, String, String) {
        let computer_name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows PC".into());
        let cv = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        let mut product =
            read_reg_string(HKEY_LOCAL_MACHINE, cv, "ProductName").unwrap_or_else(|| "Windows".into());
        let display_ver = read_reg_string(HKEY_LOCAL_MACHINE, cv, "DisplayVersion")
            .unwrap_or_else(|| "".into());
        let build = read_reg_string(HKEY_LOCAL_MACHINE, cv, "CurrentBuildNumber")
            .unwrap_or_else(|| "0".into());
        let ubr = read_reg_dword(HKEY_LOCAL_MACHINE, cv, "UBR").unwrap_or(0);
        if build.parse::<u32>().unwrap_or(0) >= 22000 && product.contains("Windows 10") {
            product = product.replace("Windows 10", "Windows 11");
        }
        let full_build = if ubr > 0 {
            format!("{build}.{ubr}")
        } else {
            build
        };

        let bios = r"HARDWARE\DESCRIPTION\System\BIOS";
        let board_vendor = read_reg_string(HKEY_LOCAL_MACHINE, bios, "BaseBoardManufacturer")
            .unwrap_or_else(|| "Unknown".into());
        let board_product = read_reg_string(HKEY_LOCAL_MACHINE, bios, "BaseBoardProduct")
            .unwrap_or_else(|| "Unknown".into());
        let cpu_name = read_reg_string(
            HKEY_LOCAL_MACHINE,
            r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
            "ProcessorNameString",
        )
        .unwrap_or_else(|| "Unknown CPU".into());

        (
            computer_name,
            product,
            display_ver,
            full_build,
            board_vendor,
            board_product,
            cpu_name,
        )
    }

    struct KeepAwakeWorkerState {
        desired: KeepAwakeMode,
        generation: u64,
        applied_generation: u64,
        last_result: Result<(), String>,
        stop: bool,
        stopped: bool,
    }

    struct KeepAwakeWorker {
        shared: Arc<(Mutex<KeepAwakeWorkerState>, Condvar)>,
        thread: std::thread::JoinHandle<()>,
    }

    static KEEP_AWAKE_SLOT: OnceLock<Mutex<Option<KeepAwakeWorker>>> = OnceLock::new();

    fn set_execution_state_on_this_thread(mode: KeepAwakeMode) -> Result<(), String> {
        let flags = match mode {
            KeepAwakeMode::Off => ES_CONTINUOUS,
            KeepAwakeMode::SystemOnly => ES_CONTINUOUS | ES_SYSTEM_REQUIRED,
            KeepAwakeMode::SystemAndDisplay => {
                ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
            }
        };
        let prev = unsafe { SetThreadExecutionState(flags) };
        if prev.0 == 0 {
            Err("SetThreadExecutionState 调用失败".to_string())
        } else {
            Ok(())
        }
    }

    /// Routes every Win32 `SetThreadExecutionState` call onto a single dedicated OS thread
    /// (`windeck-keep-awake`) so continuous flags never silently expire when Tokio blocking
    /// threads exit and `Off` / shutdown ALWAYS clears the exact same thread's wake lock.
    pub fn apply_keep_awake(mode: KeepAwakeMode) -> AppResult<()> {
        let slot_lock = KEEP_AWAKE_SLOT.get_or_init(|| Mutex::new(None));
        let mut slot = slot_lock.lock();
        if slot.is_none() && mode == KeepAwakeMode::Off {
            return Ok(());
        }
        if slot.is_none() {
            let shared = Arc::new((
                Mutex::new(KeepAwakeWorkerState {
                    desired: KeepAwakeMode::Off,
                    generation: 0,
                    applied_generation: 0,
                    last_result: Ok(()),
                    stop: false,
                    stopped: false,
                }),
                Condvar::new(),
            ));
            let worker_shared = Arc::clone(&shared);
            let thread = std::thread::Builder::new()
                .name("windeck-keep-awake".to_string())
                .spawn(move || {
                    let (ref lock, ref cvar) = *worker_shared;
                    let mut st = lock.lock();
                    loop {
                        while !st.stop && st.applied_generation == st.generation {
                            cvar.wait(&mut st);
                        }
                        if st.stop {
                            let _ = set_execution_state_on_this_thread(KeepAwakeMode::Off);
                            st.stopped = true;
                            cvar.notify_all();
                            break;
                        }
                        let desired = st.desired;
                        let gen = st.generation;
                        let res = set_execution_state_on_this_thread(desired);
                        st.last_result = res;
                        st.applied_generation = gen;
                        cvar.notify_all();
                    }
                })
                .map_err(|e| AppError::System(format!("无法启动防休眠工作线程: {e}")))?;
            *slot = Some(KeepAwakeWorker { shared, thread });
        }

        let shared = Arc::clone(&slot.as_ref().expect("keep-awake worker initialized").shared);
        let (ref lock, ref cvar) = *shared;
        let mut st = lock.lock();
        st.desired = mode;
        st.generation = st.generation.wrapping_add(1);
        let target_gen = st.generation;
        cvar.notify_all();

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while st.applied_generation != target_gen && !st.stopped {
            if cvar.wait_until(&mut st, deadline).timed_out() {
                return Err(AppError::System("防休眠状态切换超时".to_string()));
            }
        }
        st.last_result.clone().map_err(AppError::System)
    }

    /// Cleanly resets `ES_CONTINUOUS` on the dedicated `windeck-keep-awake` thread and joins it.
    pub fn stop_keep_awake_worker() {
        let Some(slot_lock) = KEEP_AWAKE_SLOT.get() else {
            return;
        };
        let worker = slot_lock.lock().take();
        if let Some(worker) = worker {
            let (ref lock, ref cvar) = *worker.shared;
            {
                let mut st = lock.lock();
                st.desired = KeepAwakeMode::Off;
                st.stop = true;
                cvar.notify_all();
            }
            let _ = worker.thread.join();
        }
    }

    pub fn open_native_tool(tool: NativeToolId) -> AppResult<()> {
        let (file, params): (String, String) = match tool {
            NativeToolId::TaskManager => ("taskmgr.exe".into(), "".into()),
            NativeToolId::TaskScheduler => ("taskschd.msc".into(), "".into()),
            NativeToolId::Services => ("services.msc".into(), "".into()),
            NativeToolId::DeviceManager => ("devmgmt.msc".into(), "".into()),
            NativeToolId::DiskManagement => ("diskmgmt.msc".into(), "".into()),
            NativeToolId::EventViewer => ("eventvwr.msc".into(), "".into()),
            NativeToolId::ResourceMonitor => ("resmon.exe".into(), "".into()),
            NativeToolId::GroupPolicy => ("gpedit.msc".into(), "".into()),
            NativeToolId::RegistryEditor => ("regedit.exe".into(), "".into()),
            NativeToolId::PowerOptions => ("powercfg.cpl".into(), "".into()),
            NativeToolId::NetworkAdapters => ("ncpa.cpl".into(), "".into()),
            NativeToolId::Firewall => ("wf.msc".into(), "".into()),
            NativeToolId::SystemProperties => ("sysdm.cpl".into(), "".into()),
            NativeToolId::EnvironmentVariables => (
                "rundll32.exe".into(),
                "sysdm.cpl,EditEnvironmentVariables".into(),
            ),
            NativeToolId::SoundSettings => ("mmsys.cpl".into(), "".into()),
            NativeToolId::DisplaySettings => ("ms-settings:display".into(), "".into()),
            NativeToolId::WindowsUpdate => ("ms-settings:windowsupdate".into(), "".into()),
            NativeToolId::WindowsSecurity => ("ms-settings:windowsdefender".into(), "".into()),
            NativeToolId::BluetoothSettings => ("ms-settings:bluetooth".into(), "".into()),
            NativeToolId::InstalledApps => ("ms-settings:appsfeatures".into(), "".into()),
            NativeToolId::RecycleBin => ("explorer.exe".into(), "shell:RecycleBinFolder".into()),
            NativeToolId::StorageSettings => ("ms-settings:storagesense".into(), "".into()),
            NativeToolId::InputLanguages => ("ms-settings:regionlanguage".into(), "".into()),
            NativeToolId::AdvancedKeyboard => ("ms-settings:keyboard-advanced".into(), "".into()),
            NativeToolId::KeyboardAccessibility => ("ms-settings:easeofaccess-keyboard".into(), "".into()),
            NativeToolId::PinyinKeys => ("ms-settings:regionlanguage-chsime-pinyin-keyconfig".into(), "".into()),
            NativeToolId::StartupFolderUser => {
                let appdata = std::env::var("APPDATA").map_err(|_| {
                    AppError::System("无法读取 APPDATA 环境变量".to_string())
                })?;
                (
                    "explorer.exe".into(),
                    format!(r"{appdata}\Microsoft\Windows\Start Menu\Programs\Startup"),
                )
            }
        };

        let verb_w = to_wide("open");
        let file_w = to_wide(&file);
        let params_w = to_wide(&params);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            lpVerb: PCWSTR(verb_w.as_ptr()),
            lpFile: PCWSTR(file_w.as_ptr()),
            lpParameters: if params.is_empty() {
                PCWSTR::null()
            } else {
                PCWSTR(params_w.as_ptr())
            },
            nShow: SW_SHOWNORMAL.0,
            ..unsafe { zeroed() }
        };
        unsafe { ShellExecuteExW(&mut info) }
            .map_err(|e| AppError::System(format!("无法打开系统工具 ({file}): {e}")))?;
        Ok(())
    }
}

#[cfg(windows)]
pub(crate) use win::{current_process_elevation, is_low_integrity};

pub fn is_current_process_elevated() -> bool {
    #[cfg(windows)]
    {
        current_process_elevation().unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub fn uptime_secs() -> u64 {
    #[cfg(windows)]
    {
        win::uptime_secs()
    }
    #[cfg(not(windows))]
    {
        0
    }
}

pub fn memory_info() -> (u64, u64, u32) {
    #[cfg(windows)]
    {
        win::memory_info()
    }
    #[cfg(not(windows))]
    {
        (0, 0, 0)
    }
}

pub fn self_working_set_bytes() -> u64 {
    #[cfg(windows)]
    {
        win::self_working_set_bytes()
    }
    #[cfg(not(windows))]
    {
        0
    }
}

pub fn power_caps() -> PowerCapabilitiesSummary {
    #[cfg(windows)]
    {
        win::power_caps()
    }
    #[cfg(not(windows))]
    {
        PowerCapabilitiesSummary {
            supports_s3: false,
            supports_hibernate: false,
            hiber_file_present: false,
            fast_startup_enabled: None,
            has_battery: false,
            supports_s0_modern_standby: false,
            rdp_enabled: None,
        }
    }
}

pub fn startup_counts() -> StartupCounts {
    #[cfg(windows)]
    {
        win::startup_counts()
    }
    #[cfg(not(windows))]
    {
        StartupCounts {
            hkcu_run: 0,
            hklm_run: 0,
            hklm_run_wow64: 0,
            total_registry_run: 0,
        }
    }
}

pub fn os_and_hardware() -> (String, String, String, String, String, String, String) {
    #[cfg(windows)]
    {
        win::os_and_hardware()
    }
    #[cfg(not(windows))]
    {
        (
            "Host".into(),
            "OS".into(),
            "".into(),
            "0".into(),
            "".into(),
            "".into(),
            "".into(),
        )
    }
}

pub fn apply_keep_awake(mode: KeepAwakeMode) -> AppResult<()> {
    #[cfg(windows)]
    {
        win::apply_keep_awake(mode)
    }
    #[cfg(not(windows))]
    {
        let _ = mode;
        Ok(())
    }
}

/// Resets any active Keep-Awake execution state on the dedicated worker thread and joins it.
/// Intended for graceful shutdown (`request_full_exit`).
pub fn stop_keep_awake_worker() {
    #[cfg(windows)]
    {
        win::stop_keep_awake_worker();
    }
}

pub fn open_native_tool(tool: NativeToolId) -> AppResult<()> {
    #[cfg(windows)]
    {
        win::open_native_tool(tool)
    }
    #[cfg(not(windows))]
    {
        let _ = tool;
        Err(AppError::System("仅支持 Windows 平台".into()))
    }
}
