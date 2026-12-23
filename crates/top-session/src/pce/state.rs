// SPDX-License-Identifier: MPL-2.0
//! TOPS, TOPP, and retained session checkpoints (ADR-0033 §6).

use alloc::{sync::Arc, vec::Vec};
use top_core::{
    Slot, System,
    pce::{Machine, Pce, PceFileTools, prelude::*},
};
use top_host_api::{StateContext, StateError};
use top_state::{HashCache, Scratch, StateHash};

use super::{Capture, FrameDigests, Grid, PceSaveStore, PceSession, Picture, video::StoredPicture};
use crate::{
    RewindCapture, RewindResult,
    rewind::Ring,
    state::{file_error, positional_error},
};

pub(super) struct States {
    scratch: Scratch<Machine>,
    hash: Option<HashCache>,
    file: Option<PceFileTools>,
    bytes: Vec<u8>,
    rewind: Option<Ring<StoredPicture>>,
    pub predicted_picture: Option<Picture>,
}

impl States {
    pub(super) fn new(system: &System<Pce>) -> Self {
        Self {
            scratch: system.state_scratch(),
            hash: None,
            file: None,
            bytes: Vec::new(),
            rewind: None,
            predicted_picture: None,
        }
    }

    fn file(&mut self, system: &System<Pce>) -> Result<&mut PceFileTools, StateError> {
        if self.file.is_none() {
            self.file = Some(system.pce_file_tools().map_err(file_error)?);
        }
        Ok(self.file.as_mut().expect("File tools just prepared"))
    }
}

/// Same-lineage machine slot with the A/V prefix up to the exact cut.
pub struct PceCheckpoint {
    lineage: Arc<()>,
    slot: Slot<Machine>,
    capture: Option<Capture>,
    picture: Option<Arc<Picture>>,
    digests: Option<FrameDigests>,
    field_ticks: u64,
}

impl PceSession {
    #[must_use]
    pub fn positional_len(&self) -> usize {
        self.system.pce_positional_len()
    }

    /// Whether this cut begins a new field.
    #[must_use]
    pub fn slot_ready(&self) -> bool {
        let cut = self.cut();
        self.system
            .pce_field_info(cut)
            .is_some_and(|info| info.aligned)
    }

    /// # Errors
    /// Refuses a provisional or incompatible state.
    pub fn state_hash(&mut self) -> Result<StateHash, StateError> {
        let states = &mut self.states;
        let hash = states.hash.get_or_insert_with(|| {
            let (scratch, hash) = self.system.hash_tools();
            states.scratch = scratch;
            hash
        });
        self.system
            .state_hash(&mut states.scratch, hash)
            .map_err(positional_error)
    }

    /// # Errors
    /// Refuses a provisional cut.
    pub fn checkpoint(&mut self) -> Result<PceCheckpoint, StateError> {
        let mut slot = self.system.slot();
        self.system.save(&mut slot).map_err(positional_error)?;
        Ok(PceCheckpoint {
            lineage: self.lineage.clone(),
            slot,
            capture: self.capture.clone(),
            picture: self.picture.clone(),
            digests: self.digests,
            field_ticks: self.field_ticks,
        })
    }

    /// # Errors
    /// Refuses a checkpoint from an incompatible machine or lineage.
    pub fn restore_checkpoint(&mut self, checkpoint: &mut PceCheckpoint) -> Result<(), StateError> {
        if !Arc::ptr_eq(&self.lineage, &checkpoint.lineage) {
            return Err(StateError::Incompatible);
        }
        self.system
            .load(&mut checkpoint.slot)
            .map_err(positional_error)?;
        self.clear_rewind();
        self.restored();
        self.capture.clone_from(&checkpoint.capture);
        self.picture.clone_from(&checkpoint.picture);
        self.digests = checkpoint.digests;
        self.field_ticks = checkpoint.field_ticks;
        Ok(())
    }

    pub(super) fn save_bytes(&mut self, ctx: StateContext) -> Result<&[u8], StateError> {
        let len = self.positional_len();
        let states = &mut self.states;
        match ctx {
            StateContext::File => {
                states.file(&self.system)?;
                let file = states.file.as_mut().expect("File tools available");
                states.bytes.resize(file.bound, 0);
                let used = self
                    .system
                    .pce_save_file(&mut states.bytes, file)
                    .map_err(file_error)?;
                Ok(&states.bytes[..used])
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                states.bytes.resize(len, 0);
                self.system
                    .pce_encode(&mut states.bytes, &mut states.scratch)
                    .map_err(positional_error)?;
                Ok(&states.bytes)
            }
            StateContext::SameInstanceManaged => Err(StateError::Unsupported),
        }
    }

    pub(super) fn load_bytes(&mut self, ctx: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        match ctx {
            StateContext::File => return self.load_file_with_primary(bytes, [None; 3]),
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                self.system
                    .pce_decode(bytes, &mut self.states.scratch)
                    .map_err(positional_error)?;
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
        }
        self.clear_rewind();
        self.restored();
        Ok(())
    }

    /// Restore a user File with the host's current shared images. Absent
    /// entries use the session's primary mirrors. Settle outstanding
    /// persistence offers before supplying a host snapshot.
    ///
    /// # Errors
    /// Rejects invalid states or shared image lengths before changing the session.
    pub fn load_file_with_primary(
        &mut self,
        bytes: &[u8],
        primary: [Option<&[u8]>; 3],
    ) -> Result<(), StateError> {
        for (store, image) in PceSaveStore::ALL.into_iter().zip(primary) {
            if image.is_some_and(|image| {
                image.len() != store.byte_len() || self.export_save(store).is_none()
            }) {
                return Err(StateError::Invalid);
            }
        }
        let file = self.states.file(&self.system)?;
        self.system.pce_load_file(bytes, file).map_err(file_error)?;
        self.check_restored_saves(primary);
        self.clear_rewind();
        self.restored();
        Ok(())
    }

    fn restored(&mut self) {
        self.save_confirmable = None;
        self.capture = None;
        self.picture = None;
        self.digests = None;
        self.cadence = None;
        self.states.predicted_picture = None;
        self.lcd_previous = None;
        self.lcd_shown = None;
        self.debugger.timeline_changed(self.system.cut());
        self.movie = None;
        let cut = self.cut();
        self.field_ticks = self
            .system
            .pce_field_end()
            .zip(self.system.pce_field_info(cut))
            .map_or(Grid::FIELD, |(end, info)| end.edge - info.start);
    }

    pub fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        if fields == 0 || bytes < self.positional_len() + 16 * core::mem::size_of::<usize>() {
            self.disable_rewind();
            return false;
        }
        let fields = fields.min(usize::MAX - 1);
        if let Some(ring) = &mut self.states.rewind {
            ring.resize_limits(bytes, fields);
        } else {
            self.states.rewind = Some(Ring::new(bytes, fields));
        }
        true
    }

    pub fn disable_rewind(&mut self) {
        self.states.rewind = None;
    }

    fn clear_rewind(&mut self) {
        if let Some(ring) = &mut self.states.rewind {
            ring.clear();
        }
    }

    #[must_use]
    pub fn rewind_available(&self) -> usize {
        self.states
            .rewind
            .as_ref()
            .map_or(0, |ring| ring.available(self.cut()))
    }

    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.states
            .rewind
            .as_ref()
            .map_or((0, 0, false), Ring::usage)
    }

    /// Capture the current field cut for rewind and optional worker compression.
    ///
    /// # Errors
    /// Refuses a provisional or invalid checkpoint.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        if !self.slot_ready() {
            return Ok(None);
        }
        let cut = self.cut();
        let len = self.positional_len();
        let Some(ring) = self
            .states
            .rewind
            .as_mut()
            .filter(|ring| !ring.ends_at(cut))
        else {
            return Ok(None);
        };
        ring.capture(
            &mut self.system,
            &mut self.states.scratch,
            (cut.edge, len),
            self.picture
                .as_deref()
                .map(|picture| Arc::new(picture.store())),
        )
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.states
            .rewind
            .as_mut()
            .is_some_and(|ring| ring.accept(result))
    }

    /// # Errors
    /// Refuses an unavailable cut or invalid rewind image before changing history.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        let cut = self.cut();
        let states = &mut self.states;
        let ring = states.rewind.as_mut().ok_or(StateError::Unsupported)?;
        let (_, picture) = ring.restore_cut(cut, fields, |bytes| {
            self.system
                .pce_decode(bytes, &mut states.scratch)
                .map_err(positional_error)
        })?;
        self.restored();
        // A damaged picture loses only itself: the machine state is intact.
        self.picture = picture
            .and_then(|stored| Picture::restore(&stored).ok())
            .map(Arc::new);
        Ok(())
    }
}
