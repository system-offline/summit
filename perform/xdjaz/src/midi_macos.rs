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
