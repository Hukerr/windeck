//! Desktop app removal. The UI supplies an identity, never a command line or executable.
use std::collections::HashSet;

use serde_json::{json, Value};

use super::{is_protected_winget_uninstall, list_installed_apps};
use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::types::{ActionPreview, ActionSpec, InstalledAppItem, RiskLevel, UninstallMethod};
use crate::core::win_util;

pub(super) fn uninstall_method(
    name: &str,
    code: &str,
    no_remove: bool,
    has_uninstaller: bool,
) -> UninstallMethod {
    let lower = name.to_lowercase();
    if no_remove
        || is_protected_winget_uninstall(code)
        || is_protected_winget_uninstall(name)
        || lower == "microsoft edge"
        || lower.starts_with("windeck")
        || [
            "webview2",
            "webview 2",
            "microsoft visual c++",
            "windows app runtime",
            "windowsappruntime",
            "windows desktop runtime",
            "microsoft .net",
            "microsoft asp.net",
            "app installer",
            "应用安装程序",
            "windows 安全更新",
            "security update for microsoft windows",
        ]
        .iter()
        .any(|s| lower.contains(s))
    {
        return UninstallMethod::Protected;
    }
    if !has_uninstaller
        || code.is_empty()
        || code.len() > 256
        || code.trim() != code
        || code.starts_with('-')
        || code
            .chars()
            .any(|c| c.is_control() || matches!(c, '"' | '/' | '\\'))
    {
        return UninstallMethod::Windows;
    }
    UninstallMethod::Winget
}

// WinGet indexes an ARP entry by its Uninstall subkey (product code). Do not
// rely on the display name being unique or on WinGet choosing an architecture.
pub(super) fn restrict_ambiguous(apps: &mut [InstalledAppItem], duplicates: &HashSet<String>) {
    for app in apps {
        if let Some((_, code)) = app.registration_id.split_once('/') {
            if app.uninstall == UninstallMethod::Winget && duplicates.contains(&code.to_lowercase())
            {
                app.uninstall = UninstallMethod::Windows;
            }
        }
    }
}

fn resolve(input: &Value, apps: Vec<InstalledAppItem>) -> AppResult<InstalledAppItem> {
    let app = apps
        .into_iter()
        .find(|a| {
            input["registrationId"] == a.registration_id
                && input["name"] == a.name
                && input["publisher"] == a.publisher
                && input["version"] == a.version
        })
        .ok_or_else(|| AppError::InvalidInput("安装信息已变化，请刷新后重新选择应用".into()))?;
    if app.uninstall != UninstallMethod::Winget {
        return Err(AppError::InvalidInput(
            "此应用受保护或无法准确匹配，已停止卸载".into(),
        ));
    }
    Ok(app)
}

fn removal_args(app: &InstalledAppItem) -> AppResult<Vec<&str>> {
    let Some((origin @ ("machine32" | "machine64" | "user"), code)) =
        app.registration_id.split_once('/')
    else {
        return Err(AppError::InvalidInput("无效的应用标识".into()));
    };
    Ok(vec![
        "uninstall",
        "--product-code",
        code,
        "--exact",
        "--scope",
        if origin == "user" { "user" } else { "machine" },
        "--source",
        "winget",
        "--interactive",
        "--disable-interactivity",
    ])
}

// Use the App Installer alias explicitly. A portable copy of WinDeck may be
// running in a directory that contains an unrelated executable named winget.exe.
fn winget_alias() -> Option<std::path::PathBuf> {
    let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    let alias = dir.join(r"Microsoft\WindowsApps\winget.exe");
    (alias.is_absolute() && alias.is_file()).then_some(alias)
}

pub(super) fn restrict_unavailable(apps: &mut [InstalledAppItem]) {
    if winget_alias().is_none() {
        for app in apps {
            if app.uninstall == UninstallMethod::Winget {
                app.uninstall = UninstallMethod::Windows;
            }
        }
    }
}

fn removal_result(
    app: &InstalledAppItem,
    code: i32,
    listed: bool,
) -> AppResult<(String, Value, bool)> {
    if matches!(code, 1602 | 1223) {
        return Err(AppError::System("已取消卸载".into()));
    }
    if !matches!(code, 0 | 3010) {
        return Err(AppError::System(format!(
            "WinGet 未完成卸载（{code}），请检查是否已取消，或使用 Windows 已安装的应用"
        )));
    }
    let msg = if code == 3010 {
        format!("{} 需要重启电脑后完成卸载", app.name)
    } else if listed {
        format!(
            "{} 的卸载程序已返回，应用仍在列表中，请稍后刷新确认",
            app.name
        )
    } else {
        format!("已卸载 {}", app.name)
    };
    Ok((
        msg,
        json!({"installed": listed, "rebootRequired": code == 3010}),
        false,
    ))
}

pub struct UninstallAction;

impl ActionHandler for UninstallAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "software.desktop.uninstall".into(),
            module: "software".into(),
            title: "卸载桌面应用".into(),
            description: "通过 WinGet 按产品标识卸载单个已注册的桌面应用".into(),
            risk: RiskLevel::High,
            requires_elevation: false,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let app = resolve(input, list_installed_apps()?)?;
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("卸载 {} {}（{}）", app.name, app.version, app.scope),
            risk: RiskLevel::High,
            requires_elevation: false,
            before: json!({"registrationId": app.registration_id, "name": app.name, "version": app.version,
                           "publisher": app.publisher, "scope": app.scope}),
            after: json!({"installed": false}),
            changed: true,
        })
    }

    fn apply(
        &self,
        input: &Value,
        _ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let app = resolve(input, list_installed_apps()?)?;
        let args = removal_args(&app)?;
        let alias = winget_alias()
            .ok_or_else(|| AppError::System("找不到 WinGet，请使用 Windows 已安装的应用".into()))?;
        let out = win_util::run_hidden_utf8(&alias.to_string_lossy(), &args).map_err(|e| {
            AppError::System(format!("无法启动 WinGet，请使用 Windows 已安装的应用。{e}"))
        })?;
        let listed = list_installed_apps()?
            .iter()
            .any(|a| a.registration_id == app.registration_id);
        removal_result(&app, out.code, listed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> InstalledAppItem {
        InstalledAppItem {
            registration_id: "user/Example Editor_is1".into(),
            estimated_bytes: None,
            uninstall: UninstallMethod::Winget,
            name: "Example Editor".into(),
            version: "2".into(),
            publisher: "Example".into(),
            install_date: String::new(),
            install_location: String::new(),
            winget_id: None,
            available_version: None,
            scope: "当前用户".into(),
        }
    }

    #[test]
    fn exact_registration_not_a_name_or_a_frontend_command() {
        let mut input = serde_json::to_value(sample()).unwrap();
        input["command"] = json!("untrusted.exe");
        let app = resolve(&input, vec![sample()]).unwrap();
        assert_eq!(
            removal_args(&app).unwrap(),
            [
                "uninstall",
                "--product-code",
                "Example Editor_is1",
                "--exact",
                "--scope",
                "user",
                "--source",
                "winget",
                "--interactive",
                "--disable-interactivity"
            ]
        );
        for key in ["name", "registrationId", "publisher", "version"] {
            let mut changed = input.clone();
            changed[key] = json!("different");
            assert!(resolve(&changed, vec![sample()]).is_err());
        }
        let mut apps = vec![sample()];
        restrict_ambiguous(&mut apps, &HashSet::from(["example editor_is1".into()]));
        assert!(resolve(&input, apps).is_err());
    }

    #[test]
    fn cancellation_and_restarts_are_distinct_from_a_verified_removal() {
        let app = sample();
        for code in [1602, 1223, -1, 1] {
            assert!(removal_result(&app, code, true).is_err());
        }
        let (msg, state, _) = removal_result(&app, 3010, true).unwrap();
        assert_eq!(state, json!({"installed": true, "rebootRequired": true}));
        assert!(msg.contains("重启"));
        let (msg, state, _) = removal_result(&app, 0, true).unwrap();
        assert!(msg.contains("仍在列表中") && state["installed"] == true);
        let (msg, state, _) = removal_result(&app, 0, false).unwrap();
        assert_eq!(state, json!({"installed": false, "rebootRequired": false}));
        assert!(msg.starts_with("已卸载"));
    }

    #[test]
    fn protect_runtimes_and_reject_unsafe_or_missing_identifiers() {
        for name in [
            "Microsoft Edge WebView2 Runtime",
            "Microsoft Visual C++ 2022",
            "WinDeck",
            "Microsoft .NET Runtime",
        ] {
            assert_eq!(
                uninstall_method(name, "{GUID}", false, true),
                UninstallMethod::Protected
            );
        }
        assert_eq!(
            uninstall_method("App", "app", true, true),
            UninstallMethod::Protected
        );
        assert_eq!(
            uninstall_method("App", "app", false, false),
            UninstallMethod::Windows
        );
        for id in ["", "--all", "foo\nbar", "foo/other"] {
            assert_eq!(
                uninstall_method("App", id, false, true),
                UninstallMethod::Windows
            );
        }
        assert_eq!(
            uninstall_method("App", "My Editor_is1", false, true),
            UninstallMethod::Winget
        );
    }
}
