// SPDX-License-Identifier: MPL-2.0
//! A telephone line on the Mobile Adapter GB of a pair (U-3870).
//!
//! The owner of the session carries the words of the line, each with its tick.
//! A word enters the machine at the cut that stands at its tick, as a service
//! event, so a movie of the session records it and its replay needs no line.
//!
//! The words under way are not part of the pair snapshot. Loading one empties
//! the line, and [`GbPairSession::load_with_line`] brings both back.

use super::{
    EffectSink, EventError, ExecutionPhase, GbPairExt as _, GbPairSession, Handset, Phone,
    SAMPLE_RATE, StateContext, StateError, Time, Vec,
};
use top_host_api::{AudioSink, PcmBatch};

impl GbPairSession {
    /// Plug a telephone line into the attached adapter. This ends the rewind
    /// history, because the other end of the line cannot go back.
    ///
    /// # Errors
    /// Refuses a pair without an adapter whose phone has service.
    pub fn connect_line(&mut self) -> Result<(), EventError> {
        let phone = self.session_identity().options.mobile.phone;
        if self.system.gb_pair_mobile().is_none() || phone != Phone::Service {
            return Err(EventError::Unsupported);
        }
        self.handset = Some(Handset::default());
        self.disable_rewind();
        Ok(())
    }

    /// Take a word that arrives from the line at the current cut.
    ///
    /// # Errors
    /// Refuses a session without a line.
    pub fn receive_word(&mut self, word: u64) -> Result<(), EventError> {
        let at = self.cut().edge;
        let handset = self.handset.as_mut().ok_or(EventError::Unsupported)?;
        let adapter = self
            .system
            .gb_pair_mobile()
            .ok_or(EventError::Unsupported)?;
        let Some(event) = handset.receive(adapter, word) else {
            return Ok(());
        };
        if self.push_service_event(event.clone()).is_err()
            && let Some(handset) = &mut self.handset
        {
            handset.refused(&event, at);
        }
        Ok(())
    }

    /// Append the words that left before the current cut, with their ticks.
    pub fn take_words(&mut self, out: &mut Vec<(u64, u64)>) {
        let end = self.cut().edge;
        if let Some(handset) = &mut self.handset {
            handset.take(end, out);
        }
    }

    /// Like [`Self::advance_to`], for retained output in pieces. The sound of
    /// each piece goes to `audio` at once.
    ///
    /// # Errors
    /// Rejects invalid targets and refuses to advance an invalid machine.
    pub fn advance_on_line(
        &mut self,
        target: Time,
        audio: &mut dyn AudioSink,
        effects: &mut dyn EffectSink,
    ) -> Result<bool, StateError> {
        let delivered = self.advance_to(target, ExecutionPhase::Retained, effects)?;
        let (first, frames) = if delivered {
            (self.audio.0, &self.audio.1)
        } else {
            let focus = self.focus as usize;
            (self.capture.first[focus], &self.capture.pcm[focus])
        };
        let heard = usize::try_from(self.played.saturating_sub(first)).unwrap_or(usize::MAX);
        if let Some(frames) = frames.get(heard..).filter(|frames| !frames.is_empty()) {
            let first = first.max(self.played);
            self.played = first + frames.len() as u64;
            audio.push(PcmBatch {
                first,
                rate: SAMPLE_RATE,
                frames,
            });
        }
        Ok(delivered)
    }

    /// The pair snapshot and the words under way.
    ///
    /// # Errors
    /// Rejects an unencodable cut and a session without a line.
    pub fn save_with_line(&mut self) -> Result<Vec<u8>, StateError> {
        let line = self.handset.as_ref().ok_or(StateError::Unsupported)?.save();
        let pair = self.save_bytes()?;
        let length = u32::try_from(pair.len()).map_err(|_| StateError::Invalid)?;
        Ok([&length.to_be_bytes()[..], &pair[..], &line[..]].concat())
    }

    /// # Errors
    /// Refuses what [`Self::load_bytes`] refuses, a damaged line, and a
    /// session without a line. A refusal changes nothing.
    pub fn load_with_line(&mut self, ctx: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        if self.handset.is_none() {
            return Err(StateError::Unsupported);
        }
        let (length, rest) = bytes.split_first_chunk().ok_or(StateError::Invalid)?;
        let length = usize::try_from(u32::from_be_bytes(*length)).unwrap_or(usize::MAX);
        let (pair, line) = rest.split_at_checked(length).ok_or(StateError::Invalid)?;
        let handset = Handset::load(line).ok_or(StateError::Invalid)?;
        self.load_bytes(ctx, pair)?;
        self.handset = Some(handset);
        Ok(())
    }
}
