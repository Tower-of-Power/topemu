// SPDX-License-Identifier: MPL-2.0
//! Rewind for both seats of a pair, at its common delivery cuts.
//!
//! One checkpoint holds both consoles, the link and both LCD panels, so a cut
//! needs no stored picture: the panels draw it again. The print journal stays
//! with the session, so a page that comes out again is not printed twice.
//!
//! A pair on a telephone line has no history, because the other end of the
//! line would not go back with it.

use super::{GbPairExt as _, GbPairSession, PAIR_DELIVERY_TICKS, StateError, state_error};
use crate::{RewindCapture, RewindResult, rewind::Ring};

impl GbPairSession {
    /// Set the byte and older-cut limits, and keep the history that fits.
    /// Refuses limits that cannot hold one state, and a pair on a telephone
    /// line.
    pub fn configure_rewind(&mut self, byte_limit: usize, field_limit: usize) -> bool {
        if self.handset.is_some()
            || field_limit == 0
            || byte_limit < self.system.gb_pair_state_len()
        {
            return false;
        }
        let field_limit = field_limit.min(usize::MAX - 1);
        if let Some(ring) = &mut self.rewind {
            ring.resize_limits(byte_limit, field_limit);
        } else {
            self.rewind = Some(Ring::new(byte_limit, field_limit));
        }
        true
    }

    pub fn disable_rewind(&mut self) {
        self.rewind = None;
    }

    /// Retained cuts strictly before the live cut.
    #[must_use]
    pub fn rewind_available(&self) -> usize {
        let ring = self.rewind.as_ref();
        ring.map_or(0, |ring| ring.available(self.cut()))
    }

    /// Retained cuts and their size, plus whether the byte limit has shortened
    /// the requested history.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.rewind.as_ref().map_or((0, 0, false), Ring::usage)
    }

    /// Capture the current delivery cut once. The returned job may compress
    /// the checkpoint on another thread.
    ///
    /// # Errors
    /// Refuses a provisional or incompatible state.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        let cut = self.cut();
        let len = self.system.gb_pair_state_len();
        let Some(ring) = &mut self.rewind else {
            return Ok(None);
        };
        if !cut.edge.is_multiple_of(PAIR_DELIVERY_TICKS) || ring.ends_at(cut) {
            return Ok(None);
        }
        let index = cut.edge / PAIR_DELIVERY_TICKS;
        ring.capture(&mut self.system, &mut self.scratch, (index, len), None)
    }

    /// Accept a compressed checkpoint while its rewind branch is live.
    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.rewind.as_mut().is_some_and(|ring| ring.accept(result))
    }

    /// Go back to an earlier retained cut on both seats. The battery images of
    /// that cut become the ones to save. A recording in progress ends.
    ///
    /// # Errors
    /// Refuses an unavailable cut or an invalid image.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        let cut = self.cut();
        let ring = self.rewind.as_mut().ok_or(StateError::Unsupported)?;
        ring.restore_cut(cut, fields, |image| {
            self.system
                .gb_pair_decode(image, &mut self.scratch)
                .map_err(state_error)
        })?;
        self.movie = None;
        self.restored();
        self.confirm_saves();
        Ok(())
    }
}
