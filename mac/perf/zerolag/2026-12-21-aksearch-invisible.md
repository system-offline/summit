# Zero-lag proof — aksearch

2026-12-21T08:05:23Z · optimized build: yes · built-in display 120 Hz, visible window · load avg 29.2 → 29.9 (14 cores)

Scenario: 4 decks playing, key lock + sync, Beat FX (echo, reverb) + colour FX, FX panel open, lighting High, 100,000 tracks, 200 playlists, 300 tags, stem-separation stand-in load. Synthetic NSEvents through AppKit's event path.

Gates: presented-frame interval ≤ 12.3 ms and 0 dropped; input → next presented frame p99 ≤ 16.7 ms; menu open < 50 ms; 0 hangs > 16 ms.

**18 of 44 scenarios fail.**

Mode: invisible harness (frame = the main thread serving a 120 Hz display cycle; input → that frame's commit). The HTML report has a frame-interval graph per worst scenario.

## By screen (worst row)

| Screen | scenarios | fail | worst frame ms | dropped | input p99 ms | menu open ms | hangs |
|---|---|---|---|---|---|---|---|
| settings | 14 | 3 | 449.2 | 63 | 433.2 | 0.0 | 1 |
| controllers | 6 | 3 | 79.2 | 13 | 79.9 | – | 1 |
| map | 3 | 2 | 67.5 | 8 | 66.2 | – | 1 |
| downloads | 3 | 2 | 46.8 | 7 | 41.5 | – | 1 |
| tree | 4 | 3 | 31.3 | 4 | 26.7 | – | 1 |
| sync | 3 | 2 | 18.6 | 2 | 27.8 | – | 0 |
| search | 5 | 2 | 16.1 | 2 | 13.2 | 4.2 | 0 |
| discover | 3 | 1 | 16.0 | 1 | 18.5 | – | 0 |
| tagging | 3 | 0 | 9.8 | 0 | 8.5 | – | 0 |

## Every scenario (worst first)

| | Size | Screen | Interaction | Target | frames | p50 | p99 | max | dropped | input p99 / max | → glass p50 | menu open | menu key p99 | hangs (worst) | CPU/frame p99 | Fails |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| **FAIL** | 1512×982 | settings | switch | sidebar → settings | 75 | 8.4 | 449.2 | 449.2 | 53 | 433.2 / 433.2 | 0.0 | – | – | 1 (447 ms) | 22.2 | frame 449.2 ms > 12.3; 53 dropped; input→frame p99 433.2 ms; 1 hangs (worst 448 ms) |
| **FAIL** | 1512×982 | controllers | switch | sidebar → controllers | 73 | 8.4 | 79.2 | 79.2 | 10 | 79.9 / 79.9 | 0.0 | – | – | 1 (77 ms) | 78.2 | frame 79.2 ms > 12.3; 10 dropped; input→frame p99 79.9 ms; 1 hangs (worst 77 ms) |
| **FAIL** | 1512×982 | map | switch | sidebar → map | 65 | 8.4 | 67.5 | 67.5 | 7 | 66.2 / 66.2 | 0.0 | – | – | 1 (59 ms) | 65.9 | frame 67.5 ms > 12.3; 7 dropped; input→frame p99 66.2 ms; 1 hangs (worst 59 ms) |
| **FAIL** | 1512×982 | downloads | switch | sidebar → downloads | 68 | 8.4 | 46.8 | 46.8 | 5 | 41.5 / 41.5 | 0.0 | – | – | 1 (39 ms) | 44.7 | frame 46.8 ms > 12.3; 5 dropped; input→frame p99 41.5 ms; 1 hangs (worst 40 ms) |
| **FAIL** | 1512×982 | tree | switch | sidebar → tree | 71 | 8.4 | 31.3 | 31.3 | 3 | 26.7 / 26.7 | 0.0 | – | – | 1 (21 ms) | 26.8 | frame 31.3 ms > 12.3; 3 dropped; input→frame p99 26.7 ms; 1 hangs (worst 22 ms) |
| **FAIL** | 1512×982 | settings | typing | shell.search · FlatSearchTextField @1130,13 | 290 | 8.4 | 8.5 | 23.9 | 3 | 9.9 / 9.9 | 0.0 | – | – | 0 | 0.5 | frame 23.9 ms > 12.3; 3 dropped |
| **FAIL** | 1512×982 | settings | scroll | shell.main · DocumentView @201,44 (495 pt) | 285 | 8.4 | 19.7 | 20.6 | 7 | 13.8 / 17.5 | 0.0 | – | – | 0 | 15.8 | frame 20.6 ms > 12.3; 7 dropped |
| **FAIL** | 1512×982 | downloads | typing | shell.search · FlatSearchTextField @1130,13 | 290 | 8.4 | 8.5 | 21.7 | 2 | 7.7 / 7.7 | 0.0 | – | – | 0 | 0.5 | frame 21.7 ms > 12.3; 2 dropped |
| **FAIL** | 1512×982 | sync | switch | sidebar → sync | 74 | 8.4 | 18.6 | 18.6 | 1 | 27.8 / 27.8 | 0.0 | – | – | 0 | 10.5 | frame 18.6 ms > 12.3; 1 dropped; input→frame p99 27.8 ms |
| **FAIL** | 1512×982 | map | typing | shell.search · FlatSearchTextField @1130,13 | 290 | 8.4 | 8.5 | 20.0 | 1 | 7.6 / 7.6 | 0.0 | – | – | 0 | 0.9 | frame 20.0 ms > 12.3; 1 dropped |
| **FAIL** | 1512×982 | controllers | typing | shell.search · FlatSearchTextField @1130,13 | 290 | 8.4 | 8.5 | 18.5 | 2 | 15.2 / 15.2 | 0.0 | – | – | 0 | 0.5 | frame 18.5 ms > 12.3; 2 dropped |
| **FAIL** | 1512×982 | controllers | typing | shell.main · NSTextField @217,381 | 289 | 8.4 | 8.5 | 17.0 | 1 | 8.5 / 8.5 | 0.0 | – | – | 0 | 0.5 | frame 17.0 ms > 12.3; 1 dropped |
| **FAIL** | 1512×982 | discover | switch | sidebar → discover | 72 | 8.4 | 16.0 | 16.0 | 1 | 18.5 / 18.5 | 0.0 | – | – | 0 | 6.5 | frame 16.0 ms > 12.3; 1 dropped; input→frame p99 18.5 ms |
| **FAIL** | 1512×982 | search | context menu | TrackTable.search.songs @201,157 | 13 | 8.4 | 16.1 | 16.1 | 1 | – | – | 4.2 (535 items) | 0.4 | 0 | 10.2 | frame 16.1 ms > 12.3; 1 dropped |
| **FAIL** | 1512×982 | search | switch | sidebar → search | 74 | 8.4 | 14.0 | 14.0 | 1 | 13.2 / 13.2 | 0.0 | – | – | 0 | 10.9 | frame 14.0 ms > 12.3; 1 dropped |
| **FAIL** | 1512×982 | sync | typing | shell.search · FlatSearchTextField @1130,13 | 290 | 8.4 | 8.5 | 12.8 | 1 | 7.5 / 7.5 | 0.0 | – | – | 0 | 0.4 | frame 12.8 ms > 12.3; 1 dropped |
| **FAIL** | 1512×982 | tree | typing | shell.search · FlatSearchTextField @1130,13 | 291 | 8.4 | 8.5 | 12.5 | 1 | 8.1 / 8.1 | 0.0 | – | – | 0 | 0.4 | frame 12.5 ms > 12.3; 1 dropped |
| **FAIL** | 1512×982 | tree | typing | shell.main · FlatSearchTextField @238,80 | 291 | 8.4 | 8.5 | 12.4 | 0 | 8.6 / 8.6 | 0.0 | – | – | 0 | 0.4 | frame 12.4 ms > 12.3 |
| PASS | 1512×982 | controllers | scroll | shell.main · DocumentView @481,311 (495 pt) | 292 | 8.4 | 10.9 | 11.6 | 0 | 9.2 / 10.7 | 0.0 | – | – | 0 | 5.9 |  |
| PASS | 1512×982 | discover | typing | shell.search · FlatSearchTextField @1130,13 | 291 | 8.4 | 8.5 | 10.0 | 0 | 6.9 / 6.9 | 0.0 | – | – | 0 | 0.4 |  |
| PASS | 1512×982 | tagging | switch | sidebar → tagging | 73 | 8.4 | 9.8 | 9.8 | 0 | 8.3 / 8.3 | 0.0 | – | – | 0 | 4.7 |  |
| PASS | 1512×982 | tagging | typing | shell.search · FlatSearchTextField @1130,13 | 291 | 8.4 | 8.5 | 8.5 | 0 | 8.5 / 8.5 | 0.0 | – | – | 0 | 0.4 |  |
| PASS | 1512×982 | search | typing | search.field · FlatSearchTextField @242,62 | 291 | 8.4 | 8.5 | 8.5 | 0 | 8.1 / 8.1 | 0.0 | – | – | 0 | 0.4 |  |
| PASS | 1512×982 | search | scroll | search.songs · TrackTable.search.songs @201,129 (0 pt) | 292 | 8.4 | 8.5 | 8.5 | 0 | 6.1 / 6.2 | 0.0 | – | – | 0 | 0.4 |  |
| PASS | 1512×982 | controllers | scroll | shell.main · DocumentView @201,89 (495 pt) | 293 | 8.4 | 8.5 | 8.8 | 0 | 3.0 / 3.2 | 0.0 | – | – | 0 | 2.4 |  |
| PASS | 1512×982 | settings | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 2.5 |  |
| PASS | 1512×982 | controllers | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.9 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @463,290 | 12 | 8.4 | 8.5 | 8.5 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 0.4 |  |
| PASS | 1512×982 | map | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.7 |  |
| PASS | 1512×982 | tree | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 1.2 |  |
| PASS | 1512×982 | tagging | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.2 |  |
| PASS | 1512×982 | discover | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.2 |  |
| PASS | 1512×982 | search | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.2 |  |
| PASS | 1512×982 | downloads | idle | 4 decks playing, no input | 73 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.6 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @959,260 | 12 | 8.4 | 8.5 | 8.5 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 0.4 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @711,260 | 12 | 8.4 | 8.5 | 8.5 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 0.4 |  |
| PASS | 1512×982 | sync | idle | 4 decks playing, no input | 73 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.2 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @711,290 | 12 | 8.4 | 8.5 | 8.5 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 0.4 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @1207,260 | 12 | 8.4 | 8.5 | 8.5 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 0.4 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @463,260 | 12 | 8.4 | 8.4 | 8.4 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 5.8 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @835,260 | 12 | 8.4 | 8.4 | 8.4 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 0.4 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @1083,260 | 12 | 8.4 | 8.4 | 8.4 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 0.4 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @587,290 | 12 | 8.4 | 8.4 | 8.4 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 0.4 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @587,260 | 13 | 8.4 | 8.4 | 8.4 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 0.4 |  |

## Hang stacks (worst 15 scenarios)

### 1512×982 settings › switch › sidebar → settings

```
448 ms stall (444 ms main-thread CPU) in “1512×982 settings › switch › sidebar → settings”
    CoreFoundation  _CFRuntimeCreateInstance
    CoreFoundation  _CFRuntimeCreateInstance
    CoreFoundation  __CFStringCreateImmutableFunnel3
    CoreUI  -[CUIStructuredThemeStore canGetRenditionWithKey:]
        …
    SummitPackageTests  Summit.FlowLayout.sizeThatFits(proposal: SwiftUI.ProposedViewSize, subviews: SwiftUI.LayoutSubviews, cache: inout ()) -> __C.CGSize
```

### 1512×982 controllers › switch › sidebar → controllers

```
77 ms stall (77 ms main-thread CPU) in “1512×982 controllers › switch › sidebar → controllers”
    libsystem_kernel.dylib  __open
    libsystem_kernel.dylib  open
    SummitPackageTests  _RNvMsi_NtNtNtCslElat0oqjV8_3std3sys2fs4unixNtB5_4File6open_c
    SummitPackageTests  _RNvNvNtCslElat0oqjV8_3std2fs14read_to_string5inner
        …
    SummitPackageTests  _RNvNtNtCseZ81QYZgKEs_14perform_engine10controller9rekordbox4list
    SummitPackageTests  _RNvNtNtCseZ81QYZgKEs_14perform_engine10controller3api11call_static
    SummitPackageTests  partial apply forwarder for closure #1 (Swift.UnsafePointer<Swift.Int8>) -> Swift.Optional<Swift.UnsafeMutablePointer<Swift.Int8>> in static PerformEngine.ControllerAPI.callJSON(Swift.Optional<PerformEngine.Engine>, Swif…
    SummitPackageTests  function signature specialization <Arg[3] = Dead> of static PerformEngine.ControllerAPI.callJSON(Swift.Optional<PerformEngine.Engine>, Swift.String, Swift.String) throws -> Foundation.Data
    SummitPackageTests  static PerformEngine.ControllerAPI.call<A where A: Swift.Decodable>(_: Swift.Optional<PerformEngine.Engine>, _: Swift.String, _: Swift.Dictionary<Swift.String, Any>, as: A.Type) throws -> A
    SummitPackageTests  Summit.CtlModel.loadRekordboxList() -> ()
    SummitPackageTests  Summit.CtlModel.appear() -> ()
    SummitPackageTests  merged closure #2 () -> () in Summit.CtlScreen.body.getter : some
    SummitPackageTests  partial apply forwarder for closure #2 () -> () in Summit.CtlScreen.body.getter : some
    SummitPackageTests  closure #1 () -> () in Summit.ScreenActiveHook.body.getter : some
    SummitPackageTests  @objc Summit.KeptHostingView.layout() -> ()
```

### 1512×982 map › switch › sidebar → map

```
59 ms stall (59 ms main-thread CPU) in “1512×982 map › switch › sidebar → map”
    CoreFoundation  __CFStringCreateImmutableFunnel3
    CoreFoundation  __CFStringCreateImmutableFunnel3
    CoreFoundation  _CFStringCreateWithFormatAndArgumentsReturningMetadata
    CoreFoundation  _CFStringCreateWithFormatAndArgumentsAux2
        …
    SummitPackageTests  Summit.ShellView.(apply in _D1FE8FAE558496935BC1FD25F5B53382)(_: Summit.ShellView.(Frames in _D1FE8FAE558496935BC1FD25F5B53382), animated: Swift.Bool) -> ()
    SummitPackageTests  Summit.ShellView.layout() -> ()
    SummitPackageTests  @objc Summit.ShellView.layout() -> ()
```

### 1512×982 downloads › switch › sidebar → downloads

```
40 ms stall (36 ms main-thread CPU) in “1512×982 downloads › switch › sidebar → downloads”
    libswiftCore.dylib  _ZL24tuple_initializeWithTakeILb0ELb0EEPN5swift11OpaqueValueES2_S2_PKNS0_14TargetMetadataINS0_9InProcessEEE
    libswiftCore.dylib  _ZL24tuple_initializeWithTakeILb0ELb0EEPN5swift11OpaqueValueES2_S2_PKNS0_14TargetMetadataINS0_9InProcessEEE
    SwiftUICore  SwiftUI.ShapeStyleResolver.updateValue() -> ()
    SwiftUICore  partial apply forwarder for implicit closure #1 (Swift.UnsafeMutableRawPointer, __C.AGAttribute) -> () in closure #1 () -> (Swift.UnsafeMutableRawPointer, __C.AGAttribute) -> () in closure #1 (Swift.UnsafePointer<A1>) ->…
        …
```

### 1512×982 tree › switch › sidebar → tree

```
22 ms stall (21 ms main-thread CPU) in “1512×982 tree › switch › sidebar → tree”
    libobjc.A.dylib  _ZN19AutoreleasePoolPage3addEP11objc_object
    libobjc.A.dylib  objc_autorelease
    libobjc.A.dylib  objc_autorelease
    AppKit  +[_NSCGSTransaction currentTransaction]
        …
    SummitPackageTests  @objc Summit.KeptHostingView.layout() -> ()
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
- 1512×982: clicking shell.search · FlatSearchTextField @1130,13 didn't focus it (focused directly)
- 1512×982: clicking shell.main · NSTextField @217,381 didn't focus it (focused directly)
- 1512×982 sync: nothing scrollable on screen
- 1512×982: clicking shell.search · FlatSearchTextField @1130,13 didn't focus it (focused directly)
- 1512×982: clicking shell.search · FlatSearchTextField @1130,13 didn't focus it (focused directly)
- 1512×982 downloads: nothing scrollable on screen
- 1512×982: clicking shell.search · FlatSearchTextField @1130,13 didn't focus it (focused directly)

Method: a 4×4 pt CAMetalLayer probe in the window presents a drawable on every display-link tick (main run loop, common modes, so it also ticks inside menu / slider / scroll tracking loops); intervals are between `presentedTime`s (what reached the glass). Input latency = event post → presented time of the first probe frame after the main run loop handled it. Menu open = click → menu tracking began → first presented frame. Menu key = arrow key → `highlightedItem` changed (or submenu tracking began). Hangs: main-thread watchdog (2 ms heartbeat, > 16 ms gaps, stack captured mid-hang). Source: mac/Tests/UIQATests/ZeroLagProofTests.swift.
