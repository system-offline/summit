//! What a DJ may count on, checked from the outside: only what the engine tells the screen (the snapshot) before and
//! after one press. Nothing here asks the engine how it got there, and nothing repeats its code.
use super::robot::{Act, TRACKS};
use perform_engine::command::HotcueAction;
use perform_engine::state::{DeckSnap, Snapshot};
use perform_engine::{Command, JogMode};

/// A broken rule. `key` (rule + press) is what two failures have in common; `why` is this one's numbers.
#[derive(Clone, Debug)]
pub struct Broken {
    pub key: String,
    pub why: String,
}

/// What the robot remembers of a deck, for SLIP: where the music would be had the DJ not touched it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Shadow {
    #[default]
    None,
    /// Seconds; goes on while the deck plays (PAUSE settles slip).
    At { pos: f64 },
    /// Something asked for another place meanwhile: no promise about where it comes back.
    Unknown,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Memory {
    pub shadow: Shadow,
    /// SLIP as the DJ set it (the engine also shows it on while SLIP REVERSE is held).
    pub slip: bool,
    /// Heard only while CUE is held: no song that could go on underneath.
    preview: bool,
    /// The shadow is SLIP REVERSE's own: over when the button is let go, whatever else runs.
    borrowed: bool,
    /// Something goes on underneath, but from where can't be told from outside.
    murky: bool,
    /// XDJ-AZ Slip + Hot Cue holds a shadow while the pad is down until Release.
    hotcue_slip: bool,
}

/// Close enough: fades, control blocks and the few ms a jump takes.
const NEAR: f64 = 0.020;

fn has_loop(k: &DeckSnap) -> bool {
    k.loop_end > k.loop_start
}
fn beat(k: &DeckSnap) -> f64 {
    if k.bpm > 0.0 { 60.0 / k.bpm } else { 0.5 }
}
/// How far a jump of `beats` would take the deck, or the song under its slip action, past the end (it is ignored then).
fn past_end(k: &DeckSnap, beats: f64) -> f64 {
    if beats > 0.0 { k.position.max(k.slip_position) + beats * beat(k) - k.duration } else { f64::NEG_INFINITY }
}
fn same(a: f64, b: f64) -> bool {
    a.is_nan() && b.is_nan() || (a - b).abs() < 0.001
}
/// How far `at` is from `want`; inside a loop, going round is the same place.
fn off(k: &DeckSnap, at: f64, want: f64) -> f64 {
    let d = at - want;
    let l = k.loop_end - k.loop_start;
    if l > 0.0 { d - l * (d / l).round() } else { d }
}
fn at_an_end(k: &DeckSnap) -> bool {
    k.position > k.duration - 0.05 || k.position < 0.05
}
/// Something SLIP covers is going on.
fn slipping(k: &DeckSnap) -> bool {
    has_loop(k) || k.scratch || k.reverse
}

impl Memory {
    /// The music that would have gone on, `s` seconds later.
    pub fn pass(&mut self, k: &DeckSnap, s: f64) {
        let borrowed = self.borrowed;
        if let Shadow::At { pos } = &mut self.shadow {
            if k.playing {
                *pos += k.rate * s;
                if !(borrowed && has_loop(k)) {
                    *pos = pos.min(k.duration);
                }
            }
        }
    }
}

/// One press (`None`: hands off), the picture before it, the picture `took` seconds after, and how far each deck's
/// platter turned in between by its own speed (`moved`).
pub fn check(act: Option<Act>, was: &Snapshot, now: &Snapshot, moved: &[f64], mem: &mut [Memory], took: f64) -> Vec<Broken> {
    let mut out = Vec::new();
    let name = match act {
        None => "hands off".to_string(),
        Some(a) => a.name(),
    };
    let cmd = match act {
        Some(Act::Cmd(c)) => Some(c),
        _ => None,
    };
    let target = act.and_then(|a| a.deck());
    for d in 0..TRACKS.len() {
        let (a, b) = (&was.decks[d], &now.decks[d]);
        let own = target == Some(d as u8);
        let mut say = |rule: &str, why: String| {
            let whose = if own || act.is_none() { "" } else { " on another deck" };
            out.push(Broken { key: format!("{rule} | {name}{whose}"), why: format!("deck {d}: {why}") })
        };
        if own && matches!(act, Some(Act::Load(..))) {
            mem[d].shadow = Shadow::None;
            mem[d].hotcue_slip = false;
            if b.playing {
                say("a new track waits for PLAY", format!("it plays at {:.3}", b.position));
            }
            continue;
        }
        if !a.loaded || !b.loaded || a.gen != b.gen {
            if a.gen != b.gen {
                say("a track only changes when one is loaded", format!("{} became {}", a.gen, b.gen));
            }
            continue;
        }
        let c = cmd.filter(|_| own);
        use Command::*;

        // ---- plays and stops only when told
        let stops = matches!(c, Some(Pause { .. } | Cue { .. } | TogglePlay { .. } | CallCue { .. }));
        if a.playing && !b.playing && !stops && !at_an_end(b) {
            say("a playing deck never stops by itself", format!("stopped at {:.3} of {:.3}", b.position, b.duration));
        }
        let starts = matches!(c, Some(Play { .. } | TogglePlay { .. } | Cue { down: true, .. } | Hotcue { action: HotcueAction::Trigger, .. })) && !matches!(c, Some(Hotcue { index, .. }) if a.hotcues[index as usize].is_nan());
        if !a.playing && b.playing && !starts {
            say("a stopped deck never starts by itself", format!("plays at {:.3}", b.position));
        }
        if matches!(c, Some(Play { .. })) && !b.playing && !at_an_end(a) && !at_an_end(b) {
            say("PLAY plays", format!("stands at {:.3}", b.position));
        }

        // ---- tempo
        let follows = a.synced && a.bpm > 0.0 && (0..TRACKS.len()).any(|o| o != d && was.decks[o].loaded && was.decks[o].bpm > 0.0) && was.master != d as i8;
        let changed = (b.rate - a.rate).abs() > 0.0005;
        if changed {
            let told = match c {
                Some(Pitch { .. } | Sync { .. } | SyncMode { on: true, .. }) => true,
                Some(PitchRange { .. }) => !a.synced,
                _ => false,
            };
            // Synced, it goes with the others: to the tempo a deck has that is playing now.
            // (Its own way onto the beat takes a few per cent; MASTER on a deck that stands still is no reason to go anywhere.)
            let idle = matches!(cmd, Some(Master { deck }) if !now.decks[deck as usize].playing);
            let slack = if idle { 0.004 } else { 0.045 };
            // (A new count of the beats: the synced deck goes on at its speed, give or take its own way onto the beat.)
            let steady = a.synced && (matches!(act, Some(Act::Grid(..))) || matches!(c, Some(PitchRange { .. }))) && (b.rate / a.rate - 1.0).abs() < 0.045;
            let with = a.synced && b.bpm > 0.0 && !matches!(act, Some(Act::Grid(..))) && !matches!(c, Some(PitchRange { .. }))
                && (0..TRACKS.len()).any(|o| {
                    let k = &now.decks[o];
                    o != d && (k.playing || was.decks[o].playing || !b.playing) && k.bpm > 0.0 && [0.25, 0.5, 1.0, 2.0, 4.0].iter().any(|m| [k.rate, k.speed].iter().any(|v| (k.bpm * v * m / (b.bpm * b.rate) - 1.0).abs() < slack))
                });
            if !told && !with && !steady {
                let how = if b.playing { "a playing deck's tempo only changes when told" } else { "a stopped deck's tempo only changes when told" };
                say(how, format!("{:+.2} % became {:+.2} %", 100.0 * (a.rate - 1.0), 100.0 * (b.rate - 1.0)));
            }
        }
        if let Some(Pitch { value, .. }) = c {
            let want = 1.0 + value * a.pitch_range / 100.0;
            if !follows && (b.rate - want).abs() > 0.0005 {
                say("the tempo fader sets the tempo", format!("asked for {:+.2} %, has {:+.2} %, synced {}, grid {}", 100.0 * (want - 1.0), 100.0 * (b.rate - 1.0), a.synced, a.bpm > 0.0));
            }
        }
        if a.synced && !b.synced && !matches!(c, Some(Sync { .. } | SyncMode { .. } | Pitch { .. })) {
            say("SYNC stays on until switched off", format!("at {:.3}", b.position));
        }

        // ---- cue points, hot cues, loops
        let cue_moved = !same(a.cue_point, b.cue_point);
        if cue_moved {
            // (A cue at the very end could never be played: it goes to the start.)
            let set = matches!(c, Some(Cue { down: true, .. })) && (!a.playing || a.cue_point > a.duration - 0.05);
            if !set && !matches!(c, Some(CallCue { .. })) {
                say("only CUE on a stopped deck sets the cue point", format!("{:.3} became {:.3}", a.cue_point, b.cue_point));
            } else if a.position > a.duration - 0.01 {
                say("CUE after the track ran out goes back to the cue point", format!("cue point {:.3} became {:.3}, the very end", a.cue_point, b.cue_point));
            }
        }
        for i in 0..8 {
            if !same(a.hotcues[i], b.hotcues[i]) && !matches!(c, Some(Hotcue { index, .. }) if index as usize == i) {
                say("a hot cue only changes under its own pad", format!("{i}: {:.3} became {:.3}", a.hotcues[i], b.hotcues[i]));
            }
        }
        // (Backwards, a loop just ahead comes along; one far off is over. A slip that ends elsewhere leaves its loop.
        // Turning the jog while loop_adjust is active intentionally moves the marked in/out edge.)
        let loops = matches!(c, Some(Reverse { .. } | SlipReverse { .. }))
            || matches!(c, Some(Loop { .. } | LoopOut { .. } | Reloop { .. } | BeatJump { .. } | Seek { .. } | Hotcue { .. } | Cue { .. } | CallCue { .. }))
            || (matches!(c, Some(Jog { .. })) && a.loop_adjust != 0);
        if (has_loop(a) || has_loop(b)) && !(same(a.loop_start, b.loop_start) && same(a.loop_end, b.loop_end)) && !loops {
            say("a loop only changes when told", format!("{:.3}..{:.3} became {:.3}..{:.3}", a.loop_start, a.loop_end, b.loop_start, b.loop_end));
        }

        // ---- where it is
        let synced = a.synced || b.synced;
        // (SYNC may move it onto the beat, by half a beat of the slower grid at most.)
        // (With quantize a hot cue keeps the deck's place in the beat.)
        let in_time = b.quantize && matches!(c, Some(Hotcue { .. }));
        let near = NEAR + if synced || in_time { beat(b) } else { 0.0 } + if a.keylock || b.keylock { 0.03 } else { 0.0 };
        let on = a.position + moved[d];
        // A lit loop the deck runs away from.
        let l = b.loop_end - b.loop_start;
        let out_of = |k: &DeckSnap| k.position < b.loop_start - NEAR && moved[d] < 0.0 || k.position > b.loop_end + NEAR && moved[d] > 0.0;
        if act.is_none() && has_loop(b) && same(a.loop_start, b.loop_start) && b.playing && !(a.scratch || b.scratch) && out_of(a) && out_of(b) && moved[d].abs() > l.min(0.5) {
            say("a lit loop holds the deck", format!("at {:.3}, was at {:.3}, loop {:.3}..{:.3}, reverse {}", b.position, a.position, b.loop_start, b.loop_end, b.reverse));
        }
        let mut place = |rule: &str, want: f64| {
            // (Past either end of the track it stands at that end.)
            let held = has_loop(b) && b.position > b.loop_start - NEAR && b.position < b.loop_end + NEAR;
            let e = if held { off(b, b.position, want) } else { b.position - want.clamp(0.0, b.duration) };
            if e.abs() > near {
                say(rule, format!("wanted {want:.3}, is at {:.3} ({e:+.3} s); before {:.3}, loop {:.3}..{:.3}, slip {}, cue {:.3}", b.position, a.position, b.loop_start, b.loop_end, a.slip, a.cue_point));
            }
        };
        let hand = a.scratch || b.scratch;
        let was_slipping = mem[d].shadow != Shadow::None;
        if let Some(Slip { on, .. }) = c {
            mem[d].slip = on;
        }
        // SLIP's own action begins: from here on the music goes on underneath.
        let song = a.playing && !mem[d].preview;
        match c {
            Some(Cue { down: true, .. }) => mem[d].preview = !a.playing && b.playing,
            Some(Jog { .. } | JogTouch { .. } | Pitch { .. } | Reverse { .. } | SlipReverse { .. } | Slip { .. } | Loop { .. } | Reloop { .. } | LoopIn { .. } | LoopOut { .. }) | None => {}
            Some(Hotcue { index, .. }) if a.hotcues[index as usize].is_nan() => {}
            Some(_) if !b.playing || starts => mem[d].preview = false,
            _ => {}
        }
        if mem[d].slip && song && !was_slipping && slipping(b) && !matches!(c, Some(Pause { .. } | TogglePlay { .. })) {
            // (Something held the deck already when SLIP was switched on: no promise.)
            mem[d].shadow = if slipping(a) { Shadow::Unknown } else { Shadow::At { pos: a.position } };
        }
        // XDJ-AZ Slip + Hot Cue holds a shadow while the pad is down until Release arrives.
        if mem[d].slip && song && !mem[d].borrowed && matches!(c, Some(Hotcue { index, action: HotcueAction::Trigger, .. }) if !a.hotcues[index as usize].is_nan()) {
            mem[d].hotcue_slip = true;
            mem[d].shadow = Shadow::Unknown;
        }
        if matches!(c, Some(Slip { on: false, .. } | Cue { .. } | Seek { .. } | CallCue { .. } | Hotcue { action: HotcueAction::Release | HotcueAction::Clear, .. })) {
            mem[d].hotcue_slip = false;
        }
        // Matching XDJ-AZ: PAUSE stops normally and settles slip (no shadow advancing while paused).
        if matches!(c, Some(Pause { .. })) || (a.playing && matches!(c, Some(TogglePlay { .. }))) {
            mem[d].shadow = Shadow::None;
            mem[d].borrowed = false;
            mem[d].murky = false;
            mem[d].hotcue_slip = false;
        }
        // SLIP REVERSE with SLIP off has a shadow of its own, unless a loop holds the deck.
        if matches!(c, Some(SlipReverse { on: true, .. })) && !mem[d].slip && !was_slipping && !a.reverse && !hand && song {
            mem[d].shadow = Shadow::At { pos: a.position };
            mem[d].borrowed = true;
        }
        // (Backwards already when SLIP REVERSE came: no promise either.)
        if matches!(c, Some(SlipReverse { on: true, .. })) && (a.reverse || hand || !song) && !was_slipping {
            mem[d].shadow = Shadow::Unknown;
        }
        mem[d].pass(b, took);
        // (Under SLIP REVERSE alone a loop is part of the song: the place counts within it, as long as it is the same.)
        if mem[d].borrowed && !(same(a.loop_start, b.loop_start) && same(a.loop_end, b.loop_end)) {
            mem[d].shadow = Shadow::Unknown;
        }
        let over = mem[d].shadow != Shadow::None && !mem[d].hotcue_slip && if mem[d].borrowed { !b.reverse && !b.scratch } else { !slipping(b) };
        match c {
            Some(Slip { on: false, .. }) => {
                mem[d].shadow = Shadow::None;
                if !hand { place("SLIP off leaves the deck where it is", on) }
            }
            // (Run out, it goes back to its cue point.)
            Some(Cue { down: true, .. }) if a.position > a.duration - 0.05 => {}
            // (With quantize the cue point is on the beat, and the deck goes there.)
            Some(Cue { down: true, .. }) if cue_moved && !hand => place("CUE on a stopped deck sets the cue point there", b.cue_point),
            Some(Jog { .. }) if hand || !a.playing => {}
            Some(Jog { mode: JogMode::Seek, .. }) => {}
            // (It may still be catching up with a quick hand.)
            Some(JogTouch { down: false, .. }) if !a.playing && moved[d].abs() < 0.1 => {
                let e = off(b, b.position, a.position);
                let rule = if (a.position - a.cue_point).abs() < NEAR {
                    "letting go of the platter leaves the deck on its cue point"
                } else {
                    "letting go of the platter leaves a stopped deck where the hand put it"
                };
                if e.abs() > 0.12 {
                    say(rule, format!("{:.3} went to {:.3}, cue {:.3}, slip {}", a.position, b.position, a.cue_point, a.slip));
                }
            }
            Some(JogTouch { down: false, .. }) if !a.playing => {}
            Some(Seek { seconds, .. }) if !hand => place("a click on the waveform goes there", seconds.clamp(0.0, a.duration) + moved[d]),
            Some(Hotcue { index, action: HotcueAction::Trigger, .. }) if !hand && !a.hotcues[index as usize].is_nan() => {
                place("a hot cue plays from its place", a.hotcues[index as usize] + moved[d])
            }
            Some(Cue { down: true, .. }) if !hand && a.playing => place("CUE goes back to the cue point", a.cue_point),
            // (Not one that just ran out backwards, at the very start.)
            Some(Cue { down: false, .. }) if !hand && a.playing && !b.playing && !(b.reverse && at_an_end(b)) => place("CUE let go goes back to the cue point", a.cue_point),
            Some(Cue { down: false, .. }) if a.playing && !b.playing => {}
            Some(BeatJump { beats, .. }) if !hand && !has_loop(a) && !b.has_dynamic && past_end(a, beats) > 0.05 => place("a beat jump past the end is ignored", on),
            Some(BeatJump { beats, .. }) if past_end(a, beats) > -0.05 => {}
            Some(BeatJump { beats, .. }) if !hand && !has_loop(a) && !b.has_dynamic => place("a beat jump goes that many beats", (a.position + beats * beat(a)).clamp(0.0, a.duration) + moved[d]),
            Some(BeatJump { .. } | CallCue { .. }) => {}
            _ if hand || mem[d].shadow == Shadow::Unknown => {}
            Some(Play { .. }) if mem[d].murky && !a.playing => {}
            // (SLIP REVERSE kept up through a pause or a jump: the same.)
            Some(SlipReverse { on: false, .. } | Reverse { on: false, .. }) if mem[d].murky => {}
            _ if over => match mem[d].shadow {
                Shadow::At { pos } => place("SLIP comes back to where the music would be", pos),
                _ => {}
            },
            // Into a loop: a deck past its end comes back in (`off` counts whole rounds only while it lasts).
            Some(Loop { .. } | LoopOut { .. } | Reloop { .. }) if has_loop(b) => {
                if b.position < b.loop_start - NEAR && a.position >= b.loop_start || b.position > b.loop_end + NEAR {
                    place("a loop holds the deck", b.loop_start)
                }
            }
            Some(Loop { .. } | LoopOut { .. } | Reloop { .. }) => {
                // Out of it: on from the same place (EXIT works at once: no more rounds).
                let e = b.position - on.clamp(0.0, b.duration);
                if e.abs() > near {
                    say("leaving a loop goes on from there", format!("{:.3} went to {:.3} ({e:+.3} s), loop was {:.3}..{:.3}, slip {}", a.position, b.position, a.loop_start, a.loop_end, a.slip));
                }
            }
            _ => place("a deck goes on from where it is", on),
        }
        // A beat jump moves the song with the deck.
        if let (Shadow::At { pos }, Some(BeatJump { beats, .. })) = (&mut mem[d].shadow, c) {
            if has_loop(a) || past_end(a, beats) > -0.05 {
                mem[d].shadow = Shadow::Unknown;
            } else {
                *pos = (*pos + beats * beat(a)).clamp(0.0, a.duration);
            }
        }
        // Another place was asked for on top of a slip action: the shadow promises nothing any more.
        let empty = matches!(c, Some(Hotcue { index, .. }) if a.hotcues[index as usize].is_nan());
        if !empty && mem[d].shadow != Shadow::None && matches!(c, Some(Seek { .. } | Hotcue { action: HotcueAction::Trigger, .. } | Cue { down: true, .. } | CallCue { .. } | Jog { mode: JogMode::Seek, .. })) {
            mem[d].shadow = Shadow::Unknown;
        }
        if over || mem[d].shadow == Shadow::Unknown && !slipping(b) && !mem[d].hotcue_slip {
            mem[d].shadow = Shadow::None;
        }
        mem[d].borrowed &= mem[d].shadow != Shadow::None;
        // Backwards still, and the place underneath lost by a jump or a pause.
        mem[d].murky |= mem[d].shadow == Shadow::None && b.slip && (b.reverse || !b.playing && a.reverse);
        // (A loop that ends or begins while SLIP's pause goes on: the song went on in the one or the other.)
        mem[d].murky |= b.slip && !b.playing && mem[d].shadow != Shadow::None && !(same(a.loop_start, b.loop_start) && same(a.loop_end, b.loop_end));
        mem[d].murky &= b.slip && !(b.playing && !b.reverse && !b.scratch);
    }
    out
}
