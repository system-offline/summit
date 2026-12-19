//! Codec agent: what Summit's decoder does with a file, for the "why" views (`pe_codec_info`).

use std::os::raw::c_char;

/// JSON for one file, from its headers (no decode; same rules as the decode, pinned by
/// `summit_codec`'s `timeline_matches_decode` test):
/// `{"codec","backend","bits","source_channels","sample_rate","trim_start","trim_ms","valid_frames","gapless_basis"}`
/// or `{"error": "...", "protected": bool}`. Free with `pe_string_free`.
pub fn info_json(path: &str) -> String {
    match summit_codec::timeline(std::path::Path::new(path)) {
        Ok(i) => serde_json::json!({
            "codec": i.codec,
            "backend": match i.backend {
                summit_codec::Backend::Symphonia => "symphonia",
                summit_codec::Backend::AudioToolbox => "audiotoolbox",
            },
            "bits": i.bits,
            "source_channels": i.source_channels,
            "sample_rate": i.sample_rate,
            "trim_start": i.trim_start,
            "trim_ms": i.trim_ms(),
            "valid_frames": i.valid_frames,
            "gapless_basis": i.gapless_basis,
        }),
        Err(e) => serde_json::json!({
            "error": e.to_string(),
            "protected": e == summit_codec::DecodeError::Protected,
        }),
    }
    .to_string()
}

/// Codec / decoder / gapless trim for `path` (UTF-8). Returns JSON (see `info_json`); null if
/// `path` is null or not UTF-8. Opens the file read-only.
#[no_mangle]
pub unsafe extern "C" fn pe_codec_info(path: *const c_char) -> *mut c_char {
    let Ok(p) = crate::cstr(path, "path") else { return std::ptr::null_mut() };
    crate::guard_ptr(|| crate::into_c_string(info_json(p)))   // [crashproof] decodes a file: never panic across FFI
}

#[cfg(test)]
mod tests {
    #[test]
    fn aac_fixture() {
        let p = concat!(env!("CARGO_MANIFEST_DIR"), "/../codec/tests/fixtures/aac_44k.m4a");
        let v: serde_json::Value = serde_json::from_str(&super::info_json(p)).unwrap();
        assert_eq!(v["codec"], "aac");
        assert_eq!(v["trim_start"], 2112);
        assert_eq!(v["gapless_basis"], "iTunSMPB");
        let v: serde_json::Value = serde_json::from_str(&super::info_json("/nonexistent.m4a")).unwrap();
        assert!(v["error"].is_string());
    }
}
