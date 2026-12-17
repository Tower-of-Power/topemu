// SPDX-License-Identifier: MPL-2.0
//! Conditions for Atari 2600 rules (`docs/debug-expressions.md`, Atari 2600 section).
//!
//! The language is the one of the Mega Drive debugger: signed 64-bit wrapping
//! arithmetic, the same operators and precedence, casts, short-circuit and
//! `Unavailable` rules and the same limits. A condition is compiled once, then
//! evaluated against the registers at the start of an instruction, the beam at
//! the cut and a side-effect-free view of the 13-bit bus.
//!
//! Names (case-insensitive):
//!
//! - `pc` is the address of the instruction and `tick` the cut's scheduler edge.
//! - `cpu.A`, `cpu.X`, `cpu.Y`, `cpu.S` and `cpu.P` are the 8-bit registers
//!   and `cpu.PC` the 16-bit program counter. `cpu.N`, `cpu.V`, `cpu.D`,
//!   `cpu.I`, `cpu.Z` and `cpu.C` are the flags, each 0 or 1.
//! - `scanline` (or `line`) counts lines since the start of the field,
//!   `clock` counts colour clocks since the start of the line, and `frame`
//!   counts completed fields. They read the beam at the cut.
//! - Every TIA and RIOT register name is the constant address of the register,
//!   so that `peek8(a2600, INTIM) < 3` and `peek8(a2600, CXP0FB) & $80` read
//!   the live register. The TIA names are `VSYNC`..`CXCLR` for the write map
//!   and `CXM0P`..`INPT5` for the read map (both start at `$00`). The RIOT names
//!   are `SWCHA`, `SWACNT`, `SWCHB`, `SWBCNT`, `INTIM`, `INSTAT`, `TIM1T`,
//!   `TIM8T`, `TIM64T` and `T1024T`.
//! - `peek8`, `peek16le` and `peek16be` take the space `a2600` and a bus
//!   address. The address is taken modulo the 13-bit bus, as the 6507 sees it.
//!   A peek reads the byte the CPU would read, without changing any register,
//!   latch or bank. At most 32 bytes can be read in one evaluation.
//! - `u8`, `u16`, `u32`, `s8`, `s16` and `s32` truncate and extend.

use alloc::vec::Vec;
use top_core::a2600::Registers;

pub const MAX_SOURCE_BYTES: usize = 4096;
pub const MAX_NODES: usize = 128;
pub const MAX_DEPTH: u8 = 32;
pub const MAX_PEEK_BYTES: u8 = 32;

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
    InvalidLiteral,
    SourceTooLong,
    TooManyNodes,
    TooDeep,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unavailable {
    DivisionByZero,
    ByteBudget,
}

impl Unavailable {
    /// A short phrase for the hit log.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::DivisionByZero => "division by zero",
            Self::ByteBudget => "more than 32 bytes read",
        }
    }
}

/// The beam at the cut, from the TIA's timing shell.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Beam {
    pub frame: u64,
    pub line: u16,
    pub clock: u16,
}

/// What an evaluation reads.
pub struct Context<'a> {
    /// The registers at the start of the instruction.
    pub registers: Registers,
    /// The address of the instruction.
    pub pc: u32,
    /// The scheduler edge of the cut.
    pub tick: u64,
    pub beam: Beam,
    /// A side-effect-free read of the 13-bit bus.
    pub peek: &'a dyn Fn(u16) -> u8,
}

#[derive(Clone, Copy, Debug)]
enum Var {
    Pc,
    Tick,
    Line,
    Clock,
    Frame,
    A,
    X,
    Y,
    S,
    P,
    RegPc,
    Flag(u8),
}

#[derive(Clone, Copy, Debug)]
enum Unary {
    Plus,
    Neg,
    Not,
    Invert,
    Cast { bits: u8, signed: bool },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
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
    Var(Var),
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
}

/// TIA and RIOT register names and their bus addresses.
const REGISTERS: &[(&str, i64)] = &[
    ("VSYNC", 0x00),
    ("VBLANK", 0x01),
    ("WSYNC", 0x02),
    ("RSYNC", 0x03),
    ("NUSIZ0", 0x04),
    ("NUSIZ1", 0x05),
    ("COLUP0", 0x06),
    ("COLUP1", 0x07),
    ("COLUPF", 0x08),
    ("COLUBK", 0x09),
    ("CTRLPF", 0x0a),
    ("REFP0", 0x0b),
    ("REFP1", 0x0c),
    ("PF0", 0x0d),
    ("PF1", 0x0e),
    ("PF2", 0x0f),
    ("RESP0", 0x10),
    ("RESP1", 0x11),
    ("RESM0", 0x12),
    ("RESM1", 0x13),
    ("RESBL", 0x14),
    ("AUDC0", 0x15),
    ("AUDC1", 0x16),
    ("AUDF0", 0x17),
    ("AUDF1", 0x18),
    ("AUDV0", 0x19),
    ("AUDV1", 0x1a),
    ("GRP0", 0x1b),
    ("GRP1", 0x1c),
    ("ENAM0", 0x1d),
    ("ENAM1", 0x1e),
    ("ENABL", 0x1f),
    ("HMP0", 0x20),
    ("HMP1", 0x21),
    ("HMM0", 0x22),
    ("HMM1", 0x23),
    ("HMBL", 0x24),
    ("VDELP0", 0x25),
    ("VDELP1", 0x26),
    ("VDELBL", 0x27),
    ("RESMP0", 0x28),
    ("RESMP1", 0x29),
    ("HMOVE", 0x2a),
    ("HMCLR", 0x2b),
    ("CXCLR", 0x2c),
    ("CXM0P", 0x00),
    ("CXM1P", 0x01),
    ("CXP0FB", 0x02),
    ("CXP1FB", 0x03),
    ("CXM0FB", 0x04),
    ("CXM1FB", 0x05),
    ("CXBLPF", 0x06),
    ("CXPPMM", 0x07),
    ("INPT0", 0x08),
    ("INPT1", 0x09),
    ("INPT2", 0x0a),
    ("INPT3", 0x0b),
    ("INPT4", 0x0c),
    ("INPT5", 0x0d),
    ("SWCHA", 0x280),
    ("SWACNT", 0x281),
    ("SWCHB", 0x282),
    ("SWBCNT", 0x283),
    ("INTIM", 0x284),
    ("INSTAT", 0x285),
    ("TIM1T", 0x294),
    ("TIM8T", 0x295),
    ("TIM64T", 0x296),
    ("T1024T", 0x297),
];

/// The 6507 register name for a flag bit of `P`, from bit 7 down to bit 0.
const FLAGS: [(&str, u8); 6] = [("N", 7), ("V", 6), ("D", 3), ("I", 2), ("Z", 1), ("C", 0)];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Token {
    Number(i64),
    Name,
    Punct(&'static str),
    End,
}

struct Lexer<'a> {
    text: &'a str,
    pos: usize,
}

const PUNCT: [&str; 23] = [
    "<<", ">>", "<=", ">=", "==", "!=", "&&", "||", "+", "-", "*", "/", "%", "<", ">", "&", "^",
    "|", "~", "!", "(", ")", ",",
];

impl Lexer<'_> {
    fn skip(&mut self) {
        while self.text[self.pos..].starts_with(|c: char| c.is_ascii_whitespace()) {
            self.pos += 1;
        }
    }

    /// The next token and the byte range of its text.
    fn lex(&mut self) -> Result<(Token, usize, usize), Diagnostic<ParseError>> {
        self.skip();
        let start = self.pos;
        let rest = &self.text[start..];
        let Some(first) = rest.chars().next() else {
            return Ok((Token::End, start, start));
        };
        let error = |reason| Diagnostic {
            offset: start,
            reason,
        };
        if first.is_ascii_digit() || first == '$' {
            let len = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '$' || c == '_'))
                .unwrap_or(rest.len());
            let literal = &rest[..len];
            let (digits, radix) = if let Some(hex) = literal.strip_prefix('$') {
                (hex, 16)
            } else if let Some(hex) = literal.strip_prefix("0x").or(literal.strip_prefix("0X")) {
                (hex, 16)
            } else if let Some(bin) = literal.strip_prefix("0b").or(literal.strip_prefix("0B")) {
                (bin, 2)
            } else {
                (literal, 10)
            };
            let value = u64::from_str_radix(digits, radix)
                .map_err(|_| error(ParseError::InvalidLiteral))?;
            self.pos += len;
            // Bit 63 set is a negative number, as in the Mega Drive language.
            return Ok((
                Token::Number(i64::from_ne_bytes(value.to_ne_bytes())),
                start,
                self.pos,
            ));
        }
        if first.is_ascii_alphabetic() || first == '_' {
            let len = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
                .unwrap_or(rest.len());
            self.pos += len;
            return Ok((Token::Name, start, self.pos));
        }
        for punct in PUNCT {
            if rest.starts_with(punct) {
                self.pos += punct.len();
                return Ok((Token::Punct(punct), start, self.pos));
            }
        }
        Err(error(ParseError::UnexpectedToken))
    }
}

struct Parser<'a> {
    lexer: Lexer<'a>,
    token: Token,
    start: usize,
    end: usize,
    nodes: Vec<Node>,
}

type ParseResult<T> = Result<T, Diagnostic<ParseError>>;

impl Parser<'_> {
    fn advance(&mut self) -> ParseResult<()> {
        (self.token, self.start, self.end) = self.lexer.lex()?;
        Ok(())
    }

    fn error<T>(&self, reason: ParseError) -> ParseResult<T> {
        Err(Diagnostic {
            offset: self.start,
            reason,
        })
    }

    fn push(&mut self, offset: usize, op: Op) -> ParseResult<u8> {
        if self.nodes.len() == MAX_NODES {
            return Err(Diagnostic {
                offset,
                reason: ParseError::TooManyNodes,
            });
        }
        self.nodes.push(Node {
            offset: u16::try_from(offset).expect("source is at most 4096 bytes"),
            op,
        });
        Ok(u8::try_from(self.nodes.len() - 1).expect("at most 128 nodes"))
    }

    fn expect(&mut self, punct: &'static str) -> ParseResult<()> {
        if self.token == Token::Punct(punct) {
            self.advance()
        } else {
            self.error(ParseError::Expected(punct))
        }
    }

    fn binary_level(&mut self, level: usize, depth: u8) -> ParseResult<u8> {
        const LEVELS: [&[(&str, Binary)]; 10] = [
            &[("||", Binary::LogicalOr)],
            &[("&&", Binary::LogicalAnd)],
            &[("|", Binary::Or)],
            &[("^", Binary::Xor)],
            &[("&", Binary::And)],
            &[("==", Binary::Eq), ("!=", Binary::Ne)],
            &[
                ("<=", Binary::Le),
                (">=", Binary::Ge),
                ("<", Binary::Lt),
                (">", Binary::Gt),
            ],
            &[("<<", Binary::Shl), (">>", Binary::Shr)],
            &[("+", Binary::Add), ("-", Binary::Sub)],
            &[("*", Binary::Mul), ("/", Binary::Div), ("%", Binary::Rem)],
        ];
        if depth > MAX_DEPTH {
            return self.error(ParseError::TooDeep);
        }
        if level == LEVELS.len() {
            return self.prefix(depth + 1);
        }
        let mut left = self.binary_level(level + 1, depth + 1)?;
        loop {
            let Token::Punct(found) = self.token else {
                return Ok(left);
            };
            let Some(&(_, op)) = LEVELS[level].iter().find(|(text, _)| *text == found) else {
                return Ok(left);
            };
            let offset = self.start;
            self.advance()?;
            let right = self.binary_level(level + 1, depth + 1)?;
            left = self.push(offset, Op::Binary(op, left, right))?;
        }
    }

    fn prefix(&mut self, depth: u8) -> ParseResult<u8> {
        if depth > MAX_DEPTH {
            return self.error(ParseError::TooDeep);
        }
        let offset = self.start;
        if let Token::Punct(text @ ("+" | "-" | "~" | "!")) = self.token {
            self.advance()?;
            let operand = self.prefix(depth + 1)?;
            let op = match text {
                "+" => Unary::Plus,
                "-" => Unary::Neg,
                "~" => Unary::Invert,
                _ => Unary::Not,
            };
            return self.push(offset, Op::Unary(op, operand));
        }
        self.primary(depth)
    }

    fn primary(&mut self, depth: u8) -> ParseResult<u8> {
        let offset = self.start;
        match self.token {
            Token::Number(value) => {
                self.advance()?;
                self.push(offset, Op::Constant(value))
            }
            Token::Punct("(") => {
                self.advance()?;
                let inner = self.binary_level(0, depth + 1)?;
                self.expect(")")?;
                Ok(inner)
            }
            Token::Name => {
                let text = self.lexer.text;
                let name = &text[self.start..self.end];
                self.advance()?;
                self.name(offset, name, depth)
            }
            _ => self.error(ParseError::ExpectedOperand),
        }
    }

    fn name(&mut self, offset: usize, name: &str, depth: u8) -> ParseResult<u8> {
        let lower = name.to_ascii_lowercase();
        let cast = match lower.as_str() {
            "u8" => Some((8, false)),
            "u16" => Some((16, false)),
            "u32" => Some((32, false)),
            "s8" => Some((8, true)),
            "s16" => Some((16, true)),
            "s32" => Some((32, true)),
            _ => None,
        };
        if let Some((bits, signed)) = cast
            && self.token == Token::Punct("(")
        {
            self.advance()?;
            let operand = self.binary_level(0, depth + 1)?;
            self.expect(")")?;
            return self.push(offset, Op::Unary(Unary::Cast { bits, signed }, operand));
        }
        let peek = match lower.as_str() {
            "peek8" => Some((1, true)),
            "peek16le" => Some((2, true)),
            "peek16be" => Some((2, false)),
            _ => None,
        };
        if let Some((width, little)) = peek {
            self.expect("(")?;
            if self.token != Token::Name
                || !self.lexer.text[self.start..self.end].eq_ignore_ascii_case("a2600")
            {
                return self.error(ParseError::Expected("a2600"));
            }
            self.advance()?;
            self.expect(",")?;
            let address = self.binary_level(0, depth + 1)?;
            self.expect(")")?;
            return self.push(
                offset,
                Op::Peek {
                    width,
                    little,
                    address,
                },
            );
        }
        let var = match lower.as_str() {
            "pc" => Some(Var::Pc),
            "tick" => Some(Var::Tick),
            "scanline" | "line" => Some(Var::Line),
            "clock" => Some(Var::Clock),
            "frame" => Some(Var::Frame),
            "cpu.a" => Some(Var::A),
            "cpu.x" => Some(Var::X),
            "cpu.y" => Some(Var::Y),
            "cpu.s" => Some(Var::S),
            "cpu.p" => Some(Var::P),
            "cpu.pc" => Some(Var::RegPc),
            _ => lower
                .strip_prefix("cpu.")
                .and_then(|flag| FLAGS.iter().find(|(n, _)| n.eq_ignore_ascii_case(flag)))
                .map(|&(_, bit)| Var::Flag(bit)),
        };
        if let Some(var) = var {
            return self.push(offset, Op::Var(var));
        }
        if let Some(&(_, address)) = REGISTERS
            .iter()
            .find(|(register, _)| register.eq_ignore_ascii_case(name))
        {
            return self.push(offset, Op::Constant(address));
        }
        Err(Diagnostic {
            offset,
            reason: ParseError::UnknownName,
        })
    }
}

impl Condition {
    /// Compile `source`.
    ///
    /// # Errors
    /// The first syntax or name error, with its byte offset.
    pub fn compile(source: &str) -> Result<Self, Diagnostic<ParseError>> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err(Diagnostic {
                offset: MAX_SOURCE_BYTES,
                reason: ParseError::SourceTooLong,
            });
        }
        let mut parser = Parser {
            lexer: Lexer {
                text: source,
                pos: 0,
            },
            token: Token::End,
            start: 0,
            end: 0,
            nodes: Vec::new(),
        };
        parser.advance()?;
        parser.binary_level(0, 0)?;
        if parser.token != Token::End {
            return parser.error(ParseError::UnexpectedToken);
        }
        Ok(Self {
            nodes: parser.nodes,
        })
    }

    /// Evaluate to a 64-bit integer. Zero is false.
    ///
    /// # Errors
    /// The first unavailable operand that the evaluation needs.
    pub fn evaluate(&self, context: &Context<'_>) -> Result<i64, Diagnostic<Unavailable>> {
        let mut budget = MAX_PEEK_BYTES;
        // The root is the last node pushed: every parent follows its operands.
        let root = self.nodes.len() - 1;
        self.eval(root, context, &mut budget)
    }

    fn eval(
        &self,
        index: usize,
        context: &Context<'_>,
        budget: &mut u8,
    ) -> Result<i64, Diagnostic<Unavailable>> {
        let node = self.nodes[index];
        let fail = |reason| Diagnostic {
            offset: usize::from(node.offset),
            reason,
        };
        Ok(match node.op {
            Op::Constant(value) => value,
            Op::Var(var) => read_var(var, context),
            Op::Unary(op, operand) => {
                let value = self.eval(usize::from(operand), context, budget)?;
                match op {
                    Unary::Plus => value,
                    Unary::Neg => value.wrapping_neg(),
                    Unary::Not => i64::from(value == 0),
                    Unary::Invert => !value,
                    Unary::Cast { bits, signed: true } => (value << (64 - bits)) >> (64 - bits),
                    Unary::Cast {
                        bits,
                        signed: false,
                    } => value & ((1_i64 << bits) - 1),
                }
            }
            Op::Binary(op, left, right) => {
                let left = self.eval(usize::from(left), context, budget);
                match (op, &left) {
                    (Binary::LogicalAnd, Ok(0)) => return Ok(0),
                    (Binary::LogicalOr, Ok(value)) if *value != 0 => return Ok(1),
                    (_, Err(_)) => return left,
                    _ => {}
                }
                let left = left?;
                let right = self.eval(usize::from(right), context, budget)?;
                match op {
                    Binary::Add => left.wrapping_add(right),
                    Binary::Sub => left.wrapping_sub(right),
                    Binary::Mul => left.wrapping_mul(right),
                    Binary::Div | Binary::Rem => {
                        if right == 0 {
                            return Err(fail(Unavailable::DivisionByZero));
                        }
                        if op == Binary::Div {
                            left.wrapping_div(right)
                        } else {
                            left.wrapping_rem(right)
                        }
                    }
                    Binary::Shl => left.wrapping_shl(shift(right)),
                    Binary::Shr => left.wrapping_shr(shift(right)),
                    Binary::Lt => i64::from(left < right),
                    Binary::Le => i64::from(left <= right),
                    Binary::Gt => i64::from(left > right),
                    Binary::Ge => i64::from(left >= right),
                    Binary::Eq => i64::from(left == right),
                    Binary::Ne => i64::from(left != right),
                    Binary::And => left & right,
                    Binary::Xor => left ^ right,
                    Binary::Or => left | right,
                    Binary::LogicalAnd | Binary::LogicalOr => i64::from(right != 0),
                }
            }
            Op::Peek {
                width,
                little,
                address,
            } => {
                let base = self.eval(usize::from(address), context, budget)?;
                if *budget < width {
                    return Err(fail(Unavailable::ByteBudget));
                }
                *budget -= width;
                let mut value = 0_i64;
                for offset in 0..width {
                    // The bus has 13 address lines: the address wraps there.
                    let at = base.wrapping_add(i64::from(offset)) & 0x1fff;
                    let byte = i64::from((context.peek)(u16::try_from(at).expect("masked")));
                    let shift = if little {
                        8 * u32::from(offset)
                    } else {
                        8 * u32::from(width - 1 - offset)
                    };
                    value |= byte << shift;
                }
                value
            }
        })
    }
}

fn shift(count: i64) -> u32 {
    u32::try_from(count & 63).expect("six bits")
}

fn read_var(var: Var, context: &Context<'_>) -> i64 {
    let registers = context.registers;
    match var {
        Var::Pc => i64::from(context.pc),
        Var::Tick => i64::from_ne_bytes(context.tick.to_ne_bytes()),
        Var::Line => i64::from(context.beam.line),
        Var::Clock => i64::from(context.beam.clock),
        Var::Frame => i64::from_ne_bytes(context.beam.frame.to_ne_bytes()),
        Var::A => i64::from(registers.a),
        Var::X => i64::from(registers.x),
        Var::Y => i64::from(registers.y),
        Var::S => i64::from(registers.s),
        Var::P => i64::from(registers.p),
        Var::RegPc => i64::from(registers.pc),
        Var::Flag(bit) => i64::from((registers.p >> bit) & 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str, registers: Registers, beam: Beam) -> Result<i64, Unavailable> {
        let peek = |address: u16| u8::try_from(address & 0xff).unwrap();
        let context = Context {
            registers,
            pc: 0xf123,
            tick: 1000,
            beam,
            peek: &peek,
        };
        Condition::compile(source)
            .expect("valid condition")
            .evaluate(&context)
            .map_err(|d| d.reason)
    }

    fn registers() -> Registers {
        Registers {
            pc: 0xf123,
            a: 0x80,
            x: 5,
            y: 7,
            s: 0xfd,
            p: 0b1000_0011,
        }
    }

    #[test]
    fn registers_flags_and_beam_variables() {
        let beam = Beam {
            frame: 9,
            line: 100,
            clock: 66,
        };
        assert_eq!(run("cpu.A == $80", registers(), beam), Ok(1));
        assert_eq!(
            run("cpu.n && cpu.z && cpu.c && !cpu.v", registers(), beam),
            Ok(1)
        );
        assert_eq!(
            run("scanline == 100 && clock == 66", registers(), beam),
            Ok(1)
        );
        assert_eq!(run("line > 100 || frame == 9", registers(), beam), Ok(1));
        assert_eq!(run("pc == $f123 && tick == 1000", registers(), beam), Ok(1));
        assert_eq!(run("s8(cpu.A) < 0", registers(), beam), Ok(1));
    }

    #[test]
    fn register_names_are_bus_addresses() {
        let beam = Beam::default();
        assert_eq!(run("WSYNC", registers(), beam), Ok(2));
        assert_eq!(run("colubk + 1", registers(), beam), Ok(0x0a));
        assert_eq!(run("INTIM", registers(), beam), Ok(0x284));
        assert_eq!(run("peek8(a2600, INTIM)", registers(), beam), Ok(0x84));
        assert_eq!(run("peek16le(a2600, $10)", registers(), beam), Ok(0x1110));
        assert_eq!(run("peek16be(a2600, $10)", registers(), beam), Ok(0x1011));
        // The address wraps at the 13-bit bus.
        assert_eq!(run("peek8(a2600, $2005)", registers(), beam), Ok(5));
    }

    #[test]
    fn arithmetic_follows_the_documented_precedence() {
        let beam = Beam::default();
        assert_eq!(run("1 + 2 * 3 == 7", registers(), beam), Ok(1));
        assert_eq!(run("(1 + 2) * 3", registers(), beam), Ok(9));
        assert_eq!(run("1 << 4 | 1", registers(), beam), Ok(17));
        assert_eq!(run("$ff & ~$0f", registers(), beam), Ok(0xf0));
        assert_eq!(run("-7 % 4", registers(), beam), Ok(-3));
        assert_eq!(run("1 << 64", registers(), beam), Ok(1));
    }

    #[test]
    fn unavailable_operands_propagate_and_short_circuit() {
        let beam = Beam::default();
        assert_eq!(
            run("1 / 0", registers(), beam),
            Err(Unavailable::DivisionByZero)
        );
        assert_eq!(run("0 && 1 / 0", registers(), beam), Ok(0));
        assert_eq!(run("1 || 1 / 0", registers(), beam), Ok(1));
        assert_eq!(
            run("1 && 1 / 0", registers(), beam),
            Err(Unavailable::DivisionByZero)
        );
        let many = "peek16le(a2600, 0) + peek16le(a2600, 2) + peek16le(a2600, 4) + \
                    peek16le(a2600, 6) + peek16le(a2600, 8) + peek16le(a2600, 10) + \
                    peek16le(a2600, 12) + peek16le(a2600, 14) + peek16le(a2600, 16) + \
                    peek16le(a2600, 18) + peek16le(a2600, 20) + peek16le(a2600, 22) + \
                    peek16le(a2600, 24) + peek16le(a2600, 26) + peek16le(a2600, 28) + \
                    peek16le(a2600, 30) + peek16le(a2600, 32)";
        assert_eq!(run(many, registers(), beam), Err(Unavailable::ByteBudget));
    }

    #[test]
    fn syntax_errors_carry_their_offset() {
        let error = |source| Condition::compile(source).unwrap_err();
        assert_eq!(error("cpu.A ==").reason, ParseError::ExpectedOperand);
        assert_eq!(error("nonsense").reason, ParseError::UnknownName);
        assert_eq!(error("nonsense").offset, 0);
        assert_eq!(error("1 + $zz").reason, ParseError::InvalidLiteral);
        assert_eq!(error("1 + $zz").offset, 4);
        assert_eq!(error("(1").reason, ParseError::Expected(")"));
        assert_eq!(error("1 2").reason, ParseError::UnexpectedToken);
        assert_eq!(
            error("peek8(m68k, 1)").reason,
            ParseError::Expected("a2600")
        );
        let long = "1+".repeat(MAX_SOURCE_BYTES);
        assert_eq!(error(&long).reason, ParseError::SourceTooLong);
    }
}
