//! Wave 2B Audio Standards Audit tests (H4: per-channel live meters, clip flags, hardware LEDs;
//! L6: output SRC clamp, fidelity.rs sinc label, unified 16-bit TPDF dither).
mod common;
use common::*;
use perform_engine::controller::rekordbox;
use perform_engine::controller::runner::Runner;
use perform_engine::output::{write_frame, Dither};
use perform_engine::state::Snapshot;
use perform_engine::{Command, EqBand};

fn stereo_sine(freq: f64, seconds: f64, amp_l: f32, amp_r: f32) -> Vec<f32> {
    let n = (seconds * SR as f64) as usize;
    let mut s = Vec::with_capacity(2 * n);
    for i in 0..n {
        let ph = (2.0 * std::f64::consts::PI * freq * i as f64 / SR as f64).sin() as f32;
        s.push(ph * amp_l);
        s.push(ph * amp_r);
    }
    s
}

/// [H4] Per-channel live stereo levels are tapped pre-fader, post-Trim/EQ/Filter/ColorFX,
/// with fast-attack / ~300 ms exponential decay ballistics matching master_level.
#[test]
fn h4_channel_levels_pre_fader_post_trim_eq_filter_and_ballistics() {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, stereo_sine(440.0, 6.0, 0.50, 0.25), None);
    // Pull channel fader completely down and crossfader to the opposite side (B), let smoothers settle, then play.
    h.command(Command::Volume { deck: 0, value: 0.0 }).unwrap();
    h.command(Command::Crossfader { value: 1.0 }).unwrap();
    render(&mut c, secs(0.05));
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut c, secs(0.15));

    let s = snap(&mut h);
    assert!(s.master_level[0] < 1e-4 && s.master_level[1] < 1e-4, "master should be silent: {:?}", s.master_level);
    assert!(
        (s.channel_levels[0][0] - 0.50).abs() < 0.03,
        "pre-fader ch0 L should track ~0.50, got {}",
        s.channel_levels[0][0]
    );
    assert!(
        (s.channel_levels[0][1] - 0.25).abs() < 0.03,
        "pre-fader ch0 R should track ~0.25, got {}",
        s.channel_levels[0][1]
    );
    assert!(s.channel_levels[1][0] < 1e-5 && s.channel_levels[1][1] < 1e-5, "empty deck 1 must be silent");

    // Post-Trim: +6 dB roughly doubles pre-fader channel level (0.50 -> ~0.997, 0.25 -> ~0.50).
    h.command(Command::Trim { deck: 0, db: 6.0, knob: false }).unwrap();
    render(&mut c, secs(0.15));
    let s_trim = snap(&mut h);
    assert!(
        s_trim.channel_levels[0][0] > 0.90 && s_trim.channel_levels[0][1] > 0.45,
        "channel_levels must reflect Trim boost: {:?}",
        s_trim.channel_levels[0]
    );

    // Reset Trim to 0 dB, let decay settle, then apply HP filter well above 440 Hz -> level drops sharply.
    h.command(Command::Trim { deck: 0, db: 0.0, knob: false }).unwrap();
    h.command(Command::Filter { deck: 0, value: 0.95 }).unwrap();
    render(&mut c, secs(1.2));
    let s_filt = snap(&mut h);
    assert!(
        s_filt.channel_levels[0][0] < 0.08,
        "channel_levels must reflect Filter cut: {:?}",
        s_filt.channel_levels[0]
    );

    // Reset Filter, cut all EQ bands -> level drops (post-EQ).
    h.command(Command::Filter { deck: 0, value: 0.5 }).unwrap();
    render(&mut c, secs(0.1));
    let before_eq = snap(&mut h).channel_levels[0][0];
    assert!(before_eq > 0.45);
    for band in [EqBand::Low, EqBand::Mid, EqBand::High] {
        h.command(Command::Eq { deck: 0, band, value: 0.0 }).unwrap();
    }
    render(&mut c, secs(1.2));
    let after_eq = snap(&mut h).channel_levels[0][0];
    assert!(after_eq < before_eq * 0.25, "channel_levels must reflect EQ cut: before {before_eq} after {after_eq}");

    // Ballistics: restore flat EQ, pause, verify ~300 ms exponential decay (e^-1 ≈ 0.368 after 300 ms).
    for band in [EqBand::Low, EqBand::Mid, EqBand::High] {
        h.command(Command::Eq { deck: 0, band, value: 0.5 }).unwrap();
    }
    render(&mut c, secs(0.1));
    let peak0 = snap(&mut h).channel_levels[0][0];
    assert!(peak0 > 0.45);
    h.command(Command::Pause { deck: 0 }).unwrap();
    render(&mut c, secs(0.30));
    let after_300ms = snap(&mut h).channel_levels[0][0];
    let ratio = after_300ms / peak0;
    assert!(
        (0.28..0.46).contains(&ratio),
        "expected ~0.368 decay ratio after 300 ms, got {ratio} ({after_300ms} / {peak0})"
    );
}

/// [H4] Per-channel clip and master clip flags fire on peak >= 1.0 or true-peak > 0 dBTP and clear after hold.
#[test]
fn h4_channel_and_master_clip_flags() {
    let (mut c, mut h) = core();
    c.set_output_limiter(false);
    unity_mixer(&mut h);
    load(&mut h, 0, stereo_sine(440.0, 6.0, 0.5, 0.5), None);
    h.command(Command::Volume { deck: 0, value: 0.0 }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut c, secs(0.1));

    let s = snap(&mut h);
    assert!(!s.channel_clip[0], "clean 0.5 signal should not clip");
    assert!(!s.master_clip, "silent master should not clip");

    // Push channel pre-fader over 0 dBFS via Trim +9 dB while fader stays down -> channel_clip ON, master_clip OFF.
    h.command(Command::Trim { deck: 0, db: 9.0, knob: false }).unwrap();
    render(&mut c, secs(0.05));
    let s = snap(&mut h);
    assert!(s.channel_clip[0], "hot pre-fader channel must set channel_clip[0]");
    assert!(!s.channel_clip[1], "silent deck 1 must not set channel_clip[1]");
    assert!(!s.master_clip, "fader down -> master must not clip");

    // Raise channel fader to unity with limiter OFF -> master also clips.
    h.command(Command::Volume { deck: 0, value: 1.0 }).unwrap();
    h.command(Command::Crossfader { value: 0.0 }).unwrap();
    h.command(Command::MasterVolume { value: 1.0 }).unwrap();
    render(&mut c, secs(0.05));
    let s = snap(&mut h);
    assert!(s.channel_clip[0] && s.master_clip, "hot master without limiter must set master_clip");

    // Pause and render 0.35 s of silence -> short engine clip-hold clears both flags.
    h.command(Command::Pause { deck: 0 }).unwrap();
    render(&mut c, secs(0.35));
    let s = snap(&mut h);
    assert!(!s.channel_clip[0] && !s.master_clip, "clip flags must clear after silence hold");

    // Inter-sample true-peak > 0 dBTP with sample peak < 1.0 (fs/4 sine at 45 deg, amp 1.15 -> sample peak ~0.813).
    let n = secs(0.2);
    let mut is_buf = Vec::with_capacity(2 * n);
    for i in 0..n {
        let ph = (std::f64::consts::FRAC_PI_2 * i as f64 + std::f64::consts::FRAC_PI_4).sin() as f32 * 1.15;
        assert!(ph.abs() < 0.85, "sample peak should stay below 1.0");
        is_buf.push(ph);
        is_buf.push(ph);
    }
    h.command(Command::Trim { deck: 1, db: 0.0, knob: false }).unwrap();
    h.command(Command::Volume { deck: 1, value: 0.0 }).unwrap();
    load(&mut h, 1, is_buf, None);
    h.command(Command::Play { deck: 1 }).unwrap();
    render(&mut c, secs(0.05));
    assert!(snap(&mut h).channel_clip[1], "inter-sample > 0 dBTP must trigger channel_clip");
}

/// [H4] Rekordbox CSV Indicator / IndicatorHiRes channel & master level meter mappings produce
/// MIDI LED output proportional to channel & master audio levels.
#[test]
fn h4_rekordbox_flx10_level_meter_leds() {
    let csv = concat!(
        "@file,v,DDJ-FLX10\n",
        "ChannelLevel,ChannelLevel,Indicator,,,,,,B002,0,1,2,3,RO;Priority=50,CH Level Indicator\n",
        "MasterLevelMeter,MasterLevelMeter,Indicator,,,,,,B602,,,,,RO,Master Level Indicator\n",
        "MasterLevelMeterL,MasterLevelMeterL,IndicatorHiRes,,,,,,B603,,,,,RO,Master Level L\n",
        "MasterLevelMeterR,MasterLevelMeterR,IndicatorHiRes,,,,,,B604,,,,,RO,Master Level R\n",
    );
    let imp = rekordbox::import_csv(csv, "DDJ-FLX10.midi.csv");
    assert_eq!(imp.unmapped, 0, "meter rows should all map cleanly: {:?}", imp.map.unmapped);
    let meter_leds = imp
        .map
        .outputs
        .iter()
        .filter(|l| matches!(l.state.as_str(), "deck.level" | "master.level" | "master.level_l" | "master.level_r"))
        .count();
    assert_eq!(meter_leds, 7, "4 channel meters + 3 master meters");

    let mut runner = Runner::with_map(imp.map);
    let find_cc = |leds: &[(u8, u8, u8)], status: u8, cc: u8| -> Option<u8> {
        leds.iter().find(|&&(s, d, _)| s == status && d == cc).map(|&(_, _, v)| v)
    };

    // Silence -> all LEDs 0.
    let mut s = Snapshot::default();
    let leds0 = runner.leds(&s);
    for ch in 0..4u8 {
        assert_eq!(find_cc(&leds0, 0xB0 | ch, 0x02), Some(0), "ch {ch} silent LED should be 0");
    }
    assert_eq!(find_cc(&leds0, 0xB6, 0x02), Some(0));
    assert_eq!(find_cc(&leds0, 0xB6, 0x03), Some(0));
    assert_eq!(find_cc(&leds0, 0xB6, 0x04), Some(0));

    // Monotonic proportionality across channels 0..3 and stereo master L/R.
    s.channel_levels[0] = [0.05, 0.05]; // ~ -26 dBFS
    s.channel_levels[1] = [0.25, 0.10]; // ~ -12 dBFS
    s.channel_levels[2] = [0.50, 0.50]; // ~ -6 dBFS
    s.channel_levels[3] = [1.00, 0.80]; // 0 dBFS
    s.master_level = [0.25, 0.90];
    let leds = runner.leds(&s);
    let v0 = find_cc(&leds, 0xB0, 0x02).unwrap();
    let v1 = find_cc(&leds, 0xB1, 0x02).unwrap();
    let v2 = find_cc(&leds, 0xB2, 0x02).unwrap();
    let v3 = find_cc(&leds, 0xB3, 0x02).unwrap();
    assert!(0 < v0 && v0 < v1 && v1 < v2 && v2 < v3 && v3 == 127, "expected 0 < {v0} < {v1} < {v2} < {v3} == 127");

    let ml = find_cc(&leds, 0xB6, 0x03).unwrap();
    let mr = find_cc(&leds, 0xB6, 0x04).unwrap();
    let mm = find_cc(&leds, 0xB6, 0x02).unwrap();
    assert!(0 < ml && ml < mr && mm == mr, "master L={ml}, R={mr}, combined={mm}");

    // led_updates emits the changed 3-byte MIDI CC messages.
    let bytes = runner.led_updates(&s, true);
    assert!(bytes.chunks_exact(3).any(|m| m == [0xB3, 0x02, 127]));
    assert!(bytes.chunks_exact(3).any(|m| m == [0xB6, 0x04, mr]));

    // If rekordbox 7's bundled DDJ-FLX10 CSV is installed on this Mac, verify read-only import directly.
    let flx10 = std::path::Path::new(rekordbox::DEFAULT_DIR).join("DDJ-FLX10.midi.csv");
    if flx10.exists() {
        let real = rekordbox::import_file(&flx10).expect("read-only import of DDJ-FLX10.midi.csv");
        let ch_leds: Vec<_> = real.map.outputs.iter().filter(|l| l.state == "deck.level").collect();
        assert_eq!(ch_leds.len(), 4, "DDJ-FLX10 should have 4 channel level meter LEDs: {ch_leds:?}");
        let r = Runner::with_map(real.map);
        let out = r.leds(&s);
        assert_eq!(find_cc(&out, 0xB3, 0x02), Some(127));
    }
}

/// [L6] fidelity.rs sinc label matches interp::ZEROS (24), output frame clamping prevents wrapping,
/// and 16-bit TPDF Dither uses unified 32_767 scale with clean silence.
#[test]
fn l6_sinc_label_output_clamp_and_tpdf_dither() {
    assert_eq!(
        perform_engine::fidelity::ALGO_VARISPEED,
        format!("Kaiser-windowed sinc, {} zero crossings", perform_engine::interp::ZEROS)
    );
    assert_eq!(perform_engine::interp::ZEROS, 24);

    // Output SRC overshoot clamping in write_frame (split + mono + stereo).
    let mut out_f32 = [0.0f32; 4];
    write_frame(&mut out_f32, (Some(0), Some(2)), [1.25, -1.35], [1.12, -1.08]);
    assert_eq!(out_f32, [1.0, -1.0, 1.0, -1.0], "f32 write_frame must clamp overshoots");

    let mut out_i16 = [0i16; 4];
    write_frame(&mut out_i16, (Some(0), Some(2)), [1.5, -1.5], [1.2, -1.2]);
    assert!(out_i16[0] > 32_000 && out_i16[1] < -32_000, "i16 master must saturate, never wrap: {out_i16:?}");
    assert!(out_i16[2] > 32_000 && out_i16[3] < -32_000, "i16 phones must saturate, never wrap: {out_i16:?}");

    let mut mono_i16 = [0i16; 1];
    write_frame(&mut mono_i16, (Some(0), None), [0.0, 0.0], [1.4, 1.4]);
    assert!(mono_i16[0] > 32_000, "mono downmix must clamp cleanly: {mono_i16:?}");

    // Unified 16-bit TPDF Dither: exact silence stays 0, NaN stays 0, overshoots clamp to ±32767,
    // and DC/low-level signals average cleanly without bias.
    let mut d = Dither::default();
    assert_eq!(Dither::I16_SCALE, 32_767.0);
    for _ in 0..128 {
        assert_eq!(d.to_i16(0.0), 0, "silence must stay exact zero");
        assert_eq!(d.to_i16(f32::NAN), 0, "NaN must map to zero");
    }
    assert_eq!(d.to_i16(1.5), 32_767);
    assert_eq!(d.to_i16(-1.5), -32_767);

    // Unbiased TPDF on a 0.5-LSB signal (16384 samples -> mean should be within 0.05 LSB of 0.5).
    let target_lsb = 0.5f64;
    let x = (target_lsb / Dither::I16_SCALE as f64) as f32;
    let n = 16_384usize;
    let sum: i64 = (0..n).map(|_| d.to_i16(x) as i64).sum();
    let mean = sum as f64 / n as f64;
    assert!((mean - target_lsb).abs() < 0.05, "TPDF mean {mean} should match {target_lsb} LSB");

    // for_device::<i16> preserves silence and clamps overshoots to valid [-32767/32768, 32767/32768].
    let mut dev = [0.0f32, 1.4, -1.4, f32::NAN];
    Dither::default().for_device::<i16>(&mut dev);
    assert_eq!(dev[0], 0.0);
    assert_eq!(dev[3], 0.0);
    assert!((dev[1] - 32_767.0 / 32_768.0).abs() < 1e-6);
    assert!((dev[2] + 32_767.0 / 32_768.0).abs() < 1e-6);
}
