//! Wave 1A Audio Standards Audit tests (H1, H2, H3, M1, M2, M3, M8, L1, L2).
mod common;
use common::*;
use perform_engine::dsp::{
    channel_fader_gain, crossfader_gains_with, cue_mix_gains, trim_from_knob,
    trim_gain, trim_to_knob,
};
use perform_engine::{Command, CrossfaderCurve, FaderCurve, HeadphoneMode, XfSide};

fn render_split(core: &mut perform_engine::core::Core, frames: usize) -> (Vec<f32>, Vec<f32>) {
    let mut phones = vec![0f32; 2 * frames];
    let mut master = vec![0f32; 2 * frames];
    for (p, m) in phones.chunks_mut(512).zip(master.chunks_mut(512)) {
        core.render_split(p, m);
    }
    (phones, master)
}

/// [H1] Headphone Master tap is pre-Master Volume and stays phase-aligned with Cue through limiters.
#[test]
fn h1_headphone_master_is_pre_master_volume_and_phase_aligned() {
    let (mut c, mut h) = core();
    c.set_output_limiter(true);
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 4.0, 0.5), None);
    h.command(Command::Play { deck: 0 }).unwrap();
    render_split(&mut c, secs(0.2));
    let (ph_full, ms_full) = render_split(&mut c, secs(0.2));
    let ph_rms_full = rms(&left(&ph_full));
    let ms_rms_full = rms(&left(&ms_full));
    assert!(ph_rms_full > 0.3 && (ph_rms_full - ms_rms_full).abs() < 1e-4);

    // Turn Master Volume to 0: physical Master silences, headphones keep full Master level.
    h.command(Command::MasterVolume { value: 0.0 }).unwrap();
    render_split(&mut c, secs(0.15));
    let (ph_zero, ms_zero) = render_split(&mut c, secs(0.2));
    assert!(rms(&left(&ms_zero)) < 1e-5, "master should be silent: {}", rms(&left(&ms_zero)));
    assert!(
        (rms(&left(&ph_zero)) - ph_rms_full).abs() < 1e-3,
        "headphones should stay at full master level: {} vs {}",
        rms(&left(&ph_zero)),
        ph_rms_full
    );

    // Phase alignment: cue and pre-volume master of the same deck blend constructively (zero comb-filter cancellation).
    h.command(Command::Pfl { deck: 0, on: true }).unwrap();
    h.command(Command::CueMix { value: 0.5 }).unwrap();
    render_split(&mut c, secs(0.15));
    let (ph_blend, _) = render_split(&mut c, secs(0.2));
    let expected = ph_rms_full * std::f32::consts::SQRT_2; // cos(pi/4) + sin(pi/4) = sqrt(2) for identical phase-aligned signals
    assert!(
        (rms(&left(&ph_blend)) - expected).abs() < 0.02,
        "expected constructive phase-aligned sum {expected}, got {}",
        rms(&left(&ph_blend))
    );
}

/// [H2] Constant-power CUE/MASTER law (−3 dB max single-bus dip, 0 dB uncorrelated power dip),
/// Split Mono honors cue_mix, and MASTER CUE routes pre-Master-Volume master into Cue bus.
#[test]
fn h2_headphone_mix_split_balance_and_master_cue() {
    // Constant-power check across sweep.
    for i in 0..=20 {
        let m = i as f32 / 20.0;
        let (gc, gm) = cue_mix_gains(m);
        assert!((gc * gc + gm * gm - 1.0).abs() < 1e-5, "power not constant at {m}: {gc}, {gm}");
    }
    let (gc5, gm5) = cue_mix_gains(0.5);
    let dip_db = 20.0 * gc5.log10();
    assert!((dip_db - (-3.0103)).abs() < 0.05 && (gc5 - gm5).abs() < 1e-6);

    // Split Mono honors cue_mix.
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 4.0, 0.4), None); // Master
    load(&mut h, 1, sine(1000.0, 4.0, 0.4), None); // Cue only
    h.command(Command::Crossfader { value: 0.0 }).unwrap();
    h.command(Command::Pfl { deck: 1, on: true }).unwrap();
    h.command(Command::HeadphoneMode { mode: HeadphoneMode::Split }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    h.command(Command::Play { deck: 1 }).unwrap();

    // At cue_mix = 0.2 (favor Cue): Left (Cue) louder than Right (Master).
    h.command(Command::CueMix { value: 0.2 }).unwrap();
    render(&mut c, secs(0.15));
    let out = render(&mut c, secs(0.2));
    let l: Vec<f32> = out.chunks(2).map(|f| f[0]).collect();
    let r: Vec<f32> = out.chunks(2).map(|f| f[1]).collect();
    assert!(rms(&l) > rms(&r) * 2.0, "cue_mix=0.2 in split should favor L (cue): L={} R={}", rms(&l), rms(&r));

    // At cue_mix = 0.8 (favor Master): Right (Master) louder than Left (Cue).
    h.command(Command::CueMix { value: 0.8 }).unwrap();
    render(&mut c, secs(0.15));
    let out = render(&mut c, secs(0.2));
    let l: Vec<f32> = out.chunks(2).map(|f| f[0]).collect();
    let r: Vec<f32> = out.chunks(2).map(|f| f[1]).collect();
    assert!(rms(&r) > rms(&l) * 2.0, "cue_mix=0.8 in split should favor R (master): L={} R={}", rms(&l), rms(&r));

    // MASTER CUE: with CueMix = 0 (Cue only), no deck PFL, and MasterVolume = 0,
    // turning MasterCue ON puts full pre-volume Master into Cue bus (headphones).
    h.command(Command::HeadphoneMode { mode: HeadphoneMode::Blend }).unwrap();
    h.command(Command::Pfl { deck: 1, on: false }).unwrap();
    h.command(Command::CueMix { value: 0.0 }).unwrap();
    h.command(Command::MasterVolume { value: 0.0 }).unwrap();
    render(&mut c, secs(0.15));
    let quiet = render(&mut c, secs(0.1));
    assert!(rms(&left(&quiet)) < 1e-4, "without MasterCue, cue bus is silent");
    assert!(!snap(&mut h).master_cue);

    h.command(Command::MasterCue { on: true }).unwrap();
    render(&mut c, secs(0.15));
    let loud = render(&mut c, secs(0.2));
    assert!(snap(&mut h).master_cue);
    assert!(rms(&left(&loud)) > 0.25, "MasterCue routes master into cue bus: {}", rms(&left(&loud)));
    assert!((dominant_freq(&left(&loud), 300.0, 600.0, 5.0) - 440.0).abs() < 15.0);

    // Verify rekordbox CSV import maps MasterCue and runner handles it.
    let csv = "@file,v,DDJ-FLX10\nMasterCue,Master Cue,Button,9663,,,,,9663,,,,,,\n";
    let imp = perform_engine::controller::rekordbox::import_csv(csv, "DDJ-FLX10.csv");
    assert!(
        imp.map.inputs.iter().any(|b| b.action == "master_cue_toggle"),
        "MasterCue should map: {:?}",
        imp.map.inputs
    );
    assert!(
        imp.map.outputs.iter().any(|l| l.state == "master_cue"),
        "MasterCue LED should map: {:?}",
        imp.map.outputs
    );
}

/// [H3] Selectable Crossfader curves (Sharp/Constant/Smooth), cut lag, reverse, and disable (Thru).
#[test]
fn h3_crossfader_curves_reverse_and_disable() {
    // Sharp cut with 2% cut lag: closed at 0.01, open to unity by 0.06.
    let (a, b) = crossfader_gains_with(0.01, CrossfaderCurve::Sharp, 0.02, false, false);
    assert_eq!((a, b), (1.0, 0.0));
    let (a, b) = crossfader_gains_with(0.06, CrossfaderCurve::Sharp, 0.02, false, false);
    assert_eq!((a, b), (1.0, 1.0));
    // Larger cut lag (5%): still closed at 0.04, open by 0.09.
    let (_, b_lag) = crossfader_gains_with(0.04, CrossfaderCurve::Sharp, 0.05, false, false);
    assert_eq!(b_lag, 0.0);
    let (_, b_open) = crossfader_gains_with(0.09, CrossfaderCurve::Sharp, 0.05, false, false);
    assert_eq!(b_open, 1.0);

    // Smooth (constant-power) dips by ~3 dB at center.
    let (as_, bs_) = crossfader_gains_with(0.5, CrossfaderCurve::Smooth, 0.02, false, false);
    assert!((as_ - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5 && (bs_ - as_).abs() < 1e-5);

    // Reverse (Hamster) flips A and B.
    let (ar, br) = crossfader_gains_with(0.0, CrossfaderCurve::Constant, 0.02, true, false);
    assert!(ar < 1e-6 && (br - 1.0).abs() < 1e-6);

    // Disable (Thru) keeps both at unity even at extremes.
    assert_eq!(crossfader_gains_with(0.0, CrossfaderCurve::Sharp, 0.02, false, true), (1.0, 1.0));
    assert_eq!(crossfader_gains_with(1.0, CrossfaderCurve::Smooth, 0.02, true, true), (1.0, 1.0));

    // Integration through Core: Reverse & Disable affect live audio.
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 4.0, 0.4), None);
    load(&mut h, 1, sine(1000.0, 4.0, 0.4), None);
    h.command(Command::Play { deck: 0 }).unwrap();
    h.command(Command::Play { deck: 1 }).unwrap();
    h.command(Command::Crossfader { value: 0.0 }).unwrap();
    h.command(Command::CrossfaderCurve {
        curve: CrossfaderCurve::Sharp,
        cut_lag: 0.02,
        reverse: true,
        disable: false,
    })
    .unwrap();
    render(&mut c, secs(0.1));
    let out = render(&mut c, secs(0.2));
    assert!((dominant_freq(&left(&out), 300.0, 1200.0, 10.0) - 1000.0).abs() < 15.0, "reverse: x=0 plays B");

    h.command(Command::CrossfaderCurve {
        curve: CrossfaderCurve::Sharp,
        cut_lag: 0.02,
        reverse: true,
        disable: true,
    })
    .unwrap();
    render(&mut c, secs(0.1));
    let (_, ms) = render_split(&mut c, secs(0.2));
    assert!(rms(&left(&ms)) > 0.35, "disable/thru plays both decks");
}

/// [M1] Selectable Channel Fader curves (Fast, Linear, Smooth default).
#[test]
fn m1_channel_fader_curves() {
    assert!((channel_fader_gain(0.5, FaderCurve::Smooth) - 0.25).abs() < 1e-6);
    assert!((channel_fader_gain(0.5, FaderCurve::Linear) - 0.5).abs() < 1e-6);
    assert!(channel_fader_gain(0.5, FaderCurve::Fast) > 0.6);

    let measure = |curve: FaderCurve| {
        let (mut c, mut h) = core();
        unity_mixer(&mut h);
        load(&mut h, 0, sine(440.0, 2.0, 0.5), None);
        h.command(Command::FaderCurve { curve }).unwrap();
        h.command(Command::Volume { deck: 0, value: 0.5 }).unwrap();
        h.command(Command::Play { deck: 0 }).unwrap();
        render(&mut c, secs(0.1));
        rms(&left(&render(&mut c, secs(0.2))))
    };
    let (smooth, linear, fast) = (measure(FaderCurve::Smooth), measure(FaderCurve::Linear), measure(FaderCurve::Fast));
    assert!(fast > linear && linear > smooth, "expected fast ({fast}) > linear ({linear}) > smooth ({smooth})");
    assert!((linear / smooth - 2.0).abs() < 0.05, "linear/smooth at 0.5 should be 2x");
}

/// [M2] TRIM knob taper −∞ .. +9 dB, invertible, backwards-compatible with raw dB.
#[test]
fn m2_trim_taper_mute_and_plus_9db() {
    assert!((trim_from_knob(0.5) - 0.0).abs() < 1e-9);
    assert!((trim_from_knob(1.0) - 9.0).abs() < 1e-9);
    assert_eq!(trim_from_knob(0.0), -60.0);
    assert_eq!(trim_gain(6.0, -60.0), 0.0, "0.0 mutes even with +6 dB auto gain");
    assert_eq!(trim_gain(0.0, f64::NEG_INFINITY), 0.0);
    assert!((trim_gain(0.0, 9.0) - 10f32.powf(9.0 / 20.0)).abs() < 1e-5);
    // Round-trip invertibility across the whole knob.
    for i in 0..=100 {
        let v = i as f64 / 100.0;
        let back = trim_to_knob(trim_from_knob(v));
        assert!((back - v).abs() < 1e-6, "round-trip failed at {v}: {back}");
    }

    // Core integration: knob 0.0 silences completely; +9 dB boosts by +9 dB.
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 4.0, 0.2), None);
    h.command(Command::Play { deck: 0 }).unwrap();
    render(&mut c, secs(0.1));
    let base = rms(&left(&render(&mut c, secs(0.15))));

    h.command(Command::Trim { deck: 0, db: trim_from_knob(0.0), knob: false }).unwrap();
    render(&mut c, secs(0.15));
    let muted = render(&mut c, secs(0.1));
    assert!(rms(&left(&muted)) < 1e-6, "trim at 0.0 must silence cleanly: {}", rms(&left(&muted)));

    h.command(Command::Trim { deck: 0, db: trim_from_knob(1.0), knob: false }).unwrap();
    render(&mut c, secs(0.15));
    let boosted = rms(&left(&render(&mut c, secs(0.15))));
    let db = 20.0 * (boosted / base).log10();
    assert!((db - 9.0).abs() < 0.15, "trim at 1.0 should be +9 dB, got {db:.2} dB");
}

/// [M3] Explicit software headroom pad (default 0 dB in Core, configurable −3 / −6 / −9 / −12 dB).
#[test]
fn m3_explicit_headroom_pad() {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 4.0, 0.5), None);
    h.command(Command::Play { deck: 0 }).unwrap();
    render_split(&mut c, secs(0.1));
    assert_eq!(snap(&mut h).headroom_db, 0.0);
    let (_, ms0) = render_split(&mut c, secs(0.15));
    let base = rms(&left(&ms0));

    for target_db in [-3.0, -6.0, -9.0, -12.0] {
        h.command(Command::Headroom { db: target_db }).unwrap();
        render_split(&mut c, secs(0.1));
        assert_eq!(snap(&mut h).headroom_db, target_db);
        let (_, ms) = render_split(&mut c, secs(0.15));
        let got_db = 20.0 * (rms(&left(&ms)) / base).log10() as f64;
        assert!((got_db - target_db).abs() < 0.15, "headroom {target_db} dB gave {got_db:.2} dB");
    }
}

/// [M8] Regression: loud headphone output on a quiet Master reports 0 master limiter/clip events.
#[test]
fn m8_loud_headphones_never_report_master_clipping() {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    // Deck 0 (quiet) on Master; Deck 1 (very loud, fader 0) on Cue only.
    load(&mut h, 0, sine(440.0, 4.0, 0.2), None);
    load(&mut h, 1, sine(1000.0, 4.0, 1.5), None);
    h.command(Command::Volume { deck: 0, value: 0.5 }).unwrap();
    h.command(Command::Volume { deck: 1, value: 0.0 }).unwrap();
    h.command(Command::Pfl { deck: 1, on: true }).unwrap();
    h.command(Command::CueMix { value: 0.0 }).unwrap(); // headphones = loud cue only
    h.command(Command::HeadphoneVolume { value: 1.0 }).unwrap();
    render_split(&mut c, secs(0.2)); // let faders and mixer smoothers settle before playing
    h.command(Command::Play { deck: 0 }).unwrap();
    h.command(Command::Play { deck: 1 }).unwrap();

    let (phones, master) = render_split(&mut c, secs(1.5));
    assert!(phones.iter().fold(0f32, |m, x| m.max(x.abs())) > 0.9, "headphones must actually be hot");
    assert!(master.iter().fold(0f32, |m, x| m.max(x.abs())) < 0.2, "master must be quiet");
    let m = snap(&mut h).meters;
    assert_eq!(m.limiter_events_60s, 0, "loud headphones falsely triggered master limiter_events");
    assert_eq!(m.limited_ms_60s, 0.0, "loud headphones falsely triggered master limited_ms");
    assert_eq!(m.clip_events_60s, 0, "loud headphones falsely triggered master clip_events");
}

/// [L1] Crossfader assign (A / THRU / B) exposed in Snapshot and respected in mix.
#[test]
fn l1_crossfader_assign_exposed_in_snapshot() {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    load(&mut h, 0, sine(440.0, 2.0, 0.4), None);
    h.command(Command::Crossfader { value: 1.0 }).unwrap(); // full B
    h.command(Command::CrossfaderAssign { deck: 0, side: XfSide::Thru }).unwrap();
    h.command(Command::Play { deck: 0 }).unwrap();
    render_split(&mut c, secs(0.1));
    assert_eq!(snap(&mut h).decks[0].xf_assign, XfSide::Thru as u8);
    let (_, ms) = render_split(&mut c, secs(0.15));
    assert!(rms(&left(&ms)) > 0.2, "THRU deck stays audible even with crossfader at B");
}

/// [L2] Master Limiter OFF uses linear clamp at ±1.0 (no soft_clip waveshaping above 0.9).
#[test]
fn l2_limiter_off_is_linear_up_to_full_scale() {
    let (mut c, mut h) = core();
    unity_mixer(&mut h);
    // 0.95 peak (−0.45 dBFS): inside linear range, above old soft_clip knee (0.9).
    let src = sine(440.0, 2.0, 0.95);
    load(&mut h, 0, src.clone(), None);
    h.command(Command::Limiter { on: false }).unwrap();
    render_split(&mut c, secs(0.3)); // let unity_mixer smoothers settle
    h.command(Command::Play { deck: 0 }).unwrap();
    let (ph, ms) = render_split(&mut c, secs(0.5));
    let skip = 2 * 2048; // past 4 ms transport fade-in
    let mut err_ms = 0f32;
    let mut err_ph = 0f32;
    for i in skip..ms.len() {
        err_ms = err_ms.max((ms[i] - src[i]).abs());
        err_ph = err_ph.max((ph[i] - src[i]).abs());
    }
    assert!(err_ms < 1e-5, "Limiter OFF master should be linear at 0.95 peak, max err {err_ms}");
    assert!(err_ph < 1e-5, "Limiter OFF phones should be linear at 0.95 peak, max err {err_ph}");

    // Above 1.0 clamps cleanly to ±1.0.
    let (mut c2, mut h2) = core();
    unity_mixer(&mut h2);
    load(&mut h2, 0, sine(440.0, 1.0, 1.5), None);
    h2.command(Command::Limiter { on: false }).unwrap();
    h2.command(Command::Play { deck: 0 }).unwrap();
    let (ph2, ms2) = render_split(&mut c2, secs(0.3));
    assert!(ms2.iter().all(|&x| (-1.0..=1.0).contains(&x)));
    assert!(ph2.iter().all(|&x| (-1.0..=1.0).contains(&x)));
    assert!(ms2[2 * 2048..].iter().any(|&x| x == 1.0));
}
