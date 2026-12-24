// SPDX-License-Identifier: MPL-2.0
//! General Instrument CP1610 16-bit microprocessor (CP1600 family).
//!
//! # Used in
//!
//! The Mattel Intellivision Master Component and every console model derived
//! from it (consensus \[3]\[4]).
//!
//! # Overview
//!
//! A 16-bit processor with eight 16-bit registers and 10-bit instruction
//! words ("decles"). Address and data share one 16-bit bus. The processor
//! names the purpose of every machine cycle on three outputs, BDIR, BC1 and
//! BC2, and peripheral chips of the family decode those bus phases
//! themselves (official \[1]). In the Intellivision one machine cycle is a
//! quarter of the board crystal: 39 375 000 / 44 Hz on NTSC boards and
//! 1 MHz on PAL boards (consensus \[3]\[4]). This crate counts machine
//! cycles and knows nothing about the crystal.
//!
//! # Register / port map
//!
//! ```text
//! R0        general
//! R1..R3    general, usable as a data address
//! R4, R5    data address, incremented after each use
//! R6        stack pointer: incremented after a write, decremented before a read
//! R7        program counter
//!
//! status    S sign, Z zero, O overflow, C carry
//!           I interrupt enable, D double-byte data (set by SDBD for one instruction)
//!
//! BDIR BC2 BC1   phase
//!  0    0   0    NACT   no action
//!  0    0   1    ADAR   addressed data becomes the address
//!  0    1   0    IAB    interrupt address to bus
//!  0    1   1    DTB    data to bus (read)
//!  1    0   0    BAR    bus to address register
//!  1    0   1    DW     data write
//!  1    1   0    DWS    data write strobe
//!  1    1   1    INTAK  interrupt acknowledge
//!
//! decle          instruction
//! 000..007       HLT SDBD EIS DIS J/JSR(3 decles) TCI CLRC SETC
//! 008..02F       INCR DECR COMR NEGR ADCR        (register in bits 2:0)
//! 030..03F       GSWD(0..3) NOP(4,5) SIN(6,7) RSWD(8..F)
//! 040..07F       SWAP SLL RLC SLLC SLR SAR RRC SARC (R0..R3, bit 2 = two positions)
//! 080..1FF       MOVR ADDR SUBR CMPR ANDR XORR   (source 5:3, destination 2:0)
//! 200..23F       branches: condition 3:0, external 4, backward 5; displacement decle
//! 240..3FF       MVO MVI ADD SUB CMP AND XOR      (mode 5:3, register 2:0)
//!                mode 0 direct (address decle), 1..3 through R1..R3,
//!                4,5 through R4,R5 with increment, 6 stack, 7 immediate
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Decles.** Only the low ten bits of a fetched instruction word are
//!    decoded (official \[1], consensus \[3]). Data words are 16 bits.
//! 2. **Cycle counts** (official \[1], repeated in \[3]): 4 for `HLT`,
//!    `SDBD`, `EIS`, `DIS`, `TCI`, `CLRC`, `SETC`; 6 for register
//!    instructions, 7 for `MOVR` into R6 or R7; 6 or 8 for shifts by
//!    one or two; 7 or 9 for a branch not taken or taken; 12 for the jump
//!    group; 11 for `MVO` direct and 9 otherwise; 10 for a direct read, 8
//!    for an indirect or immediate read, 11 through the stack pointer and 10
//!    for a double-byte read. \[5] charges the
//!    extra cycle of `MOVR` to every operation that writes R6 or R7; the
//!    manual, \[3] and \[6] do not (U-4301).
//!
//!    The bus phases, from the timing diagrams of \[1] §2.3 (pages 27-36 of
//!    the file) and its table of execute sequences (§2.2 C.4):
//!
//!    ```text
//!    fetch             BAR NACT DTB NACT
//!    register, shift   fetch, then NACT for the rest
//!    indirect read     fetch, BAR NACT DTB NACT
//!    direct read       fetch, BAR NACT ADAR NACT DTB NACT
//!    double-byte read  fetch, BAR NACT DTB, BAR NACT DTB
//!    indirect write    fetch, BAR NACT DW DWS NACT
//!    interrupt entry   INTAK NACT DW DWS NACT IAB NACT NACT NACT
//!    reset             NACT IAB NACT NACT NACT
//!    ```
//!
//!    The manual draws no direct write, stack read, jump or taken branch. The
//!    direct write here joins the two drawn halves; the idle cycles of the
//!    others are placed by us (U-4310).
//! 3. **Interruptibility** (official \[1], consensus \[3]). Interrupts and
//!    bus requests are honoured only after an interruptible instruction.
//!    `SDBD`, `EIS`, `DIS`, `TCI`, `CLRC`, `SETC`, every shift and every
//!    `MVO` are not interruptible. A bus request comes before an interrupt
//!    (official \[1] §2.2 C.6). While the bus is released the processor
//!    issues NACT, and after the request ends it stays idle for two more
//!    cycles (official \[1] §2.3, U-4310).
//! 4. **Flags** (official \[1]). `ADD`, `SUB`, `CMP`, `NEGR` and `ADCR` set
//!    S, Z, O and C. Subtraction adds the one's complement plus one, so C is
//!    set when no borrow occurs. `AND`, `XOR`, `MOVR`, `INCR`, `DECR` and
//!    `COMR` set S and Z. `MVI` and `MVO` set nothing. `GSWD` stores S, Z, O
//!    and C in bits 7:4 and again in bits 15:12; `RSWD` loads them from bits
//!    7:4.
//! 5. **Shifts** (official \[1], consensus \[3]). Left shifts take S from
//!    bit 15. `SWAP` and the right shifts take S from bit 7. The shifts
//!    through carry move the last bit out into C and, when shifting two
//!    positions, the other bit into O. `SWAP` by two copies the low byte
//!    into both bytes (consensus \[3]\[5]\[6]; \[1] says it restores the
//!    register, U-4301). Cases the manual leaves open: U-4301.
//! 6. **Double-byte data.** After `SDBD` an indirect or immediate read
//!    takes the low byte from one word and the high byte from the next.
//!    Through R1..R3 the address does not advance, so both bytes come from
//!    the same word (consensus \[3]). With direct mode, with the stack and
//!    before other instructions the prefix is not supported by \[1]:
//!    U-4301.
//! 7. **Jump group.** The second decle holds the return register in bits
//!    9:8 (R4, R5, R6, or none), address bits 15:10 in bits 7:2 and the
//!    interrupt action in bits 1:0 (none, enable, disable). The third decle
//!    holds address bits 9:0 (official \[1]).
//! 8. **Branches.** A forward branch adds the displacement to the address
//!    after the instruction. A backward branch adds its one's complement
//!    (official \[1]). `BEXT` tests one of sixteen external conditions; the
//!    Intellivision does not use them (consensus \[3]).
//! 9. **Interrupts and reset.** The board supplies the new program counter
//!    during IAB. Interrupt entry stores the return address through R6 with
//!    INTAK and takes 9 cycles; reset takes 5 (official \[1]; \[5] charges
//!    12 for the entry, U-4310). A maskable request is taken once per assertion, and
//!    is lost when the board ends it before the program can take it
//!    (consensus \[5]\[6]). The interrupt enable latch is not changed by
//!    entry (consensus \[3]\[5]\[6]).
//!
//! # Known unknowns
//!
//! - [U-4301](../../../docs/unknowns/U-4301-intv-cp1610-unspecified-instruction-behaviour.md) — behaviour the manual leaves open or other sources contradict.
//! - [U-4310](../../../docs/unknowns/U-4310-intv-cp1610-interrupt-request-and-entry.md) — entry length and the phases the manual does not draw.
//!
//! # References
//!
//! - \[1] General Instrument, *CP-1600 Microprocessor Users Manual*, S16DOC-CP1600-04, May 1975: §2.1 signals, §2.2 sequences, §2.3 timing diagrams, §3 instruction set. <https://bitsavers.org/components/gi/CP1600/>
//! - \[2] General Instrument, *CP1610 16-Bit Microprocessor* data sheet, GI Microelectronics Data Catalog.
//! - \[3] Intellivision Wiki, pages "CP1610", "Non-interruptible Instructions", "BUSRQ" and the per-instruction pages. <http://wiki.intellivision.us/>
//! - \[4] `TopEmu`, `docs/research/intv/hardware.md` §1.1 and §2.
//!
//! - \[5] jzIntv 1.0 beta 3, `src/cp1600/cp1600.c` lines 200-300, `src/cp1600/op_exec.c` lines 725-805 and 1217-1515. Read for behaviour.
//! - \[6] MAME, `src/devices/cpu/cp1610/cp1610.cpp` (`cp1610_do_jumps`, end of `execute_run`, `execute_set_input`). Read for behaviour.
//!
//! # Provenance
//!
//! Written from \[1] to \[4]. \[5] and \[6] were read later to check the
//! behaviour the manual leaves open; no code was copied or translated.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod bus;
mod cpu;
mod decode;
mod disasm;
mod state;

pub use bus::{Bus, Lines, Phase};
pub use cpu::{Cpu, Event};
pub use decode::{Alu, DECLE_MASK, Mode, Op, ShiftKind, Unary, decode};
pub use disasm::disassemble;
pub use state::{
    Activity, FLAG_C, FLAG_O, FLAG_S, FLAG_Z, Micro, PC, Registers, SP, Snapshot,
};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod vectors;
