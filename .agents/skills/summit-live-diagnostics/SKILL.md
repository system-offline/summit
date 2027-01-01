---
name: summit-live-diagnostics
description: "Triage live Summit audio glitches, CoreAudio xruns, XDJ-AZ hardware/LED/jog bugs, UI freezes, compositor wedges, WindowServer CPU spikes, hard reboots, disk or memory storms, missing UI or Dock mismatches, and rekordbox 7 binary references. Use when debugging a live Summit build before asking the user for telemetry."
---

# Summit Live Diagnostics

Run these checks directly before asking the operator to read in-app telemetry menus.

## 1. Confirm which Summit binary is running

Sandboxed `pgrep` fails with `sysmond service not found`. Run with `BypassSandbox: true`.

```sh
pgrep -fl "Summit.app/Contents/MacOS/Summit"
```

Compare the running bundle path against `~/Documents/Summit Live/Summit.app` before chasing a bug that may belong to an older copy.

## 2. Inspect `~/Library/Logs/Summit.log`, `Summit-diag.log`, and `Summit-watchdog.log`

Summit writes audio health events (`dropouts`, `overruns`, `xruns`, `worst gap`, `hal_queries`) to `~/Library/Logs/Summit.log`, bounded always-on Rust diagnostic ring buffer lines (`diag:` entries for XDJ-AZ session transitions, notable MIDI events, deck transport transitions, and `stutter_count` deltas) to `~/Library/Logs/Summit-diag.log`, and low-volume Swift compositor/watchdog lines (`diag: watchdog ...` for main-thread stalls, display-link wedges, Metal drawable waits/nil streaks/inflight skips, GPU encode stalls, memory watermarks, and display/window topology) to the dedicated `~/Library/Logs/Summit-watchdog.log`. Older builds also wrote watchdog lines to `Summit-diag.log`. High-rate XDJ-AZ MIDI traffic rotates `Summit-diag.log` to `.old` past 4 MiB mid-session, so inspect both `.old` and active logs and anchor citations on `YYYY-MM-DD HH:MM:SS` timestamps rather than mutable line numbers.

```sh
tail -n 200 "$HOME/Library/Logs/Summit.log" "$HOME/Library/Logs/Summit-watchdog.log" "$HOME/Library/Logs/Summit-diag.log.old" "$HOME/Library/Logs/Summit-diag.log" 2>/dev/null || true
```

## 3. Check persisted preferences and Dock target

Perform UI and FastPrefs state live separately from standard `UserDefaults`. Run with `BypassSandbox: true`.

```sh
defaults read com.willlauer.summit.mac.fastprefs
defaults read com.apple.dock persistent-apps | grep -i summit || true
```

## 4. Query macOS unified logs safely (CoreAudio HAL and cross-reboot windows)

Always invoke `/usr/bin/log` explicitly (bare `log` is shadowed by zsh's builtin). Always bound `--start`, `--end`, and `--predicate` so queries never spin at 100% CPU, and pass integer-second timestamps (`YYYY-MM-DD HH:MM:SS`, not fractional `.SSS`, which `/usr/bin/log show` rejects) with `BypassSandbox: true`.

```sh
/usr/bin/log show --start "2026-12-29 20:45:00" --end "2026-12-29 20:47:00" --predicate 'eventMessage CONTAINS "HALS_OverloadMessage" OR eventMessage CONTAINS "HALS_IOA1Engine" OR eventMessage CONTAINS "E00002EE"'
```

Across `ResetCounter` hard reboots, `--start`/`--end` can return empty or post-reboot lines. Verify coverage in `/var/db/diagnostics/Persist/` first, then dump bounded `--info --style compact` output and filter timestamps with `awk`:

```sh
ls -lt /var/db/diagnostics/Persist/ | head -n 10
/usr/bin/log show --info --style compact --start "2026-12-31 16:30:00" --end "2026-12-31 17:10:00" --predicate 'process == "WindowServer" OR process == "Summit"' | awk '$1=="2026-12-31" && $2>="16:33:00" && $2<="17:07:00"'
```

Look for `0xE00002EE` (`kIOReturnIsoTooOld`) and overloaded HAL cycles alongside `worst gap` in `Summit.log`.

## 5. Host compositor, freeze, and resource forensics

> **Safety rule:** Never run `sample`, `footprint`, or `vmmap` against any Summit PID while audio is playing or a gig set may be active. Those tools suspend the Mach task, stalling the real-time CoreAudio callback and causing audible dropouts. Wait until audio is confirmed idle or reproduce in a headless scratch run.

When triaging UI freezes, compositor wedges, `WindowServer` CPU spikes, hard reboots, or disk/memory storms:

1. Check `/Library/Logs/DiagnosticReports/` for `ResetCounter-*.diag`, `WindowServer*.cpu_resource.diag`, and `Summit*.diag` / `*.ips` covering the incident window.
2. Check `~/Library/Logs/Summit-watchdog.log` (and `Summit-diag.log` on older builds) for `diag: watchdog` lines covering main-thread stalls, perform/viz/generic display-link wedges, slow GPU encodes, wave drawable waits/nil streaks/stuck events, `phys_mb`/`peak_mb`/`internal_mb`/`compressed_mb` watermarks, and display/window transitions.
3. Query `/usr/bin/log show` (bounded per Section 4) for SkyLight/WindowServer `Defer Lock`, `synchronize timed out`, and `display .* has become stuck` Watchdog lines, checking `/var/db/diagnostics/Persist/` when a hard reboot occurred.

```sh
ls -lt /Library/Logs/DiagnosticReports/ | grep -E "ResetCounter|WindowServer|Summit" | head -n 20
grep -n "diag: watchdog" "$HOME/Library/Logs/Summit-watchdog.log" "$HOME/Library/Logs/Summit-diag.log.old" "$HOME/Library/Logs/Summit-diag.log" 2>/dev/null | tail -n 100
```

## 6. CoreAudio and vendored `cpal` inspection

- Probe HAL properties directly via Python `ctypes` against `/System/Library/Frameworks/CoreAudio.framework/CoreAudio`.
- Inspect vendored `cpal` CoreAudio code under `~/.cargo/registry/src/index.crates.io-*/cpal-*/src/host/coreaudio/`.

## 7. Pioneer XDJ-AZ and rekordbox 7 references

- MIDI map CSV (CSV-verified addresses and `MidiOutInterval`): `/Applications/rekordbox 7/rekordbox.app/Contents/Resources/MidiMappings/XDJ-AZ.midi.csv`.
- For targeted arm64 disassembly of the fat Mach-O `/Applications/rekordbox 7/rekordbox.app/Contents/MacOS/rekordbox`, resolve symbol addresses with `nm -arch arm64` and disassemble with `xcrun lldb --batch -a arm64` (never `xcrun llvm-objdump --disassemble-symbols` or Apple `/usr/bin/objdump`, which dump millions of lines across the whole slice). Always pass `-arch arm64` to `otool -tv` (bare `otool -tv` defaults to `x86_64`).

```sh
nm -arch arm64 -C "/Applications/rekordbox 7/rekordbox.app/Contents/MacOS/rekordbox" | grep -i MidiMapXDJAZ
otool -arch arm64 -l "/Applications/rekordbox 7/rekordbox.app/Contents/MacOS/rekordbox" | head -n 60
xcrun lldb --batch -a arm64 -f "/Applications/rekordbox 7/rekordbox.app/Contents/MacOS/rekordbox" -o "disassemble -a 0x1011206cc"
```

Always label conclusions derived from binary disassembly as static disassembly until confirmed live on hardware.
