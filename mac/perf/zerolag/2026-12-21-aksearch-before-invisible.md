# Zero-lag proof — aksearch-before

2026-12-21T06:52:59Z · optimized build: yes · built-in display 120 Hz, visible window · load avg 11.3 → 20.8 (14 cores)

Scenario: 4 decks playing, key lock + sync, Beat FX (echo, reverb) + colour FX, FX panel open, lighting High, 100,000 tracks, 200 playlists, 300 tags, stem-separation stand-in load. Synthetic NSEvents through AppKit's event path.

Gates: presented-frame interval ≤ 12.3 ms and 0 dropped; input → next presented frame p99 ≤ 16.7 ms; menu open < 50 ms; 0 hangs > 16 ms.

**18 of 42 scenarios fail.**

Mode: invisible harness (frame = the main thread serving a 120 Hz display cycle; input → that frame's commit). The HTML report has a frame-interval graph per worst scenario.

## By screen (worst row)

| Screen | scenarios | fail | worst frame ms | dropped | input p99 ms | menu open ms | hangs |
|---|---|---|---|---|---|---|---|
| settings | 14 | 3 | 455.2 | 69 | 440.3 | 0.0 | 5 |
| controllers | 6 | 3 | 141.6 | 20 | 144.5 | – | 1 |
| downloads | 3 | 2 | 111.4 | 13 | 111.6 | – | 1 |
| map | 3 | 2 | 107.5 | 18 | 106.5 | – | 2 |
| tree | 4 | 3 | 101.0 | 15 | 90.4 | – | 2 |
| sync | 3 | 1 | 91.8 | 12 | 94.5 | – | 1 |
| discover | 3 | 2 | 29.0 | 3 | 20.6 | – | 1 |
| search | 3 | 1 | 24.9 | 3 | 21.4 | – | 1 |
| tagging | 3 | 1 | 13.0 | 1 | 9.8 | – | 0 |

## Every scenario (worst first)

| | Size | Screen | Interaction | Target | frames | p50 | p99 | max | dropped | input p99 / max | → glass p50 | menu open | menu key p99 | hangs (worst) | CPU/frame p99 | Fails |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| **FAIL** | 1512×982 | settings | switch | sidebar → settings | 19 | 8.4 | 455.2 | 455.2 | 55 | 440.3 / 440.3 | 0.0 | – | – | 1 (453 ms) | 22.1 | frame 455.2 ms > 12.3; 55 dropped; input→frame p99 440.3 ms; 1 hangs (worst 453 ms) |
| **FAIL** | 1512×982 | controllers | switch | sidebar → controllers | 57 | 8.4 | 141.6 | 141.6 | 16 | 144.5 / 144.5 | 0.0 | – | – | 1 (139 ms) | 4.8 | frame 141.6 ms > 12.3; 16 dropped; input→frame p99 144.5 ms; 1 hangs (worst 140 ms) |
| **FAIL** | 1512×982 | downloads | switch | sidebar → downloads | 74 | 8.4 | 111.4 | 111.4 | 12 | 111.6 / 111.6 | 0.0 | – | – | 1 (109 ms) | 110.4 | frame 111.4 ms > 12.3; 12 dropped; input→frame p99 111.6 ms; 1 hangs (worst 110 ms) |
| **FAIL** | 1512×982 | map | switch | sidebar → map | 60 | 8.4 | 107.5 | 107.5 | 12 | 106.5 / 106.5 | 0.0 | – | – | 1 (99 ms) | 105.5 | frame 107.5 ms > 12.3; 12 dropped; input→frame p99 106.5 ms; 1 hangs (worst 100 ms) |
| **FAIL** | 1512×982 | tree | switch | sidebar → tree | 61 | 8.4 | 101.0 | 101.0 | 11 | 90.4 / 90.4 | 0.0 | – | – | 1 (85 ms) | 5.5 | frame 101.0 ms > 12.3; 11 dropped; input→frame p99 90.4 ms; 1 hangs (worst 85 ms) |
| **FAIL** | 1512×982 | sync | switch | sidebar → sync | 62 | 8.4 | 91.8 | 91.8 | 12 | 94.5 / 94.5 | 0.0 | – | – | 1 (92 ms) | 13.1 | frame 91.8 ms > 12.3; 12 dropped; input→frame p99 94.5 ms; 1 hangs (worst 92 ms) |
| **FAIL** | 1512×982 | map | typing | shell.topbar · ShellSearchTextField @1132,14 | 285 | 8.4 | 8.5 | 59.4 | 6 | 7.9 / 7.9 | 0.0 | – | – | 1 (54 ms) | 1.2 | frame 59.4 ms > 12.3; 6 dropped; 1 hangs (worst 54 ms) |
| **FAIL** | 1512×982 | settings | scroll | shell.main · DocumentView @201,44 (495 pt) | 282 | 8.4 | 22.3 | 24.2 | 12 | 14.9 / 19.6 | 0.0 | – | – | 4 (21 ms) | 21.1 | frame 24.2 ms > 12.3; 12 dropped; 4 hangs (worst 22 ms) |
| **FAIL** | 1512×982 | tree | typing | shell.main · AppKitTextField @238,82 | 289 | 8.4 | 8.5 | 32.0 | 3 | 8.5 / 8.5 | 0.0 | – | – | 1 (26 ms) | 0.6 | frame 32.0 ms > 12.3; 3 dropped; 1 hangs (worst 26 ms) |
| **FAIL** | 1512×982 | discover | typing | shell.topbar · ShellSearchTextField @1132,14 | 289 | 8.4 | 8.5 | 29.0 | 2 | 7.1 / 7.1 | 0.0 | – | – | 1 (26 ms) | 0.7 | frame 29.0 ms > 12.3; 2 dropped; 1 hangs (worst 26 ms) |
| **FAIL** | 1512×982 | search | switch | sidebar → search | 74 | 8.4 | 24.9 | 24.9 | 3 | 21.4 / 21.4 | 0.0 | – | – | 1 (25 ms) | 23.3 | frame 24.9 ms > 12.3; 3 dropped; input→frame p99 21.4 ms; 1 hangs (worst 26 ms) |
| **FAIL** | 1512×982 | controllers | typing | shell.topbar · ShellSearchTextField @1132,14 | 288 | 8.4 | 8.5 | 26.4 | 3 | 23.0 / 23.0 | 0.0 | – | – | 0 | 0.7 | frame 26.4 ms > 12.3; 3 dropped; input→frame p99 23.0 ms |
| **FAIL** | 1512×982 | settings | typing | shell.topbar · ShellSearchTextField @1132,14 | 290 | 8.4 | 9.2 | 22.2 | 2 | 11.3 / 11.3 | 0.0 | – | – | 0 | 1.3 | frame 22.2 ms > 12.3; 2 dropped |
| **FAIL** | 1512×982 | discover | switch | sidebar → discover | 74 | 8.4 | 19.0 | 19.0 | 1 | 20.6 / 20.6 | 0.0 | – | – | 0 | 18.1 | frame 19.0 ms > 12.3; 1 dropped; input→frame p99 20.6 ms |
| **FAIL** | 1512×982 | downloads | typing | shell.topbar · ShellSearchTextField @1132,14 | 290 | 8.4 | 8.5 | 18.3 | 1 | 7.1 / 7.1 | 0.0 | – | – | 0 | 0.6 | frame 18.3 ms > 12.3; 1 dropped |
| **FAIL** | 1512×982 | controllers | typing | ctl.screen · AppKitTextField @217,382 | 291 | 8.4 | 8.5 | 15.0 | 1 | 8.1 / 8.1 | 0.0 | – | – | 0 | 0.5 | frame 15.0 ms > 12.3; 1 dropped |
| **FAIL** | 1512×982 | tagging | typing | shell.topbar · ShellSearchTextField @1132,14 | 291 | 8.4 | 8.5 | 13.0 | 1 | 8.1 / 8.1 | 0.0 | – | – | 0 | 0.5 | frame 13.0 ms > 12.3; 1 dropped |
| **FAIL** | 1512×982 | tree | typing | shell.topbar · ShellSearchTextField @1132,14 | 291 | 8.4 | 8.5 | 12.6 | 1 | 8.1 / 8.1 | 0.0 | – | – | 0 | 0.5 | frame 12.6 ms > 12.3; 1 dropped |
| PASS | 1512×982 | controllers | scroll | ctl.screen · DocumentView @481,311 (495 pt) | 293 | 8.4 | 10.0 | 12.2 | 0 | 3.2 / 4.0 | 0.0 | – | – | 0 | 6.9 |  |
| PASS | 1512×982 | sync | typing | shell.topbar · ShellSearchTextField @1132,14 | 291 | 8.4 | 8.5 | 10.5 | 0 | 8.5 / 8.5 | 0.0 | – | – | 0 | 0.5 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @463,170 | 13 | 8.4 | 11.3 | 11.3 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 8.7 |  |
| PASS | 1512×982 | tagging | switch | sidebar → tagging | 73 | 8.4 | 8.9 | 8.9 | 0 | 9.8 / 9.8 | 0.0 | – | – | 0 | 5.0 |  |
| PASS | 1512×982 | tree | idle | 4 decks playing, no input | 73 | 8.4 | 9.8 | 9.8 | 0 | – | – | – | – | 0 | 2.0 |  |
| PASS | 1512×982 | search | typing | shell.main · AppKitTextField @242,64 | 291 | 8.4 | 8.5 | 8.9 | 0 | 8.5 / 8.5 | 0.0 | – | – | 0 | 0.6 |  |
| PASS | 1512×982 | settings | idle | 4 decks playing, no input | 72 | 8.4 | 9.4 | 9.4 | 0 | – | – | – | – | 0 | 2.8 |  |
| PASS | 1512×982 | controllers | scroll | ctl.screen · DocumentView @201,89 (495 pt) | 292 | 8.4 | 8.5 | 8.5 | 0 | 4.9 / 5.0 | 0.0 | – | – | 0 | 2.1 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @711,170 | 12 | 8.4 | 8.5 | 8.5 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 0.5 |  |
| PASS | 1512×982 | search | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.2 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @587,200 | 12 | 8.4 | 8.5 | 8.5 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 0.5 |  |
| PASS | 1512×982 | tagging | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.2 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @959,170 | 12 | 8.4 | 8.5 | 8.5 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 0.5 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @1207,170 | 12 | 8.4 | 8.5 | 8.5 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 0.5 |  |
| PASS | 1512×982 | map | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 1.2 |  |
| PASS | 1512×982 | discover | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.3 |  |
| PASS | 1512×982 | sync | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 1.7 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @463,200 | 12 | 8.4 | 8.5 | 8.5 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 0.5 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @835,170 | 12 | 8.4 | 8.5 | 8.5 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 0.6 |  |
| PASS | 1512×982 | downloads | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.6 |  |
| PASS | 1512×982 | controllers | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 1.7 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @711,200 | 12 | 8.4 | 8.5 | 8.5 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 0.6 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @1083,170 | 12 | 8.4 | 8.4 | 8.4 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 0.5 |  |
| PASS | 1512×982 | settings | pop-up menu | shell.main · SwiftUIPopupButton @587,170 | 12 | 8.4 | 8.4 | 8.4 | 0 | – | – | 0.0 (0 items) | 0.0 | 0 | 0.6 |  |

## Hang stacks (worst 15 scenarios)

### 1512×982 settings › switch › sidebar → settings

```
453 ms stall (452 ms main-thread CPU) in “1512×982 settings › switch › sidebar → settings”
    libobjc.A.dylib  objc_msgSend
    Foundation  -[NSConcreteMutableAttributedString replaceCharactersInRange:withString:]
    Foundation  -[NSConcreteMutableAttributedString initWithString:attributes:]
    SwiftUICore  SwiftUI.Text.Resolved.(append in _7AFAB46D18FA6D189589CFA78D8B2B2E)(_: Swift.String, with: Swift.Dictionary<__C.NSAttributedStringKey, Any>, in: SwiftUI.EnvironmentValues) -> ()
        …
    SummitPackageTests  Summit.FlowLayout.sizeThatFits(proposal: SwiftUI.ProposedViewSize, subviews: SwiftUI.LayoutSubviews, cache: inout ()) -> __C.CGSize
```

### 1512×982 controllers › switch › sidebar → controllers

```
140 ms stall (133 ms main-thread CPU) in “1512×982 controllers › switch › sidebar → controllers”
    dyld  _ZNK5dyld311MachOLoaded17findClosestSymbolEyPPKcPy
    dyld  _ZNK5dyld311MachOLoaded17findClosestSymbolEyPPKcPy
    dyld  _ZN5dyld44APIs6dladdrEPKvP7dl_info
    libsystem_c.dylib  backtrace_symbols
        …
    SummitPackageTests  @objc Summit.KeptHostingView.layout() -> ()
```

### 1512×982 downloads › switch › sidebar → downloads

```
110 ms stall (110 ms main-thread CPU) in “1512×982 downloads › switch › sidebar → downloads”
    AttributeGraph  _ZNK2AG11AttributeID12resolve_slowEj
    AttributeGraph  AGGraphGetValue
    AttributeGraph  AGGraphGetValue
    SwiftUICore  generic specialization <SwiftUI.ResolvedStyledText> of SwiftUI.(InterpolatedDisplayList in _7377A3587909D054D379011E12826F37).updateValue() -> ()
        …
```

### 1512×982 map › switch › sidebar → map

```
100 ms stall (100 ms main-thread CPU) in “1512×982 map › switch › sidebar → map”
    dyld  _ZNK5dyld311MachOLoaded17findClosestSymbolEyPPKcPy
    dyld  _ZNK5dyld311MachOLoaded17findClosestSymbolEyPPKcPy
    dyld  _ZN5dyld44APIs6dladdrEPKvP7dl_info
    libsystem_c.dylib  backtrace_symbols
        …
```

### 1512×982 tree › switch › sidebar → tree

```
85 ms stall (83 ms main-thread CPU) in “1512×982 tree › switch › sidebar → tree”
    dyld  _ZNK5dyld311MachOLoaded17findClosestSymbolEyPPKcPy
    dyld  _ZNK5dyld311MachOLoaded17findClosestSymbolEyPPKcPy
    dyld  _ZN5dyld44APIs6dladdrEPKvP7dl_info
    libsystem_c.dylib  backtrace_symbols
        …
    SummitPackageTests  @objc Summit.KeptHostingView.layout() -> ()
```

### 1512×982 sync › switch › sidebar → sync

```
92 ms stall (92 ms main-thread CPU) in “1512×982 sync › switch › sidebar → sync”
    dyld  _ZNK5dyld311MachOLoaded17findClosestSymbolEyPPKcPy
    dyld  _ZNK5dyld311MachOLoaded17findClosestSymbolEyPPKcPy
    dyld  _ZN5dyld44APIs6dladdrEPKvP7dl_info
    libsystem_c.dylib  backtrace_symbols
        …
    SummitPackageTests  Summit.SyncSweepView.init(frame: __C.CGRect) -> Summit.SyncSweepView
    SummitPackageTests  @objc Summit.SyncSweepView.init(frame: __C.CGRect) -> Summit.SyncSweepView
    SummitPackageTests  Summit.SyncSweep.makeNSView(context: SwiftUI.NSViewRepresentableContext<Summit.SyncSweep>) -> Summit.SyncSweepView
    SummitPackageTests  @objc Summit.KeptHostingView.layout() -> ()
```

### 1512×982 map › typing › shell.topbar · ShellSearchTextField @1132,14

```
54 ms stall (52 ms main-thread CPU) in “1512×982 map › typing › shell.topbar · ShellSearchTextField @1132,14”
    dyld  _ZNK5dyld311MachOLoaded17findClosestSymbolEyPPKcPy
    dyld  _ZNK5dyld311MachOLoaded17findClosestSymbolEyPPKcPy
    dyld  _ZN5dyld44APIs6dladdrEPKvP7dl_info
    libsystem_c.dylib  backtrace_symbols
        …
    SummitPackageTests  @objc Summit.ShellSearchTextField.becomeFirstResponder() -> Swift.Bool
```

### 1512×982 settings › scroll › shell.main · DocumentView @201,44 (495 pt)

```
22 ms stall (57 ms main-thread CPU) in “1512×982 settings › scroll › shell.main · DocumentView @201,44”
    libswiftCore.dylib  _ZN5swift25ConcurrentReadableHashMapINS_21HashMapElementWrapperIN12_GLOBAL__N_117GenericCacheEntryEEENS_5MutexEE4findINS_16MetadataCacheKeyEEENSt3__14pairIPS4_jEERKT_NS6_12IndexStorageEmSB_
    libswiftCore.dylib  _ZL25_swift_getGenericMetadataN5swift15MetadataRequestEPKPKvPKNS_27TargetTypeContextDescriptorINS_9InProcessEEE
    libswiftCore.dylib  _ZL25_swift_getGenericMetadataN5swift15MetadataRequestEPKPKvPKNS_27TargetTypeContextDescriptorINS_9InProcessEEE
    libswiftCore.dylib  __swift_instantiateCanonicalPrespecializedGenericMetadata
        …
19 ms stall (79 ms main-thread CPU) in “1512×982 settings › scroll › shell.main · DocumentView @201,44”
    0x1fc2f47a0
    SwiftUICore  SwiftUI.(BufferedElement in _1CC2FE016A82CF91549A64E942CE8ED4).forEach(inverted: Swift.Bool, stop: inout Swift.Bool, _: (SwiftUI.ViewTransform.Item, inout Swift.Bool) -> ()) -> ()
    SwiftUICore  merged function signature specialization <Arg[4] = [Closure Propagated : closure #1 (SwiftUI.ViewTransform.Item) -> () in SwiftUI.ViewTransform.convert(_: SwiftUI.ViewTransform.Conversion, point: __C.CGPoint) -> __C.CGPo…
    SwiftUICore  merged function signature specialization <Arg[1] = [Closure Propagated : closure #1 (SwiftUI.ViewTransform.Item) -> () in SwiftUI.ViewTransform.convert(_: SwiftUI.ViewTransform.Conversion, point: __C.CGPoint) -> __C.CGPo…
        …
```

### 1512×982 tree › typing › shell.main · AppKitTextField @238,82

```
26 ms stall (26 ms main-thread CPU) in “1512×982 tree › typing › shell.main · AppKitTextField @238,82”
    dyld  _ZNK5dyld311MachOLoaded17findClosestSymbolEyPPKcPy
    dyld  _ZNK5dyld311MachOLoaded17findClosestSymbolEyPPKcPy
    dyld  _ZN5dyld44APIs6dladdrEPKvP7dl_info
    libsystem_c.dylib  backtrace_symbols
        …
```

### 1512×982 discover › typing › shell.topbar · ShellSearchTextField @1132,14

```
26 ms stall (24 ms main-thread CPU) in “1512×982 discover › typing › shell.topbar · ShellSearchTextField @1132,14”
    dyld  _ZNK5dyld311MachOLoaded17findClosestSymbolEyPPKcPy
    dyld  _ZNK5dyld311MachOLoaded17findClosestSymbolEyPPKcPy
    dyld  _ZN5dyld44APIs6dladdrEPKvP7dl_info
    libsystem_c.dylib  backtrace_symbols
        …
```

### 1512×982 search › switch › sidebar → search

```
26 ms stall (24 ms main-thread CPU) in “1512×982 search › switch › sidebar → search”
    SwiftUICore  SwiftUI.(TypedElement in _D64CE6C88E7413721C59A34C0C940F2C).__deallocating_deinit
    libswiftCore.dylib  _swift_release_dealloc
    libswiftCore.dylib  _ZN5swift9RefCountsINS_13RefCountBitsTILNS_19RefCountInlinednessE1EEEE15doDecrementSlowILNS_13PerformDeinitE1EEEbS3_j
    SwiftUICore  assignWithCopy value witness for SwiftUI.Transaction
        …
    SummitPackageTests  @objc Summit.KeptHostingView.layout() -> ()
```


## Notes

- 1512×982 map: nothing scrollable on screen
- 1512×982: clicking shell.topbar · ShellSearchTextField @1132,14 didn't focus it (focused directly)
- 1512×982 tagging: nothing scrollable on screen
- 1512×982: clicking shell.topbar · ShellSearchTextField @1132,14 didn't focus it (focused directly)
- 1512×982 tree: nothing scrollable on screen
- 1512×982: clicking shell.topbar · ShellSearchTextField @1132,14 didn't focus it (focused directly)
- 1512×982: clicking shell.main · AppKitTextField @238,82 didn't focus it (focused directly)
- 1512×982 search: nothing scrollable on screen
- 1512×982 discover: nothing scrollable on screen
- 1512×982: clicking shell.topbar · ShellSearchTextField @1132,14 didn't focus it (focused directly)
- 1512×982: clicking shell.topbar · ShellSearchTextField @1132,14 didn't focus it (focused directly)
- 1512×982: clicking shell.main · AppKitTextField @217,382 didn't focus it (focused directly)
- 1512×982 sync: nothing scrollable on screen
- 1512×982: clicking shell.topbar · ShellSearchTextField @1132,14 didn't focus it (focused directly)
- 1512×982: clicking shell.topbar · ShellSearchTextField @1132,14 didn't focus it (focused directly)
- 1512×982 downloads: nothing scrollable on screen
- 1512×982: clicking shell.topbar · ShellSearchTextField @1132,14 didn't focus it (focused directly)

Method: a 4×4 pt CAMetalLayer probe in the window presents a drawable on every display-link tick (main run loop, common modes, so it also ticks inside menu / slider / scroll tracking loops); intervals are between `presentedTime`s (what reached the glass). Input latency = event post → presented time of the first probe frame after the main run loop handled it. Menu open = click → menu tracking began → first presented frame. Menu key = arrow key → `highlightedItem` changed (or submenu tracking began). Hangs: main-thread watchdog (2 ms heartbeat, > 16 ms gaps, stack captured mid-hang). Source: mac/Tests/UIQATests/ZeroLagProofTests.swift.
