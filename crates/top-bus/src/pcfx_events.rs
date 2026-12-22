// SPDX-License-Identifier: MPL-2.0
//! Passive PC-FX debugger events, outside canonical state.

use crate::Size;
use top_time::Time;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcfxChip {
    SoundBox,
    Rainbow,
    Encoder,
    VdcA,
    VdcB,
    King,
    Input,
    System,
    Irq,
    Timer,
    Aurora,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcfxDma {
    KingScsi,
    VdcAVram,
    VdcASatb,
    VdcBVram,
    VdcBSatb,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcfxSector {
    Data,
    Header,
    Audio,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcfxEventKind {
    Write {
        chip: PcfxChip,
        port: u32,
        value: u32,
        size: Size,
        address: u32,
        /// None for a timed host write.
        pc: Option<u32>,
    },
    Irq {
        lines: u8,
        level: Option<u8>,
    },
    IrqAccepted {
        code: u16,
        pc: u32,
    },
    Dma {
        initiator: PcfxDma,
        /// Word address in the destination, or in the selected KRAM page/bank.
        word: u32,
        value: u16,
        /// SCSI ACK byte lane. None for a destination write.
        ack_lane: Option<u8>,
        populated: bool,
    },
    Sector {
        kind: PcfxSector,
        lba: u32,
    },
    Microprogram {
        /// KING fetch position, signed relative to the active area.
        fetch_dot: i16,
        slot: u8,
        instruction: u16,
        word: Option<u32>,
        bank_matches: bool,
    },
    RainbowBlock {
        marker: u8,
        phase: u8,
    },
    AuroraCommand {
        opcode: u8,
        option: u8,
        words: u8,
        prefix: [u16; 4],
    },
    AuroraState {
        front: u8,
        causes: u16,
    },
    Reset,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcfxBeam {
    pub field: u64,
    pub field_start: u64,
    pub line: u16,
    /// Dot position measured from the encoder's raster-counter edge.
    pub dot: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcfxEvent {
    pub at: Time,
    pub beam: PcfxBeam,
    pub kind: PcfxEventKind,
}
