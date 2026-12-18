//! Builds the native HTDemucs separator (native/htdemucs.cpp) into libsummit_htdemucs.dylib against
//! the prebuilt MLX runtime (tools/fetch-mlx.sh: Apple's mlx-metal wheel, pinned). See perform/STEMS.md.
//!
//! - MLX: $SUMMIT_MLX_DIR, else perform/target-mlx/mlx-<ver> (fetched on first build if missing).
//! - Output: $OUT_DIR/libsummit_htdemucs.dylib, also copied next to the crate's artifacts
//!   (target/<triple>/<profile>/) where mac/scripts/build-engine.sh picks it up for the app bundle.
//! - The crate learns the paths through SUMMIT_HTDEMUCS_DYLIB / SUMMIT_MLX_LIB_DIR (compile-time env).
//! - Not macOS, or MLX unavailable (offline first build): a warning, and the separator reports
//!   "native separator not built" at run time. The rest of the crate builds and tests as before.
use std::path::{Path, PathBuf};
use std::process::Command;

const MLX_VERSION: &str = "0.32.5";

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    println!("cargo:rerun-if-changed=native/htdemucs.cpp");
    println!("cargo:rerun-if-changed=native/htdemucs.h");
    println!("cargo:rerun-if-changed=tools/fetch-mlx.sh");
    println!("cargo:rerun-if-env-changed=SUMMIT_MLX_DIR");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let none = |why: String| {
        println!("cargo:warning=perform_stems: native separator not built: {why}");
        println!("cargo:rustc-env=SUMMIT_HTDEMUCS_DYLIB=");
        println!("cargo:rustc-env=SUMMIT_MLX_LIB_DIR=");
        println!("cargo:rustc-env=SUMMIT_HTDEMUCS_BUILD_ERROR={}", why.replace('\n', " "));
    };
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos")
        || std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("aarch64")
    {
        return none("needs Apple Silicon macOS".into());
    }
    let mlx = match std::env::var_os("SUMMIT_MLX_DIR") {
        Some(d) => PathBuf::from(d),
        None => manifest.join("..").join("target-mlx").join(format!("mlx-{MLX_VERSION}")),
    };
    let have = |d: &Path| d.join("lib/libmlx.dylib").is_file() && d.join("lib/mlx.metallib").is_file() && d.join("include/mlx/mlx.h").is_file();
    if !have(&mlx) {
        let st = Command::new("/bin/bash").arg(manifest.join("tools/fetch-mlx.sh")).arg(&mlx).status();
        if !matches!(st, Ok(s) if s.success()) || !have(&mlx) {
            return none(format!("MLX runtime missing at {} (run perform/stems/tools/fetch-mlx.sh)", mlx.display()));
        }
    }
    let mlx = mlx.canonicalize().unwrap_or(mlx);
    let lib = mlx.join("lib");
    let dylib = out.join("libsummit_htdemucs.dylib");
    let cxx = std::env::var("CXX").unwrap_or_else(|_| "/usr/bin/c++".into());
    let res = Command::new(&cxx)
        .args(["-std=c++20", "-O2", "-fPIC", "-dynamiclib", "-mmacosx-version-min=14.0", "-Wall", "-Wno-unused-function"])
        .arg(format!("-I{}", mlx.join("include").display()))
        .arg(format!("-I{}", manifest.join("native").display()))
        .arg(manifest.join("native/htdemucs.cpp"))
        .arg(format!("-L{}", lib.display()))
        .arg("-lmlx")
        .args(["-install_name", "@rpath/libsummit_htdemucs.dylib"])
        // App bundle: libmlx.dylib + mlx.metallib sit next to this dylib (Contents/Frameworks).
        .arg("-Wl,-rpath,@loader_path")
        // Dev (cargo test, swift build): the fetched runtime.
        .arg(format!("-Wl,-rpath,{}", lib.display()))
        .arg("-o")
        .arg(&dylib)
        .output();
    match res {
        Ok(o) if o.status.success() => {}
        Ok(o) => return none(format!("{cxx} failed: {}", String::from_utf8_lossy(&o.stderr).lines().take(20).collect::<Vec<_>>().join(" | "))),
        Err(e) => return none(format!("{cxx}: {e}")),
    }
    // Next to the crate's artifacts: target/[<triple>/]<profile>/ (OUT_DIR is
    // <profile>/build/<pkg>[-hash]/[<hash>/]out, depending on the cargo version).
    if let Some(profile_dir) = out.ancestors().find(|a| a.file_name().is_some_and(|n| n == "build")).and_then(|b| b.parent()) {
        let _ = std::fs::copy(&dylib, profile_dir.join("libsummit_htdemucs.dylib"));
    }
    println!("cargo:rustc-env=SUMMIT_HTDEMUCS_DYLIB={}", dylib.display());
    println!("cargo:rustc-env=SUMMIT_MLX_LIB_DIR={}", lib.display());
    println!("cargo:rustc-env=SUMMIT_HTDEMUCS_BUILD_ERROR=");
}
