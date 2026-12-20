/* Summit core (perform/core) C ABI: libperform_ffi built with `--features core`.
 * Rust side: perform/ffi/src/core_db.rs. Swift wrapper: mac/Sources/PerformEngine/Core.swift.
 * Strings are UTF-8. Returned strings: free with pe_string_free; returned bytes: pe_bytes_free(p, len).
 * pe_last_error() (perform_engine.h) explains a NULL return. Methods for sc_call: summit_core::api::METHODS
 * (call "methods" to list them); schema and semantics: perform/core/SCHEMA.md. */
#ifndef SUMMIT_CORE_H
#define SUMMIT_CORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct SCCore SCCore;

uint32_t sc_abi_version(void);

/* Open (create + migrate) the database at db_path. NULL on failure. */
SCCore *sc_open(const char *db_path);

/* Stops the watcher and analysis workers, closes the database. Last call on the handle. */
void sc_close(SCCore *h);

/* Call a method: returns {"ok": result} or {"error": "message"} as JSON. params_json NULL = {}. */
char *sc_call(const SCCore *h, const char *method, const char *params_json);

/* Library listing (params as for the tracks.list method; NULL = all) in the compact "SCT1" binary row format
 * (summit_core::library::encode_rows). NULL on error; an empty library still returns the 8-byte header. */
uint8_t *sc_tracks(const SCCore *h, const char *query_json, size_t *out_len);

/* Embedded cover art (JPEG/PNG) for tracks.artwork_id; NULL (len 0) if unavailable. */
uint8_t *sc_artwork(const SCCore *h, int64_t artwork_id, size_t *out_len);

/* Stored waveform for a track: resolution "overview" | "detail" | "hires"; NULL if none. */
uint8_t *sc_waveform(const SCCore *h, int64_t track_id, const char *resolution, double *out_bins_per_second, size_t *out_len);

/* [sources] Music sources (perform/sources, sc_call "sources.*"): the app's HTTP transport. See
 * perform/ffi/src/sources.rs for the request / response JSON and the rules. The callback returns a malloc'd
 * (strdup) UTF-8 string that the library frees; it is called on background threads and may block. */
typedef char *(*sc_sources_fetch_fn)(void *ctx, const char *request_json);
void sc_sources_set_transport(sc_sources_fetch_fn f, void *ctx);
bool sc_sources_cancelled(uint64_t id);
void sc_sources_shutdown(void);

/* From perform_engine.h (same library), repeated so this header stands alone. */
const char *pe_last_error(void);
void pe_string_free(char *s);
void pe_bytes_free(uint8_t *p, size_t len);

#ifdef __cplusplus
}
#endif

#endif
