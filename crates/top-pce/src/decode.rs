// SPDX-License-Identifier: MPL-2.0
//! Physical address decode of the console board.

use crate::video;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
pub enum PceSpace {
    Logical = 0,
    Physical = 1,
    Wram = 2,
    Card = 3,
    Video = 4,
    Sound = 5,
    Timer = 6,
    Input = 7,
    Interrupt = 8,
    Expansion = 9,
    Vram = 10,
    Satb = 11,
    Palette = 12,
    VdcRegisters = 13,
    Vram1 = 14,
    Satb1 = 15,
    VdcRegisters1 = 16,
    VpcRegisters = 17,
    /// Arcade Card DRAM by linear offset.
    ArcadeRam = 18,
    /// Arcade Card registers, offset 0 at CPU page `FF` offset `$1A00`.
    ArcadePorts = 19,
    CardRam = 21,
    BackupRam = 22,
    CdWorkRam = 23,
    SuperRam = 24,
    AdpcmRam = 25,
}

#[derive(Clone, Copy)]
pub enum Target {
    Card(usize),
    Wram(usize),
    Video(video::Port),
    Psg(u8),
    Timer,
    Input,
    Interrupt(u8),
    Expansion,
    Open,
}

impl Target {
    pub const fn decode(physical: u32, wram_mask: usize) -> Self {
        match physical {
            0..=0x0f_ffff => Self::Card(physical as usize),
            0x10_0000..=0x10_ffff | 0x1e_e000..=0x1e_ffff | 0x1f_f800..=0x1f_ffff => {
                Self::Expansion
            }
            0x1f_0000..=0x1f_7fff => Self::Wram(physical as usize & wram_mask),
            0x1f_e000..=0x1f_e3ff => Self::Video(video::Port::Vdc((physical & 31) as u8)),
            0x1f_e400..=0x1f_e7ff => Self::Video(video::Port::Vce((physical & 7) as u8)),
            0x1f_e800..=0x1f_ebff => Self::Psg((physical & 15) as u8),
            0x1f_ec00..=0x1f_efff => Self::Timer,
            0x1f_f000..=0x1f_f3ff => Self::Input,
            0x1f_f400..=0x1f_f7ff => Self::Interrupt((physical & 3) as u8),
            _ => Self::Open,
        }
    }

    pub const fn space(self) -> PceSpace {
        match self {
            Self::Card(_) => PceSpace::Card,
            Self::Wram(_) => PceSpace::Wram,
            Self::Video(_) => PceSpace::Video,
            Self::Psg(_) => PceSpace::Sound,
            Self::Timer => PceSpace::Timer,
            Self::Input => PceSpace::Input,
            Self::Interrupt(_) => PceSpace::Interrupt,
            Self::Expansion => PceSpace::Expansion,
            Self::Open => PceSpace::Physical,
        }
    }
}
