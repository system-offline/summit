//! Summit: Perform — the real-time two-deck DJ engine shared by the Mac (PyO3) and Android (JNI)
//! apps. See perform/DESIGN.md for the contract.

pub mod buffer; // [r35]
pub mod command;
pub mod controller;
pub mod controller_sim;
pub mod core;
mod core_gains;
pub mod deck;
pub mod djfilter;
pub mod domain;
pub mod dsp;
pub mod dsp_safety;
pub mod engine;
pub mod fx; // [fx] beat FX, stem FX, colour FX
pub mod fidelity; // [fidelity] the fidelity ledger (what costs quality now)
pub mod heard;
pub mod limiter;
pub mod meter; // [fidelity] real-time true-peak / LUFS meters
pub mod grid; // [sync] static/dynamic beat grids
pub mod health; // [rec] Recording & Reliability
pub mod record; // [rec]
pub mod resident;
pub mod interp;
pub mod phases; // [perf] the key shift's reader
pub mod midi;
pub mod output;
#[cfg(target_os = "macos")]
mod output_coreaudio;
pub mod peakshave; // [sound] takes back the peaks key lock grows (not in the deck yet)
pub mod punch; // [sound] key lock for drums (offline form)
pub mod output_fake; // [sw-bugs] fake output devices for tests
pub mod output_sink;
pub mod sampler; // [sampler]
pub mod script;
pub mod seqlock; // [perf] lock-free state publication for UI reads
pub mod simd; // [perf] four floats at a time for the render loop
pub mod frame_pub; // [zerocopy] the audio thread publishes the resolved frame for in-place UI reads
#[cfg(all(feature = "midi", not(target_os = "android")))]
pub(crate) mod midi_io;
pub mod state;
pub mod stems;
pub mod track;
pub mod wake;
pub mod xdjaz_hold;
pub mod xdjaz_map;
pub mod xdjaz_spec;
pub mod xdjaz_surface;
#[cfg(all(feature = "xdjaz", not(target_os = "android")))]
pub mod xdjaz;

pub use command::{AutoCueMode, Command, CrossfaderCurve, EqBand, FaderCurve, HeadphoneMode, HotcueAction, JogMode, VinylMethod, XfSide};
pub use engine::{Engine, SampleMeta, SampleSpec, OutputConfig, OutputDevice, Waveform};
pub use output::OutputTestEvent;
pub use state::State;
pub use track::Track;
pub use grid::{Grid, GridMode, GridSet};
pub use output::{known_controller, list_devices, DeviceEntry, OutputLayout, OutputPick, Route};
pub use xdjaz_map::{AzState, CtlEvent, TrackInfo};
#[cfg(all(feature = "xdjaz", not(target_os = "android")))]
pub use perform_xdjaz;
#[cfg(all(feature = "midi", not(target_os = "android")))]
pub use midi_io::{ensure_coremidi_runloop, midi_listeners_ok, setup_gen};
#[cfg(all(feature = "xdjaz", not(target_os = "android")))]
pub use xdjaz::MidiInlet;
