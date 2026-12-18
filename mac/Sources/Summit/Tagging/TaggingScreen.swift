import AppKit
import SummitKit
import SummitUI
import SwiftUI

/// Tagging: rekordbox My Tags coverage (read only), loudness, rekordbox library health, and the rekordbox lock with
/// its backups and blocked writes. Router param picks the section: "mytags" (default), "loudness", "health", "lock".
struct TaggingScreen: View {
    @Environment(AppModel.self) private var app
    @Environment(Router.self) private var router

    private var section: TaggingSection { TaggingSection(rawValue: router.route.param ?? "") ?? .mytags }

    var body: some View {
        let m = TaggingModel.shared(for: app.api)
        VStack(spacing: 0) {
            SectionBar(m: m, section: section) { s in router.replaceParam(s == .mytags ? nil : s.rawValue) }
            Hairline()
            Group {
                switch section {
                case .mytags: MyTagsView(m: m)
                case .loudness: LoudnessView(m: m)
                case .health: HealthView(m: m)
                case .lock: LockView(m: m)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        }
        .background(Tokens.bg)
        .onAppear { m.goToLock = { router.replaceParam(TaggingSection.lock.rawValue) } }
        // Read-only polling while the screen is open: the lock + whether rekordbox is open every 5 s, loudness every
        // 1.5 s while it measures. My Tags is read again when it's over a minute old.
        .task(id: section) { await Self.refresh(m, section, first: true) }
        .task {
            await Self.firstLoad(m)
            var tick = 0
            while !Task.isCancelled {
                let fast = m.loud?.job.running == true
                try? await Task.sleep(for: .seconds(fast ? 1.5 : 2.5))
                if Task.isCancelled { break }
                tick += 1
                if fast || tick % 4 == 0 { await m.loadLoudness() }
                if tick % 2 == 0 { await m.pollRunning() }
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            // back from rekordbox: re-read what may have changed there
            Task {
                if section == .mytags { await m.freshenTagging() }
                await m.pollRunning()
            }
        }
    }

    /// Everything the tabs' status glyphs need, once.
    static func firstLoad(_ m: TaggingModel) async {
        async let a: Void = m.pollRunning()
        async let b: Void = m.loud == nil ? m.loadLoudness() : ()
        async let c: Void = m.health == nil ? m.loadHealth() : ()
        _ = await (a, b, c)
    }

    static func refresh(_ m: TaggingModel, _ s: TaggingSection, first: Bool) async {
        switch s {
        case .mytags: await m.freshenTagging()
        case .loudness: await m.loadLoudness()
        case .health, .lock: if m.health == nil { await m.loadHealth() }
        }
    }
}

/// Section tabs (flat, underlined when active) with each section's status, and the lock state on the right.
private struct SectionBar: View {
    @Bindable var m: TaggingModel
    var section: TaggingSection
    var go: (TaggingSection) -> Void

    var body: some View {
        HStack(spacing: 0) {
            ForEach(TaggingSection.allCases) { s in
                Tab(title: title(s), glyph: m.glyph(s), on: s == section) { go(s) }
                    .tip(TG.secTip(s))
            }
            Spacer(minLength: Tokens.s2)
            lockChip
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 38)
        .background(Tokens.panel.opacity(0.5))
    }

    private func title(_ s: TaggingSection) -> String {
        switch s {
        case .mytags: return TG.secMyTags
        case .loudness: return TG.secLoudness
        case .health: return TG.secHealth
        case .lock: return TG.secLock
        }
    }

    @ViewBuilder private var lockChip: some View {
        if let l = m.lock {
            Button { go(.lock) } label: {
                HStack(spacing: 5) {
                    Image(systemName: l.locked ? "lock.fill" : "lock.open.fill").font(.system(size: 10.5, weight: .semibold))
                    ViewThatFits(in: .horizontal) {  // narrow window: just the write state (the rest is in the tooltip)
                        Text(TG.statusChip(running: m.running, locked: l.locked, once: l.once)).fixedSize()
                        Text(TG.statusChip(running: m.running, locked: l.locked, once: l.once, short: true)).fixedSize()
                    }
                    .font(Typo.body(12)).lineLimit(1)
                    Image(systemName: "chevron.right").font(.system(size: 8.5, weight: .bold)).opacity(0.6)
                }
                .foregroundStyle(l.locked ? Tokens.tube : TagColor.warn)
                .padding(.horizontal, 6).frame(height: 24)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .tip(TG.statusChipTip(running: m.running, locked: l.locked, once: l.once))
        }
    }
}

private struct Tab: View {
    var title: String
    var glyph: TaggingModel.Glyph
    var on: Bool
    var action: () -> Void
    @State private var hover = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Text(title).font(Typo.label(11)).textCase(.uppercase).tracking(1.4)
                    .foregroundStyle(on ? Tokens.hi : hover ? Tokens.tube : Tokens.muted)
                    .lineLimit(1)
                badge
            }
            .padding(.horizontal, Tokens.s3)
            .frame(maxHeight: .infinity)
            .overlay(alignment: .bottom) {
                Rectangle().fill(on ? Tokens.sign : .clear).frame(height: 2).shadow(color: Tokens.sign.opacity(on ? 0.7 : 0), radius: 4)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 }
        .animation(Tokens.quick, value: on)
    }

    @ViewBuilder private var badge: some View {
        switch glyph {
        case .ok: Image(systemName: "checkmark").font(.system(size: 9, weight: .bold)).foregroundStyle(Tokens.green)
        case .count(let n): Text(n.grouped).font(Typo.mono(10.5)).foregroundStyle(TagColor.warn)
        case .busy: ProgressView().controlSize(.mini)
        case .attention: Text("!").font(Typo.label(11, .bold)).foregroundStyle(TagColor.warn)
        case .locked: Image(systemName: "lock.fill").font(.system(size: 9)).foregroundStyle(Tokens.muted)
        case .unlocked: Image(systemName: "lock.open.fill").font(.system(size: 9)).foregroundStyle(TagColor.warn)
        case .none: EmptyView()
        }
    }
}
