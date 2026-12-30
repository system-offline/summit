# Summit Module Contracts (ICD)

Every Summit module states its boundary contract in one compact file under `docs/contracts/<module>.md`. Prose rules rot; every contract ties directly to an automated fitness test and `scripts/contract-check.sh`.

## Required Sections

Every module contract must include these exact level-2 headings:

- `## Scope` — exact file paths owned by this contract.
- `## Inputs` — events, state, or data entering the module, with units and sources.
- `## Outputs` — commands, audio buffers, visual surfaces, or side effects produced.
- `## Threading` — which threads read/write state, lock policy, and real-time guarantees.
- `## Latency Class` — one of:
  - `musical (<10 ms)`: live performance controls (transport, cues, loops, beat jumps, FX triggers, waveform grab, audio DSP). Must fire on `mouseDown`, hold zero staging timers, and avoid whole-view relayouts on visual state flips.
  - `ui (<100 ms)`: browsing, popovers, filters, panels, settings. Must complete end-to-end click-to-paint under 100 ms without hiding lag behind multi-frame timers.
  - `background`: analysis, stems, ML, export, sync. Must yield to active playback and respect `keepout.rs` / `own.rs` safety rules.
- `## Invariants` — non-negotiable rules enforced by types, assertions, or lints.
- `## Fitness Test` — exact test suite or command that proves the contract at runtime.

## ADR Requirement

Any timer (`Timer`, `Task.sleep`, `asyncAfter`, `ShellRunLoop.after`), debounce, echo hold, cache, or default gain change in a `musical` module requires an Architecture Decision Record in `docs/adr/NNNN-*.md` stating context, chosen design, rejected alternatives, and downsides, cited inline with `// ADR-NNNN`.
