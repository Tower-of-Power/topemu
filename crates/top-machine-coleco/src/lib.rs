// SPDX-License-Identifier: MPL-2.0
//! # `ColecoVision` machine assembly
//!
//! ## Overview
//!
//! Joins the board units of `top-coleco` with the existing chips: the Z80A
//! of `top-z80`, the TMS9928A or TMS9929A of `top-vdp`, the SN76489AN of
//! `top-psg` and, with a Super Game Module fitted, the AY-3-8910 of
//! `top-ay`. The board specification (address map, port map, numbered
//! quirks, references) is the header of `top-coleco/src/lib.rs`.
//!
//! ## State of this crate
//!
//! This is the bus half of the assembly: [`Machine`] owns every unit except
//! the processor and answers the four kinds of bus cycle and the two
//! interrupt lines. The kernel side is **not written yet**: the
//! `Composition`, `MachineOwner` and board traits of `top-core`, the
//! resource table, the state visitor, the audio path and the session
//! extension (plan tickets M1 to M4). The crate is not a workspace member.
//!
//! ## Behaviour and quirks
//!
//! 1. **Order inside one port access.** The video chip is advanced to the
//!    tick of the access before the strobe (`TiVdp::access` does both), and
//!    the sound chips are advanced to the tick before a write reaches them.
//! 2. **Non-maskable interrupt.** The level is the video chip's interrupt
//!    output. The processor's edge detector and acknowledge are the
//!    processor core's business; only a status read releases the line.
//! 3. **Maskable interrupt.** Each connector has a one-shot fired by an
//!    edge of its encoder. This crate fires on the falling edge and holds
//!    the pulse for [`machine::ONE_SHOT_TICKS`]; both are placeholders for
//!    U-4009 and are in one place so that the answer is a one-line change.
//! 4. **Undriven reads.** A read that no device answers returns the last
//!    byte any device or the processor drove (U-4008, U-4003).
//! 5. **Wait states.** None are charged here (U-4001): they need the
//!    processor core's wait entry (KERNEL-GAP 2 of the plan).
//! 6. **Time base.** Ticks of 1/161,079,525 s on `DomainId::Md`, as the
//!    SG-1000 and the Atari XEGS assemblies do on the same rate.
//!
//! ## Known unknowns
//!
//! - U-4001 — wait states.
//! - U-4002 — Super Game Module sound chip clock and mix level.
//! - U-4008 — undriven reads.
//! - U-4009 — encoder interrupt pulse.
//!
//! ## References
//!
//! 0. `docs/research/coleco/README.md` and `docs/research/coleco/plan.md`.
//! 1. The headers of `top-coleco` and of the chip crates named above.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod machine;

pub use machine::{Config, Expansion, Machine};
pub use top_coleco::{
    MACHINE_TAG,
    cart::{BoardKind, Cartridge, CartridgeError, EepromPart},
    controller::{ControllerBay, Direction, Key, PortDevice},
    io::{ControllerMode, ControllerPort},
    profile::{BoardProfile, LaunchError, Model, VideoStandard},
};

/// First `ColecoVision` board behaviour profile. Provisional until the
/// state identity lands (plan ticket M3).
pub const BEHAVIOUR_EPOCH: u16 = 1;
