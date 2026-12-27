// SPDX-License-Identifier: MPL-2.0
//! Passive Gakken TV Boy inspection. All values belong to one exclusive cut.
//! Physical spaces start at offset zero, even when the CPU cannot see them.

use core::ops::RangeInclusive;

use crate::{AddressSpace, BeamPosition, DebugError, Probe, SourceId, Time};

pub const TVBOY_CPU: SourceId = SourceId(0);
pub const TVBOY_BUS: AddressSpace = AddressSpace(0);
pub const TVBOY_RAM: AddressSpace = AddressSpace(1);
pub const TVBOY_VRAM: AddressSpace = AddressSpace(2);
pub const TVBOY_PROGRAM: AddressSpace = AddressSpace(3);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TvBoyExecution {
    Fetch,
    Instruction(u8),
    Vector(u16),
    Waiting,
    AddressTest,
    Unassigned(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TvBoyCpu {
    pub part: &'static str,
    pub mode: u8,
    /// Live PC, advanced as instruction bytes are consumed.
    pub pc: u16,
    pub sp: u16,
    pub x: u16,
    pub d: u16,
    pub cc: u8,
    pub execution: TvBoyExecution,
    /// Oscillator phase and transfer intent before the next clock.
    pub phase: &'static str,
    pub address: u16,
    pub write: Option<u8>,
    /// External address held between falling AS and falling E.
    pub pending_address: Option<u16>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TvBoyTimer {
    pub counter: u16,
    pub tcsr: u8,
    pub compare: u16,
    pub capture: u16,
    pub u4: Option<TvBoyU4Timer>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TvBoyU4Timer {
    pub tcr1: u8,
    pub tcr2: u8,
    pub tsr: u8,
    pub compare2: u16,
    pub compare3: u16,
    pub capture2: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TvBoySci {
    pub rmcr: u8,
    pub trcsr: u8,
    pub receive: u8,
    pub transmit: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TvBoyPorts {
    /// Direction registers in P1, P2, P4 order.
    pub ddr: [u8; 3],
    /// P1 and P2 latches before the timer and SCI overrides.
    pub latches: [u8; 2],
    /// Resolved P1 and P2 register reads, including the mode straps.
    pub data: [u8; 2],
    pub p2_drive_mask: u8,
    /// Multiplexed address/data driver. None during high impedance.
    pub p3: Option<u8>,
    /// Upper address pins after pull-ups.
    pub p4: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TvBoyMapping {
    /// Fixed cartridge program and nominal 6116 window with P4 enabled.
    pub program: RangeInclusive<u16>,
    pub vram: RangeInclusive<u16>,
    pub display_latch: u16,
    pub ram_control: u8,
    /// Decoded on-chip RAM. Physical RAM remains inspectable when disabled.
    pub ram: Option<RangeInclusive<u16>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TvBoyInput {
    /// Closed contacts, bits 0..7 in A, Start/B, Pause, unused, Up, Down,
    /// Left, Right order. Selection is active low on P10 and P11.
    pub contacts: u8,
    pub action_selected: bool,
    pub stick_selected: bool,
    /// P21..24 levels before MCU output drivers take over.
    pub returns: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TvBoySample {
    pub data: u8,
    /// Bits 7..0 are INV, CSS, A/G, A/S, INT/EXT and GM2..0.
    pub pins: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TvBoyVideo {
    pub mode: &'static str,
    /// Pin layout as in [`TvBoySample`], before INV from display RAM.
    pub pins: u8,
    pub resolution: (u16, u16),
    pub dots_per_byte: u8,
    pub lines_per_row: u8,
    /// Next dot to execute and its absolute tick. Sync and blanking below
    /// reflect the preceding dot, including across a field boundary.
    pub beam: BeamPosition,
    pub dot: u16,
    pub next_dot_tick: u64,
    pub ticks_per_dot: u64,
    pub dots_per_line: u16,
    pub lines_per_field: u16,
    /// Active-low HS, FS, RP in that order. True means asserted.
    pub sync_low: [bool; 3],
    pub hblank: bool,
    pub vblank: bool,
    pub active: bool,
    pub row_base: u16,
    pub row_line: u8,
    pub address_counter: u16,
    /// The latch holds power-on values until the first fetch. Its physical
    /// offset is available from the first fetch through the active row.
    pub fetch: TvBoySample,
    pub fetch_offset: Option<u16>,
    pub shifter: TvBoySample,
    pub element_dot: u8,
    /// Presentation RGB indexed by native code (0 blanking, 1 active black).
    pub rgb: [u32; 12],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TvBoySound {
    pub gate: bool,
    pub wave: bool,
    pub gain_q24: u64,
    pub level_q24: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TvBoyView {
    pub at: Time,
    pub ticks_per_second: u64,
    pub cpu: TvBoyCpu,
    pub timer: TvBoyTimer,
    pub sci: TvBoySci,
    pub ports: TvBoyPorts,
    pub mapping: TvBoyMapping,
    pub input: TvBoyInput,
    pub video: TvBoyVideo,
    pub sound: TvBoySound,
    /// Release tick while the active-low IRQ1 pulse is asserted.
    pub irq1_release: Option<u64>,
}

pub trait TvBoyProbeExt: Probe {
    fn tvboy_view(&self) -> TvBoyView;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TvBoyCommand {}

impl TvBoyCommand {
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// # Errors
    /// No mutating commands are defined.
    pub fn apply(self, _: &mut dyn TvBoyProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
