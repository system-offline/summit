//! Audio health and the output watchdog (Recording & Reliability).
//!
//! The audio callback reports every buffer to a [`CallbackClock`] (owned by the callback, no
//! locks, no allocation), which updates the shared [`Health`] atomics:
//! - **dropouts**: the device's playback timestamps jump by more than the buffer we gave it (the
//!   device played something we did not write: an underrun), or the callback could not get the
//!   core (`try_lock` contention → a silent buffer);
//! - **overruns**: rendering took longer than the buffer lasts (the cause of most dropouts);
//! - **xruns**: the backend said so (CoreAudio rarely reports these; the timestamps are the truth).
//!
//! The output thread asks [`Health::stalled`] every loop: a stream that stops calling back
//! (device gone without an error, driver hang) is reopened, like a device error. Every loss and
//! recovery becomes a [`HealthEvent`] the app shows ("Audio device lost — back on X after 140 ms;
//! decks kept their place").

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::state::{host_seconds, host_ticks};

/// A stream with no callback for this long is treated as dead and reopened.
pub const STALL_AFTER: Duration = Duration::from_millis(500);

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct HealthEvent {
    /// Seconds on the host clock (`host_seconds`).
    pub at: f64,
    /// `lost` | `recovered` | `dropout` | `stall`
    pub kind: String,
    pub message: String,
    /// For `recovered`: ms from the loss to the first buffer on the new stream.
    pub recovery_ms: Option<f64>,
    pub device: Option<String>,
}

/// Shared counters. All updates from the audio thread are relaxed atomics.
#[derive(Default)]
pub struct Health {
    pub callbacks: AtomicU64,
    pub frames: AtomicU64,
    pub dropouts: AtomicU64,
    /// Silent buffers because the core was busy (device switch in progress).
    pub starved: AtomicU64,
    pub overruns: AtomicU64,
    pub xruns: AtomicU64,
    /// [crashproof] Buffers played as silence because rendering panicked (caught in the callback).
    pub render_panics: AtomicU64,
    reported_panics: AtomicU64,
    /// Host ticks of the last callback (0 = none yet on this stream).
    pub last_callback: AtomicU64,
    /// Worst render time / buffer duration since the last read, ×1000.
    pub worst_load_milli: AtomicU64,
    /// The same since the log last looked (`HealthLog`).
    recent_load_milli: AtomicU64,
    /// Worst inter-callback wall-clock gap (`t0 - prev_t1`) in microseconds since the last log window.
    pub max_gap_us: AtomicU64,
    /// Number of live CoreAudio HAL device/default queries performed since the last log window.
    pub hal_queries: AtomicU64,
    /// Device lost / reopen requested and not yet back: the host ticks of the loss (0 = fine).
    lost_at: AtomicU64,
    lost_flag: AtomicBool,
    /// The stream was paused: the jump in its timestamps when it starts again is no dropout.
    resumed: AtomicBool,
    /// Host ticks when the current stream was opened (0 = none).
    opened_at: AtomicU64,
    pub recoveries: AtomicU64,
    pub last_recovery_us: AtomicU64,
    events: Mutex<VecDeque<HealthEvent>>,
    event_seq: AtomicU64,
    /// Dropouts already reported as events (the watchdog turns new ones into events).
    reported_dropouts: AtomicU64,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct HealthState {
    pub callbacks: u64,
    pub dropouts: u64,
    pub starved: u64,
    pub overruns: u64,
    pub xruns: u64,
    /// [crashproof] Buffers silenced because the render panicked (0 in a healthy set).
    pub render_panics: u64,
    pub recoveries: u64,
    pub last_recovery_ms: Option<f64>,
    /// Seconds since the last audio callback (None before the first).
    pub since_callback: Option<f64>,
    /// True while the device is lost and the watchdog is reopening.
    pub recovering: bool,
    pub worst_load: f32,
    /// Grows with every event; the app toasts the new ones.
    pub event_seq: u64,
    /// Last 32 events, oldest first.
    pub events: Vec<HealthEvent>,
}

impl Health {
    fn push(&self, e: HealthEvent) {
        if let Ok(mut q) = self.events.lock() {
            if q.len() >= 32 {
                q.pop_front();
            }
            q.push_back(e);
            self.event_seq.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// The stream went away (error, device removed, watchdog). Not real-time.
    pub fn mark_lost(&self, why: &str) {
        if !self.lost_flag.swap(true, Ordering::SeqCst) {
            self.lost_at.store(host_ticks().max(1), Ordering::SeqCst);
            self.push(HealthEvent { at: host_seconds(host_ticks()), kind: "lost".into(), message: why.into(), recovery_ms: None, device: None });
        }
        self.last_callback.store(0, Ordering::SeqCst);
        self.opened_at.store(0, Ordering::SeqCst);
    }

    /// A new stream is open (not real-time). The recovery completes at its first callback.
    pub fn stream_opened(&self) {
        self.last_callback.store(0, Ordering::SeqCst);
        self.opened_at.store(host_ticks().max(1), Ordering::SeqCst);
    }

    /// [perf] The stream was stopped on purpose (nothing loaded): silence from it is not a stall.
    pub fn stream_paused(&self) {
        self.opened_at.store(0, Ordering::SeqCst);
        self.last_callback.store(0, Ordering::SeqCst);
        self.resumed.store(true, Ordering::SeqCst);
    }

    /// Called by the output thread: completes a pending recovery once the new stream runs.
    pub fn poll(&self, device: Option<&str>) {
        if self.lost_flag.load(Ordering::SeqCst) {
            let cb = self.last_callback.load(Ordering::SeqCst);
            let lost = self.lost_at.load(Ordering::SeqCst);
            if cb != 0 && cb >= lost {
                let ms = (host_seconds(cb) - host_seconds(lost)).max(0.0) * 1000.0;
                self.lost_flag.store(false, Ordering::SeqCst);
                self.lost_at.store(0, Ordering::SeqCst);
                self.recoveries.fetch_add(1, Ordering::SeqCst);
                self.last_recovery_us.store((ms * 1000.0) as u64, Ordering::SeqCst);
                self.push(HealthEvent {
                    at: host_seconds(cb),
                    kind: "recovered".into(),
                    message: format!("audio back on {} after {:.0} ms", device.unwrap_or("the output"), ms),
                    recovery_ms: Some(ms),
                    device: device.map(str::to_string),
                });
            }
        }
        let p = self.render_panics.load(Ordering::Relaxed);
        let seen_p = self.reported_panics.swap(p, Ordering::SeqCst);
        if p > seen_p {
            self.push(HealthEvent {
                at: host_seconds(host_ticks()),
                kind: "render_panic".into(),
                message: format!("audio engine error: {} buffer{} played as silence (caught, the app kept running)", p - seen_p, if p - seen_p == 1 { "" } else { "s" }),
                recovery_ms: None,
                device: device.map(str::to_string),
            });
        }
        let d = self.dropouts.load(Ordering::Relaxed) + self.starved.load(Ordering::Relaxed);
        let seen = self.reported_dropouts.swap(d, Ordering::SeqCst);
        if d > seen {
            // One event per burst (the app shows the count; it doesn't need one toast per buffer).
            self.push(HealthEvent {
                at: host_seconds(host_ticks()),
                kind: "dropout".into(),
                message: format!("{} audio dropout{}", d - seen, if d - seen == 1 { "" } else { "s" }),
                recovery_ms: None,
                device: device.map(str::to_string),
            });
        }
    }

    /// The current stream has not called back for `after` (it was running before).
    pub fn stalled(&self, after: Duration) -> bool {
        let now = host_seconds(host_ticks());
        let cb = self.last_callback.load(Ordering::SeqCst);
        if cb != 0 {
            return now - host_seconds(cb) > after.as_secs_f64();
        }
        // opened but never called back
        let op = self.opened_at.load(Ordering::SeqCst);
        op != 0 && now - host_seconds(op) > 2.0 * after.as_secs_f64()
    }

    pub fn state(&self) -> HealthState {
        let cb = self.last_callback.load(Ordering::SeqCst);
        let us = self.last_recovery_us.load(Ordering::SeqCst);
        HealthState {
            callbacks: self.callbacks.load(Ordering::Relaxed),
            dropouts: self.dropouts.load(Ordering::Relaxed),
            starved: self.starved.load(Ordering::Relaxed),
            overruns: self.overruns.load(Ordering::Relaxed),
            xruns: self.xruns.load(Ordering::Relaxed),
            render_panics: self.render_panics.load(Ordering::Relaxed),
            recoveries: self.recoveries.load(Ordering::SeqCst),
            last_recovery_ms: if self.recoveries.load(Ordering::SeqCst) > 0 { Some(us as f64 / 1000.0) } else { None },
            since_callback: if cb == 0 { None } else { Some((host_seconds(host_ticks()) - host_seconds(cb)).max(0.0)) },
            recovering: self.lost_flag.load(Ordering::SeqCst),
            worst_load: self.worst_load_milli.load(Ordering::Relaxed) as f32 / 1000.0,
            event_seq: self.event_seq.load(Ordering::SeqCst),
            events: self.events.lock().map(|q| q.iter().cloned().collect()).unwrap_or_default(),
        }
    }

    /// Zero the counters (the "reset" in the app's health view, and measurements).
    pub fn reset_counters(&self) {
        for a in [&self.dropouts, &self.starved, &self.overruns, &self.xruns, &self.worst_load_milli, &self.max_gap_us, &self.hal_queries] {
            a.store(0, Ordering::SeqCst);
        }
        self.reported_dropouts.store(0, Ordering::SeqCst);
    }
}

/// The rest of a log line: what was going on.
pub struct LogContext {
    pub decks_playing: usize,
    pub buffer_frames: Option<u32>,
    pub rate: Option<u32>,
    pub engine_rate: u32,
    pub device: Option<String>,
}

/// At most one line of counters per this long (what happens in between is added up in the next line).
const LOG_EVERY: Duration = Duration::from_secs(2);
/// Past this size the file is moved to `<name>.old` and a new one begun.
const LOG_MAX: u64 = 4 << 20;

/// Writes what went wrong with the sound to a local text file, one plain line per event. Called by the engine's
/// housekeeping thread, never by the audio thread. A file that can't be written is no error: the counters remain.
pub struct HealthLog {
    path: std::path::PathBuf,
    seen: [u64; 5],
    seq: Option<u64>,
    pending: [u64; 5],
    worst: u64,
    worst_gap_us: u64,
    hal_queries: u64,
    last: Option<Instant>,
}

impl HealthLog {
    pub fn new(path: std::path::PathBuf) -> HealthLog {
        HealthLog { path, seen: [0; 5], seq: None, pending: [0; 5], worst: 0, worst_gap_us: 0, hal_queries: 0, last: None }
    }

    pub fn poll(&mut self, h: &Health, ctx: impl FnOnce() -> LogContext) {
        const WHAT: [(&str, &str); 5] = [
            ("dropout", "dropouts"),
            ("silent buffer (engine busy)", "silent buffers (engine busy)"),
            ("overrun", "overruns"),
            ("device xrun", "device xruns"),
            ("silent buffer (engine error)", "silent buffers (engine error)"),
        ];
        let load = h.recent_load_milli.swap(0, Ordering::Relaxed);
        let gap_us = h.max_gap_us.swap(0, Ordering::Relaxed);
        let hal_q = h.hal_queries.swap(0, Ordering::Relaxed);
        self.worst_gap_us = self.worst_gap_us.max(gap_us);
        self.hal_queries = self.hal_queries.saturating_add(hal_q);
        for (k, c) in [&h.dropouts, &h.starved, &h.overruns, &h.xruns, &h.render_panics].into_iter().enumerate() {
            let v = c.load(Ordering::Relaxed);
            // (Smaller than before: the counters were reset.)
            self.pending[k] += if v >= self.seen[k] { v - self.seen[k] } else { v };
            self.seen[k] = v;
        }
        let counted = self.pending.iter().any(|&n| n > 0);
        if counted {
            self.worst = self.worst.max(load);
        }
        let mut lines = Vec::new();
        let seq = h.event_seq.load(Ordering::SeqCst);
        let new = seq - self.seq.replace(seq).unwrap_or(0).min(seq);
        if new > 0 {
            let q = h.events.lock().unwrap_or_else(|e| e.into_inner());
            // Dropouts and engine errors are in the counters.
            let other = |e: &&HealthEvent| e.kind != "dropout" && e.kind != "render_panic";
            lines.extend(q.iter().skip(q.len().saturating_sub(new as usize)).filter(other).map(|e| format!("{}: {}", e.kind, e.message)));
        }
        if counted && self.last.is_none_or(|t| t.elapsed() >= LOG_EVERY) {
            let n = std::mem::take(&mut self.pending);
            let what: Vec<String> = (0..5).filter(|&k| n[k] > 0).map(|k| format!("{} {}", n[k], if n[k] == 1 { WHAT[k].0 } else { WHAT[k].1 })).collect();
            let mut line = format!("{}, worst load {:.0} %", what.join(", "), std::mem::take(&mut self.worst) as f64 / 10.0);
            let worst_gap = std::mem::take(&mut self.worst_gap_us);
            if worst_gap > 0 {
                line += &format!(", worst gap {:.1} ms", worst_gap as f64 / 1000.0);
            }
            let hq = std::mem::take(&mut self.hal_queries);
            if hq > 0 {
                line += &format!(", hal_queries {hq}");
            }
            lines.push(line);
            self.last = Some(Instant::now());
        }
        if lines.is_empty() {
            return;
        }
        let c = ctx();
        let or = |v: Option<u32>| v.map_or("?".into(), |v| v.to_string());
        let mut text = String::new();
        for l in lines {
            text += &format!(
                "{} audio: {l}, {} deck{} playing, {} frames at {} Hz (engine {} Hz), {}\n",
                local_time(),
                c.decks_playing,
                if c.decks_playing == 1 { "" } else { "s" },
                or(c.buffer_frames),
                or(c.rate),
                c.engine_rate,
                c.device.as_deref().unwrap_or("no device")
            );
        }
        use std::io::Write;
        if std::fs::metadata(&self.path).is_ok_and(|m| m.len() > LOG_MAX) {
            let mut old = self.path.clone().into_os_string();
            old.push(".old");
            let _ = std::fs::rename(&self.path, old);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&self.path) {
            let _ = f.write_all(text.as_bytes());
        }
    }
}

fn local_time() -> String {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    #[cfg(unix)]
    {
        // SAFETY: localtime_r fills the struct we pass.
        unsafe {
            let mut t: libc::tm = std::mem::zeroed();
            if !libc::localtime_r(&(s as libc::time_t), &mut t).is_null() {
                return format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec);
            }
        }
    }
    format!("{s}")
}

/// Run the calling thread at user-interactive QoS (macOS): the output watchdog / silent clock.
/// The audio callback itself is CoreAudio's real-time thread and needs nothing.
pub fn raise_thread_qos() {
    #[cfg(target_vendor = "apple")]
    {
        extern "C" {
            fn pthread_set_qos_class_self_np(qos: u32, relative_priority: i32) -> i32;
        }
        const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;
        unsafe {
            pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
        }
    }
}

/// Per-stream callback bookkeeping, owned by the audio callback (no locks, no allocation).
pub struct CallbackClock {
    rate: f64,
    next_playback_ns: Option<u128>,
    t0: Option<Instant>,
    prev_end: Option<Instant>,
    frames: usize,
}

impl CallbackClock {
    pub fn new(device_rate: u32) -> Self {
        CallbackClock { rate: device_rate.max(1) as f64, next_playback_ns: None, t0: None, prev_end: None, frames: 0 }
    }

    /// Start of a callback: `playback_ns` = the device's playback timestamp for this buffer.
    #[inline]
    pub fn begin(&mut self, h: &Health, playback_ns: Option<u128>, frames: usize) {
        let now = Instant::now();
        self.frames = frames;
        if h.resumed.load(Ordering::Relaxed) {
            h.resumed.store(false, Ordering::Relaxed);
            self.next_playback_ns = None;
            self.prev_end = None;
        } else if let Some(prev) = self.prev_end {
            let gap_us = now.saturating_duration_since(prev).as_micros().min(u64::MAX as u128) as u64;
            h.max_gap_us.fetch_max(gap_us, Ordering::Relaxed);
        }
        self.t0 = Some(now);
        let dur_ns = (frames as f64 / self.rate * 1e9) as u128;
        if let (Some(expect), Some(at)) = (self.next_playback_ns, playback_ns) {
            // Late by more than half a buffer (and at least 1 ms): the device played a gap.
            let tol = (dur_ns / 2).max(1_000_000);
            if at > expect + tol {
                h.dropouts.fetch_add(1, Ordering::Relaxed);
            }
        }
        self.next_playback_ns = playback_ns.map(|p| p + dur_ns);
        h.callbacks.fetch_add(1, Ordering::Relaxed);
        h.frames.fetch_add(frames as u64, Ordering::Relaxed);
        h.last_callback.store(host_ticks().max(1), Ordering::Relaxed);
    }

    /// The core was busy: this buffer is silence.
    #[inline]
    pub fn starved(&self, h: &Health) {
        h.starved.fetch_add(1, Ordering::Relaxed);
    }

    /// End of a callback: count an overrun when rendering took longer than the buffer lasts.
    #[inline]
    pub fn end(&mut self, h: &Health) {
        if let Some(t0) = self.t0.take() {
            let end = Instant::now();
            self.prev_end = Some(end);
            let budget = self.frames as f64 / self.rate;
            if budget > 0.0 {
                let load = end.saturating_duration_since(t0).as_secs_f64() / budget;
                if load > 1.0 {
                    h.overruns.fetch_add(1, Ordering::Relaxed);
                }
                let milli = (load * 1000.0) as u64;
                if milli > h.worst_load_milli.load(Ordering::Relaxed) {
                    h.worst_load_milli.store(milli, Ordering::Relaxed);
                }
                h.recent_load_milli.fetch_max(milli, Ordering::Relaxed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_detect_gaps() {
        let h = Health::default();
        let mut c = CallbackClock::new(48000);
        let buf_ns = (256.0 / 48000.0 * 1e9) as u128;
        let mut t = 1_000_000_000u128;
        for _ in 0..100 {
            c.begin(&h, Some(t), 256);
            c.end(&h);
            t += buf_ns;
        }
        assert_eq!(h.dropouts.load(Ordering::Relaxed), 0);
        // the device skipped two buffers
        t += 2 * buf_ns;
        c.begin(&h, Some(t), 256);
        c.end(&h);
        assert_eq!(h.dropouts.load(Ordering::Relaxed), 1);
        // small jitter is not a dropout
        t += buf_ns + 100_000;
        c.begin(&h, Some(t), 256);
        assert_eq!(h.dropouts.load(Ordering::Relaxed), 1);
        assert_eq!(h.callbacks.load(Ordering::Relaxed), 102);
    }

    #[test]
    fn a_pause_on_purpose_is_no_stall_and_no_dropout() {
        let h = Health::default();
        let mut c = CallbackClock::new(48000);
        c.begin(&h, Some(1_000_000_000), 256);
        h.stream_paused();
        std::thread::sleep(Duration::from_millis(20));
        assert!(!h.stalled(Duration::from_millis(5)));
        h.stream_opened();
        c.begin(&h, Some(90_000_000_000), 256);
        c.begin(&h, Some(90_005_333_333), 256);
        assert_eq!(h.dropouts.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn loss_and_recovery_become_events() {
        let h = Health::default();
        let mut c = CallbackClock::new(48000);
        c.begin(&h, Some(1), 256);
        assert!(!h.stalled(Duration::from_millis(500)));
        h.mark_lost("device removed (test)");
        assert!(h.state().recovering);
        h.poll(Some("Speakers"));
        assert!(h.state().recovering, "no callback on the new stream yet");
        std::thread::sleep(Duration::from_millis(5));
        h.stream_opened();
        c.begin(&h, Some(2), 256);
        h.poll(Some("Speakers"));
        let s = h.state();
        assert!(!s.recovering);
        assert_eq!(s.recoveries, 1);
        assert!(s.last_recovery_ms.unwrap() >= 4.0, "{s:?}");
        let kinds: Vec<_> = s.events.iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(kinds, ["lost", "recovered"]);
    }

    #[test]
    fn stall_detected() {
        let h = Health::default();
        h.last_callback.store(host_ticks(), Ordering::SeqCst);
        assert!(!h.stalled(Duration::from_millis(30)));
        std::thread::sleep(Duration::from_millis(40));
        assert!(h.stalled(Duration::from_millis(30)));
    }
}
