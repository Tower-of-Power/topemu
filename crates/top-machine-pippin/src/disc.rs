// SPDX-License-Identifier: MPL-2.0
//! The SCSI controller of the CD-ROM drive and the drive (crate notes 24 to
//! 26).
//!
//! # Wires
//!
//! ```text
//! block 0x18000   a register every 16 bytes   interrupt 0x0D
//! DMA channel 10  general status, active low: 5 done, 6 exception, 7 error
//! ```
//!
//! All of it is `reference` (MAME `43299ee9`, `apple/pippin.cpp` 191-221 and
//! `apple/heathrow.cpp` 109, 1279-1297). The drive has SCSI number 3.

use top_mesh::{CLOCK_HZ, DISCRETE_ID, Direction, Mesh, Register, interrupt};
use top_pippin::dma::{self, Channel};
use top_ppc::Bus;
use top_scsi_cdrom::{CdDrive, Page, Profile, State, standard};
use top_state::{MemId, Pod};
use top_time::PippinTimebase;

use crate::clock::Clock;

/// SCSI number of the drive.
const NUMBER: u8 = 3;

const CONTROLLER: Clock = Clock {
    ticks: PippinTimebase::SCSI_CLOCK.0,
    clocks: PippinTimebase::SCSI_CLOCK.1,
};
const DRIVE: Clock = Clock {
    ticks: 6_875,
    clocks: 12,
};
const _: () = assert!(
    CONTROLLER.ticks * CLOCK_HZ as u64 == CONTROLLER.clocks * PippinTimebase::TICKS_PER_SECOND
        && DRIVE.ticks * top_scsi_cdrom::CLOCK_HZ as u64
            == DRIVE.clocks * PippinTimebase::TICKS_PER_SECOND
);

/// Matsushita CR-504-L, sold by Apple as the drive of the `AppleCD 600i`
/// (U-5056).
static PROFILE: Profile = Profile {
    pages: &[
        // Status at once, each channel on its output at full volume.
        Page {
            code: 0x0E,
            default: &[4, 0, 0, 0, 0, 0, 1, 0xFF, 2, 0xFF, 0, 0, 0, 0],
            changeable: &[6, 0, 0, 0, 0, 0, 3, 0xFF, 3, 0xFF, 0, 0, 0, 0],
        },
        Page {
            code: 0x30,
            default: b"APPLE COMPUTER, INC   ",
            changeable: &[0; 22],
        },
    ],
    no_medium: [2, 0xB0, 0],
    ..standard(b"\x05\x80\x02\x02\x1F\0\0\0MATSHITACD-ROM CR-504-L 4.0i", 4)
};

/// The controller, and how far it and the drive have run.
#[derive(Clone, Copy, Pod)]
pub(crate) struct DiscScalars {
    #[id(1)]
    mesh: Mesh,
    /// Tick up to which both have run.
    #[id(2)]
    pub(crate) at: u64,
}

impl DiscScalars {
    /// Whether the machine can have this state with its clock at tick `now`.
    pub(crate) const fn is_valid(&self, now: u64) -> bool {
        self.mesh.is_valid() && self.at <= now
    }

    /// Whether everything before the cut has happened.
    pub(crate) const fn has_reached(&self, cut: u64) -> bool {
        self.at >= cut
    }
}

/// Whether the drive can be in this state.
pub(crate) const fn drive_is_valid(state: &State) -> bool {
    state.is_valid(&PROFILE)
}

/// The controller and the drive.
pub struct Disc {
    mesh: Mesh,
    pub(crate) drive: CdDrive,
    at: u64,
    /// Tick of the next change that either can make on its own, or an
    /// earlier one. It follows from the state.
    next: u64,
}

impl Disc {
    pub(crate) fn new() -> Self {
        let buffer = MemId {
            path: [4, 2, 1, NUMBER],
            key: 1,
        };
        let mut disc = Self {
            mesh: Mesh::new(DISCRETE_ID),
            drive: CdDrive::new(&PROFILE, NUMBER, buffer),
            at: 0,
            next: 0,
        };
        disc.plan();
        disc
    }

    #[must_use]
    pub const fn controller(&self) -> &Mesh {
        &self.mesh
    }

    #[must_use]
    pub const fn drive(&self) -> &CdDrive {
        &self.drive
    }

    pub(crate) const fn scalars(&self) -> DiscScalars {
        DiscScalars {
            mesh: self.mesh,
            at: self.at,
        }
    }

    /// Takes a state that both checks above have passed.
    pub(crate) fn load(&mut self, scalars: &DiscScalars, drive: State) {
        self.mesh = scalars.mesh;
        self.at = scalars.at;
        let loaded = self.drive.load_state(drive);
        debug_assert!(loaded.is_ok(), "the state was checked");
        self.plan();
    }

    /// The tick of the next change, if it comes by `now`.
    pub(crate) fn due(&self, now: u64) -> Option<u64> {
        (self.next <= now).then_some(self.next)
    }

    fn plan(&mut self) {
        let next = |clock: &Clock, clocks: Option<u32>| {
            clocks.map_or(u64::MAX, |clocks| {
                clock.tick(clock.edges(self.at) + u64::from(clocks))
            })
        };
        let controller = next(&CONTROLLER, self.mesh.clocks_to_event());
        let drive = next(&DRIVE, self.drive.clocks_to_event());
        // An edge of the present tick is due now.
        self.next = controller.min(drive).max(self.at);
    }

    /// Runs both to tick `now`, with no change before it. On one tick the
    /// drive comes before the controller (ADR-0058 §4).
    pub(crate) fn run(&mut self, now: u64) {
        if now < self.at {
            return;
        }
        // The controller sees the lines of the drive only from `now` on.
        let before = now.saturating_sub(1).max(self.at);
        let clocks = CONTROLLER.between(self.at, before);
        self.mesh.run(clocks, &mut self.drive);
        let read = self.drive.run(DRIVE.between(self.at, now), None);
        debug_assert!(read.is_ok(), "there is no disc to fail");
        let clocks = CONTROLLER.between(before, now);
        self.mesh.run(clocks, &mut self.drive);
        // There is no disc to eject.
        self.drive.take_eject();
        self.at = now;
        self.plan();
    }

    /// The register at an offset in the block of the controller.
    fn register(offset: u32) -> Option<Register> {
        (offset < 0x100).then(|| Register::from_select((offset >> 4) as u8))
    }

    /// Reads a register at the tick to which both have run. `None` when
    /// there is none.
    pub(crate) fn read(&mut self, offset: u32) -> Option<u8> {
        let register = Self::register(offset)?;
        let value = self.mesh.read(register, &mut self.drive);
        self.plan();
        Some(value)
    }

    /// Writes a register at the tick to which both have run. Returns `false`
    /// when there is none.
    pub(crate) fn write(&mut self, offset: u32, value: u8) -> bool {
        let Some(register) = Self::register(offset) else {
            return false;
        };
        self.mesh.write(register, value, &mut self.drive);
        self.plan();
        true
    }

    /// Moves a byte between the controller and a channel that waits for the
    /// device, at tick `now`. Returns `false` when the controller asks for
    /// none.
    pub(crate) fn transfer<B: Bus>(
        &mut self,
        now: u64,
        direction: dma::Direction,
        channel: &mut Channel,
        bus: &mut B,
    ) -> bool {
        // Every change up to `now` has happened, so the request is up to date.
        match (direction, self.mesh.dma_request()) {
            (dma::Direction::ToDevice, Some(Direction::ToController)) => {
                self.run(now);
                if let Some(byte) = channel.take(bus) {
                    self.mesh.dma_write(byte, &mut self.drive);
                }
            }
            (dma::Direction::ToMemory, Some(Direction::FromController)) => {
                self.run(now);
                if let Some(byte) = self.mesh.dma_read(&mut self.drive) {
                    channel.put(bus, byte);
                }
            }
            _ => return false,
        }
        self.plan();
        true
    }

    /// Drives the general status bits of the channel.
    pub(crate) fn drive_status(&self, channel: &mut Channel) {
        let pending = self.mesh.pending();
        for (bit, cause) in [
            (5, interrupt::DONE),
            (6, interrupt::EXCEPTION),
            (7, interrupt::ERROR),
        ] {
            channel.drive_status(bit, pending & cause == 0);
        }
    }

    /// The reset line of the board, at the tick to which both have run.
    pub(crate) fn reset(&mut self) {
        self.drive.reset();
        self.mesh.reset(&mut self.drive);
        self.plan();
    }
}

#[cfg(test)]
#[path = "disc_tests.rs"]
mod tests;
