// SPDX-License-Identifier: MPL-2.0
//! Shared CD and GD-ROM pickup and spindle (ADR-0090).
//!
//! # Used in
//!
//! Available for board composition. No machine binds this part yet.
//!
//! # Overview
//!
//! The board supplies integer ticks and a drive profile. One step reaches
//! at most one mechanical deadline. A sector edge hands the controller a
//! whole normalized frame and its Q, with no controller or bus timing.
//!
//! # Register / port map
//!
//! No registers. The board issues lid, motor, seek and stream operations
//! and consumes [`Event`] at the returned tick.
//!
//! # Behaviour and quirks
//!
//! 1. Project policy \[1]: seek bands use absolute distance from the last
//!    settled position. Spin-up and seek are independently observable.
//!    A zero wait is still an event. Pause retains fractional progress.
//! 2. At 1× a sector lasts 1/75 s (official \[2]). Use a board grid with
//!    integral periods. A GD-ROM density gap has no sector \[3]. Rates
//!    and seek times come from the board, never from a title.
//! 3. Media contract \[4]: audio is already little-endian stereo. Data
//!    includes Mode 2 even when the provider calls it Mode 1. Forward
//!    damaged data and Q as read. Host faults leave the step uncommitted.
//!
//! # Known unknowns
//!
//! U-4540, U-4643, U-4708 and U-5261 track board-specific timing evidence.
//!
//! # References
//!
//! - \[1] `docs/adr/0090-shared-optical-drive-part.md` §§2–6.
//! - \[2] Sega SPI manual, cited in `crates/top-gdrom/src/lib.rs:175–181`.
//! - \[3] `crates/top-disc/src/lead_in.rs:26–30`, `media.rs:263–271`.
//! - \[4] `crates/top-disc/src/media.rs:17–39,300–334`, `mode2.rs:10–13`,
//!   `subchannel.rs:121–131`.
#![no_std]
#![forbid(unsafe_code)]

use top_disc::{
    CdMedia, Density, DiscSet, Frame, Lid, LidAction, LidError, MediaFault, SectorKind,
    mode2::{self, SectorFormat},
    subchannel::SubQ,
};
use top_state::{StateError, file::Schema, pod_enum, pod_struct};

#[cfg(test)]
mod tests;

/// One drive's timing table. Rows are (minimum distance in frames, ticks).
/// Cite the board's source and confidence at the table definition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timing {
    pub spin_up: u64,
    pub seek: &'static [(u32, u64)],
    /// Ticks per sector at 1×.
    pub period: u64,
    /// Multipliers for [`Speed::Area`], in single and high density respectively.
    pub single_density: u8,
    pub high_density: u8,
}

impl Timing {
    fn valid(self) -> bool {
        self.period > 0
            && [2, self.single_density, self.high_density]
                .iter()
                .all(|&rate| self.period.checked_rem(u64::from(rate)) == Some(0))
            && matches!(self.seek.first(), Some((0, _)))
            && self.seek.windows(2).all(|pair| pair[0].0 < pair[1].0)
    }

    fn travel(self, from: u32, to: u32) -> u64 {
        let distance = from.abs_diff(to);
        let end = self.seek.partition_point(|&(start, _)| start <= distance);
        self.seek[end - 1].1
    }

    fn interval(self, media: &CdMedia, position: u32, speed: Speed) -> u64 {
        let rate = match speed {
            Speed::Single => 1,
            Speed::Double => 2,
            Speed::Area => {
                let area = media
                    .layout()
                    .and_then(|layout| layout.density())
                    .and_then(|map| map.area_at(position));
                if area.is_some_and(|area| area.density == Density::High) {
                    self.high_density
                } else {
                    self.single_density
                }
            }
        };
        self.period / u64::from(rate)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Phase {
    #[default]
    Stopped = 0,
    Starting = 1,
    Ready = 2,
    Seeking = 3,
    Reading = 4,
    Paused = 5,
}

pod_enum!(Phase: u8 {
    Stopped = 0, Starting = 1, Ready = 2, Seeking = 3, Reading = 4, Paused = 5,
});

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Speed {
    /// Use for real-time CD-DA playback.
    #[default]
    Single = 0,
    Double = 1,
    Area = 2,
}

pod_enum!(Speed: u8 { Single = 0, Double = 1, Area = 2 });

/// Mechanical continuation. The enclosing machine binds the immutable
/// timing profile and disc set in its identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    pub open: bool,
    pub disc: Option<u8>,
    pub phase: Phase,
    /// Next frame during a stream, otherwise the settled head position.
    pub position: u32,
    pub target: u32,
    pub remaining: u64,
    pub speed: Speed,
}

pod_struct!(State {
    1 => open: bool, 2 => disc: Option<u8>, 3 => phase: Phase,
    4 => position: u32, 5 => target: u32, 6 => remaining: u64, 7 => speed: Speed,
});

/// Proposed chunk for a board to register on first adoption (ADR-0090 §6).
pub const SCHEMA: Schema<State> = Schema {
    tag: *b"ODRV",
    version: 1,
    previous: None,
};

impl Default for State {
    fn default() -> Self {
        Self {
            open: false,
            disc: None,
            phase: Phase::Stopped,
            position: 0,
            target: 0,
            remaining: 0,
            speed: Speed::Single,
        }
    }
}

impl State {
    fn valid(self, timing: Timing, discs: &DiscSet) -> bool {
        if Lid::from_parts(discs, self.open, self.disc).is_none()
            || (self.phase != Phase::Seeking && self.target != self.position)
            || (!matches!(self.phase, Phase::Reading | Phase::Paused)
                && self.speed != Speed::Single)
        {
            return false;
        }
        if self.phase == Phase::Stopped {
            return self.position == 0 && self.remaining == 0;
        }
        let Some(media) = self.disc.and_then(|index| discs.disc(index)) else {
            return false;
        };
        // Home may precede the first recorded area of a high-density disc.
        if self.open || (self.position != 0 && !media.contains_frame(self.position)) {
            return false;
        }
        // A step commits a positive wait on its last tick. Only a
        // zero-duration operation can be pending with no ticks left.
        let pending =
            |duration| self.remaining <= duration && (duration == 0 || self.remaining > 0);
        match self.phase {
            Phase::Stopped => false,
            Phase::Starting => self.position == 0 && pending(timing.spin_up),
            Phase::Ready => self.remaining == 0,
            Phase::Seeking => {
                media.contains_frame(self.target)
                    && pending(timing.travel(self.position, self.target))
            }
            Phase::Reading | Phase::Paused => {
                media.contains_frame(self.position)
                    && (1..=timing.interval(media, self.position, self.speed))
                        .contains(&self.remaining)
            }
        }
    }
}

/// Data classification is advisory. The controller always gets the original bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
    Audio,
    Data(SectorFormat),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    SpunUp,
    Arrived(u32),
    Sector {
        position: u32,
        channel: Channel,
        q: SubQ,
        /// The next address has no frame. The pickup remains here.
        last: bool,
    },
}

/// Return unused time to the scheduler at each edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[must_use]
pub struct Step {
    pub elapsed: u64,
    pub event: Option<Event>,
}

pub struct Drive {
    timing: Timing,
    discs: DiscSet,
    state: State,
}

impl Drive {
    /// Starts closed and empty. Refuses an unordered or incomplete seek
    /// table, zero rates or a grid with fractional sector periods.
    #[must_use]
    pub fn new(timing: Timing, discs: DiscSet) -> Option<Self> {
        timing.valid().then_some(Self {
            timing,
            discs,
            state: State::default(),
        })
    }

    #[must_use]
    pub const fn state(&self) -> State {
        self.state
    }

    /// Check a candidate during [`top_state::Stateful::validate_attachments`]
    /// before the board commits any memory or scalar changes.
    ///
    /// # Errors
    /// Rejects inconsistent scalars, absent attachments and impossible waits.
    pub fn validate(&self, state: State) -> Result<(), StateError> {
        state
            .valid(self.timing, &self.discs)
            .then_some(())
            .ok_or(StateError::InvalidScalar)
    }

    /// # Errors
    /// Leaves the drive unchanged if [`Self::validate`] rejects the state.
    pub fn restore(&mut self, state: State) -> Result<(), StateError> {
        self.validate(state)?;
        self.state = state;
        Ok(())
    }

    /// # Errors
    /// A closed tray or missing disc refuses the exchange without side effects.
    pub fn tray(&mut self, action: LidAction) -> Result<(), LidError> {
        let mut lid = Lid::from_parts(&self.discs, self.state.open, self.state.disc)
            .ok_or(LidError::NoSuchDisc)?;
        lid.apply(&self.discs, action)?;
        self.state.open = lid.is_open();
        self.state.disc = lid.disc();
        if self.state.open {
            self.stop();
        }
        Ok(())
    }

    /// Media under a closed lid, available for board-specific TOC queries.
    #[must_use]
    pub fn media(&self) -> Option<&CdMedia> {
        if self.state.open {
            return None;
        }
        self.discs.disc(self.state.disc?)
    }

    /// Start a seated disc from rest. Refused commands leave state unchanged.
    #[must_use]
    pub fn spin_up(&mut self) -> bool {
        if self.state.phase != Phase::Stopped || self.media().is_none() {
            return false;
        }
        self.state.phase = Phase::Starting;
        self.state.remaining = self.timing.spin_up;
        true
    }

    /// Replace any motion once the spindle is up. A gap is never a target.
    #[must_use]
    pub fn seek(&mut self, target: u32) -> bool {
        if matches!(self.state.phase, Phase::Stopped | Phase::Starting)
            || !self
                .media()
                .is_some_and(|media| media.contains_frame(target))
        {
            return false;
        }
        self.state.phase = Phase::Seeking;
        self.state.speed = Speed::Single;
        self.state.target = target;
        self.state.remaining = self.timing.travel(self.state.position, target);
        true
    }

    /// Start streaming at the settled position.
    #[must_use]
    pub fn read(&mut self, speed: Speed) -> bool {
        let position = self.state.position;
        let Some(media) = self.media() else {
            return false;
        };
        if self.state.phase != Phase::Ready || !media.contains_frame(position) {
            return false;
        }
        self.state.remaining = self.timing.interval(media, position, speed);
        self.state.speed = speed;
        self.state.phase = Phase::Reading;
        true
    }

    pub fn pause(&mut self) {
        if self.state.phase == Phase::Reading {
            self.state.phase = Phase::Paused;
        }
    }

    pub fn resume(&mut self) {
        if self.state.phase == Phase::Paused {
            self.state.phase = Phase::Reading;
        }
    }

    pub fn stop(&mut self) {
        self.state = State {
            open: self.state.open,
            disc: self.state.disc,
            ..State::default()
        };
    }

    pub fn reset(&mut self) {
        self.stop();
    }

    #[must_use]
    pub const fn next_event(&self) -> Option<u64> {
        match self.state.phase {
            Phase::Starting | Phase::Seeking | Phase::Reading => Some(self.state.remaining),
            Phase::Stopped | Phase::Ready | Phase::Paused => None,
        }
    }

    /// Advance up to and including one event, writing `out` only for a
    /// delivered sector. A zero-delay event can consume zero ticks.
    ///
    /// # Errors
    /// A host fault leaves state and output untouched. Retry the same step.
    pub fn step(&mut self, ticks: u64, out: &mut Frame) -> Result<Step, MediaFault> {
        let Some(elapsed) = self.next_event() else {
            return Ok(Step {
                elapsed: ticks,
                event: None,
            });
        };
        if ticks < elapsed {
            self.state.remaining -= ticks;
            return Ok(Step {
                elapsed: ticks,
                event: None,
            });
        }
        let event = match self.state.phase {
            Phase::Starting => Event::SpunUp,
            Phase::Seeking => Event::Arrived(self.state.target),
            Phase::Reading => {
                let event = self.deliver(out)?;
                return Ok(Step {
                    elapsed,
                    event: Some(event),
                });
            }
            Phase::Stopped | Phase::Ready | Phase::Paused => unreachable!(),
        };
        self.state.position = self.state.target;
        self.state.phase = Phase::Ready;
        self.state.remaining = 0;
        Ok(Step {
            elapsed,
            event: Some(event),
        })
    }

    fn deliver(&mut self, out: &mut Frame) -> Result<Event, MediaFault> {
        let media = self.media().expect("a stream has a seated disc");
        let position = self.state.position;
        let mut frame = Frame::default();
        media.read_normalized(position, &mut frame)?;
        let channel = match frame.kind {
            SectorKind::Audio => Channel::Audio,
            SectorKind::Mode1 => Channel::Data(mode2::format(&frame.raw)),
        };
        let q = SubQ::unpack(&frame.subcode);
        let next = position + 1;
        let last = !media.contains_frame(next);
        if last {
            self.state.phase = Phase::Ready;
            self.state.remaining = 0;
            self.state.speed = Speed::Single;
        } else {
            self.state.remaining = self.timing.interval(media, next, self.state.speed);
            self.state.position = next;
            self.state.target = next;
        }
        *out = frame;
        Ok(Event::Sector {
            position,
            channel,
            q,
            last,
        })
    }
}
