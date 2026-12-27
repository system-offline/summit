//! [perf] Waking the engine's worker threads. They wait on a condition instead of polling on short
//! sleeps (the engine used to wake the CPU ~220 times a second with nothing to do), and the output
//! thread can stop the device while every deck is empty: a command, a load or a recording starts it.
//! Never used from the audio thread.
use std::sync::atomic::{fence, AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

#[derive(Default)]
pub struct Waker {
    m: Mutex<bool>,
    cv: Condvar,
}

impl Waker {
    /// End the current (or the next) `wait` now.
    pub fn notify(&self) {
        *self.m.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.cv.notify_all();
    }
    /// Sleep for `d`, or until `notify` (true).
    pub fn wait(&self, d: Duration) -> bool {
        let mut g = self.m.lock().unwrap_or_else(|e| e.into_inner());
        if !*g {
            g = self.cv.wait_timeout(g, d).unwrap_or_else(|e| e.into_inner()).0;
        }
        std::mem::take(&mut *g)
    }
}

/// How long every deck must have been empty and silent before the device is let go.
pub const IDLE_AFTER: Duration = Duration::from_secs(20);

/// Shared by the core's handle (which wakes the output) and the output thread.
#[derive(Default)]
pub struct OutputWake {
    pub waker: Waker,
    suspended: AtomicBool,
    poked: AtomicBool,
    /// The device has just been started again: the next buffer is the first.
    slept: AtomicBool,
    /// Written by the audio thread after each buffer: nothing loaded, nothing sounding, nothing recording.
    pub empty: AtomicBool,
}

impl OutputWake {
    /// After something was queued for the core (or is about to be): start the device if it is stopped.
    #[inline]
    pub fn poke(&self) {
        // Pairs with `suspend`: either this sees `suspended`, or the output thread sees `poked`.
        self.poked.store(true, Ordering::SeqCst);
        fence(Ordering::SeqCst);
        if self.suspended.load(Ordering::SeqCst) {
            self.waker.notify();
        }
    }
    pub fn suspended(&self) -> bool {
        self.suspended.load(Ordering::SeqCst)
    }
    /// Something was queued since the last call.
    pub(crate) fn take_poke(&self) -> bool {
        self.poked.swap(false, Ordering::SeqCst)
    }
    /// About to stop the device; false (and nothing changed) if something was queued meanwhile.
    pub(crate) fn suspend(&self) -> bool {
        self.suspended.store(true, Ordering::SeqCst);
        fence(Ordering::SeqCst);
        if self.take_poke() || !self.empty.load(Ordering::SeqCst) {
            self.suspended.store(false, Ordering::SeqCst);
            return false;
        }
        true
    }
    pub(crate) fn resume(&self) {
        if self.suspended.swap(false, Ordering::SeqCst) {
            self.slept.store(true, Ordering::SeqCst);
        }
    }
    /// Whether the device has started again since the last call. (Audio thread.)
    #[inline]
    pub(crate) fn take_slept(&self) -> bool {
        self.slept.load(Ordering::Relaxed) && self.slept.swap(false, Ordering::SeqCst)
    }
}
