// SPDX-License-Identifier: MPL-2.0
//! Bounded field rewind and isolated video prediction (ADR-0035).

use alloc::vec::Vec;
use core::{mem, num::NonZeroU8};
use top_core::{Slot, jag::JagMachine};
use top_host_api::{
    AudioSink, DebugError, ExecutionPhase, FrameRef, PcmBatch, RunControl, RunOutcome,
    StateContext, StateError,
};

use super::{JagSession, presentation::Video};
use crate::{RewindCapture, RewindResult, state::Buffer};

pub(super) struct Prediction {
    slot: Slot<JagMachine>,
    pub(super) video: Video,
}

struct Discard;
impl AudioSink for Discard {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

impl JagSession {
    /// Set how many future fields may supply the displayed picture.
    ///
    /// # Errors
    /// Depths above two fields are unsupported.
    pub fn set_run_ahead(&mut self, depth: Option<NonZeroU8>) -> Result<(), DebugError> {
        if depth.is_some_and(|depth| depth.get() > 2) {
            return Err(DebugError::Unsupported);
        }
        self.run_ahead = depth;
        if depth.is_none() {
            self.prediction = None;
        }
        Ok(())
    }

    pub(super) fn predict(&mut self, depth: NonZeroU8) -> bool {
        if self.field.is_some()
            || self.debug.active()
            || self.recording.is_some()
            || self.playback.is_some()
        {
            return false;
        }
        let mut prediction = self.prediction.take().unwrap_or_else(|| Prediction {
            slot: self.system.slot(),
            video: Video::default(),
        });
        if self.system.save(&mut prediction.slot).is_err() {
            self.prediction = Some(prediction);
            return false;
        }
        let events = self.events.clone();
        let private = self.private;
        // The retained raster and its open prefix stay on the live timeline.
        prediction.video.copy_prefix_from(&self.video);
        mem::swap(&mut self.video, &mut prediction.video);
        let complete = (0..depth.get()).all(|_| {
            self.advance_field(
                RunControl {
                    video: true,
                    audio: false,
                    audio_never_needed: false,
                    phase: ExecutionPhase::Speculative,
                },
                &mut Discard,
                true,
            ) == RunOutcome::FrameDone
        });
        self.system
            .load(&mut prediction.slot)
            .expect("restore Jaguar prediction from a Slot just captured on this system");
        self.events = events;
        self.private = private;
        self.field = None;
        mem::swap(&mut self.video, &mut prediction.video);
        let rendered = complete && prediction.video.frame().is_some();
        self.prediction = Some(prediction);
        rendered
    }

    /// The field picture at the retained cut, including after rewind.
    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        self.video.frame()
    }

    /// Set the maximum bytes and number of fields kept in rewind history.
    pub fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        self.rewind_enabled = self.history.configure(bytes, fields);
        self.rewind_enabled
    }

    pub fn disable_rewind(&mut self) {
        self.history.disable();
        self.rewind_enabled = false;
    }

    #[must_use]
    pub fn rewind_available(&self) -> usize {
        self.history.available(self.cut())
    }

    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.history.usage()
    }

    /// Capture a completed field, with an optional background compression job.
    ///
    /// # Errors
    /// The current cut could not be encoded.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        if !self.rewind_enabled
            || !self.slot_ready()
            || self.recording.is_some()
            || self.playback.is_some()
        {
            return Ok(None);
        }
        let mut buffer = Buffer(Vec::new());
        self.save_bytes(StateContext::SameBinary, &mut buffer)?;
        Ok(self
            .history
            .capture(self.cut(), &buffer.0, self.video.picture()))
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.history.accept(result)
    }

    /// Restore a prior field and continue with private EEPROM and flash.
    ///
    /// # Errors
    /// The requested history is unavailable, or a movie owns the timeline.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        if self.recording.is_some() || self.playback.is_some() {
            return Err(StateError::Refused);
        }
        let (_, image, picture) = self.history.rewind(self.cut(), fields)?;
        self.load_image(StateContext::SameBinary, &image, true, None)?;
        self.video.restore_picture(picture);
        Ok(())
    }
}
