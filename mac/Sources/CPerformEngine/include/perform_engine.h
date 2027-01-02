/*
 * perform_engine.h — C ABI of the Summit Perform DJ engine (Rust crate perform/ffi, static library
 * libperform_ffi.a, built by mac/scripts/build-engine.sh). Contract: perform/DESIGN.md.
 * Hand-written; keep in step with perform/ffi/src/lib.rs (the _Static_asserts below and the Rust
 * test `layout_matches_header` check the struct layouts).
 *
 * Thread rules
 *  - Every function except pe_destroy may be called from any thread, concurrently. None of them
 *    touch the audio thread: commands go through a lock-free queue, state comes from a triple
 *    buffer. They take short engine mutexes that other threads hold for microseconds only.
 *  - pe_destroy must be the last call on a handle.
 *  - Strings / byte buffers returned by the library belong to the caller: pe_string_free /
 *    pe_bytes_free.
 *  - Errors: functions return PE_OK (0) or a negative PE_ERR_*; pe_last_error() is a
 *    thread-local message for the last failed call on the calling thread ("" after a success).
 */
#ifndef PERFORM_ENGINE_H
#define PERFORM_ENGINE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define PE_ABI_VERSION 11 /* 11: PEDeckFrame.rules_bits + master_blocker, PEFrame.auto_cue, pe_surface_profile_json. 10: loop_asked + per-channel levels & clip + master_clip + xf_assign, master_cue. 7: lean_db. [zerocopy] 3: pe_shared (PEShared region). 4: PESharedData.ctl_gen. 5: heard_rate, gain_db, trim_db. 6: two slots in the shared regions */

#define PE_OK 0
#define PE_ERR_NULL (-1)   /* null handle */
#define PE_ERR_ARG (-2)    /* bad argument, bad JSON, value out of range */
#define PE_ERR_ENGINE (-3) /* the engine refused (queue full, MIDI port not found, ...) */
#define PE_ERR_PANIC (-4)  /* internal error (caught) */

typedef struct PEEngine PEEngine;

/* ------------------------------------------------------------------ config */

typedef struct PEConfig {
    int32_t output;          /* 0 = system default output (follows device changes), 1 = null (no sound card) */
    uint32_t sample_rate;    /* 0 = default (device rate; 48000 for null) */
    uint32_t buffer_frames;  /* 0 = default (128) */
    bool midi_autoconnect;   /* watch for a DJControl CoreMIDI port and keep reconnecting */
} PEConfig;

/* ------------------------------------------------------------------ per-frame state */

#define PE_STATUS_EMPTY 0
#define PE_STATUS_LOADING 1
#define PE_STATUS_READY 2
#define PE_STATUS_ERROR 3

typedef struct PEDeckFrame {
    int32_t status;          /* PE_STATUS_* */
    bool playing;
    bool keylock;
    bool synced;
    bool pfl;
    bool scratching;
    bool loop_active;
    bool master;             /* tempo master */
    bool slip;               /* slip mode on */
    bool quantize;
    bool key_sync;
    bool reverse;
    uint8_t grid;            /* [sync] 1 = dynamic grid in use, 2 = dynamic grid exists, 4 = low confidence here */
    uint64_t load_gen;       /* changes on every load / eject: refetch the waveform when it does */
    double position;         /* seconds: where the track is heard now (output latency included) */
    double duration;         /* seconds */
    double rate;             /* playback rate, 1 = normal */
    double pitch;            /* fader −1..1 (may sit outside after sync) */
    double pitch_range;      /* percent: 6, 10, 16 or 100 (WIDE) */
    double bpm;              /* track BPM, 0 = unknown */
    double effective_bpm;    /* bpm × rate, 0 = unknown */
    double beat_offset;      /* seconds of the first beat */
    double cue_point;        /* seconds */
    double hotcues[8];       /* seconds, NaN = empty */
    double loop_start;       /* seconds, NaN = no loop */
    double loop_end;
    double loop_beats;       /* 0 = no loop */
    double volume;           /* 0..1 */
    double eq[3];            /* low, mid, high: 0 kill, 0.5 flat, 1 +6 dB */
    double filter;           /* 0.5 off */
    double load_ms;          /* last decode + analysis time, NaN = none */
    double slip_position;    /* slip mode's shadow playhead (seconds) during a slip action, NaN otherwise */
    double key_shift;        /* semitones */
    double gain_db;          /* gain on the track: automatic plus trim */
    double trim_db;          /* the trim alone (0 = automatic) */
    double heard_rate;       /* how fast `position` moves now; behind `rate` by the output's latency */
    double lean_db;          /* the part of gain_db that leans on the master limiter (0 for most tracks) */
    double loop_asked;       /* beats asked for when the loop was cut short to fit before the track's end (0 = it fits) */
    float level[2];          /* pre-fader, post-Trim/EQ/Filter/ColorFX stereo peak [l, r] */
    uint8_t xf_assign;       /* crossfader assignment: 0 = A, 1 = THRU, 2 = B */
    bool clip;               /* pre-fader channel clip (peak >= 1.0 or true-peak > 0 dBTP) */
    uint8_t rules_bits;      /* bits 0..=2 = TransportState, bits 3..=4 = MasterEligibility */
    int8_t master_blocker;   /* leader deck index blocking MASTER eligibility, or -1 */
    float damaged_s;         /* seconds replaced with silence due to decode damage (0 = clean) */
} PEDeckFrame;

/* Decks the engine has (the app shows 2 or 4; idle decks cost nothing). */
#define PE_DECKS 8
/* FX channel values (fx_channel commands, pe_fx_json "channel"); decks are 0..PE_DECKS-1.
   JSON commands still read the legacy 4 as the master while the app shows at most 4 decks. */
#define PE_FX_CF_A 252
#define PE_FX_CF_B 253
#define PE_FX_SAMPLER 254
#define PE_FX_MASTER 255

typedef struct PEFrame {
    PEDeckFrame decks[PE_DECKS];
    double crossfader;       /* 0 = A, 1 = B */
    double master_volume;
    double headphone_volume;
    double cue_mix;          /* 0 = cue only, 1 = master only */
    float master_level[2];   /* peak l, r */
    float cue_level[2];
    float load;              /* audio callback CPU / buffer time, smoothed */
    float load_max;          /* recent worst */
    int32_t headphone_mode;  /* 0 blend, 1 split */
    uint32_t sample_rate;
    double time;             /* engine clock: seconds of audio rendered */
    double host_time;        /* host time (CACurrentMediaTime base) when the audio thread published this */
    uint64_t seq;            /* +1 per audio buffer */
    bool master_cue;         /* pre-Master-Volume master bus routed into the headphone cue bus */
    bool master_clip;        /* master clip (peak >= 1.0 or true-peak > 0 dBTP) */
    uint8_t auto_cue;        /* 0 = Off, 1 = FirstAudio, 2 = FirstBeat */
    uint8_t _pad_mix[5];
} PEFrame;

#if defined(__STDC_VERSION__) || defined(__cplusplus)
_Static_assert(sizeof(PEDeckFrame) == 304, "PEDeckFrame layout");
_Static_assert(sizeof(PEFrame) == 2528, "PEFrame layout");
#endif

/* ------------------------------------------------------------------ typed commands */

enum {
    PE_CMD_PLAY = 1,             /* deck */
    PE_CMD_PAUSE = 2,            /* deck */
    PE_CMD_TOGGLE_PLAY = 3,      /* deck */
    PE_CMD_CUE = 4,              /* deck, arg = down (0/1) */
    PE_CMD_SEEK = 5,             /* deck, value = seconds */
    PE_CMD_JOG = 6,              /* deck, value = delta ticks, arg = PE_JOG_* */
    PE_CMD_JOG_TOUCH = 7,        /* deck, arg = down */
    PE_CMD_PITCH = 8,            /* deck, value −1..1 */
    PE_CMD_PITCH_RANGE = 9,      /* deck, value = percent (6, 10, 16, 100) */
    PE_CMD_KEYLOCK = 10,         /* deck, arg = on */
    PE_CMD_SYNC = 11,            /* deck */
    PE_CMD_VOLUME = 12,          /* deck, value 0..1 */
    PE_CMD_EQ = 13,              /* deck, arg = PE_EQ_*, value 0..1 */
    PE_CMD_FILTER = 14,          /* deck, value 0..1 */
    PE_CMD_PFL = 15,             /* deck, arg = on */
    PE_CMD_CROSSFADER = 16,      /* value 0..1 */
    PE_CMD_MASTER_VOLUME = 17,   /* value */
    PE_CMD_HEADPHONE_VOLUME = 18,/* value */
    PE_CMD_CUE_MIX = 19,         /* value */
    PE_CMD_HEADPHONE_MODE = 20,  /* arg = 0 blend, 1 split */
    PE_CMD_HOTCUE = 21,          /* deck, arg = index 0..7, arg2 = PE_HOTCUE_*, value = seconds for set (NaN = play position) */
    PE_CMD_LOOP = 22,            /* deck, value = beats (0 = exit) */
    PE_CMD_EJECT = 23,           /* deck */
    PE_CMD_TRIM = 24,            /* deck, value = dB on top of the automatic gain, for this track */
    PE_CMD_MASTER_CUE = 25,      /* arg = on (0/1) */
};

enum { PE_JOG_SCRATCH = 0, PE_JOG_NUDGE = 1, PE_JOG_SEEK = 2 };
enum { PE_EQ_LOW = 0, PE_EQ_MID = 1, PE_EQ_HIGH = 2 };
enum { PE_HOTCUE_SET = 0, PE_HOTCUE_TRIGGER = 1, PE_HOTCUE_CLEAR = 2, PE_HOTCUE_RELEASE = 3 };

typedef struct PECommand {
    int32_t kind;   /* PE_CMD_* */
    int32_t deck;   /* 0 or 1 (ignored by mixer commands) */
    int32_t arg;
    int32_t arg2;
    double value;
} PECommand;

#if defined(__STDC_VERSION__) || defined(__cplusplus)
_Static_assert(sizeof(PECommand) == 24, "PECommand layout");
_Static_assert(sizeof(PEConfig) == 16, "PEConfig layout");
#endif

/* ------------------------------------------------------------------ lifecycle */

uint32_t pe_abi_version(void);
/* Thread-local message for the last failed call on this thread; valid until the next pe_ call here. */
const char *pe_last_error(void);
/* Host time in seconds, same base as PEFrame.host_time and CACurrentMediaTime(). */
double pe_host_time(void);

/* Start the engine (cfg NULL = default output, 256 frames, MIDI autoconnect). NULL on failure.
 * Blocks until the output is open (normally a few ms). */
PEEngine *pe_create(const PEConfig *cfg);
/* Stop and free. Must be the last call on h. NULL is a no-op. */
void pe_destroy(PEEngine *h);
uint32_t pe_sample_rate(const PEEngine *h);

/* ------------------------------------------------------------------ commands */

/* Decode path (UTF-8, opened read-only) into deck on a worker thread. bpm NaN or <= 0 = unknown.
 * out_gen (may be NULL): the load is finished when frame.decks[deck].load_gen == gen and its
 * status is READY or ERROR (the error text is in pe_state_json). */
int32_t pe_load(const PEEngine *h, int32_t deck, const char *path, double bpm, uint64_t *out_gen);
/* pe_load with the track's measured loudness (LUFS) and true peak (dBTP), NaN = unknown: automatic gain. */
int32_t pe_load_levelled(const PEEngine *h, int32_t deck, const char *path, double bpm, double lufs, double true_peak_db, uint64_t *out_gen);
int32_t pe_load_levelled_v2(const PEEngine *h, int32_t deck, const char *path, double bpm, double lufs, double true_peak_db, bool has_grid, uint64_t *out_gen);
/* One command as JSON (DESIGN.md table), e.g. {"type":"play","deck":0}. */
int32_t pe_command_json(const PEEngine *h, const char *json);
/* One typed command (no JSON parsing; use it for faders, pitch, jog). */
int32_t pe_command(const PEEngine *h, const PECommand *cmd);

/* ------------------------------------------------------------------ state */

/* Per-frame state into *out: a struct copy, no allocation, never waits on the audio thread
 * (~0.07 µs). Call every display frame. */
int32_t pe_frame(const PEEngine *h, PEFrame *out);
/* Full state JSON (MIDI log, output device, errors, paths; see DESIGN.md). Free with
 * pe_string_free. ~2 µs + allocation: a few times a second is plenty. */
char *pe_state_json(const PEEngine *h);
/* [zerocopy] What the 4 Hz status poll reads (output with load 0, MIDI flags, the recent log only when `recent`,
 * per deck status / error / memory_cues), same keys as pe_state_json; identical bytes while nothing changed. */
char *pe_status_json(const PEEngine *h, bool recent);
/* ------------------------------------------------------------------ [zerocopy] shared frame region
 * The audio thread publishes the resolved per-frame state (the same values pe_frame returns) and the
 * FX panel state into one seqlock-guarded block after every audio buffer. The UI reads the fields
 * it draws IN PLACE (no call, no copy of the whole struct, no JSON):
 *
 *     const PEShared *s = pe_shared(h);          // once; valid until pe_destroy
 *     uint64_t v; double pos;
 *     do { v = pe_seq_begin(&s->seq); pos = s->d[v & 1].frame.decks[0].position; } while (!pe_seq_valid(&s->seq, v));
 *
 * Two slots: `seq` counts publishes and the latest complete data is d[seq & 1]. Writer (audio thread): release
 * fence; fill the spare slot; seq + 1 (release). Reader: acquire load; read that slot; acquire fence; relaxed
 * reload == v. Correct on arm64. Nobody waits: a writer stopped in the middle of a write leaves the other slot
 * complete, and a reader starts over only when a whole publish was finished while it read. */
#define PE_FX_UNITS 3
typedef struct {
    uint8_t kind; /* pe_fx_kind_name(kind) */
    uint8_t channel; /* 0..PE_DECKS-1 deck, PE_FX_MASTER master */
    uint8_t part; /* stem bits: 1 vocals, 2 drums, 4 bass, 8 inst; 0 = whole channel */
    bool on;
    bool active;
    bool needs_stems;
    bool locked;
    uint8_t bands; /* ranges it works on: 1 low, 2 mid, 4 high */
    double beats;
    double ms;
    double depth;
    double bpm;
    double time_ms;
    double param; /* the effect's second knob, 0..1 */
} PEFxUnit;

typedef struct {
    PEFxUnit units[PE_FX_UNITS];
    uint8_t colour_kind; /* pe_fx_colour_name(colour_kind) */
    bool colour_active[PE_DECKS];
    bool quantize;
    uint8_t _pad[6];
    double colour_value[PE_DECKS];
    double colour_param; /* PARAMETER of the type chosen */
    double tempo; /* tapped, 0 = the tracks' */
    /* [build] the one-knob build */
    double build_value[PE_DECKS]; /* 0.5 = off */
    bool build_active[PE_DECKS]; /* to be heard */
    bool build_waiting[PE_DECKS]; /* let go, waiting for the beat */
    bool build_spent[PE_DECKS]; /* let go, the knob still turned */
    uint8_t build_kind; /* pe_fx_build_name(build_kind) */
    bool build_knobs; /* the colour knobs turn it now */
    uint8_t _pad2[6];
} PEFxFrame;

typedef struct {
    PEFrame frame;
    PEFxFrame fx;
    uint64_t ctl_gen; /* [akdecks] Controllers change counter: read state / monitor only when it moves */
} PESharedData;

typedef struct {
    uint64_t seq; /* publishes so far; read only through pe_seq_begin / pe_seq_valid */
    PESharedData d[2]; /* the latest complete one is d[seq & 1] */
} PEShared;

const PEShared *pe_shared(const PEEngine *h);
/* Static names for PEFxUnit.kind / PEFxFrame.colour_kind; NULL when out of range. Do not free. */
const char *pe_fx_kind_name(uint32_t i);
const char *pe_fx_colour_name(uint32_t i);
const char *pe_fx_build_name(uint32_t i);

/* Seqlock read helpers (inlined into the caller: no library call). The data of version v is d[v & 1]. */
static inline uint64_t pe_seq_begin(const uint64_t *seq) {
    return __atomic_load_n(seq, __ATOMIC_ACQUIRE);
}
static inline bool pe_seq_valid(const uint64_t *seq, uint64_t v) {
    __atomic_thread_fence(__ATOMIC_ACQUIRE);
    return __atomic_load_n(seq, __ATOMIC_RELAXED) == v;
}
/* Copy the whole region's data (for callers that keep a value). Returns the version read. */
static inline uint64_t pe_shared_copy(const PEShared *s, PESharedData *out) {
    uint64_t v;
    do {
        v = pe_seq_begin(&s->seq);
        __builtin_memcpy(out, (const void *)&s->d[v & 1], sizeof(PESharedData));
    } while (!pe_seq_valid(&s->seq, v));
    return v;
}
static inline uint64_t pe_shared_copy_frame(const PEShared *s, PEFrame *out) {
    uint64_t v;
    do {
        v = pe_seq_begin(&s->seq);
        __builtin_memcpy(out, (const void *)&s->d[v & 1].frame, sizeof(PEFrame));
    } while (!pe_seq_valid(&s->seq, v));
    return v;
}
static inline uint64_t pe_shared_copy_fx(const PEShared *s, PEFxFrame *out) {
    uint64_t v;
    do {
        v = pe_seq_begin(&s->seq);
        __builtin_memcpy(out, (const void *)&s->d[v & 1].fx, sizeof(PEFxFrame));
    } while (!pe_seq_valid(&s->seq, v));
    return v;
}

/* [fx] Beat FX units (FX1, FX2, PAD FX) and colour FX as JSON (cheap). Free with pe_string_free.
 * {"units":[{"kind","beats","ms","depth","on","channel" (0..3 deck, 4 master),"part" (bits 1 vocals,
 * 2 drums, 4 bass, 8 inst),"active","needs_stems","bpm","time_ms","locked"}],"colour":{"kind",
 * "value":[4],"active":[4]},"beats":[...]}. Commands: fx_select, fx_beats, fx_beat_step, fx_time,
 * fx_depth, fx_on, fx_channel, fx_part, fx_pad, colour_select, colour, stem_part (pe_command_json). */
char *pe_fx_json(const PEEngine *h);
/* Waveform of deck: 3 bytes per bin (low, mid, high peak), *out_len = bins × 3,
 * *bins_per_second (150). NULL with *out_len = 0 when the deck has no track. Free with pe_bytes_free. */
uint8_t *pe_waveform(const PEEngine *h, int32_t deck, uint32_t *bins_per_second, size_t *out_len);
void pe_bytes_free(uint8_t *p, size_t len);
void pe_string_free(char *s);

/* ------------------------------------------------------------------ MIDI */

/* The engine owns CoreMIDI and auto-connects to the DJControl by itself (midi_autoconnect).
 * These are for picking another port, tests, and other transports. */
/// Smallest device buffer (frames) the engine runs at `rate` Hz: 128 at 88.2/96 kHz and up
/// (smaller requests are raised; hint: "At 96 kHz Summit needs at least 128 frames (1.3 ms) so
/// 8 key-locked decks never drop out."), 32 below.
uint32_t pe_min_buffer_frames(uint32_t rate);
int32_t pe_midi_in(const PEEngine *h, const uint8_t *bytes, size_t len);
/// Raw MIDI with the event's host time in seconds (CACurrentMediaTime() base): applied at the
/// matching sample, a constant one buffer later. Non-finite = now.
int32_t pe_midi_in_at(const PEEngine *h, const uint8_t *bytes, size_t len, double host_seconds);
/* JSON array of input port names. Free with pe_string_free. */
char *pe_midi_ports_json(const PEEngine *h);
/* name NULL = first port containing "DJControl". PE_OK if connected now; otherwise PE_ERR_ENGINE
 * and the engine keeps reconnecting when the port appears. */
int32_t pe_connect_midi(const PEEngine *h, const char *name);
/* Only when the app owns the controller port itself (not the case on the Mac): */
int32_t pe_midi_external_connected(const PEEngine *h, bool connected);
uint8_t *pe_take_midi_out(const PEEngine *h, size_t *out_len);

/* ------------------------------------------------------------------ lighting (Mac only)
 * The lighting subsystem (perform/lighting, feature `lighting` of perform_ffi; design and schemas in
 * perform/LIGHTING.md). Zero cost when off: nothing exists until pe_light_enable; pe_light_disable
 * joins the 44 Hz render thread, sends a blackout frame, closes the output and frees all shows.
 * The render thread reads the same per-frame engine state as pe_frame (never the audio thread). */

#define PE_LIGHT_OUTPUT_NONE 0
#define PE_LIGHT_OUTPUT_ARTNET 1      /* target "host[:port]", NULL = 127.0.0.1:6454 (LightViz) */
#define PE_LIGHT_OUTPUT_ENTTEC 2      /* target = /dev/cu.usbserial-…, universe = venue universe to send */
#define PE_LIGHT_OUTPUT_CONTROL_ONE 3 /* SoundSwitch Control One / Micro DMX over USB: target = serial or NULL (first unit).
                                       * Opens the real device; venue universes 0/1 -> DMX 1/2; reconnects by itself;
                                       * errors ("quit SoundSwitch") in pe_light_status_json "output_error". */

#define PE_LIGHT_DECK_NONE 0
#define PE_LIGHT_DECK_SHOW 1
#define PE_LIGHT_DECK_AUTOLOOP 2

/* [mixlight] Decks the lights follow: all four. */
#define PE_LIGHT_DECKS 8   /* [perf] the lighting follows up to 8 decks (the app shows 2 / 4) */

typedef struct PELightFrame {
    bool enabled;
    bool running;
    bool blackout;
    bool follow_master;  /* legacy: follow_mode == 2 */
    bool output_ok;      /* an output is set and its last send succeeded */
    uint8_t follow_mode; /* [mixlight] 0 auto (follows the mix), 1 faders, 2 loudest deck */
    int8_t lead;         /* [mixlight] leading deck, -1 = none (auto only) */
    int8_t second;       /* [mixlight] the other primary in the blend, -1 = none */
    uint32_t fixture_count;
    float fps;           /* measured render rate (target 44) */
    float render_us;     /* render + send per frame, µs */
    float master;        /* master dimmer 0..1 */
    uint64_t frames;
    int32_t deck_light[PE_LIGHT_DECKS]; /* PE_LIGHT_DECK_* */
    float weights[PE_LIGHT_DECKS];      /* per-deck mix weight, 0 = not contributing */
    double positions[PE_LIGHT_DECKS];   /* seconds each deck was rendered at */
    uint32_t jobs_running;
    /* [flash] 1 = the flash limit is holding the rig back right now */
    uint32_t flash_limiting;
    uint8_t roles[PE_LIGHT_DECKS];       /* [mixlight] now: 0 off, 1 lead, 2 second primary, 3 layer */
    uint8_t layer[PE_LIGHT_DECKS];       /* [mixlight] kind: 1 = layer (inferred or chosen) */
    uint8_t role_choice[PE_LIGHT_DECKS]; /* [mixlight] the user's choice: 0 auto, 1 primary, 2 layer, 3 off */
    int8_t hold;         /* [mixlight] deck the lead is held on, -1 = not held */
    int8_t pending;      /* [mixlight] deck a handover is waiting for its beat for, -1 = none */
    uint8_t _pad3[2];
    float share;         /* [mixlight] share of the fixtures the second primary is on, 0..0.5 */
    uint32_t _pad4;
} PELightFrame;

/* One fixture's live output, in venue fixture order (pe_light_venue_json "fixtures"). */
typedef struct PELightFixture {
    uint32_t id;
    uint8_t r, g, b, w, a, uv; /* emitter colour at full, 0..255 */
    uint8_t _pad[2];
    float intensity;           /* 0..1 after mixing, strobe and master */
    float pan, tilt;           /* -1..1; NaN = no movement (not decoded yet) */
} PELightFixture;

typedef struct PELightJob {
    float progress; /* 0..1 */
    bool done;
    bool failed;    /* details in pe_light_job_json */
    uint8_t _pad[2];
    double elapsed_ms;
} PELightJob;

_Static_assert(sizeof(PELightFrame) == 208, "PELightFrame layout");   /* [perf] eight decks */
_Static_assert(sizeof(PELightFixture) == 24, "PELightFixture layout");
_Static_assert(sizeof(PELightJob) == 16, "PELightJob layout");

/* On/off. venue: NULL/"" = "MAIN"; a saved venue name (~/summit/data/lighting/venues/<name>.json,
 * imported read-only from the active SoundSwitch project on first use); a path to a venue JSON file;
 * or venue JSON. Re-enabling replaces the running system. The output starts as NONE. */
int32_t pe_light_enable(const PEEngine *h, const char *venue);
int32_t pe_light_disable(const PEEngine *h);
bool pe_light_enabled(const PEEngine *h);
// [rig] Hand `from`'s running lighting to `to` without a restart (output, venue, holds stay; load shows again).
int32_t pe_light_move(const PEEngine *from, const PEEngine *to);

/* Shows. A show loaded on a deck is bound to the track on the deck now; loading another track drops
 * it (the deck falls back to the autoloop). show_json NULL = clear. */
int32_t pe_light_load_show(const PEEngine *h, int32_t deck, const char *show_json);
/* Load ~/summit/data/lighting/shows/<track_id>.json onto deck: 1 loaded, 0 none (autoloop), < 0 error. */
int32_t pe_light_load_track(const PEEngine *h, int32_t deck, const char *track_id);
bool pe_light_has_show(const char *track_id);
char *pe_light_show_json(const char *track_id); /* NULL if none; free with pe_string_free */
int32_t pe_light_remove_show(const char *track_id);
/* Import the track's SoundSwitch script (by path through the TrackMap) as its show (lighting on). */
int32_t pe_light_import_soundswitch_show(const PEEngine *h, const char *track_id, const char *track_path, double bpm);

/* Generate a show (analysis + auto-scripter) on a worker thread; saved as shows/<track_id>.json.
 * Works with lighting on or off. bpm <= 0 / NaN = unknown; beat_offset and duration in seconds
 * (0 = unknown); style NULL = default (see "styles" in pe_light_status_json). */
int32_t pe_light_generate(const PEEngine *h, const char *track_id, const char *path, double bpm,
                          double beat_offset, double duration, const char *style, uint64_t *out_job);
int32_t pe_light_job(const PEEngine *h, uint64_t job, PELightJob *out);
char *pe_light_job_json(const PEEngine *h, uint64_t job); /* {"id","track_id","progress","done","error","show_path","elapsed_ms"} */
int32_t pe_light_job_cancel(const PEEngine *h, uint64_t job);

/* Output and controls. */
int32_t pe_light_set_output(const PEEngine *h, int32_t kind, const char *target, int32_t universe);
char *pe_light_serial_ports_json(void);
/* {"type":"blackout","on":bool} | {"type":"master","value":0..1} | {"type":"follow_master","on":bool}
 * | {"type":"autoloop","name":"dynamic"|"upbeat"|"smooth"|"random"|null} (also accepted while off)
 * | [energy] {"type":"energy","level":"high"|"low"}: the global energy level; every deck crossfades to that
 *   variant of its show over two beats (perform/LIGHTING_ENERGY.md; pe_light_call energy.status|low|measure). */
int32_t pe_light_command(const PEEngine *h, const char *json);

/* State. pe_light_frame / pe_light_fixtures are per-display-frame (struct copies, no allocation). */
int32_t pe_light_frame(const PEEngine *h, PELightFrame *out);
/* Fills out[0..cap]; returns the fixture count (may exceed cap), 0 when off. */
int32_t pe_light_fixtures(const PEEngine *h, PELightFixture *out, size_t cap);
/* [zerocopy] The lighting render thread's region: published after every frame (44 Hz) with the seqlock
 * protocol (pe_seq_begin / pe_seq_valid on `seq`). Readers never take the lighting mutex. `frame.enabled`
 * is false while lighting is off (then pe_light_frame has the remembered settings). Valid until pe_destroy. */
#define PE_LIGHT_SHARED_FIXTURES 512
typedef struct {
    PELightFrame frame;
    uint32_t fixture_count; /* fixtures in the venue; only the first PE_LIGHT_SHARED_FIXTURES are in `fixtures` */
    uint32_t output_rev;    /* bumps when output / output_error change */
    char output[64];        /* NUL-terminated output name ("" = none) */
    char output_error[192]; /* NUL-terminated ("" = none) */
    PELightFixture fixtures[PE_LIGHT_SHARED_FIXTURES];
} PELightSharedData;
typedef struct {
    uint64_t seq;
    PELightSharedData d[2]; /* as in PEShared: d[seq & 1] */
} PELightShared;
const PELightShared *pe_light_shared(const PEEngine *h);
/* The 512 slots last rendered for a venue universe (0-based) into out[512]. */
int32_t pe_light_dmx(const PEEngine *h, int32_t universe, uint8_t *out);
char *pe_light_venue_json(const PEEngine *h);   /* running venue (fixtures, patch, positions, groups) */
char *pe_light_status_json(const PEEngine *h);  /* output name/error, show ids, settings, styles, autoloops */
char *pe_light_venues_json(void);               /* {"saved":[…],"soundswitch":[…],"soundswitch_project"} */

/* --- live lighting (Live Lighting agent; perform/ffi/src/lighting_live.rs, LIGHTING.md "Live lighting API") ---
 * One JSON method call for overrides, fog, scenes, cue stacks, the show timeline editor, the venue editor
 * and the control surface: returns {"ok":true,"result":…} or {"ok":false,"error":"…"}; params NULL = {}.
 * Free with pe_string_free. Methods: override.press|toggle|release|release_all, fog.settings|arm|burst|hold|stop,
 * mode.set, mix.set, live.status, palette, scene.list|get|save|delete|go|release|record,
 * stack.list|get|save|delete|load|go|back|goto|release, show.open|get|apply|undo|redo|save|close|versions|
 * restore|adopt_generated|regenerate_section, venue.list|get|create|rename|delete|open|apply|undo|redo|save|
 * close|use, profiles.list, profile.save|delete, control.status|ports|connect|disconnect|mock|midi_in|map|
 * map.set|map.reset|binding.delete|learn|learn.cancel|refresh, source.status.
 * Build: override {"type":"build","bars":0|N,"until_drop":bool,"manual":bool,"params":{…}}; show op
 * {"op":"insert_build","start","end","groups","params","hit_beats"}. Source: pe_light_command
 * {"type":"source","name":"engine"|"prodjlink"}. */
char *pe_light_call(const PEEngine *h, const char *method, const char *params_json);

/* [dropsync] The show on deck 0/1 follows the deck's grid as the engine has it now (on), or its own clock
 * (off): section starts keep their audio time (pulled at most half a beat to the grid's nearest beat), the
 * beats in between ride the grid's. Call after pe_set_grids and whenever the grid or its mode changes.
 * Returns JSON {"following","beats","shift_ms","track_id"}; NULL on error. Free with pe_string_free.
 * pe_light_call methods (perform/ffi/src/lighting_dropsync.rs): dropsync.put|get|remove|check|check_many. */
char *pe_light_follow_grid(const PEEngine *h, int32_t deck, bool on);

#define PE_LIGHT_OV_STROBE 1u
#define PE_LIGHT_OV_BLACKOUT 2u
#define PE_LIGHT_OV_COLOR 4u
#define PE_LIGHT_OV_INTENSITY 8u
#define PE_LIGHT_OV_FLASH 16u
#define PE_LIGHT_OV_FREEZE 32u
#define PE_LIGHT_OV_CHASE 64u
#define PE_LIGHT_OV_BUILD 128u /* build into a drop (progress below) */

/* Live layer per display frame (struct copy, no allocation; zeroed with stack_index -1 when off). */
typedef struct {
    int32_t mode;            /* 0 show, 1 scene, 2 mix */
    float mix;               /* mix fader 0..1 */
    float scene_level;       /* how much of the output is the scene (animated) */
    float crossfade;         /* scene → scene progress 0..1 */
    uint32_t override_count;
    uint32_t override_mask;  /* PE_LIGHT_OV_* */
    float chase_factor;
    bool fog_armed;
    bool fog_on;
    bool fog_blocked;        /* last request refused: reason in live.status fog.blocked */
    bool control_connected;  /* control surface attached (MIDI input or simulated) */
    float fog_level;
    float fog_remaining_s;
    float fog_cooldown_s;
    int32_t stack_index;     /* -1 = none / not started */
    int32_t stack_steps;     /* 0 = no stack loaded */
    float stack_follow_in_s; /* -1 = waits for GO */
    int32_t clock_deck;      /* -1 = free-running */
    double beat;
    double bpm;
    float build_progress;    /* running build 0..1, -1 none / manual (held) */
    float build_beats_left;  /* beats to the drop, -1 unknown */
    int32_t source;          /* lights follow: 0 Summit's decks, 1 Pro DJ Link */
    int32_t _pad2;
} PELightLive;
int32_t pe_light_live(const PEEngine *h, PELightLive *out);

/* --- pixel bars (Pixel Bars agent; perform/ffi/src/lighting_pixels.rs, perform/LIGHTING_PIXELS.md) ---
 * pe_light_call methods: pixel.catalog, pixel.trigger {pattern[,hold,color,id]} | {id,fx,beats,groups,level,hold},
 * pixel.release {id}, pixel.release_all, pixel.status, pixel.venue {create?}. */
typedef struct PELightCell {
    uint8_t r, g, b, _pad;  /* cell colour at full, 0..255 */
    float intensity;        /* 0..1 after mixing, strobe and master */
} PELightCell;
_Static_assert(sizeof(PELightCell) == 8, "PELightCell layout");
/* Per-cell output: max(1, cells) entries per venue fixture, venue order. Returns the count (may exceed cap);
 * 0 when off or when the venue has no pixel fixtures. Per display frame, no allocation. */
int32_t pe_light_cells(const PEEngine *h, PELightCell *out, size_t cap);
/* Offline gallery preview (no lighting system, nothing sent). venue: name | JSON | NULL (the pixel venue, derived from MAIN if not saved);
 * fx: PixelFx JSON or a pattern name; group NULL = "bars". Render returns the cell count (pe_light_cells layout). */
typedef struct PELightPixelPreview PELightPixelPreview;
PELightPixelPreview *pe_light_pixel_preview_new(const char *venue, const char *fx, const char *group);
int32_t pe_light_pixel_preview_render(PELightPixelPreview *p, double beat, double len_beats, PELightCell *out, size_t cap);
void pe_light_pixel_preview_free(PELightPixelPreview *p);
/* [{"id","name","kind","x","cells","on"}] in venue order (on = in the previewed group); free with pe_string_free. */
char *pe_light_pixel_preview_layout_json(const PELightPixelPreview *p);
/* Engine-free (lighting may be off): {"catalog":[…],"venue":{name,exists,mode,cells,plan:[…]}|{error}};
 * create = save "MAIN (pixel bars)" derived from MAIN. NULL on error; free with pe_string_free. */
char *pe_light_pixel_info_json(bool create);
/// [spatial] Mark pixel bar `id` upside down (segment 1 at the top) in "MAIN (pixel bars)". 0 = ok, < 0 = error.
int32_t pe_light_pixel_flip(uint32_t id, bool flip);
/* --- [video] offline show sampler (show-video renderer; perform/ffi/src/lighting_video.rs, perform/video/RENDER.md) ---
 * A show evaluated on a venue at any track time, in memory: no engine, no output, nothing sent or written.
 * show: path to a show JSON or the JSON; venue: saved name | JSON | NULL (the show's venue, else MAIN). */
typedef struct PELightShowSampler PELightShowSampler;
typedef struct PELightSample {
    float r, g, b, w, a, uv; /* emitter colour 0..1 */
    float intensity;         /* 0..1, the show's strobes and envelopes applied */
    float pan, tilt, spin;   /* -1..1; NaN = not moved by the show */
} PELightSample;
typedef struct PELightCellF {
    float r, g, b, intensity; /* cell colour 0..1, absolute intensity 0..1 */
} PELightCellF;
_Static_assert(sizeof(PELightSample) == 40, "PELightSample layout");
_Static_assert(sizeof(PELightCellF) == 16, "PELightCellF layout");
PELightShowSampler *pe_light_show_sampler_new(const char *show, const char *venue); /* NULL on error (pe_last_error) */
/* out: venue fixture order; cells (may be NULL): max(1, cells) per fixture, venue order. Returns the fixture count. */
int32_t pe_light_sample_show(PELightShowSampler *s, double t_seconds, PELightSample *out, size_t cap,
                             PELightCellF *cells, size_t cells_cap);
double pe_light_show_sampler_beat(const PELightShowSampler *s, double t_seconds);
char *pe_light_show_sampler_info_json(const PELightShowSampler *s); /* show meta, sections, venue; pe_string_free */
void pe_light_show_sampler_free(PELightShowSampler *s);
/* [video] Direct a film: show + venue + analysis -> EDL JSON (perform/video/EDL.md). Deterministic; reads files only.
 * show: path | JSON. venue: name | JSON | NULL. analysis: path | JSON | NULL (NULL = the stored analysis if any).
 * options: NULL | {"style":"festival|club|architectural|hype","seed":1,"cut":"full"|<seconds>,"overlays":true,"aspect":1.7777}.
 * NULL on error (pe_last_error); free with pe_string_free. */
char *pe_video_direct(const char *show, const char *venue, const char *analysis, const char *options);
char *pe_light_import_venue(const char *name);  /* import from SoundSwitch + save; venue JSON or NULL */
/* Control One / Micro DMX units on the bus, read-only (nothing opened):
 * [{"model","vendor_id","product_id","serial","location_id","device_version"}] */
char *pe_light_usb_devices_json(void);

/* ---- XDJ-AZ controller (perform/engine/src/xdjaz*.rs) ---------------------------------------
 * The engine finds the unit (SOURCE > SOFTWARE CONTROL), holds its session, maps its controls,
 * lights its LEDs/jog rings, draws its jog screens and 10.1" display from the loaded decks and,
 * while it is live, sends each deck to its own AZ channel pair. JSON commands added for its
 * buttons: sync_mode {deck,on}, master {deck}, key_sync {deck,on}, key {deck,key}, key_shift
 * {deck,semitones}, beat_jump {deck,beats}, loop_in/loop_out/reloop {deck}, quantize {deck,on}. */
/* Track details for the AZ screens and key sync; call after pe_load. key = tonic (C=0) + 12 if
 * minor, -1 unknown. Strings may be NULL. Artwork: baseline JPEG, 240x240 ideal, NULL/0 = none. */
int32_t pe_set_track_info(const PEEngine *h, int32_t deck, const char *title, const char *artist,
                          const char *album, int32_t key, const uint8_t *artwork_jpeg, size_t artwork_len);
/* [sync] The track's static and dynamic grids for the load `gen` (pe_load's out_gen), JSON:
 * {"static":{"bpm","first_beat","beats_per_bar","markers":[{"time","bpm","beat_in_bar","flags"}],
 * "confidence"},"dynamic":{...},"mode":"static"|"dynamic"}. Command sync_grid {deck,mode} switches. */
int32_t pe_set_grids(const PEEngine *h, int32_t deck, uint64_t gen, const char *json);
/* [sync] Beats of the deck's selected grid in [from, to) seconds (waveform beat lines). Returns the
 * count written (<= cap) or a negative error. */
typedef struct {
    double time;             /* seconds */
    uint8_t beat_in_bar;     /* 1 = downbeat */
    bool unsure;             /* low-confidence span */
    uint8_t _pad[6];
} PEBeat;
int32_t pe_grid_beats(const PEEngine *h, int32_t deck, double from, double to, PEBeat *out, size_t cap);
/* The signal in each deck's channel now, before its fader (peak, 0..1+), for up to `cap` decks. Returns how many. */
int32_t pe_deck_levels(const PEEngine *h, float *out, size_t cap);
/* Drained JSON array of app requests: load {deck}, next_track {deck}, instant_double {deck},
 * browse {delta}, browse_press, back. Free with pe_string_free. Poll with the display frame. */
char *pe_controller_events_json(const PEEngine *h);
/* [zerocopy] Whether pe_controller_events_json has anything (no allocation): poll this every frame, drain on true. */
bool pe_controller_events_pending(const PEEngine *h);
/* on: look for the unit and hold it (default on with MIDI autoconnect); off releases it.
 * auto_audio: switch audio to the AZ's channels while it is live. */
int32_t pe_xdjaz_enable(const PEEngine *h, bool on, bool auto_audio);
/* Hide BPM values on the XDJ-AZ hardware display (0x21, DataId::BpmText, and browser). */
void pe_xdjaz_set_practice_mode(const PEEngine *h, bool on);
/* Surface profile JSON for a hardware control surface (e.g. "xdjaz"). Free with pe_string_free.
 * Returns NULL for unknown or null names. */
char *pe_surface_profile_json(const char *name);
/* Controller-check data: {"enabled","connected","live","sessions","error","audio","shift",
 * "vinyl","pad_mode","recent":[{"bytes","command","note"}]}. Also in pe_state_json as "xdjaz". */
char *pe_xdjaz_state_json(const PEEngine *h);
char *pe_xdjaz_state_json_v2(const PEEngine *h, bool include_telemetry);
/* Push browser list, detail metadata, and optional thumbnail JPEG (<= 65535 bytes) to the XDJ-AZ
 * 10.1" display. json: {"title","rows":[{"text","bpm","key","selected","folder"}],"detail":{...}}. */
int32_t pe_xdjaz_set_browser(const PEEngine *h, const char *json, const uint8_t *art_jpeg, size_t art_len);
/* device NULL = default output (headphone mix); else external-mixer mode on the first output
 * whose name contains device: deck 1 on channels pair0/pair0+1, deck 2 on pair1/pair1+1. */
/* deck d on channels pairs[d], pairs[d]+1 (0-based) for d < n (n <= 4); device NULL = default output. */
int32_t pe_set_output_route(const PEEngine *h, const char *device, const int32_t *pairs, size_t n);
/* [audioout] Output device (NULL/"" = system default; else CoreAudio UID or name) and layout:
 * master < 0 = stereo headphone mix on 1-2; else master on master/master+1, phones on phones/phones+1. */
int32_t pe_set_output_pick(const PEEngine *h, const char *device, int32_t master, int32_t phones);
/* [r35] Device buffer in frames (64, 128, 256, 512; 0 = Summit's default, 128). Returns at once; the stream reopens
 * if that changes it. Repeated dropouts raise it a step by themselves (state output.buffer_note says so). */
int32_t pe_set_output_buffer(const PEEngine *h, uint32_t frames);
/* [audioout] The same, for the next engine pe_create makes (its first open is on that device). */
void pe_set_initial_output_pick(const char *device, int32_t master, int32_t phones);
/* The rate (Hz) that device had when it was last live (0 = unknown): the engine starts at it when the device
 * isn't connected yet. Call after pe_set_initial_output_pick, before pe_create. */
void pe_set_initial_output_rate(uint32_t rate);
/* [audioout] Output devices, read-only: [{"uid","name","channels","is_default","controller"}]. Free with pe_string_free. */
char *pe_output_devices_json(void);
/* Instant double: `deck` takes `from`'s track, position, play state, tempo, cues and loop at once. */
int32_t pe_instant_double(const PEEngine *h, int32_t deck, int32_t from);

/* [sampler] 4 banks of 16 slots (0..63). Playing goes through commands: sampler_pad {slot, down, deck?}, sampler_stop
 * {slot; 255 = all}, sampler_mode {slot, mode: one_shot|hold|loop}, sampler_level {slot, value}, sampler_volume {value},
 * sampler_cue {on}, sampler_bank {bank 0..3} (pe_command_json). */
typedef struct {
    uint64_t gen;                        /* moves when pe_sampler_json has changed */
    uint64_t loaded, playing, waiting;   /* one bit per slot */
    double volume;
    int32_t bank;
    bool cue;
    float progress[64];
} PESampler;
/* Fill a slot from a file (opened read-only, decoded on a worker thread). bpm / beats NAN = work them out; mode 0 one-shot,
 * 1 hold, 2 loop; level 0..1. */
int32_t pe_sampler_load(const PEEngine *h, int32_t slot, const char *path, double bpm, double beats, int32_t mode, double level);
int32_t pe_sampler_clear(const PEEngine *h, int32_t slot);
/* Cut deck's running loop into a new WAV at path (refused if it exists). *beats, *seconds: its length. */
int32_t pe_sampler_capture(const PEEngine *h, int32_t deck, const char *path, double *beats, double *seconds);
/* Every slot: [{"status": empty|loading|ready|error, "path", "error", "seconds", "beats", "loop_seconds", "peaks"}]. Free
 * with pe_string_free. */
char *pe_sampler_json(const PEEngine *h);
int32_t pe_sampler_now(const PEEngine *h, PESampler *out);

/* ---- Stems (perform/STEMS.md; perform/ffi/src/stems.rs) ----------------------------------------
 * Separation (HTDemucs on MLX, in process: perform/stems/native), cache under ~/summit/data/cache/stems, stems on
 * decks. Mute/solo/level are engine commands through pe_command_json:
 * {"type":"stem","deck":0,"stem":0..3,"action":"toggle|on|off|solo|reset","level":0..1 (optional)}
 * with stems 0 vocals, 1 drums, 2 bass, 3 inst. Strings are freed with pe_string_free. */
char *pe_stems_status_json(void);                        /* worker, running job, queue, recent, cache, decks */
char *pe_stems_track_json(const char *path);             /* {"state":"none|queued|running|ready|error","progress","stage","error","meta"} */
int32_t pe_stems_prepare(const char *path, bool front);  /* queue (front = on demand, next up) */
int32_t pe_stems_prepare_batch(const char *paths_json);  /* JSON array of paths; returns how many were queued */
int32_t pe_stems_cancel(const char *path);               /* NULL = all but what a deck waits for */
int32_t pe_stems_remove(const char *path);               /* delete a track's cached stems */
/* Live mode: paused = batch (background) jobs stay queued; on-demand jobs (prepare front, auto-prepare on
 * load) still run; a running job finishes. Shows as "paused" in pe_stems_status_json. */
int32_t pe_stems_set_paused(bool paused);
/* [perflib] Held while a deck plays (same signal as analysis): batch jobs wait, the running track finishes,
 * on-demand jobs still run. Shows as "held" in pe_stems_status_json. */
int32_t pe_stems_set_held(bool held);
/* After pe_load (same path, its gen): attach the stems when load and stems are both ready;
 * auto_prepare separates them first (front of the queue) when not cached. */
int32_t pe_stems_deck_loaded(const PEEngine *h, int32_t deck, const char *path, uint64_t gen, bool auto_prepare);
char *pe_stems_deck_json(const PEEngine *h, int32_t deck); /* {"ready","active","on":[4],"level":[4]} */

/* ---- Recording & reliability (perform/engine/src/record.rs, health.rs; ffi/src/record.rs) --------
 * Mix recording from a lock-free tap on the master (+ cue) bus, or an input device's channel pair
 * (external mixer). JSON in/out; strings freed with pe_string_free. */
/* opts: {"dir","name"?,"format"?:"wav_f32|wav24|wav16|flac24|flac16","cue"?:bool,
 *        "source"?:{"kind":"master"}|{"kind":"input","device":"XDJ-AZ","left":0}} */
int32_t pe_rec_start(const PEEngine *h, const char *opts_json);
char *pe_rec_stop(const PEEngine *h);                    /* RecordingInfo JSON; NULL + error if idle */
char *pe_rec_status_json(const PEEngine *h);             /* recording, seconds, peak[2], tracks, last, error */
int32_t pe_rec_label(const PEEngine *h, const char *path, const char *label_json); /* {"track_id","title","artist"} */
char *pe_rec_list_json(const char *dir);                 /* [RecordingInfo], newest first */
char *pe_rec_repair_json(const PEEngine *h, const char *dir); /* finish crash-interrupted recordings: [paths] */
char *pe_rec_export(const char *audio_path, const char *kind); /* "txt" | "cue" | "json" */
char *pe_rec_input_devices_json(void);                   /* [{"name","channels","sample_rate","sample_format"}] */
char *pe_health_json(const PEEngine *h);                 /* dropouts, overruns, recoveries, events[] */
int32_t pe_health_reset(const PEEngine *h);
int32_t pe_health_log(const PEEngine *h, const char *path); /* a line per dropout / overrun / device loss; NULL = stop */
int32_t pe_health_test(const PEEngine *h, int32_t kind);  /* 0 stream error, 1 no device, 2 device back */

/* ---- [fidelity] Fidelity ledger (perform/engine/src/fidelity.rs, meter.rs; ffi/src/fidelity.rs) -------
 * What costs audio quality right now, per deck and master, ranked: JSON perform_engine::fidelity::Ledger.
 * pe_fidelity_set_source: the track's source analysis (sc_call "fidelity.source" → its "source") for a load gen. */
char *pe_fidelity_json(const PEEngine *h);
int32_t pe_fidelity_set_source(const PEEngine *h, int32_t deck, uint64_t gen, const char *json);

/* ---- Controllers (perform/CONTROLLERS.md; perform/ffi/src/controllers.rs) ----------------------
 * One JSON entry point: controller maps (summit.controller-map/1), MIDI learn, the control monitor,
 * the rekordbox CSV importer, and the passive Pro DJ Link listener ("prodjlink.*"). Reply
 * {"ok":…} or {"error":"…"}; free with pe_string_free. h may be NULL for methods that need no
 * engine (actions, builtin, rekordbox.list|import, map.validate, prodjlink.*). */
char *pe_controller_call(const PEEngine *h, const char *method, const char *params_json);

/* [codec] What Summit's decoder does with a file (headers only, no decode; read-only), for "why"
 * views: JSON {"codec","backend" ("symphonia"|"audiotoolbox"),"bits","source_channels","sample_rate",
 * "trim_start" (frames dropped from the raw decode: AAC priming, MP3 delays),"trim_ms","valid_frames",
 * "gapless_basis"} or {"error","protected"}. NULL if path is NULL / not UTF-8. Free with pe_string_free. */
char *pe_codec_info(const char *path);

#ifdef __cplusplus
}
#endif

#endif /* PERFORM_ENGINE_H */
