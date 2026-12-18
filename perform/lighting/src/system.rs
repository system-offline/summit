//! [`LightingSystem`]: the whole subsystem while Lighting is on. The host keeps it in an
//! `Option` and drops it to turn lighting off: the render thread is stopped and joined, outputs
//! get a blackout frame and are closed, shows are freed. Nothing of it exists while off.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::output::{DmxOutput, OutputSpec};
use crate::render::{DeckLight, DeckShow, MixInput, PreparedShow, Renderer, Settings};
use crate::show::{Look, Show};
use crate::venue::Venue;

pub const FPS: f64 = 44.0;

/// Where the renderer gets the decks from. Implemented over the engine's frame in perform_ffi.
pub trait DeckSource: Send + 'static {
    /// Latest deck state. Must not block on the audio thread.
    fn read(&mut self) -> MixInput;
    /// Host clock, seconds (same clock as `MixInput::published_at`).
    fn now(&mut self) -> f64;
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub running: bool,
    /// Measured frames per second (last second).
    pub fps: f32,
    pub frames: u64,
    pub deck_light: [DeckLight; 2],
    pub weights: [f32; 2],
    pub positions: [f64; 2],
    /// Track id of the show on each deck ("" = none).
    pub show_ids: [String; 2],
    pub output: String,
    pub output_error: Option<String>,
    /// Render + send time per frame, µs (smoothed).
    pub render_us: f32,
    pub settings: Settings,
}

#[derive(Default)]
struct Published {
    status: Status,
    looks: Vec<Look>,
    universes: Vec<(u16, [u8; 512])>,
}

#[derive(Default)]
struct Pending {
    settings: Settings,
    decks: [Option<Option<DeckShow>>; 2],
    output: Option<Option<Box<dyn DmxOutput>>>,
}

pub struct LightingSystem {
    venue: Arc<Venue>,
    pending: Arc<Mutex<Pending>>,
    published: Arc<Mutex<Published>>,
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
    seq: Arc<AtomicU64>,
}

/// Count of render threads alive in the process (tests check the toggle frees them).
pub static RENDER_THREADS: AtomicU64 = AtomicU64::new(0);

impl LightingSystem {
    /// Start the subsystem: spawns the 44 Hz render thread.
    pub fn start(venue: Venue, source: Box<dyn DeckSource>, settings: Settings) -> Result<LightingSystem, String> {
        let venue = Arc::new(venue);
        let pending = Arc::new(Mutex::new(Pending { settings, ..Default::default() }));
        let published = Arc::new(Mutex::new(Published::default()));
        let (tx, rx) = mpsc::channel::<()>();
        let seq = Arc::new(AtomicU64::new(0));
        let (p2, pub2, v2, s2) = (pending.clone(), published.clone(), (*venue).clone(), seq.clone());
        RENDER_THREADS.fetch_add(1, Ordering::SeqCst);
        let thread = std::thread::Builder::new()
            .name("summit-lighting".into())
            .spawn(move || {
                run(v2, source, p2, pub2, rx, s2);
                RENDER_THREADS.fetch_sub(1, Ordering::SeqCst);
            })
            .map_err(|e| {
                RENDER_THREADS.fetch_sub(1, Ordering::SeqCst);
                format!("lighting thread: {e}")
            })?;
        Ok(LightingSystem { venue, pending, published, stop: Some(tx), thread: Some(thread), seq })
    }

    pub fn venue(&self) -> &Venue {
        &self.venue
    }

    /// Put a show on a deck (None = back to autoloop). `gen` = the deck's load generation the show
    /// belongs to (None = whatever track is on the deck at the next frame).
    pub fn load_show(&self, deck: usize, show: Option<Show>, gen: Option<u64>) {
        let ds = show.map(|s| DeckShow { show: Arc::new(PreparedShow::new(s, &self.venue)), gen });
        self.pending.lock().unwrap().decks[deck.min(1)] = Some(ds);
    }

    pub fn set_output(&self, spec: &OutputSpec) -> Result<(), String> {
        let out = spec.open()?;
        self.pending.lock().unwrap().output = Some(out);
        Ok(())
    }

    /// Replace the output with an already-built one (custom drivers, tests).
    pub fn set_output_boxed(&self, out: Option<Box<dyn DmxOutput>>) {
        self.pending.lock().unwrap().output = Some(out);
    }

    pub fn settings(&self) -> Settings {
        self.pending.lock().unwrap().settings.clone()
    }

    pub fn update_settings(&self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.pending.lock().unwrap().settings);
    }

    pub fn status(&self) -> Status {
        self.published.lock().unwrap().status.clone()
    }

    /// Copy the current per-fixture looks (venue fixture order) into `out`; returns how many.
    pub fn looks(&self, out: &mut [Look]) -> usize {
        let p = self.published.lock().unwrap();
        let n = p.looks.len().min(out.len());
        out[..n].copy_from_slice(&p.looks[..n]);
        p.looks.len()
    }

    pub fn universes(&self) -> Vec<(u16, [u8; 512])> {
        self.published.lock().unwrap().universes.clone()
    }

    /// Frames rendered so far.
    pub fn frames(&self) -> u64 {
        self.seq.load(Ordering::Relaxed)
    }

    /// Block until at least `n` more frames were rendered (tests), up to `timeout`.
    pub fn wait_frames(&self, n: u64, timeout: Duration) -> bool {
        let target = self.frames() + n;
        let t0 = Instant::now();
        while self.frames() < target {
            if t0.elapsed() > timeout {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        true
    }
}

impl Drop for LightingSystem {
    fn drop(&mut self) {
        drop(self.stop.take()); // wakes the thread immediately
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(
    venue: Venue,
    mut source: Box<dyn DeckSource>,
    pending: Arc<Mutex<Pending>>,
    published: Arc<Mutex<Published>>,
    stop: mpsc::Receiver<()>,
    seq: Arc<AtomicU64>,
) {
    let universe_ids = venue.universes();
    let mut r = Renderer::new(venue);
    let mut output: Option<Box<dyn DmxOutput>> = None;
    let mut output_error: Option<String> = None;
    let period = Duration::from_secs_f64(1.0 / FPS);
    let mut next = Instant::now();
    let mut fps_t0 = Instant::now();
    let mut fps_n = 0u32;
    let mut fps = 0f32;
    let mut render_us = 0f32;
    let mut settings;
    loop {
        let now_i = Instant::now();
        let wait = next.saturating_duration_since(now_i);
        match stop.recv_timeout(wait) {
            Err(RecvTimeoutError::Timeout) => {}
            _ => break,
        }
        next += period;
        let now_i = Instant::now();
        if next < now_i {
            next = now_i + period; // fell behind (sleep/suspend): don't burst
        }
        let t0 = Instant::now();
        {
            let mut p = pending.lock().unwrap();
            settings = p.settings.clone();
            for i in 0..2 {
                if let Some(ds) = p.decks[i].take() {
                    r.decks[i] = ds;
                }
            }
            if let Some(o) = p.output.take() {
                if let Some(mut old) = output.take() {
                    old.blackout(&universe_ids);
                }
                output = o;
                output_error = None;
            }
        }
        let input = source.read();
        let now = source.now();
        r.render(&input, now, &settings);
        if let Some(o) = output.as_mut() {
            output_error = o.send(&r.universes).err();
        }
        let dt = t0.elapsed().as_secs_f32() * 1e6;
        render_us = if render_us == 0.0 { dt } else { render_us * 0.95 + dt * 0.05 };
        fps_n += 1;
        if fps_t0.elapsed() >= Duration::from_secs(1) {
            fps = fps_n as f32 / fps_t0.elapsed().as_secs_f32();
            fps_n = 0;
            fps_t0 = Instant::now();
        }
        {
            let mut p = published.lock().unwrap();
            p.looks.clear();
            p.looks.extend_from_slice(&r.looks);
            p.universes.clear();
            p.universes.extend_from_slice(&r.universes);
            let st = &mut p.status;
            st.running = true;
            st.fps = fps;
            st.frames += 1;
            st.deck_light = r.deck_light;
            st.weights = r.weights;
            st.positions = r.positions;
            for i in 0..2 {
                st.show_ids[i].clear();
                if let Some(ds) = &r.decks[i] {
                    st.show_ids[i].push_str(&ds.show.compiled.show.meta.track_id);
                }
            }
            st.output = output.as_ref().map(|o| o.name()).unwrap_or_default();
            st.output_error = output_error.clone();
            st.render_us = render_us;
            st.settings = settings.clone();
        }
        seq.fetch_add(1, Ordering::Relaxed);
    }
    // off: leave the rig dark, then close the output (drop)
    if let Some(mut o) = output.take() {
        o.blackout(&universe_ids);
    }
    published.lock().unwrap().status.running = false;
}
