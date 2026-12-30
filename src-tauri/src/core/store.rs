use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{Datelike, Duration as ChronoDuration, Local, NaiveDate, Utc};
use parking_lot::Mutex;
use rusqlite::{params, Connection, ErrorCode, OptionalExtension};
use uuid::Uuid;

use crate::core::error::{AppError, AppResult};
use crate::core::types::{
    AppSettings, AuditEntry, DbStats, ProxyTrafficAppStat, ProxyTrafficBucket,
    ProxyTrafficReport, ProxyTrafficSummary, RiskLevel, SceneProfile, SnapshotRecord,
};

#[derive(Debug, Clone, Default)]
pub struct ProxyTrafficAppDelta {
    pub day: String,
    pub app_key: String,
    pub app_name: String,
    pub app_path: String,
    pub proxy_rx: u64,
    pub proxy_tx: u64,
    pub direct_rx: u64,
    pub direct_tx: u64,
    pub lan_rx: u64,
    pub lan_tx: u64,
    pub last_seen_at: String,
}

#[derive(Debug, Clone, Default)]
pub struct ProxyTrafficHourlyDelta {
    pub hour_key: String,
    pub proxy_rx: u64,
    pub proxy_tx: u64,
    pub direct_rx: u64,
    pub direct_tx: u64,
    pub core_rx: u64,
    pub core_tx: u64,
}

const SETTINGS_KEY: &str = "app_settings";
const SANDBOX_NOTE_KEY: &str = "sandbox_note";

pub struct Store {
    conn: Mutex<Connection>,
    path: PathBuf,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> AppResult<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| AppError::Storage(format!("无法创建数据目录: {e}")))?;
        }
        Self::open_with_retry(path, std::thread::sleep)
    }

    fn open_with_retry(path: &Path, mut wait: impl FnMut(Duration)) -> AppResult<Self> {
        // SQLite can fall back to a read-only handle when a file is temporarily
        // unavailable for writing. Retrying SQL on that handle cannot restore access.
        let mut delays = [200, 600].into_iter();
        loop {
            let result =
                Connection::open(path).and_then(|conn| Self::initialize(conn, path.to_path_buf()));
            match result {
                Err(rusqlite::Error::SqliteFailure(err, _)) if err.code == ErrorCode::ReadOnly => {
                    if let Some(ms) = delays.next() {
                        wait(Duration::from_millis(ms));
                        continue;
                    }
                    let code = err.extended_code;
                    return Err(AppError::Storage(format!(
                        "数据库或日志文件只读（SQLITE_READONLY，错误码 {code}）。请检查数据目录的写入权限和文件占用情况。"
                    )));
                }
                other => return other.map_err(Into::into),
            }
        }
    }

    #[cfg(test)]
    pub fn open_in_memory() -> AppResult<Self> {
        Self::initialize(Connection::open_in_memory()?, ":memory:".into()).map_err(Into::into)
    }

    fn initialize(conn: Connection, path: PathBuf) -> rusqlite::Result<Self> {
        let existing_profile: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='kv_store')",
            [],
            |row| row.get(0),
        )?;
        conn.execute_batch(
            r#"
            PRAGMA busy_timeout = 5000;
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA foreign_keys = ON;
            PRAGMA cache_size = -512;
            PRAGMA temp_store = MEMORY;
            PRAGMA mmap_size = 0;

            CREATE TABLE IF NOT EXISTS schema_meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS kv_store (
                key TEXT PRIMARY KEY,
                value_json TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS snapshots (
                id TEXT PRIMARY KEY,
                created_at TEXT NOT NULL,
                module TEXT NOT NULL,
                action_id TEXT NOT NULL,
                title TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                restored_at TEXT
            );

            CREATE TABLE IF NOT EXISTS audit_logs (
                id TEXT PRIMARY KEY,
                timestamp TEXT NOT NULL,
                module TEXT NOT NULL,
                action_id TEXT NOT NULL,
                title TEXT NOT NULL,
                risk TEXT NOT NULL,
                elevated INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL,
                summary TEXT NOT NULL,
                before_json TEXT NOT NULL,
                after_json TEXT NOT NULL,
                snapshot_id TEXT,
                rolled_back INTEGER NOT NULL DEFAULT 0,
                error_message TEXT,
                FOREIGN KEY (snapshot_id) REFERENCES snapshots(id)
            );

            CREATE TABLE IF NOT EXISTS profiles (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                actions_json TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_audit_timestamp ON audit_logs(timestamp DESC);
            CREATE INDEX IF NOT EXISTS idx_audit_module ON audit_logs(module);
            CREATE INDEX IF NOT EXISTS idx_snapshots_created ON snapshots(created_at DESC);

            CREATE TABLE IF NOT EXISTS proxy_traffic_daily (
                day TEXT NOT NULL,
                app_key TEXT NOT NULL,
                app_name TEXT NOT NULL,
                app_path TEXT NOT NULL DEFAULT '',
                proxy_rx INTEGER NOT NULL DEFAULT 0,
                proxy_tx INTEGER NOT NULL DEFAULT 0,
                direct_rx INTEGER NOT NULL DEFAULT 0,
                direct_tx INTEGER NOT NULL DEFAULT 0,
                lan_rx INTEGER NOT NULL DEFAULT 0,
                lan_tx INTEGER NOT NULL DEFAULT 0,
                last_seen_at TEXT NOT NULL,
                PRIMARY KEY (day, app_key)
            );
            CREATE INDEX IF NOT EXISTS idx_proxy_traffic_day ON proxy_traffic_daily(day DESC);

            CREATE TABLE IF NOT EXISTS proxy_traffic_hourly (
                hour_key TEXT NOT NULL PRIMARY KEY,
                proxy_rx INTEGER NOT NULL DEFAULT 0,
                proxy_tx INTEGER NOT NULL DEFAULT 0,
                direct_rx INTEGER NOT NULL DEFAULT 0,
                direct_tx INTEGER NOT NULL DEFAULT 0,
                core_rx INTEGER NOT NULL DEFAULT 0,
                core_tx INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_proxy_traffic_hour ON proxy_traffic_hourly(hour_key DESC);

            CREATE TABLE IF NOT EXISTS codex_checks (
                id INTEGER PRIMARY KEY,
                checked_at INTEGER NOT NULL,
                result TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_codex_checks_time ON codex_checks(checked_at);

            CREATE TABLE IF NOT EXISTS codex_stream_events (
                at INTEGER PRIMARY KEY,
                retries INTEGER NOT NULL,
                fallbacks INTEGER NOT NULL
            );

            INSERT OR IGNORE INTO schema_meta(key, value) VALUES ('schema_version', '1');
            "#,
        )?;
        // Even a user who never opened Settings has an existing preference.
        // Seed only missing rows, so a restart cannot turn 15 minutes into 24 h.
        let seconds = if existing_profile { 24 * 3600 } else { crate::core::types::DEFAULT_UPDATE_SECONDS };
        conn.execute(
            "INSERT OR IGNORE INTO kv_store(key, value_json, updated_at) VALUES (?1, ?2, ?3)",
            params![SETTINGS_KEY, serde_json::json!({"updateCheckIntervalSeconds":seconds}).to_string(), Utc::now().to_rfc3339()],
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
            path,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Gently checkpoints WAL and releases unused SQLite page-cache buffers back to the OS.
    pub fn shrink_memory(&self) {
        let conn = self.conn.lock();
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE); PRAGMA shrink_memory;");
    }

    /// Truncates the WAL file cleanly into the main database (recommended right before full exit).
    pub fn checkpoint_wal(&self) {
        let conn = self.conn.lock();
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    }

    /// Runs a closure inside a single atomic SQLite transaction while holding the store lock.
    pub fn with_transaction<F, T>(&self, f: F) -> AppResult<T>
    where
        F: FnOnce(&rusqlite::Transaction<'_>) -> AppResult<T>,
    {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let res = f(&tx)?;
        tx.commit()?;
        Ok(res)
    }

    pub fn get_kv(&self, key: &str) -> AppResult<Option<String>> {
        let conn = self.conn.lock();
        let val = conn
            .query_row(
                "SELECT value_json FROM kv_store WHERE key = ?1",
                params![key],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        Ok(val)
    }

    pub fn set_kv(&self, key: &str, value_json: &str) -> AppResult<()> {
        let conn = self.conn.lock();
        let now = Utc::now().to_rfc3339();
        conn.execute(
            r#"
            INSERT INTO kv_store(key, value_json, updated_at)
            VALUES (?1, ?2, ?3)
            ON CONFLICT(key) DO UPDATE SET
                value_json = excluded.value_json,
                updated_at = excluded.updated_at
            "#,
            params![key, value_json, now],
        )?;
        Ok(())
    }

    pub fn get_settings(&self) -> AppResult<AppSettings> {
        let mut settings = match self.get_kv(SETTINGS_KEY)? {
            Some(raw) => serde_json::from_str::<AppSettings>(&raw).unwrap_or_else(|_| AppSettings {
                auto_check_updates: false,
                ..AppSettings::default()
            }),
            None => AppSettings::default(),
        };
        if !matches!(settings.theme.as_str(), "system" | "light" | "dark") {
            settings.theme = if settings.theme.eq_ignore_ascii_case("bebop") {
                "dark".to_string()
            } else {
                "system".to_string()
            };
        }
        if !matches!(settings.language.as_str(), "zh-CN" | "en-US") {
            settings.language = "zh-CN".to_string();
        }
        Ok(settings)
    }

    pub fn save_settings(&self, mut settings: AppSettings) -> AppResult<AppSettings> {
        settings.elevation_ttl_secs = settings.elevation_ttl_secs.clamp(60, 1800);
        if !matches!(settings.theme.as_str(), "system" | "light" | "dark") {
            settings.theme = "system".to_string();
        }
        if !matches!(settings.glass_tint.as_str(), "dusk" | "titanium" | "warm") {
            settings.glass_tint = "dusk".to_string();
        }
        if !matches!(settings.window_backdrop.as_str(), "acrylic" | "mica" | "solid") {
            settings.window_backdrop = "acrylic".to_string();
        }
        if !matches!(settings.ui_mode.as_str(), "simple" | "expert") {
            settings.ui_mode = "simple".to_string();
        }
        if !matches!(settings.language.as_str(), "zh-CN" | "en-US") {
            settings.language = "zh-CN".to_string();
        }
        // Phase 0 intentionally keeps LAN Web API disabled until explicit opt-in phase.
        settings.lan_api_enabled = false;
        if settings.lan_api_port < 1024 {
            settings.lan_api_port = 17390;
        }
        settings.update_check_interval_seconds = settings.update_check_interval_seconds
            .clamp(1, crate::core::types::MAX_UPDATE_SECONDS);
        let raw = serde_json::to_string(&settings)?;
        self.set_kv(SETTINGS_KEY, &raw)?;
        Ok(settings)
    }

    pub fn get_sandbox_note(&self) -> AppResult<String> {
        match self.get_kv(SANDBOX_NOTE_KEY)? {
            Some(raw) => Ok(serde_json::from_str(&raw).unwrap_or_default()),
            None => Ok("默认初始值（未修改）".to_string()),
        }
    }

    pub fn set_sandbox_note(&self, note: &str) -> AppResult<()> {
        let raw = serde_json::to_string(note)?;
        self.set_kv(SANDBOX_NOTE_KEY, &raw)
    }

    pub fn insert_snapshot(
        &self,
        module: &str,
        action_id: &str,
        title: &str,
        payload_json: &str,
    ) -> AppResult<SnapshotRecord> {
        let record = SnapshotRecord {
            id: Uuid::new_v4().to_string(),
            created_at: Utc::now().to_rfc3339(),
            module: module.to_string(),
            action_id: action_id.to_string(),
            title: title.to_string(),
            payload_json: payload_json.to_string(),
            restored_at: None,
        };
        let conn = self.conn.lock();
        conn.execute(
            r#"
            INSERT INTO snapshots(id, created_at, module, action_id, title, payload_json, restored_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL)
            "#,
            params![
                record.id,
                record.created_at,
                record.module,
                record.action_id,
                record.title,
                record.payload_json
            ],
        )?;
        Ok(record)
    }

    pub fn get_snapshot(&self, id: &str) -> AppResult<Option<SnapshotRecord>> {
        let conn = self.conn.lock();
        let rec = conn
            .query_row(
                r#"
                SELECT id, created_at, module, action_id, title, payload_json, restored_at
                FROM snapshots WHERE id = ?1
                "#,
                params![id],
                |row| {
                    Ok(SnapshotRecord {
                        id: row.get(0)?,
                        created_at: row.get(1)?,
                        module: row.get(2)?,
                        action_id: row.get(3)?,
                        title: row.get(4)?,
                        payload_json: row.get(5)?,
                        restored_at: row.get(6)?,
                    })
                },
            )
            .optional()?;
        Ok(rec)
    }

    pub fn mark_snapshot_restored(&self, id: &str) -> AppResult<()> {
        let conn = self.conn.lock();
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "UPDATE snapshots SET restored_at = ?1 WHERE id = ?2",
            params![now, id],
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn insert_audit(
        &self,
        module: &str,
        action_id: &str,
        title: &str,
        risk: RiskLevel,
        elevated: bool,
        status: &str,
        summary: &str,
        before_json: &str,
        after_json: &str,
        snapshot_id: Option<&str>,
        error_message: Option<&str>,
    ) -> AppResult<AuditEntry> {
        let entry = AuditEntry {
            id: Uuid::new_v4().to_string(),
            timestamp: Utc::now().to_rfc3339(),
            module: module.to_string(),
            action_id: action_id.to_string(),
            title: title.to_string(),
            risk,
            elevated,
            status: status.to_string(),
            summary: summary.to_string(),
            before_json: before_json.to_string(),
            after_json: after_json.to_string(),
            snapshot_id: snapshot_id.map(str::to_string),
            rolled_back: false,
            error_message: error_message.map(str::to_string),
        };
        let conn = self.conn.lock();
        conn.execute(
            r#"
            INSERT INTO audit_logs(
                id, timestamp, module, action_id, title, risk, elevated,
                status, summary, before_json, after_json, snapshot_id,
                rolled_back, error_message
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 0, ?13)
            "#,
            params![
                entry.id,
                entry.timestamp,
                entry.module,
                entry.action_id,
                entry.title,
                entry.risk.as_str(),
                if entry.elevated { 1 } else { 0 },
                entry.status,
                entry.summary,
                entry.before_json,
                entry.after_json,
                entry.snapshot_id,
                entry.error_message
            ],
        )?;
        Ok(entry)
    }

    pub fn get_audit(&self, id: &str) -> AppResult<Option<AuditEntry>> {
        let conn = self.conn.lock();
        let entry = conn
            .query_row(
                r#"
                SELECT id, timestamp, module, action_id, title, risk, elevated,
                       status, summary, before_json, after_json, snapshot_id,
                       rolled_back, error_message
                FROM audit_logs WHERE id = ?1
                "#,
                params![id],
                row_to_audit,
            )
            .optional()?;
        Ok(entry)
    }

    pub fn mark_audit_rolled_back(&self, id: &str) -> AppResult<()> {
        let conn = self.conn.lock();
        let rows = conn.execute(
            "UPDATE audit_logs SET rolled_back = 1 WHERE id = ?1 AND rolled_back = 0",
            params![id],
        )?;
        if rows != 1 {
            return Err(AppError::RollbackUnavailable(
                "该记录已回滚过或不存在".into(),
            ));
        }
        Ok(())
    }

    /// Atomically marks the original audit row as rolled back (`rolled_back = 0 -> 1`),
    /// stamps `snapshots.restored_at`, and inserts the new `rolled_back` audit record in one transaction.
    #[allow(clippy::too_many_arguments)]
    pub fn commit_rollback(
        &self,
        original_audit_id: &str,
        snapshot_id: &str,
        module: &str,
        action_id: &str,
        title: &str,
        risk: RiskLevel,
        elevated: bool,
        summary: &str,
        before_json: &str,
        after_json: &str,
    ) -> AppResult<AuditEntry> {
        let now = Utc::now().to_rfc3339();
        let entry = AuditEntry {
            id: Uuid::new_v4().to_string(),
            timestamp: now.clone(),
            module: module.to_string(),
            action_id: action_id.to_string(),
            title: title.to_string(),
            risk,
            elevated,
            status: "rolled_back".to_string(),
            summary: summary.to_string(),
            before_json: before_json.to_string(),
            after_json: after_json.to_string(),
            snapshot_id: Some(snapshot_id.to_string()),
            rolled_back: false,
            error_message: None,
        };
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let updated = tx.execute(
            "UPDATE audit_logs SET rolled_back = 1 WHERE id = ?1 AND rolled_back = 0",
            params![original_audit_id],
        )?;
        if updated != 1 {
            return Err(AppError::RollbackUnavailable(
                "该记录已回滚过或不存在".into(),
            ));
        }
        tx.execute(
            "UPDATE snapshots SET restored_at = ?1 WHERE id = ?2",
            params![now, snapshot_id],
        )?;
        tx.execute(
            r#"
            INSERT INTO audit_logs(
                id, timestamp, module, action_id, title, risk, elevated,
                status, summary, before_json, after_json, snapshot_id,
                rolled_back, error_message
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 0, NULL)
            "#,
            params![
                entry.id,
                entry.timestamp,
                entry.module,
                entry.action_id,
                entry.title,
                entry.risk.as_str(),
                if entry.elevated { 1 } else { 0 },
                entry.status,
                entry.summary,
                entry.before_json,
                entry.after_json,
                entry.snapshot_id,
            ],
        )?;
        tx.commit()?;
        Ok(entry)
    }

    /// Atomically marks the pre-action snapshot restored and records a `failed_reverted` audit row
    /// (`rolled_back = 1`) when compensating rollback automatically cleaned up a partial failure.
    #[allow(clippy::too_many_arguments)]
    pub fn insert_audit_failed_reverted(
        &self,
        snapshot_id: &str,
        module: &str,
        action_id: &str,
        title: &str,
        risk: RiskLevel,
        elevated: bool,
        summary: &str,
        before_json: &str,
        after_json: &str,
        error_message: Option<&str>,
    ) -> AppResult<AuditEntry> {
        let now = Utc::now().to_rfc3339();
        let entry = AuditEntry {
            id: Uuid::new_v4().to_string(),
            timestamp: now.clone(),
            module: module.to_string(),
            action_id: action_id.to_string(),
            title: title.to_string(),
            risk,
            elevated,
            status: "failed_reverted".to_string(),
            summary: summary.to_string(),
            before_json: before_json.to_string(),
            after_json: after_json.to_string(),
            snapshot_id: Some(snapshot_id.to_string()),
            rolled_back: true,
            error_message: error_message.map(str::to_string),
        };
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE snapshots SET restored_at = ?1 WHERE id = ?2",
            params![now, snapshot_id],
        )?;
        tx.execute(
            r#"
            INSERT INTO audit_logs(
                id, timestamp, module, action_id, title, risk, elevated,
                status, summary, before_json, after_json, snapshot_id,
                rolled_back, error_message
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 1, ?13)
            "#,
            params![
                entry.id,
                entry.timestamp,
                entry.module,
                entry.action_id,
                entry.title,
                entry.risk.as_str(),
                if entry.elevated { 1 } else { 0 },
                entry.status,
                entry.summary,
                entry.before_json,
                entry.after_json,
                entry.snapshot_id,
                entry.error_message,
            ],
        )?;
        tx.commit()?;
        Ok(entry)
    }

    pub fn list_audits(
        &self,
        limit: usize,
        module_filter: Option<&str>,
        query: Option<&str>,
    ) -> AppResult<Vec<AuditEntry>> {
        let conn = self.conn.lock();
        let limit = limit.clamp(1, 500) as i64;
        let module_opt = module_filter
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "all");
        let q_opt = query
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(escape_like_pattern);

        let mut stmt = conn.prepare(
            r#"
            SELECT id, timestamp, module, action_id, title, risk, elevated,
                   status, summary, before_json, after_json, snapshot_id,
                   rolled_back, error_message
            FROM audit_logs
            WHERE (?1 IS NULL OR module = ?1)
              AND (?2 IS NULL
                   OR lower(title) LIKE ?2 ESCAPE '\'
                   OR lower(summary) LIKE ?2 ESCAPE '\'
                   OR lower(action_id) LIKE ?2 ESCAPE '\')
            ORDER BY timestamp DESC
            LIMIT ?3
            "#,
        )?;
        let rows = stmt.query_map(params![module_opt, q_opt, limit], row_to_audit)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn stats(&self) -> AppResult<DbStats> {
        let conn = self.conn.lock();
        let audit_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM audit_logs", [], |r| r.get(0))?;
        let snapshot_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM snapshots", [], |r| r.get(0))?;
        drop(conn);

        let size_bytes = if self.path.as_os_str() == ":memory:" {
            0
        } else {
            fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0)
        };

        Ok(DbStats {
            path: self.path.display().to_string(),
            size_bytes,
            audit_count: audit_count.max(0) as u64,
            snapshot_count: snapshot_count.max(0) as u64,
        })
    }

    pub fn list_custom_profiles(&self) -> AppResult<Vec<SceneProfile>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, name, description, actions_json, created_at, updated_at FROM profiles ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            let id: String = row.get(0)?;
            let name: String = row.get(1)?;
            let description: String = row.get(2)?;
            let actions_json: String = row.get(3)?;
            let updated_at: String = row.get(5)?;
            Ok((id, name, description, actions_json, updated_at))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (id, name, description, actions_json, updated_at) = r?;
            if let Ok(mut parsed) = serde_json::from_str::<SceneProfile>(&actions_json) {
                parsed.id = id;
                parsed.name = name;
                parsed.description = description;
                parsed.builtin = false;
                parsed.updated_at = Some(updated_at);
                out.push(parsed);
            }
        }
        Ok(out)
    }

    pub fn upsert_custom_profile(&self, mut profile: SceneProfile) -> AppResult<SceneProfile> {
        let now = Utc::now().to_rfc3339();
        if profile.id.trim().is_empty() {
            profile.id = format!("custom_{}", Uuid::new_v4().simple());
        }
        profile.builtin = false;
        profile.updated_at = Some(now.clone());
        let actions_json = serde_json::to_string(&profile)?;
        let conn = self.conn.lock();
        conn.execute(
            r#"
            INSERT INTO profiles(id, name, description, actions_json, created_at, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?5)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                description = excluded.description,
                actions_json = excluded.actions_json,
                updated_at = excluded.updated_at
            "#,
            params![profile.id, profile.name, profile.description, actions_json, now],
        )?;
        Ok(profile)
    }

    pub fn delete_custom_profile(&self, id: &str) -> AppResult<bool> {
        let conn = self.conn.lock();
        let n = conn.execute("DELETE FROM profiles WHERE id = ?1", params![id])?;
        Ok(n > 0)
    }

    /// Atomically flushes accumulated per-app daily deltas and hourly rollup deltas into SQLite.
    pub fn record_proxy_traffic_deltas(
        &self,
        app_deltas: &[ProxyTrafficAppDelta],
        hourly_deltas: &[ProxyTrafficHourlyDelta],
    ) -> AppResult<()> {
        if app_deltas.is_empty() && hourly_deltas.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        {
            let mut app_stmt = tx.prepare_cached(
                r#"
                INSERT INTO proxy_traffic_daily(
                    day, app_key, app_name, app_path,
                    proxy_rx, proxy_tx, direct_rx, direct_tx, lan_rx, lan_tx, last_seen_at
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                ON CONFLICT(day, app_key) DO UPDATE SET
                    app_name = CASE WHEN excluded.app_name != '' THEN excluded.app_name ELSE proxy_traffic_daily.app_name END,
                    app_path = CASE WHEN excluded.app_path != '' THEN excluded.app_path ELSE proxy_traffic_daily.app_path END,
                    proxy_rx = proxy_traffic_daily.proxy_rx + excluded.proxy_rx,
                    proxy_tx = proxy_traffic_daily.proxy_tx + excluded.proxy_tx,
                    direct_rx = proxy_traffic_daily.direct_rx + excluded.direct_rx,
                    direct_tx = proxy_traffic_daily.direct_tx + excluded.direct_tx,
                    lan_rx = proxy_traffic_daily.lan_rx + excluded.lan_rx,
                    lan_tx = proxy_traffic_daily.lan_tx + excluded.lan_tx,
                    last_seen_at = excluded.last_seen_at
                "#,
            )?;
            for d in app_deltas {
                if d.proxy_rx == 0
                    && d.proxy_tx == 0
                    && d.direct_rx == 0
                    && d.direct_tx == 0
                    && d.lan_rx == 0
                    && d.lan_tx == 0
                {
                    continue;
                }
                app_stmt.execute(params![
                    d.day,
                    d.app_key,
                    d.app_name,
                    d.app_path,
                    d.proxy_rx as i64,
                    d.proxy_tx as i64,
                    d.direct_rx as i64,
                    d.direct_tx as i64,
                    d.lan_rx as i64,
                    d.lan_tx as i64,
                    d.last_seen_at,
                ])?;
            }

            let mut hour_stmt = tx.prepare_cached(
                r#"
                INSERT INTO proxy_traffic_hourly(
                    hour_key, proxy_rx, proxy_tx, direct_rx, direct_tx, core_rx, core_tx
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                ON CONFLICT(hour_key) DO UPDATE SET
                    proxy_rx = proxy_traffic_hourly.proxy_rx + excluded.proxy_rx,
                    proxy_tx = proxy_traffic_hourly.proxy_tx + excluded.proxy_tx,
                    direct_rx = proxy_traffic_hourly.direct_rx + excluded.direct_rx,
                    direct_tx = proxy_traffic_hourly.direct_tx + excluded.direct_tx,
                    core_rx = proxy_traffic_hourly.core_rx + excluded.core_rx,
                    core_tx = proxy_traffic_hourly.core_tx + excluded.core_tx
                "#,
            )?;
            for h in hourly_deltas {
                if h.proxy_rx == 0
                    && h.proxy_tx == 0
                    && h.direct_rx == 0
                    && h.direct_tx == 0
                    && h.core_rx == 0
                    && h.core_tx == 0
                {
                    continue;
                }
                hour_stmt.execute(params![
                    h.hour_key,
                    h.proxy_rx as i64,
                    h.proxy_tx as i64,
                    h.direct_rx as i64,
                    h.direct_tx as i64,
                    h.core_rx as i64,
                    h.core_tx as i64,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    fn query_proxy_traffic_summary_locked(
        conn: &Connection,
        from_day: &str,
        to_day: &str,
    ) -> AppResult<ProxyTrafficSummary> {
        let (app_prx, app_ptx, app_drx, app_dtx, app_cnt): (i64, i64, i64, i64, i64) = conn
            .query_row(
                r#"
                SELECT
                    COALESCE(SUM(proxy_rx), 0),
                    COALESCE(SUM(proxy_tx), 0),
                    COALESCE(SUM(direct_rx), 0),
                    COALESCE(SUM(direct_tx), 0),
                    COUNT(DISTINCT CASE WHEN (proxy_rx + proxy_tx + direct_rx + direct_tx) > 0 THEN app_key END)
                FROM proxy_traffic_daily
                WHERE day >= ?1 AND day <= ?2
                "#,
                params![from_day, to_day],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
        let from_hour = format!("{from_day} 00:00");
        let to_hour = format!("{to_day} 23:59");
        let (h_prx, h_ptx, h_drx, h_dtx, core_rx, core_tx): (i64, i64, i64, i64, i64, i64) = conn
            .query_row(
                r#"
                SELECT
                    COALESCE(SUM(proxy_rx), 0),
                    COALESCE(SUM(proxy_tx), 0),
                    COALESCE(SUM(direct_rx), 0),
                    COALESCE(SUM(direct_tx), 0),
                    COALESCE(SUM(core_rx), 0),
                    COALESCE(SUM(core_tx), 0)
                FROM proxy_traffic_hourly
                WHERE hour_key >= ?1 AND hour_key <= ?2
                "#,
                params![from_hour, to_hour],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )?;
        // When fallback NIC mode records hourly totals without per-app ETW rows, preserve hourly totals.
        let proxy_rx = app_prx.max(h_prx).max(0) as u64;
        let proxy_tx = app_ptx.max(h_ptx).max(0) as u64;
        let direct_rx = app_drx.max(h_drx).max(0) as u64;
        let direct_tx = app_dtx.max(h_dtx).max(0) as u64;
        Ok(ProxyTrafficSummary {
            proxy_rx,
            proxy_tx,
            direct_rx,
            direct_tx,
            core_rx: core_rx.max(0) as u64,
            core_tx: core_tx.max(0) as u64,
            app_count: app_cnt.max(0) as usize,
        })
    }

    pub fn query_proxy_traffic_summary(
        &self,
        from_day: &str,
        to_day: &str,
    ) -> AppResult<ProxyTrafficSummary> {
        let conn = self.conn.lock();
        Self::query_proxy_traffic_summary_locked(&conn, from_day, to_day)
    }

    pub fn query_proxy_traffic_report(&self, range: &str) -> AppResult<ProxyTrafficReport> {
        let today_date = Local::now().date_naive();
        let norm_range = match range.trim().to_ascii_lowercase().as_str() {
            "yesterday" => "yesterday",
            "7d" => "7d",
            "30d" => "30d",
            "month" => "month",
            "all" => "all",
            _ => "today",
        };
        let (from_date, to_date, is_hourly) = match norm_range {
            "yesterday" => {
                let y = today_date - ChronoDuration::days(1);
                (y, y, true)
            }
            "7d" => (today_date - ChronoDuration::days(6), today_date, false),
            "30d" => (today_date - ChronoDuration::days(29), today_date, false),
            "month" => {
                let first = NaiveDate::from_ymd_opt(today_date.year(), today_date.month(), 1)
                    .unwrap_or(today_date);
                (first, today_date, false)
            }
            "all" => (
                NaiveDate::from_ymd_opt(2000, 1, 1).unwrap_or(today_date),
                today_date,
                false,
            ),
            _ => (today_date, today_date, true),
        };
        let from_day = from_date.format("%Y-%m-%d").to_string();
        let to_day = to_date.format("%Y-%m-%d").to_string();

        let conn = self.conn.lock();
        let summary = Self::query_proxy_traffic_summary_locked(&conn, &from_day, &to_day)?;

        let mut app_stmt = conn.prepare(
            r#"
            SELECT
                app_key,
                MAX(app_name) AS app_name,
                MAX(app_path) AS app_path,
                COALESCE(SUM(proxy_rx), 0) AS proxy_rx,
                COALESCE(SUM(proxy_tx), 0) AS proxy_tx,
                COALESCE(SUM(direct_rx), 0) AS direct_rx,
                COALESCE(SUM(direct_tx), 0) AS direct_tx,
                COALESCE(SUM(lan_rx), 0) AS lan_rx,
                COALESCE(SUM(lan_tx), 0) AS lan_tx,
                MAX(last_seen_at) AS last_seen_at
            FROM proxy_traffic_daily
            WHERE day >= ?1 AND day <= ?2
            GROUP BY app_key
            ORDER BY (SUM(proxy_rx) + SUM(proxy_tx)) DESC, (SUM(direct_rx) + SUM(direct_tx)) DESC
            LIMIT 200
            "#,
        )?;
        let apps: Vec<ProxyTrafficAppStat> = app_stmt
            .query_map(params![from_day, to_day], |r| {
                Ok(ProxyTrafficAppStat {
                    app_key: r.get(0)?,
                    app_name: r.get(1)?,
                    app_path: r.get(2)?,
                    proxy_rx: r.get::<_, i64>(3)?.max(0) as u64,
                    proxy_tx: r.get::<_, i64>(4)?.max(0) as u64,
                    direct_rx: r.get::<_, i64>(5)?.max(0) as u64,
                    direct_tx: r.get::<_, i64>(6)?.max(0) as u64,
                    lan_rx: r.get::<_, i64>(7)?.max(0) as u64,
                    lan_tx: r.get::<_, i64>(8)?.max(0) as u64,
                    live_proxy_rx_bps: 0,
                    live_proxy_tx_bps: 0,
                    live_direct_rx_bps: 0,
                    live_direct_tx_bps: 0,
                    active_conns: 0,
                    top_nodes: Vec::new(),
                    last_seen_at: r.get(9)?,
                })
            })?
            .filter_map(Result::ok)
            .collect();

        let series = if is_hourly {
            let mut by_hour = std::collections::HashMap::<String, (u64, u64, u64, u64, u64, u64)>::new();
            let mut stmt = conn.prepare(
                r#"
                SELECT hour_key, proxy_rx, proxy_tx, direct_rx, direct_tx, core_rx, core_tx
                FROM proxy_traffic_hourly
                WHERE hour_key >= ?1 AND hour_key <= ?2
                ORDER BY hour_key ASC
                "#,
            )?;
            let rows = stmt.query_map(
                params![format!("{from_day} 00:00"), format!("{to_day} 23:59")],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?.max(0) as u64,
                        r.get::<_, i64>(2)?.max(0) as u64,
                        r.get::<_, i64>(3)?.max(0) as u64,
                        r.get::<_, i64>(4)?.max(0) as u64,
                        r.get::<_, i64>(5)?.max(0) as u64,
                        r.get::<_, i64>(6)?.max(0) as u64,
                    ))
                },
            )?;
            for row in rows.flatten() {
                by_hour.insert(row.0, (row.1, row.2, row.3, row.4, row.5, row.6));
            }
            (0..24u32)
                .map(|h| {
                    let key = format!("{from_day} {h:02}:00");
                    let (prx, ptx, drx, dtx, crx, ctx) =
                        by_hour.get(&key).copied().unwrap_or_default();
                    ProxyTrafficBucket {
                        label: format!("{h:02}时"),
                        key,
                        proxy_rx: prx,
                        proxy_tx: ptx,
                        direct_rx: drx,
                        direct_tx: dtx,
                        core_rx: crx,
                        core_tx: ctx,
                    }
                })
                .collect()
        } else if norm_range == "all" {
            let mut stmt = conn.prepare(
                r#"
                SELECT
                    substr(hour_key, 1, 10) AS day_key,
                    COALESCE(SUM(proxy_rx), 0),
                    COALESCE(SUM(proxy_tx), 0),
                    COALESCE(SUM(direct_rx), 0),
                    COALESCE(SUM(direct_tx), 0),
                    COALESCE(SUM(core_rx), 0),
                    COALESCE(SUM(core_tx), 0)
                FROM proxy_traffic_hourly
                GROUP BY day_key
                ORDER BY day_key ASC
                LIMIT 366
                "#,
            )?;
            let rows: Vec<ProxyTrafficBucket> = stmt
                .query_map([], |r| {
                    let key: String = r.get(0)?;
                    let label = if key.len() >= 10 {
                        key[5..10].to_string()
                    } else {
                        key.clone()
                    };
                    Ok(ProxyTrafficBucket {
                        label,
                        key,
                        proxy_rx: r.get::<_, i64>(1)?.max(0) as u64,
                        proxy_tx: r.get::<_, i64>(2)?.max(0) as u64,
                        direct_rx: r.get::<_, i64>(3)?.max(0) as u64,
                        direct_tx: r.get::<_, i64>(4)?.max(0) as u64,
                        core_rx: r.get::<_, i64>(5)?.max(0) as u64,
                        core_tx: r.get::<_, i64>(6)?.max(0) as u64,
                    })
                })?
                .filter_map(Result::ok)
                .collect();
            rows
        } else {
            let mut by_day = std::collections::HashMap::<String, (u64, u64, u64, u64, u64, u64)>::new();
            let mut stmt = conn.prepare(
                r#"
                SELECT
                    substr(hour_key, 1, 10) AS day_key,
                    COALESCE(SUM(proxy_rx), 0),
                    COALESCE(SUM(proxy_tx), 0),
                    COALESCE(SUM(direct_rx), 0),
                    COALESCE(SUM(direct_tx), 0),
                    COALESCE(SUM(core_rx), 0),
                    COALESCE(SUM(core_tx), 0)
                FROM proxy_traffic_hourly
                WHERE hour_key >= ?1 AND hour_key <= ?2
                GROUP BY day_key
                ORDER BY day_key ASC
                "#,
            )?;
            let rows = stmt.query_map(
                params![format!("{from_day} 00:00"), format!("{to_day} 23:59")],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?.max(0) as u64,
                        r.get::<_, i64>(2)?.max(0) as u64,
                        r.get::<_, i64>(3)?.max(0) as u64,
                        r.get::<_, i64>(4)?.max(0) as u64,
                        r.get::<_, i64>(5)?.max(0) as u64,
                        r.get::<_, i64>(6)?.max(0) as u64,
                    ))
                },
            )?;
            for row in rows.flatten() {
                by_day.insert(row.0, (row.1, row.2, row.3, row.4, row.5, row.6));
            }
            let mut out = Vec::new();
            let mut cur = from_date;
            while cur <= to_date {
                let key = cur.format("%Y-%m-%d").to_string();
                let (prx, ptx, drx, dtx, crx, ctx) =
                    by_day.get(&key).copied().unwrap_or_default();
                out.push(ProxyTrafficBucket {
                    label: cur.format("%m-%d").to_string(),
                    key,
                    proxy_rx: prx,
                    proxy_tx: ptx,
                    direct_rx: drx,
                    direct_tx: dtx,
                    core_rx: crx,
                    core_tx: ctx,
                });
                cur += ChronoDuration::days(1);
            }
            out
        };

        Ok(ProxyTrafficReport {
            range: norm_range.to_string(),
            from_day,
            to_day,
            summary,
            apps,
            series,
        })
    }

    pub fn prune_proxy_traffic_older_than(&self, retention_days: u32) -> AppResult<usize> {
        let keep = retention_days.clamp(7, 365) as i64;
        let cutoff_date = Local::now().date_naive() - ChronoDuration::days(keep);
        let cutoff_day = cutoff_date.format("%Y-%m-%d").to_string();
        let cutoff_hour = format!("{cutoff_day} 00:00");
        let conn = self.conn.lock();
        let d1 = conn.execute(
            "DELETE FROM proxy_traffic_daily WHERE day < ?1",
            params![cutoff_day],
        )?;
        let d2 = conn.execute(
            "DELETE FROM proxy_traffic_hourly WHERE hour_key < ?1",
            params![cutoff_hour],
        )?;
        Ok(d1 + d2)
    }

    pub fn clear_proxy_traffic_history(&self) -> AppResult<()> {
        let conn = self.conn.lock();
        conn.execute_batch(
            "DELETE FROM proxy_traffic_daily; DELETE FROM proxy_traffic_hourly;",
        )?;
        Ok(())
    }
}

fn escape_like_pattern(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('%');
    for ch in raw.to_lowercase().chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out.push('%');
    out
}

fn row_to_audit(row: &rusqlite::Row<'_>) -> rusqlite::Result<AuditEntry> {
    let risk_str: String = row.get(5)?;
    let elevated_int: i64 = row.get(6)?;
    let rolled_back_int: i64 = row.get(12)?;
    Ok(AuditEntry {
        id: row.get(0)?,
        timestamp: row.get(1)?,
        module: row.get(2)?,
        action_id: row.get(3)?,
        title: row.get(4)?,
        risk: RiskLevel::from_db(&risk_str),
        elevated: elevated_int != 0,
        status: row.get(7)?,
        summary: row.get(8)?,
        before_json: row.get(9)?,
        after_json: row.get(10)?,
        snapshot_id: row.get(11)?,
        rolled_back: rolled_back_int != 0,
        error_message: row.get(13)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::ElevationMode;

    #[cfg(windows)]
    #[test]
    fn readonly_startup_reopens_the_same_database_and_limits_retries() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;

        let path = std::env::temp_dir().join(format!("windeck-{}.db", Uuid::new_v4()));
        Store::open(&path)
            .unwrap()
            .set_sandbox_note("keep")
            .unwrap();
        let reader = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ.0)
            .open(&path)
            .unwrap();

        let mut retries = 0;
        let blocked = Store::open_with_retry(&path, |_| retries += 1);
        assert!(matches!(blocked, Err(AppError::Storage(msg)) if msg.contains("SQLITE_READONLY")));
        assert_eq!(retries, 2);

        let mut lock = Some(reader);
        let store = Store::open_with_retry(&path, |_| drop(lock.take())).unwrap();
        assert!(lock.is_none());
        assert_eq!(store.get_sandbox_note().unwrap(), "keep");
        store.set_sandbox_note("recovered").unwrap();
        drop(store);
        assert_eq!(
            Store::open(&path).unwrap().get_sandbox_note().unwrap(),
            "recovered"
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn invalid_database_is_not_retried_or_replaced() {
        let path = std::env::temp_dir().join(format!("windeck-{}.db", Uuid::new_v4()));
        let original = b"not a SQLite database";
        fs::write(&path, original).unwrap();
        let result = Store::open_with_retry(&path, |_| panic!("unexpected retry"));
        assert!(matches!(result, Err(AppError::Storage(_))));
        assert_eq!(fs::read(&path).unwrap(), original);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn keep_interval_on_upgrade_even_without_a_settings_row() {
        let path = std::env::temp_dir().join(format!("windeck-{}.db", Uuid::new_v4()));
        assert_eq!(Store::open(&path).unwrap().get_settings().unwrap().update_check_interval_seconds, 900);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.get_settings().unwrap().update_check_interval_seconds, 900);
        store.conn.lock().execute("DELETE FROM kv_store WHERE key=?1", [SETTINGS_KEY]).unwrap();
        drop(store);
        let old = Store::open(&path).unwrap();
        assert_eq!(old.get_settings().unwrap().update_check_interval_seconds, 86400);
        for h in [1, 4, 24, 37, 168] {
            let raw = serde_json::json!({"autoCheckUpdates":false,"updateCheckIntervalHours":h,
                "theme":"dark"}).to_string();
            old.set_kv(SETTINGS_KEY,&raw).unwrap();
            let s = old.get_settings().unwrap();
            assert!(!s.auto_check_updates);
            assert_eq!(s.update_check_interval_seconds, h * 3600);
            assert_eq!(old.get_kv(SETTINGS_KEY).unwrap().as_deref(),Some(raw.as_str()));
        }
        old.set_kv(SETTINGS_KEY, r#"{"updateCheckIntervalSeconds":60,"updateCheckIntervalHours":24}"#).unwrap();
        let s = old.get_settings().unwrap();
        assert_eq!(s.update_check_interval_seconds, 60);
        assert_eq!(serde_json::to_value(&s).unwrap()["updateCheckIntervalHours"], 1);
        for bad in ["0", "-1", "1.5", "604801", r#""1m""#] {
            let raw = format!(r#"{{"updateCheckIntervalSeconds":{bad}}}"#);
            assert!(serde_json::from_str::<AppSettings>(&raw).is_err());
            old.set_kv(SETTINGS_KEY,&raw).unwrap();
            assert!(!old.get_settings().unwrap().auto_check_updates);
        }
        drop(old);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn settings_clamp_and_roundtrip() {
        let store = Store::open_in_memory().unwrap();
        let mut s = store.get_settings().unwrap();
        assert_eq!(s.elevation_ttl_secs, 300);
        assert!(s.destroy_webview_on_close);
        assert!(s.auto_check_updates);
        assert!(!s.background_download_opt_in);
        let old: AppSettings = serde_json::from_str(r#"{"autoPredownloadUpdates":true}"#).unwrap();
        assert!(!old.background_download_opt_in);
        s.background_download_opt_in = true;
        assert_eq!(s.update_check_interval_seconds, 900);

        s.elevation_ttl_secs = 99999;
        s.elevation_mode = ElevationMode::Single;
        s.lan_api_enabled = true; // must stay forced off in Phase 0
        s.theme = "dark".to_string();
        s.glass_tint = "invalid".to_string();
        s.decoration_mode = crate::core::types::DecorationMode::Seasons;
        s.window_backdrop = "bogus".to_string();
        s.update_check_interval_seconds = 999 * 3600;
        let saved = store.save_settings(s).unwrap();
        assert_eq!(saved.elevation_ttl_secs, 1800);
        assert_eq!(saved.elevation_mode, ElevationMode::Single);
        assert!(!saved.lan_api_enabled);
        assert_eq!(saved.theme, "dark");
        assert_eq!(saved.glass_tint, "dusk");
        assert_eq!(
            store.get_settings().unwrap().decoration_mode,
            crate::core::types::DecorationMode::Seasons
        );
        assert_eq!(saved.window_backdrop, "acrylic");
        assert_eq!(saved.update_check_interval_seconds, 168 * 3600);
        assert!(store.get_settings().unwrap().background_download_opt_in);

        // Legacy v0.1.7 JSON without glassTint / windowBackdrop / predownload fields must deserialize cleanly.
        let legacy = r#"{"theme":"dark","uiMode":"expert","closeToTray":true,"destroyWebviewOnClose":true,"elevationMode":"window","elevationTtlSecs":300,"lanApiEnabled":false,"lanApiPort":17390,"autoCheckUpdates":false}"#;
        let parsed: AppSettings = serde_json::from_str(legacy).unwrap();
        assert_eq!(parsed.glass_tint, "dusk");
        assert_eq!(parsed.decoration_mode, crate::core::types::DecorationMode::Auto);
        assert_eq!(parsed.window_backdrop, "acrylic");
        assert_eq!(parsed.ui_mode, "expert");
        assert_eq!(parsed.language, "zh-CN");
        assert!(!parsed.auto_check_updates);
        assert!(!parsed.background_download_opt_in);
        assert_eq!(parsed.update_check_interval_seconds, 24 * 3600);

        // Language roundtrip and invalid fallback.
        let mut s_lang = store.get_settings().unwrap();
        assert_eq!(s_lang.language, "zh-CN");
        s_lang.language = "en-US".to_string();
        assert_eq!(store.save_settings(s_lang).unwrap().language, "en-US");
        assert_eq!(store.get_settings().unwrap().language, "en-US");
        let mut s_bad = store.get_settings().unwrap();
        s_bad.language = "fr-FR".to_string();
        assert_eq!(store.save_settings(s_bad).unwrap().language, "zh-CN");

        // Removed legacy theme falls back safely to dark on read.
        store
            .set_kv(
                SETTINGS_KEY,
                r#"{"theme":"bebop","closeToTray":true,"destroyWebviewOnClose":true,"elevationMode":"window","elevationTtlSecs":300,"lanApiEnabled":false,"lanApiPort":17390}"#,
            )
            .unwrap();
        assert_eq!(store.get_settings().unwrap().theme, "dark");
    }

    #[test]
    fn audit_and_snapshot_lifecycle() {
        let store = Store::open_in_memory().unwrap();
        let snap = store
            .insert_snapshot("audit", "app.sandbox_note.set", "测试", r#"{"note":"a"}"#)
            .unwrap();
        let audit = store
            .insert_audit(
                "audit",
                "app.sandbox_note.set",
                "测试",
                RiskLevel::Safe,
                false,
                "success",
                "a -> b",
                r#"{"note":"a"}"#,
                r#"{"note":"b"}"#,
                Some(&snap.id),
                None,
            )
            .unwrap();

        let items = store.list_audits(10, Some("audit"), Some("测试")).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, audit.id);
        assert!(!items[0].rolled_back);

        store.mark_audit_rolled_back(&audit.id).unwrap();
        store.mark_snapshot_restored(&snap.id).unwrap();
        assert!(store.get_audit(&audit.id).unwrap().unwrap().rolled_back);
        assert!(store.get_snapshot(&snap.id).unwrap().unwrap().restored_at.is_some());
    }

    #[test]
    fn proxy_traffic_record_query_prune_and_clear() {
        let store = Store::open_in_memory().unwrap();
        let today = Local::now().date_naive().format("%Y-%m-%d").to_string();
        let hour = format!("{today} 14:00");
        let old_day = (Local::now().date_naive() - ChronoDuration::days(120))
            .format("%Y-%m-%d")
            .to_string();
        let old_hour = format!("{old_day} 10:00");

        store
            .record_proxy_traffic_deltas(
                &[
                    ProxyTrafficAppDelta {
                        day: today.clone(),
                        app_key: "chrome.exe".into(),
                        app_name: "chrome.exe".into(),
                        app_path: r"C:\Program Files\Google\Chrome\chrome.exe".into(),
                        proxy_rx: 10_000,
                        proxy_tx: 2_000,
                        direct_rx: 500,
                        direct_tx: 100,
                        lan_rx: 0,
                        lan_tx: 0,
                        last_seen_at: "2026-12-11T14:00:00".into(),
                    },
                    ProxyTrafficAppDelta {
                        day: today.clone(),
                        app_key: "wechat.exe".into(),
                        app_name: "WeChat.exe".into(),
                        app_path: String::new(),
                        proxy_rx: 0,
                        proxy_tx: 0,
                        direct_rx: 80_000,
                        direct_tx: 5_000,
                        lan_rx: 0,
                        lan_tx: 0,
                        last_seen_at: "2026-12-11T14:01:00".into(),
                    },
                    ProxyTrafficAppDelta {
                        day: old_day.clone(),
                        app_key: "old.exe".into(),
                        app_name: "old.exe".into(),
                        app_path: String::new(),
                        proxy_rx: 999,
                        proxy_tx: 1,
                        direct_rx: 0,
                        direct_tx: 0,
                        lan_rx: 0,
                        lan_tx: 0,
                        last_seen_at: "2026-08-01T10:00:00".into(),
                    },
                ],
                &[
                    ProxyTrafficHourlyDelta {
                        hour_key: hour.clone(),
                        proxy_rx: 10_000,
                        proxy_tx: 2_000,
                        direct_rx: 80_500,
                        direct_tx: 5_100,
                        core_rx: 11_000,
                        core_tx: 2_200,
                    },
                    ProxyTrafficHourlyDelta {
                        hour_key: old_hour,
                        proxy_rx: 999,
                        proxy_tx: 1,
                        direct_rx: 0,
                        direct_tx: 0,
                        core_rx: 0,
                        core_tx: 0,
                    },
                ],
            )
            .unwrap();

        // Upsert increments cleanly without wiping app_path
        store
            .record_proxy_traffic_deltas(
                &[ProxyTrafficAppDelta {
                    day: today.clone(),
                    app_key: "chrome.exe".into(),
                    app_name: "chrome.exe".into(),
                    app_path: String::new(),
                    proxy_rx: 5_000,
                    proxy_tx: 1_000,
                    direct_rx: 0,
                    direct_tx: 0,
                    lan_rx: 0,
                    lan_tx: 0,
                    last_seen_at: "2026-12-11T14:05:00".into(),
                }],
                &[ProxyTrafficHourlyDelta {
                    hour_key: hour,
                    proxy_rx: 5_000,
                    proxy_tx: 1_000,
                    direct_rx: 0,
                    direct_tx: 0,
                    core_rx: 5_200,
                    core_tx: 1_100,
                }],
            )
            .unwrap();

        let rep = store.query_proxy_traffic_report("today").unwrap();
        assert_eq!(rep.summary.proxy_rx, 15_000);
        assert_eq!(rep.summary.proxy_tx, 3_000);
        assert_eq!(rep.summary.core_rx, 16_200);
        assert_eq!(rep.apps.len(), 2);
        assert_eq!(rep.apps[0].app_key, "chrome.exe");
        assert_eq!(rep.apps[0].proxy_rx, 15_000);
        assert!(!rep.apps[0].app_path.is_empty());
        assert_eq!(rep.series.len(), 24);
        assert_eq!(rep.series[14].proxy_rx, 15_000);

        // Pruning 90 days deletes 120-day-old row but keeps today
        let pruned = store.prune_proxy_traffic_older_than(90).unwrap();
        assert!(pruned >= 2);
        let all_rep = store.query_proxy_traffic_report("all").unwrap();
        assert_eq!(all_rep.apps.len(), 2);

        store.clear_proxy_traffic_history().unwrap();
        let cleared = store.query_proxy_traffic_report("all").unwrap();
        assert_eq!(cleared.summary.proxy_rx, 0);
        assert!(cleared.apps.is_empty());
    }

    #[test]
    fn partial_json_serde_defaults_preserve_settings_and_persisted_structs() {
        use crate::core::types::{
            default_cpu_whitelist, CpuGuardEvent, DisplayLayoutPreset, DisplayPresetEntry,
            ExternalToolEntry, FavoriteItem, HistoryItem, IpChangeEvent, MemoryGuardEvent,
            SceneProfile, SpeedTestResult, WolTarget,
        };

        // Partial AppSettings JSON must fill all defaults instead of failing/wiping.
        let empty_settings: AppSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(empty_settings.theme, "system");
        assert!(empty_settings.close_to_tray);
        assert!(empty_settings.destroy_webview_on_close);
        assert_eq!(empty_settings.elevation_ttl_secs, 300);
        assert_eq!(empty_settings.lan_api_port, 17390);
        assert_eq!(empty_settings.language, "zh-CN");

        let partial_settings: AppSettings =
            serde_json::from_str(r#"{"theme":"dark","elevationTtlSecs":600}"#).unwrap();
        assert_eq!(partial_settings.theme, "dark");
        assert_eq!(partial_settings.elevation_ttl_secs, 600);
        assert!(partial_settings.close_to_tray);
        assert!(partial_settings.auto_check_updates);

        // Persisted kv_store / profiles structs must survive missing fields gracefully.
        let _: SceneProfile = serde_json::from_str("{}").unwrap();
        let wol: WolTarget = serde_json::from_str("{}").unwrap();
        assert_eq!(wol.port, 9);
        assert_eq!(wol.broadcast, "255.255.255.255");
        let preset_entry: DisplayPresetEntry = serde_json::from_str("{}").unwrap();
        assert!(preset_entry.enabled);
        let _: DisplayLayoutPreset = serde_json::from_str("{}").unwrap();
        let _: ExternalToolEntry = serde_json::from_str("{}").unwrap();
        let _: FavoriteItem = serde_json::from_str("{}").unwrap();
        let _: HistoryItem = serde_json::from_str("{}").unwrap();
        let _: SpeedTestResult = serde_json::from_str("{}").unwrap();
        let _: MemoryGuardEvent = serde_json::from_str("{}").unwrap();
        let _: IpChangeEvent = serde_json::from_str("{}").unwrap();
        let _: CpuGuardEvent = serde_json::from_str("{}").unwrap();

        let wl = default_cpu_whitelist();
        for proc_name in [
            "shellhost.exe",
            "runtimebroker.exe",
            "searchindexer.exe",
            "applicationframehost.exe",
            "taskhostw.exe",
            "lockapp.exe",
        ] {
            assert!(
                wl.iter().any(|p| p.eq_ignore_ascii_case(proc_name)),
                "missing {proc_name} in default_cpu_whitelist"
            );
        }
    }

    #[test]
    fn list_audits_escapes_like_wildcards_literally() {
        let store = Store::open_in_memory().unwrap();
        store
            .insert_audit(
                "test",
                "test.a",
                "CPU 100% usage",
                RiskLevel::Safe,
                false,
                "success",
                "s1",
                "{}",
                "{}",
                None,
                None,
            )
            .unwrap();
        store
            .insert_audit(
                "test",
                "test.b",
                "CPU 1000 usage",
                RiskLevel::Safe,
                false,
                "success",
                "s2",
                "{}",
                "{}",
                None,
                None,
            )
            .unwrap();

        let matched = store.list_audits(10, Some("test"), Some("100%")).unwrap();
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].action_id, "test.a");
    }
}
