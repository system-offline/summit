//! The cue repair on a COPY of a library: `repair_cue_bars <copy.db>` prints how cue 1 moved. Audio files are only read.
use std::ffi::CString;
fn main() {
    let path = std::env::args().nth(1).expect("a copy of summit-core.db");
    assert!(!path.contains("/summit/data/"), "a copy, not the library itself");
    let db = CString::new(path).unwrap();
    let call = |h, m: &str, p: &str| unsafe {
        let r = perform_ffi::core_db::sc_call(h, CString::new(m).unwrap().as_ptr(), CString::new(p).unwrap().as_ptr());
        std::ffi::CStr::from_ptr(r).to_string_lossy().into_owned()
    };
    let h = unsafe { perform_ffi::core_db::sc_open(db.as_ptr()) };
    assert!(!h.is_null());
    println!("{}", call(h, "analysis.queue_missing", r#"{"kinds":["structure"]}"#));
    let t = std::time::Instant::now();
    println!("{}", call(h, "analysis.start", r#"{"workers":4}"#));
    loop {
        std::thread::sleep(std::time::Duration::from_secs(5));
        let s = call(h, "analysis.status", "{}");
        let structure = s.split("\"structure\":").nth(1).and_then(|x| x.split('}').next()).unwrap_or("").to_string();
        if !structure.contains("queued") && !structure.contains("running") || std::env::var_os("ONCE").is_some() {
            println!("{:.0} s: {s}", t.elapsed().as_secs_f64());
            break;
        }
    }
    unsafe { perform_ffi::core_db::sc_close(h) };
}
