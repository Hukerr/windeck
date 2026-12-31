//! A session-only sign-in must survive a hot switch, but never a full quit.
//! The native pipe carries only a random rendezvous ID (outside WebView state).
//! No temporary file, command-line argument or database row contains the login.
//! Windows destroys the mapping when the last live participant closes it.
use super::{load, Controller, Result, Session, StateData};
use crate::core::{dpapi, win_util};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use uuid::Uuid;
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{
            GetLastError, SetLastError, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HANDLE,
            INVALID_HANDLE_VALUE,
        },
        System::Memory::{
            CreateFileMappingW, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_READ,
            FILE_MAP_WRITE, PAGE_READWRITE,
        },
    },
};

const CAPACITY: usize = 32 * 1024;

pub(crate) struct Bridge {
    id: Uuid,
    section: OwnedHandle,
}

impl Bridge {
    fn name(id: Uuid) -> Vec<u16> {
        win_util::to_wide(&format!(r"Local\WinDeck.Mijia.{id}"))
    }

    fn purpose(id: Uuid, parent: u32) -> Result<Vec<u8>> {
        let born = win_util::process_create_time(parent).ok_or("handoff")?;
        Ok(format!("WinDeck.Mijia.Live.v1/{parent}/{born}/{id}").into_bytes())
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.section.as_raw_handle())
    }

    fn create_for(session: Option<&Session>, alerts: Option<bool>, parent:u32) -> Result<Self> {
        let id = Uuid::new_v4();
        let plain = serde_json::to_string(&(session, alerts)).map_err(|_| "handoff")?;
        let sealed = dpapi::protect(&plain, &Self::purpose(id,parent)?).map_err(|_| "handoff")?;
        if sealed.is_empty() || sealed.len() >= CAPACITY {
            return Err("handoff");
        }
        let name = Self::name(id);
        // The default DACL is that of this Windows user, and handles are
        // non-inheritable. Do not reuse pre-existing objects.
        let section = unsafe {
            SetLastError(ERROR_SUCCESS);
            let h = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                CAPACITY as u32,
                PCWSTR(name.as_ptr()),
            )
            .map_err(|_| "handoff")?;
            let existed = GetLastError() == ERROR_ALREADY_EXISTS;
            let file = OwnedHandle::from_raw_handle(h.0);
            if existed {
                return Err("handoff");
            }
            file
        };
        let bridge = Self { id, section };
        // Fresh mappings are zero-filled. The ciphertext is base64 with no NUL.
        unsafe {
            let view = MapViewOfFile(bridge.handle(), FILE_MAP_WRITE, 0, 0, CAPACITY);
            if view.Value.is_null() {
                return Err("handoff");
            }
            std::ptr::copy_nonoverlapping(sealed.as_ptr(), view.Value.cast(), sealed.len());
            let _ = UnmapViewOfFile(view);
        }
        Ok(bridge)
    }

    pub(crate) fn open(id: &str) -> Result<Self> {
        let id = Uuid::parse_str(id).map_err(|_| "handoff")?;
        let name = Self::name(id);
        let section = unsafe {
            let h = OpenFileMappingW(
                FILE_MAP_READ.0 | FILE_MAP_WRITE.0,
                false,
                PCWSTR(name.as_ptr()),
            )
            .map_err(|_| "handoff")?;
            OwnedHandle::from_raw_handle(h.0)
        };
        Ok(Self { id, section })
    }

    fn read(&self) -> Result<(Option<Session>, Option<bool>)> {
        let mut bytes = vec![0u8; CAPACITY];
        unsafe {
            let view = MapViewOfFile(self.handle(), FILE_MAP_READ, 0, 0, CAPACITY);
            if view.Value.is_null() {
                return Err("handoff");
            }
            std::ptr::copy_nonoverlapping(view.Value.cast(), bytes.as_mut_ptr(), CAPACITY);
            let _ = UnmapViewOfFile(view);
        }
        let n = bytes.iter().position(|&b| b == 0).ok_or("handoff")?;
        let sealed = std::str::from_utf8(&bytes[..n]).map_err(|_| "handoff")?;
        let plain = dpapi::unprotect(sealed, &Self::purpose(self.id,crate::quietshift::entry_pid())?).ok_or("handoff")?;
        serde_json::from_str(&plain).map_err(|_| "handoff")
    }

    // The authenticated destination has a different supervisor. Keep the
    // sealed original alive until ownership actually changes.
    pub(crate) fn rebind(id:&str,parent:u32)->Result<(Self,String)> {
        let (session,alerts)=Self::open(id)?.read()?;
        let bridge=Self::create_for(session.as_ref(),alerts,parent)?;
        let name=bridge.id.to_string();
        Ok((bridge,name))
    }

    // Clear all outstanding copies, including the supervisor's rollback lease.
    // A previous device list or pending operation is never transferable.
    pub(super) fn revoke(self) {
        unsafe {
            let view = MapViewOfFile(self.handle(), FILE_MAP_WRITE, 0, 0, CAPACITY);
            if !view.Value.is_null() {
                std::ptr::write_bytes(view.Value.cast::<u8>(), 0, CAPACITY);
                let _ = UnmapViewOfFile(view);
            }
        }
    }
}

impl Controller {
    // The supervisor compares three snapshots, so the same state must yield
    // the same ID. Mutations revoke the old mapping before the next snapshot.
    pub(crate) fn offer(&self) -> Result<Option<String>> {
        let mut data = self.data.try_lock().ok_or("busy")?;
        let Some(session) = data.session.as_ref() else {
            return Ok(None);
        };
        let alerts = self.alert_language();
        if data.remembered && alerts.is_none() {
            return Ok(None);
        }
        if let Some(bridge) = &data.bridge {
            return Ok(Some(bridge.id.to_string()));
        }
        let bridge = Bridge::create_for((!data.remembered).then_some(session), alerts,crate::quietshift::entry_pid())?;
        let id = bridge.id.to_string();
        data.bridge = Some(bridge);
        Ok(Some(id))
    }

    // Call only after gaining exclusive ownership of this profile. Never
    // re-enable alerts on a removed widget or resume an old appliance command.
    pub(crate) fn accept(self: &Arc<Self>, bridge: Bridge, has_widget: bool) -> Result<()> {
        let (temporary, alerts) = bridge.read()?;
        let remembered = temporary.is_none();
        let session = match temporary {
            Some(session) if !self.file.try_exists().map_err(|_| "storage")? => session,
            Some(_) => return Err("changed"),
            None => load(&self.file)?.ok_or("session")?,
        };
        session.validate()?;
        *self.data.lock() = StateData {
            remembered,
            session: Some(session),
            salt: *Uuid::new_v4().as_bytes(),
            ..Default::default()
        };
        if let Some(english) = alerts.filter(|_| has_widget) {
            let _ = self.set_alerts(true, english);
        }
        if self.alert_language() == alerts {
            self.data.lock().bridge = Some(bridge);
        } else {
            bridge.revoke();
        }
        Ok(())
    }
}
