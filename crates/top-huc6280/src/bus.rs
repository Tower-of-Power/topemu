// SPDX-License-Identifier: MPL-2.0
use crate::Speed;

/// Asserted (active-low) external CPU pins. The timer request is internal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lines {
    pub irq1: bool,
    pub irq2: bool,
    pub nmi: bool,
}

impl Lines {
    pub(crate) fn irq_bits(self) -> u8 {
        (u8::from(self.irq1) << 1) | u8::from(self.irq2)
    }
}

/// Access roles visible to the board and debugger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessKind {
    Opcode,
    Operand,
    Dummy,
    Data,
    Stack,
    Vector,
    ResetVector,
    BlockRead,
    BlockWrite,
    VdcStrobe,
}

/// The target actually driven by the CPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Mapped {
        logical: u16,
        physical: u32,
    },
    /// Direct ST0/1/2 bus strobe. The board decides which VDC receives it.
    VdcPort(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Read,
    Write(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    pub target: Target,
    pub kind: AccessKind,
    pub direction: Direction,
}

impl Access {
    /// Fixed video delay from specification note 12, in master clocks.
    #[must_use]
    pub const fn video_wait(self, speed: Speed) -> u32 {
        match self.target {
            Target::Mapped {
                physical: 0x1f_e000..=0x1f_e7ff,
                ..
            }
            | Target::VdcPort(_) => speed.ticks() as u32,
            Target::Mapped { .. } => 0,
        }
    }
}

/// Value driven by a read, or the board's resolved open-bus value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    Driven(u8),
    OpenBus(u8),
}

impl Read {
    pub(crate) const fn value(self) -> u8 {
        match self {
            Self::Driven(value) | Self::OpenBus(value) => value,
        }
    }
}

/// Completed access, including transfers serviced by the chip's own I/O.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub access: Access,
    pub data: u8,
    pub open_bus: bool,
}

/// Board services. Each call to `advance` must advance the entire interval in
/// CPU master clocks. Pin levels must be current when it returns. A board can
/// split CPU progress at its own events to expose shorter pin pulses.
pub trait Bus {
    fn advance(&mut self, ticks: u32);

    fn lines(&self) -> Lines {
        Lines::default()
    }

    /// Called once per external read at the effect edge.
    fn read(&mut self, access: Access) -> Read;

    /// Called once per external write. The data is in `access.direction`.
    fn write(&mut self, access: Access);

    /// Called after the nominal cycle and sample. The returned delay is
    /// charged before a read, or after a write with an extra IRQ sample.
    /// A PCE board can return `access.video_wait(speed)` here.
    fn fixed_wait(&self, _access: Access, _speed: Speed) -> u32 {
        0
    }

    /// Called immediately before the effect, after any fixed read wait.
    /// Return true to hold for three master clocks and check again. No
    /// additional maskable IRQ sample occurs during contention.
    fn contend(&self, _access: Access) -> bool {
        false
    }

    /// Decode the on-chip PSG, timer, controller port and IRQ groups.
    /// Flat physical-RAM vector harnesses can disable the decode.
    fn decode_io(&self) -> bool {
        true
    }

    /// Called at the effect edge for all accesses, including on-chip reads
    /// and writes and the two initialization reads. An access appears once.
    fn observe(&mut self, _transfer: Transfer) {}
}

/// Memory with no wait, pin or schedule effect, for [`Cpu::run_memory`].
///
/// [`Cpu::run_memory`]: crate::Cpu::run_memory
pub trait Memory {
    /// `None` refuses the access and must leave everything unchanged.
    fn load(&mut self, physical: u32) -> Option<u8>;

    /// `false` refuses the access and must leave everything unchanged.
    fn store(&mut self, physical: u32, data: u8) -> bool;
}

/// What [`Cpu::run_memory`] did.
///
/// [`Cpu::run_memory`]: crate::Cpu::run_memory
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemoryRun {
    /// Master clocks used. The last one ends a bus cycle.
    pub ticks: u32,
    /// Completed transfers.
    pub transfers: u32,
    /// The last cycle accepted (`true`) or entered (`false`) an interrupt.
    pub interrupt: Option<bool>,
}

/// Individual continuation phases are visible for scheduling and debugging.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, top_state::Pod)]
#[repr(u8)]
pub enum Phase {
    #[default]
    Start = 0,
    Nominal = 1,
    ReadWait = 2,
    Contention = 3,
    Effect = 4,
    WriteWait = 5,
    Finish = 6,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retirement {
    Instruction { pc: u16, opcode: u8 },
    Interrupt { vector: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// No access or retirement on this step.
    Pending,
    Access(Transfer),
    /// Completion of one nominal internal cycle.
    Internal,
    Retired(Retirement),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub ticks: u32,
    pub event: Event,
}
