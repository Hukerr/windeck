use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::store::Store;
use crate::core::types::{ActionPreview, ActionSpec, ContextMenuItem, ElevatedCommand, RegHive, RiskLevel};
use crate::core::win_util::{self, reg};

pub const SHELL_ALLOWED_BASES: &[(&str, &str, &str)] = &[
    ("file", "右键文件", r"Software\Classes\*\shell"),
    (
        "file",
        "文件与文件夹",
        r"Software\Classes\AllFilesystemObjects\shell",
    ),
    ("folder", "右键文件夹", r"Software\Classes\Directory\shell"),
    (
        "background",
        "文件夹空白处",
        r"Software\Classes\Directory\Background\shell",
    ),
    ("folder", "所有文件夹", r"Software\Classes\Folder\shell"),
    ("drive", "右键磁盘驱动器", r"Software\Classes\Drive\shell"),
    (
        "desktop",
        "桌面空白处",
        r"Software\Classes\DesktopBackground\shell",
    ),
];

const SHELLEX_BASES: &[(&str, &str)] = &[
    ("右键文件", r"Software\Classes\*\shellex\ContextMenuHandlers"),
    (
        "文件与文件夹",
        r"Software\Classes\AllFilesystemObjects\shellex\ContextMenuHandlers",
    ),
    (
        "右键文件夹",
        r"Software\Classes\Directory\shellex\ContextMenuHandlers",
    ),
    (
        "文件夹空白处",
        r"Software\Classes\Directory\Background\shellex\ContextMenuHandlers",
    ),
    (
        "所有文件夹",
        r"Software\Classes\Folder\shellex\ContextMenuHandlers",
    ),
    (
        "右键磁盘",
        r"Software\Classes\Drive\shellex\ContextMenuHandlers",
    ),
    (
        "桌面空白处",
        r"Software\Classes\DesktopBackground\shellex\ContextMenuHandlers",
    ),
];

const SHELL_EXT_BLOCKED_KEY: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked";
const EXPLORER_SHELLNEW_CACHE_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\Discardable\PostSetup\ShellNew";
const SHELLNEW_OFF_NAME: &str = "ShellNew.WinDeckOff";
const CUSTOM_VERB_PREFIX: &str = "WinDeckCustom_";
const MANAGED_HIDDEN_KV_KEY: &str = "context_menu_managed_hidden_v1";

/// Essential Windows shell verbs locked against hiding / Shift-only / mutation so users
/// cannot break folder double-click navigation, UAC elevation, or desktop settings.
pub const PROTECTED_SHELL_VERBS: &[&str] = &[
    "open",
    "explore",
    "opennewwindow",
    "opennewtab",
    "opennewprocess",
    "runas",
    "runasuser",
    "display",
    "personalize",
];

const BUILTIN_VERBS: &[&str] = &[
    "open",
    "opennewprocess",
    "opennewtab",
    "opennewwindow",
    "explore",
    "find",
    "cmd",
    "powershell",
    "pintohome",
    "runas",
    "runasuser",
    "format",
    "display",
    "personalize",
    "manage",
    "updateencryptionsettings",
    "windows.modernshare",
    "pintostartscreen",
];

const RECOMMENDED_HIDE_VERBS: &[&str] = &[
    "updateencryptionsettings",
    "pintostartscreen",
    "pintohome",
    "windows.modernshare",
];

/// Essential Windows CLSIDs locked against accidental disabling.
const PROTECTED_CLSIDS: &[&str] = &[
    "{09799afb-ad67-11d1-abcd-00c04fc30936}", // Open With (打开方式)
    "{d969a300-e7ff-11d0-a93b-00a0c90f2719}", // New (新建子菜单)
];

struct KnownClsidMeta {
    clsid: &'static str,
    label: &'static str,
    publisher: &'static str,
    desc: &'static str,
    is_system: bool,
    recommended_hide: bool,
}

const KNOWN_CLSIDS: &[KnownClsidMeta] = &[
    // ---- Windows built-in handlers ----
    KnownClsidMeta {
        clsid: "{f81e9010-6ea4-11ce-a7ff-00aa003ca9f6}",
        label: "授予访问权限（局域网共享）",
        publisher: "Microsoft Windows",
        desc: "Windows 自带的“授予访问权限”菜单项，日常很少使用，可安全隐藏精简右键。",
        is_system: true,
        recommended_hide: true,
    },
    KnownClsidMeta {
        clsid: "{e2bf9676-5f8f-435c-97eb-11607a5bedf7}",
        label: "共享（Windows 现代共享）",
        publisher: "Microsoft Windows",
        desc: "Windows 自带的现代“共享”弹窗入口，平时不通过系统分享可安全隐藏。",
        is_system: true,
        recommended_hide: true,
    },
    KnownClsidMeta {
        clsid: "{3dad6c5d-2167-4cae-9914-f99e41c12cfa}",
        label: "包含到库中",
        publisher: "Microsoft Windows",
        desc: "将文件夹添加到旧版“库”分组的菜单项，绝大多数用户用不到，可安全隐藏。",
        is_system: true,
        recommended_hide: true,
    },
    KnownClsidMeta {
        clsid: "{596ab062-b4d2-4215-9f74-e9109b0a8153}",
        label: "还原以前的版本",
        publisher: "Microsoft Windows",
        desc: "卷影副本历史版本入口，未开启文件历史记录时通常为空，可安全隐藏。",
        is_system: true,
        recommended_hide: true,
    },
    KnownClsidMeta {
        clsid: "{e61bf828-5e63-4287-bef1-60b1a4fde0e3}",
        label: "工作文件夹 (Work Folders)",
        publisher: "Microsoft Windows",
        desc: "企业内网同步用的“工作文件夹”扩展，个人电脑完全用不到，可安全隐藏。",
        is_system: true,
        recommended_hide: true,
    },
    KnownClsidMeta {
        clsid: "{474c98ee-cf3d-41f5-80e3-4aab0ab04301}",
        label: "始终脱机可用 (脱机文件)",
        publisher: "Microsoft Windows",
        desc: "局域网共享脱机缓存菜单项，个人电脑很少用到，可安全隐藏。",
        is_system: true,
        recommended_hide: true,
    },
    KnownClsidMeta {
        clsid: "{470c0ebd-5d73-4d58-9ced-e91e22e23282}",
        label: "固定到「开始」屏幕",
        publisher: "Microsoft Windows",
        desc: "右键文件夹时的“固定到开始屏幕”入口，可按需隐藏。",
        is_system: true,
        recommended_hide: true,
    },
    KnownClsidMeta {
        clsid: "{a2a9545d-a0c2-42b4-9708-a0b2badd77c8}",
        label: "固定到「开始」菜单",
        publisher: "Microsoft Windows",
        desc: "右键程序/快捷方式时的“固定到开始菜单”入口。",
        is_system: true,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{90aa3a4e-1cba-4233-b8bb-535773d48449}",
        label: "固定到任务栏",
        publisher: "Microsoft Windows",
        desc: "右键程序时的“固定到任务栏”入口。",
        is_system: true,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{a470f8cf-a1e8-4f65-8335-227475aa5c46}",
        label: "文件所有权 / 加密菜单",
        publisher: "Microsoft Windows",
        desc: "Windows EFS 加密与文件所有权菜单项，个人日常很少用到，可安全隐藏。",
        is_system: true,
        recommended_hide: true,
    },
    KnownClsidMeta {
        clsid: "{7ba4c740-9e81-11cf-99d3-00aa004ae837}",
        label: "发送到 (SendTo) 子菜单",
        publisher: "Microsoft Windows",
        desc: "右键“发送到”子菜单总入口（也可以切到「发送到」标签页只精简里面的具体项）。",
        is_system: true,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{f3d06e7c-1e45-4a26-847e-f9fcdee59be0}",
        label: "复制文件地址 (Copy as Path)",
        publisher: "Microsoft Windows",
        desc: "右键复制文件或文件夹完整路径的内置菜单项。",
        is_system: true,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{09799afb-ad67-11d1-abcd-00c04fc30936}",
        label: "打开方式 (Open With)",
        publisher: "Microsoft Windows",
        desc: "系统核心菜单项（已锁定保护，防止无法选择打开程序）。",
        is_system: true,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{d969a300-e7ff-11d0-a93b-00a0c90f2719}",
        label: "新建 (New) 子菜单",
        publisher: "Microsoft Windows",
        desc: "系统核心菜单项（已锁定保护；如需精简里面的文件模板，请切到「新建菜单」标签）。",
        is_system: true,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{09a47860-11b0-4da5-afa5-26d86198a780}",
        label: "使用 Microsoft Defender 扫描",
        publisher: "Microsoft Defender",
        desc: "右键文件/文件夹/磁盘时显示的 Defender 查杀入口，不常用可安全隐藏。",
        is_system: true,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{7ad84985-87b4-4a16-be58-8b72a5b390f7}",
        label: "播放到设备 (Cast to Device)",
        publisher: "Microsoft Windows",
        desc: "向局域网电视/音响投屏的菜单项，不用投屏可安全隐藏。",
        is_system: true,
        recommended_hide: true,
    },
    KnownClsidMeta {
        clsid: "{fbeb8a05-beee-4442-804e-409d6c4515e9}",
        label: "光盘刻录 / 存储设备扩展",
        publisher: "Microsoft Windows",
        desc: "右键磁盘时的传统刻录或存储扩展菜单项。",
        is_system: true,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{2854f705-3548-414c-a113-93e27c808c85}",
        label: "增强存储扩展 (Enhanced Storage)",
        publisher: "Microsoft Windows",
        desc: "企业加密磁盘扩展菜单项，普通用户用不到。",
        is_system: true,
        recommended_hide: true,
    },
    KnownClsidMeta {
        clsid: "{cb3d0f55-bc2c-4c1a-85ed-23ed75b5106b}",
        label: "OneDrive 云同步菜单",
        publisher: "Microsoft OneDrive",
        desc: "OneDrive 在右键菜单注入的共享与同步状态项，不用 OneDrive 可安全隐藏。",
        is_system: false,
        recommended_hide: false,
    },
    // ---- Popular Third-Party COM Shell Extensions ----
    KnownClsidMeta {
        clsid: "{23170f69-40c1-278a-1000-000100020000}",
        label: "7-Zip 压缩 / 解压菜单",
        publisher: "7-Zip",
        desc: "7-Zip 提供的右键压缩与解压子菜单。",
        is_system: false,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{b41db860-64e4-11d2-9906-e49fadc173ca}",
        label: "WinRAR 压缩 / 解压菜单",
        publisher: "WinRAR",
        desc: "WinRAR 提供的右键压缩与解压菜单项。",
        is_system: false,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{b41db860-8ee4-11d2-9906-e49fadc173ca}",
        label: "WinRAR (32 位) 菜单",
        publisher: "WinRAR",
        desc: "WinRAR 注册的右键扩展菜单项。",
        is_system: false,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{5d652b62-b702-496a-92bc-92c308251fea}",
        label: "坚果云同步菜单",
        publisher: "坚果云 (Nutstore)",
        desc: "坚果云网盘在右键文件/文件夹注入的同步与分享项，不用可安全隐藏。",
        is_system: false,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{6d85624f-305a-491d-8848-c1927aa0d790}",
        label: "百度网盘右键菜单",
        publisher: "百度网盘",
        desc: "百度网盘在右键注入的上传/备份菜单项，可安全隐藏而不影响网盘本身。",
        is_system: false,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{10a0fdd2-b0c0-4cd4-a7ae-e594ce3b91c8}",
        label: "TortoiseGit 右键菜单",
        publisher: "TortoiseGit",
        desc: "TortoiseGit 提供的拉取、提交、日志等 Git 右键菜单。",
        is_system: false,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{30351349-7b7d-4fcc-81b4-1e394ca267eb}",
        label: "TortoiseSVN 右键菜单",
        publisher: "TortoiseSVN",
        desc: "TortoiseSVN 版本控制右键菜单。",
        is_system: false,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{ccd955e4-5c16-4a33-afda-a8947a94946b}",
        label: "GpgEX 加密签名菜单",
        publisher: "Gpg4win",
        desc: "Gpg4win 注册的右键加密与签名菜单项，不常用可安全隐藏。",
        is_system: false,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{3d1975af-48c6-4f8e-a182-be0e08fa86a9}",
        label: "NVIDIA 控制面板",
        publisher: "NVIDIA",
        desc: "右键桌面空白处显示的 NVIDIA 控制面板入口。",
        is_system: false,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{f2e8b4a1-9c7d-4f6e-b3a5-8d2c1f4e9b7a}",
        label: "NVIDIA App 桌面菜单",
        publisher: "NVIDIA",
        desc: "右键桌面空白处显示的 NVIDIA App 快捷入口。",
        is_system: false,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{af1d7d2f-6ae8-4baa-abfa-738201f4871c}",
        label: "WPS Office 右键菜单",
        publisher: "金山 WPS Office",
        desc: "WPS Office 在右键注入的文档转换/打开/云服务扩展，可安全隐藏。",
        is_system: false,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{67f4d210-bfc2-4add-9a2a-c9b9e1f42c4f}",
        label: "WPS 云文档 / 轻办公扩展",
        publisher: "金山 WPS Office",
        desc: "WPS 轻办公与云同步在右键注入的扩展项，可安全隐藏。",
        is_system: false,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{aa147ffb-0b1f-4bb1-9b1e-8d062b35c146}",
        label: "WPS 云盘快捷菜单",
        publisher: "金山 WPS Office",
        desc: "WPS 网盘/云盘在右键注入的扩展项，可安全隐藏。",
        is_system: false,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{99d4e39a-ea7f-453e-9488-58c56bbf7b98}",
        label: "夸克 AI 右键菜单",
        publisher: "夸克 (Quark)",
        desc: "夸克客户端注入的右键 AI 总结/处理扩展，不需要可安全隐藏。",
        is_system: false,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{d7d43ea6-bce2-489c-9a70-9027a42e1efd}",
        label: "夸克网盘 AI 右键菜单",
        publisher: "夸克网盘",
        desc: "夸克网盘在右键注入的上传与 AI 菜单扩展，可安全隐藏。",
        is_system: false,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{0d8b46ea-7d35-4921-b88c-7e2b1e2d80f0}",
        label: "夸克网盘桌面扩展",
        publisher: "夸克网盘",
        desc: "夸克网盘在文件夹右键注入的桌面同步/上传菜单，可安全隐藏。",
        is_system: false,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{b298d29a-a6ed-11de-ba8c-a68e55d89593}",
        label: "Notepad++ 编辑菜单",
        publisher: "Notepad++",
        desc: "右键任意文件时显示“Edit with Notepad++”。",
        is_system: false,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{57fa2d12-d22d-490a-805a-5cb48e84f12a}",
        label: "WinMerge 文件对比菜单",
        publisher: "WinMerge",
        desc: "右键对比两个文件/文件夹差异的扩展。",
        is_system: false,
        recommended_hide: false,
    },
    KnownClsidMeta {
        clsid: "{57fa2d12-d22d-490a-805a-5cb48e84f12b}",
        label: "Beyond Compare 对比菜单",
        publisher: "Beyond Compare",
        desc: "右键比较文件或文件夹差异的快捷入口。",
        is_system: false,
        recommended_hide: false,
    },
];

// ==================== Strict Allowlist Validators ====================

pub fn is_allowed_context_menu_subkey(subkey: &str) -> bool {
    let lower = subkey.to_ascii_lowercase();
    if lower.contains("..") || lower.contains('/') || lower.chars().any(char::is_control) {
        return false;
    }
    for &(_, _, base) in SHELL_ALLOWED_BASES {
        let prefix = format!("{}\\", base.to_ascii_lowercase());
        if let Some(rest) = lower.strip_prefix(&prefix) {
            if !rest.is_empty() && !rest.contains('\\') {
                return true;
            }
        }
    }
    false
}

pub fn is_valid_clsid(clsid: &str) -> bool {
    let bytes = clsid.as_bytes();
    if bytes.len() != 38 || bytes[0] != b'{' || bytes[37] != b'}' {
        return false;
    }
    for (idx, &b) in bytes[1..37].iter().enumerate() {
        let is_dash = matches!(idx, 8 | 13 | 18 | 23);
        if is_dash {
            if b != b'-' {
                return false;
            }
        } else if !b.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

pub fn is_protected_shell_verb(subkey_or_verb: &str) -> bool {
    let verb = subkey_or_verb
        .rsplit('\\')
        .next()
        .unwrap_or(subkey_or_verb)
        .trim()
        .to_ascii_lowercase();
    PROTECTED_SHELL_VERBS.iter().any(|&p| p == verb)
}

pub fn is_protected_clsid(clsid: &str) -> bool {
    let lower = clsid.trim().to_ascii_lowercase();
    PROTECTED_CLSIDS.iter().any(|&p| p == lower)
}

pub fn is_allowed_shellnew_parent(subkey: &str) -> bool {
    let lower = subkey.to_ascii_lowercase();
    if lower.contains("..") || lower.contains('/') || lower.chars().any(char::is_control) {
        return false;
    }
    let Some(rest) = lower.strip_prefix(r"software\classes\.") else {
        return false;
    };
    if rest.is_empty() {
        return false;
    }
    let parts: Vec<&str> = rest.split('\\').collect();
    if parts.len() > 2 || parts.iter().any(|p| p.is_empty()) {
        return false;
    }
    // Never touch .lnk or Folder shortcuts
    if parts[0] == "lnk" {
        return false;
    }
    true
}

pub fn is_custom_hkcu_subkey(subkey: &str) -> bool {
    if !is_allowed_context_menu_subkey(subkey) {
        return false;
    }
    let Some(verb) = subkey.rsplit('\\').next() else {
        return false;
    };
    verb.starts_with(CUSTOM_VERB_PREFIX)
}

pub fn clean_menu_label(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    // Strip Windows accelerator suffixes like "(&O)" or "(&E)"
    while let Some(pos) = s.find("(&") {
        if let Some(end_rel) = s[pos..].find(')') {
            if end_rel <= 4 {
                s.replace_range(pos..=(pos + end_rel), "");
                continue;
            }
        }
        break;
    }
    s.replace('&', "").trim().to_string()
}

fn resolve_indirect_or_clean(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let resolved = if trimmed.starts_with('@') {
        win_util::load_indirect_string(trimmed)?
    } else {
        trimmed.to_string()
    };
    let clean = clean_menu_label(&resolved);
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

fn slugify_custom_key(label: &str) -> String {
    let mut out = String::new();
    for ch in label.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if ch == ' ' || ch == '-' || ch == '_' {
            if !out.ends_with('_') && !out.is_empty() {
                out.push('_');
            }
        }
        if out.len() >= 24 {
            break;
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    let hash_suffix = {
        let mut h: u32 = 2166136261;
        for b in label.as_bytes() {
            h ^= *b as u32;
            h = h.wrapping_mul(16777619);
        }
        format!("{h:06x}")
    };
    if trimmed.is_empty() {
        format!("{CUSTOM_VERB_PREFIX}{hash_suffix}")
    } else {
        format!("{CUSTOM_VERB_PREFIX}{trimmed}_{}", &hash_suffix[..4])
    }
}

fn build_custom_command(exe_path: &str, custom_args: Option<&str>, target: &str) -> String {
    let exe = exe_path.trim().trim_matches('"');
    let default_arg = match target {
        "background" | "desktop" => "\"%V.\"",
        _ => "\"%1\"",
    };
    let args = custom_args
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_arg);
    format!("\"{exe}\" {args}")
}

fn friendly_verb_meta(key_name: &str, group_label: &str, is_sys: bool) -> (Option<&'static str>, String) {
    let kl = key_name.to_ascii_lowercase();
    if kl.contains("vscode") || kl == "code" {
        return (
            Some("通过 VS Code 打开"),
            format!("在「{group_label}」时显示“通过 VS Code 打开”。"),
        );
    }
    if kl.contains("git_shell") {
        return (
            Some("Git Bash Here"),
            format!("在「{group_label}」时打开 Git Bash 命令行。"),
        );
    }
    if kl.contains("git_gui") {
        return (
            Some("Git GUI Here"),
            format!("在「{group_label}」时打开 Git GUI 图形界面。"),
        );
    }
    if kl.contains("terminal") || kl == "wt" || kl.contains("windeckterminal") {
        return (
            Some("在终端中打开"),
            format!("在「{group_label}」时显示“在终端中打开 (Windows Terminal)”。"),
        );
    }
    if kl.contains("bandizip") || kl.contains("7-zip") || kl.contains("winrar") {
        return (
            None,
            format!("在「{group_label}」时显示压缩/解压菜单。"),
        );
    }
    if kl.contains("notepad") {
        return (
            None,
            format!("在「{group_label}」时显示文本编辑器打开入口。"),
        );
    }
    if kl.contains("nvidia") || kl.contains("igfx") || kl.contains("amd") {
        return (
            None,
            format!("在「{group_label}」时显示显卡控制面板快捷入口。"),
        );
    }
    if kl == "updateencryptionsettings" {
        return (
            Some("BitLocker 加密管理"),
            "Windows BitLocker 驱动器加密快捷入口，不用 BitLocker 可安全隐藏。".into(),
        );
    }
    if kl == "pintohome" {
        return (
            Some("固定到快速访问"),
            "右键文件夹时显示的“固定到快速访问”系统入口。".into(),
        );
    }
    if kl == "pintostartscreen" {
        return (
            Some("固定到「开始」菜单"),
            "右键文件夹时显示的“固定到开始菜单”系统入口，可按需隐藏。".into(),
        );
    }
    if kl == "powershell" {
        return (
            Some("在此处打开 PowerShell"),
            format!("在「{group_label}」时打开 PowerShell 窗口（默认需按住 Shift 键显示）。"),
        );
    }
    if kl == "cmd" {
        return (
            Some("在此处打开命令提示符 (CMD)"),
            format!("在「{group_label}」时打开传统 CMD 命令行。"),
        );
    }
    if is_sys {
        (
            None,
            format!("Windows 系统自带的「{group_label}」菜单项，可按需收进 Shift+右键 或隐藏。"),
        )
    } else {
        (
            None,
            format!("第三方软件注册的「{group_label}」菜单项，支持三态切换（显示 / Shift+右键 / 隐藏）。"),
        )
    }
}

fn friendly_handler_name_fallback(handler_name: &str) -> Option<(&'static str, &'static str, &'static str)> {
    let lower = handler_name.trim().to_ascii_lowercase();
    if lower.contains("kwps") || lower.contains("qingshellext") || lower.contains("qingnse") {
        return Some((
            "WPS Office 右键扩展",
            "金山 WPS Office",
            "WPS Office 在右键注入的文档/云盘扩展项，可安全隐藏。",
        ));
    }
    if lower.contains("quark") || lower.contains("qkdesktop") {
        return Some((
            "夸克 / 夸克网盘右键扩展",
            "夸克 (Quark)",
            "夸克客户端或夸克网盘在右键注入的 AI/同步扩展项，可安全隐藏。",
        ));
    }
    if lower.contains("yunshellext") || lower.contains("baidunetdisk") {
        return Some((
            "百度网盘右键扩展",
            "百度网盘",
            "百度网盘在右键注入的上传/备份扩展项，可安全隐藏。",
        ));
    }
    if lower.contains("nutstore") {
        return Some((
            "坚果云右键扩展",
            "坚果云 (Nutstore)",
            "坚果云在右键注入的同步与分享扩展项，可安全隐藏。",
        ));
    }
    if lower.contains("7-zip") || lower.contains("7zip") {
        return Some((
            "7-Zip 压缩菜单",
            "7-Zip",
            "7-Zip 提供的右键压缩与解压子菜单。",
        ));
    }
    if lower.contains("winrar") {
        return Some((
            "WinRAR 压缩菜单",
            "WinRAR",
            "WinRAR 提供的右键压缩与解压菜单。",
        ));
    }
    if lower.contains("bandizip") {
        return Some((
            "Bandizip 压缩菜单",
            "Bandizip",
            "Bandizip 提供的右键压缩与解压菜单。",
        ));
    }
    if lower.contains("filesyncex") || lower.contains("onedrive") {
        return Some((
            "OneDrive 云同步菜单",
            "Microsoft OneDrive",
            "OneDrive 在右键注入的共享与云同步状态菜单，不用可安全隐藏。",
        ));
    }
    if lower.contains("tortoisegit") {
        return Some((
            "TortoiseGit 右键菜单",
            "TortoiseGit",
            "TortoiseGit 版本控制右键菜单。",
        ));
    }
    if lower.contains("nvcpl") || lower.contains("nvapp") {
        return Some((
            "NVIDIA 显卡桌面菜单",
            "NVIDIA",
            "右键桌面空白处显示的 NVIDIA 显卡面板快捷入口。",
        ));
    }
    if lower.contains("igfx") || lower.contains("intel") {
        return Some((
            "Intel 核显控制菜单",
            "Intel",
            "右键桌面空白处显示的 Intel 显卡设置入口。",
        ));
    }
    if lower.contains("amd") || lower.contains("radeon") {
        return Some((
            "AMD 显卡桌面菜单",
            "AMD",
            "右键桌面空白处显示的 AMD 显卡设置入口。",
        ));
    }
    None
}

fn friendly_ext_label(ext: &str) -> Option<&'static str> {
    match ext.to_ascii_lowercase().as_str() {
        ".txt" => Some("文本文档"),
        ".md" => Some("Markdown 文档"),
        ".rtf" => Some("RTF 富文本文档"),
        ".bmp" => Some("BMP 位图图像"),
        ".zip" => Some("ZIP 压缩文件夹"),
        ".rar" => Some("WinRAR 压缩文件"),
        ".7z" => Some("7-Zip 压缩文件"),
        ".doc" => Some("Word 97-2003 文档"),
        ".docx" => Some("Word 文档"),
        ".xls" => Some("Excel 97-2003 表格"),
        ".xlsx" => Some("Excel 工作表"),
        ".ppt" => Some("PowerPoint 97-2003 演示"),
        ".pptx" => Some("PowerPoint 演示文稿"),
        ".pdfwpsshellnew" => Some("WPS PDF 文档"),
        ".pptxwpsaicreateshellnew" => Some("WPS AI 生成 PPT"),
        ".nbmx" => Some("WPS 思维导图"),
        ".ngm" => Some("WPS 流程图"),
        ".nol" => Some("WPS 智能文档"),
        ".lnk" => Some("快捷方式"),
        ".library-ms" => Some("Windows 库"),
        ".contact" => Some("联系人"),
        ".json" => Some("JSON 文件"),
        _ => None,
    }
}

fn sendto_dir() -> Option<PathBuf> {
    std::env::var("APPDATA")
        .ok()
        .map(|a| PathBuf::from(a).join(r"Microsoft\Windows\SendTo"))
}

fn winx_dir() -> Option<PathBuf> {
    std::env::var("LOCALAPPDATA")
        .ok()
        .map(|a| PathBuf::from(a).join(r"Microsoft\Windows\WinX"))
}

fn lookup_exe_publisher(
    command: &str,
    cache: &mut HashMap<String, (String, String)>,
) -> (String, String) {
    let (Some(path), true) = win_util::extract_target_path(command) else {
        return (String::new(), String::new());
    };
    let key = path.to_ascii_lowercase();
    if let Some(hit) = cache.get(&key) {
        return hit.clone();
    }
    let info = win_util::read_exe_version_info(&path);
    let prod = info
        .file_description
        .or(info.product_name)
        .unwrap_or_default();
    let pub_name = info.company_name.unwrap_or_default();
    let res = (prod, pub_name);
    cache.insert(key, res.clone());
    res
}

fn resolve_clsid_dll(clsid: &str) -> (Option<String>, Option<String>) {
    let clsid_key = format!(r"Software\Classes\CLSID\{clsid}");
    let inproc_key = format!(r"{clsid_key}\InprocServer32");
    for hive in [RegHive::Hklm, RegHive::Hkcu] {
        let desc = reg::read_string(hive, &clsid_key, "", false).map(|(v, _)| v);
        let dll = reg::read_string(hive, &inproc_key, "", false)
            .map(|(v, _)| win_util::expand_env_vars(&v));
        if desc.is_some() || dll.is_some() {
            return (desc, dll);
        }
    }
    (None, None)
}

fn read_blocked_clsids() -> HashSet<String> {
    let mut set = HashSet::new();
    for hive in [RegHive::Hklm, RegHive::Hkcu] {
        for v in reg::enum_string_values(hive, SHELL_EXT_BLOCKED_KEY, false) {
            let clean = v.name.trim().to_ascii_lowercase();
            if is_valid_clsid(&clean) {
                set.insert(clean);
            }
        }
    }
    set
}

fn has_shellnew_payload(hive: RegHive, key_path: &str) -> bool {
    for val in ["NullFile", "FileName", "Data", "Command", "Handler", "ItemName"] {
        if reg::value_exists(hive, key_path, val, false) {
            return true;
        }
    }
    false
}

fn resolve_shellnew_display_name(
    ext: &str,
    prog_id: Option<&str>,
    shellnew_key: &str,
    hive: RegHive,
) -> String {
    // 1. ShellNew\ItemName (often @dll,-id)
    if let Some((raw, _)) = reg::read_string(hive, shellnew_key, "ItemName", false) {
        if let Some(lbl) = resolve_indirect_or_clean(&raw) {
            return format!("{lbl} ({ext})");
        }
    }
    // 2. Curated Chinese name for well-known / WPS extensions
    if let Some(known) = friendly_ext_label(ext) {
        return format!("{known} ({ext})");
    }
    // 3. ProgId FriendlyTypeName or default description
    if let Some(pid) = prog_id.filter(|s| !s.trim().is_empty()) {
        let pid_key = format!(r"Software\Classes\{pid}");
        for h in [RegHive::Hkcu, RegHive::Hklm] {
            if let Some((raw, _)) = reg::read_string(h, &pid_key, "FriendlyTypeName", false) {
                if let Some(lbl) = resolve_indirect_or_clean(&raw) {
                    return format!("{lbl} ({ext})");
                }
            }
            if let Some((raw, _)) = reg::read_string(h, &pid_key, "", false) {
                if let Some(lbl) = resolve_indirect_or_clean(&raw) {
                    return format!("{lbl} ({ext})");
                }
            }
        }
    }
    format!("新建 {ext} 文件")
}

// ==================== Main Unified Scanner ====================

pub fn list_context_menu_items(store: &Store) -> AppResult<Vec<ContextMenuItem>> {
    let mut items = Vec::new();
    let mut exe_cache: HashMap<String, (String, String)> = HashMap::new();

    // 1. Classic Explorer shell verbs (HKCU + HKLM across 7 targets)
    for (hive, scope_str, needs_elev) in [
        (RegHive::Hkcu, "HKCU", false),
        (RegHive::Hklm, "HKLM", true),
    ] {
        for &(group, group_label, base) in SHELL_ALLOWED_BASES {
            for verb in reg::enum_subkeys(hive, base, false) {
                let subkey = format!("{base}\\{verb}");
                let cmd_key = format!("{subkey}\\command");
                let command = reg::read_string(hive, &cmd_key, "", false)
                    .map(|(v, _)| v)
                    .unwrap_or_default();

                let raw_mui = reg::read_string(hive, &subkey, "MUIVerb", false)
                    .map(|(v, _)| v)
                    .and_then(|v| resolve_indirect_or_clean(&v));
                let raw_def = reg::read_string(hive, &subkey, "", false)
                    .map(|(v, _)| v)
                    .and_then(|v| resolve_indirect_or_clean(&v));

                let disabled = reg::value_exists(hive, &subkey, "LegacyDisable", false);
                let extended = reg::value_exists(hive, &subkey, "Extended", false);
                let mode = if disabled {
                    "hidden"
                } else if extended {
                    "shift"
                } else {
                    "visible"
                };

                let is_custom = hive == RegHive::Hkcu
                    && (verb.starts_with(CUSTOM_VERB_PREFIX)
                        || reg::read_string(hive, &subkey, "WinDeckCustom", false)
                            .map(|(v, _)| v == "1")
                            .unwrap_or(false));

                let is_sys = !is_custom
                    && (BUILTIN_VERBS
                        .iter()
                        .any(|b| b.eq_ignore_ascii_case(&verb))
                        || command.to_ascii_lowercase().contains("\\windows\\system32\\"));

                let (hint_lbl, friendly_desc) = friendly_verb_meta(&verb, group_label, is_sys);
                let label = raw_mui
                    .or(raw_def)
                    .or_else(|| hint_lbl.map(str::to_string))
                    .unwrap_or_else(|| verb.clone());

                let (_, exe_pub) = if !command.is_empty() {
                    lookup_exe_publisher(&command, &mut exe_cache)
                } else {
                    (String::new(), String::new())
                };
                let publisher = if is_custom {
                    "我的自定义项".into()
                } else if !exe_pub.is_empty() {
                    exe_pub
                } else if is_sys {
                    "Microsoft Windows".into()
                } else {
                    String::new()
                };

                let locked = !is_custom && is_protected_shell_verb(&verb);
                let recommended_hide = !locked
                    && is_sys
                    && RECOMMENDED_HIDE_VERBS
                        .iter()
                        .any(|b| b.eq_ignore_ascii_case(&verb));

                items.push(ContextMenuItem {
                    id: format!("reg|{scope_str}|{subkey}"),
                    group: group.into(),
                    group_label: group_label.into(),
                    kind: "shell".into(),
                    label,
                    friendly_desc: if locked {
                        format!("系统核心基础「{group_label}」操作（已加锁保护，防止破坏文件夹打开或桌面核心功能）。")
                    } else if is_custom {
                        format!("你在 WinDeck 自定义添加的「{group_label}」右键菜单项，支持三态切换或删除。")
                    } else {
                        friendly_desc
                    },
                    enabled: !disabled,
                    mode: mode.into(),
                    supports_shift: true,
                    contexts: vec![group_label.into()],
                    publisher,
                    clsid: String::new(),
                    command,
                    location: format!("{scope_str}\\{subkey}"),
                    scope: scope_str.into(),
                    requires_elevation: needs_elev,
                    is_system_builtin: is_sys,
                    recommended_hide,
                    is_custom,
                    locked,
                    restore_mode: None,
                });
            }
        }
    }

    // 2. COM Shell Extensions (shellex\ContextMenuHandlers, deduplicated by CLSID)
    let blocked_clsids = read_blocked_clsids();
    struct ShellexAcc {
        clsid_orig: String,
        handler_names: Vec<String>,
        contexts: Vec<String>,
        locations: Vec<String>,
        scopes: Vec<String>,
    }
    let mut shellex_map: BTreeMap<String, ShellexAcc> = BTreeMap::new();

    for (hive, scope_str) in [(RegHive::Hklm, "HKLM"), (RegHive::Hkcu, "HKCU")] {
        for &(ctx_label, base) in SHELLEX_BASES {
            for hname in reg::enum_subkeys(hive, base, false) {
                let subkey = format!("{base}\\{hname}");
                let def_val = reg::read_string(hive, &subkey, "", false)
                    .map(|(v, _)| v.trim().to_string())
                    .unwrap_or_default();

                let clsid_raw = if is_valid_clsid(&def_val) {
                    def_val
                } else if is_valid_clsid(hname.trim()) {
                    hname.trim().to_string()
                } else {
                    continue;
                };
                let clsid_lower = clsid_raw.to_ascii_lowercase();
                let entry = shellex_map.entry(clsid_lower).or_insert_with(|| ShellexAcc {
                    clsid_orig: clsid_raw.clone(),
                    handler_names: Vec::new(),
                    contexts: Vec::new(),
                    locations: Vec::new(),
                    scopes: Vec::new(),
                });
                let clean_h = hname.trim().to_string();
                if !clean_h.is_empty() && !entry.handler_names.contains(&clean_h) {
                    entry.handler_names.push(clean_h);
                }
                if !entry.contexts.iter().any(|c| c == ctx_label) {
                    entry.contexts.push(ctx_label.to_string());
                }
                let loc = format!("{scope_str}\\{subkey}");
                if entry.locations.len() < 3 && !entry.locations.contains(&loc) {
                    entry.locations.push(loc);
                }
                if !entry.scopes.iter().any(|s| s == scope_str) {
                    entry.scopes.push(scope_str.to_string());
                }
            }
        }
    }

    for (clsid_lower, acc) in shellex_map {
        let locked = is_protected_clsid(&clsid_lower);
        let blocked = !locked && blocked_clsids.contains(&clsid_lower);
        let known = KNOWN_CLSIDS.iter().find(|k| k.clsid == clsid_lower);
        let (clsid_desc, dll_path) = resolve_clsid_dll(&acc.clsid_orig);
        let (dll_desc, dll_pub) = dll_path
            .as_deref()
            .map(|p| lookup_exe_publisher(p, &mut exe_cache))
            .unwrap_or_default();

        let primary_hname = acc
            .handler_names
            .iter()
            .find(|n| !is_valid_clsid(n))
            .cloned()
            .unwrap_or_else(|| acc.clsid_orig.clone());

        let (label, publisher, friendly_desc, is_sys, recommended_hide) = if let Some(k) = known {
            (
                k.label.to_string(),
                k.publisher.to_string(),
                k.desc.to_string(),
                k.is_system,
                k.recommended_hide,
            )
        } else if let Some((lbl, pub_n, desc)) = friendly_handler_name_fallback(&primary_hname) {
            (lbl.to_string(), pub_n.to_string(), desc.to_string(), false, false)
        } else {
            let dll_lower = dll_path.as_deref().unwrap_or("").to_ascii_lowercase();
            let is_sys_dll = dll_lower.contains("\\windows\\system32\\")
                || dll_lower.contains("\\windows\\syswow64\\")
                || dll_pub.to_ascii_lowercase().contains("microsoft corporation");
            let best_label = if !dll_desc.is_empty() && !dll_desc.eq_ignore_ascii_case("shell extension") {
                dll_desc.clone()
            } else if let Some(cd) = clsid_desc
                .as_deref()
                .and_then(resolve_indirect_or_clean)
                .filter(|s| !is_valid_clsid(s))
            {
                cd
            } else {
                primary_hname.clone()
            };
            let best_pub = if !dll_pub.is_empty() {
                dll_pub.clone()
            } else if is_sys_dll {
                "Microsoft Windows".into()
            } else {
                "第三方扩展".into()
            };
            let ctx_joined = acc.contexts.join(" / ");
            let desc = if is_sys_dll {
                format!("系统 COM 右键扩展（出现在：{ctx_joined}），采用官方 Blocked 列表安全屏蔽。")
            } else {
                format!("第三方软件注入的右键插件（出现在：{ctx_joined}），屏蔽后立即精简右键且不影响原软件。")
            };
            (best_label, best_pub, desc, is_sys_dll, false)
        };

        items.push(ContextMenuItem {
            id: format!("shellex|{}", acc.clsid_orig),
            group: "shellex".into(),
            group_label: "右键扩展插件 (COM)".into(),
            kind: "shellex".into(),
            label,
            friendly_desc,
            enabled: !blocked,
            mode: if blocked { "hidden".into() } else { "visible".into() },
            supports_shift: false,
            contexts: acc.contexts,
            publisher,
            clsid: acc.clsid_orig,
            command: dll_path.unwrap_or_default(),
            location: acc.locations.join(" ; "),
            scope: acc.scopes.join("+"),
            requires_elevation: true,
            is_system_builtin: is_sys,
            recommended_hide,
            is_custom: false,
            locked,
            restore_mode: None,
        });
    }

    // 3. "New" submenu items (ShellNew)
    let mut seen_shellnew: HashSet<String> = HashSet::new();
    let cached_classes = reg::read_multi_sz(RegHive::Hkcu, EXPLORER_SHELLNEW_CACHE_KEY, "Classes", false);
    let mut ext_candidates: Vec<String> = Vec::new();
    let mut ext_seen: HashSet<String> = HashSet::new();

    for c in cached_classes {
        let lower = c.trim().to_ascii_lowercase();
        if lower.starts_with('.') && lower != ".lnk" && ext_seen.insert(lower) {
            ext_candidates.push(c.trim().to_string());
        }
    }
    for hive in [RegHive::Hkcu, RegHive::Hklm] {
        for sub in reg::enum_subkeys(hive, r"Software\Classes", false) {
            if !sub.starts_with('.') || sub.eq_ignore_ascii_case(".lnk") {
                continue;
            }
            let lower = sub.to_ascii_lowercase();
            if ext_seen.insert(lower) {
                ext_candidates.push(sub);
            }
        }
    }

    for ext in ext_candidates {
        let ext_lower = ext.to_ascii_lowercase();
        if seen_shellnew.contains(&ext_lower) {
            continue;
        }
        // Check HKCU first, then HKLM
        let mut matched_entry: Option<(RegHive, &'static str, String, bool, Option<String>)> = None;
        for (hive, scope_str) in [(RegHive::Hkcu, "HKCU"), (RegHive::Hklm, "HKLM")] {
            let parent = format!(r"Software\Classes\{ext}");
            let active_sn = format!(r"{parent}\ShellNew");
            let off_sn = format!(r"{parent}\{SHELLNEW_OFF_NAME}");
            let prog_id = reg::read_string(hive, &parent, "", false)
                .map(|(v, _)| v.trim().to_string())
                .filter(|s| !s.is_empty());

            if reg::key_exists(hive, &active_sn, false) && has_shellnew_payload(hive, &active_sn) {
                matched_entry = Some((hive, scope_str, parent, true, prog_id));
                break;
            }
            if reg::key_exists(hive, &off_sn, false) {
                matched_entry = Some((hive, scope_str, parent, false, prog_id));
                break;
            }
            if let Some(ref pid) = prog_id {
                let nested_parent = format!(r"{parent}\{pid}");
                let nested_active = format!(r"{nested_parent}\ShellNew");
                let nested_off = format!(r"{nested_parent}\{SHELLNEW_OFF_NAME}");
                if reg::key_exists(hive, &nested_active, false)
                    && has_shellnew_payload(hive, &nested_active)
                {
                    matched_entry = Some((hive, scope_str, nested_parent, true, Some(pid.clone())));
                    break;
                }
                if reg::key_exists(hive, &nested_off, false) {
                    matched_entry = Some((hive, scope_str, nested_parent, false, Some(pid.clone())));
                    break;
                }
            }
        }

        if let Some((hive, scope_str, parent, enabled, prog_id)) = matched_entry {
            seen_shellnew.insert(ext_lower.clone());
            let sn_key = if enabled {
                format!(r"{parent}\ShellNew")
            } else {
                format!(r"{parent}\{SHELLNEW_OFF_NAME}")
            };
            let label = resolve_shellnew_display_name(&ext, prog_id.as_deref(), &sn_key, hive);
            let is_sys = matches!(
                ext_lower.as_str(),
                ".txt" | ".bmp" | ".zip" | ".rtf" | ".library-ms" | ".contact"
            );
            let recommended_hide = matches!(
                ext_lower.as_str(),
                ".bmp"
                    | ".rtf"
                    | ".contact"
                    | ".library-ms"
                    | ".pdfwpsshellnew"
                    | ".pptxwpsaicreateshellnew"
                    | ".nbmx"
                    | ".ngm"
                    | ".nol"
            );
            let is_custom = hive == RegHive::Hkcu
                && reg::read_string(hive, &sn_key, "WinDeckCustom", false)
                    .map(|(v, _)| v == "1")
                    .unwrap_or(false);

            items.push(ContextMenuItem {
                id: format!("shellnew|{scope_str}|{parent}"),
                group: "shellnew".into(),
                group_label: "新建菜单 (New)".into(),
                kind: "shellnew".into(),
                label,
                friendly_desc: if recommended_hide {
                    format!("右键空白处 →「新建」里的 {ext} 模板，日常很少用，可安全隐藏（无损保留原模板）。")
                } else {
                    format!("右键空白处 →「新建」子菜单中的 {ext} 文件模板，隐藏后不删除原注册表配置。")
                },
                enabled,
                mode: if enabled { "visible".into() } else { "hidden".into() },
                supports_shift: false,
                contexts: vec!["新建菜单".into()],
                publisher: if ext_lower.contains("wps") || matches!(ext_lower.as_str(), ".nbmx" | ".ngm" | ".nol") {
                    "金山 WPS Office".into()
                } else if is_sys {
                    "Microsoft Windows".into()
                } else {
                    prog_id.unwrap_or_default()
                },
                clsid: String::new(),
                command: ext,
                location: format!("{scope_str}\\{parent}\\ShellNew"),
                scope: scope_str.into(),
                requires_elevation: hive == RegHive::Hklm,
                is_system_builtin: is_sys,
                recommended_hide,
                is_custom,
                locked: false,
                restore_mode: None,
            });
        }
    }

    // 4. "Send To" folder items (soft-disabled inside `.pccontrol_disabled`)
    if let Some(dir) = sendto_dir() {
        for (folder, enabled) in [(dir.clone(), true), (dir.join(".pccontrol_disabled"), false)] {
            if let Ok(rd) = std::fs::read_dir(&folder) {
                for ent in rd.flatten() {
                    let p = ent.path();
                    if !p.is_file() {
                        continue;
                    }
                    let fname = ent.file_name().to_string_lossy().into_owned();
                    if fname.eq_ignore_ascii_case("desktop.ini") {
                        continue;
                    }
                    let stem = p
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&fname)
                        .to_string();
                    items.push(ContextMenuItem {
                        id: format!("sendto|{fname}"),
                        group: "sendto".into(),
                        group_label: "发送到 (SendTo)".into(),
                        kind: "sendto".into(),
                        label: stem,
                        friendly_desc: "右键文件 →「发送到」子菜单中的快捷目标，隐藏后不会删除原快捷方式。".into(),
                        enabled,
                        mode: if enabled { "visible".into() } else { "hidden".into() },
                        supports_shift: false,
                        contexts: vec!["发送到".into()],
                        publisher: "当前用户".into(),
                        clsid: String::new(),
                        command: p.to_string_lossy().into_owned(),
                        location: folder.to_string_lossy().into_owned(),
                        scope: "USER".into(),
                        requires_elevation: false,
                        is_system_builtin: false,
                        recommended_hide: false,
                        is_custom: false,
                        locked: false,
                        restore_mode: None,
                    });
                }
            }
        }
    }

    // 5. WinX menu (Win + X power user menu shortcuts)
    if let Some(base) = winx_dir() {
        for group_name in ["Group1", "Group2", "Group3"] {
            let gdir = base.join(group_name);
            let Ok(rd) = std::fs::read_dir(&gdir) else {
                continue;
            };
            for ent in rd.flatten() {
                let p = ent.path();
                if !p.is_file() {
                    continue;
                }
                let fname = ent.file_name().to_string_lossy().into_owned();
                let lower = fname.to_ascii_lowercase();
                const OFF_SUFFIX: &str = ".pccontrol_off";
                let (enabled, clean_name) = if lower.ends_with(".lnk.pccontrol_off") {
                    (false, fname[..fname.len() - OFF_SUFFIX.len()].to_string())
                } else if lower.ends_with(".lnk") {
                    (true, fname.clone())
                } else {
                    continue;
                };
                let stripped_lnk = if clean_name.to_ascii_lowercase().ends_with(".lnk") {
                    &clean_name[..clean_name.len() - 4]
                } else {
                    clean_name.as_str()
                };
                let label = stripped_lnk
                    .split_once(" - ")
                    .map(|(_, r)| r.to_string())
                    .unwrap_or_else(|| stripped_lnk.to_string());
                items.push(ContextMenuItem {
                    id: format!("winx|{group_name}|{clean_name}"),
                    group: "winx".into(),
                    group_label: "Win+X 开始右键菜单".into(),
                    kind: "winx".into(),
                    label,
                    friendly_desc: "右键任务栏“开始”按钮或按 Win+X 弹出的快捷菜单项。".into(),
                    enabled,
                    mode: if enabled { "visible".into() } else { "hidden".into() },
                    supports_shift: false,
                    contexts: vec!["Win+X".into()],
                    publisher: "Microsoft Windows".into(),
                    clsid: String::new(),
                    command: p.to_string_lossy().into_owned(),
                    location: format!("WinX\\{group_name}"),
                    scope: "USER".into(),
                    requires_elevation: false,
                    is_system_builtin: true,
                    recommended_hide: false,
                    is_custom: false,
                    locked: false,
                    restore_mode: None,
                });
            }
        }
    }

    let managed = load_managed_hidden_map(store);
    for item in &mut items {
        item.restore_mode = restoration_mode(item, &managed);
    }
    items.sort_by(|a, b| {
        b.is_custom
            .cmp(&a.is_custom)
            .then_with(|| a.is_system_builtin.cmp(&b.is_system_builtin))
            .then_with(|| b.recommended_hide.cmp(&a.recommended_hide))
            .then_with(|| a.group.cmp(&b.group))
            .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
    });
    Ok(items)
}

// ==================== Direct Privileged Primitives ====================

fn move_file_replace(src: &Path, dst: &Path) -> std::io::Result<()> {
    if win_util::is_reparse_point_or_symlink(src) || win_util::is_reparse_point_or_symlink(dst) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "拒绝移动或覆盖符号链接/重解析点",
        ));
    }
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };
        let src_w = win_util::to_wide(&src.to_string_lossy());
        let dst_w = win_util::to_wide(&dst.to_string_lossy());
        unsafe {
            MoveFileExW(
                PCWSTR(src_w.as_ptr()),
                PCWSTR(dst_w.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
        .map_err(|e| std::io::Error::other(e.to_string()))
    }
    #[cfg(not(windows))]
    {
        if dst.exists() {
            let _ = std::fs::remove_file(dst);
        }
        std::fs::rename(src, dst)
    }
}

// The list and batch preview must agree, including verbs normally shown only with Shift.
fn restoration_mode(item: &ContextMenuItem, managed: &BTreeMap<String, String>) -> Option<String> {
    if item.enabled || item.locked {
        return None;
    }
    let previous = managed.get(&item.id.to_ascii_lowercase())?;
    Some(if item.supports_shift && previous == "shift" {
        "shift".into()
    } else {
        "visible".into()
    })
}

fn load_managed_hidden_map(store: &Store) -> BTreeMap<String, String> {
    let Ok(Some(raw)) = store.get_kv(MANAGED_HIDDEN_KV_KEY) else {
        return BTreeMap::new();
    };
    if let Ok(map) = serde_json::from_str::<BTreeMap<String, String>>(&raw) {
        return map
            .into_iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v))
            .collect();
    }
    if let Ok(vec) = serde_json::from_str::<Vec<String>>(&raw) {
        return vec
            .into_iter()
            .map(|k| (k.to_ascii_lowercase(), "visible".to_string()))
            .collect();
    }
    BTreeMap::new()
}

fn save_managed_hidden_map(store: &Store, map: &BTreeMap<String, String>) {
    if let Ok(raw) = serde_json::to_string(map) {
        let _ = store.set_kv(MANAGED_HIDDEN_KV_KEY, &raw);
    }
}

fn record_managed_hidden(store: &Store, id: &str, prev_mode: &str, new_mode: &str) {
    let key = id.to_ascii_lowercase();
    let mut map = load_managed_hidden_map(store);
    if new_mode == "hidden" {
        let restore_to = if prev_mode == "shift" { "shift" } else { "visible" };
        map.entry(key).or_insert_with(|| restore_to.to_string());
    } else {
        map.remove(&key);
    }
    save_managed_hidden_map(store, &map);
}

fn is_trusted_installer_write_error(err: &AppError) -> bool {
    match err {
        AppError::System(msg) => {
            msg.contains("TrustedInstaller")
                || msg.contains("UCPD")
                || msg.contains("ERROR_ACCESS_DENIED")
                || msg.contains("拒绝修改此项")
        }
        _ => false,
    }
}

pub fn set_hklm_context_menu_direct(
    subkey: &str,
    enabled: bool,
    extended: Option<bool>,
) -> AppResult<Value> {
    if !is_allowed_context_menu_subkey(subkey) {
        return Err(AppError::InvalidInput(format!(
            "拒绝修改非右键菜单注册表键: {subkey}"
        )));
    }
    if is_protected_shell_verb(subkey) {
        return Err(AppError::InvalidInput(format!(
            "该右键命令 ({subkey}) 为 Windows 核心基础操作，已加锁保护禁止隐藏或修改"
        )));
    }
    apply_shell_verb_mode_hive(RegHive::Hklm, subkey, enabled, extended)?;
    Ok(json!({ "subkey": subkey, "enabled": enabled, "extended": extended }))
}

pub fn set_hklm_clsid_blocked_direct(clsid: &str, blocked: bool) -> AppResult<Value> {
    let clean = clsid.trim();
    if !is_valid_clsid(clean) {
        return Err(AppError::InvalidInput(format!("非法 CLSID 格式: {clean}")));
    }
    if blocked && is_protected_clsid(clean) {
        return Err(AppError::InvalidInput(
            "该扩展为 Windows 核心基础右键功能，已加锁保护禁止屏蔽".into(),
        ));
    }
    if blocked {
        reg::write_string(
            RegHive::Hklm,
            SHELL_EXT_BLOCKED_KEY,
            clean,
            "WinDeck soft-blocked",
            false,
            false,
        )?;
    } else {
        reg::delete_value(RegHive::Hklm, SHELL_EXT_BLOCKED_KEY, clean, false)?;
    }
    win_util::notify_shell_assoc_changed();
    Ok(json!({ "clsid": clean, "blocked": blocked }))
}

pub fn set_hklm_shellnew_direct(subkey: &str, enabled: bool) -> AppResult<Value> {
    if !is_allowed_shellnew_parent(subkey) {
        return Err(AppError::InvalidInput(format!(
            "拒绝修改非 ShellNew 注册表键: {subkey}"
        )));
    }
    apply_shellnew_toggle_hive(RegHive::Hklm, subkey, enabled)?;
    Ok(json!({ "subkey": subkey, "enabled": enabled }))
}

fn apply_shell_verb_mode_hive(
    hive: RegHive,
    subkey: &str,
    enabled: bool,
    extended: Option<bool>,
) -> AppResult<()> {
    if !enabled {
        reg::write_string(hive, subkey, "LegacyDisable", "", false, false)?;
    } else {
        reg::delete_value(hive, subkey, "LegacyDisable", false)?;
        match extended {
            Some(true) => {
                reg::write_string(hive, subkey, "Extended", "", false, false)?;
            }
            Some(false) => {
                reg::delete_value(hive, subkey, "Extended", false)?;
            }
            None => {}
        }
    }
    Ok(())
}

fn apply_shellnew_toggle_hive(hive: RegHive, parent_subkey: &str, enabled: bool) -> AppResult<()> {
    let active_key = format!(r"{parent_subkey}\ShellNew");
    let off_key = format!(r"{parent_subkey}\{SHELLNEW_OFF_NAME}");
    let has_active = reg::key_exists(hive, &active_key, false);
    let has_off = reg::key_exists(hive, &off_key, false);

    if enabled {
        match (has_active, has_off) {
            (false, true) => {
                reg::rename_subkey(hive, parent_subkey, SHELLNEW_OFF_NAME, "ShellNew", false)?;
            }
            (true, true) => {
                // Both ShellNew and ShellNew.WinDeckOff exist (e.g. after app update/repair).
                if !has_shellnew_payload(hive, &active_key) && has_shellnew_payload(hive, &off_key) {
                    reg::delete_tree(hive, &active_key)?;
                    reg::rename_subkey(hive, parent_subkey, SHELLNEW_OFF_NAME, "ShellNew", false)?;
                } else {
                    reg::delete_tree(hive, &off_key)?;
                }
            }
            (true, false) => {}
            (false, false) => {
                return Err(AppError::NotFound(format!(
                    "未找到可恢复的 ShellNew 注册表项: {parent_subkey}"
                )));
            }
        }
    } else {
        match (has_active, has_off) {
            (true, false) => {
                reg::rename_subkey(hive, parent_subkey, "ShellNew", SHELLNEW_OFF_NAME, false)?;
            }
            (true, true) => {
                // Replace stale backup with the live ShellNew key so disabling actually takes effect.
                reg::delete_tree(hive, &off_key)?;
                reg::rename_subkey(hive, parent_subkey, "ShellNew", SHELLNEW_OFF_NAME, false)?;
            }
            (false, true) => {}
            (false, false) => {
                return Err(AppError::NotFound(format!(
                    "未找到可隐藏的 ShellNew 注册表项: {parent_subkey}"
                )));
            }
        }
    }

    // Only touch HKCU Explorer cache when running directly on HKCU (never inside elevated worker
    // where HKCU may belong to a different admin account under Over-the-Shoulder UAC).
    if hive == RegHive::Hkcu {
        let _ = reg::delete_value(RegHive::Hkcu, EXPLORER_SHELLNEW_CACHE_KEY, "Classes", false);
    }
    win_util::notify_shell_assoc_changed();
    Ok(())
}

fn read_current_item_mode(id: &str) -> String {
    let parts: Vec<&str> = id.splitn(3, '|').collect();
    match parts.first().copied() {
        Some("reg") if parts.len() == 3 => {
            let hive = if parts[1] == "HKLM" {
                RegHive::Hklm
            } else {
                RegHive::Hkcu
            };
            let subkey = parts[2];
            if reg::value_exists(hive, subkey, "LegacyDisable", false) {
                "hidden".into()
            } else if reg::value_exists(hive, subkey, "Extended", false) {
                "shift".into()
            } else {
                "visible".into()
            }
        }
        Some("shellex") if parts.len() == 2 => {
            let clsid_lower = parts[1].trim().to_ascii_lowercase();
            if read_blocked_clsids().contains(&clsid_lower) {
                "hidden".into()
            } else {
                "visible".into()
            }
        }
        Some("shellnew") if parts.len() == 3 => {
            let hive = if parts[1] == "HKLM" {
                RegHive::Hklm
            } else {
                RegHive::Hkcu
            };
            let active_key = format!(r"{}\ShellNew", parts[2]);
            if reg::key_exists(hive, &active_key, false) {
                "visible".into()
            } else {
                "hidden".into()
            }
        }
        Some("sendto") if parts.len() == 2 => {
            if let Some(dir) = sendto_dir() {
                if dir.join(parts[1]).exists() {
                    return "visible".into();
                }
            }
            "hidden".into()
        }
        Some("winx") if parts.len() == 3 => {
            if let Some(base) = winx_dir() {
                if base.join(parts[1]).join(parts[2]).exists() {
                    return "visible".into();
                }
            }
            "hidden".into()
        }
        _ => "visible".into(),
    }
}

fn apply_context_menu_mode(
    id: &str,
    target_mode: &str,
    ctx: &ExecutionContext<'_>,
) -> AppResult<bool> {
    let parts: Vec<&str> = id.splitn(3, '|').collect();
    let (enabled, extended) = match target_mode {
        "hidden" => (false, None),
        "shift" => (true, Some(true)),
        _ => (true, Some(false)),
    };

    match parts.first().copied() {
        Some("reg") if parts.len() == 3 => {
            let scope = parts[1];
            let subkey = parts[2];
            if !is_allowed_context_menu_subkey(subkey) {
                return Err(AppError::InvalidInput(format!("非法右键菜单键: {subkey}")));
            }
            if is_protected_shell_verb(subkey) {
                return Err(AppError::InvalidInput(format!(
                    "该右键命令 ({subkey}) 为 Windows 核心基础操作，已加锁保护禁止隐藏或修改"
                )));
            }
            if scope == "HKLM" {
                ctx.elevated.execute(ElevatedCommand::ContextMenuOp {
                    subkey: subkey.to_string(),
                    enabled,
                    extended,
                })?;
                Ok(true)
            } else {
                apply_shell_verb_mode_hive(RegHive::Hkcu, subkey, enabled, extended)?;
                Ok(false)
            }
        }
        Some("shellex") if parts.len() == 2 => {
            let clsid = parts[1].trim();
            if !is_valid_clsid(clsid) {
                return Err(AppError::InvalidInput(format!("非法 CLSID: {clsid}")));
            }
            let blocked = target_mode == "hidden";
            if blocked && is_protected_clsid(clsid) {
                return Err(AppError::InvalidInput(
                    "该扩展为 Windows 核心基础右键功能，已加锁保护禁止屏蔽".into(),
                ));
            }
            ctx.elevated
                .execute(ElevatedCommand::ContextMenuBlockClsid {
                    clsid: clsid.to_string(),
                    blocked,
                })?;
            // Clean up invoking user's HKCU Blocked mirror in the un-elevated main process
            // (avoids Over-the-Shoulder UAC touching the wrong admin HKCU hive).
            if !blocked {
                let _ = reg::delete_value(RegHive::Hkcu, SHELL_EXT_BLOCKED_KEY, clsid, false);
                win_util::notify_shell_assoc_changed();
            }
            Ok(true)
        }
        Some("shellnew") if parts.len() == 3 => {
            let scope = parts[1];
            let subkey = parts[2];
            if !is_allowed_shellnew_parent(subkey) {
                return Err(AppError::InvalidInput(format!(
                    "非法新建菜单注册表键: {subkey}"
                )));
            }
            let enable_flag = target_mode != "hidden";
            if scope == "HKLM" {
                ctx.elevated
                    .execute(ElevatedCommand::ContextMenuShellNewOp {
                        subkey: subkey.to_string(),
                        enabled: enable_flag,
                    })?;
                // Clear invoking user's HKCU ShellNew cache in the un-elevated main process.
                let _ = reg::delete_value(RegHive::Hkcu, EXPLORER_SHELLNEW_CACHE_KEY, "Classes", false);
                win_util::notify_shell_assoc_changed();
                Ok(true)
            } else {
                apply_shellnew_toggle_hive(RegHive::Hkcu, subkey, enable_flag)?;
                Ok(false)
            }
        }
        Some("sendto") if parts.len() == 2 => {
            let fname = win_util::validate_safe_name(parts[1], 160)?;
            let base =
                sendto_dir().ok_or_else(|| AppError::System("无法定位 SendTo 目录".into()))?;
            let disabled_dir = base.join(".pccontrol_disabled");
            let active_p = base.join(&fname);
            let off_p = disabled_dir.join(&fname);
            if target_mode != "hidden" {
                if off_p.exists() {
                    move_file_replace(&off_p, &active_p)
                        .map_err(|e| AppError::System(format!("恢复 SendTo 项失败: {e}")))?;
                }
            } else if active_p.exists() {
                std::fs::create_dir_all(&disabled_dir)
                    .map_err(|e| AppError::System(format!("创建停用暂存目录失败: {e}")))?;
                move_file_replace(&active_p, &off_p)
                    .map_err(|e| AppError::System(format!("停用 SendTo 项失败: {e}")))?;
            }
            Ok(false)
        }
        Some("winx") if parts.len() == 3 => {
            let group = parts[1];
            if !matches!(group, "Group1" | "Group2" | "Group3") {
                return Err(AppError::InvalidInput("非法 WinX 分组".into()));
            }
            let fname = win_util::validate_safe_name(parts[2], 160)?;
            let base = winx_dir().ok_or_else(|| AppError::System("无法定位 WinX 目录".into()))?;
            let gdir = base.join(group);
            let active_p = gdir.join(&fname);
            let off_p = gdir.join(format!("{fname}.pccontrol_off"));
            if target_mode != "hidden" {
                if off_p.exists() {
                    move_file_replace(&off_p, &active_p)
                        .map_err(|e| AppError::System(format!("恢复 WinX 项失败: {e}")))?;
                }
            } else if active_p.exists() {
                move_file_replace(&active_p, &off_p)
                    .map_err(|e| AppError::System(format!("停用 WinX 项失败: {e}")))?;
            }
            Ok(false)
        }
        _ => Err(AppError::InvalidInput(format!("无法识别的右键菜单 ID: {id}"))),
    }
}

fn id_requires_elevation(id: &str) -> bool {
    id.starts_with("reg|HKLM|") || id.starts_with("shellex|") || id.starts_with("shellnew|HKLM|")
}

fn mode_label(mode: &str) -> &'static str {
    match mode {
        "hidden" => "隐藏",
        "shift" => "仅 Shift+右键显示",
        _ => "直接显示",
    }
}

fn parse_target_mode(input: &Value) -> AppResult<String> {
    if let Some(m) = input.get("mode").and_then(Value::as_str) {
        return match m {
            "visible" | "shift" | "hidden" => Ok(m.to_string()),
            _ => Err(AppError::InvalidInput(format!("不支持的显示模式: {m}"))),
        };
    }
    if let Some(enabled) = input.get("enabled").and_then(Value::as_bool) {
        return Ok(if enabled { "visible" } else { "hidden" }.into());
    }
    Err(AppError::InvalidInput("缺少 mode 或 enabled 参数".into()))
}

// ==================== Action 1: Toggle / 3-State Mode ====================

pub struct ContextMenuToggleAction;

impl ActionHandler for ContextMenuToggleAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "tweaks.context_menu.toggle".into(),
            module: "system".into(),
            title: "调整右键菜单项显示状态".into(),
            description: "采用无损软控制（LegacyDisable / Extended / 官方 Shell Extensions\\Blocked / ShellNew 重命名）调整右键菜单项，随时可回滚".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let id = input
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少菜单项 id".into()))?;
        let target_mode = parse_target_mode(input)?;
        let parts: Vec<&str> = id.splitn(3, '|').collect();
        if parts.first().copied() == Some("reg") && parts.len() == 3 && is_protected_shell_verb(parts[2]) {
            return Err(AppError::InvalidInput(format!(
                "该右键命令 ({}) 为 Windows 核心基础操作，已加锁保护禁止隐藏或修改",
                parts[2]
            )));
        }
        if parts.first().copied() == Some("shellex")
            && parts.len() == 2
            && target_mode == "hidden"
            && is_protected_clsid(parts[1])
        {
            return Err(AppError::InvalidInput(
                "该扩展为 Windows 核心基础右键功能，已加锁保护禁止屏蔽".into(),
            ));
        }
        let label = input.get("label").and_then(Value::as_str).unwrap_or(id);
        let prev_mode = read_current_item_mode(id);
        let needs_elev = id_requires_elevation(id);
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("将右键项「{label}」设为{}", mode_label(&target_mode)),
            requires_elevation: needs_elev,
            risk: if needs_elev {
                RiskLevel::Elevated
            } else {
                RiskLevel::Safe
            },
            before: json!({ "id": id, "label": label, "mode": prev_mode }),
            after: json!({ "id": id, "label": label, "mode": target_mode }),
            changed: prev_mode != target_mode,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let id = input
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少菜单项 id".into()))?;
        let target_mode = parse_target_mode(input)?;
        let label = input.get("label").and_then(Value::as_str).unwrap_or(id);
        let prev_mode = read_current_item_mode(id);
        let used_elev = apply_context_menu_mode(id, &target_mode, ctx)?;
        record_managed_hidden(ctx.store, id, &prev_mode, &target_mode);
        let note = if id.starts_with("winx|") || id.starts_with("shellex|") {
            "（若旧窗口未刷新，点「刷新桌面」立即生效）"
        } else {
            ""
        };
        Ok((
            format!("已将右键项「{label}」设为{}{note}", mode_label(&target_mode)),
            json!({ "id": id, "mode": target_mode }),
            used_elev,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let id = snapshot
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少菜单项 id".into()))?;
        let prev_mode = snapshot
            .get("mode")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| {
                snapshot
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .map(|b| if b { "visible".into() } else { "hidden".into() })
            })
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少先前状态".into()))?;
        let label = snapshot.get("label").and_then(Value::as_str).unwrap_or(id);
        let cur_mode = read_current_item_mode(id);
        let used_elev = apply_context_menu_mode(id, &prev_mode, ctx)?;
        record_managed_hidden(ctx.store, id, &cur_mode, &prev_mode);
        Ok((
            format!("已还原右键项「{label}」为{}", mode_label(&prev_mode)),
            snapshot.clone(),
            used_elev,
        ))
    }
}

// ==================== Action 2: Custom Right-Click Entry Builder (Pure HKCU, 0 UAC) ====================

fn target_to_shell_base(target: &str) -> Option<&'static str> {
    match target {
        "file" => Some(r"Software\Classes\*\shell"),
        "folder" => Some(r"Software\Classes\Directory\shell"),
        "background" => Some(r"Software\Classes\Directory\Background\shell"),
        "desktop" => Some(r"Software\Classes\DesktopBackground\shell"),
        _ => None,
    }
}

struct BuiltCustomEntry {
    is_new_md: bool,
    label: String,
    verb_key: String,
    targets: Vec<String>,
    exe_path: String,
    custom_args: Option<String>,
    icon: String,
    shift_only: bool,
}

fn parse_custom_add_input(input: &Value) -> AppResult<BuiltCustomEntry> {
    let shift_only = input
        .get("shiftOnly")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    if let Some(tpl) = input.get("presetTemplate").and_then(Value::as_str) {
        return match tpl {
            "copy_path" => Ok(BuiltCustomEntry {
                is_new_md: false,
                label: "复制文件路径".into(),
                verb_key: format!("{CUSTOM_VERB_PREFIX}copy_path"),
                targets: vec!["file".into(), "folder".into()],
                exe_path: r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe".into(),
                // Safe arg passing: target path sits after `#` so PowerShell never parses `%1`
                // as shell syntax (blocks `& | ^ % $() ' ;` injection); trailing `.` prevents drive-root `\"` escaping.
                custom_args: Some(
                    r#"-NoProfile -WindowStyle Hidden -Command "$a=[Environment]::GetCommandLineArgs(); $p=$a[$a.Length-1]; if ($p.EndsWith('.')) { $p=$p.Substring(0,$p.Length-1) }; Set-Clipboard -Value $p; exit #" "%1.""#.into(),
                ),
                icon: r"imageres.dll,-5302".into(),
                shift_only,
            }),
            "notepad" => Ok(BuiltCustomEntry {
                is_new_md: false,
                label: "用记事本打开".into(),
                verb_key: format!("{CUSTOM_VERB_PREFIX}notepad"),
                targets: vec!["file".into()],
                exe_path: r"C:\Windows\System32\notepad.exe".into(),
                custom_args: Some("\"%1\"".into()),
                icon: r"C:\Windows\System32\notepad.exe,0".into(),
                shift_only,
            }),
            "powershell" => Ok(BuiltCustomEntry {
                is_new_md: false,
                label: "在此处打开 PowerShell".into(),
                verb_key: format!("{CUSTOM_VERB_PREFIX}powershell"),
                targets: vec!["folder".into(), "background".into()],
                exe_path: r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe".into(),
                custom_args: Some(
                    r#"-NoExit -Command "$a=[Environment]::GetCommandLineArgs(); $p=$a[$a.Length-1]; if ($p.EndsWith('.')) { $p=$p.Substring(0,$p.Length-1) }; Set-Location -LiteralPath $p #" "%V.""#.into(),
                ),
                icon: r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe,0".into(),
                shift_only,
            }),
            "cmd" => Ok(BuiltCustomEntry {
                is_new_md: false,
                label: "在此处打开命令提示符".into(),
                verb_key: format!("{CUSTOM_VERB_PREFIX}cmd"),
                targets: vec!["folder".into(), "background".into()],
                exe_path: r"C:\Windows\System32\cmd.exe".into(),
                custom_args: Some("/s /k pushd \"%V\"".into()),
                icon: r"C:\Windows\System32\cmd.exe,0".into(),
                shift_only,
            }),
            "new_md" => Ok(BuiltCustomEntry {
                is_new_md: true,
                label: "新建 Markdown 文档 (.md)".into(),
                verb_key: String::new(),
                targets: vec!["shellnew".into()],
                exe_path: String::new(),
                custom_args: None,
                icon: String::new(),
                shift_only: false,
            }),
            other => Err(AppError::InvalidInput(format!("未知右键快捷模板: {other}"))),
        };
    }

    let label = input
        .get("label")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if label.is_empty() || label.chars().count() > 48 || label.chars().any(char::is_control) {
        return Err(AppError::InvalidInput(
            "菜单显示名称不能为空、不能含控制字符，且不超过 48 字".into(),
        ));
    }
    let exe_path = input
        .get("exePath")
        .and_then(Value::as_str)
        .map(|s| s.trim().trim_matches('"'))
        .unwrap_or("");
    if exe_path.is_empty() || exe_path.len() > 400 || exe_path.chars().any(char::is_control) {
        return Err(AppError::InvalidInput("请选择有效的程序路径 (.exe)".into()));
    }
    let custom_args = input
        .get("args")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(ref a) = custom_args {
        if a.len() > 500 || a.chars().any(char::is_control) {
            return Err(AppError::InvalidInput("自定义参数长度超限或含非法字符".into()));
        }
    }
    let targets: Vec<String> = input
        .get("targets")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .filter(|t| target_to_shell_base(t).is_some())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if targets.is_empty() {
        return Err(AppError::InvalidInput(
            "请至少勾选一个出现位置（文件 / 文件夹 / 空白处 / 桌面）".into(),
        ));
    }
    let icon = input
        .get("icon")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("{exe_path},0"));

    Ok(BuiltCustomEntry {
        is_new_md: false,
        label: label.to_string(),
        verb_key: slugify_custom_key(label),
        targets,
        exe_path: exe_path.to_string(),
        custom_args,
        icon,
        shift_only,
    })
}

fn snapshot_reg_string_values(hive: RegHive, subkey: &str) -> Vec<Value> {
    reg::enum_string_values(hive, subkey, false)
        .into_iter()
        .map(|rv| {
            json!({
                "name": rv.name,
                "value": rv.value,
                "isExpandSz": rv.is_expand_sz,
            })
        })
        .collect()
}

fn restore_reg_string_values(hive: RegHive, subkey: &str, values: &[Value]) -> AppResult<()> {
    for v in values {
        if let (Some(name), Some(val)) = (
            v.get("name").and_then(Value::as_str),
            v.get("value").and_then(Value::as_str),
        ) {
            let expand = v.get("isExpandSz").and_then(Value::as_bool).unwrap_or(false);
            reg::write_string(hive, subkey, name, val, expand, false)?;
        }
    }
    Ok(())
}

fn snapshot_hkcu_custom_verb(subkey: &str) -> Value {
    let existed = reg::key_exists(RegHive::Hkcu, subkey, false);
    if !existed {
        return json!({ "subkey": subkey, "existed": false });
    }
    let root_vals = snapshot_reg_string_values(RegHive::Hkcu, subkey);
    let cmd_key = format!("{subkey}\\command");
    let cmd_vals = snapshot_reg_string_values(RegHive::Hkcu, &cmd_key);
    json!({
        "subkey": subkey,
        "existed": true,
        "rootValues": root_vals,
        "commandValues": cmd_vals,
    })
}

fn restore_hkcu_custom_verb(snap: &Value) -> AppResult<()> {
    let Some(subkey) = snap.get("subkey").and_then(Value::as_str) else {
        return Ok(());
    };
    if !is_custom_hkcu_subkey(subkey) {
        return Ok(());
    }
    let _ = reg::delete_tree(RegHive::Hkcu, subkey);
    if snap.get("existed").and_then(Value::as_bool).unwrap_or(false) {
        if let Some(root_vals) = snap.get("rootValues").and_then(Value::as_array) {
            restore_reg_string_values(RegHive::Hkcu, subkey, root_vals)?;
        }
        if let Some(cmd_vals) = snap.get("commandValues").and_then(Value::as_array) {
            if !cmd_vals.is_empty() {
                let cmd_key = format!("{subkey}\\command");
                restore_reg_string_values(RegHive::Hkcu, &cmd_key, cmd_vals)?;
            }
        }
    }
    Ok(())
}

pub struct ContextMenuCustomAddAction;

impl ActionHandler for ContextMenuCustomAddAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "tweaks.context_menu.custom_add".into(),
            module: "system".into(),
            title: "自定义添加右键菜单项".into(),
            description: "在当前用户 (HKCU) 安全写入自定义右键菜单项或常用快捷模板，无需管理员权限且支持一键回滚删除".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let built = parse_custom_add_input(input)?;
        let (created_keys, prior_md, prior_keys) = if built.is_new_md {
            let sn = r"Software\Classes\.md\ShellNew";
            let existed = reg::key_exists(RegHive::Hkcu, sn, false);
            let vals = if existed {
                snapshot_reg_string_values(RegHive::Hkcu, sn)
            } else {
                Vec::new()
            };
            (
                vec![sn.to_string()],
                Some(json!({ "existed": existed, "values": vals })),
                Vec::new(),
            )
        } else {
            let keys: Vec<String> = built
                .targets
                .iter()
                .filter_map(|t| target_to_shell_base(t).map(|b| format!("{b}\\{}", built.verb_key)))
                .collect();
            let priors: Vec<Value> = keys.iter().map(|k| snapshot_hkcu_custom_verb(k)).collect();
            (keys, None, priors)
        };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("添加自定义右键项「{}」", built.label),
            requires_elevation: false,
            risk: RiskLevel::Safe,
            before: json!({
                "isNewMd": built.is_new_md,
                "createdKeys": created_keys,
                "priorMd": prior_md,
                "priorKeys": prior_keys,
                "label": built.label,
            }),
            after: json!({
                "label": built.label,
                "targets": built.targets,
                "shiftOnly": built.shift_only,
            }),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let built = parse_custom_add_input(input)?;
        if built.is_new_md {
            let sn = r"Software\Classes\.md\ShellNew";
            let prior_existed = reg::key_exists(RegHive::Hkcu, sn, false);
            let prior_vals = if prior_existed {
                snapshot_reg_string_values(RegHive::Hkcu, sn)
            } else {
                Vec::new()
            };
            let write_res: AppResult<()> = (|| {
                reg::write_string(RegHive::Hkcu, sn, "NullFile", "", false, false)?;
                reg::write_string(RegHive::Hkcu, sn, "WinDeckCustom", "1", false, false)?;
                Ok(())
            })();
            if let Err(err) = write_res {
                let _ = reg::delete_tree(RegHive::Hkcu, sn);
                if prior_existed {
                    let _ = restore_reg_string_values(RegHive::Hkcu, sn, &prior_vals);
                }
                return Err(err);
            }
            let _ = reg::delete_value(RegHive::Hkcu, EXPLORER_SHELLNEW_CACHE_KEY, "Classes", false);
            win_util::notify_shell_assoc_changed();
            return Ok((
                "已添加「新建 Markdown 文档 (.md)」到右键新建菜单".into(),
                json!({ "added": sn }),
                false,
            ));
        }

        let mut written = Vec::new();
        let mut prior_snaps: Vec<Value> = Vec::new();
        for t in &built.targets {
            let Some(base) = target_to_shell_base(t) else {
                continue;
            };
            let subkey = format!("{base}\\{}", built.verb_key);
            let cmd_key = format!("{subkey}\\command");
            let cmd_str = build_custom_command(&built.exe_path, built.custom_args.as_deref(), t);
            let prior = snapshot_hkcu_custom_verb(&subkey);

            let step_res: AppResult<()> = (|| {
                reg::write_string(RegHive::Hkcu, &subkey, "", &built.label, false, false)?;
                reg::write_string(RegHive::Hkcu, &subkey, "MUIVerb", &built.label, false, false)?;
                reg::write_string(RegHive::Hkcu, &subkey, "Icon", &built.icon, false, false)?;
                reg::write_string(RegHive::Hkcu, &subkey, "WinDeckCustom", "1", false, false)?;
                if built.shift_only {
                    reg::write_string(RegHive::Hkcu, &subkey, "Extended", "", false, false)?;
                } else {
                    let _ = reg::delete_value(RegHive::Hkcu, &subkey, "Extended", false);
                }
                let _ = reg::delete_value(RegHive::Hkcu, &subkey, "LegacyDisable", false);
                reg::write_string(RegHive::Hkcu, &cmd_key, "", &cmd_str, false, false)?;
                Ok(())
            })();

            if let Err(err) = step_res {
                let _ = restore_hkcu_custom_verb(&prior);
                for prev_snap in prior_snaps.iter().rev() {
                    let _ = restore_hkcu_custom_verb(prev_snap);
                }
                return Err(err);
            }
            prior_snaps.push(prior);
            written.push(subkey);
        }
        win_util::notify_shell_assoc_changed();
        Ok((
            format!("已添加自定义右键项「{}」（{} 处生效，无需重启）", built.label, written.len()),
            json!({ "label": built.label, "written": written }),
            false,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        _ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let label = snapshot
            .get("label")
            .and_then(Value::as_str)
            .unwrap_or("自定义右键项");
        let is_new_md = snapshot
            .get("isNewMd")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if is_new_md {
            let sn = r"Software\Classes\.md\ShellNew";
            reg::delete_tree(RegHive::Hkcu, sn)?;
            if let Some(prior_md) = snapshot.get("priorMd") {
                if prior_md.get("existed").and_then(Value::as_bool).unwrap_or(false) {
                    if let Some(vals) = prior_md.get("values").and_then(Value::as_array) {
                        restore_reg_string_values(RegHive::Hkcu, sn, vals)?;
                    }
                }
            }
            let _ = reg::delete_value(RegHive::Hkcu, EXPLORER_SHELLNEW_CACHE_KEY, "Classes", false);
            win_util::notify_shell_assoc_changed();
            return Ok((format!("已撤销添加「{label}」"), snapshot.clone(), false));
        }
        if let Some(prior_keys) = snapshot.get("priorKeys").and_then(Value::as_array) {
            if !prior_keys.is_empty() {
                for pk in prior_keys {
                    restore_hkcu_custom_verb(pk)?;
                }
                win_util::notify_shell_assoc_changed();
                return Ok((format!("已撤销添加自定义右键项「{label}」"), snapshot.clone(), false));
            }
        }
        let keys = snapshot
            .get("createdKeys")
            .and_then(Value::as_array)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少已创建键列表".into()))?;
        for k in keys {
            if let Some(sub) = k.as_str() {
                if is_custom_hkcu_subkey(sub) {
                    let _ = reg::delete_tree(RegHive::Hkcu, sub);
                }
            }
        }
        win_util::notify_shell_assoc_changed();
        Ok((format!("已撤销添加自定义右键项「{label}」"), snapshot.clone(), false))
    }
}

// ==================== Action 3: Delete User-Created Custom Entry ====================

fn is_custom_hkcu_shellnew(parent_subkey: &str) -> Option<(String, bool)> {
    if !is_allowed_shellnew_parent(parent_subkey) {
        return None;
    }
    let active_key = format!(r"{parent_subkey}\ShellNew");
    if reg::read_string(RegHive::Hkcu, &active_key, "WinDeckCustom", false)
        .map(|(v, _)| v == "1")
        .unwrap_or(false)
    {
        return Some((active_key, true));
    }
    let off_key = format!(r"{parent_subkey}\{SHELLNEW_OFF_NAME}");
    if reg::read_string(RegHive::Hkcu, &off_key, "WinDeckCustom", false)
        .map(|(v, _)| v == "1")
        .unwrap_or(false)
    {
        return Some((off_key, false));
    }
    None
}

pub struct ContextMenuCustomDeleteAction;

impl ActionHandler for ContextMenuCustomDeleteAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "tweaks.context_menu.custom_delete".into(),
            module: "system".into(),
            title: "删除自定义右键菜单项".into(),
            description: "仅删除你在 WinDeck 中创建的 HKCU 自定义右键项，删除前自动备份键值支持撤销".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let id = input
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少菜单项 id".into()))?;
        let label = input.get("label").and_then(Value::as_str).unwrap_or(id);
        let parts: Vec<&str> = id.splitn(3, '|').collect();

        if parts.len() == 3 && parts[0] == "shellnew" && parts[1] == "HKCU" {
            let parent = parts[2];
            let Some((sn_key, was_enabled)) = is_custom_hkcu_shellnew(parent) else {
                return Err(AppError::InvalidInput(
                    "仅允许删除在 WinDeck 中创建的自定义新建菜单项（系统与第三方模板请使用“隐藏”）".into(),
                ));
            };
            let values = snapshot_reg_string_values(RegHive::Hkcu, &sn_key);
            return Ok(ActionPreview {
                action_id: self.spec().id,
                title: self.spec().title,
                summary: format!("删除自定义新建菜单项「{label}」"),
                requires_elevation: false,
                risk: RiskLevel::Safe,
                before: json!({
                    "kind": "shellnew",
                    "parentSubkey": parent,
                    "wasEnabled": was_enabled,
                    "label": label,
                    "values": values,
                }),
                after: json!({ "deleted": sn_key }),
                changed: true,
            });
        }

        if parts.len() != 3 || parts[0] != "reg" || parts[1] != "HKCU" || !is_custom_hkcu_subkey(parts[2]) {
            return Err(AppError::InvalidInput(
                "仅允许删除在 WinDeck 中创建的自定义右键菜单项（系统与第三方项请使用“隐藏”）".into(),
            ));
        }
        let subkey = parts[2];
        let (cmd, cmd_expand) =
            reg::read_string(RegHive::Hkcu, &format!("{subkey}\\command"), "", false)
                .unwrap_or_else(|| (String::new(), false));
        let (icon, icon_expand) = reg::read_string(RegHive::Hkcu, subkey, "Icon", false)
            .unwrap_or_else(|| (String::new(), false));
        let (mui, mui_expand) = reg::read_string(RegHive::Hkcu, subkey, "MUIVerb", false)
            .unwrap_or_else(|| (label.to_string(), false));
        let (def_val, def_expand) = reg::read_string(RegHive::Hkcu, subkey, "", false)
            .unwrap_or_else(|| (mui.clone(), false));
        let extended = reg::value_exists(RegHive::Hkcu, subkey, "Extended", false);
        let legacy_disable = reg::value_exists(RegHive::Hkcu, subkey, "LegacyDisable", false);
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("删除自定义右键项「{label}」"),
            requires_elevation: false,
            risk: RiskLevel::Safe,
            before: json!({
                "kind": "shell",
                "subkey": subkey,
                "label": mui,
                "muiExpandSz": mui_expand,
                "defaultValue": def_val,
                "defaultExpandSz": def_expand,
                "command": cmd,
                "commandExpandSz": cmd_expand,
                "icon": icon,
                "iconExpandSz": icon_expand,
                "extended": extended,
                "legacyDisable": legacy_disable,
            }),
            after: json!({ "deleted": subkey }),
            changed: reg::key_exists(RegHive::Hkcu, subkey, false),
        })
    }

    fn apply(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let id = input
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少菜单项 id".into()))?;
        let label = input.get("label").and_then(Value::as_str).unwrap_or(id);
        let parts: Vec<&str> = id.splitn(3, '|').collect();

        if parts.len() == 3 && parts[0] == "shellnew" && parts[1] == "HKCU" {
            let parent = parts[2];
            let Some((sn_key, _)) = is_custom_hkcu_shellnew(parent) else {
                return Err(AppError::InvalidInput("仅允许删除 WinDeck 自定义新建菜单项".into()));
            };
            let active_key = format!(r"{parent}\ShellNew");
            let off_key = format!(r"{parent}\{SHELLNEW_OFF_NAME}");
            if reg::key_exists(RegHive::Hkcu, &active_key, false) {
                reg::delete_tree(RegHive::Hkcu, &active_key)?;
            }
            if reg::key_exists(RegHive::Hkcu, &off_key, false) {
                reg::delete_tree(RegHive::Hkcu, &off_key)?;
            }
            let _ = reg::delete_value(RegHive::Hkcu, EXPLORER_SHELLNEW_CACHE_KEY, "Classes", false);
            win_util::notify_shell_assoc_changed();
            return Ok((
                format!("已删除自定义新建菜单项「{label}」"),
                json!({ "deleted": sn_key }),
                false,
            ));
        }

        if parts.len() != 3 || parts[0] != "reg" || parts[1] != "HKCU" || !is_custom_hkcu_subkey(parts[2]) {
            return Err(AppError::InvalidInput("仅允许删除 WinDeck 自定义右键项".into()));
        }
        reg::delete_tree(RegHive::Hkcu, parts[2])?;
        win_util::notify_shell_assoc_changed();
        Ok((
            format!("已删除自定义右键项「{label}」"),
            json!({ "deleted": parts[2] }),
            false,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        _ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        if snapshot.get("kind").and_then(Value::as_str) == Some("shellnew") {
            let parent = snapshot
                .get("parentSubkey")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 ShellNew 路径".into()))?;
            if !is_allowed_shellnew_parent(parent) {
                return Err(AppError::RollbackUnavailable("快照 ShellNew 路径非法".into()));
            }
            let was_enabled = snapshot
                .get("wasEnabled")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let target_key = if was_enabled {
                format!(r"{parent}\ShellNew")
            } else {
                format!(r"{parent}\{SHELLNEW_OFF_NAME}")
            };
            let values = snapshot
                .get("values")
                .and_then(Value::as_array)
                .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 ShellNew 键值".into()))?;
            restore_reg_string_values(RegHive::Hkcu, &target_key, values)?;
            let _ = reg::delete_value(RegHive::Hkcu, EXPLORER_SHELLNEW_CACHE_KEY, "Classes", false);
            win_util::notify_shell_assoc_changed();
            let label = snapshot.get("label").and_then(Value::as_str).unwrap_or("自定义新建项");
            return Ok((format!("已恢复自定义新建菜单项「{label}」"), snapshot.clone(), false));
        }

        let subkey = snapshot
            .get("subkey")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 subkey".into()))?;
        if !is_custom_hkcu_subkey(subkey) {
            return Err(AppError::RollbackUnavailable("快照路径非法".into()));
        }
        let label = snapshot.get("label").and_then(Value::as_str).unwrap_or("自定义项");
        let mui_expand = snapshot.get("muiExpandSz").and_then(Value::as_bool).unwrap_or(false);
        let def_val = snapshot
            .get("defaultValue")
            .and_then(Value::as_str)
            .unwrap_or(label);
        let def_expand = snapshot
            .get("defaultExpandSz")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let cmd = snapshot.get("command").and_then(Value::as_str).unwrap_or("");
        let cmd_expand = snapshot
            .get("commandExpandSz")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let icon = snapshot.get("icon").and_then(Value::as_str).unwrap_or("");
        let icon_expand = snapshot
            .get("iconExpandSz")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let extended = snapshot.get("extended").and_then(Value::as_bool).unwrap_or(false);
        let legacy_disable = snapshot
            .get("legacyDisable")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        reg::write_string(RegHive::Hkcu, subkey, "", def_val, def_expand, false)?;
        reg::write_string(RegHive::Hkcu, subkey, "MUIVerb", label, mui_expand, false)?;
        if !icon.is_empty() {
            reg::write_string(RegHive::Hkcu, subkey, "Icon", icon, icon_expand, false)?;
        }
        reg::write_string(RegHive::Hkcu, subkey, "WinDeckCustom", "1", false, false)?;
        if extended {
            reg::write_string(RegHive::Hkcu, subkey, "Extended", "", false, false)?;
        }
        if legacy_disable {
            reg::write_string(RegHive::Hkcu, subkey, "LegacyDisable", "", false, false)?;
        }
        if !cmd.is_empty() {
            reg::write_string(
                RegHive::Hkcu,
                &format!("{subkey}\\command"),
                "",
                cmd,
                cmd_expand,
                false,
            )?;
        }
        win_util::notify_shell_assoc_changed();
        Ok((format!("已恢复自定义右键项「{label}」"), snapshot.clone(), false))
    }
}

// ==================== Action 4: One-Click Reversible Presets ====================

pub struct ContextMenuBatchPresetAction;

impl ActionHandler for ContextMenuBatchPresetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "tweaks.context_menu.batch_preset".into(),
            module: "system".into(),
            title: "右键菜单一键精简 / 恢复".into(),
            description: "批量隐藏常见系统多余右键项（授予访问权限、包含到库、还原以前的版本等），或一键恢复由 WinDeck 隐藏的项，支持整体撤销".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let preset = input
            .get("preset")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少 preset 参数".into()))?;
        let all = list_context_menu_items(ctx.store)?;
        let mut ops: Vec<Value> = Vec::new();
        let mut needs_elev = false;

        match preset {
            "clean_system_bloat" => {
                for item in all {
                    if item.recommended_hide && item.enabled && !item.locked {
                        if id_requires_elevation(&item.id) {
                            needs_elev = true;
                        }
                        ops.push(json!({
                            "id": item.id,
                            "label": item.label,
                            "prevMode": item.mode,
                            "targetMode": "hidden",
                        }));
                    }
                }
            }
            "restore_all_hidden" => {
                // Only restore items previously hidden by WinDeck (tracked in kv_store) so we
                // NEVER strip Windows-default LegacyDisable/Extended verbs or Group Policy COM blocks.
                for item in all {
                    if let Some(target_mode) = item.restore_mode {
                        needs_elev |= id_requires_elevation(&item.id);
                        ops.push(json!({
                            "id": item.id,
                            "label": item.label,
                            "prevMode": item.mode,
                            "targetMode": target_mode,
                        }));
                    }
                }
            }
            other => {
                return Err(AppError::InvalidInput(format!("不支持的右键预设: {other}")));
            }
        }

        let summary = if preset == "clean_system_bloat" {
            format!("一键隐藏 {} 项常见系统多余右键项", ops.len())
        } else {
            format!("一键恢复 {} 项由 WinDeck 隐藏的右键菜单项", ops.len())
        };
        let changed = !ops.is_empty();
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary,
            requires_elevation: needs_elev,
            risk: if needs_elev {
                RiskLevel::Elevated
            } else {
                RiskLevel::Safe
            },
            before: json!({ "preset": preset, "ops": ops }),
            after: json!({ "preset": preset, "count": ops.len() }),
            changed,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let prev = self.preview(input, ctx)?;
        let ops = prev
            .before
            .get("ops")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if ops.is_empty() {
            return Ok((
                "没有需要处理的 WinDeck 托管右键菜单项（已处于目标状态）".into(),
                json!({ "count": 0 }),
                false,
            ));
        }
        let mut used_elev = false;
        let mut applied_history: Vec<(String, String, String)> = Vec::new();
        let mut skipped_protected: Vec<String> = Vec::new();

        for op in &ops {
            let Some(id) = op.get("id").and_then(Value::as_str) else {
                continue;
            };
            let label = op.get("label").and_then(Value::as_str).unwrap_or(id);
            let prev_mode = op.get("prevMode").and_then(Value::as_str).unwrap_or("visible");
            let target = op.get("targetMode").and_then(Value::as_str).unwrap_or("hidden");

            match apply_context_menu_mode(id, target, ctx) {
                Ok(elev) => {
                    if elev {
                        used_elev = true;
                    }
                    record_managed_hidden(ctx.store, id, prev_mode, target);
                    applied_history.push((
                        id.to_string(),
                        prev_mode.to_string(),
                        target.to_string(),
                    ));
                }
                Err(err) if is_trusted_installer_write_error(&err) => {
                    // Gracefully skip TrustedInstaller / UCPD read-only HKLM keys instead of aborting.
                    skipped_protected.push(label.to_string());
                }
                Err(err) => {
                    // Compensating rollback of every item mutated earlier in this batch!
                    for (prev_id, orig_mode, cur_mode) in applied_history.iter().rev() {
                        if apply_context_menu_mode(prev_id, orig_mode, ctx).is_ok() {
                            record_managed_hidden(ctx.store, prev_id, cur_mode, orig_mode);
                        }
                    }
                    return Err(err);
                }
            }
        }

        let applied = applied_history.len();
        if applied == 0 && !skipped_protected.is_empty() {
            return Err(AppError::System(format!(
                "目标右键项均受系统 TrustedInstaller/安全策略保护，无法修改：{}",
                skipped_protected.join("、")
            )));
        }

        let preset = input.get("preset").and_then(Value::as_str).unwrap_or("");
        let skip_note = if skipped_protected.is_empty() {
            String::new()
        } else {
            format!("，已跳过 {} 项受系统保护的只读键", skipped_protected.len())
        };
        let msg = if preset == "clean_system_bloat" {
            format!("已一键隐藏 {applied} 项系统多余右键项{skip_note}（随时可恢复，点「刷新桌面」立即生效）")
        } else {
            format!("已一键恢复 {applied} 项 WinDeck 隐藏的右键菜单项{skip_note}（点「刷新桌面」立即生效）")
        };
        Ok((
            msg,
            json!({ "applied": applied, "skippedProtected": skipped_protected }),
            used_elev,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let ops = snapshot
            .get("ops")
            .and_then(Value::as_array)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少批量操作明细".into()))?;
        let mut used_elev = false;
        let mut restored = 0usize;
        for op in ops.iter().rev() {
            let Some(id) = op.get("id").and_then(Value::as_str) else {
                continue;
            };
            let prev = op.get("prevMode").and_then(Value::as_str).unwrap_or("visible");
            let cur = read_current_item_mode(id);
            if cur == prev {
                record_managed_hidden(ctx.store, id, &cur, prev);
                continue;
            }
            match apply_context_menu_mode(id, prev, ctx) {
                Ok(elev) => {
                    if elev {
                        used_elev = true;
                    }
                    record_managed_hidden(ctx.store, id, &cur, prev);
                    restored += 1;
                }
                Err(err) if is_trusted_installer_write_error(&err) => {
                    // Key was never mutated or is protected by TrustedInstaller; skip cleanly.
                }
                Err(err) => return Err(err),
            }
        }
        Ok((
            format!("已整体还原 {restored} 项右键菜单设置"),
            snapshot.clone(),
            used_elev,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_context_menu_subkeys_and_custom_keys() {
        assert!(is_allowed_context_menu_subkey(r"Software\Classes\*\shell\VSCode"));
        assert!(is_allowed_context_menu_subkey(
            r"Software\Classes\AllFilesystemObjects\shell\WinDeckCustom_test"
        ));
        assert!(is_allowed_context_menu_subkey(
            r"Software\Classes\Directory\Background\shell\git_shell"
        ));
        assert!(!is_allowed_context_menu_subkey(
            r"Software\Classes\*\shell\VSCode\command"
        ));
        assert!(!is_allowed_context_menu_subkey(
            r"Software\Microsoft\Windows\CurrentVersion\Run"
        ));
        assert!(!is_allowed_context_menu_subkey(r"Software\Classes\*\shell\..\bad"));

        assert!(is_custom_hkcu_subkey(
            r"Software\Classes\*\shell\WinDeckCustom_notepad"
        ));
        assert!(!is_custom_hkcu_subkey(r"Software\Classes\*\shell\VSCode"));
    }

    #[test]
    fn validates_clsids_and_protected_guards() {
        assert!(is_valid_clsid("{23170F69-40C1-278A-1000-000100020000}"));
        assert!(is_valid_clsid("{f81e9010-6ea4-11ce-a7ff-00aa003ca9f6}"));
        assert!(!is_valid_clsid("23170F69-40C1-278A-1000-000100020000"));
        assert!(!is_valid_clsid("{ZZZZ0F69-40C1-278A-1000-000100020000}"));
        assert!(!is_valid_clsid("{short}"));
        assert!(is_protected_clsid("{09799AFB-AD67-11D1-ABCD-00C04FC30936}"));
        assert!(is_protected_clsid("{D969A300-E7FF-11d0-A93B-00A0C90F2719}"));
        assert!(!is_protected_clsid("{f81e9010-6ea4-11ce-a7ff-00aa003ca9f6}"));
    }

    #[test]
    fn validates_shellnew_parents_and_protects_lnk() {
        assert!(is_allowed_shellnew_parent(r"Software\Classes\.docx"));
        assert!(is_allowed_shellnew_parent(
            r"Software\Classes\.docx\Word.Document.12"
        ));
        assert!(!is_allowed_shellnew_parent(r"Software\Classes\.lnk"));
        assert!(!is_allowed_shellnew_parent(r"Software\Classes\Folder"));
        assert!(!is_allowed_shellnew_parent(r"Software\Classes\.txt\a\b"));
        assert!(!is_allowed_shellnew_parent(r"Software\Classes\..\.txt"));
    }

    #[test]
    fn cleans_accelerators_and_builds_safe_commands() {
        assert_eq!(clean_menu_label("在终端中打开(&T)"), "在终端中打开");
        assert_eq!(clean_menu_label("&Open with Code"), "Open with Code");
        assert_eq!(
            build_custom_command(r"C:\Program Files\App\app.exe", None, "file"),
            "\"C:\\Program Files\\App\\app.exe\" \"%1\""
        );
        assert_eq!(
            build_custom_command(r"C:\Tools\wt.exe", None, "background"),
            "\"C:\\Tools\\wt.exe\" \"%V.\""
        );
        let slug = slugify_custom_key("用 VS Code 打开");
        assert!(slug.starts_with(CUSTOM_VERB_PREFIX));
        assert!(slug.is_ascii());
    }

    #[test]
    fn protects_core_shell_verbs_against_mutation() {
        for verb in PROTECTED_SHELL_VERBS {
            let subkey = format!(r"Software\Classes\Folder\shell\{verb}");
            assert!(is_protected_shell_verb(&subkey));
            assert!(is_protected_shell_verb(&verb.to_ascii_uppercase()));
            assert!(set_hklm_context_menu_direct(&subkey, false, None).is_err());
            assert!(set_hklm_context_menu_direct(&subkey, true, Some(true)).is_err());
        }
        assert!(!is_protected_shell_verb(r"Software\Classes\*\shell\VSCode"));
    }

    #[test]
    fn copy_path_and_powershell_presets_avoid_command_injection() {
        let cp = parse_custom_add_input(&json!({ "presetTemplate": "copy_path" })).unwrap();
        let cp_cmd = build_custom_command(&cp.exe_path, cp.custom_args.as_deref(), "file");
        assert!(
            !cp_cmd.to_ascii_lowercase().contains("cmd.exe"),
            "copy_path must not invoke cmd.exe: {cp_cmd}"
        );
        assert!(!cp_cmd.contains("echo|set"));
        assert!(cp_cmd.contains("Set-Clipboard"));
        assert!(cp_cmd.contains("\"%1.\""));

        let ps = parse_custom_add_input(&json!({ "presetTemplate": "powershell" })).unwrap();
        let ps_cmd = build_custom_command(&ps.exe_path, ps.custom_args.as_deref(), "background");
        assert!(
            !ps_cmd.contains("'%V'"),
            "powershell preset must not single-quote %V: {ps_cmd}"
        );
        assert!(ps_cmd.contains("Set-Location -LiteralPath"));
        assert!(ps_cmd.contains("\"%V.\""));
    }

    #[test]
    fn managed_hidden_tracking_only_records_windeck_items() {
        let store = Store::open_in_memory().unwrap();
        let id1 = r"reg|HKCU|Software\Classes\*\shell\CustomTest";
        let id2 = "shellex|{f81e9010-6ea4-11ce-a7ff-00aa003ca9f6}";
        record_managed_hidden(&store, id1, "shift", "hidden");
        record_managed_hidden(&store, id2, "visible", "hidden");
        let map = load_managed_hidden_map(&store);
        assert_eq!(map.get(&id1.to_ascii_lowercase()).map(String::as_str), Some("shift"));
        assert_eq!(map.get(&id2.to_ascii_lowercase()).map(String::as_str), Some("visible"));

        record_managed_hidden(&store, id1, "hidden", "shift");
        let map2 = load_managed_hidden_map(&store);
        assert!(!map2.contains_key(&id1.to_ascii_lowercase()));
        assert!(map2.contains_key(&id2.to_ascii_lowercase()));
    }

    #[test]
    fn scan_context_menu_live_smoke_read_only() {
        let t0 = std::time::Instant::now();
        let store = Store::open_in_memory().unwrap();
        let items = list_context_menu_items(&store).expect("read-only scan should succeed");
        let elapsed_ms = t0.elapsed().as_millis();
        assert!(elapsed_ms < 5000, "scan took too long: {elapsed_ms} ms");
        assert!(!items.is_empty(), "should discover at least some context menu entries");
        assert!(items.iter().all(|item| item.restore_mode.is_none()));
        let mut item = items[0].clone();
        item.enabled = false;
        item.locked = false;
        item.supports_shift = true;
        let managed = BTreeMap::from([(item.id.to_ascii_lowercase(), "shift".to_owned())]);
        assert_eq!(restoration_mode(&item, &managed).as_deref(), Some("shift"));
        item.supports_shift = false;
        assert_eq!(restoration_mode(&item, &managed).as_deref(), Some("visible"));
        item.locked = true;
        assert!(restoration_mode(&item, &managed).is_none());
        item.locked = false;
        item.enabled = true;
        assert!(restoration_mode(&item, &managed).is_none());
        let shellex = items.iter().filter(|i| i.kind == "shellex").count();
        let shellnew = items.iter().filter(|i| i.kind == "shellnew").count();
        eprintln!(
            "context_menu smoke: total={}, shellex={}, shellnew={}, elapsed={}ms",
            items.len(),
            shellex,
            shellnew,
            elapsed_ms
        );
        assert!(shellex > 0, "should detect COM shellex ContextMenuHandlers on Windows");
        assert!(shellnew > 0, "should detect ShellNew templates on Windows");
    }
}
