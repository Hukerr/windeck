//! Read only Codex's diagnostic event times. Never return log bodies or thread IDs.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::core::error::AppResult;
use crate::core::store::Store;

const MATCH_EVENTS: &str = "
    SELECT ts, sum(target = 'codex_core::responses_retry'), sum(target = 'codex_core::client')
    FROM logs
    WHERE ts BETWEEN ?1 AND ?2 AND level IN ('WARN', 'ERROR')
      AND ((target = 'codex_core::responses_retry'
            AND instr(feedback_log_body, 'retrying response stream') > 0
            AND instr(feedback_log_body, 'error_kind=\"stream\"') > 0)
        OR (target = 'codex_core::client'
            AND instr(feedback_log_body, 'falling back to HTTP') > 0
            AND instr(feedback_log_body, 'reason=\"stream\"') > 0))
    GROUP BY ts";

#[derive(Default, Clone, Copy)]
pub(super) struct Counts {
    retries: u32,
    fallbacks: u32,
}

pub(super) type Timeline = BTreeMap<i64, Counts>;

pub struct Episode {
    pub start: i64,
    pub end: i64,
    pub retries: u32,
    pub fallbacks: u32,
}

fn log_path() -> Option<PathBuf> {
    let home = std::env::var_os("CODEX_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".codex")))?;
    // Codex versions its log database independently from its conversation database.
    let version = home
        .read_dir()
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            name.to_str()?
                .strip_prefix("logs_")?
                .strip_suffix(".sqlite")?
                .parse::<u32>()
                .ok()
        })
        .max()?;
    Some(home.join(format!("logs_{version}.sqlite")))
}

fn query(conn: &Connection, since: i64, now: i64) -> rusqlite::Result<Timeline> {
    let mut statement = conn.prepare(MATCH_EVENTS)?;
    let rows = statement.query_map([since, now], |row| {
        Ok((
            row.get(0)?,
            Counts {
                retries: row.get(1)?,
                fallbacks: row.get(2)?,
            },
        ))
    })?;
    rows.collect()
}

fn group(timeline: Timeline) -> Vec<Episode> {
    let mut episodes = Vec::<Episode>::new();
    for (at, counts) in timeline {
        if let Some(previous) = episodes.last_mut().filter(|prev| at - prev.end <= 60) {
            previous.end = at;
            previous.retries += counts.retries;
            previous.fallbacks += counts.fallbacks;
        } else {
            episodes.push(Episode {
                start: at,
                end: at,
                retries: counts.retries,
                fallbacks: counts.fallbacks,
            });
        }
    }
    episodes
}

/// Missing, locked or incompatible databases are different from zero matching events.
pub(super) fn read(since: i64, now: i64) -> Option<Timeline> {
    let conn = Connection::open_with_flags(log_path()?, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    conn.busy_timeout(Duration::from_millis(200)).ok()?;
    query(&conn, since, now).ok()
}

impl Store {
    /// The source can rotate even within a day. Keep the maximum counts observed in
    /// each second so overlapping reads cannot multiply retries or lose older ones.
    pub(super) fn record_stream_events(
        tx: &rusqlite::Transaction<'_>,
        timeline: &Timeline,
    ) -> AppResult<()> {
        if timeline.is_empty() {
            return Ok(());
        }
        let mut save = tx.prepare(
            "INSERT INTO codex_stream_events (at, retries, fallbacks) VALUES (?1, ?2, ?3)
                 ON CONFLICT(at) DO UPDATE SET
                    retries = max(retries, excluded.retries),
                    fallbacks = max(fallbacks, excluded.fallbacks)
                 WHERE retries < excluded.retries OR fallbacks < excluded.fallbacks",
        )?;
        for (&at, counts) in timeline {
            save.execute((at, counts.retries, counts.fallbacks))?;
        }
        Ok(())
    }

    pub(super) fn stream_episodes(
        &self,
        mut timeline: Timeline,
        now: i64,
    ) -> AppResult<Vec<Episode>> {
        self.with_transaction(|tx| {
            let mut statement = tx.prepare(
                "SELECT at, retries, fallbacks FROM codex_stream_events WHERE at BETWEEN ?1 AND ?2",
            )?;
            let mut rows = statement.query([now - super::DAY, now])?;
            while let Some(row) = rows.next()? {
                let counts = timeline.entry(row.get(0)?).or_default();
                counts.retries = counts.retries.max(row.get(1)?);
                counts.fallbacks = counts.fallbacks.max(row.get(2)?);
            }
            Ok(())
        })?;
        Ok(group(timeline))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_retry_bursts_and_excludes_unrelated_warnings() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            r#"CREATE TABLE logs(id INTEGER PRIMARY KEY, ts, level, target, feedback_log_body);
               INSERT INTO logs(ts, level, target, feedback_log_body) VALUES
                (1, 'WARN', 'codex_core::responses_retry', 'retrying response stream error_kind="stream"'),
                (100, 'WARN', 'codex_core::responses_retry', 'retrying response stream retries=1 error_kind="stream"'),
                (101, 'WARN', 'codex_core::responses_retry', 'retrying response stream error_kind="overloaded"'),
                (105, 'WARN', 'other', 'retrying response stream error_kind="stream"'),
                (107, 'WARN', 'codex_core::responses_retry', 'retrying response stream error_kind="stream"'),
                (167, 'WARN', 'codex_core::client', 'falling back to HTTP reason="stream"'),
                (228, 'WARN', 'codex_core::responses_retry', 'retrying response stream error_kind="stream"'),
                (301, 'WARN', 'codex_core::client', 'falling back to HTTP reason="stream"');"#,
        )
        .unwrap();
        let result = group(query(&db, 50, 300).unwrap());
        assert_eq!(result.len(), 2);
        let first = &result[0];
        assert_eq!(
            (first.start, first.end, first.retries, first.fallbacks),
            (100, 167, 2, 1)
        );
        assert_eq!((result[1].start, result[1].end), (228, 228));
    }

    #[test]
    fn rotated_source_and_overlapping_reads_preserve_counts() {
        let store = Store::open_in_memory().unwrap();
        let first = Counts {
            retries: 2,
            fallbacks: 0,
        };
        let second = Counts {
            retries: 1,
            fallbacks: 1,
        };
        let all = Timeline::from([(100, first), (105, second)]);
        store
            .with_transaction(|tx| {
                Store::record_stream_events(tx, &all)?;
                Store::record_stream_events(tx, &all)
            })
            .unwrap();
        let after_rotation = Timeline::from([(105, second)]);
        let episodes = store.stream_episodes(after_rotation, 110).unwrap();
        assert_eq!(episodes.len(), 1);
        assert_eq!((episodes[0].retries, episodes[0].fallbacks), (3, 1));
        assert!(store
            .stream_episodes(Timeline::new(), super::super::DAY + 110)
            .unwrap()
            .is_empty());
    }
}
