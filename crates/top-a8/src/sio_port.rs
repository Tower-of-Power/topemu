// SPDX-License-Identifier: MPL-2.0
//! The computer's SIO connector and the units chained on it (ADR-0039
//! section 4). The port owns topology, line reduction and dispatch; each unit
//! owns its own clocked state and holds no reference to the board.
//!
//! The assembly calls, at every [`SioPort::deadline`] and at every change of
//! a line it drives, in tick order:
//!
//! 1. [`SioPort::transmit`] for the edges the units scheduled at this tick,
//!    before POKEY clocks,
//! 2. [`SioPort::receive`] with its lines after the bus access.
//!
//! Both return the DATA IN level for POKEY. CLOCK IN, PROCEED and INTERRUPT
//! are driven by no unit here and stay high.

use alloc::vec::Vec;
use core::fmt;

use top_sio::bus::{DataDrive, HostLines, data_in};

use crate::{drive::Drive, recorder::Recorder};

/// A physical unit on the SIO connector.
#[expect(
    clippy::large_enum_variant,
    reason = "The connector holds at most five units and stores drives inline to preserve the existing attachment API"
)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SioUnit {
    Drive(Drive),
    Recorder(Recorder),
}

impl SioUnit {
    /// The command address for a drive, or zero as a topology key for
    /// the passive recorder. This key also orders the units.
    #[must_use]
    pub const fn address(&self) -> u8 {
        match self {
            Self::Drive(drive) => 0x30 + drive.unit(),
            Self::Recorder(_) => 0,
        }
    }

    fn deadline(&self) -> Option<u64> {
        match self {
            Self::Drive(drive) => drive.deadline(),
            Self::Recorder(recorder) => recorder.deadline(),
        }
    }

    fn output(&self) -> DataDrive {
        match self {
            Self::Drive(drive) => drive.output(),
            Self::Recorder(recorder) => recorder.output(),
        }
    }

    fn transmit(&mut self, now: u64) {
        match self {
            Self::Drive(drive) => drive.transmit(now),
            Self::Recorder(recorder) => recorder.transmit(now),
        }
    }

    fn receive(&mut self, now: u64, lines: HostLines) {
        match self {
            Self::Drive(drive) => drive.receive(now, lines),
            Self::Recorder(recorder) => recorder.receive(now, lines),
        }
    }
}

/// Why a unit cannot be attached.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AttachError {
    DuplicateDeviceAddress(u8),
    /// A disk drive unit number outside 1 to 4.
    UnsupportedDevice(u8),
}

impl fmt::Display for AttachError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SIO attachment: {self:?}")
    }
}

impl core::error::Error for AttachError {}

/// The connector with its daisy chain, in device address order.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SioPort {
    units: Vec<SioUnit>,
}

impl SioPort {
    /// Adds a unit at power-on. A drive stays attached when its disk is
    /// ejected.
    ///
    /// # Errors
    /// Rejects a second unit with one address and a drive number outside
    /// 1 to 4.
    pub fn attach(&mut self, unit: SioUnit) -> Result<(), AttachError> {
        let address = unit.address();
        match &unit {
            SioUnit::Drive(drive) if !(1..=4).contains(&drive.unit()) => {
                return Err(AttachError::UnsupportedDevice(address));
            }
            SioUnit::Drive(_) | SioUnit::Recorder(_) => {}
        }
        match self.units.binary_search_by_key(&address, SioUnit::address) {
            Ok(_) => Err(AttachError::DuplicateDeviceAddress(address)),
            Err(at) => {
                self.units.insert(at, unit);
                Ok(())
            }
        }
    }

    #[must_use]
    pub fn units(&self) -> &[SioUnit] {
        &self.units
    }

    /// The drive `D<number>:`.
    #[must_use]
    pub fn drive_mut(&mut self, number: u8) -> Option<&mut Drive> {
        self.units.iter_mut().find_map(|unit| match unit {
            SioUnit::Drive(drive) => (drive.unit() == number).then_some(drive),
            SioUnit::Recorder(_) => None,
        })
    }

    /// The passive program recorder, if attached.
    #[must_use]
    pub fn recorder_mut(&mut self) -> Option<&mut Recorder> {
        self.units.iter_mut().find_map(|unit| match unit {
            SioUnit::Recorder(recorder) => Some(recorder),
            SioUnit::Drive(_) => None,
        })
    }

    /// The next tick at which any unit has something to do.
    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        self.units.iter().filter_map(SioUnit::deadline).min()
    }

    /// The DATA IN level, the wired AND of every unit.
    #[must_use]
    pub fn data_in(&self) -> bool {
        data_in(self.units.iter().map(SioUnit::output))
    }

    /// Runs the transmit edges and steps due at `now` and returns DATA IN.
    pub fn transmit(&mut self, now: u64) -> bool {
        for unit in &mut self.units {
            unit.transmit(now);
        }
        self.data_in()
    }

    /// Lets every unit observe the computer's lines at `now` and returns
    /// DATA IN.
    pub fn receive(&mut self, now: u64, lines: HostLines) -> bool {
        for unit in &mut self.units {
            unit.receive(now, lines);
        }
        self.data_in()
    }
}
