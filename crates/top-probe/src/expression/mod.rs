// SPDX-License-Identifier: MPL-2.0
//! Compile a debugger expression once and evaluate it against an immutable observation or cut.
//! Language reference: `docs/debug-expressions.md`.
pub mod a5200;
pub mod a8;
mod context;
pub mod gb;
pub mod lynx;
mod neogeo;
pub mod nes;
mod parser;
pub mod pce;
pub mod pcfx;
mod register;
mod snes;
#[cfg(test)]
mod tests;

use crate::{
    listing::Cpu,
    symbols::{QualifiedSymbols, Symbols},
};
use alloc::{boxed::Box, vec::Vec};
pub use context::{CapturedAddress, CapturedStorage, Context, CpuRegisters, EventOperands};
use nes::NesOperand;
pub use snes::SnesCpu;
use snes::SnesSpace;
use top_bus::a7800::A7800Device;
use top_core::nes::NesMemory;
use top_host_api::evidence::LocationScope;

/// A Z80 register name of the condition language, for a debugger facet that evaluates
/// conditions against its own machine state instead of an MD observation.
#[derive(Clone, Copy, Debug)]
pub struct Z80Register(register::Sound);

impl Z80Register {
    /// The register for the part of a name after `z80.`, in upper case.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        register::Sound::parse(name).map(Self)
    }

    /// The register's value in a sample taken at an instruction start.
    #[must_use]
    pub fn read(self, sample: &top_core::observe::Z80Sample) -> i64 {
        self.0.read(sample)
    }
}

pub const MAX_SOURCE_BYTES: usize = 4096;
pub const MAX_NODES: usize = 128;
pub const MAX_DEPTH: u8 = 32;
pub const MAX_PEEK_BYTES: u8 = 32;

/// A known event source can exclude unavailable CPU registers at admission.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Selector {
    #[default]
    Any,
    Cpu(Cpu),
    Device,
    Snes(SnesCpu),
    Nes,
    NeoGeo,
    A5200,
    A8,
    A7800,
    Pcfx,
    Gba,
    Pce,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Diagnostic<E> {
    /// Zero-based UTF-8 byte offset (may point one past the input at EOF).
    pub offset: usize,
    pub reason: E,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseError {
    ExpectedOperand,
    Expected(&'static str),
    UnexpectedToken,
    UnknownName,
    AmbiguousName,
    UnsupportedGuard,
    InvalidLiteral,
    WrongCpu,
    SourceTooLong,
    TooManyNodes,
    TooDeep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unavailable {
    NotCaptured,
    WrongCpu,
    Storage(top_core::PeekError),
    ByteBudget,
    DivisionByZero,
}

#[derive(Debug)]
pub struct Expression {
    nodes: Vec<Node>,
    // One guard for the expression, even if a branch short-circuits. Do
    // not enlarge every node with the full mapping and occurrence.
    guard: Option<Box<(usize, LocationScope)>>,
}

#[derive(Clone, Copy, Debug)]
struct Node {
    offset: u16,
    op: Op,
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Constant(i64),
    Field(context::Field),
    Register(register::Register),
    SnesRegister(SnesCpu, &'static str),
    NesOperand(NesOperand),
    NeoGeoOperand(neogeo::Operand),
    A5200Operand(a5200::Operand),
    A8Operand(a8::Operand),
    PceOperand(pce::Operand),
    PcfxOperand(pcfx::Operand),
    GbaRegister(usize),
    A7800Position(A7800Position),
    Unary(Unary, u8),
    Binary(Binary, u8, u8),
    Peek {
        space: PeekSpace,
        width: u8,
        little: bool,
        address: u8,
    },
}

#[derive(Clone, Copy, Debug)]
enum A7800Position {
    BeamX,
    BeamY,
    Frame,
    Zone,
}

#[derive(Clone, Copy, Debug)]
enum PeekSpace {
    Md(Cpu),
    Snes(SnesSpace),
    Nes(NesMemory),
    A5200,
    A8,
    A7800(A7800Device),
    Pcfx { io: bool },
    Pce { physical: bool },
    Gba,
}

impl PeekSpace {
    fn mask(self) -> u32 {
        match self {
            Self::Md(cpu) => cpu.mask(),
            Self::Snes(space) => space.mask(),
            Self::A5200 | Self::A8 => 0xffff,
            Self::Nes(_) | Self::A7800(_) | Self::Pcfx { .. } | Self::Pce { .. } | Self::Gba => {
                u32::MAX
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Unary {
    Plus,
    Neg,
    Not,
    Invert,
    Cast { bits: u8, signed: bool },
}

impl Unary {
    fn apply(self, value: i64) -> i64 {
        match self {
            Self::Plus => value,
            Self::Neg => value.wrapping_neg(),
            Self::Not => i64::from(value == 0),
            Self::Invert => !value,
            Self::Cast { bits, signed: true } => (value << (64 - bits)) >> (64 - bits),
            Self::Cast {
                bits,
                signed: false,
            } => value & ((1_i64 << bits) - 1),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Binary {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Shl,
    Shr,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Xor,
    Or,
    LogicalAnd,
    LogicalOr,
}

impl Binary {
    fn apply(self, left: i64, right: i64) -> Result<i64, Unavailable> {
        Ok(match self {
            Self::Add => left.wrapping_add(right),
            Self::Sub => left.wrapping_sub(right),
            Self::Mul => left.wrapping_mul(right),
            Self::Div | Self::Rem if right == 0 => return Err(Unavailable::DivisionByZero),
            Self::Div => left.wrapping_div(right),
            Self::Rem => left.wrapping_rem(right),
            Self::Shl => left.wrapping_shl(u32::from(right.to_le_bytes()[0])),
            Self::Shr => left.wrapping_shr(u32::from(right.to_le_bytes()[0])),
            Self::Lt => i64::from(left < right),
            Self::Le => i64::from(left <= right),
            Self::Gt => i64::from(left > right),
            Self::Ge => i64::from(left >= right),
            Self::Eq => i64::from(left == right),
            Self::Ne => i64::from(left != right),
            Self::And => left & right,
            Self::Xor => left ^ right,
            Self::Or => left | right,
            // A decisive left operand already returned in eval().
            Self::LogicalAnd | Self::LogicalOr => i64::from(right != 0),
        })
    }
}

impl Expression {
    /// Compile without a source selector or symbol table.
    /// # Errors
    /// Returns a positioned syntax, name or resource-limit error.
    pub fn compile(source: &str) -> Result<Self, Diagnostic<ParseError>> {
        Self::compile_for(source, Selector::Any, None)
    }

    /// Compile for a known source and freeze any qualified symbol addresses.
    /// # Errors
    /// Also rejects unresolved symbols and statically incompatible registers.
    pub fn compile_for(
        source: &str,
        selector: Selector,
        symbols: Option<&Symbols>,
    ) -> Result<Self, Diagnostic<ParseError>> {
        parser::compile(source, selector, symbols, None)
    }

    /// Bind `sym:name` or a bare label to a unique qualified target.
    /// A scope selects one window when multiple bindings share the name.
    /// The caller must supply the actual mapping again at evaluation.
    ///
    /// # Errors
    /// Rejects ambiguous names, mixed windows and unsupported guards.
    pub fn compile_scoped(
        source: &str,
        selector: Selector,
        symbols: &QualifiedSymbols,
        scope: Option<LocationScope>,
    ) -> Result<Self, Diagnostic<ParseError>> {
        parser::compile(source, selector, None, Some((symbols, scope)))
    }

    /// Evaluate only the operands reached from the root, without allocating.
    /// # Errors
    /// Reports the first unavailable operand or failing operator in evaluation order.
    pub fn evaluate(&self, context: &Context<'_>) -> Result<i64, Diagnostic<Unavailable>> {
        self.evaluate_with_mapping(context, None)
    }

    /// Evaluate with the mapping captured for this observation or cut.
    /// Never supply a later live mapping for a historical observation.
    ///
    /// # Errors
    /// A mismatched source or unavailable mapping fails before any operand.
    pub fn evaluate_scoped(
        &self,
        context: &Context<'_>,
        mapping: LocationScope,
    ) -> Result<i64, Diagnostic<Unavailable>> {
        self.evaluate_with_mapping(context, Some(mapping))
    }

    fn evaluate_with_mapping(
        &self,
        context: &Context<'_>,
        mapping: Option<LocationScope>,
    ) -> Result<i64, Diagnostic<Unavailable>> {
        if let Some(&(offset, expected)) = self.guard.as_deref() {
            if context.cpu_source() != expected.cpu() {
                return Err(Diagnostic {
                    offset,
                    reason: Unavailable::WrongCpu,
                });
            }
            if mapping != Some(expected) {
                return Err(Diagnostic {
                    offset,
                    reason: Unavailable::NotCaptured,
                });
            }
        }
        let mut budget = MAX_PEEK_BYTES;
        self.eval(self.nodes.len() - 1, context, &mut budget)
    }

    #[allow(clippy::too_many_lines)]
    fn eval(
        &self,
        index: usize,
        ctx: &Context<'_>,
        budget: &mut u8,
    ) -> Result<i64, Diagnostic<Unavailable>> {
        let node = self.nodes[index];
        let error = |reason| Diagnostic {
            offset: usize::from(node.offset),
            reason,
        };
        let mut child = |index: u8| self.eval(usize::from(index), ctx, budget);
        match node.op {
            Op::Constant(n) => Ok(n),
            Op::Field(field) => ctx
                .field(field)
                .ok_or_else(|| error(Unavailable::NotCaptured)),
            Op::Register(reg) => ctx.register(reg).map_err(error),
            Op::SnesRegister(source, name) => ctx.snes_register(source, name).map_err(error),
            Op::A5200Operand(operand) => match ctx {
                Context::A5200(ctx) => operand
                    .read(*ctx)
                    .ok_or_else(|| error(Unavailable::NotCaptured)),
                _ => Err(error(Unavailable::WrongCpu)),
            },
            Op::A8Operand(operand) => match ctx {
                Context::A8(ctx) => operand
                    .read(*ctx)
                    .ok_or_else(|| error(Unavailable::NotCaptured)),
                _ => Err(error(Unavailable::WrongCpu)),
            },
            Op::PceOperand(operand) => match ctx {
                Context::Pce(ctx) => operand
                    .read(*ctx)
                    .ok_or_else(|| error(Unavailable::NotCaptured)),
                _ => Err(error(Unavailable::WrongCpu)),
            },
            Op::NeoGeoOperand(operand) => match ctx {
                Context::NeoGeo(sample) => operand.read(sample).map_err(error),
                _ => Err(error(Unavailable::WrongCpu)),
            },
            Op::NesOperand(operand) => ctx.nes_operand(operand).map_err(error),
            Op::PcfxOperand(operand) => match ctx {
                Context::Pcfx(ctx) => Ok(operand.read(ctx)),
                _ => Err(error(Unavailable::WrongCpu)),
            },
            Op::GbaRegister(index) => match ctx {
                Context::Gba { registers, .. } => Ok(i64::from(registers[index])),
                _ => Err(error(Unavailable::WrongCpu)),
            },
            Op::A7800Position(position) => ctx.a7800_position(position).map_err(error),
            Op::Unary(op, inner) => Ok(op.apply(child(inner)?)),
            Op::Binary(op, lhs, rhs) => {
                let left = child(lhs)?;
                match op {
                    Binary::LogicalAnd if left == 0 => Ok(0),
                    Binary::LogicalOr if left != 0 => Ok(1),
                    _ => op.apply(left, child(rhs)?).map_err(error),
                }
            }
            Op::Peek {
                space,
                width,
                little,
                address,
            } => {
                let address = child(address)?;
                *budget = budget
                    .checked_sub(width)
                    .ok_or_else(|| error(Unavailable::ByteBudget))?;
                let invalid = || error(Unavailable::Storage(top_core::PeekError::Unmapped));
                let base = u32::try_from(address).map_err(|_| invalid())?;
                if base > space.mask() - u32::from(width - 1) {
                    return Err(invalid());
                }
                let mut value = 0;
                for i in 0..width {
                    let address = base + u32::from(i);
                    let byte = match space {
                        PeekSpace::Md(cpu) => ctx.byte(cpu, address),
                        PeekSpace::Snes(space) => ctx.snes_byte(space, address),
                        PeekSpace::A5200 => match ctx {
                            Context::A5200(ctx) => {
                                Ok((ctx.peek)(u16::try_from(address).map_err(|_| invalid())?))
                            }
                            _ => Err(Unavailable::WrongCpu),
                        },
                        PeekSpace::A8 => match ctx {
                            Context::A8(ctx) => Ok((ctx.sally.peek)(
                                u16::try_from(address).map_err(|_| invalid())?,
                            )),
                            _ => Err(Unavailable::WrongCpu),
                        },
                        PeekSpace::Pce { physical } => match ctx {
                            Context::Pce(ctx) => {
                                (ctx.peek)(physical, address).ok_or(Unavailable::NotCaptured)
                            }
                            _ => Err(Unavailable::WrongCpu),
                        },
                        PeekSpace::Nes(space) => ctx.nes_byte(space, address),
                        PeekSpace::A7800(device) => ctx.a7800_byte(device, address),
                        PeekSpace::Gba => match ctx {
                            Context::Gba { peek, .. } => {
                                peek(address).ok_or(Unavailable::NotCaptured)
                            }
                            _ => Err(Unavailable::WrongCpu),
                        },
                        PeekSpace::Pcfx { io } => match ctx {
                            Context::Pcfx(ctx) => (ctx.cpu.peek)(io, address)
                                .ok_or(Unavailable::Storage(top_core::PeekError::Unmapped)),
                            _ => Err(Unavailable::WrongCpu),
                        },
                    }
                    .map_err(error)?;
                    let shift = if little { i } else { width - 1 - i };
                    value |= i64::from(byte) << (shift * 8);
                }
                Ok(value)
            }
        }
    }
}
