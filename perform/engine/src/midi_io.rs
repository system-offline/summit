//! CoreMIDI (via midir) connection to the controller, with auto-reconnect. Mac / desktop only;
//! on Android, Kotlin owns BLE MIDI and forwards raw bytes to `Engine::midi_in`.

use std::sync::Weak;

use midir::{MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};

use crate::engine::Inner;
use crate::midi::{GOODBYE, HELLO};

/// Controllers agent: the active map's hello/goodbye (DJControl's `B0 7F 7F`/`B0 7F 00` by default).
fn map_bytes(inner: &Weak<Inner>, hello: bool) -> Vec<u8> {
    match inner.upgrade() {
        Some(i) => {
            let r = i.mapper.lock().unwrap_or_else(|e| e.into_inner());
            if hello { r.hello() } else { r.goodbye() }
        }
        None => if hello { HELLO.to_vec() } else { GOODBYE.to_vec() },
    }
}

const CLIENT: &str = "Summit Perform";
pub const DEFAULT_MATCH: &str = "DJControl";

pub struct MidiIo {
    /// Port name to look for: exact name, or a substring ("DJControl").
    target: String,
    auto: bool,
    /// The user chose `target` in the app (it wins over what would connect by itself).
    picked: bool,
    input: Option<MidiInputConnection<()>>,
    output: Option<MidiOutputConnection>,
    pub port: Option<String>,
    goodbye: Vec<u8>,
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
    let Ok(mi) = MidiInput::new(CLIENT) else { return Vec::new() };
    mi.ports().iter().filter_map(|p| mi.port_name(p).ok()).collect()
}

impl MidiIo {
    pub fn new(auto: bool) -> MidiIo {
        MidiIo { target: DEFAULT_MATCH.into(), auto, picked: false, input: None, output: None, port: None, goodbye: GOODBYE.to_vec() }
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
        name == self.target || name.to_lowercase().contains(&self.target.to_lowercase())
    }

    pub fn try_connect(&mut self, inner: Weak<Inner>) -> Result<(), String> {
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
        let hello = map_bytes(&inner, true);
        self.goodbye = map_bytes(&inner, false);
        let mi = MidiInput::new(CLIENT).map_err(|e| e.to_string())?;
        let ports = mi.ports();
        let port = ports
            .iter()
            .find(|p| mi.port_name(p).map(|n| self.matches(&n)).unwrap_or(false))
            .ok_or_else(|| format!("no MIDI input matching \"{}\"", self.target))?
            .clone();
        let name = mi.port_name(&port).map_err(|e| e.to_string())?;
        let conn = mi
            .connect(
                &port,
                "summit-perform-in",
                move |ts_us, msg, _| {
                    // [crashaudit] CoreMIDI calls this from C: a panic in the mapping / command code must not
                    // unwind out of it (that aborts the app mid-set). Drop the message instead.
                    if let Some(inner) = inner.upgrade() {
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| inner.midi_in_at(msg, crate::state::host_seconds_from_midir(ts_us))));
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
        self.input = Some(conn);
        self.output = out;
        self.port = Some(name);
        Ok(())
    }

    /// Drop the connection if its port has gone. Returns what to close (outside the lock).
    pub fn check_alive(&mut self, ports: &[String]) -> Closing {
        let Some(port) = self.port.clone() else { return Closing(None, None) };
        if self.input.is_some() && !ports.contains(&port) {
            self.port = None;
            return Closing(self.input.take(), self.output.take());
        }
        Closing(None, None)
    }

    pub fn send(&mut self, bytes: &[u8]) {
        if let Some(o) = self.output.as_mut() {
            for msg in bytes.chunks(3) {
                if o.send(msg).is_err() {
                    break;
                }
            }
        }
    }

    /// On exit: LEDs off, close everything.
    pub fn shutdown(&mut self) -> Closing {
        if let Some(o) = self.output.as_mut() {
            for m in self.goodbye.chunks(3) {
                let _ = o.send(m);
            }
        }
        self.auto = false;
        self.port = None;
        Closing(self.input.take(), self.output.take())
    }
}


#[cfg(test)]
mod tests {
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    /// [r35] The housekeeping thread holds `midi` while it connects a controller (CoreMIDI, tens of ms) and then takes
    /// the mapper for the hello bytes. `state()` took them the other way round: a deadlock on a replug, and until then
    /// every controller event waited behind the UI's poll.
    #[test]
    fn a_state_poll_during_a_connect_never_blocks_the_controller() {
        let e = Arc::new(crate::Engine::new(crate::OutputConfig::null(48000)).unwrap());
        let connecting = e.inner.midi.lock().unwrap();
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
