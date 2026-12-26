// SPDX-License-Identifier: MPL-2.0
use alloc::{collections::VecDeque, sync::Arc, vec::Vec};
use top_core::{
    Slot, System,
    tdo::{PBUS_SLOTS, Tdo, TdoFileTools, TdoMachine, prelude::*},
};
use top_host_api::{CoreSession, ExecutionIdentity, StateContext, StateError, StateToken, Time};
use top_state::{Get, HashCache, Put, Scratch, StateHash, Xxh64, file};

use super::{
    TdoPresentation, TdoSession,
    input::{EVENT_LEN, Port, QUEUE_LIMIT, TdoMovieEntry, decode_entry, encode_entry, take},
    movie::Playback,
    presentation::Capture,
};
use crate::{
    FrameDigests, RewindCapture, RewindResult,
    history::History,
    hosted_rewind::SessionCut,
    state::{file_error, positional_error},
};

const STATE_MAGIC: &[u8; 8] = b"TOPTDOS\x01";
const MANAGED_LIMIT: usize = 16;

/// What the session holds at a cut beside the machine.
pub(super) struct Host {
    attached: [Port; PBUS_SLOTS],
    pending: VecDeque<TdoMovieEntry>,
}

pub(super) type Timeline = History<TdoMachine, SessionCut<Host>>;

pub(super) struct Tools {
    pub(super) recovery: Slot<TdoMachine>,
    scratch: Scratch<TdoMachine>,
    hash: Option<HashCache>,
    file: Option<TdoFileTools>,
}

impl Tools {
    pub(super) fn new(system: &System<Tdo>) -> Self {
        Self {
            recovery: system.slot(),
            scratch: system.state_scratch(),
            hash: None,
            file: None,
        }
    }

    fn file(&mut self, system: &System<Tdo>) -> Result<&mut TdoFileTools, StateError> {
        if self.file.is_none() {
            self.file = Some(system.tdo_file_tools().map_err(file_error)?);
        }
        self.file.as_mut().ok_or(StateError::Invalid)
    }
}

/// Same-instance typed Slot and the session's retained output and input prefix.
pub struct TdoCheckpoint {
    execution: ExecutionIdentity,
    slot: Slot<TdoMachine>,
    pending: VecDeque<TdoMovieEntry>,
    attached: [Port; PBUS_SLOTS],
    capture: Option<Capture>,
    picture: Option<TdoPresentation>,
    digests: Option<FrameDigests>,
    playback: Option<Playback>,
    private: bool,
    portfolio_swi: top_core::tdo::debug::SwiTrace,
}

impl TdoSession {
    /// Canonical machine hash for replay comparisons.
    ///
    /// # Errors
    /// Refuses a provisional or incompatible cut.
    pub fn state_hash(&mut self) -> Result<StateHash, StateError> {
        let hash = self
            .states
            .hash
            .get_or_insert_with(|| self.system.hash_tools().1);
        self.system
            .state_hash(&mut self.states.scratch, hash)
            .map_err(positional_error)
    }

    /// Retain the current machine cut and its output prefix for exact continuation.
    ///
    /// # Errors
    /// Refuses a provisional machine cut.
    pub fn checkpoint(&mut self) -> Result<TdoCheckpoint, StateError> {
        let mut slot = self.system.slot();
        self.system.save(&mut slot).map_err(positional_error)?;
        Ok(TdoCheckpoint {
            execution: self.execution().ok_or(StateError::Incompatible)?.identity,
            slot,
            pending: self.pending.clone(),
            attached: self.attached,
            capture: self.capture_open.then(|| self.capture.clone()),
            picture: self.picture.clone(),
            digests: self.digests,
            playback: self.playback.clone(),
            private: self.private,
            portfolio_swi: self.portfolio_swi.clone(),
        })
    }

    /// Restore a same-instance checkpoint, including any movie replay cursor.
    ///
    /// # Errors
    /// Refuses integrity claims, invalid Slots and Slots from another instance.
    pub fn restore_checkpoint(&mut self, checkpoint: &mut TdoCheckpoint) -> Result<(), StateError> {
        if self.integrity_mode() {
            return Err(StateError::Refused);
        }
        crate::execution::check_identity(self.execution().as_ref(), Some(&checkpoint.execution))?;
        self.system
            .load(&mut checkpoint.slot)
            .map_err(positional_error)?;
        self.restored();
        self.portfolio_swi.clone_from(&checkpoint.portfolio_swi);
        self.forget_rewind();
        self.pending.clone_from(&checkpoint.pending);
        self.attached = checkpoint.attached;
        if let Some(capture) = &checkpoint.capture {
            self.capture.clone_from(capture);
            self.capture_open = true;
        }
        self.picture.clone_from(&checkpoint.picture);
        self.digests = checkpoint.digests;
        self.playback.clone_from(&checkpoint.playback);
        self.private = checkpoint.private;
        Ok(())
    }

    /// Encode a bounded Positional or versioned File state and queued host
    /// operations. An external image at a partial cut leaves the output prefix
    /// with the running session.
    ///
    /// # Errors
    /// Refuses unsupported contexts, active playback or a provisional cut.
    ///
    /// # Panics
    /// Never panics; the output buffer is resized past `from` before slicing.
    pub fn save_bytes(&mut self, context: StateContext) -> Result<Vec<u8>, StateError> {
        let form = form(context)?;
        if self.playback.is_some() {
            return Err(StateError::Refused);
        }
        let mut bytes = Vec::new();
        bytes.extend_from_slice(STATE_MAGIC);
        bytes.extend_from_slice(&[form, u8::from(self.private)]);
        bytes.extend_from_slice(&self.cut().edge.to_be_bytes());
        for port in self.attached {
            bytes.extend_from_slice(&port.id().to_be_bytes());
        }
        let count = u16::try_from(self.pending.len()).map_err(|_| StateError::Invalid)?;
        bytes.extend_from_slice(&count.to_be_bytes());
        for &entry in &self.pending {
            encode_entry(entry, &mut bytes);
        }
        let from = bytes.len();
        if context == StateContext::File {
            let tools = self.states.file(&self.system)?;
            bytes.resize(from + tools.bound, 0);
            let used = self
                .system
                .tdo_save_file(&mut bytes[from..], tools)
                .map_err(file_error)?;
            bytes.truncate(from + used);
        } else {
            bytes.resize(from + self.system.tdo_positional_len(), 0);
            self.system
                .tdo_save_positional(&mut bytes[from..], &mut self.states.scratch)
                .map_err(positional_error)?;
        }
        append_checksum(&mut bytes);
        Ok(bytes)
    }

    /// Restore external state after the session envelope and native codec
    /// validate it. A differing NVRAM image detaches the working timeline.
    ///
    /// # Errors
    /// Refuses claims, incompatible identity or malformed state.
    pub fn load_bytes(&mut self, context: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        self.load_image(context, bytes)?;
        self.forget_rewind();
        Ok(())
    }

    fn load_image(&mut self, context: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        if self.integrity_mode() {
            return Err(StateError::Refused);
        }
        let (header, native) = decode_image(form(context)?, bytes)?;
        if context == StateContext::File {
            if file::image_len(native).map_err(file_error)? != native.len() {
                return Err(StateError::Invalid);
            }
        } else if native.len() != self.system.tdo_positional_len() {
            return Err(StateError::Invalid);
        }

        // The native codec validates its own cut. Keep the live Slot until
        // the independently framed host journal has agreed with that cut.
        self.system
            .save(&mut self.states.recovery)
            .map_err(positional_error)?;
        if context == StateContext::File {
            let tools = self.states.file(&self.system)?;
            self.system
                .tdo_load_file(native, tools)
                .map_err(file_error)?;
        } else {
            self.system
                .tdo_load_positional(native, &mut self.states.scratch)
                .map_err(positional_error)?;
        }
        if self.cut() != header.cut {
            self.system
                .load(&mut self.states.recovery)
                .map_err(positional_error)?;
            return Err(StateError::Invalid);
        }

        self.restored();
        self.pending = header.pending;
        self.attached = header.attached;
        self.private = header.private;
        Ok(())
    }

    fn restored(&mut self) {
        // State images and field rewind restart both captures. A typed
        // checkpoint restores its SWI ring after this common reset.
        self.reset_faults();
        self.debug.moved();
        self.portfolio_swi = top_core::tdo::debug::SwiTrace::default();
        self.nvram.restore(&self.system);
        self.gate.invalidate_cold_boot();
        self.recording = None;
        self.playback = None;
        self.clear_output();
    }

    pub(super) fn save_managed(&mut self) -> Result<StateToken, StateError> {
        if self.slots.len() >= MANAGED_LIMIT {
            return Err(StateError::BufferTooSmall);
        }
        let id = self.next_slot;
        let next = id.checked_add(1).ok_or(StateError::BufferTooSmall)?;
        let slot = self.checkpoint()?;
        self.next_slot = next;
        self.slots.insert(id, slot);
        let mut token = [0; 16];
        token[..8].copy_from_slice(&self.instance.get().to_be_bytes());
        token[8..].copy_from_slice(&id.to_be_bytes());
        Ok(StateToken::Managed(token))
    }

    pub(super) fn load_managed(&mut self, token: [u8; 16]) -> Result<(), StateError> {
        let id = self.token_id(&token)?;
        let mut slot = self.slots.remove(&id).ok_or(StateError::Invalid)?;
        let result = self.restore_checkpoint(&mut slot);
        self.slots.insert(id, slot);
        result
    }

    pub(super) fn release_managed(&mut self, token: [u8; 16]) {
        if let Ok(id) = self.token_id(&token) {
            self.slots.remove(&id);
        }
    }

    fn token_id(&self, mut token: &[u8]) -> Result<u64, StateError> {
        let instance: u64 = take(&mut token)?;
        if instance != self.instance.get() {
            return Err(StateError::Incompatible);
        }
        take(&mut token)
    }

    pub(super) fn forget_rewind(&mut self) {
        if let Some(history) = &mut self.history {
            history.forget();
        }
    }

    /// Configure bounded rewind storage for canonical state and its picture, and
    /// keep the history that fits. Refuses limits that cannot hold one state.
    pub fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        if self.integrity_mode() {
            return false;
        }
        if fields == 0 || self.system.tdo_positional_len() >= bytes {
            self.history = None;
            return false;
        }
        if let Some(history) = &mut self.history {
            history.set_limits(bytes, fields);
        } else {
            self.history = Some(History::new(&self.system, bytes, fields));
        }
        true
    }

    pub fn disable_rewind(&mut self) {
        self.history = None;
    }

    #[must_use]
    pub fn rewind_available(&self) -> usize {
        let history = self.history.as_ref();
        history.map_or(0, |history| history.available(self.cut()))
    }

    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        let history = self.history.as_ref();
        history.map_or((0, 0, false), History::usage)
    }

    /// Capture the current field cut for rewind and offer background compression.
    ///
    /// # Errors
    /// Returns a native state encoding error.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        if self.integrity_mode()
            || !self.slot_ready()
            || self.private
            || self.recording.is_some()
            || self.playback.is_some()
        {
            return Ok(None);
        }
        let cut = self.cut();
        let history = self.history.as_mut();
        let Some(history) = history.filter(|history| !history.ends_at(cut)) else {
            return Ok(None);
        };
        let picture = self.picture.as_ref().map(|picture| picture.image.clone());
        let host = Host {
            attached: self.attached,
            pending: self.pending.clone(),
        };
        let kept = SessionCut::new(host, picture);
        history.capture(&mut self.system, Some(Arc::new(kept)))
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        let history = self.history.as_mut();
        history.is_some_and(|history| history.accept(result))
    }

    /// Restore a retained field and branch the history. The primary save
    /// remains with the confirmed writer if the restored SRAM differs.
    ///
    /// # Errors
    /// Refuses claims, playback and unavailable rewind history.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        if self.integrity_mode() || self.playback.is_some() {
            return Err(StateError::Refused);
        }
        let history = self.history.as_mut().ok_or(StateError::Invalid)?;
        let kept = history.rewind(&mut self.system, fields)?;
        let kept = kept.ok_or(StateError::Invalid)?;
        self.restored();
        self.pending.clone_from(&kept.state.pending);
        self.attached = kept.state.attached;
        self.private = false;
        let picture = kept.picture();
        self.picture = picture.map(|image| TdoPresentation { image, info: None });
        Ok(())
    }
}

fn form(context: StateContext) -> Result<u8, StateError> {
    match context {
        StateContext::File => Ok(1),
        StateContext::SameInstance | StateContext::SameBinary => Ok(0),
        StateContext::Netplay | StateContext::SameInstanceManaged => Err(StateError::Unsupported),
    }
}

struct Header {
    cut: Time,
    attached: [Port; PBUS_SLOTS],
    pending: VecDeque<TdoMovieEntry>,
    private: bool,
}

fn decode_image(form: u8, bytes: &[u8]) -> Result<(Header, &[u8]), StateError> {
    let mut body = checked_body(bytes, STATE_MAGIC)?;
    let [wire_form, flags] = Get::get(&mut body).map_err(positional_error)?;
    if wire_form != form {
        return Err(StateError::Incompatible);
    }
    let cut = Time::tdo(take(&mut body)?);
    if flags > 1 || cut.edge == u64::MAX {
        return Err(StateError::Invalid);
    }
    let mut attached = [Port::None; PBUS_SLOTS];
    for port in &mut attached {
        *port = Port::from_id(take(&mut body)?).ok_or(StateError::Invalid)?;
    }
    let count = usize::from(take::<u16>(&mut body)?);
    if count > QUEUE_LIMIT {
        return Err(StateError::Invalid);
    }
    let (events, native) = body
        .split_at_checked(count * EVENT_LEN)
        .ok_or(StateError::Invalid)?;
    let mut pending = VecDeque::with_capacity(count);
    let mut previous = cut.edge;
    for bytes in events.chunks_exact(EVENT_LEN) {
        let entry = decode_entry(bytes)?;
        if entry.at.edge < previous {
            return Err(StateError::Invalid);
        }
        previous = entry.at.edge;
        pending.push_back(entry);
    }
    Ok((
        Header {
            cut,
            attached,
            pending,
            private: flags != 0,
        },
        native,
    ))
}

pub(super) fn movie_start_cut(bytes: &[u8]) -> Result<Time, StateError> {
    let (header, _) = decode_image(1, bytes)?;
    if !header.pending.is_empty() || header.private {
        return Err(StateError::Invalid);
    }
    Ok(header.cut)
}

fn checksum(bytes: &[u8]) -> u64 {
    let mut hash = Xxh64::new(0);
    hash.put(bytes);
    hash.finish()
}

pub(super) fn append_checksum(bytes: &mut Vec<u8>) {
    bytes.extend_from_slice(&checksum(bytes).to_be_bytes());
}

pub(super) fn checked_body<'a>(bytes: &'a [u8], magic: &[u8]) -> Result<&'a [u8], StateError> {
    let (body, digest) = bytes.split_last_chunk().ok_or(StateError::Invalid)?;
    let payload = body.strip_prefix(magic).ok_or(StateError::Incompatible)?;
    if checksum(body) != u64::from_be_bytes(*digest) {
        return Err(StateError::Invalid);
    }
    Ok(payload)
}
