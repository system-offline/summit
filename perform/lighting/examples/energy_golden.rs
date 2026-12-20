//! [energy] Fingerprints of generated (High) shows, to prove that the High show did not change:
//! run on two builds and diff. `energy_golden [analysis dir]`: the synthetic story track always,
//! plus every `*.json` analysis in the folder; styles × seeds × Ideas auto/manual.
use perform_lighting::analysis::{analyse_pcm_v3, Analysis};
use perform_lighting::generate::{generate_with, GenParams, STYLES};

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

fn main() {
    // accents sidecars and the like must not come from the user's lighting folder
    if std::env::var("SUMMIT_LIGHTING_DIR").is_err() {
        std::env::set_var("SUMMIT_LIGHTING_DIR", std::env::temp_dir().join("summit-energy-golden-none"));
    }
    let sr = 22050;
    let (pcm, bpm, off, _) = summit_analysis::dramaturgy::synth_story_track(sr);
    let mut tracks: Vec<(String, Analysis)> = vec![("story".into(), analyse_pcm_v3(&pcm, sr, bpm, off))];
    if let Some(dir) = std::env::args().nth(1) {
        let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
        files.sort();
        for f in files {
            if let Ok(a) = serde_json::from_str::<Analysis>(&std::fs::read_to_string(&f).unwrap()) {
                tracks.push((f.file_stem().unwrap().to_string_lossy().into_owned(), a));
            }
        }
    }
    for (name, a) in &tracks {
        for style in STYLES {
            for seed in [1u64, 7, 48213] {
                for auto in [false, true] {
                    let mut p = GenParams::preset(style);
                    p.seed = seed;
                    if auto {
                        p.ideas = perform_lighting::ideas::IdeaParams::auto();
                    }
                    let show = generate_with(a, &p);
                    println!("{name} {style} {seed} {} {:016x}", if auto { "auto" } else { "manual" }, fnv(&show.to_json()));
                }
            }
        }
    }
}
