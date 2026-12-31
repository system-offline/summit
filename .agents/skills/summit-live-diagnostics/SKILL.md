---
name: summit-live-diagnostics
description: "Triage live Summit audio glitches, CoreAudio xruns, XDJ-AZ hardware/LED/jog bugs, missing UI or Dock mismatches, and rekordbox 7 binary references. Use when debugging a live Summit build before asking the user for telemetry."
---

# Summit Live Diagnostics

Run these checks directly before asking the operator to read in-app telemetry menus.

## 1. Confirm which Summit binary is running

Sandboxed `pgrep` fails with `sysmond service not found`. Run with `BypassSandbox: true`.

```sh
pgrep -fl "Summit.app/Contents/MacOS/Summit"
```

Compare the running bundle path against `~/Documents/Summit Live/Summit.app` before chasing a bug that may belong to an older copy.

## 2. Inspect `~/Library/Logs/Summit.log` and `~/Library/Logs/Summit-diag.log`

Summit writes audio health events (`dropouts`, `overruns`, `xruns`, `worst gap`, `hal_queries`) to `~/Library/Logs/Summit.log` and bounded always-on diagnostic ring buffer lines (`diag:` entries for XDJ-AZ session transitions, notable MIDI events, deck transport transitions, and `stutter_count` deltas) to the sibling file `~/Library/Logs/Summit-diag.log`. High-rate XDJ-AZ MIDI traffic rotates each file to `.old` past 4 MiB mid-session, so always inspect both `.old` and active logs and anchor citations on `YYYY-MM-DD HH:MM:SS` timestamps rather than mutable line numbers.

```sh
tail -n 200 "$HOME/Library/Logs/Summit.log" "$HOME/Library/Logs/Summit-diag.log.old" "$HOME/Library/Logs/Summit-diag.log" 2>/dev/null || true
```

## 3. Check persisted preferences and Dock target

Perform UI and FastPrefs state live separately from standard `UserDefaults`. Run with `BypassSandbox: true`.

```sh
defaults read com.willlauer.summit.mac.fastprefs
defaults read com.apple.dock persistent-apps | grep -i summit || true
```

## 4. Query macOS unified logs for CoreAudio HAL stalls

Apple's `/usr/bin/log show` rejects fractional `.SSS` timestamps (`Failed conversion of '...'`). Always pass integer-second timestamps (`YYYY-MM-DD HH:MM:SS`) with `BypassSandbox: true`.

```sh
/usr/bin/log show --start "2026-12-29 20:45:00" --end "2026-12-29 20:47:00" --predicate 'eventMessage CONTAINS "HALS_OverloadMessage" OR eventMessage CONTAINS "HALS_IOA1Engine" OR eventMessage CONTAINS "E00002EE"'
```

Look for `0xE00002EE` (`kIOReturnIsoTooOld`) and overloaded HAL cycles alongside `worst gap` in `Summit.log`.

## 5. CoreAudio and vendored `cpal` inspection

- Probe HAL properties directly via Python `ctypes` against `/System/Library/Frameworks/CoreAudio.framework/CoreAudio`.
- Inspect vendored `cpal` CoreAudio code under `~/.cargo/registry/src/index.crates.io-*/cpal-*/src/host/coreaudio/`.

## 6. Pioneer XDJ-AZ and rekordbox 7 references

- MIDI map CSV (CSV-verified addresses and `MidiOutInterval`): `/Applications/rekordbox 7/rekordbox.app/Contents/Resources/MidiMappings/XDJ-AZ.midi.csv`.
- For targeted arm64 disassembly of the fat Mach-O `/Applications/rekordbox 7/rekordbox.app/Contents/MacOS/rekordbox`, resolve symbol addresses with `nm -arch arm64` and disassemble with `xcrun lldb --batch -a arm64` (never `xcrun llvm-objdump --disassemble-symbols` or Apple `/usr/bin/objdump`, which dump millions of lines across the whole slice). Always pass `-arch arm64` to `otool -tv` (bare `otool -tv` defaults to `x86_64`).

```sh
nm -arch arm64 -C "/Applications/rekordbox 7/rekordbox.app/Contents/MacOS/rekordbox" | grep -i MidiMapXDJAZ
otool -arch arm64 -l "/Applications/rekordbox 7/rekordbox.app/Contents/MacOS/rekordbox" | head -n 60
xcrun lldb --batch -a arm64 -f "/Applications/rekordbox 7/rekordbox.app/Contents/MacOS/rekordbox" -o "disassemble -a 0x1011206cc"
```

Always label conclusions derived from binary disassembly as static disassembly until confirmed live on hardware.
