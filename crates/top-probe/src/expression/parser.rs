// SPDX-License-Identifier: MPL-2.0
use super::snes::{SnesSpace, register};
use super::{
    A7800Device, A7800Position, Binary, Cpu, Diagnostic, Expression, MAX_DEPTH, MAX_NODES,
    MAX_SOURCE_BYTES, Node, Op, ParseError, PeekSpace, Selector, Symbols, Unary, context::Field,
    register::Register,
};
use super::{LocationScope, QualifiedSymbols};
use alloc::{boxed::Box, vec::Vec};

type Scoped<'a> = (&'a QualifiedSymbols, Option<LocationScope>);

type Error = Diagnostic<ParseError>;

fn a7800_device(name: &str) -> Option<A7800Device> {
    Some(match name {
        "sally" => A7800Device::Sally,
        "maria" => A7800Device::Maria,
        "tia" => A7800Device::Tia,
        "riot" => A7800Device::Riot,
        "pokey" => A7800Device::Pokey,
        "cart" => A7800Device::Cartridge,
        "expansion" => A7800Device::Expansion,
        _ => return None,
    })
}

pub(super) fn compile(
    source: &str,
    selector: Selector,
    symbols: Option<&Symbols>,
    scoped: Option<Scoped<'_>>,
) -> Result<Expression, Error> {
    if source.len() > MAX_SOURCE_BYTES {
        let mut offset = MAX_SOURCE_BYTES;
        while !source.is_char_boundary(offset) {
            offset -= 1;
        }
        return Err(Error {
            offset,
            reason: ParseError::SourceTooLong,
        });
    }
    let mut p = Parser {
        input: source,
        offset: 0,
        nodes: Vec::new(),
        selector,
        symbol_space: None,
        symbols,
        scoped,
        guard: None,
    };
    p.expr(1, 1)?;
    if !p.token().is_empty() {
        return Err(p.error(ParseError::UnexpectedToken));
    }
    Ok(Expression {
        nodes: p.nodes,
        guard: p.guard.map(Box::new),
    })
}

struct Parser<'a> {
    input: &'a str,
    offset: usize,
    nodes: Vec<Node>,
    selector: Selector,
    symbols: Option<&'a Symbols>,
    scoped: Option<Scoped<'a>>,
    guard: Option<(usize, LocationScope)>,
    symbol_space: Option<Cpu>,
}

#[derive(Clone, Copy)]
struct Term {
    id: u8,
    height: u8,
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
            .take_while(|c| {
                c.is_ascii_alphanumeric() || matches!(c, b'_' | b':' | b'.' | b'\'' | b'$')
            })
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
            // Neo Geo predicates have no fallible arithmetic or storage reads.
            if self.selector == Selector::NeoGeo
                && !matches!(
                    op,
                    Binary::Lt
                        | Binary::Le
                        | Binary::Gt
                        | Binary::Ge
                        | Binary::Eq
                        | Binary::Ne
                        | Binary::And
                        | Binary::Or
                        | Binary::Xor
                        | Binary::LogicalAnd
                        | Binary::LogicalOr
                )
            {
                return Err(self.error(ParseError::UnexpectedToken));
            }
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
        if self.selector == Selector::NeoGeo && token != "!" {
            return self.atom(token, start);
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
            let name = self.token();
            let space = self.peek_space(name)?;
            self.offset += name.len();
            self.expect(",")?;
            let outer_space = self.symbol_space;
            if let PeekSpace::Md(cpu) = space {
                self.symbol_space = Some(cpu);
            }
            let addr = self.expr(1, depth + 1)?;
            self.symbol_space = outer_space;
            self.expect(")")?;
            return self.node(
                start,
                Op::Peek {
                    space,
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

    fn peek_space(&self, name: &str) -> Result<PeekSpace, Error> {
        Ok(if matches!(self.selector, Selector::Snes(_)) {
            let space = SnesSpace::parse(name)
                .ok_or_else(|| self.error(ParseError::Expected("SNES address space")))?;
            PeekSpace::Snes(space)
        } else if self.selector == Selector::Gba {
            if name != "arm" {
                return Err(self.error(ParseError::Expected("arm")));
            }
            PeekSpace::Gba
        } else if self.selector == Selector::Pcfx {
            PeekSpace::Pcfx {
                io: match name {
                    "v810" => false,
                    "io" => true,
                    _ => return Err(self.error(ParseError::Expected("v810 or io"))),
                },
            }
        } else if self.selector == Selector::A5200 {
            if !name.eq_ignore_ascii_case("cpu") && !name.eq_ignore_ascii_case("a5200") {
                return Err(self.error(ParseError::Expected("cpu or a5200")));
            }
            PeekSpace::A5200
        } else if self.selector == Selector::A8 {
            if !name.eq_ignore_ascii_case("cpu") {
                return Err(self.error(ParseError::Expected("cpu")));
            }
            PeekSpace::A8
        } else if self.selector == Selector::Pce {
            PeekSpace::Pce {
                physical: match name {
                    "cpu" | "logical" => false,
                    "physical" => true,
                    _ => return Err(self.error(ParseError::Expected("logical or physical"))),
                },
            }
        } else if self.selector == Selector::Nes {
            PeekSpace::Nes(
                super::nes::space(name)
                    .ok_or_else(|| self.error(ParseError::Expected("NES address space")))?,
            )
        } else if self.selector == Selector::A7800 {
            PeekSpace::A7800(
                a7800_device(name)
                    .ok_or_else(|| self.error(ParseError::Expected("Atari 7800 device")))?,
            )
        } else {
            PeekSpace::Md(match name {
                "m68k" => Cpu::M68k,
                "z80" => Cpu::Z80,
                _ => return Err(self.error(ParseError::Expected("m68k or z80"))),
            })
        })
    }

    fn scoped_label(&mut self, token: &str, start: usize) -> Result<Op, ParseError> {
        let (symbols, scope) = self.scoped.ok_or(ParseError::UnsupportedGuard)?;
        let name = token.strip_prefix("sym:").unwrap_or(token);
        let mut targets = symbols.targets(name, scope);
        let at = targets.next().ok_or(ParseError::UnknownName)?;
        if targets.next().is_some() {
            return Err(ParseError::AmbiguousName);
        }
        let mapping = at.scope();
        let cpu = mapping.cpu().ok_or(ParseError::UnsupportedGuard)?;
        if self.symbol_space.is_some() || self.guard.is_some_and(|(_, prior)| prior != mapping) {
            return Err(ParseError::UnsupportedGuard);
        }
        match self.selector {
            Selector::Any => {}
            Selector::Cpu(selected) => {
                let id = super::context::source(selected).ok_or(ParseError::UnsupportedGuard)?;
                if u32::from(id) != cpu.0 {
                    return Err(ParseError::WrongCpu);
                }
            }
            _ => return Err(ParseError::UnsupportedGuard),
        }
        self.guard.get_or_insert((start, mapping));
        Ok(Op::Constant(i64::from_ne_bytes(at.logical().to_ne_bytes())))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "each selector names its own operands"
    )]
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
        } else if self.selector == Selector::NeoGeo {
            Op::NeoGeoOperand(
                super::neogeo::Operand::parse(token)
                    .ok_or_else(|| error(ParseError::UnknownName))?,
            )
        } else if token.starts_with("sym:") {
            self.scoped_label(token, start).map_err(error)?
        } else if self.selector == Selector::A7800 {
            match token {
                "beam_x" | "cycle" => Op::A7800Position(A7800Position::BeamX),
                "beam_y" | "line" => Op::A7800Position(A7800Position::BeamY),
                "frame" => Op::A7800Position(A7800Position::Frame),
                "zone" => Op::A7800Position(A7800Position::Zone),
                name => {
                    let device =
                        a7800_device(name).ok_or_else(|| error(ParseError::UnknownName))?;
                    Op::Constant(i64::from(device as u8))
                }
            }
        } else if self.selector == Selector::Gba {
            gba_operand(token).ok_or_else(|| error(ParseError::UnknownName))?
        } else if self.selector == Selector::Pcfx {
            if let Some(reg) = super::pcfx::register(token) {
                Op::PcfxOperand(reg)
            } else if let Some(
                field @ (Field::Pc
                | Field::Tick
                | Field::Address
                | Field::Value
                | Field::Status
                | Field::Lanes),
            ) = Field::parse(token)
            {
                Op::Field(field)
            } else {
                return Err(error(ParseError::UnknownName));
            }
        } else if self.selector == Selector::A5200 {
            if let Some(operand) = super::a5200::Operand::parse(token) {
                Op::A5200Operand(operand)
            } else if let Some(address) =
                super::a5200::register_address(token, super::a5200::REGISTER_PAGES)
            {
                Op::Constant(address)
            } else {
                return Err(error(ParseError::UnknownName));
            }
        } else if self.selector == Selector::A8 {
            if let Some(operand) = super::a8::Operand::parse(token) {
                Op::A8Operand(operand)
            } else if let Some(address) = super::a8::register_address(token) {
                Op::Constant(address)
            } else {
                return Err(error(ParseError::UnknownName));
            }
        } else if self.selector == Selector::Pce {
            Op::PceOperand(
                super::pce::Operand::parse(token).ok_or_else(|| error(ParseError::UnknownName))?,
            )
        } else if self.selector == Selector::Nes {
            Op::NesOperand(
                super::nes::NesOperand::parse(token)
                    .ok_or_else(|| error(ParseError::UnknownName))?,
            )
        } else if let Selector::Snes(cpu) = self.selector {
            if let Some((source, name)) = register(cpu, token) {
                Op::SnesRegister(source, name)
            } else if let Some(field) = Field::parse(token) {
                Op::Field(field)
            } else {
                return Err(error(ParseError::UnknownName));
            }
        } else if token.starts_with("m68k:") || token.starts_with("z80:") {
            let (cpu, addr) = self
                .symbols
                .and_then(|s| s.lookup(token))
                .ok_or_else(|| error(ParseError::UnknownName))?;
            if self.symbol_space.is_some_and(|space| space != cpu) {
                return Err(error(ParseError::WrongCpu));
            }
            Op::Constant(i64::from(addr))
        } else if let Some(field) = Field::parse(token) {
            Op::Field(field)
        } else if let Some(reg) = Register::parse(token) {
            if let Some(cpu) = reg.cpu()
                && self.selector != Selector::Any
                && self.selector != Selector::Cpu(cpu)
            {
                return Err(error(ParseError::WrongCpu));
            }
            Op::Register(reg)
        } else if self.scoped.is_some()
            && (first.is_ascii_alphabetic() || matches!(*first, b'_' | b'.'))
        {
            self.scoped_label(token, start).map_err(error)?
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

fn gba_operand(token: &str) -> Option<Op> {
    Some(match token {
        "sp" => Op::GbaRegister(13),
        "lr" => Op::GbaRegister(14),
        "pc" => Op::GbaRegister(15),
        "cpsr" => Op::GbaRegister(16),
        "tick" => Op::Field(Field::Tick),
        name => {
            let register = name.strip_prefix('r')?.parse::<usize>().ok()?;
            if register >= 16 {
                return None;
            }
            Op::GbaRegister(register)
        }
    })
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
