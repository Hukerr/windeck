//! Optional, session-only tray alerts. The first read establishes a baseline.
//! A missing/offline sample never implies a completed cycle or cleared fault.
use super::{Command, Controller, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

const INTERVAL: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Sample {
    status: Option<u64>,
    fault: Option<u64>,
    detergent: Option<bool>,
    softener: Option<bool>,
}

#[derive(Default)]
pub(super) struct Watch {
    id: Uuid,
    english: bool,
    last: Option<Instant>,
    previous: HashMap<String, Sample>,
}

impl Watch {
    fn observe(&mut self, devices: &[Value]) -> Vec<&'static str> {
        let mut messages = Vec::new();
        let text = |zh, en| if self.english { en } else { zh };
        self.previous
            .retain(|key, _| devices.iter().any(|d| d["key"] == *key));
        for d in devices {
            if d["online"] != true || !d["issue"].is_null() {
                continue;
            }
            let Some(key) = d["key"].as_str() else {
                continue;
            };
            let last = self.previous.entry(key.into()).or_default();
            let washer = d["washer"].is_object();
            let fault = d["fault"].as_u64();
            if let Some(code) = fault {
                if last.fault.is_some_and(|v| v != code) && code != 0 {
                    messages.push(if washer {
                        text("洗衣机报告故障", "Washer fault")
                    } else {
                        if d["generic"].is_object() {
                            text("米家设备报告故障", "Xiaomi Home device fault")
                        } else {
                            text("电热水瓶报告故障", "Dispenser fault")
                        }
                    });
                }
                last.fault = Some(code);
            }
            if let Some(status) = d["status"].as_u64() {
                if fault == Some(0) {
                    if washer && status == 5 && matches!(last.status, Some(2 | 3)) {
                        messages.push(text("洗衣完成，请及时取出衣物", "Laundry is ready"));
                    } else if !washer
                        && !d["generic"].is_object()
                        && last.status == Some(2)
                        && matches!(status, 3..=6 | 8)
                    {
                        messages.push(text("电热水瓶已结束加热", "Water heating finished"));
                    }
                }
                last.status = Some(status);
            }
            for (field, low, message) in [
                (
                    "detergentLow",
                    &mut last.detergent,
                    text("洗衣液不足", "Detergent is low"),
                ),
                (
                    "softenerLow",
                    &mut last.softener,
                    text("柔顺剂不足", "Softener is low"),
                ),
            ] {
                if let Some(now) = d["washer"][field].as_bool() {
                    if low.replace(now) == Some(false) && now {
                        messages.push(message);
                    }
                }
            }
        }
        self.last = Some(Instant::now());
        messages
    }
}

impl Controller {
    pub(crate) fn sync_layout(&self, layout: &crate::core::types::DashboardLayoutConfig) {
        if !layout.widgets.iter().any(|w| w.kind == "mijia") {
            if let Some(mut state) = self.data.try_lock() {
                state.invalidate_bridge();
            }
            self.stop_alerts();
        }
    }

    pub(super) fn stop_alerts(&self) {
        self.alerts.lock().take();
    }

    pub(super) fn alert_language(&self) -> Option<bool> {
        self.alerts.lock().as_ref().map(|w| w.english)
    }

    pub(super) fn observe(&self, devices: &[Value]) -> bool {
        let mut guard = self.alerts.lock();
        let Some(watch) = guard.as_mut() else {
            return false;
        };
        let messages = watch.observe(devices);
        if !messages.is_empty() {
            let title = if watch.english {
                "WinDeck · Xiaomi Home"
            } else {
                "WinDeck · 米家"
            };
            crate::core::ip_guard::send_windows_balloon(title, &messages.join(" · "), false, false);
        }
        true
    }

    pub(super) fn set_alerts(self: &Arc<Self>, enabled: bool, english: bool) -> Result<Value> {
        let mut state = self.data.try_lock().ok_or("busy")?;
        state.invalidate_bridge();
        if !enabled {
            self.stop_alerts();
            return Ok(Value::Null);
        }
        if state.session.is_none() {
            return Err("session");
        }
        let id = Uuid::new_v4();
        let mut watch = Watch {
            id,
            english,
            ..Default::default()
        };
        watch.observe(&state.last_view);
        *self.alerts.lock() = Some(watch);
        let weak = Arc::downgrade(self);
        std::thread::Builder::new()
            .name("mijia-alerts".into())
            .spawn(move || loop {
                std::thread::sleep(INTERVAL);
                let Some(controller) = weak.upgrade() else {
                    break;
                };
                let Ok(_work) = crate::quietshift::Work::begin() else {
                    // A cancelled transfer can resume this host.
                    continue;
                };
                let result = controller.run(Command::Monitor(id), &super::http::System);
                if matches!(result, Err("stopped" | "session")) {
                    break;
                }
            })
            .map_err(|_| {
                self.stop_alerts();
                "system"
            })?;
        Ok(Value::Null)
    }

    pub(super) fn due(&self, id: Uuid) -> Result<bool> {
        let guard = self.alerts.lock();
        let watch = guard.as_ref().filter(|w| w.id == id).ok_or("stopped")?;
        Ok(watch
            .last
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(45)))
    }
}

#[test]
fn alert_transitions_ignore_offline_and_duplicate_samples() {
    use serde_json::json;
    let mut watch = Watch::default();
    let mut wash =
        json!({"key":"w", "online":true, "washer":{"softenerLow":false}, "fault":0, "status":3});
    let mut water = json!({"key":"k", "online":true, "fault":0, "status":2});
    assert!(watch.observe(&[wash.clone(), water.clone()]).is_empty());
    wash["online"] = json!(false);
    wash["status"] = json!(5);
    water["status"] = json!(6);
    assert_eq!(
        watch.observe(&[wash.clone(), water.clone()]),
        ["电热水瓶已结束加热"]
    );
    wash["online"] = json!(true);
    wash["washer"]["softenerLow"] = json!(true);
    water["fault"] = json!(3);
    assert_eq!(
        watch.observe(&[wash.clone(), water.clone()]),
        ["洗衣完成，请及时取出衣物", "柔顺剂不足", "电热水瓶报告故障"]
    );
    assert!(watch.observe(&[wash, water]).is_empty());
}
