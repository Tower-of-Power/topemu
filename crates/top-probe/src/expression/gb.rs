// SPDX-License-Identifier: MPL-2.0
//! Game Boy / Game Boy Color expression compiler and evaluator (`#819`).
//!
//! Shares the operator grammar, wrapping 64-bit signed arithmetic, short-circuit
//! semantics, casts, and resource limits of the Mega Drive condition engine while
//! resolving SM83 registers, Game Boy I/O registers (`$FF00`–`$FFFF`), PPU beam
//! variables (`line`, `dot`, `mode`, `frame`), active bank selectors, and
//! side-effect-free `peek8`/`peek16le`/`peek16be`/`peek32le`/`peek32be` reads.

use alloc::vec::Vec;
use top_core::{
    System,
    gb::{CartInspect, Gb, GbBeam, GbDebugExt, GbExt, Sm83Registers},
};

use super::{
    Binary, Diagnostic, MAX_DEPTH, MAX_NODES, MAX_PEEK_BYTES, MAX_SOURCE_BYTES, ParseError, Unary,
    Unavailable,
};

/// Canonical Game Boy / Game Boy Color I/O register table (`$FF00`–`$FFFF`).
pub const GB_IO_REGISTERS: &[(&str, u16)] = &[
    ("P1", 0xff00),
    ("JOYP", 0xff00),
    ("SB", 0xff01),
    ("SC", 0xff02),
    ("DIV", 0xff04),
    ("TIMA", 0xff05),
    ("TMA", 0xff06),
    ("TAC", 0xff07),
    ("IF", 0xff0f),
    ("NR10", 0xff10),
    ("NR11", 0xff11),
    ("NR12", 0xff12),
    ("NR13", 0xff13),
    ("NR14", 0xff14),
    ("NR21", 0xff16),
    ("NR22", 0xff17),
    ("NR23", 0xff18),
    ("NR24", 0xff19),
    ("NR30", 0xff1a),
    ("NR31", 0xff1b),
    ("NR32", 0xff1c),
    ("NR33", 0xff1d),
    ("NR34", 0xff1e),
    ("NR41", 0xff20),
    ("NR42", 0xff21),
    ("NR43", 0xff22),
    ("NR44", 0xff23),
    ("NR50", 0xff24),
    ("NR51", 0xff25),
    ("NR52", 0xff26),
    ("LCDC", 0xff40),
    ("STAT", 0xff41),
    ("SCY", 0xff42),
    ("SCX", 0xff43),
    ("LY", 0xff44),
    ("LYC", 0xff45),
    ("DMA", 0xff46),
    ("BGP", 0xff47),
    ("OBP0", 0xff48),
    ("OBP1", 0xff49),
    ("WY", 0xff4a),
    ("WX", 0xff4b),
    ("KEY0", 0xff4c),
    ("KEY1", 0xff4d),
    ("VBK", 0xff4f),
    ("BOOT", 0xff50),
    ("HDMA1", 0xff51),
    ("HDMA2", 0xff52),
    ("HDMA3", 0xff53),
    ("HDMA4", 0xff54),
    ("HDMA5", 0xff55),
    ("RP", 0xff56),
    ("BCPS", 0xff68),
    ("BGPI", 0xff68),
    ("BCPD", 0xff69),
    ("BGPD", 0xff69),
    ("OCPS", 0xff6a),
    ("OBPI", 0xff6a),
    ("OCPD", 0xff6b),
    ("OBPD", 0xff6b),
    ("OPRI", 0xff6c),
    ("SVBK", 0xff70),
    ("PCM12", 0xff76),
    ("PCM34", 0xff77),
    ("IE", 0xffff),
];

/// Look up a Game Boy I/O register address by case-insensitive name.
#[must_use]
pub fn gb_io_register_address(name: &str) -> Option<u16> {
    let stripped = name
        .strip_prefix("io.")
        .or_else(|| name.strip_prefix("IO."))
        .or_else(|| name.strip_prefix("gb."))
        .or_else(|| name.strip_prefix("GB."))
        .unwrap_or(name);
    GB_IO_REGISTERS
        .iter()
        .find(|&&(reg, _)| reg.eq_ignore_ascii_case(stripped))
        .map(|&(_, addr)| addr)
}

/// Active bank snapshot supplied alongside CPU/beam state for GB expressions.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GbBanks {
    pub pc_bank: u16,
    pub rom_bank: u16,
    pub vram_bank: u8,
    pub wram_bank: u8,
    pub sram_bank: u8,
}

/// Side-effect-free evaluation context for a [`GbExpression`].
pub struct GbExpressionContext<'a> {
    pub registers: Sm83Registers,
    pub ime: bool,
    pub beam: GbBeam,
    pub tick: u64,
    pub banks: GbBanks,
    pub access_addr: Option<u16>,
    pub access_value: Option<u8>,
    pub peek: &'a dyn Fn(u16) -> u8,
}

impl GbExpressionContext<'_> {
    /// Evaluate `expr` directly against a live [`System<Gb>`] without side effects.
    ///
    /// # Errors
    /// Propagates evaluation diagnostics from [`GbExpression::evaluate`].
    pub fn evaluate_system(
        expr: &GbExpression,
        system: &System<Gb>,
        access: Option<(u16, u8)>,
    ) -> Result<i64, Diagnostic<Unavailable>> {
        let regs = system.gb_registers();
        let banked_pc = system.gb_banked_address(regs.pc);
        let rom_banks = system.gb_cart().active_rom_banks();
        let vram_bank = if system.gb_profile().is_color() {
            system.gb_ppu().cgb.vbk & 1
        } else {
            0
        };
        let wram_bank = if system.gb_profile().is_color() {
            system.gb_board().effective_wram_bank()
        } else {
            1
        };
        let sram_bank = system.gb_cart().active_ram_bank().unwrap_or(0);
        let peek = |addr: u16| system.gb_peek(addr);
        let ctx = GbExpressionContext {
            registers: regs,
            ime: system.gb_ime(),
            beam: system.gb_beam(),
            tick: system.cut().edge,
            banks: GbBanks {
                pc_bank: banked_pc.bank,
                rom_bank: rom_banks[1],
                vram_bank,
                wram_bank,
                sram_bank,
            },
            access_addr: access.map(|(addr, _)| addr),
            access_value: access.map(|(_, value)| value),
            peek: &peek,
        };
        expr.evaluate(&ctx)
    }
}

#[derive(Clone, Copy, Debug)]
enum GbVar {
    A,
    F,
    B,
    C,
    D,
    E,
    H,
    L,
    Af,
    Bc,
    De,
    Hl,
    Sp,
    Pc,
    Ime,
    Flag(u8),
    Line,
    Dot,
    Mode,
    Frame,
    Tick,
    Bank,
    RomBank,
    VramBank,
    WramBank,
    SramBank,
    AccessAddr,
    AccessValue,
    IoReg(u16),
}

#[derive(Clone, Copy, Debug)]
enum GbOp {
    Constant(i64),
    Var(GbVar),
    Unary(Unary, u8),
    Binary(Binary, u8, u8),
    Peek {
        width: u8,
        little: bool,
        address: u8,
    },
}

#[derive(Clone, Copy, Debug)]
struct GbNode {
    offset: u16,
    op: GbOp,
}

/// Compiled Game Boy debugger condition or address expression.
#[derive(Clone, Debug)]
pub struct GbExpression {
    nodes: Vec<GbNode>,
}

impl GbExpression {
    /// Compile a Game Boy expression string once for repeated evaluation.
    ///
    /// # Errors
    /// Returns a positioned syntax, unknown-name, or resource-limit diagnostic.
    pub fn compile(source: &str) -> Result<Self, Diagnostic<ParseError>> {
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
        let mut parser = GbParser {
            input: source,
            offset: 0,
            nodes: Vec::new(),
        };
        parser.expr(1, 1)?;
        if !parser.token().is_empty() {
            return Err(parser.error(ParseError::UnexpectedToken));
        }
        Ok(Self {
            nodes: parser.nodes,
        })
    }

    /// Evaluate the compiled expression against a side-effect-free context.
    ///
    /// # Errors
    /// Reports division by zero, byte-budget exhaustion, or [`Unavailable::NotCaptured`]
    /// when `AccessValue` is evaluated outside a memory-access event (`AccessAddr`
    /// defaults to `PC`).
    pub fn evaluate(&self, ctx: &GbExpressionContext<'_>) -> Result<i64, Diagnostic<Unavailable>> {
        let mut budget = MAX_PEEK_BYTES;
        self.eval(self.nodes.len() - 1, ctx, &mut budget)
    }

    fn eval(
        &self,
        index: usize,
        ctx: &GbExpressionContext<'_>,
        budget: &mut u8,
    ) -> Result<i64, Diagnostic<Unavailable>> {
        let node = self.nodes[index];
        let error = |reason| Diagnostic {
            offset: usize::from(node.offset),
            reason,
        };
        let mut child = |idx: u8| self.eval(usize::from(idx), ctx, budget);
        match node.op {
            GbOp::Constant(n) => Ok(n),
            GbOp::Var(var) => read_var(var, ctx).map_err(error),
            GbOp::Unary(op, inner) => Ok(op.apply(child(inner)?)),
            GbOp::Binary(op, lhs, rhs) => {
                let left = child(lhs)?;
                match op {
                    Binary::LogicalAnd if left == 0 => Ok(0),
                    Binary::LogicalOr if left != 0 => Ok(1),
                    _ => op.apply(left, child(rhs)?).map_err(error),
                }
            }
            GbOp::Peek {
                width,
                little,
                address,
            } => {
                let addr = child(address)?;
                *budget = budget
                    .checked_sub(width)
                    .ok_or_else(|| error(Unavailable::ByteBudget))?;
                let base = u16::try_from(addr)
                    .map_err(|_| error(Unavailable::Storage(top_core::PeekError::Unmapped)))?;
                let mut value = 0_i64;
                for i in 0..width {
                    let byte = (ctx.peek)(base.wrapping_add(u16::from(i)));
                    let shift = if little { i } else { width - 1 - i };
                    value |= i64::from(byte) << (shift * 8);
                }
                Ok(value)
            }
        }
    }
}

fn read_var(var: GbVar, ctx: &GbExpressionContext<'_>) -> Result<i64, Unavailable> {
    let r = ctx.registers;
    Ok(match var {
        GbVar::A => i64::from(r.a),
        GbVar::F => i64::from(r.f),
        GbVar::B => i64::from(r.b),
        GbVar::C => i64::from(r.c),
        GbVar::D => i64::from(r.d),
        GbVar::E => i64::from(r.e),
        GbVar::H => i64::from(r.h),
        GbVar::L => i64::from(r.l),
        GbVar::Af => i64::from(u16::from_be_bytes([r.a, r.f])),
        GbVar::Bc => i64::from(u16::from_be_bytes([r.b, r.c])),
        GbVar::De => i64::from(u16::from_be_bytes([r.d, r.e])),
        GbVar::Hl => i64::from(u16::from_be_bytes([r.h, r.l])),
        GbVar::Sp => i64::from(r.sp),
        GbVar::Pc => i64::from(r.pc),
        GbVar::Ime => i64::from(ctx.ime),
        GbVar::Flag(bit) => i64::from((r.f >> bit) & 1),
        GbVar::Line => i64::from(ctx.beam.line),
        GbVar::Dot => i64::from(ctx.beam.dot),
        GbVar::Mode => i64::from(ctx.beam.mode),
        GbVar::Frame => i64::from_ne_bytes(ctx.beam.frame.to_ne_bytes()),
        GbVar::Tick => i64::from_ne_bytes(ctx.tick.to_ne_bytes()),
        GbVar::Bank => i64::from(ctx.banks.pc_bank),
        GbVar::RomBank => i64::from(ctx.banks.rom_bank),
        GbVar::VramBank => i64::from(ctx.banks.vram_bank),
        GbVar::WramBank => i64::from(ctx.banks.wram_bank),
        GbVar::SramBank => i64::from(ctx.banks.sram_bank),
        GbVar::AccessAddr => i64::from(ctx.access_addr.unwrap_or(r.pc)),
        GbVar::AccessValue => i64::from(ctx.access_value.ok_or(Unavailable::NotCaptured)?),
        GbVar::IoReg(addr) => i64::from((ctx.peek)(addr)),
    })
}

fn parse_var(token: &str) -> Option<GbVar> {
    if let Some((prefix, rest)) = token.split_once('.') {
        if prefix.eq_ignore_ascii_case("sm83")
            || prefix.eq_ignore_ascii_case("cpu")
            || prefix.eq_ignore_ascii_case("gb")
        {
            if let Some(reg) = parse_prefixed_sm83(rest) {
                return Some(reg);
            }
        }
        if prefix.eq_ignore_ascii_case("ppu") || prefix.eq_ignore_ascii_case("gb") {
            if let Some(beam) = parse_beam_var(rest) {
                return Some(beam);
            }
        }
        if prefix.eq_ignore_ascii_case("io") || prefix.eq_ignore_ascii_case("gb") {
            if let Some(addr) = gb_io_register_address(rest) {
                return Some(GbVar::IoReg(addr));
            }
        }
        return None;
    }
    parse_bare_sm83(token)
        .or_else(|| parse_beam_var(token))
        .or_else(|| gb_io_register_address(token).map(GbVar::IoReg))
}

fn parse_bare_sm83(name: &str) -> Option<GbVar> {
    let upper = name.to_ascii_uppercase();
    Some(match upper.as_str() {
        "A" => GbVar::A,
        "F" => GbVar::F,
        "B" => GbVar::B,
        "C" => GbVar::C,
        "D" => GbVar::D,
        "E" => GbVar::E,
        "H" => GbVar::H,
        "L" => GbVar::L,
        "AF" => GbVar::Af,
        "BC" => GbVar::Bc,
        "DE" => GbVar::De,
        "HL" => GbVar::Hl,
        "SP" => GbVar::Sp,
        "PC" => GbVar::Pc,
        "IME" => GbVar::Ime,
        "FZ" | "FLAG_Z" => GbVar::Flag(7),
        "FN" | "FLAG_N" => GbVar::Flag(6),
        "FH" | "FLAG_H" => GbVar::Flag(5),
        "FC" | "FLAG_C" => GbVar::Flag(4),
        _ => return None,
    })
}

fn parse_prefixed_sm83(name: &str) -> Option<GbVar> {
    parse_bare_sm83(name).or_else(|| {
        let upper = name.to_ascii_uppercase();
        Some(match upper.as_str() {
            "Z" | "ZF" => GbVar::Flag(7),
            "N" | "NF" => GbVar::Flag(6),
            "HF" => GbVar::Flag(5),
            "CF" => GbVar::Flag(4),
            _ => return None,
        })
    })
}

fn parse_beam_var(name: &str) -> Option<GbVar> {
    let lower = name.to_ascii_lowercase();
    Some(match lower.as_str() {
        "line" | "scanline" => GbVar::Line,
        "dot" | "clock" => GbVar::Dot,
        "mode" => GbVar::Mode,
        "frame" => GbVar::Frame,
        "tick" => GbVar::Tick,
        "bank" => GbVar::Bank,
        "rom_bank" => GbVar::RomBank,
        "vram_bank" => GbVar::VramBank,
        "wram_bank" => GbVar::WramBank,
        "sram_bank" => GbVar::SramBank,
        "addr" | "address" => GbVar::AccessAddr,
        "val" | "value" => GbVar::AccessValue,
        _ => return None,
    })
}

struct GbParser<'a> {
    input: &'a str,
    offset: usize,
    nodes: Vec<GbNode>,
}

#[derive(Clone, Copy)]
struct Term {
    id: u8,
    height: u8,
}

impl<'a> GbParser<'a> {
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
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'$'))
            .count();
        if len > 0 {
            &text[..len]
        } else {
            &text[..text.chars().next().map_or(0, char::len_utf8)]
        }
    }

    const fn error(&self, reason: ParseError) -> Diagnostic<ParseError> {
        Diagnostic {
            offset: self.offset,
            reason,
        }
    }

    fn expect(&mut self, expected: &'static str) -> Result<(), Diagnostic<ParseError>> {
        if self.token() != expected {
            return Err(self.error(ParseError::Expected(expected)));
        }
        self.offset += expected.len();
        Ok(())
    }

    fn node(
        &mut self,
        offset: usize,
        op: GbOp,
        height: u8,
    ) -> Result<Term, Diagnostic<ParseError>> {
        if height > MAX_DEPTH {
            return Err(Diagnostic {
                offset,
                reason: ParseError::TooDeep,
            });
        }
        if self.nodes.len() >= MAX_NODES {
            return Err(Diagnostic {
                offset,
                reason: ParseError::TooManyNodes,
            });
        }
        let id = u8::try_from(self.nodes.len()).expect("node limit fits in u8");
        self.nodes.push(GbNode {
            offset: u16::try_from(offset).expect("source limit fits in u16"),
            op,
        });
        Ok(Term { id, height })
    }

    fn expr(&mut self, precedence: u8, depth: u8) -> Result<Term, Diagnostic<ParseError>> {
        let token = self.token();
        let start = self.offset;
        if depth > MAX_DEPTH {
            return Err(self.error(ParseError::TooDeep));
        }
        self.offset += token.len();
        let mut left = self.primary(token, start, depth)?;
        loop {
            let token = self.token();
            let Some((level, op)) = binary_op(token).filter(|(level, _)| *level >= precedence)
            else {
                break;
            };
            let op_start = self.offset;
            self.offset += token.len();
            let right = self.expr(level + 1, depth + 1)?;
            left = self.node(
                op_start,
                GbOp::Binary(op, left.id, right.id),
                1 + left.height.max(right.height),
            )?;
        }
        Ok(left)
    }

    fn primary(
        &mut self,
        token: &str,
        start: usize,
        depth: u8,
    ) -> Result<Term, Diagnostic<ParseError>> {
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
            return self.node(start, GbOp::Unary(op, term.id), term.height + 1);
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
            let first = self.token();
            let saved = self.offset;
            let addr = if first.eq_ignore_ascii_case("gb") || first.eq_ignore_ascii_case("sm83") {
                self.offset += first.len();
                if self.token() == "," {
                    self.offset += 1;
                    self.expr(1, depth + 1)?
                } else {
                    self.offset = saved;
                    self.expr(1, depth + 1)?
                }
            } else {
                self.expr(1, depth + 1)?
            };
            self.expect(")")?;
            return self.node(
                start,
                GbOp::Peek {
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
                GbOp::Unary(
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

    fn atom(&mut self, token: &str, start: usize) -> Result<Term, Diagnostic<ParseError>> {
        let error = |reason| Diagnostic {
            offset: start,
            reason,
        };
        let Some(&first) = token.as_bytes().first() else {
            return Err(error(ParseError::ExpectedOperand));
        };
        let op = if first.is_ascii_digit() || first == b'$' {
            let (digits, radix) = if let Some(hex) = token
                .strip_prefix('$')
                .or_else(|| token.strip_prefix("0x"))
                .or_else(|| token.strip_prefix("0X"))
            {
                (hex, 16)
            } else if let Some(bin) = token
                .strip_prefix("0b")
                .or_else(|| token.strip_prefix("0B"))
            {
                (bin, 2)
            } else {
                (token, 10)
            };
            let n = u64::from_str_radix(digits, radix)
                .map_err(|_| error(ParseError::InvalidLiteral))?;
            GbOp::Constant(i64::from_ne_bytes(n.to_ne_bytes()))
        } else if let Some(var) = parse_var(token) {
            GbOp::Var(var)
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

fn binary_op(token: &str) -> Option<(u8, Binary)> {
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

    fn sample_ctx(peek: &dyn Fn(u16) -> u8) -> GbExpressionContext<'_> {
        GbExpressionContext {
            registers: Sm83Registers {
                a: 0x42,
                f: 0x90,
                b: 0x12,
                c: 0x34,
                d: 0x56,
                e: 0x78,
                h: 0x9a,
                l: 0xbc,
                sp: 0xfffe,
                pc: 0x4010,
            },
            ime: true,
            beam: GbBeam {
                frame: 7,
                line: 144,
                dot: 80,
                mode: 1,
                lcd_enabled: true,
            },
            tick: 123_456,
            banks: GbBanks {
                pc_bank: 2,
                rom_bank: 2,
                vram_bank: 1,
                wram_bank: 3,
                sram_bank: 0,
            },
            access_addr: Some(0xc000),
            access_value: Some(0xaa),
            peek,
        }
    }

    #[test]
    fn evaluates_sm83_regs_io_regs_beam_vars_and_peeks() {
        let peek = |addr: u16| match addr {
            0xff00 => 0xcf,
            0xff40 => 0x91,
            0xff44 => 144,
            0xff70 => 0x03,
            0xffff => 0x05,
            0xc000 => 0x34,
            0xc001 => 0x12,
            _ => 0x00,
        };
        let ctx = sample_ctx(&peek);

        let eval = |src: &str| GbExpression::compile(src).unwrap().evaluate(&ctx).unwrap();
        assert_eq!(
            eval("a == $42 && bc == $1234 && hl == $9ABC && ime == 1"),
            1
        );
        assert_eq!(eval("sm83.a + sm83.b"), 0x54);
        assert_eq!(eval("sm83.z == 1 && sm83.c == 0x34 && sm83.cf == 1"), 1);
        assert_eq!(eval("LY == 144 && LCDC & $80 != 0 && P1 == JOYP"), 1);
        assert_eq!(eval("SVBK == 3 && IE == 5"), 1);
        assert_eq!(
            eval("line == 144 && dot == 80 && mode == 1 && frame == 7"),
            1
        );
        assert_eq!(eval("bank == 2 && vram_bank == 1 && wram_bank == 3"), 1);
        assert_eq!(eval("peek8(gb, $C000)"), 0x34);
        assert_eq!(eval("peek16le(gb, $C000)"), 0x1234);
        assert_eq!(eval("peek16be($C000)"), 0x3412);
        assert_eq!(eval("addr == $C000 && val == $AA"), 1);
    }

    #[test]
    fn resolves_all_named_gb_io_registers() {
        for &(name, expected) in GB_IO_REGISTERS {
            assert_eq!(gb_io_register_address(name), Some(expected), "{name}");
            let expr = GbExpression::compile(name).expect("valid GB IO reg name");
            let peek = |addr: u16| u8::from(addr == expected);
            let ctx = sample_ctx(&peek);
            assert_eq!(expr.evaluate(&ctx), Ok(1), "{name}");
        }
    }
}
