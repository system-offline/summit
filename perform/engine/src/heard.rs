//! Where each deck is *heard*: the engine is ahead of the ear by the limiter's delay, the buffer and the
//! device's own latency (about 10 ms on the Mac's jack, far more over Bluetooth or AirPlay). Pictures
//! and lights follow this, so they match the sound, jumps included; audio and sync never look at it.
//!
//! A short history of every deck's position, read one latency back. A new latency is glided to (the heard
//! clock runs at most 10 % fast or slow meanwhile), so nothing on screen jumps. Real-time safe: fixed
//! memory, no locks, a binary search per snapshot.
use crate::command::DECKS;
use crate::state::DeckSnap;

/// Longest latency followed (AirPlay buffers about two seconds).
pub const MAX_LATENCY_S: f64 = 3.0;
/// Entries at least this far apart, so the history covers `MAX_LATENCY_S` whatever the buffer size.
const STEP_S: f64 = 0.0025;
const GLIDE: f64 = 0.1;

#[derive(Clone, Copy, Default)]
struct Entry {
    /// Engine frame this was true at.
    at: u64,
    gen: [u64; DECKS],
    pos: [f64; DECKS],
    speed: [f64; DECKS],
}

pub struct Heard {
    sr: f64,
    ring: Vec<Entry>,
    n: usize,
    head: usize,
    /// Latency in use, frames; None until the first one is known.
    lag: Option<f64>,
}

impl Heard {
    pub fn new(sr: u32) -> Heard {
        let sr = sr.max(1) as f64;
        Heard { sr, ring: vec![Entry::default(); ((MAX_LATENCY_S + 0.5) / STEP_S) as usize], n: 0, head: 0, lag: None }
    }

    /// `k` entries back from the newest.
    fn back(&self, k: usize) -> &Entry {
        &self.ring[(self.head + self.ring.len() - k) % self.ring.len()]
    }

    /// Fill in `heard` / `heard_rate` after a render of `rendered` frames that ended at engine frame
    /// `now`. `device`: frames from there back to what the ear gets, None = unknown (no shift).
    /// `limiter`: the output limiter's delay, always known.
    pub fn update(&mut self, now: u64, rendered: usize, device: Option<f64>, limiter: usize, decks: &mut [DeckSnap; DECKS]) {
        let want = device.unwrap_or(0.0) + limiter as f64;
        let still = decks.iter().all(|d| d.speed == 0.0);
        let lag = match self.lag {
            // Nothing moves: no one can see it change.
            Some(l) if !still => l + (want - l).clamp(-GLIDE * rendered as f64, GLIDE * rendered as f64),
            _ => want,
        };
        self.lag = Some(lag);
        for d in decks.iter_mut() {
            (d.heard, d.heard_rate) = (d.position, d.speed);
        }
        let far = self.n < 2 || self.back(0).at.saturating_sub(self.back(1).at) as f64 >= STEP_S * self.sr;
        if far {
            self.head = (self.head + 1) % self.ring.len();
            self.n = (self.n + 1).min(self.ring.len());
        }
        self.ring[self.head] = Entry {
            at: now,
            gen: std::array::from_fn(|d| decks[d].gen),
            pos: std::array::from_fn(|d| decks[d].position),
            speed: std::array::from_fn(|d| decks[d].speed),
        };
        if lag <= 0.0 {
            return;
        }
        let t = now as f64 - lag;
        // The newest entry at or before `t`.
        let (mut lo, mut hi) = (0, self.n - 1);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.back(mid).at as f64 <= t {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        let a = *self.back(lo);
        let next = (lo > 0).then(|| *self.back(lo - 1));
        let dt = (t - a.at as f64).max(0.0) / self.sr;
        for (i, d) in decks.iter_mut().enumerate() {
            // Another track, or a deck that stood still then and now (cueing up): what is there now.
            if a.gen[i] != d.gen || (a.speed[i] == 0.0 && d.speed == 0.0) {
                continue;
            }
            let mut p = a.pos[i] + a.speed[i] * dt;
            if let Some(b) = next.filter(|b| b.gen[i] == a.gen[i]) {
                let span = (b.at - a.at) as f64 / self.sr;
                // Straight on to the next entry, unless it lies across a jump or a loop's seam.
                let moved = b.pos[i] - a.pos[i];
                if span > 0.0 && (moved - a.speed[i] * span).abs() < 0.5 * span.max(0.002) + (b.speed[i] - a.speed[i]).abs() * span {
                    p = a.pos[i] + moved * dt / span;
                }
            }
            d.heard = p.clamp(0.0, d.duration.max(0.0));
            d.heard_rate = a.speed[i];
        }
    }
}
