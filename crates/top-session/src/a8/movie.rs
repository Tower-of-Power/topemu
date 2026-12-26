// SPDX-License-Identifier: MPL-2.0
//! Versioned XEGS guest events and clean-boot playback (ADR-0039 §7).

use alloc::vec::Vec;
use top_core::a8::FieldTarget;
use top_host_api::{HostEvent, HostEventKind, ResetKind, StopReason, Time, wire};

use super::{A8Identity, A8Refusal, A8Session};
use crate::{IntegrityClaim, system::stopped};

const VERSION: u16 = 1;

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub struct A8MoviePosition {
    /// Successive power cycles, starting with the cold launch.
    pub generation: u64,
    pub tick: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct A8GuestEvent {
    pub accepted: A8MoviePosition,
    pub ordinal: usize,
    /// Ordinal of the first event in this atomic admission.
    pub batch: usize,
    /// Version 1 contains one host wire event with an explicit target tick.
    pub wire: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct A8Movie {
    pub version: u16,
    pub identity: A8Identity,
    pub end: A8MoviePosition,
    pub events: Vec<A8GuestEvent>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A8MovieError {
    Refused(A8Refusal),
    Busy,
    DirtyBoot,
    Identity,
    Version,
    Invalid,
}

pub(super) struct Playback {
    movie: A8Movie,
    cursor: usize,
}

impl A8GuestEvent {
    fn decode(&self) -> Result<HostEvent, A8MovieError> {
        let mut bytes = self.wire.as_slice();
        let event = wire::decode_event(&mut bytes).map_err(|_| A8MovieError::Invalid)?;
        if !bytes.is_empty()
            || !event
                .at
                .is_some_and(|at| at.domain == Time::md(0).domain && at.edge >= self.accepted.tick)
        {
            return Err(A8MovieError::Invalid);
        }
        if matches!(
            event.kind,
            HostEventKind::Device { .. } | HostEventKind::Gun { .. } | HostEventKind::Keys { .. }
        ) && event.at != Some(Time::md(self.accepted.tick))
        {
            return Err(A8MovieError::Invalid);
        }
        super::input::check_shape(&event.kind).map_err(|_| A8MovieError::Invalid)?;
        Ok(event)
    }
}

impl A8Movie {
    fn validate(&self) -> Result<(), A8MovieError> {
        if self.version != VERSION {
            return Err(A8MovieError::Version);
        }
        let mut generation = 0;
        let mut previous = A8MoviePosition::default();
        for (ordinal, entry) in self.events.iter().enumerate() {
            if entry.ordinal != ordinal
                || entry.accepted.generation != generation
                || previous > entry.accepted
                || entry.accepted >= self.end
                || (entry.batch != ordinal
                    && (ordinal == 0
                        || self.events[ordinal - 1].batch != entry.batch
                        || previous != entry.accepted))
            {
                return Err(A8MovieError::Invalid);
            }
            let event = entry.decode()?;
            if event.kind == HostEventKind::Reset(ResetKind::PowerOn) {
                if entry.batch != ordinal
                    || event.at != Some(Time::md(entry.accepted.tick))
                    || self
                        .events
                        .get(ordinal + 1)
                        .is_some_and(|next| next.batch == ordinal)
                {
                    return Err(A8MovieError::Invalid);
                }
                generation += 1;
            }
            previous = entry.accepted;
        }
        if self.end.generation != generation {
            return Err(A8MovieError::Invalid);
        }
        Ok(())
    }
}

impl A8Session {
    fn movie_position(&self) -> A8MoviePosition {
        A8MoviePosition {
            generation: self.staging.generation,
            tick: self.cut().edge,
        }
    }

    fn check_movie_entry(&self) -> Result<(), A8MovieError> {
        if self.staging.recording.is_some()
            || self.staging.playback.is_some()
            || self.staging.ahead.is_some()
            || self.active_integrity_claim().is_some()
        {
            return Err(A8MovieError::Busy);
        }
        // The movie format does not carry patches, so neither side may use them.
        if !self.cheats.is_empty() {
            return Err(A8MovieError::Refused(A8Refusal {
                claim: None,
                reason: super::A8RefusalReason::Cheats,
            }));
        }
        self.integrity_gate
            .check_entry(self.cut().edge)
            .map_err(|_| A8MovieError::DirtyBoot)
    }

    /// # Errors
    /// Requires a clean cold boot and an available journal.
    pub fn begin_movie(&mut self) -> Result<(), A8MovieError> {
        self.check_movie_entry()?;
        self.staging.memory.freezes.clear();
        self.staging.recording = Some(A8Movie {
            version: VERSION,
            identity: *self.boot_identity(),
            end: A8MoviePosition::default(),
            events: Vec::new(),
        });
        Ok(())
    }

    /// # Errors
    /// Requires a field boundary after the most recent admission.
    pub fn finish_movie(&mut self) -> Result<Option<A8Movie>, A8MovieError> {
        let end = self.movie_position();
        if self.staging.partial.is_some()
            || self
                .staging
                .recording
                .as_ref()
                .and_then(|movie| movie.events.last())
                .is_some_and(|event| event.accepted >= end)
        {
            return Err(A8MovieError::Invalid);
        }
        Ok(self.staging.recording.take().map(|mut movie| {
            movie.end = end;
            movie
        }))
    }

    /// # Errors
    /// Requires compatible identity, valid events, and a clean cold boot.
    pub fn start_movie(&mut self, movie: A8Movie, verify: bool) -> Result<(), A8MovieError> {
        if verify {
            self.check_claim(IntegrityClaim::Verify)
                .map_err(A8MovieError::Refused)?;
        }
        self.check_movie_entry()?;
        if movie.identity != *self.boot_identity() {
            return Err(A8MovieError::Identity);
        }
        movie.validate()?;
        self.forget_rewind();
        self.staging.memory.freezes.clear();
        self.staging.playback = Some(Playback { movie, cursor: 0 });
        if verify {
            self.integrity_gate.enter(IntegrityClaim::Verify);
        }
        Ok(())
    }

    pub fn stop_movie_playback(&mut self) {
        self.leave_integrity_claim();
        self.staging.playback = None;
    }

    #[must_use]
    pub fn movie_finished(&self) -> bool {
        self.staging.playback.as_ref().is_some_and(|playback| {
            playback.cursor == playback.movie.events.len()
                && self.movie_position() == playback.movie.end
        })
    }

    pub(super) fn record_batch(&mut self, generation: u64, cut: Time, events: &[HostEvent]) {
        if let Some(movie) = &mut self.staging.recording {
            let accepted = A8MoviePosition {
                generation,
                tick: cut.edge,
            };
            let batch = movie.events.len();
            for event in events {
                let mut wire = Vec::new();
                wire::encode_event(event, &mut wire);
                movie.events.push(A8GuestEvent {
                    accepted,
                    ordinal: movie.events.len(),
                    batch,
                    wire,
                });
            }
        }
    }

    /// Reproduce the admissions at their recorded cuts. A power cycle
    /// replaces the current field token, so the caller starts a new interval.
    pub(super) fn replay_before(
        &mut self,
        field: FieldTarget,
        target: Time,
    ) -> Result<bool, StopReason> {
        loop {
            let Some(playback) = &self.staging.playback else {
                return Ok(false);
            };
            let position = self.movie_position();
            if position.generation == playback.movie.end.generation
                && target.edge > playback.movie.end.tick
            {
                return Err(stopped(self.cut(), field.target));
            }
            let Some(entry) = playback.movie.events.get(playback.cursor) else {
                return Ok(false);
            };
            if entry.accepted.generation != position.generation
                || entry.accepted.tick >= target.edge
            {
                return Ok(false);
            }
            let admission = Time::md(entry.accepted.tick);
            let stop = stopped(self.cut(), field.target);
            if admission.edge < position.tick {
                return Err(stop);
            }
            let batch = playback.movie.events[playback.cursor..]
                .iter()
                .take_while(|next| next.batch == entry.batch)
                .map(A8GuestEvent::decode)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| stop)?;
            if admission != self.cut() {
                self.play_to(field, admission)?;
            }
            self.dispatch(&batch, true)
                .map_err(|_| stopped(self.cut(), field.target))?;
            if let Some(playback) = &mut self.staging.playback {
                playback.cursor += batch.len();
            }
            if self.staging.generation != position.generation {
                return Ok(true);
            }
        }
    }
}
