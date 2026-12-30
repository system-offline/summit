//! Real-time DSP safety & regression gates (deterministic, silent, offline).

mod common;

use std::sync::atomic::{AtomicU64, Ordering};

use common::{core, left, load, max_delta, rms, secs, sine, snap, unity_mixer, SR};
use perform_engine::command::{Command, JogMode};
use perform_engine::djfilter::{DjFilter, Shape};
use perform_engine::dsp::{soft_clip, EQ_BLOCK};
use perform_engine::dsp_safety::{FiniteF32, StretchHysteresis};
use perform_engine::fx::{Clock, FxKind, FxUnit};
use perform_engine::interp::{self, SincTable, MAX_TAPS};
use perform_engine::output_sink::{sanitize_slice, write_interleaved_multi, write_non_interleaved, BufDesc};

fn render_blocks(c: &mut perform_engine::core::Core, block: usize, total_frames: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; 2 * total_frames];
    for chunk in out.chunks_mut(2 * block) {
        c.render(chunk);
    }
    out
}

#[test]
fn gain_ramps_have_no_block_size_clicks() {
    for &block in &[64usize, 128, 256, 512, 1024] {
        // Channel fader 1.0 -> 0.0 on a constant 0.25 DC signal.
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, vec![0.25f32; 2 * secs(2.0)], Some(120.0));
        h.command(Command::Volume { deck: 0, value: 1.0 }).unwrap();
        h.command(Command::Play { deck: 0 }).unwrap();
        let _ = render_blocks(&mut c, block, secs(0.2));

        h.command(Command::Volume { deck: 0, value: 0.0 }).unwrap();
        let out = render_blocks(&mut c, block, secs(0.15));
        let d = max_delta(&left(&out));
        assert!(
            d < 1e-3,
            "volume ramp block={block}: max step {d} >= -60 dBFS (0.001)"
        );

        // Crossfader 0.5 -> 1.0 (deck 0 on side A fades 1.0 -> 0.0).
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, vec![0.25f32; 2 * secs(2.0)], Some(120.0));
        h.command(Command::Volume { deck: 0, value: 1.0 }).unwrap();
        h.command(Command::Play { deck: 0 }).unwrap();
        let _ = render_blocks(&mut c, block, secs(0.2));

        h.command(Command::Crossfader { value: 1.0 }).unwrap();
        let out = render_blocks(&mut c, block, secs(0.15));
        let d = max_delta(&left(&out));
        assert!(
            d < 1e-3,
            "crossfader ramp block={block}: max step {d} >= -60 dBFS (0.001)"
        );
    }
}

#[test]
fn djfilter_drive_has_no_comb_notch() {
    let freqs = [100.0f32, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 12000.0];
    let sr = SR as f32;
    let settle_blocks = 300;
    let meas_blocks = 40;

    for &f in &freqs {
        let measure = |drive: f64| {
            let mut flt = DjFilter::new(sr);
            flt.set_knob(0.45); // lightly engaged low-pass so Drive is active
            flt.set_shape(Shape { resonance: 0.0, width: 1.0, drive });
            let mut phase = 0.0f32;
            let inc = 2.0 * std::f32::consts::PI * f / sr;
            let mut buf = [0.0f32; 2 * EQ_BLOCK];
            for _ in 0..settle_blocks {
                for i in 0..EQ_BLOCK {
                    let s = 0.1 * phase.sin();
                    buf[2 * i] = s;
                    buf[2 * i + 1] = s;
                    phase += inc;
                }
                flt.process(&mut buf);
            }
            let mut collected = Vec::with_capacity(meas_blocks * EQ_BLOCK);
            for _ in 0..meas_blocks {
                for i in 0..EQ_BLOCK {
                    let s = 0.1 * phase.sin();
                    buf[2 * i] = s;
                    buf[2 * i + 1] = s;
                    phase += inc;
                }
                flt.process(&mut buf);
                for i in 0..EQ_BLOCK {
                    collected.push(buf[2 * i]);
                }
            }
            rms(&collected)
        };

        let dry = measure(0.0);
        let mixed = measure(0.025); // mix = 0.5 (worst-case old parallel dry/wet comb notch)
        let db = 20.0 * (mixed / dry.max(1e-9)).log10();
        assert!(
            db.abs() < 1.0,
            "DjFilter drive comb notch at {f} Hz: {db:.2} dB (dry={dry:.5}, mixed={mixed:.5})"
        );
    }
}

#[test]
fn fx_unit_split_ramp_has_no_comb_notch() {
    let freqs = [100.0f32, 220.0, 290.0, 500.0, 1000.0, 2800.0, 6000.0];
    let sr = SR as f32;
    let block = 64usize;

    for &f in &freqs {
        let mut unit = FxUnit::new(0, SR);
        unit.set_kind(FxKind::Echo);
        unit.set_depth(0.0); // unity dry pass-through
        unit.set_on(true);
        unit.set_bands(7);
        let clock = Clock::free(SR as f64);

        let mut phase = 0.0f32;
        let inc = 2.0 * std::f32::consts::PI * f / sr;
        let mut buf = vec![0.0f32; 2 * block];
        let amp = 0.5f32;
        let ref_rms = amp * std::f32::consts::FRAC_1_SQRT_2;

        // Warm up unit with split inactive.
        for _ in 0..40 {
            for i in 0..block {
                let s = amp * phase.sin();
                buf[2 * i] = s;
                buf[2 * i + 1] = s;
                phase += inc;
            }
            unit.process(&mut buf, block, clock);
        }

        // Trigger split ramp 0 -> 1 across 10 ms.
        unit.set_bands(1);
        let mut min_rms = f32::MAX;
        let mut win = Vec::with_capacity(256);
        for _ in 0..30 {
            for i in 0..block {
                let s = amp * phase.sin();
                buf[2 * i] = s;
                buf[2 * i + 1] = s;
                phase += inc;
            }
            unit.process(&mut buf, block, clock);
            for i in 0..block {
                win.push(buf[2 * i]);
                if win.len() == 256 {
                    min_rms = min_rms.min(rms(&win));
                    win.clear();
                }
            }
        }
        let dip_db = 20.0 * (min_rms / ref_rms).log10();
        assert!(
            dip_db > -1.0,
            "FxUnit split ramp comb notch at {f} Hz: {dip_db:.2} dB (min_rms={min_rms:.5}, ref={ref_rms:.5})"
        );
    }
}

#[test]
fn non_finite_samples_are_sanitized_at_output_sink() {
    assert_eq!(soft_clip(f32::NAN), 0.0);
    assert_eq!(soft_clip(f32::INFINITY), 0.0);
    assert_eq!(soft_clip(f32::NEG_INFINITY), 0.0);

    let faults = AtomicU64::new(0);
    let raw = [0.5f32, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -2.5, 2.5];
    let mut safe = [FiniteF32::default(); 6];
    sanitize_slice(&raw, &mut safe, &faults);

    assert_eq!(faults.load(Ordering::Relaxed), 3);
    for s in &safe {
        assert!(s.get().is_finite() && (-1.0..=1.0).contains(&s.get()));
    }
    assert_eq!(safe[0].get(), 0.5);
    assert_eq!(safe[1].get(), 0.0);
    assert_eq!(safe[2].get(), 0.0);
    assert_eq!(safe[3].get(), 0.0);
    assert_eq!(safe[4].get(), -1.0);
    assert_eq!(safe[5].get(), 1.0);

    let mut b0 = [9.0f32; 6];
    let mut b1 = [9.0f32; 6];
    let map = [Some(0), Some(1)];
    {
        let mut descs = [BufDesc::new(2, &mut b0), BufDesc::new(2, &mut b1)];
        write_interleaved_multi(&mut descs, &safe, 2, 3, 0, &map);
    }
    assert!(b0.iter().all(|v| v.is_finite() && (-1.0..=1.0).contains(v)));
    assert!(b1.iter().all(|&v| v == 0.0));

    let mut p0 = [9.0f32; 3];
    let mut p1 = [9.0f32; 3];
    let mut p2 = [9.0f32; 3];
    {
        let mut descs = [BufDesc::new(1, &mut p0), BufDesc::new(1, &mut p1), BufDesc::new(1, &mut p2)];
        write_non_interleaved(&mut descs, &safe, 2, 3, 0, &map);
    }
    assert!(p0.iter().all(|v| v.is_finite() && (-1.0..=1.0).contains(v)));
    assert!(p1.iter().all(|v| v.is_finite() && (-1.0..=1.0).contains(v)));
    assert!(p2.iter().all(|&v| v == 0.0));
}

#[test]
fn multi_buffer_interleaved_output_sink_writes_all_buffers_and_zeroes_unmapped() {
    let faults = AtomicU64::new(0);
    // 2 frames of 4 channels: frame 0 = [0.1, 0.2, 0.3, 0.4], frame 1 = [0.5, 0.6, 0.7, 0.8]
    let raw = [0.1f32, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8];
    let mut safe = [FiniteF32::default(); 8];
    sanitize_slice(&raw, &mut safe, &faults);
    assert_eq!(faults.load(Ordering::Relaxed), 0);

    let mut b0 = [9.0f32; 4]; // global ch 0..2
    let mut b1 = [9.0f32; 4]; // global ch 2..4
    let mut b2 = [9.0f32; 4]; // global ch 4..6 (unmapped)
    let map = [Some(0), Some(1), Some(2), Some(3)];
    {
        let mut descs = [
            BufDesc::new(2, &mut b0),
            BufDesc::new(2, &mut b1),
            BufDesc::new(2, &mut b2),
        ];
        write_interleaved_multi(&mut descs, &safe, 4, 2, 0, &map);
    }

    assert_eq!(b0, [0.1, 0.2, 0.5, 0.6]);
    assert_eq!(b1, [0.3, 0.4, 0.7, 0.8]);
    assert_eq!(b2, [0.0, 0.0, 0.0, 0.0]);
}

#[test]
fn mono_fold_from_4ch_split_bus_averages_both_channels() {
    let faults = AtomicU64::new(0);
    // 2 frames of 4 channels: pair A = (0.2, 0.6) and (0.4, 0.8); pair B = (0.1, 0.9) and (0.3, 0.7).
    let raw = [0.2f32, 0.6, 0.1, 0.9, 0.4, 0.8, 0.3, 0.7];
    let mut safe = [FiniteF32::default(); 8];
    sanitize_slice(&raw, &mut safe, &faults);

    let mut mono_a = [0.0f32; 2];
    let mut descs = [BufDesc::new(1, &mut mono_a)];
    write_interleaved_multi(&mut descs, &safe, 4, 2, 0, &[Some(0), Some(1), None, None]);
    assert!((mono_a[0] - 0.4).abs() < 1e-6 && (mono_a[1] - 0.6).abs() < 1e-6, "got {mono_a:?}");

    let mut mono_b = [0.0f32; 2];
    let mut descs = [BufDesc::new(1, &mut mono_b)];
    write_non_interleaved(&mut descs, &safe, 4, 2, 0, &[None, None, Some(0), Some(1)]);
    assert!((mono_b[0] - 0.5).abs() < 1e-6 && (mono_b[1] - 0.5).abs() < 1e-6, "got {mono_b:?}");
}

#[test]
fn interp_crossfade_across_fast_band_is_smooth() {
    let table = SincTable::get();
    let frames = 20_000usize;
    let sig = sine(1000.0, frames as f64 / SR as f64, 0.8);
    let mut w = vec![0.0f32; MAX_TAPS];

    let mut prev: Option<f32> = None;
    let mut worst = 0.0f32;
    let steps = 110;
    for i in 0..=steps {
        let speed = 3.45 + 1.10 * (i as f64 / steps as f64);
        let y = interp::read(&table, &sig, frames, 10_000.37, speed, &mut w)[0];
        if let Some(p) = prev {
            worst = worst.max((y - p).abs());
        }
        prev = Some(y);
    }
    assert!(worst < 0.02, "interp discontinuity across 3.5..4.5: worst delta {worst}");
}

#[test]
fn burst_grace_gap_decays_smoothly_without_cliff() {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 10.0, 0.5), Some(120.0));
    h.command(Command::Play { deck: 0 }).unwrap();
    let _ = render_blocks(&mut c, 64, secs(0.2));

    h.command(Command::JogTouch { deck: 0, down: true }).unwrap();
    // Feed a steady fast backward burst (~2 ms spacing).
    for _ in 0..8 {
        h.command(Command::Jog { deck: 0, delta: -4.0, mode: JogMode::Scratch }).unwrap();
        let _ = render_blocks(&mut c, 64, 96);
    }
    let start_speed = c.decks[0].vel;
    assert!(start_speed < -1.0, "expected fast backward scratch velocity, got {start_speed}");

    // Stop sending ticks and coast past BURST_GRACE_S (12 ms) through 18 ms.
    let mut prev = start_speed;
    let mut worst_ratio = 1.0f64;
    for _ in 0..14 {
        let _ = render_blocks(&mut c, 64, 64);
        let cur = c.decks[0].vel;
        if prev.abs() > 0.2 {
            let drop_ratio = prev.abs() / cur.abs().max(1e-6);
            worst_ratio = worst_ratio.max(drop_ratio);
        }
        prev = cur;
    }
    assert!(
        worst_ratio < 2.0,
        "BURST_GRACE_S cliff detected: single-block speed drop ratio {worst_ratio:.2}x (expected smooth decay)"
    );
}

#[test]
fn stretch_hysteresis_prevents_chatter_around_unity() {
    let mut h = StretchHysteresis::default();
    assert!(!h.update(true, false, 1.0));
    assert!(!h.update(true, false, 1.0001));
    assert!(!h.update(true, false, 1.00019));
    // Enter threshold is 2e-4.
    assert!(h.update(true, false, 1.00025));
    // Jitter inside [5e-5, 2e-4] must remain active with zero chatter.
    for &t in &[1.00019, 1.00012, 1.00008, 1.00006, 1.00018, 0.99992] {
        assert!(h.update(true, false, t), "chattered off at tempo {t}");
    }
    // Exit threshold is 5e-5.
    assert!(!h.update(true, false, 1.00002));
    // Moving back inside the dead band must stay off.
    assert!(!h.update(true, false, 1.00015));

    // Min-tempo hysteresis (0.06 enter / 0.04 exit).
    assert!(h.update(true, false, 0.07));
    assert!(h.update(true, false, 0.045));
    assert!(!h.update(true, false, 0.03));
    assert!(!h.update(true, false, 0.055));
}

#[test]
fn slip_pause_settles_slip_cleanly() {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 10.0, 0.5), Some(120.0));
    h.command(Command::Slip { deck: 0, on: true }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    let _ = render_blocks(&mut c, 256, secs(0.5));

    h.command(Command::Pause { deck: 0 }).unwrap();
    let _ = render_blocks(&mut c, 256, secs(0.5));
    let s = snap(&mut h);
    let d0 = &s.decks[0];
    assert!(!d0.playing, "deck must be paused");
    assert!(d0.slip_position.is_nan(), "slip must settle on pause, got {}", d0.slip_position);
    let paused_pos = d0.position;
    assert!((paused_pos - 0.5).abs() < 0.05, "position drifted while paused: {paused_pos}");

    // Resuming plays from where the deck paused, not from a shadow advanced during pause.
    h.command(Command::Play { deck: 0 }).unwrap();
    let _ = render_blocks(&mut c, 256, secs(0.1));
    let resumed_pos = snap(&mut h).decks[0].position;
    assert!(
        (resumed_pos - (paused_pos + 0.1)).abs() < 0.04,
        "expected resume near {}, got {resumed_pos}",
        paused_pos + 0.1
    );
}
