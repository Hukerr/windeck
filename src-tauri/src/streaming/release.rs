//! A separate publisher and release stream. Nothing here uses WinDeck's update feed.
use super::{err, Result};
use crate::core::{
    updater::{sha256_file_hex, winhttp_io},
    win_util,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const MAX: u64 = 200 * 1024 * 1024;
const INSTALLER: &str = "Sunshine-Windows-AMD64-installer.msi";
const ORIGIN: &str = "https://github.com/SunshineStream/Sunshine/releases/download/";
const META: &str = "无法确认 Sunshine 官方稳定版或安装包校验信息，请稍后重新检查。";
const VERIFY: &str = "安装包来源、大小、签名或内容未通过验证。已停止安装，请重新下载。";
const IO: &str = "无法保存安装包。请检查磁盘空间和临时文件夹权限。";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Release {
    pub version: String,
    pub bytes: u64,
    pub digest: String,
    pub notes: String,
    pub date: String,
}
pub(super) fn version(v: &str) -> Option<[u32; 3]> {
    let mut parts = v.trim_start_matches('v').split('.');
    let mut out = [0; 3];
    for n in &mut out {
        let p = parts.next()?;
        if p.is_empty() || p.len() > 9 || !p.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        *n = p.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

pub(super) fn parse(json: &[u8]) -> Option<Release> {
    let v: Value = serde_json::from_slice(json).ok()?;
    let tag = v["tag_name"].as_str()?;
    let number = tag.strip_prefix('v')?;
    if v["draft"] != false
        || v["prerelease"] != false
        || number.starts_with('v')
        || version(number)? < [2026, 914, 233613]
    {
        return None;
    }
    let mut all = v["assets"]
        .as_array()?
        .iter()
        .filter(|a| a["name"] == INSTALLER);
    let a = all.next()?;
    let bytes = a["size"].as_u64()?;
    let digest = a["digest"].as_str()?.strip_prefix("sha256:")?;
    if all.next().is_some()
        || a["state"] != "uploaded"
        || a["browser_download_url"] != format!("{ORIGIN}{tag}/{INSTALLER}")
        || !(1024 * 1024..=MAX).contains(&bytes)
        || digest.len() != 64
        || !digest.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    Some(Release {
        version: number.to_string(),
        bytes,
        digest: digest.to_ascii_lowercase(),
        notes: v["body"]
            .as_str()
            .unwrap_or("")
            .lines()
            .take_while(|l| !l.starts_with('|'))
            .collect::<Vec<_>>()
            .join("\n")
            .chars()
            .take(2400)
            .collect(),
        date: v["published_at"]
            .as_str()
            .unwrap_or("")
            .chars()
            .take(10)
            .collect(),
    })
}
pub(super) fn latest() -> Result<Release> {
    // LizardByte/Sunshine was moved to SunshineStream/Sunshine. Keep the immutable repository ID.
    let (status, bytes) = winhttp_io::get_bytes(
        "api.github.com",
        443,
        "/repositories/438803890/releases/latest",
        "Accept: application/vnd.github+json\r\n",
        1024 * 1024,
        15000,
    )
    .map_err(|_| "未能连接官方发布页，请检查网络后重试。".to_string())?;
    if status != 200 {
        return err(META);
    }
    parse(&bytes).ok_or_else(|| META.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Package {
    Sunshine,
    VirtualHid,
    ViGem,
}
pub(super) struct Source {
    url: String,
    bytes: u64,
    digest: String,
    package: Package,
    version: String,
}
impl Source {
    pub(super) fn new(package: Package, release: Option<&Release>) -> Result<Self> {
        Ok(match package {
            Package::Sunshine=>{
                let r=release.ok_or_else(||META.to_string())?;
                Self{package,url:format!("{ORIGIN}v{}/{INSTALLER}",r.version),bytes:r.bytes,digest:r.digest.clone(),version:r.version.clone()}
            },
            Package::VirtualHid=>Self{package,url:"https://github.com/LizardByte/libvirtualhid/releases/download/v2026.914.1218.10/libvirtualhid-Windows-AMD64-driver-installer.msi".into(),
                bytes:2772992,digest:"bc31539a41f71939c13decb171ccbd4306fae1fed63273434a4f5ceccaf3e71c".into(),version:String::new()},
            // The archived release has no API digest. Never infer trust from that.
            Package::ViGem=>Self{package,url:"https://github.com/nefarius/ViGEmBus/releases/download/v1.22.0/ViGEmBus_1.22.0_x64_x86_arm64.exe".into(),
                bytes:6278576,digest:"89220a7865076b342892f98865f3499fb7c4cfd673159e89d352c360fd014c6a".into(),version:String::new()},
        })
    }
    fn allows(&self, url: &str) -> bool {
        url == self.url
            || url::Url::parse(url).is_ok_and(|u| {
                u.scheme() == "https"
                    && u.username().is_empty()
                    && u.password().is_none()
                    && u.port().is_none()
                    && u.fragment().is_none()
                    && matches!(
                        u.host_str(),
                        Some(
                            "release-assets.githubusercontent.com"
                                | "objects.githubusercontent.com"
                                | "github-releases.githubusercontent.com"
                        )
                    )
            })
    }
    fn filename(&self) -> &'static str {
        if self.package == Package::ViGem {
            "gamepad.exe"
        } else {
            "installer.msi"
        }
    }
    pub(super) fn verify(&self, path: &Path) -> Result<File> {
        let f = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(path)
            .map_err(|_| VERIFY.to_string())?;
        if f.metadata().map_err(|_| VERIFY.to_string())?.len() != self.bytes
            || !sha256_file_hex(path).is_ok_and(|h| h.eq_ignore_ascii_case(&self.digest))
        {
            return err(VERIFY);
        }
        let kind = match self.package {
            Package::Sunshine => "host",
            Package::VirtualHid => "hid",
            Package::ViGem => "vigem",
        };
        let script = format!(
            "$file={};$kind='{}';$expected={};\n{}",
            win_util::ps_quote(&path.to_string_lossy()).map_err(|_| VERIFY.to_string())?,
            kind,
            win_util::ps_quote(&self.version).map_err(|_| VERIFY.to_string())?,
            include_str!("verify.ps1")
        );
        let valid = super::machine::powershell(&script, 60).is_ok_and(|v| v.trim() == "verified");
        if !valid {
            return err(VERIFY);
        }
        Ok(f)
    }
    pub(super) fn download(&self, mut report: impl FnMut(u64, u64)) -> Result<Staged> {
        let stage = Staged::create(&std::env::temp_dir(), self.filename())?;
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(1)
            .open(&stage.0)
            .map_err(|_| IO.to_string())?;
        report(0, self.bytes);
        let mut received = 0;
        let mut at = Instant::now();
        let n = winhttp_io::stream_download_checked(
            &self.url,
            |u| self.allows(u),
            self.bytes,
            |_| {},
            |chunk| {
                file.write_all(chunk)
                    .map_err(|_| crate::core::error::AppError::System(IO.into()))?;
                received += chunk.len() as u64;
                if at.elapsed() >= Duration::from_millis(150) || received == self.bytes {
                    report(received, self.bytes);
                    at = Instant::now();
                }
                Ok(())
            },
        )
        .map_err(|_| "下载未完成，请检查网络和磁盘空间后重试。".to_string())?;
        if n != self.bytes {
            return err(VERIFY);
        }
        file.sync_all().map_err(|_| IO.to_string())?;
        drop(file);
        self.mark(&stage.0)?;
        self.verify(&stage.0)?;
        Ok(stage)
    }
    fn mark(&self, path: &Path) -> Result<()> {
        let mut zone = path.as_os_str().to_owned();
        zone.push(":Zone.Identifier");
        fs::write(
            zone,
            format!("[ZoneTransfer]\r\nZoneId=3\r\nHostUrl={}\r\n", self.url),
        )
        .map_err(|_| IO.into())
    }
    /// Copy only an expected package into a new admin-owned directory, then
    /// verify again under a read lock retained for the lifetime of msiexec.
    pub(super) fn secure_copy(&self, from: &Path, parent: &Path) -> Result<(Staged, File)> {
        if from.file_name() != Some(std::ffi::OsStr::new(self.filename()))
            || !matches!(from.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)))
            || !from.is_absolute()
            || !from
                .parent()
                .and_then(|d| d.file_name())
                .and_then(|n| n.to_str())
                .is_some_and(|s| s.starts_with("WinDeck-stream-"))
        {
            return err(VERIFY);
        }
        super::machine::plain_path(from)?;
        let mut input = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(from)
            .map_err(|_| VERIFY.to_string())?;
        if input.metadata().map_err(|_| VERIFY.to_string())?.len() != self.bytes {
            return err(VERIFY);
        }
        let stage = Staged::create(parent, self.filename())?;
        let mut out = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&stage.0)
            .map_err(|_| IO.to_string())?;
        std::io::copy(&mut input, &mut out).map_err(|_| IO.to_string())?;
        drop(out);
        self.mark(&stage.0)?;
        let lock = self.verify(&stage.0)?;
        Ok((stage, lock))
    }
}
pub(super) struct Staged(pub PathBuf);
impl Staged {
    fn create(parent: &Path, name: &str) -> Result<Self> {
        let dir = parent.join(format!("WinDeck-stream-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).map_err(|_| IO.to_string())?;
        Ok(Self(dir.join(name)))
    }
}
impl Drop for Staged {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        if let Some(d) = self.0.parent() {
            let _ = fs::remove_dir(d);
        }
    }
}
