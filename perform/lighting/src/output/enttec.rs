//! Enttec DMX USB Pro (and compatibles: DMXking ultraDMX) over a macOS serial device.
//! Frame: 0x7E, label 6 (Output Only Send DMX), u16 LE length (start code + slots), 0x00 start code,
//! 512 slots, 0xE7.

use std::io::Write;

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

pub struct Enttec {
    path: String,
    universe: u16,
    io: Option<Box<dyn SerialIo>>,
    buf: Vec<u8>,
    retry_at: Option<std::time::Instant>,
}

impl Enttec {
    /// Open a real serial device (raw mode). Never called by tests.
    pub fn open(path: &str, universe: u16) -> Result<Enttec, String> {
        let f = open_serial(path)?;
        Ok(Enttec::with_io(path, universe, Box::new(f)))
    }

    pub fn with_io(path: &str, universe: u16, io: Box<dyn SerialIo>) -> Enttec {
        Enttec { path: path.to_string(), universe, io: Some(io), buf: Vec::with_capacity(520), retry_at: None }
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
        if self.io.is_none() {
            // reconnect after an unplug, at most once a second
            let now = std::time::Instant::now();
            if self.retry_at.map(|t| now < t).unwrap_or(false) {
                return Err(format!("{}: disconnected", self.path));
            }
            self.retry_at = Some(now + std::time::Duration::from_secs(1));
            self.io = Some(Box::new(open_serial(&self.path)?));
        }
        frame(&mut self.buf, data);
        if let Err(e) = self.io.as_mut().unwrap().write_all(&self.buf) {
            self.io = None;
            return Err(format!("{}: {e}", self.path));
        }
        Ok(())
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
        // blocking writes from here on (the render thread owns the port)
        let fl = libc::fcntl(fd, libc::F_GETFL);
        libc::fcntl(fd, libc::F_SETFL, fl & !libc::O_NONBLOCK);
    }
    Ok(f)
}
