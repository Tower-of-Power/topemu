// SPDX-License-Identifier: MPL-2.0
use std::{collections::BTreeMap, error::Error, fmt, fs, path::Path};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::{CycleScript, InputChange};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corpus {
    M68000,
    Z80,
}

impl Corpus {
    #[must_use]
    pub const fn directory(self) -> &'static str {
        match self {
            Self::M68000 => "m68000",
            Self::Z80 => "z80",
        }
    }

    #[must_use]
    pub const fn manifest(self) -> &'static str {
        match self {
            Self::M68000 => include_str!("../../../corpus/singlestep/m68000.sha256"),
            Self::Z80 => include_str!("../../../corpus/singlestep/z80.sha256"),
        }
    }

    #[must_use]
    pub const fn exceptions(self) -> &'static str {
        match self {
            Self::M68000 => include_str!("../../../corpus/singlestep/m68000.exceptions.tsv"),
            Self::Z80 => include_str!("../../../corpus/singlestep/z80.exceptions.tsv"),
        }
    }

    #[must_use]
    pub fn exception(self, selector: &str) -> Option<&'static str> {
        self.exceptions()
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| line.split_once('\t'))
            .find_map(|(key, reason)| (key == selector).then_some(reason))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct M68000Registers {
    pub d: [u32; 8],
    pub a: [u32; 7],
    pub usp: u32,
    pub ssp: u32,
    pub sr: u16,
    /// The next prefetch address, corresponding to P + 4 at setup.
    pub au: u32,
    pub ird: u16,
    pub irc: u16,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Z80Registers {
    pub a: u8,
    pub f: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,
    pub af_: u16,
    pub bc_: u16,
    pub de_: u16,
    pub hl_: u16,
    pub ix: u16,
    pub iy: u16,
    pub pc: u16,
    pub sp: u16,
    pub wz: u16,
    pub i: u8,
    pub r: u8,
    pub iff1: u8,
    pub iff2: u8,
    pub im: u8,
    pub ei: u8,
    pub p: u8,
    /// Zero or the F byte written by the preceding instruction.
    pub q: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Registers {
    M68000(M68000Registers),
    Z80(Z80Registers),
}

pub type SparseRam = BTreeMap<u32, u8>;

/// The transaction kinds of the 68000 corpus. They are the oracle's rows,
/// not bus cycle kinds: an idle run and an address error start no cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Idle,
    Read,
    Write,
    /// An indivisible read-modify-write. The format defines it; the pinned
    /// corpus has no such row (`TAS` is recorded as a read and a write).
    Tas,
    ReadAddressError,
    WriteAddressError,
}

/// What the oracle records of the pins besides address and data.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Signals {
    pub function_code: u8,
    pub upper: bool,
    pub lower: bool,
}

/// One row of a 68000 vector. `addr` is the address bus, so bit 0 is clear
/// and the strobes name the lane. `data` is the 16-bit data bus with an
/// unused lane as zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransactionRow {
    pub start: u64,
    pub clocks: u32,
    pub kind: RowKind,
    pub addr: u32,
    pub data: u32,
    pub signals: Signals,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tstate {
    pub addr: Option<u16>,
    pub data: Option<u8>,
    /// RD, WR, MREQ, IORQ in bits 0–3. A set bit means asserted.
    pub pins: u8,
}

impl Tstate {
    pub const RD: u8 = 1;
    pub const WR: u8 = 2;
    pub const MREQ: u8 = 4;
    pub const IORQ: u8 = 8;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Port {
    pub addr: u16,
    pub value: u8,
    pub write: bool,
}

#[derive(Clone, Debug)]
pub enum Trace {
    M68000(Vec<TransactionRow>),
    Z80 { rows: Vec<Tstate>, ports: Vec<Port> },
}

#[derive(Clone, Debug)]
pub struct Vector {
    pub name: String,
    pub file: String,
    pub corpus: Corpus,
    pub initial: Registers,
    pub expected: Registers,
    pub ram: SparseRam,
    pub final_ram: SparseRam,
    pub trace: Trace,
    pub clocks: u64,
    pub inputs: Vec<InputChange>,
    pub cycles: Vec<CycleScript>,
}

impl Vector {
    /// A real CPU runner uses this to skip an unresolved corpus divergence.
    #[must_use]
    pub fn quarantine_reason(&self) -> Option<&'static str> {
        self.corpus.exception(&self.file)
    }
}

#[derive(Debug)]
pub enum VectorError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Format(&'static str),
    HashMismatch,
}

impl fmt::Display for VectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::Json(error) => error.fmt(f),
            Self::Format(reason) => f.write_str(reason),
            Self::HashMismatch => f.write_str("SHA-256 differs from the pinned manifest"),
        }
    }
}

impl Error for VectorError {}

/// Parses one opcode file without modifying the corpus.
///
/// # Errors
/// Reports malformed fields, section lengths, or I/O errors.
pub fn load_file(corpus: Corpus, path: &Path) -> Result<Vec<Vector>, VectorError> {
    parse_file(corpus, path, &fs::read(path).map_err(VectorError::Io)?)
}

/// Verifies the pinned SHA-256 before parsing an opcode file.
///
/// # Errors
/// Reports I/O errors, a hash mismatch, or a malformed opcode file.
pub fn load_pinned_file(
    corpus: Corpus,
    path: &Path,
    expected_hash: &str,
) -> Result<Vec<Vector>, VectorError> {
    let bytes = fs::read(path).map_err(VectorError::Io)?;
    if format!("{:x}", Sha256::digest(&bytes)) != expected_hash {
        return Err(VectorError::HashMismatch);
    }
    parse_file(corpus, path, &bytes)
}

fn parse_file(corpus: Corpus, path: &Path, bytes: &[u8]) -> Result<Vec<Vector>, VectorError> {
    let file = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(VectorError::Format("missing UTF-8 filename"))?;
    match corpus {
        Corpus::M68000 => m68000(file, bytes),
        Corpus::Z80 => z80(file, bytes),
    }
}

struct Little<'a>(&'a [u8]);

impl<'a> Little<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], VectorError> {
        let (head, tail) = self
            .0
            .split_at_checked(len)
            .ok_or(VectorError::Format("truncated binary section"))?;
        self.0 = tail;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], VectorError> {
        self.take(N)?
            .try_into()
            .map_err(|_| VectorError::Format("short binary field"))
    }
    fn u32(&mut self) -> Result<u32, VectorError> {
        Ok(u32::from_le_bytes(self.array()?))
    }
    fn u16(&mut self) -> Result<u16, VectorError> {
        Ok(u16::from_le_bytes(self.array()?))
    }
    fn u8(&mut self) -> Result<u8, VectorError> {
        Ok(u8::from_le_bytes(self.array()?))
    }

    fn magic(&mut self, expected: u32) -> Result<(), VectorError> {
        if self.u32()? != expected {
            return Err(VectorError::Format("invalid binary section magic"));
        }
        Ok(())
    }

    fn section(&mut self, expected: u32) -> Result<Little<'a>, VectorError> {
        let size = (self.u32()? as usize)
            .checked_sub(8)
            .ok_or(VectorError::Format("invalid binary section size"))?;
        self.magic(expected)?;
        Ok(Little(self.take(size)?))
    }

    fn end(&self) -> Result<(), VectorError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(VectorError::Format("excess binary section bytes"))
        }
    }
}

fn m68000(file: &str, bytes: &[u8]) -> Result<Vec<Vector>, VectorError> {
    let mut r = Little(bytes);
    r.magic(0x1A3F_5D71)?;
    let count = r.u32()?;
    let mut vectors = Vec::new();
    for _ in 0..count {
        let mut test = r.section(0xABC1_2367)?;
        let mut name = test.section(0x89AB_CDEF)?;
        let len = name.u32()? as usize;
        let string = std::str::from_utf8(name.take(len)?)
            .map_err(|_| VectorError::Format("invalid vector name"))?;
        name.end()?;
        let (initial, ram) = m68000_state(test.section(0x0123_4567)?)?;
        let (expected, final_ram) = m68000_state(test.section(0x0123_4567)?)?;
        let (clocks, trace) = m68000_trace(test.section(0x4567_89AB)?)?;
        test.end()?;
        vectors.push(Vector {
            name: string.into(),
            file: file.into(),
            corpus: Corpus::M68000,
            initial,
            expected,
            ram,
            final_ram,
            trace: Trace::M68000(trace),
            clocks,
            inputs: Vec::new(),
            cycles: Vec::new(),
        });
    }
    r.end()?;
    Ok(vectors)
}

fn m68000_state(mut state: Little<'_>) -> Result<(Registers, SparseRam), VectorError> {
    let mut d = [0; 8];
    let mut a = [0; 7];
    for value in d.iter_mut().chain(&mut a) {
        *value = state.u32()?;
    }
    let usp = state.u32()?;
    let ssp = state.u32()?;
    let sr = word(state.u32()?)?;
    let au = state.u32()?;
    let ird = word(state.u32()?)?;
    let irc = word(state.u32()?)?;
    let mut ram = BTreeMap::new();
    for _ in 0..state.u32()? {
        let addr = state.u32()?;
        if addr >= 0x100_0000 || addr & 1 != 0 {
            return Err(VectorError::Format("invalid aligned 24-bit RAM address"));
        }
        let [upper, lower] = state.u16()?.to_be_bytes();
        ram.insert(addr, upper);
        ram.insert(addr | 1, lower);
    }
    state.end()?;
    Ok((
        Registers::M68000(M68000Registers {
            d,
            a,
            usp,
            ssp,
            sr,
            au,
            ird,
            irc,
        }),
        ram,
    ))
}

fn word(value: u32) -> Result<u16, VectorError> {
    u16::try_from(value).map_err(|_| VectorError::Format("invalid 16-bit word"))
}

fn m68000_trace(mut trace: Little<'_>) -> Result<(u64, Vec<TransactionRow>), VectorError> {
    let clocks = u64::from(trace.u32()?);
    let mut start = 0;
    let mut rows = Vec::new();
    for _ in 0..trace.u32()? {
        let kind = match trace.u8()? {
            0 => RowKind::Idle,
            1 => RowKind::Write,
            2 => RowKind::Read,
            3 => RowKind::Tas,
            4 => RowKind::ReadAddressError,
            5 => RowKind::WriteAddressError,
            _ => return Err(VectorError::Format("unknown 68000 transaction kind")),
        };
        let length = trace.u32()?;
        let mut row = TransactionRow {
            start,
            clocks: length,
            kind,
            addr: 0,
            data: 0,
            signals: Signals::default(),
        };
        if kind != RowKind::Idle {
            let fc = trace.u32()?;
            row.addr = trace.u32()?;
            row.data = u32::from(word(trace.u32()?)?);
            let upper = trace.u32()?;
            let lower = trace.u32()?;
            if fc > 7
                || row.addr >= 0x100_0000
                || row.addr & 1 != 0
                || upper > 1
                || lower > 1
                || upper + lower == 0
            {
                return Err(VectorError::Format("invalid 68000 transaction signals"));
            }
            row.signals = Signals {
                function_code: fc.to_le_bytes()[0],
                upper: upper != 0,
                lower: lower != 0,
            };
        }
        rows.push(row);
        start += u64::from(length);
    }
    trace.end()?;
    if start != clocks {
        return Err(VectorError::Format(
            "68000 transaction clocks do not match total",
        ));
    }
    Ok((clocks, rows))
}

#[derive(Deserialize)]
struct Z80State {
    #[serde(flatten)]
    registers: Z80Registers,
    ram: Vec<(u16, u8)>,
}

#[derive(Deserialize)]
struct Z80Case {
    name: String,
    initial: Z80State,
    #[serde(rename = "final")]
    expected: Z80State,
    cycles: Vec<(Option<u16>, Option<u8>, String)>,
    #[serde(default)]
    ports: Vec<(u16, u8, char)>,
}

fn z80(file: &str, bytes: &[u8]) -> Result<Vec<Vector>, VectorError> {
    let vectors: Vec<Z80Case> = serde_json::from_slice(bytes).map_err(VectorError::Json)?;
    vectors
        .into_iter()
        .map(|case| {
            let rows = case
                .cycles
                .into_iter()
                .map(|(addr, data, pins)| {
                    let bits = pins.as_bytes();
                    if bits.len() != 4 {
                        return Err(VectorError::Format("invalid Z80 pin string"));
                    }
                    let mut pins = 0;
                    for (index, (&actual, &pin)) in bits.iter().zip(b"rwmi").enumerate() {
                        if actual == pin {
                            pins |= 1 << index;
                        } else if actual != b'-' {
                            return Err(VectorError::Format("unknown Z80 pin"));
                        }
                    }
                    Ok(Tstate { addr, data, pins })
                })
                .collect::<Result<Vec<_>, _>>()?;
            let ports = case
                .ports
                .into_iter()
                .map(|(addr, value, kind)| match kind {
                    'r' | 'w' => Ok(Port {
                        addr,
                        value,
                        write: kind == 'w',
                    }),
                    _ => Err(VectorError::Format("unknown Z80 port direction")),
                })
                .collect::<Result<_, _>>()?;
            let ram = |state: Vec<(u16, u8)>| {
                state
                    .into_iter()
                    .map(|(addr, value)| (u32::from(addr), value))
                    .collect()
            };
            Ok(Vector {
                name: case.name,
                file: file.into(),
                corpus: Corpus::Z80,
                initial: Registers::Z80(case.initial.registers),
                expected: Registers::Z80(case.expected.registers),
                ram: ram(case.initial.ram),
                final_ram: ram(case.expected.ram),
                clocks: rows.len() as u64,
                trace: Trace::Z80 { rows, ports },
                inputs: Vec::new(),
                cycles: Vec::new(),
            })
        })
        .collect()
}
