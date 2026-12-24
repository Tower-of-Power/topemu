// SPDX-License-Identifier: MPL-2.0
//! # ARM7DI: configuration of the `ARMv3` core
//!
//! ## Used in
//!
//! The sound chip of the Sega Dreamcast (AICA), which contains this processor.
//! (official \[2])
//!
//! ## Overview
//!
//! The ARM7DI has the instruction set, the modes, the exceptions and the bus
//! cycles that [`crate::armv3`] describes for the ARM60, and that module
//! implements it. The added debug unit has no part in normal operation and is
//! not modelled. This module holds what the data sheet \[1] fixes for the
//! ARM7DI. (official \[1], confidence high)
//!
//! | Property | Value | Source |
//! |---|---|---|
//! | Byte order | little-endian on the AICA | \[2]: main processor and sound processor share the memory as little-endian data |
//! | `PROG32`, `DATA32` | both 1 | \[1] §3.1.2 recommends it; not documented for the AICA, U-5251 |
//! | Aborted `LDR` and `STR` | write the modified base register | \[1] §3.4.3 |
//! | Undefined instruction | `2S + 1I + 1N` | \[1] §4.14.1 and Table 28 |
//! | Multiply | 2-bit Booth, `1S + mI`, `m` from 1 to 16 | \[1] §4.6.3 |
//!
//! ## Behaviour and quirks
//!
//! 1. Table 30 of \[1] gives `2S + 1N` for a trap and does not name the
//!    undefined instruction. The detailed Table 28 has a fourth, internal
//!    cycle, and §4.14.1 agrees with it. (official \[1], confidence medium;
//!    U-1018 has the same question for the ARM60)
//! 2. On the AICA a register bit holds the processor in reset. Releasing it
//!    starts at address 0 in supervisor mode with both interrupts masked.
//!    \[1] §3.5 calls the saved program counter and status undefined, so
//!    the owner releases the processor with a new
//!    [`Arm60`](crate::armv3::Arm60) of this configuration.
//!
//! ## Known unknowns
//!
//! U-5251 for the straps and the abort input on the AICA, U-5250 for the clock
//! rate and the length of each bus cycle.
//!
//! ## References
//!
//! 1. Advanced RISC Machines Ltd, *ARM7DI Data Sheet*, ARM DDI 0027D, December
//!    1994.
//! 2. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*, developer
//!    documentation, 2 September 1999: §4.2.2 (sound chip, clocks, memory map) and §8.1.1.1 (sound
//!    memory layout).

use top_bus::MasterId;

use crate::armv3::{Arm60Config, Arm60Pins};

/// Configuration of the ARM7DI in the AICA.
#[must_use]
pub const fn aica(master: MasterId) -> Arm60Config {
    Arm60Config {
        pins: Arm60Pins {
            big_endian: false,
            prog32: true,
            data32: true,
            late_abort: true,
        },
        master,
        undef_handshake_i: true,
    }
}
