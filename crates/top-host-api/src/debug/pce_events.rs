// SPDX-License-Identifier: MPL-2.0
//! Owned PC Engine line × dot event snapshots (#603).
//!
//! A position is the VCE line and the master clock within it. The capture
//! reads retained board facts only, so it never changes emulation.

use alloc::{sync::Arc, vec::Vec};

/// Master clocks in one line, the horizontal axis of the viewer.
pub const PCE_EVENT_LINE_CLOCKS: u16 = 1365;
/// Retained observations per field. Additional ones count toward `lost`.
pub const MAX_PCE_FIELD_EVENTS: usize = 32_768;

/// The chip whose port a CPU write strobed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PceEventChip {
    Vdc,
    Vce,
    Psg,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PceEventKind {
    /// A CPU write strobe. `port` is the offset in the chip's I/O page, or the
    /// port of an `ST0`, `ST1` or `ST2` store when `st` is set.
    Write {
        chip: PceEventChip,
        port: u8,
        st: bool,
        value: u8,
    },
    /// VDC status bits newly latched. `chip` is 0 or 1.
    VdcStatus {
        chip: u8,
        status: u8,
    },
    /// An interrupt input changed: bit 0 IRQ2, bit 1 IRQ1, bit 2 NMI.
    IrqLine {
        mask: u8,
        asserted: bool,
    },
    /// The timer interrupt request latch changed.
    TimerIrq {
        asserted: bool,
    },
    /// The CPU fetched an interrupt vector.
    Handler {
        vector: u16,
        target: u16,
    },
    /// One word of a SATB or VRAM transfer.
    VideoDma {
        chip: Option<u8>,
        satb: bool,
        address: u16,
        word: u16,
    },
    /// A byte landed in ADPCM RAM, from the CPU port or the CD transfer.
    AdpcmWrite {
        address: u16,
        data: u8,
    },
    CdSector {
        lba: u32,
        audio: bool,
    },
    AdpcmNibble {
        address: u16,
        nibble: u8,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceEvent {
    pub line: u16,
    /// Master clocks from the start of the line.
    pub h: u16,
    /// The instruction that was running, when one had started.
    pub pc: Option<u16>,
    pub kind: PceEventKind,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PceEventField {
    pub index: u64,
    /// The field was captured from its first line to its last.
    pub complete: bool,
    pub lost: u32,
    pub events: Arc<Vec<PceEvent>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PceEventsView {
    /// Changes when the history is dropped.
    pub epoch: u64,
    /// The machine has two VDCs and a VPC, which changes the port layout.
    pub supergrafx: bool,
    /// Oldest first, with the open field last.
    pub fields: Vec<PceEventField>,
}
