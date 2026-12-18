//! ONNX Runtime's CoreML provider calls `__isPlatformVersionAtLeast` (`@available`), which lives in clang's
//! compiler-rt. rustc links with -nodefaultlibs, so Rust binaries/tests need it named; `-bundle` keeps it out of
//! staticlibs (the Mac app's clang link adds compiler-rt itself).
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let out = std::process::Command::new("xcrun").args(["clang", "--print-resource-dir"]).output();
    if let Ok(o) = out {
        let dir = String::from_utf8_lossy(&o.stdout).trim().to_string();
        let lib = std::path::Path::new(&dir).join("lib").join("darwin");
        if lib.join("libclang_rt.osx.a").exists() {
            println!("cargo:rustc-link-search=native={}", lib.display());
            println!("cargo:rustc-link-lib=static:-bundle=clang_rt.osx");
        }
    }
}
