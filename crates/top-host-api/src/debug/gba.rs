// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance debugger data shared by host clients.

use alloc::vec::Vec;
use core::ops::RangeInclusive;

pub use top_bus::Size as GbaWatchWidth;

use crate::{AccessKind, AddressSpace, SourceId, Time};

pub const GBA_ARM: SourceId = SourceId(0x4742_4100);
pub const GBA_ARM_BUS: AddressSpace = AddressSpace(0x4742_4100);

/// Completed logical CPU transfers. Execute rules observe instruction dispatch
/// rather than speculative pipeline fetches.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbaWatch {
    pub addresses: RangeInclusive<u32>,
    pub kind: AccessKind,
    pub width: Option<GbaWatchWidth>,
    pub value: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbaSwiCall {
    pub at: Time,
    pub pc: u32,
    pub number: u8,
    pub args: [u32; 4],
    /// R0–R3 at the observed firmware return. Pending calls have no result.
    pub result: Option<[u32; 4]>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GbaSwiLog {
    pub calls: Vec<GbaSwiCall>,
    pub dropped: u64,
}

/// Live DMA registers and the current transfer cursor for one channel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GbaDmaView {
    pub source: u32,
    pub destination: u32,
    pub count: u16,
    pub control: u16,
    pub current_source: u32,
    pub current_destination: u32,
    pub remaining: u32,
    pub ready: Option<u64>,
    pub runnable: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GbaTimerView {
    pub counter: u16,
    pub reload: u16,
    pub control: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GbaPrefetchView {
    pub head: u32,
    pub fill: u32,
    pub count: u8,
    pub width: u8,
    pub remaining: u8,
    pub force_nonsequential: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GbaIoPanel {
    pub ppu: [u16; 43],
    pub line: u8,
    /// KEYINPUT and KEYCNT.
    pub keys: [u16; 2],
    /// SIOCNT and RCNT.
    pub sio: [u16; 2],
    /// `SOUNDCNT_L`, `SOUNDCNT_H`, `SOUNDCNT_X` and SOUNDBIAS.
    pub sound: [u16; 4],
    pub ie: u16,
    pub flags: u16,
    pub ime: u16,
    pub waitcnt: u16,
    pub prefetch: GbaPrefetchView,
    pub dma: [GbaDmaView; 4],
    pub dma_owner: Option<u8>,
    pub timers: [GbaTimerView; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaGraphicsRequest {
    Tiles {
        block: u8,
        depth8: bool,
        obj: bool,
        bank: u8,
    },
    Map(u8),
    Bitmap(u8),
    Sprite {
        index: u8,
        line: u8,
    },
    Palettes,
    Windows,
    Layers(u8),
}

/// Physical video storage whose halfwords the debugger can queue for editing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaVideoRegion {
    Vram,
    Oam,
}

impl GbaVideoRegion {
    /// Whether this physical byte offset starts a complete halfword.
    #[must_use]
    pub const fn contains_halfword(self, offset: u32) -> bool {
        offset & 1 == 0
            && offset
                < match self {
                    Self::Vram => 0x18000,
                    Self::Oam => 0x400,
                }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GbaGraphicsImage {
    pub width: u16,
    pub height: u16,
    pub colors: Vec<Option<u16>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GbaGraphicsView {
    pub registers: [u16; 43],
    pub raster: (u8, u16),
    pub image: Option<GbaGraphicsImage>,
    pub sprite: Option<([u16; 3], [i16; 4])>,
    pub object_cost: Option<(u16, u16)>,
    pub obj_tile_base: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaRasterEventKind {
    IoWrite {
        pc: Option<u32>,
        address: u32,
        value: u32,
    },
    Dma {
        channel: u8,
        address: u32,
        value: u32,
        write: bool,
    },
    Irq(u16),
    Timer(u8),
    FifoRequest(u8),
    FifoRefill {
        fifo: u8,
        channel: u8,
        value: u32,
    },
    HBlank,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GbaRasterEvent {
    pub at: Time,
    pub line: u8,
    /// Full oscillator cycle (dot = cycle / 4).
    pub cycle: u16,
    pub kind: GbaRasterEventKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GbaRasterField {
    pub number: u64,
    pub events: Vec<GbaRasterEvent>,
    pub dropped: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GbaEventsView {
    pub epoch: u64,
    pub fields: Vec<GbaRasterField>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GbaAudioView {
    pub powered: bool,
    pub next_step: u8,
    pub voices: [super::GbApuVoice; 4],
    pub wave: [[u8; 16]; 2],
    pub wave_bank: u8,
    pub wave_position: u8,
    pub wave_level: u8,
    pub levels: [i16; 6],
    /// Pending words and bytes already in each FIFO's playback pipe.
    pub fifo: [(u8, u8); 2],
    pub muted: u8,
    pub solo: u8,
}

/// The GBA's instruction trace and coverage selection.
pub const GBA_ARM_MASK: super::TraceCpuMask = super::TraceCpuMask::from_bits(1 << 4);
/// GBA-only coverage tags, interpreted in the ARM bus space.
pub const GBA_CDL_ARM: super::CdlFlags = super::CdlFlags::from_bits(1 << 4);
pub const GBA_CDL_THUMB: super::CdlFlags = super::CdlFlags::from_bits(1 << 5);

/// Extra ARM bus cycles and buffered demand fetches, charged to one function.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GbaWaitCost {
    pub iwram_cycles: u64,
    pub ewram_cycles: u64,
    pub rom_cycles: u64,
    pub prefetch_hits: u64,
}
