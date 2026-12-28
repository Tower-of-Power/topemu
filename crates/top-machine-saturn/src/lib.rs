// SPDX-License-Identifier: MPL-2.0
//! Sega Saturn machine: the assembly of ADR-0056.
//!
//! # Overview
//!
//! This crate wires the two SH7604 processors to the board and the chips and
//! steps them on one clock. [`sound`] does the same for the 68EC000, which the
//! devices run as a part of the sound chip. [`processor`] is the only place
//! where time of a processor and time of the board meet. `devices` has the
//! chips, the memories and their order inside a tick. [`machine`] picks who
//! runs next and arbitrates the bus. [`state`] has the identity, the saved form
//! and the contents of the memories at power on. [`Saturn`] is the composition
//! that the kernel runs, and [`SaturnExt`] is what a host does with it. The
//! chips carry their own specifications, and `top-saturn` has the board's.
//!
//! # Register / port map
//!
//! See `top_saturn::map`.
//!
//! # Behaviour and quirks
//!
//! The headers of [`processor`], [`machine`], [`sound`], [`video`] and [`audio`] have the rules.
//! Both digital pads drive the SMPC pins from power-on. Changing a switch
//! changes the selected pins without waiting for software to write the port
//! again (see `top-smpc` rule 9 and `top_saturn::controller::ControlPad`).
//!
//! # Not here yet
//!
//! - CD commands beyond status and hardware info, discs and cartridges.
//! - The drawing time of a VDP1 command. A table takes the time to read it.
//! - The board level that tells the master from the slave in a bus register of
//!   the SH7604, which that crate does not take as an input.
//!
//! # Known unknowns
//!
//! - U-4800: the exact system clocks.
//! - U-4803: the change of the owner of the bus.
//! - U-4812: the drawing time of the VDP1.
//! - U-4831: the time of SCU transfers.
//! - U-4833: when the SCU drops an accepted request.
//! - U-4844: the waits of the 68EC000 and what its bus does off the map.
//! - U-4847: the 68EC000 interrupt sampling phase and overlapping resets.
//! - U-4850: the time of the SMPC commands.
//! - U-4851: what the processors see while the clock settles after a change.
//! - U-4852: how long the SMPC holds the NMI line low.
//!
//! # References
//!
//! 1. ADR-0056, `docs/adr/0056-saturn-family.md`: time (§2), identity (§3) and
//!    the order inside a step (§4).
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub use top_saturn::MACHINE_TAG;
pub use top_saturn::controller::switch;
pub use top_saturn::map::BACKUP_RAM_BYTES;
pub use top_saturn::profile::{BOOT_ROMS, BootRom, FirmwareError, FirmwareGroup, Model, Profile};
pub use top_smpc::Area;
pub use top_smpc::rtc::{Battery, Start};

/// Epoch 17 keeps the VDP2 line colour table address and inserts its colour.
pub const BEHAVIOUR_EPOCH: u16 = 17;

mod audio;

mod devices;
pub mod inspect;
pub mod machine;
pub mod processor;
mod run;
pub mod sound;
pub mod state;
mod video;

pub use run::{Launch, PowerOnError, Saturn, SaturnExt};
pub use video::Video;

#[cfg(test)]
mod inspect_tests;
#[cfg(test)]
mod machine_tests;
#[cfg(test)]
mod processor_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod sound_tests;
