//! [perf] A sequence lock with two slots for small `Copy` state: one writer at a time (the audio
//! thread, or a writer already serialised by its own mutex), any number of readers that never block
//! the writer and never take a lock. The writer fills the spare slot, then moves the version on to it,
//! so there is always a complete value to read: a writer the scheduler stops in the middle of a write
//! costs the readers nothing (with one slot they spun until it ran again, tens of ms on a busy Mac).
//! A reader starts over only when a whole publish was finished while it read.
use std::cell::UnsafeCell;
use std::sync::atomic::{fence, AtomicU64, Ordering};

/// [zerocopy] `repr(C)`: `seq` (u64) then the two slots, so a C reader can map it (`PEShared`).
/// `seq` counts publishes; the latest complete value is in slot `seq & 1`.
#[repr(C)]
pub struct SeqLock<T: Copy> {
    seq: AtomicU64,
    slots: UnsafeCell<[T; 2]>,
}

// SAFETY: readers copy out with a version check (torn copies are discarded); writes are
// exclusive by contract (`write` is called by one thread at a time).
unsafe impl<T: Copy + Send> Sync for SeqLock<T> {}
unsafe impl<T: Copy + Send> Send for SeqLock<T> {}

impl<T: Copy> SeqLock<T> {
    pub fn new(v: T) -> Self {
        SeqLock { seq: AtomicU64::new(0), slots: UnsafeCell::new([v; 2]) }
    }

    /// The spare slot, and the version it will be. The fence keeps its writes after the publish that made it the
    /// spare one: a reader still on it that meets any of them finds the version moved on, and starts over.
    #[inline]
    fn spare(&self) -> (*mut T, u64) {
        let v = self.seq.load(Ordering::Relaxed).wrapping_add(1);
        fence(Ordering::Release);
        (self.slot_ptr(v) as *mut T, v)
    }

    /// Publish `v`. Callers must not write concurrently (single writer).
    #[inline]
    pub fn write(&self, v: T) {
        let (slot, n) = self.spare();
        // SAFETY: single writer; readers of this slot detect the overlap through `seq`.
        unsafe { std::ptr::write_volatile(slot, v) };
        self.seq.store(n, Ordering::Release);
    }

    /// For tests: `write`, stopped half-way through the value while `mid` runs.
    #[doc(hidden)]
    pub fn write_stopped(&self, v: T, mid: impl FnOnce()) {
        let (slot, n) = self.spare();
        let (from, to, len) = (&v as *const T as *const u8, slot as *mut u8, std::mem::size_of::<T>());
        // SAFETY: as in `write`, in two halves.
        unsafe { std::ptr::copy_nonoverlapping(from, to, len / 2) };
        mid();
        unsafe { std::ptr::copy_nonoverlapping(from.add(len / 2), to.add(len / 2), len - len / 2) };
        self.seq.store(n, Ordering::Release);
    }

    /// [zerocopy] One attempt: the latest complete value, or None if a publish was finished meanwhile
    /// (never because one is under way).
    #[inline]
    pub fn try_read(&self) -> Option<T> {
        let v = self.seq.load(Ordering::Acquire);
        // SAFETY: may race a write; discarded below if it did.
        let x = unsafe { std::ptr::read_volatile(self.slot_ptr(v)) };
        fence(Ordering::Acquire);
        (self.seq.load(Ordering::Relaxed) == v).then_some(x)
    }

    /// [zerocopy] Address of the slot version `v` is in (stable for the lock's life), for in-place readers.
    #[inline]
    pub fn slot_ptr(&self, v: u64) -> *const T {
        // SAFETY: in bounds (0 or 1).
        unsafe { (self.slots.get() as *const T).add((v & 1) as usize) }
    }

    /// The latest complete value. Lock-free; never waits for a writer.
    #[inline]
    pub fn read(&self) -> T {
        loop {
            // (`try_read` spelled out: a frame through an Option is one more copy, 40 ns)
            let v = self.seq.load(Ordering::Acquire);
            // SAFETY: may race a write; the copy is discarded below if it did.
            let x = unsafe { std::ptr::read_volatile(self.slot_ptr(v)) };
            fence(Ordering::Acquire);
            if self.seq.load(Ordering::Relaxed) == v {
                return x;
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

    /// CPU time this thread has used, ns.
    #[cfg(target_os = "macos")]
    fn cpu_ns() -> u64 {
        extern "C" {
            fn clock_gettime_nsec_np(clock: u32) -> u64;
        }
        unsafe { clock_gettime_nsec_np(16) } // CLOCK_THREAD_CPUTIME_ID
    }

    /// The scheduler stops the writer half-way through a value (33-39 ms were measured on a busy Mac). Readers go on
    /// with the last complete one meanwhile: the writer here waits for 10 000 reads of each of them, so a reader that
    /// waits for the writer fails after 10 s whatever the machine is doing.
    #[test]
    #[cfg(target_os = "macos")]
    fn a_stopped_writer_never_holds_a_reader() {
        use std::sync::atomic::{AtomicBool, AtomicU64};
        use std::time::{Duration, Instant};
        let l = SeqLock::new([0u64; 288]); // about a frame region
        let reads = [const { AtomicU64::new(0) }; 3];
        let (stopped, done, gave_up) = (AtomicBool::new(false), AtomicBool::new(false), AtomicBool::new(false));
        let worst = std::thread::scope(|s| {
            let readers: Vec<_> = reads
                .iter()
                .map(|n| {
                    let (l, stopped, done) = (&l, &stopped, &done);
                    s.spawn(move || {
                        let (mut worst, mut last) = (0, 0);
                        while !done.load(Ordering::SeqCst) {
                            let during = stopped.load(Ordering::SeqCst);
                            let c = cpu_ns();
                            let v = l.read();
                            let ns = cpu_ns() - c;
                            assert!(v.iter().all(|x| *x == v[0]), "torn read");
                            assert!(v[0] >= last, "went back");
                            last = v[0];
                            if during {
                                worst = worst.max(ns);
                                n.fetch_add(1, Ordering::SeqCst);
                            }
                        }
                        worst
                    })
                })
                .collect();
            for i in 1..=5u64 {
                for k in 0..200 {
                    l.write([i * 1000 + k; 288]);
                }
                let from: Vec<u64> = reads.iter().map(|n| n.load(Ordering::SeqCst)).collect();
                l.write_stopped([i * 1000 + 999; 288], || {
                    stopped.store(true, Ordering::SeqCst);
                    let t = Instant::now();
                    while t.elapsed() < Duration::from_millis(50) || reads.iter().zip(&from).any(|(n, f)| n.load(Ordering::SeqCst) < f + 10_000) {
                        if t.elapsed() > Duration::from_secs(10) {
                            gave_up.store(true, Ordering::SeqCst);
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    stopped.store(false, Ordering::SeqCst);
                });
                if gave_up.load(Ordering::SeqCst) {
                    break;
                }
            }
            done.store(true, Ordering::SeqCst);
            readers.into_iter().map(|r| r.join().unwrap()).max().unwrap()
        });
        let n = reads.map(|n| n.into_inner());
        println!("[seqlock] writer stopped 5 times for 50 ms or more: {n:?} reads meanwhile, worst CPU time in one {:.1} us", worst as f64 / 1e3);
        assert!(!gave_up.into_inner(), "readers waited for a stopped writer: {n:?} reads");
        assert!(worst < 500_000, "a read used {worst} ns of CPU time");
    }
}
