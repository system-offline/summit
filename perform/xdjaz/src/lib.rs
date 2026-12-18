//! Summit driver for the AlphaTheta XDJ-AZ jog screens and 10.1" display.
//!
//! The XDJ-AZ is not a framebuffer: in its HID software-control session the unit draws its own deck
//! UI from data the host sends (JPEG artwork, text, waveforms, beat grid, deck state). The session is
//! opened and held by a MIDI SysEx keep-alive every 200 ms; the data goes over a vendor HID interface.
//! See `perform/XDJAZ_DISPLAY.md` for the protocol and what is confirmed on hardware.
//!
//! Usage: `XdjAz::open()`, then `load(deck, &track)` once per track and `set_state(..)` / `pump(..)`
//! continuously (pump keeps the session alive, reads input and reconnects after an unplug).

pub mod protocol;

#[cfg(target_os = "macos")]
mod hid_macos;
#[cfg(target_os = "macos")]
mod midi_macos;

pub use protocol::{DataId, DeckState, Input, Key, OverviewCol, REPORT_LEN};
use std::time::{Duration, Instant};

#[derive(Debug)]
pub enum Error {
    NotFound,
    Io(i32),
    Unsupported,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotFound => write!(f, "XDJ-AZ not found (USB 2B73:004B HID + 'XDJ-AZ' MIDI)"),
            Error::Io(r) => write!(f, "XDJ-AZ I/O error 0x{r:08x}"),
            Error::Unsupported => write!(f, "XDJ-AZ display driver is macOS-only"),
        }
    }
}
impl std::error::Error for Error {}

/// Everything the unit shows for a loaded deck, from Summit's library and analysis.
#[derive(Clone, Debug, Default)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub bpm: f32,
    pub key: Option<Key>,
    pub total_ms: u32,
    /// 240x240 baseline JPEG for the jog screen.
    pub art_jpeg: Vec<u8>,
    /// 600 columns, see [`protocol::overview`].
    pub overview: Vec<OverviewCol>,
    /// 150 entries per second, see [`protocol::detail_entry`].
    pub detail: Vec<u16>,
    /// (beat in bar 1..4, ms).
    pub grid: Vec<(u8, u32)>,
}

#[cfg(target_os = "macos")]
struct Link {
    hid: hid_macos::Device,
    midi: midi_macos::MidiOut,
}

/// An XDJ-AZ display session.
pub struct XdjAz {
    #[cfg(target_os = "macos")]
    link: Option<Link>,
    tracks: [Option<Track>; 4],
    state: [DeckState; 4],
    app_name: String,
    last_keepalive: Option<Instant>,
    last_input: Option<Instant>,
    last_reconnect: Instant,
    /// Number of times the session was (re)established.
    pub sessions: u32,
}

impl XdjAz {
    /// Open the unit's HID and MIDI ports and send the first keep-alive. The unit must be in
    /// SOURCE > SOFTWARE CONTROL.
    pub fn open() -> Result<Self, Error> {
        #[cfg(target_os = "macos")]
        {
            let mut az = Self {
                link: None,
                tracks: Default::default(),
                state: Default::default(),
                app_name: "SUMMIT".into(),
                last_keepalive: None,
                last_input: None,
                last_reconnect: Instant::now(),
                sessions: 0,
            };
            az.connect()?;
            Ok(az)
        }
        #[cfg(not(target_os = "macos"))]
        Err(Error::Unsupported)
    }

    #[cfg(target_os = "macos")]
    fn connect(&mut self) -> Result<(), Error> {
        self.last_reconnect = Instant::now();
        let hid = hid_macos::Device::open(0x2b73, 0x004b)?;
        let midi = midi_macos::MidiOut::open("XDJ-AZ")?;
        self.link = Some(Link { hid, midi });
        self.last_input = None;
        self.keepalive()?;
        Ok(())
    }

    /// True while the unit answers the keep-alive (HID input within the last second).
    pub fn is_live(&self) -> bool {
        self.last_input.is_some_and(|t| t.elapsed() < Duration::from_secs(1))
    }

    fn drop_link(&mut self) {
        #[cfg(target_os = "macos")]
        {
            self.link = None;
        }
        self.last_input = None;
    }

    /// Send the session keep-alive now.
    pub fn keepalive(&mut self) -> Result<(), Error> {
        self.last_keepalive = Some(Instant::now());
        #[cfg(target_os = "macos")]
        if let Some(l) = &self.link {
            if let Err(e) = l.midi.send(&protocol::KEEPALIVE_SYSEX) {
                self.drop_link();
                return Err(e);
            }
        }
        Ok(())
    }

    fn send(&mut self, report: &[u8; REPORT_LEN]) -> Result<(), Error> {
        #[cfg(target_os = "macos")]
        {
            let Some(l) = &self.link else { return Err(Error::NotFound) };
            if let Err(e) = l.hid.send(report) {
                self.drop_link();
                return Err(e);
            }
            Ok(())
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = report;
            Err(Error::Unsupported)
        }
    }

    fn send_all(&mut self, reports: &[[u8; REPORT_LEN]]) -> Result<(), Error> {
        reports.iter().try_for_each(|r| self.send(r))
    }

    /// Application name (whole unit).
    pub fn set_app_name(&mut self, name: &str) -> Result<(), Error> {
        self.app_name = name.to_string();
        self.send(&protocol::text(0, DataId::AppName, name))
    }

    /// Load a track's display data onto deck 1..=4 (same order rekordbox uses).
    pub fn load(&mut self, deck: u8, t: &Track) -> Result<(), Error> {
        assert!((1..=4).contains(&deck));
        let k = deck as usize - 1;
        self.state[k] = DeckState { loaded: true, current_ms: 0, total_ms: t.total_ms, bpm: t.bpm, key: t.key };
        self.tracks[k] = Some(t.clone());
        self.send_track(deck)
    }

    fn send_track(&mut self, deck: u8) -> Result<(), Error> {
        let Some(t) = self.tracks[deck as usize - 1].clone() else { return Ok(()) };
        let ctl = protocol::control(&self.state);
        self.send(&ctl)?;
        self.send(&protocol::text(deck, DataId::Title, &t.title))?;
        self.send(&protocol::text(deck, DataId::Artist, &t.artist))?;
        self.send(&protocol::text(deck, DataId::Album, &t.album))?;
        self.send(&protocol::text(deck, DataId::BpmText, &format!("{}", (t.bpm * 100.0).round() as u32)))?;
        self.send(&protocol::text(deck, DataId::KeyText, &t.key.map(|k| k.camelot()).unwrap_or_default()))?;
        self.send(&protocol::hot_cues_empty(deck, t.total_ms))?;
        self.send(&protocol::cues_empty(deck, t.total_ms))?;
        self.send(&ctl)?;
        if !t.art_jpeg.is_empty() {
            self.send_all(&protocol::large_art(deck, &t.art_jpeg))?;
        }
        self.send_all(&protocol::overview(deck, &t.overview))?;
        self.send_all(&protocol::grid(deck, &t.grid))?;
        self.send_all(&protocol::detail(deck, &t.detail))?;
        self.send(&ctl)
    }

    /// Unload a deck.
    pub fn unload(&mut self, deck: u8) -> Result<(), Error> {
        let k = deck as usize - 1;
        self.tracks[k] = None;
        self.state[k] = DeckState::default();
        let ctl = protocol::control(&self.state);
        self.send(&ctl)
    }

    /// Update the playhead of a loaded deck (ms from track start).
    pub fn set_position(&mut self, deck: u8, ms: i64) {
        self.state[deck as usize - 1].current_ms = ms;
    }

    /// Displayed BPM of a loaded deck (the effective tempo, after the tempo fader).
    pub fn set_bpm(&mut self, deck: u8, bpm: f32) {
        self.state[deck as usize - 1].bpm = bpm;
    }

    /// Displayed key of a loaded deck (after key shift).
    pub fn set_key(&mut self, deck: u8, key: Option<Key>) {
        self.state[deck as usize - 1].key = key;
    }

    /// Whether a deck currently has a track on the unit.
    pub fn is_loaded(&self, deck: u8) -> bool {
        self.tracks[deck as usize - 1].is_some()
    }

    /// Plain MIDI to the unit (LEDs, jog ring). Whole messages only.
    pub fn send_midi(&mut self, bytes: &[u8]) -> Result<(), Error> {
        #[cfg(target_os = "macos")]
        {
            let Some(l) = &self.link else { return Err(Error::NotFound) };
            if bytes.is_empty() {
                return Ok(());
            }
            if let Err(e) = l.midi.send(bytes) {
                self.drop_link();
                return Err(e);
            }
            Ok(())
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = bytes;
            Err(Error::Unsupported)
        }
    }

    /// Send the 0x21 deck-state packet (call at 10-30 Hz while playing).
    pub fn send_state(&mut self) -> Result<(), Error> {
        let ctl = protocol::control(&self.state);
        self.send(&ctl)
    }

    /// Run the session for up to `wait`: keep-alive every 200 ms, collect HID input, and after an
    /// unplug or a power cycle reconnect and resend everything. Returns the input reports received.
    pub fn pump(&mut self, wait: Duration) -> Vec<Vec<u8>> {
        let end = Instant::now() + wait;
        let mut out = Vec::new();
        loop {
            #[cfg(target_os = "macos")]
            {
                if self.link.is_none() {
                    if self.last_reconnect.elapsed() >= Duration::from_secs(1) {
                        let _ = self.connect(); // sessions are counted when the unit answers
                    }
                } else if self.last_keepalive.map_or(true, |t| t.elapsed() >= protocol::KEEPALIVE_INTERVAL) {
                    let _ = self.keepalive();
                }
                if let Some(l) = &self.link {
                    let due = self.last_keepalive.unwrap_or_else(Instant::now) + protocol::KEEPALIVE_INTERVAL;
                    let slice = end.min(due).saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
                    let got = l.hid.poll(slice);
                    if !got.is_empty() {
                        if !self.is_live() {
                            // session (re)started: the unit forgets our data, resend it
                            self.sessions += 1;
                            self.last_input = Some(Instant::now());
                            let name = self.app_name.clone();
                            let _ = self.set_app_name(&name);
                            for d in 1..=4 {
                                let _ = self.send_track(d);
                            }
                        }
                        self.last_input = Some(Instant::now());
                        out.extend(got);
                    } else if self.last_input.is_some_and(|t| t.elapsed() > Duration::from_secs(3)) {
                        self.drop_link(); // unit stopped answering: unplugged or left SOFTWARE CONTROL
                    }
                } else {
                    std::thread::sleep(end.saturating_duration_since(Instant::now()).min(Duration::from_millis(100)));
                }
            }
            #[cfg(not(target_os = "macos"))]
            std::thread::sleep(end.saturating_duration_since(Instant::now()));
            if Instant::now() >= end {
                break;
            }
        }
        out
    }
}

impl Drop for XdjAz {
    fn drop(&mut self) {
        let _ = self.set_app_name("");
    }
}
