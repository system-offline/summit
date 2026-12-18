//! The real-time core: four decks and the mixer. `Core::render` is independent of any audio
//! device, so tests render offline into a buffer and the cpal callback just calls it.

use std::sync::Arc;
use std::time::Instant;

use rtrb::{Consumer, Producer, RingBuffer};

use crate::command::{Command, XfSide, DECKS};
use crate::deck::Deck;
use crate::dsp::{crossfader_gains, fader_gain, headphone_mix, soft_clip, Smooth};
use crate::state::Snapshot;
use crate::track::Track;

/// Largest block rendered in one go; longer requests are split.
pub const MAX_BLOCK: usize = 1024;

pub enum Msg {
    Cmd(Command),
    Load { deck: u8, track: Arc<Track>, gen: u64 },
    /// Stems for the track loaded with `gen` (ignored if the deck has moved on). The sender keeps
    /// a reference (`stems::keep`), so the audio thread never frees a set.
    Stems { deck: u8, gen: u64, set: Arc<crate::stems::StemSet> },
    /// Instant double: `deck` takes `from`'s track (`track`, the same Arc), position, play state,
    /// tempo, cues and loop. Ignored if `deck` is playing.
    Double { deck: u8, from: u8, track: Arc<Track>, gen: u64 },
}

pub struct Core {
    sr: u32,
    pub decks: [Deck; DECKS],
    /// Crossfader side per channel.
    xf_assign: [XfSide; DECKS],
    crossfader: f64,
    master_volume: f64,
    headphone_volume: f64,
    cue_mix: f64,
    split: bool,
    xf_s: [Smooth; 2],
    master_s: Smooth,
    hp_s: Smooth,
    cue_mix_s: Smooth,
    split_s: Smooth,
    levels: [[f32; 2]; 2],
    level_decay: f32,
    seq: u64,
    frames_total: u64,
    load: f32,
    load_max: f32,
    rx: Consumer<Msg>,
    garbage: Producer<Arc<Track>>,
    snap_in: triple_buffer::Input<Snapshot>,
    buf: [Vec<f32>; DECKS],
    measure: bool,
    /// Tempo master deck (CDJ MASTER); picked automatically when none is set or it stops.
    master: Option<usize>,
    /// ×½ / ×2 tempo multiplier chosen when sync engaged (half/double-time tracks).
    sync_mult: [f64; DECKS],
    key_sync: [bool; DECKS],
    /// [rec] Recording tap: master + cue buses into a lock-free ring (crate::record).
    rec: crate::record::Tap,
}

/// Non-real-time side of a core: send messages, read snapshots, collect old tracks.
pub struct CoreHandle {
    pub tx: Producer<Msg>,
    pub garbage: Consumer<Arc<Track>>,
    pub snap: triple_buffer::Output<Snapshot>,
    /// [rec] The recording tap's shared side.
    pub rec: Arc<crate::record::TapShared>,
}

impl CoreHandle {
    pub fn send(&mut self, m: Msg) -> Result<(), String> {
        self.tx.push(m).map_err(|_| "command queue full".to_string())
    }
    pub fn command(&mut self, c: Command) -> Result<(), String> {
        c.validate()?;
        self.send(Msg::Cmd(c))
    }
    pub fn snapshot(&mut self) -> Snapshot {
        *self.snap.read()
    }
    /// Drop tracks the audio thread has finished with (here, off the audio thread).
    pub fn collect_garbage(&mut self) {
        while let Ok(t) = self.garbage.pop() {
            drop(t);
        }
    }
}

impl Core {
    pub fn new(sample_rate: u32) -> (Core, CoreHandle) {
        let (tx, rx) = RingBuffer::new(1024);
        let (gtx, grx) = RingBuffer::new(64);
        let (snap_in, snap_out) = triple_buffer::triple_buffer(&Snapshot::default());
        let sr = sample_rate as f32;
        let (xa, xb) = crossfader_gains(0.5);
        let mut core = Core {
            sr: sample_rate,
            decks: std::array::from_fn(|_| Deck::new(sample_rate)),
            xf_assign: [XfSide::A, XfSide::B, XfSide::A, XfSide::B],
            crossfader: 0.5,
            master_volume: 0.8,
            headphone_volume: 0.8,
            cue_mix: 0.5,
            split: false,
            xf_s: [Smooth::new(xa, sr, 8.0), Smooth::new(xb, sr, 8.0)],
            master_s: Smooth::new(fader_gain(0.8), sr, 8.0),
            hp_s: Smooth::new(fader_gain(0.8), sr, 8.0),
            cue_mix_s: Smooth::new(0.5, sr, 8.0),
            split_s: Smooth::new(0.0, sr, 10.0),
            levels: [[0.0; 2]; 2],
            level_decay: (-1.0 / (0.3 * sr)).exp(),
            seq: 0,
            frames_total: 0,
            load: 0.0,
            load_max: 0.0,
            rx,
            garbage: gtx,
            snap_in,
            buf: std::array::from_fn(|_| vec![0.0; 2 * MAX_BLOCK]),
            measure: true,
            master: None,
            sync_mult: [1.0; DECKS],
            key_sync: [false; DECKS],
            rec: crate::record::Tap::new(sample_rate),
        };
        core.publish();
        let rec = core.rec.shared();
        (core, CoreHandle { tx, garbage: grx, snap: snap_out, rec })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sr
    }

    /// Fidelity A/B only: play the varispeed path with the old 4-point Hermite interpolation and
    /// per-block speed steps (no anti-aliasing), to render before/after comparisons.
    pub fn set_legacy_resampler(&mut self, on: bool) {
        for d in self.decks.iter_mut() {
            d.legacy_interp = on;
        }
    }

    /// Don't time renders (offline tests).
    pub fn set_measure(&mut self, on: bool) {
        self.measure = on;
    }

    fn handle(&mut self, c: Command) {
        use Command::*;
        if !c.is_valid() {
            return;
        }
        match c {
            Play { deck } => self.decks[deck as usize].play(),
            Pause { deck } => self.decks[deck as usize].pause(),
            TogglePlay { deck } => self.decks[deck as usize].toggle_play(),
            Cue { deck, down } => self.decks[deck as usize].cue(down),
            Seek { deck, seconds } => self.decks[deck as usize].seek(seconds),
            Jog { deck, delta, mode } => self.decks[deck as usize].jog(delta, mode),
            JogTouch { deck, down } => self.decks[deck as usize].jog_touch(down),
            Pitch { deck, value } => {
                // CDJ: the master's fader drives the synced decks and its own SYNC stays latched, so it
                // follows again after a hand-over. A synced follower's fader is ignored (the app says
                // "press MASTER here to lead"); SYNC off or MASTER gives it back.
                let d = deck as usize;
                if self.decks[d].synced && self.leader(d).is_some() {
                    return;
                }
                let keep = self.master == Some(d) && self.decks[d].synced;
                self.decks[d].set_pitch(value);
                if keep {
                    self.decks[d].synced = true;
                    self.sync_mult[d] = 1.0;
                }
            }
            PitchRange { deck, percent } => self.decks[deck as usize].set_range(percent),
            Keylock { deck, on } => self.decks[deck as usize].set_keylock(on),
            Sync { deck } => {
                // CDJ: SYNC on a synced deck turns sync off (it keeps its current tempo).
                let d = deck as usize;
                if self.decks[d].synced {
                    self.decks[d].synced = false;
                    self.sync_mult[d] = 1.0;
                } else {
                    self.sync(d);
                }
            }
            Volume { deck, value } => self.decks[deck as usize].set_volume(value),
            Eq { deck, band, value } => self.decks[deck as usize].set_eq(band.index(), value),
            Filter { deck, value } => self.decks[deck as usize].set_filter(value),
            Pfl { deck, on } => self.decks[deck as usize].set_pfl(on),
            Crossfader { value } => {
                self.crossfader = value.clamp(0.0, 1.0);
                let (a, b) = crossfader_gains(self.crossfader);
                self.xf_s[0].set(a);
                self.xf_s[1].set(b);
            }
            MasterVolume { value } => {
                self.master_volume = value.clamp(0.0, 1.0);
                self.master_s.set(fader_gain(self.master_volume));
            }
            HeadphoneVolume { value } => {
                self.headphone_volume = value.clamp(0.0, 1.0);
                self.hp_s.set(fader_gain(self.headphone_volume));
            }
            CueMix { value } => {
                self.cue_mix = value.clamp(0.0, 1.0);
                self.cue_mix_s.set(self.cue_mix as f32);
            }
            HeadphoneMode { mode } => {
                self.split = mode == crate::command::HeadphoneMode::Split;
                self.split_s.set(if self.split { 1.0 } else { 0.0 });
            }
            Hotcue { deck, index, action, seconds } => {
                self.decks[deck as usize].hotcue(index as usize, action, seconds)
            }
            Loop { deck, beats } => self.decks[deck as usize].set_loop(beats),
            Eject { deck } => self.decks[deck as usize].eject(),
            VinylSpeed { deck, on, method, time } => {
                self.decks[deck as usize].set_vinyl(crate::deck::Vinyl::az(on, method, time))
            }
            VinylTimes { deck, touch, release, brake, start } => {
                self.decks[deck as usize].set_vinyl(crate::deck::Vinyl { touch, release, brake, start })
            }
            Reverse { deck, on } => self.decks[deck as usize].set_reverse(on),
            SyncMode { deck, on } => {
                let d = deck as usize;
                if on {
                    self.sync(d);
                    self.decks[d].synced = true;
                } else {
                    self.decks[d].synced = false;
                    self.sync_mult[d] = 1.0;
                }
            }
            Master { deck } => {
                let d = deck as usize;
                if self.decks[d].loaded() && self.decks[d].bpm().is_some() {
                    let old = self.master.replace(d);
                    // The old master follows the new one if it was synced (CDJ hand-over). The new
                    // master must be set first: sync() follows the leader, and the old master had none.
                    if let Some(old) = old.filter(|&o| o != d && self.decks[o].synced) {
                        self.sync(old);
                    }
                }
            }
            KeySync { deck, on } => {
                let d = deck as usize;
                self.key_sync[d] = on;
                if on {
                    self.decks[d].set_keylock(true);
                } else {
                    self.decks[d].set_key_shift(0.0);
                }
            }
            Key { deck, key } => self.decks[deck as usize].key = key,
            KeyShift { deck, semitones } => {
                self.key_sync[deck as usize] = false;
                self.decks[deck as usize].set_key_shift(semitones);
            }
            BeatJump { deck, beats } => self.decks[deck as usize].beat_jump(beats),
            LoopIn { deck } => self.decks[deck as usize].loop_in(),
            LoopOut { deck } => self.decks[deck as usize].loop_out(),
            Reloop { deck } => self.decks[deck as usize].reloop(),
            Quantize { deck, on } => self.decks[deck as usize].quantize = on,
            Stem { deck, stem, action, level } => self.decks[deck as usize].stems.command(stem as usize, action, level),
            Slip { deck, on } => self.decks[deck as usize].set_slip(on),
            MemoryCue { deck, action, seconds } => self.decks[deck as usize].memory_cue(action, seconds),
            CallCue { deck, direction } => self.decks[deck as usize].call_cue(direction),
            CrossfaderAssign { deck, side } => self.xf_assign[deck as usize] = side,
        }
    }

    /// The deck to follow: the master when it is another deck; without a master, another loaded
    /// deck with a grid (a playing one first, the paired deck 1↔2 / 3↔4 next).
    fn leader(&self, d: usize) -> Option<usize> {
        match self.master {
            Some(m) if m != d => Some(m),
            Some(_) => None,
            None => {
                let ok = |i: usize| i != d && self.decks[i].loaded() && self.decks[i].bpm().is_some();
                let playing = |i: usize| ok(i) && (self.decks[i].playing || self.decks[i].preview);
                (0..DECKS).find(|&i| playing(i)).or_else(|| ok(d ^ 1).then_some(d ^ 1)).or_else(|| (0..DECKS).find(|&i| ok(i)))
            }
        }
    }

    /// Auto master (CDJ): keep the current master while it is loaded and playing (or nothing else
    /// plays); otherwise hand over to a playing deck with a grid, preferring one not synced.
    fn update_master(&mut self) {
        let ok = |c: &Core, i: usize| c.decks[i].loaded() && c.decks[i].bpm().is_some();
        let playing = |c: &Core, i: usize| ok(c, i) && (c.decks[i].playing || c.decks[i].preview);
        if let Some(m) = self.master {
            if !ok(self, m) {
                self.master = None;
            } else if playing(self, m) || !(0..DECKS).any(|i| playing(self, i)) {
                return;
            }
        }
        let pick = (0..DECKS)
            .filter(|&i| playing(self, i))
            .min_by_key(|&i| self.decks[i].synced as u8)
            .or_else(|| if self.master.is_none() { (0..DECKS).find(|&i| ok(self, i)) } else { None });
        if pick.is_some() {
            self.master = pick;
        }
    }

    /// Latched sync and key sync follow the master every block.
    fn follow_master(&mut self) {
        for d in 0..DECKS {
            let Some(o) = self.leader(d) else { continue };
            if self.decks[d].synced {
                if let (Some(my), Some(their)) = (self.decks[d].bpm(), self.decks[o].bpm()) {
                    let rate = their * self.decks[o].rate * self.sync_mult[d] / my;
                    if (rate - self.decks[d].rate).abs() > 1e-9 {
                        self.decks[d].set_rate(rate);
                    }
                }
            }
            if self.key_sync[d] {
                let shift = key_sync_shift(&self.decks[d], &self.decks[o]).unwrap_or(0.0);
                self.decks[d].set_key_shift(shift);
            }
        }
    }

    /// Match this deck's tempo to the other deck; align beat phase too when both have a grid and
    /// the other deck is playing. Picks ×½ / ×2 when that is closer (half/double-time tracks).
    fn sync(&mut self, d: usize) {
        let Some(o) = self.leader(d) else {
            // This deck is the master: nothing to follow now, but SYNC latches (lit, CDJ) so it
            // follows the next master after a hand-over.
            if self.master == Some(d) {
                self.decks[d].synced = true;
                self.sync_mult[d] = 1.0;
            }
            return;
        };
        let (Some(my_bpm), Some(their_bpm)) = (self.decks[d].bpm(), self.decks[o].bpm()) else {
            return;
        };
        let target = their_bpm * self.decks[o].rate;
        let mut rate = target / my_bpm;
        let mut m = 1.0;
        for mult in [0.5, 2.0] {
            let r = target * mult / my_bpm;
            if (r - 1.0).abs() < (rate - 1.0).abs() {
                rate = r;
                m = mult;
            }
        }
        self.sync_mult[d] = m;
        self.decks[d].set_rate(rate);
        self.decks[d].synced = true;
        if self.decks[o].is_running() || self.decks[o].playing {
            if let (Some(pm), Some(po)) = (self.decks[d].beat_phase(), self.decks[o].beat_phase()) {
                let mut diff = po - pm;
                diff -= diff.round();
                if diff.abs() > 0.002 {
                    self.decks[d].shift_beats(diff);
                }
            }
        }
    }

    fn drain(&mut self) {
        while let Ok(m) = self.rx.pop() {
            match m {
                Msg::Cmd(c) => self.handle(c),
                Msg::Load { deck, track, gen } => {
                    if (deck as usize) < DECKS {
                        self.decks[deck as usize].load(track, gen);
                        self.decks[deck as usize].key = -1; // a Key command follows when known
                    } else {
                        let _ = self.garbage.push(track);
                    }
                }
                Msg::Stems { deck, gen, set } => {
                    let d = &mut self.decks[(deck as usize).min(DECKS - 1)];
                    if d.gen == gen && d.track.as_ref().is_some_and(|t| t.frames.abs_diff(set.frames) <= 4096) {
                        d.stems.attach(set);
                    }
                }
                Msg::Double { deck, from, track, gen } => {
                    let (d, f) = (deck as usize, from as usize);
                    let same = self.decks[f].track.as_ref().is_some_and(|t| Arc::ptr_eq(t, &track));
                    if d < DECKS && f < DECKS && d != f && same && !self.decks[d].is_running() {
                        self.decks[d].load(track, gen); // silent deck: swapped in now
                        let [a, b] = self.decks.get_disjoint_mut([d, f]).unwrap();
                        a.copy_from(b);
                        self.sync_mult[d] = self.sync_mult[f];
                        self.decks[d].synced = self.decks[f].synced;
                    } else {
                        let _ = self.garbage.push(track);
                    }
                }
            }
        }
    }

    fn take_garbage(&mut self) {
        for d in 0..DECKS {
            for slot in 0..2 {
                if let Some(t) = self.decks[d].garbage[slot].take() {
                    if let Err(rtrb::PushError::Full(t)) = self.garbage.push(t) {
                        std::mem::forget(t);
                    }
                }
            }
        }
    }

    /// Render interleaved stereo headphone output. Any length.
    pub fn render(&mut self, out: &mut [f32]) {
        self.render_with_stems(out, None);
    }

    /// Like `render`, and also copy each deck's own output (after its EQ/filter, before the
    /// channel fader and crossfader) into `stems` (each as long as `out`). This is the signal an
    /// external mixer (XDJ-AZ in PC mode) gets per channel; the fidelity harness records it.
    /// `stems[d]` gets deck d (fewer slices than decks: the rest are skipped).
    pub fn render_with_stems(&mut self, out: &mut [f32], mut stems: Option<&mut [&mut [f32]]>) {
        let t0 = if self.measure { Some(Instant::now()) } else { None };
        self.drain();
        let total = out.len() / 2;
        let mut done = 0;
        while done < total {
            let n = MAX_BLOCK.min(total - done);
            self.render_block(&mut out[2 * done..2 * (done + n)], n);
            if let Some(st) = stems.as_mut() {
                for (d, s) in st.iter_mut().enumerate().take(DECKS) {
                    s[2 * done..2 * (done + n)].copy_from_slice(&self.buf[d][..2 * n]);
                }
            }
            done += n;
        }
        self.take_garbage();
        self.frames_total += total as u64;
        if let Some(t0) = t0 {
            let dt = t0.elapsed().as_secs_f32();
            let budget = total as f32 / self.sr as f32;
            if budget > 0.0 {
                let l = dt / budget;
                self.load += (l - self.load) * 0.05;
                self.load_max = (self.load_max * 0.999).max(l);
            }
        }
        self.publish();
    }

    fn render_block(&mut self, out: &mut [f32], n: usize) {
        self.update_master();
        self.follow_master();
        // Decks 3/4 cost nothing while empty and silent.
        let mut live = [false; DECKS];
        for d in 0..DECKS {
            let deck = &mut self.decks[d];
            live[d] = d < 2 || deck.loaded() || deck.is_running();
            if live[d] {
                deck.render(&mut self.buf[d][..2 * n], n);
            }
        }
        let mut peaks = [[0f32; 2]; 2];
        self.rec.begin(); // [rec]
        for f in 0..n {
            let xa = self.xf_s[0].next();
            let xb = self.xf_s[1].next();
            let mut gain = [0f32; DECKS];
            let mut pfl = [0f32; DECKS];
            for d in 0..DECKS {
                let v = self.decks[d].vol_s.next();
                let p = self.decks[d].pfl_s.next();
                if live[d] {
                    let x = match self.xf_assign[d] {
                        XfSide::A => xa,
                        XfSide::Thru => 1.0,
                        XfSide::B => xb,
                    };
                    gain[d] = v * x;
                    pfl[d] = p;
                }
            }
            let mg = self.master_s.next();
            let hg = self.hp_s.next();
            let cm = self.cue_mix_s.next();
            let sp = self.split_s.next();
            let mut master = [0f32; 2];
            let mut cue = [0f32; 2];
            for c in 0..2 {
                let (mut m, mut q) = (0f32, 0f32);
                for d in 0..DECKS {
                    if live[d] {
                        let x = self.buf[d][2 * f + c];
                        m += x * gain[d];
                        q += x * pfl[d];
                    }
                }
                master[c] = m * mg;
                cue[c] = q;
                peaks[0][c] = peaks[0][c].max(master[c].abs());
                peaks[1][c] = peaks[1][c].max(cue[c].abs());
            }
            self.rec.put(f, master, cue); // [rec]
            let blend = headphone_mix(false, cm, master, cue);
            let split = headphone_mix(true, cm, master, cue);
            for c in 0..2 {
                let y = (blend[c] * (1.0 - sp) + split[c] * sp) * hg;
                out[2 * f + c] = soft_clip(y);
            }
        }
        self.rec.end(n); // [rec]
        let decay = self.level_decay.powi(n as i32);
        for bus in 0..2 {
            for c in 0..2 {
                self.levels[bus][c] = (self.levels[bus][c] * decay).max(peaks[bus][c]);
            }
        }
    }

    fn snap_deck(&self, d: usize) -> crate::state::DeckSnap {
        let mut s = self.decks[d].snap();
        s.master = self.master == Some(d);
        s.key_sync = self.key_sync[d];
        s.xf_assign = self.xf_assign[d] as u8;
        s
    }

    /// External-mixer output: decks skip their EQ/filter (the hardware mixer does them).
    pub fn set_bypass_fx(&mut self, on: bool) {
        for d in self.decks.iter_mut() {
            d.bypass_fx = on;
        }
    }

    fn publish(&mut self) {
        self.seq += 1;
        let snap = Snapshot {
            decks: std::array::from_fn(|d| self.snap_deck(d)),
            master: self.master.map(|m| m as i8).unwrap_or(-1),
            crossfader: self.crossfader,
            master_volume: self.master_volume,
            headphone_volume: self.headphone_volume,
            cue_mix: self.cue_mix,
            split: self.split,
            master_level: self.levels[0],
            cue_level: self.levels[1],
            seq: self.seq,
            time: self.frames_total as f64 / self.sr as f64,
            load: self.load,
            load_max: self.load_max,
            host_ticks: crate::state::host_ticks(),
        };
        self.snap_in.write(snap);
    }
}


/// Key as a pitch class on the Camelot wheel's shared axis: minor keys map to their relative
/// major (A minor ↔ C major), so "same Camelot number" means "shift 0".
fn key_class(key: i8) -> Option<f64> {
    if !(0..=23).contains(&key) {
        return None;
    }
    let tonic = (key % 12) as f64;
    Some(if key >= 12 { (tonic + 3.0) % 12.0 } else { tonic })
}

/// Semitones to shift deck `d` so its heard key matches the leader's (Camelot number), within
/// −6..+6. Without keylock a deck's pitch also moves with its tempo; that is accounted for.
pub fn key_sync_shift(d: &crate::deck::Deck, leader: &crate::deck::Deck) -> Option<f64> {
    let mine = key_class(d.key)?;
    let theirs = key_class(leader.key)?;
    // Key sync turns keylock on for the follower, so only the leader's tempo can move its pitch.
    let lead_tempo = if leader.keylock || leader.key_shift != 0.0 { 0.0 } else { 12.0 * leader.rate.log2() };
    let their_heard = theirs + leader.key_shift + lead_tempo;
    let mut s = (their_heard - mine).rem_euclid(12.0);
    if s > 6.0 {
        s -= 12.0;
    }
    if s.abs() < 1e-6 {
        s = 0.0;
    }
    Some(s)
}
