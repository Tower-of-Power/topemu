// SPDX-License-Identifier: MPL-2.0
//! Standalone GBA states and confirmed-field rewind (ADR-0003 and ADR-0034).

use alloc::{sync::Arc, vec, vec::Vec};

use top_core::gba::{GbaSlot, GbaStateExt};
use top_host_api::{StateContext, StateError};
use top_state::{StateHash, file::Directory};

use super::{Capture, GbaFieldEvidence, GbaSession, Picture};
use crate::{
    RewindCapture, RewindResult,
    rewind::{RewindPicture, Ring},
    state::{file_error, positional_error},
};

/// Same-instance private machine image and matching accepted sink prefix.
pub struct GbaCheckpoint {
    slot: GbaSlot,
    capture: Option<Capture>,
    picture: Picture,
    stats: GbaFieldEvidence,
    saves_detached: bool,
}

impl RewindPicture for Picture {
    fn retained_bytes(&self) -> usize {
        self.pixels.capacity()
    }
}

impl GbaSession {
    /// Hash the canonical machine state and pending input/mutation queues.
    ///
    /// # Errors
    /// The machine must be at a canonical cut.
    pub fn state_hash(&mut self) -> Result<StateHash, StateError> {
        let hash = self.hash.get_or_insert_with(|| self.system.hash_tools().1);
        self.system
            .state_hash(&mut self.scratch, hash)
            .map_err(positional_error)
    }

    /// # Errors
    /// Refuses a machine outside a canonical cut.
    pub fn checkpoint(&mut self) -> Result<GbaCheckpoint, StateError> {
        let mut slot = self.system.gba_slot();
        self.system
            .save_gba_slot(&mut slot)
            .map_err(positional_error)?;
        Ok(GbaCheckpoint {
            slot,
            capture: self.capture.field.map(|_| self.capture.clone()),
            picture: self.picture.clone(),
            stats: self.stats,
            saves_detached: self.saves_detached,
        })
    }

    /// # Errors
    /// Refuses claimed or movie-controlled sessions and incompatible Slots.
    pub fn restore_checkpoint(&mut self, checkpoint: &mut GbaCheckpoint) -> Result<(), StateError> {
        self.allow_external_load()?;
        self.restore_private(checkpoint)?;
        self.clear_console();
        self.gate.invalidate_cold_boot();
        self.saves_detached = true;
        self.clear_rewind();
        Ok(())
    }

    pub(super) fn restore_private(
        &mut self,
        checkpoint: &mut GbaCheckpoint,
    ) -> Result<(), StateError> {
        self.system
            .load_gba_slot(&mut checkpoint.slot)
            .map_err(positional_error)?;
        self.after_restore();
        if let Some(capture) = &checkpoint.capture {
            self.capture.clone_from(capture);
        }
        self.picture.clone_from(&checkpoint.picture);
        self.stats = checkpoint.stats;
        self.saves_detached = checkpoint.saves_detached;
        Ok(())
    }

    /// Save a keyed File or native Positional image. Use a checkpoint to
    /// retain a mid-field picture and PCM prefix within this instance.
    ///
    /// # Errors
    /// Refuses unsupported contexts and provisional cuts.
    pub fn save_bytes(&mut self, ctx: StateContext) -> Result<Vec<u8>, StateError> {
        match ctx {
            StateContext::File => {
                let (bound, _) = self
                    .system
                    .gba_file_requirements(&mut self.scratch)
                    .map_err(file_error)?;
                let mut bytes = vec![0; bound];
                let used = self
                    .system
                    .save_gba_file(&mut bytes, &mut self.scratch)
                    .map_err(file_error)?;
                bytes.truncate(used);
                Ok(bytes)
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                let mut bytes = vec![0; self.system.gba_positional_size()];
                self.system
                    .save_gba_positional(&mut bytes, &mut self.scratch)
                    .map_err(positional_error)?;
                Ok(bytes)
            }
            StateContext::SameInstanceManaged => Err(StateError::Unsupported),
        }
    }

    /// Install a user state and begin a new observation history.
    ///
    /// # Errors
    /// Refuses wrong identities, layouts, scalars and prohibited loads.
    pub fn load_bytes(&mut self, ctx: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        self.allow_external_load()?;
        self.install_bytes(ctx, bytes)?;
        self.clear_console();
        self.gate.invalidate_cold_boot();
        self.saves_detached = true;
        self.clear_rewind();
        Ok(())
    }

    pub(super) fn install_bytes(
        &mut self,
        ctx: StateContext,
        bytes: &[u8],
    ) -> Result<(), StateError> {
        match ctx {
            StateContext::File => {
                let (_, entries) = self
                    .system
                    .gba_file_requirements(&mut self.scratch)
                    .map_err(file_error)?;
                self.system
                    .load_gba_file(bytes, &mut self.scratch, &mut Directory::new(entries))
                    .map_err(file_error)?;
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                self.system
                    .load_gba_positional(bytes, &mut self.scratch)
                    .map_err(positional_error)?;
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
        }
        self.after_restore();
        Ok(())
    }

    fn allow_external_load(&self) -> Result<(), StateError> {
        self.gate.check().map_err(|_| StateError::Refused)?;
        if self.recording.is_some() || self.replay.is_some() {
            return Err(StateError::Refused);
        }
        Ok(())
    }

    fn after_restore(&mut self) {
        if let Some(faults) = &mut self.faults {
            faults.restored();
        }
        self.capture.field = None;
        self.capture.prefix = None;
        self.capture.pcm.clear();
        self.capture.log.clear();
        self.picture.layout = None;
        self.predicted.layout = None;
        self.display.invalidate();
        self.cadence = None;
        self.stats = GbaFieldEvidence::default();
        self.debug_state = None;
        let cut = self.cut();
        if let Some(debugger) = &mut self.debugger {
            debugger.clear_history(cut);
        }
    }

    pub fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        if self.allow_external_load().is_err()
            || fields == 0
            || bytes < self.system.gba_positional_size().saturating_add(256)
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

    /// Restore points, retained bytes and whether the byte limit bounds them.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.history.as_ref().map_or((0, 0, false), Ring::usage)
    }

    pub(super) fn clear_rewind(&mut self) {
        if let Some(history) = &mut self.history {
            history.clear();
        }
    }

    #[must_use]
    pub fn rewind_available(&self) -> usize {
        self.history
            .as_ref()
            .map_or(0, |history| history.available(self.system.cut()))
    }

    /// Capture one accepted field for the rewind ring.
    ///
    /// # Errors
    /// The cut must allow state capture.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        if self.capture.field.is_some() || self.allow_external_load().is_err() {
            return Ok(None);
        }
        let cut = self.system.cut();
        let size = self.system.gba_positional_size();
        let Some(history) = self
            .history
            .as_mut()
            .filter(|history| !history.ends_at(cut))
        else {
            return Ok(None);
        };
        let picture = self.picture.layout.map(|_| Arc::new(self.picture.clone()));
        history.capture(
            &mut self.system,
            &mut self.scratch,
            (cut.edge, size),
            picture,
        )
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.history
            .as_mut()
            .is_some_and(|history| history.accept(result))
    }

    /// # Errors
    /// Refuses claims, an unavailable cut or an invalid rewind image.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.allow_external_load()?;
        let cut = self.system.cut();
        let history = self.history.as_mut().ok_or(StateError::Unsupported)?;
        let (_, picture) = history.restore_cut(cut, fields, |bytes| {
            self.system
                .load_gba_positional(bytes, &mut self.scratch)
                .map_err(positional_error)
        })?;
        self.after_restore();
        self.clear_console();
        self.gate.invalidate_cold_boot();
        self.saves_detached = true;
        if let Some(picture) = picture {
            self.picture.clone_from(&picture);
        }
        Ok(())
    }
}
