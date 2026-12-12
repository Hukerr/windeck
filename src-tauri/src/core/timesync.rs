use std::net::{ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chrono::Local;
use serde_json::{json, Value};

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::types::{
    ActionPreview, ActionSpec, ElevatedCommand, NtpPresetServer, NtpProbeResult, RegHive,
    RiskLevel, TimeSyncSnapshot,
};
use crate::core::win_util::{self, reg};

const W32TIME_PARAMS_KEY: &str = r"SYSTEM\CurrentControlSet\Services\W32Time\Parameters";
const NTP_UNIX_DELTA: u64 = 2_208_988_800;

pub fn preset_servers() -> Vec<NtpPresetServer> {
    vec![
        NtpPresetServer {
            host: "ntp.aliyun.com".into(),
            label: "阿里云 NTP（推荐）".into(),
            desc: "国内多线 BGP 加速，延迟通常最低、同步最稳".into(),
        },
        NtpPresetServer {
            host: "ntp.tencent.com".into(),
            label: "腾讯云 NTP".into(),
            desc: "国内高速节点，适合日常办公与游戏校时".into(),
        },
        NtpPresetServer {
            host: "ntp.ntsc.ac.cn".into(),
            label: "国家授时中心".into(),
            desc: "中科院官方权威北京时间授时源".into(),
        },
        NtpPresetServer {
            host: "time.windows.com".into(),
            label: "Windows 官方默认".into(),
            desc: "微软自带时间源，国内偶尔延迟较高或超时".into(),
        },
        NtpPresetServer {
            host: "time.cloudflare.com".into(),
            label: "Cloudflare NTP".into(),
            desc: "全球 Anycast 节点，适合有海外网络环境时使用".into(),
        },
        NtpPresetServer {
            host: "time.apple.com".into(),
            label: "Apple NTP".into(),
            desc: "苹果全球时间源，精度高、较稳定".into(),
        },
    ]
}

pub fn validate_ntp_host(host: &str) -> AppResult<String> {
    let clean = host
        .trim()
        .split(',')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if clean.is_empty() || clean.len() > 128 {
        return Err(AppError::InvalidInput("NTP 服务器地址不能为空且不超过 128 字符".into()));
    }
    if !clean
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
        || clean.starts_with('-')
        || clean.starts_with('.')
        || clean.ends_with('.')
    {
        return Err(AppError::InvalidInput(format!(
            "NTP 服务器地址包含非法字符: {host}"
        )));
    }
    Ok(clean)
}

fn read_current_ntp_server_raw() -> String {
    reg::read_string(RegHive::Hklm, W32TIME_PARAMS_KEY, "NtpServer", false)
        .map(|(v, _)| v.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "time.windows.com,0x9".into())
}

fn read_current_ntp_server() -> String {
    read_current_ntp_server_raw()
        .split_whitespace()
        .next()
        .unwrap_or("time.windows.com")
        .split(',')
        .next()
        .unwrap_or("time.windows.com")
        .trim()
        .to_string()
}

fn read_w32time_sync_type() -> String {
    reg::read_string(RegHive::Hklm, W32TIME_PARAMS_KEY, "Type", false)
        .map(|(v, _)| v.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "NTP".into())
}

fn is_domain_nt5ds() -> bool {
    read_w32time_sync_type().eq_ignore_ascii_case("NT5DS")
}

fn set_w32time_start_mode(mode: &str) -> AppResult<()> {
    let sc_arg = match mode {
        "auto" => "auto",
        "delayed" => "delayed-auto",
        "manual" | "demand" => "demand",
        "disabled" => "disabled",
        _ => "demand",
    };
    let out = win_util::run_hidden_oem("sc.exe", &["config", "w32time", "start=", sc_arg])?;
    if out.code != 0 {
        return Err(AppError::System(format!(
            "修改 w32time 启动方式失败: {} {}",
            out.stdout.trim(),
            out.stderr.trim()
        )));
    }
    Ok(())
}

fn ensure_w32time_started() -> AppResult<()> {
    let out = win_util::run_hidden_oem("sc.exe", &["start", "w32time"])?;
    // 1056 = service is already running
    if out.code != 0 && !out.stdout.contains("1056") {
        return Err(AppError::System(format!(
            "启动 Windows 时间服务 (w32time) 失败: {} {}",
            out.stdout.trim(),
            out.stderr.trim()
        )));
    }
    for _ in 0..24 {
        if let Ok(Some(st)) = crate::core::services::query_service_state_native("w32time") {
            if st.eq_ignore_ascii_case("running") {
                return Ok(());
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(AppError::System(
        "启动 Windows 时间服务 (w32time) 后未进入运行状态".into(),
    ))
}

fn stop_w32time_and_wait() -> AppResult<()> {
    let out = win_util::run_hidden_oem("sc.exe", &["stop", "w32time"])?;
    // 1062 = service has not been started, 1060 = does not exist
    if out.code != 0 && !out.stdout.contains("1062") && !out.stdout.contains("1060") {
        return Err(AppError::System(format!(
            "停止 w32time 服务失败: {} {}",
            out.stdout.trim(),
            out.stderr.trim()
        )));
    }
    for _ in 0..30 {
        match crate::core::services::query_service_state_native("w32time") {
            Ok(None) => return Ok(()),
            Ok(Some(st)) if st.eq_ignore_ascii_case("stopped") => return Ok(()),
            _ => std::thread::sleep(Duration::from_millis(200)),
        }
    }
    Err(AppError::System("等待 w32time 停止超时".into()))
}

fn register_w32time_with_retry() -> AppResult<()> {
    let mut last_err = String::new();
    for attempt in 0..5 {
        let reg_out = win_util::run_hidden_oem("w32tm.exe", &["/register"])?;
        if reg_out.code == 0 {
            return Ok(());
        }
        let combined = format!("{} {}", reg_out.stdout.trim(), reg_out.stderr.trim());
        last_err = combined.clone();
        // 1072 = ERROR_SERVICE_MARKED_FOR_DELETE (0x430) — retry with backoff while SCM releases handle
        if combined.contains("1072") || combined.contains("0x80070430") {
            std::thread::sleep(Duration::from_millis(500 * (attempt + 1) as u64));
            continue;
        }
        break;
    }
    Err(AppError::System(format!(
        "重新注册 w32time 服务失败: {last_err}"
    )))
}

pub fn get_timesync_snapshot() -> AppResult<TimeSyncSnapshot> {
    let current_server = read_current_ntp_server();
    let sc_q = win_util::run_hidden_oem("sc.exe", &["query", "w32time"]).ok();
    let service_running = sc_q
        .as_ref()
        .map(|o| o.stdout.contains("RUNNING") || o.stdout.contains("正在运行"))
        .unwrap_or(false);

    let start_dword = reg::read_dword(
        RegHive::Hklm,
        r"SYSTEM\CurrentControlSet\Services\W32Time",
        "Start",
        false,
    );
    let service_start_type = match start_dword {
        Some(2) => "自动".into(),
        Some(3) => "手动".into(),
        Some(4) => "已禁用".into(),
        _ => "未知".into(),
    };

    let raw_status = win_util::run_hidden_oem("w32tm.exe", &["/query", "/status"])
        .map(|o| {
            let s = o.stdout.trim();
            if s.is_empty() {
                o.stderr.trim().to_string()
            } else {
                s.to_string()
            }
        })
        .unwrap_or_else(|_| "无法读取 w32tm 状态".into());

    let status_summary = if !service_running {
        "Windows 时间服务当前未运行（点击「立即校时」或「一键修复」可自动拉起）".into()
    } else {
        raw_status
            .lines()
            .find(|l| {
                l.contains("上次成功")
                    || l.contains("Last Successful Sync")
                    || l.contains("源:")
                    || l.contains("Source:")
            })
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| "时间服务运行正常".into())
    };

    Ok(TimeSyncSnapshot {
        current_server,
        service_running,
        service_start_type,
        local_time_iso: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        status_summary,
        raw_status,
        presets: preset_servers(),
    })
}

/// Pure-Rust RFC 4330 SNTP probe over UDP 123 (no elevated privileges or external tools required).
pub fn probe_single_ntp(host: &str, label: &str) -> NtpProbeResult {
    let clean = match validate_ntp_host(host) {
        Ok(c) => c,
        Err(e) => {
            return NtpProbeResult {
                host: host.to_string(),
                label: label.to_string(),
                reachable: false,
                rtt_ms: None,
                offset_ms: None,
                error: Some(e.to_string()),
            }
        }
    };

    let addr = match (clean.as_str(), 123u16).to_socket_addrs() {
        Ok(mut iter) => match iter.find(|a| a.is_ipv4()).or_else(|| iter.next()) {
            Some(a) => a,
            None => {
                return NtpProbeResult {
                    host: clean,
                    label: label.to_string(),
                    reachable: false,
                    rtt_ms: None,
                    offset_ms: None,
                    error: Some("DNS 解析无结果".into()),
                }
            }
        },
        Err(e) => {
            return NtpProbeResult {
                host: clean,
                label: label.to_string(),
                reachable: false,
                rtt_ms: None,
                offset_ms: None,
                error: Some(format!("DNS 解析失败: {e}")),
            }
        }
    };

    let bind_addr = if addr.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" };
    let sock = match UdpSocket::bind(bind_addr) {
        Ok(s) => s,
        Err(e) => {
            return NtpProbeResult {
                host: clean,
                label: label.to_string(),
                reachable: false,
                rtt_ms: None,
                offset_ms: None,
                error: Some(format!("创建 UDP 套接字失败: {e}")),
            }
        }
    };
    let _ = sock.set_read_timeout(Some(Duration::from_millis(1600)));
    let _ = sock.set_write_timeout(Some(Duration::from_millis(1200)));

    let mut req = [0u8; 48];
    // LI = 0, VN = 4, Mode = 3 (client) => 0x23
    req[0] = 0x23;

    let t1_sys = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let start = Instant::now();
    if let Err(e) = sock.send_to(&req, addr) {
        return NtpProbeResult {
            host: clean,
            label: label.to_string(),
            reachable: false,
            rtt_ms: None,
            offset_ms: None,
            error: Some(format!("发送失败: {e}")),
        };
    }

    let mut resp = [0u8; 48];
    let n = match sock.recv(&mut resp) {
        Ok(n) => n,
        Err(_) => {
            return NtpProbeResult {
                host: clean,
                label: label.to_string(),
                reachable: false,
                rtt_ms: None,
                offset_ms: None,
                error: Some("响应超时".into()),
            }
        }
    };
    let rtt = start.elapsed();
    let t4_sys = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();

    if n < 48 {
        return NtpProbeResult {
            host: clean,
            label: label.to_string(),
            reachable: false,
            rtt_ms: None,
            offset_ms: None,
            error: Some("NTP 响应包不完整".into()),
        };
    }

    let mode = resp[0] & 0x07;
    let stratum = resp[1];
    if mode != 4 || stratum == 0 {
        return NtpProbeResult {
            host: clean,
            label: label.to_string(),
            reachable: false,
            rtt_ms: None,
            offset_ms: None,
            error: Some(if stratum == 0 {
                "NTP 服务器返回 Kiss-o'-Death (Stratum 0) 拒绝服务".into()
            } else {
                format!("NTP 响应模式异常 (mode={mode})")
            }),
        };
    }

    let parse_ntp_ms = |slice: &[u8]| -> Option<i128> {
        let secs = u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]) as u64;
        let frac = u32::from_be_bytes([slice[4], slice[5], slice[6], slice[7]]) as u64;
        if secs < NTP_UNIX_DELTA {
            return None;
        }
        let unix_secs = (secs - NTP_UNIX_DELTA) as i128;
        let ms = ((frac * 1000) >> 32) as i128;
        Some(unix_secs * 1000 + ms)
    };

    let t2 = parse_ntp_ms(&resp[32..40]);
    let t3 = parse_ntp_ms(&resp[40..48]);
    let offset_ms = match (t2, t3) {
        (Some(t2), Some(t3)) => {
            let t1 = t1_sys.as_millis() as i128;
            let t4 = t4_sys.as_millis() as i128;
            // Classic NTP offset: ((t2 - t1) + (t3 - t4)) / 2
            Some((((t2 - t1) + (t3 - t4)) / 2) as i64)
        }
        _ => None,
    };

    NtpProbeResult {
        host: clean,
        label: label.to_string(),
        reachable: true,
        rtt_ms: Some(rtt.as_millis().min(u32::MAX as u128) as u32),
        offset_ms,
        error: None,
    }
}

pub fn probe_ntp_servers(extra_host: Option<&str>) -> Vec<NtpProbeResult> {
    let mut targets: Vec<(String, String)> = preset_servers()
        .into_iter()
        .map(|p| (p.host, p.label))
        .collect();
    if let Some(h) = extra_host.map(str::trim).filter(|s| !s.is_empty()) {
        if !targets.iter().any(|(host, _)| host.eq_ignore_ascii_case(h)) {
            targets.push((h.to_string(), "自定义服务器".into()));
        }
    }

    let handles: Vec<_> = targets
        .into_iter()
        .map(|(host, label)| std::thread::spawn(move || probe_single_ntp(&host, &label)))
        .collect();

    let mut out: Vec<NtpProbeResult> = handles
        .into_iter()
        .filter_map(|h| h.join().ok())
        .collect();
    out.sort_by_key(|r| (if r.reachable { 0u8 } else { 1u8 }, r.rtt_ms.unwrap_or(u32::MAX)));
    out
}

/// Elevated worker direct entrypoint for strictly allowlisted `w32time` operations.
pub fn time_sync_op_direct(op: &str, server: Option<&str>) -> AppResult<Value> {
    match op {
        "set_server" => {
            let host = validate_ntp_host(
                server.ok_or_else(|| AppError::InvalidInput("缺少 NTP 服务器地址".into()))?,
            )?;
            if is_domain_nt5ds() {
                return Err(AppError::InvalidInput(
                    "检测到当前电脑使用域时间同步 (NT5DS)，为避免破坏域控 Kerberos 认证，已拒绝覆盖为手动 NTP 服务器"
                        .into(),
                ));
            }
            let orig_start_mode = crate::core::services::query_service_start_mode_reg("w32time");
            let peer = format!("{host},0x9");

            set_w32time_start_mode("auto")?;
            let step_res: AppResult<Value> = (|| {
                ensure_w32time_started()?;
                let out = win_util::run_hidden_oem(
                    "w32tm.exe",
                    &[
                        "/config",
                        &format!("/manualpeerlist:{peer}"),
                        "/syncfromflags:manual",
                        "/update",
                    ],
                )?;
                if out.code != 0 {
                    return Err(AppError::System(format!(
                        "设置 NTP 服务器失败: {} {}",
                        out.stdout.trim(),
                        out.stderr.trim()
                    )));
                }
                let sync = win_util::run_hidden_oem("w32tm.exe", &["/resync", "/force"])?;
                Ok(json!({
                    "server": host,
                    "synced": sync.code == 0,
                    "detail": sync.stdout.trim()
                }))
            })();

            if let Err(err) = step_res {
                // Compensating rollback of w32time start mode if mid-way failure occurred.
                let _ = set_w32time_start_mode(&orig_start_mode);
                return Err(err);
            }
            step_res
        }
        "restore_snapshot" => {
            let raw_json = server.ok_or_else(|| {
                AppError::InvalidInput("缺少时间同步回滚快照".into())
            })?;
            let snap: Value = serde_json::from_str(raw_json)
                .map_err(|e| AppError::InvalidInput(format!("时间同步快照格式非法: {e}")))?;
            let orig_start_mode = snap
                .get("startMode")
                .and_then(Value::as_str)
                .unwrap_or("manual");
            let sync_type = snap.get("syncType").and_then(Value::as_str).unwrap_or("NTP");
            let raw_peers = snap
                .get("rawNtpServer")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    let h = snap
                        .get("server")
                        .and_then(Value::as_str)
                        .and_then(|s| validate_ntp_host(s).ok())
                        .unwrap_or_else(|| "time.windows.com".into());
                    format!("{h},0x9")
                });
            // Sanitize peer list tokens (validate host portion of each whitespace-separated entry)
            for token in raw_peers.split_whitespace() {
                validate_ntp_host(token)?;
            }

            if orig_start_mode != "disabled" {
                let _ = ensure_w32time_started();
            }
            if sync_type.eq_ignore_ascii_case("NT5DS") {
                let out = win_util::run_hidden_oem(
                    "w32tm.exe",
                    &["/config", "/syncfromflags:domhier", "/update"],
                )?;
                if out.code != 0 {
                    return Err(AppError::System(format!(
                        "还原域时间同步 (NT5DS) 失败: {} {}",
                        out.stdout.trim(),
                        out.stderr.trim()
                    )));
                }
            } else {
                let out = win_util::run_hidden_oem(
                    "w32tm.exe",
                    &[
                        "/config",
                        &format!("/manualpeerlist:{raw_peers}"),
                        "/syncfromflags:manual",
                        "/update",
                    ],
                )?;
                if out.code != 0 {
                    return Err(AppError::System(format!(
                        "还原原 NTP 服务器配置失败: {} {}",
                        out.stdout.trim(),
                        out.stderr.trim()
                    )));
                }
            }
            set_w32time_start_mode(orig_start_mode)?;
            Ok(json!({
                "restored": true,
                "rawNtpServer": raw_peers,
                "syncType": sync_type,
                "startMode": orig_start_mode,
            }))
        }
        "resync" => {
            ensure_w32time_started()?;
            let out = win_util::run_hidden_oem("w32tm.exe", &["/resync", "/force"])?;
            if out.code != 0 {
                return Err(AppError::System(format!(
                    "立即校时失败（可尝试切换国内 NTP 或一键修复）: {} {}",
                    out.stdout.trim(),
                    out.stderr.trim()
                )));
            }
            Ok(json!({ "ok": true, "detail": out.stdout.trim() }))
        }
        "repair" => {
            let domain_mode = is_domain_nt5ds();
            let svc_state = crate::core::services::query_service_state_native("w32time")?;

            // Only register (and if broken, unregister + re-register) when W32Time is actually missing or fails to start.
            if svc_state.is_none() {
                register_w32time_with_retry()?;
            } else {
                // Service exists: ensure start mode is auto and try clean restart without risking /unregister 1072 deletion.
                set_w32time_start_mode("auto")?;
                if ensure_w32time_started().is_err() {
                    stop_w32time_and_wait()?;
                    let unreg = win_util::run_hidden_oem("w32tm.exe", &["/unregister"])?;
                    if unreg.code != 0 {
                        return Err(AppError::System(format!(
                            "w32time 服务损坏且卸载重注册失败: {} {}",
                            unreg.stdout.trim(),
                            unreg.stderr.trim()
                        )));
                    }
                    std::thread::sleep(Duration::from_millis(500));
                    register_w32time_with_retry()?;
                }
            }

            set_w32time_start_mode("auto")?;
            ensure_w32time_started()?;

            let host = server
                .and_then(|s| validate_ntp_host(s).ok())
                .unwrap_or_else(|| "ntp.aliyun.com".into());

            if domain_mode {
                // Preserve Active Directory domain hierarchy sync (NT5DS).
                let cfg_out = win_util::run_hidden_oem(
                    "w32tm.exe",
                    &["/config", "/syncfromflags:domhier", "/update"],
                )?;
                if cfg_out.code != 0 {
                    return Err(AppError::System(format!(
                        "刷新域时间配置失败: {} {}",
                        cfg_out.stdout.trim(),
                        cfg_out.stderr.trim()
                    )));
                }
            } else {
                let cfg_out = win_util::run_hidden_oem(
                    "w32tm.exe",
                    &[
                        "/config",
                        &format!("/manualpeerlist:{host},0x9"),
                        "/syncfromflags:manual",
                        "/update",
                    ],
                )?;
                if cfg_out.code != 0 {
                    return Err(AppError::System(format!(
                        "配置 NTP 服务器失败: {} {}",
                        cfg_out.stdout.trim(),
                        cfg_out.stderr.trim()
                    )));
                }
            }

            let sync = win_util::run_hidden_oem("w32tm.exe", &["/resync", "/force"])?;
            Ok(json!({
                "repaired": true,
                "started": true,
                "synced": sync.code == 0,
                "domainPreserved": domain_mode,
                "server": if domain_mode { "NT5DS (域控)".to_string() } else { host },
                "detail": sync.stdout.trim()
            }))
        }
        "reset_default" => time_sync_op_direct("set_server", Some("time.windows.com")),
        _ => Err(AppError::InvalidInput(format!("不支持的时间同步操作: {op}"))),
    }
}

pub struct NtpSetServerAction;

impl ActionHandler for NtpSetServerAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "schedule.ntp.set_server".into(),
            module: "schedule".into(),
            title: "切换 NTP 时间服务器并校时".into(),
            description: "修改 Windows 时间同步源并立即校对本机时钟，支持一键回滚原服务器".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: true,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({ "server": read_current_ntp_server() }))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let host = validate_ntp_host(
            input
                .get("server")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少 server 参数".into()))?,
        )?;
        let cur = read_current_ntp_server();
        let raw_peers = read_current_ntp_server_raw();
        let sync_type = read_w32time_sync_type();
        let start_mode = crate::core::services::query_service_start_mode_reg("w32time");
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("将时间服务器从 {cur} 切换为 {host} 并立即校时"),
            requires_elevation: true,
            risk: RiskLevel::Elevated,
            before: json!({
                "server": cur,
                "rawNtpServer": raw_peers,
                "syncType": sync_type,
                "startMode": start_mode,
            }),
            after: json!({ "server": host }),
            changed: !cur.eq_ignore_ascii_case(&host),
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let host = validate_ntp_host(
            input
                .get("server")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidInput("缺少 server 参数".into()))?,
        )?;
        let res = ctx.elevated.execute(ElevatedCommand::TimeSyncOp {
            op: "set_server".into(),
            server: Some(host.clone()),
        })?;
        let synced = res.get("synced").and_then(Value::as_bool).unwrap_or(false);
        let msg = if synced {
            format!("已切换时间源为 {host} 并完成校时")
        } else {
            format!("已切换时间源为 {host}（本次同步未立即返回成功，可稍后再点「立即校时」）")
        };
        Ok((msg, json!({ "server": host, "synced": synced }), true))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let prev = snapshot
            .get("server")
            .and_then(Value::as_str)
            .unwrap_or("time.windows.com")
            .to_string();
        if snapshot.get("rawNtpServer").is_some() || snapshot.get("startMode").is_some() {
            let snap_str = serde_json::to_string(snapshot)?;
            ctx.elevated.execute(ElevatedCommand::TimeSyncOp {
                op: "restore_snapshot".into(),
                server: Some(snap_str),
            })?;
        } else {
            ctx.elevated.execute(ElevatedCommand::TimeSyncOp {
                op: "set_server".into(),
                server: Some(prev.clone()),
            })?;
        }
        Ok((
            format!("已回滚时间服务器为 {prev}"),
            snapshot.clone(),
            true,
        ))
    }
}

pub struct NtpSyncNowAction;

impl ActionHandler for NtpSyncNowAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "schedule.ntp.sync_now".into(),
            module: "schedule".into(),
            title: "立即同步系统时间".into(),
            description: "拉起 w32time 并强制向当前 NTP 服务器同步一次本机时间".into(),
            risk: RiskLevel::Safe,
            requires_elevation: true,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({ "server": read_current_ntp_server() }))
    }

    fn preview(&self, _input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let cur = read_current_ntp_server();
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("向 {cur} 发起强制校时"),
            requires_elevation: true,
            risk: RiskLevel::Safe,
            before: json!({ "server": cur }),
            after: json!({ "synced": true }),
            changed: true,
        })
    }

    fn apply(&self, _input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        ctx.elevated.execute(ElevatedCommand::TimeSyncOp {
            op: "resync".into(),
            server: None,
        })?;
        Ok((
            format!("系统时间已同步（当前时间 {}）", Local::now().format("%H:%M:%S")),
            json!({ "syncedAt": Local::now().to_rfc3339() }),
            true,
        ))
    }
}

pub struct NtpRepairAction;

impl ActionHandler for NtpRepairAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "schedule.ntp.repair".into(),
            module: "schedule".into(),
            title: "一键修复 Windows 时间服务".into(),
            description: "重新注册 w32time 服务、设为自动启动并立即校时".into(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({ "server": read_current_ntp_server() }))
    }

    fn preview(&self, input: &Value, _ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let server = input
            .get("server")
            .and_then(Value::as_str)
            .unwrap_or("ntp.aliyun.com");
        Ok(ActionPreview {
            action_id: self.spec().id,
            title: self.spec().title,
            summary: format!("重新注册并启动 w32time 时间服务（使用 {server}）"),
            requires_elevation: true,
            risk: RiskLevel::Elevated,
            before: json!({}),
            after: json!({ "repaired": true, "server": server }),
            changed: true,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let server = input
            .get("server")
            .and_then(Value::as_str)
            .map(str::to_string);
        let res = ctx.elevated.execute(ElevatedCommand::TimeSyncOp {
            op: "repair".into(),
            server,
        })?;
        Ok(("已完成 Windows 时间服务重新注册与启动".into(), res, true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_ntp_hostnames() {
        assert_eq!(validate_ntp_host("ntp.aliyun.com,0x9").unwrap(), "ntp.aliyun.com");
        assert_eq!(validate_ntp_host("  TIME.Windows.COM ").unwrap(), "time.windows.com");
        assert!(validate_ntp_host("").is_err());
        assert!(validate_ntp_host("bad host; calc").is_err());
        assert!(validate_ntp_host("-flag.com").is_err());
    }
}
