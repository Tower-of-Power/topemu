// SPDX-License-Identifier: MPL-2.0
//! Slot, Positional and File states, managed tokens and rewind.
//!
//! The session envelope is a magic, the private-timeline flag, the selected
//! disc, the board's own image and a checksum. The board image carries the host input queue and
//! validates identity and continuations before it commits anything.

use alloc::{sync::Arc, vec::Vec};
use top_core::{
    Slot, System,
    pcfx::{Pcfx, PcfxFileTools, PcfxMachine},
};
use top_host_api::{StateContext, StateError, StateToken};
use top_state::{HashCache, Put, Scratch, StateHash, Xxh64, file};

use super::{PcfxSession, movie::Playback, present::Capture, present::PcfxPresentation};
use crate::{
    FrameDigests, RewindCapture, RewindResult,
    history::History,
    hosted_rewind::SessionCut,
    state::{file_error, positional_error},
};

const MAGIC: &[u8; 8] = b"TOPPCFXS";
const VERSION: u8 = 1;
const MANAGED_LIMIT: usize = 16;
/// Magic, then version, form, private flag and selected disc.
const HEADER: usize = MAGIC.len() + 4;
/// Header and checksum around the board image.
const ENVELOPE: usize = HEADER + size_of::<u64>();

/// Each cut keeps the number of the selected disc.
pub(super) type Timeline = History<PcfxMachine, SessionCut<u8>>;

pub(super) struct Tools {
    scratch: Scratch<PcfxMachine>,
    hash: Option<HashCache>,
    file: Option<PcfxFileTools>,
}

impl Tools {
    pub(super) fn new(system: &System<Pcfx>) -> Self {
        Self {
            scratch: system.state_scratch(),
            hash: None,
            file: None,
        }
    }

    fn file(&mut self, system: &System<Pcfx>) -> Result<&mut PcfxFileTools, StateError> {
        if self.file.is_none() {
            self.file = Some(system.pcfx_file_tools().map_err(file_error)?);
        }
        self.file.as_mut().ok_or(StateError::Invalid)
    }
}

/// Same-instance Slot with the session's retained output prefix.
pub struct PcfxCheckpoint {
    slot: Slot<PcfxMachine>,
    capture: Option<Capture>,
    picture: PcfxPresentation,
    digests: Option<FrameDigests>,
    playback: Option<Playback>,
    private: bool,
    selected: u8,
}

impl PcfxSession {
    /// Canonical machine hash for replay comparisons.
    ///
    /// # Errors
    /// Refuses a provisional cut.
    pub fn state_hash(&mut self) -> Result<StateHash, StateError> {
        let hash = self
            .states
            .hash
            .get_or_insert_with(|| self.system.hash_tools().1);
        self.system
            .state_hash(&mut self.states.scratch, hash)
            .map_err(positional_error)
    }

    /// Retain the current machine cut and its output prefix.
    ///
    /// # Errors
    /// Refuses a provisional machine cut.
    pub fn checkpoint(&mut self) -> Result<PcfxCheckpoint, StateError> {
        let mut slot = self.system.slot();
        self.system.save(&mut slot).map_err(positional_error)?;
        Ok(PcfxCheckpoint {
            slot,
            capture: self.capture_open.then(|| self.capture.clone()),
            picture: self.picture.clone(),
            digests: self.digests,
            playback: self.playback.clone(),
            private: self.private,
            selected: self.selected,
        })
    }

    /// Restore a same-instance checkpoint, including any movie replay cursor.
    ///
    /// # Errors
    /// Refuses integrity claims and Slots from another instance.
    pub fn restore_checkpoint(
        &mut self,
        checkpoint: &mut PcfxCheckpoint,
    ) -> Result<(), StateError> {
        if self.integrity_mode() {
            return Err(StateError::Refused);
        }
        self.system
            .load(&mut checkpoint.slot)
            .map_err(positional_error)?;
        self.after_restore();
        self.forget_rewind();
        if let Some(capture) = &checkpoint.capture {
            self.capture.clone_from(capture);
            self.capture_open = true;
        }
        self.picture.clone_from(&checkpoint.picture);
        self.digests = checkpoint.digests;
        self.playback.clone_from(&checkpoint.playback);
        self.private = checkpoint.private;
        self.selected = checkpoint.selected;
        Ok(())
    }

    /// Length of every Positional state of this session.
    #[must_use]
    pub const fn positional_len(&self) -> usize {
        ENVELOPE + self.system.pcfx_positional_len()
    }

    /// A length, constant for the session, that holds any state
    /// [`Self::save_bytes`] returns. For hosts with a fixed state buffer.
    ///
    /// # Errors
    /// Reports a board that cannot describe its File state.
    pub fn host_state_size(&mut self) -> Result<usize, StateError> {
        let file = self.states.file(&self.system)?.bound;
        Ok(ENVELOPE + file.max(self.system.pcfx_positional_len()))
    }

    /// The state at the start of a padded host buffer, with the context that
    /// decodes it. `None` when the buffer does not start with a whole state.
    #[must_use]
    pub fn host_image<'a>(&self, bytes: &'a [u8]) -> Option<(StateContext, &'a [u8])> {
        if !bytes.starts_with(MAGIC) {
            return None;
        }
        match *bytes.get(MAGIC.len() + 1)? {
            0 => Some((
                StateContext::SameBinary,
                bytes.get(..self.positional_len())?,
            )),
            1 => {
                let len = file::image_len(bytes.get(HEADER..)?).ok()?;
                Some((StateContext::File, bytes.get(..ENVELOPE.checked_add(len)?)?))
            }
            _ => None,
        }
    }

    /// Encode a Positional (`SameInstance`, `SameBinary`) or File state. At a
    /// partial cut the output prefix stays with the running session.
    ///
    /// # Errors
    /// Refuses unsupported contexts, a movie with inputs left to replay (the
    /// envelope holds no replay cursor; checkpoints do) and provisional cuts.
    pub fn save_bytes(&mut self, context: StateContext) -> Result<Vec<u8>, StateError> {
        if self.replaying() {
            return Err(StateError::Refused);
        }
        let mut bytes = Vec::new();
        bytes.extend_from_slice(MAGIC);
        let header = [
            VERSION,
            form(context)?,
            u8::from(self.private),
            self.selected,
        ];
        bytes.extend_from_slice(&header);
        let from = bytes.len();
        if context == StateContext::File {
            let tools = self.states.file(&self.system)?;
            bytes.resize(from + tools.bound, 0);
            let used = self
                .system
                .pcfx_save_file(&mut bytes[from..], tools)
                .map_err(file_error)?;
            bytes.truncate(from + used);
        } else {
            bytes.resize(from + self.system.pcfx_positional_len(), 0);
            self.system
                .pcfx_encode(&mut bytes[from..], &mut self.states.scratch)
                .map_err(positional_error)?;
        }
        let sum = checksum(&bytes);
        bytes.extend_from_slice(&sum.to_le_bytes());
        Ok(bytes)
    }

    /// Restore an external state. A refused image leaves the session unchanged.
    /// Rewind history, recording and playback end with a successful load.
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
        let form = form(context)?;
        let (body, sum) = bytes.split_last_chunk::<8>().ok_or(StateError::Invalid)?;
        let payload = body.strip_prefix(MAGIC).ok_or(StateError::Incompatible)?;
        if checksum(body) != u64::from_le_bytes(*sum) {
            return Err(StateError::Invalid);
        }
        let (&[version, wire, private, selected], native) =
            payload.split_first_chunk().ok_or(StateError::Invalid)?;
        if version != VERSION || wire != form {
            return Err(StateError::Incompatible);
        }
        if private > 1 || usize::from(selected) >= self.discs.len().max(1) {
            return Err(StateError::Invalid);
        }
        if context == StateContext::File {
            if file::image_len(native).map_err(file_error)? != native.len() {
                return Err(StateError::Invalid);
            }
            let tools = self.states.file(&self.system)?;
            let report = self
                .system
                .pcfx_load_file(native, tools)
                .map_err(file_error)?;
            self.gate.record_load_report(report);
            self.backups.restore(&self.system);
        } else {
            if native.len() != self.system.pcfx_positional_len() {
                return Err(StateError::Invalid);
            }
            self.system
                .pcfx_decode(native, &mut self.states.scratch)
                .map_err(positional_error)?;
        }
        self.after_restore();
        self.private = private != 0;
        self.selected = selected;
        Ok(())
    }

    /// Drop everything that described the replaced timeline.
    fn after_restore(&mut self) {
        self.debugger_discontinuity();
        self.backups.rebase(&self.system);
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
        let id = self.token_id(token)?;
        let mut slot = self.slots.remove(&id).ok_or(StateError::Invalid)?;
        let result = self.restore_checkpoint(&mut slot);
        self.slots.insert(id, slot);
        result
    }

    pub(super) fn release_managed(&mut self, token: [u8; 16]) {
        if let Ok(id) = self.token_id(token) {
            self.slots.remove(&id);
        }
    }

    fn token_id(&self, token: [u8; 16]) -> Result<u64, StateError> {
        let value = u128::from_be_bytes(token);
        let instance = u64::try_from(value >> 64).map_err(|_| StateError::Invalid)?;
        if instance != self.instance.get() {
            return Err(StateError::Incompatible);
        }
        u64::try_from(value & u128::from(u64::MAX)).map_err(|_| StateError::Invalid)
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
        if fields == 0 || self.system.pcfx_positional_len() >= bytes {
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
        let picture = self
            .picture
            .info
            .is_some()
            .then(|| self.picture.image.clone());
        let kept = SessionCut::new(self.selected, picture);
        history.capture(&mut self.system, Some(Arc::new(kept)))
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        let history = self.history.as_mut();
        history.is_some_and(|history| history.accept(result))
    }

    /// Restore a retained field and branch the history.
    ///
    /// # Errors
    /// Refuses claims, playback and unavailable history.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        if self.integrity_mode() || self.playback.is_some() {
            return Err(StateError::Refused);
        }
        let history = self.history.as_mut().ok_or(StateError::Invalid)?;
        let kept = history.rewind(&mut self.system, fields)?;
        let kept = kept.ok_or(StateError::Invalid)?;
        self.after_restore();
        self.private = false;
        self.selected = *kept.state;
        if let Some(image) = kept.picture() {
            self.picture = PcfxPresentation { image, info: None };
        }
        Ok(())
    }
}

fn form(context: StateContext) -> Result<u8, StateError> {
    match context {
        StateContext::SameInstance | StateContext::SameBinary => Ok(0),
        StateContext::File => Ok(1),
        StateContext::Netplay | StateContext::SameInstanceManaged => Err(StateError::Unsupported),
    }
}

fn checksum(bytes: &[u8]) -> u64 {
    let mut hash = Xxh64::new(0);
    hash.put(bytes);
    hash.finish()
}
