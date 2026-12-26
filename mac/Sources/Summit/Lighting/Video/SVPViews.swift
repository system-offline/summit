import AppKit
import AVKit
import SummitKit
import SummitUI
import SwiftUI

// Lighting › Videos (PIPELINE.md section 4): the films and the jobs making them, a flat list with hairlines,
// an inline player, and the "Make show video" sheet.

// [aklight2] Stage | Videos in the control bar: `LViewSwitch` (LightControlBarView.swift).

/// The film icon in the Light shows panel header.
struct SVPMakeButton: View {
    var ids: [String]
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let has = ids.count == 1 && FileManager.default.fileExists(atPath: LightModel.showsDir.appendingPathComponent("\(ids[0]).json").path)
        IconButton("film", size: 12, help: SVPS.makeHelp) {
            SVPQueue.shared.sheetIDs = ids
            SVPQueue.shared.open()
        }
        .disabled(!has)
    }
}

struct SVPVideosView: View {
    /// [r33] The header first, the list a frame later; nil: all there. [r37] Before both an empty page: the host's own making.
    var stage: LightPanelStage?
    @Environment(AppModel.self) private var app
    @State private var anchor: String?
    @FocusState private var focused: Bool
    private var q: SVPQueue { SVPQueue.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        GeometryReader { geo in
            let wide = geo.size.width >= 980
            HStack(spacing: 0) {
                list.frame(width: wide && q.playingID != nil ? max(420, geo.size.width * 0.42) : nil)
                    .frame(maxWidth: .infinity)
                if let id = q.playingID, let f = q.films.first(where: { $0.id == id }) {
                    Hairline(.vertical)
                    SVPPlayerPane(film: f)
                        .frame(width: wide ? geo.size.width * 0.58 : geo.size.width * 0.5)
                }
            }
        }
        .background(Tokens.bg)
        .onScreenShown { q.attach(app); q.refreshFilms(); q.visible = true }   // [fixedlayout] kept alive
        .onScreenHidden { q.visible = false }
        .overlay {
            if LightModel.isSnapshot, let ids = q.sheetIDs {
                ZStack { Color.black.opacity(0.5); SVPMakeSheet(ids: ids).overlay(Rectangle().stroke(Tokens.line)) }
            }
        }
        .sheet(isPresented: Binding(get: { q.sheetIDs != nil && !LightModel.isSnapshot }, set: { if !$0 { q.sheetIDs = nil } })) {
            SVPMakeSheet(ids: q.sheetIDs ?? []).environment(app)
        }
    }

    private var list: some View {
        VStack(spacing: 0) {
            if (stage?.n ?? 2) < 1 { Color.clear.frame(height: 40) } else { header }
            Hairline()
            if (stage?.n ?? 2) < 2 { Color.clear.frame(maxHeight: .infinity) }
            else if q.films.isEmpty && q.jobs.isEmpty {
                EmptyState(SVPS.emptyTitle, symbol: "film", message: SVPS.emptyMsg,
                           actionTitle: LightModel.shared.selectedID != nil ? SVPS.emptyAction : nil) {
                    if let id = LightModel.shared.selectedID { q.sheetIDs = [id] }
                }
                .frame(maxWidth: 520).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(q.jobs) { j in SVPJobRow(job: j) }
                        ForEach(q.films) { f in
                            SVPFilmRow(film: f, selected: q.selection.contains(f.id), playing: q.playingID == f.id)
                                .contentShape(Rectangle())
                                .onTapGesture(count: 2) { q.selection = [f.id]; q.playingID = f.id }
                                .simultaneousGesture(TapGesture().onEnded { click(f.id) })
                                .contextMenu { menu(for: f) }
                        }
                    }
                }
                .focusable()
                .focusEffectDisabled()
                .focused($focused)
                .onDeleteCommand { if !q.selection.isEmpty { q.delete(q.selection) } }
            }
        }
    }

    private var header: some View {
        ViewThatFits(in: .horizontal) {
            headerRow(compact: false)
            headerRow(compact: true)
        }
        .padding(.horizontal, Tokens.s4)
        .frame(height: 40)
        .clipped()
    }

    /// `compact`: icon buttons (with their names as tooltips) when the list is narrow (player open, small window).
    private func headerRow(compact: Bool) -> some View {
        HStack(spacing: Tokens.s3) {
            Text(SVPS.tab).labelStyle(11, color: Tokens.text).fixedSize()
            Text(SVPS.total(q.films.count, SVPS.bytes(q.totalBytes))).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1).fixedSize()
            if let h = q.holdReason, !q.jobs.isEmpty, !compact {
                Label(h, systemImage: "pause.circle").font(Typo.small).foregroundStyle(Tokens.tube).lineLimit(1).fixedSize()
            }
            Spacer(minLength: Tokens.s2)
            if !q.selection.isEmpty {
                let sel = q.selection
                if compact {
                    IconButton("arrow.down.circle", size: 13, help: SVPS.copyDownloads) { q.copyToDownloads(sel) }
                    IconButton("trash", size: 13, help: SVPS.delete) { q.delete(sel) }
                } else {
                    Button { q.copyToDownloads(sel) } label: { Label(SVPS.copyDownloads, systemImage: "arrow.down.circle") }
                        .buttonStyle(FlatButtonStyle(.outline, compact: true)).fixedSize()
                    Button { q.delete(sel) } label: { Label(SVPS.delete, systemImage: "trash") }
                        .buttonStyle(FlatButtonStyle(.ghost, compact: true)).fixedSize()
                }
            }
            if !q.films.isEmpty && !compact {
                Button { confirmDeleteAll() } label: { Text(SVPS.deleteAll) }
                    .buttonStyle(FlatButtonStyle(.ghost, compact: true)).fixedSize()
            }
            IconButton("folder", size: 12, help: SVPS.folderHelp) {
                try? SVPStorage.ensure()
                NSWorkspace.shared.open(SVPStorage.root)
            }
            if compact {
                IconButton("film", size: 13, help: SVPS.makeButton + " · " + SVPS.makeHelp) { q.sheetIDs = LightModel.shared.selectedID.map { [$0] } ?? [] }
                    .disabled(LightModel.shared.selectedID == nil)
            } else {
                Button {
                    q.sheetIDs = LightModel.shared.selectedID.map { [$0] } ?? []
                } label: { Label(SVPS.makeButton, systemImage: "film") }
                    .buttonStyle(FlatButtonStyle(.primary, compact: true)).fixedSize()
                    .disabled(LightModel.shared.selectedID == nil)
                    .help(SVPS.makeHelp)
            }
        }
    }

    private func click(_ id: String) {
        focused = true
        let mods = NSEvent.modifierFlags
        if mods.contains(.command) {
            if q.selection.contains(id) { q.selection.remove(id) } else { q.selection.insert(id) }
            anchor = id
        } else if mods.contains(.shift), let a = anchor, let i = q.films.firstIndex(where: { $0.id == a }), let k = q.films.firstIndex(where: { $0.id == id }) {
            q.selection = Set(q.films[min(i, k)...max(i, k)].map(\.id))
        } else {
            q.selection = [id]
            anchor = id
        }
    }

    @ViewBuilder private func menu(for f: SVPStorage.Film) -> some View {
        let ids = q.selection.contains(f.id) ? q.selection : [f.id]
        let urls = q.films.filter { ids.contains($0.id) }.map(\.url)
        Button { q.selection = [f.id]; q.playingID = f.id } label: { Label(SVPS.play, systemImage: "play.fill") }
        Divider()
        Button { q.copyToDownloads(ids) } label: { Label(SVPS.copyDownloads, systemImage: "arrow.down.circle") }
        Button { q.reveal(ids) } label: { Label(SVPS.reveal, systemImage: "folder") }
        ShareLink(items: urls) { Label(SVPS.share, systemImage: "square.and.arrow.up") }
        Divider()
        Button(role: .destructive) { q.delete(ids) } label: { Label(SVPS.delete, systemImage: "trash") }
    }

    private func confirmDeleteAll() {
        let a = NSAlert()
        a.messageText = SVPS.deleteAllConfirm(q.films.count, SVPS.bytes(q.totalBytes))
        a.informativeText = SVPS.deleteAllInfo
        a.addButton(withTitle: SVPS.deleteAll.replacingOccurrences(of: "…", with: ""))
        a.addButton(withTitle: SVPS.cancel)
        a.alertStyle = .warning
        if a.runModal() == .alertFirstButtonReturn { q.delete(Set(q.films.map(\.id))) }
    }
}

// MARK: - rows

private struct SVPPoster: View {
    var url: URL?
    var width: CGFloat = 112
    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        ZStack {
            Tokens.ink
            if let url, let img = NSImage(contentsOf: url) {
                Image(nsImage: img).resizable().aspectRatio(contentMode: .fill)
            } else {
                Image(systemName: "film").font(.system(size: 14, weight: .light)).foregroundStyle(Tokens.faint)
            }
        }
        .frame(width: width, height: width * 9 / 16)
        .clipped()
    }
}

struct SVPFilmRow: View {
    let film: SVPStorage.Film
    var selected: Bool
    var playing: Bool
    @State private var hover = false

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let s = film.sidecar
        HStack(spacing: Tokens.s3) {
            SVPPoster(url: film.poster)
                .overlay(alignment: .bottomTrailing) {
                    Text(SVPS.duration(s.durationSeconds)).font(Typo.mono(9.5)).foregroundStyle(Tokens.hi)
                        .padding(.horizontal, 3).background(Color.black.opacity(0.6))
                }
                .overlay { if playing { Image(systemName: "play.fill").foregroundStyle(Tokens.hi).shadow(radius: 4) } }
            VStack(alignment: .leading, spacing: 2) {
                Text(s.track.title).font(Typo.body(13, selected ? .semibold : .medium)).foregroundStyle(selected ? Tokens.hi : Tokens.text).lineLimit(1)
                Text(s.track.artist).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
                Text([SVPS.styleName(s.style), SVPS.lengthName(s.length), s.settings.quality.label].joined(separator: " · "))
                    .font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1)
            }
            Spacer(minLength: Tokens.s2)
            VStack(alignment: .trailing, spacing: 2) {
                Text(SVPS.bytes(s.bytes)).font(Typo.mono(11)).foregroundStyle(Tokens.muted)
                Text(s.created.formatted(date: .abbreviated, time: .shortened)).font(Typo.small).foregroundStyle(Tokens.faint)
            }
        }
        .padding(.horizontal, Tokens.s4).padding(.vertical, Tokens.s2)
        .background(selected ? Tokens.selection : hover ? Tokens.hover : .clear)
        .overlay(alignment: .bottom) { Hairline(color: Tokens.lineSoft) }
        .onHover { hover = $0 }
        .onDrag { NSItemProvider(contentsOf: film.url) ?? NSItemProvider() }
        .help(SVPS.rowHelp)
    }
}

struct SVPJobRow: View {
    let job: SVPJobRecord
    private var q: SVPQueue { SVPQueue.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let p = q.progress[job.id] ?? .init()
        HStack(spacing: Tokens.s3) {
            ZStack {
                Tokens.ink
                ProgressView().controlSize(.small).opacity(job.state.isActive ? 1 : 0)
                if !job.state.isActive { Image(systemName: job.state == .failed ? "exclamationmark.triangle" : "hourglass").foregroundStyle(job.state == .failed ? Tokens.danger : Tokens.faint) }
            }
            .frame(width: 112, height: 63)
            VStack(alignment: .leading, spacing: 3) {
                Text(job.spec.title).font(Typo.body(13, .medium)).foregroundStyle(Tokens.text).lineLimit(1)
                Text([job.spec.artist, SVPS.styleName(job.spec.style), SVPS.lengthName(job.spec.length), job.spec.quality.label]
                    .filter { !$0.isEmpty }.joined(separator: " · "))
                    .font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
                GeometryReader { g in
                    ZStack(alignment: .leading) {
                        Rectangle().fill(Tokens.lineSoft)
                        Rectangle().fill(job.state == .failed ? Tokens.danger : Tokens.sign).frame(width: g.size.width * p.fraction)
                    }
                }
                .frame(height: 3)
                Text(statusLine(p)).font(Typo.small).foregroundStyle(job.state == .failed ? Tokens.danger : Tokens.faint).lineLimit(2)
                    .help(job.error ?? "")
            }
            Spacer(minLength: Tokens.s2)
            if job.state == .paused || job.state == .failed {
                Button { q.resume(job.id) } label: {
                    Label(job.state == .failed ? SVPS.retry : SVPS.resume, systemImage: job.state == .failed ? "arrow.clockwise" : "play.fill")
                }
                    .buttonStyle(FlatButtonStyle(.outline, compact: true)).fixedSize()
                    .help(job.state == .failed ? SVPS.retryHelp : "")
            } else {
                Button { q.pause(job.id) } label: { Label(SVPS.pause, systemImage: "pause.fill") }
                    .buttonStyle(FlatButtonStyle(.outline, compact: true)).fixedSize()
            }
            Button { q.cancel(job.id) } label: { Text(job.state == .failed ? SVPS.remove : SVPS.cancel) }   // [fixlight]
                .buttonStyle(FlatButtonStyle(.ghost, compact: true)).fixedSize()
                .help(job.state == .failed ? SVPS.removeHelp : "")
        }
        .padding(.horizontal, Tokens.s4).padding(.vertical, Tokens.s2)
        .overlay(alignment: .bottom) { Hairline(color: Tokens.lineSoft) }
    }

    private func statusLine(_ p: SVPQueue.Progress) -> String {
        switch job.state {
        case .queued: return q.holdReason ?? SVPS.queuedSt
        case .directing: return SVPS.directing
        case .finishing: return SVPS.finishing
        case .paused: return SVPS.pausedSt + " · \(Int((p.fraction * 100).rounded()))%"
        case .failed: return SVPS.failedSt + ": " + SVPS.humanError(job.error ?? "")   // [fixlight] raw text in the tooltip
        case .rendering:
            var parts = [SVPS.rendering + " \(Int((p.fraction * 100).rounded()))%"]
            if let e = q.eta(job) { parts.append(SVPS.etaLeft(SVPS.span(e))) }
            if p.fps > 0 { parts.append(SVPS.fpsText(p.fps)) }
            return parts.joined(separator: " · ")
        case .done, .cancelled: return ""
        }
    }
}

// MARK: - player

struct SVPPlayerPane: View {
    let film: SVPStorage.Film
    @State private var player = AVPlayer()
    /// Muted because a set is playing (said under the picture).
    @State private var hushed = false
    private var q: SVPQueue { SVPQueue.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let s = film.sidecar
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(s.track.title).font(Typo.body(13, .semibold)).foregroundStyle(Tokens.text).lineLimit(1)
                Spacer()
                IconButton("xmark", size: 11, help: SVPS.close) { q.playingID = nil }
            }
            .padding(.horizontal, Tokens.s4).frame(height: 40)
            Hairline()
            SVPAVPlayerView(player: player)
                .aspectRatio(16 / 9, contentMode: .fit)
                .background(Color.black)
            Hairline()
            if hushed {
                Label(L("video.hushed", en: "Muted: a deck is playing or Live mode is on"), systemImage: "speaker.slash")
                    .font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
                    .padding(.horizontal, Tokens.s4).padding(.top, Tokens.s2)
            }
            HStack(spacing: Tokens.s2) {
                Button { q.copyToDownloads([film.id]) } label: { Label(SVPS.copyDownloads, systemImage: "arrow.down.circle") }
                    .buttonStyle(FlatButtonStyle(.outline, compact: true)).fixedSize()
                Button { q.reveal([film.id]) } label: { Label(SVPS.reveal, systemImage: "folder") }
                    .buttonStyle(FlatButtonStyle(.ghost, compact: true)).fixedSize()
                ShareLink(item: film.url) { Label(SVPS.share, systemImage: "square.and.arrow.up") }
                    .buttonStyle(FlatButtonStyle(.ghost, compact: true)).fixedSize()
                Spacer()
                Button { q.delete([film.id]) } label: { Label(SVPS.delete, systemImage: "trash") }
                    .buttonStyle(FlatButtonStyle(.danger, compact: true)).fixedSize()
            }
            .padding(.horizontal, Tokens.s4).padding(.vertical, Tokens.s2)
            Hairline(color: Tokens.lineSoft)
            why(s).padding(Tokens.s4)
            Spacer(minLength: 0)
        }
        .onAppear { load() }
        .onChange(of: film.id) { _, _ in load() }
        .task(id: film.id) {
            // Music that starts while the film plays mutes it too. Once: the player's own volume button is the user's.
            while !Task.isCancelled, !hushed { hush(); try? await Task.sleep(for: .milliseconds(500)) }
        }
        .onScreenHidden { player.pause() }
    }

    /// Never the film's sound over a set: the Mac's default output may be the one the decks play on.
    private func hush() {
        guard !hushed, Self.mustHush(live: LiveMode.shared.isOn, playing: PerformModel.shared.decks.contains { $0.playing }) else { return }
        hushed = true
        player.isMuted = true
    }
    nonisolated static func mustHush(live: Bool, playing: Bool) -> Bool { live || playing }

    private func load() {
        hushed = false; player.isMuted = false
        hush()
        let uiqa = ProcessInfo.processInfo.environment["SUMMIT_UIQA"] != nil
        if uiqa { player.isMuted = true }
        player.replaceCurrentItem(with: AVPlayerItem(url: film.url))
        // [int] UI QA never starts the audio hardware: the film loads (first frame, layout) but doesn't play.
        if !LightModel.isSnapshot && !uiqa { player.play() }
    }

    /// What made it (the sidecar).
    @ViewBuilder private func why(_ s: SVPSidecar) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(SVPS.whyTitle).labelStyle(10)
            let shots: Int = {
                if case .object(let o)? = s.edl, case .array(let a)? = o["shots"] { return a.count }
                return 0
            }()
            Text("\(SVPS.styleName(s.style)) · \(SVPS.lengthName(s.length)) · \(SVPS.shots(shots)) · \(SVPS.duration(s.durationSeconds))")
            Text("\(s.settings.width)×\(s.settings.height) · \(s.settings.fps) fps · HEVC Main10 · \(s.settings.videoBitrate / 1_000_000) Mbit/s · AAC \(s.settings.audioBitrate / 1000) kbit/s")
            Text("\(SVPS.bytes(s.bytes)) · \(SVPS.span(s.renderSeconds)) · \(s.created.formatted(date: .abbreviated, time: .shortened))")
        }
        .font(Typo.small).foregroundStyle(Tokens.muted)
        .textSelection(.enabled)
    }
}

// MARK: - sheet

struct SVPMakeSheet: View {
    var ids: [String]
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @AppStorage("video.style") private var style = SVPStyle.showcase
    @AppStorage("video.length") private var length = SVPLength.full
    @AppStorage("video.quality2") private var quality = SVPQuality.p1080_60   // "quality2": 60 became the default
    @AppStorage("video.titles") private var titles = false
    private var q: SVPQueue { SVPQueue.shared }

    var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        let track = ids.first.flatMap { app.library.track(id: $0) }
        VStack(alignment: .leading, spacing: Tokens.s3) {
            VStack(alignment: .leading, spacing: 4) {
                Text(SVPS.sheetTitle).titleStyle(15)
                if let t = track { Text("\(t.artist) – \(t.title)").font(Typo.body(12.5, .medium)).foregroundStyle(Tokens.text).lineLimit(1) }
                Text(SVPS.sheetIntro).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            }
            Hairline()
            section(SVPS.style) {
                ForEach(SVPStyle.allCases, id: \.self) { s in
                    radio(style == s, SVPS.styleName(s), SVPS.styleDesc(s)) { style = s }
                }
            }
            section(SVPS.length) {
                Segmented(selection: $length, options: SVPLength.allCases.map { ($0, SVPS.lengthName($0)) }, compact: true).fixedSize()
            }
            section(SVPS.quality) {
                Segmented(selection: $quality, options: SVPQuality.allCases.map { ($0, $0.label) }, compact: true).fixedSize()
                Text(SVPS.qualityDesc(quality)).font(Typo.small).foregroundStyle(Tokens.muted)
            }
            Toggle(SVPS.titles, isOn: $titles).toggleStyle(.checkbox).font(Typo.body(12.5))
            Hairline()
            let secs = length.highlightSeconds ?? Double(max(track?.dur ?? 0, 1))
            VStack(alignment: .leading, spacing: 3) {
                Text(SVPS.estimate(SVPS.span(SVPEstimate.renderSeconds(programSeconds: secs, quality: quality, measuredFPS: q.measuredFPS(quality))),
                                   SVPS.bytes(SVPEstimate.bytes(programSeconds: secs, quality: quality))))
                    .font(Typo.body(12.5, .medium)).foregroundStyle(Tokens.text)
                    .help(SVPS.estimateWhy)
                Text(SVPS.estimateShort).font(Typo.small).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
                    .help(SVPS.estimateWhy)
            }
            HStack {
                Spacer()
                Button(SVPS.cancel) { close() }.buttonStyle(FlatButtonStyle(.ghost)).keyboardShortcut(.cancelAction)
                Button(SVPS.make) {
                    if let id = ids.first { q.enqueue(trackID: id, style: style, length: length, quality: quality, titles: titles) }
                    close()
                }
                .buttonStyle(FlatButtonStyle(.primary)).keyboardShortcut(.defaultAction)
                .disabled(track == nil)
            }
        }
        .padding(Tokens.s4 + 4)
        .frame(width: 500)
        .background(Tokens.panel)
    }

    private func close() { q.sheetIDs = nil; dismiss() }

    private func section(_ title: String, @ViewBuilder _ content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title).labelStyle(10)
            content()
        }
    }

    private func radio(_ on: Bool, _ title: String, _ desc: String, inline: Bool = false, _ pick: @escaping () -> Void) -> some View {
        Button(action: pick) {
            HStack(alignment: .firstTextBaseline, spacing: Tokens.s2) {
                Image(systemName: on ? "largecircle.fill.circle" : "circle").font(.system(size: 11)).foregroundStyle(on ? Tokens.sign : Tokens.faint)
                if inline {
                    Text(title).font(Typo.body(12.5, on ? .semibold : .regular)).foregroundStyle(on ? Tokens.hi : Tokens.text)
                        .frame(width: 76, alignment: .leading)
                    Text(desc).font(Typo.small).foregroundStyle(Tokens.muted).lineLimit(1)
                } else {
                VStack(alignment: .leading, spacing: 1) {
                    Text(title).font(Typo.body(12.5, on ? .semibold : .regular)).foregroundStyle(on ? Tokens.hi : Tokens.text)
                    Text(desc).font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
                }
                }
                Spacer(minLength: 0)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

/// AVKit's player view (inline controls, full screen button, scrubbing), hosted directly.
struct SVPAVPlayerView: NSViewRepresentable {
    let player: AVPlayer
    func makeNSView(context: Context) -> AVPlayerView {
        let v = AVPlayerView()
        v.controlsStyle = .inline
        v.showsFullScreenToggleButton = true
        v.showsSharingServiceButton = false
        v.player = player
        return v
    }
    func updateNSView(_ v: AVPlayerView, context: Context) { if v.player !== player { v.player = player } }
}
