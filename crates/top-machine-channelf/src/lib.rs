// SPDX-License-Identifier: MPL-2.0
//! # Fairchild Channel F machine
//!
//! ## Overview
//!
//! The machine puts each console profile on the kernel (ADR-0049):
//! the 3850, the two firmware chips, the video and tone circuits, the panel
//! and a cartridge. Hardware facts are in the headers of `top-f8` and
//! `top-channelf`; this crate holds the clock, the cuts, the firmware check
//! and the saved state.
//!
//! ## Notes
//!
//! 1. **Clock.** NTSC uses `Md` at 90 ticks per CPU clock and 2,661,120 per
//!    frame (ADR-0049 §2). PAL uses the existing 16 MHz `Lynx` domain at 8
//!    ticks per CPU clock, 1,024 per line and 319,488 per frame. System II
//!    and both PAL timings are single-source (MAME, U-4080, see `top-channelf`).
//! 2. **Cuts.** A cut is any CPU clock. A run executes the events of every
//!    clock before the target and leaves those of the target itself for the
//!    next run, so a cycle that ends on a cut has had no effect there
//!    (ADR-0049 §5). `top_channelf::board` holds the order of events.
//! 3. **Input.** Buttons and hand controllers are levels. A change at a cut
//!    is in place before the events of that clock. Reset acts at the end of
//!    the machine cycle in progress.
//! 4. **Firmware.** [`Firmware`] holds two images that were recognised by
//!    SHA-1. A console cannot be built without them.
//! 5. **State.** Paths and tags are those of ADR-0049 §3. A state names the
//!    firmware, the cartridge ROM and the cartridge board, and contains none
//!    of the ROMs. A state file holds only the chips the cartridge has.
//! 6. **Picture.** The source `ChannelfCells` delivers all 264 NTSC or 312 PAL lines of a
//!    frame, each with its 128 cells as a [`Colour`] number. The eight
//!    NTSC lines of rows 64 and 65, which have no cells, are blank. No cell changes
//!    during a line, so a line is a snapshot at its start: its span counts
//!    cells, not ticks (`start` 0, `period` 1), because a dot is not a whole
//!    number of ticks (ADR-0049 §2). Which columns and rows a television
//!    shows is the session's business.
//! 7. **Sound.** The level of the tone circuit is integrated over each frame
//!    of a 48 kHz grid that starts at power-on. Full scale is a third of the
//!    mixer's range, the level of one channel of the Intellivision's sound
//!    chip in this project (choice: no source gives a loudness).
//!
//! ## Known unknowns
//!
//! - U-4080 — Physical clocks and second-board tone taps.
//! - U-4082 — Whether a line that ends together with a machine cycle comes before it.
//! - U-4103 — Memory contents at power-on.
//!
//! ## References
//!
//! 1. `docs/adr/0049-channelf-family.md`.
//! 2. `docs/research/channelf/hardware.md`, the hashes of the firmware chips.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod debug;
mod firmware;
mod machine;
mod output;
mod run;
mod state;

pub use firmware::{Chip, Firmware, FirmwareError, KNOWN, KnownImage};
pub use machine::{LaunchError, Machine};
pub use output::{FieldTarget, LINE_CODES, LINES};
pub use run::{ChannelF, ChannelFExt, PowerOnError};
pub use state::{Parameters, Scalars};
pub use top_cart::channelf::{Board as CartridgeBoard, Image, ImageError, load as load_cartridge};
pub use top_channelf::{
    MACHINE_TAG, Model, Timing,
    ports::{Panel, button, switch},
    video::Colour,
};

/// Revision of the machine's timing and behaviour. A change that makes an old
/// state or movie continue differently raises it.
pub const BEHAVIOUR_EPOCH: u16 = 1;
