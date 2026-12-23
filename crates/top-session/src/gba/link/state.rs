// SPDX-License-Identifier: MPL-2.0
//! Whole-cable state and rewind of an accepted slice.

use alloc::{sync::Arc, vec, vec::Vec};
use top_core::gba::{GbaLinkStateExt, link::GbaLinkSlot};
use top_host_api::{StateContext, StateError};
use top_state::StateHash;

use super::{Capture, GbaLinkSession, VideoState};
use crate::{
    RewindCapture, RewindResult,
    rewind::Ring,
    state::{file_error, positional_error},
};

/// A same-instance snapshot of the cable, every seat, and the matching
/// video prefixes. Restoring it starts a new output and persistence history.
pub struct GbaLinkCheckpoint {
    slot: GbaLinkSlot,
    video: VideoState,
}

impl GbaLinkSession {
    /// Hash the canonical composition, including the wire continuation.
    ///
    /// # Errors
    /// Refuses a provisional cut or incompatible scratch layout.
    pub fn state_hash(&mut self) -> Result<StateHash, StateError> {
        let hash = self.hash.get_or_insert_with(|| self.system.hash_tools().1);
        self.system
            .state_hash(&mut self.scratch, hash)
            .map_err(positional_error)
    }

    /// # Errors
    /// The composition must be at a canonical cut.
    pub fn checkpoint(&mut self) -> Result<GbaLinkCheckpoint, StateError> {
        let mut slot = self.system.gba_link_slot();
        self.system
            .save_gba_link_slot(&mut slot)
            .map_err(positional_error)?;
        Ok(GbaLinkCheckpoint {
            slot,
            video: self.capture.video.clone(),
        })
    }

    /// # Errors
    /// Refuses movie-controlled sessions and incompatible snapshots.
    pub fn restore_checkpoint(
        &mut self,
        checkpoint: &mut GbaLinkCheckpoint,
    ) -> Result<(), StateError> {
        self.allow_external_load()?;
        self.restore_private(checkpoint)?;
        self.clear_rewind();
        Ok(())
    }

    pub(super) fn restore_private(
        &mut self,
        checkpoint: &mut GbaLinkCheckpoint,
    ) -> Result<(), StateError> {
        self.system
            .load_gba_link_slot(&mut checkpoint.slot)
            .map_err(positional_error)?;
        self.after_restore();
        self.capture.video.clone_from(&checkpoint.video);
        Ok(())
    }

    /// Save the machine as a keyed File or native Positional image. Use
    /// [`Self::checkpoint`] to retain the picture prefix and confirmed panels.
    ///
    /// # Errors
    /// Refuses unsupported contexts and provisional cuts.
    pub fn save_bytes(&mut self, context: StateContext) -> Result<Vec<u8>, StateError> {
        match context {
            StateContext::File => {
                let mut bytes = vec![0; self.file.bound];
                let used = self
                    .system
                    .save_gba_link_file(&mut bytes, &mut self.file)
                    .map_err(file_error)?;
                bytes.truncate(used);
                Ok(bytes)
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                let mut bytes = vec![0; self.system.gba_link_positional_size()];
                self.system
                    .save_gba_link_positional(&mut bytes, &mut self.scratch)
                    .map_err(positional_error)?;
                Ok(bytes)
            }
            StateContext::SameInstanceManaged => Err(StateError::Unsupported),
        }
    }

    /// Install a user state atomically. The first raster may have an
    /// incomplete prefix, and battery writes stay detached from the host.
    ///
    /// # Errors
    /// Refuses malformed images, unsupported contexts and movie-controlled sessions.
    pub fn load_bytes(&mut self, context: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        self.allow_external_load()?;
        self.install_bytes(context, bytes)?;
        self.clear_rewind();
        Ok(())
    }

    pub(super) fn install_bytes(
        &mut self,
        context: StateContext,
        bytes: &[u8],
    ) -> Result<(), StateError> {
        match context {
            StateContext::File => {
                self.system
                    .load_gba_link_file(bytes, &mut self.file)
                    .map_err(file_error)?;
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                self.system
                    .load_gba_link_positional(bytes, &mut self.scratch)
                    .map_err(positional_error)?;
            }
            StateContext::SameInstanceManaged => {
                return Err(StateError::Unsupported);
            }
        }
        self.after_restore();
        Ok(())
    }

    fn after_restore(&mut self) {
        self.capture = Capture::new(self.seats.len(), None);
        self.confirmed = None;
        self.saves_detached = true;
    }

    pub fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        if self.allow_external_load().is_err()
            || fields == 0
            || bytes < self.system.gba_link_positional_size().saturating_add(256)
        {
            return false;
        }
        let fields = fields.min(usize::MAX - 1);
        if let Some(history) = &mut self.history {
            history.resize_limits(bytes, fields);
        } else {
            self.history = Some(Ring::new(bytes, fields));
        }
        true
    }

    pub fn disable_rewind(&mut self) {
        self.history = None;
    }

    #[must_use]
    pub fn rewind_available(&self) -> usize {
        self.history
            .as_ref()
            .map_or(0, |history| history.available(self.system.cut()))
    }

    /// Capture the last confirmed slice for rewind.
    ///
    /// # Errors
    /// Refuses provisional machine state.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        if self.confirmed.is_none() || self.allow_external_load().is_err() {
            return Ok(None);
        }
        let cut = self.system.cut();
        let Some(history) = self
            .history
            .as_mut()
            .filter(|history| !history.ends_at(cut))
        else {
            return Ok(None);
        };
        let size = self.system.gba_link_positional_size();
        history.capture(
            &mut self.system,
            &mut self.scratch,
            (cut.edge, size),
            Some(Arc::new(self.capture.video.clone())),
        )
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.history
            .as_mut()
            .is_some_and(|history| history.accept(result))
    }

    /// # Errors
    /// Refuses movie-controlled sessions, unavailable cuts and invalid images.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.allow_external_load()?;
        let cut = self.system.cut();
        let history = self.history.as_mut().ok_or(StateError::Unsupported)?;
        let (_, video) = history.restore_cut(cut, fields, |bytes| {
            self.system
                .load_gba_link_positional(bytes, &mut self.scratch)
                .map_err(positional_error)
        })?;
        self.after_restore();
        if let Some(video) = video {
            self.capture.video.clone_from(&video);
        }
        Ok(())
    }
}
