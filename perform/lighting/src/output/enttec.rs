//! Enttec DMX USB Pro (and compatibles: DMXking ultraDMX) over a macOS serial device.
//! Frame: 0x7E, label 6 (Output Only Send DMX), u16 LE length (start code + slots), 0x00 start code,
//! 512 slots, 0xE7.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::DmxOutput;

pub const LABEL_SEND_DMX: u8 = 6;
const SERIAL_POLL_TIMEOUT_MS: i32 = 50;

/// Anything bytes can be written to (the real serial port, or a mock in tests).
pub trait SerialIo: Send {
    fn write_all(&mut self, b: &[u8]) -> std::io::Result<()>;
}

struct SerialFile(std::fs::File);

impl SerialIo for SerialFile {
    fn write_all(&mut self, b: &[u8]) -> std::io::Result<()> {
        use std::os::unix::io::AsRawFd;
        let fd = self.0.as_raw_fd();
        let mut written = 0usize;
        while written < b.len() {
            let mut pfd = libc::pollfd { fd, events: libc::POLLOUT, revents: 0 };
            let pr = unsafe { libc::poll(&mut pfd, 1, SERIAL_POLL_TIMEOUT_MS) };
            if pr == 0 {
                return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "serial write timed out"));
            }
            if pr < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err);
            }
            if (pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0 {
                return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "serial device disconnected"));
            }
            match self.0.write(&b[written..]) {
                Ok(0) => return Err(std::io::Error::new(std::io::ErrorKind::WriteZero, "serial write returned 0")),
                Ok(n) => written += n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

impl SerialIo for std::fs::File {
    fn write_all(&mut self, b: &[u8]) -> std::io::Result<()> {
        Write::write_all(self, b)
    }
}

pub fn frame(buf: &mut Vec<u8>, data: &[u8; 512]) {
    let len = (data.len() + 1) as u16;
    buf.clear();
    buf.push(0x7E);
    buf.push(LABEL_SEND_DMX);
    buf.extend_from_slice(&len.to_le_bytes());
    buf.push(0); // DMX start code
    buf.extend_from_slice(data);
    buf.push(0xE7);
}

type Opener = Box<dyn FnMut() -> Result<Box<dyn SerialIo>, String> + Send>;

/// What the render thread and the port's own thread share.
#[derive(Default)]
struct Slot {
    /// The latest frame not sent yet (a slow port skips frames, it never queues them).
    frame: Option<Box<[u8; 512]>>,
    /// The box to fill next (no allocation per frame).
    spare: Option<Box<[u8; 512]>>,
    error: Option<String>,
    stop: bool,
}

/// [rig] The port lives on its own thread ("summit-enttec"): opening, writing and reopening after an unplug can block
/// for as long as the driver likes, and the real-time render thread never waits for it.
pub struct Enttec {
    path: String,
    universe: u16,
    shared: Arc<(Mutex<Slot>, Condvar)>,
    blackout_pending: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    last_error: Option<String>,
}

impl Enttec {
    /// Open a real serial device (raw mode). The first open is here, so the UI hears at once if it fails.
    pub fn open(path: &str, universe: u16) -> Result<Enttec, String> {
        let io: Box<dyn SerialIo> = Box::new(SerialFile(open_serial(path)?));
        let p = path.to_string();
        Ok(Enttec::with_opener(path, universe, Some(io), Box::new(move || open_serial(&p).map(|f| Box::new(SerialFile(f)) as Box<dyn SerialIo>))))
    }

    pub fn with_io(path: &str, universe: u16, io: Box<dyn SerialIo>) -> Enttec {
        let p = path.to_string();
        Enttec::with_opener(path, universe, Some(io), Box::new(move || Err(format!("{p}: disconnected"))))
    }

    /// `opener` reopens the port after a failed write, at most once a second, on the port's thread.
    pub fn with_opener(path: &str, universe: u16, io: Option<Box<dyn SerialIo>>, opener: Opener) -> Enttec {
        let shared: Arc<(Mutex<Slot>, Condvar)> = Arc::default();
        let blackout_pending = Arc::new(AtomicBool::new(false));
        shared.0.lock().unwrap_or_else(|e| e.into_inner()).spare = Some(Box::new([0; 512]));
        let (sh, bo, p) = (shared.clone(), blackout_pending.clone(), path.to_string());
        let spawned = std::thread::Builder::new().name("summit-enttec".into()).spawn(move || port_thread(p, sh, bo, io, opener));
        let thread = match spawned {
            Ok(h) => Some(h),
            Err(e) => {
                shared.0.lock().unwrap_or_else(|p| p.into_inner()).error = Some(format!("{path}: {e}"));
                None
            }
        };
        Enttec { path: path.to_string(), universe, shared, blackout_pending, thread, last_error: None }
    }
}

fn port_thread(
    path: String,
    sh: Arc<(Mutex<Slot>, Condvar)>,
    blackout_pending: Arc<AtomicBool>,
    mut io: Option<Box<dyn SerialIo>>,
    mut opener: Opener,
) {
    let mut buf = Vec::with_capacity(520);
    let mut retry_at = Instant::now();
    let zero = [0u8; 512];
    loop {
        let (data, force_blackout, stop) = {
            let mut s = sh.0.lock().unwrap_or_else(|e| e.into_inner());
            while s.frame.is_none() && !blackout_pending.load(Ordering::Acquire) && !s.stop {
                // Bounded wait prevents a lost wakeup when wait-free blackout() runs between the check and wait().
                let (ns, _) = sh.1.wait_timeout(s, Duration::from_millis(25)).unwrap_or_else(|e| e.into_inner());
                s = ns;
            }
            (s.frame.take(), blackout_pending.swap(false, Ordering::AcqRel), s.stop)
        };
        if data.is_none() && !force_blackout {
            if stop {
                return;
            }
            continue;
        }
        if io.is_none() && !stop && Instant::now() >= retry_at {
            retry_at = Instant::now() + Duration::from_secs(1);
            match opener() {
                Ok(x) => io = Some(x),
                Err(e) => sh.0.lock().unwrap_or_else(|p| p.into_inner()).error = Some(e),
            }
        }
        let mut result = None;
        if let Some(x) = io.as_mut() {
            let payload: &[u8; 512] = if force_blackout {
                &zero
            } else {
                data.as_deref().unwrap_or(&zero)
            };
            frame(&mut buf, payload);
            result = Some(x.write_all(&buf));
        }
        let failed = matches!(result, Some(Err(_)));
        {
            let mut s = sh.0.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(d) = data {
                s.spare = Some(d);
            }
            match result {
                Some(Ok(())) => s.error = None,
                Some(Err(e)) => s.error = Some(format!("{path}: {e}")),
                None => {}
            }
        }
        if failed {
            io = None; // closed here, not under the lock
            retry_at = Instant::now() + Duration::from_secs(1);
        }
        if stop && !blackout_pending.load(Ordering::Acquire) {
            return;
        }
    }
}

impl DmxOutput for Enttec {
    fn name(&self) -> String {
        format!("Enttec USB Pro {} (universe {})", self.path, self.universe)
    }

    fn send(&mut self, universes: &[(u16, [u8; 512])]) -> Result<(), String> {
        let Some(data) = universes.iter().find(|(u, _)| *u == self.universe).map(|x| &x.1) else {
            return Ok(());
        };
        // Never waits: if the port's thread holds the slot this instant, the next frame goes instead.
        if let Ok(mut s) = self.shared.0.try_lock() {
            if let Some(mut b) = s.frame.take().or_else(|| s.spare.take()) {
                b.copy_from_slice(data);
                s.frame = Some(b);
            }
            if s.error != self.last_error {
                self.last_error.clone_from(&s.error);
            }
            drop(s);
            self.shared.1.notify_one();
        }
        self.last_error.clone().map_or(Ok(()), Err)
    }

    fn blackout(&mut self, _universes: &[u16]) {
        // Wait-free and allocation-free: never blocks or heap-allocates on the 44 Hz RT thread.
        self.blackout_pending.store(true, Ordering::Release);
        self.shared.1.notify_one();
    }
}

impl Drop for Enttec {
    fn drop(&mut self) {
        // Signal stop and join (writes use O_NONBLOCK + 50 ms poll timeout) so reopening the same serial path never overlaps writers.
        self.shared.0.lock().unwrap_or_else(|e| e.into_inner()).stop = true;
        self.shared.1.notify_one();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Open a serial device read/write, non-controlling, raw 8N1 (USB Pro ignores the baud rate).
/// Keeps `O_NONBLOCK` enabled so `SerialFile::write_all` enforces bounded `poll(POLLOUT)` timeouts.
fn open_serial(path: &str) -> Result<std::fs::File, String> {
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| format!("{path}: {e}"))?;
    unsafe {
        let fd = f.as_raw_fd();
        let mut t: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(fd, &mut t) != 0 {
            return Err(format!("{path}: tcgetattr: {}", std::io::Error::last_os_error()));
        }
        libc::cfmakeraw(&mut t);
        libc::cfsetspeed(&mut t, libc::B57600);
        t.c_cflag |= libc::CLOCAL | libc::CREAD;
        if libc::tcsetattr(fd, libc::TCSANOW, &t) != 0 {
            return Err(format!("{path}: tcsetattr: {}", std::io::Error::last_os_error()));
        }
        let fl = libc::fcntl(fd, libc::F_GETFL);
        if fl < 0 {
            return Err(format!("{path}: fcntl(F_GETFL): {}", std::io::Error::last_os_error()));
        }
        if libc::fcntl(fd, libc::F_SETFL, fl | libc::O_NONBLOCK) < 0 {
            return Err(format!("{path}: fcntl(F_SETFL): {}", std::io::Error::last_os_error()));
        }
    }
    Ok(f)
}

#[cfg(test)]
mod blackout_tests {
    use super::*;

    struct Capture(Arc<Mutex<Vec<Vec<u8>>>>);
    impl SerialIo for Capture {
        fn write_all(&mut self, b: &[u8]) -> std::io::Result<()> {
            self.0.lock().unwrap().push(b.to_vec());
            Ok(())
        }
    }

    #[test]
    fn blackout_is_wait_free_and_sends_zero_frame_under_contention() {
        let got: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let mut out = Enttec::with_io("/tmp/mock", 0, Box::new(Capture(got.clone())));
        let sh = out.shared.clone();
        let g = sh.0.lock().unwrap();
        let t0 = Instant::now();
        out.blackout(&[0]);
        assert!(t0.elapsed() < Duration::from_millis(20), "Enttec::blackout blocked on mutex");
        assert!(out.blackout_pending.load(Ordering::Acquire));
        drop(g);
        let deadline = Instant::now() + Duration::from_secs(1);
        while got.lock().unwrap().is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        let frames = got.lock().unwrap();
        assert!(!frames.is_empty(), "blackout frame was not written");
        assert!(frames[0][5..517].iter().all(|&b| b == 0), "blackout frame must be all zeros");
    }

    #[test]
    fn idle_blackout_wakes_within_bounded_timeout() {
        let got: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let mut out = Enttec::with_io("/tmp/mock-idle", 0, Box::new(Capture(got.clone())));
        // Let port_thread settle into wait_timeout().
        std::thread::sleep(Duration::from_millis(40));
        out.blackout(&[0]);
        let deadline = Instant::now() + Duration::from_millis(250);
        while got.lock().unwrap().is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!got.lock().unwrap().is_empty(), "idle blackout never woke port_thread");
    }
}
