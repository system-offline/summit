//! Audio output: owns the cpal stream and follows the system default output device.
//!
//! The `Core` (decks, mixer, all transport state) lives outside any stream, so the stream can be
//! torn down and rebuilt on a new device without losing anything. The stream is reopened when:
//! - the stream reports an error that needs it (device gone, default changed, stream invalidated:
//!   CoreAudio on the Mac; AAudio `DISCONNECTED` on Android when headphones are unplugged),
//! - the system default output device differs from the one we're on (polled every 500 ms),
//! - there is no device: retried every 500 ms; meanwhile a silent clock keeps rendering so decks
//!   keep their place in time (playing decks keep playing, paused stay paused).
//!
//! The stream always asks for the engine's sample rate (CoreAudio's default output unit and AAudio
//! both convert); if a device refuses, a small streaming resampler bridges the two rates.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use crate::core::{Core, CoreHandle};
use crate::dsp::hermite;
use crate::engine::{OutputConfig, OutputDevice};

#[derive(Default, Clone, Debug)]
pub struct OutputInfo {
    pub device: Option<String>,
    pub buffer_frames: Option<u32>,
    pub device_sample_rate: Option<u32>,
    /// Device rate differs from the engine rate: the output resampler is in use.
    pub resampling: bool,
    /// Times the stream was reopened (device switches, recoveries).
    pub switches: u64,
    /// Why there is no device / why the last switch happened.
    pub error: Option<String>,
    pub last_event: Option<String>,
    /// [perf] Set when the requested buffer was raised to the rate's minimum (plain English).
    pub buffer_note: Option<String>,
}

/// [perf] Smallest device buffer (frames) the engine runs at `rate` Hz. At 88.2/96 kHz and up a
/// 64-frame callback is 0.67 ms: 8 key-locked decks' stretcher bursts (≈2× the 48 kHz FFT work)
/// overran it (p99 986 µs). The stretcher's own "split computation" spreads that work but adds
/// one interval (30 ms) of output latency, which would put key-locked decks 30 ms behind the
/// rest, so the engine asks for 128 frames there instead (1.33 ms, the same time as 64 at 48 kHz).
pub fn min_buffer_frames(rate: u32) -> u32 {
    if rate >= 88_200 {
        128
    } else {
        32
    }
}

/// [perf] Why a buffer size is unavailable at `rate` (for the device picker), if it is.
pub fn buffer_hint(rate: u32, frames: u32) -> Option<String> {
    let min = min_buffer_frames(rate);
    (frames < min).then(|| {
        format!(
            "At {} kHz Summit needs at least {min} frames ({:.1} ms) so 8 key-locked decks never drop out.",
            rate as f64 / 1000.0,
            min as f64 * 1000.0 / rate as f64
        )
    })
}

/// Where the engine's audio goes.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Route {
    /// The system default output: the headphone mix (master + cue) on its first two channels.
    #[default]
    Default,
    /// External-mixer mode (XDJ-AZ, DJMs, multichannel interfaces): the first output device whose
    /// name contains `device`, with each deck's own signal (no Summit EQ, filter, fader or
    /// crossfader) on its own stereo pair. `pairs[d]` is the first channel (0-based) of deck d's
    /// pair; other channels are silent.
        /// Decks whose pair doesn't fit the device's channels are left out.
    External { device: String, pairs: Vec<usize> },
}

/// Shared between the output thread, the stream's error callback and the engine.
#[derive(Default)]
pub struct OutputShared {
    pub route: Mutex<Route>,
    pub info: Mutex<OutputInfo>,
    reopen: AtomicBool,
    reason: Mutex<Option<String>>,
    /// Test hook: pretend there is no output device.
    test_no_device: AtomicBool,
    test_default: Mutex<Option<&'static str>>,
    pub stop: AtomicBool,
    opens: AtomicU64,
    /// Recording & Reliability: dropout counters and the watchdog's loss/recovery events.
    pub health: Arc<crate::health::Health>,
}

/// Test hooks (no hardware needed to exercise the recovery paths).
#[derive(Clone, Copy, Debug)]
pub enum OutputTestEvent {
    /// As if the stream reported `DeviceNotAvailable`.
    StreamError,
    /// Make every device open fail (true) or work again (false).
    NoDevice(bool),
    /// Pretend the system default output is now the device with this id (as when AirPods
    /// connect); exercises the default-device poll.
    FakeDefault(&'static str),
}

impl OutputShared {
    /// Change the route; the stream is reopened (decks carry on).
    pub fn set_route(&self, r: Route) {
        let changed = {
            let mut cur = self.route.lock().unwrap_or_else(|e| e.into_inner());
            let c = *cur != r;
            *cur = r;
            c
        };
        if changed {
            self.request_reopen("output route changed");
        }
    }
    fn route(&self) -> Route {
        self.route.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub fn request_reopen(&self, why: &str) {
        self.health.mark_lost(why); // [rec] watchdog bookkeeping
        if let Ok(mut r) = self.reason.lock() {
            *r = Some(why.to_string());
        }
        self.reopen.store(true, Ordering::SeqCst);
    }
    pub fn test_event(&self, e: OutputTestEvent) {
        match e {
            OutputTestEvent::StreamError => self.request_reopen("stream error: device not available (test)"),
            OutputTestEvent::FakeDefault(id) => *self.test_default.lock().unwrap_or_else(|e| e.into_inner()) = Some(id),
            OutputTestEvent::NoDevice(on) => {
                self.test_no_device.store(on, Ordering::SeqCst);
                if on {
                    self.request_reopen("device removed (test)");
                }
            }
        }
    }
}

type SharedCore = Arc<CoreSlot>;

/// [perf] The core's single-owner slot: whoever renders takes it with one atomic swap and puts it
/// back on drop. No mutex, no syscall, never blocks. Only one renderer exists at a time (the
/// old stream is dropped before a new one opens; the silent clock runs only without a stream),
/// so the device callback always finds it; if it ever didn't, it plays silence for that buffer
/// (counted as starved) instead of waiting.
pub struct CoreSlot {
    p: std::sync::atomic::AtomicPtr<Core>,
}

// SAFETY: the slot hands the Core to one thread at a time (swap), Core is Send.
unsafe impl Send for CoreSlot {}
unsafe impl Sync for CoreSlot {}

impl CoreSlot {
    pub fn new(core: Core) -> CoreSlot {
        CoreSlot { p: std::sync::atomic::AtomicPtr::new(Box::into_raw(Box::new(core))) }
    }
    /// Take the core (lock-free, wait-free): None if another renderer holds it right now.
    #[inline]
    pub fn take(&self) -> Option<CoreGuard<'_>> {
        let p = self.p.swap(std::ptr::null_mut(), Ordering::Acquire);
        if p.is_null() {
            None
        } else {
            Some(CoreGuard { slot: self, p })
        }
    }
    /// Off the audio thread: wait (sleeping) until the core is free.
    pub fn take_blocking(&self) -> CoreGuard<'_> {
        loop {
            if let Some(g) = self.take() {
                return g;
            }
            std::thread::sleep(Duration::from_micros(200));
        }
    }
}

impl Drop for CoreSlot {
    fn drop(&mut self) {
        let p = self.p.swap(std::ptr::null_mut(), Ordering::Acquire);
        if !p.is_null() {
            // SAFETY: came from Box::into_raw in new / was put back by a guard.
            drop(unsafe { Box::from_raw(p) });
        }
    }
}

pub struct CoreGuard<'a> {
    slot: &'a CoreSlot,
    p: *mut Core,
}

impl std::ops::Deref for CoreGuard<'_> {
    type Target = Core;
    fn deref(&self) -> &Core {
        // SAFETY: exclusive while the guard lives (taken out of the slot).
        unsafe { &*self.p }
    }
}
impl std::ops::DerefMut for CoreGuard<'_> {
    fn deref_mut(&mut self) -> &mut Core {
        // SAFETY: as above.
        unsafe { &mut *self.p }
    }
}
impl Drop for CoreGuard<'_> {
    #[inline]
    fn drop(&mut self) {
        self.slot.p.store(self.p, Ordering::Release);
    }
}
pub type Ready = mpsc::Sender<Result<(CoreHandle, u32), String>>;

/// Output thread body. Sends the core handle once the engine rate is known, then keeps a stream
/// (or the silent clock) running until `shared.stop`.
pub fn output_thread(cfg: OutputConfig, ready: Ready, shared: Arc<OutputShared>) {
    crate::health::raise_thread_qos(); // [rec] watchdog + silent clock stay responsive under load
    let follow = cfg.device == OutputDevice::Default;
    // Engine rate: the default device's rate at start-up (the null rate otherwise). Fixed for the
    // engine's life: tracks are decoded at it.
    let sr = if follow { probe_rate().unwrap_or(cfg.sample_rate.unwrap_or(48000)) } else { cfg.sample_rate.unwrap_or(48000) };
    let (core, handle) = Core::new(sr);
    let core: SharedCore = Arc::new(CoreSlot::new(core));
    let mut ready = Some((ready, handle));
    let send_ready = |ready: &mut Option<(Ready, CoreHandle)>| -> bool {
        match ready.take() {
            Some((tx, h)) => tx.send(Ok((h, sr))).is_ok(),
            None => true,
        }
    };
    let block = cfg.buffer_frames.unwrap_or(256).max(32) as usize;
    let mut clock = SilentClock::new(sr, block);
    if !follow {
        *shared.info.lock().unwrap_or_else(|e| e.into_inner()) = OutputInfo {
            device: Some("null".into()),
            buffer_frames: Some(block as u32),
            device_sample_rate: Some(sr),
            ..Default::default()
        };
        if !send_ready(&mut ready) {
            return;
        }
        while !shared.stop.load(Ordering::SeqCst) {
            clock.tick(&core, &shared.health);
            std::thread::sleep(Duration::from_millis(2));
        }
        return;
    }

    let mut current: Option<Live> = None;
    let mut last_poll = Instant::now();
    let mut last_try = Instant::now() - Duration::from_secs(10);
    while !shared.stop.load(Ordering::SeqCst) {
        let mut why: Option<String> = None;
        if shared.reopen.swap(false, Ordering::SeqCst) {
            why = shared.reason.lock().ok().and_then(|mut r| r.take()).or(Some("stream error".into()));
        }
        // [rec] watchdog: a stream that stopped calling back (device gone without an error) is reopened.
        if current.is_some() && why.is_none() && shared.health.stalled(crate::health::STALL_AFTER) {
            why = Some("watchdog: the audio device stopped responding".into());
            shared.health.mark_lost(why.as_deref().unwrap_or_default());
        }
        if current.is_some()
            && why.is_none()
            && shared.route() == Route::Default
            && last_poll.elapsed() >= Duration::from_millis(500)
        {
            last_poll = Instant::now();
            if let Some(live) = &current {
                let now = default_id(&shared);
                if now != live.id {
                    why = Some(match &now {
                        Some(_) => "default output device changed".into(),
                        None => "no default output device".into(),
                    });
                }
            }
        }
        if let Some(w) = &why {
            shared.health.mark_lost(w); // [rec] (default device changed / gone)
            if let Some(old) = current.take() {
                drop(old.stream); // stop the old callback before the new one starts
            }
        }
        if current.is_none() && (why.is_some() || last_try.elapsed() >= Duration::from_millis(500)) {
            last_try = Instant::now();
            match open(&shared, &core, sr, cfg.buffer_frames) {
                Ok((live, info)) => {
                    let n = shared.opens.fetch_add(1, Ordering::SeqCst);
                    let mut i = shared.info.lock().unwrap_or_else(|e| e.into_inner());
                    let switches = if n == 0 { 0 } else { i.switches + 1 };
                    *i = OutputInfo { switches, last_event: why.clone().or(i.last_event.clone()), ..info };
                    shared.health.stream_opened(); // [rec]
                    current = Some(live);
                    clock.reset();
                }
                Err(e) => {
                    let mut i = shared.info.lock().unwrap_or_else(|e| e.into_inner());
                    i.device = None;
                    i.buffer_frames = None;
                    i.device_sample_rate = None;
                    i.resampling = false;
                    i.error = Some(e);
                    if why.is_some() {
                        i.last_event = why.clone();
                    }
                }
            }
        }
        {
            // [rec] completes a pending recovery, turns new dropouts into events
            let dev = shared.info.lock().ok().and_then(|i| i.device.clone());
            shared.health.poll(dev.as_deref());
        }
        // The engine starts once the first open attempt has settled (state is accurate from then).
        if !send_ready(&mut ready) {
            return;
        }
        if current.is_none() {
            // No device: keep time moving silently so the decks stay live.
            clock.tick(&core, &shared.health);
            std::thread::sleep(Duration::from_millis(2));
        } else {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    drop(current);
}

/// Renders at real-time pace into nowhere.
struct SilentClock {
    sr: u32,
    block: usize,
    buf: Vec<f32>,
    next: Instant,
}

impl SilentClock {
    fn new(sr: u32, block: usize) -> Self {
        SilentClock { sr, block, buf: vec![0.0; 2 * block], next: Instant::now() }
    }
    fn reset(&mut self) {
        self.next = Instant::now();
    }
    fn tick(&mut self, core: &SharedCore, health: &crate::health::Health) {
        let period = Duration::from_secs_f64(self.block as f64 / self.sr as f64);
        let now = Instant::now();
        if now.saturating_duration_since(self.next) > Duration::from_millis(200) {
            self.next = now; // don't try to catch up after a long gap
        }
        while self.next <= now {
            // [crashproof] the silent clock keeps the decks moving while the device is gone: a panic here would
            // end the output thread (and the watchdog with it), so catch it and count it like the callback does
            let mut c = core.take_blocking();
            // [perf] Timed controller events map against this block's scheduled time, not the
            // (bursty, 2 ms) moment the silent clock gets round to it.
            let late = Instant::now().saturating_duration_since(self.next).as_secs_f64();
            c.set_host_time(crate::state::host_seconds(crate::state::host_ticks()) - late);
            let buf = &mut self.buf;
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| c.render(buf))).is_err() {
                health.render_panics.fetch_add(1, Ordering::Relaxed);
            }
            self.next += period;
        }
    }
}

struct Live {
    stream: cpal::Stream,
    id: Option<String>,
}

fn device_key(d: &cpal::Device) -> Option<String> {
    use cpal::traits::DeviceTrait;
    match (d.id(), d.description()) {
        (Ok(id), _) => Some(format!("{id:?}")),
        (_, Ok(desc)) => Some(desc.name().to_string()),
        _ => None,
    }
}

fn default_id(shared: &OutputShared) -> Option<String> {
    use cpal::traits::HostTrait;
    if shared.test_no_device.load(Ordering::SeqCst) {
        return None;
    }
    let d = cpal::default_host().default_output_device()?;
    keyed(shared, &d)
}

fn keyed(shared: &OutputShared, d: &cpal::Device) -> Option<String> {
    if let Some(fake) = *shared.test_default.lock().unwrap_or_else(|e| e.into_inner()) {
        return Some(fake.to_string());
    }
    device_key(d)
}

fn probe_rate() -> Option<u32> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let d = cpal::default_host().default_output_device()?;
    d.default_output_config().ok().map(|c| c.sample_rate())
}

fn open(shared: &Arc<OutputShared>, core: &SharedCore, sr: u32, want_frames: Option<u32>) -> Result<(Live, OutputInfo), String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    if shared.test_no_device.load(Ordering::SeqCst) {
        return Err("no output device (test)".into());
    }
    let route = shared.route();
    core.take_blocking().set_bypass_fx(matches!(route, Route::External { .. }));
    let device = match &route {
        Route::Default => cpal::default_host().default_output_device().ok_or("no default output device")?,
        Route::External { device: want, .. } => {
            let want_l = want.to_lowercase();
            cpal::default_host()
                .output_devices()
                .map_err(|e| e.to_string())?
                .find(|d| d.description().map(|x| x.name().to_lowercase().contains(&want_l)).unwrap_or(false))
                .ok_or_else(|| format!("output device \"{want}\" not found"))?
        }
    };
    let pairs = match &route {
        Route::External { pairs, .. } => Some(pairs.clone()),
        Route::Default => None,
    };
    let name = device.description().map(|d| d.name().to_string()).ok();
    let id = keyed(shared, &device);
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let channels = supported.channels();
    let fmt = supported.sample_format();
    let mut buffer = cpal::BufferSize::Default;
    let mut buffer_frames = None;
    if let Some(want) = want_frames {
        if let cpal::SupportedBufferSize::Range { min, max } = supported.buffer_size() {
            let f = want.clamp(*min, *max);
            buffer = cpal::BufferSize::Fixed(f);
            buffer_frames = Some(f);
        }
    }
    // Engine rate first (no conversion on our side); the device's own rate as a fallback.
    let mut attempts = vec![(sr, buffer, buffer_frames), (sr, cpal::BufferSize::Default, None)];
    if supported.sample_rate() != sr {
        attempts.push((supported.sample_rate(), buffer, buffer_frames));
        attempts.push((supported.sample_rate(), cpal::BufferSize::Default, None));
    }
    let mut last_err = String::from("no attempt");
    for (dev_sr, mut bs, mut frames) in attempts {
        // [perf] High rates: never below the rate's minimum buffer.
        let mut note = None;
        if let (cpal::BufferSize::Fixed(f), cpal::SupportedBufferSize::Range { max, .. }) = (bs, supported.buffer_size()) {
            let rate = dev_sr.max(sr);
            let min = min_buffer_frames(rate).min(*max);
            if f < min {
                note = buffer_hint(rate, f);
                bs = cpal::BufferSize::Fixed(min);
                frames = Some(min);
            }
        }
        let config = cpal::StreamConfig { channels, sample_rate: dev_sr, buffer_size: bs };
        let r = match (fmt, pairs.clone()) {
            (cpal::SampleFormat::F32, None) => build::<f32>(&device, &config, core.clone(), sr, shared.clone()),
            (cpal::SampleFormat::I16, None) => build::<i16>(&device, &config, core.clone(), sr, shared.clone()),
            (cpal::SampleFormat::I32, None) => build::<i32>(&device, &config, core.clone(), sr, shared.clone()),
            (cpal::SampleFormat::F32, Some(p)) => build_ext::<f32>(&device, &config, core.clone(), sr, shared.clone(), p),
            (cpal::SampleFormat::I16, Some(p)) => build_ext::<i16>(&device, &config, core.clone(), sr, shared.clone(), p),
            (cpal::SampleFormat::I32, Some(p)) => build_ext::<i32>(&device, &config, core.clone(), sr, shared.clone(), p),
            (other, _) => return Err(format!("unsupported sample format {other}")),
        };
        match r {
            Ok(stream) => {
                stream.play().map_err(|e| e.to_string())?;
                let info = OutputInfo {
                    device: name,
                    buffer_frames: frames,
                    device_sample_rate: Some(dev_sr),
                    resampling: dev_sr != sr,
                    buffer_note: note,
                    ..Default::default()
                };
                return Ok((Live { stream, id }, info));
            }
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    core: SharedCore,
    engine_sr: u32,
    shared: Arc<OutputShared>,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + cpal::FromSample<f32> + Send + 'static,
{
    use cpal::traits::DeviceTrait;
    let ch = config.channels as usize;
    let mut tmp = vec![0f32; 2 * 4096];
    let mut rs = if config.sample_rate != engine_sr {
        Some(OutputResampler::new(engine_sr, config.sample_rate, 256))
    } else {
        None
    };
    let health = shared.health.clone(); // [rec]
    let health_err = shared.health.clone();
    let mut clk = crate::health::CallbackClock::new(config.sample_rate);
    device
        .build_output_stream(
            *config,
            move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
                let frames = data.len() / ch.max(1);
                clk.begin(&health, Some(info.timestamp().playback.as_nanos()), frames); // [rec]
                // try_lock: uncontended except for an instant during a device switch, and never
                // blocks the audio thread. On contention we output one buffer of silence.
                let mut guard = try_core(&core);
                if guard.is_none() {
                    clk.starved(&health); // [rec]
                }
                // [crashproof] A panic here would unwind into CoreAudio's C render proc and abort the app.
                // Catch it, play this buffer as silence and count it (the watchdog reports it). No
                // allocation on the normal path: catch_unwind is free unless something panics.
                let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut done = 0;
                while done < frames {
                    let n = (frames - done).min(4096);
                    let out = &mut tmp[..2 * n];
                    match guard.as_deref_mut() {
                        Some(c) => match rs.as_mut() {
                            Some(r) => r.fill(out, |b| c.render(b)),
                            None => {
                                // [perf] Timed controller events map against the device's own
                                // callback time (cpal's StreamInstant is host time on CoreAudio).
                                #[cfg(target_vendor = "apple")]
                                if done == 0 {
                                    c.set_host_time(info.timestamp().callback.as_nanos() as f64 * 1e-9);
                                }
                                c.render(out)
                            }
                        },
                        None => out.fill(0.0),
                    }
                    for f in 0..n {
                        let (l, r) = (tmp[2 * f], tmp[2 * f + 1]);
                        let o = &mut data[(done + f) * ch..(done + f + 1) * ch];
                        if ch == 1 {
                            o[0] = T::from_sample(0.5 * (l + r));
                        } else {
                            o[0] = T::from_sample(l);
                            o[1] = T::from_sample(r);
                            for s in o.iter_mut().skip(2) {
                                *s = T::from_sample(0.0);
                            }
                        }
                    }
                    done += n;
                }
                }))
                .is_ok();
                if !ok {
                    for s in data.iter_mut() {
                        *s = T::EQUILIBRIUM;
                    }
                    health.render_panics.fetch_add(1, Ordering::Relaxed);
                }
                clk.end(&health); // [rec]
            },
            move |e: cpal::Error| {
                use cpal::ErrorKind as K;
                match e.kind() {
                    K::Xrun => {
                        health_err.xruns.fetch_add(1, Ordering::Relaxed); // [rec]
                    }
                    K::RealtimeDenied | K::DeviceBusy => {}
                    _ => shared.request_reopen(&format!("stream error: {e}")),
                }
            },
            None,
        )
        .map_err(|e| e.to_string())
}

/// External-mixer stream: deck d's stem on channels `pairs[d]`, `pairs[d] + 1`.
fn build_ext<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    core: SharedCore,
    engine_sr: u32,
    shared: Arc<OutputShared>,
    pairs: Vec<usize>,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + cpal::FromSample<f32> + Send + 'static,
{
    use cpal::traits::DeviceTrait;
    let ch = config.channels as usize;
    // Decks in order while their pair fits (a 4-channel interface carries decks 1–2).
    let fit = pairs.iter().take_while(|&&p| p + 2 <= ch).count();
    if fit == 0 {
        return Err(format!("device has {ch} channels; deck pairs at {pairs:?} don't fit"));
    }
    let pairs: Vec<usize> = pairs[..fit].to_vec();
    const MAXF: usize = 4096;
    let mut mix = vec![0f32; 2 * MAXF];
    let nd = pairs.len().min(crate::command::DECKS);
    let mut st: Vec<Vec<f32>> = (0..nd).map(|_| vec![0f32; 2 * MAXF]).collect();
    let mut quad = vec![0f32; 2 * nd * MAXF];
    let mut rs = if config.sample_rate != engine_sr {
        Some(MultiResampler::new(engine_sr, config.sample_rate, 256, 2 * nd))
    } else {
        None
    };
    let health = shared.health.clone(); // [rec]
    let health_err = shared.health.clone();
    let mut clk = crate::health::CallbackClock::new(config.sample_rate);
    device
        .build_output_stream(
            *config,
            move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
                let frames = data.len() / ch.max(1);
                clk.begin(&health, Some(info.timestamp().playback.as_nanos()), frames); // [rec]
                let mut guard = try_core(&core);
                if guard.is_none() {
                    clk.starved(&health); // [rec]
                }
                // [crashproof] A panic here would unwind into CoreAudio's C render proc and abort the app.
                // Catch it, play this buffer as silence and count it (the watchdog reports it). No
                // allocation on the normal path: catch_unwind is free unless something panics.
                let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut done = 0;
                while done < frames {
                    let n = (frames - done).min(MAXF);
                    let w = 2 * nd;
                    let q = &mut quad[..w * n];
                    let mut render4 = |b: &mut [f32]| {
                        let m = b.len() / w;
                        match guard.as_deref_mut() {
                            Some(c) => {
                                let mut slices: [&mut [f32]; crate::command::DECKS] = Default::default();
                                for (i, v) in st.iter_mut().enumerate() {
                                    slices[i] = &mut v[..2 * m];
                                }
                                c.render_with_stems(&mut mix[..2 * m], Some(&mut slices[..nd]));
                                for f in 0..m {
                                    for d in 0..nd {
                                        b[w * f + 2 * d] = st[d][2 * f];
                                        b[w * f + 2 * d + 1] = st[d][2 * f + 1];
                                    }
                                }
                            }
                            None => b.fill(0.0),
                        }
                    };
                    match rs.as_mut() {
                        Some(r) => r.fill(q, render4),
                        None => render4(q),
                    }
                    for f in 0..n {
                        let o = &mut data[(done + f) * ch..(done + f + 1) * ch];
                        for s in o.iter_mut() {
                            *s = T::from_sample(0.0);
                        }
                        for d in 0..nd {
                            o[pairs[d]] = T::from_sample(q[w * f + 2 * d].clamp(-1.0, 1.0));
                            o[pairs[d] + 1] = T::from_sample(q[w * f + 2 * d + 1].clamp(-1.0, 1.0));
                        }
                    }
                    done += n;
                }
                }))
                .is_ok();
                if !ok {
                    for s in data.iter_mut() {
                        *s = T::EQUILIBRIUM;
                    }
                    health.render_panics.fetch_add(1, Ordering::Relaxed);
                }
                clk.end(&health); // [rec]
            },
            move |e: cpal::Error| {
                use cpal::ErrorKind as K;
                match e.kind() {
                    K::Xrun => {
                        health_err.xruns.fetch_add(1, Ordering::Relaxed); // [rec]
                    }
                    K::RealtimeDenied | K::DeviceBusy => {}
                    _ => shared.request_reopen(&format!("stream error: {e}")),
                }
            },
            None,
        )
        .map_err(|e| e.to_string())
}

/// N-channel version of [`OutputResampler`] (external-mixer mode). Preallocated; real-time safe.
pub struct MultiResampler {
    ch: usize,
    step: f64,
    frac: f64,
    hist: Vec<f32>,
    src: Vec<f32>,
    src_pos: usize,
    src_len: usize,
}

impl MultiResampler {
    pub fn new(from: u32, to: u32, block: usize, ch: usize) -> Self {
        MultiResampler {
            ch,
            step: from as f64 / to as f64,
            frac: 0.0,
            hist: vec![0.0; 4 * ch],
            src: vec![0.0; ch * block],
            src_pos: 0,
            src_len: 0,
        }
    }

    /// Fill `out` (interleaved, `ch` channels, device rate), pulling engine-rate audio.
    pub fn fill(&mut self, out: &mut [f32], mut source: impl FnMut(&mut [f32])) {
        let ch = self.ch;
        for f in 0..out.len() / ch {
            while self.frac >= 1.0 {
                if self.src_pos >= self.src_len {
                    source(&mut self.src);
                    self.src_len = self.src.len() / ch;
                    self.src_pos = 0;
                }
                self.hist.copy_within(ch.., 0);
                let at = 3 * ch;
                self.hist[at..at + ch].copy_from_slice(&self.src[ch * self.src_pos..ch * (self.src_pos + 1)]);
                self.src_pos += 1;
                self.frac -= 1.0;
            }
            let t = self.frac as f32;
            for c in 0..ch {
                out[ch * f + c] = hermite(self.hist[c], self.hist[ch + c], self.hist[2 * ch + c], self.hist[3 * ch + c], t);
            }
            self.frac += self.step;
        }
    }
}

/// Streaming rate converter for the output stage (engine rate → device rate), 4-point Hermite.
/// Preallocated; real-time safe. Only used when a device refuses the engine rate.
pub struct OutputResampler {
    step: f64,
    frac: f64,
    hist: [[f32; 2]; 4],
    src: Vec<f32>,
    src_pos: usize,
    src_len: usize,
}

impl OutputResampler {
    pub fn new(from: u32, to: u32, block: usize) -> Self {
        OutputResampler {
            step: from as f64 / to as f64,
            frac: 0.0,
            hist: [[0.0; 2]; 4],
            src: vec![0.0; 2 * block],
            src_pos: 0,
            src_len: 0,
        }
    }

    /// Fill `out` (interleaved stereo at the device rate), pulling engine-rate audio from `source`.
    pub fn fill(&mut self, out: &mut [f32], mut source: impl FnMut(&mut [f32])) {
        for f in 0..out.len() / 2 {
            while self.frac >= 1.0 {
                if self.src_pos >= self.src_len {
                    source(&mut self.src);
                    self.src_len = self.src.len() / 2;
                    self.src_pos = 0;
                }
                self.hist = [self.hist[1], self.hist[2], self.hist[3], [self.src[2 * self.src_pos], self.src[2 * self.src_pos + 1]]];
                self.src_pos += 1;
                self.frac -= 1.0;
            }
            let t = self.frac as f32;
            for c in 0..2 {
                out[2 * f + c] = hermite(self.hist[0][c], self.hist[1][c], self.hist[2][c], self.hist[3][c], t);
            }
            self.frac += self.step;
        }
    }
}

/// [crashproof] The audio thread's hold on the core: one atomic swap, never blocks. (A panic during a
/// render unwinds through `catch_unwind` inside the guard's scope; the guard puts the core back.)
#[inline]
fn try_core(core: &SharedCore) -> Option<CoreGuard<'_>> {
    core.take()
}

