// SPDX-License-Identifier: MPL-2.0
//! XEGS state, checkpoints and retained rewind cuts.

use alloc::{
    collections::{BTreeMap, VecDeque},
    vec,
    vec::Vec,
};
use top_core::{
    ProbeEvent, ResumeSet, Slot,
    a8::{A8SessionExt, FieldTarget, Machine},
    av,
};
use top_host_api::{RuleHit, RuleId, RuleStatus, StateContext, StateError};
use top_state::file::{self, Directory};

use super::{A8Identity, A8Operation, A8Session};
use crate::{
    Capture, FrameDigests, RewindCapture, RewindResult,
    history::History,
    state::{file_error, positional_error},
};

const MAGIC: &[u8; 8] = b"TOPXEGS\x01";
const HEADER: usize = MAGIC.len() + 2 + 8;

/// Same-instance state including the native AV prefix of a stopped field.
pub struct A8Checkpoint {
    identity: A8Identity,
    instance: u64,
    slot: Slot<Machine>,
    capture: Capture,
    partial: Option<(FieldTarget, av::FieldPrefix)>,
    digests: Option<FrameDigests>,
    observer: Option<ObserverCheckpoint>,
}

struct ObserverCheckpoint {
    stop_pc: Option<u16>,
    resume: ResumeSet,
    journal: Vec<ProbeEvent>,
    statuses: BTreeMap<RuleId, RuleStatus>,
    hits: VecDeque<RuleHit>,
}

impl A8Session {
    fn check_restore(&self, operation: A8Operation) -> Result<(), StateError> {
        self.check_operation(operation)
            .map_err(|_| StateError::Refused)?;
        if self.staging.recording.is_some() {
            return Err(StateError::Refused);
        }
        Ok(())
    }

    /// # Errors
    /// Refuses a provisional or incompatible machine cut.
    pub fn checkpoint(&mut self) -> Result<A8Checkpoint, StateError> {
        let mut slot = self.system.slot();
        self.system.save(&mut slot).map_err(positional_error)?;
        let observer = self.staging.inspect.as_mut().map(|inspect| {
            inspect.prepare_history(self.system.history_stamp(), |a, b| a == b);
            ObserverCheckpoint {
                stop_pc: inspect.obs.stop_pc,
                resume: inspect.resume.clone(),
                journal: inspect.obs.journal.clone(),
                statuses: inspect.obs.statuses.clone(),
                hits: inspect.obs.hits.clone(),
            }
        });
        Ok(A8Checkpoint {
            identity: *self.boot_identity(),
            instance: self.system.state().instance(),
            slot,
            capture: self.capture.clone(),
            partial: self.staging.partial,
            digests: self.digests,
            observer,
        })
    }

    /// # Errors
    /// Refuses claims, movies and checkpoints from a foreign instance.
    pub fn restore_checkpoint(&mut self, checkpoint: &mut A8Checkpoint) -> Result<(), StateError> {
        self.check_restore(A8Operation::Load)?;
        if checkpoint.identity != *self.boot_identity()
            || checkpoint.instance != self.system.state().instance()
        {
            return Err(StateError::Incompatible);
        }
        self.system
            .load(&mut checkpoint.slot)
            .map_err(positional_error)?;
        self.staging.memory.freezes.clear();
        self.after_restore();
        self.capture.clone_from(&checkpoint.capture);
        self.staging.partial = checkpoint.partial;
        self.digests = checkpoint.digests;
        self.field_info = self.capture.view.map(|(info, _, _)| info);
        if let (Some(inspect), Some(observer)) = (&mut self.staging.inspect, &checkpoint.observer) {
            let obs = &mut inspect.obs;
            obs.journal.clone_from(&observer.journal);
            // Rules replaced since the checkpoint keep no history from it.
            obs.statuses.clone_from(&observer.statuses);
            obs.statuses.retain(|id, _| obs.rules.contains_key(id));
            obs.hits.clone_from(&observer.hits);
            obs.hits.retain(|hit| obs.rules.contains_key(&hit.rule_id));
            // The refreshed machine history still represents the checkpoint's
            // pending occurrence. A different rule gets no waiver.
            if inspect.obs.stop_pc == observer.stop_pc {
                inspect.resume.clone_from(&observer.resume);
                inspect.accept_history(self.system.history_stamp(), false);
            }
        }
        self.forget_rewind();
        self.remember_rewind();
        Ok(())
    }

    /// # Errors
    /// Refuses saves away from a field cut or in an unsupported context.
    pub fn save_bytes(&self, context: StateContext) -> Result<Vec<u8>, StateError> {
        let instance = self.file_instance(context)?;
        if self.staging.partial.is_some() {
            return Err(StateError::Invalid);
        }
        let mut scratch = self.system.state_scratch();
        let (bound, _) = self
            .system
            .a8_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut bytes = vec![
            0;
            HEADER
                .checked_add(bound)
                .ok_or(StateError::BufferTooSmall)?
        ];
        bytes[..MAGIC.len()].copy_from_slice(MAGIC);
        bytes[MAGIC.len()..MAGIC.len() + 2]
            .copy_from_slice(&self.staging.identity.ports.map(|kind| kind as u8));
        bytes[HEADER - 8..HEADER].copy_from_slice(&instance.to_be_bytes());
        let len = self
            .system
            .a8_save_file(&mut bytes[HEADER..], &mut scratch)
            .map_err(file_error)?;
        bytes.truncate(HEADER + len);
        Ok(bytes)
    }

    /// # Errors
    /// Refuses foreign boot identities, unsupported contexts, invalid files
    /// or public loads in a restricted epoch.
    pub fn load_bytes(&mut self, context: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        self.check_restore(A8Operation::Load)?;
        let instance = self.file_instance(context)?;
        let (header, bytes) = bytes.split_at_checked(HEADER).ok_or(StateError::Invalid)?;
        if &header[..MAGIC.len()] != MAGIC
            || header[MAGIC.len()..MAGIC.len() + 2]
                != self.staging.identity.ports.map(|kind| kind as u8)
            || header[HEADER - 8..] != instance.to_be_bytes()
            || file::image_epoch(bytes).map_err(file_error)? != self.behaviour_epoch()
        {
            return Err(StateError::Incompatible);
        }
        let mut scratch = self.system.state_scratch();
        let (_, chunks) = self
            .system
            .a8_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut directory = Directory::try_new(chunks).map_err(file_error)?;
        let report = self
            .system
            .a8_load_file(bytes, &mut scratch, &mut directory)
            .map_err(file_error)?;
        self.integrity_gate.record_load_report(report);
        self.staging.memory.freezes.clear();
        self.after_restore();
        self.forget_rewind();
        self.remember_rewind();
        Ok(())
    }

    fn file_instance(&self, context: StateContext) -> Result<u64, StateError> {
        match context {
            StateContext::File | StateContext::SameBinary => Ok(0),
            StateContext::SameInstance => Ok(self.system.state().instance()),
            StateContext::Netplay | StateContext::SameInstanceManaged => {
                Err(StateError::Unsupported)
            }
        }
    }

    /// # Errors
    /// Refuses to enable a rewind history during a claim or movie.
    pub fn configure_rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.configure_rewind_within(usize::MAX, fields)?;
        self.forget_rewind();
        self.remember_rewind();
        Ok(())
    }

    /// Keep at most this many fields and bytes, and of the present history what
    /// fits.
    ///
    /// # Errors
    /// As [`Self::configure_rewind`].
    pub fn configure_rewind_within(
        &mut self,
        bytes: usize,
        fields: usize,
    ) -> Result<(), StateError> {
        if fields != 0 {
            self.check_restore(A8Operation::Rewind)?;
        }
        if fields == 0 {
            self.staging.rewind = None;
        } else if let Some(history) = &mut self.staging.rewind {
            history.set_limits(bytes, fields);
        } else {
            self.staging.rewind = Some(History::new(&self.system, bytes, fields));
        }
        self.remember_rewind();
        Ok(())
    }

    #[must_use]
    pub fn rewind_available(&self) -> usize {
        let history = self.staging.rewind.as_ref();
        history.map_or(0, |history| history.available(self.cut()))
    }

    #[must_use]
    pub const fn slot_ready(&self) -> bool {
        self.staging.partial.is_none()
    }

    #[must_use]
    pub const fn positional_size(&self) -> usize {
        top_state::fixed_size_bound(self.system.state())
    }

    /// Whether the byte limit has shortened the history.
    #[must_use]
    pub fn rewind_memory_limited(&self) -> bool {
        let history = self.staging.rewind.as_ref();
        history.is_some_and(|history| history.usage().2)
    }

    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize) {
        let history = self.staging.rewind.as_ref();
        let (count, bytes, _) = history.map_or((0, 0, false), History::usage);
        (count, bytes)
    }

    /// # Errors
    /// Refuses restricted operations and unavailable cuts.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.check_restore(A8Operation::Rewind)?;
        if fields == 0 {
            return Ok(());
        }
        let history = self.staging.rewind.as_mut().ok_or(StateError::Invalid)?;
        history.rewind(&mut self.system, fields)?;
        self.after_restore();
        Ok(())
    }

    pub(super) fn forget_rewind(&mut self) {
        if let Some(history) = &mut self.staging.rewind {
            history.forget();
        }
    }

    /// Keep the present cut, as after a load. A cut that cannot be saved leaves
    /// the history as it is.
    pub(super) fn remember_rewind(&mut self) {
        let _ = self.capture_rewind();
    }

    /// Keep the present cut. The host calls this after each field that it wants
    /// in the history. A stop inside a field stores nothing.
    ///
    /// # Errors
    /// Refuses an invalid checkpoint.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        let cut = self.cut();
        if self.staging.partial.is_some() || self.check_restore(A8Operation::Rewind).is_err() {
            return Ok(None);
        }
        let Some(history) = &mut self.staging.rewind else {
            return Ok(None);
        };
        if history.ends_at(cut) {
            // The worker still wants its bytes.
            return Ok(history.latest_capture());
        }
        history.capture(&mut self.system, None)
    }

    /// Accept a compressed capture only while its branch and entry are live.
    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        let history = self.staging.rewind.as_mut();
        history.is_some_and(|history| history.accept(result))
    }

    fn after_restore(&mut self) {
        self.integrity_gate.invalidate_cold_boot();
        self.clear_output();
    }

    fn clear_output(&mut self) {
        let cut = self.cut();
        self.staging.partial = None;
        self.staging.memory.timeline_changed();
        let staging = &mut *self.staging;
        if let Some(inspect) = &mut staging.inspect {
            staging
                .collected
                .timeline_changed(&mut inspect.obs.collector);
            inspect.invalidate_history();
            inspect.obs.clear_history(cut);
        }
        self.detach_idle_observer();
        self.staging.picture.clear();
        self.capture.view = None;
        self.field_info = None;
        self.digests = None;
    }

    pub(super) fn after_power_cycle(&mut self) {
        self.clear_output();
        self.staging.generation += 1;
        self.staging.recovery = self.system.slot();
        self.staging.equality = self.system.slot();
        if let Some(history) = &mut self.staging.rewind {
            history.restart(&self.system);
        }
        if let Some(ahead) = &mut self.staging.ahead {
            ahead.slot = self.system.slot();
        }
        self.remember_rewind();
    }
}
