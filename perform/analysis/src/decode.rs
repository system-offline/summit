//! Whole-file decode through Summit's one decoder (`summit_codec`: the engine's too), so grids
//! and cues line up with playback sample for sample. Files are opened read-only and only read.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use crate::{AnalysisError, Pcm};

/// Decode `path` to interleaved f32 at the file's own rate, keeping mono as mono (loudness counts
/// channels) and anything wider as its first two channels.
pub fn decode_file(path: &Path, cancel: Option<&AtomicBool>) -> Result<Pcm, AnalysisError> {
    let opts = summit_codec::DecodeOptions { cancel, ..Default::default() };
    match summit_codec::decode(path, &opts) {
        Ok(p) => Ok(Pcm { sample_rate: p.sample_rate, channels: p.channels, samples: p.samples }),
        Err(summit_codec::DecodeError::Cancelled) => Err(AnalysisError::Cancelled),
        Err(summit_codec::DecodeError::Io(m)) => Err(AnalysisError::Io(m)),
        Err(e) => Err(AnalysisError::Decode(e.to_string())),
    }
}
