// SPDX-License-Identifier: MPL-2.0
//! Saved states, slots and rewind. A state file is the machine's own, with
//! the label and thumbnail of a slot as session chunks.

use alloc::{vec, vec::Vec};

use sha2::{Digest, Sha256};
use top_core::gamecom::GamecomExt;
use top_host_api::{StateContext, StateError};
use top_state::file::{Directory, SessionChunk};

use super::{GAMECOM_FIELD_TICKS, GamecomSession};
use crate::{
    HostedRewindPicture, RewindCapture, RewindResult,
    state::{encode_slot, file_error, positional_error, thumbnail},
};

/// Directory entries kept for session chunks.
const SESSION_CHUNKS: usize = 8;

impl GamecomSession {
    /// Whether a slot can name a picture at the current cut.
    #[must_use]
    pub const fn slot_ready(&self) -> bool {
        self.cut().edge != 0
    }

    fn file(&self, chunks: &[SessionChunk<'_>]) -> Result<Vec<u8>, StateError> {
        let mut scratch = self.system.state_scratch();
        let (bound, _) = self
            .system
            .gamecom_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut bytes = vec![0; bound];
        let used = self
            .system
            .gamecom_save_file(&mut bytes, &mut scratch, chunks)
            .map_err(file_error)?;
        bytes.truncate(used);
        Ok(bytes)
    }

    /// A state file with the label and the picture of the current cut.
    ///
    /// # Errors
    /// Refuses the power-on cut.
    pub fn save_named_slot(&self, label: &str) -> Result<Vec<u8>, StateError> {
        if !self.slot_ready() {
            return Err(StateError::Invalid);
        }
        let mut scratch = self.system.state_scratch();
        let (bound, _) = self
            .system
            .gamecom_file_requirements(&mut scratch)
            .map_err(file_error)?;
        encode_slot(
            (self.cut().edge - 1) / GAMECOM_FIELD_TICKS,
            Sha256::digest(self.system.gamecom_fingerprint()).into(),
            label,
            &thumbnail(self.video.frame()),
            bound,
            |out, chunks| self.system.gamecom_save_file(out, &mut scratch, chunks),
        )
    }

    pub(super) fn save_bytes(&self, context: StateContext) -> Result<Vec<u8>, StateError> {
        match context {
            StateContext::File => self.file(&[]),
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                let mut bytes = Vec::new();
                self.image(&mut bytes)?;
                Ok(bytes)
            }
            StateContext::SameInstanceManaged => Err(StateError::Unsupported),
        }
    }

    fn image(&self, bytes: &mut Vec<u8>) -> Result<(), StateError> {
        bytes.clear();
        bytes.resize(self.system.gamecom_positional_len(), 0);
        self.system
            .gamecom_encode(bytes, &mut self.system.state_scratch())
            .map_err(positional_error)
    }

    pub(super) fn load_bytes(
        &mut self,
        context: StateContext,
        bytes: &[u8],
    ) -> Result<(), StateError> {
        if self.recording.is_some() || self.playback.is_some() {
            return Err(StateError::Refused);
        }
        self.restore(context, bytes, None)?;
        self.history.clear();
        Ok(())
    }

    /// Replaces the machine's state, or changes nothing on an error.
    pub(super) fn restore(
        &mut self,
        context: StateContext,
        bytes: &[u8],
        picture: Option<&HostedRewindPicture>,
    ) -> Result<(), StateError> {
        let mut scratch = self.system.state_scratch();
        match context {
            StateContext::File => {
                let (_, entries) = self
                    .system
                    .gamecom_file_requirements(&mut scratch)
                    .map_err(file_error)?;
                let mut directory = Directory::new(entries + SESSION_CHUNKS);
                self.system
                    .gamecom_load_file(bytes, &mut scratch, &mut directory)
                    .map_err(file_error)?;
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                self.system
                    .gamecom_decode(bytes, &mut scratch)
                    .map_err(positional_error)?;
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
        }
        let registers = &self.system.machine().board().memory.registers;
        self.audio
            .restore(self.system.cut().edge, registers.sound.output());
        self.video.restore(picture);
        Ok(())
    }

    /// Sets the largest number of bytes and of frames kept for rewind.
    pub fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        self.history.configure(bytes, fields)
    }

    pub fn disable_rewind(&mut self) {
        self.history.disable();
    }

    #[must_use]
    pub fn rewind_available(&self) -> usize {
        self.history.available(self.cut())
    }

    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.history.usage()
    }

    /// Keeps the current cut and gives a job that makes it smaller.
    ///
    /// # Errors
    /// The state could not be written.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        if !self.slot_ready() || self.recording.is_some() || self.playback.is_some() {
            return Ok(None);
        }
        let mut image = self.history.image_buffer();
        self.image(&mut image)?;
        Ok(self
            .history
            .capture_image(self.cut(), image, Some(self.video.store())))
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.history.accept(result)
    }

    /// Goes back to an earlier frame.
    ///
    /// # Errors
    /// The frame is not kept, or a movie owns the time line.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        if self.recording.is_some() || self.playback.is_some() {
            return Err(StateError::Refused);
        }
        let (_, image, picture) = self.history.rewind(self.cut(), fields)?;
        self.restore(StateContext::SameBinary, &image, picture.as_ref())
    }
}
