/* Summit: native HTDemucs (Demucs v4) on MLX / Metal. C ABI used by perform/stems (Rust) through
 * dlopen (libsummit_htdemucs.dylib). See perform/STEMS.md and htdemucs.cpp.
 *
 * Every call that can fail returns 0 on success and writes a message into err (errlen bytes). */
#ifndef SUMMIT_HTDEMUCS_H
#define SUMMIT_HTDEMUCS_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define SHD_ABI_VERSION 1

typedef struct shd_model shd_model;

/* Progress in [0, 1] (segments done / segments). */
typedef void (*shd_progress_fn)(void *user, double p);

int shd_abi_version(void);

/* MLX version and the default device, e.g. "0.32.5 gpu". */
int shd_runtime_info(char *out, size_t outlen);

/* Load htdemucs weights (MLX safetensors as converted by demucs-mlx). Evaluates them on the
 * calling thread's stream. */
shd_model *shd_load(const char *safetensors_path, char *err, size_t errlen);

void shd_free(shd_model *m);

/* Separate `frames` frames of interleaved stereo float32 at 44.1 kHz.
 * out: 4 * 2 * frames floats, planar [source][channel][frame], sources in the model's order
 * (drums, bass, other, vocals). `shift` is the shift-trick offset in samples (0..22050; demucs-mlx
 * with seed 0 uses 12623), `overlap` the segment overlap (0.25), `batch` segments per forward.
 * `cancel` (may be NULL) is polled between batches: non-zero stops with err "cancelled". */
int shd_separate(shd_model *m, const float *interleaved, int64_t frames, float *out, int shift,
                 double overlap, int batch, shd_progress_fn progress, void *user,
                 const volatile int32_t *cancel, char *err, size_t errlen);

#ifdef __cplusplus
}
#endif
#endif
