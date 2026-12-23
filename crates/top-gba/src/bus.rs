// SPDX-License-Identifier: MPL-2.0
//! Address decode, byte lanes and the master-cycle grid that every device on
//! the board bus shares. The bus itself is specified in the board's header.

use top_agb_ppu::ports::{MmioReply, VideoSpace};
use top_bus::Size;
use top_time::GbaTimebase;

use crate::ports::PakWindow;

const CYCLE: u64 = GbaTimebase::MASTER_CYCLE;

pub const fn reference(at: u64) -> u64 {
    at.saturating_mul(CYCLE)
}

pub const fn mask(size: Size) -> u32 {
    u32::MAX >> (32 - 8 * size as u32)
}

pub const fn low_halfword(value: u32) -> u16 {
    let [lo, hi, ..] = value.to_le_bytes();
    u16::from_le_bytes([lo, hi])
}

pub const fn merge_bytes(old: u32, lane: u16, size: Size, value: u32) -> u32 {
    let bits = mask(size) << (lane * 8);
    (old & !bits) | ((value << (lane * 8)) & bits)
}

pub fn read_mmio_lanes(
    offset: u16,
    size: Size,
    mut get: impl FnMut(u16) -> Option<u8>,
) -> MmioReply {
    let mut reply = MmioReply::default();
    for lane in 0..size as u16 {
        if let Some(byte) = get(offset + lane) {
            reply.decoded_lanes |= 1 << lane;
            reply.value |= u32::from(byte) << (lane * 8);
        }
    }
    reply
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Region {
    Bios,
    Open,
    Ewram,
    Iwram,
    Io,
    Video(VideoSpace),
    Rom(PakWindow),
    Backup,
}

impl Region {
    pub fn at(addr: u32, wram: u32) -> Self {
        let page = addr >> 24;
        let decoded = if wram & 1 != 0 && page < 4 {
            page ^ 2
        } else {
            page
        };
        match decoded {
            0 if addr & 0x00ff_ffff < 0x4000 => Self::Bios,
            2 if wram & 0x20 != 0 => Self::Ewram,
            2 | 3 => Self::Iwram,
            4 => Self::Io,
            5 => Self::Video(VideoSpace::Palette),
            6 => Self::Video(VideoSpace::Vram),
            7 => Self::Video(VideoSpace::Oam),
            8 | 9 => Self::Rom(PakWindow::Ws0),
            10 | 11 => Self::Rom(PakWindow::Ws1),
            12 | 13 => Self::Rom(PakWindow::Ws2),
            14 | 15 => Self::Backup,
            _ => Self::Open,
        }
    }

    pub const fn split(self) -> bool {
        matches!(
            self,
            Self::Ewram | Self::Rom(_) | Self::Video(VideoSpace::Palette | VideoSpace::Vram)
        )
    }

    pub const fn cartridge(self) -> bool {
        matches!(self, Self::Rom(_) | Self::Backup)
    }
}
