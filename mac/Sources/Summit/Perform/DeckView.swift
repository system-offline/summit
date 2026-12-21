import PerformEngine
import SummitKit
import SummitUI
import SwiftUI

/// Deck letter colour.
/// [perfui] Any deck index is safe (decks past the palette reuse it; letters run A, B, C, … for as many decks as exist).
func performDeckColor(_ d: Int) -> Color { Color(hex: PerformColors.deck[max(d, 0) % PerformColors.deck.count]) }
func performDeckLetter(_ d: Int) -> String { String(UnicodeScalar(UInt8(65 + min(max(d, 0), 25)))) }

// PerformDeckButton, PerformHotCuePad, PerformCueKey, PerformRangePicker: DeckControls/ (Rail style).

/// PerformShake when `trigger` changes (a refused action).
struct PerformShake: GeometryEffect {
    var amount: CGFloat = 6
    var animatableData: CGFloat
    func effectValue(size: CGSize) -> ProjectionTransform {
        ProjectionTransform(CGAffineTransform(translationX: amount * sin(animatableData * .pi * 4), y: 0))
    }
}

/// [perfui] Equatable on its inputs: PerformScreen's body re-runs (an @AppStorage notification, a route switch) must not
/// re-evaluate every deck panel; the panel's own state, environment and observed model reads still update it.
struct PerformDeckPanel: View, Equatable {
    nonisolated static func == (a: Self, b: Self) -> Bool {
        a.d == b.d && a.model === b.model && a.compact == b.compact && a.features == b.features
    }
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
        let _ = BodyProbe.hit(#fileID, #line)
        let _ = { if PerfDebug.on { Self._printChanges() } }()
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
                    loopJumpRow.uiAnchor("perfrow.loops.\(d)")
                } else {
                    if features && !compact { featureRow }   // [xdjaz] slip / Q / master / memory cues
                    if more && !compact {
                        pads
                        CachedFit(key: "loops|\(jumpKey)", count: 2) { i in   // [deckstyle] narrow decks
                            if i == 0 { loops } else { loopJumpRow(full: false) }
                        }
                            .uiAnchor("perfrow.loops.\(d)")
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

    /// [fourdeck] The title keeps at least 110 pt: art, the light strip and the grid-editor icon go first, in that
    /// order, as the deck narrows (grid & cues stay in the title's right-click menu).
    /// [perfui] CachedFit, not ViewThatFits: re-measured only when something that changes the header's ideal width
    /// changes (`headerKey`), not on every layout pass (the deck switch re-measured 4 levels × every enclosing stack).
    private var header: some View {
        CachedFit(key: headerKey, count: 4) { level in header(level: level) }
    }

    /// Everything the header's ideal width depends on. The title's ideal is fixed (110 / 60 pt), so its text isn't here.
    private var headerKey: String {
        let k = model.key(of: d)
        let bpm = deck.bpm == nil ? "—" : "bpm"   // [livelayer] the BPM readout is a fixed-width live label
        let sub = isMasterShown ? "M" : (deck.bpm.map { PerfS.orig(String(format: "%.1f", $0)) } ?? PerfS.noBPM)
        let id = model.trackIDs[d]
        return "header|\(d)|\(compact)|\(four)|\(id != nil)|\(bpm)|\(sub)|\(k.key ?? "—")|\(k.shifted ?? "")|\(Self.lightKey(d, id))"
    }

    /// What changes the Lighting deck strip's width (LightDeckStrip, LightRoleTag).
    static func lightKey(_ d: Int, _ id: String?) -> String {
        guard let id else { return "-" }
        let m = LightModel.shared
        guard m.isOn || m.shows[id] != nil else { return "-" }
        let s = m.mix
        let tag = m.isOn && s.mode == .auto && s.roles.indices.contains(d)
            ? "\(LightMixText.tag(s, d) ?? "·")|\(s.hold == d)|\(s.choices.indices.contains(d) && s.choices[d] != .auto)" : ""
        return "\(m.isOn)|\(String(describing: m.shows[id]))|\(m.deckLight.indices.contains(d) ? String(describing: m.deckLight[d]) : "")|\(tag)"
    }

    /// level 0 = everything, 1 = no art, 2 = also no light strip, 3 = also no grid-editor icon.
    private func header(level: Int) -> some View {
        HStack(spacing: Tokens.s2) {
            Text(performDeckLetter(d)).font(Typo.display(15)).foregroundStyle(performDeckColor(d))
                .shadow(color: performDeckColor(d).opacity(0.7), radius: 6)
                .frame(width: 18)
            if !compact && level < 1 {
                Art(id: model.trackIDs[d], size: 38)
                    .frame(width: 38, height: 38)
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(titleText).font(Typo.body(13, .semibold)).foregroundStyle(deck.loaded ? Tokens.hi : Tokens.muted)
                    .lineLimit(1).truncationMode(.tail)
                HStack(spacing: 6) {   // [library] "Pairs with A"
                    if subtitleText == PerfS.emptyDeckHint {
                        // [uilint] Chrome, not data: a shorter hint where the long one would end in "…".
                        ViewThatFits(in: .horizontal) {
                            Text(PerfS.emptyDeckHint).lineLimit(1)
                            Text(PerfS.emptyDeckHintShort).lineLimit(1)
                        }
                        .font(Typo.body(11.5)).foregroundStyle(Tokens.muted)
                    } else {
                        Text(subtitleText).font(Typo.body(11.5)).foregroundStyle(Tokens.muted).lineLimit(1).truncationMode(.tail)
                    }
                    PairDeckBadge(d: d, model: model)
                }
            }
            .frame(minWidth: level < 3 ? 110 : 60, idealWidth: level < 3 ? 110 : 60, maxWidth: .infinity, alignment: .leading)
            .layoutPriority(1)
            .contentShape(Rectangle())
            .onDrag { TrackDrag.provider(ids: model.trackIDs[d].map { [$0] } ?? []) }
            .help(model.trackIDs[d] == nil ? PerfS.emptyDeckHint : (titleText + "\n" + PerfS.dragDeckHelp))
            .contextMenu {   // [xdjaz] instant doubles
                ForEach((0..<model.deckCount).filter { $0 != d && model.decks[$0].loaded }, id: \.self) { o in
                    Button(PerfS.doubleFrom(o)) { model.instantDouble(d, from: o) }
                }
                if let id = model.trackIDs[d] { Button(GES.deckHelp) { GridEditorWindows.shared.open(uid: id) } }
                if let id = model.trackIDs[d] {   // [tagui] Add Tag ▸ / Remove Tag ▸ for the loaded track
                    Divider()
                    MenuItemsView(items: TagsUI.shared.menuItems([id], surface: "deck"))
                }
            }
            VStack(alignment: .trailing, spacing: 1) {
                PerformLiveReadout(model: model, size: compact ? 14 : 17, sample: deck.bpm == nil ? "—" : "000.0") { m in   // [livelayer]
                    let b = m.decks.knobs(d)
                    return (b.peekBPM().map { String(format: "%.1f", $0) } ?? "—", m.decks[d].synced ? NSColor(Tokens.green) : NSTokens.hi)
                }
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
            FidelityDeckDot(d: d)   // [fidelity] what costs quality on this deck now
            keyView
            if level < 2 {
                LightDeckStrip(deck: d, trackID: model.trackIDs[d], compact: compact)   // Lighting: show state + live strip
            }
            if !four, level < 3, let id = model.trackIDs[d] {   // Grid editor agent: edit grid & cues ([fourdeck] in ⋯ with 4 decks)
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
            PerformLiveReadout(model: model, size: 11, sample: "+00.00%") { m in   // [livelayer]
                let r = m.decks.knobs(d).peekRate()
                return (String(format: "%+.2f%%", (r - 1) * 100), abs(r - 1) < 0.0001 ? NSTokens.faint : NSTokens.tube)
            }
                .help(PerfS.tempoReadoutHelp)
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
        // [perfui] CachedFit, not ViewThatFits: the candidates' widths depend only on these inputs.
        let key = "transport|\(compact)|\(four)|\(deck.synced && deck.master)|\(Int(deck.pitchRange))|\(more)|\(deck.keylock)"
        return CachedFit(key: key, count: compact ? 2 : 5) { i in
            if compact {
                transportRow(compact: true)
            } else {
                switch i {   // [fixperf] KEY LOCK and the range picker stay (Japanese, 1352 pt): the RANGE word goes first,
                case 0: transportRow(compact: false)
                case 1: transportRow(compact: false, rangeLabel: false)   // then the KEY LOCK word (lock icon)
                case 2: transportRow(compact: false, rangeLabel: false, keylockIcon: true)
                case 3: transportRow(compact: false, rangeLabel: false, keylockIcon: true, smallKeys: true)
                default: transportRow(compact: true)
                }
            }
        }
    }

    private func transportRow(compact: Bool, rangeLabel: Bool = true, keylockIcon: Bool = false, smallKeys: Bool = false) -> some View {
        HStack(spacing: 6) {
            PerformDeckGroup(hero: true) {   // [deckstyle] hero keys, then one rail: sync · master · phones · key lock
                PerformCueKey(d: d, model: model, reason: emptyReason, width: compact || smallKeys ? 38 : 44, height: four ? 22 : 26, onRefuse: refuse)
                PerformDeckButton(icon: deck.playing ? "pause.fill" : "play.fill", lit: deck.playing, blink: deck.loaded && !deck.playing,
                                  role: .play, color: performDeckColor(d),
                           reason: emptyReason, help: PerfS.playHelp, width: compact || smallKeys ? 38 : 44, height: four ? 22 : 26, onRefuse: refuse) { model.togglePlay(d) }
                    .uiAnchor("perf.play.\(d)")
            }
            PerformDeckGroup {
            PerformDeckButton(title: PerfS.syncTitle, lit: deck.synced, role: .toggle, badge: deck.synced && deck.master ? "crown.fill" : nil,
                              color: Tokens.green, reason: syncReason, help: PerfS.syncHelp, height: four ? 22 : 26,
                       onRefuse: refuse) { model.sync(d) }
                .uiAnchor("perf.sync.\(d)")
            if four || self.compact { masterButton(short: true, height: four ? 22 : 26) }   // [fourdeck] MASTER stays reachable
            PerformDeckButton(icon: "headphones", lit: deck.pfl, role: .toggle, color: Tokens.cyan, reason: model.audioOn ? nil : PerfS.audioOffHint,
                       help: PerfS.pflHelp, height: four ? 22 : 26, onRefuse: refuse) { model.setPFL(d, !deck.pfl) }
            if compact || keylockIcon {
                PerformDeckButton(icon: deck.keylock ? "lock.fill" : "lock.open", lit: deck.keylock, role: .toggle,
                                  reason: model.audioOn ? nil : PerfS.audioOffHint, help: PerfS.keylockHelp, height: four ? 22 : 26,
                                  onRefuse: refuse) { model.setKeylock(d, !deck.keylock) }
                    .uiAnchor("perfctl.keylock.\(d)")
            } else {
                PerformDeckButton(title: PerfS.keylockTitle, lit: deck.keylock, role: .toggle, reason: model.audioOn ? nil : PerfS.audioOffHint,
                           help: PerfS.keylockHelp, onRefuse: refuse) { model.setKeylock(d, !deck.keylock) }
                    .uiAnchor("perfctl.keylock.\(d)")
            }
            }
            if four || self.compact {   // [fourdeck × sync] Static / Dynamic grid stays one click away on narrow decks
                PerformGridToggle(model: model, d: d, height: four ? 22 : 26, short: true, onRefuse: refuse)
            }
            Spacer(minLength: 0)
            if four { overflowButton }   // [fourdeck]
            if !compact { PerformRangePicker(d: d, model: model, onRefuse: refuse, label: rangeLabel, narrow: smallKeys).uiAnchor("perfctl.range.\(d)") }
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

    // MARK: hot cues + loops

    private var pads: some View {
        HStack(spacing: 4) {
            Text(PerfS.hotCuesTitle).font(Typo.label(9)).tracking(1.2).foregroundStyle(Tokens.faint)
                .lineLimit(2).frame(width: 38, alignment: .leading)
            PerformDeckGroup {
                ForEach(0..<8, id: \.self) { i in PerformHotCuePad(d: d, i: i, model: model, reason: emptyReason) }
            }
        }
    }

    private var loops: some View {
        HStack(spacing: 4) {
            Text(PerfS.loopTitle).font(Typo.label(9)).tracking(1.2).foregroundStyle(Tokens.faint).frame(width: 38, alignment: .leading)
            PerformDeckGroup {
            ForEach([1.0, 2.0, 4.0, 8.0], id: \.self) { b in
                PerformDeckButton(title: "\(Int(b))", lit: deck.loopBeats == b, role: .toggle, color: performDeckColor(d), reason: loopReason,
                           help: PerfS.loopHelp(Int(b)), height: 22, onRefuse: refuse) { model.loop(d, beats: b) }
            }
            PerformDeckButton(title: PerfS.exitTitle, lit: false, reason: deck.loopBeats == nil ? (loopReason ?? PerfS.noLoop) : nil,
                       help: PerfS.loopExitHelp, height: 22, onRefuse: refuse) { model.send(.loop(deck: d, beats: 0)) }
            }
            Spacer(minLength: 0)
            jumpControl(height: 22)   // [fourdeck] beat jump
        }
    }

    // [xdjaz] slip, quantize, master, memory cues (the XDJ-AZ's buttons, also here)
    private var featureRow: some View {
        let dyn = deck.gridDynamic && deck.hasDynamicGrid
        return CachedFit(key: "feature|\(dyn)|\(deck.memoryCues.count)", count: 2) { i in featureRow(short: i == 1) }
    }

    /// short: MASTER as a crown icon and no memory count, for narrow decks.
    private func featureRow(short: Bool) -> some View {
        HStack(spacing: 4) {
            PerformDeckGroup {
            PerformDeckButton(title: PerfS.slipTitle, lit: deck.slip, role: .toggle, color: Tokens.violet, reason: emptyReason,
                              help: PerfS.slipHelp, height: 22, onRefuse: refuse) { model.setSlip(d, !deck.slip) }
            PerformDeckButton(title: PerfS.quantizeTitle, lit: deck.quantize, role: .toggle, color: Tokens.tube, reason: model.audioOn ? nil : PerfS.audioOffHint,
                              help: PerfS.quantizeHelp, height: 22, onRefuse: refuse) { model.setQuantize(d, !deck.quantize) }
            masterButton(short: short, height: 22)
            }
            PerformGridToggle(model: model, d: d, height: 22, short: short, onRefuse: refuse)   // [sync] Static / Dynamic grid
            Spacer(minLength: 4)
            PerformDeckGroup {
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
            }
            if !short && !deck.memoryCues.isEmpty {
                Text(PerfS.memoryCount(deck.memoryCues.count)).font(Typo.mono(9)).foregroundStyle(Tokens.faint).fixedSize()
            }
        }
    }

    /// MASTER: crown icon when short. Lit on the tempo master.
    private func masterButton(short: Bool, height: CGFloat = 26) -> some View {
        PerformDeckButton(title: short ? "" : PerfS.masterTitle, icon: short ? "crown" : nil, lit: deck.master, role: .toggle, color: Tokens.green,
                          reason: emptyReason ?? (deck.bpm == nil ? PerfS.syncNoBPM : nil),
                          help: PerfS.masterDeckHelp, height: height, onRefuse: refuse) { model.makeMaster(d) }
            .uiAnchor("perf.master.\(d)")
    }

    // MARK: [fourdeck] 4-deck rows: compact pads, loops + beat jump, ⋯ overflow

    private var compactPads: some View {
        PerformDeckGroup {
            ForEach(0..<8, id: \.self) { i in PerformHotCuePad(d: d, i: i, model: model, reason: emptyReason, compact: true) }
        }
    }

    private var loopJumpRow: some View {
        CachedFit(key: "loopjump|\(four)|\(jumpKey)", count: 2) { i in loopJumpRow(full: i == 0) }
    }

    /// full: a loop glyph and EXIT; otherwise a lit loop button exits (as it always does).
    private func loopJumpRow(full: Bool) -> some View {
        HStack(spacing: 4) {
            if full {
                Image(systemName: "repeat").font(.system(size: 10, weight: .semibold)).foregroundStyle(Tokens.faint)
                    .help(PerfS.loopTitle)
            }
            PerformDeckGroup {
            ForEach([1.0, 2.0, 4.0, 8.0], id: \.self) { b in
                PerformDeckButton(title: "\(Int(b))", lit: deck.loopBeats == b, role: .toggle, color: performDeckColor(d), reason: loopReason,
                                  help: PerfS.loopHelp(Int(b)), height: 20, onRefuse: refuse) { model.loop(d, beats: b) }
            }
            if full {
                PerformDeckButton(title: PerfS.exitTitle, lit: false, reason: deck.loopBeats == nil ? (loopReason ?? PerfS.noLoop) : nil,
                                  help: PerfS.loopExitHelp, height: 20, onRefuse: refuse) { model.send(.loop(deck: d, beats: 0)) }
            }
            }
            Spacer(minLength: 4)
            jumpControl(height: 20)
        }
    }

    /// Beat jump: ◀◀ size ▶▶ (the size cycles on click; right-click picks).
    func jumpControl(height: CGFloat) -> some View {
        let n = PerformModel.jumpSizes.contains(model.jumpBeats[d]) ? model.jumpBeats[d] : 4
        let label = String(Int(n))
        return PerformDeckGroup {   // [deckstyle] ◀◀ | n | ▶▶ as one rail
            PerformDeckButton(icon: "chevron.backward.2", lit: false, reason: loopReason, help: PerfS.jumpBackHelp(label),
                              width: 26, height: height, onRefuse: refuse) { model.beatJump(d, -1) }
                .uiAnchor("perf.jump.back.\(d)")
            PerformDeckButton(title: label, help: PerfS.jumpSizeHelp, width: 26, height: height) { model.cycleJump(d) }
                .contextMenu {
                    ForEach(PerformModel.jumpSizes, id: \.self) { b in
                        Button(PerfS.jumpBeats(String(Int(b)))) { model.jumpBeats[d] = b }
                    }
                }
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

    /// The beat-jump size label (its digits change the jump control's width).
    private var jumpKey: Int { PerformModel.jumpSizes.contains(model.jumpBeats[d]) ? Int(model.jumpBeats[d]) : 4 }

    private var loopReason: String? { emptyReason ?? (deck.bpm == nil ? PerfS.loopNoBPM : nil) }

    // MARK: tempo fader

    private var pitchColumn: some View {
        VStack(spacing: 4) {
            Text(PerfS.tempoTitle).font(Typo.label(8)).tracking(0.4).foregroundStyle(Tokens.faint).fixedSize()
            PerformLiveFader(get: { -model.decks.knobs(d).peek(.pitch) }, set: { model.setPitch(d, -$0) }, range: -1...1, defaultValue: 0,   // [livelayer]
                  length: compact ? 84 : 150, color: performDeckColor(d), help: PerfS.tempoHelp(Int(deck.pitchRange)))
            PerformLiveReadout(model: model, size: 9, sample: "+00.0", align: .center) { m in   // [livelayer]
                (String(format: "%+.1f", (m.decks.knobs(d).peekRate() - 1) * 100), NSTokens.muted)
            }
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
        let _ = BodyProbe.hit(#fileID, #line)
        let deck = model.decks[d]
        let dynamic = deck.gridDynamic && deck.hasDynamicGrid
        let reason: String? = !deck.loaded ? nil : (deck.hasDynamicGrid || deck.gridDynamic ? nil : PerfS.gridNoDynamic)
        // [beatlab] One tempo doesn't hold for this track: STATIC is dimmed (still clickable) and says why.
        let poor: Double? = deck.loaded && d < model.poorStaticFit.count ? model.poorStaticFit[d] : nil
        PerformDeckButton(title: short ? "" : (dynamic ? PerfS.gridDynamic : PerfS.gridStatic),
                          icon: short ? (dynamic ? "waveform.path" : "minus") : nil, lit: dynamic,
                          color: dynamic && deck.gridUnsure ? Tokens.violet : Tokens.cyan,
                          reason: deck.loaded ? reason : L("light.deck.loadFirst", en: "Load a track first"),
                          help: (poor.map { PerfS.gridStaticPoor($0, showing: !dynamic) + "\n" } ?? "") + PerfS.gridHelp
                              + (dynamic && deck.gridUnsure ? "\n" + PerfS.gridUnsureHelp : ""),
                          height: height, onRefuse: onRefuse, dimmed: poor != nil && !dynamic) {
            model.setSyncGrid(d, dynamic: !deck.gridDynamic)
        }
        .uiAnchor("perf.grid.\(d)")
    }
}
