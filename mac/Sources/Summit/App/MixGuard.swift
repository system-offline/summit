import AppKit
import SummitKit
import SummitUI

/// Keys and menu items that would end or cover a set in progress ask first: ⌘Q, ⌘W, and ⌘, on Perform.
@MainActor
enum MixGuard {
    /// Why Summit shouldn't just go away now.
    enum Reason: Equatable { case playing, recording, both }

    static func reason(playing: Bool, recording: Bool) -> Reason? {
        playing ? (recording ? .both : .playing) : recording ? .recording : nil
    }
    static var now: Reason? { reason(playing: PerformModel.shared.deckPlaying, recording: RecModel.shared.isRecording) }

    /// macOS is logging out, restarting or shutting down: a question would hold that up (and lose to its time limit).
    static func systemIsQuitting(_ e: NSAppleEventDescriptor?) -> Bool {
        guard let e, e.eventClass == kCoreEventClass, e.eventID == kAEQuitApplication else { return false }
        return e.attributeDescriptor(forKeyword: AEKeyword(0x7768_793F)) != nil   // 'why?' (kAEQuitReason): only the system's own quits carry it
    }

    // MARK: ⌘Q

    private static var asking = false
    private static var confirmed = false

    static func shouldTerminate(over window: NSWindow?) -> NSApplication.TerminateReply {
        if confirmed || systemIsQuitting(NSAppleEventManager.shared().currentAppleEvent) { return .terminateNow }
        guard let why = now else { return .terminateNow }
        if !asking { ask(why, over: window) }
        return .terminateCancel
    }

    /// Keep Playing is the default (Return) and Esc; Quit takes a click. A sheet, so the decks go on being drawn.
    static func alert(_ why: Reason) -> NSAlert {
        let a = NSAlert()
        a.alertStyle = .warning
        a.messageText = why == .recording ? S.quitRec : S.quitPlaying
        a.informativeText = why == .playing ? S.playingInfo : why == .recording ? S.recInfo : S.bothInfo
        a.addButton(withTitle: why == .recording ? S.keepRec : S.keepPlaying).keyEquivalent = "\r"
        let quit = a.addButton(withTitle: S.quit)
        quit.keyEquivalent = ""
        quit.hasDestructiveAction = true
        return a
    }

    private static func ask(_ why: Reason, over window: NSWindow?) {
        let a = alert(why)
        asking = true
        let esc = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { e in
            guard e.keyCode == 53, e.window === a.window else { return e }
            a.buttons[0].performClick(nil)
            return nil
        }
        let done: (NSApplication.ModalResponse) -> Void = { r in
            asking = false
            if let esc { NSEvent.removeMonitor(esc) }
            if r == .alertSecondButtonReturn { confirmed = true; NSApp.terminate(nil) }
        }
        if let window, window.isVisible, window.attachedSheet == nil {
            NSApp.activate(ignoringOtherApps: true)
            a.beginSheetModal(for: window, completionHandler: done)
        } else {
            DispatchQueue.main.async { done(a.runModal()) }
        }
    }

    // MARK: ⌘W, ⌘,

    /// ⌘W or the red button on the window the set is run from. False: it stays, and a message offers to close it.
    static func mayClose(_ w: NSWindow, toasts: ToastCenter) -> Bool {
        guard now != nil else { return true }
        toasts.show(S.staysOpen, action: S.closeAnyway) { [weak w] in w?.close() }
        return false
    }

    /// Settings from the menu: on Perform mid-mix one key press doesn't take the decks off screen.
    static func openSettings(_ model: AppModel) {
        guard model.router.screen == .perform, PerformModel.shared.deckPlaying else { model.router.go(.settings); return }
        model.toasts.show(S.settingsAsk, action: S.settingsOpen) { [weak model] in model?.router.go(.settings) }
    }

    @MainActor enum S {
        static var quitPlaying: String { L("quit.playing", en: "Quit while a deck is playing?") }
        static var quitRec: String { L("quit.rec", en: "Quit while recording?") }
        static var playingInfo: String { L("quit.playing.i", en: "The music stops at once and the lights go dark. The next start brings the decks back where they are now.") }
        static var recInfo: String { L("quit.rec.i", en: "The recording ends here and is saved.") }
        static var bothInfo: String { L("quit.both.i", en: "The music stops at once, the lights go dark, and the recording ends here and is saved. The next start brings the decks back where they are now.") }
        static var keepPlaying: String { L("quit.keepPlaying", en: "Keep Playing") }
        static var keepRec: String { L("quit.keepRec", en: "Keep Recording") }
        static var quit: String { L("quit.quit", en: "Quit") }
        static var staysOpen: String { L("close.stays", en: "A set is running, so the window stays open") }
        static var closeAnyway: String { L("close.anyway", en: "Close anyway") }
        static var settingsAsk: String { L("settings.midmix", en: "A deck is playing. Settings would replace Perform in this window.") }
        static var settingsOpen: String { L("settings.midmix.open", en: "Open Settings") }
    }
}
