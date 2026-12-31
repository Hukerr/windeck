//! QuietShift Auto wire reader. The only permissible native image is a
//! single WinDeck Windows x64 host. No paths or arguments come from the feed.
use super::{err, require, Result};
use crate::core::updater;
use base64ct::{Base64, Encoding};
use ed25519_dalek::{pkcs8::DecodePublicKey, Signature, VerifyingKey};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

pub const LIMIT: usize = 256 * 1024;
const HOST_MAX: usize = 128 * 1024 * 1024;
#[cfg(not(feature = "quietshift-local"))]
pub(super) const CONFIG: &str = include_str!("../../../quietshift.auto.json");
#[cfg(feature = "quietshift-local")]
pub(super) const CONFIG: &str = include_str!(env!("WINDECK_LOCAL_CONFIG"));

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Image {
    format: String,
    pub version: u64,
    origin: u64,
    framework: String,
    entry: String,
    os: String,
    arch: String,
    entries: Vec<(String, Spec)>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    size: usize,
    sha256: String,
    blocks: Vec<(usize, String)>,
}

pub fn serial(s: &str) -> Result<u64> {
    let mut i = s.split('.');
    let mut part = || -> Result<u64> {
        let p = i.next().ok_or("missing version")?;
        let n = p.parse::<u64>().map_err(|_| "bad number")?;
        require(p == n.to_string() && n < 1_000_000)?;
        Ok(n)
    };
    let (a, b, c) = (part()?, part()?, part()?);
    require(a < 10_000 && i.next().is_none())?;
    let v = 1 + a * 1_000_000_000_000 + b * 1_000_000 + c;
    require(v <= 9_007_199_254_740_991)?;
    Ok(v)
}
pub fn display(serial: u64) -> String {
    let n = serial - 1;
    format!(
        "{}.{}.{}",
        n / 1_000_000_000_000,
        (n / 1_000_000) % 1_000_000,
        n % 1_000_000
    )
}
pub fn digest(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn check_hash(h: &str) -> bool {
    h.len() == 64
        && h.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(super) fn authority() -> Result<(String, VerifyingKey)> {
    let c: serde_json::Value = serde_json::from_str(CONFIG).map_err(err)?;
    require(
        c["format"] == "quietshift/auto/1"
            && c["kind"] == "tauri"
            && c["target"] == "win32-x64"
            && c["mode"] == "standard",
    )?;
    #[cfg(not(feature = "quietshift-local"))]
    require(
        c["id"] == "local.windeck.desktop"
            && c["repository"] == "Hukerr/windeck"
            && c["url"]
                == "https://raw.githubusercontent.com/Hukerr/windeck/quietshift-updates/latest.qsu",
    )?;
    #[cfg(feature = "quietshift-local")]
    require(
        c["id"] == "local.windeck.acceptance"
            && c["publicKey"]
                != serde_json::from_str::<serde_json::Value>(include_str!(
                    "../../../quietshift.auto.json"
                ))
                .map_err(err)?["publicKey"],
    )?;
    let pem = c["publicKey"]
        .as_str()
        .ok_or("no key")?
        .lines()
        .filter(|s| !s.starts_with('-'))
        .collect::<String>();
    let key =
        VerifyingKey::from_public_key_der(&Base64::decode_vec(&pem).map_err(err)?).map_err(err)?;
    Ok((c["id"].as_str().ok_or("no id")?.into(), key))
}
pub fn decode(raw: &[u8]) -> Result<Image> {
    let (id, key) = authority()?;
    parse(raw, &id, &key)
}
pub(super) fn parse(raw: &[u8], id: &str, key: &VerifyingKey) -> Result<Image> {
    require((65..=LIMIT).contains(&raw.len()))?;
    let (sig, msg) = raw.split_at(64);
    key.verify_strict(msg, &Signature::from_slice(sig).map_err(err)?)
        .map_err(err)?;
    let prefix = format!("quietshift/1\n{id}\n");
    let body = msg.strip_prefix(prefix.as_bytes()).ok_or("wrong channel")?;
    let pos = body
        .iter()
        .take(17)
        .position(|b| *b == b'\n')
        .ok_or("bad header")?;
    let doc: Image = serde_json::from_slice(&body[pos + 1..]).map_err(err)?;
    let v = doc.version;
    require(
        v > 0
            && v <= 9_007_199_254_740_991
            && &body[..pos] == v.to_string().as_bytes()
            && v == doc.origin
            && !updater::held_version(&display(v)),
    )?;
    require(
        doc.format == "quietshift/native/1"
            && doc.framework == "tauri"
            && doc.os == "win32"
            && doc.arch == "x64"
            && doc.entry == "windeck.exe"
            && doc.entries.len() == 1
            && doc.entries[0].0 == doc.entry,
    )?;
    let spec = &doc.entries[0].1;
    require(
        (65536..=HOST_MAX).contains(&spec.size)
            && check_hash(&spec.sha256)
            && !updater::held_digest(&spec.sha256)
            && (1..=1024).contains(&spec.blocks.len()),
    )?;
    let mut sizes = std::collections::HashMap::new();
    let mut sum = 0;
    for (i, (n, h)) in spec.blocks.iter().enumerate() {
        require(
            check_hash(h)
                && (1..=1048576).contains(n)
                && (*n >= 131072 || i + 1 == spec.blocks.len())
                && sizes.insert(h, n).map_or(true, |m| m == n),
        )?;
        sum += n;
    }
    require(sum == spec.size)?;
    Ok(doc)
}

pub fn plain(path: &Path) -> Result<()> {
    for dir in path.ancestors() {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let meta = fs::symlink_metadata(dir).map_err(err)?;
        require(meta.file_attributes() & 0x400 == 0)?;
    }
    Ok(())
}
pub fn folder(path: &Path) -> Result<()> {
    if !path.exists() {
        let parent = path.parent().ok_or("no parent")?;
        plain(parent)?;
        fs::create_dir(path).map_err(err)?;
    }
    plain(path)?;
    require(path.is_dir())
}
pub fn read(path: &Path, limit: usize) -> Result<Vec<u8>> {
    plain(path)?;
    let file = File::open(path).map_err(err)?;
    let md = file.metadata().map_err(err)?;
    require(md.is_file() && md.len() <= limit as u64)?;
    let mut data = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(err)?;
    require(data.len() == md.len() as usize)?;
    Ok(data)
}
pub fn commit(path: &Path, data: &[u8]) -> Result<()> {
    let dir = path.parent().ok_or("no directory")?;
    plain(dir)?;
    let tmp = dir.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(err)?;
    let r = f.write_all(data).and_then(|_| f.sync_all());
    drop(f);
    let r = r.and_then(|_| fs::rename(&tmp, path));
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r.map_err(err)
}

impl Image {
    pub(super) fn entry_info(&self) -> (&str, usize, &str) {
        let spec = &self.entries[0].1;
        (&self.entry, spec.size, &spec.sha256)
    }

    pub fn path(&self, cache: &Path) -> PathBuf {
        cache.join(&self.entries[0].1.sha256).join("windeck.exe")
    }

    // Keep a deny-write/deny-delete handle through CreateProcess. Check again
    // on every cold start, even when current.qsu was committed successfully.
    pub fn lock_host(&self, root: &Path) -> Result<File> {
        let file = self.path(root);
        plain(&file)?;
        let guard = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&file)
            .map_err(err)?;
        let spec = &self.entries[0].1;
        require(guard.metadata().map_err(err)?.len() == spec.size as u64)?;
        require(updater::sha256_file_hex(&file).map_err(err)? == spec.sha256)?;
        updater::validate_pe_file(&file, false).map_err(err)?;
        super::platform::verify_host(&file, self.version)?;
        Ok(guard)
    }

    // After confirmation retire only files named by a formerly trusted
    // pointer. Never recursively erase a user's folder or follow a reparse
    // point. Keep all blocks needed by both bootable versions.
    pub fn retire(&self, root: &Path, keep: [&Image; 2]) {
        if keep
            .iter()
            .any(|v| v.version <= self.version || v.path(root) == self.path(root))
        {
            return;
        }
        let exe = self.path(root);
        let dir = root.join("blocks");
        for (_, hash) in &self.entries[0].1.blocks {
            if keep
                .iter()
                .any(|v| v.entries[0].1.blocks.iter().any(|(_, h)| h == hash))
            {
                continue;
            }
            let block = dir.join(format!("{hash}.qsb"));
            if plain(&block).is_ok() {
                let _ = fs::remove_file(block);
            }
        }
        if plain(&exe).is_ok() {
            let _ = fs::remove_file(&exe);
            let _ = fs::remove_dir(exe.parent().unwrap());
        }
    }

    pub fn stage(
        &self,
        root: &Path,
        mut fetch: impl FnMut(&str, usize) -> Result<Vec<u8>>,
        permitted: impl Fn() -> bool,
    ) -> Result<()> {
        let spec = &self.entries[0].1;
        let dir = root.join("blocks");
        folder(&dir)?;
        let file = self.path(root);
        folder(file.parent().unwrap())?;
        if self.lock_host(root).is_ok() {
            return Ok(());
        }
        let mut host = Vec::with_capacity(spec.size);
        for (size, hash) in &spec.blocks {
            require(permitted())?;
            let name = format!("{hash}.qsb");
            let path = dir.join(&name);
            let bytes = match read(&path, *size) {
                Ok(v) if v.len() == *size && digest(&v) == *hash => v,
                _ => {
                    let v = fetch(&format!("blocks/{name}"), *size)?;
                    require(v.len() == *size && digest(&v) == *hash && permitted())?;
                    commit(&path, &v)?;
                    v
                }
            };
            host.extend_from_slice(&bytes);
        }
        require(host.len() == spec.size && digest(&host) == spec.sha256 && permitted())?;
        updater::validate_pe_header_bytes(&host, host.len() as u64, false).map_err(err)?;
        commit(&file, &host)?;
        self.lock_host(root)?;
        Ok(())
    }
}
