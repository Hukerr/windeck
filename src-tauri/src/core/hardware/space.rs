//! On-demand, local-only storage inventory. Categories describe what is taking
//! space. They are never used as cleanup rules or converted to deletion paths.
mod entries;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::Serialize;

use crate::core::error::{AppError, AppResult};
use crate::core::types::{SpaceAnalysisResult, SpaceEntry, SpaceGroup};

#[derive(Default)]
pub struct Controller(Mutex<Option<Arc<AtomicBool>>>);

impl Controller {
    pub fn cancel(&self) {
        if let Some(token) = self.0.lock().as_ref() {
            token.store(true, Ordering::Relaxed);
        }
    }
    pub fn run(
        &self,
        raw: &str,
        progress: impl FnMut(Progress) -> bool,
    ) -> AppResult<SpaceAnalysisResult> {
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut active = self.0.lock();
            if active.is_some() {
                return Err(AppError::System("已有磁盘分析任务正在运行".into()));
            }
            *active = Some(stop.clone());
        }
        struct Guard<'a>(&'a Mutex<Option<Arc<AtomicBool>>>);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.0.lock().take();
            }
        }
        let _guard = Guard(&self.0);
        let root = entries::local_root(raw).map_err(AppError::InvalidInput)?;
        scan(&root, &stop, progress)
    }
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    files: u64,
    bytes: u64,
    folders: u64,
    skipped: u64,
}

// Track allocations once within this volume. Stop with an explicit partial
// result before a large reallocation, rather than silently double-count links.
const MAX_IDS: usize = 7_000_000;
const MAX_ENTRIES: u64 = 30_000_000;
const MAX_DEPTH: usize = 128;
const MAX_TIME: Duration = Duration::from_secs(15 * 60);
const TOP_FILES: usize = 40;

#[derive(
    Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd, Serialize, serde::Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    System,
    Apps,
    Games,
    Downloads,
    Media,
    Builds,
    Packages,
    Projects,
    Chats,
    Virtual,
    Models,
    Personal,
    Data,
    Trash,
    #[default]
    Other,
}

#[derive(Clone, Default)]
struct Context {
    kind: Kind,
    anchor: PathBuf,
    split_children: bool,
}

impl Context {
    fn child(&self, path: &Path, name: &str) -> Self {
        use Kind::*;
        // Do not infer build output from a common folder name alone, or follow
        // a symlink named like a project manifest.
        let has_manifest = |names: &[&str]| {
            path.parent().is_some_and(|p| {
                names
                    .iter()
                    .any(|n| p.join(n).symlink_metadata().is_ok_and(|m| m.is_file()))
            })
        };
        let category = match name {
            _ if matches!(
                self.kind,
                System | Trash | Builds | Packages | Chats | Games
            ) =>
            {
                None
            }
            "$recycle.bin" => Some((Trash, false)),
            "windows"
            | "windows.old"
            | "system volume information"
            | "$windows.~bt"
            | "recovery"
            | "system32"
            | "winsxs"
                if path.parent().is_some_and(|p| p.parent().is_none()) =>
            {
                Some((System, false))
            }
            "program files" | "program files (x86)" | "windowsapps" => Some((Apps, true)),
            "steamapps" | "epic games" | "xboxgames" | "games" | "gog games" | "wegameapps"
            | "steamlibrary" => Some((Games, true)),
            "wechat files" | "xwechat_files" | "tencent files" | "wxwork" | "telegram desktop" => {
                Some((Chats, false))
            }
            "target" if has_manifest(&["Cargo.toml", "pom.xml"]) => Some((Builds, false)),
            "build" if has_manifest(&["build.gradle", "build.gradle.kts"]) => Some((Builds, false)),
            ".next" | ".nuxt" if has_manifest(&["package.json"]) => Some((Builds, false)),
            "_cacache" | ".npm" | "pnpm-store" | ".pnpm-store" => Some((Packages, false)),
            "cache"
                if path.parent().and_then(Path::file_name).is_some_and(|n| {
                    matches!(
                        n.to_string_lossy().to_ascii_lowercase().as_str(),
                        "pip" | "uv" | "yarn" | "registry"
                    )
                }) =>
            {
                Some((Packages, false))
            }
            "node_modules" | ".venv" | ".gradle" | ".git" | "vendor" => Some((Projects, false)),
            "downloads" | "下载" | "迅雷下载" | "baidunetdiskdownload" => {
                Some((Downloads, false))
            }
            "pictures" | "music" | "videos" | "图片" | "音乐" | "视频" => {
                Some((Media, false))
            }
            "desktop" | "documents" | "文档" | "桌面" | "onedrive" => Some((Personal, true)),
            "users" => Some((Personal, true)),
            "appdata" | "programdata" => Some((Data, true)),
            "roaming" | "local" | "locallow" if self.kind == Data => Some((Data, true)),
            "programs" if self.kind == Data => Some((Apps, true)),
            ".ollama" | ".lmstudio" | "huggingface" => Some((Models, false)),
            _ => None,
        };
        if let Some((kind, split_children)) = category {
            Self {
                kind,
                anchor: path.into(),
                split_children,
            }
        } else if self.split_children || self.anchor.as_os_str().is_empty() {
            Self {
                kind: self.kind,
                anchor: path.into(),
                split_children: false,
            }
        } else {
            self.clone()
        }
    }

    fn for_root(root: &Path) -> Self {
        let mut ctx = Self::default();
        for p in root.ancestors().collect::<Vec<_>>().into_iter().rev() {
            if let Some(name) = p.file_name() {
                ctx = ctx.child(p, &name.to_string_lossy().to_ascii_lowercase());
            }
        }
        ctx.anchor = root.to_path_buf();
        ctx.split_children = true;
        ctx
    }

    fn file_kind(&self, name: &std::ffi::OsStr) -> Kind {
        use Kind::*;
        if matches!(
            self.kind,
            System | Trash | Games | Builds | Packages | Chats | Models | Projects
        ) {
            return self.kind;
        }
        let ext = Path::new(name)
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "vhd" | "vhdx" | "avhdx" | "vdi" | "vmdk" | "qcow2" => Virtual,
            "gguf" | "safetensors" | "onnx" => Models,
            "sys"
                if matches!(
                    name.to_string_lossy().to_ascii_lowercase().as_str(),
                    "pagefile.sys" | "hiberfil.sys" | "swapfile.sys"
                ) =>
            {
                System
            }
            "mp4" | "mov" | "mkv" | "avi" | "wmv" | "webm" | "m4v" | "flac" | "wav" | "mp3"
            | "jpg" | "jpeg" | "png" | "heic" | "raw" | "dng" | "cr2" | "nef" | "arw" | "tiff"
            | "webp" | "m4a" | "mxf" | "mts" | "flv" | "m2ts"
                if matches!(self.kind, Other | Personal) =>
            {
                Media
            }
            "iso" | "rar" | "zip" | "7z" | "msi" | "msix" | "gz" | "bz2" | "xz"
                if matches!(self.kind, Other | Personal) =>
            {
                Downloads
            }
            "doc" | "docx" | "xlsx" | "xls" | "ppt" | "pptx" | "pdf" | "odt" | "ods" | "psd"
            | "ai" | "dwg"
                if self.kind == Other =>
            {
                Personal
            }
            _ => self.kind,
        }
    }
}

#[derive(Default)]
struct Total {
    bytes: u64,
    files: u64,
}

impl Total {
    fn add(&mut self, bytes: u64) {
        self.files += 1;
        self.bytes = self.bytes.saturating_add(bytes);
    }
    fn entry(&self, path: &Path, kind: Kind, is_dir: bool) -> SpaceEntry {
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .to_string();
        SpaceEntry {
            name,
            path: path.display().to_string(),
            size_bytes: self.bytes,
            file_count: self.files,
            percent_of_parent: 0.,
            is_dir,
            category: kind,
            extension: if is_dir {
                String::new()
            } else {
                path.extension()
                    .map_or_else(String::new, |e| format!(".{}", e.to_string_lossy()))
            },
        }
    }
}

#[derive(Default)]
struct Group {
    total: Total,
    locations: HashMap<PathBuf, Total>,
}
impl Group {
    fn add(&mut self, path: &Path, bytes: u64) {
        self.total.add(bytes);
        if bytes == 0 {
            return;
        }
        if let Some(t) = self.locations.get_mut(path) {
            t.add(bytes);
        } else if self.locations.len() < 4096 {
            self.locations.entry(path.into()).or_default().add(bytes);
        }
    }
}

fn rank(rows: &mut Vec<SpaceEntry>, bytes: u64, max: usize) {
    rows.sort_unstable_by(|a, b| b.size_bytes.cmp(&a.size_bytes).then(a.path.cmp(&b.path)));
    rows.truncate(max);
    for row in rows {
        row.percent_of_parent = (row.size_bytes as f64 * 100.0 / bytes.max(1) as f64) as f32;
    }
}

fn scan(
    root: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Progress) -> bool,
) -> AppResult<SpaceAnalysisResult> {
    let started = Instant::now();
    let mut last = started;
    let mut reader = entries::Reader::default();
    let mut ids = HashSet::new();
    let mut totals = Total::default();
    let mut local = Total::default();
    let mut groups = BTreeMap::<Kind, Group>::new();
    let mut largest = Vec::<SpaceEntry>::with_capacity(TOP_FILES + 1);
    let mut dirs = Vec::<SpaceEntry>::new();
    let mut pending = vec![(
        root.to_path_buf(),
        Context::for_root(root),
        None::<usize>,
        0usize,
    )];
    let (mut skipped, mut linked, mut hardlinks, mut visited, mut folders) = (0, 0, 0, 0u64, 0);
    let mut limited = false;
    let mut cancelled = false;
    while let Some((dir, ctx, top, depth)) = pending.pop() {
        if limited || cancelled || cancel.load(Ordering::Relaxed) {
            break;
        }
        if last.elapsed() >= Duration::from_millis(300) {
            if !progress(Progress {
                files: totals.files,
                bytes: totals.bytes,
                folders,
                skipped: skipped + linked,
            }) {
                cancelled = true;
                break;
            }
            last = Instant::now();
        }
        if started.elapsed() >= MAX_TIME {
            limited = true;
            break;
        }
        folders += 1;
        let result = reader.list(&dir, |entry| {
            visited += 1;
            if visited > MAX_ENTRIES || ids.len() >= MAX_IDS || pending.len() > 100_000 {
                limited = true;
                return false;
            }
            if visited % 256 == 0 && cancel.load(Ordering::Relaxed) {
                return false;
            }
            if entry.skip {
                linked += 1;
                return true;
            }
            if entry.dir {
                if depth >= MAX_DEPTH {
                    skipped += 1;
                    return true;
                }
                let child = dir.join(entry.name);
                let next = ctx.child(&child, &entry.name.to_string_lossy().to_ascii_lowercase());
                let index = top.unwrap_or_else(|| {
                    dirs.push(Total::default().entry(&child, next.kind, true));
                    dirs.len() - 1
                });
                pending.push((child, next, Some(index), depth + 1));
                return true;
            }
            let bytes = entry.bytes;
            if bytes > 0 && entry.id != 0 && !ids.insert(entry.id) {
                hardlinks += 1;
                return true;
            }
            totals.add(bytes);
            let kind = ctx.file_kind(entry.name);
            groups.entry(kind).or_default().add(&ctx.anchor, bytes);
            if let Some(i) = top {
                dirs[i].size_bytes = dirs[i].size_bytes.saturating_add(bytes);
                dirs[i].file_count += 1;
            } else {
                local.add(bytes)
            }
            if bytes > 0 && (largest.len() < TOP_FILES || bytes > largest[TOP_FILES - 1].size_bytes)
            {
                let item = Total { bytes, files: 1 }.entry(&dir.join(entry.name), kind, false);
                let i = largest.partition_point(|e| e.size_bytes >= bytes);
                largest.insert(i, item);
                largest.truncate(TOP_FILES);
            }
            true
        });
        if let Err(e) = result {
            if top.is_none() {
                return Err(AppError::System(format!(
                    "无法分析 {} ({e})",
                    root.display()
                )));
            }
            skipped += 1;
        }
    }
    if local.files > 0 {
        let mut entry = local.entry(root, Kind::Other, false);
        entry.name = "（当前目录中的文件）".into();
        dirs.push(entry);
    }
    dirs.retain(|d| d.size_bytes > 0);
    rank(&mut dirs, totals.bytes, 50);
    rank(&mut largest, totals.bytes, TOP_FILES);
    let mut categories = groups
        .into_iter()
        .filter(|(_, g)| g.total.bytes > 0)
        .map(|(kind, group)| {
            let mut locations = group
                .locations
                .into_iter()
                .map(|(p, t)| t.entry(&p, kind, true))
                .collect();
            rank(&mut locations, group.total.bytes, 5);
            SpaceGroup {
                category: kind,
                size_bytes: group.total.bytes,
                locations,
            }
        })
        .collect::<Vec<_>>();
    categories.sort_by_key(|g| std::cmp::Reverse(g.size_bytes));
    Ok(SpaceAnalysisResult {
        root: root.display().to_string(),
        total_scanned_bytes: totals.bytes,
        total_files: totals.files,
        elapsed_ms: started.elapsed().as_millis() as u64,
        truncated: limited,
        cancelled: cancelled || cancel.load(Ordering::Relaxed),
        skipped,
        linked,
        hardlinks,
        logical: reader.logical,
        categories,
        directories: dirs,
        largest_files: largest,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!("wd_space_{}", uuid::Uuid::new_v4()));
            fs::create_dir(&p).unwrap();
            Self(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn categories_are_exclusive_and_never_cleanup_rules() {
        let tmp = Fixture::new();
        let root = tmp.path();
        let put = |rel: &str| {
            let path = root.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, vec![0xab; 4096]).unwrap();
        };
        for item in [
            "sample/Cargo.toml",
            "sample/target/debug/app.exe",
            "nonproject/target/important.docx",
            "Games/Example/teaser.mp4",
            "Videos/demo.mp4",
            "sample/_cacache/data",
            "Images/a.vhdx",
            "chat/xwechat_files/image.jpg",
        ] {
            put(item);
        }
        fs::hard_link(root.join("Videos/demo.mp4"), root.join("Videos/demo2.mp4")).unwrap();
        let result = scan(root, &AtomicBool::new(false), |_| true).unwrap();
        assert_eq!(
            result.categories.iter().map(|c| c.size_bytes).sum::<u64>(),
            result.total_scanned_bytes
        );
        assert_eq!(
            result.directories.iter().map(|c| c.size_bytes).sum::<u64>(),
            result.total_scanned_bytes
        );
        assert_ne!(
            result
                .largest_files
                .iter()
                .find(|e| e.name == "important.docx")
                .unwrap()
                .category,
            Kind::Builds
        );
        for group in [
            Kind::Builds,
            Kind::Packages,
            Kind::Media,
            Kind::Games,
            Kind::Chats,
            Kind::Virtual,
        ] {
            assert!(
                result.categories.iter().any(|c| c.category == group),
                "{group:?}"
            );
        }
        #[cfg(windows)]
        if !result.logical {
            assert_eq!(result.hardlinks, 1);
            assert_eq!(result.total_files, 8);
        }
        assert!(!result.cancelled && !result.truncated);
    }
    #[test]
    fn recognize_mixed_workloads_without_assuming_a_specific_user_or_drive() {
        let ctx = Context::default();
        for (name, expected) in [
            ("accounts.xlsx", Kind::Personal),
            ("slides.PPTX", Kind::Personal),
            ("photo.NEF", Kind::Media),
            ("rushes.mxf", Kind::Media),
            ("machine.vmdk", Kind::Virtual),
            ("image.iso", Kind::Downloads),
            ("unknown.dat", Kind::Other),
        ] {
            assert_eq!(ctx.file_kind(name.as_ref()), expected, "{name}");
        }
        let root = Fixture::new();
        for (output, manifest) in [
            ("target", "pom.xml"),
            ("build", "build.gradle.kts"),
            (".next", "package.json"),
        ] {
            let path = root.path().join(output);
            assert_ne!(ctx.child(&path, output).kind, Kind::Builds);
            fs::write(root.path().join(manifest), []).unwrap();
            assert_eq!(ctx.child(&path, output).kind, Kind::Builds);
        }
        let library = ctx.child(root.path(), "steamapps");
        assert_eq!(library.file_kind("cutscene.mp4".as_ref()), Kind::Games);
        let chat = ctx.child(root.path(), "xwechat_files");
        assert_eq!(chat.file_kind("slides.pptx".as_ref()), Kind::Chats);
    }

    #[test]
    fn stop_and_invalid_input_do_not_masquerade_as_complete_scans() {
        let tmp = Fixture::new();
        let r = scan(tmp.path(), &AtomicBool::new(true), |_| true).unwrap();
        assert!(r.cancelled && r.total_files == 0);
        for s in [
            "",
            "relative/dir",
            r"C:\Windows\..\Users",
            r"\\server\share",
            r"\\?\C:\",
        ] {
            assert!(entries::local_root(s).is_err(), "{s}");
        }
        let runner = Controller::default();
        assert!(runner.run("", |_| true).is_err());
        assert!(runner.0.lock().is_none());
    }
    #[test]
    #[ignore = "Slow read-only inventory of a local test drive"]
    fn inspect_storage() {
        let drive = std::env::var("SystemDrive").unwrap();
        let r = Controller::default().run(&drive, |_| true).unwrap();
        println!(
            "{} files, {} duplicates, {} skipped, {} links, {} ms, {:.1} GiB",
            r.total_files,
            r.hardlinks,
            r.skipped,
            r.linked,
            r.elapsed_ms,
            r.total_scanned_bytes as f64 / 1073741824.
        );
        for g in r.categories {
            println!(
                "{:?} {:.1} GiB",
                g.category,
                g.size_bytes as f64 / 1073741824.
            );
        }
        assert!(!r.truncated && !r.cancelled && r.total_files > 0);
    }
}
