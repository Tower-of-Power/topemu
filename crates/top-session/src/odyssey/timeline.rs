// SPDX-License-Identifier: MPL-2.0
//! Going back, and what a movie must know about this machine (ADR-0042 §2.4).
//!
//! The history is the ring that every native session uses. A cut is kept at a
//! field edge with the picture of the field that ended there. Loading a state
//! and the power switch start a new history.

use alloc::sync::Arc;

use top_core::odyssey::{Config, OdysseyExt};
use top_host_api::{FieldInfo, StateError};
use top_state::Scratch;

use super::{Machine, OdysseySession};
use crate::{
    RewindCapture, RewindResult, hosted_rewind::StoredPicture, rewind::Ring,
    state::positional_error,
};

/// Room for the bookkeeping of one cut beside its image.
const CUT_OVERHEAD: usize = 256;

pub(super) struct History {
    ring: Option<Ring<StoredPicture<FieldInfo>>>,
    scratch: Scratch<Machine>,
}

impl History {
    pub(super) const fn new(scratch: Scratch<Machine>) -> Self {
        Self {
            ring: None,
            scratch,
        }
    }

    pub(super) fn clear(&mut self) {
        if let Some(ring) = &mut self.ring {
            ring.clear();
        }
    }
}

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
        let fields = fields.min(usize::MAX - 1);
        if let Some(ring) = &mut self.history.ring {
            ring.resize_limits(bytes, fields);
        } else {
            self.history.ring = Some(Ring::new(bytes, fields));
        }
        true
    }

    pub fn disable_rewind(&mut self) {
        self.history.ring = None;
    }

    #[must_use]
    pub fn rewind_available(&self) -> usize {
        let ring = self.history.ring.as_ref();
        ring.map_or(0, |ring| ring.available(self.cut()))
    }

    /// Cuts kept, their size, and whether the size has shortened the history.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.history
            .ring
            .as_ref()
            .map_or((0, 0, false), Ring::usage)
    }

    /// Keep the present cut, unless the machine stands inside a field.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        let cut = self.system.cut();
        let Some(ring) = &mut self.history.ring else {
            return Ok(None);
        };
        if self.partial.is_some() || ring.ends_at(cut) {
            return Ok(None);
        }
        let picture = self
            .shown
            .map(|info| Arc::new(StoredPicture::new(self.picture.share(), info)));
        let size = self.system.odyssey_positional_len();
        ring.capture(
            &mut self.system,
            &mut self.history.scratch,
            (cut.edge, size),
            picture,
        )
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        let ring = self.history.ring.as_mut();
        ring.is_some_and(|ring| ring.accept(result))
    }

    /// Go back to an earlier field edge. From inside a field, one step goes to
    /// the start of that field.
    ///
    /// # Errors
    /// Refuses a cut that is not kept, and changes nothing then.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        let cut = self.system.cut();
        let ring = self.history.ring.as_mut().ok_or(StateError::Unsupported)?;
        let (system, scratch) = (&mut self.system, &mut self.history.scratch);
        let (_, stored) = ring.restore_cut(cut, fields, |image| {
            system
                .odyssey_decode(image, scratch)
                .map_err(positional_error)
        })?;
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
