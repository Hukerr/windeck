use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local};
use serde_json::{json, Value};

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::types::{
    ActionPreview, ActionSpec, CrashEventEntry, CrashLogSnapshot, ElevatedCommand,
    MinidumpFileInfo, RiskLevel, SystemRepairResult,
};
use crate::core::win_util;

// ==================== System Health & One-Click Repair ====================

struct RepairMeta {
    op: &'static str,
    label: &'static str,
    needs_elevation: bool,
    risk: RiskLevel,
    preview: &'static str,
}

const REPAIR_OPS: &[RepairMeta] = &[
    RepairMeta {
        op: "dism_check",
        label: "DISM 快速体检 (CheckHealth)",
        needs_elevation: true,
        risk: RiskLevel::Safe,
        preview: "只读检查 Windows 系统映像是否被标记为损坏（耗时通常 2–5 秒）",
    },
    RepairMeta {
        op: "dism_scan",
        label: "DISM 深度扫描 (ScanHealth)",
        needs_elevation: true,
        risk: RiskLevel::Safe,
        preview: "全面扫描系统组件存储完整性（只读，可能需要 1–5 分钟）",
    },
    RepairMeta {
        op: "dism_restore",
        label: "DISM 修复系统映像 (RestoreHealth)",
        needs_elevation: true,
        risk: RiskLevel::Elevated,
        preview: "联网从 Windows Update 拉取完好组件修复损坏的系统映像（可能需要 2–10 分钟）",
    },
    RepairMeta {
        op: "sfc_scan",
        label: "SFC 系统文件校验修复 (sfc /scannow)",
        needs_elevation: true,
        risk: RiskLevel::Elevated,
        preview: "扫描并自动替换被破坏或篡改的受保护 Windows 系统文件（可能需要 2–8 分钟）",
    },
    RepairMeta {
        op: "winsxs_analyze",
        label: "WinSxS 组件存储空间分析",
        needs_elevation: true,
        risk: RiskLevel::Safe,
        preview: "只读分析 Windows\\WinSxS 实际占用与是否建议清理旧更新备份",
    },
    RepairMeta {
        op: "winsxs_cleanup",
        label: "WinSxS 旧更新组件清理",
        needs_elevation: true,
        risk: RiskLevel::Elevated,
        preview: "执行 DISM /StartComponentCleanup 清理已被取代的旧版系统更新组件（通常释放 1–5 GB）",
    },
    RepairMeta {
        op: "icon_cache_rebuild",
        label: "重建图标与缩略图缓存",
        needs_elevation: false,
        risk: RiskLevel::Safe,
        preview: "临时重启资源管理器，清空损坏的桌面图标与缩略图缓存数据库（解决图标变白纸）",
    },
    RepairMeta {
        op: "taskbar_search_repair",
        label: "修复任务栏搜索 (SearchHost)",
        needs_elevation: true,
        risk: RiskLevel::Elevated,
        preview: "清理残留的搜索禁用策略、恢复 Windows Search 服务、重新注册 SearchHost / BingSearch 组件并清理搜索缓存（修复 Win11 任务栏搜索打不开或无响应）",
    },
    RepairMeta {
        op: "wu_reset",
        label: "重置 Windows 更新组件缓存",
        needs_elevation: true,
        risk: RiskLevel::High,
        preview: "安全停止更新相关服务并核验已停止后，清理 SoftwareDistribution\\Download、备份重命名 catroot2 并校验所有服务重启恢复",
    },
];

fn find_repair_meta(op: &str) -> AppResult<&'static RepairMeta> {
    REPAIR_OPS
        .iter()
        .find(|m| m.op == op)
        .ok_or_else(|| AppError::InvalidInput(format!("不支持的系统修复项: {op}")))
}

fn is_valid_windows_sid(sid: &str) -> bool {
    sid.starts_with("S-1-")
        && sid.len() >= 7
        && sid.len() <= 128
        && sid[4..]
            .split('-')
            .all(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()))
}

/// Parses `ElevatedCommand::SystemRepairOp { op }`, allowing an optional `|<user_sid>` suffix
/// strictly for `"taskbar_search_repair"` so Phase 1 can clean the invoking user's HKU hive under OTS UAC.
pub fn parse_repair_op_and_sid(raw_op: &str) -> AppResult<(&str, Option<&str>)> {
    let trimmed = raw_op.trim();
    if let Some((base, sid)) = trimmed.split_once('|') {
        if base != "taskbar_search_repair" {
            return Err(AppError::InvalidInput(format!(
                "修复项 {base} 不接受附加 SID 参数"
            )));
        }
        let clean_sid = sid.trim();
        if !is_valid_windows_sid(clean_sid) {
            return Err(AppError::InvalidInput(format!(
                "无效的用户 SID 参数: {clean_sid}"
            )));
        }
        return Ok((base, Some(clean_sid)));
    }
    Ok((trimmed, None))
}

fn truncate_output(raw: &str, max_chars: usize) -> String {
    let cleaned: String = raw
        .replace('\0', "")
        .lines()
        .map(str::trim_end)
        .filter(|l| {
            // Collapse noisy DISM progress bars `[====   20.0%   ]` keeping only final lines.
            let t = l.trim();
            !(t.starts_with('[') && t.ends_with(']') && t.contains('%') && !t.contains("100.0%"))
        })
        .collect::<Vec<_>>()
        .join("\n");
    if cleaned.chars().count() <= max_chars {
        cleaned
    } else {
        let mut s: String = cleaned.chars().rev().take(max_chars).collect();
        s = s.chars().rev().collect();
        format!("…（已截断较早输出）\n{s}")
    }
}

/// `sfc.exe` writes UTF-16LE when stdout is piped on Windows (often CJK-heavy where high bytes are non-zero).
fn decode_sfc_bytes(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let has_bom = bytes.starts_with(&[0xFF, 0xFE]);
    let looks_utf16le = has_bom
        || (bytes.len() >= 2
            && bytes.len() % 2 == 0
            && bytes.iter().skip(1).step_by(2).any(|&b| b == 0));
    if looks_utf16le && bytes.len() >= 2 {
        let start = if has_bom { 2 } else { 0 };
        let units: Vec<u16> = bytes[start..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units).replace('\0', "");
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn run_sfc_scannow() -> AppResult<(i32, String)> {
    let mut cmd = std::process::Command::new("sfc.exe");
    cmd.arg("/scannow");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd
        .output()
        .map_err(|e| AppError::System(format!("启动 sfc.exe 失败: {e}")))?;
    let code = out.status.code().unwrap_or(-1);
    let mut text = decode_sfc_bytes(&out.stdout);
    let err = decode_sfc_bytes(&out.stderr);
    if !err.trim().is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(err.trim());
    }
    Ok((code, text))
}

const MAX_REPAIR_CLEAN_DEPTH: usize = 16;

fn is_safe_repair_clean_root(dir: &Path) -> bool {
    let raw = dir.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with(r"\\") || !dir.is_absolute() {
        return false;
    }
    // Reject drive roots (e.g. `C:\`) or bare roots with no parent directory.
    if dir.parent().is_none() {
        return false;
    }
    if win_util::is_reparse_point_or_symlink(dir) {
        return false;
    }
    true
}

fn clear_dir_best_effort(dir: &Path) -> (u64, u64) {
    if !is_safe_repair_clean_root(dir) {
        return (0, 1);
    }
    clear_dir_best_effort_depth(dir, 0)
}

fn clear_dir_best_effort_depth(dir: &Path, depth: usize) -> (u64, u64) {
    if depth >= MAX_REPAIR_CLEAN_DEPTH {
        return (0, 1);
    }
    let mut removed = 0u64;
    let mut skipped = 0u64;
    let Ok(rd) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    for ent in rd.flatten() {
        let p = ent.path();
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            skipped += 1;
            continue;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if (meta.file_attributes() & 0x0400) != 0 {
                skipped += 1;
                continue;
            }
        }
        if meta.is_dir() {
            let (r, s) = clear_dir_best_effort_depth(&p, depth + 1);
            removed += r;
            skipped += s;
            let _ = std::fs::remove_dir(&p);
        } else if std::fs::remove_file(&p).is_ok() {
            removed += 1;
        } else {
            skipped += 1;
        }
    }
    (removed, skipped)
}

fn safe_icon_cache_dir(dir: &Path) -> bool {
    is_safe_repair_clean_root(dir)
        && dir.is_dir()
        && !dir
            .ancestors()
            .skip(1)
            .any(win_util::is_reparse_point_or_symlink)
}

fn clear_icon_cache_files(local_path: &Path, explorer_dir: &Path) -> (u64, u64) {
    // Recheck after Explorer stops, including intermediate directory junctions.
    if !safe_icon_cache_dir(local_path) || !safe_icon_cache_dir(explorer_dir) {
        return (0, 1);
    }
    let mut deleted = 0u64;
    let mut skipped = 0u64;

    let legacy = local_path.join("IconCache.db");
    if legacy.exists() && !win_util::is_reparse_point_or_symlink(&legacy) {
        if std::fs::remove_file(&legacy).is_ok() {
            deleted += 1;
        } else {
            skipped += 1;
        }
    }

    if let Ok(rd) = std::fs::read_dir(explorer_dir) {
        for ent in rd.flatten() {
            let p = ent.path();
            if win_util::is_reparse_point_or_symlink(&p) {
                continue;
            }
            let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
            if (name.starts_with("iconcache_") || name.starts_with("thumbcache_"))
                && name.ends_with(".db")
            {
                if std::fs::remove_file(&p).is_ok() {
                    deleted += 1;
                } else {
                    skipped += 1;
                }
            }
        }
    }

    (deleted, skipped)
}

#[cfg(windows)]
fn icon_cache_root() -> AppResult<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

    // An elevated repair must not trust an inherited LOCALAPPDATA override.
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None)
            .map_err(|e| AppError::System(format!("无法获取本地应用数据目录（{e}）")))?;
        let root = std::ffi::OsString::from_wide(raw.as_wide());
        CoTaskMemFree(Some(raw.0.cast()));
        Ok(PathBuf::from(root))
    }
}

#[cfg(not(windows))]
fn icon_cache_root() -> AppResult<PathBuf> {
    Err(AppError::System("仅支持 Windows 平台".into()))
}

pub fn rebuild_icon_cache_local() -> AppResult<SystemRepairResult> {
    let started = Instant::now();
    let local_path = icon_cache_root()?;
    let explorer_dir = local_path.join(r"Microsoft\Windows\Explorer");
    if !safe_icon_cache_dir(&local_path) || !safe_icon_cache_dir(&explorer_dir) {
        return Err(AppError::System(
            "无法确认本机图标缓存目录，已取消重启资源管理器".into(),
        ));
    }

    let mut counts = None;
    let restart = win_util::restart_explorer(|| {
        counts = Some(clear_icon_cache_files(&local_path, &explorer_dir));
    });
    let (exit_code, shell_note) = match restart {
        Ok(win_util::ExplorerRestart::Automatic) => (0, "系统已自动恢复桌面和任务栏".to_string()),
        Ok(win_util::ExplorerRestart::Launched) => (
            0,
            "已使用普通用户权限重启 explorer.exe，桌面和任务栏已恢复".to_string(),
        ),
        Err(e) if counts.is_none() => return Err(e),
        Err(e) => (1, format!("警告：{e}")),
    };
    let (deleted, skipped) = counts.unwrap_or_default();

    let elapsed = started.elapsed().as_secs();
    let summary = if exit_code != 0 {
        format!("已清理 {deleted} 个缓存文件，尚未确认桌面恢复。若桌面仍未出现，请在任务管理器中运行 explorer.exe")
    } else {
        format!(
            "已重启桌面并清理 {deleted} 个图标/缩略图缓存文件{}",
            if skipped > 0 {
                format!("（跳过 {skipped} 个占用文件，桌面会自动重建图标）")
            } else {
                "（桌面正在自动重建图标）".into()
            }
        )
    };
    Ok(SystemRepairResult {
        op: "icon_cache_rebuild".into(),
        label: "重建图标与缩略图缓存".into(),
        exit_code,
        elapsed_secs: elapsed,
        summary,
        output: format!(
            "清理目录: {}\n已删除缓存库: {deleted}\n已跳过占用文件: {skipped}\n{shell_note}",
            explorer_dir.display()
        ),
        reboot_recommended: false,
    })
}

/// Determines whether a repair tool's exit code & output genuinely recommend a reboot.
/// Never triggers on read-only ops or negative phrases ("无需重新启动" / "restart is not required" / "no reboot").
pub fn detect_reboot_recommended(op: &str, code: i32, output: &str) -> bool {
    if code == 3010 {
        return true;
    }
    if matches!(op, "dism_check" | "dism_scan" | "winsxs_analyze") {
        return false;
    }
    for raw_line in output.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        let is_negative = line.contains("无需重新启动")
            || line.contains("不需要重新启动")
            || line.contains("不必重新启动")
            || line.contains("不用重新启动")
            || line.contains("无需重启")
            || lower.contains("restart is not required")
            || lower.contains("reboot is not required")
            || lower.contains("no restart")
            || lower.contains("no reboot")
            || lower.contains("not require a restart")
            || lower.contains("not require a reboot")
            || lower.contains("without restarting");
        if is_negative {
            continue;
        }
        let is_positive = line.contains("需要重新启动")
            || line.contains("请重新启动")
            || line.contains("重新启动计算机")
            || line.contains("重新启动系统")
            || line.contains("将在下次重新启动时生效")
            || line.contains("建议重启")
            || lower.contains("restart required")
            || lower.contains("reboot required")
            || lower.contains("restart the computer")
            || lower.contains("restart windows")
            || lower.contains("must restart")
            || lower.contains("next time you reboot");
        if is_positive {
            return true;
        }
    }
    false
}

fn summarize_repair_output(op: &str, code: i32, output: &str) -> (String, bool) {
    let lower = output.to_ascii_lowercase();
    let reboot = detect_reboot_recommended(op, code, output);
    let summary = match op {
        "dism_check" => {
            if code != 0 {
                format!("DISM 快速体检未成功（返回码 {code}），请展开输出查看详情。")
            } else if output.contains("未检测到组件存储损坏")
                || lower.contains("no component store corruption")
            {
                "系统映像健康，未检测到组件存储损坏。".into()
            } else if output.contains("可修复") || lower.contains("repairable") {
                "检测到组件存储可修复问题，建议继续执行「DISM 修复系统映像」。".into()
            } else {
                "DISM 快速体检已完成，请展开查看详情。".into()
            }
        }
        "dism_scan" => {
            if code != 0 {
                format!("DISM 深度扫描未成功（返回码 {code}），请展开输出查看详情。")
            } else if output.contains("未检测到组件存储损坏")
                || lower.contains("no component store corruption")
            {
                "深度扫描完成：系统映像完好无损。".into()
            } else if output.contains("可修复") || lower.contains("repairable") {
                "深度扫描发现损坏（可修复），建议执行「DISM 修复系统映像」。".into()
            } else {
                "DISM 深度扫描已完成。".into()
            }
        }
        "dism_restore" => {
            if code == 0 || code == 3010 {
                "DISM 映像修复已完成，建议顺手再跑一次 SFC 校验或重启电脑。".into()
            } else {
                format!(
                    "DISM 修复未成功（返回码 {code}，可能是网络访问 Windows Update 受阻，请展开详情）。"
                )
            }
        }
        "sfc_scan" => {
            if output.contains("无法修复") || lower.contains("unable to fix") {
                format!("SFC 发现部分文件无法直接修复（返回码 {code}），建议先执行「DISM 修复系统映像」再重试 SFC。")
            } else if output.contains("成功修复") || lower.contains("successfully repaired") {
                "SFC 已发现损坏的系统文件并成功修复，建议重启电脑生效。".into()
            } else if code != 0 && code != 3010 {
                format!("SFC 扫描未成功结束（返回码 {code}），请展开查看详细输出。")
            } else if output.contains("未找到任何完整性冲突")
                || lower.contains("did not find any integrity violations")
            {
                "SFC 校验完成：所有系统文件完整，未发现损坏。".into()
            } else {
                format!("SFC 扫描结束（返回码 {code}），请查看详细输出。")
            }
        }
        "winsxs_analyze" => {
            if code != 0 {
                format!("WinSxS 分析未成功（返回码 {code}），请展开输出查看详情。")
            } else if output.contains("组件存储清理建议: 是")
                || output.contains("组件存储清理建议 : 是")
                || lower.contains("cleanup recommended : yes")
            {
                "分析完成：系统建议清理 WinSxS 旧更新组件以回收空间。".into()
            } else if output.contains("组件存储清理建议: 否")
                || output.contains("组件存储清理建议 : 否")
                || lower.contains("cleanup recommended : no")
            {
                "分析完成：当前 WinSxS 组件存储较干净，暂无需清理。".into()
            } else {
                "WinSxS 分析已完成，请展开查看实际占用与可回收包数量。".into()
            }
        }
        "winsxs_cleanup" => {
            if code == 0 || code == 3010 {
                "WinSxS 旧更新组件清理已完成。".into()
            } else {
                format!("WinSxS 清理未成功（返回码 {code}），请展开输出查看详情。")
            }
        }
        _ => {
            if code == 0 || code == 3010 {
                format!("操作完成（返回码 {code}）。")
            } else {
                format!("操作未完全成功（返回码 {code}），请展开查看详细输出。")
            }
        }
    };
    (summary, reboot)
}

/// Queries live Windows service `(state, start_mode)` via Win32 SCM (`services::enum_services_native`).
fn query_service_info_native(service_name: &str) -> Option<(String, String)> {
    #[cfg(windows)]
    {
        let list = crate::core::services::enum_services_native().ok()?;
        list.into_iter()
            .find(|(name, ..)| name.eq_ignore_ascii_case(service_name))
            .map(|(_, _, _, state, start_raw, ..)| (state, start_raw))
    }
    #[cfg(not(windows))]
    {
        let _ = service_name;
        None
    }
}

fn wait_for_service_state(service_name: &str, wanted_states: &[&str], timeout: Duration) -> Option<String> {
    let deadline = Instant::now() + timeout;
    loop {
        let cur = query_service_info_native(service_name).map(|(st, _)| st);
        if let Some(ref st) = cur {
            if wanted_states.iter().any(|w| st.eq_ignore_ascii_case(w)) {
                return cur;
            }
        } else {
            return None;
        }
        if Instant::now() >= deadline {
            return cur;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn run_wu_reset_elevated(started: Instant, label: &str) -> SystemRepairResult {
    let mut logs = Vec::new();
    let stop_order = ["UsoSvc", "bits", "wuauserv", "cryptsvc"];
    let start_order = ["cryptsvc", "bits", "wuauserv", "UsoSvc"];

    // Capture initial running services so we know which ones must recover cleanly.
    let mut was_running: HashMap<&str, bool> = HashMap::new();
    for &svc in &stop_order {
        let running = query_service_info_native(svc)
            .map(|(st, _)| st.eq_ignore_ascii_case("Running"))
            .unwrap_or(false);
        was_running.insert(svc, running);
    }

    let mut stopped_map: HashMap<&str, bool> = HashMap::new();
    for &svc in &stop_order {
        match query_service_info_native(svc) {
            None => {
                logs.push(format!("stop {svc}: 服务不存在，已跳过"));
                stopped_map.insert(svc, true);
            }
            Some((ref st, _)) if st.eq_ignore_ascii_case("Stopped") => {
                logs.push(format!("stop {svc}: 已处于停止状态"));
                stopped_map.insert(svc, true);
            }
            Some(_) => {
                let r = win_util::run_hidden_oem_timeout(
                    "net.exe",
                    &["stop", svc, "/y"],
                    Duration::from_secs(20),
                );
                let final_st =
                    wait_for_service_state(svc, &["Stopped"], Duration::from_secs(10));
                let is_stopped = final_st
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("Stopped"));
                stopped_map.insert(svc, is_stopped);
                logs.push(format!(
                    "stop {svc}: {} -> SCM状态={}",
                    r.map(|o| format!("code {}", o.code))
                        .unwrap_or_else(|e| e.to_string()),
                    final_st.as_deref().unwrap_or("Unknown")
                ));
            }
        }
    }

    let sysroot = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let sd_dl = PathBuf::from(&sysroot).join(r"SoftwareDistribution\Download");
    let cat2 = PathBuf::from(&sysroot).join(r"System32\catroot2");

    let mut cleaned_sd = 0u64;
    let mut catroot_warning = false;

    if *stopped_map.get("wuauserv").unwrap_or(&false) {
        if win_util::is_reparse_point_or_symlink(&sd_dl) {
            logs.push("警告：SoftwareDistribution\\Download 为重解析点/符号链接，已安全跳过".into());
        } else {
            let (r1, s1) = clear_dir_best_effort(&sd_dl);
            cleaned_sd = r1;
            logs.push(format!(
                "清理 SoftwareDistribution\\Download: 删除 {r1}，跳过 {s1}"
            ));
        }
    } else {
        logs.push("警告：wuauserv 未完全停止，已跳过清理 SoftwareDistribution\\Download".into());
    }

    // CRITICAL: Only rename `catroot2` -> `catroot2.bak.<ts>` when `cryptsvc` is VERIFIED STOPPED via SCM!
    // Never delete individual files inside catroot2 while cryptsvc is running (corrupts ESE signature catalog).
    if *stopped_map.get("cryptsvc").unwrap_or(&false) {
        if cat2.exists() {
            if win_util::is_reparse_point_or_symlink(&cat2) {
                catroot_warning = true;
                logs.push("警告：System32\\catroot2 为重解析点/符号链接，已安全跳过".into());
            } else {
                let ts = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let bak = PathBuf::from(&sysroot).join(format!(r"System32\catroot2.bak.{ts}"));
                match std::fs::rename(&cat2, &bak) {
                    Ok(()) => {
                        logs.push(format!(
                            "已安全重命名 System32\\catroot2 -> {}（Windows 将自动重建全新签名目录库）",
                            bak.display()
                        ));
                    }
                    Err(e) => {
                        catroot_warning = true;
                        logs.push(format!(
                            "警告：重命名 System32\\catroot2 失败（{e}），已完整保留原目录未做破坏性删除"
                        ));
                    }
                }
            }
        } else {
            logs.push("System32\\catroot2 目录不存在，无需重置".into());
        }
    } else {
        catroot_warning = true;
        logs.push(
            "警告：cryptsvc 服务未能完全停止，为防止损坏 Windows 签名目录数据库，已跳过 System32\\catroot2"
                .into(),
        );
    }

    let mut failed_restarts: Vec<&str> = Vec::new();
    for &svc in &start_order {
        let Some((cur_st, start_mode)) = query_service_info_native(svc) else {
            continue;
        };
        if start_mode.eq_ignore_ascii_case("Disabled") {
            logs.push(format!("start {svc}: 服务当前为禁用状态，跳过启动"));
            continue;
        }
        let must_run = matches!(svc, "cryptsvc" | "wuauserv")
            || *was_running.get(svc).unwrap_or(&false);
        if cur_st.eq_ignore_ascii_case("Running") {
            logs.push(format!("start {svc}: 已处于运行状态"));
            continue;
        }
        let r = win_util::run_hidden_oem_timeout(
            "net.exe",
            &["start", svc],
            Duration::from_secs(25),
        );
        let final_st = wait_for_service_state(
            svc,
            &["Running", "Start Pending"],
            Duration::from_secs(8),
        );
        let is_up = final_st.as_deref().is_some_and(|s| {
            s.eq_ignore_ascii_case("Running") || s.eq_ignore_ascii_case("Start Pending")
        });
        logs.push(format!(
            "start {svc}: {} -> SCM状态={}",
            r.map(|o| format!("code {}", o.code))
                .unwrap_or_else(|e| e.to_string()),
            final_st.as_deref().unwrap_or("Unknown")
        ));
        if must_run && !is_up {
            failed_restarts.push(svc);
        }
    }

    let exit_code = if failed_restarts.is_empty() { 0 } else { 1 };
    let summary = if !failed_restarts.is_empty() {
        format!(
            "Windows 更新缓存重置未完全成功：以下关键服务重启失败（{}），请展开详情或重启电脑。",
            failed_restarts.join(", ")
        )
    } else if catroot_warning {
        format!(
            "已清理更新下载缓存（{cleaned_sd} 个文件）并恢复更新服务（注意：catroot2 已跳过或保留，详情见输出）。"
        )
    } else {
        format!(
            "已安全重置 Windows 更新缓存（清理下载缓存 {cleaned_sd} 个文件并安全备份重建 catroot2），更新服务已全部恢复运行。"
        )
    };

    SystemRepairResult {
        op: "wu_reset".into(),
        label: label.into(),
        exit_code,
        elapsed_secs: started.elapsed().as_secs(),
        summary,
        output: logs.join("\n"),
        reboot_recommended: true,
    }
}

const SEARCH_APPX_NAMES: [&str; 5] = [
    "MicrosoftWindows.Client.CBS",
    "Microsoft.Windows.StartMenuExperienceHost",
    "Microsoft.StartExperiencesApp",
    "Microsoft.Windows.Search",
    "Microsoft.BingSearch",
];

fn query_search_appx_manifests(all_users: bool) -> HashMap<String, String> {
    let flag = if all_users { " -AllUsers" } else { "" };
    let names_ps = SEARCH_APPX_NAMES
        .iter()
        .map(|n| format!("'{n}'"))
        .collect::<Vec<_>>()
        .join(",");
    let ps = format!(
        r#"
$targets = @({names_ps})
$list = @(Get-AppxPackage{flag} -ErrorAction SilentlyContinue |
  Where-Object {{ $targets -contains $_.Name -and $_.InstallLocation }} |
  ForEach-Object {{
    [PSCustomObject]@{{
      name = [string]$_.Name
      loc = [string]$_.InstallLocation
    }}
  }})
@($list) | ConvertTo-Json -Compress
"#
    );
    let mut map = HashMap::new();
    let Ok(out) = win_util::run_powershell_utf8_timeout(&ps, Duration::from_secs(45)) else {
        return map;
    };
    let trimmed = out.stdout.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return map;
    }
    let vals: Vec<Value> = match serde_json::from_str::<Value>(trimmed) {
        Ok(Value::Array(a)) => a,
        Ok(v @ Value::Object(_)) => vec![v],
        _ => Vec::new(),
    };
    for v in vals {
        let name = v["name"].as_str().unwrap_or("").trim();
        let loc = v["loc"].as_str().unwrap_or("").trim();
        if !name.is_empty() && !loc.is_empty() {
            let manifest = Path::new(loc).join("AppXManifest.xml");
            if manifest.is_file() {
                map.entry(name.to_ascii_lowercase())
                    .or_insert_with(|| manifest.to_string_lossy().into_owned());
            }
        }
    }
    map
}

/// Phase 1 (Elevated) of `taskbar_search_repair`:
/// 1. Delete `DisableSearchBoxSuggestions` in HKCU, caller `HKEY_USERS\<sid>`, and HKLM Policies (NEVER writes 0; NEVER touches UCPD `BingSearchEnabled`).
/// 2. Restore `WSearch` service from Disabled/Stopped.
/// 3. Query `-AllUsers` staged Appx manifests (read-only) to hand off to non-elevated Phase 2.
fn taskbar_search_repair_phase1_elevated(caller_sid: Option<&str>) -> AppResult<Value> {
    let mut logs: Vec<String> = vec!["=== 阶段 1：提权清理搜索策略与恢复 WSearch 服务 ===".into()];
    let mut policy_ok = true;

    #[cfg(windows)]
    {
        use crate::core::types::RegHive;
        use crate::core::win_util::reg;

        const HKCU_POL: &str = r"Software\Policies\Microsoft\Windows\Explorer";
        const HKLM_POL: &str = r"SOFTWARE\Policies\Microsoft\Windows\Explorer";
        const VAL: &str = "DisableSearchBoxSuggestions";

        let hkcu_had = reg::read_dword(RegHive::Hkcu, HKCU_POL, VAL, false).is_some();
        match reg::delete_value(RegHive::Hkcu, HKCU_POL, VAL, false) {
            Ok(()) => {
                if hkcu_had {
                    logs.push("已删除 HKCU\\...\\Explorer\\DisableSearchBoxSuggestions".into());
                } else {
                    logs.push("HKCU\\...\\Explorer\\DisableSearchBoxSuggestions 未设置（正常）".into());
                }
            }
            Err(e) => {
                policy_ok = false;
                logs.push(format!("清理 HKCU DisableSearchBoxSuggestions 失败: {e}"));
            }
        }

        if let Some(sid) = caller_sid {
            let worker_sid = win_util::current_user_sid_string();
            if worker_sid.as_deref() != Some(sid) {
                let hku_had = reg::read_dword_hkuser(sid, HKCU_POL, VAL)
                    .ok()
                    .flatten()
                    .is_some();
                match reg::delete_value_hkuser(sid, HKCU_POL, VAL) {
                    Ok(()) => {
                        if hku_had {
                            logs.push(format!(
                                "已删除 HKEY_USERS\\{sid}\\...\\Explorer\\DisableSearchBoxSuggestions"
                            ));
                        } else {
                            logs.push(format!(
                                "HKEY_USERS\\{sid}\\...\\Explorer\\DisableSearchBoxSuggestions 未设置（正常）"
                            ));
                        }
                    }
                    Err(e) => {
                        policy_ok = false;
                        logs.push(format!(
                            "清理 HKEY_USERS\\{sid} DisableSearchBoxSuggestions 失败: {e}"
                        ));
                    }
                }
            }
        }

        if let Some(hklm_val) = reg::read_dword(RegHive::Hklm, HKLM_POL, VAL, false) {
            match reg::delete_value(RegHive::Hklm, HKLM_POL, VAL, false) {
                Ok(()) => logs.push(format!(
                    "已删除 HKLM\\...\\Explorer\\DisableSearchBoxSuggestions（原值 {hklm_val}）"
                )),
                Err(e) => {
                    policy_ok = false;
                    logs.push(format!("清理 HKLM DisableSearchBoxSuggestions 失败: {e}"));
                }
            }
        } else {
            logs.push("HKLM\\...\\Explorer\\DisableSearchBoxSuggestions 未设置（正常）".into());
        }
    }
    #[cfg(not(windows))]
    {
        let _ = caller_sid;
    }

    // Step 2: Restore WSearch service if Disabled or Stopped.
    let mut wsearch_ok = true;
    match query_service_info_native("WSearch") {
        Some((state, start_mode)) => {
            if start_mode.eq_ignore_ascii_case("Disabled") {
                match win_util::run_hidden_oem_timeout(
                    "sc.exe",
                    &["config", "WSearch", "start=", "delayed-auto"],
                    Duration::from_secs(15),
                ) {
                    Ok(o) if o.code == 0 => {
                        logs.push("已将 WSearch 启动类型从「已禁用」恢复为「自动（延迟启动）」".into());
                    }
                    Ok(o) => {
                        wsearch_ok = false;
                        logs.push(format!("恢复 WSearch 启动类型失败（code {}）", o.code));
                    }
                    Err(e) => {
                        wsearch_ok = false;
                        logs.push(format!("恢复 WSearch 启动类型失败: {e}"));
                    }
                }
            } else {
                logs.push(format!("WSearch 启动类型正常 ({start_mode})"));
            }

            if !state.eq_ignore_ascii_case("Running")
                && !state.eq_ignore_ascii_case("Start Pending")
            {
                let start_res = win_util::run_hidden_oem_timeout(
                    "sc.exe",
                    &["start", "WSearch"],
                    Duration::from_secs(20),
                );
                let final_st = wait_for_service_state(
                    "WSearch",
                    &["Running", "Start Pending"],
                    Duration::from_secs(8),
                );
                let up = final_st.as_deref().is_some_and(|s| {
                    s.eq_ignore_ascii_case("Running") || s.eq_ignore_ascii_case("Start Pending")
                });
                if !up {
                    wsearch_ok = false;
                }
                logs.push(format!(
                    "启动 WSearch: {} -> SCM状态={}",
                    start_res
                        .map(|o| format!("code {}", o.code))
                        .unwrap_or_else(|e| e.to_string()),
                    final_st.as_deref().unwrap_or("Unknown")
                ));
            } else {
                logs.push(format!("WSearch 服务运行正常 ({state})"));
            }
        }
        None => {
            wsearch_ok = false;
            logs.push("警告：未能从 SCM 查询到 WSearch 服务".into());
        }
    }

    // Step 3: Read-only scan of staged -AllUsers Appx manifests for Phase 2.
    let staged = query_search_appx_manifests(true);
    logs.push(format!(
        "阶段 1 检测到 {} 个已暂存的搜索/开始菜单 Appx 清单",
        staged.len()
    ));

    Ok(json!({
        "phase": 1,
        "policyOk": policy_ok,
        "wsearchOk": wsearch_ok,
        "stagedManifests": staged,
        "logs": logs,
    }))
}

fn register_appx_manifest_non_elevated(manifest_path: &str) -> AppResult<()> {
    let expr = win_util::ps_utf8_expr(manifest_path);
    let script = format!(
        "$m = {expr}; Add-AppxPackage -DisableDevelopmentMode -Register $m -ErrorAction Stop"
    );
    let out = win_util::run_powershell_utf8_timeout(&script, Duration::from_secs(60))?;
    if out.code != 0 {
        let err = if !out.stderr.trim().is_empty() {
            out.stderr.trim()
        } else {
            out.stdout.trim()
        };
        return Err(AppError::System(err.to_string()));
    }
    Ok(())
}

/// Executes `taskbar_search_repair` in two clean phases:
/// - Phase 1 (Elevated): policy deletion + `WSearch` service recovery + read-only `-AllUsers` manifest scan.
/// - Phase 2 (Non-Elevated, caller desktop session): stop `SearchHost.exe`, re-register staged manifests +
///   restore `Microsoft.BingSearch` (RegisterByFamilyName / manifest / winget msstore fallback), clear
///   `AC\INetCache` skipping reparse points, terminate `SearchHost.exe` so Windows respawns it fresh.
fn run_taskbar_search_repair_two_phase(ctx: &ExecutionContext<'_>) -> AppResult<SystemRepairResult> {
    let started = Instant::now();
    let op_arg = match win_util::current_user_sid_string() {
        Some(sid) => format!("taskbar_search_repair|{sid}"),
        None => "taskbar_search_repair".to_string(),
    };
    let p1 = ctx
        .elevated
        .execute(ElevatedCommand::SystemRepairOp { op: op_arg })?;

    let policy_ok = p1["policyOk"].as_bool().unwrap_or(false);
    let wsearch_ok = p1["wsearchOk"].as_bool().unwrap_or(false);
    let mut logs: Vec<String> = p1["logs"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let mut staged_manifests: HashMap<String, String> = HashMap::new();
    if let Some(obj) = p1["stagedManifests"].as_object() {
        for (k, v) in obj {
            if let Some(path) = v.as_str() {
                staged_manifests.insert(k.to_ascii_lowercase(), path.to_string());
            }
        }
    }

    logs.push("=== 阶段 2：在当前桌面用户会话重注册搜索组件与清理缓存 ===".into());

    // Step 2.1: Stop SearchHost.exe (best-effort; never manually spawn SearchHost or elevated explorer).
    let _ = win_util::run_hidden_oem_timeout(
        "taskkill.exe",
        &["/F", "/IM", "SearchHost.exe"],
        Duration::from_secs(10),
    );
    std::thread::sleep(Duration::from_millis(400));
    logs.push("已尝试结束 SearchHost.exe（待修复完成后由系统自动以当前用户会话重启）".into());

    // Step 2.2: Re-register core Search / Start Appx manifests for current user.
    let user_manifests = query_search_appx_manifests(false);
    let mut client_cbs_ok = false;
    let mut found_client_cbs = false;
    for core_name in [
        "MicrosoftWindows.Client.CBS",
        "Microsoft.Windows.StartMenuExperienceHost",
        "Microsoft.StartExperiencesApp",
        "Microsoft.Windows.Search",
    ] {
        let key = core_name.to_ascii_lowercase();
        let manifest = user_manifests
            .get(&key)
            .or_else(|| staged_manifests.get(&key));
        let Some(manifest_path) = manifest else {
            continue;
        };
        if core_name == "MicrosoftWindows.Client.CBS" {
            found_client_cbs = true;
        }
        match register_appx_manifest_non_elevated(manifest_path) {
            Ok(()) => {
                if core_name == "MicrosoftWindows.Client.CBS" {
                    client_cbs_ok = true;
                }
                logs.push(format!("已重新注册 {core_name}"));
            }
            Err(e) => {
                logs.push(format!("重注册 {core_name} 提示: {e}"));
            }
        }
    }
    if !found_client_cbs {
        // Legacy Win10 builds without Client.CBS should not fail solely on its absence.
        client_cbs_ok = true;
    }

    // Step 2.3: Restore Microsoft.BingSearch if missing (or re-register if present).
    let bing_key = "microsoft.bingsearch";
    let mut bing_ok = false;
    let mut needs_manual_store = false;

    if let Some(user_bing) = user_manifests.get(bing_key) {
        match register_appx_manifest_non_elevated(user_bing) {
            Ok(()) => {
                bing_ok = true;
                logs.push("已重新注册当前用户的 Microsoft.BingSearch".into());
            }
            Err(e) => {
                logs.push(format!("重注册当前用户 Microsoft.BingSearch 失败: {e}"));
            }
        }
    } else if let Some(staged_bing) = staged_manifests.get(bing_key) {
        match register_appx_manifest_non_elevated(staged_bing) {
            Ok(()) => {
                bing_ok = true;
                logs.push("已从系统暂存清单恢复注册 Microsoft.BingSearch".into());
            }
            Err(e) => {
                logs.push(format!("从暂存清单恢复 Microsoft.BingSearch 失败: {e}"));
            }
        }
    }

    if !bing_ok {
        // Try official RegisterByFamilyName first before falling back to WinGet MS Store install.
        let reg_fam = win_util::run_powershell_utf8_timeout(
            "Add-AppxPackage -RegisterByFamilyName -MainPackage Microsoft.BingSearch_8wekyb3d8bbwe -ErrorAction Stop",
            Duration::from_secs(60),
        );
        match reg_fam {
            Ok(o) if o.code == 0 => {
                bing_ok = true;
                logs.push("已通过 RegisterByFamilyName 恢复 Microsoft.BingSearch_8wekyb3d8bbwe".into());
            }
            Ok(o) => {
                logs.push(format!(
                    "RegisterByFamilyName 未找到本地暂存包（code {}），尝试通过 WinGet 从微软商店装回…",
                    o.code
                ));
            }
            Err(e) => {
                logs.push(format!(
                    "RegisterByFamilyName 失败（{e}），尝试通过 WinGet 从微软商店装回…"
                ));
            }
        }
    }

    if !bing_ok {
        let wg = win_util::run_hidden_utf8_timeout(
            "winget.exe",
            &[
                "install",
                "--id",
                "9NZBF4GT040C",
                "--source",
                "msstore",
                "--accept-package-agreements",
                "--accept-source-agreements",
                "--disable-interactivity",
            ],
            Duration::from_secs(180),
        );
        match wg {
            Ok(o) if o.code == 0 || o.code == 3010 => {
                bing_ok = true;
                logs.push("已通过 WinGet (msstore: 9NZBF4GT040C) 成功装回 Microsoft.BingSearch".into());
            }
            Ok(o) => {
                needs_manual_store = true;
                logs.push(format!(
                    "WinGet 装回 Microsoft.BingSearch 失败（返回码 {}）：{} {}",
                    o.code,
                    o.stdout.trim(),
                    o.stderr.trim()
                ));
                logs.push(
                    "请点击界面中的商店链接手动装回：ms-windows-store://pdp/?productid=9NZBF4GT040C"
                        .into(),
                );
            }
            Err(e) => {
                needs_manual_store = true;
                logs.push(format!("无法调用 WinGet 装回 Microsoft.BingSearch：{e}"));
                logs.push(
                    "请点击界面中的商店链接手动装回：ms-windows-store://pdp/?productid=9NZBF4GT040C"
                        .into(),
                );
            }
        }
    }

    // Step 2.4: Best-effort clear SearchHost WebView cache `AC\INetCache` (skipping reparse points;
    // NEVER touch `Settings\settings.dat`!).
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let inet_cache = PathBuf::from(&local)
            .join(r"Packages\MicrosoftWindows.Client.CBS_cw5n1h2txyewy\AC\INetCache");
        if inet_cache.exists() {
            if win_util::is_reparse_point_or_symlink(&inet_cache) {
                logs.push("跳过 SearchHost 缓存目录（检测到符号链接/重解析点）".into());
            } else {
                let (r, s) = clear_dir_best_effort(&inet_cache);
                logs.push(format!(
                    "已清理 SearchHost WebView 缓存 (AC\\INetCache)：删除 {r} 个文件，跳过 {s} 个占用文件"
                ));
            }
        }
    }

    // Step 2.5: Terminate SearchHost.exe once more so Windows auto-respawns it fresh in current user session.
    let _ = win_util::run_hidden_oem_timeout(
        "taskkill.exe",
        &["/F", "/IM", "SearchHost.exe"],
        Duration::from_secs(10),
    );
    logs.push("已触发 SearchHost.exe 重置，请点击任务栏搜索框测试是否已恢复正常".into());

    let all_ok = policy_ok && wsearch_ok && client_cbs_ok && bing_ok;
    let exit_code = if all_ok { 0 } else { 1 };
    let summary = if all_ok {
        "任务栏搜索修复完成：已清理残留禁用策略、确保 WSearch 服务运行、重新注册 SearchHost / BingSearch 组件并清理搜索缓存。".into()
    } else if needs_manual_store {
        "已清理策略并恢复搜索服务，但 Microsoft.BingSearch 曾被全用户卸载且 WinGet 装回失败，请点击下方「Microsoft Store」按钮手动装回后重试搜索。".into()
    } else {
        "任务栏搜索修复已执行，但部分步骤未完全成功（请展开详细输出排查，必要时重启电脑）。".into()
    };

    Ok(SystemRepairResult {
        op: "taskbar_search_repair".into(),
        label: "修复任务栏搜索 (SearchHost)".into(),
        exit_code,
        elapsed_secs: started.elapsed().as_secs(),
        summary,
        output: logs.join("\n"),
        reboot_recommended: !all_ok,
    })
}

/// Server-side validated elevated execution entry for `ElevatedCommand::SystemRepairOp`.
pub fn system_repair_direct(op: &str) -> AppResult<Value> {
    let (base_op, caller_sid) = parse_repair_op_and_sid(op)?;
    if base_op == "icon_cache_rebuild" {
        return Err(AppError::InvalidInput(
            "图标缓存重建必须在当前用户会话中非提权执行，禁止在提权 Worker 中启动高权限资源管理器"
                .into(),
        ));
    }
    let meta = find_repair_meta(base_op)?;
    let started = Instant::now();

    if base_op == "taskbar_search_repair" {
        return taskbar_search_repair_phase1_elevated(caller_sid);
    }

    let res = match base_op {
        "dism_check" => {
            let out = win_util::run_hidden_oem(
                "dism.exe",
                &["/Online", "/Cleanup-Image", "/CheckHealth"],
            )?;
            let text = truncate_output(&format!("{}\n{}", out.stdout, out.stderr), 6000);
            let (summary, reboot) = summarize_repair_output(base_op, out.code, &text);
            SystemRepairResult {
                op: base_op.into(),
                label: meta.label.into(),
                exit_code: out.code,
                elapsed_secs: started.elapsed().as_secs(),
                summary,
                output: text,
                reboot_recommended: reboot,
            }
        }
        "dism_scan" => {
            let out = win_util::run_hidden_oem(
                "dism.exe",
                &["/Online", "/Cleanup-Image", "/ScanHealth"],
            )?;
            let text = truncate_output(&format!("{}\n{}", out.stdout, out.stderr), 6000);
            let (summary, reboot) = summarize_repair_output(base_op, out.code, &text);
            SystemRepairResult {
                op: base_op.into(),
                label: meta.label.into(),
                exit_code: out.code,
                elapsed_secs: started.elapsed().as_secs(),
                summary,
                output: text,
                reboot_recommended: reboot,
            }
        }
        "dism_restore" => {
            let out = win_util::run_hidden_oem(
                "dism.exe",
                &["/Online", "/Cleanup-Image", "/RestoreHealth"],
            )?;
            let text = truncate_output(&format!("{}\n{}", out.stdout, out.stderr), 8000);
            let (summary, reboot) = summarize_repair_output(base_op, out.code, &text);
            SystemRepairResult {
                op: base_op.into(),
                label: meta.label.into(),
                exit_code: out.code,
                elapsed_secs: started.elapsed().as_secs(),
                summary,
                output: text,
                reboot_recommended: reboot,
            }
        }
        "sfc_scan" => {
            let (code, raw) = run_sfc_scannow()?;
            let text = truncate_output(&raw, 8000);
            let (summary, reboot) = summarize_repair_output(base_op, code, &text);
            let rec = reboot
                || text.contains("成功修复")
                || text.to_ascii_lowercase().contains("successfully repaired");
            SystemRepairResult {
                op: base_op.into(),
                label: meta.label.into(),
                exit_code: code,
                elapsed_secs: started.elapsed().as_secs(),
                summary,
                output: text,
                reboot_recommended: rec,
            }
        }
        "winsxs_analyze" => {
            let out = win_util::run_hidden_oem(
                "dism.exe",
                &["/Online", "/Cleanup-Image", "/AnalyzeComponentStore"],
            )?;
            let text = truncate_output(&format!("{}\n{}", out.stdout, out.stderr), 6000);
            let (summary, reboot) = summarize_repair_output(base_op, out.code, &text);
            SystemRepairResult {
                op: base_op.into(),
                label: meta.label.into(),
                exit_code: out.code,
                elapsed_secs: started.elapsed().as_secs(),
                summary,
                output: text,
                reboot_recommended: reboot,
            }
        }
        "winsxs_cleanup" => {
            let out = win_util::run_hidden_oem(
                "dism.exe",
                &["/Online", "/Cleanup-Image", "/StartComponentCleanup"],
            )?;
            let text = truncate_output(&format!("{}\n{}", out.stdout, out.stderr), 6000);
            let (summary, reboot) = summarize_repair_output(base_op, out.code, &text);
            SystemRepairResult {
                op: base_op.into(),
                label: meta.label.into(),
                exit_code: out.code,
                elapsed_secs: started.elapsed().as_secs(),
                summary,
                output: text,
                reboot_recommended: reboot,
            }
        }
        "wu_reset" => run_wu_reset_elevated(started, meta.label),
        _ => return Err(AppError::InvalidInput(format!("不支持的修复项: {base_op}"))),
    };

    Ok(serde_json::to_value(res)?)
}

pub struct SystemRepairAction;

impl ActionHandler for SystemRepairAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "system.repair.run".into(),
            module: "system".into(),
            title: "执行系统健康检测与修复".into(),
            description: "运行 DISM、SFC 系统文件校验、WinSxS 清理、图标缓存重建、任务栏搜索修复或 Windows 更新组件重置".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: false,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let op = input["op"]
            .as_str()
            .ok_or_else(|| AppError::InvalidInput("缺少修复项 op".into()))?;
        let meta = find_repair_meta(op)?;
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: meta.label.into(),
            summary: meta.preview.into(),
            requires_elevation: meta.needs_elevation,
            risk: meta.risk,
            before: json!({ "op": op }),
            after: json!({ "executed": true }),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let op = input["op"]
            .as_str()
            .ok_or_else(|| AppError::InvalidInput("缺少修复项 op".into()))?;
        let meta = find_repair_meta(op)?;
        let (val, used_elev) = match op {
            "icon_cache_rebuild" => (serde_json::to_value(rebuild_icon_cache_local()?)?, false),
            "taskbar_search_repair" => (
                serde_json::to_value(run_taskbar_search_repair_two_phase(ctx)?)?,
                true,
            ),
            "dism_check"
            | "dism_scan"
            | "dism_restore"
            | "sfc_scan"
            | "winsxs_analyze"
            | "winsxs_cleanup"
            | "wu_reset" => (
                ctx.elevated
                    .execute(ElevatedCommand::SystemRepairOp { op: op.into() })?,
                true,
            ),
            _ => return Err(AppError::InvalidInput(format!("不支持的系统修复项: {op}"))),
        };
        let exit_code = val["exitCode"].as_i64().unwrap_or(0);
        let summary = val["summary"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| {
                if exit_code == 0 || exit_code == 3010 {
                    format!("已完成「{}」", meta.label)
                } else {
                    format!("「{}」未完全成功（返回码 {exit_code}）", meta.label)
                }
            });
        Ok((summary, val, used_elev))
    }
}

// ==================== BSOD & System Crash Log Reader (Read-Only) ====================

pub fn lookup_bsod_stop_code(code: &str) -> (&'static str, &'static str) {
    let norm = normalize_hex_code(code);
    match norm.as_str() {
        "0x0000000A" => (
            "IRQL_NOT_LESS_OR_EQUAL",
            "驱动或内核程序访问了非法内存地址。优先排查最近更新的显卡/网卡/声卡驱动，或内存 XMP 超频是否稳定。",
        ),
        "0x0000001A" => (
            "MEMORY_MANAGEMENT",
            "内存管理严重错误。常见原因：内存条 XMP/手动超频不稳、金手指接触不良或硬盘坏道，建议跑一次 Windows 内存诊断。",
        ),
        "0x0000001E" => (
            "KMODE_EXCEPTION_NOT_HANDLED",
            "内核模式未处理异常，多由第三方驱动或安全软件/反作弊驱动冲突引起。",
        ),
        "0x0000003B" => (
            "SYSTEM_SERVICE_EXCEPTION",
            "系统服务异常，常见于显卡驱动、录屏/虚拟屏驱动或游戏反作弊程序冲突，建议更新或回退显卡驱动。",
        ),
        "0x00000050" => (
            "PAGE_FAULT_IN_NONPAGED_AREA",
            "请求的内存页不存在。常见于内存不稳定、驱动缺陷、杀毒软件冲突或 NTFS 分区错误。",
        ),
        "0x0000007A" => (
            "KERNEL_DATA_INPAGE_ERROR",
            "无法从硬盘页面文件读回内核数据，重点检查 SSD 健康度（SMART）与主板插槽。",
        ),
        "0x0000007E" => (
            "SYSTEM_THREAD_EXCEPTION_NOT_HANDLED",
            "系统线程异常，通常与显卡/音频/芯片组驱动或 BIOS 兼容性有关。",
        ),
        "0x0000009F" => (
            "DRIVER_POWER_STATE_FAILURE",
            "驱动电源状态切换超时（常在睡眠/唤醒/关机时触发）。优先排查网卡、USB 设备或显卡驱动的省电设置。",
        ),
        "0x000000D1" => (
            "DRIVER_IRQL_NOT_LESS_OR_EQUAL",
            "明确指向某个驱动在高优先级访问了错误内存，常见于网卡、Wi-Fi、VPN 或虚拟声卡驱动。",
        ),
        "0x000000EF" => (
            "CRITICAL_PROCESS_DIED",
            "Windows 核心关键进程意外终止。建议先运行 SFC / DISM 修复系统文件，并排查 SSD 是否掉盘。",
        ),
        "0x00000101" => (
            "CLOCK_WATCHDOG_TIMEOUT",
            "CPU 某个核心未按时响应中断。多见于 CPU 降压/超频不稳、BIOS 版本过旧或供电不足。",
        ),
        "0x00000109" => (
            "CRITICAL_STRUCTURE_CORRUPTION",
            "内核关键数据结构被破坏，常见于过时驱动、内存错误或反作弊/调试驱动冲突。",
        ),
        "0x00000116" => (
            "VIDEO_TDR_FAILURE",
            "显卡驱动无响应且重置失败。建议用 DDU 干净重装显卡驱动、检查显卡供电线与温度，或关闭超频。",
        ),
        "0x00000119" => (
            "VIDEO_SCHEDULER_INTERNAL_ERROR",
            "显卡调度器内部错误，优先排查显卡驱动、DirectX 或显存稳定性。",
        ),
        "0x00000124" => (
            "WHEA_UNCORRECTABLE_ERROR",
            "严重硬件错误（CPU/缓存/PCIe/主板供电）。若开启了 CPU 降压或超频请先恢复 BIOS 默认值，并检查散热。",
        ),
        "0x00000133" => (
            "DPC_WATCHDOG_TIMEOUT",
            "驱动响应卡死超时（常见于 NVMe 固件、Wi-Fi/蓝牙驱动、显卡驱动或 USB 外设）。",
        ),
        "0x00000139" => (
            "KERNEL_SECURITY_CHECK_FAILURE",
            "内核安全检查失败（数据结构损坏），排查近期新装驱动、杀软及内存稳定性。",
        ),
        "0x00000154" => (
            "UNEXPECTED_STORE_EXCEPTION",
            "系统存储/压缩内存异常，重点检查 NVMe SSD 温度、健康度及内存状态，并运行 SFC 检测。",
        ),
        "0x000001D3" => (
            "PDC_WATCHDOG_TIMEOUT",
            "电源设备协调器超时，常与休眠/唤醒或主板芯片组驱动有关。",
        ),
        _ => (
            "未知蓝屏代码",
            "可记录该十六进制停机码与时间点，配合最近安装的软件/驱动或 WinDbg 分析 Minidump 文件定位根因。",
        ),
    }
}

pub fn normalize_hex_code(raw: &str) -> String {
    let trimmed = raw.trim().trim_start_matches("0x").trim_start_matches("0X");
    if let Ok(v) = u32::from_str_radix(trimmed, 16) {
        format!("0x{v:08X}")
    } else {
        raw.trim().to_ascii_uppercase()
    }
}

pub fn extract_first_hex_code(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 2 < bytes.len() {
        if bytes[i] == b'0' && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X') {
            let start = i + 2;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_hexdigit() && end - start < 16 {
                end += 1;
            }
            if end > start {
                let hex = &text[start..end];
                if let Ok(v) = u32::from_str_radix(hex, 16) {
                    if v != 0 {
                        return Some(format!("0x{v:08X}"));
                    }
                }
            }
            i = end;
        } else {
            i += 1;
        }
    }
    None
}

pub fn extract_suspected_module(text: &str) -> Option<String> {
    for raw_tok in text.split(|c: char| {
        c.is_whitespace() || matches!(c, ',' | ';' | ':' | '(' | ')' | '[' | ']' | '"' | '\'' | '，' | '。' | '：')
    }) {
        let tok = raw_tok.trim();
        let file = tok.rsplit(['\\', '/']).next().unwrap_or(tok);
        let lower = file.to_ascii_lowercase();
        if (lower.ends_with(".sys") || lower.ends_with(".exe") || lower.ends_with(".dll"))
            && file.len() >= 5
            && file.len() <= 80
            && !matches!(lower.as_str(), "memory.dmp" | "ntdll.dll" | "kernelbase.dll")
        {
            return Some(file.to_string());
        }
    }
    None
}

fn scan_dump_files(sysroot: &str) -> (String, Vec<MinidumpFileInfo>) {
    let minidump_dir = PathBuf::from(sysroot).join("Minidump");
    let mut dumps = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&minidump_dir) {
        for ent in rd.flatten() {
            let p = ent.path();
            let name = ent.file_name().to_string_lossy().into_owned();
            if !name.to_ascii_lowercase().ends_with(".dmp") {
                continue;
            }
            if let Ok(meta) = ent.metadata() {
                let modified_at = meta
                    .modified()
                    .ok()
                    .map(|t| {
                        let dt: DateTime<Local> = t.into();
                        dt.format("%Y-%m-%d %H:%M:%S").to_string()
                    })
                    .unwrap_or_default();
                dumps.push(MinidumpFileInfo {
                    file_name: name,
                    path: p.to_string_lossy().into_owned(),
                    size_bytes: meta.len(),
                    modified_at,
                    kind: "Minidump 小型转储".into(),
                });
            }
        }
    }
    let full_dmp = PathBuf::from(sysroot).join("MEMORY.DMP");
    let full_str = full_dmp.to_string_lossy().into_owned();
    if let Some(sz) = win_util::locked_file_size(&full_str) {
        if sz > 0 {
            let modified_at = std::fs::metadata(&full_dmp)
                .ok()
                .and_then(|m| m.modified().ok())
                .map(|t| {
                    let dt: DateTime<Local> = t.into();
                    dt.format("%Y-%m-%d %H:%M:%S").to_string()
                })
                .unwrap_or_default();
            dumps.push(MinidumpFileInfo {
                file_name: "MEMORY.DMP".into(),
                path: full_str,
                size_bytes: sz,
                modified_at,
                kind: "完整内核内存转储".into(),
            });
        }
    }
    dumps.sort_by(|a, b| b.modified_at.cmp(&a.modified_at));
    (minidump_dir.to_string_lossy().into_owned(), dumps)
}

mod exhaustion;

struct RawCrashRow {
    cat: &'static str,
    ts: String,
    ev_id: u32,
    src: String,
    msg: String,
}

fn xml_unescape_basic(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_string();
    }
    raw.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn extract_xml_attr(xml: &str, tag: &str, attr: &str) -> Option<String> {
    let open = format!("<{tag}");
    let start = xml.find(&open)?;
    let rest = &xml[start + open.len()..];
    let tag_end = rest.find('>')?;
    let header = &rest[..tag_end];
    for quote in ['\'', '"'] {
        let needle = format!("{attr}={quote}");
        if let Some(p) = header.find(&needle) {
            let val_rest = &header[p + needle.len()..];
            if let Some(end) = val_rest.find(quote) {
                return Some(xml_unescape_basic(&val_rest[..end]));
            }
        }
    }
    None
}

fn extract_xml_tag_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let start = xml.find(&open)?;
    let after_open = &xml[start + open.len()..];
    // Ensure exact tag name boundary ('>' or whitespace)
    let first = after_open.as_bytes().first().copied()?;
    if first != b'>' && !first.is_ascii_whitespace() {
        return None;
    }
    let gt = after_open.find('>')?;
    let body = &after_open[gt + 1..];
    let close = format!("</{tag}>");
    let end = body.find(&close)?;
    Some(xml_unescape_basic(body[..end].trim()))
}

fn format_event_time_local(iso: &str) -> String {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(iso) {
        return dt
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
    }
    iso.replace('T', " ").chars().take(19).collect()
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut it = s.chars();
    let out: String = it.by_ref().take(max_chars).collect();
    out
}

fn extract_event_data_fallback(xml: &str) -> String {
    let Some(s) = xml.find("<EventData>") else {
        return String::new();
    };
    let rest = &xml[s + "<EventData>".len()..];
    let Some(e) = rest.find("</EventData>") else {
        return String::new();
    };
    let mut parts = Vec::new();
    let mut cur = &rest[..e];
    while let Some(d_start) = cur.find("<Data") {
        let after = &cur[d_start + 5..];
        let Some(gt) = after.find('>') else { break };
        if after[..gt].ends_with('/') {
            cur = &after[gt + 1..];
            continue;
        }
        let body = &after[gt + 1..];
        let Some(d_end) = body.find("</Data>") else { break };
        let val = xml_unescape_basic(body[..d_end].trim());
        if !val.is_empty() {
            parts.push(val);
            if parts.len() >= 10 {
                break;
            }
        }
        cur = &body[d_end + 7..];
    }
    truncate_chars(&parts.join(" | "), 700)
}

/// Queries Windows Event Logs natively via `wevtapi.dll` (`EvtQuery` / `EvtNext` / `EvtRender` /
/// `EvtFormatMessage`) in ~15–50 ms with zero `powershell.exe` subprocess overhead.
#[cfg(windows)]
fn read_crash_rows_native(days: u32, warnings: &mut Vec<String>) -> Result<Vec<RawCrashRow>, String> {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use windows::core::PCWSTR;
    use windows::Win32::System::EventLog::{
        EvtClose, EvtFormatMessage, EvtFormatMessageEvent, EvtNext, EvtOpenPublisherMetadata,
        EvtQuery, EvtQueryChannelPath, EvtQueryReverseDirection, EvtRender, EvtRenderEventXml,
        EVT_HANDLE,
    };

    struct EvtGuard(EVT_HANDLE);
    impl Drop for EvtGuard {
        fn drop(&mut self) {
            if self.0 .0 != 0 {
                unsafe {
                    let _ = EvtClose(self.0);
                }
            }
        }
    }

    fn render_xml(ev: EVT_HANDLE, buf: &mut Vec<u16>) -> Option<String> {
        let mut used_bytes = 0u32;
        let mut prop_count = 0u32;
        if buf.len() < 2048 {
            buf.resize(2048, 0);
        }
        let ok = unsafe {
            EvtRender(
                EVT_HANDLE(0),
                ev,
                EvtRenderEventXml.0,
                (buf.len() * 2) as u32,
                Some(buf.as_mut_ptr() as *mut c_void),
                &mut used_bytes,
                &mut prop_count,
            )
        };
        if ok.is_err() {
            let needed_u16 = (used_bytes as usize).div_ceil(2);
            if needed_u16 == 0 || needed_u16 > 262_144 {
                return None;
            }
            buf.resize(needed_u16 + 1, 0);
            unsafe {
                EvtRender(
                    EVT_HANDLE(0),
                    ev,
                    EvtRenderEventXml.0,
                    (buf.len() * 2) as u32,
                    Some(buf.as_mut_ptr() as *mut c_void),
                    &mut used_bytes,
                    &mut prop_count,
                )
            }
            .ok()?;
        }
        let words = ((used_bytes as usize) / 2).min(buf.len());
        let len = buf[..words].iter().position(|&c| c == 0).unwrap_or(words);
        Some(String::from_utf16_lossy(&buf[..len]))
    }

    fn format_msg(
        pub_cache: &mut HashMap<String, Option<EvtGuard>>,
        provider: &str,
        ev: EVT_HANDLE,
        buf: &mut Vec<u16>,
    ) -> Option<String> {
        if provider.is_empty() {
            return None;
        }
        let meta = pub_cache.entry(provider.to_string()).or_insert_with(|| {
            let pw = win_util::to_wide(provider);
            unsafe {
                EvtOpenPublisherMetadata(
                    EVT_HANDLE(0),
                    PCWSTR(pw.as_ptr()),
                    PCWSTR::null(),
                    0,
                    0,
                )
            }
            .ok()
            .map(EvtGuard)
        });
        let Some(guard) = meta.as_ref() else {
            return None;
        };
        if buf.len() < 1024 {
            buf.resize(1024, 0);
        }
        let mut used_chars = 0u32;
        let ok = unsafe {
            EvtFormatMessage(
                guard.0,
                ev,
                0,
                None,
                EvtFormatMessageEvent.0,
                Some(buf.as_mut_slice()),
                &mut used_chars,
            )
        };
        if ok.is_err() {
            let needed = used_chars as usize;
            if needed == 0 || needed > 65_536 {
                return None;
            }
            buf.resize(needed + 1, 0);
            unsafe {
                EvtFormatMessage(
                    guard.0,
                    ev,
                    0,
                    None,
                    EvtFormatMessageEvent.0,
                    Some(buf.as_mut_slice()),
                    &mut used_chars,
                )
            }
            .ok()?;
        }
        let cap = (used_chars as usize).min(buf.len());
        let len = buf[..cap].iter().position(|&c| c == 0).unwrap_or(cap);
        let text = String::from_utf16_lossy(&buf[..len]);
        let trimmed = text.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(truncate_chars(trimmed, 700))
        }
    }

    let window_ms = (days as u64).saturating_mul(86_400_000);
    let sys_xpath = format!(
        "*[System[(((Provider[@Name='Microsoft-Windows-WER-SystemErrorReporting'] or Provider[@Name='BugCheck']) and EventID=1001) or (Provider[@Name='Microsoft-Windows-Kernel-Power'] and EventID=41) or (Provider[@Name='Display'] and EventID=4101) or (Provider[@Name='Microsoft-Windows-WHEA-Logger'] and Level<=3)) and TimeCreated[timediff(@SystemTime) <= {window_ms}]]]"
    );
    let app_xpath = format!(
        "*[System[Provider[@Name='Application Error'] and EventID=1000 and TimeCreated[timediff(@SystemTime) <= {window_ms}]]]"
    );

    let detector = exhaustion::PROVIDER;
    let commit_xpath = format!("*[System[Provider[@Name='{detector}'] and EventID=2004 and TimeCreated[timediff(@SystemTime) <= {window_ms}]]]");
    let diagnostic_xpath = format!("*[System[Provider[@Name='{detector}'] and (EventID=1003 or EventID=1008) and TimeCreated[timediff(@SystemTime) <= {window_ms}]]]");
    let mut rows = Vec::new();
    let mut pub_cache: HashMap<String, Option<EvtGuard>> = HashMap::new();
    let mut xml_buf = Vec::<u16>::with_capacity(4096);
    let mut msg_buf = Vec::<u16>::with_capacity(2048);
    let mut any_channel_ok = false;
    let mut last_err = String::new();

    // Per-category caps mirroring the original Get-WinEvent queries
    let mut cnt_bsod = 0usize;
    let mut cnt_power = 0usize;
    let mut cnt_gpu = 0usize;
    let mut cnt_hw = 0usize;
    let mut cnt_app = 0usize;

    let flags = EvtQueryChannelPath.0 | EvtQueryReverseDirection.0;
    for (channel, xpath, max_total, memory) in [
        ("System", sys_xpath.as_str(), 120usize, false),
        ("Application", app_xpath.as_str(), 20usize, false),
        ("System", commit_xpath.as_str(), 100usize, true),
        (exhaustion::OPERATIONAL, diagnostic_xpath.as_str(), 200usize, true),
    ] {
        let ch_w = win_util::to_wide(channel);
        let xp_w = win_util::to_wide(xpath);
        let q_handle = match unsafe {
            EvtQuery(EVT_HANDLE(0), PCWSTR(ch_w.as_ptr()), PCWSTR(xp_w.as_ptr()), flags)
        } {
            Ok(h) => EvtGuard(h),
            Err(e) => {
                last_err = format!("{channel}: {e}");
                warnings.push(last_err.clone());
                continue;
            }
        };
        any_channel_ok = true;

        let mut batch = [0isize; 32];
        let mut fetched_total = 0usize;
        while fetched_total < max_total {
            let mut returned = 0u32;
            let res = unsafe { EvtNext(q_handle.0, &mut batch, 2_000, 0, &mut returned) };
            let n = returned as usize;
            if n == 0 {
                if let Err(e) = res {
                    // ERROR_NO_MORE_ITEMS is normal completion.
                    if e.code() != windows::core::HRESULT::from_win32(259) {
                        warnings.push(format!("{channel}: {e}"));
                    }
                }
                break;
            }
            for &raw_h in &batch[..n] {
                let ev_guard = EvtGuard(EVT_HANDLE(raw_h));
                if fetched_total >= max_total {
                    continue;
                }
                fetched_total += 1;
                let Some(xml) = render_xml(ev_guard.0, &mut xml_buf) else {
                    continue;
                };
                let src = extract_xml_attr(&xml, "Provider", "Name").unwrap_or_default();
                let ev_id = extract_xml_tag_text(&xml, "EventID")
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(0);
                let cat: &'static str = if memory {
                    "memory"
                } else if channel == "Application" {
                    if cnt_app >= 20 {
                        continue;
                    }
                    cnt_app += 1;
                    "app"
                } else if src.eq_ignore_ascii_case("Microsoft-Windows-WER-SystemErrorReporting")
                    || src.eq_ignore_ascii_case("BugCheck")
                {
                    if cnt_bsod >= 50 {
                        continue;
                    }
                    cnt_bsod += 1;
                    "bsod"
                } else if src.eq_ignore_ascii_case("Microsoft-Windows-Kernel-Power") {
                    if cnt_power >= 25 {
                        continue;
                    }
                    cnt_power += 1;
                    "power"
                } else if src.eq_ignore_ascii_case("Display") {
                    if cnt_gpu >= 20 {
                        continue;
                    }
                    cnt_gpu += 1;
                    "gpu_tdr"
                } else {
                    if cnt_hw >= 15 {
                        continue;
                    }
                    cnt_hw += 1;
                    "hardware"
                };

                let ts = extract_xml_attr(&xml, "TimeCreated", "SystemTime")
                    .map(|iso| format_event_time_local(&iso))
                    .unwrap_or_default();
                let msg = if memory {
                    xml
                } else {
                    format_msg(&mut pub_cache, &src, ev_guard.0, &mut msg_buf)
                        .unwrap_or_else(|| extract_event_data_fallback(&xml))
                };

                rows.push(RawCrashRow {
                    cat,
                    ts,
                    ev_id,
                    src,
                    msg,
                });
            }
            if res.is_err() {
                break;
            }
        }
    }

    if !any_channel_ok {
        return Err(last_err);
    }
    Ok(rows)
}

fn read_crash_rows_ps_fallback(clamped_days: u32) -> Result<Vec<RawCrashRow>, String> {
    let ps = format!(
        r#"
$since = (Get-Date).AddDays(-{clamped_days})
$rows = [System.Collections.Generic.List[object]]::new()

function Add-Ev($cat, $ev) {{
  $msg = ''
  if ($cat -eq 'memory') {{
    $msg = $ev.ToXml()
  }} else {{
    try {{ $msg = [string]$ev.Message }} catch {{}}
    if ($msg.Length -gt 700) {{ $msg = $msg.Substring(0, 700) }}
  }}
  $rows.Add([pscustomobject]@{{
    cat = $cat
    ts  = $ev.TimeCreated.ToString('yyyy-MM-dd HH:mm:ss')
    id  = [int]$ev.Id
    src = [string]$ev.ProviderName
    msg = $msg
  }})
}}

try {{
  Get-WinEvent -FilterHashtable @{{ LogName='System'; ProviderName='Microsoft-Windows-WER-SystemErrorReporting'; Id=1001; StartTime=$since }} -MaxEvents 25 -ErrorAction Stop |
    ForEach-Object {{ Add-Ev 'bsod' $_ }}
}} catch {{}}
try {{
  Get-WinEvent -FilterHashtable @{{ LogName='System'; ProviderName='BugCheck'; Id=1001; StartTime=$since }} -MaxEvents 25 -ErrorAction Stop |
    ForEach-Object {{ Add-Ev 'bsod' $_ }}
}} catch {{}}
try {{
  Get-WinEvent -FilterHashtable @{{ LogName='System'; ProviderName='Microsoft-Windows-Kernel-Power'; Id=41; StartTime=$since }} -MaxEvents 25 -ErrorAction Stop |
    ForEach-Object {{ Add-Ev 'power' $_ }}
}} catch {{}}
try {{
  Get-WinEvent -FilterHashtable @{{ LogName='System'; ProviderName='Display'; Id=4101; StartTime=$since }} -MaxEvents 20 -ErrorAction Stop |
    ForEach-Object {{ Add-Ev 'gpu_tdr' $_ }}
}} catch {{}}
try {{
  Get-WinEvent -FilterHashtable @{{ LogName='System'; ProviderName='Microsoft-Windows-WHEA-Logger'; StartTime=$since }} -MaxEvents 15 -ErrorAction Stop |
    ForEach-Object {{ if ($_.Level -le 3) {{ Add-Ev 'hardware' $_ }} }}
}} catch {{}}
try {{
  Get-WinEvent -FilterHashtable @{{ LogName='Application'; ProviderName='Application Error'; Id=1000; StartTime=$since }} -MaxEvents 20 -ErrorAction Stop |
    ForEach-Object {{ Add-Ev 'app' $_ }}
}} catch {{}}

$provider = 'Microsoft-Windows-Resource-Exhaustion-Detector'
foreach ($log in @('System', "$provider/Operational")) {{
  $ids = if ($log -eq 'System') {{ 2004 }} else {{ 1003, 1008 }}
  try {{
    Get-WinEvent -FilterHashtable @{{ LogName=$log; ProviderName=$provider; Id=$ids; StartTime=$since }} -MaxEvents 200 -ErrorAction Stop |
      ForEach-Object {{ Add-Ev 'memory' $_ }}
  }} catch {{}}
}}
@($rows) | ConvertTo-Json -Compress -Depth 3
"#
    );
    let out = win_util::run_powershell_utf8(&ps).map_err(|e| e.to_string())?;
    let trimmed = out.stdout.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Ok(Vec::new());
    }
    let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
        return Ok(Vec::new());
    };
    let arr = match val {
        Value::Array(a) => a,
        o @ Value::Object(_) => vec![o],
        _ => vec![],
    };
    let mut rows = Vec::with_capacity(arr.len());
    for row in arr {
        let cat: &'static str = match row["cat"].as_str().unwrap_or("app") {
            "bsod" => "bsod",
            "power" => "power",
            "gpu_tdr" => "gpu_tdr",
            "hardware" => "hardware",
            "memory" => "memory",
            _ => "app",
        };
        rows.push(RawCrashRow {
            cat,
            ts: row["ts"].as_str().unwrap_or("").to_string(),
            ev_id: row["id"].as_u64().unwrap_or(0) as u32,
            src: row["src"].as_str().unwrap_or("").to_string(),
            msg: row["msg"].as_str().unwrap_or("").trim().to_string(),
        });
    }
    Ok(rows)
}

pub fn read_crash_logs(days: u32) -> AppResult<CrashLogSnapshot> {
    let clamped_days = days.clamp(1, 365);
    let sysroot = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let (minidump_dir, dump_files) = scan_dump_files(&sysroot);

    let mut warnings: Vec<String> = Vec::new();
    #[cfg(windows)]
    let raw_res = read_crash_rows_native(clamped_days, &mut warnings)
        .or_else(|_| read_crash_rows_ps_fallback(clamped_days));
    #[cfg(not(windows))]
    let raw_res = read_crash_rows_ps_fallback(clamped_days);

    let mut events = Vec::new();
    match raw_res {
        Ok(rows) => {
            let (memory, rows): (Vec<_>, Vec<_>) = rows.into_iter().partition(|r| r.cat == "memory");
            events.extend(exhaustion::incidents(memory));
            let mut seen_dedup = std::collections::HashSet::new();
            for (idx, row) in rows.into_iter().enumerate() {
                // Deduplicate BugCheck vs WER-SystemErrorReporting fired at the same second.
                if row.cat == "bsod" && !seen_dedup.insert(format!("bsod:{}", row.ts)) {
                    continue;
                }
                let (cat_label, title, stop_code, stop_name, suspected, advice) =
                    interpret_crash_event(row.cat, row.ev_id, &row.msg);
                events.push(CrashEventEntry {
                    id: format!("{}-{}-{}", row.cat, idx, row.ev_id),
                    timestamp: row.ts,
                    category: row.cat.to_string(),
                    category_label: cat_label.into(),
                    event_id: row.ev_id,
                    source: row.src,
                    title,
                    stop_code,
                    stop_name,
                    suspected_module: suspected,
                    friendly_advice: advice,
                    raw_message: row.msg,
                    memory: None,
                });
            }
        }
        Err(e) => {
            warnings.push(e);
        }
    }

    warnings.sort();
    warnings.dedup();
    let note = (!warnings.is_empty()).then(|| format!("部分 Windows 事件日志读取受限。{}", warnings.join(" · ")));
    events.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    let memory_exhaustion_count = events.iter().filter(|e| e.memory.is_some() && e.event_id != 1008).count();
    let memory_diagnostic_count = events.iter().filter(|e| e.memory.as_ref().is_some_and(|m| m.ids.contains(&1008))).count();
    let bsod_count = events.iter().filter(|e| e.category == "bsod").count();
    let power_loss_count = events.iter().filter(|e| e.category == "power").count();
    let gpu_reset_count = events.iter().filter(|e| e.category == "gpu_tdr").count();
    let hardware_err_count = events.iter().filter(|e| e.category == "hardware").count();
    let app_crash_count = events.iter().filter(|e| e.category == "app").count();

    let summary_text = if memory_exhaustion_count == 0
        && memory_diagnostic_count == 0
        && note.is_none()
        && bsod_count == 0
        && power_loss_count == 0
        && gpu_reset_count == 0
        && hardware_err_count == 0
    {
        format!(
            "近 {clamped_days} 天未发现内存耗尽、蓝屏、异常断电、显卡驱动重置或硬件告警记录{}。",
            if app_crash_count > 0 {
                format!("（有 {app_crash_count} 条普通软件闪退记录）")
            } else {
                String::new()
            }
        )
    } else {
        format!(
            "近 {clamped_days} 天记录到 {memory_exhaustion_count} 次提交内存耗尽、{memory_diagnostic_count} 次内存诊断失败、{bsod_count} 次蓝屏、{power_loss_count} 次异常断电/强关、{gpu_reset_count} 次显卡驱动重置、{hardware_err_count} 次硬件告警、{app_crash_count} 次软件闪退。"
        )
    };

    Ok(CrashLogSnapshot {
        days: clamped_days,
        minidump_dir,
        dump_files,
        events,
        bsod_count,
        power_loss_count,
        gpu_reset_count,
        hardware_err_count,
        app_crash_count,
        memory_exhaustion_count,
        memory_diagnostic_count,
        summary_text,
        note,
    })
}

fn interpret_crash_event(
    cat: &str,
    ev_id: u32,
    msg: &str,
) -> (
    &'static str,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    String,
) {
    match cat {
        "bsod" => {
            let code = extract_first_hex_code(msg);
            let (name, advice) = code
                .as_deref()
                .map(lookup_bsod_stop_code)
                .unwrap_or(("BugCheck 蓝屏重启", "系统检测错误后自动重启，建议检查 Minidump 转储文件与近期更新的驱动。"));
            let suspected = extract_suspected_module(msg);
            let title = match &code {
                Some(c) => format!("系统蓝屏重启 ({c} · {name})"),
                None => "系统蓝屏重启 (BugCheck)".into(),
            };
            (
                "蓝屏 BSOD",
                title,
                code,
                Some(name.into()),
                suspected,
                advice.into(),
            )
        }
        "power" => (
            "异常断电",
            "系统未正常关机即重新启动 (Kernel-Power 41)".into(),
            None,
            None,
            None,
            "如果你曾长按电源键强制关机或家里突然停电，此记录属于正常现象；若是正常使用中无故黑屏重启，请重点排查电源供电、CPU/内存超频与散热。".into(),
        ),
        "gpu_tdr" => (
            "显卡重置",
            "显示器驱动程序停止响应并已自动恢复 (Display 4101)".into(),
            None,
            None,
            extract_suspected_module(msg),
            "短时间黑屏后又恢复画面通常就是它。建议更新/回退显卡驱动、检查显卡温度，或到「系统偏好」尝试关闭 MPO 多平面叠加。".into(),
        ),
        "hardware" => (
            "硬件告警",
            format!("WHEA 底层硬件错误报告 (事件 {ev_id})"),
            None,
            None,
            None,
            "多与 CPU 降压/超频、内存时序、PCIe 通道或 NVMe SSD 通信重试有关。如频繁出现建议先恢复 BIOS 默认设置。".into(),
        ),
        _ => {
            let app = extract_suspected_module(msg);
            let title = match &app {
                Some(exe) => format!("应用程序闪退：{exe}"),
                None => "应用程序意外退出 (事件 1000)".into(),
            };
            let first_line = msg.lines().next().unwrap_or("").trim();
            let advice = if first_line.is_empty() {
                "普通软件闪退不会损坏系统，若频繁崩溃可尝试更新该软件或检查缺失的 VC++ 运行库。".into()
            } else {
                "普通软件自身崩溃（不影响系统内核）；若频繁发生建议升级该软件、关闭插件或到「软件 → 可选功能与运行库」核对运行库。".into()
            };
            ("软件闪退", title, None, None, app, advice)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bsod_code_extract_and_lookup() {
        let sample = "计算机已经从检测错误后重新启动。检测错误: 0x00000116 (0xfffffa80, 0x00000000)。nvlddmkm.sys";
        let code = extract_first_hex_code(sample).unwrap();
        assert_eq!(code, "0x00000116");
        let (name, advice) = lookup_bsod_stop_code(&code);
        assert_eq!(name, "VIDEO_TDR_FAILURE");
        assert!(advice.contains("显卡"));
        assert_eq!(extract_suspected_module(sample).as_deref(), Some("nvlddmkm.sys"));
    }

    #[test]
    fn icon_cache_cleanup_only_removes_cache_databases() {
        let root = std::env::temp_dir().join(format!("windeck-icons-{}", uuid::Uuid::new_v4()));
        let explorer = root.join("Explorer");
        std::fs::create_dir_all(&explorer).unwrap();
        std::fs::write(root.join("IconCache.db"), []).unwrap();
        for name in [
            "ICONCACHE_16.DB",
            "thumbcache_32.db",
            "index.db",
            "iconcache_16.bak",
            "iconcachebackup.db",
            "thumbcacheNotes.db",
        ] {
            std::fs::write(explorer.join(name), []).unwrap();
        }
        assert_eq!(clear_icon_cache_files(&root, &explorer), (3, 0));
        assert!(!root.join("IconCache.db").exists());
        assert!(explorer.join("index.db").exists());
        assert!(explorer.join("iconcache_16.bak").exists());
        assert!(explorer.join("iconcachebackup.db").exists());
        assert!(explorer.join("thumbcacheNotes.db").exists());
        assert_eq!(clear_icon_cache_files(&root, &explorer), (0, 0));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn icon_cache_cleanup_skips_redirected_parent() {
        let root = std::env::temp_dir().join(format!("wd-icons-{}", uuid::Uuid::new_v4()));
        let real = root.join("real");
        let link = root.join("redirect");
        let explorer = real.join("Explorer");
        std::fs::create_dir_all(&explorer).unwrap();
        let keep = explorer.join("iconcache_16.db");
        std::fs::write(&keep, b"keep").unwrap();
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
        let redirected = link.join("Explorer");
        assert!(!safe_icon_cache_dir(&redirected));
        assert_eq!(clear_icon_cache_files(&root, &redirected), (0, 1));
        assert!(keep.is_file());
        std::fs::remove_dir(link).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn repair_op_whitelist_and_sid_parsing_guards() {
        assert!(find_repair_meta("dism_check").is_ok());
        let sr = find_repair_meta("taskbar_search_repair").unwrap();
        assert!(sr.needs_elevation);
        assert_eq!(sr.risk, RiskLevel::Elevated);
        assert!(find_repair_meta("rm_rf").is_err());

        // Elevated direct entry must reject icon_cache_rebuild
        assert!(system_repair_direct("icon_cache_rebuild").is_err());

        // Optional |<sid> is allowed ONLY for taskbar_search_repair with a valid SID
        assert_eq!(
            parse_repair_op_and_sid("taskbar_search_repair").unwrap(),
            ("taskbar_search_repair", None)
        );
        assert_eq!(
            parse_repair_op_and_sid("taskbar_search_repair|S-1-5-21-123456-7890-1001").unwrap(),
            ("taskbar_search_repair", Some("S-1-5-21-123456-7890-1001"))
        );
        assert!(parse_repair_op_and_sid("taskbar_search_repair|invalid-sid").is_err());
        assert!(parse_repair_op_and_sid("dism_check|S-1-5-21-123456-1001").is_err());
    }

    #[test]
    fn reboot_detection_ignores_negative_phrases_and_readonly_ops() {
        assert!(!detect_reboot_recommended(
            "dism_restore",
            0,
            "操作成功完成，无需重新启动。"
        ));
        assert!(!detect_reboot_recommended(
            "winsxs_cleanup",
            0,
            "The operation completed successfully. Restart is not required."
        ));
        assert!(!detect_reboot_recommended(
            "sfc_scan",
            0,
            "Completed with no reboot required."
        ));
        assert!(!detect_reboot_recommended(
            "dism_check",
            0,
            "No component store corruption detected. You do not need to restart."
        ));
        assert!(detect_reboot_recommended("dism_restore", 3010, "Done"));
        assert!(detect_reboot_recommended(
            "sfc_scan",
            0,
            "Windows 资源保护找到了损坏文件并成功修复，更改将在下次重新启动时生效。"
        ));
        assert!(detect_reboot_recommended(
            "dism_restore",
            0,
            "Please restart the computer to finish."
        ));

        let (summary, reboot) = summarize_repair_output("winsxs_analyze", 5, "Access denied");
        assert!(summary.contains("5"));
        assert!(!reboot);
    }

    #[test]
    fn sfc_utf16le_decoder_handles_bom_and_bomless_cjk() {
        let text = "Windows 资源保护未找到任何完整性冲突。";
        let mut with_bom = vec![0xFFu8, 0xFE];
        let mut without_bom = Vec::new();
        for u in text.encode_utf16() {
            let le = u.to_le_bytes();
            with_bom.extend_from_slice(&le);
            without_bom.extend_from_slice(&le);
        }
        assert_eq!(decode_sfc_bytes(&with_bom), text);
        assert_eq!(decode_sfc_bytes(&without_bom), text);
    }

    #[test]
    fn event_xml_helpers_parse_attrs_tags_and_cjk_safely() {
        let sample = "<Event><System><Provider Name='BugCheck' Guid='{1}'/><EventID Qualifiers='16384'>1001</EventID><TimeCreated SystemTime=\"2026-12-08T01:02:03.1234567Z\"/></System><EventData><Data Name='p1'>0x0000009F &amp; test</Data><Data/></EventData></Event>";
        assert_eq!(extract_xml_attr(sample, "Provider", "Name").as_deref(), Some("BugCheck"));
        assert_eq!(extract_xml_tag_text(sample, "EventID").as_deref(), Some("1001"));
        assert_eq!(
            extract_xml_attr(sample, "TimeCreated", "SystemTime").as_deref(),
            Some("2026-12-08T01:02:03.1234567Z")
        );
        assert_eq!(extract_event_data_fallback(sample), "0x0000009F & test");
        assert_eq!(truncate_chars("中文截断安全测试", 4), "中文截断");
    }

    #[test]
    fn clear_dir_best_effort_rejects_unsafe_roots_and_caps_depth() {
        assert!(!is_safe_repair_clean_root(Path::new("")));
        assert!(!is_safe_repair_clean_root(Path::new("relative\\dir")));
        assert!(!is_safe_repair_clean_root(Path::new(r"C:\")));
        assert!(!is_safe_repair_clean_root(Path::new(r"\\server\share\dir")));
        assert_eq!(clear_dir_best_effort(Path::new(r"C:\")), (0, 1));
        assert_eq!(clear_dir_best_effort(Path::new("relative")), (0, 1));
        assert_eq!(
            clear_dir_best_effort_depth(Path::new(r"C:\NonExistent"), MAX_REPAIR_CLEAN_DEPTH),
            (0, 1)
        );
    }
}
