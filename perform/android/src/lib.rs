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
        let e = Engine::new(cfg)?;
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
        Ok(JString::from_str(env, e.state_json())?)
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
