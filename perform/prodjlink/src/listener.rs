//! The passive listener: binds UDP 50000/50001/50002 (shared with rekordbox via SO_REUSEADDR +
//! SO_REUSEPORT), receives, never transmits. One thread per port; dropping the [`Listener`] stops
//! and joins them. Nothing exists while it is off.
//!
//! Rule: this file never sends a datagram (tests/passive.rs checks the source).

use std::net::UdpSocket;
use std::os::fd::FromRawFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::link::Link;
use crate::packet::{PORT_ANNOUNCE, PORT_BEAT, PORT_STATUS};

/// Which Pro DJ Link player feeds each Summit lighting deck, and the library track matched to it.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct DeckAssign {
    /// Player number; None = automatic (the two lowest-numbered players).
    pub player: Option<u8>,
    /// Summit track matched to what that player plays (set by the app after `matcher::rank`).
    pub track_id: Option<String>,
    /// The matched track's BPM and first-beat offset (s), so a show lines up with an absolute position.
    pub bpm: Option<f64>,
    pub beat_offset: Option<f64>,
    /// The player and the track on it (`Player::track_gen`) the match was made for: another track there is unmatched.
    /// None = whatever plays (nothing was on the deck yet).
    #[serde(default)]
    pub matched: Option<(u8, u64)>,
    /// Bumped on every change (part of the lighting load generation).
    pub gen: u64,
}

impl DeckAssign {
    /// Is the match about the track this player has loaded now?
    pub fn holds_for(&self, player: u8, track_gen: u64) -> bool {
        self.matched.is_none_or(|m| m == (player, track_gen))
    }
}

/// Lighting decks a link can feed (one per player, up to four).
pub const DECKS: usize = 4;

pub struct Shared {
    pub link: Mutex<Link>,
    pub stop: AtomicBool,
    pub start: Instant,
    pub errors: Mutex<Vec<String>>,
    pub bound: Mutex<Vec<u16>>,
    pub decks: Mutex<[DeckAssign; DECKS]>,
    /// Datagrams fed by hand (simulation), not from sockets.
    pub injected: std::sync::atomic::AtomicU64,
}

impl Shared {
    pub fn new() -> Shared {
        Shared {
            link: Mutex::new(Link::new()),
            stop: AtomicBool::new(false),
            start: Instant::now(),
            errors: Mutex::new(Vec::new()),
            bound: Mutex::new(Vec::new()),
            decks: Mutex::new(Default::default()),
            injected: Default::default(),
        }
    }
    pub fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    /// Players feeding Summit's lighting decks now (chosen, else the lowest player numbers in order).
    pub fn deck_players(&self) -> [Option<u8>; DECKS] {
        let decks = self.decks.lock().unwrap();
        let link = self.link.lock().unwrap();
        let mut auto = link.players.keys().copied().filter(|n| !decks.iter().any(|d| d.player == Some(*n)));
        let mut out = [None; DECKS];
        for i in 0..DECKS {
            out[i] = decks[i].player.or_else(|| auto.next());
        }
        out
    }
}

impl Default for Shared {
    fn default() -> Self {
        Shared::new()
    }
}

/// Bind a UDP port for receiving broadcasts alongside other listeners (rekordbox, beat-link).
fn bind_shared(port: u16) -> Result<UdpSocket, String> {
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0);
        if fd < 0 {
            return Err(format!("socket: {}", std::io::Error::last_os_error()));
        }
        let one: libc::c_int = 1;
        let sz = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        for opt in [libc::SO_REUSEADDR, libc::SO_REUSEPORT] {
            libc::setsockopt(fd, libc::SOL_SOCKET, opt, &one as *const _ as *const libc::c_void, sz);
        }
        let mut addr: libc::sockaddr_in = std::mem::zeroed();
        addr.sin_family = libc::AF_INET as _;
        addr.sin_port = port.to_be();
        addr.sin_addr.s_addr = libc::INADDR_ANY.to_be();
        #[cfg(target_os = "macos")]
        {
            addr.sin_len = std::mem::size_of::<libc::sockaddr_in>() as u8;
        }
        if libc::bind(fd, &addr as *const _ as *const libc::sockaddr, std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t) != 0 {
            let e = std::io::Error::last_os_error();
            libc::close(fd);
            return Err(format!("port {port}: {e}"));
        }
        Ok(UdpSocket::from_raw_fd(fd))
    }
}

pub struct Listener {
    pub shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

impl Listener {
    /// Start listening on the standard ports (`ports` = None) or the given ones (tests).
    /// Ports that can't be bound are reported in `state()` rather than failing the whole start.
    pub fn start(ports: Option<Vec<u16>>) -> Result<Listener, String> {
        let shared = Arc::new(Shared::new());
        let ports = ports.unwrap_or_else(|| vec![PORT_ANNOUNCE, PORT_BEAT, PORT_STATUS]);
        let mut threads = Vec::new();
        for (i, &port) in ports.iter().enumerate() {
            // Logical port: tests bind other numbers but mean 50000/1/2 in order.
            let logical = [PORT_ANNOUNCE, PORT_BEAT, PORT_STATUS].get(i).copied().unwrap_or(port);
            let sock = match bind_shared(port) {
                Ok(s) => s,
                Err(e) => {
                    shared.errors.lock().unwrap().push(e);
                    continue;
                }
            };
            let _ = sock.set_read_timeout(Some(Duration::from_millis(100)));
            shared.bound.lock().unwrap().push(port);
            let sh = shared.clone();
            threads.push(
                std::thread::Builder::new()
                    .name(format!("prodjlink-{port}"))
                    .spawn(move || {
                        let mut buf = [0u8; 2048];
                        while !sh.stop.load(Ordering::Relaxed) {
                            match sock.recv_from(&mut buf) {
                                Ok((n, _from)) => {
                                    let now = sh.now();
                                    let _ = sh.link.lock().unwrap().ingest(logical, &buf[..n], now);
                                }
                                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                                    let now = sh.now();
                                    sh.link.lock().unwrap().tick(now);
                                }
                                Err(e) => {
                                    sh.errors.lock().unwrap().push(format!("port {port}: {e}"));
                                    std::thread::sleep(Duration::from_millis(200));
                                }
                            }
                        }
                    })
                    .map_err(|e| e.to_string())?,
            );
        }
        if threads.is_empty() {
            let errs = shared.errors.lock().unwrap().join("; ");
            return Err(format!("could not listen on any Pro DJ Link port: {errs}"));
        }
        Ok(Listener { shared, threads })
    }

    /// A listener with no sockets (simulation only: nothing is bound, nothing received).
    pub fn offline() -> Listener {
        Listener { shared: Arc::new(Shared::new()), threads: Vec::new() }
    }

    /// Simulated rig, fed through the same path as received packets: a DJM on 33, a CDJ-3000 on
    /// 1 (124 BPM, absolute position, 5:12 track) and a CDJ-2000NXS2 on 2 (128 BPM, beats only),
    /// player 1 on air. For the app's "simulate" button and onboarding without hardware.
    pub fn start_simulation(&mut self) -> Result<(), String> {
        use crate::packet::synth;
        let sh = self.shared.clone();
        self.threads.push(
            std::thread::Builder::new()
                .name("prodjlink-sim".into())
                .spawn(move || {
                    let t0 = sh.now();
                    let mut next_ka = 0.0;
                    let mut beats = [0u64; 2];
                    let feed = |port: u16, b: Vec<u8>| {
                        sh.injected.fetch_add(1, Ordering::Relaxed);
                        let now = sh.now();
                        let _ = sh.link.lock().unwrap().ingest(port, &b, now);
                    };
                    while !sh.stop.load(Ordering::Relaxed) {
                        let t = sh.now() - t0;
                        if t >= next_ka {
                            feed(PORT_ANNOUNCE, synth::keep_alive("CDJ-3000", 1, 1, [169, 254, 1, 1]));
                            feed(PORT_ANNOUNCE, synth::keep_alive("CDJ-2000NXS2", 2, 1, [169, 254, 1, 2]));
                            feed(PORT_ANNOUNCE, synth::keep_alive("DJM-900NXS2", 33, 2, [169, 254, 1, 33]));
                            feed(PORT_BEAT, synth::on_air(33, [true, false, false, false]));
                            next_ka += 1.5;
                        }
                        for (i, bpm) in [(0usize, 124.0f64), (1, 128.0)] {
                            let n = (t * bpm / 60.0).floor() as u64;
                            if n >= beats[i] {
                                beats[i] = n + 1;
                                feed(PORT_BEAT, synth::beat(if i == 0 { "CDJ-3000" } else { "CDJ-2000NXS2" }, i as u8 + 1, bpm, 1.0, (n % 4) as u8 + 1));
                            }
                        }
                        let pos = (t % 312.0 * 1000.0) as u32;
                        feed(PORT_BEAT, synth::abs_position(1, 312, pos, 0.0, 124.0));
                        let now = sh.now();
                        sh.link.lock().unwrap().tick(now);
                        std::thread::sleep(Duration::from_millis(30));
                    }
                })
                .map_err(|e| e.to_string())?,
        );
        Ok(())
    }

    /// Feed a datagram by hand (simulation from the app, tests). Same path as received packets.
    pub fn inject(&self, port: u16, bytes: &[u8]) -> Value {
        self.shared.injected.fetch_add(1, Ordering::Relaxed);
        let now = self.shared.now();
        let r = self.shared.link.lock().unwrap().ingest(port, bytes, now);
        serde_json::to_value(r.map_err(|e| format!("{e:?}"))).unwrap_or_default()
    }

    pub fn state(&self) -> Value {
        state_json(&self.shared, true)
    }
}

/// The listener's state for the app.
pub fn state_json(sh: &Shared, running: bool) -> Value {
    let now = sh.now();
    let assign = sh.deck_players();
    let mut decks = sh.decks.lock().unwrap().clone();
    let link = sh.link.lock().unwrap();
    // a match made for the track before this one is over
    for (d, n) in decks.iter_mut().zip(assign) {
        if n.and_then(|n| link.players.get(&n)).is_some_and(|p| !d.holds_for(p.number, p.track_gen)) {
            (d.track_id, d.bpm, d.beat_offset) = (None, None, None);
        }
    }
    let players: Vec<Value> = link
        .players
        .values()
        .map(|p| {
            json!({
                "number": p.number, "name": p.name, "bpm": p.bpm, "pitch": p.pitch,
                "effective_bpm": p.effective_bpm(), "beat_in_bar": p.beat_in_bar, "beats_seen": p.beats_seen,
                "playing": p.playing, "playing_source": p.playing_source, "on_air": p.on_air, "master": p.master,
                "position": p.position_at_time(now), "track_length": p.track_length,
                "rekordbox_id": p.rekordbox_id, "slot": p.slot, "beat": p.beat, "track_gen": p.track_gen,
                "age": now - p.last_seen,
                "summit_deck": assign.iter().position(|a| *a == Some(p.number)),
            })
        })
        .collect();
    json!({
        "running": running,
        "simulated": sh.bound.lock().unwrap().is_empty(),
        "bound": *sh.bound.lock().unwrap(),
        "errors": *sh.errors.lock().unwrap(),
        "devices": link.devices.values().map(|d| json!({"number": d.number, "name": d.name, "ip": d.ip,
            "kind": d.kind, "age": now - d.last_seen})).collect::<Vec<_>>(),
        "players": players,
        "decks": decks,
        "deck_players": assign,
        "counters": link.counters,
        "rejects": link.rejects,
        "injected": sh.injected.load(Ordering::Relaxed),
    })
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}
