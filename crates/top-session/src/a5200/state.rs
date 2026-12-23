// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 session checkpoints and transactional external state loads.

use alloc::{
    collections::{BTreeMap, VecDeque},
    vec::Vec,
};
use top_core::{
    ProbeEvent, ResumeSet, Slot,
    a5200::{
        A5200Field, Machine,
        debug_bus::{Event, Interrupt},
        prelude::*,
    },
    av,
};
use top_host_api::{RuleHit, RuleId, RuleStatus, StateContext, StateError};

use super::A5200Session;
use crate::{
    Capture, FrameDigests,
    state::{file_error, positional_error},
};

/// A same-instance snapshot of the machine, partial output and observer journal.
pub struct A5200Checkpoint {
    slot: Slot<Machine>,
    partial: Option<(A5200Field, av::FieldPrefix)>,
    capture: Capture,
    digests: Option<FrameDigests>,
    journal: Vec<ProbeEvent>,
    events: Vec<Event>,
    observer: Option<ObserverCheckpoint>,
}

struct ObserverCheckpoint {
    address: Option<u16>,
    resume: ResumeSet,
    nmi: Option<Interrupt>,
    accepted_nmi: Option<Interrupt>,
    statuses: BTreeMap<RuleId, RuleStatus>,
    hits: VecDeque<RuleHit>,
}

impl A5200Session {
    /// # Errors
    /// Refuses a provisional or incompatible machine cut.
    pub fn checkpoint(&mut self) -> Result<A5200Checkpoint, StateError> {
        let mut slot = self.system.slot();
        self.system.save(&mut slot).map_err(positional_error)?;
        Ok(A5200Checkpoint {
            slot,
            partial: self.staging.partial,
            capture: self.capture.clone(),
            digests: self.digests,
            journal: self.observer_journal().to_vec(),
            events: self.a5200_events().to_vec(),
            observer: self
                .staging
                .inspect
                .as_ref()
                .map(|inspect| ObserverCheckpoint {
                    address: inspect.obs.stop_address,
                    resume: inspect.resume.clone(),
                    nmi: inspect.obs.nmi,
                    accepted_nmi: inspect.obs.accepted_nmi,
                    statuses: inspect.obs.statuses.clone(),
                    hits: inspect.obs.hits.clone(),
                }),
        })
    }

    /// # Errors
    /// Refuses a claim, movie, or checkpoint from another instance.
    pub fn restore_checkpoint(
        &mut self,
        checkpoint: &mut A5200Checkpoint,
    ) -> Result<(), StateError> {
        self.check_external_load()?;
        self.system
            .load(&mut checkpoint.slot)
            .map_err(positional_error)?;
        self.discard_output(true);
        self.staging.partial = checkpoint.partial;
        self.capture.clone_from(&checkpoint.capture);
        self.digests = checkpoint.digests;
        self.field_info = self.capture.view.map(|(info, _, _)| info);
        if let Some(inspect) = &mut self.staging.inspect {
            inspect.obs.journal.clone_from(&checkpoint.journal);
            inspect.obs.events.clone_from(&checkpoint.events);
            if let Some(observer) = &checkpoint.observer {
                inspect.obs.nmi = observer.nmi;
                inspect.obs.accepted_nmi = observer.accepted_nmi;
                inspect.obs.statuses = observer
                    .statuses
                    .iter()
                    .filter(|(id, _)| inspect.obs.rules.contains_key(id))
                    .map(|(&id, &status)| (id, status))
                    .collect();
                inspect.obs.hits = observer
                    .hits
                    .iter()
                    .copied()
                    .filter(|hit| inspect.obs.rules.contains_key(&hit.rule_id))
                    .collect();
                if inspect.obs.stop_address == observer.address {
                    self.system
                        .a5200_restore_inspect_resume(inspect, &observer.resume);
                }
            }
        }
        self.staging.rewind.clear();
        self.remember_rewind();
        Ok(())
    }

    /// # Errors
    /// Refuses a claim or a movie when turning rewind on.
    pub fn configure_rewind(&mut self, fields: usize) -> Result<(), StateError> {
        if fields != 0 {
            self.check_external_load()?;
        }
        self.staging.rewind_capacity = fields;
        self.staging.rewind.clear();
        self.remember_rewind();
        Ok(())
    }

    pub(super) fn remember_rewind(&mut self) {
        let cut = self.cut();
        let capacity = self.staging.rewind_capacity;
        if capacity == 0
            || self.staging.partial.is_some()
            || self
                .staging
                .rewind
                .back()
                .is_some_and(|(last, _)| *last == cut)
        {
            return;
        }
        let mut slot = if self.staging.rewind.len() > capacity {
            self.staging.rewind.pop_front().expect("full ring").1
        } else {
            self.system.slot()
        };
        if self.system.save(&mut slot).is_ok() {
            self.staging.rewind.push_back((cut, slot));
        }
    }

    /// Fields a rewind can step back from the present cut.
    #[must_use]
    pub fn rewind_available(&self) -> usize {
        let current = self.cut();
        let ring = &self.staging.rewind;
        ring.len().saturating_sub(usize::from(
            ring.back().is_some_and(|(cut, _)| *cut == current),
        ))
    }

    /// Retained rewind points and the bytes they hold.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize) {
        let cuts = self.staging.rewind.len();
        (
            cuts,
            cuts.saturating_mul(self.system.a5200_positional_len()),
        )
    }

    /// Rewind by retained fields. From a partial field, one step returns
    /// to the last retained boundary.
    ///
    /// # Errors
    /// Refuses an active claim, movie or unavailable checkpoint.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.check_external_load()?;
        if fields == 0 {
            return Ok(());
        }
        let current = self.cut();
        let ring = &mut self.staging.rewind;
        let index = ring
            .len()
            .checked_sub(fields.saturating_add(usize::from(
                ring.back().is_some_and(|(cut, _)| *cut == current),
            )))
            .ok_or(StateError::Invalid)?;
        self.system
            .load(&mut ring[index].1)
            .map_err(positional_error)?;
        ring.truncate(index + 1);
        self.discard_output(false);
        Ok(())
    }

    pub(super) fn save_bytes(&mut self, ctx: StateContext) -> Result<&[u8], StateError> {
        let staging = &mut *self.staging;
        match ctx {
            StateContext::File => {
                if staging.partial.is_some() {
                    return Err(StateError::Invalid);
                }
                if staging.file.is_none() {
                    staging.file = Some(self.system.a5200_file_tools().map_err(file_error)?);
                }
                let tools = staging.file.as_mut().expect("just initialized");
                staging.bytes.resize(tools.bound, 0);
                let len = self
                    .system
                    .a5200_save_file(&mut staging.bytes, tools)
                    .map_err(file_error)?;
                Ok(&staging.bytes[..len])
            }
            StateContext::SameBinary | StateContext::SameInstance | StateContext::Netplay => {
                staging.bytes.resize(self.system.a5200_positional_len(), 0);
                self.system
                    .a5200_encode(&mut staging.bytes, &mut staging.scratch)
                    .map_err(positional_error)?;
                Ok(&staging.bytes)
            }
            StateContext::SameInstanceManaged => Err(StateError::Unsupported),
        }
    }

    pub(super) fn load_bytes(&mut self, ctx: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        self.check_external_load()?;
        let staging = &mut *self.staging;
        match ctx {
            StateContext::File => {
                if staging.file.is_none() {
                    staging.file = Some(self.system.a5200_file_tools().map_err(file_error)?);
                }
                let report = self
                    .system
                    .a5200_load_file(bytes, staging.file.as_mut().expect("just initialized"))
                    .map_err(file_error)?;
                self.integrity_gate.record_load_report(report);
            }
            StateContext::SameBinary | StateContext::SameInstance | StateContext::Netplay => {
                self.system
                    .a5200_decode(bytes, &mut staging.scratch)
                    .map_err(positional_error)?;
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
        }
        self.staging.rewind.clear();
        self.discard_output(true);
        self.remember_rewind();
        Ok(())
    }

    pub(super) fn check_external_load(&self) -> Result<(), StateError> {
        self.integrity_gate
            .check()
            .map_err(|_| StateError::Refused)?;
        if self.staging.playback.is_some() || self.staging.recording.is_some() {
            return Err(StateError::Refused);
        }
        Ok(())
    }

    fn discard_output(&mut self, clear_freezes: bool) {
        let cut = self.cut();
        if clear_freezes {
            self.staging.memory.clear_freezes();
        }
        self.integrity_gate.invalidate_cold_boot();
        self.staging.partial = None;
        self.capture.view = None;
        self.field_info = None;
        self.digests = None;
        self.staging.picture.info = None;
        let staging = &mut *self.staging;
        if let Some(inspect) = &mut staging.inspect {
            staging
                .memory
                .timeline_changed(Some(&mut inspect.obs.memory), cut);
            inspect.invalidate_history();
            inspect.obs.clear_history();
            inspect.obs.statuses.clear();
            inspect.obs.hits.clear();
        } else {
            staging.memory.timeline_changed(None, cut);
        }
    }
}
