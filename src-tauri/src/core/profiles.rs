use serde_json::{json, Value};

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::display;
use crate::core::error::{AppError, AppResult};
use crate::core::power;
use crate::core::store::Store;
use crate::core::system_info;
use crate::core::tweaks;
use crate::core::types::{
    ActionPreview, ActionSpec, DashboardExtra, DiskUsageInfo, ElevatedCommand, KeepAwakeMode,
    LiveTelemetry, RiskLevel, SceneProfile,
};
use crate::core::win_util::active_network_summary_native;

const LAST_PROFILE_KV: &str = "last_applied_scene_profile";

const GUID_BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
const GUID_HIGH: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
const GUID_SAVER: &str = "a1841308-3541-4fab-bc81-f71556f20b4a";
const SUB_VIDEO: &str = "7516b95f-f776-4464-8c53-06167f40cc99";
const SET_VIDEOIDLE: &str = "3c0bc021-c8a8-4e07-a973-6b14cbcb2b7e";
const SUB_SLEEP: &str = "238c9fa8-0aad-41ed-83f4-97be242c8f20";
const SET_STANDBYIDLE: &str = "29f6c1db-86da-48c5-9fdb-f2b67b1f44da";

pub fn builtin_profiles() -> Vec<SceneProfile> {
    vec![
        SceneProfile {
            id: "builtin_daily".into(),
            name: "日常办公".into(),
            description: "平衡性能与静音，10 分钟自动息屏、30 分钟自动睡眠，关闭临时防休眠。".into(),
            badge: "最推荐".into(),
            icon: "briefcase".into(),
            builtin: true,
            power_plan: Some("balanced".into()),
            keep_awake: Some(KeepAwakeMode::Off),
            video_idle_secs: Some(600),
            standby_idle_secs: Some(1800),
            windows_theme: None,
            ecoqos_auto: Some(false),
            updated_at: None,
        },
        SceneProfile {
            id: "builtin_gaming".into(),
            name: "游戏全力".into(),
            description: "切换高性能模式并保持屏幕与系统常亮，玩游戏或剪辑时不卡顿、不黑屏。".into(),
            badge: "高性能".into(),
            icon: "gamepad".into(),
            builtin: true,
            power_plan: Some("high".into()),
            keep_awake: Some(KeepAwakeMode::SystemAndDisplay),
            video_idle_secs: None,
            standby_idle_secs: None,
            windows_theme: None,
            ecoqos_auto: Some(false),
            updated_at: None,
        },
        SceneProfile {
            id: "builtin_remote".into(),
            name: "远程无人值守".into(),
            description: "保持系统唤醒不掉线（允许自动关屏省电），方便随时用手机或外地电脑远程连入。".into(),
            badge: "远程用".into(),
            icon: "monitor".into(),
            builtin: true,
            power_plan: Some("balanced".into()),
            keep_awake: Some(KeepAwakeMode::SystemOnly),
            video_idle_secs: Some(300),
            standby_idle_secs: None,
            windows_theme: None,
            ecoqos_auto: None,
            updated_at: None,
        },
        SceneProfile {
            id: "builtin_download".into(),
            name: "夜间挂机下载".into(),
            description: "切换节能静音模式 + 后台自动节流，屏幕照常关闭但电脑不睡眠，挂机更省电。".into(),
            badge: "静音挂机".into(),
            icon: "moon".into(),
            builtin: true,
            power_plan: Some("saver".into()),
            keep_awake: Some(KeepAwakeMode::SystemOnly),
            video_idle_secs: Some(180),
            standby_idle_secs: None,
            windows_theme: None,
            ecoqos_auto: Some(true),
            updated_at: None,
        },
        SceneProfile {
            id: "builtin_eco".into(),
            name: "极简省电".into(),
            description: "节能模式 + 后台效率节流 + 5 分钟息屏 + 15 分钟自动睡眠，安静低功耗。".into(),
            badge: "省电".into(),
            icon: "leaf".into(),
            builtin: true,
            power_plan: Some("saver".into()),
            keep_awake: Some(KeepAwakeMode::Off),
            video_idle_secs: Some(300),
            standby_idle_secs: Some(900),
            windows_theme: None,
            ecoqos_auto: Some(true),
            updated_at: None,
        },
    ]
}

pub fn list_all_profiles(store: &Store) -> Vec<SceneProfile> {
    let mut list = builtin_profiles();
    if let Ok(custom) = store.list_custom_profiles() {
        list.extend(custom);
    }
    list
}

fn sample_cpu_usage_and_cores() -> (u32, u32) {
    #[cfg(windows)]
    {
        use parking_lot::Mutex;
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
        use windows::Win32::System::Threading::GetSystemTimes;

        static PREV_TICKS: Mutex<Option<(u64, u64, u64)>> = Mutex::new(None);
        let ft_u64 = |ft: FILETIME| ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);

        let mut si = SYSTEM_INFO::default();
        unsafe { GetSystemInfo(&mut si) };
        let cores = si.dwNumberOfProcessors.max(1);

        let (mut i_now, mut k_now, mut u_now) =
            (FILETIME::default(), FILETIME::default(), FILETIME::default());
        if unsafe { GetSystemTimes(Some(&mut i_now), Some(&mut k_now), Some(&mut u_now)) }.is_err()
        {
            return (0, cores);
        }
        let now_tuple = (ft_u64(i_now), ft_u64(k_now), ft_u64(u_now));

        let prev = {
            let mut guard = PREV_TICKS.lock();
            let old = *guard;
            *guard = Some(now_tuple);
            old
        };

        let (p, c) = if let Some(old) = prev {
            let total_delta = now_tuple
                .1
                .saturating_sub(old.1)
                .saturating_add(now_tuple.2.saturating_sub(old.2));
            if total_delta > 0 {
                (old, now_tuple)
            } else {
                std::thread::sleep(std::time::Duration::from_millis(50));
                let (mut i2, mut k2, mut u2) =
                    (FILETIME::default(), FILETIME::default(), FILETIME::default());
                if unsafe { GetSystemTimes(Some(&mut i2), Some(&mut k2), Some(&mut u2)) }.is_err() {
                    return (0, cores);
                }
                let next_tuple = (ft_u64(i2), ft_u64(k2), ft_u64(u2));
                *PREV_TICKS.lock() = Some(next_tuple);
                (now_tuple, next_tuple)
            }
        } else {
            // Very first call only: brief 50 ms baseline sample (run concurrently with other dashboard reads).
            std::thread::sleep(std::time::Duration::from_millis(50));
            let (mut i2, mut k2, mut u2) =
                (FILETIME::default(), FILETIME::default(), FILETIME::default());
            if unsafe { GetSystemTimes(Some(&mut i2), Some(&mut k2), Some(&mut u2)) }.is_err() {
                return (0, cores);
            }
            let next_tuple = (ft_u64(i2), ft_u64(k2), ft_u64(u2));
            *PREV_TICKS.lock() = Some(next_tuple);
            (now_tuple, next_tuple)
        };

        let idle = c.0.saturating_sub(p.0);
        let kernel = c.1.saturating_sub(p.1);
        let user = c.2.saturating_sub(p.2);
        let total = kernel.saturating_add(user);
        let pct = if total == 0 {
            0
        } else {
            (((total.saturating_sub(idle)) as f64 / total as f64) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u32
        };
        (pct, cores)
    }
    #[cfg(not(windows))]
    {
        (0, 1)
    }
}

pub(crate) fn list_fixed_disks() -> Vec<DiskUsageInfo> {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{
            GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW,
        };
        use crate::core::win_util::to_wide;

        const DRIVE_FIXED: u32 = 3;
        let mut buf = vec![0u16; 256];
        let len = unsafe { GetLogicalDriveStringsW(Some(&mut buf)) } as usize;
        if len == 0 || len > buf.len() {
            return vec![];
        }
        let mut out = Vec::new();
        for slice in buf[..len].split(|&c| c == 0) {
            if slice.is_empty() {
                continue;
            }
            let drive = String::from_utf16_lossy(slice);
            let w = to_wide(&drive);
            if unsafe { GetDriveTypeW(PCWSTR(w.as_ptr())) } != DRIVE_FIXED {
                continue;
            }
            let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
            if unsafe {
                GetDiskFreeSpaceExW(
                    PCWSTR(w.as_ptr()),
                    Some(&mut avail),
                    Some(&mut total),
                    Some(&mut free),
                )
            }
            .is_ok()
                && total > 0
            {
                let used = total.saturating_sub(free);
                let pct = ((used as f64 / total as f64) * 100.0).round().clamp(0.0, 100.0) as u32;
                out.push(DiskUsageInfo {
                    drive: drive.trim_end_matches('\\').to_string(),
                    total_bytes: total,
                    free_bytes: free,
                    used_bytes: used,
                    used_percent: pct,
                });
            }
        }
        out
    }
    #[cfg(not(windows))]
    {
        vec![]
    }
}

fn active_network_summary() -> (String, String, String) {
    active_network_summary_native()
        .unwrap_or_else(|| ("未检测到活跃网络".into(), String::new(), "—".into()))
}

pub fn get_dashboard_extra(store: &Store, keep_awake: KeepAwakeMode) -> AppResult<DashboardExtra> {
    let _ = keep_awake;
    let ((cpu_pct, cores), (mem_total, mem_used, mem_load), disks, gpu_names, (net_name, net_speed, net_ip), active_plan) =
        std::thread::scope(|s| {
            let h_cpu = s.spawn(sample_cpu_usage_and_cores);
            let mem = system_info::memory_info();
            let disks = list_fixed_disks();
            let gpus = display::list_gpu_names();
            let net = active_network_summary();
            let plan = power::get_active_plan_name();
            (
                h_cpu.join().unwrap_or((0, 1)),
                mem,
                disks,
                gpus,
                net,
                plan,
            )
        });
    let last_id = store
        .get_kv(LAST_PROFILE_KV)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<String>(&s).ok());

    Ok(DashboardExtra {
        telemetry: LiveTelemetry {
            cpu_usage_percent: cpu_pct,
            logical_cores: cores,
            memory_total_bytes: mem_total,
            memory_used_bytes: mem_used,
            memory_load_percent: mem_load,
            disks,
            gpu_names,
            active_net_label: net_name,
            active_net_speed: net_speed,
            active_net_ipv4: net_ip,
            active_power_plan: active_plan,
        },
        profiles: list_all_profiles(store),
        last_applied_profile_id: last_id,
        favorites: crate::core::toolbox::list_favorites(store),
        recent: crate::core::toolbox::list_history(store),
        external_tools: crate::core::toolbox::list_external_tools(store),
        ecoqos_active: crate::core::ecoqos::is_auto_enabled(),
    })
}

fn resolve_plan_guid(hint: &str) -> String {
    match hint.trim().to_lowercase().as_str() {
        "balanced" => GUID_BALANCED.into(),
        "high" => GUID_HIGH.into(),
        "saver" => GUID_SAVER.into(),
        other => other.to_string(),
    }
}

fn set_ac_value_maybe_elevated(
    ctx: &ExecutionContext<'_>,
    scheme_guid: &str,
    sub: &str,
    setting: &str,
    val: u32,
) -> AppResult<bool> {
    match power::write_ac_setting_direct(scheme_guid, sub, setting, val) {
        Ok(()) => Ok(false),
        Err(AppError::ElevationRequired(_)) => {
            ctx.elevated.execute(ElevatedCommand::SetPowerAcValue {
                scheme_guid: scheme_guid.to_string(),
                subgroup_guid: sub.to_string(),
                setting_guid: setting.to_string(),
                value: val,
            })?;
            Ok(true)
        }
        Err(e) => Err(e),
    }
}

// ==================== Action Handlers ====================

pub struct ProfileApplyAction;
impl ActionHandler for ProfileApplyAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "profile.apply".into(),
            module: "profiles".into(),
            title: "一键切换场景方案".into(),
            description: "联动切换电源模式、临时防休眠、息屏/睡眠超时与系统主题（支持一键回滚）".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        let cur_awake = *ctx.keep_awake.read();
        let cur_ac = power::read_current_ac_settings().ok();
        let plan_name = power::get_active_plan_name();
        let app_tw = tweaks::read_appearance_tweaks();
        let last_id = ctx
            .store
            .get_kv(LAST_PROFILE_KV)
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str::<String>(&s).ok());
        Ok(json!({
            "planGuid": cur_ac.as_ref().map(|(g, _)| g.clone()),
            "planName": plan_name,
            "videoIdleSecs": cur_ac.as_ref().map(|(_, ac)| ac.video_idle_secs),
            "standbyIdleSecs": cur_ac.as_ref().map(|(_, ac)| ac.standby_idle_secs),
            "keepAwake": cur_awake.as_str(),
            "appLightTheme": app_tw.app_light_theme,
            "systemLightTheme": app_tw.system_light_theme,
            "ecoqosAuto": crate::core::ecoqos::is_auto_enabled(),
            "lastProfileId": last_id,
        }))
    }
    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let id = input["id"]
            .as_str()
            .ok_or_else(|| AppError::InvalidInput("缺少场景 id".into()))?;
        let profile = list_all_profiles(ctx.store)
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| AppError::NotFound(format!("未找到场景方案: {id}")))?;
        let mut before = self.read_state(ctx)?;
        if let Some(ref hint) = profile.power_plan {
            let target_guid = resolve_plan_guid(hint);
            if power::scheme_exists(&target_guid) {
                if let Some(obj) = before.as_object_mut() {
                    obj.insert("targetPlanGuid".into(), json!(target_guid));
                    if let Some((tvs, tss)) = power::read_ac_timeouts_for_scheme(&target_guid) {
                        obj.insert("targetVideoIdleSecs".into(), json!(tvs));
                        obj.insert("targetStandbyIdleSecs".into(), json!(tss));
                    }
                }
            } else if let Some(obj) = before.as_object_mut() {
                obj.insert("targetPlanGuid".into(), Value::Null);
                obj.insert("targetPlanMissing".into(), json!(target_guid));
            }
        }
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("切换场景方案为「{}」", profile.name),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed: true,
            before,
            after: serde_json::to_value(&profile)?,
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let id = input["id"].as_str().unwrap_or("");
        let profile = list_all_profiles(ctx.store)
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| AppError::NotFound(format!("未找到场景方案: {id}")))?;
        let mut used_elev = false;
        let mut steps = Vec::new();

        // 1. Switch power scheme if requested. Never silently overwrite Balanced timeouts
        //    when the requested scheme does not exist on this PC (e.g. Modern Standby S0).
        let (mut active_guid, _) = power::read_current_ac_settings()?;
        let mut allow_timeout_write = true;
        if let Some(ref hint) = profile.power_plan {
            let target_guid = resolve_plan_guid(hint);
            if power::scheme_exists(&target_guid) {
                power::set_active_scheme_direct(&target_guid)?;
                active_guid = target_guid;
                let lbl = match hint.as_str() {
                    "balanced" => "平衡",
                    "high" => "高性能",
                    "saver" => "节能",
                    _ => "自定义电源",
                };
                steps.push(format!("电源={lbl}"));
            } else {
                allow_timeout_write = false;
                steps.push(format!("本机未安装目标电源方案({hint})，已跳过方案切换与超时覆写"));
            }
        }

        // 2. Keep-awake mode.
        if let Some(mode) = profile.keep_awake {
            system_info::apply_keep_awake(mode)?;
            *ctx.keep_awake.write() = mode;
            steps.push(format!("防休眠={}", mode.label()));
        }

        // 3. Optional AC video / standby timeouts (only applied to the targeted scheme).
        if allow_timeout_write {
            if let Some(vs) = profile.video_idle_secs {
                let e = set_ac_value_maybe_elevated(ctx, &active_guid, SUB_VIDEO, SET_VIDEOIDLE, vs)?;
                used_elev |= e;
                steps.push(if vs == 0 {
                    "从不息屏".into()
                } else {
                    format!("{}分息屏", vs / 60)
                });
            }
            if let Some(ss) = profile.standby_idle_secs {
                let e = set_ac_value_maybe_elevated(ctx, &active_guid, SUB_SLEEP, SET_STANDBYIDLE, ss)?;
                used_elev |= e;
                steps.push(if ss == 0 {
                    "从不睡眠".into()
                } else {
                    format!("{}分睡眠", ss / 60)
                });
            }
        }

        // 4. Optional Windows light/dark theme.
        if let Some(ref th) = profile.windows_theme {
            if th == "light" || th == "dark" {
                tweaks::write_appearance_tweak("windowsThemeLight", th == "light")?;
                steps.push(if th == "light" { "浅色主题".into() } else { "深色主题".into() });
            }
        }

        // 5. Optional Win11 EcoQoS background process throttling.
        if let Some(eco) = profile.ecoqos_auto {
            crate::core::ecoqos::set_auto_enabled(ctx.store, eco)?;
            steps.push(if eco { "开启后台效率节流".into() } else { "关闭后台节流".into() });
        }

        ctx.store
            .set_kv(LAST_PROFILE_KV, &serde_json::to_string(&profile.id)?)?;
        let msg = if steps.is_empty() {
            format!("已应用「{}」场景", profile.name)
        } else {
            format!("已切换至「{}」（{}）", profile.name, steps.join(" · "))
        };
        Ok((msg, json!({ "id": profile.id, "name": profile.name, "steps": steps }), used_elev))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let mut used_elev = false;
        let mut errs: Vec<String> = Vec::new();
        let orig_guid = snap["planGuid"].as_str();

        // Restore the target scheme's original timeouts first when it differed from the original scheme.
        if let Some(t_guid) = snap["targetPlanGuid"].as_str() {
            let differs = orig_guid
                .map(|g| !g.eq_ignore_ascii_case(t_guid))
                .unwrap_or(true);
            if differs && power::scheme_exists(t_guid) {
                if let Some(vs) = snap["targetVideoIdleSecs"].as_u64() {
                    match set_ac_value_maybe_elevated(ctx, t_guid, SUB_VIDEO, SET_VIDEOIDLE, vs as u32)
                    {
                        Ok(e) => used_elev |= e,
                        Err(e) => errs.push(format!("恢复目标方案息屏超时失败: {e}")),
                    }
                }
                if let Some(ss) = snap["targetStandbyIdleSecs"].as_u64() {
                    match set_ac_value_maybe_elevated(ctx, t_guid, SUB_SLEEP, SET_STANDBYIDLE, ss as u32)
                    {
                        Ok(e) => used_elev |= e,
                        Err(e) => errs.push(format!("恢复目标方案睡眠超时失败: {e}")),
                    }
                }
            }
        }

        if let Some(guid) = orig_guid {
            if let Err(e) = power::set_active_scheme_direct(guid) {
                errs.push(format!("恢复原电源方案失败: {e}"));
            }
            if let Some(vs) = snap["videoIdleSecs"].as_u64() {
                match set_ac_value_maybe_elevated(ctx, guid, SUB_VIDEO, SET_VIDEOIDLE, vs as u32) {
                    Ok(e) => used_elev |= e,
                    Err(e) => errs.push(format!("恢复原息屏超时失败: {e}")),
                }
            }
            if let Some(ss) = snap["standbyIdleSecs"].as_u64() {
                match set_ac_value_maybe_elevated(ctx, guid, SUB_SLEEP, SET_STANDBYIDLE, ss as u32) {
                    Ok(e) => used_elev |= e,
                    Err(e) => errs.push(format!("恢复原睡眠超时失败: {e}")),
                }
            }
        }
        if let Some(awake_str) = snap["keepAwake"].as_str() {
            let mode = match awake_str {
                "system_only" => KeepAwakeMode::SystemOnly,
                "system_and_display" => KeepAwakeMode::SystemAndDisplay,
                _ => KeepAwakeMode::Off,
            };
            match system_info::apply_keep_awake(mode) {
                Ok(()) => *ctx.keep_awake.write() = mode,
                Err(e) => errs.push(format!("恢复防休眠状态失败: {e}")),
            }
        }
        if let Some(al) = snap["appLightTheme"].as_bool() {
            if let Err(e) = tweaks::write_appearance_tweak("appLightTheme", al) {
                errs.push(format!("恢复应用主题失败: {e}"));
            }
        }
        if let Some(sl) = snap["systemLightTheme"].as_bool() {
            if let Err(e) = tweaks::write_appearance_tweak("systemLightTheme", sl) {
                errs.push(format!("恢复系统主题失败: {e}"));
            }
        }
        if let Some(prev_eco) = snap["ecoqosAuto"].as_bool() {
            if let Err(e) = crate::core::ecoqos::set_auto_enabled(ctx.store, prev_eco) {
                errs.push(format!("恢复效率模式状态失败: {e}"));
            }
        }
        if let Some(prev_id) = snap["lastProfileId"].as_str() {
            if let Err(e) = ctx.store.set_kv(LAST_PROFILE_KV, &serde_json::to_string(prev_id)?) {
                errs.push(format!("恢复最近场景记录失败: {e}"));
            }
        }
        if !errs.is_empty() {
            return Err(AppError::System(format!(
                "场景回滚部分失败：{}",
                errs.join("；")
            )));
        }
        Ok(("已还原切换场景前的电源与防休眠状态".into(), snap.clone(), used_elev))
    }
}

pub struct ProfileSaveAction;
impl ActionHandler for ProfileSaveAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "profile.save".into(),
            module: "profiles".into(),
            title: "保存自定义场景方案".into(),
            description: "新增或更新一条保存在本地 SQLite 中的一键场景组合".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({ "profiles": ctx.store.list_custom_profiles()? }))
    }
    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let name = input["name"].as_str().unwrap_or("").trim();
        if name.is_empty() || name.len() > 40 {
            return Err(AppError::InvalidInput("请填写 1–40 字的场景名称".into()));
        }
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("保存自定义场景「{name}」"),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed: true,
            before: self.read_state(ctx)?,
            after: input.clone(),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let name = input["name"].as_str().unwrap_or("").trim().to_string();
        let desc = input["description"].as_str().unwrap_or("自定义快捷场景组合").trim().to_string();
        let power_plan = input["powerPlan"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let keep_awake = input["keepAwake"].as_str().and_then(|s| match s {
            "off" => Some(KeepAwakeMode::Off),
            "system_only" => Some(KeepAwakeMode::SystemOnly),
            "system_and_display" => Some(KeepAwakeMode::SystemAndDisplay),
            _ => None,
        });
        let video_idle_secs = input["videoIdleSecs"].as_u64().map(|x| x as u32);
        let standby_idle_secs = input["standbyIdleSecs"].as_u64().map(|x| x as u32);
        let windows_theme = input["windowsTheme"]
            .as_str()
            .filter(|s| *s == "light" || *s == "dark")
            .map(str::to_string);
        let saved = ctx.store.upsert_custom_profile(SceneProfile {
            id: input["id"].as_str().unwrap_or("").to_string(),
            name: name.clone(),
            description: desc,
            badge: "自定义".into(),
            icon: "sparkles".into(),
            builtin: false,
            power_plan,
            keep_awake,
            video_idle_secs,
            standby_idle_secs,
            windows_theme,
            ecoqos_auto: input["ecoqosAuto"].as_bool(),
            updated_at: None,
        })?;
        Ok((format!("已保存自定义场景「{name}」"), serde_json::to_value(saved)?, false))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        // Parse & validate snapshot BEFORE deleting any existing custom profiles.
        let prev_val = snap
            .get("profiles")
            .cloned()
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 profiles 字段".into()))?;
        let prev: Vec<SceneProfile> = serde_json::from_value(prev_val)
            .map_err(|e| AppError::RollbackUnavailable(format!("场景快照格式无效: {e}")))?;

        ctx.store.with_transaction(|tx| {
            tx.execute("DELETE FROM profiles", [])?;
            let now = chrono::Utc::now().to_rfc3339();
            for mut p in prev {
                if p.id.trim().is_empty() {
                    p.id = format!("custom_{}", uuid::Uuid::new_v4().simple());
                }
                p.builtin = false;
                let updated = p.updated_at.clone().unwrap_or_else(|| now.clone());
                p.updated_at = Some(updated.clone());
                let actions_json = serde_json::to_string(&p)?;
                tx.execute(
                    r#"
                    INSERT INTO profiles(id, name, description, actions_json, created_at, updated_at)
                    VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                    "#,
                    rusqlite::params![p.id, p.name, p.description, actions_json, updated, updated],
                )?;
            }
            Ok(())
        })?;
        Ok(("已还原自定义场景列表".into(), snap.clone(), false))
    }
}

pub struct ProfileDeleteAction;
impl ActionHandler for ProfileDeleteAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "profile.delete".into(),
            module: "profiles".into(),
            title: "删除自定义场景方案".into(),
            description: "删除一条用户创建的场景方案（内置场景不可删除）".into(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }
    fn read_state(&self, ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({ "profiles": ctx.store.list_custom_profiles()? }))
    }
    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let id = input["id"].as_str().unwrap_or("");
        if id.starts_with("builtin_") {
            return Err(AppError::InvalidInput("内置场景方案不可删除".into()));
        }
        let list = ctx.store.list_custom_profiles()?;
        let changed = list.iter().any(|p| p.id == id);
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("删除自定义场景 {id}"),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            changed,
            before: json!({ "profiles": list }),
            after: json!({ "deletedId": id }),
        })
    }
    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let id = input["id"].as_str().unwrap_or("");
        ctx.store.delete_custom_profile(id)?;
        Ok(("已删除自定义场景方案".into(), json!({ "deletedId": id }), false))
    }
    fn rollback(&self, snap: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        ProfileSaveAction.rollback(snap, ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::actions::ElevatedExecutor;
    use parking_lot::RwLock;

    struct NoopElevated;
    impl ElevatedExecutor for NoopElevated {
        fn execute(&self, _cmd: ElevatedCommand) -> AppResult<Value> {
            Err(AppError::ElevationRequired("test noop".into()))
        }
    }

    #[test]
    fn profile_save_rollback_preserves_existing_on_corrupt_snapshot() {
        let store = Store::open_in_memory().unwrap();
        let saved = store
            .upsert_custom_profile(SceneProfile {
                id: "custom_keep".into(),
                name: "保留场景".into(),
                description: "desc".into(),
                badge: "自定义".into(),
                icon: "sparkles".into(),
                builtin: false,
                power_plan: Some("balanced".into()),
                keep_awake: Some(KeepAwakeMode::Off),
                video_idle_secs: Some(600),
                standby_idle_secs: Some(1800),
                windows_theme: None,
                ecoqos_auto: None,
                updated_at: None,
            })
            .unwrap();
        assert_eq!(saved.id, "custom_keep");

        let elevated = NoopElevated;
        let keep_awake = RwLock::new(KeepAwakeMode::Off);
        let pending_power = RwLock::new(None);
        let ctx = ExecutionContext {
            store: &store,
            elevated: &elevated,
            keep_awake: &keep_awake,
            pending_power: &pending_power,
        };

        // Invalid snapshot must fail BEFORE deleting existing custom profiles.
        let bad_snap = json!({ "profiles": "not-an-array" });
        assert!(ProfileSaveAction.rollback(&bad_snap, &ctx).is_err());
        let still_there = store.list_custom_profiles().unwrap();
        assert_eq!(still_there.len(), 1);
        assert_eq!(still_there[0].id, "custom_keep");

        // Valid snapshot replaces profiles atomically.
        let good_snap = json!({ "profiles": [] });
        assert!(ProfileSaveAction.rollback(&good_snap, &ctx).is_ok());
        assert!(store.list_custom_profiles().unwrap().is_empty());
    }
}
