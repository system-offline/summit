import AppKit
import SwiftUI
import SummitUI
import Testing
@testable import Summit

/// [audioout] The Audio output picker in Perform's top bar and in Settings at the user's full-screen sizes (1512×982,
/// 1512×945): present, inside the 38 pt header (Perform) / the column (Settings), not truncated to nothing.
/// AUDIOOUT_SHOTS=<dir>: save each as a PNG. Null audio (uiqa.sh), no device is ever opened.
extension UIQA {
@MainActor @Suite(.serialized) struct AudioOutputPickerLayoutTests {
    static let sizes = [CGSize(width: 1512, height: 982), CGSize(width: 1512, height: 945)]

    static func shot(_ h: UIHost, _ name: String) {
        guard let dir = ProcessInfo.processInfo.environment["AUDIOOUT_SHOTS"] else { return }
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        h.savePNG("\(dir)/\(name).png")
    }

    @Test func pickerSitsInPerformsTopBarAndSettings() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            for size in Self.sizes {
                let tag = "\(Int(size.width))×\(Int(size.height))"
                let app = AppModel(route: Route(.perform), snapshot: true)
                app.library.apply(try UIQALibrary.payload())
                let h = UIHost(size: size) { RootView().environment(app) }
                await Task.yield()
                h.pump(0.8)
                Self.shot(h, "perform-\(Int(size.width))x\(Int(size.height))")
                if let f = h.frame("perform.audioOutput") {
                    #expect(f.width >= 20 && f.height > 0 && f.height <= 38, "\(tag): picker \(f)")
                    #expect(f.minX >= 0 && f.maxX <= size.width, "\(tag): picker off screen \(f)")
                } else {
                    Issue.record("\(tag): no Audio output picker in Perform's top bar")
                }
                h.close()

                let s = AppModel(route: Route(.settings, "audio"), snapshot: true)
                let hs = UIHost(size: size) { RootView().environment(s) }
                await Task.yield()
                hs.pump(1.0)
                Self.shot(hs, "settings-\(Int(size.width))x\(Int(size.height))")
                for id in ["settings.audioOutput.perform", "settings.audioOutput.player", "settings.audioOutput.autoSwitch"] {
                    guard let f = hs.frame(id) else { Issue.record("\(tag): \(id) missing"); continue }
                    #expect(f.width > 40 && f.maxX <= size.width, "\(tag): \(id) \(f)")
                }
                hs.close()
            }
        }
    }

    /// [sync] Settings › Perform has the "Sync matches" row, on screen, with both choices and the help under it.
    @Test func syncMatchesRowSitsInSettings() async throws {
        try await SharedStateGate.run {
            UIQAEnv.setUp()
            for size in Self.sizes {
                let tag = "\(Int(size.width))×\(Int(size.height))"
                let s = AppModel(route: Route(.settings, "perform"), snapshot: true)
                let hs = UIHost(size: size) { RootView().environment(s) }
                await Task.yield()
                hs.pump(1.5)
                Self.shot(hs, "settings-sync-\(Int(size.width))x\(Int(size.height))")
                for id in ["settings.perform.syncMatches", "settings.perform.syncMatchesHelp"] {
                    guard let f = hs.frame(id) else { Issue.record("\(tag): \(id) missing"); continue }
                    #expect(f.width > 40 && f.minX >= 0 && f.maxX <= size.width && f.minY >= 0 && f.maxY <= size.height, "\(tag): \(id) \(f)")
                }
                hs.close()
            }
        }
    }
}
}
