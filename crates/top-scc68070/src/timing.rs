// SPDX-License-Identifier: MPL-2.0
//! Clocks and instruction times of the SCC68070.
//!
//! # Clock map
//!
//! | Consumer | Divider of the oscillator |
//! |---|---|
//! | processor, MMU, DMA | 2 |
//! | UART | 4 |
//! | I²C bit clock | 2, then the divisor of its clock register |
//! | timer | 192 (processor clock / 96) |
//!
//! Official \[1] §5.13. On a CD-i player the oscillator pin carries the video
//! crystal (30 MHz, or 30.2097 MHz on 60 Hz players), so the processor clock
//! is 15 MHz class and one video line of 1920 oscillator periods is exactly
//! 960 processor clocks and 10 timer ticks. The player figure is a
//! measurement on one later board \[2] and is assumed for the others.
//!
//! # Time table
//!
//! All figures are processor clocks. Official \[1] Tables 11–23.
//!
//! | Effective address | Byte or word | Long |
//! |---|---|---|
//! | `(An)`, `(An)+` | 4 | 8 |
//! | `-(An)` | 7 | 11 |
//! | `d16(An)` | 11 | 15 |
//! | `d8(An,Xi)` | 14 | 18 |
//! | absolute short | 8 | 12 |
//! | absolute long | 12 | 16 |
//! | immediate | 4 | 8 |
//!
//! | Instruction | Clocks |
//! |---|---|
//! | `NOP`, `MOVE` register to register, `ADD` to a data register | 7 |
//! | `ADD` data register to memory, word / long | 11 + EA / 15 + EA |
//! | `MOVE` from SR to a register / to memory | 7 / 11 + EA |
//! | `MULS`, `MULU` | 76 + EA |
//! | `DIVU` | 130 + EA |
//! | `DIVS` | 169 + EA at most |
//! | register shift by `n` | 13 + 3n |
//! | `Bcc` byte / word displacement | 13 / 14 |
//! | `DBcc` condition true / looping / expired | 14 / 17 / 17 |
//! | `RTS` | 15 |
//! | `RTE` short / long / long with rerun / rerun of `TAS` | 39 / 140 / 146 / 151 |
//! | `RESET` instruction | 154, reset pin low for 146 |
//! | interrupt | 65 |
//! | `TRAP` | 52 |
//! | illegal, privilege, trace | 55 |
//! | address error | 158 |
//! | zero divide | 64 + EA |
//! | reset exception | 43 at most |
//!
//! # Behaviour and quirks
//!
//! 1. **Bus cycle.** An external bus cycle takes 4 clocks. With the MMU
//!    enabled every external cycle of the processor takes 1 more.
//! 2. **Slower than an MC68000 per clock.** The shortest instructions take 7
//!    clocks where the MC68000 takes 4.
//! 3. **`CLR` to memory.** No dummy read: the table subtracts the read from
//!    the effective-address time. The MC68000 reads first.
//! 4. **`Bcc`.** Same time taken or not taken.
//! 5. **Totals only.** The datasheet gives clocks per instruction, not the
//!    position of each bus cycle inside them ([U-4601]). The header of the
//!    profile in `top-m68000` says where its clocks fall.
//! 6. **Table irregularities.** `DIVS` is given as a maximum only, one
//!    `MOVE` entry breaks the pattern of its row, and the bus error exception
//!    time is not listed ([U-4603]).
//! 7. **Full tables.** The constants here are a selection. The transcription of
//!    \[1] pages 31–38 is `docs/specs/cdi/scc68070-clocks.tsv`, from which the
//!    profile `Cpu<Scc68070>` in `top-m68000` takes its times. A test compares
//!    the constants with it.
//!
//! # Known unknowns
//!
//! - [U-4601]: position of bus cycles inside an instruction.
//! - [U-4603]: `DIVS` below its maximum, the irregular entry, bus error time.
//!
//! # References
//!
//! - \[1] Philips Semiconductors, *SCC68070 Product specification*, April
//!   1993, §5.13, Tables 11–23.
//! - \[2] Retrostuff, clock measurements on a CDI 470.
//!   <https://retrostuff.org/?p=3327>
//!
//! [U-4601]: ../../../docs/unknowns/U-4601-cdi-scc68070-bus-cycle-placement.md
//! [U-4603]: ../../../docs/unknowns/U-4603-cdi-scc68070-timing-table-gaps.md

/// Oscillator periods per processor clock.
pub const OSC_PER_CPU_CLOCK: u32 = 2;
/// Oscillator periods per internal UART clock.
pub const OSC_PER_SERIAL_CLOCK: u32 = 4;
/// Oscillator periods per timer tick.
pub const OSC_PER_TIMER_TICK: u32 = 192;
/// Processor clocks per timer tick.
pub const CPU_CLOCKS_PER_TIMER_TICK: u32 = 96;

/// Clocks of one external bus cycle, and the extra clock with the MMU on.
pub const BUS_CYCLE: u32 = 4;
pub const BUS_CYCLE_MMU_EXTRA: u32 = 1;

/// Addressing modes that cost effective-address time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EaMode {
    Indirect,
    PostIncrement,
    PreDecrement,
    Displacement,
    Indexed,
    AbsoluteShort,
    AbsoluteLong,
    Immediate,
}

impl EaMode {
    /// Effective-address clocks for a byte or word operand; a long operand
    /// adds [`EA_LONG_EXTRA`].
    #[must_use]
    pub const fn clocks(self, long: bool) -> u32 {
        let base = match self {
            Self::Indirect | Self::PostIncrement | Self::Immediate => 4,
            Self::PreDecrement => 7,
            Self::Displacement => 11,
            Self::Indexed => 14,
            Self::AbsoluteShort => 8,
            Self::AbsoluteLong => 12,
        };
        if long { base + EA_LONG_EXTRA } else { base }
    }
}

pub const EA_LONG_EXTRA: u32 = 4;

/// Instruction times that do not depend on a table lookup.
pub const SIMPLE_REGISTER: u32 = 7;
pub const ADD_TO_MEMORY_WORD: u32 = 11;
pub const ADD_TO_MEMORY_LONG: u32 = 15;
pub const MOVE_FROM_SR_REGISTER: u32 = 7;
pub const MOVE_FROM_SR_MEMORY: u32 = 11;
pub const MULTIPLY: u32 = 76;
pub const DIVU: u32 = 130;
/// Maximum; shorter cases are [U-4603].
///
/// [U-4603]: ../../../docs/unknowns/U-4603-cdi-scc68070-timing-table-gaps.md
pub const DIVS_MAX: u32 = 169;
pub const BCC_BYTE: u32 = 13;
pub const BCC_WORD: u32 = 14;
pub const DBCC_CONDITION_TRUE: u32 = 14;
pub const DBCC_LOOP: u32 = 17;
pub const DBCC_EXPIRED: u32 = 17;
pub const RTS: u32 = 15;
pub const RTE_SHORT: u32 = 39;
pub const RTE_LONG: u32 = 140;
pub const RTE_LONG_RERUN: u32 = 146;
pub const RTE_LONG_RERUN_TAS: u32 = 151;
pub const RESET_INSTRUCTION: u32 = 154;
pub const RESET_PIN_LOW: u32 = 146;
pub const EXCEPTION_INTERRUPT: u32 = 65;
pub const EXCEPTION_TRAP: u32 = 52;
pub const EXCEPTION_ILLEGAL_PRIVILEGE_TRACE: u32 = 55;
pub const EXCEPTION_ADDRESS_ERROR: u32 = 158;
pub const EXCEPTION_ZERO_DIVIDE: u32 = 64;
pub const EXCEPTION_RESET_MAX: u32 = 43;

/// Clocks of a register shift or rotate by `count`.
#[must_use]
pub const fn register_shift(count: u32) -> u32 {
    13 + 3 * count
}
