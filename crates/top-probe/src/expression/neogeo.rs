// SPDX-License-Identifier: MPL-2.0
//! AES/MVS instruction-start predicates. No fallback to a live machine.

use super::{CpuRegisters, Unavailable, register::Register};
use top_core::observe::NeoPcContext;

#[derive(Clone, Copy, Debug)]
pub(super) enum Operand {
    Main(Register),
    Sound(Register),
    Usp,
    Ssp,
    PBank,
    PBankBase,
    Slot,
    Q1,
    Z80Bank(u8),
}

impl Operand {
    pub(super) fn parse(text: &str) -> Option<Self> {
        let lower = text.to_ascii_lowercase();
        Some(match lower.as_str() {
            "m68k.usp" => Self::Usp,
            "m68k.ssp" => Self::Ssp,
            "p_bank" => Self::PBank,
            "p_bank_base" => Self::PBankBase,
            "slot" => Self::Slot,
            "q1" => Self::Q1,
            "z80_bank0" => Self::Z80Bank(0),
            "z80_bank1" => Self::Z80Bank(1),
            "z80_bank2" => Self::Z80Bank(2),
            "z80_bank3" => Self::Z80Bank(3),
            name => match Register::parse(name)? {
                reg @ Register::M68k(_) => Self::Main(reg),
                reg @ Register::Z80(_) => Self::Sound(reg),
                Register::Vdp(_) => return None,
            },
        })
    }

    pub(super) fn read(self, sample: &NeoPcContext) -> Result<i64, Unavailable> {
        Ok(match self {
            Self::Main(reg) => return reg.read(&CpuRegisters::Captured(sample.main)),
            Self::Sound(reg) => return reg.read(&CpuRegisters::Captured(sample.sound)),
            Self::Usp => i64::from(sample.usp),
            Self::Ssp => i64::from(sample.ssp),
            Self::PBank => i64::from(sample.p_bank),
            Self::PBankBase => {
                i64::try_from(sample.p_bank_base).map_err(|_| Unavailable::NotCaptured)?
            }
            Self::Slot => i64::from(sample.slot),
            Self::Q1 => i64::from(sample.cartridge_vectors),
            Self::Z80Bank(index) => i64::from(sample.z80_banks[usize::from(index)]),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::NeoPcContext;
    use crate::expression::{
        Context, Diagnostic, Expression, MAX_SOURCE_BYTES, ParseError, Selector,
    };
    use alloc::{format, string::ToString};
    use top_core::{Z80Registers, observe::RegisterSample};

    fn compile(text: &str) -> Result<Expression, Diagnostic<ParseError>> {
        Expression::compile_for(text, Selector::NeoGeo, None)
    }

    #[test]
    fn register_pairs_stacks_mapping_and_precedence() {
        let mut sound = Z80Registers::power_on();
        sound.a = 0x12;
        sound.f = 0x34;
        sound.bc = 0x5678;
        sound.de = 0x9abc;
        sound.hl = 0xdef0;
        let sample = NeoPcContext {
            main: RegisterSample::M68k {
                data: [0x81; 8],
                address: [0x1234; 8],
                pc: Some(0x134),
                sr: 0x2700,
            },
            sound: sound.sample(),
            usp: 0x5678,
            ssp: 0x1234,
            slot: 1,
            cartridge_vectors: true,
            p_bank: 2,
            p_bank_base: 0x30_0000,
            z80_banks: [30, 14, 6, 2],
        };
        let eval = |text| {
            compile(text)
                .unwrap()
                .evaluate(&Context::NeoGeo(&sample))
                .unwrap()
        };
        for text in [
            "M68K.PC == 0x134 && (m68k.d7 & $80) != 0 && M68k.A7 == m68k.ssp",
            "m68k.usp == Z80.BC && z80.b == $56 && z80.c == 120",
            "z80.af == $1234 && z80.a == $12 && z80.f == $34",
            "z80.de == $9abc && z80.d == $9a && z80.e == $bc",
            "z80.hl == $def0 && z80.h == $de && z80.l == $f0",
            "slot == 1 && Q1 && p_bank == 2 && p_bank_base == $300000",
            "z80_bank0 >= 30 && z80_bank1 < 15 && z80_bank2 > 5 && z80_bank3 <= 2",
            "!0 || 0 && 0",
            "0 || 3 < 4 == 1 && !!1",
        ] {
            assert_eq!(eval(text), 1, "{text}");
        }
        assert_eq!(eval("4 | 3 ^ 1 & 1"), 6);
        assert_eq!(eval("2 & 2 == 2"), 0);
        assert_eq!(eval("(2 & 2) == 2"), 1);
        for name in ["ix", "iy", "sp", "pc", "i", "r"] {
            compile(&format!("z80.{name}")).unwrap();
        }
        for index in 0..8 {
            compile(&format!("m68k.d{index} | m68k.a{index}")).unwrap();
        }
    }

    #[test]
    fn invalid_operands_and_limits_are_positioned() {
        for text in [
            "",
            "$",
            "0x",
            "0xg",
            "$10000000000000000",
            "q1 = 1",
            "m68k.d8",
            "m68k.a08",
            "z80_bank4",
            "z80.unknown",
            "ym.reg",
            "lspc.line",
            "vdp.R1",
            "peek8(m68k,0)",
            "sym:foo",
            "q1 / 0",
            "1 + 1",
            "(1",
            "1)",
            "!!",
            "1 λ",
        ] {
            let error = compile(text).unwrap_err();
            assert!(text.is_char_boundary(error.offset), "{text}");
        }
        assert_eq!(compile("q1 && bad").unwrap_err().offset, 6);
        for text in [
            format!("{}1", "!".repeat(32)),
            format!("{}1{}", "(".repeat(32), ")".repeat(32)),
            "1|".repeat(32) + "1",
        ] {
            assert_eq!(compile(&text).unwrap_err().reason, ParseError::TooDeep);
        }
        let mut tree = "1".to_string();
        for _ in 0..7 {
            tree = format!("({tree}|{tree})");
        }
        assert_eq!(compile(&tree).unwrap_err().reason, ParseError::TooManyNodes);
        assert_eq!(
            compile(&"1".repeat(MAX_SOURCE_BYTES + 1))
                .unwrap_err()
                .reason,
            ParseError::SourceTooLong
        );
    }
}
