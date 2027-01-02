//! SoundSwitch Control One (and Micro DMX) output: vendor bulk USB, protocol from
//! perform/CONTROL_ONE.md (read from SoundSwitch 2.10.3; **not yet verified on a live unit**).
//!
//! - Open: set configuration 1 (failure tolerated, SoundSwitch logs the same on macOS), claim
//!   interface 0, send the jack-mode control packet once.
//! - Then per universe, every 25 ms (40 Hz), one 522-byte frame as a bulk OUT on EP 0x01 with a
//!   100 ms timeout: `"sTRt" 01 00 02 02 <universe> 00 <512 slots>`.
//! - Errors (unplug, stall, timeout, interface busy) → release, report, rescan every second
//!   (hot-plug reconnect). Dropping the output sends a blackout frame and releases the interface.
//!
//! The sender runs on its own thread so a USB timeout never stalls the 44 Hz render thread; the
//! renderer only copies the latest universes into a slot. The transport is behind
//! [`UsbConnector`]/[`UsbLink`] so tests use mocks; the real nusb transport ([`NusbConnector`]) is
//! only constructed by `OutputSpec::ControlOne` (i.e. an explicit `pe_light_set_output(…, 3, …)`).

use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::DmxOutput;

pub const VID_INMUSIC: u16 = 0x15E4;
pub const PID_CONTROL_ONE: u16 = 0x0054;
pub const PID_MICRO_DMX: u16 = 0x0053;
pub const PID_MICRO_DMX_B: u16 = 0x005A;
pub const EP_OUT: u8 = 0x01;
pub const INTERFACE: u8 = 0;
pub const MAGIC: &[u8; 4] = b"sTRt";
pub const FRAME_LEN: usize = 522;
/// Send period: SoundSwitch's safe DMX period is 24 ms; 25 ms = 40 Hz.
pub const PERIOD: Duration = Duration::from_millis(25);
pub const WRITE_TIMEOUT: Duration = Duration::from_millis(100);
pub const RETRY: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    /// JLC1, 15E4:0054, two DMX outputs.
    ControlOne,
    /// JLS1, 15E4:0053 / 005A, one DMX output.
    MicroDmx,
}

impl Model {
    pub fn from_ids(vid: u16, pid: u16) -> Option<Model> {
        match (vid, pid) {
            (VID_INMUSIC, PID_CONTROL_ONE) => Some(Model::ControlOne),
            (VID_INMUSIC, PID_MICRO_DMX) | (VID_INMUSIC, PID_MICRO_DMX_B) => Some(Model::MicroDmx),
            _ => None,
        }
    }
    pub fn universes(self) -> usize {
        match self {
            Model::ControlOne => 2,
            Model::MicroDmx => 1,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Model::ControlOne => "SoundSwitch Control One",
            Model::MicroDmx => "SoundSwitch Micro DMX",
        }
    }
    /// Control packet sent once after claiming: Control One sets both jacks to mode 1 (USB output,
    /// presumably); Micro DMX sets mode 1 and full LED brightness.
    pub fn init_items(self) -> &'static [(u16, u16)] {
        match self {
            Model::ControlOne => &[(0, 1), (1, 1)],
            Model::MicroDmx => &[(0, 1), (1, 0xFFFF)],
        }
    }
}

/// DMX frame: "sTRt", type 1, payload length 514, universe, reserved 0, 512 slots.
pub fn dmx_frame(buf: &mut Vec<u8>, universe: u8, data: &[u8; 512]) {
    buf.clear();
    buf.extend_from_slice(MAGIC);
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&514u16.to_le_bytes());
    buf.push(universe);
    buf.push(0);
    buf.extend_from_slice(data);
}

/// Control packet: "sTRt", type 2, length 4·n, then n × (u16 id, u16 value), all little-endian.
pub fn control_packet(buf: &mut Vec<u8>, items: &[(u16, u16)]) {
    let n = items.len().min(0x210 / 4);
    buf.clear();
    buf.extend_from_slice(MAGIC);
    buf.extend_from_slice(&2u16.to_le_bytes());
    buf.extend_from_slice(&((4 * n) as u16).to_le_bytes());
    for (id, v) in &items[..n] {
        buf.extend_from_slice(&id.to_le_bytes());
        buf.extend_from_slice(&v.to_le_bytes());
    }
}

// ------------------------------------------------------------------ transport

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsbError {
    /// No matching device on the bus.
    NotFound,
    /// The interface is claimed by another process (SoundSwitch).
    Busy,
    Disconnected,
    /// Endpoint stalled / refused the data.
    Stall,
    Timeout,
    PermissionDenied,
    Other(String),
}

impl UsbError {
    /// Message for the UI.
    pub fn message(&self, model: &str) -> String {
        match self {
            UsbError::NotFound => format!("{model} not connected (plug it in; Summit reconnects by itself)"),
            UsbError::Busy => format!("{model} is in use by another app: quit SoundSwitch (only one app can drive it)"),
            UsbError::Disconnected => format!("{model} disconnected; reconnecting when it's plugged back in"),
            UsbError::Stall => format!("{model} refused the data (stall): on the unit, check the selected USB port (USB 1/2) and DMX OUTPUT MODE (USB or MIXED)"),
            UsbError::Timeout => format!("{model} stopped accepting data (100 ms timeout): check the unit's USB port selection"),
            UsbError::PermissionDenied => format!("{model}: permission denied opening the USB device"),
            UsbError::Other(e) => format!("{model}: {e}"),
        }
    }
}

/// An open, claimed device.
pub trait UsbLink: Send {
    /// One bulk OUT transfer to EP 0x01.
    fn bulk_out(&mut self, data: &[u8], timeout: Duration) -> Result<(), UsbError>;
    /// Releases the interface when dropped.
    fn describe(&self) -> String {
        String::new()
    }
}

/// Finds, opens and claims a device. Called on the sender thread, at most once per `RETRY`.
pub trait UsbConnector: Send {
    fn connect(&mut self) -> Result<(Box<dyn UsbLink>, Model), UsbError>;
}

/// A device seen on the bus (read-only enumeration: nothing is opened).
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub model: Model,
    pub vendor_id: u16,
    pub product_id: u16,
    pub serial: Option<String>,
    pub location_id: u32,
    /// bcdDevice (firmware revision, to pin the tested version).
    pub device_version: u16,
}

/// Enumerate Control One / Micro DMX units. Read-only: lists IOKit entries, opens nothing.
pub fn discover() -> Vec<Found> {
    use nusb::MaybeFuture;
    let Ok(list) = nusb::list_devices().wait() else { return vec![] };
    list.filter_map(|d| {
        Model::from_ids(d.vendor_id(), d.product_id()).map(|model| Found {
            model,
            vendor_id: d.vendor_id(),
            product_id: d.product_id(),
            serial: d.serial_number().map(str::to_string),
            location_id: d.location_id(),
            device_version: d.device_version(),
        })
    })
    .collect()
}

/// The real transport (nusb, IOKit on macOS). Only built by `OutputSpec::ControlOne`.
pub struct NusbConnector {
    /// Only a unit with this serial number (None = first Control One, else first Micro DMX).
    pub serial: Option<String>,
}

struct NusbLink {
    ep: nusb::Endpoint<nusb::transfer::Bulk, nusb::transfer::Out>,
    // field order = drop order: endpoint, then interface (releases the claim), then device
    _iface: nusb::Interface,
    _dev: nusb::Device,
    what: String,
}

fn map_err(e: nusb::Error) -> UsbError {
    match e.kind() {
        nusb::ErrorKind::Disconnected => UsbError::Disconnected,
        nusb::ErrorKind::Busy => UsbError::Busy,
        nusb::ErrorKind::PermissionDenied => UsbError::PermissionDenied,
        nusb::ErrorKind::NotFound => UsbError::NotFound,
        _ => UsbError::Other(e.to_string()),
    }
}

impl UsbConnector for NusbConnector {
    fn connect(&mut self) -> Result<(Box<dyn UsbLink>, Model), UsbError> {
        use nusb::MaybeFuture;
        let list: Vec<nusb::DeviceInfo> = nusb::list_devices().wait().map_err(map_err)?.collect();
        let pick = |m: Model| {
            list.iter().find(|d| {
                Model::from_ids(d.vendor_id(), d.product_id()) == Some(m)
                    && self.serial.as_deref().map(|s| d.serial_number() == Some(s)).unwrap_or(true)
            })
        };
        let (info, model) = match pick(Model::ControlOne).map(|d| (d, Model::ControlOne)).or_else(|| pick(Model::MicroDmx).map(|d| (d, Model::MicroDmx))) {
            Some(x) => x,
            None => return Err(UsbError::NotFound),
        };
        let dev = info.open().wait().map_err(map_err)?;
        // SoundSwitch gets an error here on macOS and carries on: non-fatal.
        let _ = dev.set_configuration(1).wait();
        let iface = dev.claim_interface(INTERFACE).wait().map_err(map_err)?;
        let ep = iface.endpoint::<nusb::transfer::Bulk, nusb::transfer::Out>(EP_OUT).map_err(map_err)?;
        let what = format!("{} {:04X}:{:04X} rev {:04X}{}", model.name(), info.vendor_id(), info.product_id(), info.device_version(),
            info.serial_number().map(|s| format!(" serial {s}")).unwrap_or_default());
        Ok((Box::new(NusbLink { ep, _iface: iface, _dev: dev, what }), model))
    }
}

impl UsbLink for NusbLink {
    fn bulk_out(&mut self, data: &[u8], timeout: Duration) -> Result<(), UsbError> {
        let c = self.ep.transfer_blocking(nusb::transfer::Buffer::from(data.to_vec()), timeout);
        match c.status {
            Ok(()) if c.actual_len == data.len() => Ok(()),
            Ok(()) => Err(UsbError::Other(format!("short write {} of {}", c.actual_len, data.len()))),
            Err(nusb::transfer::TransferError::Cancelled) => Err(UsbError::Timeout),
            Err(nusb::transfer::TransferError::Stall) => Err(UsbError::Stall),
            Err(nusb::transfer::TransferError::Disconnected) => Err(UsbError::Disconnected),
            Err(e) => Err(UsbError::Other(e.to_string())),
        }
    }
    fn describe(&self) -> String {
        self.what.clone()
    }
}

// ------------------------------------------------------------------ the output

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LinkState {
    #[default]
    Searching,
    Connected,
    Error,
}

#[derive(Clone, Debug, Default)]
pub struct ControlOneStatus {
    pub state: LinkState,
    pub model: Option<Model>,
    /// Device description when connected; the error for the UI otherwise.
    pub message: String,
    pub last_error: Option<UsbError>,
    /// DMX frames (per universe) written since the output was created.
    pub frames_sent: u64,
    pub connects: u32,
}

struct Slot {
    universes: [[u8; 512]; 2],
    present: [bool; 2],
}

use std::sync::atomic::{AtomicBool, Ordering};

struct Shared {
    slot: Mutex<Slot>,
    status: Mutex<ControlOneStatus>,
    connected: AtomicBool,
    blackout_pending: AtomicBool,
}

pub struct ControlOne {
    shared: Arc<Shared>,
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl ControlOne {
    /// The real device (nusb). Opening happens on the sender thread, not here.
    pub fn open_usb(serial: Option<String>) -> Result<ControlOne, String> {
        ControlOne::with_connector(Box::new(NusbConnector { serial }))
    }

    pub fn with_connector(connector: Box<dyn UsbConnector>) -> Result<ControlOne, String> {
        let shared = Arc::new(Shared {
            slot: Mutex::new(Slot { universes: [[0; 512]; 2], present: [false; 2] }),
            status: Mutex::new(ControlOneStatus { message: "searching for the Control One…".into(), ..Default::default() }),
            connected: AtomicBool::new(false),
            blackout_pending: AtomicBool::new(false),
        });
        let (tx, rx) = mpsc::channel::<()>();
        let sh = shared.clone();
        let thread = std::thread::Builder::new()
            .name("summit-control-one".into())
            .spawn(move || sender(connector, sh, rx))
            .map_err(|e| format!("spawn control one sender: {e}"))?;
        Ok(ControlOne { shared, stop: Some(tx), thread: Some(thread) })
    }

    pub fn status(&self) -> ControlOneStatus {
        self.shared.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Wait for the first try to connect: its error, or none once the unit is ours. (It goes on trying either way.)
    pub fn first_try(&self, timeout: Duration) -> Result<(), String> {
        let until = Instant::now() + timeout;
        loop {
            let st = self.status();
            if st.state == LinkState::Connected {
                return Ok(());
            }
            if st.last_error.is_some() || Instant::now() >= until {
                return Err(st.message);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for ControlOne {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl DmxOutput for ControlOne {
    fn name(&self) -> String {
        let Ok(st) = self.shared.status.try_lock() else {
            return "SoundSwitch Control One".to_string();
        };
        match st.state {
            LinkState::Connected => st.message.clone(),
            _ => st.model.map(|m| m.name()).unwrap_or("SoundSwitch Control One").to_string(),
        }
    }

    /// Non-blocking: stores venue universes 0 and 1 (device DMX 1 and 2) for the sender thread.
    /// Drops the frame rather than blocking the 44 Hz Mach RT lighting thread if contended (ADR-0014).
    fn send(&mut self, universes: &[(u16, [u8; 512])]) -> Result<(), String> {
        if let Ok(mut s) = self.shared.slot.try_lock() {
            for (u, d) in universes {
                if (*u as usize) < 2 {
                    s.universes[*u as usize] = *d;
                    s.present[*u as usize] = true;
                }
            }
        }
        if self.shared.connected.load(Ordering::Acquire) {
            return Ok(());
        }
        match self.shared.status.try_lock() {
            Ok(st) if st.state == LinkState::Connected => Ok(()),
            Ok(st) => Err(if st.message.is_empty() { "Control One disconnected".to_string() } else { st.message.clone() }),
            Err(_) => Err("Control One disconnected".to_string()),
        }
    }

    fn blackout(&mut self, _universes: &[u16]) {
        // Wait-free flag guarantees the sender thread always transmits zeroed frames even if `slot` is contended.
        self.shared.blackout_pending.store(true, Ordering::Release);
        if let Ok(mut s) = self.shared.slot.try_lock() {
            s.universes = [[0; 512]; 2];
            s.present = [true, true];
        }
    }
}

fn sender(mut connector: Box<dyn UsbConnector>, shared: Arc<Shared>, stop: mpsc::Receiver<()>) {
    let mut link: Option<(Box<dyn UsbLink>, Model)> = None;
    let mut retry_at = Instant::now();
    let mut next = Instant::now();
    let mut buf = Vec::with_capacity(FRAME_LEN);
    let set = |f: &dyn Fn(&mut ControlOneStatus)| {
        let mut st = shared.status.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut st);
        shared.connected.store(st.state == LinkState::Connected, Ordering::Release);
    };
    let mut stopping = false;
    loop {
        if !stopping {
            match stop.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Err(RecvTimeoutError::Timeout) => {}
                _ => stopping = true, // send the last (blackout) frame below, then release
            }
        }
        next += PERIOD;
        let now = Instant::now();
        if next < now {
            next = now + PERIOD;
        }
        if link.is_none() && !stopping && now >= retry_at {
            retry_at = now + RETRY;
            match connector.connect() {
                Ok((mut l, model)) => {
                    control_packet(&mut buf, model.init_items());
                    match l.bulk_out(&buf, WRITE_TIMEOUT) {
                        Ok(()) => {
                            let what = l.describe();
                            set(&|s| {
                                s.state = LinkState::Connected;
                                s.model = Some(model);
                                s.message = if what.is_empty() { model.name().to_string() } else { what.clone() };
                                s.last_error = None;
                                s.connects += 1;
                            });
                            link = Some((l, model));
                        }
                        Err(e) => set(&|s| {
                            s.state = LinkState::Error;
                            s.model = Some(model);
                            s.message = e.message(model.name());
                            s.last_error = Some(e.clone());
                        }),
                    }
                }
                Err(e) => set(&|s| {
                    s.state = if e == UsbError::NotFound { LinkState::Searching } else { LinkState::Error };
                    s.message = e.message(s.model.map(|m| m.name()).unwrap_or("SoundSwitch Control One"));
                    s.last_error = Some(e.clone());
                }),
            }
        }
        if let Some((l, model)) = link.as_mut() {
            let force_blackout = shared.blackout_pending.swap(false, Ordering::AcqRel);
            let (frames, present) = if force_blackout {
                ([[0u8; 512]; 2], [true, true])
            } else {
                let s = shared.slot.lock().unwrap_or_else(|e| e.into_inner());
                (s.universes, s.present)
            };
            let mut failed = None;
            for u in 0..model.universes() {
                if !present[u] {
                    continue;
                }
                dmx_frame(&mut buf, u as u8, &frames[u]);
                match l.bulk_out(&buf, WRITE_TIMEOUT) {
                    Ok(()) => set(&|s| s.frames_sent += 1),
                    Err(e) => {
                        failed = Some(e);
                        break;
                    }
                }
            }
            if let Some(e) = failed {
                let name = model.name();
                link = None; // release the interface now
                retry_at = Instant::now() + Duration::from_millis(500);
                set(&|s| {
                    s.state = LinkState::Error;
                    s.message = e.message(name);
                    s.last_error = Some(e.clone());
                });
            }
        }
        if stopping {
            if let Some((l, model)) = link.as_mut() {
                if shared.blackout_pending.swap(false, Ordering::AcqRel) {
                    let zero = [0u8; 512];
                    for u in 0..model.universes() {
                        dmx_frame(&mut buf, u as u8, &zero);
                        let _ = l.bulk_out(&buf, WRITE_TIMEOUT);
                    }
                }
            }
            break; // dropping `link` releases the interface
        }
    }
    drop(link);
    set(&|s| {
        s.state = LinkState::Searching;
        s.message = "released".into();
    });
}

#[cfg(test)]
mod nonblocking_tests {
    use super::*;

    #[test]
    fn send_does_not_block_when_locks_are_held() {
        let shared = Arc::new(Shared {
            slot: Mutex::new(Slot { universes: [[0; 512]; 2], present: [false; 2] }),
            status: Mutex::new(ControlOneStatus::default()),
            connected: AtomicBool::new(false),
            blackout_pending: AtomicBool::new(false),
        });
        let (_tx, rx) = mpsc::channel();
        let mut out = ControlOne { shared: shared.clone(), stop: Some(_tx), thread: None };
        let _g1 = shared.slot.lock().unwrap();
        let _g2 = shared.status.lock().unwrap();
        let t0 = Instant::now();
        let _ = out.send(&[(0, [42u8; 512])]);
        out.blackout(&[0, 1]);
        assert!(t0.elapsed() < Duration::from_millis(50), "ControlOne::send blocked on mutex");
        assert!(shared.blackout_pending.load(Ordering::Acquire), "blackout flag dropped under contention");
        drop(rx);
    }
}
