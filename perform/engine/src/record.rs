//! Mix recording (Recording & Reliability).
//!
//! - **Master** (Summit's own mixer): the audio thread copies the master bus and the cue bus,
//!   frame by frame, into a preallocated [`Tap`] buffer and pushes each block into a lock-free SPSC
//!   ring (rtrb) — no locks, no allocation, one atomic load per block when not recording. A writer
//!   thread drains the ring into the file(s). The tap sits after the master volume and before the
//!   headphone mix and soft clip: what the master output carries.
//! - **Input** (external-mixer mode, e.g. the XDJ-AZ's own master/record channels over USB): a
//!   CoreAudio input stream on the named device pushes the chosen channel pair into its own ring;
//!   the same writer drains it.
//!
//! Files: WAV (32-bit float = bit-exact with the engine, 24- or 16-bit PCM) or FLAC (16/24-bit,
//! lossless). The WAV header is rewritten every second and the tracklist sidecar every few seconds,
//! so a crash leaves a playable file and a tracklist ([`repair_dir`] finishes them on relaunch).
//! Long WAVs roll over to a new part before the 4 GB RIFF limit.
//!
//! Sidecars next to `<name>.<ext>`: `<name>.tracklist.json` ([`RecordingInfo`]), `<name>.cue`,
//! `<name>.txt`, and `<name> (cue).<ext>` when the cue bus is recorded.

pub mod fidelity_report; // [fidelity] worst moments + measured loudness / true peak of the recording
pub mod flac;
pub mod tracklist;

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rtrb::{Consumer, Producer, RingBuffer};
use serde::{Deserialize, Serialize};

use self::tracklist::{DeckSample, Entry, MixSample, TrackLabel, Tracklist};
use crate::core::MAX_BLOCK;

/// Channels per frame in the rings: master L, R, cue L, R.
pub const TAP_CH: usize = 4;
/// Ring length: seconds of audio the writer may fall behind before frames are dropped.
const RING_SECONDS: usize = 8;
/// WAV parts roll over below the RIFF 4 GB limit.
const WAV_PART_BYTES: u64 = 3_900_000_000;

// ------------------------------------------------------------------ audio-thread side

/// State shared between the audio thread's [`Tap`] and the recorder.
pub struct TapShared {
    armed: AtomicBool,
    consumer: Mutex<Option<Consumer<f32>>>,
    /// Engine frame of the first recorded frame (u64::MAX until the first armed block).
    start_frame: AtomicU64,
    /// Blocks the tap has seen (armed or not): the stop handshake waits for two more.
    blocks: AtomicU64,
    /// Frames lost because the ring was full (the writer stalled): should stay 0.
    overflow: AtomicU64,
    sample_rate: u32,
}

impl TapShared {
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
    pub fn armed(&self) -> bool {
        self.armed.load(Ordering::Acquire)
    }
}

/// Lives in the `Core` (audio thread). Real-time safe: preallocated, no locks.
pub struct Tap {
    prod: Producer<f32>,
    shared: Arc<TapShared>,
    buf: Box<[f32]>,
    live: bool,
    frames: u64,
}

impl Tap {
    pub fn new(sample_rate: u32) -> Tap {
        let (prod, cons) = RingBuffer::new(TAP_CH * sample_rate.max(8000) as usize * RING_SECONDS);
        let shared = Arc::new(TapShared {
            armed: AtomicBool::new(false),
            consumer: Mutex::new(Some(cons)),
            start_frame: AtomicU64::new(u64::MAX),
            blocks: AtomicU64::new(0),
            overflow: AtomicU64::new(0),
            sample_rate,
        });
        Tap { prod, shared, buf: vec![0.0; TAP_CH * MAX_BLOCK].into_boxed_slice(), live: false, frames: 0 }
    }

    pub fn shared(&self) -> Arc<TapShared> {
        self.shared.clone()
    }

    /// The writer wants frames.
    pub fn armed(&self) -> bool {
        self.shared.armed()
    }

    /// Start of a render block.
    #[inline]
    pub fn begin(&mut self) {
        self.live = self.shared.armed.load(Ordering::Acquire);
    }

    /// This block is being recorded.
    #[inline(always)]
    pub fn live(&self) -> bool {
        self.live
    }

    /// Frame `f` of the block: the master and cue buses.
    #[inline(always)]
    pub fn put(&mut self, f: usize, master: [f32; 2], cue: [f32; 2]) {
        if self.live {
            let b = &mut self.buf[TAP_CH * f..TAP_CH * f + TAP_CH];
            b[0] = master[0];
            b[1] = master[1];
            b[2] = cue[0];
            b[3] = cue[1];
        }
    }

    /// End of a block of `n` frames: hand it to the writer.
    #[inline]
    pub fn end(&mut self, n: usize) {
        if self.live {
            let _ = self.shared.start_frame.compare_exchange(u64::MAX, self.frames, Ordering::AcqRel, Ordering::Relaxed);
            match self.prod.write_chunk_uninit(TAP_CH * n) {
                Ok(chunk) => {
                    chunk.fill_from_iter(self.buf[..TAP_CH * n].iter().copied());
                }
                Err(_) => {
                    self.shared.overflow.fetch_add(n as u64, Ordering::Relaxed);
                }
            }
        }
        self.frames += n as u64;
        self.shared.blocks.fetch_add(1, Ordering::Release);
    }
}

// ------------------------------------------------------------------ options, results

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    /// 32-bit float WAV: bit-exact with the engine's mix.
    WavF32,
    #[default]
    Wav24,
    Wav16,
    Flac24,
    Flac16,
}

impl Format {
    pub fn ext(self) -> &'static str {
        match self {
            Format::Flac16 | Format::Flac24 => "flac",
            _ => "wav",
        }
    }
    fn bits(self) -> u32 {
        match self {
            Format::WavF32 => 32,
            Format::Wav24 | Format::Flac24 => 24,
            Format::Wav16 | Format::Flac16 => 16,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    /// Summit's master bus (and optionally its cue bus).
    #[default]
    Master,
    /// An input device's channel pair (external mixer: the XDJ-AZ's master/record channels).
    /// `device`: case-insensitive substring of the device name; `left`: first channel, 0-based.
    Input { device: String, left: usize },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecordOptions {
    pub dir: PathBuf,
    /// File name without extension; made unique in `dir`. Default "Summit set <unix time>".
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub format: Format,
    /// Also record the headphone cue bus to `<name> (cue).<ext>` (Master source only).
    #[serde(default)]
    pub cue: bool,
    #[serde(default)]
    pub source: Source,
}

/// What a recording is: written to `<name>.tracklist.json` (also while recording, with
/// `complete: false`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct RecordingInfo {
    pub path: String,
    #[serde(default)]
    pub parts: Vec<String>,
    #[serde(default)]
    pub cue_path: Option<String>,
    pub format: Format,
    pub sample_rate: u32,
    pub seconds: f64,
    /// Unix ms.
    pub started_at: i64,
    #[serde(default)]
    pub ended_at: Option<i64>,
    #[serde(default)]
    pub source: Source,
    pub tracks: Vec<Entry>,
    /// Frames lost to a stalled writer (should be 0).
    #[serde(default)]
    pub overflow_frames: u64,
    pub complete: bool,
    /// Finished by `repair_dir` after a crash.
    #[serde(default)]
    pub recovered: bool,
    #[serde(default)]
    pub error: Option<String>,
    /// [fidelity] Fidelity report: measured loudness / true peak / overs and the worst moments.
    #[serde(default)]
    pub fidelity: Option<fidelity_report::FidelityReport>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct RecordStatus {
    pub recording: bool,
    /// Stopping (draining the last audio, writing sidecars).
    pub stopping: bool,
    pub path: Option<String>,
    pub seconds: f64,
    /// Peak level [l, r] (0..1, ~300 ms decay) of what is being written.
    pub peak: [f32; 2],
    /// Peak since the recording started (clip check).
    pub max_peak: f32,
    pub bytes: u64,
    pub overflow_frames: u64,
    pub sample_rate: u32,
    pub format: Format,
    pub source: Source,
    pub error: Option<String>,
    pub tracks: Vec<Entry>,
    /// Input mode: the device actually opened.
    pub device: Option<String>,
    /// The last finished recording (until the next starts).
    pub last: Option<RecordingInfo>,
}

// ------------------------------------------------------------------ hub (one per engine)

/// Per-engine recording control: labels for the tracklist, the current recorder, the last result.
pub struct RecordHub {
    engine: Weak<crate::Engine>,
    tap: Arc<TapShared>,
    labels: Arc<Mutex<HashMap<String, TrackLabel>>>,
    current: Mutex<Option<Recorder>>,
    last: Mutex<Option<RecordingInfo>>,
}

impl RecordHub {
    pub fn new(engine: &Arc<crate::Engine>) -> RecordHub {
        RecordHub {
            engine: Arc::downgrade(engine),
            tap: engine.record_tap(),
            labels: Default::default(),
            current: Mutex::new(None),
            last: Mutex::new(None),
        }
    }

    /// What the tracklist calls the file at `path` (the app sets it when it loads a deck).
    pub fn label(&self, path: &str, label: TrackLabel) {
        self.labels.lock().unwrap_or_else(|e| e.into_inner()).insert(path.to_string(), label);
    }

    pub fn start(&self, opts: RecordOptions) -> Result<String, String> {
        let mut cur = self.current.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(r) = cur.as_ref() {
            if !r.finished() {
                return Err("already recording".into());
            }
        }
        if let Some(old) = cur.take() {
            if let Ok(info) = old.join() {
                *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(info);
            }
        }
        let rec = Recorder::start(self.tap.clone(), self.engine.clone(), self.labels.clone(), opts)?;
        if let Some(e) = self.engine.upgrade() {
            e.wake_output(); // [perf] a stopped output runs again now, not at its next look (250 ms)
        }
        let path = rec.status.lock().unwrap_or_else(|e| e.into_inner()).path.clone().unwrap_or_default();
        *cur = Some(rec);
        Ok(path)
    }

    /// Stop and wait for the files to be finished (≲ 0.3 s).
    pub fn stop(&self) -> Result<RecordingInfo, String> {
        let rec = self.current.lock().unwrap_or_else(|e| e.into_inner()).take().ok_or("not recording")?;
        let info = rec.stop()?;
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(info.clone());
        Ok(info)
    }

    pub fn status(&self) -> RecordStatus {
        let cur = self.current.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = match cur.as_ref() {
            Some(r) => r.status(),
            None => RecordStatus::default(),
        };
        if !s.recording {
            // (A recording that ended by itself is still `current`: it is the last one.)
            s.last = s.last.or_else(|| self.last.lock().unwrap_or_else(|e| e.into_inner()).clone());
        }
        s
    }
}

impl Drop for RecordHub {
    fn drop(&mut self) {
        if let Some(r) = self.current.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = r.stop();
        }
    }
}

// ------------------------------------------------------------------ recorder

struct Shared {
    stop: AtomicBool,
    done: AtomicBool,
    peak: [AtomicU32; 2],
}

pub struct Recorder {
    shared: Arc<Shared>,
    status: Arc<Mutex<RecordStatus>>,
    thread: Option<JoinHandle<RecordingInfo>>,
}

type Sampler = Box<dyn FnMut(f64) -> Option<MixSample> + Send>;

impl Recorder {
    /// Start recording. Files are created before this returns (errors come back here).
    pub fn start(
        tap: Arc<TapShared>,
        engine: Weak<crate::Engine>,
        labels: Arc<Mutex<HashMap<String, TrackLabel>>>,
        opts: RecordOptions,
    ) -> Result<Recorder, String> {
        fs::create_dir_all(&opts.dir).map_err(|e| format!("can't create {}: {e}", opts.dir.display()))?;
        let name = opts.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| format!("Summit set {}", now_ms() / 1000));
        let name = sanitize(&name);
        let ext = opts.format.ext();
        let base = unique(&opts.dir, &name, ext);
        let path = opts.dir.join(format!("{base}.{ext}"));
        let cue_path = (opts.cue && opts.source == Source::Master).then(|| opts.dir.join(format!("{base} (cue).{ext}")));

        // Source ring: the engine tap, or an input stream opened on the writer thread.
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(u32, Option<String>), String>>();
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            done: AtomicBool::new(false),
            peak: [AtomicU32::new(0), AtomicU32::new(0)],
        });
        let status = Arc::new(Mutex::new(RecordStatus {
            recording: true,
            path: Some(path.to_string_lossy().into_owned()),
            format: opts.format,
            source: opts.source.clone(),
            ..Default::default()
        }));
        let ctx = WriterCtx {
            tap: tap.clone(),
            engine,
            labels,
            opts: opts.clone(),
            path: path.clone(),
            cue_path: cue_path.clone(),
            shared: shared.clone(),
            status: status.clone(),
        };
        let thread = std::thread::Builder::new()
            .name("summit-recorder".into())
            .spawn(move || writer_thread(ctx, ready_tx))
            .map_err(|e| e.to_string())?;
        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok((sr, dev))) => {
                let mut s = status.lock().unwrap_or_else(|e| e.into_inner());
                s.sample_rate = sr;
                s.device = dev;
            }
            Ok(Err(e)) => {
                let _ = thread.join();
                return Err(e);
            }
            Err(_) => return Err("the recorder did not start".into()),
        }
        Ok(Recorder { shared, status, thread: Some(thread) })
    }

    pub fn finished(&self) -> bool {
        self.shared.done.load(Ordering::SeqCst)
    }

    pub fn status(&self) -> RecordStatus {
        let mut s = self.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
        s.peak = [
            f32::from_bits(self.shared.peak[0].load(Ordering::Relaxed)),
            f32::from_bits(self.shared.peak[1].load(Ordering::Relaxed)),
        ];
        s
    }

    pub fn stop(mut self) -> Result<RecordingInfo, String> {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.status.lock().unwrap_or_else(|e| e.into_inner()).stopping = true;
        let t = self.thread.take().ok_or("recorder already stopped")?;
        let info = t.join().map_err(|_| "recorder thread panicked".to_string())?;
        match &info.error {
            Some(e) if info.seconds == 0.0 => Err(e.clone()),
            _ => Ok(info),
        }
    }

    fn join(mut self) -> Result<RecordingInfo, String> {
        let t = self.thread.take().ok_or("no thread")?;
        t.join().map_err(|_| "recorder thread panicked".to_string())
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct WriterCtx {
    tap: Arc<TapShared>,
    engine: Weak<crate::Engine>,
    labels: Arc<Mutex<HashMap<String, TrackLabel>>>,
    opts: RecordOptions,
    path: PathBuf,
    cue_path: Option<PathBuf>,
    shared: Arc<Shared>,
    status: Arc<Mutex<RecordStatus>>,
}

/// The source ring and how to stop it cleanly.
enum Feed {
    Tap { cons: Consumer<f32> },
    #[allow(dead_code)]
    Input { cons: Consumer<f32>, stream: InputStream, overflow: Arc<AtomicU64>, lost: Arc<AtomicBool> },
}

fn writer_thread(ctx: WriterCtx, ready: std::sync::mpsc::Sender<Result<(u32, Option<String>), String>>) -> RecordingInfo {
    let started_at = now_ms();
    let mut info = RecordingInfo {
        path: ctx.path.to_string_lossy().into_owned(),
        parts: vec![],
        cue_path: ctx.cue_path.as_ref().map(|p| p.to_string_lossy().into_owned()),
        format: ctx.opts.format,
        started_at,
        source: ctx.opts.source.clone(),
        ..Default::default()
    };
    // open the source
    let (mut feed, sr, device) = match &ctx.opts.source {
        Source::Master => {
            let cons = ctx.tap.consumer.lock().unwrap_or_else(|e| e.into_inner()).take();
            let Some(mut cons) = cons else {
                let _ = ready.send(Err("the engine tap is busy (another recording?)".into()));
                ctx.shared.done.store(true, Ordering::SeqCst);
                return info;
            };
            // stale frames from an aborted recording
            let n = cons.slots();
            if let Ok(c) = cons.read_chunk(n) {
                c.commit_all();
            }
            ctx.tap.start_frame.store(u64::MAX, Ordering::SeqCst);
            (Feed::Tap { cons }, ctx.tap.sample_rate, None)
        }
        Source::Input { device, left } => match open_input(device, *left) {
            Ok((stream, cons, sr, name, overflow, lost)) => (Feed::Input { cons, stream, overflow, lost }, sr, Some(name)),
            Err(e) => {
                let _ = ready.send(Err(e));
                ctx.shared.done.store(true, Ordering::SeqCst);
                return info;
            }
        },
    };
    info.sample_rate = sr;
    let mut sink = match Sink::create(&ctx.path, ctx.opts.format, sr) {
        Ok(s) => s,
        Err(e) => {
            let _ = ready.send(Err(format!("can't write {}: {e}", ctx.path.display())));
            if let Feed::Tap { cons } = feed {
                *ctx.tap.consumer.lock().unwrap_or_else(|e| e.into_inner()) = Some(cons);
            }
            ctx.shared.done.store(true, Ordering::SeqCst);
            return info;
        }
    };
    let mut cue_sink = ctx.cue_path.as_ref().and_then(|p| Sink::create(p, ctx.opts.format, sr).ok());
    if matches!(feed, Feed::Tap { .. }) {
        ctx.tap.armed.store(true, Ordering::Release);
    }
    let _ = ready.send(Ok((sr, device.clone())));

    let mut sampler = make_sampler(&ctx, sr);
    // [fidelity] the report: the recorded audio, plus the live ledger once a second
    let fmt_name = serde_json::to_value(ctx.opts.format).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
    let mut report = fidelity_report::ReportBuilder::new(sr, fmt_name, ctx.opts.format != Format::WavF32);
    let mut last_ledger = Instant::now();
    let mut tl = Tracklist::new();
    let label_of = |labels: &Mutex<HashMap<String, TrackLabel>>, p: &str| labels.lock().ok().and_then(|m| m.get(p).cloned());
    let mut frames: u64 = 0;
    let mut peak = [0f32; 2];
    let mut max_peak = 0f32;
    let decay = (-1.0f32 / (0.3 * sr as f32)).exp();
    let mut last_ckpt = Instant::now();
    let mut last_sidecar = Instant::now();
    let mut last_sample = Instant::now() - Duration::from_secs(1);
    let mut scratch: Vec<f32> = Vec::with_capacity(TAP_CH * 8192);
    let mut error: Option<String> = None;
    let mut stopping_since: Option<(Instant, u64)> = None;
    let mut last_audio = Instant::now();
    let mut write_failed = false;

    loop {
        // The input is gone (its stream says so, or nothing comes any more): what was recorded is kept, and it ends here.
        if let (Feed::Input { lost, .. }, None) = (&feed, &error) {
            if lost.load(Ordering::SeqCst) || last_audio.elapsed() > INPUT_SILENT {
                error = Some(format!("{} was disconnected", device.as_deref().unwrap_or("the input")));
            }
        }
        // An error ends the recording: the clock never runs on over a file that no longer grows.
        let stop = ctx.shared.stop.load(Ordering::SeqCst) || error.is_some();
        if stop && stopping_since.is_none() {
            if matches!(feed, Feed::Tap { .. }) {
                ctx.tap.armed.store(false, Ordering::Release);
            }
            stopping_since = Some((Instant::now(), ctx.tap.blocks.load(Ordering::Acquire)));
        }
        // drain
        let cons = match &mut feed {
            Feed::Tap { cons } => cons,
            Feed::Input { cons, .. } => cons,
        };
        loop {
            let n = cons.slots() / TAP_CH * TAP_CH;
            if n == 0 {
                break;
            }
            let n = n.min(TAP_CH * 8192);
            let chunk = cons.read_chunk(n).unwrap();
            let (a, b) = chunk.as_slices();
            scratch.clear();
            scratch.extend_from_slice(a);
            scratch.extend_from_slice(b);
            chunk.commit_all();
            let nf = scratch.len() / TAP_CH;
            last_audio = Instant::now();
            report.audio(&scratch, TAP_CH, 0); // [fidelity]
            for f in 0..nf {
                for c in 0..2 {
                    let v = scratch[TAP_CH * f + c].abs();
                    peak[c] = (peak[c] * decay).max(v);
                    max_peak = max_peak.max(v);
                }
            }
            // (What a lost input sent before it went is still written.)
            if !write_failed {
                if let Err(e) = sink.write(&scratch, 0) {
                    write_failed = true;
                    error = Some(write_error(&e));
                }
                if let Some(cs) = cue_sink.as_mut() {
                    let _ = cs.write(&scratch, 2);
                }
                frames += nf as u64;
            }
        }
        for c in 0..2 {
            ctx.shared.peak[c].store(peak[c].to_bits(), Ordering::Relaxed);
        }
        // [fidelity] the live ledger, once a second
        if last_ledger.elapsed() >= Duration::from_secs(1) {
            let dt = last_ledger.elapsed().as_secs_f64().min(2.0);
            last_ledger = Instant::now();
            if let Some(e) = ctx.engine.upgrade() {
                let rec = {
                    let st = ctx.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    let mut st = st;
                    st.sample_rate = sr;
                    crate::fidelity::RecFacts::from_status(&st)
                };
                report.ledger(frames as f64 / sr as f64, &e.fidelity(rec), dt);
            }
        }
        // tracklist
        if last_sample.elapsed() >= Duration::from_millis(200) || stop {
            last_sample = Instant::now();
            if let Some(s) = sampler(frames as f64 / sr as f64) {
                tl.feed(&s, |p| label_of(&ctx.labels, p));
            }
        }
        let seconds = frames as f64 / sr as f64;
        {
            let mut st = ctx.status.lock().unwrap_or_else(|e| e.into_inner());
            st.seconds = seconds;
            st.max_peak = max_peak;
            st.bytes = sink.bytes();
            st.overflow_frames = overflow_of(&feed, &ctx.tap);
            st.error = error.clone();
            if last_sidecar.elapsed() >= Duration::from_secs(1) || stop {
                st.tracks = tl.entries();
            }
        }
        if last_ckpt.elapsed() >= Duration::from_secs(1) {
            last_ckpt = Instant::now();
            if error.is_none() {
                if let Err(e) = sink.checkpoint() {
                    write_failed = true;
                    error = Some(write_error(&e));
                }
                if let Some(cs) = cue_sink.as_mut() {
                    let _ = cs.checkpoint();
                }
            }
        }
        if last_sidecar.elapsed() >= Duration::from_secs(5) {
            last_sidecar = Instant::now();
            tl.relabel(|p| label_of(&ctx.labels, p));
            info.seconds = seconds;
            info.tracks = tl.entries();
            info.parts = sink.parts();
            let _ = write_sidecar(&ctx.path, &info);
        }
        if let Some((t0, b0)) = stopping_since {
            // Done once the audio thread has finished two more blocks (an in-flight push landed)
            // and the ring is empty; or after 300 ms (no engine running).
            let blocks_done = ctx.tap.blocks.load(Ordering::Acquire) >= b0 + 2;
            let empty = match &feed {
                Feed::Tap { cons } => cons.slots() == 0,
                Feed::Input { cons, .. } => cons.slots() == 0,
            };
            let input = matches!(feed, Feed::Input { .. });
            if ((blocks_done || input) && empty) || t0.elapsed() > Duration::from_millis(300) {
                if !empty {
                    continue;
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
            continue;
        }
        std::thread::sleep(Duration::from_millis(15));
    }

    // finish
    info.overflow_frames = overflow_of(&feed, &ctx.tap);
    match feed {
        Feed::Tap { cons } => {
            *ctx.tap.consumer.lock().unwrap_or_else(|e| e.into_inner()) = Some(cons);
        }
        Feed::Input { stream, .. } => drop(stream),
    }
    info.parts = sink.parts();
    let mut unwritten = false;
    if let Err(e) = sink.finish() {
        unwritten = true;
        error.get_or_insert(write_error(&e));
    }
    if let Some(cs) = cue_sink {
        let _ = cs.finish();
    }
    tl.relabel(|p| label_of(&ctx.labels, p));
    if unwritten || write_failed {
        // What reached the disk is what there is: the file's own length, not the clock's.
        let kept: u64 = info.parts.iter().map(|p| fix_part(Path::new(p)).unwrap_or(0)).sum();
        frames = frames.min(kept);
        if let Some(c) = &info.cue_path {
            let _ = fix_part(Path::new(c));
        }
    }
    info.seconds = frames as f64 / sr as f64;
    info.tracks = tl.entries();
    info.ended_at = Some(now_ms());
    info.complete = true;
    info.error = error.clone();
    info.fidelity = Some(report.finish()); // [fidelity]
    let _ = write_sidecar(&ctx.path, &info);
    let _ = write_exports(&ctx.path, &info);
    {
        let mut st = ctx.status.lock().unwrap_or_else(|e| e.into_inner());
        st.recording = false;
        st.stopping = false;
        st.tracks = info.tracks.clone();
        st.seconds = info.seconds;
        st.error = error;
        st.last = Some(info.clone());
    }
    ctx.shared.done.store(true, Ordering::SeqCst);
    info
}

/// Why a recording can't go on, in plain words.
fn write_error(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::StorageFull => "the disk is full".into(),
        _ => format!("the file can't be written ({e})"),
    }
}

/// A file whose end wasn't written properly: its header set to what is there. Frames kept.
fn fix_part(p: &Path) -> io::Result<u64> {
    if p.extension().is_some_and(|e| e == "flac") { fix_flac(p) } else { fix_wav(p) }
}

fn overflow_of(feed: &Feed, tap: &TapShared) -> u64 {
    match feed {
        Feed::Tap { .. } => tap.overflow.load(Ordering::Relaxed),
        Feed::Input { overflow, .. } => overflow.load(Ordering::Relaxed),
    }
}

/// Tracklist input from the engine: decks' transport and the mixer, a few times a second.
fn make_sampler(ctx: &WriterCtx, sr: u32) -> Sampler {
    let engine = ctx.engine.clone();
    let tap = ctx.tap.clone();
    let master = ctx.opts.source == Source::Master;
    Box::new(move |rec_t: f64| {
        let e = engine.upgrade()?;
        let frame = e.frame();
        let snap = &frame.snap;
        let paths = e.deck_paths_and_ready();
        let external = !matches!(e.output_route(), crate::output::Route::Default);
        let start = tap.start_frame.load(Ordering::Acquire);
        let t = if master && start != u64::MAX { (snap.time - start as f64 / sr as f64).max(0.0) } else { rec_t };
        let (xa, xb) = crate::dsp::crossfader_gains(snap.crossfader);
        let master_on = if snap.master_volume > 0.0 { 1.0 } else { 0.0 };
        let decks = snap
            .decks
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let (ref path, ready) = paths[i];
                // External mixer: the hardware's faders decide what is heard; we only know what plays.
                let gain = if external {
                    1.0
                } else {
                    let xf = match d.xf_assign {
                        0 => xa,
                        2 => xb,
                        _ => 1.0,
                    };
                    crate::dsp::fader_gain(d.volume) as f64 * xf as f64 * master_on
                };
                DeckSample { path: if ready { path.clone() } else { None }, playing: ready && d.playing, gain }
            })
            .collect();
        Some(MixSample { t, decks })
    })
}

// ------------------------------------------------------------------ sinks

enum Sink {
    Wav(WavWriter),
    Flac { w: flac::FlacWriter<CountingWriter>, path: PathBuf, ibuf: Vec<i32>, bits: u32, dither: crate::output::Dither },
}

impl Sink {
    fn create(path: &Path, fmt: Format, sr: u32) -> io::Result<Sink> {
        Ok(match fmt {
            Format::Flac16 | Format::Flac24 => {
                let f = File::create_new(path)?;
                let cw = CountingWriter { w: BufWriter::with_capacity(1 << 20, f), n: 0 };
                Sink::Flac { w: flac::FlacWriter::new(cw, sr, fmt.bits())?, path: path.to_path_buf(), ibuf: Vec::new(), bits: fmt.bits(), dither: Default::default() }
            }
            _ => Sink::Wav(WavWriter::create(path, fmt, sr)?),
        })
    }

    /// Write channels `off`, `off + 1` of 4-channel interleaved frames.
    fn write(&mut self, quad: &[f32], off: usize) -> io::Result<()> {
        match self {
            Sink::Wav(w) => w.write(quad, off),
            Sink::Flac { w, ibuf, bits, dither, .. } => {
                ibuf.clear();
                for f in quad.chunks_exact(TAP_CH) {
                    for x in &f[off..off + 2] {
                        ibuf.push(if *bits == 16 { dither.step(*x, 32_767.0) as i32 } else { quantize(*x, *bits) });
                    }
                }
                w.write(ibuf)
            }
        }
    }

    fn checkpoint(&mut self) -> io::Result<()> {
        match self {
            Sink::Wav(w) => w.checkpoint(),
            Sink::Flac { w, .. } => w.checkpoint(),
        }
    }

    fn bytes(&self) -> u64 {
        match self {
            Sink::Wav(w) => w.total_bytes(),
            Sink::Flac { w, .. } => w.writer().n,
        }
    }

    fn parts(&self) -> Vec<String> {
        match self {
            Sink::Wav(w) => w.parts.iter().map(|p| p.to_string_lossy().into_owned()).collect(),
            Sink::Flac { path, .. } => vec![path.to_string_lossy().into_owned()],
        }
    }

    fn finish(self) -> io::Result<()> {
        match self {
            Sink::Wav(w) => w.finish(),
            Sink::Flac { w, .. } => {
                let mut cw = w.finish()?;
                cw.w.flush()
            }
        }
    }
}

/// Bytes-counting buffered file (FLAC sink).
pub struct CountingWriter {
    w: BufWriter<File>,
    n: u64,
}

impl Write for CountingWriter {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let k = self.w.write(b)?;
        self.n += k as u64;
        Ok(k)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.w.flush()?;
        self.w.get_ref().sync_data().or(Ok(()))
    }
}

impl Seek for CountingWriter {
    fn seek(&mut self, p: SeekFrom) -> io::Result<u64> {
        self.w.seek(p)
    }
}

/// (16-bit files are dithered instead: `output::Dither`.)
/// f32 → integer PCM: clip to ±1, scale by 2^(bits−1) − 1, round half away from zero.
#[inline]
pub fn quantize(x: f32, bits: u32) -> i32 {
    let m = ((1i64 << (bits - 1)) - 1) as f64;
    let x = if x.is_nan() { 0.0 } else { (x as f64).clamp(-1.0, 1.0) };
    (x * m).round() as i32
}

struct WavWriter {
    f: BufWriter<File>,
    fmt: Format,
    sr: u32,
    data: u64,
    /// Bytes in finished parts.
    done_bytes: u64,
    base: PathBuf,
    parts: Vec<PathBuf>,
    part_bytes: u64,
    bytes_buf: Vec<u8>,
    dither: crate::output::Dither,
}

impl WavWriter {
    fn create(path: &Path, fmt: Format, sr: u32) -> io::Result<WavWriter> {
        let mut f = BufWriter::with_capacity(1 << 20, File::create_new(path)?);
        f.write_all(&wav_header(fmt, sr, 0))?;
        Ok(WavWriter { f, fmt, sr, data: 0, done_bytes: 0, base: path.to_path_buf(), parts: vec![path.to_path_buf()], part_bytes: WAV_PART_BYTES, bytes_buf: Vec::new(), dither: Default::default() })
    }

    fn write(&mut self, quad: &[f32], off: usize) -> io::Result<()> {
        #[cfg(test)]
        tests::full_disk(&self.base, self.data)?;
        let bps = (self.fmt.bits() / 8) as u64;
        let frames = (quad.len() / TAP_CH) as u64;
        if self.data + frames * 2 * bps > self.part_bytes {
            self.roll()?;
        }
        let b = &mut self.bytes_buf;
        b.clear();
        for fr in quad.chunks_exact(TAP_CH) {
            for c in 0..2 {
                let x = fr[off + c];
                match self.fmt {
                    Format::WavF32 => b.extend_from_slice(&x.to_le_bytes()),
                    Format::Wav16 => b.extend_from_slice(&(self.dither.step(x, 32_767.0) as i16).to_le_bytes()),
                    _ => b.extend_from_slice(&quantize(x, 24).to_le_bytes()[..3]),
                }
            }
        }
        self.f.write_all(b)?;
        self.data += b.len() as u64;
        Ok(())
    }

    fn roll(&mut self) -> io::Result<()> {
        self.checkpoint()?;
        self.done_bytes += self.data + 44;
        let stem = self.base.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        // (A name that is taken by now is left out.)
        let mut n = self.parts.len() + 1;
        let (next, f) = loop {
            let p = self.base.with_file_name(format!("{stem} (part {n}).wav"));
            match File::create_new(&p) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
                f => break (p, f?),
            }
        };
        let mut f = BufWriter::with_capacity(1 << 20, f);
        f.write_all(&wav_header(self.fmt, self.sr, 0))?;
        self.f = f;
        self.data = 0;
        self.parts.push(next);
        Ok(())
    }

    /// Make the file on disk valid as it stands (sizes in the header), and flush.
    fn checkpoint(&mut self) -> io::Result<()> {
        self.f.flush()?;
        let file = self.f.get_mut();
        let end = file.stream_position()?;
        file.seek(SeekFrom::Start(4))?;
        file.write_all(&((36 + self.data).min(u32::MAX as u64) as u32).to_le_bytes())?;
        file.seek(SeekFrom::Start(40))?;
        file.write_all(&(self.data.min(u32::MAX as u64) as u32).to_le_bytes())?;
        file.seek(SeekFrom::Start(end))?;
        let _ = file.sync_data();
        Ok(())
    }

    fn total_bytes(&self) -> u64 {
        self.done_bytes + self.data + 44
    }

    fn finish(mut self) -> io::Result<()> {
        self.checkpoint()
    }
}

fn wav_header(fmt: Format, sr: u32, data: u32) -> [u8; 44] {
    let bits = fmt.bits() as u16;
    let block = 2 * bits / 8;
    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(36 + data).to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&(if fmt == Format::WavF32 { 3u16 } else { 1 }).to_le_bytes());
    h[22..24].copy_from_slice(&2u16.to_le_bytes());
    h[24..28].copy_from_slice(&sr.to_le_bytes());
    h[28..32].copy_from_slice(&(sr * block as u32).to_le_bytes());
    h[32..34].copy_from_slice(&block.to_le_bytes());
    h[34..36].copy_from_slice(&bits.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data.to_le_bytes());
    h
}

// ------------------------------------------------------------------ input (external mixer)

/// An input stream (kept on the writer thread: cpal streams aren't `Send` everywhere).
pub struct InputStream {
    _stream: Option<cpal::Stream>,
}

/// An input that sends nothing for this long is gone (a connected one sends silence).
const INPUT_SILENT: Duration = Duration::from_secs(3);

/// ..., lost frames, and "the stream died".
type InputOpen = (InputStream, Consumer<f32>, u32, String, Arc<AtomicU64>, Arc<AtomicBool>);

fn open_input(want: &str, left: usize) -> Result<InputOpen, String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    #[cfg(test)]
    if let Some(r) = tests::fake_input(want) {
        return Ok(r);
    }
    let want_l = want.to_lowercase();
    let device = cpal::default_host()
        .input_devices()
        .map_err(|e| e.to_string())?
        .find(|d| d.description().map(|x| x.name().to_lowercase().contains(&want_l)).unwrap_or(false))
        .ok_or_else(|| format!("input device \"{want}\" not found"))?;
    let name = device.description().map(|d| d.name().to_string()).unwrap_or_else(|_| want.to_string());
    let cfg = device.default_input_config().map_err(|e| e.to_string())?;
    let ch = cfg.channels() as usize;
    let fits = if ch == 1 { left == 0 } else { left + 1 < ch };
    if !fits {
        return Err(format!("{name} has {ch} input channels; channels {}–{} don't exist", left + 1, left + 2));
    }
    let sr = cfg.sample_rate();
    let (prod, cons) = RingBuffer::new(TAP_CH * sr as usize * RING_SECONDS);
    let overflow = Arc::new(AtomicU64::new(0));
    let lost = Arc::new(AtomicBool::new(false));
    let config = cpal::StreamConfig { channels: cfg.channels(), sample_rate: sr, buffer_size: cpal::BufferSize::Default };
    let stream = match cfg.sample_format() {
        cpal::SampleFormat::F32 => build_input::<f32>(&device, &config, prod, left, overflow.clone(), lost.clone()),
        cpal::SampleFormat::I16 => build_input::<i16>(&device, &config, prod, left, overflow.clone(), lost.clone()),
        cpal::SampleFormat::I32 => build_input::<i32>(&device, &config, prod, left, overflow.clone(), lost.clone()),
        f => return Err(format!("unsupported input format {f}")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((InputStream { _stream: Some(stream) }, cons, sr, name, overflow, lost))
}

fn build_input<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    mut prod: Producer<f32>,
    left: usize,
    overflow: Arc<AtomicU64>,
    lost: Arc<AtomicBool>,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + Send + 'static,
    f32: cpal::FromSample<T>,
{
    use cpal::traits::DeviceTrait;
    use cpal::Sample;
    let ch = config.channels as usize;
    let right = if ch == 1 { left } else { left + 1 };
    device
        .build_input_stream(
            *config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                // [crashproof] never unwind into CoreAudio (a bad channel pick would index past the frame)
                if left >= ch.max(1) || right >= ch.max(1) {
                    return;
                }
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    push_input(&mut prod, data, ch, left, right, &overflow, |s| f32::from_sample(s));
                }));
            },
            move |e: cpal::Error| {
                use cpal::ErrorKind as K;
                if !matches!(e.kind(), K::Xrun | K::RealtimeDenied | K::DeviceBusy) {
                    lost.store(true, Ordering::SeqCst);
                }
            },
            None,
        )
        .map_err(|e| e.to_string())
}

/// Real-time safe: copies channel pair (left, right) of `data` as [l, r, 0, 0] frames.
fn push_input<T: Copy>(
    prod: &mut Producer<f32>,
    data: &[T],
    ch: usize,
    left: usize,
    right: usize,
    overflow: &AtomicU64,
    conv: impl Fn(T) -> f32,
) {
    let frames = data.len() / ch.max(1);
    match prod.write_chunk_uninit(TAP_CH * frames) {
        Ok(chunk) => {
            chunk.fill_from_iter((0..frames).flat_map(|f| {
                let fr = &data[f * ch..f * ch + ch];
                [conv(fr[left]), conv(fr[right]), 0.0, 0.0]
            }));
        }
        Err(_) => {
            overflow.fetch_add(frames as u64, Ordering::Relaxed);
        }
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct InputDeviceInfo {
    pub name: String,
    pub channels: u16,
    pub sample_rate: u32,
    pub sample_format: String,
}

/// Input devices and their channel counts (read-only inspection: nothing is opened).
pub fn input_devices() -> Vec<InputDeviceInfo> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let Ok(devs) = cpal::default_host().input_devices() else { return vec![] };
    devs.filter_map(|d| {
        let name = d.description().ok()?.name().to_string();
        let c = d.default_input_config().ok()?;
        Some(InputDeviceInfo { name, channels: c.channels(), sample_rate: c.sample_rate(), sample_format: c.sample_format().to_string() })
    })
    .collect()
}

// ------------------------------------------------------------------ sidecars, repair

fn sidecar_path(audio: &Path) -> PathBuf {
    let stem = audio.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    audio.with_file_name(format!("{stem}.tracklist.json"))
}

fn write_sidecar(audio: &Path, info: &RecordingInfo) -> io::Result<()> {
    let p = sidecar_path(audio);
    let tmp = p.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(info).unwrap_or_default())?;
    fs::rename(tmp, p)
}

fn write_exports(audio: &Path, info: &RecordingInfo) -> io::Result<()> {
    let stem = audio.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let file = audio.file_name().unwrap_or_default().to_string_lossy().into_owned();
    write_beside(audio, &stem, "cue", &tracklist::to_cue(&info.tracks, &file, &stem, "Summit"))?;
    write_beside(audio, &stem, "txt", &tracklist::to_text(&info.tracks))
}

/// `<stem>.<ext>` next to the recording, or `<stem> 2.<ext>`, … when that is another file.
fn write_beside(audio: &Path, stem: &str, ext: &str, text: &str) -> io::Result<()> {
    let mut n = 1;
    loop {
        let p = audio.with_file_name(if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} {n}.{ext}") });
        match File::create_new(&p) {
            Ok(mut f) => return f.write_all(text.as_bytes()),
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            Err(_) if fs::read(&p).is_ok_and(|b| b == text.as_bytes()) => return Ok(()),
            Err(_) => n += 1,
        }
    }
}

/// Read a recording's sidecar.
pub fn read_info(audio_or_sidecar: &Path) -> Option<RecordingInfo> {
    let p = if audio_or_sidecar.to_string_lossy().ends_with(".tracklist.json") {
        audio_or_sidecar.to_path_buf()
    } else {
        sidecar_path(audio_or_sidecar)
    };
    serde_json::from_slice(&fs::read(p).ok()?).ok()
}

/// All recordings in `dir` (newest first), from their sidecars.
pub fn list_dir(dir: &Path) -> Vec<RecordingInfo> {
    let mut v: Vec<RecordingInfo> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tracklist.json"))
        .filter_map(|e| read_info(&e.path()))
        .collect();
    v.sort_by(|a, b| b.started_at.cmp(&a.started_at));
    v
}

/// After a crash: finish every recording in `dir` whose sidecar says `complete: false` (fix the
/// WAV header sizes from the file length, write the .cue/.txt). Returns the repaired paths.
/// Skips anything another live recorder in this process is writing (`skip`).
pub fn repair_dir(dir: &Path, skip: Option<&str>) -> Vec<String> {
    let mut out = vec![];
    for info in list_dir(dir) {
        if info.complete || Some(info.path.as_str()) == skip {
            continue;
        }
        let mut info = info;
        let parts = if info.parts.is_empty() { vec![info.path.clone()] } else { info.parts.clone() };
        let mut frames = 0u64;
        for p in &parts {
            let p = Path::new(p);
            if p.extension().map(|e| e == "wav").unwrap_or(false) {
                if let Ok(n) = fix_wav(p) {
                    frames += n;
                }
            } else if p.extension().map(|e| e == "flac").unwrap_or(false) {
                // [crashproof] the STREAMINFO total is 0 until a clean finish: set it to what decodes
                if let Ok(n) = fix_flac(p) {
                    frames += n;
                }
            }
        }
        if let Some(c) = &info.cue_path {
            let _ = fix_wav(Path::new(c));
        }
        if frames > 0 && info.sample_rate > 0 {
            info.seconds = info.seconds.max(frames as f64 / info.sample_rate as f64);
        }
        info.complete = true;
        info.recovered = true;
        let audio = PathBuf::from(&info.path);
        if write_sidecar(&audio, &info).is_ok() {
            let _ = write_exports(&audio, &info);
            out.push(info.path.clone());
        }
    }
    out
}

/// [crashproof] A FLAC recording cut short by a crash: count the samples of every whole frame that decodes and
/// write that total into STREAMINFO (players then show the right length and stop cleanly before a torn last
/// frame). Only Summit's own recordings (STREAMINFO as the single, last metadata block). Returns the frames.
pub fn fix_flac(path: &Path) -> io::Result<u64> {
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_string());
    let mut head = [0u8; 26];
    File::open(path)?.read_exact(&mut head)?;
    if &head[0..4] != b"fLaC" || head[4] != 0x80 || head[7] != 34 {
        return Err(bad("not a Summit FLAC"));
    }
    let frames = std::panic::catch_unwind(|| -> Result<u64, String> {
        let mss = MediaSourceStream::new(Box::new(File::open(path).map_err(|e| e.to_string())?), Default::default());
        let mut hint = Hint::new();
        hint.with_extension("flac");
        let mut fmt = symphonia::default::get_probe()
            .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
            .map_err(|e| e.to_string())?;
        let track = fmt.default_track(TrackType::Audio).ok_or("no audio track")?.clone();
        let params = track.codec_params.as_ref().and_then(|c| c.audio()).ok_or("no audio params")?.clone();
        let mut dec = symphonia::default::get_codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
            .map_err(|e| e.to_string())?;
        let mut n = 0u64;
        while let Ok(Some(p)) = fmt.next_packet() {
            match dec.decode(&p) {
                Ok(buf) => n += buf.frames() as u64,
                Err(_) => break,
            }
        }
        Ok(n)
    })
    .map_err(|_| bad("decoder panicked"))?
    .map_err(|e| bad(&e))?;
    let old = u64::from_be_bytes(head[18..26].try_into().unwrap_or([0; 8]));
    let mask = (1u64 << 36) - 1;
    let new = (old & !mask) | (frames & mask);
    let mut f = OpenOptions::new().write(true).open(path)?;
    f.seek(SeekFrom::Start(18))?;
    f.write_all(&new.to_be_bytes())?;
    f.sync_all()?;
    Ok(frames)
}

/// Set a WAV's RIFF/data sizes from its length (whole frames). Returns the frame count.
pub fn fix_wav(path: &Path) -> io::Result<u64> {
    let mut f = OpenOptions::new().read(true).write(true).open(path)?;
    let len = f.metadata()?.len();
    let mut h = [0u8; 44];
    f.read_exact(&mut h)?;
    if &h[0..4] != b"RIFF" || &h[36..40] != b"data" {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not a Summit WAV"));
    }
    let block = u16::from_le_bytes([h[32], h[33]]) as u64;
    let data = (len.saturating_sub(44) / block.max(1)) * block.max(1);
    f.seek(SeekFrom::Start(4))?;
    f.write_all(&((36 + data).min(u32::MAX as u64) as u32).to_le_bytes())?;
    f.seek(SeekFrom::Start(40))?;
    f.write_all(&(data.min(u32::MAX as u64) as u32).to_le_bytes())?;
    f.sync_all()?;
    Ok(data / block.max(1))
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn sanitize(s: &str) -> String {
    let t: String = s.chars().map(|c| if matches!(c, '/' | ':' | '\0') { '-' } else { c }).collect();
    let t = t.trim().trim_start_matches('.').to_string();
    if t.is_empty() {
        "Summit set".into()
    } else {
        t
    }
}

/// A name none of whose files is there yet: the recording, its cue bus and later parts, tracklist and texts.
fn unique(dir: &Path, name: &str, ext: &str) -> String {
    let there: Vec<String> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().to_lowercase()).collect();
    let taken = |cand: &str| {
        let c = cand.to_lowercase();
        let own = [format!("{c}.{ext}"), format!("{c} (cue).{ext}"), format!("{c}.tracklist.json"), format!("{c}.tracklist.json.tmp"), format!("{c}.cue"), format!("{c}.txt")];
        there.iter().any(|f| own.contains(f) || [format!("{c} (part "), format!("{c} (cue) (part ")].iter().any(|p| f.starts_with(p)))
            || fs::symlink_metadata(dir.join(format!("{cand}.{ext}"))).is_ok()
    };
    let mut n = 1;
    let mut cand = name.to_string();
    while taken(&cand) {
        n += 1;
        cand = format!("{name} {n}");
    }
    cand
}

#[cfg(test)]
mod tests;
