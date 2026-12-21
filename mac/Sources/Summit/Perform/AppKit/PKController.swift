import AppKit
import SummitUI

// [akdecks] Perform as a plain AppKit screen of the shell (`ShellScreens`): the controller's view is `PKScreenView`,
// hosted straight in the shell's main area (no SwiftUI ancestor), kept alive and shown / hidden by the shell.
// The model reactions the SwiftUI shell had (`.onChange`) are PKObservation here.

@MainActor final class PerformViewController: NSViewController, ShellScreenController {
    let app: AppModel
    let router: Router
    let model = PerformModel.shared
    let browser = PerformBrowserState()
    let ui = PerformScreenUI()
    private let state = PKScreenState()
    private var screen: PKScreenView!
    private var obs: PKObservation?
    private var lastPlaying = false
    private var lastRevision: Int?
    private var lastPresent: Bool?

    init(app: AppModel, router: Router) {
        self.app = app
        self.router = router
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { fatalError() }

    override func loadView() {
        state.app = app
        state.router = router
        state.active = false
        let v = PKScreenView(model: model, browser: browser, ui: ui, state: state)
        ui.screen = v
        screen = v
        view = v
    }

    func shellScreenDidShow() {
        let t0 = CACurrentMediaTime()
        screen.setActive(true)
        ui.active = true
        let t1 = CACurrentMediaTime()
        PerformLifecycle(app: app, router: router, model: model, browser: browser, ui: ui).appear()
        if obs == nil { obs = PKObservation { [weak self] in self?.react() } }
        if Self.debug { print(String(format: "[pkshow] setActive %.1f ms, appear %.1f ms", (t1 - t0) * 1000, (CACurrentMediaTime() - t1) * 1000)) }
    }
    static let debug = ProcessInfo.processInfo.environment["PK_SHOW_DEBUG"] != nil

    func shellScreenDidHide() {
        screen.setActive(false)
        ui.active = false
    }

    /// The SwiftUI shell's `.onChange` hooks: the decks win over the player; genres follow the library; a controller
    /// appearing opens the panel (back to following the controller).
    private func react() {
        let playing = app.player.isPlaying
        if playing && !lastPlaying { model.pausePlayer() }
        lastPlaying = playing
        let rev = app.library.revision
        if let r = lastRevision, r != rev { model.genres = model.genres }
        lastRevision = rev
        let present = model.midi.connected || model.az?.live == true
        if let was = lastPresent, was != present {
            let key = PerformControllerPanelPref.key
            let raw = UserDefaults.standard.object(forKey: key) as? Int ?? PerformControllerPanelPref.Choice.auto.rawValue
            let next = PerformControllerPanelPref.choiceAfterPresenceChange(PerformControllerPanelPref.Choice(rawValue: raw) ?? .auto,
                                                                            was: was, now: present)
            UserDefaults.standard.set(next.rawValue, forKey: key)
        }
        lastPresent = present
    }
}
