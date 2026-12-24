// SPDX-License-Identifier: MPL-2.0
//! The Atari 2600 guest-fault detectors: passive checks that tell a developer where a
//! program leans on behaviour real hardware does not promise (ADR-0020, ADR-0013).
//!
//! # What they find
//!
//! | Kind | Rule |
//! |---|---|
//! | `A2600FieldLines` | A field of other than 262 or 312 lines, or a count that changed from the field before (a constant odd count on a 50 Hz console is told apart in the notice, because it loses the colour). |
//! | `A2600VsyncLength` | A VSYNC pulse that did not span three line wraps. |
//! | `A2600UndrivenBits` | Real use of the TIA's undriven bits. See below. |
//! | `A2600UninitialisedRam` | A program read of RIOT or cartridge RAM before the program wrote that byte since power-on. |
//! | `A2600DummyBankSwitch` | A cartridge bank that changed on a dummy cycle or an indexed access. |
//! | `A2600Jam` | A KIL/JAM opcode fetched as an instruction. |
//! | `A2600StackOverflow` | A push or `JSR` that takes the stack pointer from `$80` to `$7F`, unless the program had just set the pointer with `TXS`. |
//! | `A2600TimerWrapRead` | A read of INTIM in the cycle where the counter wraps. |
//! | `A2600HmoveRace` | A write to HMP0, HMP1, HMM0, HMM1 or HMBL within 24 CPU cycles of an HMOVE strobe. |
//!
//! Each rule reports once per capture. The findings go to the frontend as guest
//! diagnostics (`top_host_api::guest`), the mechanism that carries the 32X and Mega
//! Drive notices and their "Copy prompt" button.
//!
//! # Undriven TIA bits
//!
//! A TIA read drives D7 and D6 only. D5 to D0 hold the byte the bus carried before
//! (`top-tia` §9), so every TIA read marks six bits as *tainted*. The detector follows
//! those bits through the registers A, X and Y and the flags, one instruction at a
//! time, and reports a **real use**: the bits decide a branch, feed a flag that a later
//! instruction consumes (the carry of `ADC`, `SBC`, `ROL` and `ROR`, and the flags
//! `PHP` pushes), reach a store or a push, move the stack pointer, or choose an
//! address through an index register. A plain `BIT INPT4` then `BMI` never reports:
//! the branch reads N, which comes from D7, and Z only counts if `A` has a bit that
//! meets a tainted one.
//!
//! The effect of an instruction on the taint is not looked up in a table of masks. Each
//! instruction is evaluated for every value of its tainted input bits, and a result bit
//! or flag is tainted exactly when it differs between those evaluations. The same code
//! therefore treats `AND #$80`, `CMP #$80` or a shift without a rule of its own. In
//! decimal mode an `ADC` or `SBC` with a tainted input taints every result bit and flag.
//! The undocumented opcodes other than `NOP`, `LAX` and `SAX` end the tracking instead of
//! guessing (the taint is dropped, so these cases can miss a use and never invent one).
//!
//! # Where the facts come from
//!
//! Everything arrives through the one [`super::a2600::A2600SharedObserver`]: the
//! instruction start and its registers, each bus cycle with its role and storage, the
//! power input, and the board's notes that a read of INTIM fell in the wrap cycle or
//! that a cycle changed the mapped banks (the chips know it, the bus cannot show it). The detectors keep their own line counter,
//! the way the event viewer does, and a TIA write takes effect on the colour clock after
//! its bus cycle. With the detectors off the observer holds nothing here, the board
//! reports none of the extra facts and an unarmed run is untouched.
//!
//! # Passes
//!
//! A pass that the scheduler withdraws and replays leaves nothing behind: the whole
//! state is one `Copy` value that a mark restores, with a journal for the RAM cells the
//! pass initialised and a list of the findings it staged. A kept pass hands its findings
//! to [`Faults`], the session's side, which keeps them for the host.
//!
//! # Known limits
//!
//! - The taint does not follow memory: a tainted register pushed and pulled back
//!   (`PHA`, `PLA`) counts as a store at the push and is clean after the pull.
//! - The RAM rule needs the whole life of the RAM: it is armed only for a capture that
//!   starts at power-on or sees a power cycle. A load, a rewind or a debugger edit
//!   disarms it until the next power cycle.
//! - The bank rule looks at cycles in the hotspot window (`$xFC0` and up) that the
//!   board says changed the mapped banks. A mapper that switches on an access
//!   outside that window (TIA or RIOT space, or the stack) is not reported by it.
//! - HMCLR is not flagged: kernels write it right after HMOVE as a matter of course.

use alloc::{boxed::Box, vec, vec::Vec};
use top_core::{
    CycleBacking, CycleFact, CycleKind, CycleRole,
    a2600::{BACKING_CART_RAM, BACKING_RIOT_RAM, CPU_TICKS, LINE_TICKS},
    av::{FieldInfo, FieldRate},
};
use top_host_api::{
    A2600FaultsView, DebugError,
    guest::{
        GuestAccess, GuestCause, GuestCpu, GuestDetail, GuestDiagnostic,
        GuestDiagnosticKind as Kind,
    },
};
use top_probe::mos6502::{self, Flow, Mode};

use super::a2600::A2600SharedObserver;

/// The bits a TIA read leaves undriven.
const UNDRIVEN: u8 = 0x3f;
/// Atari's advice: wait this many CPU cycles after HMOVE before changing a motion value.
const HMOVE_WINDOW: u64 = 24 * CPU_TICKS;
/// The lines a field may have.
const LINES_60: u16 = 262;
const LINES_50: u16 = 312;
/// Most tainted bits one evaluation enumerates. A TIA read taints six, and a flag or
/// a carry adds one more.
const MAX_VARIABLE_BITS: u32 = 12;
/// The lowest cartridge address, in its 4 KiB window, that carries a bank-switch hotspot
/// of the common schemes. A change on a dummy cycle elsewhere is the cartridge's own
/// doing, such as the return that an FE board switches on.
const HOTSPOTS: u32 = 0xfc0;
/// Offset of cartridge RAM cells after the 128 RIOT cells.
const CART_CELLS: u32 = 128;

const FLAG_C: u8 = 0x01;
const FLAG_Z: u8 = 0x02;
const FLAG_V: u8 = 0x40;
const FLAG_N: u8 = 0x80;
const FLAG_D: u8 = 0x08;
/// The flags the tracker follows.
const FLAGS: u8 = FLAG_N | FLAG_V | FLAG_Z | FLAG_C;

/// One result of [`eval`]: the value in the low byte and the flags above it.
const OUT_N: u16 = 0x100;
const OUT_V: u16 = 0x200;
const OUT_Z: u16 = 0x400;
const OUT_C: u16 = 0x800;
const OUT_ALL: u16 = 0x0fff;

const fn bit(kind: Kind) -> u32 {
    1 << kind as u8
}

fn byte(value: u32) -> u8 {
    u8::try_from(value & 0xff).expect("masked")
}

/// The 6502 operations the taint evaluator knows, as functions of their inputs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Alu {
    Ora,
    And,
    Eor,
    Adc,
    Sbc,
    Cmp,
    Bit,
    Asl,
    Lsr,
    Rol,
    Ror,
    Inc,
    Dec,
    Load,
}

impl Alu {
    /// The flags the operation writes, in the register's own bits.
    const fn writes(self) -> u8 {
        match self {
            Self::Ora | Self::And | Self::Eor | Self::Inc | Self::Dec | Self::Load => {
                FLAG_N | FLAG_Z
            }
            Self::Adc | Self::Sbc => FLAGS,
            Self::Cmp | Self::Asl | Self::Lsr | Self::Rol | Self::Ror => FLAG_N | FLAG_Z | FLAG_C,
            Self::Bit => FLAG_N | FLAG_V | FLAG_Z,
        }
    }
}

/// One operation on `lhs` and `rhs` with the carry in. The low byte of the result is
/// the new value (`lhs` unchanged for `Cmp` and `Bit`), the bits above are the flags.
fn eval(op: Alu, lhs: u8, rhs: u8, carry: bool) -> u16 {
    let nz = |value: u8| {
        (if value & 0x80 != 0 { OUT_N } else { 0 })
            | (if value == 0 { OUT_Z } else { 0 })
            | u16::from(value)
    };
    let add = |a: u8, b: u8| {
        let sum = u16::from(a) + u16::from(b) + u16::from(carry);
        let result = byte(u32::from(sum));
        let overflow = (!(a ^ b) & (a ^ result) & 0x80) != 0;
        nz(result) | (if sum > 0xff { OUT_C } else { 0 }) | (if overflow { OUT_V } else { 0 })
    };
    match op {
        Alu::Ora => nz(lhs | rhs),
        Alu::And => nz(lhs & rhs),
        Alu::Eor => nz(lhs ^ rhs),
        Alu::Adc => add(lhs, rhs),
        Alu::Sbc => add(lhs, !rhs),
        Alu::Cmp => {
            (if lhs >= rhs { OUT_C } else { 0 })
                | (nz(lhs.wrapping_sub(rhs)) & (OUT_N | OUT_Z))
                | u16::from(lhs)
        }
        Alu::Bit => {
            (if rhs & 0x80 != 0 { OUT_N } else { 0 })
                | (if rhs & 0x40 != 0 { OUT_V } else { 0 })
                | (if lhs & rhs == 0 { OUT_Z } else { 0 })
                | u16::from(lhs)
        }
        Alu::Asl => nz(lhs << 1) | (if lhs & 0x80 != 0 { OUT_C } else { 0 }),
        Alu::Lsr => nz(lhs >> 1) | (if lhs & 1 != 0 { OUT_C } else { 0 }),
        Alu::Rol => nz((lhs << 1) | u8::from(carry)) | (if lhs & 0x80 != 0 { OUT_C } else { 0 }),
        Alu::Ror => {
            nz((lhs >> 1) | (u8::from(carry) << 7)) | (if lhs & 1 != 0 { OUT_C } else { 0 })
        }
        Alu::Inc => nz(lhs.wrapping_add(1)),
        Alu::Dec => nz(lhs.wrapping_sub(1)),
        Alu::Load => nz(lhs),
    }
}

/// Run `f` for every subset of the bits of `mask`.
fn subsets(mask: u8, mut f: impl FnMut(u8)) {
    let mut subset = mask;
    loop {
        f(subset);
        if subset == 0 {
            return;
        }
        subset = (subset - 1) & mask;
    }
}

/// A value and the bits of it that are undriven.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Tainted {
    value: u8,
    taint: u8,
}

impl Tainted {
    const fn clean(value: u8) -> Self {
        Self { value, taint: 0 }
    }
}

/// The result bits and flags that are not the same for every value of the tainted
/// inputs. A bit that is the same for all of them does not depend on an undriven bit.
fn varying(op: Alu, lhs: Tainted, rhs: Tainted, carry: (bool, bool)) -> u16 {
    let variable = lhs.taint.count_ones() + rhs.taint.count_ones() + u32::from(carry.1);
    if variable == 0 {
        return 0;
    }
    if variable > MAX_VARIABLE_BITS {
        return OUT_ALL;
    }
    let base = eval(op, lhs.value, rhs.value, carry.0);
    let mut changes = 0;
    let both = [false, true];
    let single = [carry.0];
    let carries: &[bool] = if carry.1 { &both } else { &single };
    subsets(lhs.taint, |l| {
        subsets(rhs.taint, |r| {
            for &c in carries {
                let l = (lhs.value & !lhs.taint) | l;
                let r = (rhs.value & !rhs.taint) | r;
                changes |= eval(op, l, r, c) ^ base;
            }
        });
    });
    changes
}

/// A flag set of the processor status from the evaluator's flag bits.
const fn flags_of(out: u16) -> u8 {
    (if out & OUT_N != 0 { FLAG_N } else { 0 })
        | (if out & OUT_V != 0 { FLAG_V } else { 0 })
        | (if out & OUT_Z != 0 { FLAG_Z } else { 0 })
        | (if out & OUT_C != 0 { FLAG_C } else { 0 })
}

/// The TIA read that produced the bits being followed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Source {
    pc: u32,
    address: u32,
    value: u8,
    at: u64,
}

/// Which bits of the registers and flags depend on an undriven bit.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Taint {
    a: u8,
    x: u8,
    y: u8,
    /// In the status register's own bits.
    flags: u8,
    source: Option<Source>,
}

/// How the program used the undriven bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Use {
    Branch,
    Flag,
    Store,
    Index,
}

/// The registers an instruction sees when it starts: `[a, x, y, p]`.
type Regs = [u8; 4];

impl Taint {
    fn apply(&mut self, op: Alu, out: u16) {
        let mask = op.writes();
        self.flags = (self.flags & !mask) | (flags_of(out) & mask);
    }

    /// Follow one instruction and say whether it made real use of the bits.
    #[allow(clippy::too_many_lines)] // One match over the mnemonics keeps the rules in one place.
    fn step(&mut self, name: &str, mode: Mode, regs: Regs, mem: Tainted) -> Option<Use> {
        let [a, x, y, p] = regs;
        let carry = (p & FLAG_C != 0, self.flags & FLAG_C != 0);
        let decimal = p & FLAG_D != 0;
        let none = Tainted::clean(0);
        let acc = Tainted {
            value: a,
            taint: self.a,
        };
        let by_x = matches!(
            mode,
            Mode::ZeroPageX | Mode::AbsoluteX | Mode::IndexedIndirect
        ) && self.x != 0;
        let by_y = matches!(
            mode,
            Mode::ZeroPageY | Mode::AbsoluteY | Mode::IndirectIndexed
        ) && self.y != 0;
        if by_x || by_y {
            return Some(Use::Index);
        }
        match name {
            "LDA" | "LDX" | "LDY" | "LAX" => {
                let out = varying(Alu::Load, mem, none, (false, false));
                let taint = byte(u32::from(out));
                if name != "LDX" && name != "LDY" {
                    self.a = taint;
                }
                if name == "LDX" || name == "LAX" {
                    self.x = taint;
                }
                if name == "LDY" {
                    self.y = taint;
                }
                self.apply(Alu::Load, out);
            }
            "ORA" | "AND" | "EOR" | "ADC" | "SBC" => {
                let op = match name {
                    "ORA" => Alu::Ora,
                    "AND" => Alu::And,
                    "EOR" => Alu::Eor,
                    "ADC" => Alu::Adc,
                    _ => Alu::Sbc,
                };
                let mut out = varying(op, acc, mem, carry);
                if decimal && matches!(op, Alu::Adc | Alu::Sbc) && out != 0 {
                    out = OUT_ALL;
                }
                self.a = byte(u32::from(out));
                self.apply(op, out);
                if matches!(op, Alu::Adc | Alu::Sbc) && carry.1 {
                    return Some(Use::Flag);
                }
            }
            "CMP" | "CPX" | "CPY" => {
                let register = match name {
                    "CMP" => acc,
                    "CPX" => Tainted {
                        value: x,
                        taint: self.x,
                    },
                    _ => Tainted {
                        value: y,
                        taint: self.y,
                    },
                };
                let out = varying(Alu::Cmp, register, mem, (false, false));
                self.apply(Alu::Cmp, out);
            }
            "BIT" => {
                let out = varying(Alu::Bit, acc, mem, (false, false));
                self.apply(Alu::Bit, out);
            }
            "ASL" | "LSR" | "ROL" | "ROR" => {
                let op = match name {
                    "ASL" => Alu::Asl,
                    "LSR" => Alu::Lsr,
                    "ROL" => Alu::Rol,
                    _ => Alu::Ror,
                };
                let operand = if mode == Mode::Accumulator { acc } else { mem };
                let out = varying(op, operand, none, carry);
                self.apply(op, out);
                let stored = byte(u32::from(out));
                if mode == Mode::Accumulator {
                    self.a = stored;
                } else if stored != 0 {
                    return Some(Use::Store);
                }
                if matches!(op, Alu::Rol | Alu::Ror) && carry.1 {
                    return Some(Use::Flag);
                }
            }
            "INC" | "DEC" => {
                let op = if name == "INC" { Alu::Inc } else { Alu::Dec };
                let out = varying(op, mem, none, (false, false));
                self.apply(op, out);
                if byte(u32::from(out)) != 0 {
                    return Some(Use::Store);
                }
            }
            "INX" | "DEX" | "INY" | "DEY" => {
                let op = if name.starts_with("IN") {
                    Alu::Inc
                } else {
                    Alu::Dec
                };
                let register = if name.ends_with('X') {
                    Tainted {
                        value: x,
                        taint: self.x,
                    }
                } else {
                    Tainted {
                        value: y,
                        taint: self.y,
                    }
                };
                let out = varying(op, register, none, (false, false));
                if name.ends_with('X') {
                    self.x = byte(u32::from(out));
                } else {
                    self.y = byte(u32::from(out));
                }
                self.apply(op, out);
            }
            "TAX" | "TAY" | "TXA" | "TYA" => {
                let (value, taint) = match name {
                    "TAX" | "TAY" => (a, self.a),
                    "TXA" => (x, self.x),
                    _ => (y, self.y),
                };
                let out = varying(Alu::Load, Tainted { value, taint }, none, (false, false));
                match name {
                    "TAX" => self.x = taint,
                    "TAY" => self.y = taint,
                    _ => self.a = taint,
                }
                self.apply(Alu::Load, out);
            }
            "TSX" => {
                self.x = 0;
                self.flags &= !(FLAG_N | FLAG_Z);
            }
            // A store, a push or a move into the stack pointer of a tainted register.
            "STA" | "PHA" if self.a != 0 => return Some(Use::Store),
            "STX" | "TXS" if self.x != 0 => return Some(Use::Store),
            "STY" if self.y != 0 => return Some(Use::Store),
            "SAX" => {
                let index = Tainted {
                    value: x,
                    taint: self.x,
                };
                if byte(u32::from(varying(Alu::And, acc, index, (false, false)))) != 0 {
                    return Some(Use::Store);
                }
            }
            "PHP" if self.flags != 0 => return Some(Use::Store),
            "PLA" => {
                self.a = 0;
                self.flags &= !(FLAG_N | FLAG_Z);
            }
            "PLP" | "RTI" => self.flags = 0,
            "CLC" | "SEC" => self.flags &= !FLAG_C,
            "CLV" => self.flags &= !FLAG_V,
            "BPL" | "BMI" | "BVC" | "BVS" | "BCC" | "BCS" | "BNE" | "BEQ" => {
                let tested = match name {
                    "BPL" | "BMI" => FLAG_N,
                    "BVC" | "BVS" => FLAG_V,
                    "BCC" | "BCS" => FLAG_C,
                    _ => FLAG_Z,
                };
                if self.flags & tested != 0 {
                    return Some(Use::Branch);
                }
            }
            "SLO" | "RLA" | "SRE" | "RRA" | "DCP" | "ISC" | "ANC" | "ALR" | "ARR" | "ANE"
            | "LXA" | "AXS" | "SHA" | "SHX" | "SHY" | "TAS" | "LAS" => {
                *self = Self::default();
            }
            _ => {}
        }
        None
    }
}

/// The instruction in flight.
#[derive(Clone, Copy, Debug)]
struct Insn {
    pc: u32,
    at: u64,
    regs: Option<Regs>,
    opcode: Option<u8>,
    /// The first operand byte, which is the value of an immediate operand.
    operand: Option<u8>,
    /// The last byte the program read, with the bits a TIA read left undriven.
    mem: Option<Tainted>,
    /// Whether `TXS` set the stack pointer and no stack operation moved it since.
    sp_explicit: bool,
}

/// The rise of a VSYNC pulse.
#[derive(Clone, Copy, Debug)]
struct Rise {
    wraps: u64,
    pc: u32,
    at: u64,
}

/// The HMOVE strobe a motion write may follow too closely.
#[derive(Clone, Copy, Debug)]
struct Strobe {
    pc: u32,
    at: u64,
}

/// Everything the observer keeps between events that a withdrawn pass must restore.
#[derive(Clone, Copy, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // Independent latches of one observer.
struct State {
    fired: u32,
    /// The beam and RAM facts below are in step with the machine.
    seeded: bool,
    ram_valid: bool,
    /// The tick at which the line in flight ends, and the lines that ended so far.
    end: u64,
    wraps: u64,
    vsync: bool,
    rise: Option<Rise>,
    insn: Option<Insn>,
    regs: Option<Regs>,
    note: Option<(CycleRole, Option<CycleBacking>)>,
    wrap_now: bool,
    switch_now: bool,
    sp_explicit: bool,
    taint: Taint,
    hmove: Option<Strobe>,
}

/// What a withdrawn pass restores.
#[derive(Clone, Copy)]
pub(crate) struct Mark {
    state: State,
    staged: usize,
    journal: usize,
}

/// The RAM bytes the program has written since power-on.
#[derive(Default)]
struct Cells {
    riot: u128,
    cart: Vec<u64>,
    cart_len: u32,
}

impl Cells {
    fn slot(&self, id: u32) -> Option<(&u64, u64)> {
        let index = id.checked_sub(CART_CELLS)?;
        Some((
            self.cart.get(usize::try_from(index / 64).ok()?)?,
            1 << (index % 64),
        ))
    }

    fn test(&self, id: u32) -> bool {
        if id < CART_CELLS {
            self.riot & (1 << id) != 0
        } else {
            self.slot(id).is_none_or(|(word, mask)| word & mask != 0)
        }
    }

    /// Set a cell and say whether it was clear. A cell the cartridge does not have is
    /// reported as set, so it is never journalled.
    fn set(&mut self, id: u32) -> bool {
        if id < CART_CELLS {
            let fresh = self.riot & (1 << id) == 0;
            self.riot |= 1 << id;
            return fresh;
        }
        let index = id - CART_CELLS;
        match self
            .cart
            .get_mut(usize::try_from(index / 64).unwrap_or(usize::MAX))
        {
            Some(word) if index < self.cart_len => {
                let mask = 1 << (index % 64);
                let fresh = *word & mask == 0;
                *word |= mask;
                fresh
            }
            _ => false,
        }
    }

    fn clear(&mut self, id: u32) {
        if id < CART_CELLS {
            self.riot &= !(1 << id);
        } else {
            let index = id - CART_CELLS;
            if let Some(word) = self
                .cart
                .get_mut(usize::try_from(index / 64).unwrap_or(usize::MAX))
            {
                *word &= !(1 << (index % 64));
            }
        }
    }

    fn reset(&mut self) {
        self.riot = 0;
        self.cart.fill(0);
    }
}

/// The detectors, as the observer holds them.
pub(crate) struct Watch {
    state: State,
    staged: Vec<GuestDiagnostic>,
    cells: Cells,
    /// The cells that this run turned on, so that a withdrawn pass turns them off.
    journal: Vec<u32>,
    /// Where the run in flight started.
    run: Option<Mark>,
}

impl Watch {
    /// Detectors for a machine with `cart_ram_len` bytes of cartridge RAM.
    /// `ram_valid` says that the machine is at power-on, so the RAM rule can start.
    pub(crate) fn new(ram_valid: bool, cart_ram_len: usize) -> Self {
        Self {
            state: State {
                ram_valid,
                ..State::default()
            },
            staged: Vec::new(),
            cells: Cells {
                riot: 0,
                cart: vec![0; cart_ram_len.div_ceil(64)],
                cart_len: u32::try_from(cart_ram_len).unwrap_or(u32::MAX),
            },
            journal: Vec::new(),
            run: None,
        }
    }

    pub(crate) const fn seeded(&self) -> bool {
        self.state.seeded
    }

    pub(crate) const fn ram_armed(&self) -> bool {
        self.state.ram_valid
    }

    /// Start the beam counter from the machine: the tick at which the line in flight ends
    /// and whether VSYNC is on.
    pub(crate) fn seed(&mut self, end: u64, vsync: bool) {
        self.state.seeded = true;
        self.state.end = end;
        self.state.vsync = vsync;
        self.state.rise = None;
    }

    /// Forget the instruction in flight and what depends on the history of this run: a
    /// stretch the detectors did not see.
    pub(crate) fn forget(&mut self) {
        let State {
            fired,
            seeded,
            ram_valid,
            end,
            wraps,
            ..
        } = self.state;
        self.state = State {
            fired,
            seeded,
            ram_valid,
            end,
            wraps,
            ..State::default()
        };
    }

    /// RAM was changed behind the program's back, or replaced: its history is lost.
    pub(crate) fn invalidate_ram(&mut self) {
        self.state.ram_valid = false;
        self.cells.reset();
    }

    /// Let each rule report again.
    pub(crate) fn rearm(&mut self) {
        self.state.fired = 0;
    }

    pub(crate) fn registers(&mut self, registers: [u16; 6]) {
        let [_, a, x, y, _, p] = registers.map(|r| byte(u32::from(r)));
        self.state.regs = Some([a, x, y, p]);
    }

    pub(crate) fn note(&mut self, role: CycleRole, backing: Option<CycleBacking>) {
        self.state.note = Some((role, backing));
    }

    pub(crate) fn fact(&mut self, fact: CycleFact) {
        match fact {
            CycleFact::TimerWrap => self.state.wrap_now = true,
            CycleFact::BankSwitch => self.state.switch_now = true,
        }
    }

    /// The machine powers on again: nothing the program did before it counts.
    pub(crate) fn power_cycled(&mut self) {
        self.cells.reset();
        self.journal.clear();
        let State {
            fired,
            seeded,
            end,
            wraps,
            vsync,
            ..
        } = self.state;
        self.state = State {
            fired,
            seeded,
            ram_valid: true,
            end,
            wraps,
            vsync,
            ..State::default()
        };
        // A power cycle inside a run is not undone by a withdrawn pass: the pass that
        // follows it replays the input.
        self.run = None;
    }

    pub(crate) fn mark(&self) -> Mark {
        Mark {
            state: self.state,
            staged: self.staged.len(),
            journal: self.journal.len(),
        }
    }

    pub(crate) fn rewind(&mut self, mark: &Mark) {
        self.state = mark.state;
        self.staged.truncate(mark.staged);
        while self.journal.len() > mark.journal {
            if let Some(id) = self.journal.pop() {
                self.cells.clear(id);
            }
        }
    }

    /// A run starts.
    pub(crate) fn begin_run(&mut self) {
        self.run = Some(self.mark());
    }

    /// The run ended at `cut` and the machine kept it: close the lines up to there and
    /// hand over what it found.
    pub(crate) fn commit(&mut self, cut: u64) -> Vec<GuestDiagnostic> {
        self.advance(cut);
        self.run = None;
        self.journal.clear();
        core::mem::take(&mut self.staged)
    }

    /// The machine discarded the run: forget what it did.
    pub(crate) fn abort(&mut self) {
        if let Some(mark) = self.run.take() {
            self.rewind(&mark);
        }
    }

    /// The line counter, to `tick`. A line ends when a colour clock reaches its end.
    fn advance(&mut self, tick: u64) {
        let s = &mut self.state;
        if tick >= s.end {
            let lines = (tick - s.end) / LINE_TICKS + 1;
            s.wraps += lines;
            s.end += lines * LINE_TICKS;
        }
    }

    fn pc(&self) -> u32 {
        self.state.insn.map_or(0, |insn| insn.pc)
    }

    #[allow(clippy::too_many_arguments)] // The fields of one diagnostic.
    fn report(
        &mut self,
        kind: Kind,
        access: GuestAccess,
        address: u32,
        at: u64,
        cause: Option<GuestCause>,
        detail: GuestDetail,
    ) {
        if self.state.fired & bit(kind) != 0 {
            return;
        }
        self.state.fired |= bit(kind);
        self.staged.push(GuestDiagnostic {
            kind,
            cpu: GuestCpu::M6507,
            access,
            address,
            at,
            cause,
            detail,
        });
    }

    /// An instruction starts: the one before it has all its cycles.
    pub(crate) fn insn(&mut self, pc: u32, at: u64) {
        self.finish();
        self.state.insn = Some(Insn {
            pc,
            at,
            regs: self.state.regs.take(),
            opcode: None,
            operand: None,
            mem: None,
            sp_explicit: false,
        });
    }

    /// Follow the instruction that just ran through the undriven-bit tracker.
    fn finish(&mut self) {
        let Some(insn) = self.state.insn.take() else {
            return;
        };
        let (Some(opcode), Some(regs)) = (insn.opcode, insn.regs) else {
            return;
        };
        let taint = &self.state.taint;
        let live = taint.a | taint.x | taint.y | taint.flags != 0;
        if !live && insn.mem.is_none_or(|mem| mem.taint == 0) {
            // Nothing is tainted, and nothing this instruction read can start it.
            return;
        }
        let (name, mode) = mos6502::opcode(opcode);
        let mem = if mode == Mode::Immediate {
            Tainted::clean(insn.operand.unwrap_or(0))
        } else {
            insn.mem.unwrap_or(Tainted::clean(0))
        };
        let source = self.state.taint.source;
        if self.state.taint.step(name, mode, regs, mem).is_none() {
            return;
        }
        let cause = source.map(|source| GuestCause {
            pc: Some(source.pc),
            address: source.address,
            value: u32::from(source.value),
            at: source.at,
        });
        self.report(
            Kind::A2600UndrivenBits,
            GuestAccess::Fetch,
            insn.pc,
            insn.at,
            cause,
            GuestDetail::None,
        );
    }

    /// A bus cycle completed. `addr` is the 16-bit address the CPU issued.
    pub(crate) fn after(&mut self, addr: u32, data: u32, kind: CycleKind, at: u64) {
        let (role, backing) = self.state.note.take().unwrap_or((CycleRole::Dummy, None));
        let wrap = core::mem::take(&mut self.state.wrap_now);
        let switched = core::mem::take(&mut self.state.switch_now);
        let value = byte(data);
        let bus = addr & 0x1fff;
        self.advance(at);
        match (kind, role) {
            (CycleKind::Fetch, CycleRole::Opcode) => self.opcode(addr, value, at),
            (_, CycleRole::Operand) => {
                if let Some(insn) = &mut self.state.insn {
                    insn.operand.get_or_insert(value);
                }
            }
            _ => {}
        }
        self.stack(addr, kind, role, at);
        if wrap {
            let pc = self.pc();
            self.report(
                Kind::A2600TimerWrapRead,
                GuestAccess::Read,
                pc,
                at,
                None,
                GuestDetail::None,
            );
        }
        if bus & 0x1000 != 0 {
            self.cartridge(bus, kind, role, backing, switched, at);
        } else if bus & 0x80 == 0 {
            self.tia(bus, value, kind, role, at);
        } else if bus & 0x200 == 0 {
            self.ram(bus, kind, role, backing, at);
        }
    }

    fn opcode(&mut self, addr: u32, value: u8, at: u64) {
        let Some(insn) = self
            .state
            .insn
            .as_mut()
            .filter(|insn| insn.opcode.is_none() && insn.pc == addr)
        else {
            return;
        };
        insn.opcode = Some(value);
        insn.sp_explicit = self.state.sp_explicit;
        match value {
            // Push, pull, call, return and break move the stack pointer by themselves.
            0x48 | 0x08 | 0x68 | 0x28 | 0x20 | 0x60 | 0x40 | 0x00 => {
                self.state.sp_explicit = false;
            }
            0x9a => self.state.sp_explicit = true,
            _ => {}
        }
        if mos6502::flow(value) == Flow::Jam {
            self.report(
                Kind::A2600Jam,
                GuestAccess::Fetch,
                addr,
                at,
                Some(GuestCause {
                    pc: Some(addr),
                    address: addr,
                    value: u32::from(value),
                    at,
                }),
                GuestDetail::None,
            );
        }
    }

    /// A push that takes the stack pointer from `$80` down. The write lands at `$0180`.
    fn stack(&mut self, addr: u32, kind: CycleKind, role: CycleRole, at: u64) {
        if kind != CycleKind::Write || role != CycleRole::Data || addr != 0x0180 {
            return;
        }
        let Some(insn) = self.state.insn else {
            return;
        };
        if insn.sp_explicit || !matches!(insn.opcode, Some(0x48 | 0x08 | 0x20 | 0x00)) {
            return;
        }
        self.report(
            Kind::A2600StackOverflow,
            GuestAccess::Write,
            insn.pc,
            at,
            None,
            GuestDetail::None,
        );
    }

    fn tia(&mut self, bus: u32, value: u8, kind: CycleKind, role: CycleRole, at: u64) {
        let pc = self.pc();
        match kind {
            CycleKind::Write => {
                // A write takes effect on the colour clock after its bus cycle.
                let landing = at + 1;
                let register = bus & 0x3f;
                match register {
                    0x00 => self.vsync(value & 2 != 0, landing, pc, at, value),
                    0x03 => {
                        self.advance(landing);
                        self.state.end = landing + CPU_TICKS;
                    }
                    0x20..=0x24 => {
                        if let Some(strobe) = self
                            .state
                            .hmove
                            .filter(|strobe| at.saturating_sub(strobe.at) < HMOVE_WINDOW)
                        {
                            self.report(
                                Kind::A2600HmoveRace,
                                GuestAccess::Write,
                                pc,
                                at,
                                Some(GuestCause {
                                    pc: Some(strobe.pc),
                                    address: 0x2a,
                                    value: 0,
                                    at: strobe.at,
                                }),
                                GuestDetail::Register(u8::try_from(register).expect("masked")),
                            );
                        }
                    }
                    0x2a => self.state.hmove = Some(Strobe { pc, at }),
                    _ => {}
                }
            }
            CycleKind::Read if role == CycleRole::Data => {
                // D5 to D0 of a TIA read come from the bus, whatever the register.
                if let Some(insn) = &mut self.state.insn {
                    insn.mem = Some(Tainted {
                        value,
                        taint: UNDRIVEN,
                    });
                }
                self.state.taint.source = Some(Source {
                    pc,
                    address: bus,
                    value,
                    at,
                });
            }
            _ => {}
        }
    }

    fn vsync(&mut self, high: bool, landing: u64, pc: u32, at: u64, value: u8) {
        let _ = value;
        // The wrap of the outgoing colour clock counts under the old level.
        self.advance(landing);
        if high == self.state.vsync {
            return;
        }
        self.state.vsync = high;
        if high {
            self.state.rise = Some(Rise {
                wraps: self.state.wraps,
                pc,
                at,
            });
        } else if let Some(rise) = self.state.rise.take() {
            let lines = self.state.wraps - rise.wraps;
            if lines != 3 {
                self.report(
                    Kind::A2600VsyncLength,
                    GuestAccess::Write,
                    u32::try_from(lines).unwrap_or(u32::MAX),
                    at,
                    Some(GuestCause {
                        pc: Some(rise.pc),
                        address: 0,
                        value: 2,
                        at: rise.at,
                    }),
                    GuestDetail::None,
                );
            }
        }
    }

    /// A cycle in RIOT RAM, or cartridge RAM through its backing.
    fn ram(
        &mut self,
        bus: u32,
        kind: CycleKind,
        role: CycleRole,
        backing: Option<CycleBacking>,
        at: u64,
    ) {
        let Some(backing) = backing else {
            return;
        };
        let id = match backing.space {
            BACKING_RIOT_RAM => backing.offset & 0x7f,
            BACKING_CART_RAM => CART_CELLS.saturating_add(backing.offset),
            _ => return,
        };
        if !self.state.ram_valid {
            return;
        }
        match kind {
            CycleKind::Write => {
                if self.cells.set(id) {
                    self.journal.push(id);
                }
            }
            CycleKind::Read if role == CycleRole::Data && !self.cells.test(id) => {
                let pc = self.pc();
                self.report(
                    Kind::A2600UninitialisedRam,
                    GuestAccess::Read,
                    bus,
                    at,
                    Some(GuestCause {
                        pc: Some(pc),
                        address: bus,
                        value: 0,
                        at,
                    }),
                    GuestDetail::None,
                );
                // Reported once: the byte counts as known from here.
                if self.cells.set(id) {
                    self.journal.push(id);
                }
            }
            _ => {}
        }
    }

    /// A cycle in the cartridge window.
    fn cartridge(
        &mut self,
        bus: u32,
        kind: CycleKind,
        role: CycleRole,
        backing: Option<CycleBacking>,
        switched: bool,
        at: u64,
    ) {
        if backing.is_some_and(|b| b.space == BACKING_CART_RAM) {
            self.ram(bus, kind, role, backing, at);
        }
        // Only a cycle in the hotspot window that the program did not ask for.
        if !switched || bus & 0xfff < HOTSPOTS {
            return;
        }
        let indexed = role == CycleRole::Data
            && self
                .state
                .insn
                .and_then(|insn| insn.opcode)
                .is_some_and(|op| {
                    matches!(
                        mos6502::opcode(op).1,
                        Mode::AbsoluteX
                            | Mode::AbsoluteY
                            | Mode::IndexedIndirect
                            | Mode::IndirectIndexed
                    )
                });
        if role != CycleRole::Dummy && !indexed {
            return;
        }
        let pc = self.pc();
        self.report(
            Kind::A2600DummyBankSwitch,
            if kind == CycleKind::Write {
                GuestAccess::Write
            } else {
                GuestAccess::Read
            },
            bus,
            at,
            Some(GuestCause {
                pc: Some(pc),
                address: bus,
                value: 0,
                at,
            }),
            if indexed {
                GuestDetail::IndexedCycle
            } else {
                GuestDetail::DummyCycle
            },
        );
    }
}

/// The session's side of the detectors: what the host has not taken yet, what was
/// found, and the field rule, which needs the field's end.
#[derive(Default)]
pub(crate) struct Faults {
    found: Vec<GuestDiagnostic>,
    pending: Vec<GuestDiagnostic>,
    lines_fired: bool,
    last_lines: Option<u16>,
}

impl Faults {
    pub(crate) fn enabled(obs: &A2600SharedObserver) -> bool {
        obs.faults.is_some()
    }

    /// Turn the detectors on for a machine that is, or is not, at power-on.
    pub(crate) fn enable(
        &mut self,
        obs: &mut A2600SharedObserver,
        at_power_on: bool,
        cart_ram_len: usize,
    ) {
        if obs.faults.is_none() {
            obs.faults = Some(Box::new(Watch::new(at_power_on, cart_ram_len)));
            *self = Self::default();
        }
    }

    /// Turn them off and forget what they found.
    pub(crate) fn disable(&mut self, obs: &mut A2600SharedObserver) {
        obs.faults = None;
        *self = Self::default();
    }

    pub(crate) fn view(&self, obs: &A2600SharedObserver) -> Result<A2600FaultsView, DebugError> {
        let watch = obs.faults.as_ref().ok_or(DebugError::Unavailable)?;
        Ok(A2600FaultsView {
            found: self.found.clone(),
            ram_armed: watch.ram_armed(),
        })
    }

    /// Let every rule report again.
    pub(crate) fn rearm(&mut self, obs: &mut A2600SharedObserver) -> Result<(), DebugError> {
        let watch = obs.faults.as_mut().ok_or(DebugError::Unavailable)?;
        watch.rearm();
        *self = Self::default();
        Ok(())
    }

    /// The findings the host has not taken.
    pub(crate) fn take(&mut self) -> Vec<GuestDiagnostic> {
        core::mem::take(&mut self.pending)
    }

    /// A run starts.
    pub(crate) fn begin(obs: &mut A2600SharedObserver) {
        if let Some(watch) = &mut obs.faults {
            watch.begin_run();
        }
    }

    /// A run ended at `cut`. A pass the machine kept publishes what it found.
    pub(crate) fn end(&mut self, obs: &mut A2600SharedObserver, cut: u64, kept: bool) {
        let Some(watch) = &mut obs.faults else {
            return;
        };
        if kept {
            for diagnostic in watch.commit(cut) {
                self.found.push(diagnostic);
                self.pending.push(diagnostic);
            }
        } else {
            watch.abort();
        }
    }

    /// A field ended. The detectors count its lines.
    pub(crate) fn field(&mut self, obs: &A2600SharedObserver, info: &FieldInfo) {
        if obs.faults.is_none() {
            return;
        }
        // A field that opens at power-on, after a load or after a forced cut has no
        // sync before it to measure from.
        if !(info.complete && info.aligned) {
            self.last_lines = None;
            return;
        }
        let ticks = info.end.saturating_sub(info.start);
        let lines = u16::try_from((ticks + LINE_TICKS / 2) / LINE_TICKS).unwrap_or(u16::MAX);
        let previous = self.last_lines.replace(lines);
        let steady = previous.is_none_or(|previous| previous == lines);
        if self.lines_fired || (steady && matches!(lines, LINES_60 | LINES_50)) {
            return;
        }
        self.lines_fired = true;
        let diagnostic = GuestDiagnostic {
            kind: Kind::A2600FieldLines,
            cpu: GuestCpu::M6507,
            access: GuestAccess::Write,
            address: u32::from(lines),
            at: info.end,
            cause: None,
            detail: GuestDetail::FieldLines {
                lines,
                previous: previous.unwrap_or(0),
                pal: info.standard.fields_per_second_class() == FieldRate::Hz50,
            },
        };
        self.found.push(diagnostic);
        self.pending.push(diagnostic);
    }

    /// A load, a rewind or a reset: what was seen describes another timeline.
    pub(crate) fn timeline_changed(&mut self, obs: &mut A2600SharedObserver) {
        self.last_lines = None;
        if let Some(watch) = &mut obs.faults {
            watch.forget();
            watch.invalidate_ram();
        }
    }

    /// A debugger edit changed the machine under the detectors.
    pub(crate) fn mutated(obs: &mut A2600SharedObserver) {
        if let Some(watch) = &mut obs.faults {
            watch.forget();
            watch.invalidate_ram();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tainted(value: u8, taint: u8) -> Tainted {
        Tainted { value, taint }
    }

    #[test]
    fn untainted_inputs_vary_nothing() {
        let clean = Tainted::clean(0x12);
        assert_eq!(varying(Alu::Adc, clean, clean, (true, false)), 0);
    }

    #[test]
    fn a_driven_bit_is_not_tainted_by_a_load() {
        // INPT4 released: D7 set, the rest bus residue.
        let out = varying(
            Alu::Load,
            tainted(0x80, UNDRIVEN),
            Tainted::clean(0),
            (false, false),
        );
        assert_eq!(out & 0xff, u16::from(UNDRIVEN));
        // D7 and D6 never vary, and the byte can never be zero or negative by chance.
        assert_eq!(flags_of(out), 0);
    }

    #[test]
    fn a_load_of_a_byte_with_clear_driven_bits_taints_zero() {
        let out = varying(
            Alu::Load,
            tainted(0x00, UNDRIVEN),
            Tainted::clean(0),
            (false, false),
        );
        assert_eq!(flags_of(out), FLAG_Z);
    }

    #[test]
    fn bit_with_a_clear_accumulator_taints_no_flag() {
        let out = varying(
            Alu::Bit,
            Tainted::clean(0x00),
            tainted(0x80, UNDRIVEN),
            (false, false),
        );
        assert_eq!(flags_of(out), 0);
    }

    #[test]
    fn bit_taints_zero_only_where_the_accumulator_meets_an_undriven_bit() {
        let out = varying(
            Alu::Bit,
            Tainted::clean(0x01),
            tainted(0x80, UNDRIVEN),
            (false, false),
        );
        assert_eq!(flags_of(out), FLAG_Z);
    }

    #[test]
    fn and_with_the_driven_mask_clears_the_taint() {
        let out = varying(
            Alu::And,
            tainted(0x80, UNDRIVEN),
            Tainted::clean(0xc0),
            (false, false),
        );
        assert_eq!(out & 0xff, 0);
        assert_eq!(flags_of(out), 0);
    }

    #[test]
    fn compare_with_the_driven_bits_does_not_depend_on_the_undriven_ones() {
        // $80 against $80: carry is decided by bit 7 alone, equality is not.
        let out = varying(
            Alu::Cmp,
            tainted(0x80, UNDRIVEN),
            Tainted::clean(0x80),
            (false, false),
        );
        assert_eq!(flags_of(out) & FLAG_C, 0);
        assert_eq!(flags_of(out) & FLAG_Z, FLAG_Z);
    }

    #[test]
    fn a_bit_test_then_a_negative_branch_makes_no_use() {
        let mut taint = Taint::default();
        let mem = tainted(0x80, UNDRIVEN);
        assert_eq!(taint.step("BIT", Mode::ZeroPage, [0, 0, 0, 0], mem), None);
        assert_eq!(taint.step("BMI", Mode::Relative, [0, 0, 0, 0], mem), None);
    }

    #[test]
    fn a_load_then_an_equal_branch_is_a_use() {
        let mut taint = Taint::default();
        let mem = tainted(0x00, UNDRIVEN);
        assert_eq!(taint.step("LDA", Mode::ZeroPage, [0, 0, 0, 0], mem), None);
        assert_eq!(
            taint.step("BEQ", Mode::Relative, [0, 0, 0, 0], mem),
            Some(Use::Branch)
        );
    }

    #[test]
    fn storing_the_register_or_indexing_with_it_is_a_use() {
        let mut taint = Taint::default();
        let mem = tainted(0x00, UNDRIVEN);
        taint.step("LDX", Mode::ZeroPage, [0, 0, 0, 0], mem);
        assert_eq!(
            taint.step("STX", Mode::ZeroPage, [0, 0, 0, 0], mem),
            Some(Use::Store)
        );
        assert_eq!(
            taint.step("LDA", Mode::AbsoluteX, [0, 0, 0, 0], mem),
            Some(Use::Index)
        );
    }

    #[test]
    fn a_consumed_carry_is_a_use() {
        let mut taint = Taint {
            flags: FLAG_C,
            ..Taint::default()
        };
        assert_eq!(
            taint.step("ADC", Mode::Immediate, [1, 0, 0, 0], Tainted::clean(1)),
            Some(Use::Flag)
        );
    }

    #[test]
    fn an_overwritten_register_drops_the_taint() {
        let mut taint = Taint::default();
        taint.step("LDA", Mode::ZeroPage, [0, 0, 0, 0], tainted(0, UNDRIVEN));
        taint.step("LDA", Mode::Immediate, [0, 0, 0, 0], Tainted::clean(0));
        assert_eq!(taint.a, 0);
        assert_eq!(
            taint.step("STA", Mode::ZeroPage, [0, 0, 0, 0], Tainted::clean(0)),
            None
        );
    }
}
