//! The real-time core: four decks and the mixer. `Core::render` is independent of any audio
//! device, so tests render offline into a buffer and the cpal callback just calls it.

use std::sync::Arc;
use std::time::Instant;

use rtrb::{Consumer, Producer, RingBuffer};

use crate::command::{AutoCueMode, Command, CrossfaderCurve, FaderCurve, XfSide, DECKS};
use crate::core_gains::GainBank;
use crate::deck::Deck;
use crate::dsp::{fader_gain, headphone_mix, soft_clip};
use crate::state::Snapshot;
use crate::track::Track;
use crate::grid::GridSet;

/// Largest block rendered in one go; longer requests are split.
pub const MAX_BLOCK: usize = 1024;

/// [perf] Most sub-blocks one render is split into for timed controller events; events beyond
/// that share the last split's offset (bounded cost: ≤ 16 block setups per callback).
pub const MAX_SPLITS: usize = 16;
/// [perf] Timed events held per render; coalesces adjacent jogs before flushing earlier events.
const EV_CAP: usize = 256;

pub enum Msg {
    Cmd(Command),
    /// [perf] A controller command stamped with the host time (seconds, `state::host_seconds`)
    /// its MIDI/HID event arrived. The render applies it at the matching sample of the block, so
    /// input-to-audio latency is a constant one buffer instead of "whenever the next buffer
    /// starts" (0..1 buffer of jitter).
    At(Command, f64),
    /// A command from the app, stamped with the host time it was sent: applied at once, like `Cmd`.
    Sent(Command, f64),
    Load { deck: u8, track: Arc<Track>, gen: u64 },
    /// A file is being decoded for this deck (its `Load` follows): what is on it can't be started any more.
    Loading { deck: u8 },
    /// It could not be decoded: no `Load` follows. The deck empties once it doesn't play.
    LoadFailed { deck: u8 },
    /// Stems for the track loaded with `gen` (ignored if the deck has moved on). The sender keeps
    /// a reference (`stems::keep`), so the audio thread never frees a set.
    Stems { deck: u8, gen: u64, set: Arc<crate::stems::StemSet> },
    /// Instant double: `deck` takes `from`'s track (`track`, the same Arc), position, play state,
    /// tempo, cues and loop. Ignored if `deck` is playing; a hand on its platter is let go first.
    Double { deck: u8, from: u8, track: Arc<Track>, gen: u64 },
    /// [sync] The static/dynamic grids of the track loaded with `gen` (kept for a pending load
    /// of that gen; dropped otherwise).
    Grids { deck: u8, gen: u64, grids: Arc<GridSet> },
    /// [sampler] A sound for a slot (None empties it). The sender keeps a reference (`sampler::keep`).
    Sample { slot: u8, audio: Option<Arc<crate::sampler::SampleAudio>>, mode: crate::sampler::SampleMode, level: f64 },
}

/// A press that has waited longer than this (seconds) is not carried out any more (`Command::goes_stale`): the sound stood
/// still meanwhile, and all of them would come at once.
pub const STALE_AFTER: f64 = 0.3;
/// The same for the first buffer of a device that had been stopped because nothing was loaded.
const STALE_AFTER_SLEEP: f64 = 1.5;

impl Msg {
    fn command(&self) -> Option<&Command> {
        match self {
            Msg::Cmd(c) | Msg::At(c, _) | Msg::Sent(c, _) => Some(c),
            _ => None,
        }
    }
}

/// Things the audio thread is done with, freed by `CoreHandle::collect_garbage`.
pub enum Garbage {
    Track(Arc<Track>),
    Grids(Arc<GridSet>),
}

/// [sync] Phase-lock state of a synced deck (see `Core::drive_sync`).
#[derive(Clone, Copy, Debug)]
struct SyncLock {
    leader: Option<usize>,
    /// Whom the deck that has just become master followed until then (`relead`).
    last: Option<usize>,
    /// Bending back onto the beat from afar: the deck is heard, and the master is what moved.
    glide: bool,
    /// Integral of the phase error, seconds².
    integ: f64,
    /// Feed-forward speed, low-passed over about a bar on live grids.
    ff: f64,
    /// The user's phase offset (follower beats), kept from a nudge while synced.
    offset: f64,
    /// Being nudged: take the resulting offset when the nudge ends.
    nudging: bool,
    /// Align by a jump at the next locked block (engage, restart, after a scratch).
    align: bool,
    /// Last measured error, seconds of output time (NaN when not phase-locked).
    err: f64,
}

impl Default for SyncLock {
    fn default() -> Self {
        SyncLock { leader: None, last: None, glide: false, integ: 0.0, ff: 0.0, offset: 0.0, nudging: false, align: true, err: f64::NAN }
    }
}

/// Sync loop tuning. Proportional time constant (s): an error of e seconds is corrected at
/// e / TAU_P of speed; integral time 4 × TAU_P (critically damped on this integrating plant).
pub const SYNC_TAU_P: f64 = 0.35;
/// Largest speed correction (fraction): 1 % pulls in 10 ms in about a second.
pub const SYNC_U_MAX: f64 = 0.01;
/// Furthest a deck that is heard bends when the master has moved away from it (scratched, started, another master):
/// under key lock, and without (where the pitch goes with it). Half a beat at 120 BPM takes 6 or 12 s.
pub const SYNC_GLIDE: [f64; 2] = [0.04, 0.02];
/// Live (jittery) grids with keylock off: correction over two bars, at most 0.3 %.
pub const SYNC_U_MAX_LIVE: f64 = 0.003;
/// Above this error (s) the follower jumps into phase instead of bending (master hot cue, an
/// unquantized jump, a grid switch that moved the beat a lot).
pub const SYNC_REALIGN_S: f64 = 0.020;

/// Allocate a fixed-size array directly on the heap without ever staging `[T; N]` on the stack.
fn boxed_array<T, const N: usize>(mut f: impl FnMut(usize) -> T) -> Box<[T; N]> {
    let mut v = Vec::with_capacity(N);
    for i in 0..N {
        v.push(f(i));
    }
    v.into_boxed_slice().try_into().ok().unwrap()
}

pub struct Core {
    sr: u32,
    pub decks: Box<[Deck; DECKS]>,
    /// Single-authority smoother and gain scratch bank (advances once per block via `GainBank::advance`).
    gains: GainBank,
    crossfader: f64,
    xf_curve: CrossfaderCurve,
    xf_cut_lag: f64,
    xf_reverse: bool,
    xf_disable: bool,
    fader_curve: FaderCurve,
    master_volume: f64,
    headroom_db: f64,
    headphone_volume: f64,
    cue_mix: f64,
    split: bool,
    master_cue: bool,
    auto_cue: AutoCueMode,
    levels: [[f32; 2]; 2],
    /// [H4] Pre-fader, post-Trim/EQ/Filter/ColorFX stereo channel levels (fast attack, ~300 ms decay).
    channel_levels: [[f32; 2]; DECKS],
    /// [H4] Short clip-hold counters (frames) so 60/120 Hz UI and controller polling never miss a single-block clip.
    channel_clip_hold: [u32; DECKS],
    master_clip_hold: u32,
    level_decay: f32,
    seq: u64,
    frames_total: u64,
    load: f32,
    load_max: f32,
    rx: Consumer<Msg>,
    garbage: Producer<Garbage>,
    snap_in: triple_buffer::Input<Snapshot>,
    snap_seq: Arc<crate::seqlock::SeqLock<Snapshot>>,
    /// [zerocopy] Resolved-frame publisher (hook installed by the FFI) and the last load metadata it saw.
    frame_pub: Arc<crate::frame_pub::FramePub>,
    pub_meta: crate::frame_pub::MetaArr,
    /// [perf] Host time (s) of this callback's buffer, from the device (`set_host_time`), else
    /// read at render start.
    host_now: Option<f64>,
    /// The device's latency (s) and where each deck is heard with it.
    latency: Option<f64>,
    heard: crate::heard::Heard,
    /// [perf] Timed commands for later in the current render: (frame offset, command), in
    /// offset order, at most `MAX_SPLITS` distinct offsets.
    ev: [Option<(u32, Command)>; EV_CAP],
    n_ev: usize,
    /// [perf] Events stamped after this render's start (they belong to the next buffer), with
    /// any untimed commands queued behind them (time NaN), in order.
    carry: [Option<(f64, Command)>; EV_CAP],
    n_carry: usize,
    buf: [Vec<f32>; DECKS],
    measure: bool,
    /// Tempo master deck (CDJ MASTER); picked automatically when none is set or it stops.
    master: Option<usize>,
    /// ×½ / ×2 tempo multiplier chosen when sync engaged (half/double-time tracks).
    sync_mult: [f64; DECKS],
    /// [sync] SYNC locks the beat too (`Command::SyncPhase`); off = tempo only.
    sync_phase: bool,
    key_sync: [bool; DECKS],
    /// [sync] Phase-lock state per deck.
    lock: [SyncLock; DECKS],
    /// [rec] Recording tap: master + cue buses into a lock-free ring (crate::record).
    rec: crate::record::Tap,
    /// [fx] Beat FX units (FX1, FX2, PAD FX), colour FX per channel, and the mixer's work
    /// buffers (per-frame channel / cue gains, master params, master and cue buses, a scratch).
    pub fx: Box<[crate::fx::FxUnit; crate::fx::FX_UNITS]>,
    pub colour: Box<[crate::fx::ColourFx; DECKS]>,
    /// [build] The one-knob build of each deck.
    pub build: Box<[crate::fx::Build; DECKS]>,
    build_knobs: bool,
    /// Space and Dub Echo as the master hears them: after the fader, so the tail outlives it (`fx::colour`).
    colour_out: Box<[crate::fx::ColourFx; DECKS]>,
    /// [fx] Echo out: the deck each Beat FX unit's echo has gone over to (`echo_follow`).
    echo_onto: [Option<usize>; crate::fx::FX_UNITS],
    /// Each channel before its colour FX (only filled while one with a tail is on).
    dry: Vec<f32>,
    /// A second scratch, and what the faders take from the tails of stem effects (`fx::stem_tail`): with the colour
    /// filter of each channel for it, and how long that still rings (frames).
    aside: Vec<f32>,
    tails: [crate::fx::StemTail; crate::fx::FX_UNITS],
    side: Vec<f32>,
    side_dj: [crate::djfilter::DjFilter; DECKS],
    side_left: [usize; DECKS],
    /// Instant doubles waiting until their deck is silent: from which deck, the track, its load.
    doubles: [Option<(usize, Arc<Track>, u64)>; DECKS],
    /// Channels with something still coming out of their EQ, filter or colour FX.
    rings: [bool; DECKS],
    colour_kind: crate::fx::ColourKind,
    filter_shape: crate::djfilter::Shape,
    /// The decks rendered in the last block.
    was_live: [bool; DECKS],
    mixbus: Vec<f32>,
    cfa_bus: Vec<f32>,
    cfb_bus: Vec<f32>,
    smp_bus: Vec<f32>,
    cuebus: Vec<f32>,
    tmp: Vec<f32>,
    /// [fx] Preallocated post-stretcher stem lanes (one per Beat FX unit).
    stem_lanes: Box<[crate::deck::StemLane; crate::fx::FX_UNITS]>,
    /// [fidelity] True-peak / LUFS meters and the master block they read.
    meters: Box<crate::meter::Meters>,
    filter_character: crate::djfilter::Character,
    mbuf: Vec<f32>,
    /// The master for the headphones of a split output: before the master knob, through a limiter of its own.
    pbus: Vec<f32>,
    /// The master goes out by itself (`render_split`).
    split_out: bool,
    /// Look-ahead limiters: master, cue, and the master in the headphones of a split output. `limiting`: they are in the
    /// path (`set_output_limiter`).
    limiting: bool,
    lim: Box<[crate::limiter::Limiter; 2]>,
    /// [perf] Engine output frame at the start of the block being rendered (decks' clock).
    block_clock: u64,
    /// [perf] Tells the output thread when nothing is loaded or sounding.
    wake: Arc<crate::wake::OutputWake>,
    /// [perf] Stretcher primings left in this callback, shared by the decks (see `Deck::primes_left`).
    primes_left: u32,
    primes_full: u32,
    /// [perf] Flush denormals to zero during the render (A/B switch; on by default).
    ftz: bool,
    pub sampler: Box<crate::sampler::Sampler>, // [sampler]
}

/// Non-real-time side of a core: send messages, read snapshots, collect old tracks.
pub struct CoreHandle {
    pub tx: Producer<Msg>,
    /// What found the queue full (the audio stands still), in order: it follows as soon as there is room (`flush`).
    late: std::collections::VecDeque<Msg>,
    pub garbage: Consumer<Garbage>,
    pub snap: triple_buffer::Output<Snapshot>,
    /// [perf] The same snapshot through a seqlock: any thread reads it without a lock.
    pub snap_shared: Arc<crate::seqlock::SeqLock<Snapshot>>,
    /// [zerocopy] The audio thread's resolved-frame publisher (see `frame_pub`).
    pub frame_pub: Arc<crate::frame_pub::FramePub>,
    /// [rec] The recording tap's shared side.
    pub rec: Arc<crate::record::TapShared>,
    /// [perf] Wakes the output when it has stopped the device (nothing loaded).
    pub wake: Arc<crate::wake::OutputWake>,
}

impl CoreHandle {
    pub fn send(&mut self, m: Msg) -> Result<(), String> {
        self.flush();
        let r = if !self.late.is_empty() {
            self.keep(m)
        } else if let Err(rtrb::PushError::Full(m)) = self.tx.push(m) {
            self.keep(m)
        } else {
            Ok(())
        };
        self.wake.poke();
        r
    }
    /// No room: the audio has stood still for a while. A press is refused; everything else waits its turn, of a fader or
    /// knob only where it stands last.
    fn keep(&mut self, m: Msg) -> Result<(), String> {
        if let Some(c) = m.command() {
            if c.goes_stale(!matches!(m, Msg::At(..))) {
                return Err("command queue full".into());
            }
            self.late.retain(|l| !l.command().is_some_and(|l| l.same_level(c)));
        }
        self.late.push_back(m);
        Ok(())
    }
    /// Send on what had to wait for room. True: all of it has gone.
    pub fn flush(&mut self) -> bool {
        while let Some(m) = self.late.pop_front() {
            if let Err(rtrb::PushError::Full(m)) = self.tx.push(m) {
                self.late.push_front(m);
                return false;
            }
        }
        true
    }
    /// A command from the app (`Msg::Sent`).
    pub fn command_now(&mut self, c: Command) -> Result<(), String> {
        c.validate()?;
        self.send(Msg::Sent(c, crate::state::host_seconds(crate::state::host_ticks())))
    }
    pub fn command(&mut self, c: Command) -> Result<(), String> {
        c.validate()?;
        self.send(Msg::Cmd(c))
    }
    /// [perf] A controller command stamped with its event's host time (`state::host_seconds`):
    /// applied at the matching sample, one buffer after it happened.
    pub fn command_at(&mut self, c: Command, host_s: f64) -> Result<(), String> {
        c.validate()?;
        self.send(Msg::At(c, host_s))
    }
    pub fn snapshot(&mut self) -> Snapshot {
        *self.snap.read()
    }
    /// [perf] Move out what the audio thread has finished with, to free after releasing any lock.
    pub fn take_garbage(&mut self) -> Vec<Garbage> {
        let mut v = Vec::new();
        while let Ok(t) = self.garbage.pop() {
            v.push(t);
        }
        v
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
        let snap_seq = Arc::new(crate::seqlock::SeqLock::new(Snapshot::default()));
        let frame_pub = Arc::new(crate::frame_pub::FramePub::default());
        let sr = sample_rate as f32;
        let _ = crate::state::host_seconds(0); // [perf] timebase cached off the audio thread
        let mut core = Core {
            sr: sample_rate,
            decks: boxed_array(|_| Deck::new(sample_rate)),
            gains: GainBank::new(sample_rate),
            crossfader: 0.5,
            xf_curve: CrossfaderCurve::Constant,
            xf_cut_lag: 0.02,
            xf_reverse: false,
            xf_disable: false,
            fader_curve: FaderCurve::Smooth,
            master_volume: 0.8,
            headroom_db: 0.0,
            headphone_volume: 0.8,
            cue_mix: 0.5,
            split: false,
            master_cue: false,
            auto_cue: AutoCueMode::Off,
            levels: [[0.0; 2]; 2],
            channel_levels: [[0.0; 2]; DECKS],
            channel_clip_hold: [0; DECKS],
            master_clip_hold: 0,
            level_decay: (-1.0 / (0.3 * sr)).exp(),
            seq: 0,
            frames_total: 0,
            load: 0.0,
            load_max: 0.0,
            rx,
            garbage: gtx,
            snap_in,
            snap_seq: snap_seq.clone(),
            frame_pub: frame_pub.clone(),
            pub_meta: Default::default(),
            host_now: None,
            ev: [None; EV_CAP],
            n_ev: 0,
            carry: [None; EV_CAP],
            n_carry: 0,
            buf: std::array::from_fn(|_| vec![0.0; 2 * MAX_BLOCK]),
            measure: true,
            master: None,
            sync_mult: [1.0; DECKS],
            sync_phase: true,
            key_sync: [false; DECKS],
            lock: [SyncLock::default(); DECKS],
            rec: crate::record::Tap::new(sample_rate),
            fx: boxed_array(|u| crate::fx::FxUnit::new(u, sample_rate)),
            colour: boxed_array(|d| crate::fx::ColourFx::new(sample_rate, 0x1234_5678 + d as u32 * 977)),
            build_knobs: false,
            build: boxed_array(|d| crate::fx::Build::new(sample_rate, 0x3C6E_F35F + d as u32 * 6151)),
            colour_out: boxed_array(|d| {
                let mut c = crate::fx::ColourFx::new(sample_rate, 0x1234_5678 + d as u32 * 977);
                c.set_kind(crate::fx::ColourKind::Off);
                c
            }),
            dry: vec![0.0; DECKS * 2 * MAX_BLOCK],
            rings: [false; DECKS],
            colour_kind: crate::fx::ColourKind::Filter,
            echo_onto: [None; crate::fx::FX_UNITS],
            was_live: [false; DECKS],
            mixbus: vec![0.0; 2 * MAX_BLOCK],
            cfa_bus: vec![0.0; 2 * MAX_BLOCK],
            cfb_bus: vec![0.0; 2 * MAX_BLOCK],
            smp_bus: vec![0.0; 2 * MAX_BLOCK],
            cuebus: vec![0.0; 2 * MAX_BLOCK],
            tmp: vec![0.0; 2 * MAX_BLOCK],
            stem_lanes: boxed_array(|_| crate::deck::StemLane::new(sample_rate)),
            filter_shape: Default::default(),
            filter_character: Default::default(),
            meters: { let _ = crate::fidelity::FX_HOOK.set(crate::fx::fidelity_items); Box::new(crate::meter::Meters::new(sample_rate)) },
            mbuf: vec![0.0; 2 * MAX_BLOCK],
            pbus: vec![0.0; 2 * MAX_BLOCK],
            split_out: false,
            doubles: std::array::from_fn(|_| None),
            aside: vec![0.0; 2 * MAX_BLOCK],
            tails: std::array::from_fn(|_| crate::fx::StemTail::new(sample_rate)),
            side: vec![0.0; 2 * MAX_BLOCK],
            side_dj: std::array::from_fn(|_| crate::djfilter::DjFilter::new(sr)),
            side_left: [0; DECKS],
            limiting: false,
            lim: boxed_array(|_| crate::limiter::Limiter::new(sr as u32)),
            block_clock: 0,
            wake: Default::default(),
            primes_left: u32::MAX,
            primes_full: u32::MAX,
            heard: crate::heard::Heard::new(sr as u32),
            latency: None,
            ftz: true,
            sampler: Box::new(crate::sampler::Sampler::new(sample_rate)),
        };
        for (d, deck) in core.decks.iter_mut().enumerate() {
            deck.index = d;
        }
        core.publish(0);
        let rec = core.rec.shared();
        let wake = core.wake.clone();
        (core, CoreHandle { wake, late: Default::default(), tx, garbage: grx, snap: snap_out, snap_shared: snap_seq, frame_pub, rec })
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

    /// [perf] Output frames rendered since the core started (the decks' key-lock stagger clock).
    pub fn frames_rendered(&self) -> u64 {
        self.frames_total
    }

    /// [perf] A/B only: key-lock stagger off = every stretcher bursts where its priming put it
    /// (before 2026-12-20). On by default.
    pub fn set_keylock_stagger(&mut self, on: bool) {
        for d in self.decks.iter_mut() {
            d.stagger = on;
        }
    }

    /// The output limiter, for a real output (the engine turns it on; offline renders leave it out).
    /// It delays everything by `output_delay` frames, limiting or not.
    pub fn set_output_limiter(&mut self, on: bool) {
        self.limiting = on;
        self.lim.iter_mut().for_each(|l| l.reset());
        self.tell_decks_limiter();
    }
    /// Tracks loaded from now on may lean on the limiter (`Track::gain_over_db`) or not.
    /// Also recomputes `auto_db` / `lean_db` on already-loaded decks so switching to external
    /// mixer mode never leaves an un-limited +4 dB boost active.
    fn tell_decks_limiter(&mut self) {
        let behind = self.limiting && self.lim[0].on && !self.decks[0].bypass_fx;
        for d in self.decks.iter_mut() {
            d.limiter_behind = behind;
            d.refresh_auto_gain();
        }
    }
    /// Frames from a deck to the output.
    pub fn output_delay(&self) -> usize {
        if self.limiting && !self.decks[0].bypass_fx {
            self.lim[0].delay()
        } else {
            0
        }
    }

    /// [fidelity] Turn the fidelity meters off / on (CPU measurements).
    pub fn set_meters(&mut self, on: bool) {
        self.meters.on = on;
    }

    /// Don't time renders (offline tests).
    pub fn set_measure(&mut self, on: bool) {
        self.measure = on;
    }

    /// Single-authority master eligibility check matching `domain::master_eligibility`.
    pub fn evaluate_master(&self, deck: usize) -> crate::domain::MasterEligibility {
        if deck >= DECKS || !self.decks[deck].loaded() {
            return crate::domain::MasterEligibility::NoTrack;
        }
        if self.decks[deck].bpm().is_none() {
            return crate::domain::MasterEligibility::NoBpm;
        }
        let is_playing = |i: usize| {
            self.decks[i].loaded()
                && self.decks[i].bpm().is_some()
                && self.decks[i].is_motor_active()
        };
        if is_playing(deck) {
            return crate::domain::MasterEligibility::Allowed;
        }
        if let Some(m) = self.master {
            if m != deck && is_playing(m) {
                return crate::domain::MasterEligibility::AnotherDeckPlaying { leader: m as u8 };
            }
        }
        if let Some(j) = (0..DECKS).find(|&j| j != deck && is_playing(j)) {
            return crate::domain::MasterEligibility::AnotherDeckPlaying { leader: j as u8 };
        }
        crate::domain::MasterEligibility::Allowed
    }

    fn handle(&mut self, c: Command) {
        let _ = self.handle_with_outcome(c);
    }

    pub fn handle_with_outcome(&mut self, c: Command) -> crate::domain::CommandOutcome {
        use Command::*;
        if !c.is_valid() {
            return crate::domain::CommandOutcome::Applied;
        }
        let mut outcome = crate::domain::CommandOutcome::Applied;
        match c {
            Play { deck } => self.decks[deck as usize].play(),
            Pause { deck } => self.decks[deck as usize].pause(),
            TogglePlay { deck } => self.decks[deck as usize].toggle_play(),
            Cue { deck, down } => self.decks[deck as usize].cue(down),
            SetCue { deck, seconds } => self.decks[deck as usize].set_cue(seconds),
            Seek { deck, seconds } => self.decks[deck as usize].seek(seconds),
            Jog { deck, delta, mode } => self.decks[deck as usize].jog(delta, mode),
            JogTouch { deck, down } => self.decks[deck as usize].jog_touch(down),
            Pitch { deck, value } => {
                // CDJ: the master's fader drives the synced decks and its own SYNC stays latched, so it
                // follows again after a hand-over. A synced follower's fader is ignored (the app says
                // "press MASTER here to lead"); SYNC off or MASTER gives it back.
                let d = deck as usize;
                // Without a beat grid SYNC can't move it: its fader works, and SYNC waits for the next track.
                let grid = self.decks[d].bpm().is_some();
                if self.decks[d].synced && grid && self.leader(d).is_some() {
                    return crate::domain::CommandOutcome::Applied;
                }
                let keep = (self.master == Some(d) || !grid) && self.decks[d].synced;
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
                    self.decks[d].sync_drive = false; // [sync] same as SyncMode off
                    self.sync_mult[d] = 1.0;
                } else {
                    self.sync(d);
                }
            }
            Volume { deck, value } => {
                let d = deck as usize;
                self.decks[d].set_volume(value);
                self.gains.set_volume(d, self.decks[d].volume, self.fader_curve);
            }
            Eq { deck, band, value } => self.decks[deck as usize].set_eq(band.index(), value),
            Filter { deck, value } => {
                let d = deck as usize;
                self.decks[d].set_filter(value);
                // [M5] Prevent dual in-series double-filtering when Color FX is in Filter mode.
                if self.colour_kind == crate::fx::ColourKind::Filter && self.colour[d].value != 0.5 {
                    self.colour[d].set_value(0.5);
                    self.colour_out[d].set_value(0.5);
                }
            }
            Pfl { deck, on } => {
                let d = deck as usize;
                self.decks[d].set_pfl(on);
                self.gains.set_pfl(d, on);
            }
            Crossfader { value } => {
                self.crossfader = value.clamp(0.0, 1.0);
                self.gains.set_crossfader(self.crossfader, self.xf_curve, self.xf_cut_lag, self.xf_reverse, self.xf_disable);
            }
            CrossfaderCurve { curve, cut_lag, reverse, disable } => {
                self.xf_curve = curve;
                self.xf_cut_lag = cut_lag.clamp(0.005, 0.15);
                self.xf_reverse = reverse;
                self.xf_disable = disable;
                let ms = if curve == crate::command::CrossfaderCurve::Sharp { 2.5 } else { 8.0 };
                let sr = self.sr as f32;
                self.gains.set_xf_time(sr, ms);
                self.gains.set_crossfader(self.crossfader, self.xf_curve, self.xf_cut_lag, self.xf_reverse, self.xf_disable);
            }
            FaderCurve { curve } => {
                self.fader_curve = curve;
                for d in 0..DECKS {
                    self.decks[d].set_fader_curve(curve);
                    self.gains.set_volume(d, self.decks[d].volume, curve);
                }
            }
            Headroom { db } => {
                self.headroom_db = db.clamp(-18.0, 0.0);
                self.gains.headroom_s.set(10f32.powf(self.headroom_db as f32 / 20.0));
            }
            MasterCue { on } => {
                self.master_cue = on;
                self.gains.master_cue_s.set(if on { 1.0 } else { 0.0 });
            }
            Trim { deck, db, knob } => self.decks[deck as usize].set_trim(db, knob),
            FilterShape { resonance, width, drive } => self.set_filter_shape(crate::djfilter::Shape { resonance, width, drive }),
            // [units]
            FilterKnob { knob, value } => {
                let mut s = self.filter_shape;
                *[&mut s.resonance, &mut s.width, &mut s.drive][(knob as usize).min(2)] = value.clamp(0.0, 1.0);
                self.set_filter_shape(s);
            }
            FxKindStep { unit, dir } => {
                let u = &mut self.fx[unit as usize];
                let n = crate::fx::FX_KINDS as i32;
                let i = (u.snap().kind.index() as i32 + dir as i32).rem_euclid(n);
                u.set_kind(crate::fx::FxKind::from_index(i as usize));
            }
            FxChannelStep { unit, dir, decks } => {
                let u = &mut self.fx[unit as usize];
                let now = u.snap().channel; // (the one it is going to, when turned faster than it moves)
                let at = if now == crate::fx::MASTER { decks as i32 } else { (now as i32).min(decks as i32 - 1) };
                let i = (at + dir as i32).rem_euclid(decks as i32 + 1);
                u.set_channel(if i == decks as i32 { crate::fx::MASTER } else { i as u8 });
            }
            FxBandToggle { unit, bands } => {
                let u = &mut self.fx[unit as usize];
                let b = u.bands() ^ bands;
                if b != 0 {
                    u.set_bands(b);
                }
            }
            SyncPhase { on } => {
                if on != self.sync_phase {
                    self.sync_phase = on;
                    // (Nothing is owed from the other way of working: no offset, no jump that was asked for before.)
                    for l in self.lock.iter_mut() {
                        *l = SyncLock { leader: l.leader, last: l.last, align: false, ..SyncLock::default() };
                    }
                }
            }
            EqIsolator { on } => self.decks.iter_mut().for_each(|d| d.set_isolator(on)),
            AutoGain { on } => self.decks.iter_mut().for_each(|d| d.auto_gain = on),
            Limiter { on } => {
                self.lim.iter_mut().for_each(|l| l.on = on);
                self.tell_decks_limiter();
            }
            MasterVolume { value } => {
                self.master_volume = value.clamp(0.0, 1.0);
                self.gains.master_s.set(fader_gain(self.master_volume));
            }
            HeadphoneVolume { value } => {
                self.headphone_volume = value.clamp(0.0, 1.0);
                self.gains.hp_s.set(fader_gain(self.headphone_volume));
            }
            CueMix { value } => {
                self.cue_mix = value.clamp(0.0, 1.0);
                self.gains.cue_mix_s.set(self.cue_mix as f32);
            }
            HeadphoneMode { mode } => {
                self.split = mode == crate::command::HeadphoneMode::Split;
                self.gains.split_s.set(if self.split { 1.0 } else { 0.0 });
            }
            Hotcue { deck, index, action, seconds } => {
                self.decks[deck as usize].hotcue(index as usize, action, seconds);
                if action == crate::command::HotcueAction::Trigger {
                    // [sync] In phase at once: pressed up to 20 ms off, it was bent in over a second or two, a flam.
                    self.lock[deck as usize].align = true;
                }
            }
            Loop { deck, beats } => self.decks[deck as usize].set_loop(beats),
            Eject { deck } => {
                self.drop_double(deck as usize);
                self.decks[deck as usize].eject()
            }
            VinylSpeed { deck, on, method, time } => {
                self.decks[deck as usize].set_vinyl(crate::deck::Vinyl::az(on, method, time))
            }
            VinylTimes { deck, touch, release, brake, start } => {
                self.decks[deck as usize].set_vinyl(crate::deck::Vinyl { touch, release, brake, start })
            }
            Reverse { deck, on } => self.decks[deck as usize].set_reverse(on),
            SlipReverse { deck, on } => self.decks[deck as usize].set_slip_reverse(on),
            SyncMode { deck, on } => {
                let d = deck as usize;
                if on {
                    if self.decks[d].bpm().is_some() {
                        self.sync(d);
                        self.decks[d].synced = true;
                    } else {
                        outcome = crate::domain::CommandOutcome::Refused {
                            deck,
                            control: crate::domain::ControlId::Sync,
                            reason: if self.decks[d].loaded() {
                                crate::domain::RefusalReason::NoBpm
                            } else {
                                crate::domain::RefusalReason::DeckEmpty
                            },
                        };
                    }
                } else {
                    self.decks[d].synced = false;
                    self.decks[d].sync_drive = false;
                    self.sync_mult[d] = 1.0;
                }
            }
            Master { deck } => {
                let d = deck as usize;
                match self.evaluate_master(d) {
                    crate::domain::MasterEligibility::Allowed => {
                        let old = self.master.replace(d);
                        // The old master follows the new one if it was synced (CDJ hand-over). The new
                        // master must be set first: sync() follows the leader, and the old master had none.
                        if let Some(old) = old.filter(|&o| o != d && self.decks[o].synced) {
                            if self.heard(old) && self.decks[old].is_playing() && self.decks[d].is_playing() {
                                self.relead(old, d); // (heard: it keeps its place)
                            } else {
                                self.sync(old);
                            }
                        }
                    }
                    crate::domain::MasterEligibility::NoTrack => {
                        outcome = crate::domain::CommandOutcome::Refused {
                            deck,
                            control: crate::domain::ControlId::Master,
                            reason: crate::domain::RefusalReason::DeckEmpty,
                        };
                    }
                    crate::domain::MasterEligibility::NoBpm => {
                        outcome = crate::domain::CommandOutcome::Refused {
                            deck,
                            control: crate::domain::ControlId::Master,
                            reason: crate::domain::RefusalReason::NoBpm,
                        };
                    }
                    crate::domain::MasterEligibility::AnotherDeckPlaying { .. } => {
                        outcome = crate::domain::CommandOutcome::Refused {
                            deck,
                            control: crate::domain::ControlId::Master,
                            reason: crate::domain::RefusalReason::OtherDeckPlaying,
                        };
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
            Quantize { deck, on } => self.decks[deck as usize].set_quantize(on),
            HotcueGate { on } => self.decks.iter_mut().for_each(|d| d.hotcue_gate = on),
            AutoCue { mode } => {
                self.auto_cue = mode;
                self.decks.iter_mut().for_each(|d| d.auto_cue = mode);
            }
            CycleAutoCue => {
                let mode = match self.auto_cue {
                    AutoCueMode::Off => AutoCueMode::FirstAudio,
                    AutoCueMode::FirstAudio => AutoCueMode::FirstBeat,
                    AutoCueMode::FirstBeat => AutoCueMode::Off,
                };
                self.auto_cue = mode;
                self.decks.iter_mut().for_each(|d| d.auto_cue = mode);
            }
            ActiveLoop { deck, on, start, end } => self.decks[deck as usize].set_active_loop(on, start, end),
            Stem { deck, stem, action, level } => self.decks[deck as usize].stems.command(stem as usize, action, level),
            Slip { deck, on } => self.decks[deck as usize].set_slip(on),
            MemoryCue { deck, action, seconds } => self.decks[deck as usize].memory_cue(action, seconds),
            CallCue { deck, direction } => self.decks[deck as usize].call_cue(direction),
            CrossfaderAssign { deck, side } => {
                self.gains.set_xf_assign(deck as usize, side);
            }
            FxSelect { unit, kind } => self.fx[unit as usize].set_kind(kind),
            FxBeats { unit, beats } => self.fx[unit as usize].set_beats(beats),
            FxBeatStep { unit, dir } => self.fx[unit as usize].beat_step(dir),
            FxTime { unit, ms } => self.fx[unit as usize].set_ms(ms),
            FxDepth { unit, value } => self.fx[unit as usize].set_depth(value),
            FxOn { unit, on } => self.fx[unit as usize].set_on(on),
            FxChannel { unit, channel } => self.fx[unit as usize].set_channel(channel),
            FxParam { unit, value } => self.fx[unit as usize].set_param(value),
            FxSteps { unit, pattern } => self.fx[unit as usize].set_steps(pattern),
            FxFreeze { unit, on } => self.fx[unit as usize].set_freeze(on),
            FilterCharacter { character } => {
                self.filter_character = character;
                self.decks.iter_mut().for_each(|d| d.set_filter_character(character));
                self.colour.iter_mut().for_each(|c| c.set_filter_character(character));
                self.side_dj.iter_mut().for_each(|f| f.set_character(character));
                self.stem_lanes.iter_mut().for_each(|l| l.set_filter_character(character));
            }
            FxBands { unit, bands } => self.fx[unit as usize].set_bands(bands),
            FxQuantize { on } => self.fx.iter_mut().for_each(|u| u.quantize = on),
            FxTempo { bpm } => self.fx.iter_mut().for_each(|u| u.tempo = bpm),
            ColourParam { kind: crate::fx::ColourKind::Filter, value } => {
                let s = crate::djfilter::Shape { resonance: value.clamp(0.0, 1.0), ..self.filter_shape };
                self.handle(FilterShape { resonance: s.resonance, width: s.width, drive: s.drive });
            }
            ColourParam { kind, value } => self.colour.iter_mut().chain(self.colour_out.iter_mut()).for_each(|c| c.set_param(kind, value)),
            FxPart { unit, part } => self.fx[unit as usize].set_part(part),
            FxPad { unit, deck, kind, beats, part, down } => {
                let u = &mut self.fx[unit as usize];
                if down {
                    u.set_kind(kind);
                    u.set_beats(beats);
                    u.set_channel(deck);
                    u.set_part(part);
                    u.set_on(true);
                } else if u.on && u.snap().kind == kind && u.snap().channel == deck && (u.snap().beats - beats).abs() < 1e-9 {
                    u.set_on(false);
                }
            }
            ColourSelect { kind } => {
                self.colour_kind = kind;
                for c in self.colour.iter_mut() {
                    c.set_kind(kind);
                }
                for c in self.colour_out.iter_mut() {
                    c.set_kind(if kind.has_tail() { kind } else { crate::fx::ColourKind::Off });
                }
                self.side_knobs();
                // [M5] Never run two DjFilters in series when switching into Color Filter mode.
                if kind == crate::fx::ColourKind::Filter {
                    for d in 0..DECKS {
                        if self.colour[d].value != 0.5 && self.decks[d].filter != 0.5 {
                            self.decks[d].set_filter(0.5);
                        }
                    }
                }
            }
            BuildSelect { kind } => self.build.iter_mut().for_each(|b| b.set_kind(kind)),
            Build { deck, value } => self.build[deck as usize].set_value(value),
            BuildHold { deck, beats } => self.build[deck as usize].hold(beats),
            BuildRelease { deck } => self.build[deck as usize].release(),
            BuildKnobs { on } => {
                // [L5] In external-mixer (bypass_fx) mode, hardware Color FX knobs drive the external
                // mixer's own Color FX directly, so never hijack them for software Build (pad holds still work).
                let on = on && !self.decks[0].bypass_fx;
                self.build_knobs = on;
                if !on {
                    // (No knob is left to turn it home with: it is home.)
                    for b in self.build.iter_mut().filter(|b| b.value != 0.5) {
                        b.release();
                        b.set_value(0.5);
                    }
                }
            }
            StemPart { deck, part, action } => self.decks[deck as usize].stems.command_part(part, action),
            Colour { deck, value } => {
                let d = deck as usize;
                self.colour[d].set_value(value);
                self.colour_out[d].set_value(value);
                self.side_knobs();
                // [M5] Prevent dual in-series double-filtering when turning Color FX in Filter mode.
                if self.colour_kind == crate::fx::ColourKind::Filter && self.decks[d].filter != 0.5 {
                    self.decks[d].set_filter(0.5);
                }
            }
            SamplerPad { slot, down, deck } => {
                let now = self.sampler_beat();
                self.sampler.pad(slot as usize, down, deck, now);
            }
            SamplerStop { slot } => {
                if slot == crate::sampler::NONE {
                    self.sampler.stop_all()
                } else {
                    self.sampler.stop(slot as usize)
                }
            }
            SamplerMode { slot, mode } => self.sampler.set_mode(slot as usize, mode),
            SamplerLevel { slot, value } => self.sampler.set_level(slot as usize, value),
            SamplerVolume { value } => self.sampler.set_volume(value),
            SamplerCue { on } => self.sampler.set_cue(on),
            SamplerBank { bank } => self.sampler.bank = bank,
            SyncGrid { deck, mode } => {
                let d = deck as usize;
                self.decks[d].set_grid_mode(mode);
                // Re-lock on the new grid: bend in if close, jump if far (SYNC_REALIGN_S).
                self.lock[d].integ = 0.0;
                self.lock[d].ff = 0.0;
                self.lock[d].offset = 0.0;
                for f in 0..DECKS {
                    if self.leader(f) == Some(d) {
                        self.lock[f].integ = 0.0;
                        self.lock[f].ff = 0.0;
                    }
                }
                self.regridded(d);
            }
        }
        outcome
    }

    /// The colour filters of the tails that go past the fader stand where the channels' own do.
    fn side_knobs(&mut self) {
        let on = self.colour_kind == crate::fx::ColourKind::Filter;
        for (f, c) in self.side_dj.iter_mut().zip(&self.colour) {
            f.set_knob(if on { c.value } else { 0.5 });
        }
    }

    /// Deck `d` has another beat grid (corrected, ×2 or ÷2 in the grid editor): the synced decks it concerns go on at
    /// the speed they play at. Counted anew, the beats of one may be half or twice as many to one of the other's, and
    /// SYNC held it to the old count: the deck went to half or double speed.
    fn regridded(&mut self, d: usize) {
        for f in 0..DECKS {
            let Some(o) = self.leader(f).filter(|&o| f == d || o == d) else { continue };
            if !self.decks[f].synced || self.decks[f].resync {
                continue; // (`resync`: a new track, matched when it is its turn)
            }
            let (Some(gf), Some(gm)) = (self.decks[f].grid(), self.decks[o].grid()) else { continue };
            let one = self.decks[o].rate * gf.period_at(self.decks[f].audible()) / gm.period_at(self.decks[o].audible());
            let far = |m: f64| (self.decks[f].rate / (m * one)).log2().abs();
            let was = self.sync_mult[f];
            let m = [1.0, 0.5, 2.0, 0.25, 4.0].into_iter().min_by(|&a, &b| far(a).total_cmp(&far(b))).unwrap_or(was);
            if far(m) + 1e-3 < far(was) {
                self.sync_mult[f] = m;
                if f == d {
                    self.lock[f].offset *= m / was; // (in its own beats)
                }
                (self.lock[f].integ, self.lock[f].ff) = (0.0, 0.0);
            }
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
                let playing = |i: usize| ok(i) && self.decks[i].is_motor_active();
                (0..DECKS).find(|&i| playing(i)).or_else(|| ok(d ^ 1).then_some(d ^ 1)).or_else(|| (0..DECKS).find(|&i| ok(i)))
            }
        }
    }

    /// Deck `d` comes out of the master now (channel fader and crossfader up): it must not jump by itself.
    pub fn heard(&self, d: usize) -> bool {
        self.gains.last_ch_gain(d) > 0.01 && self.decks[d].is_running()
    }

    /// Auto master (CDJ): keep the current master while it is loaded and playing (or nothing else plays); otherwise
    /// hand over to a playing deck with a grid: one that is heard, and of those one that followed the old master. It goes
    /// on at the tempo and on the beat the others are on. (A deck beside them, not synced, used to be taken first: the
    /// synced ones went to its tempo and jumped up to half a beat onto its grid.)
    fn update_master(&mut self) {
        let ok = |c: &Core, i: usize| c.decks[i].loaded() && c.decks[i].bpm().is_some();
        let playing = |c: &Core, i: usize| ok(c, i) && c.decks[i].is_motor_active();
        let old = self.master;
        if let Some(m) = self.master {
            if !ok(self, m) {
                self.master = None;
            } else if playing(self, m) || !(0..DECKS).any(|i| playing(self, i)) {
                return;
            }
        }
        let pick = (0..DECKS)
            .filter(|&i| playing(self, i))
            .min_by_key(|&i| {
                let followed = old.is_some() && self.decks[i].synced && self.lock[i].leader == old;
                (!self.heard(i), !followed, self.decks[i].synced)
            })
            .or_else(|| if self.master.is_none() { (0..DECKS).find(|&i| ok(self, i)) } else { None });
        if pick.is_some() {
            self.master = pick;
        }
    }

    /// Deck `d` goes over to the master `o`. Two that were in step stay as they are, to what was set by ear (one followed
    /// the other, or both the same deck); else `d` takes `o`'s tempo, and its beat by bending where it is heard.
    fn relead(&mut self, d: usize, o: usize) {
        let (me, lead) = (self.lock[d], self.lock[o]);
        let theirs = lead.leader.or(lead.last).filter(|_| self.decks[o].synced);
        let mine = me.leader.or(me.last);
        let (mo, heard) = (self.sync_mult[o], self.heard(d));
        let set = if theirs == Some(d) {
            Some((1.0 / mo, -lead.offset / mo)) // it was this deck's follower
        } else if mine.is_some() && mine == theirs {
            let m = self.sync_mult[d] / mo;
            Some((m, me.offset - m * lead.offset))
        } else {
            None
        };
        if let Some((m, offset)) = set.filter(|(m, _)| (0.4..=2.1).contains(m)) {
            self.sync_mult[d] = m;
            self.lock[d] = SyncLock { leader: Some(o), offset, align: false, glide: heard, ..SyncLock::default() };
        } else if self.match_tempo(d, o) {
            (self.lock[d].align, self.lock[d].glide) = (!heard, heard);
        } else {
            self.lock[d].leader = Some(o);
        }
    }

    /// Latched sync and key sync follow the master every block.
    fn follow_master(&mut self, n: usize) {
        for d in 0..DECKS {
            self.decks[d].sync_drive = false;
            let Some(o) = self.leader(d) else {
                self.lock[d].err = f64::NAN;
                self.lock[d].last = self.lock[d].leader.take(); // (for this block: the others go over to it)
                continue;
            };
            if self.decks[d].synced {
                // A new track on a synced deck: its own tempo match (and ×½ / ×2), once its grid is there. It stays
                // where it stands (its start or cue); playing it locks the phase.
                if self.decks[d].resync && self.match_tempo(d, o) {
                    self.decks[d].resync = false;
                }
                self.drive_sync(d, o, n);
            } else {
                self.lock[d].err = f64::NAN;
            }
            if self.key_sync[d] {
                let shift = key_sync_shift(&self.decks[d], &self.decks[o]).unwrap_or(0.0);
                self.decks[d].set_key_shift(shift);
            }
        }
    }

    /// [sync] One block of the phase-lock loop for follower `d` and leader `o`, both on their
    /// selected grids (static or dynamic), `n` frames ahead.
    ///
    /// Feed-forward: the speed that keeps the current beat relation exactly through the block
    /// (master beat position at the block end, mapped through ×½/×1/×2 onto the follower's
    /// grid) — the instantaneous tempo ratio, exact across beat and marker boundaries inside the
    /// block. Feedback: a PI controller on the measured beat-phase error (seconds of output
    /// time), bounded to ±1 % of speed with anti-windup; no dead zone. Live grids (a drummer's
    /// per-beat markers) with keylock off: the feed-forward is low-passed over a bar and the
    /// correction slowed to two bars, so the pitch doesn't wobble beat to beat. Errors over
    /// 20 ms (and every (re)start) jump into phase. Scratching, vinyl ramps and reverse on either
    /// deck pause the loop; a nudge of the follower is kept as a phase offset.
    /// A deck that is heard does not jump for what happens to the master (stopped, scratched, started, another one):
    /// it bends back, at most `SYNC_GLIDE`. It does jump when its own SYNC, start, cue or jog asks for it, and with a
    /// jump of the master's own (hot cue, beat jump without quantize, a grid switch).
    fn drive_sync(&mut self, d: usize, o: usize, n: usize) {
        let sr = self.sr as f64;
        if self.decks[d].grid().is_none() || self.decks[o].grid().is_none() {
            self.lock[d].err = f64::NAN;
            return;
        }
        if self.lock[d].leader != Some(o) {
            self.relead(d, o);
        }
        let m = self.sync_mult[d];
        let (Some(gf), Some(gm)) = (self.decks[d].grid(), self.decks[o].grid()) else { return };
        if !self.sync_phase {
            // Tempo only: the master's SET tempo (not its bend, scratch or platter ramp) at both decks' local grid tempos.
            // Nothing moves this deck: no jump, no bending back, no wait for the beat, no offset to keep. Its own nudge
            // goes on top (`Deck::bend`). The grids' tempo ratio is eased over a tenth of a second where it changes (a
            // marker of a dynamic grid), so the pitch doesn't step; on constant grids it is exact from the first block.
            let q = gf.period_at(self.decks[d].audible()) / gm.period_at(self.decks[o].audible());
            let l = &mut self.lock[d];
            if !(l.ff > 0.0) || (q / l.ff - 1.0).abs() > 0.08 || (q / l.ff - 1.0).abs() < 1e-9 {
                l.ff = q;
            } else {
                l.ff += (q - l.ff) * (1.0 - (-(n as f64) / (0.1 * sr)).exp());
            }
            let r = m * self.decks[o].rate * l.ff;
            *l = SyncLock { leader: l.leader, last: l.last, ff: l.ff, align: false, ..SyncLock::default() };
            if (r - self.decks[d].rate).abs() > 1e-12 {
                self.decks[d].set_rate(r);
            }
            return;
        }
        // The master is what stopped, was held or started again: this deck, if it is heard, keeps its place and bends back.
        // Its own start and its own scratch jump into phase.
        let stays = self.heard(d) && self.decks[d].is_playing() && !self.decks[d].is_scratching() && !self.decks[d].in_ramp() && !self.decks[d].reverse;
        let (pm, pf) = (self.decks[o].audible(), self.decks[d].audible());
        let (lm, lf) = (gm.period_at(pm), gf.period_at(pf));
        let vm = self.decks[o].speed_ahead(n);
        let lead = &self.decks[o];
        let me = &self.decks[d];
        let lead_moving = lead.is_running() && lead.is_motor_active() && vm > 1e-3;
        // (CUE held is a listen from the cue point, the same at every press: in phase only once PLAY makes it a start.)
        let me_moving = me.is_playing() && !me.is_scratching();
        if !lead_moving || !me_moving {
            // Tempo only (the master's set tempo at its local grid tempo), phase on the restart.
            let r = m * lead.rate * lf / lm;
            if (r - me.rate).abs() > 1e-12 {
                self.decks[d].set_rate(r);
            }
            let l = &mut self.lock[d];
            l.err = f64::NAN;
            l.integ = 0.0;
            l.ff = 0.0;
            (l.align, l.glide) = (!stays, stays);
            return;
        }
        // (Just let go, the platter is still on its way to its speed: that isn't the tempo. The other deck went along with it.)
        let loose = (vm / lead.rate.max(1e-3) - 1.0).abs() > 0.25 && lead.bend() == 0.0;
        if me.in_ramp() || lead.in_ramp() || lead.is_scratching() || me.in_backspin() || lead.in_backspin() || me.reverse || lead.reverse || loose {
            if stays {
                let r = m * lead.rate * lf / lm;
                self.decks[d].set_rate(r);
            }
            let l = &mut self.lock[d];
            l.err = f64::NAN;
            l.integ = 0.0;
            l.ff = 0.0;
            (l.align, l.glide) = (!stays, stays);
            return;
        }
        let (bm, bf) = (gm.beat_at(pm), gf.beat_at(pf));
        let nf = n as f64;
        let bm1 = gm.beat_at(pm + vm * nf);
        let v_ff = ((gf.frame_at(bf + m * (bm1 - bm)) - pf) / nf).max(0.0);
        let live = (gf.live || gm.live) && !me.keylock && me.key_shift == 0.0;
        let unsure = gf.unsure_at(pf) || gm.unsure_at(pm);
        let bpb = gf.beats_per_bar().max(1) as f64;
        let bend = me.bend();
        // Phase means "modulo a beat", or modulo the loop while either deck rolls inside one.
        let loop_beats = |dk: &Deck, g: &crate::grid::Grid| dk.loop_.map(|(s, e)| g.beat_at(e) - g.beat_at(s));
        let w = sync_modulus(if m < 1.0 { m } else { 1.0 }, [loop_beats(me, gf), loop_beats(lead, gm).map(|b| m * b)]);
        let my_loop = me.loop_.filter(|&(s, e)| pf >= s && pf < e);
        let l = &mut self.lock[d];
        let Some(w) = w else {
            // A loop with no common phase (3/4 beat, a free manual loop): keep the master's tempo and
            // let it roll; the phase is taken up again when the loop ends.
            l.integ = 0.0;
            l.ff = 0.0;
            l.err = f64::NAN;
            self.decks[d].set_rate(v_ff);
            return;
        };
        let raw = bf - m * bm - l.offset;
        let e_b = raw - w * (raw / w).round();
        let v = v_ff.max(0.05);
        let e_s = e_b * lf / (sr * v);
        let dt = nf / sr;
        if bend != 0.0 {
            // The DJ is nudging this deck: follow the master's tempo only; keep the result.
            l.nudging = true;
            l.integ = 0.0;
            l.err = e_s;
            self.decks[d].set_rate(v_ff);
            return;
        }
        if l.nudging {
            l.nudging = false;
            l.offset += e_b;
            l.err = 0.0;
            l.ff = v_ff;
            self.decks[d].set_rate(v_ff);
            return;
        }
        let hold = me.holding();
        if hold > 0.0 {
            // Waiting to come in on the beat (below): its time is set, only the tempo follows. Unless the master has jumped
            // meanwhile: then it is another time. (It came in beside the beat and jumped, heard.)
            let beat = w * lf / v;
            let off = raw.rem_euclid(w) * lf / v - hold;
            let off = off - beat * (off / beat).round();
            if off.abs() > 0.004 * sr {
                let t = hold + off;
                // (Only just past the beat: now, not a whole beat later.)
                self.decks[d].hold_for(if t > 0.0 { t } else if -t < SYNC_REALIGN_S * sr { 1.0 } else { t + beat });
            }
            (l.integ, l.ff, l.err) = (0.0, v_ff, f64::NAN);
            self.decks[d].set_rate(v_ff);
            return;
        }
        // Drifted that far without a jump (a hand on the master): the same. A jump of the master's own takes it along.
        if !l.align && !l.glide && stays && e_s.abs() > SYNC_REALIGN_S && (e_s - l.err).abs() < 0.5 * SYNC_REALIGN_S {
            l.glide = true;
        }
        if l.glide && !l.align {
            if e_s.abs() > 0.001 {
                let most = SYNC_GLIDE[!(me.keylock || me.key_shift != 0.0) as usize];
                let u = (-e_s / SYNC_TAU_P).clamp(-most, most);
                (l.integ, l.ff, l.err) = (0.0, v_ff, e_s);
                let deck = &mut self.decks[d];
                deck.set_rate(v_ff * (1.0 + u));
                deck.sync_drive = true;
                return;
            }
            l.glide = false;
        }
        if l.align || e_s.abs() > SYNC_REALIGN_S {
            // Jump into phase (a 3 ms crossfade on the varispeed path), then lock.
            l.align = false;
            l.integ = 0.0;
            l.ff = v_ff;
            l.err = 0.0;
            let mut to = gf.frame_at(bf - e_b);
            if let Some((s, e)) = my_loop {
                to = crate::deck::wrap_into(to, s, e); // (the same phase: the loop is whole multiples of `w`)
            }
            let deck = &mut self.decks[d];
            if to < 0.0 {
                // In phase would be before the track starts. Jumping there landed on 0, still out of phase, and
                // jumped again: one buffer over and over, a loud buzz for up to half a beat at every press of a
                // hot cue near the start. Come in on time from the cue instead.
                deck.hold_for((pf - to) / v);
            } else if to < deck.length() && (to - pf).abs() > 1e-6 {
                deck.shift_frames(to - pf);
            }
            deck.set_rate(v_ff);
            deck.sync_drive = true;
            return;
        }
        // Feed-forward, smoothed over about a bar on live grids.
        let bar_s = bpb * lf / (sr * v);
        let ff = if live {
            if l.ff <= 0.0 {
                l.ff = v_ff;
            }
            l.ff += (v_ff - l.ff) * (1.0 - (-dt / bar_s).exp());
            l.ff
        } else {
            l.ff = v_ff;
            v_ff
        };
        let (tau, umax) = if live { ((2.0 * bar_s).max(SYNC_TAU_P), SYNC_U_MAX_LIVE) } else { (SYNC_TAU_P, SYNC_U_MAX) };
        // Low-confidence spans: a quarter of the gain (hold the tempo, trust the grid less).
        let kp = if unsure { 0.25 / tau } else { 1.0 / tau };
        let ti = 4.0 * tau;
        let u_raw = -kp * (e_s + l.integ / ti);
        let u = u_raw.clamp(-umax, umax);
        // Anti-windup: integrate only while unsaturated (or when it unwinds), and bound the
        // integral's share to half the authority.
        if u == u_raw || e_s.signum() != l.integ.signum() {
            l.integ += e_s * dt;
        }
        let cap = 0.5 * umax * ti / kp;
        l.integ = l.integ.clamp(-cap, cap);
        l.err = e_s;
        let deck = &mut self.decks[d];
        deck.set_rate(ff * (1.0 + u));
        deck.sync_drive = true;
    }

    /// Engage sync: match tempo (picking ×½ / ×2 when closer: half/double-time tracks) at both
    /// decks' local grid tempos, then lock phase continuously (`drive_sync`): the first locked
    /// block jumps into phase exactly (no dead zone), the loop holds it from there.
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
        if !self.match_tempo(d, o) {
            return;
        }
        self.decks[d].resync = false;
        if self.decks[o].is_running() || self.decks[o].is_playing() {
            // Lock now (aligns the phase this block if this deck plays too).
            self.drive_sync(d, o, 1);
            // (Not off its cue point: the next press of CUE would set the cue there. PLAY comes in on the beat by itself.)
            if self.sync_phase && !self.decks[d].is_playing() && !self.decks[d].at_cue() {
                self.align_paused(d, o);
            }
        }
    }

    /// Follower `d` at the leader's tempo (×½ / ×2 when closer), SYNC on, phase to be locked afresh. False: no grid.
    fn match_tempo(&mut self, d: usize, o: usize) -> bool {
        let (Some(gf), Some(gm)) = (self.decks[d].grid(), self.decks[o].grid()) else {
            return false;
        };
        let my_bpm = gf.bpm_at(self.decks[d].audible());
        let their_bpm = gm.bpm_at(self.decks[o].audible());
        let target = their_bpm * self.decks[o].rate;
        if target <= 0.0 {
            return false;
        }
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
        self.lock[d] = SyncLock { leader: Some(o), ..SyncLock::default() };
        true
    }

    /// A paused follower is moved into phase with the playing master right away (as before).
    fn align_paused(&mut self, d: usize, o: usize) {
        let m = self.sync_mult[d];
        let (Some(gf), Some(gm)) = (self.decks[d].grid(), self.decks[o].grid()) else { return };
        let (pm, pf) = (self.decks[o].audible(), self.decks[d].audible());
        let w = if m < 1.0 { m } else { 1.0 };
        let raw = gf.beat_at(pf) - m * gm.beat_at(pm);
        let e_b = raw - w * (raw / w).round();
        let mut to = gf.frame_at(gf.beat_at(pf) - e_b);
        if let Some((s, e)) = self.decks[d].loop_.filter(|&(s, e)| pf >= s && pf < e) {
            to = crate::deck::wrap_into(to, s, e); // (out of its loop it played on with the loop lit)
        }
        if (to - pf).abs() > 1e-6 {
            self.decks[d].shift_frames(to - pf);
        }
    }

    /// [perf] Frame offset in this render (of `total` frames, starting at host time `now`) for an
    /// event at host time `t`: the same position it had in the previous buffer period, i.e. a
    /// constant latency of one buffer. Late events (older than a period) apply at 0.
    fn event_offset(&self, t: f64, now: f64, total: usize) -> usize {
        let ago = ((now - t) * self.sr as f64).round();
        if !(ago >= 0.0) {
            return total.saturating_sub(1); // (future events are carried to the next render)
        }
        (total as f64 - ago).clamp(0.0, total.saturating_sub(1) as f64) as usize
    }

    /// [perf] Hold `c` until frame `off` of this render (order kept: offsets never go backwards).
    fn defer(&mut self, c: Command, off: usize) {
        let last = if self.n_ev > 0 { self.ev[self.n_ev - 1].map(|e| e.0 as usize).unwrap_or(0) } else { 0 };
        let mut off = off.max(last);
        if off == 0 {
            return self.handle(c);
        }
        if self.n_ev == EV_CAP {
            // Coalesce only trailing matching same-deck/same-mode jog deltas so we never jump across
            // intervening commands (e.g. JogTouch false, Seek, Hotcue, Pause).
            let mut merged = false;
            if let Command::Jog { deck, delta, mode } = c {
                for slot in self.ev[..self.n_ev].iter_mut().rev() {
                    match slot {
                        Some((_, Command::Jog { deck: d2, delta: delta2, mode: m2 })) if *d2 == deck && *m2 == mode => {
                            *delta2 += delta;
                            merged = true;
                            break;
                        }
                        Some(_) => break,
                        None => continue,
                    }
                }
            }
            if merged {
                return;
            }
            // Flush queued earlier events first so chronological ordering is strictly preserved.
            for i in 0..self.n_ev {
                if let Some((_, prev)) = self.ev[i].take() {
                    self.handle(prev);
                }
            }
            self.n_ev = 0;
            return self.handle(c);
        }
        let mut distinct = 0;
        let mut prev = usize::MAX;
        for e in self.ev[..self.n_ev].iter().flatten() {
            if e.0 as usize != prev {
                distinct += 1;
                prev = e.0 as usize;
            }
        }
        if distinct >= MAX_SPLITS && off != last {
            off = last; // merge into the last split
        }
        self.ev[self.n_ev] = Some((off as u32, c));
        self.n_ev += 1;
    }

    /// [perf] Route one command: `t` NaN = untimed (after whatever timed events precede it).
    fn timed(&mut self, c: Command, t: f64, now: f64, total: usize) {
        let future = t > now; // happened after this buffer started: next buffer's
        if (future || (t.is_nan() && self.n_carry > 0)) && self.n_carry < EV_CAP {
            self.carry[self.n_carry] = Some((t, c));
            self.n_carry += 1;
            return;
        }
        if t.is_nan() {
            if self.n_ev > 0 {
                let off = self.ev[self.n_ev - 1].map(|e| e.0 as usize).unwrap_or(0);
                self.defer(c, off); // after the timed events queued before it
            } else {
                self.handle(c);
            }
        } else {
            let off = self.event_offset(t, now, total);
            self.defer(c, off);
        }
    }

    /// How long after its callback the device plays a buffer's first sample (s); None = not known.
    pub fn set_device_latency(&mut self, seconds: Option<f64>) {
        self.latency = seconds.filter(|s| s.is_finite() && *s >= 0.0).map(|s| s.min(crate::heard::MAX_LATENCY_S));
    }

    /// [perf] The device's host time (seconds) for the buffer about to be rendered.
    pub fn set_host_time(&mut self, host_s: f64) {
        if host_s.is_finite() && host_s > 0.0 {
            self.host_now = Some(host_s);
        }
    }

    fn drain(&mut self, total: usize) {
        for d in 0..DECKS {
            if self.doubles[d].is_some() && !self.decks[d].is_running() {
                self.land_double(d);
            }
        }
        let wall = crate::state::host_seconds(crate::state::host_ticks());
        let now = self.host_now.take().filter(|&h| h.is_finite() && h > 0.0).unwrap_or(wall);
        // Guard against mismatched device clock epochs while preserving synthetic test clocks:
        // only fall back to `wall` when `now` disagrees with `t` by ≥ 1 s AND `wall` agrees with `t`.
        let ev_now = |t: f64| {
            if !t.is_nan() && (now - t).abs() >= 1.0 && (wall - t).abs() < 1.0 {
                wall
            } else {
                now
            }
        };
        // (The device was stopped, nothing was loaded: what woke it counts, a device takes its time to start.)
        let limit = if self.wake.take_slept() { STALE_AFTER_SLEEP } else { STALE_AFTER };
        let stale = |c: &Command, t: f64, screen: bool| ev_now(t) - t > limit && c.goes_stale(screen);
        // Events held over from the last render first (they happened after its start).
        let held = self.n_carry;
        self.n_carry = 0;
        for i in 0..held {
            if let Some((t, c)) = self.carry[i].take() {
                self.timed(c, t, ev_now(t), total);
            }
        }
        loop {
            // [perf] A load, stems or grids may hand something back to be freed. With no room for that the
            // message stays queued (and those behind it, in order) for the next callback: the collector
            // empties the queue every few ms, and nothing is ever freed here.
            match self.rx.peek() {
                Err(_) => break,
                Ok(Msg::Cmd(_) | Msg::At(..) | Msg::Sent(..) | Msg::Sample { .. }) => {}
                Ok(_) => {
                    if !self.take_garbage() || self.garbage.slots() < 6 {
                        break;
                    }
                }
            }
            let Ok(m) = self.rx.pop() else { break };
            match m {
                Msg::Cmd(c) => self.timed(c, f64::NAN, now, total),
                Msg::At(c, t) if stale(&c, t, false) => {}
                Msg::Sent(c, t) if stale(&c, t, true) => {}
                Msg::Sent(c, _) => self.timed(c, f64::NAN, now, total),
                Msg::At(c, t) => self.timed(c, t, ev_now(t), total),
                Msg::Load { deck, track, gen } => {
                    if (deck as usize) < DECKS {
                        self.drop_double(deck as usize);
                        self.decks[deck as usize].load(track, gen);
                        self.decks[deck as usize].key = -1; // a Key command follows when known
                        self.lock[deck as usize] = SyncLock::default();
                    } else {
                        let _ = self.garbage.push(Garbage::Track(track));
                    }
                }
                Msg::Loading { deck } => {
                    if let Some(d) = self.decks.get_mut(deck as usize) {
                        d.expect_load();
                    }
                }
                Msg::LoadFailed { deck } => {
                    if let Some(d) = self.decks.get_mut(deck as usize) {
                        d.load_failed();
                    }
                }
                Msg::Grids { deck, gen, grids } => {
                    let d = deck as usize;
                    if d >= DECKS {
                        let _ = self.garbage.push(Garbage::Grids(grids));
                        continue;
                    }
                    let dk = &mut self.decks[d];
                    if dk.pending_load_gen() == Some(gen) {
                        if let Some((_, old)) = dk.pending_grids.replace((gen, grids)) {
                            dk.push_grid_garbage(old);
                        }
                    } else if dk.gen == gen && dk.loaded() && dk.pending_load_gen().is_none() {
                        dk.set_grids(grids);
                        self.lock[d].integ = 0.0;
                        self.lock[d].ff = 0.0;
                        self.regridded(d);
                    } else {
                        let _ = self.garbage.push(Garbage::Grids(grids));
                    }
                }
                Msg::Sample { slot, audio, mode, level } => {
                    if (slot as usize) < crate::sampler::SLOTS {
                        self.sampler.set(slot as usize, audio, mode, level);
                    }
                }
                Msg::Stems { deck, gen, set } => {
                    let d = &mut self.decks[(deck as usize).min(DECKS - 1)];
                    if d.pending_load_gen() == Some(gen) {
                        // (They were dropped, and the app went on showing them as there.)
                        d.pending_stems = Some((gen, set));
                    } else if d.gen == gen {
                        d.take_stems(set);
                    }
                }
                Msg::Double { deck, from, track, gen } => {
                    let (d, f) = (deck as usize, from as usize);
                    let same = self.decks[f].track.as_ref().is_some_and(|t| Arc::ptr_eq(t, &track));
                    if d < DECKS && f < DECKS && d != f && same && !self.decks[d].is_playing() {
                        self.drop_double(d);
                        self.doubles[d] = Some((f, track, gen));
                        if self.decks[d].is_running() {
                            // Only a hand is on it, or its brake: let go; the double lands when it is silent, within
                            // milliseconds. (It was dropped, and the deck stayed on "loading" for good.)
                            self.decks[d].let_go();
                            self.decks[d].expect_load();
                        } else {
                            self.land_double(d);
                        }
                    } else {
                        let _ = self.garbage.push(Garbage::Track(track));
                    }
                }
            }
        }
    }

    /// The instant double waiting for deck `d` comes on (the deck is silent).
    fn land_double(&mut self, d: usize) {
        let Some((f, track, gen)) = self.doubles[d].take() else { return };
        let same = self.decks[f].track.as_ref().is_some_and(|t| Arc::ptr_eq(t, &track));
        self.decks[d].load(track, gen);
        self.lock[d] = SyncLock::default();
        if !same {
            return; // (the source got another track in those milliseconds: this one stands at its start)
        }
        let Ok([a, b]) = self.decks.get_disjoint_mut([d, f]) else { return };
        a.copy_from(b);
        a.stems.copy_from(&b.stems); // before its first block: the double starts as the source sounds
        a.copy_stretch(b);
        self.sync_mult[d] = self.sync_mult[f];
        self.decks[d].synced = self.decks[f].synced;
        // Same track, same grids (the Arc is shared, not copied).
        self.decks[d].grid_mode = self.decks[f].grid_mode;
        if let Some(g) = self.decks[f].grids.clone() {
            self.decks[d].set_grids(g);
        }
    }
    fn drop_double(&mut self, d: usize) {
        if let Some((_, track, _)) = self.doubles[d].take() {
            self.decks[d].discard(track);
        }
    }

    /// Hand what the decks are done with to the collector. False: some of it has to wait for room (it
    /// stays in the deck's slots, and is tried again after the next render).
    fn take_garbage(&mut self) -> bool {
        for deck in self.decks.iter_mut() {
            for slot in deck.garbage.iter_mut() {
                if let Some(t) = slot.take() {
                    if let Err(rtrb::PushError::Full(Garbage::Track(t))) = self.garbage.push(Garbage::Track(t)) {
                        *slot = Some(t);
                        return false;
                    }
                }
            }
            for slot in deck.grid_garbage.iter_mut() {
                if let Some(g) = slot.take() {
                    if let Err(rtrb::PushError::Full(Garbage::Grids(g))) = self.garbage.push(Garbage::Grids(g)) {
                        *slot = Some(g);
                        return false;
                    }
                }
            }
        }
        true
    }

    /// [fx] Beat clock of deck `d` (output frames) and in its source frames (keylock lanes).
    fn deck_clocks(&self, d: usize) -> (crate::fx::Clock, crate::fx::Clock) {
        let sr = self.sr as f64;
        match self.decks[d].fx_clock() {
            Some((beat, bpf_src, tempo)) => {
                let bpf = bpf_src * tempo.max(0.25);
                let c = crate::fx::Clock { beat, bpf, bpm: bpf * 60.0 * sr, locked: true };
                // (Under a key shift the stem lanes are read that much faster than the track.)
                (c, crate::fx::Clock { bpf: bpf_src * self.decks[d].lane_step(), ..c })
            }
            None => (crate::fx::Clock::free(sr), crate::fx::Clock::free(sr)),
        }
    }

    /// [fx] Echo out onto the next track. A unit on a channel keeps its own deck's beat for as long as that deck is in
    /// the mix. Once the deck has left (fader or crossfader down, stopped or ejected) while exactly one other deck is
    /// playing in the mix, and both have a beat grid to go by, what is left of the echo is a tail over that other track:
    /// its repeats go to that track's beat. Back to its own as soon as its deck is heard again or the tail is over.
    fn echo_follow_with(
        decks: &[Deck; DECKS],
        fx: &mut [crate::fx::FxUnit; crate::fx::FX_UNITS],
        echo_onto: &mut [Option<usize>; crate::fx::FX_UNITS],
        clocks: &[crate::fx::Clock; DECKS],
        gains: &crate::core_gains::BlockGains<'_>,
    ) {
        let heard = |d: usize, over: f32| decks[d].is_playing() && gains.ch(d)[0] > over;
        for u in 0..crate::fx::FX_UNITS {
            let unit = &fx[u];
            let a = unit.channel as usize;
            let mut onto = None;
            if a < DECKS && !unit.needs_stems && unit.audible() && unit.quantize {
                let was = echo_onto[u];
                // (Leaving: 20 dB down. Once gone over, it stays until the deck is back above 12 dB down.)
                let gone = !heard(a, if was.is_some() { 0.25 } else { 0.1 });
                let own_grid = clocks[a].locked || !decks[a].loaded();
                if gone && own_grid {
                    let over = |b: usize| if was == Some(b) { 0.25 } else { 0.5 };
                    let mut others = (0..DECKS).filter(|&b| b != a && clocks[b].locked && heard(b, over(b)));
                    onto = match (others.next(), others.next()) {
                        (Some(b), None) => Some(b),
                        _ => None,
                    };
                }
            }
            echo_onto[u] = onto;
            fx[u].follow_bpf = onto.map_or(0.0, |b| clocks[b].bpf);
        }
    }

    /// [fx] The master bus clock: the tempo master while it plays, else a playing deck with a grid, else nobody's beat,
    /// going on at the last master's tempo. (On a stopped master's beat TRANS, PUMP and the like stood still, under a
    /// track without a grid even shut.)
    fn master_clock(&self, clocks: &[crate::fx::Clock; DECKS]) -> crate::fx::Clock {
        let plays = |i: &usize| clocks[*i].locked && self.decks[*i].is_motor_active();
        match self.master.filter(plays).or_else(|| (0..DECKS).find(plays)) {
            Some(m) => clocks[m],
            None => match self.master {
                Some(m) => crate::fx::Clock { beat: f64::NAN, ..clocks[m] }, // (no beat to be on: the units count on by themselves)
                None => crate::fx::Clock::free(self.sr as f64),
            },
        }
    }

    /// [sampler] The tempo master's beat now (the audible one: what a loop has to sit on).
    fn sampler_beat(&self) -> Option<crate::sampler::BeatNow> {
        let ok = |i: usize| self.decks[i].loaded() && self.decks[i].bpm().is_some();
        let d = self.master.filter(|&m| ok(m)).or_else(|| (0..DECKS).find(|&i| ok(i) && self.decks[i].is_playing())).or_else(|| (0..DECKS).find(|&i| ok(i)))?;
        let k = &self.decks[d];
        let (beat, bpf, tempo) = k.fx_clock()?;
        let steady = k.is_motor_active() && k.is_running() && !k.is_scratching() && !k.in_ramp() && !k.reverse;
        Some(crate::sampler::BeatNow { beat, bpf: bpf * tempo.max(0.25), steady, quantize: k.quantize })
    }

    /// [fx] Clock for crossfader side A or B: a playing deck on that side with a grid, else fallback.
    fn side_clock_with(
        decks: &[Deck; DECKS],
        xf_assign: &[XfSide; DECKS],
        side: XfSide,
        clocks: &[crate::fx::Clock; DECKS],
        fallback: crate::fx::Clock,
    ) -> crate::fx::Clock {
        let pick = (0..DECKS)
            .find(|&i| xf_assign[i] == side && clocks[i].locked && decks[i].is_motor_active())
            .or_else(|| (0..DECKS).find(|&i| xf_assign[i] == side && clocks[i].locked));
        pick.map(|i| clocks[i]).unwrap_or(fallback)
    }

    /// [fx] Snapshot of colour FX.
    /// [units] The filter's sound, on every filter knob.
    fn set_filter_shape(&mut self, s: crate::djfilter::Shape) {
        self.filter_shape = s;
        self.decks.iter_mut().for_each(|d| d.set_filter_shape(s));
        self.colour.iter_mut().for_each(|c| c.set_filter_shape(s));
        self.side_dj.iter_mut().for_each(|f| f.set_shape(s));
        self.stem_lanes.iter_mut().for_each(|l| l.set_filter_shape(s));
    }

    fn knob_snap(&self) -> crate::state::KnobSnap {
        let s = self.filter_shape;
        crate::state::KnobSnap {
            filter: [s.resonance, s.width, s.drive],
            filter_character: self.filter_character,
            fx_steps: std::array::from_fn(|u| self.fx[u].steps()),
            fx_frozen: std::array::from_fn(|u| self.fx[u].frozen()),
        }
    }

    fn colour_snap(&self) -> crate::fx::ColourSnap {
        crate::fx::ColourSnap {
            kind: self.colour_kind,
            value: std::array::from_fn(|d| self.colour[d].value),
            active: std::array::from_fn(|d| self.colour[d].active() || self.colour_out[d].active()),
            param: if self.colour_kind == crate::fx::ColourKind::Filter { self.filter_shape.resonance } else { self.colour[0].param_now() },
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
    pub fn render_with_stems(&mut self, out: &mut [f32], stems: Option<&mut [&mut [f32]]>) {
        self.split_out = false;
        self.render_all(out, stems, None);
    }

    /// [audioout] Controller / interface output: `phones` gets the headphone mix (as `render`),
    /// `master` the master bus after the master volume, soft-clipped (both interleaved stereo,
    /// the same length). A DDJ-FLX10 plays `master` on its MASTER out and `phones` on PHONES.
    pub fn render_split(&mut self, phones: &mut [f32], master: &mut [f32]) {
        self.split_out = true;
        self.render_all(phones, None, Some(master));
    }

    /// Like `render_split`, and also copy each deck's own output into `stems` (as `render_with_stems`).
    pub fn render_split_with_stems(&mut self, phones: &mut [f32], master: &mut [f32], stems: Option<&mut [&mut [f32]]>) {
        self.render_all(phones, stems, Some(master));
    }

    fn render_all(&mut self, out: &mut [f32], stems: Option<&mut [&mut [f32]]>, master: Option<&mut [f32]>) {
        if self.ftz {
            let prev = crate::dsp::ftz::enter();
            self.render_inner(out, stems, master);
            crate::dsp::ftz::leave(prev);
        } else {
            self.render_inner(out, stems, master);
        }
    }

    /// [perf] A/B only: render without flush-to-zero (denormals at full IEEE behaviour).
    pub fn set_flush_to_zero(&mut self, on: bool) {
        self.ftz = on;
    }

    fn render_inner(&mut self, out: &mut [f32], mut stems: Option<&mut [&mut [f32]]>, mut master: Option<&mut [f32]>) {
        let t0 = if self.measure { Some(Instant::now()) } else { None };
        let total = out.len() / 2;
        self.primes_full = primes_per_callback(total, self.sr);
        self.primes_left = self.primes_full;
        self.block_clock = self.frames_total;
        for d in 0..DECKS {
            self.decks[d].clock = self.block_clock;
            self.decks[d].clock_sync();
        }
        self.drain(total);
        let mut done = 0;
        let mut k = 0;
        while done < total {
            self.block_clock = self.frames_total + done as u64;
            for d in 0..DECKS {
                self.decks[d].clock = self.block_clock;
                self.decks[d].clock_sync();
            }
            // [perf] Timed controller events due at this frame, then render up to the next one.
            while k < self.n_ev && self.ev[k].is_some_and(|e| e.0 as usize <= done) {
                if let Some((_, c)) = self.ev[k].take() {
                    self.handle(c);
                }
                k += 1;
            }
            let next = if k < self.n_ev { self.ev[k].map(|e| e.0 as usize).unwrap_or(total) } else { total };
            let n = MAX_BLOCK.min(next.min(total) - done);
            self.render_block(&mut out[2 * done..2 * (done + n)], n);
            if let Some(st) = stems.as_mut() {
                for (d, s) in st.iter_mut().enumerate().take(DECKS) {
                    let s = &mut s[2 * done..2 * (done + n)];
                    s.copy_from_slice(&self.buf[d][..2 * n]);
                    // An external mixer has no limiter behind it: start soft-clip at its 0.9 knee
                    // (matching master path) to prevent step discontinuities across block boundaries.
                    if self.decks[d].bypass_fx && crate::simd::peak(s) > 0.9 {
                        s.iter_mut().for_each(|x| *x = soft_clip(*x));
                    }
                }
            }
            if let Some(m) = master.as_deref_mut() {
                // [audioout] the master bus (mbuf holds this block's master after headroom + master volume)
                // [L2] Limiter OFF: linear clamp at ±1.0 instead of soft_clip waveshaping above 0.9.
                if self.lim[0].on {
                    for (o, &x) in m[2 * done..2 * (done + n)].iter_mut().zip(&self.mbuf[..2 * n]) {
                        *o = soft_clip(x);
                    }
                } else {
                    for (o, &x) in m[2 * done..2 * (done + n)].iter_mut().zip(&self.mbuf[..2 * n]) {
                        *o = x.clamp(-1.0, 1.0);
                    }
                }
            }
            done += n;
        }
        for i in k..self.n_ev {
            if let Some((_, c)) = self.ev[i].take() {
                self.handle(c); // (only for an empty render)
            }
        }
        self.n_ev = 0;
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
        self.publish(total);
        self.wake.empty.store(self.nothing_to_play(), std::sync::atomic::Ordering::SeqCst);
    }

    /// [perf] Every deck empty and silent, no FX tail, meters down, nothing recording or queued: the
    /// device can stop without anyone noticing.
    pub fn nothing_to_play(&self) -> bool {
        self.decks.iter().all(|d| !d.loaded() && !d.is_running() && d.pending_load_gen().is_none())
            && self.rx.is_empty()
            && self.n_carry == 0
            && self.decks.iter().all(|d| d.garbage.iter().all(|g| g.is_none()) && d.grid_garbage.iter().all(|g| g.is_none()))
            && !self.rec.armed()
            && !self.sampler.active()
            && self.levels.iter().flatten().all(|&l| l < 1e-5)
            && self.channel_levels.iter().flatten().all(|&l| l < 1e-5)
            && self.fx.iter().all(|u| !u.audible())
            && self.colour.iter().chain(self.colour_out.iter()).all(|c| !c.ringing()) // (a knob left turned plays nothing)
            && !(self.colour_kind == crate::fx::ColourKind::Noise && self.colour.iter().any(|c| c.active()))
            && self.build.iter().all(|b| !b.sounding())
    }

    fn render_block(&mut self, out: &mut [f32], n: usize) {
        use crate::fx::{Clock, CF_A, CF_B, FX_UNITS, MASTER, SAMPLER};
        // [perf] Before sync runs: a sync jump re-primes a deck's stretcher at this block.
        // Also fire any quantized hotcue due in this block before `follow_master` so a synced deck
        // lands directly in phase in one jump instead of jumping twice across two blocks.
        for d in 0..DECKS {
            self.decks[d].clock = self.block_clock;
            self.decks[d].clock_sync();
            if self.decks[d].fire_due_quant_hotcue(n) {
                self.lock[d].align = true;
            }
        }
        self.update_master();
        self.follow_master(n);
        // [fx] Clocks for this block, and which decks render separated post-stretcher stem lanes.
        let mut out_c = [Clock::free(self.sr as f64); DECKS];
        for d in 0..DECKS {
            (out_c[d], _) = self.deck_clocks(d);
        }
        let master_c = self.master_clock(&out_c);
        for l in self.stem_lanes.iter_mut() {
            l.active = false;
        }
        for u in 0..FX_UNITS {
            let unit = &mut self.fx[u];
            unit.begin_block();
            unit.in_lane = false;
            let (ch, part) = (unit.channel as usize, unit.part);
            let stem_target = part != 0 && ch < DECKS;
            let without = stem_target && self.decks[ch].stems.set.is_none();
            if unit.needs_stems && !without {
                unit.fade_in(); // (the stems have come while it was on)
            }
            unit.needs_stems = without;
            let want = unit.wants_process();
            for d in 0..DECKS {
                self.decks[d].lane_mask[u] = if stem_target && d == ch && want && !unit.needs_stems { part } else { 0 };
            }
        }
        // Per-frame gains: advance ALL smoothers EXACTLY ONCE per block before the decks render.
        // `gains` holds an immutable borrow of `self.gains` for the rest of `render_block`,
        // so the borrow checker rejects any second call to `self.gains.advance`.
        let beat = self.sampler_beat(); // [sampler] before the decks move on
        let has_delay = self.output_delay() > 0;
        let gains = self.gains.advance(n);
        let bypass = self.decks[0].bypass_fx;
        for (tail, u) in self.tails.iter_mut().zip(self.fx.iter()) {
            let d = (u.channel as usize).min(DECKS - 1);
            tail.begin(!bypass && u.part != 0 && (u.channel as usize) < DECKS && u.kind.has_tail() && u.audible(), gains.ch(d));
        }
        // Decks 3+ cost nothing while empty and silent (except when Noise Color FX is active on them [L3]).
        let mut live = [false; DECKS];
        for d in 0..DECKS {
            let deck = &mut self.decks[d];
            let noise_on = !bypass && self.colour_kind == crate::fx::ColourKind::Noise && self.colour[d].active();
            live[d] = d < 2
                || deck.loaded()
                || deck.is_running()
                || self.build[d].sounding()
                || self.rings[d]
                || noise_on
                || (deck.bypass_fx && self.fx.iter().any(|u| u.channel as usize == d && u.audible()));
            if live[d] {
                deck.primes_left = self.primes_left;
                deck.primes_full = self.primes_full;
                let cf_override = if !bypass && self.colour_kind == crate::fx::ColourKind::Filter && self.colour[d].active() {
                    Some(self.colour[d].value)
                } else {
                    None
                };
                deck.render_lanes(&mut self.buf[d][..2 * n], n, Some(&mut *self.stem_lanes), cf_override);
                self.primes_left = deck.primes_left;
            } else if self.was_live[d] {
                // An external mixer goes on being sent this: without it, the deck's last block over and over.
                self.buf[d].fill(0.0);
            }
        }
        self.was_live = live;
        // [build] The deck's own macro, before anything on the channel (also when a hardware mixer mixes).
        for d in 0..DECKS {
            if live[d] && self.build[d].active() {
                let deck = &self.decks[d];
                self.build[d].process(&mut self.buf[d][..2 * n], n, out_c[d], deck.grid_trusted(), deck.is_running());
            }
        }
        // Channels whose colour FX has a tail: the master takes it after the fader, from the sound kept here.
        let mut post = [false; DECKS];
        let mut ch_peaks = [[0.0f32; 2]; DECKS];
        let mut ch_over = [false; DECKS];
        for d in 0..DECKS {
            if live[d] && !bypass {
                post[d] = self.colour[d].tail_on() || self.colour_out[d].active();
                if post[d] {
                    self.dry[2 * d * MAX_BLOCK..][..2 * n].copy_from_slice(&self.buf[d][..2 * n]);
                }
                self.colour[d].process(&mut self.buf[d][..2 * n], n, out_c[d]);
            }
            // An ejected deck runs until its filters are silent; then its channel is empty (an external mixer went on
            // getting its last block, over and over).
            if live[d] && d >= 2 {
                let was = self.rings[d];
                let noise_on = !bypass && self.colour_kind == crate::fx::ColourKind::Noise && self.colour[d].active();
                self.rings[d] = self.decks[d].loaded() || noise_on || crate::simd::peak(&self.buf[d][..2 * n]) > 1e-7;
                if !self.rings[d] && was {
                    self.buf[d].fill(0.0);
                    self.decks[d].settle();
                }
            }
            if live[d] && !bypass {
                let has_lane = self.stem_lanes.iter().any(|l| l.active && l.deck == d);
                let src = if has_lane {
                    self.tmp[..2 * n].copy_from_slice(&self.buf[d][..2 * n]);
                    for l in self.stem_lanes.iter() {
                        if l.active && l.deck == d {
                            crate::simd::add(&mut self.tmp[..2 * n], &l.buf[..2 * n]);
                        }
                    }
                    &self.tmp[..2 * n]
                } else {
                    &self.buf[d][..2 * n]
                };
                ch_peaks[d] = crate::simd::peak_stereo(src);
                let tp_over = self.meters.feed(d, src); // [fidelity] pre-fader channel meter (after colour FX)
                ch_over[d] = ch_peaks[d][0] >= 1.0 || ch_peaks[d][1] >= 1.0 || tp_over;
            }
        }
        // A unit on a whole channel or stem: post fader (tails survive the fader), or pre fader into the
        // external mixer's channel when the hardware mixes (bypass).
        let on_channel = |u: &crate::fx::FxUnit, d: usize| u.part == 0 && u.channel as usize == d && u.wants_process();
        let on_stem = |u: &crate::fx::FxUnit, d: usize| {
            u.part != 0 && u.channel as usize == d && u.wants_process() && (!u.needs_stems || u.audible())
        };
        if bypass {
            for d in 0..DECKS {
                for u in 0..FX_UNITS {
                    if live[d] && on_stem(&self.fx[u], d) {
                        if self.stem_lanes[u].active && self.stem_lanes[u].deck == d && !self.fx[u].needs_stems {
                            self.tmp[..2 * n].copy_from_slice(&self.stem_lanes[u].buf[..2 * n]);
                        } else {
                            self.tmp[..2 * n].fill(0.0);
                        }
                        self.fx[u].process(&mut self.tmp[..2 * n], n, out_c[d]);
                        if (self.stem_lanes[u].active && !self.fx[u].needs_stems)
                            || !matches!(self.fx[u].kind, crate::fx::FxKind::Noise | crate::fx::FxKind::Mobius)
                        {
                            crate::simd::add(&mut self.buf[d][..2 * n], &self.tmp[..2 * n]);
                        }
                    } else if live[d] && on_channel(&self.fx[u], d) {
                        self.fx[u].process(&mut self.buf[d][..2 * n], n, out_c[d]);
                    }
                }
                // External mixer: meter channel peaks and true-peak AFTER channel/stem Beat FX.
                if live[d] {
                    let src = &self.buf[d][..2 * n];
                    ch_peaks[d] = crate::simd::peak_stereo(src);
                    let tp_over = self.meters.feed(d, src);
                    ch_over[d] = ch_peaks[d][0] >= 1.0 || ch_peaks[d][1] >= 1.0 || tp_over;
                }
            }
        }
        Self::echo_follow_with(&self.decks, &mut self.fx, &mut self.echo_onto, &out_c, &gains);
        // [M6] Crossfader A / B Beat FX buses (only filled when a unit targets them).
        let has_cfa = !bypass && (0..FX_UNITS).any(|u| self.fx[u].channel == CF_A && self.fx[u].wants_process());
        let has_cfb = !bypass && (0..FX_UNITS).any(|u| self.fx[u].channel == CF_B && self.fx[u].wants_process());
        let has_smp = !bypass && (0..FX_UNITS).any(|u| self.fx[u].channel == SAMPLER && self.fx[u].wants_process());
        // Buses, deck by deck in order (same arithmetic as summing per frame).
        self.mixbus[..2 * n].fill(0.0);
        if has_cfa {
            self.cfa_bus[..2 * n].fill(0.0);
        }
        if has_cfb {
            self.cfb_bus[..2 * n].fill(0.0);
        }
        self.cuebus[..2 * n].fill(0.0);
        for d in 0..DECKS {
            let has_fx = !bypass && (0..FX_UNITS).any(|u| on_channel(&self.fx[u], d));
            let has_stem_fx = !bypass && (0..FX_UNITS).any(|u| on_stem(&self.fx[u], d));
            let dst_kind: u8 = match gains.xf_assign[d] {
                XfSide::A if has_cfa => 0,
                XfSide::B if has_cfb => 1,
                _ => 2,
            };
            if !live[d] {
                // (Not to be heard, but it has to run dry: else it would come out with the next track.)
                if !bypass && self.colour[d].ringing() {
                    self.tmp[..2 * n].fill(0.0);
                    self.colour[d].process(&mut self.tmp[..2 * n], n, out_c[d]);
                } else {
                    self.colour[d].settle();
                }
                let ringing = !bypass && self.colour_out[d].ringing();
                if !ringing {
                    self.colour_out[d].settle();
                }
                if has_fx || ringing {
                    // An empty deck's channel FX still rings out.
                    self.tmp[..2 * n].fill(0.0);
                    if ringing {
                        self.colour_out[d].process(&mut self.tmp[..2 * n], n, out_c[d]);
                    }
                    for u in 0..FX_UNITS {
                        if on_channel(&self.fx[u], d) {
                            Self::channel_fx_on(&mut self.fx[u], &mut self.tmp[..2 * n], &mut self.aside[..2 * n], gains.ch(d), n, out_c[d]);
                        }
                    }
                    let dst_bus = match dst_kind {
                        0 => &mut self.cfa_bus[..2 * n],
                        1 => &mut self.cfb_bus[..2 * n],
                        _ => &mut self.mixbus[..2 * n],
                    };
                    crate::simd::add(dst_bus, &self.tmp[..2 * n]);
                }
                if has_stem_fx {
                    let dst_bus = match dst_kind {
                        0 => &mut self.cfa_bus[..2 * n],
                        1 => &mut self.cfb_bus[..2 * n],
                        _ => &mut self.mixbus[..2 * n],
                    };
                    for u in 0..FX_UNITS {
                        if on_stem(&self.fx[u], d) {
                            self.tmp[..2 * n].fill(0.0);
                            self.fx[u].process(&mut self.tmp[..2 * n], n, out_c[d]);
                            if !matches!(self.fx[u].kind, crate::fx::FxKind::Noise | crate::fx::FxKind::Mobius) {
                                crate::simd::add(dst_bus, &self.tmp[..2 * n]);
                            }
                        }
                    }
                }
                continue;
            }
            if has_fx || post[d] {
                if post[d] {
                    let (src, g) = (&self.buf[d][..2 * n], gains.ch(d));
                    let dry = &self.dry[2 * d * MAX_BLOCK..][..2 * n];
                    crate::simd::gain_into(&mut self.tmp[..2 * n], dry, g);
                    self.colour_out[d].process(&mut self.tmp[..2 * n], n, out_c[d]);
                    if !self.colour[d].rings() {
                        // Going from or to an effect without a tail: what that one does to the sound, under the fader.
                        for (((t, s), x), g) in self.tmp[..2 * n].chunks_exact_mut(2).zip(src.chunks_exact(2)).zip(dry.chunks_exact(2)).zip(g) {
                            t[0] += (s[0] - x[0]) * g;
                            t[1] += (s[1] - x[1]) * g;
                        }
                    }
                } else {
                    let (src, g) = (&self.buf[d][..2 * n], gains.ch(d));
                    crate::simd::gain_into(&mut self.tmp[..2 * n], src, g);
                }
                for u in 0..FX_UNITS {
                    if on_channel(&self.fx[u], d) {
                        Self::channel_fx_on(&mut self.fx[u], &mut self.tmp[..2 * n], &mut self.aside[..2 * n], gains.ch(d), n, out_c[d]);
                    }
                }
                let dst_bus = match dst_kind {
                    0 => &mut self.cfa_bus[..2 * n],
                    1 => &mut self.cfb_bus[..2 * n],
                    _ => &mut self.mixbus[..2 * n],
                };
                crate::simd::add(dst_bus, &self.tmp[..2 * n]);
            } else {
                let (src, g) = (&self.buf[d][..2 * n], gains.ch(d));
                let dst_bus = match dst_kind {
                    0 => &mut self.cfa_bus[..2 * n],
                    1 => &mut self.cfb_bus[..2 * n],
                    _ => &mut self.mixbus[..2 * n],
                };
                crate::simd::gain_add(dst_bus, src, g);
            }
            let g = gains.ch(d);
            let dst_bus = match dst_kind {
                0 => &mut self.cfa_bus[..2 * n],
                1 => &mut self.cfb_bus[..2 * n],
                _ => &mut self.mixbus[..2 * n],
            };
            // [H6] Post-fader & post-crossfader stem Beat FX: dry stem scaled by channel fader * xfader
            // goes into FxUnit::process, so pulling fader/xfader down lets Echo/Reverb/Spiral/Helix tails ring out!
            if has_stem_fx {
                for u in 0..FX_UNITS {
                    if on_stem(&self.fx[u], d) {
                        let live_lane = self.stem_lanes[u].active && self.stem_lanes[u].deck == d && !self.fx[u].needs_stems;
                        if live_lane {
                            crate::simd::gain_into(&mut self.tmp[..2 * n], &self.stem_lanes[u].buf[..2 * n], g);
                        } else {
                            self.tmp[..2 * n].fill(0.0);
                        }
                        self.fx[u].process(&mut self.tmp[..2 * n], n, out_c[d]);
                        if live_lane || !matches!(self.fx[u].kind, crate::fx::FxKind::Noise | crate::fx::FxKind::Mobius) {
                            crate::simd::add(dst_bus, &self.tmp[..2 * n]);
                        }
                    }
                }
            }
            let (src, q) = (&self.buf[d][..2 * n], gains.pfl(d));
            if q.iter().all(|&q| q == 0.0) {
                continue; // not in the headphones
            }
            crate::simd::gain_add(&mut self.cuebus[..2 * n], src, q);
            for l in self.stem_lanes.iter() {
                if l.active && l.deck == d {
                    crate::simd::gain_add(&mut self.cuebus[..2 * n], &l.buf[..2 * n], q);
                }
            }
        }
        // [M6] Process CF.A and CF.B Beat FX buses and sum into mixbus.
        if has_cfa {
            let cfa_c = Self::side_clock_with(&self.decks, gains.xf_assign, XfSide::A, &out_c, master_c);
            for u in 0..FX_UNITS {
                if self.fx[u].channel == CF_A && self.fx[u].wants_process() {
                    self.fx[u].process(&mut self.cfa_bus[..2 * n], n, cfa_c);
                }
            }
            crate::simd::add(&mut self.mixbus[..2 * n], &self.cfa_bus[..2 * n]);
        }
        if has_cfb {
            let cfb_c = Self::side_clock_with(&self.decks, gains.xf_assign, XfSide::B, &out_c, master_c);
            for u in 0..FX_UNITS {
                if self.fx[u].channel == CF_B && self.fx[u].wants_process() {
                    self.fx[u].process(&mut self.cfb_bus[..2 * n], n, cfb_c);
                }
            }
            crate::simd::add(&mut self.mixbus[..2 * n], &self.cfb_bus[..2 * n]);
        }
        Self::stem_tails_with(
            &mut self.decks,
            &mut self.tails,
            &self.fx,
            &mut self.side,
            &mut self.side_dj,
            &mut self.side_left,
            &mut self.mixbus,
            self.sr,
            n,
            bypass,
        );
        // [sampler] Into the master before its effects and its limiter; with an external mixer also into the channels.
        let was = self.sampler.on_channel;
        for d in 0..DECKS {
            if was[d] && !live[d] {
                self.buf[d].fill(0.0); // (nothing else clears an empty deck's channel)
            }
        }
        let home = self.master.unwrap_or(0);
        let smp_active = self.sampler.render(n, beat, bypass.then_some(&mut self.buf), home);
        if has_smp {
            self.smp_bus[..2 * n].fill(0.0);
            if smp_active {
                self.sampler.add_to(&mut self.smp_bus[..2 * n], &mut self.cuebus[..2 * n]);
            }
            for u in 0..FX_UNITS {
                if self.fx[u].channel == SAMPLER && self.fx[u].wants_process() {
                    self.fx[u].process(&mut self.smp_bus[..2 * n], n, master_c);
                }
            }
            crate::simd::add(&mut self.mixbus[..2 * n], &self.smp_bus[..2 * n]);
        } else if smp_active {
            self.sampler.add_to(&mut self.mixbus[..2 * n], &mut self.cuebus[..2 * n]);
        }
        if smp_active {
            for d in 0..DECKS {
                if self.sampler.on_channel[d] && crate::simd::peak(&self.buf[d][..2 * n]) > 0.9 {
                    self.buf[d][..2 * n].iter_mut().for_each(|x| *x = soft_clip(*x));
                }
            }
        }
        // Master FX (the part is ignored on the master bus).
        for u in 0..FX_UNITS {
            if self.fx[u].channel == MASTER && self.fx[u].wants_process() {
                self.fx[u].process(&mut self.mixbus[..2 * n], n, master_c);
            }
        }
        // Units with nowhere to play (no stems, deck not rendered): advance on silence.
        for u in 0..FX_UNITS {
            if !self.fx[u].processed && self.fx[u].wants_process() {
                let ch = (self.fx[u].channel as usize).min(DECKS - 1);
                self.tmp[..2 * n].fill(0.0);
                self.fx[u].process(&mut self.tmp[..2 * n], n, out_c[ch]);
                // What still rings from a whole channel is heard to its end. (All but what makes a sound of its own: with
                // nothing coming in, the others only ring out.)
                if !self.fx[u].needs_stems && !matches!(self.fx[u].kind, crate::fx::FxKind::Noise | crate::fx::FxKind::Mobius) {
                    crate::simd::add(&mut self.mixbus[..2 * n], &self.tmp[..2 * n]);
                    if bypass {
                        crate::simd::add(&mut self.buf[ch][..2 * n], &self.tmp[..2 * n]);
                    }
                }
            }
        }
        // [M3] Explicit software headroom pad: pre-Master-Volume, post-Master-FX.
        if gains.headroom_active {
            let hr = gains.headroom();
            for (s, &g) in self.mixbus[..2 * n].chunks_exact_mut(2).zip(hr) {
                s[0] *= g;
                s[1] *= g;
            }
        }
        // [H2] MASTER CUE: route pre-Master-Volume master bus into the cue bus (click-free 8 ms ramp).
        if gains.master_cue_active {
            let mc = gains.master_cue();
            crate::simd::gain_add(&mut self.cuebus[..2 * n], &self.mixbus[..2 * n], mc);
        }
        // Physical master bus = mixbus * master_s (Headroom + Master Volume).
        crate::simd::gain_into(&mut self.mbuf[..2 * n], &self.mixbus[..2 * n], gains.master());
        // [H1] Headphone master tap is PRE-Master-Volume (`self.mixbus`), phase-aligned with `self.cuebus`.
        // Build the headphone mix into `tmp` (`pre`), then run `lim[0]` on Master (`mbuf`) and `lim[1]` on
        // Headphones (`pre`) so both outputs share the exact same look-ahead delay and stay under −1 dBTP.
        {
            let hg = gains.hp();
            let cm = gains.cue_mix();
            let sp = gains.split();
            let pre = &mut self.tmp[..2 * n];
            for (f, ((p, m), c)) in pre
                .chunks_exact_mut(2)
                .zip(self.mixbus[..2 * n].chunks_exact(2))
                .zip(self.cuebus[..2 * n].chunks_exact(2))
                .enumerate()
            {
                let (m, c) = ([m[0], m[1]], [c[0], c[1]]);
                let blend = headphone_mix(false, cm[f], m, c);
                let split = headphone_mix(true, cm[f], m, c);
                for k in 0..2 {
                    p[k] = (blend[k] * (1.0 - sp[f]) + split[k] * sp[f]) * hg[f];
                }
            }
        }
        if has_delay {
            let g = self.lim[0].process(&mut self.mbuf[..2 * n]);
            self.lim[1].process(&mut self.tmp[..2 * n]);
            self.meters.limiter(g);
        }
        let pre = &self.tmp[..2 * n];
        let (master, cue) = (&self.mbuf[..2 * n], &self.cuebus[..2 * n]);
        let peaks = [crate::simd::peak_stereo(master), crate::simd::peak_stereo(cue)];
        self.rec.begin(); // [rec]
        if self.rec.live() {
            for (f, (m, c)) in master.chunks_exact(2).zip(cue.chunks_exact(2)).enumerate() {
                self.rec.put(f, [m[0], m[1]], [c[0], c[1]]);
            }
        }
        self.rec.end(n);

        out[..2 * n].copy_from_slice(pre);
        // [L2] Limiter ON: soft_clip safety above 0.9; Limiter OFF: clean linear path clamped at ±1.0.
        if self.lim[0].on {
            if crate::simd::peak(pre) > 0.9 {
                out[..2 * n].iter_mut().for_each(|x| *x = soft_clip(*x));
            }
        } else if crate::simd::peak(pre) > 1.0 {
            out[..2 * n].iter_mut().for_each(|x| *x = x.clamp(-1.0, 1.0));
        }
        // [M8] Fidelity ledger master block reads the actual Master bus (`master`), never the headphone buffer (`pre`).
        self.meters.master_block_mode(master, master, self.lim[0].on);
        let master_tp_over = self.meters.feed(crate::meter::MASTER, &self.mbuf[..2 * n]); // [fidelity]
        self.meters.advance(n);
        let decay = self.level_decay.powi(n as i32);
        let clip_hold = (0.25 * self.sr as f32).round() as u32;
        for bus in 0..2 {
            for c in 0..2 {
                self.levels[bus][c] = (self.levels[bus][c] * decay).max(peaks[bus][c]);
            }
        }
        for d in 0..DECKS {
            for c in 0..2 {
                self.channel_levels[d][c] = (self.channel_levels[d][c] * decay).max(ch_peaks[d][c]);
            }
            if ch_over[d] {
                self.channel_clip_hold[d] = clip_hold;
            } else {
                self.channel_clip_hold[d] = self.channel_clip_hold[d].saturating_sub(n as u32);
            }
        }
        if peaks[0][0] >= 1.0 || peaks[0][1] >= 1.0 || master_tp_over {
            self.master_clip_hold = clip_hold;
        } else {
            self.master_clip_hold = self.master_clip_hold.saturating_sub(n as u32);
        }
    }

    /// [fx] Unit `u` on the whole channel `d`, after its fader (in `tmp`).
    fn channel_fx_on(unit: &mut crate::fx::FxUnit, tmp: &mut [f32], aside: &mut [f32], g: &[f32], n: usize, clock: crate::fx::Clock) {
        // The fader decides what goes into an effect; these two bring a sound of their own, and follow it themselves.
        let own = matches!(unit.kind, crate::fx::FxKind::Noise | crate::fx::FxKind::Mobius) && g.iter().any(|&g| g != 1.0);
        if own {
            aside[..2 * n].copy_from_slice(&tmp[..2 * n]);
        }
        unit.process(&mut tmp[..2 * n], n, clock);
        unit.in_lane = false;
        if own {
            for ((y, x), g) in tmp[..2 * n].chunks_exact_mut(2).zip(aside[..2 * n].chunks_exact(2)).zip(g) {
                y[0] = x[0] + (y[0] - x[0]) * g;
                y[1] = x[1] + (y[1] - x[1]) * g;
            }
        }
    }

    /// [fx] What the faders took from the tails of stem effects (`fx::stem_tail`), through each channel's EQ and filters,
    /// into the master.
    #[allow(clippy::too_many_arguments)]
    fn stem_tails_with(
        decks: &mut [Deck; DECKS],
        tails: &mut [crate::fx::StemTail; crate::fx::FX_UNITS],
        fx: &[crate::fx::FxUnit; crate::fx::FX_UNITS],
        side: &mut [f32],
        side_dj: &mut [crate::djfilter::DjFilter; DECKS],
        side_left: &mut [usize; DECKS],
        mixbus: &mut [f32],
        sr: u32,
        n: usize,
        bypass: bool,
    ) {
        for d in 0..DECKS {
            let here = |t: &crate::fx::StemTail, u: &crate::fx::FxUnit| t.on && u.channel as usize == d;
            let losing = tails.iter().zip(fx.iter()).any(|(t, u)| here(t, u) && t.losing);
            if losing {
                side_left[d] = sr as usize / 5; // (the filters ring a little longer)
            } else if side_left[d] == 0 && !tails.iter().zip(fx.iter()).any(|(t, u)| here(t, u)) {
                continue;
            }
            side[..2 * n].fill(0.0);
            let (wait, speed) = decks[d].lane_lead();
            for (t, u) in tails.iter_mut().zip(fx.iter()) {
                if t.on && u.channel as usize == d {
                    t.finish(&mut side[..2 * n], n, wait, speed);
                }
            }
            if side_left[d] == 0 {
                continue;
            }
            decks[d].side_eq(&mut side[..2 * n]);
            for x in side[..2 * n].chunks_mut(2 * crate::dsp::EQ_BLOCK) {
                side_dj[d].process(x);
            }
            crate::simd::add(&mut mixbus[..2 * n], &side[..2 * n]);
            side_left[d] = if bypass { 0 } else { side_left[d].saturating_sub(n) };
            if side_left[d] == 0 {
                decks[d].side_settle();
                side_dj[d].settle();
            }
        }
    }

    fn snap_deck(&self, d: usize) -> crate::state::DeckSnap {
        let mut s = self.decks[d].snap();
        s.master = self.master == Some(d);
        s.key_sync = self.key_sync[d];
        s.xf_assign = self.gains.xf_assign[d] as u8;
        s.sync_error_ms = if s.synced { self.lock[d].err * 1000.0 } else { f64::NAN };
        s.fx_path = self.fx_path(d); // [fx]
        s
    }

    /// [fx] Which Beat FX units and colour FX are audible on deck `d` (for the fidelity ledger).
    fn fx_path(&self, d: usize) -> crate::fx::FxPath {
        let mut p = crate::fx::FxPath::default();
        for (u, unit) in self.fx.iter().enumerate() {
            let s = unit.snap();
            let here = s.channel as usize == d
                || s.channel == crate::fx::MASTER
                || (s.channel == crate::fx::CF_A && self.gains.xf_assign[d] == XfSide::A)
                || (s.channel == crate::fx::CF_B && self.gains.xf_assign[d] == XfSide::B);
            if here && s.active && !s.needs_stems {
                p.units[u] = Some((s.kind, s.part, s.channel == crate::fx::MASTER));
            }
        }
        if self.colour[d].active() || self.colour_out[d].active() {
            p.colour = Some(self.colour_kind);
        }
        if self.build[d].sounding() {
            p.build = Some(self.build[d].kind());
        }
        p
    }

    /// External-mixer output: decks skip their EQ/filter (the hardware mixer does them).
    pub fn set_bypass_fx(&mut self, on: bool) {
        for d in self.decks.iter_mut() {
            d.bypass_fx = on;
        }
        if on && self.build_knobs {
            // [L5] External mixer owns the Color FX knobs: release knob-driven builds cleanly.
            self.build_knobs = false;
            for b in self.build.iter_mut().filter(|b| b.value != 0.5) {
                b.release();
                b.set_value(0.5);
            }
        }
        self.lim.iter_mut().for_each(|l| l.reset());
        self.tell_decks_limiter();
    }

    fn publish(&mut self, rendered: usize) {
        self.seq += 1;
        let mut decks: [_; DECKS] = std::array::from_fn(|d| self.snap_deck(d));
        // (The snapshot's positions are the end of this buffer; the device plays its start in `latency`.)
        let lag = self.latency.map(|s| s * self.sr as f64 + rendered as f64);
        self.heard.update(self.frames_total, rendered, lag, self.output_delay(), &mut decks);
        let mut snap = Snapshot {
            decks,
            master: self.master.map(|m| m as i8).unwrap_or(-1),
            crossfader: self.crossfader,
            master_volume: self.master_volume,
            headphone_volume: self.headphone_volume,
            cue_mix: self.cue_mix,
            split: self.split,
            master_cue: self.master_cue,
            headroom_db: self.headroom_db,
            xf_curve: self.xf_curve,
            xf_cut_lag: self.xf_cut_lag,
            xf_reverse: self.xf_reverse,
            xf_disable: self.xf_disable,
            fader_curve: self.fader_curve,
            master_level: self.levels[0],
            cue_level: self.levels[1],
            channel_levels: self.channel_levels,
            channel_clip: std::array::from_fn(|d| self.channel_clip_hold[d] > 0),
            master_clip: self.master_clip_hold > 0,
            seq: self.seq,
            time: self.frames_total as f64 / self.sr as f64,
            load: self.load,
            load_max: self.load_max,
            host_ticks: crate::state::host_ticks(),
            fx: std::array::from_fn(|u| self.fx[u].snap()),
            colour: self.colour_snap(),
            build: crate::fx::BuildSnap {
                kind: self.build[0].kind(),
                knobs: self.build_knobs,
                value: std::array::from_fn(|d| self.build[d].value),
                amount: std::array::from_fn(|d| self.build[d].amount()),
                active: std::array::from_fn(|d| self.build[d].sounding()),
                waiting: std::array::from_fn(|d| self.build[d].waiting()),
                spent: std::array::from_fn(|d| self.build[d].spent()),
            },
            meters: self.meters.snap(),
            knobs: self.knob_snap(),
            sampler: self.sampler.snap(),
            auto_cue: self.auto_cue,
        };
        for d in 0..DECKS {
            if self.decks[d].loaded() && self.decks[d].is_previewing() {
                snap.decks[d].rules_bits = crate::domain::TransportState::Previewing as u8;
            }
        }
        for d in 0..DECKS {
            let mut r = crate::domain::eval_deck(&snap, d);
            if self.decks[d].loaded() && self.decks[d].is_previewing() {
                r.transport = crate::domain::TransportState::Previewing;
            }
            let (bits, blocker) = crate::domain::pack_deck_rules(r);
            snap.decks[d].rules_bits = bits;
            snap.decks[d].master_blocker = blocker;
        }
        self.snap_seq.write(snap);
        self.snap_in.write(snap);
        // [zerocopy] the resolved frame into the UI's shared region: one seqlock attempt for the load
        // metadata (keep the last on overlap), a pure resolve, the hook's fixed-size write. No alloc, no lock.
        if let Some(h) = self.frame_pub.hook() {
            if let Some(m) = self.frame_pub.meta.try_read() {
                self.pub_meta = m;
            }
            h(&crate::frame_pub::resolve(snap, &self.pub_meta, self.sr));
        }
    }
}


/// [perf] FFT bursts for priming key-lock stretchers in one callback (a priming takes 1 to 3): three per
/// 64 frames at 48 kHz, under half the time the callback has, at any size and rate.
pub fn primes_per_callback(frames: usize, sr: u32) -> u32 {
    ((frames as f64 * 3.0 * 48_000.0 / (64.0 * sr.max(1) as f64)).round() as u32).max(1)
}

/// [sync] What the beat phase is measured modulo (follower beats): `beat` (1, or ½ for a half-time
/// match), or a shorter loop's length while one plays. None when a loop isn't a whole multiple of it.
/// Without this a synced roll was "out of phase" on every pass and got thrown out of its own loop.
pub fn sync_modulus(beat: f64, loops: [Option<f64>; 2]) -> Option<f64> {
    let mut w = beat;
    for l in loops.into_iter().flatten() {
        w = w.min(l);
    }
    if !(w > 1e-3) {
        return None;
    }
    let whole = |x: f64| ((x / w) - (x / w).round()).abs() < 0.01 / (x / w).max(1.0) + 1e-3;
    (whole(beat) && loops.into_iter().flatten().all(whole)).then_some(w)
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
    let lead_tempo = if leader.keylock || leader.key_shift != 0.0 { 0.0 } else { 12.0 * leader.rate.max(1e-4).log2() };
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
