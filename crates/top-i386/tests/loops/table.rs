// SPDX-License-Identifier: MPL-2.0
//! Loops whose duration was measured on a Marty.
//!
//! The ranges come from `fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`,
//! `disc5-pass-fail/c13_bus.c:12` and `:41` (`single-source (FMT)`). They count
//! ticks of the interval timer at 307.2 kHz with the processor at 16 MHz, for
//! the whole loop: its overhead is included. Code and data are in main RAM and
//! the program runs in 32-bit protected mode at level 0.
//!
//! This file is plain data without dependencies, so that a machine test can
//! include it too.

/// Ticks per second of the timer that measured the loops.
pub const TICK_HZ: u64 = 307_200;
/// Clock of the processor during the measurement.
pub const CLOCK_HZ: u64 = 16_000_000;

/// What `EDI` points to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Main RAM, at a multiple of 16.
    Ram,
    /// Video RAM through its linear window, `3E000h` behind its start: outside
    /// the picture.
    Video,
    /// The planar window at `C7D00h`.
    Planar,
    /// The system ROM at `FC0000h`.
    SystemRom,
    /// The battery RAM at `D8000h`.
    BatteryRam,
    /// The window of the PCM wave memory, bank 0.
    WaveRam,
    /// None: the loop uses no memory operand.
    Nothing,
}

/// The code of one pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// 16 copies of an instruction, 1,024 passes.
    Copies(&'static [u8]),
    /// `MOV ESI, source`, `MOV EDI, target`, `MOV ECX, count`, and this
    /// instruction, 32 passes. Both blocks are in main RAM.
    Move(&'static [u8], u32),
}

/// `DEC EBP` and `JNZ` to the start of the loop close every pass. The start is
/// at a multiple of 16.
#[derive(Clone, Copy, Debug)]
pub struct Loop {
    pub name: &'static str,
    pub shape: Shape,
    pub place: Place,
    /// Value of `DX`.
    pub port: u16,
    /// Shortest and longest accepted time in ticks.
    pub ticks: (u32, u32),
}

/// A port that no device answers.
const FREE: u16 = 0x0b70;

const fn copies(
    name: &'static str,
    code: &'static [u8],
    place: Place,
    shortest: u32,
    longest: u32,
) -> Loop {
    Loop {
        name,
        shape: Shape::Copies(code),
        place,
        port: FREE,
        ticks: (shortest, longest),
    }
}

const fn moves(name: &'static str, code: &'static [u8], count: u32, ticks: (u32, u32)) -> Loop {
    Loop {
        name,
        shape: Shape::Move(code, count),
        place: Place::Nothing,
        port: FREE,
        ticks,
    }
}

const LOAD16: &[u8] = &[0x66, 0x8b, 0x07];
const STORE16: &[u8] = &[0x66, 0x89, 0x07];
const LOAD8: &[u8] = &[0x8a, 0x07];
const IN_DX: &[u8] = &[0xec];
const OUT_DX: &[u8] = &[0xee];

pub const LOOPS: [Loop; 16] = [
    copies("NOP", &[0x90], Place::Nothing, 1170, 1250),
    copies("MOV r, r", &[0x89, 0xd8], Place::Nothing, 935, 1005),
    copies("load word", LOAD16, Place::Ram, 3050, 3250),
    copies("store word", STORE16, Place::Ram, 2290, 2435),
    copies("load doubleword", &[0x8b, 0x07], Place::Ram, 3260, 3610),
    moves("REP MOVSD, 4 KiB", &[0xf3, 0xa5], 0x400, (7780, 8270)),
    moves("REP MOVSB, 4 KiB", &[0xf3, 0xa4], 0x1000, (20700, 22000)),
    copies("JMP to the next", &[0xeb, 0], Place::Nothing, 3700, 3940),
    copies("load word, video", LOAD16, Place::Video, 3370, 3650),
    copies("store word, planar", STORE16, Place::Planar, 4880, 5190),
    copies("load word, ROM", LOAD16, Place::SystemRom, 3690, 3995),
    copies("load byte, battery", LOAD8, Place::BatteryRam, 3440, 3665),
    copies("load byte, wave", LOAD8, Place::WaveRam, 18600, 19770),
    copies(
        "store byte, wave",
        &[0x88, 0x07],
        Place::WaveRam,
        18300,
        19450,
    ),
    copies("IN AL, 30h", &[0xe4, 0x30], Place::Nothing, 4070, 4325),
    copies("IN AL, DX", IN_DX, Place::Nothing, 4320, 4630),
];

/// Pairs of loops of 16 copies that differ in the port: the wait port 006Ch and
/// the free one. The range is that of the difference in ticks.
pub const WAIT_PORT: [(&str, &[u8], (i32, i32)); 2] = [
    ("OUT DX, AL", OUT_DX, (2900, 3400)),
    ("IN AL, DX", IN_DX, (-40, 40)),
];
