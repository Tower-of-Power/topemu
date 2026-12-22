// SPDX-License-Identifier: MPL-2.0
use top_state::Pod;

use crate::Variant;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Width {
    Byte = 1,
    Word = 2,
    #[default]
    Long = 4,
    Phrase = 8,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Kind {
    #[default]
    Fetch = 0,
    Read = 1,
    Write = 2,
}

/// A logical transfer. The board owns beat decomposition, grants, wait states,
/// address decode and device effects. Bytes are packed high-address-last.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct Request {
    #[id(1)]
    pub master: Variant,
    #[id(2)]
    pub seq: u32,
    #[id(3)]
    pub kind: Kind,
    #[id(4)]
    pub width: Width,
    #[id(5)]
    pub address: u32,
    #[id(6)]
    pub data: u64,
    #[id(7)]
    pub dma: bool,
    #[id(8)]
    pub bus_hog: bool,
}

pub trait Bus {
    /// Poll a stable request at a system tick. Return None while posted or
    /// active, Some(data) once acknowledged (including writes). A replay of
    /// a pending (master, seq) must never repeat an effect. Return data in the
    /// low bits, first byte in the most significant lane of the transfer.
    fn access(&mut self, now: u64, request: Request) -> Option<u64>;

    /// Transfer to a device register inside the core's own address space
    /// (note 8), served by the local bus in this tick. The effect is final.
    fn local(&mut self, now: u64, request: Request) -> u64;
}
