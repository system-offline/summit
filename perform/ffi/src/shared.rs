//! [zerocopy] The shared frame region: the audio thread writes the resolved per-frame state
//! (`PEFrame`) and the FX panel state (`PEFxFrame`) into one seqlock-guarded block after every
//! buffer; the UI reads the fields it draws in place (`pe_shared`, header `pe_seq_begin` /
//! `pe_seq_valid`), with no call into the engine and no JSON.
//!
//! Layout (C, `PEShared`): `uint64_t seq` (odd while a write is in progress, +2 per publish), then
//! `PESharedData`. Memory order (arm64): writer `seq=odd (relaxed); fence(release); data;
//! seq=even (release)`; reader `s=seq (acquire); read fields; fence(acquire); seq==s (relaxed)`.
use std::sync::Arc;

use perform_engine::fx::{FxSnap, FX_UNITS};
use perform_engine::seqlock::SeqLock;
use perform_engine::state::Frame;

use crate::{to_frame, PEFrame, PE_DECKS};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PEFxUnit {
    /// `pe_fx_kind_name(kind)`.
    pub kind: u8,
    /// 0..PE_DECKS-1 = deck, PE_FX_MASTER = master.
    pub channel: u8,
    /// Stem part bits (1 vocals, 2 drums, 4 bass, 8 inst; 0 = whole channel).
    pub part: u8,
    pub on: bool,
    pub active: bool,
    pub needs_stems: bool,
    pub locked: bool,
    /// Ranges it works on: 1 low, 2 mid, 4 high.
    pub bands: u8,
    pub beats: f64,
    pub ms: f64,
    pub depth: f64,
    pub bpm: f64,
    pub time_ms: f64,
    /// The effect's second knob.
    pub param: f64,
}

pub const PE_FX_UNITS: usize = FX_UNITS;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PEFxFrame {
    pub units: [PEFxUnit; PE_FX_UNITS],
    /// `pe_fx_colour_name(colour_kind)`.
    pub colour_kind: u8,
    pub colour_active: [bool; PE_DECKS],
    pub quantize: bool,
    pub _pad: [u8; 6],
    pub colour_value: [f64; PE_DECKS],
    /// PARAMETER of the colour type chosen, and the tapped tempo (0 = the tracks').
    pub colour_param: f64,
    pub tempo: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PESharedData {
    pub frame: PEFrame,
    pub fx: PEFxFrame,
    /// [akdecks] The Controllers change counter: moves when the controller state, monitor, map or port list may
    /// have changed (read it, and call `state` / `monitor` only when it moved).
    pub ctl_gen: u64,
}

/// The region: `SeqLock` is `repr(C)` (`seq` then two slots of the value), mapped by `PEShared` in the header.
pub type Region = SeqLock<PESharedData>;

fn fx_unit(u: &FxSnap) -> PEFxUnit {
    PEFxUnit {
        kind: u.kind.index() as u8,
        channel: u.channel,
        part: u.part,
        on: u.on,
        active: u.active,
        needs_stems: u.needs_stems,
        locked: u.locked,
        bands: u.bands,
        beats: u.beats,
        ms: u.ms,
        depth: u.depth,
        bpm: u.bpm,
        time_ms: u.time_ms,
        param: u.param,
    }
}

/// Everything the region holds, from one resolved frame. Allocation-free (runs on the audio thread).
#[inline]
pub fn to_shared(f: &Frame, ctl_gen: u64) -> PESharedData {
    let s = &f.snap;
    PESharedData {
        frame: to_frame(f),
        fx: PEFxFrame {
            units: std::array::from_fn(|i| fx_unit(&s.fx[i])),
            colour_kind: s.colour.kind.index() as u8,
            colour_active: s.colour.active,
            quantize: s.fx[0].quantize,
            _pad: [0; 6],
            colour_value: s.colour.value,
            colour_param: s.colour.param,
            tempo: s.fx[0].tempo,
        },
        ctl_gen,
    }
}

/// A region seeded with the engine's current frame, and its audio-thread publisher installed.
pub fn install(e: &perform_engine::Engine) -> Arc<Region> {
    let g = e.controller_gen();
    let r = Arc::new(Region::new(to_shared(&e.frame(), g.load(std::sync::atomic::Ordering::Acquire))));
    let w = r.clone();
    // single writer: only the audio thread calls the hook
    e.set_frame_hook(Box::new(move |f: &Frame| w.write(to_shared(f, g.load(std::sync::atomic::Ordering::Acquire)))));
    r
}

/// FX kind names by `PEFxUnit.kind` / colour names by `PEFxFrame.colour_kind` (static, NUL-terminated).
pub fn fx_kind_name(i: usize) -> Option<&'static std::ffi::CStr> {
    use perform_engine::fx::FxKind;
    FxKind::ALL.get(i).map(|k| leak_name(k.name()))
}

pub fn colour_name(i: usize) -> Option<&'static std::ffi::CStr> {
    use perform_engine::fx::ColourKind;
    ColourKind::ALL.get(i).map(|k| leak_name(k.name()))
}

fn leak_name(n: &'static str) -> &'static std::ffi::CStr {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static NAMES: Mutex<Option<HashMap<&'static str, &'static std::ffi::CStr>>> = Mutex::new(None);
    let mut g = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(HashMap::new)
        .entry(n)
        .or_insert_with(|| Box::leak(std::ffi::CString::new(n).unwrap_or_default().into_boxed_c_str()))
}
