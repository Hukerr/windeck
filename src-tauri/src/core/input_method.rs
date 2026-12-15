//! Windows input preferences and on-demand checks for the current desktop session.
mod keyboard;
pub use keyboard::{live_state, send_key, switch_profile, InputKey, LiveState};

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPIF_SENDCHANGE, SPI_SETLANGTOGGLE,
};

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::types::{ActionPreview, ActionSpec, RegHive, RiskLevel};
use crate::core::win_util::{self, reg};
use crate::core::{security_extra, services};

const USER_PROFILE: &str = r"Control Panel\International\User Profile";
const OVERRIDE: &str = "InputMethodOverride";
const TOGGLE: &str = r"Keyboard Layout\Toggle";
const WETYPE_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\WeType";
const GET_LANGUAGE_DATA: &str = r#"
$tips = @(foreach ($lang in (Get-WinUserLanguageList)) {
    foreach ($id in $lang.InputMethodTips) {
        [pscustomobject]@{ id = [string]$id; language = [string]$lang.LocalizedName }
    }
})
$bar = Get-WinLanguageBarOption
[pscustomobject]@{
    methods = $tips
    perWindow = $bar.IsLegacySwitchingMode
    legacyBar = $bar.IsLegacyLanguageBar
} | ConvertTo-Json -Depth 4 -Compress
"#;

#[derive(Debug, Serialize, Deserialize)]
struct InputMethod {
    id: String,
    language: String,
    #[serde(default)]
    name: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LanguageData {
    methods: Vec<InputMethod>,
    per_window: bool,
    legacy_bar: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    languages: Option<LanguageData>,
    default_tip: Option<String>,
    shortcuts: Option<Shortcuts>,
    service: Option<InputService>,
    ctfmon: Option<bool>,
    we_type_settings: bool,
    keyboard: keyboard::Options,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InputService {
    name: &'static str,
    state: String,
    disabled: bool,
}

fn run_language_command(script: &str) -> AppResult<String> {
    let result = win_util::run_powershell_utf8_timeout(script, Duration::from_secs(12))?;
    if result.code != 0 {
        return Err(AppError::System(format!(
            "Windows 输入法设置失败：{}",
            result.stderr.trim().chars().take(240).collect::<String>()
        )));
    }
    Ok(result.stdout.trim().to_owned())
}

// Windows input tips use a four-digit LANGID followed by a KLID or two braced GUIDs.
fn valid_tip(id: &str) -> bool {
    let Some((lang, profile)) = id.split_once(':') else {
        return false;
    };
    let hex = |text: &str, size| text.len() == size && text.bytes().all(|b| b.is_ascii_hexdigit());
    if !hex(lang, 4) {
        return false;
    }
    hex(profile, 8)
        || (profile.len() == 76
            && profile.is_ascii()
            && [&profile[..38], &profile[38..]].iter().all(|part| {
                part.starts_with('{') && part.ends_with('}') && uuid::Uuid::try_parse(part).is_ok()
            }))
}

fn method_name(id: &str) -> String {
    let profile = &id[5..];
    let (subkey, key) = if profile.len() == 8 {
        (
            format!(r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts\{profile}"),
            "Layout Text",
        )
    } else {
        let (class, guid) = profile.split_at(38);
        (
            format!(
                r"SOFTWARE\Microsoft\CTF\TIP\{class}\LanguageProfile\0x0000{}\{guid}",
                &id[..4]
            ),
            "Description",
        )
    };
    let Some((name, _)) = reg::read_string(RegHive::Hklm, &subkey, key, false) else {
        return String::new();
    };
    if name.starts_with('@') {
        return win_util::load_indirect_string(&name).unwrap_or_default();
    }
    name
}

fn languages() -> AppResult<LanguageData> {
    let output = run_language_command(GET_LANGUAGE_DATA)?;
    let mut data: LanguageData = serde_json::from_str(&output)
        .map_err(|_| AppError::System("无法解析 Windows 输入法列表".into()))?;
    let mut seen = std::collections::HashSet::new();
    data.methods.retain_mut(|method| {
        method.id.make_ascii_uppercase();
        if !valid_tip(&method.id) || !seen.insert(method.id.clone()) {
            return false;
        }
        method.name = method_name(&method.id);
        true
    });
    Ok(data)
}

// Get-WinDefaultInputMethodOverride throws when an uninstalled TIP is still selected.
// Read the stored value directly so this state stays visible and can be restored.
fn default_tip() -> AppResult<String> {
    let value = reg::read_string_checked(RegHive::Hkcu, USER_PROFILE, OVERRIDE, false)?;
    if value.is_none() && reg::value_exists(RegHive::Hkcu, USER_PROFILE, OVERRIDE, false) {
        return Err(AppError::System(
            "默认输入法设置类型异常，请检查高级键盘设置".into(),
        ));
    }
    let tip = value.map(|v| v.0).unwrap_or_default();
    if !tip.is_empty() && !valid_tip(&tip) {
        return Err(AppError::System(
            "默认输入法标识异常，请检查高级键盘设置".into(),
        ));
    }
    Ok(tip.to_ascii_uppercase())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Shortcuts {
    language: Option<String>,
    layout: Option<String>,
    legacy: Option<String>,
}

impl Shortcuts {
    fn read() -> AppResult<Self> {
        let read = |name| match reg::read_string_checked(RegHive::Hkcu, TOGGLE, name, false)? {
            Some((value, false)) if matches!(value.as_str(), "1" | "2" | "3" | "4") => {
                Ok(Some(value))
            }
            None if !reg::value_exists(RegHive::Hkcu, TOGGLE, name, false) => Ok(None),
            _ => Err(AppError::System(
                "存在自定义切换键，请在高级键盘设置中调整".into(),
            )),
        };
        Ok(Self {
            language: read("Language Hotkey")?,
            layout: read("Layout Hotkey")?,
            legacy: read("Hotkey")?,
        })
    }

    fn check(&self, restoring: bool) -> AppResult<()> {
        let supported = |key: &Option<String>| match key.as_deref() {
            Some("1" | "2" | "3") => true,
            None | Some("4") => restoring,
            _ => false,
        };
        if !supported(&self.language)
            || !supported(&self.legacy)
            || !supported(&self.layout)
            || (!restoring && self.legacy != self.language)
        {
            return Err(AppError::InvalidInput("切换快捷键无效".into()));
        }
        if !restoring && self.language == self.layout && self.language.as_deref() != Some("3") {
            return Err(AppError::InvalidInput(
                "语言和键盘布局需要使用不同的快捷键".into(),
            ));
        }
        Ok(())
    }

    fn write(&self) -> AppResult<()> {
        for (name, key) in [
            ("Language Hotkey", &self.language),
            ("Layout Hotkey", &self.layout),
            ("Hotkey", &self.legacy),
        ] {
            if let Some(value) = key {
                reg::write_string(RegHive::Hkcu, TOGGLE, name, value, false, false)?;
            } else {
                reg::delete_value(RegHive::Hkcu, TOGGLE, name, false)?;
            }
        }
        unsafe { SystemParametersInfoW(SPI_SETLANGTOGGLE, 0, None, SPIF_SENDCHANGE) }
            .map_err(|e| AppError::System(format!("通知 Windows 更新切换快捷键失败：{e}")))
    }
}

fn input_service() -> Option<InputService> {
    for name in ["TextInputManagementService", "TabletInputService"] {
        if let Some(state) = services::query_service_state_native(name).ok()? {
            return Some(InputService {
                name,
                state,
                disabled: services::query_service_start_mode_reg(name) == "disabled",
            });
        }
    }
    None
}

fn ctfmon_running() -> Option<bool> {
    let session = win_util::current_session_id()?;
    let processes = win_util::list_processes_basic(false);
    if processes.is_empty() {
        return None;
    }
    Some(processes.iter().any(|p| {
        p.name.eq_ignore_ascii_case("ctfmon.exe")
            && win_util::process_session_id(p.pid) == Some(session)
    }))
}

fn wetype_settings_exe() -> Option<PathBuf> {
    // Only the machine installation record supplies the path. Never execute a shell command
    // or command-line parameters from the registry.
    for wow32 in [true, false] {
        let Some((icon, _)) = reg::read_string(RegHive::Hklm, WETYPE_KEY, "DisplayIcon", wow32)
        else {
            continue;
        };
        let (Some(path), true) = win_util::extract_target_path(&icon) else {
            continue;
        };
        let exe = PathBuf::from(path).with_file_name("wetype_update.exe");
        if exe.is_absolute() && exe.is_file() {
            return Some(exe);
        }
    }
    None
}

pub fn open_wetype_settings() -> AppResult<()> {
    let exe =
        wetype_settings_exe().ok_or_else(|| AppError::NotFound("微信输入法设置入口".into()))?;
    let cert = security_extra::inspect_file_cert(&exe.to_string_lossy())?;
    if !cert.status.eq_ignore_ascii_case("valid")
        || !cert
            .friendly_publisher
            .eq_ignore_ascii_case("Tencent Technology (Shenzhen) Company Limited")
    {
        return Err(AppError::System(
            "未能验证微信输入法的腾讯签名，请从输入法菜单打开设置".into(),
        ));
    }
    win_util::launch_process_medium_il(&exe, Some("-showsetting"))
}

pub fn snapshot() -> Snapshot {
    Snapshot {
        languages: languages().ok(),
        default_tip: default_tip().ok(),
        shortcuts: Shortcuts::read().ok(),
        service: input_service(),
        ctfmon: ctfmon_running(),
        we_type_settings: wetype_settings_exe().is_some(),
        keyboard: keyboard::options(),
    }
}

pub fn start_ctfmon() -> AppResult<()> {
    static START_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    let _guard = START_LOCK.lock();
    match ctfmon_running() {
        Some(true) => return Ok(()),
        Some(false) => (),
        None => return Err(AppError::System("无法确认当前会话中的输入进程".into())),
    }
    let mut path = [0u16; 260];
    let len = unsafe { GetSystemDirectoryW(Some(&mut path)) } as usize;
    if len == 0 || len >= path.len() {
        return Err(AppError::System("无法定位 Windows 系统目录".into()));
    }
    let exe = PathBuf::from(String::from_utf16_lossy(&path[..len])).join("ctfmon.exe");
    win_util::launch_process_medium_il(&exe, None)?;
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(250));
        if ctfmon_running() == Some(true) {
            return Ok(());
        }
    }
    Err(AppError::System(
        "未检测到输入进程启动，请检查文字输入服务".into(),
    ))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "key",
    content = "value",
    rename_all = "camelCase",
    deny_unknown_fields
)]
enum Preference {
    DefaultTip(String),
    Shortcuts(Shortcuts),
    PerWindow(bool),
    LegacyBar(bool),
    ToggleTone(bool),
    Sticky(bool),
    StickyShortcut(bool),
    Filter(bool),
    FilterShortcut(bool),
}

impl Preference {
    fn parse(input: &Value, restoring: bool) -> AppResult<Self> {
        let pref: Self = serde_json::from_value(input.clone())
            .map_err(|_| AppError::InvalidInput("输入法选项或参数类型无效".into()))?;
        match &pref {
            Self::DefaultTip(tip) if !tip.is_empty() && !valid_tip(tip) => {
                return Err(AppError::InvalidInput("输入法标识无效".into()));
            }
            Self::Shortcuts(keys) => keys.check(restoring)?,
            _ => (),
        }
        Ok(pref)
    }

    fn label(&self) -> &'static str {
        match self {
            Self::DefaultTip(_) => "默认输入法",
            Self::Shortcuts(_) => "切换快捷键",
            Self::PerWindow(_) => "为每个窗口记住输入法",
            Self::LegacyBar(_) => "桌面语言栏",
            Self::ToggleTone(_) => "锁定键提示音",
            Self::Sticky(_) => "粘滞键",
            Self::StickyShortcut(_) => "粘滞键快捷方式",
            Self::Filter(_) => "筛选键",
            Self::FilterShortcut(_) => "筛选键快捷方式",
        }
    }

    fn read(&self) -> AppResult<Self> {
        match self {
            Self::DefaultTip(_) => Ok(Self::DefaultTip(default_tip()?)),
            Self::Shortcuts(_) => Ok(Self::Shortcuts(Shortcuts::read()?)),
            Self::PerWindow(_) => Ok(Self::PerWindow(languages()?.per_window)),
            Self::LegacyBar(_) => Ok(Self::LegacyBar(languages()?.legacy_bar)),
            _ => keyboard::read_option(self),
        }
    }

    fn write(&self, restoring: bool) -> AppResult<()> {
        match self {
            Self::Shortcuts(keys) => keys.write()?,
            Self::DefaultTip(tip) => {
                if tip.is_empty() {
                    run_language_command("Set-WinDefaultInputMethodOverride")?;
                } else if restoring
                    && !languages()?
                        .methods
                        .iter()
                        .any(|m| m.id.eq_ignore_ascii_case(tip))
                {
                    // A stale override cannot be set through International. Only a stored
                    // rollback snapshot may restore the original orphaned value.
                    reg::write_string(RegHive::Hkcu, USER_PROFILE, OVERRIDE, tip, false, false)?;
                    win_util::broadcast_setting_change("intl");
                } else {
                    let input_tip = win_util::ps_quote(tip)?;
                    run_language_command(&format!(
                        r#"$tip = {input_tip}
$enabled = @(foreach ($lang in (Get-WinUserLanguageList)) {{ $lang.InputMethodTips }})
if ($enabled -notcontains $tip) {{ throw 'Input method is no longer enabled' }}
Set-WinDefaultInputMethodOverride -InputTip $tip"#
                    ))?;
                }
            }
            Self::PerWindow(value) | Self::LegacyBar(value) => {
                let property = if matches!(self, Self::PerWindow(_)) {
                    "IsLegacySwitchingMode"
                } else {
                    "IsLegacyLanguageBar"
                };
                run_language_command(&format!(
                    r#"$bar = Get-WinLanguageBarOption
$bar.{property} = ${value}
Set-WinLanguageBarOption -UseLegacySwitchMode:$bar.IsLegacySwitchingMode -UseLegacyLanguageBar:$bar.IsLegacyLanguageBar"#
                ))?;
            }
            _ => keyboard::write_option(self)?,
        }
        if self.read()? != *self {
            return Err(AppError::System(format!(
                "{}保存后复查未通过",
                self.label()
            )));
        }
        Ok(())
    }
}

pub struct InputPreferenceAction;

impl ActionHandler for InputPreferenceAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "tweaks.ime.set".into(),
            module: "system".into(),
            title: "输入法与键盘偏好".into(),
            description: "调整当前用户的输入法切换、默认输入法和键盘辅助选项".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        let bar = languages().ok();
        Ok(json!({
            "perWindow": bar.as_ref().map(|v| v.per_window),
            "legacyBar": bar.as_ref().map(|v| v.legacy_bar),
            "defaultTip": default_tip().ok(),
            "keyboard": keyboard::options(),
            "shortcuts": Shortcuts::read().ok(),
        }))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let target = Preference::parse(input, false)?;
        if let Preference::DefaultTip(tip) = &target {
            if !tip.is_empty() && !languages()?.methods.iter().any(|m| m.id == *tip) {
                return Err(AppError::InvalidInput("请从当前启用的输入法中选择".into()));
            }
        }
        let before = target.read()?;
        let spec = self.spec();
        Ok(ActionPreview {
            action_id: spec.id,
            title: spec.title,
            summary: format!("调整{}", target.label()),
            requires_elevation: false,
            risk: spec.risk,
            changed: before != target,
            before: serde_json::to_value(before)?,
            after: serde_json::to_value(target)?,
        })
    }

    fn apply(
        &self,
        input: &Value,
        _ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let pref = Preference::parse(input, false)?;
        pref.write(false)?;
        Ok((format!("已更新{}", pref.label()), input.clone(), false))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        _ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let pref = Preference::parse(snapshot, true)?;
        pref.write(true)?;
        Ok((format!("已恢复{}", pref.label()), snapshot.clone(), false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_tip_shapes_and_rejects_unexpected_actions() {
        assert!(valid_tip("0409:00000409"));
        assert!(valid_tip(
            "0804:{81D4E9C9-1D3B-41BC-9E6C-4B40BF79E35E}{FA550B04-5AD7-411F-A5AC-CA038EC515D7}"
        ));
        for id in [
            "0804:",
            "0000:0000'123",
            "0001:00000409/extra",
            "中文:00000409",
            "0804:1234567X",
        ] {
            assert!(!valid_tip(id));
        }
        assert!(Preference::parse(&json!({"key":"defaultTip","value":""}), false).is_ok());
        for bad in [
            json!({"key":"unknown","value":true}),
            json!({"key":"filter","value":"false"}),
            json!({"key":"stickyShortcut","value":false,"path":"arbitrary"}),
        ] {
            assert!(Preference::parse(&bad, false).is_err());
        }
    }

    #[test]
    fn shortcut_conflicts_are_rejected_and_absent_values_survive_rollback() {
        let keys = |language: &str, layout: &str| {
            json!({
                "key":"shortcuts","value":{"language":language,"layout":layout,"legacy":language}
            })
        };
        assert!(Preference::parse(&keys("2", "2"), false).is_err());
        assert!(Preference::parse(&keys("3", "3"), false).is_ok());
        assert!(Preference::parse(&keys("1", "2"), false).is_ok());
        assert!(Preference::parse(&keys("1", "9"), true).is_err());
        let previous =
            json!({"key":"shortcuts","value":{"language":null,"layout":"4","legacy":null}});
        assert!(Preference::parse(&previous, false).is_err());
        let restored = Preference::parse(&previous, true).unwrap();
        assert_eq!(serde_json::to_value(restored).unwrap(), previous);
    }
}
