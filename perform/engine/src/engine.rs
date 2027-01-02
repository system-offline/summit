//! The public engine: owns the audio output (cpal or a null clock), the worker threads, the
//! controller map and MIDI I/O. Everything here is off the audio thread.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::command::Command;
use crate::core::{CoreHandle, Msg};
// Controllers agent: the data-driven controller runner (controller/) replaces midi::Mapper.
use crate::controller::units::Unit;
use crate::controller::Runner as Mapper;
use crate::output::{output_thread, OutputShared, OutputTestEvent};
use crate::state::*;
use crate::track::{Track, WAVEFORM_BINS_PER_SECOND};

/// All lights are sent again this long after a controller is plugged in: some ignore what arrives
/// while they start (an owner measured about a second on a DDJ-FLX10), and only changes follow.
pub const RELIGHT_AFTER: [Duration; 2] = [Duration::from_millis(1500), Duration::from_millis(3000)];

#[derive(Clone, Debug, PartialEq)]
pub enum OutputDevice {
    /// The system default output (CoreAudio on the Mac, AAudio on Android).
    Default,
    /// No device: a thread renders at real-time pace and discards the audio.
    Null,
    /// [sw-bugs] Tests: fake devices behind the real output thread; no hardware is opened.
    Fake(Arc<crate::output_fake::FakeRig>),
}

#[derive(Clone, Debug)]
pub struct OutputConfig {
    pub device: OutputDevice,
    /// Null output rate (the device's own rate is used otherwise).
    pub sample_rate: Option<u32>,
    /// Requested device buffer, frames. Falls back to the device default if refused.
    pub buffer_frames: Option<u32>,
    /// Look for a DJControl port and keep reconnecting to it (Mac; no-op without the `midi` feature).
    pub midi_autoconnect: bool,
}

impl Default for OutputConfig {
    fn default() -> Self {
        OutputConfig { device: OutputDevice::Default, sample_rate: None, buffer_frames: Some(crate::buffer::DEFAULT_FRAMES), midi_autoconnect: true }
    }
}

impl OutputConfig {
    pub fn null(sample_rate: u32) -> Self {
        OutputConfig {
            device: OutputDevice::Null,
            sample_rate: Some(sample_rate),
            buffer_frames: Some(256),
            midi_autoconnect: false,
        }
    }
}

/// Waveform summary of a loaded track.
pub struct Waveform {
    pub bins_per_second: u32,
    /// 3 bytes per bin: low, mid, high peak.
    pub data: Vec<u8>,
}

impl Waveform {
    /// Contract bytes: u32 LE bins/second, then 3 × u8 per bin.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(4 + self.data.len());
        v.extend_from_slice(&self.bins_per_second.to_le_bytes());
        v.extend_from_slice(&self.data);
        v
    }
}

#[derive(Default)]
struct DeckMeta {
    path: Option<String>,
    status: &'static str,
    error: Option<String>,
    gen: u64,
    track: Option<Arc<Track>>,
    load_ms: Option<f64>,
    /// Title/artist/artwork/key from the app (`set_track_info`), for the AZ screens and key sync.
    info: Option<Arc<crate::xdjaz_map::TrackInfo>>,
    /// [sync] The track's static/dynamic grids (`set_grids`), for this load.
    grids: Option<Arc<crate::grid::GridSet>>,
    /// [memory] The stems attached to this load (kept in RAM with the track).
    stems: Option<Arc<crate::stems::StemSet>>,
    /// Cancel flag for an in-flight decode; flipped when superseded by a newer load.
    cancel: Option<Arc<AtomicBool>>,
}


use crate::frame_pub::MetaLite;

type MetaArr = [DeckMeta; crate::command::DECKS];

/// [perf] Deck metadata: writers serialise on the mutex as before; every guard publishes the
/// frame-relevant part to a seqlock when it drops, so `Engine::frame` never takes the mutex.
struct MetaCell {
    m: Mutex<MetaArr>,
    lite: Arc<crate::frame_pub::FramePub>,
}

struct MetaGuard<'a> {
    g: std::sync::MutexGuard<'a, MetaArr>,
    lite: &'a crate::seqlock::SeqLock<[MetaLite; crate::command::DECKS]>,
}

impl MetaCell {
    fn new(v: MetaArr, lite: Arc<crate::frame_pub::FramePub>) -> MetaCell {
        let c = MetaCell { m: Mutex::new(v), lite };
        drop(c.lock());
        c
    }
    fn lock(&self) -> std::sync::LockResult<MetaGuard<'_>> {
        match self.m.lock() {
            Ok(g) => Ok(MetaGuard { g, lite: &self.lite.meta }),
            Err(p) => Err(std::sync::PoisonError::new(MetaGuard { g: p.into_inner(), lite: &self.lite.meta })),
        }
    }
    fn read_lite(&self) -> [MetaLite; crate::command::DECKS] {
        self.lite.meta.read()
    }
}

impl std::ops::Deref for MetaGuard<'_> {
    type Target = MetaArr;
    fn deref(&self) -> &MetaArr {
        &self.g
    }
}
impl std::ops::DerefMut for MetaGuard<'_> {
    fn deref_mut(&mut self) -> &mut MetaArr {
        &mut self.g
    }
}
impl Drop for MetaGuard<'_> {
    fn drop(&mut self) {
        // Single writer: we hold the mutex.
        self.lite.write(std::array::from_fn(|i| {
            let m = &self.g[i];
            MetaLite {
                status: DeckStatus::from_name(m.status),
                gen: m.gen,
                load_ms: m.load_ms.unwrap_or(f64::NAN),
                duration: m.track.as_ref().map(|t| t.duration()).unwrap_or(0.0),
            }
        }));
    }
}

pub(crate) struct Inner {
    sr: u32,
    core: Mutex<CoreHandle>,
    /// [perf] Lock-free copy of the audio thread's snapshot (frame reads, MIDI mapping).
    snap: Arc<crate::seqlock::SeqLock<crate::state::Snapshot>>,
    meta: MetaCell,
    /// [units] The controllers. `main` = unit 0, always there and also first in `units`.
    pub(crate) main: Arc<Unit>,
    pub(crate) units: std::sync::RwLock<Vec<Arc<Unit>>>,
    pub(crate) output: Arc<OutputShared>,
    pub(crate) stop: AtomicBool,
    pub(crate) az: Arc<crate::xdjaz_map::AzShared>,
    gen: AtomicU64,
    /// [akdecks] Bumped whenever what the Controllers screen shows may have changed (MIDI in, map / binding /
    /// learn edits, connection, port list). Published in the shared region (`PESharedData.ctl_gen`): the app
    /// reads the controller state only when it moves, no periodic JSON.
    pub(crate) ctl_gen: Arc<AtomicU64>,
    /// MIDI comes from outside (Android/Kotlin): LED bytes are queued for `take_midi_out`.
    external_midi: AtomicBool,
    midi_out_queue: Mutex<Vec<u8>>,
    /// [units] Ends the port scan's wait (a controller was added or switched on, the engine is closing).
    pub(crate) scan_wake: crate::wake::Waker,
    /// [ctlview] Known controllers and the user's settings per unit.
    pub(crate) known: Mutex<crate::controller::known::Units>,
    /// [perf] Ends the housekeeping thread's wait (the engine is closing).
    hk_wake: crate::wake::Waker,
    /// [memory] Ends the wait of the thread that keeps the decks' audio in RAM: something was loaded.
    ram_wake: crate::wake::Waker,
    wired: Mutex<crate::resident::Wired>,
    health_log: Mutex<Option<crate::health::HealthLog>>,
    /// [fidelity] Source analysis per deck, for the load generation it was sent for.
    fid_src: Mutex<[Option<(u64, crate::fidelity::SourceFacts)>; crate::command::DECKS]>,
    sampler: Mutex<Vec<SampleMeta>>, // [sampler] one per slot
    sampler_gen: AtomicU64,
    /// Bound concurrent track decodes so rapid multi-deck loads cannot stack multi-GiB PCM buffers.
    decode_slots: Arc<(Mutex<usize>, std::sync::Condvar)>,
}

const MAX_CONCURRENT_DECODES: usize = 4;

struct DecodeSlotGuard {
    slots: Arc<(Mutex<usize>, std::sync::Condvar)>,
}

impl Drop for DecodeSlotGuard {
    fn drop(&mut self) {
        let (lock, cv) = &*self.slots;
        let mut active = lock.lock().unwrap_or_else(|e| e.into_inner());
        *active = active.saturating_sub(1);
        cv.notify_all();
    }
}

fn acquire_decode_slot(
    slots: &Arc<(Mutex<usize>, std::sync::Condvar)>,
    cancel: &AtomicBool,
) -> Option<DecodeSlotGuard> {
    let (lock, cv) = &**slots;
    let mut active = lock.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        if *active < MAX_CONCURRENT_DECODES {
            *active += 1;
            return Some(DecodeSlotGuard { slots: slots.clone() });
        }
        let (guard, _) = cv
            .wait_timeout(active, Duration::from_millis(25))
            .unwrap_or_else(|e| e.into_inner());
        active = guard;
    }
}

/// [sampler] What is in a slot, for the app.
#[derive(Clone, Default, serde::Serialize)]
pub struct SampleMeta {
    pub status: &'static str,
    pub path: Option<String>,
    pub error: Option<String>,
    pub seconds: f64,
    /// The loop's length: beats (0 = its own tempo) and seconds.
    pub beats: f64,
    pub loop_seconds: f64,
    pub peaks: Vec<f32>,
    #[serde(skip)]
    bytes: usize,
    #[serde(skip)]
    gen: u64,
    /// Set by hand while the sound was still loading: counts over what the load was asked for.
    #[serde(skip)]
    mode: Option<crate::sampler::SampleMode>,
    #[serde(skip)]
    level: Option<f64>,
}

/// [sampler] How to fill a slot.
#[derive(Clone, Debug, Default)]
pub struct SampleSpec {
    pub bpm: Option<f64>,
    pub beats: Option<f64>,
    pub mode: crate::sampler::SampleMode,
    pub level: f64,
}

pub struct Engine {
    pub(crate) inner: Arc<Inner>,
    threads: Vec<JoinHandle<()>>,
    /// The output thread.
    out: Option<JoinHandle<()>>,
    /// Controller thread started later (virtual XDJ-AZ).
    extra: Mutex<Vec<JoinHandle<()>>>,
    cfg: OutputConfig,
}

impl Inner {
    pub(crate) fn snapshot(&self) -> crate::state::Snapshot {
        self.snap.read() // [perf] no lock: never waits on loads, commands or garbage
    }

    /// Commands from a controller (XDJ-AZ thread).
    /// [perf] Controller commands from an event at host time `t` (seconds): applied at its sample.
    pub(crate) fn controller_commands_at(&self, cmds: Vec<Command>, t: f64) {
        if cmds.is_empty() {
            return;
        }
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        for c in cmds {
            let _ = core.command_at(c, t);
        }
    }

    pub(crate) fn controller_commands(&self, cmds: Vec<Command>) {
        if cmds.is_empty() {
            return;
        }
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        for c in cmds {
            let _ = core.command(c);
        }
    }

    /// Instant double: `deck` gets `from`'s track (no decode), position, play state, tempo, cues
    /// and loop, in the same audio block. Refused while `deck` is playing or `from` is empty.
    pub(crate) fn instant_double(&self, deck: u8, from: u8) -> Result<(), String> {
        let n = crate::command::DECKS;
        if deck as usize >= n || from as usize >= n || deck == from {
            return Err(format!("instant double needs two different decks 0..{}", n - 1));
        }
        if self.snapshot().decks[deck as usize].playing {
            return Err(format!("deck {} is playing", deck + 1));
        }
        let gen = self.gen.fetch_add(1, Ordering::SeqCst) + 1;
        let track = {
            let mut meta = self.meta.lock().unwrap_or_else(|e| e.into_inner());
            let src = &meta[from as usize];
            let Some(t) = src.track.clone().filter(|_| src.status == "ready") else {
                return Err(format!("deck {} has no track", from + 1));
            };
            let copy = DeckMeta {
                path: src.path.clone(),
                status: "ready",
                error: None,
                gen,
                track: Some(t.clone()),
                load_ms: Some(0.0),
                info: src.info.clone(),
                grids: src.grids.clone(),
                stems: src.stems.clone(),
                cancel: None,
            };
            let old = std::mem::replace(&mut meta[deck as usize], copy);
            if let Some(prev_cancel) = old.cancel.as_ref() {
                prev_cancel.store(true, Ordering::Relaxed);
            }
            drop(meta);
            drop(old); // [perf] a replaced track is freed outside the lock (frame reads never wait on it)
            t
        };
        self.core.lock().unwrap_or_else(|e| e.into_inner()).send(Msg::Double { deck, from, track, gen })?;
        // It brings its own tempo: every slider waits until it passes it.
        self.tell_units(&[format!("deck.pitch/{deck}")], None);
        Ok(())
    }

    /// What a display needs for deck `d`: load generation, status, decoded track, app info.
    pub(crate) fn deck_display(
        &self,
        d: usize,
    ) -> (u64, &'static str, Option<Arc<Track>>, Option<Arc<crate::xdjaz_map::TrackInfo>>) {
        let meta = self.meta.lock().unwrap_or_else(|e| e.into_inner());
        let m = &meta[d];
        (m.gen, m.status, m.track.clone(), m.info.clone())
    }

    /// [sync] The grids the app set for deck `d`'s current load (displays).
    pub(crate) fn deck_grids(&self, d: usize) -> Option<Arc<crate::grid::GridSet>> {
        self.meta.lock().unwrap_or_else(|e| e.into_inner())[d].grids.clone()
    }

    /// Raw MIDI from any source → mapped commands → audio thread.
    pub(crate) fn midi_in(&self, bytes: &[u8]) {
        self.midi_in_at(bytes, host_seconds(host_ticks()));
    }

    /// [perf] Raw MIDI that arrived at host time `t` (seconds): its commands are applied at the
    /// matching sample of the audio block (constant one-buffer latency, no buffer-edge jitter).
    pub(crate) fn midi_in_at(&self, bytes: &[u8], t: f64) {
        self.unit_midi_in(&self.main, bytes, t);
    }

    /// The Controllers screen's state may have changed (see `ctl_gen`).
    pub(crate) fn ctl_changed(&self) {
        self.ctl_gen.fetch_add(1, Ordering::Release);
    }

    fn command(&self, c: Command) -> Result<(), String> {
        c.validate()?;
        for u in self.units.read().unwrap_or_else(|e| e.into_inner()).iter() {
            u.runner().note_external(&c);
        }
        {
            let mut az = self.az.mapper.lock().unwrap_or_else(|e| e.into_inner());
            crate::controller::Runner::takeover_keys(&c).iter().for_each(|k| az.note_other(k));
        }
        if let Command::SamplerMode { slot, .. } | Command::SamplerLevel { slot, .. } = c {
            // (Sent under the lock, as in `sampler_put`: a sound that just finished loading can't undo it.)
            let mut all = self.sampler.lock().unwrap_or_else(|e| e.into_inner());
            let m = &mut all[slot as usize];
            match c {
                Command::SamplerMode { mode, .. } => m.mode = Some(mode),
                Command::SamplerLevel { value, .. } => m.level = Some(value),
                _ => {}
            }
            return self.core.lock().unwrap_or_else(|e| e.into_inner()).command_now(c);
        }
        let r = self.core.lock().unwrap_or_else(|e| e.into_inner()).command_now(c);
        if let Command::Eject { deck } = c {
            let mut meta = self.meta.lock().unwrap_or_else(|e| e.into_inner());
            let m = &mut meta[deck as usize];
            let old = std::mem::replace(m, DeckMeta { status: "empty", gen: self.gen.fetch_add(1, Ordering::SeqCst) + 1, ..Default::default() });
            if let Some(prev_cancel) = old.cancel.as_ref() {
                prev_cancel.store(true, Ordering::Relaxed);
            }
            drop(meta);
            drop(old); // [perf] freed outside the lock
        }
        r
    }

    /// [sampler]
    fn sampler_meta(&self, i: usize, m: SampleMeta) {
        self.sampler.lock().unwrap_or_else(|e| e.into_inner())[i] = m;
        self.sampler_gen.fetch_add(1, Ordering::Release);
    }

    fn sampler_put(&self, i: usize, gen: u64, path: String, r: Result<crate::sampler::SampleAudio, String>, spec: &SampleSpec) {
        let mut all = self.sampler.lock().unwrap_or_else(|e| e.into_inner());
        if all[i].gen != gen {
            return; // another sound came in meanwhile
        }
        let (mode, level) = (all[i].mode.unwrap_or(spec.mode), all[i].level.unwrap_or(spec.level));
        let used: usize = all.iter().enumerate().filter(|(k, _)| *k != i).map(|(_, m)| m.bytes).sum();
        let r = r.and_then(|a| if used + a.bytes() > crate::sampler::MAX_BYTES { Err("the sampler is full: empty a slot with a long sound".into()) } else { Ok(a) });
        let audio = match r {
            Ok(a) => {
                let sr = a.sample_rate as f64;
                all[i] = SampleMeta {
                    status: "ready",
                    path: Some(path),
                    error: None,
                    seconds: a.frames as f64 / sr,
                    beats: a.beats,
                    loop_seconds: a.loop_frames as f64 / sr,
                    peaks: a.peaks(48),
                    bytes: a.bytes(),
                    gen,
                    ..Default::default()
                };
                let a = Arc::new(a);
                crate::sampler::keep(&a);
                Some(a)
            }
            Err(e) => {
                all[i] = SampleMeta { status: "error", path: Some(path), error: Some(e), gen, ..Default::default() };
                None
            }
        };
        // (Sent under the lock, so a later load or clear can't overtake it.)
        let _ = self.core.lock().unwrap_or_else(|e| e.into_inner()).send(Msg::Sample { slot: i as u8, audio, mode, level });
        drop(all);
        self.sampler_gen.fetch_add(1, Ordering::Release);
    }

    /// [ctlview] Unit `u` is about to be connected at `port`: the user's settings for that controller.
    #[cfg_attr(not(all(feature = "midi", not(target_os = "android"))), allow(dead_code))]
    pub(crate) fn unit_connects(&self, u: &crate::controller::units::Unit, port: &str) {
        let prefs = self.known.lock().unwrap_or_else(|e| e.into_inner()).prefs(port);
        u.runner().leave_levels = prefs.leave_levels;
        *u.mapped.lock().unwrap_or_else(|e| e.into_inner()) = Some(port.to_string());
    }

    /// [ctlview] What to connect now: the port the user chose if it is there, else the first known unit.
    #[cfg_attr(not(all(feature = "midi", not(target_os = "android"))), allow(dead_code))]
    pub(crate) fn next_unit(&self, ports: &[String], picked: Option<String>, connected: &[String]) -> Option<(String, Option<crate::controller::ControllerMap>)> {
        let mut u = self.known.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = picked.filter(|p| !connected.contains(p)) {
            // Its map may be one the user is editing: kept while it is this port's.
            let same = self.main.mapped.lock().unwrap_or_else(|e| e.into_inner()).as_deref() == Some(p.as_str());
            let m = if same { None } else { u.map_for(&p) };
            return Some((p, m));
        }
        u.candidates(ports, connected).into_iter().find(|(_, m)| !crate::controller::known::is_box(m)).map(|(p, m)| (p, Some(m)))
    }

    /// LED bytes that changed since the last call.
    fn led_updates(&self) -> Vec<u8> {
        self.unit_leds(&self.main)
    }
}

impl Engine {
    pub fn new(config: OutputConfig) -> Result<Engine, String> {
        let (tx, rx) = mpsc::channel::<Result<(CoreHandle, u32), String>>();
        let output = Arc::new(OutputShared::default());
        // [audioout] The saved device pick applies to the first open (no extra open on the default).
        if let Some(p) = crate::output::take_initial_pick() {
            *output.pick.lock().unwrap_or_else(|e| e.into_inner()) = p;
            output.pick_rate.store(crate::output::take_initial_pick_rate(), std::sync::atomic::Ordering::SeqCst);
        }
        let out_shared = output.clone();
        let cfg = config.clone();
        let out_thread = std::thread::Builder::new()
            .name("perform-output".into())
            .spawn(move || output_thread(cfg, tx, out_shared))
            .map_err(|e| e.to_string())?;
        // (A device that doesn't answer doesn't hold this up: see `output::PATIENCE`.)
        let (handle, sr) = match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(r) => r?,
            Err(_) => {
                output.stop.store(true, Ordering::SeqCst); // whatever it still opens never plays
                output.wake_thread();
                return Err("audio output did not start".into());
            }
        };

        let snap = handle.snap_shared.clone();
        let frame_pub = handle.frame_pub.clone();
        let mut runner = Mapper::new();
        runner.live = true; // [ctlview]
        let main = Arc::new(Unit::new(0, "", runner, false, config.midi_autoconnect));
        let inner = Arc::new(Inner {
            sr,
            core: Mutex::new(handle),
            snap,
            meta: MetaCell::new(std::array::from_fn(|_| DeckMeta { status: "empty", ..Default::default() }), frame_pub.clone()),
            units: std::sync::RwLock::new(vec![main.clone()]),
            main,
            known: Default::default(),
            output: output.clone(),
            stop: AtomicBool::new(false),
            gen: AtomicU64::new(0),
            ctl_gen: Arc::new(AtomicU64::new(1)),
            external_midi: AtomicBool::new(false),
            midi_out_queue: Mutex::new(Vec::new()),
            scan_wake: Default::default(),
            az: Arc::new(crate::xdjaz_map::AzShared::new(config.midi_autoconnect)),
            hk_wake: Default::default(),
            ram_wake: Default::default(),
            wired: Default::default(),
            health_log: Default::default(),
            fid_src: Mutex::new(Default::default()),
            sampler: Mutex::new((0..crate::sampler::SLOTS).map(|_| SampleMeta { status: "empty", ..Default::default() }).collect()),
            sampler_gen: AtomicU64::new(1),
            decode_slots: Arc::new((Mutex::new(0), std::sync::Condvar::new())),
        });

        let hk_inner = inner.clone();
        let hk = std::thread::Builder::new()
            .name("perform-housekeeping".into())
            .spawn(move || housekeeping(hk_inner))
            .map_err(|e| e.to_string())?;

        #[allow(unused_mut)]
        let mut threads = vec![hk];
        #[cfg(all(feature = "midi", not(target_os = "android")))]
        {
            crate::midi_io::ensure_coremidi_runloop();
            let scan_inner = inner.clone();
            threads.push(
                std::thread::Builder::new().name("perform-ports".into()).spawn(move || port_scan(scan_inner)).map_err(|e| e.to_string())?,
            );
        }
        let ram_inner = inner.clone();
        // [memory] Without this thread everything works as before, only unprotected against swapping.
        threads.extend(std::thread::Builder::new().name("perform-resident".into()).spawn(move || keep_resident(ram_inner)).ok());
        #[cfg(all(feature = "xdjaz", target_os = "macos"))]
        if config.midi_autoconnect {
            let az_inner = inner.clone();
            threads.push(
                std::thread::Builder::new()
                    .name("perform-xdjaz".into())
                    .spawn(move || crate::xdjaz::run(az_inner, crate::xdjaz::Source::Hardware))
                    .map_err(|e| e.to_string())?,
            );
        }
        Ok(Engine { inner, threads, out: Some(out_thread), extra: Mutex::new(Vec::new()), cfg: config })
    }

    pub fn sample_rate(&self) -> u32 {
        self.inner.sr
    }

    /// Decode `path` on a worker thread and load it into `deck` (0 or 1). State shows `loading`.
    pub fn load(&self, deck: u8, path: &str, bpm: Option<f64>) -> Result<(), String> {
        self.load_with_gen(deck, path, bpm).map(|_| ())
    }

    /// [perf] Start the output if it is stopped (nothing loaded).
    pub fn wake_output(&self) {
        self.inner.output.poke();
    }

    /// `load`, returning the load generation (`Frame::load_gen`) this load will show when done.
    pub fn load_with_gen(&self, deck: u8, path: &str, bpm: Option<f64>) -> Result<u64, String> {
        self.load_levelled(deck, path, bpm, 0.0)
    }

    /// `load_with_gen` with the track's automatic gain in dB (`limiter::auto_gain_db`), applied from
    /// its first frame.
    pub fn load_levelled(&self, deck: u8, path: &str, bpm: Option<f64>, gain_db: f64) -> Result<u64, String> {
        self.load_levelled_over(deck, path, bpm, gain_db, 0.0)
    }

    /// `load_levelled`, with the extra boost a dynamic track gets while the master limiter is on
    /// (`limiter::auto_gain_over_db`).
    pub fn load_levelled_over(&self, deck: u8, path: &str, bpm: Option<f64>, gain_db: f64, over_db: f64) -> Result<u64, String> {
        self.load_levelled_opts(deck, path, bpm, gain_db, over_db, false)
    }

    /// `load_levelled_over`, optionally skipping `estimate_beat_offset` when an authoritative grid is ready.
    pub fn load_levelled_opts(&self, deck: u8, path: &str, bpm: Option<f64>, gain_db: f64, over_db: f64, has_grid: bool) -> Result<u64, String> {
        if deck as usize >= crate::command::DECKS {
            return Err(format!("deck must be 0..3, got {deck}"));
        }
        let gen = self.inner.gen.fetch_add(1, Ordering::SeqCst) + 1;
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut meta = self.inner.meta.lock().unwrap_or_else(|e| e.into_inner());
            let old = std::mem::replace(&mut meta[deck as usize], DeckMeta {
                path: Some(path.to_string()),
                status: "loading",
                error: None,
                gen,
                track: None,
                load_ms: None,
                info: None,
                grids: None,
                stems: None,
                cancel: Some(cancel.clone()),
            });
            if let Some(prev_cancel) = old.cancel.as_ref() {
                prev_cancel.store(true, Ordering::Relaxed);
                self.inner.decode_slots.1.notify_all();
            }
            // From now on the deck's old track isn't there for anyone: PLAY on a controller started it, unseen, until
            // the new one landed. (Under `meta`, so it can't come after this load's own end.)
            let _ = self.inner.core.lock().unwrap_or_else(|e| e.into_inner()).send(Msg::Loading { deck });
            drop(meta);
            drop(old); // [perf] the previous track is freed outside the lock
        }
        self.inner.output.poke(); // [perf] a stopped device is running again before the decode is done
        let inner = self.inner.clone();
        let path = PathBuf::from(path);
        std::thread::Builder::new()
            .name("perform-decode".into())
            .spawn(move || {
                let Some(_slot) = acquire_decode_slot(&inner.decode_slots, &cancel) else {
                    return; // superseded before decode began
                };
                let t0 = Instant::now();
                let res = crate::track::load_track_opts(&path, inner.sr, bpm, has_grid, Some(&cancel));
                let ms = t0.elapsed().as_secs_f64() * 1000.0;
                let mut meta = inner.meta.lock().unwrap_or_else(|e| e.into_inner());
                let m = &mut meta[deck as usize];
                if m.gen != gen {
                    return; // superseded by a newer load
                }
                match res {
                    Ok(mut t) => {
                        t.gain_db = gain_db;
                        t.gain_over_db = over_db;
                        let t = Arc::new(t);
                        m.track = Some(t.clone());
                        m.status = "ready";
                        m.load_ms = Some(ms);
                        inner.ram_wake.notify();
                        let key = m.info.as_ref().map(|i| i.key).unwrap_or(-1);
                        let grids = m.grids.clone();
                        // Send while holding `meta` so a concurrent `set_grids` can't overtake
                        // the load on the queue (lock order: meta, then core).
                        let mut core = inner.core.lock().unwrap_or_else(|e| e.into_inner());
                        let _ = core.send(Msg::Load { deck, track: t, gen });
                        if let Some(grids) = grids {
                            let _ = core.send(Msg::Grids { deck, gen, grids });
                        }
                        drop(meta);
                        if key >= 0 {
                            let _ = core.command(Command::Key { deck, key });
                        }
                    }
                    Err(e) => {
                        m.status = "error";
                        m.error = Some(e);
                        m.load_ms = Some(ms);
                        let _ = inner.core.lock().unwrap_or_else(|e| e.into_inner()).send(Msg::LoadFailed { deck });
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(gen)
    }

    /// Load an already-built track (tests, generated audio).
    pub fn load_track(&self, deck: u8, track: Track, label: &str) -> Result<(), String> {
        if deck as usize >= crate::command::DECKS {
            return Err("deck must be 0..3".into());
        }
        let gen = self.inner.gen.fetch_add(1, Ordering::SeqCst) + 1;
        let t = Arc::new(track);
        {
            let mut meta = self.inner.meta.lock().unwrap_or_else(|e| e.into_inner());
            let old = std::mem::replace(&mut meta[deck as usize], DeckMeta {
                path: Some(label.to_string()),
                status: "ready",
                error: None,
                gen,
                track: Some(t.clone()),
                load_ms: Some(0.0),
                info: None,
                grids: None,
                stems: None,
                cancel: None,
            });
            if let Some(prev_cancel) = old.cancel.as_ref() {
                prev_cancel.store(true, Ordering::Relaxed);
            }
            drop(meta);
            drop(old); // [perf] freed outside the lock
        }
        self.inner.ram_wake.notify();
        self.inner.core.lock().unwrap_or_else(|e| e.into_inner()).send(Msg::Load { deck, track: t, gen })
    }

    pub fn command(&self, c: Command) -> Result<(), String> {
        self.inner.command(c)
    }

    // [sampler] ----------------------------------------------------------------------------------
    /// Decode a file (read only) into a sampler slot, off the calling thread. What the slot has keeps playing until
    /// the new sound is ready; `sampler_slots` shows `loading`, then `ready` or `error`.
    pub fn sampler_load(&self, slot: u8, path: &str, spec: SampleSpec) -> Result<(), String> {
        let i = slot as usize;
        if i >= crate::sampler::SLOTS {
            return Err(format!("sampler slot must be 0..{}, got {slot}", crate::sampler::SLOTS - 1));
        }
        let gen = self.inner.gen.fetch_add(1, Ordering::SeqCst) + 1;
        self.inner.sampler_meta(i, SampleMeta { status: "loading", path: Some(path.into()), gen, ..Default::default() });
        let (inner, path) = (self.inner.clone(), path.to_string());
        std::thread::Builder::new()
            .name("perform-sample".into())
            .spawn(move || {
                // Two at a time: a full sampler doesn't take every core while the app starts.
                static GATE: [Mutex<()>; 2] = [Mutex::new(()), Mutex::new(())];
                let _turn = GATE[i % 2].lock().unwrap_or_else(|e| e.into_inner());
                if inner.sampler.lock().unwrap_or_else(|e| e.into_inner())[i].gen != gen {
                    return; // another sound came in meanwhile
                }
                let r = crate::sampler::SampleAudio::load(std::path::Path::new(&path), inner.sr, spec.bpm, spec.beats);
                inner.sampler_put(i, gen, path, r, &spec);
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn sampler_clear(&self, slot: u8) -> Result<(), String> {
        let i = slot as usize;
        if i >= crate::sampler::SLOTS {
            return Err(format!("sampler slot must be 0..{}, got {slot}", crate::sampler::SLOTS - 1));
        }
        self.inner.sampler_meta(i, SampleMeta { status: "empty", ..Default::default() });
        self.inner.core.lock().unwrap_or_else(|e| e.into_inner()).send(Msg::Sample { slot, audio: None, mode: Default::default(), level: 1.0 })
    }

    /// Cut the running loop of `deck` (the track as it is on the deck, with its automatic gain; no EQ, no effects) into
    /// a new file at `path` (never over another). Returns (beats, seconds).
    pub fn sampler_capture(&self, deck: u8, path: &std::path::Path) -> Result<(f64, f64), String> {
        let d = deck as usize;
        if d >= crate::command::DECKS {
            return Err(format!("deck must be 0..{}, got {deck}", crate::command::DECKS - 1));
        }
        let s = self.inner.snapshot().decks[d];
        let track = {
            let meta = self.inner.meta.lock().unwrap_or_else(|e| e.into_inner());
            meta[d].track.clone().filter(|_| meta[d].gen == s.gen && s.loaded)
        };
        let track = track.ok_or_else(|| format!("deck {} is empty", d + 1))?;
        if s.loop_start.is_nan() || s.loop_end.is_nan() {
            return Err(format!("no loop is running on deck {}", d + 1));
        }
        let sr = track.sample_rate;
        let f = |t: f64| (t * sr as f64).round().max(0.0) as usize;
        let (from, to) = (f(s.loop_start), f(s.loop_end));
        let gain = 10f64.powf((s.gain_db - s.trim_db) / 20.0) as f32;
        let v = crate::sampler::cut_loop(&track.samples, sr, from, to, gain);
        if v.len() < 2048 {
            return Err("this loop is too short to keep".into());
        }
        let secs = (v.len() / 2) as f64 / sr as f64;
        let bpm = if s.local_bpm > 0.0 { s.local_bpm } else { s.bpm };
        let beats = if s.loop_beats > 0.0 { s.loop_beats } else if bpm > 0.0 { secs * bpm / 60.0 } else { 0.0 };
        crate::sampler::write_wav(path, &v, sr).map_err(|e| format!("could not save the loop: {e}"))?;
        Ok((beats, secs))
    }

    /// Every slot, for the app. `sampler_gen` moves when it changes.
    pub fn sampler_slots(&self) -> Vec<SampleMeta> {
        self.inner.sampler.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub fn sampler_gen(&self) -> u64 {
        self.inner.sampler_gen.load(Ordering::Acquire)
    }
    /// What plays now (lock-free).
    pub fn sampler_now(&self) -> crate::sampler::SamplerSnap {
        self.inner.snapshot().sampler
    }
    // [/sampler] ---------------------------------------------------------------------------------

    /// [sync] Beats of deck `deck`'s selected grid in [from, to) seconds: (seconds, 1-based place
    /// in the bar, low confidence). Empty without a grid. For waveform beat lines.
    pub fn grid_beats(&self, deck: u8, from: f64, to: f64) -> Vec<(f64, u8, bool)> {
        let d = (deck as usize).min(crate::command::DECKS - 1);
        let ds = self.inner.snapshot().decks[d];
        let meta = self.inner.meta.lock().unwrap_or_else(|e| e.into_inner());
        let m = &meta[d];
        if ds.gen != m.gen || !ds.loaded || !(to > from) || to - from > 3600.0 {
            return Vec::new();
        }
        let mode = if ds.grid_mode == 1 { crate::grid::GridMode::Dynamic } else { crate::grid::GridMode::Static };
        let g = m.grids.as_ref().and_then(|s| s.get(mode)).or(m.track.as_ref().and_then(|t| t.grid.as_ref()));
        g.map(|g| g.beats_between(from, to)).unwrap_or_default()
    }

    /// [sync] The static and dynamic grids of the track loaded with `gen` (JSON `GridsSpec`,
    /// perform/engine/src/grid.rs): `{"static": {bpm, first_beat, beats_per_bar, markers,
    /// confidence, source}, "dynamic": {…}, "mode": "static"|"dynamic"}`. Call any time after
    /// `load_with_gen` (also while it is still decoding); replaces the estimated grid.
    pub fn set_grids(&self, deck: u8, gen: u64, json: &str) -> Result<(), String> {
        if deck as usize >= crate::command::DECKS {
            return Err(format!("deck must be 0..3, got {deck}"));
        }
        let set = Arc::new(crate::grid::GridSet::from_json(json, self.inner.sr)?);
        let mut meta = self.inner.meta.lock().unwrap_or_else(|e| e.into_inner());
        let m = &mut meta[deck as usize];
        if m.gen != gen {
            return Err("deck has another track now".into());
        }
        m.grids = Some(set.clone());
        if m.status == "ready" {
            self.inner.core.lock().unwrap_or_else(|e| e.into_inner()).send(Msg::Grids { deck, gen, grids: set })?;
        }
        Ok(())
    }

    /// Title, artist, album, key and artwork of the track on `deck` (from Summit's library), for
    /// the XDJ-AZ screens and key sync. Call after `load`; it applies to the current load only.
    pub fn set_track_info(&self, deck: u8, info: crate::xdjaz_map::TrackInfo) -> Result<(), String> {
        if deck as usize >= crate::command::DECKS {
            return Err(format!("deck must be 0..3, got {deck}"));
        }
        if !(-1..=23).contains(&info.key) {
            return Err(format!("key must be -1..23, got {}", info.key));
        }
        let key = info.key;
        let ready = {
            let mut meta = self.inner.meta.lock().unwrap_or_else(|e| e.into_inner());
            meta[deck as usize].info = Some(Arc::new(info));
            meta[deck as usize].status == "ready"
        };
        if ready {
            self.inner.core.lock().unwrap_or_else(|e| e.into_inner()).command(Command::Key { deck, key })?;
        }
        Ok(())
    }

    /// [zerocopy] Whether `take_controller_events` has anything (no allocation; a busy lock counts as "maybe").
    pub fn controller_events_pending(&self) -> bool {
        self.inner.az.has_events()
            || self.inner.units.read().unwrap_or_else(|e| e.into_inner()).iter().any(|u| u.mapper.try_lock().map(|m| m.has_events()).unwrap_or(true))
    }

    /// Controller requests the app handles (LOAD, browse, next track, instant double): drains
    /// the queue. Poll with the display frame.
    pub fn take_controller_events(&self) -> Vec<crate::xdjaz_map::CtlEvent> {
        let mut ev = self.inner.az.take_events();
        for u in self.inner.units() {
            // [ctlview] The screen shows the main controller's pad modes, not those of a box beside it.
            let main = u.id == 0;
            ev.extend(u.runner().take_events().into_iter().filter(|e| main || !matches!(e, crate::xdjaz_map::CtlEvent::PadMode { .. })));
        }
        ev
    }

    /// Instant double (rekordbox INSTANT DOUBLES): `deck` plays `from`'s track from the same
    /// position, tempo, cues and loop, at once (the decoded audio is shared, nothing is decoded).
    pub fn instant_double(&self, deck: u8, from: u8) -> Result<(), String> {
        self.inner.instant_double(deck, from)
    }

    /// Look for an XDJ-AZ (and hold its session) or release it.
    pub fn set_xdjaz_enabled(&self, on: bool) {
        self.inner.az.enabled.store(on, Ordering::SeqCst);
    }

    /// Switch audio to the AZ automatically while it is the controller (default on).
    pub fn set_xdjaz_auto_audio(&self, on: bool) {
        self.inner.az.auto_audio.store(on, Ordering::SeqCst);
    }

    /// Hide BPM values on the XDJ-AZ hardware display (`0x21`, `DataId::BpmText`, and browser).
    pub fn set_xdjaz_practice_mode(&self, on: bool) {
        self.inner.az.practice_mode.store(on, Ordering::SeqCst);
    }

    /// Update the browser list, detail panel, and artwork shown on the XDJ-AZ 10.1" display.
    pub fn set_xdjaz_browser(&self, browser: crate::xdjaz_map::AzBrowser) {
        let mut slot = self.inner.az.browser.lock().unwrap_or_else(|e| e.into_inner());
        slot.0 = slot.0.wrapping_add(1).max(1);
        slot.1 = Some(browser);
    }

    /// Drive a virtual XDJ-AZ (tests, development without the unit) with the same thread the
    /// hardware uses. Returns the inlet for its "MIDI from the unit". Only for engines created without MIDI autoconnect (no hardware AZ thread).
    #[cfg(all(feature = "xdjaz", not(target_os = "android")))]
    pub fn start_virtual_xdjaz(&self, sim: perform_xdjaz::sim::SimHandle) -> Result<crate::xdjaz::MidiInlet, String> {
        let mut extra = self.extra.lock().unwrap_or_else(|e| e.into_inner());
        if !extra.is_empty() || (cfg!(target_os = "macos") && self.cfg.midi_autoconnect) {
            return Err("an XDJ-AZ thread is already running".into());
        }
        let q = crate::xdjaz::MidiInlet(Arc::downgrade(&self.inner));
        self.inner.az.enabled.store(true, Ordering::SeqCst);
        let inner = self.inner.clone();
        let src = crate::xdjaz::Source::Virtual { sim };
        extra.push(
            std::thread::Builder::new()
                .name("perform-xdjaz-virtual".into())
                .spawn(move || crate::xdjaz::run(inner, src))
                .map_err(|e| e.to_string())?,
        );
        Ok(q)
    }

    pub fn xdjaz_state(&self) -> crate::xdjaz_map::AzState {
        self.xdjaz_state_filtered(true)
    }

    /// Return XDJ-AZ state, optionally zeroing fast-moving telemetry fields (`state_hz`,
    /// `state_jitter_ms`, `recent`) so UI `JSONGate` hits 100% when the telemetry drawer is closed.
    pub fn xdjaz_state_filtered(&self, include_telemetry: bool) -> crate::xdjaz_map::AzState {
        let mut st = self.inner.az.state();
        if !include_telemetry {
            st.state_hz = 0.0;
            st.state_jitter_ms = 0.0;
            st.recent.clear();
        }
        st
    }

    /// Slim 4 Hz status payload without cloning FX state, XDJ-AZ state, or deck paths.
    pub fn slim_status_json(&self, recent: bool) -> serde_json::Value {
        let snap = self.inner.snapshot();
        let meta = self.inner.meta.lock().unwrap_or_else(|e| e.into_inner());
        let decks: Vec<_> = (0..crate::command::DECKS)
            .map(|i| {
                let s = &snap.decks[i];
                let m = &meta[i];
                let mut status = m.status;
                if status == "ready" && s.gen != m.gen {
                    status = "loading";
                }
                let live = s.gen == m.gen && s.loaded;
                let mem: Vec<f64> = if live { s.memory.iter().copied().filter(|x| !x.is_nan()).collect() } else { Vec::new() };
                let xf = ["a", "thru", "b"][(s.xf_assign as usize).min(2)];
                serde_json::json!({
                    "status": status,
                    "error": m.error,
                    "memory_cues": mem,
                    "crossfader_assign": xf,
                })
            })
            .collect();
        drop(meta);
        let (connected, port) = self.midi_connection();
        let mapper = self.inner.main.runner();
        let midi = MidiState {
            connected,
            port,
            shift: mapper.shift,
            vinyl: mapper.vinyl,
            recent: if recent { mapper.log.iter().cloned().collect() } else { Vec::new() },
        };
        drop(mapper);
        let o = self.inner.output.info.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let output = OutputState {
            device: o.device,
            buffer_frames: o.buffer_frames,
            device_sample_rate: o.device_sample_rate,
            resampling: o.resampling,
            switches: o.switches,
            last_event: o.last_event,
            error: o.error,
            buffer_note: o.buffer_note,
            uid: o.uid,
            fallback: o.fallback,
            master_pair: o.master_pair,
            phones_pair: o.phones_pair,
            channels: o.channels,
            load: 0.0,
            load_max: 0.0,
        };
        serde_json::json!({
            "sample_rate": self.inner.sr,
            "output": output,
            "midi": midi,
            "decks": decks,
        })
    }

    /// Output route: the default device's headphone mix, or external-mixer mode.
    pub fn set_output_route(&self, r: crate::output::Route) {
        self.inner.output.set_route(r)
    }

    /// [audioout] The output device (CoreAudio UID or name; None = system default) and layout
    /// (stereo headphone mix, or master + phones on their own pairs). Reopens the stream; the
    /// decks carry on. Never blocks the caller (the output thread does the work).
    pub fn set_output_pick(&self, p: crate::output::OutputPick) {
        self.inner.output.set_pick(p)
    }

    /// [r35] Device buffer, frames (0 = Summit's default). The stream reopens if that changes it.
    pub fn set_output_buffer(&self, frames: u32) {
        if self.inner.output.buffer.pick(frames, self.cfg.buffer_frames) && self.cfg.device != OutputDevice::Null {
            self.inner.output.request_reopen("audio buffer changed");
        }
    }

    pub fn output_pick(&self) -> crate::output::OutputPick {
        self.inner.output.pick()
    }

    /// [perf] The device is stopped because nothing is loaded; any command, load or recording starts it.
    pub fn output_suspended(&self) -> bool {
        self.inner.output.suspended()
    }

    pub fn output_route(&self) -> crate::output::Route {
        self.inner.output.route.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    // [rec] Recording & Reliability hooks (crate::record, crate::health) ------------------------
    /// The master/cue recording tap (see `record::RecordHub`).
    pub fn record_tap(&self) -> Arc<crate::record::TapShared> {
        self.inner.core.lock().unwrap_or_else(|e| e.into_inner()).rec.clone()
    }

    /// [memory] How much of the decks' audio is wired down in RAM.
    pub fn wired(&self) -> crate::resident::Wired {
        *self.inner.wired.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// [health] Write a line to this local file for every dropout, overrun, silent buffer and device loss (None: don't).
    pub fn set_health_log(&self, path: Option<PathBuf>) {
        *self.inner.health_log.lock().unwrap_or_else(|e| e.into_inner()) = path.map(crate::health::HealthLog::new);
    }

    /// Audio dropout counters and the output watchdog's loss/recovery events.
    pub fn health(&self) -> Arc<crate::health::Health> {
        self.inner.output.health.clone()
    }
    // [/rec] ----------------------------------------------------------------------------------

    pub fn command_json(&self, json: &str) -> Result<(), String> {
        self.inner.command(Command::from_json(json)?)
    }

    /// Raw MIDI bytes from outside (Android forwards BLE MIDI here). Marks MIDI as external, so
    /// LED feedback is queued for `take_midi_out`.
    pub fn midi_in(&self, bytes: &[u8]) {
        self.inner.external_midi.store(true, Ordering::SeqCst);
        self.inner.midi_in(bytes);
    }

    /// [perf] Like `midi_in`, with the event's host time in seconds (CoreMIDI's `MIDITimeStamp`
    /// through `host_seconds`, or `CACurrentMediaTime()` at arrival).
    pub fn midi_in_at(&self, bytes: &[u8], host_s: f64) {
        self.inner.external_midi.store(true, Ordering::SeqCst);
        self.inner.midi_in_at(bytes, host_s);
    }

    /// External controller connected/disconnected (Android). On connect, queues `B0 7F 7F` and a
    /// full LED refresh; on disconnect, `B0 7F 00`.
    pub fn midi_external_connected(&self, connected: bool) {
        self.inner.external_midi.store(connected, Ordering::SeqCst);
        self.inner.ctl_changed();
        let mut q = self.inner.midi_out_queue.lock().unwrap_or_else(|e| e.into_inner());
        if connected {
            self.inner.unit_back(&self.inner.main);
            let hello = self.inner.main.runner().hello(); // Controllers agent: the map's hello
            q.extend_from_slice(&hello);
        } else {
            q.clear();
            drop(q);
            self.inner.unit_gone(&self.inner.main);
        }
    }

    /// MIDI bytes to send to an externally owned controller (LED feedback). Drains the queue.
    pub fn take_midi_out(&self) -> Vec<u8> {
        if self.inner.external_midi.load(Ordering::SeqCst) {
            let leds = self.inner.led_updates();
            let mut q = self.inner.midi_out_queue.lock().unwrap_or_else(|e| e.into_inner());
            q.extend_from_slice(&leds);
            std::mem::take(&mut *q)
        } else {
            std::mem::take(&mut *self.inner.midi_out_queue.lock().unwrap_or_else(|e| e.into_inner()))
        }
    }

    pub fn midi_ports(&self) -> Vec<String> {
        #[cfg(all(feature = "midi", not(target_os = "android")))]
        {
            crate::midi_io::list_ports()
        }
        #[cfg(not(all(feature = "midi", not(target_os = "android"))))]
        {
            Vec::new()
        }
    }

    /// Connect to a MIDI port (None = first port whose name contains "DJControl"), and keep
    /// reconnecting when it comes back.
    pub fn connect_midi(&self, name: Option<&str>) -> Result<(), String> {
        #[cfg(all(feature = "midi", not(target_os = "android")))]
        {
            let weak = Arc::downgrade(&self.inner);
            let u = &self.inner.main;
            // [units] The box beside it can become the main controller: its own unit goes.
            if let Some(o) = self.inner.units().iter().find(|o| o.id != 0 && Some(o.port.as_str()) == name) {
                self.unit_remove(o.id)?;
            }
            u.on.store(true, Ordering::SeqCst);
            let r = {
                let mut m = u.midi.lock().unwrap_or_else(|e| e.into_inner());
                m.set_target(name);
                m.try_connect(weak, u)
            };
            self.inner.ctl_changed();
            r
        }
        #[cfg(not(all(feature = "midi", not(target_os = "android"))))]
        {
            let _ = name;
            Err("MIDI ports are not handled by the engine on this platform".into())
        }
    }

    pub fn waveform(&self, deck: u8) -> Waveform {
        let meta = self.inner.meta.lock().unwrap_or_else(|e| e.into_inner());
        let data = meta
            .get(deck as usize)
            .and_then(|m| m.track.as_ref())
            .map(|t| t.waveform.clone())
            .unwrap_or_default();
        Waveform { bins_per_second: WAVEFORM_BINS_PER_SECOND, data }
    }

    /// Per-display-frame state: the audio snapshot resolved like `state()` (decks that are not
    /// live read as empty), without allocation or JSON. Never waits on the audio thread; it takes
    /// two short engine mutexes that other threads only hold for microseconds.
    pub fn frame(&self) -> Frame {
        // [perf] both reads lock-free
        crate::frame_pub::resolve(self.inner.snapshot(), &self.inner.meta.read_lite(), self.inner.sr)
    }

    /// The signal in each deck's channel now, before its fader (peak; the master last).
    pub fn channel_levels(&self) -> [f32; crate::meter::METERS] {
        self.inner.snapshot().meters.level
    }

    /// Lock-free-friendly deck path/ready snapshot for the recorder writer (never touches CoreMIDI locks).
    pub fn deck_paths_and_ready(&self) -> [(Option<String>, bool); crate::command::DECKS] {
        let snap = self.inner.snapshot();
        let meta = self.inner.meta.lock().unwrap_or_else(|e| e.into_inner());
        std::array::from_fn(|i| {
            let s = &snap.decks[i];
            let m = &meta[i];
            let ready = m.status == "ready" && s.gen == m.gen && s.loaded;
            (m.path.clone(), ready)
        })
    }

    pub fn state(&self) -> State {
        let snap = self.inner.snapshot();
        let meta = self.inner.meta.lock().unwrap_or_else(|e| e.into_inner());
        let deck = |i: usize| -> DeckState {
            let s = &snap.decks[i];
            let m = &meta[i];
            let mut status = m.status;
            if status == "ready" && s.gen != m.gen {
                status = "loading"; // decoded, not yet swapped in by the audio thread
            }
            let live = s.gen == m.gen && s.loaded;
            let bpm = if live && s.bpm > 0.0 { Some(s.bpm) } else { None };
            let opt = |x: f64| if x.is_nan() { None } else { Some(x) };
            DeckState {
                path: m.path.clone(),
                status,
                error: m.error.clone(),
                damaged: m.track.as_ref().map(|t| t.damaged).filter(|s| *s > 0.0),
                duration: if live { s.duration } else { m.track.as_ref().map(|t| t.duration()).unwrap_or(0.0) },
                position: if live { s.position } else { 0.0 },
                playing: live && s.playing,
                bpm,
                rate: s.rate,
                effective_bpm: bpm.map(|b| b * s.rate),
                keylock: s.keylock,
                pitch_range: s.pitch_range,
                volume: s.volume,
                eq: EqState { low: s.eq[0], mid: s.eq[1], high: s.eq[2] },
                filter: s.filter,
                pfl: s.pfl,
                cue_point: if live { s.cue_point } else { 0.0 },
                hotcues: if live { s.hotcues.map(opt) } else { [None; 8] },
                loop_: if live && !s.loop_start.is_nan() {
                    Some(LoopState { start: s.loop_start, end: s.loop_end, beats: s.loop_beats })
                } else {
                    None
                },
                beat_offset: if live { s.beat_offset } else { 0.0 },
                pitch: s.pitch,
                synced: s.synced,
                scratching: s.scratch,
                load_ms: m.load_ms,
                speed: if live { s.speed } else { 0.0 },
                reverse: s.reverse,
                vinyl: s.vinyl,
                master: live && s.master,
                key_sync: s.key_sync,
                key: s.key,
                key_shift: s.key_shift,
                quantize: s.quantize,
                slip: s.slip,
                slip_position: if live { opt(s.slip_position) } else { None },
                memory_cues: if live { s.memory.iter().copied().filter(|m| !m.is_nan()).collect() } else { Vec::new() },
                crossfader_assign: ["a", "thru", "b"][(s.xf_assign as usize).min(2)],
                grid_mode: if s.grid_mode == 1 { "dynamic" } else { "static" },
                grid_dynamic: live && s.has_dynamic,
                beat: if live { opt(s.beat) } else { None },
                beat_in_bar: if live { s.beat_in_bar } else { 0 },
                local_bpm: if live && s.local_bpm > 0.0 { Some(s.local_bpm) } else { None },
                grid_confidence: if live { s.grid_confidence } else { 0.0 },
                grid_unsure: live && s.grid_unsure,
                sync_error_ms: if live { opt(s.sync_error_ms) } else { None },
                active_loop: live && s.active_loop,
                loop_adjust: if live { s.loop_adjust } else { 0 },
            }
        };
        let decks: Vec<DeckState> = (0..crate::command::DECKS).map(deck).collect();
        drop(meta);
        // [r35] Before the mapper's lock: connecting a controller holds `midi` for tens of ms and then wants the mapper.
        let (connected, port) = self.midi_connection();
        let mapper = self.inner.main.runner();
        let midi = MidiState {
            connected,
            port,
            shift: mapper.shift,
            vinyl: mapper.vinyl,
            recent: mapper.log.iter().cloned().collect(),
        };
        drop(mapper);
        let o = self.inner.output.info.lock().unwrap_or_else(|e| e.into_inner()).clone();
        State {
            sample_rate: self.inner.sr,
            decks,
            crossfader: snap.crossfader,
            master_volume: snap.master_volume,
            headphone_volume: snap.headphone_volume,
            cue_mix: snap.cue_mix,
            headphone_mode: if snap.split { "split" } else { "blend" },
            master_cue: snap.master_cue,
            levels: Levels { master: snap.master_level, cue: snap.cue_level },
            midi,
            output: OutputState {
                device: o.device,
                buffer_frames: o.buffer_frames,
                device_sample_rate: o.device_sample_rate,
                resampling: o.resampling,
                switches: o.switches,
                last_event: o.last_event,
                error: o.error,
                buffer_note: o.buffer_note,
                uid: o.uid,
                fallback: o.fallback,
                master_pair: o.master_pair,
                phones_pair: o.phones_pair,
                channels: o.channels,
                load: snap.load,
                load_max: snap.load_max,
            },
            seq: snap.seq,
            time: snap.time,
            master: if snap.master >= 0 { Some(snap.master as u8) } else { None },
            xdjaz: self.inner.az.state(),
            fx: crate::fx::FxState::from_snap(&snap.fx, &snap.colour, &snap.build),
        }
    }

    /// Exercise the output recovery paths without hardware (tests, the dev harness).
    #[doc(hidden)]
    pub fn output_test_event(&self, e: OutputTestEvent) {
        self.inner.output.test_event(e)
    }

    pub fn state_json(&self) -> String {
        serde_json::to_string(&self.state()).unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"))
    }

    pub(crate) fn midi_connection(&self) -> (bool, Option<String>) {
        let c = self.inner.main.connection();
        if c.0 {
            return c;
        }
        if self.inner.external_midi.load(Ordering::SeqCst) {
            return (true, Some("external".into()));
        }
        (false, None)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        #[cfg(all(feature = "midi", not(target_os = "android")))]
        {
            for u in self.inner.units() {
                let conns = u.midi.lock().unwrap_or_else(|e| e.into_inner()).shutdown();
                drop(conns);
            }
        }
        self.inner.stop.store(true, Ordering::SeqCst);
        self.inner.output.stop.store(true, Ordering::SeqCst);
        self.inner.output.wake_thread();
        self.inner.hk_wake.notify();
        self.inner.scan_wake.notify();
        self.inner.ram_wake.notify();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        for t in self.extra.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
            let _ = t.join();
        }
        // A driver that doesn't answer must not hold up whoever lets the engine go: the stream is silent already
        // (`Seat::live`), and that thread ends when the driver does answer.
        if let Some(t) = self.out.take() {
            let t0 = Instant::now();
            while !t.is_finished() && t0.elapsed() < CLOSE_PATIENCE {
                std::thread::sleep(Duration::from_millis(1));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}

/// How long letting an engine go waits for its device to close.
const CLOSE_PATIENCE: Duration = Duration::from_millis(1500);

/// [memory] How long whole tracks stay wired after the last play or load (ADR-0014: 60 s).
const RESIDENT_SESSION: Duration = Duration::from_secs(60);

/// [memory] Keeps the decks' audio in RAM (crate::resident): 10 looks a second while something is loaded, asleep otherwise.
fn keep_resident(inner: Arc<Inner>) {
    use crate::resident::{DeckAudio, Keeper};
    type On = (u64, Arc<Track>, Option<Arc<crate::stems::StemSet>>);
    crate::health::raise_thread_qos(); // a jump's audio must be there before the jump, also on a busy Mac
    let mut keeper = Keeper::default();
    // What each deck has, and what it still plays while the next track is decoded.
    let mut on: [[Option<On>; 2]; crate::command::DECKS] = Default::default();
    let mut session: Option<Instant> = None;
    while !inner.stop.load(Ordering::SeqCst) {
        let snap = inner.snapshot();
        let mut dropped = Vec::new();
        {
            let meta = inner.meta.lock().unwrap_or_else(|e| e.into_inner());
            for (d, [cur, old]) in on.iter_mut().enumerate() {
                let (m, s) = (&meta[d], &snap.decks[d]);
                if cur.as_ref().is_some_and(|c| c.0 != m.gen) {
                    dropped.push(std::mem::replace(old, cur.take()));
                }
                if old.as_ref().is_some_and(|o| o.0 != s.gen || !s.loaded) {
                    dropped.push(old.take());
                }
                if let Some(t) = &m.track {
                    if cur.is_none() {
                        session = Some(Instant::now());
                    }
                    dropped.push(cur.replace((m.gen, t.clone(), m.stems.clone())));
                }
            }
        }
        if snap.decks.iter().any(|d| d.playing) {
            session = Some(Instant::now());
        }
        let mut decks = Vec::new();
        for (d, slots) in on.iter().enumerate() {
            for (gen, t, st) in slots.iter().flatten() {
                // Not swapped in yet: it will start at its beginning.
                let s = if *gen == snap.decks[d].gen { snap.decks[d] } else { crate::state::DeckSnap { cue_point: 0.0, ..Default::default() } };
                decks.push(DeckAudio::new(t.clone(), st.clone(), &s));
            }
        }
        let more = keeper.tick(&decks, session.is_some_and(|t| t.elapsed() < RESIDENT_SESSION));
        *inner.wired.lock().unwrap_or_else(|e| e.into_inner()) = keeper.wired();
        let idle = decks.is_empty();
        drop(decks);
        drop(dropped); // possibly the last reference: freed here, unwired
        inner.ram_wake.wait(if more { Duration::from_millis(5) } else if idle { Duration::from_secs(60) } else { Duration::from_millis(100) });
    }
}

fn housekeeping(inner: Arc<Inner>) {
    while !inner.stop.load(Ordering::SeqCst) {
        // [perf] Take the finished tracks under the lock, free them (possibly hundreds of MB)
        // after it: frame reads lock the core handle too and must never wait on a free.
        let (g, sent) = {
            let mut core = inner.core.lock().unwrap_or_else(|e| e.into_inner());
            (core.take_garbage(), core.flush())
        };
        drop(g);
        crate::stems::sweep_keep(); // stems: free sets no deck holds any more
        crate::sampler::sweep_keep();
        // [health] What went wrong with the sound goes to the log from here, never from the audio thread.
        if let Some(log) = inner.health_log.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            log.poll(&inner.output.health, || {
                let i = inner.output.info.lock().unwrap_or_else(|e| e.into_inner());
                let snap = inner.snapshot();
                let mut decks = [crate::health::DeckDiagSnap::default(); crate::command::DECKS];
                for (d, ds) in decks.iter_mut().enumerate() {
                    let s = &snap.decks[d];
                    *ds = crate::health::DeckDiagSnap {
                        loaded: s.loaded,
                        playing: s.playing,
                        at_cue: s.at_cue,
                        scratch: s.scratch,
                        stutter_count: s.stutter_count,
                    };
                }
                crate::health::LogContext {
                    decks_playing: snap.decks.iter().filter(|d| d.playing).count(),
                    buffer_frames: i.buffer_frames,
                    rate: i.device_sample_rate,
                    engine_rate: inner.sr,
                    device: i.device.clone(),
                    decks,
                }
            });
        }
        #[allow(unused_mut, unused_assignments)]
        let mut leds = false;
        #[cfg(all(feature = "midi", not(target_os = "android")))]
        {
            // [units] Each unit's lights. One that is being connected (its lock is taken) waits for the next round
            // instead of holding up the others'.
            for u in inner.units() {
                let Ok(has_out) = u.midi.try_lock().map(|m| m.has_output()) else { continue };
                leds |= has_out;
                if has_out {
                    u.relight_when_due();
                    let bytes = inner.unit_leds(&u);
                    if !bytes.is_empty() {
                        u.midi.lock().unwrap_or_else(|e| e.into_inner()).send(&bytes);
                    }
                }
            }
        }
        // [perf] 15 ms while a controller's LEDs follow the decks, else only garbage and hot-plugs.
        inner.hk_wake.wait(Duration::from_millis(if !sent { 5 } else if leds { 15 } else { 100 }));
    }
}

/// [units] Plugging in and out, once a second, on a thread of its own: opening a port takes CoreMIDI tens of ms, and
/// neither the other units' lights nor anything else waits for it.
#[cfg(all(feature = "midi", not(target_os = "android")))]
fn port_scan(inner: Arc<Inner>) {
    crate::midi_io::ensure_coremidi_runloop();
    let mut last_ports: Vec<String> = Vec::new();
    let mut sources = crate::midi_io::sources();
    let mut went: Vec<String> = Vec::new();
    let mut last_setup_gen: Option<u64> = None;
    let mut last_dead_check = Instant::now();
    let mut last_fallback_scan = Instant::now();
    let mut need_scan = true;
    while !inner.stop.load(Ordering::SeqCst) {
        let gen = crate::midi_io::setup_gen();
        let listeners_ok = crate::midi_io::midi_listeners_ok();
        let fallback_due = !listeners_ok && last_fallback_scan.elapsed() >= Duration::from_secs(1);
        if !need_scan && last_setup_gen == Some(gen) && !fallback_due {
            if last_dead_check.elapsed() >= Duration::from_secs(2) {
                last_dead_check = Instant::now();
                let any_dead = inner.units().iter().any(|u| u.midi.try_lock().is_ok_and(|m| m.is_dead()));
                if any_dead {
                    need_scan = true;
                    continue;
                }
            }
            let woken = inner.scan_wake.wait(Duration::from_millis(250));
            if woken || crate::midi_io::setup_gen() != gen {
                need_scan = true;
            }
            continue;
        }
        last_setup_gen = Some(gen);
        last_dead_check = Instant::now();
        last_fallback_scan = Instant::now();
        need_scan = false;
        // Only recreate a CoreMIDI client when setup_gen advances or explicitly woken (ADR-0014).
        let ports = crate::midi_io::list_ports();
        let mut changed = ports != last_ports;
        for u in inner.units().iter().filter(|u| u.virt.is_none() && u.on.load(Ordering::SeqCst)) {
            // A port belongs to one unit (the main one finds its own by a part of the name).
            let taken: Vec<String> = inner.units().iter().filter(|o| o.id != u.id).filter_map(|o| if o.id == 0 { o.connection().1 } else { Some(o.port.clone()) }).collect();
            let (dropped, free, there, picked) = {
                let mut m = u.midi.lock().unwrap_or_else(|e| e.into_inner());
                let dropped = m.check_alive(&ports, &went);
                (dropped, !m.connected() && m.auto(), ports.iter().any(|p| m.matches(p) && !taken.contains(p)), m.picked_in(&ports))
            };
            let lost = dropped.any();
            drop(dropped); // close vanished connections outside the lock
            if lost {
                inner.unit_gone(u);
            }
            // [ctlview] The main unit takes the known controller that is plugged in, with its own map.
            let known = u.id == 0 && inner.known.lock().unwrap_or_else(|e| e.into_inner()).ready;
            let mut connected = false;
            if free && known {
                if let Some((port, map)) = inner.next_unit(&ports, picked, &taken) {
                    if let Some(m) = map {
                        // The map goes in first: connecting sends its hello bytes.
                        inner.unit_gone(u);
                        u.runner().set_map(m);
                    }
                    let mut m = u.midi.lock().unwrap_or_else(|e| e.into_inner());
                    if m.picked_in(&ports).as_deref() != Some(port.as_str()) {
                        m.aim(&port);
                    }
                    connected = m.try_connect(Arc::downgrade(&inner), u).is_ok();
                }
            } else if free && there {
                connected = u.midi.lock().unwrap_or_else(|e| e.into_inner()).try_connect(Arc::downgrade(&inner), u).is_ok();
            }
            changed |= lost || connected;
        }
        // [units] With the main one there, every other known controller goes beside it; a box does at any time.
        {
            let main = inner.main.port_now().is_some();
            let have: Vec<String> = inner.units().iter().filter_map(|u| u.port_now()).collect();
            let more = inner.known.lock().unwrap_or_else(|e| e.into_inner()).candidates(&ports, &have);
            for (port, map) in more.into_iter().filter(|(_, m)| main || crate::controller::known::is_box(m)) {
                let _ = inner.unit_add(&port, map, false); // connected in the next round, at once
            }
        }
        // [akdecks] the Controllers screen follows plug / unplug through ctl_gen
        if changed {
            last_ports = ports;
            inner.ctl_changed();
        }
        // Wait for CoreMIDI setup_gen change or explicit wake; zero steady-state polling on macOS (ADR-0014).
        went.clear();
        #[cfg(target_os = "macos")]
        {
            let woken = inner.scan_wake.wait(Duration::from_millis(250));
            if woken || crate::midi_io::setup_gen() != last_setup_gen.unwrap_or(0) {
                let now = crate::midi_io::sources();
                went.extend(crate::midi_io::went(&sources, &now));
                sources = now;
                need_scan = true;
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            for _ in 0..10 {
                let woken = inner.scan_wake.wait(Duration::from_millis(100));
                let now = crate::midi_io::sources();
                went.extend(crate::midi_io::went(&sources, &now));
                sources = now;
                if woken || !went.is_empty() {
                    need_scan = true;
                    break;
                }
            }
            need_scan = true;
        }
    }
}

// ------------------------------------------------------------------ stems (engine/src/stems.rs)

impl Engine {
    /// The deck's load: (path, status "empty|loading|ready|error", load generation).
    pub fn deck_load_info(&self, deck: u8) -> (Option<String>, &'static str, u64) {
        let meta = self.inner.meta.lock().unwrap_or_else(|e| e.into_inner());
        let m = &meta[(deck as usize).min(crate::command::DECKS - 1)];
        (m.path.clone(), m.status, m.gen)
    }

    /// Attach separated stems to the track loaded with `gen` (from `deck_load_info`, once its
    /// status is ready). Err if the deck has moved on to another load.
    pub fn attach_stems(&self, deck: u8, gen: u64, set: Arc<crate::stems::StemSet>) -> Result<(), String> {
        if deck as usize >= crate::command::DECKS {
            return Err(format!("deck must be 0..3, got {deck}"));
        }
        let (_, status, g) = self.deck_load_info(deck);
        if g != gen || status != "ready" {
            return Err("deck has another track now".into());
        }
        crate::stems::keep(&set);
        {
            let mut meta = self.inner.meta.lock().unwrap_or_else(|e| e.into_inner());
            let m = &mut meta[deck as usize];
            let old = if m.gen == gen { m.stems.replace(set.clone()) } else { None };
            drop(meta);
            drop(old);
        }
        self.inner.core.lock().unwrap_or_else(|e| e.into_inner()).send(Msg::Stems { deck, gen, set })
    }

    /// Stems state of a deck as of the last audio block.
    pub fn stems_snap(&self, deck: u8) -> crate::stems::StemsSnap {
        self.inner.snapshot().decks[(deck as usize).min(crate::command::DECKS - 1)].stems
    }

    /// [fx] Beat FX units and colour FX as the UI shows them (also in `state().fx`).
    pub fn fx_state(&self) -> crate::fx::FxState {
        let s = self.inner.snapshot();
        crate::fx::FxState::from_snap(&s.fx, &s.colour, &s.build)
    }
}

// ------------------------------------------------------------------ [fidelity] the fidelity ledger

impl Engine {
    /// The app's source analysis (`summit_analysis::fidelity::SourceFidelity` JSON) for deck `deck`'s
    /// load `gen`. Ignored by the ledger once the deck loads something else.
    pub fn set_source_fidelity(&self, deck: u8, gen: u64, json: &str) -> Result<(), String> {
        if deck as usize >= crate::command::DECKS {
            return Err("deck must be 0..3".into());
        }
        let f: crate::fidelity::SourceFacts = serde_json::from_str(json).map_err(|e| format!("source fidelity: {e}"))?;
        self.inner.fid_src.lock().unwrap_or_else(|e| e.into_inner())[deck as usize] = Some((gen, f));
        Ok(())
    }

    /// The ledger now: per deck and master, ranked (crate::fidelity). `rec`: what the recorder writes.
    pub fn fidelity(&self, rec: Option<crate::fidelity::RecFacts>) -> crate::fidelity::Ledger {
        let snap = self.inner.snapshot();
        let mut live = [false; crate::command::DECKS];
        let mut rates = [0u32; crate::command::DECKS];
        let mut gens = [0u64; crate::command::DECKS];
        {
            let meta = self.inner.meta.lock().unwrap_or_else(|e| e.into_inner());
            for d in 0..crate::command::DECKS {
                live[d] = meta[d].gen == snap.decks[d].gen && meta[d].status == "ready";
                rates[d] = meta[d].track.as_ref().map(|t| t.source_rate).unwrap_or(0);
                gens[d] = meta[d].gen;
            }
        }
        let src: [Option<crate::fidelity::SourceFacts>; crate::command::DECKS] = {
            let s = self.inner.fid_src.lock().unwrap_or_else(|e| e.into_inner());
            std::array::from_fn(|d| s[d].as_ref().filter(|(g, _)| *g == gens[d]).map(|(_, f)| f.clone()))
        };
        let dev = self.inner.output.info.lock().unwrap_or_else(|e| e.into_inner()).device_sample_rate;
        crate::fidelity::build(&snap, live, &src, rates, self.inner.sr, dev, rec)
    }
}


// ------------------------------------------------------------------ [zerocopy] resolved-frame publisher

impl Engine {
    /// [akdecks] The Controllers change counter (`Inner::ctl_gen`), for the shared region's publisher.
    pub fn controller_gen(&self) -> Arc<AtomicU64> {
        self.inner.ctl_gen.clone()
    }

    /// Install the audio thread's resolved-frame hook (once per engine; false if one is set).
    /// The hook runs on the audio thread after every snapshot: it must not allocate, lock or block.
    pub fn set_frame_hook(&self, h: crate::frame_pub::FrameHook) -> bool {
        self.inner.meta.lite.set_hook(h)
    }
}
