//! Print the scheme library and the scheme × effect affinity matrix as Markdown
//! (LIGHTING_SCHEMES.md is built from this): `schemes_table [effect,effect…]`.
use perform_lighting::schemes::affinity::{affinity, EFFECTS};
use perform_lighting::schemes::LIBRARY;

fn main() {
    let only: Option<Vec<String>> = std::env::args().nth(1).map(|s| s.split(',').map(String::from).collect());
    let effects: Vec<_> = EFFECTS.iter().filter(|e| only.as_ref().is_none_or(|o| o.iter().any(|x| x == e.id()))).collect();
    print!("| scheme |");
    for e in &effects {
        print!(" {} |", e.id());
    }
    println!();
    print!("|---|");
    for _ in &effects {
        print!("---|");
    }
    println!();
    for s in LIBRARY.iter() {
        print!("| {} |", s.name);
        for e in &effects {
            print!(" {:.2} |", affinity(s, **e).0);
        }
        println!();
    }
}
