use std::collections::HashSet;
use std::path::PathBuf;

use serde_json::{json, Value};

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::types::{
    ActionPreview, ActionSpec, ElevatedCommand, RiskLevel, UwpAppItem, WingetExportPreview,
    WingetExportPreviewItem,
};
use crate::core::win_util;

// ==================== Win11 Pre-installed UWP (Appx) Debloat ====================

struct UwpMeta {
    prefix: &'static str,
    display_name: &'static str,
    category: &'static str,
    /// "safe" | "caution" | "locked"
    tier: &'static str,
    desc: &'static str,
    store_id: Option<&'static str>,
}

const LOCKED_CORE_EXACT_OR_PREFIX: &[&str] = &[
    "microsoft.windowsstore",
    "microsoft.storepurchaseapp",
    "microsoft.desktopappinstaller",
    "microsoft.sechealthui",
    "microsoft.windows.shellexperiencehost",
    "microsoft.windows.startmenuexperiencehost",
    "microsoft.windows.search",
    // Win11 24H2/25H2/26H2 core Search, Start, Widgets, WinUI 3, IME, Language & Runtime packages
    "microsoft.bingsearch",
    "microsoft.startexperiencesapp",
    "microsoft.widgetsplatformruntime",
    "microsoftcorporationii.winappruntime",
    "microsoft.winappruntime.ddlm",
    "microsoft.languageexperiencepack",
    "microsoft.ink.handwriting",
    "microsoft.applicationcompatibilityenhancements",
    "microsoftwindows.crossdevice",
    "microsoftcorporationii.windowssubsystemforlinux",
    "microsoft.xboxgamecallableui",
    "microsoft.gamingservices",
    "microsoft.winget.client",
    "microsoft.microsoftedgedevtoolsclient",
    "microsoft.lockapp",
    "microsoft.accountscontrol",
    "microsoft.aad.brokerplugin",
    "microsoft.bioenrollment",
    "microsoft.creddialoghost",
    "microsoft.windows.cloudexperiencehost",
    "microsoft.windows.contentdeliverymanager",
    "microsoft.windows.oobene",
    "microsoft.windows.apprep.chxapp",
    "microsoft.windows.assignedaccesslockapp",
    "microsoft.windows.capturepicker",
    "microsoft.windows.narratorquickstart",
    "microsoft.windows.parentalcontrols",
    "microsoft.windows.peopleexperiencehost",
    "microsoft.windows.pinningconfirmationdialog",
    "microsoft.windows.secureassessmentbrowser",
    "microsoft.windows.xgpuejectdialog",
    "microsoft.windows.printqueueactioncenter",
    "microsoft.win32webviewhost",
    "microsoft.microsoftedgewebview",
    "microsoft.microsoftedge.stable",
    "microsoft.ecapp",
    "microsoft.asynctextservice",
    "microsoft.vclibs",
    "microsoft.ui.xaml",
    "microsoft.net.native",
    "microsoft.windowsappruntime",
    "microsoft.services.store",
    "microsoft.directx",
    "microsoft.winget.source",
    "microsoftwindows.client.",
    "microsoftwindows.undockeddevkit",
    "windows.immersivecontrolpanel",
    "windows.printdialog",
    "windows.cbspreview",
    "c5e2524a-ea46-4f67-841f-6a9465d9d515", // File Explorer UWP
    "e2a4f912-2574-4a75-9bb0-0d023378592b", // App Resolver UX
    "f46d4000-fd22-4db4-ac8e-4e1ddde828fe", // Add Folders Dialog
    "1527c705-839a-4832-9118-54d4bd6a0c89", // File Picker
];

const UWP_CATALOG: &[UwpMeta] = &[
    // Safe to remove bloatware / optional consumer apps
    UwpMeta { prefix: "microsoft.copilot", display_name: "Microsoft Copilot", category: "AI / 推广", tier: "safe", desc: "微软内置 AI 侧边栏应用，国内网络通常无法直接使用，卸载不影响系统。", store_id: Some("9NHT9RB2F4HD") },
    UwpMeta { prefix: "microsoft.bingnews", display_name: "微软资讯 (News)", category: "资讯 / 推广", tier: "safe", desc: "预装新闻聚合应用，经常在后台推送与刷新，安全可删。", store_id: Some("9WZDNCRFHVFW") },
    UwpMeta { prefix: "microsoft.bingweather", display_name: "微软天气 (Weather)", category: "资讯 / 推广", tier: "safe", desc: "预装天气应用，平时不用可安全卸载（不影响网页查天气）。", store_id: Some("9WZDNCRFJ3Q2") },
    UwpMeta { prefix: "microsoft.bingfinance", display_name: "微软财经 (Money)", category: "资讯 / 推广", tier: "safe", desc: "预装股票财经应用，不用可安全卸载。", store_id: None },
    UwpMeta { prefix: "microsoft.bingsports", display_name: "微软体育 (Sports)", category: "资讯 / 推广", tier: "safe", desc: "预装体育新闻应用，不用可安全卸载。", store_id: None },
    UwpMeta { prefix: "microsoft.microsoftsolitairecollection", display_name: "微软纸牌合集", category: "娱乐 / 游戏", tier: "safe", desc: "预装休闲纸牌游戏（含广告内购），安全可删。", store_id: Some("9WZDNCRFHWD2") },
    UwpMeta { prefix: "clipchamp.clipchamp", display_name: "Clipchamp 视频剪辑", category: "影音 / 娱乐", tier: "safe", desc: "微软预装在线视频剪辑器，有剪映/PR 可放心卸载。", store_id: Some("9P1J8S7CCWWT") },
    UwpMeta { prefix: "microsoft.windows.devhome", display_name: "Dev Home (开发者主页)", category: "预装工具", tier: "safe", desc: "微软开发者仪表盘（已逐步停止维护），平时不用可安全卸载。", store_id: Some("9N8MHTPHNGZ8") },
    UwpMeta { prefix: "microsoft.microsoftofficehub", display_name: "Microsoft 365 (Office 中心)", category: "办公 / 推广", tier: "safe", desc: "引导订阅 Office 365 的启动壳，不影响本地已装的 Office/WPS。", store_id: Some("9WZDNCRD29V9") },
    UwpMeta { prefix: "microsoft.outlookforwindows", display_name: "新版 Outlook 邮件", category: "办公 / 推广", tier: "safe", desc: "网页封装版免费邮箱客户端（带广告），不用可安全卸载。", store_id: Some("9NRX63209R7B") },
    UwpMeta { prefix: "microsoft.windowscommunicationsapps", display_name: "邮件和日历", category: "办公 / 推广", tier: "safe", desc: "旧版系统内置邮件与日历，不用可安全卸载。", store_id: None },
    UwpMeta { prefix: "microsoftteams", display_name: "Microsoft Teams (个人版)", category: "社交 / 办公", tier: "safe", desc: "预装个人版聊天会议软件，日常不用可安全卸载。", store_id: Some("XP8BT8DW290MPQ") },
    UwpMeta { prefix: "microsoft.todos", display_name: "Microsoft To Do", category: "办公 / 推广", tier: "safe", desc: "微软待办清单应用，不用可安全卸载。", store_id: Some("9NBLGGH5R558") },
    UwpMeta { prefix: "microsoft.windowsfeedbackhub", display_name: "反馈中心 (Feedback Hub)", category: "系统附属", tier: "safe", desc: "向微软提交 Bug 反馈的工具，平时很少用到。", store_id: Some("9NBLGGH4R32N") },
    UwpMeta { prefix: "microsoft.gethelp", display_name: "获取帮助 (Get Help)", category: "系统附属", tier: "safe", desc: "微软在线客服与引导助手，安全可删。", store_id: Some("9PKDZBMV1H3T") },
    UwpMeta { prefix: "microsoft.getstarted", display_name: "入门提示 (Tips)", category: "资讯 / 推广", tier: "safe", desc: "Win11 新手引导与弹窗提示应用，安全可删。", store_id: Some("9WZDNCRDTBJJ") },
    UwpMeta { prefix: "microsoftcorporationii.quickassist", display_name: "快速助手 (Quick Assist)", category: "预装工具", tier: "safe", desc: "微软自带远程协助工具，已有向日葵/ToDesk/RDP 可卸载。", store_id: Some("9P7BP5VNWKX5") },
    UwpMeta { prefix: "microsoftcorporationii.microsoftfamily", display_name: "Microsoft 家庭安全", category: "系统附属", tier: "safe", desc: "家长控制与儿童账号管理工具，个人电脑可安全卸载。", store_id: Some("9PDJDJS743XF") },
    UwpMeta { prefix: "microsoft.powerautomatedesktop", display_name: "Power Automate Desktop", category: "办公 / 推广", tier: "safe", desc: "微软 RPA 自动化流程工具，占空间较大，不用可安全卸载。", store_id: Some("9NFTCH6J7FHV") },
    UwpMeta { prefix: "microsoft.people", display_name: "人脉 (People)", category: "社交 / 办公", tier: "safe", desc: "微软账号联系人管理，安全可删。", store_id: None },
    UwpMeta { prefix: "microsoft.windowsmaps", display_name: "Windows 地图", category: "资讯 / 推广", tier: "safe", desc: "内置离线地图（国内数据较旧），安全可删。", store_id: Some("9WZDNCRDTBVB") },
    UwpMeta { prefix: "microsoft.549981c3f5f10", display_name: "Cortana (小娜)", category: "AI / 推广", tier: "safe", desc: "已停服的旧版微软语音助手，推荐卸载。", store_id: None },
    UwpMeta { prefix: "microsoft.yourphone", display_name: "手机连接 (Phone Link)", category: "预装工具", tier: "safe", desc: "连接安卓/iPhone 同步短信与通知的后台应用，不用可删。", store_id: Some("9NMPJ99VJBWV") },
    UwpMeta { prefix: "microsoft.zunevideo", display_name: "电影和电视", category: "影音 / 娱乐", tier: "safe", desc: "旧版视频播放器，安全可删。", store_id: Some("9WZDNCRFJ3P2") },
    UwpMeta { prefix: "microsoft.mixedreality.portal", display_name: "混合现实门户", category: "娱乐 / 游戏", tier: "safe", desc: "VR 头显门户（已弃用），不用可安全卸载。", store_id: None },
    UwpMeta { prefix: "microsoft.microsoftjournal", display_name: "Microsoft Journal", category: "办公 / 推广", tier: "safe", desc: "手写笔笔记软件，台式机可安全卸载。", store_id: Some("9N318R854RHH") },
    UwpMeta { prefix: "microsoft.microsoft3dviewer", display_name: "3D 查看器", category: "预装工具", tier: "safe", desc: "旧版 3D 模型预览器，不用可卸载。", store_id: None },
    UwpMeta { prefix: "microsoft.skypeapp", display_name: "Skype", category: "社交 / 办公", tier: "safe", desc: "预装语音视频软件，安全可删。", store_id: None },
    UwpMeta { prefix: "spotifyab.spotifymusic", display_name: "Spotify 音乐", category: "影音 / 娱乐", tier: "safe", desc: "商店预装音乐客户端，不用可卸载。", store_id: Some("9NCBCSZSJRSB") },
    UwpMeta { prefix: "disney", display_name: "Disney+ 推广应用", category: "影音 / 娱乐", tier: "safe", desc: "预装流媒体快捷应用，安全可删。", store_id: None },
    UwpMeta { prefix: "bytedance", display_name: "TikTok / 字节预装应用", category: "资讯 / 推广", tier: "safe", desc: "预装推广应用，不用可卸载。", store_id: None },
    UwpMeta { prefix: "microsoft.xboxspeechtotextoverlay", display_name: "Xbox 语音转文字", category: "娱乐 / 游戏", tier: "safe", desc: "Xbox 辅助语音字幕组件，不用可删。", store_id: None },
    // Caution: useful built-in tools / user-data apps / work apps / codecs / OEM panels
    UwpMeta { prefix: "msteams", display_name: "Microsoft Teams (工作/学校版)", category: "社交 / 办公", tier: "caution", desc: "新版微软会议与工作协同客户端，确认工作/学校不使用后再卸载。", store_id: Some("XP8BT8DW290MPQ") },
    UwpMeta { prefix: "microsoft.microsoftstickynotes", display_name: "微软便笺 (Sticky Notes)", category: "常用工具", tier: "caution", desc: "桌面便利贴（可能存有本地未同步笔记），确认已备份或不用后再卸载。", store_id: Some("9NBLGGH4QGHW") },
    UwpMeta { prefix: "microsoft.zunemusic", display_name: "媒体播放器 (Media Player)", category: "影音 / 娱乐", tier: "caution", desc: "Win11 默认音视频播放器，常用 PotPlayer/VLC 且无需系统默认播放器时可卸载。", store_id: Some("9WZDNCRFJ3PT") },
    UwpMeta { prefix: "microsoft.windowsalarms", display_name: "时钟与闹钟", category: "常用工具", tier: "caution", desc: "内置专注时段、秒表、计时器与闹钟工具，确认不用后再卸载。", store_id: Some("9WZDNCRFJ3PR") },
    UwpMeta { prefix: "microsoft.windowssoundrecorder", display_name: "录音机", category: "常用工具", tier: "caution", desc: "系统自带麦克风录音工具，确认不用后再卸载。", store_id: Some("9WZDNCRFHWKN") },
    UwpMeta { prefix: "microsoft.xbox.tcui", display_name: "Xbox Live 界面组件", category: "娱乐 / 游戏", tier: "caution", desc: "若不玩 XGP/微软商店联机游戏（如地平线/Minecraft）可删；玩则建议保留。", store_id: None },
    UwpMeta { prefix: "microsoft.xboxgamingoverlay", display_name: "Xbox Game Bar (Win+G)", category: "娱乐 / 游戏", tier: "caution", desc: "游戏浮层与录屏工具；部分双 CCD/大小核调度或游戏录屏可能用到。", store_id: Some("9NZKPSTSNW4P") },
    UwpMeta { prefix: "microsoft.gamingapp", display_name: "Xbox 客户端", category: "娱乐 / 游戏", tier: "caution", desc: "XGP 与微软商店游戏启动器，不玩 XGP 可卸载。", store_id: Some("9MV0B5HZVK9Z") },
    UwpMeta { prefix: "microsoft.xboxidentityprovider", display_name: "Xbox 账号登录组件", category: "娱乐 / 游戏", tier: "caution", desc: "玩 Minecraft/XGP/微软商店游戏登录必需，玩游戏请保留。", store_id: Some("9WZDNCRD1HKW") },
    UwpMeta { prefix: "microsoft.windows.photos", display_name: "Windows 照片", category: "常用工具", tier: "caution", desc: "系统默认看图软件，除非已装 Honeyview/ImageGlass 等替代品否则建议保留。", store_id: Some("9WZDNCRFJBH4") },
    UwpMeta { prefix: "microsoft.windowscalculator", display_name: "Windows 计算器", category: "常用工具", tier: "caution", desc: "轻量高频自带计算器，建议保留。", store_id: Some("9WZDNCRFHVN5") },
    UwpMeta { prefix: "microsoft.windowscamera", display_name: "相机 (Camera)", category: "常用工具", tier: "caution", desc: "自带摄像头拍照录像工具，无摄像头可卸载。", store_id: Some("9WZDNCRFJBBG") },
    UwpMeta { prefix: "microsoft.windowsnotepad", display_name: "记事本 (Notepad)", category: "常用工具", tier: "caution", desc: "系统默认文本编辑器，强烈建议保留。", store_id: Some("9MSMLRH6LZF3") },
    UwpMeta { prefix: "microsoft.paint", display_name: "画图 (Paint)", category: "常用工具", tier: "caution", desc: "系统自带简易画图工具，建议保留。", store_id: Some("9PCFS5B6T72H") },
    UwpMeta { prefix: "microsoft.screensketch", display_name: "截图工具 (Win+Shift+S)", category: "常用工具", tier: "caution", desc: "Win11 默认截图与录屏工具，建议保留。", store_id: Some("9MZ95KL8MR0L") },
    UwpMeta { prefix: "microsoft.windowsterminal", display_name: "Windows 终端 (Terminal)", category: "常用工具", tier: "caution", desc: "现代命令行终端（PowerShell/CMD/WSL），强烈建议保留。", store_id: Some("9N0DX20HK701") },
    UwpMeta { prefix: "microsoft.heifimageextension", display_name: "HEIF 图像解码扩展", category: "媒体解码", tier: "caution", desc: "查看 iPhone HEIC 照片所需解码器，建议保留。", store_id: Some("9PMMSR1CGPWG") },
    UwpMeta { prefix: "microsoft.hevcvideoextension", display_name: "HEVC (H.265) 视频解码", category: "媒体解码", tier: "caution", desc: "硬解 H.265/4K 视频所需扩展，建议保留。", store_id: None },
    UwpMeta { prefix: "microsoft.vp9videoextensions", display_name: "VP9 视频解码扩展", category: "媒体解码", tier: "caution", desc: "网页与本地 VP9 视频硬解支持，建议保留。", store_id: Some("9N4D0MSMP0PT") },
    UwpMeta { prefix: "microsoft.av1videoextension", display_name: "AV1 视频解码扩展", category: "媒体解码", tier: "caution", desc: "新显卡 AV1 视频硬解支持，建议保留。", store_id: Some("9MVZQVXJBQ9V") },
    UwpMeta { prefix: "microsoft.webpimageextension", display_name: "WebP 图像解码扩展", category: "媒体解码", tier: "caution", desc: "资源管理器预览 WebP 图片所需，建议保留。", store_id: Some("9PG2DK419DRG") },
    UwpMeta { prefix: "microsoft.rawimageextension", display_name: "RAW 相机照片扩展", category: "媒体解码", tier: "caution", desc: "预览单反 RAW 原片缩略图。", store_id: Some("9NCTDW2W1BH8") },
    UwpMeta { prefix: "microsoft.webmediaextensions", display_name: "Web 媒体扩展 (OGG/Vorbis)", category: "媒体解码", tier: "caution", desc: "开源音视频格式系统解码器，建议保留。", store_id: Some("9N5TDP8VCMHS") },
    UwpMeta { prefix: "nvidiacorp.nvidiacontrolpanel", display_name: "NVIDIA 控制面板", category: "硬件控制", tier: "caution", desc: "N 卡驱动核心设置面板，强烈建议保留。", store_id: Some("9NF8H0H7WMLT") },
    UwpMeta { prefix: "realteksemiconductorcorp.realtekaudiocontrol", display_name: "Realtek 音频控制台", category: "硬件控制", tier: "caution", desc: "主板声卡控制台（前后插孔/均衡器），建议保留。", store_id: None },
    UwpMeta { prefix: "appup.intelgraphicsexperience", display_name: "Intel 显卡控制中心", category: "硬件控制", tier: "caution", desc: "核显控制面板，建议保留。", store_id: Some("9PLFNLNT3G5G") },
    UwpMeta { prefix: "appup.intelarcsoftware", display_name: "Intel Arc 控制中心", category: "硬件控制", tier: "caution", desc: "Intel 锐炫显卡控制面板，建议保留。", store_id: None },
    UwpMeta { prefix: "b9eced6f.armourycrate", display_name: "华硕 Armoury Crate (奥创)", category: "硬件控制", tier: "caution", desc: "华硕主板灯效/驱动套件，如不用建议改用官方卸载工具清理。", store_id: None },
];

pub fn is_locked_uwp_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    LOCKED_CORE_EXACT_OR_PREFIX
        .iter()
        .any(|p| lower == *p || lower.starts_with(p))
}

pub fn validate_package_full_name(raw: &str) -> AppResult<String> {
    let clean = raw.trim();
    if clean.is_empty()
        || clean.len() > 220
        || !clean
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '~' | '+'))
        || !clean.contains('_')
    {
        return Err(AppError::InvalidInput("非法的 UWP 包名 (PackageFullName)".into()));
    }
    let family_prefix = clean.split('_').next().unwrap_or(clean);
    if is_locked_uwp_name(family_prefix) {
        return Err(AppError::InvalidInput(format!(
            "安全保护：{family_prefix} 属于 Windows 核心系统组件，已锁定禁止卸载"
        )));
    }
    Ok(clean.to_string())
}

fn classify_uwp(
    name: &str,
    non_removable: bool,
    sig_kind: &str,
) -> (&'static str, &'static str, String, String, String, Option<String>) {
    let lower = name.to_ascii_lowercase();
    let is_core = non_removable
        || sig_kind.eq_ignore_ascii_case("System")
        || is_locked_uwp_name(&lower);
    if is_core {
        let friendly = if lower.contains("windowsstore") {
            (
                "Microsoft Store (微软商店)".into(),
                "安装和恢复系统内置应用的官方商店，已锁定保护。".into(),
            )
        } else if lower.contains("desktopappinstaller") || lower.starts_with("microsoft.winget.") {
            (
                "应用安装程序 (WinGet)".into(),
                "提供 WinGet 命令行与 .msix 安装支持，已锁定保护。".into(),
            )
        } else if lower.contains("sechealthui") {
            (
                "Windows 安全中心".into(),
                "系统防火墙与 Defender 界面，已锁定保护。".into(),
            )
        } else if lower.starts_with("microsoft.bingsearch") {
            (
                "Windows 搜索提供程序 (BingSearch)".into(),
                "Win11 24H2/26H2 任务栏 SearchHost 核心依赖包，卸载会导致搜索框异常，已锁定保护。".into(),
            )
        } else if lower.starts_with("microsoft.startexperiencesapp") {
            (
                "Windows 开始菜单体验组件".into(),
                "Win11 开始菜单核心体验组件，已锁定保护。".into(),
            )
        } else if lower.starts_with("microsoftcorporationii.winappruntime")
            || lower.starts_with("microsoft.winappruntime.ddlm")
        {
            (
                "Windows App Runtime (WinUI 3 运行时)".into(),
                "Win11 现代内置应用与系统组件共享的 WinUI 3 运行时，已锁定保护。".into(),
            )
        } else if lower.starts_with("microsoftcorporationii.windowssubsystemforlinux") {
            (
                "适用于 Linux 的 Windows 子系统 (WSL2)".into(),
                "微软商店版 WSL2 内核与发行版运行时，已锁定保护。".into(),
            )
        } else if lower.starts_with("microsoft.languageexperiencepack") {
            (
                "Windows 系统语言体验包".into(),
                "当前系统界面显示语言资源包，已锁定保护。".into(),
            )
        } else if lower.starts_with("microsoft.widgetsplatformruntime") {
            (
                "Windows 小组件平台运行时".into(),
                "系统小组件与桌面宿主运行时，已锁定保护。".into(),
            )
        } else {
            (
                name.rsplit('.').next().unwrap_or(name).to_string(),
                "Windows 系统关键运行组件，卸载会导致开始菜单、搜索、商店或桌面异常，已锁定保护。"
                    .into(),
            )
        };
        return (
            "locked",
            "核心锁定",
            friendly.0,
            "系统核心".into(),
            friendly.1,
            None,
        );
    }

    for m in UWP_CATALOG {
        if lower == m.prefix || lower.starts_with(&format!("{}.", m.prefix)) {
            let tier_label = match m.tier {
                "safe" => "安全可删",
                "caution" => "谨慎卸载",
                _ => "核心锁定",
            };
            return (
                m.tier,
                tier_label,
                m.display_name.into(),
                m.category.into(),
                m.desc.into(),
                m.store_id
                    .map(|id| format!("ms-windows-store://pdp/?productid={id}")),
            );
        }
    }

    let short = name.rsplit('.').next().unwrap_or(name).to_string();
    let (tier, tier_label, desc) = if lower.starts_with("microsoft.xbox") {
        (
            "caution",
            "谨慎卸载",
            "Xbox 游戏相关组件；不玩微软商店游戏可卸载。".into(),
        )
    } else if lower.starts_with("microsoft.")
        || lower.starts_with("microsoftcorporationii.")
        || lower.starts_with("microsoftwindows.")
    {
        (
            "caution",
            "谨慎卸载",
            "微软商店/系统附加应用，确认日常不用后再卸载。".into(),
        )
    } else {
        (
            "caution",
            "第三方商店应用",
            "通过 Microsoft Store 或厂商驱动安装的 UWP 应用。".into(),
        )
    };
    (tier, tier_label, short, "其他应用".into(), desc, None)
}

pub fn list_uwp_apps() -> AppResult<Vec<UwpAppItem>> {
    let ps = r#"
@(Get-AppxPackage -ErrorAction SilentlyContinue |
  Where-Object { -not $_.IsFramework -and -not $_.IsResourcePackage } |
  ForEach-Object {
    $pub = ([string]$_.Publisher)
    if ($pub -match 'CN=([^,]+)') { $pub = $Matches[1].Trim('"') }
    [pscustomobject]@{
      name = [string]$_.Name
      full = [string]$_.PackageFullName
      pub  = $pub
      ver  = [string]$_.Version
      nr   = [bool]$_.NonRemovable
      sig  = [string]$_.SignatureKind
    }
  }) | ConvertTo-Json -Compress -Depth 3
"#;
    let out = win_util::run_powershell_utf8(ps)?;
    let trimmed = out.stdout.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Ok(vec![]);
    }
    let val: Value = serde_json::from_str(trimmed)
        .map_err(|e| AppError::System(format!("解析 UWP 应用列表失败: {e}")))?;
    let arr = match val {
        Value::Array(a) => a,
        o @ Value::Object(_) => vec![o],
        _ => vec![],
    };

    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for r in arr {
        let name = r["name"].as_str().unwrap_or("").trim().to_string();
        let full = r["full"].as_str().unwrap_or("").trim().to_string();
        if name.is_empty() || full.is_empty() || !seen.insert(full.clone()) {
            continue;
        }
        let nr = r["nr"].as_bool().unwrap_or(false);
        let sig = r["sig"].as_str().unwrap_or("");
        let (tier, tier_label, display_name, category, desc, store_url) =
            classify_uwp(&name, nr, sig);
        let reinstall_hint = if store_url.is_some() {
            "卸载后随时可在 Microsoft Store 一键重新免费安装。".into()
        } else {
            format!(
                "PowerShell 尝试恢复（仅限未勾选 -AllUsers 时）：Get-AppxPackage -AllUsers *{name}* | ForEach {{ Add-AppxPackage -DisableDevelopmentMode -Register \"$($_.InstallLocation)\\AppXManifest.xml\" }}"
            )
        };
        items.push(UwpAppItem {
            name,
            package_full_name: full,
            display_name,
            publisher: r["pub"].as_str().unwrap_or("").to_string(),
            version: r["ver"].as_str().unwrap_or("").to_string(),
            friendly_desc: desc,
            tier: tier.into(),
            tier_label: tier_label.into(),
            category,
            non_removable: nr,
            is_system_core: tier == "locked",
            store_url,
            reinstall_hint,
        });
    }

    let tier_rank = |t: &str| match t {
        "safe" => 0,
        "caution" => 1,
        _ => 2,
    };
    items.sort_by(|a, b| {
        tier_rank(&a.tier)
            .cmp(&tier_rank(&b.tier))
            .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
    });
    Ok(items)
}

pub fn remove_uwp_direct(package_full_name: &str, all_users: bool) -> AppResult<Value> {
    let clean = validate_package_full_name(package_full_name)?;
    let pkg_expr = win_util::ps_utf8_expr(&clean);
    let locked_ps: Vec<String> = LOCKED_CORE_EXACT_OR_PREFIX
        .iter()
        .map(|p| format!("'{p}'"))
        .collect();
    let flag = if all_users { " -AllUsers" } else { "" };
    let ps = format!(
        r#"
$target = {pkg_expr}
$locked = @({locked_list})
$pkg = Get-AppxPackage{flag} | Where-Object {{ $_.PackageFullName -eq $target }} | Select-Object -First 1
if (-not $pkg) {{ throw "未找到该应用包（可能已卸载）" }}
if ($pkg.NonRemovable -or $pkg.IsFramework -or $pkg.IsResourcePackage -or [string]$pkg.SignatureKind -eq 'System') {{
  throw "安全拦截：该应用为系统不可移除或框架/资源核心组件"
}}
$pkgLower = ([string]$pkg.Name).Trim().ToLowerInvariant()
foreach ($p in $locked) {{
  if ($pkgLower -eq $p -or $pkgLower.StartsWith($p)) {{
    throw "安全拦截：$($pkg.Name) 属于 Windows 核心系统组件，已锁定禁止卸载"
  }}
}}
Remove-AppxPackage -Package $pkg.PackageFullName{flag} -ErrorAction Stop
[pscustomobject]@{{ ok=$true; removed=$pkg.PackageFullName; name=$pkg.Name }} | ConvertTo-Json -Compress
"#,
        locked_list = locked_ps.join(",")
    );
    let out = win_util::run_powershell_utf8(&ps)?;
    if out.code != 0 {
        let err = if !out.stderr.trim().is_empty() {
            out.stderr.trim()
        } else {
            out.stdout.trim()
        };
        return Err(AppError::System(format!("卸载预装应用失败：{err}")));
    }
    Ok(json!({ "removed": clean, "allUsers": all_users }))
}

pub struct UwpRemoveAction;

impl ActionHandler for UwpRemoveAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "software.uwp.remove".into(),
            module: "software".into(),
            title: "卸载 Windows 预装 UWP 应用".into(),
            description: "安全移除非核心 Microsoft Store / 预装 Appx 应用（硬锁系统核心组件）".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: false,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let full = validate_package_full_name(
            input["packageFullName"]
                .as_str()
                .ok_or_else(|| AppError::InvalidInput("缺少 packageFullName".into()))?,
        )?;
        let label = input["displayName"].as_str().unwrap_or(&full);
        let all_users = input["allUsers"].as_bool().unwrap_or(false);
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!(
                "卸载「{label}」{}",
                if all_users { "（所有用户）" } else { "（当前用户）" }
            ),
            requires_elevation: all_users,
            risk: if all_users {
                RiskLevel::High
            } else {
                RiskLevel::Elevated
            },
            before: json!({ "packageFullName": full, "allUsers": all_users }),
            after: json!({ "removed": true }),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let full = validate_package_full_name(
            input["packageFullName"]
                .as_str()
                .ok_or_else(|| AppError::InvalidInput("缺少 packageFullName".into()))?,
        )?;
        let label = input["displayName"].as_str().unwrap_or(&full);
        let all_users = input["allUsers"].as_bool().unwrap_or(false);
        let res = if all_users {
            ctx.elevated.execute(ElevatedCommand::UwpRemove {
                package_full_name: full.clone(),
                all_users: true,
            })?
        } else {
            remove_uwp_direct(&full, false)?
        };
        Ok((format!("已卸载预装应用「{label}」"), res, all_users))
    }
}

// ==================== One-Click DriverStore Export Backup ====================

fn normalize_lower_path_for_guard(p: &str) -> String {
    p.trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn check_not_protected_system_write_dir(canon_str: &str) -> AppResult<()> {
    let norm = normalize_lower_path_for_guard(canon_str);
    if norm.len() <= 2 && norm.ends_with(':') {
        return Err(AppError::InvalidInput(
            "请新建一个子文件夹存放备份（例如 D:\\DriversBackup），避免散落在磁盘根目录".into(),
        ));
    }

    let mut protected_prefixes: Vec<String> = vec![
        r"c:\windows".into(),
        r"c:\program files".into(),
        r"c:\program files (x86)".into(),
        r"c:\programdata".into(),
    ];
    for env_key in ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"] {
        if let Ok(v) = std::env::var(env_key) {
            let n = normalize_lower_path_for_guard(&v);
            if !n.is_empty() {
                protected_prefixes.push(n);
            }
        }
    }
    if protected_prefixes
        .iter()
        .any(|p| norm == *p || norm.starts_with(&format!(r"{p}\")))
    {
        return Err(AppError::InvalidInput(
            "安全保护：禁止将备份或导出文件写入 Windows 系统核心目录".into(),
        ));
    }

    let mut exact_forbidden: Vec<String> = vec![r"c:\users".into()];
    if let Ok(sys_drive) = std::env::var("SystemDrive") {
        let d = normalize_lower_path_for_guard(&sys_drive);
        if d.len() == 2 && d.ends_with(':') {
            exact_forbidden.push(format!(r"{d}\users"));
        }
    }
    if exact_forbidden.iter().any(|p| norm == *p) {
        return Err(AppError::InvalidInput(
            "安全保护：禁止将备份直接写入 Users 根目录".into(),
        ));
    }
    Ok(())
}

pub fn validate_export_dir(raw: &str) -> AppResult<String> {
    let clean = raw.trim().trim_matches('"').trim();
    if clean.is_empty() || clean.len() > 230 {
        return Err(AppError::InvalidInput("驱动备份目录路径不合法".into()));
    }
    let normalized = win_util::canonical_safe_path(clean, false)?;
    let norm_str = normalized.to_string_lossy().into_owned();
    check_not_protected_system_write_dir(&norm_str)?;

    // If the directory already exists, resolve any symlink/junction and re-verify!
    if normalized.exists() {
        if win_util::is_reparse_point_or_symlink(&normalized) {
            return Err(AppError::InvalidInput(
                "安全保护：拒绝将备份写入符号链接或目录联接点".into(),
            ));
        }
        let canon = win_util::canonical_safe_path(&norm_str, true)?;
        let canon_str = canon.to_string_lossy().into_owned();
        check_not_protected_system_write_dir(&canon_str)?;
        return Ok(canon_str);
    }

    Ok(norm_str)
}

pub fn export_drivers_direct(dest_dir: &str) -> AppResult<Value> {
    let clean = validate_export_dir(dest_dir)?;
    let path = PathBuf::from(&clean);
    std::fs::create_dir_all(&path)
        .map_err(|e| AppError::System(format!("无法创建备份目录 {clean}: {e}")))?;

    // Re-verify resolved canonical path after creation (blocks TOCTOU / pre-existing junctions).
    if win_util::is_reparse_point_or_symlink(&path) {
        return Err(AppError::InvalidInput(
            "安全保护：拒绝将驱动备份写入符号链接或目录联接点".into(),
        ));
    }
    let canon = win_util::canonical_safe_path(&clean, true)?;
    let canon_str = canon.to_string_lossy().into_owned();
    check_not_protected_system_write_dir(&canon_str)?;

    let pre_existing: HashSet<String> = std::fs::read_dir(&canon)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().is_dir())
                .map(|e| e.file_name().to_string_lossy().to_ascii_lowercase())
                .collect()
        })
        .unwrap_or_default();

    let out = win_util::run_hidden_oem("pnputil.exe", &["/export-driver", "*", &canon_str])?;
    if out.code != 0 && out.code != 259 {
        return Err(AppError::System(format!(
            "导出驱动失败（返回码 {}）：{} {}",
            out.code,
            out.stdout.trim(),
            out.stderr.trim()
        )));
    }

    let mut total_folders = 0usize;
    let mut newly_exported = 0usize;
    if let Ok(rd) = std::fs::read_dir(&canon) {
        for ent in rd.flatten() {
            if ent.path().is_dir() {
                total_folders += 1;
                let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
                if !pre_existing.contains(&name) {
                    newly_exported += 1;
                }
            }
        }
    }
    let (total_bytes, file_count) = win_util::dir_size_limited(&canon, 5, 100_000);
    Ok(json!({
        "destDir": canon_str,
        "driverFolders": total_folders,
        "newlyExportedFolders": newly_exported,
        "fileCount": file_count,
        "totalBytes": total_bytes,
        "exitCode": out.code,
    }))
}

pub struct DriverExportAction;

impl ActionHandler for DriverExportAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "software.driver.export".into(),
            module: "software".into(),
            title: "一键备份全部第三方驱动".into(),
            description:
                "通过 pnputil /export-driver 导出本机已安装的第三方硬件驱动包，方便重装系统恢复"
                    .into(),
            risk: RiskLevel::Safe,
            requires_elevation: true,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let dest = validate_export_dir(
            input["destDir"]
                .as_str()
                .ok_or_else(|| AppError::InvalidInput("请选择备份目标文件夹".into()))?,
        )?;
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("将本机全部第三方驱动备份导出到 {dest}"),
            requires_elevation: true,
            risk: RiskLevel::Safe,
            before: json!({ "destDir": dest }),
            after: json!({ "exported": true }),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let dest = validate_export_dir(
            input["destDir"]
                .as_str()
                .ok_or_else(|| AppError::InvalidInput("请选择备份目标文件夹".into()))?,
        )?;
        let res = ctx.elevated.execute(ElevatedCommand::DriverStoreExport {
            dest_dir: dest.clone(),
        })?;
        let folders = res["driverFolders"].as_u64().unwrap_or(0);
        let mb = res["totalBytes"].as_u64().unwrap_or(0) as f64 / (1024.0 * 1024.0);
        Ok((
            format!("已备份 {folders} 个驱动包（共 {mb:.1} MB）至 {dest}"),
            res,
            true,
        ))
    }
}

// ==================== WinGet Software List Export / Migration Preview ====================

pub fn validate_json_export_path(raw: &str) -> AppResult<String> {
    let clean = raw.trim().trim_matches('"').trim();
    if clean.is_empty() || clean.len() > 240 {
        return Err(AppError::InvalidInput("文件路径不合法".into()));
    }
    let normalized = win_util::canonical_safe_path(clean, false)?;
    let norm_str = normalized.to_string_lossy().into_owned();
    if !norm_str.to_ascii_lowercase().ends_with(".json") {
        return Err(AppError::InvalidInput(
            "WinGet 清单文件必须为 .json 格式".into(),
        ));
    }
    check_not_protected_system_write_dir(&norm_str)?;
    Ok(norm_str)
}

pub fn parse_winget_export_json(
    raw_json: &str,
    file_path: &str,
    installed_ids: &HashSet<String>,
) -> AppResult<WingetExportPreview> {
    let v: Value = serde_json::from_str(raw_json)
        .map_err(|e| AppError::InvalidInput(format!("JSON 格式无效: {e}")))?;
    let exported_at = v["CreationDate"].as_str().map(str::to_string);
    let sources = v["Sources"]
        .as_array()
        .ok_or_else(|| AppError::InvalidInput("不是有效的 WinGet export 清单（缺少 Sources 字段）".into()))?;

    let mut seen = HashSet::new();
    let mut packages = Vec::new();
    for src in sources {
        let src_name = src["SourceDetails"]["Name"]
            .as_str()
            .unwrap_or("winget")
            .to_string();
        if let Some(arr) = src["Packages"].as_array() {
            for pkg in arr {
                let Some(id) = pkg["PackageIdentifier"].as_str().map(str::trim) else {
                    continue;
                };
                if id.is_empty() || !seen.insert(id.to_ascii_lowercase()) {
                    continue;
                }
                let version = pkg["Version"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let already = installed_ids.contains(&id.to_ascii_lowercase());
                packages.push(WingetExportPreviewItem {
                    package_id: id.to_string(),
                    version,
                    source: src_name.clone(),
                    already_installed: already,
                });
            }
        }
    }
    packages.sort_by(|a, b| {
        a.already_installed
            .cmp(&b.already_installed)
            .then_with(|| a.package_id.to_lowercase().cmp(&b.package_id.to_lowercase()))
    });
    let total_count = packages.len();
    let missing_count = packages.iter().filter(|p| !p.already_installed).count();
    Ok(WingetExportPreview {
        file_path: file_path.into(),
        exported_at,
        packages,
        total_count,
        missing_count,
    })
}

fn current_winget_installed_ids() -> HashSet<String> {
    let mut set = HashSet::new();
    if let Ok(out) = win_util::run_hidden_utf8(
        "winget.exe",
        &[
            "list",
            "--source",
            "winget",
            "--accept-source-agreements",
            "--disable-interactivity",
        ],
    ) {
        for line in out.stdout.lines() {
            for tok in line.split_whitespace() {
                if tok.contains('.')
                    && tok.len() >= 4
                    && tok.len() <= 100
                    && tok
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
                {
                    set.insert(tok.to_ascii_lowercase());
                }
            }
        }
    }
    set
}

pub fn inspect_winget_export_file(path: &str) -> AppResult<WingetExportPreview> {
    let clean = validate_json_export_path(path)?;
    let meta = std::fs::metadata(&clean)
        .map_err(|e| AppError::NotFound(format!("无法读取清单文件: {e}")))?;
    if meta.len() > 5 * 1024 * 1024 {
        return Err(AppError::InvalidInput("清单文件超过 5 MB 上限".into()));
    }
    let raw = std::fs::read_to_string(&clean)
        .map_err(|e| AppError::System(format!("读取清单文件失败: {e}")))?;
    let trimmed = raw.trim_start_matches('\u{feff}');
    let installed = current_winget_installed_ids();
    parse_winget_export_json(trimmed, &clean, &installed)
}

pub struct WingetExportAction;

impl ActionHandler for WingetExportAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "software.winget.export".into(),
            module: "software".into(),
            title: "导出已装软件装机清单 (WinGet)".into(),
            description:
                "通过 winget export 生成 JSON 软件清单，重装系统后可一键批量勾选装回".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let dir = validate_export_dir(
            input["destDir"]
                .as_str()
                .ok_or_else(|| AppError::InvalidInput("请选择保存文件夹".into()))?,
        )?;
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("导出本机 WinGet 软件清单至目录 {dir}"),
            requires_elevation: false,
            risk: RiskLevel::Safe,
            before: json!({}),
            after: json!({ "destDir": dir }),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let dir = validate_export_dir(
            input["destDir"]
                .as_str()
                .ok_or_else(|| AppError::InvalidInput("请选择保存文件夹".into()))?,
        )?;
        let dir_path = PathBuf::from(&dir);
        std::fs::create_dir_all(&dir_path)
            .map_err(|e| AppError::System(format!("无法创建目录: {e}")))?;
        let fname = format!(
            "winget-apps-{}.json",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        );
        let out_file = dir_path.join(fname);
        let out_str = out_file.to_string_lossy().into_owned();
        let out = win_util::run_hidden_utf8(
            "winget.exe",
            &[
                "export",
                "-o",
                &out_str,
                "--source",
                "winget",
                "--accept-source-agreements",
                "--disable-interactivity",
            ],
        )?;
        if out.code != 0 || !out_file.exists() {
            return Err(AppError::System(format!(
                "WinGet 导出失败（返回码 {}）：{} {}",
                out.code,
                out.stdout.trim(),
                out.stderr.trim()
            )));
        }
        let raw = std::fs::read_to_string(&out_file).unwrap_or_default();
        let count = parse_winget_export_json(
            raw.trim_start_matches('\u{feff}'),
            &out_str,
            &HashSet::new(),
        )
        .map(|p| p.total_count)
        .unwrap_or(0);
        Ok((
            format!("已导出 {count} 款软件清单至 {out_str}"),
            json!({ "filePath": out_str, "packageCount": count }),
            false,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uwp_validator_blocks_core_win11_26h2_packages_and_injection() {
        for locked_pkg in [
            "Microsoft.WindowsStore_22401.1401.0.0_x64__8wekyb3d8bbwe",
            "Microsoft.DesktopAppInstaller_1.24.0_x64__8wekyb3d8bbwe",
            "Microsoft.BingSearch_1.1.25.0_x64__8wekyb3d8bbwe",
            "Microsoft.StartExperiencesApp_1.2504.0.0_x64__8wekyb3d8bbwe",
            "Microsoft.WidgetsPlatformRuntime_1.6.1.0_x64__8wekyb3d8bbwe",
            "MicrosoftCorporationII.WinAppRuntime.Main.1.5_5001.178.1908.0_x64__8wekyb3d8bbwe",
            "MicrosoftCorporationII.WinAppRuntime.Singleton_5001.178.1908.0_x64__8wekyb3d8bbwe",
            "Microsoft.WinAppRuntime.DDLM.5001.178.1908-x6_5001.178.1908.0_x64__8wekyb3d8bbwe",
            "Microsoft.LanguageExperiencePackzh-CN_26100.1.1.0_neutral__8wekyb3d8bbwe",
            "Microsoft.Ink.Handwriting.zh-CN.1.0_0.1.0.0_x64__8wekyb3d8bbwe",
            "Microsoft.ApplicationCompatibilityEnhancements_1.24.0.0_x64__8wekyb3d8bbwe",
            "MicrosoftWindows.CrossDevice_1.2501.0.0_x64__cw5n1h2txyewy",
            "MicrosoftCorporationII.WindowsSubsystemForLinux_2.4.11.0_x64__8wekyb3d8bbwe",
            "Microsoft.XboxGameCallableUI_1000.26100.1.0_neutral_neutral_cw5n1h2txyewy",
            "Microsoft.GamingServices_25.95.0.0_x64__8wekyb3d8bbwe",
            "Microsoft.Winget.Client_1.9.0.0_x64__8wekyb3d8bbwe",
            "Microsoft.MicrosoftEdgeDevToolsClient_1000.26100.1.0_neutral_neutral_8wekyb3d8bbwe",
        ] {
            assert!(
                validate_package_full_name(locked_pkg).is_err(),
                "expected {locked_pkg} to be locked"
            );
        }
        assert!(validate_package_full_name("foo; calc.exe").is_err());
        assert!(
            validate_package_full_name("Microsoft.BingNews_4.55.62231.0_x64__8wekyb3d8bbwe")
                .is_ok()
        );
    }

    #[test]
    fn uwp_catalog_boundary_tiers_and_microsoft_prefixes() {
        // BingSearch must be locked, never in safe catalog.
        let (tier, _, _, _, _, _) = classify_uwp("Microsoft.BingSearch", false, "Store");
        assert_eq!(tier, "locked");

        // Dot-boundary prevents unrelated user apps starting with "bytedance" or "disney" from being marked safe.
        let (tier_bd_other, _, _, _, _, _) =
            classify_uwp("ByteDancePte.CapCutDesktop", false, "Store");
        assert_eq!(tier_bd_other, "caution");
        let (tier_bd_exact, _, _, _, _, _) = classify_uwp("ByteDance.TikTok", false, "Store");
        assert_eq!(tier_bd_exact, "safe");
        let (tier_dis_other, _, _, _, _, _) = classify_uwp("DisneyPlusCustomApp", false, "Store");
        assert_eq!(tier_dis_other, "caution");

        // Moved from safe -> caution
        for pkg in [
            "MSTeams",
            "Microsoft.MicrosoftStickyNotes",
            "Microsoft.ZuneMusic",
            "Microsoft.WindowsAlarms",
            "Microsoft.WindowsSoundRecorder",
        ] {
            let (t, _, _, _, _, _) = classify_uwp(pkg, false, "Store");
            assert_eq!(t, "caution", "expected {pkg} to be caution");
        }

        // Fixed Armoury Crate typo
        let (t_ac, _, name_ac, _, _, _) = classify_uwp("B9ECED6F.ArmouryCrate", false, "Store");
        assert_eq!(t_ac, "caution");
        assert!(name_ac.contains("Armoury Crate"));

        // MicrosoftCorporationII.* and MicrosoftWindows.* are not labeled as 第三方商店应用
        let (_, lbl_corp, _, _, _, _) =
            classify_uwp("MicrosoftCorporationII.SomeHelper", false, "Store");
        assert_eq!(lbl_corp, "谨慎卸载");
        let (_, lbl_mw, _, _, _, _) =
            classify_uwp("MicrosoftWindows.SomeUtility", false, "Store");
        assert_eq!(lbl_mw, "谨慎卸载");
    }

    #[test]
    fn winget_export_parser_marks_installed_and_missing() {
        let sample = r#"{
          "CreationDate": "2026-12-07T16:00:00Z",
          "Sources": [{
            "SourceDetails": { "Name": "winget" },
            "Packages": [
              { "PackageIdentifier": "Microsoft.VisualStudioCode" },
              { "PackageIdentifier": "7zip.7zip", "Version": "24.09" }
            ]
          }]
        }"#;
        let mut installed = HashSet::new();
        installed.insert("7zip.7zip".into());
        let parsed = parse_winget_export_json(sample, "C:\\apps.json", &installed).unwrap();
        assert_eq!(parsed.total_count, 2);
        assert_eq!(parsed.missing_count, 1);
        assert_eq!(parsed.packages[0].package_id, "Microsoft.VisualStudioCode");
        assert!(!parsed.packages[0].already_installed);
    }

    #[test]
    fn export_dir_rejects_drive_root_windows_and_bypasses() {
        assert!(validate_export_dir("C:\\").is_err());
        assert!(validate_export_dir("D:/").is_err());
        assert!(validate_export_dir("C:\\Windows\\System32").is_err());
        assert!(validate_export_dir("C:/Windows").is_err());
        assert!(validate_export_dir("C:\\Users\\..\\Windows\\Temp").is_err());
        assert!(validate_export_dir(r"\\?\C:\Windows").is_err());
        assert!(validate_export_dir("C:\\ProgramData\\Test").is_err());
        assert_eq!(
            validate_export_dir("d:/Backups/Drivers/").unwrap(),
            r"D:\Backups\Drivers"
        );
    }
}
