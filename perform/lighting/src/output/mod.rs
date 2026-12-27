//! DMX outputs. Each output is a [`DmxOutput`] owned by the render thread; dropping it closes the
//! socket / port. Add a device (e.g. the SoundSwitch Control One) by implementing the trait.

pub mod artnet;
pub mod control_one;
pub mod enttec;

/// A sink for rendered DMX frames, called from the render thread at ~44 Hz.
pub trait DmxOutput: Send {
    /// Short label for the UI ("Art-Net → 127.0.0.1:6454").
    fn name(&self) -> String;
    /// Send one frame: every universe the venue uses, 512 slots each (universe numbers 0-based).
    /// Errors are reported in the UI; the renderer keeps calling (outputs reconnect themselves).
    fn send(&mut self, universes: &[(u16, [u8; 512])]) -> Result<(), String>;
    /// Called once before the output is dropped (lighting off / output changed): leave fixtures dark.
    fn blackout(&mut self, universes: &[u16]) {
        let frames: Vec<(u16, [u8; 512])> = universes.iter().map(|u| (*u, [0u8; 512])).collect();
        let _ = self.send(&frames);
    }
}

/// Output selection, as the UI / FFI names it.
#[derive(Clone, Debug, PartialEq)]
pub enum OutputSpec {
    None,
    /// target "host[:port]" (default 127.0.0.1:6454).
    ArtNet { target: String },
    /// Serial device path (/dev/cu.usbserial-…) and which universe to send (USB Pro has one).
    Enttec { port: String, universe: u16 },
    /// SoundSwitch Control One / Micro DMX over USB (venue universes 0 and 1 → DMX 1 and 2).
    /// `serial` None = the first unit found. Opens the real device: only via an explicit user action.
    ControlOne { serial: Option<String> },
}

impl OutputSpec {
    pub fn open(&self) -> Result<Option<Box<dyn DmxOutput>>, String> {
        Ok(match self {
            OutputSpec::None => None,
            OutputSpec::ArtNet { target } => Some(Box::new(artnet::ArtNet::new(target)?)),
            OutputSpec::Enttec { port, universe } => Some(Box::new(enttec::Enttec::open(port, *universe)?)),
            OutputSpec::ControlOne { serial } => Some(Box::new(control_one::ControlOne::open_usb(serial.clone())?)),
        })
    }

    /// Open this output while `current` (its name) drives the lights: an output that can't take over right now is an
    /// error, so the caller leaves the running one alone. A Control One is otherwise opened in the background. (Another
    /// Control One can't be tried first: the running one may hold the same unit.)
    pub fn open_beside(&self, current: &str) -> Result<Option<Box<dyn DmxOutput>>, String> {
        match self {
            OutputSpec::ControlOne { serial } if !current.is_empty() && !current.starts_with("SoundSwitch") => {
                let c = control_one::ControlOne::open_usb(serial.clone())?;
                c.first_try(std::time::Duration::from_millis(1500))?;
                Ok(Some(Box::new(c)))
            }
            _ => self.open(),
        }
    }
}

/// Serial ports that look like DMX interfaces (FTDI / CDC): /dev/cu.usbserial*, /dev/cu.usbmodem*.
pub fn serial_ports() -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir("/dev")
        .map(|d| {
            d.flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| n.starts_with("cu.usbserial") || n.starts_with("cu.usbmodem"))
                .map(|n| format!("/dev/{n}"))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}
