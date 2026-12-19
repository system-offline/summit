// [downloads] Snapshot scripts: `SUMMIT_DL_SHOT=<state>` (with `SUMMIT_DL_MOCK=1`, or `=empty` for nothing
// connected) walks the page into a state on the pretend services, a scratch database and the stand-in for Music.
//   empty | connected | delta | syncing | cleanup | sent | done | find | carted | options
import Foundation

@MainActor
enum DLShots {
    static func run(_ state: String, app: AppModel) {
        Task { @MainActor in
            let m = DLModel.shared
            await m.attach(app)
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
            @MainActor func downloaded() async {
                await m.check()
                mock?.secondsPerDownload = 0.05
                m.download(m.readyItems)
                await wait { !m.stagedItems.isEmpty && m.downloading.isEmpty && m.readyItems.isEmpty }
            }
            switch state {
            case "empty": break
            case "connected":
                for c in m.collections where c.selected { try? await m.service?.select(collection: c.id, selected: false) }
                await m.reload()
            case "delta", "find", "carted", "options":
                await m.check()
                if let it = m.items(.unavailable).last { await m.decide([it.id], "ignore") }
                m.collapsed = []
                if state == "options" { m.showOptions = true }
                if state != "delta", state != "options", let it = m.items(.unavailable).first {
                    m.find(it)
                    await wait(5) { m.findResult != nil }
                    if state == "carted", let s = m.findResult?.matches.first {
                        m.addToCart(s)
                        await wait(5) { m.item(it.id)?.carted != nil }
                        m.closeFind()
                    }
                }
            case "syncing":
                await m.check()
                mock?.secondsPerDownload = 0.25
                mock?.stallAfter = 1
                m.download(m.readyItems)
                await wait(30) { m.stagedItems.count >= 1 && m.jobs.values.contains { $0.state == "running" && ($0.progress ?? 0) > 0.3 } }
            case "cleanup":
                await downloaded()
                let ids = m.stagedItems.prefix(2).map(\.id)
                m.selection = Set(ids)
                m.cursor = ids.first
            case "sent":
                await downloaded()
                m.send()
                await wait(10) { !m.sending && m.stagedItems.isEmpty && m.batch != nil }
                await m.fakeImport(2)
                await m.tick()
            case "done":
                await downloaded()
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
