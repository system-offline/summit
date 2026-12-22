//! Enttec DMX USB Pro (and compatibles: DMXking ultraDMX) over a macOS serial device.
//! Frame: 0x7E, label 6 (Output Only Send DMX), u16 LE length (start code + slots), 0x00 start code,
//! 512 slots, 0xE7.

use std::io::Write;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::DmxOutput;

pub const LABEL_SEND_DMX: u8 = 6;

/// Anything bytes can be written to (the real serial port, or a mock in tests).
pub trait SerialIo: Send {
    fn write_all(&mut self, b: &[u8]) -> std::io::Result<()>;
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
    last_error: Option<String>,
}

impl Enttec {
    /// Open a real serial device (raw mode). The first open is here, so the UI hears at once if it fails.
    pub fn open(path: &str, universe: u16) -> Result<Enttec, String> {
        let io: Box<dyn SerialIo> = Box::new(open_serial(path)?);
        let p = path.to_string();
        Ok(Enttec::with_opener(path, universe, Some(io), Box::new(move || open_serial(&p).map(|f| Box::new(f) as Box<dyn SerialIo>))))
    }

    pub fn with_io(path: &str, universe: u16, io: Box<dyn SerialIo>) -> Enttec {
        let p = path.to_string();
        Enttec::with_opener(path, universe, Some(io), Box::new(move || Err(format!("{p}: disconnected"))))
    }

    /// `opener` reopens the port after a failed write, at most once a second, on the port's thread.
    pub fn with_opener(path: &str, universe: u16, io: Option<Box<dyn SerialIo>>, opener: Opener) -> Enttec {
        let shared: Arc<(Mutex<Slot>, Condvar)> = Arc::default();
        shared.0.lock().unwrap().spare = Some(Box::new([0; 512]));
        let (sh, p) = (shared.clone(), path.to_string());
        let spawned = std::thread::Builder::new().name("summit-enttec".into()).spawn(move || port_thread(p, sh, io, opener));
        if let Err(e) = spawned {
            shared.0.lock().unwrap().error = Some(format!("{path}: {e}"));
        }
        Enttec { path: path.to_string(), universe, shared, last_error: None }
    }
}

fn port_thread(path: String, sh: Arc<(Mutex<Slot>, Condvar)>, mut io: Option<Box<dyn SerialIo>>, mut opener: Opener) {
    let mut buf = Vec::with_capacity(520);
    let mut retry_at = Instant::now();
    loop {
        let (data, stop) = {
            let mut s = sh.0.lock().unwrap_or_else(|e| e.into_inner());
            while s.frame.is_none() && !s.stop {
                s = sh.1.wait(s).unwrap_or_else(|e| e.into_inner());
            }
            (s.frame.take(), s.stop)
        };
        let Some(data) = data else { return }; // stopped, and the last frame (the blackout) is out
        if io.is_none() && !stop && Instant::now() >= retry_at {
            retry_at = Instant::now() + Duration::from_secs(1);
            match opener() {
                Ok(x) => io = Some(x),
                Err(e) => sh.0.lock().unwrap_or_else(|p| p.into_inner()).error = Some(e),
            }
        }
        let mut result = None;
        if let Some(x) = io.as_mut() {
            frame(&mut buf, &data);
            result = Some(x.write_all(&buf));
        }
        let failed = matches!(result, Some(Err(_)));
        {
            let mut s = sh.0.lock().unwrap_or_else(|e| e.into_inner());
            s.spare = Some(data);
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
        // The last frame before the drop must arrive: wait for the slot (held for microseconds only).
        let mut s = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        s.frame = Some(Box::new([0; 512]));
        drop(s);
        self.shared.1.notify_one();
    }
}

impl Drop for Enttec {
    fn drop(&mut self) {
        // The thread sends what is waiting, closes the port and ends; a hung port never holds up the caller.
        self.shared.0.lock().unwrap_or_else(|e| e.into_inner()).stop = true;
        self.shared.1.notify_one();
    }
}

/// Open a serial device read/write, non-controlling, raw 8N1 (USB Pro ignores the baud rate).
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
        if libc::tcgetattr(fd, &mut t) == 0 {
            libc::cfmakeraw(&mut t);
            libc::cfsetspeed(&mut t, libc::B57600);
            t.c_cflag |= libc::CLOCAL | libc::CREAD;
            libc::tcsetattr(fd, libc::TCSANOW, &t);
        }
        // blocking writes from here on (the port's own thread waits, not the render thread)
        let fl = libc::fcntl(fd, libc::F_GETFL);
        libc::fcntl(fd, libc::F_SETFL, fl & !libc::O_NONBLOCK);
    }
    Ok(f)
}
