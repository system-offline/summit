//! The OPPSK "224LED RGB 3IN1" washer bar (manual: "Washer Wall Light", 224 × SMD5050 RGB,
//! DMX 3/5/8/24/48/53 ch, 16 segments of 14 LEDs) and the "MAIN (pixel bars)" venue variant:
//! MAIN with its five bars in the 53-ch pixel mode at a new address plan.

use crate::profiles::ProfileMode;
use crate::venue::{Channel, ChannelKind, Venue};

pub const PIXEL_VENUE: &str = "MAIN (pixel bars)";
pub const BAR_CELLS: u16 = 16;
pub const BAR_FOOTPRINT: u16 = 53;

fn ch(offset: u16, kind: ChannelKind, name: &str, cell: u16) -> Channel {
    Channel { offset, kind, name: name.into(), cell, default: 0 }
}

/// 53-ch mode ("DMX MODE 6"): CH1 dimmer; CH2–49 red/green/blue × 16 segments; CH50 built-in
/// effects and CH51 pattern effects (both must stay < 10 for pixel control: rest at 0); CH52
/// program speed / static colour (0); CH53 strobe (0–9 = no strobe).
pub fn mode_53ch() -> ProfileMode {
    let mut c = vec![ch(0, ChannelKind::Intensity, "Dimmer", 0)];
    for s in 0..BAR_CELLS {
        let o = 1 + 3 * s;
        c.push(ch(o, ChannelKind::Red, &format!("Red {}", s + 1), s));
        c.push(ch(o + 1, ChannelKind::Green, &format!("Green {}", s + 1), s));
        c.push(ch(o + 2, ChannelKind::Blue, &format!("Blue {}", s + 1), s));
    }
    c.push(ch(49, ChannelKind::Function, "Built-in effects (keep < 10)", 0));
    c.push(ch(50, ChannelKind::Function, "Pattern effect (keep < 10)", 0));
    c.push(ch(51, ChannelKind::FunctionSpeed, "Program speed / static colour", 0));
    c.push(ch(52, ChannelKind::Strobe, "Strobe (0–9 off)", 0));
    ProfileMode { name: "53CH (dimmer + 16 RGB pixels)".into(), channels: c, cells: BAR_CELLS }
}

/// 48-ch mode ("DMX MODE 5"): 16 × RGB, no dimmer (colour × intensity).
pub fn mode_48ch() -> ProfileMode {
    let mut c = vec![];
    for s in 0..BAR_CELLS {
        let o = 3 * s;
        c.push(ch(o, ChannelKind::Red, &format!("Red {}", s + 1), s));
        c.push(ch(o + 1, ChannelKind::Green, &format!("Green {}", s + 1), s));
        c.push(ch(o + 2, ChannelKind::Blue, &format!("Blue {}", s + 1), s));
    }
    ProfileMode { name: "48CH (16 RGB pixels)".into(), channels: c, cells: BAR_CELLS }
}

/// All the bar's modes that Summit can drive (24-ch segment dimmers are left out: one colour
/// for the whole bar, so 53-ch does everything it can).
pub fn oppsk_modes() -> Vec<ProfileMode> {
    use ChannelKind::*;
    let one = |name: &str, spec: &[(ChannelKind, &str)]| ProfileMode {
        name: name.into(),
        channels: spec.iter().enumerate().map(|(i, (k, n))| ch(i as u16, *k, n, 0)).collect(),
        cells: 1,
    };
    vec![
        one("3CH (RGB)", &[(Red, "All red"), (Green, "All green"), (Blue, "All blue")]),
        one("5CH", &[(Intensity, "Dimmer"), (Strobe, "Strobe"), (Red, "All red"), (Green, "All green"), (Blue, "All blue")]),
        one(
            "8CH",
            &[(Intensity, "Dimmer"), (Red, "All red"), (Green, "All green"), (Blue, "All blue"), (Function, "Built-in effects"), (Function, "LED segment / pattern"), (FunctionSpeed, "Static colour / speed"), (Strobe, "Strobe")],
        ),
        mode_48ch(),
        mode_53ch(),
    ]
}

/// Is this fixture one of the OPPSK bars?
pub fn is_oppsk_bar(f: &crate::venue::Fixture) -> bool {
    f.profile.contains("224LED") || (f.kind == "bar" && f.maker.eq_ignore_ascii_case("OPPSK"))
}

/// The address plan: the bars, in their current address order, packed 53 channels apart from the
/// lowest current bar address, on their own universe. MAIN: 101, 154, 207, 260 stay; the centre
/// bar moves 268 → 313. Returns (fixture id, universe, old address, new address).
pub fn address_plan(main: &Venue) -> Vec<(u32, u16, u16, u16)> {
    let mut bars: Vec<&crate::venue::Fixture> = main.fixtures.iter().filter(|f| is_oppsk_bar(f)).collect();
    bars.sort_by_key(|f| (f.universe, f.address));
    let mut out = vec![];
    let mut next: Option<(u16, u16)> = None;
    for f in bars {
        let addr = match next {
            Some((u, a)) if u == f.universe => a,
            _ => f.address,
        };
        out.push((f.id, f.universe, f.address, addr));
        next = Some((f.universe, addr + BAR_FOOTPRINT));
    }
    out
}

/// MAIN with its OPPSK bars in 53-ch pixel mode at `address_plan` (everything else unchanged).
pub fn pixel_bars_venue(main: &Venue) -> Result<Venue, String> {
    let plan = address_plan(main);
    if plan.is_empty() {
        return Err(format!("venue {} has no OPPSK 224-LED bars", main.name));
    }
    let mut v = main.clone();
    v.name = PIXEL_VENUE.into();
    let m = mode_53ch();
    for f in v.fixtures.iter_mut() {
        if let Some(&(_, _, _, addr)) = plan.iter().find(|p| p.0 == f.id) {
            f.mode = m.name.clone();
            f.channels = m.channels.clone();
            f.cells = m.cells;
            f.address = addr;
        }
    }
    v.notes.retain(|n| !n.starts_with("pixel bars:"));
    v.notes.push(format!(
        "pixel bars: the {} OPPSK bars in 53-ch mode (dimmer + 16 RGB cells), addresses {}; cell 1 = the bottom of the bar (a bar hung upside down: its venue `flip`, the ↕ in Pixel bars)",
        plan.len(),
        plan.iter().map(|p| format!("{} → {}", p.2, p.3)).collect::<Vec<_>>().join(", ")
    ));
    let problems = v.check();
    if !problems.is_empty() {
        return Err(format!("pixel bar plan doesn't fit: {}", problems.join("; ")));
    }
    Ok(v)
}

/// Load MAIN (saved) and write `venues/MAIN (pixel bars).json` if it doesn't exist yet.
pub fn ensure_pixel_venue() -> Result<Venue, String> {
    if let Ok(v) = Venue::load(PIXEL_VENUE) {
        return Ok(v);
    }
    let main = Venue::load("MAIN")?;
    let v = pixel_bars_venue(&main)?;
    v.save()?;
    Ok(v)
}

/// The bar as a library profile (venue editor), every mode Summit drives.
pub fn oppsk_profile() -> crate::profiles::FixtureProfile {
    crate::profiles::FixtureProfile {
        id: "oppsk-224led-bar".into(),
        name: "224LED RGB 3IN1 Indoor Bar (Washer Wall Light)".into(),
        maker: "OPPSK".into(),
        kind: "bar".into(),
        modes: oppsk_modes(),
        beam_angle: Some(30.0),
        origin: "builtin".into(),
        notes: vec![
            "224 × SMD5050 RGB in 16 segments of 14 LEDs. Mode: MENU → Addr → 53CH (or 48CH), then the start address.".into(),
            "53CH: CH50 / CH51 must stay below 10 for per-pixel control (Summit keeps them at 0); CH53 0–9 = no strobe.".into(),
            "Cell 1 is the end the bar's 'dir' setting starts from: Summit treats it as the bottom.".into(),
        ],
    }
}
