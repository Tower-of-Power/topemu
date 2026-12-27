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
//!
//! Pin 4 of the video controller says whether the tray is closed
//! (`reference`, `top_pippin::video`).

use top_disc::{DiscSet, Lid, LidAction, LidError, MediaFault};
use top_mesh::{CLOCK_HZ, DISCRETE_ID, Direction, Mesh, Register, interrupt};
use top_pippin::dma::{self, Channel};
use top_ppc::Bus;
use top_scsi_cdrom::{Audio, CdDrive, Page, Profile, State, standard};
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

/// The tray in the saved form.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Tray {
    #[id(1)]
    open: bool,
    /// Position in the set of the disc on it.
    #[id(2)]
    disc: Option<u8>,
}

impl Tray {
    /// Whether a console with this many discs can have it.
    pub(crate) fn is_valid(self, discs: usize) -> bool {
        self.disc.is_none_or(|disc| usize::from(disc) < discs)
    }
}

/// Why the tray did not do what the user wants. It is unchanged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrayError {
    /// The program keeps the button from opening it.
    Locked,
    Disc(LidError),
}

/// The controller, and how far it and the drive have run.
#[derive(Clone, Copy, Pod)]
pub(crate) struct DiscScalars {
    #[id(1)]
    mesh: Mesh,
    /// Tick up to which both have run.
    #[id(2)]
    pub(crate) at: u64,
    #[id(3)]
    pub(crate) tray: Tray,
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
    /// Tick of the controller's current output lines, including tray changes.
    pub(crate) at: u64,
    tray: Lid,
    discs: DiscSet,
    /// Tick of the next change that either can make on its own, or an
    /// earlier one. It follows from the state.
    next: u64,
}

impl Disc {
    /// Seat the disc before power-on so the drive keeps its reset sense.
    pub(crate) fn new(discs: DiscSet, initial: Option<Lid>) -> Option<Self> {
        let buffer = MemId {
            path: [4, 2, 1, NUMBER],
            key: 1,
        };
        let tray = match initial {
            Some(lid) => Lid::from_parts(&discs, lid.is_open(), lid.disc())?,
            None => Lid::from_parts(&discs, false, discs.disc(0).map(|_| 0))?,
        };
        let mut disc = Self {
            mesh: Mesh::new(DISCRETE_ID),
            drive: CdDrive::new(&PROFILE, NUMBER, buffer),
            at: 0,
            tray,
            discs,
            next: 0,
        };
        disc.plan();
        Some(disc)
    }

    #[must_use]
    pub const fn controller(&self) -> &Mesh {
        &self.mesh
    }

    #[must_use]
    pub const fn drive(&self) -> &CdDrive {
        &self.drive
    }

    /// The tray and the disc on it.
    #[must_use]
    pub const fn tray(&self) -> Lid {
        self.tray
    }

    /// The discs of the launch.
    #[must_use]
    pub const fn discs(&self) -> &DiscSet {
        &self.discs
    }

    /// Does one thing to the tray or the disc on it (crate note 26).
    pub(crate) fn move_tray(&mut self, action: LidAction) -> Result<(), TrayError> {
        if action == LidAction::Open && !self.tray.is_open() && self.drive.locked() {
            return Err(TrayError::Locked);
        }
        self.apply(action).map_err(TrayError::Disc)?;
        // The controller sees that the drive has ended a read.
        self.mesh.run(0, &mut self.drive);
        self.plan();
        Ok(())
    }

    fn apply(&mut self, action: LidAction) -> Result<(), LidError> {
        let before = self.inside();
        self.tray.apply(&self.discs, action)?;
        if self.inside() != before {
            self.drive.media_changed();
        }
        Ok(())
    }

    /// Position of the disc that the drive can read.
    const fn inside(&self) -> Option<u8> {
        if self.tray.is_open() {
            None
        } else {
            self.tray.disc()
        }
    }

    /// The analogue output of the drive at tick `now`, with no change before
    /// it. A drive that plays comes to that tick; another is silent and stays
    /// where it is.
    ///
    /// # Errors
    /// As [`Self::run`].
    pub(crate) fn sound(&mut self, now: u64) -> Result<[i16; 2], MediaFault> {
        if self.drive.view().audio != Audio::Playing {
            return Ok([0; 2]);
        }
        self.run(now)?;
        Ok(self.drive.output())
    }

    pub(crate) const fn scalars(&self) -> DiscScalars {
        DiscScalars {
            mesh: self.mesh,
            at: self.at,
            tray: Tray {
                open: self.tray.is_open(),
                disc: self.tray.disc(),
            },
        }
    }

    /// Takes a state that both checks above have passed.
    pub(crate) fn load(&mut self, scalars: &DiscScalars, drive: &State) {
        self.mesh = scalars.mesh;
        self.at = scalars.at;
        let Tray { open, disc } = scalars.tray;
        let tray = Lid::from_parts(&self.discs, open, disc);
        debug_assert!(tray.is_some(), "the state was checked");
        self.tray = tray.unwrap_or_default();
        let loaded = self.drive.load_state(*drive);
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
    ///
    /// # Errors
    /// The host could not read the disc. The machine is of no use until a
    /// state is loaded.
    pub(crate) fn run(&mut self, now: u64) -> Result<(), MediaFault> {
        if now < self.at {
            return Ok(());
        }
        // The controller sees the lines of the drive only from `now` on.
        let before = now.saturating_sub(1).max(self.at);
        let clocks = CONTROLLER.between(self.at, before);
        self.mesh.run(clocks, &mut self.drive);
        let disc = self.inside().and_then(|disc| self.discs.disc(disc));
        let read = self.drive.run(DRIVE.between(self.at, now), disc);
        let clocks = CONTROLLER.between(before, now);
        self.mesh.run(clocks, &mut self.drive);
        if self.drive.take_eject() {
            // To open never fails.
            let _ = self.apply(LidAction::Open);
        }
        self.at = now;
        self.plan();
        read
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
    ///
    /// # Errors
    /// As [`Self::run`].
    pub(crate) fn transfer<B: Bus>(
        &mut self,
        now: u64,
        direction: dma::Direction,
        channel: &mut Channel,
        bus: &mut B,
    ) -> Result<bool, MediaFault> {
        // Every change up to `now` has happened, so the request is up to date.
        match (direction, self.mesh.dma_request()) {
            (dma::Direction::ToDevice, Some(Direction::ToController)) => {
                self.run(now)?;
                if let Some(byte) = channel.take(bus) {
                    self.mesh.dma_write(byte, &mut self.drive);
                }
            }
            (dma::Direction::ToMemory, Some(Direction::FromController)) => {
                self.run(now)?;
                if let Some(byte) = self.mesh.dma_read(&mut self.drive) {
                    channel.put(bus, byte);
                }
            }
            _ => return Ok(false),
        }
        self.plan();
        Ok(true)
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

    /// The reset line of the board, at the tick to which both have run. The
    /// tray stays as it is.
    pub(crate) fn reset(&mut self) {
        self.drive.reset();
        self.mesh.reset(&mut self.drive);
        self.plan();
    }
}

#[cfg(test)]
#[path = "disc_tests.rs"]
mod tests;
