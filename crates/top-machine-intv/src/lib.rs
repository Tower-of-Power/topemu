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
//!    dropped and a read returns all ones in the chip's 14 bits or the
//!    floating bus (U-4302).
//! 4. **Interrupt.** The maskable request is asserted for the first cycles
//!    of every frame, as long as the STIC holds it (`top-stic` note 1).
//! 5. **Vectors.** The board answers IAB with the reset address after a
//!    reset and with the interrupt address otherwise (`top-intv` note 1).
//!
//! ## Not yet wired (explicit, not silent)
//!
//! - The STIC bus request and the background copy, composition and video
//!   output (plan tickets B3 to B7, E3). `Board::lines` never asserts the
//!   bus request.
//! - Sound: the sixteen sound chip registers are stored and read back, and
//!   the ports read the controllers, but nothing is generated until the
//!   AY-3-8914 variant exists in `top-ay` (plan tickets C1, C2).
//! - Page-switched cartridge segments are ignored (plan ticket D8).
//! - The kernel interface (`Composition`, `MachineOwner`, state identity,
//!   reference domain, session extension): plan tickets E1, E2 and E4,
//!   with numbers the guardian assigns at integration (plan D13).
//! - Intellivoice and ECS units (plan tickets H2, H3).
//!
//! ## Provenance
//!
//! Written from the specifications in the three crates named above. No
//! emulator source, vendor source or firmware disassembly was consulted.
//! Never compiled at the time of writing: the crate is outside the
//! workspace until integration.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod board;
mod cartridge;
mod machine;

pub use board::{Board, Firmware, LEFT, RIGHT};
pub use cartridge::Cartridge;
pub use machine::Machine;
pub use top_intv::{
    controller::{Action, Contacts, Key},
    profile::{BoardProfile, FirmwareRole, LaunchError, Model, VideoStandard},
};
