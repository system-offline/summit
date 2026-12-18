# Beat Lab ground truth: format and conventions (Lab A → B, C)

Status: v1. Files: `truth/<id>.json` (one per track), `index.json` (the list), `synth/gen_synth.py` (makes the
synthetic audio), `tools/` (`bl_decode` decoder, `annotate.py`, `seed.py`, `run_real.py`, `validate_on_synth.py`),
`fixes/<id>.json` (hand corrections, applied by `run_real.py`). Audio is never in the repo:

- real tracks: referenced by core id + library path (read-only); decode them yourself through `summit_codec`
  (`tools/bl_decode IN OUT.wav`, float WAV, the engine's exact timeline);
- synthetic: `python synth/gen_synth.py OUTDIR` regenerates them bit-for-bit (seeded). Lab A's copies are in
  `/private/tmp/claude-501/s/597899920548/scratchpad/beatlab-a/synth/` (scratch: may vanish).

## The beat convention: `onset_start/1`

**A beat is the instant the drum hit that marks it starts: the first moment the transient rises out of what was
already sounding. Not the energy peak, not the perceptual centre.** Times are seconds from sample 0 of the
`summit_codec` decode (`t = sample / sample_rate`, sample positions are fractional).

Why onset start: two tracks whose attack starts coincide sum without a flam and without a comb notch in the click;
peaks of two different kicks can be 3–20 ms after their starts, by different amounts, so aligning peaks misaligns
attacks. It is also what DJ grids aim at (rekordbox lines sit at the foot of the transient).

Operational definition (what the annotator computes, `tools/annotate.py`):

1. Attack band: the mix (L+R)/2, zero-phase high-passed at 1 kHz for the click (`hi`), and zero-phase band-passed
   30–200 Hz for the body (`lo`). Zero-phase so no filter group delay enters the truth.
2. Per hit, the `hi` envelope (|x| smoothed by a 0.25 ms zero-phase window) has a baseline `b` (median over the
   8–2 ms before the hit) and an attack peak `p` (max in the first 4 ms of the rise). The onset is the last upward
   crossing of `b + 0.1·(p − b)` before the peak, linearly interpolated between samples (a constant-fraction
   discriminator at 10 %: independent of how loud the hit is).
3. Hits of one instrument are also aligned to the track's own median template of that instrument by
   cross-correlation with parabolic peak interpolation; the template's onset is found once by rule 2 on the template
   (background averages out in the template, so its foot is clean). A hit's `onset` is the template-aligned time when
   the two estimates agree within 1 ms, and is flagged otherwise. The template gives relative timing only: its
   absolute offset is the median of the per-hit rule-2 onsets of its group. Template timing is used only for drums that
   are the same sample every time (ρ ≥ 0.9 and template-vs-rule-2 scatter ≤ 0.15 ms); played drums use rule 2 per hit.
4. Synthetic tracks: the onset is the analytic start of the generated hit (exact).

## Which instrument is the beat

On a played kit several things land within a few ms of each other (hi-hat, kick, bass, a flam). One rule, used
everywhere:

1. **kick** if a kick starts within the search window of the beat;
2. else **snare** (or clap: its first burst);
3. else a tom (fills) or any other drum, labelled `other`;
4. a **hi-hat or cymbal never defines the beat** when a kick or snare is there. A beat marked only by a hat has
   `inst: "hat"`/`"other"` and is not a trusted onset (`conf < 0.8`).

Why the kick: it is what two decks have to line up (the low end, §2.1 of RESEARCH.md). The annotator enforces rule 4
with a body check: the drum's broadband (≥ 30 Hz) envelope starts a per-track constant after its click; a hit whose
timed attack is more than 2.5 ms from where its own body says it should be was timed on something else and gets the
flag `other_attack`, `conf ≤ 0.5`. When kick and hat are less than ~1 ms apart they are one attack for this purpose
(the earlier one is timed; the difference is inside the target).

Real tracks are timed on the HTDemucs **drums stem** of the same decode and cross-checked on the mix
(`dbg.mix_cfd`). Trusted (`conf ≥ 0.8`) needs both to agree within 0.5 ms. `stem_only` = masked in the mix
(`conf ≤ 0.7`); `mix_differs` = they disagree (`conf ≤ 0.6`).

Top-level fields added by the annotator: `tempo_kind` ("machine (one straight line)": the pulse is one robust line
through the trusted onsets, carried through drumless spans; or "played or edited (local pulse)"), `line_fit`,
`evidence` ("low" when fewer than 40 trusted onsets or < 10 % of beats: use such tracks for robustness scoring only,
not for sub-ms claims), `candidates` and `candidate_disagreements` (rekordbox / current analyzer vs the seed),
`rekordbox_offset_ms` (rekordbox position − Summit position for this file: subtract it from rekordbox times
before comparing; `tools/rb_offset.py`), `stats` (incl. `stem_minus_mix_ms`), and per beat `pulse_scale` (half-width in beats of the local fit; 0 = straight
line) and `dbg`. `bar_pos` comes from rekordbox's bar line where its grid is on the beat, else 0 (unknown); it has
not been checked by ear.

## Two truths per beat

- `onset`: where the drum hit of that beat actually starts (physical; `null` if the beat has no drum hit).
- `pulse`: the underlying smooth beat time (a smoothing spline through the onsets; for electronic music equal to the
  onset within tens of µs; for a live drummer the two differ by the player's microtiming, typically 3–15 ms RMS).

A grid that is a smooth tempo curve can only be scored against `pulse`; a per-beat (warped) grid can be scored
against `onset`. Report both. Sub-ms claims are only meaningful on beats with `conf ≥ 0.8` and `sigma_ms ≤ 0.3`.

## JSON

```jsonc
{
  "schema": "beatlab.truth/1",
  "id": "core3039" ,              // or "s04_live_rock"
  "kind": "real",                 // real | synthetic
  "core_id": 3039, "uid": "30c0…", "title": "…", "artist": "…",
  "path": "/Users/…/02 Killer Whales.m4a",     // read-only; synthetic: file name under OUTDIR
  "audio": {"sample_rate": 44100, "frames": 9823716, "codec": "aac", "trim_start": 2112},
  "convention": "onset_start/1",
  "bpm_median": 145.67,
  "beats_per_bar": 4,
  "beats": [
    {"i": 0, "bar_pos": 1,        // 1..4; 0 = unknown
     "pulse": 0.21547,            // s
     "onset": 0.21531,            // s, or null
     "inst": "kick",              // kick | snare | clap | hat | other | none
     "conf": 0.97,                // 0..1: is this the right event, and is it a clean one
     "sigma_ms": 0.08,            // 1-sigma timing uncertainty of `onset` (template-vs-CFD spread, noise)
     "flags": []}                 // "interp" (no hit: pulse only), "weak", "disagree", "manual", "fill", "flam"
  ],
  "sections": [{"t0": 0.0, "t1": 12.3, "kind": "no_drums", "note": "…"}],
      // steady | drift | rubato | no_drums | halftime | fill | tempo_change
  "offbeat_onsets": [..],         // optional: exact onsets of hits that are NOT on a beat (syncopation traps)
  "notes": "free text: what is hard here, what was resolved by hand"
}
```

## Scoring suggestions (for C)

Per track, on beats with an `onset` and `conf ≥ 0.8`: signed error `e = grid_beat − onset` (nearest grid beat within
±¼ beat), then median(e) (bias: convention offset), MAD and RMS of `e − median(e)` (precision), max |e|, and the share
of beats within 0.25 / 0.5 / 1 / 2 / 5 ms. Do the same against `pulse` for smooth grids. Keep the classic
F-measure(±70 ms)/CMLt/AMLt so octave and phase errors are visible separately from precision. See `RESEARCH.md` §2.
