//! Per-application cleanup. Only known user caches are eligible, even if a
//! caller sends IDs from the broader system cleaner or arbitrary paths.
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{build_cache_rules, clear_dir_contents, env_join, is_safe_clean_root, MAX_CLEAN_DEPTH};
use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::types::{ActionPreview, ActionSpec, RiskLevel};
use crate::core::win_util;

type Rules = BTreeMap<&'static str, Vec<PathBuf>>;

fn safe_dir(dir: &Path) -> bool {
    is_safe_clean_root(dir)
        && dir.ancestors().skip(1).all(|p| {
            std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
                && !win_util::is_reparse_point_or_symlink(p)
        })
}

fn rules() -> Rules {
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let mut groups = Rules::new();
    for rule in build_cache_rules() {
        if rule.can_clean
            && !rule.needs_elevation
            && matches!(
                rule.id,
                "vscode_cache"
                    | "pip_cache"
                    | "cursor_cache"
                    | "claude_cache"
                    | "cargo_cache"
                    | "wechat_logs"
                    | "dingtalk_cache"
                    | "feishu_cache"
                    | "netease_cache"
            )
        {
            groups.insert(rule.id, rule.paths);
        }
    }
    // Steam's htmlcache is a whole browser profile, including cookies and local
    // storage. Also leave npm's logs, locks and npx environments alone.
    if let Some(dir) = env_join(&local, r"npm-cache\_cacache") {
        groups.insert("npm_cache", vec![dir]);
    }
    if let Some(dir) = env_join(&local, r"Steam\htmlcache") {
        groups.insert(
            "steam_cache",
            ["Cache", "Code Cache", "GPUCache"]
                .map(|sub| dir.join(sub))
                .into(),
        );
    }
    for (id, rel) in [
        ("chrome_cache", r"Google\Chrome\User Data"),
        ("edge_cache", r"Microsoft\Edge\User Data"),
        ("brave_cache", r"BraveSoftware\Brave-Browser\User Data"),
        ("firefox_cache", r"Mozilla\Firefox\Profiles"),
    ] {
        let Some(root) = env_join(&local, rel).filter(|p| safe_dir(p)) else {
            continue;
        };
        let Ok(profiles) = std::fs::read_dir(&root) else {
            continue;
        };
        for profile in profiles.flatten() {
            let dir = profile.path();
            if id == "firefox_cache" {
                groups
                    .entry(id)
                    .or_default()
                    .push(dir.join(r"cache2\entries"));
            } else {
                let name = profile.file_name();
                let name = name.to_string_lossy();
                if name == "Default"
                    || name
                        .strip_prefix("Profile ")
                        .is_some_and(|s| s.parse::<u32>().is_ok())
                {
                    groups.entry(id).or_default().extend([
                        dir.join(r"Cache\Cache_Data"),
                        dir.join("Code Cache"),
                        dir.join("GPUCache"),
                    ]);
                }
            }
        }
    }
    groups
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheGroup {
    id: &'static str,
    paths: Vec<PathBuf>,
    size_bytes: u64,
    file_count: u64,
}

pub fn scan() -> Vec<CacheGroup> {
    scan_rules(rules())
}

fn scan_rules(rules: Rules) -> Vec<CacheGroup> {
    let mut results = Vec::new();
    for (id, dirs) in rules {
        let mut group = CacheGroup {
            id,
            paths: vec![],
            size_bytes: 0,
            file_count: 0,
        };
        for dir in dirs {
            if !safe_dir(&dir) || dir.to_str().is_none() {
                continue;
            }
            let (size, count) = win_util::dir_size_limited(&dir, MAX_CLEAN_DEPTH, 50_000);
            if count > 0 {
                group.paths.push(dir);
                group.size_bytes = group.size_bytes.saturating_add(size);
                group.file_count += count;
            }
        }
        if !group.paths.is_empty() {
            group.paths.sort();
            results.push(group);
        }
    }
    results.sort_by_key(|g| std::cmp::Reverse(g.size_bytes));
    results
}

#[derive(Deserialize)]
struct Selection {
    id: String,
    paths: Vec<String>,
}

// Resolve every ID and check all paths before the first deletion. Always
// return the backend path, never a caller-supplied path. New profiles or
// directories created since the scan are left alone.
fn resolve(input: &Value, mut rules: Rules) -> AppResult<Vec<PathBuf>> {
    let items: Vec<Selection> = serde_json::from_value(input["items"].clone())?;
    let invalid = || AppError::InvalidInput("缓存目录已变化或不在允许范围内，请重新扫描".into());
    if items.is_empty() {
        return Err(invalid());
    }
    let mut roots = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        let allowed = rules.remove(item.id.as_str()).ok_or_else(invalid)?;
        if item.paths.is_empty() {
            return Err(invalid());
        }
        for path in item.paths {
            let dir = allowed
                .iter()
                .find(|dir| dir.to_str() == Some(&path))
                .ok_or_else(invalid)?;
            if !safe_dir(dir) || !seen.insert(path) {
                return Err(invalid());
            }
            roots.push(dir.clone());
        }
    }
    Ok(roots)
}

fn clean(input: &Value, rules: Rules) -> AppResult<(u64, u64)> {
    let roots = resolve(input, rules)?;
    let mut freed = 0u64;
    let mut skipped = 0u64;
    for dir in roots {
        if !safe_dir(&dir) {
            skipped += 1;
            continue;
        }
        let (bytes, ignored) = clear_dir_contents(&dir);
        freed = freed.saturating_add(bytes);
        skipped += ignored;
    }
    Ok((freed, skipped))
}

pub struct CleanAction;

impl ActionHandler for CleanAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "software.desktop.clean".into(),
            module: "software".into(),
            title: "应用缓存清理".into(),
            description: "仅清理预览中选定的应用缓存和日志目录".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: false,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let count = resolve(input, rules())?.len();
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("清理选定的 {count} 个应用缓存目录"),
            risk: RiskLevel::Elevated,
            requires_elevation: false,
            before: json!({"items": input["items"]}),
            after: json!({"cleaned": true}),
            changed: true,
        })
    }

    fn apply(
        &self,
        input: &Value,
        _ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let (freed, skipped) = clean(input, rules())?;
        Ok((
            format!(
                "已清理应用缓存 {:.1} MB，跳过 {skipped} 项",
                freed as f64 / 1048576.0
            ),
            json!({"freedBytes": freed, "skipped": skipped}),
            false,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "read-only inspection of this Windows user's app caches and registrations"]
    fn inspect_desktop_inventory() {
        use crate::core::software::list_installed_apps;
        use crate::core::types::UninstallMethod;
        let apps = list_installed_apps().unwrap();
        let registrations: HashSet<_> = apps.iter().map(|item| &item.registration_id).collect();
        assert_eq!(registrations.len(), apps.len());
        let groups = scan();
        let paths = groups.iter().map(|g| g.paths.len()).sum::<usize>();
        if paths > 0 {
            let input = json!({"items": groups});
            assert_eq!(resolve(&input, rules()).unwrap().len(), paths);
        }
        println!(
            "{} registered apps, {} eligible for WinGet, {} cache groups, {} reviewed paths",
            apps.len(),
            apps.iter()
                .filter(|a| a.uninstall == UninstallMethod::Winget)
                .count(),
            groups.len(),
            paths
        );
    }

    #[test]
    fn only_selected_previewed_directories_are_cleaned() {
        let base = std::env::temp_dir().join(format!("wd_cache_{}", uuid::Uuid::new_v4()));
        let cache = base.join("Cache");
        let other = base.join("NewProfile");
        std::fs::create_dir_all(cache.join("nested")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let file = cache.join("nested/data");
        let saved = base.join("Bookmarks");
        std::fs::write(&file, b"cache").unwrap();
        std::fs::write(&saved, b"personal").unwrap();
        let allowed = Rules::from([("example", vec![cache.clone(), other.clone()])]);
        let groups = scan_rules(allowed.clone());
        assert_eq!(
            (groups.len(), groups[0].size_bytes, groups[0].file_count),
            (1, 5, 1)
        );
        let selection = json!({"items": groups});
        std::fs::write(other.join("fresh"), b"new").unwrap();
        for bad in [
            json!({"items": []}),
            json!({"items": [{"id":"example", "paths":[cache, base]}]}),
            json!({"items": [groups[0], {"id":"recycle_bin", "paths":[cache]}]}),
            json!({"items": [groups[0], groups[0]]}),
        ] {
            assert!(clean(&bad, allowed.clone()).is_err());
            assert!(file.exists());
        }
        assert_eq!(clean(&selection, allowed).unwrap(), (5, 0));
        assert!(!file.exists() && cache.is_dir() && saved.exists() && other.join("fresh").exists());
        std::fs::remove_dir_all(base).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn do_not_follow_a_replaced_profile_or_nested_junction() {
        let base = std::env::temp_dir().join(format!("wd_links_{}", uuid::Uuid::new_v4()));
        let real = base.join("real");
        let cache = real.join("Cache");
        let link = base.join("profile");
        std::fs::create_dir_all(&cache).unwrap();
        let file = cache.join("keep");
        std::fs::write(&file, b"data").unwrap();
        let result = win_util::run_hidden_oem(
            "cmd.exe",
            &[
                "/C",
                "mklink",
                "/J",
                &link.to_string_lossy(),
                &real.to_string_lossy(),
            ],
        )
        .unwrap();
        assert_eq!(result.code, 0);
        let redirected = link.join("Cache");
        assert!(!safe_dir(&redirected));
        let rules = Rules::from([("app", vec![redirected.clone()])]);
        assert!(clean(&json!({"items":[{"id":"app","paths":[redirected]}]}), rules).is_err());
        assert!(file.exists());
        std::fs::remove_dir(link).unwrap();
        std::fs::remove_dir_all(base).unwrap();
    }
}
