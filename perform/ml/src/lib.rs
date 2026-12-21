//! Summit's in-process ML: no Python at run time. See perform/ml/ML.md.
//!
//! - `dsp`: the models' front ends (CLAP log-mel, MusiCNN mel), ported bit-for-bit from the Python pipeline
//! - `models`: ONNX Runtime sessions (lazy) for CLAP audio, CLAP text and Discogs-EffNet
//! - `beat_this`: the neural coarse beat tracker (Beat This! small0): resampler, log-mel, chunking, peak picking
//! - `allin1`: the music structure model (All-In-One): stem spectrograms, the model, the reference decoding
//! - `embed`, `text`: track and text embeddings
//! - `index`: vibe search, similar, suggest, Discover
//! - `layout`: placing new tracks on the existing map
//! - `service`, `api`: the job-queue analyzer and the `ml.*` methods

pub mod allin1;
pub mod qos; // [perflib]
pub mod api;
pub mod beat_this;
pub mod dsp;
pub mod embed;
pub mod index;
pub mod layout;
pub mod models;
pub mod service;
pub mod text;

pub use service::{queue_missing, register, service};
