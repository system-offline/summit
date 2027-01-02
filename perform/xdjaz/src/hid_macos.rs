//! Minimal IOKit HID transport (IOHIDManager + IOHIDDeviceSetReport), the same calls rekordbox makes.
#![allow(non_upper_case_globals, non_camel_case_types)]

use crate::{Error, REPORT_LEN};
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type CFTypeRef = *const c_void;
type CFAllocatorRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFMutableDictionaryRef = *mut c_void;
type CFStringRef = *const c_void;
type CFNumberRef = *const c_void;
type CFSetRef = *const c_void;
type CFRunLoopRef = *const c_void;
type CFIndex = isize;
type IOHIDManagerRef = *mut c_void;
type IOHIDDeviceRef = *mut c_void;
type IOReturn = i32;

const kCFNumberSInt32Type: CFIndex = 3;
const kIOHIDReportTypeOutput: u32 = 1;
const kCFStringEncodingUTF8: u32 = 0x0800_0100;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFAllocatorDefault: CFAllocatorRef;
    static kCFRunLoopDefaultMode: CFStringRef;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFDictionaryCreateMutable(a: CFAllocatorRef, cap: CFIndex, k: *const c_void, v: *const c_void) -> CFMutableDictionaryRef;
    fn CFDictionarySetValue(d: CFMutableDictionaryRef, k: *const c_void, v: *const c_void);
    fn CFNumberCreate(a: CFAllocatorRef, t: CFIndex, p: *const c_void) -> CFNumberRef;
    fn CFStringCreateWithCString(a: CFAllocatorRef, s: *const i8, enc: u32) -> CFStringRef;
    fn CFSetGetCount(s: CFSetRef) -> CFIndex;
    fn CFSetGetValues(s: CFSetRef, out: *mut *const c_void);
    fn CFRelease(r: CFTypeRef);
    fn CFRetain(r: CFTypeRef) -> CFTypeRef;
    fn CFRunLoopGetCurrent() -> CFRunLoopRef;
    fn CFRunLoopRunInMode(mode: CFStringRef, secs: f64, ret: u8) -> i32;
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOHIDManagerCreate(a: CFAllocatorRef, opts: u32) -> IOHIDManagerRef;
    fn IOHIDManagerSetDeviceMatching(m: IOHIDManagerRef, d: CFDictionaryRef);
    fn IOHIDManagerOpen(m: IOHIDManagerRef, opts: u32) -> IOReturn;
    fn IOHIDManagerClose(m: IOHIDManagerRef, opts: u32) -> IOReturn;
    fn IOHIDManagerCopyDevices(m: IOHIDManagerRef) -> CFSetRef;
    fn IOHIDManagerScheduleWithRunLoop(m: IOHIDManagerRef, rl: CFRunLoopRef, mode: CFStringRef);
    fn IOHIDManagerUnscheduleFromRunLoop(m: IOHIDManagerRef, rl: CFRunLoopRef, mode: CFStringRef);
    fn IOHIDDeviceGetProperty(d: IOHIDDeviceRef, key: CFStringRef) -> CFTypeRef;
    fn CFNumberGetValue(num: CFNumberRef, t: CFIndex, out: *mut c_void) -> u8;
    fn IOHIDDeviceSetReport(d: IOHIDDeviceRef, t: u32, id: CFIndex, buf: *const u8, len: CFIndex) -> IOReturn;
    fn IOHIDDeviceRegisterInputReportCallback(
        d: IOHIDDeviceRef,
        buf: *mut u8,
        len: CFIndex,
        cb: Option<extern "C" fn(*mut c_void, IOReturn, *mut c_void, u32, u32, *mut u8, CFIndex)>,
        ctx: *mut c_void,
    );
}

type Inbox = Arc<Mutex<Vec<Vec<u8>>>>;

pub struct Device {
    mgr: IOHIDManagerRef,
    dev: IOHIDDeviceRef,
    inbox: Inbox,
    _inbuf: Box<[u8; 1024]>,
    _ctx: *const Mutex<Vec<Vec<u8>>>,
}

extern "C" fn on_input(ctx: *mut c_void, _r: IOReturn, _s: *mut c_void, _t: u32, _id: u32, rep: *mut u8, len: CFIndex) {
    // [crashaudit] IOKit can report an empty / null report; never unwind across C ABI.
    if ctx.is_null() || rep.is_null() || len <= 0 {
        return;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let inbox = unsafe { &*(ctx as *const Mutex<Vec<Vec<u8>>>) };
        let data = unsafe { std::slice::from_raw_parts(rep, len as usize) }.to_vec();
        if let Ok(mut q) = inbox.lock() {
            if q.len() < 4096 {
                q.push(data);
            }
        }
    }));
}

unsafe fn cfnum(v: i32) -> CFNumberRef {
    CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &v as *const i32 as *const c_void)
}
unsafe fn cfstr(s: &str) -> CFStringRef {
    let c = std::ffi::CString::new(s).unwrap();
    CFStringCreateWithCString(kCFAllocatorDefault, c.as_ptr(), kCFStringEncodingUTF8)
}

impl Device {
    /// Must be called on a thread whose run loop is pumped via [`Device::poll`].
    pub fn open(vid: i32, pid: i32) -> Result<Self, Error> {
        unsafe {
            let mgr = IOHIDManagerCreate(kCFAllocatorDefault, 0);
            let dict = CFDictionaryCreateMutable(
                kCFAllocatorDefault,
                0,
                &kCFTypeDictionaryKeyCallBacks as *const _ as *const c_void,
                &kCFTypeDictionaryValueCallBacks as *const _ as *const c_void,
            );
            let (kv, kp, nv, np) = (cfstr("VendorID"), cfstr("ProductID"), cfnum(vid), cfnum(pid));
            CFDictionarySetValue(dict, kv, nv);
            CFDictionarySetValue(dict, kp, np);
            IOHIDManagerSetDeviceMatching(mgr, dict);
            for r in [kv, kp, nv, np, dict as CFTypeRef] {
                CFRelease(r);
            }
            IOHIDManagerScheduleWithRunLoop(mgr, CFRunLoopGetCurrent(), kCFRunLoopDefaultMode);
            let r = IOHIDManagerOpen(mgr, 0);
            if r != 0 {
                IOHIDManagerUnscheduleFromRunLoop(mgr, CFRunLoopGetCurrent(), kCFRunLoopDefaultMode);
                CFRelease(mgr);
                return Err(Error::Io(r));
            }
            let set = IOHIDManagerCopyDevices(mgr);
            if set.is_null() || CFSetGetCount(set) < 1 {
                if !set.is_null() {
                    CFRelease(set);
                }
                IOHIDManagerUnscheduleFromRunLoop(mgr, CFRunLoopGetCurrent(), kCFRunLoopDefaultMode);
                IOHIDManagerClose(mgr, 0);
                CFRelease(mgr);
                return Err(Error::NotFound);
            }
            let n = CFSetGetCount(set) as usize;
            let mut all = vec![std::ptr::null(); n];
            CFSetGetValues(set, all.as_mut_ptr());
            let usage_key = cfstr("PrimaryUsagePage");
            let mut picked: *const c_void = std::ptr::null();
            for &d in &all {
                if d.is_null() {
                    continue;
                }
                let val = IOHIDDeviceGetProperty(d as IOHIDDeviceRef, usage_key);
                if !val.is_null() {
                    let mut page: i32 = 0;
                    if CFNumberGetValue(val as CFNumberRef, kCFNumberSInt32Type, &mut page as *mut i32 as *mut c_void) != 0 && page == 0xFFA0 {
                        picked = d;
                        break;
                    }
                }
            }
            CFRelease(usage_key);
            let first = if !picked.is_null() { picked } else { all[0] };
            CFRetain(first);
            CFRelease(set);
            let dev = first as IOHIDDeviceRef;
            let inbox: Inbox = Arc::new(Mutex::new(Vec::new()));
            let ctx = Arc::into_raw(inbox.clone());
            let mut inbuf = Box::new([0u8; 1024]);
            IOHIDDeviceRegisterInputReportCallback(dev, inbuf.as_mut_ptr(), 1024, Some(on_input), ctx as *mut c_void);
            Ok(Self { mgr, dev, inbox, _inbuf: inbuf, _ctx: ctx })
        }
    }

    pub fn send(&self, report: &[u8; REPORT_LEN]) -> Result<(), Error> {
        let r = unsafe { IOHIDDeviceSetReport(self.dev, kIOHIDReportTypeOutput, 0, report.as_ptr(), REPORT_LEN as CFIndex) };
        if r == 0 {
            Ok(())
        } else {
            Err(Error::Io(r))
        }
    }

    /// Pump the run loop for up to `wait` and return input reports received.
    pub fn poll(&self, wait: Duration) -> Vec<Vec<u8>> {
        let end = Instant::now() + wait;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, left.as_secs_f64().min(0.05), 0) };
            if Instant::now() >= end {
                break;
            }
        }
        std::mem::take(&mut *self.inbox.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe {
            // Unregister callback and detach from run loop before releasing device or context.
            IOHIDDeviceRegisterInputReportCallback(self.dev, self._inbuf.as_mut_ptr(), 0, None, std::ptr::null_mut());
            IOHIDManagerUnscheduleFromRunLoop(self.mgr, CFRunLoopGetCurrent(), kCFRunLoopDefaultMode);
            IOHIDManagerClose(self.mgr, 0);
            CFRelease(self.dev as CFTypeRef);
            CFRelease(self.mgr as CFTypeRef);
            drop(Arc::from_raw(self._ctx));
        }
    }
}
