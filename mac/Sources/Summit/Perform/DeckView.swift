import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// Deck letter colour.
func performDeckColor(_ d: Int) -> Color { Color(hex: PerformColors.deck[d]) }
func performDeckLetter(_ d: Int) -> String { ["A", "B", "C", "D"][min(max(d, 0), 3)] }

/// A flat deck button: outline, tinted fill when lit. Disabled ones stay hoverable and say why when clicked.
struct PerformDeckButton: View {
    var title: String = ""
    var icon: String?
    var lit = false
    var color: Color = Tokens.sign
    var reason: String?
    var help: String
    var width: CGFloat?
    var height: CGFloat = 26
    var onRefuse: (String) -> Void = { _ in }
    let action: () -> Void
    @State private var hover = false

    var body: some View {
        let enabled = reason == nil
        HStack(spacing: 4) {
            if let icon { Image(systemName: icon).font(.system(size: 11, weight: .semibold)) }
            if !title.isEmpty { Text(title).font(Typo.label(10)).tracking(1).lineLimit(1).fixedSize() }
        }
        .foregroundStyle(lit ? Tokens.hi : hover && enabled ? Tokens.hi : Tokens.tube)
        .padding(.horizontal, 7)
        .frame(width: width, height: height)
        .frame(minWidth: 28)
        .background(RoundedRectangle(cornerRadius: Tokens.radius).fill(lit ? color.opacity(0.32) : hover && enabled ? Tokens.tint(0.07) : .clear))
        .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(lit ? color : Tokens.tube.opacity(hover && enabled ? 0.55 : 0.28), lineWidth: 1))
        .shadow(color: lit ? color.opacity(0.55) : .clear, radius: lit ? 5 : 0)
        .opacity(enabled ? 1 : 0.38)
        .contentShape(Rectangle())
        .onHover { hover = $0 }
        .onTapGesture { if let reason { onRefuse(reason) } else { action() } }
        .help(reason.map { "\(help)\n\($0)" } ?? help)
        .accessibilityElement()
        .accessibilityLabel(title.isEmpty ? help : title)
        .accessibilityAddTraits(.isButton)
        .accessibilityAction { if reason == nil { action() } }
    }
}

/// PerformShake when `trigger` changes (a refused action).
struct PerformShake: GeometryEffect {
    var amount: CGFloat = 6
    var animatableData: CGFloat
    func effectValue(size: CGSize) -> ProjectionTransform {
        ProjectionTransform(CGAffineTransform(translationX: amount * sin(animatableData * .pi * 4), y: 0))
    }
}

struct PerformDeckPanel: View {
    let d: Int
    let model: PerformModel
    let compact: Bool
    /// [xdjaz] false in a short 4-deck window: drop the SLIP/Q/MASTER/MEM row.
    var features = true
    @Environment(LibraryStore.self) private var library
    @AppStorage("perform.more") private var more = true
    @State private var targeted = false
    @State private var overflowOpen = false   // [fourdeck] stems / slip / quantize / memory in 4-deck mode
    /// [fourdeck] 4 decks on screen: every deck keeps transport, sync, master, 8 hot cues, loops and beat jump;
    /// stems, slip, quantize and memory cues move into the ⋯ popover.
    private var four: Bool { model.deckCount == 4 }

    private var deck: PerformDeckUI { model.decks[d] }
    private var track: Track? { model.trackIDs[d].flatMap { library.track(id: $0) } }
    private var loading: Bool { model.loadingIDs[d] != nil || deck.status == .loading }
    private var emptyReason: String? {
        if !model.audioOn { return PerfS.audioOffHint }
        if loading { return PerfS.stillLoading }
        if deck.status == .error { return PerfS.didntLoad }
        return deck.loaded ? nil : PerfS.loadFirst
    }

    var body: some View {
        HStack(spacing: Tokens.s3) {
            if d % 2 == 0 { pitchColumn }
            VStack(alignment: .leading, spacing: four ? 4 : 7) {
                header
                PerformWaveLane(kind: .overview, deck: d, model: model, help: PerfS.overviewHelp)
                    .frame(height: four ? 22 : compact ? 30 : 38)
                timeRow
                transport
                if four {   // [fourdeck]
                    compactPads
                    loopJumpRow
                } else {
                    if features && !compact { featureRow }   // [xdjaz] slip / Q / master / memory cues
                    if more && !compact {
                        pads
                        loops
                        PerformStemPads(d: d, model: model, emptyReason: emptyReason)   // Stems (PerformStems.swift)
                    }
                }
                Spacer(minLength: 0)
            }
            if d % 2 == 1 { pitchColumn }
        }
        .padding(.horizontal, compact ? Tokens.s2 : Tokens.s3)
        .padding(.vertical, compact ? 6 : Tokens.s2)
        .frame(minWidth: 0, maxWidth: .infinity)
        .background(targeted || (model.demoDrag && d == 0) ? performDeckColor(d).opacity(0.10) : .clear)
        .overlay(alignment: .top) {
            if targeted || (model.demoDrag && d == 0) {
                Rectangle().fill(performDeckColor(d)).frame(height: 2).shadow(color: performDeckColor(d), radius: 6)
            }
        }
        .modifier(PerformShake(animatableData: CGFloat(model.shake[d])))
        .animation(.linear(duration: 0.35), value: model.shake[d])
        .onDrop(of: [TrackDrag.utType], isTargeted: $targeted) { providers in
            TrackDrag.ids(from: providers) { ids in if let id = ids.first { model.load(id, deck: d) } }
        }
        .uiAnchor("perf.deck.\(d)")
    }

    // MARK: header

    private var header: some View {
        HStack(spacing: Tokens.s2) {
            Text(performDeckLetter(d)).font(Typo.display(15)).foregroundStyle(performDeckColor(d))
                .shadow(color: performDeckColor(d).opacity(0.7), radius: 6)
                .frame(width: 18)
            if !compact {
                Art(id: model.trackIDs[d], size: 38)
                    .frame(width: 38, height: 38)
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(titleText).font(Typo.body(13, .semibold)).foregroundStyle(deck.loaded ? Tokens.hi : Tokens.muted)
                    .lineLimit(1)
                Text(subtitleText).font(Typo.body(11.5)).foregroundStyle(Tokens.muted).lineLimit(1)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
            .onDrag { TrackDrag.provider(ids: model.trackIDs[d].map { [$0] } ?? []) }
            .help(model.trackIDs[d] == nil ? PerfS.emptyDeckHint : PerfS.dragDeckHelp)
            .contextMenu {   // [xdjaz] instant doubles
                ForEach((0..<model.deckCount).filter { $0 != d && model.decks[$0].loaded }, id: \.self) { o in
                    Button(PerfS.doubleFrom(o)) { model.instantDouble(d, from: o) }
                }
            }
            VStack(alignment: .trailing, spacing: 1) {
                Text(deck.effectiveBPM.map { String(format: "%.1f", $0) } ?? "—")
                    .font(Typo.mono(compact ? 14 : 17)).foregroundStyle(deck.synced ? Tokens.green : Tokens.hi)
                    .help(PerfS.bpmHelp)
                if isMasterShown {   // [fourdeck] which deck leads, on every layout
                    Text(PerfS.masterTitle).font(Typo.label(8.5)).tracking(1).foregroundStyle(Tokens.green)
                        .help(PerfS.masterBadgeHelp)
                } else {
                    Text(deck.bpm.map { PerfS.orig(String(format: "%.1f", $0)) } ?? PerfS.noBPM)
                        .font(Typo.mono(9.5)).foregroundStyle(Tokens.faint)
                }
            }
            .fixedSize()
            keyView
            LightDeckStrip(deck: d, trackID: model.trackIDs[d], compact: compact)   // Lighting: show state + live strip
            if !four, let id = model.trackIDs[d] {   // Grid editor agent: edit grid & cues ([fourdeck] in ⋯ with 4 decks)
                IconButton("slider.horizontal.below.rectangle", size: 11, help: GES.deckHelp) { GridEditorWindows.shared.open(uid: id) }
            }
            if model.trackIDs[d] != nil {
                IconButton("eject", size: 11, help: PerfS.ejectHelp) { model.eject(d) }
            }
        }
    }

    /// [fourdeck] The tempo master, shown once another deck is loaded (alone it's trivially the master).
    private var isMasterShown: Bool {
        deck.master && deck.loaded && (0..<PerformModel.maxDecks).contains { $0 != d && model.decks[$0].loaded }
    }

    private var titleText: String {
        if let t = track { return t.title.isEmpty ? PerfS.untitled : t.title }
        if let id = model.loadingIDs[d], let t = library.track(id: id) { return t.title }
        return PerfS.emptyDeck
    }
    private var subtitleText: String {
        if loading { return PerfS.loading }
        if let e = model.deckErrors[d] { return PerfS.wouldntPlay(e) }
        if let t = track { return t.artist }
        return PerfS.emptyDeckHint
    }

    private var keyView: some View {
        let k = model.key(of: d)
        return VStack(alignment: .trailing, spacing: 1) {
            Text(k.key ?? "—").font(Typo.mono(13)).foregroundStyle(Tokens.tube)
            if let s = k.shifted {
                Text("→ \(s)").font(Typo.mono(9.5)).foregroundStyle(Tokens.cyan)
                    .help(PerfS.keyShiftHelp(Int(k.semitones.rounded())))
            } else {
                Text(PerfS.keyLabel).font(Typo.label(8.5)).foregroundStyle(Tokens.faint)
            }
        }
        .frame(minWidth: 30, alignment: .trailing)
        .fixedSize()
        .help(PerfS.keyHelp)
    }

    // MARK: time + status

    private var timeRow: some View {
        HStack(spacing: Tokens.s2) {
            PerformLiveText(model: model, size: 12) { m in
                (PerformTimeText.precise(m.playhead[d]), NSTokens.text)
            }
            .frame(width: compact ? 54 : 62, height: 16)
            .help(PerfS.elapsedHelp)
            PerformLiveText(model: model, size: 12) { m in
                let deck = m.decks[d]
                let left = (deck.duration - m.playhead[d]) / max(deck.rate, 0.01)
                let warn = deck.playing && left < 30
                return ("-" + PerformTimeText.precise(deck.loaded ? left : 0), warn ? NSColor(Tokens.danger) : NSTokens.muted)
            }
            .frame(width: compact ? 58 : 66, height: 16)
            .help(PerfS.remainingHelp)
            Text(statusText).font(Typo.label(9.5)).tracking(1).foregroundStyle(deck.synced ? Tokens.green : Tokens.cyan)
                .lineLimit(1)
            Spacer(minLength: 0)
            Text(String(format: "%+.2f%%", (deck.rate - 1) * 100))
                .font(Typo.mono(11)).foregroundStyle(abs(deck.rate - 1) < 0.0001 ? Tokens.faint : Tokens.tube)
                .help(PerfS.tempoReadoutHelp)
                .fixedSize()
        }
    }

    private var statusText: String {
        if loading { return PerfS.loading }
        if let b = deck.loopBeats { return PerfS.looping(b) }
        if deck.synced { return PerfS.synced }
        return ""
    }

    // MARK: transport

    /// Wide: KEY LOCK as a word and the range picker. Narrow decks (small windows): lock icon, no picker
    /// (the ±8 under the tempo fader still cycles the range), so nothing spills onto the mixer.
    private var transport: some View {
        ViewThatFits(in: .horizontal) {
            transportRow(compact: compact)
            transportRow(compact: true)
        }
    }

    private func transportRow(compact: Bool) -> some View {
        HStack(spacing: 6) {
            cueButton
            PerformDeckButton(icon: deck.playing ? "pause.fill" : "play.fill", lit: deck.playing, color: performDeckColor(d),
                       reason: emptyReason, help: PerfS.playHelp, width: 40, onRefuse: refuse) { model.togglePlay(d) }
                .uiAnchor("perf.play.\(d)")
            PerformDeckButton(title: PerfS.syncTitle, lit: deck.synced, color: Tokens.green, reason: syncReason, help: PerfS.syncHelp,
                       onRefuse: refuse) { model.sync(d) }
                .uiAnchor("perf.sync.\(d)")
            if four || self.compact { masterButton(short: true) }   // [fourdeck] MASTER stays reachable
            PerformDeckButton(icon: "headphones", lit: deck.pfl, color: Tokens.cyan, reason: model.audioOn ? nil : PerfS.audioOffHint,
                       help: PerfS.pflHelp, onRefuse: refuse) { model.setPFL(d, !deck.pfl) }
            if compact {
                IconButton(deck.keylock ? "lock.fill" : "lock.open", size: 11, active: deck.keylock, help: PerfS.keylockHelp) {
                    if model.audioOn { model.setKeylock(d, !deck.keylock) } else { refuse(PerfS.audioOffHint) }
                }
            } else {
                PerformDeckButton(title: PerfS.keylockTitle, lit: deck.keylock, reason: model.audioOn ? nil : PerfS.audioOffHint,
                           help: PerfS.keylockHelp, onRefuse: refuse) { model.setKeylock(d, !deck.keylock) }
            }
            Spacer(minLength: 0)
            if four { overflowButton }   // [fourdeck]
            if !compact { rangePicker }
            if !self.compact {
                IconButton(more ? "chevron.up" : "chevron.down", size: 10, help: more ? PerfS.lessHelp : PerfS.moreHelp) {
                    withAnimation(Tokens.smooth) { more.toggle() }
                }
            }
        }
    }

    private func refuse(_ why: String) { model.refuse(d, why) }

    private var syncReason: String? {
        if let r = emptyReason { return r }
        if deck.bpm == nil { return PerfS.syncNoBPM }
        let others = (0..<PerformModel.maxDecks).filter { $0 != d }.map { model.decks[$0] }
        if !others.contains(where: \.loaded) { return PerfS.syncOtherEmpty }
        if !others.contains(where: { $0.loaded && $0.bpm != nil }) { return PerfS.syncOtherNoBPM }
        return nil
    }

    private var cueButton: some View {
        let reason = emptyReason
        return Text(PerfS.cueTitle)
            .font(Typo.label(10)).tracking(1)
            .foregroundStyle(deck.atCue ? Tokens.ink : Tokens.tube)
            .frame(width: 40, height: 26)
            .background(RoundedRectangle(cornerRadius: Tokens.radius).fill(deck.atCue ? Color(hex: PerformColors.cue) : .clear))
            .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(deck.atCue ? Color(hex: PerformColors.cue) : Tokens.tube.opacity(0.28)))
            .opacity(reason == nil ? 1 : 0.38)
            .contentShape(Rectangle())
            .gesture(DragGesture(minimumDistance: 0)
                .onChanged { _ in
                    guard !cueDown else { return }
                    cueDown = true
                    if let reason { refuse(reason) } else { model.cue(d, down: true) }
                }
                .onEnded { _ in
                    if cueDown, reason == nil { model.cue(d, down: false) }
                    cueDown = false
                })
            .help(PerfS.cueHelp)
            .accessibilityLabel(PerfS.cueTitle)
            .accessibilityAddTraits(.isButton)
    }
    @State private var cueDown = false

    private var rangePicker: some View {
        HStack(spacing: 5) {
        Text(PerfS.rangeTitle).font(Typo.label(9)).tracking(1.2).foregroundStyle(Tokens.faint).fixedSize()
        HStack(spacing: 0) {
            ForEach([8.0, 16.0, 50.0], id: \.self) { p in
                let on = abs(deck.pitchRange - p) < 0.5
                Text("±\(Int(p))")
                    .font(Typo.mono(9.5))
                    .foregroundStyle(on ? Tokens.hi : Tokens.muted)
                    .frame(width: 30, height: 20)
                    .background(on ? Tokens.sign.opacity(0.24) : .clear)
                    .contentShape(Rectangle())
                    .onTapGesture { if model.audioOn { model.setPitchRange(d, p) } else { refuse(PerfS.audioOffHint) } }
            }
        }
        .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(Tokens.line))
        }
        .help(PerfS.rangeHelp)
    }

    // MARK: hot cues + loops

    private var pads: some View {
        HStack(spacing: 4) {
            Text(PerfS.hotCuesTitle).font(Typo.label(9)).tracking(1.2).foregroundStyle(Tokens.faint)
                .lineLimit(2).frame(width: 38, alignment: .leading)
            ForEach(0..<8, id: \.self) { i in PerformHotCuePad(d: d, i: i, model: model, reason: emptyReason) }
        }
    }

    private var loops: some View {
        HStack(spacing: 4) {
            Text(PerfS.loopTitle).font(Typo.label(9)).tracking(1.2).foregroundStyle(Tokens.faint).frame(width: 38, alignment: .leading)
            ForEach([1.0, 2.0, 4.0, 8.0], id: \.self) { b in
                PerformDeckButton(title: "\(Int(b))", lit: deck.loopBeats == b, color: performDeckColor(d), reason: loopReason,
                           help: PerfS.loopHelp(Int(b)), height: 22, onRefuse: refuse) { model.loop(d, beats: b) }
            }
            PerformDeckButton(title: PerfS.exitTitle, lit: false, reason: deck.loopBeats == nil ? (loopReason ?? PerfS.noLoop) : nil,
                       help: PerfS.loopExitHelp, height: 22, onRefuse: refuse) { model.send(.loop(deck: d, beats: 0)) }
            Spacer(minLength: 0)
            jumpControl(height: 22)   // [fourdeck] beat jump
        }
    }

    // [xdjaz] slip, quantize, master, memory cues (the XDJ-AZ's buttons, also here)
    private var featureRow: some View {
        ViewThatFits(in: .horizontal) { featureRow(short: false); featureRow(short: true) }
    }

    /// short: MASTER as a crown icon and no memory count, for narrow decks.
    private func featureRow(short: Bool) -> some View {
        HStack(spacing: 4) {
            PerformDeckButton(title: PerfS.slipTitle, lit: deck.slip, color: Tokens.violet, reason: emptyReason,
                              help: PerfS.slipHelp, height: 22, onRefuse: refuse) { model.setSlip(d, !deck.slip) }
            PerformDeckButton(title: PerfS.quantizeTitle, lit: deck.quantize, color: Tokens.tube, reason: model.audioOn ? nil : PerfS.audioOffHint,
                              help: PerfS.quantizeHelp, height: 22, onRefuse: refuse) { model.setQuantize(d, !deck.quantize) }
            masterButton(short: short, height: 22)
            PerformGridToggle(model: model, d: d, height: 22, short: short, onRefuse: refuse)   // [sync] Static / Dynamic grid
            Spacer(minLength: 4)
            PerformDeckButton(icon: "chevron.left", lit: false, reason: emptyReason ?? (deck.memoryCues.isEmpty ? PerfS.memoryHelp : nil),
                              help: PerfS.memoryHelp, width: 24, height: 22, onRefuse: refuse) { model.callCue(d, -1) }
            PerformDeckButton(title: PerfS.memoryTitle, lit: false, color: Color(hex: PerformColors.cue), reason: emptyReason,
                              help: PerfS.memoryHelp, height: 22, onRefuse: refuse) { model.memoryCue(d) }
                .contextMenu {
                    ForEach(deck.memoryCues, id: \.self) { t in
                        Button(PerfS.deleteMemory(PerformTimeText.precise(t))) { model.deleteMemoryCue(d, at: t) }
                    }
                }
            PerformDeckButton(icon: "chevron.right", lit: false, reason: emptyReason ?? (deck.memoryCues.isEmpty ? PerfS.memoryHelp : nil),
                              help: PerfS.memoryHelp, width: 24, height: 22, onRefuse: refuse) { model.callCue(d, 1) }
            if !short && !deck.memoryCues.isEmpty {
                Text(PerfS.memoryCount(deck.memoryCues.count)).font(Typo.mono(9)).foregroundStyle(Tokens.faint).fixedSize()
            }
        }
    }

    /// MASTER: crown icon when short. Lit on the tempo master.
    private func masterButton(short: Bool, height: CGFloat = 26) -> some View {
        PerformDeckButton(title: short ? "" : PerfS.masterTitle, icon: short ? "crown" : nil, lit: deck.master, color: Tokens.green,
                          reason: emptyReason ?? (deck.bpm == nil ? PerfS.syncNoBPM : nil),
                          help: PerfS.masterDeckHelp, height: height, onRefuse: refuse) { model.makeMaster(d) }
            .uiAnchor("perf.master.\(d)")
    }

    // MARK: [fourdeck] 4-deck rows: compact pads, loops + beat jump, ⋯ overflow

    private var compactPads: some View {
        HStack(spacing: 3) {
            ForEach(0..<8, id: \.self) { i in PerformHotCuePad(d: d, i: i, model: model, reason: emptyReason, compact: true) }
        }
    }

    private var loopJumpRow: some View {
        ViewThatFits(in: .horizontal) { loopJumpRow(full: true); loopJumpRow(full: false) }
    }

    /// full: a loop glyph and EXIT; otherwise a lit loop button exits (as it always does).
    private func loopJumpRow(full: Bool) -> some View {
        HStack(spacing: 4) {
            if full {
                Image(systemName: "repeat").font(.system(size: 10, weight: .semibold)).foregroundStyle(Tokens.faint)
                    .help(PerfS.loopTitle)
            }
            ForEach([1.0, 2.0, 4.0, 8.0], id: \.self) { b in
                PerformDeckButton(title: "\(Int(b))", lit: deck.loopBeats == b, color: performDeckColor(d), reason: loopReason,
                                  help: PerfS.loopHelp(Int(b)), height: 20, onRefuse: refuse) { model.loop(d, beats: b) }
            }
            if full {
                PerformDeckButton(title: PerfS.exitTitle, lit: false, reason: deck.loopBeats == nil ? (loopReason ?? PerfS.noLoop) : nil,
                                  help: PerfS.loopExitHelp, height: 20, onRefuse: refuse) { model.send(.loop(deck: d, beats: 0)) }
            }
            Spacer(minLength: 4)
            jumpControl(height: 20)
        }
    }

    /// Beat jump: ◀◀ size ▶▶ (the size cycles on click; right-click picks).
    func jumpControl(height: CGFloat) -> some View {
        let n = PerformModel.jumpSizes.contains(model.jumpBeats[d]) ? model.jumpBeats[d] : 4
        let label = String(Int(n))
        return HStack(spacing: 2) {
            PerformDeckButton(icon: "chevron.backward.2", lit: false, reason: loopReason, help: PerfS.jumpBackHelp(label),
                              width: 26, height: height, onRefuse: refuse) { model.beatJump(d, -1) }
                .uiAnchor("perf.jump.back.\(d)")
            Text(label).font(Typo.mono(10)).foregroundStyle(Tokens.tube)
                .frame(minWidth: 20, minHeight: height)
                .contentShape(Rectangle())
                .onTapGesture { model.cycleJump(d) }
                .contextMenu {
                    ForEach(PerformModel.jumpSizes, id: \.self) { b in
                        Button(PerfS.jumpBeats(String(Int(b)))) { model.jumpBeats[d] = b }
                    }
                }
                .help(PerfS.jumpSizeHelp)
            PerformDeckButton(icon: "chevron.forward.2", lit: false, reason: loopReason, help: PerfS.jumpFwdHelp(label),
                              width: 26, height: height, onRefuse: refuse) { model.beatJump(d, 1) }
                .uiAnchor("perf.jump.fwd.\(d)")
        }
    }

    private var overflowButton: some View {
        IconButton("ellipsis", size: 11, active: overflowOpen || PerformStemsModel.shared.deck[d].active, help: PerfS.moreDeckHelp) {
            overflowOpen.toggle()
        }
        .uiAnchor("perf.more.\(d)")
        .popover(isPresented: $overflowOpen, arrowEdge: .bottom) {
            VStack(alignment: .leading, spacing: 8) {
                featureRow(short: false)
                PerformStemPads(d: d, model: model, emptyReason: emptyReason)
                if let id = model.trackIDs[d] {
                    FlatButton(GES.deckHelp, icon: "slider.horizontal.below.rectangle", kind: .ghost, compact: true) {
                        overflowOpen = false
                        GridEditorWindows.shared.open(uid: id)
                    }
                }
            }
            .padding(12)
            .frame(width: 400)
            .environment(library)
        }
    }

    private var loopReason: String? { emptyReason ?? (deck.bpm == nil ? PerfS.loopNoBPM : nil) }

    // MARK: tempo fader

    private var pitchColumn: some View {
        VStack(spacing: 4) {
            Text(PerfS.tempoTitle).font(Typo.label(8)).tracking(0.4).foregroundStyle(Tokens.faint).fixedSize()
            Fader(value: Binding(get: { -deck.pitch }, set: { model.setPitch(d, -$0) }), range: -1...1, defaultValue: 0,
                  length: compact ? 84 : 150, color: performDeckColor(d), help: PerfS.tempoHelp(Int(deck.pitchRange)))
            Text(String(format: "%+.1f", (deck.rate - 1) * 100)).font(Typo.mono(9)).foregroundStyle(Tokens.muted)
            if compact {
                Text("±\(Int(deck.pitchRange))").font(Typo.mono(9)).foregroundStyle(Tokens.tube)
                    .padding(.horizontal, 3).overlay(RoundedRectangle(cornerRadius: 2).strokeBorder(Tokens.line))
                    .contentShape(Rectangle())
                    .onTapGesture {
                        let next: Double = deck.pitchRange < 12 ? 16 : deck.pitchRange < 30 ? 50 : 8
                        if model.audioOn { model.setPitchRange(d, next) } else { refuse(PerfS.audioOffHint) }
                    }
                    .help(PerfS.rangeHelp)
            }
        }
        .frame(width: compact ? 34 : 42)
        .opacity(model.audioOn ? 1 : 0.4)
    }
}

struct PerformHotCuePad: View {
    let d: Int
    let i: Int
    let model: PerformModel
    let reason: String?
    /// [fourdeck] 4-deck rows: shorter, and the time only when it fits.
    var compact = false
    @State private var hover = false

    var body: some View {
        let at = model.decks[d].hotcues[i]
        let c = Color(hex: PerformColors.pads[i])
        let number = Text("\(i + 1)").font(Typo.label(10)).foregroundStyle(at != nil ? Tokens.ink : c)
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 3) {
                number
                Text(at.map(PerformTimeText.short) ?? "—").font(Typo.mono(9)).foregroundStyle(at != nil ? Tokens.ink.opacity(0.8) : Tokens.faint)
                    .lineLimit(1).fixedSize()
            }
            number
        }
        .frame(maxWidth: .infinity, minHeight: compact ? 20 : 24)
        .background(RoundedRectangle(cornerRadius: Tokens.radius).fill(at != nil ? c.opacity(hover ? 1 : 0.85) : hover ? c.opacity(0.12) : .clear))
        .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(c.opacity(at != nil ? 1 : 0.45)))
        .overlay(alignment: .topTrailing) {
            if hover, at != nil {
                Image(systemName: "xmark").font(.system(size: 7, weight: .bold)).foregroundStyle(Tokens.ink)
                    .padding(3).contentShape(Rectangle())
                    .onTapGesture { model.clearHotcue(d, i) }
                    .help(PerfS.clearPadHelp)
            }
        }
        .opacity(reason == nil ? 1 : 0.38)
        .contentShape(Rectangle())
        .onHover { hover = $0 }
        .onTapGesture {
            if let reason { model.refuse(d, reason); return }
            let mods = NSEvent.modifierFlags
            if at != nil && (mods.contains(.shift) || mods.contains(.option)) { model.clearHotcue(d, i) } else { model.hotcue(d, i) }
        }
        .contextMenu {
            if at != nil { Button(PerfS.clearPad(i + 1)) { model.clearHotcue(d, i) } }
        }
        .uiAnchor("perf.pad.\(d).\(i)")
        .help(at.map { PerfS.padSetHelp(i + 1, PerformTimeText.precise($0)) } ?? PerfS.padEmptyHelp(i + 1))
        .accessibilityLabel(PerfS.padA11y(i + 1))
        .accessibilityAddTraits(.isButton)
    }
}

// [sync] Static / Dynamic grid toggle (Perform decks and Lighting's compact decks). Lit = dynamic;
// violet while the playhead is in a low-confidence span of the dynamic grid.
struct PerformGridToggle: View {
    let model: PerformModel
    let d: Int
    var height: CGFloat = 26
    /// Narrow decks: an icon (a steady line = static, a wavy line = dynamic) instead of the word.
    var short = false
    var onRefuse: (String) -> Void = { _ in }

    var body: some View {
        let deck = model.decks[d]
        let dynamic = deck.gridDynamic && deck.hasDynamicGrid
        let reason: String? = !deck.loaded ? nil : (deck.hasDynamicGrid || deck.gridDynamic ? nil : PerfS.gridNoDynamic)
        PerformDeckButton(title: short ? "" : (dynamic ? PerfS.gridDynamic : PerfS.gridStatic),
                          icon: short ? (dynamic ? "waveform.path" : "minus") : nil, lit: dynamic,
                          color: dynamic && deck.gridUnsure ? Tokens.violet : Tokens.cyan,
                          reason: deck.loaded ? reason : L("light.deck.loadFirst", en: "Load a track first", ja: "先に曲をロードしてください"),
                          help: PerfS.gridHelp + (dynamic && deck.gridUnsure ? "\n" + PerfS.gridUnsureHelp : ""),
                          height: height, onRefuse: onRefuse) {
            model.setSyncGrid(d, dynamic: !deck.gridDynamic)
        }
        .uiAnchor("perf.grid.\(d)")
    }
}
