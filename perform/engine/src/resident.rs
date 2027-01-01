//! [memory] Keeps the decks' audio in RAM. Track and stem samples are ordinary memory: after a while without use, or on
//! a Mac short of memory, their pages are compressed or swapped out, and the audio thread then waits for them (up to
//! several ms each) on play, a cue jump or a loop. A helper thread wires them down (`mlock`) ahead of the audio thread:
//! - always: around the playhead, the slip playhead, every cue and the loop, and the track's start;
//! - while someone is playing: the whole of every loaded track, so that a jump anywhere finds its audio,
//!
//! up to a quarter of the Mac's memory. If the system refuses, the same places are read regularly instead, which keeps
//! them recently used. Never called from the audio thread, which takes no part in this and never waits for it.
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::state::DeckSnap;
use crate::stems::StemSet;
use crate::track::Track;

/// Audio is wired in pieces of this many frames (2.7 s at 48 kHz; 1 MB of the mix, 1.5 MB of stems).
const CHUNK: usize = 1 << 17;
/// Seconds kept behind and ahead of the playhead, and of every place a jump can land on.
const BEHIND: f64 = 8.0;
const AHEAD: f64 = 30.0;
const SPOT_AHEAD: f64 = 8.0;
/// A loop longer than this is covered like a playhead (the helper follows it round).
const LOOP_MAX: f64 = 120.0;
/// Bytes of "the whole track" wired per call, so a jump never waits long for its turn.
const PER_TICK: usize = 64 << 20;
/// After a refusal.
const RETRY: Duration = Duration::from_secs(5);
const TOUCH_EVERY: Duration = Duration::from_secs(1);

/// One deck as the keeper sees it.
pub struct DeckAudio {
    pub track: Arc<Track>,
    pub stems: Option<Arc<StemSet>>,
    /// Frame ranges needed at once.
    pub spots: Vec<(usize, usize)>,
    pub playing: bool,
}

impl DeckAudio {
    pub fn new(track: Arc<Track>, stems: Option<Arc<StemSet>>, s: &DeckSnap) -> DeckAudio {
        let (sr, end) = (track.sample_rate as f64, track.frames);
        let mut spots = Vec::with_capacity(8);
        let mut add = |a: f64, b: f64| {
            if a.is_finite() && b.is_finite() {
                let f = |t: f64| ((t * sr).max(0.0) as usize).min(end);
                spots.push((f(a), f(b)));
            }
        };
        add(s.position - BEHIND, s.position + AHEAD);
        add(s.slip_position - BEHIND, s.slip_position + AHEAD);
        if s.loop_end - s.loop_start <= LOOP_MAX {
            add(s.loop_start - 1.0, s.loop_end + 1.0);
        } else {
            add(s.loop_start - 1.0, s.loop_start + AHEAD);
        }
        add(0.0, SPOT_AHEAD);
        for c in std::iter::once(s.cue_point).chain(s.hotcues).chain(s.memory) {
            add(c - 1.0, c + SPOT_AHEAD);
        }
        DeckAudio { track, stems, spots, playing: s.playing }
    }
}

struct Held {
    track: Arc<Track>,
    stems: Option<Arc<StemSet>>,
    /// Per chunk: wired / wanted, for the mix (0) and the stems (1).
    on: [Vec<bool>; 2],
    want: [Vec<bool>; 2],
}

impl Held {
    fn chunks(&self) -> usize {
        self.track.frames.div_ceil(CHUNK)
    }
    /// The memory of chunk `c` (address, bytes) of part `p`.
    fn ranges(&self, p: usize, c: usize) -> [(usize, usize); 3] {
        fn cut<T>(v: &[T], c: usize) -> (usize, usize) {
            let (a, b) = ((2 * c * CHUNK).min(v.len()), (2 * (c + 1) * CHUNK).min(v.len()));
            (v[a..b].as_ptr() as usize, std::mem::size_of_val(&v[a..b]))
        }
        match (p, &self.stems) {
            (0, _) => [cut(&self.track.samples, c), (0, 0), (0, 0)],
            (_, Some(s)) => [cut(&s.data[0], c), cut(&s.data[1], c), cut(&s.data[2], c)],
            _ => [(0, 0); 3],
        }
    }
    fn bytes(&self, p: usize, c: usize) -> usize {
        self.ranges(p, c).iter().map(|r| r.1).sum()
    }
    fn unwire(&mut self, p: usize, c: usize) -> usize {
        if !std::mem::replace(&mut self.on[p][c], false) {
            return 0;
        }
        let r = self.ranges(p, c);
        r.iter().for_each(|&(a, n)| unlock(a, n));
        r.iter().map(|r| r.1).sum()
    }
}

/// What is wired now (for tests and the health view).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wired {
    pub bytes: usize,
    pub budget: usize,
    /// The system refused to wire more: the audio is read regularly instead.
    pub refused: bool,
}

pub struct Keeper {
    held: Vec<Held>,
    now: Wired,
    retry: Option<Instant>,
    touched: Option<Instant>,
}

impl Default for Keeper {
    fn default() -> Self {
        Keeper::with_budget((ram() / 8).min(1024 << 20))
    }
}

impl Keeper {
    pub fn with_budget(budget: usize) -> Keeper {
        Keeper { held: Vec::new(), now: Wired { budget, ..Default::default() }, retry: None, touched: None }
    }
    pub fn wired(&self) -> Wired {
        self.now
    }

    /// Wire what `decks` need now, let go of the rest. `whole`: entire tracks too, as far as the budget goes.
    /// True = more to do, call again soon.
    pub fn tick(&mut self, decks: &[DeckAudio], whole: bool) -> bool {
        self.forget(|h| decks.iter().any(|d| h.is(d)));
        for d in decks {
            if !self.held.iter().any(|h| h.is(d)) {
                let n = d.track.frames.div_ceil(CHUNK);
                let no = || [vec![false; n], vec![false; n]];
                self.held.push(Held { track: d.track.clone(), stems: d.stems.clone(), on: no(), want: no() });
            }
        }
        // What is wanted, most urgent first, until the budget is used up.
        for h in self.held.iter_mut() {
            h.want.iter_mut().for_each(|w| w.fill(false));
        }
        let mut order: Vec<(usize, usize, usize, bool)> = Vec::new();
        let mut left = self.now.budget;
        let mut want = |held: &mut Vec<Held>, i: usize, c: usize, urgent: bool| {
            for p in 0..2 {
                let n = held[i].bytes(p, c);
                if n > 0 && n <= left && !held[i].want[p][c] {
                    left -= n;
                    held[i].want[p][c] = true;
                    order.push((i, p, c, urgent));
                }
            }
        };
        let of = |held: &[Held], d: &DeckAudio| held.iter().position(|h| h.is(d));
        // Every deck's playhead, then every deck's next place, ... (a small budget is shared out fairly).
        for k in 0..decks.iter().map(|d| d.spots.len()).max().unwrap_or(0) {
            for d in decks {
                if let (Some(&(a, b)), Some(i)) = (d.spots.get(k), of(&self.held, d)) {
                    (a / CHUNK..b.div_ceil(CHUNK).min(self.held[i].chunks())).for_each(|c| want(&mut self.held, i, c, true));
                }
            }
        }
        if whole {
            for playing in [true, false] {
                for d in decks.iter().filter(|d| d.playing == playing) {
                    if let Some(i) = of(&self.held, d) {
                        (0..self.held[i].chunks()).for_each(|c| want(&mut self.held, i, c, false));
                    }
                }
            }
        }
        for h in self.held.iter_mut() {
            for p in 0..2 {
                for c in 0..h.on[p].len() {
                    if !h.want[p][c] {
                        self.now.bytes -= h.unwire(p, c);
                    }
                }
            }
        }
        if self.retry.is_some_and(|t| t.elapsed() >= RETRY) {
            self.retry = None;
        }
        let mut spent = 0;
        for &(i, p, c, urgent) in &order {
            if self.retry.is_some() {
                break;
            }
            let h = &mut self.held[i];
            if h.on[p][c] {
                continue;
            }
            if !urgent && spent >= PER_TICK {
                self.now.refused = false;
                return true;
            }
            let r = h.ranges(p, c);
            if let Some(bad) = r.iter().position(|&(a, n)| !lock(a, n)) {
                r[..bad].iter().for_each(|&(a, n)| unlock(a, n));
                self.retry = Some(Instant::now());
            } else {
                h.on[p][c] = true;
                let n = h.bytes(p, c);
                self.now.bytes += n;
                spent += n;
            }
        }
        self.now.refused = self.retry.is_some();
        if self.now.refused && self.touched.is_none_or(|t| t.elapsed() >= TOUCH_EVERY) {
            self.touched = Some(Instant::now());
            for &(i, p, c, _) in order.iter().filter(|o| o.3) {
                if !self.held[i].on[p][c] {
                    self.held[i].ranges(p, c).iter().for_each(|&(a, n)| touch(a, n));
                }
            }
        }
        false
    }

    fn forget(&mut self, keep: impl Fn(&Held) -> bool) {
        let bytes = &mut self.now.bytes;
        self.held.retain_mut(|h| {
            let k = keep(h);
            if !k {
                // Before the memory is freed: the allocator may hand a wired block to someone else.
                for p in 0..2 {
                    (0..h.on[p].len()).for_each(|c| *bytes -= h.unwire(p, c));
                }
            }
            k
        });
    }
}

impl Held {
    fn is(&self, d: &DeckAudio) -> bool {
        let same = match (&self.stems, &d.stems) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        same && Arc::ptr_eq(&self.track, &d.track)
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.forget(|_| false);
    }
}

/// A fixed buffer of zeros the audio thread writes (effects' delay lines): every page is there and wired from the
/// start, so neither the first use nor one after an hour's pause waits for memory. Made and dropped off the audio thread.
pub struct Pinned {
    buf: Box<[f32]>,
    wired: bool,
}

impl Pinned {
    pub fn zeroed(n: usize) -> Pinned {
        let mut buf = vec![0.0f32; n].into_boxed_slice();
        // Written, not only read: untouched zero pages are shared until the first write.
        for x in buf.iter_mut().step_by(1024) {
            // SAFETY: a plain write that must not be optimised away.
            unsafe { std::ptr::write_volatile(x, 0.0) };
        }
        let wired = lock(buf.as_ptr() as usize, 4 * n);
        Pinned { buf, wired }
    }
}
impl std::ops::Deref for Pinned {
    type Target = [f32];
    #[inline(always)]
    fn deref(&self) -> &[f32] {
        &self.buf
    }
}
impl std::ops::DerefMut for Pinned {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut [f32] {
        &mut self.buf
    }
}
impl Drop for Pinned {
    fn drop(&mut self) {
        if self.wired {
            unlock(self.buf.as_ptr() as usize, 4 * self.buf.len());
        }
    }
}

#[cfg(unix)]
fn page() -> usize {
    static P: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    // SAFETY: a plain query.
    *P.get_or_init(|| (unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).max(4096) as usize)
}

/// Wire the pages of `n` bytes at `a` (faulting them in). False: refused.
#[cfg(unix)]
fn lock(a: usize, n: usize) -> bool {
    let lo = a & !(page() - 1);
    // SAFETY: memory we hold a reference to; mlock changes no contents.
    n == 0 || unsafe { libc::mlock(lo as *const libc::c_void, a + n - lo) } == 0
}
#[cfg(unix)]
fn unlock(a: usize, n: usize) {
    if n > 0 {
        let lo = a & !(page() - 1);
        // SAFETY: as above.
        unsafe { libc::munlock(lo as *const libc::c_void, a + n - lo) };
    }
}
/// Read one byte of every page.
#[cfg(unix)]
fn touch(a: usize, n: usize) {
    for x in (a..a + n).step_by(page()) {
        // SAFETY: inside a buffer we hold a reference to.
        unsafe { std::ptr::read_volatile(x as *const u8) };
    }
}
#[cfg(not(unix))]
fn lock(_: usize, _: usize) -> bool {
    false
}
#[cfg(not(unix))]
fn unlock(_: usize, _: usize) {}
#[cfg(not(unix))]
fn touch(_: usize, _: usize) {}

/// [sampler] Wire a whole sample; false: refused (it is read once instead). `release` undoes it.
pub(crate) fn hold(v: &[f32]) -> bool {
    let (a, n) = (v.as_ptr() as usize, std::mem::size_of_val(v));
    let ok = n <= 64 << 20 && lock(a, n);
    if !ok && n > 0 {
        touch(a, n);
    }
    ok
}
pub(crate) fn release(v: &[f32]) {
    unlock(v.as_ptr() as usize, std::mem::size_of_val(v));
}

/// The machine's memory, bytes.
fn ram() -> usize {
    #[cfg(unix)]
    {
        // SAFETY: a plain query.
        let pages = unsafe { libc::sysconf(libc::_SC_PHYS_PAGES) };
        if pages > 0 {
            return pages as usize * page();
        }
    }
    4 << 30
}

#[cfg(test)]
mod budget_tests {
    use super::*;

    #[test]
    fn default_budget_capped_at_one_gib() {
        let k = Keeper::default();
        assert!(k.wired().budget <= (1024 << 20));
        assert!(k.wired().budget > 0);
    }
}
