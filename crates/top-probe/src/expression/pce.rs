// SPDX-License-Identifier: MPL-2.0
//! `HuC6280` rule operands at the probe phase.

use top_core::pce::{PceAddress, PceCpuSample};

use super::{Context, Diagnostic, Expression, ParseError, Selector, Unavailable};

#[derive(Debug)]
pub struct PceExpression(Expression);

impl PceExpression {
    /// Compile with `HuC6280` register names and logical/physical storage peeks.
    ///
    /// # Errors
    /// Reports syntax errors and invalid operands.
    pub fn compile(source: &str) -> Result<Self, Diagnostic<ParseError>> {
        Expression::compile_for(source, Selector::Pce, None).map(Self)
    }

    /// # Errors
    /// Reports unavailable operands, refused peeks or failed arithmetic.
    pub fn evaluate(
        &self,
        context: PceExpressionContext<'_>,
    ) -> Result<i64, Diagnostic<Unavailable>> {
        self.0.evaluate(&Context::Pce(context))
    }
}

#[derive(Clone, Copy)]
pub struct PceExpressionContext<'a> {
    pub cpu: PceCpuSample,
    pub tick: u64,
    pub address: PceAddress,
    pub data: Option<u8>,
    pub status: Option<u32>,
    pub peek: &'a dyn Fn(bool, u32) -> Option<u8>,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Operand {
    A,
    X,
    Y,
    S,
    P,
    Pc,
    Mpr(u8),
    Flag(u8),
    Tick,
    Address,
    Physical,
    Page,
    Bank,
    Value,
    Status,
}

impl Operand {
    pub(super) fn parse(text: &str) -> Option<Self> {
        let name = text.to_ascii_lowercase();
        let name = name.strip_prefix("cpu.").unwrap_or(&name);
        Some(match name {
            "a" => Self::A,
            "x" => Self::X,
            "y" => Self::Y,
            "s" | "sp" => Self::S,
            "p" => Self::P,
            "pc" => Self::Pc,
            "flag_n" => Self::Flag(7),
            "flag_v" => Self::Flag(6),
            "flag_t" => Self::Flag(5),
            "flag_d" => Self::Flag(3),
            "flag_i" => Self::Flag(2),
            "flag_z" => Self::Flag(1),
            "flag_c" => Self::Flag(0),
            "tick" => Self::Tick,
            "addr" | "address" => Self::Address,
            "physical" | "resolved_address" => Self::Physical,
            "page" => Self::Page,
            "bank" => Self::Bank,
            "val" | "value" => Self::Value,
            "status" => Self::Status,
            _ => {
                let [b'm', b'p', b'r', page @ b'0'..=b'7'] = *name.as_bytes() else {
                    return None;
                };
                Self::Mpr(page - b'0')
            }
        })
    }

    pub(super) fn read(self, ctx: PceExpressionContext<'_>) -> Option<i64> {
        let mapped = || match ctx.address {
            PceAddress::Mapped { logical, physical } => Some((logical, physical)),
            PceAddress::St(_) => None,
        };
        let r = ctx.cpu;
        Some(match self {
            Self::A => r.a.into(),
            Self::X => r.x.into(),
            Self::Y => r.y.into(),
            Self::S => r.s.into(),
            Self::P => r.p.into(),
            Self::Pc => r.pc.into(),
            Self::Mpr(page) => r.mpr[usize::from(page)].into(),
            Self::Flag(bit) => ((r.p >> bit) & 1).into(),
            Self::Tick => i64::from_ne_bytes(ctx.tick.to_ne_bytes()),
            Self::Address => mapped()?.0.into(),
            Self::Physical => mapped()?.1.into(),
            Self::Page => (mapped()?.0 >> 13).into(),
            Self::Bank => (mapped()?.1 >> 13).into(),
            Self::Value => ctx.data?.into(),
            Self::Status => ctx.status?.into(),
        })
    }
}
