//! [perf] A sequence lock for small `Copy` state: one writer at a time (the audio thread, or a
//! writer already serialised by its own mutex), any number of readers that never block the
//! writer and never take a lock. A reader retries only if it overlapped a write (a few hundred
//! nanoseconds of copying), so the UI's frame read is bounded by a copy, not by whoever holds a
//! mutex.
use std::cell::UnsafeCell;
use std::sync::atomic::{fence, AtomicU64, Ordering};

/// [zerocopy] `repr(C)`: `seq` (u64) then the value, so a C reader can map it (`PEShared`).
#[repr(C)]
pub struct SeqLock<T: Copy> {
    seq: AtomicU64,
    data: UnsafeCell<T>,
}

// SAFETY: readers copy out with a version check (torn copies are discarded); writes are
// exclusive by contract (`write` is called by one thread at a time).
unsafe impl<T: Copy + Send> Sync for SeqLock<T> {}
unsafe impl<T: Copy + Send> Send for SeqLock<T> {}

impl<T: Copy> SeqLock<T> {
    pub fn new(v: T) -> Self {
        SeqLock { seq: AtomicU64::new(0), data: UnsafeCell::new(v) }
    }

    /// Publish `v`. Callers must not write concurrently (single writer).
    #[inline]
    pub fn write(&self, v: T) {
        let s = self.seq.load(Ordering::Relaxed);
        self.seq.store(s.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release);
        // SAFETY: single writer; readers detect the overlap through `seq`.
        unsafe { std::ptr::write_volatile(self.data.get(), v) };
        self.seq.store(s.wrapping_add(2), Ordering::Release);
    }

    /// [zerocopy] One attempt: the latest complete value, or None if it overlapped a write.
    /// Bounded (no spinning on a writer that may be preempted): safe on the audio thread.
    #[inline]
    pub fn try_read(&self) -> Option<T> {
        let s1 = self.seq.load(Ordering::Acquire);
        if s1 & 1 == 1 {
            return None;
        }
        // SAFETY: may race a write; discarded below if it did.
        let v = unsafe { std::ptr::read_volatile(self.data.get()) };
        fence(Ordering::Acquire);
        (self.seq.load(Ordering::Relaxed) == s1).then_some(v)
    }

    /// [zerocopy] Address of the guarded value (stable for the lock's life), for in-place readers.
    pub fn data_ptr(&self) -> *const T {
        self.data.get()
    }

    /// The latest complete value. Lock-free; wait-free unless it overlaps a write.
    #[inline]
    pub fn read(&self) -> T {
        loop {
            let s1 = self.seq.load(Ordering::Acquire);
            if s1 & 1 == 1 {
                std::hint::spin_loop();
                continue;
            }
            // SAFETY: may race a write; the copy is discarded below if it did.
            let v = unsafe { std::ptr::read_volatile(self.data.get()) };
            fence(Ordering::Acquire);
            if self.seq.load(Ordering::Relaxed) == s1 {
                return v;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn readers_never_see_a_torn_value() {
        let l = Arc::new(SeqLock::new([0u64; 64]));
        let w = {
            let l = l.clone();
            std::thread::spawn(move || {
                for i in 1..200_000u64 {
                    l.write([i; 64]);
                }
            })
        };
        let mut last = 0;
        while !w.is_finished() {
            let v = l.read();
            assert!(v.iter().all(|&x| x == v[0]), "torn read");
            assert!(v[0] >= last);
            last = v[0];
        }
        w.join().unwrap();
    }
}
