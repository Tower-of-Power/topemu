// SPDX-License-Identifier: MPL-2.0
//! Time that commands take, in RCP clocks: cost revision 1 of ADR-0059 §4.
//!
//! The documented parts are the fixed waits, one or two clocks for a pixel,
//! one more clock for a line, and 64 bits at a time in copy and fill mode
//! (`doc-verified` \[2] \[5]). The rest is a choice. Waits for main memory
//! are not counted (U-5135).

use crate::command::{CycleType, Opcode};

/// Revision of this table. The machine puts it into its identity.
pub const COST_REVISION: u32 = 1;

/// Cost of reading a command. A primitive or a load adds its lines.
#[must_use]
pub const fn command(opcode: Opcode) -> u32 {
    match opcode.stall_clocks() {
        Some(clocks) => clocks,
        None => opcode.words() as u32,
    }
}

/// Cost of one line of a primitive with `pixels` pixels inside the scissor.
/// `size` is the size code of the frame buffer.
#[must_use]
pub const fn line(cycle: CycleType, size: u8, pixels: u32) -> u32 {
    if pixels == 0 {
        return 1;
    }
    1 + match cycle {
        CycleType::OneCycle => pixels,
        CycleType::TwoCycle => 2 * pixels,
        CycleType::Copy | CycleType::Fill => (pixels << size).div_ceil(16),
    }
}

/// Cost of one row of a texture load that reads `words` words of 64 bits.
#[must_use]
pub const fn load_row(words: u32) -> u32 {
    words + 1
}
