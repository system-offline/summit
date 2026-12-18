# Beat lab leaderboard
Generated 2026-12-18 05:30 by `beatlab/eval/run.sh` (3 s). 44 tracks: 18 real, 26 synthetic (Lab A `s*`, Lab C `syn_*`). All times are on the `summit_codec` decode timeline (what the engine plays); every algorithm was fed that PCM, so no decoder priming or encoder delay is in these numbers.
How to read it:

- **Error** = grid line − truth beat, in ms, at each truth beat (the onset start of the drum hit where Lab A trusts it, else the smooth pulse). `hit` = share of truth beats with a grid line within ¼ beat. `bias` = median signed error (a convention offset if it is the same on every track; `±` is its spread across tracks, which is what turns into flam). `med / p95 / p99 / max` = absolute error over hit beats, median of the per-track values (max: worst track). `≤x ms` = share of **all** truth beats within x ms (misses count against).
- **wander** = p95 of how far the 16-beat rolling median error strays from the track's bias (drift in and out), ms.
- **level** = tracks where the grid is at the right metrical level and phase / all; the rest are listed under failure cases (double, half, offbeat, lost…).
- **two-deck sync** = each track as master against up to 4 partners within ±12 % tempo, both grids from the same algorithm, 2-minute overlap; the flam is the distance between the two tracks' true kicks as heard. `lock`: continuous beat sync on the grids. `one-shot`: tempo matched and beats aligned once at the mix-in, then left alone. `clean` = share of pairs whose p95 flam ≤ 5 ms; `wreck` = share whose median flam > 20 ms.
- `oracle_onset` = the truth itself; `oracle_pulse` = the smooth truth pulse (a perfect smooth grid: its error is the drummer's microtiming); `oracle_const` = the best possible single-tempo grid (the ceiling for any static grid).
- F, CMLt, AMLt: the literature's metrics (mir_eval, ±70 ms / ±17.5 %), for comparison; they saturate long before a grid is DJ-usable.

## Real tracks: 18 tracks
### Per-beat phase error (ms)
| algorithm | n | level ok | hit % | bias ± sd | med | p95 | p99 | max | ≤0.5 ms % | ≤1 ms % | ≤2 ms % | ≤5 ms % | ≤1 ms % (bias removed) | wander |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| oracle_onset | 18 | 18/18 | 100 | 0.00 ± 0.00 | 0.00 | 0.00 | 0.00 | 0.0 | 100 | 100 | 100 | 100 | 100 | 0.00 |
| sbt | 18 | 15/18 | 85 | 0.07 ± 23.71 | 0.58 | 31.99 | 94.80 | 185.8 | 42 | 54 | 61 | 68 | 56 | 0.84 |
| sbt_auto | 18 | 14/18 | 83 | 0.08 ± 4.03 | 0.57 | 22.34 | 95.77 | 185.8 | 42 | 53 | 60 | 67 | 56 | 0.63 |
| oracle_pulse | 18 | 18/18 | 100 | -0.01 ± 0.86 | 1.40 | 12.56 | 24.50 | 120.0 | 33 | 44 | 56 | 73 | 43 | 1.42 |
| sbt_pulse | 18 | 15/18 | 85 | 0.16 ± 25.25 | 2.50 | 31.49 | 94.63 | 185.8 | 20 | 31 | 43 | 58 | 35 | 2.55 |
| summit_dynamic | 18 | 14/18 | 82 | 1.95 ± 2.46 | 3.10 | 12.80 | 55.61 | 175.0 | 8 | 14 | 28 | 54 | 20 | 3.29 |
| madmom_dbn | 18 | 14/18 | 80 | 2.58 ± 45.07 | 3.07 | 12.36 | 54.63 | 205.1 | 7 | 13 | 26 | 57 | 16 | 2.50 |
| madmom_downbeat | 18 | 14/18 | 81 | -1.71 ± 28.78 | 3.88 | 11.93 | 68.19 | 203.7 | 6 | 12 | 23 | 51 | 15 | 3.57 |
| sbt_static | 18 | 6/18 | 69 | -1.56 ± 34.26 | 43.00 | 93.90 | 102.69 | 192.2 | 8 | 10 | 14 | 22 | 16 | 30.65 |
| oracle_const | 18 | 4/18 | 70 | -1.58 ± 17.41 | 52.04 | 100.63 | 103.34 | 197.2 | 7 | 10 | 13 | 17 | 11 | 84.11 |
| summit_auto | 18 | 13/18 | 81 | 2.96 ± 6.55 | 5.10 | 63.18 | 97.18 | 204.2 | 4 | 8 | 18 | 48 | 23 | 15.41 |
| essentia_degara | 18 | 16/18 | 87 | 3.99 ± 3.88 | 5.93 | 18.94 | 93.41 | 201.5 | 4 | 7 | 15 | 35 | 10 | 4.09 |
| summit_constant | 18 | 11/18 | 76 | 3.12 ± 9.37 | 6.14 | 86.40 | 101.94 | 204.2 | 3 | 6 | 15 | 42 | 22 | 51.45 |
| beat_this | 18 | 14/18 | 83 | 5.85 ± 4.55 | 9.04 | 28.60 | 60.65 | 204.4 | 2 | 5 | 11 | 25 | 8 | 8.08 |
| rekordbox | 18 | 5/18 | 48 | 6.64 ± 54.35 | 52.23 | 99.54 | 102.39 | 191.6 | 3 | 5 | 7 | 11 | 6 | 64.73 |
| beatnet | 18 | 16/18 | 79 | -7.12 ± 3.09 | 9.82 | 32.18 | 56.74 | 153.4 | 2 | 5 | 10 | 24 | 7 | 5.90 |
| essentia_multifeature | 18 | 15/18 | 87 | 3.19 ± 11.85 | 9.66 | 24.38 | 82.69 | 201.5 | 2 | 5 | 9 | 22 | 10 | 4.68 |
| rekordbox_raw | 18 | 5/18 | 48 | 15.27 ± 54.92 | 52.23 | 99.54 | 102.39 | 191.6 | 3 | 4 | 6 | 8 | 6 | 64.73 |
| librosa_dp | 18 | 14/18 | 83 | 15.94 ± 32.31 | 16.28 | 21.95 | 39.81 | 189.9 | 0 | 0 | 0 | 1 | 20 | 2.33 |

### Two-deck sync: kick flam over a 2-minute overlap (ms)
| algorithm | pairs | lock med | lock p95 | lock max | ≤1 ms % | ≤2 ms % | ≤5 ms % | ≤10 ms % | clean pairs % | wreck pairs % | one-shot med | one-shot p95 |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| oracle_onset | 62 | 0.00 | 0.00 | 0.0 | 100 | 100 | 100 | 100 | 100 | 0 | 59.32 | 236.61 |
| oracle_pulse | 62 | 2.56 | 25.71 | 92.4 | 28 | 44 | 67 | 84 | 15 | 10 | 69.35 | 239.94 |
| summit_auto | 60 | 22.89 | 205.42 | 292.1 | 7 | 13 | 28 | 39 | 3 | 57 | 57.42 | 210.85 |
| summit_constant | 62 | 60.72 | 214.69 | 292.1 | 5 | 10 | 21 | 28 | 3 | 77 | 60.72 | 214.69 |
| oracle_const | 62 | 107.13 | 237.92 | 307.1 | 1 | 1 | 3 | 6 | 0 | 98 | 107.13 | 237.92 |
| essentia_multifeature | 62 | 19.81 | 253.94 | 292.1 | 4 | 6 | 17 | 33 | 0 | 52 | 109.28 | 243.80 |
| rekordbox | 62 | 123.77 | 264.38 | 306.8 | 1 | 1 | 2 | 4 | 0 | 98 | 123.31 | 263.42 |
| sbt_static | 62 | 100.07 | 265.14 | 300.3 | 4 | 7 | 14 | 20 | 0 | 87 | 100.07 | 265.14 |
| beatnet | 63 | 13.10 | 266.78 | 295.8 | 4 | 8 | 24 | 42 | 2 | 35 | 107.70 | 237.44 |
| essentia_degara | 62 | 10.28 | 278.17 | 312.7 | 6 | 10 | 26 | 49 | 2 | 27 | 92.70 | 225.45 |
| rekordbox_raw | 62 | 120.00 | 279.07 | 306.8 | 0 | 1 | 2 | 3 | 0 | 100 | 120.82 | 278.57 |
| summit_dynamic | 61 | 10.35 | 282.74 | 308.1 | 7 | 14 | 32 | 49 | 2 | 39 | 84.34 | 240.82 |
| sbt_pulse | 63 | 11.98 | 287.34 | 308.3 | 14 | 22 | 37 | 48 | 3 | 46 | 68.50 | 251.77 |
| sbt | 63 | 10.10 | 287.45 | 308.2 | 27 | 35 | 43 | 50 | 14 | 40 | 91.97 | 260.15 |
| sbt_auto | 62 | 23.54 | 287.87 | 308.2 | 26 | 33 | 41 | 44 | 15 | 44 | 98.85 | 254.59 |
| beat_this | 62 | 16.99 | 368.00 | 399.4 | 3 | 7 | 17 | 34 | 2 | 34 | 113.72 | 298.50 |
| librosa_dp | 62 | 8.51 | 397.65 | 414.6 | 9 | 18 | 37 | 54 | 8 | 35 | 86.93 | 328.16 |
| madmom_downbeat | 62 | 8.15 | 404.70 | 414.9 | 8 | 17 | 36 | 54 | 6 | 40 | 123.70 | 297.75 |
| madmom_dbn | 60 | 6.60 | 411.25 | 419.8 | 9 | 18 | 41 | 59 | 3 | 27 | 118.70 | 301.63 |

### Literature metrics, downbeats, tempo
| algorithm | F | CMLt | AMLt | downbeat F | tempo curve err % (med) | (p95) | med err vs pulse (ms) | s / track |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| oracle_onset | 0.999 | 0.999 | 0.999 | 1.00 | 0.000 | 0.31 | 0.00 | – |
| sbt | 0.740 | 0.703 | 0.814 | 0.18 | 0.402 | 5.36 | 6.31 | 1.0 |
| sbt_auto | 0.708 | 0.671 | 0.779 | – | 0.503 | 7.64 | 5.81 | 1.0 |
| oracle_pulse | 1.000 | 1.000 | 1.000 | 1.00 | 0.000 | 0.00 | 0.00 | – |
| sbt_pulse | 0.741 | 0.703 | 0.814 | 0.18 | 0.350 | 5.36 | 5.57 | 1.0 |
| summit_dynamic | 0.715 | 0.657 | 0.736 | 0.16 | 0.410 | 5.05 | 7.34 | 0.5 |
| madmom_dbn | 0.721 | 0.663 | 0.795 | – | 0.348 | 5.90 | 6.21 | 79.2 |
| madmom_downbeat | 0.713 | 0.653 | 0.783 | 0.19 | 0.333 | 7.34 | 5.52 | 55.3 |
| sbt_static | 0.531 | 0.520 | 0.625 | – | 0.461 | 4.42 | 47.39 | 1.0 |
| oracle_const | 0.479 | 0.532 | 0.544 | 1.00 | 0.477 | 4.02 | 53.96 | – |
| summit_auto | 0.675 | 0.631 | 0.668 | 0.22 | 0.411 | 4.52 | 7.79 | 0.5 |
| essentia_degara | 0.755 | 0.693 | 0.740 | – | 0.465 | 12.68 | 7.61 | 3.6 |
| summit_constant | 0.614 | 0.572 | 0.609 | 0.20 | 0.513 | 4.29 | 15.00 | 0.5 |
| beat_this | 0.726 | 0.620 | 0.740 | 0.17 | 0.631 | 39.47 | 13.09 | 27.5 |
| rekordbox | 0.380 | 0.401 | 0.594 | 0.42 | 0.458 | 4.10 | 52.23 | – |
| beatnet | 0.719 | 0.673 | 0.711 | 0.15 | 0.750 | 26.46 | 12.35 | 10.1 |
| essentia_multifeature | 0.750 | 0.687 | 0.764 | – | 0.464 | 6.78 | 10.40 | 13.1 |
| rekordbox_raw | 0.379 | 0.399 | 0.594 | 0.42 | 0.458 | 4.10 | 52.23 | – |
| librosa_dp | 0.700 | 0.589 | 0.688 | – | 0.385 | 7.18 | 17.58 | 243.5 |

## Synthetic tracks (exact truth): 26 tracks
### Per-beat phase error (ms)
| algorithm | n | level ok | hit % | bias ± sd | med | p95 | p99 | max | ≤0.5 ms % | ≤1 ms % | ≤2 ms % | ≤5 ms % | ≤1 ms % (bias removed) | wander |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| oracle_onset | 26 | 26/26 | 100 | 0.00 ± 0.00 | 0.00 | 0.00 | 0.00 | 0.0 | 100 | 100 | 100 | 100 | 100 | 0.00 |
| sbt | 26 | 26/26 | 100 | 0.03 ± 9.20 | 0.03 | 0.03 | 0.03 | 150.4 | 96 | 96 | 96 | 96 | 96 | 0.00 |
| sbt_auto | 26 | 26/26 | 100 | 0.03 ± 10.21 | 0.03 | 0.03 | 0.03 | 186.3 | 96 | 96 | 96 | 96 | 96 | 0.00 |
| oracle_pulse | 26 | 26/26 | 100 | 0.00 ± 0.15 | 0.00 | 0.00 | 0.00 | 17.9 | 90 | 92 | 94 | 98 | 92 | 0.00 |
| sbt_pulse | 26 | 26/26 | 100 | 0.03 ± 9.20 | 0.03 | 0.03 | 0.03 | 150.4 | 83 | 86 | 89 | 94 | 86 | 0.00 |
| sbt_static | 26 | 22/26 | 92 | 0.03 ± 14.75 | 0.03 | 0.06 | 0.06 | 186.3 | 71 | 71 | 71 | 72 | 72 | 0.00 |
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
| beatnet | 90 | 6.93 | 45.13 | 454.5 | 7 | 13 | 33 | 65 | 0 | 4 | 90.14 | 242.61 |
| sbt | 90 | 0.01 | 47.83 | 664.8 | 90 | 90 | 90 | 90 | 84 | 11 | 0.13 | 218.11 |
| sbt_pulse | 90 | 0.07 | 47.84 | 667.1 | 76 | 80 | 88 | 90 | 71 | 11 | 0.13 | 219.94 |
| sbt_auto | 90 | 0.01 | 52.97 | 545.8 | 90 | 90 | 90 | 90 | 84 | 11 | 0.12 | 210.66 |
| sbt_static | 90 | 0.11 | 195.38 | 538.5 | 59 | 60 | 60 | 61 | 47 | 41 | 0.11 | 195.33 |
| summit_auto | 90 | 0.88 | 198.42 | 596.3 | 54 | 69 | 80 | 86 | 56 | 16 | 0.94 | 226.83 |
| oracle_const | 90 | 0.00 | 212.52 | 591.8 | 57 | 57 | 58 | 59 | 56 | 44 | 0.00 | 212.52 |
| summit_constant | 90 | 0.93 | 223.56 | 596.3 | 52 | 64 | 70 | 71 | 56 | 32 | 0.93 | 223.54 |
| essentia_degara | 90 | 6.55 | 233.59 | 623.9 | 8 | 21 | 41 | 66 | 0 | 11 | 103.06 | 229.52 |
| librosa_dp | 90 | 2.59 | 237.21 | 622.8 | 20 | 42 | 72 | 79 | 34 | 24 | 70.81 | 238.62 |

### Literature metrics, downbeats, tempo
| algorithm | F | CMLt | AMLt | downbeat F | tempo curve err % (med) | (p95) | med err vs pulse (ms) | s / track |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| oracle_onset | 1.000 | 1.000 | 1.000 | 1.00 | 0.000 | 0.00 | 0.00 | – |
| sbt | 0.987 | 0.991 | 0.991 | 0.88 | 0.000 | 0.00 | 0.03 | 0.7 |
| sbt_auto | 0.994 | 0.990 | 0.990 | – | 0.000 | 0.00 | 0.03 | 0.7 |
| oracle_pulse | 1.000 | 1.000 | 1.000 | 1.00 | 0.000 | 0.00 | 0.00 | – |
| sbt_pulse | 0.987 | 0.991 | 0.991 | 0.88 | 0.000 | 0.00 | 0.03 | 0.7 |
| sbt_static | 0.853 | 0.867 | 0.868 | – | 0.000 | 0.00 | 0.03 | 0.7 |
| oracle_const | 0.821 | 0.841 | 0.847 | 0.77 | 0.000 | 0.00 | 0.00 | – |
| summit_auto | 0.901 | 0.842 | 0.922 | 0.81 | 0.000 | 0.00 | 1.92 | 0.8 |
| summit_constant | 0.832 | 0.778 | 0.858 | 0.71 | 0.000 | 0.00 | 1.92 | 0.8 |
| madmom_dbn | 0.970 | 0.914 | 0.991 | – | 0.211 | 0.32 | 2.63 | 66.8 |
| beat_this | 0.987 | 0.964 | 0.974 | 0.73 | 0.266 | 0.86 | 6.12 | 20.3 |
| essentia_degara | 0.934 | 0.880 | 0.987 | – | 0.288 | 0.86 | 4.44 | 1.5 |
| summit_dynamic | 0.957 | 0.895 | 0.972 | 0.89 | 0.001 | 0.00 | 2.89 | 0.8 |
| beatnet | 0.948 | 0.853 | 0.968 | 0.22 | 0.266 | 0.82 | 11.00 | 5.7 |
| madmom_downbeat | 0.982 | 0.951 | 0.989 | 0.45 | 0.211 | 0.35 | 6.37 | 72.9 |
| essentia_multifeature | 0.969 | 0.913 | 0.990 | – | 0.255 | 0.50 | 12.07 | 12.1 |
| librosa_dp | 0.890 | 0.808 | 0.918 | – | 0.054 | 0.23 | 11.86 | 16.3 |

## Per track: median |error| ms / share of beats ≤ 1 ms (metrical level if not ok)
| track | bpm | beat_this | beatnet | essentia_degara | essentia_multifeature | librosa_dp | madmom_dbn | madmom_downbeat | oracle_const | oracle_pulse | rekordbox | rekordbox_raw | sbt | sbt_auto | sbt_pulse | sbt_static | summit_auto | summit_constant | summit_dynamic |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| core1054 | 126.0 | 11.79 / 7 | 7.54 / 8 | 4.62 / 7 | 4.62 / 7 | 15.02 / 0 | 3.32 / 18 | 2.29 / 23 | **lost** | 0.37 / 64 | **lost** | **lost** | 0.88 / 53 | 0.88 / 53 | 1.36 / 34 | **lost** | 3.56 / 1 | 3.56 / 1 | 3.70 / 12 |
| core1079 | 113.2 | 9.97 / 4 | 10.21 / 5 | 6.12 / 6 | 6.12 / 6 | 15.14 / 0 | 2.78 / 14 | 5.99 / 7 | **lost** | 1.32 / 41 | 47.72 / 0 | 47.72 / 0 | 0.20 / 69 | 0.19 / 69 | 1.61 / 26 | 3.17 / 23 | 3.13 / 21 | 3.13 / 21 | 2.30 / 22 |
| core1123 | 121.6 | 10.24 / 4 | 10.90 / 3 | 7.97 / 9 | 21.08 / 1 | 16.17 / 0 | 3.01 / 15 | 5.80 / 10 | **lost** | 18.57 / 4 | **lost** | **lost** | 0.64 / 44 | 0.64 / 44 | 10.68 / 4 | **lost** | **lost** | **lost** | 3.27 / 16 |
| core1466 | 127.0 | 9.60 / 5 | 8.22 / 8 | 3.74 / 14 | 21.53 / 0 | 15.80 / 0 | 2.44 / 21 | 4.31 / 14 | 0.11 / 98 | 0.03 / 98 | **offbeat** | **offbeat** | 0.17 / 98 | 0.17 / 98 | 0.17 / 98 | 0.18 / 98 | 3.55 / 0 | 3.55 / 0 | 2.40 / 19 |
| core1547 | 130.8 | 12.49 / 0 | 9.78 / 0 | 8.73 / 0 | 21.86 / 0 | 17.96 / 0 | 3.69 / 11 | 3.70 / 11 | **lost** | 4.58 / 15 | **lost** | **lost** | 0.69 / 44 | 1.02 / 41 | 1.43 / 41 | **lost** | 6.41 / 7 | **lost** | 6.41 / 7 |
| core1705 | 96.4 | 7.97 / 9 | 16.90 / 2 | 4.88 / 7 | 5.64 / 11 | 14.15 / 0 | 2.22 / 20 | 3.02 / 18 | 0.94 / 58 | 0.91 / 58 | 0.69 / 67 | 0.69 / 67 | 3.23 / 0 | 3.23 / 0 | 5.07 / 0 | 5.50 / 0 | 1.04 / 47 | 1.04 / 47 | 2.17 / 29 |
| core2491 | 102.0 | 6.30 / 10 | 6.34 / 9 | 4.45 / 8 | 19.29 / 0 | 13.73 / 0 | 3.58 / 18 | 3.31 / 20 | **lost** | 0.31 / 94 | **offbeat** | **offbeat** | 0.79 / 85 | 0.78 / 87 | 0.79 / 85 | 0.99 / 47 | 2.64 / 0 | 2.64 / 0 | 1.24 / 19 |
| core2730 | 110.8 | **offbeat** | **offbeat** | 5.50 / 9 | **offbeat** | 11.38 / 1 | **offbeat** | **offbeat** | **lost** | 2.79 / 16 | **lost** | **lost** | **offbeat** | **offbeat** | **offbeat** | **lost** | **lost** | **lost** | **offbeat** |
| core282 | 103.6 | 4.65 / 7 | 6.55 / 5 | 9.40 / 8 | 13.21 / 0 | 16.03 / 0 | 3.08 / 14 | 2.62 / 15 | 5.03 / 6 | 1.76 / 27 | 4.38 / 14 | 28.40 / 0 | 0.15 / 87 | 0.15 / 87 | 1.40 / 27 | 5.12 / 6 | 5.32 / 11 | 5.32 / 11 | 3.47 / 21 |
| core2861 | 140.8 | 8.22 / 4 | 9.86 / 4 | 6.88 / 10 | 6.88 / 10 | 17.42 / 0 | 2.98 / 14 | 3.15 / 14 | 40.19 / 0 | 5.83 / 10 | 17.27 / 4 | 17.27 / 4 | 0.69 / 59 | 0.62 / 59 | 5.01 / 10 | 11.93 / 6 | 12.33 / 4 | 12.33 / 4 | 3.00 / 16 |
| core2863 | 165.3 | 6.80 / 7 | 10.72 / 4 | 5.10 / 12 | 5.10 / 12 | **lost** | 2.34 / 19 | 4.52 / 11 | **lost** | 5.37 / 12 | 30.62 / 2 | 30.62 / 2 | 0.52 / 58 | 0.51 / 59 | 3.38 / 13 | **lost** | **lost** | **lost** | **lost** |
| core3038 | 156.9 | 16.93 / 1 | 6.11 / 10 | 7.83 / 7 | 7.83 / 7 | 17.34 / 1 | 4.77 / 14 | 2.78 / 17 | **lost** | 1.19 / 45 | **lost** | **lost** | 0.37 / 69 | 0.37 / 69 | 0.68 / 58 | **lost** | 6.95 / 2 | 6.95 / 2 | 3.12 / 17 |
| core3039 | 145.5 | 6.49 / 9 | 7.56 / 6 | 5.58 / 9 | 5.58 / 9 | 16.94 / 1 | 3.07 / 17 | 3.09 / 15 | **lost** | 0.44 / 76 | **lost** | **lost** | 0.31 / 79 | 0.31 / 79 | 0.31 / 79 | **lost** | 2.63 / 17 | **lost** | 2.63 / 17 |
| core3043 | 132.0 | 8.11 / 9 | 6.50 / 6 | 5.73 / 3 | 20.87 / 0 | 15.85 / 2 | 2.65 / 20 | 2.33 / 20 | **lost** | 1.49 / 45 | **lost** | **lost** | 0.33 / 71 | 0.33 / 71 | 0.75 / 58 | **lost** | 3.64 / 11 | 3.64 / 11 | 2.17 / 17 |
| core3049 | 98.0 | **double** | 10.76 / 5 | **lost** | **lost** | **lost** | **double** | **offbeat** | **lost** | 11.41 / 17 | **lost** | **lost** | **offbeat** | **offbeat** | **offbeat** | **offbeat** | **lost** | **lost** | **lost** |
| core3051 | 144.7 | **half** | 11.60 / 3 | 8.21 / 4 | 8.21 / 4 | **half** | **half** | **half** | **lost** | 0.00 / 98 | **lost** | **lost** | 15.30 / 11 | **lost** | 15.43 / 10 | **lost** | 9.87 / 0 | 9.87 / 0 | 8.71 / 2 |
| core3246 | 146.4 | 5.36 / 8 | 11.14 / 6 | 5.45 / 12 | 5.45 / 12 | 17.74 / 0 | 2.93 / 15 | 6.76 / 3 | **lost** | 6.83 / 13 | **lost** | **lost** | 0.31 / 61 | 0.32 / 61 | 4.98 / 6 | **lost** | 4.89 / 8 | 47.91 / 1 | 4.89 / 8 |
| core395 | 73.0 | **double** | **lost** | **double** | **double** | **double** | **offbeat** | **double** | **lost** | 0.42 / 62 | **offbeat** | **offbeat** | **double** | **double** | **double** | **double** | **double** | **double** | **double** |
| s01_const_edm | 128.0 | 6.20 / 6 | 11.20 / 0 | 8.39 / 6 | 8.39 / 6 | 12.70 / 0 | 2.45 / 13 | 3.70 / 13 | 0.00 / 100 | 0.00 / 100 |  |  | 0.15 / 100 | 0.15 / 100 | 0.15 / 100 | 0.15 / 100 | 0.17 / 100 | 0.17 / 100 | 1.81 / 33 |
| s02_breakdown | 127.9 | 5.29 / 10 | 13.65 / 1 | 5.00 / 10 | 8.45 / 1 | 12.04 / 1 | 2.92 / 18 | 7.35 / 3 | 0.00 / 100 | 0.00 / 100 |  |  | 0.10 / 100 | 0.10 / 100 | 0.10 / 100 | 0.10 / 100 | 0.70 / 67 | 0.70 / 67 | 1.25 / 3 |
| s03_ramp | 126.5 | 9.14 / 5 | 10.39 / 2 | 6.38 / 7 | 6.38 / 7 | 12.75 / 0 | 2.67 / 22 | 6.30 / 4 | **lost** | 0.00 / 100 |  |  | 0.15 / 100 | 0.15 / 100 | 0.15 / 100 | **lost** | 5.34 / 6 | **lost** | 5.34 / 6 |
| s04_live_rock | 117.7 | 17.83 / 0 | 11.91 / 0 | 5.90 / 8 | 19.01 / 0 | 14.11 / 0 | 2.50 / 18 | 7.17 / 3 | 58.17 / 0 | 2.75 / 16 |  |  | 0.17 / 100 | 0.17 / 100 | 2.22 / 24 | 57.40 / 2 | **lost** | **lost** | 3.58 / 16 |
| s05_live_tight | 96.1 | 5.57 / 7 | 13.79 / 0 | 5.15 / 13 | 5.15 / 13 | 14.30 / 0 | 2.53 / 20 | 6.53 / 3 | 20.71 / 3 | 0.96 / 52 |  |  | 0.19 / 98 | 0.19 / 98 | 0.81 / 59 | 20.35 / 1 | 18.95 / 4 | 18.95 / 4 | 2.97 / 18 |
| s06_rubato | 104.4 | 5.61 / 13 | 14.04 / 2 | 5.88 / 8 | 20.01 / 0 | 13.94 / 0 | 2.60 / 21 | 7.29 / 1 | **lost** | 3.13 / 18 |  |  | 0.17 / 94 | 0.17 / 94 | 2.93 / 19 | **lost** | **lost** | **lost** | 3.98 / 17 |
| s07_swing_synco | 100.0 | 1.10 / 0 | 1.10 / 0 | 12.32 / 2 | 7.06 / 4 | 16.32 / 0 | 8.90 / 0 | **double** | 0.00 / 100 | 0.00 / 100 |  |  | 0.15 / 100 | 0.16 / 100 | 0.15 / 100 | 0.15 / 100 | 0.32 / 100 | 0.32 / 100 | 1.38 / 38 |
| s08_halftime_step | 140.0 | 8.57 / 12 | 11.43 / 5 | 7.57 / 4 | 7.57 / 4 | 13.02 / 0 | 2.86 / 14 | 5.71 / 3 | **lost** | 0.00 / 100 |  |  | 0.13 / 100 | 0.13 / 100 | 0.13 / 100 | 0.13 / 87 | 1.53 / 35 | 1.53 / 35 | 2.48 / 2 |
| s09_soft_sidechain | 122.0 | 5.58 / 10 | 10.49 / 6 | **offbeat** | 23.10 / 0 | **offbeat** | 4.59 / 15 | 3.93 / 19 | 0.00 / 100 | 0.00 / 100 |  |  | 47.91 / 0 | 53.15 / 0 | 47.91 / 0 | 53.15 / 0 | 1.68 / 28 | 1.68 / 28 | 2.68 / 0 |
| s10_sparse_intro | 174.0 | 7.59 / 6 | **half_odd** | **half_odd** | **half_odd** | **half_odd** | **half_odd** | 8.28 / 0 | 0.00 / 100 | 0.00 / 100 |  |  | 0.14 / 100 | 0.14 / 100 | 0.14 / 100 | 0.14 / 100 | **half_odd** | **half_odd** | **half_odd** |
| syn_breakdown_126 | 126.0 | 9.05 / 6 | 10.00 / 4 | 3.61 / 14 | 11.76 / 0 | 12.00 / 0 | 2.86 / 23 | 6.67 / 3 | 0.00 / 100 | 0.00 / 100 |  |  | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | 1.78 / 0 | 1.78 / 0 | 2.47 / 0 |
| syn_codec_aac_apple | 128.0 | 6.12 / 6 | 10.13 / 1 | 4.46 / 10 | 12.08 / 0 | 11.43 / 0 | 2.63 / 13 | 5.13 / 3 | 0.00 / 100 | 0.00 / 100 |  |  | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | 1.92 / 0 | 1.92 / 0 | 2.97 / 0 |
| syn_codec_aac_ffmpeg | 128.0 | 6.12 / 6 | 10.13 / 1 | 4.44 / 10 | 12.10 / 0 | 11.49 / 0 | 2.63 / 13 | 5.13 / 1 | 0.00 / 100 | 0.00 / 100 |  |  | 0.02 / 100 | 0.02 / 100 | 0.02 / 100 | 0.02 / 100 | 1.91 / 0 | 1.91 / 0 | 2.96 / 0 |
| syn_codec_aiff | 128.0 | 6.12 / 6 | 10.13 / 0 | 4.42 / 11 | 12.08 / 0 | 11.43 / 0 | 2.63 / 13 | 5.13 / 3 | 0.00 / 100 | 0.00 / 100 |  |  | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | 1.92 / 0 | 1.92 / 0 | 2.97 / 0 |
| syn_codec_alac | 128.0 | 6.12 / 6 | 10.13 / 0 | 4.42 / 11 | 12.08 / 0 | 11.43 / 0 | 2.63 / 13 | 5.13 / 3 | 0.00 / 100 | 0.00 / 100 |  |  | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | 1.92 / 0 | 1.92 / 0 | 2.97 / 0 |
| syn_codec_mp3lame | 128.0 | 6.12 / 6 | 10.13 / 1 | 4.61 / 9 | 12.06 / 0 | 11.43 / 0 | 2.63 / 13 | 5.13 / 3 | 0.00 / 100 | 0.00 / 100 |  |  | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | 1.92 / 0 | 1.92 / 0 | 2.97 / 0 |
| syn_const_12793 | 127.9 | 6.10 / 9 | 11.02 / 1 | 4.27 / 10 | 12.62 / 0 | 11.46 / 0 | 2.50 / 20 | 6.90 / 0 | 0.00 / 100 | 0.00 / 100 |  |  | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | 1.86 / 0 | 1.86 / 0 | 2.89 / 0 |
| syn_const_128 | 128.0 | 6.12 / 6 | 10.13 / 0 | 4.42 / 11 | 12.08 / 0 | 11.43 / 0 | 2.63 / 13 | 5.13 / 3 | 0.00 / 100 | 0.00 / 100 |  |  | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | 1.92 / 0 | 1.92 / 0 | 2.97 / 0 |
| syn_const_174 | 174.0 | 5.86 / 7 | **half** | **half_odd** | **half_odd** | **half_odd** | 2.41 / 17 | 7.24 / 0 | 0.00 / 100 | 0.00 / 100 |  |  | 0.01 / 100 | 0.01 / 100 | 0.01 / 100 | 0.01 / 100 | **half** | **half** | **half** |
| syn_halftime_140 | 140.0 | **half** | **half** | 3.29 / 17 | 18.89 / 0 | **lost** | **half** | 7.14 / 0 | 0.00 / 100 | 0.00 / 100 |  |  | 0.02 / 100 | 0.02 / 100 | 0.02 / 100 | 0.02 / 100 | 0.96 / 100 | 0.96 / 100 | 1.34 / 37 |
| syn_live_wander | 118.9 | 12.69 / 2 | 12.05 / 1 | 4.42 / 12 | 11.87 / 0 | 11.42 / 0 | 2.45 / 21 | 6.03 / 3 | **lost** | 0.00 / 100 |  |  | 0.03 / 98 | 0.03 / 98 | 2.13 / 24 | **lost** | 3.52 / 13 | **lost** | 3.52 / 13 |
| syn_offbeat_trap | 124.0 | 10.97 / 4 | 10.97 / 3 | 4.31 / 10 | 4.31 / 10 | 11.39 / 0 | 2.58 / 23 | 6.45 / 5 | 0.00 / 100 | 0.00 / 100 |  |  | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | 1.11 / 0 | 1.11 / 0 | 2.23 / 0 |
| syn_pickup_122 | 122.0 | 12.51 / 1 | 11.75 / 1 | 4.39 / 9 | 11.56 / 0 | 11.47 / 0 | 2.51 / 20 | 6.67 / 1 | 0.00 / 100 | 0.00 / 100 |  |  | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | 1.93 / 22 | 1.93 / 22 | 2.89 / 0 |
| syn_ramp_100_140 | 121.6 | 8.76 / 7 | 11.85 / 3 | 4.44 / 9 | 4.44 / 9 | 11.86 / 0 | 2.29 / 21 | 5.24 / 6 | **lost** | 0.00 / 100 |  |  | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | **lost** | 6.08 / 6 | **lost** | 6.08 / 6 |
| syn_step_120_132 | 132.0 | 10.91 / 6 | 14.55 / 10 | 3.48 / 14 | 12.78 / 0 | 11.44 / 0 | 0.91 / 58 | 10.00 / 3 | **lost** | 0.00 / 100 |  |  | 0.03 / 100 | 0.03 / 100 | 0.03 / 100 | 0.03 / 62 | 1.96 / 0 | 1.96 / 0 | 2.78 / 0 |
| syn_waltz_150 | 150.0 | 0.00 / 97 | 0.00 / 63 | 3.54 / 16 | 11.16 / 0 | 11.52 / 0 | 0.00 / 100 | 10.00 / 0 | 0.00 / 100 | 0.00 / 100 |  |  | 0.01 / 100 | 0.01 / 100 | 0.01 / 100 | 0.01 / 100 | 0.83 / 100 | 0.83 / 100 | 1.83 / 32 |

## Failure cases
- **beat_this**: `core1054` (p95 30.8 ms, bias +11.5 ms, drifts over 25.7 ms); `core1079` (hit 86 %, p95 117.5 ms, bias +8.4 ms, drifts over 36.2 ms); `core1123` (hit 81 %, p95 111.8 ms, drifts over 20.0 ms); `core1466` (p95 22.4 ms, bias +9.6 ms, drifts over 24.1 ms); `core1547` (hit 78 %, p95 43.7 ms, bias +10.3 ms); `core1705` (p95 17.2 ms, bias +8.0 ms); `core2491` (p95 16.4 ms, bias +5.6 ms, drifts over 13.3 ms); `core2730` (level **offbeat**); `core282` (p95 12.8 ms, drifts over 11.2 ms); `core2861` (p95 26.4 ms, drifts over 20.2 ms); `core2863` (hit 85 %, p95 22.2 ms, drifts over 11.0 ms); `core3038` (p95 31.2 ms, bias +16.9 ms, drifts over 10.9 ms); `core3039` (p95 17.5 ms, drifts over 16.9 ms); `core3043` (p95 21.0 ms, bias +6.0 ms, drifts over 12.5 ms); `core3049` (level **double**); `core3051` (level **half**); `core3246` (hit 70 %, p95 20.7 ms); `core395` (level **double**); `s01_const_edm` (p95 15.1 ms, bias +5.1 ms, drifts over 12.5 ms); `s02_breakdown` (p95 13.2 ms, drifts over 10.9 ms); `s03_ramp` (p95 39.6 ms, drifts over 51.8 ms); `s04_live_rock` (p95 31.1 ms, bias +17.8 ms, drifts over 16.4 ms); `s05_live_tight` (p95 15.2 ms); `s06_rubato` (p95 17.3 ms, drifts over 16.2 ms); `s07_swing_synco` (p95 18.9 ms, drifts over 20.0 ms); `s08_halftime_step` (p95 17.6 ms, bias +5.7 ms, drifts over 17.1 ms); `s09_soft_sidechain` (p95 14.8 ms, drifts over 13.6 ms); `s10_sparse_intro` (p95 20.0 ms, drifts over 34.5 ms); `syn_breakdown_126` (p95 20.5 ms, bias +9.0 ms, drifts over 13.3 ms); `syn_codec_aac_apple` (p95 16.1 ms); `syn_codec_aac_ffmpeg` (p95 16.1 ms); `syn_codec_aiff` (p95 16.1 ms); `syn_codec_alac` (p95 16.1 ms); `syn_codec_mp3lame` (p95 16.1 ms); `syn_const_12793` (p95 16.1 ms, bias +5.0 ms); `syn_const_128` (p95 16.1 ms); `syn_const_174` (p95 14.8 ms, drifts over 10.3 ms); `syn_halftime_140` (level **half**); `syn_live_wander` (p95 24.0 ms, bias +12.0 ms, drifts over 29.9 ms); `syn_offbeat_trap` (p95 20.6 ms, bias +11.0 ms); `syn_pickup_122` (p95 22.3 ms, bias +12.5 ms); `syn_ramp_100_140` (p95 42.0 ms, drifts over 69.4 ms); `syn_step_120_132` (p95 20.0 ms, bias +10.9 ms, drifts over 20.0 ms)
- **beatnet**: `core1054` (p95 19.7 ms, bias -5.7 ms); `core1079` (hit 87 %, p95 122.7 ms, bias -8.0 ms, drifts over 126.4 ms); `core1123` (hit 82 %, p95 118.5 ms, bias -7.7 ms); `core1466` (p95 18.7 ms, bias -8.1 ms, drifts over 13.4 ms); `core1547` (hit 89 %, p95 109.4 ms, bias -7.4 ms); `core1705` (p95 32.4 ms, bias -16.9 ms, drifts over 11.6 ms); `core2491` (p95 20.7 ms, bias -6.0 ms, drifts over 23.2 ms); `core2730` (level **offbeat**); `core282` (p95 17.8 ms, bias -5.9 ms, drifts over 12.3 ms); `core2861` (p95 35.8 ms, bias -9.6 ms, drifts over 13.7 ms); `core2863` (hit 76 %, p95 40.7 ms, bias -10.4 ms, drifts over 13.8 ms); `core3038` (p95 20.0 ms, drifts over 19.8 ms); `core3039` (p95 24.5 ms, bias -6.8 ms, drifts over 22.7 ms); `core3043` (hit 89 %, p95 26.8 ms); `core3049` (hit 75 %, p95 106.1 ms, bias -5.2 ms); `core3051` (hit 71 %, p95 70.3 ms, bias -8.2 ms, drifts over 105.7 ms); `core3246` (hit 46 %, p95 36.7 ms, bias -5.9 ms, drifts over 13.6 ms); `core395` (level **lost**); `s01_const_edm` (p95 21.2 ms, bias -11.2 ms); `s02_breakdown` (p95 24.4 ms, bias -12.6 ms, drifts over 30.8 ms); `s03_ramp` (p95 20.2 ms, bias -10.4 ms, drifts over 10.8 ms); `s04_live_rock` (p95 20.8 ms, bias -11.9 ms); `s05_live_tight` (p95 23.9 ms, bias -13.8 ms); `s06_rubato` (p95 22.4 ms, bias -14.0 ms, drifts over 12.4 ms); `s07_swing_synco` (p95 21.1 ms); `s08_halftime_step` (hit 72 %, p95 22.9 ms, bias -11.4 ms, drifts over 17.1 ms); `s09_soft_sidechain` (p95 22.6 ms, bias -9.8 ms, drifts over 14.8 ms); `s10_sparse_intro` (level **half_odd**); `syn_breakdown_126` (p95 20.5 ms, bias -9.0 ms, drifts over 20.5 ms); `syn_codec_aac_apple` (p95 20.1 ms, bias -10.1 ms); `syn_codec_aac_ffmpeg` (p95 20.1 ms, bias -10.1 ms); `syn_codec_aiff` (p95 20.1 ms, bias -10.1 ms); `syn_codec_alac` (p95 20.1 ms, bias -10.1 ms); `syn_codec_mp3lame` (p95 20.1 ms, bias -10.1 ms); `syn_const_12793` (p95 20.1 ms, bias -11.0 ms); `syn_const_128` (p95 20.1 ms, bias -10.1 ms); `syn_const_174` (level **half**); `syn_halftime_140` (level **half**); `syn_live_wander` (p95 21.6 ms, bias -12.0 ms, drifts over 12.1 ms); `syn_offbeat_trap` (p95 20.6 ms, bias -11.0 ms); `syn_pickup_122` (p95 20.9 ms, bias -11.8 ms); `syn_ramp_100_140` (p95 21.2 ms, bias -11.8 ms, drifts over 12.0 ms); `syn_step_120_132` (p95 20.0 ms, bias -14.5 ms, drifts over 20.0 ms); `syn_waltz_150` (p95 20.0 ms, drifts over 20.0 ms)
- **essentia_degara**: `core1054` (p95 13.6 ms); `core1079` (hit 84 %, p95 18.9 ms, drifts over 15.9 ms); `core1123` (hit 79 %, p95 116.7 ms); `core1466` (p95 10.5 ms, drifts over 11.7 ms); `core1547` (hit 81 %, p95 56.3 ms, bias +8.0 ms); `core1705` (p95 13.2 ms); `core2491` (hit 46 %, p95 63.0 ms); `core2730` (hit 80 %, p95 17.4 ms, drifts over 17.1 ms); `core282` (p95 19.0 ms, bias +9.4 ms); `core2861` (p95 30.8 ms, drifts over 13.8 ms); `core2863` (hit 84 %, p95 18.6 ms, drifts over 11.2 ms); `core3038` (p95 23.3 ms, bias +7.8 ms); `core3039` (p95 15.8 ms); `core3043` (p95 13.6 ms, drifts over 10.4 ms); `core3049` (level **lost**); `core3051` (hit 78 %, p95 72.5 ms, drifts over 104.8 ms); `core3246` (hit 80 %, p95 16.3 ms); `core395` (level **double**); `s01_const_edm` (p95 17.4 ms, bias +7.9 ms); `s02_breakdown` (p95 13.7 ms, drifts over 14.0 ms); `s03_ramp` (p95 15.5 ms, bias +6.4 ms, drifts over 14.5 ms); `s04_live_rock` (p95 15.8 ms, bias +5.1 ms, drifts over 16.4 ms); `s05_live_tight` (p95 14.1 ms, drifts over 13.0 ms); `s06_rubato` (p95 17.5 ms); `s07_swing_synco` (p95 22.0 ms, bias +12.3 ms); `s08_halftime_step` (p95 14.6 ms, bias +7.3 ms); `s09_soft_sidechain` (level **offbeat**); `s10_sparse_intro` (level **half_odd**); `syn_breakdown_126` (p95 10.9 ms, drifts over 14.5 ms); `syn_codec_aac_apple` (p95 12.6 ms); `syn_codec_aac_ffmpeg` (p95 12.6 ms); `syn_codec_aiff` (p95 12.6 ms, drifts over 10.2 ms); `syn_codec_alac` (p95 12.6 ms, drifts over 10.2 ms); `syn_codec_mp3lame` (p95 12.8 ms); `syn_const_12793` (p95 11.7 ms); `syn_const_128` (p95 12.6 ms, drifts over 10.2 ms); `syn_const_174` (level **half_odd**); `syn_live_wander` (p95 12.6 ms, drifts over 12.9 ms); `syn_offbeat_trap` (p95 11.7 ms); `syn_pickup_122` (p95 12.0 ms); `syn_ramp_100_140` (p95 12.8 ms, drifts over 13.8 ms); `syn_step_120_132` (p95 10.3 ms, drifts over 10.0 ms)
- **essentia_multifeature**: `core1054` (p95 13.6 ms); `core1079` (hit 84 %, p95 18.9 ms, drifts over 15.9 ms); `core1123` (hit 85 %, p95 104.2 ms, bias +16.3 ms); `core1466` (p95 31.6 ms, bias -21.5 ms); `core1547` (hit 89 %, p95 101.0 ms, bias -17.7 ms); `core1705` (p95 13.2 ms); `core2491` (p95 25.0 ms, bias +19.3 ms); `core2730` (level **offbeat**); `core282` (p95 23.8 ms, bias -13.2 ms, drifts over 10.7 ms); `core2861` (p95 30.8 ms, drifts over 13.8 ms); `core2863` (hit 84 %, p95 18.6 ms, drifts over 11.2 ms); `core3038` (p95 23.3 ms, bias +7.8 ms); `core3039` (p95 15.8 ms); `core3043` (p95 31.4 ms, bias -19.9 ms, drifts over 11.4 ms); `core3049` (level **lost**); `core3051` (hit 78 %, p95 72.5 ms, drifts over 104.8 ms); `core3246` (hit 80 %, p95 16.3 ms); `core395` (level **double**); `s01_const_edm` (p95 17.4 ms, bias +7.9 ms); `s02_breakdown` (p95 17.7 ms, bias +8.2 ms, drifts over 22.5 ms); `s03_ramp` (p95 15.5 ms, bias +6.4 ms, drifts over 14.5 ms); `s04_live_rock` (p95 25.4 ms, bias +19.0 ms); `s05_live_tight` (p95 14.1 ms, drifts over 13.0 ms); `s06_rubato` (p95 26.6 ms, bias +19.8 ms); `s07_swing_synco` (p95 13.9 ms); `s08_halftime_step` (p95 14.6 ms, bias +7.3 ms); `s09_soft_sidechain` (p95 32.6 ms, bias -21.9 ms, drifts over 50.5 ms); `s10_sparse_intro` (level **half_odd**); `syn_breakdown_126` (p95 17.0 ms, bias -11.6 ms, drifts over 10.2 ms); `syn_codec_aac_apple` (p95 17.6 ms, bias -12.0 ms); `syn_codec_aac_ffmpeg` (p95 17.6 ms, bias -12.1 ms); `syn_codec_aiff` (p95 17.6 ms, bias -12.0 ms); `syn_codec_alac` (p95 17.6 ms, bias -12.0 ms); `syn_codec_mp3lame` (p95 17.5 ms, bias -12.0 ms); `syn_const_12793` (p95 18.4 ms, bias -12.6 ms); `syn_const_128` (p95 17.6 ms, bias -12.0 ms); `syn_const_174` (level **half_odd**); `syn_halftime_140` (p95 26.2 ms, bias +18.9 ms); `syn_live_wander` (p95 17.7 ms, bias -11.9 ms); `syn_offbeat_trap` (p95 11.7 ms); `syn_pickup_122` (p95 17.6 ms, bias -11.6 ms); `syn_ramp_100_140` (p95 12.8 ms, drifts over 13.8 ms); `syn_step_120_132` (p95 18.5 ms, bias -12.7 ms); `syn_waltz_150` (p95 19.5 ms, bias -11.2 ms)
- **librosa_dp**: `core1054` (hit 85 %, p95 19.0 ms, bias +15.0 ms); `core1079` (hit 89 %, p95 38.9 ms, bias +14.9 ms); `core1123` (hit 85 %, p95 110.3 ms, bias +14.4 ms); `core1466` (p95 19.5 ms, bias +15.7 ms); `core1547` (p95 22.5 ms, bias +18.0 ms); `core1705` (p95 18.4 ms, bias +14.1 ms); `core2491` (hit 50 %, p95 20.1 ms, bias +13.7 ms); `core2730` (hit 74 %, p95 21.6 ms, bias +11.2 ms, drifts over 10.2 ms); `core282` (p95 21.0 ms, bias +16.0 ms); `core2861` (p95 22.1 ms, bias +17.4 ms); `core2863` (level **lost**); `core3038` (p95 21.8 ms, bias +17.2 ms); `core3039` (p95 20.9 ms, bias +16.9 ms); `core3043` (p95 19.6 ms, bias +15.8 ms); `core3049` (level **lost**); `core3051` (level **half**); `core3246` (hit 75 %, p95 24.8 ms, bias +17.7 ms); `core395` (level **double**); `s01_const_edm` (p95 14.6 ms, bias +12.7 ms); `s02_breakdown` (p95 61.7 ms, bias +12.0 ms, drifts over 59.0 ms); `s03_ramp` (p95 15.5 ms, bias +12.8 ms); `s04_live_rock` (p95 16.9 ms, bias +14.1 ms); `s05_live_tight` (p95 17.2 ms, bias +14.3 ms); `s06_rubato` (p95 16.8 ms, bias +13.9 ms); `s07_swing_synco` (p95 20.6 ms, bias +16.3 ms); `s08_halftime_step` (p95 22.1 ms, bias +12.9 ms); `s09_soft_sidechain` (level **offbeat**); `s10_sparse_intro` (level **half_odd**); `syn_breakdown_126` (p95 21.8 ms, bias +12.0 ms, drifts over 12.9 ms); `syn_codec_aac_apple` (p95 14.0 ms, bias +11.4 ms); `syn_codec_aac_ffmpeg` (p95 14.1 ms, bias +11.5 ms); `syn_codec_aiff` (p95 14.0 ms, bias +11.4 ms); `syn_codec_alac` (p95 14.0 ms, bias +11.4 ms); `syn_codec_mp3lame` (p95 14.0 ms, bias +11.4 ms); `syn_const_12793` (p95 14.1 ms, bias +11.5 ms); `syn_const_128` (p95 14.0 ms, bias +11.4 ms); `syn_const_174` (level **half_odd**); `syn_halftime_140` (level **lost**); `syn_live_wander` (p95 14.1 ms, bias +11.4 ms); `syn_offbeat_trap` (p95 14.3 ms, bias +11.4 ms); `syn_pickup_122` (p95 14.1 ms, bias +11.5 ms); `syn_ramp_100_140` (hit 72 %, p95 109.0 ms, bias +11.1 ms, drifts over 126.0 ms); `syn_step_120_132` (p95 14.0 ms, bias +11.4 ms); `syn_waltz_150` (p95 14.1 ms, bias +11.5 ms)
- **madmom_dbn**: `core1054` (p95 12.1 ms); `core1079` (hit 87 %, p95 73.6 ms, drifts over 118.9 ms); `core1123` (hit 82 %, p95 111.5 ms); `core1547` (hit 74 %, p95 12.6 ms); `core2730` (level **offbeat**); `core2861` (p95 10.1 ms); `core2863` (hit 84 %); `core3038` (p95 15.0 ms); `core3049` (level **double**); `core3051` (level **half**); `core3246` (hit 80 %, p95 12.7 ms); `core395` (level **offbeat**); `s02_breakdown` (p95 15.8 ms, drifts over 17.0 ms); `s07_swing_synco` (bias +8.9 ms); `s10_sparse_intro` (level **half_odd**); `syn_halftime_140` (level **half**)
- **madmom_downbeat**: `core1079` (hit 88 %, p95 125.5 ms, bias -5.2 ms, drifts over 138.1 ms); `core1123` (hit 74 %, p95 114.1 ms, bias -5.2 ms); `core1466` (p95 11.8 ms, drifts over 10.4 ms); `core1547` (hit 85 %, p95 109.9 ms); `core1705` (p95 11.2 ms); `core2730` (level **offbeat**); `core2863` (hit 84 %, p95 10.8 ms); `core3038` (p95 12.7 ms); `core3049` (level **offbeat**); `core3051` (level **half**); `core3246` (hit 79 %, p95 12.1 ms, bias -6.1 ms); `core395` (level **double**); `s02_breakdown` (p95 12.7 ms, bias -6.9 ms, drifts over 12.5 ms); `s03_ramp` (p95 10.9 ms, bias -6.3 ms); `s04_live_rock` (p95 12.7 ms, bias -7.2 ms); `s05_live_tight` (p95 11.8 ms, bias -6.5 ms); `s06_rubato` (p95 11.9 ms, bias -7.3 ms); `s07_swing_synco` (level **double**); `s08_halftime_step` (p95 11.4 ms, bias -5.7 ms); `s09_soft_sidechain` (p95 12.6 ms); `s10_sparse_intro` (p95 18.8 ms, bias -8.3 ms, drifts over 28.3 ms); `syn_breakdown_126` (p95 11.4 ms, bias -6.7 ms); `syn_codec_aac_apple` (p95 10.1 ms, bias -5.1 ms); `syn_codec_aac_ffmpeg` (p95 10.1 ms, bias -5.1 ms); `syn_codec_aiff` (p95 10.1 ms, bias -5.1 ms); `syn_codec_alac` (p95 10.1 ms, bias -5.1 ms); `syn_codec_mp3lame` (p95 10.1 ms, bias -5.1 ms); `syn_const_12793` (p95 11.6 ms, bias -6.9 ms); `syn_const_128` (p95 10.1 ms, bias -5.1 ms); `syn_const_174` (p95 11.7 ms, bias -7.2 ms); `syn_halftime_140` (p95 11.4 ms, bias -7.1 ms); `syn_live_wander` (p95 10.5 ms, bias -6.0 ms); `syn_offbeat_trap` (p95 11.6 ms, bias -6.5 ms); `syn_pickup_122` (p95 11.1 ms, bias -6.7 ms); `syn_ramp_100_140` (p95 10.0 ms, bias -5.2 ms); `syn_step_120_132` (p95 10.0 ms, bias -10.0 ms); `syn_waltz_150` (p95 10.0 ms, bias -10.0 ms)
- **rekordbox**: `core1054` (level **lost**); `core1079` (hit 85 %, p95 55.7 ms, bias +47.1 ms, drifts over 112.1 ms); `core1123` (level **lost**); `core1466` (level **offbeat**); `core1547` (level **lost**); `core2491` (level **offbeat**); `core2730` (level **lost**); `core282` (p95 23.7 ms, drifts over 27.3 ms); `core2861` (p95 50.6 ms, bias +15.3 ms, drifts over 52.7 ms); `core2863` (hit 59 %, p95 81.9 ms, bias +6.6 ms, drifts over 119.9 ms); `core3038` (level **lost**); `core3039` (level **lost**); `core3043` (level **lost**); `core3049` (level **lost**); `core3051` (level **lost**); `core3246` (level **lost**); `core395` (level **offbeat**)
- **rekordbox_raw**: `core1054` (level **lost**); `core1079` (hit 85 %, p95 55.7 ms, bias +47.1 ms, drifts over 112.1 ms); `core1123` (level **lost**); `core1466` (level **offbeat**); `core1547` (level **lost**); `core2491` (level **offbeat**); `core2730` (level **lost**); `core282` (p95 48.8 ms, bias +28.4 ms, drifts over 27.3 ms); `core2861` (p95 50.6 ms, bias +15.3 ms, drifts over 52.7 ms); `core2863` (hit 59 %, p95 81.9 ms, bias +6.6 ms, drifts over 119.9 ms); `core3038` (level **lost**); `core3039` (level **lost**); `core3043` (level **lost**); `core3049` (level **lost**); `core3051` (level **lost**); `core3246` (level **lost**); `core395` (level **offbeat**)
- **sbt**: `core1054` (p95 21.9 ms, drifts over 21.2 ms); `core1079` (hit 90 %, p95 125.0 ms, drifts over 128.3 ms); `core1123` (hit 82 %, p95 118.6 ms); `core1547` (hit 85 %, p95 113.0 ms); `core2730` (level **offbeat**); `core2861` (p95 41.1 ms); `core2863` (hit 84 %, p95 22.9 ms); `core3038` (p95 15.4 ms); `core3043` (p95 12.9 ms); `core3049` (level **offbeat**); `core3051` (hit 78 %, p95 87.3 ms, drifts over 152.4 ms); `core3246` (hit 88 %, p95 41.1 ms); `core395` (level **double**); `s09_soft_sidechain` (p95 82.1 ms, bias +47.9 ms, drifts over 63.1 ms)
- **sbt_auto**: `core1054` (p95 22.0 ms, drifts over 21.2 ms); `core1079` (hit 89 %, p95 125.2 ms, drifts over 128.3 ms); `core1123` (hit 82 %, p95 113.3 ms); `core1547` (hit 81 %, p95 108.6 ms); `core2730` (level **offbeat**); `core2861` (p95 22.7 ms); `core2863` (hit 83 %, p95 21.4 ms); `core3038` (p95 15.6 ms); `core3043` (p95 13.1 ms); `core3049` (level **offbeat**); `core3051` (level **lost**); `core3246` (hit 89 %, p95 43.4 ms); `core395` (level **double**); `s09_soft_sidechain` (p95 66.5 ms, bias +53.2 ms, drifts over 28.5 ms)
- **sbt_pulse**: `core1054` (p95 21.9 ms, drifts over 24.4 ms); `core1079` (hit 89 %, p95 113.3 ms, drifts over 133.4 ms); `core1123` (hit 82 %, p95 117.1 ms, bias -8.2 ms, drifts over 21.5 ms); `core1547` (hit 85 %, p95 113.0 ms); `core1705` (bias -5.1 ms); `core2730` (level **offbeat**); `core2861` (p95 41.1 ms, drifts over 13.1 ms); `core2863` (hit 84 %, p95 20.7 ms); `core3038` (p95 14.8 ms); `core3043` (p95 12.9 ms); `core3049` (level **offbeat**); `core3051` (hit 78 %, p95 87.3 ms, drifts over 152.4 ms); `core3246` (hit 88 %, p95 41.1 ms, drifts over 12.0 ms); `core395` (level **double**); `s06_rubato` (p95 10.3 ms); `s09_soft_sidechain` (p95 82.1 ms, bias +47.9 ms, drifts over 63.1 ms)
- **sbt_static**: `core1054` (level **lost**); `core1079` (hit 88 %, p95 125.1 ms, drifts over 196.5 ms); `core1123` (level **lost**); `core1547` (level **lost**); `core1705` (bias -5.5 ms); `core2730` (level **lost**); `core282` (drifts over 15.7 ms); `core2861` (p95 43.0 ms, drifts over 49.1 ms); `core2863` (level **lost**); `core3038` (level **lost**); `core3039` (level **lost**); `core3043` (level **lost**); `core3049` (level **offbeat**); `core3051` (level **lost**); `core3246` (level **lost**); `core395` (level **double**); `s03_ramp` (level **lost**); `s04_live_rock` (p95 116.2 ms, bias -10.1 ms, drifts over 193.0 ms); `s05_live_tight` (p95 36.5 ms, drifts over 63.3 ms); `s06_rubato` (level **lost**); `s08_halftime_step` (p95 142.7 ms, drifts over 142.9 ms); `s09_soft_sidechain` (p95 66.5 ms, bias +53.2 ms, drifts over 28.5 ms); `syn_live_wander` (level **lost**); `syn_ramp_100_140` (level **lost**); `syn_step_120_132` (hit 79 %, p95 90.9 ms)
- **summit_auto**: `core1054` (p95 31.1 ms); `core1079` (hit 88 %, p95 125.4 ms, drifts over 193.8 ms); `core1123` (level **lost**); `core1547` (hit 78 %, p95 11.5 ms); `core2730` (level **lost**); `core282` (p95 16.7 ms, drifts over 19.6 ms); `core2861` (p95 45.2 ms, drifts over 51.2 ms); `core2863` (level **lost**); `core3038` (p95 88.4 ms, drifts over 95.6 ms); `core3043` (hit 75 %, p95 81.1 ms, drifts over 34.0 ms); `core3049` (level **lost**); `core3051` (hit 66 %, p95 93.5 ms, bias +5.1 ms, drifts over 107.9 ms); `core3246` (hit 80 %, p95 24.9 ms); `core395` (level **double**); `s04_live_rock` (level **lost**); `s05_live_tight` (p95 56.7 ms, bias +18.9 ms, drifts over 63.3 ms); `s06_rubato` (level **lost**); `s08_halftime_step` (p95 140.2 ms, drifts over 144.6 ms); `s10_sparse_intro` (level **half_odd**); `syn_const_174` (level **half**); `syn_live_wander` (p95 10.3 ms); `syn_ramp_100_140` (p95 118.8 ms, bias -5.6 ms); `syn_step_120_132` (hit 79 %, p95 92.9 ms)
- **summit_constant**: `core1054` (p95 31.1 ms); `core1079` (hit 88 %, p95 125.4 ms, drifts over 193.8 ms); `core1123` (level **lost**); `core1547` (level **lost**); `core2730` (level **lost**); `core282` (p95 16.7 ms, drifts over 19.6 ms); `core2861` (p95 45.2 ms, drifts over 51.2 ms); `core2863` (level **lost**); `core3038` (p95 88.4 ms, drifts over 95.6 ms); `core3039` (level **lost**); `core3043` (hit 75 %, p95 81.1 ms, drifts over 34.0 ms); `core3049` (level **lost**); `core3051` (hit 66 %, p95 93.5 ms, bias +5.1 ms, drifts over 107.9 ms); `core3246` (hit 62 %, p95 97.8 ms, bias +31.0 ms, drifts over 116.7 ms); `core395` (level **double**); `s03_ramp` (level **lost**); `s04_live_rock` (level **lost**); `s05_live_tight` (p95 56.7 ms, bias +18.9 ms, drifts over 63.3 ms); `s06_rubato` (level **lost**); `s08_halftime_step` (p95 140.2 ms, drifts over 144.6 ms); `s10_sparse_intro` (level **half_odd**); `syn_const_174` (level **half**); `syn_live_wander` (level **lost**); `syn_ramp_100_140` (level **lost**); `syn_step_120_132` (hit 79 %, p95 92.9 ms)
- **summit_dynamic**: `core1054` (p95 10.2 ms); `core1079` (p95 11.2 ms); `core1123` (hit 82 %, p95 112.6 ms); `core1547` (hit 78 %, p95 11.5 ms); `core1705` (p95 11.7 ms); `core2491` (hit 50 %, p95 11.5 ms); `core2730` (level **offbeat**); `core2861` (p95 12.1 ms); `core2863` (level **lost**); `core3038` (p95 19.5 ms); `core3043` (p95 13.5 ms); `core3049` (level **lost**); `core3051` (hit 82 %, p95 68.1 ms, bias +5.0 ms, drifts over 137.2 ms); `core3246` (hit 80 %, p95 24.9 ms); `core395` (level **double**); `s02_breakdown` (p95 17.6 ms, drifts over 19.6 ms); `s06_rubato` (p95 10.6 ms); `s08_halftime_step` (p95 122.8 ms, drifts over 10.3 ms); `s10_sparse_intro` (level **half_odd**); `syn_const_174` (level **half**); `syn_live_wander` (p95 10.3 ms); `syn_ramp_100_140` (p95 118.8 ms, bias -5.6 ms)

## Tracks
| id | group | bpm | beats | trusted onsets | what |
|---|--:|--:|--:|--:|--:|
| core1054 | real | 126.04 | 721 | 99 (trusted onsets) | Daft Punk - Around the World / Harder, Better, Faster, Stronger (Live)  |
| core1079 | real | 113.19 | 1031 | 423 (trusted onsets) | Daft Punk - Giorgio by Moroder  |
| core1123 | real | 121.62 | 842 | 68 (trusted onsets) | Dave Matthews Band - Pig  |
| core1466 | real | 127.00 | 910 | 355 (trusted onsets) | Eric Prydz - Generate (Original Mix)  |
| core1547 | real | 130.83 | 558 | 27 (trusted onsets) | Foo Fighters - Best Of You  |
| core1705 | real | 96.40 | 256 | 45 (trusted onsets) | Gorillaz - 5/4  |
| core2491 | real | 102.00 | 412 | 131 (trusted onsets) | Mike Posner & David Guetta - I Went Back To Ibiza - KidCutUp 80-102 Transition A DJ transition edit: about 80 BPM for the first bars, then 102 BPM. One straight line does not describe it, so the pulse is local with automatic breaks at the  |
| core2730 | real | 110.81 | 646 | 196 (trusted onsets) | Paul Simon - Diamonds On The Soles Of Her Shoes  |
| core282 | real | 103.57 | 492 | 211 (trusted onsets) | Bee Gees - Stayin Alive (Album Version)  |
| core2861 | real | 140.79 | 624 | 221 (trusted onsets) | Rush - YYZ  |
| core2863 | real | 165.26 | 1824 | 353 (trusted onsets) | Rush - The Camera Eye  |
| core3038 | real | 156.90 | 467 | 101 (trusted onsets) | Smallpools - American Love  |
| core3039 | real | 145.54 | 541 | 138 (trusted onsets) | Smallpools - Killer Whales  |
| core3043 | real | 132.03 | 482 | 65 (trusted onsets) | Smallpools - Mason Jar  |
| core3049 | real | 98.00 | 214 | 59 (trusted onsets) | Smallpools - 9 To 5  |
| core3051 | real | 144.68 | 471 | 10 (onset+pulse) | Smallpools - (Submarine)  |
| core3246 | real | 146.43 | 734 | 103 (trusted onsets) | The Police - Walking On The Moon  |
| core395 | real | 73.00 | 223 | 86 (trusted onsets) | Bonobo - Fire on the Water (Instrumental)  |
| s01_const_edm | synth-A | 128.00 | 190 | 190 (onset+pulse) |  Constant 128.00 BPM. Kick on every beat, clap layered on 2 and 4, bass and hats on the offbeat. |
| s02_breakdown | synth-A | 127.93 | 211 | 171 (onset+pulse) |  Constant 127.93 BPM: rounding to 128 drifts 26 ms over the track. Beatless intro, 32-beat breakdown. |
| s03_ramp | synth-A | 126.51 | 209 | 209 (onset+pulse) |  Linear tempo ramp 120 -> 132 BPM. No constant grid fits; a piecewise-constant grid with markers every N beats has a sawtooth error. |
| s04_live_rock | synth-A | 117.69 | 215 | 215 (onset+pulse) |  Live-drummer model: kick 1/3, snare 2/4, 8th hats, ghost kicks on the 'and' of 2. Tempo wanders +-2.5 %; each hit is N(0, 4 ms) around the pulse. `pulse` != `on |
| s05_live_tight | synth-A | 96.10 | 175 | 175 (onset+pulse) |  Tight session drummer to a loose click: +-0.8 % wander, 1.5 ms jitter, tom fills every 8 bars (16ths). |
| s06_rubato | synth-A | 104.41 | 187 | 187 (onset+pulse) |  Loose band: +-4 % wander, 5 ms jitter, a ritardando at 60-64 s into a 1.37-beat hold, then a tempo. The beat count across the hold is not an integer: a grid mus |
| s07_swing_synco | synth-A | 100.00 | 165 | 145 (onset+pulse) |  Constant 100 BPM. More kick energy off the beat than on it (traps: phase off by half a beat, or locking to the swung 16th). Claps are 3 bursts 9 ms apart: the t |
| s08_halftime_step | synth-A | 140.00 | 239 | 223 (onset+pulse) |  140 BPM with a half-time section (the grid must NOT halve), then abrupt 140 -> 105 -> 140 BPM steps on downbeats. |
| s09_soft_sidechain | synth-A | 122.00 | 201 | 169 (onset+pulse) |  Constant 122 BPM. No transient on the beat is sharper than the offbeat ones: an attack-seeking refiner snaps half a beat off, and a peak-seeking one lands 6+ ms |
| s10_sparse_intro | synth-A | 174.00 | 259 | 243 (onset+pulse) |  Constant 174 BPM two-step. Octave trap (87), beat 3 is silent, intro has transients that are not beats. |
| syn_breakdown_126 | synth-C | 126.00 | 503 | 503 (onset+pulse) |  two drumless breakdowns (32 and 48 beats) |
| syn_codec_aac_apple | synth-C | 128.00 | 511 | 511 (onset+pulse) |  syn_const_128 through aac_apple (decoder offset check) |
| syn_codec_aac_ffmpeg | synth-C | 128.00 | 511 | 511 (onset+pulse) |  syn_const_128 through aac_ffmpeg (decoder offset check) |
| syn_codec_aiff | synth-C | 128.00 | 511 | 511 (onset+pulse) |  syn_const_128 through aiff (decoder offset check) |
| syn_codec_alac | synth-C | 128.00 | 511 | 511 (onset+pulse) |  syn_const_128 through alac (decoder offset check) |
| syn_codec_mp3lame | synth-C | 128.00 | 511 | 511 (onset+pulse) |  syn_const_128 through mp3lame (decoder offset check) |
| syn_const_12793 | synth-C | 127.93 | 895 | 895 (onset+pulse) |  constant 127.93 for 7 min: 0.01 BPM error = 14 ms of drift by the end |
| syn_const_128 | synth-C | 128.00 | 511 | 511 (onset+pulse) |  constant 128.00, four on the floor |
| syn_const_174 | synth-C | 174.00 | 695 | 695 (onset+pulse) |  174 DnB-ish: kick on 1 and 3 only |
| syn_halftime_140 | synth-C | 140.00 | 559 | 559 (onset+pulse) |  half-time 140: kick on 1, snare on 3 |
| syn_live_wander | synth-C | 118.92 | 520 | 520 (onset+pulse) |  live drummer: ±3 % tempo wander, 4 ms rms hit jitter |
| syn_offbeat_trap | synth-C | 124.00 | 495 | 495 (onset+pulse) |  quiet kick on the beat, loud hat on the off-beat |
| syn_pickup_122 | synth-C | 122.00 | 480 | 480 (onset+pulse) |  starts at 3.9 s on beat 4 (pickup) |
| syn_ramp_100_140 | synth-C | 121.55 | 478 | 478 (onset+pulse) |  continuous accelerando 100 → 140 |
| syn_step_120_132 | synth-C | 132.00 | 451 | 451 (onset+pulse) |  tempo step 120 → 132 after 48 bars |
| syn_waltz_150 | synth-C | 150.00 | 599 | 599 (onset+pulse) |  3/4 at 150 |

## Ear checks (hand-written; kept in `../algo/EARCHECK.md`, re-add after regenerating this file)
- **core2730 "Diamonds"**: the user listened on rekordbox's constant grid at about 1:00–4:20: "close enough, not
  half a beat off", drifting over the section. That grid agrees with the Lab A truth from about 120 s to 220 s
  (3–22 ms) and with the trackers only near 60 s, so the check supports the truth: sbt, Beat This and
  summit_dynamic are on the off-beat on this track. A listen at 3:00–3:40 would confirm.
- **core395 Bonobo**: not checked yet.
