use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::power;
use crate::core::store::Store;
use crate::core::system_info;
use crate::core::types::{
    ActionPreview, ActionSpec, ElevatedCommand, InstantPowerAction, ManagedScheduleTask,
    NicWolStatus, PendingPowerCountdown, RiskLevel, ScheduleStateSnapshot, ScheduledActionKind,
    WolReadinessAudit,
};
use crate::core::win_util::{
    find_running_guard_processes, run_hidden_oem, run_powershell_utf8, validate_safe_name,
    xml_escape,
};

pub const SCHEDULE_FLAG: &str = "--scheduled-action";
const MANAGED_FOLDER: &str = r"\PCControl\";

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Intercepted in `main.rs` BEFORE booting Tauri/WebView2 when Windows Task Scheduler triggers
/// a `\PCControl\` scheduled power rule. Handles process-guard checks with zero console window.
pub fn maybe_run_scheduled_action_from_args() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    if !args.iter().any(|a| a == SCHEDULE_FLAG) {
        return None;
    }

    let mut action_str = String::new();
    let mut task_name = "定时任务".to_string();
    let mut guard_procs = Vec::<String>::new();
    let mut defer_mins = 0u32;
    let mut force = false;
    let mut explicit_db_path: Option<std::path::PathBuf> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            SCHEDULE_FLAG => i += 1,
            "--action" => {
                action_str = args.get(i + 1).cloned().unwrap_or_default();
                i += 2;
            }
            "--name" => {
                task_name = args.get(i + 1).cloned().unwrap_or(task_name);
                i += 2;
            }
            "--guard" => {
                if let Some(csv) = args.get(i + 1) {
                    guard_procs = csv
                        .split([',', ';', '，'])
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                }
                i += 2;
            }
            "--defer-mins" => {
                defer_mins = args
                    .get(i + 1)
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(0)
                    .min(240);
                i += 2;
            }
            "--db-path" => {
                if let Some(p) = args.get(i + 1).filter(|s| !s.trim().is_empty()) {
                    explicit_db_path = Some(std::path::PathBuf::from(p.trim()));
                }
                i += 2;
            }
            "--force" => {
                force = true;
                i += 1;
            }
            _ => i += 1,
        }
    }

    let Some(kind) = ScheduledActionKind::from_str_checked(&action_str) else {
        return Some(2);
    };

    // Optional audit log write into the shared SQLite DB.
    // Never write a stray audit DB into `System32\config\systemprofile` when running as SYSTEM.
    let db_path = explicit_db_path.or_else(|| {
        std::env::var("LOCALAPPDATA").ok().and_then(|l| {
            let lower = l.to_ascii_lowercase();
            if lower.contains(r"\system32\config\systemprofile")
                || lower.contains(r"\syswow64\config\systemprofile")
            {
                return None;
            }
            let base = std::path::PathBuf::from(l);
            let new_db = base.join("WinDeck").join("windeck.db");
            let old_db = base.join("PCControl").join("pc_control.db");
            if new_db.exists() || !old_db.exists() {
                Some(new_db)
            } else {
                Some(old_db)
            }
        })
    });
    let log_event = |status: &str, summary: &str| {
        if let Some(ref p) = db_path {
            if let Ok(store) = Store::open(p) {
                let _ = store.insert_audit(
                    "schedule",
                    "schedule.task.fired",
                    &format!("定时触发：{task_name}"),
                    RiskLevel::Elevated,
                    system_info::is_current_process_elevated(),
                    status,
                    summary,
                    "{}",
                    &json!({ "action": kind.as_str(), "guard": guard_procs, "force": force })
                        .to_string(),
                    None,
                    None,
                );
            }
        }
    };

    if kind == ScheduledActionKind::WakeOnly {
        log_event("success", "系统已由定时任务唤醒 (WakeToRun)");
        return Some(0);
    }

    let running = find_running_guard_processes(&guard_procs);
    if !running.is_empty() {
        let joined = running.join(", ");
        if defer_mins > 0 {
            // Safe in-process guard-defer loop: NEVER schedule an unguarded `shutdown /s /t N /f`.
            // Poll every 15s up to `defer_mins` minutes and re-verify guard processes before acting.
            log_event(
                "noop",
                &format!(
                    "检测到守护进程 ({joined}) 运行中，开始等待最多 {defer_mins} 分钟并在执行前复检"
                ),
            );
            let deadline =
                std::time::Instant::now() + std::time::Duration::from_secs(defer_mins as u64 * 60);
            loop {
                let now = std::time::Instant::now();
                if now >= deadline {
                    break;
                }
                let sleep_for = (deadline - now).min(std::time::Duration::from_secs(15));
                std::thread::sleep(sleep_for);
                if find_running_guard_processes(&guard_procs).is_empty() {
                    break;
                }
            }
            let still_running = find_running_guard_processes(&guard_procs);
            if !still_running.is_empty() {
                let still_joined = still_running.join(", ");
                log_event(
                    "noop",
                    &format!(
                        "等待顺延 {defer_mins} 分钟后守护进程 ({still_joined}) 仍在运行，已安全跳过本次{}",
                        kind.label()
                    ),
                );
                return Some(0);
            }
        } else {
            log_event(
                "noop",
                &format!("检测到守护进程 ({joined}) 运行中，已跳过本次{}", kind.label()),
            );
            return Some(0);
        }
    }

    let res = match kind {
        ScheduledActionKind::Shutdown => execute_shutdown_op("shutdown", 30, force).map(|_| ()),
        ScheduledActionKind::Restart => execute_shutdown_op("restart", 30, force).map(|_| ()),
        ScheduledActionKind::Sleep => trigger_suspend(false),
        ScheduledActionKind::Hibernate => trigger_suspend(true),
        ScheduledActionKind::DisplayOff => trigger_display_off(),
        ScheduledActionKind::WakeOnly => Ok(()),
    };

    match res {
        Ok(()) => {
            log_event("success", &format!("已执行 {}", kind.label()));
            Some(0)
        }
        Err(e) => {
            log_event("failed", &format!("执行 {} 失败: {e}", kind.label()));
            Some(1)
        }
    }
}

pub fn trigger_lock_workstation() -> AppResult<()> {
    #[cfg(windows)]
    {
        use windows::Win32::System::Shutdown::LockWorkStation;
        unsafe { LockWorkStation() }
            .map_err(|e| AppError::System(format!("锁屏失败: {e}")))?;
        Ok(())
    }
    #[cfg(not(windows))]
    Err(AppError::System("仅支持 Windows".into()))
}

pub fn trigger_sign_out() -> AppResult<()> {
    #[cfg(windows)]
    {
        use windows::Win32::System::Shutdown::{
            ExitWindowsEx, EWX_LOGOFF, SHTDN_REASON_FLAG_PLANNED,
        };
        unsafe { ExitWindowsEx(EWX_LOGOFF, SHTDN_REASON_FLAG_PLANNED) }
            .map_err(|e| AppError::System(format!("注销失败: {e}")))?;
        Ok(())
    }
    #[cfg(not(windows))]
    Err(AppError::System("仅支持 Windows".into()))
}

pub fn trigger_display_off() -> AppResult<()> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SYSCOMMAND,
        };
        const SC_MONITORPOWER: usize = 0xF170;
        let mut _res = 0usize;
        unsafe {
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SYSCOMMAND,
                WPARAM(SC_MONITORPOWER),
                LPARAM(2),
                SMTO_ABORTIFHUNG,
                1000,
                Some(&mut _res),
            );
        }
        Ok(())
    }
    #[cfg(not(windows))]
    Err(AppError::System("仅支持 Windows".into()))
}

pub fn trigger_suspend(hibernate: bool) -> AppResult<()> {
    #[cfg(windows)]
    {
        use windows::Win32::System::Power::SetSuspendState;
        let ok = unsafe { SetSuspendState(hibernate, false, false) };
        if ok.as_bool() {
            Ok(())
        } else {
            Err(AppError::System(format!(
                "进入{}失败（请确认系统已启用该状态）",
                if hibernate { "休眠 (S4)" } else { "睡眠 (S3)" }
            )))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = hibernate;
        Err(AppError::System("仅支持 Windows".into()))
    }
}

/// Strictly whitelisted `shutdown.exe` wrapper (shared by normal + elevated worker).
pub fn execute_shutdown_op(mode: &str, delay_secs: u32, force: bool) -> AppResult<Value> {
    let clamped = delay_secs.min(86400 * 7);
    let delay_str = clamped.to_string();
    let mut args: Vec<&str> = match mode {
        "shutdown" => vec!["/s", "/t", &delay_str],
        "restart" => vec!["/r", "/t", &delay_str],
        "restart_uefi" => vec!["/r", "/fw", "/t", &delay_str],
        "restart_recovery" => vec!["/r", "/o", "/t", &delay_str],
        "cancel" => vec!["/a"],
        _ => return Err(AppError::InvalidInput(format!("不支持的关机模式: {mode}"))),
    };
    if force && matches!(mode, "shutdown" | "restart" | "restart_uefi" | "restart_recovery") {
        args.push("/f");
    }
    if matches!(mode, "restart_uefi" | "restart_recovery") {
        // Cancel any prior pending timer AFTER elevation has been approved (never before UAC).
        let _ = run_hidden_oem("shutdown.exe", &["/a"]);
    }
    let out = run_hidden_oem("shutdown.exe", &args)?;
    if out.code != 0 {
        let msg = if !out.stderr.trim().is_empty() {
            out.stderr.trim().to_string()
        } else {
            out.stdout.trim().to_string()
        };
        if out.code == 1116 && mode == "cancel" {
            return Ok(json!({ "mode": "cancel", "note": "当前没有待执行的系统关机计划" }));
        }
        if out.code == 5 || out.code == 1314 {
            return Err(AppError::ElevationRequired(format!("需要管理员权限: {msg}")));
        }
        return Err(AppError::System(format!("shutdown.exe 返回 {} : {msg}", out.code)));
    }
    Ok(json!({ "mode": mode, "delaySecs": clamped, "force": force }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PsManagedTask {
    name: String,
    enabled: bool,
    state: String,
    description: Option<String>,
    trigger_summary: Option<String>,
    wake_to_run: bool,
    run_only_if_idle: bool,
    next_run_time: Option<String>,
    last_run_time: Option<String>,
    last_task_result: Option<i64>,
    action_command: Option<String>,
}

pub fn list_managed_schedule_tasks() -> Vec<ManagedScheduleTask> {
    let script = r#"
$tasks = @(Get-ScheduledTask -TaskPath '\PCControl\' -ErrorAction SilentlyContinue | ForEach-Object {
  $info = Get-ScheduledTaskInfo -TaskName $_.TaskName -TaskPath $_.TaskPath -ErrorAction SilentlyContinue
  $act = $_.Actions | Select-Object -First 1
  $cmd = if ($act -and $act.Execute) { "$($act.Execute) $($act.Arguments)".Trim() } else { '' }
  $tDesc = @($_.Triggers | ForEach-Object {
    $cn = $_.CimClass.CimClassName
    $sb = if ($_.StartBoundary) { ([string]$_.StartBoundary) } else { '' }
    $hm = if ($sb -match 'T(\d{2}:\d{2})') { $Matches[1] } else { $sb }
    if ($cn -eq 'MSFT_TaskDailyTrigger') { "每天 $hm" }
    elseif ($cn -eq 'MSFT_TaskWeeklyTrigger') { "每周 $hm" }
    elseif ($cn -eq 'MSFT_TaskTimeTrigger') { "一次性 $($sb -replace 'T',' ')" }
    elseif ($cn -eq 'MSFT_TaskLogonTrigger') { '登录时' }
    elseif ($cn -eq 'MSFT_TaskBootTrigger') { '开机时' }
    else { $cn }
  }) -join '；'
  $next = if ($info -and $info.NextRunTime -and $info.NextRunTime.Year -gt 2000) { $info.NextRunTime.ToString('yyyy-MM-dd HH:mm:ss') } else { $null }
  $last = if ($info -and $info.LastRunTime -and $info.LastRunTime.Year -gt 2000) { $info.LastRunTime.ToString('yyyy-MM-dd HH:mm:ss') } else { $null }
  [PSCustomObject]@{
    name = $_.TaskName
    enabled = [bool]$_.Settings.Enabled
    state = [string]$_.State
    description = $_.Description
    triggerSummary = $tDesc
    wakeToRun = [bool]$_.Settings.WakeToRun
    runOnlyIfIdle = [bool]$_.Settings.RunOnlyIfIdle
    nextRunTime = $next
    lastRunTime = $last
    lastTaskResult = if ($info) { [int64]$info.LastTaskResult } else { $null }
    actionCommand = $cmd
  }
})
if ($tasks.Count -eq 0) { '[]' } else { ConvertTo-Json -InputObject $tasks -Depth 3 -Compress }
"#;
    let Ok(out) = run_powershell_utf8(script) else {
        return Vec::new();
    };
    if out.code != 0 {
        return Vec::new();
    }
    let trimmed = out.stdout.trim();
    if trimmed.is_empty() || trimmed == "[]" {
        return Vec::new();
    }
    let parsed: Vec<PsManagedTask> = serde_json::from_str(trimmed)
        .or_else(|_| serde_json::from_str::<PsManagedTask>(trimmed).map(|v| vec![v]))
        .unwrap_or_default();

    parsed
        .into_iter()
        .map(|t| ManagedScheduleTask {
            full_path: format!("{MANAGED_FOLDER}{}", t.name),
            name: t.name,
            enabled: t.enabled,
            state: t.state,
            description: t.description.unwrap_or_default(),
            trigger_summary: t.trigger_summary.unwrap_or_default(),
            wake_to_run: t.wake_to_run,
            run_only_if_idle: t.run_only_if_idle,
            next_run_time: t.next_run_time,
            last_run_time: t.last_run_time,
            last_task_result: t.last_task_result,
            action_command: t.action_command.unwrap_or_default(),
        })
        .collect()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PsNicInfo {
    name: String,
    description: String,
    status: String,
    mac_address: Option<String>,
    link_speed: Option<String>,
    ipv4: Option<Vec<String>>,
    magic_packet: Option<String>,
    magic_packet_s5: Option<String>,
    wake_on_pattern: Option<String>,
    eee: Option<String>,
}

pub fn query_wol_readiness() -> WolReadinessAudit {
    let (_, _, _, _, vendor, product, _) = system_info::os_and_hardware();
    let caps = system_info::power_caps();
    let rtc_wake_ac = power::read_current_ac_settings()
        .map(|(_, ac)| ac.rtc_wake)
        .unwrap_or(0);
    let (_, armed_set) = power::query_wake_device_lists();

    let script = r#"
$list = @(Get-NetAdapter -Physical -ErrorAction SilentlyContinue | Where-Object { $_.Status -ne 'Not Present' } | ForEach-Object {
  $n = $_.Name
  $ips = @(Get-NetIPAddress -InterfaceIndex $_.ifIndex -AddressFamily IPv4 -ErrorAction SilentlyContinue | ForEach-Object { $_.IPAddress })
  $props = @{}
  Get-NetAdapterAdvancedProperty -Name $n -ErrorAction SilentlyContinue | Where-Object { $_.RegistryKeyword -in @('*WakeOnMagicPacket','WakeOnMagicPacketFromS5','*WakeOnPattern','*EEE') } | ForEach-Object {
    $props[$_.RegistryKeyword] = [string]$_.DisplayValue
  }
  [PSCustomObject]@{
    name = $n
    description = [string]$_.InterfaceDescription
    status = [string]$_.Status
    macAddress = [string]$_.MacAddress
    linkSpeed = [string]$_.LinkSpeed
    ipv4 = $ips
    magicPacket = $props['*WakeOnMagicPacket']
    magicPacketS5 = $props['WakeOnMagicPacketFromS5']
    wakeOnPattern = $props['*WakeOnPattern']
    eee = $props['*EEE']
  }
})
if ($list.Count -eq 0) { '[]' } else { ConvertTo-Json -InputObject $list -Depth 3 -Compress }
"#;

    let nics = run_powershell_utf8(script)
        .ok()
        .filter(|o| o.code == 0)
        .and_then(|o| {
            let t = o.stdout.trim();
            if t.is_empty() || t == "[]" {
                return Some(Vec::new());
            }
            serde_json::from_str::<Vec<PsNicInfo>>(t)
                .or_else(|_| serde_json::from_str::<PsNicInfo>(t).map(|one| vec![one]))
                .ok()
        })
        .unwrap_or_default()
        .into_iter()
        .map(|n| {
            let armed = armed_set.contains(&n.description);
            NicWolStatus {
                name: n.name,
                description: n.description,
                status: n.status,
                mac_address: n.mac_address.unwrap_or_default(),
                link_speed: n.link_speed.unwrap_or_default(),
                ipv4: n.ipv4.unwrap_or_default(),
                wake_armed: armed,
                magic_packet: n.magic_packet,
                magic_packet_s5: n.magic_packet_s5,
                wake_on_pattern: n.wake_on_pattern,
                eee: n.eee,
            }
        })
        .collect();

    WolReadinessAudit {
        board_label: format!("{vendor} {product}").trim().to_string(),
        fast_startup_enabled: caps.fast_startup_enabled,
        rtc_wake_ac,
        hibernate_enabled: caps.hiber_file_present,
        supports_s3: caps.supports_s3,
        nics,
    }
}

pub fn build_schedule_state(
    pending: Option<(String, String, u64, bool)>,
) -> ScheduleStateSnapshot {
    let now = now_epoch_secs();
    let pending_countdown = pending.and_then(|(action, label, target, force)| {
        if target > now {
            Some(PendingPowerCountdown {
                action,
                label,
                target_epoch_secs: target,
                remaining_secs: target - now,
                force,
            })
        } else {
            None
        }
    });
    let (tasks, wol) = std::thread::scope(|s| {
        let h_tasks = s.spawn(list_managed_schedule_tasks);
        let h_wol = s.spawn(query_wol_readiness);
        (
            h_tasks.join().unwrap_or_default(),
            h_wol.join().unwrap_or_else(|_| query_wol_readiness()),
        )
    });
    ScheduleStateSnapshot {
        tasks,
        pending_countdown,
        wol,
    }
}

fn validate_hhmm(s: &str) -> AppResult<(u32, u32)> {
    let parts: Vec<&str> = s.trim().split(':').collect();
    if parts.len() != 2 {
        return Err(AppError::InvalidInput("时间格式须为 HH:MM（如 23:30）".into()));
    }
    let h: u32 = parts[0]
        .parse()
        .map_err(|_| AppError::InvalidInput("无效小时".into()))?;
    let m: u32 = parts[1]
        .parse()
        .map_err(|_| AppError::InvalidInput("无效分钟".into()))?;
    if h > 23 || m > 59 {
        return Err(AppError::InvalidInput("时间超出 00:00~23:59".into()));
    }
    Ok((h, m))
}

pub(crate) fn validate_date_ymd(s: &str) -> AppResult<String> {
    let t = s.trim();
    let parts: Vec<&str> = t.split('-').collect();
    if parts.len() != 3 || parts[0].len() != 4 || parts[1].len() != 2 || parts[2].len() != 2 {
        return Err(AppError::InvalidInput("日期格式须为 YYYY-MM-DD".into()));
    }
    chrono::NaiveDate::parse_from_str(t, "%Y-%m-%d")
        .map_err(|_| AppError::InvalidInput(format!("非法公历日期: {t}")))?;
    Ok(t.to_string())
}

pub fn build_managed_task_xml(
    name: &str,
    kind: ScheduledActionKind,
    trigger_kind: &str,
    time_hhmm: &str,
    date_ymd: Option<&str>,
    days_of_week: &[String],
    wake_to_run: bool,
    idle_mins: u32,
    guard_procs: &[String],
    defer_mins: u32,
    force: bool,
    exe_path: &str,
) -> AppResult<String> {
    let (hh, mm) = validate_hhmm(time_hhmm)?;
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let date_part = match trigger_kind {
        "once" => match date_ymd {
            Some(d) if !d.trim().is_empty() => validate_date_ymd(d)?,
            _ => today,
        },
        _ => today,
    };
    let start_boundary = format!("{date_part}T{hh:02}:{mm:02}:00");

    let trigger_xml = match trigger_kind {
        "once" => format!(
            r#"    <TimeTrigger>
      <StartBoundary>{start_boundary}</StartBoundary>
      <Enabled>true</Enabled>
    </TimeTrigger>"#
        ),
        "daily" => format!(
            r#"    <CalendarTrigger>
      <StartBoundary>{start_boundary}</StartBoundary>
      <Enabled>true</Enabled>
      <ScheduleByDay>
        <DaysInterval>1</DaysInterval>
      </ScheduleByDay>
    </CalendarTrigger>"#
        ),
        "weekdays" => format!(
            r#"    <CalendarTrigger>
      <StartBoundary>{start_boundary}</StartBoundary>
      <Enabled>true</Enabled>
      <ScheduleByWeek>
        <DaysOfWeek>
          <Monday />
          <Tuesday />
          <Wednesday />
          <Thursday />
          <Friday />
        </DaysOfWeek>
        <WeeksInterval>1</WeeksInterval>
      </ScheduleByWeek>
    </CalendarTrigger>"#
        ),
        "weekends" => format!(
            r#"    <CalendarTrigger>
      <StartBoundary>{start_boundary}</StartBoundary>
      <Enabled>true</Enabled>
      <ScheduleByWeek>
        <DaysOfWeek>
          <Saturday />
          <Sunday />
        </DaysOfWeek>
        <WeeksInterval>1</WeeksInterval>
      </ScheduleByWeek>
    </CalendarTrigger>"#
        ),
        "weekly" => {
            let mut tags = String::new();
            for d in days_of_week {
                let tag = match d.to_lowercase().as_str() {
                    "mon" | "monday" | "1" => "<Monday />",
                    "tue" | "tuesday" | "2" => "<Tuesday />",
                    "wed" | "wednesday" | "3" => "<Wednesday />",
                    "thu" | "thursday" | "4" => "<Thursday />",
                    "fri" | "friday" | "5" => "<Friday />",
                    "sat" | "saturday" | "6" => "<Saturday />",
                    "sun" | "sunday" | "0" | "7" => "<Sunday />",
                    _ => continue,
                };
                if !tags.contains(tag) {
                    tags.push_str(&format!("\n          {tag}"));
                }
            }
            if tags.is_empty() {
                return Err(AppError::InvalidInput("请至少选择一天星期".into()));
            }
            format!(
                r#"    <CalendarTrigger>
      <StartBoundary>{start_boundary}</StartBoundary>
      <Enabled>true</Enabled>
      <ScheduleByWeek>
        <DaysOfWeek>{tags}
        </DaysOfWeek>
        <WeeksInterval>1</WeeksInterval>
      </ScheduleByWeek>
    </CalendarTrigger>"#
            )
        }
        _ => return Err(AppError::InvalidInput(format!("不支持的触发周期: {trigger_kind}"))),
    };

    let clean_guards: Vec<String> = guard_procs
        .iter()
        .map(|g| g.trim().replace('"', "").trim_end_matches('\\').to_string())
        .filter(|g| !g.is_empty() && !g.chars().any(char::is_control))
        .collect();

    let safe_name_arg = name.replace('"', "").trim_end_matches('\\').to_string();
    let mut args = format!(
        "{SCHEDULE_FLAG} --action {} --name \"{safe_name_arg}\"",
        kind.as_str(),
    );
    if !clean_guards.is_empty() {
        args.push_str(&format!(" --guard \"{}\"", clean_guards.join(",")));
    }
    if defer_mins > 0 {
        args.push_str(&format!(" --defer-mins {}", defer_mins.min(240)));
    }
    if force {
        args.push_str(" --force");
    }
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let lower = local_app.to_ascii_lowercase();
        if !lower.contains(r"\system32\config\systemprofile")
            && !lower.contains(r"\syswow64\config\systemprofile")
        {
            let db_p = std::path::PathBuf::from(local_app)
                .join("WinDeck")
                .join("windeck.db");
            let db_str = db_p.to_string_lossy().replace('"', "");
            if !db_str.is_empty() && !db_str.ends_with('\\') {
                args.push_str(&format!(" --db-path \"{db_str}\""));
            }
        }
    }

    let effective_wake = wake_to_run || kind == ScheduledActionKind::WakeOnly;
    let run_if_idle = idle_mins > 0 && kind != ScheduledActionKind::WakeOnly;
    let idle_block = if run_if_idle {
        format!(
            r#"    <IdleSettings>
      <Duration>PT{}M</Duration>
      <WaitTimeout>PT1H</WaitTimeout>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>"#,
            idle_mins.min(240)
        )
    } else {
        r#"    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>"#
            .to_string()
    };

    let mut desc = format!("WinDeck · {}", kind.label());
    if !clean_guards.is_empty() {
        desc.push_str(&format!(" | 守护进程: {}", clean_guards.join(",")));
    }
    if defer_mins > 0 {
        desc.push_str(&format!(" | 冲突顺延 {defer_mins}m"));
    }
    if run_if_idle {
        desc.push_str(&format!(" | 仅空闲 {idle_mins}m"));
    }
    if effective_wake {
        desc.push_str(" | 唤醒睡眠/休眠");
    }

    // Interactive desktop actions (DisplayOff) MUST run in the user's interactive desktop session
    // via InteractiveToken (running as S-1-5-18 in Session 0 cannot broadcast WM_SYSCOMMAND to desktop).
    let principal_block = if kind == ScheduledActionKind::DisplayOff {
        let user_id = match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
            (Ok(dom), Ok(u)) if !dom.is_empty() => format!("{dom}\\{u}"),
            (_, Ok(u)) => u,
            _ => String::new(),
        };
        let user_xml = if user_id.is_empty() {
            String::new()
        } else {
            format!("\n      <UserId>{}</UserId>", xml_escape(&user_id))
        };
        format!(
            r#"    <Principal id="Author">{user_xml}
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>"#
        )
    } else {
        r#"    <Principal id="Author">
      <UserId>S-1-5-18</UserId>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>"#
            .to_string()
    };

    // Allow enough execution time when in-process guard-defer loop is enabled.
    let exec_limit_mins = defer_mins.min(240).saturating_add(5);

    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Author>WinDeck</Author>
    <Description>{desc}</Description>
  </RegistrationInfo>
  <Triggers>
{trigger_xml}
  </Triggers>
  <Principals>
{principal_block}
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
{idle_block}
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>{run_if_idle}</RunOnlyIfIdle>
    <WakeToRun>{effective_wake}</WakeToRun>
    <ExecutionTimeLimit>PT{exec_limit_mins}M</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{cmd}</Command>
      <Arguments>{args}</Arguments>
    </Exec>
  </Actions>
</Task>"#,
        desc = xml_escape(&desc),
        cmd = xml_escape(exe_path),
        args = xml_escape(&args),
    ))
}

/// Sanitizes and creates a Windows System Restore Point (called from `--elevated-worker`).
pub fn create_restore_point_direct(description: &str) -> AppResult<Value> {
    let clean: String = description
        .trim()
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | ':' | '(' | ')'))
        .take(64)
        .collect();
    if clean.is_empty() {
        return Err(AppError::InvalidInput("还原点描述不能为空".into()));
    }
    let ps_escaped = clean.replace('\'', "''");
    let script = format!(
        "Checkpoint-Computer -Description '{ps_escaped}' -RestorePointType 'MODIFY_SETTINGS'; 'OK'"
    );
    let out = run_powershell_utf8(&script)?;
    if out.code != 0 {
        return Err(AppError::System(format!(
            "创建系统还原点失败（请确认 C 盘已开启「系统保护」，且 24 小时内未超过系统频率限制）：{}",
            out.stderr.trim()
        )));
    }
    Ok(json!({ "description": clean, "created": true }))
}

// ---------------------------------------------------------------------------
// ActionEngine Handlers for Module C (Schedule / Instant Power) & Module J
// ---------------------------------------------------------------------------

pub struct InstantPowerExecAction;

impl InstantPowerExecAction {
    fn parse(input: &Value) -> AppResult<(InstantPowerAction, u32, bool)> {
        let raw_action = input
            .get("action")
            .ok_or_else(|| AppError::InvalidInput("缺少 action".into()))?;
        let action: InstantPowerAction = serde_json::from_value(raw_action.clone())
            .map_err(|_| AppError::InvalidInput("不支持的电源动作".into()))?;
        let delay_secs = input
            .get("delaySecs")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .min(86400 * 7) as u32;
        let force = input.get("force").and_then(Value::as_bool).unwrap_or(false);
        Ok((action, delay_secs, force))
    }

    fn label(a: InstantPowerAction) -> &'static str {
        match a {
            InstantPowerAction::Lock => "锁定屏幕",
            InstantPowerAction::DisplayOff => "立即熄屏",
            InstantPowerAction::Sleep => "进入 S3 睡眠",
            InstantPowerAction::Hibernate => "进入 S4 休眠",
            InstantPowerAction::SignOut => "注销当前用户",
            InstantPowerAction::Shutdown => "关机",
            InstantPowerAction::Restart => "重启",
            InstantPowerAction::RestartUefi => "重启并进入 UEFI BIOS",
            InstantPowerAction::RestartRecovery => "重启并进入高级启动菜单",
            InstantPowerAction::CancelShutdown => "取消待执行关机/重启",
        }
    }
}

impl ActionHandler for InstantPowerExecAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "schedule.power_now".into(),
            module: "schedule".into(),
            title: "执行即刻 / 倒计时电源操作".into(),
            description: "锁屏、熄屏、睡眠、休眠、注销、倒计时关机/重启、一键重启直进 UEFI BIOS 与取消关机".into(),
            risk: RiskLevel::High,
            requires_elevation: false,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let (action, delay_secs, force) = Self::parse(input)?;
        let needs_elev = matches!(
            action,
            InstantPowerAction::RestartUefi | InstantPowerAction::RestartRecovery
        );
        let summary = if delay_secs > 0
            && matches!(
                action,
                InstantPowerAction::Shutdown
                    | InstantPowerAction::Restart
                    | InstantPowerAction::RestartUefi
                    | InstantPowerAction::RestartRecovery
            ) {
            format!("{}（{delay_secs} 秒后{}）", Self::label(action), if force { "，强制关闭应用" } else { "" })
        } else {
            Self::label(action).to_string()
        };
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: Self::label(action).to_string(),
            summary,
            requires_elevation: needs_elev,
            risk: if matches!(
                action,
                InstantPowerAction::Lock | InstantPowerAction::DisplayOff | InstantPowerAction::CancelShutdown
            ) {
                RiskLevel::Safe
            } else {
                RiskLevel::High
            },
            before: json!({}),
            after: json!({ "action": action, "delaySecs": delay_secs, "force": force }),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let (action, delay_secs, force) = Self::parse(input)?;
        let lbl = Self::label(action);
        match action {
            InstantPowerAction::Lock => {
                trigger_lock_workstation()?;
                Ok(("已锁定屏幕".into(), json!({ "action": "lock" }), false))
            }
            InstantPowerAction::DisplayOff => {
                trigger_display_off()?;
                Ok(("已发送熄屏指令".into(), json!({ "action": "display_off" }), false))
            }
            InstantPowerAction::Sleep => {
                trigger_suspend(false)?;
                Ok(("已触发 S3 睡眠".into(), json!({ "action": "sleep" }), false))
            }
            InstantPowerAction::Hibernate => {
                trigger_suspend(true)?;
                Ok(("已触发 S4 休眠".into(), json!({ "action": "hibernate" }), false))
            }
            InstantPowerAction::SignOut => {
                trigger_sign_out()?;
                Ok(("已触发注销".into(), json!({ "action": "sign_out" }), false))
            }
            InstantPowerAction::CancelShutdown => {
                let res = execute_shutdown_op("cancel", 0, false)?;
                *ctx.pending_power.write() = None;
                let msg = res
                    .get("note")
                    .and_then(Value::as_str)
                    .unwrap_or("已取消待执行的关机/重启计划")
                    .to_string();
                Ok((msg, res, false))
            }
            InstantPowerAction::Shutdown | InstantPowerAction::Restart => {
                let mode = if action == InstantPowerAction::Shutdown {
                    "shutdown"
                } else {
                    "restart"
                };
                // Cancel any existing pending shutdown before setting a new timer so reschedule/defer works cleanly.
                let _ = execute_shutdown_op("cancel", 0, false);
                let res = execute_shutdown_op(mode, delay_secs, force)?;
                if delay_secs > 0 {
                    *ctx.pending_power.write() = Some((
                        mode.to_string(),
                        lbl.to_string(),
                        now_epoch_secs() + delay_secs as u64,
                        force,
                    ));
                }
                let msg = if delay_secs > 0 {
                    format!("已设定 {delay_secs} 秒后{lbl}")
                } else {
                    format!("已触发立即{lbl}")
                };
                Ok((msg, res, false))
            }
            InstantPowerAction::RestartUefi | InstantPowerAction::RestartRecovery => {
                let mode = if action == InstantPowerAction::RestartUefi {
                    "restart_uefi"
                } else {
                    "restart_recovery"
                };
                // Cancel happens inside elevated ShutdownOp after UAC approval (never before UAC).
                let res = ctx.elevated.execute(ElevatedCommand::ShutdownOp {
                    mode: mode.into(),
                    delay_secs,
                    force,
                })?;
                if delay_secs > 0 {
                    *ctx.pending_power.write() = Some((
                        mode.to_string(),
                        lbl.to_string(),
                        now_epoch_secs() + delay_secs as u64,
                        force,
                    ));
                }
                Ok((
                    if delay_secs > 0 {
                        format!("已设定 {delay_secs} 秒后{lbl}")
                    } else {
                        format!("已触发{lbl}")
                    },
                    res,
                    true,
                ))
            }
        }
    }
}

pub struct ScheduleTaskCreateAction;

impl ActionHandler for ScheduleTaskCreateAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "schedule.task.create".into(),
            module: "schedule".into(),
            title: "创建定时开关机 / 唤醒任务".into(),
            description: "在任务计划程序 \\PCControl\\ 下创建托管任务，支持唤醒睡眠/休眠、空闲条件与守护进程顺延".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let name = validate_safe_name(
            input
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("请输入任务名称".into()))?,
            64,
        )?;
        let kind_str = input
            .get("actionKind")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少 actionKind".into()))?;
        let kind = ScheduledActionKind::from_str_checked(kind_str)
            .ok_or_else(|| AppError::InvalidInput(format!("不支持的定时动作: {kind_str}")))?;
        let time_hhmm = input
            .get("timeHhmm")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少时间 HH:MM".into()))?;
        validate_hhmm(time_hhmm)?;
        let trigger_kind = input
            .get("triggerKind")
            .and_then(Value::as_str)
            .unwrap_or("daily");
        let full_path = format!("{MANAGED_FOLDER}{name}");
        let prev_xml = crate::core::startup::try_export_existing_task_xml(&full_path, None);

        Ok(ActionPreview {
            action_id: self.spec().id,
            title: format!("创建定时任务：{name}"),
            summary: format!("{} · {trigger_kind} {time_hhmm}", kind.label()),
            requires_elevation: true,
            risk: RiskLevel::Elevated,
            before: json!({
                "taskPath": full_path,
                "name": name,
                "existed": prev_xml.is_some(),
                "prevXml": prev_xml,
            }),
            after: input.clone(),
            changed: true,
        })
    }

    fn capture_snapshot(
        &self,
        _input: &Value,
        preview: &ActionPreview,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<Value> {
        let mut snap = preview.before.clone();
        if snap.get("prevXml").and_then(Value::as_str).is_none() {
            if let Some(tp) = snap.get("taskPath").and_then(Value::as_str) {
                if let Some(xml) =
                    crate::core::startup::try_export_existing_task_xml(tp, Some(ctx.elevated))
                {
                    snap["existed"] = json!(true);
                    snap["prevXml"] = json!(xml);
                }
            }
        }
        Ok(snap)
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let name = validate_safe_name(
            input
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("请输入任务名称".into()))?,
            64,
        )?;
        let kind = ScheduledActionKind::from_str_checked(
            input
                .get("actionKind")
                .and_then(Value::as_str)
                .unwrap_or(""),
        )
        .ok_or_else(|| AppError::InvalidInput("不支持的定时动作".into()))?;
        let trigger_kind = input
            .get("triggerKind")
            .and_then(Value::as_str)
            .unwrap_or("daily");
        let time_hhmm = input
            .get("timeHhmm")
            .and_then(Value::as_str)
            .unwrap_or("23:30");
        let date_ymd = input.get("dateYmd").and_then(Value::as_str);
        let days_of_week: Vec<String> = input
            .get("daysOfWeek")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let wake_to_run = input
            .get("wakeToRun")
            .and_then(Value::as_bool)
            .unwrap_or(kind == ScheduledActionKind::WakeOnly);
        let idle_mins = input
            .get("idleMins")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .min(240) as u32;
        let guard_procs: Vec<String> = input
            .get("guardProcs")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let defer_mins = input
            .get("deferMins")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .min(240) as u32;
        let force = input.get("force").and_then(Value::as_bool).unwrap_or(false);

        let exe_path = crate::quietshift::entry()
            .map_err(|e| AppError::System(format!("无法获取自身路径: {e}")))?
            .to_string_lossy()
            .into_owned();

        let xml = build_managed_task_xml(
            &name,
            kind,
            trigger_kind,
            time_hhmm,
            date_ymd,
            &days_of_week,
            wake_to_run,
            idle_mins,
            &guard_procs,
            defer_mins,
            force,
            &exe_path,
        )?;
        let full_path = format!("{MANAGED_FOLDER}{name}");
        ctx.elevated.execute(ElevatedCommand::ScheduledTaskOp {
            op: "register_xml".into(),
            task_path: full_path.clone(),
            xml_content: Some(xml),
        })?;
        Ok((
            format!("已创建定时任务「{name}」（{} · {time_hhmm}）", kind.label()),
            json!({ "taskPath": full_path, "actionKind": kind.as_str(), "timeHhmm": time_hhmm, "wakeToRun": wake_to_run }),
            true,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let tp = snapshot
            .get("taskPath")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 taskPath".into()))?;
        let existed = snapshot
            .get("existed")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if existed {
            if let Some(prev_xml) = snapshot.get("prevXml").and_then(Value::as_str) {
                ctx.elevated.execute(ElevatedCommand::ScheduledTaskOp {
                    op: "register_xml".into(),
                    task_path: tp.into(),
                    xml_content: Some(prev_xml.to_string()),
                })?;
                return Ok((
                    format!("已还原原有定时任务 {tp}"),
                    json!({ "restored": tp }),
                    true,
                ));
            }
        }
        ctx.elevated.execute(ElevatedCommand::ScheduledTaskOp {
            op: "delete".into(),
            task_path: tp.into(),
            xml_content: None,
        })?;
        Ok((
            format!("已撤销并删除定时任务 {tp}"),
            json!({ "deleted": tp }),
            true,
        ))
    }
}

pub struct ScheduleTaskToggleAction;

impl ActionHandler for ScheduleTaskToggleAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "schedule.task.toggle".into(),
            module: "schedule".into(),
            title: "启用 / 禁用托管定时任务".into(),
            description: "切换 \\PCControl\\ 下定时任务的启用状态".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let name = validate_safe_name(
            input
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少 name".into()))?,
            64,
        )?;
        let enabled = input
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled".into()))?;
        let full_path = format!("{MANAGED_FOLDER}{name}");
        let prev_enabled = crate::core::startup::query_scheduled_task_enabled(
            &full_path,
            Some(ctx.elevated),
        )
        .unwrap_or(!enabled);
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: format!("{}定时任务：{name}", if enabled { "启用" } else { "禁用" }),
            summary: format!("{}「{name}」", if enabled { "启用" } else { "禁用" }),
            requires_elevation: true,
            risk: RiskLevel::Elevated,
            before: json!({ "name": name, "taskPath": full_path, "enabled": prev_enabled }),
            after: json!({ "name": name, "taskPath": full_path, "enabled": enabled }),
            changed: prev_enabled != enabled,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let name = validate_safe_name(
            input
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少 name".into()))?,
            64,
        )?;
        let enabled = input
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::InvalidInput("缺少 enabled".into()))?;
        let full_path = format!("{MANAGED_FOLDER}{name}");
        ctx.elevated.execute(ElevatedCommand::ScheduledTaskOp {
            op: if enabled { "enable" } else { "disable" }.into(),
            task_path: full_path.clone(),
            xml_content: None,
        })?;
        Ok((
            format!("已{}定时任务「{name}」", if enabled { "启用" } else { "禁用" }),
            json!({ "taskPath": full_path, "enabled": enabled }),
            true,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let tp = snapshot
            .get("taskPath")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::RollbackUnavailable("缺少 taskPath".into()))?;
        let prev = snapshot
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        ctx.elevated.execute(ElevatedCommand::ScheduledTaskOp {
            op: if prev { "enable" } else { "disable" }.into(),
            task_path: tp.into(),
            xml_content: None,
        })?;
        Ok((
            format!("已恢复定时任务 {tp} 为{}", if prev { "启用" } else { "禁用" }),
            json!({ "taskPath": tp, "enabled": prev }),
            true,
        ))
    }
}

pub struct ScheduleTaskDeleteAction;

impl ActionHandler for ScheduleTaskDeleteAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "schedule.task.delete".into(),
            module: "schedule".into(),
            title: "删除托管定时任务（XML 快照备份）".into(),
            description: "删除前导出完整 XML 存入 SQLite 快照，可一键还原".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let name = validate_safe_name(
            input
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少 name".into()))?,
            64,
        )?;
        let full_path = format!("{MANAGED_FOLDER}{name}");
        let xml = crate::core::startup::try_export_existing_task_xml(&full_path, None);
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: format!("删除定时任务：{name}"),
            summary: format!("删除 \\PCControl\\{name}"),
            requires_elevation: true,
            risk: RiskLevel::Elevated,
            before: json!({ "name": name, "taskPath": full_path, "xml": xml }),
            after: json!({ "deleted": true, "taskPath": full_path }),
            changed: true,
        })
    }

    fn capture_snapshot(
        &self,
        _input: &Value,
        preview: &ActionPreview,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<Value> {
        let mut snap = preview.before.clone();
        if snap.get("xml").and_then(Value::as_str).is_none() {
            let tp = snap
                .get("taskPath")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少 taskPath".into()))?;
            let xml = crate::core::startup::export_scheduled_task_xml(tp, ctx.elevated)?;
            snap["xml"] = json!(xml);
        }
        Ok(snap)
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let name = validate_safe_name(
            input
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少 name".into()))?,
            64,
        )?;
        let full_path = format!("{MANAGED_FOLDER}{name}");
        // Also export XML with elevation if needed? Note before snapshot already tried; delete safely:
        ctx.elevated.execute(ElevatedCommand::ScheduledTaskOp {
            op: "delete".into(),
            task_path: full_path.clone(),
            xml_content: None,
        })?;
        Ok((
            format!("已删除定时任务「{name}」"),
            json!({ "deleted": true, "taskPath": full_path }),
            true,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let tp = snapshot
            .get("taskPath")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::RollbackUnavailable("快照缺少 taskPath".into()))?;
        let xml = snapshot
            .get("xml")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::RollbackUnavailable("快照中未包含任务 XML".into()))?;
        ctx.elevated.execute(ElevatedCommand::ScheduledTaskOp {
            op: "register_xml".into(),
            task_path: tp.into(),
            xml_content: Some(xml.into()),
        })?;
        Ok((
            format!("已从 XML 快照还原定时任务 {tp}"),
            json!({ "restored": tp }),
            true,
        ))
    }
}

pub struct ScheduleTaskRunNowAction;

impl ActionHandler for ScheduleTaskRunNowAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "schedule.task.run_now".into(),
            module: "schedule".into(),
            title: "立即触发托管定时任务".into(),
            description: "手动立即执行一次 \\PCControl\\ 下的定时任务".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let name = validate_safe_name(
            input
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少 name".into()))?,
            64,
        )?;
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: format!("立即运行：{name}"),
            summary: format!("手动触发 \\PCControl\\{name}"),
            requires_elevation: true,
            risk: RiskLevel::Elevated,
            before: json!({}),
            after: json!({ "name": name }),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let name = validate_safe_name(
            input
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少 name".into()))?,
            64,
        )?;
        let full_path = format!("{MANAGED_FOLDER}{name}");
        ctx.elevated.execute(ElevatedCommand::ScheduledTaskOp {
            op: "run".into(),
            task_path: full_path.clone(),
            xml_content: None,
        })?;
        Ok((
            format!("已触发定时任务「{name}」"),
            json!({ "triggered": full_path }),
            true,
        ))
    }
}

pub struct CreateRestorePointAction;

impl ActionHandler for CreateRestorePointAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "system.restore_point.create".into(),
            module: "audit".into(),
            title: "创建 Windows 系统还原点".into(),
            description: "在做大批量系统配置改动前，创建系统级卷影还原点".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({}))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let desc = input
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("WinDeck Manual Checkpoint")
            .trim();
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("创建系统还原点「{desc}」"),
            requires_elevation: true,
            risk: RiskLevel::Elevated,
            before: json!({}),
            after: json!({ "description": desc }),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let desc = input
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("WinDeck Checkpoint")
            .trim()
            .to_string();
        let res = ctx
            .elevated
            .execute(ElevatedCommand::CreateRestorePoint { description: desc.clone() })?;
        Ok((format!("已创建 Windows 系统还原点「{desc}」"), res, true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_task_xml_generates_wake_and_guard() {
        let xml = build_managed_task_xml(
            "NightSleep",
            ScheduledActionKind::Hibernate,
            "weekdays",
            "01:30",
            None,
            &[],
            false,
            15,
            &["qbittorrent.exe".into(), "blender.exe".into()],
            30,
            false,
            r"C:\Tools\pc-control.exe",
        )
        .unwrap();
        assert!(xml.contains("<Monday />"));
        assert!(xml.contains("<RunOnlyIfIdle>true</RunOnlyIfIdle>"));
        assert!(xml.contains("<Duration>PT15M</Duration>"));
        assert!(xml.contains("qbittorrent.exe,blender.exe"));
        assert!(xml.contains("--defer-mins 30"));
    }

    #[test]
    fn wake_only_forces_wake_to_run_true() {
        let xml = build_managed_task_xml(
            "MorningWake",
            ScheduledActionKind::WakeOnly,
            "daily",
            "08:00",
            None,
            &[],
            false,
            0,
            &[],
            0,
            false,
            r"C:\Tools\pc-control.exe",
        )
        .unwrap();
        assert!(xml.contains("<WakeToRun>true</WakeToRun>"));
        assert!(xml.contains("<RunOnlyIfIdle>false</RunOnlyIfIdle>"));
    }

    #[test]
    fn time_and_date_validation() {
        assert_eq!(validate_hhmm("08:05").unwrap(), (8, 5));
        assert!(validate_hhmm("24:00").is_err());
        assert!(validate_hhmm("bad").is_err());
        assert!(validate_date_ymd("2026-12-08").is_ok());
        assert!(validate_date_ymd("2026-13-01").is_err());
        // Real calendar validation (reject invalid dates like Feb 31, non-leap Feb 29, Apr 31)
        assert!(validate_date_ymd("2026-02-31").is_err());
        assert!(validate_date_ymd("2025-02-29").is_err());
        assert!(validate_date_ymd("2026-04-31").is_err());
        assert!(validate_date_ymd("2024-02-29").is_ok());
        assert!(validate_date_ymd("2028-02-29").is_ok());
    }

    #[test]
    fn display_off_task_uses_interactive_token_not_system() {
        let xml = build_managed_task_xml(
            "NightScreenOff",
            ScheduledActionKind::DisplayOff,
            "daily",
            "23:00",
            None,
            &[],
            false,
            0,
            &[],
            0,
            false,
            r"C:\Tools\windeck.exe",
        )
        .unwrap();
        assert!(xml.contains("<LogonType>InteractiveToken</LogonType>"));
        assert!(!xml.contains("<UserId>S-1-5-18</UserId>"));
    }

    #[test]
    fn guard_defer_extends_execution_time_limit_and_sanitizes_trailing_backslash() {
        let xml = build_managed_task_xml(
            "GuardShutdown",
            ScheduledActionKind::Shutdown,
            "daily",
            "02:00",
            None,
            &[],
            false,
            0,
            &[r"blender.exe\".into()],
            45,
            false,
            r"C:\Tools\windeck.exe",
        )
        .unwrap();
        assert!(xml.contains("<ExecutionTimeLimit>PT50M</ExecutionTimeLimit>"));
        assert!(!xml.contains(r#"blender.exe\""#));
        assert!(xml.contains("blender.exe"));
    }
}
