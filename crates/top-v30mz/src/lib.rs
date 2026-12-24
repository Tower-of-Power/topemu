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
//!    `test-measured` \[6]. `0x0F` and `0x63-0x67` are one byte long and the
//!    escapes two, whatever the second byte says \[6]\[9]. `test-measured`.
//!    `0xF1` runs as one more of them, `single-source (Mesen2)` \[9].
//!    Undefined encodings of the groups have effects of their own, listed in
//!    U-4361, `test-measured` \[6]\[7] but for the far forms of `0xFF`.
//! 2. **`SALC` exists** at `0xD6` and takes 8 clocks \[1]\[6].
//!    `test-measured`.
//! 3. **Delayed interrupt recognition.** An interrupt is not taken at the
//!    boundary after a move or pop into `SS`, after a prefix, after `STI` or
//!    `POPF` that turns `IF` on, or (single step only) after an instruction
//!    that turns `TF` on \[3]. `single-source (WSdev)`. `IRET` counts as
//!    `POPF` \[9]. The single-step interrupt follows an instruction that ends
//!    with `TF` set, so not one that clears it. `single-source (Mesen2)` \[9].
//! 4. **`WAIT` always completes.** The poll input is tied on the WonderSwan,
//!    so the instruction takes its ten clocks and continues \[4]\[9].
//!    `consensus`.
//! 5. **Clock counts.** Totals per instruction are those of \[4], which marks
//!    several as differing from the NEC data sheet. `single-source (WSdev)`.
//!    On top of them,
//!    `test-measured` on a WonderSwan Color \[7]: one clock for a word access
//!    at an odd address, two clocks for an effective address that adds two
//!    registers (one for `LEA`, `LES`, `LDS` and `POP`), one clock for an
//!    effective address of one register that the instruction before named as
//!    its result (not for `LEA`), plus the wait states of the bus being accessed. The clocks an
//!    instruction waits for its bytes come from the queue (quirk 13). The same measurement corrects five rows of \[4]: `HLT` 12,
//!    `POPA` 9, `LEAVE` 3, `BOUND` 14 and the near `JMP` through memory 6,
//!    which are also the counts of \[9]. The five calls take one clock less
//!    than in \[4], again as in \[9]: the programs of \[7] lose it at the target
//!    (U-4360).
//! 6. **Interrupt entry takes 36 clocks**, and the counts \[4] lists for
//!    `INT`, `INTO` and `BOUND` leave 32 of them out \[7]\[9].
//!    `test-measured` for the exceptions, the single step and the software
//!    interrupts (U-4360). The position of each bus access inside an
//!    instruction is not documented. Accesses come where \[9] has them, most
//!    often after the internal clocks. `single-source (Mesen2)`.
//! 7. **Repeated string instructions** run one element per step so that
//!    interrupts are taken between elements. The prefix costs five clocks
//!    before the first element, also for a count of zero, and an element
//!    costs 7 (`MOVS`), 6 (`STOS`, `LODS`, `INS`, `OUTS`), 9 (`SCAS`) or 10
//!    (`CMPS`), more than the same instruction alone \[7]\[9].
//!    `test-measured` (U-4374).
//! 8. **Undefined flags.** After an unsigned multiply the zero flag is clear
//!    on ASWAN and set on SPHINX and SPHINX2 \[6]. The other instructions
//!    behave the same on every chip \[6]\[9]: see `alu` for the shifts and
//!    `cpu` for multiply, divide and the adjustments. `test-measured`
//!    (U-4372).
//! 9. **80186 rules** \[1], as \[9] has them too (`consensus`): shift counts
//!    modulo 32, `PUSH SP` storing the decremented value, `AAD` and `AAM`
//!    using their operand byte, the divide error saving the address of the
//!    next instruction.
//! 10. **The NMI input** is the low-battery detector of the system chip,
//!     enabled by its port `0xB7` \[3]. `single-source (WSdev)`.
//! 11. **Halt.** `HLT` ends with any pending request. With `IF` clear the
//!     processor goes on with the next instruction instead of taking the
//!     interrupt \[9]. `single-source (Mesen2)`.
//! 12. **Signed divide** refuses the most negative quotient, and the most
//!     negative dividend over zero raises no error: it leaves `AL = 0x81`,
//!     `AH = 0`, or `AX = 0x8001`, `DX = 0` \[6]\[9]. `test-measured`
//!     (U-4372).
//! 13. **Prefetch queue.** Sixteen bytes that fill in the clocks the
//!     instruction leaves the bus free. Behind a transfer nothing comes for two
//!     clocks, so a run of short instructions there waits one clock, and one
//!     more from an odd address. Code changed just ahead of `IP` runs as it
//!     was. The rules and their sources are in `queue`; the one for transfers
//!     is fitted to the measurements of \[7] (U-4360).
//!
//! # Checks
//!
//! The `v30mz_v20` test of `top-vectors` runs the instructions shared with the
//! V20 against vectors captured from one. The `cpu_programs` test of
//! `top-machine-wswan` runs the programs of \[6] and \[7].
//!
//! # Sharing with a later 80386 core
//!
//! The 16-bit `ModRM` forms and the flag arithmetic are in `top-x86`. Timing,
//! prefetch and protected mode share nothing (plan decision D2).
//!
//! # Known unknowns
//!
//! What the measurements of \[6] and \[7] leave open follows the reference
//! emulator \[9].
//!
//! - U-4360: clock counts missing from the published table, the rows where
//!   \[9] differs from it, and the position of bus accesses.
//! - U-4361: undefined opcodes and undefined encodings of the groups.
//! - U-4372: flags the manuals leave undefined, and signed divide.
//! - U-4374: cost of prefixes and of the repeat prefixes per element.
//! - U-4377: what the long encoding of `PUSH SP` stores.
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
//! 6. `WSCpuTest`, README and results of v0.7.1,
//!    <https://github.com/FluBBaOfWard/WSCpuTest>.
//! 7. `WSTimingTest`, README and measured counts of v0.2.0, and
//!    of the source at `025e606fc3b6615160ffdae485d992ffcad0c024`,
//!    <https://github.com/FluBBaOfWard/WSTimingTest>.
//! 8. WSdev wiki, "Timing", <https://ws.nesdev.org/wiki/Timing>.
//! 9. Mesen2 at `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`, the reference
//!    emulator of this system (`docs/process/CLEAN-ROOM.md`):
//!    `Core/WS/WsCpu.cpp` and `Core/WS/WsCpuPrefetch.cpp`. Lines per topic
//!    are in the unknowns above.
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
mod queue;
pub mod regs;
pub mod table;

#[cfg(test)]
mod tests;

pub use bus::{Bus, Fetched};
pub use cpu::{
    Chip, Cpu, Event, INTERRUPT_ENTRY_CLOCKS, NMI_VECTOR, REPEAT_SETUP_CLOCKS, SALC_CLOCKS,
    SHIFT_COUNT_MASK, Step, UNLISTED_CLOCKS,
};
pub use queue::{Queue, RESTART_CLOCKS};
pub use regs::{Registers, Seg};
pub use table::{FORMS, Form};
