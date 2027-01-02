// SPDX-License-Identifier: MPL-2.0
//! PlayStation machine: the assembly of ADR-0053.
//!
//! # Overview
//!
//! This crate wires the processor, the geometry engine and the motion
//! decoder to the graphics chip, the sound chip, the CD controller and the
//! board units, and steps them on one clock. The order inside a step is
//! ADR-0053 §4. The chips carry their own specifications, and what every
//! PlayStation design shares is [`top_psx::board`]. The notes below cover what
//! only the console decides.
//!
//! The machine counts system clocks from power on. A tick of
//! [`top_time::PsxTimebase`] is a fraction of one, fine enough that every
//! video clock is a whole number of ticks.
//!
//! # Register / port map
//!
//! See [`top_psx::map`] for the regions. [`top_psx::board`] routes each access.
//!
//! # Behaviour and quirks
//!
//! Notes 1 to 10, 13, 15, 22 and 23 are in [`top_psx::board`].
//!
//! ## Console
//!
//! 11. **CD controller version.** Each main board gets one of the versions
//!     that \[1] lists for it, with the region text of the console. The
//!     document names none for the early PU-8 board, which gets that of the
//!     PU-7 (`choice`). Where it lists several, the choice between them is
//!     ours too (U-4541).
//! 12. **Saved state.** The machine gives control back between instructions,
//!     and every 512 clocks while a transfer stops the processor. A cut of the
//!     kernel can fall anywhere: the state then holds the end of the part that
//!     crosses it, and the next run starts there. No cut can separate two
//!     devices inside a round, because the round has no point where the
//!     machine gives control back. Except for GP0 writes (board note 9), the
//!     words of a transfer move when it begins (U-4587).
//!
//! ## Fields
//!
//! 14. **Fields on the kernel.** Every line of a field comes out, as a blank
//!     border, the shown dots and a blank border. A field begins at the start
//!     of line zero. Without interlace it is progressive. With it, the field
//!     whose field bit is set holds the lower lines.
//!
//! ## Controls, media and models
//!
//! 16. **Reset button** (U-4588). The processor, the chips and the display go
//!     back to their state at power on. The memories keep their contents, and
//!     whatever is plugged in stays with its own state. Emulated time and the
//!     sound output go on. The picture starts a new field at once, and the one
//!     that was cut short does not count. All this happens as the button goes
//!     down. The time it is held is not a reset of its own (`choice`: the real
//!     line stays low until the button is up again).
//! 17. **Memory cards.** The machine holds the contents of each slot. A card
//!     that goes in counts as just plugged in, even if it was there before.
//!     The machine also holds the tag by which the host knows the card, and
//!     takes a state file only with the same cards in the slots (ADR-0070 T3).
//!     The program cannot see the tag.
//! 18. **Reading the disc.** The host fetches a frame up to 65,536 clocks
//!     before the head reads it, at the start of a part of a step. If that
//!     fails, nothing of the part has happened: the run ends at this cut with
//!     the kernel's typed media stop. The fetched frame and the failure are
//!     the host's, not machine state. A state saved at this cut loads where
//!     the disc can be read, and the next run there goes on as if the first
//!     host had read it.
//! 19. **Lid and discs.** The discs of a launch are an ordered set, and the
//!     first is in the drive at power on. The host opens the lid, moves a disc
//!     and closes it, each as an action of its own. The state holds the lid
//!     and the position of the disc in the set.
//!     A session makes these moves from the host events `DiscEjected` and
//!     `DiscIndex`, and those of the cards from `Insert` and `Attach`.
//! 20. **Power switch.** A console that is switched off and on begins at tick
//!     zero with empty memories. What is plugged in stays with its contents,
//!     the lid and the disc stay as they are, and held buttons stay held.
//! 21. **GPU revision.** The console profile selects GPU-0 for PU-7 and
//!     early PU-8, GPU-2 for later boards (GPU reference 7). The profile's
//!     explicit GPU selection also applies on reset and power cycle. Both
//!     the launch identity and the graphics chunk bind that revision so a
//!     state cannot change which chip executes an unfinished command.
//!
//! ## Two parts of the board
//!
//! 24. **Two parts of the board.** [`CommonBoard`] has what every PlayStation
//!     design has. The CD drive, the front panel, the second serial port and
//!     the expansion connectors are the [`Console`], which stands behind
//!     [`Endpoint`]. Another design has its own endpoint, memories included.
//!
//! Debugger events and stops: [`debug`].
//!
//! # What is not written yet
//!
//! - Everything for the parallel port. A digital pad fits in either connector
//!   and a memory card in either slot.
//! - Card files. The host gives and takes the plain contents of a card.
//!
//! # Known unknowns
//!
//! - U-4541: controller versions. U-4587: how far the processor runs during a transfer.
//! - U-4588: what the reset button leaves alone.
//!
//! # References
//!
//! 1. `psx-spx`, "CDROM Drive" (test command),
//!    <https://psx-spx.consoledev.net/cdromdrive/>. Community specification.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    reason = "bus lanes and register fields are explicit fixed-width bit patterns"
)]
#![allow(clippy::doc_markdown, reason = "product and signal names in prose")]

extern crate alloc;

mod console;
pub mod debug;
mod link;
mod machine;
mod output;
mod run;
mod state;

#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod witness_tests;

pub use console::{Board, Console};
pub use link::{LINK_SLICE_CLOCKS, LinkError, LinkedPsx};
pub use machine::{BuildError, Halt, Machine};
pub use run::{PowerOnError, Psx, PsxExt};
pub use state::{OTHER_CARD, Parameters, Scalars};
pub use top_disc::{DiscSet, LidAction, LidError};
pub use top_gte::Gte;
pub use top_psx::{
    Beam, Board as MainBoard, CommonBoard, ConsoleProfile, ConsoleRegion, Endpoint, GpuGeneration,
    SerialPins, SerialTransceiver, VideoStandard,
    card::CARD_LEN,
    card_files, firmware,
    irq::Source as InterruptSource,
    link as serial_link,
    map::{RAM_LEN, RAM_WINDOW, SCRATCHPAD_BASE, SCRATCHPAD_LEN},
    pad::button,
};
pub use top_time::{PsxTimebase, PsxTimingProfile};

/// Machine tag in saved states (ADR-0053 §3).
pub const MACHINE_TAG: [u8; 4] = *b"PSX1";
/// Epoch 4 aligns `GPUSTAT.13`, `GPUSTAT.31`, and 480i `dfe = 0` row skipping
/// with hardware-measured PSX-SPX rules (notes 5–6, GPU note 22).
/// Epoch 5 gives an instruction fetch from Expansion 3 the word of the bus,
/// where it raised a bus fault before.
pub const BEHAVIOUR_EPOCH: u16 = 5;
