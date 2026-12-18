//! Independent, size-limited history. No process data is stored in the settings database.
use std::fs::{self, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::PathBuf;

use chrono::{Local, TimeZone};
use parking_lot::Mutex;
use rusqlite::{params, Connection};

use super::{Snapshot, Usage};
use crate::core::error::{AppError, AppResult};

const DAY: u64 = 86_400_000;
const PAGE: usize = 40;
const MAX_PAGES: i64 = 49_152; // 192 MiB, 4 KiB pages. Keep a margin for the next transaction.

pub struct History {
    path: PathBuf,
    conn: Mutex<Option<Connection>>,
}

fn io_error(e: std::io::Error) -> AppError {
    AppError::Storage(e.to_string())
}

impl History {
    pub fn new(directory: PathBuf) -> Self {
        Self {
            path: directory.join("memory-history.db"),
            conn: Mutex::new(None),
        }
    }

    fn with_db<T>(&self, op: impl FnOnce(&mut Connection) -> AppResult<T>) -> AppResult<T> {
        let mut guard = self.conn.lock();
        if guard.is_none() {
            let conn = Connection::open(&self.path)?;
            conn.execute_batch("PRAGMA page_size=4096;
                PRAGMA journal_mode=WAL;
                PRAGMA wal_autocheckpoint=64;
                PRAGMA journal_size_limit=1048576;
                PRAGMA synchronous=FULL;
                PRAGMA cache_size=-384;
                PRAGMA secure_delete=ON;
                CREATE TABLE IF NOT EXISTS samples(ts INTEGER PRIMARY KEY, event INTEGER NOT NULL, data TEXT NOT NULL);
                CREATE INDEX IF NOT EXISTS by_event ON samples(event,ts);")?;
            conn.pragma_update(None, "max_page_count", MAX_PAGES)?;
            *guard = Some(conn);
        }
        op(guard.as_mut().unwrap())
    }

    fn prune(conn: &Connection, now: u64) -> AppResult<()> {
        conn.execute(
            "DELETE FROM samples WHERE event=0 AND ts<?1",
            [now.saturating_sub(7 * DAY)],
        )?;
        conn.execute(
            "DELETE FROM samples WHERE event=1 AND ts<?1",
            [now.saturating_sub(30 * DAY)],
        )?;
        Ok(())
    }

    pub fn expire(&self) -> AppResult<()> {
        if !self.path.exists() {
            return Ok(());
        }
        self.with_db(|db| Self::prune(db, Local::now().timestamp_millis() as u64))
    }

    pub fn save(&self, sample: &Snapshot) -> AppResult<()> {
        let json = serde_json::to_string(sample)?;
        self.with_db(|db| {
            let tx = db.transaction()?;
            Self::prune(&tx, sample.reading.ts_ms)?;
            let pages: i64 = tx.query_row("SELECT page_count-freelist_count FROM pragma_page_count, pragma_freelist_count", [], |r| r.get(0))?;
            if pages >= MAX_PAGES - 256 {
                tx.execute("DELETE FROM samples WHERE ts IN (SELECT ts FROM samples WHERE event=0 ORDER BY ts LIMIT 512)", [])?;
            }
            tx.execute("INSERT OR REPLACE INTO samples(ts,event,data) VALUES(?,?,?)",
                params![sample.reading.ts_ms, sample.event, json])?;
            if sample.event {
                tx.execute("DELETE FROM samples WHERE event=1 AND ts IN (SELECT ts FROM samples WHERE event=1 ORDER BY ts DESC LIMIT -1 OFFSET 200)", [])?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    pub fn clear(&self) -> AppResult<()> {
        if !self.path.exists() {
            return Ok(());
        }
        self.with_db(|db| {
            db.execute_batch("DELETE FROM samples; VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")?;
            Ok(())
        })
    }

    // Timestamp cursor keeps pages stable while the recorder is still running.
    pub fn page(&self, before: Option<i64>, events_only: bool) -> AppResult<Vec<Snapshot>> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        self.with_db(|db| {
            let sql = if events_only {
                "SELECT data FROM samples WHERE ts<?1 AND event=1 ORDER BY ts DESC LIMIT ?2"
            } else {
                "SELECT data FROM samples WHERE ts<?1 ORDER BY ts DESC LIMIT ?2"
            };
            let mut stmt = db.prepare_cached(sql)?;
            let mut rows = stmt.query(params![before.unwrap_or(i64::MAX), PAGE])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                let json: String = row.get(0)?;
                out.push(serde_json::from_str(&json)?);
            }
            Ok(out)
        })
    }

    pub fn export(&self, events_only: bool) -> AppResult<String> {
        self.expire()?;
        let mut page = self.page(None, events_only)?;
        if page.is_empty() {
            return Err(AppError::NotFound("暂无内存快照".into()));
        }
        let dir = self.path.with_file_name("exports");
        fs::create_dir_all(&dir).map_err(io_error)?;
        let path = dir.join(format!(
            "WinDeck-memory-{}.csv",
            Local::now().format("%Y%m%d-%H%M%S-%3f")
        ));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(io_error)?;
        // Never hold the DB lock across file I/O, or load the entire week into RAM.
        let result = (|| -> AppResult<()> {
            let mut out = BufWriter::new(file);
            out.write_all(csv_header().as_bytes()).map_err(io_error)?;
            while let Some(last) = page.last() {
                for row in &page {
                    out.write_all(csv_row(row).as_bytes()).map_err(io_error)?;
                }
                if page.len() < PAGE {
                    break;
                }
                page = self.page(Some(last.reading.ts_ms as i64), events_only)?;
            }
            out.flush().map_err(io_error)?;
            Ok(())
        })();
        if let Err(err) = result {
            let _ = fs::remove_file(&path);
            return Err(err);
        }
        Ok(path.to_string_lossy().into_owned())
    }
}

fn csv_header() -> String {
    let mut h = String::from("\u{feff}local_time,unix_ms,level,reason,event,commit_B,limit_B,percent,remaining_B,peak_B,available_physical_B,paged_pool_B,nonpaged_pool_B,delta5m_B,delta30m_B,total_processes,measured_processes,visible_private_B,low_integrity");
    for (kind, n) in [("process", 12), ("app", 6), ("growth", 3)] {
        for i in 1..=n {
            for col in [
                "name",
                "pid",
                "start_filetime",
                "count",
                "private_B",
                "delta5m_B",
                "delta30m_B",
                "growing",
            ] {
                h.push_str(&format!(",{kind}{i}_{col}"));
            }
        }
    }
    h + "\r\n"
}

fn optional<T: ToString>(n: Option<T>) -> String {
    n.map(|x| x.to_string()).unwrap_or_default()
}

fn csv_usage(line: &mut String, row: Option<&Usage>) {
    let Some(p) = row else {
        line.push_str(",,,,,,,,");
        return;
    };
    let mut name = p.name.replace(['\t', '\n', '\r'], " ").replace('"', "\"\"");
    if name.trim_start().starts_with(['=', '+', '-', '@']) {
        name.insert(0, '\'');
    }
    line.push_str(&format!(
        ",\"{}\",{},{},{},{},{},{},{}",
        name,
        optional(p.pid),
        p.started.as_deref().unwrap_or(""),
        p.count,
        p.bytes,
        optional(p.delta5),
        optional(p.delta30),
        p.growing
    ));
}

fn csv_row(s: &Snapshot) -> String {
    let r = &s.reading;
    let time = Local
        .timestamp_millis_opt(r.ts_ms as i64)
        .single()
        .map(|t| t.format("%Y-%m-%d %H:%M:%S%.3f %:z").to_string())
        .unwrap_or_default();
    let mut line = format!(
        "{time},{},{},{},{},{},{},{:.3},{},{},{},{},{},{},{},{},{},{},{}",
        r.ts_ms,
        r.level,
        r.reason,
        s.event,
        r.commit,
        r.limit,
        r.percent(),
        r.remaining(),
        r.peak,
        r.available,
        r.paged,
        r.non_paged,
        optional(s.delta5),
        optional(s.delta30),
        s.total,
        s.measured,
        s.visible,
        s.low_integrity
    );
    for (rows, n) in [(&s.processes, 12), (&s.apps, 6), (&s.suspects, 3)] {
        for i in 0..n {
            csv_usage(&mut line, rows.get(i));
        }
    }
    line + "\r\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_limit_does_not_discard_ordinary_snapshots() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir_all(&dir).unwrap();
        let history = History::new(dir.clone());
        let mut sample = Snapshot::default();
        let start = Local::now().timestamp_millis() as u64 - 500_000;
        sample.reading.ts_ms = start;
        history.save(&sample).unwrap();
        sample.event = true;
        for n in 1..=202 {
            sample.reading.ts_ms = start + n * 1000;
            history.save(&sample).unwrap();
        }
        let oldest = history.page(Some((start + 4000) as i64), false).unwrap();
        assert_eq!(oldest.len(), 2);
        assert!(oldest[0].event && !oldest[1].event);
        let csv = fs::read_to_string(history.export(true).unwrap()).unwrap();
        assert_eq!(csv.lines().count(), 201);
        drop(history);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn retention_cursor_restart_and_safe_export() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir_all(&dir).unwrap();
        let history = History::new(dir.clone());
        assert!(history.page(None, false).unwrap().is_empty() && !history.path.exists());
        let now = Local::now().timestamp_millis() as u64;
        let mut sample = Snapshot::default();
        sample.reading.limit = 1024;
        sample.low_integrity = true;
        sample.processes.push(Usage {
            name: "=1+1.exe".into(),
            ..Default::default()
        });
        for (age, event) in [(31, true), (20, true), (8, false), (1, false), (0, false)] {
            sample.reading.ts_ms = now - age * DAY;
            sample.event = event;
            history.save(&sample).unwrap();
        }
        drop(history);
        let history = History::new(dir.clone());
        assert_eq!(history.page(None, false).unwrap().len(), 3);
        assert_eq!(history.page(Some(now as i64), false).unwrap().len(), 2);
        assert_eq!(
            history.page(None, true).unwrap()[0].reading.ts_ms,
            now - 20 * DAY
        );
        let csv = fs::read_to_string(history.export(false).unwrap()).unwrap();
        assert!(csv.starts_with('\u{feff}') && csv.contains("\"'=1+1.exe\""));
        assert_eq!(csv.lines().count(), 4);
        assert_eq!(csv.lines().nth(1).unwrap().split(',').nth(18), Some("true"));
        assert!(csv
            .lines()
            .all(|line| line.split(',').count() == 19 + 21 * 8));
        history.clear().unwrap();
        assert!(history.page(None, false).unwrap().is_empty());
        drop(history);
        fs::remove_dir_all(dir).unwrap();
    }
}
