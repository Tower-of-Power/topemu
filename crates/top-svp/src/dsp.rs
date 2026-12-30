// SPDX-License-Identifier: MPL-2.0
//! SSP1601 instruction execution and scheduling.
//!
//! # Proved fast path
//!
//! [`Svp::run`] batches [`Svp::clock_with_irom_overlay`] on the seven-tick
//! hardware grid, away from clock saturation. The caller fixes inputs and
//! reservations up to the exclusive bound. Only a boundary samples interrupts.
//! A suspended opcode or extension already sampled them, and `clock_edge`
//! only decrements `left` until the last clock. The batch can therefore go
//! straight to that clock, where it must still ask for the same grant. A
//! denial leaves one clock to retry. Both paths use `act` for the effects.
//! Other phases and unmapped fetches use the single-edge model.
//!
//! [`Svp::run_reserved`] also folds denied retries when the arbiter
//! guarantees a busy interval. A denial in `clock_edge` holds the same
//! phase, address and data until granted. After the first denial commits
//! that phase, only `next` changes on further denials. Stop on the first
//! clock at or after release or the exclusive cut, whichever comes first.
//! `reserved_bus_matches_single_edges_at_every_cut` checks both resources.
//!
//! Use the `svp-reference` feature to force single edges. The tests
//! `run_equals_single_edges_at_every_bound` and `split_rom_fetches_match_clock`
//! compare requests, edge counts and state at scheduler cuts.

use top_bus::{
    CycleKind,
    observe::svp::{self, Access, Word},
};
use top_time::Time;

use crate::board::{admit, low};
use crate::state::{Descriptor, Phase, Pmc, PmcPhase};
use crate::{
    Batch, ClockMultiplier, ConditionZero, DSP_TICKS, Event, Request, Resource, Scalars, Svp, word,
};

/// The ordinary grant closure erases all observation in the batch loop.
pub(crate) trait Bus {
    fn grant(&mut self, request: Request) -> bool;
    fn word(&mut self, _word: Word) {}
    fn retry(&self, next: u64, _before: u64) -> u64 {
        next
    }
}
impl<F: FnMut(Request) -> bool> Bus for F {
    fn grant(&mut self, request: Request) -> bool {
        self(request)
    }
}

struct Reserved<F> {
    free_at: F,
    release: u64,
}

impl<F: FnMut(Request) -> u64> Bus for Reserved<F> {
    fn grant(&mut self, request: Request) -> bool {
        self.release = (self.free_at)(request);
        request.at.edge >= self.release
    }

    fn retry(&self, next: u64, before: u64) -> u64 {
        let bound = before.min(self.release);
        next + bound.saturating_sub(next).div_ceil(DSP_TICKS) * DSP_TICKS
    }
}

struct Observed<G, W>(G, W);
impl<G: FnMut(Request) -> bool, W: FnMut(Word)> Bus for Observed<G, W> {
    fn grant(&mut self, request: Request) -> bool {
        self.0(request)
    }
    fn word(&mut self, word: Word) {
        self.1(word);
    }
}

const L: u16 = 0x1000;
const Z: u16 = 0x2000;
const OV: u16 = 0x4000;
const N: u16 = 0x8000;
const OP: u16 = 0x0100;
pub(crate) const IE: u16 = 0x0080;

// tablegen: selector
#[derive(Clone, Copy)]
pub enum Alu {
    Sub,
    Cmp,
    Add,
    And,
    Or,
    Xor,
}

// tablegen: selector
#[derive(Clone, Copy)]
pub enum Mac {
    Sub,
    Add,
    Clear,
}

// tablegen: selector
#[derive(Clone, Copy)]
pub enum Modify {
    Asr,
    Shl,
    Neg,
    Abs,
}

// tablegen: data
#[derive(Clone, Copy)]
pub enum Operand {
    Reg(u8),
    Pointer(u8),
    Indirect(u8),
    Ram(u16),
    Extension,
    Program(u8),
    AtAh,
    Imm(u8),
}

// tablegen: data
#[derive(Clone, Copy)]
pub enum Destination {
    Reg(u8),
    Pointer(u8),
    Indirect(u8),
    Ram(u16),
}

// tablegen: selector
#[derive(Clone, Copy)]
pub enum Op {
    Load(Operand, Destination),
    LoadProduct,
    Alu(Alu, Operand),
    Mac(Mac),
    Branch { call: bool },
    Modify(Modify),
    Flags { mask: u16, set: bool },
    Unresolved,
}

impl Op {
    /// Decode the canonical first word without consulting any machine state.
    #[must_use]
    #[inline]
    pub fn decode(opcode: u16) -> Self {
        // Decode the fetched word, never its address: writes to IRAM and
        // changes to the cartridge overlay need no invalidation. The same
        // entry also serves retries and restored mid-instruction phases.
        static OPS: [Op; 65_536] = {
            let mut table = [Op::Unresolved; 65_536];
            let mut i = 0u16;
            loop {
                table[i as usize] = Op::from_bits(i);
                if i == u16::MAX {
                    break table;
                }
                i += 1;
            }
        };
        OPS[usize::from(opcode)]
    }

    /// Canonical instruction encoding (crate header, note 3). Each row is
    /// the high byte of a 16-bit first word plus low-byte fields (hex unless
    /// written as bit fields). `j` is bit 8 (RAM bank), `pp` the pointer in
    /// the bank, `d`/`s` register selectors, `a` a direct RAM offset, `i`
    /// an immediate, `0` the canonical zero bit/nibble. Other fixed-field
    /// values and unallocated encodings have no established silicon meaning
    /// and decode as `Unresolved` (U-0190). Slots are issue/fetch slots for
    /// homogeneous program storage before external-port contention (H =
    /// measured/specified class, E = model-based exact count,
    /// `single-source`):
    ///
    /// ```text
    /// High      Low          Operation                                          Words Slots
    /// 00        dddd ssss    LD d,s (0000 NOP, 0065 RET)                        1     1E (PC +1, see slots())
    /// 02-03     dddd mmpp    LD d,(ri)                                          1     1E
    /// 04-05     ssss mmpp    LD (ri),s                                          1     1E
    /// 06-07     aaaaaaaa     LD AH,RAMj[a]                                      1     1E
    /// 08        dddd 0000    LDI d,next word                                    2     2E
    /// 0A-0B     dddd mmpp    LD d,((ri))                                        1     3H (AH/external prog-data)
    /// 0C-0D     0000 mmpp    LDI (ri),next word                                 2     2H
    /// 0E-0F     aaaaaaaa     LD RAMj[a],AH                                      1     1H
    /// 12-13     dddd 00pp    LD d,ri zero-extended                              1     1E
    /// 14-15     ssss 00pp    LD ri,s low byte only                              1     1E
    /// 18-1F     iiiiiiii     LDI ri,imm8 (bits 10:8 select r0-r7)               1     1H
    /// 37        nnqq mmpp    MPYS, RAM1 ptr 4+q, RAM0 ptr p                     1     1E
    /// 48-49     cccc 0000    CALL cond,next word (push PC after extension)      2     2E both paths
    /// 4A        dddd 0000    LD d,program[AH]                                   1     3E
    /// 4C-4D     cccc 0000    BRA cond,next word (consume target either path)    2     2H both paths
    /// 90-91     cccc 0ooo    MOD cond,op                                        1     1H tested MOD
    /// 94        0000 oooo    MOD F,op (unconditional flag action)               1     1E
    /// 97        nnqq mmpp    MPYA                                               1     1H
    /// B7        nnqq mmpp    MLD                                                1     1E
    /// ```
    ///
    /// Sources: N §2.4, svpdev assembler encoders (crate header ref. \[10\]),
    /// ares `instructions.cpp` (`consensus` canonical shared forms).
    #[allow(clippy::verbose_bit_mask)] // Fixed instruction fields follow the encoding table.
    const fn from_bits(opcode: u16) -> Self {
        let [hi, lo] = opcode.to_be_bytes();
        let bank = hi & 1;
        let pointer = (lo & 3) + bank * 4;
        let indirect = (lo & 15) | ((hi & 1) << 4);
        let reg = lo >> 4;
        let ram = opcode & 0x1ff;
        match hi {
            0 if lo == 0x37 => Self::LoadProduct,
            0 => Self::Load(Operand::Reg(lo & 15), Destination::Reg(reg)),
            2..=3 => Self::Load(Operand::Indirect(indirect), Destination::Reg(reg)),
            4..=5 => Self::Load(Operand::Reg(reg), Destination::Indirect(indirect)),
            6..=7 => Self::Load(Operand::Ram(ram), Destination::Reg(3)),
            8 if lo & 15 == 0 => Self::Load(Operand::Extension, Destination::Reg(reg)),
            0x0a..=0x0b if valid_double(indirect) => {
                Self::Load(Operand::Program(indirect), Destination::Reg(reg))
            }
            0x0c..=0x0d if reg == 0 => {
                Self::Load(Operand::Extension, Destination::Indirect(indirect))
            }
            0x0e..=0x0f => Self::Load(Operand::Reg(3), Destination::Ram(ram)),
            0x12..=0x13 if lo & 0xc == 0 => {
                Self::Load(Operand::Pointer(pointer), Destination::Reg(reg))
            }
            0x14..=0x15 if lo & 0xc == 0 => {
                Self::Load(Operand::Reg(reg), Destination::Pointer(pointer))
            }
            0x18..=0x1f => Self::Load(Operand::Imm(lo), Destination::Pointer(hi & 7)),
            0x37 => Self::Mac(Mac::Sub),
            0x48..=0x49 if lo & 15 == 0 => Self::Branch { call: true },
            0x4a if lo & 15 == 0 => Self::Load(Operand::AtAh, Destination::Reg(reg)),
            0x4c..=0x4d if lo & 15 == 0 => Self::Branch { call: false },
            0x90..=0x91 => match lo & 15 {
                2 => Self::Modify(Modify::Asr),
                3 => Self::Modify(Modify::Shl),
                6 => Self::Modify(Modify::Neg),
                7 => Self::Modify(Modify::Abs),
                _ => Self::Unresolved,
            },
            0x94 => {
                let mask = match lo {
                    2 | 3 => L,
                    4 | 5 => IE,
                    8 | 9 => OP,
                    14 | 15 => L | IE | OP,
                    _ => return Self::Unresolved,
                };
                Self::Flags {
                    mask,
                    set: lo & 1 != 0,
                }
            }
            0x97 => Self::Mac(Mac::Add),
            0xb7 => Self::Mac(Mac::Clear),
            _ => {
                let alu = match hi & 0xe0 {
                    0x20 => Alu::Sub,
                    0x60 => Alu::Cmp,
                    0x80 => Alu::Add,
                    0xa0 => Alu::And,
                    0xc0 => Alu::Or,
                    0xe0 => Alu::Xor,
                    _ => return Self::Unresolved,
                };
                let operand = match hi & 0x1f {
                    0 if reg == 0 => Operand::Reg(lo),
                    2..=3 if reg == 0 => Operand::Indirect(indirect),
                    6..=7 => Operand::Ram(ram),
                    8 if lo == 0 => Operand::Extension,
                    0x0a..=0x0b if reg == 0 && valid_double(indirect) => Operand::Program(indirect),
                    0x12..=0x13 if lo & 0xfc == 0 => Operand::Pointer(pointer),
                    0x18 => Operand::Imm(lo),
                    _ => return Self::Unresolved,
                };
                Self::Alu(alu, operand)
            }
        }
    }

    /// Whether this opcode fetches a second instruction word.
    #[must_use]
    pub const fn has_extension(self) -> bool {
        matches!(self.form(), Operand::Extension)
    }

    const fn form(self) -> Operand {
        match self {
            Self::Load(source, _) | Self::Alu(_, source) => source,
            Self::Branch { .. } => Operand::Extension,
            Self::LoadProduct
            | Self::Mac(_)
            | Self::Modify(_)
            | Self::Flags { .. }
            | Self::Unresolved => Operand::Imm(0),
        }
    }

    fn uses_short(self, opcode: u16) -> bool {
        let [_, lo] = opcode.to_be_bytes();
        let short = |p| p & 3 == 3;
        match self {
            Self::Load(Operand::Indirect(p) | Operand::Program(p), _)
            | Self::Load(_, Destination::Indirect(p))
            | Self::Alu(_, Operand::Indirect(p) | Operand::Program(p)) => short(p),
            Self::Mac(_) => short(lo) || short(lo >> 4),
            Self::Load(_, _)
            | Self::Alu(_, _)
            | Self::LoadProduct
            | Self::Branch { .. }
            | Self::Modify(_)
            | Self::Flags { .. }
            | Self::Unresolved => false,
        }
    }

    /// Issue slots below. A PC write through LD costs one extra slot
    /// (including RET) in the P/M count oracles; A assigns no separate cost
    /// (`single-source` per model). A 3-slot program-data read includes the
    /// extra discarded speculative fetch (crate header, note 9). ALU forms
    /// (high-byte bases 20 SUB, 60 CMP, 80 ADD, A0 AND, C0 OR, E0 EOR plus
    /// the offset below; result A op source, CMP flags from A−source and
    /// preserves A; A/P operands 32-bit, all others in bits 31:16 with zero
    /// low bits; wrap at 32 bits for OP=0; N/Z from the result — `consensus`
    /// for N/Z, no complete hardware L/OV/OP/MAC-overflow matrix known):
    ///
    /// ```text
    /// Offset  Low          Source                                  Words Slots
    /// +00     0000 ssss    Register s                                1     1E
    /// +02+j   0000 mmpp    RAMj via (ri)                             1     1H measured ptr form
    /// +06+j   aaaaaaaa     RAMj[a]                                   1     1E
    /// +08     00000000     Next program word                         2     2E
    /// +0A+j   0000 mmpp    Program word via ((ri))                   1     3H external prog-data
    /// +12+j   000000pp     Zero-extended pointer register            1     1E
    /// +18     iiiiiiii     Zero-extended immediate byte              1     1E
    /// ```
    const fn slots(self) -> u8 {
        let read = match self.form() {
            Operand::Extension => 2,
            Operand::Program(_) | Operand::AtAh => 3,
            _ => 1,
        };
        match self {
            Self::Load(_, Destination::Reg(6)) => read + 1,
            Self::Load(_, _)
            | Self::Alu(_, _)
            | Self::Branch { .. }
            | Self::Mac(_)
            | Self::LoadProduct
            | Self::Modify(_)
            | Self::Flags { .. }
            | Self::Unresolved => read,
        }
    }
}

const fn valid_double(encoded: u8) -> bool {
    encoded & 3 == 3 || encoded & 0xc == 0
}

const fn high(value: u32) -> u16 {
    (value >> 16) as u16
}
const fn wide(value: u16) -> u32 {
    (value as u32) << 16
}
const fn byte(value: u16) -> u8 {
    value.to_le_bytes()[0]
}
const fn signed(value: u32) -> i32 {
    i32::from_ne_bytes(value.to_ne_bytes())
}
const fn bits(value: i32) -> u32 {
    u32::from_ne_bytes(value.to_ne_bytes())
}

enum Blocked {
    Bus(Request),
    MissingIrom { address: u16, kind: CycleKind },
}

/// How an instruction left its execute stage.
enum Flow {
    Retired,
    Unresolved,
    /// A load wrote PC: one more edge, which keeps the value in the pipeline.
    Delay(u16),
}

/// A denied PM access: the stage to retry and the operand it holds.
struct Denied {
    phase: Phase,
    operand: u16,
    request: Request,
}

/// Progress of one program fetch in the batch loop.
enum Slot {
    /// The word, and the edge that completed the fetch.
    Word(u16, u64),
    /// Not complete: clocks left and the next edge.
    Held(u8, u64),
    /// Not a fetch the batch loop models.
    General,
}

impl From<Request> for Blocked {
    fn from(request: Request) -> Self {
        Self::Bus(request)
    }
}

/// Internal words still answered by the chip when no IROM is supplied
/// (crate header, boot header and note 5): the rejected-cartridge loop, the
/// default interrupt handler and the four vectors. The rest of the range
/// belongs to the missing library (HACK-0010).
const fn boot_word(address: u16) -> Option<u16> {
    Some(match address {
        0xfc00 => LD_PC,
        0xfc01 => REJECTED,
        0xfc04 | 0xfc05 => 0x0000, // NOP
        0xfc06 => 0x9405,          // MOD F, set IE
        0xfc07 => 0x0065,          // RET
        0xfffc => 0xfc08,          // RESET vector
        0xfffd => STUBS,
        0xfffe => STUBS + 2,
        0xffff => STUBS + 4,
        _ => return None,
    })
}

/// `LD PC,#imm16`.
const LD_PC: u16 = 0x0860;
/// Loop entered when the cartridge header is rejected.
const REJECTED: u16 = 0xfc00;
/// Shared default interrupt handler.
const HANDLER: u16 = 0xfc04;
/// First of the three two-word interrupt stubs in IRAM.
const STUBS: u16 = 0x03fa;

/// Program-fetch clocks per slot by region (crate header, note 9):
/// IRAM (`< $0400`) and IROM (`>= $FC00` in the supplied-IROM mapping, or a
/// `boot_word` without one) take one DSP clock per slot; cartridge ROM — and
/// the HACK-0010 cartridge overlay of the rest of the missing IROM range —
/// take five (`hw-measured` ~216 ns
/// external MPYA ≈ five clocks at the measured rate, nominal inference;
/// IRAM long runs approach one clock per slot). Fetch source and data
/// source are charged separately; do not scale mixed-region operations by
/// one blanket ROM cycle.
fn fetch_clocks(address: u16, cartridge_boot: bool) -> u8 {
    if address < 0x0400 || (address >= 0xfc00 && (!cartridge_boot || boot_word(address).is_some()))
    {
        1
    } else {
        ROM_CLOCKS
    }
}

const ROM_CLOCKS: u8 = 5;

/// Skip the effect-free clocks, stopping at the grant edge or the first
/// edge outside the window. An extension may start outside it already.
#[inline]
fn countdown(next: u64, before: u64, left: u8) -> (u8, u64) {
    let last = next + u64::from(left - 1) * DSP_TICKS;
    if last <= before {
        return (1, last);
    }
    let elapsed = before.saturating_sub(next).div_ceil(DSP_TICKS);
    let clocks = u8::try_from(elapsed).expect("fewer than one ROM slot elapsed");
    (left - clocks, next + elapsed * DSP_TICKS)
}

impl Svp<'_> {
    /// The word PC whose fetch starts on the next clock. Sample only after
    /// same-edge host effects. A grant retry is already inside the instruction.
    #[must_use]
    pub const fn instruction_start(&self) -> Option<u16> {
        let interrupt = self.s.st & IE != 0 && self.s.pending & 7 != 0;
        match self.s.pipe.phase {
            Phase::Boundary if !self.s.halted && !interrupt => Some(self.s.pc),
            Phase::Reset
            | Phase::Boundary
            | Phase::Opcode
            | Phase::Extension
            | Phase::Speculate
            | Phase::ProgramData
            | Phase::Execute
            | Phase::Write
            | Phase::Delay => None,
        }
    }

    /// Service the next DSP edge only if it is before the exclusive MD tick
    /// bound. The grant function arbitrates a physical ROM/DRAM effect on
    /// that edge. On denial the phase retries at the next DSP edge with no
    /// repeated effects. The caller orders same-edge host beats and inputs.
    pub fn clock(&mut self, before: u64, grant: impl FnMut(Request) -> bool) -> Event {
        self.clock_with_irom_overlay(before, false, grant)
    }

    /// The cartridge can answer missing IROM reads only when the caller
    /// allows HACK-0010's external overlay at this edge.
    #[inline(always)]
    #[allow(clippy::inline_always)] // Let the caller discard unused event payloads.
    pub fn clock_with_irom_overlay(
        &mut self,
        before: u64,
        overlay: bool,
        mut grant: impl FnMut(Request) -> bool,
    ) -> Event {
        self.clock_bus(before, overlay, &mut grant)
    }

    /// One edge with successful fetches and data effects in application order.
    /// A denied strobe emits nothing, even when an earlier operand succeeded.
    pub fn clock_observed(
        &mut self,
        before: u64,
        overlay: bool,
        grant: impl FnMut(Request) -> bool,
        observe: impl FnMut(Word),
    ) -> Event {
        self.clock_bus(before, overlay, &mut Observed(grant, observe))
    }

    fn clock_bus(&mut self, before: u64, overlay: bool, grant: &mut impl Bus) -> Event {
        if self.s.next >= before {
            return Event::Outside;
        }
        let at = self.next_edge();
        self.s.next = self.config.clock_multiplier.after(self.s.next);
        if self.s.halted {
            return Event::Halted;
        }
        match self.clock_edge(at, overlay, grant) {
            Ok(event) => event,
            Err(Blocked::Bus(request)) => Event::Waiting(request),
            Err(Blocked::MissingIrom { address, kind }) => {
                self.s.next = at.edge;
                Event::MissingIrom { address, kind }
            }
        }
    }

    /// Service every DSP edge before the exclusive MD tick bound, as repeated
    /// [`clock_with_irom_overlay`](Self::clock_with_irom_overlay) calls would:
    /// the same requests reach `grant` on the same edges, and the state at the
    /// bound is identical. No host beat, input or reservation may change below
    /// the bound. Stops early only at a missing IROM word.
    pub fn run(&mut self, before: u64, overlay: bool, grant: impl FnMut(Request) -> bool) -> Batch {
        self.run_bus(before, overlay, grant)
    }

    /// Like [`Self::run`], with an arbiter that returns the first MD tick
    /// available for this request. A value at or before the request grants
    /// it. Until release, retries must have no observable effect and the
    /// arbiter must guarantee denial. Use `run` to observe every attempt.
    pub fn run_reserved(
        &mut self,
        before: u64,
        overlay: bool,
        free_at: impl FnMut(Request) -> u64,
    ) -> Batch {
        self.run_bus(
            before,
            overlay,
            Reserved {
                free_at,
                release: 0,
            },
        )
    }

    fn run_bus(&mut self, before: u64, overlay: bool, mut grant: impl Bus) -> Batch {
        let mut batch = Batch::default();
        // The closed forms below hold for the plain seven-tick grid only.
        if cfg!(feature = "svp-reference")
            || !matches!(self.config.clock_multiplier, ClockMultiplier::Hardware)
            || before > u64::MAX - 8 * DSP_TICKS
        {
            while self.s.next < before && !batch.missing_irom {
                batch.edges += 1;
                self.edge(before, overlay, &mut batch, &mut grant);
            }
            return batch;
        }
        let start = self.s.next;
        // Only a host beat or reset can change the halt latch.
        if self.s.halted && start < before {
            batch.edges = (before - start).div_ceil(DSP_TICKS);
            self.s.next += batch.edges * DSP_TICKS;
            return batch;
        }
        while self.s.next < before {
            if self.instruction(before, overlay, &mut grant) {
                continue;
            }
            if self.s.pipe.left > 1 {
                let (left, next) = countdown(self.s.next, before, self.s.pipe.left);
                self.s.pipe.left = left;
                self.s.next = next;
                if next >= before {
                    break;
                }
            }
            if self.edge(before, overlay, &mut batch, &mut grant) {
                self.s.next = grant.retry(self.s.next, before);
            }
            if batch.missing_irom {
                // `clock` put the clock back, but the edge was tried.
                batch.edges = 1;
                break;
            }
        }
        batch.edges += self.s.next.saturating_sub(start) / DSP_TICKS;
        batch
    }

    /// Start or resume a fetch on the seven-tick grid. Returns `false`
    /// without changing state when the general edge must take over.
    #[inline(always)]
    #[allow(clippy::inline_always)] // The body of the batch loop.
    fn instruction(&mut self, before: u64, overlay: bool, grant: &mut impl Bus) -> bool {
        let (clocks, extension) = match self.s.pipe.phase {
            Phase::Boundary => {
                if self.s.st & IE != 0 && self.s.pending & 7 != 0 {
                    return false;
                }
                (ROM_CLOCKS, false)
            }
            Phase::Opcode => (self.s.pipe.left, false),
            Phase::Extension => (self.s.pipe.left, true),
            Phase::Reset
            | Phase::Speculate
            | Phase::ProgramData
            | Phase::Execute
            | Phase::Write
            | Phase::Delay => return false,
        };
        let (first, at) = match self.fetch_slot(clocks, before, overlay, grant) {
            Slot::Word(word, at) => (word, at),
            Slot::Held(left, next) => {
                if !extension {
                    self.s.pipe.phase = Phase::Opcode;
                }
                self.s.pipe.left = left;
                self.s.next = next;
                return true;
            }
            Slot::General => return false,
        };
        self.s.pc = self.s.pc.wrapping_add(1);
        self.s.next = at + DSP_TICKS;
        let opcode = if extension { self.s.pipe.opcode } else { first };
        let op = Op::decode(opcode);
        if !extension && self.s.st & 0x18 != 0 && !self.config.ignore_rb && op.uses_short(opcode) {
            self.boundary();
            return true;
        }
        let form = op.form();
        let (operand, at) = match form {
            Operand::Extension if extension => (first, at),
            Operand::Extension => match self.fetch_slot(ROM_CLOCKS, before, overlay, grant) {
                Slot::Word(word, at) => {
                    self.s.pc = self.s.pc.wrapping_add(1);
                    self.s.next = at + DSP_TICKS;
                    (word, at)
                }
                Slot::Held(left, next) => {
                    self.hold(Phase::Extension, left, opcode, self.s.pipe.operand);
                    self.s.next = next;
                    return true;
                }
                Slot::General => {
                    let clocks = fetch_clocks(self.s.pc, self.config.cartridge_boot);
                    self.hold(Phase::Extension, clocks, opcode, self.s.pipe.operand);
                    return true;
                }
            },
            Operand::Program(_) | Operand::AtAh => {
                let clocks = fetch_clocks(self.s.pc, self.config.cartridge_boot);
                self.hold(Phase::Speculate, clocks, opcode, self.s.pipe.operand);
                return true;
            }
            _ => (self.s.pipe.operand, at),
        };
        match self.act(op, opcode, operand, Time::md(at), grant) {
            Ok(Flow::Retired | Flow::Unresolved) => self.boundary(),
            Ok(Flow::Delay(_)) if self.s.next < before => {
                self.s.next += DSP_TICKS;
                self.boundary();
            }
            Ok(Flow::Delay(value)) => self.hold(Phase::Delay, 1, opcode, value),
            Err(denied) => {
                self.hold(denied.phase, 1, opcode, denied.operand);
                self.s.next = grant.retry(self.s.next, before);
            }
        }
        true
    }

    /// The program word at PC, with `rom_clocks` left for an external fetch.
    #[inline(always)]
    #[allow(clippy::inline_always)] // The body of the batch loop.
    fn fetch_slot(&self, rom_clocks: u8, before: u64, overlay: bool, grant: &mut impl Bus) -> Slot {
        let next = self.s.next;
        let pc = self.s.pc;
        let internal = |bytes, index: u16| {
            if next < before {
                Slot::Word(word(bytes, usize::from(index)), next)
            } else {
                Slot::Held(1, next)
            }
        };
        let resource = if pc < 0x0400 {
            return internal(self.iram.bytes(), pc);
        } else if pc < 0xfc00 {
            Resource::Rom
        } else if let Some(irom) = self.irom.as_deref() {
            return internal(irom, pc - 0xfc00);
        } else if overlay && boot_word(pc).is_none() {
            Resource::RomOverlay
        } else {
            return Slot::General;
        };
        let (left, at) = countdown(next, before, rom_clocks);
        if at >= before {
            return Slot::Held(left, at);
        }
        let request = Request {
            resource,
            kind: CycleKind::Fetch,
            word: u32::from(pc),
            data: 0,
            at: Time::md(at),
        };
        if grant.grant(request) {
            Slot::Word(word(&self.rom, usize::from(pc)), at)
        } else {
            Slot::Held(1, grant.retry(at + DSP_TICKS, before))
        }
    }

    /// Leave an unfinished instruction in the pipeline.
    #[inline]
    fn hold(&mut self, phase: Phase, left: u8, opcode: u16, operand: u16) {
        self.arm(phase, left);
        self.s.pipe.opcode = opcode;
        self.s.pipe.operand = operand;
    }

    /// One general edge of `run`. Return whether it stalled on a bus.
    #[inline(never)]
    fn edge(
        &mut self,
        before: u64,
        overlay: bool,
        batch: &mut Batch,
        grant: &mut impl Bus,
    ) -> bool {
        match self.clock_bus(before, overlay, grant) {
            Event::Waiting(_) => return true,
            Event::Reset => batch.reset = true,
            Event::MissingIrom { .. } => batch.missing_irom = true,
            Event::Outside
            | Event::Running
            | Event::Halted
            | Event::Interrupt(_)
            | Event::Instruction { .. }
            | Event::Unresolved(_) => {}
        }
        false
    }

    #[inline(always)]
    #[allow(clippy::inline_always)] // Let the caller discard unused event payloads.
    fn clock_edge(
        &mut self,
        at: Time,
        overlay: bool,
        grant: &mut impl Bus,
    ) -> Result<Event, Blocked> {
        if self.s.pipe.left > 1 {
            self.s.pipe.left -= 1;
            return Ok(Event::Running);
        }
        match self.s.pipe.phase {
            Phase::Reset => {
                if self.using_cartridge_boot() {
                    self.documented_boot();
                } else {
                    self.s.pc = self.program(0xfffc, Some(Access::Read), at, overlay, grant)?;
                }
                self.boundary();
                Ok(Event::Reset)
            }
            Phase::Boundary => {
                if let Some(event) = self.take_interrupt(at, overlay, grant)? {
                    return Ok(event);
                }
                // This is the first clock of the fetch. The remaining clocks
                // count from the next edge, including any later grant wait.
                let clocks = fetch_clocks(self.s.pc, self.config.cartridge_boot);
                if clocks > 1 {
                    self.arm(Phase::Opcode, clocks - 1);
                    return Ok(Event::Running);
                }
                self.arm(Phase::Opcode, 1);
                self.opcode(at, overlay, grant)
            }
            Phase::Opcode => self.opcode(at, overlay, grant),
            Phase::Extension => {
                self.s.pipe.operand = self.fetch_pc(Access::Extension, at, overlay, grant)?;
                self.arm(Phase::Execute, 1);
                self.execute(Op::decode(self.s.pipe.opcode), at, grant)
                    .map_err(Blocked::from)
            }
            Phase::Speculate => {
                self.program(self.s.pc, None, at, overlay, grant)?;
                let address = match Op::decode(self.s.pipe.opcode).form() {
                    Operand::Program(pointer) => {
                        let index = self.indirect(pointer, false);
                        let address = self.data_word(index, grant);
                        self.put_data(index, address.wrapping_add(1), grant);
                        address
                    }
                    _ => high(self.s.a),
                };
                self.s.pipe.program_address = address;
                self.arm(
                    Phase::ProgramData,
                    fetch_clocks(address, self.config.cartridge_boot),
                );
                Ok(Event::Running)
            }
            Phase::ProgramData => {
                self.s.pipe.operand = self.program(
                    self.s.pipe.program_address,
                    Some(Access::Read),
                    at,
                    overlay,
                    grant,
                )?;
                self.arm(Phase::Execute, 1);
                self.execute(Op::decode(self.s.pipe.opcode), at, grant)
                    .map_err(Blocked::from)
            }
            Phase::Execute => self
                .execute(Op::decode(self.s.pipe.opcode), at, grant)
                .map_err(Blocked::from),
            Phase::Write => self
                .complete_load(Op::decode(self.s.pipe.opcode), at, grant)
                .map_err(Blocked::from),
            Phase::Delay => Ok(self.retire(Op::decode(self.s.pipe.opcode))),
        }
    }

    /// Opcode fetch, decode and, for one-slot forms, execution.
    #[inline(always)]
    #[allow(clippy::inline_always)] // Let the caller discard unused event payloads.
    fn opcode(&mut self, at: Time, overlay: bool, grant: &mut impl Bus) -> Result<Event, Blocked> {
        let opcode = self.fetch_pc(Access::Opcode, at, overlay, grant)?;
        self.s.pipe.opcode = opcode;
        let op = Op::decode(opcode);
        if self.s.st & 0x18 != 0 && !self.config.ignore_rb && op.uses_short(opcode) {
            return Ok(self.unresolved());
        }
        match op.form() {
            Operand::Extension => self.arm(
                Phase::Extension,
                fetch_clocks(self.s.pc, self.config.cartridge_boot),
            ),
            Operand::Program(_) | Operand::AtAh => {
                self.arm(
                    Phase::Speculate,
                    fetch_clocks(self.s.pc, self.config.cartridge_boot),
                );
            }
            _ => {
                self.arm(Phase::Execute, 1);
                return self.execute(op, at, grant).map_err(Blocked::from);
            }
        }
        Ok(Event::Running)
    }

    fn arm(&mut self, phase: Phase, clocks: u8) {
        self.s.pipe.phase = phase;
        self.s.pipe.left = clocks;
    }

    fn boundary(&mut self) {
        self.s.pipe = crate::Pipeline::at(Phase::Boundary);
    }

    /// Architectural result of the internal bootstrap (crate header, boot
    /// header and note 5), applied on the RESET edge without an IROM image.
    /// Its duration and cartridge bus reads are not modelled (HACK-0010).
    fn documented_boot(&mut self) {
        const STEP_ONE: u16 = 0x0800;
        self.s.st = 0;
        self.s.a = 0;
        self.s.status = 0;
        for stub in 0..3 {
            let index = usize::from(STUBS) + stub * 2;
            let _ = self.iram.set16w(index, LD_PC);
            let _ = self.iram.set16w(index + 1, HANDLER);
        }
        self.s.writes[4] = Descriptor {
            cursor: 0x1c_8400,
            mode: STEP_ONE,
        };
        // The PM4 read cursor stops after the word that decided the outcome.
        let flags = word(&self.rom, 0xe5);
        let cursor = if word(&self.rom, 0xe4) != 0x5356 {
            0xe5
        } else if flags & 0x03ff > 1 {
            0xe6
        } else {
            0xe8
        };
        if cursor == 0xe8 {
            self.s.status = 0xe000 | (flags & 0x1c00);
            self.s.x = 0;
            self.s.y = 0;
            let [_, _, _, r3, _, _, _, r7] = self.s.pointers;
            self.s.pointers = [0, 0, 0, r3, 0, 0, 0xfc, r7];
            self.s.pc = word(&self.rom, 0xe7);
        } else {
            self.s.pc = REJECTED;
        }
        self.s.reads[4] = Descriptor {
            cursor,
            mode: STEP_ONE,
        };
        self.s.pmc = Pmc {
            phase: PmcPhase::Address,
            address: low(cursor),
            mode: STEP_ONE,
            displacement: self.s.pmc.displacement,
        };
    }

    fn take_interrupt(
        &mut self,
        at: Time,
        overlay: bool,
        grant: &mut impl Bus,
    ) -> Result<Option<Event>, Blocked> {
        let pending = self.s.pending & 7;
        if self.s.st & IE == 0 || pending == 0 {
            return Ok(None);
        }
        // U-0196 hypothesis: lowest numbered pending line first.
        let line = pending.trailing_zeros().to_le_bytes()[0];
        let target = self.program(
            0xfffd + u16::from(line),
            Some(Access::Read),
            at,
            overlay,
            grant,
        )?;
        self.s.pending &= !(1 << line);
        self.s.st &= !IE;
        self.push(self.s.pc);
        self.s.pc = target;
        Ok(Some(Event::Interrupt(line)))
    }

    fn fetch_pc(
        &mut self,
        access: Access,
        at: Time,
        overlay: bool,
        grant: &mut impl Bus,
    ) -> Result<u16, Blocked> {
        let value = self.program(self.s.pc, Some(access), at, overlay, grant)?;
        self.s.pc = self.s.pc.wrapping_add(1);
        Ok(value)
    }

    fn program(
        &self,
        addr: u16,
        access: Option<Access>,
        at: Time,
        overlay: bool,
        grant: &mut impl Bus,
    ) -> Result<u16, Blocked> {
        let address = usize::from(addr);
        let kind = if access == Some(Access::Read) {
            CycleKind::Read
        } else {
            CycleKind::Fetch
        };
        let sample = |bus: &mut _, store, offset, data| {
            // Speculative fetches arbitrate but supply no instruction bytes.
            let Some(access) = access else { return data };
            Bus::word(
                bus,
                Word {
                    access,
                    address: u32::from(addr),
                    store,
                    offset,
                    data,
                },
            );
            data
        };
        let offset = u32::from(addr) * 2;
        if addr < 0x0400 {
            return Ok(sample(
                grant,
                Some(svp::IRAM),
                offset,
                word(self.iram.bytes(), address),
            ));
        }
        if addr >= 0xfc00 {
            if let Some(irom) = self.irom.as_deref() {
                return Ok(sample(
                    grant,
                    Some(svp::IROM),
                    offset - 0x1f800,
                    word(irom, address - 0xfc00),
                ));
            }
            if let Some(value) = boot_word(addr) {
                return Ok(sample(grant, None, 0, value));
            }
            if !overlay {
                return Err(Blocked::MissingIrom {
                    address: addr,
                    kind,
                });
            }
        }
        admit(
            grant,
            Request {
                resource: if addr < 0xfc00 {
                    Resource::Rom
                } else {
                    Resource::RomOverlay
                },
                kind,
                word: u32::from(addr),
                data: 0,
                at,
            },
        )?;
        Ok(sample(
            grant,
            (address * 2 + 1 < self.rom.len()).then_some(svp::PROGRAM),
            offset,
            word(&self.rom, address),
        ))
    }

    /// Execute the instruction in the pipeline on one general edge.
    fn execute(&mut self, op: Op, at: Time, grant: &mut impl Bus) -> Result<Event, Request> {
        let crate::Pipeline {
            opcode, operand, ..
        } = self.s.pipe;
        let result = self.act(op, opcode, operand, at, grant);
        self.settle(op, result)
    }

    /// Retry the destination write of a load on one general edge.
    fn complete_load(&mut self, op: Op, at: Time, grant: &mut impl Bus) -> Result<Event, Request> {
        let (source, destination) = match op {
            Op::Load(source, destination) => (source, destination),
            Op::LoadProduct
            | Op::Alu(_, _)
            | Op::Mac(_)
            | Op::Branch { .. }
            | Op::Modify(_)
            | Op::Flags { .. }
            | Op::Unresolved => return Ok(self.unresolved()),
        };
        let result = self.store(source, destination, self.s.pipe.operand, at, grant);
        self.settle(op, result)
    }

    fn settle(&mut self, op: Op, result: Result<Flow, Denied>) -> Result<Event, Request> {
        match result {
            Ok(Flow::Retired) => Ok(self.retire(op)),
            Ok(Flow::Unresolved) => Ok(self.unresolved()),
            Ok(Flow::Delay(value)) => {
                self.s.pipe.operand = value;
                self.arm(Phase::Delay, 1);
                Ok(Event::Running)
            }
            Err(denied) => {
                self.s.pipe.operand = denied.operand;
                self.arm(denied.phase, 1);
                Err(denied.request)
            }
        }
    }

    /// The effects of a fetched instruction, without its pipeline state.
    #[inline(always)]
    #[allow(clippy::inline_always)] // Keep the decoded operands in the DSP dispatch loop.
    fn act(
        &mut self,
        op: Op,
        opcode: u16,
        operand: u16,
        at: Time,
        grant: &mut impl Bus,
    ) -> Result<Flow, Denied> {
        let denied = |request| Denied {
            phase: Phase::Execute,
            operand,
            request,
        };
        match op {
            Op::Load(source, destination) => {
                let blind = matches!(destination, Destination::Reg(0));
                let value = self
                    .read_operand(source, operand, blind, at, grant)
                    .map_err(denied)?;
                return self.store(source, destination, value, at, grant);
            }
            Op::LoadProduct => self.s.a = self.product(),
            Op::Alu(alu, source) => {
                let rhs = match source {
                    Operand::Reg(3) => self.s.a,
                    Operand::Reg(7) => self.product(),
                    _ => wide(
                        self.read_operand(source, operand, false, at, grant)
                            .map_err(denied)?,
                    ),
                };
                self.alu(alu, rhs);
            }
            Op::Mac(mac) => self.mac(mac, opcode, grant),
            Op::Branch { call } => match self.condition(opcode) {
                Some(true) => {
                    if call {
                        self.push(self.s.pc);
                    }
                    self.s.pc = operand;
                }
                Some(false) => {}
                None => return Ok(Flow::Unresolved),
            },
            Op::Modify(modify) => match self.condition(opcode) {
                Some(true) => self.modify(modify),
                Some(false) => {}
                None => return Ok(Flow::Unresolved),
            },
            Op::Flags { mask, set } => {
                if set {
                    self.s.st |= mask;
                } else {
                    self.s.st &= !mask;
                }
            }
            Op::Unresolved => return Ok(Flow::Unresolved),
        }
        Ok(Flow::Retired)
    }

    #[inline(always)]
    #[allow(clippy::inline_always)] // Keep the decoded operands in the DSP dispatch loop.
    fn store(
        &mut self,
        source: Operand,
        destination: Destination,
        value: u16,
        at: Time,
        grant: &mut impl Bus,
    ) -> Result<Flow, Denied> {
        match destination {
            Destination::Reg(reg) => {
                self.write_reg(reg, matches!(source, Operand::Reg(0)), value, at, grant)
                    .map_err(|request| Denied {
                        phase: Phase::Write,
                        operand: value,
                        request,
                    })?;
                if reg == 6 {
                    return Ok(Flow::Delay(value));
                }
            }
            Destination::Pointer(index) => self.put_pointer(usize::from(index), value),
            Destination::Indirect(pointer) => {
                let index = self.indirect(pointer, true);
                self.put_data(index, value, grant);
            }
            Destination::Ram(index) => self.put_data(usize::from(index), value, grant),
        }
        Ok(Flow::Retired)
    }

    #[inline]
    fn retire(&mut self, op: Op) -> Event {
        let opcode = self.s.pipe.opcode;
        self.boundary();
        Event::Instruction {
            opcode,
            slots: op.slots(),
        }
    }

    fn unresolved(&mut self) -> Event {
        let opcode = self.s.pipe.opcode;
        self.boundary();
        Event::Unresolved(opcode)
    }

    #[inline(always)]
    #[allow(clippy::inline_always)] // Keep the decoded operands in the DSP dispatch loop.
    fn read_operand(
        &mut self,
        source: Operand,
        fetched: u16,
        blind: bool,
        at: Time,
        grant: &mut impl Bus,
    ) -> Result<u16, Request> {
        Ok(match source {
            Operand::Reg(reg) => self.read_reg(reg, blind, at, grant)?,
            Operand::Pointer(index) => self.pointer(usize::from(index)),
            Operand::Indirect(pointer) => {
                let index = self.indirect(pointer, false);
                self.data_word(index, grant)
            }
            Operand::Ram(index) => self.data_word(usize::from(index), grant),
            Operand::Extension | Operand::Program(_) | Operand::AtAh => fetched,
            Operand::Imm(value) => u16::from(value),
        })
    }

    #[inline(always)]
    #[allow(clippy::inline_always)] // Keep internal register transfers in the dispatch loop.
    fn read_reg(
        &mut self,
        reg: u8,
        blind: bool,
        at: Time,
        grant: &mut impl Bus,
    ) -> Result<u16, Request> {
        Ok(match reg {
            1 => self.s.x,
            2 => self.s.y,
            3 => high(self.s.a),
            4 => (self.s.st & !IE) | (u16::from(self.s.inputs) << 10),
            5 => self.pop(),
            6 => self.s.pc,
            7 => high(self.product()),
            8..=15 => return self.ext_read(usize::from(reg - 8), blind, at, grant),
            _ => 0xffff,
        })
    }

    #[inline(always)]
    #[allow(clippy::inline_always)] // Keep internal register transfers in the dispatch loop.
    fn write_reg(
        &mut self,
        reg: u8,
        blind: bool,
        value: u16,
        at: Time,
        grant: &mut impl Bus,
    ) -> Result<(), Request> {
        match reg {
            1 => self.s.x = value,
            2 => self.s.y = value,
            3 => self.s.a = wide(value) | u32::from(low(self.s.a)),
            4 => self.s.st = value & !0x0c00,
            5 => self.push(value),
            6 => self.s.pc = value,
            8..=15 => self.ext_write(usize::from(reg - 8), blind, value, at, grant)?,
            _ => {}
        }
        Ok(())
    }

    fn push(&mut self, value: u16) {
        let index = self.s.depth % 6;
        self.s.stack[usize::from(index)] = value;
        self.s.depth = index + 1;
    }

    fn pop(&mut self) -> u16 {
        let index = (self.s.depth % 6 + 5) % 6;
        self.s.depth = index;
        self.s.stack[usize::from(index)]
    }

    pub(crate) fn product(&self) -> u32 {
        let widen = |v: u16| i32::from(i16::from_ne_bytes(v.to_ne_bytes()));
        let product = bits(widen(self.s.x) * widen(self.s.y));
        if self.s.st & 0x0200 == 0 {
            product << 1
        } else {
            product
        }
    }

    fn internal(index: usize, access: Access, data: u16) -> Word {
        let address = u32::try_from(index).expect("nine-bit RAM index");
        Word {
            address,
            access,
            data,
            store: Some(if index < 256 { svp::RAM0 } else { svp::RAM1 }),
            offset: (address & 255) * 2,
        }
    }

    fn data_word(&self, index: usize, grant: &mut impl Bus) -> u16 {
        let value = word(self.data.bytes(), index);
        grant.word(Self::internal(index, Access::Read, value));
        value
    }

    fn put_data(&mut self, index: usize, value: u16, grant: &mut impl Bus) {
        grant.word(Self::internal(index, Access::Write, value));
        let _ = self.data.set16w(index, value);
    }

    fn pointer(&self, index: usize) -> u16 {
        if index & 3 == 3 && !self.config.direct_short_storage {
            0
        } else {
            u16::from(self.s.pointers[index])
        }
    }

    fn put_pointer(&mut self, index: usize, value: u16) {
        if index & 3 != 3 || self.config.direct_short_storage {
            self.s.pointers[index] = byte(value);
        }
    }

    /// First indirection (crate header, note 1). Modifier `mm` decoding
    /// (r0–r2/r4–r6 at RB any; r3/r7 short form at RB=0):
    ///
    /// ```text
    /// mm  Ordinary pointers           r3/r7 (RB=0)
    /// 0   Use offset unchanged        Bank offset 0
    /// 1   Use, then +1 mod 256 (+!)   Bank offset 1
    /// 2   Use, then -1 RPL wrap (-)   Bank offset 2
    /// 3   Use, then +1 RPL wrap (+)   Bank offset 3
    /// ```
    ///
    /// `mm` is normative, not the mnemonic (N's `+!` is T's `++`, N's `+`
    /// is T's modulo `+!`). With RPL≠0 only the low RPL bits change on the
    /// updating forms; stores use plain wrap when `Config::store_rpl` is
    /// off (`unknown` on silicon). At RB≠0 short addressing is unresolved
    /// unless `Config::ignore_rb` (U-0190): `opcode` rejects those forms
    /// as unresolved. `((ri))` double indirection: see `Phase::Speculate`
    /// in `clock_edge` — the RAM cell selects a program word, the cell
    /// itself increments modulo 65,536; nonzero ordinary modifiers are
    /// unresolved (`valid_double`: short pointers or modifier 0 only).
    fn indirect(&mut self, encoded: u8, store: bool) -> usize {
        let pointer = usize::from((encoded & 3) | ((encoded & 16) >> 2));
        let modifier = (encoded >> 2) & 3;
        let bank = (pointer & 4) * 64;
        if pointer & 3 == 3 {
            return bank + usize::from(modifier);
        }
        let offset = self.s.pointers[pointer];
        let rpl = self.s.st & 7;
        let mask = if rpl == 0 || modifier == 1 || (store && !self.config.store_rpl) {
            0xff
        } else {
            (1 << rpl) - 1
        };
        let advanced = match modifier {
            0 => offset,
            2 => offset.wrapping_sub(1),
            _ => offset.wrapping_add(1),
        };
        self.s.pointers[pointer] = (offset & !mask) | (advanced & mask);
        bank + usize::from(offset)
    }

    /// Condition for CALL/BRA/MOD: bit 8 is the expected value F, bits 7:4
    /// the selector (`hw-measured` tested conditions). Selectors:
    ///
    /// ```text
    /// Sel  Meaning
    /// 0    Always for F=0; F=1 unresolved (HF tentatively always, A never,
    ///      F model always; Config::condition_zero, U-0191)
    /// 1    Reserved, no taken action in test
    /// 2,3  USR0/USR1 (ST bits 10/11, the input pins) equals F — A instead
    ///      tests ST bits 5/6 under those names; do not carry over A's naming
    /// 4-7  L, Z, OV, N equals F
    /// 8-A  MAME-disassembler DIOF/GPI2/GPI3 names; any action unknown
    /// B-F  No verified meaning
    /// ```
    ///
    /// MOD ops when the condition passes (2/3/6/7 update N/Z from A,
    /// `consensus` wrapping result): 0/1 ROR/ROL in the MAME disassembler
    /// (carry/count/effect `unknown`), 2 arithmetic-right-shift A by one
    /// (sign copied to bit 31), 3 left-shift A by one (0 into bit 0),
    /// 4/5 INC/DEC in the disassembler (scale/flags `unknown`), 6 NEG
    /// (`$80000000` maps to itself under wrap), 7 ABS of signed A (same
    /// minimum-integer case). Unimplemented MOD variants decode
    /// `Unresolved` (U-0190). `MOD F` (high byte `94`): low nibble 2/3
    /// clears/sets L, 4/5 IE, 8/9 OP, E/F all three; 0,1,6,7,A–D have no
    /// established meaning (`hw-measured` tested actions).
    fn condition(&self, opcode: u16) -> Option<bool> {
        let [hi, lo] = opcode.to_be_bytes();
        let expected = hi & 1 != 0;
        let selected = match lo >> 4 {
            0 => {
                return if expected {
                    match self.config.condition_zero {
                        ConditionZero::Never => Some(false),
                        ConditionZero::Always => Some(true),
                        ConditionZero::Unresolved => None,
                    }
                } else {
                    Some(true)
                };
            }
            1 => return Some(false),
            2 => self.s.inputs & 1 != 0,
            3 => self.s.inputs & 2 != 0,
            4 => self.s.st & L != 0,
            5 => self.s.st & Z != 0,
            6 => self.s.st & OV != 0,
            7 => self.s.st & N != 0,
            _ => return None,
        };
        Some(selected == expected)
    }

    fn nz(&mut self, result: u32) {
        self.s.st = (self.s.st & !(N | Z)) | (high(result) & N) | if result == 0 { Z } else { 0 };
    }

    fn alu(&mut self, alu: Alu, rhs: u32) {
        let a = self.s.a;
        let result = match alu {
            Alu::Add => {
                let (result, carry) = a.overflowing_add(rhs);
                let (_, overflow) = signed(a).overflowing_add(signed(rhs));
                self.arithmetic_flags(carry, overflow);
                self.protect(a, result, overflow)
            }
            Alu::Sub | Alu::Cmp => {
                let (result, borrow) = a.overflowing_sub(rhs);
                let (_, overflow) = signed(a).overflowing_sub(signed(rhs));
                self.arithmetic_flags(borrow, overflow);
                match alu {
                    Alu::Sub => self.protect(a, result, overflow),
                    Alu::Cmp | Alu::Add | Alu::And | Alu::Or | Alu::Xor => result,
                }
            }
            Alu::And => a & rhs,
            Alu::Or => a | rhs,
            Alu::Xor => a ^ rhs,
        };
        self.nz(result);
        match alu {
            Alu::Cmp => {}
            Alu::Sub | Alu::Add | Alu::And | Alu::Or | Alu::Xor => self.s.a = result,
        }
    }

    fn protect(&self, original: u32, result: u32, overflow: bool) -> u32 {
        if !overflow || self.s.st & OP == 0 {
            result
        } else if self.config.suppress_overflow {
            original
        } else if signed(original) < 0 {
            0x8000_0000
        } else {
            0x7fff_ffff
        }
    }

    fn arithmetic_flags(&mut self, carry: bool, overflow: bool) {
        self.s.st &= !(L | OV);
        if carry {
            self.s.st |= L;
        }
        if overflow {
            self.s.st |= OV;
        }
    }

    fn modify(&mut self, modify: Modify) {
        self.s.a = match modify {
            Modify::Asr => bits(signed(self.s.a) >> 1),
            Modify::Shl => self.s.a << 1,
            Modify::Neg => self.s.a.wrapping_neg(),
            Modify::Abs => signed(self.s.a).unsigned_abs(),
        };
        self.nz(self.s.a);
    }

    /// MAC order (MPYA/MPYS/MLD): combine the incoming accumulator with
    /// the product of the **previous** X/Y first (MLD clears A and sets Z,
    /// clears N; all three then clear L/OV in this model — A clears L/OV
    /// only for MLD, F clears them for all MAC forms, silicon flag
    /// coverage open, U-0191). Then load X from the selected RAM0 word
    /// and Y from RAM1, applying both pointer modifiers once; the next
    /// instruction sees the new product. Pipelined multiply is `official`
    /// \[1\]; ordering and N/Z behaviour are `consensus`.
    #[inline(always)]
    #[allow(clippy::inline_always)] // Keep the decoded operands in the DSP dispatch loop.
    fn mac(&mut self, mac: Mac, opcode: u16, grant: &mut impl Bus) {
        let old = self.product();
        self.s.a = match mac {
            Mac::Add => self.s.a.wrapping_add(old),
            Mac::Sub => self.s.a.wrapping_sub(old),
            Mac::Clear => 0,
        };
        self.s.st &= !(L | OV);
        self.nz(self.s.a);
        let [_, lo] = opcode.to_be_bytes();
        let x = self.indirect(lo & 15, false);
        let y = self.indirect((lo >> 4) | 16, false);
        self.s.x = self.data_word(x, grant);
        self.s.y = self.data_word(y, grant);
    }
}

pub(crate) fn valid_pipeline(s: &Scalars, cartridge_boot: bool) -> bool {
    let op = Op::decode(s.pipe.opcode);
    let max = match s.pipe.phase {
        Phase::Reset | Phase::Boundary | Phase::Execute => 1,
        Phase::Opcode => fetch_clocks(s.pc, cartridge_boot),
        Phase::Extension => {
            if !matches!(op.form(), Operand::Extension) {
                return false;
            }
            fetch_clocks(s.pc, cartridge_boot)
        }
        Phase::Speculate => {
            if !matches!(op.form(), Operand::Program(_) | Operand::AtAh) {
                return false;
            }
            fetch_clocks(s.pc, cartridge_boot)
        }
        Phase::ProgramData => {
            if !matches!(op.form(), Operand::Program(_) | Operand::AtAh) {
                return false;
            }
            fetch_clocks(s.pipe.program_address, cartridge_boot)
        }
        Phase::Write => match op {
            Op::Load(_, _) => 1,
            Op::LoadProduct
            | Op::Alu(_, _)
            | Op::Mac(_)
            | Op::Branch { .. }
            | Op::Modify(_)
            | Op::Flags { .. }
            | Op::Unresolved => return false,
        },
        Phase::Delay => match op {
            Op::Load(_, Destination::Reg(6)) => 1,
            Op::Load(_, _)
            | Op::LoadProduct
            | Op::Alu(_, _)
            | Op::Mac(_)
            | Op::Branch { .. }
            | Op::Modify(_)
            | Op::Flags { .. }
            | Op::Unresolved => return false,
        },
    };
    (1..=max).contains(&s.pipe.left)
}
