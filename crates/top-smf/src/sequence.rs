// SPDX-License-Identifier: MPL-2.0
//! All tracks in playing order, with times.

use alloc::vec::Vec;

use crate::{Division, Error, Event, Message, Track};

/// Microseconds per quarter note before the first tempo event.
const DEFAULT_TEMPO: u32 = 500_000;

/// An event with its place in the sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timed<'a> {
    /// Ticks from the start.
    pub tick: u64,
    /// Whole microseconds from the start.
    pub microseconds: u64,
    /// The track the event is from.
    pub track: usize,
    pub message: Message<'a>,
}

/// A track and its next event, if it has one, at its absolute tick.
#[derive(Clone, Debug)]
struct Pending<'a> {
    track: Track<'a>,
    next: Option<(u64, Result<Message<'a>, Error>)>,
}

impl Pending<'_> {
    /// Read the next event, which is `delay` ticks after `tick`.
    fn advance(&mut self, tick: u64) {
        self.next = self.track.next().map(|event| match event {
            Ok(Event { delay, message }) => (tick.saturating_add(u64::from(delay)), Ok(message)),
            Err(error) => (tick, Err(error)),
        });
    }
}

/// Iterator over the events of all tracks in playing order. An error in a track is returned
/// after the last good event of that track, and ends the sequence.
#[derive(Clone, Debug)]
pub struct Sequence<'a> {
    tracks: Vec<Pending<'a>>,
    division: Division,
    tempo: u32,
    tick: u64,
    microseconds: u64,
    /// The part of a microsecond that has passed, over the denominator of [`Self::rate`].
    remainder: u64,
}

impl<'a> Sequence<'a> {
    pub(crate) fn new(division: Division, tracks: impl Iterator<Item = Track<'a>>) -> Self {
        let tracks = tracks
            .map(|track| {
                let mut pending = Pending { track, next: None };
                pending.advance(0);
                pending
            })
            .collect();
        Self {
            tracks,
            division,
            tempo: DEFAULT_TEMPO,
            tick: 0,
            microseconds: 0,
            remainder: 0,
        }
    }

    /// Microseconds per tick, as a fraction. The denominator is never 0 and does not change
    /// during a sequence, so the remainder keeps its meaning over a tempo change.
    fn rate(&self) -> (u64, u64) {
        match self.division {
            Division::QuarterNote(ticks) => (u64::from(self.tempo), u64::from(ticks)),
            // 30 drop frame runs at 30000/1001 frames per second.
            Division::Frames { rate: 29, ticks } => (1_001_000, 30 * u64::from(ticks)),
            Division::Frames { rate, ticks } => (1_000_000, u64::from(rate) * u64::from(ticks)),
        }
    }

    fn move_to(&mut self, tick: u64) {
        let (numerator, denominator) = self.rate();
        // A delay is below 2^28 and a rate below 2^24, so this cannot overflow.
        let passed = (tick - self.tick) * numerator + self.remainder;
        self.microseconds = self.microseconds.saturating_add(passed / denominator);
        self.remainder = passed % denominator;
        self.tick = tick;
    }
}

impl<'a> Iterator for Sequence<'a> {
    type Item = Result<Timed<'a>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        // `min_by_key` returns the first of equal elements: track order at the same tick.
        let (track, (tick, message)) = self
            .tracks
            .iter()
            .enumerate()
            .filter_map(|(track, pending)| Some((track, pending.next?)))
            .min_by_key(|(_, (tick, _))| *tick)?;
        let message = match message {
            Ok(message) => message,
            Err(error) => {
                self.tracks.clear();
                return Some(Err(error));
            }
        };
        self.move_to(tick);
        if let Message::Tempo(tempo) = message {
            self.tempo = tempo;
        }
        self.tracks[track].advance(tick);
        Some(Ok(Timed {
            tick,
            microseconds: self.microseconds,
            track,
            message,
        }))
    }
}
