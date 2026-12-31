//! A virtual XDJ-AZ for tests and development without the unit.
//!
//! [`VirtualAz`] is a [`Transport`]: it answers the MIDI keep-alive with a 256-byte HID input
//! report ~50 ms later (as the unit does: `00 20 c0 …`), records every HID report and MIDI
//! message we send with its time, and can be unplugged and replugged. [`SimLog`] (shared through
//! [`SimHandle`]) reassembles the display data per deck and checks it: keep-alive cadence, 0x21
//! deck-state cadence and jitter, fragment headers, text, artwork, waveforms, LEDs.
//!
//! Scripted input (the unit's MIDI) is not part of the transport: the engine reads MIDI from its
//! own port, so a harness feeds it there (see `perform_engine::controller_sim`).

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::protocol::{self, DataId, KEEPALIVE_SYSEX, REPORT_LEN};
use crate::{Error, Transport};

/// Reply delay to a keep-alive (the unit: 50–100 ms, first one up to 0.45 s).
pub const REPLY_DELAY: Duration = Duration::from_millis(50);

#[derive(Default)]
pub struct SimLog {
    pub start: Option<Instant>,
    /// (time, report) for every HID output report.
    pub hid_out: Vec<(Instant, Vec<u8>)>,
    /// (time, bytes) for every MIDI send (keep-alive, LEDs, jog ring).
    pub midi_out: Vec<(Instant, Vec<u8>)>,
    /// Unplugged: every send fails and nothing answers.
    pub unplugged: bool,
    /// This many sends from now on are refused, though the unit is there.
    pub refuse: u32,
    /// The unit answers keep-alives (false = "USB - MIDI" mode, no session).
    pub responding: bool,
    pending_replies: Vec<Instant>,
    /// Extra HID input to deliver: (due, report).
    pub hid_script: Vec<(Instant, Vec<u8>)>,
    pub opens: u32,
}

/// Shared view of a virtual unit (the transport itself is owned by the driver).
#[derive(Clone)]
pub struct SimHandle(pub Arc<Mutex<SimLog>>);

impl Default for SimHandle {
    fn default() -> Self {
        SimHandle(Arc::new(Mutex::new(SimLog { responding: true, ..Default::default() })))
    }
}

pub struct VirtualAz {
    log: Arc<Mutex<SimLog>>,
}

/// The idle input report the unit sends while the session is live.
pub fn idle_input() -> Vec<u8> {
    let mut r = vec![0u8; 256];
    r[1] = 0x20;
    r[2] = 0xc0;
    r
}

impl SimHandle {
    /// A transport onto this virtual unit (call again to "reconnect").
    pub fn open(&self) -> Result<VirtualAz, Error> {
        let mut l = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if l.unplugged {
            return Err(Error::NotFound);
        }
        l.opens += 1;
        l.start.get_or_insert_with(Instant::now);
        Ok(VirtualAz { log: self.0.clone() })
    }

    pub fn lock(&self) -> std::sync::MutexGuard<'_, SimLog> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_unplugged(&self, on: bool) {
        self.lock().unplugged = on;
    }

    /// Deliver a HID input report `after` from now (e.g. a jog block).
    pub fn script_hid(&self, after: Duration, report: Vec<u8>) {
        self.lock().hid_script.push((Instant::now() + after, report));
    }
}

impl Transport for VirtualAz {
    fn send_hid(&mut self, report: &[u8; REPORT_LEN]) -> Result<(), Error> {
        let mut l = self.log.lock().unwrap_or_else(|e| e.into_inner());
        if l.unplugged {
            return Err(Error::Io(-536870186)); // kIOReturnNotAttached-like
        }
        if l.refuse > 0 {
            l.refuse -= 1;
            return Err(Error::Io(-536870184)); // kIOReturnBusy-like
        }
        l.hid_out.push((Instant::now(), report.to_vec()));
        Ok(())
    }

    fn poll_hid(&mut self, wait: Duration) -> Vec<Vec<u8>> {
        let end = Instant::now() + wait;
        loop {
            {
                let mut l = self.log.lock().unwrap_or_else(|e| e.into_inner());
                let now = Instant::now();
                let mut out = Vec::new();
                if !l.unplugged {
                    let before = l.pending_replies.len();
                    l.pending_replies.retain(|&t| t > now);
                    for _ in l.pending_replies.len()..before {
                        out.push(idle_input());
                    }
                    let (due, rest): (Vec<_>, Vec<_>) = l.hid_script.drain(..).partition(|(t, _)| *t <= now);
                    l.hid_script = rest;
                    out.extend(due.into_iter().map(|(_, r)| r));
                }
                if !out.is_empty() {
                    return out;
                }
            }
            let now = Instant::now();
            if now >= end {
                return Vec::new();
            }
            std::thread::sleep((end - now).min(Duration::from_micros(250)));
        }
    }

    fn send_midi(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let mut l = self.log.lock().unwrap_or_else(|e| e.into_inner());
        if l.unplugged {
            return Err(Error::Io(-50));
        }
        let now = Instant::now();
        l.midi_out.push((now, bytes.to_vec()));
        if bytes == KEEPALIVE_SYSEX && l.responding {
            l.pending_replies.push(now + REPLY_DELAY);
        }
        Ok(())
    }
}

/// Interval statistics in ms: (count, mean, p99 |dt − target|, max |dt − target|).
pub fn interval_stats(times: &[Instant], target_ms: f64) -> (usize, f64, f64, f64) {
    let dts: Vec<f64> = times.windows(2).map(|w| (w[1] - w[0]).as_secs_f64() * 1000.0).collect();
    if dts.is_empty() {
        return (0, 0.0, 0.0, 0.0);
    }
    let mean = dts.iter().sum::<f64>() / dts.len() as f64;
    let mut dev: Vec<f64> = dts.iter().map(|d| (d - target_ms).abs()).collect();
    dev.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p99 = dev[(dev.len() * 99 / 100).min(dev.len() - 1)];
    (dts.len(), mean, p99, *dev.last().unwrap())
}

fn deck_time(p: &[u8], deck: u8) -> Option<i64> {
    let d = protocol::decode_control_deck(p, deck)?;
    d.loaded.then_some(d.current_ms)
}

/// Smoothness of a playing deck's shown time: p99 and max |Δshown − Δsent × speed| in ms over
/// consecutive 0x21 reports (0 = the display advances exactly with wall time).
pub fn position_error(times: &[(Instant, i64)], speed: f64) -> (f64, f64) {
    let mut e: Vec<f64> = times
        .windows(2)
        .map(|w| ((w[1].1 - w[0].1) as f64 - (w[1].0 - w[0].0).as_secs_f64() * 1000.0 * speed).abs())
        .collect();
    if e.is_empty() {
        return (0.0, 0.0);
    }
    e.sort_by(|a, b| a.partial_cmp(b).unwrap());
    (e[(e.len() * 99 / 100).min(e.len() - 1)], *e.last().unwrap())
}

/// The last complete copy of one data item (deck, id), reassembled from its fragments.
#[derive(Debug, Clone)]
pub struct Item {
    pub at: Instant,
    pub payload: Vec<u8>,
    pub fragments: u16,
}

impl SimLog {
    /// Times of keep-alive sends.
    pub fn keepalives(&self) -> Vec<Instant> {
        self.midi_out.iter().filter(|(_, b)| b[..] == KEEPALIVE_SYSEX).map(|(t, _)| *t).collect()
    }

    /// Times of 0x21 deck-state reports (optionally only after `since`).
    pub fn control_times(&self, since: Option<Instant>) -> Vec<Instant> {
        self.hid_out
            .iter()
            .filter(|(t, r)| r[1] == DataId::Control as u8 && since.map_or(true, |s| *t >= s))
            .map(|(t, _)| *t)
            .collect()
    }

    /// The latest 0x21 report.
    pub fn last_control(&self) -> Option<&[u8]> {
        self.hid_out.iter().rev().find(|(_, r)| r[1] == DataId::Control as u8).map(|(_, r)| &r[..])
    }

    /// Every (send time, shown ms) of a deck from 0x21 reports after `since` (loaded decks only).
    pub fn deck_times(&self, deck: u8, since: Instant) -> Vec<(Instant, i64)> {
        self.hid_out
            .iter()
            .filter(|(t, r)| r[1] == DataId::Control as u8 && *t >= since)
            .filter_map(|(t, r)| deck_time(r, deck).map(|ms| (*t, ms)))
            .collect()
    }

    /// Current time a deck (1..4) shows, ms, from the latest 0x21 (None if not loaded).
    pub fn deck_time_ms(&self, deck: u8) -> Option<i64> {
        deck_time(self.last_control()?, deck)
    }

    /// Displayed BPM of a deck from the latest 0x21.
    pub fn deck_bpm(&self, deck: u8) -> Option<f32> {
        let d = protocol::decode_control_deck(self.last_control()?, deck)?;
        d.loaded.then_some(d.bpm)
    }

    /// Tempo range code (1=6%, 2=10%, 3=16%, 4=WIDE) from the latest 0x21.
    pub fn deck_tempo_range(&self, deck: u8) -> Option<u8> {
        Some(protocol::decode_control_deck(self.last_control()?, deck)?.tempo_range as u8)
    }

    /// Tempo percentage from the latest 0x21 (signed hundredths of a percent).
    pub fn deck_tempo_pct(&self, deck: u8) -> Option<f32> {
        Some(protocol::decode_control_deck(self.last_control()?, deck)?.tempo_pct)
    }

    /// Master tempo (key lock) flag from the latest 0x21.
    pub fn deck_master_tempo(&self, deck: u8) -> Option<bool> {
        Some(protocol::decode_control_deck(self.last_control()?, deck)?.master_tempo)
    }

    /// Play status from the latest 0x21 (0 unloaded, 1 playing, 2 paused, 3 cued).
    pub fn deck_play_status(&self, deck: u8) -> Option<u8> {
        Some(protocol::decode_control_deck(self.last_control()?, deck)?.play_status as u8)
    }

    /// Control flags from the latest 0x21: `(master, sync_mode, quantize, key_sync, slip)`.
    pub fn deck_flags(&self, deck: u8) -> Option<(bool, u8, bool, bool, bool)> {
        let d = protocol::decode_control_deck(self.last_control()?, deck)?;
        Some((d.master, d.sync_mode as u8, d.quantize, d.key_sync, d.slip))
    }

    /// Loop overlay state from the latest 0x21: `(active, beat_code, in_ms, out_ms)`.
    pub fn deck_loop(&self, deck: u8) -> Option<(bool, u8, u32, u32)> {
        let report = self.last_control()?;
        let d = protocol::decode_control_deck(report, deck)?;
        let beat_code = protocol::decode_control_loop_code(report, deck)?;
        Some((d.loop_active, beat_code, d.loop_in_ms.unwrap_or(0), d.loop_out_ms.unwrap_or(0)))
    }

    /// Reassemble every fragmented item; checks fragment headers (1-based, contiguous, same
    /// count). Returns (deck, id) → last complete item, or an error describing the first bad one.
    pub fn items(&self) -> Result<BTreeMap<(u8, u8), Item>, String> {
        let mut out = BTreeMap::new();
        let mut open: HashMap<(u8, u8), (u16, Vec<u8>, Instant)> = HashMap::new();
        for (t, r) in &self.hid_out {
            let (deck, id) = (r[0] >> 4, r[1]);
            if id == DataId::Control as u8 {
                continue;
            }
            let idx = u16::from_le_bytes([r[2], r[3]]);
            let n = u16::from_le_bytes([r[4], r[5]]);
            if idx == 0 || n == 0 || idx > n {
                return Err(format!("deck {deck} id {id:#04x}: bad fragment header {idx}/{n}"));
            }
            let e = open.entry((deck, id)).or_insert((0, Vec::new(), *t));
            if idx == 1 {
                *e = (0, Vec::new(), *t);
            }
            if idx != e.0 + 1 {
                return Err(format!("deck {deck} id {id:#04x}: fragment {idx}/{n} after {}", e.0));
            }
            e.0 = idx;
            e.1.extend_from_slice(&r[protocol::HEADER_LEN..]);
            if idx == n {
                let (_, payload, at) = open.remove(&(deck, id)).unwrap();
                out.insert((deck, id), Item { at, payload, fragments: n });
            }
        }
        if let Some(((d, id), (i, _, _))) = open.iter().next() {
            return Err(format!("deck {d} id {id:#04x}: incomplete, stopped after fragment {i}"));
        }
        Ok(out)
    }

    /// A text item (title, artist, …) of a deck, decoded from UTF-16LE.
    pub fn text(&self, deck: u8, id: DataId) -> Option<String> {
        let items = self.items().ok()?;
        let p = &items.get(&(deck, id as u8))?.payload;
        let u: Vec<u16> = p.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
        Some(String::from_utf16_lossy(&u))
    }

    /// Reassembled deck-0 browser list payload (`0x2a`).
    pub fn browse_payload(&self) -> Option<Vec<u8>> {
        self.items().ok()?.get(&(0, DataId::Browse as u8)).map(|i| i.payload.clone())
    }

    /// Reassembled deck-0 detailed browser payload (`0x3a`).
    pub fn detailed_browse_payload(&self) -> Option<Vec<u8>> {
        self.items().ok()?.get(&(0, DataId::DetailedBrowse as u8)).map(|i| i.payload.clone())
    }

    /// Reassembled deck-0 browser album art payload (`0x2b`).
    pub fn album_art_payload(&self) -> Option<Vec<u8>> {
        self.items().ok()?.get(&(0, DataId::AlbumArt as u8)).map(|i| i.payload.clone())
    }

    /// Everything a loaded deck needs, in rekordbox's set: missing item ids, if any.
    pub fn missing_deck_items(&self, deck: u8, with_art: bool) -> Vec<u8> {
        let items = self.items().unwrap_or_default();
        let mut need = vec![0x22, 0x23, 0x24, 0x25, 0x27, 0x30, 0x2d, 0x2c, 0x2f, 0x2e];
        if with_art {
            need.push(0x33);
        }
        need.into_iter().filter(|id| !items.contains_key(&(deck, *id))).collect()
    }

    /// LED state from MIDI out: (status, note) → last value (note and CC messages).
    pub fn leds(&self) -> HashMap<(u8, u8), u8> {
        let mut m = HashMap::new();
        for (_, b) in &self.midi_out {
            if b.first() == Some(&0xF0) {
                continue;
            }
            for c in b.chunks(3) {
                if c.len() == 3 && matches!(c[0] & 0xF0, 0x90 | 0xB0) {
                    m.insert((c[0], c[1]), c[2]);
                }
            }
        }
        m
    }

    /// MIDI messages per second over the last `window` (LED traffic budget).
    pub fn midi_rate(&self, window: Duration) -> f64 {
        let now = Instant::now();
        let n: usize = self
            .midi_out
            .iter()
            .filter(|(t, b)| now.duration_since(*t) <= window && b.first() != Some(&0xF0))
            .map(|(_, b)| b.len() / 3)
            .sum();
        n as f64 / window.as_secs_f64()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Key, Track, XdjAz};

    fn virt() -> (SimHandle, XdjAz) {
        let h = SimHandle::default();
        let h2 = h.clone();
        let az = XdjAz::with_opener(Box::new(move || h2.open().map(|t| Box::new(t) as Box<dyn Transport>))).unwrap();
        (h, az)
    }

    #[test]
    fn session_display_and_reconnect() {
        let (h, mut az) = virt();
        az.pump(Duration::from_millis(300));
        assert!(az.is_live());
        assert_eq!(az.sessions, 1);
        let t = Track {
            title: "Title Ü".into(),
            artist: "Artist".into(),
            bpm: 128.0,
            key: Some(Key { tonic: 9, minor: true }),
            total_ms: 60_000,
            art_jpeg: vec![0xff, 0xd8, 1, 2, 3],
            overview: vec![Default::default(); 600],
            detail: vec![0; 60 * 150],
            grid: protocol::even_grid(128.0, 0.0, 60_000),
            ..Default::default()
        };
        az.load(1, &t).unwrap();
        az.set_position(1, 12_345);
        az.send_state().unwrap();
        {
            let l = h.lock();
            assert_eq!(l.text(1, DataId::Title).as_deref(), Some("Title Ü"));
            assert_eq!(l.text(1, DataId::KeyText).as_deref(), Some("8A"));
            assert!(l.missing_deck_items(1, true).is_empty(), "{:?}", l.missing_deck_items(1, true));
            assert_eq!(l.deck_time_ms(1), Some(12_345));
            assert_eq!(l.deck_bpm(1), Some(128.0));
            let items = l.items().unwrap();
            assert_eq!(items[&(1, 0x2e)].payload[..4], (60u32 * 150).to_le_bytes());
            // keep-alive every 200 ms
            let (n, mean, _, _) = interval_stats(&l.keepalives(), 200.0);
            assert!(n >= 1 && (mean - 200.0).abs() < 20.0, "keepalive mean {mean}");
        }
        // unplug: session drops; replug: reconnects, a new session, and the deck is resent
        h.set_unplugged(true);
        az.pump(Duration::from_millis(3500));
        assert!(!az.is_live());
        let before = h.lock().hid_out.len();
        h.set_unplugged(false);
        az.pump(Duration::from_millis(1600));
        assert!(az.is_live());
        assert_eq!(az.sessions, 2);
        let l = h.lock();
        assert!(l.hid_out.len() > before + 20, "deck data resent after reconnect");
        assert!(l.opens >= 2);
    }

    #[test]
    fn a_pause_or_a_refused_message_does_not_drop_the_unit() {
        let (h, mut az) = virt();
        az.pump(Duration::from_millis(300));
        assert!(az.is_live());
        // One refused report, then a second and a half without an answer.
        h.lock().refuse = 1;
        assert!(az.send_state().is_err());
        assert!(az.is_live());
        h.lock().responding = false;
        az.pump(Duration::from_millis(1500));
        assert!(az.is_live(), "a short pause: the sound stays on the unit");
        h.lock().responding = true;
        az.pump(Duration::from_millis(400));
        assert!(az.is_live());
        assert_eq!((az.sessions, h.lock().opens), (1, 1), "the same session, nothing sent again");
        // Pulled out: nothing gets through any more, and that is noticed at once.
        h.set_unplugged(true);
        for _ in 0..50 {
            let _ = az.send_state();
            az.pump(Duration::from_millis(8));
        }
        assert!(!az.is_live());
    }

    #[test]
    fn loading_track_without_art_and_clearing_art_sends_empty_large_art() {
        let (h, mut az) = virt();
        az.pump(Duration::from_millis(300));
        assert!(az.is_live());

        let with_art = Track {
            title: "With Art".into(),
            total_ms: 60_000,
            art_jpeg: vec![0xff, 0xd8, 1, 2, 3],
            overview: vec![Default::default(); 600],
            ..Default::default()
        };
        az.load(1, &with_art).unwrap();
        assert_eq!(&h.lock().items().unwrap()[&(1, DataId::LargeArt as u8)].payload[..8], &[5, 0, 0, 0xff, 0xd8, 1, 2, 3]);

        let no_art = Track {
            title: "No Art".into(),
            total_ms: 60_000,
            art_jpeg: Vec::new(),
            overview: vec![Default::default(); 600],
            ..Default::default()
        };
        az.load(1, &no_art).unwrap();
        assert_eq!(&h.lock().items().unwrap()[&(1, DataId::LargeArt as u8)].payload[..3], &[0, 0, 0]);

        az.update_artwork(1, &[0xff, 0xd8, 9, 9]).unwrap();
        assert_eq!(&h.lock().items().unwrap()[&(1, DataId::LargeArt as u8)].payload[..7], &[4, 0, 0, 0xff, 0xd8, 9, 9]);

        az.update_artwork(1, &[]).unwrap();
        assert_eq!(&h.lock().items().unwrap()[&(1, DataId::LargeArt as u8)].payload[..3], &[0, 0, 0]);

        az.update_artwork(1, &[0xff, 0xd8, 7, 7]).unwrap();
        az.unload(1).unwrap();
        assert_eq!(&h.lock().items().unwrap()[&(1, DataId::LargeArt as u8)].payload[..3], &[0, 0, 0]);
    }

    #[test]
    fn update_hot_cues_persists_across_reconnect() {
        let (h, mut az) = virt();
        az.pump(Duration::from_millis(300));
        assert!(az.is_live());

        let t = Track {
            title: "Hot Cues".into(),
            total_ms: 60_000,
            overview: vec![Default::default(); 600],
            ..Default::default()
        };
        az.load(1, &t).unwrap();
        let mut slots = [crate::HotCue::empty(); 8];
        slots[0] = crate::HotCue::point(2_500, 0x2E);
        slots[4] = crate::HotCue::point(12_345, 0x13);
        az.update_hot_cues(1, &slots).unwrap();

        {
            let l = h.lock();
            let p = &l.items().unwrap()[&(1, DataId::HotCues as u8)].payload;
            assert_eq!(&p[4..10], &[1, 0x2E, 0, 2, 0xf4, 0x01]);
            assert_eq!(&p[28..34], &[1, 0x13, 0, 12, 0x59, 0x01]);
        }

        h.set_unplugged(true);
        az.pump(Duration::from_millis(3500));
        assert!(!az.is_live());
        h.lock().hid_out.clear();
        h.set_unplugged(false);
        az.pump(Duration::from_millis(1600));
        assert!(az.is_live());
        let l = h.lock();
        let p = &l.items().unwrap()[&(1, DataId::HotCues as u8)].payload;
        assert_eq!(&p[4..10], &[1, 0x2E, 0, 2, 0xf4, 0x01]);
        assert_eq!(&p[28..34], &[1, 0x13, 0, 12, 0x59, 0x01]);
    }
}
