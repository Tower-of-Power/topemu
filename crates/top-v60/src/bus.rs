// SPDX-License-Identifier: MPL-2.0
//! Little-endian external cycles and transfer assembly (crate notes 1, 5).

use crate::{Phase, State};
use top_state::pod_struct;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Fetch,
    Read,
    Write,
    IoRead,
    IoWrite,
    Acknowledge,
}

/// Aligned external byte address. Bit n in `enables` selects address+n,
/// bits 8n..8n+7 of `data` or the read response. Inactive write lanes are zero.
/// Acknowledge has no address and returns the source on the low byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cycle {
    pub kind: Kind,
    pub address: u32,
    pub enables: u8,
    pub data: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reply {
    /// No side effect, including on an interrupt controller or a FIFO.
    Wait,
    /// Read lanes or acknowledge byte. Ignored for writes.
    Ready(u32),
}

pub trait Bus {
    fn cycle(&mut self, request: Cycle) -> Reply;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Transfer {
    pub address: u32,
    pub data: u64,
    pub bytes: u8,
    pub done: u8,
}

impl Transfer {
    pub const IDLE: Self = Self {
        address: 0,
        data: 0,
        bytes: 0,
        done: 0,
    };
}

pod_struct!(Transfer {
    1 => address: u32,
    2 => data: u64,
    3 => bytes: u8 => 0..9,
    4 => done: u8 => 0..8,
});

impl Phase {
    pub(super) fn kind(self) -> Option<Kind> {
        Some(match self {
            Self::Idle | Self::Stopped => return None,
            Self::Opcode
            | Self::Format
            | Self::Branch
            | Self::LoopReg
            | Self::Mode
            | Self::Indexed
            | Self::Literal
            | Self::Disp
            | Self::Indirect
            | Self::Double
            | Self::Outer
            | Self::Length => Kind::Fetch,
            Self::Write
            | Self::Swap
            | Self::Call
            | Self::Link
            | Self::PushMask
            | Self::Detail
            | Self::Code
            | Self::SavePsw
            | Self::SavePc
            | Self::StringWrite => Kind::Write,
            Self::Ack => Kind::Acknowledge,
            Self::Input => Kind::IoRead,
            Self::Output => Kind::IoWrite,
            _ => Kind::Read,
        })
    }
}

impl State {
    pub(super) fn request(&mut self, phase: Phase, address: u32, bytes: u8, data: u64) {
        self.flight.phase = phase;
        self.flight.bus = Transfer {
            address,
            bytes,
            data,
            done: 0,
        };
    }

    pub(super) fn fetch(&mut self, phase: Phase, bytes: u8) {
        self.request(phase, self.flight.next, bytes, 0);
        self.flight.next = self.flight.next.wrapping_add(u32::from(bytes));
    }

    pub(super) fn pins(&self, kind: Kind) -> (u32, u32) {
        if self.variant.memory_bus().0 == 32 && !matches!(kind, Kind::IoRead | Kind::IoWrite) {
            (4, u32::MAX)
        } else {
            (2, 0xff_ffff)
        }
    }

    pub(super) fn cycle(&self) -> Option<Cycle> {
        let kind = self.flight.phase.kind()?;
        let (width, mask) = self.pins(kind);
        let transfer = self.flight.bus;
        let byte = transfer.address.wrapping_add(u32::from(transfer.done)) & mask;
        let lane = byte % width;
        let count = (width - lane).min(u32::from(transfer.bytes - transfer.done));
        let enables = (((1 << count) - 1) << lane) as u8;
        let data = if matches!(kind, Kind::Write | Kind::IoWrite) {
            let part = transfer.data >> (8 * transfer.done);
            ((part & ((1_u64 << (8 * count)) - 1)) << (8 * lane)) as u32
        } else {
            0
        };
        Some(Cycle {
            kind,
            address: byte - lane,
            enables,
            data,
        })
    }

    pub(super) fn accept(&mut self, cycle: Cycle, data: u32) -> bool {
        let transfer = &mut self.flight.bus;
        let count = cycle.enables.count_ones();
        if !matches!(cycle.kind, Kind::Write | Kind::IoWrite) {
            let part = u64::from(data >> (8 * cycle.enables.trailing_zeros()));
            transfer.data |= (part & ((1_u64 << (8 * count)) - 1)) << (8 * transfer.done);
        }
        transfer.done += count as u8;
        transfer.done == transfer.bytes
    }
}
