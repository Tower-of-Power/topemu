// SPDX-License-Identifier: MPL-2.0
//! Rewind checkpoints at field cuts. Every cut a retained field ends at is a
//! canonical Positional image, so the ring needs no field-length assumption.
use top_core::a2600::{A2600Ext, A2600StateExt};
use top_host_api::StateError;

use super::A2600Session;
use crate::{RewindCapture, RewindResult, rewind::Ring, state::positional_error};

const DEFAULT_FIELDS: usize = 600;

impl A2600Session {
    /// Start a fresh rewind ring with at most this many stored payload bytes
    /// and 600 fields of history. Returns false if a keyframe exceeds the limit.
    pub fn enable_rewind(&mut self, byte_limit: usize) -> bool {
        self.configure_rewind(byte_limit, DEFAULT_FIELDS)
    }

    pub fn configure_rewind(&mut self, byte_limit: usize, field_limit: usize) -> bool {
        // Rewind rebuilds speculative history, which a claim forbids.
        if self.claim.is_some()
            || field_limit == 0
            || self.positional_len() + core::mem::size_of::<usize>() * 16 > byte_limit
        {
            self.disable_rewind();
            return false;
        }
        self.states.rewind = Some(Ring::new(byte_limit, field_limit.min(usize::MAX - 1)));
        true
    }

    pub fn disable_rewind(&mut self) {
        self.states.rewind = None;
    }

    pub(crate) fn clear_rewind(&mut self) {
        if let Some(ring) = &mut self.states.rewind {
            ring.clear();
        }
    }

    /// `(entries, payload bytes, memory limited)`.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.states
            .rewind
            .as_ref()
            .map_or((0, 0, false), Ring::usage)
    }

    /// Capture the current cut unless the ring already ends there. A refused
    /// capture (a provisional cut) leaves the ring as it was.
    pub(super) fn checkpoint_rewind(&mut self) {
        let _ = self.capture_rewind();
    }

    /// # Errors
    /// Refuses a provisional or invalid checkpoint.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        let cut = self.cut();
        let len = self.positional_len();
        let sequence = self
            .system
            .a2600_timing()
            .boundary()
            .map_or(0, |boundary| boundary.sequence);
        let Some(ring) = &mut self.states.rewind else {
            return Ok(None);
        };
        if ring.ends_at(cut) {
            return Ok(None);
        }
        ring.capture(
            &mut self.system,
            &mut self.states.scratch,
            (sequence, len),
            None,
        )
    }

    /// The latest capture's bytes, for a worker to compress.
    pub fn take_rewind_capture(&mut self) -> Option<RewindCapture> {
        self.states.rewind.as_ref()?.latest_capture()
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.states
            .rewind
            .as_mut()
            .is_some_and(|ring| ring.accept(result))
    }

    /// Fields the ring can still step back.
    #[must_use]
    pub fn rewind_available(&self) -> usize {
        self.states
            .rewind
            .as_ref()
            .map_or(0, |ring| ring.available(self.cut()))
    }

    /// Step back `fields` retained fields.
    ///
    /// # Errors
    /// Refuses an unavailable cut, an active claim or an invalid image.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        if self.claim.is_some() {
            return Err(StateError::Refused);
        }
        let cut = self.cut();
        let states = &mut *self.states;
        let ring = states.rewind.as_mut().ok_or(StateError::Unsupported)?;
        let system = &mut self.system;
        ring.restore_cut(cut, fields, |bytes| {
            system
                .a2600_decode(bytes, &mut states.scratch)
                .map_err(positional_error)
        })?;
        self.cold_boot_invalidated = true;
        self.restored_timeline();
        Ok(())
    }
}
