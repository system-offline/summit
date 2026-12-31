//! Summit driver for the AlphaTheta XDJ-AZ jog screens and 10.1" display.
//!
//! The XDJ-AZ is not a framebuffer: in its HID software-control session the unit draws its own deck
//! UI from data the host sends (JPEG artwork, text, waveforms, beat grid, deck state). The session is
//! opened and held by a MIDI SysEx keep-alive every 200 ms; the data goes over a vendor HID interface.
//! See `perform/XDJAZ_DISPLAY.md` for the protocol and what is confirmed on hardware.
//!
//! Usage: `XdjAz::open()`, then `load(deck, &track)` once per track and `set_state(..)` / `pump(..)`
//! continuously (pump keeps the session alive, reads input and reconnects after an unplug).

mod control_codec;
pub mod protocol;
pub mod sim;

#[cfg(target_os = "macos")]
mod hid_macos;
#[cfg(target_os = "macos")]
mod midi_macos;

pub use protocol::{
    decode_control_deck, parse_input, BrowseDetail, BrowseIcon, BrowseLine, DataId, DeckState, HotCue, Input, Key,
    OverviewCol, PlayStatus, SyncMode, TempoRange, REPORT_LEN,
};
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
    /// Hot cues A..H (`0x30`) for the full-track overview waveform.
    pub hot_cues: [HotCue; 8],
}

/// How the driver reaches the unit: HID reports out and in, MIDI out (keep-alive, LEDs).
/// [`MacTransport`] is the real device; [`sim::VirtualAz`] records and answers in tests.
pub trait Transport {
    fn send_hid(&mut self, report: &[u8; REPORT_LEN]) -> Result<(), Error>;
    /// Wait up to `wait` for input reports (pumping whatever event loop the transport needs).
    fn poll_hid(&mut self, wait: Duration) -> Vec<Vec<u8>>;
    fn send_midi(&mut self, bytes: &[u8]) -> Result<(), Error>;
}

/// The real unit: IOHID (2B73:004B) + CoreMIDI destination "XDJ-AZ".
#[cfg(target_os = "macos")]
pub struct MacTransport {
    hid: hid_macos::Device,
    midi: midi_macos::MidiOut,
}

#[cfg(target_os = "macos")]
impl MacTransport {
    pub fn open() -> Result<Self, Error> {
        let hid = hid_macos::Device::open(0x2b73, 0x004b)?;
        let midi = midi_macos::MidiOut::open("XDJ-AZ")?;
        Ok(Self { hid, midi })
    }
}

#[cfg(target_os = "macos")]
impl Transport for MacTransport {
    fn send_hid(&mut self, report: &[u8; REPORT_LEN]) -> Result<(), Error> {
        self.hid.send(report)
    }
    fn poll_hid(&mut self, wait: Duration) -> Vec<Vec<u8>> {
        self.hid.poll(wait)
    }
    fn send_midi(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.midi.send(bytes)
    }
}

/// No answer for this long: the unit is gone. A shorter pause is only that; the sound stays on it.
const SILENT: Duration = Duration::from_secs(3);
/// Refused messages one after the other for this long: the unit is gone. One alone means nothing.
const REFUSING: Duration = Duration::from_millis(300);

type Opener = Box<dyn FnMut() -> Result<Box<dyn Transport>, Error>>;

/// Browser list, detail metadata, and thumbnail artwork shown on the XDJ-AZ 10.1" display.
#[derive(Clone, Debug, PartialEq)]
pub struct BrowserView {
    pub title: String,
    pub lines: Vec<BrowseLine>,
    pub detail: Option<BrowseDetail>,
    /// Thumbnail JPEG (`<= 65535` bytes).
    pub art_jpeg: Vec<u8>,
}

impl Default for BrowserView {
    fn default() -> Self {
        Self { title: "SUMMIT".into(), lines: Vec::new(), detail: None, art_jpeg: Vec::new() }
    }
}

/// An XDJ-AZ display session.
pub struct XdjAz {
    link: Option<Box<dyn Transport>>,
    opener: Opener,
    tracks: [Option<Track>; 4],
    state: [DeckState; 4],
    app_name: String,
    browser: BrowserView,
    last_keepalive: Option<Instant>,
    last_input: Option<Instant>,
    last_reconnect: Instant,
    /// Since when every HID report / every MIDI message has been refused.
    refused: [Option<Instant>; 2],
    /// Number of times the session was (re)established.
    pub sessions: u32,
}

impl XdjAz {
    /// Open the unit's HID and MIDI ports and send the first keep-alive. The unit must be in
    /// SOURCE > SOFTWARE CONTROL.
    pub fn open() -> Result<Self, Error> {
        #[cfg(target_os = "macos")]
        {
            Self::with_opener(Box::new(|| MacTransport::open().map(|t| Box::new(t) as Box<dyn Transport>)))
        }
        #[cfg(not(target_os = "macos"))]
        Err(Error::Unsupported)
    }

    /// A session over any transport; `opener` is called again to reconnect after a loss.
    pub fn with_opener(opener: Opener) -> Result<Self, Error> {
        let mut az = Self {
            link: None,
            opener,
            tracks: Default::default(),
            state: Default::default(),
            app_name: "SUMMIT".into(),
            browser: BrowserView::default(),
            last_keepalive: None,
            last_input: None,
            last_reconnect: Instant::now(),
            refused: [None; 2],
            sessions: 0,
        };
        az.connect()?;
        Ok(az)
    }

    fn connect(&mut self) -> Result<(), Error> {
        self.last_reconnect = Instant::now();
        self.link = Some((self.opener)()?);
        self.last_input = None;
        self.refused = [None; 2];
        self.keepalive().inspect_err(|_| self.drop_link())
    }

    /// The result of a send on HID (0) or MIDI (1): the link is given up once nothing gets through any more.
    fn sent(&mut self, on: usize, r: Result<(), Error>) -> Result<(), Error> {
        if r.is_ok() {
            self.refused[on] = None;
        } else if self.refused[on].get_or_insert_with(Instant::now).elapsed() >= REFUSING {
            self.drop_link();
        }
        r
    }

    /// True while the unit answers the keep-alive.
    pub fn is_live(&self) -> bool {
        self.last_input.is_some_and(|t| t.elapsed() < SILENT)
    }

    fn drop_link(&mut self) {
        self.link = None;
        self.last_input = None;
        self.refused = [None; 2];
    }

    /// Send the session keep-alive now.
    pub fn keepalive(&mut self) -> Result<(), Error> {
        self.last_keepalive = Some(Instant::now());
        if let Some(l) = self.link.as_mut() {
            let r = l.send_midi(&protocol::KEEPALIVE_SYSEX);
            return self.sent(1, r);
        }
        Ok(())
    }

    fn send(&mut self, report: &[u8; REPORT_LEN]) -> Result<(), Error> {
        let Some(l) = self.link.as_mut() else { return Err(Error::NotFound) };
        let r = l.send_hid(report);
        self.sent(0, r)
    }

    fn send_all(&mut self, reports: &[[u8; REPORT_LEN]]) -> Result<(), Error> {
        reports.iter().try_for_each(|r| self.send(r))
    }

    /// Application name (whole unit).
    pub fn set_app_name(&mut self, name: &str) -> Result<(), Error> {
        self.app_name = name.to_string();
        self.send(&protocol::text(0, DataId::AppName, name))
    }

    /// Update and send the 10.1" Software Control browser (`0x2a`, `0x3a`, `0x2b`).
    pub fn set_browser(&mut self, view: &BrowserView) -> Result<(), Error> {
        self.browser = view.clone();
        self.send_browser()
    }

    fn send_browser(&mut self) -> Result<(), Error> {
        let title = if self.browser.title.is_empty() { "SUMMIT" } else { self.browser.title.as_str() };
        self.send_all(&protocol::browse(title, &self.browser.lines))?;
        let detail = self.browser.detail.clone().unwrap_or_default();
        self.send_all(&protocol::detailed_browse(&detail))?;
        self.send_all(&protocol::album_art(&self.browser.art_jpeg))
    }

    /// Load a track's display data onto deck 1..=4 (same order rekordbox uses).
    pub fn load(&mut self, deck: u8, t: &Track) -> Result<(), Error> {
        assert!((1..=4).contains(&deck));
        let k = deck as usize - 1;
        let prev = &self.state[k];
        self.state[k] = DeckState {
            loaded: true,
            play_status: PlayStatus::Cued,
            current_ms: 0,
            total_ms: t.total_ms,
            bpm: t.bpm,
            original_bpm: t.bpm,
            key: t.key,
            tempo_range: prev.tempo_range,
            master_tempo: prev.master_tempo,
            quantize: prev.quantize,
            slip: prev.slip,
            ..Default::default()
        };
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
        let bpm_text = if t.bpm <= 0.0 { String::new() } else { format!("{}", (t.bpm * 100.0).round() as u32) };
        self.send(&protocol::text(deck, DataId::BpmText, &bpm_text))?;
        self.send(&protocol::text(deck, DataId::KeyText, &t.key.map(|k| k.camelot()).unwrap_or_default()))?;
        self.send(&protocol::hot_cues(deck, t.total_ms, &t.hot_cues))?;
        self.send(&protocol::cues_empty(deck, t.total_ms))?;
        self.send(&ctl)?;
        self.send_all(&protocol::large_art(deck, &t.art_jpeg))?;
        self.send_all(&protocol::overview(deck, &t.overview))?;
        self.send_all(&protocol::grid(deck, &t.grid))?;
        self.send_all(&protocol::detail(deck, &t.detail))?;
        self.send(&ctl)
    }

    /// Incrementally update a loaded deck's jog-screen artwork (`0x33`) without wiping live
    /// `0x21` playhead, transport, or loop state.
    pub fn update_artwork(&mut self, deck: u8, jpeg: &[u8]) -> Result<(), Error> {
        assert!((1..=4).contains(&deck));
        let k = deck as usize - 1;
        let Some(t) = self.tracks[k].as_mut() else { return Ok(()) };
        t.art_jpeg = jpeg.to_vec();
        self.send_all(&protocol::large_art(deck, jpeg))
    }

    /// Incrementally update a loaded deck's hot cues (`0x30`) without wiping live `0x21`
    /// playhead, transport, or loop state.
    pub fn update_hot_cues(&mut self, deck: u8, hot_cues: &[HotCue; 8]) -> Result<(), Error> {
        assert!((1..=4).contains(&deck));
        let k = deck as usize - 1;
        let Some(t) = self.tracks[k].as_mut() else { return Ok(()) };
        t.hot_cues = *hot_cues;
        let total_ms = t.total_ms;
        self.send(&protocol::hot_cues(deck, total_ms, hot_cues))
    }

    /// Incrementally update a loaded deck's beat grid (`0x2f`) without wiping live `0x21`
    /// playhead, transport, or loop state.
    pub fn update_grid(&mut self, deck: u8, beats: &[(u8, u32)]) -> Result<(), Error> {
        assert!((1..=4).contains(&deck));
        let k = deck as usize - 1;
        let Some(t) = self.tracks[k].as_mut() else { return Ok(()) };
        t.grid = beats.to_vec();
        self.send_all(&protocol::grid(deck, beats))
    }

    /// Incrementally update a loaded deck's BPM text (`0x25`) without wiping waveform, artwork,
    /// or playhead state. Sends `""` when `bpm <= 0.0` (practice mode).
    pub fn update_bpm_text(&mut self, deck: u8, bpm: f32) -> Result<(), Error> {
        assert!((1..=4).contains(&deck));
        let k = deck as usize - 1;
        let Some(t) = self.tracks[k].as_mut() else { return Ok(()) };
        t.bpm = bpm.max(0.0);
        let txt = if bpm <= 0.0 { String::new() } else { format!("{}", (bpm * 100.0).round() as u32) };
        self.send(&protocol::text(deck, DataId::BpmText, &txt))
    }

    /// Incrementally update a loaded deck's beat grid (`0x2f`) and moving detail waveform (`0x2e`)
    /// without wiping the full-track overview (`0x2c`) or live `0x21` playhead, transport, or loop
    /// state. Pass empty slices to blank the moving waveform and grid (practice mode).
    pub fn update_detail_and_grid(
        &mut self,
        deck: u8,
        detail: &[u16],
        grid: &[(u8, u32)],
    ) -> Result<(), Error> {
        assert!((1..=4).contains(&deck));
        let k = deck as usize - 1;
        if self.tracks[k].is_none() {
            return Ok(());
        }
        self.send_all(&protocol::grid(deck, grid))?;
        self.send_all(&protocol::detail(deck, detail))?;
        if let Some(t) = self.tracks[k].as_mut() {
            t.detail = detail.to_vec();
            t.grid = grid.to_vec();
        }
        Ok(())
    }

    /// Unload a deck. Mutates internal state only after HID writes succeed so transient
    /// errors remain retryable on the next poll.
    pub fn unload(&mut self, deck: u8) -> Result<(), Error> {
        assert!((1..=4).contains(&deck));
        let k = deck as usize - 1;
        let mut next_state = self.state.clone();
        next_state[k] = DeckState::default();
        self.send_all(&protocol::large_art(deck, &[]))?;
        let ctl = protocol::control(&next_state);
        self.send(&ctl)?;
        self.tracks[k] = None;
        self.state[k] = DeckState::default();
        Ok(())
    }

    /// Mutable access to a deck's 0x21 state (deck 1..=4).
    pub fn deck_state_mut(&mut self, deck: u8) -> &mut DeckState {
        assert!((1..=4).contains(&deck));
        &mut self.state[deck as usize - 1]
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
        let Some(l) = self.link.as_mut() else { return Err(Error::NotFound) };
        if bytes.is_empty() {
            return Ok(());
        }
        let r = l.send_midi(bytes);
        self.sent(1, r)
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
            if self.link.is_none() {
                if self.last_reconnect.elapsed() >= Duration::from_secs(1) {
                    let _ = self.connect(); // sessions are counted when the unit answers
                }
            } else if self.last_keepalive.map_or(true, |t| t.elapsed() >= protocol::KEEPALIVE_INTERVAL) {
                let _ = self.keepalive();
            }
            if self.link.is_some() {
                let due = self.last_keepalive.unwrap_or_else(Instant::now) + protocol::KEEPALIVE_INTERVAL;
                let slice = end.min(due).saturating_duration_since(Instant::now()).max(Duration::from_micros(100));
                let got = self.link.as_mut().map(|l| l.poll_hid(slice)).unwrap_or_default();
                if !got.is_empty() {
                    if !self.is_live() {
                        // session (re)started: the unit forgets our data, resend it
                        self.sessions += 1;
                        self.last_input = Some(Instant::now());
                        let name = self.app_name.clone();
                        let _ = self.set_app_name(&name);
                        let _ = self.send_browser();
                        for d in 1..=4 {
                            let _ = self.send_track(d);
                        }
                    }
                    self.last_input = Some(Instant::now());
                    out.extend(got);
                } else if self.last_input.is_some_and(|t| t.elapsed() >= SILENT) {
                    self.drop_link(); // unit stopped answering: unplugged or left SOFTWARE CONTROL
                }
            } else {
                std::thread::sleep(end.saturating_duration_since(Instant::now()).min(Duration::from_millis(100)));
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn practice_mode_bpm_text_is_empty_when_zero_and_updates_incrementally() {
        let sim = sim::SimHandle::default();
        let opener_sim = sim.clone();
        let mut az = XdjAz::with_opener(Box::new(move || {
            opener_sim.open().map(|t| Box::new(t) as Box<dyn Transport>)
        }))
        .unwrap();

        let track = Track { title: "Test".into(), bpm: 0.0, total_ms: 60_000, ..Default::default() };
        az.load(1, &track).unwrap();
        assert_eq!(sim.lock().text(1, DataId::BpmText).as_deref(), Some(""));
        assert_eq!(sim.lock().deck_bpm(1), Some(0.0));

        let before = sim.lock().hid_out.len();
        az.update_bpm_text(1, 128.5).unwrap();
        {
            let l = sim.lock();
            assert_eq!(l.hid_out.len(), before + 1, "update_bpm_text sends only one packet");
            assert_eq!(l.hid_out[before].1[1], DataId::BpmText as u8);
            assert_eq!(l.text(1, DataId::BpmText).as_deref(), Some("12850"));
        }

        let before2 = sim.lock().hid_out.len();
        az.update_bpm_text(1, 0.0).unwrap();
        {
            let l = sim.lock();
            assert_eq!(l.hid_out.len(), before2 + 1, "update_bpm_text sends only one packet");
            assert_eq!(l.hid_out[before2].1[1], DataId::BpmText as u8);
            assert_eq!(l.text(1, DataId::BpmText).as_deref(), Some(""));
        }
    }

    #[test]
    fn practice_mode_detail_and_grid_blank_while_overview_stays_intact() {
        let sim = sim::SimHandle::default();
        let opener_sim = sim.clone();
        let mut az = XdjAz::with_opener(Box::new(move || {
            opener_sim.open().map(|t| Box::new(t) as Box<dyn Transport>)
        }))
        .unwrap();

        let track = Track {
            title: "Wave".into(),
            bpm: 128.0,
            total_ms: 10_000,
            overview: vec![OverviewCol { color1: 0x07E0, color2: 0xFFFF, h1: 40, h2: 20, kind: 0 }; protocol::OVERVIEW_COLS],
            detail: vec![protocol::detail_entry(7, 5, 2, 20); 1500],
            grid: protocol::even_grid(128.0, 0.0, 10_000),
            ..Default::default()
        };
        az.load(1, &track).unwrap();
        az.set_position(1, 4_321);
        az.send_state().unwrap();

        {
            let l = sim.lock();
            let items = l.items().unwrap();
            let ov = &items[&(1, DataId::Overview as u8)].payload;
            assert_eq!(ov[0], 0x80);
            assert!(ov[1..1 + protocol::OVERVIEW_COLS * 7].iter().any(|&b| b != 0));
            let dt = &items[&(1, DataId::Detail as u8)].payload;
            assert_eq!(u32::from_le_bytes(dt[..4].try_into().unwrap()), 1500);
            let gr = &items[&(1, DataId::Grid as u8)].payload;
            assert!(u16::from_le_bytes(gr[..2].try_into().unwrap()) > 0);
            assert_eq!(l.deck_time_ms(1), Some(4_321));
        }

        let before = sim.lock().hid_out.len();
        az.update_detail_and_grid(1, &[], &[]).unwrap();
        {
            let l = sim.lock();
            let sent = &l.hid_out[before..];
            assert!(
                sent.iter().all(|(_, r)| r[1] == DataId::Grid as u8 || r[1] == DataId::Detail as u8),
                "update_detail_and_grid must send only 0x2f and 0x2e"
            );
            let items = l.items().unwrap();
            let ov = &items[&(1, DataId::Overview as u8)].payload;
            assert_eq!(ov[0], 0x80);
            assert!(ov[1..1 + protocol::OVERVIEW_COLS * 7].iter().any(|&b| b != 0), "overview stays intact");
            let dt = &items[&(1, DataId::Detail as u8)].payload;
            assert_eq!(u32::from_le_bytes(dt[..4].try_into().unwrap()), 0, "detail blanked");
            let gr = &items[&(1, DataId::Grid as u8)].payload;
            assert_eq!(u16::from_le_bytes(gr[..2].try_into().unwrap()), 0, "grid blanked");
            assert_eq!(l.deck_time_ms(1), Some(4_321), "0x21 playhead unchanged");
        }

        az.update_detail_and_grid(1, &track.detail, &track.grid).unwrap();
        {
            let l = sim.lock();
            let items = l.items().unwrap();
            let ov = &items[&(1, DataId::Overview as u8)].payload;
            assert!(ov[1..1 + protocol::OVERVIEW_COLS * 7].iter().any(|&b| b != 0), "overview stays intact");
            let dt = &items[&(1, DataId::Detail as u8)].payload;
            assert_eq!(u32::from_le_bytes(dt[..4].try_into().unwrap()), 1500, "detail restored");
            let gr = &items[&(1, DataId::Grid as u8)].payload;
            assert_eq!(u16::from_le_bytes(gr[..2].try_into().unwrap()) as usize, track.grid.len(), "grid restored");
            assert_eq!(l.deck_time_ms(1), Some(4_321), "0x21 playhead unchanged");
        }
    }
}
