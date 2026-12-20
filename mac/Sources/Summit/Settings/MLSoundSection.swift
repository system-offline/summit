import AppKit
import PerformEngine
import SummitCoreKit
import SummitKit
import SummitUI
import SwiftUI

/// Settings › Sound features (Native ML agent): the in-process models behind vibe search, similar tracks, Discover
/// and the map. Shows the model files, how many tracks are analysed / queued / failed / not yet on the map, the last
/// job's timings, and a "why" lookup for one track. Triggers: analyse missing tracks, place new tracks on the map,
/// pause. Nothing here runs Python.
struct MLSoundSection: View {
    @Environment(AppModel.self) private var app
    @State private var st: [String: Any] = [:]
    @State private var error: String?
    @State private var showDetails = false
    @State private var whyUID = ""
    @State private var why: String?
    @State private var busy = false

    private var svc: NativeSoundServices? { app.core.core.map { NativeSoundServices(core: $0, warm: false) } }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SyncHead(L("ml.title", en: "Sound features", ja: "サウンド機能"))
            if svc == nil {
                SyncNote(text: L("ml.noCore", en: "Needs the library database (Settings › Library database).", ja: "ライブラリ データベースが必要です。"))
            } else {
                content
            }
        }
        .task {
            while !Task.isCancelled {
                refresh()
                try? await Task.sleep(for: .seconds(2))
            }
        }
    }

    @ViewBuilder var content: some View {
                Text(L("ml.sub", en: "Search a vibe, similar tracks, Discover and the map run inside Summit (CLAP and Discogs-EffNet in ONNX Runtime). New tracks are analyzed in the background and placed on the map next to their closest matches; nothing already on the map moves.",
               ja: "雰囲気検索・似た曲・Discover・マップは Summit の中で動きます (CLAP と Discogs-EffNet)。新しい曲はバックグラウンドで解析され、近い曲の隣に配置されます。既存の位置は動きません。"))
            .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true).padding(.bottom, 6)
        if let error { SyncNote(text: error, kind: .error) }
        if !modelsPresent {
            SyncNote(text: L("ml.models", en: "Model files are missing in {dir}. Export them once with perform/ml/tools/export_models.py.", ja: "{dir} にモデル ファイルがありません。perform/ml/tools/export_models.py で一度書き出してください。",
                             ["dir": (st["models"] as? [String: Any])?["dir"] as? String ?? "~/summit/models"]), kind: .warn)
        }
        // [fixlib] Counts from the same AnalysisSummary as the top bar and Settings › Analysis (library tracks only).
        let a = app.core.analysis
        let paused = st["paused"] as? Bool ?? false
        SyncOption(L("ml.fingerprints", en: "Sound fingerprints", ja: "サウンド指紋"),
                   subtitle: app.core.mlCounts.isEmpty ? L("ml.counting", en: "Counting…", ja: "集計中…")
                   : L("ml.counts2", en: "{e} of {l} tracks · {q} waiting · {f} failed · {u} not on the map yet", ja: "{l} 曲中 {e} 曲 · 待機 {q} · 失敗 {f} · 未配置 {u}",
                       ["e": a.fingerprinted.formatted(), "l": a.tracks.formatted(), "q": a.fingerprintWaiting.formatted(),
                        "f": a.fingerprintFailed.formatted(), "u": a.unplaced.formatted()])) {
            HStack(spacing: Tokens.s2) {
                SyncLED(on: !paused, busy: a.fingerprintWaiting > 0)
                FlatButton(L("ml.queue2", en: "Analyze missing", ja: "未解析を解析"), icon: "waveform", compact: true) { act { _ = try $0.queueMissing() } }
                    .fixedSize()
                    .disabled(busy || (a.tracks > 0 && a.fingerprinted + a.fingerprintWaiting >= a.tracks))
                    .tip(L("ml.queueTip", en: "Queue every track without a sound fingerprint (runs with background analysis)", ja: "サウンド指紋のない曲をすべて解析待ちに入れます (バックグラウンド解析で実行)"))
                FlatButton(L("ml.place", en: "Place new tracks", ja: "新しい曲を配置"), icon: "map", compact: true) {
                    Task { busy = true; _ = try? await svc?.layoutNewTracks(); busy = false; refresh(); await app.core.refresh(light: true) }
                }
                .fixedSize()
                .disabled(busy || a.unplaced == 0)
                .tip(L("ml.placeTip", en: "Put fingerprinted tracks that aren't on the map yet next to their closest matches", ja: "マップにまだない曲を、近い曲の隣に配置します"))
                // Pause / Resume only when there is fingerprint work (or it is paused).
                if a.fingerprintWaiting > 0 || paused {
                    FlatButton(paused ? L("core.resume", en: "Resume", ja: "再開") : L("core.pause", en: "Pause", ja: "一時停止"),
                               icon: paused ? "play.fill" : "pause.fill", compact: true) {
                        act { $0.setPaused(!paused) }
                    }
                    .fixedSize()
                }
                FlatButton(L("core.why", en: "Details", ja: "詳細"), active: showDetails, compact: true) { showDetails.toggle() }.fixedSize()
            }
        }
        if a.tracks > 0 && a.fingerprinted < a.tracks {
            ProgressView(value: Double(a.fingerprinted), total: Double(max(a.tracks, 1)))
                .progressViewStyle(.linear).tint(Tokens.accent).padding(.vertical, 4)
        }
        if showDetails { details }
    }

    private var modelsPresent: Bool {
        guard let m = st["models"] as? [String: Any] else { return true }
        return ["clap_audio", "clap_text", "tokenizer", "effnet"].allSatisfy { ((m[$0] as? [String: Any])?["present"] as? Bool) ?? false }
    }

    @ViewBuilder var details: some View {
        VStack(alignment: .leading, spacing: 4) {
            let m = st["models"] as? [String: Any] ?? [:]
            ForEach(["clap_audio", "clap_text", "tokenizer", "effnet"], id: \.self) { k in
                let f = m[k] as? [String: Any] ?? [:]
                Text("\(k): \(f["path"] as? String ?? "") · \(f["mb"].map { "\($0) MB" } ?? L("ml.missing", en: "missing", ja: "なし"))")
            }
            Text("\(st["runtime"] as? String ?? "") · \(m["clap"] as? String ?? "") + \(m["effnet_name"] as? String ?? "")")
            if let j = st["last_job"] as? [String: Any] {
                Text(L("ml.last", en: "Last track: {s} s of audio in {t} ms (CLAP {c} ms, EffNet {e} ms){p}", ja: "最後の曲: 音声 {s} 秒を {t} ms で (CLAP {c} ms、EffNet {e} ms){p}", [
                    "s": String(format: "%.0f", j["audio_s"] as? Double ?? 0), "t": String(format: "%.0f", j["total_ms"] as? Double ?? 0),
                    "c": String(format: "%.0f", j["clap_model_ms"] as? Double ?? 0), "e": String(format: "%.0f", j["effnet_model_ms"] as? Double ?? 0),
                    "p": (j["placed"] as? Bool ?? false) ? L("ml.placed", en: ", placed on the map", ja: "、マップに配置") : ""]))
            }
            if let ms = st["last_search_ms"] as? Double {
                Text(L("ml.searchMs", en: "Last vibe search: {ms} ms", ja: "最後の雰囲気検索: {ms} ms", ["ms": String(format: "%.0f", ms)]))
            }
            HStack(spacing: Tokens.s2) {
                TextField(L("ml.whyField", en: "Track id (why is this track where it is?)", ja: "曲 ID (この曲がなぜここにあるか)"), text: $whyUID)
                    .textFieldStyle(.plain).frame(maxWidth: 260)
                FlatButton(L("ml.whyGo", en: "Explain", ja: "説明"), compact: true) {
                    guard let s = svc else { return }
                    do {
                        let d = try JSONSerialization.data(withJSONObject: s.mlTrack(whyUID.trimmingCharacters(in: .whitespaces)), options: [.prettyPrinted, .sortedKeys])
                        why = String(decoding: d, as: UTF8.self)
                    } catch { why = "\(error)" }
                }
                .disabled(whyUID.isEmpty)
            }
            if let why {
                ScrollView { Text(why).font(.system(size: 11, design: .monospaced)).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading) }
                    .frame(maxHeight: 220)
            }
        }
        .font(Typo.small).foregroundStyle(Tokens.muted).padding(.vertical, 6)
    }

    private func act(_ f: (NativeSoundServices) throws -> Void) {
        guard let s = svc else { return }
        do { try f(s); error = nil } catch { self.error = "\(error)" }
        refresh()
    }

    private func refresh() {
        guard let s = svc else { return }
        do {
            // [fixlib] Only publish a changed status (an idle Settings screen must not re-render every 2 s).
            let n = try s.mlStatus()
            let a = try? JSONSerialization.data(withJSONObject: n, options: [.sortedKeys])
            let b = try? JSONSerialization.data(withJSONObject: st, options: [.sortedKeys])
            if a == nil || a != b { st = n }
            if error != nil { error = nil }
        } catch { self.error = "\(error)" }
    }
}
