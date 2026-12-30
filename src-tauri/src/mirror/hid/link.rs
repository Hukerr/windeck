//! Windows' Bluetooth link and an input subscription are distinct.
//! Endpoint names are only a hint for the setup UI. Never use a matching
//! name, BR/EDR connection or cached pairing to select an input destination.
use super::{WinResult, HSTRING};
use serde::Serialize;
use std::time::{Duration, Instant};
use windows::Devices::{
    Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice},
    Enumeration::{DeviceInformation, DeviceInformationCollection, DeviceInformationKind},
};

fn endpoints(selector: &HSTRING) -> WinResult<DeviceInformationCollection> {
    DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
        selector,
        None,
        DeviceInformationKind::AssociationEndpoint,
    )?
    .get()
}

fn iphone_hint(selector: WinResult<HSTRING>) -> WinResult<bool> {
    for info in endpoints(&selector?)? {
        if !info.Pairing()?.IsPaired()? {
            continue;
        }
        let name = info.Name()?.to_string_lossy().to_ascii_lowercase();
        if name.contains("iphone") || name.contains("ipad") {
            return Ok(true);
        }
    }
    Ok(false)
}

// Only opaque, short-lived handles cross the viewer boundary. A phone's
// name is for the user to choose, never for resolving a Bluetooth address.
#[derive(Clone, Serialize)]
pub(super) struct Phone {
    #[serde(skip)]
    pub id: HSTRING,
    pub key: String,
    pub name: String,
}

fn paired_phones(previous: &[Phone]) -> WinResult<Vec<Phone>> {
    let paired = BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?;
    let mut phones = Vec::new();
    for info in endpoints(&paired)? {
        let Ok(id) = info.Id() else { continue };
        let Ok(name) = info.Name() else { continue };
        let Ok(name) = evaluate(
            info.Pairing().and_then(|p| p.IsPaired()).unwrap_or(false),
            &name.to_string_lossy(),
        ) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if id.is_empty() || !(lower.contains("iphone") || lower.contains("ipad")) {
            continue;
        }
        let key = previous
            .iter()
            .find(|p| p.id == id && p.name == name)
            .map(|p| p.key.clone())
            .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
        phones.push(Phone { id, key, name });
    }
    // With indistinguishable names leave the choice to the phone, rather
    // than guessing based on Windows enumeration order.
    Ok(distinct(phones))
}

fn distinct(phones: Vec<Phone>) -> Vec<Phone> {
    phones
        .iter()
        .filter(|p| {
            phones
                .iter()
                .filter(|other| other.name.eq_ignore_ascii_case(&p.name))
                .count()
                == 1
        })
        .take(8)
        .cloned()
        .collect()
}

fn hint(has_pair: bool) -> &'static str {
    let connected = BluetoothConnectionStatus::Connected;
    if iphone_hint(BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(
        connected,
    ))
    .unwrap_or(false)
    {
        "leConnected"
    } else if iphone_hint(BluetoothDevice::GetDeviceSelectorFromConnectionStatus(
        connected,
    ))
    .unwrap_or(false)
    {
        "classicConnected"
    } else if has_pair {
        "bonded"
    } else {
        "pairing"
    }
}

// Read-only, after enabling Bluetooth. This does not initiate a connection.
#[derive(Default)]
pub(super) struct Hints {
    cached: Option<(Instant, &'static str)>,
    pub phones: Vec<Phone>,
}
impl Hints {
    pub(super) fn current(&mut self) -> &'static str {
        if let Some((at, phase)) = self.cached {
            if at.elapsed() < Duration::from_secs(3) {
                return phase;
            }
        }
        self.phones = paired_phones(&self.phones).unwrap_or_default();
        let phase = hint(!self.phones.is_empty());
        self.cached = Some((Instant::now(), phase));
        phase
    }
}

impl Phone {
    pub(super) fn validate(&self) -> WinResult<windows::Devices::Bluetooth::BluetoothDeviceId> {
        let paired = paired_phones(std::slice::from_ref(self))?;
        super::ensure(
            paired
                .iter()
                .any(|p| p.id == self.id && p.key == self.key && p.name == self.name),
        )?;
        let id = windows::Devices::Bluetooth::BluetoothDeviceId::FromId(&self.id)?;
        super::ensure(id.IsLowEnergyDevice()? && id.Id()? == self.id)?;
        Ok(id)
    }
}

fn endpoint_for(id: &HSTRING) -> WinResult<DeviceInformation> {
    // GattSession.DeviceId is an association endpoint ID. Query that exact
    // endpoint even when opening a BluetoothLEDevice handle is unavailable.
    let info = DeviceInformation::CreateFromIdAsyncWithKindAndAdditionalProperties(
        id,
        None,
        DeviceInformationKind::AssociationEndpoint,
    )?
    .get()?;
    super::ensure(info.Id()? == *id)?;
    Ok(info)
}

fn evaluate(paired: bool, name: &str) -> Result<String, &'static str> {
    if !paired {
        return Err("unverified");
    }
    let label: String = name.chars().filter(|c| !c.is_control()).take(64).collect();
    if label.trim().is_empty() {
        return Err("unknown");
    }
    Ok(label)
}

pub(super) fn subscriber_name(id: &HSTRING) -> Result<String, &'static str> {
    if id.is_empty() {
        return Err("verifyFailed");
    }
    let info = endpoint_for(id)
        .or_else(|_| {
            let device = BluetoothLEDevice::FromIdAsync(id)?.get()?;
            let info = device.DeviceInformation()?;
            super::ensure(info.Id()? == *id)?;
            Ok::<_, windows::core::Error>(info)
        })
        .map_err(|_| "verifyFailed")?;
    let paired = info
        .Pairing()
        .and_then(|p| p.IsPaired())
        .map_err(|_| "verifyFailed")?;
    evaluate(
        paired,
        &info.Name().map_err(|_| "unknown")?.to_string_lossy(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_name_is_ambiguous_and_private_ids_stay_native() {
        let phone = |name: &str| Phone {
            id: "private-address".into(),
            key: "opaque".into(),
            name: name.to_owned(),
        };
        let known = distinct(vec![phone("iPhone"), phone("iPHONE"), phone("test iPad")]);
        assert_eq!(known.len(), 1);
        assert_eq!(
            serde_json::to_value(&known).unwrap(),
            serde_json::json!([{"key":"opaque","name":"test iPad"}])
        );
    }

    #[test]
    fn only_paired_named_subscribers_can_be_confirmed() {
        assert_eq!(evaluate(false, "iPhone"), Err("unverified"));
        assert_eq!(evaluate(true, "\t\n "), Err("unknown"));
        assert_eq!(evaluate(true, "iPhone\n"), Ok("iPhone".into()));
        assert_eq!(subscriber_name(&HSTRING::new()), Err("verifyFailed"));
    }

    #[test]
    #[ignore = "Read-only Windows association endpoints, no advertising or outgoing connection"]
    fn system_links() {
        use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
        unsafe { RoInitialize(RO_INIT_MULTITHREADED).unwrap() };
        let connected = BluetoothConnectionStatus::Connected;
        let classic = iphone_hint(BluetoothDevice::GetDeviceSelectorFromConnectionStatus(
            connected,
        ))
        .unwrap();
        let le = iphone_hint(BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(
            connected,
        ))
        .unwrap();
        let mut matches = 0;
        for info in
            endpoints(&BluetoothLEDevice::GetDeviceSelectorFromPairingState(true).unwrap()).unwrap()
        {
            if info
                .Name()
                .unwrap()
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains("iphone")
            {
                let id = info.Id().unwrap();
                let same = endpoint_for(&id).unwrap();
                assert!(same.Pairing().unwrap().IsPaired().unwrap());
                assert!(subscriber_name(&id).is_ok());
                matches += 1;
            }
        }
        let start = Instant::now();
        let mut hints = Hints::default();
        let phase = hints.current();
        let mut count = 0;
        for phone in &hints.phones {
            phone.validate().expect("valid LE association");
            count += 1;
        }
        eprintln!("eligible BLE endpoints={count}, no connection requested");
        eprintln!(
            "classic={classic} le={le} same-ID checks={matches} display={phase} ({:?})",
            start.elapsed()
        );
        unsafe { RoUninitialize() };
    }
}
