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
//! [sw-bugs] A picked device that is listed but won't open (or opens and dies at once) gets `OPEN_TRIES` quick tries,
//! then the system default plays in its place. The picked one is checked on a helper thread with a silent stream,
//! less and less often, and music moves to it only once that check has opened it: a failed try is never heard.
//!
//! The stream always asks for the engine's sample rate (CoreAudio's default output unit and AAudio
//! both convert); if a device refuses, a small streaming resampler bridges the two rates.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use crate::core::{Core, CoreHandle};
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
    /// [audioout] CoreAudio UID of the device in use.
    pub uid: Option<String>,
    /// [audioout] The picked device is missing and the system default plays instead (plain English).
    pub fallback: Option<String>,
    /// [audioout] Live layout: master and phones pairs (0-based first channel); both None = the
    /// stereo headphone mix on channels 1–2.
    pub master_pair: Option<usize>,
    pub phones_pair: Option<usize>,
    pub channels: Option<u16>,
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
    /// The user's pick (`OutputPick`): by default the system default output with the headphone
    /// mix (master + cue) on its first two channels.
    #[default]
    Default,
    /// External-mixer mode (XDJ-AZ, DJMs, multichannel interfaces): the first output device whose
    /// name contains `device`, with each deck's own signal (no Summit EQ, filter, fader or
    /// crossfader) on its own stereo pair. `pairs[d]` is the first channel (0-based) of deck d's
    /// pair; other channels are silent.
    /// Decks whose pair doesn't fit the device's channels are left out.
    External { device: String, pairs: Vec<usize> },
}

/// [audioout] How the picked device's channels are used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OutputLayout {
    /// The headphone mix (master + cue, the cue-mix knob) on channels 1–2: Mac headphones/speakers.
    #[default]
    Stereo,
    /// Controller / interface: the master bus on `master`, `master + 1` and the headphone mix on
    /// `phones`, `phones + 1` (0-based first channels). DDJ-FLX10: master 0 (1–2), phones 2 (3–4).
    Split { master: usize, phones: usize },
}

/// [audioout] The output the user picked (used while the route is `Route::Default`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutputPick {
    /// CoreAudio UID, or a device name; None = follow the system default output.
    pub device: Option<String>,
    pub layout: OutputLayout,
}

/// [audioout] One output device (read-only enumeration).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct DeviceEntry {
    pub uid: String,
    pub name: String,
    pub channels: u16,
    pub is_default: bool,
}

/// [audioout] Controllers Summit knows: name match (case-insensitive substring) → default pairs.
pub const KNOWN_CONTROLLERS: &[(&str, usize, usize)] = &[("DDJ-FLX10", 0, 2)];

/// [audioout] The known controller this device name belongs to: (master, phones) first channels.
pub fn known_controller(name: &str) -> Option<(usize, usize)> {
    let n = name.to_lowercase();
    KNOWN_CONTROLLERS.iter().find(|(k, ..)| n.contains(&k.to_lowercase())).map(|&(_, m, p)| (m, p))
}

/// Where the sound goes on a device nobody picked a layout for (the system default): DJ gear with four or more outputs
/// has the room on 1-2 and the headphones on 3-4, so the headphone mix, with what is being cued, must not go to 1-2.
pub fn default_layout(name: &str, ch: usize) -> OutputLayout {
    const DJ_GEAR: [&str; 6] = ["DDJ", "XDJ", "CDJ", "DJM", "DJCONTROL", "TRAKTOR"];
    let n = name.to_uppercase();
    match known_controller(name) {
        Some((master, phones)) if ch >= 4 => OutputLayout::Split { master, phones },
        None if ch >= 4 && DJ_GEAR.iter().any(|g| n.contains(g)) => OutputLayout::Split { master: 0, phones: 2 },
        _ => OutputLayout::Stereo,
    }
}

/// [audioout] Which device of `list` the pick means: exact UID, then exact name, then a name that
/// contains it (case-insensitive). None for the system default (pick.device None) or when missing.
pub fn find_device<'a>(pick: &OutputPick, list: &'a [DeviceEntry]) -> Option<&'a DeviceEntry> {
    let want = pick.device.as_deref()?;
    let w = want.to_lowercase();
    list.iter()
        .find(|d| d.uid == want)
        .or_else(|| list.iter().find(|d| d.name.to_lowercase() == w))
        .or_else(|| list.iter().find(|d| d.name.to_lowercase().contains(&w)))
}

/// [audioout] Where master and phones go on a `ch`-channel device: pairs that don't fit are
/// dropped (None). Stereo → phones on 1–2 only (`master` None). Split on a device with fewer
/// than 4 channels, or with nothing fitting → the headphone mix on 1–2, so something is heard.
pub fn plan_layout(layout: OutputLayout, ch: usize) -> (Option<usize>, Option<usize>) {
    match layout {
        OutputLayout::Stereo => (None, Some(0)),
        // Fewer than 4 channels: no room for two pairs; the headphone mix plays.
        OutputLayout::Split { .. } if ch < 4 => (None, Some(0)),
        OutputLayout::Split { master, phones } => {
            let fits = |p: usize| p + 2 <= ch;
            let m = fits(master).then_some(master);
            let mut p = fits(phones).then_some(phones);
            if m == Some(master) && p == Some(master) {
                p = None; // same pair twice: master wins
            }
            if m.is_none() && p.is_none() {
                (None, Some(0))
            } else {
                (m, p)
            }
        }
    }
}

/// Clamp to `[-1.0, 1.0]`, replacing `NaN` / `±inf` with `0.0` so fallback `cpal` callbacks never emit non-finite samples.
#[inline]
fn clamp_finite(x: f32) -> f32 {
    if x.is_finite() { x.clamp(-1.0, 1.0) } else { 0.0 }
}

/// [audioout] One device frame from a frame of phones + master (both stereo): unused channels 0.
/// A 1-channel device gets mono phones (or master when only master is routed).
#[inline]
pub fn write_frame<T: cpal::SizedSample + cpal::FromSample<f32>>(o: &mut [T], plan: (Option<usize>, Option<usize>), phones: [f32; 2], master: [f32; 2]) {
    let ch = o.len();
    for s in o.iter_mut() {
        *s = T::from_sample(0.0);
    }
    if ch == 1 {
        let src = if plan.1.is_some() { phones } else { master };
        o[0] = T::from_sample(clamp_finite(0.5 * (src[0] + src[1])));
        return;
    }
    if let Some(m) = plan.0 {
        o[m] = T::from_sample(clamp_finite(master[0]));
        o[m + 1] = T::from_sample(clamp_finite(master[1]));
    }
    if let Some(p) = plan.1 {
        o[p] = T::from_sample(clamp_finite(phones[0]));
        o[p + 1] = T::from_sample(clamp_finite(phones[1]));
    }
}

/// [audioout] What the output thread should do about the pick on this poll (pure, for tests):
/// Some(reason) = reopen. `on_fallback`: the live stream is the system default standing in for
/// a missing pick; `live_uid`: the device the live stream is on.
pub fn pick_poll(pick: &OutputPick, list: &[DeviceEntry], live_uid: Option<&str>, on_fallback: bool) -> Option<String> {
    let want = pick.device.as_deref()?;
    // [sw-bugs] No device at all: the enumeration failed (`list_devices` returns an empty list then), not an unplug.
    // The stream plays on; if the device really is gone the watchdog reopens.
    if list.is_empty() {
        return None;
    }
    match find_device(pick, list) {
        Some(d) if on_fallback => Some(format!("{} is back", d.name)),
        Some(d) if live_uid.is_some_and(|u| u != d.uid) => Some(format!("switching to {}", d.name)),
        None if !on_fallback => Some(format!("{want} disconnected")),
        _ => None,
    }
}

/// [audioout] Output devices, read-only (CoreAudio enumeration; nothing is opened).
pub fn list_devices() -> Vec<DeviceEntry> {
    #[cfg(target_os = "macos")]
    {
        let list = crate::output_coreaudio::list_devices_macos();
        if !list.is_empty() {
            return list;
        }
    }
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    let def = host.default_output_device().and_then(|d| d.id().ok()).map(|i| i.id().to_string());
    let Ok(devs) = host.output_devices() else { return Vec::new() };
    devs.filter_map(|d| {
        let uid = d.id().ok()?.id().to_string();
        let name = d.description().ok()?.name().to_string();
        let channels = d
            .supported_output_configs()
            .ok()
            .and_then(|c| c.map(|x| x.channels()).max())
            .or_else(|| d.default_output_config().ok().map(|c| c.channels()))
            .unwrap_or(0);
        (channels > 0).then(|| DeviceEntry { is_default: def.as_deref() == Some(uid.as_str()), uid, name, channels })
    })
    .collect()
}

static INITIAL_PICK: Mutex<Option<OutputPick>> = Mutex::new(None);

/// [audioout] The pick the next engine starts with (set before creating it, so its first open
/// is already on the right device).
pub fn set_initial_pick(p: OutputPick) {
    *INITIAL_PICK.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
}
pub(crate) fn take_initial_pick() -> Option<OutputPick> {
    INITIAL_PICK.lock().unwrap_or_else(|e| e.into_inner()).take()
}

static INITIAL_PICK_RATE: AtomicU32 = AtomicU32::new(0);

/// [audit] The picked device's rate as it was last seen (0 = never): the next engine starts at it when that
/// device isn't connected yet, so a controller plugged in after Summit started plays without a second conversion.
pub fn set_initial_pick_rate(rate: u32) {
    INITIAL_PICK_RATE.store(rate, Ordering::SeqCst);
}
pub(crate) fn take_initial_pick_rate() -> u32 {
    INITIAL_PICK_RATE.swap(0, Ordering::SeqCst)
}

/// Shared between the output thread, the stream's error callback and the engine.
#[derive(Default)]
pub struct OutputShared {
    pub route: Mutex<Route>,
    /// [audioout] The user's device + layout, used while the route is `Route::Default`.
    pub pick: Mutex<OutputPick>,
    /// The picked device's rate as last seen by the app (0 = unknown); read once, for the engine's rate.
    pub pick_rate: AtomicU32,
    /// [audioout] Test hook: a fake device list for the pick poll (no hardware).
    test_devices: Mutex<Option<Vec<DeviceEntry>>>,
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
    /// [r35] The buffer to ask for: the user's size, and a raise after dropouts.
    pub buffer: crate::buffer::BufferChoice,
    /// [perf] Ends the output thread's wait (reopen requests, stop, a queued command while the device is stopped).
    pub wake: std::sync::OnceLock<Arc<crate::wake::OutputWake>>,
    /// Test hook: let the null output stop while nothing is loaded, after this long.
    test_idle: Mutex<Option<Duration>>,
    /// [sw-bugs] The pick changed: the output thread checks the new device before it leaves the playing one.
    repick: AtomicBool,
    /// [sw-bugs] Tests: fake devices instead of CoreAudio (`OutputDevice::Fake`).
    rig: std::sync::OnceLock<Arc<crate::output_fake::FakeRig>>,
    /// Guard ensuring at most one detached `perform-output-ask` HAL query thread is in flight at a time.
    hal_query_inflight: Arc<AtomicBool>,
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
    /// Let the null output stop when nothing has been loaded for this long (as the Mac's device does).
    IdleAfter(Duration),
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
    /// [audioout] Change the device / layout; reopened if the route is the user's pick.
    pub fn set_pick(&self, p: OutputPick) {
        let changed = {
            let mut cur = self.pick.lock().unwrap_or_else(|e| e.into_inner());
            let c = *cur != p;
            *cur = p;
            c
        };
        if changed && self.route() == Route::Default {
            self.repick.store(true, Ordering::SeqCst);
            self.wake_thread();
        }
    }
    pub fn pick(&self) -> OutputPick {
        self.pick.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    fn has_fake_hal(&self) -> bool {
        self.test_devices.lock().unwrap_or_else(|e| e.into_inner()).is_some()
            || self.test_default.lock().unwrap_or_else(|e| e.into_inner()).is_some()
            || self.rig.get().is_some()
    }
    fn devices(&self) -> Vec<DeviceEntry> {
        if let Some(d) = self.test_devices.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            return d;
        }
        if let Some(r) = self.rig.get() {
            return r.list();
        }
        self.health.hal_queries.fetch_add(1, Ordering::Relaxed);
        list_devices()
    }
    fn devices_bounded(&self, timeout: Duration) -> Option<Vec<DeviceEntry>> {
        if let Some(d) = self.test_devices.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            return Some(d);
        }
        if let Some(r) = self.rig.get() {
            return Some(r.list());
        }
        self.health.hal_queries.fetch_add(1, Ordering::Relaxed);
        within_guarded(&self.hal_query_inflight, timeout, list_devices)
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
        self.wake_thread();
    }
    /// [perf] Something is about to be loaded or played: start the device if it is stopped.
    pub fn poke(&self) {
        if let Some(w) = self.wake.get() {
            w.poke();
        }
    }
    /// [perf] End the output thread's wait now.
    pub fn wake_thread(&self) {
        if let Some(w) = self.wake.get() {
            w.waker.notify();
        }
    }
    /// The device is stopped because nothing is loaded (any command, load or recording starts it).
    pub fn suspended(&self) -> bool {
        self.wake.get().is_some_and(|w| w.suspended())
    }
    pub fn test_event(&self, e: OutputTestEvent) {
        match e {
            OutputTestEvent::StreamError => self.request_reopen("stream error: device not available (test)"),
            OutputTestEvent::FakeDefault(id) => *self.test_default.lock().unwrap_or_else(|e| e.into_inner()) = Some(id),
            OutputTestEvent::IdleAfter(d) => *self.test_idle.lock().unwrap_or_else(|e| e.into_inner()) = Some(d),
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

/// A stream's right to play the core. A device can take seconds to open, or never answer: it is opened on a thread of its
/// own, and what comes of it plays only once the output thread has let it in. One that comes too late (another output
/// plays or was picked by then) stays silent and is closed: never two outputs at once.
#[derive(Clone)]
pub(crate) struct Seat {
    core: SharedCore,
    pub(crate) shared: Arc<OutputShared>,
    st: Arc<SeatState>,
}

#[derive(Default)]
struct SeatState {
    live: AtomicBool,
    gone: AtomicBool,
    /// The stream before it is still being closed.
    closing: AtomicBool,
    /// It reported an error before it was let in.
    died: Mutex<Option<String>>,
    /// The device being opened: its key (`keyed`) and name, as soon as they are known.
    device: Mutex<(Option<String>, Option<String>)>,
}

impl Seat {
    fn new(core: SharedCore, shared: Arc<OutputShared>) -> Seat {
        Seat { core, shared, st: Default::default() }
    }
    /// It may play now. (Audio thread: three atomic loads.)
    #[inline]
    pub(crate) fn live(&self) -> bool {
        self.st.live.load(Ordering::Acquire) && !self.st.gone.load(Ordering::Acquire) && !self.shared.stop.load(Ordering::Relaxed)
    }
    /// The core, for this buffer: one atomic swap, never blocks.
    #[inline]
    pub(crate) fn take(&self) -> Option<CoreGuard<'_>> {
        self.core.take()
    }
    pub(crate) fn gone(&self) -> bool {
        self.st.gone.load(Ordering::SeqCst) || self.shared.stop.load(Ordering::SeqCst)
    }
    fn leave(&self) {
        self.st.gone.store(true, Ordering::SeqCst);
    }
    /// Let in. The error it had already, if any.
    fn enter(&self) -> Option<String> {
        self.st.live.store(true, Ordering::SeqCst);
        self.st.died.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
    /// Its stream reports an error: only the one that plays has the output opened again.
    pub(crate) fn error(&self, why: &str) {
        if self.gone() {
            return;
        }
        *self.st.died.lock().unwrap_or_else(|e| e.into_inner()) = Some(why.to_string());
        if self.st.live.load(Ordering::SeqCst) {
            if let Some(w) = self.st.died.lock().unwrap_or_else(|e| e.into_inner()).take() {
                self.shared.request_reopen(&w);
            }
        }
    }
}

/// Runs `f` on a thread of its own and waits up to `d` for it. None: it hasn't answered (it is left to itself).
fn within<R: Send + 'static>(d: Duration, f: impl FnOnce() -> R + Send + 'static) -> Option<R> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new().name("perform-output-ask".into()).spawn(move || drop(tx.send(f()))).ok()?;
    rx.recv_timeout(d).ok()
}

struct InflightGuard(Arc<AtomicBool>);
impl Drop for InflightGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Runs `f` on a worker thread only if no previous HAL query thread is still in flight.
/// Prevents unbounded detached thread storms when CoreAudio stops answering.
fn within_guarded<R: Send + 'static>(inflight: &Arc<AtomicBool>, d: Duration, f: impl FnOnce() -> R + Send + 'static) -> Option<R> {
    if inflight.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return None;
    }
    let guard = InflightGuard(inflight.clone());
    let (tx, rx) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("perform-output-ask".into())
        .spawn(move || {
            let _g = guard;
            drop(tx.send(f()));
        });
    if spawned.is_err() {
        return None;
    }
    rx.recv_timeout(d).ok()
}

fn hal_backoff_delay(failures: u32) -> Duration {
    const STEPS_MS: [u64; 4] = [500, 1000, 2000, 5000];
    Duration::from_millis(STEPS_MS[(failures as usize).min(STEPS_MS.len() - 1)])
}

/// How long the output thread waits for a device to open before the decks go on without sound (and the screen says so),
/// and after how long another output stands in for a picked one that hasn't answered.
const PATIENCE: Duration = Duration::from_millis(400);
const OPEN_STALL: Duration = Duration::from_secs(3);

type Opened = Result<(Live, OutputInfo), OpenError>;

/// A device being opened.
struct Opening {
    rx: mpsc::Receiver<Opened>,
    seat: Seat,
    since: Instant,
    /// Not the picked device, what plays in its place.
    stand_in: bool,
    /// Whether the system default is still the device being opened: asked on a thread too, one question at a time.
    look: Option<mpsc::Receiver<Option<String>>>,
    looked: Instant,
}

impl Opening {
    /// `old`: the stream before it, closed first (both on the same thread: closing can take as long).
    fn start(shared: &Arc<OutputShared>, core: &SharedCore, sr: u32, want: Option<u32>, stand_in: bool, old: Option<Arc<Stream>>) -> Opening {
        core.take_blocking().set_bypass_fx(matches!(shared.route(), Route::External { .. }));
        let seat = Seat::new(core.clone(), shared.clone());
        seat.st.closing.store(old.is_some(), Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        let (s, waker) = (seat.clone(), shared.wake.get().cloned());
        // (No thread to be had: the receiver sees a failed try.)
        let _ = std::thread::Builder::new().name("perform-output-open".into()).spawn(move || {
            drop(old);
            s.st.closing.store(false, Ordering::SeqCst);
            let _ = tx.send(open(&s, sr, want, stand_in)); // (nobody waits for it any more: closed here)
            if let Some(w) = waker {
                w.waker.notify();
            }
        });
        Opening { rx, seat, since: Instant::now(), stand_in, look: None, looked: Instant::now() }
    }
    fn result(&self, wait: Duration) -> Option<Opened> {
        match self.rx.recv_timeout(wait) {
            Ok(r) => Some(r),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(_) => Some(Err(OpenError { why: "the output could not be opened".into(), picked: false })),
        }
    }
    /// Nobody wants it any more: what it opens, now or in an hour, is closed again without a sound.
    fn abandon(self) {
        self.seat.leave();
        if let Ok(Ok((live, _))) = self.rx.try_recv() {
            let _ = std::thread::Builder::new().name("perform-output-close".into()).spawn(move || drop(live));
        }
    }
    fn stalls(&self) -> bool {
        self.since.elapsed() >= OPEN_STALL
    }
    fn closing(&self) -> bool {
        self.seat.st.closing.load(Ordering::SeqCst)
    }
    /// The Mac's default output is another device by now than the one that doesn't answer.
    fn default_moved(&mut self) -> bool {
        if let Some(rx) = &self.look {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return false,
                r => {
                    self.look = None;
                    let ours = self.seat.st.device.lock().unwrap_or_else(|e| e.into_inner()).0.clone();
                    return matches!((r, ours), (Ok(Some(now)), Some(ours)) if now != ours);
                }
            }
        }
        if self.looked.elapsed() >= Duration::from_millis(500) {
            self.looked = Instant::now();
            let (tx, rx) = mpsc::channel();
            let shared = self.seat.shared.clone();
            if std::thread::Builder::new().name("perform-output-ask".into()).spawn(move || drop(tx.send(default_id(&shared)))).is_ok() {
                self.look = Some(rx);
            }
        }
        false
    }
    /// What the screen says meanwhile.
    fn slow(&self) -> String {
        let name = self.seat.st.device.lock().unwrap_or_else(|e| e.into_inner()).1.clone();
        let name = name.or_else(|| match self.seat.shared.route() {
            Route::External { device, .. } => Some(device),
            Route::Default => self.seat.shared.pick().device.filter(|_| !self.stand_in),
        });
        format!("{} {SLOW}", name.unwrap_or_else(|| "The system output".into()))
    }
}

/// The app looks for these words (`PerfS.noOutput`).
const SLOW: &str = "is taking long to open";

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
    if let OutputDevice::Fake(r) = &cfg.device {
        let _ = shared.rig.set(r.clone());
    }
    let follow = cfg.device != OutputDevice::Null;
    // Engine rate: the default device's rate at start-up (the null rate otherwise). Fixed for the
    // engine's life: tracks are decoded at it.
    let sr = if follow {
        // (A driver that doesn't answer: the rate the picked device had last time, or the usual one.)
        let asked = shared.clone();
        let rate = within(PATIENCE, move || probe_rate(&asked)).unwrap_or_else(|| Some(shared.pick_rate.load(Ordering::SeqCst)).filter(|r| *r > 0));
        engine_rate(rate.unwrap_or(cfg.sample_rate.unwrap_or(48000)))
    } else {
        cfg.sample_rate.unwrap_or(48000)
    };
    let (mut core, handle) = Core::new(sr);
    core.set_output_limiter(true);
    let wake = handle.wake.clone();
    let rec = handle.rec.clone();
    let _ = shared.wake.set(wake.clone());
    let mut idle = IdleGate::default();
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
            if wake.suspended() {
                if wake.take_poke() || rec.armed() {
                    wake.resume();
                    clock.reset();
                } else {
                    wake.waker.wait(SUSPENDED_WAIT);
                }
                continue;
            }
            clock.tick(&core, &shared.health);
            let after = *shared.test_idle.lock().unwrap_or_else(|e| e.into_inner());
            if after.is_some_and(|a| idle.due(&wake, a)) {
                wake.suspend();
                continue;
            }
            std::thread::sleep(clock.until_next());
        }
        return;
    }

    let mut current: Option<Live> = None;
    // The device being opened, and the picked one that hasn't answered while another is opened in its place.
    let (mut opening, mut late): (Option<Opening>, Option<Opening>) = (None, None);
    let mut last_poll = Instant::now();
    let mut last_pick_poll = Instant::now();
    let mut hal_failures: u32 = 0;
    let mut hal_retry_at: Option<Instant> = None;
    let mut repick_retry_at: Option<Instant> = None;
    #[cfg(target_os = "macos")]
    let mut last_hal_gen = crate::output_coreaudio::hal_topology_gen();
    let mut last_try = Instant::now() - Duration::from_secs(10);
    let mut trouble = Trouble::default();
    let mut step_up = crate::buffer::StepUp::default(); // [r35]
    while !shared.stop.load(Ordering::SeqCst) {
        let mut why: Option<String> = None;
        #[cfg(target_os = "macos")]
        let (hal_gen, hal_changed, hal_ok) = {
            let g = crate::output_coreaudio::hal_topology_gen();
            (g, g != last_hal_gen, crate::output_coreaudio::hal_listeners_ok())
        };
        #[cfg(not(target_os = "macos"))]
        let (hal_gen, hal_changed, hal_ok) = (0u64, false, false);
        let fake_hal = shared.has_fake_hal();
        // [r35] Real dropouts + xruns keep coming: the next buffer size (crate::buffer).
        if let Some(live) = &current {
            let events = shared.health.dropouts.load(Ordering::Relaxed) + shared.health.xruns.load(Ordering::Relaxed);
            if step_up.look(Instant::now(), live.opened, events) {
                let (now, rate) = shared.info.lock().map(|i| (i.buffer_frames, i.device_sample_rate)).unwrap_or_default();
                why = now.or(cfg.buffer_frames).and_then(|f| shared.buffer.raise(f, rate.unwrap_or(sr)));
            }
        }
        if shared.reopen.swap(false, Ordering::SeqCst) {
            why = shared.reason.lock().ok().and_then(|mut r| r.take()).or(Some("stream error".into()));
        }
        // [perf] Nothing loaded: the device is stopped (no callbacks, no CoreAudio I/O, the Mac may
        // sleep). Started again by whatever comes first: a command, a load, a recording.
        if wake.suspended() && (why.is_some() || wake.take_poke() || rec.armed()) {
            wake.resume();
            idle = IdleGate::default();
            if let (Some(live), None) = (&current, &why) {
                shared.health.stream_opened();
                let s = live.stream.clone();
                match within(OPEN_STALL, move || s.play()) {
                    Some(Ok(())) => {}
                    Some(Err(e)) => why = Some(format!("the audio device didn't start again: {e}")),
                    None => why = Some("the audio device didn't start again: no answer".into()),
                }
            }
        }
        // [rec] watchdog: a stream that stopped calling back (device gone without an error) is reopened.
        if current.is_some() && why.is_none() && shared.health.stalled(crate::health::STALL_AFTER) {
            why = Some("watchdog: the audio device stopped responding".into());
            shared.health.mark_lost(why.as_deref().unwrap_or_default());
        }
        let want = shared.buffer.frames(cfg.buffer_frames);
        // [audioout] A picked device: reopen when it vanishes (onto the system default) and when it is back.
        let pick = shared.pick();
        // [sw-bugs] The pick changed. Another device: check that it opens first (the music plays on meanwhile).
        // The system default, another layout on the same device, or a device that isn't there: reopen now.
        let repick_due = shared.repick.swap(false, Ordering::SeqCst)
            || repick_retry_at.is_some_and(|t| Instant::now() >= t);
        if repick_due {
            repick_retry_at = None;
            trouble = Trouble::default();
            step_up = crate::buffer::StepUp::default();
            shared.buffer.forget_raise();
            if shared.route() == Route::Default && why.is_none() {
                // (Nothing plays: no need to ask, and the device that doesn't answer could hold up the list.)
                if current.is_some() {
                    match shared.devices_bounded(Duration::from_millis(500)) {
                        Some(list) => {
                            hal_failures = 0;
                            hal_retry_at = None;
                            let to = find_device(&pick, &list).cloned();
                            match (&current, to) {
                                (Some(live), Some(d)) if live.uid.as_deref() != Some(d.uid.as_str()) => trouble.moving_to = Some(d),
                                _ => why = Some("output device changed".into()),
                            }
                        }
                        None if pick.device.is_some() => {
                            // Keep the live healthy stream running when CoreAudio timed out; retry with backoff.
                            hal_failures = hal_failures.saturating_add(1);
                            let wait = hal_backoff_delay(hal_failures.saturating_sub(1));
                            repick_retry_at = Some(Instant::now() + wait);
                            hal_retry_at = repick_retry_at;
                            shared.health.record_diag("output", format!("repick HAL timeout; keeping live stream, retry in {}ms", wait.as_millis()));
                        }
                        None => why = Some("output device changed".into()),
                    }
                } else {
                    why = Some("output device changed".into());
                }
            }
        }
        if current.is_some() && why.is_none() && shared.route() == Route::Default {
            if let Some(d) = trouble.moving_to.clone() {
                match trouble.check(&shared, &d, sr, want) {
                    Some(true) => why = Some(format!("switching to {}", d.name)),
                    Some(false) if trouble.failed >= OPEN_TRIES => {
                        // It won't open: stay on what plays, say so, keep checking.
                        trouble.moving_to = None;
                        trouble.refused = true;
                        if let Some(live) = &mut current {
                            live.fallback = true;
                            let mut i = shared.info.lock().unwrap_or_else(|e| e.into_inner());
                            let on = i.device.clone().unwrap_or_else(|| "the last output".into());
                            i.fallback = Some(wont_open(&d.name, &on));
                            i.last_event = Some(format!("{} didn't open", d.name));
                        }
                    }
                    _ => {}
                }
            }
        }
        // [sw-bugs] Opened and still playing after a while: past trouble is forgotten.
        if current.as_ref().is_some_and(|l| !l.fallback && l.opened.elapsed() >= SETTLED) && trouble.moving_to.is_none() {
            trouble.failed = 0;
            trouble.wait = PROBE_FIRST;
        }
        let mut hal_queried = false;
        let mut hal_queries_ok = true;
        let backoff_ok = hal_retry_at.is_none_or(|t| Instant::now() >= t);
        let pick_due = backoff_ok && if fake_hal || !hal_ok {
            last_pick_poll.elapsed() >= Duration::from_millis(if current.as_ref().is_some_and(|l| l.fallback) { 1000 } else { 5000 })
        } else if current.as_ref().is_some_and(|l| l.fallback) {
            // Even in fallback on healthy macOS listeners, wake on topology edge with a gentle 5 s backstop.
            hal_changed || last_pick_poll.elapsed() >= Duration::from_millis(5000)
        } else {
            // Real macOS CoreAudio: zero steady-state HAL polling; wake only on topology notification (ADR-0014).
            hal_changed
        };
        if current.is_some()
            && why.is_none()
            && shared.route() == Route::Default
            && pick.device.is_some()
            && trouble.moving_to.is_none()
            && pick_due
        {
            last_pick_poll = Instant::now();
            hal_queried = true;
            if let Some(live) = &current {
                match shared.devices_bounded(Duration::from_millis(500)) {
                    Some(list) if !list.is_empty() || fake_hal => {
                        match find_device(&pick, &list) {
                            // [sw-bugs] It is there while another device plays: move once it has been seen to open.
                            Some(d) if live.uid.as_deref() != Some(d.uid.as_str()) => {
                                if !trouble.listed {
                                    trouble.wait = PROBE_FIRST; // plugged in again: check at once
                                    trouble.next = None;
                                }
                                trouble.listed = true;
                                if trouble.check(&shared, d, sr, want) == Some(true) {
                                    why = Some(format!("{} is back", d.name));
                                }
                            }
                            Some(_) => trouble.listed = true,
                            None => {
                                why = pick_poll(&pick, &list, live.uid.as_deref(), live.fallback);
                                if !list.is_empty() {
                                    trouble.listed = false;
                                    trouble.refused = false;
                                }
                            }
                        }
                    }
                    _ => {
                        hal_queries_ok = false;
                    }
                }
            }
        }
        let default_due = backoff_ok && if fake_hal || !hal_ok {
            last_poll.elapsed() >= Duration::from_millis(500)
        } else {
            hal_changed
        };
        if current.is_some()
            && why.is_none()
            && shared.route() == Route::Default
            && current.as_ref().is_some_and(|l| l.follows && (pick.device.is_none() || l.fallback))
            && default_due
        {
            last_poll = Instant::now();
            hal_queried = true;
            if let Some(live) = &current {
                if let Some(now) = default_id_bounded(&shared, Duration::from_millis(500)) {
                    if now != live.id {
                        why = Some(match &now {
                            Some(_) => "default output device changed".into(),
                            None => "no default output device".into(),
                        });
                    }
                } else {
                    hal_queries_ok = false;
                }
            }
        }
        if hal_queried {
            if hal_queries_ok {
                hal_failures = 0;
                hal_retry_at = None;
            } else {
                hal_failures = hal_failures.saturating_add(1);
                hal_retry_at = Some(Instant::now() + hal_backoff_delay(hal_failures.saturating_sub(1)));
            }
        }
        #[cfg(target_os = "macos")]
        if hal_changed && hal_queried && hal_queries_ok {
            last_hal_gen = hal_gen;
        }
        if why.is_none() && pick.device.is_none() && shared.route() == Route::Default && opening.as_mut().is_some_and(|o| o.default_moved()) {
            why = Some("default output device changed".into());
        }
        let mut old_stream = None;
        if let Some(w) = &why {
            shared.health.mark_lost(w); // [rec] (default device changed / gone)
            // Something newer is wanted: what is still being opened never plays.
            opening.take().into_iter().chain(late.take()).for_each(Opening::abandon);
            if let Some(old) = current.take() {
                old.seat.leave(); // it doesn't play from here on, however long closing it takes
                // [sw-bugs] The picked device's stream died (or never played) right after it opened: that counts
                // as a failed try, else a device that opens and stays silent was reopened for ever.
                if !old.fallback && pick.device.is_some() && old.opened.elapsed() < SETTLED && old.uid.is_some() {
                    let still = shared
                        .devices_bounded(Duration::from_millis(500))
                        .is_some_and(|list| find_device(&pick, &list).is_some_and(|d| Some(d.uid.as_str()) == old.uid.as_deref()));
                    if still && (w.starts_with("watchdog") || w.starts_with("stream error")) {
                        trouble.fail();
                    }
                }
                old_stream = Some(old.stream); // closed before the new one is opened
            }
            trouble.moving_to = None;
            // [sw-bugs] The new stream runs: not "stopped because nothing is loaded" (the idle clock starts again).
            wake.resume();
            idle = IdleGate::default();
        }
        let again = if pick.device.is_some() && trouble.failed > 0 { OPEN_RETRY } else { Duration::from_millis(500) };
        let mut got = None;
        if current.is_none() && opening.is_none() && late.is_none() && (why.is_some() || last_try.elapsed() >= again) {
            last_try = Instant::now();
            let o = Opening::start(&shared, &core, sr, want, trouble.refused, old_stream.take());
            got = o.result(PATIENCE);
            opening = Some(o);
        } else if let Some(o) = &opening {
            got = o.result(Duration::ZERO);
            if got.is_none() && o.stalls() && o.closing() {
                // The old stream doesn't close: it is silent, and the new one doesn't wait for it any longer.
                let refused = o.stand_in;
                opening.take().into_iter().for_each(Opening::abandon);
                opening = Some(Opening::start(&shared, &core, sr, want, refused, None));
            } else if got.is_none() && o.stalls() && !o.stand_in && late.is_none() && pick.device.is_some() && shared.route() == Route::Default {
                // The picked device doesn't answer: another one plays now. If there is none, this one still may.
                trouble.failed = OPEN_TRIES - 1;
                trouble.fail();
                late = opening.take();
                opening = Some(Opening::start(&shared, &core, sr, want, true, None));
            }
        }
        if matches!(&got, Some(Err(e)) if e.picked) {
            trouble.fail();
            if trouble.refused {
                // the last try failed: the default plays now
                let o = Opening::start(&shared, &core, sr, want, true, None);
                got = o.result(PATIENCE);
                opening = Some(o);
            }
        }
        if got.is_none() {
            if let Some(r) = late.as_ref().and_then(|l| l.result(Duration::ZERO)) {
                // It did open after all, and nothing plays in its place yet. (Or it failed: the stand-in goes on.)
                match r {
                    Ok(_) => {
                        opening.take().into_iter().for_each(Opening::abandon);
                        opening = late.take();
                        trouble = Trouble::default();
                        got = Some(r);
                    }
                    Err(_) => late = None,
                }
            }
        }
        if let Some(r) = got {
            let seat = opening.take().map(|o| o.seat);
            match r {
                Ok((live, info)) => {
                    late.take().into_iter().for_each(Opening::abandon);
                    let n = shared.opens.fetch_add(1, Ordering::SeqCst);
                    let mut i = shared.info.lock().unwrap_or_else(|e| e.into_inner());
                    let switches = if n == 0 { 0 } else { i.switches + 1 };
                    *i = OutputInfo { switches, last_event: why.clone().or(i.last_event.clone()), buffer_note: info.buffer_note.clone().or(shared.buffer.note()), ..info };
                    drop(i);
                    shared.health.stream_opened(); // [rec]
                    if let Some(e) = seat.and_then(|s| s.enter()) {
                        shared.request_reopen(&e);
                    }
                    current = Some(live);
                    clock.reset();
                }
                Err(OpenError { why: e, picked }) => {
                    // [sw-bugs] Nothing to stand in either: one more try of the picked device next time.
                    if !picked && trouble.refused && late.is_none() {
                        trouble.refused = false;
                        trouble.failed = OPEN_TRIES - 1;
                    }
                    let mut i = shared.info.lock().unwrap_or_else(|e| e.into_inner());
                    i.device = None;
                    i.buffer_frames = None;
                    i.device_sample_rate = None;
                    i.resampling = false;
                    i.error = Some(late.as_ref().map_or(e, |l| l.slow()));
                    if why.is_some() {
                        i.last_event = why.clone();
                    }
                }
            }
        } else if let Some(o) = late.as_ref().or(opening.as_ref()) {
            // Still at it: the decks go on without sound, and the screen says what they wait for.
            let slow = o.slow();
            let mut i = shared.info.lock().unwrap_or_else(|e| e.into_inner());
            if i.error.as_ref() != Some(&slow) {
                let last_event = why.clone().or(i.last_event.clone());
                *i = OutputInfo { switches: i.switches, last_event, error: Some(slow), ..Default::default() };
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
            wake.waker.wait(clock.until_next());
        } else if wake.suspended() {
            wake.waker.wait(SUSPENDED_WAIT);
        } else {
            // Only on the plain system output: a mixer or controller may show (or click at) a stream
            // that comes and goes, and it is there because someone is about to play.
            let plain = CAN_SUSPEND && shared.route() == Route::Default && shared.pick().device.is_none();
            let after = shared.test_idle.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or(crate::wake::IDLE_AFTER);
            if plain && idle.due(&wake, after) && wake.suspend() {
                if let Some(live) = &current {
                    // A paused stream sends no callbacks: the watchdog must not call that a stall.
                    let s = live.stream.clone();
                    match within(OPEN_STALL, move || s.pause()).unwrap_or(Err("no answer".into())) {
                        Ok(()) => shared.health.stream_paused(),
                        Err(_) => wake.resume(), // keeps running, as before
                    }
                }
                continue;
            }
            wake.waker.wait(Duration::from_millis(100));
        }
    }
    opening.into_iter().chain(late).for_each(Opening::abandon);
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
    /// [perf] How long to sleep: until the next block is due (it was a 2 ms poll).
    fn until_next(&self) -> Duration {
        self.next.saturating_duration_since(Instant::now()).clamp(Duration::from_micros(200), Duration::from_millis(20))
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
            c.set_device_latency(None);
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

/// Callback to ear, as CoreAudio reports it: the device's buffer, latency and safety offset.
#[inline]
fn latency_of(info: &cpal::OutputCallbackInfo) -> Option<f64> {
    let t = info.timestamp();
    let ns = t.playback.as_nanos() as f64 - t.callback.as_nanos() as f64;
    (ns > 0.0).then_some(ns * 1e-9)
}

/// Whether the device may be stopped while nothing is loaded.
const CAN_SUSPEND: bool = cfg!(target_os = "macos");
/// While stopped, the thread only looks for a recording being armed and for a new default device.
const SUSPENDED_WAIT: Duration = Duration::from_millis(250);

/// [sw-bugs] Quick tries before a picked device that won't open is given up for now, and the pause between them
/// (nothing sounds meanwhile when it is the device that was playing).
const OPEN_TRIES: u32 = 3;
const OPEN_RETRY: Duration = Duration::from_millis(150);
/// A stream that lived this long counts as working.
const SETTLED: Duration = Duration::from_secs(5);
/// Between checks of a device that won't open: doubled after each failure.
const PROBE_FIRST: Duration = Duration::from_secs(2);
const PROBE_MAX: Duration = Duration::from_secs(30);

fn wont_open(want: &str, on: &str) -> String {
    format!("{want} won't open: playing on {on} until it does")
}

/// [sw-bugs] What is wrong with the picked device, and the check whether it opens now.
struct Trouble {
    /// Failed tries in a row (opens, checks while moving to it, streams that died at once).
    failed: u32,
    /// Given up for now: the system default plays instead.
    refused: bool,
    /// Was in the device list at the last look.
    listed: bool,
    /// The user just picked this device: checked before the playing one is left.
    moving_to: Option<DeviceEntry>,
    running: Option<(String, mpsc::Receiver<bool>, Instant)>,
    next: Option<Instant>,
    wait: Duration,
}

impl Default for Trouble {
    fn default() -> Self {
        Trouble { failed: 0, refused: false, listed: true, moving_to: None, running: None, next: None, wait: PROBE_FIRST }
    }
}

impl Trouble {
    fn fail(&mut self) {
        self.failed += 1;
        if self.failed >= OPEN_TRIES {
            self.refused = true;
            self.next = Some(Instant::now() + self.wait);
        }
    }
    /// Starts a check when one is due; its result once. Never waits: opening a sick device can take seconds.
    fn check(&mut self, shared: &Arc<OutputShared>, d: &DeviceEntry, sr: u32, frames: Option<u32>) -> Option<bool> {
        if let Some((uid, rx, since)) = &self.running {
            let ok = match rx.try_recv() {
                Ok(ok) => ok,
                Err(mpsc::TryRecvError::Empty) => {
                    // No answer: it counts as one that won't open, until this check comes back after all.
                    if self.moving_to.is_some() && since.elapsed() >= OPEN_STALL {
                        self.failed = OPEN_TRIES;
                        return Some(false);
                    }
                    return None;
                }
                Err(mpsc::TryRecvError::Disconnected) => false,
            };
            let same = *uid == d.uid;
            self.running = None;
            if !same {
                return None; // it was for another pick
            }
            if ok {
                if self.refused || self.failed > 0 {
                    self.failed = OPEN_TRIES - 1; // after trouble, one real try: if that fails after all, back at once
                }
                self.refused = false;
                self.wait = (self.wait * 2).min(PROBE_MAX); // forgotten once the stream has settled
                return Some(true);
            }
            if self.moving_to.is_some() {
                self.failed += 1;
            }
            if self.moving_to.is_some() && self.failed < OPEN_TRIES {
                self.next = Some(Instant::now() + OPEN_RETRY);
            } else {
                self.next = Some(Instant::now() + self.wait);
                self.wait = (self.wait * 2).min(PROBE_MAX);
            }
            return Some(false);
        }
        if self.next.is_some_and(|t| Instant::now() < t) {
            return None;
        }
        let (tx, rx) = mpsc::channel();
        let (sh, uid, waker) = (shared.clone(), d.uid.clone(), shared.wake.get().cloned());
        let started = std::thread::Builder::new().name("perform-output-check".into()).spawn(move || {
            let ok = opens(&sh, &uid, sr, frames);
            let _ = tx.send(ok);
            if let Some(w) = waker {
                w.waker.notify();
            }
        });
        if started.is_ok() {
            self.running = Some((d.uid.clone(), rx, Instant::now()));
        }
        None
    }
}

/// [sw-bugs] Does this device open and ask for audio? A stream of silence, closed again. Never touches the core.
fn opens(shared: &OutputShared, uid: &str, sr: u32, want_frames: Option<u32>) -> bool {
    #[cfg(target_os = "macos")]
    if shared.rig.get().is_none() {
        return crate::output_coreaudio::probe_device(uid, sr, want_frames);
    }
    use cpal::traits::{DeviceTrait, StreamTrait};
    let Some(dev) = Dev::by_uid(shared, uid) else { return false };
    let d = match dev {
        Dev::Fake(rig, d) => {
            let ok = rig.answer(&d.uid) == crate::output_fake::FakeOpen::Works;
            rig.note(crate::output_fake::FakeEvent::Probe(d.uid.clone(), ok));
            return ok;
        }
        Dev::Real(d) => d,
    };
    let Ok(supported) = d.default_output_config() else { return false };
    let called = Arc::new(AtomicBool::new(false));
    fn silent<T: cpal::SizedSample + Send + 'static>(d: &cpal::Device, c: cpal::StreamConfig, called: Arc<AtomicBool>) -> Option<cpal::Stream> {
        d.build_output_stream(
            c,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                data.fill(T::EQUILIBRIUM);
                called.store(true, Ordering::Relaxed);
            },
            |_| {},
            None,
        )
        .ok()
    }
    for (rate, buffer, _) in stream_attempts(&supported, sr, want_frames) {
        let config = cpal::StreamConfig { channels: supported.channels(), sample_rate: rate, buffer_size: buffer };
        let s = match supported.sample_format() {
            cpal::SampleFormat::F32 => silent::<f32>(&d, config, called.clone()),
            cpal::SampleFormat::I16 => silent::<i16>(&d, config, called.clone()),
            cpal::SampleFormat::I32 => silent::<i32>(&d, config, called.clone()),
            _ => None,
        };
        let Some(s) = s else { continue };
        if s.play().is_err() {
            continue;
        }
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(1000) {
            if called.load(Ordering::Relaxed) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    false
}

/// [perf] How long nothing has been loaded, sounding or queued.
#[derive(Default)]
struct IdleGate {
    since: Option<Instant>,
}

impl IdleGate {
    fn due(&mut self, w: &crate::wake::OutputWake, after: Duration) -> bool {
        if w.take_poke() || !w.empty.load(Ordering::SeqCst) {
            self.since = None;
            return false;
        }
        self.since.get_or_insert_with(Instant::now).elapsed() >= after
    }
}

enum Stream {
    #[cfg(target_os = "macos")]
    Hal(crate::output_coreaudio::HalStream),
    Real(cpal::Stream),
    Fake(crate::output_fake::FakeStream),
}

impl Stream {
    fn play(&self) -> Result<(), String> {
        match self {
            #[cfg(target_os = "macos")]
            Stream::Hal(s) => s.play(),
            Stream::Real(s) => cpal::traits::StreamTrait::play(s).map_err(|e| e.to_string()),
            Stream::Fake(s) => s.play(),
        }
    }
    fn pause(&self) -> Result<(), String> {
        match self {
            #[cfg(target_os = "macos")]
            Stream::Hal(s) => s.pause(),
            Stream::Real(s) => cpal::traits::StreamTrait::pause(s).map_err(|e| e.to_string()),
            Stream::Fake(s) => {
                s.pause();
                Ok(())
            }
        }
    }
}

struct Live {
    stream: Arc<Stream>,
    seat: Seat,
    id: Option<String>,
    /// [audioout] CoreAudio UID of the device, and whether it stands in for a missing pick.
    uid: Option<String>,
    fallback: bool,
    /// [sw-bugs] It is open as the system default: a new default moves it.
    follows: bool,
    opened: Instant,
}

/// [sw-bugs] An output device: CoreAudio's, or a fake one in tests.
enum Dev {
    Real(cpal::Device),
    Fake(Arc<crate::output_fake::FakeRig>, crate::output_fake::FakeDevice),
}

impl Dev {
    fn by_uid(shared: &OutputShared, uid: &str) -> Option<Dev> {
        use cpal::traits::{DeviceTrait, HostTrait};
        if let Some(r) = shared.rig.get() {
            r.hang();
            return r.device(uid).map(|d| Dev::Fake(r.clone(), d));
        }
        cpal::default_host().output_devices().ok()?.find(|d| d.id().ok().is_some_and(|i| i.id() == uid)).map(Dev::Real)
    }
    fn system_default(shared: &OutputShared) -> Option<Dev> {
        use cpal::traits::HostTrait;
        if let Some(r) = shared.rig.get() {
            r.hang();
            return r.default_device().map(|d| Dev::Fake(r.clone(), d));
        }
        cpal::default_host().default_output_device().map(Dev::Real)
    }
    fn name(&self) -> Option<String> {
        use cpal::traits::DeviceTrait;
        match self {
            Dev::Real(d) => d.description().map(|x| x.name().to_string()).ok(),
            Dev::Fake(_, d) => Some(d.name.clone()),
        }
    }
    fn channels(&self) -> usize {
        use cpal::traits::DeviceTrait;
        match self {
            Dev::Real(d) => d.default_output_config().map(|c| c.channels() as usize).unwrap_or(2),
            Dev::Fake(_, d) => d.channels as usize,
        }
    }
    fn uid(&self) -> Option<String> {
        use cpal::traits::DeviceTrait;
        match self {
            Dev::Real(d) => d.id().ok().map(|i| i.id().to_string()),
            Dev::Fake(_, d) => Some(d.uid.clone()),
        }
    }
}

struct OpenError {
    why: String,
    /// [sw-bugs] It was the picked device that didn't open.
    picked: bool,
}

fn device_key(d: &cpal::Device) -> Option<String> {
    use cpal::traits::DeviceTrait;
    if let Ok(id) = d.id() {
        return Some(id.id().to_string());
    }
    d.description().ok().map(|desc| desc.name().to_string())
}

fn default_id_bounded(shared: &OutputShared, timeout: Duration) -> Option<Option<String>> {
    if shared.test_no_device.load(Ordering::SeqCst) {
        return Some(None);
    }
    if let Some(fake) = *shared.test_default.lock().unwrap_or_else(|e| e.into_inner()) {
        return Some(Some(fake.to_string()));
    }
    if let Some(r) = shared.rig.get() {
        r.hang();
        return Some(r.default_device().map(|d| d.uid));
    }
    #[cfg(target_os = "macos")]
    {
        shared.health.hal_queries.fetch_add(1, Ordering::Relaxed);
        return within_guarded(&shared.hal_query_inflight, timeout, crate::output_coreaudio::default_uid_macos);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = timeout;
        Some(keyed(shared, &Dev::system_default(shared)?))
    }
}

fn default_id(shared: &OutputShared) -> Option<String> {
    if shared.test_no_device.load(Ordering::SeqCst) {
        return None;
    }
    if let Some(fake) = *shared.test_default.lock().unwrap_or_else(|e| e.into_inner()) {
        return Some(fake.to_string());
    }
    if let Some(r) = shared.rig.get() {
        r.hang();
        return r.default_device().map(|d| d.uid);
    }
    #[cfg(target_os = "macos")]
    {
        shared.health.hal_queries.fetch_add(1, Ordering::Relaxed);
        return crate::output_coreaudio::default_uid_macos();
    }
    #[cfg(not(target_os = "macos"))]
    keyed(shared, &Dev::system_default(shared)?)
}

fn keyed(shared: &OutputShared, d: &Dev) -> Option<String> {
    if let Some(fake) = *shared.test_default.lock().unwrap_or_else(|e| e.into_inner()) {
        return Some(fake.to_string());
    }
    match d {
        Dev::Real(d) => device_key(d),
        Dev::Fake(_, d) => Some(d.uid.clone()),
    }
}

/// The engine's rate for a device running at `device` Hz. It lasts for the engine's life and every
/// track is decoded at it, so a passing low rate must not stick: AirPods in a call report 16 or
/// 24 kHz, and starting then used to leave the whole set at telephone quality. Above 96 kHz the
/// engine runs at half the rate (the same clock family): four times the work for nothing audible.
pub fn engine_rate(device: u32) -> u32 {
    match device {
        0..=44_099 => 48_000,
        44_100..=96_000 => device,
        _ if device % 44_100 == 0 => 88_200,
        _ => 96_000,
    }
}

/// The current rate of the device the engine is about to open: the picked one if it is there.
fn probe_rate(shared: &OutputShared) -> Option<u32> {
    use cpal::traits::DeviceTrait;
    let pick = shared.pick();
    let picked = pick.device.as_ref().and_then(|_| {
        let list = shared.devices_bounded(Duration::from_millis(500))?;
        Dev::by_uid(shared, &find_device(&pick, &list)?.uid)
    });
    // The picked device isn't there (yet): its rate as last seen, for when it is plugged in.
    let seen = shared.pick_rate.load(Ordering::SeqCst);
    if picked.is_none() && pick.device.is_some() && seen > 0 {
        return Some(seen);
    }
    match picked.or_else(|| Dev::system_default(shared))? {
        Dev::Real(d) => d.default_output_config().ok().map(|c| c.sample_rate()),
        Dev::Fake(_, d) => Some(d.rate),
    }
}

/// What to ask a device for, in order. When the device runs at another rate (e.g. Bluetooth headphones
/// at 44.1/24 kHz while the engine is at 48 kHz), try its native rate and default buffer first so we
/// do not force a rate change or small fixed buffer on it.
fn stream_attempts(supported: &cpal::SupportedStreamConfig, sr: u32, want_frames: Option<u32>) -> Vec<(u32, cpal::BufferSize, Option<u32>)> {
    let mut buffer = cpal::BufferSize::Default;
    let mut buffer_frames = None;
    if let Some(want) = want_frames {
        if let cpal::SupportedBufferSize::Range { min, max } = supported.buffer_size() {
            let f = want.clamp(*min, *max);
            buffer = cpal::BufferSize::Fixed(f);
            buffer_frames = Some(f);
        }
    }
    if supported.sample_rate() != sr {
        vec![
            (supported.sample_rate(), cpal::BufferSize::Default, None),
            (supported.sample_rate(), buffer, buffer_frames),
            (sr, buffer, buffer_frames),
            (sr, cpal::BufferSize::Default, None),
        ]
    } else {
        vec![(sr, buffer, buffer_frames), (sr, cpal::BufferSize::Default, None)]
    }
}

#[cfg(target_os = "macos")]
fn compute_hal_buffer(
    geom: crate::output_coreaudio::DeviceGeometry,
    dev_ch: u16,
    engine_sr: u32,
    want_frames: Option<u32>,
    is_external: bool,
) -> (Option<u32>, Option<String>) {
    let forced = std::env::var("SUMMIT_FORCE_BUFFER_FRAMES")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|&v| v > 0);
    let mut want = forced.or(want_frames);
    let mut note = None;
    let rate = geom.sample_rate.max(engine_sr);
    if forced.is_none() {
        // Never silently override an explicit user buffer size choice with a safety floor.
        if want.is_none() {
            let is_usb_multich = geom.is_usb() && dev_ch >= 4;
            if let Some(floor) = crate::buffer::usb_safe_floor(geom.safety_plus_latency(), is_usb_multich, is_external) {
                let base = crate::buffer::DEFAULT_FRAMES;
                if base < floor {
                    let clamped = if geom.max_buffer_frames > 0 { floor.min(geom.max_buffer_frames) } else { floor };
                    if clamped > base {
                        want = Some(clamped);
                        note = Some(format!(
                            "Audio buffer raised to {clamped} frames ({:.1} ms) for high-latency audio device margin",
                            clamped as f64 * 1000.0 / rate.max(1) as f64
                        ));
                    }
                }
            }
        }
        if let Some(f) = want {
            let mut min = min_buffer_frames(rate);
            if geom.max_buffer_frames > 0 {
                min = min.min(geom.max_buffer_frames);
            }
            if f < min {
                note = buffer_hint(rate, f);
                want = Some(min);
            }
        }
    }
    (want, note)
}

/// `refused`: the picked device won't open for now; the system default plays in its place.
/// On a thread of its own (`Opening`): any of these calls can hang in a driver.
fn open(seat: &Seat, sr: u32, want_frames: Option<u32>, refused: bool) -> Result<(Live, OutputInfo), OpenError> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let shared = &seat.shared;
    let other = |why: String| OpenError { why, picked: false };
    if shared.test_no_device.load(Ordering::SeqCst) {
        return Err(other("no output device (test)".into()));
    }
    let route = shared.route();
    #[cfg(target_os = "macos")]
    if let Route::External { device: want, pairs } = &route {
        if shared.rig.get().is_none() {
            if let Some(dev_id) = crate::output_coreaudio::find_device_id(Some(want)) {
                let geom = crate::output_coreaudio::device_geometry(dev_id);
                let dev_ch = crate::output_coreaudio::output_channels(dev_id).unwrap_or(0);
                let (hal_want, hal_note) = compute_hal_buffer(geom, dev_ch, sr, want_frames, true);
                let dev_uid = crate::output_coreaudio::device_uid(dev_id);
                let dev_name = crate::output_coreaudio::device_name(dev_id);
                let dev_id_key = (*shared.test_default.lock().unwrap_or_else(|e| e.into_inner()))
                    .map(str::to_string)
                    .or_else(|| dev_uid.clone());
                *seat.st.device.lock().unwrap_or_else(|e| e.into_inner()) = (dev_id_key.clone(), dev_name.clone());
                if seat.gone() {
                    return Err(other("another output was chosen meanwhile".into()));
                }
                match crate::output_coreaudio::open_hal_stream(
                    dev_id,
                    seat.clone(),
                    sr,
                    hal_want,
                    OutputLayout::Stereo,
                    Some(pairs.clone()),
                ) {
                    Ok((hal_stream, hal_info)) => {
                        let stream = Stream::Hal(hal_stream);
                        if seat.gone() {
                            return Err(other("another output was chosen meanwhile".into()));
                        }
                        stream.play().map_err(|why| OpenError { why, picked: false })?;
                        let live = Live {
                            stream: Arc::new(stream),
                            seat: seat.clone(),
                            id: dev_id_key,
                            uid: dev_uid.or(Some(hal_info.uid)),
                            fallback: false,
                            follows: true,
                            opened: Instant::now(),
                        };
                        let info = OutputInfo {
                            device: dev_name.or(Some(hal_info.device_name)),
                            buffer_frames: Some(hal_info.buffer_frames),
                            device_sample_rate: Some(hal_info.device_sample_rate),
                            resampling: hal_info.device_sample_rate != sr,
                            buffer_note: hal_note,
                            uid: live.uid.clone(),
                            channels: Some(hal_info.channels),
                            ..Default::default()
                        };
                        return Ok((live, info));
                    }
                    Err(e) => eprintln!("output: CoreAudio HAL external open failed ({e}), falling back to cpal"),
                }
            }
        }
    }
    // [audioout] The user's pick: that device (by UID or name) with its layout; when it is missing,
    // the system default with the plain headphone mix, and say so.
    let pick = shared.pick();
    #[cfg(target_os = "macos")]
    if matches!(&route, Route::Default) && shared.rig.get().is_none() {
        let list = if pick.device.is_some() {
            shared.devices_bounded(Duration::from_millis(500)).unwrap_or_default()
        } else {
            Vec::new()
        };
        let entry = find_device(&pick, &list);
        let mut hal_layout = pick.layout;
        let mut hal_fallback: Option<String> = None;
        let mut hal_follows = true;
        let resolved: Option<(u32, Option<String>, Option<String>)> = match (entry, &pick.device) {
            (Some(e), _) if !refused => {
                hal_follows = false;
                crate::output_coreaudio::find_device_id(Some(&e.uid))
                    .map(|id| (id, Some(e.uid.clone()), Some(e.name.clone())))
            }
            (Some(e), _) => {
                hal_layout = OutputLayout::Stereo;
                let def_id = crate::output_coreaudio::find_device_id(None);
                let def_uid = def_id.and_then(crate::output_coreaudio::device_uid);
                let stand_in = if def_uid.as_deref() != Some(e.uid.as_str()) {
                    def_id.map(|id| (id, def_uid, crate::output_coreaudio::device_name(id)))
                } else {
                    hal_follows = false;
                    let rest = || list.iter().filter(|x| x.uid != e.uid);
                    let alt = rest().find(|x| x.uid.contains("BuiltIn")).or_else(|| rest().next());
                    alt.and_then(|a| {
                        crate::output_coreaudio::find_device_id(Some(&a.uid))
                            .map(|id| (id, Some(a.uid.clone()), Some(a.name.clone())))
                    })
                };
                if let Some((_, _, ref sn)) = stand_in {
                    hal_fallback = Some(wont_open(&e.name, sn.as_deref().unwrap_or("the system output")));
                }
                stand_in
            }
            (None, Some(want)) => {
                hal_layout = OutputLayout::Stereo;
                let def_id = crate::output_coreaudio::find_device_id(None);
                def_id.map(|id| {
                    let n = crate::output_coreaudio::device_name(id);
                    hal_fallback = Some(format!(
                        "{want} isn't connected: playing on {} until it's back",
                        n.as_deref().unwrap_or("the system output")
                    ));
                    (id, crate::output_coreaudio::device_uid(id), n)
                })
            }
            (None, None) => crate::output_coreaudio::find_device_id(None)
                .map(|id| (id, crate::output_coreaudio::device_uid(id), crate::output_coreaudio::device_name(id))),
        };
        if let Some((dev_id, dev_uid, dev_name)) = resolved {
            let geom = crate::output_coreaudio::device_geometry(dev_id);
            let dev_ch = crate::output_coreaudio::output_channels(dev_id).unwrap_or(0);
            if hal_follows && hal_layout == OutputLayout::Stereo {
                hal_layout = default_layout(dev_name.as_deref().unwrap_or(""), dev_ch as usize);
            }
            let (hal_want, hal_note) = compute_hal_buffer(geom, dev_ch, sr, want_frames, false);
            let id_key = (*shared.test_default.lock().unwrap_or_else(|e| e.into_inner()))
                .map(str::to_string)
                .or_else(|| dev_uid.clone());
            *seat.st.device.lock().unwrap_or_else(|e| e.into_inner()) = (id_key.clone(), dev_name.clone());
            if seat.gone() {
                return Err(other("another output was chosen meanwhile".into()));
            }
            match crate::output_coreaudio::open_hal_stream(
                dev_id,
                seat.clone(),
                sr,
                hal_want,
                hal_layout,
                None,
            ) {
                Ok((hal_stream, hal_info)) => {
                    let stream = Stream::Hal(hal_stream);
                    if seat.gone() {
                        return Err(other("another output was chosen meanwhile".into()));
                    }
                    stream.play().map_err(|why| OpenError { why, picked: !hal_follows })?;
                    let plan = plan_layout(hal_layout, hal_info.channels as usize);
                    let info = OutputInfo {
                        device: dev_name.or(Some(hal_info.device_name)),
                        buffer_frames: Some(hal_info.buffer_frames),
                        device_sample_rate: Some(hal_info.device_sample_rate),
                        resampling: hal_info.device_sample_rate != sr,
                        buffer_note: hal_note,
                        uid: dev_uid.clone().or(Some(hal_info.uid)),
                        fallback: hal_fallback.clone(),
                        master_pair: plan.0,
                        phones_pair: plan.1,
                        channels: Some(hal_info.channels),
                        ..Default::default()
                    };
                    return Ok((
                        Live {
                            stream: Arc::new(stream),
                            seat: seat.clone(),
                            id: id_key,
                            uid: dev_uid,
                            fallback: hal_fallback.is_some(),
                            follows: hal_follows,
                            opened: Instant::now(),
                        },
                        info,
                    ));
                }
                Err(e) => eprintln!("output: CoreAudio HAL default open failed ({e}), falling back to cpal"),
            }
        }
    }
    let mut layout = pick.layout;
    let mut fallback = None;
    let mut follows = true;
    let mut picked = false;
    let device = match &route {
        Route::Default => {
            let list = if pick.device.is_some() {
                shared.devices_bounded(Duration::from_millis(500)).unwrap_or_default()
            } else {
                Vec::new()
            };
            let entry = find_device(&pick, &list);
            match (entry.and_then(|e| Dev::by_uid(shared, &e.uid)), &pick.device) {
                (Some(d), _) if !refused => {
                    follows = false;
                    picked = true;
                    d
                }
                (Some(d), _) => {
                    // [sw-bugs] It won't open: the system default stands in; if that is the same device, another one.
                    layout = OutputLayout::Stereo;
                    let (uid, want) = (d.uid(), d.name().unwrap_or_else(|| "The picked output".into()));
                    let stand_in = Dev::system_default(shared).filter(|x| x.uid() != uid).or_else(|| {
                        follows = false;
                        let rest = || list.iter().filter(|x| Some(&x.uid) != uid.as_ref());
                        let e = rest().find(|x| x.uid.contains("BuiltIn")).or_else(|| rest().next())?;
                        Dev::by_uid(shared, &e.uid)
                    });
                    let x = stand_in.ok_or_else(|| other(format!("{want} won't open and there is no other output")))?;
                    fallback = Some(wont_open(&want, &x.name().unwrap_or_else(|| "the system output".into())));
                    x
                }
                (None, Some(want)) => {
                    layout = OutputLayout::Stereo;
                    let d = Dev::system_default(shared).ok_or_else(|| other(format!("{want} isn't connected and there is no other output")))?;
                    let n = d.name().unwrap_or_else(|| "the system output".into());
                    fallback = Some(format!("{want} isn't connected: playing on {n} until it's back"));
                    d
                }
                (None, None) => Dev::system_default(shared).ok_or_else(|| other("no default output device".into()))?,
            }
        }
        Route::External { device: want, .. } => {
            let want_l = want.to_lowercase();
            cpal::default_host()
                .output_devices()
                .map_err(|e| other(e.to_string()))?
                .find(|d| d.description().map(|x| x.name().to_lowercase().contains(&want_l)).unwrap_or(false))
                .map(Dev::Real)
                .ok_or_else(|| other(format!("output device \"{want}\" not found")))?
        }
    };
    let pairs = match &route {
        Route::External { pairs, .. } => Some(pairs.clone()),
        Route::Default => None,
    };
    let name = device.name();
    if follows && pairs.is_none() && layout == OutputLayout::Stereo {
        layout = default_layout(name.as_deref().unwrap_or(""), device.channels());
    }
    let id = keyed(shared, &device);
    let uid = device.uid();
    *seat.st.device.lock().unwrap_or_else(|e| e.into_inner()) = (id.clone(), name.clone());
    let superseded = || other("another output was chosen meanwhile".into());
    let failed = |why: String| OpenError { why, picked };
    let live = |stream: Stream| Live { stream: Arc::new(stream), seat: seat.clone(), id: id.clone(), uid: uid.clone(), fallback: fallback.is_some(), follows, opened: Instant::now() };
    let device = match device {
        Dev::Real(d) => d,
        Dev::Fake(rig, d) => {
            let (plan, channels, rate) = (plan_layout(layout, d.channels as usize), d.channels, d.rate);
            let frames = want_frames.unwrap_or(256);
            let stream = crate::output_fake::FakeStream::open(rig, d, seat.clone(), plan, frames as usize).map_err(failed)?;
            let info = OutputInfo {
                device: name,
                buffer_frames: Some(frames),
                device_sample_rate: Some(rate),
                resampling: rate != sr,
                uid: uid.clone(),
                fallback: fallback.clone(),
                master_pair: plan.0,
                phones_pair: plan.1,
                channels: Some(channels),
                ..Default::default()
            };
            return Ok((live(Stream::Fake(stream)), info));
        }
    };
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut want_frames = want_frames;
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut pre_note: Option<String> = None;
    #[cfg(target_os = "macos")]
    {
        let dev_id = uid
            .as_deref()
            .and_then(|u| crate::output_coreaudio::find_device_id(Some(u)))
            .or_else(|| if follows { crate::output_coreaudio::find_device_id(None) } else { None });
        if let Some(dev_id) = dev_id {
            let geom = crate::output_coreaudio::device_geometry(dev_id);
            let dev_ch = crate::output_coreaudio::output_channels(dev_id).unwrap_or(0);
            let (hal_want, hal_note) = compute_hal_buffer(geom, dev_ch, sr, want_frames, pairs.is_some());
            want_frames = hal_want;
            pre_note = hal_note.clone();
            if seat.gone() {
                return Err(superseded());
            }
            match crate::output_coreaudio::open_hal_stream(
                dev_id,
                seat.clone(),
                sr,
                hal_want,
                layout,
                pairs.clone(),
            ) {
                Ok((hal_stream, hal_info)) => {
                    let stream = Stream::Hal(hal_stream);
                    if seat.gone() {
                        return Err(superseded());
                    }
                    stream.play().map_err(failed)?;
                    let plan = plan_layout(layout, hal_info.channels as usize);
                    let info = OutputInfo {
                        device: name.or(Some(hal_info.device_name)),
                        buffer_frames: Some(hal_info.buffer_frames),
                        device_sample_rate: Some(hal_info.device_sample_rate),
                        resampling: hal_info.device_sample_rate != sr,
                        buffer_note: hal_note,
                        uid: uid.clone().or(Some(hal_info.uid)),
                        fallback: fallback.clone(),
                        master_pair: if pairs.is_none() { plan.0 } else { None },
                        phones_pair: if pairs.is_none() { plan.1 } else { None },
                        channels: Some(hal_info.channels),
                        ..Default::default()
                    };
                    return Ok((live(stream), info));
                }
                Err(e) => eprintln!("output: CoreAudio HAL open failed ({e}), falling back to cpal"),
            }
        }
    }
    let supported = device.default_output_config().map_err(|e| failed(e.to_string()))?;
    let channels = supported.channels();
    let fmt = supported.sample_format();
    let mut last_err = String::from("no attempt");
    for (dev_sr, mut bs, mut frames) in stream_attempts(&supported, sr, want_frames) {
        if seat.gone() {
            return Err(superseded());
        }
        // [perf] High rates: never below the rate's minimum buffer.
        let mut note = pre_note.clone();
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
        let plan = plan_layout(layout, channels as usize);
        let split = pairs.is_none() && plan != (None, Some(0));
        let r = match (fmt, pairs.clone()) {
            (cpal::SampleFormat::F32, None) if split => build_split::<f32>(&device, &config, seat.clone(), sr, plan),
            (cpal::SampleFormat::I16, None) if split => build_split::<i16>(&device, &config, seat.clone(), sr, plan),
            (cpal::SampleFormat::I32, None) if split => build_split::<i32>(&device, &config, seat.clone(), sr, plan),
            (cpal::SampleFormat::F32, None) => build::<f32>(&device, &config, seat.clone(), sr),
            (cpal::SampleFormat::I16, None) => build::<i16>(&device, &config, seat.clone(), sr),
            (cpal::SampleFormat::I32, None) => build::<i32>(&device, &config, seat.clone(), sr),
            (cpal::SampleFormat::F32, Some(p)) => build_ext::<f32>(&device, &config, seat.clone(), sr, p),
            (cpal::SampleFormat::I16, Some(p)) => build_ext::<i16>(&device, &config, seat.clone(), sr, p),
            (cpal::SampleFormat::I32, Some(p)) => build_ext::<i32>(&device, &config, seat.clone(), sr, p),
            (other, _) => return Err(failed(format!("unsupported sample format {other}"))),
        };
        match r {
            Ok(stream) => {
                let stream = Stream::Real(stream);
                if seat.gone() {
                    return Err(superseded());
                }
                stream.play().map_err(failed)?;
                let info = OutputInfo {
                    device: name,
                    buffer_frames: frames,
                    device_sample_rate: Some(dev_sr),
                    resampling: dev_sr != sr,
                    buffer_note: note,
                    uid: uid.clone(),
                    fallback: fallback.clone(),
                    master_pair: if pairs.is_none() { plan.0 } else { None },
                    phones_pair: if pairs.is_none() { plan.1 } else { None },
                    channels: Some(channels),
                    ..Default::default()
                };
                return Ok((live(stream), info));
            }
            Err(e) => last_err = e,
        }
    }
    Err(failed(last_err))
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    seat: Seat,
    engine_sr: u32,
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
    let health = seat.shared.health.clone(); // [rec]
    let health_err = seat.shared.health.clone();
    let on_error = seat.clone();
    let mut clk = crate::health::CallbackClock::new(config.sample_rate);
    let mut dither = Dither::default();
    device
        .build_output_stream(
            *config,
            move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
                if !seat.live() {
                    data.fill(T::EQUILIBRIUM); // not let in yet, or not wanted any more
                    return;
                }
                let frames = data.len() / ch.max(1);
                clk.begin(&health, Some(info.timestamp().playback.as_nanos()), frames); // [rec]
                // try_lock: uncontended except for an instant during a device switch, and never
                // blocks the audio thread. On contention we output one buffer of silence.
                let mut guard = seat.take();
                if let Some(c) = guard.as_deref_mut() {
                    c.set_device_latency(latency_of(info));
                }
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
                                    let host_s = info.timestamp().callback.as_nanos() as f64 * 1e-9;
                                    if host_s.is_finite() && host_s > 0.0 {
                                        c.set_host_time(host_s);
                                    }
                                }
                                c.render(out)
                            }
                        },
                        None => out.fill(0.0),
                    }
                    dither.for_device::<T>(&mut tmp[..2 * n]);
                    for f in 0..n {
                        let (l, r) = (clamp_finite(tmp[2 * f]), clamp_finite(tmp[2 * f + 1]));
                        let o = &mut data[(done + f) * ch..(done + f + 1) * ch];
                        if ch == 1 {
                            o[0] = T::from_sample(clamp_finite(0.5 * (l + r)));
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
                    _ => on_error.error(&format!("stream error: {e}")),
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
    seat: Seat,
    engine_sr: u32,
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
    let health = seat.shared.health.clone(); // [rec]
    let health_err = seat.shared.health.clone();
    let on_error = seat.clone();
    let mut clk = crate::health::CallbackClock::new(config.sample_rate);
    let mut dither = Dither::default();
    device
        .build_output_stream(
            *config,
            move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
                if !seat.live() {
                    data.fill(T::EQUILIBRIUM); // not let in yet, or not wanted any more
                    return;
                }
                let frames = data.len() / ch.max(1);
                clk.begin(&health, Some(info.timestamp().playback.as_nanos()), frames); // [rec]
                let mut guard = seat.take();
                if let Some(c) = guard.as_deref_mut() {
                    c.set_device_latency(latency_of(info));
                }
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
                    #[cfg(target_vendor = "apple")]
                    if rs.is_none() && done == 0 {
                        if let Some(c) = guard.as_deref_mut() {
                            let host_s = info.timestamp().callback.as_nanos() as f64 * 1e-9;
                            if host_s.is_finite() && host_s > 0.0 {
                                c.set_host_time(host_s);
                            }
                        }
                    }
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
                    dither.for_device::<T>(q);
                    for f in 0..n {
                        let o = &mut data[(done + f) * ch..(done + f + 1) * ch];
                        for s in o.iter_mut() {
                            *s = T::from_sample(0.0);
                        }
                        for d in 0..nd {
                            o[pairs[d]] = T::from_sample(clamp_finite(q[w * f + 2 * d]));
                            o[pairs[d] + 1] = T::from_sample(clamp_finite(q[w * f + 2 * d + 1]));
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
                    _ => on_error.error(&format!("stream error: {e}")),
                }
            },
            None,
        )
        .map_err(|e| e.to_string())
}

/// [audioout] Controller / interface stream: master bus and headphone mix on their own pairs
/// (`plan` from [`plan_layout`]). Preallocated; nothing allocates or locks in the callback.
fn build_split<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    seat: Seat,
    engine_sr: u32,
    plan: (Option<usize>, Option<usize>),
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + cpal::FromSample<f32> + Send + 'static,
{
    use cpal::traits::DeviceTrait;
    let ch = config.channels as usize;
    const MAXF: usize = 4096;
    let mut ph = vec![0f32; 2 * MAXF];
    let mut ms = vec![0f32; 2 * MAXF];
    // Interleaved phones L, R, master L, R (resampled together so the two never drift apart).
    let mut quad = vec![0f32; 4 * MAXF];
    let mut rs = if config.sample_rate != engine_sr {
        Some(MultiResampler::new(engine_sr, config.sample_rate, 256, 4))
    } else {
        None
    };
    let health = seat.shared.health.clone(); // [rec]
    let health_err = seat.shared.health.clone();
    let on_error = seat.clone();
    let mut clk = crate::health::CallbackClock::new(config.sample_rate);
    let mut dither = Dither::default();
    device
        .build_output_stream(
            *config,
            move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
                if !seat.live() {
                    data.fill(T::EQUILIBRIUM); // not let in yet, or not wanted any more
                    return;
                }
                let frames = data.len() / ch.max(1);
                clk.begin(&health, Some(info.timestamp().playback.as_nanos()), frames); // [rec]
                let mut guard = seat.take();
                if let Some(c) = guard.as_deref_mut() {
                    c.set_device_latency(latency_of(info));
                }
                if guard.is_none() {
                    clk.starved(&health); // [rec]
                }
                // [crashproof] as `build`: a panic plays this buffer as silence and is counted.
                let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let mut done = 0;
                    while done < frames {
                        let n = (frames - done).min(MAXF);
                        let q = &mut quad[..4 * n];
                        let resampling = rs.is_some();
                        let mut render = |b: &mut [f32]| {
                            let m = b.len() / 4;
                            match guard.as_deref_mut() {
                                Some(c) => {
                                    #[cfg(target_vendor = "apple")]
                                    if !resampling && done == 0 {
                                        let host_s = info.timestamp().callback.as_nanos() as f64 * 1e-9;
                                        if host_s.is_finite() && host_s > 0.0 {
                                            c.set_host_time(host_s);
                                        }
                                    }
                                    c.render_split(&mut ph[..2 * m], &mut ms[..2 * m]);
                                    interleave_quad(b, &ph[..2 * m], &ms[..2 * m]);
                                }
                                None => b.fill(0.0),
                            }
                        };
                        match rs.as_mut() {
                            Some(r) => r.fill(q, render),
                            None => render(q),
                        }
                        dither.for_device::<T>(q);
                        for f in 0..n {
                            let o = &mut data[(done + f) * ch..(done + f + 1) * ch];
                            write_frame(o, plan, [q[4 * f], q[4 * f + 1]], [q[4 * f + 2], q[4 * f + 3]]);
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
                    _ => on_error.error(&format!("stream error: {e}")),
                }
            },
            None,
        )
        .map_err(|e| e.to_string())
}

/// [audioout] phones (stereo) + master (stereo) → interleaved 4-channel frames.
#[inline]
pub fn interleave_quad(q: &mut [f32], phones: &[f32], master: &[f32]) {
    for (f, o) in q.chunks_exact_mut(4).enumerate() {
        o[0] = phones[2 * f];
        o[1] = phones[2 * f + 1];
        o[2] = master[2 * f];
        o[3] = master[2 * f + 1];
    }
}

/// Streaming rate converter for the output stage (engine rate → device rate, `ch` interleaved channels):
/// the decks' band-limited sinc (`interp`), so neither images nor aliases reach the device. Only used
/// when a device refuses the engine rate. Preallocated; real-time safe. Delays by ~20 engine frames.
pub struct MultiResampler {
    ch: usize,
    engine_sr: u32,
    step: f64,
    table: Arc<crate::interp::SincTable>,
    taps: Vec<f32>,
    /// Frames the kernel reaches on either side.
    half: usize,
    block: usize,
    /// The last frames pulled (`len` of them), and the next output's place in them.
    buf: Vec<f32>,
    len: usize,
    pos: f64,
}

impl MultiResampler {
    pub fn new(from: u32, to: u32, block: usize, ch: usize) -> Self {
        use crate::interp::{SincTable, CUTOFF, MAX_SPEED, MAX_TAPS, ZEROS};
        let step = from as f64 / to as f64;
        let half = (ZEROS as f64 / CUTOFF * step.clamp(1.0, MAX_SPEED)).ceil() as usize + 1;
        MultiResampler {
            ch,
            engine_sr: from,
            step,
            table: SincTable::get(),
            taps: vec![0.0; MAX_TAPS],
            half,
            block,
            buf: vec![0.0; ch * (2 * half + 2 + step.ceil() as usize + block)],
            len: half,
            pos: half as f64,
        }
    }

    /// Group delay of the resampling filter in seconds.
    pub fn delay_seconds(&self) -> f64 {
        self.half as f64 / self.engine_sr.max(1) as f64
    }

    /// Fill `out` (interleaved, `ch` channels, device rate), pulling engine-rate audio.
    pub fn fill(&mut self, out: &mut [f32], mut source: impl FnMut(&mut [f32])) {
        let ch = self.ch;
        let total = out.len() / ch;
        for (f, o) in out.chunks_exact_mut(ch).enumerate() {
            while self.pos as usize + self.half + 1 > self.len {
                let drop = (self.pos as usize).saturating_sub(self.half).min(self.len);
                self.buf.copy_within(ch * drop..ch * self.len, 0);
                self.len -= drop;
                self.pos -= drop as f64;
                // [latency] Only what the rest of `out` uses up: whole blocks of 256 made every fourth callback of a
                // 64-frame device do the work of four.
                let last = self.pos + self.step * (total - f - 1) as f64;
                let n = (last as usize + self.half + 1).saturating_sub(self.len).clamp(1, self.block);
                source(&mut self.buf[ch * self.len..ch * (self.len + n)]);
                self.len += n;
            }
            o.fill(0.0);
            if let Some((lo, skip, n, norm)) = crate::interp::kernel(&self.table, self.len, self.pos, self.step, &mut self.taps) {
                let (w, x) = (&self.taps[skip..skip + n], &self.buf[ch * lo..ch * (lo + n)]);
                if ch == 2 {
                    o.copy_from_slice(&crate::interp::dot_stereo(x, w));
                } else {
                    for (fr, w) in x.chunks_exact(ch).zip(w) {
                        for (o, x) in o.iter_mut().zip(fr) {
                            *o += x * w;
                        }
                    }
                }
                o.iter_mut().for_each(|o| *o *= norm);
            }
            self.pos += self.step;
        }
    }
}

/// The stereo [`MultiResampler`].
pub struct OutputResampler(MultiResampler);

impl OutputResampler {
    pub fn new(from: u32, to: u32, block: usize) -> Self {
        OutputResampler(MultiResampler::new(from, to, block, 2))
    }

    /// Group delay of the resampling filter in seconds.
    pub fn delay_seconds(&self) -> f64 {
        self.0.delay_seconds()
    }

    /// Fill `out` (interleaved stereo at the device rate), pulling engine-rate audio from `source`.
    pub fn fill(&mut self, out: &mut [f32], source: impl FnMut(&mut [f32])) {
        self.0.fill(out, source);
    }
}

/// 16-bit dither (triangular, 2 LSB wide): rounding error becomes a steady hiss at -96 dBFS instead of
/// distortion that follows the music. Silence stays silence. Deterministic.
pub struct Dither(u32);

impl Default for Dither {
    fn default() -> Self {
        Dither(0x2545_F491)
    }
}

impl Dither {
    /// Unified 16-bit full-scale integer magnitude (symmetric ±32767, matching `record.rs`).
    pub const I16_SCALE: f32 = 32_767.0;

    #[inline]
    fn uniform(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / 16_777_216.0
    }
    /// `x` as a 16-bit step count for full scale `m`.
    #[inline]
    pub fn step(&mut self, x: f32, m: f32) -> f32 {
        if x == 0.0 || x.is_nan() {
            return 0.0;
        }
        let d = self.uniform() - self.uniform();
        (x.clamp(-1.0, 1.0) * m + d).round().clamp(-m, 32_767.0)
    }
    /// Direct 16-bit TPDF-dithered integer quantization (matches `record.rs` 16-bit WAV/FLAC).
    #[inline]
    pub fn to_i16(&mut self, x: f32) -> i16 {
        self.step(x, Self::I16_SCALE) as i16
    }
    /// Before a device that takes 16-bit samples: quantize with unified `I16_SCALE` (32767) and
    /// express as exact `k / 32768.0` steps so `cpal::FromSample<f32>` produces `k` without extra rounding.
    #[inline]
    pub fn for_device<T: cpal::SizedSample>(&mut self, x: &mut [f32]) {
        if T::FORMAT == cpal::SampleFormat::I16 {
            for v in x {
                *v = self.to_i16(*v) as f32 / 32_768.0;
            }
        }
    }
}

#[cfg(test)]
mod hal_guard_tests {
    use super::*;

    #[test]
    fn within_guarded_deduplicates_inflight_queries() {
        let inflight = Arc::new(AtomicBool::new(false));
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let started = Arc::new(AtomicBool::new(false));
        let s1 = started.clone();
        let inf1 = inflight.clone();
        let handle = std::thread::spawn(move || {
            within_guarded(&inf1, Duration::from_millis(40), move || {
                s1.store(true, Ordering::Release);
                let _ = release_rx.recv();
                7usize
            })
        });
        while !started.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(2));
        }
        // Second call while first is still blocked must return None immediately without spawning.
        let calls = Arc::new(AtomicU64::new(0));
        let c2 = calls.clone();
        let t0 = Instant::now();
        let second = within_guarded(&inflight, Duration::from_millis(200), move || {
            c2.fetch_add(1, Ordering::Relaxed);
            99usize
        });
        assert!(second.is_none());
        assert!(t0.elapsed() < Duration::from_millis(25), "guarded call waited instead of skipping");
        assert_eq!(calls.load(Ordering::Relaxed), 0);

        let _ = release_tx.send(());
        let _ = handle.join();
        // Once released, a fresh query runs normally.
        for _ in 0..50 {
            if !inflight.load(Ordering::Acquire) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(within_guarded(&inflight, Duration::from_millis(200), || 42usize), Some(42));
    }

    #[test]
    fn hal_backoff_escalates_and_caps() {
        assert_eq!(hal_backoff_delay(0), Duration::from_millis(500));
        assert_eq!(hal_backoff_delay(1), Duration::from_millis(1000));
        assert_eq!(hal_backoff_delay(2), Duration::from_millis(2000));
        assert_eq!(hal_backoff_delay(3), Duration::from_millis(5000));
        assert_eq!(hal_backoff_delay(9), Duration::from_millis(5000));
    }

    #[test]
    fn clamp_finite_sanitizes_nan_and_inf() {
        assert_eq!(clamp_finite(f32::NAN), 0.0);
        assert_eq!(clamp_finite(f32::INFINITY), 0.0);
        assert_eq!(clamp_finite(f32::NEG_INFINITY), 0.0);
        assert_eq!(clamp_finite(1.5), 1.0);
        assert_eq!(clamp_finite(-1.5), -1.0);
        assert_eq!(clamp_finite(0.25), 0.25);
    }
}
