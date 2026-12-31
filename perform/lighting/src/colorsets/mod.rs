//! [colorsets] Colour sets: a global colour theme for the night (perform/LIGHTING_COLORSETS.md).
//!
//! A [`ColorSet`] ("Saturday club") holds a few [`ColorTheme`]s ("Green", "Blue", "Red"), each an
//! ordered list of colours: the first leads (the room colour), the next is the contrast, the rest
//! accents. White is always allowed as punctuation (strobes, hits), whether the theme lists it or
//! not. While a set is active, one of its themes is the night's theme: every show plays in its
//! colours, and switching theme crossfades every deck to that variant of its show.
//!
//! - Colours are sRGB; each becomes an [`Ink`]: the recipe per fixture type, the same way the
//!   scheme library's swatches do it (`schemes::Swatch`): amber for orange / gold, UV under
//!   violets, the white emitter for whites and tints on the RGBWA+UV wedges; plain RGB on bars.
//! - Generation ([`store::generate_variants`]): the plan is made once from the music as always;
//!   a themed variant emits the same plan with the theme's inks in place of the scheme's swatches
//!   (`schemes::plan::SchemePlan::finish`): base → the theme's first colour, contrast → second,
//!   accent → third, shifted by one for a section the planner gave its own (drop / breakdown)
//!   scheme, so the music still decides which theme colour leads. [`lock`] then maps whatever a
//!   pass wrote outside the scheme's roles.
//! - Any other show (edited, imported, autoloop, made before colour sets): [`derive`] recolours its
//!   cues: its most used hue family becomes the theme's first colour, the next the second, …;
//!   whites stay white; levels, timing and effects are untouched.
//! - [`store`] keeps the variants beside the show (gzip, stamped with the show's fingerprint and
//!   the theme's colours); [`live`] is the renderer's side: the active theme picks which prepared
//!   variant a deck plays (no per-frame colour work) and crossfades on a switch.

pub mod live;
pub mod store;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::schemes::{appearance, hsv, sw, swatch_of, Swatch};
use crate::show::{Color, Show};
use crate::venue::{ChannelKind, Venue};

/// One theme: a name and 1–6 colours, the first leading.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ColorTheme {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// sRGB, in order of importance.
    #[serde(default)]
    pub colors: Vec<[u8; 3]>,
}

/// A colour set: the themes one night moves between.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ColorSet {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub themes: Vec<ColorTheme>,
}

/// Most themes in a set (1–8 slots in the global Show Palette) and colours in a theme.
pub const MAX_THEMES: usize = 8;
pub const MAX_COLORS: usize = 6;

impl ColorTheme {
    /// What a variant is keyed by: the colours (renaming a theme keeps its variants; changing a
    /// colour makes new ones).
    pub fn key(&self) -> String {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for c in &self.colors {
            for b in c {
                h = (h ^ *b as u64).wrapping_mul(0x100_0000_01b3);
            }
            h = (h ^ 0xff).wrapping_mul(0x100_0000_01b3);
        }
        format!("{h:016x}")
    }
}

/// The default global Show Palette shipped on first use: 6 iconic 2-colour (main + secondary)
/// Dog Blood / Justice club pairs (up to [`MAX_THEMES`] = 8 slots; edit, add or delete freely).
pub fn example() -> ColorSet {
    let t = |id: &str, name: &str, colors: &[[u8; 3]]| ColorTheme { id: id.into(), name: name.into(), colors: colors.to_vec() };
    ColorSet {
        id: "club_palette".into(),
        name: "Club Palette".into(),
        themes: vec![
            t("crimson_white", "Crimson + White", &[[0xE6, 0x19, 0x2E], [0xFF, 0xFF, 0xFF]]),
            t("gold_warm_white", "Gold + Warm White", &[[0xF5, 0xA6, 0x23], [0xFF, 0xF1, 0xD6]]),
            t("acid_green_white", "Acid Green + White", &[[0x28, 0xE6, 0x3C], [0xFF, 0xFF, 0xFF]]),
            t("cobalt_ice", "Electric Cobalt + Ice", &[[0x24, 0x58, 0xFF], [0xA8, 0xE6, 0xFF]]),
            t("deep_red_amber", "Deep Red + Amber", &[[0xD4, 0x11, 0x1E], [0xFF, 0x98, 0x1A]]),
            t("uv_violet_cyan", "UV Violet + Cyan", &[[0x8C, 0x3D, 0xFF], [0x2C, 0xE6, 0xFF]]),
        ],
    }
}

/// What a themed variant says about itself (`Show::theme`; absent on every other show).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ThemeInfo {
    pub set: String,
    #[serde(default)]
    pub set_name: String,
    pub theme: String,
    #[serde(default)]
    pub theme_name: String,
    /// [`ColorTheme::key`] of the colours it was made with.
    pub key: String,
    /// Fingerprint of the show it is the variant of (`energy::store::fingerprint`).
    #[serde(default)]
    pub of: String,
    /// true = recoloured from the show's cues ([`derive`]); false = generated from the plan.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub derived: bool,
    /// The venue a derived variant resolved its fixture groups against ("" = by group name).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub venue: String,
}

impl ThemeInfo {
    /// The "why" line: "Colour set Saturday club · theme Green · generated with the show".
    pub fn why(&self) -> String {
        let how = if self.derived { "recoloured from the show's own colours (its most used colour → the theme's first)" } else { "generated with the show: the plan's colour roles in the theme's colours" };
        format!("Colour set {} · theme {} · {how}", if self.set_name.is_empty() { &self.set } else { &self.set_name }, if self.theme_name.is_empty() { &self.theme } else { &self.theme_name })
    }
}

// ------------------------------------------------------------------ inks

/// One theme colour as the rig makes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink {
    /// The colour asked for (sRGB).
    pub target: Color,
    /// RGBWA+UV wedge recipe.
    pub wedge: Color,
    /// RGB bar recipe.
    pub bar: Color,
}

fn u(x: f32) -> u8 {
    x.round().clamp(0.0, 255.0) as u8
}

/// The recipe for an sRGB colour: the library's own swatch when it is (nearly) one of them,
/// else the same rules worked out (amber die for orange → gold, UV under violet, the white die
/// carrying whites and the white part of tints; bars are the colour's RGB).
pub fn ink(rgb: [u8; 3]) -> Ink {
    let target = Color::rgb(rgb[0], rgb[1], rgb[2]);
    if let Some(pc) = crate::schemes::pool::near_rgb(rgb, 4.0) {
        return Ink { target, wedge: pc.swatch.wedge, bar: pc.swatch.bar };
    }
    let d = |s: &Swatch| {
        let t = s.target;
        let (a, b, c) = (t.r as f32 - rgb[0] as f32, t.g as f32 - rgb[1] as f32, t.b as f32 - rgb[2] as f32);
        (a * a + b * b + c * c).sqrt()
    };
    if let Some(s) = sw::ALL.iter().min_by(|x, y| d(x).total_cmp(&d(y))).filter(|s| d(s) <= 20.0) {
        return Ink { target, wedge: s.wedge, bar: s.bar };
    }
    let f = [rgb[0] as f32, rgb[1] as f32, rgb[2] as f32];
    let (h, s, v) = hsv(f);
    let deg = h * 360.0;
    if s < WHITE_SAT {
        // a white: the white die, warmed with amber or cooled with blue
        let warm = (f[0] - f[2]) / 255.0;
        let wedge = Color { r: 0, g: 0, b: u((-warm).max(0.0) * v * 1.5), w: u(v), a: u(warm.max(0.0) * v * 1.4), uv: 0 };
        return Ink { target, wedge, bar: target };
    }
    let m = f[0].min(f[1]).min(f[2]);
    let mut c = [f[0] - m, f[1] - m, f[2] - m];
    let w = m * 0.8;
    let mut a = 0.0;
    let mut uv = 0.0;
    let mut bar = f;
    if (10.0..=60.0).contains(&deg) {
        // orange → gold: the amber die, not red + green
        a = (c[1] * 1.6).min(255.0);
        c[1] *= 0.4;
        bar[1] *= 0.9;
    } else if (245.0..=300.0).contains(&deg) {
        // violet / purple: UV under the blue
        uv = (c[2] * 0.6).min(255.0);
    }
    // the white die carries the tint's white part; keep the hue's own level
    let wedge = Color { r: u(c[0] + m * 0.15), g: u(c[1] + m * 0.15), b: u(c[2] + m * 0.15), w: u(w), a: u(a), uv: u(uv) };
    Ink { target, wedge, bar: Color::rgb(u(bar[0]), u(bar[1]), u(bar[2])) }
}

/// What a recipe looks like (sRGB, scaled to full): the editor's preview of the wedge.
pub fn looks_like(c: Color) -> [u8; 3] {
    let a = appearance(&c.to_f());
    let m = a[0].max(a[1]).max(a[2]);
    if m <= 0.0 {
        return [0, 0, 0];
    }
    let k = 255.0 / m;
    [u(a[0] * k), u(a[1] * k), u(a[2] * k)]
}

/// Is this a white (or a near-white tint) rather than a hue?
pub fn is_white(rgb: [u8; 3]) -> bool {
    hsv([rgb[0] as f32, rgb[1] as f32, rgb[2] as f32]).1 < WHITE_SAT
}

/// Below this saturation a colour is a white (warm or cool), as `schemes::hue_family` counts it.
const WHITE_SAT: f32 = 0.3;

/// A theme as the rig makes it: its hues in order and its white.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub chroma: Vec<Ink>,
    pub white: Ink,
}

impl Palette {
    pub fn of(t: &ColorTheme) -> Palette {
        let mut chroma = vec![];
        let mut white = None;
        for c in t.colors.iter().take(MAX_COLORS * 2) {
            if is_white(*c) {
                white.get_or_insert_with(|| ink(*c));
            } else if !chroma.iter().any(|x: &Ink| x.target == Color::rgb(c[0], c[1], c[2])) {
                chroma.push(ink(*c));
            }
        }
        let white = white.unwrap_or(Ink { target: Color::WHITE, wedge: sw::WHITE.wedge, bar: sw::WHITE.bar });
        if chroma.is_empty() {
            chroma.push(white); // an all-white theme: whites throughout
        }
        Palette { chroma, white }
    }
    /// The `i`-th hue (cycling).
    pub fn hue(&self, i: usize) -> &Ink {
        &self.chroma[i % self.chroma.len()]
    }
    /// Every colour the theme may put on a fixture (all roles), plus black.
    pub fn allowed(&self) -> Vec<Color> {
        let mut v = vec![Color::BLACK];
        for k in self.chroma.iter().chain(std::iter::once(&self.white)) {
            for r in [Role::Wedge, Role::Bar, Role::Both] {
                v.push(k.on(r));
            }
        }
        v
    }
}

/// Which recipe a cue gets: by the fixtures its group drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Wedge,
    Bar,
    /// A cue on every fixture: the bar's RGB plus the wedge's extra emitters (as `schemes::plan`).
    Both,
}

impl Ink {
    pub fn on(&self, r: Role) -> Color {
        match r {
            Role::Wedge => self.wedge,
            Role::Bar => self.bar,
            Role::Both => Color { w: self.wedge.w, a: self.wedge.a, uv: self.wedge.uv, ..self.bar },
        }
    }
}

/// A group's role: by the venue's fixtures when there is one (SoundSwitch imports name fixtures),
/// else by the generator's group names.
pub fn group_role(group: &str, primary: &str, secondary: &str, venue: Option<&Venue>) -> Role {
    if let Some(v) = venue {
        let fx = v.resolve_group(group);
        if !fx.is_empty() {
            let full = |i: &usize| v.fixtures.get(*i).is_some_and(|f| f.has(ChannelKind::Amber) || f.has(ChannelKind::Uv) || f.has(ChannelKind::White));
            let n = fx.iter().filter(|i| full(i)).count();
            return if n == fx.len() {
                Role::Wedge
            } else if n == 0 {
                Role::Bar
            } else {
                Role::Both
            };
        }
    }
    if group == primary || group.starts_with("fixture:") {
        Role::Wedge
    } else if group == secondary {
        Role::Bar
    } else {
        Role::Both
    }
}

// ------------------------------------------------------------------ the mapping

fn maxc(c: Color) -> u8 {
    c.r.max(c.g).max(c.b).max(c.w).max(c.a).max(c.uv)
}

/// `c` × k (k ≤ 1): a theme colour at a lower level.
fn scaled(c: Color, k: f32) -> Color {
    if k >= 0.999 {
        return c;
    }
    let s = |x: u8| u(x as f32 * k);
    Color { r: s(c.r), g: s(c.g), b: s(c.b), w: s(c.w), a: s(c.a), uv: s(c.uv) }
}

/// Hue family of a colour as the rig shows it (None = dark, Some(12) = white / tint).
fn family(c: Color) -> Option<u8> {
    crate::schemes::hue_family(&c.to_f())
}

/// How a show's colours map onto a theme: hue family → index into the theme's hues.
#[derive(Clone, Debug)]
pub struct Mapping {
    pub pal: Palette,
    by_family: [usize; 12],
    allowed: Vec<Color>,
}

impl Mapping {
    /// Rank the show's hue families by how much light they make (level × duration): the most used
    /// becomes the theme's first colour, the next its second, …; families past the theme's count
    /// take the theme hue nearest to them after the same rotation that took the first onto the first.
    pub fn for_show(show: &Show, pal: Palette) -> Mapping {
        let mut w = [0f64; 12];
        for tr in &show.tracks {
            for c in &tr.cues {
                let len = (c.end - c.start).max(0.0);
                let lvl = c.intensity.max(c.intensity_to.unwrap_or(0.0)) as f64;
                if let Some(f) = family(c.color).filter(|f| *f < 12) {
                    w[f as usize] += len * lvl;
                } else if let Some(e) = &c.effect {
                    if let Ok(v) = serde_json::to_value(e) {
                        let mut eff_cols = Vec::new();
                        each_color(&v, &mut |x| eff_cols.push(x));
                        if !eff_cols.is_empty() {
                            let share = len * lvl / eff_cols.len() as f64;
                            for col in eff_cols {
                                if let Some(f) = family(col).filter(|f| *f < 12) {
                                    w[f as usize] += share;
                                }
                            }
                        }
                    }
                }
            }
        }
        Self::from_weights(w, pal)
    }

    fn from_weights(w: [f64; 12], pal: Palette) -> Mapping {
        let mut order: Vec<usize> = (0..12).filter(|f| w[*f] > 0.0).collect();
        order.sort_by(|a, b| w[*b].total_cmp(&w[*a]).then(a.cmp(b)));
        let n = pal.chroma.len();
        let mut by_family = [usize::MAX; 12];
        for (r, f) in order.iter().enumerate().take(n) {
            by_family[*f] = r;
        }
        let hue_of = |k: &Ink| hsv(appearance(&k.target.to_f())).0 * 12.0;
        let rot = order.first().map(|f| hue_of(&pal.chroma[0]) - *f as f32).unwrap_or(0.0);
        for (f, slot) in by_family.iter_mut().enumerate() {
            if *slot != usize::MAX {
                continue;
            }
            let h = (f as f32 + rot).rem_euclid(12.0);
            let dist = |k: &Ink| {
                let d = (hue_of(k) - h).rem_euclid(12.0);
                d.min(12.0 - d)
            };
            *slot = (0..n).min_by(|a, b| dist(&pal.chroma[*a]).total_cmp(&dist(&pal.chroma[*b]))).unwrap_or(0);
        }
        let allowed = pal.allowed();
        Mapping { pal, by_family, allowed }
    }

    /// A colour in the theme for a fixture of role `r`: kept when it already is one, black stays
    /// black, whites → the theme's white, hues by family; the level (brightest emitter) is kept.
    pub fn map(&self, c: Color, r: Role) -> Color {
        let m = maxc(c);
        if m < 6 || self.allowed.contains(&c) {
            return c;
        }
        let ink = match family(c) {
            None => return c,
            Some(12) => &self.pal.white,
            Some(f) => self.pal.hue(self.by_family[f as usize]),
        };
        let out = ink.on(r);
        let k = (m as f32 / maxc(out).max(1) as f32).min(1.0);
        // a colour a little dimmer than full is the full colour (no near-misses from rounding)
        scaled(out, if k > 0.9 { 1.0 } else { k })
    }
}

/// Call `f` on every colour inside an effect's JSON (any object with r, g, b and nothing else
/// but w / a / uv).
fn each_color(v: &Value, f: &mut dyn FnMut(Color)) {
    match v {
        Value::Object(o) => {
            if let Some(c) = as_color(o) {
                f(c);
                return;
            }
            for x in o.values() {
                each_color(x, f);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| each_color(x, f)),
        _ => {}
    }
}

fn as_color(o: &serde_json::Map<String, Value>) -> Option<Color> {
    if !(o.contains_key("r") && o.contains_key("g") && o.contains_key("b")) || o.keys().any(|k| !matches!(k.as_str(), "r" | "g" | "b" | "w" | "a" | "uv")) {
        return None;
    }
    serde_json::from_value(Value::Object(o.clone())).ok()
}

fn map_value(v: &mut Value, f: &dyn Fn(Color, bool) -> Color, bar: bool) {
    match v {
        Value::Object(o) => {
            if let Some(c) = as_color(o) {
                if let Ok(n) = serde_json::to_value(f(c, bar)) {
                    *v = n;
                }
                return;
            }
            // pixel bars are RGB: their colours are bar recipes whatever group they are in
            let bar = bar || o.get("type").and_then(|t| t.as_str()) == Some("pixel");
            for x in o.values_mut() {
                map_value(x, f, bar);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| map_value(x, f, bar)),
        _ => {}
    }
}

/// Recolour every cue of `show` into the theme (`roles` per track): cue colours, fades, and every
/// colour inside effects; a rainbow becomes a chase through the theme's hues, a pixel pattern
/// without colours gets them; a generated build keeps the theme's colours (no wash to white). Levels,
/// timing and effects stay. Idempotent.
pub fn lock(show: &mut Show, m: &Mapping, roles: &[Role]) {
    for (ti, tr) in show.tracks.iter_mut().enumerate() {
        let r = roles.get(ti).copied().unwrap_or(Role::Both);
        for c in tr.cues.iter_mut() {
            c.color = m.map(c.color, r);
            if let Some(t) = c.color_to {
                c.color_to = Some(m.map(t, r));
            }
            match &mut c.effect {
                None => {}
                Some(crate::show::Effect::Rainbow { cycle_beats, spread }) => {
                    let n = m.pal.chroma.len().max(1);
                    let colors: Vec<Color> = m.pal.chroma.iter().map(|k| k.on(r)).collect();
                    c.effect = Some(crate::show::Effect::Chase { colors, step_beats: (*cycle_beats / n as f32).max(0.25), spread: if *spread < 0.15 { 0.0 } else { 1.0 }, direction: Default::default(), fade: 0.6 });
                }
                Some(crate::show::Effect::Pixel(fx)) if fx.colors.is_empty() => {
                    fx.colors = m.pal.chroma.iter().take(4).map(|k| k.bar).collect();
                    for x in fx.colors.iter_mut() {
                        *x = m.map(*x, Role::Bar);
                    }
                }
                Some(e) => {
                    let Ok(mut v) = serde_json::to_value(&*e) else { continue };
                    map_value(&mut v, &|col, bar| m.map(col, if bar { Role::Bar } else { r }), false);
                    if let Ok(n) = serde_json::from_value(v) {
                        *e = n;
                    }
                }
            }
            // a generated build's wash to white would turn the theme's colour into a pastel (red →
            // pink): a theme holds its colours, white stays punctuation (the strobe flashes, the hit)
            if let Some(crate::show::Effect::Build(bp)) = &mut c.effect {
                if !bp.user {
                    bp.desaturate = 0.0;
                }
            }
        }
    }
}

/// The roles of a show's tracks (group names from the show's own parameters when it has them).
pub fn roles_of(show: &Show, venue: Option<&Venue>) -> Vec<Role> {
    let p = show.params.as_ref().and_then(|v| serde_json::from_value::<crate::generate::GenParams>(v.clone()).ok()).unwrap_or_default();
    show.tracks.iter().map(|t| group_role(&t.group, &p.primary_group, &p.secondary_group, venue)).collect()
}

/// The themed variant of any show from its cues alone (edited, imported, autoloop, or no
/// analysis): see [`Mapping::for_show`]. The variant is stamped with `set` / theme; `of` is left to
/// the store.
pub fn derive(show: &Show, set: &ColorSet, theme: &ColorTheme, venue: Option<&Venue>) -> Show {
    let mut out = show.clone();
    let m = Mapping::for_show(show, Palette::of(theme));
    let roles = roles_of(show, venue);
    lock(&mut out, &m, &roles);
    out.theme = Some(ThemeInfo {
        set: set.id.clone(),
        set_name: set.name.clone(),
        theme: theme.id.clone(),
        theme_name: theme.name.clone(),
        key: theme.key(),
        of: String::new(),
        derived: true,
        venue: venue.map(|v| v.name.clone()).unwrap_or_default(),
    });
    out
}

/// Colours in `show` that are not the theme's (for the tests and the "why"): each as
/// "track/cue: colour". Black, the theme's inks on any role, and dimmer copies of them pass.
pub fn outside(show: &Show, theme: &ColorTheme) -> Vec<String> {
    let allowed = Palette::of(theme).allowed();
    let ok = |c: Color| {
        let m = maxc(c);
        m < 6 || allowed.iter().any(|a| {
            let k = m as f32 / maxc(*a).max(1) as f32;
            k <= 1.001 && {
                let s = scaled(*a, k);
                [s.r as i32 - c.r as i32, s.g as i32 - c.g as i32, s.b as i32 - c.b as i32, s.w as i32 - c.w as i32, s.a as i32 - c.a as i32, s.uv as i32 - c.uv as i32].iter().all(|d| d.abs() <= 2)
            }
        })
    };
    let mut bad = vec![];
    for tr in &show.tracks {
        for (ci, c) in tr.cues.iter().enumerate() {
            let mut cols = vec![c.color];
            cols.extend(c.color_to);
            if let Some(e) = &c.effect {
                if matches!(e, crate::show::Effect::Rainbow { .. }) {
                    bad.push(format!("{}/{ci}: rainbow", tr.group));
                }
                if let Ok(v) = serde_json::to_value(e) {
                    each_color(&v, &mut |x| cols.push(x));
                }
            }
            for x in cols {
                if !ok(x) {
                    bad.push(format!("{}/{ci}: {x:?}", tr.group));
                }
            }
        }
    }
    bad
}

/// Generation: the theme ink for a scheme swatch in the planner's role, or None (left to [`lock`]).
/// `ord` = which of the track's schemes this section plays (0 = home, 1 = the drop's, 2 = a
/// breakdown's): the theme's first colour always leads; the contrast and accents move one colour
/// along for each, so the drop still changes colour.
pub fn for_role(t: Color, s: &crate::schemes::Scheme, ord: usize, pal: &Palette) -> Option<Ink> {
    if t == Color::BLACK {
        return None;
    }
    let white = |w: &Swatch| family(w.target) == Some(12);
    let n = pal.chroma.len();
    // the theme's first colour is the room colour throughout (the night's colour leads); the
    // track's other schemes turn the rest: a drop's contrast is the theme's next colour along
    let k = |i: usize| if i == 0 || n == 1 { pal.chroma[0] } else { pal.chroma[1 + (i - 1 + ord) % (n - 1)] };
    if t == s.base.target {
        Some(if white(&s.base) { pal.white } else { k(0) })
    } else if t == s.contrast.target {
        if s.id.starts_with("pair:") {
            // Pair contrast maps cleanly to the theme's secondary colour (chromatic 2nd ink or white).
            Some(if n >= 2 { k(1) } else { pal.white })
        } else {
            Some(if white(&s.contrast) { pal.white } else { k(1) })
        }
    } else if t == s.accent.target {
        Some(if white(&s.accent) {
            pal.white
        } else if s.hues <= 1 || n < 3 {
            k(0) // a monochrome scheme's accent is a shade of its base: the lead again
        } else {
            k(2)
        })
    } else if t == s.punct.target {
        Some(if white(&s.punct) { pal.white } else { k(0) })
    } else if swatch_of(t).is_some_and(white) {
        Some(pal.white)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inks_use_the_real_emitters() {
        let gold = ink([255, 200, 10]);
        assert!(gold.wedge.a > 100, "gold from the amber die: {:?}", gold.wedge);
        let violet = ink([150, 40, 240]);
        assert!(violet.wedge.uv > 50, "violet: UV under the blue {:?}", violet.wedge);
        let lav = ink([180, 150, 255]);
        assert!(lav.wedge.w > 0, "lavender: the white die carries the tint {:?}", lav.wedge);
        let warm = ink([255, 220, 180]);
        assert!(warm.wedge.w > 200 && warm.wedge.a > 0, "warm white {:?}", warm.wedge);
        for k in [gold, violet, lav, warm] {
            assert!(k.bar.w == 0 && k.bar.a == 0 && k.bar.uv == 0, "bars are RGB");
        }
        assert_eq!(ink([255, 0, 0]).wedge, sw::RED.wedge, "a library colour uses its swatch");
    }

    #[test]
    fn palette_keeps_white_apart() {
        let ex = example();
        assert_eq!(ex.themes.len(), 6);
        assert_eq!(MAX_THEMES, 8);
        // Crimson + White: 1 chroma + white
        let p = Palette::of(&ex.themes[0]);
        assert_eq!(p.chroma.len(), 1);
        assert_eq!(p.white.target, Color::WHITE);
        // Gold + Warm White: 1 chroma + warm white
        let g = Palette::of(&ex.themes[1]);
        assert_eq!(g.chroma.len(), 1);
        assert_eq!(g.white.target, Color::rgb(0xFF, 0xF1, 0xD6));
        // Deep Red + Amber: 2 chroma, white still allowed implicitly for strobes/hits
        let r = Palette::of(&ex.themes[4]);
        assert_eq!(r.chroma.len(), 2);
        assert_eq!(r.white.wedge, sw::WHITE.wedge, "no white listed: white is still allowed");
    }

    #[test]
    fn keys_follow_colours_not_names() {
        let mut t = example().themes[0].clone();
        let k = t.key();
        t.name = "Forest".into();
        assert_eq!(t.key(), k);
        t.colors[0] = [0, 250, 60];
        assert_ne!(t.key(), k);
    }
}
