# ADR-0005: Direct FramedPopover open instead of 5-step timer staging

## Status
Accepted (2026-12-29)

## Context
`FramedPopover.stage` split opening a transient `NSPopover` across 5 sequential `ShellRunLoop.after(0.009)` steps (`FramedPopoverBox` wrapper + delayed child insert) to avoid a reported 15 to 25 ms single-frame hitch, and set `justClosed` lockouts of `0.25` s (`FramedPopover`) and `0.40` s (`PKPopover`). In practice, opening a tag filter popover took `84.78` ms end to end, and quick re-clicks were silently swallowed.

## Decision
- Open `FramedPopover` directly in one step (`p.contentViewController = vc; p.show(...)`) with zero staging timers, and remove the dead `FramedPopoverBox` wrapper.
- Tighten `FramedPopover.justClosed` to `0.10` s (`popoverDidClose` fallback offset `0.05` s) and `PKPopover.justClosed` to `0.12` s.

## Measured Comparison (`ContractLatencyTests`, `--optimized`, 2 decks with deck 0 playing, `audio hardware used: no`)
| Strategy | Total open latency | Max single pump tick |
|---|---:|---:|
| Baseline (5-step `ShellRunLoop.after(0.009)`) | `84.78` ms | `17.80` ms |
| Option A (Direct 1-step open) | `27.39` ms | `10.04` ms |

Option A reduced total open latency by `57.39` ms (3.1x faster) and also reduced `maxTick` by `7.76` ms. Option B (`ShellRunLoop.next` 1-turn defer) was not needed because Option A stayed well under the `25` ms tick threshold.

## Rejected Alternatives
- **Keep the 5-step `9` ms staging chain.** Rejected because it added `57.39` ms of wall-clock latency without beating direct open on `maxTick`.
- **Keep `0.25` s / `0.40` s `justClosed` lockouts.** Rejected because they swallow deliberate quick re-clicks.

## Consequences
- **Pros.** Popovers appear 3.1x faster, code is 74 lines simpler (`FramedPopoverBox` and `run(_:)` removed), and deliberate re-clicks reopen immediately after `0.10` to `0.12` s.
- **Cons.** SwiftUI `TrackFilterPopover` still does its internal progressive row reveal inside the opened popover; if a future heavier popover exceeds `25` ms single-frame cost, optimize its body or revisit a single `ShellRunLoop.next` turn.
