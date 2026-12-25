// SPDX-License-Identifier: MPL-2.0
//! Sharp SM85CPU: the 8-bit core of the SM8500 series and of the SM8521.
//!
//! # Used in
//!
//! Tiger Game.com and Game.com Pocket Pro, inside the Sharp SM8521
//! single-chip microcomputer \[3]. The same core is in the SM8502..SM8506
//! controllers, whose data book chapter \[1] is the manufacturer source
//! for everything below marked `official (family)`.
//!
//! # Overview
//!
//! An 8-bit processor with a 16-bit address space, 67 instructions and 23
//! addressing modes \[1] pp. 75..76. Its general registers are not inside
//! the processor: R0..R15 are a 16-byte window of RAM that a pointer in
//! PS0 moves in steps of eight bytes, so a subroutine or an interrupt
//! gets fresh registers by changing one field. The core has unsigned
//! multiply and divide, bit instructions that test and branch, and two
//! standby modes.
//!
//! Clock. The system clock is the main oscillator divided by 2, 4, 8, 16
//! or 32, or the 32,768 Hz oscillator divided by 2, selected by the clock
//! register of the microcomputer; it is main/32 after reset \[1] p. 83.
//! One memory access takes two system-clock cycles. The core fetches the
//! next opcode while it executes the current instruction; the data
//! book's example is a two-byte move in four cycles \[1] p. 83. Each step
//! reports its system-clock cycles; the board owns the clock.
//!
//! Evidence tags: `official (family)` = the Sharp data book for the
//! sibling parts \[1]; `single-source` = the homebrew notes \[2];
//! `single-source (MAME)` = the reference emulator \[5], read for this
//! crate and restated here; `inferred` = this crate's own reading.
//! The reference says it was written without a processor manual, from
//! program behaviour, and that its cycle counts are guesses.
//!
//! # Register / port map
//!
//! ```text
//! Register   Bits    Notes
//! R0..R7     7..0    general registers, in RAM at RP*8 + n
//! R8..R15    7..0    usable only as pairs
//! RR0..RR14  15..0   pairs; the even register is the high byte
//! PS0        7..3    RP, register pointer (window start / 8)
//!            2..0    IM, interrupt level mask
//! PS1        7 C  6 Z  5 S  4 V  3 D  2 H  1 B  0 I
//! SYS        6       SPC: 0 = stack pointer is SPL, 1 = SPH:SPL
//!            2..0    MCNF, external memory mode (board concern)
//! SPH, SPL   7..0    stack pointer
//! PC         15..0   1020h after reset
//!
//! Register-file addresses on the SM8502..SM8506 and SM8521 (Layout::SM8500_SERIES)
//! 0019h SYS   001Ch SPH   001Dh SPL   001Eh PS0   001Fh PS1
//!
//! Interrupt vectors: two bytes each (upper byte at even address) at
//! 1000h + 2 * index, 16 entries
//! ```
//!
//! All `official` for SM8521 \[3] pp. 10..13, 20..21 and `official (family)`
//! \[1] pp. 77..80 (corroborated by \[6] pp. 15..19, 26). On the SM8521,
//! `SYS` bits 2..0 (`MCNF`) enable 64 KiB external expansion when `110` and
//! disable it when `000` \[3] p. 12. The `p` port addressing mode covers
//! `0010h..0017h` (`IE0..IR1` and `P0..P3` on SM8521) \[3] pp. 9, 21, 54.
//!
//! Datasheet errata noted during the R-DS audit: \[3] p. 8 prose says 9 CPU
//! control instructions while Table 1 totals 8 (67 instructions overall);
//! \[3] p. 53 and \[6] p. 74 omit `RL` from the rotate/shift table and copy
//! a wrong description onto `RET`; \[3] p. 51 calls `DIV` "16-bit x 16-bit";
//! \[3] p. 11 and \[6] p. 16 print `PR4..PR0` and repeat `111` twice in the
//! PS0 interrupt-mask table (SM8521 p. 24 has the clean 8-level table).
//!
//! # Behaviour and quirks
//!
//! 1. **Registers are RAM.** A general register access is a memory
//!    access at `(PS0 & F8h) + n` \[1] pp. 77, 82, \[3] pp. 10, 14. On the
//!    SM8521 internal RAM spans `0000h..03FFh` (1,024 bytes), overlapping
//!    the register file at `0000h..007Fh` \[3] pp. 2, 20. This crate keeps
//!    no copy (plan D3). Addresses `0000h..000Fh` in any operand, and for
//!    the stack, name the registers of the current window
//!    (`single-source (MAME)`). A window that starts below `0080h`
//!    covers RAM behind the register file, not the control registers:
//!    such an access carries [`Access::Register`]. The reference keeps
//!    that RAM apart from the RAM a program reaches by address at
//!    `0080h` and above; the data book and SM8521 data sheet say it is
//!    the same RAM, and this crate follows Sharp (U-4423).
//! 2. **Control registers live in the register file.** PS0, PS1, SYS,
//!    SPH and SPL are readable and writable as register-file bytes \[1]
//!    p. 78. The core owns them and answers their addresses itself; the
//!    board never sees those accesses. The addresses are a [`Layout`].
//! 3. **Stack.** PUSH decrements the stack pointer and then stores; POP
//!    loads and then increments \[1] p. 135. SYS bit 6 selects an 8-bit
//!    or a 16-bit pointer \[1] p. 79. The 8-bit pointer stays in
//!    `0000h..00FFh`, so a push from `00h` stores at `00FFh`.
//! 4. **Interrupt entry and return.** The core pushes PC and then PS1,
//!    and IRET pops PS1 and then PC \[1] pp. 79, 135, \[3] pp. 12, 52. PS0
//!    is not saved. Vector entries and words in memory/register file are
//!    stored high byte first \[3] pp. 13, 20.
//! 5. **Opcode map.** The first byte selects the form. The byte values
//!    and operand layouts are `single-source` \[2] and are in
//!    [`table::TABLE`]. The forms the notes leave unfinished come from
//!    \[5] and are marked [`table::Evidence::Reference`]. Only `2D` and
//!    `3D` stay open; they are not executed (U-4422).
//! 6. **Flags.** PS1 bit meanings are `official (family)` \[1] p. 79.
//!    Which instruction changes which flag is `single-source (MAME)`:
//!
//!    ```text
//!    Instructions                C  Z  S  V  D  H  B
//!    ADD ADC, word forms         *  *  *  *  0  *  -
//!    SUB SBC, word forms         *  *  *  *  1  *  -
//!    CMP CMPW                    *  *  *  *  -  -  -
//!    AND OR XOR COM              -  *  *  0  -  -  -
//!    ANDW ORW XORW               -  *  -  0  -  -  -
//!    NEG RR RL RRC RLC           *  *  *  *  -  -  -
//!    SRL SRA SLL                 *  *  *  0  -  -  -
//!    INC DEC INCW DECW           -  *  *  *  -  -  -
//!    DA                          *  *  *  -  -  -  -
//!    MULT BTST BCMP              -  *  -  0  -  -  -
//!    DIV (V: divisor was zero)   -  *  -  *  -  -  -
//!    BMOV to B, BAND BOR BXOR    -  *  -  0  -  -  *
//!    all other instructions      -  -  -  -  -  -  -
//!    ```
//! 7. **Illegal instruction.** A byte that is no instruction raises a
//!    non-maskable interrupt \[1] p. 75. [`Sm85::step`] reports it and the
//!    board enters the interrupt.
//! 8. **Standby.** HALT and STOP stop execution \[1] p. 75. The wake-up
//!    rules are a board concern (U-4427).
//! 9. **Reset.** PC = 1020h, I = 0, SYS = `*0000000b`; the general
//!    registers, SP, PS0 and the rest of PS1 are undefined \[1] p. 90,
//!    \[3] pp. 12, 21, 23.
//!
//! 10. **Multiply and divide.** MULT takes the low byte of the
//!     destination pair as a factor and stores 16 bits. DIV divides a
//!     pair by one byte: the immediate, or the low byte of the source
//!     pair, whose high byte then takes the remainder. A zero divisor
//!     sets V and changes no operand (`single-source (MAME)`).
//! 11. **Index field zero.** In the indexed modes a register field of
//!     zero means no index: the operand is an absolute address, and for
//!     the bit instructions an address in page `FFh` (`DAp`, `FF00h..FFFFh`)
//!     \[3] pp. 9, 14, 54 (`single-source (MAME)` for encoding zero as no
//!     index; \[1] p. 77 and \[3] p. 9 say R0 cannot index). Note that
//!     \[3] pp. 9, 54 list the `n(r)` range as `0000h..00FFh`, while this
//!     crate does not wrap `displacement + r` to eight bits, following \[5]
//!     (U-4423, issue #4347).
//!
//! # Known unknowns
//!
//! - U-4421: cycle count of each instruction.
//! - U-4422: opcodes `2D` and `3D`.
//! - U-4423: places where the sources disagree on semantics.
//! - U-4425: interrupt entry cycles, flag auto-clear and illegal-instruction PC.
//!
//! # References
//!
//! 1. Sharp, *1996 Microcomputer Data Book*, chapter
//!    "SM8502/SM8503/SM8504/SM8505/SM8506", printed pp. 64..137.
//! 2. Blitpost, *Game.com assembly hexcode documentation V1*, in the
//!    `GameComHDK` repository, <https://github.com/Tpot-SSL/GameComHDK>.
//! 3. Sharp, *SM8521 8-Bit Single-Chip Microcomputer* data sheet, 56 pp.,
//!    1997, <https://jp.sharp/ic/datasheet/micon/pdf/sm8521.pdf>, SHA-1
//!    `ddc2db232633a036daf5c2937f2ec6a848435a94`. Lists instructions,
//!    addressing modes, memory map, register addresses and vector layout,
//!    without encodings or cycle counts.
//! 4. Project research note, `docs/research/gamecom/README.md`.
//! 5. MAME, `src/devices/cpu/sm8500/sm8500.cpp` and `sm85ops.h` at commit
//!    `43299ee947b34307404b8c726a19cefd1357d1ad`,
//!    <https://github.com/mamedev/mame>. Behaviour read; no code taken.
//! 6. Sharp, *SM8504/SM8506 8-Bit Single-Chip Microcomputers* data sheet,
//!    76 pp., <https://jp.sharp/ic/datasheet/micon/pdf/sm8500.pdf>, SHA-1
//!    `1b5948e0e4a1fcc40839332567b98bd7c2f0ab18`. Same SM85CPU core; no
//!    encodings or cycle counts.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod alu;
pub mod bus;
pub mod disasm;
mod exec;
pub mod state;
pub mod table;

#[cfg(test)]
mod generated_tests;
#[cfg(test)]
mod tests;

pub use bus::{Access, Bus};
pub use exec::Step;
pub use state::{Layout, Registers, Sm85, Snapshot, Standby, flag};
