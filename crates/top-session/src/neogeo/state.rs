// SPDX-License-Identifier: MPL-2.0
//! Savestates, named slots and rewind coordination for [`NeoGeoSession`].
//!
//! External `File` and `Positional` restores always detach durable stores to
//! session-private working copies (`Lineage::Foreign`), whereas private `Slot`
//! rollbacks stay on the retained timeline (`Lineage::Retained`). Every load
//! stages before committing so a refused state leaves the machine and every
//! durable image untouched.

use alloc::vec::Vec;
use sha2::{Digest, Sha256};
use top_core::neogeo::prelude::*;
use top_core::{
    Slot, System,
    neogeo::{NeoGeo, NeoGeoMachine},
};
use top_host_api::{StateContext, StateError, StateSink};
use top_state::{HashCache, Scratch, StateHash, file::Directory};

use super::{NeoGeoSession, field_info};
use crate::{
    history::History,
    neogeo_persist::Lineage,
    state::{encode_slot, file_error, positional_error, thumbnail},
};

pub(crate) struct States {
    pub(crate) scratch: Scratch<NeoGeoMachine>,
    pub(crate) rewind: Option<History<NeoGeoMachine>>,
    hash: Option<HashCache>,
    file: Option<(usize, Directory)>,
    bytes: Vec<u8>,
}

impl States {
    pub(super) fn new(system: &System<NeoGeo>) -> Self {
        Self {
            scratch: system.state_scratch(),
            rewind: None,
            hash: None,
            file: None,
            bytes: Vec::new(),
        }
    }

    fn file(&mut self, system: &System<NeoGeo>) -> Result<&mut (usize, Directory), StateError> {
        if self.file.is_none() {
            let (bound, chunks) = system
                .neogeo_file_requirements(&mut self.scratch)
                .map_err(file_error)?;
            self.file = Some((bound, Directory::try_new(chunks + 2).map_err(file_error)?));
        }
        Ok(self.file.as_mut().unwrap())
    }
}

impl NeoGeoSession {
    #[must_use]
    pub fn slot_ready(&self) -> bool {
        let field = self.field_ticks();
        self.cut().edge != 0 && self.cut().edge % field == 0
    }

    #[must_use]
    pub fn positional_len(&self) -> usize {
        self.system.neogeo_positional_size()
    }

    /// # Errors
    /// Refuses a configuration whose maximum File size cannot be represented.
    pub fn host_state_size(&mut self) -> Result<usize, StateError> {
        let bound = self.states.file(&self.system)?.0;
        Ok(bound.max(self.positional_len()))
    }

    #[must_use]
    pub fn new_slot(&self) -> Slot<NeoGeoMachine> {
        self.system.slot()
    }

    /// # Errors
    /// Refuses an incompatible slot or a provisional cut.
    pub fn save_slot(&mut self, slot: &mut Slot<NeoGeoMachine>) -> Result<(), StateError> {
        self.system.save(slot).map_err(positional_error)
    }

    /// Restore a private rollback checkpoint on this session's own timeline.
    /// Keeps durable confirmation active (`Lineage::Retained`).
    ///
    /// # Errors
    /// Refuses an active integrity claim or an invalid/incompatible slot.
    pub fn load_slot(&mut self, slot: &mut Slot<NeoGeoMachine>) -> Result<(), StateError> {
        if self.integrity_claim.is_some() {
            return Err(StateError::Refused);
        }
        self.system.load(slot).map_err(positional_error)?;
        self.cold_boot_invalidated = true;
        self.clear_rewind();
        self.restored_timeline();
        if let Some(saves) = &mut self.saves {
            saves.restore(Lineage::Retained {
                cut: self.system.cut().edge,
            });
        }
        Ok(())
    }

    /// Save a portable `File` with the frontend's label and thumbnail.
    ///
    /// # Errors
    /// Refuses an invalid cut or an unrepresentable buffer bound.
    pub fn save_named_slot(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        if !self.slot_ready() {
            return Err(StateError::Invalid);
        }
        let info = field_info(
            self.board(),
            self.tv_standard(),
            self.field_ticks(),
            self.cut(),
        );
        if self.picture.info.is_none() {
            self.picture.render(self.system.neogeo_video(), info);
        }
        let thumb = thumbnail(self.picture.frame().ok_or(StateError::Invalid)?);
        let mut content = Sha256::new();
        content.update(self.identity.machine);
        for digest in &self.identity.firmware_digests {
            content.update(digest);
        }
        let bound = self.states.file(&self.system)?.0;
        encode_slot(
            info.index,
            content.finalize().into(),
            label,
            &thumb,
            bound,
            |out, chunks| {
                self.system
                    .save_neogeo_file_with_session(out, &mut self.states.scratch, chunks)
            },
        )
    }

    /// Restore a named slot through the `File` path, detaching durable stores
    /// to session-private working copies.
    ///
    /// # Errors
    /// Refuses an active integrity claim or an invalid/incompatible state
    /// without altering live data or durable images.
    pub fn load_named_slot(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.load_bytes(StateContext::File, bytes)
    }

    /// # Errors
    /// Refuses a provisional or incompatible state.
    pub fn state_hash(&mut self) -> Result<StateHash, StateError> {
        let states = &mut *self.states;
        let hash = states.hash.get_or_insert_with(|| {
            let (scratch, hash) = self.system.hash_tools();
            states.scratch = scratch;
            hash
        });
        self.system
            .state_hash(&mut states.scratch, hash)
            .map_err(positional_error)
    }

    pub(super) fn save_bytes(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<(), StateError> {
        match ctx {
            StateContext::File => {
                if self.cut().edge % self.field_ticks() != 0 {
                    return Err(StateError::Invalid);
                }
                let bound = self.states.file(&self.system)?.0;
                let states = &mut self.states;
                states.bytes.resize(bound, 0);
                let used = self
                    .system
                    .save_neogeo_file(&mut states.bytes, &mut states.scratch)
                    .map_err(file_error)?;
                sink.write(&states.bytes[..used])
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                let len = self.positional_len();
                let states = &mut self.states;
                states.bytes.resize(len, 0);
                self.system
                    .save_neogeo_positional(&mut states.bytes, &mut states.scratch)
                    .map_err(positional_error)?;
                sink.write(&states.bytes)
            }
            StateContext::SameInstanceManaged => Err(StateError::Unsupported),
        }
    }

    pub(super) fn load_bytes(&mut self, ctx: StateContext, input: &[u8]) -> Result<(), StateError> {
        if self.integrity_claim.is_some() {
            return Err(StateError::Refused);
        }
        match ctx {
            StateContext::File => {
                let states = &mut self.states;
                states.file(&self.system)?;
                let directory = &mut states.file.as_mut().unwrap().1;
                self.system
                    .load_neogeo_file(input, &mut states.scratch, directory)
                    .map_err(file_error)?;
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                self.system
                    .load_neogeo_positional(input, &mut self.states.scratch)
                    .map_err(positional_error)?;
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
        }
        // External restores always detach durable stores to session-private copies
        // (ADR-0021 "Durable storage" rule 4).
        if let Some(saves) = &mut self.saves {
            saves.restore(Lineage::Foreign);
        }
        self.cold_boot_invalidated = true;
        self.clear_rewind();
        self.restored_timeline();
        Ok(())
    }
}
