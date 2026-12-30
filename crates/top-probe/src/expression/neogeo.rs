// SPDX-License-Identifier: MPL-2.0
//! Neo Geo instruction and access predicates. No fallback to a live machine.

use super::{
    CpuRegisters, Diagnostic, Expression, Op, ParseError, Selector, Unavailable, register::Register,
};
use top_core::observe::{NeoMapping, NeoPcContext};

#[derive(Clone, Copy, Debug)]
pub(super) enum Operand {
    Main(Register),
    Sound(Register),
    Usp,
    Ssp,
    Cart(Cart),
    Cd(Cd),
    Access(Access),
    VramAddr,
    VramMod,
    Line,
    Animation,
    Speed,
    IrqControl,
    PaletteBank,
    YmBank,
    YmReg,
    YmPort(u8),
    Command,
    Reply,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Cart {
    PBank,
    PBankBase,
    Slot,
    Q1,
    Z80Bank(u8),
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Cd {
    UploadArea,
    SpriteBank,
    PcmBank,
    Requests,
    DmaMode,
    DmaStatus,
    DmaActive,
    IrqMask,
    IrqPending,
    IrqStatus,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Access {
    Address,
    Value,
    Width,
    Lanes,
}

impl Expression {
    /// Compile for the board and trigger that will supply the sample.
    /// # Errors
    /// Reports syntax errors and unavailable operands at their source offsets,
    /// including operands hidden behind a short-circuit operator.
    pub fn compile_neo(
        source: &str,
        cd: bool,
        access: bool,
    ) -> Result<Self, Diagnostic<ParseError>> {
        let expression = Self::compile_for(source, Selector::NeoGeo, None)?;
        for node in &expression.nodes {
            let unavailable = match node.op {
                Op::NeoGeoOperand(Operand::Cart(_)) => cd,
                Op::NeoGeoOperand(Operand::Cd(_)) => !cd,
                Op::NeoGeoOperand(Operand::Access(_)) => !access,
                _ => false,
            };
            if unavailable {
                return Err(Diagnostic {
                    offset: usize::from(node.offset),
                    reason: ParseError::UnknownName,
                });
            }
        }
        Ok(expression)
    }
}

impl Operand {
    pub(super) fn parse(text: &str) -> Option<Self> {
        let lower = text.to_ascii_lowercase();
        Some(match lower.as_str() {
            "m68k.usp" => Self::Usp,
            "m68k.ssp" => Self::Ssp,
            "p_bank" => Self::Cart(Cart::PBank),
            "p_bank_base" => Self::Cart(Cart::PBankBase),
            "slot" => Self::Cart(Cart::Slot),
            "q1" => Self::Cart(Cart::Q1),
            "z80_bank0" => Self::Cart(Cart::Z80Bank(0)),
            "z80_bank1" => Self::Cart(Cart::Z80Bank(1)),
            "z80_bank2" => Self::Cart(Cart::Z80Bank(2)),
            "z80_bank3" => Self::Cart(Cart::Z80Bank(3)),
            "lspc.vram_addr" => Self::VramAddr,
            "lspc.vram_mod" => Self::VramMod,
            "lspc.line" | "lspc.scanline" => Self::Line,
            "lspc.animation" | "lspc.auto_anim_counter" => Self::Animation,
            "lspc.animation_speed" | "lspc.auto_anim_speed" => Self::Speed,
            "lspc.irq_control" => Self::IrqControl,
            "pal_bank" => Self::PaletteBank,
            "ym.bank" => Self::YmBank,
            "ym.reg" => Self::YmReg,
            "ym.reg0" => Self::YmPort(0),
            "ym.reg1" => Self::YmPort(1),
            "sound_cmd" => Self::Command,
            "sound_reply" => Self::Reply,
            "cd.upload_area" => Self::Cd(Cd::UploadArea),
            "cd.sprite_bank" => Self::Cd(Cd::SpriteBank),
            "cd.pcm_bank" => Self::Cd(Cd::PcmBank),
            "cd.requests" => Self::Cd(Cd::Requests),
            "cd.dma_mode" => Self::Cd(Cd::DmaMode),
            "cd.dma_status" => Self::Cd(Cd::DmaStatus),
            "cd.dma_active" => Self::Cd(Cd::DmaActive),
            "cd.irq_mask" | "cd.cd_mask" => Self::Cd(Cd::IrqMask),
            "cd.irq_pending" => Self::Cd(Cd::IrqPending),
            "cd.irq_status" => Self::Cd(Cd::IrqStatus),
            "address" | "addr" => Self::Access(Access::Address),
            "value" | "val" => Self::Access(Access::Value),
            "width" | "size" => Self::Access(Access::Width),
            "lanes" => Self::Access(Access::Lanes),
            name => match Register::parse(name)? {
                reg @ Register::M68k(_) => Self::Main(reg),
                reg @ Register::Z80(_) => Self::Sound(reg),
                Register::Vdp(_) => return None,
            },
        })
    }

    pub(super) fn read(self, sample: &NeoPcContext) -> Result<i64, Unavailable> {
        let devices = &sample.devices;
        Ok(match self {
            Self::Main(reg) => return reg.read(&CpuRegisters::Captured(sample.main)),
            Self::Sound(reg) => return reg.read(&CpuRegisters::Captured(sample.sound)),
            Self::Usp => i64::from(sample.usp),
            Self::Ssp => i64::from(sample.ssp),
            Self::Cart(field) => {
                let NeoMapping::Cartridge {
                    slot,
                    cartridge_vectors,
                    p_bank,
                    p_bank_base,
                    z80_banks,
                } = sample.board
                else {
                    return Err(Unavailable::NotCaptured);
                };
                match field {
                    Cart::PBank => i64::from(p_bank),
                    Cart::PBankBase => {
                        i64::try_from(p_bank_base).map_err(|_| Unavailable::NotCaptured)?
                    }
                    Cart::Slot => i64::from(slot),
                    Cart::Q1 => i64::from(cartridge_vectors),
                    Cart::Z80Bank(index) => i64::from(z80_banks[usize::from(index)]),
                }
            }
            Self::Cd(field) => {
                let NeoMapping::Cd {
                    upload_area,
                    sprite_bank,
                    pcm_bank,
                    requests,
                    dma_mode,
                    dma_status,
                    dma_active,
                    irq_mask,
                    irq_pending,
                    irq_status,
                } = sample.board
                else {
                    return Err(Unavailable::NotCaptured);
                };
                match field {
                    Cd::UploadArea => i64::from(upload_area),
                    Cd::SpriteBank => i64::from(sprite_bank),
                    Cd::PcmBank => i64::from(pcm_bank),
                    Cd::Requests => i64::from(requests),
                    Cd::DmaMode => i64::from(dma_mode),
                    Cd::DmaStatus => i64::from(dma_status),
                    Cd::DmaActive => i64::from(dma_active),
                    Cd::IrqMask => i64::from(irq_mask),
                    Cd::IrqPending => i64::from(irq_pending),
                    Cd::IrqStatus => i64::from(irq_status),
                }
            }
            Self::Access(field) => {
                let cycle = sample.access.ok_or(Unavailable::NotCaptured)?;
                match field {
                    Access::Address => i64::from(cycle.address),
                    Access::Value => i64::from(cycle.value),
                    Access::Width => i64::from(cycle.width),
                    Access::Lanes => i64::from(cycle.lanes),
                }
            }
            Self::VramAddr => i64::from(devices.vram_addr),
            Self::VramMod => i64::from(devices.vram_mod),
            Self::Line => i64::try_from(devices.line).map_err(|_| Unavailable::NotCaptured)?,
            Self::Animation => i64::from(devices.animation),
            Self::Speed => i64::from(devices.animation_speed),
            Self::IrqControl => i64::from(devices.irq_control),
            Self::PaletteBank => i64::from(devices.palette_bank),
            Self::YmBank => i64::from(devices.ym_bank),
            Self::YmPort(bank) if bank != devices.ym_bank => -1,
            Self::YmReg | Self::YmPort(_) => i64::from(devices.ym_reg),
            Self::Command => i64::from(devices.sound_cmd),
            Self::Reply => i64::from(devices.sound_reply),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{NeoMapping, NeoPcContext};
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
            devices: top_core::observe::NeoDevices::default(),
            access: None,
            board: NeoMapping::Cartridge {
                slot: 1,
                cartridge_vectors: true,
                p_bank: 2,
                p_bank_base: 0x30_0000,
                z80_banks: [30, 14, 6, 2],
            },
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
    fn device_and_access_operands_use_only_the_supplied_sample() {
        use top_core::observe::{NeoAccess, NeoDevices};
        let sample = NeoPcContext {
            main: RegisterSample::M68k {
                data: [0x3456; 8],
                address: [0; 8],
                pc: Some(0xc0_0120),
                sr: 0x2700,
            },
            sound: Z80Registers::power_on().sample(),
            usp: 0,
            ssp: 0,
            board: NeoMapping::Cd {
                upload_area: 5,
                sprite_bank: 2,
                pcm_bank: 1,
                requests: 10,
                dma_mode: 0xffc5,
                dma_status: 0x40,
                dma_active: false,
                irq_mask: 0x1234,
                irq_pending: 4,
                irq_status: 6,
            },
            devices: NeoDevices {
                vram_addr: 0x8001,
                vram_mod: 0xffff,
                line: 42,
                animation: 3,
                animation_speed: 9,
                irq_control: 0xb0,
                palette_bank: true,
                ym_bank: 1,
                ym_reg: 0x28,
                sound_cmd: 0x5a,
                sound_reply: 0x0f,
            },
            access: Some(NeoAccess {
                address: 0x10_0000,
                value: 0x3456,
                width: 2,
                lanes: 3,
            }),
        };
        for text in [
            "LSPC.VRAM_ADDR == $8001 && lspc.vram_mod == $ffff && pal_bank",
            "lspc.line == 42 && lspc.scanline == 42 && lspc.irq_control == $b0",
            "lspc.auto_anim_counter == 3 && lspc.animation == 3 && lspc.auto_anim_speed == 9",
            "ym.bank && ym.reg == $28 && ym.reg1 == ym.reg && ym.reg0 < 0",
            "sound_cmd == $5a && sound_reply == 15 && lspc.animation_speed == 9",
            "cd.upload_area == 5 && cd.sprite_bank == 2 && cd.pcm_bank && cd.requests == 10",
            "cd.dma_mode == $ffc5 && !cd.dma_active && cd.dma_status == $40",
            "cd.irq_mask == $1234 && cd.cd_mask == $1234 && cd.irq_pending == 4 && cd.irq_status == 6",
            "address == $100000 && value == m68k.d0 && width == 2 && lanes == 3",
            "addr == address && val == value && size == width",
        ] {
            let rule = Expression::compile_neo(text, true, true).unwrap();
            assert_eq!(rule.evaluate(&Context::NeoGeo(&sample)), Ok(1), "{text}");
        }
        let context = Context::NeoGeo(&sample);
        assert_eq!(compile("1 || q1").unwrap().evaluate(&context), Ok(1));
        assert_eq!(
            compile("q1")
                .unwrap()
                .evaluate(&context)
                .unwrap_err()
                .reason,
            super::Unavailable::NotCaptured
        );
    }

    #[test]
    fn admission_rejects_unavailable_names_even_in_skipped_branches() {
        for (text, cd, access) in [
            ("cd.irq_pending", false, false),
            ("cd.upload_area", false, true),
            ("slot", true, true),
            ("z80_bank1", true, false),
            ("p_bank", true, false),
            ("address", false, false),
            ("width", true, false),
            ("value", true, false),
        ] {
            let error = Expression::compile_neo(&format!("1 || {text}"), cd, access).unwrap_err();
            assert_eq!(error.offset, 5, "{text}");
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
            "ym.reg2",
            "lspc.unknown",
            "cd.dma",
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
