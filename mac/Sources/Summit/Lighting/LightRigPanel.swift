import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// [rig] The Rig tab: pick or make a rig, see and drag its lights on a floor plan, set addresses and aim, add lights,
/// and walk through a light check. The slot under the plan (one light's settings, or the check) has a fixed height,
/// so nothing below it moves when the selection changes or a check starts.
struct LightRigPanel: View {
    /// [r33] Its parts come in one per frame (`LightPanelStage`); nil: all there.
    var stage: LightPanelStage?
    private func at(_ k: Int) -> Bool { (stage?.n ?? .max) >= k }
    @State private var rig = LightRigModel.shared
    @State private var naming: Naming?
    @State private var newName = ""
    @State private var adding: Lighting.FixtureProfile?
    @State private var addMode = ""
    @State private var addCount = 4
    @FocusState private var nameFocus: Bool
    private var m: LightModel { LightModel.shared }

    enum Naming: Equatable { case new, copy, rename(String) }
    static let slotHeight: CGFloat = 132

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(alignment: .leading, spacing: 0) {
            Group { if at(1) { header } else { Color.clear } }.frame(height: 40).padding(.horizontal, Tokens.s3)
            Hairline(color: Tokens.lineSoft)
            if naming != nil { nameRow; Hairline(color: Tokens.lineSoft) }
            if let e = rig.error {
                HStack(alignment: .firstTextBaseline) {
                    Text(e).font(Typo.small).foregroundStyle(Tokens.danger).fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: Tokens.s2)
                    Button { rig.error = nil } label: { Image(systemName: "xmark").font(.system(size: 9)) }.buttonStyle(.plain).help(L("rig.dismiss", en: "Dismiss"))
                }
                .padding(.horizontal, Tokens.s3).padding(.vertical, 6)
            }
            if let d = rig.doc {
                if d.fixtures.isEmpty { empty } else { lights(d) }
                Hairline(color: Tokens.lineSoft)
                if at(5) { addRow } else { Color.clear.frame(height: 36) }
            } else if rig.loaded { noRig }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .uiAnchor("light.rig")
        .onAppear { rig.loadSoon() }
        .onChange(of: m.isOn) { rig.load() }   // the first turn-on imports MAIN
    }

    // MARK: header

    private var header: some View {
        HStack(spacing: Tokens.s2) {
            Menu {
                ForEach(rig.names, id: \.self) { n in
                    Button { rig.choose(n) } label: { if n == rig.name { Label(n, systemImage: "checkmark") } else { Text(n) } }
                }
                Divider()
                Button(L("rig.new", en: "New rig…")) { begin(.new) }
                Button(L("rig.copy", en: "Copy this rig…")) { begin(.copy) }.disabled(rig.doc == nil)
                Divider()
                Button(L("rig.restore", en: "Restore original")) { rig.restoreOriginal() }.disabled(!LightRigFile.canRestore(rig.name))
                let others = rig.names.filter { $0 != rig.name && !LightRigFile.isBuiltIn($0) }
                Menu(L("rig.rename", en: "Rename")) { ForEach(others, id: \.self) { n in Button(n + "…") { begin(.rename(n)) } } }.disabled(others.isEmpty)
                Menu(L("rig.delete", en: "Delete")) {
                    ForEach(others, id: \.self) { n in
                        Button(n) { if rig.rename(n, to: nil) { m.app?.toasts.show(L("rig.deleted", en: "Deleted {n}", ["n": n]), undo: rig.renameUndo) } }
                    }
                }.disabled(others.isEmpty)
            } label: {
                HStack(spacing: 4) {
                    Text(rig.name).font(Typo.small).foregroundStyle(Tokens.sign).lineLimit(1).truncationMode(.middle)
                    Image(systemName: "chevron.down").font(.system(size: 8, weight: .semibold)).foregroundStyle(Tokens.sign)
                }
                .contentShape(Rectangle())
            }
            .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
            .help(L("rig.pick.help", en: "The rig the lights run on. Switching keeps the output open and the show playing."))
            .uiAnchor("light.rig.pick")
            if let d = rig.doc { Text(L("rig.count", en: "{n} lights", ["n": d.fixtures.count])).font(Typo.small).foregroundStyle(Tokens.faint).fixedSize() }
            Spacer(minLength: Tokens.s2)
            Button { rig.check == nil ? rig.startCheck(from: rig.selected) : rig.stopCheck() } label: {
                Text(rig.check == nil ? L("rig.check", en: "Check lights") : L("rig.check.stop", en: "Stop check"))
            }
            .buttonStyle(FlatButtonStyle(.outline, active: rig.check != nil, compact: true)).fixedSize()
            .disabled(rig.doc?.fixtures.isEmpty ?? true)
            .help(L("rig.check.help", en: "Lights one fixture after another so you can see that each works, has the right address and hangs where the rig says. With no output chosen it only shows on the stage."))
            .uiAnchor("light.rig.check")
        }
    }

    private func begin(_ n: Naming) {
        naming = n
        newName = switch n { case .new: ""; case .copy: rig.name + " 2"; case .rename(let r): r }
        nameFocus = true
    }

    private var nameRow: some View {
        HStack(spacing: Tokens.s2) {
            TextField(L("rig.name", en: "Rig name, e.g. the venue"), text: $newName)
                .textFieldStyle(.plain).font(Typo.small).focused($nameFocus)
                .onSubmit(finishNaming)
                .onExitCommand { naming = nil }
            Button(naming == .copy ? L("rig.name.copy", en: "Copy") : naming == .new ? L("rig.name.make", en: "Create") : L("rig.rename", en: "Rename"), action: finishNaming)
                .buttonStyle(FlatButtonStyle(.outline, compact: true)).fixedSize()
            Button(L("rig.name.cancel", en: "Cancel")) { naming = nil; rig.error = nil }.buttonStyle(.plain).font(Typo.small).foregroundStyle(Tokens.muted)
        }
        .padding(.horizontal, Tokens.s3).frame(height: 36)
    }

    private func finishNaming() {
        if case .rename(let n) = naming { if rig.rename(n, to: newName) { naming = nil }; return }
        if rig.create(newName, copy: naming == .copy) { naming = nil }
    }

    // MARK: empty states

    private var noRig: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            Text(L("rig.none", en: "No rig yet")).font(Typo.body()).foregroundStyle(Tokens.text)
            Text(L("rig.none.msg", en: "Turning Lighting on imports your MAIN venue from SoundSwitch. Without SoundSwitch, make a rig and add your lights."))
                .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            Button(L("rig.new", en: "New rig…")) { begin(.new) }.buttonStyle(FlatButtonStyle(.outline, compact: true))
        }
        .padding(Tokens.s3)
    }

    private var empty: some View {
        VStack(alignment: .leading, spacing: Tokens.s2) {
            Text(L("rig.empty", en: "Add your lights")).font(Typo.body()).foregroundStyle(Tokens.text)
            Text(L("rig.empty.msg", en: "Pick a kind below and how many you have. Summit places them in a row and gives each a free DMX address; set the same address on the light itself, then run Check lights. Your saved shows fit themselves to the new rig."))
                .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            if let old = m.rigWaiting {
                Text(L("rig.waiting", en: "The lights stay on {n} until this rig has its first light.", ["n": old]))
                    .font(Typo.small).foregroundStyle(Tokens.text).fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(Tokens.s3)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    // MARK: plan, slot, list

    @ViewBuilder private func lights(_ d: Lighting.VenueDoc) -> some View {
        let clash = LightRigFile.conflicts(d)
        Group {
            if at(2) {
                LightRigPlan(doc: d, selected: rig.selected, results: rig.check?.results ?? [:],
                             pick: { rig.selected = $0; if let i = rig.check?.order.firstIndex(of: $0) { rig.goto(i) } },
                             drop: { id, x, z in rig.move(id, x: x, z: z) })
            } else { Color.clear }
        }
            .frame(height: 168)
            .uiAnchor("light.rig.plan")
        Hairline(color: Tokens.lineSoft)
        Group {
            if !at(3) { Color.clear } else if let c = rig.check { checkSlot(c, d) } else if let f = rig.fixture(rig.selected) { settings(f, d, clash).id("\(rig.name)#\(f.id)") }   // [rig] new fields per light: what was typed goes to the light it was typed for
        }
        .padding(.horizontal, Tokens.s3).padding(.vertical, Tokens.s2)
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .frame(height: Self.slotHeight, alignment: .topLeading)
        .clipped()
        .uiAnchor("light.rig.slot")
        Hairline(color: Tokens.lineSoft)
        if !clash.isEmpty {
            HStack(spacing: Tokens.s2) {
                Text(L("rig.clash", en: "{n} lights have DMX addresses that clash", ["n": clash.count])).font(Typo.small).foregroundStyle(Tokens.danger).lineLimit(1)
                Spacer(minLength: Tokens.s2)
                Button(L("rig.clash.fix", en: "Give free addresses")) { rig.fixAddresses() }
                    .buttonStyle(FlatButtonStyle(.outline, compact: true)).fixedSize()
                    .help(L("rig.clash.help", en: "Moves only the clashing lights to free addresses. Set the new address on each light too."))
            }
            .padding(.horizontal, Tokens.s3).frame(height: 32)
        }
        HStack {
            Text(L("rig.col.light", en: "Light")).labelStyle(9.5, color: Tokens.faint)
            Spacer()
            Text(L("rig.col.dmx", en: "DMX · Address")).labelStyle(9.5, color: Tokens.faint)
        }
        .padding(.horizontal, Tokens.s3).frame(height: 24)
        ScrollViewReader { sv in
            ScrollView {
                LazyVStack(spacing: 0) { ForEach(at(4) ? d.fixtures : []) { f in row(f, clash: clash[f.id] != nil).id(f.id) } }
            }
            .onChange(of: rig.selected) { _, id in if let id { sv.scrollTo(id) } }
        }
    }

    private func row(_ f: Lighting.VenueFixture, clash: Bool) -> some View {
        Button { rig.selected = f.id; if let i = rig.check?.order.firstIndex(of: f.id) { rig.goto(i) } } label: {
            HStack(spacing: Tokens.s2) {
                Text(LightRigNames.short(f)).font(Typo.small).foregroundStyle(rig.selected == f.id ? Tokens.hi : Tokens.text).lineLimit(1)
                Spacer(minLength: Tokens.s2)
                if let ok = rig.check?.results[f.id] {
                    Image(systemName: ok ? "checkmark" : "xmark").font(.system(size: 10, weight: .semibold)).foregroundStyle(ok ? Tokens.green : Tokens.danger)
                }
                Text(LightRigNames.dmx(f)).font(Typo.mono(10.5)).foregroundStyle(clash ? Tokens.danger : Tokens.muted).fixedSize()
            }
            .padding(.horizontal, Tokens.s3).frame(height: Tokens.rowHeight)
            .background(rig.selected == f.id ? Tokens.selection : .clear)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .contextMenu {
            Button(L("rig.row.check", en: "Light this one up")) { rig.startCheck(from: f.id) }
            Button(L("rig.row.remove", en: "Remove from rig")) { rig.edit(L("rig.undo.remove", en: "Remove Light"), [.removeFixture(f.id)]) }
        }
    }

    // MARK: one light

    private func settings(_ f: Lighting.VenueFixture, _ d: Lighting.VenueDoc, _ clash: [UInt32: UInt32?]) -> some View {
        let on = rig.name
        // A field closing late (another rig chosen, the light removed) never edits something else.
        let here = { rig.name == on && rig.fixture(f.id) != nil }
        return VStack(alignment: .leading, spacing: Tokens.s2) {
            HStack(spacing: Tokens.s2) {
                LightRigField(value: LightRigNames.short(f), width: nil, label: L("rig.f.name", en: "Name")) { n in
                    guard here() else { return }
                    rig.edit(L("rig.undo.name", en: "Rename Light"), [.renameFixture(f.id, n)])
                }
                Spacer(minLength: 0)
                Button { rig.edit(L("rig.undo.remove", en: "Remove Light"), [.removeFixture(f.id)]) } label: { Image(systemName: "trash").font(.system(size: 11)) }
                    .buttonStyle(.plain).foregroundStyle(Tokens.muted).help(L("rig.row.remove", en: "Remove from rig"))
            }
            HStack(spacing: Tokens.s2) {
                Text("DMX").labelStyle(9.5)
                LightRigField(value: "\(f.universe + 1)", width: 24, label: L("rig.f.universe", en: "DMX universe")) { if here() { rig.patch(f, universe: Int($0).map { $0 - 1 }) } }
                Text(L("rig.f.addr", en: "Address")).labelStyle(9.5)
                LightRigField(value: "\(f.address)", width: 34, label: L("rig.f.addr", en: "Address")) { if here() { rig.patch(f, address: Int($0)) } }
                Text(clashText(f, d, clash)).font(Typo.small).foregroundStyle(clash[f.id] != nil ? Tokens.danger : Tokens.faint).lineLimit(1)
            }
            HStack(spacing: Tokens.s2) {
                Text(L("rig.f.aim", en: "Aim")).labelStyle(9.5).frame(width: 26, alignment: .leading)
                Segmented(selection: Binding(get: { LightAim.of(f.aim) }, set: { if let a = $0 { rig.aim(f, a) } }),
                          options: LightAim.allCases.map { (Optional($0), $0.title) }, compact: true)
                    .fixedSize()
            }
            HStack(spacing: Tokens.s2) {
                Text(L("rig.f.on", en: "On")).labelStyle(9.5).frame(width: 26, alignment: .leading)
                Segmented(selection: Binding(get: { truss(f) }, set: { rig.hang(f, truss: $0) }),
                          options: [(false, L("rig.f.floor", en: "Floor")), (true, L("rig.f.truss", en: "Truss"))], compact: true)
                    .fixedSize()
                modeMenu(f)
            }
        }
        .id(f.id)
    }

    private func truss(_ f: Lighting.VenueFixture) -> Bool { f.mount == "truss" || (f.mount == nil && (f.position?.dropFirst().first ?? 0) > 2) }

    private func clashText(_ f: Lighting.VenueFixture, _ d: Lighting.VenueDoc, _ clash: [UInt32: UInt32?]) -> String {
        guard let c = clash[f.id] else { return L("rig.f.to", en: "to {n}", ["n": LightRigFile.range(f).upperBound]) }
        guard let other = c.flatMap({ id in d.fixtures.first { $0.id == id } }) else { return L("rig.f.outside", en: "runs past 512") }
        return L("rig.f.shares", en: "shared with {n}", ["n": LightRigNames.short(other)])
    }

    @ViewBuilder private func modeMenu(_ f: Lighting.VenueFixture) -> some View {
        let modes = rig.profiles.first { $0.id == (f.profile_id ?? "venue:\(f.profile ?? "")") }?.modes.map(\.name) ?? []
        if modes.count > 1 {
            Menu {
                ForEach(modes, id: \.self) { n in
                    Button { rig.edit(L("rig.undo.mode", en: "Change Mode"), [.setMode(f.id, n)]) } label: { if n == f.mode { Label(n, systemImage: "checkmark") } else { Text(n) } }
                }
            } label: { Text(f.mode ?? "").font(Typo.small).foregroundStyle(Tokens.sign).lineLimit(1) }
                .menuStyle(.button).buttonStyle(.plain)
                .help(L("rig.f.mode.help", en: "The light's DMX mode: the same as in the light's own menu"))
        } else {
            Text("\(LightRigFile.footprint(f)) ch").font(Typo.small).foregroundStyle(Tokens.faint)
        }
    }

    // MARK: light check

    @ViewBuilder private func checkSlot(_ c: LightRigCheck, _ d: Lighting.VenueDoc) -> some View {
        if let f = rig.fixture(c.current) {
            VStack(alignment: .leading, spacing: Tokens.s2) {
                HStack(spacing: Tokens.s2) {
                    Text(L("rig.c.n", en: "Light {i} of {n}", ["i": c.index + 1, "n": c.order.count])).labelStyle(9.5).fixedSize()
                    Text(LightRigNames.short(f)).font(Typo.small).foregroundStyle(Tokens.hi).lineLimit(1)
                    Spacer(minLength: 0)
                    Text(LightRigNames.dmx(f)).font(Typo.mono(10.5)).foregroundStyle(Tokens.muted).fixedSize()
                }
                Segmented(selection: Binding(get: { c.colour }, set: { rig.colour($0) }),
                          options: [(.white, L("rig.c.white", en: "White")), (.red, L("rig.c.red", en: "Red")), (.green, L("rig.c.green", en: "Green")), (.blue, L("rig.c.blue", en: "Blue"))], compact: true)
                    .fixedSize()
                    .help(L("rig.c.colour.help", en: "Wrong colors mean the light is in another DMX mode than the rig says"))
                HStack(spacing: Tokens.s2) {
                    Button(L("rig.c.yes", en: "It works")) { rig.answer(true) }.buttonStyle(FlatButtonStyle(.primary, compact: true)).keyboardShortcut(.return, modifiers: [])
                    Button(L("rig.c.no", en: "Not lit")) { rig.answer(false) }.buttonStyle(FlatButtonStyle(.outline, compact: true))
                    Menu {
                        Text(L("rig.c.swap.head", en: "Which light came on? The two swap addresses in the rig."))
                        ForEach(c.order.filter { $0 != f.id }, id: \.self) { id in
                            if let o = rig.fixture(id) { Button("\(LightRigNames.short(o)) · \(LightRigNames.dmx(o))") { rig.swapCurrent(with: id) } }
                        }
                    } label: { Text(L("rig.c.other", en: "Another lit")) }
                        .menuStyle(.button).buttonStyle(FlatButtonStyle(.outline, compact: true)).menuIndicator(.hidden).fixedSize()
                        .help(L("rig.c.other.h", en: "A different light came on: say which, and the two swap addresses"))
                    Spacer(minLength: 0)
                    Button { rig.goto(c.index - 1) } label: { Image(systemName: "chevron.left").font(.system(size: 11)) }
                        .buttonStyle(.plain).foregroundStyle(Tokens.muted).disabled(c.index == 0).help(L("rig.c.back", en: "Back to the light before"))
                }
                checkNote(c)
            }
        } else {
            let bad = c.order.filter { c.results[$0] == false }
            VStack(alignment: .leading, spacing: Tokens.s2) {
                Text(bad.isEmpty ? L("rig.c.done", en: "Check finished: {n} lights confirmed", ["n": c.results.count])
                                 : L("rig.c.bad", en: "{n} not lit: {l}", ["n": bad.count, "l": bad.compactMap { rig.fixture($0).map(LightRigNames.short) }.joined(separator: ", ")]))
                    .font(Typo.small).foregroundStyle(bad.isEmpty ? Tokens.green : Tokens.danger).lineLimit(2)
                if !bad.isEmpty {
                    Text(L("rig.c.bad.help", en: "Look at power and the DMX cable first, then the address and mode in the light's own menu."))
                        .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                }
                HStack(spacing: Tokens.s2) {
                    Button(L("rig.c.finish", en: "Done")) { rig.stopCheck() }.buttonStyle(FlatButtonStyle(.primary, compact: true)).keyboardShortcut(.return, modifiers: [])
                    if let b = bad.first, let i = c.order.firstIndex(of: b) {
                        Button(L("rig.c.again", en: "Try those again")) { rig.goto(i) }.buttonStyle(FlatButtonStyle(.outline, compact: true))
                    }
                }
            }
        }
    }

    @ViewBuilder private func checkNote(_ c: LightRigCheck) -> some View {
        if let w = rig.checkWarning {
            Text(w).font(Typo.small).foregroundStyle(Tokens.danger).lineLimit(2)
        } else {
            Text(m.output == .none ? L("rig.c.stage", en: "Stage preview only: choose an Output in Rig & Setup to light the real one.")
                 : c.darkens ? L("rig.c.out", en: "Sending to {o}. The other lights are dark until you stop.", ["o": LightNames.output(m.output)])
                 : L("rig.c.show", en: "A deck is playing: the show keeps running around this light."))
                .font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(2)
        }
    }

    // MARK: add

    private var addRow: some View {
        HStack(spacing: Tokens.s2) {
            Menu {
                ForEach(rig.profiles) { p in
                    Button(p.origin == "builtin" ? p.name : "\(p.name) (\(p.maker))") { adding = p; addMode = p.modes.last?.name ?? "" }
                }
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: "plus").font(.system(size: 10, weight: .semibold))
                    Text(adding?.name ?? L("rig.add", en: "Add lights")).font(Typo.small).lineLimit(1)
                }
                .foregroundStyle(Tokens.sign).contentShape(Rectangle())
            }
            .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
            Spacer(minLength: 0)
            if let p = adding {
                if p.modes.count > 1 {
                    Menu { ForEach(p.modes, id: \.name) { md in Button(md.name) { addMode = md.name } } } label: {
                        Text(addMode).font(Typo.small).foregroundStyle(Tokens.sign).lineLimit(1)
                    }
                    .menuStyle(.button).buttonStyle(.plain)
                    .help(L("rig.f.mode.help", en: "The light's DMX mode: the same as in the light's own menu"))
                }
                Stepper(value: $addCount, in: 1...32) { Text("× \(addCount)").font(Typo.mono(10.5)).foregroundStyle(Tokens.text) }.controlSize(.small).fixedSize()
                Button(L("rig.add.go", en: "Add")) { rig.add(p, mode: addMode, count: addCount); adding = nil }
                    .buttonStyle(FlatButtonStyle(.primary, compact: true)).fixedSize()
            }
        }
        .padding(.horizontal, Tokens.s3).frame(height: 36)
        .uiAnchor("light.rig.add")
    }
}

enum LightRigNames {
    /// The part of an imported name that tells lights apart.
    static func short(_ f: Lighting.VenueFixture) -> String {
        guard f.kind == "wedge", let k = f.name.components(separatedBy: " - ").last, Int(k) != nil else { return f.name }
        return "Wedge \(k)"
    }
    /// "2 · 21–30": DMX universe (counted from 1) and the addresses it takes.
    static func dmx(_ f: Lighting.VenueFixture) -> String {
        let r = LightRigFile.range(f)
        return "\(f.universe + 1) · \(r.lowerBound)" + (r.count > 1 ? "–\(r.upperBound)" : "")
    }
}

/// A flat text field that applies on Return or when it loses focus, and shows the saved value again otherwise.
private struct LightRigField: View {
    var value: String
    var width: CGFloat?
    var label: String
    var apply: (String) -> Void
    @State private var text = ""
    @State private var loaded = false
    /// Return applies and then the field loses focus: the same text is sent once.
    @State private var sent: String?
    @FocusState private var focus: Bool
    var body: some View {
        TextField(label, text: $text)
            .textFieldStyle(.plain).font(Typo.small).focused($focus)
            .frame(width: width)
            .padding(.vertical, 2)
            .overlay(alignment: .bottom) { Rectangle().fill(focus ? Tokens.sign : Tokens.line).frame(height: 1) }
            .accessibilityLabel(label)
            .onAppear { text = value; loaded = true }
            .onChange(of: value) { _, v in text = v; sent = nil }
            .onSubmit(commit)
            .onExitCommand { text = value; focus = false }
            .onChange(of: focus) { _, on in if !on { commit() } }
            .onDisappear { if loaded { commit() } }   // another light was clicked while typing
    }
    private func commit() {
        let t = text.trimmingCharacters(in: .whitespaces)
        if t.isEmpty || t == value { text = value } else if t != sent { sent = t; apply(t) }
        if width != nil, Int(t) == nil { text = value }
    }
}

/// The rig from above, crowd at the bottom: click a light to pick it, drag it to move it (saved on release, one undo).
struct LightRigPlan: View {
    var doc: Lighting.VenueDoc
    var selected: UInt32?
    var results: [UInt32: Bool]
    var pick: (UInt32) -> Void
    var drop: (UInt32, Float, Float) -> Void
    @State private var drag: (id: UInt32, x: Float, z: Float)?

    /// Metres shown: x −7…7, z −3.2 (back wall) … 5 (crowd).
    static let xs: ClosedRange<Float> = -7...7, zs: ClosedRange<Float> = -3.2...5
    static func point(x: Float, z: Float, in s: CGSize) -> CGPoint {
        CGPoint(x: CGFloat((x - xs.lowerBound) / (xs.upperBound - xs.lowerBound)) * s.width, y: CGFloat((z - zs.lowerBound) / (zs.upperBound - zs.lowerBound)) * s.height)
    }
    /// A point back to metres, kept inside the plan, on a 0.25 m grid.
    static func metres(_ p: CGPoint, in s: CGSize) -> (Float, Float) {
        func snap(_ v: Float, _ r: ClosedRange<Float>) -> Float { (min(max(v, r.lowerBound + 0.2), r.upperBound - 0.2) * 4).rounded() / 4 }
        return (snap(Float(p.x / max(1, s.width)) * (xs.upperBound - xs.lowerBound) + xs.lowerBound, xs),
                snap(Float(p.y / max(1, s.height)) * (zs.upperBound - zs.lowerBound) + zs.lowerBound, zs))
    }
    static func hit(_ p: CGPoint, _ d: Lighting.VenueDoc, in s: CGSize) -> UInt32? {
        d.fixtures.map { f -> (UInt32, CGFloat) in
            let q = point(x: f.position?.first ?? 0, z: f.position?.last ?? 0, in: s)
            return (f.id, hypot(q.x - p.x, q.y - p.y))
        }.min { $0.1 < $1.1 }.flatMap { $0.1 < 14 ? $0.0 : nil }
    }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        GeometryReader { geo in
            let s = geo.size
            Canvas { g, _ in
                let booth = CGRect(origin: Self.point(x: -1.3, z: -1.5, in: s), size: CGSize(width: s.width * 2.6 / 14, height: s.height * 0.85 / 8.2))
                g.stroke(Path(booth), with: .color(Tokens.line))
                g.draw(Text(L("rig.plan.dj", en: "DJ")).font(Typo.small).foregroundStyle(Tokens.faint), at: CGPoint(x: booth.midX, y: booth.midY))
                g.draw(Text(L("rig.plan.crowd", en: "Crowd")).font(Typo.small).foregroundStyle(Tokens.faint), at: CGPoint(x: s.width / 2, y: s.height - 10))
                g.draw(Text(L("rig.plan.hint", en: "Drag a light to move it")).font(Typo.small).foregroundStyle(Tokens.faint), at: CGPoint(x: Tokens.s3, y: 12), anchor: .leading)
                for f in doc.fixtures {
                    let d = drag?.id == f.id ? drag : nil
                    let c = Self.point(x: d?.x ?? f.position?.first ?? 0, z: d?.z ?? f.position?.last ?? 0, in: s)
                    let r = f.kind == "bar" ? CGRect(x: c.x - 9, y: c.y - 3, width: 18, height: 6) : CGRect(x: c.x - 6, y: c.y - 6, width: 12, height: 12)
                    let p = f.kind == "bar" ? Path(r) : Path(ellipseIn: r)
                    let tint = results[f.id].map { $0 ? Tokens.green : Tokens.danger } ?? Tokens.cyan
                    if f.id == selected { g.fill(p, with: .color(Tokens.hi)); g.stroke(Path(ellipseIn: r.insetBy(dx: -4, dy: f.kind == "bar" ? -10 : -4)), with: .color(Tokens.sign), lineWidth: 1.5) }
                    else { g.fill(p, with: .color(tint.opacity(0.35))); g.stroke(p, with: .color(tint)) }
                }
            }
            .contentShape(Rectangle())
            .gesture(DragGesture(minimumDistance: 0)
                .onChanged { g in
                    if drag == nil {
                        guard let id = Self.hit(g.startLocation, doc, in: s) else { return }
                        if id != selected { pick(id) }
                        guard hypot(g.translation.width, g.translation.height) > 3 else { return }
                        drag = (id, 0, 0)
                    }
                    guard let d = drag else { return }
                    let (x, z) = Self.metres(g.location, in: s)
                    drag = (d.id, x, z)
                }
                .onEnded { _ in if let d = drag { drop(d.id, d.x, d.z) }; drag = nil })
        }
        .accessibilityLabel(L("rig.plan", en: "Floor plan of the lights"))
    }
}
