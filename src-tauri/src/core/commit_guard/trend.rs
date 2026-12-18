//! Thirty minutes of bounded, in-memory baselines. Only ranked rows go to disk.
use std::collections::{HashMap, VecDeque};

use super::{Reading, Snapshot, Usage, MIB};
use crate::core::cpu_guard::RawProcSample;

const MINUTE: u64 = 60_000;
const STEP: u64 = 15_000;

struct Frame {
    ts: u64,
    commit: u64,
    // Keep every process, including ones that are still too small for the top 12.
    processes: Vec<(u32, u64, u64)>,
    apps: HashMap<String, u64>,
}

#[derive(Default)]
pub(super) struct Trends(VecDeque<Frame>);

struct Windows<'a> {
    // One-minute checkpoints up to five minutes, then five-minute checkpoints.
    frames: [Option<&'a Frame>; 10],
}

impl Windows<'_> {
    fn changes(
        &self,
        current: u64,
        get: impl Fn(&Frame) -> Option<u64>,
    ) -> (Option<i64>, Option<i64>, bool) {
        let values = self.frames.map(|f| f.and_then(&get));
        let delta = |old: u64| current as i64 - old as i64;
        let short = values[4].map(delta);
        let long = values[9].map(delta);
        let sustained = |steps: &[Option<u64>]| {
            let mut last = current;
            let mut rises = 0;
            for &value in steps {
                let Some(prev) = value else { return false };
                if last >= prev + 8 * MIB {
                    rises += 1;
                }
                if prev > last + 64 * MIB {
                    return false;
                }
                last = prev;
            }
            rises >= steps.len() - 1
        };
        let growing = (short.is_some_and(|d| d >= (512 * MIB) as i64) && sustained(&values[..5]))
            || (long.is_some_and(|d| d >= (2048 * MIB) as i64) && sustained(&values[4..]));
        (short, long, growing)
    }
}

impl Trends {
    fn windows(&self, now: u64) -> Windows<'_> {
        let frames = [1, 2, 3, 4, 5, 10, 15, 20, 25, 30].map(|mins| {
            let target = now.checked_sub(mins * MINUTE)?;
            let pos = self.0.partition_point(|frame| frame.ts <= target);
            self.0
                .get(pos.checked_sub(1)?)
                .filter(|frame| target - frame.ts <= STEP + 5000)
        });
        Windows { frames }
    }

    pub(super) fn snapshot(
        &mut self,
        reading: Reading,
        raw: Vec<RawProcSample>,
    ) -> (Snapshot, Vec<Usage>) {
        let now = reading.ts_ms;
        // Do not interpolate over a sleep/resume, an invalid counter or a clock change.
        if self
            .0
            .back()
            .is_some_and(|f| now < f.ts || now - f.ts > 2 * STEP + 5000)
        {
            self.0.clear();
        }
        let windows = self.windows(now);
        let (delta5, delta30, _) = windows.changes(reading.commit, |frame| Some(frame.commit));
        let mut groups: HashMap<String, Usage> = HashMap::new();
        let mut rows = Vec::with_capacity(raw.len());
        let mut keys = Vec::with_capacity(raw.len());
        let mut visible = 0;
        let total = raw.len();
        for p in raw {
            if p.pid == 0 || p.commit_bytes == 0 {
                continue;
            }
            let bytes = p.commit_bytes;
            visible += bytes;
            let name = p.name;
            let app = groups.entry(name.to_lowercase()).or_insert_with(|| Usage {
                name: name.clone(),
                ..Usage::default()
            });
            app.bytes += bytes;
            app.count += 1;
            let (delta5, delta30, growing) = if p.create_time != 0 {
                keys.push((p.pid, p.create_time, bytes));
                windows.changes(bytes, |frame| {
                    let i = frame.processes.binary_search_by_key(&p.pid, |r| r.0).ok()?;
                    let (_, start, prev) = frame.processes[i];
                    (start == p.create_time).then_some(prev)
                })
            } else {
                // A fallback snapshot can lack creation time. Never compare by PID alone.
                (None, None, false)
            };
            rows.push(Usage {
                name,
                pid: Some(p.pid),
                started: (p.create_time != 0).then(|| p.create_time.to_string()),
                count: 1,
                bytes,
                delta5,
                delta30,
                growing,
            });
        }
        for (key, group) in &mut groups {
            (group.delta5, group.delta30, group.growing) =
                windows.changes(group.bytes, |f| f.apps.get(key).copied());
        }
        if self.0.back().is_none_or(|prev| now - prev.ts >= STEP) {
            keys.sort_unstable_by_key(|p| p.0);
            self.0.push_back(Frame {
                ts: now,
                commit: reading.commit,
                processes: keys,
                apps: groups.iter().map(|(k, g)| (k.clone(), g.bytes)).collect(),
            });
            while self.0.front().is_some_and(|f| now - f.ts > 31 * MINUTE) {
                self.0.pop_front();
            }
        }
        let mut apps: Vec<_> = groups.into_values().collect();
        apps.sort_unstable_by_key(|g| std::cmp::Reverse(g.bytes));
        rows.sort_unstable_by_key(|p| std::cmp::Reverse(p.bytes));
        // Keep rapidly growing small processes visible even outside the size ranking.
        let mut suspects: Vec<_> = rows
            .iter()
            .chain(&apps)
            .filter(|p| p.growing)
            .cloned()
            .collect();
        suspects.sort_by_key(|p| std::cmp::Reverse(p.delta5.max(p.delta30)));
        suspects.truncate(3);
        apps.truncate(6);
        let processes = rows.iter().take(12).cloned().collect();
        (
            Snapshot {
                reading,
                delta5,
                delta30,
                total,
                measured: rows.len(),
                #[cfg(windows)]
                low_integrity: crate::core::system_info::is_low_integrity(),
                #[cfg(not(windows))]
                low_integrity: false,
                visible,
                processes,
                apps,
                suspects,
                event: false,
            },
            rows,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: u32, start: u64, mb: u64) -> RawProcSample {
        RawProcSample {
            pid,
            create_time: start,
            name: if pid == 1 { "App.exe" } else { "app.exe" }.into(),
            commit_bytes: mb * MIB,
            cpu_time_100ns: 0,
            working_set_bytes: 1,
            working_set_private_bytes: 1,
            io_bytes: 0,
        }
    }

    #[test]
    fn identity_grouping_sustained_growth_and_resume() {
        let mut trends = Trends::default();
        let reading = |step| Reading {
            ts_ms: (step + 1) * STEP,
            commit: (1000 + step * 40) * MIB,
            ..Default::default()
        };
        for i in 0..=120 {
            let (s, _) =
                trends.snapshot(reading(i), vec![proc(1, 90, 10 + i * 40), proc(2, 100, 5)]);
            assert_eq!(s.apps.len(), 1);
            assert_eq!(s.apps[0].bytes, (15 + i * 40) * MIB);
            assert_eq!(s.processes[0].growing, i >= 20);
            if i == 120 {
                assert_eq!(s.delta5, Some((800 * MIB) as i64));
                assert_eq!(s.processes[0].delta30, Some((4800 * MIB) as i64));
            }
        }
        let (s, _) = trends.snapshot(reading(121), vec![proc(1, 91, 8000), proc(2, 0, 100)]);
        assert!(s.processes.iter().all(|p| p.delta5.is_none() && !p.growing));
        let (s, _) = trends.snapshot(reading(130), vec![proc(1, 91, 9000)]);
        assert!(s.delta5.is_none() && s.apps[0].delta5.is_none());
    }

    #[test]
    fn single_spike_is_not_a_leak_and_ranking_is_by_private_bytes() {
        let mut trends = Trends::default();
        for i in 0..=20 {
            let mut raw: Vec<_> = (1..=16).map(|n| proc(n, 1, 2000)).collect();
            raw.push(proc(30, 2, 1 + i * 30));
            raw.push(proc(31, 3, if i < 18 { 10 } else { 5000 }));
            let (s, _) = trends.snapshot(
                Reading {
                    ts_ms: i * STEP,
                    ..Default::default()
                },
                raw,
            );
            if i == 20 {
                assert_eq!(s.processes.len(), 12);
                assert_eq!(s.processes[0].pid, Some(31));
                assert!(!s.processes[0].growing);
                assert!(s.suspects.iter().any(|p| p.pid == Some(30)));
            }
        }
    }
}
