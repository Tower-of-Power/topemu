// SPDX-License-Identifier: MPL-2.0
//! Going back, and what a movie must know about this machine (ADR-0042 §2.4).
//!
//! A cut is kept at a field edge with the picture of the field that ended
//! there. Loading a state and the power switch start a new history.

use alloc::sync::Arc;

use top_core::odyssey::{Config, OdysseyExt};
use top_host_api::{FieldInfo, StateError};

use super::{Machine, OdysseySession};
use crate::{RewindCapture, RewindResult, history::History, hosted_rewind::StoredPicture};

/// Room for the bookkeeping of one cut beside its image.
const CUT_OVERHEAD: usize = 256;

pub(super) type Timeline = History<Machine, StoredPicture<FieldInfo>>;

impl OdysseySession {
    /// What the console was started with.
    #[must_use]
    pub const fn config(&self) -> &Config {
        self.system.machine().launch()
    }

    #[must_use]
    pub const fn behaviour_epoch(&self) -> u32 {
        self.system.behaviour_epoch()
    }

    /// Digest of the layout of the saved state.
    #[must_use]
    pub const fn schema_digest(&self) -> u64 {
        self.system.state().schema_digest()
    }

    /// Set the largest number of bytes and of fields kept.
    pub fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        if fields == 0 || self.system.odyssey_positional_len() + CUT_OVERHEAD > bytes {
            return false;
        }
        if let Some(history) = &mut self.history {
            history.set_limits(bytes, fields);
        } else {
            self.history = Some(History::new(&self.system, bytes, fields));
        }
        true
    }

    pub fn disable_rewind(&mut self) {
        self.history = None;
    }

    #[must_use]
    pub fn rewind_available(&self) -> usize {
        let history = self.history.as_ref();
        history.map_or(0, |history| history.available(self.cut()))
    }

    /// Cuts kept, their size, and whether the size has shortened the history.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        let history = self.history.as_ref();
        history.map_or((0, 0, false), History::usage)
    }

    /// Keep the present cut, unless the machine stands inside a field.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        let cut = self.system.cut();
        let Some(history) = &mut self.history else {
            return Ok(None);
        };
        if self.partial.is_some() || history.ends_at(cut) {
            return Ok(None);
        }
        let picture = self
            .shown
            .map(|info| Arc::new(StoredPicture::new(self.picture.share(), info)));
        history.capture(&mut self.system, picture)
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        let history = self.history.as_mut();
        history.is_some_and(|history| history.accept(result))
    }

    /// Go back to an earlier field edge. From inside a field, one step goes to
    /// the start of that field.
    ///
    /// # Errors
    /// Refuses a cut that is not kept, and changes nothing then.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        let history = self.history.as_mut().ok_or(StateError::Unsupported)?;
        let stored = history.rewind(&mut self.system, fields)?;
        self.after_restore();
        // A damaged picture loses only itself: the machine is right.
        if let Some(stored) = stored
            && let Ok(pixels) = stored.pixels()
        {
            self.picture.show(pixels);
            self.shown = Some(stored.about);
        }
        Ok(())
    }
}
