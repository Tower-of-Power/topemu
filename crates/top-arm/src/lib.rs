// SPDX-License-Identifier: MPL-2.0
//! `top-arm` — the shared ARM CPU crate: the ARM7TDMI(-S) (`ARMv4T`) core and the Atari
//! 2600 Harmony/Melody ARM cartridge specification. The core ([`Cpu`]) is implemented
//! (issue #418) together with the LPC2103 flash/MAM cost model in `lpc2103`. `harmony` and
//! `drivers` stay the specification of the cartridge side, which `top-core` implements in
//! `a2600::cart::tier1::arm` (issue #420). The cartridge treats an unmapped access as a
//! program fault (U-1462). [`V6`] and [`Arm920T`] take prefetch and data aborts (`abort`).
//!
//! # Used in
//!
//! - Atari 2600 Harmony and Melody cartridges (NXP LPC2103, ARM7TDMI-S at about 70 MHz)
//!   running DPC+, CDF, CDFJ and CDFJ+ drivers (M-A26 phase 6, epic #317).
//! - Game Boy Advance (ARM7TDMI, `ARMv4T`) when M-GBA lands (epic #458).
//! - 3DO (ARM60, `ARMv3`, big-endian) and the SNES ST018 as later variants (epics #422, #353).
//! - The sound chip of the Sega Dreamcast (ARM7DI, `ARMv3`, little-endian; epic #2829): the
//!   configuration in [`arm7di`].
//! - Nokia N-Gage and N-Gage QD (ARM920T, `ARMv4T`), the [`Arm920T`] level.
//!
//! # Crate name and sharing (read first)
//!
//! Issue #416 and the M-A26 plan call this crate `top-arm7`. The M-GBA plan (D4, issues
//! #482 and #464) and the M-3DO plan (issues #436 and #582) already agreed on **one shared
//! crate named `top-arm`**, with processor variants as parameters rather than copies, and
//! "whoever merges first creates the crate". This change is the first to merge, so it
//! creates `top-arm`. Issues that still say `top-arm7` (#418 I-ARM1, #420 I-ARMCART) mean
//! this crate.
//!
//! Layout. Each file below carries its own `//!` specification so that parallel plans edit
//! different files and do not conflict:
//!
//! ```text
//! module     scope                                              owner / extends
//! armv3      ARM60 (ARMv3, big-endian): ISA delta, 2-bit Booth   shared. 3DO S-ARM60 #436;
//!            MUL/MLA, bus timing, board strapping, BE lane map   SNES ST018 reuses LE variant
//! arm7di     ARM7DI: the armv3 core as the Dreamcast AICA has it  shared
//! armv4t     ARM7TDMI-S: ARM + Thumb ISA, cycle timing, bus      shared. M-GBA S-GBA-CPU #464
//!            cycle contract, exceptions                           appends GBA-specific sections
//! cpu, arm,  the implementation of armv4t: state, banking,       shared; no cartridge knowledge
//! thumb,     exceptions, table-generated ARM decode, Thumb
//! alu, bus   formats, shifter and adder, the Bus trait
//! level,     architecture levels of `cpu` and the coprocessor    shared (ADR-0072)
//! coprocessor port
//! abort      prefetch and data aborts of `cpu`, by level         shared (ADR-0072)
//! arm920t,   ARM920T CP15, MMU, cache geometry and the exit     shared (ADR-0072)
//! trap       before synchronous exception entry
//! v6         the ARMv5TE and ARMv6 additions: rows, functions, text  shared (ADR-0072)
//! lpc2103    NXP LPC2103 SoC: flash, MAM, SRAM, timers            A2600-specific (Harmony/Melody)
//! harmony    Harmony/Melody board: 6507 <-> ARM exchange and      A2600-specific
//!            the accounting of ARM time on the 6507 timeline
//! drivers    DPC+, CDF, CDFJ and CDFJ+ driver protocols           A2600-specific
//! ```
//!
//! [`armv3`] holds the specification for the 3DO ARM60 and SNES ST018 (issue #436;
//! implementation tracked in I-ARM60 #582). Nothing in `lpc2103`, `harmony` or `drivers`
//! belongs to the shared core, and the shared core must never learn about cartridges. The
//! cartridge-facing behaviour in `harmony` and `drivers` is implemented in
//! `crates/top-a2600/src/cart/tier1/arm.rs` (I-ARMCART #420). That module's header records
//! the readings it took; these headers stay here as the research record and the contract the
//! implementation follows.
//!
//! # Scope
//!
//! In scope: the ARM7TDMI-S as a CPU (ARM and Thumb states, exceptions, per-instruction bus
//! cycles), the LPC2103 memory system seen by cartridge code, and the 6507-facing protocols
//! of DPC+, CDF, CDFJ and CDFJ+. Out of scope: the ELF cartridge class (Cortex-M, Thumb-2,
//! separate issue), `PlusCart` and STM32 boards, the Harmony menu, SD card, USB and flash
//! programming, and `PlusROM` networking.
//!
//! # Provenance
//!
//! The core implementation (I-ARM1, issue #418) was written by a different thread from these
//! specification headers, the `SingleStepTests` vectors and the architecture; it opened no
//! emulator source. The specification was written by the R-ARM research thread (Claude, issue
//! #416) from Stella
//! (`d3b63f664e7a9ea77f19bd7d568ac2fef88d0137`), Gopher2600
//! (`ad4c8d52bc797dff10d2a2c8e95a0de679235fa2`), MAME (`c94e98df8fa5e863db1cd7eca379200a96936d6a`,
//! `harmony_melody.cpp` and `lpc210x.cpp` only) and the NXP LPC2103 errata sheet. Their
//! source was read for behaviour only; nothing was copied. Whoever read it may also
//! implement the components described here. The implementations (I-ARM1 #418 and
//! I-ARMCART #420) are written from these headers and the tests, and never copy another
//! emulator's source.
//!
//! The ARM manuals (ARM7TDMI-S TRM, ARM Architecture Reference Manual) and the NXP LPC2103
//! user manual UM10161 could not be fetched in this session, so claims attributed to them
//! are recalled from the manuals and from section numbers quoted in the reference
//! emulators' comments, and are labelled in each module. U-1460 asks for a first-hand
//! check.
//!
//! # Unknowns
//!
//! U-1460..U-1499 are reserved for this work (`docs/unknowns/RANGES.md`): ARM7TDMI
//! U-1460..U-1469, LPC2103 U-1470..U-1479, ARM time on the 6507 timeline U-1480..U-1485,
//! DPC+ U-1486..U-1489, CDF family U-1490..U-1495.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    reason = "register arithmetic masks and reinterprets 32-bit words on purpose; \
              operand names follow the instruction formats"
)]

mod abort;
mod alu;
mod arm;
pub mod arm7di;
pub mod arm920t;
pub mod armv3;
pub mod armv4t;
pub mod bus;
mod coprocessor;
mod cpu;
pub mod disasm;
pub mod drivers;
pub mod gba;
pub mod harmony;
mod level;
pub mod lpc2103;
mod thumb;
mod trap;
pub mod v6;

pub use abort::AbortModel;
pub use bus::{Bus, CostClass, Cycle, Dir, Kind, Size};
pub use coprocessor::CoprocessorCall;
pub use cpu::{ArmCore, Cpu, Lines, Mode, State};
pub use level::{Arch, Arm920T, Level, V4T, V6};
pub use trap::{Trap, TrapAnswer, TrapKind};

#[cfg(test)]
mod tests;
