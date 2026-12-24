//! Sound audit, the paths the offline script does not render (fidelity/sound_audit.py runs this and reads
//! the `AUDIT` lines): the headphone cue, six decks at once, the recorder's files, and what happens to a
//! 44.1 kHz file when the engine started at 48 kHz and the device (a DDJ-FLX10) runs at 44.1 kHz.
//!
//!   cargo run --profile fasttest -p perform_engine --example audit_extras -- SCRATCH_DIR
//!
//! Offline only: no audio device. Writes its recordings under SCRATCH_DIR.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, Weak};

use perform_engine::core::{Core, CoreHandle, Msg};
use perform_engine::record::{Format, RecordOptions, Recorder, Source};
use perform_engine::{Command, HeadphoneMode, Track};

const SR: u32 = 48000;

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}
fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&v| v as f64 * v as f64).sum::<f64>() / x.len().max(1) as f64).sqrt()
}
fn noise(secs: f64, amp: f32, seed: u32, sr: u32) -> Vec<f32> {
    let mut s = seed.wrapping_mul(747796405).wrapping_add(2891336453);
    (0..2 * (secs * sr as f64) as usize)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            amp * ((s >> 8) as f32 / (1u32 << 23) as f32 - 1.0)
        })
        .collect()
}
fn tone(hz: f64, secs: f64, amp: f64, sr: u32) -> Vec<f32> {
    (0..(secs * sr as f64) as usize).flat_map(|i| [(amp * (std::f64::consts::TAU * hz * i as f64 / sr as f64).sin()) as f32; 2]).collect()
}
/// Level of the `hz` sine in `x` (mono, least squares) and of everything else, both linear RMS.
fn fit(x: &[f32], hz: f64, sr: u32) -> (f64, f64) {
    let w = std::f64::consts::TAU * hz / sr as f64;
    let (mut a, mut b) = (0.0, 0.0);
    for (i, &v) in x.iter().enumerate() {
        a += v as f64 * (w * i as f64).sin();
        b += v as f64 * (w * i as f64).cos();
    }
    let n = x.len() as f64;
    let (a, b) = (2.0 * a / n, 2.0 * b / n);
    let rest = (x.iter().enumerate().map(|(i, &v)| (v as f64 - a * (w * i as f64).sin() - b * (w * i as f64).cos()).powi(2)).sum::<f64>() / n).sqrt();
    (((a * a + b * b) / 2.0).sqrt(), rest)
}
fn left(x: &[f32]) -> Vec<f32> {
    x.chunks_exact(2).map(|f| f[0]).collect()
}

fn rig(limiter: bool) -> (Core, CoreHandle) {
    let (mut core, mut h) = Core::new(SR);
    core.set_measure(false);
    core.set_output_limiter(limiter);
    for c in [Command::MasterVolume { value: 1.0 }, Command::HeadphoneVolume { value: 1.0 }, Command::CueMix { value: 1.0 }, Command::Crossfader { value: 0.5 }] {
        h.command(c).unwrap();
    }
    (core, h)
}
fn load(h: &mut CoreHandle, deck: u8, x: Vec<f32>) {
    h.send(Msg::Load { deck, track: Arc::new(Track::from_samples(x, SR, None)), gen: deck as u64 + 1 }).unwrap();
}
/// Largest difference between `y` and `x` at the lag (0..max frames) where they match best, and that lag.
fn against(x: &[f32], y: &[f32], max: usize) -> (f32, usize) {
    let n = (x.len().min(y.len()) / 2).saturating_sub(max + 4800) * 2;
    (0..=max)
        .map(|lag| ((0..n).step_by(7).map(|i| (y[i + 2 * lag + 9600] - x[i + 9600]).abs()).fold(0f32, f32::max), lag))
        .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap())
        .unwrap()
}

fn cue() {
    for limiter in [false, true] {
        let (mut core, mut h) = rig(limiter);
        let (a, b) = (noise(6.0, 0.25, 1, SR), noise(6.0, 0.25, 2, SR));
        load(&mut h, 0, a.clone());
        load(&mut h, 1, b.clone());
        let mut warm = vec![0f32; 512];
        core.render(&mut warm);
        // Deck 2 plays to the room; deck 1 is cued in the headphones only (fader down, PFL on).
        for c in [Command::Volume { deck: 0, value: 0.0 }, Command::Pfl { deck: 0, on: true }, Command::CueMix { value: 0.0 }, Command::HeadphoneMode { mode: HeadphoneMode::Blend }] {
            h.command(c).unwrap();
        }
        let mut settle = vec![0f32; 2 * 4800];
        core.render(&mut settle);
        h.command(Command::Play { deck: 0 }).unwrap();
        h.command(Command::Play { deck: 1 }).unwrap();
        let n = 4 * SR as usize;
        let (mut phones, mut master) = (vec![0f32; 2 * n], vec![0f32; 2 * n]);
        for (p, m) in phones.chunks_mut(512).zip(master.chunks_mut(512)) {
            core.render_split(p, m);
        }
        let (dc, lc) = against(&a, &phones, 200);
        let (dm, lm) = against(&b, &master, 200);
        println!(
            "AUDIT extras.cue.limiter_{} cue_max_diff={:e} cue_bit_exact={} cue_delay_frames={} master_max_diff={:e} master_delay_frames={} cue_and_master_aligned={}",
            if limiter { "on" } else { "off" }, dc, dc == 0.0, lc, dm, lm, lc == lm
        );
    }
    // A loud cue (12 dB over) through the cue's own limiter: the peak that reaches the ears.
    let (mut core, mut h) = rig(true);
    load(&mut h, 0, tone(50.0, 12.0, 2.0, SR));
    let mut warm = vec![0f32; 512];
    core.render(&mut warm);
    for c in [Command::Volume { deck: 0, value: 0.0 }, Command::Pfl { deck: 0, on: true }, Command::CueMix { value: 0.0 }, Command::Play { deck: 0 }] {
        h.command(c).unwrap();
    }
    // (Measured once the limiter has settled, as fidelity/sound_audit.py does on the master.)
    let n = 9 * SR as usize;
    let (mut phones, mut master) = (vec![0f32; 2 * n], vec![0f32; 2 * n]);
    for (p, m) in phones.chunks_mut(512).zip(master.chunks_mut(512)) {
        core.render_split(p, m);
    }
    let master = &master[2 * 6 * SR as usize..];
    let l = left(&phones[2 * 6 * SR as usize..]);
    let (own, rest) = fit(&l, 50.0, SR);
    println!("AUDIT extras.cue.loud_50Hz_+6dB peak_db={:.2} thd_plus_noise_db={:.1} master_leak_db={:.1}", db(l.iter().fold(0f32, |m, v| m.max(v.abs())) as f64), db(rest / own), db(rms(master)));
}

fn six_decks() {
    for limiter in [false, true] {
        let (mut core, mut h) = rig(limiter);
        let srcs: Vec<Vec<f32>> = (0..6).map(|d| noise(6.0, 0.04, 10 + d, SR)).collect();
        for (d, s) in srcs.iter().enumerate() {
            load(&mut h, d as u8, s.clone());
        }
        let mut warm = vec![0f32; 2 * 4800];
        core.render(&mut warm);
        for d in 0..6 {
            h.command(Command::Play { deck: d }).unwrap();
        }
        let n = 4 * SR as usize;
        let mut out = vec![0f32; 2 * n];
        let t0 = std::time::Instant::now();
        for ch in out.chunks_mut(512) {
            core.render(ch);
        }
        let cpu = t0.elapsed().as_secs_f64() / 4.0;
        let sum: Vec<f32> = (0..srcs[0].len()).map(|i| srcs.iter().map(|s| s[i]).sum()).collect();
        let (d, lag) = against(&sum, &out, 200);
        println!(
            "AUDIT extras.six_decks.limiter_{} max_diff_db={:.1} delay_frames={} sum_peak_db={:.1} cpu_pct_of_a_core={:.2}",
            if limiter { "on" } else { "off" }, db(d as f64), lag, db(sum.iter().fold(0f32, |m, v| m.max(v.abs())) as f64), 100.0 * cpu
        );
    }
}

/// Interleaved stereo samples of a WAV the recorder wrote (float, 24- or 16-bit).
fn read_wav(p: &Path) -> Vec<f32> {
    let b = std::fs::read(p).expect("read wav");
    let mut at = 12;
    let (mut fmt, mut bits) = (1u16, 16u16);
    while at + 8 <= b.len() {
        let len = u32::from_le_bytes(b[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &b[at + 8..(at + 8 + len).min(b.len())];
        match &b[at..at + 4] {
            b"fmt " => {
                fmt = u16::from_le_bytes([body[0], body[1]]);
                bits = u16::from_le_bytes([body[14], body[15]]);
            }
            b"data" => {
                let body = if len == 0 || len > b.len() { &b[at + 8..] } else { body };
                return match (fmt, bits) {
                    (3, 32) => body.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect(),
                    (_, 24) => body.chunks_exact(3).map(|c| (i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8) as f32 / 8_388_607.0).collect(),
                    _ => body.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32767.0).collect(),
                };
            }
            _ => {}
        }
        at += 8 + len + (len & 1);
    }
    Vec::new()
}

fn record(dir: &Path) {
    for (name, format) in [("f32", Format::WavF32), ("24bit", Format::Wav24), ("16bit", Format::Wav16)] {
        let (mut core, mut h) = rig(false);
        // A 1 kHz tone at -20 dBFS with a second one at -80 dBFS (3 kHz): what the format keeps of the quiet one.
        let x: Vec<f32> = tone(1000.0, 8.0, 0.1, SR).iter().zip(tone(3000.0, 8.0, 0.0001, SR)).map(|(a, b)| a + b).collect();
        load(&mut h, 0, x);
        let mut warm = vec![0f32; 512];
        core.render(&mut warm);
        let opts = RecordOptions { dir: dir.join("rec"), name: Some(format!("audit {name}")), format, cue: false, source: Source::Master };
        let rec = match Recorder::start(h.rec.clone(), Weak::new(), Arc::new(Mutex::new(HashMap::new())), opts) {
            Ok(r) => r,
            Err(e) => {
                println!("AUDIT extras.record.{name} error=1 # {e}");
                continue;
            }
        };
        h.command(Command::Play { deck: 0 }).unwrap();
        let mut master = Vec::new();
        // In step with the writer's thread: 10 ms of sound, then a breath.
        for _ in 0..500 {
            let mut blk = vec![0f32; 2 * 480];
            core.render(&mut blk);
            master.extend_from_slice(&blk);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        let info = match rec.stop() {
            Ok(i) => i,
            Err(e) => {
                println!("AUDIT extras.record.{name} error=1 # {e}");
                continue;
            }
        };
        let y = read_wav(Path::new(&info.path));
        if y.len() < 2 * SR as usize {
            println!("AUDIT extras.record.{name} error=1 # short file: {} samples", y.len());
            continue;
        }
        // The recording starts somewhere in the render: line it up on the master.
        let probe = &y[9600..9600 + 4096];
        let at = (0..master.len() - y.len().min(master.len()) + 9600).step_by(2).min_by(|&i, &j| {
            let e = |k: usize| probe.iter().zip(&master[k..]).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
            e(i).partial_cmp(&e(j)).unwrap()
        }).unwrap_or(0);
        let n = (y.len() - 9600).min(master.len() - at) - 9600;
        let err: Vec<f32> = (0..n).map(|i| y[9600 + i] - master[at + i]).collect();
        let l = left(&y[9600..9600 + n]);
        let (quiet, _) = fit(&l, 3000.0, SR);
        let (h9, _) = fit(&l, 9000.0, SR);
        println!(
            "AUDIT extras.record.{name} max_diff_db={:.1} error_rms_dbfs={:.1} quiet_tone_level_error_db={:.2} third_harmonic_of_quiet_tone_dbfs={:.1} lost_frames={}",
            db(err.iter().fold(0f32, |m, v| m.max(v.abs())) as f64), db(rms(&err)), db(quiet / (0.0001 / 2f64.sqrt())), db(h9), info.overflow_frames
        );
    }
}

fn rates() {
    use perform_engine::output::{engine_rate, OutputResampler};
    println!("AUDIT extras.rates.engine_rate_for_device at_44100={} at_48000={} at_96000={}", engine_rate(44100), engine_rate(48000), engine_rate(96000));
    for hz in [997.0, 15000.0, 19000.0, 20500.0] {
        let x = tone(hz, 6.0, 0.5, 44100);
        // Loaded into a 48 kHz engine (once), then played to a 44.1 kHz device (twice).
        let once = perform_engine::track::resample(x.clone(), 44100, 48000).expect("resample");
        let mut rs = OutputResampler::new(48000, 44100, 256);
        let mut pos = 0usize;
        let mut twice = vec![0f32; 2 * 5 * 44100];
        for blk in twice.chunks_mut(2 * 256) {
            rs.fill(blk, |buf| {
                for v in buf.iter_mut() {
                    *v = once.get(pos).copied().unwrap_or(0.0);
                    pos += 1;
                }
            });
        }
        let (a1, r1) = fit(&left(&once[48000..2 * 4 * 48000]), hz, 48000);
        let (a2, r2) = fit(&left(&twice[44100..2 * 4 * 44100]), hz, 44100);
        let want = 0.5 / 2f64.sqrt();
        println!(
            "AUDIT extras.rates.tone_{} once_level_db={:.3} once_rest_db={:.1} twice_level_db={:.3} twice_rest_db={:.1}",
            hz as u32, db(a1 / want), db(r1 / a1), db(a2 / want), db(r2 / a2)
        );
    }
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| std::env::temp_dir().join("summit-audit-extras").display().to_string());
    cue();
    six_decks();
    record(Path::new(&dir));
    rates();
}
