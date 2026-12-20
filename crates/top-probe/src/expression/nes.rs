// SPDX-License-Identifier: MPL-2.0
//! Immutable RP2A03/RP2A07 expression operands.

use top_core::nes::{NesDebugEvent, NesDebugView, NesMemory};

use super::{Context, Diagnostic, Expression, ParseError, Selector, Unavailable};

/// A compiled expression for NES cuts and scheduler probes.
#[derive(Debug)]
pub struct NesExpression(Expression);

impl NesExpression {
    /// Compile with NES register names and `peek8(cpu, address)` style reads.
    ///
    /// # Errors
    /// Reports an invalid token, unknown operand or expression limit.
    pub fn compile(source: &str) -> Result<Self, Diagnostic<ParseError>> {
        Expression::compile_for(source, Selector::Nes, None).map(Self)
    }

    /// Read registers and backing storage at the supplied event phase.
    ///
    /// # Errors
    /// Reports unavailable operands, uninstalled storage or a failed operation.
    pub fn evaluate(
        &self,
        context: NesExpressionContext<'_>,
    ) -> Result<i64, Diagnostic<Unavailable>> {
        self.0.evaluate(&Context::Nes(context))
    }
}

/// Immutable NES cut or probe operands.
#[derive(Clone, Copy)]
pub struct NesExpressionContext<'a> {
    pub view: NesDebugView<'a>,
    pub tick: u64,
    pub event: Option<NesDebugEvent>,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum NesOperand {
    A,
    X,
    Y,
    S,
    P,
    Pc,
    Flag(u8),
    Scanline,
    Dot,
    Frame,
    V,
    T,
    FineX,
    Irq,
    Nmi,
    SpriteZero,
    Vblank,
    Tick,
    Address,
    Value,
}

impl NesOperand {
    pub(super) fn parse(text: &str) -> Option<Self> {
        let name = text.to_ascii_lowercase();
        let reg = name.strip_prefix("cpu.").unwrap_or(&name);
        Some(match reg {
            "a" => Self::A,
            "x" => Self::X,
            "y" => Self::Y,
            "s" | "sp" => Self::S,
            "p" => Self::P,
            "pc" => Self::Pc,
            "flag_n" => Self::Flag(7),
            "flag_v" => Self::Flag(6),
            "flag_d" => Self::Flag(3),
            "flag_i" => Self::Flag(2),
            "flag_z" => Self::Flag(1),
            "flag_c" => Self::Flag(0),
            "line" | "scanline" | "ppu.line" | "ppu.scanline" => Self::Scanline,
            "dot" | "ppu.dot" => Self::Dot,
            "frame" | "ppu.frame" => Self::Frame,
            "v" | "ppu.v" => Self::V,
            "t" | "ppu.t" => Self::T,
            "fine_x" | "ppu.x" | "ppu.fine_x" => Self::FineX,
            "irq" => Self::Irq,
            "nmi" => Self::Nmi,
            "sprite0" | "sprite0_hit" | "ppu.sprite0" => Self::SpriteZero,
            "vblank" | "ppu.vblank" => Self::Vblank,
            "tick" => Self::Tick,
            "addr" | "address" => Self::Address,
            "val" | "value" => Self::Value,
            _ => return None,
        })
    }

    pub(super) fn read(self, ctx: NesExpressionContext<'_>) -> Option<i64> {
        let regs = ctx.view.registers();
        let state = ctx.view.state();
        Some(match self {
            Self::A => regs.a.into(),
            Self::X => regs.x.into(),
            Self::Y => regs.y.into(),
            Self::S => regs.s.into(),
            Self::P => regs.p.into(),
            Self::Pc => {
                if let Some(NesDebugEvent::Instruction(pc)) = ctx.event {
                    pc.into()
                } else {
                    regs.pc.into()
                }
            }
            Self::Flag(bit) => i64::from((regs.p >> bit) & 1),
            Self::Scanline => state.raster.line.into(),
            Self::Dot => state.raster.dot.into(),
            Self::Frame => i64::from_ne_bytes(state.raster.frame.to_ne_bytes()),
            Self::V => state.v.into(),
            Self::T => state.t.into(),
            Self::FineX => state.fine_x.into(),
            Self::Irq => i64::from(state.signals & 1 != 0),
            Self::Nmi => i64::from(state.signals & 2 != 0),
            Self::SpriteZero => i64::from(state.signals & 4 != 0),
            Self::Vblank => i64::from(state.raster.vblank),
            Self::Tick => i64::from_ne_bytes(ctx.tick.to_ne_bytes()),
            Self::Address => ctx.event?.operand()?.0.into(),
            Self::Value => ctx.event?.operand()?.1.into(),
        })
    }
}

pub(super) fn space(name: &str) -> Option<NesMemory> {
    NesMemory::ALL
        .into_iter()
        .find(|space| name.eq_ignore_ascii_case(space.name()))
}
