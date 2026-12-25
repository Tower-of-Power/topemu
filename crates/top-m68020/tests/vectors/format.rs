// SPDX-License-Identifier: MPL-2.0
//! Zero-dependency parser for the 68EC020 `.vec` test vector format.

use core::fmt;

use top_m68020::bus::Port;
use top_m68020::ea::Size;
use top_m68020::state::SR_MASK;

/// Instruction or subsystem group a vector belongs to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Group {
    Decode,
    EffectiveAddress,
    DataMove,
    Arithmetic,
    LogicShift,
    MulDivWord,
    MulDivLong,
    BitField,
    Bcd,
    Control,
    CasChk,
    System,
    CallmRtm,
    Exception,
    Interrupt,
    Cache,
}

impl Group {
    /// Parses a group slug from a `.vec` file.
    #[must_use]
    pub fn from_slug(slug: &str) -> Option<Self> {
        Some(match slug {
            "decode" => Self::Decode,
            "ea" => Self::EffectiveAddress,
            "data-move" => Self::DataMove,
            "arith" => Self::Arithmetic,
            "logic-shift" => Self::LogicShift,
            "muldiv-w" => Self::MulDivWord,
            "muldiv-l" => Self::MulDivLong,
            "bit-bf" => Self::BitField,
            "bcd" => Self::Bcd,
            "control" => Self::Control,
            "cas-chk" => Self::CasChk,
            "system" => Self::System,
            "callm-rtm" => Self::CallmRtm,
            "exception" => Self::Exception,
            "interrupt" => Self::Interrupt,
            "cache" => Self::Cache,
            _ => return None,
        })
    }

    /// Canonical slug used in `.vec` files.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Decode => "decode",
            Self::EffectiveAddress => "ea",
            Self::DataMove => "data-move",
            Self::Arithmetic => "arith",
            Self::LogicShift => "logic-shift",
            Self::MulDivWord => "muldiv-w",
            Self::MulDivLong => "muldiv-l",
            Self::BitField => "bit-bf",
            Self::Bcd => "bcd",
            Self::Control => "control",
            Self::CasChk => "cas-chk",
            Self::System => "system",
            Self::CallmRtm => "callm-rtm",
            Self::Exception => "exception",
            Self::Interrupt => "interrupt",
            Self::Cache => "cache",
        }
    }
}

/// Provenance confidence level of a vector.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Confidence {
    Official,
    Consensus,
    SingleSource,
    Synthetic,
}

impl Confidence {
    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "official" => Self::Official,
            "consensus" => Self::Consensus,
            "single-source" => Self::SingleSource,
            "synthetic" => Self::Synthetic,
            _ => return None,
        })
    }
}

/// Expected effective address result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EaSpec {
    DataRegister(u8),
    AddressRegister(u8),
    Immediate(u32),
    Memory(u32),
}

/// Contiguous byte range placed in or checked against memory.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemChunk {
    pub address: u32,
    pub bytes: Vec<u8>,
}

/// Initial register overrides applied on top of `Cpu::new(pc)`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct InitRegs {
    pub d: [Option<u32>; 8],
    pub a: [Option<u32>; 8],
    pub usp: Option<u32>,
    pub isp: Option<u32>,
    pub msp: Option<u32>,
    pub pc: Option<u32>,
    pub sr: Option<u16>,
    pub vbr: Option<u32>,
    pub sfc: Option<u8>,
    pub dfc: Option<u8>,
    pub cacr: Option<u8>,
    pub caar: Option<u32>,
    pub stopped: Option<bool>,
}

/// Expected register values checked after execution.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExpectedRegs {
    pub d: [Option<u32>; 8],
    pub a: [Option<u32>; 8],
    pub usp: Option<u32>,
    pub isp: Option<u32>,
    pub msp: Option<u32>,
    pub pc: Option<u32>,
    pub sr: Option<u16>,
    pub sr_mask: u16,
    pub vbr: Option<u32>,
    pub sfc: Option<u8>,
    pub dfc: Option<u8>,
    pub cacr: Option<u8>,
    pub caar: Option<u32>,
    pub stopped: Option<bool>,
}

impl Default for ExpectedRegs {
    fn default() -> Self {
        Self {
            d: [None; 8],
            a: [None; 8],
            usp: None,
            isp: None,
            msp: None,
            pc: None,
            sr: None,
            sr_mask: SR_MASK,
            vbr: None,
            sfc: None,
            dfc: None,
            cacr: None,
            caar: None,
            stopped: None,
        }
    }
}

/// One parsed vector case.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VectorCase {
    pub name: String,
    pub group: Group,
    pub confidence: Confidence,
    pub note: Option<String>,
    pub port: Port,
    pub code: Vec<u8>,
    pub init_mem: Vec<MemChunk>,
    pub init_regs: InitRegs,
    pub expect_regs: ExpectedRegs,
    pub expect_mem: Vec<MemChunk>,
    pub expect_vector: Option<u8>,
    pub expect_clocks: Option<u32>,
    pub expect_mnemonic: Option<String>,
    pub ea_mode: Option<u8>,
    pub ea_size: Option<Size>,
    pub expect_ea: Option<EaSpec>,
    pub action: Option<String>,
    pub kernel: Option<String>,
}

/// Parse error with 1-indexed line number.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "line {}: {}", self.line, self.message)
    }
}

fn err(line: usize, message: impl Into<String>) -> ParseError {
    ParseError {
        line,
        message: message.into(),
    }
}

struct CaseBuilder {
    start_line: usize,
    name: Option<String>,
    group: Option<Group>,
    confidence: Confidence,
    note: Option<String>,
    port: Port,
    code: Vec<u8>,
    init_mem: Vec<MemChunk>,
    init_regs: InitRegs,
    expect_regs: ExpectedRegs,
    expect_mem: Vec<MemChunk>,
    expect_vector: Option<u8>,
    expect_clocks: Option<u32>,
    expect_mnemonic: Option<String>,
    ea_mode: Option<u8>,
    ea_size: Option<Size>,
    expect_ea: Option<EaSpec>,
    action: Option<String>,
    kernel: Option<String>,
}

impl CaseBuilder {
    fn new(start_line: usize) -> Self {
        Self {
            start_line,
            name: None,
            group: None,
            confidence: Confidence::Synthetic,
            note: None,
            port: Port::Long,
            code: Vec::new(),
            init_mem: Vec::new(),
            init_regs: InitRegs::default(),
            expect_regs: ExpectedRegs::default(),
            expect_mem: Vec::new(),
            expect_vector: None,
            expect_clocks: None,
            expect_mnemonic: None,
            ea_mode: None,
            ea_size: None,
            expect_ea: None,
            action: None,
            kernel: None,
        }
    }

    fn finish(self) -> Result<VectorCase, ParseError> {
        let name = self
            .name
            .ok_or_else(|| err(self.start_line, "case missing `case <name>`"))?;
        let group = self
            .group
            .ok_or_else(|| err(self.start_line, format!("case `{name}` missing `group`")))?;
        Ok(VectorCase {
            name,
            group,
            confidence: self.confidence,
            note: self.note,
            port: self.port,
            code: self.code,
            init_mem: self.init_mem,
            init_regs: self.init_regs,
            expect_regs: self.expect_regs,
            expect_mem: self.expect_mem,
            expect_vector: self.expect_vector,
            expect_clocks: self.expect_clocks,
            expect_mnemonic: self.expect_mnemonic,
            ea_mode: self.ea_mode,
            ea_size: self.ea_size,
            expect_ea: self.expect_ea,
            action: self.action,
            kernel: self.kernel,
        })
    }

    fn apply(&mut self, line: usize, key: &str, value: &str) -> Result<(), ParseError> {
        if let Some(reg) = key.strip_prefix("in.") {
            return apply_init_reg(&mut self.init_regs, line, reg, value);
        }
        if let Some(reg) = key.strip_prefix("out.") {
            if reg == "mem" {
                self.expect_mem.push(parse_mem_chunk(line, value)?);
                return Ok(());
            }
            return apply_expect_reg(&mut self.expect_regs, line, reg, value);
        }
        match key {
            "case" => {
                if self.name.is_some() {
                    return Err(err(line, "duplicate `case` key in block"));
                }
                self.name = Some(value.to_owned());
            }
            "group" => {
                self.group = Some(
                    Group::from_slug(value)
                        .ok_or_else(|| err(line, format!("unknown group `{value}`")))?,
                );
            }
            "confidence" => {
                self.confidence = Confidence::parse(value)
                    .ok_or_else(|| err(line, format!("unknown confidence `{value}`")))?;
            }
            "note" => self.note = Some(value.to_owned()),
            "port" => self.port = parse_port(line, value)?,
            "code" => self.code.extend(parse_hex_bytes(line, value)?),
            "mem" => self.init_mem.push(parse_mem_chunk(line, value)?),
            "sr_mask" => self.expect_regs.sr_mask = parse_hex_u16(line, value)?,
            "expect_vector" => {
                self.expect_vector = Some(
                    value
                        .parse::<u8>()
                        .map_err(|_| err(line, format!("invalid vector `{value}`")))?,
                );
            }
            "expect_clocks" => {
                self.expect_clocks = Some(
                    value
                        .parse::<u32>()
                        .map_err(|_| err(line, format!("invalid clock count `{value}`")))?,
                );
            }
            "expect_mnemonic" => self.expect_mnemonic = Some(value.to_owned()),
            "ea_mode" => self.ea_mode = Some(parse_hex_u8(line, value)?),
            "ea_size" => self.ea_size = Some(parse_size(line, value)?),
            "expect_ea" => self.expect_ea = Some(parse_ea_spec(line, value)?),
            "action" => self.action = Some(value.to_owned()),
            "kernel" => self.kernel = Some(value.to_owned()),
            _ => return Err(err(line, format!("unknown key `{key}`"))),
        }
        Ok(())
    }
}

/// Parses a `.vec` document into its ordered list of cases.
///
/// # Errors
///
/// Returns a [`ParseError`] naming the 1-indexed line on malformed input,
/// unknown keys, invalid numeric encodings, or incomplete blocks.
pub fn parse_vectors(source: &str) -> Result<Vec<VectorCase>, ParseError> {
    let mut cases = Vec::new();
    let mut current: Option<CaseBuilder> = None;

    for (index, raw_line) in source.lines().enumerate() {
        let line_no = index + 1;
        let line = raw_line.trim();
        if line.is_empty() || line == "---" {
            if let Some(builder) = current.take() {
                cases.push(builder.finish()?);
            }
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let (key, value) = line
            .split_once(char::is_whitespace)
            .ok_or_else(|| err(line_no, format!("expected `key value`, found `{line}`")))?;
        let builder = current.get_or_insert_with(|| CaseBuilder::new(line_no));
        builder.apply(line_no, key, value.trim())?;
    }
    if let Some(builder) = current.take() {
        cases.push(builder.finish()?);
    }
    Ok(cases)
}

fn reg_index(prefix: char, name: &str) -> Option<usize> {
    let rest = name.strip_prefix(prefix)?;
    if rest.len() != 1 {
        return None;
    }
    let digit = rest.parse::<usize>().ok()?;
    (digit < 8).then_some(digit)
}

fn apply_init_reg(
    regs: &mut InitRegs,
    line: usize,
    reg: &str,
    value: &str,
) -> Result<(), ParseError> {
    if let Some(index) = reg_index('d', reg) {
        regs.d[index] = Some(parse_hex_u32(line, value)?);
        return Ok(());
    }
    if let Some(index) = reg_index('a', reg) {
        regs.a[index] = Some(parse_hex_u32(line, value)?);
        return Ok(());
    }
    match reg {
        "usp" => regs.usp = Some(parse_hex_u32(line, value)?),
        "isp" => regs.isp = Some(parse_hex_u32(line, value)?),
        "msp" => regs.msp = Some(parse_hex_u32(line, value)?),
        "pc" => regs.pc = Some(parse_hex_u32(line, value)?),
        "sr" => regs.sr = Some(parse_hex_u16(line, value)?),
        "vbr" => regs.vbr = Some(parse_hex_u32(line, value)?),
        "sfc" => regs.sfc = Some(parse_hex_u8(line, value)?),
        "dfc" => regs.dfc = Some(parse_hex_u8(line, value)?),
        "cacr" => regs.cacr = Some(parse_hex_u8(line, value)?),
        "caar" => regs.caar = Some(parse_hex_u32(line, value)?),
        "stopped" => regs.stopped = Some(parse_bool(line, value)?),
        _ => return Err(err(line, format!("unknown register `in.{reg}`"))),
    }
    Ok(())
}

fn apply_expect_reg(
    regs: &mut ExpectedRegs,
    line: usize,
    reg: &str,
    value: &str,
) -> Result<(), ParseError> {
    if let Some(index) = reg_index('d', reg) {
        regs.d[index] = Some(parse_hex_u32(line, value)?);
        return Ok(());
    }
    if let Some(index) = reg_index('a', reg) {
        regs.a[index] = Some(parse_hex_u32(line, value)?);
        return Ok(());
    }
    match reg {
        "usp" => regs.usp = Some(parse_hex_u32(line, value)?),
        "isp" => regs.isp = Some(parse_hex_u32(line, value)?),
        "msp" => regs.msp = Some(parse_hex_u32(line, value)?),
        "pc" => regs.pc = Some(parse_hex_u32(line, value)?),
        "sr" => regs.sr = Some(parse_hex_u16(line, value)?),
        "vbr" => regs.vbr = Some(parse_hex_u32(line, value)?),
        "sfc" => regs.sfc = Some(parse_hex_u8(line, value)?),
        "dfc" => regs.dfc = Some(parse_hex_u8(line, value)?),
        "cacr" => regs.cacr = Some(parse_hex_u8(line, value)?),
        "caar" => regs.caar = Some(parse_hex_u32(line, value)?),
        "stopped" => regs.stopped = Some(parse_bool(line, value)?),
        _ => return Err(err(line, format!("unknown register `out.{reg}`"))),
    }
    Ok(())
}

fn strip_hex(text: &str) -> String {
    let trimmed = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .or_else(|| text.strip_prefix('$'))
        .unwrap_or(text);
    trimmed.chars().filter(|&ch| ch != '_').collect()
}

/// Parses a hexadecimal `u32` (optional `0x`/`$` prefix and `_` separators).
///
/// # Errors
///
/// Returns [`ParseError`] if `text` is not a valid 32-bit hex value.
pub fn parse_hex_u32(line: usize, text: &str) -> Result<u32, ParseError> {
    let clean = strip_hex(text);
    u32::from_str_radix(&clean, 16)
        .map_err(|_| err(line, format!("invalid 32-bit hex value `{text}`")))
}

/// Parses a hexadecimal `u16`.
///
/// # Errors
///
/// Returns [`ParseError`] if `text` is not a valid 16-bit hex value.
pub fn parse_hex_u16(line: usize, text: &str) -> Result<u16, ParseError> {
    let clean = strip_hex(text);
    u16::from_str_radix(&clean, 16)
        .map_err(|_| err(line, format!("invalid 16-bit hex value `{text}`")))
}

/// Parses a hexadecimal `u8`.
///
/// # Errors
///
/// Returns [`ParseError`] if `text` is not a valid 8-bit hex value.
pub fn parse_hex_u8(line: usize, text: &str) -> Result<u8, ParseError> {
    let clean = strip_hex(text);
    u8::from_str_radix(&clean, 16)
        .map_err(|_| err(line, format!("invalid 8-bit hex value `{text}`")))
}

fn parse_bool(line: usize, text: &str) -> Result<bool, ParseError> {
    match text {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => Err(err(line, format!("invalid bool `{text}`"))),
    }
}

fn parse_port(line: usize, text: &str) -> Result<Port, ParseError> {
    match text {
        "8" => Ok(Port::Byte),
        "16" => Ok(Port::Word),
        "32" => Ok(Port::Long),
        _ => Err(err(line, format!("invalid port width `{text}`"))),
    }
}

fn parse_size(line: usize, text: &str) -> Result<Size, ParseError> {
    match text {
        "b" | "B" => Ok(Size::Byte),
        "w" | "W" => Ok(Size::Word),
        "l" | "L" => Ok(Size::Long),
        _ => Err(err(line, format!("invalid operand size `{text}`"))),
    }
}

fn parse_hex_bytes(line: usize, text: &str) -> Result<Vec<u8>, ParseError> {
    let compact: String = text
        .chars()
        .filter(|ch| !ch.is_whitespace() && *ch != '_')
        .collect();
    if compact.len() & 1 != 0 {
        return Err(err(line, format!("odd number of hex digits in `{text}`")));
    }
    let mut bytes = Vec::with_capacity(compact.len() / 2);
    for pair in compact.as_bytes().chunks_exact(2) {
        let pair_str = core::str::from_utf8(pair)
            .map_err(|_| err(line, format!("invalid utf-8 in hex bytes `{text}`")))?;
        let byte = u8::from_str_radix(pair_str, 16)
            .map_err(|_| err(line, format!("invalid hex byte `{pair_str}`")))?;
        bytes.push(byte);
    }
    Ok(bytes)
}

fn parse_mem_chunk(line: usize, text: &str) -> Result<MemChunk, ParseError> {
    let (addr, data) = text.split_once(':').ok_or_else(|| {
        err(
            line,
            format!("expected `<addr>:<hex bytes>`, found `{text}`"),
        )
    })?;
    Ok(MemChunk {
        address: parse_hex_u32(line, addr.trim())?,
        bytes: parse_hex_bytes(line, data.trim())?,
    })
}

fn parse_ea_spec(line: usize, text: &str) -> Result<EaSpec, ParseError> {
    let (kind, value) = text
        .split_once(':')
        .ok_or_else(|| err(line, format!("expected `<kind>:<hex>`, found `{text}`")))?;
    match kind {
        "dn" => Ok(EaSpec::DataRegister(parse_hex_u8(line, value)?)),
        "an" => Ok(EaSpec::AddressRegister(parse_hex_u8(line, value)?)),
        "imm" => Ok(EaSpec::Immediate(parse_hex_u32(line, value)?)),
        "mem" => Ok(EaSpec::Memory(parse_hex_u32(line, value)?)),
        _ => Err(err(line, format!("unknown EA kind `{kind}`"))),
    }
}
