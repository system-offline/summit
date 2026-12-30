import AppKit
import QuartzCore
import SwiftUI
import Testing
import SummitKit
import SummitUI
@testable import Summit

extension UIQA {
@MainActor @Suite(.serialized) struct ContractLatencyTests {
    @Test func cueTapsCauseZeroDeckRelayoutsWhilePlaying() async throws {
        try await PerformDragTests.perform(2, playing: 1) { h, hand, m in
            let deckViews = PerformSetTests.find(h.window.contentView, PKDeckView.self)
            let deck0 = try #require(deckViews.first { $0.d == 0 })
            let cueKey = try #require(PerformSetTests.find(deck0, PKKey.self).first { $0.accessibilityLabel() == PerfS.cueTitle })
            let p = hand.middle(cueKey)
            h.pump(0.2)
            let before = deck0.layoutCount
            for _ in 0..<10 {
                hand.w.sendEvent(hand.event(.leftMouseDown, p))
                h.pump(0.02)
                hand.w.sendEvent(hand.event(.leftMouseUp, p))
                h.pump(0.02)
            }
            let delta = deck0.layoutCount - before
            print("[contract] cue 10 taps: PKDeckView layoutCount delta=\(delta)")
            #expect(delta == 0, "10 cue taps caused \(delta) PKDeckView relayouts")
        }
    }

    @Test func musicalControlsFireOnMouseDown() async throws {
        try await PerformDragTests.perform(2, playing: 1) { h, hand, m in
            let deckViews = PerformSetTests.find(h.window.contentView, PKDeckView.self)
            let deck0 = try #require(deckViews.first { $0.d == 0 })
            let syncKey = try #require(PerformSetTests.find(deck0, PKKey.self).first { $0.accessibilityLabel() == PerfS.syncTitle })
            let syncPoint = hand.middle(syncKey)
            let syncBefore = m.decks[0].synced
            let t0 = CACurrentMediaTime()
            hand.w.sendEvent(hand.event(.leftMouseDown, syncPoint))
            h.pump(0.01)
            let syncDownMs = (CACurrentMediaTime() - t0) * 1000
            let syncChangedOnDown = m.decks[0].synced != syncBefore
            hand.w.sendEvent(hand.event(.leftMouseUp, syncPoint))
            h.pump(0.02)
            print("[contract] syncKey mouseDown: changed=\(syncChangedOnDown) elapsed=\(String(format: "%.2f", syncDownMs)) ms")
            #expect(syncChangedOnDown, "syncKey must fire on mouseDown, not mouseUp")

            let strip = try #require(PerformSetTests.find(h.window.contentView, PerformFXStripView.self).first)
            let fxOn = try #require(strip.fxOnKey(0))
            let fxPoint = hand.middle(fxOn)
            let fxBefore = PerformFXModel.shared.unit(0).on
            let t1 = CACurrentMediaTime()
            hand.w.sendEvent(hand.event(.leftMouseDown, fxPoint))
            h.pump(0.01)
            let fxDownMs = (CACurrentMediaTime() - t1) * 1000
            let fxChangedOnDown = PerformFXModel.shared.unit(0).on != fxBefore
            hand.w.sendEvent(hand.event(.leftMouseUp, fxPoint))
            h.pump(0.02)
            print("[contract] fxOnKey(0) mouseDown: changed=\(fxChangedOnDown) elapsed=\(String(format: "%.2f", fxDownMs)) ms")
            #expect(fxChangedOnDown, "Beat FX ON key must fire on mouseDown, not mouseUp")

            let pad = try #require(PerformSetTests.find(deck0, PKPad.self).first { $0.at == nil })
            let padPoint = hand.middle(pad)
            let t2 = CACurrentMediaTime()
            hand.w.sendEvent(hand.event(.leftMouseDown, padPoint))
            h.pump(0.02)
            let padDownMs = (CACurrentMediaTime() - t2) * 1000
            let padCreatedOnDown = m.decks[0].hotcues[pad.i] != nil
            hand.w.sendEvent(hand.event(.leftMouseUp, padPoint))
            h.pump(0.02)
            m.clearHotcue(0, pad.i)
            h.pump(0.02)
            print("[contract] empty PKPad(\(pad.i)) mouseDown: created=\(padCreatedOnDown) elapsed=\(String(format: "%.2f", padDownMs)) ms")
            #expect(padCreatedOnDown, "empty hot cue pad must create on mouseDown, not mouseUp")
        }
    }

    @Test func framedPopoverOpenLatencyAndFrameCost() async throws {
        try await PerformSetTests.onScreen { h, app, m in
            app.router.go(.perform); h.pump(0.5)
            try await PerformLayoutTests.load(2)
            m.setDeckCount(2); h.pump(0.5)
            defer { for d in 0..<2 where m.decks[d].playing { m.togglePlay(d) }; m.deckCount = 2 }
            if !m.decks[0].playing { m.togglePlay(0) }
            h.pump(0.3)

            let wasLive = RowStage.live
            RowStage.live = true
            defer { RowStage.live = wasLive }

            let anchor = try #require(PerformSetTests.find(h.window.contentView, PKDeckView.self).first { $0.d == 0 })
            let fp = FramedPopover()
            defer { fp.close() }
            let filter = Binding<TrackFilter>(get: { TrackFilter() }, set: { _ in })
            let content = AnyView(TrackFilterPopover(filter: filter).environment(app))

            let start = CACurrentMediaTime()
            var maxTickMs = 0.0
            fp.show(content, from: anchor)

            var visible = false
            while CACurrentMediaTime() - start < 0.5 {
                let s0 = CACurrentMediaTime()
                h.pump(0.002)
                let dt = (CACurrentMediaTime() - s0) * 1000
                if dt > maxTickMs { maxTickMs = dt }
                if let p = fp.popover, p.isShown, let vc = p.contentViewController {
                    if vc is NSHostingController<AnyView> || !vc.children.isEmpty {
                        visible = true
                        break
                    }
                }
            }
            let totalMs = (CACurrentMediaTime() - start) * 1000
            print("[contract] FramedPopover (live=true): visible=\(visible) total=\(String(format: "%.2f", totalMs)) ms, maxTick=\(String(format: "%.2f", maxTickMs)) ms")
            #expect(visible, "FramedPopover never became visible")
            #expect(totalMs < 100.0, "FramedPopover took \(String(format: "%.2f", totalMs)) ms (> 100 ms)")
        }
    }
}
}
