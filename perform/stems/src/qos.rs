//! [perflib] Thread QoS for stem separation. A plain `pthread_create` (std::thread, `thread::scope`) does NOT inherit
//! the creating thread's QoS on macOS: every new thread starts at QOS_CLASS_DEFAULT (0x15), just under the UI. The
//! stems runner and its helper threads set theirs explicitly so separation (CPU and the MLX/GPU submit thread) never
//! competes with the main thread (user-interactive) or the audio threads (real-time): batch jobs at utility, a job a
//! deck is waiting for at user-initiated (still below the UI).

pub const UTILITY: u32 = 0x11;
pub const USER_INITIATED: u32 = 0x19;

#[cfg(target_os = "macos")]
extern "C" {
    fn pthread_set_qos_class_self_np(qos: u32, rel: i32) -> i32;
    fn qos_class_self() -> u32;
}

/// The calling thread's QoS class (0 = unspecified / not macOS).
pub fn current() -> u32 {
    #[cfg(target_os = "macos")]
    // SAFETY: reads the calling thread's QoS.
    unsafe {
        qos_class_self()
    }
    #[cfg(not(target_os = "macos"))]
    0
}

/// Set the calling thread's QoS class (no-op for 0 / not macOS).
pub fn set(q: u32) {
    #[cfg(target_os = "macos")]
    if q != 0 {
        // SAFETY: changes only the calling thread's scheduling class.
        unsafe {
            pthread_set_qos_class_self_np(q, 0);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = q;
}

/// Best-effort macOS disk I/O throttling for background worker threads (ADR-0014).
pub fn set_thread_io_throttle() {
    #[cfg(target_os = "macos")]
    {
        const IOPOL_TYPE_DISK: i32 = 0;
        const IOPOL_SCOPE_THREAD: i32 = 1;
        const IOPOL_THROTTLE: i32 = 3;
        extern "C" {
            fn setiopolicy_np(iotype: i32, scope: i32, policy: i32) -> i32;
        }
        // SAFETY: updates only the calling thread's disk I/O policy.
        unsafe {
            let _ = setiopolicy_np(IOPOL_TYPE_DISK, IOPOL_SCOPE_THREAD, IOPOL_THROTTLE);
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    #[test]
    fn scoped_threads_get_the_parents_qos_only_when_set() {
        std::thread::spawn(|| {
            super::set(super::UTILITY);
            assert_eq!(super::current(), super::UTILITY);
            let q = super::current();
            let (plain, set) = std::thread::scope(|sc| {
                let a = sc.spawn(super::current);
                let b = sc.spawn(move || {
                    super::set(q);
                    super::current()
                });
                (a.join().unwrap(), b.join().unwrap())
            });
            assert_ne!(plain, super::UTILITY, "macOS changed: new threads now inherit QoS (the explicit set is harmless)");
            assert_eq!(set, super::UTILITY);
        })
        .join()
        .unwrap();
    }
}
