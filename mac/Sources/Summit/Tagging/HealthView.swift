import SummitKit
import SummitUI
import SwiftUI

/// rekordbox library health: entries whose file moved (and where it is now), files with two entries, Summit tracks
/// rekordbox lacks. Fix goes through rbguard (lock, rekordbox closed, backup first) and never deletes anything.
struct HealthView: View {
    @Bindable var m: TaggingModel
    @Environment(ToastCenter.self) private var toasts
    @Environment(PlayerStore.self) private var player
    @Environment(LibraryStore.self) private var library
    /// SUMMIT_TAGGING_OPEN=1 opens every list (snapshots).
    private static let openAll = ProcessInfo.processInfo.environment["SUMMIT_TAGGING_OPEN"] == "1"
    @State private var openMissing: Bool? = HealthView.openAll ? true : nil
    @State private var openDups = HealthView.openAll
    @State private var openAbsent = HealthView.openAll
    @State private var why: Set<String> = HealthView.openAll ? ["*"] : []
    @State private var confirmFix = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Tokens.s3) {
                LockRow(m: m, compact: true).padding(.top, Tokens.s4)
                Hairline()
                if let h = m.health, h.error == nil {
                    content(h)
                } else if let err = m.health?.error ?? m.healthError {
                    VStack(alignment: .leading, spacing: Tokens.s2) {
                        InlineMessage(text: err, ok: false)
                        Hint(text: L("tgs.errHint"), color: Tokens.muted)
                        CheckButton(busy: m.healthBusy) { Task { await m.loadHealth(refresh: true) } }
                    }
                } else {
                    VStack(spacing: Tokens.s3) {
                        FlatBar(value: 0, height: 3, indeterminate: true).frame(width: 320)
                        Text(TG.checking).font(Typo.body(12)).foregroundStyle(Tokens.muted)
                    }
                    .frame(maxWidth: .infinity).padding(.vertical, 60)
                }
            }
            .padding(.horizontal, Tokens.s6).padding(.bottom, Tokens.s6)
            .frame(maxWidth: 980, alignment: .leading)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .alert(TG.fixTitle, isPresented: $confirmFix) {
            Button(TG.fixGo) { Task { await m.fix(toasts: toasts) } }
            Button(L("cancel"), role: .cancel) {}
        } message: {
            let p = m.fixPlan
            Text(TG.fixPlan(p.relocate, p.merge, p.collect))
        }
    }

    @ViewBuilder private func content(_ h: RBHealth) -> some View {
        HStack(spacing: Tokens.s3) {
            Text(L("rh.total", ["n": h.total.grouped, "s": h.streaming.grouped]) + " · " + (m.healthBusy ? TG.checking : TG.checkedAt(h.at)))
                .font(Typo.body(12)).foregroundStyle(Tokens.muted).lineLimit(2)
            Spacer(minLength: Tokens.s2)
            CheckButton(busy: m.healthBusy) { Task { await m.loadHealth(refresh: true) } }
                .tip(L("tagging.healthCheckTip", en: "Read rekordbox's library again", ja: "rekordbox のライブラリを読み直す"))
        }
        // the numbers
        VStack(spacing: 0) {
            count(L("rh.missing"), h.missing.count, bad: h.missing.count > 0)
            count(L("rh.fixable"), h.foundAgain, bad: false, indent: true)
            count(L("rh.lost"), h.lost, bad: h.lost > 0, indent: true)
            count(L("rh.dups"), h.duplicates.count, bad: !h.duplicates.isEmpty)
            count(TG.absentTitle, h.notInRb, bad: false)
        }
        // fix
        fixBar(h)
        if h.dupPlaylist > 0 { Hint(text: L("rh.removeHint", ["n": h.dupPlaylist.grouped]), color: TagColor.warn) }
        if h.missing.isEmpty && h.duplicates.isEmpty {
            HStack(spacing: 6) {
                Image(systemName: "checkmark.seal").foregroundStyle(Tokens.green)
                Text(TG.allGood).font(Typo.body(12.5)).foregroundStyle(Tokens.green)
            }
            .padding(.vertical, Tokens.s2)
        }
        // the lists
        Disclosure(title: L("rh.missingList", ["n": h.missing.count]), color: h.missing.isEmpty ? Tokens.tube : TagColor.warn,
                   open: Binding(get: { openMissing ?? (h.foundAgain > 0) }, set: { openMissing = $0 })) {
            if h.missing.isEmpty { Hint(text: TG.noneMissing, color: Tokens.muted) }
            ForEach(h.missing) { missingRow($0) }
        }
        Disclosure(title: L("rh.dupList", ["n": h.duplicates.count]), color: h.duplicates.isEmpty ? Tokens.tube : TagColor.warn, open: $openDups) {
            if h.duplicates.isEmpty { Hint(text: TG.noneDups, color: Tokens.muted) } else { Hint(text: TG.keepWhy, color: Tokens.muted).padding(.bottom, Tokens.s1) }
            ForEach(h.duplicates) { dupRow($0) }
        }
        Disclosure(title: L("rh.absentList", ["n": h.notInRb]), open: $openAbsent) {
            Hint(text: TG.absentHint, color: Tokens.muted).padding(.bottom, Tokens.s1)
            if h.notInRbList.isEmpty { Hint(text: TG.noneAbsent, color: Tokens.muted) }
            LazyVStack(alignment: .leading, spacing: 0) {
                ForEach(h.notInRbList) { a in absentRow(a) }
            }
            if h.notInRb > h.notInRbList.count { Hint(text: L("tgs.more", ["n": h.notInRbList.count, "t": h.notInRb])) }
        }
        Hint(text: L("rh.hint")).padding(.top, Tokens.s2)
    }

    private func count(_ label: String, _ n: Int, bad: Bool, indent: Bool = false) -> some View {
        HStack {
            Text(label).font(Typo.body(12.5)).foregroundStyle(indent ? Tokens.muted : Tokens.text).padding(.leading, indent ? Tokens.s4 : 0)
            Spacer()
            Text(n.grouped).font(Typo.mono(13)).foregroundStyle(bad ? Tokens.danger : n == 0 ? Tokens.faint : Tokens.text)
        }
        .padding(.vertical, 4)
        .overlay(alignment: .bottom) { Hairline(color: Tokens.lineSoft) }
    }

    @ViewBuilder private func fixBar(_ h: RBHealth) -> some View {
        let n = m.fixIDs.count
        let p = m.fixPlan
        VStack(alignment: .leading, spacing: Tokens.s2) {
            if h.fixable > 0 {
                Hint(text: TG.fixPlan(p.relocate, p.merge, p.collect), color: Tokens.muted)
            }
            HStack(spacing: Tokens.s3) {
                FlatButton(L("rh.fix", ["n": n.grouped]), icon: "wrench.adjustable", kind: .primary) { confirmFix = true }
                    .disabled(m.fixBlocker != nil || m.fixing)
                    .fixedSize()
                if m.fixing { ProgressView().controlSize(.small) }
                Spacer()
                if n < h.fixable {
                    FlatButton(TG.tickAll, kind: .ghost, compact: true) { m.skipped = [] }
                }
            }
            if let b = m.fixBlocker, h.fixable > 0 {
                Text(b).font(Typo.body(12)).foregroundStyle(TagColor.warn).fixedSize(horizontal: false, vertical: true)
            }
            if let msg = m.healthMessage { InlineMessage(text: msg.text, ok: msg.ok) { m.healthMessage = nil } }
        }
        .padding(.vertical, Tokens.s2)
    }

    // MARK: rows

    private func tick(_ id: String) -> some View {
        Toggle("", isOn: Binding(get: { !m.skipped.contains(id) },
                                 set: { on in if on { m.skipped.remove(id) } else { m.skipped.insert(id) } }))
            .toggleStyle(.checkbox).labelsHidden().controlSize(.small).tip(TG.fixTick)
    }

    private func work(_ e: RBEntry) -> String { L("rh.work", ["c": e.cues, "p": e.playlists, "n": e.plays]) }

    private func missingRow(_ r: RBMissing) -> some View {
        let e = r.entry
        return VStack(alignment: .leading, spacing: 3) {
            HStack(alignment: .firstTextBaseline, spacing: Tokens.s2) {
                if r.fixable { tick(r.id) } else { Image(systemName: "questionmark.circle").font(.system(size: 11)).foregroundStyle(Tokens.danger).frame(width: 16) }
                (Text(e.title).foregroundStyle(Tokens.text) + Text(e.artist.isEmpty ? "" : "  ·  \(e.artist)").foregroundStyle(Tokens.muted))
                    .font(Typo.body(12.5, .medium)).lineLimit(1)
                Spacer(minLength: Tokens.s2)
                Text(work(e)).font(Typo.mono(11)).foregroundStyle(Tokens.muted).fixedSize()
                whyButton(r.id)
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(e.path).font(Typo.mono(10.5)).foregroundStyle(Tokens.faint).strikethrough(r.fixable, color: Tokens.faint)
                    .lineLimit(1).truncationMode(.middle).help(e.path)
                if let new = r.new {
                    Text("→ " + new).font(Typo.mono(10.5)).foregroundStyle(Tokens.green).lineLimit(1).truncationMode(.middle).help(new)
                }
                if let a = r.action {
                    Text(L("rh.act." + a)).font(Typo.body(11.5, .medium)).foregroundStyle(Tokens.tube)
                }
                Text(r.reason).font(Typo.body(11.5)).foregroundStyle(r.fixable ? Tokens.muted : Tokens.danger)
                if let o = r.other {
                    Text(L("rh.other", ["w": work(o)])).font(Typo.body(11.5)).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                }
                if why.contains(r.id) || why.contains("*") {
                    if r.candidates.isEmpty {
                        Hint(text: TG.lostWhy, color: Tokens.muted)
                    } else {
                        Text(TG.candidates).labelStyle(9.5, color: Tokens.muted, tracking: 1.2).padding(.top, 2)
                        ForEach(Array(r.candidates.enumerated()), id: \.offset) { k, c in
                            Text((k == 0 && r.fixable ? "✓ " : "· ") + c).font(Typo.mono(10.5))
                                .foregroundStyle(k == 0 && r.fixable ? Tokens.green : Tokens.muted)
                                .lineLimit(1).truncationMode(.middle).help(c).textSelection(.enabled)
                        }
                        Hint(text: TG.pickWhy, color: Tokens.faint)
                    }
                }
            }
            .padding(.leading, 24)
        }
        .padding(.vertical, 6)
        .overlay(alignment: .bottom) { Hairline(color: Tokens.lineSoft) }
    }

    private func whyButton(_ id: String) -> some View {
        Button { withAnimation(Tokens.quick) { if why.contains(id) { why.remove(id) } else { why.insert(id) } } } label: {
            Text(TG.whyShort).font(Typo.label(9.5)).textCase(.uppercase).tracking(1)
                .foregroundStyle(why.contains(id) ? Tokens.hi : Tokens.muted)
        }
        .buttonStyle(.plain).tip(TG.whyTip)
    }

    private func dupRow(_ d: RBDuplicate) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(d.path).font(Typo.mono(10.5)).foregroundStyle(Tokens.muted).lineLimit(1).truncationMode(.middle).help(d.path)
            HStack(alignment: .firstTextBaseline, spacing: Tokens.s2) {
                Text(L("rh.keep")).font(Typo.label(9.5)).textCase(.uppercase).tracking(1).foregroundStyle(Tokens.green).frame(width: 60, alignment: .leading)
                Text(d.keep.title).font(Typo.body(12.5, .medium)).foregroundStyle(Tokens.text).lineLimit(1)
                Spacer(minLength: Tokens.s2)
                Text(work(d.keep) + " · " + d.keep.added).font(Typo.mono(11)).foregroundStyle(Tokens.muted).fixedSize()
            }
            ForEach(d.extra) { e in
                HStack(alignment: .firstTextBaseline, spacing: Tokens.s2) {
                    if e.inDupPlaylist || d.warn != nil {
                        Image(systemName: "tray.full").font(.system(size: 10)).foregroundStyle(Tokens.faint).frame(width: 16)
                    } else {
                        tick(e.id)
                    }
                    Text(e.inDupPlaylist ? L("rh.queued") : L("rh.collect")).font(Typo.body(12)).foregroundStyle(e.inDupPlaylist ? Tokens.faint : Tokens.tube)
                        .frame(width: 220, alignment: .leading).lineLimit(1)
                    Spacer(minLength: Tokens.s2)
                    Text(work(e) + " · " + e.added).font(Typo.mono(11)).foregroundStyle(Tokens.muted).fixedSize()
                }
                .padding(.leading, 0)
                .help(e.path)
            }
            if let w = d.warn { Text(w).font(Typo.body(11.5)).foregroundStyle(Tokens.danger) }
        }
        .padding(.vertical, 6)
        .overlay(alignment: .bottom) { Hairline(color: Tokens.lineSoft) }
    }

    private func absentRow(_ a: RBAbsent) -> some View {
        let playing = player.currentID == a.id
        return HStack(spacing: Tokens.s2) {
            Image(systemName: playing ? "speaker.wave.2.fill" : "play.fill").font(.system(size: 9))
                .foregroundStyle(playing ? Tokens.sign : Tokens.faint).frame(width: 14)
            (Text(a.title).foregroundStyle(playing ? Tokens.hi : Tokens.text) + Text(a.artist.isEmpty ? "" : "  ·  \(a.artist)").foregroundStyle(Tokens.muted))
                .font(Typo.body(12.5)).lineLimit(1)
            Spacer()
        }
        .frame(height: Tokens.rowHeight)
        .overlay(alignment: .bottom) { Hairline(color: Tokens.lineSoft) }
        .contentShape(Rectangle())
        .onTapGesture { if library.track(id: a.id) != nil { player.play(id: a.id) } }
        .help(TG.absentPlay)
    }
}
