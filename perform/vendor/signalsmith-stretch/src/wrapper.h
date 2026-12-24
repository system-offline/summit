#ifndef SIGNALSMITH_STRETCH_WRAPPER_H
#define SIGNALSMITH_STRETCH_WRAPPER_H

#include <stddef.h>
#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

struct signalsmith_stretch;
typedef struct signalsmith_stretch signalsmith_stretch_t;

// Creates a new SignalsmithStretch instance.
signalsmith_stretch_t *signalsmith_stretch_create(int channel_count, size_t block_length, size_t interval);
signalsmith_stretch_t *signalsmith_stretch_create_preset_default(int channel_count, float sample_rate);
signalsmith_stretch_t *signalsmith_stretch_create_preset_cheaper(int channel_count, float sample_rate);

// Destroys a SignalsmithStretch instance.
void signalsmith_stretch_destroy(signalsmith_stretch_t *handle);

// Resets the instance.
void signalsmith_stretch_reset(signalsmith_stretch_t *handle);
void signalsmith_stretch_reset_weight(signalsmith_stretch_t *handle, float product_weight);
void signalsmith_stretch_copy_state(signalsmith_stretch_t *handle, const signalsmith_stretch_t *other);

// Gets the current input latency in frames.
size_t signalsmith_stretch_input_latency(signalsmith_stretch_t *handle);

// Gets the current output latency in frames.
size_t signalsmith_stretch_output_latency(signalsmith_stretch_t *handle);

// Provides input, or "pre-roll", without affecting the stream position.
void signalsmith_stretch_seek(signalsmith_stretch_t *handle, float *input, size_t input_length, double playback_rate);

// Set the frequency multiplier and an optional tonality limit (pass zero for
// no limit).
void signalsmith_stretch_set_transpose_factor(signalsmith_stretch_t *handle, float multiplier, float tonality_limit);

// Set the frequency multiplier in semitones, as well as an optional tonality
// limit (pass zero for no limit).
void signalsmith_stretch_set_transpose_factor_semitones(signalsmith_stretch_t *handle, float multiplier, float tonality_limit);

// Set formant shift factor, with an option to compensate for pitch.
void signalsmith_stretch_set_formant_factor(signalsmith_stretch_t *handle, float multiplier, int compensate_pitch);

// Set formant shift in semitones, with an option to compensate for pitch.
void signalsmith_stretch_set_formant_factor_semitones(signalsmith_stretch_t *handle, float semitones, int compensate_pitch);

// Rough guesstimate of the fundamental frequency, used for formant analysis. 
// 0 means attempting to detect the pitch.
void signalsmith_stretch_set_formant_base(signalsmith_stretch_t *handle, float frequency);

// Processes interleaved input samples and stores the result in the output buffer.
// The input and output buffers must interleaved, with the correct number of
// channels. The length arguments refer to the number of frames, i.e. the number
// of samples per channel.
void signalsmith_stretch_process(signalsmith_stretch_t *handle,
                                 float *input, size_t input_length,
                                 float *output, size_t output_length);


// [Summit] Working ahead (see signalsmith-stretch.h). Output frames before the next block, or -1.
int signalsmith_stretch_frames_to_block(signalsmith_stretch_t *handle);
// The next block comes after `input_length` more input frames and `calls` calls of `work_ahead`: how many of those it still wants to be told, the first
// of them at `offset` (or -1: can't work ahead).
int signalsmith_stretch_ahead_wanted(signalsmith_stretch_t *handle, int input_length, int calls, int *offset);
// Tells it `input_length` of them, and does this call's share of the work (`calls` more, with this one, before the block).
void signalsmith_stretch_work_ahead(signalsmith_stretch_t *handle, float *input, size_t input_length, int calls);

// Process a complete audio buffer all in one go.
bool signalsmith_stretch_exact(signalsmith_stretch_t *handle,
                               float *input, size_t input_length,
                               float *output, size_t output_length);

// Read the remaining output. `signalsmith_stretch_output_latency` will return
// the correct size for the output buffer.
void signalsmith_stretch_flush(signalsmith_stretch_t *handle,
                               float *output, size_t output_length);

#ifdef __cplusplus
}
#endif

#endif // SIGNALSMITH_STRETCH_WRAPPER_H
