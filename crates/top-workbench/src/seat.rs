// SPDX-License-Identifier: MPL-2.0
//! The seat contract (ADR-0040 §2.4).
//!
//! `top-runtime` implements it. A seat that a cable can join also has
//! [`LinkEnd`]s and runs to [`TurnBound::Until`].

use alloc::{string::String, vec::Vec};

use top_host_api::{
    AudioSink, EffectSink, EventError, HostEvent, HostEventKind, Ratio, StateError, StopReason,
    VideoOut,
};
use top_time::Time;

use crate::{ConnectorName, SeatManifest};

/// Position of a seat on the bench. It is part of the seat's identity: seats
/// are never renumbered, not even when another one is removed.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SeatIndex(pub u8);

/// What a seat runs. The seat chooses every value; the bench only compares
/// and stores them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SeatIdentity {
    /// Stable name of the machine.
    pub system: String,
    /// Digest of every medium and firmware image.
    pub media: [u8; 32],
    /// Digest of the options that change guest state.
    pub options: [u8; 32],
    /// Digest of the emulation law: behaviour epoch and state schema.
    pub law: [u8; 16],
}

/// The seat's ordinary user-state image. Opaque to the bench.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SeatImage(pub Vec<u8>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TurnBound {
    /// The next field cut.
    Field,
    /// An exclusive target on the seat's own grid, for cabled seats only.
    Until(Time),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TurnOutcome {
    /// At the bound, at a legal cut.
    Reached,
    /// Stopped early at this time after driving a connector.
    Yielded(Time),
    /// A breakpoint, a step or a guest fault report. The next turn with the
    /// same bound continues from here.
    Stopped(StopReason),
    Failed(SeatFault),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SeatFault {
    /// The seat reported a failure of its own.
    Reported(String),
    /// The turn ended at or before the cut where it began.
    NoProgress,
    /// The cut left the seat's grid or the 64-bit horizon.
    BadCut,
    /// The seat broke its contract: an outcome that its bound does not allow,
    /// or values on a connector out of order or outside the turn.
    Contract,
    /// A cable of the seat's component broke its contract.
    Cable,
    /// The seat ran ahead and could not be put back. The bench is broken.
    Lost(StateError),
}

/// Where one seat's picture, sound and effects go.
pub trait SeatSink {
    fn outputs(&mut self) -> SeatOutputs<'_>;
    /// The picture of a completed turn, borrowed from the seat.
    fn video(&mut self, picture: VideoOut<'_>);
    /// What a seat emits from here on is speculative until the next mark or
    /// the end of the bench turn. Nothing speculative (picture, sound,
    /// effects, save requests) may reach the host before that, and what is
    /// taken back leaves no trace. Only a cabled seat under
    /// [`crate::Schedule::Speculative`] is marked.
    fn mark(&mut self);
    /// Drop everything since the mark, which stays. The seat runs that part
    /// again.
    fn take_back(&mut self);
}

/// One connector of a seat, seen from the cable.
///
/// Both queues belong to the seat's run, not to its saved state: a restore or
/// a reset empties them.
pub trait LinkEnd {
    /// A value arrives at `at`, at or after the seat's cut and before the
    /// bound of the next turn. Calls come in order of time over all of the
    /// seat's connectors.
    fn deliver(&mut self, at: Time, value: u64);
    /// Append every change the machine drove since the last call and forget
    /// them. In order of time, at most one per tick: the last value of it.
    fn take_drives(&mut self, out: &mut Vec<(Time, u64)>);
}

/// The two sinks a session needs at the same time.
pub struct SeatOutputs<'a> {
    pub audio: &'a mut dyn AudioSink,
    pub effects: &'a mut dyn EffectSink,
}

/// One machine on the bench.
pub trait Seat {
    /// Exact ticks per second. Constant while the seat is on the bench.
    fn rate(&self) -> Ratio;
    /// The seat's own grid and edge.
    fn cut(&self) -> Time;
    fn identity(&self) -> SeatIdentity;
    /// The seat's row of a movie manifest, as the machine started. The three
    /// digests of [`Self::identity`] are then those of this row. A seat without
    /// one cannot record.
    fn manifest(&self) -> Option<&SeatManifest> {
        None
    }
    /// The state hash at the current cut (ADR-0003 §7). It changes nothing.
    ///
    /// # Errors
    /// Returns an error if the seat has no hash at this cut.
    fn digest(&mut self) -> Result<u64, StateError> {
        Err(StateError::Unsupported)
    }
    /// Accept host events at the current cut (ADR-0002 §3.6). The seat stamps
    /// an event that carries no time.
    ///
    /// # Errors
    /// Returns the first refusal. The seat then accepted none of `events`.
    fn admit(&mut self, events: &[HostEvent]) -> Result<(), EventError>;
    /// Release controls on `port` after a change of route takes that port away
    /// (ADR-0040 H3, ADR-0067 B5). Runs even when the seat is held, and runs
    /// identically during replay.
    ///
    /// The default sends an empty [`HostEventKind::Pad`] on `port`, matching
    /// older seats. A seat with declared keys releases them to an empty key set.
    ///
    /// # Errors
    /// Returns the first refusal from the seat.
    fn release_port(&mut self, port: u8) -> Result<(), EventError> {
        self.admit(&[HostEvent {
            at: None,
            kind: HostEventKind::Pad {
                port: u32::from(port),
                buttons: 0,
            },
        }])
    }
    /// Release console-level keys after a change of route takes host player 1
    /// (or the last route) away from this seat (ADR-0040 H3, ADR-0067 B5).
    /// Runs even when the seat is held, and runs identically during replay.
    ///
    /// # Errors
    /// Returns the first refusal from the seat.
    fn release_console(&mut self) -> Result<(), EventError> {
        Ok(())
    }
    /// Advance to `bound` or to an earlier stop. Under [`TurnBound::Until`] a
    /// seat may yield at the first legal cut after it drove a connector.
    fn turn(&mut self, bound: TurnBound, out: &mut dyn SeatSink) -> TurnOutcome;
    /// Begin a turn to the next field cut without waiting for its end
    /// (§2.12). The seat already has the events of that turn. The next call
    /// the bench makes is [`Self::turn`] with [`TurnBound::Field`], which
    /// returns the outcome of this turn and only then hands `out` what it
    /// emitted: nothing of a begun turn reaches the host earlier.
    ///
    /// A seat that runs on its own thread starts working here. Any other seat
    /// does nothing and runs the turn when it is asked for. Both give the
    /// same result, because the turn depends on the seat alone.
    fn begin(&mut self) {}
    /// # Errors
    /// Returns an error if the seat cannot encode at this cut.
    fn checkpoint(&mut self) -> Result<SeatImage, StateError>;
    /// After an error the seat's state is unspecified and the bench restores
    /// a checkpoint.
    ///
    /// Breakpoints and steps are the debugger's, not the machine's: they are
    /// not in the image and a restore leaves them as they are.
    ///
    /// # Errors
    /// Returns an error for an image this seat cannot load.
    fn restore(&mut self, image: &SeatImage) -> Result<(), StateError>;
    /// The bench took back the run in which the seat reported `stop`, and
    /// nobody heard of it. The seat arms the stop again if reporting it used it
    /// up, so that the run that counts meets it too. Called after the restore,
    /// and only for a cabled seat under [`crate::Schedule::Speculative`].
    fn rearm(&mut self, _stop: &StopReason) {}
    /// One of the seat's connectors. A seat without cables has none.
    fn link_end(&mut self, _: ConnectorName) -> Option<&mut dyn LinkEnd> {
        None
    }
}
