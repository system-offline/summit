import AppKit
import SummitKit
import SummitUI
import SwiftUI

// [seeds] Tweak keeps the variation (perform/lighting/src/seeds.rs).
//
// A generated show stores the settings it was made with (`params`) and its variation seed. Opening
// Generate on it pre-fills both; Generate keeps the seed, so only the setting you changed differs.
// "New variation" rolls the seed. Locks keep the seed (in batch regeneration), the Motif or the
// Schemes across a new variation.

/// `GenParams.locks` (seeds.rs `Locks`).
struct LightLocks: Codable, Equatable, Sendable {
    var seed = false
    var motif: String?
    var schemes: [String] = []

    init() {}
    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        seed = try c.decodeIfPresent(Bool.self, forKey: .seed) ?? false
        motif = try c.decodeIfPresent(String.self, forKey: .motif)
        schemes = try c.decodeIfPresent([String].self, forKey: .schemes) ?? []
    }
}

/// What a saved show says about its variation.
struct LightStoredVariation: Sendable {
    var params: LightGenParams
    var seed: UInt64
    var motifID: String?
    var motifName: String?
    var motifNameJA: String?
    /// The scheme of each section (for the Schemes lock).
    var sectionSchemes: [String]

    /// Read from a show file's bytes (nil: no stored params, e.g. imported or made before this).
    nonisolated static func read(_ d: Data) -> LightStoredVariation? {
        guard let o = (try? JSONSerialization.jsonObject(with: d)) as? [String: Any],
              let pj = o["params"], let pd = try? JSONSerialization.data(withJSONObject: pj),
              let params = LightGenParams.restore(pd) else { return nil }
        let meta = o["meta"] as? [String: Any]
        let seed = (meta?["seed"] as? NSNumber)?.uint64Value ?? params.seed
        let motif = o["motif"] as? [String: Any]
        let spans = (o["schemes"] as? [[String: Any]]) ?? []
        let secs = (o["sections"] as? [[String: Any]]) ?? []
        let per: [String] = secs.compactMap { s in
            let st = (s["start"] as? NSNumber)?.doubleValue ?? 0
            return spans.first { (($0["start"] as? NSNumber)?.doubleValue ?? 0) <= st + 1e-6 && st < (($0["end"] as? NSNumber)?.doubleValue ?? 0) }?["scheme"] as? String
        }
        return LightStoredVariation(params: params, seed: seed, motifID: motif?["id"] as? String,
                                    motifName: motif?["name"] as? String, motifNameJA: motif?["name_ja"] as? String,
                                    sectionSchemes: per.count == secs.count ? per : [])
    }

    nonisolated static func load(_ id: String) -> LightStoredVariation? {
        (try? Data(contentsOf: LightModel.showsDir.appendingPathComponent("\(id).json"))).flatMap(read)
    }

    /// A new variation number (shown as "Variation 48213").
    static func roll() -> UInt64 { UInt64.random(in: 2...99_999) }
}

/// The sheet's Variation row: the number (type one, copy it, lock it) and the Motif / Scheme locks.
struct LVariationRow: View {
    @Binding var p: LightGenParams
    let ids: [String]
    let stored: LightStoredVariation?
    @State private var text = ""

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
            Text(L("lv.title", en: "Variation", ja: "バリエーション")).labelStyle(10).frame(width: 110, alignment: .leading)
            VStack(alignment: .leading, spacing: 4) {
                if ids.count == 1 { single } else { batch }
            }
            Spacer(minLength: 0)
        }
        .onAppear { text = String(p.seed) }
        .onChange(of: p.seed) { _, s in if text != String(s) { text = String(s) } }
    }

    @ViewBuilder private var single: some View {
        HStack(spacing: 6) {
            Image(systemName: "die.face.5").font(.system(size: 11)).foregroundStyle(Tokens.muted)
            TextField("", text: $text)
                .textFieldStyle(.plain).font(Typo.mono(11)).frame(width: 64)
                .padding(.horizontal, 5).padding(.vertical, 2)
                .overlay(RoundedRectangle(cornerRadius: 3).stroke(Tokens.line, lineWidth: 0.5))
                .onSubmit(apply).onChange(of: text) { _, _ in apply() }
                .help(L("lv.type", en: "Type a variation number to get that variation back", ja: "番号を入力するとそのバリエーションに戻せます"))
            Button { copy() } label: { Image(systemName: "doc.on.doc").font(.system(size: 10)) }
                .buttonStyle(.plain).foregroundStyle(Tokens.muted)
                .help(L("lv.copy", en: "Copy the variation number", ja: "番号をコピー"))
            lock(on: p.locks.seed, L("lv.lockSeed", en: "Lock", ja: "固定"),
                 help: L("lv.lockSeed.h", en: "Batch regeneration and New variation keep this variation", ja: "一括再生成や新しいバリエーションでもこのバリエーションを保持")) {
                p.locks.seed.toggle()
            }
        }
        if stored?.motifID != nil || !(stored?.sectionSchemes.isEmpty ?? true) {
            VStack(alignment: .leading, spacing: 4) {
                if let id = stored?.motifID {
                    let name = L("lv.motifName", en: stored?.motifName ?? id, ja: stored?.motifNameJA ?? id)
                    lock(on: p.locks.motif != nil, L("lv.motif", en: "Motif: {n}", ja: "モチーフ：{n}", ["n": name]),
                         help: L("lv.motif.h", en: "Lock: a new variation keeps this motif and re-rolls the rest", ja: "固定：新しいバリエーションでもこのモチーフを保ち、他を変えます")) {
                        p.locks.motif = p.locks.motif == nil ? id : nil
                    }
                }
                if let s = stored?.sectionSchemes, !s.isEmpty {
                    let names = Array(NSOrderedSet(array: s)).compactMap { $0 as? String }
                        .map { id in LSchemeCatalog.shared?.scheme(id).map(LSchemeCatalog.name) ?? id }
                    lock(on: !p.locks.schemes.isEmpty, L("lv.scheme", en: "Scheme: {n}", ja: "配色：{n}", ["n": names.joined(separator: " / ")]),
                         help: L("lv.scheme.h", en: "Lock: a new variation keeps these colour schemes", ja: "固定：新しいバリエーションでもこの配色を保ちます")) {
                        p.locks.schemes = p.locks.schemes.isEmpty ? s : []
                    }
                }
            }
        }
        Text(stored == nil
             ? L("lv.new.h", en: "Same number + same settings = the same show.", ja: "同じ番号と同じ設定なら同じショーになります。")
             : L("lv.keep.h", en: "Generate keeps this variation: only what you change differs. New variation rolls a new one.",
                 ja: "「生成」はこのバリエーションを保ち、変えた設定だけが変わります。「新しいバリエーション」で別のものに。"))
            .font(Typo.small).foregroundStyle(Tokens.faint).fixedSize(horizontal: false, vertical: true)
    }

    @ViewBuilder private var batch: some View {
        Text(L("lv.batch", en: "Each track keeps its own variation (locked ones also on New variation).",
               ja: "各曲が自分のバリエーションを保ちます（固定した曲は新しいバリエーションでも保持）。"))
            .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
    }

    private func lock(on: Bool, _ label: String, help: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 3) {
                Image(systemName: on ? "lock.fill" : "lock.open").font(.system(size: 8, weight: .semibold))
                Text(label).font(Typo.small).lineLimit(1).truncationMode(.tail)
            }
            .padding(.horizontal, 7).padding(.vertical, 2)
            .foregroundStyle(on ? Tokens.hi : Tokens.muted)
            .overlay(Capsule().stroke(on ? Tokens.muted.opacity(0.8) : Tokens.line, lineWidth: 0.5))
            .contentShape(Capsule())
        }
        .buttonStyle(.plain).frame(maxWidth: 380, alignment: .leading)
        .help(help)
    }

    private func apply() {
        let digits = text.filter(\.isNumber)
        if let v = UInt64(digits.prefix(12)), v != p.seed { p.seed = v }
    }

    private func copy() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(String(p.seed), forType: .string)
    }
}
