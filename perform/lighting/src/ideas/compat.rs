//! [ideas] Which ideas work together: a symmetric idea × idea table of pairings, conflicts and
//! redundancies, each with its reason (EN / JA). Pairs that aren't listed are neutral.
//!
//! - **Pair**: the two make one gesture together (a bonus when choosing, and the "pairs with …" in
//!   the why).
//! - **Conflict**: they fight over the same fixtures, the same seconds or the same perceptual
//!   condition; Auto never picks both, and "+" only offers ideas that don't conflict with the picks.
//! - **Redundant**: they say the same thing (usually: they claim the same kind of passage); one is
//!   enough per track, so the second isn't picked (it may still be added by hand).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rel {
    Pair,
    Conflict,
    Redundant,
}

impl Rel {
    pub fn id(self) -> &'static str {
        match self {
            Rel::Pair => "pair",
            Rel::Conflict => "conflict",
            Rel::Redundant => "redundant",
        }
    }
}

/// (a, b, relation, reason, reason in Japanese).
pub const TABLE: &[(&str, &str, Rel, &str, &str)] = &[
    // ---- pairs
    ("listening_dark", "pianissimo", Rel::Pair, "one arc of restraint: the first drop whispers, the lead after the peak gets darkness, the last drop has full level", "抑制の一つの弧：最初のドロップはささやき、ピーク後のリードは暗闇、最後のドロップは全開"),
    ("earned_colour", "unfurl", Rel::Pair, "the rig is revealed in white first and colour comes later: two stages of earning", "まず白でリグが現れ、色は後から：二段階で勝ち取る"),
    ("earned_colour", "single_source", Rel::Pair, "the room opens on one warm light; colour is the last thing given", "部屋は暖かい 1 灯で始まり、色は最後に与えられる"),
    ("earned_colour", "pianissimo", Rel::Pair, "white and held back until the biggest drop: everything is saved for one moment", "最大のドロップまで白く抑える：すべてを一瞬のために取っておく"),
    ("compression", "zoetrope", Rel::Pair, "the build closes to a slit and the hard drop answers with flashes", "ビルドは細いスリットへ閉じ、ハードなドロップがフラッシュで応える"),
    ("freeze", "zoetrope", Rel::Pair, "both stop time: a frozen frame in the gap, a stutter on the hits", "どちらも時間を止める：ブレイクで静止、ヒットでスタッター"),
    ("leitmotif", "emotional_temperature", Rel::Pair, "returns keep their look and the harmony tints it: recognisable but alive", "戻ってきた部分は同じルック、和声が色味を変える：わかるのに生きている"),
    ("slow_sheet", "unfurl", Rel::Pair, "a slow band in the quiet intro, then the rig unfolds when the beat enters", "静かなイントロでゆっくりした帯、ビートが入るとリグが開く"),
    ("timbre_light", "compression", Rel::Pair, "the riser's noise becomes grain while the build closes in", "ライザーのノイズが粒子になり、同時にビルドが閉じていく"),
    ("single_source", "listening_dark", Rel::Pair, "the track opens and pauses on almost nothing, so the darkness reads as intended", "曲がほぼ何もない状態で始まり止まるので、暗闇が意図として伝わる"),
    ("physics_body", "leitmotif", Rel::Pair, "the groove's body of light comes back with its music", "グルーヴの光の塊が、その音楽と一緒に戻ってくる"),
    // ---- conflicts
    ("physics_body", "data_scroll", Rel::Conflict, "two motion languages on the same wedges through the same grooves: pick one per track", "同じグルーヴで同じウェッジに二つの動きの言語：曲ごとにどちらか一つ"),
    ("afterimage", "timbre_light", Rel::Conflict, "Afterimage needs 20 s or more of unchanging colour before the drop; Timbre Light moves the colour temperature through the build", "残像にはドロップ前に 20 秒以上変わらない色が必要。音色の光はビルド中に色温度を動かす"),
    ("afterimage", "compression", Rel::Conflict, "Compression closes the build that Afterimage holds as one still colour field", "残像が静止した色面として保つビルドを、コンプレッションが閉じてしまう"),
    ("afterimage", "earned_colour", Rel::Conflict, "Afterimage shows the drop's colour 30 s early; Earned Colour wants it new at the drop", "残像はドロップの色を 30 秒前に見せる。色は勝ち取るものはドロップで初めて見せたい"),
    ("contrast", "ganzfeld", Rel::Conflict, "Ganzfeld wants one uniform field; Contrast needs fixed grey bars against a coloured surround", "ガンツフェルトは均一な一色の場、同時対比は色の周囲に固定のグレーのバーが必要"),
    ("contrast", "earned_colour", Rel::Conflict, "Contrast needs saturated surrounds in the verses; Earned Colour keeps them white", "同時対比はヴァースに鮮やかな周囲色が必要。色は勝ち取るものはそこを白のままにする"),
    ("ganzfeld", "earned_colour", Rel::Conflict, "Ganzfeld drifts the hue through the quiet passages, which must stay white before the earn point", "ガンツフェルトは静かな部分で色相を漂わせるが、色が現れるまではそこは白のまま"),
    ("zoetrope", "pianissimo", Rel::Conflict, "full white flashes on a held-back drop break its whisper", "抑えたドロップに全開の白フラッシュはささやきを壊す"),
    // ---- redundant
    ("slow_sheet", "single_source", Rel::Redundant, "both take the quiet intro or break; one look for the quiet parts is enough", "どちらも静かなイントロやブレイクを使う。静かな部分のルックは一つで十分"),
    ("slow_sheet", "ganzfeld", Rel::Redundant, "both are the slow look for the quiet passages", "どちらも静かな部分のためのゆっくりしたルック"),
    ("single_source", "ganzfeld", Rel::Redundant, "both are the look for the quiet passages", "どちらも静かな部分のためのルック"),
    ("ganzfeld", "listening_dark", Rel::Redundant, "both are the quiet-passage signature: one reads as intent, two as a habit", "どちらも静かな部分のシグネチャー。一つなら意図、二つなら癖に見える"),
    ("note_lights", "single_source", Rel::Redundant, "both claim the kick-less sections (Note Lights takes them first)", "どちらもキックのないセクションを使う（ノートライトが先に取る）"),
    ("note_lights", "slow_sheet", Rel::Redundant, "both claim the kick-less sections (Note Lights takes them first)", "どちらもキックのないセクションを使う（ノートライトが先に取る）"),
    ("emotional_temperature", "earned_colour", Rel::Redundant, "before the earn point there's no hue to tint: Earned Colour already sets the temperature with whites", "色が現れるまでは色味を変える色相がない。色は勝ち取るものが白で色温度を決めている"),
];

/// The relation between two ideas (either order), with its reason (EN, JA).
pub fn rel(a: &str, b: &str) -> Option<(Rel, &'static str, &'static str)> {
    TABLE.iter().find(|(x, y, ..)| (*x == a && *y == b) || (*x == b && *y == a)).map(|(_, _, r, en, ja)| (*r, *en, *ja)).or_else(|| crate::spatial::ideas::rel(a, b)).or_else(|| crate::accents::rel(a, b)) // [spatial] [accents]
}

/// The table as JSON rows (for the UI / docs).
pub fn rows() -> Vec<serde_json::Value> {
    TABLE.iter().chain(crate::spatial::ideas::TABLE.iter()).chain(crate::accents::TABLE.iter()).map(|(a, b, r, en, ja)| serde_json::json!({ "a": a, "b": b, "rel": r.id(), "why": en, "why_ja": ja })).collect()
}
