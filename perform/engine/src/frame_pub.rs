//! [zerocopy] The audio thread publishes the resolved per-display-frame state itself, so a UI can
//! read it in place from shared memory (a seqlock-guarded region) with no call into the engine.
//!
//! The deck load metadata (`MetaLite`) is written by load/eject threads under the engine's meta
//! mutex and read here by the audio thread with ONE seqlock attempt (`try_read`): a read that
//! overlaps a write keeps the previous metadata for this buffer (bounded work, never spins on a
//! writer that may be preempted). The hook is installed once (FFI) and called after every
//! snapshot publish: no allocation, no lock (`OnceLock::get` is an atomic load).
use std::sync::OnceLock;

use crate::state::{DeckStatus, Frame, Snapshot};

/// What a frame read needs of a deck's load metadata (Copy, published lock-free).
#[derive(Clone, Copy, Default, Debug)]
pub struct MetaLite {
    pub status: DeckStatus,
    pub gen: u64,
    pub load_ms: f64,
    pub duration: f64,
}

pub type MetaArr = [MetaLite; crate::command::DECKS];

/// Called on the audio thread with each resolved frame. Must not allocate, lock or block.
pub type FrameHook = Box<dyn Fn(&Frame) + Send + Sync>;

pub struct FramePub {
    pub meta: crate::seqlock::SeqLock<MetaArr>,
    hook: OnceLock<FrameHook>,
}

impl Default for FramePub {
    fn default() -> Self {
        FramePub { meta: crate::seqlock::SeqLock::new(Default::default()), hook: OnceLock::new() }
    }
}

impl FramePub {
    /// Install the publisher (once per engine; later calls are ignored and return false).
    pub fn set_hook(&self, h: FrameHook) -> bool {
        self.hook.set(h).is_ok()
    }
    #[inline]
    pub fn hook(&self) -> Option<&FrameHook> {
        self.hook.get()
    }
}

/// The audio snapshot resolved like `Engine::state()` (decks that are not live read as empty).
/// Pure and allocation-free: shared by `Engine::frame` and the audio thread's publisher.
#[inline]
pub fn resolve(mut snap: Snapshot, meta: &MetaArr, sample_rate: u32) -> Frame {
    let mut f = Frame { sample_rate, ..Default::default() };
    for i in 0..crate::command::DECKS {
        let m = &meta[i];
        let s = &mut snap.decks[i];
        let mut status = m.status;
        if status == DeckStatus::Ready && s.gen != m.gen {
            status = DeckStatus::Loading;
        }
        let live = s.gen == m.gen && s.loaded;
        if !live {
            s.duration = m.duration;
            s.position = 0.0;
            (s.heard, s.heard_rate) = (0.0, 0.0);
            s.playing = false;
            s.running = false;
            s.cue_point = 0.0;
            s.hotcues = [f64::NAN; 8];
            s.loop_start = f64::NAN;
            s.loop_end = f64::NAN;
            s.beat_offset = 0.0;
            s.bpm = 0.0;
            s.scratch = false;
            s.has_dynamic = false;
            s.beat = f64::NAN;
            s.local_bpm = 0.0;
            s.sync_error_ms = f64::NAN;
        }
        f.status[i] = status;
        f.load_gen[i] = m.gen;
        f.load_ms[i] = m.load_ms;
    }
    f.snap = snap;
    f
}
