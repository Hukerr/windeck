//! Prepare a standard-user launch while the interactive shell is still available.
use std::mem::size_of;
use std::os::windows::process::CommandExt;
use std::path::Path;

use windows::core::{Owned, PCWSTR, PWSTR};
use windows::Win32::Foundation::{BOOL, ERROR_PRIVILEGE_NOT_HELD, HANDLE, LUID};
use windows::Win32::Security::{
    CreateRestrictedToken, CreateWellKnownSid, DuplicateTokenEx, GetTokenInformation,
    IsWellKnownSid, LookupPrivilegeValueW, PrivilegeCheck, SecurityImpersonation,
    SetTokenInformation, TokenElevation, TokenIntegrityLevel, TokenLinkedToken, TokenPrimary,
    WinMediumLabelSid, LUA_TOKEN, LUID_AND_ATTRIBUTES, PRIVILEGE_SET, PSID, SECURITY_MAX_SID_SIZE,
    SE_IMPERSONATE_NAME, TOKEN_ACCESS_MASK, TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY,
    TOKEN_DUPLICATE, TOKEN_ELEVATION, TOKEN_LINKED_TOKEN, TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
};
use windows::Win32::System::Threading::{
    CreateProcessWithTokenW, GetCurrentProcess, OpenProcess, OpenProcessToken,
    CREATE_DEFAULT_ERROR_MODE, CREATE_PROCESS_LOGON_FLAGS, PROCESS_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW,
};

use super::{to_wide, AppError, AppResult};

fn open_token(process: HANDLE, access: TOKEN_ACCESS_MASK) -> windows::core::Result<Owned<HANDLE>> {
    let mut token = Owned::<HANDLE>::default();
    unsafe { OpenProcessToken(process, access, &mut *token)? };
    Ok(token)
}

fn launch_access() -> TOKEN_ACCESS_MASK {
    TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY
}

// Keep the SID inline, aligned and alive for the entire Get/SetTokenInformation call.
#[repr(C)]
struct IntegrityLabel {
    label: TOKEN_MANDATORY_LABEL,
    sid: [u8; SECURITY_MAX_SID_SIZE as usize],
}

impl Default for IntegrityLabel {
    fn default() -> Self {
        Self {
            label: TOKEN_MANDATORY_LABEL::default(),
            sid: [0; SECURITY_MAX_SID_SIZE as usize],
        }
    }
}

fn is_standard_user(token: HANDLE) -> windows::core::Result<bool> {
    let mut elevation = TOKEN_ELEVATION::default();
    let mut info = IntegrityLabel::default();
    let mut len = 0;
    unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some(std::ptr::addr_of_mut!(elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )?;
        GetTokenInformation(
            token,
            TokenIntegrityLevel,
            Some(std::ptr::addr_of_mut!(info).cast()),
            size_of::<IntegrityLabel>() as u32,
            &mut len,
        )?;
        Ok(elevation.TokenIsElevated == 0
            && IsWellKnownSid(info.label.Label.Sid, WinMediumLabelSid).as_bool())
    }
}

fn duplicate_primary(token: HANDLE) -> windows::core::Result<Owned<HANDLE>> {
    let mut primary = Owned::<HANDLE>::default();
    unsafe {
        DuplicateTokenEx(
            token,
            launch_access(),
            None,
            SecurityImpersonation,
            TokenPrimary,
            &mut *primary,
        )?;
    }
    Ok(primary)
}

fn shell_primary(pid: u32) -> windows::core::Result<Owned<HANDLE>> {
    let process =
        unsafe { Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?) };
    let token = open_token(*process, TOKEN_QUERY | TOKEN_DUPLICATE)?;
    duplicate_primary(*token)
}

fn linked_primary(current: HANDLE) -> windows::core::Result<Owned<HANDLE>> {
    let mut linked = TOKEN_LINKED_TOKEN::default();
    let mut len = 0;
    let linked = unsafe {
        GetTokenInformation(
            current,
            TokenLinkedToken,
            Some(std::ptr::addr_of_mut!(linked).cast()),
            size_of::<TOKEN_LINKED_TOKEN>() as u32,
            &mut len,
        )?;
        Owned::new(linked.LinkedToken)
    };
    duplicate_primary(*linked)
}

fn restricted_primary() -> windows::core::Result<Owned<HANDLE>> {
    // CreateRestrictedToken preserves the source handle's rights. Setting the label
    // needs ADJUST_DEFAULT, and CreateProcessWithTokenW also needs ASSIGN_PRIMARY.
    let source = open_token(
        unsafe { GetCurrentProcess() },
        launch_access() | TOKEN_ADJUST_DEFAULT,
    )?;
    let mut restricted = Owned::<HANDLE>::default();
    let mut info = IntegrityLabel::default();
    let mut sid_len = SECURITY_MAX_SID_SIZE;
    info.label.Label.Sid = PSID(info.sid.as_mut_ptr().cast());
    info.label.Label.Attributes = 0x20; // SE_GROUP_INTEGRITY
    unsafe {
        CreateRestrictedToken(*source, LUA_TOKEN, None, None, None, &mut *restricted)?;
        CreateWellKnownSid(WinMediumLabelSid, None, info.label.Label.Sid, &mut sid_len)?;
        SetTokenInformation(
            *restricted,
            TokenIntegrityLevel,
            std::ptr::addr_of!(info).cast(),
            size_of::<TOKEN_MANDATORY_LABEL>() as u32 + sid_len,
        )?;
    }
    Ok(restricted)
}

fn ensure_token_launch_allowed(current: HANDLE) -> windows::core::Result<()> {
    // Do not enable privileges on the long-lived tray process. If Windows would
    // reject the launch, leave Explorer running and recommend a normal startup.
    let mut luid = LUID::default();
    let mut allowed = BOOL::default();
    unsafe {
        LookupPrivilegeValueW(PCWSTR::null(), SE_IMPERSONATE_NAME, &mut luid)?;
        let mut required = PRIVILEGE_SET {
            PrivilegeCount: 1,
            Control: 0,
            Privilege: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                ..Default::default()
            }],
        };
        PrivilegeCheck(current, &mut required, &mut allowed)?;
    }
    if !allowed.as_bool() {
        return Err(ERROR_PRIVILEGE_NOT_HELD.into());
    }
    Ok(())
}

// Updating must stay in the same profile. Only use the current account's
// UAC-linked standard token. Never borrow Explorer's user or manufacture a
// restricted administrator token for this handoff.
pub(super) fn update_launcher() -> Option<Launcher> {
    let current = open_token(unsafe { GetCurrentProcess() }, TOKEN_QUERY).ok()?;
    ensure_token_launch_allowed(*current).ok()?;
    let linked = linked_primary(*current).ok()?;
    is_standard_user(*linked)
        .ok()?
        .then_some(Launcher::Standard(linked))
}

pub(super) enum Launcher {
    Inherit,
    Standard(Owned<HANDLE>),
}

impl Launcher {
    pub(super) fn prepare(shell_pid: Option<u32>) -> AppResult<Self> {
        let current = open_token(unsafe { GetCurrentProcess() }, TOKEN_QUERY)
            .map_err(|e| AppError::System(format!("无法打开当前进程令牌: {e}")))?;
        if is_standard_user(*current)
            .map_err(|e| AppError::System(format!("无法核实当前进程权限: {e}")))?
        {
            return Ok(Self::Inherit);
        }

        if crate::core::system_info::is_low_integrity() {
            return Err(AppError::System(
                "WinDeck 当前为低完整性进程，请从普通用户目录运行后重试".into(),
            ));
        }
        ensure_token_launch_allowed(*current).map_err(|e| {
            AppError::System(format!(
                "无法以普通用户身份启动程序，请以普通权限打开 WinDeck 后重试（{e}）"
            ))
        })?;
        // The desktop user's token remains valid after the old Explorer exits.
        let primary = shell_pid
            .and_then(|pid| shell_primary(pid).ok())
            .filter(|token| is_standard_user(**token).unwrap_or(false))
            .or_else(|| {
                linked_primary(*current)
                    .ok()
                    .filter(|token| is_standard_user(**token).unwrap_or(false))
            });
        if let Some(primary) = primary {
            return Ok(Self::Standard(primary));
        }

        let token = restricted_primary().map_err(|e| {
            AppError::System(format!(
                "无法准备标准权限令牌，请以普通权限打开 WinDeck 后重试（{e}）"
            ))
        })?;
        if !is_standard_user(*token).unwrap_or(false) {
            return Err(AppError::System("无法确认标准用户权限，已取消启动".into()));
        }
        Ok(Self::Standard(token))
    }

    pub(super) fn launch(self, exe: &Path, args: Option<&str>) -> AppResult<()> {
        let args = args.map(str::trim).filter(|s| !s.is_empty());
        let Self::Standard(primary) = self else {
            let mut cmd = std::process::Command::new(exe);
            if let Some(args) = args {
                cmd.raw_arg(args);
            }
            cmd.spawn()
                .map_err(|e| AppError::System(format!("启动进程失败 ({}): {e}", exe.display())))?;
            return Ok(());
        };

        let app = to_wide(&exe.to_string_lossy());
        let mut cmd = args.map(|args| to_wide(&format!("\"{}\" {args}", exe.display())));
        let si = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessWithTokenW(
                *primary,
                CREATE_PROCESS_LOGON_FLAGS(0),
                PCWSTR(app.as_ptr()),
                cmd.as_mut()
                    .map_or(PWSTR::null(), |s| PWSTR(s.as_mut_ptr())),
                CREATE_DEFAULT_ERROR_MODE,
                None,
                PCWSTR::null(),
                &si,
                &mut pi,
            )
            .map_err(|e| AppError::System(format!("以标准权限启动 {} 失败: {e}", exe.display())))?;
            drop(Owned::new(pi.hThread));
            drop(Owned::new(pi.hProcess));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an interactive Windows desktop with a standard user shell"]
    fn verify_desktop_token_read_only() {
        let pid = super::super::explorer::shell_pid().unwrap();
        let token = shell_primary(pid).unwrap();
        assert!(is_standard_user(*token).unwrap());
    }

    #[test]
    fn restricted_token_can_be_labeled_without_modifying_current_token() {
        let current = open_token(unsafe { GetCurrentProcess() }, TOKEN_QUERY).unwrap();
        let before = is_standard_user(*current).unwrap();
        if crate::core::system_info::is_low_integrity() {
            // A low-integrity caller must not attempt to raise its own level.
            assert!(Launcher::prepare(None).is_err());
            return;
        }
        let restricted = restricted_primary().expect("set Medium IL on the restricted copy");
        assert!(is_standard_user(*restricted).unwrap());
        assert_eq!(is_standard_user(*current).unwrap(), before);
    }
}
