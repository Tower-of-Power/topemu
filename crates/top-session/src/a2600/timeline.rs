// SPDX-License-Identifier: MPL-2.0
//! Rewind checkpoints at field cuts. Every cut a retained field ends at is a
//! canonical cut, so the history needs no field-length assumption. The shown
//! picture is stored packed beside each cut (ADR-0071 §3.4), because the TIA
//! races the beam and a field cannot be redrawn from restored memory.
use alloc::sync::Arc;
use top_host_api::StateError;

use super::A2600Session;
use crate::{
    HostedRewindPicture, RewindCapture, RewindResult, history::History,
    hosted_rewind::StoredPicture,
};

const DEFAULT_FIELDS: usize = 600;

impl A2600Session {
    /// Start a fresh rewind history with at most this many bytes and 600
    /// fields. Returns false if the state does not fit the limit.
    pub fn enable_rewind(&mut self, byte_limit: usize) -> bool {
        self.clear_rewind();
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
        if let Some(history) = &mut self.states.rewind {
            history.set_limits(byte_limit, field_limit);
        } else {
            self.states.rewind = Some(History::new(&self.system, byte_limit, field_limit));
        }
        true
    }

    pub fn disable_rewind(&mut self) {
        self.states.rewind = None;
    }

    pub(crate) fn clear_rewind(&mut self) {
        if let Some(history) = &mut self.states.rewind {
            history.forget();
        }
    }

    /// `(cuts, bytes, memory limited)`.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.states
            .rewind
            .as_ref()
            .map_or((0, 0, false), History::usage)
    }

    /// Keep the cut at which a run starts, if no cut is kept yet. A refused
    /// capture (a provisional cut) leaves the history as it was.
    pub(super) fn open_rewind(&mut self) {
        if self.states.rewind.as_ref().is_some_and(History::is_empty) {
            let _ = self.capture_rewind();
        }
    }

    /// Keep the current cut. The host calls this after each field that it wants
    /// in the history.
    ///
    /// # Errors
    /// Refuses a provisional or invalid checkpoint.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        let cut = self.cut();
        let Some(history) = &self.states.rewind else {
            return Ok(None);
        };
        if history.ends_at(cut) {
            // The worker still wants its bytes.
            return Ok(history.latest_capture());
        }
        let picture = self.retained_picture().and_then(|frame| {
            let info = *frame.field?;
            let pixels = HostedRewindPicture::copy_of(&frame);
            Some(Arc::new(StoredPicture::new(Arc::new(pixels), info)))
        });
        let Some(history) = &mut self.states.rewind else {
            return Ok(None);
        };
        history.capture(&mut self.system, picture)
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.states
            .rewind
            .as_mut()
            .is_some_and(|history| history.accept(result))
    }

    /// Fields the history can still step back.
    #[must_use]
    pub fn rewind_available(&self) -> usize {
        self.states
            .rewind
            .as_ref()
            .map_or(0, |history| history.available(self.cut()))
    }

    /// Step back `fields` retained fields and restore that cut's picture.
    ///
    /// # Errors
    /// Refuses an unavailable cut, an active claim or a damaged history.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        if self.claim.is_some() {
            return Err(StateError::Refused);
        }
        let history = self.states.rewind.as_mut();
        let history = history.ok_or(StateError::Unsupported)?;
        let picture = history.rewind(&mut self.system, fields)?;
        self.cold_boot_invalidated = true;
        self.restored_timeline();
        // A damaged picture loses only itself: the machine state is intact.
        // `grid_predicted` stays true so live option changes do not repaint
        // from the stale raster grid before the next field runs.
        if let Some(stored) = picture
            && let Ok(pixels) = stored.pixels()
            && self.shown.picture.restore(&pixels)
        {
            self.shown.info = Some(stored.about);
        }
        Ok(())
    }
}
