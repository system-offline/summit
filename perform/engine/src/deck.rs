//! One deck: transport (CDJ cue, hot cues, loops, jog), tempo (varispeed or keylock), EQ + filter.
//! Everything here runs on the audio thread: no locks, no allocation, no I/O.
#![cfg_attr(not(feature = "keylock"), allow(dead_code))]

use std::sync::Arc;

use crate::command::{AutoCueMode, HotcueAction, JogMode};
use crate::dsp::{eq_gain_in, DjEq, Isolator, Smooth};
use crate::interp::{self, SincTable};
use crate::phases::Phases;
use crate::state::DeckSnap;
use crate::track::Track;
use crate::grid::{Grid, GridMode, GridSet};

/// Frames processed between control updates.
pub const CTRL: usize = 64;
/// Fade used for play/pause/seek so nothing clicks.
const FADE_MS: f32 = 4.0;
/// Jog wheel: ticks per revolution and seconds of audio per revolution at 33⅓ rpm.
pub const JOG_TICKS_PER_REV: f64 = 248.0;
pub const JOG_SECONDS_PER_REV: f64 = 1.8;
const MAX_TEMPO: f64 = 4.0;
/// Fastest platter speed a scratch or backspin can reach (× normal).
pub const MAX_SCRATCH: f64 = 16.0;
/// Burst-aware jog velocity observer and free-spin backspin constants.
/// Window stays ~3x the XDJ-AZ USB MIDI burst interval (~7.2–8.0 ms) to suppress 139 Hz FM ripple,
/// while reversal tau stays snappy (4 ms) for scratching.
const BURST_COALESCE_S: f64 = 0.0015;
const BURST_WINDOW_S: f64 = 0.022;
const BURST_GRACE_S: f64 = 0.012;
const VEL_TAU_STEADY_S: f64 = 0.014;
const VEL_TAU_REV_S: f64 = 0.004;
const VEL_TAU_DECAY_S: f64 = 0.012;
const SCRATCH_VEL_TAU_S: f64 = 0.005;
const POS_CORR_TAU_S: f64 = 0.050;
const BACKSPIN_RELEASE_THRESH: f64 = -0.8;
const BACKSPIN_TICK_GRACE_S: f64 = 0.025;
const BACKSPIN_DECEL_TAU_S: f64 = 0.28;
const BACKSPIN_EXIT_VEL: f64 = -0.15;
const STRETCH_HOLDOFF_S: f64 = 0.015;
const POST_RELEASE_NUDGE_GUARD_S: f64 = 0.035;
/// Crossfade at loop seams and at jumps while playing (varispeed path), instead of a hard splice.
/// Inferred, not measured on the XDJ-AZ: tune against captures (perform/FIDELITY.md).
pub const SEAM_XFADE_MS: f64 = 3.0;
/// Below this speed difference a ramp finishes as a short exponential glide (and keylock may
/// re-engage); above it the vinyl start/brake ramps run at constant acceleration.
const RAMP_SNAP: f64 = 0.05;
/// Time constant of the final glide onto the target speed.
const GLIDE_S: f64 = 0.008;

/// Vinyl-mode platter physics (XDJ-AZ / CDJ "VINYL SPEED ADJ"). Each time is how long the platter
/// takes to go between 0 and 1× (constant acceleration, so a backspin released at −3× takes 4× the
/// release time to come back up to +1×). 0 = instant (CDJ behaviour).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Vinyl {
    /// Touching the platter top while it turns: time to stop under the hand.
    pub touch: f64,
    /// Letting go: time to get back up to speed (also the backspin return).
    pub release: f64,
    /// PLAY/PAUSE to pause: time to brake to a stop.
    pub brake: f64,
    /// PLAY from stopped: time to reach speed.
    pub start: f64,
}

impl Vinyl {
    /// Instant everything: the pre-fidelity behaviour (and the CDJ with VINYL SPEED ADJ at minimum).
    pub const INSTANT: Vinyl = Vinyl { touch: 0.0, release: 0.0, brake: 0.0, start: 0.0 };
}

impl Vinyl {
    /// The XDJ-AZ's Vinyl Speed Adjust (manual p.75/132): METHOD Touch (default) / Touch&Release /
    /// Release, TIME 1–5 (default 3). "Touch" sets how fast playback stops when the jog top or
    /// PLAY/PAUSE is pressed; "Release" how fast normal speed resumes. `time` may be fractional.
    /// The seconds per step are NOT documented: `AZ_VINYL_TIME_S` is a placeholder until the
    /// brake/start captures in perform/FIDELITY.md are run.
    pub fn az(on: bool, method: VinylMethod, time: f64) -> Vinyl {
        if !on {
            return Vinyl::INSTANT;
        }
        let t = time.clamp(1.0, 5.0) - 1.0;
        let i = (t.floor() as usize).min(3);
        let f = t - i as f64;
        let secs = AZ_VINYL_TIME_S[i] + (AZ_VINYL_TIME_S[i + 1] - AZ_VINYL_TIME_S[i]) * f;
        let (touch, release) = match method {
            VinylMethod::Touch => (secs, 0.0),
            VinylMethod::Release => (0.0, secs),
            VinylMethod::TouchRelease => (secs, secs),
        };
        Vinyl { touch, release, brake: touch, start: release }
    }
}

/// TUNABLE, unmeasured: seconds from 1× to a stop (or back) for AZ Vinyl Speed Adjust Time 1..5.
pub const AZ_VINYL_TIME_S: [f64; 5] = [0.2, 0.4, 0.7, 1.1, 1.6];
/// Vinyl Speed Adjust is off until switched on (AZ: VINYL SPEED ADJUST button): instant, as a CDJ.
pub const VINYL_DEFAULT: Vinyl = Vinyl::INSTANT;

pub use crate::command::VinylMethod;

impl Default for Vinyl {
    fn default() -> Self {
        VINYL_DEFAULT
    }
}
const NO_CUE: f64 = f64::NAN;
/// [sync] Keylock transient bias, seconds of source per unit of (tempo − 1), default preset
/// (block 120 ms, interval 30 ms): measured 9 ms (tests/sync_dynamic.rs).
pub const STRETCH_BIAS_S: f64 = 0.009;
/// Memory cues per deck.
pub const MEMORY_CUES: usize = 32;

/// Which loop boundary is currently being trimmed with the jog wheel (CDJ LOOP IN/OUT ADJUST).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopAdjust {
    In,
    Out,
}

#[cfg(feature = "keylock")]
type Stretcher = signalsmith_stretch::Stretch;

/// Write-side motor state owned by [`Deck`]. Mode-local hot-cue gate metadata lives inside
/// [`DeckMotor::HotcueGate`] so leaving the gate cannot leak its pad index or return position.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum DeckMotor {
    #[default]
    Stopped,
    Playing,
    CuePreview,
    HotcueGate { index: usize, origin: f64 },
}

/// Write-side platter motion state owned by [`Deck`]. Mode-local timers (`time_s`, `ttl_frames`)
/// live inside the variant that owns them so leaving a mode clears stale ramps and stutters by
/// construction.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum PlatterMotion {
    #[default]
    Motor,
    Ramp { time_s: f64 },
    Scratch,
    Backspin,
    Stutter { ttl_frames: f64 },
}

impl PlatterMotion {
    #[inline]
    fn ramp_or_motor(time_s: f64) -> Self {
        if time_s > 0.0 {
            Self::Ramp { time_s }
        } else {
            Self::Motor
        }
    }

    #[inline]
    fn ramp_time(self) -> f64 {
        match self {
            Self::Ramp { time_s } => time_s,
            _ => 0.0,
        }
    }

    #[inline]
    fn stutter_ttl(self) -> f64 {
        match self {
            Self::Stutter { ttl_frames } => ttl_frames,
            _ => 0.0,
        }
    }
}

pub struct Deck {
    sr: f64,
    pub track: Option<Arc<Track>>,
    /// Automatic gain for the next track, this track's (dB), the trim, and both as a gain.
    pub auto_gain: bool,
    /// The master limiter is in the path and on: the next track may take its `gain_over_db` too.
    /// (Read at load only: a playing track's level never changes.)
    pub limiter_behind: bool,
    auto_db: f64,
    /// The part of `auto_db` that pushes the track's peaks past the ceiling, for the master limiter (dB).
    lean_db: f64,
    trim_db: f64,
    trim_knob: bool,
    gain_s: Smooth,
    pub gen: u64,
    /// Audible position, frames.
    pub pos: f64,

    // transport
    motor: DeckMotor,
    motion: PlatterMotion,
    running: bool,
    fade: f32,
    fade_target: f32,
    fade_step: f32,
    pending_jump: Option<f64>,
    /// Relative move applied at the jump point (keeps phase moves exact while the fade runs).
    pending_shift: f64,
    /// [sync] Output frames still to wait, silent, before the deck starts from where it stands (`hold_for`).
    hold: f64,
    pending_load: Option<(Arc<Track>, u64)>,
    pending_unload: bool,
    pending_resync: bool,
    /// Another track is being decoded for this deck: the one here may play on, but nothing starts it any more.
    leaving: bool,
    /// That track could not be decoded: this one goes as soon as it doesn't play.
    unload_at_rest: bool,
    /// Old tracks waiting to be handed back to a non-real-time thread for dropping.
    pub garbage: [Option<Arc<Track>>; 4],
    /// [sync] The track's static/dynamic grids (`Msg::Grids`), ones waiting for a pending load,
    /// and replaced sets waiting to be freed off the audio thread.
    pub grids: Option<Arc<GridSet>>,
    pub pending_grids: Option<(u64, Arc<GridSet>)>,
    /// Stems that came while their track still waits for the one before to fall silent (their keeper holds them too).
    pub pending_stems: Option<(u64, Arc<crate::stems::StemSet>)>,
    pub grid_garbage: [Option<Arc<GridSet>>; 4],
    /// [sync] Which grid this deck plays, loops, jumps, quantizes and syncs to.
    pub grid_mode: GridMode,
    /// [sync] Driven by the sync loop: the varispeed follows `rate` without the pitch glide (the
    /// loop's rate is already smooth), so the commanded speed is the played speed.
    pub sync_drive: bool,

    // tempo
    pub rate: f64,
    pub range: f64,
    pub keylock: bool,
    pub synced: bool,
    /// A new track came in with SYNC on: its tempo isn't matched yet (`Core::follow_master`).
    pub resync: bool,
    bend: f64,
    scratch_target: f64,
    scratch_vel: f64,
    /// Burst-aware jog velocity observer (fixed-size ring buffer, zero heap allocation).
    jog_bursts: [(u64, f64); 16],
    jog_burst_head: usize,
    jog_burst_len: usize,
    est_vel: f64,
    last_burst_frame: u64,
    has_burst: bool,
    post_release_nudge_guard_s: f64,
    stretch_holdoff_s: f64,
    /// Platter speed actually played (× normal, signed): what the varispeed reads at.
    pub vel: f64,
    /// `vel` at the start of the current control block (per-sample interpolation inside it).
    vel_prev: f64,
    /// Motor speed still in the platter when it was touched, decaying over `vinyl.touch`.
    touch_residual: f64,
    pub vinyl: Vinyl,
    pub reverse: bool,
    /// Old Hermite path (A/B renders only; see `Core::set_legacy_resampler`).
    pub legacy_interp: bool,
    // resampler
    sinc: Arc<SincTable>,
    taps: Vec<f32>,
    /// [perf] The reader under a key shift.
    pub key_rd: Phases,
    /// Crossfade from an old read position after a seam (loop wrap / jump): frames left, length.
    xf_pos: f64,
    xf_left: usize,
    xf_total: usize,
    xf_len: usize,
    /// A loop's end passed during a splice: how far past it the way back is still open (frames).
    wrap_late: f64,

    // cues and loops (frames)
    pub cue_point: f64,
    pub hotcues: [f64; 8],
    /// Hot Cue Gate playback while paused (rekordbox Performance mode).
    pub hotcue_gate: bool,
    /// Quantized hot cue jump scheduled for the next grid boundary: `(fire_at_frame, target_frame)`.
    quant_hotcue: Option<(f64, f64)>,
    /// Auto-Cue mode on track load (FirstAudio / FirstBeat / Off).
    pub auto_cue: AutoCueMode,
    auto_cue_applied: bool,
    /// CDJ-mode paused jog frame-stutter audition (~13.3 ms = 1/75 s CD frame).
    stutter_anchor: f64,
    stutter_phase: f64,
    stutter_old_pos: f64,
    stutter_xf_left: usize,
    stutter_xf_len: usize,
    stutter_active: bool,
    stutter_count: u64,
    pub loop_: Option<(f64, f64)>,
    pub loop_beats: f64,
    /// Manual loop: in point set by LOOP IN, waiting for LOOP OUT.
    loop_in_mark: Option<f64>,
    /// Loop In / Out Adjust mode: jog wheel trims the selected loop boundary.
    pub loop_adjust: Option<LoopAdjust>,
    /// Last loop (for RELOOP after exit).
    last_loop: Option<(f64, f64, f64)>,
    /// Beats asked for when the loop had to be made shorter to fit before the end of the track (0 = it fits).
    loop_asked: f64,
    /// Active Loop: saved loop `(start, end, beats)` that auto-engages when playhead enters it.
    pub active_loop: Option<(f64, f64, f64)>,
    active_loop_armed: bool,
    pub quantize: bool,
    /// Memory cues (frames), sorted, `memory_n` used.
    pub memory: [f64; MEMORY_CUES],
    pub memory_n: usize,
    /// Slip mode and its shadow playhead (frames): where the song would be by now without the slip action going on.
    ///
    /// A slip action is something done to a deck that PLAYS with slip on: a hand on the platter, reverse, a loop started
    /// then, a pause. Only those keep the shadow (`slip_active`). A loop that was there before, or was set on a stopped
    /// deck, is part of the song: the shadow goes round in it. A place the DJ asks for (CUE, hot cue, call, search,
    /// waveform) moves the song itself (`go_to`), so nothing slips back from there.
    pub slip: bool,
    pub slip_pos: Option<f64>,
    /// The loop running is a slip action.
    slip_loop: bool,
    /// Hot cue held while playing in slip mode (snaps back on release).
    slip_hotcue: Option<usize>,
    /// [ctlview] Slip was turned on by SLIP REVERSE alone: off again once it has returned.
    slip_borrowed: bool,
    /// Track key (0..11 major on C..B, 12..23 minor, −1 unknown) and the key shift in semitones.
    pub key: i8,
    pub key_shift: f64,
    #[cfg(feature = "keylock")]
    applied_shift: f64,
    /// External-mixer output: skip this deck's EQ/filter (the hardware mixer does them).
    pub bypass_fx: bool,

    // mixer-facing params (targets) and their smoothers
    pub volume: f64,
    pub fader_curve: crate::command::FaderCurve,
    pub eq: [f64; 3],
    pub filter: f64,
    pub pfl: bool,
    eq_s: [Smooth; 3],
    /// The EQ knobs cut a whole band completely (isolator); off: a DJ EQ (low shelf, mid bell, high shelf, down to
    /// −26 dB).
    pub isolator: bool,
    /// 0 = EQ bypassed (all knobs flat: bit-exact input), 1 = EQ path. Crossfaded.
    eq_mix: Smooth,
    /// The same EQ and filter again, for a stem effect's tail that the fader no longer carries (`fx::stem_tail`).
    side: SideEq,
    iso: Isolator,
    /// [r41] EQ mode's filters, and which of the two is heard: 1 = the isolator, 0 = the DJ EQ. Crossfaded over a
    /// switch (both run for that long; otherwise only the one in use, the other at rest with its state cleared).
    djeq: DjEq,
    mode_mix: Smooth,
    dj: crate::djfilter::DjFilter,

    // keylock
    #[cfg(feature = "keylock")]
    stretch: Option<Stretcher>,
    using_stretch: bool,
    stretch_hyst: crate::dsp_safety::StretchHysteresis,
    read_head: f64,
    stretch_frac: f64,
    in_buf: Vec<f32>,
    in_lat: f64,
    out_lat: f64,
    /// [sync] (output frames, input frames) per stretcher call, newest last (ring): the audible
    /// position is the read head minus the input consumed over the last `out_lat` output frames.
    lat_hist: Vec<(u32, f32, f32)>,
    /// [sound] Key shift: the track is read `shift_step` times faster (2^(semitones/12), band-limited) and the
    /// stretcher only corrects the tempo, by tempo / shift_step. (Its own spectral shift left bass notes tens
    /// of cents off: tests/keylock_quality.rs.) 1 = no shift: whole frames, as before.
    shift_step: f64,
    /// The step being read with now: glides to `shift_step` over some 10 ms when the key changes while playing.
    shift_cur: f64,
    /// The step each of the stretcher's recent input frames was read with (a ring, `step_w` = frames written).
    /// The stretcher works `in_lat` of its frames behind its input: its ratio is tempo / the step of the frames
    /// THERE, so a key change slows or hurries nothing while the old frames are still in it.
    step_ring: Vec<f32>,
    step_w: usize,
    /// [perf] Key shift: the stretcher's next input, read ahead of time (`stretch_ahead_shifted`) so that its block
    /// can be worked on over several callbacks as without a shift; `render_stretch` then takes these frames
    /// instead of reading them again. Frames `pre_at..pre_n` are those from the read head on; `pre_h` is where the
    /// next is read. With stems each is kept as the four sources' sums (`pre_raw`, `pre_norm`) and mixed when it is
    /// taken, with the stem levels as they are then: a moving stem fader costs no second read. (`pre_buf`: the mix
    /// as guessed for the stretcher. `pre_kind`: 0 the plain track, 1 sums, 2 read it again.)
    pre_buf: Vec<f32>,
    pre_raw: Vec<[[f32; 2]; 4]>,
    pre_norm: Vec<f32>,
    pre_kind: Vec<u8>,
    pre_at: usize,
    pre_n: usize,
    pre_h: f64,
    pre_step: f64,
    /// Calls still in `lat_hist` that were read with a step other than 1.
    lat_shifted: usize,
    lat_head: usize,
    lat_n: usize,
    /// Tempo the stretcher was primed at (fills the history before it has `out_lat` frames).
    lat_tempo: f64,
    /// The step the frames before `lat_hist` begins were read with (primed with).
    lat_step: f64,
    /// Test/A-B only: the old steady-tempo latency formula.
    pub legacy_latency: bool,
    /// [sound] Behind the stretcher: takes back the peaks it grows on a limited master (`peakshave`). Its delay
    /// is part of `out_lat`. `keylock_peak` off (A/B, tests): the same delay, nothing else.
    peak: crate::peakshave::PeakShave,
    pub keylock_peak: bool,
    /// Tests only: this ceiling instead of the track's (0 = the track's).
    pub keylock_ceiling: f32,
    /// A/B and tests only: the key shift done by the stretcher itself, as before (set before the key is).
    pub legacy_key_shift: bool,
    /// A/B and tests only: off = under a key shift nothing is read ahead (the sound is the same bit for bit).
    pub key_shift_ahead: bool,
    /// Source frames of transient bias per unit of (tempo − 1) under keylock (0.3 × the
    /// stretcher's 30 ms interval on the default preset; 0 = unmeasured preset).
    stretch_bias: f64,

    /// Stems (vocals/drums/bass/inst mixed at the source; engine/src/stems.rs).
    pub stems: crate::stems::DeckStems,
    /// [fx] Stem lanes for stem FX: per FX unit, the stem part bits it takes from this deck
    /// (0 = none; set by the core every block), and the lane's frames for the current chunk.
    pub lane_mask: [u8; crate::fx::LANES],
    prev_lane_mask: [u8; crate::fx::LANES],
    lane_buf: [Vec<f32>; crate::fx::LANES],
    /// [fx] This deck's number (for the lane callback).
    pub index: usize,
    /// [perf] Engine output frame at the start of the block being rendered (set by the core),
    /// and at the start of the current control chunk.
    pub clock: u64,
    clock_now: u64,
    /// The engine frame after the last chunk rendered.
    clock_end: u64,
    /// [perf] Key-lock stagger: the stretcher's analysis interval (output frames; its FFT burst
    /// comes once per interval), and whether priming moves this deck's bursts to its own slot
    /// (`index` × interval / STRETCH_SLOTS) so decks never burst in the same callback.
    stretch_iv: usize,
    pub stagger: bool,
    stagger_out: Vec<f32>,
    /// [perf] `stretch_ahead`'s input.
    #[cfg(feature = "keylock")]
    ahead_buf: Vec<f32>,
    #[cfg(feature = "keylock")]
    ahead_tempo: f64,
    /// [perf] Engine frame at which the stretcher's next call is due if it runs every chunk
    /// since priming (its burst phase holds only then).
    st_next: u64,
    /// [perf] Stretcher primings this deck may still start in this callback (the core shares one
    /// budget among the decks): priming costs a full FFT burst, and eight decks jumping together
    /// used to do eight of them in one callback.
    pub primes_left: u32,
    pub primes_full: u32,
    /// Loop seams on the key-lock path: the read position the head came from (it plays on under a
    /// short crossfade, as on the varispeed path) and the frames left of it.
    head_xf_pos: f64,
    head_xf_left: usize,
    /// Frames the read head has been taken back by loop seams since it was in line with what is heard.
    head_back: f64,
    /// A jump or a changed loop under key lock: what the stretcher would have played on from the old
    /// place, `tail_left` frames of it still to fade out under the new.
    tail: Vec<f32>,
    tail_new: Vec<f32>,
    tail_left: usize,
    tail_tempo: f64,
    tail_due: bool,
    /// The tail is ready (varispeed's own, when key lock comes on): priming keeps it.
    tail_ready: bool,
    /// Waiting (silent) for its turn to prime.
    prime_wait: bool,
}

/// [fx] Preallocated post-stretcher stem lane for one Beat FX unit (`FX_UNITS` total in `Core`).
/// Separates a target stem cleanly through its own keylock stretcher (when keylock is on) and
/// mirrors the deck's gain, EQ, and filter so Beat FX always run post-stretcher and post-fader.
pub struct StemLane {
    /// Output frames for the current block (interleaved stereo, `2 * MAX_BLOCK`).
    pub buf: Vec<f32>,
    /// True when a deck rendered separated stem audio into `buf` this block.
    pub active: bool,
    /// Deck index that filled `buf` this block.
    pub deck: usize,
    #[cfg(feature = "keylock")]
    stretch: Option<Stretcher>,
    peak: crate::peakshave::PeakShave,
    synced_deck: Option<usize>,
    synced_mask: u8,
    synced_st_next: u64,
    synced_shift: f64,
    // Mirror of the deck's EQ (isolator or DJ EQ) and filter so the separated stem matches the rest of the channel.
    iso: Isolator,
    djeq: DjEq,
    mode_mix: Smooth,
    dj: crate::djfilter::DjFilter,
    isolator: bool,
    eq_s: [Smooth; 3],
    eq_mix: Smooth,
    fx_deck: Option<usize>,
    tail: Vec<f32>,
    tail_left: usize,
    prev2: [f32; 2],
    prev1: [f32; 2],
}

impl StemLane {
    pub fn new(sample_rate: u32) -> StemLane {
        let sr = sample_rate as f32;
        let tail_len = 2 * (((SEAM_XFADE_MS * 0.001 * sample_rate as f64) as usize).max(1) + CTRL);
        #[cfg(feature = "keylock")]
        let stretch = {
            #[cfg(target_os = "android")]
            let mut s = Stretcher::preset_cheaper(2, sample_rate);
            #[cfg(not(target_os = "android"))]
            let mut s = Stretcher::preset_default(2, sample_rate);
            let warm = vec![0f32; 2 * 16384];
            s.seek(&warm[..], 1.0);
            let mut o = vec![0f32; 2 * 256];
            s.process(&warm[..2 * 256], &mut o[..]);
            s.reset();
            Some(s)
        };
        StemLane {
            buf: vec![0.0; 2 * crate::core::MAX_BLOCK],
            active: false,
            deck: 0,
            #[cfg(feature = "keylock")]
            stretch,
            peak: crate::peakshave::PeakShave::new(sample_rate),
            synced_deck: None,
            synced_mask: 0,
            synced_st_next: PRIME_DUE,
            synced_shift: 0.0,
            iso: {
                let mut iso = Isolator::new(sr);
                iso.set_low(crate::dsp::ISO_LOW_HZ, sr);
                iso
            },
            djeq: DjEq::new(sr),
            mode_mix: Smooth::new(1.0, sr, 30.0),
            dj: crate::djfilter::DjFilter::new(sr),
            isolator: true,
            eq_s: [Smooth::new(1.0, sr, 8.0); 3],
            eq_mix: Smooth::new(0.0, sr, 10.0),
            fx_deck: None,
            tail: vec![0.0; tail_len],
            tail_left: 0,
            prev2: [0.0; 2],
            prev1: [0.0; 2],
        }
    }

    pub fn set_filter_shape(&mut self, s: crate::djfilter::Shape) {
        self.dj.set_shape(s);
    }

    pub fn set_filter_character(&mut self, c: crate::djfilter::Character) {
        self.dj.set_character(c);
    }

    /// Apply deck `d`'s EQ and filter to `self.buf[2*offset..2*(offset+m)]` (`m <= CTRL` frames) on this stem lane.
    fn apply_deck_fx(&mut self, deck_idx: usize, offset: usize, m: usize, isolator: bool, eq: &[f64; 3], filter: f64) {
        if self.fx_deck != Some(deck_idx) {
            self.fx_deck = Some(deck_idx);
            self.iso.reset();
            self.djeq.reset();
            self.dj.settle();
            self.isolator = isolator;
            let mm = if isolator { 1.0 } else { 0.0 };
            self.mode_mix.value = mm;
            self.mode_mix.target = mm;
            for b in 0..3 {
                let g = eq_gain_in(eq[b], isolator);
                self.eq_s[b].value = g;
                self.eq_s[b].target = g;
            }
            let flat = eq.iter().all(|&v| v == 0.5);
            let mv = if flat { 0.0 } else { 1.0 };
            self.eq_mix.value = mv;
            self.eq_mix.target = mv;
            self.dj.set_knob(filter);
            self.dj.settle();
        } else {
            if self.isolator != isolator {
                self.isolator = isolator;
                self.mode_mix.set(if isolator { 1.0 } else { 0.0 });
            }
            for b in 0..3 {
                self.eq_s[b].set(eq_gain_in(eq[b], isolator));
            }
            let flat = eq.iter().all(|&v| v == 0.5);
            self.eq_mix.set(if flat { 0.0 } else { 1.0 });
            self.dj.set_knob(filter);
        }
        let chunk = &mut self.buf[2 * offset..2 * (offset + m)];
        let quiet = self.eq_s.iter().all(|s| s.settled())
            && self.eq_mix.settled()
            && self.mode_mix.settled()
            && (self.eq_mix.value == 0.0 || chunk.iter().all(|&x| x == 0.0))
            && self.iso.settle_quiet()
            && self.djeq.settle_quiet();
        if !quiet {
            use crate::dsp::EQ_BLOCK;
            let mut eq_arr = [[0f32; 4]; EQ_BLOCK];
            let [gl, gm, gh] = &mut self.eq_s;
            Smooth::fill4([gl, gm, gh, &mut self.eq_mix], &mut eq_arr[..m]);
            if !self.mode_mix.settled() {
                let mut other = [0f32; 2 * EQ_BLOCK];
                let other = &mut other[..2 * m];
                other.copy_from_slice(chunk);
                crate::dsp::isolator_eq(&mut self.iso, chunk, &eq_arr);
                crate::dsp::dj_eq(&mut self.djeq, other, &eq_arr);
                for (fr, o) in chunk.chunks_exact_mut(2).zip(other.chunks_exact(2)) {
                    let w = self.mode_mix.next();
                    fr[0] = o[0] + (fr[0] - o[0]) * w;
                    fr[1] = o[1] + (fr[1] - o[1]) * w;
                }
                if self.mode_mix.settled() {
                    if self.mode_mix.value == 1.0 {
                        self.djeq.reset();
                    } else {
                        self.iso.reset();
                    }
                }
            } else if self.mode_mix.value == 1.0 {
                crate::dsp::isolator_eq(&mut self.iso, chunk, &eq_arr);
            } else {
                crate::dsp::dj_eq(&mut self.djeq, chunk, &eq_arr);
            }
        }
        self.dj.process(chunk);
    }
}

/// [perf] `st_next` of a stretcher that must be primed before it plays.
const PRIME_DUE: u64 = u64::MAX;
/// Overlap assumed before a primed stretcher's first block, and how far into that block it starts:
/// together they give the first milliseconds after a jump their full level (tests/keylock_moves.rs).
const PRIME_WEIGHT: f32 = 0.002;
const PRIME_LEAD_S: f64 = 0.010;
/// [perf] Room for the stretcher's input read ahead under a key shift (frames).
const PRE_FRAMES: usize = 8192;
/// Most input the stretcher is told ahead in one go.
#[cfg(feature = "keylock")]
const AHEAD_FRAMES: usize = 2048;

/// Raised-cosine fade-in, `x` in 0..1.
#[inline]
fn fade_in(x: f32) -> f32 {
    0.5 - 0.5 * (std::f32::consts::PI * x).cos()
}

/// The source frame a deck in the loop `lp` reads at `v`, a position that runs on past the loop's
/// end, with the seam's crossfade (`xl` frames).
fn looped_frame(mix: &[f32], frames: usize, set: Option<&crate::stems::StemSet>, co: &[f32; 4], v: f64, lp: (f64, f64), xl: f64) -> [f32; 2] {
    let at = |p: f64| {
        let i = p as usize;
        match set {
            _ if i >= frames => [0.0, 0.0],
            Some(s) => crate::stems::frame(mix, s, co, i),
            None => [mix[2 * i], mix[2 * i + 1]],
        }
    };
    let (s, e) = lp;
    if v < e {
        return at(v);
    }
    let over = (v - e).rem_euclid(e - s);
    let y = at(s + over);
    if over >= xl {
        return y;
    }
    let (old, g) = (at(e + over), fade_in((over / xl) as f32));
    [old[0] + (y[0] - old[0]) * g, old[1] + (y[1] - old[1]) * g]
}

/// [sound] How many times faster the track is read for a key shift of `semitones`.
fn shift_step(semitones: f64) -> f64 {
    if semitones == 0.0 { 1.0 } else { 2f64.powf(semitones / 12.0) }
}

/// The stem mix (or the plain track) at fractional frame `p`, band-limited for reading `step` times faster.
#[allow(clippy::too_many_arguments)]
#[inline]
fn read_at(key: &mut Phases, mix: &[f32], frames: usize, set: Option<&crate::stems::StemSet>, co: &[f32; 4], p: f64, step: f64) -> [f32; 2] {
    match set {
        Some(s) => key.read_stems(mix, s, co, frames, p, step),
        None => key.read(mix, frames, p, step),
    }
}

/// `looped_frame` between frames (`xl` in source frames).
#[allow(clippy::too_many_arguments)]
fn looped_read(key: &mut Phases, mix: &[f32], frames: usize, set: Option<&crate::stems::StemSet>, co: &[f32; 4], v: f64, lp: (f64, f64), xl: f64, step: f64) -> [f32; 2] {
    let (s, e) = lp;
    if v < e {
        return read_at(key, mix, frames, set, co, v, step);
    }
    let over = (v - e).rem_euclid(e - s);
    let y = read_at(key, mix, frames, set, co, s + over, step);
    if over >= xl {
        return y;
    }
    let (old, g) = (read_at(key, mix, frames, set, co, e + over, step), fade_in((over / xl) as f32));
    [old[0] + (y[0] - old[0]) * g, old[1] + (y[1] - old[1]) * g]
}

/// [perf] Key-lock burst slots per stretcher interval (30 ms at 48 kHz → 180 frames apart, more
/// than a 128-frame callback, so at most one deck's FFT burst per callback).
pub const STRETCH_SLOTS: usize = 8;


impl Deck {
    pub fn new(sample_rate: u32) -> Deck {
        let sr = sample_rate as f32;
        #[cfg(feature = "keylock")]
        let (stretch, in_lat, out_lat) = {
            #[cfg(target_os = "android")]
            let mut s = Stretcher::preset_cheaper(2, sample_rate);
            #[cfg(not(target_os = "android"))]
            let mut s = Stretcher::preset_default(2, sample_rate);
            // Warm up once here so the internal scratch vectors reach full capacity off the audio thread.
            let warm = vec![0f32; 2 * 16384];
            s.seek(&warm[..], 1.0);
            let mut o = vec![0f32; 2 * 256];
            s.process(&warm[..2 * 256], &mut o[..]);
            s.reset();
            // (The peak stage behind it delays by 1.5 ms: one latency for the deck to read ahead by.)
            let (il, ol) = (s.input_latency() as f64, s.output_latency() as f64 + crate::peakshave::PeakShave::new(sample_rate).delay() as f64);
            (Some(s), il, ol)
        };
        #[cfg(not(feature = "keylock"))]
        let (in_lat, out_lat) = (0.0, 0.0);
        Deck {
            sr: sample_rate as f64,
            track: None,
            auto_gain: true,
            limiter_behind: false,
            auto_db: 0.0,
            lean_db: 0.0,
            trim_db: 0.0,
            trim_knob: false,
            gain_s: Smooth::new(1.0, sr, 8.0),
            gen: 0,
            pos: 0.0,
            motor: DeckMotor::Stopped,
            motion: PlatterMotion::Motor,
            running: false,
            fade: 0.0,
            fade_target: 0.0,
            fade_step: 1.0 / (FADE_MS * 0.001 * sr),
            pending_jump: None,
            pending_shift: 0.0,
            hold: 0.0,
            pending_load: None,
            pending_unload: false,
            pending_resync: false,
            leaving: false,
            unload_at_rest: false,
            garbage: [None, None, None, None],
            grids: None,
            pending_grids: None,
            pending_stems: None,
            grid_garbage: [None, None, None, None],
            grid_mode: GridMode::Static,
            sync_drive: false,
            rate: 1.0,
            range: 0.06,
            keylock: false,
            synced: false,
            resync: false,
            bend: 0.0,
            scratch_target: 0.0,
            scratch_vel: 0.0,
            jog_bursts: [(0, 0.0); 16],
            jog_burst_head: 0,
            jog_burst_len: 0,
            est_vel: 0.0,
            last_burst_frame: 0,
            has_burst: false,
            post_release_nudge_guard_s: 0.0,
            stretch_holdoff_s: 0.0,
            vel: 0.0,
            vel_prev: 0.0,
            touch_residual: 0.0,
            vinyl: Vinyl::default(),
            reverse: false,
            legacy_interp: false,
            hotcue_gate: false,
            quant_hotcue: None,
            auto_cue: AutoCueMode::Off,
            auto_cue_applied: false,
            stutter_anchor: 0.0,
            stutter_phase: 0.0,
            stutter_old_pos: 0.0,
            stutter_xf_left: 0,
            stutter_xf_len: ((0.002 * sample_rate as f64) as usize).max(1),
            stutter_active: false,
            stutter_count: 0,
            loop_in_mark: None,
            loop_adjust: None,
            last_loop: None,
            loop_asked: 0.0,
            active_loop: None,
            active_loop_armed: false,
            quantize: false,
            key: -1,
            key_shift: 0.0,
            #[cfg(feature = "keylock")]
            applied_shift: 0.0,
            bypass_fx: false,
            sinc: SincTable::get(),
            taps: vec![0f32; interp::MAX_TAPS + 4],
            key_rd: Phases::new(),
            xf_pos: 0.0,
            xf_left: 0,
            xf_total: 0,
            wrap_late: 0.0,
            xf_len: ((SEAM_XFADE_MS * 0.001 * sample_rate as f64) as usize).max(1),
            cue_point: 0.0,
            hotcues: [NO_CUE; 8],
            loop_: None,
            loop_beats: 0.0,
            memory: [NO_CUE; MEMORY_CUES],
            memory_n: 0,
            slip: false,
            slip_pos: None,
            slip_loop: false,
            slip_hotcue: None,
            slip_borrowed: false,
            volume: 1.0,
            fader_curve: crate::command::FaderCurve::Smooth,
            eq: [0.5; 3],
            filter: 0.5,
            pfl: false,
            eq_s: [Smooth::new(1.0, sr, 8.0); 3],
            isolator: true,
            eq_mix: Smooth::new(0.0, sr, 10.0),
            side: SideEq { iso: Isolator::new(sr), dj: crate::djfilter::DjFilter::new(sr), was: [1.0, 1.0, 1.0, 0.0] },
            iso: {
                let mut iso = Isolator::new(sr);
                iso.set_low(crate::dsp::ISO_LOW_HZ, sr); // (the deck's isolator; EQ mode has its own filters)
                iso
            },
            djeq: DjEq::new(sr),
            mode_mix: Smooth::new(1.0, sr, 30.0), // (the mixer starts in isolator mode)
            dj: crate::djfilter::DjFilter::new(sr),
            #[cfg(feature = "keylock")]
            stretch,
            using_stretch: false,
            stretch_hyst: crate::dsp_safety::StretchHysteresis::default(),
            read_head: 0.0,
            stretch_frac: 0.0,
            in_buf: vec![0f32; 2 * (CTRL * 2 * MAX_TEMPO as usize + 8)], // (a key shift of −12 reads twice the frames)
            in_lat,
            out_lat,
            lat_hist: vec![(0, 0.0, 0.0); 512],
            shift_step: 1.0,
            shift_cur: 1.0,
            pre_buf: vec![0f32; 2 * PRE_FRAMES],
            pre_raw: vec![[[0f32; 2]; 4]; PRE_FRAMES],
            pre_norm: vec![0f32; PRE_FRAMES],
            pre_kind: vec![0u8; PRE_FRAMES],
            pre_at: 0,
            pre_n: 0,
            pre_h: 0.0,
            pre_step: 1.0,
            step_ring: vec![1.0; (in_lat as usize + 8 * CTRL * MAX_TEMPO as usize).next_power_of_two()],
            step_w: 0,
            lat_shifted: 0,
            lat_head: 0,
            lat_n: 0,
            lat_tempo: 1.0,
            lat_step: 1.0,
            legacy_latency: false,
            peak: crate::peakshave::PeakShave::new(sample_rate),
            keylock_peak: true,
            keylock_ceiling: 0.0,
            legacy_key_shift: false,
            key_shift_ahead: true,
            stretch_bias: if cfg!(target_os = "android") { 0.0 } else { STRETCH_BIAS_S * sample_rate as f64 },
            stems: crate::stems::DeckStems::new(sample_rate, (3.0 * in_lat) as usize + 128),
            lane_mask: [0; crate::fx::LANES],
            prev_lane_mask: [0; crate::fx::LANES],
            lane_buf: std::array::from_fn(|_| vec![0f32; 2 * (CTRL * 2 * MAX_TEMPO as usize + 8)]),
            index: 0,
            clock: 0,
            clock_now: 0,
            clock_end: 0,
            stretch_iv: {
                // As the stretcher's presets compute it (C++: int(float sampleRate * double)).
                let k = if cfg!(target_os = "android") { 0.04 } else { 0.03 };
                if cfg!(feature = "keylock") { (sample_rate as f32 as f64 * k) as usize } else { 0 }
            },
            stagger: true,
            stagger_out: vec![0f32; 2 * CTRL],
            #[cfg(feature = "keylock")]
            ahead_buf: vec![0f32; 2 * AHEAD_FRAMES],
            #[cfg(feature = "keylock")]
            ahead_tempo: 0.0,
            st_next: 0,
            primes_left: u32::MAX,
            primes_full: u32::MAX,
            head_xf_pos: 0.0,
            head_xf_left: 0,
            head_back: 0.0,
            tail: vec![0f32; 2 * (((SEAM_XFADE_MS * 0.001 * sample_rate as f64) as usize).max(1) + CTRL)],
            tail_new: vec![0f32; 2 * (((SEAM_XFADE_MS * 0.001 * sample_rate as f64) as usize).max(1) + CTRL)],
            tail_left: 0,
            tail_tempo: 1.0,
            tail_due: false,
            tail_ready: false,
            prime_wait: false,
        }
    }

    /// [fx] Stem lanes are being rendered (a unit takes stems from this deck and they're here).
    #[inline]
    pub fn lanes_on(&self) -> bool {
        self.stems.set.is_some() && !self.legacy_interp && self.lane_mask.iter().any(|&m| m != 0)
    }

    /// [fx] Beat clock of this deck for the next block: (beat at the audible position, track
    /// beats per source frame, set tempo × normal). None without a grid.
    pub fn fx_clock(&self) -> Option<(f64, f64, f64)> {
        let g = self.grid()?;
        let p = self.audible();
        Some((g.beat_at(p), 1.0 / g.period_at(p).max(1.0), self.tempo()))
    }

    /// [fx] Track frames per frame of the stem lanes while they are taken before the stretcher (key shift).
    pub fn lane_step(&self) -> f64 {
        if self.using_stretch { self.shift_cur } else { 1.0 }
    }

    /// [build] The grid here is one to time a drop by.
    pub fn grid_trusted(&self) -> bool {
        self.grid().is_some_and(|g| g.confidence >= 0.4 && !g.unsure_at(self.audible()))
    }

    /// [fx] Render with separated stem lanes: each active lane is separated post-varispeed or
    /// post-time-stretcher (its own stretcher in `stem_lanes`), receives the deck's fade, gain,
    /// EQ and filter, and is handed back to `Core` for post-fader / post-crossfader Beat FX.
    pub fn render_lanes(
        &mut self,
        out: &mut [f32],
        n: usize,
        mut stem_lanes: Option<&mut [StemLane; crate::fx::LANES]>,
        colour_filter_override: Option<f64>,
    ) {
        let mut i = 0;
        while i < n {
            let m = CTRL.min(n - i);
            let chunk = &mut out[2 * i..2 * (i + m)];
            self.clock_now = self.clock + i as u64;
            self.control(m);
            let lanes = self.lanes_on() && stem_lanes.is_some();
            let cur_mask = if lanes { self.lane_mask } else { [0; crate::fx::LANES] };
            if self.running {
                if self.stutter_active && !self.is_motor_active() && !self.is_scratching() && !self.in_backspin() {
                    self.render_stutter(chunk, m);
                    if lanes {
                        if let Some(sl) = stem_lanes.as_deref_mut() {
                            for k in 0..crate::fx::LANES {
                                if self.lane_mask[k] != 0 {
                                    if (!sl[k].active || sl[k].deck != self.index) && i > 0 {
                                        sl[k].buf[..2 * i].fill(0.0);
                                    }
                                    sl[k].buf[2 * i..2 * (i + m)].fill(0.0);
                                    sl[k].tail_left = 0;
                                    sl[k].prev2 = [0.0; 2];
                                    sl[k].prev1 = [0.0; 2];
                                    sl[k].active = true;
                                    sl[k].deck = self.index;
                                }
                            }
                        }
                    }
                    self.apply_fade(chunk, m, i, false, None);
                } else if self.using_stretch {
                    // If stem lanes changed (or a lane stretcher isn't synced to this deck/mask/clock),
                    // re-prime stretchers together with a click-free 3 ms tail crossfade.
                    let lane_unsynced = lanes
                        && stem_lanes.as_ref().is_some_and(|sl| {
                            (0..crate::fx::LANES).any(|k| {
                                cur_mask[k] != 0
                                    && (sl[k].synced_deck != Some(self.index)
                                        || sl[k].synced_mask != cur_mask[k]
                                        || sl[k].synced_st_next != self.clock_now)
                            })
                        });
                    if self.prev_lane_mask != cur_mask || lane_unsynced {
                        if self.st_next == self.clock_now {
                            self.tail_due = true;
                        }
                        self.st_next = PRIME_DUE;
                    }
                    self.render_stretch(chunk, m, i, lanes, cur_mask, stem_lanes.as_deref_mut());
                    if self.prime_wait {
                        self.fade = 0.0; // (silent chunk: fade in from the first one with sound)
                    } else {
                        self.apply_fade(chunk, m, i, lanes, stem_lanes.as_deref_mut());
                    }
                } else {
                    self.render_vari(chunk, m, lanes);
                    if lanes {
                        if let Some(sl) = stem_lanes.as_deref_mut() {
                            for k in 0..crate::fx::LANES {
                                if self.lane_mask[k] != 0 {
                                    if (!sl[k].active || sl[k].deck != self.index) && i > 0 {
                                        sl[k].buf[..2 * i].fill(0.0);
                                    }
                                    sl[k].buf[2 * i..2 * (i + m)].copy_from_slice(&self.lane_buf[k][..2 * m]);
                                    sl[k].tail_left = 0;
                                    sl[k].active = true;
                                    sl[k].deck = self.index;
                                }
                            }
                        }
                    }
                    if self.tail_left > 0 && !lanes {
                        self.mix_tail(chunk, m);
                    }
                    self.apply_fade(chunk, m, i, lanes, stem_lanes.as_deref_mut());
                }
            } else {
                chunk.fill(0.0);
                self.stems.settle(); // silent: stem gains jump to their targets
                if lanes {
                    if let Some(sl) = stem_lanes.as_deref_mut() {
                        for k in 0..crate::fx::LANES {
                            if self.lane_mask[k] != 0 {
                                if (!sl[k].active || sl[k].deck != self.index) && i > 0 {
                                    sl[k].buf[..2 * i].fill(0.0);
                                }
                                sl[k].buf[2 * i..2 * (i + m)].fill(0.0);
                                sl[k].tail_left = 0;
                                sl[k].prev2 = [0.0; 2];
                                sl[k].prev1 = [0.0; 2];
                                sl[k].active = true;
                                sl[k].deck = self.index;
                            }
                        }
                    }
                }
            }
            // If stems detached mid-block (e.g. a new track finished fading in during a large block),
            // zero the remainder of any lane already active on this deck so stale samples never leak.
            if !lanes {
                if let Some(sl) = stem_lanes.as_deref_mut() {
                    for k in 0..crate::fx::LANES {
                        if sl[k].active && sl[k].deck == self.index {
                            sl[k].buf[2 * i..2 * (i + m)].fill(0.0);
                            sl[k].tail_left = 0;
                            sl[k].prev2 = [0.0; 2];
                            sl[k].prev1 = [0.0; 2];
                        }
                    }
                }
            }
            // Automatic gain and trim (same per-sample ramp on both rest and active stem lanes).
            if self.gain_s.settled() {
                let g = self.gain_s.value;
                if g != 1.0 {
                    chunk.iter_mut().for_each(|x| *x *= g);
                    if lanes {
                        if let Some(sl) = stem_lanes.as_deref_mut() {
                            for k in 0..crate::fx::LANES {
                                if self.lane_mask[k] != 0 {
                                    sl[k].buf[2 * i..2 * (i + m)].iter_mut().for_each(|x| *x *= g);
                                }
                            }
                        }
                    }
                }
            } else {
                let mut gains = [0f32; CTRL];
                for f in 0..m {
                    let g = self.gain_s.next();
                    gains[f] = g;
                    chunk[2 * f] *= g;
                    chunk[2 * f + 1] *= g;
                }
                if lanes {
                    if let Some(sl) = stem_lanes.as_deref_mut() {
                        for k in 0..crate::fx::LANES {
                            if self.lane_mask[k] != 0 {
                                let dst = &mut sl[k].buf[2 * i..2 * (i + m)];
                                for f in 0..m {
                                    dst[2 * f] *= gains[f];
                                    dst[2 * f + 1] *= gains[f];
                                }
                            }
                        }
                    }
                }
            }
            if !self.bypass_fx {
                self.fx(chunk, m);
                if let Some(sl) = stem_lanes.as_deref_mut() {
                    let flt = colour_filter_override.unwrap_or(self.filter);
                    for k in 0..crate::fx::LANES {
                        if (lanes && self.lane_mask[k] != 0) || (sl[k].active && sl[k].deck == self.index) {
                            sl[k].apply_deck_fx(
                                self.index,
                                i,
                                m,
                                self.isolator,
                                &self.eq,
                                flt,
                            );
                        }
                    }
                }
            }
            if !self.prime_wait {
                self.prev_lane_mask = cur_mask;
            }
            i += m;
            self.clock_end = self.clock_now + m as u64;
        }
    }

    /// The effect in lane `k` works on this deck's stems now.
    pub fn has_lane(&self, k: usize) -> bool {
        self.lane_mask[k] != 0 && self.lanes_on()
    }

    /// Gain on the track, dB: automatic plus trim.
    pub fn gain_db(&self) -> f64 {
        self.auto_db + self.trim_db
    }
    /// The trim part of it.
    pub fn trim_db(&self) -> f64 {
        self.trim_db
    }
    /// `knob`: set by a controller's own knob, which stays where it is when the next track comes; a trim
    /// from the screen was for this track only.
    pub fn set_trim(&mut self, db: f64, knob: bool) {
        self.trim_db = if !db.is_finite() && db.is_sign_negative() || db <= crate::dsp::TRIM_MUTE_DB {
            crate::dsp::TRIM_MUTE_DB
        } else {
            db.clamp(crate::dsp::TRIM_MUTE_DB, 12.0)
        };
        self.trim_knob = knob;
        self.gain_s.set(crate::dsp::trim_gain(self.auto_db, self.trim_db));
    }

    pub fn loaded(&self) -> bool {
        self.track.is_some()
    }
    pub fn length(&self) -> f64 {
        self.frames()
    }
    fn frames(&self) -> f64 {
        self.track.as_ref().map(|t| t.frames as f64).unwrap_or(0.0)
    }
    /// Representative tempo of the selected grid (None: the track has no grid).
    pub fn bpm(&self) -> Option<f64> {
        self.grid().map(|g| g.bpm)
    }
    /// [sync] The selected grid: the deck's mode from the track's grid set, else the constant
    /// grid estimated at load.
    pub fn grid(&self) -> Option<&Grid> {
        if self.track.is_none() {
            return None;
        }
        if let Some(g) = self.grids.as_ref().and_then(|s| s.get(self.grid_mode)) {
            return Some(g);
        }
        self.track.as_ref().and_then(|t| t.grid.as_ref())
    }
    /// The track has a dynamic grid to switch to.
    pub fn has_dynamic(&self) -> bool {
        self.track.is_some() && self.grids.as_ref().is_some_and(|s| s.dynamic.as_ref().is_some_and(|g| g.dynamic))
    }
    /// Frame `beats` (±) of the selected grid away from `p`; 120 BPM without a grid.
    fn beats_from(&self, p: f64, beats: f64) -> f64 {
        match self.grid() {
            Some(g) => g.offset_by(p, beats),
            None => p + beats * 0.5 * self.sr,
        }
    }
    /// Speed actually playing now (× normal): what the sync loop measures the master by.
    pub fn speed_now(&self) -> f64 {
        if !self.running {
            0.0
        } else if self.using_stretch {
            self.tempo()
        } else {
            self.vel
        }
    }
    /// [sync] Average speed over the next `n` frames: the pitch glide towards the set tempo
    /// (~8 ms) included, so a master's tempo move reaches its followers in the same block.
    pub fn speed_ahead(&self, n: usize) -> f64 {
        let v = self.speed_now();
        if !self.running || self.using_stretch || self.is_scratching() || self.sync_drive || self.ramping() {
            return v;
        }
        let g = self.goal();
        if (g - v).abs() > RAMP_SNAP || g == v {
            return v;
        }
        let tau = GLIDE_S * self.sr;
        let t = n.max(1) as f64;
        g + (v - g) * tau / t * (1.0 - (-t / tau).exp())
    }
    /// Audible position, frames (what `pos` is; exposed for the sync loop).
    pub fn audible(&self) -> f64 {
        self.target_pos()
    }
    pub fn bend(&self) -> f64 {
        self.bend
    }
    /// Continuous playback is latched (excludes momentary CUE / Hot Cue Gate previews).
    #[inline]
    pub fn is_playing(&self) -> bool {
        self.motor == DeckMotor::Playing
    }
    /// Momentary preview is active (CUE hold or paused Hot Cue Gate hold).
    #[inline]
    pub fn is_previewing(&self) -> bool {
        matches!(self.motor, DeckMotor::CuePreview | DeckMotor::HotcueGate { .. })
    }
    /// Either continuous playback or momentary preview is driving the motor.
    #[inline]
    pub fn is_motor_active(&self) -> bool {
        self.motor != DeckMotor::Stopped
    }
    /// Platter top plate is held (scratch mode).
    #[inline]
    pub fn is_scratching(&self) -> bool {
        self.motion == PlatterMotion::Scratch
    }
    /// A vinyl start/brake ramp is running (sync holds its correction).
    pub fn in_ramp(&self) -> bool {
        self.ramping()
    }
    /// Free-spin backspin is active (sync and keylock stay disengaged).
    pub fn in_backspin(&self) -> bool {
        self.motion == PlatterMotion::Backspin
    }
    /// [sync] Switch grids. Loops already set keep their frames.
    pub fn set_grid_mode(&mut self, m: GridMode) {
        self.grid_mode = m;
    }
    /// [sync] New grids for the loaded track (the old set goes to `grid_garbage`).
    pub fn set_grids(&mut self, g: Arc<GridSet>) {
        if let Some(m) = g.mode {
            self.grid_mode = m;
        }
        if let Some(old) = self.grids.replace(g) {
            self.push_grid_garbage(old);
        }
        // If FirstBeat Auto-Cue ran before the analyzed grid arrived, refine the cue point to beat 1.
        if self.auto_cue == AutoCueMode::FirstBeat && self.auto_cue_applied && !self.is_playing() && !self.running && self.loaded() {
            let start = self.auto_cue_frame();
            self.pos = start;
            self.cue_point = start;
            self.scratch_target = start;
        }
    }
    pub fn push_grid_garbage(&mut self, g: Arc<GridSet>) {
        for slot in self.grid_garbage.iter_mut() {
            if slot.is_none() {
                *slot = Some(g);
                return;
            }
        }
        std::mem::forget(g);
    }
    /// Position the deck will be at once any pending jump lands.
    fn target_pos(&self) -> f64 {
        self.pending_jump.unwrap_or(self.pos + self.pending_shift).clamp(0.0, self.frames())
    }
    pub fn is_running(&self) -> bool {
        self.running
    }
    pub fn pitch(&self) -> f64 {
        (self.rate - 1.0) / self.range
    }

    // ---------------------------------------------------------------- loading

    /// Queue a new track (swapped in at silence).
    pub fn load(&mut self, track: Arc<Track>, gen: u64) {
        if let Some((old, _)) = self.pending_load.take() {
            self.push_garbage(old);
        }
        self.pending_load = Some((track, gen));
        self.pending_unload = false;
        (self.leaving, self.unload_at_rest) = (false, false);
        self.forget_jump();
        if !self.running {
            // Silent already: swap now, so commands queued right behind the load apply to it.
            self.apply_pending();
        }
    }
    pub fn eject(&mut self) {
        if let Some((old, _)) = self.pending_load.take() {
            self.push_garbage(old);
        }
        self.pending_unload = true;
        (self.leaving, self.unload_at_rest) = (false, false);
        self.forget_jump();
        self.motor = DeckMotor::Stopped;
        if self.motion == PlatterMotion::Backspin || matches!(self.motion, PlatterMotion::Stutter { .. }) {
            self.motion = PlatterMotion::Motor;
        }
        self.clear_jog_observer();
        self.quant_hotcue = None;
    }
    /// Another track is on its way (it is being decoded): from now on PLAY, CUE, a hot cue or a hand on the platter no
    /// longer start the one that is here. One that plays goes on.
    pub fn expect_load(&mut self) {
        self.leaving = true;
    }
    /// It could not be decoded: the deck is empty, once what is here has stopped.
    pub fn load_failed(&mut self) {
        self.unload_at_rest = self.loaded() || self.pending_load.is_some();
    }
    fn may_start(&self) -> bool {
        self.loaded() && (!self.leaving || self.is_motor_active())
    }
    /// Heard only under a hand (on the platter, on CUE) or while braking: let go, and be silent within a few ms.
    pub fn let_go(&mut self) {
        if self.is_previewing() {
            self.motor = DeckMotor::Stopped;
        }
        self.jog_touch(false);
        self.motion = PlatterMotion::Motor;
        self.clear_jog_observer();
    }
    /// A track that turned out not to be needed, to be freed off the audio thread.
    pub fn discard(&mut self, t: Arc<Track>) {
        self.push_garbage(t);
    }
    /// The deck is empty and nothing of it is heard any more: its EQ and filter forget the last track.
    pub fn settle(&mut self) {
        self.iso.reset();
        self.djeq.reset();
        self.dj.settle();
    }

    /// A jump still to land was one in the track that goes (the next one started that far in).
    fn forget_jump(&mut self) {
        (self.pending_jump, self.pending_shift) = (None, 0.0);
    }
    fn push_garbage(&mut self, t: Arc<Track>) {
        for slot in self.garbage.iter_mut() {
            if slot.is_none() {
                *slot = Some(t);
                return;
            }
        }
        // Both slots full (should not happen: the core empties them every block). Leak rather
        // than free memory on the audio thread.
        std::mem::forget(t);
    }

    /// Recompute `lean_db` / `auto_db` when output limiter or external-mixer routing changes.
    pub fn refresh_auto_gain(&mut self) {
        let Some(t) = &self.track else { return };
        self.lean_db = if self.auto_gain && self.limiter_behind { t.gain_over_db } else { 0.0 };
        self.auto_db = if self.auto_gain { t.gain_db + self.lean_db } else { 0.0 };
        self.gain_s.target = crate::dsp::trim_gain(self.auto_db, self.trim_db);
    }

    fn apply_pending(&mut self) {
        if let Some((t, gen)) = self.pending_load.take() {
            // (Silent here: the deck faded out first.)
            self.lean_db = if self.auto_gain && self.limiter_behind { t.gain_over_db } else { 0.0 };
            self.auto_db = if self.auto_gain { t.gain_db + self.lean_db } else { 0.0 };
            if !self.trim_knob {
                self.trim_db = 0.0;
            }
            let g = crate::dsp::trim_gain(self.auto_db, self.trim_db);
            (self.gain_s.value, self.gain_s.target) = (g, g);
            if let Some(old) = self.track.replace(t) {
                self.push_garbage(old);
            }
            self.gen = gen;
            if let Some(old) = self.grids.take() {
                self.push_grid_garbage(old);
            }
            match self.pending_grids.take() {
                Some((g, set)) if g == gen => self.set_grids(set),
                Some((_, set)) => self.push_grid_garbage(set),
                None => {}
            }
            self.reset_for_new_track();
            if let Some((_, set)) = self.pending_stems.take().filter(|(g, _)| *g == gen) {
                self.take_stems(set);
            }
        }
        if self.pending_unload {
            self.pending_unload = false;
            if let Some(old) = self.track.take() {
                self.push_garbage(old);
            }
            self.gen = 0;
            if let Some(old) = self.grids.take() {
                self.push_grid_garbage(old);
            }
            self.reset_for_new_track();
        }
        let was = self.pos;
        if let Some(p) = self.pending_jump.take() {
            self.pos = p.clamp(0.0, self.frames());
            self.pending_resync = true;
        }
        if self.pending_shift != 0.0 {
            self.pos = (self.pos + self.pending_shift).clamp(0.0, self.frames());
            self.pending_shift = 0.0;
            self.pending_resync = true;
        }
        // A hand on the platter comes along: left at the old place, it dragged the deck back there at 8x.
        self.scratch_target += self.pos - was;
        let want_stretch = {
            let hyst = self.stretch_hyst.update(self.keylock, self.key_shift.abs() >= 1e-6, self.tempo());
            self.want_stretch_with(hyst)
        };
        if want_stretch != self.using_stretch {
            self.using_stretch = want_stretch;
            self.pending_resync = true;
            (self.tail_left, self.tail_ready, self.tail_due) = (0, false, false);
        }
        if self.pending_resync {
            self.pending_resync = false;
            if self.using_stretch {
                if self.stagger {
                    // [perf] Primed by the first chunk that plays (`render_stretch`): cueing or
                    // jogging a stopped deck costs nothing.
                    self.st_next = PRIME_DUE;
                } else {
                    self.prime_stretch(None);
                }
            }
        }
    }

    /// The stems of the track that is here (of another length: not its own).
    pub fn take_stems(&mut self, set: Arc<crate::stems::StemSet>) {
        if self.track.as_ref().is_some_and(|t| t.frames.abs_diff(set.frames) <= 4096) {
            self.stems.attach(set);
        }
    }

    fn auto_cue_frame(&self) -> f64 {
        let end = self.frames();
        match self.auto_cue {
            AutoCueMode::Off => 0.0,
            AutoCueMode::FirstAudio => self.track.as_ref().map(|t| t.first_audio_frame as f64).unwrap_or(0.0).clamp(0.0, end),
            AutoCueMode::FirstBeat => self
                .grid()
                .map(|g| g.frame_at(0.0).clamp(0.0, end))
                .unwrap_or_else(|| self.track.as_ref().map(|t| t.first_audio_frame as f64).unwrap_or(0.0).clamp(0.0, end)),
        }
    }

    fn reset_for_new_track(&mut self) {
        let start = self.auto_cue_frame();
        self.pos = start;
        self.scratch_target = start;
        self.hold = 0.0;
        self.motor = DeckMotor::Stopped;
        self.motion = PlatterMotion::Motor;
        self.quant_hotcue = None;
        self.auto_cue_applied = self.auto_cue != AutoCueMode::Off;
        self.stutter_active = false;
        self.stutter_xf_left = 0;
        self.scratch_vel = 0.0;
        self.post_release_nudge_guard_s = 0.0;
        self.stretch_holdoff_s = 0.0;
        self.clear_jog_observer();
        self.bend = 0.0;
        self.vel = 0.0;
        self.vel_prev = 0.0;
        self.touch_residual = 0.0;
        self.xf_left = 0;
        // XDJ-AZ: reverse does not carry over to the next track (manual p.69).
        self.reverse = false;
        self.cue_point = start;
        self.hotcues = [NO_CUE; 8];
        self.loop_ = None;
        self.loop_beats = 0.0;
        self.loop_in_mark = None;
        self.loop_adjust = None;
        self.last_loop = None;
        self.loop_asked = 0.0;
        self.active_loop = None;
        self.active_loop_armed = false;
        self.memory = [NO_CUE; MEMORY_CUES];
        self.memory_n = 0;
        self.slip_pos = None;
        self.slip_loop = false;
        self.slip_hotcue = None;
        self.stretch_hyst.reset();
        if self.slip_borrowed {
            (self.slip, self.slip_borrowed) = (false, false); // (SLIP REVERSE held through the load: SLIP itself was off)
        }
        self.key_shift = 0.0;
        self.shift_step = 1.0;
        self.resync = self.synced; // SYNC stays on for the next track; the core matches its tempo
        self.stems.detach(); // stems belong to the old track (the keeper frees them)
        // (The EQ and filter ring out by themselves: wiped here, a closed filter's bass stopped dead, a click.)
    }

    fn want_stretch_with(&self, hyst_active: bool) -> bool {
        #[cfg(feature = "keylock")]
        {
            hyst_active
                && !self.is_scratching()
                && !self.in_backspin()
                && self.stretch_holdoff_s <= 0.0
                && !self.reverse
                && !self.ramping()
                && self.stretch.is_some()
        }
        #[cfg(not(feature = "keylock"))]
        {
            let _ = hyst_active;
            false
        }
    }

    fn want_stretch(&self) -> bool {
        #[cfg(feature = "keylock")]
        {
            let tempo = self.tempo();
            let shifted = self.key_shift.abs() >= 1e-6;
            self.want_stretch_with(self.stretch_hyst.want(self.keylock, shifted, tempo))
        }
        #[cfg(not(feature = "keylock"))]
        {
            false
        }
    }

    // --------------------------------------------------------------- commands

    pub fn play(&mut self) {
        self.auto_cue_applied = false;
        self.stutter_active = false;
        if self.may_start() {
            if self.pos >= self.frames() - 1.0 && !self.reverse {
                return;
            }
            if !self.is_motor_active() && !self.is_scratching() && !self.in_backspin() {
                self.motion = PlatterMotion::ramp_or_motor(self.vinyl.start);
            }
            self.motor = DeckMotor::Playing;
        }
    }
    pub fn pause(&mut self) {
        // Matching XDJ-AZ: PAUSE stops normally and settles slip (no shadow advancing while paused).
        self.settle_slip();
        self.slip_loop = false;
        let was_active = self.is_motor_active();
        self.motor = DeckMotor::Stopped;
        if self.motion != PlatterMotion::Scratch {
            if was_active {
                self.motion = PlatterMotion::ramp_or_motor(self.vinyl.brake);
            } else if !matches!(self.motion, PlatterMotion::Ramp { .. }) {
                self.motion = PlatterMotion::Motor;
            }
        }
        self.loop_adjust = None;
        self.clear_jog_observer();
        self.quant_hotcue = None;
        self.stutter_active = false;
    }
    pub fn toggle_play(&mut self) {
        match self.motor {
            DeckMotor::Playing => self.pause(),
            DeckMotor::CuePreview | DeckMotor::HotcueGate { .. } => {
                // Play pressed while previewing from CUE or a held Hot Cue (gate mode): latch continuous playback.
                self.auto_cue_applied = false;
                self.motor = DeckMotor::Playing;
            }
            DeckMotor::Stopped => self.play(),
        }
    }

    /// At the cue point, within `domain::AT_CUE_TOL_S` (10 ms).
    pub fn at_cue(&self) -> bool {
        crate::domain::is_at_cue(self.loaded(), self.target_pos() / self.sr, self.cue_point / self.sr)
    }

    /// CDJ cue. Playing, or run out at the end of the track: back to cue and stop. Stopped at cue: preview while held.
    /// Stopped elsewhere: set the cue here (on the nearest beat with quantize on, and the deck goes there). Release
    /// while previewing: back to cue.
    pub fn cue(&mut self, down: bool) {
        if !self.loaded() || down && !self.may_start() {
            return;
        }
        self.auto_cue_applied = false;
        self.stutter_active = false;
        if down {
            if !self.is_scratching() {
                self.motion = PlatterMotion::Motor;
            }
            self.loop_adjust = None;
            self.clear_jog_observer();
            self.quant_hotcue = None;
            // (A cue there could never be played from.)
            let last = self.frames() - 0.01 * self.sr;
            if self.is_playing() || self.target_pos() >= last {
                self.motor = DeckMotor::Stopped;
                if self.cue_point >= last {
                    self.cue_point = 0.0;
                }
                self.loop_in_mark = None;
                self.go_to(self.cue_point);
            } else if self.at_cue() {
                self.go_to(self.cue_point);
                self.motor = DeckMotor::CuePreview;
            } else {
                let here = self.target_pos();
                self.cue_point = Some(self.quantized(here)).filter(|&q| q < last).unwrap_or(here);
                self.settle_slip();
                if self.cue_point != here {
                    self.go_to(self.cue_point);
                }
            }
        } else if self.motor == DeckMotor::CuePreview {
            self.motor = DeckMotor::Stopped;
            if !self.is_scratching() {
                self.motion = PlatterMotion::Motor;
            }
            self.leave_loop_for(self.cue_point); // (one set or moved elsewhere meanwhile)
            self.jump(self.cue_point);
        }
    }

    /// Put the cue point exactly there (a saved one comes back), and the deck on it if it doesn't play. One at the very
    /// end can't be played from: the start.
    pub fn set_cue(&mut self, seconds: f64) {
        if self.loaded() && seconds.is_finite() {
            let at = (seconds * self.sr).max(0.0);
            self.cue_point = if at < self.frames() - 0.01 * self.sr { at } else { 0.0 };
            if !self.is_motor_active() {
                self.go_to(self.cue_point);
            }
        }
    }

    pub fn seek(&mut self, seconds: f64) {
        if self.loaded() {
            self.auto_cue_applied = false;
            self.loop_adjust = None;
            self.quant_hotcue = None;
            if matches!(self.motion, PlatterMotion::Stutter { .. }) {
                self.motion = PlatterMotion::Motor;
            }
            self.stutter_active = false;
            self.go_to(seconds * self.sr);
        }
    }

    /// The DJ sends the deck to `to`: the song goes on from there, under a slip action too.
    fn go_to(&mut self, to: f64) {
        if !to.is_finite() {
            return;
        }
        self.leave_loop_for(to);
        self.settle_slip();
        if self.slip && self.is_playing() && self.slip_active() {
            self.slip_pos = Some(to.clamp(0.0, self.frames()));
        }
        self.jump(to);
    }

    /// Where the deck is now is where the song is: nothing to slip back to.
    fn settle_slip(&mut self) {
        self.slip_pos = None;
        self.slip_hotcue = None;
    }

    /// The deck is sent to `to`: a loop that doesn't hold that place is over (RELOOP brings it back). It used to
    /// stay lit for the rest of the track, and catch the deck again whenever it came by.
    fn leave_loop_for(&mut self, to: f64) {
        let Some((s, e)) = self.loop_ else { return };
        // (A cue set by hand a little ahead of the loop's first beat still means that beat.)
        // (Backwards it would only run away from it.)
        let early = if self.reverse { 0.0 } else { 0.03 * self.sr };
        if to >= s - early && to < e {
            return;
        }
        self.last_loop = Some((s, e, self.loop_beats));
        self.end_loop();
        if !self.slip_active() {
            self.slip_pos = None; // (asked for this place: don't slip back)
        }
    }

    fn end_loop(&mut self) {
        self.loop_ = None;
        self.loop_beats = 0.0;
        self.loop_asked = 0.0;
        self.loop_adjust = None;
        self.slip_loop = false;
    }

    fn jump(&mut self, frames: f64) {
        if !frames.is_finite() {
            return; // [crashproof] NaN.clamp() is NaN: the position would be lost for the rest of the track
        }
        let p = frames.clamp(0.0, self.frames());
        self.hold = 0.0;
        self.pending_jump = Some(p);
        self.pending_shift = 0.0;
        if !self.running {
            self.apply_pending();
        }
    }

    /// [sync] Generation of a load waiting to be swapped in.
    pub fn pending_load_gen(&self) -> Option<u64> {
        self.pending_load.as_ref().map(|(_, g)| *g)
    }
    /// [sync] Phase move by `frames` (sync alignment).
    pub fn shift_frames(&mut self, frames: f64) {
        self.shift(frames);
    }

    /// [sync] The place that would be in phase now lies before the track's start: start from here (the pending
    /// jump's place) `frames` of output later instead, in phase then.
    pub fn hold_for(&mut self, frames: f64) {
        self.hold = frames;
    }
    /// Frames of that still to go (0 = not waiting).
    pub fn holding(&self) -> f64 {
        self.hold
    }

    /// Move by `frames` relative to wherever the deck is when the move lands.
    fn shift(&mut self, frames: f64) {
        let end = self.frames();
        match self.pending_jump.as_mut() {
            Some(p) => *p = (*p + frames).clamp(0.0, end),
            None => self.pending_shift += frames,
        }
        if !self.running {
            self.apply_pending();
        }
    }

    pub fn jog(&mut self, delta: f64, mode: JogMode) {
        if !self.loaded() || !delta.is_finite() || delta == 0.0 {
            return;
        }
        self.auto_cue_applied = false;
        let per_tick = JOG_SECONDS_PER_REV / JOG_TICKS_PER_REV * self.sr;
        // Loop In/Out Adjust: turning the jog wheel trims the selected loop boundary.
        if let (Some(adj), Some((s, e))) = (self.loop_adjust, self.loop_) {
            if matches!(mode, JogMode::Scratch | JogMode::Nudge | JogMode::SilentScrub | JogMode::PitchBend) {
                let shift = delta * per_tick;
                let end_max = self.frames();
                let (ns, ne) = match adj {
                    LoopAdjust::In => ((s + shift).clamp(0.0, (e - MIN_LOOP_FRAMES).max(0.0)), e),
                    LoopAdjust::Out => (s, (e + shift).clamp((s + MIN_LOOP_FRAMES).min(end_max), end_max)),
                };
                if ne - ns >= MIN_LOOP_FRAMES {
                    let was = self.loop_;
                    self.loop_ = Some((ns, ne));
                    self.loop_beats = match self.grid() {
                        Some(g) => g.beat_at(ne) - g.beat_at(ns),
                        None => (ne - ns) / (0.5 * self.sr),
                    };
                    self.last_loop = Some((ns, ne, self.loop_beats));
                    let p = self.target_pos();
                    if p >= ne || p < ns {
                        self.jump(wrap_into(p, ns, ne));
                    }
                    self.loop_changed(was);
                }
                return;
            }
        }
        let paused_audition = |this: &mut Self, d: f64| {
            let new_pos = this.turn_by_hand_target(d * per_tick);
            let old_read = this.stutter_anchor + this.stutter_phase;
            this.pos = new_pos;
            this.scratch_target = new_pos;
            this.pending_jump = None;
            this.pending_shift = 0.0;
            if this.stutter_active && this.running {
                this.stutter_old_pos = old_read;
                this.stutter_xf_left = this.stutter_xf_len;
            } else {
                this.stutter_phase = 0.0;
                this.stutter_xf_left = 0;
            }
            this.stutter_anchor = new_pos;
            this.motion = PlatterMotion::Stutter { ttl_frames: 0.08 * this.sr };
            this.stutter_active = true;
            this.stutter_count = this.stutter_count.wrapping_add(1);
            this.vel = 0.0;
            this.vel_prev = 0.0;
        };
        match mode {
            JogMode::Scratch => {
                if self.in_backspin() {
                    if delta > 0.0 {
                        self.exit_backspin(false);
                    } else if delta < 0.0 {
                        self.record_jog_burst(delta * per_tick);
                    }
                } else if self.is_scratching() {
                    let dpos = delta * per_tick;
                    self.scratch_target += dpos;
                    self.record_jog_burst(dpos);
                } else if self.is_motor_active() {
                    self.nudge(delta);
                }
            }
            JogMode::SilentScrub => {
                if self.in_backspin() {
                    if delta > 0.0 {
                        self.exit_backspin(false);
                    } else if delta < 0.0 {
                        self.record_jog_burst(delta * per_tick);
                    }
                } else if self.is_scratching() {
                    let dpos = delta * per_tick;
                    self.scratch_target += dpos;
                    self.record_jog_burst(dpos);
                } else if !self.is_scratching() && self.post_release_nudge_guard_s > 0.0 {
                    // Ignore stray residual ticks right after releasing a scratch.
                } else if self.is_motor_active() {
                    self.nudge(delta);
                } else {
                    let new_pos = self.turn_by_hand_target(delta * per_tick);
                    self.pos = new_pos;
                    self.scratch_target = new_pos;
                    self.pending_jump = None;
                    self.pending_shift = 0.0;
                    self.stutter_phase = 0.0;
                    self.stutter_xf_left = 0;
                    self.motion = PlatterMotion::Motor;
                    self.stutter_active = false;
                    self.vel = 0.0;
                    self.vel_prev = 0.0;
                }
            }
            JogMode::Nudge => {
                if self.in_backspin() {
                    if delta > 0.0 {
                        self.exit_backspin(false);
                    } else if delta < 0.0 {
                        self.record_jog_burst(delta * per_tick);
                    }
                } else if !self.is_scratching() && self.post_release_nudge_guard_s > 0.0 {
                    // Ignore stray residual tick right after releasing a scratch.
                } else if self.is_motor_active() && !self.is_scratching() {
                    self.nudge(delta);
                } else if !self.is_motor_active() && !self.is_scratching() {
                    paused_audition(self, delta);
                }
            }
            JogMode::PitchBend => {
                if self.in_backspin() {
                    if delta > 0.0 {
                        self.exit_backspin(false);
                    } else if delta < 0.0 {
                        self.record_jog_burst(delta * per_tick);
                    }
                } else if !self.is_scratching() && self.post_release_nudge_guard_s > 0.0 {
                    // Ignore stray residual tick right after releasing a scratch.
                } else if self.is_motor_active() && !self.is_scratching() {
                    self.nudge(delta);
                }
            }
            JogMode::Seek => {
                self.loop_adjust = None;
                let p = self.target_pos();
                let to = if self.bpm().is_some() { self.beats_from(p, delta) } else { p + delta * 0.5 * self.sr };
                self.move_song(to - p);
            }
        }
    }

    /// The platter of a stopped deck turned from the side: in a loop it stays in it, as under a hand on top. (It left the
    /// loop, and PLAY went on from out there with the loop still lit.)
    fn turn_by_hand_target(&mut self, frames: f64) -> f64 {
        let p = self.target_pos();
        let to = match self.loop_ {
            Some((s, e)) if p >= s && p < e => wrap_into(p + frames, s, e),
            Some((_, e)) if p + frames >= e => {
                self.leave_loop_for(p + frames);
                p + frames
            }
            _ => p + frames,
        };
        to.clamp(0.0, self.frames())
    }

    fn nudge(&mut self, delta: f64) {
        // Realistic CDJ/FLX10 outer-ring pitch bend: gentle response, clamped to ±18%.
        self.bend = (self.bend + delta * 0.007).clamp(-0.18, 0.18);
    }

    /// Fire a scheduled quantized hot cue if it falls due within this block (`n` frames),
    /// returning true so `Core` can phase-align sync on the exact same block (one jump, no flam).
    pub fn fire_due_quant_hotcue(&mut self, n: usize) -> bool {
        let Some((fire_at, target)) = self.quant_hotcue else { return false };
        if !self.is_playing() || self.is_scratching() || self.reverse || !self.quantize || self.pending_load.is_some() || self.pending_unload {
            self.quant_hotcue = None;
            return false;
        }
        if self.pos + 0.5 * n as f64 * self.tempo() >= fire_at {
            self.quant_hotcue = None;
            self.leave_loop_for(target);
            self.jump(target);
            return true;
        }
        false
    }

    pub fn set_quantize(&mut self, on: bool) {
        self.quantize = on;
        if !on {
            self.quant_hotcue = None;
        }
    }

    fn clear_jog_observer(&mut self) {
        self.jog_bursts = [(0, 0.0); 16];
        self.jog_burst_head = 0;
        self.jog_burst_len = 0;
        self.est_vel = 0.0;
        self.last_burst_frame = 0;
        self.has_burst = false;
    }

    fn record_jog_burst(&mut self, dpos: f64) {
        if dpos == 0.0 {
            return;
        }
        let clock = self.clock_now;
        let coalesce = (BURST_COALESCE_S * self.sr) as u64;
        if self.has_burst && self.jog_burst_len > 0 {
            let last = (self.jog_burst_head + 15) & 15;
            if clock.saturating_sub(self.jog_bursts[last].0) <= coalesce {
                self.jog_bursts[last].1 += dpos;
                return;
            }
        }
        self.jog_bursts[self.jog_burst_head] = (clock, dpos);
        self.jog_burst_head = (self.jog_burst_head + 1) & 15;
        if self.jog_burst_len < 16 {
            self.jog_burst_len += 1;
        }
        self.last_burst_frame = clock;
        self.has_burst = true;
    }

    fn measure_burst_vel(&self) -> Option<f64> {
        if !self.has_burst || self.jog_burst_len == 0 {
            return None;
        }
        let last_idx = (self.jog_burst_head + 15) & 15;
        let (t_new, d_new) = self.jog_bursts[last_idx];
        let window = BURST_WINDOW_S * self.sr;
        let max_gap = BACKSPIN_TICK_GRACE_S * self.sr;
        let mut sum_later = 0.0;
        let mut oldest_t = t_new;
        let mut count = 1usize;
        let mut prev_t: Option<u64> = None;

        for k in 1..self.jog_burst_len {
            let idx = (self.jog_burst_head + 16 - 1 - k) & 15;
            let (t_i, d_i) = self.jog_bursts[idx];
            if k == 1 {
                prev_t = Some(t_i);
            }
            if t_new.saturating_sub(t_i) as f64 > window {
                break;
            }
            if d_i * d_new < 0.0 {
                break;
            }
            let newer_idx = (idx + 1) & 15;
            sum_later += self.jog_bursts[newer_idx].1;
            oldest_t = t_i;
            count += 1;
        }

        let v = if count >= 2 && t_new > oldest_t {
            sum_later / (t_new - oldest_t) as f64
        } else if let Some(tp) = prev_t.filter(|&tp| t_new > tp && (t_new - tp) as f64 <= max_gap) {
            d_new / (t_new - tp) as f64
        } else {
            d_new / (0.0075 * self.sr)
        };
        Some(v.clamp(-MAX_SCRATCH, MAX_SCRATCH))
    }

    fn recent_backspin_vel(&self) -> f64 {
        let mut min_v = self.vel.min(self.est_vel);
        let idle = self.clock_now.saturating_sub(self.last_burst_frame) as f64;
        if self.has_burst && idle <= 0.020 * self.sr {
            if let Some(v_meas) = self.measure_burst_vel() {
                min_v = min_v.min(v_meas);
            }
            if self.jog_burst_len >= 2 {
                let last_idx = (self.jog_burst_head + 15) & 15;
                let prev_idx = (self.jog_burst_head + 14) & 15;
                let (t_new, d_new) = self.jog_bursts[last_idx];
                let (t_prev, _) = self.jog_bursts[prev_idx];
                let dt = t_new.saturating_sub(t_prev) as f64;
                if dt > 0.0 && dt <= BACKSPIN_TICK_GRACE_S * self.sr {
                    min_v = min_v.min((d_new / dt).clamp(-MAX_SCRATCH, MAX_SCRATCH));
                }
            }
        }
        min_v
    }

    fn update_est_vel(&mut self, dt: f64, in_scratch: bool) {
        if !self.has_burst {
            if in_scratch {
                if self.touch_residual != 0.0 {
                    self.est_vel = self.touch_residual;
                } else {
                    self.est_vel = 0.0;
                }
            }
            return;
        }
        let idle_frames = self.clock_now.saturating_sub(self.last_burst_frame) as f64;
        if in_scratch && idle_frames > BURST_GRACE_S * self.sr {
            // Smooth exponential decay without a hard per_tick/idle_frames velocity cliff.
            let k = 1.0 - (-dt / VEL_TAU_DECAY_S).exp();
            self.est_vel += (0.0 - self.est_vel) * k;
            if self.est_vel.abs() < 1e-5 {
                self.est_vel = 0.0;
            }
            return;
        }
        if let Some(v_meas) = self.measure_burst_vel() {
            let tau = if v_meas * self.est_vel < 0.0 { VEL_TAU_REV_S } else { VEL_TAU_STEADY_S };
            let k = 1.0 - (-dt / tau).exp();
            self.est_vel += (v_meas - self.est_vel) * k;
            self.est_vel = self.est_vel.clamp(-MAX_SCRATCH, MAX_SCRATCH);
        }
    }

    fn exit_backspin(&mut self, at_start: bool) {
        self.stretch_holdoff_s = STRETCH_HOLDOFF_S;
        self.clear_jog_observer();
        if self.slip_pos.is_some() && self.is_motor_active() {
            self.vel = self.goal();
            self.vel_prev = self.vel;
            self.motion = PlatterMotion::Motor;
        } else if self.is_motor_active() {
            if at_start {
                self.vel = self.vel.max(0.0);
                self.vel_prev = self.vel_prev.max(0.0);
            }
            self.motion = PlatterMotion::ramp_or_motor(self.vinyl.release.max(0.08));
        } else if at_start {
            self.motion = PlatterMotion::Motor;
            self.vel = 0.0;
            self.vel_prev = 0.0;
            self.running = false;
        } else {
            self.motion = PlatterMotion::ramp_or_motor(self.vinyl.brake.max(0.04));
        }
    }

    pub fn jog_touch(&mut self, down: bool) {
        if !self.loaded() {
            if self.is_scratching() || self.in_backspin() {
                self.motion = PlatterMotion::Motor;
            }
            self.clear_jog_observer();
            return;
        }
        self.quant_hotcue = None;
        if down && !self.is_scratching() {
            if !self.may_start() {
                return;
            }
            self.stutter_active = false;
            self.slip_begin();
            if self.in_backspin() {
                // Seamless hand catch: preserve vel, est_vel, and burst ring.
                self.motion = PlatterMotion::Scratch;
                self.scratch_target = self.pos;
                self.touch_residual = 0.0;
                self.scratch_vel = self.vel;
            } else {
                self.motion = PlatterMotion::Scratch;
                self.scratch_target = self.pos; // (a jump still to land takes it along)
                // The platter keeps turning under the hand for `vinyl.touch` (0 = stops dead).
                self.touch_residual = if self.running && self.vinyl.touch > 0.0 { self.vel } else { 0.0 };
                self.scratch_vel = if self.running { self.vel } else { 0.0 };
                self.clear_jog_observer();
                self.est_vel = self.scratch_vel;
            }
        } else if !down && self.is_scratching() {
            let release_vel = self.vel.min(self.recent_backspin_vel());
            if release_vel < BACKSPIN_RELEASE_THRESH {
                // Seed velocity from the actual flick so block 1 never aborts a quick backspin.
                self.motion = PlatterMotion::Backspin;
                self.running = true;
                self.touch_residual = 0.0;
                self.bend = 0.0;
                self.vel = release_vel;
                self.vel_prev = release_vel;
                self.est_vel = release_vel;
                self.scratch_vel = release_vel;
            } else {
                // Let go: the motor pulls the platter from wherever the hand left it.
                self.vel = if self.running { self.scratch_vel } else { 0.0 };
                self.vel_prev = self.vel;
                self.scratch_vel = 0.0;
                self.touch_residual = 0.0;
                self.motion = PlatterMotion::ramp_or_motor(if self.is_motor_active() { self.vinyl.release } else { self.vinyl.brake });
                self.stretch_holdoff_s = STRETCH_HOLDOFF_S;
                self.post_release_nudge_guard_s = POST_RELEASE_NUDGE_GUARD_S;
                self.clear_jog_observer();
            }
        }
    }

    pub fn set_pitch(&mut self, value: f64) {
        self.rate = (1.0 + value.clamp(-1.0, 1.0) * self.range).clamp(0.0, MAX_TEMPO);
        self.synced = false;
    }
    pub fn set_range(&mut self, percent: f64) {
        // Keep the fader position, change what it means (Mixxx/rekordbox behaviour).
        let p = self.pitch().clamp(-1.0, 1.0);
        self.range = percent / 100.0;
        // (A synced deck's tempo is the master's, not its fader's: it stays, and so does SYNC.)
        if !self.synced {
            self.rate = (1.0 + p * self.range).clamp(0.0, MAX_TEMPO);
        }
    }
    pub fn set_rate(&mut self, rate: f64) {
        self.rate = rate.clamp(0.0, MAX_TEMPO / 1.5);
    }
    pub fn set_vinyl(&mut self, v: Vinyl) {
        self.vinyl = v;
    }
    /// Reverse playback (CDJ/XDJ REV): the platter turns backwards at the set tempo.
    pub fn set_reverse(&mut self, on: bool) {
        self.quant_hotcue = None;
        if on && !self.reverse {
            self.slip_begin();
        }
        self.reverse = on;
        if on {
            self.loop_behind();
        } else if self.slip_borrowed && self.slip_pos.is_none() {
            self.set_slip(false); // nothing to return to (another track was loaded meanwhile, or the deck stopped)
        }
        if self.is_playing() && !self.is_scratching() && !self.in_backspin() {
            self.motion = PlatterMotion::ramp_or_motor(self.vinyl.release.min(self.vinyl.start));
        }
        if !self.running {
            self.apply_pending();
        }
    }
    /// Backwards, a loop that starts just ahead (on the nearest beat) would never catch the deck: it ran away from it, to
    /// the start of the track, the loop lit all the way. The same loop, whole lengths earlier, holds it.
    fn loop_behind(&mut self) {
        let Some((s, e)) = self.loop_ else { return };
        let p = self.target_pos();
        let back = ((s - p) / (e - s)).ceil() * (e - s);
        if back <= 0.0 {
            return;
        }
        if s - back >= 0.0 && s - p <= self.beats_from(p, 0.6) - p {
            self.loop_ = Some((s - back, e - back));
            self.last_loop = Some((s - back, e - back, self.loop_beats));
        } else {
            self.leave_loop_for(p); // (further off, or no room before it: over, as with any other way out of it)
        }
    }
    /// [ctlview] SLIP REVERSE: reverse with slip for as long as it is held, whatever SLIP is set to.
    pub fn set_slip_reverse(&mut self, on: bool) {
        if on && !self.slip && self.loaded() {
            self.set_slip(true);
            self.slip_borrowed = true;
        }
        self.set_reverse(on);
    }
    /// Key shift in semitones (plays through the time-stretcher, as with keylock).
    pub fn set_key_shift(&mut self, semitones: f64) {
        let s = semitones.clamp(-12.0, 12.0);
        if (s - self.key_shift).abs() < 1e-6 {
            return;
        }
        self.key_shift = s;
        self.shift_step = if self.legacy_key_shift { 1.0 } else { shift_step(s) };
        if !self.running {
            self.apply_pending();
        }
    }

    /// Nearest grid beat to `p` (frames) when quantize is on and the track has a grid.
    fn quantized(&self, p: f64) -> f64 {
        if let (true, Some(g)) = (self.quantize, self.grid()) {
            g.nearest_beat(p).clamp(0.0, self.frames())
        } else {
            p
        }
    }

    /// Jump by `beats` (±) of this deck's grid; 120 BPM without one. In a loop, the loop moves by that much and
    /// goes on from the same place in it (CDJ, XDJ-AZ: Loop Move); past either end of the track it stays.
    /// A jump that would land at or past the end is ignored, playing or paused: it stopped the deck, dead air. The same
    /// where only the song under a slip action would get there: it stopped as soon as the action ended.
    pub fn beat_jump(&mut self, beats: f64) {
        if self.loaded() {
            self.quant_hotcue = None;
            let p = self.target_pos();
            if let Some((s, e)) = self.loop_.filter(|&(s, e)| p >= s && p < e) {
                let (ns, ne) = (self.beats_from(s, beats), self.beats_from(e, beats));
                if ns < 0.0 || ne > self.frames() || ne - ns < MIN_LOOP_FRAMES {
                    return;
                }
                self.loop_ = Some((ns, ne));
                self.last_loop = Some((ns, ne, self.loop_beats));
                if !self.slip_loop {
                    self.slip_pos = self.slip_pos.map(|x| wrap_into(x + ns - s, ns, ne)); // (the song is in this loop)
                }
                self.shift(wrap_into(ns + (p - s), ns, ne) - p);
                return;
            }
            let to = self.beats_from(p, beats);
            let end = self.frames() - 0.01 * self.sr; // (nothing to hear from there on, as for a cue)
            if to > p && (to >= end || self.slip_pos.is_some_and(|s| s + (to - p) >= end)) {
                return;
            }
            self.leave_loop_for(to);
            self.move_song(to - p);
        }
    }

    /// Move by `frames`, and the song under a slip action with it.
    fn move_song(&mut self, frames: f64) {
        self.slip_pos = self.slip_pos.map(|s| (s + frames).clamp(0.0, self.frames()));
        self.shift(frames);
    }

    pub fn loop_in(&mut self) {
        if !self.loaded() {
            return;
        }
        if self.loop_.is_some() {
            self.loop_adjust = if self.loop_adjust == Some(LoopAdjust::In) { None } else { Some(LoopAdjust::In) };
            return;
        }
        self.loop_in_mark = Some(self.quantized(self.target_pos()));
    }

    pub fn loop_out(&mut self) {
        if !self.loaded() {
            return;
        }
        if self.loop_.is_some() {
            self.loop_adjust = if self.loop_adjust == Some(LoopAdjust::Out) { None } else { Some(LoopAdjust::Out) };
            return;
        }
        let Some(s) = self.loop_in_mark else { return };
        let mut e = self.quantized(self.target_pos());
        if self.quantize && self.grid().is_some() && self.target_pos() > s - 0.5 * self.sr && (e - s).abs() < 1.0 {
            e = self.beats_from(s, 1.0); // OUT within half a beat of IN is the same beat: one beat, not nothing
        }
        if e <= s + 0.01 * self.sr {
            return;
        }
        self.quant_hotcue = None;
        self.loop_in_mark = None;
        self.start_loop(s, e);
    }

    fn start_loop(&mut self, s: f64, e: f64) {
        self.slip_begin_loop();
        self.loop_asked = 0.0;
        self.loop_adjust = None;
        let was = self.loop_.replace((s, e));
        self.loop_beats = match self.grid() {
            Some(g) => g.beat_at(e) - g.beat_at(s),
            None => (e - s) / (0.5 * self.sr),
        };
        self.last_loop = Some((s, e, self.loop_beats));
        let p = self.target_pos();
        if p >= e {
            self.jump(wrap_into(p, s, e));
        }
        self.loop_changed(was);
    }

    /// The loop changed (`was` → now). The stretcher reads ~120 ms ahead of what is heard: if that
    /// stretch of the track plays differently now, read it again from the audible position. (A 1/8
    /// roll used to start a pass late, and to go on for up to 145 ms after it was let go.)
    fn loop_changed(&mut self, was: Option<(f64, f64)>) {
        if !self.using_stretch || !self.running || was == self.loop_ {
            return;
        }
        let p = self.target_pos();
        let ahead = p + self.stretch_latency(self.tempo()) + CTRL as f64;
        // (Also a loop still ahead of what is heard, its end already behind the read head.)
        let end = |l: Option<(f64, f64)>| l.filter(|&(_, e)| p < e).map(|l| l.1).unwrap_or(f64::INFINITY);
        if ahead >= end(was).min(end(self.loop_)) {
            if self.pending_jump.is_none() {
                self.pending_jump = Some(p.clamp(0.0, self.frames()));
                self.pending_shift = 0.0;
            }
        } else {
            self.head_back = 0.0;
        }
    }

    /// Exit the active loop, or re-enter the last loop from its start.
    pub fn reloop(&mut self) {
        if !self.loaded() {
            return;
        }
        self.quant_hotcue = None;
        if let Some((s, e)) = self.loop_ {
            self.last_loop = Some((s, e, self.loop_beats));
            self.end_loop();
            self.loop_in_mark = None;
            self.loop_changed(Some((s, e)));
        } else if let Some((s, e, beats)) = self.last_loop {
            self.slip_begin_loop();
            self.loop_in_mark = None;
            self.loop_ = Some((s, e));
            self.loop_beats = beats;
            self.loop_adjust = None;
            self.jump(s);
        }
    }

    /// Active Loop: mark the current/last loop (or explicit start/end seconds) to auto-engage
    /// whenever the playhead enters it.
    pub fn set_active_loop(&mut self, on: bool, start_s: Option<f64>, end_s: Option<f64>) {
        if !on {
            self.active_loop = None;
            self.active_loop_armed = false;
            return;
        }
        if !self.loaded() {
            return;
        }
        if let (Some(s), Some(e)) = (start_s, end_s) {
            let end_max = self.frames();
            let sf = (s * self.sr).clamp(0.0, end_max);
            let ef = (e * self.sr).clamp(0.0, end_max);
            if ef - sf >= MIN_LOOP_FRAMES {
                let beats = match self.grid() {
                    Some(g) => g.beat_at(ef) - g.beat_at(sf),
                    None => (ef - sf) / (0.5 * self.sr),
                };
                self.active_loop = Some((sf, ef, beats));
                let p = self.target_pos();
                self.active_loop_armed = p < sf || p >= ef;
            }
        } else if let Some((s, e)) = self.loop_ {
            self.active_loop = Some((s, e, self.loop_beats));
            self.active_loop_armed = false;
        } else if let Some((s, e, b)) = self.last_loop {
            self.active_loop = Some((s, e, b));
            let p = self.target_pos();
            self.active_loop_armed = p < s || p >= e;
        }
    }

    // ------------------------------------------------------------- slip mode

    pub fn set_slip(&mut self, on: bool) {
        self.slip = on;
        self.slip_borrowed = false;
        if !on {
            // Turning slip off mid-action keeps playing from where the deck is.
            self.settle_slip();
            self.slip_loop = false;
        }
    }

    /// A slip action starts (scratch, loop, reverse, pause): remember where playback would be. (On a stopped deck
    /// nothing goes on underneath: what is done there stays.)
    fn slip_begin(&mut self) {
        if self.slip && self.is_playing() && self.slip_pos.is_none() && self.loaded() {
            self.slip_pos = Some(self.target_pos());
        }
    }

    /// The same for a loop about to start. (Not under SLIP REVERSE alone: that slip ends with the button, not the loop.)
    fn slip_begin_loop(&mut self) {
        if !self.slip_borrowed {
            self.slip_begin();
            self.slip_loop = self.slip_pos.is_some();
        }
    }

    fn slip_active(&self) -> bool {
        self.is_scratching() || self.in_backspin() || self.slip_loop || self.reverse || self.slip_hotcue.is_some()
    }

    /// Per control block: advance the shadow; when no slip action is left, continue from it.
    fn slip_control(&mut self, m: usize) {
        let Some(p) = self.slip_pos else { return };
        let mut p = (p + self.rate * m as f64).min(self.frames());
        if let Some((s, e)) = self.loop_.filter(|&(_, e)| !self.slip_loop && p >= e) {
            p = wrap_into(p, s, e); // (a loop that is no slip action holds the song as well)
        }
        if self.slip_active() {
            self.slip_pos = Some(p);
        } else {
            self.slip_pos = None;
            self.slip_hotcue = None;
            self.leave_loop_for(p); // (a loop called up elsewhere meanwhile: it stayed lit, and caught the deck later)
            self.jump(p);
            if self.slip_borrowed {
                self.slip_borrowed = false;
                self.slip = false;
            }
        }
    }

    // ----------------------------------------------------------- memory cues

    /// Store a memory cue (frames). Ignored when full or one is within 10 ms.
    fn memory_insert(&mut self, at: f64) {
        let at = at.clamp(0.0, self.frames());
        let tol = 0.01 * self.sr;
        let used = &self.memory[..self.memory_n];
        if self.memory_n >= MEMORY_CUES || used.iter().any(|m| (m - at).abs() <= tol) {
            return;
        }
        let i = used.iter().position(|&m| m > at).unwrap_or(self.memory_n);
        self.memory.copy_within(i..self.memory_n, i + 1);
        self.memory[i] = at;
        self.memory_n += 1;
    }

    fn memory_remove_near(&mut self, at: f64) {
        let tol = 0.01 * self.sr;
        if let Some(i) = self.memory[..self.memory_n].iter().position(|m| (m - at).abs() <= tol) {
            self.memory.copy_within(i + 1..self.memory_n, i);
            self.memory_n -= 1;
            self.memory[self.memory_n] = NO_CUE;
        }
    }

    pub fn memory_cue(&mut self, action: crate::command::MemoryAction, seconds: Option<f64>) {
        use crate::command::MemoryAction::*;
        if !self.loaded() {
            return;
        }
        let here = || if self.is_playing() { self.quantized(self.target_pos()) } else { self.cue_point };
        match action {
            Set => {
                let at = seconds.map(|s| s * self.sr).unwrap_or_else(here);
                self.memory_insert(at);
            }
            Delete => {
                let at = seconds.map(|s| s * self.sr).unwrap_or_else(here);
                self.memory_remove_near(at);
            }
            Clear => {
                self.memory = [NO_CUE; MEMORY_CUES];
                self.memory_n = 0;
            }
        }
    }

    /// CUE/LOOP CALL ◄ / ►: the previous / next memory cue becomes the cue point; the deck
    /// stops there (cue standby).
    pub fn call_cue(&mut self, direction: i8) {
        if !self.loaded() || self.memory_n == 0 || direction == 0 {
            return;
        }
        let tol = 0.01 * self.sr;
        // From the cue point when paused at it, else from the playhead.
        let here = self.target_pos();
        let from = if !self.is_playing() && (here - self.cue_point).abs() <= tol { self.cue_point } else { here };
        let used = &self.memory[..self.memory_n];
        let pick = if direction > 0 {
            used.iter().copied().find(|&m| m > from + tol)
        } else {
            used.iter().rev().copied().find(|&m| m < from - tol)
        };
        let Some(at) = pick else { return };
        self.motor = DeckMotor::Stopped;
        self.cue_point = at;
        self.loop_in_mark = None;
        self.go_to(at);
    }

    // ---------------------------------------------------------- instant double

    /// Instant double: take `src`'s track (already swapped in here by `load`), position, play
    /// state, tempo, cues and loop. Call right after `load` on a silent deck.
    pub fn copy_from(&mut self, src: &Deck) {
        self.rate = src.rate;
        self.range = src.range;
        self.keylock = src.keylock;
        self.key = src.key;
        self.auto_db = src.auto_db;
        self.lean_db = src.lean_db;
        self.trim_db = src.trim_db;
        self.trim_knob = src.trim_knob;
        (self.gain_s.value, self.gain_s.target) = (src.gain_s.value, src.gain_s.target);
        self.key_shift = src.key_shift;
        self.shift_step = src.shift_step;
        self.quantize = src.quantize;
        self.vinyl = src.vinyl;
        self.cue_point = src.cue_point;
        self.hotcues = src.hotcues;
        self.memory = src.memory;
        self.memory_n = src.memory_n;
        self.loop_ = src.loop_;
        self.loop_beats = src.loop_beats;
        self.loop_asked = src.loop_asked;
        self.last_loop = src.last_loop;
        self.active_loop = src.active_loop;
        self.active_loop_armed = src.active_loop_armed;
        self.reverse = src.reverse;
        self.jump(src.target_pos());
        if src.is_playing() {
            // In step with the source: no start ramp.
            self.motor = DeckMotor::Playing;
            self.motion = PlatterMotion::Motor;
            self.vel = self.goal();
            self.vel_prev = self.vel;
        }
        if !self.running {
            self.apply_pending();
        }
    }

    /// An instant double under key lock (after `copy_from` and the stems' copy) goes on from the source's
    /// stretcher as it stands: the two decks are one signal. Primed afresh it would play the same
    /// beats with other phases, and the pair would sum some 3 dB short, hollow like a phaser.
    pub fn copy_stretch(&mut self, src: &Deck) {
        #[cfg(feature = "keylock")]
        {
            let steady = src.running && src.using_stretch && src.stagger && self.stagger && src.st_next == src.clock_end;
            let calm = src.pending_jump.is_none() && src.pending_shift == 0.0 && !src.prime_wait && !src.tail_due && src.fade >= 1.0;
            if !steady || !calm || self.running || !self.is_playing() || !self.want_stretch() {
                return;
            }
            let (Some(st), Some(from)) = (self.stretch.as_mut(), src.stretch.as_ref()) else { return };
            st.copy_state(from);
            self.peak.copy_from(&src.peak);
            self.using_stretch = true;
            self.pending_resync = false;
            self.lat_shifted = src.lat_shifted;
            self.step_ring.copy_from_slice(&src.step_ring);
            (self.shift_cur, self.step_w) = (src.shift_cur, src.step_w);
            (self.pre_at, self.pre_n) = (0, 0);
            self.pos = src.pos;
            self.read_head = src.read_head;
            self.stretch_frac = src.stretch_frac;
            self.lat_hist.copy_from_slice(&src.lat_hist);
            (self.lat_head, self.lat_n, self.lat_tempo, self.lat_step) = (src.lat_head, src.lat_n, src.lat_tempo, src.lat_step);
            (self.head_xf_pos, self.head_xf_left, self.head_back) = (src.head_xf_pos, src.head_xf_left, src.head_back);
            self.tail.copy_from_slice(&src.tail);
            (self.tail_left, self.tail_tempo) = (src.tail_left, src.tail_tempo);
            self.st_next = src.st_next;
            self.ahead_tempo = src.ahead_tempo;
        }
        #[cfg(not(feature = "keylock"))]
        let _ = src;
    }

    pub fn set_keylock(&mut self, on: bool) {
        self.keylock = on;
        if !self.running {
            self.apply_pending();
        }
    }

    pub fn set_volume(&mut self, v: f64) {
        self.volume = v.clamp(0.0, 1.0);
    }
    pub fn set_fader_curve(&mut self, curve: crate::command::FaderCurve) {
        self.fader_curve = curve;
    }
    pub fn set_eq(&mut self, band: usize, v: f64) {
        self.eq[band] = v.clamp(0.0, 1.0);
        self.eq_s[band].set(eq_gain_in(self.eq[band], self.isolator));
        let flat = self.eq.iter().all(|&v| v == 0.5);
        self.eq_mix.set(if flat { 0.0 } else { 1.0 });
    }
    pub fn set_isolator(&mut self, on: bool) {
        self.mode_mix.set(if on { 1.0 } else { 0.0 });
        self.isolator = on;
        (0..3).for_each(|b| self.set_eq(b, self.eq[b]));
    }
    pub fn set_filter(&mut self, v: f64) {
        self.filter = v.clamp(0.0, 1.0);
        self.dj.set_knob(self.filter);
        self.side.dj.set_knob(self.filter);
    }
    pub fn set_filter_shape(&mut self, s: crate::djfilter::Shape) {
        self.dj.set_shape(s);
        self.side.dj.set_shape(s);
    }
    pub fn set_filter_character(&mut self, c: crate::djfilter::Character) {
        self.dj.set_character(c);
        self.side.dj.set_character(c);
    }
    pub fn set_pfl(&mut self, on: bool) {
        self.pfl = on;
    }

    pub fn hotcue(&mut self, index: usize, action: HotcueAction, seconds: Option<f64>) {
        if !self.loaded() || index >= 8 {
            return;
        }
        self.auto_cue_applied = false;
        match action {
            HotcueAction::Set => {
                let at = seconds.map(|s| s * self.sr).unwrap_or_else(|| self.quantized(self.target_pos()));
                self.hotcues[index] = at.clamp(0.0, self.frames());
            }
            HotcueAction::Trigger if !self.may_start() => {}
            HotcueAction::Trigger => {
                let h = self.hotcues[index];
                if h.is_nan() {
                    self.hotcues[index] = self.quantized(self.target_pos());
                } else if !self.is_playing() && self.hotcue_gate {
                    // Hot Cue Gate while paused (rekordbox Performance mode): play only while held.
                    if !self.is_scratching() {
                        self.motion = PlatterMotion::Motor;
                    }
                    self.clear_jog_observer();
                    self.stutter_active = false;
                    self.quant_hotcue = None;
                    self.leave_loop_for(h);
                    self.motor = DeckMotor::HotcueGate { index, origin: h };
                    self.jump(h);
                } else if self.is_playing() && self.quantize && !self.is_scratching() && !self.reverse {
                    // Quantized Hot Cue trigger while playing: snap to 1/4-beat grid cleanly.
                    // Preserve slip shadow when Slip mode is active so pad release returns to it.
                    self.quant_hotcue = None;
                    let engage_slip = self.slip && !self.slip_borrowed;
                    if let Some(g) = self.grid() {
                        let cur_p = self.target_pos();
                        let cur_beat = g.beat_at(cur_p);
                        const Q_STEP: f64 = 0.25;
                        let nearest_q = (cur_beat / Q_STEP).round() * Q_STEP;
                        let err_beats = cur_beat - nearest_q;
                        if err_beats < -1e-4 {
                            let fire_at = g.frame_at(nearest_q).clamp(0.0, self.frames());
                            if fire_at > cur_p + 0.5 && self.loop_.is_none_or(|(_, le)| fire_at < le) {
                                if engage_slip {
                                    self.slip_begin();
                                    self.slip_hotcue = Some(index);
                                }
                                self.quant_hotcue = Some((fire_at, h));
                                return;
                            }
                            if engage_slip {
                                self.slip_begin();
                                self.slip_hotcue = Some(index);
                            }
                            self.leave_loop_for(h);
                            self.jump(h);
                        } else if err_beats > 1e-4 {
                            if engage_slip {
                                self.slip_begin();
                                self.slip_hotcue = Some(index);
                            }
                            let target = self.beats_from(h, err_beats).clamp(0.0, self.frames());
                            self.leave_loop_for(target);
                            self.jump(target);
                        } else {
                            if engage_slip {
                                self.slip_begin();
                                self.slip_hotcue = Some(index);
                            }
                            self.leave_loop_for(h);
                            self.jump(h);
                        }
                    } else {
                        if engage_slip {
                            self.slip_begin();
                            self.slip_hotcue = Some(index);
                        }
                        self.leave_loop_for(h);
                        self.jump(h);
                    }
                    self.play();
                } else {
                    self.loop_in_mark = None;
                    self.quant_hotcue = None;
                    let to = self.on_the_beat(h);
                    self.leave_loop_for(h);
                    if self.slip && self.is_playing() && !self.slip_borrowed {
                        // Slip + Hot Cue: preserve shadow playhead while held, snap back on release.
                        self.slip_begin();
                        self.slip_hotcue = Some(index);
                        self.jump(to);
                    } else {
                        self.go_to(to);
                        self.play();
                    }
                }
            }
            HotcueAction::Release => {
                if self.slip_hotcue == Some(index) {
                    self.slip_hotcue = None;
                }
                if let DeckMotor::HotcueGate { index: gate_idx, origin } = self.motor {
                    if gate_idx == index {
                        self.motor = DeckMotor::Stopped;
                        if !self.is_scratching() {
                            self.motion = PlatterMotion::Motor;
                        }
                        self.jump(origin);
                    }
                }
            }
            HotcueAction::Clear => {
                self.hotcues[index] = NO_CUE;
                if self.slip_hotcue == Some(index) {
                    self.slip_hotcue = None;
                }
                if matches!(self.motor, DeckMotor::HotcueGate { index: gate_idx, .. } if gate_idx == index) {
                    self.motor = DeckMotor::Stopped;
                    if !self.is_scratching() {
                        self.motion = PlatterMotion::Motor;
                    }
                }
            }
        }
    }

    /// A jump to `h` in time: with quantize on a playing deck keeps its place in the beat (pressed a little early or
    /// late, it lands as much before or after the beat at `h`), so the beat goes on through the jump.
    fn on_the_beat(&self, h: f64) -> f64 {
        let Some(g) = self.grid().filter(|_| self.quantize && self.is_playing() && !self.is_scratching()) else { return h };
        let p = self.target_pos();
        let off = g.beat_at(p) - g.beat_at(g.nearest_beat(p));
        let to = g.offset_by(g.nearest_beat(h), off);
        match self.loop_ {
            Some((s, e)) if h >= s - 0.03 * self.sr && h < e => wrap_into(to, s, e),
            _ if to < 0.0 => g.offset_by(to, 1.0),
            _ => to,
        }
    }

    /// Where a beat loop pressed now starts: with quantize on, on the nearest beat; else here. (On a whole frame, just
    /// behind: a hand that holds the deck there settles by less than a frame, and must not fall out of the loop's start.)
    fn loop_start(&self) -> f64 {
        let p = self.target_pos();
        if self.quantize && self.grid().is_some() { self.quantized(p) } else { (p.floor() - 1.0).max(0.0) }
    }

    /// Beat loop of `beats` beats (0 = exit). Starts here; with quantize on, on the nearest beat of the grid.
    pub fn set_loop(&mut self, beats: f64) {
        if !self.loaded() {
            return;
        }
        self.loop_adjust = None;
        self.quant_hotcue = None;
        let was = self.loop_;
        self.loop_in_mark = None;
        if beats <= 0.0 {
            if let Some((s, e)) = self.loop_ {
                self.last_loop = Some((s, e, self.loop_beats));
            }
            self.end_loop();
            self.loop_changed(was);
            return;
        }
        // Past the end of the track the deck would stop before it ever came round: the longest that fits.
        let from = self.loop_.map(|l| l.0).unwrap_or_else(|| self.loop_start());
        let asked = beats;
        let mut beats = beats;
        while beats > 1.0 / 32.0 && self.beats_from(from, beats) > self.frames() {
            beats /= 2.0;
        }
        if self.loop_.is_some() && (self.loop_beats - beats).abs() < 1e-9 {
            return;
        }
        self.loop_asked = if beats < asked { asked } else { 0.0 };
        if let Some((s, _)) = self.loop_ {
            self.loop_ = Some((s, self.beats_from(s, beats)));
        } else {
            self.slip_begin_loop();
            let start = from;
            self.loop_ = Some((start, self.beats_from(start, beats)));
            if self.reverse {
                self.loop_beats = beats;
                self.loop_behind();
            }
        }
        // [crashproof] a loop must span at least a few frames: with e == s (a tiny `beats`, or a position so large
        // that adding the loop length rounds away) the old `while read_head >= e { read_head -= e - s }` never ended,
        // on the audio thread, holding the core lock (found by ffi/tests/crashproof.rs).
        if let Some((s, e)) = self.loop_ {
            if !(s.is_finite() && e.is_finite() && e - s >= MIN_LOOP_FRAMES) {
                self.end_loop();
                return;
            }
        }
        self.loop_beats = beats;
        if let Some((s, e)) = self.loop_ {
            self.last_loop = Some((s, e, beats));
        }
        // Already past the end (e.g. shrinking the loop): wrap back in.
        if let Some((s, e)) = self.loop_ {
            let p = self.target_pos();
            if p >= e {
                self.jump(wrap_into(p, s, e));
            }
            self.loop_changed(was);
        }
    }

    /// Beat phase in [0, 1) at the current position, if the track has a grid.
    pub fn beat_phase(&self) -> Option<f64> {
        Some(self.grid()?.phase(self.target_pos()))
    }

    /// Shift the position by `beats` of this deck's grid (phase sync).
    pub fn shift_beats(&mut self, beats: f64) {
        if self.bpm().is_some() {
            let p = self.target_pos();
            self.shift(self.beats_from(p, beats) - p);
        }
    }

    // ----------------------------------------------------------------- render

    /// Render `n` frames (interleaved stereo into `out`): transport + tempo + EQ + filter,
    /// before the channel fader.
    pub fn render(&mut self, out: &mut [f32], n: usize) {
        self.render_lanes(out, n, None, None);
    }

    /// Speed the motor is driving towards (× normal, signed).
    fn goal(&self) -> f64 {
        if self.is_motor_active() {
            let t = self.tempo();
            if self.reverse {
                -t
            } else {
                t
            }
        } else {
            0.0
        }
    }

    /// A vinyl start/brake/release ramp is still in its constant-acceleration part.
    fn ramping(&self) -> bool {
        self.motion.ramp_time() > 0.0 && (self.goal() - self.vel).abs() > RAMP_SNAP
    }

    /// Wants sound: playing, previewing, held/scratched, backspinning, coasting under the brake, or CDJ jog stutter.
    fn want_running(&self) -> bool {
        let motor = self.is_motor_active() && self.tempo() > 1e-4;
        let coasting = !motor && self.motion.ramp_time() > 0.0 && self.vel != 0.0;
        let stuttering = !self.is_motor_active() && self.motion.stutter_ttl() > 0.0;
        self.loaded() && (motor || self.is_scratching() || self.in_backspin() || coasting || stuttering)
    }

    fn control(&mut self, m: usize) {
        let dt = m as f64 / self.sr;
        if self.post_release_nudge_guard_s > 0.0 {
            self.post_release_nudge_guard_s = (self.post_release_nudge_guard_s - dt).max(0.0);
        }
        if self.stretch_holdoff_s > 0.0 {
            self.stretch_holdoff_s = (self.stretch_holdoff_s - dt).max(0.0);
        }
        self.slip_control(m);
        if self.unload_at_rest && !self.want_running() {
            self.unload_at_rest = false;
            self.pending_unload = true;
            self.forget_jump();
        }
        // Active Loop auto-engage when the playhead enters the saved loop region.
        if let Some((as_, ae, ab)) = self.active_loop {
            let p = self.target_pos();
            if self.loop_.is_none() {
                if p < as_ || p >= ae {
                    self.active_loop_armed = true;
                } else if self.is_playing() && self.active_loop_armed {
                    self.active_loop_armed = false;
                    self.slip_begin();
                    self.loop_ = Some((as_, ae));
                    self.loop_beats = ab;
                    self.last_loop = Some((as_, ae, ab));
                    self.loop_changed(None);
                }
            }
        }
        // Scheduled quantized Hot Cue trigger: fire cleanly on the 1/4-beat grid tick.
        if let Some((fire_at, target)) = self.quant_hotcue {
            if !self.is_playing() || self.is_scratching() || self.reverse || !self.quantize || self.pending_load.is_some() || self.pending_unload {
                self.quant_hotcue = None;
            } else if self.pos + 0.5 * m as f64 * self.tempo() >= fire_at {
                self.quant_hotcue = None;
                self.leave_loop_for(target);
                self.jump(target);
            }
        }
        // CDJ paused jog frame-stutter timer.
        if self.is_motor_active() || self.is_scratching() || self.in_backspin() || self.pending_load.is_some() || self.pending_unload {
            if matches!(self.motion, PlatterMotion::Stutter { .. }) {
                self.motion = PlatterMotion::Motor;
            }
            self.stutter_active = false;
        } else if let PlatterMotion::Stutter { ttl_frames } = self.motion {
            let next = (ttl_frames - m as f64).max(0.0);
            self.motion = if next > 0.0 { PlatterMotion::Stutter { ttl_frames: next } } else { PlatterMotion::Motor };
        }
        if self.hold > 0.0 {
            if self.hold >= 0.5 * m as f64 && self.want_running() && !self.is_scratching() {
                self.hold -= m as f64;
                self.fade_target = 0.0;
                if self.fade <= 0.0 {
                    (self.running, self.vel, self.xf_left, self.tail_left) = (false, 0.0, 0, 0);
                    self.apply_pending();
                }
                self.bend_and_speed(m);
                return;
            }
            self.hold = 0.0;
        }
        // The same under key lock: the stretcher starts over at the new place, under a short crossfade
        // from the old one. With no priming left in this callback, play on and land a callback
        // later, at the place the jump would have reached by then.
        if self.running
            && self.using_stretch
            && self.stagger
            && self.fade >= 1.0
            && self.fade_target >= 1.0
            && (self.pending_jump.is_some() || self.pending_shift != 0.0)
            && self.pending_load.is_none()
            && !self.pending_unload
            && self.want_stretch()
            && self.want_running()
        {
            if self.may_prime(1) {
                self.apply_pending();
                self.tail_due = true;
            } else if let Some(p) = self.pending_jump {
                let q = p + m as f64 * self.tempo();
                self.pending_jump = Some(match self.loop_ {
                    Some((s, e)) if p < e && q >= e => wrap_into(q, s, e),
                    _ => q.min(self.frames()),
                });
            }
            self.bend_and_speed(m);
            return;
        }
        #[cfg(feature = "keylock")]
        if self.switch_path(m) {
            return;
        }
        // Jumps while playing on the varispeed path: splice with a short crossfade instead of
        // dipping to silence (no gap, no click).
        if self.running
            && !self.using_stretch
            && self.fade >= 1.0
            && self.fade_target >= 1.0
            && (self.pending_jump.is_some() || self.pending_shift != 0.0)
            && self.pending_load.is_none()
            && !self.pending_unload
            && self.want_stretch() == self.using_stretch
            && self.want_running()
            && !self.legacy_interp
        {
            if self.xf_left > 0 {
                // One splice at a time: a second within the 3 ms cut the first one's fade off, a click. It lands when
                // that is done, at the place the jump would have reached by then.
                if let Some(p) = self.pending_jump {
                    let q = p + m as f64 * self.vel;
                    self.pending_jump = Some(match self.loop_ {
                        Some((s, e)) if p < e && q >= e => wrap_into(q, s, e),
                        _ => q.clamp(0.0, self.frames()),
                    });
                }
                self.bend_and_speed(m);
                return;
            }
            let old = self.pos;
            self.apply_pending();
            self.start_xfade(old);
        }
        let dip = self.pending_jump.is_some()
            || self.pending_shift != 0.0
            || self.pending_load.is_some()
            || self.pending_unload
            || self.pending_resync
            || self.want_stretch() != self.using_stretch;
        if !self.running {
            self.apply_pending();
            if self.want_running() {
                self.running = true;
                self.fade = 0.0;
                self.fade_target = 1.0;
            }
        } else {
            self.fade_target = if dip || !self.want_running() { 0.0 } else { 1.0 };
            if self.fade <= 0.0 && self.fade_target == 0.0 {
                self.apply_pending();
                if self.want_running() {
                    self.fade_target = 1.0;
                } else {
                    self.running = false;
                    self.vel = 0.0;
                    self.xf_left = 0;
                    self.stutter_active = false;
                }
            }
        }
        self.bend_and_speed(m);
    }

    /// Key lock on or off (or a hand on the platter, reverse) while playing: the new path comes in under a
    /// short crossfade from the old one, where the deck used to dip to silence for 8 ms. With no FFT burst
    /// left in this callback the old path plays on and the switch lands a callback later.
    #[cfg(feature = "keylock")]
    fn switch_path(&mut self, m: usize) -> bool {
        let to_stretch = self.want_stretch();
        if !self.running
            || to_stretch == self.using_stretch
            || !self.stagger
            || self.legacy_interp
            || self.fade < 1.0
            || self.fade_target < 1.0
            || self.pending_load.is_some()
            || self.pending_unload
            || !self.want_running()
            || self.lanes_on()
        {
            return false;
        }
        let ready = if to_stretch { self.may_prime(0) && self.xf_left == 0 && self.tail_left == 0 } else { self.primes_left > 0 };
        if !ready && !self.is_scratching() {
            self.bend_and_speed(m);
            return true;
        }
        if to_stretch {
            self.vari_tail();
        } else {
            self.primes_left = self.primes_left.saturating_sub(1);
            self.take_tail(None, [0; crate::fx::LANES]);
        }
        self.apply_pending();
        self.tail_left = self.xf_len;
        self.tail_ready = to_stretch;
        self.bend_and_speed(m);
        true
    }

    /// What varispeed plays next, kept to fade out under the stretcher.
    #[cfg(feature = "keylock")]
    fn vari_tail(&mut self) {
        let Some(track) = self.track.as_ref() else { return };
        let set = if self.stems.active() { self.stems.set.as_deref() } else { None };
        let co = self.stems.coefs();
        for f in 0..self.xf_len {
            let mut p = self.pos + f as f64 * self.vel;
            if let Some((ls, le)) = self.loop_ {
                if self.vel > 0.0 && self.pos < le && p >= le {
                    p = wrap_into(p, ls, le);
                } else if self.vel < 0.0 && self.pos >= ls && p < ls {
                    p = wrap_into(p, ls, le);
                }
            }
            let y = match set {
                Some(st) => crate::stems::read(&self.sinc, &track.samples, st, &co, track.frames, p, self.vel, &mut self.taps),
                None => interp::read(&self.sinc, &track.samples, track.frames, p, self.vel, &mut self.taps),
            };
            self.tail[2 * f..2 * f + 2].copy_from_slice(&y);
        }
    }

    /// The old place (or the old path) fading out under what plays now.
    fn mix_tail(&mut self, chunk: &mut [f32], m: usize) {
        for f in 0..m.min(self.tail_left) {
            let g = fade_in(1.0 - self.tail_left as f32 / self.xf_len as f32);
            let o = self.xf_len - self.tail_left;
            for c in 0..2 {
                let old = self.tail[2 * o + c];
                chunk[2 * f + c] = old + (chunk[2 * f + c] - old) * g;
            }
            self.tail_left -= 1;
        }
    }

    /// The rest of a control block: nudge, platter speed.
    fn bend_and_speed(&mut self, m: usize) {
        // Nudge decays back to the set tempo (~60 ms).
        if self.bend != 0.0 {
            self.bend *= (-(m as f64) / (0.06 * self.sr)).exp();
            if self.bend.abs() < 1e-5 {
                self.bend = 0.0;
            }
        }
        self.update_speed(m);
    }

    /// Platter physics for one control block: sets `vel_prev` → `vel`.
    fn update_speed(&mut self, m: usize) {
        self.vel_prev = self.vel;
        let dt = m as f64 / self.sr;
        if self.is_scratching() {
            if self.touch_residual != 0.0 {
                let r0 = self.touch_residual;
                let dec = dt / self.vinyl.touch.max(1e-6);
                let r1 = if r0 > 0.0 { (r0 - dec).max(0.0) } else { (r0 + dec).min(0.0) };
                self.scratch_target += 0.5 * (r0 + r1) * m as f64;
                self.touch_residual = r1;
            }
            self.update_est_vel(dt, true);
            let idle_frames = if self.has_burst {
                self.clock_now.saturating_sub(self.last_burst_frame) as f64
            } else {
                f64::INFINITY
            };
            let pred_off = self.est_vel * idle_frames.min(BURST_GRACE_S * self.sr);
            // Keep enough headroom that a fast 1-rev whip (1.8 s) never drops real platter travel;
            // only clamp extreme runaway windup above MAX_SCRATCH.
            let max_lag = 2.0 * self.sr;
            let err = (self.scratch_target + pred_off) - self.pos;
            if err > max_lag {
                self.scratch_target -= err - max_lag;
            } else if err < -max_lag {
                self.scratch_target += -max_lag - err;
            }
            let pred = self.scratch_target + pred_off;
            if !self.has_burst && self.touch_residual == 0.0 {
                // Holding the platter still (instant vinyl.touch == 0): decay monotonically to 0
                // without spring-back overshoot or reverse velocity.
                let k = 1.0 - (-dt / SCRATCH_VEL_TAU_S).exp();
                self.scratch_vel *= 1.0 - k;
                if self.scratch_vel.abs() < 1e-4 {
                    self.scratch_vel = 0.0;
                    self.scratch_target = self.pos;
                }
            } else {
                let pos_corr = (pred - self.pos) / (POS_CORR_TAU_S * self.sr);
                let want_vel = (self.est_vel + pos_corr).clamp(-MAX_SCRATCH, MAX_SCRATCH);
                let k = 1.0 - (-dt / SCRATCH_VEL_TAU_S).exp();
                self.scratch_vel += (want_vel - self.scratch_vel) * k;
            }
            self.vel = if self.running { self.scratch_vel } else { 0.0 };
            return;
        }
        if self.in_backspin() {
            if self.pos <= 0.0 {
                self.pos = 0.0;
                self.exit_backspin(true);
                return;
            }
            let idle_frames = if self.has_burst {
                self.clock_now.saturating_sub(self.last_burst_frame) as f64
            } else {
                f64::INFINITY
            };
            if idle_frames <= BACKSPIN_TICK_GRACE_S * self.sr {
                self.update_est_vel(dt, false);
                let want_vel = self.est_vel.clamp(-MAX_SCRATCH, 0.0);
                let k = 1.0 - (-dt / SCRATCH_VEL_TAU_S).exp();
                self.vel += (want_vel - self.vel) * k;
            } else {
                if self.vinyl.release > 0.0 {
                    let step = dt / self.vinyl.release;
                    self.vel = (self.vel + step).min(0.0);
                } else {
                    let k = 1.0 - (-dt / BACKSPIN_DECEL_TAU_S).exp();
                    self.vel += (0.0 - self.vel) * k;
                }
                self.est_vel = self.vel;
            }
            if self.vel > BACKSPIN_EXIT_VEL {
                self.exit_backspin(false);
            }
            return;
        }
        if !self.running {
            self.vel = 0.0;
            self.vel_prev = 0.0;
            return;
        }
        let goal = self.goal();
        if self.using_stretch {
            self.vel = goal;
            self.vel_prev = goal;
            return;
        }
        let ramp_t = self.motion.ramp_time();
        if self.sync_drive && self.is_motor_active() && (goal - self.vel).abs() <= RAMP_SNAP {
            // [sync] The sync loop sets a smooth rate every block: play it as commanded (the
            // varispeed interpolates across the control block), no extra glide lag.
            self.motion = PlatterMotion::Motor;
            self.vel = goal;
            return;
        }
        if !self.is_motor_active() && ramp_t <= 0.0 {
            // Instant stop (no brake): keep turning through the 4 ms fade-out, as before.
            return;
        }
        let d = goal - self.vel;
        if d.abs() <= RAMP_SNAP || ramp_t <= 0.0 && d.abs() > RAMP_SNAP {
            if ramp_t <= 0.0 && d.abs() > RAMP_SNAP {
                // Instant (no vinyl ramp): a step in speed, as before.
                self.vel = goal;
                self.vel_prev = goal;
            } else {
                // Final glide (and pitch-fader moves): exponential, ~8 ms.
                let k = 1.0 - (-dt / GLIDE_S).exp();
                self.vel += d * k;
                if (goal - self.vel).abs() < 1e-7 {
                    self.vel = goal;
                    self.motion = PlatterMotion::Motor;
                }
            }
        } else {
            // Constant acceleration: 1× per `ramp_t` seconds.
            let step = dt / ramp_t;
            self.vel += d.signum() * step.min(d.abs());
        }
        if goal == 0.0 && (self.vel.abs() < 1e-4) {
            self.vel = 0.0;
            self.motion = PlatterMotion::Motor;
        }
    }

    fn start_xfade(&mut self, old_pos: f64) {
        if self.legacy_interp {
            return; // old behaviour: hard splice
        }
        self.wrap_late = 0.0;
        self.xf_pos = old_pos;
        let max_len = self
            .loop_
            .map(|(ls, le)| ((le - ls) * 0.5).floor().max(4.0) as usize)
            .unwrap_or(self.xf_len);
        self.xf_left = self.xf_len.min(max_len);
        self.xf_total = self.xf_left;
    }

    fn tempo(&self) -> f64 {
        (self.rate * (1.0 + self.bend)).clamp(0.0, MAX_TEMPO)
    }

    fn apply_fade(
        &mut self,
        chunk: &mut [f32],
        m: usize,
        offset: usize,
        lanes: bool,
        mut stem_lanes: Option<&mut [StemLane; crate::fx::LANES]>,
    ) {
        if self.fade == 1.0 && self.fade_target == 1.0 {
            return;
        }
        let f0 = self.fade;
        for f in 0..m {
            if self.fade < self.fade_target {
                self.fade = (self.fade + self.fade_step).min(self.fade_target);
            } else if self.fade > self.fade_target {
                self.fade = (self.fade - self.fade_step).max(self.fade_target);
            }
            // Raised-cosine shape for the ramp.
            let g = 0.5 - 0.5 * (std::f32::consts::PI * self.fade).cos();
            chunk[2 * f] *= g;
            chunk[2 * f + 1] *= g;
        }
        if lanes {
            if let Some(sl) = stem_lanes.as_deref_mut() {
                // [fx] The lanes dip with the deck (same curve, replayed).
                for k in 0..crate::fx::LANES {
                    if self.lane_mask[k] == 0 {
                        continue;
                    }
                    let dst = &mut sl[k].buf[2 * offset..2 * (offset + m)];
                    let mut fv = f0;
                    for f in 0..m {
                        if fv < self.fade_target {
                            fv = (fv + self.fade_step).min(self.fade_target);
                        } else if fv > self.fade_target {
                            fv = (fv - self.fade_step).max(self.fade_target);
                        }
                        let g = 0.5 - 0.5 * (std::f32::consts::PI * fv).cos();
                        dst[2 * f] *= g;
                        dst[2 * f + 1] *= g;
                    }
                }
            }
        }
    }

    fn end_of_track(&mut self) {
        if self.reverse && self.slip_pos.is_some() {
            return; // backwards into the start with slip on: the song goes on underneath, wait for it
        }
        self.motor = DeckMotor::Stopped;
    }

    /// CDJ-mode paused jog audition: loops a ~13.3 ms (1/75 s) CD frame around `stutter_anchor`
    /// with overlap crossfading so the DJ can cue transients by ear with zero clicks and zero heap allocs.
    fn render_stutter(&mut self, chunk: &mut [f32], m: usize) {
        let Some(track) = self.track.as_ref() else {
            chunk.fill(0.0);
            return;
        };
        let s = &track.samples;
        let frames = track.frames;
        let frame_len = (self.sr / 75.0).round().max(64.0);
        let xf = (0.002 * self.sr).min(frame_len * 0.25).max(1.0);
        let stems = if self.stems.active() && !self.legacy_interp { self.stems.set.as_deref() } else { None };
        let co = if stems.is_some() { self.stems.coefs() } else { [1.0, 0.0, 0.0, 0.0] };
        let sample_at = |p: f64| -> [f32; 2] {
            if p < 0.0 {
                return [0.0, 0.0];
            }
            let i = p as usize;
            if i >= frames {
                return [0.0, 0.0];
            }
            match stems {
                Some(st) => crate::stems::frame(s, st, &co, i),
                None => [s[2 * i], s[2 * i + 1]],
            }
        };
        let xf_len = self.stutter_xf_len.max(1) as f32;
        for f in 0..m {
            let ph = self.stutter_phase;
            let a = sample_at(self.stutter_anchor + ph);
            let mut y = if ph < xf {
                let b = sample_at(self.stutter_anchor + frame_len + ph);
                let g = fade_in((ph / xf) as f32);
                [b[0] + (a[0] - b[0]) * g, b[1] + (a[1] - b[1]) * g]
            } else {
                a
            };
            if self.stutter_xf_left > 0 {
                let old = sample_at(self.stutter_old_pos);
                let g = fade_in(1.0 - self.stutter_xf_left as f32 / xf_len);
                y = [old[0] + (y[0] - old[0]) * g, old[1] + (y[1] - old[1]) * g];
                self.stutter_old_pos += 1.0;
                self.stutter_xf_left -= 1;
            }
            chunk[2 * f] = y[0];
            chunk[2 * f + 1] = y[1];
            self.stutter_phase += 1.0;
            if self.stutter_phase >= frame_len {
                self.stutter_phase -= frame_len;
            }
        }
    }

    fn render_vari(&mut self, chunk: &mut [f32], m: usize, lanes: bool) {
        let track = match &self.track {
            Some(t) => t.clone(),
            None => {
                chunk.fill(0.0);
                return;
            }
        };
        let s = &track.samples;
        let frames = track.frames;
        let ff = frames as f64;
        // Stems: mix at the source with ramping gains (None = the plain mix, bit-exact paths).
        let stems = if self.stems.active() && !self.legacy_interp { self.stems.set.clone() } else { None };
        // [fx] Stem lanes: read the four sources once, split off each lane's stems.
        let lset = if lanes { self.stems.set.clone() } else { None };
        let (v0, v1) = (self.vel_prev, self.vel);
        let mut ended = false;
        for f in 0..m {
            // Speed changes smoothly inside the block (no per-block steps in pitch).
            let step = if self.legacy_interp { v1 } else { v0 + (v1 - v0) * (f + 1) as f64 / m as f64 };
            let p = self.pos;
            if let Some(st) = &lset {
                let co = self.stems.advance();
                let g = self.stems.gains();
                let mut raw = if step == 1.0 && p.fract() == 0.0 {
                    let i = p as usize;
                    if i < frames { crate::stems::frame_raw(s, st, i) } else { [[0.0; 2]; 4] }
                } else {
                    interp::read_stems_raw(&self.sinc, s, st, frames, p, step, &mut self.taps)
                };
                if self.xf_left > 0 {
                    let old = interp::read_stems_raw(&self.sinc, s, st, frames, self.xf_pos, step, &mut self.taps);
                    let xl = self.xf_total.max(1) as f32;
                    let gx = 1.0 - self.xf_left as f32 / xl;
                    let gx = 0.5 - 0.5 * (std::f32::consts::PI * gx).cos();
                    for k in 0..4 {
                        for c in 0..2 {
                            raw[k][c] = old[k][c] + (raw[k][c] - old[k][c]) * gx;
                        }
                    }
                    self.xf_pos += step;
                    self.xf_left -= 1;
                }
                let mut y = crate::stems::combine(&co, &raw);
                let mut taken = 0u8;
                for k in 0..crate::fx::LANES {
                    let mask = self.lane_mask[k];
                    if mask == 0 {
                        continue;
                    }
                    let t = crate::stems::combine(&crate::stems::target_coefs(mask, &g), &raw);
                    self.lane_buf[k][2 * f] = t[0];
                    self.lane_buf[k][2 * f + 1] = t[1];
                    taken |= mask;
                }
                if taken != 0 {
                    let t_all = crate::stems::combine(&crate::stems::target_coefs(taken, &g), &raw);
                    y[0] -= t_all[0];
                    y[1] -= t_all[1];
                }
                chunk[2 * f] = y[0];
                chunk[2 * f + 1] = y[1];
            } else {
            let co = if stems.is_some() { self.stems.advance() } else { [1.0, 0.0, 0.0, 0.0] };
            let mut y = if let Some(st) = &stems {
                if step == 1.0 && p.fract() == 0.0 {
                    let i = p as usize;
                    if i < frames {
                        crate::stems::frame(s, st, &co, i)
                    } else {
                        [0.0, 0.0]
                    }
                } else {
                    interp::read_stems(&self.sinc, s, st, &co, frames, p, step, &mut self.taps)
                }
            } else if step == 1.0 && p.fract() == 0.0 {
                // Plain playback on whole frames: bit-exact.
                let i = p as usize;
                if i < frames {
                    [s[2 * i], s[2 * i + 1]]
                } else {
                    [0.0, 0.0]
                }
            } else if self.legacy_interp {
                let i = p.floor() as i64;
                let t = (p - i as f64) as f32;
                let get = |i: i64, c: usize| if i < 0 || i >= frames as i64 { 0.0 } else { s[i as usize * 2 + c] };
                let h = |c| crate::dsp::hermite(get(i - 1, c), get(i, c), get(i + 1, c), get(i + 2, c), t);
                [h(0), h(1)]
            } else {
                interp::read(&self.sinc, s, frames, p, step, &mut self.taps)
            };
            if self.xf_left > 0 {
                // Raised-cosine crossfade from the old read position (which keeps playing on).
                let old = match &stems {
                    Some(st) => interp::read_stems(&self.sinc, s, st, &co, frames, self.xf_pos, step, &mut self.taps),
                    None => interp::read(&self.sinc, s, frames, self.xf_pos, step, &mut self.taps),
                };
                let g = 1.0 - self.xf_left as f32 / self.xf_total.max(1) as f32;
                let g = 0.5 - 0.5 * (std::f32::consts::PI * g).cos();
                y = [old[0] + (y[0] - old[0]) * g, old[1] + (y[1] - old[1]) * g];
                self.xf_pos += step;
                self.xf_left -= 1;
            }
            chunk[2 * f] = y[0];
            chunk[2 * f + 1] = y[1];
            }
            self.pos += step;
            if let Some((ls, le)) = self.loop_ {
                if step > 0.0 && self.pos >= le && p < le + self.wrap_late {
                    if self.xf_left > 0 {
                        // (Still fading from another splice: play on past the end and go back when that is done, by the
                        // same length, so the beat stays. Never far: the fade is 3 ms.)
                        self.wrap_late = self.pos - le + step;
                        continue;
                    }
                    let old = self.pos;
                    self.pos -= le - ls;
                    self.scratch_target -= le - ls; // (the hand goes round with it)
                    self.start_xfade(old);
                } else if step < 0.0 && self.pos < ls && p >= ls - self.wrap_late {
                    // Reverse or scratching back through the loop start: wrap to the end.
                    if ls - self.pos < 1e-6 {
                        // (The last breath of a hand that rests: it stands on the first beat. Thrown to the end it stood on
                        // the very edge, and PLAY went on past the loop.)
                        self.pos = ls;
                        continue;
                    }
                    if self.xf_left > 0 && self.pos + step > 0.0 {
                        self.wrap_late = ls - self.pos - step; // (as above)
                        continue;
                    }
                    let old = self.pos;
                    self.pos += le - ls;
                    self.scratch_target += le - ls;
                    self.start_xfade(old);
                }
            }
            if self.in_backspin() && step < 0.0 {
                // Pre-ramp smoothly over the last 32 samples before pos == 0 so crossing at f == 0 never clicks.
                let ramp_frames = 32.0 * (-step).max(1.0);
                if self.pos < ramp_frames {
                    let u = (self.pos / ramp_frames).clamp(0.0, 1.0) as f32;
                    let g = 0.5 - 0.5 * (std::f32::consts::PI * u).cos();
                    chunk[2 * f] *= g;
                    chunk[2 * f + 1] *= g;
                    if lanes {
                        for k in 0..crate::fx::LANES {
                            if self.lane_mask[k] != 0 {
                                self.lane_buf[k][2 * f] *= g;
                                self.lane_buf[k][2 * f + 1] *= g;
                            }
                        }
                    }
                }
            }
            if self.pos >= ff {
                self.pos = ff;
                self.scratch_target = ff;
                ended = true;
            } else if self.pos < 0.0 {
                self.pos = 0.0;
                self.scratch_target = 0.0;
                if self.in_backspin() {
                    // Short cosine fade-out (up to 32 frames) across chunk and active stem lanes.
                    let ramp = (f + 1).min(32);
                    let start = (f + 1) - ramp;
                    for r in 0..ramp {
                        let u = (r + 1) as f32 / ramp as f32;
                        let g = 0.5 + 0.5 * (std::f32::consts::PI * u).cos();
                        let idx = start + r;
                        chunk[2 * idx] *= g;
                        chunk[2 * idx + 1] *= g;
                        if lanes {
                            for k in 0..crate::fx::LANES {
                                if self.lane_mask[k] != 0 {
                                    self.lane_buf[k][2 * idx] *= g;
                                    self.lane_buf[k][2 * idx + 1] *= g;
                                }
                            }
                        }
                    }
                    self.exit_backspin(true);
                    if f + 1 < m {
                        chunk[2 * (f + 1)..2 * m].fill(0.0);
                        if lanes {
                            for k in 0..crate::fx::LANES {
                                if self.lane_mask[k] != 0 {
                                    self.lane_buf[k][2 * (f + 1)..2 * m].fill(0.0);
                                }
                            }
                        }
                    }
                    break;
                }
                if self.reverse && !self.is_scratching() {
                    ended = true;
                }
            }
        }
        if ended && !self.is_scratching() {
            self.end_of_track();
            if self.motion.ramp_time() > 0.0 {
                // Hit the end while coasting: stop dead (with the usual fade).
                self.motion = PlatterMotion::Motor;
            }
        }
        // Keep `track` alive only for this block: the deck still owns its own Arc.
        drop(track);
        drop(stems);
        drop(lset);
    }

    #[cfg(not(feature = "keylock"))]
    fn prime_stretch(&mut self, _stem_lanes: Option<&mut [StemLane; crate::fx::LANES]>) {}
    #[cfg(not(feature = "keylock"))]
    fn render_stretch(
        &mut self,
        chunk: &mut [f32],
        m: usize,
        offset: usize,
        lanes: bool,
        _cur_mask: [u8; crate::fx::LANES],
        mut stem_lanes: Option<&mut [StemLane; crate::fx::LANES]>,
    ) {
        self.render_vari(chunk, m, lanes);
        if lanes {
            if let Some(sl) = stem_lanes.as_deref_mut() {
                for k in 0..crate::fx::LANES {
                    if self.lane_mask[k] != 0 {
                        sl[k].buf[2 * offset..2 * (offset + m)].copy_from_slice(&self.lane_buf[k][..2 * m]);
                        sl[k].active = true;
                        sl[k].deck = self.index;
                    }
                }
            }
        }
    }

    /// [sound] What the peak stage lets through: the track's own largest sample, but no more than full scale
    /// (before gain, trim, EQ and filter, which come after it; with stems muted or lowered the sound is below it
    /// and passes untouched). Full scale because a file's few samples above it (an MP3's overshoot, one stray
    /// peak) are no licence for the stretcher to put every hit there: with the file's peak alone the limiter got
    /// no relief on such tracks. Measured against percentiles of the file's samples in
    /// tests/keylock_quality.rs `ceilings`: this one brings the limiter back to what it does without key lock.
    fn peak_ceiling(&self) -> f32 {
        match &self.track {
            Some(_) if self.keylock_peak && self.keylock_ceiling > 0.0 => self.keylock_ceiling,
            Some(t) if self.keylock_peak => t.peak.clamp(1e-3, 1.0),
            _ => f32::MAX,
        }
    }

    /// Latency between the stretcher's read head and what is audible, in source frames, at a
    /// constant `tempo` (priming).
    fn stretch_latency(&self, tempo: f64) -> f64 {
        self.in_lat * self.shift_step + self.out_lat * tempo
    }

    /// [sync] Latency from the stretcher's recent history: the output now was synthesised
    /// `out_lat` output frames ago, from input `in_lat` behind the read head as it was then. So
    /// it is the input consumed over the last `out_lat` output frames (at whatever tempos they
    /// ran), plus `in_lat`. Equals `stretch_latency(tempo)` at a steady tempo; stays continuous
    /// (no jumps in `pos`) when the tempo changes every block, as under sync.
    fn stretch_latency_hist(&self, tempo: f64) -> f64 {
        if self.shift_cur != 1.0 || self.lat_shifted > 0 {
            return self.shifted_latency_hist(tempo);
        }
        let mut need = self.out_lat;
        let mut lat = self.in_lat;
        let n = self.lat_hist.len();
        let mut i = 0;
        while need > 0.0 && i < self.lat_n {
            let (o, inp, _) = self.lat_hist[(self.lat_head + n - 1 - i) % n];
            let o = o as f64;
            if o <= need {
                lat += inp as f64;
                need -= o;
            } else {
                lat += inp as f64 * need / o;
                need = 0.0;
            }
            i += 1;
        }
        // Before the history starts: the priming tempo. Plus the stretcher's transient bias:
        // measured on the default preset (tests/sync_dynamic.rs `keylock_latency_probe`), a hit
        // comes out STRETCH_BIAS × (tempo − 1) source frames later than the latency model says,
        // for |tempo − 1| up to ~5 % (saturating beyond), the same for a 1.5 kHz click and a 400 Hz kick.
        let t_now = self.tempo();
        lat + need * tempo + self.stretch_bias * (t_now - 1.0).clamp(-0.05, 0.05)
    }

    /// `stretch_latency_hist` with a key shift in the history: the stretcher's own input delay is `in_lat` of
    /// ITS frames, each `shift_step` source frames long when it was read. So: back over the last `out_lat`
    /// output frames, then on over `in_lat` more stretcher frames, adding up the source frames they took.
    /// Stays continuous when the key changes while playing.
    fn shifted_latency_hist(&self, tempo: f64) -> f64 {
        let (mut need_o, mut need_i) = (self.out_lat, self.in_lat);
        let mut lat = 0.0;
        let n = self.lat_hist.len();
        let mut i = 0;
        while need_i > 0.0 && i < self.lat_n {
            let (o, src, sh) = self.lat_hist[(self.lat_head + n - 1 - i) % n];
            let (o, mut src, mut sh) = (o as f64, src as f64, sh as f64);
            i += 1;
            if need_o > 0.0 {
                if o <= need_o {
                    lat += src;
                    need_o -= o;
                    continue;
                }
                // (The older part of this call lies beyond the output delay: it counts for the input delay.)
                let f = need_o / o;
                lat += src * f;
                need_o = 0.0;
                src *= 1.0 - f;
                sh *= 1.0 - f;
            }
            if sh <= need_i {
                lat += src;
                need_i -= sh;
            } else {
                lat += src * need_i / sh;
                need_i = 0.0;
            }
        }
        let s = self.centre_step();
        lat + need_o * tempo + need_i * self.lat_step + self.stretch_bias * s * (self.tempo() / s - 1.0).clamp(-0.05, 0.05)
    }

    /// The step the frames now in the middle of the stretcher were read with.
    #[inline]
    fn centre_step(&self) -> f64 {
        let mask = self.step_ring.len() - 1;
        self.step_ring[self.step_w.wrapping_sub(self.in_lat as usize + 1) & mask] as f64
    }

    /// `n` more frames went into the stretcher, read with `step`.
    #[inline]
    fn steps_push(&mut self, n: usize, step: f64) {
        let mask = self.step_ring.len() - 1;
        for _ in 0..n {
            self.step_ring[self.step_w & mask] = step as f32;
            self.step_w = self.step_w.wrapping_add(1);
        }
    }

    /// [perf] Outside `render_fx` (sync, commands) the chunk clock is the block's start.
    pub(crate) fn clock_sync(&mut self) {
        self.clock_now = self.clock;
    }

    fn lat_push(&mut self, out: usize, inp: usize) {
        let n = self.lat_hist.len();
        let s = self.shift_cur;
        self.lat_shifted = if s != 1.0 { n } else { self.lat_shifted.saturating_sub(1) };
        if out < 16 && self.lat_n > 0 {
            // (Tiny blocks go together: 512 of them would not reach back far enough.)
            let last = &mut self.lat_hist[(self.lat_head + n - 1) % n];
            if last.0 as usize + out <= 32 {
                *last = (last.0 + out as u32, last.1 + (inp as f64 * s) as f32, last.2 + inp as f32);
                return;
            }
        }
        self.lat_hist[self.lat_head] = (out as u32, (inp as f64 * s) as f32, inp as f32);
        self.lat_head = (self.lat_head + 1) % n;
        self.lat_n = (self.lat_n + 1).min(n);
    }

    /// Prime one stretcher + peak stage at `pre_head` with stem coefficients `co`, returning `(rh, frac, used)`.
    #[cfg(feature = "keylock")]
    #[allow(clippy::too_many_arguments)]
    fn prime_one(
        st: &mut Stretcher,
        peak: &mut crate::peakshave::PeakShave,
        key_rd: &mut Phases,
        stems: &mut crate::stems::DeckStems,
        in_buf: &mut [f32],
        stagger_out: &mut [f32],
        track: &Track,
        use_stems: bool,
        co: &[f32; 4],
        tempo: f64,
        step: f64,
        own_shift: f64,
        pre_head: f64,
        h: usize,
        start: usize,
        prime: usize,
        k: usize,
        lp: Option<(f64, f64)>,
        xl: f64,
        ceiling: f32,
    ) -> (f64, f64, usize) {
        st.reset_weight(PRIME_WEIGHT);
        st.set_transpose_factor_semitones(own_shift as f32, None);
        peak.reset();
        let set = if use_stems { stems.set.clone() } else { None };
        if step != 1.0 {
            let buf = stems.scratch(prime);
            for (j, f) in buf.chunks_exact_mut(2).enumerate() {
                let v = pre_head - (prime - j) as f64 * step;
                let y = match lp {
                    Some(lp) => looped_read(key_rd, &track.samples, track.frames, set.as_deref(), co, v, lp, xl * step, step),
                    None => read_at(key_rd, &track.samples, track.frames, set.as_deref(), co, v, step),
                };
                f.copy_from_slice(&y);
            }
            st.seek(&*buf, tempo / step);
        } else if h > start {
            if let Some(lp) = lp {
                let buf = stems.scratch(h - start);
                for (f, i) in buf.chunks_exact_mut(2).zip(start..h) {
                    let y = looped_frame(&track.samples, track.frames, set.as_deref(), co, i as f64, lp, xl);
                    f.copy_from_slice(&y);
                }
                st.seek(&*buf, tempo);
            } else if let Some(s) = set.as_deref() {
                let buf = stems.scratch(h - start);
                for (f, i) in buf.chunks_exact_mut(2).zip(start..h) {
                    let y = if i < track.frames { crate::stems::frame(&track.samples, s, co, i) } else { [0.0, 0.0] };
                    f.copy_from_slice(&y);
                }
                st.seek(&*buf, tempo);
            } else {
                st.seek(&track.samples[2 * start..2 * h], tempo);
            }
        }
        let (mut done, mut used, mut frac, mut rh) = (0usize, 0usize, 0.0f64, pre_head);
        while done < k {
            let m = CTRL.min(k - done);
            let inf = frac + m as f64 * tempo / step;
            let in_n = (inf.floor() as usize).min(in_buf.len() / 2);
            frac = inf - in_n as f64;
            for f in 0..in_n {
                let i = rh as usize + f;
                let y = if step != 1.0 {
                    let v = rh + f as f64 * step;
                    match lp {
                        Some(lp) => looped_read(key_rd, &track.samples, track.frames, set.as_deref(), co, v, lp, xl * step, step),
                        None => read_at(key_rd, &track.samples, track.frames, set.as_deref(), co, v, step),
                    }
                } else if let Some(lp) = lp {
                    looped_frame(&track.samples, track.frames, set.as_deref(), co, i as f64, lp, xl)
                } else if i < track.frames {
                    match set.as_deref() {
                        Some(s) => crate::stems::frame(&track.samples, s, co, i),
                        None => [track.samples[2 * i], track.samples[2 * i + 1]],
                    }
                } else {
                    [0.0, 0.0]
                };
                in_buf[2 * f] = y[0];
                in_buf[2 * f + 1] = y[1];
            }
            rh += in_n as f64 * step;
            st.process(&in_buf[..2 * in_n], &mut stagger_out[..2 * m]);
            peak.process(&mut stagger_out[..2 * m], ceiling);
            done += m;
            used += in_n;
        }
        (rh, frac, used)
    }

    #[cfg(feature = "keylock")]
    fn prime_stretch(&mut self, mut stem_lanes: Option<&mut [StemLane; crate::fx::LANES]>) {
        let tempo = self.tempo().max(0.01);
        let lat = self.stretch_latency(tempo);
        let lead = self.prime_lead();
        let ceiling = self.peak_ceiling();
        let Some(track) = self.track.clone() else { return };
        if self.stretch.is_none() {
            return;
        }
        self.head_xf_left = 0;
        self.head_back = 0.0;
        self.lat_n = 0;
        self.lat_shifted = 0;
        self.lat_tempo = tempo;
        let step = self.shift_step;
        self.shift_cur = step;
        self.lat_step = step;
        self.key_rd.tune(step);
        (self.pre_at, self.pre_n) = (0, 0);
        self.step_ring.fill(step as f32);
        let own = if self.legacy_key_shift { self.key_shift } else { 0.0 };
        self.applied_shift = own;
        let head = (self.pos + lat).round().max(0.0);
        let k = lead;
        self.st_next = self.clock_now;
        let fits = |k: usize| head - (k as f64 * tempo).round() >= 0.0 && (k as f64 * tempo).round() < head;
        let k = if fits(k) { k } else if fits(self.peak.delay()) { self.peak.delay() } else { 0 };
        let pre_head = if k > 0 { head - (k as f64 * tempo).round() } else { head };
        self.read_head = pre_head;
        self.stretch_frac = 0.0;
        let lp = self.loop_.filter(|&(_, e)| self.pos < e && head >= e);
        let xl = self.xf_len as f64;
        let h = if lp.is_some() { pre_head as usize } else { (pre_head as usize).min(track.frames) };
        let prime = (3.0 * self.in_lat) as usize + 64;
        let start = h.saturating_sub(prime);

        let lanes = self.lanes_on() && stem_lanes.is_some();
        let taken = if lanes { self.lane_mask.iter().fold(0u8, |a, &b| a | b) } else { 0 };
        let full_co = self.stems.coefs();
        let gains = self.stems.gains();
        let rest_co = if taken != 0 {
            let t = crate::stems::target_coefs(taken, &gains);
            [full_co[0] - t[0], full_co[1] - t[1], full_co[2] - t[2], full_co[3] - t[3]]
        } else {
            full_co
        };
        let use_stems = self.stems.active() || taken != 0;
        let Some(mut st) = self.stretch.take() else { return };
        let (rh, frac, used) = Self::prime_one(
            &mut st,
            &mut self.peak,
            &mut self.key_rd,
            &mut self.stems,
            &mut self.in_buf,
            &mut self.stagger_out,
            &track,
            use_stems,
            &rest_co,
            tempo,
            step,
            own,
            pre_head,
            h,
            start,
            prime,
            k,
            lp,
            xl,
            ceiling,
        );
        self.stretch = Some(st);
        if lanes {
            if let Some(sl) = stem_lanes.as_deref_mut() {
                for u in 0..crate::fx::LANES {
                    let mask = self.lane_mask[u];
                    if mask == 0 {
                        continue;
                    }
                    let lane_co = crate::stems::target_coefs(mask, &gains);
                    if let Some(lst) = sl[u].stretch.as_mut() {
                        Self::prime_one(
                            lst,
                            &mut sl[u].peak,
                            &mut self.key_rd,
                            &mut self.stems,
                            &mut self.in_buf,
                            &mut self.stagger_out,
                            &track,
                            true,
                            &lane_co,
                            tempo,
                            step,
                            own,
                            pre_head,
                            h,
                            start,
                            prime,
                            k,
                            lp,
                            xl,
                            f32::MAX,
                        );
                    }
                    sl[u].synced_deck = Some(self.index);
                    sl[u].synced_mask = mask;
                    sl[u].synced_st_next = self.clock_now;
                    sl[u].synced_shift = own;
                }
            }
        }
        if k > 0 {
            self.read_head = rh;
            self.stretch_frac = frac;
            self.lat_push(k, used);
        }
        if let Some((s, e)) = lp.filter(|l| self.read_head >= l.1) {
            let over = (self.read_head - e).rem_euclid(e - s);
            self.head_back = self.read_head - (s + over);
            self.read_head = s + over;
            if over < xl * step {
                self.head_xf_pos = e + over;
                self.head_xf_left = self.xf_len - (over / step) as usize;
            }
        }
    }

    /// What the stretcher plays next from the old place, kept to fade out under the new one.
    /// Also synthesizes a C1-continuous fade-out tail for any active post-stretcher stem lanes
    /// (zero extra FFT bursts) so jumps or lane on/off transitions crossfade seamlessly.
    #[cfg(feature = "keylock")]
    fn take_tail(
        &mut self,
        mut stem_lanes: Option<&mut [StemLane; crate::fx::LANES]>,
        cur_mask: [u8; crate::fx::LANES],
    ) {
        let n = self.xf_len;
        let (step, ratio) = (self.shift_cur, self.centre_step());
        let ceiling = self.peak_ceiling();
        let (Some(st), Some(track)) = (self.stretch.as_mut(), self.track.as_ref()) else { return };
        let old_left = std::mem::take(&mut self.tail_left);
        let tempo = self.tail_tempo;
        let (mut done, mut frac, mut h) = (0usize, 0.0f64, self.read_head.max(0.0) as usize);
        let shifted = step != 1.0 || self.read_head.fract() != 0.0;
        let mut hf = self.read_head;
        let mut out = [0f32; 2 * CTRL];
        while done < n {
            let m = CTRL.min(n - done);
            let inf = frac + m as f64 * tempo / ratio;
            let in_n = (inf as usize).min(self.in_buf.len() / 2);
            frac = inf - in_n as f64;
            for f in 0..in_n {
                // (Heard only 60 ms on: the plain mix will do.)
                let y = if shifted {
                    hf += step;
                    self.key_rd.read(&track.samples, track.frames, hf - step, step)
                } else if h < track.frames { [track.samples[2 * h], track.samples[2 * h + 1]] } else { [0.0; 2] };
                self.in_buf[2 * f] = y[0];
                self.in_buf[2 * f + 1] = y[1];
                h += 1;
            }
            st.process(&self.in_buf[..2 * in_n], &mut out[..2 * m]);
            self.peak.process(&mut out[..2 * m], ceiling);
            for f in 0..m {
                // A second jump within the fade: fade from what was being heard.
                let at = done + f;
                for c in 0..2 {
                    let mut v = out[2 * f + c];
                    if at < old_left {
                        let g = fade_in(1.0 - (old_left - at) as f32 / n as f32);
                        let was = self.tail[2 * (n - old_left + at) + c];
                        v = was + (v - was) * g;
                    }
                    self.tail_new[2 * at + c] = v;
                }
            }
            done += m;
        }
        std::mem::swap(&mut self.tail, &mut self.tail_new);
        self.tail_left = n;
        if let Some(sl) = stem_lanes.as_deref_mut() {
            for k in 0..crate::fx::LANES {
                let old_mask = self.prev_lane_mask[k];
                let new_mask = cur_mask[k];
                if old_mask != 0 && sl[k].synced_deck == Some(self.index) {
                    let mut v = sl[k].prev1;
                    let mut d = [
                        (sl[k].prev1[0] - sl[k].prev2[0]).clamp(-0.05, 0.05),
                        (sl[k].prev1[1] - sl[k].prev2[1]).clamp(-0.05, 0.05),
                    ];
                    for f in 0..n {
                        for c in 0..2 {
                            d[c] *= 0.92;
                            v[c] = (v[c] + d[c]).clamp(-1.5, 1.5);
                            sl[k].tail[2 * f + c] = v[c];
                        }
                    }
                    if new_mask == old_mask {
                        sl[k].tail_left = n;
                    } else {
                        // This lane left this deck (or switched stem parts): fold its continuation into
                        // the deck's rest tail so rest + lanes stays continuous across the re-prime.
                        for j in 0..2 * n {
                            self.tail[j] += sl[k].tail[j];
                        }
                        if new_mask != 0 {
                            sl[k].tail[..2 * n].fill(0.0);
                            sl[k].tail_left = n;
                        } else {
                            sl[k].tail_left = 0;
                        }
                    }
                } else if new_mask != 0 {
                    // Lane just turned on while `self.tail` holds the pre-split full signal: fade lane in from 0.
                    sl[k].tail[..2 * n].fill(0.0);
                    sl[k].tail_left = n;
                }
            }
        }
    }

    /// [perf] Output frames a stretcher primed now runs ahead, so its bursts land in this deck's slot.
    #[cfg(feature = "keylock")]
    fn prime_lead(&self) -> usize {
        let iv = self.stretch_iv as u64;
        if !self.stagger || iv == 0 {
            return 0;
        }
        let slot = self.index as u64 % STRETCH_SLOTS as u64 * iv / STRETCH_SLOTS as u64;
        // (At least `PRIME_LEAD_S`: past the edge of the stretcher's window, so the first beat after
        // a jump has its attack. A whole interval more, or the deck would leave its slot.)
        let k = (self.clock_now % iv + iv - slot) % iv;
        (if (k as f64) < PRIME_LEAD_S * self.sr { k + iv } else { k }) as usize
    }

    /// [perf] FFT bursts priming now takes (including any active post-stretcher stem lanes on this deck).
    fn prime_bursts(&self) -> u32 {
        #[cfg(feature = "keylock")]
        {
            let lanes = if self.lanes_on() {
                self.lane_mask.iter().filter(|&&m| m != 0).count() as u32
            } else {
                0
            };
            let per = (self.prime_lead().div_ceil(self.stretch_iv.max(1) as usize) as u32).max(1);
            per * (1 + lanes)
        }
        #[cfg(not(feature = "keylock"))]
        0
    }

    /// [perf] Whether this callback has room for a priming (and `more` bursts): the first always goes.
    fn may_prime(&self, more: u32) -> bool {
        self.primes_left == self.primes_full || self.prime_bursts() + more <= self.primes_left
    }

    /// [perf] No priming left in this callback: one silent chunk, time moving on,
    /// so the deck comes in a callback later at the position it would have reached.
    #[cfg(feature = "keylock")]
    fn wait_for_prime(
        &mut self,
        chunk: &mut [f32],
        m: usize,
        offset: usize,
        lanes: bool,
        mut stem_lanes: Option<&mut [StemLane; crate::fx::LANES]>,
    ) {
        self.prime_wait = true;
        self.st_next = PRIME_DUE;
        chunk.fill(0.0);
        if lanes {
            if let Some(sl) = stem_lanes.as_deref_mut() {
                for k in 0..crate::fx::LANES {
                    if self.lane_mask[k] != 0 {
                        sl[k].buf[2 * offset..2 * (offset + m)].fill(0.0);
                        sl[k].active = true;
                        sl[k].deck = self.index;
                    }
                }
            }
        }
        let mut p = self.pos + m as f64 * self.tempo();
        if let Some((ls, le)) = self.loop_ {
            if self.pos < le && p >= le {
                p = wrap_into(p, ls, le);
            }
        }
        self.pos = p.min(self.frames());
    }

    /// [perf] A share of the stretcher's next block now, instead of all of it in the callback where it is due: the
    /// track is in memory, so what the stretcher will be fed is known, as long as nothing changes (tempo, stems, a
    /// loop's seam). If something does, the stretcher notices (it compares) and computes the block when it is due:
    /// what is heard is the same bit for bit, only the work moves. (With stem lanes, whose FX aren't known ahead, it
    /// does the part that only needs what it already has.)
    #[cfg(feature = "keylock")]
    fn stretch_ahead(&mut self, m: usize, tempo: f64, lanes: bool) {
        // (Sync corrects the tempo by a few parts in 100,000 all the time: its average says better where that ends up.)
        let off = tempo - self.ahead_tempo;
        self.ahead_tempo = if self.sync_drive && off.abs() < 1e-3 { self.ahead_tempo + off / 16.0 } else { tempo };
        let tempo = self.ahead_tempo;
        let (Some(st), Some(track)) = (self.stretch.as_mut(), self.track.as_ref()) else { return };
        let Some(mut left) = st.frames_to_block() else { return };
        if self.head_xf_left > 0 || self.read_head < 0.0 {
            return;
        }
        if self.shift_cur != 1.0 || self.shift_step != 1.0 || self.read_head.fract() != 0.0 {
            self.stretch_ahead_shifted(m, tempo, lanes);
            return;
        }
        // The input `render_stretch` will have fed it by then, chunk by chunk (f32 where the stretcher uses it).
        let calls = left / m + 1;
        let (mut frac, mut input) = (self.stretch_frac, 0usize);
        while left >= m {
            let inf = frac + m as f64 * tempo;
            frac = inf - inf.floor();
            input += inf as usize;
            left -= m;
        }
        input += (left as f32 * (frac + m as f64 * tempo).floor() as f32 / m as f32).round() as usize;
        let h = self.read_head as usize;
        if self.loop_.is_some_and(|(_, le)| self.read_head + input as f64 >= le) {
            return;
        }
        let Some((from, wanted)) = st.ahead_wanted(input, calls) else { return };
        // The input in a few portions, but all of it while there is still time to spread the rest.
        let n = if lanes { 0 } else { wanted.min(if calls > 4 { AHEAD_FRAMES / 4 } else { AHEAD_FRAMES }) };
        let (a, b) = (h + from, h + from + n);
        let known = b.min(track.frames).max(a);
        if n == 0 || (known == b && !self.stems.active()) {
            st.work_ahead(&track.samples[2 * a.min(track.frames)..2 * b.min(track.frames)], calls);
            return;
        }
        let mut gains = self.stems.gains_ahead(from);
        let set = if self.stems.active() { self.stems.set.as_deref() } else { None };
        let buf = &mut self.ahead_buf[..2 * n];
        for (f, i) in buf.chunks_exact_mut(2).zip(a..b) {
            f.copy_from_slice(&match set {
                _ if i >= track.frames => [0.0, 0.0],
                Some(s) => crate::stems::frame(&track.samples, s, &gains.advance(), i),
                None => [track.samples[2 * i], track.samples[2 * i + 1]],
            });
        }
        st.work_ahead(buf, calls);
    }

    /// `stretch_ahead` with a key shift: the stretcher's next input is read (band-limited) here, ahead of time, told
    /// to the stretcher, and kept for `render_stretch` to take, so nothing is read twice. Not while the key glides,
    /// a seam is fading, stem lanes run or a loop's end lies ahead: then only the share of the block that needs no
    /// new input is done ahead, and the stretcher computes the rest when it is due. What is heard is the same.
    #[cfg(feature = "keylock")]
    fn stretch_ahead_shifted(&mut self, m: usize, tempo: f64, lanes: bool) {
        let ratio = self.centre_step();
        let step = self.shift_cur;
        let (Some(st), Some(track)) = (self.stretch.as_mut(), self.track.as_ref()) else { return };
        let Some(mut left) = st.frames_to_block() else { return };
        let calls = left / m + 1;
        let (mut frac, mut input) = (self.stretch_frac, 0usize);
        while left >= m {
            let inf = frac + m as f64 * tempo / ratio;
            frac = inf - inf.floor();
            input += inf as usize;
            left -= m;
        }
        input += (left as f32 * (frac + m as f64 * tempo / ratio).floor() as f32 / m as f32).round() as usize;
        let Some((from, wanted)) = st.ahead_wanted(input, calls) else { return };
        let n = wanted.min(if calls > 4 { AHEAD_FRAMES / 4 } else { AHEAD_FRAMES });
        let steady = !lanes && step == self.shift_step && ratio == step && self.key_shift_ahead;
        if self.pre_at == self.pre_n {
            (self.pre_at, self.pre_n, self.pre_h, self.pre_step) = (0, 0, self.read_head, step);
        }
        let have = self.pre_n - self.pre_at;
        let more = (from + n).saturating_sub(have);
        let room = self.pre_at + have + more <= PRE_FRAMES || have + more <= PRE_FRAMES;
        let loop_ahead = self.loop_.is_some_and(|(_, le)| self.pre_h < le + step && self.pre_h + (more + 1) as f64 * step >= le);
        if n == 0 || !steady || !room || loop_ahead || step != self.pre_step {
            st.work_ahead(&[], calls);
            return;
        }
        if self.pre_at + have + more > PRE_FRAMES {
            // (Make room: what is left moves to the front.)
            self.pre_buf.copy_within(2 * self.pre_at..2 * self.pre_n, 0);
            self.pre_raw.copy_within(self.pre_at..self.pre_n, 0);
            self.pre_norm.copy_within(self.pre_at..self.pre_n, 0);
            self.pre_kind.copy_within(self.pre_at..self.pre_n, 0);
            (self.pre_at, self.pre_n) = (0, have);
        }
        let active = self.stems.active();
        let set = if active { self.stems.set.as_deref() } else { None };
        let mut gains = self.stems.gains_ahead(have);
        for _ in 0..more {
            let i = self.pre_n;
            let y = match set {
                Some(set) => {
                    let co = gains.advance();
                    match self.key_rd.read_stems_sums(&track.samples, set, track.frames, self.pre_h, step) {
                        Some((sums, norm)) => {
                            (self.pre_raw[i], self.pre_norm[i], self.pre_kind[i]) = (sums, norm, 1);
                            interp::mix_sums(&sums, norm, &co, set.unit)
                        }
                        None => {
                            self.pre_kind[i] = 2;
                            self.key_rd.read_stems(&track.samples, set, &co, track.frames, self.pre_h, step)
                        }
                    }
                }
                None => {
                    self.pre_kind[i] = 0;
                    self.key_rd.read(&track.samples, track.frames, self.pre_h, step)
                }
            };
            self.pre_buf[2 * i] = y[0];
            self.pre_buf[2 * i + 1] = y[1];
            self.pre_n += 1;
            self.pre_h += step;
        }
        let a = self.pre_at + from;
        st.work_ahead(&self.pre_buf[2 * a..2 * (a + n)], calls);
    }

    #[cfg(feature = "keylock")]
    fn render_stretch(
        &mut self,
        chunk: &mut [f32],
        m: usize,
        offset: usize,
        lanes: bool,
        cur_mask: [u8; crate::fx::LANES],
        mut stem_lanes: Option<&mut [StemLane; crate::fx::LANES]>,
    ) {
        // [perf] The stretcher skipped chunks since it was primed (primed on a chunk the deck
        // didn't play, or resumed from a pause): its bursts left this deck's slot. Prime again
        // here (same position, as a seek does) to put them back.
        self.prime_wait = false;
        let need_prime = (self.stagger && self.st_next != self.clock_now) || (!self.stagger && self.st_next == PRIME_DUE);
        if need_prime {
            if !self.may_prime(self.tail_due as u32) {
                self.wait_for_prime(chunk, m, offset, lanes, stem_lanes);
                return;
            }
            self.primes_left = self.primes_left.saturating_sub(self.prime_bursts() + self.tail_due as u32);
            if std::mem::take(&mut self.tail_due) {
                self.take_tail(stem_lanes.as_deref_mut(), cur_mask);
            } else if !std::mem::take(&mut self.tail_ready) {
                self.tail_left = 0;
                if let Some(sl) = stem_lanes.as_deref_mut() {
                    for k in 0..crate::fx::LANES {
                        if cur_mask[k] != 0 {
                            sl[k].tail_left = 0;
                        }
                    }
                }
            }
            self.prime_stretch(stem_lanes.as_deref_mut());
        }
        self.st_next = self.clock_now + m as u64;
        let tempo = self.tempo();
        self.tail_tempo = tempo;
        // [sound] Key shift: the track read `step` times faster, the stretcher correcting only the tempo. (Once the
        // head has left whole frames it stays between them until the next priming: no step in what the stretcher gets.)
        let own = if self.legacy_key_shift { self.key_shift } else { 0.0 };
        if self.applied_shift != own {
            self.applied_shift = own;
            if let Some(st) = self.stretch.as_mut() {
                st.set_transpose_factor_semitones(own as f32, None);
            }
        }
        if self.shift_cur != self.shift_step {
            self.key_rd.tune(self.shift_step);
            // The key changed while playing: glide there (a step in pitch is a splice in every partial).
            let d = self.shift_step - self.shift_cur;
            self.shift_cur = if d.abs() < 1e-5 { self.shift_step } else { self.shift_cur + d * (1.0 - (-(m as f64) / (0.008 * self.sr)).exp()) };
        }
        let step = self.shift_cur;
        let shifted = step != 1.0 || self.read_head.fract() != 0.0;
        if lanes || !shifted || step != self.pre_step {
            (self.pre_at, self.pre_n) = (0, 0);
        }
        let inf = self.stretch_frac + m as f64 * tempo / self.centre_step();
        let in_n = (inf.floor() as usize).min(self.in_buf.len() / 2);
        self.stretch_frac = inf - in_n as f64;
        self.steps_push(in_n, step);
        let Some(track) = self.track.as_ref() else {
            chunk.fill(0.0);
            return;
        };
        let frames = track.frames as f64;
        // [perf] Borrow the set for the gather (moved out and back: no refcount traffic).
        let active = self.stems.active();
        let set = self.stems.set.take();
        let stems = if active { set.as_deref() } else { None };
        let lset = if lanes { set.as_deref() } else { None };
        // Gather input frames from the read head, following the loop and padding past the end.
        // Under keylock, dry stem lanes are separated cleanly and stretched through their own
        // stretchers in `stem_lanes` so Beat FX wet tails NEVER enter `signalsmith-stretch`.
        let mut h = self.read_head;
        for f in 0..in_n {
            if let Some((ls, le)) = self.loop_ {
                // (Only crossing the end: a head already past it plays on, as varispeed does.)
                if h >= le && h < le + step {
                    self.head_xf_pos = h;
                    self.head_xf_left = self.xf_len;
                    h -= le - ls;
                    self.head_back += le - ls;
                    (self.pre_at, self.pre_n) = (0, 0);
                }
            }
            // The seam: what the head was playing fades out under what it plays now (a hard splice
            // went into the stretcher as a click and came out as a smeared one, every pass).
            let xf = if self.head_xf_left > 0 && !self.legacy_latency {
                let g = 1.0 - self.head_xf_left as f32 / self.xf_len as f32;
                let old = self.head_xf_pos as usize;
                let old_at = self.head_xf_pos;
                self.head_xf_pos += step;
                self.head_xf_left -= 1;
                Some((old, 0.5 - 0.5 * (std::f32::consts::PI * g).cos(), old_at))
            } else {
                None
            };
            let i = h as usize;
            if shifted {
                // Between frames: the same sources through the band-limited reader (one kernel for all stems).
                let inside = h > -64.0 && h < frames + 64.0;
                if let (true, Some(st)) = (inside, &lset) {
                    let co = self.stems.advance();
                    let g = self.stems.gains();
                    let mut raw = self.key_rd.read_stems_raw(&track.samples, st, track.frames, h, step);
                    if let Some((_, gx, o)) = xf {
                        let old = self.key_rd.read_stems_raw(&track.samples, st, track.frames, o, step);
                        for (r, q) in raw.iter_mut().flatten().zip(old.iter().flatten()) {
                            *r = q + (*r - q) * gx;
                        }
                    }
                    let mut y = crate::stems::combine(&co, &raw);
                    let mut taken = 0u8;
                    for k in 0..crate::fx::LANES {
                        let mask = self.lane_mask[k];
                        if mask == 0 {
                            continue;
                        }
                        let t = crate::stems::combine(&crate::stems::target_coefs(mask, &g), &raw);
                        self.lane_buf[k][2 * f] = t[0];
                        self.lane_buf[k][2 * f + 1] = t[1];
                        taken |= mask;
                    }
                    if taken != 0 {
                        let t_all = crate::stems::combine(&crate::stems::target_coefs(taken, &g), &raw);
                        y[0] -= t_all[0];
                        y[1] -= t_all[1];
                    }
                    self.in_buf[2 * f] = y[0];
                    self.in_buf[2 * f + 1] = y[1];
                } else if self.pre_at < self.pre_n {
                    // [perf] Read ahead already: mixed now, with the stem levels as they are.
                    let co = if stems.is_some() { self.stems.advance() } else { [1.0, 0.0, 0.0, 0.0] };
                    let i = self.pre_at;
                    let y = match (self.pre_kind[i], stems, xf) {
                        (0, None, None) => [self.pre_buf[2 * i], self.pre_buf[2 * i + 1]],
                        (1, Some(st), None) => interp::mix_sums(&self.pre_raw[i], self.pre_norm[i], &co, st.unit),
                        _ => {
                            let mut y = read_at(&mut self.key_rd, &track.samples, track.frames, stems, &co, h, step);
                            if let Some((_, gx, o)) = xf {
                                let old = read_at(&mut self.key_rd, &track.samples, track.frames, stems, &co, o, step);
                                y = [old[0] + (y[0] - old[0]) * gx, old[1] + (y[1] - old[1]) * gx];
                            }
                            y
                        }
                    };
                    self.pre_at += 1;
                    self.in_buf[2 * f] = y[0];
                    self.in_buf[2 * f + 1] = y[1];
                } else if inside {
                    let co = if stems.is_some() { self.stems.advance() } else { [1.0, 0.0, 0.0, 0.0] };
                    let mut y = read_at(&mut self.key_rd, &track.samples, track.frames, stems, &co, h, step);
                    if let Some((_, gx, o)) = xf {
                        let old = read_at(&mut self.key_rd, &track.samples, track.frames, stems, &co, o, step);
                        y = [old[0] + (y[0] - old[0]) * gx, old[1] + (y[1] - old[1]) * gx];
                    }
                    self.in_buf[2 * f] = y[0];
                    self.in_buf[2 * f + 1] = y[1];
                } else {
                    self.in_buf[2 * f] = 0.0;
                    self.in_buf[2 * f + 1] = 0.0;
                    for k in 0..crate::fx::LANES {
                        self.lane_buf[k][2 * f] = 0.0;
                        self.lane_buf[k][2 * f + 1] = 0.0;
                    }
                }
            } else if let (true, Some(st)) = (h >= 0.0 && i < track.frames, &lset) {
                // [fx] Separate dry stem lanes cleanly for post-stretcher Beat FX.
                let co = self.stems.advance();
                let g = self.stems.gains();
                let mut raw = crate::stems::frame_raw(&track.samples, st, i);
                if let Some((o, gx, _)) = xf {
                    let old = if o < track.frames { crate::stems::frame_raw(&track.samples, st, o) } else { [[0.0; 2]; 4] };
                    for (r, q) in raw.iter_mut().flatten().zip(old.iter().flatten()) {
                        *r = q + (*r - q) * gx;
                    }
                }
                let mut y = crate::stems::combine(&co, &raw);
                let mut taken = 0u8;
                for k in 0..crate::fx::LANES {
                    let mask = self.lane_mask[k];
                    if mask == 0 {
                        continue;
                    }
                    let t = crate::stems::combine(&crate::stems::target_coefs(mask, &g), &raw);
                    self.lane_buf[k][2 * f] = t[0];
                    self.lane_buf[k][2 * f + 1] = t[1];
                    taken |= mask;
                }
                if taken != 0 {
                    let t_all = crate::stems::combine(&crate::stems::target_coefs(taken, &g), &raw);
                    y[0] -= t_all[0];
                    y[1] -= t_all[1];
                }
                self.in_buf[2 * f] = y[0];
                self.in_buf[2 * f + 1] = y[1];
            } else if h >= 0.0 && i < track.frames {
                let co = if stems.is_some() { self.stems.advance() } else { [1.0, 0.0, 0.0, 0.0] };
                let at = |i: usize| match &stems {
                    _ if i >= track.frames => [0.0, 0.0],
                    Some(st) => crate::stems::frame(&track.samples, st, &co, i),
                    None => [track.samples[2 * i], track.samples[2 * i + 1]],
                };
                let mut y = at(i);
                if let Some((o, gx, _)) = xf {
                    let old = at(o);
                    y = [old[0] + (y[0] - old[0]) * gx, old[1] + (y[1] - old[1]) * gx];
                }
                self.in_buf[2 * f] = y[0];
                self.in_buf[2 * f + 1] = y[1];
            } else {
                self.in_buf[2 * f] = 0.0;
                self.in_buf[2 * f + 1] = 0.0;
                for k in 0..crate::fx::LANES {
                    self.lane_buf[k][2 * f] = 0.0;
                    self.lane_buf[k][2 * f + 1] = 0.0;
                }
            }
            h += step;
        }
        self.stems.set = set;
        if let Some((ls, le)) = self.loop_ {
            // The seam on the last frame of a chunk is crossfaded like any other.
            if h >= le && h < le + step {
                self.head_xf_pos = h;
                self.head_xf_left = self.xf_len;
                h -= le - ls;
                self.head_back += le - ls;
                (self.pre_at, self.pre_n) = (0, 0);
            }
        }
        self.read_head = h;
        if let Some(st) = self.stretch.as_mut() {
            st.process(&self.in_buf[..2 * in_n], &mut chunk[..2 * m]);
        }
        let ceiling = self.peak_ceiling();
        self.peak.process(&mut chunk[..2 * m], ceiling);
        if lanes {
            if let Some(sl) = stem_lanes.as_deref_mut() {
                for k in 0..crate::fx::LANES {
                    let mask = self.lane_mask[k];
                    if mask == 0 {
                        continue;
                    }
                    if (!sl[k].active || sl[k].deck != self.index) && offset > 0 {
                        sl[k].buf[..2 * offset].fill(0.0);
                    }
                    let dst = &mut sl[k].buf[2 * offset..2 * (offset + m)];
                    if let Some(lst) = sl[k].stretch.as_mut() {
                        if sl[k].synced_shift != own {
                            lst.set_transpose_factor_semitones(own as f32, None);
                            sl[k].synced_shift = own;
                        }
                        lst.process(&self.lane_buf[k][..2 * in_n], &mut *dst);
                    } else {
                        dst.fill(0.0);
                    }
                    // Pure 1.5 ms delay alignment matching `self.peak`.
                    sl[k].peak.process(dst, f32::MAX);
                    if sl[k].tail_left > 0 {
                        let xf_len = self.xf_len;
                        for f in 0..m.min(sl[k].tail_left) {
                            let g = fade_in(1.0 - sl[k].tail_left as f32 / xf_len as f32);
                            let o = xf_len - sl[k].tail_left;
                            for c in 0..2 {
                                let old = sl[k].tail[2 * o + c];
                                dst[2 * f + c] = old + (dst[2 * f + c] - old) * g;
                            }
                            sl[k].tail_left -= 1;
                        }
                    }
                    if m >= 2 {
                        sl[k].prev2 = [dst[2 * (m - 2)], dst[2 * (m - 2) + 1]];
                        sl[k].prev1 = [dst[2 * (m - 1)], dst[2 * (m - 1) + 1]];
                    } else if m == 1 {
                        sl[k].prev2 = sl[k].prev1;
                        sl[k].prev1 = [dst[0], dst[1]];
                    }
                    sl[k].synced_deck = Some(self.index);
                    sl[k].synced_mask = mask;
                    sl[k].synced_st_next = self.st_next;
                    sl[k].active = true;
                    sl[k].deck = self.index;
                }
            }
        }
        self.stretch_ahead(m, tempo, lanes);
        self.mix_tail(chunk, m);
        self.lat_push(m, in_n);
        let mut p = self.read_head - if self.legacy_latency { self.stretch_latency(tempo) } else { self.stretch_latency_hist(self.lat_tempo) };
        if let Some((ls, le)) = self.loop_ {
            if p + self.head_back < ls {
                p += self.head_back; // what is heard hasn't reached the loop yet
            } else if p < ls && self.read_head >= ls && self.read_head < le {
                // The stretcher's latency can span several passes of a short loop.
                p = wrap_into(p, ls, le);
            }
        }
        self.pos = p.max(0.0);
        if self.pos >= frames {
            self.pos = frames;
            self.end_of_track();
        }
    }

    fn fx(&mut self, chunk: &mut [f32], m: usize) {
        let chunk = &mut chunk[..2 * m];
        // [uifix] A silent block through an EQ at rest gives exactly silence: skip the work. (A loaded, paused deck
        // otherwise ran its EQ and filter on zeros forever: ~3 % of a core per idle app.)
        let quiet = self.eq_s.iter().all(|s| s.settled())
            && self.eq_mix.settled()
            && chunk.iter().all(|&x| x == 0.0)
            && self.mode_mix.settled()
            && self.iso.settle_quiet()
            && self.djeq.settle_quiet();
        if !quiet {
            use crate::dsp::EQ_BLOCK;
            let mut eq = [[0f32; 4]; EQ_BLOCK];
            let [gl, gm, gh] = &mut self.eq_s;
            Smooth::fill4([gl, gm, gh, &mut self.eq_mix], &mut eq[..m]);
            if !self.mode_mix.settled() {
                // [r41] Between the two modes: both, crossfaded. The one coming in starts from rest at no weight
                // (nothing to click); the one going out is cleared once it is no longer heard.
                let mut other = [0f32; 2 * EQ_BLOCK];
                let other = &mut other[..2 * m];
                other.copy_from_slice(chunk);
                crate::dsp::isolator_eq(&mut self.iso, chunk, &eq);
                crate::dsp::dj_eq(&mut self.djeq, other, &eq);
                for (fr, o) in chunk.chunks_exact_mut(2).zip(other.chunks_exact(2)) {
                    let w = self.mode_mix.next();
                    fr[0] = o[0] + (fr[0] - o[0]) * w;
                    fr[1] = o[1] + (fr[1] - o[1]) * w;
                }
                if self.mode_mix.settled() {
                    if self.mode_mix.value == 1.0 {
                        self.djeq.reset();
                    } else {
                        self.iso.reset();
                    }
                }
            } else if self.mode_mix.value == 1.0 {
                crate::dsp::isolator_eq(&mut self.iso, chunk, &eq);
            } else {
                crate::dsp::dj_eq(&mut self.djeq, chunk, &eq);
            }
        }
        self.dj.process(chunk);
    }

    /// The EQ and filter as they are set, on a stem effect's tail that goes past the fader (one block).
    pub fn side_eq(&mut self, x: &mut [f32]) {
        // (The deck's own have moved over this block already: from where they were to where they are.)
        let now = [self.eq_s[0].value, self.eq_s[1].value, self.eq_s[2].value, self.eq_mix.value];
        let (was, n) = (std::mem::replace(&mut self.side.was, now), (x.len() / 2) as f32);
        let mut at = 0;
        for x in x.chunks_mut(2 * crate::dsp::EQ_BLOCK) {
            let mut eq = [[0f32; 4]; crate::dsp::EQ_BLOCK];
            for e in &mut eq[..x.len() / 2] {
                at += 1;
                *e = std::array::from_fn(|i| was[i] + (now[i] - was[i]) * (at as f32 / n));
            }
            crate::dsp::isolator_eq(&mut self.side.iso, x, &eq);
            self.side.dj.process(x);
        }
    }
    /// Nothing goes that way any more.
    pub fn side_settle(&mut self) {
        self.side.iso.reset();
        self.side.dj.settle();
    }
    /// How far the way into the stretcher is ahead of what is heard, and how many of its frames go by per frame.
    pub fn lane_lead(&self) -> (f64, f64) {
        let speed = self.tempo() / self.lane_step();
        (self.in_lat + self.out_lat * speed, speed)
    }

    pub fn snap(&self) -> DeckSnap {
        let sr = self.sr;
        let t = self.track.as_ref();
        let g = self.grid();
        let bpm = g.map(|g| g.bpm).unwrap_or(0.0);
        let here = self.target_pos();
        let beat = g.map(|g| g.beat_at(here)).unwrap_or(f64::NAN);
        let mut hot = [f64::NAN; 8];
        for (i, h) in self.hotcues.iter().enumerate() {
            hot[i] = h / sr;
        }
        DeckSnap {
            gain_db: self.gain_db(),
            trim_db: self.trim_db,
            lean_db: self.lean_db,
            heard: 0.0, // (filled in by the core)
            heard_rate: 0.0,
            gen: self.gen,
            loaded: t.is_some(),
            position: self.target_pos() / sr,
            duration: t.map(|t| t.duration()).unwrap_or(0.0),
            playing: self.is_motor_active(),
            running: self.running,
            rate: self.rate,
            pitch: self.pitch(),
            pitch_range: self.range * 100.0,
            keylock: self.keylock,
            synced: self.synced,
            volume: self.volume,
            eq: self.eq,
            isolator: self.isolator,
            filter: self.filter,
            pfl: self.pfl,
            cue_point: self.cue_point / sr,
            hotcues: hot,
            loop_start: self.loop_.map(|l| l.0 / sr).unwrap_or(f64::NAN),
            loop_end: self.loop_.map(|l| l.1 / sr).unwrap_or(f64::NAN),
            loop_beats: self.loop_beats,
            loop_asked: self.loop_asked,
            loop_in_marked: self.loop_in_mark.is_some(),
            bpm,
            beat_offset: match g {
                Some(g) => (g.frame_at(0.0) / sr).rem_euclid(60.0 / g.bpm),
                None => t.map(|t| t.beat_offset).unwrap_or(0.0),
            },
            scratch: self.is_scratching(),
            speed: if self.using_stretch { self.tempo() } else { self.vel },
            stretching: self.using_stretch, // [fidelity]
            tempo: self.tempo(),
            reverse: self.reverse,
            vinyl: self.vinyl,
            master: false,
            key_sync: false,
            key: self.key,
            key_shift: self.key_shift,
            quantize: self.quantize,
            stems: self.stems.snap(),
            fx_path: Default::default(), // [fx] filled in by Core
            slip: self.slip,
            slip_position: self.slip_pos.map(|p| p / sr).unwrap_or(f64::NAN),
            memory: {
                let mut m = [f64::NAN; MEMORY_CUES];
                for (i, f) in self.memory[..self.memory_n].iter().enumerate() {
                    m[i] = f / sr;
                }
                m
            },
            xf_assign: 0,
            grid_mode: self.grid_mode as u8,
            has_dynamic: self.has_dynamic(),
            beat,
            beat_in_bar: g.map(|g| g.in_bar((beat + 1e-6).floor() as i64)).unwrap_or(0),
            local_bpm: g.map(|g| g.display_bpm_at(here)).unwrap_or(0.0),
            grid_confidence: g.map(|g| g.confidence).unwrap_or(0.0),
            grid_unsure: g.is_some_and(|g| g.unsure_at(here)),
            sync_error_ms: f64::NAN,
            active_loop: self.active_loop.is_some(),
            loop_adjust: match self.loop_adjust {
                None => 0,
                Some(LoopAdjust::In) => 1,
                Some(LoopAdjust::Out) => 2,
            },
            at_cue: self.at_cue(),
            rules_bits: 0,
            master_blocker: -1,
            has_last_loop: self.last_loop.is_some(),
            stutter_count: self.stutter_count,
            damaged_s: t.map(|t| t.damaged as f32).unwrap_or(0.0),
        }
    }
}

struct SideEq {
    iso: Isolator,
    dj: crate::djfilter::DjFilter,
    /// The EQ's gains (low, mid, high, how much of it) at the end of the last block.
    was: [f32; 4],
}

/// [crashproof] Shortest loop the deck plays (frames, ~1.5 ms at 44.1 kHz): anything shorter is refused.
const MIN_LOOP_FRAMES: f64 = 64.0;

/// `x` wrapped into the loop [s, e) in one step (no subtraction loop that a zero or denormal length can hang).
pub(crate) fn wrap_into(x: f64, s: f64, e: f64) -> f64 {
    let l = e - s;
    if !(l > 0.0 && l.is_finite() && x.is_finite()) {
        return s;
    }
    let w = s + (x - s).rem_euclid(l);
    if w >= e || w < s { s } else { w }
}
