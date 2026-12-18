# Beat lab leaderboard
Generated 2026-12-18 02:58 by `beatlab/eval/run.sh` (2 s). 26 tracks: 0 real, 26 synthetic (Lab A `s*`, Lab C `syn_*`). All times are on the `summit_codec` decode timeline (what the engine plays); every algorithm was fed that PCM, so no decoder priming or encoder delay is in these numbers.
How to read it:

- **Error** = grid line − truth beat, in ms, at each truth beat (the onset start of the drum hit where Lab A trusts it, else the smooth pulse). `hit` = share of truth beats with a grid line within ¼ beat. `bias` = median signed error (a convention offset if it is the same on every track; `±` is its spread across tracks, which is what turns into flam). `med / p95 / p99 / max` = absolute error over hit beats, median of the per-track values (max: worst track). `≤x ms` = share of **all** truth beats within x ms (misses count against).
- **wander** = p95 of how far the 16-beat rolling median error strays from the track's bias (drift in and out), ms.
- **level** = tracks where the grid is at the right metrical level and phase / all; the rest are listed under failure cases (double, half, offbeat, lost…).
- **two-deck sync** = each track as master against up to 4 partners within ±12 % tempo, both grids from the same algorithm, 2-minute overlap; the flam is the distance between the two tracks' true kicks as heard. `lock`: continuous beat sync on the grids. `one-shot`: tempo matched and beats aligned once at the mix-in, then left alone. `clean` = share of pairs whose p95 flam ≤ 5 ms; `wreck` = share whose median flam > 20 ms.
- `oracle_onset` = the truth itself; `oracle_pulse` = the smooth truth pulse (a perfect smooth grid: its error is the drummer's microtiming); `oracle_const` = the best possible single-tempo grid (the ceiling for any static grid).
- F, CMLt, AMLt: the literature's metrics (mir_eval, ±70 ms / ±17.5 %), for comparison; they saturate long before a grid is DJ-usable.

## Synthetic tracks (exact truth): 26 tracks
### Per-beat phase error (ms)
| algorithm | n | level ok | hit % | bias ± sd | med | p95 | p99 | max | ≤0.5 ms % | ≤1 ms % | ≤2 ms % | ≤5 ms % | ≤1 ms % (bias removed) | wander |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| oracle_onset | 26 | 26/26 | 100 | 0.00 ± 0.00 | 0.00 | 0.00 | 0.00 | 0.0 | 100 | 100 | 100 | 100 | 100 | 0.00 |
| sbt | 26 | 26/26 | 99 | -0.21 ± 6.00 | 0.21 | 0.22 | 0.23 | 142.5 | 90 | 95 | 95 | 95 | 95 | 0.00 |
| oracle_pulse | 26 | 26/26 | 100 | 0.00 ± 0.15 | 0.00 | 0.00 | 0.00 | 17.9 | 90 | 92 | 94 | 98 | 92 | 0.00 |
| oracle_const | 26 | 20/26 | 88 | 0.00 ± 12.66 | 0.00 | 0.00 | 0.00 | 141.1 | 69 | 69 | 70 | 70 | 70 | 0.00 |
| summit_auto | 26 | 22/26 | 91 | -1.82 ± 4.19 | 1.92 | 1.92 | 1.92 | 148.8 | 13 | 25 | 66 | 79 | 68 | 0.00 |
| summit_constant | 26 | 19/26 | 86 | -1.45 ± 4.37 | 1.92 | 1.92 | 1.92 | 147.7 | 13 | 24 | 65 | 74 | 66 | 0.00 |
| madmom_dbn | 26 | 24/26 | 96 | 0.00 ± 1.93 | 2.61 | 5.13 | 5.57 | 269.9 | 15 | 21 | 41 | 84 | 23 | 1.28 |
| beat_this | 26 | 25/26 | 98 | 4.87 ± 4.30 | 6.12 | 16.69 | 20.00 | 269.9 | 8 | 9 | 20 | 38 | 14 | 4.94 |
| essentia_degara | 26 | 23/26 | 92 | 3.77 ± 3.98 | 4.44 | 12.64 | 13.70 | 275.8 | 5 | 9 | 19 | 48 | 15 | 2.36 |
| summit_dynamic | 26 | 24/26 | 96 | -2.73 ± 1.09 | 2.93 | 3.44 | 3.58 | 272.5 | 5 | 9 | 23 | 85 | 65 | 0.94 |
| beatnet | 26 | 23/26 | 93 | -11.00 ± 3.40 | 11.00 | 20.73 | 22.35 | 250.1 | 4 | 4 | 11 | 21 | 13 | 3.29 |
| madmom_downbeat | 26 | 25/26 | 100 | -6.37 ± 1.80 | 6.37 | 11.10 | 12.15 | 84.5 | 2 | 3 | 12 | 36 | 23 | 1.70 |
| essentia_multifeature | 26 | 24/26 | 96 | -4.95 ± 12.86 | 12.07 | 17.55 | 19.50 | 252.6 | 1 | 2 | 5 | 13 | 15 | 2.23 |
| librosa_dp | 26 | 22/26 | 88 | 11.52 ± 1.28 | 11.86 | 14.55 | 14.74 | 264.2 | 0 | 0 | 0 | 0 | 30 | 1.22 |

### Two-deck sync: kick flam over a 2-minute overlap (ms)
| algorithm | pairs | lock med | lock p95 | lock max | ≤1 ms % | ≤2 ms % | ≤5 ms % | ≤10 ms % | clean pairs % | wreck pairs % | one-shot med | one-shot p95 |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| oracle_onset | 90 | 0.00 | 0.00 | 0.0 | 100 | 100 | 100 | 100 | 100 | 0 | 0.00 | 211.16 |
| oracle_pulse | 90 | 0.00 | 2.99 | 18.7 | 91 | 93 | 98 | 100 | 88 | 0 | 0.00 | 214.10 |
| summit_dynamic | 90 | 0.79 | 8.09 | 618.1 | 57 | 71 | 88 | 97 | 54 | 0 | 2.07 | 221.51 |
| madmom_downbeat | 90 | 3.75 | 9.46 | 640.2 | 13 | 26 | 67 | 96 | 0 | 2 | 59.24 | 221.13 |
| madmom_dbn | 90 | 3.28 | 12.89 | 619.8 | 14 | 28 | 68 | 93 | 1 | 2 | 60.53 | 237.58 |
| beat_this | 90 | 7.24 | 28.85 | 986.5 | 6 | 11 | 38 | 61 | 0 | 1 | 90.56 | 291.67 |
| essentia_multifeature | 90 | 11.56 | 34.94 | 597.8 | 5 | 17 | 29 | 46 | 0 | 20 | 102.62 | 227.43 |
| sbt | 90 | 0.05 | 43.97 | 626.4 | 87 | 87 | 88 | 88 | 73 | 11 | 0.23 | 217.26 |
| beatnet | 90 | 6.93 | 45.13 | 454.5 | 7 | 13 | 33 | 65 | 0 | 4 | 90.14 | 242.61 |
| summit_auto | 90 | 0.88 | 198.42 | 596.3 | 54 | 69 | 80 | 86 | 56 | 16 | 0.94 | 226.83 |
| oracle_const | 90 | 0.00 | 212.52 | 591.8 | 57 | 57 | 58 | 59 | 56 | 44 | 0.00 | 212.52 |
| summit_constant | 90 | 0.93 | 223.56 | 596.3 | 52 | 64 | 70 | 71 | 56 | 32 | 0.93 | 223.54 |
| essentia_degara | 90 | 6.55 | 233.59 | 623.9 | 8 | 21 | 41 | 66 | 0 | 11 | 103.06 | 229.52 |
| librosa_dp | 90 | 2.59 | 237.21 | 622.8 | 20 | 42 | 72 | 79 | 34 | 24 | 70.81 | 238.62 |

### Literature metrics, downbeats, tempo
| algorithm | F | CMLt | AMLt | downbeat F | tempo curve err % (med) | (p95) | med err vs pulse (ms) | s / track |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| oracle_onset | 1.000 | 1.000 | 1.000 | 1.00 | 0.000 | 0.00 | 0.00 | – |
| sbt | 0.984 | 0.977 | 0.977 | 0.82 | 0.000 | 0.00 | 0.21 | – |
| oracle_pulse | 1.000 | 1.000 | 1.000 | 1.00 | 0.000 | 0.00 | 0.00 | – |
| oracle_const | 0.821 | 0.841 | 0.847 | 0.77 | 0.000 | 0.00 | 0.00 | – |
| summit_auto | 0.901 | 0.842 | 0.922 | 0.81 | 0.000 | 0.00 | 1.92 | 1.5 |
| summit_constant | 0.832 | 0.778 | 0.858 | 0.71 | 0.000 | 0.00 | 1.92 | 1.3 |
| madmom_dbn | 0.970 | 0.914 | 0.991 | – | 0.211 | 0.32 | 2.63 | 66.8 |
| beat_this | 0.987 | 0.964 | 0.974 | 0.73 | 0.266 | 0.86 | 6.12 | 20.3 |
| essentia_degara | 0.934 | 0.880 | 0.987 | – | 0.288 | 0.86 | 4.44 | 1.5 |
| summit_dynamic | 0.957 | 0.895 | 0.972 | 0.89 | 0.001 | 0.00 | 2.89 | 1.4 |
| beatnet | 0.948 | 0.853 | 0.968 | 0.22 | 0.266 | 0.82 | 11.00 | 5.7 |
| madmom_downbeat | 0.982 | 0.951 | 0.989 | 0.45 | 0.211 | 0.35 | 6.37 | 72.9 |
| essentia_multifeature | 0.969 | 0.913 | 0.990 | – | 0.255 | 0.50 | 12.07 | 12.1 |
| librosa_dp | 0.890 | 0.808 | 0.918 | – | 0.054 | 0.23 | 11.86 | 16.3 |

## Per track: median |error| ms / share of beats ≤ 1 ms (metrical level if not ok)
| track | bpm | beat_this | beatnet | essentia_degara | essentia_multifeature | librosa_dp | madmom_dbn | madmom_downbeat | oracle_const | oracle_pulse | sbt | summit_auto | summit_constant | summit_dynamic |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| s01_const_edm | 128.0 | 6.20 / 6 | 11.20 / 0 | 8.39 / 6 | 8.39 / 6 | 12.70 / 0 | 2.45 / 13 | 3.70 / 13 | 0.00 / 100 | 0.00 / 100 | 0.41 / 100 | 0.17 / 100 | 0.17 / 100 | 1.81 / 33 |
| s02_breakdown | 127.9 | 5.29 / 10 | 13.65 / 1 | 5.00 / 10 | 8.45 / 1 | 12.04 / 1 | 2.92 / 18 | 7.35 / 3 | 0.00 / 100 | 0.00 / 100 | 0.45 / 100 | 0.70 / 67 | 0.70 / 67 | 1.25 / 3 |
| s03_ramp | 126.5 | 9.14 / 5 | 10.39 / 2 | 6.38 / 7 | 6.38 / 7 | 12.75 / 0 | 2.67 / 22 | 6.30 / 4 | **lost** | 0.00 / 100 | 0.43 / 100 | 5.34 / 6 | **lost** | 5.34 / 6 |
| s04_live_rock | 117.7 | 17.83 / 0 | 11.91 / 0 | 5.90 / 8 | 19.01 / 0 | 14.11 / 0 | 2.50 / 18 | 7.17 / 3 | 58.17 / 0 | 2.75 / 16 | 0.47 / 99 | **double** | **double** | 3.58 / 16 |
| s05_live_tight | 96.1 | 5.57 / 7 | 13.79 / 0 | 5.15 / 13 | 5.15 / 13 | 14.30 / 0 | 2.53 / 20 | 6.53 / 3 | 20.71 / 3 | 0.96 / 52 | 0.47 / 94 | 18.95 / 4 | 18.95 / 4 | 2.97 / 18 |
| s06_rubato | 104.4 | 5.61 / 13 | 14.04 / 2 | 5.88 / 8 | 20.01 / 0 | 13.94 / 0 | 2.60 / 21 | 7.29 / 1 | **lost** | 3.13 / 18 | 0.44 / 95 | **double** | **double** | 3.98 / 17 |
| s07_swing_synco | 100.0 | 1.10 / 0 | 1.10 / 0 | 12.32 / 2 | 7.06 / 4 | 16.32 / 0 | 8.90 / 0 | **double** | 0.00 / 100 | 0.00 / 100 | 0.36 / 100 | 0.32 / 100 | 0.32 / 100 | 1.38 / 38 |
| s08_halftime_step | 140.0 | 8.57 / 12 | 11.43 / 5 | 7.57 / 4 | 7.57 / 4 | 13.02 / 0 | 2.86 / 14 | 5.71 / 3 | **lost** | 0.00 / 100 | 0.41 / 87 | 1.53 / 35 | 1.53 / 35 | 2.48 / 2 |
| s09_soft_sidechain | 122.0 | 5.58 / 10 | 10.49 / 6 | **offbeat** | 23.10 / 0 | **offbeat** | 4.59 / 15 | 3.93 / 19 | 0.00 / 100 | 0.00 / 100 | 31.05 / 0 | 1.68 / 28 | 1.68 / 28 | 2.68 / 0 |
| s10_sparse_intro | 174.0 | 7.59 / 6 | **half_odd** | **half_odd** | **half_odd** | **half_odd** | **half_odd** | 8.28 / 0 | 0.00 / 100 | 0.00 / 100 | 0.44 / 95 | **half_odd** | **half_odd** | **half_odd** |
| syn_breakdown_126 | 126.0 | 9.05 / 6 | 10.00 / 4 | 3.61 / 14 | 11.76 / 0 | 12.00 / 0 | 2.86 / 23 | 6.67 / 3 | 0.00 / 100 | 0.00 / 100 | 0.20 / 100 | 1.78 / 0 | 1.78 / 0 | 2.47 / 0 |
| syn_codec_aac_apple | 128.0 | 6.12 / 6 | 10.13 / 1 | 4.46 / 10 | 12.08 / 0 | 11.43 / 0 | 2.63 / 13 | 5.13 / 3 | 0.00 / 100 | 0.00 / 100 | 0.21 / 100 | 1.92 / 0 | 1.92 / 0 | 2.97 / 0 |
| syn_codec_aac_ffmpeg | 128.0 | 6.12 / 6 | 10.13 / 1 | 4.44 / 10 | 12.10 / 0 | 11.49 / 0 | 2.63 / 13 | 5.13 / 1 | 0.00 / 100 | 0.00 / 100 | 0.20 / 100 | 1.91 / 0 | 1.91 / 0 | 2.96 / 0 |
| syn_codec_aiff | 128.0 | 6.12 / 6 | 10.13 / 0 | 4.42 / 11 | 12.08 / 0 | 11.43 / 0 | 2.63 / 13 | 5.13 / 3 | 0.00 / 100 | 0.00 / 100 | 0.21 / 100 | 1.92 / 0 | 1.92 / 0 | 2.97 / 0 |
| syn_codec_alac | 128.0 | 6.12 / 6 | 10.13 / 0 | 4.42 / 11 | 12.08 / 0 | 11.43 / 0 | 2.63 / 13 | 5.13 / 3 | 0.00 / 100 | 0.00 / 100 | 0.21 / 100 | 1.92 / 0 | 1.92 / 0 | 2.97 / 0 |
| syn_codec_mp3lame | 128.0 | 6.12 / 6 | 10.13 / 1 | 4.61 / 9 | 12.06 / 0 | 11.43 / 0 | 2.63 / 13 | 5.13 / 3 | 0.00 / 100 | 0.00 / 100 | 0.20 / 100 | 1.92 / 0 | 1.92 / 0 | 2.97 / 0 |
| syn_const_12793 | 127.9 | 6.10 / 9 | 11.02 / 1 | 4.27 / 10 | 12.62 / 0 | 11.46 / 0 | 2.50 / 20 | 6.90 / 0 | 0.00 / 100 | 0.00 / 100 | 0.20 / 100 | 1.86 / 0 | 1.86 / 0 | 2.89 / 0 |
| syn_const_128 | 128.0 | 6.12 / 6 | 10.13 / 0 | 4.42 / 11 | 12.08 / 0 | 11.43 / 0 | 2.63 / 13 | 5.13 / 3 | 0.00 / 100 | 0.00 / 100 | 0.21 / 100 | 1.92 / 0 | 1.92 / 0 | 2.97 / 0 |
| syn_const_174 | 174.0 | 5.86 / 7 | **half** | **half_odd** | **half_odd** | **half_odd** | 2.41 / 17 | 7.24 / 0 | 0.00 / 100 | 0.00 / 100 | 0.39 / 100 | **half** | **half** | **half** |
| syn_halftime_140 | 140.0 | **half** | **half** | 3.29 / 17 | 18.89 / 0 | **double** | **half** | 7.14 / 0 | 0.00 / 100 | 0.00 / 100 | 0.23 / 100 | 0.96 / 100 | 0.96 / 100 | 1.34 / 37 |
| syn_live_wander | 118.9 | 12.69 / 2 | 12.05 / 1 | 4.42 / 12 | 11.87 / 0 | 11.42 / 0 | 2.45 / 21 | 6.03 / 3 | **lost** | 0.00 / 100 | 0.21 / 99 | 3.52 / 13 | **lost** | 3.52 / 13 |
| syn_offbeat_trap | 124.0 | 10.97 / 4 | 10.97 / 3 | 4.31 / 10 | 4.31 / 10 | 11.39 / 0 | 2.58 / 23 | 6.45 / 5 | 0.00 / 100 | 0.00 / 100 | 0.21 / 100 | 1.11 / 0 | 1.11 / 0 | 2.23 / 0 |
| syn_pickup_122 | 122.0 | 12.51 / 1 | 11.75 / 1 | 4.39 / 9 | 11.56 / 0 | 11.47 / 0 | 2.51 / 20 | 6.67 / 1 | 0.00 / 100 | 0.00 / 100 | 0.21 / 100 | 1.93 / 22 | 1.93 / 22 | 2.89 / 0 |
| syn_ramp_100_140 | 121.6 | 8.76 / 7 | 11.85 / 3 | 4.44 / 9 | 4.44 / 9 | 11.86 / 0 | 2.29 / 21 | 5.24 / 6 | **lost** | 0.00 / 100 | 0.21 / 100 | 6.08 / 6 | **lost** | 6.08 / 6 |
| syn_step_120_132 | 132.0 | 10.91 / 6 | 14.55 / 10 | 3.48 / 14 | 12.78 / 0 | 11.44 / 0 | 0.91 / 58 | 10.00 / 3 | **lost** | 0.00 / 100 | 0.20 / 91 | 1.96 / 0 | 1.96 / 0 | 2.78 / 0 |
| syn_waltz_150 | 150.0 | 0.00 / 97 | 0.00 / 63 | 3.54 / 16 | 11.16 / 0 | 11.52 / 0 | 0.00 / 100 | 10.00 / 0 | 0.00 / 100 | 0.00 / 100 | 0.15 / 100 | 0.83 / 100 | 0.83 / 100 | 1.83 / 32 |

## Failure cases
- **beat_this**: `s01_const_edm` (p95 15.1 ms, bias +5.1 ms, drifts over 12.5 ms); `s02_breakdown` (p95 13.2 ms, drifts over 10.9 ms); `s03_ramp` (p95 39.6 ms, drifts over 51.8 ms); `s04_live_rock` (p95 31.1 ms, bias +17.8 ms, drifts over 16.4 ms); `s05_live_tight` (p95 15.2 ms); `s06_rubato` (p95 17.3 ms, drifts over 16.2 ms); `s07_swing_synco` (p95 18.9 ms, drifts over 20.0 ms); `s08_halftime_step` (p95 17.6 ms, bias +5.7 ms, drifts over 17.1 ms); `s09_soft_sidechain` (p95 14.8 ms, drifts over 13.6 ms); `s10_sparse_intro` (p95 20.0 ms, drifts over 34.5 ms); `syn_breakdown_126` (p95 20.5 ms, bias +9.0 ms, drifts over 13.3 ms); `syn_codec_aac_apple` (p95 16.1 ms); `syn_codec_aac_ffmpeg` (p95 16.1 ms); `syn_codec_aiff` (p95 16.1 ms); `syn_codec_alac` (p95 16.1 ms); `syn_codec_mp3lame` (p95 16.1 ms); `syn_const_12793` (p95 16.1 ms, bias +5.0 ms); `syn_const_128` (p95 16.1 ms); `syn_const_174` (p95 14.8 ms, drifts over 10.3 ms); `syn_halftime_140` (level **half**); `syn_live_wander` (p95 24.0 ms, bias +12.0 ms, drifts over 29.9 ms); `syn_offbeat_trap` (p95 20.6 ms, bias +11.0 ms); `syn_pickup_122` (p95 22.3 ms, bias +12.5 ms); `syn_ramp_100_140` (p95 42.0 ms, drifts over 69.4 ms); `syn_step_120_132` (p95 20.0 ms, bias +10.9 ms, drifts over 20.0 ms)
- **beatnet**: `s01_const_edm` (p95 21.2 ms, bias -11.2 ms); `s02_breakdown` (p95 24.4 ms, bias -12.6 ms, drifts over 30.8 ms); `s03_ramp` (p95 20.2 ms, bias -10.4 ms, drifts over 10.8 ms); `s04_live_rock` (p95 20.8 ms, bias -11.9 ms); `s05_live_tight` (p95 23.9 ms, bias -13.8 ms); `s06_rubato` (p95 22.4 ms, bias -14.0 ms, drifts over 12.4 ms); `s07_swing_synco` (p95 21.1 ms); `s08_halftime_step` (hit 72 %, p95 22.9 ms, bias -11.4 ms, drifts over 17.1 ms); `s09_soft_sidechain` (p95 22.6 ms, bias -9.8 ms, drifts over 14.8 ms); `s10_sparse_intro` (level **half_odd**); `syn_breakdown_126` (p95 20.5 ms, bias -9.0 ms, drifts over 20.5 ms); `syn_codec_aac_apple` (p95 20.1 ms, bias -10.1 ms); `syn_codec_aac_ffmpeg` (p95 20.1 ms, bias -10.1 ms); `syn_codec_aiff` (p95 20.1 ms, bias -10.1 ms); `syn_codec_alac` (p95 20.1 ms, bias -10.1 ms); `syn_codec_mp3lame` (p95 20.1 ms, bias -10.1 ms); `syn_const_12793` (p95 20.1 ms, bias -11.0 ms); `syn_const_128` (p95 20.1 ms, bias -10.1 ms); `syn_const_174` (level **half**); `syn_halftime_140` (level **half**); `syn_live_wander` (p95 21.6 ms, bias -12.0 ms, drifts over 12.1 ms); `syn_offbeat_trap` (p95 20.6 ms, bias -11.0 ms); `syn_pickup_122` (p95 20.9 ms, bias -11.8 ms); `syn_ramp_100_140` (p95 21.2 ms, bias -11.8 ms, drifts over 12.0 ms); `syn_step_120_132` (p95 20.0 ms, bias -14.5 ms, drifts over 20.0 ms); `syn_waltz_150` (p95 20.0 ms, drifts over 20.0 ms)
- **essentia_degara**: `s01_const_edm` (p95 17.4 ms, bias +7.9 ms); `s02_breakdown` (p95 13.7 ms, drifts over 14.0 ms); `s03_ramp` (p95 15.5 ms, bias +6.4 ms, drifts over 14.5 ms); `s04_live_rock` (p95 15.8 ms, bias +5.1 ms, drifts over 16.4 ms); `s05_live_tight` (p95 14.1 ms, drifts over 13.0 ms); `s06_rubato` (p95 17.5 ms); `s07_swing_synco` (p95 22.0 ms, bias +12.3 ms); `s08_halftime_step` (p95 14.6 ms, bias +7.3 ms); `s09_soft_sidechain` (level **offbeat**); `s10_sparse_intro` (level **half_odd**); `syn_breakdown_126` (p95 10.9 ms, drifts over 14.5 ms); `syn_codec_aac_apple` (p95 12.6 ms); `syn_codec_aac_ffmpeg` (p95 12.6 ms); `syn_codec_aiff` (p95 12.6 ms, drifts over 10.2 ms); `syn_codec_alac` (p95 12.6 ms, drifts over 10.2 ms); `syn_codec_mp3lame` (p95 12.8 ms); `syn_const_12793` (p95 11.7 ms); `syn_const_128` (p95 12.6 ms, drifts over 10.2 ms); `syn_const_174` (level **half_odd**); `syn_live_wander` (p95 12.6 ms, drifts over 12.9 ms); `syn_offbeat_trap` (p95 11.7 ms); `syn_pickup_122` (p95 12.0 ms); `syn_ramp_100_140` (p95 12.8 ms, drifts over 13.8 ms); `syn_step_120_132` (p95 10.3 ms, drifts over 10.0 ms)
- **essentia_multifeature**: `s01_const_edm` (p95 17.4 ms, bias +7.9 ms); `s02_breakdown` (p95 17.7 ms, bias +8.2 ms, drifts over 22.5 ms); `s03_ramp` (p95 15.5 ms, bias +6.4 ms, drifts over 14.5 ms); `s04_live_rock` (p95 25.4 ms, bias +19.0 ms); `s05_live_tight` (p95 14.1 ms, drifts over 13.0 ms); `s06_rubato` (p95 26.6 ms, bias +19.8 ms); `s07_swing_synco` (p95 13.9 ms); `s08_halftime_step` (p95 14.6 ms, bias +7.3 ms); `s09_soft_sidechain` (p95 32.6 ms, bias -21.9 ms, drifts over 50.5 ms); `s10_sparse_intro` (level **half_odd**); `syn_breakdown_126` (p95 17.0 ms, bias -11.6 ms, drifts over 10.2 ms); `syn_codec_aac_apple` (p95 17.6 ms, bias -12.0 ms); `syn_codec_aac_ffmpeg` (p95 17.6 ms, bias -12.1 ms); `syn_codec_aiff` (p95 17.6 ms, bias -12.0 ms); `syn_codec_alac` (p95 17.6 ms, bias -12.0 ms); `syn_codec_mp3lame` (p95 17.5 ms, bias -12.0 ms); `syn_const_12793` (p95 18.4 ms, bias -12.6 ms); `syn_const_128` (p95 17.6 ms, bias -12.0 ms); `syn_const_174` (level **half_odd**); `syn_halftime_140` (p95 26.2 ms, bias +18.9 ms); `syn_live_wander` (p95 17.7 ms, bias -11.9 ms); `syn_offbeat_trap` (p95 11.7 ms); `syn_pickup_122` (p95 17.6 ms, bias -11.6 ms); `syn_ramp_100_140` (p95 12.8 ms, drifts over 13.8 ms); `syn_step_120_132` (p95 18.5 ms, bias -12.7 ms); `syn_waltz_150` (p95 19.5 ms, bias -11.2 ms)
- **librosa_dp**: `s01_const_edm` (p95 14.6 ms, bias +12.7 ms); `s02_breakdown` (p95 61.7 ms, bias +12.0 ms, drifts over 59.0 ms); `s03_ramp` (p95 15.5 ms, bias +12.8 ms); `s04_live_rock` (p95 16.9 ms, bias +14.1 ms); `s05_live_tight` (p95 17.2 ms, bias +14.3 ms); `s06_rubato` (p95 16.8 ms, bias +13.9 ms); `s07_swing_synco` (p95 20.6 ms, bias +16.3 ms); `s08_halftime_step` (p95 22.1 ms, bias +12.9 ms); `s09_soft_sidechain` (level **offbeat**); `s10_sparse_intro` (level **half_odd**); `syn_breakdown_126` (p95 21.8 ms, bias +12.0 ms, drifts over 12.9 ms); `syn_codec_aac_apple` (p95 14.0 ms, bias +11.4 ms); `syn_codec_aac_ffmpeg` (p95 14.1 ms, bias +11.5 ms); `syn_codec_aiff` (p95 14.0 ms, bias +11.4 ms); `syn_codec_alac` (p95 14.0 ms, bias +11.4 ms); `syn_codec_mp3lame` (p95 14.0 ms, bias +11.4 ms); `syn_const_12793` (p95 14.1 ms, bias +11.5 ms); `syn_const_128` (p95 14.0 ms, bias +11.4 ms); `syn_const_174` (level **half_odd**); `syn_halftime_140` (level **double**); `syn_live_wander` (p95 14.1 ms, bias +11.4 ms); `syn_offbeat_trap` (p95 14.3 ms, bias +11.4 ms); `syn_pickup_122` (p95 14.1 ms, bias +11.5 ms); `syn_ramp_100_140` (hit 72 %, p95 109.0 ms, bias +11.1 ms, drifts over 126.0 ms); `syn_step_120_132` (p95 14.0 ms, bias +11.4 ms); `syn_waltz_150` (p95 14.1 ms, bias +11.5 ms)
- **madmom_dbn**: `s02_breakdown` (p95 15.8 ms, drifts over 17.0 ms); `s07_swing_synco` (bias +8.9 ms); `s10_sparse_intro` (level **half_odd**); `syn_halftime_140` (level **half**)
- **madmom_downbeat**: `s02_breakdown` (p95 12.7 ms, bias -6.9 ms, drifts over 12.5 ms); `s03_ramp` (p95 10.9 ms, bias -6.3 ms); `s04_live_rock` (p95 12.7 ms, bias -7.2 ms); `s05_live_tight` (p95 11.8 ms, bias -6.5 ms); `s06_rubato` (p95 11.9 ms, bias -7.3 ms); `s07_swing_synco` (level **double**); `s08_halftime_step` (p95 11.4 ms, bias -5.7 ms); `s09_soft_sidechain` (p95 12.6 ms); `s10_sparse_intro` (p95 18.8 ms, bias -8.3 ms, drifts over 28.3 ms); `syn_breakdown_126` (p95 11.4 ms, bias -6.7 ms); `syn_codec_aac_apple` (p95 10.1 ms, bias -5.1 ms); `syn_codec_aac_ffmpeg` (p95 10.1 ms, bias -5.1 ms); `syn_codec_aiff` (p95 10.1 ms, bias -5.1 ms); `syn_codec_alac` (p95 10.1 ms, bias -5.1 ms); `syn_codec_mp3lame` (p95 10.1 ms, bias -5.1 ms); `syn_const_12793` (p95 11.6 ms, bias -6.9 ms); `syn_const_128` (p95 10.1 ms, bias -5.1 ms); `syn_const_174` (p95 11.7 ms, bias -7.2 ms); `syn_halftime_140` (p95 11.4 ms, bias -7.1 ms); `syn_live_wander` (p95 10.5 ms, bias -6.0 ms); `syn_offbeat_trap` (p95 11.6 ms, bias -6.5 ms); `syn_pickup_122` (p95 11.1 ms, bias -6.7 ms); `syn_ramp_100_140` (p95 10.0 ms, bias -5.2 ms); `syn_step_120_132` (p95 10.0 ms, bias -10.0 ms); `syn_waltz_150` (p95 10.0 ms, bias -10.0 ms)
- **sbt**: `s08_halftime_step` (p95 142.5 ms, drifts over 142.9 ms); `s09_soft_sidechain` (p95 62.3 ms, bias +30.9 ms, drifts over 52.8 ms)
- **summit_auto**: `s04_live_rock` (level **double**); `s05_live_tight` (p95 56.7 ms, bias +18.9 ms, drifts over 63.3 ms); `s06_rubato` (level **double**); `s08_halftime_step` (p95 140.2 ms, drifts over 144.6 ms); `s10_sparse_intro` (level **half_odd**); `syn_const_174` (level **half**); `syn_live_wander` (p95 10.3 ms); `syn_ramp_100_140` (p95 118.8 ms, bias -5.6 ms); `syn_step_120_132` (hit 79 %, p95 92.9 ms)
- **summit_constant**: `s03_ramp` (level **lost**); `s04_live_rock` (level **double**); `s05_live_tight` (p95 56.7 ms, bias +18.9 ms, drifts over 63.3 ms); `s06_rubato` (level **double**); `s08_halftime_step` (p95 140.2 ms, drifts over 144.6 ms); `s10_sparse_intro` (level **half_odd**); `syn_const_174` (level **half**); `syn_live_wander` (level **lost**); `syn_ramp_100_140` (level **lost**); `syn_step_120_132` (hit 79 %, p95 92.9 ms)
- **summit_dynamic**: `s02_breakdown` (p95 17.6 ms, drifts over 19.6 ms); `s06_rubato` (p95 10.6 ms); `s08_halftime_step` (p95 122.8 ms, drifts over 10.3 ms); `s10_sparse_intro` (level **half_odd**); `syn_const_174` (level **half**); `syn_live_wander` (p95 10.3 ms); `syn_ramp_100_140` (p95 118.8 ms, bias -5.6 ms)

## Tracks
| id | group | bpm | beats | trusted onsets | what |
|---|--:|--:|--:|--:|--:|
| s01_const_edm | synth-A | 128.00 | 190 | 190 |  Constant 128.00 BPM. Kick on every beat, clap layered on 2 and 4, bass and hats on the offbeat. |
| s02_breakdown | synth-A | 127.93 | 211 | 171 |  Constant 127.93 BPM: rounding to 128 drifts 26 ms over the track. Beatless intro, 32-beat breakdown. |
| s03_ramp | synth-A | 126.51 | 209 | 209 |  Linear tempo ramp 120 -> 132 BPM. No constant grid fits; a piecewise-constant grid with markers every N beats has a sawtooth error. |
| s04_live_rock | synth-A | 117.69 | 215 | 215 |  Live-drummer model: kick 1/3, snare 2/4, 8th hats, ghost kicks on the 'and' of 2. Tempo wanders +-2.5 %; each hit is N(0, 4 ms) around the pulse. `pulse` != `on |
| s05_live_tight | synth-A | 96.10 | 175 | 175 |  Tight session drummer to a loose click: +-0.8 % wander, 1.5 ms jitter, tom fills every 8 bars (16ths). |
| s06_rubato | synth-A | 104.41 | 187 | 187 |  Loose band: +-4 % wander, 5 ms jitter, a ritardando at 60-64 s into a 1.37-beat hold, then a tempo. The beat count across the hold is not an integer: a grid mus |
| s07_swing_synco | synth-A | 100.00 | 165 | 145 |  Constant 100 BPM. More kick energy off the beat than on it (traps: phase off by half a beat, or locking to the swung 16th). Claps are 3 bursts 9 ms apart: the t |
| s08_halftime_step | synth-A | 140.00 | 239 | 223 |  140 BPM with a half-time section (the grid must NOT halve), then abrupt 140 -> 105 -> 140 BPM steps on downbeats. |
| s09_soft_sidechain | synth-A | 122.00 | 201 | 169 |  Constant 122 BPM. No transient on the beat is sharper than the offbeat ones: an attack-seeking refiner snaps half a beat off, and a peak-seeking one lands 6+ ms |
| s10_sparse_intro | synth-A | 174.00 | 259 | 243 |  Constant 174 BPM two-step. Octave trap (87), beat 3 is silent, intro has transients that are not beats. |
| syn_breakdown_126 | synth-C | 126.00 | 503 | 503 |  two drumless breakdowns (32 and 48 beats) |
| syn_codec_aac_apple | synth-C | 128.00 | 511 | 511 |  syn_const_128 through aac_apple (decoder offset check) |
| syn_codec_aac_ffmpeg | synth-C | 128.00 | 511 | 511 |  syn_const_128 through aac_ffmpeg (decoder offset check) |
| syn_codec_aiff | synth-C | 128.00 | 511 | 511 |  syn_const_128 through aiff (decoder offset check) |
| syn_codec_alac | synth-C | 128.00 | 511 | 511 |  syn_const_128 through alac (decoder offset check) |
| syn_codec_mp3lame | synth-C | 128.00 | 511 | 511 |  syn_const_128 through mp3lame (decoder offset check) |
| syn_const_12793 | synth-C | 127.93 | 895 | 895 |  constant 127.93 for 7 min: 0.01 BPM error = 14 ms of drift by the end |
| syn_const_128 | synth-C | 128.00 | 511 | 511 |  constant 128.00, four on the floor |
| syn_const_174 | synth-C | 174.00 | 695 | 695 |  174 DnB-ish: kick on 1 and 3 only |
| syn_halftime_140 | synth-C | 140.00 | 559 | 559 |  half-time 140: kick on 1, snare on 3 |
| syn_live_wander | synth-C | 118.92 | 520 | 520 |  live drummer: ±3 % tempo wander, 4 ms rms hit jitter |
| syn_offbeat_trap | synth-C | 124.00 | 495 | 495 |  quiet kick on the beat, loud hat on the off-beat |
| syn_pickup_122 | synth-C | 122.00 | 480 | 480 |  starts at 3.9 s on beat 4 (pickup) |
| syn_ramp_100_140 | synth-C | 121.55 | 478 | 478 |  continuous accelerando 100 → 140 |
| syn_step_120_132 | synth-C | 132.00 | 451 | 451 |  tempo step 120 → 132 after 48 bars |
| syn_waltz_150 | synth-C | 150.00 | 599 | 599 |  3/4 at 150 |
