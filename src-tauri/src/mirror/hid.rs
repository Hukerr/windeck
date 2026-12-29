//! HID over GATT. No global keyboard/mouse hook, clipboard or broadcast input.
use super::{map::MAP, Result};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicI32, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
use windows::{
    core::{Result as WinResult, HSTRING},
    Devices::{
        Bluetooth::{
            BluetoothAdapter, BluetoothError, BluetoothLEDevice, BluetoothUuidHelper,
            GenericAttributeProfile::*,
        },
        Radios::RadioState,
    },
    Foundation::TypedEventHandler,
    Storage::Streams::{DataReader, DataWriter, IBuffer},
    Win32::{
        Foundation::E_FAIL,
        System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
    },
};

pub fn probe() -> &'static str {
    let Ok(adapter) = BluetoothAdapter::GetDefaultAsync().and_then(|op| op.get()) else {
        return "unavailable";
    };
    if !adapter.IsLowEnergySupported().unwrap_or(false)
        || !adapter.IsPeripheralRoleSupported().unwrap_or(false)
    {
        return "unsupported";
    }
    match adapter
        .GetRadioAsync()
        .and_then(|op| op.get())
        .and_then(|radio| radio.State())
    {
        Ok(RadioState::Off | RadioState::Disabled) => "radioOff",
        _ => "supported",
    }
}
fn buffer(data: &[u8]) -> WinResult<IBuffer> {
    let writer = DataWriter::new()?;
    writer.WriteBytes(data)?;
    writer.DetachBuffer()
}
fn ensure(ok: bool) -> WinResult<()> {
    if ok {
        Ok(())
    } else {
        Err(E_FAIL.into())
    }
}
fn characteristic(
    service: &GattLocalService,
    id: u32,
    properties: GattCharacteristicProperties,
    data: Option<&[u8]>,
) -> WinResult<GattLocalCharacteristic> {
    let params = GattLocalCharacteristicParameters::new()?;
    params.SetCharacteristicProperties(properties)?;
    params.SetReadProtectionLevel(GattProtectionLevel::EncryptionRequired)?;
    params.SetWriteProtectionLevel(GattProtectionLevel::EncryptionRequired)?;
    if let Some(data) = data {
        params.SetStaticValue(&buffer(data)?)?;
    }
    let result = service
        .CreateCharacteristicAsync(BluetoothUuidHelper::FromShortId(id)?, &params)?
        .get()?;
    ensure(result.Error()? == BluetoothError::Success)?;
    result.Characteristic()
}

// Handle the two HOGP control writes without ever handling user key data.
fn control_point(
    ch: &GattLocalCharacteristic,
    protocol: bool,
    blocked: Arc<AtomicBool>,
) -> WinResult<()> {
    ch.WriteRequested(&TypedEventHandler::<
        GattLocalCharacteristic,
        GattWriteRequestedEventArgs,
    >::new(move |_, event| {
        if let Some(event) = event {
            let deferral = event.GetDeferral()?;
            let write = || -> WinResult<()> {
                let request = event.GetRequestAsync()?.get()?;
                let bytes = request.Value()?;
                if bytes.Length()? == 1 {
                    let v = DataReader::FromBuffer(&bytes)?.ReadByte()?;
                    // Suspend or boot protocol: pause until the central resumes report mode.
                    blocked.store(v != 1, Ordering::Release);
                }
                if request.Option()? == GattWriteOption::WriteWithResponse {
                    request.Respond()?;
                }
                Ok(())
            };
            let _ = write();
            let _ = deferral.Complete();
        }
        Ok(())
    }))?;
    if protocol {
        ch.ReadRequested(&TypedEventHandler::<
            GattLocalCharacteristic,
            GattReadRequestedEventArgs,
        >::new(|_, event| {
            if let Some(event) = event {
                let d = event.GetDeferral()?;
                let _ = event
                    .GetRequestAsync()
                    .and_then(|op| op.get())
                    .and_then(|r| r.RespondWithValue(&buffer(&[1])?));
                let _ = d.Complete();
            }
            Ok(())
        }))?;
    }
    Ok(())
}

fn advertising_error(error: BluetoothError) -> &'static str {
    match error {
        BluetoothError::RadioNotAvailable | BluetoothError::DisabledByUser => "radioOff",
        BluetoothError::ResourceInUse => "bleBusy",
        BluetoothError::DisabledByPolicy | BluetoothError::ConsentRequired => "bleDenied",
        BluetoothError::NotSupported | BluetoothError::TransportNotSupported => "unsupported",
        _ => "bleBroadcast",
    }
}

// Windows can report Aborted with BluetoothError::Success immediately after
// StartAdvertising, then transition to Started. A transient state must never
// allow input or cause us to tear down an otherwise healthy GATT service.
fn ready(
    status: GattServiceProviderAdvertisementStatus,
    error: BluetoothError,
    elapsed: Duration,
) -> Result<bool> {
    use GattServiceProviderAdvertisementStatus as State;
    if matches!(
        status,
        State::Started | State::StartedWithoutAllAdvertisementData
    ) {
        return Ok(true);
    }
    if elapsed >= Duration::from_secs(5) {
        return Err(advertising_error(error));
    }
    Ok(false)
}

struct Peripheral {
    provider: GattServiceProvider,
    reports: Vec<GattLocalCharacteristic>,
    suspended: Arc<AtomicBool>,
    boot: Arc<AtomicBool>,
}
impl Drop for Peripheral {
    fn drop(&mut self) {
        let _ = self.provider.StopAdvertising();
    }
}
impl Peripheral {
    fn create() -> WinResult<Self> {
        use GattCharacteristicProperties as Props;
        let result =
            GattServiceProvider::CreateAsync(BluetoothUuidHelper::FromShortId(0x1812)?)?.get()?;
        ensure(result.Error()? == BluetoothError::Success)?;
        let provider = result.ServiceProvider()?;
        let service = provider.Service()?;
        characteristic(&service, 0x2a4a, Props::Read, Some(&[0x11, 1, 0, 2]))?;
        characteristic(&service, 0x2a4b, Props::Read, Some(MAP))?;
        let suspended = Arc::new(AtomicBool::new(false));
        let boot = Arc::new(AtomicBool::new(false));
        let cp = characteristic(&service, 0x2a4c, Props::WriteWithoutResponse, None)?;
        control_point(&cp, false, suspended.clone())?;
        let pm = characteristic(
            &service,
            0x2a4e,
            Props::Read | Props::WriteWithoutResponse,
            None,
        )?;
        control_point(&pm, true, boot.clone())?;
        let mut reports = Vec::new();
        for (i, size) in [4, 13, 2, 8].into_iter().enumerate() {
            // A read by a different central can only return a neutral report.
            let ch = characteristic(
                &service,
                0x2a4d,
                Props::Read | Props::Notify,
                Some(&[0; 13][..size]),
            )?;
            let reference = GattLocalDescriptorParameters::new()?;
            reference.SetReadProtectionLevel(GattProtectionLevel::EncryptionRequired)?;
            reference.SetStaticValue(&buffer(&[i as u8 + 1, 1])?)?;
            let desc = ch
                .CreateDescriptorAsync(BluetoothUuidHelper::FromShortId(0x2908)?, &reference)?
                .get()?;
            ensure(desc.Error()? == BluetoothError::Success)?;
            reports.push(ch);
        }
        Ok(Self {
            provider,
            reports,
            suspended,
            boot,
        })
    }
    fn advertise(&self) -> WinResult<()> {
        let p = GattServiceProviderAdvertisingParameters::new()?;
        p.SetIsConnectable(true)?;
        p.SetIsDiscoverable(true)?;
        self.provider.StartAdvertisingWithParameters(&p)
    }
    fn start(&self, stop: &AtomicBool) -> Result<()> {
        let error = Arc::new(AtomicI32::new(BluetoothError::Success.0));
        let last = error.clone();
        let token = self
            .provider
            .AdvertisementStatusChanged(&TypedEventHandler::<
                GattServiceProvider,
                GattServiceProviderAdvertisementStatusChangedEventArgs,
            >::new(move |_, event| {
                if let Some(Ok(e)) = event.as_ref().map(|e| e.Error()) {
                    if e != BluetoothError::Success {
                        last.store(e.0, Ordering::Release);
                    }
                }
                Ok(())
            }));
        let wait = || -> Result<()> {
            self.advertise().map_err(|_| "bleBroadcast")?;
            let start = Instant::now();
            while !stop.load(Ordering::Acquire) {
                let state = self
                    .provider
                    .AdvertisementStatus()
                    .map_err(|_| "bleBroadcast")?;
                if ready(
                    state,
                    BluetoothError(error.load(Ordering::Acquire)),
                    start.elapsed(),
                )? {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Ok(())
        };
        let result = wait();
        if let Ok(token) = token {
            let _ = self.provider.RemoveAdvertisementStatusChanged(token);
        }
        result
    }
    fn target(&self) -> WinResult<Peer> {
        use GattServiceProviderAdvertisementStatus as State;
        if !matches!(
            self.provider.AdvertisementStatus()?,
            State::Started | State::StartedWithoutAllAdvertisementData
        ) {
            return Ok(Peer::new("starting"));
        }
        if self.suspended.load(Ordering::Acquire) || self.boot.load(Ordering::Acquire) {
            return Ok(Peer::new("suspended"));
        }
        let mut peer = Peer::new("pairing");
        for (i, ch) in self.reports.iter().enumerate() {
            for c in ch.SubscribedClients()? {
                let s = c.Session()?;
                if s.SessionStatus()? != GattSessionStatus::Active {
                    continue;
                }
                let id = s.DeviceId()?.Id()?;
                if !peer.id.is_empty() && id != peer.id {
                    return Ok(Peer::new("multiple"));
                }
                peer.id = id;
                peer.mask |= 1 << i;
            }
        }
        if !peer.id.is_empty() {
            let resolve = || -> WinResult<String> {
                let d = BluetoothLEDevice::FromIdAsync(&peer.id)?.get()?;
                let info = d.DeviceInformation()?;
                ensure(info.Pairing()?.IsPaired()?)?;
                let name = info.Name()?.to_string_lossy();
                Ok(name.chars().filter(|c| !c.is_control()).take(64).collect())
            };
            let Ok(name) = resolve() else {
                return Ok(Peer::new("pairing"));
            };
            if name.trim().is_empty() {
                return Ok(Peer::new("unknown"));
            }
            peer.name = name;
            peer.phase = "paired";
        }
        Ok(peer)
    }
    fn send(&self, id: &HSTRING, report: &Report) -> WinResult<()> {
        let ch = &self.reports[report.id - 1];
        let clients = ch.SubscribedClients()?;
        ensure(clients.Size()? == 1)?;
        let c = clients.GetAt(0)?;
        let s = c.Session()?;
        ensure(s.SessionStatus()? == GattSessionStatus::Active && s.DeviceId()?.Id()? == *id)?;
        let result = ch
            .NotifyValueForSubscribedClientAsync(&buffer(&report.data)?, &c)?
            .get()?;
        ensure(result.Status()? == GattCommunicationStatus::Success)
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum Input {
    Touch {
        x: u16,
        y: u16,
        down: bool,
    },
    Mouse {
        dx: i8,
        dy: i8,
        wheel: i8,
        buttons: u8,
    },
    Keys {
        shift: bool,
        control: bool,
        alt: bool,
        keys: Vec<u8>,
    },
    Home {
        down: bool,
    },
}
#[derive(Clone, Debug)]
struct Report {
    id: usize,
    data: Vec<u8>,
}
impl Input {
    fn encode(self) -> Result<Report> {
        let (id, data) = match self {
            Self::Touch { x, y, down } if x <= 10000 && y <= 10000 => {
                let mut data = vec![0; 13];
                data[0] = u8::from(down);
                data[1] = 1;
                data[2..4].copy_from_slice(&x.to_le_bytes());
                data[4..6].copy_from_slice(&y.to_le_bytes());
                data[12] = 1;
                (2, data)
            }
            Self::Mouse {
                dx,
                dy,
                wheel,
                buttons,
            } if buttons <= 1 && ![dx, dy, wheel].contains(&-128) => {
                (1, vec![buttons, dx as u8, dy as u8, wheel as u8])
            }
            Self::Keys {
                shift,
                control,
                alt,
                keys,
            } if keys.len() <= 6 && keys.iter().all(|key| matches!(key,4..=56|74..=82)) => {
                let mut data = vec![0; 8];
                data[0] = u8::from(control) | (u8::from(shift) << 1) | (u8::from(alt) << 2);
                data[2..2 + keys.len()].copy_from_slice(&keys);
                (4, data)
            }
            Self::Home { down } => (3, vec![if down { 0x40 } else { 0 }, 0]),
            _ => return Err("invalid"),
        };
        Ok(Report { id, data })
    }
}
impl Report {
    fn release(&self) -> Option<Self> {
        let held = match self.id {
            1 | 2 => self.data[0] != 0,
            _ => self.data.iter().any(|b| *b != 0),
        };
        held.then(|| {
            let mut neutral = self.clone();
            if self.id == 2 {
                neutral.data[0] = 0;
            } else {
                neutral.data.fill(0);
            }
            neutral
        })
    }
}

#[derive(Default, PartialEq)]
struct Peer {
    phase: &'static str,
    id: HSTRING,
    name: String,
    mask: u8,
}
impl Peer {
    fn new(phase: &'static str) -> Self {
        Self {
            phase,
            ..Self::default()
        }
    }
}
#[derive(Clone, Serialize)]
pub struct Status {
    pub phase: &'static str,
    pub name: String,
    pub mask: u8,
    pub epoch: u32,
    pub armed: bool,
}
impl Status {
    pub fn new(phase: &'static str) -> Self {
        Self {
            phase,
            name: String::new(),
            mask: 0,
            epoch: 0,
            armed: false,
        }
    }
    fn disarm(&mut self) {
        self.armed = false;
        self.epoch = self.epoch.wrapping_add(1);
    }
}
struct Pending {
    epoch: u32,
    report: Report,
    created: Instant,
    sent: mpsc::Sender<()>,
}
pub struct Control {
    tx: mpsc::SyncSender<Pending>,
    status: Arc<Mutex<Status>>,
    stop: Arc<AtomicBool>,
}
impl Drop for Control {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.release();
    }
}
impl Control {
    pub fn start(allowed: impl Fn() -> bool + Send + 'static) -> Result<Self> {
        let (tx, rx) = mpsc::sync_channel(16);
        let state = Arc::new(Mutex::new(Status::new("starting")));
        let halt = Arc::new(AtomicBool::new(false));
        let control = Self {
            tx,
            status: state.clone(),
            stop: halt.clone(),
        };
        std::thread::Builder::new()
            .name("mirror-hid".into())
            .spawn(move || {
                let init = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
                let result = if init.is_ok() {
                    let r = run(rx, &state, &halt, allowed);
                    unsafe { RoUninitialize() };
                    r
                } else {
                    Err("bleError")
                };
                if let Err(e) = result {
                    *state.lock() = Status::new(e);
                }
            })
            .map_err(|_| "bleError")?;
        Ok(control)
    }
    pub fn status(&self) -> Status {
        self.status.lock().clone()
    }
    pub fn arm(&self, epoch: u32) -> Result<()> {
        let mut s = self.status.lock();
        if s.phase != "paired" || s.epoch != epoch || s.mask == 0 {
            return Err("pairing");
        }
        s.armed = true;
        Ok(())
    }
    pub fn release(&self) {
        self.status.lock().disarm();
    }
    pub fn input(&self, epoch: u32, input: Input) -> Result<mpsc::Receiver<()>> {
        let report = input.encode()?;
        let mut s = self.status.lock();
        if !s.armed || s.epoch != epoch || s.mask & (1 << (report.id - 1)) == 0 {
            return Err("notArmed");
        }
        // Acknowledge transmission, not admission to the queue. The viewer
        // coalesces pointer moves while the radio is busy, preserving releases.
        let (sent, completion) = mpsc::channel();
        if self
            .tx
            .try_send(Pending {
                sent,
                epoch,
                report,
                created: Instant::now(),
            })
            .is_err()
        {
            s.disarm();
            return Err("busy");
        }
        Ok(completion)
    }
}

fn run(
    rx: mpsc::Receiver<Pending>,
    status: &Mutex<Status>,
    stop: &AtomicBool,
    allowed: impl Fn() -> bool,
) -> Result<()> {
    let check = probe();
    if check != "supported" {
        return Err(check);
    }
    let hid = Peripheral::create().map_err(|_| "bleService")?;
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    hid.start(stop)?;
    let mut interrupted = None;
    let mut peer = Peer::default();
    let mut deadline = Instant::now();
    let mut held: [Option<Report>; 4] = Default::default();
    let mut epoch = 0;
    let clear = |active: &mut [Option<Report>; 4], to: &HSTRING| {
        for slot in active.iter_mut() {
            if let Some(report) = slot.take() {
                let _ = hid.send(to, &report);
            }
        }
    };
    let result = loop {
        if stop.load(Ordering::Acquire) {
            break Ok(());
        }
        if Instant::now() >= deadline {
            let next = hid.target().unwrap_or_else(|_| Peer::new("starting"));
            if next.phase == "starting" {
                // Stop forwarding immediately. Give the radio a short chance to recover.
                if interrupted.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(3)
                {
                    break Err("bleInterrupted");
                }
            } else {
                interrupted = None;
            }
            if next != peer {
                let mut s = status.lock();
                s.disarm();
                s.phase = next.phase;
                s.name = next.name.clone();
                s.mask = next.mask;
                drop(s);
                clear(&mut held, &peer.id);
                peer = next;
            }
            deadline = Instant::now()
                + Duration::from_millis(if interrupted.is_some() { 100 } else { 750 });
        }
        let mut s = status.lock();
        if s.armed && !allowed() {
            s.disarm();
        }
        if epoch != s.epoch {
            epoch = s.epoch;
            drop(s);
            clear(&mut held, &peer.id);
        } else {
            drop(s);
        }
        let msg = match rx.recv_timeout(Duration::from_millis(25)) {
            Ok(msg) => msg,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => break Ok(()),
        };
        let active = status.lock().clone();
        if !active.armed || msg.epoch != active.epoch || msg.epoch != epoch {
            continue;
        }
        if !allowed() || msg.created.elapsed() > Duration::from_millis(350) {
            status.lock().disarm();
            continue;
        }
        let slot = msg.report.id - 1;
        if let Some(release) = msg.report.release() {
            held[slot] = Some(release);
        }
        if hid.send(&peer.id, &msg.report).is_err() {
            status.lock().disarm();
            continue;
        }
        held[slot] = msg.report.release();
        let _ = msg.sent.send(());
    };
    clear(&mut held, &peer.id);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reports_are_bounded_and_lift_at_the_last_position() {
        assert_eq!(MAP.len(), 263);
        let finger = Input::Touch {
            x: 10000,
            y: 256,
            down: true,
        }
        .encode()
        .unwrap();
        assert_eq!(&finger.data[..6], &[1, 1, 16, 39, 0, 1]);
        let lift = finger.release().unwrap();
        assert_eq!(lift.data[0], 0);
        assert_eq!(&lift.data[1..], &finger.data[1..]);
        assert!(lift.release().is_none());
        assert!(Input::Touch {
            x: 10001,
            y: 0,
            down: true
        }
        .encode()
        .is_err());
        assert!(Input::Mouse {
            buttons: 8,
            dx: 0,
            dy: 0,
            wheel: 0
        }
        .encode()
        .is_err());
        let keyboard = |keys| {
            Input::Keys {
                keys,
                shift: true,
                control: false,
                alt: false,
            }
            .encode()
        };
        assert_eq!(keyboard(vec![4]).unwrap().data, [2, 0, 4, 0, 0, 0, 0, 0]);
        assert!(keyboard(vec![4; 7]).is_err());
        assert!(keyboard(vec![0xe3]).is_err());
        assert_eq!(
            Input::Home { down: true }
                .encode()
                .unwrap()
                .release()
                .unwrap()
                .data,
            [0, 0]
        );
    }
    #[test]
    fn arm_is_bound_to_the_current_peer_and_capabilities() {
        let (tx, rx) = mpsc::sync_channel(2);
        let c = Control {
            tx,
            status: Arc::new(Mutex::new(Status::new("pairing"))),
            stop: Arc::new(AtomicBool::new(false)),
        };
        assert!(c.arm(0).is_err());
        {
            let mut s = c.status.lock();
            s.mask = 4;
            s.phase = "paired";
        }
        c.arm(0).unwrap();
        assert!(c
            .input(
                0,
                Input::Touch {
                    x: 0,
                    y: 0,
                    down: true
                }
            )
            .is_err());
        let completion = c.input(0, Input::Home { down: true }).unwrap();
        assert_eq!(completion.try_recv(), Err(mpsc::TryRecvError::Empty));
        let first = rx.try_recv().unwrap();
        first.sent.send(()).unwrap();
        assert_eq!(completion.try_recv(), Ok(()));
        let cancelled = c.input(0, Input::Home { down: false }).unwrap();
        drop(rx.try_recv().unwrap());
        assert_eq!(cancelled.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        c.release();
        assert!(c.input(0, Input::Home { down: true }).is_err());
        assert!(c.arm(0).is_err());
    }
    #[test]
    #[ignore = "Explicit local BLE radio check. Advertises briefly without pairing or sending input"]
    fn check_advertising() {
        if std::env::var("WINDECK_BLE_CHECK").as_deref() != Ok("1") {
            eprintln!("Set WINDECK_BLE_CHECK=1 to run the radio test");
            return;
        }
        let control = Control::start(|| false).expect("start control");
        let start = Instant::now();
        let phase = loop {
            let s = control.status();
            assert!(!s.armed);
            if s.phase != "starting" || start.elapsed() >= Duration::from_secs(9) {
                break s.phase;
            }
            std::thread::sleep(Duration::from_millis(25));
        };
        eprintln!("ready in {:?}: {phase}", start.elapsed());
        assert!(matches!(
            phase,
            "pairing" | "paired" | "multiple" | "unknown"
        ));
        std::thread::sleep(Duration::from_millis(900));
        let s = control.status();
        assert!(!s.armed);
        assert!(matches!(
            s.phase,
            "pairing" | "paired" | "multiple" | "unknown"
        ));
        drop(control);
    }

    #[test]
    fn transient_advertising_failure_is_not_terminal() {
        use GattServiceProviderAdvertisementStatus as State;
        let ok = BluetoothError::Success;
        let ms = Duration::from_millis;
        assert_eq!(ready(State::Created, ok, ms(0)), Ok(false));
        assert_eq!(ready(State::Aborted, ok, ms(50)), Ok(false));
        assert_eq!(ready(State::Started, ok, ms(180)), Ok(true));
        assert_eq!(
            ready(State::StartedWithoutAllAdvertisementData, ok, ms(900)),
            Ok(true)
        );
        assert_eq!(ready(State::Aborted, ok, ms(5000)), Err("bleBroadcast"));
        assert_eq!(
            ready(State::Stopped, BluetoothError::ResourceInUse, ms(5000)),
            Err("bleBusy")
        );
        assert_eq!(
            advertising_error(BluetoothError::ConsentRequired),
            "bleDenied"
        );
        assert_eq!(
            advertising_error(BluetoothError::DisabledByUser),
            "radioOff"
        );
    }

    #[test]
    #[ignore = "Requires Windows BLE peripheral hardware. Never starts advertising"]
    fn provision_without_advertising() {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED).unwrap() };
        assert_eq!(probe(), "supported");
        let h = Peripheral::create().unwrap();
        assert_eq!(h.reports.len(), 4);
        assert_eq!(
            h.provider.AdvertisementStatus().unwrap(),
            GattServiceProviderAdvertisementStatus::Created
        );
        drop(h);
        unsafe { RoUninitialize() };
    }
}
