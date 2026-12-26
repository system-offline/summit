import AppKit
import PerformEngine
import SummitUI
import SwiftUI
import Testing
@testable import Summit

/// The sampler as it is used: real events through the window and drops on pads, decks playing, the engine's own state
/// read back. `SAMPLER_SHOTS=<dir>`: pictures at every size and deck count.
extension UIQA {
@MainActor @Suite(.serialized) struct SamplerTests {
    /// A drag as Finder makes it.
    final class Drag: NSObject, NSDraggingInfo {
        let board = NSPasteboard(name: .init("summit-uiqa-sampler-\(UUID().uuidString)"))
        init(files: [URL]) { super.init(); board.clearContents(); board.writeObjects(files as [NSURL]) }
        init(tracks: [String]) { super.init(); board.clearContents(); board.writeObjects([TrackDrag.pasteboardItem(ids: tracks, titles: "")]) }
        deinit { board.releaseGlobally() }
        var draggingDestinationWindow: NSWindow? { nil }
        var draggingSourceOperationMask: NSDragOperation { .copy }
        var draggingLocation: NSPoint { .zero }
        var draggedImageLocation: NSPoint { .zero }
        var draggedImage: NSImage? { nil }
        var draggingPasteboard: NSPasteboard { board }
        var source: Any?
        var draggingSource: Any? { source }
        var draggingSequenceNumber: Int { 1 }
        func slideDraggedImage(to screenPoint: NSPoint) {}
        var draggingFormation: NSDraggingFormation = .default
        var animatesToDestination = false
        var numberOfValidItemsForDrop = 1
        func enumerateDraggingItems(options: NSDraggingItemEnumerationOptions, for view: NSView?, classes: [AnyClass], searchOptions: [NSPasteboard.ReadingOptionKey: Any], using block: (NSDraggingItem, Int, UnsafeMutablePointer<ObjCBool>) -> Void) {}
        var springLoadingHighlight: NSSpringLoadingHighlight { .none }
        func resetSpringLoading() {}
    }

    static func drop(_ d: Drag, _ p: PKSamplerPad) -> Bool {
        guard p.draggingEntered(d) == .copy else { return false }
        let ok = p.performDragOperation(d)
        p.draggingEnded(d)
        return ok
    }
    static func item(_ p: PKSamplerPad, _ title: String) throws -> PKMenuItem {
        let m = p.makeMenu()
        return try #require((m.items + m.items.flatMap { $0.submenu?.items ?? [] }).first { $0.title == title } as? PKMenuItem, "no \(title)")
    }
    static func pick(_ p: PKSamplerPad, _ title: String) throws {
        let i = try item(p, title)
        #expect(i.isEnabled)
        _ = i.target?.perform(i.action)
    }
    /// Copies with a DJ's file names in a folder of the test's own.
    static func sounds() throws -> [URL] {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("summit-uiqa/sampler-\(ProcessInfo.processInfo.processIdentifier)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return try [("Air horn", 1.0), ("Rewind", 2), ("Make some noise (crowd shout, long name)", 3), ("Drum break 120", 4), ("Siren", 5)].map { n, s in
            let u = dir.appendingPathComponent(n + ".wav")
            if !FileManager.default.fileExists(atPath: u.path) { try FileManager.default.copyItem(atPath: TestAudio.wav(seconds: s), toPath: u.path) }
            return u
        }
    }
    static func onSampler(_ decks: Int = 2, _ body: (FXStripTests.Hand, PKSamplerView, Engine, PerformModel) async throws -> Void) async throws {
        try await PerformSetTests.onScreen { h, _, m in
            try await PerformLayoutTests.load(decks)
            m.setDeckCount(decks); h.pump(0.6)
            let s = SamplerModel.shared
            s.open(folder: FileManager.default.temporaryDirectory.appendingPathComponent("summit-uiqa/sampler-set-\(UUID().uuidString)"))
            PKPrefs.shared.sampler = false
            h.pump(0.4)
            let view = try #require(PerformSetTests.find(h.window.contentView, PKSamplerView.self).first)
            defer { PKPrefs.shared.sampler = false; s.stopAll(); for i in 0..<64 { s.set(i, nil) }; s.setBank(0); m.deckCount = 2 }
            try await body(FXStripTests.Hand(h: h), view, try #require(m.engineForGrid), m)
        }
    }

    @Test func soundsFromPadsAndBack() async throws {
        try await Self.onSampler { hand, view, e, m in
            let h = hand.h, s = SamplerModel.shared, files = try Self.sounds()
            let before = try files.map { (try Data(contentsOf: $0), try FileManager.default.attributesOfItem(atPath: $0.path)[.modificationDate] as? Date) }
            // Hidden until the header's button.
            #expect(view.isHidden)
            let key = try #require(PerformSetTests.find(h.window.contentView, PKFlatButton.self).first { $0.title == SamplerS.title })
            try hand.click(key, 0.5)
            #expect(!view.isHidden && view.frame.height == PKSamplerView.full)
            let pads = view.pads
            #expect(pads.allSatisfy { !$0.isHiddenOrVeiled && $0.bounds.width > 60 }, "\(pads[0].bounds)")
            m.togglePlay(0); h.pump(0.2)

            // Drops: the first on the pad, the rest on the empty ones after it.
            #expect(Self.drop(Drag(files: files), pads[0]))
            #expect(h.soon { s.sounds[0..<5].allSatisfy { $0.status == .ready } }, "\(s.sounds[0..<5].map(\.status))")
            #expect(s.pads[0]?.name == "Air horn" && s.pads[4]?.name == "Siren")
            #expect(!Self.drop(Drag(files: [URL(fileURLWithPath: "/tmp/notes.txt")]), pads[9]))

            // One-shot: a click plays it and letting go doesn't stop it.
            func on(_ i: Int) -> Bool { e.samplerNow().playing & (1 << UInt64(i)) != 0 }
            func waits(_ i: Int) -> Bool { e.samplerNow().waiting & (1 << UInt64(i)) != 0 }
            let left = CGPoint(x: 30, y: 15)
            try hand.send(.leftMouseDown, pads[4], left); try hand.send(.leftMouseUp, pads[4], left)
            #expect(h.soon { on(4) && pads[4].state == .playing })
            h.pump(0.3)
            #expect(on(4) && pads[4].progress > 0)
            try hand.click(view.stop)
            #expect(h.soon { !on(4) && pads[4].state == .still })

            // Hold.
            try Self.pick(pads[4], SamplerS.modeItem(.hold)); h.pump(0.1)
            try hand.send(.leftMouseDown, pads[4], left)
            #expect(h.soon { on(4) })
            view.banks.onPick(1); h.pump(0.1)   // another bank meanwhile: letting go still stops it
            try hand.send(.leftMouseUp, pads[4], left)
            #expect(h.soon { !on(4) })
            view.banks.onPick(0); h.pump(0.1)

            // Loop: until pressed again.
            try Self.pick(pads[3], SamplerS.modeItem(.loop)); h.pump(0.1)
            try hand.send(.leftMouseDown, pads[3], left); try hand.send(.leftMouseUp, pads[3], left)
            #expect(h.soon { on(3) || waits(3) }); #expect(h.soon { on(3) })
            try hand.send(.leftMouseDown, pads[3], left); try hand.send(.leftMouseUp, pads[3], left)
            #expect(h.soon { !on(3) && !waits(3) })

            // The bank and the level, as a controller sets them.
            try e.send(json: #"{"type":"sampler_bank","bank":2}"#)
            try e.send(json: #"{"type":"sampler_volume","value":0.3}"#)
            #expect(h.soon { s.bank == 2 && view.banks.selected == 2 && abs(s.volume - 0.3) < 1e-6 && pads[0].pad == nil })
            view.banks.onPick(0); h.pump(0.1)

            // Off the pad and back; kept over a restart.
            let was = s.pads[0]
            try Self.pick(pads[0], SamplerS.remove)
            #expect(h.soon { s.pads[0] == nil && s.sounds[0].status == .empty })
            try #require(m.toasts).runAction()
            #expect(h.soon { s.pads[0] == was && s.sounds[0].status == .ready })
            s.saveNow()
            let folder = try #require(s.folder), pads0 = s.pads
            s.open(folder: folder.appendingPathComponent("other")); #expect(s.pads.allSatisfy { $0 == nil })
            s.open(folder: folder); #expect(s.pads == pads0 && abs(s.volume - 0.3) < 1e-6)
            #expect(h.soon { s.sounds[0..<5].allSatisfy { $0.status == .ready } })

            for (f, b) in zip(files, before) {
                #expect(try Data(contentsOf: f) == b.0 && (try FileManager.default.attributesOfItem(atPath: f.path)[.modificationDate] as? Date) == b.1)
            }
            try hand.click(key, 0.5)
            #expect(view.isHidden)
        }
    }

    /// A sampler.json this version can't read whole: what it can read is there, and the file itself is never lost.
    @Test func aStrangeFileIsKept() async throws {
        try await Self.onSampler { _, _, _, _ in
            let s = SamplerModel.shared, fm = FileManager.default
            @MainActor func opened(_ json: String) throws -> URL {
                let f = fm.temporaryDirectory.appendingPathComponent("summit-uiqa/sampler-odd-\(UUID().uuidString)")
                try fm.createDirectory(at: f, withIntermediateDirectories: true)
                try Data(json.utf8).write(to: f.appendingPathComponent("sampler.json"))
                s.open(folder: f)
                return f
            }
            func aside(_ f: URL) throws -> [String] {
                try fm.contentsOfDirectory(atPath: f.path).filter { $0.hasPrefix("sampler kept") }.map { try String(contentsOf: f.appendingPathComponent($0), encoding: .utf8) }
            }
            for (json, names) in [
                ("{\"version\":1,\"pads\":{\"0\":{\"pa", []),
                (#"{"version":2,"bank":1,"volume":0.5,"pads":{"0":{"path":"/x/Horn.wav","name":"Horn","mode":"gate","level":0.5},"1":{"path":"/x/Two.wav"},"2":{"url":"?"},"99":{"path":"/x/far.wav"}}}"#, ["Horn", "Two"]),
            ] as [(String, [String])] {
                let f = try opened(json)
                #expect(s.pads.compactMap { $0?.name } == names)
                #expect(try aside(f).isEmpty && String(contentsOf: f.appendingPathComponent("sampler.json"), encoding: .utf8) == json)
                s.setBank(2); s.saveNow(); s.setBank(3); s.saveNow()
                #expect(try aside(f) == [json])
            }
            // Its own file is written over as ever.
            let f = try #require(s.folder), pads = s.pads
            s.open(folder: f.appendingPathComponent("other")); s.open(folder: f)
            #expect(s.pads == pads)
            s.setBank(1); s.saveNow()
            #expect(try aside(f).count == 1)
        }
    }

    /// Clicks while the strip is closed don't cost the pads their drops.
    @Test func padsTakeDropsAfterTheStripWasClosed() async throws {
        try await Self.onSampler { hand, view, _, _ in
            let key = try #require(PerformSetTests.find(hand.h.window.contentView, PKFlatButton.self).first { $0.title == SamplerS.title })
            #expect(view.isHidden)
            VeiledDrops.sweep()   // what each mouse press does
            try hand.click(key, 0.5)
            #expect(!view.isHidden && view.pads.allSatisfy { $0.registeredDraggedTypes.contains(.fileURL) })
        }
    }

    @Test func theLoopOfADeckBecomesAPad() async throws {
        try await Self.onSampler { hand, view, e, m in
            let h = hand.h, s = SamplerModel.shared
            PKPrefs.shared.sampler = true; h.pump(0.5)
            #expect(!(try Self.item(view.pads[2], SamplerS.captureNone)).isEnabled)
            m.togglePlay(0); h.pump(0.2)
            try e.send(json: #"{"type":"loop","deck":0,"beats":4}"#)
            #expect(h.soon { m.decks[0].loopBeats == 4 })
            try Self.pick(view.pads[2], SamplerS.capture(0))
            for _ in 0..<60 where s.pads[2] == nil { try await Task.sleep(for: .milliseconds(20)) }
            #expect(h.soon { s.sounds[2].status == .ready }, "\(s.sounds[2])")
            let p = try #require(s.pads[2])
            #expect(p.mode == .loop && p.beats == 4 && abs((s.sounds[2].seconds ?? 0) - 2) < 0.01, "\(p) \(s.sounds[2])")
            #expect(URL(fileURLWithPath: p.path).deletingLastPathComponent().path == s.folder?.path)
        }
    }

    @Test func shots() async throws {
        guard let dir = ProcessInfo.processInfo.environment["SAMPLER_SHOTS"] else { return }
        try FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        for decks in [2, 4, 6] {
            try await Self.onSampler(decks) { hand, view, _, m in
                let h = hand.h, s = SamplerModel.shared
                PKPrefs.shared.sampler = true
                m.togglePlay(0)
                s.drop(files: try Self.sounds(), on: 0)
                if var p = s.pads[3] { p.mode = .loop; s.set(3, p) }
                if var p = s.pads[1] { p.mode = .hold; s.set(1, p) }
                s.set(9, SamplerPad(path: "/tmp/gone.wav", name: "Gone"))
                h.pump(0.8)
                for size in FXStripTests.sizes {
                    h.resize(size)
                    h.pump(0.3)
                    let area = try #require(view.superview).bounds
                    #expect(area.contains(view.frame), "\(decks) decks, \(size): \(view.frame) in \(area)")
                    #expect(view.pads.allSatisfy { view.bounds.contains($0.frame) } && view.bounds.contains(view.stop.frame))
                    for fx in [true, false] {
                        PKPrefs.shared.fxOpen = fx
                        h.pump(0.9)
                        s.press(4, true); s.press(3, true)
                        h.pump(0.8)
                        h.savePNG("\(dir)/sampler-\(decks)-\(Int(size.width))x\(Int(size.height))-fx-\(fx ? "open" : "closed").png")
                        s.stopAll()
                    }
                    PKPrefs.shared.fxOpen = true
                }
            }
        }
    }
}
}
