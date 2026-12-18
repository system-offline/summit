//! macOS system services without helper processes: Bonjour (dns_sd in libSystem), power assertions (IOKit),
//! the computer name (SystemConfiguration). Each has a no-op fallback elsewhere so the crate builds for tests.

#![allow(non_camel_case_types, non_upper_case_globals)]

use std::ffi::{c_char, c_void, CString};

// ---------------------------------------------------------------- CoreFoundation (shared with transcode.rs)
pub type CFTypeRef = *const c_void;
pub type CFStringRef = *const c_void;
pub type CFAllocatorRef = *const c_void;
pub const kCFStringEncodingUTF8: u32 = 0x0800_0100;

#[cfg(target_os = "macos")]
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    pub fn CFRelease(cf: CFTypeRef);
    pub fn CFStringCreateWithCString(alloc: CFAllocatorRef, s: *const c_char, enc: u32) -> CFStringRef;
    pub fn CFStringGetCString(s: CFStringRef, buf: *mut c_char, size: isize, enc: u32) -> u8;
}

#[cfg(target_os = "macos")]
pub fn cfstr(s: &str) -> CFStringRef {
    let c = CString::new(s.replace('\0', "")).unwrap();
    unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), kCFStringEncodingUTF8) }
}

// ---------------------------------------------------------------- the Mac's name
#[cfg(target_os = "macos")]
#[link(name = "SystemConfiguration", kind = "framework")]
extern "C" {
    fn SCDynamicStoreCopyComputerName(store: *const c_void, enc: *mut u32) -> CFStringRef;
}

/// "Will's MacBook Pro" (System Settings › General › Sharing), as `scutil --get ComputerName`.
/// A CFString's text (not released).
#[cfg(target_os = "macos")]
pub fn cf_string(s: CFStringRef) -> Option<String> {
    let mut buf = vec![0 as c_char; 1024];
    let ok = unsafe { CFStringGetCString(s, buf.as_mut_ptr(), buf.len() as isize, kCFStringEncodingUTF8) };
    (ok != 0).then(|| unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned())
}

pub fn computer_name() -> String {
    #[cfg(target_os = "macos")]
    unsafe {
        let s = SCDynamicStoreCopyComputerName(std::ptr::null(), std::ptr::null_mut());
        if !s.is_null() {
            let mut buf = vec![0 as c_char; 512];
            let ok = CFStringGetCString(s, buf.as_mut_ptr(), buf.len() as isize, kCFStringEncodingUTF8);
            CFRelease(s);
            if ok != 0 {
                let name = std::ffi::CStr::from_ptr(buf.as_ptr()).to_string_lossy().trim().to_string();
                if !name.is_empty() {
                    return name;
                }
            }
        }
    }
    std::env::var("HOST").unwrap_or_else(|_| "Mac".into())
}

// ---------------------------------------------------------------- Bonjour
#[cfg(target_os = "macos")]
extern "C" {
    // dns_sd.h (libSystem): DNSServiceRegister / DNSServiceRefDeallocate.
    fn DNSServiceRegister(
        sd_ref: *mut *mut c_void,
        flags: u32,
        interface_index: u32,
        name: *const c_char,
        regtype: *const c_char,
        domain: *const c_char,
        host: *const c_char,
        port_network_order: u16,
        txt_len: u16,
        txt: *const c_void,
        callback: *const c_void,
        context: *mut c_void,
    ) -> i32;
    fn DNSServiceRefDeallocate(sd_ref: *mut c_void);
}

/// A Bonjour advert ("Summit on <Mac>", `_summit._tcp`, TXT `v=1`), withdrawn on drop. The registration lives in
/// mDNSResponder for as long as the connection (the ref) is open, so nothing has to be pumped.
pub struct Advert(*mut c_void);
unsafe impl Send for Advert {}
unsafe impl Sync for Advert {}

impl Advert {
    pub fn register(name: &str, service: &str, port: u16) -> Result<Advert, String> {
        #[cfg(target_os = "macos")]
        {
            let name = CString::new(name.replace('\0', "")).map_err(|e| e.to_string())?;
            let ty = CString::new(service).map_err(|e| e.to_string())?;
            let txt: [u8; 4] = [3, b'v', b'=', b'1'];
            let mut r: *mut c_void = std::ptr::null_mut();
            let err = unsafe {
                DNSServiceRegister(
                    &mut r,
                    0,
                    0,
                    name.as_ptr(),
                    ty.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    port.to_be(),
                    txt.len() as u16,
                    txt.as_ptr() as *const c_void,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                )
            };
            if err != 0 || r.is_null() {
                return Err(format!("Bonjour registration failed ({err})"));
            }
            Ok(Advert(r))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (name, service, port);
            Err("Bonjour is macOS only".into())
        }
    }
}

impl Drop for Advert {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        unsafe {
            DNSServiceRefDeallocate(self.0)
        }
    }
}

// ---------------------------------------------------------------- power assertions (keep awake)
#[cfg(target_os = "macos")]
#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOPMAssertionCreateWithName(ty: CFStringRef, level: u32, name: CFStringRef, id: *mut u32) -> i32;
    fn IOPMAssertionRelease(id: u32) -> i32;
}

/// What `caffeinate -i -s` holds: no idle sleep, and no system sleep on mains power. Released on drop.
pub struct KeepAwake(Vec<u32>);

impl KeepAwake {
    pub fn hold(reason: &str) -> Option<KeepAwake> {
        #[cfg(target_os = "macos")]
        unsafe {
            let mut ids = vec![];
            let name = cfstr(reason);
            for ty in ["PreventUserIdleSystemSleep", "PreventSystemSleep"] {
                let t = cfstr(ty);
                let mut id = 0u32;
                if IOPMAssertionCreateWithName(t, 255, name, &mut id) == 0 {
                    ids.push(id);
                }
                CFRelease(t);
            }
            CFRelease(name);
            if ids.is_empty() {
                None
            } else {
                Some(KeepAwake(ids))
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = reason;
            None
        }
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        for id in &self.0 {
            unsafe {
                IOPMAssertionRelease(*id);
            }
        }
    }
}

/// Run this thread at background priority (transcodes must never compete with audio or the UI).
pub fn background_thread() {
    #[cfg(target_os = "macos")]
    unsafe {
        extern "C" {
            fn pthread_set_qos_class_self_np(qos: u32, rel: i32) -> i32;
        }
        pthread_set_qos_class_self_np(0x09, 0); // QOS_CLASS_BACKGROUND
    }
}
