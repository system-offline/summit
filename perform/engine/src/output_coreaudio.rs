//! Direct CoreAudio HAL output backend (macOS).
//!
//! Avoids `cpal`'s `AUHAL` wrapper (and its internal lock, format converter, and per-callback
//! `mach_timebase_info()` trap) by creating an IOProc directly via `AudioDeviceCreateIOProcID`
//! and starting it with `AudioDeviceStart`. Device enumeration queries only the five lightweight
//! properties needed to list output devices, avoiding `AvailableNominalSampleRates`,
//! `BufferFrameSizeRange`, and Input scope calls on live hardware.

use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr};
use std::mem::size_of;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once, OnceLock};

use crate::dsp_safety::FiniteF32;
use crate::health::{CallbackClock, Health};
use crate::output::{plan_layout, DeviceEntry, MultiResampler, OutputLayout, OutputResampler, Seat};
use crate::output_sink::{sanitize_slice, write_interleaved_multi, write_non_interleaved, BufDesc};

// ---------------------------------------------------------------------------
// CoreAudio / CoreFoundation C FFI
// ---------------------------------------------------------------------------

const fn fourcc(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

const K_AUDIO_OBJECT_SYSTEM_OBJECT: u32 = 1;
const K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN: u32 = 0;
const K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL: u32 = fourcc(b"glob");
const K_AUDIO_DEVICE_PROPERTY_SCOPE_OUTPUT: u32 = fourcc(b"outp");

const K_AUDIO_HARDWARE_PROPERTY_DEVICES: u32 = fourcc(b"dev#");
const K_AUDIO_HARDWARE_PROPERTY_DEFAULT_OUTPUT_DEVICE: u32 = fourcc(b"dOut");
const K_AUDIO_DEVICE_PROPERTY_DEVICE_UID: u32 = fourcc(b"uid ");
const K_AUDIO_OBJECT_PROPERTY_NAME: u32 = fourcc(b"lnam");
const K_AUDIO_DEVICE_PROPERTY_STREAM_CONFIGURATION: u32 = fourcc(b"slay");
const K_AUDIO_DEVICE_PROPERTY_STREAM_FORMAT: u32 = fourcc(b"sfmt");
const K_AUDIO_DEVICE_PROPERTY_SAFETY_OFFSET: u32 = fourcc(b"saft");
const K_AUDIO_DEVICE_PROPERTY_LATENCY: u32 = fourcc(b"ltnc");
const K_AUDIO_DEVICE_PROPERTY_TRANSPORT_TYPE: u32 = fourcc(b"tran");
const K_AUDIO_DEVICE_TRANSPORT_TYPE_USB: u32 = 0x7573_6220; // 'usb '
const K_AUDIO_DEVICE_PROPERTY_NOMINAL_SAMPLE_RATE: u32 = fourcc(b"nsrt");
const K_AUDIO_DEVICE_PROPERTY_BUFFER_FRAME_SIZE_RANGE: u32 = fourcc(b"fsz#");
const K_AUDIO_DEVICE_PROPERTY_BUFFER_FRAME_SIZE: u32 = fourcc(b"fsiz");
const K_AUDIO_DEVICE_PROPERTY_DEVICE_IS_ALIVE: u32 = fourcc(b"livn");

const K_AUDIO_FORMAT_LINEAR_PCM: u32 = fourcc(b"lpcm");
const K_AUDIO_FORMAT_FLAG_IS_FLOAT: u32 = 1 << 0;
const K_AUDIO_FORMAT_FLAG_IS_NON_INTERLEAVED: u32 = 1 << 5;
const K_AUDIO_TIME_STAMP_HOST_TIME_VALID: u32 = 1 << 1;

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

const MAXF: usize = 4096;

type OSStatus = i32;
type AudioObjectID = u32;
type AudioDeviceID = u32;
type AudioDeviceIOProcID = *mut c_void;
type CFStringRef = *const c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct AudioObjectPropertyAddress {
    m_selector: u32,
    m_scope: u32,
    m_element: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AudioValueRange {
    m_minimum: f64,
    m_maximum: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AudioStreamBasicDescription {
    m_sample_rate: f64,
    m_format_id: u32,
    m_format_flags: u32,
    m_bytes_per_packet: u32,
    m_frames_per_packet: u32,
    m_bytes_per_frame: u32,
    m_channels_per_frame: u32,
    m_bits_per_channel: u32,
    m_reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SMPTETime {
    m_subframes: i16,
    m_subframe_divisor: i16,
    m_counter: u32,
    m_type: u32,
    m_flags: u32,
    m_hours: i16,
    m_minutes: i16,
    m_seconds: i16,
    m_frames: i16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AudioTimeStamp {
    m_sample_time: f64,
    m_host_time: u64,
    m_rate_scalar: f64,
    m_word_clock_time: u64,
    m_smpte_time: SMPTETime,
    m_flags: u32,
    m_reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AudioBuffer {
    m_number_channels: u32,
    m_data_byte_size: u32,
    m_data: *mut c_void,
}

#[repr(C)]
struct AudioBufferList {
    m_number_buffers: u32,
    m_buffers: [AudioBuffer; 1],
}

type AudioObjectPropertyListenerProc = extern "C" fn(
    in_object_id: AudioObjectID,
    in_number_addresses: u32,
    in_addresses: *const AudioObjectPropertyAddress,
    in_client_data: *mut c_void,
) -> OSStatus;

type AudioDeviceIOProc = extern "C" fn(
    in_device: AudioDeviceID,
    in_now: *const AudioTimeStamp,
    in_input_data: *const AudioBufferList,
    in_input_time: *const AudioTimeStamp,
    out_output_data: *mut AudioBufferList,
    in_output_time: *const AudioTimeStamp,
    in_client_data: *mut c_void,
) -> OSStatus;

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectGetPropertyDataSize(
        in_object_id: AudioObjectID,
        in_address: *const AudioObjectPropertyAddress,
        in_qualifier_data_size: u32,
        in_qualifier_data: *const c_void,
        out_data_size: *mut u32,
    ) -> OSStatus;

    fn AudioObjectGetPropertyData(
        in_object_id: AudioObjectID,
        in_address: *const AudioObjectPropertyAddress,
        in_qualifier_data_size: u32,
        in_qualifier_data: *const c_void,
        io_data_size: *mut u32,
        out_data: *mut c_void,
    ) -> OSStatus;

    fn AudioObjectSetPropertyData(
        in_object_id: AudioObjectID,
        in_address: *const AudioObjectPropertyAddress,
        in_qualifier_data_size: u32,
        in_qualifier_data: *const c_void,
        in_data_size: u32,
        in_data: *const c_void,
    ) -> OSStatus;

    fn AudioObjectAddPropertyListener(
        in_object_id: AudioObjectID,
        in_address: *const AudioObjectPropertyAddress,
        in_listener: AudioObjectPropertyListenerProc,
        in_client_data: *mut c_void,
    ) -> OSStatus;

    fn AudioObjectRemovePropertyListener(
        in_object_id: AudioObjectID,
        in_address: *const AudioObjectPropertyAddress,
        in_listener: AudioObjectPropertyListenerProc,
        in_client_data: *mut c_void,
    ) -> OSStatus;

    fn AudioDeviceCreateIOProcID(
        in_device: AudioDeviceID,
        in_proc: AudioDeviceIOProc,
        in_client_data: *mut c_void,
        out_io_proc_id: *mut AudioDeviceIOProcID,
    ) -> OSStatus;

    fn AudioDeviceDestroyIOProcID(
        in_device: AudioDeviceID,
        in_io_proc_id: AudioDeviceIOProcID,
    ) -> OSStatus;

    fn AudioDeviceStart(
        in_device: AudioDeviceID,
        in_proc_id: AudioDeviceIOProcID,
    ) -> OSStatus;

    fn AudioDeviceStop(
        in_device: AudioDeviceID,
        in_proc_id: AudioDeviceIOProcID,
    ) -> OSStatus;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFStringGetCString(
        the_string: CFStringRef,
        buffer: *mut c_char,
        buffer_size: isize,
        encoding: u32,
    ) -> u8;
    fn CFRelease(cf: *const c_void);
}

// ---------------------------------------------------------------------------
// Property Helpers
// ---------------------------------------------------------------------------

#[inline]
fn addr(selector: u32, scope: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        m_selector: selector,
        m_scope: scope,
        m_element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
    }
}

fn get_prop_elem<T: Copy + Default>(id: AudioObjectID, selector: u32, scope: u32, elem: u32) -> Option<T> {
    let a = AudioObjectPropertyAddress {
        m_selector: selector,
        m_scope: scope,
        m_element: elem,
    };
    let mut val = T::default();
    let mut size = size_of::<T>() as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            id,
            &a,
            0,
            ptr::null(),
            &mut size,
            (&mut val as *mut T).cast::<c_void>(),
        )
    };
    (status == 0 && size as usize >= size_of::<T>()).then_some(val)
}

fn get_prop<T: Copy + Default>(id: AudioObjectID, selector: u32, scope: u32) -> Option<T> {
    get_prop_elem(id, selector, scope, K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN)
}

fn output_buffer_channels(device_id: u32) -> Vec<usize> {
    let a = addr(K_AUDIO_DEVICE_PROPERTY_STREAM_CONFIGURATION, K_AUDIO_DEVICE_PROPERTY_SCOPE_OUTPUT);
    let mut size: u32 = 0;
    let status = unsafe { AudioObjectGetPropertyDataSize(device_id, &a, 0, ptr::null(), &mut size) };
    if status != 0 || (size as usize) < size_of::<u32>() {
        return Vec::new();
    }
    let words = (size as usize).div_ceil(size_of::<u64>());
    let mut storage = vec![0u64; words];
    let status = unsafe {
        AudioObjectGetPropertyData(
            device_id,
            &a,
            0,
            ptr::null(),
            &mut size,
            storage.as_mut_ptr().cast::<c_void>(),
        )
    };
    if status != 0 || (size as usize) < size_of::<AudioBufferList>() - size_of::<AudioBuffer>() {
        return Vec::new();
    }
    let abl = storage.as_ptr().cast::<AudioBufferList>();
    let num_buffers = unsafe { (*abl).m_number_buffers } as usize;
    let bufs_offset = size_of::<u64>(); // m_number_buffers (4) + pad (4)
    let buf_size = size_of::<AudioBuffer>();
    let max_fit = (size as usize).saturating_sub(bufs_offset) / buf_size;
    let count = num_buffers.min(max_fit);
    let bufs_ptr = unsafe { ptr::addr_of!((*abl).m_buffers).cast::<AudioBuffer>() };
    (0..count).map(|i| unsafe { (*bufs_ptr.add(i)).m_number_channels as usize }).collect()
}

fn set_prop<T: Copy>(id: AudioObjectID, selector: u32, scope: u32, val: &T) -> OSStatus {
    let a = addr(selector, scope);
    unsafe {
        AudioObjectSetPropertyData(
            id,
            &a,
            0,
            ptr::null(),
            size_of::<T>() as u32,
            (val as *const T).cast::<c_void>(),
        )
    }
}

fn get_cf_string(id: AudioObjectID, selector: u32, scope: u32) -> Option<String> {
    let a = addr(selector, scope);
    let mut cf: CFStringRef = ptr::null();
    let mut size = size_of::<CFStringRef>() as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            id,
            &a,
            0,
            ptr::null(),
            &mut size,
            (&mut cf as *mut CFStringRef).cast::<c_void>(),
        )
    };
    if status != 0 || cf.is_null() {
        return None;
    }
    let mut buf = [0u8; 512];
    let ok = unsafe {
        CFStringGetCString(
            cf,
            buf.as_mut_ptr().cast::<c_char>(),
            buf.len() as isize,
            K_CF_STRING_ENCODING_UTF8,
        )
    };
    unsafe { CFRelease(cf) };
    if ok == 0 {
        return None;
    }
    let s = unsafe { CStr::from_ptr(buf.as_ptr().cast::<c_char>()) }.to_string_lossy().into_owned();
    (!s.is_empty()).then_some(s)
}

fn all_device_ids() -> Vec<AudioDeviceID> {
    let a = addr(K_AUDIO_HARDWARE_PROPERTY_DEVICES, K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL);
    let mut size: u32 = 0;
    let status = unsafe { AudioObjectGetPropertyDataSize(K_AUDIO_OBJECT_SYSTEM_OBJECT, &a, 0, ptr::null(), &mut size) };
    if status != 0 || size == 0 {
        return Vec::new();
    }
    let count = size as usize / size_of::<AudioDeviceID>();
    let mut ids = vec![0u32; count];
    let status = unsafe {
        AudioObjectGetPropertyData(
            K_AUDIO_OBJECT_SYSTEM_OBJECT,
            &a,
            0,
            ptr::null(),
            &mut size,
            ids.as_mut_ptr().cast::<c_void>(),
        )
    };
    if status != 0 {
        return Vec::new();
    }
    ids.truncate(size as usize / size_of::<AudioDeviceID>());
    ids
}

fn default_output_device_id() -> Option<AudioDeviceID> {
    let id: AudioDeviceID = get_prop(
        K_AUDIO_OBJECT_SYSTEM_OBJECT,
        K_AUDIO_HARDWARE_PROPERTY_DEFAULT_OUTPUT_DEVICE,
        K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
    )?;
    (id != 0).then_some(id)
}

pub fn output_channels(device_id: u32) -> Option<u16> {
    let a = addr(K_AUDIO_DEVICE_PROPERTY_STREAM_CONFIGURATION, K_AUDIO_DEVICE_PROPERTY_SCOPE_OUTPUT);
    let mut size: u32 = 0;
    let status = unsafe { AudioObjectGetPropertyDataSize(device_id, &a, 0, ptr::null(), &mut size) };
    if status != 0 || (size as usize) < size_of::<u32>() {
        return None;
    }
    let words = (size as usize).div_ceil(size_of::<u64>());
    let mut storage = vec![0u64; words];
    let status = unsafe {
        AudioObjectGetPropertyData(
            device_id,
            &a,
            0,
            ptr::null(),
            &mut size,
            storage.as_mut_ptr().cast::<c_void>(),
        )
    };
    if status != 0 || (size as usize) < size_of::<AudioBufferList>() - size_of::<AudioBuffer>() {
        return None;
    }
    let abl = storage.as_ptr().cast::<AudioBufferList>();
    let num_buffers = unsafe { (*abl).m_number_buffers } as usize;
    let bufs_offset = size_of::<u64>(); // m_number_buffers (4) + pad (4)
    let buf_size = size_of::<AudioBuffer>();
    let max_fit = (size as usize).saturating_sub(bufs_offset) / buf_size;
    let count = num_buffers.min(max_fit);
    let bufs_ptr = unsafe { ptr::addr_of!((*abl).m_buffers).cast::<AudioBuffer>() };
    let mut total: u32 = 0;
    for i in 0..count {
        let ch = unsafe { (*bufs_ptr.add(i)).m_number_channels };
        total = total.saturating_add(ch);
    }
    Some(total.min(u16::MAX as u32) as u16)
}

// ---------------------------------------------------------------------------
// Public Enumeration & Geometry
// ---------------------------------------------------------------------------

static HAL_TOPOLOGY_GEN: AtomicU64 = AtomicU64::new(1);
static HAL_LISTENERS_OK: AtomicBool = AtomicBool::new(false);
static HAL_SYSTEM_INIT: Once = Once::new();

extern "C" fn system_property_listener(
    in_object_id: AudioObjectID,
    _in_number_addresses: u32,
    _in_addresses: *const AudioObjectPropertyAddress,
    _in_client_data: *mut c_void,
) -> OSStatus {
    if in_object_id == K_AUDIO_OBJECT_SYSTEM_OBJECT {
        HAL_TOPOLOGY_GEN.fetch_add(1, Ordering::Release);
    }
    0
}

/// Monotonic generation incremented by CoreAudio whenever output device topology or default changes (ADR-0014).
pub fn hal_topology_gen() -> u64 {
    HAL_SYSTEM_INIT.call_once(|| unsafe {
        let dev_addr = addr(K_AUDIO_HARDWARE_PROPERTY_DEVICES, K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL);
        let def_addr = addr(K_AUDIO_HARDWARE_PROPERTY_DEFAULT_OUTPUT_DEVICE, K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL);
        let s1 = AudioObjectAddPropertyListener(K_AUDIO_OBJECT_SYSTEM_OBJECT, &dev_addr, system_property_listener, ptr::null_mut());
        let s2 = AudioObjectAddPropertyListener(K_AUDIO_OBJECT_SYSTEM_OBJECT, &def_addr, system_property_listener, ptr::null_mut());
        HAL_LISTENERS_OK.store(s1 == 0 && s2 == 0, Ordering::Release);
    });
    HAL_TOPOLOGY_GEN.load(Ordering::Acquire)
}

/// True when both CoreAudio system topology listeners registered successfully.
pub fn hal_listeners_ok() -> bool {
    let _ = hal_topology_gen();
    HAL_LISTENERS_OK.load(Ordering::Acquire)
}

/// Lightweight macOS output device enumeration.
/// Queries only `Devices`, `DefaultOutputDevice`, `DeviceUID`, `Name`, and output
/// `StreamConfiguration` — never `AvailableNominalSampleRates`, `BufferFrameSizeRange`,
/// or Input scope on live devices.
pub fn list_devices_macos() -> Vec<DeviceEntry> {
    let def_id = default_output_device_id();
    let mut out = Vec::new();
    for id in all_device_ids() {
        let channels = match output_channels(id) {
            Some(c) if c > 0 => c,
            _ => continue,
        };
        let Some(uid) = get_cf_string(id, K_AUDIO_DEVICE_PROPERTY_DEVICE_UID, K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL) else {
            continue;
        };
        let name = get_cf_string(id, K_AUDIO_OBJECT_PROPERTY_NAME, K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL)
            .unwrap_or_else(|| uid.clone());
        out.push(DeviceEntry {
            is_default: def_id == Some(id),
            uid,
            name,
            channels,
        });
    }
    out
}

/// CoreAudio UID of the current system default output device.
pub fn default_uid_macos() -> Option<String> {
    let id = default_output_device_id()?;
    get_cf_string(id, K_AUDIO_DEVICE_PROPERTY_DEVICE_UID, K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL)
}

/// Resolve a CoreAudio `AudioDeviceID` for the default device (`uid == None`),
/// exact UID match, exact name match, or case-insensitive name substring match.
pub fn find_device_id(uid: Option<&str>) -> Option<u32> {
    let Some(want) = uid else {
        return default_output_device_id();
    };
    let want_l = want.to_lowercase();
    let mut exact_name = None;
    let mut sub_name = None;
    for id in all_device_ids() {
        if !matches!(output_channels(id), Some(c) if c > 0) {
            continue;
        }
        if let Some(dev_uid) = get_cf_string(id, K_AUDIO_DEVICE_PROPERTY_DEVICE_UID, K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL) {
            if dev_uid == want {
                return Some(id);
            }
        }
        if let Some(name) = get_cf_string(id, K_AUDIO_OBJECT_PROPERTY_NAME, K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL) {
            let name_l = name.to_lowercase();
            if exact_name.is_none() && name_l == want_l {
                exact_name = Some(id);
            } else if sub_name.is_none() && name_l.contains(&want_l) {
                sub_name = Some(id);
            }
        }
    }
    exact_name.or(sub_name)
}

pub fn device_name(device_id: u32) -> Option<String> {
    get_cf_string(device_id, K_AUDIO_OBJECT_PROPERTY_NAME, K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL)
}

pub fn device_uid(device_id: u32) -> Option<String> {
    get_cf_string(device_id, K_AUDIO_DEVICE_PROPERTY_DEVICE_UID, K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DeviceGeometry {
    pub safety_offset: u32,
    pub latency: u32,
    pub transport_type: u32,
    pub sample_rate: u32,
    pub min_buffer_frames: u32,
    pub max_buffer_frames: u32,
}

impl DeviceGeometry {
    pub fn is_usb(&self) -> bool {
        self.transport_type == K_AUDIO_DEVICE_TRANSPORT_TYPE_USB
    }
    pub fn safety_plus_latency(&self) -> u32 {
        self.safety_offset.saturating_add(self.latency)
    }
}

pub fn device_geometry(device_id: u32) -> DeviceGeometry {
    let safety_offset: u32 = get_prop(
        device_id,
        K_AUDIO_DEVICE_PROPERTY_SAFETY_OFFSET,
        K_AUDIO_DEVICE_PROPERTY_SCOPE_OUTPUT,
    )
    .unwrap_or(0);
    let latency: u32 = get_prop(
        device_id,
        K_AUDIO_DEVICE_PROPERTY_LATENCY,
        K_AUDIO_DEVICE_PROPERTY_SCOPE_OUTPUT,
    )
    .unwrap_or(0);
    let transport_type: u32 = get_prop(
        device_id,
        K_AUDIO_DEVICE_PROPERTY_TRANSPORT_TYPE,
        K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
    )
    .unwrap_or(0);
    let sample_rate_f64: f64 = get_prop(
        device_id,
        K_AUDIO_DEVICE_PROPERTY_NOMINAL_SAMPLE_RATE,
        K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
    )
    .unwrap_or(0.0);
    let range: AudioValueRange = get_prop(
        device_id,
        K_AUDIO_DEVICE_PROPERTY_BUFFER_FRAME_SIZE_RANGE,
        K_AUDIO_DEVICE_PROPERTY_SCOPE_OUTPUT,
    )
    .unwrap_or_default();
    let sample_rate = if sample_rate_f64.is_finite() && sample_rate_f64 > 0.0 {
        sample_rate_f64.round() as u32
    } else {
        0
    };
    let min_buffer_frames = if range.m_minimum.is_finite() && range.m_minimum > 0.0 {
        range.m_minimum.round() as u32
    } else {
        0
    };
    let max_buffer_frames = if range.m_maximum.is_finite() && range.m_maximum > 0.0 {
        range.m_maximum.round() as u32
    } else {
        0
    };
    DeviceGeometry {
        safety_offset,
        latency,
        transport_type,
        sample_rate,
        min_buffer_frames,
        max_buffer_frames,
    }
}

// ---------------------------------------------------------------------------
// Direct HAL IOProc Output Stream
// ---------------------------------------------------------------------------

#[allow(dead_code)]
pub struct HalOpenedInfo {
    pub device_id: u32,
    pub device_name: String,
    pub uid: String,
    pub buffer_frames: u32,
    pub device_sample_rate: u32,
    pub channels: u16,
    pub interleaved: bool,
    pub safety_offset: u32,
    pub latency: u32,
    pub is_usb: bool,
}

enum HalMode {
    Stereo {
        tmp: Vec<f32>,
        rs: Option<OutputResampler>,
    },
    Split {
        plan: (Option<usize>, Option<usize>),
        ph: Vec<f32>,
        ms: Vec<f32>,
        quad: Vec<f32>,
        rs: Option<MultiResampler>,
    },
    External {
        pairs: Vec<usize>,
        mix: Vec<f32>,
        st: Vec<Vec<f32>>,
        quad: Vec<f32>,
        rs: Option<MultiResampler>,
    },
}

struct HalContext {
    seat: Seat,
    health: Arc<Health>,
    clk: CallbackClock,
    mode: HalMode,
    interleaved: bool,
    safe_buf: Vec<FiniteF32>,
    nan_faults: AtomicU64,
}

struct ListenerContext {
    seat: Seat,
    device_id: AudioDeviceID,
    dev_rate: u32,
    active: AtomicBool,
}

static NEXT_LISTENER_TOKEN: AtomicUsize = AtomicUsize::new(1);

fn listener_registry() -> &'static Mutex<HashMap<usize, Arc<ListenerContext>>> {
    static REG: OnceLock<Mutex<HashMap<usize, Arc<ListenerContext>>>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(HashMap::new()))
}

pub struct HalStream {
    device_id: AudioDeviceID,
    io_proc_id: AudioDeviceIOProcID,
    ctx: *mut HalContext,
    listener_token: usize,
    listener_ctx: Arc<ListenerContext>,
    alive_listener: bool,
    rate_listener: bool,
}

// SAFETY: CoreAudio's AudioDeviceStart / Stop / DestroyIOProcID and
// AudioObjectRemovePropertyListener are thread-safe. `ctx` is accessed
// exclusively by the IOProc (stopped and destroyed before freeing in Drop),
// and `listener_ctx` is reference-counted in `listener_registry()` so in-flight
// callbacks can never dereference freed memory.
unsafe impl Send for HalStream {}
unsafe impl Sync for HalStream {}

impl HalStream {
    pub fn play(&self) -> Result<(), String> {
        let status = unsafe { AudioDeviceStart(self.device_id, self.io_proc_id) };
        if status == 0 {
            Ok(())
        } else {
            Err(format!("AudioDeviceStart failed: {status}"))
        }
    }

    pub fn pause(&self) -> Result<(), String> {
        let status = unsafe { AudioDeviceStop(self.device_id, self.io_proc_id) };
        if status == 0 {
            Ok(())
        } else {
            Err(format!("AudioDeviceStop failed: {status}"))
        }
    }
}

impl Drop for HalStream {
    fn drop(&mut self) {
        self.listener_ctx.active.store(false, Ordering::Release);
        let token_ptr = self.listener_token as *mut c_void;
        if self.alive_listener {
            let a = addr(K_AUDIO_DEVICE_PROPERTY_DEVICE_IS_ALIVE, K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL);
            let _ = unsafe { AudioObjectRemovePropertyListener(self.device_id, &a, property_listener, token_ptr) };
        }
        if self.rate_listener {
            let a = addr(K_AUDIO_DEVICE_PROPERTY_NOMINAL_SAMPLE_RATE, K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL);
            let _ = unsafe { AudioObjectRemovePropertyListener(self.device_id, &a, property_listener, token_ptr) };
        }
        // Remove token from registry: any already-dispatched callback holding a cloned Arc stays valid until return.
        listener_registry().lock().unwrap_or_else(|e| e.into_inner()).remove(&self.listener_token);
        unsafe {
            let _ = AudioDeviceStop(self.device_id, self.io_proc_id);
            let destroyed = AudioDeviceDestroyIOProcID(self.device_id, self.io_proc_id);
            if destroyed == 0 {
                drop(Box::from_raw(self.ctx));
            }
        }
    }
}

extern "C" fn property_listener(
    in_object_id: AudioObjectID,
    in_number_addresses: u32,
    in_addresses: *const AudioObjectPropertyAddress,
    in_client_data: *mut c_void,
) -> OSStatus {
    if in_client_data.is_null() || in_addresses.is_null() {
        return 0;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let token = in_client_data as usize;
        let lctx = {
            let Ok(reg) = listener_registry().lock() else { return };
            reg.get(&token).cloned()
        };
        let Some(lctx) = lctx else { return };
        if !lctx.active.load(Ordering::Acquire) || in_object_id != lctx.device_id {
            return;
        }
        let addrs = unsafe { std::slice::from_raw_parts(in_addresses, in_number_addresses as usize) };
        for a in addrs {
            match a.m_selector {
                K_AUDIO_DEVICE_PROPERTY_DEVICE_IS_ALIVE => {
                    let alive: Option<u32> = get_prop(
                        lctx.device_id,
                        K_AUDIO_DEVICE_PROPERTY_DEVICE_IS_ALIVE,
                        K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
                    );
                    if alive != Some(1) {
                        lctx.seat.error("stream error: audio device disconnected");
                    }
                }
                K_AUDIO_DEVICE_PROPERTY_NOMINAL_SAMPLE_RATE => {
                    let new_rate: Option<f64> = get_prop(
                        lctx.device_id,
                        K_AUDIO_DEVICE_PROPERTY_NOMINAL_SAMPLE_RATE,
                        K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
                    );
                    if let Some(r) = new_rate {
                        if (r - lctx.dev_rate as f64).abs() > 0.5 {
                            lctx.seat.error("stream error: sample rate changed");
                        }
                    } else {
                        lctx.seat.error("stream error: sample rate changed");
                    }
                }
                _ => {}
            }
        }
    }));
    0
}

#[inline]
unsafe fn buffer_list_mut<'a>(abl: *mut AudioBufferList) -> &'a mut [AudioBuffer] {
    let count = (*abl).m_number_buffers as usize;
    let ptr = ptr::addr_of_mut!((*abl).m_buffers).cast::<AudioBuffer>();
    std::slice::from_raw_parts_mut(ptr, count)
}

#[inline]
unsafe fn buf_as_f32_mut(buf: &mut AudioBuffer) -> Option<&mut [f32]> {
    if buf.m_data.is_null() || (buf.m_data_byte_size as usize) < size_of::<f32>() {
        return None;
    }
    let ptr = buf.m_data.cast::<f32>();
    if (ptr as usize) % std::mem::align_of::<f32>() != 0 {
        return None;
    }
    let len = (buf.m_data_byte_size as usize) / size_of::<f32>();
    Some(std::slice::from_raw_parts_mut(ptr, len))
}

#[inline]
fn zero_abl(bufs: &mut [AudioBuffer]) {
    for b in bufs.iter_mut() {
        if let Some(dst) = unsafe { buf_as_f32_mut(b) } {
            dst.fill(0.0);
        }
    }
}

#[inline]
fn host_time_secs(ts: *const AudioTimeStamp) -> Option<f64> {
    if ts.is_null() {
        return None;
    }
    let t = unsafe { &*ts };
    if (t.m_flags & K_AUDIO_TIME_STAMP_HOST_TIME_VALID) == 0 {
        return None;
    }
    let s = crate::state::host_seconds(t.m_host_time);
    (s.is_finite() && s > 0.0).then_some(s)
}

/// Convert an `AudioBuffer` slice into stack-allocated `BufDesc` views (zero heap allocation).
fn with_buf_descs(bufs: &mut [AudioBuffer], f: impl FnOnce(&mut [BufDesc<'_>])) {
    const MAX_DESCS: usize = 32;
    let mut storage: [std::mem::MaybeUninit<BufDesc<'_>>; MAX_DESCS] =
        unsafe { std::mem::MaybeUninit::uninit().assume_init() };
    let count = bufs.len().min(MAX_DESCS);
    for (i, b) in bufs.iter_mut().take(count).enumerate() {
        let channels = b.m_number_channels as usize;
        let data = match unsafe { buf_as_f32_mut(b) } {
            Some(d) => d,
            None => &mut [],
        };
        storage[i].write(BufDesc::new(channels, data));
    }
    let descs = unsafe { std::slice::from_raw_parts_mut(storage.as_mut_ptr().cast::<BufDesc<'_>>(), count) };
    f(descs);
    for d in storage.iter_mut().take(count) {
        unsafe { d.assume_init_drop() };
    }
}

extern "C" fn io_proc(
    _in_device: AudioDeviceID,
    in_now: *const AudioTimeStamp,
    _in_input_data: *const AudioBufferList,
    _in_input_time: *const AudioTimeStamp,
    out_output_data: *mut AudioBufferList,
    in_output_time: *const AudioTimeStamp,
    in_client_data: *mut c_void,
) -> OSStatus {
    if out_output_data.is_null() || in_client_data.is_null() {
        return 0;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        io_proc_inner(in_now, out_output_data, in_output_time, in_client_data);
    }));
    0
}

fn io_proc_inner(
    in_now: *const AudioTimeStamp,
    out_output_data: *mut AudioBufferList,
    in_output_time: *const AudioTimeStamp,
    in_client_data: *mut c_void,
) {
    let bufs = unsafe { buffer_list_mut(out_output_data) };
    if bufs.is_empty() {
        return;
    }
    let ctx = unsafe { &mut *in_client_data.cast::<HalContext>() };
    if !ctx.seat.live() {
        zero_abl(bufs);
        return;
    }
    let b0_ch = bufs[0].m_number_channels as usize;
    let b0_bytes = bufs[0].m_data_byte_size as usize;
    if b0_ch == 0 || bufs[0].m_data.is_null() || b0_bytes == 0 {
        zero_abl(bufs);
        return;
    }
    let interleaved = ctx.interleaved;
    let frames = if interleaved {
        b0_bytes / (b0_ch * size_of::<f32>())
    } else {
        b0_bytes / size_of::<f32>()
    };
    if frames == 0 {
        zero_abl(bufs);
        return;
    }

    // Zero timebase syscalls: uses cached multiplier in crate::state::host_seconds.
    let host_s = host_time_secs(in_now);
    let out_s = host_time_secs(in_output_time);
    let playback_ns = out_s.map(|s| (s * 1e9) as u128);
    let latency_s = match (host_s, out_s) {
        (Some(cb), Some(pb)) if pb > cb => Some(pb - cb),
        _ => None,
    };

    ctx.clk.begin(&ctx.health, playback_ns, frames);
    let mut guard = ctx.seat.take();
    if let Some(c) = guard.as_deref_mut() {
        c.set_device_latency(latency_s);
    }
    if guard.is_none() {
        ctx.clk.starved(&ctx.health);
    }

    let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // Zero output once so unused channels are always silent.
        zero_abl(bufs);
        match &mut ctx.mode {
            HalMode::Stereo { tmp, rs } => {
                let mut done = 0;
                while done < frames {
                    let n = (frames - done).min(MAXF);
                    let out = &mut tmp[..2 * n];
                    match guard.as_deref_mut() {
                        Some(c) => {
                            if done == 0 {
                                if let Some(t) = host_s {
                                    c.set_host_time(t);
                                }
                            }
                            match rs.as_mut() {
                                Some(r) => {
                                    let extra = r.delay_seconds();
                                    if let Some(lat) = latency_s {
                                        c.set_device_latency(Some(lat + extra));
                                    }
                                    r.fill(out, |b| c.render(b));
                                }
                                None => c.render(out),
                            }
                        }
                        None => out.fill(0.0),
                    }
                    let safe = &mut ctx.safe_buf[..2 * n];
                    sanitize_slice(out, safe, &ctx.nan_faults);
                    let map: [Option<usize>; 2] = [Some(0), Some(1)];
                    with_buf_descs(bufs, |descs| {
                        if interleaved {
                            write_interleaved_multi(descs, safe, 2, n, done, &map);
                        } else {
                            write_non_interleaved(descs, safe, 2, n, done, &map);
                        }
                    });
                    done += n;
                }
            }
            HalMode::Split { plan, ph, ms, quad, rs } => {
                let mut done = 0;
                while done < frames {
                    let n = (frames - done).min(MAXF);
                    let q = &mut quad[..4 * n];
                    if let (Some(r), Some(c), Some(lat)) = (rs.as_ref(), guard.as_deref_mut(), latency_s) {
                        c.set_device_latency(Some(lat + r.delay_seconds()));
                    }
                    if done == 0 {
                        if let (Some(t), Some(c)) = (host_s, guard.as_deref_mut()) {
                            c.set_host_time(t);
                        }
                    }
                    let mut render = |b: &mut [f32]| {
                        let m = b.len() / 4;
                        match guard.as_deref_mut() {
                            Some(c) => {
                                c.render_split(&mut ph[..2 * m], &mut ms[..2 * m]);
                                crate::output::interleave_quad(b, &ph[..2 * m], &ms[..2 * m]);
                            }
                            None => b.fill(0.0),
                        }
                    };
                    match rs.as_mut() {
                        Some(r) => r.fill(q, render),
                        None => render(q),
                    }
                    let safe = &mut ctx.safe_buf[..4 * n];
                    sanitize_slice(q, safe, &ctx.nan_faults);
                    let map: [Option<usize>; 4] = [
                        plan.1,
                        plan.1.map(|p| p + 1),
                        plan.0,
                        plan.0.map(|m| m + 1),
                    ];
                    with_buf_descs(bufs, |descs| {
                        let total_ch = crate::output_sink::total_channels(descs);
                        if total_ch == 1 {
                            // Mono fold uses phones if present, else master.
                            let mono_map: [Option<usize>; 4] = if plan.1.is_some() {
                                [Some(0), Some(1), None, None]
                            } else {
                                [None, None, Some(0), Some(1)]
                            };
                            if interleaved {
                                write_interleaved_multi(descs, safe, 4, n, done, &mono_map);
                            } else {
                                write_non_interleaved(descs, safe, 4, n, done, &mono_map);
                            }
                        } else if interleaved {
                            write_interleaved_multi(descs, safe, 4, n, done, &map);
                        } else {
                            write_non_interleaved(descs, safe, 4, n, done, &map);
                        }
                    });
                    done += n;
                }
            }
            HalMode::External { pairs, mix, st, quad, rs } => {
                let nd = pairs.len().min(crate::command::DECKS);
                let w = 2 * nd;
                let mut done = 0;
                while done < frames {
                    let n = (frames - done).min(MAXF);
                    let q = &mut quad[..w * n];
                    if done == 0 {
                        if let Some(c) = guard.as_deref_mut() {
                            if let Some(t) = host_s {
                                c.set_host_time(t);
                            }
                        }
                    }
                    if let (Some(r), Some(c), Some(lat)) = (rs.as_ref(), guard.as_deref_mut(), latency_s) {
                        c.set_device_latency(Some(lat + r.delay_seconds()));
                    }
                    let mut render_stems = |b: &mut [f32]| {
                        let m = b.len() / w;
                        match guard.as_deref_mut() {
                            Some(c) => {
                                let mut slices: [&mut [f32]; crate::command::DECKS] = Default::default();
                                for (i, v) in st.iter_mut().enumerate() {
                                    slices[i] = &mut v[..2 * m];
                                }
                                c.render_with_stems(&mut mix[..2 * m], Some(&mut slices[..nd]));
                                for f in 0..m {
                                    for d in 0..nd {
                                        b[w * f + 2 * d] = st[d][2 * f];
                                        b[w * f + 2 * d + 1] = st[d][2 * f + 1];
                                    }
                                }
                            }
                            None => b.fill(0.0),
                        }
                    };
                    match rs.as_mut() {
                        Some(r) => r.fill(q, render_stems),
                        None => render_stems(q),
                    }
                    let safe = &mut ctx.safe_buf[..w * n];
                    sanitize_slice(q, safe, &ctx.nan_faults);
                    let mut map: [Option<usize>; 2 * crate::command::DECKS] = [None; 2 * crate::command::DECKS];
                    for (d, &p) in pairs.iter().take(nd).enumerate() {
                        map[2 * d] = Some(p);
                        map[2 * d + 1] = Some(p + 1);
                    }
                    with_buf_descs(bufs, |descs| {
                        if interleaved {
                            write_interleaved_multi(descs, safe, w, n, done, &map[..w]);
                        } else {
                            write_non_interleaved(descs, safe, w, n, done, &map[..w]);
                        }
                    });
                    done += n;
                }
            }
        }
    }))
    .is_ok();

    if !ok {
        zero_abl(bufs);
        ctx.health.render_panics.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    ctx.clk.end(&ctx.health);
}

/// Open a direct CoreAudio HAL output stream on `device_id`.
///
/// Returns `Err` if the device's virtual output stream format is not 32-bit float PCM
/// (or if CoreAudio refuses to create the IOProc), allowing `output.rs` to fall back
/// seamlessly to `cpal`.
pub fn open_hal_stream(
    device_id: u32,
    seat: Seat,
    engine_sr: u32,
    want_frames: Option<u32>,
    layout: OutputLayout,
    pairs: Option<Vec<usize>>,
) -> Result<(HalStream, HalOpenedInfo), String> {
    let asbd: AudioStreamBasicDescription = get_prop(
        device_id,
        K_AUDIO_DEVICE_PROPERTY_STREAM_FORMAT,
        K_AUDIO_DEVICE_PROPERTY_SCOPE_OUTPUT,
    )
    .ok_or_else(|| "failed to query kAudioDevicePropertyStreamFormat".to_string())?;

    if asbd.m_format_id != K_AUDIO_FORMAT_LINEAR_PCM
        || (asbd.m_format_flags & K_AUDIO_FORMAT_FLAG_IS_FLOAT) == 0
        || asbd.m_bits_per_channel != 32
        || asbd.m_frames_per_packet != 1
    {
        return Err(format!(
            "unsupported virtual format (id={:#x}, flags={:#x}, bits={}, fpp={})",
            asbd.m_format_id, asbd.m_format_flags, asbd.m_bits_per_channel, asbd.m_frames_per_packet
        ));
    }

    let interleaved = (asbd.m_format_flags & K_AUDIO_FORMAT_FLAG_IS_NON_INTERLEAVED) == 0;
    let mut elem = 1u32;
    for buf_ch in output_buffer_channels(device_id) {
        if let Some(el_asbd) = get_prop_elem::<AudioStreamBasicDescription>(
            device_id,
            K_AUDIO_DEVICE_PROPERTY_STREAM_FORMAT,
            K_AUDIO_DEVICE_PROPERTY_SCOPE_OUTPUT,
            elem,
        ) {
            let el_interleaved = (el_asbd.m_format_flags & K_AUDIO_FORMAT_FLAG_IS_NON_INTERLEAVED) == 0;
            if el_asbd.m_format_id != K_AUDIO_FORMAT_LINEAR_PCM
                || (el_asbd.m_format_flags & K_AUDIO_FORMAT_FLAG_IS_FLOAT) == 0
                || el_asbd.m_bits_per_channel != 32
                || el_asbd.m_frames_per_packet != 1
                || el_interleaved != interleaved
                || (el_asbd.m_sample_rate - asbd.m_sample_rate).abs() > 0.5
            {
                return Err(format!(
                    "heterogeneous output stream format on element {elem} (id={:#x}, flags={:#x}, bits={}, sr={})",
                    el_asbd.m_format_id, el_asbd.m_format_flags, el_asbd.m_bits_per_channel, el_asbd.m_sample_rate
                ));
            }
        }
        elem = elem.saturating_add(buf_ch.max(1) as u32);
    }
    let ch = output_channels(device_id)
        .filter(|&c| c > 0)
        .unwrap_or(asbd.m_channels_per_frame.min(u16::MAX as u32) as u16);
    if ch == 0 {
        return Err("device has 0 output channels".into());
    }

    let geom = device_geometry(device_id);
    let dev_rate = if asbd.m_sample_rate.is_finite() && asbd.m_sample_rate > 0.0 {
        asbd.m_sample_rate.round() as u32
    } else {
        geom.sample_rate
    };
    if dev_rate == 0 {
        return Err("device reported 0 Hz sample rate".into());
    }

    let mode = if let Some(pairs) = pairs {
        let fit = pairs.iter().take_while(|&&p| p + 2 <= ch as usize).count();
        if fit == 0 {
            return Err(format!("device has {ch} channels; deck pairs at {pairs:?} don't fit"));
        }
        let pairs = pairs[..fit].to_vec();
        let nd = pairs.len().min(crate::command::DECKS);
        let rs = (dev_rate != engine_sr).then(|| MultiResampler::new(engine_sr, dev_rate, 256, 2 * nd));
        HalMode::External {
            pairs,
            mix: vec![0.0; 2 * MAXF],
            st: (0..nd).map(|_| vec![0.0; 2 * MAXF]).collect(),
            quad: vec![0.0; 2 * nd * MAXF],
            rs,
        }
    } else {
        let plan = plan_layout(layout, ch as usize);
        if plan == (None, Some(0)) {
            let rs = (dev_rate != engine_sr).then(|| OutputResampler::new(engine_sr, dev_rate, 256));
            HalMode::Stereo {
                tmp: vec![0.0; 2 * MAXF],
                rs,
            }
        } else {
            let rs = (dev_rate != engine_sr).then(|| MultiResampler::new(engine_sr, dev_rate, 256, 4));
            HalMode::Split {
                plan,
                ph: vec![0.0; 2 * MAXF],
                ms: vec![0.0; 2 * MAXF],
                quad: vec![0.0; 4 * MAXF],
                rs,
            }
        }
    };

    if let Some(want) = want_frames {
        let clamped = if geom.max_buffer_frames >= geom.min_buffer_frames && geom.max_buffer_frames > 0 {
            want.clamp(geom.min_buffer_frames, geom.max_buffer_frames)
        } else {
            want
        };
        let _ = set_prop(
            device_id,
            K_AUDIO_DEVICE_PROPERTY_BUFFER_FRAME_SIZE,
            K_AUDIO_DEVICE_PROPERTY_SCOPE_OUTPUT,
            &clamped,
        );
    }
    let actual_frames: u32 = get_prop(
        device_id,
        K_AUDIO_DEVICE_PROPERTY_BUFFER_FRAME_SIZE,
        K_AUDIO_DEVICE_PROPERTY_SCOPE_OUTPUT,
    )
    .unwrap_or_else(|| want_frames.unwrap_or(512));

    let health = seat.shared.health.clone();
    let uid = device_uid(device_id).unwrap_or_else(|| format!("coreaudio-{device_id}"));
    let name = device_name(device_id).unwrap_or_else(|| uid.clone());

    let safe_cap = match &mode {
        HalMode::Stereo { .. } => 2 * MAXF,
        HalMode::Split { .. } => 4 * MAXF,
        HalMode::External { pairs, .. } => 2 * pairs.len().min(crate::command::DECKS) * MAXF,
    };
    let ctx = Box::into_raw(Box::new(HalContext {
        seat: seat.clone(),
        health,
        clk: CallbackClock::new(dev_rate),
        mode,
        interleaved,
        safe_buf: vec![FiniteF32::default(); safe_cap],
        nan_faults: AtomicU64::new(0),
    }));
    let listener_ctx = Arc::new(ListenerContext {
        seat,
        device_id,
        dev_rate,
        active: AtomicBool::new(true),
    });

    let mut io_proc_id: AudioDeviceIOProcID = ptr::null_mut();
    let status = unsafe { AudioDeviceCreateIOProcID(device_id, io_proc, ctx.cast::<c_void>(), &mut io_proc_id) };
    if status != 0 || io_proc_id.is_null() {
        unsafe {
            drop(Box::from_raw(ctx));
        }
        return Err(format!("AudioDeviceCreateIOProcID failed: {status}"));
    }

    let listener_token = NEXT_LISTENER_TOKEN.fetch_add(1, Ordering::Relaxed);
    listener_registry().lock().unwrap_or_else(|e| e.into_inner()).insert(listener_token, listener_ctx.clone());
    let token_ptr = listener_token as *mut c_void;

    let alive_addr = addr(K_AUDIO_DEVICE_PROPERTY_DEVICE_IS_ALIVE, K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL);
    let alive_listener = unsafe {
        AudioObjectAddPropertyListener(device_id, &alive_addr, property_listener, token_ptr) == 0
    };
    let rate_addr = addr(K_AUDIO_DEVICE_PROPERTY_NOMINAL_SAMPLE_RATE, K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL);
    let rate_listener = unsafe {
        AudioObjectAddPropertyListener(device_id, &rate_addr, property_listener, token_ptr) == 0
    };

    let stream = HalStream {
        device_id,
        io_proc_id,
        ctx,
        listener_token,
        listener_ctx,
        alive_listener,
        rate_listener,
    };

    let info = HalOpenedInfo {
        device_id,
        device_name: name,
        uid,
        buffer_frames: actual_frames,
        device_sample_rate: dev_rate,
        channels: ch,
        interleaved,
        safety_offset: geom.safety_offset,
        latency: geom.latency,
        is_usb: geom.is_usb(),
    };
    Ok((stream, info))
}

struct ProbeContext {
    called: AtomicBool,
}

extern "C" fn probe_io_proc(
    _in_device: AudioObjectID,
    _in_now: *const AudioTimeStamp,
    _in_input_data: *const AudioBufferList,
    _in_input_time: *const AudioTimeStamp,
    out_output_data: *mut AudioBufferList,
    _in_output_time: *const AudioTimeStamp,
    in_client_data: *mut c_void,
) -> OSStatus {
    if !out_output_data.is_null() {
        let bufs = unsafe { buffer_list_mut(out_output_data) };
        zero_abl(bufs);
    }
    if !in_client_data.is_null() {
        let ctx = unsafe { &*(in_client_data as *const ProbeContext) };
        ctx.called.store(true, Ordering::Release);
    }
    0
}

/// Probe whether a CoreAudio output device opens and fires its IOProc with silence,
/// without touching `cpal::default_host()`.
pub fn probe_device(uid: &str, _sr: u32, _want_frames: Option<u32>) -> bool {
    let Some(device_id) = find_device_id(Some(uid)) else { return false };
    let alive: Option<u32> = get_prop(
        device_id,
        K_AUDIO_DEVICE_PROPERTY_DEVICE_IS_ALIVE,
        K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
    );
    if alive != Some(1) {
        return false;
    }
    let ctx = Box::into_raw(Box::new(ProbeContext { called: AtomicBool::new(false) }));
    let mut io_proc_id: AudioDeviceIOProcID = ptr::null_mut();
    let status = unsafe { AudioDeviceCreateIOProcID(device_id, probe_io_proc, ctx.cast::<c_void>(), &mut io_proc_id) };
    if status != 0 || io_proc_id.is_null() {
        unsafe { drop(Box::from_raw(ctx)) };
        return false;
    }
    if unsafe { AudioDeviceStart(device_id, io_proc_id) } != 0 {
        let destroyed = unsafe { AudioDeviceDestroyIOProcID(device_id, io_proc_id) };
        if destroyed == 0 {
            unsafe { drop(Box::from_raw(ctx)) };
        }
        return false;
    }
    let t0 = std::time::Instant::now();
    let mut ok = false;
    while t0.elapsed() < std::time::Duration::from_millis(1000) {
        if unsafe { (*ctx).called.load(Ordering::Acquire) } {
            ok = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    unsafe {
        let _ = AudioDeviceStop(device_id, io_proc_id);
        let destroyed = AudioDeviceDestroyIOProcID(device_id, io_proc_id);
        if destroyed == 0 {
            drop(Box::from_raw(ctx));
        }
    }
    ok
}

#[cfg(test)]
mod listener_registry_tests {
    use super::*;

    #[test]
    fn removing_listener_token_invalidates_callback_without_uaf() {
        let token = NEXT_LISTENER_TOKEN.fetch_add(1, Ordering::Relaxed);
        let addr_obj = AudioObjectPropertyAddress {
            m_selector: K_AUDIO_DEVICE_PROPERTY_DEVICE_IS_ALIVE,
            m_scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
            m_element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
        };
        // Calling property_listener with an unknown/removed token is a safe no-op returning 0.
        assert_eq!(property_listener(0, 1, &addr_obj, token as *mut c_void), 0);
        assert!(listener_registry().lock().unwrap().get(&token).is_none());
    }
}
