import SummitKit
import SummitUI
import SwiftUI

/// Style preset + the auto-scripter's parameters (perform/LIGHTING.md "GenParams"), for one or more tracks.
struct LightGenerateSheet: View {
    let ids: [String]
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var p = LightModel.shared.params
    @AppStorage("light.sheet.advanced") private var advanced = false
    /// [seeds] the first track's show: its variation (nil = no show / made before params were stored)
    @State private var stored: LightStoredVariation?
    /// Height of the settings between the title and the buttons: the sheet is as tall as they are, up to the
    /// window, and they scroll as one (Advanced included) when they don't fit.
    @State private var contentH: CGFloat = 480
    private var m: LightModel { LightModel.shared }

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.s3) {
            Text(title).font(Typo.body(14, .semibold)).foregroundStyle(Tokens.hi).lineLimit(2)
            Text(L("light.sheet.sub2", en: "A scripted show in about a second. Generate keeps a show's variation, so only what you change differs; Undo (⌘Z) brings the old one back.",
                   ja: "約 1 秒でショーを作ります。「生成」はバリエーションを保つので、変えた設定だけが変わります。取り消し（⌘Z）で元に戻せます。"))
                .font(Typo.small).foregroundStyle(Tokens.muted).fixedSize(horizontal: false, vertical: true)
            Hairline()
            ScrollView {
                settings
                    .padding(.vertical, 2).padding(.trailing, 10)
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { contentH = $0 }
            }
            .scrollIndicators(.automatic)
            .frame(minHeight: 160, idealHeight: contentH + 4, maxHeight: contentH + 4)
            Hairline()
            footer
        }
        .padding(Tokens.s6)
        .frame(width: 540)
        .frame(maxHeight: maxSheetHeight)
        // [ideas] setting a block by hand under Advanced = manual blocks (the Ideas row offers "Let Auto choose")
        .onChange(of: p.blocks) { _, _ in if p.ideas.isAuto { p.ideas.mode = "manual" } }
        .onChange(of: p.blocks2) { _, _ in if p.ideas.isAuto { p.ideas.mode = "manual" } }
        .background(Tokens.panel)
        .onAppear { if ids.count == 1 { stored = LightStoredVariation.load(ids[0]) } }
    }

    /// The sheet never grows past its window (or the screen), so the buttons stay on screen.
    private var maxSheetHeight: CGFloat {
        let win = NSApp.keyWindow?.frame.height ?? NSApp.mainWindow?.frame.height ?? NSScreen.main?.visibleFrame.height ?? 900
        return max(420, win - 60)
    }

    @ViewBuilder private var settings: some View {
        VStack(alignment: .leading, spacing: Tokens.s3) {
            row(L("light.sheet.style", en: "Style", ja: "スタイル")) {
                Segmented(selection: Binding(get: { p.style }, set: { p = .preset($0) }),
                          options: LightGenParams.styles.map { ($0, LightNames.style($0)) }, compact: true)
                    .fixedSize()
            }
            row(L("light.sheet.palette", en: "Palette", ja: "パレット")) {
                Picker("", selection: $p.palette) {
                    ForEach(LightGenParams.palettes, id: \.self) { Text(LightNames.palette($0)).tag($0) }
                }
                .labelsHidden().frame(width: 140)
            }
            LVariationRow(p: $p, ids: ids, stored: stored)   // [seeds] variation number + locks (LightVariation.swift)
            LSchemePicker(p: $p)   // [schemes] colour scheme (LightSchemes.swift)
            LIdeasRow(p: $p, ids: ids)   // [ideas] what Auto picks per track + Boldness (LightIdeas.swift)
            slider(L("light.sheet.intensity", en: "Intensity", ja: "明るさ"), $p.intensity, 0.2...1,
                   L("light.sheet.intensity.h", en: "Overall level", ja: "全体の明るさ"))
            slider(L("light.sheet.strobe", en: "Strobe", ja: "ストロボ"), $p.strobe, 0...1,
                   L("light.sheet.strobe.h", en: "0 = never · ½ = drop hits and build ends · 1 = every impact", ja: "0＝なし・½＝ドロップとビルド終わり・1＝すべてのヒット"))
            slider(L("light.sheet.movement", en: "Movement", ja: "動き"), $p.movement, 0...1,
                   L("light.sheet.movement.h", en: "0 = calm washes · 1 = busy chases, runs and sparkle", ja: "0＝落ち着いたウォッシュ・1＝にぎやかなチェイス"))
            LMotionRow(p: $p)   // [motion] moves across the rig: auto / off + one chip per move (LightMotion.swift)
            LSpatialPixelRow(p: $p)   // [spatial] Pixel effects: auto / on / off (LightSpatial.swift)
            // [ideas] everything per block (and the finer knobs) behind one disclosure, collapsed by default
            Button { advanced.toggle() } label: {
                HStack(spacing: 4) {
                    Image(systemName: advanced ? "chevron.down" : "chevron.right").font(.system(size: 9, weight: .semibold))
                    Text(L("light.sheet.adv", en: "Advanced", ja: "詳細設定")).labelStyle(10)
                    Text(L("light.sheet.adv.h", en: "colour variety, chase, builds, pixels, every block by hand", ja: "色の変化・チェイス・ビルド・ピクセル・ブロックの手動設定"))
                        .font(Typo.small).foregroundStyle(Tokens.faint).lineLimit(1)
                }
            }
            .buttonStyle(.plain)
            if advanced {
                VStack(alignment: .leading, spacing: Tokens.s3) { advancedContent }.padding(.vertical, 2)
            }
        }
    }

    @ViewBuilder private var footer: some View {
            HStack {
                Button(L("light.sheet.reset", en: "Reset to {s}", ja: "{s} に戻す", ["s": LightNames.style(p.style)])) { p = .preset(p.style) }
                    .buttonStyle(FlatButtonStyle(.ghost, compact: true)).disabled(p.isPreset)
                Spacer()
                Button(L("cancel", en: "Cancel", ja: "キャンセル")) { dismiss() }
                    .buttonStyle(FlatButtonStyle(.outline)).keyboardShortcut(.cancelAction)
                // [seeds] New variation: rolls the seed (locked parts stay)
                if hasShows {
                    Button { go(newVariation: true) } label: {
                        Label(L("lv.new", en: "New variation", ja: "新しいバリエーション"), systemImage: "dice")
                    }
                    .buttonStyle(FlatButtonStyle(.outline))
                    .disabled(ids.isEmpty || (ids.count == 1 && p.locks.seed))
                    .help(ids.count == 1 && p.locks.seed ? L("lv.locked", en: "The variation is locked", ja: "バリエーションは固定されています")
                                                         : L("lv.new.h2", en: "Roll a new variation (locked Motif / Scheme stay)", ja: "新しいバリエーションを作ります（固定したモチーフ・配色は保持）"))
                }
                Button { go(newVariation: false) } label: {
                    Text(ids.count == 1 ? L("light.sheet.go", en: "Generate", ja: "生成") : L("light.sheet.goN", en: "Generate {n}", ja: "{n} 曲を生成", ["n": ids.count]))
                }
                .buttonStyle(FlatButtonStyle(.primary)).keyboardShortcut(.defaultAction)
                .disabled(ids.isEmpty)
                .help(hasShows ? L("lv.keep", en: "Keeps this variation: only what you changed differs", ja: "このバリエーションを保ち、変えた設定だけが変わります") : "")
            }
    }

    private var hasShows: Bool { ids.contains { m.shows[$0] != nil } }

    private func go(newVariation: Bool) {
        var keep = p   // [ideas] dropped / added ideas are for this generation only; locks belong to the show
        keep.ideas.with = []; keep.ideas.without = []
        keep.locks = LightLocks()
        m.params = keep
        m.generate(ids, params: p, newVariation: newVariation)
        dismiss()
    }

    @ViewBuilder private var advancedContent: some View {
            slider(L("light.sheet.variety", en: "Colour variety", ja: "色の変化"), $p.colour_variety, 0...1,
                   L("light.sheet.variety.h", en: "0 = one palette per track · ½ = per section · 1 = per phrase", ja: "0＝曲ごと・½＝セクションごと・1＝フレーズごと"))
            slider(L("light.sheet.chase", en: "Chase speed", ja: "チェイス速度"), $p.chase_speed, 0.25...4,
                   L("light.sheet.chase.h", en: "× the beat (snaps to musical steps)", ja: "ビートの倍率（音楽的な刻みに丸めます）"), format: { String(format: "×%.2g", $0) })
            slider(L("light.sheet.build", en: "Build drama", ja: "ビルドの演出"), $p.build_drama, 0...1,
                   L("light.sheet.build.h2", en: "0 = simple chase into drops · 1 = 16-bar builds: strobe ramp, wash to white",
                     ja: "0＝シンプルなチェイス・1＝16小節のビルド（ストロボ加速・白へ）"))
            // [pixels] pixel-bar patterns (LightPixelGallery.swift)
            slider(L("px.sheet.amount", en: "Pixel patterns", ja: "ピクセル"), LightPixelStyle.amount($p), 0...1,
                   L("px.sheet.amount.h", en: "Bars: 0 = no patterns · 1 = waterfall, shockwave… every phrase", ja: "バー：0＝なし・1＝全フレーズで滝や衝撃波など"))
            slider(L("px.sheet.variety", en: "Pattern variety", ja: "パターンの変化"), LightPixelStyle.variety($p), 0...1,
                   L("px.sheet.variety.h", en: "0 = one per section kind · 1 = new every phrase, wild ones too", ja: "0＝セクションの種類ごと・1＝フレーズごと（派手なものも）"))
            row("") {
                VStack(alignment: .leading, spacing: 6) {
                    Toggle(L("light.sheet.bbd", en: "Blackout on the beat before each drop", ja: "ドロップ直前の 1 拍を暗転"), isOn: $p.blackout_before_drop)
                    Toggle(L("light.sheet.dark", en: "Keep quiet intros dark", ja: "静かなイントロは暗く"), isOn: $p.dark_intro)
                    LAccentSafeRow(p: $p)   // [accents]
                }
                .toggleStyle(.checkbox).font(Typo.small)
            }
            LightBlocksSection(p: $p)   // [blocks] building blocks 11–20 (LightBlocks.swift)
            LB2GenerateSection(p: $p)   // [blocks2] batch-2 blocks (LightBlocks2.swift)
    }

    private var title: String {
        if ids.count == 1, let t = app.library.track(id: ids[0]) {
            return (m.shows[ids[0]] == nil ? L("light.sheet.t1", en: "Light show for “{t}”", ja: "「{t}」のライトショー", ["t": t.title])
                                           : L("light.sheet.re1", en: "Regenerate “{t}”", ja: "「{t}」を再生成", ["t": t.title]))
        }
        return L("light.sheet.tN", en: "Light shows for {n} tracks", ja: "{n} 曲のライトショー", ["n": ids.count])
    }

    private func row<C: View>(_ label: String, @ViewBuilder _ c: () -> C) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Tokens.s3) {
            Text(label).labelStyle(10).frame(width: 110, alignment: .leading)
            c()
            Spacer(minLength: 0)
        }
    }

    private func slider(_ label: String, _ v: Binding<Double>, _ r: ClosedRange<Double>, _ help: String,
                        format: @escaping (Double) -> String = { "\(Int(($0 * 100).rounded()))%" }) -> some View {
        row(label) {
            VStack(alignment: .leading, spacing: 1) {
                HStack {
                    Slider(value: v, in: r).controlSize(.small).tint(Tokens.sign).frame(width: 240)
                    Text(format(v.wrappedValue)).font(Typo.mono(10.5)).foregroundStyle(Tokens.muted).frame(width: 44, alignment: .trailing)
                }
                Text(help).font(Typo.small).foregroundStyle(Tokens.faint)
            }
        }
    }
}
