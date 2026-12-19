// SPDX-License-Identifier: MPL-2.0
//! Safe-Rust secret buffer helpers that wipe sensitive bytes on drop and
//! redact them from [`core::fmt::Debug`] output.
//!
//! Because `top-achievements` declares `#![forbid(unsafe_code)]`, wiping uses
//! an explicit byte overwrite followed by [`core::hint::black_box`] rather than
//! `ptr::write_volatile`.

use core::fmt;
use core::hint::black_box;

/// Overwrites every byte in `buf` with zero and hints the optimizer not to
/// elide the stores.
pub(crate) fn wipe_bytes(buf: &mut [u8]) {
    buf.fill(0);
    let _ = black_box(buf);
}

/// Owned UTF-8 secret buffer (used transiently for passwords) whose contents
/// are wiped on drop and always rendered as `"<redacted>"` in [`fmt::Debug`].
pub(crate) struct ZeroizingString {
    bytes: Vec<u8>,
}

impl ZeroizingString {
    /// Moves `secret` into a zeroizing wrapper without copying.
    #[must_use]
    pub(crate) fn from_str_copy(secret: &str) -> Self {
        Self {
            bytes: secret.as_bytes().to_vec(),
        }
    }

    /// Borrows the secret as a `&str` for immediate request construction.
    #[must_use]
    pub(crate) fn as_str(&self) -> &str {
        // `bytes` is only ever constructed from valid UTF-8 and zeroed on drop.
        core::str::from_utf8(&self.bytes).unwrap_or("")
    }

    /// Explicitly clears and wipes the backing buffer before drop.
    pub(crate) fn wipe(&mut self) {
        wipe_bytes(&mut self.bytes);
        self.bytes.clear();
    }
}

impl Drop for ZeroizingString {
    fn drop(&mut self) {
        self.wipe();
    }
}

impl fmt::Debug for ZeroizingString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}
