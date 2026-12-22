// SPDX-License-Identifier: MPL-2.0
//! Export a cartridge image as DASM source, guided by the code/data logger.
//!
//! The exporter reads the image, one flag byte per image byte (the logger's
//! `CODE`, `OPERAND`, `DATA_READ` and `DATA_WRITE` bits) and the program's
//! names. It writes a source file that DASM assembles back into the same
//! image, byte for byte. Nothing here touches an emulated bus.
//!
//! The decoder is `crate::mos6502`, which follows the opcode index of
//! `top-6502`. The source dialect is DASM's, from its public user guide \[1].
//!
//! Layout
//!
//! 1. The image is cut into banks of `bank_len` bytes (a power of two from 256
//!    to 4096, otherwise 4096). A bank is one `org` block, placed at `$1000`
//!    plus its image offset so that a listing of the export reads back with
//!    the same image offsets (see the importers). Its `rorg` is the bus
//!    address the program ran at: the reset vector of the bank gives it, with
//!    the top of the cartridge window as the fallback.
//! 2. A byte the logger saw as the first byte of an instruction starts an
//!    instruction. It is written as one only if its operand bytes carry
//!    `OPERAND`, none of them is the start of another instruction and the
//!    instruction fits in its bank. Anything else is data.
//! 3. A documented NMOS instruction is written as a mnemonic. An undocumented
//!    encoding, `BRK` and `JAM` are written as `.byte` rows with the decoded
//!    text in a comment, so that the output never depends on which
//!    undocumented mnemonics an assembler accepts, and `BRK` keeps its
//!    padding byte.
//! 4. Every other byte is data: `.byte` rows of eight, and `ds.b` for a run of
//!    sixteen or more equal bytes. A run the logger never saw, and so cannot
//!    claim is data, is marked `; unexplored`. The six bytes at the end of a
//!    full bank (the NMI, reset and IRQ vectors) are `.word` rows when no
//!    instruction covers them.
//!
//! Names and operands
//!
//! 5. A name from the program's symbols labels the byte at its image offset
//!    (or, for a single-bank image, its address in the window) if it is a plain
//!    identifier that is no mnemonic or directive and the byte is the start of
//!    a row. Other names are left out. A jump, branch, data operand or vector
//!    that points into the window of its own bank gets a label as well,
//!    `Code<bank>_<address>` when the target was executed and
//!    `Data<bank>_<address>` when not. An operand that leaves the window (the
//!    bank-switch hotspots, or a mirror such as `$1FF8`) stays a number, and
//!    so does one that points into the middle of an instruction.
//! 6. An operand in the TIA, RIOT or RAM area takes the name of the symbol at
//!    exactly that address, as an assignment before the first bank. Immediate
//!    operands never take a name, because a constant is not an address. A
//!    mirror address keeps its number, since the assignment would name the
//!    base address.
//! 7. DASM chooses the zero-page form when an operand is below `$100`, whatever
//!    the digits say. An absolute instruction with such an operand, and a
//!    zero-page encoding of the same operation, is written with the `.w`
//!    suffix, so that the encoding survives.
//!
//! Known unknowns
//!
//! - None recorded. The A26 unknown block (U-1400..U-1459) is full.
//!
//! References
//!
//! - \[1] DASM 2.20.14 user guide, <https://dasm-assembler.github.io/>. The
//!   directives used are `processor`, `org`, `rorg`, `.byte`, `.word`, `ds.b`
//!   and the `.w` suffix. Behaviour confirmed on DASM 2.20.18 output
//!   (fixtures in `crates/top-probe/tests/fixtures/a2600/export`).

use super::{A2600Symbols, MAX_BYTES, Symbol, a7800::A7800Symbols};
use crate::mos6502::{self, Mode};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use core::fmt::Write as _;

/// Append formatted text to a string, which cannot fail.
macro_rules! put {
    ($out:expr, $($arg:tt)*) => {
        $out.write_fmt(format_args!($($arg)*))
            .expect("a string takes any text")
    };
}

/// The first byte of an executed instruction: the logger's `CODE` bit.
pub const CDL_CODE: u8 = 1 << 0;
/// A later byte of an executed instruction: the logger's `OPERAND` bit.
pub const CDL_OPERAND: u8 = 1 << 1;
/// A data read: the logger's `DATA_READ` bit.
pub const CDL_DATA_READ: u8 = 1 << 2;
/// A data write: the logger's `DATA_WRITE` bit.
pub const CDL_DATA_WRITE: u8 = 1 << 3;

const MARIA_STRUCTURE: u8 = 1 << 4;

/// Equal bytes in a row that make a `ds.b` instead of `.byte` rows.
const MIN_RUN: usize = 16;
/// Bytes on a `.byte` row.
const ROW: usize = 8;
/// Longest name the exporter writes.
const MAX_NAME: usize = 48;
/// The bus address of the first bank in the output. Banks follow at the
/// distance of their image offsets.
const ORG_BASE: usize = 0x1000;

/// What an export produced.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Export {
    /// The DASM source.
    pub source: String,
    /// Bytes written as executed instructions.
    pub code_bytes: usize,
    /// Bytes the program read or wrote as data, and vector words.
    pub data_bytes: usize,
    /// Bytes the logger never saw.
    pub unseen_bytes: usize,
    /// Labels written.
    pub labels: usize,
}

/// A row of the output, found at the offset of its first byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Item {
    /// A documented instruction of this many bytes.
    Instruction(u8),
    /// An executed instruction written as bytes, of this many bytes.
    Opaque(u8),
    /// A vector word. The second byte starts nothing.
    Word,
    /// One byte of data.
    Data,
}

/// The opcode properties the exporter asks of every encoding.
struct Tables {
    documented: [bool; 256],
}

impl Tables {
    fn new() -> Self {
        let mut documented = [false; 256];
        for (opcode, slot) in (0..=u8::MAX).zip(documented.iter_mut()) {
            *slot = mos6502::decode(0, &[opcode, 0, 0]).is_some_and(|row| row.documented);
        }
        Self { documented }
    }

    /// Whether the operation has a documented zero-page form of the same
    /// indexing, which DASM prefers for an operand below `$100`.
    fn has_zero_page_form(&self, mnemonic: &str, mode: Mode) -> bool {
        let wanted = match mode {
            Mode::Absolute => Mode::ZeroPage,
            Mode::AbsoluteX => Mode::ZeroPageX,
            Mode::AbsoluteY => Mode::ZeroPageY,
            _ => return false,
        };
        (0..=u8::MAX).any(|opcode| {
            let (name, form) = mos6502::opcode(opcode);
            self.documented[usize::from(opcode)] && name == mnemonic && form == wanted
        })
    }
}

/// How an operand names its target.
enum Reference {
    /// A byte of the image, in the window of the instruction's bank.
    Target(usize),
    /// An address below the cartridge window: registers or RAM.
    Address(u16),
    /// A number.
    Number,
}

struct Layout<'a> {
    image: &'a [u8],
    flags: &'a [u8],
    banks: Vec<Bank>,
    atari_7800: bool,
    /// The row that starts at each offset.
    items: Vec<Option<Item>>,
}

/// The bank size the output uses for `bank_len`.
fn unit_of(bank_len: u32) -> usize {
    match usize::try_from(bank_len) {
        Ok(len) if (256..=4096).contains(&len) && len.is_power_of_two() => len,
        _ => 4096,
    }
}

#[derive(Clone, Copy)]
struct Bank {
    start: usize,
    end: usize,
    base: u16,
    vectors: bool,
}

impl<'a> Layout<'a> {
    fn new(image: &'a [u8], flags: &'a [u8], banks: Vec<Bank>, atari_7800: bool) -> Self {
        let mut layout = Self {
            image,
            flags,
            banks,
            items: vec![None; image.len()],
            atari_7800,
        };
        for index in 0..layout.banks.len() {
            layout.itemize(layout.banks[index]);
        }
        layout
    }

    fn itemize(
        &mut self,
        Bank {
            start,
            end,
            vectors,
            ..
        }: Bank,
    ) {
        // The three vector words of a whole bank, when nothing executed there.
        let vectors = vectors
            && end - start >= 6
            && self.flags[end - 6..end]
                .iter()
                .all(|flag| flag & (CDL_CODE | CDL_OPERAND) == 0);
        let mut at = start;
        while at < end {
            if vectors && at == end - 6 {
                for word in 0..3 {
                    self.items[at + word * 2] = Some(Item::Word);
                }
                return;
            }
            if self.flags[at] & (CDL_CODE | MARIA_STRUCTURE) == CDL_CODE
                && let Some(len) = self.instruction_at(at, end)
            {
                let pc = self.pc(at);
                let row = mos6502::decode(pc, &self.image[at..at + len])
                    .expect("the slice holds the whole instruction");
                let plain = row.documented && !matches!(row.mnemonic, "BRK" | "JAM");
                let size = u8::try_from(len).expect("an instruction has at most three bytes");
                self.items[at] = Some(if plain {
                    Item::Instruction(size)
                } else {
                    Item::Opaque(size)
                });
                at += len;
            } else {
                self.items[at] = Some(Item::Data);
                at += 1;
            }
        }
    }

    /// The length of the instruction the logger saw start at `at`, if its
    /// operand bytes are marked and fit before `end`.
    fn instruction_at(&self, at: usize, end: usize) -> Option<usize> {
        let len = mos6502::instruction_len(self.image[at]);
        let marked = at + len <= end
            && self.flags[at + 1..at + len]
                .iter()
                .all(|flag| flag & (CDL_OPERAND | CDL_CODE | MARIA_STRUCTURE) == CDL_OPERAND);
        marked.then_some(len)
    }

    fn bank_of(&self, at: usize) -> usize {
        self.banks.partition_point(|bank| bank.end <= at)
    }

    /// The bus address of the byte at image offset `at`.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a span fits in the 16-bit address space"
    )]
    fn pc(&self, at: usize) -> u16 {
        let bank = self.banks[self.bank_of(at)];
        bank.base.wrapping_add((at - bank.start) as u16)
    }

    /// The image offset of a bus address in the same span, at a row start.
    fn target(&self, at: usize, raw: u16) -> Option<usize> {
        let bank = self.banks[self.bank_of(at)];
        let reached = bank.start + usize::from(raw.checked_sub(bank.base)?);
        (reached < bank.end && self.items[reached].is_some()).then_some(reached)
    }

    /// What the operand of the row `row` at `at` refers to.
    fn reference(&self, at: usize, row: &mos6502::Row<'_>) -> Reference {
        let word = || u16::from_le_bytes([row.bytes[1], row.bytes[2]]);
        match row.mode {
            Mode::Relative => row
                .target
                .and_then(|raw| self.target(at, raw))
                .map_or(Reference::Number, Reference::Target),
            Mode::Absolute | Mode::AbsoluteX | Mode::AbsoluteY | Mode::Indirect => {
                let raw = word();
                if let Some(target) = self.target(at, raw) {
                    Reference::Target(target)
                } else if self.is_external_symbol_address(raw) {
                    Reference::Address(raw)
                } else {
                    Reference::Number
                }
            }
            Mode::ZeroPage
            | Mode::ZeroPageX
            | Mode::ZeroPageY
            | Mode::IndexedIndirect
            | Mode::IndirectIndexed => Reference::Address(u16::from(row.bytes[1])),
            Mode::Implied | Mode::Accumulator | Mode::Immediate => Reference::Number,
        }
    }

    fn is_external_symbol_address(&self, address: u16) -> bool {
        if self.atari_7800 {
            address < 0x4000
        } else {
            address <= 0x1fff && address & 0x1000 == 0
        }
    }

    /// Every offset an operand or a vector points at.
    fn targets(&self) -> BTreeSet<usize> {
        let mut found = BTreeSet::new();
        for (at, item) in self.items.iter().enumerate() {
            match item {
                Some(Item::Instruction(len)) => {
                    let row = self.row(at, usize::from(*len));
                    if let Reference::Target(target) = self.reference(at, &row) {
                        found.insert(target);
                    }
                }
                Some(Item::Word) => {
                    let raw = u16::from_le_bytes([self.image[at], self.image[at + 1]]);
                    if let Some(target) = self.target(at, raw) {
                        found.insert(target);
                    }
                }
                _ => {}
            }
        }
        found
    }

    fn row(&self, at: usize, len: usize) -> mos6502::Row<'_> {
        mos6502::decode(self.pc(at), &self.image[at..at + len])
            .expect("the slice holds the whole instruction")
    }
}

/// The bus address a bank ran at: its reset vector rounded down to the bank,
/// else the top of the window.
#[allow(clippy::cast_possible_truncation, reason = "a bank is at most 4 KiB")]
fn window_base(image: &[u8], start: usize, end: usize, unit: usize) -> u16 {
    let size = unit as u16;
    if end - start == unit && unit >= 4 {
        let vector = u16::from_le_bytes([image[end - 4], image[end - 3]]);
        if vector & 0x1000 != 0 {
            return vector & !(size - 1);
        }
    }
    0xf000 + (0x1000 - size)
}

/// Mnemonics and directives that cannot be labels.
const RESERVED: &[&str] = &[
    "a",
    "x",
    "y",
    "adc",
    "and",
    "asl",
    "bcc",
    "bcs",
    "beq",
    "bit",
    "bmi",
    "bne",
    "bpl",
    "brk",
    "bvc",
    "bvs",
    "clc",
    "cld",
    "cli",
    "clv",
    "cmp",
    "cpx",
    "cpy",
    "dec",
    "dex",
    "dey",
    "eor",
    "inc",
    "inx",
    "iny",
    "jmp",
    "jsr",
    "lda",
    "ldx",
    "ldy",
    "lsr",
    "nop",
    "ora",
    "pha",
    "php",
    "pla",
    "plp",
    "rol",
    "ror",
    "rti",
    "rts",
    "sbc",
    "sec",
    "sed",
    "sei",
    "sta",
    "stx",
    "sty",
    "tax",
    "tay",
    "tsx",
    "txa",
    "txs",
    "tya",
    "alr",
    "anc",
    "ane",
    "arr",
    "asr",
    "axs",
    "dcp",
    "isb",
    "isc",
    "jam",
    "kil",
    "las",
    "lax",
    "lxa",
    "rla",
    "rra",
    "sax",
    "sbx",
    "sha",
    "shx",
    "shy",
    "slo",
    "sre",
    "tas",
    "align",
    "byte",
    "dc",
    "dv",
    "echo",
    "eif",
    "else",
    "end",
    "endif",
    "endm",
    "eqm",
    "equ",
    "err",
    "hex",
    "if",
    "ifconst",
    "ifnconst",
    "incbin",
    "incdir",
    "include",
    "list",
    "long",
    "mac",
    "org",
    "processor",
    "repeat",
    "repend",
    "rend",
    "rorg",
    "seg",
    "set",
    "subroutine",
    "trace",
    "word",
    "ds",
];

/// Whether `name` can be a DASM label of ours.
fn is_label(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && name.len() <= MAX_NAME
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !RESERVED.contains(&name.to_ascii_lowercase().as_str())
}

/// Labels by offset, and every name in use.
struct Names {
    labels: BTreeMap<usize, Vec<String>>,
    claimed: BTreeSet<String>,
}

impl Names {
    fn new<'a>(
        layout: &Layout<'_>,
        symbols: impl Iterator<Item = Symbol<'a>>,
        unqualified: impl Fn(u16) -> Option<usize>,
    ) -> Self {
        let mut names = Self {
            labels: BTreeMap::new(),
            claimed: BTreeSet::new(),
        };
        for symbol in symbols {
            let place = symbol.place;
            let at = match place.image {
                Some(image) => usize::try_from(image).ok(),
                None => unqualified(place.address),
            };
            let Some(at) = at else { continue };
            if at < layout.image.len() && layout.items[at].is_some() && is_label(symbol.name) {
                names.add(at, symbol.name);
            }
        }
        for target in layout.targets() {
            if names.labels.contains_key(&target) {
                continue;
            }
            let kind = if layout.flags[target] & CDL_CODE != 0 {
                "Code"
            } else {
                "Data"
            };
            let name = format!("{kind}{}_{:04X}", layout.bank_of(target), layout.pc(target));
            names.add_generated(target, name);
        }
        names
    }

    fn add_generated(&mut self, at: usize, mut name: String) {
        while self.claimed.contains(&name) {
            name.push('_');
        }
        self.add(at, &name);
    }

    fn add(&mut self, at: usize, name: &str) {
        if self.claimed.insert(name.to_string()) {
            self.labels.entry(at).or_default().push(name.to_string());
        }
    }

    fn first(&self, at: usize) -> Option<&str> {
        self.labels
            .get(&at)
            .and_then(|names| names.first())
            .map(String::as_str)
    }
}

/// Assignments for the names of registers and RAM the program uses.
struct Equates<'a> {
    resolve: &'a dyn Fn(u16) -> Option<String>,
    /// Name by address; `None` once an address has been found to have no name
    /// the output can use.
    chosen: BTreeMap<u16, Option<String>>,
    used: BTreeMap<String, u16>,
}

impl<'a> Equates<'a> {
    fn new(resolve: &'a dyn Fn(u16) -> Option<String>) -> Self {
        Self {
            resolve,
            chosen: BTreeMap::new(),
            used: BTreeMap::new(),
        }
    }

    fn name(&mut self, address: u16, claimed: &BTreeSet<String>) -> Option<String> {
        if let Some(known) = self.chosen.get(&address) {
            return known.clone();
        }
        let found = (self.resolve)(address).filter(|name| {
            is_label(name)
                && !claimed.contains(name)
                && self.used.get(name).is_none_or(|&at| at == address)
        });
        if let Some(name) = &found {
            self.used.insert(name.clone(), address);
        }
        self.chosen.insert(address, found.clone());
        found
    }

    fn write(&self, out: &mut String) {
        let mut rows: Vec<_> = self.used.iter().collect();
        rows.sort_by_key(|&(name, &address)| (address, name.clone()));
        for (name, &address) in rows {
            if address < 0x100 {
                put!(out, "{name:<12} = ${address:02X}\n");
            } else {
                put!(out, "{name:<12} = ${address:04X}\n");
            }
        }
    }
}

/// `$XX` or `$XXXX` for a value.
fn number(value: u16, wide: bool) -> String {
    if wide {
        format!("${value:04X}")
    } else {
        format!("${value:02X}")
    }
}

/// Write `bytes` as `.byte` rows and `ds.b` runs.
fn write_bytes(out: &mut String, bytes: &[u8]) {
    let run = |from: usize| {
        bytes[from..]
            .iter()
            .take_while(|&&b| b == bytes[from])
            .count()
    };
    let mut at = 0;
    while at < bytes.len() {
        let repeat = run(at);
        if repeat >= MIN_RUN {
            put!(out, "        ds.b {repeat},${:02X}\n", bytes[at]);
            at += repeat;
            continue;
        }
        let mut end = at;
        while end < bytes.len() && end - at < ROW && run(end) < MIN_RUN {
            end += 1;
        }
        let row: Vec<_> = bytes[at..end].iter().map(|b| format!("${b:02X}")).collect();
        put!(out, "        .byte {}\n", row.join(","));
        at = end;
    }
}

/// The output being written, row by row.
struct Writer<'a> {
    layout: &'a Layout<'a>,
    names: &'a Names,
    tables: Tables,
    annotations: &'a BTreeMap<usize, MariaData>,
    equates: Equates<'a>,
    body: String,
    /// Bytes written as instructions, as data, and as unexplored.
    counts: [usize; 3],
}

impl Writer<'_> {
    /// Write the row that starts at `at`, with its labels. Returns its length.
    fn row(&mut self, at: usize) -> usize {
        let layout = self.layout;
        let bank = layout.bank_of(at);
        if at == layout.banks[bank].start {
            put!(
                self.body,
                "\n; ---- bank {bank} (image offset ${at:X}) ----\n        org  ${:04X}\n        rorg ${:04X}\n",
                (if layout.atari_7800 { 0x4000 } else { ORG_BASE }) + at,
                layout.banks[bank].base
            );
        }
        for name in self.names.labels.get(&at).into_iter().flatten() {
            self.body.push_str(name);
            self.body.push('\n');
        }
        match layout.items[at].expect("every walk position starts a row") {
            Item::Instruction(len) => {
                let len = usize::from(len);
                let row = layout.row(at, len);
                let reference = layout.reference(at, &row);
                let line = instruction(
                    &row,
                    &reference,
                    self.names,
                    &self.tables,
                    &mut self.equates,
                );
                self.body.push_str(&line);
                self.counts[0] += len;
                len
            }
            Item::Opaque(len) => {
                let len = usize::from(len);
                let row = layout.row(at, len);
                let bytes: Vec<_> = row.bytes.iter().map(|b| format!("${b:02X}")).collect();
                put!(
                    self.body,
                    "        .byte {:<14}; {}\n",
                    bytes.join(","),
                    row.text.to_ascii_lowercase()
                );
                self.counts[0] += len;
                len
            }
            Item::Word => {
                let raw = u16::from_le_bytes([layout.image[at], layout.image[at + 1]]);
                let value = layout
                    .target(at, raw)
                    .and_then(|target| self.names.first(target).map(str::to_string))
                    .unwrap_or_else(|| number(raw, true));
                put!(self.body, "        .word {value}\n");
                self.counts[1] += 2;
                2
            }
            Item::Data => {
                if let Some(record) = self.annotations.get(&at) {
                    let bytes = &layout.image[at..at + record.kind.byte_len()];
                    match record.kind {
                        MariaRecord::Dll => {
                            let list = u16::from_be_bytes([bytes[1], bytes[2]]);
                            let lines = (bytes[0] & 15) + 1;
                            put!(
                                self.body,
                                "        ; DLL at ${:04X}, DL ${list:04X}, {lines} scanlines\n",
                                record.address
                            );
                        }
                        kind => put!(
                            self.body,
                            "        ; {} at ${:04X}\n",
                            kind.description(),
                            record.address
                        ),
                    }
                }
                self.data(at)
            }
        }
    }

    /// A run of data bytes that are all seen or all unseen, up to the next
    /// label, row of another kind or bank.
    fn data(&mut self, at: usize) -> usize {
        let layout = self.layout;
        let seen = layout.flags[at] != 0;
        let mut end = at + 1;
        let mut limit = layout.banks[layout.bank_of(at)].end;
        if let Some(record) = self.annotations.get(&at) {
            limit = limit.min(at + record.kind.byte_len());
        }
        while end < limit
            && layout.items[end] == Some(Item::Data)
            && !self.names.labels.contains_key(&end)
            && (layout.flags[end] != 0) == seen
        {
            end += 1;
        }
        if seen {
            self.counts[1] += end - at;
        } else {
            self.body.push_str("        ; unexplored\n");
            self.counts[2] += end - at;
        }
        write_bytes(&mut self.body, &layout.image[at..end]);
        end - at
    }
}

/// Export a cartridge image as DASM source.
///
/// `flags` holds one byte per image byte with the bits `CDL_CODE`,
/// `CDL_OPERAND`, `CDL_DATA_READ` and `CDL_DATA_WRITE`, as the code/data logger
/// keeps them for the cartridge. `bank_len` is the size of a bank in bytes.
/// `symbols` supplies the names (see the module header).
///
/// Assembling the result with `dasm file.asm -f3 -ofile.bin` gives `image`
/// again, byte for byte.
///
/// # Errors
/// An empty or oversized image, and flags that are not as long as the image.
pub fn export_dasm(
    image: &[u8],
    flags: &[u8],
    bank_len: u32,
    symbols: &A2600Symbols,
) -> Result<Export, String> {
    validate(image, flags)?;
    let unit = unit_of(bank_len);
    let banks = (0..image.len())
        .step_by(unit)
        .map(|start| {
            let end = (start + unit).min(image.len());
            Bank {
                start,
                end,
                base: window_base(image, start, end, unit),
                vectors: end - start == unit,
            }
        })
        .collect();
    let layout = Layout::new(image, flags, banks, false);
    let names = Names::new(&layout, symbols.entries(), |address| {
        (image.len() <= unit && address & 0x1000 != 0).then_some(usize::from(address) & (unit - 1))
    });
    let resolve = |address| {
        let (name, distance) = symbols.resolve(u32::from(address), None)?;
        (distance == 0).then(|| name.to_string())
    };
    Ok(render(&layout, &names, &resolve, &BTreeMap::new()))
}

/// A complete MARIA structure observed in contiguous cartridge ROM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MariaData {
    /// Logical address of the first byte on MARIA's bus.
    pub address: u16,
    /// Structure observed by MARIA.
    pub kind: MariaRecord,
}

/// The lengths and roles of MARIA's DLL and DL structures.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MariaRecord {
    Dll,
    ShortHeader,
    LongHeader,
    Terminator,
}

impl MariaRecord {
    /// Number of bytes read by MARIA for this structure.
    #[must_use]
    pub const fn byte_len(self) -> usize {
        match self {
            Self::Dll => 3,
            Self::ShortHeader => 4,
            Self::LongHeader => 5,
            Self::Terminator => 2,
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Dll => "DLL",
            Self::ShortHeader => "DL short header",
            Self::LongHeader => "DL extended header",
            Self::Terminator => "DL terminator",
        }
    }
}

/// Export the stripped Atari 7800 cartridge payload, in physical image order.
///
/// `opcode_addresses` maps physical opcode offsets to their observed SALLY
/// addresses. An address discontinuity starts a new logical segment. Unobserved
/// regions are emitted as data and assigned a synthetic origin where necessary.
/// `maria` keys observed DLL entries, DL headers and terminators by image offset.
/// MARIA structure bytes take precedence over overlapping CPU coverage.
///
/// # Errors
/// Invalid image or coverage length, or a MARIA record outside the image.
pub fn export_a7800_dasm(
    image: &[u8],
    flags: &[u8],
    opcode_addresses: &BTreeMap<usize, u16>,
    maria: &BTreeMap<usize, MariaData>,
    symbols: &A7800Symbols,
) -> Result<Export, String> {
    validate(image, flags)?;
    let mut flags = flags.to_vec();
    for (&offset, record) in maria {
        let span = flags
            .get_mut(offset..offset.saturating_add(record.kind.byte_len()))
            .ok_or("MARIA record outside the cartridge image")?;
        for flag in span {
            *flag |= MARIA_STRUCTURE;
        }
    }

    let banks = observed_spans(image.len(), opcode_addresses);
    let layout = Layout::new(image, &flags, banks, true);
    let mut names = Names::new(&layout, symbols.entries(), |address| {
        let mut offsets = opcode_addresses
            .iter()
            .map(|(&offset, &pc)| (offset, pc))
            .chain(
                maria
                    .iter()
                    .map(|(&offset, record)| (offset, record.address)),
            )
            .filter_map(|(offset, observed)| (observed == address).then_some(offset));
        let offset = offsets.next()?;
        offsets.all(|other| other == offset).then_some(offset)
    });
    for (&offset, record) in maria {
        let kind = if record.kind == MariaRecord::Dll {
            "Dll"
        } else {
            "Dl"
        };
        names.add_generated(offset, format!("Maria{kind}_{offset:06X}"));
    }
    let resolve = |address| {
        let (name, distance) = symbols.resolve(address, None)?;
        (distance == 0).then(|| name.to_string())
    };
    Ok(render(&layout, &names, &resolve, maria))
}

/// Project observed opcode addresses onto contiguous assembly segments. In a
/// gap without any observation use bounded data segments, with no wrap in
/// DASM's logical address counter.
fn observed_spans(len: usize, opcodes: &BTreeMap<usize, u16>) -> Vec<Bank> {
    let mut banks = Vec::new();
    let mut start = 0;
    while start < len {
        let next = opcodes.range(start..len).next();
        let base = next
            .and_then(|(&offset, &pc)| pc.checked_sub(u16::try_from(offset - start).ok()?))
            .unwrap_or(0xc000);
        let limit = (start + 0x1_0000 - usize::from(base)).min(len);
        let end = opcodes
            .range(start..limit)
            .find_map(|(&offset, &pc)| {
                (usize::from(base) + offset - start != usize::from(pc) && offset > start)
                    .then_some(offset)
            })
            .unwrap_or(limit);
        banks.push(Bank {
            start,
            end,
            base,
            vectors: false,
        });
        start = end;
    }
    banks
}

fn validate(image: &[u8], flags: &[u8]) -> Result<(), String> {
    if image.is_empty() {
        return Err("the cartridge image is empty".into());
    }
    if image.len() > MAX_BYTES {
        return Err(format!(
            "the cartridge image has {} bytes, over the export limit of {MAX_BYTES}",
            image.len()
        ));
    }
    if flags.len() != image.len() {
        return Err(format!(
            "{} coverage bytes for an image of {} bytes",
            flags.len(),
            image.len()
        ));
    }
    Ok(())
}

fn render(
    layout: &Layout<'_>,
    names: &Names,
    resolve: &dyn Fn(u16) -> Option<String>,
    annotations: &BTreeMap<usize, MariaData>,
) -> Export {
    let mut writer = Writer {
        layout,
        names,
        annotations,
        tables: Tables::new(),
        equates: Equates::new(resolve),
        body: String::new(),
        counts: [0; 3],
    };
    let mut at = 0;
    while at < layout.image.len() {
        at += writer.row(at);
    }
    let [code, data, unseen] = writer.counts;
    let mut source = format!(
        "; Exported by TopEmu from the code and data logger.\n\
         ; {} bytes: {code} executed, {data} read or written as data, {unseen} unexplored.\n\
         ; Reassemble with `dasm <file> -f3 -o<image>` for the same bytes.\n\
         \x20       processor 6502\n",
        layout.image.len(),
    );
    if !writer.equates.used.is_empty() {
        source.push('\n');
        writer.equates.write(&mut source);
    }
    if layout.atari_7800 {
        source.push_str(
            "; Logical origins use observed SALLY fetches. Other origins may be synthetic.\n",
        );
    }
    source.push_str(&writer.body);
    Export {
        source,
        code_bytes: code,
        data_bytes: data,
        unseen_bytes: unseen,
        labels: names.labels.values().map(Vec::len).sum(),
    }
}

/// The operand of a branch that points at no label: its address, or, when the
/// target is past either end of the 16-bit address space (DASM does not wrap
/// there), its distance from the instruction.
fn branch_number(row: &mos6502::Row<'_>) -> String {
    let distance = 2 + i32::from(i8::from_ne_bytes([row.bytes[1]]));
    let linear = i32::from(row.pc) + distance;
    match u16::try_from(linear) {
        Ok(address) => number(address, true),
        // Not reachable for a bank at `$1000` or above with a branch of at most
        // 126 bytes back, but the operand stays right if a bank ever starts lower.
        Err(_) if distance < 0 => format!("*-{}", -distance),
        Err(_) => format!("*+{distance}"),
    }
}

/// One instruction row.
fn instruction(
    row: &mos6502::Row<'_>,
    reference: &Reference,
    names: &Names,
    tables: &Tables,
    equates: &mut Equates<'_>,
) -> String {
    let mnemonic = row.mnemonic.to_ascii_lowercase();
    let first = u16::from(row.bytes.get(1).copied().unwrap_or(0));
    let wide = row.bytes.len() == 3;
    let value = if wide {
        u16::from_le_bytes([row.bytes[1], row.bytes[2]])
    } else {
        first
    };
    let name = |equates: &mut Equates<'_>| match reference {
        Reference::Target(target) => names.first(*target).map(str::to_string),
        Reference::Address(address) => equates.name(*address, &names.claimed),
        Reference::Number => None,
    };
    let operand = match row.mode {
        Mode::Implied | Mode::Accumulator => String::new(),
        Mode::Immediate => format!("#${first:02X}"),
        Mode::Relative => name(equates).unwrap_or_else(|| branch_number(row)),
        _ => {
            let text = name(equates).unwrap_or_else(|| number(value, wide));
            match row.mode {
                Mode::ZeroPage | Mode::Absolute => text,
                Mode::ZeroPageX | Mode::AbsoluteX => format!("{text},x"),
                Mode::ZeroPageY | Mode::AbsoluteY => format!("{text},y"),
                Mode::IndexedIndirect => format!("({text},x)"),
                Mode::IndirectIndexed => format!("({text}),y"),
                _ => format!("({text})"),
            }
        }
    };
    let suffix = if wide && value < 0x100 && tables.has_zero_page_form(row.mnemonic, row.mode) {
        ".w"
    } else {
        ""
    };
    if operand.is_empty() {
        format!("        {mnemonic}\n")
    } else {
        format!("        {mnemonic}{suffix} {operand}\n")
    }
}
