// SPDX-License-Identifier: MPL-2.0
//! Safe Rust wrapper around vendored `RetroAchievements/rcheevos` `v12.5.0`.
//!
//! # Overview
//!
//! This crate vendors the official MIT-licensed `rcheevos` C library
//! (version `12.5.0`, commit `1433173220a7eaede6a9ed7a18e94117be1821e0`) under
//! `crates/top-rcheevos/vendor/rcheevos/`, compiles it statically through `cc`
//! in `build.rs`, and exposes safe Rust modules for:
//!
//! - [`console`]: console identifiers, display names, and `RetroAchievements`
//!   memory-region maps.
//! - [`hash`]: content MD5 hashing from memory buffers, file paths, or custom
//!   panic-safe [`hash::FileReader`] / [`hash::CdReader`] callbacks.
//! - [`client`]: [`client::RcClient`] lifecycle, authentication, game/media
//!   loading, per-frame evaluation, pause gating, progress serialization,
//!   queries, and event delivery.
//! - [`libretro`]: `rc_libretro` memory-map translation and disallowed
//!   core/setting lookups for hosted third-party libretro cores (ADR-0006
//!   §1.6, Q19).
//!
//! # Module and unsafe boundary
//!
//! ```text
//! src/lib.rs       #![deny(unsafe_code)], public re-exports, version()
//! src/error.rs     RcError codes and rc_error_str() formatting
//! src/console.rs   RC_CONSOLE_* constants, names, MemoryRegion tables
//! src/hash.rs      buffer/file/custom-reader hashing wrappers
//! src/client.rs    RcClient, ServerCallHandle, events, query structs
//! src/libretro.rs  rc_libretro memory regions and denylist checks
//! src/ffi.rs       sole module with #[allow(unsafe_code)] and extern "C" ABI
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Encrypted 3DS hashing is disabled.** `build.rs` defines
//!    `RC_HASH_NO_ENCRYPTED` and omits `src/rhash/hash_encrypted.c` and
//!    `src/rhash/aes.c`; consequently `rc_hash_callbacks_t` omits the
//!    `encryption` struct field `[1]`.
//! 2. **External client and `RAIntegration` DLL bridges are omitted.**
//!    `build.rs` does not define `RC_CLIENT_SUPPORTS_EXTERNAL` or
//!    `RC_CLIENT_SUPPORTS_RAINTEGRATION` and excludes
//!    `src/rc_client_external.c` and `src/rc_client_raintegration.c` `[2]`.
//! 3. **Pause gating allows an immediate repeat.** In hardcore mode
//!    `rc_client_can_pause` permits the first pause and sets the decay counter
//!    to `required_unpaused_frames * 4` (initially `20 * 4 = 80`); calling it
//!    again before any frame runs still succeeds. After one `do_frame`, it
//!    rejects with the remaining frames until the decay reaches
//!    `required_unpaused_frames * 3` `[3]`.
//! 4. **Empty core names look "allowed" in `rc_libretro`.**
//!    `rc_libretro_is_system_allowed` returns allowed for null/empty library
//!    names; per ADR-0006 §1.6, the denylist supplements `TopEmu`'s allowlist
//!    and never replaces it `[4]`.
//! 5. **Custom `FileReader::open` has no userdata parameter.** `rcheevos`'s
//!    `rc_hash_filereader_open_file_handler` takes only `path_utf8`, and
//!    `rc_client_begin_identify_and_load_game` overwrites `iterator.userdata`,
//!    so synchronous custom reader helpers bind readers via a scoped
//!    thread-local guard wrapped in `catch_unwind` `[1][3]`.
//! 6. **Tokens are redacted from `Debug`.** [`client::UserInfo`] implements a
//!    custom [`core::fmt::Debug`] that masks `token` so accidental debug logs
//!    never expose credentials.
//! 7. **Single-threaded affinity.** [`client::RcClient`] and
//!    [`client::ServerCallHandle`] are `!Send` and `!Sync`: an `Rc<Cell<bool>>`
//!    guards callbacks against use-after-drop without locking across reentrant
//!    synchronous completions `[3]`.
//!
//! # Known unknowns
//!
//! - Byte order inside 16-bit words expected by existing Mega Drive
//!   achievement sets (tracked in ADR-0006 §7).
//! - Why Sega CD Word RAM is exposed as 128 KiB (`0x090000..=0x0AFFFF`) when
//!   Word RAM is 256 KiB, and how it maps across Word RAM mode switches
//!   (ADR-0006 §7).
//! - Which `RetroAchievements` console ID applies to 32X CD titles (ADR-0006 §7).
//!
//! # References
//!
//! 1. `RetroAchievements/rcheevos` v12.5.0
//!    (`1433173220a7eaede6a9ed7a18e94117be1821e0`),
//!    `crates/top-rcheevos/vendor/rcheevos/include/rc_hash.h:1-200`, MIT.
//! 2. `RetroAchievements/rcheevos` v12.5.0,
//!    `crates/top-rcheevos/vendor/rcheevos/src/rc_client_external.c:8` and
//!    `crates/top-rcheevos/vendor/rcheevos/src/rc_client_raintegration.c:7`,
//!    MIT.
//! 3. `RetroAchievements/rcheevos` v12.5.0,
//!    `crates/top-rcheevos/vendor/rcheevos/src/rc_client.c:27-28,3046,6473-6490,6670-6714`,
//!    MIT.
//! 4. `RetroAchievements/rcheevos` v12.5.0,
//!    `crates/top-rcheevos/vendor/rcheevos/src/rc_libretro.c:293-370`, MIT.
//! 5. `RetroAchievements/rcheevos` v12.5.0,
//!    `crates/top-rcheevos/vendor/rcheevos/include/rc_client.h:1-934`, MIT.
//! 6. `RetroAchievements/rcheevos` v12.5.0,
//!    `crates/top-rcheevos/vendor/rcheevos/include/rc_consoles.h:1-139`, MIT.
//! 7. `RetroAchievements/rcheevos` v12.5.0,
//!    `crates/top-rcheevos/vendor/rcheevos/src/rc_libretro.h:1-99`, MIT.

#![deny(unsafe_code)]

pub mod client;
pub mod console;
pub mod error;
mod ffi;
pub mod hash;
pub mod libretro;

pub use error::RcError;

/// Returns the packed numeric version of the vendored `rcheevos` library
/// (`major * 1_000_000 + minor * 1_000 + patch`).
#[must_use]
pub fn version() -> u32 {
    ffi::get_version()
}

/// Returns the version string of the vendored `rcheevos` library (e.g. `"12.5.0"`).
#[must_use]
pub fn version_string() -> &'static str {
    ffi::get_version_string()
}
