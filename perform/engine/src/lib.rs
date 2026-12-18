//! Summit: Perform — the real-time two-deck DJ engine shared by the Mac (PyO3) and Android (JNI)
//! apps. See perform/DESIGN.md for the contract.

pub mod command;
pub mod core;
pub mod deck;
pub mod dsp;
pub mod engine;
pub mod interp;
pub mod midi;
pub mod output;
pub mod script;
#[cfg(all(feature = "midi", not(target_os = "android")))]
pub(crate) mod midi_io;
pub mod state;
pub mod track;
pub mod xdjaz_map;
#[cfg(all(feature = "xdjaz", target_os = "macos"))]
pub(crate) mod xdjaz;

pub use command::{Command, EqBand, HeadphoneMode, HotcueAction, JogMode, VinylMethod};
pub use engine::{Engine, OutputConfig, OutputDevice, Waveform};
pub use output::OutputTestEvent;
pub use state::State;
pub use track::Track;
pub use output::Route;
pub use xdjaz_map::{AzState, CtlEvent, TrackInfo};
