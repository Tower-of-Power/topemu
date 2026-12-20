// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx SCB inspection data. Coordinates use the unrotated Suzy build window.

use alloc::vec::Vec;

use crate::Time;

/// Stop event kind for a completed SCB during a Lynx SCB step.
pub const LYNX_SCB_STEP_EVENT: u16 = 0x4c07;

/// A start strobe observed during a field. The chain can continue into later fields.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LynxScbLaunch {
    pub field: u64,
    pub at: Time,
    pub first_scb: u16,
    pub everon_enabled: bool,
    pub entries: Vec<LynxScbEntry>,
    pub omitted_entries: u64,
    /// Absent while the launch is pending or the engine is still processing its list.
    pub stop: Option<LynxScbStop>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LynxScbStop {
    TerminalLink,
    StopOnCurrent,
    Aborted,
    Restarted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LynxScbDisposition {
    InProgress,
    Completed,
    Skipped,
    Interrupted,
}

/// Decoded five-byte SCB prefix.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent hardware control bits.
pub struct LynxScbControl {
    pub sprctl0: u8,
    pub sprctl1: u8,
    pub sprcoll: u8,
    /// Raw hardware sprite type, 0 through 7.
    pub sprite_type: u8,
    pub bits_per_pen: u8,
    pub horizontal_flip: bool,
    pub vertical_flip: bool,
    pub totally_literal: bool,
    pub reload_depth: u8,
    pub reuse_palette: bool,
    pub skip: bool,
    pub start_left: bool,
    pub start_up: bool,
    /// Per-SCB collision disable in SPRCOLL.
    pub collision_disabled: bool,
    pub collision_id: u8,
}

/// Effective setup after size and palette retention have been applied.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxScbSetup {
    pub data: u16,
    pub hpos: i16,
    pub vpos: i16,
    /// Unsigned 8.8 scale loaded or retained at sprite setup.
    pub hsize: u16,
    pub vsize: u16,
    /// Signed 8.8 per-row transforms.
    pub stretch: i16,
    pub tilt: i16,
    pub pens: [u8; 16],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxScbRect {
    pub x: u8,
    pub y: u8,
    pub width: u8,
    pub height: u8,
}

/// Hover highlight and 4-bpp preview in the 160 by 102 build window.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LynxScbPreview {
    pub bounds: LynxScbRect,
    /// Tightly packed, row-major remapped pens, high nibble first. The last low nibble
    /// is padding if the rectangle contains an odd number of pixels.
    pub pixels: Vec<u8>,
    /// One bit per pixel, MSB first. Set for a video-writing pen (including XOR),
    /// clear for holes and transparent pens. XOR pixels show the source pen.
    pub coverage: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LynxScbTicks {
    pub setup: u64,
    /// Following a short link, a skipped prefix can restore 48 ticks here
    /// as Suzy pays that debt.
    pub offset: u64,
    pub data: u64,
    /// Master ticks of Suzy work, excluding LCD grants and time off the bus.
    pub total: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxScbCollision {
    /// Deposited maximum prior collision ID. Absent when the ID was preserved.
    pub max_id: Option<u8>,
    /// Deposited bit 7, set when no generated pixel reached the window.
    /// Absent when the launch did not request the EVERON write.
    pub everon_flag: Option<bool>,
}

/// Origin of the latest observed CPU write to a fetched SCB byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxScbWriter {
    pub address: u16,
    pub pc: u16,
    pub at: Time,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LynxScbEntry {
    pub address: u16,
    pub started_at: Time,
    pub completed_at: Option<Time>,
    pub disposition: LynxScbDisposition,
    pub stop: Option<LynxScbStop>,
    pub control: Option<LynxScbControl>,
    /// Next pointer fetched from the prefix.
    pub next: Option<u16>,
    /// Live link at completion, which software can change during an IRQ pause.
    pub completion_link: Option<u16>,
    pub setup: Option<LynxScbSetup>,
    pub preview: Option<LynxScbPreview>,
    pub collision: Option<LynxScbCollision>,
    pub ticks: LynxScbTicks,
    /// Most recent writer among the fetched SCB bytes, for code navigation.
    pub building_pc: Option<LynxScbWriter>,
    /// Write origins for individual fetched bytes, in fetch order.
    pub writers: Vec<LynxScbWriter>,
}
