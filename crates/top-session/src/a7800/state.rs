// SPDX-License-Identifier: MPL-2.0
//! File and positional identity, private slots, and rewind publication.

use alloc::{sync::Arc, vec::Vec};
use sha2::{Digest, Sha256};
use top_core::{
    Slot, System,
    a7800::{A7800, A7800Ext, A7800FileTools, A7800StateExt, Machine},
};
use top_host_api::{StateContext, StateError};
use top_state::{HashCache, Scratch, StateHash};

use crate::{
    RewindCapture, RewindResult,
    rewind::Ring,
    state::{file_error, positional_error},
};

use super::{A7800Session, Capture, Picture, presentation::StoredPicture};

const MAGIC: [u8; 8] = [b'A', b'7', b'8', b'0', b'S', 1, super::FRAME_CUT, 0];

pub(super) struct States {
    scratch: Scratch<Machine>,
    hash: Option<HashCache>,
    file: Option<A7800FileTools>,
    history: Option<Ring<StoredPicture>>,
    prediction: Option<Slot<Machine>>,
}

impl States {
    pub(super) fn new(system: &System<A7800>) -> Self {
        Self {
            scratch: system.state_scratch(),
            hash: None,
            file: None,
            history: None,
            prediction: None,
        }
    }

    pub(super) fn power_cycled(&mut self, system: &System<A7800>) {
        let history = self.history.take();
        *self = Self::new(system);
        self.history = history;
        if let Some(history) = &mut self.history {
            history.clear();
        }
    }

    fn file(&mut self, system: &System<A7800>) -> Result<&mut A7800FileTools, StateError> {
        if self.file.is_none() {
            self.file = Some(system.a7800_file_tools().map_err(file_error)?);
        }
        self.file.as_mut().ok_or(StateError::Invalid)
    }
}

/// Same-instance slot with the retained A/V prefix.
pub struct A7800Checkpoint {
    slot: Slot<Machine>,
    capture: Capture,
    picture: Picture,
}

impl A7800Session {
    fn launch_hash(&self) -> Sha256 {
        let mut hash = Sha256::new();
        hash.update(self.content_identity);
        hash.update(self.system.a7800_fingerprint());
        hash
    }

    /// Resolved board and launch identity of a saved state. RAM cheats are
    /// left out: they switch on and off during play, and a state taken with
    /// one set loads under any other.
    fn state_identity(&self) -> [u8; 32] {
        self.launch_hash().finalize().into()
    }

    /// Resolved board and launch identity of a movie or a claim, with the RAM
    /// cheats that shape every field. Without any it is the state identity.
    #[must_use]
    pub fn replay_identity(&self) -> [u8; 32] {
        let mut hash = self.launch_hash();
        for &patch in self.patches.ram_writes() {
            if let top_cheats::Patch::RamByte { address, value } = patch {
                hash.update(address.to_le_bytes());
                hash.update([value]);
            }
        }
        hash.finalize().into()
    }

    /// # Errors
    /// Refuses a provisional or invalid state.
    pub fn state_hash(&mut self) -> Result<StateHash, StateError> {
        let hash = self
            .states
            .hash
            .get_or_insert_with(|| self.system.hash_tools().1);
        self.system
            .state_hash(&mut self.states.scratch, hash)
            .map_err(positional_error)
    }

    /// # Errors
    /// Refuses a provisional or invalid state.
    pub fn checkpoint(&mut self) -> Result<A7800Checkpoint, StateError> {
        let mut slot = self.system.slot();
        self.system.save(&mut slot).map_err(positional_error)?;
        Ok(A7800Checkpoint {
            slot,
            capture: self.capture.clone(),
            picture: self.picture.clone(),
        })
    }

    /// # Errors
    /// Refuses a slot from an incompatible instance and loads during recording.
    pub fn restore_checkpoint(
        &mut self,
        checkpoint: &mut A7800Checkpoint,
    ) -> Result<(), StateError> {
        self.allow_load()?;
        self.system
            .load(&mut checkpoint.slot)
            .map_err(positional_error)?;
        self.clear_rewind();
        self.detach_divergent_battery();
        self.integrity_gate.invalidate_cold_boot();
        self.detach_divergent_hsc();
        if let Some(debugger) = &mut self.debugger {
            debugger.clear_freezes();
        }
        self.after_restore();
        self.capture.restore_prefix(&checkpoint.capture);
        self.picture.clone_from(&checkpoint.picture);
        self.picture.render(&self.presentation, self.region());
        Ok(())
    }

    /// Encode state. Mid-field File and positional images omit the optional
    /// output prefix. A same-instance checkpoint also carries that prefix.
    ///
    /// # Errors
    /// Refuses an invalid cut or a managed state context.
    pub fn save_bytes(&mut self, context: StateContext) -> Result<Vec<u8>, StateError> {
        let mut bytes = MAGIC.to_vec();
        bytes.extend(self.state_identity());
        let header = bytes.len();
        match context {
            StateContext::File => {
                let tools = self.states.file(&self.system)?;
                bytes.resize(header + tools.bound, 0);
                let used = self
                    .system
                    .a7800_save_file(&mut bytes[header..], tools)
                    .map_err(file_error)?;
                bytes.truncate(header + used);
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                bytes.resize(header + self.system.a7800_positional_len(), 0);
                self.system
                    .a7800_encode(&mut bytes[header..], &mut self.states.scratch)
                    .map_err(positional_error)?;
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
        }
        Ok(bytes)
    }

    /// # Errors
    /// Rejects incompatible identity, malformed state, and loads during recording.
    pub fn load_bytes(&mut self, context: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        self.load_bytes_at(context, bytes, None)
    }

    pub(super) fn load_bytes_at(
        &mut self,
        context: StateContext,
        bytes: &[u8],
        expected: Option<top_core::Time>,
    ) -> Result<(), StateError> {
        self.allow_load()?;
        let bytes = bytes.strip_prefix(&MAGIC).ok_or(StateError::Incompatible)?;
        let bytes = bytes
            .strip_prefix(self.state_identity().as_slice())
            .ok_or(StateError::Incompatible)?;
        match context {
            StateContext::File => {
                let tools = self.states.file(&self.system)?;
                if let Some(expected) = expected {
                    let mut rollback = self.system.slot();
                    let valid = crate::run_ahead::with_private_slot(
                        &mut self.system,
                        &mut rollback,
                        |system| {
                            system.a7800_load_file(bytes, tools).map_err(file_error)?;
                            (system.cut() == expected)
                                .then_some(())
                                .ok_or(StateError::Invalid)
                        },
                    )
                    .ok_or(StateError::Invalid)?;
                    valid?;
                }
                self.system
                    .a7800_load_file(bytes, tools)
                    .map_err(file_error)?;
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                self.system
                    .a7800_decode(bytes, &mut self.states.scratch)
                    .map_err(positional_error)?;
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
        }
        if context == StateContext::Netplay {
            if let Some(battery) = &mut self.battery {
                battery.detached = true;
            }
            if let Some(store) = &mut self.eeprom {
                store.detached = true;
            }
            self.detach_hsc();
        }
        self.clear_rewind();
        self.detach_divergent_battery();
        self.integrity_gate.invalidate_cold_boot();
        self.detach_divergent_hsc();
        if let Some(debugger) = &mut self.debugger {
            debugger.clear_freezes();
        }
        self.after_restore();
        Ok(())
    }

    fn allow_load(&self) -> Result<(), StateError> {
        if self.movie.is_some() || self.integrity_gate.forced {
            Err(StateError::Refused)
        } else {
            Ok(())
        }
    }

    fn at_boundary(&self) -> bool {
        self.cut().edge
            == self
                .system
                .a7800_boundary()
                .map_or(0, |boundary| boundary.end)
    }

    pub(super) fn after_restore(&mut self) {
        self.last_field = None;
        self.last_stop = None;
        self.digests = None;
        if core::mem::take(&mut self.speculative) {
            self.picture = Picture::default();
        }
        self.predicted = None;
        self.capture.clear();
        self.capture.reset_listening_cut();
        self.capture.incomplete = !self.at_boundary();
        let cut = self.cut();
        if let Some(debugger) = &mut self.debugger {
            debugger.clear_history(cut);
        }
        self.seed_dma_budget();
    }

    pub fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        if self.integrity_gate.forced
            || fields == 0
            || bytes < self.system.a7800_positional_len() + 256
        {
            return false;
        }
        let fields = fields.min(usize::MAX - 1);
        if let Some(history) = &mut self.states.history {
            history.resize_limits(bytes, fields);
        } else {
            self.states.history = Some(Ring::new(bytes, fields));
        }
        true
    }

    pub fn disable_rewind(&mut self) {
        self.states.history = None;
    }

    pub(super) fn clear_rewind(&mut self) {
        if let Some(history) = &mut self.states.history {
            history.clear();
        }
    }

    #[must_use]
    pub fn rewind_available(&self) -> usize {
        self.states
            .history
            .as_ref()
            .map_or(0, |history| history.available(self.cut()))
    }

    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.states
            .history
            .as_ref()
            .map_or((0, 0, false), Ring::usage)
    }

    /// # Errors
    /// Refuses an invalid positional state.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        if self.movie.is_some()
            || self.speculative
            || self.active_integrity_claim().is_some()
            || !self.at_boundary()
        {
            return Ok(None);
        }
        let cut = self.cut();
        let size = self.system.a7800_positional_len();
        let Some(history) = &mut self.states.history else {
            return Ok(None);
        };
        if history.ends_at(cut) {
            return Ok(None);
        }
        let picture = self.picture.store().map(Arc::new);
        history.capture(
            &mut self.system,
            &mut self.states.scratch,
            (cut.edge, size),
            picture,
        )
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.states
            .history
            .as_mut()
            .is_some_and(|history| history.accept(result))
    }

    /// # Errors
    /// Refuses an unavailable cut, invalid state, or rewind during recording.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.allow_load()?;
        let cut = self.cut();
        let states = &mut *self.states;
        let history = states.history.as_mut().ok_or(StateError::Unsupported)?;
        let (_, picture) = history.restore_cut(cut, fields, |bytes| {
            self.system
                .a7800_decode(bytes, &mut states.scratch)
                .map_err(positional_error)
        })?;
        self.detach_divergent_battery();
        self.integrity_gate.invalidate_cold_boot();
        self.detach_divergent_hsc();
        self.after_restore();
        // A damaged picture loses only itself: the machine state is intact.
        self.picture = picture
            .and_then(|stored| Picture::restore(&stored).ok())
            .unwrap_or_default();
        self.picture.render(&self.presentation, self.region());
        Ok(())
    }

    pub(super) fn predict_picture(&mut self) {
        let Some(depth) = self.run_ahead.filter(|_| !self.speculative) else {
            return;
        };
        let Some(info) = self.last_field.filter(|info| info.complete) else {
            return;
        };
        let region = self.region();
        let slot = self
            .states
            .prediction
            .get_or_insert_with(|| self.system.slot());
        let capture = self.prediction_capture.get_or_insert_with(Capture::new);
        let predicted = crate::run_ahead::with_private_slot(&mut self.system, slot, |system| {
            for step in 1..=depth.get() {
                let target = system.a7800_next_frame_cut()?;
                Self::apply_ram(system, &self.patches);
                capture.clear();
                capture.run(system, target, step == depth.get()).ok()?;
            }
            let boundary = system.a7800_boundary()?;
            capture.finish(boundary, region)?.picture
        });
        if let Some(Some((codes, source))) = predicted {
            let mut picture = Picture::default();
            picture.codes = codes;
            picture.tia = source == top_core::av::SourceId::Tia;
            picture.render(&self.presentation, region);
            picture.stamp(info);
            self.predicted = Some(picture);
        }
    }
}
