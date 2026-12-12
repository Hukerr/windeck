use serde_json::{json, Value};

use crate::core::actions::{ActionHandler, ExecutionContext};
use crate::core::error::{AppError, AppResult};
use crate::core::system_info;
use crate::core::types::{ActionPreview, ActionSpec, ElevatedCommand, KeepAwakeMode, RiskLevel};

/// Real Win32 `SetThreadExecutionState` temporary awake control executed on a dedicated
/// singleton worker thread (`windeck-keep-awake`) so wake locks stay pinned across Tokio tasks
/// and are reliably released on `Off`, rollback, or graceful app exit.
pub struct KeepAwakeSetAction;

impl KeepAwakeSetAction {
    fn parse_mode(input: &Value) -> AppResult<KeepAwakeMode> {
        let raw = input
            .get("mode")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少 mode 字段 (off | system_only | system_and_display)".into()))?;
        KeepAwakeMode::from_str_checked(raw)
            .ok_or_else(|| AppError::InvalidInput(format!("不支持的防休眠模式: {raw}")))
    }

    fn mode_label(mode: KeepAwakeMode) -> &'static str {
        match mode {
            KeepAwakeMode::Off => "关闭（遵循系统电源超时）",
            KeepAwakeMode::SystemOnly => "保持系统唤醒（允许熄屏）",
            KeepAwakeMode::SystemAndDisplay => "保持系统与屏幕常亮",
        }
    }
}

impl ActionHandler for KeepAwakeSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "power.keep_awake.set".to_string(),
            module: "power".to_string(),
            title: "设置临时防休眠（咖啡因模式）".to_string(),
            description: "通过 Win32 SetThreadExecutionState 临时阻止系统睡眠或熄屏，不改写电源方案".to_string(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        let mode = *ctx.keep_awake.read();
        Ok(json!({ "mode": mode.as_str() }))
    }

    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let target = Self::parse_mode(input)?;
        let current = *ctx.keep_awake.read();
        let spec = self.spec();
        Ok(ActionPreview {
            action_id: spec.id,
            title: spec.title,
            summary: format!("{} -> {}", Self::mode_label(current), Self::mode_label(target)),
            requires_elevation: spec.requires_elevation,
            risk: spec.risk,
            before: json!({ "mode": current.as_str() }),
            after: json!({ "mode": target.as_str() }),
            changed: current != target,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let target = Self::parse_mode(input)?;
        let current = *ctx.keep_awake.read();
        system_info::apply_keep_awake(target)?;
        *ctx.keep_awake.write() = target;
        let summary = format!("{} -> {}", Self::mode_label(current), Self::mode_label(target));
        Ok((summary, json!({ "mode": target.as_str() }), false))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let prev = Self::parse_mode(snapshot)?;
        system_info::apply_keep_awake(prev)?;
        *ctx.keep_awake.write() = prev;
        Ok((
            format!("已回滚防休眠状态为：{}", Self::mode_label(prev)),
            json!({ "mode": prev.as_str() }),
            false,
        ))
    }
}

/// Zero-risk local SQLite sandbox action for verifying read -> diff -> backup -> apply -> rollback.
pub struct SandboxNoteSetAction;

impl SandboxNoteSetAction {
    fn parse_note(input: &Value) -> AppResult<String> {
        let note = input
            .get("note")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::InvalidInput("缺少 note 字符串字段".into()))?
            .trim()
            .to_string();
        if note.is_empty() {
            return Err(AppError::InvalidInput("沙盒备注不能为空".into()));
        }
        if note.chars().count() > 160 {
            return Err(AppError::InvalidInput("沙盒备注不能超过 160 字".into()));
        }
        Ok(note)
    }
}

impl ActionHandler for SandboxNoteSetAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "audit.sandbox_note.set".to_string(),
            module: "audit".to_string(),
            title: "沙盒快照演练（修改本地测试值）".to_string(),
            description: "不改动任何 Windows 系统设置，用于安全验证预览、审计日志、快照落盘与一键回滚链路".to_string(),
            risk: RiskLevel::Safe,
            requires_elevation: false,
            reversible: true,
        }
    }

    fn read_state(&self, ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        let note = ctx.store.get_sandbox_note()?;
        Ok(json!({ "note": note }))
    }

    fn preview(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let next = Self::parse_note(input)?;
        let prev = ctx.store.get_sandbox_note()?;
        let spec = self.spec();
        Ok(ActionPreview {
            action_id: spec.id,
            title: spec.title,
            summary: format!("「{prev}」->「{next}」"),
            requires_elevation: spec.requires_elevation,
            risk: spec.risk,
            before: json!({ "note": prev }),
            after: json!({ "note": next }),
            changed: prev != next,
        })
    }

    fn apply(&self, input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let next = Self::parse_note(input)?;
        let prev = ctx.store.get_sandbox_note()?;
        ctx.store.set_sandbox_note(&next)?;
        Ok((
            format!("「{prev}」->「{next}」"),
            json!({ "note": next }),
            false,
        ))
    }

    fn rollback(
        &self,
        snapshot: &Value,
        ctx: &ExecutionContext<'_>,
    ) -> AppResult<(String, Value, bool)> {
        let prev = Self::parse_note(snapshot)?;
        ctx.store.set_sandbox_note(&prev)?;
        Ok((
            format!("已恢复沙盒测试值为「{prev}」"),
            json!({ "note": prev }),
            false,
        ))
    }
}

/// Read-only elevated handshake test verifying UAC + Named Pipe + token auth + short-lived window.
pub struct ElevationPingAction;

impl ActionHandler for ElevationPingAction {
    fn spec(&self) -> ActionSpec {
        ActionSpec {
            id: "system.elevation.ping".to_string(),
            module: "audit".to_string(),
            title: "验证按需提权通道（只读 Ping）".to_string(),
            description: "通过 UAC 拉起或复用短时提权 Worker，经受保护命名管道校验管理员令牌，不修改任何系统设置".to_string(),
            risk: RiskLevel::Elevated,
            requires_elevation: true,
            reversible: false,
        }
    }

    fn read_state(&self, _ctx: &ExecutionContext<'_>) -> AppResult<Value> {
        Ok(json!({
            "mainProcessElevated": system_info::is_current_process_elevated(),
            "mainPid": std::process::id()
        }))
    }

    fn preview(&self, _input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<ActionPreview> {
        let spec = self.spec();
        let before = self.read_state(ctx)?;
        Ok(ActionPreview {
            action_id: spec.id,
            title: spec.title,
            summary: "只读握手：若当前无活跃授权窗，将弹出一次 UAC 确认".to_string(),
            requires_elevation: true,
            risk: spec.risk,
            before,
            after: json!({ "workerElevated": true, "readOnly": true }),
            changed: true,
        })
    }

    fn apply(&self, _input: &Value, ctx: &ExecutionContext<'_>) -> AppResult<(String, Value, bool)> {
        let res = ctx.elevated.execute(ElevatedCommand::Ping)?;
        let pid = res.get("pid").and_then(Value::as_u64).unwrap_or(0);
        let elev = res.get("isElevated").and_then(Value::as_bool).unwrap_or(false);
        let summary = format!("提权 Worker (PID {pid}) 校验通过，管理员令牌={elev}");
        Ok((summary, res, true))
    }
}
