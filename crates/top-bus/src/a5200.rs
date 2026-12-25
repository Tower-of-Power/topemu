// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 observations at the board's opening and transfer edges.

use top_time::Time;

use crate::CycleBacking;

/// Backing tags use the shared 6502 logger's ROM, secondary storage and RAM order.
pub const ROM_BACKING: u8 = 0;
pub const BIOS_BACKING: u8 = 1;
pub const RAM_BACKING: u8 = 2;

/// A physical ANTIC coordinate in CPU slots.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Position {
    pub frame: u64,
    pub scanline: u16,
    pub cycle: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Owner {
    Cpu,
    Refresh,
    DisplayList,
    Lms,
    CharacterName,
    CharacterData,
    /// Both character phases share one strobe and one address on the bus.
    CharacterNameAndData,
    Playfield,
    PlayerMissile,
    Wsync,
    Idle,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Interrupt {
    Dli,
    Vbi,
    /// An NMI latched before observation began.
    Nmi,
    Pokey,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Chip {
    Antic,
    Gtia,
    Pokey,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Detail {
    /// Primary owner at the slot opening. A second strobe has its own read record.
    Slot {
        owner: Owner,
    },
    Read {
        owner: Owner,
        address: u16,
        value: u8,
    },
    Write {
        address: u16,
        value: u8,
        register: Option<(Chip, u8)>,
    },
    Bank {
        address: u16,
        before: [u8; 2],
        after: [u8; 2],
    },
    NmiEdge {
        source: Interrupt,
        already_pending: bool,
    },
    NmiAccepted,
    InterruptEntry {
        source: Interrupt,
        pc: u16,
    },
    Reset,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Event {
    pub at: Time,
    pub position: Position,
    pub detail: Detail,
}

/// The CPU's purpose for a completed transfer, independent of how the board decodes it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessRole {
    Opcode,
    Operand,
    Data,
    Dummy,
    StackPush,
    StackPull,
    Vector,
}

/// Why a completed write reached no writable device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IgnoredWrite {
    ReadOnly,
    EmptyCartridgeSlot,
}

/// Borrowed operands at a probe. Peeking never drives the bus.
pub struct Context<P> {
    pub position: Position,
    /// PC, A, X, Y, S, P.
    pub registers: [u16; 6],
    pub peek: P,
    /// Vector actually taken on a handler-entry probe. BRK/reset do not set it.
    pub interrupt: Option<Interrupt>,
    pub returning: bool,
    /// Cartridge bank and payload offset mapped at the instruction an `Insn`
    /// probe names. `None` for other probes and outside the cartridge.
    pub window: Option<(u8, u32)>,
    pub access_role: Option<AccessRole>,
    /// Physical backing of a completed transfer, when the board supplies one.
    pub backing: Option<CycleBacking>,
    /// Disposition, when the board identifies an ignored write at its strobe.
    pub ignored_write: Option<IgnoredWrite>,
}
