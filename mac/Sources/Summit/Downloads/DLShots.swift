// [downloads] Snapshot scripts: `SUMMIT_DL_SHOT=<state>` (with `SUMMIT_DL_MOCK=1`, or `=empty` for nothing
// connected) walks the page into a state on the pretend services, a scratch database and the stand-in for Music.
//   empty | connected | delta | waiting | cleanup | sent | done | find | carted | options
import Foundation

@MainActor
enum DLShots {
    static func run(_ state: String, app: AppModel) {
        Task { @MainActor in
            let m = DLModel.shared
            await m.attach(app)
            guard m.scratch else { return }
            await script(state, m: m)
        }
    }

    /// Walk an attached scratch model into `state` (snapshots, and the UI QA layout tests with their own parts).
    static func script(_ state: String, m: DLModel) async {
        do {
            guard m.scratch else { return }
            m.fakeMusicAuto = false
            await m.reload()
            let mock = m.service as? DLMockService
            // perform/sources' own pretend world (SUMMIT_SOURCES_MOCK=1) starts with nothing followed.
            if mock == nil, state != "connected", state != "empty" {
                for c in m.collections where !c.selected { try? await m.service?.select(collection: c.id, selected: true) }
                await m.reload()
            }
            @MainActor func wait(_ seconds: Double = 20, until ok: @MainActor () -> Bool) async {
                let end = Date().addingTimeInterval(seconds)
                while !ok(), Date() < end { await m.tick(); try? await Task.sleep(for: .milliseconds(120)) }
            }
            mock?.gatedArrivesAfter = nil
            let links = ["https://soundcloud.com/okto-verde/low-tide", "https://soundcloud.com/tessel/night-bus-kaito-remix", "https://soundcloud.com/hanna-brandt/kiln"]
            /// Check the lists, open every bought item's page, and (pretend) save `deliver` of them.
            @MainActor func fetched(deliver: Int = .max) async {
                await m.check()
                let ready = m.readyItems
                m.fetch(ready)
                await wait(8) { !ready.isEmpty && ready.allSatisfy { m.waiting($0) } }
                for job in Array(Set(ready.compactMap(\.job))).sorted().reversed().prefix(deliver) { mock?.deliver(job) }
                await wait { !m.stagedItems.isEmpty }
            }
            switch state {
            case "empty": break
            case "connected":
                for c in m.collections where c.selected { try? await m.service?.select(collection: c.id, selected: false) }
                await m.reload()
            case "delta", "find", "carted", "options":
                await m.check()
                for l in links { await m.addLink(l) }
                if let it = m.items(.toBuy).last { await m.decide([it.id], "ignore") }
                m.collapsed = []
                if state == "options" { m.showOptions = true }
                if state != "delta", state != "options", let it = m.items(.needsYou).first(where: { $0.title == "Kiln" }) {
                    m.find(it)
                    await wait(5) { m.findResult != nil }
                    if state == "carted", let s = m.findResult?.matches.first {
                        m.addToCart(s)
                        await wait(5) { m.item(it.id)?.carted != nil }
                        m.closeFind()
                    }
                }
            case "waiting":
                for l in links.prefix(1) { await m.addLink(l) }
                await fetched(deliver: 1)
                if let it = m.items(.needsYou).first { m.fetch([it]) }
                await wait(3) { !m.linkOpened.isEmpty }
            case "cleanup":
                await fetched()
                let ids = m.stagedItems.prefix(2).map(\.id)
                m.selection = Set(ids)
                m.cursor = ids.first
            case "sent":
                await fetched()
                m.send()
                await wait(10) { !m.sending && m.stagedItems.isEmpty && m.batch != nil }
                await m.fakeImport(2)
                await m.tick()
            case "done":
                await fetched()
                m.send()
                await wait(10) { !m.sending && m.stagedItems.isEmpty && m.batch != nil }
                m.fakeMusicAuto = true
                await wait(40) { (m.batch?.total ?? 0) > 0 && m.batch?.waiting == 0 }
                m.rekordboxHelp = true
            default: break
            }
            m.startLoop()
        }
    }
}
