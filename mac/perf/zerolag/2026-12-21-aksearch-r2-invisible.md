<!-- aksearch round 2, invisible harness, tracer quiet (no UIQA_STACKS), SUMMIT_ZEROLAG_SCREENS=search,settings,controllers,map,tree,discover,sync,tagging,downloads (the full run hung in a Perform RailMenuKey menu, not touched here). ScreenShowProbeTests (100k tracks, 300 tags, 2 decks): settings first 504 -> 64 ms, revisit 77 -> 40; controllers first 109 -> 83; map/tree first 31-37, revisit 20-27. -->
# Zero-lag proof — aksearch round 2

2026-12-21T09:38:23Z · optimized build: yes · built-in display 120 Hz, visible window · load avg 10.6 → 15.2 (14 cores)

Scenario: 4 decks playing, key lock + sync, Beat FX (echo, reverb) + colour FX, FX panel open, lighting High, 100,000 tracks, 200 playlists, 300 tags, stem-separation stand-in load. Synthetic NSEvents through AppKit's event path.

Gates: presented-frame interval ≤ 12.3 ms and 0 dropped; input → next presented frame p99 ≤ 16.7 ms; menu open < 50 ms; 0 hangs > 16 ms.

**13 of 34 scenarios fail.**

Mode: invisible harness (frame = the main thread serving a 120 Hz display cycle; input → that frame's commit). The HTML report has a frame-interval graph per worst scenario.

## By screen (worst row)

| Screen | scenarios | fail | worst frame ms | dropped | input p99 ms | menu open ms | hangs |
|---|---|---|---|---|---|---|---|
| settings | 4 | 2 | 83.4 | 24 | 74.1 | – | 5 |
| controllers | 6 | 3 | 70.6 | 13 | 81.8 | – | 1 |
| map | 3 | 2 | 66.9 | 9 | 65.8 | – | 2 |
| downloads | 3 | 1 | 52.4 | 6 | 36.7 | – | 1 |
| tree | 4 | 1 | 39.7 | 4 | 33.8 | – | 1 |
| sync | 3 | 1 | 25.0 | 2 | 27.2 | – | 1 |
| search | 5 | 1 | 21.8 | 2 | 11.6 | 7.7 | 0 |
| discover | 3 | 1 | 16.2 | 1 | 18.9 | – | 0 |
| tagging | 3 | 1 | 14.5 | 1 | 11.5 | – | 0 |

## Every scenario (worst first)

| | Size | Screen | Interaction | Target | frames | p50 | p99 | max | dropped | input p99 / max | → glass p50 | menu open | menu key p99 | hangs (worst) | CPU/frame p99 | Fails |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| **FAIL** | 1512×982 | settings | scroll | shell.main · DocumentView @201,44 (324 pt) | 277 | 8.4 | 34.2 | 69.4 | 15 | 7.5 / 63.9 | 0.0 | – | – | 4 (61 ms) | 23.8 | frame 69.4 ms > 12.3; 15 dropped; 4 hangs (worst 62 ms) |
| **FAIL** | 1512×982 | settings | switch | sidebar → settings | 64 | 8.4 | 83.4 | 83.4 | 9 | 74.1 / 74.1 | 0.0 | – | – | 1 (68 ms) | 5.5 | frame 83.4 ms > 12.3; 9 dropped; input→frame p99 74.1 ms; 1 hangs (worst 68 ms) |
| **FAIL** | 1512×982 | controllers | switch | sidebar → controllers | 71 | 8.4 | 70.6 | 70.6 | 11 | 81.8 / 81.8 | 0.0 | – | – | 1 (78 ms) | 66.4 | frame 70.6 ms > 12.3; 11 dropped; input→frame p99 81.8 ms; 1 hangs (worst 78 ms) |
| **FAIL** | 1512×982 | map | switch | sidebar → map | 65 | 8.4 | 66.9 | 66.9 | 7 | 65.8 / 65.8 | 0.0 | – | – | 1 (59 ms) | 63.2 | frame 66.9 ms > 12.3; 7 dropped; input→frame p99 65.8 ms; 1 hangs (worst 60 ms) |
| **FAIL** | 1512×982 | downloads | switch | sidebar → downloads | 69 | 8.4 | 52.4 | 52.4 | 6 | 36.7 / 36.7 | 0.0 | – | – | 1 (30 ms) | 42.1 | frame 52.4 ms > 12.3; 6 dropped; input→frame p99 36.7 ms; 1 hangs (worst 31 ms) |
| **FAIL** | 1512×982 | tree | switch | sidebar → tree | 70 | 8.4 | 39.7 | 39.7 | 4 | 33.8 / 33.8 | 0.0 | – | – | 1 (26 ms) | 3.9 | frame 39.7 ms > 12.3; 4 dropped; input→frame p99 33.8 ms; 1 hangs (worst 27 ms) |
| **FAIL** | 1512×982 | sync | switch | sidebar → sync | 74 | 8.4 | 25.0 | 25.0 | 2 | 27.2 / 27.2 | 0.0 | – | – | 1 (22 ms) | 6.7 | frame 25.0 ms > 12.3; 2 dropped; input→frame p99 27.2 ms; 1 hangs (worst 22 ms) |
| **FAIL** | 1512×982 | map | typing | shell.search · FlatSearchTextField @1130,13 | 291 | 8.4 | 8.5 | 23.3 | 2 | 8.1 / 8.1 | 0.0 | – | – | 1 (18 ms) | 1.0 | frame 23.3 ms > 12.3; 2 dropped; 1 hangs (worst 18 ms) |
| **FAIL** | 1512×982 | search | context menu | TrackTable.search.songs @201,157 | 13 | 8.4 | 21.8 | 21.8 | 2 | – | – | 7.7 (535 items) | 0.3 | 0 | 11.5 | frame 21.8 ms > 12.3; 2 dropped |
| **FAIL** | 1512×982 | discover | switch | sidebar → discover | 72 | 8.4 | 16.2 | 16.2 | 1 | 18.9 / 18.9 | 0.0 | – | – | 0 | 7.4 | frame 16.2 ms > 12.3; 1 dropped; input→frame p99 18.9 ms |
| **FAIL** | 1512×982 | tagging | switch | sidebar → tagging | 72 | 8.4 | 14.5 | 14.5 | 1 | 11.5 / 11.5 | 0.0 | – | – | 0 | 11.7 | frame 14.5 ms > 12.3; 1 dropped |
| **FAIL** | 1512×982 | controllers | typing | shell.main · NSTextField @217,381 | 291 | 8.4 | 8.5 | 14.9 | 1 | 7.6 / 7.6 | 0.0 | – | – | 0 | 0.5 | frame 14.9 ms > 12.3; 1 dropped |
| **FAIL** | 1512×982 | controllers | scroll | ctl.screen · DocumentView @481,311 (495 pt) | 292 | 8.4 | 10.4 | 13.3 | 1 | 9.8 / 12.4 | 0.0 | – | – | 0 | 7.7 | frame 13.3 ms > 12.3; 1 dropped |
| PASS | 1512×982 | search | switch | sidebar → search | 73 | 8.4 | 12.2 | 12.2 | 0 | 11.6 / 11.6 | 0.0 | – | – | 0 | 11.4 |  |
| PASS | 1512×982 | settings | typing | shell.search · FlatSearchTextField @1130,13 | 291 | 8.4 | 8.5 | 11.9 | 0 | 8.6 / 8.6 | 0.0 | – | – | 0 | 0.4 |  |
| PASS | 1512×982 | downloads | typing | shell.search · FlatSearchTextField @1130,13 | 291 | 8.4 | 8.5 | 11.5 | 0 | 7.7 / 7.7 | 0.0 | – | – | 0 | 0.5 |  |
| PASS | 1512×982 | sync | typing | shell.search · FlatSearchTextField @1130,13 | 291 | 8.4 | 8.5 | 10.9 | 0 | 6.9 / 6.9 | 0.0 | – | – | 0 | 0.5 |  |
| PASS | 1512×982 | discover | typing | shell.search · FlatSearchTextField @1130,13 | 291 | 8.4 | 8.5 | 10.5 | 0 | 6.9 / 6.9 | 0.0 | – | – | 0 | 0.4 |  |
| PASS | 1512×982 | tree | typing | shell.search · FlatSearchTextField @1130,13 | 291 | 8.4 | 8.5 | 10.1 | 0 | 7.6 / 7.6 | 0.0 | – | – | 0 | 0.4 |  |
| PASS | 1512×982 | tagging | typing | shell.search · FlatSearchTextField @1130,13 | 291 | 8.4 | 8.5 | 9.9 | 0 | 9.0 / 9.0 | 0.0 | – | – | 0 | 0.4 |  |
| PASS | 1512×982 | controllers | typing | shell.search · FlatSearchTextField @1130,13 | 291 | 8.4 | 8.5 | 9.0 | 0 | 8.1 / 8.1 | 0.0 | – | – | 0 | 1.7 |  |
| PASS | 1512×982 | search | typing | search.field · FlatSearchTextField @242,62 | 291 | 8.4 | 8.5 | 8.9 | 0 | 8.6 / 8.6 | 0.0 | – | – | 0 | 0.4 |  |
| PASS | 1512×982 | tree | typing | shell.main · FlatSearchTextField @238,80 | 291 | 8.4 | 8.5 | 8.5 | 0 | 8.1 / 8.1 | 0.0 | – | – | 0 | 0.4 |  |
| PASS | 1512×982 | controllers | scroll | ctl.screen · DocumentView @201,89 (495 pt) | 293 | 8.4 | 8.5 | 9.1 | 0 | 1.7 / 2.1 | 0.0 | – | – | 0 | 2.2 |  |
| PASS | 1512×982 | search | scroll | search.songs · TrackTable.search.songs @201,129 (0 pt) | 292 | 8.4 | 8.5 | 8.5 | 0 | 3.7 / 3.7 | 0.0 | – | – | 0 | 0.4 |  |
| PASS | 1512×982 | sync | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.6 |  |
| PASS | 1512×982 | tagging | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.4 |  |
| PASS | 1512×982 | settings | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 1.6 |  |
| PASS | 1512×982 | tree | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 2.6 |  |
| PASS | 1512×982 | downloads | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 2.4 |  |
| PASS | 1512×982 | discover | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.2 |  |
| PASS | 1512×982 | controllers | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 1.7 |  |
| PASS | 1512×982 | search | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.2 |  |
| PASS | 1512×982 | map | idle | 4 decks playing, no input | 72 | 8.4 | 8.5 | 8.5 | 0 | – | – | – | – | 0 | 0.8 |  |

## Hang stacks (worst 15 scenarios)

### 1512×982 settings › scroll › shell.main · DocumentView @201,44 (324 pt)

```
62 ms stall (45 ms main-thread CPU) in “1512×982 settings › scroll › shell.main · DocumentView @201,44”
    vImage  vCGCompositeConstShape_ARGB16F_vec
    vImage  Do_CGCompositeConstShape_ARGB16F
    libdispatch.dylib  _dispatch_client_callout2
    libdispatch.dylib  _dispatch_apply_invoke3
        …
33 ms stall (24 ms main-thread CPU) in “1512×982 settings › scroll › shell.main · DocumentView @201,44”
    libsystem_kernel.dylib  __ulock_wait
    libdispatch.dylib  _dlock_wait
    libdispatch.dylib  _dispatch_once_wait.cold.1
    libdispatch.dylib  _dispatch_once_wait
        …
```

### 1512×982 settings › switch › sidebar → settings

```
68 ms stall (63 ms main-thread CPU) in “1512×982 settings › switch › sidebar → settings”
    CoreFoundation  __CFStringAppendBytes
    CoreFoundation  __CFStringAppendFormatCore
    CoreFoundation  _CFStringCreateWithFormatAndArgumentsReturningMetadata
    CoreFoundation  _CFStringCreateWithFormatAndArgumentsAux2
        …
    SummitPackageTests  @objc Summit.KeptHostingView.layout() -> ()
```

### 1512×982 controllers › switch › sidebar → controllers

```
78 ms stall (77 ms main-thread CPU) in “1512×982 controllers › switch › sidebar → controllers”
    libswiftCore.dylib  _ZL13tryCastToEnumPN5swift11OpaqueValueEPKNS_14TargetMetadataINS_9InProcessEEES1_S6_RS6_S7_bb
    libswiftCore.dylib  _ZL7tryCastPN5swift11OpaqueValueEPKNS_14TargetMetadataINS_9InProcessEEES1_S6_RS6_S7_bb
    libswiftCore.dylib  swift_dynamicCast
    libswiftCore.dylib  Swift._dictionaryDownCast<A, B, C, D where A: Swift.Hashable, C: Swift.Hashable>(Swift.Dictionary<A, B>) -> Swift.Dictionary<C, D>
        …
    SummitPackageTests  function signature specialization <Arg[1] = Dead> of PerformEngine.ControllerJSON.init(from: Swift.Decoder) throws -> PerformEngine.ControllerJSON
    SummitPackageTests  protocol witness for Swift.Decodable.init(from: Swift.Decoder) throws -> A in conformance PerformEngine.ControllerJSON : Swift.Decodable in PerformEngine
    SummitPackageTests  function signature specialization <Arg[1] = Dead> of PerformEngine.ControllerBinding.init(from: Swift.Decoder) throws -> PerformEngine.ControllerBinding
    SummitPackageTests  protocol witness for Swift.Decodable.init(from: Swift.Decoder) throws -> A in conformance PerformEngine.ControllerBinding : Swift.Decodable in PerformEngine
    SummitPackageTests  function signature specialization <Arg[1] = Dead> of PerformEngine.ControllerMapDoc.init(from: Swift.Decoder) throws -> PerformEngine.ControllerMapDoc
    SummitPackageTests  protocol witness for Swift.Decodable.init(from: Swift.Decoder) throws -> A in conformance PerformEngine.ControllerMapDoc : Swift.Decodable in PerformEngine
    SummitPackageTests  static PerformEngine.ControllerAPI.call<A where A: Swift.Decodable>(_: Swift.Optional<PerformEngine.Engine>, _: Swift.String, _: Swift.Dictionary<Swift.String, Any>, as: A.Type) throws -> A
    SummitPackageTests  Summit.CtlModel.poll() -> ()
    SummitPackageTests  closure #2 () -> () in Summit.CtlScreen.body.getter : some
    SummitPackageTests  closure #1 () -> () in Summit.ScreenActiveHook.body.getter : some
    SummitPackageTests  @objc Summit.KeptHostingView.layout() -> ()
```

### 1512×982 map › switch › sidebar → map

```
60 ms stall (57 ms main-thread CPU) in “1512×982 map › switch › sidebar → map”
    0x1fc2f47b0
    SwiftUICore  destroy value witness for SwiftUI._ViewList_Section
    libswiftCore.dylib  _ZL13tuple_destroyILb0ELb0EEvPN5swift11OpaqueValueEPKNS0_14TargetMetadataINS0_9InProcessEEE
    libswiftCore.dylib  Swift._DictionaryStorage.deinit
        …
```

### 1512×982 downloads › switch › sidebar → downloads

```
31 ms stall (25 ms main-thread CPU) in “1512×982 downloads › switch › sidebar → downloads”
    libswiftCore.dylib  _ZN5swift8Demangle9__runtime11TypeDecoderIN12_GLOBAL__N_122DecodedMetadataBuilderEE25decodeMangledProtocolTypeEPNS1_4NodeEj
    libswiftCore.dylib  _ZN5swift8Demangle9__runtime11TypeDecoderIN12_GLOBAL__N_122DecodedMetadataBuilderEE17decodeMangledTypeEPNS1_4NodeEjb
    libswiftCore.dylib  _ZN5swift8Demangle9__runtime11TypeDecoderIN12_GLOBAL__N_122DecodedMetadataBuilderEE17decodeMangledTypeEPNS1_4NodeEjb
    libswiftCore.dylib  _ZL30swift_getTypeByMangledNodeImplN5swift15MetadataRequestERNS_8Demangle9__runtime9DemanglerEPNS2_4NodeEPKPKvNSt3__18functionIFS8_jjEEENSC_IFPKNS_18TargetWitnessTableINS_9InProcessEEEPKNS_14TargetMetadataISG_EEjEEE
        …
    SummitPackageTests  @objc Summit.KeptHostingView.layout() -> ()
```

### 1512×982 tree › switch › sidebar → tree

```
27 ms stall (23 ms main-thread CPU) in “1512×982 tree › switch › sidebar → tree”
    CoreText  _ZN18HashFilterCombinerI18IdentityHashFilter24MultiplicativeHashFilterE8AddRangeEjj
    CoreText  _ZNSt3__128__invoke_void_return_wrapperIbLb0EE6__callB8fn190102IJRZNK3OTL6Lookup17InitCoverageUnionEvEUltttE_tttEEEbDpOT_
    CoreText  _ZNKSt3__18functionIFbtttEEclEttt
    CoreText  _ZNK3OTL8Coverage11IterateFmt1ENSt3__18functionIFbtttEEE
        …
```

### 1512×982 sync › switch › sidebar → sync

```
22 ms stall (18 ms main-thread CPU) in “1512×982 sync › switch › sidebar → sync”
    libsystem_platform.dylib  os_unfair_lock_lock
    QuartzCore  _ZN2CA5Layer10superlayerEPNS_11TransactionE
    AppKit  -[NSView _buildLayerTreeWithOwnLayerRequirement:someAncestorWantsLayer:singleLayerOut:layerArrayOut:]
    AppKit  -[NSView _buildLayerTreeWithOwnLayerRequirement:someAncestorWantsLayer:singleLayerOut:layerArrayOut:]
        …
```

### 1512×982 map › typing › shell.search · FlatSearchTextField @1130,13

```
18 ms stall (17 ms main-thread CPU) in “1512×982 map › typing › shell.search · FlatSearchTextField @1130,13”
    libobjc.A.dylib  _ZNK4objc12DenseMapBaseINS_8DenseMapI12DisguisedPtrI11objc_objectENS1_IPKvNS_15ObjcAssociationENS_17DenseMapValueInfoIS7_EENS_12DenseMapInfoIS6_EENS_6detail12DenseMapPairIS6_S7_EEEENS8_ISF_EENSA_IS4_EENSD_IS4_SF_EEEES4_S…
    libobjc.A.dylib  _ZN4objc12DenseMapBaseINS_8DenseMapI12DisguisedPtrI11objc_objectENS1_IPKvNS_15ObjcAssociationENS_17DenseMapValueInfoIS7_EENS_12DenseMapInfoIS6_EENS_6detail12DenseMapPairIS6_S7_EEEENS8_ISF_EENSA_IS4_EENSD_IS4_SF_EEEES4_SF…
    libobjc.A.dylib  _ZN4objc12DenseMapBaseINS_8DenseMapI12DisguisedPtrI11objc_objectENS1_IPKvNS_15ObjcAssociationENS_17DenseMapValueInfoIS7_EENS_12DenseMapInfoIS6_EENS_6detail12DenseMapPairIS6_S7_EEEENS8_ISF_EENSA_IS4_EENSD_IS4_SF_EEEES4_SF…
    libobjc.A.dylib  objc_getAssociatedObject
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
- 1512×982: clicking shell.search · FlatSearchTextField @1130,13 didn't focus it (focused directly)
- 1512×982: clicking shell.main · NSTextField @217,381 didn't focus it (focused directly)
- 1512×982 sync: nothing scrollable on screen
- 1512×982: clicking shell.search · FlatSearchTextField @1130,13 didn't focus it (focused directly)
- 1512×982: clicking shell.search · FlatSearchTextField @1130,13 didn't focus it (focused directly)
- 1512×982 downloads: nothing scrollable on screen
- 1512×982: clicking shell.search · FlatSearchTextField @1130,13 didn't focus it (focused directly)

Method: a 4×4 pt CAMetalLayer probe in the window presents a drawable on every display-link tick (main run loop, common modes, so it also ticks inside menu / slider / scroll tracking loops); intervals are between `presentedTime`s (what reached the glass). Input latency = event post → presented time of the first probe frame after the main run loop handled it. Menu open = click → menu tracking began → first presented frame. Menu key = arrow key → `highlightedItem` changed (or submenu tracking began). Hangs: main-thread watchdog (2 ms heartbeat, > 16 ms gaps, stack captured mid-hang). Source: mac/Tests/UIQATests/ZeroLagProofTests.swift.
