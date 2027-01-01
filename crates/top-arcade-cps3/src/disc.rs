// SPDX-License-Identifier: MPL-2.0
//! The WD33C93A controller and the CD-ROM drive that installs a game.
//!
//! # Overview
//! The controller is [`top_wd33c93`] at 10 MHz. The drive is a Panasonic
//! CR504-KCM, 4x, with SCSI number 1 \[1]. Neither runs on the grid, so each
//! counts its clock edges from tick zero. An edge belongs to the first tick
//! at or after it.
//!
//! # Register map
//! ```text
//! 05140001  R  auxiliary status   W  register number
//! 05140003  RW the register with that number
//! ```
//! The even bytes are not connected \[1].
//!
//! # Behaviour and quirks
//! 1. Both run only when the program reaches for a register and at the end
//!    of an interval, event by event. At one tick the drive comes before the
//!    controller. Where an interval ends changes nothing.
//! 2. The program polls. The interrupt and DMA pins are not connected
//!    (model, \[1] connects neither).
//! 3. The disc is in the drive from power-on, and the tray does not open: a
//!    request to eject is dropped (model).
//! 4. The reset button reaches the CPU only. The boot ROM resets the
//!    controller with a command (model).
//!
//! # Known unknowns
//! U-5684: the clock of the controller, its reset, interrupt and DMA pins,
//! and the identity text and times of the drive.
//!
//! # References
//! - \[1] `docs/research/cps3/README.md` §4, MAME
//!   ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps3.cpp:190–207,2163,2481–2483.

use crate::GRID_HZ;
use top_disc::{CdMedia, MediaFault};
use top_scsi_cdrom::{CdDrive, Profile, State, standard};
use top_state::{
    MemBlock, MemId, Pod, Put, StateError,
    file::{self, Schema, Visitor},
};
use top_wd33c93::Wd33c93;

/// SCSI number of the drive.
const NUMBER: u8 = 1;

/// The boot ROM does not look at the identity. The text has the maker and
/// the model, without a version, which is not known.
static PROFILE: Profile = standard(b"\x05\x80\x02\x02\x1F\0\0\0MATSHITACD-ROM CR-504       ", 4);

/// A clock with `clocks` edges in `ticks` ticks.
struct Clock {
    ticks: u64,
    clocks: u64,
}

const CONTROLLER: Clock = Clock::new(10_000_000, 35);
const DRIVE: Clock = Clock::new(top_scsi_cdrom::CLOCK_HZ, 15_625);

impl Clock {
    const fn new(hertz: u32, ticks: u64) -> Self {
        let edges = hertz as u64 * ticks;
        assert!(edges % (GRID_HZ as u64) == 0);
        Self {
            ticks,
            clocks: edges / GRID_HZ as u64,
        }
    }

    /// Edges after tick zero, up to and including those of `tick`.
    const fn edges(&self, tick: u64) -> u64 {
        tick / self.ticks * self.clocks + tick % self.ticks * self.clocks / self.ticks
    }

    /// The tick of an edge.
    const fn tick(&self, edge: u64) -> u64 {
        let whole = (edge / self.clocks).saturating_mul(self.ticks);
        whole.saturating_add((edge % self.clocks * self.ticks).div_ceil(self.clocks))
    }

    /// Edges after `from`, up to and including those of `to`.
    fn between(&self, from: u64, to: u64) -> u32 {
        // No device counts this far to an event, and without an event the
        // number does not matter.
        u32::try_from(self.edges(to) - self.edges(from)).unwrap_or(u32::MAX)
    }
}

/// Path and tag of each part of [`DiscScalars`] in a file, after the parts of
/// the board.
const CONTROLLER_CHUNK: ([u8; 4], [u8; 4]) = ([6, 0, 0, 0], *b"AC3S");
const DRIVE_CHUNK: ([u8; 4], [u8; 4]) = ([7, 0, 0, 0], *b"AC3D");
const VERSION: u16 = 1;

/// State of the controller and the drive at the tick of the board.
#[derive(Clone, Copy, Pod)]
pub struct DiscScalars {
    #[id(1)]
    controller: Wd33c93,
    #[id(2)]
    drive: State,
}

impl DiscScalars {
    /// # Errors
    /// Refuses a state that the controller or the drive cannot reach.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.controller.is_valid() && self.drive.is_valid(&PROFILE) {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    pub fn describe_instances<W: Put>(w: &mut W) {
        fn describe<T: Pod>(w: &mut impl Put, (path, tag): ([u8; 4], [u8; 4])) {
            w.put(&path);
            w.put(&tag);
            VERSION.put(w);
            T::describe(w);
        }
        describe::<Wd33c93>(w, CONTROLLER_CHUNK);
        describe::<State>(w, DRIVE_CHUNK);
    }

    pub fn hashes<F: FnMut([u8; 4], [u8; 4], u64)>(&self, mut f: F) {
        let (path, tag) = CONTROLLER_CHUNK;
        f(
            path,
            tag,
            top_state::scalar_hash(path, tag, &self.controller),
        );
        let (path, tag) = DRIVE_CHUNK;
        f(path, tag, top_state::scalar_hash(path, tag, &self.drive));
    }

    /// # Errors
    /// Those of the visitor.
    pub fn visit_file<V: Visitor>(&mut self, v: &mut V) -> Result<(), file::Error> {
        fn schema<T: Pod>(tag: [u8; 4]) -> Schema<T> {
            Schema {
                tag,
                version: VERSION,
                previous: None,
            }
        }
        let (path, tag) = CONTROLLER_CHUNK;
        v.instance(path, &schema(tag), &mut self.controller)?;
        let (path, tag) = DRIVE_CHUNK;
        v.instance(path, &schema(tag), &mut self.drive)
    }
}

#[test]
fn disc_layouts_are_locked() {
    file::assert_locked_layout(CONTROLLER_CHUNK.1, VERSION, file::layout::<Wd33c93>());
    file::assert_locked_layout(DRIVE_CHUNK.1, VERSION, file::layout::<State>());
}

pub(super) struct Disc {
    controller: Wd33c93,
    drive: CdDrive,
    media: CdMedia,
    /// Tick up to which both have run.
    at: u64,
    /// Tick of the next change that either makes on its own, or an earlier
    /// one. It follows from the state.
    next: u64,
    pub(super) fault: Option<MediaFault>,
}

impl Disc {
    pub(super) fn new(media: CdMedia, at: u64) -> Self {
        let memory = MemId {
            path: [7, 0, 0, 0],
            key: 1,
        };
        let mut disc = Self {
            controller: Wd33c93::new(),
            drive: CdDrive::new(&PROFILE, NUMBER, memory),
            media,
            at,
            next: 0,
            fault: None,
        };
        disc.plan();
        disc
    }

    pub(super) const fn scalars(&self) -> DiscScalars {
        DiscScalars {
            controller: self.controller,
            drive: self.drive.state(),
        }
    }

    pub(super) fn load(&mut self, state: &DiscScalars, at: u64) -> Result<(), StateError> {
        state.validate()?;
        self.drive.load_state(state.drive)?;
        self.controller = state.controller;
        self.at = at;
        self.fault = None;
        self.plan();
        Ok(())
    }

    pub(super) const fn buffer(&self) -> &MemBlock {
        self.drive.buffer()
    }

    pub(super) const fn buffer_mut(&mut self) -> &mut MemBlock {
        self.drive.buffer_mut()
    }

    fn plan(&mut self) {
        let next = |clock: &Clock, clocks: Option<u32>| {
            clocks.map_or(u64::MAX, |clocks| {
                clock.tick(clock.edges(self.at) + u64::from(clocks))
            })
        };
        let controller = next(&CONTROLLER, self.controller.clocks_to_event());
        self.next = controller.min(next(&DRIVE, self.drive.clocks_to_event()));
    }

    /// Brings both to tick `now`.
    pub(super) fn run_to(&mut self, now: u64) {
        while self.at < now {
            // Nothing runs after a fault until a state is loaded.
            if self.fault.is_some() {
                self.at = now;
                return;
            }
            self.step(self.next.clamp(self.at + 1, now));
        }
    }

    /// Runs both to tick `now`, later than the last, with no change before it.
    fn step(&mut self, now: u64) {
        // The controller sees the lines of the drive only from `now` on.
        let before = CONTROLLER.between(self.at, now - 1);
        self.controller.run(before, &mut self.drive);
        let clocks = DRIVE.between(self.at, now);
        self.fault = self.drive.run(clocks, Some(&self.media)).err();
        let last = CONTROLLER.between(now - 1, now);
        self.controller.run(last, &mut self.drive);
        self.drive.take_eject();
        self.at = now;
        self.plan();
    }

    /// Reads a port at tick `now`: the register, or else the status.
    pub(super) fn read(&mut self, now: u64, register: bool) -> u8 {
        self.run_to(now);
        if !register {
            return self.controller.auxiliary(&self.drive);
        }
        let value = self.controller.read(&mut self.drive);
        self.plan();
        value
    }

    /// Writes a port at tick `now`: the register, or else its number.
    pub(super) fn write(&mut self, now: u64, register: bool, value: u8) {
        self.run_to(now);
        if register {
            self.controller.write(value, &mut self.drive);
            self.plan();
        } else {
            self.controller.select(value);
        }
    }

    /// Lets the drive alone go on until the disc turns and the head has
    /// arrived, which takes the board too long for a test.
    #[cfg(test)]
    pub(super) fn spin_up(&mut self) {
        let clocks = 2 * top_scsi_cdrom::CLOCK_HZ;
        self.drive.run(clocks, Some(&self.media)).unwrap();
        self.controller.run(0, &mut self.drive);
        self.plan();
    }
}
