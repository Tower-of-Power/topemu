// SPDX-License-Identifier: MPL-2.0
//! Retained SALLY and MARIA bus evidence.

use alloc::{string::String, vec::Vec};

use super::A7800CpuWait;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A7800CpuBusEvent {
    Grant {
        address: u16,
        write: bool,
        bank: Option<u8>,
    },
    Strobe {
        address: u16,
        value: u8,
        write: bool,
    },
    Hold {
        address: u16,
        until: u64,
        reason: A7800CpuWait,
    },
    Pins {
        irq: bool,
        nmi: bool,
        so: bool,
    },
    MariaRead {
        address: u16,
        ordinal: u16,
        value: u8,
    },
    MariaRelease,
    Dli,
    InterruptEntry {
        nmi: bool,
        latency: Option<u64>,
    },
}

pub struct A7800CpuBusRow {
    pub at: u64,
    pub event: A7800CpuBusEvent,
}

#[derive(Clone, Copy, Default)]
pub struct A7800FetchedByte {
    pub value: u8,
    pub bank: Option<u8>,
    pub payload_offset: Option<usize>,
}

pub struct A7800FetchedInstruction {
    pub at: u64,
    pub pc: u16,
    pub bytes: [Option<A7800FetchedByte>; 3],
    pub disassembly: Option<String>,
}

pub struct A7800CpuBusView {
    pub since: u64,
    pub dropped: usize,
    pub bus: Vec<A7800CpuBusRow>,
    pub instructions: Vec<A7800FetchedInstruction>,
}
