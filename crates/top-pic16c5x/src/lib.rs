// SPDX-License-Identifier: MPL-2.0
//! # Microchip `PIC16C5x` baseline 12-bit microcontroller (`PIC16C54`/`55`/`56`/`57`)
//!
//! **Used in:** Midway Wolf Unit arcade PCBs (*Mortal Kombat 3*, *Ultimate
//! Mortal Kombat 3*) as the 4 MHz `U64` security microcontroller (`PIC16C57`).
//!
//! ## Overview
//!
//! A Harvard-architecture, 8-bit data / 12-bit instruction CMOS microcontroller
//! family with a 33-instruction baseline ISA and no interrupts \[1] §1.
//! The oscillator input (`OSC1`) is divided internally by 4 into four
//! quadrature clocks (`Q1`–`Q4`), so **one instruction cycle is 4 oscillator
//! periods** (1.000 MIPS at 4.000 MHz on Midway Wolf Unit \[1] §3.1, \[2] §5.3).
//! Normal instructions execute in 1 instruction cycle; instructions that modify
//! the program counter (`GOTO`, `CALL`, `RETLW`, writes to `PCL`) or take a
//! conditional skip (`BTFSC`, `BTFSS`, `DECFSZ`, `INCFSZ`) flush the 2-stage
//! fetch/execute pipeline and consume 2 instruction cycles \[1] §§3.2, 9.1.
//!
//! | Variant | Program ROM | `PC` width | Reset vector | Data RAM | Banks | I/O ports |
//! |---|---:|---:|---:|---:|---:|---|
//! | `PIC16C54` | 512 × 12 | 9-bit | `0x1FF` | 25 B (`0x07..=0x1F`) | 1 | `PORTA` (4-bit), `PORTB` (8-bit) |
//! | `PIC16C55` | 512 × 12 | 9-bit | `0x1FF` | 24 B (`0x08..=0x1F`) | 1 | `PORTA`, `PORTB`, `PORTC` |
//! | `PIC16C56` | 1,024 × 12 | 10-bit | `0x3FF` | 25 B (`0x07..=0x1F`) | 1 | `PORTA`, `PORTB` |
//! | `PIC16C57` | 2,048 × 12 | 11-bit | `0x7FF` | 72 B (`0x08..=0x0F` global + 4 × 16 B banked) | 4 | `PORTA`, `PORTB`, `PORTC` |
//!
//! The core steps one instruction per [`Pic16c5x::step`] call and exchanges
//! port pin states with the host board through [`Pic16c5xBus`]. External clock
//! transitions on `T0CKI` and active-low `/MCLR` reset holds are driven
//! explicitly by the board.
//!
//! ## Register / port map
//!
//! ```text
//! File Regs (5-bit direct address f; FSR[6:5] selects bank 0..3 for 0x10..=0x1F on PIC16C57)
//!   0x00  INDF    Indirect access through FSR (reads 0 / ignores writes if FSR[4:0] == 0)
//!   0x01  TMR0    8-bit real-time clock/counter (RTCC); write inhibits increment for 2 cycles
//!   0x02  PCL     PC[7:0]; write clears PC[8] and loads PC[10:9] from STATUS[6:5] (2 cycles)
//!   0x03  STATUS  b7 PA2  b6 PA1  b5 PA0  b4 /TO (R)  b3 /PD (R)  b2 Z  b1 DC  b0 C
//!   0x04  FSR     b7=1 (b7:5=1 on 54/55/56), b6:5 bank select (57), b4:0 indirect address
//!   0x05  PORTA   4-bit bidirectional I/O (RA3:RA0; bits 7:4 read 0)
//!   0x06  PORTB   8-bit bidirectional I/O (RB7:RB0)
//!   0x07  PORTC   8-bit bidirectional I/O on PIC16C55/57; general-purpose RAM on PIC16C54/56
//!   0x08..0x0F    8 bytes shared general-purpose RAM (mirrored across all 4 banks on PIC16C57)
//!   0x10..0x1F    16 bytes banked general-purpose RAM (banks 0..3 = 64 B on PIC16C57)
//!
//! Non-addressed registers (loaded from W via dedicated instructions)
//!   OPTION        b5 T0CS  b4 T0SE  b3 PSA  b2:0 PS2:PS0  (reset 0x3F)
//!   TRISA/B/C     Direction latches via TRIS 5/6/7 (1 = input/high-Z, 0 = output; reset 0x0F/0xFF/0xFF)
//!
//! Core registers
//!   W             8-bit working accumulator
//!   PC            9/10/11-bit program counter (resets to 0x1FF / 0x3FF / 0x7FF)
//!   STACK[0..2]   2-level hardware LIFO shift-register call stack (CALL / RETLW)
//! ```
//!
//! ### Baseline 12-bit instruction summary (33 instructions)
//!
//! All instructions are 12-bit words (`0x000..=0xFFF`) \[1] Table 9-1:
//!
//! ```text
//! Byte-oriented file ops (d=0 -> W, d=1 -> f; 5-bit f):
//!   0000 0000 0000  NOP           0000 001f ffff  MOVWF f       0000 010x xxxx  CLRW
//!   0000 011f ffff  CLRF f        0000 10df ffff  SUBWF f,d     0000 11df ffff  DECF f,d
//!   0001 00df ffff  IORWF f,d     0001 01df ffff  ANDWF f,d     0001 10df ffff  XORWF f,d
//!   0001 11df ffff  ADDWF f,d     0010 00df ffff  MOVF f,d      0010 01df ffff  COMF f,d
//!   0010 10df ffff  INCF f,d      0010 11df ffff  DECFSZ f,d    0011 00df ffff  RRF f,d
//!   0011 01df ffff  RLF f,d       0011 10df ffff  SWAPF f,d     0011 11df ffff  INCFSZ f,d
//!
//! Bit-oriented file ops (3-bit b, 5-bit f):
//!   0100 bbbf ffff  BCF f,b       0101 bbbf ffff  BSF f,b
//!   0110 bbbf ffff  BTFSC f,b     0111 bbbf ffff  BTFSS f,b
//!
//! Literal & control ops:
//!   0000 0000 0010  OPTION        0000 0000 0011  SLEEP         0000 0000 0100  CLRWDT
//!   0000 0000 0101..0111  TRIS 5/6/7
//!   1000 kkkk kkkk  RETLW k       1001 kkkk kkkk  CALL k        101k kkkk kkkk  GOTO k
//!   1100 kkkk kkkk  MOVLW k       1101 kkkk kkkk  IORLW k       1110 kkkk kkkk  ANDLW k
//!   1111 kkkk kkkk  XORLW k
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Reset vector at top of ROM.** Unlike mid-range PICs, baseline `PIC16C5x`
//!    parts begin execution at the highest ROM address (`0x1FF` on 54/55, `0x3FF`
//!    on 56, `0x7FF` on 57), which normally holds a `GOTO` to the main entry
//!    point \[1] §4.2.
//! 2. **Writes to `PCL` clear `PC[8]`.** Any instruction writing `PCL` (`f = 2`,
//!    directly or via `INDF`) sets `PC[7:0]` to the written byte, forces `PC[8]`
//!    to `0`, loads `PC[10:9]` from `STATUS[6:5]` (`PA1:PA0`, masked to the
//!    variant's `PC` width), and costs 2 instruction cycles \[1] §4.2.
//! 3. **`CALL` vs `GOTO` addressing.** `CALL` carries an 8-bit literal `k[7:0]`,
//!    always clears `PC[8]` to `0` (subroutine entry points must lie in the lower
//!    256 words of a 512-word page), and loads `PC[10:9]` from `STATUS[6:5]`.
//!    `GOTO` carries a full 9-bit literal `k[8:0]` plus `STATUS[6:5]` \[1] §§4.2, 9.2.
//! 4. **2-level shift-register stack.** `CALL` shifts Level 1 into Level 2 and
//!    pushes `PC + 1` into Level 1; a third nested call overwrites Level 2.
//!    `RETLW` pops Level 1 into `PC` and copies Level 2 into Level 1 while
//!    leaving Level 2 unchanged \[1] §4.2.
//! 5. **`SUBWF` inverted borrow polarity.** `SUBWF f, d` computes `f + (~W) + 1`:
//!    `C = 1` means **no borrow** (`f >= W`) and `C = 0` means borrow (`f < W`);
//!    `DC = 1` means **no digit borrow** (`(f & 0x0F) >= (W & 0x0F)`) and
//!    `DC = 0` means digit borrow \[1] §9.2 (`SUBWF`).
//! 6. **Data banking through `FSR[6:5]`.** On `PIC16C57`, `FSR[6:5]` selects the
//!    active bank (`0..3`) for both direct (`f >= 0x10`) and indirect (`INDF`)
//!    data accesses. Locations `0x00..=0x0F` are mirrored across all four banks.
//!    Unimplemented upper `FSR` bits always read as `1` (`0x80` on 57, `0xE0` on
//!    54/55/56) \[1] §§4.1, 4.5.
//! 7. **Indirect `INDF` recursion guard.** Accessing `INDF` (`f = 0`) when
//!    `(FSR & 0x1F) == 0` returns `0x00` on reads and has no effect on writes
//!    \[1] §4.5.
//! 8. **`STATUS` read-only bits.** `/TO` (bit 4) and `/PD` (bit 3) cannot be
//!    modified by file-register writes (`MOVWF`, `BSF`, `BCF`, `CLRF`, etc.);
//!    they change only on power-on reset, `/MCLR`, `CLRWDT`, `SLEEP`, and WDT
//!    timeout \[1] §§4.3, 7.2.
//! 9. **`TMR0` write inhibit and shared prescaler.** Writing `TMR0` (`f = 1`)
//!    inhibits `TMR0` increments for the following 2 instruction cycles and
//!    clears the 8-bit prescaler if `OPTION.PSA == 0`. `CLRWDT` and `SLEEP`
//!    clear the prescaler if `OPTION.PSA == 1`. Prescaler division is
//!    `2 << (PS)` for `TMR0` (`2..=256`) and `1 << (PS)` for `WDT` (`1..=128`)
//!    \[1] §§5.1, 5.2.
//! 10. **Port read-modify-write semantics.** Reading `PORTA`/`PORTB`/`PORTC`
//!     returns `(external_pins & tris) | (output_latch & !tris)` (masked to 4
//!     bits on `PORTA`). Read-modify-write instructions (`BSF`, `BCF`, `INCF`,
//!     etc.) read the live pin state and write the modified byte into the output
//!     latch \[1] §6.4.
//! 11. **Midway Wolf Unit `.u64` image format.** Verified `umk3` `U64` dumps
//!     (`463_mk3_ultimate.u64`, 4,105 bytes) store 2,048 little-endian 16-bit
//!     words (masked to 12 bits) followed by 9 trailing programmer/config bytes
//!     (single-source \[2] §5.3, \[3]; exact config-byte decoding is `U-6485`).
//!
//! ## Known unknowns
//!
//! - `U-6480` — *Mortal Kombat 3* (`mk3`) `U64` `PIC16C57` firmware remains
//!   undumped; Exact execution requires a verified dump (no serial bypasses).
//! - `U-6484` — exact Wolf Unit `/MCLR` halt/release timing across I/O control
//!   register 1 bit 5 transitions.
//! - `U-6485` — exact bit decoding of the 9 trailing programmer/configuration
//!   bytes in the 4,105-byte `463_mk3_ultimate.u64` dump (e.g. `WDTE` fuse).
//!
//! ## References
//!
//! - \[1] Microchip Technology, *PIC16C5X EPROM/ROM-Based 8-Bit CMOS
//!   Microcontroller Series Data Sheet* (DS30453D, 1997), §§1–9, Tables 4-1,
//!   7-1, 7-3, 7-4, 9-1. Official.
//! - \[2] Tower of Power, `docs/research/midway-mk/README.md` §5.3 and
//!   `docs/research/midway-mk/plan.md` (decision D4, Wave 1 track W1-E).
//! - \[3] MAME commit `7713cf7196a5f412c206117ce2c0d01320e5379f`,
//!   `src/devices/cpu/pic16c5x/pic16c5x.cpp:1-215` and
//!   `src/mame/williams/midwayic.cpp:140-335` (Wolf Unit `U64` wiring and
//!   dump geometry; read as hardware evidence, no code copied).

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod bus;
mod cpu;
mod state;

#[cfg(test)]
mod tests;

pub use crate::bus::{NullBus, Pic16c5xBus, Port};
pub use crate::cpu::Pic16c5x;
pub use crate::state::{
    Config, DEFAULT_WDT_PERIOD_CYCLES, MAX_ROM_WORDS, MIDWAY_U64_TRAILER_BYTES, OPTION_MASK,
    OPTION_PS_MASK, OPTION_PSA, OPTION_T0CS, OPTION_T0SE, RAM_BYTES, RomLoadError, STATUS_C,
    STATUS_DC, STATUS_PA0, STATUS_PA1, STATUS_PA2, STATUS_PD, STATUS_TO, STATUS_WRITABLE_MASK,
    STATUS_Z, State, Variant,
};

/// Oscillator clocks per instruction cycle (`Q1`–`Q4`). Official \[1] §3.1.
pub const OSCILLATOR_CYCLES_PER_INSTRUCTION: u32 = 4;
