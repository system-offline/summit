//! summit_perform: Python bindings for the Perform engine (see perform/DESIGN.md).

use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyBytes;

use perform_engine::{Engine as Core, OutputConfig};

/// The Perform engine: two decks, mixer, headphone output, DJControl MIX controller.
///
/// `Engine()` opens the default audio output and starts looking for a DJControl MIDI port.
/// `Engine(output="null")` runs without a sound card (tests, headless servers).
#[pyclass(module = "summit_perform", frozen)]
struct Engine {
    inner: Core,
}

#[pymethods]
impl Engine {
    #[new]
    #[pyo3(signature = (output=None, sample_rate=None, buffer_frames=None, midi=true))]
    fn new(
        py: Python<'_>,
        output: Option<&str>,
        sample_rate: Option<u32>,
        buffer_frames: Option<u32>,
        midi: bool,
    ) -> PyResult<Self> {
        let mut cfg = match output {
            None | Some("default") => OutputConfig::default(),
            Some("null") => OutputConfig::null(sample_rate.unwrap_or(48000)),
            Some(other) => return Err(PyValueError::new_err(format!("output must be None, 'default' or 'null', got {other:?}"))),
        };
        if let Some(b) = buffer_frames {
            cfg.buffer_frames = Some(b);
        }
        if sample_rate.is_some() {
            cfg.sample_rate = sample_rate;
        }
        cfg.midi_autoconnect = midi && cfg.midi_autoconnect;
        let inner = py.detach(move || Core::new(cfg)).map_err(PyRuntimeError::new_err)?;
        // The XDJ-AZ belongs to the Mac app's engine; the Python server never claims it.
        inner.set_xdjaz_enabled(false);
        Ok(Engine { inner })
    }

    /// Decode `path` into `deck` (0/1) on a worker thread; state shows "loading" then "ready".
    #[pyo3(signature = (deck, path, bpm=None))]
    fn load(&self, deck: u8, path: &str, bpm: Option<f64>) -> PyResult<()> {
        self.inner.load(deck, path, bpm).map_err(PyValueError::new_err)
    }

    /// Send one command as JSON, e.g. '{"type": "play", "deck": 0}'. Raises ValueError if invalid.
    fn command(&self, json: &str) -> PyResult<()> {
        self.inner.command_json(json).map_err(PyValueError::new_err)
    }

    /// Engine state as JSON (see DESIGN.md).
    fn state(&self, py: Python<'_>) -> String {
        py.detach(|| self.inner.state_json())
    }

    /// Waveform bytes: u32 LE bins/second, then (low, mid, high) u8 per bin.
    fn waveform<'py>(&self, py: Python<'py>, deck: u8) -> Bound<'py, PyBytes> {
        let b = py.detach(|| self.inner.waveform(deck).to_bytes());
        PyBytes::new(py, &b)
    }

    /// Names of the MIDI input ports.
    fn midi_ports(&self, py: Python<'_>) -> Vec<String> {
        py.detach(|| self.inner.midi_ports())
    }

    /// Connect to a MIDI port (None = first port containing "DJControl"). Returns True when
    /// connected now; either way the engine keeps reconnecting when the port (re)appears.
    #[pyo3(signature = (name=None))]
    fn connect_midi(&self, py: Python<'_>, name: Option<&str>) -> bool {
        let name = name.map(|s| s.to_string());
        py.detach(|| self.inner.connect_midi(name.as_deref()).is_ok())
    }

    /// Feed raw MIDI bytes as if they came from the controller (testing, other transports).
    fn midi_in(&self, data: &[u8]) {
        self.inner.midi_in(data)
    }

    #[getter]
    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }
}

#[pymodule]
fn summit_perform(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Engine>()?;
    m.add("WAVEFORM_BINS_PER_SECOND", perform_engine::track::WAVEFORM_BINS_PER_SECOND)?;
    Ok(())
}
