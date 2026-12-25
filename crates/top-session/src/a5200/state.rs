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
    Capture, FrameDigests, RewindCapture, RewindResult,
    history::History,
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
        self.forget_rewind();
        self.remember_rewind();
        Ok(())
    }

    /// # Errors
    /// Refuses a claim or a movie when turning rewind on.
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
            self.check_external_load()?;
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
        if self.staging.partial.is_some() {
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

    /// Fields a rewind can step back from the present cut.
    #[must_use]
    pub fn rewind_available(&self) -> usize {
        let history = self.staging.rewind.as_ref();
        history.map_or(0, |history| history.available(self.cut()))
    }

    /// Whether the byte limit has shortened the history.
    #[must_use]
    pub fn rewind_memory_limited(&self) -> bool {
        let history = self.staging.rewind.as_ref();
        history.is_some_and(|history| history.usage().2)
    }

    /// Retained rewind points and the bytes they hold.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize) {
        let history = self.staging.rewind.as_ref();
        let (cuts, bytes, _) = history.map_or((0, 0, false), History::usage);
        (cuts, bytes)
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
        let history = self.staging.rewind.as_mut().ok_or(StateError::Invalid)?;
        history.rewind(&mut self.system, fields)?;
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
        self.forget_rewind();
        self.discard_output(true);
        self.remember_rewind();
        Ok(())
    }

    pub(super) fn check_external_load(&self) -> Result<(), StateError> {
        self.integrity_gate.check().map_err(|_| StateError::Refused)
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
