//! [sw-bugs] Fake output devices (tests only, no hardware): the output thread runs its real loop against
//! this instead of CoreAudio. Plug, unplug, sample-rate change, default change, "listed but won't open", "opens but
//! never plays", a failed enumeration. Every open, close and failed try is logged, so a test can say "the music's
//! stream was never closed for a failed attempt".
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::output::{write_frame, DeviceEntry, Seat};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FakeOpen {
    Works,
    /// Listed, but opening it fails.
    Refuses,
    /// Opens, but never asks for audio. (Set while it plays: it stops asking.)
    Silent,
    /// Opening it doesn't come back, until it is set to something else.
    Stalls,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FakeDevice {
    pub uid: String,
    pub name: String,
    pub channels: u16,
    pub rate: u32,
    pub open: FakeOpen,
    /// Callback to ear, as the device reports it (zero = it doesn't say).
    pub latency: Duration,
}

impl FakeDevice {
    pub fn new(uid: &str, name: &str, channels: u16) -> Self {
        FakeDevice { uid: uid.into(), name: name.into(), channels, rate: 48_000, open: FakeOpen::Works, latency: Duration::ZERO }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FakeEvent {
    /// The music's stream opened / closed on this device.
    Open(String),
    Close(String),
    /// An open of the music's stream failed.
    Refused(String),
    /// A silent check whether the device opens (`true`: it does).
    Probe(String, bool),
}

#[derive(Default)]
struct State {
    devices: Vec<FakeDevice>,
    default: Option<String>,
    list_fails: bool,
    hung: bool,
    resume_fails: bool,
    log: Vec<FakeEvent>,
    /// Loudest sample played, per device.
    peak: std::collections::HashMap<String, f32>,
}

#[derive(Default)]
pub struct FakeRig {
    st: Mutex<State>,
}

impl PartialEq for FakeRig {
    fn eq(&self, o: &Self) -> bool {
        std::ptr::eq(self, o)
    }
}
impl std::fmt::Debug for FakeRig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FakeRig")
    }
}

impl FakeRig {
    /// The first device is the system default.
    pub fn new(devices: Vec<FakeDevice>) -> Arc<FakeRig> {
        let default = devices.first().map(|d| d.uid.clone());
        Arc::new(FakeRig { st: Mutex::new(State { devices, default, ..Default::default() }) })
    }
    fn st(&self) -> std::sync::MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn plug(&self, d: FakeDevice) {
        self.unplug(&d.uid);
        self.st().devices.push(d);
    }
    /// Its stream reports an error, as CoreAudio's alive listener does.
    pub fn unplug(&self, uid: &str) {
        self.st().devices.retain(|d| d.uid != uid);
    }
    pub fn set_default(&self, uid: Option<&str>) {
        self.st().default = uid.map(str::to_string);
    }
    pub fn set_open(&self, uid: &str, open: FakeOpen) {
        if let Some(d) = self.st().devices.iter_mut().find(|d| d.uid == uid) {
            d.open = open;
        }
    }
    /// The live stream on it is invalidated, as cpal reports a nominal-rate change.
    pub fn set_rate(&self, uid: &str, rate: u32) {
        if let Some(d) = self.st().devices.iter_mut().find(|d| d.uid == uid) {
            d.rate = rate;
        }
    }
    /// The device reports another latency from now on.
    pub fn set_latency(&self, uid: &str, latency: Duration) {
        if let Some(d) = self.st().devices.iter_mut().find(|d| d.uid == uid) {
            d.latency = latency;
        }
    }
    /// The enumeration fails (an empty list).
    pub fn set_list_fails(&self, on: bool) {
        self.st().list_fails = on;
    }
    /// A stopped stream doesn't start again.
    pub fn set_resume_fails(&self, on: bool) {
        self.st().resume_fails = on;
    }
    /// The whole sound system doesn't answer, for as long as this is on.
    pub fn set_hung(&self, on: bool) {
        self.st().hung = on;
    }
    pub(crate) fn hang(&self) {
        while self.st().hung {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    /// What opening `uid` comes to, once it answers.
    pub(crate) fn answer(&self, uid: &str) -> FakeOpen {
        loop {
            match self.device(uid).map(|d| d.open) {
                Some(FakeOpen::Stalls) => std::thread::sleep(Duration::from_millis(2)),
                Some(o) => return o,
                None => return FakeOpen::Refuses,
            }
        }
    }
    pub fn log(&self) -> Vec<FakeEvent> {
        self.st().log.clone()
    }
    pub fn clear_log(&self) {
        self.st().log.clear();
    }
    /// Loudest sample played on `uid` since the last call.
    pub fn take_peak(&self, uid: &str) -> f32 {
        self.st().peak.remove(uid).unwrap_or(0.0)
    }

    pub(crate) fn note(&self, e: FakeEvent) {
        self.st().log.push(e);
    }
    pub(crate) fn device(&self, uid: &str) -> Option<FakeDevice> {
        self.st().devices.iter().find(|d| d.uid == uid).cloned()
    }
    pub(crate) fn default_device(&self) -> Option<FakeDevice> {
        let s = self.st();
        let want = s.default.as_deref()?;
        s.devices.iter().find(|d| d.uid == want).cloned()
    }
    pub(crate) fn list(&self) -> Vec<DeviceEntry> {
        let s = self.st();
        if s.list_fails {
            return Vec::new();
        }
        s.devices
            .iter()
            .map(|d| DeviceEntry {
                uid: d.uid.clone(),
                name: d.name.clone(),
                channels: d.channels,
                is_default: s.default.as_deref() == Some(d.uid.as_str()),
            })
            .collect()
    }
}

/// A stream on a fake device: a thread that renders the core at real-time pace.
pub(crate) struct FakeStream {
    rig: Arc<FakeRig>,
    uid: String,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl FakeStream {
    pub fn open(
        rig: Arc<FakeRig>,
        dev: FakeDevice,
        seat: Seat,
        plan: (Option<usize>, Option<usize>),
        frames: usize,
    ) -> Result<FakeStream, String> {
        let open = rig.answer(&dev.uid);
        if seat.gone() {
            return Err("another output was chosen meanwhile".into());
        }
        if open == FakeOpen::Refuses {
            rig.note(FakeEvent::Refused(dev.uid.clone()));
            return Err("the device refused to open (fake)".into());
        }
        rig.note(FakeEvent::Open(dev.uid.clone()));
        let (stop, paused) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (s, p, r, d) = (stop.clone(), paused.clone(), rig.clone(), dev.clone());
        let thread = std::thread::Builder::new()
            .name("fake-output".into())
            .spawn(move || {
                let ch = d.channels.max(1) as usize;
                let (mut ph, mut ms, mut out) = (vec![0f32; 2 * frames], vec![0f32; 2 * frames], vec![0f32; ch * frames]);
                let mut clk = crate::health::CallbackClock::new(d.rate);
                let health = seat.shared.health.clone();
                while !s.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_secs_f64(frames as f64 / d.rate as f64));
                    let mut open = open;
                    match r.device(&d.uid) {
                        None => {
                            seat.error("stream error: device not available (fake)");
                            return;
                        }
                        Some(now) if now.rate != d.rate => {
                            seat.error("stream error: the device's sample rate changed (fake)");
                            return;
                        }
                        Some(now) => open = now.open,
                    }
                    if p.load(Ordering::SeqCst) || open == FakeOpen::Silent || !seat.live() {
                        continue;
                    }
                    clk.begin(&health, None, frames);
                    match seat.take() {
                        Some(mut c) => {
                            let l = r.device(&d.uid).map(|d| d.latency).unwrap_or_default();
                            c.set_device_latency((!l.is_zero()).then_some(l.as_secs_f64()));
                            c.render_split(&mut ph, &mut ms)
                        }
                        None => clk.starved(&health),
                    }
                    let mut peak = 0f32;
                    for f in 0..frames {
                        let o = &mut out[f * ch..(f + 1) * ch];
                        write_frame(o, plan, [ph[2 * f], ph[2 * f + 1]], [ms[2 * f], ms[2 * f + 1]]);
                        peak = o.iter().fold(peak, |a, x| a.max(x.abs()));
                    }
                    clk.end(&health);
                    let mut st = r.st();
                    let e = st.peak.entry(d.uid.clone()).or_insert(0.0);
                    *e = e.max(peak);
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(FakeStream { rig, uid: dev.uid, stop, paused, thread: Some(thread) })
    }
    pub fn play(&self) -> Result<(), String> {
        if self.paused.load(Ordering::SeqCst) && self.rig.st().resume_fails {
            return Err("the device didn't start (fake)".into());
        }
        self.paused.store(false, Ordering::SeqCst);
        Ok(())
    }
    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
    }
}

impl Drop for FakeStream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.rig.note(FakeEvent::Close(self.uid.clone()));
    }
}
