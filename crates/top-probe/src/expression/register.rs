// SPDX-License-Identifier: MPL-2.0
use super::{Cpu, CpuRegisters, Unavailable};

#[derive(Clone, Copy, Debug)]
pub(super) enum Register {
    M68k(Main),
    Z80(Sound),
    Vdp(u8),
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Main {
    Data(u8),
    Address(u8),
    Pc,
    Sr,
    Flag(u8),
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Sound {
    Pair {
        pair: u8,
        alternate: bool,
        part: Part,
    },
    Ix,
    Iy,
    Sp,
    Pc,
    I,
    R,
    Iff1,
    Iff2,
    Im,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Part {
    Word,
    High,
    Low,
}

fn number(name: &str, prefix: char, limit: u8) -> Option<u8> {
    let digits = name.strip_prefix(prefix)?;
    if digits.len() > 1 && digits.starts_with('0') || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|&n| n < limit)
}

impl Register {
    pub(super) fn parse(text: &str) -> Option<Self> {
        let (space, name) = text.split_once('.')?;
        let name = name.to_ascii_uppercase();
        match space {
            "m68k" => Main::parse(&name).map(Self::M68k),
            "z80" => Sound::parse(&name).map(Self::Z80),
            "vdp" => number(&name, 'R', 24).map(Self::Vdp),
            _ => None,
        }
    }

    pub(super) fn cpu(self) -> Option<Cpu> {
        match self {
            Self::M68k(_) => Some(Cpu::M68k),
            Self::Z80(_) => Some(Cpu::Z80),
            Self::Vdp(_) => None,
        }
    }

    pub(super) fn read(self, regs: &CpuRegisters) -> Result<i64, Unavailable> {
        use top_core::observe::RegisterSample;
        Ok(match (self, regs.sample()) {
            (
                Self::M68k(reg),
                RegisterSample::M68k {
                    data,
                    address,
                    pc,
                    sr,
                },
            ) => match reg {
                Main::Data(n) => data[usize::from(n)].into(),
                Main::Address(n) => address[usize::from(n)].into(),
                Main::Pc => pc.ok_or(Unavailable::NotCaptured)?.into(),
                Main::Sr => sr.into(),
                Main::Flag(bit) => ((sr >> bit) & 1).into(),
            },
            (Self::Z80(reg), RegisterSample::Z80(r)) => reg.read(&r),
            _ => return Err(Unavailable::WrongCpu),
        })
    }
}

impl Main {
    fn parse(name: &str) -> Option<Self> {
        if let Some(n) = number(name, 'D', 8) {
            return Some(Self::Data(n));
        }
        if let Some(n) = number(name, 'A', 8) {
            return Some(Self::Address(n));
        }
        Some(match name {
            "PC" => Self::Pc,
            "SR" => Self::Sr,
            "C" => Self::Flag(0),
            "V" => Self::Flag(1),
            "Z" => Self::Flag(2),
            "N" => Self::Flag(3),
            "X" => Self::Flag(4),
            "S" => Self::Flag(13),
            "T" => Self::Flag(15),
            _ => return None,
        })
    }
}

impl Sound {
    pub(super) fn parse(name: &str) -> Option<Self> {
        let base = name.strip_suffix('\'').unwrap_or(name);
        let alternate = base != name;
        for (pair, word, high, low) in [
            (0, "AF", "A", "F"),
            (1, "BC", "B", "C"),
            (2, "DE", "D", "E"),
            (3, "HL", "H", "L"),
        ] {
            let part = if base == word {
                Part::Word
            } else if base == high {
                Part::High
            } else if base == low {
                Part::Low
            } else {
                continue;
            };
            return Some(Self::Pair {
                pair,
                alternate,
                part,
            });
        }
        Some(match name {
            "IX" => Self::Ix,
            "IY" => Self::Iy,
            "SP" => Self::Sp,
            "PC" => Self::Pc,
            "I" => Self::I,
            "R" => Self::R,
            "IFF1" => Self::Iff1,
            "IFF2" => Self::Iff2,
            "IM" => Self::Im,
            _ => return None,
        })
    }

    pub(super) fn read(self, r: &top_core::observe::Z80Sample) -> i64 {
        match self {
            Self::Pair {
                pair,
                alternate,
                part,
            } => {
                let pairs = if alternate { r.alternate } else { r.pairs };
                let word = pairs[usize::from(pair)];
                match part {
                    Part::Word => word.into(),
                    Part::High => (word >> 8).into(),
                    Part::Low => (word & 255).into(),
                }
            }
            Self::Ix => r.ix.into(),
            Self::Iy => r.iy.into(),
            Self::Sp => r.sp.into(),
            Self::Pc => r.pc.into(),
            Self::I => r.i.into(),
            Self::R => r.r.into(),
            Self::Iff1 => r.iff1.into(),
            Self::Iff2 => r.iff2.into(),
            Self::Im => r.im.into(),
        }
    }
}
