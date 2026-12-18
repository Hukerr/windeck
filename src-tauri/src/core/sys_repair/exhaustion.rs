//! Interpret Resource-Exhaustion-Detector XML independently of the Windows display language.
use std::collections::HashMap;

use super::{
    extract_xml_attr, extract_xml_tag_text, format_event_time_local, CrashEventEntry, RawCrashRow,
};
use crate::core::types::{ExhaustionDetails, ExhaustionProcess};

pub(super) const PROVIDER: &str = "Microsoft-Windows-Resource-Exhaustion-Detector";
pub(super) const OPERATIONAL: &str = "Microsoft-Windows-Resource-Exhaustion-Detector/Operational";

fn number(xml: &str, tag: &str) -> Option<u64> {
    extract_xml_tag_text(xml, tag)?.parse().ok()
}

// Slice before unescaping. A process name must not be interpreted as XML markup.
fn ranked(xml: &str) -> Vec<ExhaustionProcess> {
    let Some((_, info)) = xml.split_once("<ProcessInfo>") else {
        return Vec::new();
    };
    let info = info.split("</ProcessInfo>").next().unwrap_or_default();
    let mut rows: Vec<_> = info
        .split("<Process_")
        .skip(1)
        .take(12)
        .filter_map(|body| {
            let name = extract_xml_tag_text(body, "Name")?;
            let name = name.rsplit(['/', '\\']).next()?.trim();
            let pid = u32::try_from(number(body, "ID")?).ok()?;
            let bytes = number(body, "CommitCharge")?;
            if pid == 0 || bytes == 0 || name.is_empty() {
                return None;
            }
            Some(ExhaustionProcess {
                name: name.to_owned(),
                pid,
                bytes,
                started: extract_xml_tag_text(body, "CreationTime")
                    .map(|t| format_event_time_local(&t)),
            })
        })
        .collect();
    rows.sort_by_key(|p| std::cmp::Reverse(p.bytes));
    rows
}

pub(super) fn incidents(rows: Vec<RawCrashRow>) -> Vec<CrashEventEntry> {
    let mut groups = HashMap::<String, Vec<RawCrashRow>>::new();
    for (index, row) in rows.into_iter().enumerate() {
        if !row.src.eq_ignore_ascii_case(PROVIDER) || !matches!(row.ev_id, 1003 | 1008 | 2004) {
            continue;
        }
        let key = extract_xml_attr(&row.msg, "Correlation", "ActivityID")
            .and_then(|s| uuid::Uuid::parse_str(&s).ok())
            .filter(|u| !u.is_nil())
            .map(|u| u.to_string())
            .unwrap_or_else(|| {
                match (
                    number(&row.msg, "SystemCommitCharge"),
                    number(&row.msg, "SystemCommitLimit"),
                ) {
                    (Some(used), Some(limit)) if !row.ts.is_empty() => {
                        format!("{}-{used}-{limit}", row.ts)
                    }
                    _ => format!("single-{index}"),
                }
            });
        groups.entry(key).or_default().push(row);
    }
    groups
        .into_iter()
        .map(|(key, mut rows)| {
            // Prefer the timestamp/counters at exhaustion, before Windows attempted diagnosis.
            rows.sort_by_key(|r| match r.ev_id {
                1003 => 0,
                2004 => 1,
                _ => 2,
            });
            let first = &rows[0];
            let confirmed = first.ev_id != 1008;
            let mut ids: Vec<_> = rows.iter().map(|r| r.ev_id).collect();
            ids.dedup();
            let processes = rows
                .iter()
                .find(|r| r.ev_id == 2004)
                .map(|r| ranked(&r.msg))
                .unwrap_or_default();
            let title = if confirmed {
                "系统可提交内存耗尽"
            } else {
                "Windows 内存耗尽诊断失败"
            };
            let advice = if !confirmed {
                "单独的诊断失败记录无法证明内存耗尽。"
            } else if processes.is_empty() {
                "Windows 未提供进程排名，无法确定原因。可对照故障前的内存快照。"
            } else {
                "排名仅反映当时的提交量。请结合故障前的增长趋势判断，闪退的应用也可能只是受影响。"
            };
            let memory = ExhaustionDetails {
                ids,
                processes,
                commit: rows
                    .iter()
                    .find_map(|r| number(&r.msg, "SystemCommitCharge")),
                limit: rows
                    .iter()
                    .find_map(|r| number(&r.msg, "SystemCommitLimit"))
                    .filter(|n| *n > 0),
                error_code: rows.iter().find_map(|r| number(&r.msg, "ErrorCode")),
                ts_ms: extract_xml_attr(&first.msg, "TimeCreated", "SystemTime")
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(&s).ok())
                    .map(|dt| dt.timestamp_millis()),
            };
            CrashEventEntry {
                id: format!("memory-{key}"),
                timestamp: first.ts.clone(),
                category: "memory".into(),
                category_label: if confirmed {
                    "内存耗尽"
                } else {
                    "诊断失败"
                }
                .into(),
                source: PROVIDER.into(),
                event_id: first.ev_id,
                title: title.into(),
                stop_code: None,
                stop_name: None,
                suspected_module: None,
                friendly_advice: advice.into(),
                raw_message: String::new(),
                memory: Some(memory),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: u32, activity: &str, body: &str) -> RawCrashRow {
        RawCrashRow {
            cat: "memory", ts: "2026-01-01 00:00:00".into(), ev_id: id, src: PROVIDER.into(),
            msg: format!("<Event><System><TimeCreated SystemTime='2026-01-01T00:00:00Z'/><Correlation ActivityID='{{{activity}}}'/></System><UserData>{body}</UserData></Event>"),
        }
    }

    #[test]
    fn combines_channels_without_attributing_unrelated_failures() {
        let a = uuid::Uuid::new_v4().to_string();
        let b = uuid::Uuid::new_v4().to_string();
        let usage = "<SystemCommitCharge>136584232960</SystemCommitCharge><SystemCommitLimit>136647344128</SystemCommitLimit>";
        let rows = incidents(vec![
            row(1008, &b, "<ErrorData><ErrorCode>2147942487</ErrorCode></ErrorData>"),
            row(1003, &a, usage), row(1003, &b, usage),
            row(2004, &a, "<ProcessInfo><Process_1><Name>x&amp;y.exe</Name><ID>20</ID><CommitCharge>107520372736</CommitCharge></Process_1><Process_2><Name></Name><ID>0</ID><CommitCharge>0</CommitCharge></Process_2></ProcessInfo>"),
            row(1008, "", ""),
        ]);
        assert_eq!(rows.len(), 3);
        let details = |key: &str| {
            rows.iter()
                .find(|r| r.id.ends_with(key))
                .unwrap()
                .memory
                .as_ref()
                .unwrap()
        };
        let one = details(&a);
        assert_eq!(one.ids, [1003, 2004]);
        assert_eq!(one.processes.len(), 1);
        assert_eq!(one.processes[0].name, "x&y.exe");
        assert_eq!(one.processes[0].bytes, 107520372736);
        let two = details(&b);
        assert_eq!(two.ids, [1003, 1008]);
        assert_eq!(two.limit.unwrap() - two.commit.unwrap(), 63111168);
        assert!(two.processes.is_empty() && two.error_code == Some(2147942487));
        assert_eq!(rows.iter().filter(|e| e.event_id == 1008).count(), 1);
    }
}
