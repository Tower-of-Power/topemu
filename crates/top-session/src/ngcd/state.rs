// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use sha2::{Digest, Sha256};
use top_core::ngcd::prelude::*;
use top_core::{
    Slot, System,
    ngcd::{Ngcd, NgcdMachine, NgcdTimebase as Grid},
};
use top_host_api::{StateContext, StateError, StateSink};
use top_state::{HashCache, Scratch, StateHash, file::Directory};

use super::{NgcdSession, field_info};
use crate::{
    history::History,
    state::{encode_slot, file_error, positional_error, thumbnail},
};

pub(crate) struct States {
    pub(crate) scratch: Scratch<NgcdMachine>,
    pub(crate) rewind: Option<History<NgcdMachine>>,
    hash: Option<HashCache>,
    file: Option<(usize, Directory)>,
    bytes: Vec<u8>,
}

impl States {
    pub(super) fn new(system: &System<Ngcd>) -> Self {
        Self {
            scratch: system.state_scratch(),
            rewind: None,
            hash: None,
            file: None,
            bytes: Vec::new(),
        }
    }

    fn file(&mut self, system: &System<Ngcd>) -> Result<&mut (usize, Directory), StateError> {
        if self.file.is_none() {
            let (bound, chunks) = system
                .ngcd_file_requirements(&mut self.scratch)
                .map_err(file_error)?;
            self.file = Some((bound, Directory::try_new(chunks + 2).map_err(file_error)?));
        }
        Ok(self.file.as_mut().unwrap())
    }
}

impl NgcdSession {
    #[must_use]
    pub const fn slot_ready(&self) -> bool {
        self.cut().edge != 0 && self.cut().edge % Grid::FIELD == 0
    }

    #[must_use]
    pub fn positional_len(&self) -> usize {
        self.system.ngcd_positional_size()
    }

    /// # Errors
    /// Refuses a configuration whose maximum File size cannot be represented.
    pub fn host_state_size(&mut self) -> Result<usize, StateError> {
        let bound = self.states.file(&self.system)?.0;
        Ok(bound.max(self.positional_len()))
    }

    #[must_use]
    pub fn new_slot(&self) -> Slot<NgcdMachine> {
        self.system.slot()
    }

    /// # Errors
    /// Refuses an incompatible slot or a provisional cut.
    pub fn save_slot(&mut self, slot: &mut Slot<NgcdMachine>) -> Result<(), StateError> {
        self.system.save(slot).map_err(positional_error)
    }

    /// Restore a private rollback checkpoint.
    ///
    /// # Errors
    /// Refuses an active integrity claim or an invalid or incompatible slot
    /// before changing the timeline.
    pub fn load_slot(&mut self, slot: &mut Slot<NgcdMachine>) -> Result<(), StateError> {
        if self.integrity_claim.is_some() {
            return Err(StateError::Refused);
        }
        self.system.load(slot).map_err(positional_error)?;
        self.cold_boot_invalidated = true;
        self.clear_rewind();
        self.restored_timeline();
        Ok(())
    }

    /// # Errors
    /// Refuses an invalid cut or a buffer bound that cannot be represented.
    pub fn save_named_slot(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        if !self.slot_ready() {
            return Err(StateError::Invalid);
        }
        let info = field_info(self.cut());
        if self.picture.info.is_none() {
            self.picture.render(self.system.ngcd_video(), info);
        }
        let thumb = thumbnail(self.picture.frame().ok_or(StateError::Invalid)?);
        let mut content = Sha256::new();
        for disc in &self.identity.manifest {
            content.update(disc);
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
                    .save_ngcd_file_with_session(out, &mut self.states.scratch, chunks)
            },
        )
    }

    /// # Errors
    /// Refuses an incompatible or invalid state without altering live data or the card.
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
                if self.cut().edge % Grid::FIELD != 0 {
                    return Err(StateError::Invalid);
                }
                let bound = self.states.file(&self.system)?.0;
                let states = &mut self.states;
                states.bytes.resize(bound, 0);
                let used = self
                    .system
                    .save_ngcd_file(&mut states.bytes, &mut states.scratch)
                    .map_err(file_error)?;
                sink.write(&states.bytes[..used])
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                let len = self.positional_len();
                let states = &mut self.states;
                states.bytes.resize(len, 0);
                self.system
                    .save_ngcd_positional(&mut states.bytes, &mut states.scratch)
                    .map_err(positional_error)?;
                sink.write(&states.bytes)
            }
            StateContext::SameInstanceManaged => Err(StateError::Unsupported),
        }
    }

    pub(super) fn load_bytes(&mut self, ctx: StateContext, input: &[u8]) -> Result<(), StateError> {
        self.load_bytes_with_primary(ctx, input, None)
    }

    pub(super) fn load_bytes_with_primary(
        &mut self,
        ctx: StateContext,
        input: &[u8],
        primary: Option<&[u8; top_core::ngcd::CARD_LEN]>,
    ) -> Result<(), StateError> {
        if self.integrity_claim.is_some() {
            return Err(StateError::Refused);
        }
        match ctx {
            StateContext::File => {
                let states = &mut self.states;
                states.file(&self.system)?;
                let directory = &mut states.file.as_mut().unwrap().1;
                self.system
                    .load_ngcd_file(input, &mut states.scratch, directory)
                    .map_err(file_error)?;
                if !self.card_detached
                    && self.card()
                        != primary.map_or_else(|| self.primary_card(), |bytes| bytes.as_slice())
                {
                    if let Some(primary) = primary {
                        self.saves.confirmed.copy_from_slice(primary);
                    }
                    self.detach_card();
                }
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                self.system
                    .load_ngcd_positional(input, &mut self.states.scratch)
                    .map_err(positional_error)?;
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
        }
        self.cold_boot_invalidated = true;
        self.clear_rewind();
        self.restored_timeline();
        Ok(())
    }
}
