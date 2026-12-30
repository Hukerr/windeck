//! The elevated worker accepts only these fixed operations. No shell,
//! service identifiers, installer arguments or arbitrary URLs cross IPC.
use super::{
    err,
    machine::{self, Host, SERVICE, UNTRUSTED},
    release::{self, Package, Source},
    Result,
};
use crate::core::{
    error::{AppError, AppResult},
    services, win_util,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    thread::sleep,
    time::Duration,
};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Op {
    Enable,
    Start,
    Stop,
    Automatic,
    Manual,
    Repair,
    Upgrade,
    VirtualHid,
    ViGem,
    Trust,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub op: Op,
    pub source: Option<PathBuf>,
    pub version: Option<String>,
}
impl Op {
    pub(super) fn package(self) -> Option<Package> {
        match self {
            Self::Enable | Self::Upgrade => Some(Package::Sunshine),
            Self::VirtualHid => Some(Package::VirtualHid),
            Self::ViGem => Some(Package::ViGem),
            _ => None,
        }
    }
    pub(super) fn guard(self, h: &Host, r: Option<&release::Release>) -> Result<()> {
        h.common()?;
        if self == Self::Enable {
            return h.can_enable();
        }
        if !h.service_ok || !h.installed || !h.executable {
            return err(UNTRUSTED);
        }
        for p in ["sunshine.exe", r"tools\sunshinesvc.exe"] {
            let path = h.root.join(p);
            machine::plain_path(&path)?;
            if !path.is_file() {
                return err("串流程序不完整，请使用官方安装程序修复。");
            }
        }
        if !matches!(h.service.as_str(), "Running" | "Stopped") {
            return err("服务正在切换状态，请稍后再试。");
        }
        match self {
            Self::Start if h.running() => err("服务已在运行。"),
            Self::Start if !h.ports.is_empty() && h.port == 47989 => {
                err("串流端口正在被其他程序使用。")
            }
            Self::Stop => h.require_free(),
            Self::Repair => {
                h.lan()?;
                if h.upnp || h.custom_cert {
                    return err("发现手动配置的外网或证书选项，请在官方管理页核对设置。");
                }
                if h.running() {
                    h.require_free()?
                }
                Ok(())
            }
            Self::Upgrade => h.can_update(r.ok_or(UNTRUSTED)?),
            Self::VirtualHid | Self::ViGem => {
                if (self == Self::ViGem && h.vigem) || (self == Self::VirtualHid && h.hid) {
                    return err("这个手柄驱动已安装。如需更新，请前往驱动官方页面。");
                }
                if h.running() {
                    h.require_free()?
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

fn service(op: &str, mode: Option<&str>) -> Result<()> {
    services::service_op_direct(SERVICE, op, mode)
        .map(|_| ())
        .map_err(|_| "服务操作失败，请检查服务是否被禁用或由单位策略管理。".into())
}
fn wait_state(target: &str) -> Result<()> {
    for _ in 0..50 {
        if services::query_service_state_native(SERVICE)
            .ok()
            .flatten()
            .as_deref()
            == Some(target)
        {
            return Ok(());
        }
        sleep(Duration::from_millis(260));
    }
    err("服务没有按时响应。请稍后重新检测。")
}
fn ensure_running() -> Result<()> {
    let state = services::query_service_state_native(SERVICE).map_err(|_| UNTRUSTED)?;
    if state.as_deref() == Some("Stopped") {
        if services::query_service_start_mode_reg(SERVICE) == "disabled" {
            service("set_start_mode", Some("manual"))?
        }
        service("start", None)?;
    }
    wait_state("Running")
}

fn limit_rules(root: &Path) -> Result<()> {
    let exe = root.join("sunshine.exe");
    machine::plain_path(&exe)?;
    let path = win_util::ps_quote(exe.to_str().ok_or(UNTRUSTED)?).map_err(|_| UNTRUSTED)?;
    machine::powershell(
        &format!("{}\nEnable-StreamingHome {path}", machine::FIREWALL),
        30,
    )
    .map_err(|_| "无法确认家庭网络规则。请检查 Windows 防火墙策略后重试。".to_string())?;
    Ok(())
}
const RECOVER:&str="升级后无法安全恢复缺失文件。原配置保存在 Program Files 下的 WinDeck-Sunshine-backup 备份目录，未覆盖新文件。";
const BACKUP: &str = "未能完整备份串流配置，已取消更新。";
fn copy_tree(
    src: &Path,
    dst: &Path,
    budget: &mut (u64, u32),
    depth: u8,
    restore: bool,
) -> Result<()> {
    if depth > 8 {
        return err(BACKUP);
    }
    machine::plain_path(src)?;
    machine::plain_path(dst)?;
    if !dst.exists() {
        fs::create_dir(dst).map_err(|_| BACKUP)?;
    }
    for entry in fs::read_dir(src).map_err(|_| BACKUP)? {
        let item = entry.map_err(|_| BACKUP)?;
        let name = item.file_name();
        let s = name.to_string_lossy();
        if s.ends_with(".log") || s.ends_with(".log.old") {
            continue;
        }
        let a = item.path();
        let b = dst.join(name);
        machine::plain_path(&a)?;
        machine::plain_path(&b)?;
        budget.1 = budget.1.checked_sub(1).ok_or(BACKUP)?;
        if a.is_dir() {
            copy_tree(&a, &b, budget, depth + 1, restore)?;
            continue;
        }
        if !a.is_file() {
            return err(BACKUP);
        }
        if restore && b.try_exists().map_err(|_| BACKUP)? {
            continue;
        }
        budget.0 = budget
            .0
            .checked_sub(item.metadata().map_err(|_| BACKUP)?.len())
            .ok_or(BACKUP)?;
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&b)
            .map_err(|_| BACKUP)?;
        std::io::copy(&mut fs::File::open(&a).map_err(|_| BACKUP)?, &mut file)
            .map_err(|_| BACKUP)?;
        file.sync_all().map_err(|_| BACKUP)?;
    }
    Ok(())
}
fn same_tree(src: &Path, saved: &Path, depth: u8) -> Result<bool> {
    if depth > 8 {
        return err(BACKUP);
    }
    machine::plain_path(src)?;
    machine::plain_path(saved)?;
    let names = |dir: &Path| -> Result<std::collections::BTreeSet<std::ffi::OsString>> {
        let mut items = std::collections::BTreeSet::new();
        for entry in fs::read_dir(dir).map_err(|_| BACKUP)? {
            let name = entry.map_err(|_| BACKUP)?.file_name();
            if !name.to_string_lossy().ends_with(".log")
                && !name.to_string_lossy().ends_with(".log.old")
            {
                items.insert(name);
            }
            if items.len() > 2000 {
                return err(BACKUP);
            }
        }
        Ok(items)
    };
    let entries = names(src)?;
    if entries != names(saved)? {
        return Ok(false);
    }
    for name in entries {
        let path = src.join(&name);
        let copy = saved.join(&name);
        machine::plain_path(&path)?;
        machine::plain_path(&copy)?;
        if path.is_dir() {
            if !same_tree(&path, &copy, depth + 1)? {
                return Ok(false);
            }
        } else if !path.is_file()
            || !copy.is_file()
            || fs::metadata(&path).map_err(|_| BACKUP)?.len()
                != fs::metadata(&copy).map_err(|_| BACKUP)?.len()
            || crate::core::updater::sha256_file_hex(&path).map_err(|_| BACKUP)?
                != crate::core::updater::sha256_file_hex(&copy).map_err(|_| BACKUP)?
        {
            return Ok(false);
        }
    }
    Ok(true)
}
fn backup(root: &Path) -> Result<PathBuf> {
    let b = root
        .parent()
        .ok_or(BACKUP)?
        .join(format!("WinDeck-Sunshine-backup-{}", uuid::Uuid::new_v4()));
    let path = win_util::ps_quote(b.to_str().ok_or(BACKUP)?).map_err(|_| BACKUP)?;
    // Before copying any files, restrict this new directory to SYSTEM and administrators.
    machine::powershell(&format!(r#"
        $acl = New-Object System.Security.AccessControl.DirectorySecurity
        $acl.SetAccessRuleProtection($true,$false)
        foreach($sid in 'S-1-5-18','S-1-5-32-544') {{
            $id = New-Object System.Security.Principal.SecurityIdentifier($sid)
            $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($id,'FullControl','ContainerInherit, ObjectInherit','None','Allow'))
        }}
        if ([IO.Directory]::Exists({path})) {{throw 'exists'}}
        [void][IO.Directory]::CreateDirectory({path},$acl)
    "#),12).map_err(|_|BACKUP)?;
    copy_tree(&root.join("config"), &b, &mut (128 << 20, 2000), 0, false)?;
    Ok(b)
}
fn run_package(path: &Path, op: Op) -> Result<bool> {
    let mut cmd = if op == Op::ViGem {
        // Archived, user-selected driver. Leave the vendor agreement/UI intact.
        Command::new(path)
    } else {
        let mut c = Command::new(machine::system_file("msiexec.exe")?);
        c.arg("/i").arg(path).args(["/qn", "/norestart"]);
        if matches!(op, Op::Enable | Op::Upgrade) {
            // UILevel <= 3 invokes CA_SunshineInstallSilent. Exclude the
            // optional, all-profiles TCP/UDP firewall script at install time.
            c.args([
                "ADDLOCAL=ALL",
                "REMOVE=CM_C_firewall",
                "MSIRESTARTMANAGERCONTROL=Disable",
            ]);
        }
        c
    };
    let code = cmd
        .current_dir(path.parent().ok_or(UNTRUSTED)?)
        .creation_flags(0x08000000)
        .status()
        .ok()
        .and_then(|s| s.code());
    match code {
        Some(0) => Ok(false),
        Some(3010 | 1641) => Ok(true),
        Some(1602) => err("已取消安装。"),
        Some(1618) => err("Windows 正在安装其他软件，请稍后重试。"),
        _ => err("安装未完成。请重新检测后再试，已有配置不会被重置。"),
    }
}
const DEFAULT_CONFIG: &str = concat!(
    "origin_web_ui_allowed = pc\nupnp = disabled\ngamepad_driver = all\n",
    "dd_configuration_option = disabled\ninstall_steam_audio_drivers = disabled\n",
);
const DESKTOP_ONLY: &str = r#"{"env":{},"apps":[{"name":"Desktop","image-path":"desktop.png"}]}"#;

fn prepare_default(root: &Path, steam: bool) -> Result<()> {
    if root.try_exists().unwrap_or(true) {
        return err(UNTRUSTED);
    }
    fs::create_dir(root).map_err(|_| UNTRUSTED)?;
    let result = write_seed(root, steam);
    if result.is_err() {
        cleanup_seed(root, steam)
    }
    result
}
fn write_seed(root: &Path, steam: bool) -> Result<()> {
    let config = root.join("config");
    fs::create_dir(&config).map_err(|_| UNTRUSTED)?;
    let write = |name: &str, data: &[u8]| -> Result<()> {
        let file = config.join(name);
        machine::plain_path(&file)?;
        let mut target = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(file)
            .map_err(|_| UNTRUSTED)?;
        target.write_all(data).map_err(|_| UNTRUSTED.into())
    };
    write("sunshine.conf", DEFAULT_CONFIG.as_bytes())?;
    if !steam {
        // On a new PC the upstream template advertises Steam even when absent.
        write("apps.json", DESKTOP_ONLY.as_bytes())?;
    }
    Ok(())
}
fn do_install(job: Job, package: Package, h: Host) -> Result<bool> {
    let r = if package == Package::Sunshine {
        Some(release::latest()?)
    } else {
        None
    };
    if r.as_ref().map(|x| &x.version) != job.version.as_ref() {
        return err("官方版本已变化，请重新检查更新。");
    }
    let source = Source::new(package, r.as_ref())?;
    let (stage, _read_lock) = source.secure_copy(
        job.source.as_deref().ok_or(UNTRUSTED)?,
        h.root.parent().ok_or(UNTRUSTED)?,
    )?;
    let now = machine::inspect()?;
    if h.root != now.root {
        return err(UNTRUSTED);
    }
    let op = job.op;
    op.guard(&now, r.as_ref())?;
    if package != Package::Sunshine {
        return run_package(&stage.0, op);
    }
    let root = &now.root;
    let saved = if op == Op::Upgrade {
        let b = backup(root)?;
        // Recheck after potential UAC, network, staging and backup delays.
        now.require_free()?;
        service("stop", None)?;
        wait_state("Stopped")?;
        // Close the backup race. If a device paired or a setting changed while
        // copying, restore service without touching the updated configuration.
        if !same_tree(&root.join("config"), &b, 0).unwrap_or(false) {
            let _ = ensure_running();
            return err("备份期间配置有变动，已取消升级。请刷新后再试。");
        }
        Some(b)
    } else {
        prepare_default(root, now.steam)?;
        None
    };
    let installed = run_package(&stage.0, op);
    if let Some(ref b) = saved {
        // The official MSI preserves config. Recover only missing files;
        // never overwrite a newer authorisation or user edit.
        if !root.exists() {
            return err("升级中断，原设置保留在 Program Files 下的 WinDeck-Sunshine-backup 备份目录。请使用官方安装程序修复。");
        }
        let config = root.join("config");
        if !same_tree(&config, b, 0).unwrap_or(false) {
            // Do not recreate private keys in an unprotected folder. Require
            // the installer's credential directory and its restricted ACL.
            let cert = config.join("credentials");
            if !cert.is_dir() || machine::plain_path(&cert).is_err() {
                return err(RECOVER);
            }
            let target = win_util::ps_quote(cert.to_str().ok_or(RECOVER)?).map_err(|_| RECOVER)?;
            let script = format!(
                r#"
                $acl=Get-Acl -LiteralPath {target}
                if (!$acl.AreAccessRulesProtected) {{throw 'acl'}}
                foreach($r in $acl.GetAccessRules($true,$true,[Security.Principal.SecurityIdentifier])) {{
                    if ($r.AccessControlType -eq 'Allow' -and $r.InheritanceFlags -ne 'None' -and $r.IdentityReference.Value -notin 'S-1-5-18','S-1-5-32-544') {{throw 'acl'}}
                }}"#
            );
            machine::powershell(&script, 10).map_err(|_| RECOVER)?;
            copy_tree(b, &config, &mut (128 << 20, 2000), 0, true).map_err(|_| RECOVER)?;
        }
        if installed.is_err() && root.join("sunshine.exe").is_file() {
            let mode = if now.delayed {
                "delayed"
            } else if now.automatic {
                "auto"
            } else {
                "manual"
            };
            let _ = service("set_start_mode", Some(mode));
            let _ = ensure_running();
        }
    } else if installed.is_err() && !root.join("sunshine.exe").exists() {
        // Only remove our untouched first-run defaults, never a directory tree.
        cleanup_seed(root, now.steam);
    }
    let reboot = installed?;
    if reboot {
        return Ok(true);
    }
    let current = machine::inspect()?;
    if current.root != *root
        || !current.registered
        || !current.service_ok
        || current.apollo
        || current.foreign
        || current.version.trim_start_matches('v') != job.version.as_deref().unwrap_or_default()
    {
        return err(
            "安装器已退出，但未检测到对应版本的完整服务。请重新检测或使用官方安装程序修复。",
        );
    }
    if !current.managed {
        fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(root.join(".windeck-home"))
            .and_then(|mut f| f.write_all(b"home-v1"))
            .map_err(|_| UNTRUSTED)?;
    }
    let mode = if saved.is_none() {
        "auto"
    } else if now.delayed {
        "delayed"
    } else if now.automatic {
        "auto"
    } else {
        "manual"
    };
    service("set_start_mode", Some(mode))?;
    ensure_running()?;
    limit_rules(root)?;
    Ok(false)
}
fn cleanup_seed(root: &Path, steam: bool) {
    let d = root.join("config");
    if machine::plain_path(&d).is_err() {
        return;
    }
    let mut files = vec![("sunshine.conf", DEFAULT_CONFIG)];
    if !steam {
        files.push(("apps.json", DESKTOP_ONLY));
    }
    for (file, text) in files {
        let p = d.join(file);
        if machine::plain_path(&p).is_ok() && fs::read_to_string(&p).as_deref().ok() == Some(text) {
            let _ = fs::remove_file(p);
        }
    }
    let _ = fs::remove_dir(d);
    let _ = fs::remove_dir(root);
}
fn execute(job: Job) -> Result<bool> {
    let h = machine::inspect()?;
    h.common()?;
    if let Some(pkg) = job.op.package() {
        return do_install(job, pkg, h);
    }
    job.op.guard(&h, None)?;
    match job.op {
        Op::Trust => {}
        Op::Start => ensure_running()?,
        Op::Stop => {
            service("stop", None)?;
            wait_state("Stopped")?
        }
        Op::Automatic | Op::Manual => service(
            "set_start_mode",
            Some(if job.op == Op::Automatic {
                "auto"
            } else {
                "manual"
            }),
        )?,
        Op::Repair => {
            limit_rules(&h.root)?;
            ensure_running()?
        }
        _ => return err(UNTRUSTED),
    }
    Ok(false)
}
pub(crate) fn dispatch(job: Job) -> AppResult<Value> {
    if !crate::core::system_info::is_current_process_elevated() {
        return Err(AppError::ElevationRequired("需要 Windows 授权。".into()));
    }
    let op = job.op;
    let reboot = execute(job).map_err(AppError::System)?;
    // Sunshine's migration script keeps credentials/ readable by administrators only.
    // Return just the public certificate fingerprint over the authenticated pipe.
    let mut identity = None;
    if matches!(
        op,
        Op::Trust | Op::Enable | Op::Upgrade | Op::Start | Op::Repair
    ) && !reboot
    {
        if let Ok(host) = machine::inspect() {
            for _ in 0..20 {
                if let Ok(digest) = super::local::Client::read_pin(&host) {
                    identity = Some(digest);
                    break;
                }
                sleep(Duration::from_millis(250));
            }
        }
    }
    Ok(json!({"reboot":reboot,"identity":identity}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn isolated_setup_retains_existing_host_and_recovers_only_missing_files() {
        let temp = std::env::temp_dir().join(format!("WinDeck-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&temp).unwrap();
        let root = temp.join("Sunshine");
        prepare_default(&root, false).unwrap();
        let config = root.join("config");
        let apps = config.join("apps.json");
        let text = fs::read_to_string(config.join("sunshine.conf")).unwrap();
        let mut h = Host::default();
        machine::configure(&mut h, &text);
        assert!(
            h.config && !h.upnp && h.web_scope == "pc" && h.pad_policy == "all" && !h.custom_cert
        );
        assert!(text.contains("install_steam_audio_drivers = disabled"));
        assert!(text.contains("dd_configuration_option = disabled"));
        assert!(prepare_default(&root, true).is_err());
        let before = fs::read(&apps).unwrap();
        assert_eq!(before, DESKTOP_ONLY.as_bytes());
        fs::write(config.join("sunshine_state.json"), b"pairings").unwrap();
        fs::write(config.join("sunshine.log"), b"ignored").unwrap();
        let saved = temp.join("backup");
        copy_tree(&config, &saved, &mut (8192, 10), 0, false).unwrap();
        assert!(!saved.join("sunshine.log").exists());
        assert!(same_tree(&config, &saved, 0).unwrap());
        fs::write(config.join("sunshine_state.json"), b"new pairings").unwrap();
        assert!(!same_tree(&config, &saved, 0).unwrap());
        fs::remove_file(&apps).unwrap();
        copy_tree(&saved, &config, &mut (8192, 10), 0, true).unwrap();
        assert_eq!(fs::read(&apps).unwrap(), before);
        assert_eq!(
            fs::read(config.join("sunshine_state.json")).unwrap(),
            b"new pairings"
        );
        let untouched = temp.join("new-host");
        prepare_default(&untouched, true).unwrap();
        assert!(!untouched.join("config").join("apps.json").exists());
        cleanup_seed(&untouched, true);
        assert!(!untouched.exists());
        fs::remove_dir_all(temp).unwrap();
    }
}
