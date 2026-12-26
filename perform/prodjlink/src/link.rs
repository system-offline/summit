//! [`Link`]: what Summit knows about the players on the network, built from received packets
//! (pure; time is passed in, seconds on any monotonic clock).

use std::collections::BTreeMap;

use serde::Serialize;

use crate::packet::{parse, Packet, Reject};

/// A device is gone after this long without a keep-alive or any packet.
pub const DEVICE_TIMEOUT_S: f64 = 6.0;
/// A player counts as playing while beats keep arriving within this many beat lengths.
const BEATS_UNTIL_STOPPED: f64 = 2.5;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Device {
    pub number: u8,
    pub name: String,
    pub ip: String,
    pub mac: String,
    /// player | mixer | computer | unknown
    pub kind: &'static str,
    pub last_seen: f64,
}

/// One player (CDJ/XDJ deck), as far as Summit can tell.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Player {
    pub number: u8,
    pub name: String,
    /// Track BPM at ±0 % (beat or status packets). 0 = unknown.
    pub bpm: f64,
    /// Speed multiplier.
    pub pitch: f64,
    pub beat_in_bar: u8,
    /// Beats received since the listener started following this player (counts every beat packet).
    pub beats_seen: u64,
    /// Time of the last beat packet (listener clock, s), and the expected next beat.
    pub last_beat_at: Option<f64>,
    /// Absolute position (CDJ-3000 `0b` packets): playhead s, at time, track length s.
    pub position: Option<f64>,
    pub position_at: Option<f64>,
    pub track_length: Option<f64>,
    /// From status packets (when received; see packet.rs) or inferred from beats/position.
    pub playing: bool,
    pub playing_source: &'static str,
    /// On air: from the mixer's on-air packet or status flags. None = no information.
    pub on_air: Option<bool>,
    pub master: bool,
    /// rekordbox id + slot from status packets (identity only: Summit doesn't read the player's DB).
    pub rekordbox_id: Option<u32>,
    pub slot: Option<u8>,
    /// Status-packet beat counter.
    pub beat: Option<u32>,
    /// Time of the last status packet (listener clock, s).
    #[serde(skip)]
    pub status_at: Option<f64>,
    /// Changes whenever the loaded track evidently changed (new id, new length).
    pub track_gen: u64,
    pub last_seen: f64,
}

impl Player {
    pub fn effective_bpm(&self) -> f64 {
        self.bpm * if self.pitch > 0.0 { self.pitch } else { 1.0 }
    }

    /// Playhead (s) at time `now`, extrapolated from the last absolute position.
    pub fn position_at_time(&self, now: f64) -> Option<f64> {
        let (p, at) = (self.position?, self.position_at?);
        Some(if self.playing { p + (now - at).max(0.0) * self.pitch.max(0.0) } else { p })
    }

    /// Fraction of a beat since the last beat packet (0..1), if beats are arriving.
    pub fn beat_phase(&self, now: f64) -> Option<f64> {
        let at = self.last_beat_at?;
        let bpm = self.effective_bpm();
        if bpm <= 0.0 {
            return None;
        }
        Some(((now - at) * bpm / 60.0).clamp(0.0, 1.0))
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Counters {
    pub packets: u64,
    pub keep_alive: u64,
    pub beat: u64,
    pub position: u64,
    pub on_air: u64,
    pub status: u64,
    pub other: u64,
    pub not_prodjlink: u64,
    /// Right magic, too short for the type: the first sign of a changed (e.g. encrypted) format.
    pub short: u64,
}

#[derive(Default)]
pub struct Link {
    pub devices: BTreeMap<u8, Device>,
    pub players: BTreeMap<u8, Player>,
    pub counters: Counters,
    /// The track each player that left had loaded, so one that comes back with another track counts as changed.
    left: BTreeMap<u8, (u64, Option<f64>, Option<u32>)>,
    /// Last few undecodable packets, for the "why" view.
    pub rejects: Vec<String>,
}

impl Link {
    pub fn new() -> Link {
        Link::default()
    }

    /// One received datagram.
    pub fn ingest(&mut self, port: u16, bytes: &[u8], now: f64) -> Result<Packet, Reject> {
        self.counters.packets += 1;
        let r = parse(port, bytes);
        match &r {
            Ok(p) => self.apply(p, now),
            Err(Reject::NotProDjLink) => self.counters.not_prodjlink += 1,
            Err(Reject::Short { kind, len }) => {
                self.counters.short += 1;
                if self.rejects.len() >= 20 {
                    self.rejects.remove(0);
                }
                self.rejects.push(format!("port {port}: type {kind:02x}, {len} bytes (shorter than the documented layout)"));
            }
        }
        r
    }

    fn player(&mut self, n: u8, now: f64) -> &mut Player {
        let left = &mut self.left;
        let p = self.players.entry(n).or_insert_with(|| {
            let (track_gen, track_length, rekordbox_id) = left.remove(&n).unwrap_or_default();
            Player { number: n, pitch: 1.0, track_gen, track_length, rekordbox_id, ..Default::default() }
        });
        p.last_seen = now;
        p
    }

    /// A mixer sends beats of its own (its tempo, always "audible"): never a player.
    fn is_mixer(&self, n: u8, name: &str) -> bool {
        name.starts_with("DJM") || self.devices.get(&n).is_some_and(|d| d.kind == "mixer")
    }

    fn apply(&mut self, p: &Packet, now: f64) {
        match p {
            Packet::KeepAlive(k) => {
                self.counters.keep_alive += 1;
                let kind = match k.device_type {
                    1 => "player",
                    2 => "mixer",
                    3 => "computer",
                    _ => {
                        if k.name.starts_with("DJM") {
                            "mixer"
                        } else if k.name.starts_with("CDJ") || k.name.starts_with("XDJ") {
                            "player"
                        } else {
                            "unknown"
                        }
                    }
                };
                // A paused player on an older CDJ sends nothing else: it is still there, with its track.
                if kind == "mixer" {
                    self.players.remove(&k.device);
                } else if let Some(p) = self.players.get_mut(&k.device) {
                    p.last_seen = now;
                }
                self.devices.insert(
                    k.device,
                    Device { number: k.device, name: k.name.clone(), ip: k.ip.clone(), mac: k.mac.clone(), kind, last_seen: now },
                );
            }
            Packet::Beat(b) => {
                self.counters.beat += 1;
                self.seen(b.device, &b.name, now);
                if self.is_mixer(b.device, &b.name) {
                    return;
                }
                let pl = self.player(b.device, now);
                pl.name = b.name.clone();
                pl.bpm = b.bpm;
                pl.pitch = b.pitch;
                pl.beat_in_bar = b.beat_in_bar;
                pl.beats_seen += 1;
                pl.last_beat_at = Some(now);
                if pl.playing_source != "status" {
                    pl.playing = true;
                    pl.playing_source = "beats";
                }
            }
            Packet::AbsPosition(a) => {
                self.counters.position += 1;
                let pl = self.player(a.device, now);
                let len = a.track_length_s as f64;
                let pos = a.playhead_ms as f64 / 1000.0;
                if pl.track_length.is_some_and(|l| (l - len).abs() > 0.5) {
                    pl.track_gen += 1;
                }
                if let (Some(prev), Some(at)) = (pl.position, pl.position_at) {
                    let moved = pos - prev;
                    if pl.playing_source != "status" {
                        pl.playing = moved > 0.0 && moved < (now - at) * 2.0 + 0.2;
                        pl.playing_source = "position";
                    }
                }
                pl.track_length = Some(len);
                pl.position = Some(pos);
                pl.position_at = Some(now);
                if a.effective_bpm > 0.0 && pl.bpm == 0.0 {
                    let pitch = 1.0 + a.pitch_pct / 100.0;
                    pl.pitch = pitch;
                    pl.bpm = a.effective_bpm / pitch.max(0.01);
                }
            }
            Packet::OnAir(o) => {
                self.counters.on_air += 1;
                for (i, on) in o.channels.iter().enumerate() {
                    if let Some(pl) = self.players.get_mut(&(i as u8 + 1)) {
                        pl.on_air = Some(*on);
                    }
                }
            }
            Packet::Status(s) => {
                self.counters.status += 1;
                self.seen(s.device, &s.name, now);
                if self.is_mixer(s.device, &s.name) {
                    return;
                }
                let pl = self.player(s.device, now);
                pl.status_at = Some(now);
                pl.name = s.name.clone();
                if pl.rekordbox_id.is_some_and(|id| id != s.rekordbox_id) {
                    pl.track_gen += 1;
                }
                pl.rekordbox_id = Some(s.rekordbox_id);
                pl.slot = Some(s.slot);
                pl.playing = s.playing;
                pl.playing_source = "status";
                pl.on_air = Some(s.on_air);
                pl.master = s.master;
                pl.pitch = s.pitch;
                if let Some(b) = s.bpm {
                    pl.bpm = b;
                }
                pl.beat = s.beat;
                pl.beat_in_bar = s.beat_in_bar;
            }
            Packet::Other { .. } => self.counters.other += 1,
        }
    }

    fn seen(&mut self, n: u8, name: &str, now: f64) {
        if let Some(d) = self.devices.get_mut(&n) {
            d.last_seen = now;
        } else if !name.is_empty() {
            let kind = if name.starts_with("DJM") { "mixer" } else { "player" };
            self.devices.insert(n, Device { number: n, name: name.into(), kind, last_seen: now, ..Default::default() });
        }
    }

    /// Age out silent devices and stop players whose beats stopped.
    pub fn tick(&mut self, now: f64) {
        self.devices.retain(|_, d| now - d.last_seen < DEVICE_TIMEOUT_S);
        let left = &mut self.left;
        self.players.retain(|n, p| {
            let here = now - p.last_seen < DEVICE_TIMEOUT_S;
            if !here {
                left.insert(*n, (p.track_gen, p.track_length, p.rekordbox_id));
            }
            here
        });
        for p in self.players.values_mut() {
            // status packets stopped while the player is still announced: beats and position decide again
            if p.playing_source == "status" && p.status_at.is_some_and(|t| now - t > DEVICE_TIMEOUT_S) {
                p.playing = false;
                p.playing_source = "";
            }
            if p.playing_source == "beats" {
                let beat_len = if p.effective_bpm() > 0.0 { 60.0 / p.effective_bpm() } else { 0.5 };
                if p.last_beat_at.is_some_and(|t| now - t > BEATS_UNTIL_STOPPED * beat_len) {
                    p.playing = false;
                }
            }
            if p.playing_source == "position" && p.position_at.is_some_and(|t| now - t > 0.5) {
                p.playing = false;
            }
        }
    }
}
