// SPDX-License-Identifier: MPL-2.0
//! Serial 32X observation records. All times are absolute MD reference ticks.

use crate::{Exec, Execution, Resource, exec::Pass};

/// Equal minima retain all possible initiators and non-master causes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Bound {
    pub edge: u64,
    pub causes: u16,
}

impl Bound {
    pub const UNBOUNDED: Self = Self {
        edge: u64::MAX,
        causes: 0,
    };
    pub const DEVICE: u16 = 1 << 8;
    pub const HOST: u16 = 1 << 9;
    pub const COMM: u16 = 1 << 10;
    pub const PAIR: u16 = 1 << 11;
    /// A granted cycle's pending effect. The initiator's bit is set with it.
    pub const EFFECT: u16 = 1 << 12;
    /// An MD interrupt acknowledge or reset line deadline.
    pub const LINE: u16 = 1 << 13;

    /// Cartridge readiness or release at the serial adapter.
    pub const CART: u16 = 1 << 14;
    /// A CPU-fed FIFO effect or a receiving DMAC pin sample.
    pub const FIFO: u16 = 1 << 15;

    pub fn include(&mut self, edge: u64, cause: u16) {
        if edge < self.edge {
            *self = Self {
                edge,
                causes: cause,
            };
        } else if edge == self.edge && edge != u64::MAX {
            self.causes |= cause;
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mark {
    M(Bound),
    MChanges(Bound),
    X(Bound),
    Start {
        master: u8,
        banked: bool,
        resource: Resource,
        end: Option<u64>,
    },
    Step(u8),
    Retired {
        master: u8,
        count: u64,
    },
    Entry {
        x: bool,
    },
    External(u8),
    Dots {
        count: u64,
        period: u16,
    },
    Fm {
        count: u64,
        period: u16,
    },
    Wait(u8),
    Dormant(u8),
    Wake(u8),
    Reply(u8),
    Device,
    Host,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Measurement {
    pub edge: u64,
    pub mark: Mark,
}

/// A committed ADR-0005 delivery cut, or a requested partial final field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameBoundary {
    pub index: u64,
    pub start: u64,
    pub end: u64,
    pub complete: bool,
    pub state_hash: crate::StateHash,
}

/// Work on the serial Mega CD boundary. Each mark retains its local time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CdWork {
    Compare,
    Resolver,
    MainPost,
    SubCycle,
    SubInstruction,
    StampRead,
    StampWrite,
    StampWait,
    StampDot,
    DriveEvent,
    Sector,
    AudioPair,
    CdcStrobe,
    CdcWait,
    CdcEffect,
    PcmFrame,
    PcmFetch,
    PcmAccess,
    PcmDma,
}

impl<X: Exec> Execution<'_, X> {
    pub(crate) fn measure(&mut self, edge: u64, mark: Mark) {
        // Only ordinary runs publish: a debugger pass can be discarded.
        if X::MEASURE && self.pass() == Pass::Run {
            self.policy_mut().measurement(Measurement { edge, mark });
        }
    }
}
