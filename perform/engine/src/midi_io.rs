//! CoreMIDI (via midir) connection to the controller, with auto-reconnect. Mac / desktop only;
//! on Android, Kotlin owns BLE MIDI and forwards raw bytes to `Engine::midi_in`.

use std::sync::Weak;

use midir::{MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};

use crate::engine::Inner;
use crate::midi::{GOODBYE, HELLO};

const CLIENT: &str = "Summit Perform";
pub const DEFAULT_MATCH: &str = "DJControl";

pub struct MidiIo {
    /// Port name to look for: exact name, or a substring ("DJControl").
    target: String,
    auto: bool,
    input: Option<MidiInputConnection<()>>,
    output: Option<MidiOutputConnection>,
    pub port: Option<String>,
}

/// Connections taken out of the lock to be dropped (closing can wait on CoreMIDI callbacks).
pub struct Closing(#[allow(dead_code)] Option<MidiInputConnection<()>>, #[allow(dead_code)] Option<MidiOutputConnection>);

pub fn list_ports() -> Vec<String> {
    let Ok(mi) = MidiInput::new(CLIENT) else { return Vec::new() };
    mi.ports().iter().filter_map(|p| mi.port_name(p).ok()).collect()
}

impl MidiIo {
    pub fn new(auto: bool) -> MidiIo {
        MidiIo { target: DEFAULT_MATCH.into(), auto, input: None, output: None, port: None }
    }

    pub fn set_target(&mut self, name: Option<&str>) {
        self.target = name.unwrap_or(DEFAULT_MATCH).to_string();
        self.auto = true;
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

    fn matches(&self, name: &str) -> bool {
        name == self.target || name.to_lowercase().contains(&self.target.to_lowercase())
    }

    pub fn try_connect(&mut self, inner: Weak<Inner>) -> Result<(), String> {
        if self.input.is_some() {
            // Reconnect (maybe to a different port).
            let old = (self.input.take(), self.output.take());
            if let Some(mut o) = old.1 {
                let _ = o.send(&GOODBYE);
            }
            drop(old.0);
        }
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
                move |_ts, msg, _| {
                    if let Some(inner) = inner.upgrade() {
                        inner.midi_in(msg);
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
                    let _ = c.send(&HELLO);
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
    pub fn check_alive(&mut self) -> Closing {
        let Some(port) = self.port.clone() else { return Closing(None, None) };
        if self.input.is_some() && !list_ports().contains(&port) {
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
            let _ = o.send(&GOODBYE);
        }
        self.auto = false;
        self.port = None;
        Closing(self.input.take(), self.output.take())
    }
}
