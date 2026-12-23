// SPDX-License-Identifier: MPL-2.0
//! Register and storage operands for SNES debugger expressions.

use top_core::{
    System,
    snes::{Memory, Snes, SnesDebugExt},
};

/// SNES CPU context for unqualified register names and the `pc` field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesCpu {
    Main,
    Sound,
}

impl SnesCpu {
    pub(super) fn register(self, system: &System<Snes>, name: &str) -> Option<i64> {
        Some(match self {
            Self::Main => {
                let regs = system.snes_registers();
                match name {
                    "PC" => i64::from(system.snes_pc()),
                    "A" => i64::from(regs.a),
                    "X" => i64::from(regs.x),
                    "Y" => i64::from(regs.y),
                    "S" => i64::from(regs.s),
                    "D" => i64::from(regs.d),
                    "DBR" => i64::from(regs.dbr),
                    "P" => i64::from(regs.p),
                    "E" => i64::from(regs.e),
                    "M" => i64::from(regs.p & 0x20 != 0),
                    "XF" => i64::from(regs.p & 0x10 != 0),
                    "V" => i64::from(system.snes_beam().v),
                    "H" => i64::from(system.snes_beam().h),
                    _ => return None,
                }
            }
            Self::Sound => {
                let regs = system.snes_spc_registers();
                match name {
                    "PC" => i64::from(regs.pc),
                    "A" => i64::from(regs.a),
                    "X" => i64::from(regs.x),
                    "Y" => i64::from(regs.y),
                    "SP" => i64::from(regs.sp),
                    "PSW" => i64::from(regs.psw),
                    _ => return None,
                }
            }
        })
    }
}

pub(super) fn register(default: SnesCpu, token: &str) -> Option<(SnesCpu, &'static str)> {
    let (source, name) = if let Some(name) = token.strip_prefix("scpu.") {
        (SnesCpu::Main, name)
    } else if let Some(name) = token.strip_prefix("spc700.") {
        (SnesCpu::Sound, name)
    } else {
        (default, token)
    };
    let names: &[&str] = match source {
        SnesCpu::Main => &[
            "PC", "A", "X", "Y", "S", "D", "DBR", "P", "E", "M", "XF", "V", "H",
        ],
        SnesCpu::Sound => &["PC", "A", "X", "Y", "SP", "PSW"],
    };
    names
        .iter()
        .find(|candidate| candidate.eq_ignore_ascii_case(name))
        .map(|&name| (source, name))
}

#[derive(Clone, Copy, Debug)]
pub(super) enum SnesSpace {
    Main,
    Sound,
    Dsp,
    Physical(Memory),
}

impl SnesSpace {
    pub(super) fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "scpu" => Self::Main,
            "spc700" => Self::Sound,
            "dsp" => Self::Dsp,
            "wram" => Self::Physical(Memory::Wram),
            "sram" => Self::Physical(Memory::Sram),
            "rom" => Self::Physical(Memory::Rom),
            "aram" => Self::Physical(Memory::Aram),
            "vram" => Self::Physical(Memory::Vram),
            "cgram" => Self::Physical(Memory::Cgram),
            "oam" => Self::Physical(Memory::Oam),
            _ => return None,
        })
    }

    pub(super) const fn mask(self) -> u32 {
        match self {
            Self::Sound => 0xffff,
            Self::Dsp => 0x7f,
            Self::Main | Self::Physical(_) => 0xff_ffff,
        }
    }

    pub(super) fn byte(self, system: &System<Snes>, address: u32) -> Option<u8> {
        match self {
            Self::Main => system.snes_peek(address),
            Self::Sound => Some(system.snes_spc_peek(u16::try_from(address).ok()?)),
            Self::Dsp => Some(system.snes_dsp_peek(u8::try_from(address).ok()?)),
            Self::Physical(region) => system
                .snes_memory(region)
                .get(usize::try_from(address).ok()?)
                .copied(),
        }
    }
}
