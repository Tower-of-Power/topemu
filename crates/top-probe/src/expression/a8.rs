// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS operands: the Atari 5200's SALLY and beam names, this board's
//! register addresses, and the storage PORTB and the cartridge map.

use top_core::{
    CycleBacking,
    a8::debug::{BASIC, CARTRIDGE, GAME, OS, RAM},
};

use super::{Context, Diagnostic, Expression, ParseError, Selector, Unavailable, a5200};

#[derive(Debug)]
pub struct A8Expression(Expression);

impl A8Expression {
    /// Compile with SALLY operands and `peek8(cpu, address)` style reads.
    ///
    /// # Errors
    /// Reports an invalid token, unknown operand or expression limit.
    pub fn compile(source: &str) -> Result<Self, Diagnostic<ParseError>> {
        Expression::compile_for(source, Selector::A8, None).map(Self)
    }

    /// # Errors
    /// Reports unavailable operands or a failed operation.
    pub fn evaluate(
        &self,
        context: A8ExpressionContext<'_>,
    ) -> Result<i64, Diagnostic<Unavailable>> {
        self.0.evaluate(&Context::A8(context))
    }
}

#[derive(Clone, Copy)]
pub struct A8ExpressionContext<'a> {
    pub sally: a5200::ExpressionContext<'a>,
    /// Storage at the address the observation names, or at PC on a stopped
    /// machine.
    pub backing: Option<CycleBacking>,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Operand {
    Sally(a5200::Operand),
    /// Selected cartridge bank, or -1 where no cartridge ROM is mapped. A
    /// value rather than an error, so that a rule outlives other mappings.
    Bank,
    /// Payload byte offset, or -1 outside mapped cartridge ROM.
    RomOffset,
    In(u8),
}

impl Operand {
    pub(super) fn parse(text: &str) -> Option<Self> {
        Some(match text.to_ascii_lowercase().as_str() {
            "bank" => Self::Bank,
            "rom_offset" => Self::RomOffset,
            "in_cart" => Self::In(CARTRIDGE),
            "in_os" => Self::In(OS),
            "in_ram" => Self::In(RAM),
            "in_basic" => Self::In(BASIC),
            "in_game" => Self::In(GAME),
            _ => Self::Sally(a5200::Operand::parse(text)?),
        })
    }

    pub(super) fn read(self, ctx: A8ExpressionContext<'_>) -> Option<i64> {
        Some(match self {
            Self::Sally(operand) => operand.read(ctx.sally)?,
            Self::Bank => ctx
                .backing
                .filter(|backing| backing.space == CARTRIDGE)
                .map_or(-1, |backing| i64::from(backing.bank)),
            Self::RomOffset => ctx
                .backing
                .filter(|backing| backing.space == CARTRIDGE)
                .map_or(-1, |backing| i64::from(backing.offset)),
            Self::In(space) => i64::from(ctx.backing.is_some_and(|backing| backing.space == space)),
        })
    }
}

pub(super) fn register_address(text: &str) -> Option<i64> {
    let name = text.to_ascii_lowercase();
    match name.strip_prefix("pia.").unwrap_or(&name) {
        "porta" => Some(0xd300),
        "portb" => Some(0xd301),
        "pactl" => Some(0xd302),
        "pbctl" => Some(0xd303),
        _ => a5200::register_address(text, [0xd000, 0xd200]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::a5200::debug_bus::Position;

    fn read(text: &str, backing: Option<CycleBacking>) -> i64 {
        A8Expression::compile(text)
            .unwrap()
            .evaluate(A8ExpressionContext {
                sally: a5200::ExpressionContext {
                    registers: [0xa000, 1, 2, 3, 4, 5],
                    position: Position {
                        frame: 0,
                        scanline: 0,
                        cycle: 0,
                    },
                    peek: &|address| address.to_le_bytes()[0],
                    tick: 0,
                    address: None,
                    value: None,
                },
                backing,
            })
            .unwrap()
    }

    #[test]
    fn storage_names_follow_the_mapping_and_never_fail() {
        let at = |space, bank| {
            Some(CycleBacking {
                space,
                offset: 0,
                bank,
            })
        };
        assert_eq!(read("bank", at(CARTRIDGE, 3)), 3);
        assert_eq!(read("bank", at(OS, 0)), -1);
        assert_eq!(read("bank", None), -1);
        for (name, space) in [
            ("in_cart", CARTRIDGE),
            ("in_os", OS),
            ("in_ram", RAM),
            ("in_basic", BASIC),
            ("in_game", GAME),
        ] {
            for mapped in [CARTRIDGE, OS, RAM, BASIC, GAME] {
                assert_eq!(read(name, at(mapped, 0)), i64::from(mapped == space));
            }
            assert_eq!(read(name, None), 0);
        }
    }

    #[test]
    fn registers_have_this_board_addresses() {
        for (name, address) in [
            ("pia.PORTA", 0xd300),
            ("PORTB", 0xd301),
            ("antic.DMACTL", 0xd400),
            ("gtia.COLBK", 0xd01a),
            ("pokey.AUDF1", 0xd200),
        ] {
            assert_eq!(read(name, None), address, "{name}");
        }
        assert_eq!(read("peek8(cpu, $1234)", None), 0x34);
        assert!(A8Expression::compile("peek8(a5200, 0)").is_err());
        assert!(A8Expression::compile("in_vram").is_err());
    }
}
