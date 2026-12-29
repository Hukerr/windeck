//! A user-initiated, bounded outbound BLE request to an existing bond.
//! Windows may establish a GATT link, but only the phone can subscribe to HID.
use super::{ensure, link::Phone, Peer, WinResult};
use serde::Serialize;
use std::time::{Duration, Instant};
use windows::{
    Devices::Bluetooth::GenericAttributeProfile::{GattSession, GattSessionStatus},
    Foundation::{AsyncStatus, IAsyncOperation},
};

pub(super) const LIMIT: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Progress {
    #[default]
    Idle,
    Connecting,
    Linked,
    Stale,
    Unavailable,
    TimedOut,
    NoInput,
}
impl Progress {
    pub fn pending(self) -> bool {
        matches!(self, Self::Connecting | Self::Linked)
    }
}

// Keep this handle on the HID worker. Never open a remote service, read
// remote characteristics, pair the device, or send anything through it.
enum Lease {
    Opening(IAsyncOperation<GattSession>),
    Open(GattSession),
    #[cfg(test)]
    Simulated(bool),
}
impl Drop for Lease {
    fn drop(&mut self) {
        match self {
            Self::Opening(op) => {
                if op.Status() == Ok(AsyncStatus::Started) {
                    let _ = op.Cancel();
                }
            }
            #[cfg(test)]
            Self::Simulated(_) => (),
            Self::Open(session) => {
                let _ = session.SetMaintainConnection(false);
                let _ = session.Close();
            }
        }
    }
}
impl Lease {
    fn connected(&mut self, phone: &Phone) -> WinResult<bool> {
        if let Self::Opening(op) = self {
            if op.Status()? == AsyncStatus::Started {
                return Ok(false);
            }
            let session = op.GetResults()?;
            ensure(session.DeviceId()?.Id()? == phone.id && session.CanMaintainConnection()?)?;
            session.SetMaintainConnection(true)?;
            *self = Self::Open(session);
        }
        match self {
            Self::Open(session) => Ok(session.SessionStatus()? == GattSessionStatus::Active),
            #[cfg(test)]
            Self::Simulated(connected) => Ok(*connected),
            _ => Ok(false),
        }
    }
}

struct Attempt {
    phone: Phone,
    started: Instant,
    lease: Lease,
    linked: bool,
    subscribed: bool,
}

#[derive(Default)]
pub(super) struct Reconnect {
    attempt: Option<Attempt>,
    pub progress: Progress,
    wrong_phone: bool,
}

fn progress(elapsed: Duration, linked: bool, connected: bool) -> Progress {
    match (elapsed >= LIMIT, linked || connected, connected) {
        (true, true, _) => Progress::NoInput,
        (true, false, _) => Progress::TimedOut,
        (false, _, true) => Progress::Linked,
        _ => Progress::Connecting,
    }
}

impl Reconnect {
    pub fn start(&mut self, phone: Phone) {
        let Ok(id) = phone.validate() else {
            self.progress = Progress::Stale;
            return;
        };
        let Ok(op) = GattSession::FromDeviceIdAsync(&id) else {
            self.progress = Progress::Unavailable;
            return;
        };
        self.attempt = Some(Attempt {
            phone,
            started: Instant::now(),
            lease: Lease::Opening(op),
            linked: false,
            subscribed: false,
        });
        self.progress = Progress::Connecting;
    }

    pub fn tick(&mut self, peer: &mut Peer) {
        // Never mistake an unrelated subscription for the phone chosen
        // for this attempt. Restarting discovery resets the selection.
        if peer.phase == "paired" && self.attempt.as_ref().is_some_and(|a| a.phone.id != peer.id) {
            self.attempt = None;
            self.progress = Progress::Idle;
            self.wrong_phone = true;
        }
        if self.wrong_phone && peer.phase != "starting" {
            *peer = Peer::new("different");
            return;
        }
        let Some(attempt) = self.attempt.as_mut() else {
            if peer.phase == "paired" {
                self.progress = Progress::Idle;
            }
            return;
        };
        if peer.phase == "paired" && peer.id == attempt.phone.id {
            // A verified subscriber is independent evidence. Retain an open
            // lease for this connection only. Never reconnect after HID loss.
            self.progress = Progress::Idle;
            attempt.subscribed = true;
            return;
        }
        if attempt.subscribed || peer.phase == "multiple" {
            *self = Self::default();
            return;
        }
        let elapsed = attempt.started.elapsed();
        self.progress = if elapsed >= LIMIT {
            progress(elapsed, attempt.linked, false)
        } else {
            match attempt.lease.connected(&attempt.phone) {
                Ok(connected) => {
                    attempt.linked |= connected;
                    progress(elapsed, attempt.linked, connected)
                }
                Err(_) => Progress::Unavailable,
            }
        };
        if !self.progress.pending() {
            self.attempt = None;
        }
    }

    pub fn seconds_left(&self) -> u8 {
        self.attempt
            .as_ref()
            .filter(|_| self.progress.pending())
            .map_or(0, |attempt| {
                LIMIT
                    .as_secs()
                    .saturating_sub(attempt.started.elapsed().as_secs()) as u8
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn connection(active: bool) -> Reconnect {
        Reconnect {
            attempt: Some(Attempt {
                phone: Phone {
                    id: "wanted".into(),
                    key: "nonce".into(),
                    name: "iPhone".into(),
                },
                started: Instant::now(),
                lease: Lease::Simulated(active),
                linked: false,
                subscribed: false,
            }),
            progress: Progress::Connecting,
            wrong_phone: false,
        }
    }
    fn subscriber(id: &str) -> Peer {
        Peer {
            id: id.into(),
            name: "iPhone".into(),
            mask: 15,
            ..Peer::new("paired")
        }
    }

    #[test]
    fn only_exact_subscriber_can_complete_an_attempt() {
        let mut link = connection(true);
        let mut waiting = Peer::new("classicConnected");
        link.tick(&mut waiting);
        assert_eq!(link.progress, Progress::Linked);
        assert_eq!(waiting.mask, 0);
        assert!(link.seconds_left() > 0);
        let mut right = subscriber("wanted");
        link.tick(&mut right);
        assert_eq!(right.mask, 15);
        assert_eq!(link.progress, Progress::Idle);
        assert_eq!(link.seconds_left(), 0);
        link.tick(&mut waiting);
        assert!(link.attempt.is_none());

        let mut other = subscriber("other");
        let mut link = connection(true);
        link.tick(&mut other);
        assert_eq!(other.phase, "different");
        assert_eq!(other.mask, 0);
        assert!(link.attempt.is_none());
        link.tick(&mut right);
        assert_eq!(right.phase, "different");
    }

    #[test]
    fn releases_lease_when_time_runs_out_or_more_devices_arrive() {
        for linked in [true, false] {
            let mut link = connection(linked);
            let mut waiting = Peer::new("classicConnected");
            link.tick(&mut waiting);
            link.attempt.as_mut().unwrap().started -= LIMIT;
            link.tick(&mut waiting);
            assert_eq!(
                link.progress,
                if linked {
                    Progress::NoInput
                } else {
                    Progress::TimedOut
                }
            );
            assert!(link.attempt.is_none());
            assert_eq!(link.seconds_left(), 0);
            assert_eq!(waiting.mask, 0);
        }
        let mut link = connection(true);
        link.tick(&mut Peer::new("multiple"));
        assert!(link.attempt.is_none());
    }

    #[test]
    fn link_without_input_has_a_distinct_timeout() {
        let early = LIMIT - Duration::from_millis(1);
        assert_eq!(progress(early, false, false), Progress::Connecting);
        assert_eq!(progress(early, false, true), Progress::Linked);
        assert_eq!(progress(LIMIT, false, false), Progress::TimedOut);
        assert_eq!(progress(LIMIT, true, false), Progress::NoInput);
        assert!(!progress(LIMIT, true, true).pending());
    }
}
