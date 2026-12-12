// SPDX-License-Identifier: MPL-2.0
//! Best-effort host scheduling for threads that feed audio or the display.

/// Request interactive `QoS` once on each calling macOS thread. Other hosts keep
/// their default scheduling. Safe to call from an SDL-owned audio callback.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)] // The only runtime FFI: no pointers, current thread only.
pub fn interactive() {
    use std::cell::Cell;
    thread_local! {
        static ATTEMPTED: Cell<bool> = const { Cell::new(false) };
    }
    if ATTEMPTED.replace(true) {
        return;
    }
    // SAFETY: this API accepts scalar constants and affects only this thread.
    // Failure is an errno return value, never a reason to stop playback.
    let error = unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0)
    };
    if error != 0 {
        log::debug!(
            "could not request interactive thread QoS: {}",
            std::io::Error::from_raw_os_error(error)
        );
    }
}

#[cfg(not(target_os = "macos"))]
pub fn interactive() {}
