import SummitKit
import SummitUI
import SwiftUI

/// The rekordbox lock (the user's switch), the backups rbguard took before each change (restorable), and the writes
/// the lock blocked. Summit never flips the lock on its own: only the buttons in `LockRow` do, when pressed.
struct LockView: View {
    @Bindable var m: TaggingModel
    @Environment(ToastCenter.self) private var toasts
    @State private var askRestore: RBBackup?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Tokens.s3) {
                LockRow(m: m).padding(.top, Tokens.s4)
                Hairline()
                backups
                Hairline().padding(.top, Tokens.s2)
                blocked
            }
            .padding(.horizontal, Tokens.s6).padding(.bottom, Tokens.s6)
            .frame(maxWidth: 980, alignment: .leading)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .alert(L("rbt.restore"), isPresented: Binding(get: { askRestore != nil }, set: { if !$0 { askRestore = nil } })) {
            Button(L("rbt.restore")) {
                if let b = askRestore { Task { await m.restore(b.stamp, toasts: toasts) } }
            }
            Button(L("cancel"), role: .cancel) {}
        } message: {
            Text(L("rbt.restoreQ", ["s": askRestore.map { TG.stampLabel($0.stamp) } ?? ""]))
        }
    }

    private var restoreBlocker: String? {
        if m.running { return TG.quitToRestore }
        if m.lock?.locked ?? true { return TG.restoreNeeds }
        return nil
    }

    @ViewBuilder private var backups: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(L("rbt.backups")).labelStyle(11, color: Tokens.tube, tracking: 2)
            Text("\(m.backups.count)").font(Typo.mono(11.5)).foregroundStyle(Tokens.muted)
            Spacer()
            if m.health == nil && m.healthBusy { ProgressView().controlSize(.small) }
        }
        Hint(text: TG.backupsHint, color: Tokens.muted)
        if let msg = m.backupMessage { InlineMessage(text: msg.text, ok: msg.ok) { m.backupMessage = nil } }
        if m.backups.isEmpty {
            EmptyState(L("rbt.backups"), symbol: "clock.arrow.circlepath", message: TG.backupsEmpty).frame(minHeight: 180)
        } else {
            if let b = restoreBlocker { Text(b).font(Typo.body(12)).foregroundStyle(TagColor.warn).fixedSize(horizontal: false, vertical: true) }
            VStack(spacing: 0) {
                ForEach(Array(m.backups.enumerated()), id: \.element.id) { k, b in
                    row(b, newest: k == 0)
                }
            }
        }
    }

    private func row(_ b: RBBackup, newest: Bool) -> some View {
        let hi = m.highlightBackup == b.stamp
        return HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: Tokens.s2) {
                    Text(TG.stampLabel(b.stamp)).font(Typo.body(12.5, .medium)).foregroundStyle(hi ? Tokens.hi : Tokens.text)
                    Text(b.stamp).font(Typo.mono(10.5)).foregroundStyle(Tokens.faint)
                    if newest { Text(TG.newest).font(Typo.label(9)).textCase(.uppercase).tracking(1).foregroundStyle(Tokens.sign) }
                    if hi { Text(TG.justMade).font(Typo.label(9)).textCase(.uppercase).tracking(1).foregroundStyle(Tokens.green) }
                }
                if let note = b.note { Text(note).font(Typo.body(11.5)).foregroundStyle(Tokens.muted) }
                let c = TG.backupCounts(b.counts)
                if !c.isEmpty { Text(c).font(Typo.body(11)).foregroundStyle(Tokens.faint) }
            }
            Spacer(minLength: Tokens.s2)
            if m.restoring == b.stamp { ProgressView().controlSize(.small) }
            FlatButton(L("rbt.restore"), icon: "clock.arrow.circlepath", compact: true) { askRestore = b }
                .disabled(restoreBlocker != nil || m.restoring != nil)
                .tip(restoreBlocker ?? L("rbt.restoreQ", ["s": TG.stampLabel(b.stamp)]))
        }
        .padding(.vertical, 7)
        .padding(.horizontal, Tokens.s1)
        .background(hi ? Tokens.selection.opacity(0.5) : .clear)
        .overlay(alignment: .bottom) { Hairline(color: Tokens.lineSoft) }
    }

    @ViewBuilder private var blocked: some View {
        let list = m.lock?.blocked ?? []
        HStack(alignment: .firstTextBaseline) {
            Text(L("rbl.blocked", ["n": list.count])).labelStyle(11, color: Tokens.tube, tracking: 2)
            Spacer()
        }
        if list.isEmpty {
            Hint(text: TG.blockedEmpty, color: Tokens.muted)
        } else {
            Hint(text: TG.blockedWhy, color: Tokens.muted)
            VStack(spacing: 0) {
                ForEach(Array(list.enumerated()), id: \.offset) { _, b in
                    HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
                        Text(Date(timeIntervalSince1970: b.at).formatted(date: .abbreviated, time: .shortened))
                            .font(Typo.mono(11)).foregroundStyle(Tokens.muted).frame(width: 150, alignment: .leading)
                        Text(b.action).font(Typo.body(12.5)).foregroundStyle(Tokens.text).lineLimit(1)
                        Text(b.caller).font(Typo.mono(10.5)).foregroundStyle(Tokens.faint).lineLimit(1)
                        Spacer()
                    }
                    .padding(.vertical, 5)
                    .overlay(alignment: .bottom) { Hairline(color: Tokens.lineSoft) }
                }
            }
        }
    }
}
