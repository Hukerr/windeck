pub mod client;
pub mod protocol;
pub mod worker;

use serde_json::{json, Value};

use crate::core::error::{AppError, AppResult};
use crate::core::network;
use crate::core::power;
use crate::core::schedule;
use crate::core::security;
use crate::core::services;
use crate::core::startup;
use crate::core::system_info;
use crate::core::tweaks;
use crate::core::types::{ElevatedCommand, RegHive};
use crate::core::win_util::hex_to_bytes;

/// Executes a strictly whitelisted elevated command with defense-in-depth validation.
/// Called either inside `--elevated-worker` or directly if the host process is already elevated.
pub fn dispatch_elevated_command(cmd: ElevatedCommand) -> AppResult<Value> {
    match cmd {
        ElevatedCommand::Streaming { job } => crate::streaming::maintenance::dispatch(job),
        ElevatedCommand::Ping => Ok(json!({
            "pid": std::process::id(),
            "isElevated": system_info::is_current_process_elevated(),
            "workingSetBytes": system_info::self_working_set_bytes(),
            "username": std::env::var("USERNAME").unwrap_or_else(|_| "unknown".into()),
            "timestamp": chrono::Utc::now().to_rfc3339(),
        })),

        ElevatedCommand::SetHklmStartupApproved {
            subkey,
            value_name,
            bytes_hex,
        } => {
            if !startup::is_allowed_approved_subkey(&subkey) {
                return Err(AppError::InvalidInput("禁止写入非 StartupApproved 注册表键".into()));
            }
            if value_name.trim().is_empty() || value_name.len() > 260 {
                return Err(AppError::InvalidInput("非法启动项值名".into()));
            }
            #[cfg(windows)]
            {
                use crate::core::win_util::reg;
                match bytes_hex {
                    Some(hex) => {
                        let data = hex_to_bytes(&hex)?;
                        if data.len() > 64 {
                            return Err(AppError::InvalidInput("StartupApproved 字节过长".into()));
                        }
                        reg::write_binary(RegHive::Hklm, &subkey, &value_name, &data, false)?;
                    }
                    None => {
                        reg::delete_value(RegHive::Hklm, &subkey, &value_name, false)?;
                    }
                }
                Ok(json!({ "ok": true, "valueName": value_name }))
            }
            #[cfg(not(windows))]
            Err(AppError::System("仅支持 Windows".into()))
        }

        ElevatedCommand::SetHklmRunValue {
            subkey,
            wow64_32,
            value_name,
            value,
            is_expand_sz,
        } => {
            if !startup::is_allowed_run_subkey(&subkey) {
                return Err(AppError::InvalidInput("禁止写入非 Run/RunOnce 注册表键".into()));
            }
            if value_name.trim().is_empty() || value_name.len() > 260 {
                return Err(AppError::InvalidInput("非法启动项值名".into()));
            }
            #[cfg(windows)]
            {
                use crate::core::win_util::reg;
                match value {
                    Some(v) => {
                        reg::write_string(RegHive::Hklm, &subkey, &value_name, &v, is_expand_sz, wow64_32)?;
                    }
                    None => {
                        reg::delete_value(RegHive::Hklm, &subkey, &value_name, wow64_32)?;
                    }
                }
                Ok(json!({ "ok": true, "valueName": value_name }))
            }
            #[cfg(not(windows))]
            Err(AppError::System("仅支持 Windows".into()))
        }

        ElevatedCommand::ManageCommonStartupFile {
            file_name,
            restore_bytes_hex,
        } => {
            let clean = startup::validate_single_filename(&file_name)?;
            let dir = startup::common_startup_dir()
                .ok_or_else(|| AppError::System("无法定位公共启动目录".into()))?;
            let target = dir.join(&clean);
            match restore_bytes_hex {
                Some(hex) => {
                    let bytes = hex_to_bytes(&hex)?;
                    if bytes.len() > 2 * 1024 * 1024 {
                        return Err(AppError::InvalidInput("还原文件超过 2MB 限制".into()));
                    }
                    std::fs::write(&target, bytes)
                        .map_err(|e| AppError::System(format!("还原公共启动文件失败: {e}")))?;
                    Ok(json!({ "restored": clean }))
                }
                None => {
                    std::fs::remove_file(&target)
                        .map_err(|e| AppError::System(format!("删除公共启动文件失败: {e}")))?;
                    Ok(json!({ "deleted": clean }))
                }
            }
        }

        ElevatedCommand::ScheduledTaskOp {
            op,
            task_path,
            xml_content,
        } => startup::execute_schtasks_op(&op, &task_path, xml_content.as_deref()),

        ElevatedCommand::SetHibernate { enabled, mode } => {
            power::set_hibernate_direct(enabled, mode.as_deref())
        }

        ElevatedCommand::SetFastStartup { enabled } => power::set_fast_startup_direct(enabled),

        ElevatedCommand::SetDeviceWake {
            device_name,
            enabled,
        } => power::set_device_wake_direct(&device_name, enabled),

        ElevatedCommand::SetPowerAcValue {
            scheme_guid,
            subgroup_guid,
            setting_guid,
            value,
        } => {
            power::write_ac_setting_direct(&scheme_guid, &subgroup_guid, &setting_guid, value)?;
            Ok(json!({ "ok": true, "value": value }))
        }

        ElevatedCommand::PowerSchemeOp { op, guid } => power::power_scheme_op_direct(&op, &guid),

        ElevatedCommand::QueryPowerRequests => {
            let output = power::query_power_requests_direct()?;
            Ok(json!({ "output": output }))
        }

        ElevatedCommand::ShutdownOp {
            mode,
            delay_secs,
            force,
        } => schedule::execute_shutdown_op(&mode, delay_secs, force),

        ElevatedCommand::CreateRestorePoint { description } => {
            schedule::create_restore_point_direct(&description)
        }

        ElevatedCommand::ServiceOp {
            name,
            op,
            start_mode,
        } => services::service_op_direct(&name, &op, start_mode.as_deref()),

        ElevatedCommand::NetAdapterToggle { name, enabled } => {
            network::net_adapter_toggle_direct(&name, enabled)
        }

        ElevatedCommand::NetDnsSet {
            interface_alias,
            mode,
            servers,
        } => network::net_dns_set_direct(&interface_alias, &mode, &servers),

        ElevatedCommand::NetHostsWrite { content } => network::net_hosts_write_direct(&content),

        ElevatedCommand::KillProcess { pid } => network::kill_process_direct(pid),

        ElevatedCommand::SetRdpEnabled { enabled } => network::set_rdp_enabled_direct(enabled),

        ElevatedCommand::FirewallQuickRule {
            name,
            port,
            protocol,
            action,
        } => network::firewall_quick_rule_direct(&name, port, &protocol, &action),

        ElevatedCommand::SetNicWolProperty {
            interface_alias,
            keyword,
            value,
        } => network::set_nic_wol_property_direct(&interface_alias, &keyword, &value),

        ElevatedCommand::SetSystemPath { value } => tweaks::set_system_path_direct(&value),

        ElevatedCommand::CleanStorageTarget { target, reviewed_path } => {
            tweaks::clean_storage_target_direct(&target, &reviewed_path)
        }

        ElevatedCommand::QueryDefender => Ok(serde_json::to_value(security::read_defender_info(true))?),
        ElevatedCommand::SetSecurityPolicy { key, value } => {
            security::set_security_policy_direct(&key, &value)
        }

        ElevatedCommand::SetSystemEnvVar {
            name,
            value,
            is_expand_sz,
        } => crate::core::tweaks_extra::set_system_env_var_direct(
            &name,
            value.as_deref(),
            is_expand_sz,
        ),

        ElevatedCommand::ContextMenuOp {
            subkey,
            enabled,
            extended,
        } => crate::core::context_menu::set_hklm_context_menu_direct(&subkey, enabled, extended),

        ElevatedCommand::ContextMenuBlockClsid { clsid, blocked } => {
            crate::core::context_menu::set_hklm_clsid_blocked_direct(&clsid, blocked)
        }

        ElevatedCommand::ContextMenuShellNewOp { subkey, enabled } => {
            crate::core::context_menu::set_hklm_shellnew_direct(&subkey, enabled)
        }

        ElevatedCommand::SetProcessEcoQos { pid, enabled } => {
            crate::core::ecoqos::set_process_ecoqos_direct(pid, enabled)?;
            Ok(json!({ "pid": pid, "enabled": enabled }))
        }

        ElevatedCommand::TimeSyncOp { op, server } => {
            crate::core::timesync::time_sync_op_direct(&op, server.as_deref())
        }

        ElevatedCommand::NetworkRepairOp { op } => {
            crate::core::network_extra::network_repair_direct(&op)
        }

        ElevatedCommand::DriverStoreDelete { published_name } => {
            crate::core::software::delete_driver_store_direct(&published_name)
        }

        ElevatedCommand::WindowsFeatureToggle {
            feature_name,
            enable,
        } => crate::core::software::toggle_windows_feature_direct(&feature_name, enable),

        ElevatedCommand::WingetOp { op, package_id } => {
            crate::core::software::winget_op_direct(&op, &package_id)
        }

        ElevatedCommand::DiskTrim { drive_letter } => {
            crate::core::hardware::disk_trim_direct(&drive_letter)
        }

        ElevatedCommand::PurgeStandbyMemory => {
            crate::core::hardware::purge_standby_memory_direct()
        }

        ElevatedCommand::CertDisallowedOp {
            op,
            thumbprint,
            cert_base64,
        } => crate::core::security_extra::cert_disallowed_op_direct(
            &op,
            thumbprint.as_deref(),
            cert_base64.as_deref(),
            "machine",
        ),

        ElevatedCommand::SystemRepairOp { op } => {
            if op == "icon_cache_rebuild" {
                return Err(AppError::InvalidInput(
                    "图标缓存重建必须在当前用户会话中非提权执行，禁止在提权 Worker 中启动高权限资源管理器"
                        .into(),
                ));
            }
            crate::core::sys_repair::system_repair_direct(&op)
        }

        ElevatedCommand::UwpRemove {
            package_full_name,
            all_users,
        } => crate::core::software_extra::remove_uwp_direct(&package_full_name, all_users),

        ElevatedCommand::DriverStoreExport { dest_dir } => {
            crate::core::software_extra::export_drivers_direct(&dest_dir)
        }

        ElevatedCommand::SetSystemTweak { key, value } => {
            crate::core::tweaks::set_system_tweak_direct(&key, &value)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elevated_dispatch_rejects_icon_cache_rebuild() {
        let res = dispatch_elevated_command(ElevatedCommand::SystemRepairOp {
            op: "icon_cache_rebuild".into(),
        });
        assert!(matches!(res, Err(AppError::InvalidInput(_))));
    }
}
