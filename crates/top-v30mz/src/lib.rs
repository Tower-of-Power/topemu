// SPDX-License-Identifier: MPL-2.0
//! NEC V30MZ 16-bit processor core, as integrated in the Bandai ASWAN,
//! SPHINX and SPHINX2 system chips.
//!
//! # Used in
//!
//! Bandai WonderSwan (ASWAN), WonderSwan Color (SPHINX) and SwanCrystal
//! (SPHINX2). What it shares with other 8086-family processors, the `ModRM`
//! forms and the flag arithmetic, is in `top-x86`.
//!
//! # Overview
//!
//! A redesigned NEC V30 core: the 8086 register model, a 20-bit physical
//! address formed as `segment * 16 + offset`, and the documented instruction
//! set of the 80186. The V20 / V30 extensions (the `0x0F` bit-field and
//! packed-decimal string instructions and the 8080 emulation mode) are not
//! present \[1]. Most register instructions take one clock, far fewer than
//! on the V30 \[4]. On the WonderSwan the core runs at 3.072 MHz, a quarter
//! of the 12.288 MHz master clock \[8].
//!
//! NEC names differ from Intel names (`AW BW CW DW`, `IX IY`, `PS`,
//! `DS0 DS1`, `PSW`, and mnemonics such as `CHKIND` for `BOUND`) \[1]\[2].
//! This crate uses the Intel names.
//!
//! # Register / port map
//!
//! ```text
//! General   AX CX DX BX SP BP SI DI   (encoding order; AL CL DL BL AH CH DH BH for bytes)
//! Segment   ES CS SS DS               (encoding order)
//! Pointer   IP
//! Flags     bit 15 MD   no function on this core
//!           bit 11 OF   bit 10 DF   bit 9 IF   bit 8 TF
//!           bit 7  SF   bit 6  ZF   bit 4 AF   bit 2 PF   bit 0 CF
//!           bits 14..12 and 1 read as one, bits 5 and 3 as zero
//! Reset     CS = 0xFFFF, IP = 0, ES = SS = DS = 0, flags = 0xF002
//! Vectors   0 divide error   1 single step   2 NMI   3 breakpoint
//!           4 overflow (INTO)   5 bound (BOUND)   table of far pointers at 0x00000
//! ```
//!
//! `single-source (WSdev)` \[2]\[3]\[5].
//!
//! # Behaviour and quirks
//!
//! 1. **Undefined opcodes do not trap.** Vectors 6 and 7 of the 80186 are
//!    never raised: undefined opcodes and the coprocessor escapes
//!    (`0xD8-0xDF`) run as no-operations \[3]\[6]. `single-source (WSdev)`,
//!    `test-measured` \[6]. Their lengths and the behaviour of `0xF1` are not
//!    documented (U-4361).
//! 2. **`SALC` exists** at `0xD6` \[1]. `single-source (WSdev)`.
//! 3. **Delayed interrupt recognition.** An interrupt is not taken at the
//!    boundary after a move or pop into `SS`, after a prefix, after `STI` or
//!    `POPF` that turns `IF` on, or (single step only) after an instruction
//!    that turns `TF` on \[3]. `single-source (WSdev)`.
//! 4. **`WAIT` always completes.** The poll input is tied on the WonderSwan,
//!    so the instruction takes its ten clocks and continues \[4].
//! 5. **Clock counts.** Totals per instruction are those of \[4], which marks
//!    several as differing from the NEC data sheet. On top of them,
//!    `test-measured` on a WonderSwan Color \[7]: one clock for a word access
//!    at an odd address, two clocks for an effective address that adds two
//!    registers, one clock for a transfer to an odd address, plus the wait
//!    states of the bus being accessed.
//! 6. **Interrupt entry cost is not published** \[4]. The count of `INT n` is
//!    used as a stand-in (U-4360). The position of each bus access inside an
//!    instruction is not documented either; accesses are reported with the
//!    running clock count.
//! 7. **Prefix and repeat cost.** \[4] gives "0 or 1" for prefixes and leaves
//!    the repeat section empty (U-4374). Repeated string instructions run one
//!    element per step so that interrupts are taken between elements.
//! 8. **Per-chip undefined flags.** After an unsigned multiply the zero flag
//!    is clear on ASWAN and set on SPHINX and SPHINX2 \[6]. `test-measured`.
//!    The other results that the manuals leave undefined are not tabulated
//!    yet (U-4372).
//! 9. **80186 rules taken on the strength of \[1]** (`inferred`, each to be
//!    confirmed with \[6]): shift counts modulo 32, `PUSH SP` storing the
//!    decremented value, `AAD` and `AAM` using their operand byte, the divide
//!    error saving the address of the next instruction.
//! 10. **The NMI input** is the low-battery detector of the system chip,
//!     enabled by its port `0xB7` \[3].
//!
//! # Sharing with a later 80386 core
//!
//! Kept separate on purpose (plan decision D2). Candidates for a shared crate
//! once a second 8086-family core exists: the 16-bit `ModRM` effective
//! address decode, the flag arithmetic of `alu`, the string-element frame and
//! the encoding table of `table`. Timing, prefetch and protected mode share
//! nothing.
//!
//! # Known unknowns
//!
//! - U-4360: clock counts missing from the published table (interrupt entry,
//!   `SALC`) and the position of bus accesses.
//! - U-4361: lengths and effects of the undefined opcodes, `0xF1`, and the
//!   undefined encodings of the groups.
//! - U-4372: per-chip values of the flags the manuals leave undefined, and
//!   the accepted quotient range of signed divide.
//! - U-4374: cost of prefixes and of the repeat prefixes per element.
//!
//! # References
//!
//! 1. WSdev wiki, "NEC V30MZ", <https://ws.nesdev.org/wiki/NEC_V30MZ>.
//! 2. WSdev wiki, "NEC V30MZ registers" and "NEC V30MZ flags",
//!    <https://ws.nesdev.org/wiki/NEC_V30MZ_registers>,
//!    <https://ws.nesdev.org/wiki/NEC_V30MZ_flags>.
//! 3. WSdev wiki, "NEC V30MZ interrupts" and "Interrupts",
//!    <https://ws.nesdev.org/wiki/NEC_V30MZ_interrupts>,
//!    <https://ws.nesdev.org/wiki/Interrupts>.
//! 4. WSdev wiki, "NEC V30MZ instruction set",
//!    <https://ws.nesdev.org/wiki/NEC_V30MZ_instruction_set>.
//! 5. WSdev wiki, "Boot ROM" (power-on register state),
//!    <https://ws.nesdev.org/wiki/Boot_ROM>.
//! 6. `WSCpuTest` README, v0.7.6, <https://github.com/FluBBaOfWard/WSCpuTest>.
//! 7. `WSTimingTest` README, v0.4.0, <https://github.com/FluBBaOfWard/WSTimingTest>.
//! 8. WSdev wiki, "Timing", <https://ws.nesdev.org/wiki/Timing>.
//!
//! The project research with the wider context is
//! `docs/research/wswan/README.md`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::match_same_arms,
    clippy::too_many_lines,
    reason = "register and instruction arithmetic uses explicit fixed-width bit patterns, and the opcode map is one match"
)]

mod alu;
mod bus;
mod cpu;
pub mod disasm;
pub mod regs;
pub mod table;

#[cfg(test)]
mod tests;

pub use bus::Bus;
pub use cpu::{
    Chip, Cpu, Event, INTERRUPT_ENTRY_CLOCKS, NMI_VECTOR, PREFIX_CLOCKS, SHIFT_COUNT_MASK, Step,
    UNLISTED_CLOCKS,
};
pub use regs::{Registers, Seg};
pub use table::{FORMS, Form};
