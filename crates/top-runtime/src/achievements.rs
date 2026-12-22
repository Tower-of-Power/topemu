// SPDX-License-Identifier: MPL-2.0
//! Pure-Rust `RetroAchievements` hook contract for `top-runtime`
//! (ADR-0022 §§2, 5; ADR-0005 §§9–10).
//!
//! This module carries zero dependency on `top-rcheevos` or
//! `top-achievements` so `top-runtime` stays pure Rust and `wasm32`-clean.
//! The desktop shell (`top-app`) supplies an implementation backed by
//! `top-achievements`; unit tests supply a fake implementation.

use top_host_api::AchievementMemory;

/// Runtime lifecycle hook notified strictly on confirmed frame cuts, paused
/// idle ticks, resets, media swaps, pause rate-limit queries, and Softcore
/// sidecar progress save/load (ADR-0022 §§2, 5; ADR-0005 §§9–10).
///
/// All methods execute on the core thread and must be non-blocking.
pub trait AchievementHook: Send {
    /// Called once after a **confirmed** frame cut completes — never on
    /// speculative run-ahead frames. `memory` is borrowed only for the
    /// duration of the call and must not be retained.
    fn on_confirmed_frame(&mut self, memory: &dyn AchievementMemory);

    /// Called once after a **confirmed** hosted libretro frame cut completes
    /// — never on speculative run-ahead frames. `memory` borrows the core's
    /// live `SET_MEMORY_MAPS` descriptors and raw `SYSTEM_RAM`/`SAVE_RAM`
    /// slices strictly for the duration of the call and must not be retained.
    fn on_hosted_confirmed_frame(&mut self, memory: &top_libretro_host::HostedMemoryView<'_>) {
        let _ = memory;
    }

    /// Called periodically while the runtime is paused (`status.paused`) so
    /// background achievement work (for example `rc_client_idle`) can advance.
    /// Never called while actively running.
    fn on_idle(&mut self);

    /// Called when the guest is reset (`HostEventKind::Reset`).
    fn on_reset(&mut self);

    /// Called when the active media disc index changes
    /// (`HostEventKind::DiscIndex`).
    fn on_media_changed(&mut self, disc_index: u32);

    /// Queries whether a player pause is permitted right now under Hardcore.
    ///
    /// # Errors
    /// Returns `Err(frames_remaining)` when pause is rate-limited (backed by
    /// `rc_client_can_pause`).
    fn can_pause(&mut self) -> Result<(), u32>;

    /// Returns whether Hardcore achievement mode is currently active in the
    /// hook.
    #[must_use]
    fn is_hardcore(&self) -> bool;

    /// Captures Softcore achievement progress as opaque sidecar bytes without
    /// altering core savestate bytes.
    fn serialize_progress(&mut self) -> Option<Vec<u8>>;

    /// Restores Softcore achievement progress from opaque sidecar bytes.
    fn deserialize_progress(&mut self, bytes: &[u8]);
}
