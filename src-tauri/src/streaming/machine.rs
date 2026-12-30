//! The same inventory is taken in the UI process and just before each
//! privileged operation. Neither the installation root nor a service name
//! can be supplied by the webview.
use super::{err, local, release, Result};
use crate::core::{services, win_util};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Component, Path, PathBuf},
    time::Duration,
};

pub(super) const SERVICE: &str = "SunshineService";
pub(super) const FIREWALL: &str = include_str!("firewall.ps1");
pub(super) const UNTRUSTED: &str =
    "当前安装位置或服务与官方安装不一致。请在原安装程序或管理页面中处理，WinDeck 不会接管。";
pub(super) const BUSY: &str = "电脑可能正在串流或有游戏尚未退出。请先在掌机里结束游戏，再重试。";
pub(super) const UNSURE: &str = "暂时无法确认串流空闲，为保护游戏进度已停止这次操作。请稍后重试。";

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Host {
    pub root: PathBuf,
    pub standard: bool,
    pub installed: bool,
    pub executable: bool,
    pub version: String,
    pub apollo: bool,
    pub foreign: bool,
    pub registered: bool,
    pub service_ok: bool,
    pub steam: bool,
    pub computer: String,
    pub gpus: Vec<String>,
    pub screens: u32,
    pub audio: bool,
    pub connected: bool,
    pub private_lan: bool,
    pub firewall: String,
    pub vigem: bool,
    pub hid: bool,
    pub addresses: Vec<String>,
    pub residue: bool,
    pub ports: Vec<u16>,
    pub ports_known: bool,
    pub supported: bool,
    pub port: u16,
    pub service: String,
    pub automatic: bool,
    #[serde(skip)]
    pub delayed: bool,
    pub config: bool,
    pub managed: bool,
    pub encoder: String,
    pub discovery: String,
    pub configured_encoder: String,
    pub upnp: bool,
    pub web_scope: String,
    pub pad_policy: String,
    pub pad_disabled: bool,
    pub custom_cert: bool,
    pub external_state: bool,
    pub error_hint: String,
}
pub(super) fn plain_path(path: &Path) -> Result<()> {
    let s = path.to_str().ok_or(UNTRUSTED)?;
    if !path.is_absolute()
        || !matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)))
        || s[2..].contains(':')
        || s.contains('/')
        || s.split('\\').any(|n| n.ends_with(['.', ' ']))
        || path.ancestors().any(win_util::is_reparse_point_or_symlink)
    {
        return err(UNTRUSTED);
    }
    Ok(())
}
pub(super) fn system_file(name: &str) -> Result<PathBuf> {
    let mut wide = [0u16; 512];
    let n =
        unsafe { windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut wide)) }
            as usize;
    if n == 0 || n >= wide.len() {
        return err("无法定位 Windows 系统目录。");
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&wide[..n])).join(name))
}
pub(super) fn powershell(script: &str, seconds: u64) -> Result<String> {
    let shell = system_file(r"WindowsPowerShell\v1.0\powershell.exe")?;
    let wrapped = format!(
        r#"$env:PSModulePath="$PSHOME\Modules";$OutputEncoding=[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false);$ErrorActionPreference='Stop';{}"#,
        script
    );
    let out = win_util::run_hidden_utf8_timeout(
        shell.to_str().ok_or(UNTRUSTED)?,
        &[
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &wrapped,
        ],
        Duration::from_secs(seconds),
    )
    .map_err(|_| "系统检测超时，请稍后重试。".to_string())?;
    if out.code != 0 {
        return err("Windows 未能完成此项操作，请检查系统权限和安全策略。");
    }
    Ok(out.stdout)
}
fn read_tail(path: &Path, cap: u64) -> Option<String> {
    plain_path(path).ok()?;
    let mut f = fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    if len > cap {
        f.seek(SeekFrom::Start(len - cap)).ok()?;
    }
    let mut data = Vec::new();
    f.take(cap).read_to_end(&mut data).ok()?;
    Some(String::from_utf8_lossy(&data).into_owned())
}
fn summarize_log(host: &mut Host, log: &str) {
    for line in log.lines() {
        if line.contains("Sunshine version:") {
            host.encoder.clear();
            host.error_hint.clear();
            host.discovery.clear()
        }
        if line.contains("Registered Sunshine mDNS service") {
            host.discovery = "ready".into()
        } else if line.contains("Unable to register Sunshine mDNS service")
            || line.contains("mDNS service not available")
        {
            host.discovery = "failed".into()
        }
        if let Some((_, encoder)) = line.split_once("Found H.264 encoder: ") {
            let name = encoder.split_whitespace().next().unwrap_or_default();
            if name.len() <= 60 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                host.encoder = name.to_string();
                host.error_hint.clear()
            }
        } else if line.contains("Unable to find display or encoder")
            || line.contains("No working video encoder")
        {
            host.encoder.clear();
            host.error_hint = "未找到可用的屏幕或编码器，请打开显示器并检查显卡驱动。".into()
        } else if line.contains("Failed to bind") || line.contains("Address already in use") {
            host.error_hint = "串流端口被占用，请先退出重复的串流程序。".into()
        }
    }
}
pub(super) fn configure(h: &mut Host, conf: &str) {
    h.config = true;
    for line in conf.trim_start_matches('\u{feff}').lines() {
        let Some((key, v)) = line.split('#').next().unwrap_or("").split_once('=') else {
            continue;
        };
        let v = v.trim();
        match key.trim() {
            "port" => match v.parse::<u16>() {
                Ok(p) if (1029..=65514).contains(&p) => h.port = p,
                _ => h.config = false,
            },
            "cert" => {
                h.custom_cert = !matches!(v, "credentials/cacert.pem" | r"credentials\cacert.pem")
            }
            "file_state" | "credentials_file" | "file_apps" | "pkey" => h.external_state = true,
            "encoder" => h.configured_encoder = v.chars().take(32).collect(),
            "gamepad_driver" => h.pad_policy = v.into(),
            "controller" => h.pad_disabled = matches!(v, "no" | "false" | "0" | "off"),
            "origin_web_ui_allowed" => h.web_scope = v.into(),
            "upnp" => h.upnp = !matches!(v, "no" | "false" | "0" | "off" | "disabled"),
            _ => {}
        }
    }
}
pub(super) fn inspect() -> Result<Host> {
    let output = powershell(&format!("{FIREWALL}\n{}", include_str!("inspect.ps1")), 28)?;
    let mut h: Host = serde_json::from_str(output.trim().trim_start_matches('\u{feff}'))
        .map_err(|_| "无法读取 Windows 设备检测结果。".to_string())?;
    plain_path(&h.root)?;
    h.port = 47989;
    h.web_scope = "lan".into();
    let state = services::query_service_state_native(SERVICE)
        .map_err(|_| "无法查询 Sunshine 服务。".to_string())?;
    h.service = state.unwrap_or_default();
    h.installed |= !h.service.is_empty();
    let mode = services::query_service_start_mode_reg(SERVICE);
    h.automatic = matches!(mode.as_str(), "auto" | "delayed");
    h.delayed = mode == "delayed";
    let dir = h.root.join("config");
    h.residue = !h.installed && h.root.try_exists().unwrap_or(true);
    if h.installed {
        let path = dir.join("sunshine.conf");
        if let Some(conf) = read_tail(&path, 256 * 1024)
            .filter(|_| fs::metadata(&path).is_ok_and(|v| v.len() <= 256 * 1024))
        {
            configure(&mut h, &conf);
        }
        if let Some(log) = read_tail(&dir.join("sunshine.log"), 160 * 1024) {
            summarize_log(&mut h, &log);
        }
        h.managed = h.standard
            && h.registered
            && read_tail(&h.root.join(".windeck-home"), 64).as_deref() == Some("home-v1");
    }
    Ok(h)
}
impl Host {
    pub fn running(&self) -> bool {
        self.service == "Running"
    }
    pub fn control(&self) -> bool {
        self.standard
            && self.service_ok
            && self.executable
            && self.running()
            && !self.foreign
            && !self.apollo
            && self.config
            && !self.custom_cert
    }
    pub fn session(&self) -> local::Session {
        if self.service == "Stopped" || !self.installed {
            return local::Session::Stopped;
        }
        if !self.control() {
            return local::Session::Unknown;
        }
        local::session(self.port)
    }
    pub fn common(&self) -> Result<()> {
        if self.apollo {
            return err("检测到 Apollo，已暂停 Sunshine 操作，以免两个串流服务争用同一台电脑。");
        }
        if self.foreign || (self.installed && !self.standard) {
            return err(UNTRUSTED);
        }
        if !self.supported {
            return err("自动安装需要 Windows 11 x64，请使用官方安装说明。");
        }
        Ok(())
    }
    pub fn can_enable(&self) -> Result<()> {
        self.common()?;
        if self.installed {
            return err("已检测到 Sunshine，请刷新后管理现有服务。");
        }
        if self.root.try_exists().unwrap_or(true) {
            return err(
                "检测到已有 Sunshine 文件。请先用官方安装程序确认安装状态，不会覆盖原配置。",
            );
        }
        self.lan()
    }
    pub fn lan(&self) -> Result<()> {
        if !self.connected || !self.private_lan {
            return err("请连接可信的家庭网络，并在 Windows 中将该网络设为专用。");
        }
        if !self.ports_known || !self.ports.is_empty() || self.port != 47989 {
            return err("标准端口不可用或当前使用自定义端口，请查看检测结果。");
        }
        if !matches!(self.firewall.as_str(), "missing" | "home" | "custom") {
            return err("请先在 Windows 安全中心核对防火墙或现有放行范围，不会修改已有规则。");
        }
        Ok(())
    }
    pub fn can_update(&self, r: &release::Release) -> Result<()> {
        self.common()?;
        if !self.managed
            || !self.service_ok
            || !self.config
            || self.custom_cert
            || self.upnp
            || self.external_state
            || self.root.join(r"scripts\add-firewall-rule.bat").exists()
        {
            return err("此安装由其他方式管理或已自定义。请使用官方安装程序更新，保留原配置。");
        }
        self.lan()?;
        let installed = release::version(&self.version).ok_or(UNTRUSTED)?;
        if release::version(&r.version).is_none_or(|v| v <= installed) {
            return err("本机版本已是最新，或不能确认版本。");
        }
        if !self.running() {
            return err("请先启动串流服务，确认空闲后再更新。");
        }
        self.require_free()
    }
    pub fn require_free(&self) -> Result<()> {
        match self.session() {
            local::Session::Free => Ok(()),
            local::Session::Busy => err(BUSY),
            _ => err(UNSURE),
        }
    }
}
