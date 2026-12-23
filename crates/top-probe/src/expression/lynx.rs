// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx expression compiler and evaluator (`#415`).
//!
//! Shares the operator grammar, wrapping 64-bit signed arithmetic, short-circuit
//! semantics, casts, and resource limits of the Mega Drive condition engine while
//! resolving 65SC02 registers and flags, Mikey/Suzy hardware register names,
//! frame variables (`line`, `timer0`..`timer7`, `frame`, `mapctl`, `suzy_active`,
//! `sleeping`), and side-effect-free `peek8`/`peek16le`/`peek16be`/`peek32le`/`peek32be`
//! reads across the logical 65SC02 bus, physical DRAM, Mikey MMIO, and Suzy MMIO.

use alloc::vec::Vec;
use top_core::{
    System,
    lynx::{Lynx, LynxDebugExt, LynxExt, LynxMapDebugView, MikeyDebugView, SuzyDebugView},
};

use super::{
    Binary, Diagnostic, MAX_DEPTH, MAX_NODES, MAX_PEEK_BYTES, MAX_SOURCE_BYTES, ParseError, Unary,
    Unavailable,
};
use crate::{listing::Cpu, symbols::Symbols};

/// 65SC02 register snapshot supplied to [`LynxExpressionContext`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LynxCpuRegs {
    pub pc: u16,
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub s: u8,
    pub p: u8,
}

/// Side-effect-free evaluation context for a [`LynxExpression`].
pub struct LynxExpressionContext<'a> {
    pub registers: LynxCpuRegs,
    pub map: LynxMapDebugView,
    pub mikey: MikeyDebugView,
    pub suzy: SuzyDebugView,
    pub tick: u64,
    pub access_addr: Option<u16>,
    pub access_value: Option<u8>,
    pub peek_bus: &'a dyn Fn(u16) -> u8,
    pub peek_dram: &'a dyn Fn(u16) -> u8,
    pub peek_mikey: &'a dyn Fn(u8) -> u8,
    pub peek_suzy: &'a dyn Fn(u8) -> u8,
}

impl LynxExpressionContext<'_> {
    /// Evaluate `expr` directly against a live [`System<Lynx>`] without side effects.
    ///
    /// # Errors
    /// Propagates evaluation diagnostics from [`LynxExpression::evaluate`].
    pub fn evaluate_system(
        expr: &LynxExpression,
        system: &System<Lynx>,
        access: Option<(u16, Option<u8>)>,
    ) -> Result<i64, Diagnostic<Unavailable>> {
        let r = system.lynx_registers();
        let peek_bus = |addr: u16| system.lynx_peek(addr);
        let peek_dram = |addr: u16| system.lynx_peek_dram(addr);
        let peek_mikey = |reg: u8| system.lynx_peek_mikey(reg);
        let peek_suzy = |reg: u8| system.lynx_peek_suzy(reg);
        let ctx = LynxExpressionContext {
            registers: LynxCpuRegs {
                pc: r.pc,
                a: r.a,
                x: r.x,
                y: r.y,
                s: r.s,
                p: r.p,
            },
            map: system.lynx_map_debug(),
            mikey: system.lynx_mikey_debug(),
            suzy: system.lynx_suzy_debug(),
            tick: system.cut().edge,
            access_addr: access.map(|(addr, _)| addr),
            access_value: access.and_then(|(_, val)| val),
            peek_bus: &peek_bus,
            peek_dram: &peek_dram,
            peek_mikey: &peek_mikey,
            peek_suzy: &peek_suzy,
        };
        expr.evaluate(&ctx)
    }
}

/// Address space selected by `peek*` inside a Lynx expression.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LynxPeekSpace {
    Bus,
    Dram,
    Mikey,
    Suzy,
}

/// Named Mikey register read without side effects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MikeyReg {
    /// Direct byte peek at `$FD00 + offset`.
    Byte(u8),
    /// Internal Mikey IRQ enable mask (`TIMnCTLA.7` for `n != 4`).
    IrqMask,
    /// Write-only `SYSCTL1` (`$FD87`) live latch.
    SysCtl1,
    /// Write-only `IODIR` (`$FD8A`) live latch.
    IoDir,
    /// Side-effect-free `SERCTL` (`$FD8C`) status readback.
    SerCtl,
    /// Side-effect-free `SERDAT` (`$FD8D`) RX head byte.
    SerDat,
    /// `SDONEACK` (`$FD90`) live `suzy_done_pending` latch.
    SdoneAck,
    /// `CPUSLEEP` (`$FD91`) live CPU sleeping latch.
    CpuSleep,
    /// Write-only `DISPCTL` (`$FD92`) live latch.
    DispCtl,
    /// Write-only `PBKUP` (`$FD93`) live latch.
    Pbkup,
    /// 16-bit `DISPADR` (`$FD94..=$FD95`) live latch.
    DispAdr,
    /// Low byte of `DISPADR` (`$FD94`).
    DispAdrLo,
    /// High byte of `DISPADR` (`$FD95`).
    DispAdrHi,
    /// `$FFF9` `MAPCTL` live readback.
    MapCtl,
}

/// Named Suzy register read without side effects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SuzyReg {
    /// 16-bit word register at `words[offset..offset + 2]` (`offset` even, `< 48`).
    Word(u8),
    /// Single byte at `words[offset]` (`offset < 48`), used for `*L`/`*H` and `MATH*`.
    WordByte(u8),
    /// Sprite control latch `control[index]` (`SPRCTL0`..`SPRINIT`, `0..4`).
    Control(u8),
    /// Direct side-effect-free peek at `$FC00 + offset`.
    Byte(u8),
    /// `SUZYBUSEN` (`$FC90`) live latch.
    BusEn,
    /// `SPRGO` (`$FC91`) live latch.
    SprGo,
    /// `SPRSYS` (`$FC92`) live status.
    SprSys,
    /// `JOYSTICK` (`$FCB0`) live button levels.
    Joystick,
    /// `SWITCHES` (`$FCB1`) live pause level.
    Switches,
}

#[derive(Clone, Copy, Debug)]
enum LynxVar {
    A,
    X,
    Y,
    S,
    P,
    Pc,
    Flag(u8),
    Line,
    Frame,
    Timer(u8),
    SuzyActive,
    Sleeping,
    SuzyDone,
    IrqAsserted,
    MathBusy,
    Phase,
    Tick,
    AccessAddr,
    AccessValue,
    Mikey(MikeyReg),
    Suzy(SuzyReg),
}

#[derive(Clone, Copy, Debug)]
enum LynxOp {
    Constant(i64),
    Var(LynxVar),
    Unary(Unary, u8),
    Binary(Binary, u8, u8),
    Peek {
        space: LynxPeekSpace,
        width: u8,
        little: bool,
        address: u8,
    },
}

#[derive(Clone, Copy, Debug)]
struct LynxNode {
    offset: u16,
    op: LynxOp,
}

/// Compiled Atari Lynx debugger condition or address expression.
#[derive(Clone, Debug)]
pub struct LynxExpression {
    nodes: Vec<LynxNode>,
}

/// Canonical Mikey register name table (`$FD00`–`$FDFF`, `$FFF9`).
const MIKEY_REGISTERS: &[(&str, MikeyReg)] = &[
    // Timers 0..7 ($FD00..=$FD1F)
    ("TIM0BKUP", MikeyReg::Byte(0x00)),
    ("TIM0CTLA", MikeyReg::Byte(0x01)),
    ("TIM0CNT", MikeyReg::Byte(0x02)),
    ("TIM0CTLB", MikeyReg::Byte(0x03)),
    ("TIM1BKUP", MikeyReg::Byte(0x04)),
    ("TIM1CTLA", MikeyReg::Byte(0x05)),
    ("TIM1CNT", MikeyReg::Byte(0x06)),
    ("TIM1CTLB", MikeyReg::Byte(0x07)),
    ("TIM2BKUP", MikeyReg::Byte(0x08)),
    ("TIM2CTLA", MikeyReg::Byte(0x09)),
    ("TIM2CNT", MikeyReg::Byte(0x0a)),
    ("TIM2CTLB", MikeyReg::Byte(0x0b)),
    ("TIM3BKUP", MikeyReg::Byte(0x0c)),
    ("TIM3CTLA", MikeyReg::Byte(0x0d)),
    ("TIM3CNT", MikeyReg::Byte(0x0e)),
    ("TIM3CTLB", MikeyReg::Byte(0x0f)),
    ("TIM4BKUP", MikeyReg::Byte(0x10)),
    ("TIM4CTLA", MikeyReg::Byte(0x11)),
    ("TIM4CNT", MikeyReg::Byte(0x12)),
    ("TIM4CTLB", MikeyReg::Byte(0x13)),
    ("TIM5BKUP", MikeyReg::Byte(0x14)),
    ("TIM5CTLA", MikeyReg::Byte(0x15)),
    ("TIM5CNT", MikeyReg::Byte(0x16)),
    ("TIM5CTLB", MikeyReg::Byte(0x17)),
    ("TIM6BKUP", MikeyReg::Byte(0x18)),
    ("TIM6CTLA", MikeyReg::Byte(0x19)),
    ("TIM6CNT", MikeyReg::Byte(0x1a)),
    ("TIM6CTLB", MikeyReg::Byte(0x1b)),
    ("TIM7BKUP", MikeyReg::Byte(0x1c)),
    ("TIM7CTLA", MikeyReg::Byte(0x1d)),
    ("TIM7CNT", MikeyReg::Byte(0x1e)),
    ("TIM7CTLB", MikeyReg::Byte(0x1f)),
    // Audio channels 0..3 ($FD20..=$FD3F)
    ("AUD0VOL", MikeyReg::Byte(0x20)),
    ("AUD0SHFTFB", MikeyReg::Byte(0x21)),
    ("AUD0OUTVAL", MikeyReg::Byte(0x22)),
    ("AUD0L8SHFT", MikeyReg::Byte(0x23)),
    ("AUD0TBACK", MikeyReg::Byte(0x24)),
    ("AUD0CTL", MikeyReg::Byte(0x25)),
    ("AUD0COUNT", MikeyReg::Byte(0x26)),
    ("AUD0MISC", MikeyReg::Byte(0x27)),
    ("AUD1VOL", MikeyReg::Byte(0x28)),
    ("AUD1SHFTFB", MikeyReg::Byte(0x29)),
    ("AUD1OUTVAL", MikeyReg::Byte(0x2a)),
    ("AUD1L8SHFT", MikeyReg::Byte(0x2b)),
    ("AUD1TBACK", MikeyReg::Byte(0x2c)),
    ("AUD1CTL", MikeyReg::Byte(0x2d)),
    ("AUD1COUNT", MikeyReg::Byte(0x2e)),
    ("AUD1MISC", MikeyReg::Byte(0x2f)),
    ("AUD2VOL", MikeyReg::Byte(0x30)),
    ("AUD2SHFTFB", MikeyReg::Byte(0x31)),
    ("AUD2OUTVAL", MikeyReg::Byte(0x32)),
    ("AUD2L8SHFT", MikeyReg::Byte(0x33)),
    ("AUD2TBACK", MikeyReg::Byte(0x34)),
    ("AUD2CTL", MikeyReg::Byte(0x35)),
    ("AUD2COUNT", MikeyReg::Byte(0x36)),
    ("AUD2MISC", MikeyReg::Byte(0x37)),
    ("AUD3VOL", MikeyReg::Byte(0x38)),
    ("AUD3SHFTFB", MikeyReg::Byte(0x39)),
    ("AUD3OUTVAL", MikeyReg::Byte(0x3a)),
    ("AUD3L8SHFT", MikeyReg::Byte(0x3b)),
    ("AUD3TBACK", MikeyReg::Byte(0x3c)),
    ("AUD3CTL", MikeyReg::Byte(0x3d)),
    ("AUD3COUNT", MikeyReg::Byte(0x3e)),
    ("AUD3MISC", MikeyReg::Byte(0x3f)),
    // Lynx II stereo mixer ($FD40..=$FD50)
    ("ATTEN_A", MikeyReg::Byte(0x40)),
    ("ATTEN_B", MikeyReg::Byte(0x41)),
    ("ATTEN_C", MikeyReg::Byte(0x42)),
    ("ATTEN_D", MikeyReg::Byte(0x43)),
    ("MPAN", MikeyReg::Byte(0x44)),
    ("MSTEREO", MikeyReg::Byte(0x50)),
    // Interrupts, system control, GPIO, UART, LCD, test ($FD80..=$FD9E)
    ("INTRST", MikeyReg::Byte(0x80)),
    ("INTSET", MikeyReg::Byte(0x81)),
    ("IRQMASK", MikeyReg::IrqMask),
    ("MAGRDY0", MikeyReg::Byte(0x84)),
    ("MAGRDY1", MikeyReg::Byte(0x85)),
    ("AUDIN", MikeyReg::Byte(0x86)),
    ("SYSCTL1", MikeyReg::SysCtl1),
    ("MIKEYHREV", MikeyReg::Byte(0x88)),
    ("MIKEYSREV", MikeyReg::Byte(0x89)),
    ("IODIR", MikeyReg::IoDir),
    ("IODAT", MikeyReg::Byte(0x8b)),
    ("SERCTL", MikeyReg::SerCtl),
    ("SERDAT", MikeyReg::SerDat),
    ("SDONEACK", MikeyReg::SdoneAck),
    ("CPUSLEEP", MikeyReg::CpuSleep),
    ("DISPCTL", MikeyReg::DispCtl),
    ("PBKUP", MikeyReg::Pbkup),
    ("DISPADR", MikeyReg::DispAdr),
    ("DISPADRL", MikeyReg::DispAdrLo),
    ("DISPADRH", MikeyReg::DispAdrHi),
    ("MTEST0", MikeyReg::Byte(0x9c)),
    ("MTEST1", MikeyReg::Byte(0x9d)),
    ("MTEST2", MikeyReg::Byte(0x9e)),
    // Palette pens 0..15 ($FDA0..=$FDBF)
    ("GREEN0", MikeyReg::Byte(0xa0)),
    ("GREEN1", MikeyReg::Byte(0xa1)),
    ("GREEN2", MikeyReg::Byte(0xa2)),
    ("GREEN3", MikeyReg::Byte(0xa3)),
    ("GREEN4", MikeyReg::Byte(0xa4)),
    ("GREEN5", MikeyReg::Byte(0xa5)),
    ("GREEN6", MikeyReg::Byte(0xa6)),
    ("GREEN7", MikeyReg::Byte(0xa7)),
    ("GREEN8", MikeyReg::Byte(0xa8)),
    ("GREEN9", MikeyReg::Byte(0xa9)),
    ("GREENA", MikeyReg::Byte(0xaa)),
    ("GREENB", MikeyReg::Byte(0xab)),
    ("GREENC", MikeyReg::Byte(0xac)),
    ("GREEND", MikeyReg::Byte(0xad)),
    ("GREENE", MikeyReg::Byte(0xae)),
    ("GREENF", MikeyReg::Byte(0xaf)),
    ("BLUERED0", MikeyReg::Byte(0xb0)),
    ("BLUERED1", MikeyReg::Byte(0xb1)),
    ("BLUERED2", MikeyReg::Byte(0xb2)),
    ("BLUERED3", MikeyReg::Byte(0xb3)),
    ("BLUERED4", MikeyReg::Byte(0xb4)),
    ("BLUERED5", MikeyReg::Byte(0xb5)),
    ("BLUERED6", MikeyReg::Byte(0xb6)),
    ("BLUERED7", MikeyReg::Byte(0xb7)),
    ("BLUERED8", MikeyReg::Byte(0xb8)),
    ("BLUERED9", MikeyReg::Byte(0xb9)),
    ("BLUEREDA", MikeyReg::Byte(0xba)),
    ("BLUEREDB", MikeyReg::Byte(0xbb)),
    ("BLUEREDC", MikeyReg::Byte(0xbc)),
    ("BLUEREDD", MikeyReg::Byte(0xbd)),
    ("BLUEREDE", MikeyReg::Byte(0xbe)),
    ("BLUEREDF", MikeyReg::Byte(0xbf)),
    // Memory map control ($FFF9)
    ("MAPCTL", MikeyReg::MapCtl),
];

/// Canonical Suzy register name table (`$FC00`–`$FCB3`).
const SUZY_REGISTERS: &[(&str, SuzyReg)] = &[
    // 16-bit word registers and their low/high byte aliases ($FC00..=$FC2F)
    ("TMPADR", SuzyReg::Word(0x00)),
    ("TMPADRL", SuzyReg::WordByte(0x00)),
    ("TMPADRH", SuzyReg::WordByte(0x01)),
    ("TILTACUM", SuzyReg::Word(0x02)),
    ("TILTACUML", SuzyReg::WordByte(0x02)),
    ("TILTACUMH", SuzyReg::WordByte(0x03)),
    ("HOFF", SuzyReg::Word(0x04)),
    ("HOFFL", SuzyReg::WordByte(0x04)),
    ("HOFFH", SuzyReg::WordByte(0x05)),
    ("VOFF", SuzyReg::Word(0x06)),
    ("VOFFL", SuzyReg::WordByte(0x06)),
    ("VOFFH", SuzyReg::WordByte(0x07)),
    ("VIDBAS", SuzyReg::Word(0x08)),
    ("VIDBASL", SuzyReg::WordByte(0x08)),
    ("VIDBASH", SuzyReg::WordByte(0x09)),
    ("COLLBAS", SuzyReg::Word(0x0a)),
    ("COLLBASL", SuzyReg::WordByte(0x0a)),
    ("COLLBASH", SuzyReg::WordByte(0x0b)),
    ("VIDADR", SuzyReg::Word(0x0c)),
    ("VIDADRL", SuzyReg::WordByte(0x0c)),
    ("VIDADRH", SuzyReg::WordByte(0x0d)),
    ("COLLADR", SuzyReg::Word(0x0e)),
    ("COLLADRL", SuzyReg::WordByte(0x0e)),
    ("COLLADRH", SuzyReg::WordByte(0x0f)),
    ("SCBNEXT", SuzyReg::Word(0x10)),
    ("SCBNEXTL", SuzyReg::WordByte(0x10)),
    ("SCBNEXTH", SuzyReg::WordByte(0x11)),
    ("SPRDLINE", SuzyReg::Word(0x12)),
    ("SPRDLINEL", SuzyReg::WordByte(0x12)),
    ("SPRDLINEH", SuzyReg::WordByte(0x13)),
    ("HPOSSTRT", SuzyReg::Word(0x14)),
    ("HPOSSTRTL", SuzyReg::WordByte(0x14)),
    ("HPOSSTRTH", SuzyReg::WordByte(0x15)),
    ("VPOSSTRT", SuzyReg::Word(0x16)),
    ("VPOSSTRTL", SuzyReg::WordByte(0x16)),
    ("VPOSSTRTH", SuzyReg::WordByte(0x17)),
    ("SPRHSIZ", SuzyReg::Word(0x18)),
    ("SPRHSIZL", SuzyReg::WordByte(0x18)),
    ("SPRHSIZH", SuzyReg::WordByte(0x19)),
    ("SPRVSIZ", SuzyReg::Word(0x1a)),
    ("SPRVSIZL", SuzyReg::WordByte(0x1a)),
    ("SPRVSIZH", SuzyReg::WordByte(0x1b)),
    ("STRETCH", SuzyReg::Word(0x1c)),
    ("STRETCHL", SuzyReg::WordByte(0x1c)),
    ("STRETCHH", SuzyReg::WordByte(0x1d)),
    ("TILT", SuzyReg::Word(0x1e)),
    ("TILTL", SuzyReg::WordByte(0x1e)),
    ("TILTH", SuzyReg::WordByte(0x1f)),
    ("SPRDOFF", SuzyReg::Word(0x20)),
    ("SPRDOFFL", SuzyReg::WordByte(0x20)),
    ("SPRDOFFH", SuzyReg::WordByte(0x21)),
    ("SPRVPOS", SuzyReg::Word(0x22)),
    ("SPRVPOSL", SuzyReg::WordByte(0x22)),
    ("SPRVPOSH", SuzyReg::WordByte(0x23)),
    ("COLLOFF", SuzyReg::Word(0x24)),
    ("COLLOFFL", SuzyReg::WordByte(0x24)),
    ("COLLOFFH", SuzyReg::WordByte(0x25)),
    ("VSIZACUM", SuzyReg::Word(0x26)),
    ("VSIZACUML", SuzyReg::WordByte(0x26)),
    ("VSIZACUMH", SuzyReg::WordByte(0x27)),
    ("HSIZOFF", SuzyReg::Word(0x28)),
    ("HSIZOFFL", SuzyReg::WordByte(0x28)),
    ("HSIZOFFH", SuzyReg::WordByte(0x29)),
    ("VSIZOFF", SuzyReg::Word(0x2a)),
    ("VSIZOFFL", SuzyReg::WordByte(0x2a)),
    ("VSIZOFFH", SuzyReg::WordByte(0x2b)),
    ("SCBADR", SuzyReg::Word(0x2c)),
    ("SCBADRL", SuzyReg::WordByte(0x2c)),
    ("SCBADRH", SuzyReg::WordByte(0x2d)),
    ("PROCADR", SuzyReg::Word(0x2e)),
    ("PROCADRL", SuzyReg::WordByte(0x2e)),
    ("PROCADRH", SuzyReg::WordByte(0x2f)),
    // Hardware math registers ($FC52..=$FC6F, aliasing words[0x12..=0x2F])
    ("MATHD", SuzyReg::WordByte(0x12)),
    ("MATHC", SuzyReg::WordByte(0x13)),
    ("MATHB", SuzyReg::WordByte(0x14)),
    ("MATHA", SuzyReg::WordByte(0x15)),
    ("MATHP", SuzyReg::WordByte(0x16)),
    ("MATHN", SuzyReg::WordByte(0x17)),
    ("MATHH", SuzyReg::WordByte(0x20)),
    ("MATHG", SuzyReg::WordByte(0x21)),
    ("MATHF", SuzyReg::WordByte(0x22)),
    ("MATHE", SuzyReg::WordByte(0x23)),
    ("MATHM", SuzyReg::WordByte(0x2c)),
    ("MATHL", SuzyReg::WordByte(0x2d)),
    ("MATHK", SuzyReg::WordByte(0x2e)),
    ("MATHJ", SuzyReg::WordByte(0x2f)),
    // Sprite/system/input/cartridge registers ($FC80..=$FCB3)
    ("SPRCTL0", SuzyReg::Control(0)),
    ("SPRCTL1", SuzyReg::Control(1)),
    ("SPRCOLL", SuzyReg::Control(2)),
    ("SPRINIT", SuzyReg::Control(3)),
    ("SUZYHREV", SuzyReg::Byte(0x88)),
    ("SUZYSREV", SuzyReg::Byte(0x89)),
    ("SUZYBUSEN", SuzyReg::BusEn),
    ("SPRGO", SuzyReg::SprGo),
    ("SPRSYS", SuzyReg::SprSys),
    ("JOYSTICK", SuzyReg::Joystick),
    ("SWITCHES", SuzyReg::Switches),
    ("RCART0", SuzyReg::Byte(0xb2)),
    ("RCART1", SuzyReg::Byte(0xb3)),
];

impl LynxExpression {
    /// Compile an Atari Lynx expression string once for repeated evaluation.
    ///
    /// # Errors
    /// Returns a positioned syntax, unknown-name, or resource-limit diagnostic.
    pub fn compile(source: &str) -> Result<Self, Diagnostic<ParseError>> {
        Self::compile_with_symbols(source, None)
    }

    /// Compile an Atari Lynx expression string, freezing any resolved 65SC02
    /// symbol addresses from `symbols` into constants.
    ///
    /// # Errors
    /// Returns a positioned syntax, unknown-name, or resource-limit diagnostic.
    pub fn compile_with_symbols(
        source: &str,
        symbols: Option<&Symbols>,
    ) -> Result<Self, Diagnostic<ParseError>> {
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
        let mut parser = LynxParser {
            input: source,
            offset: 0,
            nodes: Vec::new(),
            symbols,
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
    /// Reports division by zero, byte-budget exhaustion, invalid peek addresses, or
    /// [`Unavailable::NotCaptured`] when `val`/`value` is used without an access payload.
    pub fn evaluate(
        &self,
        ctx: &LynxExpressionContext<'_>,
    ) -> Result<i64, Diagnostic<Unavailable>> {
        let mut budget = MAX_PEEK_BYTES;
        self.eval(self.nodes.len() - 1, ctx, &mut budget)
    }

    fn eval(
        &self,
        index: usize,
        ctx: &LynxExpressionContext<'_>,
        budget: &mut u8,
    ) -> Result<i64, Diagnostic<Unavailable>> {
        let node = self.nodes[index];
        let error = |reason| Diagnostic {
            offset: usize::from(node.offset),
            reason,
        };
        let mut child = |idx: u8| self.eval(usize::from(idx), ctx, budget);
        match node.op {
            LynxOp::Constant(n) => Ok(n),
            LynxOp::Var(var) => read_var(var, ctx).map_err(error),
            LynxOp::Unary(op, inner) => Ok(op.apply(child(inner)?)),
            LynxOp::Binary(op, lhs, rhs) => {
                let left = child(lhs)?;
                match op {
                    Binary::LogicalAnd if left == 0 => Ok(0),
                    Binary::LogicalOr if left != 0 => Ok(1),
                    _ => op.apply(left, child(rhs)?).map_err(error),
                }
            }
            LynxOp::Peek {
                space,
                width,
                little,
                address,
            } => {
                let addr = child(address)?;
                *budget = budget
                    .checked_sub(width)
                    .ok_or_else(|| error(Unavailable::ByteBudget))?;
                let unmapped = || error(Unavailable::Storage(top_core::PeekError::Unmapped));
                let mut value = 0_i64;
                match space {
                    LynxPeekSpace::Bus | LynxPeekSpace::Dram => {
                        let base = u16::try_from(addr).map_err(|_| unmapped())?;
                        for i in 0..width {
                            let a = base.wrapping_add(u16::from(i));
                            let byte = if space == LynxPeekSpace::Bus {
                                (ctx.peek_bus)(a)
                            } else {
                                (ctx.peek_dram)(a)
                            };
                            let shift = if little { i } else { width - 1 - i };
                            value |= i64::from(byte) << (shift * 8);
                        }
                    }
                    LynxPeekSpace::Mikey | LynxPeekSpace::Suzy => {
                        let base = u8::try_from(addr).map_err(|_| unmapped())?;
                        for i in 0..width {
                            let reg = base.wrapping_add(i);
                            let byte = if space == LynxPeekSpace::Mikey {
                                (ctx.peek_mikey)(reg)
                            } else {
                                (ctx.peek_suzy)(reg)
                            };
                            let shift = if little { i } else { width - 1 - i };
                            value |= i64::from(byte) << (shift * 8);
                        }
                    }
                }
                Ok(value)
            }
        }
    }
}

fn read_var(var: LynxVar, ctx: &LynxExpressionContext<'_>) -> Result<i64, Unavailable> {
    let r = ctx.registers;
    Ok(match var {
        LynxVar::A => i64::from(r.a),
        LynxVar::X => i64::from(r.x),
        LynxVar::Y => i64::from(r.y),
        LynxVar::S => i64::from(r.s),
        LynxVar::P => i64::from(r.p),
        LynxVar::Pc => i64::from(r.pc),
        LynxVar::Flag(bit) => i64::from((r.p >> bit) & 1),
        LynxVar::Line => i64::from(ctx.mikey.lcd.raster()),
        LynxVar::Frame => i64::from_ne_bytes(ctx.map.fields.to_ne_bytes()),
        LynxVar::Timer(n) => i64::from(ctx.mikey.timers[usize::from(n)].count),
        LynxVar::SuzyActive => i64::from(ctx.suzy.sprite_busy),
        LynxVar::Sleeping => i64::from(ctx.mikey.sleeping),
        LynxVar::SuzyDone => i64::from(ctx.mikey.suzy_done_pending),
        LynxVar::IrqAsserted => i64::from(ctx.mikey.irq_asserted),
        LynxVar::MathBusy => i64::from(ctx.suzy.math_remaining != 0),
        LynxVar::Phase => i64::from(ctx.mikey.prescaler_phase),
        LynxVar::Tick => i64::from_ne_bytes(ctx.tick.to_ne_bytes()),
        LynxVar::AccessAddr => i64::from(ctx.access_addr.unwrap_or(r.pc)),
        LynxVar::AccessValue => i64::from(ctx.access_value.ok_or(Unavailable::NotCaptured)?),
        LynxVar::Mikey(reg) => read_mikey_reg(reg, ctx),
        LynxVar::Suzy(reg) => read_suzy_reg(reg, ctx),
    })
}

fn read_mikey_reg(reg: MikeyReg, ctx: &LynxExpressionContext<'_>) -> i64 {
    match reg {
        MikeyReg::Byte(offset) => i64::from((ctx.peek_mikey)(offset)),
        MikeyReg::IrqMask => i64::from(ctx.mikey.irq_mask),
        MikeyReg::SysCtl1 => i64::from(ctx.mikey.sysctl),
        MikeyReg::IoDir => i64::from(ctx.mikey.iodir),
        MikeyReg::SerCtl => i64::from(ctx.mikey.uart.status),
        MikeyReg::SerDat => i64::from(ctx.mikey.uart.rx_head_data),
        MikeyReg::SdoneAck => i64::from(ctx.mikey.suzy_done_pending),
        MikeyReg::CpuSleep => i64::from(ctx.mikey.sleeping),
        MikeyReg::DispCtl => i64::from(ctx.mikey.lcd.control()),
        MikeyReg::Pbkup => i64::from(ctx.mikey.lcd.pbkup()),
        MikeyReg::DispAdr => i64::from(ctx.mikey.lcd.dispadr()),
        MikeyReg::DispAdrLo => i64::from(ctx.mikey.lcd.dispadr().to_le_bytes()[0]),
        MikeyReg::DispAdrHi => i64::from(ctx.mikey.lcd.dispadr().to_le_bytes()[1]),
        MikeyReg::MapCtl => i64::from(ctx.map.mapctl_readback),
    }
}

fn read_suzy_reg(reg: SuzyReg, ctx: &LynxExpressionContext<'_>) -> i64 {
    match reg {
        SuzyReg::Word(offset) => {
            let i = usize::from(offset);
            i64::from(u16::from_le_bytes([
                ctx.suzy.words[i],
                ctx.suzy.words[i + 1],
            ]))
        }
        SuzyReg::WordByte(offset) => i64::from(ctx.suzy.words[usize::from(offset)]),
        SuzyReg::Control(index) => i64::from(ctx.suzy.control[usize::from(index)]),
        SuzyReg::Byte(offset) => i64::from((ctx.peek_suzy)(offset)),
        SuzyReg::BusEn => i64::from(ctx.suzy.bus_enabled),
        SuzyReg::SprGo => i64::from(ctx.suzy.sprgo),
        SuzyReg::SprSys => i64::from(ctx.suzy.sprsys),
        SuzyReg::Joystick => i64::from(ctx.suzy.joystick),
        SuzyReg::Switches => i64::from(ctx.suzy.pause),
    }
}

fn lookup_mikey(name: &str) -> Option<MikeyReg> {
    MIKEY_REGISTERS
        .iter()
        .find(|&&(reg, _)| reg.eq_ignore_ascii_case(name))
        .map(|&(_, reg)| reg)
}

fn lookup_suzy(name: &str) -> Option<SuzyReg> {
    SUZY_REGISTERS
        .iter()
        .find(|&&(reg, _)| reg.eq_ignore_ascii_case(name))
        .map(|&(_, reg)| reg)
}

fn parse_cpu_var(name: &str) -> Option<LynxVar> {
    let upper = name.to_ascii_uppercase();
    Some(match upper.as_str() {
        "A" => LynxVar::A,
        "X" => LynxVar::X,
        "Y" => LynxVar::Y,
        "S" | "SP" => LynxVar::S,
        "P" => LynxVar::P,
        "PC" => LynxVar::Pc,
        "N" | "FN" | "FLAG_N" => LynxVar::Flag(7),
        "V" | "FV" | "FLAG_V" => LynxVar::Flag(6),
        "B" | "FB" | "FLAG_B" => LynxVar::Flag(4),
        "D" | "FD" | "FLAG_D" => LynxVar::Flag(3),
        "I" | "FI" | "FLAG_I" => LynxVar::Flag(2),
        "Z" | "FZ" | "FLAG_Z" => LynxVar::Flag(1),
        "C" | "FC" | "FLAG_C" => LynxVar::Flag(0),
        _ => return None,
    })
}

fn parse_frame_var(name: &str) -> Option<LynxVar> {
    let lower = name.to_ascii_lowercase();
    Some(match lower.as_str() {
        "line" | "scanline" => LynxVar::Line,
        "frame" => LynxVar::Frame,
        "timer0" => LynxVar::Timer(0),
        "timer1" => LynxVar::Timer(1),
        "timer2" => LynxVar::Timer(2),
        "timer3" => LynxVar::Timer(3),
        "timer4" => LynxVar::Timer(4),
        "timer5" => LynxVar::Timer(5),
        "timer6" => LynxVar::Timer(6),
        "timer7" => LynxVar::Timer(7),
        "suzy_active" => LynxVar::SuzyActive,
        "sleeping" => LynxVar::Sleeping,
        "suzy_done" => LynxVar::SuzyDone,
        "irq" | "irq_asserted" => LynxVar::IrqAsserted,
        "math_busy" => LynxVar::MathBusy,
        "phase" => LynxVar::Phase,
        "tick" => LynxVar::Tick,
        "addr" | "address" => LynxVar::AccessAddr,
        "val" | "value" => LynxVar::AccessValue,
        _ => return None,
    })
}

fn parse_var(token: &str) -> Option<LynxVar> {
    if let Some((prefix, rest)) = token.split_once('.') {
        if prefix.eq_ignore_ascii_case("cpu")
            || prefix.eq_ignore_ascii_case("m65sc02")
            || prefix.eq_ignore_ascii_case("lynx")
        {
            if let Some(reg) = parse_cpu_var(rest) {
                return Some(reg);
            }
            if let Some(frame_var) = parse_frame_var(rest) {
                return Some(frame_var);
            }
        }
        if prefix.eq_ignore_ascii_case("mikey")
            || prefix.eq_ignore_ascii_case("io")
            || prefix.eq_ignore_ascii_case("lynx")
        {
            if let Some(reg) = lookup_mikey(rest) {
                return Some(LynxVar::Mikey(reg));
            }
            if let Some(frame_var) = parse_frame_var(rest) {
                return Some(frame_var);
            }
        }
        if prefix.eq_ignore_ascii_case("suzy")
            || prefix.eq_ignore_ascii_case("io")
            || prefix.eq_ignore_ascii_case("lynx")
        {
            if let Some(reg) = lookup_suzy(rest) {
                return Some(LynxVar::Suzy(reg));
            }
            if let Some(frame_var) = parse_frame_var(rest) {
                return Some(frame_var);
            }
        }
        return None;
    }
    parse_cpu_var(token)
        .or_else(|| parse_frame_var(token))
        .or_else(|| lookup_mikey(token).map(LynxVar::Mikey))
        .or_else(|| lookup_suzy(token).map(LynxVar::Suzy))
}

fn parse_peek_space(token: &str) -> Option<LynxPeekSpace> {
    if token.eq_ignore_ascii_case("lynx") || token.eq_ignore_ascii_case("bus") {
        Some(LynxPeekSpace::Bus)
    } else if token.eq_ignore_ascii_case("dram") || token.eq_ignore_ascii_case("ram") {
        Some(LynxPeekSpace::Dram)
    } else if token.eq_ignore_ascii_case("mikey") {
        Some(LynxPeekSpace::Mikey)
    } else if token.eq_ignore_ascii_case("suzy") {
        Some(LynxPeekSpace::Suzy)
    } else {
        None
    }
}

struct LynxParser<'a> {
    input: &'a str,
    offset: usize,
    nodes: Vec<LynxNode>,
    symbols: Option<&'a Symbols>,
}

#[derive(Clone, Copy)]
struct Term {
    id: u8,
    height: u8,
}

impl<'a> LynxParser<'a> {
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
                c.is_ascii_alphanumeric() || matches!(c, b'_' | b':' | b'.' | b'@' | b'$')
            })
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
        op: LynxOp,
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
        self.nodes.push(LynxNode {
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
                LynxOp::Binary(op, left.id, right.id),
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
            return self.node(start, LynxOp::Unary(op, term.id), term.height + 1);
        }
        if let Some((width, little)) = match token {
            "peek8" => Some((1, true)),
            "peek16be" => Some((2, false)),
            "peek16le" => Some((2, true)),
            "peek32be" => Some((4, false)),
            "peek32le" => Some((4, true)),
            _ => None,
        } {
            self.expect("(")?;
            let first = self.token();
            let saved = self.offset;
            let (space, addr) = if let Some(space) = parse_peek_space(first) {
                self.offset += first.len();
                if self.token() == "," {
                    self.offset += 1;
                    (space, self.expr(1, depth + 1)?)
                } else {
                    self.offset = saved;
                    (LynxPeekSpace::Bus, self.expr(1, depth + 1)?)
                }
            } else {
                (LynxPeekSpace::Bus, self.expr(1, depth + 1)?)
            };
            self.expect(")")?;
            return self.node(
                start,
                LynxOp::Peek {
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
                LynxOp::Unary(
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
        let op = if let Some(rest) = token
            .strip_prefix("65sc02:")
            .or_else(|| token.strip_prefix("lynx:"))
        {
            let addr = self
                .symbols
                .and_then(|symbols| symbols.lookup_cpu(Cpu::M65sc02, rest))
                .ok_or_else(|| error(ParseError::UnknownName))?;
            LynxOp::Constant(i64::from(addr))
        } else if first.is_ascii_digit() || first == b'$' {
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
            LynxOp::Constant(i64::from_ne_bytes(n.to_ne_bytes()))
        } else if let Some(var) = parse_var(token) {
            LynxOp::Var(var)
        } else if let Some(addr) = self
            .symbols
            .and_then(|symbols| symbols.lookup_cpu(Cpu::M65sc02, token))
        {
            LynxOp::Constant(i64::from(addr))
        } else {
            return Err(error(
                if first.is_ascii_alphabetic() || matches!(first, b'_' | b'.' | b'@') {
                    ParseError::UnknownName
                } else {
                    ParseError::ExpectedOperand
                },
            ));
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
    use core::num::NonZeroU64;

    use super::*;
    use top_core::lynx::LynxConfig;

    fn sample_system() -> System<Lynx> {
        let code = [0xeau8; 8];
        let len = u16::try_from(10 + code.len()).unwrap().to_be_bytes();
        let mut bll = alloc::vec![0x80, 8, 2, 0, len[0], len[1], b'B', b'S', b'9', b'3'];
        bll.extend_from_slice(&code);
        System::lynx_power_on_bll(LynxConfig::default(), &bll, NonZeroU64::MIN).unwrap()
    }

    #[test]
    fn evaluates_cpu_regs_mikey_suzy_frame_vars_and_peeks() {
        let mut system = sample_system();
        system.lynx_write_dram(0x0300, 0x34);
        system.lynx_write_dram(0x0301, 0x12);
        let eval = |src: &str, access: Option<(u16, Option<u8>)>| {
            let expr = LynxExpression::compile(src).unwrap();
            LynxExpressionContext::evaluate_system(&expr, &system, access).unwrap()
        };

        // BLL cold state: PC == $0200, S == $FF, P == $34 (I=1, D=0), MAPCTL latch == $0C
        // (Lynx II readback = (0x0C | 0x70) ^ 0x80 = 0xFC), DISPCTL == $09.
        assert_eq!(eval("pc == $0200 && cpu.s == $FF && cpu.i == 1", None), 1);
        assert_eq!(eval("mapctl == $FC && DISPCTL == $09", None), 1);
        assert_eq!(eval("MIKEYHREV == 2 && SUZYHREV == 1", None), 1);
        assert_eq!(
            eval("line == 0 && frame == 0 && !suzy_active && !sleeping", None),
            1
        );
        assert_eq!(eval("TIM0BKUP == $9E && TIM2BKUP == $68", None), 1);
        assert_eq!(
            eval("timer0 == $9E && timer2 == $68 && timer7 == 0", None),
            1
        );
        assert_eq!(eval("peek8(lynx, $0300)", None), 0x34);
        assert_eq!(eval("peek16le(dram, $0300)", None), 0x1234);
        assert_eq!(eval("peek16be($0300)", None), 0x3412);
        assert_eq!(eval("peek8(mikey, $88)", None), 2);
        assert_eq!(eval("peek8(suzy, $88)", None), 1);
        assert_eq!(
            eval("addr == $0300 && val == $34", Some((0x0300, Some(0x34)))),
            1
        );
    }

    #[test]
    fn resolves_all_named_mikey_and_suzy_registers() {
        let system = sample_system();
        for &(name, _) in MIKEY_REGISTERS {
            let expr = LynxExpression::compile(name).expect("valid Mikey register name");
            assert!(LynxExpressionContext::evaluate_system(&expr, &system, None).is_ok());
            let prefixed = alloc::format!("mikey.{name}");
            let expr = LynxExpression::compile(&prefixed).expect("prefixed Mikey register");
            assert!(LynxExpressionContext::evaluate_system(&expr, &system, None).is_ok());
        }
        for &(name, _) in SUZY_REGISTERS {
            let expr = LynxExpression::compile(name).expect("valid Suzy register name");
            assert!(LynxExpressionContext::evaluate_system(&expr, &system, None).is_ok());
            let prefixed = alloc::format!("suzy.{name}");
            let expr = LynxExpression::compile(&prefixed).expect("prefixed Suzy register");
            assert!(LynxExpressionContext::evaluate_system(&expr, &system, None).is_ok());
        }
        for n in 0..8u8 {
            let name = alloc::format!("timer{n}");
            let expr = LynxExpression::compile(&name).expect("timer var");
            assert!(LynxExpressionContext::evaluate_system(&expr, &system, None).is_ok());
        }
    }

    #[test]
    fn reports_parse_and_unavailable_diagnostics() {
        let system = sample_system();
        assert_eq!(
            LynxExpression::compile("unknown_reg").unwrap_err().reason,
            ParseError::UnknownName
        );
        let div0 = LynxExpression::compile("1 / 0").unwrap();
        assert_eq!(
            LynxExpressionContext::evaluate_system(&div0, &system, None)
                .unwrap_err()
                .reason,
            Unavailable::DivisionByZero
        );
        let missing_val = LynxExpression::compile("val == 1").unwrap();
        assert_eq!(
            LynxExpressionContext::evaluate_system(&missing_val, &system, None)
                .unwrap_err()
                .reason,
            Unavailable::NotCaptured
        );
        let short_circuit = LynxExpression::compile("0 && (1 / 0)").unwrap();
        assert_eq!(
            LynxExpressionContext::evaluate_system(&short_circuit, &system, None),
            Ok(0)
        );
    }
}
