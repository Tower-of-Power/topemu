// SPDX-License-Identifier: MPL-2.0
//! # Mattel Intellivision machine
//!
//! ## Overview
//!
//! The machine joins the CP1610, the STIC, the board memories, the hand
//! controllers, the firmware images and a cartridge. The processor issues
//! one bus phase per machine cycle; the board keeps the shared address
//! latch, lets every device that decodes the address see the access, and
//! advances the frame position by one cycle. Hardware facts are in the
//! headers of `top-cp1610`, `top-stic` and `top-intv`; this crate holds
//! only the wiring.
//!
//! ## Wiring
//!
//! 1. **Read priority.** The STIC answers its own addresses first, then the
//!    console devices, then the cartridge; an address nobody answers reads
//!    the floating bus (`top-intv` note 3).
//! 2. **Writes reach every decoder.** A write is offered to the STIC, the
//!    console device and the cartridge alike, because each decodes the bus
//!    on its own. This is what makes the STIC write aliases at `$4000`,
//!    `$8000` and `$C000` visible to cartridges (`top-stic` address map).
//! 3. **Access windows.** STIC registers accept accesses only in the
//!    register window and the graphics memories only until the end of the
//!    graphics window (`top-stic` note 1, U-4300). Outside them a write is
//!    dropped, a register read returns what the STIC drives (`top-stic`
//!    note 10) and a graphics memory read the floating bus (U-4302).
//! 4. **Requests.** The STIC raises the maskable interrupt at the start of
//!    every frame and drops it in the INTAK cycle of the interrupt entry (ADR-0050 §4). A
//!    granted bus request stops the processor until the STIC ends it; the
//!    board copies the background words out of system RAM when the STIC asks
//!    for them (`top-stic` notes 1 and 4).
//! 5. **Vectors.** The board answers IAB with the reset address after a
//!    reset and with the interrupt address otherwise (`top-intv` note 1).
//!
//! 6. **Cartridges.** A mapped cartridge answers from RAM first and then
//!    from its ROM runs, the later entry first. A write of `$xA5p` to `$xFFF`
//!    selects page `p` of segment `x`; a segment without that page does not
//!    answer. An Intellicart image answers through its own windows
//!    (`top-cart`, module `intv::rom`). A console reset changes neither.
//!
//! ## Not yet wired (explicit, not silent)
//!
//! - Video output (plan ticket E3). [`Board::picture`] holds the displayed
//!   area as colour numbers; the border around it and the palette are not
//!   applied.
//! - Sound: the sixteen sound chip registers are stored and read back, and
//!   the ports read the controllers, but nothing is generated until the
//!   AY-3-8914 variant exists in `top-ay` (plan tickets C1, C2).
//! - The kernel interface (`Composition`, `MachineOwner`, state identity,
//!   reference domain, session extension): plan tickets E1, E2 and E4,
//!   with numbers the guardian assigns at integration (plan D13).
//! - Intellivoice and ECS units (plan tickets H2, H3).
//!
//! ## Provenance
//!
//! Written from the specifications in the three crates named above. No
//! emulator source, vendor source or firmware disassembly was consulted.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod board;
mod cartridge;
mod machine;

#[cfg(test)]
mod tests;

pub use board::{Board, Firmware, FirmwareImage, LEFT, RIGHT};
pub use cartridge::Cartridge;
pub use machine::Machine;
pub use top_intv::{
    controller::{Action, Contacts, Key},
    profile::{BoardProfile, FirmwareRole, LaunchError, Model, VideoStandard},
};
