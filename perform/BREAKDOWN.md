# Song breakdown

What changes on which bar, how the tension runs, and when the next big moment comes. Made from the section
analysis alone (`analysis/src/breakdown.rs`): no audio pass of its own, about 30 µs a track on top of the sections.

## Reading it

`breakdown.get {id | uid, compute?: bool = true}` →
`{"breakdown": Breakdown | null, "status": "done" | "computed" | "missing" | "failed", "error"?}`

- Lazy: `analysis.queue_missing` never queues it. The first read analyses the track on the calling thread (decode and
  sections), so call it off the main thread. `compute: false` only looks.
- Stored as the `breakdown` blob with a fingerprint of the grid and the sections it was made on. After a grid edit, a
  re-analysis or new sections the stored one is `missing`, and the next read makes a new one.
- From Rust: `breakdown::breakdown(&Analysis) -> Breakdown`, for code that already has the section analysis.

```
Breakdown { version, bpm, bars: [Bar], moments: [Moment] }
Bar    { t, energy, low, bright, density, kicks, tension, to_peak? }
Moment { kind, t, end, bar, size, on_section }
```

Times are seconds in the track; `bar` is an index into `bars`. Levels are 0..1 within the track.

| field | meaning |
|---|---|
| `low` | the low end of the mix: bass line and kick together |
| `density` | onsets in the bar against the track's busy bars |
| `tension` | how strongly the bar leans on the next drop or chorus: climbs over at most 16 bars, highest in the last bar before it, 0 inside a peak and after the last one |
| `to_peak` | bars until the next drop or chorus (0 = starts here); absent after the last one |
| `size` | 0..1, how big the change is within this track: scale a reaction by it, or skip the small ones |
| `on_section` | it lands on a section start |

| kind | meaning | `t`..`end` |
|---|---|---|
| `low_in` `low_out` | the low end comes in / goes, for at least two bars | point |
| `kick_in` `kick_out` | the same for the kick | point |
| `lift` `fall` | the level steps by 2 dB or more with low end and kick unchanged | point |
| `pull_back` | the low end is pulled for the last 1–7 beats before a bar | the stretch; `end` is where it lands |
| `fill` | a roll or a burst of extra hits before a bar | the same |
| `stop` | everything stops | the same |
| `second_hit` | inside a drop or chorus, on a 4-bar line, the full sound lands again after one of those three | point |

A pull-back, fill or stop that comes round every bar or two is the groove, and is left out.

## Uses

- Lighting: ramp with `tension`, count in with `to_peak`, blackout on `stop`, a second accent on `second_hit`, a layer
  more or less on `low_in` / `low_out`.
- Perform: "12 bars to the drop"; mix in on `low_out`, swap on `low_in`.
- The Grid & Cue editor shows the whole song's as a lane under the overview (Analysis marks on).

## How good it is

`cargo run --release -p summit_analysis --example breakdown_lab -- FRAMES_DIR [--truth DIR] [--mix] [--show]`

With the structure model's sections (`--mix`: without it, only the peaks and tension differ). The song set was not
used to choose any threshold.

| | 43 anchors | 45 held-out songs |
|---|---|---|
| a stem really moves by 6 dB or more that way within a bar: low end in / out | 93 % (any bar: 25 %) | 77 % (20 %) |
| the same, kick in / out | 70 % (14 %) | 77 % (9 %) |
| labelled stops and fills that some moment lands on (± 1 bar) | 67 % of 24 | 67 % of 36 |
| labelled peak entries found on the exact bar (the sections' own score) | 85 % of 115 | 59 % of 135 |
| tension at 0.5 or more in the bar before a labelled peak | 103 of 115 | 88 of 135 |
| tension at 0.2 or less on the labelled peak | 110 of 115 | 121 of 135 |

Against "the bass or drum stem goes silent or comes back" (within 12 dB of its loud bars, gone 20 dB under) the low
end moments are right only 43 % / 41 % of the time: many are a part getting clearly thinner or fuller, not silence.

It inherits the sections' mistakes: a chorus the sections missed has no tension before it. Without the structure model
(no prepared stems) the sections are weaker, and so is the tension. `lift`, `fall` and `second_hit` have no truth to
score against; they were only looked at on a few tracks.
