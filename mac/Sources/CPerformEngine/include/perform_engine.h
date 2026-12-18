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

#define PE_ABI_VERSION 1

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
    uint32_t buffer_frames;  /* 0 = default (256) */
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
    uint8_t _pad[6];
    uint64_t load_gen;       /* changes on every load / eject: refetch the waveform when it does */
    double position;         /* seconds (latency-compensated) */
    double duration;         /* seconds */
    double rate;             /* playback rate, 1 = normal */
    double pitch;            /* fader −1..1 (may sit outside after sync) */
    double pitch_range;      /* percent: 8, 16 or 50 */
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
} PEDeckFrame;

typedef struct PEFrame {
    PEDeckFrame decks[2];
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
} PEFrame;

#if defined(__STDC_VERSION__) || defined(__cplusplus)
_Static_assert(sizeof(PEDeckFrame) == 232, "PEDeckFrame layout");
_Static_assert(sizeof(PEFrame) == 552, "PEFrame layout");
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
    PE_CMD_PITCH_RANGE = 9,      /* deck, value = percent (8, 16, 50) */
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
};

enum { PE_JOG_SCRATCH = 0, PE_JOG_NUDGE = 1, PE_JOG_SEEK = 2 };
enum { PE_EQ_LOW = 0, PE_EQ_MID = 1, PE_EQ_HIGH = 2 };
enum { PE_HOTCUE_SET = 0, PE_HOTCUE_TRIGGER = 1, PE_HOTCUE_CLEAR = 2 };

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
/* Waveform of deck: 3 bytes per bin (low, mid, high peak), *out_len = bins × 3,
 * *bins_per_second (150). NULL with *out_len = 0 when the deck has no track. Free with pe_bytes_free. */
uint8_t *pe_waveform(const PEEngine *h, int32_t deck, uint32_t *bins_per_second, size_t *out_len);
void pe_bytes_free(uint8_t *p, size_t len);
void pe_string_free(char *s);

/* ------------------------------------------------------------------ MIDI */

/* The engine owns CoreMIDI and auto-connects to the DJControl by itself (midi_autoconnect).
 * These are for picking another port, tests, and other transports. */
int32_t pe_midi_in(const PEEngine *h, const uint8_t *bytes, size_t len);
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

typedef struct PELightFrame {
    bool enabled;
    bool running;
    bool blackout;
    bool follow_master;
    bool output_ok;      /* an output is set and its last send succeeded */
    uint8_t _pad[3];
    uint32_t fixture_count;
    float fps;           /* measured render rate (target 44) */
    float render_us;     /* render + send per frame, µs */
    float master;        /* master dimmer 0..1 */
    uint64_t frames;
    int32_t deck_light[2]; /* PE_LIGHT_DECK_* */
    float weights[2];      /* per-deck mix weight (volume² × crossfader), 0 = not contributing */
    double positions[2];  /* seconds each deck was rendered at */
    uint32_t jobs_running;
    uint32_t _pad2;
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

_Static_assert(sizeof(PELightFrame) == 72, "PELightFrame layout");
_Static_assert(sizeof(PELightFixture) == 24, "PELightFixture layout");
_Static_assert(sizeof(PELightJob) == 16, "PELightJob layout");

/* On/off. venue: NULL/"" = "MAIN"; a saved venue name (~/summit/data/lighting/venues/<name>.json,
 * imported read-only from the active SoundSwitch project on first use); a path to a venue JSON file;
 * or venue JSON. Re-enabling replaces the running system. The output starts as NONE. */
int32_t pe_light_enable(const PEEngine *h, const char *venue);
int32_t pe_light_disable(const PEEngine *h);
bool pe_light_enabled(const PEEngine *h);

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
 * | {"type":"autoloop","name":"dynamic"|"upbeat"|"smooth"|"random"|null} (also accepted while off). */
int32_t pe_light_command(const PEEngine *h, const char *json);

/* State. pe_light_frame / pe_light_fixtures are per-display-frame (struct copies, no allocation). */
int32_t pe_light_frame(const PEEngine *h, PELightFrame *out);
/* Fills out[0..cap]; returns the fixture count (may exceed cap), 0 when off. */
int32_t pe_light_fixtures(const PEEngine *h, PELightFixture *out, size_t cap);
/* The 512 slots last rendered for a venue universe (0-based) into out[512]. */
int32_t pe_light_dmx(const PEEngine *h, int32_t universe, uint8_t *out);
char *pe_light_venue_json(const PEEngine *h);   /* running venue (fixtures, patch, positions, groups) */
char *pe_light_status_json(const PEEngine *h);  /* output name/error, show ids, settings, styles, autoloops */
char *pe_light_venues_json(void);               /* {"saved":[…],"soundswitch":[…],"soundswitch_project"} */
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
/* Drained JSON array of app requests: load {deck}, next_track {deck}, instant_double {deck},
 * browse {delta}, browse_press, back. Free with pe_string_free. Poll with the display frame. */
char *pe_controller_events_json(const PEEngine *h);
/* on: look for the unit and hold it (default on with MIDI autoconnect); off releases it.
 * auto_audio: switch audio to the AZ's channels while it is live. */
int32_t pe_xdjaz_enable(const PEEngine *h, bool on, bool auto_audio);
/* Controller-check data: {"enabled","connected","live","sessions","error","audio","shift",
 * "vinyl","pad_mode","recent":[{"bytes","command","note"}]}. Also in pe_state_json as "xdjaz". */
char *pe_xdjaz_state_json(const PEEngine *h);
/* device NULL = default output (headphone mix); else external-mixer mode on the first output
 * whose name contains device: deck 1 on channels pair0/pair0+1, deck 2 on pair1/pair1+1. */
int32_t pe_set_output_route(const PEEngine *h, const char *device, int32_t pair0, int32_t pair1);

#ifdef __cplusplus
}
#endif

#endif /* PERFORM_ENGINE_H */
