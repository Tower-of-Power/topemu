// SPDX-License-Identifier: MPL-2.0
//! Conditions for TLCS-900/H rules (`docs/debug-expressions.md`, Pocket section).
//!
//! A condition belongs to one CPU. The TLCS-900/H names are below. The sound Z80's are the
//! Mega Drive's: `z80.A`, `z80.AF'`, `z80.IX`, `z80.SP`, `z80.IFF1`... (`docs/debug-expressions.md`)
//! with the registers at the start of the instruction, and its peeks name the space `z80`
//! and a 16-bit address of the Z80 map: the shared RAM and the mailbox latch.
//!
//! The language is the one of the Mega Drive debugger: signed 64-bit wrapping
//! arithmetic, the same operators and precedence, the same casts, the same
//! short-circuit and `Unavailable` rules, and the same limits. Only the names
//! differ. A condition is compiled once, then evaluated against the registers at
//! the start of an instruction and a side-effect-free view of the 24-bit map.
//!
//! Names:
//!
//! - `pc` is the address of the instruction, `tick` the cut's scheduler edge.
//! - `tlcs.XWA0`..`tlcs.XHL3` are the 32-bit bank registers, `tlcs.WA0`.. their low
//!   words and `tlcs.W0`, `tlcs.A0`, `tlcs.B0`... the bytes. `tlcs.XWA` and the other
//!   unnumbered 32-bit and 16-bit names address the current bank (`RFP`).
//! - `tlcs.XIX`, `tlcs.XIY`, `tlcs.XIZ` and `tlcs.XSP` are the shared 32-bit registers.
//! - `tlcs.PC` is the instruction address, `tlcs.SR` the status register and
//!   `tlcs.F'` the alternate flags. The flags are `tlcs.S`, `Z`, `H`, `V`, `N` and `C`.
//!   `tlcs.IFF` is the interrupt mask, `tlcs.RFP` the register file pointer,
//!   `tlcs.SYSM` and `tlcs.MAX` the mode bits.
//! - `peek8`, `peek16be`, `peek16le`, `peek32be` and `peek32le` take the space `tlcs`
//!   and a 24-bit address. The I/O area `$000000`–`$0000FF` is refused, because
//!   its registers carry hardware behaviour. Everything else is read as the CPU
//!   would see it at the cut, without side effects.

use alloc::vec::Vec;
use top_core::{ngp::Registers, observe::Z80Sample};
use top_probe::expression::Z80Register;

pub const MAX_SOURCE_BYTES: usize = 4096;
pub const MAX_NODES: usize = 128;
pub const MAX_DEPTH: u8 = 32;
pub const MAX_PEEK_BYTES: u8 = 32;
const ADDRESS_MASK: u32 = 0xff_ffff;
const Z80_MASK: u32 = 0xffff;

/// The CPU a condition is written for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cpu {
    Tlcs,
    Z80,
}

impl Cpu {
    const fn mask(self) -> u32 {
        match self {
            Self::Tlcs => ADDRESS_MASK,
            Self::Z80 => Z80_MASK,
        }
    }

    const fn space(self) -> &'static str {
        match self {
            Self::Tlcs => "tlcs",
            Self::Z80 => "z80",
        }
    }
}

/// The registers a condition reads, at the start of the instruction.
#[derive(Clone, Copy)]
pub enum Regs<'a> {
    Tlcs(&'a Registers),
    Z80(&'a Z80Sample),
}

/// A zero-based UTF-8 byte offset and the reason.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Diagnostic<E> {
    pub offset: usize,
    pub reason: E,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParseError {
    ExpectedOperand,
    Expected(&'static str),
    UnexpectedToken,
    UnknownName,
    /// A register of the other CPU.
    WrongCpu,
    InvalidLiteral,
    SourceTooLong,
    TooManyNodes,
    TooDeep,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unavailable {
    /// A peek at the I/O area, at an address no storage answers, or outside the map.
    Refused,
    ByteBudget,
    DivisionByZero,
}

impl Unavailable {
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::Refused => "refused peek",
            Self::ByteBudget => "peek byte budget",
            Self::DivisionByZero => "division by zero",
        }
    }
}

/// What a condition can observe.
pub struct Context<'a> {
    /// Registers at the start of the instruction.
    pub registers: Regs<'a>,
    /// Address of the instruction.
    pub pc: u32,
    pub tick: u64,
    /// Side-effect-free byte at an address of the CPU's map, or `None` where no storage
    /// answers.
    pub peek: &'a dyn Fn(u32) -> Option<u8>,
}

#[derive(Clone, Copy, Debug)]
enum Register {
    /// A bank register: bank, pair (0 XWA, 1 XBC, 2 XDE, 3 XHL), lane.
    Bank {
        bank: Option<u8>,
        pair: u8,
        lane: Lane,
    },
    Shared(u8),
    Pc,
    Sr,
    FAlt,
    Flag(u8),
    Iff,
    Rfp,
    Z80(Z80Register),
}

#[derive(Clone, Copy, Debug)]
enum Lane {
    Long,
    Word,
    High,
    Low,
}

#[derive(Clone, Copy, Debug)]
enum Field {
    Pc,
    Tick,
}

#[derive(Clone, Copy, Debug)]
enum Unary {
    Plus,
    Neg,
    Not,
    Invert,
    Cast { bits: u8, signed: bool },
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

#[derive(Clone, Copy, Debug)]
enum Op {
    Constant(i64),
    Field(Field),
    Register(Register),
    Unary(Unary, u8),
    Binary(Binary, u8, u8),
    Peek {
        width: u8,
        little: bool,
        address: u8,
    },
}

#[derive(Clone, Copy, Debug)]
struct Node {
    offset: u16,
    op: Op,
}

/// A compiled condition.
#[derive(Debug)]
pub struct Condition {
    nodes: Vec<Node>,
    peeks: bool,
    cpu: Cpu,
}

impl Condition {
    /// Whether evaluation reads memory. A condition that does not is a function of the
    /// instruction-start registers alone.
    #[must_use]
    pub const fn peeks(&self) -> bool {
        self.peeks
    }

    /// # Errors
    /// A positioned syntax, name or resource-limit error.
    #[cfg(test)]
    pub fn compile(source: &str) -> Result<Self, Diagnostic<ParseError>> {
        Self::compile_for(source, Cpu::Tlcs)
    }

    /// # Errors
    /// A positioned syntax, name or resource-limit error. A register of the other CPU is
    /// [`ParseError::WrongCpu`].
    pub fn compile_for(source: &str, cpu: Cpu) -> Result<Self, Diagnostic<ParseError>> {
        if source.len() > MAX_SOURCE_BYTES {
            let mut offset = MAX_SOURCE_BYTES;
            while !source.is_char_boundary(offset) {
                offset -= 1;
            }
            return Err(Diagnostic {
                offset,
                reason: ParseError::SourceTooLong,
            });
        }
        let mut parser = Parser {
            input: source,
            offset: 0,
            nodes: Vec::new(),
            peeks: false,
            cpu,
        };
        parser.expr(1, 1)?;
        if !parser.token().is_empty() {
            return Err(parser.error(ParseError::UnexpectedToken));
        }
        Ok(Self {
            nodes: parser.nodes,
            peeks: parser.peeks,
            cpu,
        })
    }

    /// Evaluate only the operands reached from the root.
    ///
    /// # Errors
    /// The first unavailable operand or failing operator in evaluation order.
    pub fn evaluate(&self, context: &Context<'_>) -> Result<i64, Diagnostic<Unavailable>> {
        let mut budget = MAX_PEEK_BYTES;
        self.eval(self.nodes.len() - 1, context, &mut budget)
    }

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
            Op::Field(Field::Pc) => Ok(i64::from(ctx.pc & self.cpu.mask())),
            Op::Field(Field::Tick) => Ok(i64::from_ne_bytes(ctx.tick.to_ne_bytes())),
            Op::Register(register) => Ok(register.read(ctx)),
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
                width,
                little,
                address,
            } => {
                let address = child(address)?;
                *budget = budget
                    .checked_sub(width)
                    .ok_or_else(|| error(Unavailable::ByteBudget))?;
                // The TLCS-900/H refuses its I/O area, whose registers carry hardware behaviour.
                let floor = if self.cpu == Cpu::Tlcs { 0x100 } else { 0 };
                let base = u32::try_from(address)
                    .ok()
                    .filter(|&base| {
                        (floor..=self.cpu.mask() - (u32::from(width) - 1)).contains(&base)
                    })
                    .ok_or_else(|| error(Unavailable::Refused))?;
                let mut value = 0_i64;
                for i in 0..width {
                    let byte = (ctx.peek)(base + u32::from(i))
                        .ok_or_else(|| error(Unavailable::Refused))?;
                    let shift = if little { i } else { width - 1 - i };
                    value |= i64::from(byte) << (u32::from(shift) * 8);
                }
                Ok(value)
            }
        }
    }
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

impl Register {
    fn parse(name: &str) -> Option<Self> {
        let name = name.to_ascii_uppercase();
        let name = name.as_str();
        let fixed = match name {
            "XIX" => Some(Self::Shared(0)),
            "XIY" => Some(Self::Shared(1)),
            "XIZ" => Some(Self::Shared(2)),
            "XSP" => Some(Self::Shared(3)),
            "PC" => Some(Self::Pc),
            "SR" => Some(Self::Sr),
            "F'" => Some(Self::FAlt),
            "C" => Some(Self::Flag(0)),
            "N" => Some(Self::Flag(1)),
            "V" => Some(Self::Flag(2)),
            "H" => Some(Self::Flag(4)),
            "Z" => Some(Self::Flag(6)),
            "S" => Some(Self::Flag(7)),
            "SYSM" => Some(Self::Flag(15)),
            "MAX" => Some(Self::Flag(11)),
            "IFF" => Some(Self::Iff),
            "RFP" => Some(Self::Rfp),
            _ => None,
        };
        if fixed.is_some() {
            return fixed;
        }
        // The current bank has no byte names: `H` and `C` are flags.
        let (stem, bank) = match name.as_bytes().last()? {
            digit @ b'0'..=b'3' => (&name[..name.len() - 1], Some(digit - b'0')),
            _ => (name, None),
        };
        let (pair, lane) = match stem {
            "XWA" => (0, Lane::Long),
            "XBC" => (1, Lane::Long),
            "XDE" => (2, Lane::Long),
            "XHL" => (3, Lane::Long),
            "WA" => (0, Lane::Word),
            "BC" => (1, Lane::Word),
            "DE" => (2, Lane::Word),
            "HL" => (3, Lane::Word),
            _ if bank.is_some() => match stem {
                "W" => (0, Lane::High),
                "A" => (0, Lane::Low),
                "B" => (1, Lane::High),
                "C" => (1, Lane::Low),
                "D" => (2, Lane::High),
                "E" => (2, Lane::Low),
                "H" => (3, Lane::High),
                "L" => (3, Lane::Low),
                _ => return None,
            },
            _ => return None,
        };
        Some(Self::Bank { bank, pair, lane })
    }

    fn read(self, ctx: &Context<'_>) -> i64 {
        let regs = match (self, ctx.registers) {
            (Self::Z80(register), Regs::Z80(sample)) => return register.read(sample),
            (Self::Z80(_), Regs::Tlcs(_)) | (_, Regs::Z80(_)) => {
                unreachable!("a condition only names the registers of its own CPU")
            }
            (_, Regs::Tlcs(regs)) => regs,
        };
        match self {
            Self::Bank { bank, pair, lane } => {
                let bank = bank.unwrap_or_else(|| regs.bank());
                let long = regs.banks[usize::from(bank)][usize::from(pair)];
                match lane {
                    Lane::Long => long.into(),
                    Lane::Word => (long & 0xffff).into(),
                    Lane::High => ((long >> 8) & 0xff).into(),
                    Lane::Low => (long & 0xff).into(),
                }
            }
            Self::Shared(index) => regs.index[usize::from(index)].into(),
            Self::Pc => i64::from(ctx.pc & ADDRESS_MASK),
            Self::Sr => regs.sr.into(),
            Self::FAlt => regs.f_alt.into(),
            Self::Flag(bit) => ((regs.sr >> bit) & 1).into(),
            Self::Iff => ((regs.sr >> 12) & 7).into(),
            Self::Rfp => regs.bank().into(),
            Self::Z80(_) => unreachable!("handled above"),
        }
    }
}

type Error = Diagnostic<ParseError>;

#[derive(Clone, Copy)]
struct Term {
    id: u8,
    height: u8,
}

struct Parser<'a> {
    input: &'a str,
    offset: usize,
    nodes: Vec<Node>,
    peeks: bool,
    cpu: Cpu,
}

impl<'a> Parser<'a> {
    fn token(&mut self) -> &'a str {
        let rest = &self.input[self.offset..];
        let text = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
        self.offset = self.input.len() - text.len();
        if let Some(op) = ["&&", "||", "==", "!=", "<=", ">=", "<<", ">>"]
            .into_iter()
            .find(|op| text.starts_with(op))
        {
            return op;
        }
        let len = text
            .bytes()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'\'' | b'$'))
            .count();
        if len > 0 {
            &text[..len]
        } else {
            &text[..text.chars().next().map_or(0, char::len_utf8)]
        }
    }

    fn error(&self, reason: ParseError) -> Error {
        Error {
            offset: self.offset,
            reason,
        }
    }

    fn expect(&mut self, expected: &'static str) -> Result<(), Error> {
        if self.token() != expected {
            return Err(self.error(ParseError::Expected(expected)));
        }
        self.offset += expected.len();
        Ok(())
    }

    fn node(&mut self, offset: usize, op: Op, height: u8) -> Result<Term, Error> {
        if height > MAX_DEPTH {
            return Err(Error {
                offset,
                reason: ParseError::TooDeep,
            });
        }
        if self.nodes.len() >= MAX_NODES {
            return Err(Error {
                offset,
                reason: ParseError::TooManyNodes,
            });
        }
        let id = u8::try_from(self.nodes.len()).expect("node limit fits in u8");
        self.nodes.push(Node {
            offset: u16::try_from(offset).expect("source limit fits in u16"),
            op,
        });
        Ok(Term { id, height })
    }

    fn expr(&mut self, precedence: u8, depth: u8) -> Result<Term, Error> {
        let token = self.token();
        let start = self.offset;
        if depth > MAX_DEPTH {
            return Err(self.error(ParseError::TooDeep));
        }
        self.offset += token.len();
        let mut left = self.primary(token, start, depth)?;
        loop {
            let token = self.token();
            let Some((level, op)) = binary(token).filter(|(level, _)| *level >= precedence) else {
                break;
            };
            let start = self.offset;
            self.offset += token.len();
            let right = self.expr(level + 1, depth + 1)?;
            left = self.node(
                start,
                Op::Binary(op, left.id, right.id),
                1 + left.height.max(right.height),
            )?;
        }
        Ok(left)
    }

    fn primary(&mut self, token: &str, start: usize, depth: u8) -> Result<Term, Error> {
        if token == "(" {
            let term = self.expr(1, depth + 1)?;
            self.expect(")")?;
            return Ok(term);
        }
        let unary = match token {
            "!" => Some(Unary::Not),
            "~" => Some(Unary::Invert),
            "-" => Some(Unary::Neg),
            "+" => Some(Unary::Plus),
            _ => None,
        };
        if let Some(op) = unary {
            let term = self.expr(11, depth + 1)?;
            return self.node(start, Op::Unary(op, term.id), term.height + 1);
        }
        if let Some((width, little)) = match token {
            "peek8" => Some((1, false)),
            "peek16be" => Some((2, false)),
            "peek16le" => Some((2, true)),
            "peek32be" => Some((4, false)),
            "peek32le" => Some((4, true)),
            _ => None,
        } {
            self.expect("(")?;
            self.expect(self.cpu.space())?;
            self.expect(",")?;
            let addr = self.expr(1, depth + 1)?;
            self.expect(")")?;
            self.peeks = true;
            return self.node(
                start,
                Op::Peek {
                    width,
                    little,
                    address: addr.id,
                },
                addr.height + 1,
            );
        }
        if let Some(bits) = match token {
            "u8" | "s8" => Some(8),
            "u16" | "s16" => Some(16),
            "u32" | "s32" => Some(32),
            _ => None,
        } {
            self.expect("(")?;
            let arg = self.expr(1, depth + 1)?;
            self.expect(")")?;
            return self.node(
                start,
                Op::Unary(
                    Unary::Cast {
                        bits,
                        signed: token.starts_with('s'),
                    },
                    arg.id,
                ),
                arg.height + 1,
            );
        }
        self.atom(token, start)
    }

    fn atom(&mut self, token: &str, start: usize) -> Result<Term, Error> {
        let error = |reason| Error {
            offset: start,
            reason,
        };
        let Some(first) = token.as_bytes().first() else {
            return Err(error(ParseError::ExpectedOperand));
        };
        let op = if first.is_ascii_digit() || *first == b'$' {
            let (digits, radix) =
                if let Some(hex) = token.strip_prefix('$').or_else(|| token.strip_prefix("0x")) {
                    (hex, 16)
                } else if let Some(bin) = token.strip_prefix("0b") {
                    (bin, 2)
                } else {
                    (token, 10)
                };
            let n = u64::from_str_radix(digits, radix)
                .map_err(|_| error(ParseError::InvalidLiteral))?;
            Op::Constant(i64::from_ne_bytes(n.to_ne_bytes()))
        } else if token == "pc" {
            Op::Field(Field::Pc)
        } else if token == "tick" {
            Op::Field(Field::Tick)
        } else if let Some(name) = token
            .strip_prefix("tlcs.")
            .filter(|_| self.cpu == Cpu::Tlcs)
        {
            Op::Register(Register::parse(name).ok_or_else(|| error(ParseError::UnknownName))?)
        } else if let Some(name) = token.strip_prefix("z80.").filter(|_| self.cpu == Cpu::Z80) {
            let name = name.to_ascii_uppercase();
            Op::Register(Register::Z80(
                Z80Register::parse(&name).ok_or_else(|| error(ParseError::UnknownName))?,
            ))
        } else if token.starts_with("tlcs.") || token.starts_with("z80.") {
            return Err(error(ParseError::WrongCpu));
        } else {
            return Err(error(if first.is_ascii_alphabetic() {
                ParseError::UnknownName
            } else {
                ParseError::ExpectedOperand
            }));
        };
        self.node(start, op, 1)
    }
}

fn binary(token: &str) -> Option<(u8, Binary)> {
    Some(match token {
        "||" => (1, Binary::LogicalOr),
        "&&" => (2, Binary::LogicalAnd),
        "|" => (3, Binary::Or),
        "^" => (4, Binary::Xor),
        "&" => (5, Binary::And),
        "==" => (6, Binary::Eq),
        "!=" => (6, Binary::Ne),
        "<" => (7, Binary::Lt),
        "<=" => (7, Binary::Le),
        ">" => (7, Binary::Gt),
        ">=" => (7, Binary::Ge),
        "<<" => (8, Binary::Shl),
        ">>" => (8, Binary::Shr),
        "+" => (9, Binary::Add),
        "-" => (9, Binary::Sub),
        "*" => (10, Binary::Mul),
        "/" => (10, Binary::Div),
        "%" => (10, Binary::Rem),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(source: &str, regs: &Registers, memory: &[(u32, u8)]) -> Result<i64, Unavailable> {
        let peek = |address: u32| {
            Some(
                memory
                    .iter()
                    .find(|&&(a, _)| a == address)
                    .map_or(0, |&(_, v)| v),
            )
        };
        Condition::compile(source)
            .expect("compiles")
            .evaluate(&Context {
                registers: Regs::Tlcs(regs),
                pc: 0xff_0123,
                tick: 77,
                peek: &peek,
            })
            .map_err(|d| d.reason)
    }

    fn z80_sample() -> Z80Sample {
        Z80Sample {
            pairs: [0x1280, 0x3456, 0x789a, 0xbcde],
            alternate: [0x0102, 0x0304, 0x0506, 0x0708],
            ix: 0x1111,
            iy: 0x2222,
            pc: 0x0123,
            sp: 0x0ff0,
            i: 0x3f,
            r: 0x55,
            iff1: true,
            iff2: false,
            im: 1,
        }
    }

    fn eval_z80(source: &str, memory: &[(u32, u8)]) -> Result<i64, Unavailable> {
        let peek = |address: u32| memory.iter().find(|&&(a, _)| a == address).map(|&(_, v)| v);
        let sample = z80_sample();
        Condition::compile_for(source, Cpu::Z80)
            .expect("compiles")
            .evaluate(&Context {
                registers: Regs::Z80(&sample),
                pc: 0x1_0123,
                tick: 9,
                peek: &peek,
            })
            .map_err(|d| d.reason)
    }

    fn tree(depth: u8) -> alloc::string::String {
        if depth == 0 {
            return "1".into();
        }
        alloc::format!("({}+{})", tree(depth - 1), tree(depth - 1))
    }

    fn registers() -> Registers {
        let mut regs = Registers::COLD;
        regs.banks[0][0] = 0x1234_5678;
        regs.banks[2][3] = 0x0000_beef;
        regs.index[3] = 0x6000;
        // RFP 2, flags Z and C, IFF 5.
        regs.sr = 0x8800 | (5 << 12) | (2 << 8) | 0x41;
        regs
    }

    #[test]
    fn registers_flags_and_fields_read_the_instruction_start_state() {
        let regs = registers();
        for (source, value) in [
            ("tlcs.XWA0", 0x1234_5678),
            ("tlcs.WA0", 0x5678),
            ("tlcs.W0", 0x56),
            ("tlcs.A0", 0x78),
            ("tlcs.XHL2", 0xbeef),
            ("tlcs.XHL", 0xbeef),
            ("tlcs.L2", 0xef),
            ("tlcs.xsp", 0x6000),
            ("tlcs.Z && tlcs.C", 1),
            ("tlcs.S || tlcs.N", 0),
            ("tlcs.IFF", 5),
            ("tlcs.RFP", 2),
            ("pc", 0xff_0123),
            ("tlcs.PC", 0xff_0123),
            ("tick", 77),
        ] {
            assert_eq!(eval(source, &regs, &[]), Ok(value), "{source}");
        }
    }

    #[test]
    fn z80_registers_use_the_shared_names_and_the_instruction_start_sample() {
        for (source, value) in [
            ("z80.A", 0x12),
            ("z80.a", 0x12),
            ("z80.F", 0x80),
            ("z80.AF", 0x1280),
            ("z80.B", 0x34),
            ("z80.HL", 0xbcde),
            ("z80.L", 0xde),
            ("z80.AF'", 0x0102),
            ("z80.H'", 0x07),
            ("z80.IX", 0x1111),
            ("z80.IY", 0x2222),
            ("z80.SP", 0x0ff0),
            ("z80.PC", 0x0123),
            ("z80.I", 0x3f),
            ("z80.R", 0x55),
            ("z80.IFF1", 1),
            ("z80.IFF2", 0),
            ("z80.IM", 1),
            // The instruction address of the Z80 is 16 bits.
            ("pc", 0x0123),
            ("tick", 9),
            ("z80.SP == $0ff0 && z80.A == $12", 1),
        ] {
            assert_eq!(eval_z80(source, &[]), Ok(value), "{source}");
        }
        assert_eq!(
            Condition::compile_for("tlcs.XWA0", Cpu::Z80).err(),
            Some(Diagnostic {
                offset: 0,
                reason: ParseError::WrongCpu
            })
        );
        assert_eq!(
            Condition::compile_for("z80.QQ", Cpu::Z80)
                .err()
                .map(|d| d.reason),
            Some(ParseError::UnknownName)
        );
    }

    #[test]
    fn z80_peeks_read_the_z80_map_and_refuse_what_no_storage_answers() {
        let memory = [(0x0f00, 0x34), (0x0f01, 0x12), (0x8000, 0x7e)];
        assert_eq!(eval_z80("peek8(z80, $0f00)", &memory), Ok(0x34));
        assert_eq!(eval_z80("peek16le(z80, $0f00)", &memory), Ok(0x1234));
        assert_eq!(eval_z80("peek16be(z80, $0f00)", &memory), Ok(0x3412));
        assert_eq!(eval_z80("peek8(z80, $8000)", &memory), Ok(0x7e));
        // A device or open address, a read past the 16-bit map, and a TLCS space.
        for source in [
            "peek8(z80, $4000)",
            "peek16le(z80, $ffff)",
            "peek8(z80, -1)",
        ] {
            assert_eq!(
                eval_z80(source, &memory),
                Err(Unavailable::Refused),
                "{source}"
            );
        }
        assert_eq!(
            Condition::compile_for("peek8(tlcs, 0)", Cpu::Z80).err(),
            Some(Diagnostic {
                offset: 6,
                reason: ParseError::Expected("z80")
            })
        );
    }

    #[test]
    fn arithmetic_and_short_circuit_follow_the_shared_language() {
        let regs = registers();
        assert_eq!(eval("1 + 2 * 3 << 1", &regs, &[]), Ok(14));
        assert_eq!(eval("s8($80) < 0", &regs, &[]), Ok(1));
        assert_eq!(eval("u8(-1) == 255", &regs, &[]), Ok(1));
        assert_eq!(eval("1 << 64", &regs, &[]), Ok(1));
        assert_eq!(eval("1 / 0", &regs, &[]), Err(Unavailable::DivisionByZero));
        // The right operand of a decisive left operand is not evaluated.
        assert_eq!(eval("0 && 1 / 0", &regs, &[]), Ok(0));
        assert_eq!(eval("1 || 1 / 0", &regs, &[]), Ok(1));
        assert_eq!(
            eval("1 && 1 / 0", &regs, &[]),
            Err(Unavailable::DivisionByZero)
        );
    }

    #[test]
    fn peeks_read_bytes_in_both_orders_and_refuse_the_io_area() {
        let regs = registers();
        let memory = [
            (0x4000, 0x11),
            (0x4001, 0x22),
            (0x4002, 0x33),
            (0x4003, 0x44),
        ];
        assert_eq!(eval("peek8(tlcs, $4000)", &regs, &memory), Ok(0x11));
        assert_eq!(eval("peek16le(tlcs, $4000)", &regs, &memory), Ok(0x2211));
        assert_eq!(eval("peek16be(tlcs, $4000)", &regs, &memory), Ok(0x1122));
        assert_eq!(
            eval("peek32le(tlcs, $4000)", &regs, &memory),
            Ok(0x4433_2211)
        );
        assert_eq!(
            eval("peek32be(tlcs, $4000)", &regs, &memory),
            Ok(0x1122_3344)
        );
        assert_eq!(
            eval("peek8(tlcs, $80)", &regs, &memory),
            Err(Unavailable::Refused)
        );
        assert_eq!(
            eval("peek16le(tlcs, $ffffff)", &regs, &memory),
            Err(Unavailable::Refused)
        );
        assert_eq!(
            eval("peek8(tlcs, -1)", &regs, &memory),
            Err(Unavailable::Refused)
        );
        // 32 bytes in total are allowed, the next peek is not.
        let source = "peek32le(tlcs, $4000)";
        let eight = alloc::vec![source; 8].join(" + ");
        assert!(eval(&eight, &regs, &memory).is_ok());
        let nine = alloc::vec![source; 9].join(" + ");
        assert_eq!(eval(&nine, &regs, &memory), Err(Unavailable::ByteBudget));
    }

    #[test]
    fn syntax_errors_are_positioned() {
        for (source, offset, reason) in [
            ("", 0, ParseError::ExpectedOperand),
            ("tlcs.XWA0 ==", 12, ParseError::ExpectedOperand),
            ("tlcs.QQ", 0, ParseError::UnknownName),
            ("m68k.D0", 0, ParseError::UnknownName),
            ("(1", 2, ParseError::Expected(")")),
            ("1 2", 2, ParseError::UnexpectedToken),
            ("peek8(z80, 0)", 6, ParseError::Expected("tlcs")),
            ("z80.A", 0, ParseError::WrongCpu),
            ("99999999999999999999", 0, ParseError::InvalidLiteral),
        ] {
            assert_eq!(
                Condition::compile(source).err(),
                Some(Diagnostic { offset, reason }),
                "{source:?}"
            );
        }
        // A balanced tree stays shallow but has too many nodes.
        assert!(Condition::compile(&tree(5)).is_ok());
        assert_eq!(
            Condition::compile(&tree(7)).err().map(|d| d.reason),
            Some(ParseError::TooManyNodes)
        );
        // `H` is the half-carry flag, `H0` a byte of bank 0.
        assert!(Condition::compile("tlcs.H + tlcs.H0").is_ok());
        let long = "1+".repeat(200) + "1";
        assert_eq!(
            Condition::compile(&long).err().map(|d| d.reason),
            Some(ParseError::TooDeep)
        );
        assert!(!Condition::compile("tlcs.Z").unwrap().peeks());
        assert!(Condition::compile("peek8(tlcs, 0x4000)").unwrap().peeks());
    }
}
