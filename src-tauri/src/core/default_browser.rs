//! Only Windows Settings changes the default. Query the shell for the effective
//! associations, including defaults supplied by Windows when no UserChoice exists.
use serde::Serialize;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::S_OK;
use windows::Win32::UI::Shell::{
    AssocQueryStringW, ShellExecuteW, ASSOCF_IS_PROTOCOL, ASSOCF_NOTRUNCATE, ASSOCSTR,
    ASSOCSTR_FRIENDLYAPPNAME, ASSOCSTR_PROGID,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use super::error::{AppError, AppResult};
use super::types::RegHive;
use super::win_util::{encode_uri_component, load_indirect_string, reg, to_wide};

const SETTINGS: &str = "ms-settings:defaultapps";

#[derive(Debug, Serialize)]
pub struct Snapshot {
    browsers: Vec<Browser>,
    http: Option<Handler>,
    https: Option<Handler>,
}

#[derive(Debug, Serialize)]
struct Browser {
    id: String,
    name: String,
    #[serde(skip)]
    http: String,
    #[serde(skip)]
    https: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Handler {
    browser_id: Option<String>,
    name: String,
}

fn add_browser(browsers: &mut Vec<Browser>, browser: Browser) {
    // User registrations take priority over machine-wide and WOW64 duplicates.
    if !browsers.iter().any(|b| {
        b.id.eq_ignore_ascii_case(&browser.id)
            || (b.http.eq_ignore_ascii_case(&browser.http)
                && b.https.eq_ignore_ascii_case(&browser.https))
    }) {
        browsers.push(browser);
    }
}

fn registered_browsers() -> Vec<Browser> {
    let mut browsers = Vec::new();
    for (hive, scope) in [(RegHive::Hkcu, "user"), (RegHive::Hklm, "machine")] {
        for wow32 in [false, true] {
            for app in reg::enum_string_values(hive, r"SOFTWARE\RegisteredApplications", wow32) {
                if app.name.trim().is_empty() || app.value.trim().is_empty() {
                    continue;
                }
                let read = |key: &str, value: &str| {
                    reg::read_string(hive, key, value, wow32)
                        .map(|(s, _)| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                };
                let urls = format!(r"{}\URLAssociations", app.value);
                let (Some(http), Some(https)) = (read(&urls, "http"), read(&urls, "https")) else {
                    continue;
                };
                let name = read(&app.value, "ApplicationName")
                    .and_then(|s| {
                        if s.starts_with('@') {
                            load_indirect_string(&s)
                        } else {
                            Some(s)
                        }
                    })
                    .unwrap_or_else(|| app.name.clone());
                add_browser(
                    &mut browsers,
                    Browser {
                        id: format!("{scope}:{}", app.name),
                        name,
                        http,
                        https,
                    },
                );
            }
        }
    }
    browsers.sort_by_cached_key(|b| b.name.to_lowercase());
    browsers
}

fn association(protocol: PCWSTR, field: ASSOCSTR) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let result = unsafe {
        AssocQueryStringW(
            ASSOCF_IS_PROTOCOL | ASSOCF_NOTRUNCATE,
            field,
            protocol,
            PCWSTR::null(),
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    };
    if result != S_OK {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0)?;
    (end > 0).then(|| String::from_utf16_lossy(&buf[..end]))
}

fn handler(
    browsers: &[Browser],
    secure: bool,
    query: impl Fn(ASSOCSTR) -> Option<String>,
) -> Option<Handler> {
    let prog_id = query(ASSOCSTR_PROGID);
    if let Some(browser) = browsers.iter().find(|b| {
        let registered = if secure { &b.https } else { &b.http };
        prog_id
            .as_ref()
            .is_some_and(|id| registered.eq_ignore_ascii_case(id))
    }) {
        return Some(Handler {
            browser_id: Some(browser.id.clone()),
            name: browser.name.clone(),
        });
    }
    // Packaged apps and protocol-specific handlers may have no desktop registration.
    let name = query(ASSOCSTR_FRIENDLYAPPNAME).or(prog_id)?;
    Some(Handler {
        browser_id: None,
        name,
    })
}

pub fn snapshot() -> Snapshot {
    let browsers = registered_browsers();
    Snapshot {
        http: handler(&browsers, false, |field| association(w!("http"), field)),
        https: handler(&browsers, true, |field| association(w!("https"), field)),
        browsers,
    }
}

fn settings_uri(browsers: &[Browser], id: &str) -> AppResult<String> {
    // The deep link uses the registered value name, not ApplicationName or ProgID.
    let (scope, name) = browsers
        .iter()
        .find(|b| b.id == id)
        .and_then(|b| b.id.split_once(':'))
        .ok_or_else(|| AppError::NotFound("浏览器注册信息已变更，请刷新后重试".into()))?;
    let key = match scope {
        "user" => "registeredAppUser",
        "machine" => "registeredAppMachine",
        _ => return Err(AppError::InvalidInput("无效的浏览器注册范围".into())),
    };
    Ok(format!("{SETTINGS}?{key}={}", encode_uri_component(name)))
}

pub fn open_settings(browser_id: Option<&str>) -> AppResult<()> {
    let uri = match browser_id {
        Some(id) => settings_uri(&registered_browsers(), id)?,
        None => SETTINGS.to_string(),
    };
    let target = to_wide(&uri);
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    let code = result.0 as isize;
    if code <= 32 {
        return Err(AppError::System(format!(
            "无法打开 Windows 默认应用设置（ShellExecute 返回码 {code}）"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn browser(id: &str, http: &str, https: &str) -> Browser {
        Browser {
            id: id.into(),
            name: "Display name".into(),
            http: http.into(),
            https: https.into(),
        }
    }

    #[test]
    fn prefer_user_registration_but_keep_distinct_channels() {
        let mut list = Vec::new();
        add_browser(&mut list, browser("user:Foo", "Foo.Url", "Foo.Secure"));
        add_browser(&mut list, browser("machine:Foo", "FOO.URL", "FOO.SECURE"));
        add_browser(
            &mut list,
            browser("machine:Beta", "Beta.Url", "Beta.Secure"),
        );
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "user:Foo");
        assert_eq!(list[1].id, "machine:Beta");
    }

    #[test]
    fn match_each_protocol_by_its_own_progid() {
        let list = [
            browser("user:Foo", "Foo.Url", "Foo.Secure"),
            browser("machine:Bar", "Bar.Url", "Bar.Secure"),
        ];
        let http = handler(&list, false, |_| Some("foo.url".into())).unwrap();
        let https = handler(&list, true, |_| Some("BAR.SECURE".into())).unwrap();
        assert_eq!(http.browser_id.as_deref(), Some("user:Foo"));
        assert_eq!(https.browser_id.as_deref(), Some("machine:Bar"));
        let other = handler(&list, true, |field| {
            (field == ASSOCSTR_FRIENDLYAPPNAME).then(|| "Display name".into())
        })
        .unwrap();
        assert_eq!(other.browser_id, None);
        assert_eq!(other.name, "Display name");
        assert!(handler(&list, false, |_| None).is_none());
    }

    #[test]
    fn deep_links_use_only_known_registrations_and_escape_the_value() {
        let list = [
            browser("user:甲 +&?#", "A", "A"),
            browser("machine:Microsoft Edge", "B", "B"),
        ];
        assert_eq!(
            settings_uri(&list, "user:甲 +&?#").unwrap(),
            "ms-settings:defaultapps?registeredAppUser=%E7%94%B2%20%2B%26%3F%23"
        );
        assert_eq!(
            settings_uri(&list, "machine:Microsoft Edge").unwrap(),
            "ms-settings:defaultapps?registeredAppMachine=Microsoft%20Edge"
        );
        assert!(settings_uri(&list, "user:Microsoft Edge").is_err());
        assert!(settings_uri(&list, "ms-settings:display").is_err());
    }

    #[test]
    #[ignore = "reads the interactive Windows user's browser associations"]
    fn inspect_current_browser() {
        let current = snapshot();
        println!("{}", serde_json::to_string(&current).unwrap());
        assert!(current.http.is_some() && current.https.is_some());
    }
}
