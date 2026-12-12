use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::types::{ActionPreview, ActionSpec, ElevatedCommand, EnvVarEntry, RegHive, RiskLevel};
use crate::core::win_util::{broadcast_setting_change, reg};

const SYSTEM_ENV_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
pub const PROTECTED_SYSTEM_VARS: &[&str] = &[
    "PATH",
    "COMSPEC",
    "OS",
    "PATHEXT",
    "WINDIR",
    "SYSTEMROOT",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "TEMP",
    "TMP",
];
pub const PROTECTED_USER_VARS: &[&str] = &["TEMP", "TMP"];

/// Returns `true` if `name` is a protected core Windows system environment variable.
pub fn is_protected_system_var(name: &str) -> bool {
    let clean = name.trim();
    PROTECTED_SYSTEM_VARS
        .iter()
        .any(|&p| p.eq_ignore_ascii_case(clean))
}

/// Returns `true` if `name` is protected against deletion or emptying in user scope (`TEMP`/`TMP`).
pub fn is_protected_user_var(name: &str) -> bool {
    let clean = name.trim();
    PROTECTED_USER_VARS
        .iter()
        .any(|&p| p.eq_ignore_ascii_case(clean))
}

/// Forces `REG_EXPAND_SZ` whenever the value contains `%` OR the variable name is a core expandable
/// variable (`Path`, `TEMP`, `TMP`, `ComSpec`, `PSModulePath`), preventing silent downgrade to `REG_SZ`.
pub fn resolve_env_expand_sz(name: &str, value: &str, requested: Option<bool>) -> bool {
    let must_expand = value.contains('%')
        || matches!(
            name.trim().to_ascii_uppercase().as_str(),
            "PATH" | "TEMP" | "TMP" | "COMSPEC" | "PSMODULEPATH"
        );
    must_expand || requested.unwrap_or(false)
}

/// Builds a fresh case-insensitive environment map from HKLM + HKCU registry (overlaid onto process env
/// for dynamic OS variables like `SystemRoot`, `USERPROFILE`, `LOCALAPPDATA`, `SystemDrive`).
pub(crate) fn read_fresh_env_map() -> HashMap<String, String> {
    let mut map: HashMap<String, String> = HashMap::new();
    for (k, v) in std::env::vars() {
        map.insert(k.to_ascii_uppercase(), v);
    }
    #[cfg(windows)]
    {
        for r in reg::enum_string_values(RegHive::Hklm, SYSTEM_ENV_KEY, false) {
            if !r.name.trim().is_empty() && !r.name.eq_ignore_ascii_case("Path") {
                map.insert(r.name.to_ascii_uppercase(), r.value);
            }
        }
        for r in reg::enum_string_values(RegHive::Hkcu, "Environment", false) {
            if !r.name.trim().is_empty() && !r.name.eq_ignore_ascii_case("Path") {
                map.insert(r.name.to_ascii_uppercase(), r.value);
            }
        }
    }
    map
}

/// Expands `%VAR%` references using a supplied case-insensitive map (up to 3 passes for nested refs).
pub(crate) fn expand_env_vars_with_map(input: &str, env_map: &HashMap<String, String>) -> String {
    let mut cur = input.to_string();
    for _ in 0..3 {
        if !cur.contains('%') {
            break;
        }
        let mut next = String::with_capacity(cur.len());
        let mut rest = cur.as_str();
        let mut changed = false;
        while let Some(start) = rest.find('%') {
            next.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            if let Some(end) = after.find('%') {
                let var_name = &after[..end];
                if !var_name.is_empty() {
                    let key = var_name.to_ascii_uppercase();
                    if let Some(val) = env_map.get(&key) {
                        next.push_str(val);
                        rest = &after[end + 1..];
                        changed = true;
                        continue;
                    }
                }
                next.push('%');
                next.push_str(var_name);
                next.push('%');
                rest = &after[end + 1..];
            } else {
                next.push('%');
                next.push_str(after);
                rest = "";
            }
        }
        next.push_str(rest);
        cur = next;
        if !changed {
            break;
        }
    }
    cur
}

// ==================== Full Environment Variables Editor ====================

pub fn validate_env_name(name: &str) -> AppResult<String> {
    let clean = name.trim();
    if clean.is_empty() || clean.len() > 128 {
        return Err(AppError::InvalidInput("环境变量名不能为空且不超过 128 字符".into()));
    }
    if clean.chars().any(|c| c.is_control() || c == '=' || c == '\0') {
        return Err(AppError::InvalidInput("环境变量名不能包含 '=' 或控制字符".into()));
    }
    Ok(clean.to_string())
}

pub fn list_all_env_vars() -> AppResult<Vec<EnvVarEntry>> {
    let sys_raw = reg::enum_string_values(RegHive::Hklm, SYSTEM_ENV_KEY, false);
    let user_raw = reg::enum_string_values(RegHive::Hkcu, "Environment", false);
    let env_map = read_fresh_env_map();

    let sys_names: HashSet<String> = sys_raw
        .iter()
        .map(|r| r.name.to_ascii_uppercase())
        .collect();

    let mut out = Vec::new();
    for r in user_raw {
        if r.name.trim().is_empty() {
            continue;
        }
        let overrides = sys_names.contains(&r.name.to_ascii_uppercase())
            && !r.name.eq_ignore_ascii_case("Path");
        out.push(EnvVarEntry {
            expanded: expand_env_vars_with_map(&r.value, &env_map),
            name: r.name,
            value: r.value,
            is_expand_sz: r.is_expand_sz,
            scope: "user".into(),
            overrides_system: overrides,
        });
    }
    for r in sys_raw {
        if r.name.trim().is_empty() {
            continue;
        }
        out.push(EnvVarEntry {
            expanded: expand_env_vars_with_map(&r.value, &env_map),
            name: r.name,
            value: r.value,
            is_expand_sz: r.is_expand_sz,
            scope: "system".into(),
            overrides_system: false,
        });
    }
    out.sort_by(|a, b| {
        a.scope
            .cmp(&b.scope)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    Ok(out)
}

pub fn set_system_env_var_direct(
    name: &str,
    value: Option<&str>,
    is_expand_sz: bool,
) -> AppResult<Value> {
    let clean = validate_env_name(name)?;
    match value {
        Some(v) => {
            if v.len() > 32767 {
                return Err(AppError::InvalidInput("环境变量值超过 32767 字符上限".into()));
            }
            if is_protected_system_var(&clean) && v.trim().is_empty() {
                return Err(AppError::InvalidInput(format!(
                    "系统核心环境变量 {clean} 受保护，禁止设为空值"
                )));
            }
            if clean.eq_ignore_ascii_case("Path") {
                crate::core::tweaks::validate_system_path_safe(v)?;
            }
            let effective_expand = resolve_env_expand_sz(&clean, v, Some(is_expand_sz));
            reg::write_string(RegHive::Hklm, SYSTEM_ENV_KEY, &clean, v, effective_expand, false)?;
            broadcast_setting_change("Environment");
            Ok(json!({ "scope": "system", "name": clean, "set": true, "isExpandSz": effective_expand }))
        }
        None => {
            if is_protected_system_var(&clean) {
                return Err(AppError::InvalidInput(format!(
                    "系统核心环境变量 {clean} 受保护，禁止直接删除"
                )));
            }
            reg::delete_value(RegHive::Hklm, SYSTEM_ENV_KEY, &clean, false)?;
            broadcast_setting_change("Environment");
            Ok(json!({ "scope": "system", "name": clean, "deleted": true }))
        }
    }
}

pub struct EnvVarSetAction;

impl ActionHandler for EnvVarSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "tweaks.env.set".into(),
            module: "system".into(),
            title: "新增或修改环境变量".into(),
            description: "写入用户或系统环境变量并广播 WM_SETTINGCHANGE，自动备份原值可回滚".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let scope = if input.get("scope").and_then(Value::as_str) == Some("system") {
            "system"
        } else {
            "user"
        };
        let name = validate_env_name(
            input
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少变量名 name".into()))?,
        )?;
        if scope == "system" && is_protected_system_var(&name) {
            return Err(AppError::InvalidInput(format!(
                "系统核心变量 {name} 受保护，禁止删除"
            )));
        }
        if scope == "user" && is_protected_user_var(&name) {
            return Err(AppError::InvalidInput(format!(
                "用户核心临时目录变量 {name} 受保护，禁止删除"
            )));
        }
        let value = input
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少变量值 value".into()))?;
        if value.len() > 32767 {
            return Err(AppError::InvalidInput("环境变量值超过 32767 字符上限".into()));
        }
        if scope == "system" && is_protected_system_var(&name) && value.trim().is_empty() {
            return Err(AppError::InvalidInput(format!(
                "系统核心环境变量 {name} 受保护，禁止设为空值"
            )));
        }
        if scope == "user" && is_protected_user_var(&name) && value.trim().is_empty() {
            return Err(AppError::InvalidInput(format!(
                "用户临时目录变量 {name} 受保护，禁止设为空值"
            )));
        }
        if scope == "system" && name.eq_ignore_ascii_case("Path") {
            crate::core::tweaks::validate_system_path_safe(value)?;
        }
        let is_expand = resolve_env_expand_sz(
            &name,
            value,
            input.get("isExpandSz").and_then(Value::as_bool),
        );
        let prev = if scope == "system" {
            reg::read_string(RegHive::Hklm, SYSTEM_ENV_KEY, &name, false)
        } else {
            reg::read_string(RegHive::Hkcu, "Environment", &name, false)
        };
        let changed = match &prev {
            Some((ov, oe)) => ov != value || *oe != is_expand,
            None => true,
        };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!(
                "{}{}环境变量 {name}",
                if prev.is_some() { "修改" } else { "新增" },
                if scope == "system" { "系统" } else { "用户" }
            ),
            requires_elevation: scope == "system",
            risk: if scope == "system" {
                RiskLevel::Elevated
            } else {
                RiskLevel::Safe
            },
            before: json!({
                "scope": scope,
                "name": name,
                "existed": prev.is_some(),
                "value": prev.as_ref().map(|(v, _)| v.clone()),
                "isExpandSz": prev.as_ref().map(|(_, e)| *e).unwrap_or(false),
            }),
            after: json!({ "scope": scope, "name": name, "value": value, "isExpandSz": is_expand }),
            changed,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let scope = if input.get("scope").and_then(Value::as_str) == Some("system") {
            "system"
        } else {
            "user"
        };
        let name = validate_env_name(
            input
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少变量名 name".into()))?,
        )?;
        if scope == "system" && is_protected_system_var(&name) {
            return Err(AppError::InvalidInput(format!(
                "系统核心变量 {name} 受保护，禁止删除"
            )));
        }
        if scope == "user" && is_protected_user_var(&name) {
            return Err(AppError::InvalidInput(format!(
                "用户核心临时目录变量 {name} 受保护，禁止删除"
            )));
        }
        let value = input
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少变量值 value".into()))?;
        if value.len() > 32767 {
            return Err(AppError::InvalidInput("环境变量值超过 32767 字符上限".into()));
        }
        if scope == "system" && is_protected_system_var(&name) && value.trim().is_empty() {
            return Err(AppError::InvalidInput(format!(
                "系统核心环境变量 {name} 受保护，禁止设为空值"
            )));
        }
        if scope == "user" && is_protected_user_var(&name) && value.trim().is_empty() {
            return Err(AppError::InvalidInput(format!(
                "用户临时目录变量 {name} 受保护，禁止设为空值"
            )));
        }
        if scope == "system" && name.eq_ignore_ascii_case("Path") {
            crate::core::tweaks::validate_system_path_safe(value)?;
        }
        let is_expand = resolve_env_expand_sz(
            &name,
            value,
            input.get("isExpandSz").and_then(Value::as_bool),
        );

        let used_elev = if scope == "system" {
            ctx.elevated.execute(ElevatedCommand::SetSystemEnvVar {
                name: name.clone(),
                value: Some(value.to_string()),
                is_expand_sz: is_expand,
            })?;
            true
        } else {
            reg::write_string(RegHive::Hkcu, "Environment", &name, value, is_expand, false)?;
            broadcast_setting_change("Environment");
            false
        };
        Ok((
            format!(
                "已保存{}环境变量 {name}（新打开的终端与程序立即生效）",
                if scope == "system" { "系统" } else { "用户" }
            ),
            json!({ "scope": scope, "name": name, "value": value, "isExpandSz": is_expand }),
            used_elev,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let scope = snapshot.get("scope").and_then(Value::as_str).unwrap_or("user");
        let name = snapshot
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少变量名".into()))?;
        let existed = snapshot.get("existed").and_then(Value::as_bool).unwrap_or(false);
        let prev_val = snapshot.get("value").and_then(Value::as_str);
        let prev_exp = snapshot
            .get("isExpandSz")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let used_elev = if scope == "system" {
            ctx.elevated.execute(ElevatedCommand::SetSystemEnvVar {
                name: name.to_string(),
                value: if existed { prev_val.map(str::to_string) } else { None },
                is_expand_sz: prev_exp,
            })?;
            true
        } else {
            if existed {
                reg::write_string(
                    RegHive::Hkcu,
                    "Environment",
                    name,
                    prev_val.unwrap_or(""),
                    prev_exp,
                    false,
                )?;
            } else {
                reg::delete_value(RegHive::Hkcu, "Environment", name, false)?;
            }
            broadcast_setting_change("Environment");
            false
        };
        Ok((
            format!("已回滚环境变量 {name}"),
            snapshot.clone(),
            used_elev,
        ))
    }
}

pub struct EnvVarDeleteAction;

impl ActionHandler for EnvVarDeleteAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "tweaks.env.delete".into(),
            module: "system".into(),
            title: "删除环境变量".into(),
            description: "删除指定用户或系统环境变量（核心系统变量已加锁保护，支持快照回滚）".into(),
            risk: RiskLevel::High,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let scope = if input.get("scope").and_then(Value::as_str) == Some("system") {
            "system"
        } else {
            "user"
        };
        let name = validate_env_name(
            input
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少变量名 name".into()))?,
        )?;
        if scope == "system" && is_protected_system_var(&name) {
            return Err(AppError::InvalidInput(format!(
                "系统核心变量 {name} 受保护，禁止删除"
            )));
        }
        if scope == "user" && is_protected_user_var(&name) {
            return Err(AppError::InvalidInput(format!(
                "用户核心临时目录变量 {name} 受保护，禁止删除"
            )));
        }
        if scope == "system" && is_protected_system_var(&name) {
            return Err(AppError::InvalidInput(format!(
                "系统核心变量 {name} 受保护，禁止删除"
            )));
        }
        if scope == "user" && is_protected_user_var(&name) {
            return Err(AppError::InvalidInput(format!(
                "用户核心临时目录变量 {name} 受保护，禁止删除"
            )));
        }
        let prev = if scope == "system" {
            reg::read_string(RegHive::Hklm, SYSTEM_ENV_KEY, &name, false)
        } else {
            reg::read_string(RegHive::Hkcu, "Environment", &name, false)
        };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("删除{}环境变量 {name}", if scope == "system" { "系统" } else { "用户" }),
            requires_elevation: scope == "system",
            risk: RiskLevel::High,
            before: json!({
                "scope": scope,
                "name": name,
                "existed": prev.is_some(),
                "value": prev.as_ref().map(|(v, _)| v.clone()),
                "isExpandSz": prev.as_ref().map(|(_, e)| *e).unwrap_or(false),
            }),
            after: json!({ "scope": scope, "name": name, "deleted": true }),
            changed: prev.is_some(),
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let scope = if input.get("scope").and_then(Value::as_str) == Some("system") {
            "system"
        } else {
            "user"
        };
        let name = validate_env_name(
            input
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少变量名 name".into()))?,
        )?;
        if scope == "system" && is_protected_system_var(&name) {
            return Err(AppError::InvalidInput(format!(
                "系统核心变量 {name} 受保护，禁止删除"
            )));
        }
        if scope == "user" && is_protected_user_var(&name) {
            return Err(AppError::InvalidInput(format!(
                "用户核心临时目录变量 {name} 受保护，禁止删除"
            )));
        }
        let used_elev = if scope == "system" {
            ctx.elevated.execute(ElevatedCommand::SetSystemEnvVar {
                name: name.clone(),
                value: None,
                is_expand_sz: false,
            })?;
            true
        } else {
            reg::delete_value(RegHive::Hkcu, "Environment", &name, false)?;
            broadcast_setting_change("Environment");
            false
        };
        Ok((
            format!("已删除{}环境变量 {name}", if scope == "system" { "系统" } else { "用户" }),
            json!({ "scope": scope, "name": name, "deleted": true }),
            used_elev,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let scope = snapshot.get("scope").and_then(Value::as_str).unwrap_or("user");
        let name = snapshot
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少变量名".into()))?;
        let val = snapshot
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少原变量值".into()))?;
        let exp = snapshot
            .get("isExpandSz")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let used_elev = if scope == "system" {
            ctx.elevated.execute(ElevatedCommand::SetSystemEnvVar {
                name: name.to_string(),
                value: Some(val.to_string()),
                is_expand_sz: exp,
            })?;
            true
        } else {
            reg::write_string(RegHive::Hkcu, "Environment", name, val, exp, false)?;
            broadcast_setting_change("Environment");
            false
        };
        Ok((format!("已恢复环境变量 {name}"), snapshot.clone(), used_elev))
    }
}

// ==================== Complete Context Menu Manager (Delegated to core::context_menu) ====================

pub use crate::core::context_menu::{
    is_allowed_context_menu_subkey, list_context_menu_items, set_hklm_context_menu_direct,
    ContextMenuToggleAction,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_env_names() {
        assert_eq!(validate_env_name("JAVA_HOME").unwrap(), "JAVA_HOME");
        assert!(validate_env_name("").is_err());
        assert!(validate_env_name("A=B").is_err());
    }

    #[test]
    fn enforces_reg_expand_sz_and_protects_core_env_vars() {
        // Explicit `false` must still be upgraded to REG_EXPAND_SZ when value contains `%`
        assert!(resolve_env_expand_sz("JAVA_BIN", r"%JAVA_HOME%\bin", Some(false)));
        // Core expandable vars always force REG_EXPAND_SZ even without `%`
        for k in ["Path", "PATH", "TEMP", "tmp", "ComSpec", "PSModulePath"] {
            assert!(resolve_env_expand_sz(k, r"C:\Tools", Some(false)), "expected expand for {k}");
        }
        // Normal literal user var respects `false`
        assert!(!resolve_env_expand_sz("MY_APP_FLAG", "1", Some(false)));
        assert!(resolve_env_expand_sz("MY_APP_FLAG", "1", Some(true)));

        // Protected system vars reject empty value and deletion
        for k in PROTECTED_SYSTEM_VARS {
            assert!(is_protected_system_var(k));
            assert!(set_system_env_var_direct(k, Some(""), true).is_err());
            assert!(set_system_env_var_direct(k, None, false).is_err());
        }
        // User-scope TEMP/TMP protected
        assert!(is_protected_user_var("TEMP"));
        assert!(is_protected_user_var("tmp"));
        assert!(!is_protected_user_var("JAVA_HOME"));
    }

    #[test]
    fn expands_nested_env_vars_from_fresh_map() {
        let mut map = HashMap::new();
        map.insert("JAVA_HOME".into(), r"D:\JDK\21".into());
        map.insert("TOOLS_DIR".into(), r"%JAVA_HOME%\bin".into());
        assert_eq!(
            expand_env_vars_with_map(r"%TOOLS_DIR%\extra", &map),
            r"D:\JDK\21\bin\extra"
        );
    }
}
