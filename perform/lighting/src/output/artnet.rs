//! Art-Net 4 ArtDMX over UDP (port 6454). LightViz on localhost is the test target.

use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};

use super::DmxOutput;

pub const PORT: u16 = 6454;

pub struct ArtNet {
    sock: UdpSocket,
    target: SocketAddr,
    seq: u8,
    buf: Vec<u8>,
    last_err: Option<(std::io::ErrorKind, String)>,
}

/// Build an ArtDMX packet (18-byte header + 512 slots).
pub fn artdmx(buf: &mut Vec<u8>, seq: u8, universe: u16, data: &[u8; 512]) {
    buf.clear();
    buf.extend_from_slice(b"Art-Net\0");
    buf.extend_from_slice(&0x5000u16.to_le_bytes()); // OpDmx
    buf.extend_from_slice(&14u16.to_be_bytes()); // protocol version
    buf.push(seq); // sequence (1..255; 0 = disabled)
    buf.push(0); // physical
    buf.extend_from_slice(&(universe & 0x7FFF).to_le_bytes()); // SubUni, Net
    buf.extend_from_slice(&512u16.to_be_bytes());
    buf.extend_from_slice(data);
}

impl ArtNet {
    pub fn new(target: &str) -> Result<ArtNet, String> {
        let t = if target.trim().is_empty() { "127.0.0.1".to_string() } else { target.trim().to_string() };
        let with_port = if t.contains(':') { t.clone() } else { format!("{t}:{PORT}") };
        let addr = with_port
            .to_socket_addrs()
            .map_err(|e| format!("Art-Net target {t}: {e}"))?
            .find(|a| a.is_ipv4())
            .ok_or_else(|| format!("Art-Net target {t}: no IPv4 address"))?;
        let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("Art-Net socket: {e}"))?;
        if let SocketAddr::V4(a) = addr {
            if a.ip().is_broadcast() || a.ip().octets()[3] == 255 {
                sock.set_broadcast(true).map_err(|e| e.to_string())?;
            }
        }
        sock.set_nonblocking(true).map_err(|e| e.to_string())?;
        Ok(ArtNet { sock, target: addr, seq: 0, buf: Vec::with_capacity(530), last_err: None })
    }
}

impl DmxOutput for ArtNet {
    fn name(&self) -> String {
        format!("Art-Net → {}", self.target)
    }

    fn send(&mut self, universes: &[(u16, [u8; 512])]) -> Result<(), String> {
        self.seq = if self.seq >= 255 { 1 } else { self.seq + 1 };
        let mut first_kind: Option<(std::io::ErrorKind, std::io::Error)> = None;
        for (u, data) in universes {
            artdmx(&mut self.buf, self.seq, *u, data);
            if let Err(e) = self.sock.send_to(&self.buf, self.target) {
                first_kind = Some((e.kind(), e));
            }
        }
        if let Some((kind, e)) = first_kind {
            if self.last_err.as_ref().is_none_or(|(k, _)| *k != kind) {
                self.last_err = Some((kind, format!("Art-Net send: {e}")));
            }
            return Err(self.last_err.as_ref().map(|(_, m)| m.clone()).unwrap_or_default());
        }
        self.last_err = None;
        Ok(())
    }
}
