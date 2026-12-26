//! Colour schemes (perform/LIGHTING_SCHEMES.md): named, parameterised palettes with roles, chosen
//! per track / section together with the effects that suit them.
//!
//! - A [`Swatch`] is one colour as it should *look* (`target`, sRGB, what the generator writes and
//!   the UI shows) plus how each fixture type makes it: `wedge` for the RGBWA+UV Rockwedges (true
//!   amber for sodium/orange, the U channel for UV and congo, the white emitter for whites) and `bar`
//!   for the RGB-only bars (their best RGB approximation).
//! - A [`Scheme`] gives swatches roles: **base** (the room colour), **contrast** (the second
//!   colour a chase or alternate plays against base), **accent** (a near / analogous colour for
//!   variation without a new hue), **punct** (punctuation: strobes, drop hits, fills; usually a
//!   white), plus rules: saturation, temperature, hue count, energy / mood fit, and whether strobes
//!   flash in white or in the base colour.
//! - [`affinity`] scores each scheme against each effect / block with a reason; [`plan`] picks
//!   schemes from the music jointly with the effects, and realises colours per fixture type.
//!
//! Opt-in by `GenParams.scheme` ("off" = the classic palette families, unchanged). Shows record
//! their schemes in `Show::schemes` (time spans + why); nothing in the renderer changes, so old
//! shows and SoundSwitch imports render byte-identically (`tests/schemes.rs` › parity).

pub mod affinity;
pub mod plan;

use serde::{Deserialize, Serialize};

use crate::show::{Color, Look};

const fn c6(r: u8, g: u8, b: u8, w: u8, a: u8, uv: u8) -> Color {
    Color { r, g, b, w, a, uv }
}
const fn c3(r: u8, g: u8, b: u8) -> Color {
    Color::rgb(r, g, b)
}

/// One scheme colour: its appearance and its recipe per fixture type.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swatch {
    pub id: &'static str,
    pub name: &'static str,
    pub name_ja: &'static str,
    /// What it should look like (sRGB). Unique across the library: the generator writes targets,
    /// the realisation pass swaps them for the fixture recipes.
    pub target: Color,
    /// RGBWA+UV wedge recipe (W at offset 4, A at 5, UV at 6 on the Rockwedge).
    pub wedge: Color,
    /// RGB bar recipe.
    pub bar: Color,
}

macro_rules! sw {
    ($n:ident, $id:literal, $en:literal, $ja:literal, $t:expr, $w:expr, $b:expr) => {
        pub const $n: Swatch = Swatch { id: $id, name: $en, name_ja: $ja, target: $t, wedge: $w, bar: $b };
    };
}

/// The swatches. Wedge recipes lean on the dedicated emitters: amber for sodium / amber / warm
/// whites (an RGB "orange" is red + some green, thin and greenish on LEDs), UV under deep blues
/// (congo is a violet-blue the RGB blue die can't reach), the white die for whites (RGB white is
/// cold and magenta-tinted). Bars are RGB only: their best approximation, a little lower in green
/// for warm colours (RGB greens read strongly).
pub mod sw {
    use super::*;
    sw!(RED, "red", "Primary red", "原色の赤", c3(255, 0, 0), c3(255, 0, 0), c3(255, 0, 0));
    sw!(DEEP_RED, "deep_red", "Deep red", "深い赤", c3(170, 0, 10), c6(170, 0, 6, 0, 0, 0), c3(170, 0, 10));
    sw!(CRIMSON, "crimson", "Crimson", "クリムゾン", c3(255, 0, 50), c6(255, 0, 22, 0, 0, 0), c3(255, 0, 30));
    sw!(SODIUM, "sodium", "Sodium orange", "ナトリウムオレンジ", c3(255, 100, 0), c6(255, 25, 0, 0, 255, 0), c3(255, 75, 0));
    sw!(ORANGE, "orange", "Orange", "オレンジ", c3(255, 60, 0), c6(255, 18, 0, 0, 150, 0), c3(255, 55, 0));
    sw!(AMBER, "amber", "Amber", "アンバー", c3(255, 150, 10), c6(110, 30, 0, 0, 255, 0), c3(255, 125, 0));
    sw!(EMBER, "ember", "Ember", "残り火", c3(180, 45, 0), c6(180, 0, 0, 0, 120, 0), c3(180, 35, 0));
    sw!(GOLD, "gold", "Gold", "ゴールド", c3(255, 190, 0), c6(255, 85, 0, 0, 230, 0), c3(255, 135, 0)); // (more green than this turns olive on the bars when dim)
    sw!(WARM_WHITE, "warm_white", "Warm white 2700 K", "電球色 2700 K", c3(255, 190, 120), c6(0, 0, 0, 200, 210, 0), c3(255, 170, 90));
    sw!(WHITE, "white", "White", "白", c3(255, 255, 255), c6(255, 255, 255, 255, 0, 0), c3(255, 255, 255));
    sw!(COOL_WHITE, "cool_white", "Cool white 6500 K", "昼光色 6500 K", c3(215, 230, 255), c6(0, 20, 90, 255, 0, 0), c3(210, 225, 255));
    sw!(STEEL, "steel", "Steel blue", "スチールブルー", c3(120, 160, 255), c6(0, 60, 255, 90, 0, 0), c3(110, 150, 255));
    sw!(CONGO, "congo", "Congo blue", "コンゴブルー", c3(60, 0, 255), c6(40, 0, 255, 0, 0, 200), c3(45, 0, 255));
    sw!(DEEP_BLUE, "deep_blue", "Deep blue", "深い青", c3(0, 30, 255), c6(0, 10, 255, 0, 0, 60), c3(0, 20, 255));
    sw!(NAVY, "navy", "Midnight", "ミッドナイト", c3(0, 10, 140), c6(0, 0, 140, 0, 0, 80), c3(0, 8, 140));
    sw!(UV, "uv", "UV", "UV", c3(100, 0, 255), c6(45, 0, 160, 0, 0, 255), c3(70, 0, 230));
    sw!(PURPLE, "purple", "Purple", "紫", c3(130, 0, 255), c6(100, 0, 255, 0, 0, 140), c3(120, 0, 255));
    sw!(MAGENTA, "magenta", "Magenta", "マゼンタ", c3(255, 0, 180), c6(255, 0, 170, 0, 0, 60), c3(255, 0, 180));
    sw!(ROSE, "rose", "Rose", "ローズ", c3(255, 60, 130), c6(255, 25, 100, 50, 0, 0), c3(255, 55, 125));
    sw!(LAVENDER, "lavender", "Lavender", "ラベンダー", c3(180, 150, 255), c6(80, 40, 255, 100, 0, 60), c3(170, 140, 255));
    sw!(PEACH, "peach", "Peach", "ピーチ", c3(255, 170, 125), c6(255, 50, 0, 110, 140, 0), c3(255, 160, 110));
    sw!(MINT, "mint", "Mint", "ミント", c3(140, 255, 200), c6(0, 255, 110, 120, 0, 0), c3(130, 255, 190));
    sw!(TEAL, "teal", "Teal", "ティール", c3(0, 210, 170), c6(0, 210, 150, 0, 0, 0), c3(0, 210, 160));
    sw!(DEEP_TEAL, "deep_teal", "Deep teal", "深いティール", c3(0, 110, 100), c6(0, 110, 90, 0, 0, 0), c3(0, 110, 95));
    sw!(CYAN, "cyan", "Ice cyan", "アイスシアン", c3(0, 190, 255), c6(0, 160, 255, 40, 0, 0), c3(0, 180, 255));
    sw!(GREEN, "green", "Green", "グリーン", c3(0, 255, 40), c6(0, 255, 20, 0, 0, 0), c3(0, 255, 30));
    sw!(LIME, "lime", "Acid lime", "アシッドライム", c3(150, 255, 0), c6(110, 255, 0, 0, 0, 0), c3(150, 255, 0));

    pub const ALL: [Swatch; 27] = [
        GREEN,
        RED, DEEP_RED, CRIMSON, SODIUM, ORANGE, AMBER, EMBER, GOLD, WARM_WHITE, WHITE, COOL_WHITE, STEEL, CONGO, DEEP_BLUE, NAVY, UV, PURPLE,
        MAGENTA, ROSE, LAVENDER, PEACH, MINT, TEAL, DEEP_TEAL, CYAN, LIME,
    ];
}

/// How a scheme's hues relate (drives effect affinity and the colour rules).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SchemeKind {
    /// One saturated hue; all variation is intensity (+ white punctuation).
    Monochrome,
    /// Two hues opposite on the wheel: maximum contrast, hard edges.
    Complementary,
    /// A hue against the two neighbours of its complement: contrast with less clash.
    SplitComplementary,
    /// Two or three neighbouring hues: smooth gradients and fades.
    Analogous,
    /// Three primaries: festival energy, the most hues the library allows.
    Triad,
    /// Colour temperature only (whites, amber, steel); "colour" is earned or absent.
    Whites,
    /// Pale, low-saturation tints for ambient / beatless music.
    Pastel,
}

impl SchemeKind {
    pub fn name(self) -> &'static str {
        match self {
            SchemeKind::Monochrome => "monochrome",
            SchemeKind::Complementary => "complementary",
            SchemeKind::SplitComplementary => "split-complementary",
            SchemeKind::Analogous => "analogous",
            SchemeKind::Triad => "triad",
            SchemeKind::Whites => "whites",
            SchemeKind::Pastel => "pastel",
        }
    }
}

/// A named palette with roles and rules.
#[derive(Clone, Copy, Debug)]
pub struct Scheme {
    pub id: &'static str,
    pub name: &'static str,
    pub name_ja: &'static str,
    /// One line: the look and where it comes from.
    pub summary: &'static str,
    pub summary_ja: &'static str,
    pub kind: SchemeKind,
    pub base: Swatch,
    pub contrast: Swatch,
    pub accent: Swatch,
    pub punct: Swatch,
    /// Strobes / drop hits flash in the base colour (else in `punct`).
    pub strobe_base: bool,
    /// Distinct hues (whites don't count): the hue-count limit the scheme keeps.
    pub hues: u8,
    /// 0 pastel … 1 fully saturated (as designed; `SchemeParams.saturation` scales it).
    pub saturation: f32,
    /// −1 warm … +1 cool.
    pub temperature: f32,
    /// Energy range it suits (section loudness 0..1).
    pub energy: (f32, f32),
    /// Mood it suits: −1 minor / dark … +1 major / bright (Palmer et al.: valence ↔ colour).
    pub valence: f32,
    /// 0..1: how well it carries tension (dissonance, sparse darkness).
    pub tension: f32,
    /// Style priors (0..1), for the styles that like it.
    pub styles: &'static [(&'static str, f32)],
    /// Genre words it suits (matched against `GenParams.genre`).
    pub genres: &'static [&'static str],
    /// Only chosen when asked for (needs a block, e.g. Earned Colour's whites mask).
    pub explicit_only: bool,
}

impl Scheme {
    /// The scheme's distinct swatches (base, contrast, accent, punct, deduplicated).
    pub fn swatches(&self) -> Vec<Swatch> {
        let mut v: Vec<Swatch> = vec![];
        for s in [self.base, self.contrast, self.accent, self.punct] {
            if !v.iter().any(|x| x.id == s.id) {
                v.push(s);
            }
        }
        v
    }
    /// Is this swatch one of the scheme's?
    pub fn has(&self, target: Color) -> bool {
        [self.base, self.contrast, self.accent, self.punct].iter().any(|s| s.target == target)
    }
    pub fn strobe(&self) -> Swatch {
        if self.strobe_base {
            self.base
        } else {
            self.punct
        }
    }
}

use sw::*;

macro_rules! scheme {
    ($id:literal, $en:literal, $ja:literal, $sum:literal, $sumja:literal, $kind:ident, [$b:ident, $c:ident, $a:ident, $p:ident],
     strobe_base: $sb:expr, hues: $h:expr, sat: $s:expr, temp: $t:expr, energy: $e:expr, valence: $v:expr, tension: $tn:expr,
     styles: $st:expr, genres: $g:expr $(, explicit: $x:expr)?) => {
        Scheme {
            id: $id, name: $en, name_ja: $ja, summary: $sum, summary_ja: $sumja, kind: SchemeKind::$kind,
            base: $b, contrast: $c, accent: $a, punct: $p, strobe_base: $sb, hues: $h, saturation: $s, temperature: $t,
            energy: $e, valence: $v, tension: $tn, styles: $st, genres: $g, explicit_only: false $(|| $x)?,
        }
    };
}

/// The library (33 schemes; each maps to a reference-board archetype: [`archetype`]). Order = the picker's order: focus monochromes, contrast pairs,
/// gradients, whites, then party schemes.
pub const LIBRARY: [Scheme; 33] = [
    // ---- focus: one saturated hue, all variation in intensity
    scheme!("sodium", "Single-source sodium", "ナトリウム単色",
        "One intense orange from the wedges' amber die, like a sodium street lamp; white only as a rare punch. Focus, warmth, grit.",
        "ウェッジのアンバーで出す強烈なオレンジ一色。街灯のナトリウム灯のように。白はまれなアクセントだけ。",
        Monochrome, [SODIUM, EMBER, AMBER, WARM_WHITE], strobe_base: false, hues: 1, sat: 1.0, temp: -1.0,
        energy: (0.0, 0.75), valence: -0.1, tension: 0.6, styles: &[("restraint", 0.75), ("club", 0.6), ("chill", 0.4)],
        genres: &["deep", "minimal", "dub", "house", "lofi", "breaks"]),
    scheme!("blood_red", "Blood red focus", "血の赤",
        "Primary red on every fixture, deep red for the dips, white strobes. The techno-club look: tension, sweat, no distraction.",
        "全灯を原色の赤に。落ちる所は深い赤、ストロボは白。テクノクラブの緊張感。",
        Monochrome, [RED, DEEP_RED, CRIMSON, WHITE], strobe_base: false, hues: 1, sat: 1.0, temp: -0.9,
        energy: (0.3, 1.0), valence: -0.7, tension: 1.0, styles: &[("restraint", 0.8), ("club", 0.8), ("big_room", 0.4)],
        genres: &["techno", "industrial", "hard", "dark", "ebm", "dubstep"]),
    scheme!("congo", "Deep congo blue", "コンゴブルー",
        "A violet-blue (Lee 181) with UV under the blue: the night-time, underwater blue. Calm focus, melancholy, works dim.",
        "UV を足した紫がかった青（Lee 181）。夜と水中の青。静かな集中と憂い。暗くても成立。",
        Monochrome, [CONGO, NAVY, DEEP_BLUE, COOL_WHITE], strobe_base: false, hues: 1, sat: 1.0, temp: 1.0,
        energy: (0.0, 0.7), valence: -0.6, tension: 0.5, styles: &[("restraint", 0.8), ("chill", 0.7), ("club", 0.5)],
        genres: &["ambient", "deep", "dub", "garage", "dnb", "liquid", "downtempo"]),
    scheme!("uv_punch", "UV + white punch", "UV と白",
        "Blacklight from the wedges' UV die, white flashes cutting through it. Underground, rave; white reads violently against UV.",
        "ウェッジの UV でブラックライト、白のフラッシュが切り裂く。アンダーグラウンド、レイヴ。",
        Monochrome, [UV, PURPLE, CONGO, WHITE], strobe_base: false, hues: 1, sat: 1.0, temp: 0.8,
        energy: (0.4, 1.0), valence: -0.4, tension: 0.8, styles: &[("club", 0.7), ("big_room", 0.5), ("party", 0.4)],
        genres: &["techno", "rave", "acid", "trance", "psy", "hard"]),
    scheme!("mono_teal", "Monochrome teal", "ティール単色",
        "Teal only, deep teal in the dips, cool white punctuation. Clean, modern, cool without the coldness of blue.",
        "ティール一色、落ちる所は深いティール、白は寒色。クリーンでモダン。",
        Monochrome, [TEAL, DEEP_TEAL, CYAN, COOL_WHITE], strobe_base: false, hues: 1, sat: 0.9, temp: 0.6,
        energy: (0.2, 0.8), valence: 0.1, tension: 0.4, styles: &[("club", 0.5), ("chill", 0.5)],
        genres: &["progressive", "melodic", "minimal", "tech house"]),
    scheme!("mono_magenta", "Monochrome magenta", "マゼンタ単色",
        "Magenta with rose: hot, sensual, synthetic. A one-hue room that still reads as party.",
        "マゼンタとローズ。熱く、官能的で人工的。一色でもパーティ感。",
        Monochrome, [MAGENTA, ROSE, PURPLE, WHITE], strobe_base: false, hues: 1, sat: 1.0, temp: 0.2,
        energy: (0.4, 1.0), valence: 0.3, tension: 0.5, styles: &[("party", 0.6), ("club", 0.5)],
        genres: &["disco", "house", "nu disco", "pop", "electro"]),
    scheme!("ganzfeld", "Ganzfeld single hue", "ガンツフェルト単色",
        "The whole room one uniform soft hue (rose to lavender), no pattern, changing too slowly to see. Turrell, not a club.",
        "部屋全体を一様な柔らかい色に。パターンなし、気づかないほどゆっくり変わる。タレルの空間。",
        Monochrome, [LAVENDER, ROSE, PURPLE, LAVENDER], strobe_base: true, hues: 1, sat: 0.5, temp: 0.4,
        energy: (0.0, 0.45), valence: 0.0, tension: 0.2, styles: &[("chill", 0.7), ("restraint", 0.6)],
        genres: &["ambient", "drone", "beatless", "neo classical", "downtempo"], explicit: true),
    // [schemes] reference-board archetypes (data/lighting-refs/REFERENCES.md): Analogous Fire, Deep Cool
    scheme!("fire", "Analogous fire", "アナログの炎",
        "Red with orange from the amber die: the warm club peak (Printworks' amber fan, Peggy Gou, Skrillex's Mothership). Two neighbours, never a clash.",
        "赤と、アンバーで出すオレンジ。クラブの暖かいピーク（Printworks、Peggy Gou、Skrillex）。隣り合う二色で、ぶつからない。",
        Analogous, [RED, SODIUM, DEEP_RED, WHITE], strobe_base: false, hues: 2, sat: 1.0, temp: -1.0,
        energy: (0.4, 1.0), valence: 0.0, tension: 0.7, styles: &[("club", 0.8), ("big_room", 0.8), ("party", 0.7), ("restraint", 0.5)],
        genres: &["house", "tech house", "techno", "dubstep", "bass", "garage"]),
    scheme!("deep_cool", "Deep cool", "ディープクール",
        "Deep blue with UV: the cool counterpart to fire, for long grooves and breakdowns (Four Tet at Ally Pally, Daft Punk). Two neighbours.",
        "深い青と UV。炎の対になる寒色で、長いグルーヴやブレイクダウンに（Four Tet、Daft Punk）。隣り合う二色。",
        Analogous, [DEEP_BLUE, UV, CONGO, COOL_WHITE], strobe_base: false, hues: 2, sat: 1.0, temp: 1.0,
        energy: (0.0, 0.9), valence: -0.3, tension: 0.4, styles: &[("club", 0.8), ("chill", 0.8), ("restraint", 0.6), ("big_room", 0.5)],
        genres: &["techno", "deep", "progressive", "trance", "dnb", "ambient", "electronica"]),
    // ---- contrast pairs
    scheme!("ice_fire", "Ice & fire", "氷と炎",
        "Sodium orange against ice cyan, the complementary pair that never looks muddy if it never fades between them.",
        "ナトリウムオレンジと氷のシアン。補色の組み合わせ。間をフェードしない限り濁らない。",
        Complementary, [SODIUM, CYAN, AMBER, WHITE], strobe_base: false, hues: 2, sat: 1.0, temp: 0.0,
        energy: (0.5, 1.0), valence: 0.2, tension: 0.7, styles: &[("big_room", 0.8), ("club", 0.6), ("party", 0.5)],
        genres: &["dubstep", "bass", "drum and bass", "trap", "big room", "electro"]),
    scheme!("techno_rw", "Techno red / white", "テクノ 赤と白",
        "Red and white, nothing else: red for the room, white for the strobes and the chase's off-beat. Berlin basement.",
        "赤と白だけ。部屋は赤、ストロボとチェイスの裏拍は白。ベルリンの地下。",
        Monochrome, [RED, WHITE, DEEP_RED, WHITE], strobe_base: false, hues: 1, sat: 1.0, temp: -0.6,
        energy: (0.5, 1.0), valence: -0.5, tension: 0.9, styles: &[("club", 0.8), ("restraint", 0.5), ("big_room", 0.5)],
        genres: &["techno", "hard techno", "industrial", "minimal", "electro"]),
    scheme!("cyan_white", "Ice cyan / white", "シアンと白",
        "Ice cyan against stark white: razor-sharp modern clarity without a second hue.",
        "アイスシアンと硬質な白。二色目を使わずに鋭くモダンなコントラスト。",
        Monochrome, [CYAN, WHITE, CYAN, WHITE], strobe_base: false, hues: 1, sat: 1.0, temp: 0.7,
        energy: (0.35, 1.0), valence: 0.1, tension: 0.65, styles: &[("club", 0.8), ("big_room", 0.85), ("restraint", 0.65), ("party", 0.5)],
        genres: &["dubstep", "bass", "dnb", "electro", "techno", "house", "trance", "future"]),
    scheme!("amber_white", "Amber / warm white", "アンバーと電球色",
        "Dedicated amber against warm white: blinding, sculptural warmth with zero mud.",
        "アンバーと電球色の白。濁りのない、鋭く彫刻的な暖色コントラスト。",
        Monochrome, [AMBER, WARM_WHITE, EMBER, WHITE], strobe_base: false, hues: 1, sat: 1.0, temp: -0.9,
        energy: (0.3, 1.0), valence: 0.2, tension: 0.6, styles: &[("club", 0.8), ("big_room", 0.8), ("restraint", 0.7), ("party", 0.5)],
        genres: &["house", "tech house", "dubstep", "bass", "electro", "breaks", "disco"]),
    scheme!("tungsten_red", "Tungsten & crimson", "タングステンと深紅",
        "Justice monolith: warm 2700 K tungsten walls punched by stark crimson. One hue, brutal architectural contrast.",
        "ジャスティスのモノリス：2700 K の電球色の壁に鋭い深紅の一撃。一色だけの建築的コントラスト。",
        Monochrome, [CRIMSON, WARM_WHITE, DEEP_RED, WHITE], strobe_base: false, hues: 1, sat: 1.0, temp: -0.8,
        energy: (0.3, 1.0), valence: -0.3, tension: 0.85, styles: &[("club", 0.85), ("big_room", 0.85), ("restraint", 0.8), ("party", 0.4)],
        genres: &["electro", "techno", "french house", "rock", "industrial", "dubstep", "bass", "house"]),
    scheme!("red_blue", "Red & deep blue", "赤と深い青",
        "Warm key, cool fill: red against congo blue. Theatre's oldest tension; reads on bodies and walls.",
        "暖色のキーと寒色のフィル：赤とコンゴブルー。演劇の古典的な緊張。",
        Complementary, [RED, CONGO, DEEP_RED, WHITE], strobe_base: false, hues: 2, sat: 1.0, temp: 0.0,
        energy: (0.3, 1.0), valence: -0.3, tension: 0.8, styles: &[("club", 0.7), ("big_room", 0.5), ("restraint", 0.4)],
        genres: &["techno", "breaks", "house", "electro", "rock", "dnb"]),
    scheme!("magenta_cyan", "Magenta / cyan", "マゼンタとシアン",
        "The two brightest secondaries: synthetic, euphoric, very visible on camera. Keep it to these two.",
        "最も明るい二次色の組み合わせ。人工的で多幸感、カメラ映えする。この二色だけで。",
        Complementary, [MAGENTA, CYAN, PURPLE, WHITE], strobe_base: false, hues: 2, sat: 1.0, temp: 0.3,
        energy: (0.5, 1.0), valence: 0.5, tension: 0.4, styles: &[("party", 0.7), ("big_room", 0.6), ("club", 0.5)],
        genres: &["electro", "house", "future", "synthwave", "pop", "edm"]),
    scheme!("split_amber_teal", "Amber vs teal & blue", "アンバー対ティールと青",
        "Split-complementary: amber against teal and deep blue. Contrast without the clash of a straight complement.",
        "分裂補色：アンバー対ティールと深い青。補色ほどぶつからないコントラスト。",
        SplitComplementary, [AMBER, TEAL, DEEP_BLUE, WARM_WHITE], strobe_base: false, hues: 3, sat: 0.9, temp: 0.0,
        energy: (0.3, 0.9), valence: 0.3, tension: 0.5, styles: &[("club", 0.6), ("chill", 0.4)],
        genres: &["house", "deep house", "afro", "melodic", "organic"]),
    scheme!("acid_uv", "Acid lime & UV", "アシッドライムと UV",
        "UV room, acid lime stabs: the 303 colours. Lime only in short bursts and on the bars (green is cruel to faces).",
        "UV の部屋にアシッドライムの一撃。303 の色。ライムは短く、バー中心に（緑は顔に厳しい）。",
        Complementary, [UV, LIME, PURPLE, WHITE], strobe_base: false, hues: 2, sat: 1.0, temp: 0.4,
        energy: (0.5, 1.0), valence: 0.0, tension: 0.8, styles: &[("party", 0.4), ("club", 0.4)],
        genres: &["acid", "rave", "psy", "trance", "breakbeat"]),
    // ---- gradients
    scheme!("sunset", "Analogous sunset", "夕焼け",
        "Gold through orange to rose: neighbouring warm hues that fade into each other without mud. Golden hour, nostalgia, uplift.",
        "ゴールドからオレンジ、ローズへ。隣り合う暖色は濁らずに溶け合う。夕暮れ、郷愁、高揚。",
        Analogous, [ORANGE, ROSE, GOLD, WARM_WHITE], strobe_base: false, hues: 3, sat: 0.95, temp: -0.8,
        energy: (0.2, 0.9), valence: 0.7, tension: 0.2, styles: &[("chill", 0.7), ("party", 0.5), ("club", 0.5)],
        genres: &["house", "disco", "balearic", "melodic", "funk", "soul", "afro"]),
    scheme!("deep_ocean", "Deep ocean", "深海",
        "Deep blue, teal and ice cyan: cool analogous hues for rolling, submerged grooves. Smooth gradients.",
        "深い青、ティール、シアン。寒色の類似色で、うねるグルーヴに。滑らかなグラデーション。",
        Analogous, [DEEP_BLUE, TEAL, CYAN, COOL_WHITE], strobe_base: false, hues: 3, sat: 0.95, temp: 1.0,
        energy: (0.2, 0.85), valence: -0.2, tension: 0.3, styles: &[("chill", 0.6), ("club", 0.5)],
        genres: &["dnb", "liquid", "progressive", "trance", "deep", "garage"]),
    scheme!("rose_violet", "Rose & violet", "ローズとバイオレット",
        "Rose, purple and lavender: warm-cool analogous dusk. Melodic, romantic, a little melancholy.",
        "ローズ、紫、ラベンダー。暖色と寒色の間の薄暮。メロディアスでロマンチック。",
        Analogous, [PURPLE, ROSE, LAVENDER, WHITE], strobe_base: false, hues: 3, sat: 0.85, temp: 0.3,
        energy: (0.2, 0.85), valence: 0.2, tension: 0.3, styles: &[("chill", 0.6), ("club", 0.5), ("party", 0.4)],
        genres: &["melodic", "indie", "synthpop", "progressive", "disco"]),
    scheme!("ember", "Embers", "残り火",
        "Deep red and ember orange at low level: a fire burning down. For long, dark, warm grooves and endings.",
        "深い赤と残り火のオレンジを低いレベルで。燃え尽きる火。長く暗く温かいグルーヴや終わりに。",
        Analogous, [EMBER, DEEP_RED, SODIUM, WARM_WHITE], strobe_base: true, hues: 2, sat: 1.0, temp: -1.0,
        energy: (0.0, 0.6), valence: -0.3, tension: 0.4, styles: &[("restraint", 0.7), ("chill", 0.5)],
        genres: &["deep", "dub", "downtempo", "ambient", "minimal"]),
    scheme!("pastel_drift", "Ambient pastel drift", "パステルの漂い",
        "Lavender, peach and mint at low saturation, drifting slowly. Daytime, ambient, beatless; never strobes.",
        "ラベンダー、ピーチ、ミントの淡い色がゆっくり漂う。昼間、アンビエント、ビートレス。ストロボなし。",
        Pastel, [LAVENDER, PEACH, MINT, WHITE], strobe_base: true, hues: 3, sat: 0.4, temp: 0.0,
        energy: (0.0, 0.5), valence: 0.5, tension: 0.0, styles: &[("chill", 0.8)],
        genres: &["ambient", "chill", "downtempo", "lofi", "balearic", "beatless"], explicit: true),
    // ---- whites
    scheme!("earned", "Earned colour", "獲得する色",
        "Whites only (2700–6500 K) until the biggest drop, then one colour (crimson) lands like a punch. Ed Warren, Justice.",
        "最大のドロップまでは白（2700–6500 K）だけ。そこで初めて色が一撃のように現れる。",
        Whites, [CRIMSON, DEEP_RED, WARM_WHITE, WHITE], strobe_base: false, hues: 1, sat: 1.0, temp: 0.0,
        energy: (0.0, 1.0), valence: 0.0, tension: 0.5, styles: &[("restraint", 0.9)],
        genres: &[], explicit: true),
    scheme!("tungsten", "Tungsten & amber", "タングステンとアンバー",
        "Warm whites and amber like bare bulbs and desk lamps (Four Tet): intimate, human, honest.",
        "裸電球やデスクランプのような電球色とアンバー（フォー・テット）。親密で人間的。",
        Whites, [WARM_WHITE, AMBER, EMBER, WHITE], strobe_base: false, hues: 1, sat: 0.4, temp: -1.0,
        energy: (0.0, 0.7), valence: 0.4, tension: 0.2, styles: &[("restraint", 0.8), ("chill", 0.6)],
        genres: &["folk", "organic", "deep", "ambient", "jazz", "soul", "downtempo"]),
    scheme!("daylight_steel", "Daylight & steel", "昼光とスチール",
        "Cold daylight white with steel blue: stark, architectural, the blinds-open moment at Panorama Bar.",
        "冷たい昼光の白とスチールブルー。硬質で建築的。パノラマバーのブラインドが開く瞬間。",
        Whites, [COOL_WHITE, STEEL, NAVY, WHITE], strobe_base: false, hues: 1, sat: 0.3, temp: 1.0,
        energy: (0.3, 1.0), valence: 0.0, tension: 0.6, styles: &[("restraint", 0.7), ("club", 0.5)],
        genres: &["techno", "minimal", "electro", "industrial"]),
    scheme!("noir", "Noir: white & dark", "ノワール 白と闇",
        "Pure white and darkness only; contrast does everything. Stark, graphic (Justice's whites, Ikeda).",
        "白と闇だけ。コントラストがすべて。硬質でグラフィック（ジャスティスの白、池田亮司）。",
        Whites, [WHITE, COOL_WHITE, WARM_WHITE, WHITE], strobe_base: true, hues: 0, sat: 0.0, temp: 0.3,
        energy: (0.4, 1.0), valence: -0.2, tension: 0.9, styles: &[("restraint", 0.6), ("club", 0.5), ("big_room", 0.4)],
        genres: &["techno", "electro", "industrial", "glitch", "experimental"]),
    // ---- party
    scheme!("festival", "Festival primaries", "フェス原色",
        "Red, deep blue and gold with white blinders: main-stage energy. Three hues is the limit; never a rainbow.",
        "赤、深い青、ゴールドに白のブラインダー。メインステージのエネルギー。三色まで、虹にはしない。",
        Triad, [RED, DEEP_BLUE, GOLD, WHITE], strobe_base: false, hues: 3, sat: 1.0, temp: 0.0,
        energy: (0.6, 1.0), valence: 0.6, tension: 0.5, styles: &[("party", 0.9), ("big_room", 0.8)],
        genres: &["edm", "big room", "festival", "electro house", "pop", "hardstyle"]),
    scheme!("gold_white", "Gold & white", "ゴールドと白",
        "Gold, amber and white: the anthem, the hands-up moment. Euphoric and warm; strobes in white.",
        "ゴールド、アンバー、白。アンセムの、手を挙げる瞬間。多幸感と温かさ。",
        Analogous, [GOLD, AMBER, ORANGE, WHITE], strobe_base: false, hues: 2, sat: 1.0, temp: -0.8,
        energy: (0.5, 1.0), valence: 0.9, tension: 0.1, styles: &[("big_room", 0.7), ("party", 0.7), ("club", 0.4)],
        genres: &["trance", "anthem", "big room", "house", "gospel", "disco"]),
    scheme!("crimson_gold", "Crimson & gold", "クリムゾンとゴールド",
        "Crimson against gold: regal and hot, an analogous warm pair with enough distance to chase.",
        "クリムゾン対ゴールド。華やかで熱い。チェイスできるだけ離れた暖色の組み合わせ。",
        Analogous, [CRIMSON, GOLD, SODIUM, WHITE], strobe_base: false, hues: 2, sat: 1.0, temp: -1.0,
        energy: (0.4, 1.0), valence: 0.4, tension: 0.5, styles: &[("party", 0.5), ("big_room", 0.5), ("club", 0.5)],
        genres: &["afro", "latin", "house", "funk", "dancehall"]),
    scheme!("purple_amber", "Purple & amber", "紫とアンバー",
        "Purple against amber: a softer complementary pair with real amber on the wedges. Warm-cool depth for grooves.",
        "紫対アンバー。ウェッジの本物のアンバーで作る柔らかい補色。グルーヴに温度差の奥行き。",
        Complementary, [PURPLE, AMBER, CONGO, WARM_WHITE], strobe_base: false, hues: 2, sat: 0.95, temp: 0.0,
        energy: (0.3, 0.9), valence: 0.2, tension: 0.5, styles: &[("club", 0.6), ("chill", 0.4), ("party", 0.4)],
        genres: &["house", "deep house", "garage", "breaks", "disco"]),
    // [looks] the hues no scheme led with: green and cyan (the last peak's new color can be any)
    scheme!("laser_green", "Laser green", "レーザーグリーン",
        "Green on every fixture with teal in the dips and white cuts: the laser room. Bright, raw, a jolt after reds and blues.",
        "全灯グリーン、落ちる所はティール、白で切る。レーザーの部屋。",
        Monochrome, [GREEN, TEAL, DEEP_TEAL, WHITE], strobe_base: false, hues: 2, sat: 1.0, temp: 0.3,
        energy: (0.4, 1.0), valence: 0.1, tension: 0.7, styles: &[("club", 0.6), ("party", 0.5), ("big_room", 0.5)],
        genres: &["acid", "rave", "trance", "garage", "jungle", "electro"]),
    scheme!("ice_cyan", "Ice cyan", "アイスシアン",
        "Ice cyan over deep blue, white on the hits: cold, open and very bright. A lift where violet and blue have been the room.",
        "深い青の上のアイスシアン、ヒットは白。冷たく、開けて、とても明るい。",
        Analogous, [CYAN, DEEP_BLUE, TEAL, WHITE], strobe_base: false, hues: 2, sat: 0.95, temp: 0.9,
        energy: (0.4, 1.0), valence: 0.4, tension: 0.4, styles: &[("club", 0.6), ("big_room", 0.7), ("party", 0.5)],
        genres: &["trance", "progressive", "melodic", "future", "house", "liquid"]),
];

pub fn by_id(id: &str) -> Option<&'static Scheme> {
    LIBRARY.iter().find(|s| s.id == id)
}

pub fn swatch_of(target: Color) -> Option<&'static Swatch> {
    sw::ALL.iter().find(|s| s.target == target)
}

/// The reference board's palette archetypes (data/lighting-refs/REFERENCES.md › "Palette
/// archetypes"): id, name, name (ja), and how the planner may use them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Archetype {
    /// One saturated hue, the room dark (26 % of pro frames): the default.
    MonochromeFlood,
    /// White beams / strobes only (17 %).
    WhiteArchitecture,
    /// One hue + white punctuation (10 %).
    HueWhiteKey,
    /// Red + orange/amber: the warm peak.
    AnalogousFire,
    /// Blue + UV / cyan: the cool counterpart.
    DeepCool,
    /// Red against cyan/blue: peaks only (≤ 10 % of looks).
    SignatureContrast,
    /// Near dark, one warm point.
    SingleSource,
    /// 3+ hues: rare, one or two moments a set.
    FullSpectrum,
}

impl Archetype {
    pub fn id(self) -> &'static str {
        match self {
            Archetype::MonochromeFlood => "monochrome_flood",
            Archetype::WhiteArchitecture => "white_architecture",
            Archetype::HueWhiteKey => "hue_white_key",
            Archetype::AnalogousFire => "analogous_fire",
            Archetype::DeepCool => "deep_cool",
            Archetype::SignatureContrast => "signature_contrast",
            Archetype::SingleSource => "single_source",
            Archetype::FullSpectrum => "full_spectrum",
        }
    }
    pub fn name(self) -> (&'static str, &'static str) {
        match self {
            Archetype::MonochromeFlood => ("Monochrome flood", "単色の洪水"),
            Archetype::WhiteArchitecture => ("White architecture", "白の建築"),
            Archetype::HueWhiteKey => ("Hue + white key", "色と白のキー"),
            Archetype::AnalogousFire => ("Analogous fire", "アナログの炎"),
            Archetype::DeepCool => ("Deep cool", "ディープクール"),
            Archetype::SignatureContrast => ("Signature contrast (peaks only)", "シグネチャー対比（ピークのみ）"),
            Archetype::SingleSource => ("Single source / near dark", "単一光源・暗がり"),
            Archetype::FullSpectrum => ("Full spectrum (rare)", "フルスペクトル（まれ）"),
        }
    }
    /// Only at drops (the deliberate exception): contrast pairs and full spectrum.
    pub fn peaks_only(self) -> bool {
        matches!(self, Archetype::SignatureContrast | Archetype::FullSpectrum)
    }
}

/// Which archetype a library scheme realises.
pub fn archetype(s: &Scheme) -> Archetype {
    match s.id {
        "blood_red" | "congo" | "mono_teal" | "mono_magenta" | "laser_green" | "sodium" | "ganzfeld" => Archetype::MonochromeFlood,
        "noir" | "daylight_steel" | "earned" => Archetype::WhiteArchitecture,
        "techno_rw" | "uv_punch" | "gold_white" | "cyan_white" | "amber_white" | "tungsten_red" => Archetype::HueWhiteKey,
        "fire" | "crimson_gold" | "sunset" => Archetype::AnalogousFire,
        "deep_cool" | "deep_ocean" | "ice_cyan" | "rose_violet" => Archetype::DeepCool,
        "ember" | "tungsten" | "pastel_drift" => Archetype::SingleSource,
        "festival" | "acid_uv" => Archetype::FullSpectrum,
        _ => Archetype::SignatureContrast, // ice_fire, red_blue, magenta_cyan, split_amber_teal, purple_amber
    }
}

// ------------------------------------------------------------------ parameters

/// `GenParams.scheme_params`: the user's adjustments to whatever scheme is chosen.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SchemeParams {
    /// 0..1.5: × the scheme's saturation (0.5 = halfway to white, 1 = as designed).
    pub saturation: f32,
    /// −1 warmer … +1 cooler (a temperature shift on every swatch; amber / blue on the wedges).
    pub temperature: f32,
    /// 0 = the scheme's own; else the most hues a section may use (1 drops the contrast hue).
    pub max_hues: u8,
    /// Most distinct schemes in one track (1 = one scheme throughout; 0 = by colour variety).
    pub max_schemes: u8,
}

impl Default for SchemeParams {
    fn default() -> Self {
        SchemeParams { saturation: 1.0, temperature: 0.0, max_hues: 0, max_schemes: 0 }
    }
}

impl SchemeParams {
    pub fn is_neutral(&self) -> bool {
        (self.saturation - 1.0).abs() < 1e-3 && self.temperature.abs() < 1e-3
    }
    /// Apply saturation / temperature to a realised colour (whites mostly shift temperature).
    pub fn adjust(&self, c: Color) -> Color {
        if self.is_neutral() || c == Color::BLACK {
            return c;
        }
        let f = c.to_f();
        let mut o = f;
        let s = self.saturation.clamp(0.0, 1.5);
        // desaturate: RGB toward their max (a tint), W rises with what the RGB lost
        let m = f[0].max(f[1]).max(f[2]);
        if m > 0.0 {
            for k in 0..3 {
                o[k] = (m + (f[k] - m) * s).clamp(0.0, 255.0);
            }
            if s < 1.0 && f[3] == 0.0 && (f[4] > 0.0 || f[5] > 0.0) {
                o[3] = (1.0 - s) * 0.5 * m;
            }
        }
        let t = self.temperature.clamp(-1.0, 1.0);
        // a saturated colour keeps its hue: cooling a red takes the orange out of it (blue would make it
        // pink), warming a blue leans it to violet (amber would make it mud)
        let warm = f[0] >= f[1].max(f[2]) && f[2] < 0.5 * f[0] && f[1] < 0.6 * f[0] && f[3] < 0.3 * f[0];
        let cool = f[2] >= f[0].max(f[1]) && f[0].max(f[1]) < 0.6 * f[2] && f[3] < 0.3 * f[2];
        if t > 0.0 && warm {
            o[1] *= 1.0 - 0.6 * t;
            o[4] *= 1.0 - 0.6 * t;
        } else if t < 0.0 && cool {
            o[0] = (o[0] - t * 40.0).min(255.0);
        } else if t < 0.0 {
            o[4] = (o[4] + -t * 120.0).min(255.0);
            o[0] = (o[0] + -t * 40.0).min(255.0);
            o[2] *= 1.0 + 0.5 * t;
        } else if t > 0.0 {
            o[2] = (o[2] + t * 90.0).min(255.0);
            o[4] *= 1.0 - 0.6 * t;
            o[0] *= 1.0 - 0.3 * t;
        }
        let u = |x: f32| x.round().clamp(0.0, 255.0) as u8;
        Color { r: u(o[0]), g: u(o[1]), b: u(o[2]), w: u(o[3]), a: u(o[4]), uv: u(o[5]) }
    }
}

// ------------------------------------------------------------------ show record

/// A scheme in use over a span of the show (timeline / "why" view; not read by the renderer).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SchemeSpan {
    pub start: f64,
    pub end: f64,
    pub scheme: String,
    pub why: String,
}

// ------------------------------------------------------------------ colour maths

/// What a 6-channel colour looks like as RGB (W, A, UV folded in; for hue counting and mapping).
pub fn appearance(c: &[f32; 6]) -> [f32; 3] {
    [c[0] + 0.9 * c[3] + c[4] + 0.25 * c[5], c[1] + 0.9 * c[3] + 0.55 * c[4], c[2] + 0.85 * c[3] + 0.6 * c[5]]
}

/// (hue 0..1, saturation 0..1, value 0..max) of an RGB triple.
pub fn hsv(rgb: [f32; 3]) -> (f32, f32, f32) {
    let [r, g, b] = rgb;
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let d = mx - mn;
    let h = if d <= 1e-6 {
        0.0
    } else if mx == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if mx == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    (h, if mx > 0.0 { d / mx } else { 0.0 }, mx)
}

/// Hue family of a look colour: None = dark, Some(12) = white / tint, else 12 hue sectors (30°).
pub fn hue_family(c: &[f32; 6]) -> Option<u8> {
    let (h, s, v) = hsv(appearance(c));
    if v < 8.0 {
        return None;
    }
    if s < 0.35 {
        return Some(12);
    }
    Some(((h * 12.0 + 0.5) as u8) % 12)
}

/// Hue distance in degrees (0..180).
pub fn hue_deg(a: Color, b: Color) -> f32 {
    let (ha, sa, _) = hsv(appearance(&a.to_f()));
    let (hb, sb, _) = hsv(appearance(&b.to_f()));
    if sa < 0.3 || sb < 0.3 {
        return 0.0;
    }
    let d = (ha - hb).rem_euclid(1.0);
    d.min(1.0 - d) * 360.0
}

// ------------------------------------------------------------------ live: remap to a scheme

/// Per fixture, a scheme's [base, contrast, accent, punct] as that fixture makes them.
pub type Realised = [[f32; 6]; 4];

/// Realise `s` for a fixture: wedge recipes where it has amber / UV / white emitters, else bar (RGB).
pub fn realise_for(s: &Scheme, f: &crate::venue::Fixture, p: &SchemeParams) -> Realised {
    use crate::venue::ChannelKind as K;
    let full = f.has(K::Amber) || f.has(K::Uv) || f.has(K::White);
    let pick = |w: Swatch| p.adjust(if full { w.wedge } else { w.bar }).to_f();
    [pick(s.base), pick(s.contrast), pick(s.accent), pick(s.punct)]
}

/// The live Scheme override: keep the look's intensity and pattern, swap its colour for the
/// scheme's. Whites / tints → punctuation; saturated colours by hue sector → base / contrast /
/// accent (so a two-colour chase stays two colours when the scheme has two), monochrome → base.
pub fn remap(look: &Look, s: &Scheme, r: &Realised) -> [f32; 6] {
    let (h, sat, v) = hsv(appearance(&look.color));
    if v < 1.0 {
        return look.color;
    }
    if sat < 0.3 {
        return r[3];
    }
    let roles: &[usize] = match s.hues {
        0 => &[3],
        1 => &[0],
        2 => &[0, 1],
        _ => &[0, 1, 2],
    };
    let k = roles.len();
    // warm colours land in the first sector (two roles: 300°–120° | 120°–300°; three: thirds from 330°)
    let x = (h + (if k == 2 { 60.0 } else { 30.0 }) / 360.0).rem_euclid(1.0);
    let i = ((x * k as f32) as usize).min(k - 1);
    r[roles[i]]
}

/// Fill a live Scheme override's per-fixture recipes for `venue` (no-op for other kinds).
pub fn realise_override(k: &mut crate::live::OverrideKind, venue: &crate::venue::Venue) {
    if let crate::live::OverrideKind::Scheme { scheme, params, realised } = k {
        let p = params.clone().unwrap_or_default();
        *realised = match by_id(scheme) {
            Some(s) => venue.fixtures.iter().map(|f| realise_for(s, f, &p)).collect(),
            None => vec![],
        };
    }
}

/// Number of distinct hue families in a list of colours (whites count as one).
pub fn hue_count(cols: &[Color]) -> usize {
    let mut seen = [false; 13];
    for c in cols {
        if let Some(f) = hue_family(&c.to_f()) {
            seen[f as usize] = true;
        }
    }
    seen.iter().filter(|x| **x).count()
}

/// `schemes.catalog` for the app: schemes with swatches (target colours for the picker), kinds,
/// summaries and the affinity row.
pub fn catalog() -> serde_json::Value {
    let swj = |s: &Swatch| serde_json::json!({"id": s.id, "name": s.name, "name_ja": s.name_ja, "rgb": [s.target.r, s.target.g, s.target.b]});
    let list: Vec<_> = LIBRARY
        .iter()
        .map(|s| {
            let aff: Vec<_> = affinity::EFFECTS
                .iter()
                .map(|e| {
                    let (score, why) = affinity::affinity(s, *e);
                    serde_json::json!({"effect": e.id(), "score": (score * 100.0).round() / 100.0, "why": why})
                })
                .collect();
            serde_json::json!({
                "id": s.id, "name": s.name, "name_ja": s.name_ja, "summary": s.summary, "summary_ja": s.summary_ja,
                "kind": s.kind.name(), "hues": s.hues, "temperature": s.temperature, "saturation": s.saturation,
                "explicit_only": s.explicit_only,
                "archetype": archetype(s).id(), "archetype_name": archetype(s).name().0, "archetype_name_ja": archetype(s).name().1,
                "base": swj(&s.base), "contrast": swj(&s.contrast), "accent": swj(&s.accent), "punct": swj(&s.punct),
                "affinity": aff,
            })
        })
        .collect();
    serde_json::json!({"schemes": list, "effects": affinity::EFFECTS.iter().map(|e| serde_json::json!({"id": e.id(), "name": e.name()})).collect::<Vec<_>>()})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_is_well_formed() {
        assert!(LIBRARY.len() >= 20 && LIBRARY.len() <= 35);
        for (i, a) in sw::ALL.iter().enumerate() {
            for b in &sw::ALL[i + 1..] {
                assert_ne!(a.target, b.target, "{} / {}: targets must be unique", a.id, b.id);
                assert_ne!(a.id, b.id);
            }
            // bars are RGB only
            assert!(a.bar.w == 0 && a.bar.a == 0 && a.bar.uv == 0, "{}", a.id);
        }
        for (i, s) in LIBRARY.iter().enumerate() {
            assert!(LIBRARY[i + 1..].iter().all(|t| t.id != s.id), "{}", s.id);
            let chroma: Vec<Color> = [s.base, s.contrast, s.accent].iter().map(|w| w.target).filter(|c| hue_family(&c.to_f()) != Some(12)).collect();
            let fams = hue_count(&chroma);
            // the declared hue limit holds (neighbouring 30° sectors of one hue may count twice)
            assert!(fams <= (s.hues as usize + 1).max(1), "{}: {fams} hue families for {} hues", s.id, s.hues);
        }
    }

    #[test]
    fn real_emitters_for_the_hard_colours() {
        assert!(sw::SODIUM.wedge.a == 255 && sw::SODIUM.wedge.g < 40, "sodium from the amber die");
        assert!(sw::UV.wedge.uv == 255 && sw::UV.wedge.b > 100, "UV from the U channel, over a violet the eye sees (the UV die alone is a dark wedge)");
        assert!(sw::CONGO.wedge.uv > 100, "congo: UV under the blue");
        assert!(sw::RED.wedge.a == 0 && sw::RED.wedge.g == 0, "true red: no amber");
        assert!(sw::WARM_WHITE.wedge.w > 0 && sw::WARM_WHITE.wedge.a > 0 && sw::WARM_WHITE.wedge.r == 0);
    }

    #[test]
    fn remap_keeps_two_colour_chases_two_colours() {
        let s = by_id("ice_fire").unwrap();
        let r: Realised = [s.base.wedge.to_f(), s.contrast.wedge.to_f(), s.accent.wedge.to_f(), s.punct.wedge.to_f()];
        let look = |c: Color| Look { color: c.to_f(), intensity: 1.0 };
        let a = remap(&look(Color::rgb(255, 0, 200)), s, &r); // magenta
        let b = remap(&look(Color::rgb(0, 255, 160)), s, &r); // teal
        assert_ne!(a, b);
        assert_eq!(remap(&look(Color::WHITE), s, &r), r[3]);
        let m = by_id("blood_red").unwrap();
        let rm: Realised = [m.base.wedge.to_f(), m.contrast.wedge.to_f(), m.accent.wedge.to_f(), m.punct.wedge.to_f()];
        assert_eq!(remap(&look(Color::rgb(0, 40, 255)), m, &rm), rm[0], "monochrome: everything → base");
    }
}
