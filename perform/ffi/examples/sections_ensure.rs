//! [fuse] The lazy structure-model pass the way the app runs it on a deck load, against a SCRATCH copy of the
//! library database (never the real one: this writes the track's sections and auto cues):
//!
//!   cargo run --release -p perform_ffi --features core --example sections_ensure -- /scratch/core.db <uid> [<uid> …]
//!
//! Prints `sections.model` before, asks `sections.ensure` for each track, waits for the worker, then prints each
//! track's `sections.why` (who decided each section, whether the model ran, the timings).
use std::ffi::{CStr, CString};

fn call(h: *const perform_ffi::core_db::SCCore, method: &str, params: &str) -> serde_json::Value {
    let (m, p) = (CString::new(method).unwrap(), CString::new(params).unwrap());
    unsafe {
        let s = perform_ffi::core_db::sc_call(h, m.as_ptr(), p.as_ptr());
        let v = serde_json::from_str(CStr::from_ptr(s).to_str().unwrap_or("null")).unwrap_or(serde_json::Value::Null);
        perform_ffi::pe_string_free(s);
        v
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (db, uids) = args.split_first().expect("usage: sections_ensure <scratch core.db> <uid>…");
    assert!(!db.contains("summit/data/summit-core.db"), "a scratch copy, not the real database");
    let path = CString::new(db.as_str()).unwrap();
    let h = unsafe { perform_ffi::core_db::sc_open(path.as_ptr()) };
    assert!(!h.is_null(), "could not open {db}");
    println!("status: {}", call(h, "sections.model", "{}")["ok"]);
    let t = std::time::Instant::now();
    for u in uids {
        println!("ensure {u}: {}", call(h, "sections.ensure", &format!("{{\"uid\":\"{u}\"}}"))["ok"]);
    }
    loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let st = call(h, "sections.model", "{}");
        if st["ok"]["running"] == false && st["ok"]["waiting"] == 0 {
            println!("done in {:.1} s: {}", t.elapsed().as_secs_f64(), st["ok"]);
            break;
        }
    }
    for u in uids {
        let w = call(h, "sections.why", &format!("{{\"uid\":\"{u}\"}}"));
        let w = &w["ok"]["why"];
        println!("\n{u}: {} · form {} · model used {} ({} {}; stems {:.1} s, model {:.1} s) {}", w["algo"], w["form"], w["model_used"], w["model"], w["stems_source"], w["stems_ms"].as_f64().unwrap_or(0.0) / 1e3, w["model_ms"].as_f64().unwrap_or(0.0) / 1e3, w["model_note"].as_str().unwrap_or(""));
        for s in w["sections"].as_array().into_iter().flatten() {
            println!("  bar {:>3}  {:7} by {:8} {:3.0}%  [{}]", s["start_bar"], s["kind"].as_str().unwrap_or(""), s["method"].as_str().unwrap_or(""), s["confidence"].as_f64().unwrap_or(0.0) * 100.0, s["votes"].as_str().unwrap_or(""));
        }
    }
    unsafe { perform_ffi::core_db::sc_close(h) };
}
