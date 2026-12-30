# ADR-0001: Keep -6 dB Perform headroom and match Library player gain

## Status
Accepted (2026-12-29)

## Context
Users reported that Perform view sounded much quieter than Library view. Investigation showed Perform stacks `-6.0` dB master bus headroom (`AudioOutputModel.headroomDb`), `0.8^2` (`-3.88` dB) headphone taper, `cue_mix = 0.5` (`-3.01` dB on stereo output), and `-11.0` LUFS auto-gain (~`-2.5` dB on dance tracks), whereas Library `PlayerStore` played raw files at linear `0.8` (`-1.94` dB).

## Decision
Keep Perform's `-6.0` dB default headroom pad and `0.8` master/headphone defaults, and match Library `PlayerStore` to Perform's squared volume curve, `headroomDb` pad, and `-11.0` LUFS auto-gain (synced from `AudioOutputModel` at launch and on setting changes).

## Rejected Alternatives
- **Set Perform default `headroomDb` to `0.0` dB and master/headphone defaults to `1.0`.** Rejected by the user because summing 2 to 4 loud tracks without headroom slams the master limiter and causes audible pumping.

## Consequences
- **Pros.** Stacked decks sum cleanly without hitting the limiter, and auditioning in Library matches mixing volume in Perform.
- **Cons.** Both Library and Perform require higher Mac/headphone output gain than raw unattenuated media players. Unmeasured tracks in Library fall back to `0.0` dB auto-gain until analyzed.
