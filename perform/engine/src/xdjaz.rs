//! XDJ-AZ controller thread (macOS): holds the HID session, maps the unit's MIDI to engine
//! commands, drives LEDs, the jog rings and the jog/10.1" screens from the engine's decks, and
//! switches audio to the AZ's channels (external-mixer mode) while the unit is live.
//!
//! Everything runs on this one thread (IOHID needs its run loop pumped where it was opened).
//! The device is released (session ended, HID and MIDI closed, LEDs off) when the engine is
//! dropped or `set_xdjaz_enabled(false)` is called.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant};

use perform_xdjaz::sim::SimHandle;
use perform_xdjaz::{
    protocol, BrowseDetail, BrowseIcon, BrowseLine, BrowserView, HotCue, Key, MemoryCue, OverviewCol, PlayStatus,
    SyncMode, TempoRange, Track as AzTrack, Transport, XdjAz,
};

use crate::engine::Inner;
use crate::output::Route;
use crate::track::Track;
use crate::xdjaz_map::{TrackInfo, PORT_MATCH};

/// AZ output channels for decks 1–4 (0-based first channel of each stereo pair).
/// The AZ has 10 outputs: pairs 1-2, 3-4, 5-6, 7-8 = mixer channels 1–4 (to be confirmed by ear,
/// HARDWARE_TODO.md).
pub const AZ_PAIRS: [usize; 4] = [0, 2, 4, 6];
const NDECK: usize = crate::xdjaz_map::DECKS; // the hardware's 4 decks
pub const AZ_AUDIO_NAME: &str = "XDJ-AZ";

const LED_EVERY: Duration = Duration::from_millis(20);
const RING_EVERY: Duration = Duration::from_millis(12); // rekordbox JogIndicatorInterval
/// Deck-state (0x21) period: rekordbox sends it every 8 ms (125 Hz, p10–p90 7.9–8.1 ms in the
/// logged session) and the unit scrolls its waveforms from these positions, so it must be steady.
pub const STATE_EVERY: Duration = Duration::from_millis(8);
/// XDJ-AZ.midi.csv `MidiOutInterval`: minimum spacing between outbound non-SysEx MIDI messages.
const MIDI_OUT_INTERVAL: Duration = Duration::from_millis(2);
const RETRY_EVERY: Duration = Duration::from_secs(2);

/// Where the unit's MIDI goes in (hardware: midir callback; virtual: the test's script).
/// [r35] Mapped on the thread it arrives on: it used to wait for this module's thread, which sits in the HID run
/// loop for up to 8 ms at a time.
#[derive(Clone)]
pub struct MidiInlet(pub(crate) Weak<Inner>);

impl MidiInlet {
    /// One message with its host time in seconds (`state::host_seconds` base; CoreMIDI's packet time through midir).
    pub fn send(&self, t: f64, bytes: &[u8]) {
        let Some(inner) = self.0.upgrade() else { return };
        // CoreMIDI calls this from C: a panic must not unwind out of it.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| midi(&inner, t, bytes)));
    }
}

/// Lets go of everything the unit could have been holding when it went away: the releases never
/// come. Each does nothing on a deck that isn't held.
pub(crate) fn releases(snap: &crate::state::Snapshot) -> Vec<crate::command::Command> {
    use crate::command::Command;
    let mut v: Vec<Command> =
        (0..NDECK as u8).flat_map(|deck| [Command::JogTouch { deck, down: false }, Command::Cue { deck, down: false }]).collect();
    if snap.fx[crate::fx::PAD_UNIT].on {
        v.push(Command::FxOn { unit: crate::fx::PAD_UNIT as u8, on: false });
    }
    v
}

/// True for high-rate continuous CCs that would flood `Summit-diag.log` and evict the 256-entry
/// ring buffer (active jog ticks, 14-bit tempo CCs, channel/crossfader CCs, unmapped mixer CCs).
pub(crate) fn is_diag_suppressed_cc(bytes: &[u8], cmds_empty: bool, events_empty: bool) -> bool {
    if bytes.len() < 2 || (bytes[0] & 0xF0) != 0xB0 || !events_empty {
        return false;
    }
    let ch = bytes[0] & 0x0F;
    let cc = bytes[1];
    if ch < 4 && matches!(cc, 0x00 | 0x20 | 0x21 | 0x22 | 0x26 | 0x29) {
        return true;
    }
    if ch == 4 && (matches!(cc, 0x0B | 0x11..=0x14) || cmds_empty) {
        return true;
    }
    false
}

/// Fixed-capacity hardware MIDI packet passed lock-free from CoreMIDI callback to `perform-xdjaz-in`.
struct HwMidiMsg {
    t: f64,
    bytes: [u8; 64],
    len: u8,
}

/// Start hardware CoreMIDI input with a wait-free SPSC `rtrb` queue and dedicated worker thread.
/// Opens the CoreMIDI connection *before* spawning the worker so failed retries never leak threads.
fn start_hw_midi_in(
    inlet: &MidiInlet,
) -> Result<(midir::MidiInputConnection<()>, Arc<std::sync::atomic::AtomicBool>, std::thread::JoinHandle<()>), String> {
    crate::midi_io::ensure_coremidi_runloop();
    let (mut tx, mut rx) = rtrb::RingBuffer::<HwMidiMsg>::new(1024);
    let unparker: Arc<OnceLock<std::thread::Thread>> = Arc::new(OnceLock::new());
    let unparker_cb = unparker.clone();
    let mut mi = midir::MidiInput::new("Summit XDJ-AZ").map_err(|e| e.to_string())?;
    mi.ignore(midir::Ignore::None);
    let port = mi
        .ports()
        .into_iter()
        .find(|p| mi.port_name(p).map(|n| n.contains(PORT_MATCH)).unwrap_or(false))
        .ok_or("no XDJ-AZ MIDI port")?;
    let conn = mi
        .connect(
            &port,
            "summit-xdjaz-in",
            move |ts_us, m, _| {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if m.len() <= 64 {
                        let mut bytes = [0u8; 64];
                        bytes[..m.len()].copy_from_slice(m);
                        let _ = tx.push(HwMidiMsg {
                            t: crate::state::host_seconds_from_midir(ts_us),
                            bytes,
                            len: m.len() as u8,
                        });
                        if let Some(th) = unparker_cb.get() {
                            th.unpark();
                        }
                    }
                }));
            },
            (),
        )
        .map_err(|e| e.to_string())?;
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_w = stop.clone();
    let inlet_w = inlet.clone();
    let worker = std::thread::Builder::new()
        .name("perform-xdjaz-in".into())
        .spawn(move || {
            crate::health::raise_thread_qos();
            loop {
                let mut drained = false;
                while let Ok(msg) = rx.pop() {
                    drained = true;
                    inlet_w.send(msg.t, &msg.bytes[..msg.len as usize]);
                }
                if stop_w.load(Ordering::SeqCst) {
                    // Drain any final messages pushed right before stop.
                    while let Ok(msg) = rx.pop() {
                        inlet_w.send(msg.t, &msg.bytes[..msg.len as usize]);
                    }
                    break;
                }
                if !drained {
                    std::thread::park();
                }
            }
        })
        .map_err(|e| e.to_string())?;
    let _ = unparker.set(worker.thread().clone());
    worker.thread().unpark();
    Ok((conn, stop, worker))
}

fn stop_hw_midi_in(s: &mut Session) {
    if let Some(stop) = s.hw_in_stop.take() {
        stop.store(true, Ordering::SeqCst);
    }
    drop(s.midi_in.take());
    if let Some(t) = s.hw_in_thread.take() {
        t.thread().unpark();
        let _ = t.join();
    }
}

fn midi(inner: &Inner, t: f64, bytes: &[u8]) {
    let snap = inner.snapshot();
    let external_mixer = matches!(*inner.output.route.lock().unwrap_or_else(|e| e.into_inner()), Route::External { .. });
    let mut m = inner.az.mapper.lock().unwrap_or_else(|e| e.into_inner());
    m.set_external_mixer(external_mixer);
    let ev_before = m.events.len();
    let cmds = m.feed_at(bytes, &snap, t);
    let new_events: Vec<String> = m.events.get(ev_before..).unwrap_or(&[]).iter().map(|e| format!("{e:?}")).collect();
    if !is_diag_suppressed_cc(bytes, cmds.is_empty(), new_events.is_empty()) {
        let hex = bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ");
        let msg = if new_events.is_empty() {
            format!("{hex} -> {} cmd", cmds.len())
        } else {
            format!("{hex} -> {} cmd, events=[{}]", cmds.len(), new_events.join(", "))
        };
        inner.output.health.record_diag("xdjaz-midi", msg);
    }
    let doubles = std::mem::take(&mut m.doubles);
    // [units] Sent under the mapper's lock, like the other units': a press can't overtake `let_go`.
    let keys: Vec<String> = cmds.iter().flat_map(crate::controller::Runner::takeover_keys).collect();
    inner.controller_commands_at(cmds, t); // each at its own sample ([perf] timed)
    drop(m);
    inner.tell_units(&keys, Some(crate::controller::units::AZ));
    // Instant doubles happen here, at once (the app only updates its bookkeeping).
    for (deck, from) in doubles {
        let _ = inner.instant_double(deck, from);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ShownDeck {
    gen: u64,
    meta_hash: u64,
    art_hash: u64,
    grids_ptr: usize,
    grid_mode: u8,
    practice: bool,
    hot_cues: [HotCue; 8],
    memory_cues: [MemoryCue; protocol::MAX_MEMORY_CUES],
}

fn deck_memory_cues(mem: &[f64], total_ms: u32) -> [MemoryCue; protocol::MAX_MEMORY_CUES] {
    std::array::from_fn(|i| match mem.get(i).copied() {
        Some(s) if s.is_finite() && s >= 0.0 => {
            let ms = ((s * 1000.0).round() as u32).min(total_ms);
            MemoryCue::point(ms, 0)
        }
        _ => MemoryCue::empty(),
    })
}

fn deck_hot_cues(hotcues: &[f64; 8], total_ms: u32) -> [HotCue; 8] {
    std::array::from_fn(|i| {
        let s = hotcues[i];
        if s.is_finite() && s >= 0.0 {
            let ms = ((s * 1000.0).round() as u32).min(total_ms);
            HotCue::point(ms, crate::xdjaz_spec::HOT_CUE_COLORS[i])
        } else {
            HotCue::empty()
        }
    })
}

fn fnv1a_update(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn info_hashes(info: Option<&TrackInfo>) -> (u64, u64) {
    const OFFSET: u64 = 0xcbf29ce484222325;
    let Some(i) = info else { return (OFFSET, OFFSET) };
    let mut mh = OFFSET;
    mh = fnv1a_update(mh, i.title.as_bytes());
    mh = fnv1a_update(mh, &[0]);
    mh = fnv1a_update(mh, i.artist.as_bytes());
    mh = fnv1a_update(mh, &[0]);
    mh = fnv1a_update(mh, i.album.as_bytes());
    mh = fnv1a_update(mh, &[0, i.key as u8]);
    let ah = fnv1a_update(OFFSET, &i.artwork_jpeg);
    (mh, ah)
}

/// Where the AZ thread finds its unit.
pub(crate) enum Source {
    /// The real XDJ-AZ (CoreMIDI port "XDJ-AZ" + IOHID 2B73:004B; macOS).
    Hardware,
    /// A [`perform_xdjaz::sim::VirtualAz`]; MIDI input goes in through a [`MidiInlet`].
    Virtual { sim: SimHandle },
}

struct Session {
    az: XdjAz,
    midi_in: Option<midir::MidiInputConnection<()>>,
    hw_in_stop: Option<Arc<std::sync::atomic::AtomicBool>>,
    hw_in_thread: Option<std::thread::JoinHandle<()>>,
    /// When it was last opened (tried again while it doesn't open).
    midi_try: Instant,
    /// What each deck currently shows on the unit (supports incremental art/grid updates).
    shown: [Option<ShownDeck>; NDECK],
    /// Generation of the browser snapshot last sent to the unit.
    shown_browser: u64,
    /// Delayed relight after session start (unit finishes booting controls shortly after live).
    relight_at: Option<Instant>,
    /// Bitmask of decks awaiting a debounced display resend after `Bn 64 != 0` attach.
    reinit_display_mask: u8,
    /// Priority-200 SysEx queue (`@Dump`, `0x31` PlayStatusNotify, `0x32` BeatNotifyDJM).
    sysex_queue: VecDeque<Vec<u8>>,
    /// Priority-100 LED queue (`9D 0n`, `9n 22..29` immediate re-emit, `9n 21`, `9n 00/01`).
    hi_led_queue: VecDeque<[u8; 3]>,
    /// Coalesced outbound MIDI jog-ring queue (fair 2:1 with `led_queue` so rings never starve pads).
    ring_queue: VecDeque<[u8; 3]>,
    /// Coalesced outbound MIDI LED queue drained at `MIDI_OUT_INTERVAL` so 125 Hz `0x21` never stalls.
    led_queue: VecDeque<[u8; 3]>,
    /// Consecutive ring messages sent without yielding to a waiting `led_queue` message.
    ring_streak: u8,
    /// Last `0x31` status signature `(play_status, tempo_x100, orig_bpm_x100)` per deck.
    last_djm_status: [Option<(u8, i32, u32)>; NDECK],
    /// Last integer beat index notified via `0x32` per deck.
    last_djm_beat: [Option<i64>; NDECK],
    /// Earliest host instant the next paced non-SysEx MIDI message may be sent.
    next_midi_tx: Instant,
    heads: [Head; NDECK],
    was_live: bool,
    last_sessions: u32,
    load_retry_after: [Option<Instant>; NDECK],
    load_failures: [u32; NDECK],
    practice_mode: bool,
}

fn enqueue_coalesced(queue: &mut VecDeque<[u8; 3]>, bytes: &[u8]) {
    for chunk in bytes.chunks_exact(3) {
        let msg = [chunk[0], chunk[1], chunk[2]];
        if let Some(existing) = queue.iter_mut().find(|m| m[0] == msg[0] && m[1] == msg[1]) {
            *existing = msg;
        } else {
            queue.push_back(msg);
        }
    }
}

fn is_hi_led(st: u8, note: u8) -> bool {
    st == 0x9D || ((0x90..=0x93).contains(&st) && matches!(note, 0x00 | 0x01 | 0x21 | 0x22..=0x29))
}

fn is_button_led(st: u8) -> bool {
    (0x90..=0x93).contains(&st) || st == 0x9D
}

/// Coalesce LED updates into priority-100 (`hi_led_queue`) vs normal (`led_queue`), keeping deck
/// buttons ahead of performance pads so refusal double-blinks and mode LEDs never wait.
fn enqueue_leds_tiered(hi: &mut VecDeque<[u8; 3]>, normal: &mut VecDeque<[u8; 3]>, bytes: &[u8]) {
    for chunk in bytes.chunks_exact(3) {
        let msg = [chunk[0], chunk[1], chunk[2]];
        if is_hi_led(msg[0], msg[1]) {
            if let Some(existing) = hi.iter_mut().find(|m| m[0] == msg[0] && m[1] == msg[1]) {
                *existing = msg;
            } else {
                hi.push_back(msg);
            }
        } else if let Some(existing) = normal.iter_mut().find(|m| m[0] == msg[0] && m[1] == msg[1]) {
            *existing = msg;
        } else if is_button_led(msg[0]) {
            let pos = normal.iter().position(|m| !is_button_led(m[0])).unwrap_or(normal.len());
            normal.insert(pos, msg);
        } else {
            normal.push_back(msg);
        }
    }
}

/// Select the next paced non-SysEx MIDI message: priority-100 LEDs (`hi`) always win, then
/// fair 2:1 arbitration between jog rings (`ring`) and normal LEDs (`led`) prevents starvation.
fn pop_paced_midi(
    hi: &mut VecDeque<[u8; 3]>,
    ring: &mut VecDeque<[u8; 3]>,
    led: &mut VecDeque<[u8; 3]>,
    ring_streak: &mut u8,
) -> Option<[u8; 3]> {
    if let Some(m) = hi.pop_front() {
        *ring_streak = 0;
        Some(m)
    } else if !ring.is_empty() && (led.is_empty() || *ring_streak < 2) {
        *ring_streak = ring_streak.saturating_add(1);
        ring.pop_front()
    } else {
        *ring_streak = 0;
        led.pop_front().or_else(|| ring.pop_front())
    }
}

fn clear_midi_queues(s: &mut Session, inner: &Inner) {
    s.sysex_queue.clear();
    s.hi_led_queue.clear();
    s.ring_queue.clear();
    s.led_queue.clear();
    s.ring_streak = 0;
    inner.az.mapper.lock().unwrap_or_else(|e| e.into_inner()).clear_led_cache();
}

fn port_present(src: &Source) -> bool {
    match src {
        Source::Hardware => {
            crate::midi_io::ensure_coremidi_runloop();
            crate::midi_io::list_ports().iter().any(|p| p.contains(PORT_MATCH))
        }
        Source::Virtual { sim, .. } => !sim.lock().unplugged,
    }
}

fn open(src: &Source, inlet: &MidiInlet) -> Result<Session, String> {
    match src {
        Source::Hardware => open_hardware(inlet),
        Source::Virtual { sim, .. } => {
            let sim = sim.clone();
            let az = XdjAz::with_opener(Box::new(move || sim.open().map(|t| Box::new(t) as Box<dyn Transport>)))
                .map_err(|e| e.to_string())?;
            Ok(Session {
                az,
                midi_in: None,
                hw_in_stop: None,
                hw_in_thread: None,
                midi_try: Instant::now(),
                shown: [None; NDECK],
                shown_browser: 0,
                relight_at: None,
                reinit_display_mask: 0,
                sysex_queue: VecDeque::new(),
                hi_led_queue: VecDeque::new(),
                ring_queue: VecDeque::new(),
                led_queue: VecDeque::new(),
                ring_streak: 0,
                last_djm_status: [None; NDECK],
                last_djm_beat: [None; NDECK],
                next_midi_tx: Instant::now(),
                heads: [Head::default(); NDECK],
                was_live: false,
                last_sessions: 0,
                load_retry_after: [None; NDECK],
                load_failures: [0; NDECK],
                practice_mode: false,
            })
        }
    }
}

fn open_hardware(inlet: &MidiInlet) -> Result<Session, String> {
    crate::midi_io::ensure_coremidi_runloop();
    let mut az = XdjAz::open().map_err(|e| e.to_string())?;
    let (conn, stop, worker) = start_hw_midi_in(inlet)?;
    az.set_nonblocking_hid(true);
    Ok(Session {
        az,
        midi_in: Some(conn),
        hw_in_stop: Some(stop),
        hw_in_thread: Some(worker),
        midi_try: Instant::now(),
        shown: [None; NDECK],
        shown_browser: 0,
        relight_at: None,
        reinit_display_mask: 0,
        sysex_queue: VecDeque::new(),
        hi_led_queue: VecDeque::new(),
        ring_queue: VecDeque::new(),
        led_queue: VecDeque::new(),
        ring_streak: 0,
        last_djm_status: [None; NDECK],
        last_djm_beat: [None; NDECK],
        next_midi_tx: Instant::now(),
        heads: [Head::default(); NDECK],
        was_live: false,
        last_sessions: 0,
        load_retry_after: [None; NDECK],
        load_failures: [0; NDECK],
        practice_mode: false,
    })
}

pub(crate) fn run(inner: Arc<Inner>, src: Source) {
    crate::health::raise_thread_qos(); // [r35] the unit's jog rings and screens follow the decks from here
    let inlet = MidiInlet(Arc::downgrade(&inner));
    let hardware = matches!(src, Source::Hardware);
    let mut sess: Option<Session> = None;
    let mut last_try = Instant::now() - RETRY_EVERY;
    let mut last_midi_gen: Option<u64> = None;
    let mut last_port_seen = false;
    let (mut last_led, mut last_ring) = (Instant::now(), Instant::now());
    let mut next_state = Instant::now();
    let mut timing = Timing::default();
    let mut routed = false;
    let t0 = Instant::now();
    while !inner.stop.load(Ordering::SeqCst) {
        let enabled = inner.az.enabled.load(Ordering::SeqCst);
        if !enabled {
            if let Some(s) = sess.take() {
                close(&inner, s);
            }
            if routed {
                inner.output.set_route(Route::Default);
                routed = false;
            }
            set_status(&inner, |st| {
                st.connected = false;
                st.live = false;
                st.audio = false;
            });
            std::thread::sleep(Duration::from_millis(200));
            continue;
        }
        if sess.is_none() {
            if last_try.elapsed() >= RETRY_EVERY {
                last_try = Instant::now();
                let midi_gen = crate::midi_io::setup_gen();
                let listeners_ok = crate::midi_io::midi_listeners_ok();
                let should_check = !hardware || !listeners_ok || last_midi_gen != Some(midi_gen);
                let present = if should_check {
                    let p = port_present(&src);
                    last_midi_gen = Some(midi_gen);
                    last_port_seen = p;
                    p
                } else {
                    last_port_seen
                };
                if present {
                    match open(&src, &inlet) {
                        Ok(mut s) => {
                            s.practice_mode = inner.az.practice_mode.load(Ordering::SeqCst);
                            inner.az.mapper.lock().unwrap_or_else(|e| e.into_inner()).reset_connection();
                            sess = Some(s);
                            set_status(&inner, |st| {
                                st.connected = true;
                                st.error = None;
                            });
                        }
                        Err(e) => set_status(&inner, |st| {
                            st.connected = false;
                            st.error = Some(e);
                        }),
                    }
                } else {
                    set_status(&inner, |st| {
                        st.connected = false;
                        st.live = false;
                        st.error = None;
                    });
                }
            }
            if sess.is_none() {
                if routed {
                    inner.output.set_route(Route::Default);
                    routed = false;
                }
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        }
        let s = sess.as_mut().unwrap();

        // Session: keep-alive, HID input (liveness + active deck layers), reconnect after a replug.
        // Wait until the next deck-state send, pending HID fragment, or paced MIDI message is due.
        let now_wait = Instant::now();
        let mut wait = next_state.saturating_duration_since(now_wait).min(Duration::from_millis(8));
        if hardware && s.az.has_pending_hid() {
            wait = wait.min(Duration::from_micros(500));
        }
        if hardware && (!s.sysex_queue.is_empty() || !s.hi_led_queue.is_empty() || !s.ring_queue.is_empty() || !s.led_queue.is_empty()) {
            wait = wait.min(s.next_midi_tx.saturating_duration_since(now_wait));
        }
        let reports = s.az.pump(wait.max(Duration::from_micros(200)));
        for r in reports {
            if let Some(inp) = protocol::parse_input(&r) {
                s.az.set_deck_flags(inp.deck_flags);
                let left = if inp.left_is_deck3 { 2 } else { 0 };
                let right = if inp.right_is_deck4 { 3 } else { 1 };
                let released = inner
                    .az
                    .mapper
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .set_active_layers(left, right);
                inner.controller_commands(released);
            }
        }
        let live = s.az.is_live();
        let session_changed = live && s.az.sessions != s.last_sessions;
        if (live && !s.was_live) || session_changed {
            inner.output.health.record_diag("xdjaz", format!("session live (sessions={})", s.az.sessions));
            // (Re)started session: request control state dump, redraw screens and LEDs, and schedule a relight.
            s.shown = [None; NDECK];
            s.shown_browser = 0;
            s.load_retry_after = [None; NDECK];
            s.load_failures = [0; NDECK];
            s.last_djm_status = [None; NDECK];
            s.last_djm_beat = [None; NDECK];
            s.reinit_display_mask = 0;
            s.relight_at = Some(Instant::now() + Duration::from_secs(1));
            last_led = Instant::now() - LED_EVERY;
            last_ring = Instant::now() - RING_EVERY;
            if hardware && s.az.sessions > 1 {
                // It was away: the old MIDI connection may be to a unit that no longer exists. A new one, as at the start.
                s.midi_in = None;
                s.midi_try = Instant::now() - RETRY_EVERY;
            }
            {
                let mut m = inner.az.mapper.lock().unwrap_or_else(|e| e.into_inner());
                m.reset_connection();
                m.clear_led_cache();
            }
            s.sysex_queue.push_back(protocol::DUMP_SYSEX.to_vec());
        }
        if !live && s.was_live {
            inner.output.health.record_diag("xdjaz", "session lost");
            clear_midi_queues(s, &inner);
            s.load_retry_after = [None; NDECK];
            s.load_failures = [0; NDECK];
            s.reinit_display_mask = 0;
            let_go(&inner);
            inner.az.mapper.lock().unwrap_or_else(|e| e.into_inner()).reset_connection();
        }
        s.was_live = live;
        if live {
            s.last_sessions = s.az.sessions;
        }
        if live && hardware && s.midi_in.is_none() && s.midi_try.elapsed() >= RETRY_EVERY {
            s.midi_try = Instant::now();
            stop_hw_midi_in(s);
            let r = start_hw_midi_in(&inlet);
            set_status(&inner, |st| st.error = r.as_ref().err().cloned());
            if let Ok((conn, stop, worker)) = r {
                s.midi_in = Some(conn);
                s.hw_in_stop = Some(stop);
                s.hw_in_thread = Some(worker);
            }
        }

        // Audio: external-mixer mode while the unit is live.
        // (a virtual unit has no audio device)
        let want_route = live && hardware && inner.az.auto_audio.load(Ordering::SeqCst);
        if want_route != routed {
            inner.output.set_route(if want_route {
                Route::External { device: AZ_AUDIO_NAME.into(), pairs: AZ_PAIRS.to_vec() }
            } else {
                Route::Default
            });
            routed = want_route;
        }

        if live {
            let practice = inner.az.practice_mode.load(Ordering::SeqCst);
            if practice != s.practice_mode {
                s.practice_mode = practice;
                s.shown_browser = 0;
            }
            let reinit_mask = inner.az.mapper.lock().unwrap_or_else(|e| e.into_inner()).take_reinit_decks();
            if reinit_mask != 0 {
                inner.output.health.record_diag("xdjaz", format!("deck attach reinit mask=0x{reinit_mask:02x}"));
                let _ = s.az.set_app_name("SUMMIT");
                last_led = Instant::now() - LED_EVERY;
                last_ring = Instant::now() - RING_EVERY;
                s.reinit_display_mask |= reinit_mask;
                s.relight_at = Some(Instant::now() + Duration::from_secs(1));
            }
            // Screens: (re)load decks whose track/metadata changed, or incrementally update only
            // artwork (`0x33`), beat grid (`0x2f`), and detail waveform (`0x2e`) without wiping
            // live `0x21` state or the full-track overview (`0x2c`).
            let grid_snap = inner.snapshot();
            for d in 0..NDECK {
                let (gen, status, track, info) = inner.deck_display(d);
                let grids = inner.deck_grids(d);
                let mode = grid_snap.decks[d].grid_mode;
                let (meta_hash, art_hash) = info_hashes(info.as_deref());
                let grids_ptr = grids.as_ref().map(|g| Arc::as_ptr(g) as usize).unwrap_or(0);
                let total_ms = track.as_ref().map(|t| (t.duration() * 1000.0).round() as u32).unwrap_or(0);
                let hot_cues = if grid_snap.decks[d].gen == gen {
                    deck_hot_cues(&grid_snap.decks[d].hotcues, total_ms)
                } else {
                    [HotCue::empty(); 8]
                };
                let memory_cues = if grid_snap.decks[d].gen == gen {
                    deck_memory_cues(&grid_snap.decks[d].memory, total_ms)
                } else {
                    [MemoryCue::empty(); protocol::MAX_MEMORY_CUES]
                };
                let want = (status == "ready").then_some(ShownDeck { gen, meta_hash, art_hash, grids_ptr, grid_mode: mode, practice, hot_cues, memory_cues });
                if s.shown[d] != want {
                    let retry_blocked = s.load_retry_after[d].is_some_and(|t| Instant::now() < t);
                    let gen_changed = s.shown[d].map(|p| p.gen) != want.map(|n| n.gen);
                    if retry_blocked && !gen_changed {
                        continue;
                    }
                    if gen_changed {
                        s.load_retry_after[d] = None;
                        s.load_failures[d] = 0;
                    }
                    let mut did_full_load = false;
                    let ok = match (&track, s.shown[d], want) {
                        (Some(t), Some(prev), Some(next)) if prev.gen == next.gen && prev.meta_hash == next.meta_hash => {
                            let mut all_ok = true;
                            if prev.art_hash != next.art_hash {
                                let jpeg = info
                                    .as_deref()
                                    .map(|i| i.artwork_jpeg.as_slice())
                                    .filter(|b| b.len() <= 0x4afde)
                                    .unwrap_or(&[]);
                                all_ok &= s.az.update_artwork(d as u8 + 1, jpeg).is_ok();
                            }
                            if prev.hot_cues != next.hot_cues {
                                all_ok &= s.az.update_hot_cues(d as u8 + 1, &next.hot_cues).is_ok();
                            }
                            if prev.memory_cues != next.memory_cues {
                                all_ok &= s.az.update_memory_cues(d as u8 + 1, &next.memory_cues).is_ok();
                            }
                            if prev.practice != next.practice {
                                let ds = &grid_snap.decks[d];
                                let orig = if ds.local_bpm > 0.0 { ds.local_bpm } else { ds.bpm };
                                all_ok &= s.az.update_bpm_text(d as u8 + 1, if practice { 0.0 } else { orig.max(0.0) as f32 }).is_ok();
                                if practice {
                                    all_ok &= s.az.update_detail_and_grid(d as u8 + 1, &[], &[]).is_ok();
                                } else {
                                    let m = if mode == 1 { crate::grid::GridMode::Dynamic } else { crate::grid::GridMode::Static };
                                    let g = grids.as_ref().and_then(|g| g.get(m)).or(t.grid.as_ref());
                                    let az_t = az_track_grid(t, info.as_deref(), g);
                                    all_ok &= s.az.update_detail_and_grid(d as u8 + 1, &az_t.detail, &az_t.grid).is_ok();
                                }
                            } else if prev.grids_ptr != next.grids_ptr || prev.grid_mode != next.grid_mode {
                                if practice {
                                    all_ok &= s.az.update_grid(d as u8 + 1, &[]).is_ok();
                                } else {
                                    let m = if mode == 1 { crate::grid::GridMode::Dynamic } else { crate::grid::GridMode::Static };
                                    let g = grids.as_ref().and_then(|g| g.get(m)).or(t.grid.as_ref());
                                    let total_ms = (t.duration() * 1000.0).round() as u32;
                                    let beats = match g {
                                        Some(g) => grid_beats(g, total_ms),
                                        None if t.bpm.unwrap_or(0.0) > 0.0 => {
                                            protocol::even_grid(t.bpm.unwrap_or(0.0) as f32, (t.beat_offset * 1000.0) as f32, total_ms)
                                        }
                                        None => Vec::new(),
                                    };
                                    all_ok &= s.az.update_grid(d as u8 + 1, &beats).is_ok();
                                }
                            }
                            all_ok
                        }
                        (Some(t), _, Some(next)) => {
                            did_full_load = true;
                            let m = if mode == 1 { crate::grid::GridMode::Dynamic } else { crate::grid::GridMode::Static };
                            let g = grids.as_ref().and_then(|g| g.get(m)).or(t.grid.as_ref());
                            let mut az_t = az_track_grid(t, info.as_deref(), g);
                            az_t.hot_cues = next.hot_cues;
                            az_t.memory_cues = next.memory_cues.to_vec();
                            if practice {
                                az_t.bpm = 0.0;
                                az_t.detail.clear();
                                az_t.grid.clear();
                            }
                            s.az.load(d as u8 + 1, &az_t).is_ok()
                        }
                        _ => !s.az.is_loaded(d as u8 + 1) || s.az.unload(d as u8 + 1).is_ok(),
                    };
                    if ok {
                        s.shown[d] = want;
                        s.load_retry_after[d] = None;
                        s.load_failures[d] = 0;
                        if gen_changed || did_full_load {
                            if let Some(next) = want {
                                inner.az.mapper.lock().unwrap_or_else(|e| e.into_inner()).invalidate_deck_pad_leds(d as u8);
                                last_led = Instant::now() - LED_EVERY;
                                inner.output.health.record_diag("xdjaz", format!("deck {} display loaded gen={}", d + 1, next.gen));
                            } else {
                                inner.output.health.record_diag("xdjaz", format!("deck {} display unloaded", d + 1));
                            }
                        }
                    } else {
                        const BACKOFF_MS: [u64; 3] = [1000, 2000, 5000];
                        let idx = (s.load_failures[d] as usize).min(BACKOFF_MS.len() - 1);
                        s.load_failures[d] = s.load_failures[d].saturating_add(1);
                        s.load_retry_after[d] = Some(Instant::now() + Duration::from_millis(BACKOFF_MS[idx]));
                        inner.output.health.record_diag("xdjaz", format!("deck {} display upload failed (attempt {})", d + 1, s.load_failures[d]));
                    }
                }
            }
            // Browser list / detail / thumbnail on the 10.1" Software Control screen.
            let pending_browser = {
                let slot = inner.az.browser.lock().unwrap_or_else(|e| e.into_inner());
                if slot.0 != s.shown_browser {
                    slot.1.clone().map(|b| (slot.0, b))
                } else {
                    None
                }
            };
            if let Some((gen, b)) = pending_browser {
                let view = BrowserView {
                    title: b.title,
                    lines: b
                        .rows
                        .into_iter()
                        .take(protocol::BROWSE_MAX_LINES)
                        .map(|r| BrowseLine {
                            icon: if r.folder { BrowseIcon::Folder } else { BrowseIcon::Track },
                            selected: r.selected,
                            loaded: false,
                            bpm: if practice { None } else { r.bpm },
                            key: shifted_key(r.key, 0.0),
                            text: r.text,
                        })
                        .collect(),
                    detail: b.detail.map(|d| BrowseDetail {
                        title: d.title,
                        artist: d.artist,
                        duration_s: d.duration_s,
                        bpm: if practice { None } else { d.bpm },
                        key_text: d.key_text,
                        genre: d.genre,
                        rating: d.rating,
                        color_id: d.color_id,
                        album: d.album,
                    }),
                    art_jpeg: b.art_jpeg,
                };
                if s.az.set_browser(&view).is_ok() {
                    s.shown_browser = gen;
                }
            }
            let now = Instant::now();
            if s.relight_at.is_some_and(|t| now >= t) {
                s.relight_at = None;
                let snap = inner.snapshot();
                let reinit_disp = std::mem::replace(&mut s.reinit_display_mask, 0);
                if reinit_disp != 0 {
                    for d in 0..NDECK {
                        if reinit_disp & (1 << d) != 0 && !snap.decks[d].playing {
                            s.shown[d] = None;
                            s.load_retry_after[d] = None;
                            s.load_failures[d] = 0;
                        }
                    }
                    s.shown_browser = 0;
                }
                let now_s = crate::state::host_seconds(crate::state::host_ticks());
                let blink = (t0.elapsed().as_millis() / 300) % 2 == 0;
                let (led_out, ring_out) = {
                    let mut m = inner.az.mapper.lock().unwrap_or_else(|e| e.into_inner());
                    m.clear_led_cache();
                    (m.led_updates_at(&snap, blink, true, now_s), m.ring_updates(&snap, true))
                };
                enqueue_leds_tiered(&mut s.hi_led_queue, &mut s.led_queue, &led_out);
                enqueue_coalesced(&mut s.ring_queue, &ring_out);
                last_led = now;
                last_ring = now;
            }
            if now >= next_state {
                // Fixed cadence: the next send is due one period after this one was due, so jitter
                // doesn't accumulate; after a stall (track upload) restart from now.
                next_state += STATE_EVERY;
                if next_state <= now {
                    next_state = now + STATE_EVERY;
                }
                timing.tick(now);
                let snap = inner.snapshot();
                // The snapshot is from the last audio callback (~5 ms steps): extrapolate playing
                // decks to now with their platter speed, so positions advance smoothly.
                let age = (crate::state::host_seconds(crate::state::host_ticks())
                    - crate::state::host_seconds(snap.host_ticks))
                .clamp(0.0, 0.05);
                for d in 0..NDECK {
                    let ds = &snap.decks[d];
                    let pos = if s.shown[d].is_some() {
                        let pos = if ds.running { (ds.heard + ds.heard_rate * age).clamp(0.0, ds.duration) } else { ds.heard };
                        let moving = if ds.running { ds.heard_rate } else { 0.0 };
                        Some(s.heads[d].follow(pos, moving, now).clamp(0.0, ds.duration.max(0.0)))
                    } else {
                        None
                    };
                    let st = s.az.deck_state_mut(d as u8 + 1);
                    st.tempo_range = TempoRange::from_percent(ds.pitch_range);
                    st.tempo_pct = ((ds.rate - 1.0) * 100.0) as f32;
                    st.master_tempo = ds.keylock;
                    st.master = ds.master;
                    st.sync_mode = if ds.synced { SyncMode::On } else { SyncMode::Off };
                    st.quantize = ds.quantize;
                    st.key_sync = ds.key_sync;
                    st.slip = ds.slip;
                    if let Some(pos) = pos {
                        let rules = crate::domain::eval_deck(&snap, d);
                        st.play_status = match rules.transport {
                            crate::domain::TransportState::Empty | crate::domain::TransportState::Loading => PlayStatus::Unloaded,
                            crate::domain::TransportState::Playing | crate::domain::TransportState::Previewing => PlayStatus::Playing,
                            crate::domain::TransportState::PausedAtCue => PlayStatus::Cued,
                            crate::domain::TransportState::PausedElsewhere => PlayStatus::Paused,
                        };
                        st.current_ms = (pos * 1000.0).round() as i64;
                        if practice {
                            st.original_bpm = 0.0;
                            st.bpm = 0.0;
                        } else {
                            let orig = if ds.local_bpm > 0.0 { ds.local_bpm } else { ds.bpm };
                            st.original_bpm = orig.max(0.0) as f32;
                            st.bpm = (orig.max(0.0) * ds.rate) as f32;
                        }
                        st.key = shifted_key(ds.key, ds.key_shift);
                        st.key_shift = ds.key_shift.round().clamp(-12.0, 12.0) as i8;
                        st.cue_ms = ds.cue_point.is_finite().then(|| (ds.cue_point.max(0.0) * 1000.0).round() as u32);
                        st.cue_kind = if st.cue_ms.is_some() { 1 } else { 0 };
                        st.cue_color = 0;
                        st.jog_touch = ds.scratch;
                        st.auto_cue = !matches!(snap.auto_cue, crate::command::AutoCueMode::Off);
                        st.slip_active = ds.slip && ds.slip_position.is_finite();
                        st.slip_ms = ds.slip_position.is_finite().then(|| (ds.slip_position.max(0.0) * 1000.0).round() as u32);
                        st.loop_active = ds.loop_start.is_finite() && ds.loop_end.is_finite();
                        st.loop_in_ms = ds.loop_start.is_finite().then(|| (ds.loop_start.max(0.0) * 1000.0).round() as u32);
                        st.loop_out_ms = ds.loop_end.is_finite().then(|| (ds.loop_end.max(0.0) * 1000.0).round() as u32);
                        st.loop_beats = ds.loop_beats as f32;

                        // Emit 0x31 PlayStatusNotify and 0x32 BeatNotifyDJM SysEx for hardware mixer Beat FX sync.
                        let djm_status = st.play_status as u8;
                        // Rekordbox 0x101b43a30 scales rate*10000 by 104.8576 (Q4.20 = 0x100000 at 1.0x).
                        let tempo_raw = (ds.rate * 10_000.0).max(0.0);
                        let orig_bpm_x100 = if practice { 0 } else { (st.original_bpm.max(0.0) * 100.0).round() as u32 };
                        let sig = (djm_status, ((ds.rate - 1.0) * 10000.0).round() as i32, orig_bpm_x100);
                        if s.last_djm_status[d] != Some(sig) {
                            s.last_djm_status[d] = Some(sig);
                            s.sysex_queue.push_back(protocol::play_status_sysex(d as u8, djm_status, tempo_raw, orig_bpm_x100).to_vec());
                        }
                        if ds.playing && ds.beat.is_finite() && !practice {
                            let beat_idx = ds.beat.floor() as i64;
                            if s.last_djm_beat[d] != Some(beat_idx) {
                                s.last_djm_beat[d] = Some(beat_idx);
                                s.sysex_queue.push_back(protocol::beat_notify_sysex(d as u8, ds.beat_in_bar as i32, -1, orig_bpm_x100, 0, 0).to_vec());
                            }
                        } else {
                            s.last_djm_beat[d] = None;
                        }
                    } else {
                        let unloaded_sig = (PlayStatus::Unloaded as u8, 0i32, 0u32);
                        if s.last_djm_status[d].is_some_and(|prev| prev != unloaded_sig) {
                            s.last_djm_status[d] = Some(unloaded_sig);
                            s.sysex_queue.push_back(protocol::play_status_sysex(d as u8, PlayStatus::Unloaded as u8, 0.0, 0).to_vec());
                        }
                        s.last_djm_beat[d] = None;
                    }
                }
                let _ = s.az.send_state();
            }
            if hardware && s.az.has_pending_hid() {
                let _ = s.az.flush_hid_budget(4);
            }
            if now - last_led >= LED_EVERY {
                last_led = now;
                let snap = inner.snapshot();
                let now_s = crate::state::host_seconds(crate::state::host_ticks());
                let blink = (t0.elapsed().as_millis() / 300) % 2 == 0;
                let (imm, out) = {
                    let mut m = inner.az.mapper.lock().unwrap_or_else(|e| e.into_inner());
                    (m.take_immediate_leds(), m.led_updates_at(&snap, blink, false, now_s))
                };
                for msg in imm {
                    enqueue_coalesced(&mut s.hi_led_queue, &msg);
                }
                if !out.is_empty() {
                    enqueue_leds_tiered(&mut s.hi_led_queue, &mut s.led_queue, &out);
                }
            }
            if now - last_ring >= RING_EVERY {
                last_ring = now;
                let snap = inner.snapshot();
                let out = inner.az.mapper.lock().unwrap_or_else(|e| e.into_inner()).ring_updates(&snap, false);
                if !out.is_empty() {
                    enqueue_coalesced(&mut s.ring_queue, &out);
                }
            }
            // Priority outbound MIDI pacing: SysEx (200) > hi_led (100) > fair 2:1 ring / normal led.
            // On hardware, send one message per 2 ms so neither LEDs nor rings starve each other or
            // stall 125 Hz `0x21`. On `Source::Virtual`, drain immediately.
            let has_midi = !s.sysex_queue.is_empty() || !s.hi_led_queue.is_empty() || !s.ring_queue.is_empty() || !s.led_queue.is_empty();
            if has_midi {
                if hardware {
                    if let Some(sysex) = s.sysex_queue.pop_front() {
                        if s.az.send_midi(&sysex).is_err() {
                            clear_midi_queues(s, &inner);
                        }
                    } else if now >= s.next_midi_tx {
                        let msg = pop_paced_midi(&mut s.hi_led_queue, &mut s.ring_queue, &mut s.led_queue, &mut s.ring_streak);
                        if let Some(msg) = msg {
                            s.next_midi_tx = now + MIDI_OUT_INTERVAL;
                            if s.az.send_midi(&msg).is_err() {
                                clear_midi_queues(s, &inner);
                            }
                        }
                    }
                } else {
                    while let Some(sysex) = s.sysex_queue.pop_front() {
                        if s.az.send_midi(&sysex).is_err() {
                            clear_midi_queues(s, &inner);
                            break;
                        }
                    }
                    let mut batch = Vec::with_capacity((s.hi_led_queue.len() + s.ring_queue.len() + s.led_queue.len()) * 3);
                    while let Some(msg) = s.hi_led_queue.pop_front() {
                        batch.extend_from_slice(&msg);
                    }
                    while let Some(msg) = s.ring_queue.pop_front() {
                        batch.extend_from_slice(&msg);
                    }
                    while let Some(msg) = s.led_queue.pop_front() {
                        batch.extend_from_slice(&msg);
                    }
                    if !batch.is_empty() && s.az.send_midi(&batch).is_err() {
                        clear_midi_queues(s, &inner);
                    }
                }
            }
        }
        let sessions = s.az.sessions;
        let (hz, jit) = timing.stats();
        set_status(&inner, |st| {
            st.live = live;
            st.sessions = sessions;
            st.audio = routed;
            st.state_hz = hz;
            st.state_jitter_ms = jit;
        });
    }
    if let Some(s) = sess.take() {
        close(&inner, s);
    }
    if routed {
        inner.output.set_route(Route::Default);
    }
}

/// The play head the unit shows. The engine's position comes from the last audio callback, and those are not evenly spaced
/// (a loaded Mac: many ms late); sent as it was, the waveform on the unit twitched, even backwards. This one runs on at the
/// deck's speed and takes the difference in slowly; a jump, a stop or a change of direction shows at once.
#[derive(Default, Clone, Copy)]
struct Head {
    at: f64,
    speed: f64,
    when: Option<Instant>,
}

impl Head {
    /// Further off than this it isn't jitter: a jump, a loop's seam, a hot cue.
    const JUMP: f64 = 0.05;
    fn follow(&mut self, pos: f64, speed: f64, now: Instant) -> f64 {
        let dt = self.when.map_or(1.0, |w| now.saturating_duration_since(w).as_secs_f64());
        let run = self.at + speed * dt;
        let off = pos - run;
        // (A scratch changes speed all the time: there the hand's own position counts.)
        let steady = speed != 0.0 && (speed - self.speed).abs() < 0.02 && dt < 0.1 && off.abs() < Self::JUMP;
        self.at = if steady {
            // At most a tenth of the way travelled, so it never stands still or turns round.
            let most = 0.1 * (speed * dt).abs();
            run + (off * 0.1).clamp(-most, most)
        } else {
            pos
        };
        self.speed = speed;
        self.when = Some(now);
        self.at
    }
}

/// Deck-state send timing over the last ~2 s: rate and the worst deviation from the period.
#[derive(Default)]
struct Timing {
    last: Option<Instant>,
    dts: std::collections::VecDeque<f64>,
}

impl Timing {
    fn tick(&mut self, now: Instant) {
        if let Some(l) = self.last {
            if self.dts.len() >= 250 {
                self.dts.pop_front();
            }
            self.dts.push_back((now - l).as_secs_f64() * 1000.0);
        }
        self.last = Some(now);
    }
    /// (Hz, p99 |dt − period| in ms)
    fn stats(&self) -> (f64, f64) {
        if self.dts.is_empty() {
            return (0.0, 0.0);
        }
        let mean = self.dts.iter().sum::<f64>() / self.dts.len() as f64;
        let p = STATE_EVERY.as_secs_f64() * 1000.0;
        let mut dev: Vec<f64> = self.dts.iter().map(|d| (d - p).abs()).collect();
        dev.sort_by(|a, b| a.total_cmp(b));
        (1000.0 / mean, dev[(dev.len() * 99 / 100).min(dev.len() - 1)])
    }
}

/// [units] The unit is gone: nothing its buttons held stays held.
fn let_go(inner: &Inner) {
    let mut m = inner.az.mapper.lock().unwrap_or_else(|e| e.into_inner());
    let up = m.let_go();
    inner.controller_commands(up);
}

fn close(inner: &Inner, mut s: Session) {
    stop_hw_midi_in(&mut s);
    let_go(inner);
    let off = inner.az.mapper.lock().unwrap_or_else(|e| e.into_inner()).all_off();
    let _ = s.az.send_midi_unpaced(&off);
    s.az.finalize();
    for d in 1..=NDECK as u8 {
        if s.az.is_loaded(d) {
            let _ = s.az.unload(d);
        }
    }
    drop(s); // ends the session: app name cleared, HID and MIDI closed
}

fn set_status(inner: &Inner, f: impl FnOnce(&mut crate::xdjaz_map::AzState)) {
    let mut st = inner.az.status.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut st);
}

/// Engine key code (+ shift) → display key.
fn shifted_key(key: i8, shift: f64) -> Option<Key> {
    if !(0..=23).contains(&key) {
        return None;
    }
    let tonic = ((key % 12) as i32 + shift.round() as i32).rem_euclid(12) as u8;
    Some(Key { tonic, minor: key >= 12 })
}

fn rgb565(r: f32, g: f32, b: f32) -> u16 {
    let c = |x: f32, bits: u32| (x.clamp(0.0, 1.0) * ((1 << bits) - 1) as f32).round() as u16;
    (c(r, 5) << 11) | (c(g, 6) << 5) | c(b, 5)
}

/// Band peaks (low, mid, high 0..255) → colour, rekordbox 3-band style: low = blue,
/// mid = amber, high = white, normalised so the strongest channel is full.
fn band_colour(l: u8, m: u8, h: u8) -> (f32, f32, f32) {
    let (l, m, h) = (l as f32 / 255.0, m as f32 / 255.0, h as f32 / 255.0);
    let r = 0.1 * l + 1.0 * m + 0.9 * h;
    let g = 0.35 * l + 0.6 * m + 0.9 * h;
    let b = 1.0 * l + 0.1 * m + 0.9 * h;
    let mx = r.max(g).max(b).max(1e-6);
    (r / mx, g / mx, b / mx)
}

/// Engine track + app info → what the AZ draws.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn az_track(t: &Track, info: Option<&TrackInfo>) -> AzTrack {
    az_track_grid(t, info, t.grid.as_ref())
}

/// [sync] The unit's beat grid (beat number in bar, ms) from the deck's selected grid: its
/// beat and bar counters and grid lines follow a dynamic grid's beats exactly.
pub(crate) fn grid_beats(g: &crate::grid::Grid, total_ms: u32) -> Vec<(u8, u32)> {
    g.beats_between(0.0, total_ms as f64 / 1000.0)
        .into_iter()
        .take(0xffff)
        .map(|(t, in_bar, _)| (in_bar.clamp(1, 4), (t * 1000.0).max(0.0) as u32))
        .collect()
}

pub(crate) fn az_track_grid(t: &Track, info: Option<&TrackInfo>, g: Option<&crate::grid::Grid>) -> AzTrack {
    let total_ms = (t.duration() * 1000.0).round() as u32;
    let wf = &t.waveform; // 150 bins/s × (low, mid, high)
    let bins = wf.len() / 3;
    let bin = |i: usize| (wf[3 * i], wf[3 * i + 1], wf[3 * i + 2]);
    // Detail: the engine's 150 bins/s are exactly the unit's 150 entries/s.
    let detail: Vec<u16> = (0..bins)
        .map(|i| {
            let (l, m, h) = bin(i);
            let (r, g, b) = band_colour(l, m, h);
            let peak = l.max(m).max(h) as f32 / 255.0;
            protocol::detail_entry((r * 7.0) as u8, (g * 7.0) as u8, (b * 7.0) as u8, (peak * 31.0).round() as u8)
        })
        .collect();
    let overview: Vec<OverviewCol> = (0..protocol::OVERVIEW_COLS)
        .map(|c| {
            let a = c * bins / protocol::OVERVIEW_COLS;
            let e = ((c + 1) * bins / protocol::OVERVIEW_COLS).max(a + 1).min(bins);
            let (mut pl, mut pm, mut ph, mut sum, mut n) = (0u8, 0u8, 0u8, 0f32, 0f32);
            for i in a..e {
                let (l, m, h) = bin(i);
                pl = pl.max(l);
                pm = pm.max(m);
                ph = ph.max(h);
                sum += l.max(m).max(h) as f32;
                n += 1.0;
            }
            let (r, g, b) = band_colour(pl, pm, ph);
            let peak = pl.max(pm).max(ph) as f32 / 255.0;
            let mean = if n > 0.0 { sum / n / 255.0 } else { 0.0 };
            OverviewCol {
                color1: rgb565(r, g, b),
                color2: rgb565(1.0, 1.0, 1.0),
                h1: (peak * 63.0).round() as u8,
                h2: (mean * 40.0).round() as u8,
                kind: 0,
            }
        })
        .collect();
    let bpm = g.map(|g| g.bpm).or(t.bpm).unwrap_or(0.0) as f32;
    let grid = match g {
        Some(g) => grid_beats(g, total_ms),
        None if bpm > 0.0 => protocol::even_grid(bpm, (t.beat_offset * 1000.0) as f32, total_ms),
        None => Vec::new(),
    };
    let (title, artist, album, key, art) = match info {
        Some(i) => (i.title.clone(), i.artist.clone(), i.album.clone(), i.key, i.artwork_jpeg.clone()),
        None => (String::new(), String::new(), String::new(), -1, Vec::new()),
    };
    AzTrack {
        title,
        artist,
        album,
        bpm,
        key: shifted_key(key, 0.0),
        total_ms,
        art_jpeg: if art.len() <= 0x4afde { art } else { Vec::new() },
        overview,
        detail,
        grid,
        hot_cues: [HotCue::empty(); 8],
        memory_cues: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shown_play_head_ignores_late_callbacks_and_follows_jumps() {
        let t0 = Instant::now();
        let mut h = Head::default();
        let (mut last, mut worst) = (0.0, 0.0f64);
        for i in 0..500 {
            let t = i as f64 * 0.008;
            let late = [0.0, 0.004, 0.019, 0.011, 0.0][i % 5];   // what a callback that came late takes off
            let p = h.follow(10.0 + t - late, 1.0, t0 + Duration::from_secs_f64(t));
            if i > 100 {
                worst = worst.max((p - last - 0.008).abs());
            }
            assert!(i == 0 || p > last, "backwards at {i}");
            last = p;
        }
        assert!(worst < 0.001, "steps off by {worst}");
        assert!((last - (10.0 + 499.0 * 0.008)).abs() < 0.02);
        // A hot cue, a stop, and reverse show at once.
        let t = t0 + Duration::from_secs_f64(4.0);
        assert_eq!(h.follow(30.0, 1.0, t), 30.0);
        assert_eq!(h.follow(30.01, 0.0, t + Duration::from_millis(8)), 30.01);
        assert_eq!(h.follow(30.0, -1.0, t + Duration::from_millis(16)), 30.0);
    }

    #[test]
    fn track_conversion() {
        let mut t = Track::from_samples(vec![0.0; 2 * 48000 * 10], 48000, Some(128.0));
        t.waveform = (0..1500).flat_map(|i| [(i % 256) as u8, 100, 30]).collect();
        let info = TrackInfo { title: "T".into(), key: 21, ..Default::default() };
        let a = az_track(&t, Some(&info));
        assert_eq!(a.total_ms, 10_000);
        assert_eq!(a.detail.len(), 1500);
        assert_eq!(a.overview.len(), 600);
        assert_eq!(a.key, Some(Key { tonic: 9, minor: true }));
        assert_eq!(a.key.unwrap().camelot(), "8A");
        assert_eq!(a.grid.first(), Some(&(1, (t.beat_offset * 1000.0) as u32)));
        assert_eq!(shifted_key(21, -3.0), Some(Key { tonic: 6, minor: true }));
        assert_eq!(shifted_key(-1, 0.0), None);
    }

    #[test]
    fn dynamic_grid_on_the_screen() {
        // [sync] A tempo map 120 → 126 BPM at 8 s with a downbeat there: the unit's grid has
        // every beat at its real time and the bar counter restarts on the marker.
        use crate::grid::{GridSet, GridsSpec, GridSpec, Marker, GridMode};
        let t = Track::from_samples(vec![0.0; 2 * 48000 * 20], 48000, Some(120.0));
        let dynamic = GridSpec {
            bpm: 123.0, first_beat: 0.0, beats_per_bar: 4, confidence: Some(1.0), source: None,
            markers: vec![
                Marker { time: 0.25, bpm: 120.0, beat_in_bar: 1, flags: 0 },
                Marker { time: 8.0, bpm: 126.0, beat_in_bar: 1, flags: 0 },
            ],
        };
        let set = GridSet::from_spec(&GridsSpec { static_: None, dynamic: Some(dynamic), mode: None }, 48000);
        let a = az_track_grid(&t, None, set.get(GridMode::Dynamic));
        assert_eq!(a.grid[0], (1, 250));
        // 120 BPM: beats every 500 ms until 7.75 s, then the marker at 8.0 s is beat 1.
        let at8 = a.grid.iter().position(|&(_, ms)| ms == 8000).expect("beat at 8 s");
        assert_eq!(a.grid[at8].0, 1);
        assert_eq!(a.grid[at8 - 1], (4, 7750));
        let p = 60_000.0 / 126.0;
        assert_eq!(a.grid[at8 + 1].1, (8000.0 + p) as u32);
        assert!(a.grid.windows(2).all(|w| w[1].0 == w[0].0 % 4 + 1 || w[1].0 == 1));
        // Static mode: the constant fit, beats evenly spaced.
        let s = az_track_grid(&t, None, set.get(GridMode::Static));
        let d: Vec<i64> = s.grid.windows(2).map(|w| w[1].1 as i64 - w[0].1 as i64).collect();
        assert!(d.iter().all(|x| (x - d[0]).abs() <= 1));
    }

    #[test]
    fn midi_queue_tiering_and_fairness_prevent_led_starvation() {
        let mut hi = VecDeque::new();
        let mut normal = VecDeque::new();
        let mut ring = VecDeque::new();
        let mut streak = 0u8;

        // Tiered LED enqueue routes pad mode / load / play / cue / slip reverse into hi queue.
        let bytes = [
            0x95, 0x00, 0x2E, // pad A (normal)
            0x90, 0x10, 0x7F, // button (normal, ahead of pad)
            0x9D, 0x00, 0x7F, // LoadedIndicator (hi)
            0x90, 0x22, 0x3B, // HotCue mode LED (hi)
            0x90, 0x21, 0x7F, // SlipReverse LED (hi)
        ];
        enqueue_leds_tiered(&mut hi, &mut normal, &bytes);
        assert_eq!(hi.len(), 3);
        assert_eq!(normal.len(), 2);
        assert_eq!(normal[0], [0x90, 0x10, 0x7F], "button LED ordered ahead of pad LED");

        // Continuous ring traffic: hi drains first, then 2:1 ring:led fairness guarantees LEDs ship.
        for i in 0..6u8 {
            ring.push_back([0xBD, 0x00, i]);
        }
        normal.push_back([0x95, 0x01, 0x07]);
        let mut seq = Vec::new();
        while let Some(m) = pop_paced_midi(&mut hi, &mut ring, &mut normal, &mut streak) {
            seq.push(m);
        }
        assert_eq!(seq[0], [0x9D, 0x00, 0x7F]);
        assert_eq!(seq[1], [0x90, 0x22, 0x3B]);
        assert_eq!(seq[2], [0x90, 0x21, 0x7F]);
        assert_eq!(seq[3], [0xBD, 0x00, 0]);
        assert_eq!(seq[4], [0xBD, 0x00, 1]);
        assert_eq!(seq[5], [0x90, 0x10, 0x7F], "normal LED must not be starved after 2 ring packets");
        assert_eq!(seq[6], [0xBD, 0x00, 2]);
        assert_eq!(seq[7], [0xBD, 0x00, 3]);
        assert_eq!(seq[8], [0x95, 0x00, 0x2E]);
        assert_eq!(seq[9], [0xBD, 0x00, 4]);
        assert_eq!(seq[10], [0xBD, 0x00, 5]);
        assert_eq!(seq[11], [0x95, 0x01, 0x07]);
    }

    #[test]
    fn is_diag_suppressed_cc_retains_real_events_under_jog_flood() {
        let health = crate::health::Health::default();
        health.record_diag("xdjaz", "real load event");
        for _ in 0..1000 {
            let jog = [0xB0, 0x22, 0x41];
            let tempo = [0xB1, 0x00, 0x40];
            let unmapped_mixer = [0xB4, 0x05, 0x3F];
            if !is_diag_suppressed_cc(&jog, false, true) {
                health.record_diag("xdjaz", "jog");
            }
            if !is_diag_suppressed_cc(&tempo, false, true) {
                health.record_diag("xdjaz", "tempo");
            }
            if !is_diag_suppressed_cc(&unmapped_mixer, true, true) {
                health.record_diag("xdjaz", "mixer");
            }
        }
        // Real button/event messages are never suppressed.
        assert!(!is_diag_suppressed_cc(&[0x90, 0x51, 0x7F], true, true));
        assert!(!is_diag_suppressed_cc(&[0x90, 0x00, 0x7F], false, true));
        assert!(!is_diag_suppressed_cc(&[0xB0, 0x22, 0x41], false, false));
        let lines = health.recent_diag();
        assert_eq!(lines.len(), 1, "jog/tempo/mixer flood must not evict real diag entry: {lines:?}");
        assert!(lines[0].contains("real load event"));
    }
}
