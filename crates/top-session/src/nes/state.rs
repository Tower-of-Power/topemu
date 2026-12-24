// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use top_core::nes::prelude::*;
use top_core::{
    Slot, System,
    nes::{Nes, NesFileTools, NesFrameWorkspace, NesMachine},
};
use top_host_api::{StateContext, StateError};
use top_state::{HashCache, Scratch, StateHash};

use super::{NesOutput, NesSession};
use crate::{
    rewind::Ring,
    state::{file_error, positional_error},
};

/// Compatibility identity exchanged before accepting peer inputs or states.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesPeerIdentity {
    pub fingerprint: [u8; 16],
    pub behaviour_epoch: u32,
    pub schema: u64,
    pub frame_convention: u8,
}

pub(super) struct States {
    recovery: Slot<NesMachine>,
    pub(super) at_ceiling: Slot<NesMachine>,
    pub(super) scratch: Scratch<NesMachine>,
    hash: HashCache,
    file: Option<NesFileTools>,
}

pub(super) struct Prediction {
    pub(super) slot: Slot<NesMachine>,
    pub(super) output: NesOutput,
}

impl States {
    pub(super) fn new(system: &System<Nes>) -> Self {
        let (scratch, hash) = system.hash_tools();
        Self {
            recovery: system.slot(),
            at_ceiling: system.slot(),
            scratch,
            hash,
            file: None,
        }
    }

    pub(super) const fn workspace(&mut self) -> NesFrameWorkspace<'_> {
        NesFrameWorkspace {
            recovery: &mut self.recovery,
            equality: &mut self.at_ceiling,
        }
    }

    fn file(&mut self, system: &System<Nes>) -> Result<&mut NesFileTools, StateError> {
        if self.file.is_none() {
            self.file = Some(system.nes_file_tools().map_err(file_error)?);
        }
        self.file.as_mut().ok_or(StateError::Invalid)
    }
}

impl NesSession {
    /// Exact size of this machine's fixed-layout Positional image.
    #[must_use]
    pub const fn positional_len(&self) -> usize {
        Nes::positional_len(&self.system)
    }

    /// Fixed frontend buffer size for either File or Positional snapshots.
    ///
    /// # Errors
    /// Returns an error if portable file tools cannot be created.
    pub fn host_state_size(&mut self) -> Result<usize, StateError> {
        let positional = self.positional_len();
        let file = self.states.file(&self.system)?.size_bound();
        Ok(positional.max(file))
    }

    #[must_use]
    pub const fn peer_identity(&self) -> NesPeerIdentity {
        let (fingerprint, behaviour_epoch, schema) = Nes::state_identity(&self.system);
        NesPeerIdentity {
            fingerprint,
            behaviour_epoch,
            schema,
            frame_convention: super::NES_FRAME_CONVENTION,
        }
    }

    /// Hash the canonical state at the current cut.
    ///
    /// # Errors
    /// Refuses provisional or incompatible state.
    pub fn state_hash(&mut self) -> Result<StateHash, StateError> {
        self.system
            .state_hash(&mut self.states.scratch, &mut self.states.hash)
            .map_err(positional_error)
    }

    /// Encode a portable File or fixed-size Positional snapshot.
    ///
    /// # Errors
    /// Refuses unsupported contexts and inconsistent machine state.
    pub fn save_bytes(&mut self, context: StateContext) -> Result<Vec<u8>, StateError> {
        match context {
            StateContext::File => {
                let tools = self.states.file(&self.system)?;
                let mut bytes = vec![0; tools.size_bound()];
                let len = self
                    .system
                    .nes_save_file(&mut bytes, tools)
                    .map_err(file_error)?;
                bytes.truncate(len);
                Ok(bytes)
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                let mut bytes = vec![0; self.system.nes_positional_len()];
                self.system
                    .nes_encode(&mut bytes, &mut self.states.scratch)
                    .map_err(positional_error)?;
                Ok(bytes)
            }
            StateContext::SameInstanceManaged => Err(StateError::Unsupported),
        }
    }

    /// Validate and load an external snapshot before changing the host timeline.
    ///
    /// # Errors
    /// Refuses invalid or incompatible state and loads under integrity claims.
    pub fn load_bytes(&mut self, context: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        self.gate.check().map_err(|_| StateError::Refused)?;
        match context {
            StateContext::File => {
                let tools = self.states.file(&self.system)?;
                let report = self
                    .system
                    .nes_load_file(bytes, tools)
                    .map_err(file_error)?;
                self.gate.record_load_report(report);
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                self.system
                    .nes_decode(bytes, &mut self.states.scratch)
                    .map_err(positional_error)?;
                self.gate.invalidate_cold_boot();
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
        }
        if let Some(history) = &mut self.rewind {
            history.clear();
        }
        self.restored();
        Ok(())
    }

    /// Enable Positional field history with the given byte and field limits.
    ///
    /// # Errors
    /// Refuses unsupported limits or rewind under an integrity claim.
    pub fn configure_rewind(&mut self, byte_limit: usize, fields: usize) -> Result<(), StateError> {
        self.gate.check().map_err(|_| StateError::Refused)?;
        if byte_limit < self.system.nes_positional_len() || fields == 0 || fields == usize::MAX {
            return Err(StateError::Invalid);
        }
        self.rewind = Some(Ring::new(byte_limit, fields));
        Ok(())
    }

    /// Drop rewind history.
    pub fn disable_rewind(&mut self) {
        self.rewind = None;
    }

    #[must_use]
    pub fn rewind_available(&self) -> usize {
        self.rewind
            .as_ref()
            .map_or(0, |history| history.available(self.cut()))
    }

    pub(super) fn capture_rewind(&mut self) -> Result<(), StateError> {
        let cut = self.cut();
        if let Some(history) = self.rewind.as_mut().filter(|h| !h.ends_at(cut)) {
            let len = self.system.nes_positional_len();
            history.capture(
                &mut self.system,
                &mut self.states.scratch,
                (cut.edge, len),
                None,
            )?;
        }
        Ok(())
    }

    /// Restore a prior retained field boundary and truncate the abandoned branch.
    /// Shows the picture that was on screen at that cut, if one was drawn there.
    ///
    /// # Errors
    /// Refuses unavailable history, invalid state and rewind under integrity claims.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.gate.check().map_err(|_| StateError::Refused)?;
        let cut = self.cut();
        let history = self.rewind.as_mut().ok_or(StateError::Unsupported)?;
        let (_, picture) = history.restore_cut(cut, fields, |bytes| {
            self.system
                .nes_decode(bytes, &mut self.states.scratch)
                .map_err(positional_error)
        })?;
        self.gate.invalidate_cold_boot();
        // This clears the picture, so the one of the cut comes after it.
        self.restored();
        if let Some(stored) = picture {
            self.desktop.restore_picture(&stored);
        }
        Ok(())
    }

    fn restored(&mut self) {
        self.confirmed_tape_cut = None;
        self.invalidate_nes_faults(true);
        if let Some(debug) = &mut self.debugger {
            debug.timeline_change();
        }
        self.prefix.clear();
        self.retained.clear();
        self.invalidate_prediction();
        self.opening = self.cut();
        self.movie = None;
        self.observed_field = false;
        self.saves.reset_field(self.system.nes_battery_ram());
        self.saves.reset_disk(self.system.nes_fds());
        self.desktop.clear_picture();
        self.desktop.sync_wram_mirror(&self.system);
        self.desktop.sync_ports(&self.system);
    }
}
