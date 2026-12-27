// SPDX-License-Identifier: MPL-2.0
//! Gakken Compact Vision TV Boy — MC6801U4 / HD6801V0P and MC6847P.
//!
//! # Used in
//!
//! Japanese NTSC console with a retail-size cartridge. Each cartridge
//! supplies both the processor and its 4 KiB internal program \[1].
//!
//! # Overview
//!
//! The single Exact schedule uses the 26,460,000,000 Hz kernel grid.
//! At 315/88 MHz one oscillator period takes 7,392 ticks, two VDG dots.
//! Four oscillator periods form one E cycle. The board owns the relative
//! phases, the mono integral and all device transitions. This assembly
//! publishes the same cuts with or without a picture sink \[2]\[3].
//!
//! # Register / port map
//!
//! ```text
//! 0000..001F  MCU ports, timer, SCI and RAM control
//! 0040..007F  U4 RAM only          0080..00FF  both parts
//! 1000..17FF  shared 6116          2000 W      VDG mode and colour
//! F000..FFFF  cartridge program    FFFE..FFFF  reset vector
//! P1  7 HS, 6 wave, 5 gate, 1 stick select, 0 action select
//! P2  4..1 right/left/down/up or open/Pause/Start-B/A
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Run [start, end) at any live tick. Changes admitted at a cut precede
//!    that tick's sync, display fetch and CPU sample. The VDG sees the old
//!    byte on a tied store. Falling FS starts a 15 µs IRQ1 pulse \[2]\[3].
//!    Wiring is single-source. Coincident fetch priority is provisional.
//! 2. A warm reset releases the MCU outputs and cancels its pending bus
//!    cycle. Both RAMs, raster, contacts and open sample survive. A power
//!    cycle starts again at tick zero (provisional, Q2 and Q8) \[3].
//! 3. Preserve all 456 × 262 dot positions. Native colour numbers 1..11
//!    include active black. Blanking has its own flag. The default visible
//!    area is dots 36..408 of lines 0..243, including the borders around
//!    the 256 × 192 image (single-source, Q5 and Q6) \[1]\[4].
//! 4. A 48 kHz sample belongs to the tick at its right edge. Map the
//!    board's Q24 mean to 0..32767 on both channels. The positive gain
//!    convention is a project choice, pending measurements (Q9) \[5].
//! 5. Bind the program, fitted part, VDG mask and decoded glyph rows at
//!    power-on. Files contain neither immutable image. The owning session
//!    delivers later input changes at their cuts \[1]\[2].
//!
//! # Known unknowns
//!
//! No ledger range has been allocated. Q1–Q9 in \[1] cover the inherited
//! board assumptions, including the character mask and its packing (Q4),
//! oscillator phase (Q6), RAM contention (Q7) and analogue gain (Q9).
//!
//! # References
//!
//! 1. Gakken hardware survey, `docs/research/tvboy/README.md:205–272,298–315,344–402,450–467`.
//! 2. Ordering and cut contract, `docs/research/tvboy/plan.md:27–43,79–98,155–158`.
//! 3. Board specification and implementation, `crates/top-tvboy/src/lib.rs:5–87`
//!    and `crates/top-tvboy/src/board.rs:150–177,249–316`.
//! 4. MC6847 timing, `crates/top-mc6847/src/timing.rs:22–138` and
//!    `crates/top-mc6847/src/colour.rs:10–37`.
//! 5. P15/P16 model, `crates/top-tvboy/src/sound.rs:2–11,72–115`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

#[cfg(test)]
extern crate alloc;

mod output;
mod run;
mod state;
#[cfg(test)]
mod tests;

pub use output::FieldTarget;
pub use run::{TvBoy, TvBoyExt};
pub use state::{Firmware, MASK_LEN, Parameters};
pub use top_m6801 as cpu;
pub use top_mc6847 as video;
pub use top_tvboy::{
    Board, Button, CLOCK_TICKS, Cartridge, CharacterRows, DECAY_TICKS, DOT_TICKS, E_TICKS,
    FIELD_TICKS, IRQ_TICKS, Inputs, LINE_TICKS, MediaError, SAMPLE_TICKS, Scalars,
    TICKS_PER_SECOND, VRAM_LEN, Variant,
};

pub const MACHINE_TAG: [u8; 4] = *b"TVBY";
pub const BEHAVIOUR_EPOCH: u16 = 1;

/// A powered board and its immutable launch identity.
pub struct Machine {
    board: Board,
    params: Parameters,
}

impl Machine {
    #[must_use]
    pub const fn board(&self) -> &Board {
        &self.board
    }
}
