//! CoreMIDI (via midir) connection to the controller, with auto-reconnect. Mac / desktop only;
//! on Android, Kotlin owns BLE MIDI and forwards raw bytes to `Engine::midi_in`.

use std::sync::{Arc, Weak};

use midir::{MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};

use crate::engine::Inner;
use crate::controller::units::Unit;
use crate::midi::GOODBYE;

/// Controllers agent: the active map's hello/goodbye (DJControl's `B0 7F 7F`/`B0 7F 00` by default).
fn map_bytes(unit: &Unit, hello: bool) -> Vec<u8> {
    let r = unit.runner();
    if hello { r.hello() } else { r.goodbye() }
}

const CLIENT: &str = "Summit Perform";
pub const DEFAULT_MATCH: &str = "DJControl";

pub struct MidiIo {
    /// Port name to look for: exact name, or a substring ("DJControl").
    target: String,
    /// The target is the whole name (added units), not a part of it.
    exact: bool,
    auto: bool,
    /// The user chose `target` in the app (it wins over what would connect by itself).
    picked: bool,
    input: Option<MidiInputConnection<()>>,
    output: Option<MidiOutputConnection>,
    pub port: Option<String>,
    /// The port connected last (kept while the unit is switched off).
    pub last: Option<String>,
    goodbye: Vec<u8>,
    /// Messages refused one after the other.
    refused: u32,
}

/// This many refused lights in a row: the connection is dead, whatever the port list says.
const DEAD_AFTER: u32 = 4;

/// Ensures CoreMIDI binds its process-wide notification port to a thread that pumps a CFRunLoop.
/// On macOS, the first thread to call CoreMIDI receives all MIDIServer setup-change notifications
/// on its run loop; without one, hot-plugged USB MIDI devices never appear in `list_ports()`.
#[cfg(target_os = "macos")]
pub fn ensure_coremidi_runloop() {
    use std::ffi::{c_char, c_void, CString};
    use std::sync::atomic::Ordering;
    use std::sync::{mpsc, Once};

    static COREMIDI_INIT: Once = Once::new();

    #[link(name = "CoreMIDI", kind = "framework")]
    extern "C" {
        fn MIDIClientCreate(
            name: *const c_void,
            notify_proc: extern "C" fn(*const c_void, *mut c_void),
            notify_ref: *mut c_void,
            out_client: *mut u32,
        ) -> i32;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithCString(alloc: *const c_void, s: *const c_char, enc: u32) -> *const c_void;
        fn CFRelease(r: *const c_void);
        fn CFRunLoopRun();
    }

    const UTF8: u32 = 0x0800_0100;

    extern "C" fn notify_proc(_msg: *const c_void, _ref: *mut c_void) {
        MIDI_SETUP_GEN.fetch_add(1, Ordering::Release);
    }

    COREMIDI_INIT.call_once(|| {
        let (tx, rx) = mpsc::sync_channel::<()>(1);
        let spawned = std::thread::Builder::new().name("perform-coremidi".into()).spawn(move || {
            unsafe {
                let cname = CString::new("Summit CoreMIDI Monitor").unwrap();
                let cf_name = CFStringCreateWithCString(std::ptr::null(), cname.as_ptr(), UTF8);
                let mut client: u32 = 0;
                let status = MIDIClientCreate(cf_name, notify_proc, std::ptr::null_mut(), &mut client);
                if status == 0 {
                    MIDI_LISTENERS_OK.store(true, Ordering::Release);
                }
                if !cf_name.is_null() {
                    CFRelease(cf_name);
                }
                let _ = tx.send(());
                CFRunLoopRun();
            }
        });
        if spawned.is_ok() {
            let _ = rx.recv_timeout(std::time::Duration::from_secs(2));
        }
    });
}

#[cfg(not(target_os = "macos"))]
pub fn ensure_coremidi_runloop() {}

#[cfg(target_os = "macos")]
static MIDI_SETUP_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(target_os = "macos")]
static MIDI_LISTENERS_OK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether CoreMIDI setup-change notifications were registered successfully.
#[cfg(target_os = "macos")]
pub fn midi_listeners_ok() -> bool {
    MIDI_LISTENERS_OK.load(std::sync::atomic::Ordering::Acquire)
}

#[cfg(not(target_os = "macos"))]
pub fn midi_listeners_ok() -> bool {
    false
}

/// Monotonic generation incremented when CoreMIDI delivers a setup-change notification.
#[cfg(target_os = "macos")]
pub fn setup_gen() -> u64 {
    MIDI_SETUP_GEN.load(std::sync::atomic::Ordering::Acquire)
}

#[cfg(not(target_os = "macos"))]
pub fn setup_gen() -> u64 {
    0
}

/// The MIDI sources there are now: their identity and name. Cheap (no client is made), so it can be asked ten times a
/// second: a cable that is back within the second leaves the list of names as it was, but not this one.
#[cfg(target_os = "macos")]
pub fn sources() -> Vec<(u32, String)> {
    ensure_coremidi_runloop();
    use std::ffi::{c_char, c_void, CStr};
    #[link(name = "CoreMIDI", kind = "framework")]
    extern "C" {
        fn MIDIGetNumberOfSources() -> usize;
        fn MIDIGetSource(i: usize) -> u32;
        fn MIDIObjectGetStringProperty(obj: u32, prop: *const c_void, out: *mut *const c_void) -> i32;
        static kMIDIPropertyDisplayName: *const c_void;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringGetCString(s: *const c_void, buf: *mut c_char, len: isize, enc: u32) -> u8;
        fn CFRelease(r: *const c_void);
    }
    const UTF8: u32 = 0x0800_0100;
    unsafe {
        (0..MIDIGetNumberOfSources())
            .map(|i| {
                let src = MIDIGetSource(i);
                let mut s: *const c_void = std::ptr::null();
                let mut name = String::new();
                if MIDIObjectGetStringProperty(src, kMIDIPropertyDisplayName, &mut s) == 0 && !s.is_null() {
                    let mut buf = [0 as c_char; 256];
                    if CFStringGetCString(s, buf.as_mut_ptr(), 256, UTF8) != 0 {
                        name = CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned();
                    }
                    CFRelease(s);
                }
                (src, name)
            })
            .collect()
    }
}
#[cfg(not(target_os = "macos"))]
pub fn sources() -> Vec<(u32, String)> {
    Vec::new()
}

/// Names of the sources in `before` that are gone, or there again as another one.
pub fn went(before: &[(u32, String)], now: &[(u32, String)]) -> Vec<String> {
    before.iter().filter(|b| !now.contains(b)).map(|b| b.1.clone()).collect()
}

/// Connections taken out of the lock to be dropped (closing can wait on CoreMIDI callbacks).
pub struct Closing(#[allow(dead_code)] Option<MidiInputConnection<()>>, #[allow(dead_code)] Option<MidiOutputConnection>);

impl Closing {
    /// A connection was closed (the port went away).
    pub fn any(&self) -> bool {
        self.0.is_some() || self.1.is_some()
    }
}

pub fn list_ports() -> Vec<String> {
    ensure_coremidi_runloop();
    let Ok(mi) = MidiInput::new(CLIENT) else { return Vec::new() };
    mi.ports().iter().filter_map(|p| mi.port_name(p).ok()).collect()
}

impl MidiIo {
    pub fn new(auto: bool) -> MidiIo {
        MidiIo { target: DEFAULT_MATCH.into(), exact: false, auto, picked: false, input: None, output: None, port: None, last: None, goodbye: GOODBYE.to_vec(), refused: 0 }
    }

    /// [units] For one port, by its whole name.
    pub fn exactly(port: &str, auto: bool) -> MidiIo {
        MidiIo { target: port.into(), exact: true, ..MidiIo::new(auto) }
    }

    pub fn set_target(&mut self, name: Option<&str>) {
        self.target = name.unwrap_or(DEFAULT_MATCH).to_string();
        self.auto = true;
        self.picked = name.is_some();
    }
    /// [ctlview] The port housekeeping connects next (a known unit; not the user's choice).
    pub fn aim(&mut self, port: &str) {
        self.target = port.to_string();
        self.picked = false;
    }
    /// The user's chosen port, if it is there.
    pub fn picked_in(&self, ports: &[String]) -> Option<String> {
        ports.iter().find(|p| self.picked && self.matches(p)).cloned()
    }

    pub fn auto(&self) -> bool {
        self.auto
    }
    pub fn connected(&self) -> bool {
        self.input.is_some()
    }
    pub fn has_output(&self) -> bool {
        self.output.is_some()
    }

    pub fn matches(&self, name: &str) -> bool {
        name == self.target || !self.exact && name.to_lowercase().contains(&self.target.to_lowercase())
    }

    pub fn try_connect(&mut self, inner: Weak<Inner>, unit: &Arc<Unit>) -> Result<(), String> {
        ensure_coremidi_runloop();
        if self.input.is_some() {
            // Reconnect (maybe to a different port).
            let old = (self.input.take(), self.output.take());
            if let Some(mut o) = old.1 {
                for m in self.goodbye.chunks(3) {
                    let _ = o.send(m);
                }
            }
            drop(old.0);
        }
        let hello = map_bytes(unit, true);
        self.goodbye = map_bytes(unit, false);
        let mi = MidiInput::new(CLIENT).map_err(|e| e.to_string())?;
        let ports = mi.ports();
        // [units] Never a port another unit has: every message would count twice.
        let taken: Vec<String> = inner.upgrade().map_or_else(Vec::new, |i| {
            i.units().iter().filter(|u| u.id != unit.id && !u.port.is_empty()).map(|u| u.port.clone()).collect()
        });
        let port = ports
            .iter()
            .find(|p| mi.port_name(p).map(|n| self.matches(&n) && !taken.contains(&n)).unwrap_or(false))
            .ok_or_else(|| format!("no MIDI input matching \"{}\"", self.target))?
            .clone();
        let name = mi.port_name(&port).map_err(|e| e.to_string())?;
        // [units] A fresh start before the first message: the controller answers the hello with where its knobs are.
        if let Some(i) = inner.upgrade() {
            i.unit_connects(unit, &name);
            i.unit_back(unit);
        }
        let unit = Arc::downgrade(unit);
        let conn = mi
            .connect(
                &port,
                "summit-perform-in",
                move |ts_us, msg, _| {
                    // [crashaudit] CoreMIDI calls this from C: a panic in the mapping / command code must not
                    // unwind out of it (that aborts the app mid-set). Drop the message instead.
                    if let (Some(inner), Some(unit)) = (inner.upgrade(), unit.upgrade()) {
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| inner.unit_midi_in(&unit, msg, crate::state::host_seconds_from_midir(ts_us))));
                    }
                },
                (),
            )
            .map_err(|e| e.to_string())?;
        // Output port with the same name, for LEDs.
        let mut out = None;
        if let Ok(mo) = MidiOutput::new(CLIENT) {
            let oports = mo.ports();
            let op = oports
                .iter()
                .find(|p| mo.port_name(p).map(|n| n == name).unwrap_or(false))
                .or_else(|| oports.iter().find(|p| mo.port_name(p).map(|n| self.matches(&n)).unwrap_or(false)))
                .cloned();
            if let Some(op) = op {
                if let Ok(mut c) = mo.connect(&op, "summit-perform-out") {
                    for m in hello.chunks(3) {
                        let _ = c.send(m);
                    }
                    out = Some(c);
                }
            }
        }
        self.refused = 0;
        self.input = Some(conn);
        self.output = out;
        self.last = Some(name.clone());
        self.port = Some(name);
        Ok(())
    }

    pub fn is_dead(&self) -> bool {
        self.input.is_some() && self.refused >= DEAD_AFTER
    }

    /// Drop the connection if its port has gone, is among those that `went` since the last look, or takes nothing any
    /// more. Returns what to close (outside the lock).
    pub fn check_alive(&mut self, ports: &[String], went: &[String]) -> Closing {
        let Some(port) = self.port.clone() else { return Closing(None, None) };
        if self.input.is_some() && (!ports.contains(&port) || went.contains(&port) || self.refused >= DEAD_AFTER) {
            self.port = None;
            return Closing(self.input.take(), self.output.take());
        }
        Closing(None, None)
    }

    pub fn send(&mut self, bytes: &[u8]) {
        if let Some(o) = self.output.as_mut() {
            for msg in bytes.chunks(3) {
                if o.send(msg).is_err() {
                    self.refused += 1;
                    break;
                }
                self.refused = 0;
            }
        }
    }

    /// On exit: LEDs off, close everything.
    pub fn shutdown(&mut self) -> Closing {
        self.auto = false;
        self.close()
    }

    /// [units] Lights off and the port closed; `auto` stays (switched off by the user, not gone).
    pub fn close(&mut self) -> Closing {
        if let Some(o) = self.output.as_mut() {
            for m in self.goodbye.chunks(3) {
                let _ = o.send(m);
            }
        }
        self.port = None;
        Closing(self.input.take(), self.output.take())
    }
}


#[cfg(test)]
mod tests {
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    #[test]
    fn a_cable_back_within_a_second_is_seen() {
        let s = |v: &[(u32, &str)]| v.iter().map(|(r, n)| (*r, n.to_string())).collect::<Vec<_>>();
        let before = s(&[(7, "DDJ-FLX10"), (9, "Box")]);
        assert!(super::went(&before, &before).is_empty());
        assert!(super::went(&before, &s(&[(7, "DDJ-FLX10"), (9, "Box"), (12, "New")])).is_empty());
        assert_eq!(super::went(&before, &s(&[(9, "Box")])), ["DDJ-FLX10"]);
        assert_eq!(super::went(&before, &s(&[(11, "DDJ-FLX10"), (9, "Box")])), ["DDJ-FLX10"], "back as another one");
    }

    /// [r35] The housekeeping thread holds `midi` while it connects a controller (CoreMIDI, tens of ms) and then takes
    /// the mapper for the hello bytes. `state()` took them the other way round: a deadlock on a replug, and until then
    /// every controller event waited behind the UI's poll.
    #[test]
    fn a_state_poll_during_a_connect_never_blocks_the_controller() {
        let e = Arc::new(crate::Engine::new(crate::OutputConfig::null(48000)).unwrap());
        let connecting = e.inner.main.midi.lock().unwrap();
        let (tx, rx) = mpsc::channel();
        let poll = {
            let e = e.clone();
            std::thread::spawn(move || drop(e.state()))
        };
        std::thread::sleep(Duration::from_millis(100)); // the poll now waits for `midi`
        let event = {
            let e = e.clone();
            std::thread::spawn(move || {
                e.midi_in(&[0xB1, 0x00, 0x40]);
                let _ = tx.send(());
            })
        };
        let through = rx.recv_timeout(Duration::from_millis(500)).is_ok();
        drop(connecting);
        poll.join().unwrap();
        event.join().unwrap();
        assert!(through, "the event waited for the poll, the poll for the connect");
    }
}
