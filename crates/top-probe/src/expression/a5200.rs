// SPDX-License-Identifier: MPL-2.0
//! SALLY registers, physical beam variables and 5200 chip register addresses.

use top_core::a5200::debug_bus::Position;

use super::{Context, Diagnostic, Expression, ParseError, Selector, Unavailable};

#[derive(Debug)]
pub struct A5200Expression(Expression);

impl A5200Expression {
    /// Compile with SALLY operands and `peek8(cpu, address)` style reads.
    ///
    /// # Errors
    /// Reports an invalid token, unknown operand or expression limit.
    pub fn compile(source: &str) -> Result<Self, Diagnostic<ParseError>> {
        Expression::compile_for(source, Selector::A5200, None).map(Self)
    }

    /// # Errors
    /// Reports unavailable operands or a failed operation.
    pub fn evaluate(&self, context: ExpressionContext<'_>) -> Result<i64, Diagnostic<Unavailable>> {
        self.0.evaluate(&Context::A5200(context))
    }
}

#[derive(Clone, Copy)]
pub struct ExpressionContext<'a> {
    pub registers: [u16; 6],
    pub position: Position,
    pub peek: &'a dyn Fn(u16) -> u8,
    pub tick: u64,
    pub address: Option<u16>,
    pub value: Option<u8>,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Operand {
    Register(usize),
    Flag(u8),
    Scanline,
    Cycle,
    Frame,
    Tick,
    Address,
    Value,
}

impl Operand {
    pub(super) fn parse(text: &str) -> Option<Self> {
        let lower = text.to_ascii_lowercase();
        let name = lower.strip_prefix("cpu.").unwrap_or(&lower);
        Some(match name {
            "pc" => Self::Register(0),
            "a" => Self::Register(1),
            "x" => Self::Register(2),
            "y" => Self::Register(3),
            "s" | "sp" => Self::Register(4),
            "p" => Self::Register(5),
            "flag_n" => Self::Flag(7),
            "flag_v" => Self::Flag(6),
            "flag_d" => Self::Flag(3),
            "flag_i" => Self::Flag(2),
            "flag_z" => Self::Flag(1),
            "flag_c" => Self::Flag(0),
            "scanline" | "line" => Self::Scanline,
            "cycle" => Self::Cycle,
            "frame" => Self::Frame,
            "tick" => Self::Tick,
            "address" | "addr" => Self::Address,
            "value" | "val" => Self::Value,
            _ => return None,
        })
    }

    pub(super) fn read(self, ctx: ExpressionContext<'_>) -> Option<i64> {
        Some(match self {
            Self::Register(index) => ctx.registers[index].into(),
            Self::Flag(bit) => i64::from((ctx.registers[5] >> bit) & 1),
            Self::Scanline => ctx.position.scanline.into(),
            Self::Cycle => ctx.position.cycle.into(),
            Self::Frame => i64::from_ne_bytes(ctx.position.frame.to_ne_bytes()),
            Self::Tick => i64::from_ne_bytes(ctx.tick.to_ne_bytes()),
            Self::Address => ctx.address?.into(),
            Self::Value => ctx.value?.into(),
        })
    }
}

/// Page bases of the GTIA and the POKEY. ANTIC is at `$D400` on both boards.
pub(super) const REGISTER_PAGES: [i64; 2] = [0xc000, 0xe800];

/// Register symbols are CPU addresses, including names with write-only strobes.
pub(super) fn register_address(text: &str, [gtia, pokey]: [i64; 2]) -> Option<i64> {
    const ANTIC: &[&str] = &[
        "dmactl",
        "chactl",
        "dlistl",
        "dlisth",
        "hscrol",
        "vscrol",
        "",
        "pmbase",
        "",
        "chbase",
        "wsync",
        "vcount",
        "penh",
        "penv",
        "nmien",
        "nmist|nmires",
    ];
    const GTIA_WRITE: &[&str] = &[
        "hposp0", "hposp1", "hposp2", "hposp3", "hposm0", "hposm1", "hposm2", "hposm3", "sizep0",
        "sizep1", "sizep2", "sizep3", "sizem", "grafp0", "grafp1", "grafp2", "grafp3", "grafm",
        "colpm0", "colpm1", "colpm2", "colpm3", "colpf0", "colpf1", "colpf2", "colpf3", "colbk",
        "prior", "vdelay", "gractl", "hitclr", "consol",
    ];
    const GTIA_READ: &[&str] = &[
        "m0pf", "m1pf", "m2pf", "m3pf", "p0pf", "p1pf", "p2pf", "p3pf", "m0pl", "m1pl", "m2pl",
        "m3pl", "p0pl", "p1pl", "p2pl", "p3pl", "trig0", "trig1", "trig2", "trig3", "pal",
    ];
    const POKEY: &[&str] = &[
        "audf1|pot0",
        "audc1|pot1",
        "audf2|pot2",
        "audc2|pot3",
        "audf3|pot4",
        "audc3|pot5",
        "audf4|pot6",
        "audc4|pot7",
        "audctl|allpot",
        "stimer|kbcode",
        "skrest|random",
        "potgo",
        "",
        "serout|serin",
        "irqen|irqst",
        "skctl|skstat",
    ];
    let name = text.to_ascii_lowercase();
    let (chip, reg) = name.split_once('.').unwrap_or(("", &name));
    for (device, base, names) in [
        ("antic", 0xd400, ANTIC),
        ("gtia", gtia, GTIA_WRITE),
        ("gtia", gtia, GTIA_READ),
        ("pokey", pokey, POKEY),
    ] {
        if (chip.is_empty() || chip == device)
            && !reg.is_empty()
            && let Some(index) = names
                .iter()
                .position(|aliases| aliases.split('|').any(|alias| alias == reg))
        {
            return i64::try_from(index).ok().map(|offset| base + offset);
        }
    }
    None
}
