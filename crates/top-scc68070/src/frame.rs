// SPDX-License-Identifier: MPL-2.0
//! Exception vectors and stack frames of the SCC68070.
//!
//! # Overview
//!
//! This is the largest software-visible difference from the MC68000. Every
//! exception pushes a format word, `RTE` reads it back, and a bus or address
//! error pushes enough state to rerun the faulted cycle. Official \[1] §5.6,
//! §5.9, §5.10, Fig. 14, Table 4.
//!
//! # Frame map
//!
//! Offsets are in bytes from the stack pointer after the exception.
//!
//! | Offset | Short frame (format `0`) | Long frame (format `F`) |
//! |---|---|---|
//! | `0x00` | status register | status register |
//! | `0x02` | program counter, high then low | program counter |
//! | `0x06` | format and vector | format and vector |
//! | `0x08` | — | special status word |
//! | `0x0A` | — | `MOVEM` mask |
//! | `0x0C` | — | internal (two words) |
//! | `0x10` | — | write data, high then low |
//! | `0x14` | — | fault address, high then low |
//! | `0x18` | — | data already read, high then low |
//! | `0x1C` | — | instruction register |
//! | `0x1E` | — | prefetched word |
//! | `0x20` | — | internal (one word) |
//!
//! Format word: bits 15–12 format, 11–10 zero, 9–2 vector number, 1–0 zero.
//!
//! Special status word:
//!
//! | Bit | Name | Meaning |
//! |---|---|---|
//! | 15 | `RR` | 1 = do not rerun the faulted cycle on return |
//! | 13 | `IF` | fault on an instruction fetch |
//! | 12 | `DF` | fault on a data fetch |
//! | 11 | `RM` | read-modify-write cycle |
//! | 10 | `HB` | high byte |
//! | 9 | `BY` | byte transfer |
//! | 8 | `RW` | read/write |
//! | 7 | `HW` | high word |
//! | 6 | `LC` | long access |
//! | 5 | `BM` | fault raised by the on-chip MMU |
//! | 2–0 | `FC` | function code |
//!
//! # Behaviour and quirks
//!
//! 1. **Short frame.** Four words, used by every exception except bus error
//!    and address error.
//! 2. **Long frame.** Seventeen words, used by bus error and address error.
//! 3. **`RTE`.** Reads the format word first. Format `0` pops four words,
//!    format `F` pops seventeen and reruns the cycle unless `RR` is set. Any
//!    other format raises Format Error (vector 14).
//! 4. **Bus error recovery.** `BERR` alone starts the exception. `BERR` with
//!    `HALT` reruns the cycle without an exception. A second bus error while
//!    a bus error is being processed halts the processor until an external
//!    reset.
//! 5. **Vectors.** Numbers below 56 are the MC68000's, plus Format Error at
//!    14. The on-chip peripherals use vector `56 + level` (57–63), chosen by
//!    the interrupt level and not by the source. External pins autovector to
//!    25–31 or supply a vector.
//! 6. **No vector base.** No vector base register is listed, so the table is
//!    always at address 0. Inferred from its absence in \[1] §5.1–5.2.
//!
//! # Known unknowns
//!
//! - [U-4600]: contents of the three internal words and the polarity of
//!   `RW`. The constructor here leaves the internal words to the caller. The
//!   profile in `top-m68000` stacks 0 there and `RW` = 1 for a read.
//!
//! # References
//!
//! - \[1] Philips Semiconductors, *SCC68070 Product specification*, April
//!   1993, §5.6, §5.9, §5.10, Fig. 14, Table 4.
//!
//! [U-4600]: ../../../docs/unknowns/U-4600-cdi-scc68070-long-frame-internals.md

/// Frame format in bits 15–12 of the format word.
pub const FORMAT_SHORT: u8 = 0x0;
pub const FORMAT_LONG: u8 = 0xf;

/// Frame sizes in bytes.
pub const SHORT_FRAME_BYTES: u32 = 8;
pub const LONG_FRAME_BYTES: u32 = 34;

/// Byte offsets inside a frame (see the frame map).
pub const OFFSET_SR: u32 = 0x00;
pub const OFFSET_PC: u32 = 0x02;
pub const OFFSET_FORMAT: u32 = 0x06;
pub const OFFSET_SSW: u32 = 0x08;
pub const OFFSET_MOVEM_MASK: u32 = 0x0a;
pub const OFFSET_INTERNAL_A: u32 = 0x0c;
pub const OFFSET_WRITE_DATA: u32 = 0x10;
pub const OFFSET_FAULT_ADDRESS: u32 = 0x14;
pub const OFFSET_READ_DATA: u32 = 0x18;
pub const OFFSET_IR: u32 = 0x1c;
pub const OFFSET_IRC: u32 = 0x1e;
pub const OFFSET_INTERNAL_B: u32 = 0x20;

/// Special status word bits.
pub const SSW_RR: u16 = 0x8000;
pub const SSW_IF: u16 = 0x2000;
pub const SSW_DF: u16 = 0x1000;
pub const SSW_RM: u16 = 0x0800;
pub const SSW_HB: u16 = 0x0400;
pub const SSW_BY: u16 = 0x0200;
pub const SSW_RW: u16 = 0x0100;
pub const SSW_HW: u16 = 0x0080;
pub const SSW_LC: u16 = 0x0040;
pub const SSW_BM: u16 = 0x0020;
pub const SSW_FC: u16 = 0x0007;

/// Exception vector numbers.
pub const VECTOR_BUS_ERROR: u8 = 2;
pub const VECTOR_ADDRESS_ERROR: u8 = 3;
pub const VECTOR_ILLEGAL: u8 = 4;
pub const VECTOR_ZERO_DIVIDE: u8 = 5;
pub const VECTOR_CHK: u8 = 6;
pub const VECTOR_TRAPV: u8 = 7;
pub const VECTOR_PRIVILEGE: u8 = 8;
pub const VECTOR_TRACE: u8 = 9;
pub const VECTOR_LINE_A: u8 = 10;
pub const VECTOR_LINE_F: u8 = 11;
pub const VECTOR_FORMAT_ERROR: u8 = 14;
pub const VECTOR_UNINITIALIZED: u8 = 15;
pub const VECTOR_SPURIOUS: u8 = 24;
/// Autovector of external level 1; level `n` is `24 + n`.
pub const VECTOR_AUTOVECTOR_BASE: u8 = 24;
pub const VECTOR_TRAP_BASE: u8 = 32;
/// On-chip peripheral vector of level `n` is `56 + n`.
pub const VECTOR_ON_CHIP_BASE: u8 = 56;

/// Builds a format word.
#[must_use]
pub const fn format_word(format: u8, vector: u8) -> u16 {
    (((format & 0xf) as u16) << 12) | ((vector as u16) << 2)
}

/// Format field of a format word.
#[must_use]
pub const fn format_of(word: u16) -> u8 {
    (word >> 12) as u8
}

/// Vector number of a format word.
#[must_use]
pub const fn vector_of(word: u16) -> u8 {
    ((word >> 2) & 0xff) as u8
}

/// What `RTE` does with a format word (quirk 3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Return {
    Short,
    Long,
    /// Raise Format Error (vector 14).
    FormatError,
}

impl Return {
    #[must_use]
    pub const fn of(word: u16) -> Self {
        match format_of(word) {
            FORMAT_SHORT => Self::Short,
            FORMAT_LONG => Self::Long,
            _ => Self::FormatError,
        }
    }
}

/// Vector of an on-chip interrupt at `level` (1–7).
#[must_use]
pub const fn on_chip_vector(level: u8) -> u8 {
    VECTOR_ON_CHIP_BASE + (level & 7)
}

/// Autovector of an external interrupt at `level` (1–7).
#[must_use]
pub const fn autovector(level: u8) -> u8 {
    VECTOR_AUTOVECTOR_BASE + (level & 7)
}

/// The words of a short frame, in stack order from the lowest address.
#[must_use]
pub const fn short_frame(sr: u16, pc: u32, vector: u8) -> [u16; 4] {
    [
        sr,
        (pc >> 16) as u16,
        (pc & 0xffff) as u16,
        format_word(FORMAT_SHORT, vector),
    ]
}

/// The documented fields of a long frame. The three internal words are not
/// documented ([U-4600]) and are supplied by the caller.
///
/// [U-4600]: ../../../docs/unknowns/U-4600-cdi-scc68070-long-frame-internals.md
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LongFrame {
    pub sr: u16,
    pub pc: u32,
    pub vector: u8,
    pub ssw: u16,
    pub movem_mask: u16,
    pub internal_a: [u16; 2],
    pub write_data: u32,
    pub fault_address: u32,
    pub read_data: u32,
    pub ir: u16,
    pub irc: u16,
    pub internal_b: u16,
}

impl LongFrame {
    /// The seventeen words in stack order from the lowest address.
    #[must_use]
    pub const fn words(&self) -> [u16; 17] {
        [
            self.sr,
            (self.pc >> 16) as u16,
            (self.pc & 0xffff) as u16,
            format_word(FORMAT_LONG, self.vector),
            self.ssw,
            self.movem_mask,
            self.internal_a[0],
            self.internal_a[1],
            (self.write_data >> 16) as u16,
            (self.write_data & 0xffff) as u16,
            (self.fault_address >> 16) as u16,
            (self.fault_address & 0xffff) as u16,
            (self.read_data >> 16) as u16,
            (self.read_data & 0xffff) as u16,
            self.ir,
            self.irc,
            self.internal_b,
        ]
    }

    /// True when `RTE` reruns the faulted bus cycle.
    #[must_use]
    pub const fn reruns(&self) -> bool {
        self.ssw & SSW_RR == 0
    }
}
