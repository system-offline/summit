//! Minimal CoreMIDI output to the "XDJ-AZ" destination (used for the session keep-alive SysEx).
use crate::Error;
use std::ffi::c_void;

type OSStatus = i32;
type MIDIObjectRef = u32;
type CFStringRef = *const c_void;

#[repr(C, packed(4))]
struct MIDIPacketList {
    num_packets: u32,
    // followed by packets; we allocate a byte buffer and let CoreMIDI fill it
}

#[link(name = "CoreMIDI", kind = "framework")]
extern "C" {
    fn MIDIClientCreate(name: CFStringRef, proc_: *const c_void, ref_: *const c_void, out: *mut MIDIObjectRef) -> OSStatus;
    fn MIDIOutputPortCreate(client: MIDIObjectRef, name: CFStringRef, out: *mut MIDIObjectRef) -> OSStatus;
    fn MIDIGetNumberOfDestinations() -> usize;
    fn MIDIGetDestination(i: usize) -> MIDIObjectRef;
    fn MIDIObjectGetStringProperty(obj: MIDIObjectRef, prop: CFStringRef, out: *mut CFStringRef) -> OSStatus;
    fn MIDIPacketListInit(pl: *mut MIDIPacketList) -> *mut c_void;
    fn MIDIPacketListAdd(pl: *mut MIDIPacketList, size: usize, cur: *mut c_void, time: u64, n: usize, data: *const u8) -> *mut c_void;
    fn MIDISend(port: MIDIObjectRef, dest: MIDIObjectRef, pl: *const MIDIPacketList) -> OSStatus;
    fn MIDIClientDispose(client: MIDIObjectRef) -> OSStatus;
    static kMIDIPropertyDisplayName: CFStringRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFStringCreateWithCString(a: *const c_void, s: *const i8, enc: u32) -> CFStringRef;
    fn CFStringGetCString(s: CFStringRef, buf: *mut i8, len: isize, enc: u32) -> u8;
    fn CFRelease(r: *const c_void);
}
const UTF8: u32 = 0x0800_0100;

pub struct MidiOut {
    client: MIDIObjectRef,
    port: MIDIObjectRef,
    dest: MIDIObjectRef,
}

unsafe fn cfstr(s: &str) -> CFStringRef {
    let c = std::ffi::CString::new(s).unwrap();
    CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8)
}

/// Split a raw MIDI byte buffer into individual messages (SysEx kept whole; 2-byte Program/Channel
/// Pressure and 3-byte channel voice messages separated). Stops cleanly on truncated trailing bytes.
pub(crate) fn split_midi_messages(bytes: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let st = bytes[i];
        if st == 0xF0 {
            if let Some(rel_end) = bytes[i + 1..].iter().position(|&b| b == 0xF7) {
                let end = i + 1 + rel_end + 1;
                out.push(&bytes[i..end]);
                i = end;
            } else {
                out.push(&bytes[i..]);
                break;
            }
        } else if st >= 0xF8 {
            out.push(&bytes[i..i + 1]);
            i += 1;
        } else if st >= 0x80 && st < 0xF0 {
            let len = if matches!(st & 0xF0, 0xC0 | 0xD0) { 2 } else { 3 };
            if i + len > bytes.len() {
                break;
            }
            out.push(&bytes[i..i + len]);
            i += len;
        } else {
            break;
        }
    }
    out
}

impl MidiOut {
    pub fn open(name_contains: &str) -> Result<Self, Error> {
        unsafe {
            let mut dest = 0;
            for i in 0..MIDIGetNumberOfDestinations() {
                let d = MIDIGetDestination(i);
                let mut s: CFStringRef = std::ptr::null();
                if MIDIObjectGetStringProperty(d, kMIDIPropertyDisplayName, &mut s) == 0 && !s.is_null() {
                    let mut buf = [0i8; 256];
                    CFStringGetCString(s, buf.as_mut_ptr(), 256, UTF8);
                    CFRelease(s);
                    if std::ffi::CStr::from_ptr(buf.as_ptr()).to_string_lossy().contains(name_contains) {
                        dest = d;
                        break;
                    }
                }
            }
            if dest == 0 {
                return Err(Error::NotFound);
            }
            let (n1, n2) = (cfstr("summit-xdjaz"), cfstr("out"));
            let (mut client, mut port) = (0, 0);
            let r = MIDIClientCreate(n1, std::ptr::null(), std::ptr::null(), &mut client);
            let r2 = if r == 0 { MIDIOutputPortCreate(client, n2, &mut port) } else { r };
            CFRelease(n1);
            CFRelease(n2);
            if r2 != 0 {
                return Err(Error::Io(r2));
            }
            Ok(Self { client, port, dest })
        }
    }

    pub fn send(&self, bytes: &[u8]) -> Result<(), Error> {
        if bytes.is_empty() {
            return Ok(());
        }
        // Keep SysEx intact in a single MIDIPacket (keep-alive, state dump).
        if bytes[0] == 0xF0 {
            return self.send_single(bytes);
        }
        let msgs = split_midi_messages(bytes);
        if msgs.is_empty() {
            return Ok(());
        }
        // Pioneer USB-MIDI drops oversized single-packet LED bursts; send each message as its own
        // MIDIPacket in small batches paced at XDJ-AZ.midi.csv's MidiOutInterval (2 ms).
        const BATCH: usize = 8;
        let chunks: Vec<&[&[u8]]> = msgs.chunks(BATCH).collect();
        for (idx, chunk) in chunks.iter().enumerate() {
            let total_bytes: usize = chunk.iter().map(|m| m.len()).sum();
            let mut buf = vec![0u8; total_bytes + chunk.len() * 16 + 64];
            unsafe {
                let pl = buf.as_mut_ptr() as *mut MIDIPacketList;
                let mut cur = MIDIPacketListInit(pl);
                for m in *chunk {
                    cur = MIDIPacketListAdd(pl, buf.len(), cur, 0, m.len(), m.as_ptr());
                    if cur.is_null() {
                        return Err(Error::Io(-1));
                    }
                }
                let r = MIDISend(self.port, self.dest, pl);
                if r != 0 {
                    return Err(Error::Io(r));
                }
            }
            if idx + 1 < chunks.len() {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        Ok(())
    }

    fn send_single(&self, bytes: &[u8]) -> Result<(), Error> {
        let mut buf = vec![0u8; bytes.len() + 64];
        unsafe {
            let pl = buf.as_mut_ptr() as *mut MIDIPacketList;
            let cur = MIDIPacketListInit(pl);
            if MIDIPacketListAdd(pl, buf.len(), cur, 0, bytes.len(), bytes.as_ptr()).is_null() {
                return Err(Error::Io(-1));
            }
            match MIDISend(self.port, self.dest, pl) {
                0 => Ok(()),
                r => Err(Error::Io(r)),
            }
        }
    }
}

impl Drop for MidiOut {
    fn drop(&mut self) {
        unsafe { MIDIClientDispose(self.client) };
    }
}

#[cfg(test)]
mod tests {
    use super::split_midi_messages;

    #[test]
    fn split_midi_handles_sysex_and_channel_messages() {
        let sysex = [0xF0, 0x00, 0x40, 0x05, 0xF7];
        assert_eq!(split_midi_messages(&sysex), vec![&sysex[..]]);

        let notes = [0x90, 0x00, 0x7F, 0x91, 0x01, 0x00, 0xBD, 0x00, 37];
        assert_eq!(
            split_midi_messages(&notes),
            vec![&[0x90, 0x00, 0x7F][..], &[0x91, 0x01, 0x00][..], &[0xBD, 0x00, 37][..]]
        );

        let two_byte = [0xC0, 0x05, 0xD1, 0x40, 0x90, 0x02, 0x7F];
        assert_eq!(
            split_midi_messages(&two_byte),
            vec![&[0xC0, 0x05][..], &[0xD1, 0x40][..], &[0x90, 0x02, 0x7F][..]]
        );
    }

    #[test]
    fn split_midi_drops_truncated_tail() {
        let buf = [0x90, 0x00, 0x7F, 0x91, 0x01];
        assert_eq!(split_midi_messages(&buf), vec![&[0x90, 0x00, 0x7F][..]]);
    }
}
