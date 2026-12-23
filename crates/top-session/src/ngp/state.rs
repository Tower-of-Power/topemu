// SPDX-License-Identifier: MPL-2.0
//! States, slots and rewind of the Pocket session (ADR-0019 "State identity
//! and compatibility"). A Positional image is valid at any cut and a File is
//! taken at field cuts. Every load stages before it commits, so a refusal
//! changes neither the machine nor the durable images.
use alloc::vec::Vec;
use top_core::{
    Slot, System,
    ngp::{Machine, Ngp, NgpExt, NgpStateExt, persist::Lineage},
};
use top_host_api::{StateContext, StateError, StateSink};
use top_state::{HashCache, Scratch, StateHash, file::Directory};

use super::NgpSession;
use crate::{
    RewindCapture, RewindResult,
    rewind::Ring,
    state::{encode_slot, file_error, positional_error, thumbnail},
};

const DEFAULT_FIELDS: usize = 600;

pub(crate) struct States {
    pub(crate) scratch: Scratch<Machine>,
    pub(crate) rewind: Option<Ring>,
    hash: Option<HashCache>,
    file: Option<(usize, Directory)>,
    bytes: Vec<u8>,
}

impl States {
    pub(super) fn new(system: &System<Ngp>) -> Self {
        Self {
            scratch: system.state_scratch(),
            rewind: None,
            hash: None,
            file: None,
            bytes: Vec::new(),
        }
    }

    fn file(&mut self, system: &System<Ngp>) -> Result<&mut (usize, Directory), StateError> {
        if self.file.is_none() {
            let (bound, chunks) = system
                .ngp_file_requirements(&mut self.scratch)
                .map_err(file_error)?;
            self.file = Some((bound, Directory::try_new(chunks + 2).map_err(file_error)?));
        }
        Ok(self.file.as_mut().expect("File tools were just built"))
    }
}

impl NgpSession {
    /// Whether a File or named slot can be taken here: the cut stands before an
    /// entry into line 152.
    #[must_use]
    pub fn slot_ready(&self) -> bool {
        self.system.ngp_field_aligned()
    }

    #[must_use]
    pub fn positional_len(&self) -> usize {
        self.system.ngp_positional_size()
    }

    /// The largest state this configuration can produce.
    ///
    /// # Errors
    /// Refuses a configuration whose File size cannot be represented.
    pub fn host_state_size(&mut self) -> Result<usize, StateError> {
        let bound = self.states.file(&self.system)?.0;
        Ok(bound.max(self.positional_len()))
    }

    #[must_use]
    pub fn new_slot(&self) -> Slot<Machine> {
        self.system.slot()
    }

    /// Save a private rollback checkpoint.
    ///
    /// # Errors
    /// Refuses an incompatible slot or a provisional cut.
    pub fn save_slot(&mut self, slot: &mut Slot<Machine>) -> Result<(), StateError> {
        self.system.save(slot).map_err(positional_error)
    }

    /// Restore a private rollback checkpoint of this session's own timeline.
    /// The writer keeps ordinary confirmation from the restored cut.
    ///
    /// # Errors
    /// Refuses an invalid or incompatible slot before changing the timeline.
    ///
    /// The slot must come from this session's own timeline: the machine
    /// identity is checked, its provenance cannot be. A claim admits no
    /// rollback.
    pub fn load_slot(&mut self, slot: &mut Slot<Machine>) -> Result<(), StateError> {
        if self.claim.is_some() {
            return Err(StateError::Refused);
        }
        self.system.load(slot).map_err(positional_error)?;
        self.cold_boot_invalidated = true;
        self.clear_rewind();
        self.restored_timeline();
        let cut = self.system.cut().edge;
        self.restore_lineage(Lineage::Retained { cut });
        Ok(())
    }

    /// A portable File with the frontend's label and thumbnail.
    ///
    /// # Errors
    /// Refuses a cut that is not a field cut and a bound that cannot be
    /// represented.
    pub fn save_named_slot(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        if !self.slot_ready() {
            return Err(StateError::Invalid);
        }
        let cut = self.system.cut();
        if self.picture.info.is_none() {
            let info = super::field_info(self.next_index, cut, cut, true, true);
            self.picture.render(&self.system, info);
        }
        let thumb = thumbnail(self.picture.frame().ok_or(StateError::Invalid)?);
        let content = self.system.ngp_content_digest();
        let bound = self.states.file(&self.system)?.0;
        encode_slot(
            self.next_index,
            content,
            label,
            &thumb,
            bound,
            |out, chunks| {
                self.system
                    .save_ngp_file_with_session(out, &mut self.states.scratch, chunks)
            },
        )
    }

    /// Load a named slot. Detaches the durable images like any File.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid state without altering anything.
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
                if !self.slot_ready() {
                    return Err(StateError::Invalid);
                }
                let bound = self.states.file(&self.system)?.0;
                let states = &mut self.states;
                states.bytes.resize(bound, 0);
                let used = self
                    .system
                    .save_ngp_file(&mut states.bytes, &mut states.scratch)
                    .map_err(file_error)?;
                sink.write(&states.bytes[..used])
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                let len = self.positional_len();
                let states = &mut self.states;
                states.bytes.resize(len, 0);
                self.system
                    .save_ngp_positional(&mut states.bytes, &mut states.scratch)
                    .map_err(positional_error)?;
                sink.write(&states.bytes)
            }
            StateContext::SameInstanceManaged => Err(StateError::Unsupported),
        }
    }

    /// Restore external bytes. Both durable images detach for the rest of the
    /// session: a File or an unknown Positional image has no provenance the
    /// writer can vouch for, even when its bytes happen to match.
    pub(super) fn load_bytes(&mut self, ctx: StateContext, input: &[u8]) -> Result<(), StateError> {
        if self.claim.is_some() {
            return Err(StateError::Refused);
        }
        match ctx {
            StateContext::File => {
                let states = &mut self.states;
                states.file(&self.system)?;
                let directory = &mut states.file.as_mut().expect("File tools exist").1;
                self.system
                    .load_ngp_file(input, &mut states.scratch, directory)
                    .map_err(file_error)?;
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                self.system
                    .load_ngp_positional(input, &mut self.states.scratch)
                    .map_err(positional_error)?;
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
        }
        self.cold_boot_invalidated = true;
        self.clear_rewind();
        self.restored_timeline();
        self.restore_lineage(Lineage::Foreign);
        Ok(())
    }

    /// Start a fresh rewind ring with at most this many stored payload bytes
    /// and 600 fields of history. Returns false if a keyframe exceeds the
    /// limit or a claim forbids speculative history.
    pub fn enable_rewind(&mut self, byte_limit: usize) -> bool {
        self.configure_rewind(byte_limit, DEFAULT_FIELDS)
    }

    pub fn configure_rewind(&mut self, byte_limit: usize, field_limit: usize) -> bool {
        if self.claim.is_some()
            || field_limit == 0
            || self.positional_len() + core::mem::size_of::<usize>() * 16 > byte_limit
        {
            self.disable_rewind();
            return false;
        }
        self.states.rewind = Some(Ring::new(byte_limit, field_limit.min(usize::MAX - 1)));
        true
    }

    pub fn disable_rewind(&mut self) {
        self.states.rewind = None;
    }

    pub(crate) fn clear_rewind(&mut self) {
        if let Some(ring) = &mut self.states.rewind {
            ring.clear();
        }
    }

    /// `(entries, payload bytes, memory limited)`.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.states
            .rewind
            .as_ref()
            .map_or((0, 0, false), Ring::usage)
    }

    /// Capture the current cut unless the ring already ends there. A refused
    /// capture leaves the ring as it was.
    pub(super) fn checkpoint_rewind(&mut self) {
        let _ = self.capture_rewind();
    }

    /// # Errors
    /// Refuses a provisional or invalid checkpoint.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        let cut = self.cut();
        let len = self.positional_len();
        let Some(ring) = &mut self.states.rewind else {
            return Ok(None);
        };
        if ring.ends_at(cut) {
            return Ok(None);
        }
        ring.capture(
            &mut self.system,
            &mut self.states.scratch,
            (cut.edge, len),
            None,
        )
    }

    /// The latest capture's bytes, for a worker to compress.
    pub fn take_rewind_capture(&mut self) -> Option<RewindCapture> {
        self.states.rewind.as_ref()?.latest_capture()
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.states
            .rewind
            .as_mut()
            .is_some_and(|ring| ring.accept(result))
    }

    /// Fields the ring can still step back.
    #[must_use]
    pub fn rewind_available(&self) -> usize {
        self.states
            .rewind
            .as_ref()
            .map_or(0, |ring| ring.available(self.cut()))
    }

    /// Step back `fields` retained fields. The durable writer keeps ordinary
    /// confirmation only if the restored cut holds the images it holds
    /// already; any other rewind detaches both images (ADR-0019 "One host
    /// writer", item 4).
    ///
    /// # Errors
    /// Refuses an unavailable cut, an active claim or an invalid image.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        if self.claim.is_some() {
            return Err(StateError::Refused);
        }
        let cut = self.cut();
        let states = &mut *self.states;
        let ring = states.rewind.as_mut().ok_or(StateError::Unsupported)?;
        let system = &mut self.system;
        ring.restore_cut(cut, fields, |bytes| {
            system
                .load_ngp_positional(bytes, &mut states.scratch)
                .map_err(positional_error)
        })?;
        self.cold_boot_invalidated = true;
        self.restored_timeline();
        let restored = self.system.ngp_capture(self.anchor);
        let lineage = match &self.saves {
            Some(saves)
                if saves
                    .newest()
                    .is_some_and(|held| held.same_content(&restored)) =>
            {
                Lineage::Retained {
                    cut: self.system.cut().edge,
                }
            }
            _ => Lineage::Foreign,
        };
        self.restore_lineage(lineage);
        Ok(())
    }
}
