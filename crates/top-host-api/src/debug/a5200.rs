// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 rule event selectors shared by debugger clients.

use super::RuleTrigger;

pub const A5200_NMI_DLI: u16 = 0x5200;
pub const A5200_NMI_VBI: u16 = 0x5201;
pub const A5200_IRQ_POKEY: u16 = 0x5202;
pub const A5200_NMI: u16 = 0x5203;

/// Interrupt events accepted by the Atari 5200 probe.
pub const A5200_INTERRUPTS: &[(&str, RuleTrigger)] = &[
    (
        "DLI NMI",
        RuleTrigger::Event {
            kind: A5200_NMI_DLI,
            claim: None,
        },
    ),
    (
        "VBI NMI",
        RuleTrigger::Event {
            kind: A5200_NMI_VBI,
            claim: None,
        },
    ),
    (
        "POKEY IRQ",
        RuleTrigger::Event {
            kind: A5200_IRQ_POKEY,
            claim: None,
        },
    ),
    (
        "Any NMI",
        RuleTrigger::Event {
            kind: A5200_NMI,
            claim: None,
        },
    ),
];

/// Retained costs for one interrupt source and handler address in its mapped bank.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A5200InterruptProfile {
    pub source: A5200Interrupt,
    pub entry: super::ProfileAddress,
    pub entries: u64,
    pub inclusive: super::ProfileCost,
}

use alloc::vec::Vec;
use core::ops::Range;

pub use top_bus::a5200::{
    Detail as A5200EventDetail, Interrupt as A5200Interrupt, Owner as A5200SlotOwner,
    Position as A5200Position,
};

pub const A5200_CYCLES: usize = 114;
pub const A5200_LINES: usize = 262;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct A5200DmaSlot {
    /// Absent for unobserved slots, including the remainder of an open field.
    pub owner: Option<A5200SlotOwner>,
    /// Most recent observed SALLY opcode or handler entry at this slot.
    pub pc: Option<u16>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A5200VideoEvent {
    pub position: A5200Position,
    pub detail: A5200EventDetail,
    pub pc: Option<u16>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct A5200CycleBudget {
    pub cpu: u16,
    pub observed: u16,
}

#[derive(Clone, Debug)]
pub struct A5200DmaView {
    pub frame: Option<u64>,
    /// Physical scanline-major order, then CPU cycle within the line.
    pub slots: Vec<A5200DmaSlot>,
    pub events: Vec<A5200VideoEvent>,
    pub lines: Vec<A5200CycleBudget>,
    /// DLI-edge scanlines, vertical blanking, and visible scanlines, respectively.
    /// The DLI budget is a subset of the screen budget.
    pub dli: A5200CycleBudget,
    pub vbi: A5200CycleBudget,
    pub screen: A5200CycleBudget,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct A5200DisplayInstruction {
    pub address: u16,
    pub opcode: u8,
    /// Fetched jump or LMS operand, if both bytes were observed.
    pub operand: Option<u16>,
    pub lines: Range<u16>,
    /// Index into the view's LMS snapshots, including inherited LMS addresses.
    pub memory: Option<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct A5200VideoMemory {
    pub start: u16,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct A5200DisplayPicture {
    pub top_line: u16,
    pub width: u32,
    pub height: u32,
    pub xrgb: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct A5200DisplayListView {
    pub frame: Option<u64>,
    pub instructions: Vec<A5200DisplayInstruction>,
    pub picture: Option<A5200DisplayPicture>,
    /// Raw glyphs for ANTIC modes 2–5 and 6–7.
    pub charset: [A5200VideoMemory; 2],
    /// Missiles, then players 0–3.
    pub player_missile: [A5200VideoMemory; 5],
    pub single_line: bool,
    /// Current memory from each observed LMS, in ANTIC's 4 KiB wrapping order.
    pub screen_memory: Vec<A5200VideoMemory>,
}
