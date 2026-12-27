//! Read-only, bounded inspection of local Java installations. A path from the
//! environment, registry or Downloads is never an instruction to run a program.
use std::{
    collections::HashSet,
    env,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};

use serde::Serialize;
use tauri::{Manager, WebviewWindow};
use windows::{
    core::PCWSTR,
    Win32::{
        Storage::FileSystem::GetDiskFreeSpaceExW,
        System::SystemInformation::{
            GetNativeSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX,
            PROCESSOR_ARCHITECTURE_ARM64, SYSTEM_INFO,
        },
    },
};

use crate::core::{
    hardware::space::{local_root, skip_attr},
    system_info,
    types::RegHive,
    win_util::{self, reg},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Arch {
    X86,
    X64,
    Arm64,
}

fn native_arch() -> Arch {
    let mut info = SYSTEM_INFO::default();
    unsafe { GetNativeSystemInfo(&mut info) };
    if unsafe { info.Anonymous.Anonymous.wProcessorArchitecture } == PROCESSOR_ARCHITECTURE_ARM64 {
        Arch::Arm64
    } else {
        Arch::X64 // WinDeck ships as x64, including on Windows on ARM.
    }
}

pub(super) fn java_download_page() -> &'static str {
    match native_arch() {
        Arch::Arm64 => "https://adoptium.net/temurin/releases/?os=windows&arch=aarch64&version=25",
        _ => "https://adoptium.net/temurin/releases/?os=windows&arch=x64&version=25",
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Runtime {
    path: PathBuf,
    arch: Arch,
    version: Option<String>,
    major: Option<u16>,
    // HMCL on Windows starts javaw. A game can also use a console-only runtime.
    gui: bool,
    pinned: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Environment {
    windows: String,
    arch: Arch,
    memory: Option<u64>,
    download_free: Option<u64>,
    exclamation_in_path: bool,
    has_override: bool,
    runtimes: Vec<Runtime>,
}

fn local_dir(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    local_root(path.to_str()?).ok()
}

// The parent of each file has already passed local_dir, including every ancestor.
fn regular(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.is_file() && !skip_attr(m.file_attributes()))
}

fn executable_arch(path: &Path) -> Option<Arch> {
    if !regular(path) {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let mut dos = [0; 64];
    file.read_exact(&mut dos).ok()?;
    let offset = u32::from_le_bytes(dos[60..].try_into().ok()?);
    if &dos[..2] != b"MZ" || !(64..=4096).contains(&offset) {
        return None;
    }
    file.seek(SeekFrom::Start(offset.into())).ok()?;
    let mut pe = [0; 26];
    file.read_exact(&mut pe).ok()?;
    if &pe[..4] != b"PE\0\0" {
        return None;
    }
    match (
        u16::from_le_bytes([pe[4], pe[5]]),
        u16::from_le_bytes([pe[24], pe[25]]),
    ) {
        (0x8664, 0x20b) => Some(Arch::X64),
        (0xaa64, 0x20b) => Some(Arch::Arm64),
        (0x14c, 0x10b) => Some(Arch::X86),
        _ => None,
    }
}

fn version_info(text: &str) -> Option<(String, u16)> {
    let value = text.trim().trim_matches('"');
    if value.len() > 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b))
    {
        return None;
    }
    let major = value
        .strip_prefix("1.")
        .unwrap_or(value)
        .split(['.', '_', '-', '+'])
        .next()?
        .parse()
        .ok()?;
    (2..=99).contains(&major).then(|| (value.to_owned(), major))
}

fn release_version(home: &Path) -> Option<(String, u16)> {
    let path = home.join("release");
    if !regular(&path) {
        return None;
    }
    let mut data = String::new();
    File::open(path)
        .ok()?
        .take(64 * 1024)
        .read_to_string(&mut data)
        .ok()?;
    data.lines()
        .find_map(|line| version_info(line.trim().strip_prefix("JAVA_VERSION=")?))
}

fn inspect_home(home: &Path, pinned: bool) -> Option<Runtime> {
    let bin = local_dir(&home.join("bin"))?;
    let mut path = bin.join("javaw.exe");
    let gui_arch = executable_arch(&path);
    let arch = gui_arch.or_else(|| {
        path = bin.join("java.exe");
        executable_arch(&path)
    })?;
    // PATH can point to an installer shim, an unrelated executable or a removed JDK.
    // Resolve an actual VM before reporting a runtime, including the old JDK 8 layout.
    let vm_home = [home.to_path_buf(), home.join("jre")]
        .into_iter()
        .find(|root| {
            ["server", "client", "default"].iter().any(|vm| {
                local_dir(&root.join("bin").join(vm))
                    .is_some_and(|p| executable_arch(&p.join("jvm.dll")) == Some(arch))
            })
        })?;
    let version = release_version(home)
        .or_else(|| release_version(&vm_home))
        .or_else(|| version_info(&win_util::read_exe_version_info(path.to_str()?).file_version?));
    Some(Runtime {
        path,
        arch,
        major: version.as_ref().map(|v| v.1),
        version: version.map(|v| v.0),
        gui: gui_arch.is_some(),
        pinned,
    })
}

#[derive(Default)]
struct Inventory {
    seen: HashSet<String>,
    runtimes: Vec<Runtime>,
}

impl Inventory {
    fn add(&mut self, path: &Path, pinned: bool) {
        if self.seen.len() >= 512 || self.runtimes.len() >= 48 {
            return;
        }
        let Ok(path) = win_util::canonical_safe_path(&path.to_string_lossy(), false) else {
            return;
        };
        if !self.seen.insert(path.to_string_lossy().to_lowercase()) {
            return;
        }
        if let Some(runtime) = inspect_home(&path, pinned) {
            self.runtimes.push(runtime);
        }
    }

    // Only enumerate known vendor roots. The official launcher stores its JVMs
    // as runtime/<component>/<platform>/<component>/bin, not directly in PATH.
    fn children(&mut self, root: &Path, mojang: bool) {
        let Some(dir) = local_dir(root) else { return };
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.take(64).flatten() {
            if !entry.file_type().is_ok_and(|ty| ty.is_dir()) {
                continue;
            }
            if mojang {
                let component = entry.file_name();
                let name = component.to_string_lossy();
                if !name.starts_with("java-runtime-") && name != "jre-legacy" {
                    continue;
                }
                for platform in ["windows-x64", "windows-arm64", "windows-x86"] {
                    self.add(&entry.path().join(platform).join(&component), false);
                }
            } else {
                self.add(&entry.path(), false);
            }
        }
    }

    fn managed(&mut self, root: &Path) {
        let java = root.join(r".hmcl\java");
        for platform in [
            "windows-x86_64",
            "windows-x64",
            "windows-arm64",
            "windows-x86",
        ] {
            self.children(&java.join(platform), false);
        }
        self.children(&java, false);
        self.children(&root.join(r".minecraft\runtime"), true);
    }

    fn registry(&mut self) {
        for hive in [RegHive::Hklm, RegHive::Hkcu] {
            for wow in [false, true] {
                for kind in [
                    "JDK",
                    "JRE",
                    "Java Development Kit",
                    "Java Runtime Environment",
                ] {
                    let key = format!(r"SOFTWARE\JavaSoft\{kind}");
                    for name in reg::enum_subkeys(hive, &key, wow).into_iter().take(32) {
                        if let Some((path, _)) =
                            reg::read_string(hive, &format!(r"{key}\{name}"), "JavaHome", wow)
                        {
                            self.add(Path::new(&win_util::expand_env_vars(&path)), false);
                        }
                    }
                }
            }
        }
    }
}

fn env_path(key: &str) -> Option<PathBuf> {
    let value = env::var(key).ok()?;
    let path = value.trim().trim_matches('"');
    (!path.is_empty()).then(|| PathBuf::from(win_util::expand_env_vars(path)))
}

fn inventory(downloads: Option<&Path>, pinned: Option<&Path>) -> Vec<Runtime> {
    let mut found = Inventory::default();
    if let Some(home) = pinned {
        found.add(home, true);
    }
    if let Some(path) = env_path("JAVA_HOME") {
        found.add(&path, false);
    }
    if let Some(dir) = downloads {
        for jre in ["jre-x64", "jre-arm64", "jre-x86"] {
            found.add(&dir.join(jre), false);
        }
        found.managed(dir);
    }
    if let Some(roaming) = env_path("APPDATA") {
        found.managed(&roaming);
    }
    found.registry();
    let local = env_path("LOCALAPPDATA");
    for base in [
        env_path("ProgramFiles"),
        env_path("ProgramFiles(x86)"),
        local.as_ref().map(|d| d.join("Programs")),
    ]
    .into_iter()
    .flatten()
    {
        for vendor in [
            "Java",
            "Eclipse Adoptium",
            "AdoptOpenJDK",
            "Microsoft",
            "Zulu",
            "Amazon Corretto",
            "BellSoft",
            "Semeru",
            "OpenJDK",
            "LibericaJDK",
            "GraalVM",
            "SapMachine",
            "Dragonwell",
        ] {
            found.children(&base.join(vendor), false);
        }
        found.children(&base.join(r"Minecraft Launcher\runtime"), true);
    }
    if let Some(dir) = local {
        found.children(
            &dir.join(r"Packages\Microsoft.4297127D64EC6_8wekyb3d8bbwe\LocalCache\Local\runtime"),
            true,
        );
    }
    if let Some(dir) = env_path("USERPROFILE") {
        found.children(&dir.join(".jdks"), false);
    }
    if let Some(path) = env::var_os("PATH") {
        for bin in env::split_paths(&path).take(192) {
            if bin
                .file_name()
                .is_some_and(|s| s.eq_ignore_ascii_case("bin"))
            {
                if let Some(home) = bin.parent() {
                    found.add(home, false);
                }
            }
        }
    }
    found.runtimes
}

fn available_bytes(path: &Path) -> Option<u64> {
    let path = win_util::to_wide(path.to_str()?);
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(PCWSTR(path.as_ptr()), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

fn inspect(downloads: Option<PathBuf>) -> Environment {
    let (_, windows, _, _, _, _, _) = system_info::os_and_hardware();
    let mut memory = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    let total = unsafe { GlobalMemoryStatusEx(&mut memory) }
        .ok()
        .map(|_| memory.ullTotalPhys);
    let pinned = env_path("HMCL_JAVA_HOME");
    let downloads = downloads.as_deref().and_then(local_dir);
    Environment {
        windows,
        arch: native_arch(),
        memory: total,
        download_free: downloads.as_deref().and_then(available_bytes),
        exclamation_in_path: downloads
            .as_ref()
            .is_some_and(|p| p.to_string_lossy().contains('!')),
        has_override: pinned.is_some(),
        runtimes: inventory(downloads.as_deref(), pinned.as_deref()),
    }
}

#[tauri::command]
pub(crate) async fn inspect_hmcl_environment(window: WebviewWindow) -> Result<Environment, ()> {
    if window.label() != crate::tray::MAIN_WINDOW_LABEL {
        return Err(());
    }
    let downloads = window.path().download_dir().ok();
    tauri::async_runtime::spawn_blocking(move || inspect(downloads))
        .await
        .map_err(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::hmcl::tests::Temp;

    // Header-only fixtures. Reading the inventory never depends on starting Java.
    fn binary(path: &Path, arch: Arch) {
        let mut data = [0u8; 100];
        data[..2].copy_from_slice(b"MZ");
        data[60] = 64;
        data[64..68].copy_from_slice(b"PE\0\0");
        let machine: u16 = match arch {
            Arch::X64 => 0x8664,
            Arch::Arm64 => 0xaa64,
            Arch::X86 => 0x14c,
        };
        data[68..70].copy_from_slice(&machine.to_le_bytes());
        data[88..90].copy_from_slice(
            &(if arch == Arch::X86 {
                0x10bu16
            } else {
                0x20bu16
            })
            .to_le_bytes(),
        );
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }

    fn sample(home: &Path, version: &str, arch: Arch) {
        binary(&home.join(r"bin\javaw.exe"), arch);
        binary(&home.join(r"bin\server\jvm.dll"), arch);
        fs::write(
            home.join("release"),
            format!("OS_NAME=\"Windows\"\r\nJAVA_VERSION=\"{version}\"\r\n"),
        )
        .unwrap();
    }

    #[test]
    fn version_fields_cover_legacy_modern_and_invalid_data() {
        for (raw, major) in [
            ("1.8.0_462", 8),
            ("8.0.4510.10", 8),
            ("17.0.15+6", 17),
            ("21-ea", 21),
            ("25", 25),
        ] {
            assert_eq!(version_info(raw).unwrap().1, major);
        }
        for raw in [
            "", "nothing", "9999", "0", "2026", "1.x", "21\n21", "17 /run",
        ] {
            assert!(version_info(raw).is_none());
        }
    }

    #[test]
    fn shared_java_copies_are_deduplicated_and_override_is_kept() {
        let dir = Temp::new();
        let old = dir.0.join("8");
        let current = dir.0.join("21");
        sample(&old, "1.8.0_421", Arch::X86);
        sample(&current, "21.0.7", Arch::X64);
        let mut scan = Inventory::default();
        scan.add(&old, true);
        scan.children(&dir.0, false);
        scan.add(&current, false);
        assert_eq!(scan.runtimes.len(), 2);
        assert!(scan.runtimes[0].pinned);
        assert_eq!(scan.runtimes[0].arch, Arch::X86);
        assert_eq!(scan.runtimes[0].major, Some(8));
        assert_eq!(scan.runtimes[1].major, Some(21));
    }

    #[test]
    fn launcher_managed_locations_and_console_only_jdk_are_distinct() {
        let dir = Temp::new();
        let hmcl = dir.0.join(r".hmcl\java\windows-x86_64\jdk-25");
        let mojang = dir
            .0
            .join(r".minecraft\runtime\java-runtime-delta\windows-x64\java-runtime-delta");
        sample(&hmcl, "25.0.1", Arch::Arm64);
        sample(&mojang, "21.0.6", Arch::X64);
        fs::rename(mojang.join(r"bin\javaw.exe"), mojang.join(r"bin\java.exe")).unwrap();
        let mut scan = Inventory::default();
        scan.managed(&dir.0);
        assert_eq!(scan.runtimes.len(), 2);
        assert!(scan.runtimes[0].gui);
        assert_eq!(scan.runtimes[0].arch, Arch::Arm64);
        assert!(!scan.runtimes[1].gui);
        assert_eq!(scan.runtimes[1].major, Some(21));
    }

    #[test]
    fn skips_shims_and_invalid_paths_and_does_not_guess_versions() {
        let dir = Temp::new();
        let root = &dir.0;
        for path in [
            r"\\server\share",
            r"\\?\C:\java",
            r"C:\..\bin",
            r"PATH",
            r".\bin",
        ] {
            assert!(local_dir(Path::new(path)).is_none());
        }
        binary(&root.join(r"bin\java.exe"), Arch::X64);
        assert!(inspect_home(root, false).is_none());
        binary(&root.join(r"bin\server\jvm.dll"), Arch::X86);
        assert!(inspect_home(root, false).is_none());
        binary(&root.join(r"jre\bin\server\jvm.dll"), Arch::X64);
        assert!(inspect_home(root, false).unwrap().major.is_none());
        fs::write(root.join("release"), r#"JAVA_VERSION="1.8.0_422""#).unwrap();
        assert_eq!(inspect_home(root, false).unwrap().major, Some(8));
    }

    #[test]
    #[ignore = "read-only inspection of local Java and system metadata"]
    fn local_inventory() {
        let start = std::time::Instant::now();
        let report = inspect(env_path("USERPROFILE").map(|dir| dir.join("Downloads")));
        assert!(report.memory.is_some_and(|m| m > 0));
        assert!(!report.windows.is_empty());
        eprintln!("HMCL {arch:?}, memory available={ram}, Downloads checked={downloads}, Java metadata={versions:?} ({t:?})",
            arch=report.arch,ram=report.memory.is_some(),downloads=report.download_free.is_some(),
            versions=report.runtimes.iter().map(|r| (r.major, r.arch)).collect::<Vec<_>>(),t=start.elapsed());
    }
}
