// SPDX-License-Identifier: MPL-2.0
//! Two-ended serial connectors (ADR-0093 §§1–4).
//!
//! A family owns the registers, polarity, sampling edges and shift engines.
//! These contracts operate on logical assertions on one aligned tick grid.
//!
//! 1. Sample both drives before resolving either input. A strobe is an event,
//!    even if two successive samples have the same data.
//! 2. A completed frame has already paid for its bit periods. The bench adds
//!    propagation once. Flow control cannot retract a completed byte.
//! 3. An open UART receives no events. Its endpoint resets with deasserted
//!    controls. An open synchronous input has an explicit idle level.
//!
//! The reference harness follows ADR-0040 §2.7 C1–C5. A production cable
//! uses the exchange alone (`crates/top-workbench/src/cable.rs:17-25`).
//! These are connector conventions. Device timing remains family-specific,
//! including the gaps in U-1357 and U-3402.

mod harness;
mod peer;

pub use harness::{FrameClock, Harness, TimingError};
pub use peer::{ByteStream, Read, Replay, WriteError};

#[cfg(test)]
mod tests;

/// One endpoint of an exchange. Consume edge effects in `drive` and admit
/// arrivals only at their stamped cut. Reset here means cold power-on.
pub trait Endpoint<X: Exchange> {
    fn drive(&mut self, at: u64) -> X::Drive;
    fn receive(&mut self, at: u64, input: X::Input);
    fn reset(&mut self);
}

/// Route simultaneous drives to receivers in end order, without delay.
pub trait Wire {
    fn route<T: Copy>(&self, drives: [Option<T>; 2]) -> [Option<T>; 2];
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Wiring {
    NullModem,
    Loopback,
    Open,
}

impl Wire for Wiring {
    fn route<T: Copy>(&self, [a, b]: [Option<T>; 2]) -> [Option<T>; 2] {
        match self {
            Self::NullModem => [b, a],
            Self::Loopback => [a, b],
            Self::Open => [None, None],
        }
    }
}

/// Pure connector semantics. One batch contains both ends' drives at
/// the same tick. Each receiver gets at most one event from this batch.
pub trait Exchange {
    type Drive;
    type Input;

    fn settle(&self, wire: &impl Wire, drives: [Self::Drive; 2]) -> [Option<Self::Input>; 2];
}

/// A completed byte or a control-only change, with current output levels.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Tx {
    pub byte: Option<u8>,
    pub rts: bool,
    pub dtr: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rx {
    pub byte: Option<u8>,
    pub cts: bool,
    pub dsr: bool,
}

/// Matched framing and rate. A silent end drives `None`.
#[derive(Clone, Copy, Debug)]
pub struct Uart;

impl Exchange for Uart {
    type Drive = Option<Tx>;
    type Input = Rx;

    fn settle(&self, wire: &impl Wire, drives: [Option<Tx>; 2]) -> [Option<Rx>; 2] {
        wire.route(drives).map(|event| {
            event.map(|tx| Rx {
                byte: tx.byte,
                cts: tx.rts,
                dsr: tx.dtr,
            })
        })
    }
}

/// The bit already on the data pin and whether a sampling edge occurred.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Shift {
    pub bit: bool,
    pub strobe: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum End {
    A,
    B,
}

/// Only the master's strobe clocks the wire. The master always samples
/// locally. A slave samples only when the clock reaches it.
/// An adapter receiving only changes must retain both data levels between
/// strobes. Master handoff and contention require family-specific logic.
#[derive(Clone, Copy, Debug)]
pub struct Clocked {
    pub master: End,
    pub idle: bool,
}

impl Exchange for Clocked {
    type Drive = Shift;
    type Input = bool;

    fn settle(&self, wire: &impl Wire, drives: [Shift; 2]) -> [Option<bool>; 2] {
        let master = self.master as usize;
        if !drives[master].strobe {
            return [None; 2];
        }
        let mut clock = [None; 2];
        clock[master] = Some(());
        let strobes = wire.route(clock);
        let data = wire.route(drives.map(|drive| Some(drive.bit)));
        core::array::from_fn(|end| {
            (end == master || strobes[end].is_some()).then_some(data[end].unwrap_or(self.idle))
        })
    }
}
