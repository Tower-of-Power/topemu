// SPDX-License-Identifier: MPL-2.0
//! The SCU's programmable DSP: state and instruction decode.
//!
//! ## Overview
//!
//! A 32-bit fixed-point processor with 256 words of program RAM and four
//! pages of 64 words of data RAM. It has no stack; one address register
//! (`TOP`) and a loop counter (`LOP`) give loops. Official \[1].
//!
//! Registers: `PC` (8 bits), `TOP` (8), `LOP` (12), `CT0`..`CT3` (6 bits,
//! one data pointer per RAM page), `RX` and `RY` (32, multiplier inputs),
//! `P` (48, written by the multiplier or loaded), `AC` (48, accumulator),
//! `RA0` and `WA0` (bus addresses for the DMA instruction), and the flags
//! S, Z, C, V, T0 (a DMA instruction is running), E (ended) and EX
//! (executing). Official \[1].
//!
//! ## Instruction formats
//!
//! Bits 31..30 select the class. Official \[1] pp. 91..158 for every field
//! below. The corrections of \[2] are not applied yet (U-4832).
//!
//! ```text
//! 00  operation   29..26 ALU   25..20 X-bus   19..14 Y-bus   13..0 D1-bus
//! 10  MVI         29..26 destination   25 conditional
//!                 unconditional: 24..0 signed immediate
//!                 conditional:   24..19 condition, 18..0 signed immediate
//! 1100  DMA       17..15 address add   14 hold   13 count from RAM
//!                 12 direction (0 bus to RAM, 1 RAM to bus)
//!                 10..8 RAM (0..3 page, 4 program RAM)   7..0 count / source
//! 1101  JMP       25 conditional   24..19 condition   7..0 address
//! 1110  loop      27: 0 BTM (loop to TOP while LOP is not zero), 1 LPS
//!                 (repeat the next instruction)
//! 1111  end       27: 0 END, 1 ENDI (end and raise the DSP end interrupt)
//!
//! ALU     0 NOP  1 AND  2 OR  3 XOR  4 ADD  5 SUB  6 AD2 (48-bit P + AC)
//!         8 SR   9 RR   A SL  B RL   F RL8
//! X-bus   25      MOV [s],X
//!         24..23  2 MOV MUL,P   3 MOV [s],P
//!         22..20  source s
//! Y-bus   19      MOV [s],Y
//!         18..17  1 CLR A   2 MOV ALU,A   3 MOV [s],A
//!         16..14  source s
//! source  bit 2: increment the page counter afterwards; bits 1..0: RAM page
//! D1-bus  13..12  1 MOV SImm,[d] (7..0 signed)   3 MOV [s],[d] (3..0 source)
//!         11..8   destination d
//! D1 destination  0..3 MC0..MC3  4 RX  5 PL  6 RA0  7 WA0  A LOP  B TOP
//!                 C..F CT0..CT3
//! D1 source       0..3 M0..M3  4..7 MC0..MC3  9 ALL (ALU low)  A ALH (ALU high)
//! MVI destination 0..3 MC0..MC3  4 RX  5 PL  6 RA0  7 WA0  A LOP  C PC
//!                 A move to PC first copies PC to TOP (a subroutine call).
//! condition       bit 5: 1 = true when a selected flag is set, 0 = when clear
//!                 bit 3 T0, bit 2 C, bit 1 S, bit 0 Z
//! ```
//!
//! ## Control port (PPAF)
//!
//! ```text
//! 26 PR  release a pause      25 EP  pause
//! 23 T0  22 S  21 Z  20 C  19 V  18 E   (read)
//! 17 ES  execute one step     16 EX  run / stop
//! 15 LE  load the program counter from bits 7..0
//! ```
//!
//! Official \[1] pp. 51..52. A read clears V and E, and reports EX clear while
//! paused (R-07 M8/Y6/F4 consensus \[3]). Pause commands (EP with precedence
//! over PR) preserve execution state and bypass EX/ES updates (R-07 M8/Y6/F4);
//! ES steps and LE loads PC only when not actively running. While running, PPD
//! and PDD writes are ignored, PDD reads return all ones without advancing PDA,
//! and PDA still updates (official \[1] pp. 53..54, R-07 M8/Y6 \[3]).
//!
//! ## Execution
//!
//! See the [`exec`](super::exec) module.
//!
//! ## Known unknowns
//!
//! - U-4832: cases of parallel execution, undefined words and control-port
//!   writes that \[1] leaves open.
//!
//! ## References
//!
//! 1. Sega, *SCU User's Manual*, third version, DSP chapter.
//! 2. Sega, *SCU Final Specifications* technical bulletin.
//! 3. Tower of Power, `docs/research/saturn/scu.md` (R-07).

use top_state::pod_struct;

/// Words of program RAM.
pub const PROGRAM_WORDS: usize = 256;
/// Data RAM pages.
pub const DATA_PAGES: usize = 4;
/// Words per data RAM page.
pub const PAGE_WORDS: usize = 64;
/// Width mask of `P`, `AC` and the ALU result.
pub const WIDE_MASK: u64 = 0xFFFF_FFFF_FFFF;

/// Control port bits.
pub mod control {
    pub const PAUSE_RELEASE: u32 = 1 << 26;
    pub const PAUSE: u32 = 1 << 25;
    pub const T0: u32 = 1 << 23;
    pub const S: u32 = 1 << 22;
    pub const Z: u32 = 1 << 21;
    pub const C: u32 = 1 << 20;
    pub const V: u32 = 1 << 19;
    pub const E: u32 = 1 << 18;
    pub const STEP: u32 = 1 << 17;
    pub const EXECUTE: u32 = 1 << 16;
    pub const LOAD: u32 = 1 << 15;
    /// The flags a read returns.
    pub const FLAGS: u32 = T0 | S | Z | C | V | E | EXECUTE;
}

/// Complete DSP state.
#[allow(clippy::struct_excessive_bools, reason = "independent flags")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DspState {
    pub program: [u32; PROGRAM_WORDS],
    pub data: [[u32; PAGE_WORDS]; DATA_PAGES],
    pub pc: u8,
    pub top: u8,
    /// 12 bits.
    pub lop: u16,
    /// 6 bits each.
    pub ct: [u8; DATA_PAGES],
    pub rx: u32,
    pub ry: u32,
    /// 48 bits.
    pub p: u64,
    /// 48 bits.
    pub ac: u64,
    pub ra0: u32,
    pub wa0: u32,
    /// The bits of [`control::FLAGS`].
    pub flags: u32,
    pub paused: bool,
    /// A single step was requested and has not run yet.
    pub step: bool,
    /// PDA: bits 7..6 page, bits 5..0 word.
    pub data_address: u8,
    /// A taken jump waits for the instruction after it to run.
    pub branch: bool,
    /// Where the waiting jump goes.
    pub branch_target: u8,
    /// The next instruction repeats while `lop` is not zero (LPS).
    pub repeat: bool,
    /// The DMA instruction in progress; valid while T0 is set.
    pub transfer: Transfer,
}

pod_struct!(DspState {
    1 => program: [u32; PROGRAM_WORDS],
    2 => data: [[u32; PAGE_WORDS]; DATA_PAGES],
    3 => pc: u8,
    4 => top: u8,
    5 => lop: u16,
    6 => ct: [u8; DATA_PAGES],
    7 => rx: u32,
    8 => ry: u32,
    9 => p: u64,
    10 => ac: u64,
    11 => ra0: u32,
    12 => wa0: u32,
    13 => flags: u32,
    14 => paused: bool,
    15 => step: bool,
    16 => data_address: u8,
    17 => branch: bool,
    18 => branch_target: u8,
    19 => repeat: bool,
    20 => transfer: Transfer,
});

/// The state of a DMA instruction. The board moves the data, one long word
/// at a time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Transfer {
    /// Bus address in long words.
    pub address: u32,
    /// Long words added to the address after each word.
    pub add: u8,
    /// Leave `RA0` or `WA0` at the start address.
    pub hold: bool,
    /// The direction: RAM to bus, otherwise bus to RAM.
    pub to_bus: bool,
    /// Data RAM page 0..=3, or 4 for program RAM.
    pub ram: u8,
    /// Next program RAM word, when `ram` is 4.
    pub program_word: u8,
    /// Long words still to move, 0..=256.
    pub remaining: u16,
}

pod_struct!(Transfer {
    1 => address: u32,
    2 => add: u8,
    3 => hold: bool,
    4 => to_bus: bool,
    5 => ram: u8,
    6 => program_word: u8,
    7 => remaining: u16,
});

impl DspState {
    /// Stopped, with cleared RAM. Whether the RAMs are cleared by reset is
    /// not documented; software loads them before use.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            program: [0; PROGRAM_WORDS],
            data: [[0; PAGE_WORDS]; DATA_PAGES],
            pc: 0,
            top: 0,
            lop: 0,
            ct: [0; DATA_PAGES],
            rx: 0,
            ry: 0,
            p: 0,
            ac: 0,
            ra0: 0,
            wa0: 0,
            flags: 0,
            paused: false,
            step: false,
            data_address: 0,
            branch: false,
            branch_target: 0,
            repeat: false,
            transfer: Transfer {
                address: 0,
                add: 0,
                hold: false,
                to_bus: false,
                ram: 0,
                program_word: 0,
                remaining: 0,
            },
        }
    }

    #[must_use]
    pub const fn executing(&self) -> bool {
        self.flags & control::EXECUTE != 0
    }

    /// Whether the DSP is actively executing instructions (EX set and not paused).
    #[must_use]
    pub const fn running(&self) -> bool {
        self.executing() && !self.paused
    }

    /// Value of the control port without clearing V and E, for passive
    /// debugger inspection. Reports EX clear while paused (R-07 consensus).
    #[must_use]
    pub const fn control_peek(&self) -> u32 {
        let mut flags = self.flags & control::FLAGS;
        if self.paused {
            flags &= !control::EXECUTE;
        }
        flags | self.pc as u32
    }

    /// Value of the control port: flags and the program counter. The read
    /// clears V and E, official \[1] pp. 51..52, so this is a bus read,
    /// never a debugger peek. Reports EX clear while paused (R-07 consensus).
    pub fn control_read(&mut self) -> u32 {
        let value = self.control_peek();
        self.flags &= !(control::V | control::E);
        value
    }

    /// Write to the control port. EP takes precedence over PR and pause
    /// commands bypass the EX/ES update while preserving execution state
    /// (R-07 M8/Y6/F4 \[3]). ES and LE require the DSP not to be running
    /// unpaused (official \[1] pp. 51..52, U-4832).
    pub fn control_write(&mut self, value: u32) {
        let was_running = self.running();
        if value & control::PAUSE != 0 {
            if self.executing() {
                self.paused = true;
            }
        } else if value & control::PAUSE_RELEASE != 0 {
            if self.executing() {
                self.paused = false;
            }
        } else if value & control::EXECUTE != 0 {
            self.flags |= control::EXECUTE;
            self.paused = false;
            self.step = false;
        } else {
            self.flags &= !control::EXECUTE;
            self.paused = false;
            self.step = !was_running && value & control::STEP != 0;
        }
        if !was_running && value & control::LOAD != 0 {
            self.pc = value.to_be_bytes()[3];
            self.branch = false;
            self.repeat = false;
        }
    }

    /// Write to the program RAM port: stores at the program counter and
    /// advances it. Ignored while the DSP is running (official \[1] p. 53,
    /// R-07 \[3]).
    pub fn program_port_write(&mut self, value: u32) {
        if self.running() {
            return;
        }
        self.program[usize::from(self.pc)] = value;
        self.pc = self.pc.wrapping_add(1);
    }

    pub fn data_address_write(&mut self, value: u32) {
        self.data_address = value.to_be_bytes()[3];
    }

    /// Write to the data RAM port: stores at the data address and advances it.
    /// Ignored while the DSP is running (official \[1] p. 54, R-07 \[3]).
    pub fn data_port_write(&mut self, value: u32) {
        if self.running() {
            return;
        }
        let (page, word) = self.data_cell();
        self.data[page][word] = value;
        self.data_address = self.data_address.wrapping_add(1);
    }

    /// Passive read of the data RAM port without advancing the data address.
    /// Returns all ones while the DSP is running (official \[1] p. 54, R-07 \[3]).
    #[must_use]
    pub fn data_port_peek(&self) -> u32 {
        if self.running() {
            return u32::MAX;
        }
        let (page, word) = self.data_cell();
        self.data[page][word]
    }

    /// Read of the data RAM port: returns the addressed word and advances
    /// the data address. Returns all ones without advancing the address while
    /// the DSP is running (official \[1] p. 54, R-07 \[3]).
    pub fn data_port_read(&mut self) -> u32 {
        if self.running() {
            return u32::MAX;
        }
        let value = self.data_port_peek();
        self.data_address = self.data_address.wrapping_add(1);
        value
    }

    fn data_cell(&self) -> (usize, usize) {
        (
            usize::from(self.data_address >> 6),
            usize::from(self.data_address & 0x3F),
        )
    }
}

/// ALU operation of an operation command.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Alu {
    Nop,
    And,
    Or,
    Xor,
    Add,
    Sub,
    /// 48-bit `P + AC`.
    Ad2,
    /// Shift right, sign kept.
    Sr,
    /// Rotate right.
    Rr,
    /// Shift left.
    Sl,
    /// Rotate left.
    Rl,
    /// Rotate left by eight.
    Rl8,
    /// A code \[1] does not define (7, C, D, E).
    Undefined(u8),
}

/// A data RAM operand of the X-bus and Y-bus fields.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ram {
    /// Page 0..=3.
    pub page: u8,
    /// Increment the page counter after the instruction.
    pub increment: bool,
}

/// What the X-bus field loads into `P`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PLoad {
    None,
    /// The product `RX * RY`.
    Multiplier,
    /// The X-bus source, sign-extended.
    Source,
}

/// What the Y-bus field does to `AC`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ALoad {
    None,
    Clear,
    Alu,
    /// The Y-bus source, sign-extended.
    Source,
}

/// Destination of the D1-bus field and of MVI.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Destination {
    /// Data RAM page 0..=3 at its counter, which is then incremented.
    Mc(u8),
    Rx,
    Pl,
    Ra0,
    Wa0,
    Lop,
    Top,
    /// Page counter 0..=3.
    Ct(u8),
    /// MVI only. The move copies the program counter to `TOP` first.
    Pc,
    /// A code \[1] does not define.
    Undefined(u8),
}

/// Source of a D1-bus register move.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum D1Source {
    Ram(Ram),
    /// ALU result, low 32 bits.
    AluLow,
    /// ALU result, bits 47..16.
    AluHigh,
    /// A code \[1] does not define.
    Undefined(u8),
}

/// The D1-bus field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum D1 {
    None,
    Immediate {
        destination: Destination,
        value: i8,
    },
    Move {
        destination: Destination,
        source: D1Source,
    },
    /// Code 2 of bits 13..12, which \[1] does not define.
    Undefined,
}

/// A condition of MVI and JMP.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Condition {
    /// Selected flags: bit 3 T0, bit 2 C, bit 1 S, bit 0 Z.
    pub flags: u8,
    /// True when a selected flag is set; otherwise when all are clear.
    pub when_set: bool,
}

/// The RAM operand of a DMA instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DmaRam {
    /// Data RAM page 0..=3 at its counter.
    Page(u8),
    /// Program RAM (destination only).
    Program,
    /// A code \[1] does not define.
    Undefined(u8),
}

/// Transfer count of a DMA instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DmaCount {
    Immediate(u8),
    Ram(Ram),
}

/// One decoded instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Instruction {
    Operation {
        alu: Alu,
        /// `MOV [s],X`.
        load_x: bool,
        p: PLoad,
        x_source: Ram,
        /// `MOV [s],Y`.
        load_y: bool,
        a: ALoad,
        y_source: Ram,
        d1: D1,
    },
    LoadImmediate {
        destination: Destination,
        condition: Option<Condition>,
        value: i32,
    },
    Dma {
        /// The raw three-bit address add field.
        add: u8,
        /// Leave `RA0` / `WA0` unchanged afterwards.
        hold: bool,
        to_bus: bool,
        ram: DmaRam,
        count: DmaCount,
    },
    Jump {
        condition: Option<Condition>,
        address: u8,
    },
    /// BTM.
    LoopBottom,
    /// LPS.
    LoopSingle,
    End {
        interrupt: bool,
    },
    /// Class `01`, which \[1] does not define (U-4832).
    Undefined(u32),
}

const fn field(word: u32, low: u32, width: u32) -> u32 {
    (word >> low) & ((1 << width) - 1)
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "callers pass fields of at most eight bits"
)]
const fn field8(word: u32, low: u32, width: u32) -> u8 {
    field(word, low, width) as u8
}

#[allow(
    clippy::cast_possible_wrap,
    reason = "reinterpreting the shifted field as signed is the intent"
)]
const fn signed(word: u32, width: u32) -> i32 {
    let shift = 32 - width;
    ((word << shift) as i32) >> shift
}

const fn ram(code: u8) -> Ram {
    Ram {
        page: code & 3,
        increment: code & 4 != 0,
    }
}

const fn destination(code: u8) -> Destination {
    match code {
        0..=3 => Destination::Mc(code),
        4 => Destination::Rx,
        5 => Destination::Pl,
        6 => Destination::Ra0,
        7 => Destination::Wa0,
        10 => Destination::Lop,
        11 => Destination::Top,
        12..=15 => Destination::Ct(code & 3),
        _ => Destination::Undefined(code),
    }
}

const fn condition(word: u32) -> Option<Condition> {
    if word & (1 << 25) == 0 {
        None
    } else {
        Some(Condition {
            flags: field8(word, 19, 4),
            when_set: word & (1 << 24) != 0,
        })
    }
}

const fn decode_operation(word: u32) -> Instruction {
    let alu = match field8(word, 26, 4) {
        0 => Alu::Nop,
        1 => Alu::And,
        2 => Alu::Or,
        3 => Alu::Xor,
        4 => Alu::Add,
        5 => Alu::Sub,
        6 => Alu::Ad2,
        8 => Alu::Sr,
        9 => Alu::Rr,
        10 => Alu::Sl,
        11 => Alu::Rl,
        15 => Alu::Rl8,
        code => Alu::Undefined(code),
    };
    let p = match field(word, 23, 2) {
        2 => PLoad::Multiplier,
        3 => PLoad::Source,
        _ => PLoad::None,
    };
    let a = match field(word, 17, 2) {
        1 => ALoad::Clear,
        2 => ALoad::Alu,
        3 => ALoad::Source,
        _ => ALoad::None,
    };
    let target = destination(field8(word, 8, 4));
    let d1 = match field(word, 12, 2) {
        0 => D1::None,
        1 => D1::Immediate {
            destination: target,
            value: i8::from_be_bytes([word.to_be_bytes()[3]]),
        },
        3 => D1::Move {
            destination: target,
            source: match field8(word, 0, 4) {
                code @ 0..=7 => D1Source::Ram(ram(code)),
                9 => D1Source::AluLow,
                10 => D1Source::AluHigh,
                code => D1Source::Undefined(code),
            },
        },
        _ => D1::Undefined,
    };
    Instruction::Operation {
        alu,
        load_x: word & (1 << 25) != 0,
        p,
        x_source: ram(field8(word, 20, 3)),
        load_y: word & (1 << 19) != 0,
        a,
        y_source: ram(field8(word, 14, 3)),
        d1,
    }
}

const fn decode_load_immediate(word: u32) -> Instruction {
    let target = match field8(word, 26, 4) {
        12 => Destination::Pc,
        code @ (11 | 13..=15) => Destination::Undefined(code),
        code => destination(code),
    };
    let predicate = condition(word);
    Instruction::LoadImmediate {
        destination: target,
        condition: predicate,
        value: if predicate.is_some() {
            signed(word, 19)
        } else {
            signed(word, 25)
        },
    }
}

const fn decode_control(word: u32) -> Instruction {
    match field(word, 28, 2) {
        0 => Instruction::Dma {
            add: field8(word, 15, 3),
            hold: word & (1 << 14) != 0,
            to_bus: word & (1 << 12) != 0,
            ram: match field8(word, 8, 3) {
                code @ 0..=3 => DmaRam::Page(code),
                4 => DmaRam::Program,
                code => DmaRam::Undefined(code),
            },
            count: if word & (1 << 13) == 0 {
                DmaCount::Immediate(field8(word, 0, 8))
            } else {
                DmaCount::Ram(ram(field8(word, 0, 3)))
            },
        },
        1 => Instruction::Jump {
            condition: condition(word),
            address: field8(word, 0, 8),
        },
        2 => {
            if word & (1 << 27) == 0 {
                Instruction::LoopBottom
            } else {
                Instruction::LoopSingle
            }
        }
        _ => Instruction::End {
            interrupt: word & (1 << 27) != 0,
        },
    }
}

/// Decode one program word.
#[must_use]
pub const fn decode(word: u32) -> Instruction {
    match word >> 30 {
        0 => decode_operation(word),
        2 => decode_load_immediate(word),
        3 => decode_control(word),
        _ => Instruction::Undefined(word),
    }
}
