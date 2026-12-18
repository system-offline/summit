# Ground-truth spot check (Lab C, independent method)

Lab A finds a hit's onset as a 10 % constant-fraction crossing of the >1 kHz envelope, refined by
template cross-correlation. This check uses neither that band, that rule, nor a template:

  foot   broadband (first-difference pre-emphasis) energy in a centred 0.5 ms window; walking back
         from the steepest rise, the first sample where the energy is ≥ 6 dB over the level 12..3 ms
         before the hit. An estimate of the same physical thing (the start of the transient).
  slope  the instant of the steepest rise of the log energy (always a little after the foot).
  line   on tracks/sections marked steady: each onset's residual from a straight line through the
         32 onsets around it (a sequenced kick cannot wander, so residual = annotation noise).


`slope − A`: median signed difference (ms), then the spread around that median (the slope estimate is the robust one; the foot estimate reads about −0.25 ms on a clean hit, half its window, and is thrown by anything else sounding at the same instant). `outliers`: trusted beats more than 1 ms from the track's own median difference. `line rms`: residual of A's onsets from a straight line where the tempo is constant (ms).

| track | group | trusted onsets | checked | slope − A median | spread med | spread p95 | spread max | outliers > 1 ms | foot − A median | foot spread p95 | line rms |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| s01_const_edm | synth-A | 190 | 190 | -0.033 | 0.017 | 0.114 | 0.26 | 0 | -0.224 | 0.04 | 0.000 |
| s02_breakdown | synth-A | 171 | 171 | -0.035 | 0.022 | 0.124 | 0.24 | 0 | -0.221 | 0.04 | 0.001 |
| s03_ramp | synth-A | 209 | 209 | -0.032 | 0.019 | 0.133 | 0.23 | 0 | -0.225 | 0.04 | – |
| s04_live_rock | synth-A | 215 | 215 | +0.001 | 0.085 | 4.990 | 7.50 | 47 | -0.192 | 5.15 | – |
| s05_live_tight | synth-A | 175 | 175 | -0.009 | 0.097 | 2.481 | 5.82 | 45 | -0.215 | 2.70 | – |
| s06_rubato | synth-A | 187 | 187 | +0.011 | 0.062 | 4.811 | 7.89 | 35 | -0.188 | 5.25 | – |
| s07_swing_synco | synth-A | 145 | 145 | +0.001 | 0.026 | 0.087 | 0.19 | 0 | -0.188 | 0.07 | 0.000 |
| s08_halftime_step | synth-A | 223 | 223 | -0.020 | 0.016 | 0.130 | 0.27 | 0 | -0.215 | 0.04 | 0.000 |
| s09_soft_sidechain | synth-A | 169 | 169 | -0.312 | 4.406 | 6.459 | 7.35 | 119 | -0.329 | 6.44 | 0.001 |
| s10_sparse_intro | synth-A | 182 | 182 | -0.003 | 0.022 | 0.107 | 0.28 | 0 | -0.188 | 0.04 | 0.001 |
| syn_breakdown_126 | synth-C | 503 | 503 | -0.034 | 0.002 | 0.282 | 0.44 | 0 | -0.265 | 0.78 | 0.000 |
| syn_codec_aac_apple | synth-C | 511 | 511 | -0.050 | 0.034 | 0.305 | 0.41 | 0 | -0.266 | 1.34 | 0.000 |
| syn_codec_aac_ffmpeg | synth-C | 511 | 511 | -0.037 | 0.023 | 3.244 | 6.87 | 65 | -0.387 | 4.14 | 0.000 |
| syn_codec_aiff | synth-C | 511 | 511 | -0.031 | 0.014 | 0.326 | 0.43 | 0 | -0.260 | 1.04 | 0.000 |
| syn_codec_alac | synth-C | 511 | 511 | -0.031 | 0.014 | 0.326 | 0.43 | 0 | -0.260 | 1.04 | 0.000 |
| syn_codec_mp3lame | synth-C | 511 | 511 | -0.198 | 0.085 | 0.185 | 0.26 | 0 | -2.695 | 2.16 | 0.000 |
| syn_const_12793 | synth-C | 895 | 895 | -0.029 | 0.014 | 0.324 | 0.43 | 0 | -0.257 | 0.93 | 0.000 |
| syn_const_128 | synth-C | 511 | 511 | -0.031 | 0.014 | 0.326 | 0.43 | 0 | -0.260 | 1.04 | 0.000 |
| syn_const_174 | synth-C | 695 | 695 | -0.030 | 0.014 | 0.331 | 0.43 | 0 | -0.258 | 1.02 | 0.000 |
| syn_halftime_140 | synth-C | 559 | 559 | -0.034 | 0.010 | 0.327 | 0.43 | 0 | -0.266 | 0.95 | 0.000 |
| syn_live_wander | synth-C | 520 | 520 | -0.030 | 0.016 | 0.338 | 0.43 | 0 | -0.259 | 0.96 | – |
| syn_offbeat_trap | synth-C | 495 | 495 | -0.030 | 0.015 | 0.313 | 0.42 | 0 | -0.257 | 0.97 | 0.000 |
| syn_pickup_122 | synth-C | 480 | 480 | -0.030 | 0.014 | 0.325 | 0.43 | 0 | -0.259 | 0.97 | 0.000 |
| syn_ramp_100_140 | synth-C | 478 | 478 | -0.030 | 0.015 | 0.313 | 0.43 | 0 | -0.259 | 0.86 | – |
| syn_step_120_132 | synth-C | 451 | 451 | -0.034 | 0.012 | 0.287 | 0.43 | 0 | -0.264 | 1.51 | 0.000 |
| syn_waltz_150 | synth-C | 599 | 599 | -0.034 | 0.009 | 0.357 | 0.43 | 0 | -0.268 | 0.88 | 0.000 |

## Largest single-beat disagreements (after removing the track's median difference)

| track | beat i | A onset (s) | mine − A (ms) | A conf | A sigma_ms |
|---|--:|--:|--:|--:|--:|
| s06_rubato | 101 | 59.1412 | -7.89 | 1.00 | 0.00 |
| s06_rubato | 19 | 11.8005 | -7.75 | 1.00 | 0.00 |
| s04_live_rock | 68 | 35.1082 | -7.50 | 1.00 | 0.00 |
| s09_soft_sidechain | 99 | 48.9603 | -7.35 | 1.00 | 0.00 |
| s09_soft_sidechain | 135 | 66.6652 | -7.32 | 1.00 | 0.00 |
| s09_soft_sidechain | 165 | 81.4193 | -7.28 | 1.00 | 0.00 |
| s09_soft_sidechain | 50 | 24.8620 | -7.19 | 1.00 | 0.00 |
| s06_rubato | 8 | 5.2811 | -7.18 | 1.00 | 0.00 |
| s09_soft_sidechain | 58 | 28.7964 | -7.08 | 1.00 | 0.00 |
| syn_codec_aac_ffmpeg | 378 | 177.4376 | -6.87 | 1.00 | 0.00 |
| s06_rubato | 141 | 83.6237 | -6.84 | 1.00 | 0.00 |
| s04_live_rock | 118 | 60.5553 | -6.36 | 1.00 | 0.00 |
| s04_live_rock | 4 | 2.6398 | -6.34 | 1.00 | 0.00 |
| s06_rubato | 58 | 34.2482 | -6.27 | 1.00 | 0.00 |
| s04_live_rock | 85 | 43.8010 | -5.93 | 1.00 | 0.00 |
| s04_live_rock | 23 | 12.2876 | -5.86 | 1.00 | 0.00 |
| s05_live_tight | 148 | 93.1030 | -5.82 | 1.00 | 0.00 |
| s05_live_tight | 49 | 31.1888 | -4.65 | 1.00 | 0.00 |
| syn_codec_aac_ffmpeg | 170 | 79.9376 | -4.55 | 1.00 | 0.00 |
| syn_codec_aac_ffmpeg | 106 | 49.9376 | -4.49 | 1.00 | 0.00 |
| s05_live_tight | 86 | 54.3686 | -4.46 | 1.00 | 0.00 |
| syn_codec_aac_ffmpeg | 186 | 87.4376 | -4.39 | 1.00 | 0.00 |
| s05_live_tight | 37 | 23.7061 | -4.29 | 1.00 | 0.00 |
| syn_codec_aac_ffmpeg | 154 | 72.4376 | -4.24 | 1.00 | 0.00 |
| s05_live_tight | 112 | 70.5847 | -4.19 | 1.00 | 0.00 |
