# Lighting audit feedback log

User verdicts on audited shows. Append only; newest at the bottom. Each entry names what changed in the rubric or thresholds because of it.

## 2026-12-26 (seed, from the phase-6 brief)
- verdict: "Skrillex / Justice / Dog Blood club lighting: 1 main + 1 secondary color, deep darkness, crisp symmetric geometric hits, clean not busy." Wants variety across the song, checked at many points, not one moment.
- artifact: none (brief)
- rubric change: initial rubric and failure checklist in SKILL.md

## 2026-12-27 Life's Too Short (Rudeejay) & voltage (see you again) (lighting-reflect)
- verdict: "For each of these, they have a really high energy techno-style beat but it's like happy, so this would be at the tail end of the set, would want energy to be high and have a really big kind of euphoric drop into the beat, where everything is just moving and flowing super well. Both feel like big emotional uplifting tracks, like people know there's only a short time left in the set and everyone's just pouring out all of the energy. Right now it feels lower energy than what I want, not enough flow and pulse"
- artifact: shows/3d187c2b7f814d8c.json & shows/116d48c7c4d34a2a.json
- rubric change: added colourless-drop (`hues == 0`) and frozen/low-motion drop (`look_changes_per_beat < 0.5`) flags in `audit.py`; `strip.rs` now renders with live default `flash_limit` (3/s); generator updated for immediate phrase-0 drop flow, quarter-note Peak drop kick pump, 2-beat travelling drop sweeps, `first_drop` Earned Colour, climax build widening, tighter `dark_intro`, and high-energy Chorus drop-equivalence.

## 2026-12-27 Library-wide symmetry & L-R groove sweeps (lighting-reflect)
- verdict: "it seems like there is too much symmetry i.e. all lights moving in or moving out, haven't seen many examples with current build where we have only l-r sweeps for example" / "these would be more for a groove I think, also for different feel. for (2) this would depend on the track"
- artifact: 102-show regenerated corpus (`~/summit/data/lighting/shows/` & `shows-low/`)
- rubric change: scoped `sym >= 0.9` in `SKILL.md` to drops/architectural impacts while grooves, verses, and non-drop choruses are evaluated for track-appropriate L↔R directional contrast; updated `motion/gen.rs` (`travel` pools, `groove_2` contrast, drop-scoped mirror override, `Wave`/`Fill`/`ColourSweep`/`Answer` decoupling, `Profile::texture`/`pulse` sweep feel) and `spatial/gen.rs` (`Var::Groove` `Chase`/`Bounce` sweeps).
