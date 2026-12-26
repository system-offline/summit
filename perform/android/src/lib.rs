//! JNI bindings for com.willlauer.summit.perform.PerformEngine (see perform/DESIGN.md).
//!
//! Kotlin side (instance or companion/@JvmStatic methods both work: the receiver is ignored):
//!   external fun nativeCreate(): Long
//!   external fun nativeLoad(h: Long, deck: Int, path: String, bpm: Double)   // bpm <= 0 or NaN = unknown
//!   external fun nativeCommand(h: Long, json: String)                         // throws RuntimeException if invalid
//!   external fun nativeState(h: Long): String
//!   external fun nativeMidi(h: Long, bytes: ByteArray)
//!   external fun nativeWaveform(h: Long, deck: Int): ByteArray
//!   external fun nativeDestroy(h: Long)
//!   // additive: LED feedback for the controller Kotlin owns
//!   external fun nativeMidiConnected(h: Long, connected: Boolean)
//!   external fun nativeMidiOut(h: Long): ByteArray                            // bytes to send to the controller
//!
//! The phone is a 2-deck player: the engine has 4 decks (DESIGN.md), but commands for decks 2/3 are refused here and
//! the state JSON carries decks 0/1 only, so the app never sees a deck it has no UI for.

use jni::objects::{JByteArray, JString};
use jni::sys::{jboolean, jdouble, jint, jlong, jobject};
use jni::{Env, EnvUnowned};

use perform_engine::{Engine, OutputConfig};

#[derive(Debug)]
struct PerfError(String);

impl std::fmt::Display for PerfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for PerfError {}
impl From<jni::errors::Error> for PerfError {
    fn from(e: jni::errors::Error) -> Self {
        PerfError(e.to_string())
    }
}
impl From<String> for PerfError {
    fn from(e: String) -> Self {
        PerfError(e)
    }
}

type Policy = jni::errors::ThrowRuntimeExAndDefault;

fn engine<'a>(h: jlong) -> Result<&'a Engine, PerfError> {
    if h == 0 {
        return Err(PerfError("PerformEngine: null handle (destroyed?)".into()));
    }
    // SAFETY: `h` came from Box::into_raw in nativeCreate and stays valid until nativeDestroy.
    Ok(unsafe { &*(h as *const Engine) })
}

fn jstr(env: &Env<'_>, s: &JString<'_>) -> Result<String, PerfError> {
    Ok(s.try_to_string(env)?)
}

/// cpal's AAudio host looks up output devices through Java (AudioManager) and panics with "android context was
/// not initialized" unless ndk-context knows the JavaVM and a Context. An app (not a NativeActivity) has to set it:
/// the Application from ActivityThread.currentApplication(), held as a global ref for the process's life.
fn ensure_android_context(env: &mut Env<'_>) -> Result<(), PerfError> {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if DONE.load(std::sync::atomic::Ordering::SeqCst) {
        return Ok(());
    }
    let app = env
        .call_static_method(
            jni::jni_str!("android/app/ActivityThread"),
            jni::jni_str!("currentApplication"),
            jni::jni_sig!("()Landroid/app/Application;"),
            &[],
        )?
        .l()?;
    if app.is_null() {
        return Err(PerfError("no Application (ActivityThread.currentApplication() is null)".into()));
    }
    let global = env.new_global_ref(app)?;
    let vm = env.get_java_vm()?;
    if !DONE.swap(true, std::sync::atomic::Ordering::SeqCst) {
        // SAFETY: both stay valid for the process: the VM, and a global ref that is never deleted.
        unsafe { ndk_context::initialize_android_context(vm.get_raw().cast(), global.into_raw().cast()) };
    }
    Ok(())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_willlauer_summit_perform_PerformEngine_nativeCreate<'l>(
    mut env: EnvUnowned<'l>,
    _this: jobject,
) -> jlong {
    env.with_env(|env| -> Result<jlong, PerfError> {
        ensure_android_context(env)?;
        // AAudio picks its own burst size; ask for a small buffer, fall back to the default.
        let cfg = OutputConfig { midi_autoconnect: false, buffer_frames: Some(256), ..Default::default() };
        let e = phone_engine(cfg)?;
        Ok(Box::into_raw(Box::new(e)) as jlong)
    })
    .resolve::<Policy>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_willlauer_summit_perform_PerformEngine_nativeLoad<'l>(
    mut env: EnvUnowned<'l>,
    _this: jobject,
    h: jlong,
    deck: jint,
    path: JString<'l>,
    bpm: jdouble,
) {
    env.with_env(|env| -> Result<(), PerfError> {
        let e = engine(h)?;
        let p = jstr(env, &path)?;
        let bpm = if bpm.is_finite() && bpm > 0.0 { Some(bpm) } else { None };
        if !(0..=1).contains(&deck) {
            return Err(PerfError(format!("deck must be 0 or 1, got {deck}")));
        }
        e.load(deck as u8, &p, bpm)?;
        Ok(())
    })
    .resolve::<Policy>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_willlauer_summit_perform_PerformEngine_nativeCommand<'l>(
    mut env: EnvUnowned<'l>,
    _this: jobject,
    h: jlong,
    json: JString<'l>,
) {
    env.with_env(|env| -> Result<(), PerfError> {
        let e = engine(h)?;
        let s = jstr(env, &json)?;
        phone_deck_check(&s).map_err(PerfError)?;
        e.command_json(&s)?;
        Ok(())
    })
    .resolve::<Policy>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_willlauer_summit_perform_PerformEngine_nativeState<'l>(
    mut env: EnvUnowned<'l>,
    _this: jobject,
    h: jlong,
) -> JString<'l> {
    env.with_env(|env| -> Result<JString<'l>, PerfError> {
        let e = engine(h)?;
        Ok(JString::from_str(env, phone_state(e.state_json()))?)
    })
    .resolve::<Policy>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_willlauer_summit_perform_PerformEngine_nativeMidi<'l>(
    mut env: EnvUnowned<'l>,
    _this: jobject,
    h: jlong,
    bytes: JByteArray<'l>,
) {
    env.with_env(|env| -> Result<(), PerfError> {
        let e = engine(h)?;
        let b = env.convert_byte_array(&bytes)?;
        e.midi_in(&b);
        Ok(())
    })
    .resolve::<Policy>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_willlauer_summit_perform_PerformEngine_nativeWaveform<'l>(
    mut env: EnvUnowned<'l>,
    _this: jobject,
    h: jlong,
    deck: jint,
) -> JByteArray<'l> {
    env.with_env(|env| -> Result<JByteArray<'l>, PerfError> {
        let e = engine(h)?;
        let w = e.waveform(deck.clamp(0, 1) as u8).to_bytes();
        Ok(env.byte_array_from_slice(&w)?)
    })
    .resolve::<Policy>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_willlauer_summit_perform_PerformEngine_nativeMidiConnected<'l>(
    mut env: EnvUnowned<'l>,
    _this: jobject,
    h: jlong,
    connected: jboolean,
) {
    env.with_env(|_env| -> Result<(), PerfError> {
        engine(h)?.midi_external_connected(connected);
        Ok(())
    })
    .resolve::<Policy>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_willlauer_summit_perform_PerformEngine_nativeMidiOut<'l>(
    mut env: EnvUnowned<'l>,
    _this: jobject,
    h: jlong,
) -> JByteArray<'l> {
    env.with_env(|env| -> Result<JByteArray<'l>, PerfError> {
        let out = engine(h)?.take_midi_out();
        Ok(env.byte_array_from_slice(&out)?)
    })
    .resolve::<Policy>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_willlauer_summit_perform_PerformEngine_nativeDestroy<'l>(
    mut env: EnvUnowned<'l>,
    _this: jobject,
    h: jlong,
) {
    env.with_env(|_env| -> Result<(), PerfError> {
        if h != 0 {
            // SAFETY: matches Box::into_raw in nativeCreate; Kotlin must not use `h` afterwards.
            drop(unsafe { Box::from_raw(h as *mut Engine) });
        }
        Ok(())
    })
    .resolve::<Policy>()
}

/// Phone decks: 0 and 1.
const PHONE_DECKS: u64 = 2;

/// Refuses a command addressed to deck 2/3 (the engine would accept it; the phone has no UI for those decks).
fn phone_deck_check(json: &str) -> Result<(), String> {
    let v: serde_json::Value = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(_) => return Ok(()), // the engine reports bad JSON itself
    };
    for key in ["deck", "from"] {
        if let Some(d) = v.get(key).and_then(serde_json::Value::as_u64) {
            if d >= PHONE_DECKS {
                return Err(format!("{key} must be 0 or 1 on the phone, got {d}"));
            }
        }
    }
    Ok(())
}

/// The engine as the phone runs it: SYNC takes the other deck's tempo and never moves the track (as on the Mac).
fn phone_engine(cfg: OutputConfig) -> Result<Engine, String> {
    let e = Engine::new(cfg)?;
    e.command_json(r#"{"type":"sync_phase","on":false}"#)?;
    Ok(e)
}

/// The state JSON with `decks` cut to the phone's two.
fn phone_state(json: String) -> String {
    let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&json) else { return json };
    if let Some(d) = v.get_mut("decks").and_then(serde_json::Value::as_array_mut) {
        d.truncate(PHONE_DECKS as usize);
    }
    v.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_is_two_decks() {
        assert!(phone_deck_check(r#"{"type":"play","deck":1}"#).is_ok());
        assert!(phone_deck_check(r#"{"type":"play","deck":2}"#).is_err());
        assert!(phone_deck_check(r#"{"type":"crossfader","value":0.5}"#).is_ok());
        let e = Engine::new(OutputConfig::null(44_100)).unwrap();
        let s: serde_json::Value = serde_json::from_str(&phone_state(e.state_json())).unwrap();
        assert_eq!(s["decks"].as_array().unwrap().len(), 2);
    }

    /// SYNC on the phone: the other deck's tempo, and the track stays where it is.
    #[test]
    fn sync_does_not_move_the_track() {
        let e = phone_engine(OutputConfig::null(48_000)).unwrap();
        let until = |f: &dyn Fn(&perform_engine::State) -> bool| {
            for _ in 0..600 {
                if f(&e.state()) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("timed out");
        };
        for (d, bpm) in [(0u8, 126.0), (1, 120.0)] {
            let quiet = perform_engine::Track::from_samples(vec![0.0; 2 * 48_000 * 60], 48_000, Some(bpm));
            e.load_track(d, quiet, "t").unwrap();
        }
        until(&|s| s.decks[..2].iter().all(|d| d.status == "ready"));
        e.command_json(r#"{"type":"play","deck":0}"#).unwrap();
        until(&|s| s.decks[0].position > 0.2);
        e.command_json(r#"{"type":"seek","deck":1,"seconds":10.2}"#).unwrap();
        e.command_json(r#"{"type":"sync_mode","deck":1,"on":true}"#).unwrap();
        until(&|s| (s.decks[1].rate - 1.05).abs() < 1e-6);
        std::thread::sleep(std::time::Duration::from_millis(100));
        let s = e.state();
        assert!((s.decks[1].position - 10.2).abs() < 1e-3, "moved to {}", s.decks[1].position);
    }
}
