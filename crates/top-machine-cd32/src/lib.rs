// SPDX-License-Identifier: MPL-2.0
//! Commodore Amiga CD32 machine: the assembly of ADR-0057.
//!
//! # Overview
//!
//! This crate wires the processor to the board of `top_cd32` and runs all chips
//! one colour clock at a time. The chips carry their own specifications; the
//! notes below cover what only the assembly decides.
//!
//! # Register / port map
//!
//! See `top_cd32::map`. The ports as the processor sees them:
//!
//! ```text
//! unit                               port     when the cycle ends
//! Chip RAM                           32 bits  slot of Alice, `top_aga::access`
//! custom registers, identification   16 bits  slot of Alice
//! interface adapters                 16 bits  E clock, `top_cia8520::access`
//! ROMs                               16 bits  after its shortest time
//! Akiko, and addresses without unit  32 bits  after its shortest time
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Order.** `slot::step` is one colour clock, in the order of ADR-0057 §4.
//!    A run stops before the first step at or after its target, so nothing has
//!    happened at or after a cut.
//! 2. **Interface adapters.** Each has eight data lines, CIA-A on the odd bytes
//!    and CIA-B on the even ones, and the pair answers as a port of 16 bits: a
//!    word access is one cycle. The processor puts a single byte on both halves
//!    of the bus, so a byte written to an address of the other half reaches the
//!    register too. A byte read there gives 0 and does not touch the register.
//!    (Single source \[1] `cia.cpp:2652-2925`; official \[2] section 5.2.1 for
//!    the byte on both halves.)
//! 3. A byte written to a custom register is on both halves of the word, for the
//!    same reason.
//! 4. A read of a strobe register triggers it, since the address alone does. A
//!    read of a write-only register gives 0 and writes nothing (`U-4907`).
//! 5. The identification port shifts one bit out for each read, the highest
//!    first, and then zeros. A write starts again. (Single source \[1]
//!    `gayle.cpp:827-846`.)
//! 6. Akiko's converter takes only accesses of a whole long word here; smaller
//!    ones read 0 and write nothing (`U-4911`).
//! 7. Akiko sends its vertical count to CIA-A every 313 lines, on both
//!    standards, and not from the vertical sync. The other rate, 262 lines,
//!    belongs to bit 23 of the control register of the drive, which is not
//!    there yet; it is 0 after reset. (Single source \[1] `custom.cpp`, see the
//!    header of `top_cd32`; `U-4904`.)
//! 8. **Power on.** Chip RAM holds the fill of the kernel, the save memory is
//!    erased, and everything else is in its reset state. The processor reads
//!    its stack pointer and its start address from the Kickstart ROM, which
//!    answers at address 0.
//! 9. **Reset.** The reset button brings every chip to its reset state. Memory,
//!    the position in the E clock and what is in the ports stay. (Choice for the
//!    E clock.)
//! 10. **Lock.** Alice gives slots to DMA while the processor holds the lock of
//!     a read-modify-write instruction, quirk 5 of `top_aga::access`.
//! 11. **Light pen.** The fire pin of port 2 is also the light-pen pin of
//!     Alice, whoever drives it, the shift clock of a pad included. See
//!     `top_aga::light_pen`.
//!
//! # What is not written yet
//!
//! - Picture (tickets L-12, L-15) and sound output (M-8).
//! - Interrupts: Paula has the level, the processor has no input for it yet
//!   (C-18). See [`Machine::interrupt_level`].
//! - The drive and the interrupt of Akiko (K series), the keyboard and the
//!   expansion connector.
//! - Speed: every chip runs in every colour clock.
//!
//! # Known unknowns
//!
//! - `U-4904`: wiring of the CIA pair, with the source of the vertical count.
//!   `U-4907`: reads that no unit answers. `U-4908`: time of the processor's
//!   transfers. `U-4911`: small accesses to the converter. `U-4964`: phase of
//!   the adapters' accesses.
//!
//! # References
//!
//! - \[1] `WinUAE`, at the revision pinned in
//!   `docs/research/cd32/references.md`. Read for the behaviour above, which is
//!   described and implemented in our own words.
//! - \[2] Motorola, *MC68020/MC68EC020 User's Manual*.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

mod bus;
mod machine;
mod run;
mod slot;
mod state;
#[cfg(test)]
mod testing;

pub use machine::{Launch, LaunchError, Machine};
pub use run::{Cd32, Cd32Ext, HostError};
pub use state::{Parameters, Scalars};
pub use top_cd32::pad::Buttons;
pub use top_cd32::port::{Device, Held, direction};
pub use top_cd32::{MACHINE_TAG, Standard, firmware};

/// First behaviour profile of the console (ADR-0057 §3).
pub const BEHAVIOUR_EPOCH: u16 = 1;
/// Revision of the order of a step (ADR-0057 §4).
pub const TIE_REVISION: u16 = 1;
