//! Directory metadata only. Never open individual files or hydrate cloud placeholders.
use std::{
    io,
    path::{Path, PathBuf},
};

pub struct Entry {
    pub name: std::ffi::OsString,
    pub bytes: u64,
    pub id: u64,
    pub dir: bool,
    pub skip: bool,
}

#[derive(Default)]
pub struct Reader {
    #[cfg(windows)]
    buffer: Vec<u64>,
    pub logical: bool,
}

pub fn local_root(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim().trim_matches('"');
    let root = if let Ok(drive) = super::super::validate_drive_letter(trimmed) {
        PathBuf::from(format!(r"{drive}:\"))
    } else {
        PathBuf::from(crate::core::win_util::expand_env_vars(trimmed))
    };
    if !root.is_absolute()
        || root
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("请选择本地磁盘上的绝对路径".into());
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        use windows::{core::PCWSTR, Win32::Storage::FileSystem::GetDriveTypeW};
        let Some(Component::Prefix(p)) = root.components().next() else {
            return Err("无效路径".into());
        };
        let Prefix::Disk(letter) = p.kind() else {
            return Err("请选择本地磁盘，不支持网络或设备路径".into());
        };
        let drive = [letter as u16, 58, 92, 0];
        if !matches!(unsafe { GetDriveTypeW(PCWSTR(drive.as_ptr())) }, 2 | 3) {
            return Err("请选择已就绪的本地磁盘".into());
        }
    }
    for p in root.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let meta = p
            .symlink_metadata()
            .map_err(|e| format!("无法读取目录 {} ({e})", p.display()))?;
        if !meta.is_dir() || ignored(&meta) {
            return Err("请直接选择本地文件夹，跳过链接、挂载点和云端占位符".into());
        }
    }
    Ok(root)
}

fn ignored(m: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        skip_attr(m.file_attributes())
    }
    #[cfg(not(windows))]
    {
        m.file_type().is_symlink()
    }
}

#[cfg(windows)]
pub(crate) fn skip_attr(attr: u32) -> bool {
    use windows::Win32::Storage::FileSystem::*;
    attr & (FILE_ATTRIBUTE_REPARSE_POINT
        | FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
        | FILE_ATTRIBUTE_RECALL_ON_OPEN)
        .0
        != 0
}

/// Ask Windows about the selected volume, not the system drive. Unknown
/// devices and disks with a seek penalty stay on the sequential path.
#[cfg(windows)]
pub(super) fn can_prefetch(root: &Path) -> bool {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use std::path::{Component, Prefix};
    use windows::Win32::Foundation::HANDLE;

    let Some(Component::Prefix(prefix)) = root.components().next() else {
        return false;
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        return false;
    };
    std::fs::OpenOptions::new()
        .read(true)
        .access_mode(0)
        .open(format!(r"\\.\{}:", letter as char))
        .ok()
        .and_then(|volume| super::super::seek_penalty(HANDLE(volume.as_raw_handle())))
        == Some(false)
}

#[cfg(not(windows))]
pub(super) fn can_prefetch(_: &Path) -> bool {
    false
}

impl Reader {
    pub fn list(&mut self, dir: &Path, mut visit: impl FnMut(Entry) -> bool) -> io::Result<()> {
        #[cfg(windows)]
        if !self.logical {
            return self.native(dir, &mut visit);
        }
        for item in std::fs::read_dir(dir)? {
            let item = item?;
            let m = item.metadata()?;
            if !visit(Entry {
                name: item.file_name(),
                bytes: m.len(),
                id: 0,
                dir: m.is_dir(),
                skip: ignored(&m),
            }) {
                break;
            }
        }
        Ok(())
    }

    #[cfg(windows)]
    fn native(&mut self, dir: &Path, visit: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        use std::{
            ffi::OsString,
            mem::{offset_of, size_of},
            os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle},
        };
        use windows::Win32::{
            Foundation::{
                ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED,
                ERROR_NO_MORE_FILES, HANDLE,
            },
            Storage::FileSystem::*,
        };
        let file = std::fs::OpenOptions::new()
            .read(true)
            .access_mode(FILE_LIST_DIRECTORY.0)
            .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
            .open(dir)?;
        // FILE_ID_BOTH_DIR_INFO has 8-byte alignment and a variable-length name.
        self.buffer.resize(8192, 0);
        let base = self.buffer.as_mut_ptr().cast::<u8>();
        let len = std::mem::size_of_val(self.buffer.as_slice());
        let mut first = true;
        loop {
            let result = unsafe {
                GetFileInformationByHandleEx(
                    HANDLE(file.as_raw_handle()),
                    FileIdBothDirectoryInfo,
                    base.cast(),
                    len as u32,
                )
            };
            if let Err(e) = result {
                if e.code() == ERROR_NO_MORE_FILES.to_hresult() {
                    return Ok(());
                }
                // Match HRESULTs directly. Conversion to io::Error can lose the Win32 code.
                if first
                    && [
                        ERROR_INVALID_FUNCTION,
                        ERROR_NOT_SUPPORTED,
                        ERROR_INVALID_PARAMETER,
                    ]
                    .iter()
                    .any(|code| e.code() == code.to_hresult())
                {
                    self.logical = true;
                    return self.list(dir, |e| visit(e));
                }
                return Err(e.into());
            }
            first = false;
            let mut pos = 0usize;
            let invalid = || io::Error::from(io::ErrorKind::InvalidData);
            loop {
                if pos + size_of::<FILE_ID_BOTH_DIR_INFO>() > len || pos % 8 != 0 {
                    return Err(invalid());
                }
                // SAFETY: the aligned buffer is initialized, and we checked the full
                // fixed header. The UTF-16 slice is bounded separately below.
                let row = unsafe { &*base.add(pos).cast::<FILE_ID_BOTH_DIR_INFO>() };
                let offset = offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
                let n = row.FileNameLength as usize;
                let step = row.NextEntryOffset as usize;
                let record = if step == 0 { len - pos } else { step };
                if n % 2 != 0 || n == 0 || offset + n > record || record > len - pos {
                    return Err(invalid());
                }
                let name = unsafe {
                    std::slice::from_raw_parts(base.add(pos + offset).cast::<u16>(), n / 2)
                };
                if name != [46] && name != [46, 46] {
                    let entry = Entry {
                        name: OsString::from_wide(name),
                        bytes: row.AllocationSize.max(0) as u64,
                        id: row.FileId as u64,
                        dir: row.FileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0,
                        skip: skip_attr(row.FileAttributes),
                    };
                    if !visit(entry) {
                        return Ok(());
                    }
                }
                if step == 0 {
                    break;
                }
                pos += step;
            }
        }
    }
}
