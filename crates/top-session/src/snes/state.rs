// SPDX-License-Identifier: MPL-2.0
//! Savestates (`Slot`, `Positional`, `File`, named slots) and rewind for
//! [`super::SnesSession`] (ADR-0028 §8, issue #892).
//!
//! External `File` restores invoke `SnesAvStage::on_external_file_restore`
//! so mid-field restores without a matching A/V prefix keep `#882`'s explicit
//! incomplete-field and omitted-digest semantics without redrawing old pixels.

use alloc::{sync::Arc, vec::Vec};
use top_core::{
    Slot, System,
    snes::{Machine, Snes, SnesExt, SnesRunExt, SnesStateExt},
};
use top_host_api::{StateContext, StateError, StateSink};
use top_state::{HashCache, Scratch, StateHash, file::Directory};

use crate::{
    RewindCapture, RewindResult,
    history::History,
    state::{encode_slot, file_error, inspect_slot, positional_error, thumbnail},
};

use super::{SnesSession, StoredPicture};

const DEFAULT_FIELDS: usize = 600;

pub(crate) struct States {
    pub(crate) scratch: Scratch<Machine>,
    pub(crate) rewind: Option<History<Machine, StoredPicture>>,
    hash: Option<HashCache>,
    file: Option<(usize, Directory)>,
    bytes: Vec<u8>,
    pub(crate) undo: Option<(Slot<Machine>, u64)>,
}

impl States {
    pub(super) fn new(system: &System<Snes>) -> Self {
        Self {
            scratch: system.state_scratch(),
            rewind: None,
            hash: None,
            file: None,
            bytes: Vec::new(),
            undo: None,
        }
    }

    fn file(&mut self, system: &System<Snes>) -> Result<&mut (usize, Directory), StateError> {
        if self.file.is_none() {
            let (bound, chunks) = system
                .snes_file_requirements(&mut self.scratch)
                .map_err(file_error)?;
            self.file = Some((bound, Directory::try_new(chunks + 2).map_err(file_error)?));
        }
        self.file.as_mut().ok_or(StateError::Invalid)
    }
}

impl SnesSession {
    /// Whether a desktop named slot can be taken here: the cut stands on an
    /// exact physical SNES raster wrap (`V=0, H=0` on `SnesMaster`).
    #[must_use]
    pub fn slot_ready(&self) -> bool {
        self.debug.system.snes_at_field_boundary()
    }

    /// Fixed byte length of one Positional image of this machine configuration.
    #[must_use]
    pub fn positional_len(&self) -> usize {
        self.debug.system.snes_positional_len()
    }

    /// Upper bound for any state image of this configuration (File or Positional).
    ///
    /// # Errors
    /// Refuses a configuration whose File bound cannot be represented.
    pub fn host_state_size(&mut self) -> Result<usize, StateError> {
        let bound = self.states.file(&self.debug.system)?.0;
        Ok(bound.max(self.positional_len()))
    }

    /// Allocate a private in-memory rollback slot bound to this composition.
    #[must_use]
    pub fn new_slot(&self) -> Slot<Machine> {
        self.debug.system.slot()
    }

    /// Save a private in-memory rollback slot at the current cut.
    ///
    /// # Errors
    /// Refuses an incompatible slot or a provisional cut.
    pub fn save_slot(&mut self, slot: &mut Slot<Machine>) -> Result<(), StateError> {
        self.debug.system.save(slot).map_err(positional_error)
    }

    /// Restore a private in-memory rollback slot. Refused while a claim is held.
    ///
    /// # Errors
    /// Refuses active integrity claims or incompatible/invalid slots without
    /// modifying the live machine.
    pub fn load_slot(&mut self, slot: &mut Slot<Machine>) -> Result<(), StateError> {
        if self.claim.is_some() {
            return Err(StateError::Refused);
        }
        self.debug.system.load(slot).map_err(positional_error)?;
        self.cold_boot_invalidated = true;
        self.states.undo = None;
        self.clear_rewind();
        self.restored_internal_timeline();
        Ok(())
    }

    /// Encode a portable named File slot with `META` and `THMB` session chunks.
    ///
    /// # Errors
    /// Refuses a non-boundary cut, missing picture, or failed File encode.
    pub fn save_named_slot(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        if !self.slot_ready() {
            return Err(StateError::Invalid);
        }
        let thumb = self
            .retained_picture()
            .map_or_else(|| alloc::vec![0u8; 96 * 72 * 3], thumbnail);
        let content = self.debug.system.snes_media_digest();
        let bound = self.states.file(&self.debug.system)?.0;
        encode_slot(
            self.next_index,
            content,
            label,
            &thumb,
            bound,
            |out, chunks| {
                self.debug
                    .system
                    .save_snes_file_with_session(out, &mut self.states.scratch, chunks)
            },
        )
    }

    /// Restore a portable named File slot, saving one undo slot on success.
    ///
    /// # Errors
    /// Refuses active claims, wrong-content slots, or invalid File images
    /// before mutating machine or A/V staging state.
    pub fn load_named_slot(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        if self.claim.is_some() {
            return Err(StateError::Refused);
        }
        let info_next = {
            let (_, directory) = self.states.file(&self.debug.system)?;
            let info = inspect_slot(bytes, directory)?;
            if info.content != self.debug.system.snes_media_digest() {
                return Err(StateError::Incompatible);
            }
            info.field.wrapping_add(1)
        };
        let mut before = self.debug.system.slot();
        self.debug
            .system
            .save(&mut before)
            .map_err(positional_error)?;
        let report = {
            let states = &mut *self.states;
            let _ = states.file(&self.debug.system)?;
            let Some((_, directory)) = states.file.as_mut() else {
                return Err(StateError::Invalid);
            };
            self.debug
                .system
                .load_snes_file(bytes, &mut states.scratch, directory)
                .map_err(file_error)?
        };
        self.states.undo = Some((before, self.next_index));
        self.next_index = info_next;
        self.record_load_report(report);
        self.clear_rewind();
        self.restored_external_file_timeline();
        Ok(())
    }

    /// Restore the cut before the last successful [`Self::load_named_slot`].
    ///
    /// # Errors
    /// Refuses active claims, missing undo state, or invalid snapshots.
    pub fn undo_load(&mut self) -> Result<(), StateError> {
        if self.claim.is_some() {
            return Err(StateError::Refused);
        }
        let (slot, index) = self.states.undo.as_mut().ok_or(StateError::Invalid)?;
        self.debug.system.load(slot).map_err(positional_error)?;
        self.cold_boot_invalidated = true;
        self.next_index = *index;
        self.states.undo = None;
        self.clear_rewind();
        self.restored_internal_timeline();
        Ok(())
    }

    /// Compute the deterministic `StateHash` at the current canonical cut
    /// without mutating machine state.
    ///
    /// # Errors
    /// Refuses provisional or uncanonical cuts.
    pub fn state_hash(&mut self) -> Result<StateHash, StateError> {
        let states = &mut *self.states;
        let hash = states.hash.get_or_insert_with(|| {
            let (scratch, hash) = self.debug.system.hash_tools();
            states.scratch = scratch;
            hash
        });
        self.debug
            .system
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
                let bound = self.states.file(&self.debug.system)?.0;
                let states = &mut *self.states;
                states.bytes.resize(bound, 0);
                let used = self
                    .debug
                    .system
                    .save_snes_file(&mut states.bytes, &mut states.scratch)
                    .map_err(file_error)?;
                sink.write(&states.bytes[..used])
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                let len = self.positional_len();
                let states = &mut *self.states;
                states.bytes.resize(len, 0);
                self.debug
                    .system
                    .save_snes_positional(&mut states.bytes, &mut states.scratch)
                    .map_err(positional_error)?;
                sink.write(&states.bytes)
            }
            StateContext::SameInstanceManaged => Err(StateError::Unsupported),
        }
    }

    pub(super) fn load_bytes(&mut self, ctx: StateContext, input: &[u8]) -> Result<(), StateError> {
        if self.claim.is_some() {
            return Err(StateError::Refused);
        }
        match ctx {
            StateContext::File => {
                let states = &mut *self.states;
                let _ = states.file(&self.debug.system)?;
                let Some((_, directory)) = states.file.as_mut() else {
                    return Err(StateError::Invalid);
                };
                let report = self
                    .debug
                    .system
                    .load_snes_file(input, &mut states.scratch, directory)
                    .map_err(file_error)?;
                self.states.undo = None;
                self.record_load_report(report);
                self.clear_rewind();
                // Preserve #882 mid-field File restore semantics (incomplete first interval,
                // omitted canonical digests, never redrawing old pixels from RAM).
                self.restored_external_file_timeline();
                Ok(())
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                self.restore_rollback(input)
            }
            StateContext::SameInstanceManaged => Err(StateError::Unsupported),
        }
    }

    /// Only the admitted netplay driver can use its own retained image under
    /// Ranked. All external images must pass the public load gate above.
    pub(super) fn restore_rollback(&mut self, input: &[u8]) -> Result<(), StateError> {
        if input.len() != self.positional_len() {
            return Err(StateError::Invalid);
        }
        self.debug
            .system
            .load_snes_positional(input, &mut self.states.scratch)
            .map_err(positional_error)?;
        self.cold_boot_invalidated = true;
        self.states.undo = None;
        self.clear_rewind();
        self.restored_internal_timeline();
        Ok(())
    }

    /// Start a fresh rewind history with up to `byte_limit` bytes and 600 fields.
    pub fn enable_rewind(&mut self, byte_limit: usize) -> bool {
        self.clear_rewind();
        self.configure_rewind(byte_limit, DEFAULT_FIELDS)
    }

    /// Set the limits, and keep the history that fits them. Refuses while a
    /// claim is active.
    pub fn configure_rewind(&mut self, byte_limit: usize, field_limit: usize) -> bool {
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
            let history = History::new(&self.debug.system, byte_limit, field_limit);
            self.states.rewind = Some(history);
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

    /// Keep the cut at which a run starts, if no cut is kept yet.
    pub(super) fn open_rewind(&mut self) {
        if self.states.rewind.as_ref().is_some_and(History::is_empty) {
            let _ = self.capture_rewind();
        }
    }

    /// Capture the current boundary cut into the rewind history. The host calls
    /// this after each field that it wants there.
    ///
    /// # Errors
    /// Refuses provisional or invalid checkpoints.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        if !self.slot_ready() {
            return Ok(None);
        }
        let cut = self.cut();
        let Some(history) = &mut self.states.rewind else {
            return Ok(None);
        };
        if history.ends_at(cut) {
            // The worker still wants its bytes.
            return Ok(history.latest_capture());
        }
        let picture = self.picture.store(cut).map(Arc::new);
        history.capture_numbered(&mut self.debug.system, self.next_index, picture)
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.states
            .rewind
            .as_mut()
            .is_some_and(|history| history.accept(result))
    }

    /// Retained field cuts strictly before the current cut.
    #[must_use]
    pub fn rewind_available(&self) -> usize {
        self.states
            .rewind
            .as_ref()
            .map_or(0, |history| history.available(self.cut()))
    }

    /// Step back `fields` retained field cuts and show the picture of that cut,
    /// if one was drawn there. Refused while a claim is active.
    ///
    /// # Errors
    /// Refuses active claims, out-of-range steps, or a damaged history.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        if self.claim.is_some() {
            return Err(StateError::Refused);
        }
        let history = self.states.rewind.as_mut();
        let history = history.ok_or(StateError::Unsupported)?;
        let picture = history.rewind(&mut self.debug.system, fields)?;
        self.next_index = history.index();
        self.cold_boot_invalidated = true;
        self.states.undo = None;
        // This clears the picture, so the one of the cut comes after it.
        self.restored_internal_timeline();
        if let Some(stored) = picture {
            self.picture.restore(&stored);
        }
        Ok(())
    }
}
