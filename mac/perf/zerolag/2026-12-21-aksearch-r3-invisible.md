<!-- aksearch round 3, invisible, SUMMIT_ZEROLAG_SCREENS=search,settings,map,tree,discover,sync,tagging. 'switch' rows here are first visits (each screen is visited once). Revisits (ScreenRevisitTests / ScreenShowProbeTests): settings 38 -> 15 ms, map 20 -> 12, tree 22 -> 12, 0 layouts/s hidden. -->
# Zero-lag proof — aksearch round 3

2026-12-21T10:44:53Z · optimized build: yes · built-in display 120 Hz, visible window · load avg 11.8 → 16.1 (14 cores)

Scenario: 4 decks playing, key lock + sync, Beat FX (echo, reverb) + colour FX, FX panel open, lighting High, 100,000 tracks, 200 playlists, 300 tags, stem-separation stand-in load. Synthetic NSEvents through AppKit's event path.

Gates: presented-frame interval ≤ 12.3 ms and 0 dropped; input → next presented frame p99 ≤ 16.7 ms; menu open < 50 ms; 0 hangs > 16 ms.

**6 of 25 scenarios fail.**

Mode: invisible harness (frame = the main thread serving a 120 Hz display cycle; input → that frame's commit). The HTML report has a frame-interval graph per worst scenario.

## By screen (worst row)

| Screen | scenarios | fail | worst frame ms | dropped | input p99 ms | menu open ms | hangs |
|---|---|---|---|---|---|---|---|
| map | 3 | 2 | 63.2 | 9 | 63.8 | – | 1 |
| settings | 4 | 1 | 60.9 | 6 | 60.3 | – | 1 |
| tree | 4 | 1 | 44.4 | 4 | 32.2 | – | 1 |
| discover | 3 | 1 | 26.9 | 3 | 25.2 | – | 1 |
| sync | 3 | 1 | 17.0 | 1 | 23.4 | – | 0 |
| search | 5 | 0 | 12.0 | 0 | 12.2 | 5.3 | 0 |
| tagging | 3 | 0 | 9.7 | 0 | 9.6 | – | 0 |

## Every scenario (worst first)

| | Size | Screen | Interaction | Target | frames | p50 | p99 | max | dropped | input p99 / max | → glass p50 | menu open | menu key p99 | hangs (worst) | CPU/frame p99 | Fails |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| **FAIL** | 1512×982 | map | switch | sidebar → map | 67 | 8.4 | 63.2 | 63.2 | 7 | 63.8 / 63.8 | 0.0 | – | – | 1 (57 ms) | 60.0 | frame 63.2 ms > 12.3; 7 dropped; input→frame p99 63.8 ms; 1 hangs (worst 57 ms) |
| **FAIL** | 1512×982 | settings | switch | sidebar → settings | 67 | 8.4 | 60.9 | 60.9 | 6 | 60.3 / 60.3 | 0.0 | – | – | 1 (58 ms) | 58.9 | frame 60.9 ms > 12.3; 6 dropped; input→frame p99 60.3 ms; 1 hangs (worst 59 ms) |
| **FAIL** | 1512×982 | tree | switch | sidebar → tree | 69 | 8.4 | 44.4 | 44.4 | 4 | 32.2 / 32.2 | 0.0 | – | – | 1 (28 ms) | 6.0 | frame 44.4 ms > 12.3; 4 dropped; input→frame p99 32.2 ms; 1 hangs (worst 28 ms) |
| **FAIL** | 1512×982 | discover | switch | sidebar → discover | 71 | 8.4 | 26.9 | 26.9 | 3 | 25.2 / 25.2 | 0.0 | – | – | 1 (18 ms) | 6.5 | frame 26.9 ms > 12.3; 3 dropped; input→frame p99 25.2 ms; 1 hangs (worst 18 ms) |
| **FAIL** | 1512×982 | map | typing | shell.search · FlatSearchTextField @1130,13 | 290 | 8.4 | 8.5 | 21.9 | 2 | 7.7 / 7.7 | 0.0 | – | – | 0 | 0.9 | frame 21.9 ms > 12.3; 2 dropped |
| **FAIL** | 1512×982 | sync | switch | sidebar → sync | 72 | 8.4 | 17.0 | 17.0 | 1 | 23.4 / 23.4 | 0.0 | – | – | 0 | 3.8 | frame 17.0 ms > 12.3; 1 dropped; input→frame p99 23.4 ms |
| PASS | 1512×982 | search | context menu | TrackTable.search.songs @201,157 | 13 | 8.4 | 12.0 | 12.0 | 0 | – | – | 5.3 (535 items) | 0.3 | 0 | 10.2 |  |
| PASS | 1512×982 | settings | typing | shell.search · FlatSearchTextField @1130,13 | 291 | 8.4 | 8.5 | 11.4 | 0 | 8.3 / 8.3 | 0.0 | – | – | 0 | 0.7 |  |
| PASS | 1512×982 | search | idle | 4 decks playing, no input | 72 | 8.4 | 11.2 | 11.2 | 0 | – | – | – | – | 0 | 0.2 |  |
| PASS | 1512×982 | settings | scroll | shell.main · DocumentView @201,44 (495 pt) | 292 | 8.4 | 8.5 | 10.2 | 0 | 5.7 / 6.4 | 0.0 | – | – | 0 | 1.3 |  |
| PASS | 1512×982 | tagging | switch | sidebar → tagging | 73 | 8.4 | 9.7 | 9.7 | 0 | 9.6 / 9.6 | 0.0 | – | – | 0 | 4.1 |  |
| PASS | 1512×982 | tree | typing | shell.search · FlatSearchTextField @1130,13 | 291 | 8.4 | 8.5 | 9.8 | 0 | 7.6 / 7.6 | 0.0 | – | – | 0 | 0.5 |  |
| PASS | 1512×982 | discover | typing | shell.search · FlatSearchTextField @1130,13 | 291 | 8.4 | 8.5 | 9.7 | 0 | 8.1 / 8.1 | 0.0 | – | – | 0 | 0.4 |  |
| PASS | 1512×982 | search | switch | sidebar → search | 74 | 8.4 | 8.9 | 8.9 | 0 | 12.2 / 12.2 | 0.0 | – | – | 0 | 8.5 |  |
| PASS | 1512×982 | search | typing | search.field · FlatSearchTextField @242,62 | 290 | 8.4 | 8.5 | 8.7 | 0 | 9.0 / 9.0 | 0.0 | – | – | 0 | 0.4 |  |
| PASS | 1512×982 | tagging | typing | shell.search · FlatSearchTextField @1130,13 | 291 | 8.4 | 8.5 | 8.5 | 0 | 8.5 / 8.5 | 0.0 | – | – | 0 | 0.4 |  |
| PASS | 1512×982 | sync | typing | shell.search · FlatSearchTextField @1130,13 | 291 | 8.4 | 8.5 | 8.5 | 0 | 8.2 / 8.2 | 0.0 | – | – | 0 | 0.5 |  |
| PASS | 1512×982 | tree | typing | shell.main · FlatSearchTextField @238,80 | 291 | 8.4 | 8.5 | 8.5 | 0 | 8.1 / 8.1 | 0.0 | – | – | 0 | 0.6 |  |
| PASS | 1512×982 | search | scroll | search.songs · TrackTable.search.songs @201,129 (0 pt) | 293 | 8.4 | 8.5 | 8.5 | 0 | 1.2 / 8.5 | 0.0 | – | – | 0 | 0.5 |  |
| PASS | 1512×982 | sync | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.3 |  |
| PASS | 1512×982 | settings | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.7 |  |
| PASS | 1512×982 | map | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.8 |  |
| PASS | 1512×982 | discover | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.5 |  |
| PASS | 1512×982 | tagging | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.2 |  |
| PASS | 1512×982 | tree | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 1.8 |  |

## Hang stacks (worst 15 scenarios)

### 1512×982 map › switch › sidebar → map

```
57 ms stall (56 ms main-thread CPU) in “1512×982 map › switch › sidebar → map”
    libswiftCore.dylib  swift_retain
    SwiftUICore  initializeWithCopy value witness for SwiftUI.Update.Action
    libswiftCore.dylib  swift_arrayInitWithCopy
    SwiftUICore  merged generic specialization <SwiftUI.Update.Action> of Swift._ArrayBuffer._consumeAndCreateNew(bufferIsUnique: Swift.Bool, minimumCapacity: Swift.Int, growForAppend: Swift.Bool) -> Swift._ArrayBuffer<A>
        …
```

### 1512×982 settings › switch › sidebar → settings

```
59 ms stall (58 ms main-thread CPU) in “1512×982 settings › switch › sidebar → settings”
    libsystem_malloc.dylib  malloc_good_size
    CoreFoundation  -[__NSArrayM insertObject:atIndex:]
    AppKit  NSDP_getComputedPropertyValue
    AppKit  __cons_NSDP_NSDPTypeLongLong_block_invoke_3
        …
```

### 1512×982 tree › switch › sidebar → tree

```
28 ms stall (25 ms main-thread CPU) in “1512×982 tree › switch › sidebar → tree”
    libobjc.A.dylib  lookUpImpOrForward
    libobjc.A.dylib  lookUpImpOrForward
    libobjc.A.dylib  _objc_msgSend_uncached
    AppKit  -[NSView(NSConstraintBasedLayoutInternal) _updateAutoresizingConstraints]
        …
    SummitPackageTests  @objc Summit.KeptHostingView.layout() -> ()
```

### 1512×982 discover › switch › sidebar → discover

```
18 ms stall (14 ms main-thread CPU) in “1512×982 discover › switch › sidebar → discover”
    libobjc.A.dylib  objc_msgSend
    AppKit  _findAnySubviewNeedingAutoLayoutEngine
    AppKit  _findAnySubviewNeedingAutoLayoutEngine
    AppKit  _findAnySubviewNeedingAutoLayoutEngine
        …
```


## Notes

- 1512×982 map: nothing scrollable on screen
- 1512×982: clicking shell.search · FlatSearchTextField @1130,13 didn't focus it (focused directly)
- 1512×982 tagging: nothing scrollable on screen
- 1512×982: clicking shell.search · FlatSearchTextField @1130,13 didn't focus it (focused directly)
- 1512×982 tree: nothing scrollable on screen
- 1512×982: clicking shell.search · FlatSearchTextField @1130,13 didn't focus it (focused directly)
- 1512×982: clicking shell.main · FlatSearchTextField @238,80 didn't focus it (focused directly)
- 1512×982 search: search.songs · TrackTable.search.songs @201,129 didn't move when flicked
- 1512×982 discover: nothing scrollable on screen
- 1512×982: clicking shell.search · FlatSearchTextField @1130,13 didn't focus it (focused directly)
- 1512×982 sync: nothing scrollable on screen
- 1512×982: clicking shell.search · FlatSearchTextField @1130,13 didn't focus it (focused directly)
- 1512×982: clicking shell.search · FlatSearchTextField @1130,13 didn't focus it (focused directly)

Method: a 4×4 pt CAMetalLayer probe in the window presents a drawable on every display-link tick (main run loop, common modes, so it also ticks inside menu / slider / scroll tracking loops); intervals are between `presentedTime`s (what reached the glass). Input latency = event post → presented time of the first probe frame after the main run loop handled it. Menu open = click → menu tracking began → first presented frame. Menu key = arrow key → `highlightedItem` changed (or submenu tracking began). Hangs: main-thread watchdog (2 ms heartbeat, > 16 ms gaps, stack captured mid-hang). Source: mac/Tests/UIQATests/ZeroLagProofTests.swift.
