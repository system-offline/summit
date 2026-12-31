//! [`LightingSystem`]: the whole subsystem while Lighting is on. The host keeps it in an
//! `Option` and drops it to turn lighting off: the render thread is stopped and joined, outputs
//! get a blackout frame and are closed, shows are freed. Nothing of it exists while off.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::output::{DmxOutput, OutputSpec};
use crate::live::{LiveCmd, LiveStatus};
use crate::render::{DECKS, DeckLight, DeckShow, MixInput, PreparedShow, Renderer, Settings};
use crate::show::{Look, Show};
use crate::venue::Venue;

pub const FPS: f64 = 44.0;

/// Where the renderer gets the decks from. Implemented over the engine's frame in perform_ffi.
pub trait DeckSource: Send + 'static {
    /// Latest deck state. Must not block on the audio thread.
    fn read(&mut self) -> MixInput;
    /// Host clock, seconds (same clock as `MixInput::published_at`).
    fn now(&mut self) -> f64;
    /// Sources that pick their own shows (Pro DJ Link: the matched track's show) hand them over
    /// here, polled once per frame after `read()`: `(deck, show or None = autoloop, load_gen)`.
    /// Must not block (load from disk elsewhere). Default: none (the host loads shows).
    fn take_show(&mut self) -> Option<(usize, Option<crate::show::Show>, u64)> {
        None
    }
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub running: bool,
    /// Measured frames per second (last second).
    pub fps: f32,
    pub frames: u64,
    pub deck_light: [DeckLight; DECKS],
    pub weights: [f32; DECKS],
    /// [mixlight] The mix brain's decision this frame (Auto): lead, roles, share.
    pub mix: crate::mix::MixOut,
    pub positions: [f64; DECKS],
    /// Track id of the show on each deck ("" = none).
    pub show_ids: [String; DECKS],
    pub output: String,
    pub output_error: Option<String>,
    /// Render + send time per frame, µs (smoothed).
    pub render_us: f32,
    pub settings: Settings,
    /// Overrides, scene / stack, fog, beat clock.
    pub live: LiveStatus,
    /// [energy] the level playing and each deck's mix towards its Low variant.
    pub energy: crate::energy::live::EnergyStatus,
    /// [colorsets] the night's theme and each deck's variant in it.
    pub theme: crate::colorsets::live::ThemeStatus,
    /// [flash] the flash limit, and whether it is holding back.
    pub flash: crate::flash::FlashStatus,
}

#[derive(Default)]
struct Published {
    status: Status,
    looks: Vec<Look>,
    /// Build movement per fixture (empty when nothing moves: the common case).
    motion: Vec<crate::build::Motion>,
    universes: Vec<(u16, [u8; 512])>,
    /// [pixels] per-cell looks, `max(1, cells)` per fixture in venue order (empty: no pixel fixtures).
    cells: Vec<Look>,
    /// [pixels] running live pixel triggers.
    px_status: Vec<crate::pixels::live::PxStatus>,
    /// [perf] prepared shows the renderer let go (theme variants after a crossfade): freed by the
    /// readers (`take_retired`), never on the render thread.
    retired: Vec<Arc<PreparedShow>>,
}

/// [perf] Lock without waiting: None when another thread holds it right now (a poisoned lock is used).
fn try_lock<T>(m: &Mutex<T>) -> Option<std::sync::MutexGuard<'_, T>> {
    match m.try_lock() {
        Ok(g) => Some(g),
        Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => None,
    }
}

/// [perf] The render thread as a Mach time-constraint (real-time) thread, like an audio thread:
/// woken on time for each 44 Hz frame even with every core busy. Falls back to the
/// user-interactive QoS class.
fn raise_render_thread() {
    #[cfg(target_os = "macos")]
    #[allow(deprecated)]
    unsafe {
        let mut tb = libc::mach_timebase_info { numer: 0, denom: 0 };
        libc::mach_timebase_info(&mut tb);
        let ns = |n: f64| (n * tb.denom as f64 / tb.numer.max(1) as f64) as u32;
        let period = 1e9 / FPS;
        let mut pol = libc::thread_time_constraint_policy_data_t {
            period: ns(period),
            computation: ns(2e6),
            constraint: ns(8e6),
            preemptible: 1,
        };
        let ok = libc::thread_policy_set(
            libc::mach_thread_self(),
            libc::THREAD_TIME_CONSTRAINT_POLICY as libc::thread_policy_flavor_t,
            &mut pol as *mut _ as libc::thread_policy_t,
            libc::THREAD_TIME_CONSTRAINT_POLICY_COUNT,
        );
        if ok != 0 {
            libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
        }
    }
}

#[derive(Default)]
struct Pending {
    settings: Settings,
    decks: [Option<Option<DeckShow>>; DECKS],
    /// [dropsync] deck grid to follow: Some(None) = stop following.
    grids: [Option<Option<(u64, Arc<Vec<f64>>)>>; DECKS],
    output: Option<Option<Box<dyn DmxOutput>>>,
    /// Live commands, drained every frame (in order).
    live: Vec<LiveCmd>,
    /// Replace the venue (venue editor applied live).
    venue: Option<Venue>,
    /// Edited show: replace the show of any deck playing this track id (keeps its binding).
    /// [perf] prepared on the caller's thread (like `load_show`), never on the render thread.
    replace: Vec<Arc<PreparedShow>>,
    /// Raw MIDI messages from a control surface, handled in the render thread.
    midi: Vec<Vec<u8>>,
    /// Handler handed to the render thread at the next frame (Some(None) = remove).
    surface: Option<Option<Box<dyn SurfaceHandler>>>,
    /// [energy] the global level, when it was changed.
    energy: Option<crate::energy::EnergyLevel>,
    /// [colorsets] the night's theme, when it was changed (Some(None) = no colour set).
    theme: Option<Option<Arc<crate::colorsets::live::Active>>>,
    /// [rig] Follow another engine's decks from the next frame on (`LightingSystem::attach`).
    attach: Option<(Box<dyn DeckSource>, PublishHook)>,
    /// [rig] The source it replaced, for the caller to free (it may hold the last reference to an engine).
    detached: Option<Box<dyn DeckSource>>,
}

/// Something that turns MIDI from a control surface into live commands and LED feedback; runs in
/// the render thread (`control.rs`).
pub trait SurfaceHandler: Send + 'static {
    fn handle(&mut self, msg: &[u8], settings: &mut Settings, live: &mut dyn FnMut(LiveCmd), status: &Status);
    /// The surface went away (unplugged, replaced): release what is held down on it.
    fn detach(&mut self, _live: &mut dyn FnMut(LiveCmd)) {}
    /// After each frame: compare the status to what the device shows and emit feedback (LEDs).
    fn feedback(&mut self, status: &Status);
}

/// [zerocopy] Called on the render thread after each published frame with the status, the venue, the
/// per-fixture looks and motion: copies into a seqlock region readers use without any lock. Must not
/// allocate or block.
pub type PublishHook = Box<dyn Fn(&Status, &Venue, &[Look], &[crate::build::Motion]) + Send + Sync>;

pub struct LightingSystem {
    hook: Arc<std::sync::OnceLock<PublishHook>>,
    venue: Mutex<Arc<Venue>>,
    pending: Arc<Mutex<Pending>>,
    published: Arc<Mutex<Published>>,
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
    seq: Arc<AtomicU64>,
}

/// Feeds raw MIDI into the render thread's control surface (see `LightingSystem::midi_inlet`).
#[derive(Clone)]
pub struct MidiInlet(Arc<Mutex<Pending>>);

impl MidiInlet {
    pub fn send(&self, msg: &[u8]) {
        let mut p = self.0.lock().unwrap();
        if p.midi.len() < 256 {
            p.midi.push(msg.to_vec());
        }
    }
}

/// Changes settings (blackout, master, roles…) and sends live commands without the owner's lock, so Blackout answers
/// at once whatever else the app is doing with the lights (see `LightingSystem::quick`).
#[derive(Clone)]
pub struct Quick(Arc<Mutex<Pending>>);

impl Quick {
    pub fn update_settings(&self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.0.lock().unwrap().settings);
    }

    pub fn send(&self, cmd: LiveCmd) {
        self.0.lock().unwrap().live.push(cmd);
    }
}

/// Count of render threads alive in the process (tests check the toggle frees them).
pub static RENDER_THREADS: AtomicU64 = AtomicU64::new(0);

impl LightingSystem {
    /// Start the subsystem: spawns the 44 Hz render thread.
    pub fn start(venue: Venue, source: Box<dyn DeckSource>, settings: Settings) -> Result<LightingSystem, String> {
        let venue = Arc::new(venue);
        let pending = Arc::new(Mutex::new(Pending { settings, ..Default::default() }));
        let published = Arc::new(Mutex::new(Published { retired: Vec::with_capacity(64), ..Default::default() }));
        let (tx, rx) = mpsc::channel::<()>();
        let seq = Arc::new(AtomicU64::new(0));
        let (p2, pub2, v2, s2) = (pending.clone(), published.clone(), (*venue).clone(), seq.clone());
        let hook: Arc<std::sync::OnceLock<PublishHook>> = Arc::default();
        let h2 = hook.clone();
        RENDER_THREADS.fetch_add(1, Ordering::SeqCst);
        let thread = std::thread::Builder::new()
            .name("summit-lighting".into())
            .spawn(move || {
                run(v2, source, p2, pub2, rx, s2, h2);
                RENDER_THREADS.fetch_sub(1, Ordering::SeqCst);
            })
            .map_err(|e| {
                RENDER_THREADS.fetch_sub(1, Ordering::SeqCst);
                format!("lighting thread: {e}")
            })?;
        Ok(LightingSystem { venue: Mutex::new(venue), pending, published, stop: Some(tx), thread: Some(thread), seq, hook })
    }

    /// [zerocopy] Install the render thread's publish hook (once per system; false if one is set).
    pub fn set_publish_hook(&self, h: PublishHook) -> bool {
        self.hook.set(h).is_ok()
    }

    /// [rig] Follow another deck source (Perform's audio engine was stopped or started again) without a restart: the
    /// output, holds, overrides, settings and venue stay; the decks' shows are dropped (they belong to the old
    /// engine's loads). Returns once the render thread let the old source go; it is freed here, never over there.
    pub fn attach(&self, source: Box<dyn DeckSource>, hook: PublishHook) -> bool {
        {
            let mut p = self.pending.lock().unwrap();
            p.attach = Some((source, hook));
            p.detached = None;
        }
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(1) {
            let old = self.pending.lock().unwrap().detached.take();
            if let Some(old) = old {
                drop(old);
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        false
    }

    pub fn venue(&self) -> Arc<Venue> {
        self.venue.lock().unwrap().clone()
    }

    /// Replace the running venue (venue editor): shows, scenes and overrides are re-resolved in the
    /// render thread; the output keeps running (its universes follow the venue).
    pub fn set_venue(&self, venue: Venue) {
        *self.venue.lock().unwrap() = Arc::new(venue.clone());
        self.pending.lock().unwrap().venue = Some(venue);
    }

    /// Queue a live command (override, scene, stack, fog); applied at the next frame (≤ 23 ms).
    pub fn send(&self, cmd: LiveCmd) {
        self.pending.lock().unwrap().live.push(cmd);
    }

    /// The timeline editor changed a show: decks currently playing that track id get it at once.
    pub fn replace_show(&self, show: Show) {
        let ps = Arc::new(PreparedShow::new(show, &self.venue())); // [perf] here, not on the render thread
        self.pending.lock().unwrap().replace.push(ps);
    }

    /// Feed raw MIDI from a control surface (any thread; handled in the render thread).
    pub fn midi_in(&self, msg: &[u8]) {
        let mut p = self.pending.lock().unwrap();
        if p.midi.len() < 256 {
            p.midi.push(msg.to_vec());
        }
    }

    /// A cloneable handle that feeds MIDI in from another thread (a CoreMIDI callback).
    pub fn midi_inlet(&self) -> MidiInlet {
        MidiInlet(self.pending.clone())
    }

    pub fn quick(&self) -> Quick {
        Quick(self.pending.clone())
    }

    /// Install (or remove) the control-surface handler.
    pub fn set_surface(&self, h: Option<Box<dyn SurfaceHandler>>) {
        self.pending.lock().unwrap().surface = Some(h);
    }

    /// Put a show on a deck (None = back to autoloop). `gen` = the deck's load generation the show
    /// belongs to (None = whatever track is on the deck at the next frame).
    pub fn load_show(&self, deck: usize, show: Option<Show>, gen: Option<u64>) {
        if deck >= DECKS {
            return;
        }
        let v = self.venue();
        let ds = show.map(|mut s| {
            crate::energy::boost::lift_legacy(&mut s);
            DeckShow { show: Arc::new(PreparedShow::new(s, &v)), gen }
        });
        self.pending.lock().unwrap().decks[deck] = Some(ds);
    }

    /// [dropsync] The beats (ms) of the grid deck `deck` plays for load generation `gen`: its show's
    /// section starts stay on their audio time and its beats ride this grid (`dropsync::build_warp`).
    /// None = the show's own clock.
    pub fn set_deck_grid(&self, deck: usize, grid: Option<(u64, Vec<f64>)>) {
        if deck >= DECKS {
            return;
        }
        self.pending.lock().unwrap().grids[deck] = Some(grid.map(|(g, b)| (g, Arc::new(b))));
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

    /// [energy] The global energy level (High / Low): every deck crossfades to that variant of its
    /// show over two beats.
    pub fn set_energy(&self, level: crate::energy::EnergyLevel) {
        self.pending.lock().unwrap().energy = Some(level);
    }

    /// [colorsets] The night's colour theme (None = no colour set: the shows' own colours). Every
    /// deck crossfades to its variant in that theme over two bars.
    pub fn set_theme(&self, theme: Option<crate::colorsets::live::Active>) {
        self.pending.lock().unwrap().theme = Some(theme.map(Arc::new));
    }

    pub fn settings(&self) -> Settings {
        self.pending.lock().unwrap().settings.clone()
    }

    pub fn update_settings(&self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.pending.lock().unwrap().settings);
    }

    /// [perf] Free the prepared shows the render thread let go (call from any non-real-time thread,
    /// e.g. with each UI status read; cheap when there is nothing).
    pub fn take_retired(&self) {
        let dead: Vec<Arc<PreparedShow>> = {
            let mut p = self.published.lock().unwrap();
            if p.retired.is_empty() {
                return;
            }
            p.retired.drain(..).collect()
        };
        drop(dead);
    }

    pub fn status(&self) -> Status {
        self.take_retired();
        self.published.lock().unwrap().status.clone()
    }

    /// Read the latest status without cloning it (per-display-frame paths).
    pub fn with_status<R>(&self, f: impl FnOnce(&Status) -> R) -> R {
        f(&self.published.lock().unwrap().status)
    }

    /// Copy the current per-fixture looks (venue fixture order) into `out`; returns how many.
    pub fn looks(&self, out: &mut [Look]) -> usize {
        self.take_retired();
        let p = self.published.lock().unwrap();
        let n = p.looks.len().min(out.len());
        out[..n].copy_from_slice(&p.looks[..n]);
        p.looks.len()
    }

    /// Movement per fixture this frame (pan/tilt -1..1, NaN = at rest) into `out`; false = nothing moves.
    pub fn motion(&self, out: &mut [crate::build::Motion]) -> bool {
        let p = self.published.lock().unwrap();
        if p.motion.is_empty() {
            return false;
        }
        let n = p.motion.len().min(out.len());
        out[..n].copy_from_slice(&p.motion[..n]);
        true
    }

    /// [pixels] Per-cell looks (`max(1, cells)` per fixture, venue order) into `out`; returns how
    /// many exist (0 = the venue has no pixel fixtures: use `looks`).
    pub fn cells(&self, out: &mut [Look]) -> usize {
        let p = self.published.lock().unwrap();
        let n = p.cells.len().min(out.len());
        out[..n].copy_from_slice(&p.cells[..n]);
        p.cells.len()
    }

    /// [pixels] Live pixel triggers running now.
    pub fn pixel_status(&self) -> Vec<crate::pixels::live::PxStatus> {
        self.published.lock().unwrap().px_status.clone()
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

fn with_parked(ids: &[u16], parked: &[(u16, [u8; 512])]) -> Vec<u16> {
    ids.iter().copied().chain(parked.iter().map(|p| p.0)).collect()
}

fn run(
    venue: Venue,
    mut source: Box<dyn DeckSource>,
    pending: Arc<Mutex<Pending>>,
    published: Arc<Mutex<Published>>,
    stop: mpsc::Receiver<()>,
    seq: Arc<AtomicU64>,
    hook: Arc<std::sync::OnceLock<PublishHook>>,
) {
    let mut universe_ids = venue.universes();
    let mut parked: Vec<(u16, [u8; 512])> = Vec::new(); // universes of earlier rigs on this output, at zero
    let mut sent: Vec<(u16, [u8; 512])> = Vec::new();
    let mut r = Renderer::new(venue);
    let mut surface: Option<Box<dyn SurfaceHandler>> = None;
    let mut cmds: Vec<LiveCmd> = Vec::new();
    let mut midi: Vec<Vec<u8>> = Vec::new();
    let mut replace: Vec<Arc<PreparedShow>> = Vec::new();
    let mut last_status = Status::default();
    let mut output: Option<Box<dyn DmxOutput>> = None;
    let mut output_error: Option<String> = None;
    let period = Duration::from_secs_f64(1.0 / FPS);
    let mut next = Instant::now();
    let mut fps_t0 = Instant::now();
    let mut fps_n = 0u32;
    let mut fps = 0f32;
    let mut render_us = 0f32;
    let mut settings = Settings::default();
    let mut output_name = String::new();
    let mut hook2: Option<PublishHook> = None; // [rig] the attached engine's region
    // [perf] the render thread is a real-time thread: 44 Hz DMX holds its cadence under CPU load
    raise_render_thread();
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
        let now = source.now();
        // [perf] never wait on a UI / worker thread: if one holds the queue right now, take it next frame
        if let Some(mut p) = try_lock(&pending) {
            if let Some(v) = p.venue.take() {
                let new = v.universes();
                // Lights on a universe the new rig doesn't use would hold their last look for ever: it goes on
                // being sent, at zero.
                parked.retain(|(u, _)| !new.contains(u));
                parked.extend(universe_ids.iter().filter(|u| !new.contains(u)).map(|u| (*u, [0u8; 512])));
                universe_ids = new;
                r.set_venue(v);
            }
            if let Some(h) = p.surface.take() {
                if let Some(mut old) = std::mem::replace(&mut surface, h) {
                    old.detach(&mut |c| p.live.push(c));
                }
            }
            std::mem::swap(&mut cmds, &mut p.live);
            std::mem::swap(&mut midi, &mut p.midi);
            std::mem::swap(&mut replace, &mut p.replace);
            // control surface: MIDI → settings (master, blackout) and live commands, this frame
            if let Some(h) = surface.as_mut() {
                for m in midi.drain(..) {
                    h.handle(&m, &mut p.settings, &mut |c| cmds.push(c), &last_status);
                }
            }
            midi.clear();
            // [rig] another engine's decks: before the new shows below, which are bound to its loads
            if let Some((new, h)) = p.attach.take() {
                p.detached = Some(std::mem::replace(&mut source, new));
                hook2 = Some(h);
                for i in 0..DECKS {
                    if let Some(old) = r.decks[i].take() {
                        r.theme.retire(old.show);
                    }
                    r.warps[i].set_grid(None);
                }
            }
            settings.clone_from(&p.settings); // [perf] no allocation per frame (autoloop name kept)
            if let Some(e) = p.energy.take() {
                r.energy.target = e; // [energy]
            }
            if let Some(t) = p.theme.take() {
                r.theme.target = t; // [colorsets]
            }
            for i in 0..DECKS {
                if let Some(ds) = p.decks[i].take() {
                    if let Some(old) = std::mem::replace(&mut r.decks[i], ds) {
                        r.theme.retire(old.show); // [perf] freed off the render thread
                    }
                }
                if let Some(g) = p.grids[i].take() {
                    r.warps[i].set_grid(g); // [dropsync]
                }
            }
            if let Some(o) = p.output.take() {
                if let Some(mut old) = output.take() {
                    old.blackout(&with_parked(&universe_ids, &parked));
                }
                parked.clear(); // the new output never had them
                output = o;
                output_error = None;
                output_name = output.as_ref().map(|o| o.name()).unwrap_or_default();
            }
        }
        for c in cmds.drain(..) {
            r.command(c, now);
        }
        for ps in replace.drain(..) {
            for i in 0..DECKS {
                let Some(d) = r.decks[i].as_mut() else { continue };
                if d.show.compiled.show.meta.track_id == ps.compiled.show.meta.track_id {
                    let old = std::mem::replace(&mut d.show, ps.clone());
                    r.theme.retire(old); // [perf] freed off the render thread
                }
            }
            r.theme.retire(ps); // the queue's reference (kept by the decks it went to)
        }
        let input = source.read();
        while let Some((i, show, gen)) = source.take_show() {
            if i < DECKS {
                r.decks[i] = show.map(|mut s| {
                    crate::energy::boost::lift_legacy(&mut s);
                    DeckShow { show: Arc::new(PreparedShow::new(s, &r.venue)), gen: Some(gen) }
                });
            }
        }
        r.render(&input, now, &settings);
        if let Some(o) = output.as_mut() {
            output_error = if parked.is_empty() {
                o.send(&r.universes).err()
            } else {
                sent.clear();
                sent.extend_from_slice(&r.universes);
                sent.extend_from_slice(&parked);
                o.send(&sent).err()
            };
        }
        let dt = t0.elapsed().as_secs_f32() * 1e6;
        render_us = if render_us == 0.0 { dt } else { render_us * 0.95 + dt * 0.05 };
        fps_n += 1;
        if fps_t0.elapsed() >= Duration::from_secs(1) {
            fps = fps_n as f32 / fps_t0.elapsed().as_secs_f32();
            fps_n = 0;
            fps_t0 = Instant::now();
        }
        // [perf] publish unless the UI is reading right now (then it gets the next frame)
        if let Some(mut p) = try_lock(&published) {
            if !r.theme.retired.is_empty() && p.retired.len() + r.theme.retired.len() <= p.retired.capacity() {
                // [perf] shows the renderer let go are freed on the UI side (`take_retired`), not here
                p.retired.append(&mut r.theme.retired);
            }
            p.looks.clear();
            p.looks.extend_from_slice(&r.looks);
            p.motion.clear();
            if r.motion.iter().any(|m| !m.is_none()) {
                p.motion.extend_from_slice(&r.motion);
            }
            // [pixels]
            if r.px.map.has_pixels() {
                let Published { cells, .. } = &mut *p;
                r.px.cells_into(&r.venue, &r.looks, cells);
            } else {
                p.cells.clear();
            }
            if r.px.live.is_empty() {
                p.px_status.clear();
            } else {
                p.px_status = r.px.live.status();
            }
            p.universes.clear();
            p.universes.extend_from_slice(&r.universes);
            let st = &mut p.status;
            st.running = true;
            st.fps = fps;
            st.frames += 1;
            st.deck_light = r.deck_light;
            st.weights = r.weights;
            st.mix = r.mix;
            st.positions = r.positions;
            for i in 0..DECKS {
                st.show_ids[i].clear();
                if let Some(ds) = &r.decks[i] {
                    st.show_ids[i].push_str(&ds.show.compiled.show.meta.track_id);
                }
            }
            if st.output != output_name {
                st.output.clone_from(&output_name);
            }
            if st.output_error != output_error {
                st.output_error.clone_from(&output_error);
            }
            st.render_us = render_us;
            st.settings.clone_from(&settings);
            r.live.status_into(&mut st.live, now);
            r.energy.status_into(&mut st.energy); // [energy]
            r.theme.status_into(&mut st.theme); // [colorsets]
            st.flash = r.flash.status();
            if let Some(h) = surface.as_mut() {
                h.feedback(st);
                last_status.clone_from(st);
            }
            if let Some(h) = hook2.as_ref().or_else(|| hook.get()) {
                h(st, &r.venue, &r.looks, &r.motion); // [zerocopy] the lock-free region
            }
        }
        seq.fetch_add(1, Ordering::Relaxed);
    }
    // off: leave the rig dark, then close the output (drop)
    if let Some(mut o) = output.take() {
        o.blackout(&with_parked(&universe_ids, &parked));
    }
    published.lock().unwrap().status.running = false;
}
