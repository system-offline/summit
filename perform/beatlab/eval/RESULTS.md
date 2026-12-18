# Beat lab leaderboard
Generated 2026-12-18 02:45 by `beatlab/eval/run.sh` (15 s). 26 tracks: 0 real, 26 synthetic (Lab A `s*`, Lab C `syn_*`). All times are on the `summit_codec` decode timeline (what the engine plays); every algorithm was fed that PCM, so no decoder priming or encoder delay is in these numbers.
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
| oracle_pulse | 26 | 26/26 | 100 | 0.00 ± 0.15 | 0.00 | 0.00 | 0.00 | 17.9 | 90 | 92 | 94 | 98 | 92 | 0.00 |
| oracle_const | 26 | 20/26 | 88 | 0.00 ± 12.66 | 0.00 | 0.00 | 0.00 | 141.1 | 69 | 69 | 70 | 70 | 70 | 0.00 |
| summit_auto | 26 | 22/26 | 91 | -1.82 ± 4.19 | 1.92 | 1.92 | 1.92 | 148.8 | 13 | 25 | 66 | 79 | 68 | 0.00 |
| summit_constant | 26 | 19/26 | 86 | -1.45 ± 4.37 | 1.92 | 1.92 | 1.92 | 147.7 | 13 | 24 | 65 | 74 | 66 | 0.00 |
| summit_dynamic | 26 | 24/26 | 96 | -2.73 ± 1.09 | 2.93 | 3.44 | 3.58 | 272.5 | 5 | 9 | 23 | 85 | 65 | 0.94 |

### Two-deck sync: kick flam over a 2-minute overlap (ms)
| algorithm | pairs | lock med | lock p95 | lock max | ≤1 ms % | ≤2 ms % | ≤5 ms % | ≤10 ms % | clean pairs % | wreck pairs % | one-shot med | one-shot p95 |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| oracle_onset | 90 | 0.00 | 0.00 | 0.0 | 100 | 100 | 100 | 100 | 100 | 0 | 0.00 | 211.16 |
| oracle_pulse | 90 | 0.00 | 2.99 | 18.7 | 91 | 93 | 98 | 100 | 88 | 0 | 0.00 | 214.10 |
| summit_dynamic | 90 | 0.79 | 8.09 | 618.1 | 57 | 71 | 88 | 97 | 54 | 0 | 2.07 | 221.51 |
| summit_auto | 90 | 0.88 | 198.42 | 596.3 | 54 | 69 | 80 | 86 | 56 | 16 | 0.94 | 226.83 |
| oracle_const | 90 | 0.00 | 212.52 | 591.8 | 57 | 57 | 58 | 59 | 56 | 44 | 0.00 | 212.52 |
| summit_constant | 90 | 0.93 | 223.56 | 596.3 | 52 | 64 | 70 | 71 | 56 | 32 | 0.93 | 223.54 |

### Literature metrics, downbeats, tempo
| algorithm | F | CMLt | AMLt | downbeat F | tempo curve err % (med) | (p95) | med err vs pulse (ms) | s / track |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| oracle_onset | 1.000 | 1.000 | 1.000 | 1.00 | 0.000 | 0.00 | 0.00 | – |
| oracle_pulse | 1.000 | 1.000 | 1.000 | 1.00 | 0.000 | 0.00 | 0.00 | – |
| oracle_const | 0.821 | 0.841 | 0.847 | 0.77 | 0.000 | 0.00 | 0.00 | – |
| summit_auto | 0.901 | 0.842 | 0.922 | 0.81 | 0.000 | 0.00 | 1.92 | 1.5 |
| summit_constant | 0.832 | 0.778 | 0.858 | 0.71 | 0.000 | 0.00 | 1.92 | 1.3 |
| summit_dynamic | 0.957 | 0.895 | 0.972 | 0.89 | 0.001 | 0.00 | 2.89 | 1.4 |

## Per track: median |error| ms / share of beats ≤ 1 ms (metrical level if not ok)
| track | bpm | oracle_const | oracle_pulse | summit_auto | summit_constant | summit_dynamic |
|---|--:|--:|--:|--:|--:|--:|
| s01_const_edm | 128.0 | 0.00 / 100 | 0.00 / 100 | 0.17 / 100 | 0.17 / 100 | 1.81 / 33 |
| s02_breakdown | 127.9 | 0.00 / 100 | 0.00 / 100 | 0.70 / 67 | 0.70 / 67 | 1.25 / 3 |
| s03_ramp | 126.5 | **lost** | 0.00 / 100 | 5.34 / 6 | **lost** | 5.34 / 6 |
| s04_live_rock | 117.7 | 58.17 / 0 | 2.75 / 16 | **double** | **double** | 3.58 / 16 |
| s05_live_tight | 96.1 | 20.71 / 3 | 0.96 / 52 | 18.95 / 4 | 18.95 / 4 | 2.97 / 18 |
| s06_rubato | 104.4 | **lost** | 3.13 / 18 | **double** | **double** | 3.98 / 17 |
| s07_swing_synco | 100.0 | 0.00 / 100 | 0.00 / 100 | 0.32 / 100 | 0.32 / 100 | 1.38 / 38 |
| s08_halftime_step | 140.0 | **lost** | 0.00 / 100 | 1.53 / 35 | 1.53 / 35 | 2.48 / 2 |
| s09_soft_sidechain | 122.0 | 0.00 / 100 | 0.00 / 100 | 1.68 / 28 | 1.68 / 28 | 2.68 / 0 |
| s10_sparse_intro | 174.0 | 0.00 / 100 | 0.00 / 100 | **half_odd** | **half_odd** | **half_odd** |
| syn_breakdown_126 | 126.0 | 0.00 / 100 | 0.00 / 100 | 1.78 / 0 | 1.78 / 0 | 2.47 / 0 |
| syn_codec_aac_apple | 128.0 | 0.00 / 100 | 0.00 / 100 | 1.92 / 0 | 1.92 / 0 | 2.97 / 0 |
| syn_codec_aac_ffmpeg | 128.0 | 0.00 / 100 | 0.00 / 100 | 1.91 / 0 | 1.91 / 0 | 2.96 / 0 |
| syn_codec_aiff | 128.0 | 0.00 / 100 | 0.00 / 100 | 1.92 / 0 | 1.92 / 0 | 2.97 / 0 |
| syn_codec_alac | 128.0 | 0.00 / 100 | 0.00 / 100 | 1.92 / 0 | 1.92 / 0 | 2.97 / 0 |
| syn_codec_mp3lame | 128.0 | 0.00 / 100 | 0.00 / 100 | 1.92 / 0 | 1.92 / 0 | 2.97 / 0 |
| syn_const_12793 | 127.9 | 0.00 / 100 | 0.00 / 100 | 1.86 / 0 | 1.86 / 0 | 2.89 / 0 |
| syn_const_128 | 128.0 | 0.00 / 100 | 0.00 / 100 | 1.92 / 0 | 1.92 / 0 | 2.97 / 0 |
| syn_const_174 | 174.0 | 0.00 / 100 | 0.00 / 100 | **half** | **half** | **half** |
| syn_halftime_140 | 140.0 | 0.00 / 100 | 0.00 / 100 | 0.96 / 100 | 0.96 / 100 | 1.34 / 37 |
| syn_live_wander | 118.9 | **lost** | 0.00 / 100 | 3.52 / 13 | **lost** | 3.52 / 13 |
| syn_offbeat_trap | 124.0 | 0.00 / 100 | 0.00 / 100 | 1.11 / 0 | 1.11 / 0 | 2.23 / 0 |
| syn_pickup_122 | 122.0 | 0.00 / 100 | 0.00 / 100 | 1.93 / 22 | 1.93 / 22 | 2.89 / 0 |
| syn_ramp_100_140 | 121.6 | **lost** | 0.00 / 100 | 6.08 / 6 | **lost** | 6.08 / 6 |
| syn_step_120_132 | 132.0 | **lost** | 0.00 / 100 | 1.96 / 0 | 1.96 / 0 | 2.78 / 0 |
| syn_waltz_150 | 150.0 | 0.00 / 100 | 0.00 / 100 | 0.83 / 100 | 0.83 / 100 | 1.83 / 32 |

## Failure cases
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
| s10_sparse_intro | synth-A | 174.00 | 259 | 182 |  Constant 174 BPM two-step. Octave trap (87), beat 3 is silent, intro has transients that are not beats. |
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
