// SPDX-License-Identifier: MPL-2.0
#![allow(clippy::cast_possible_truncation)]

use top_bus::{AsyncIn, CycleStatus, Received, Sampled};
use top_state::{pod_enum, pod_struct};
use top_time::ClockDef;

use crate::{Cond, ENTRIES, MICRO_OPS};

pub const SR_MASK: u16 = 0xa71f;
pub const SUPERVISOR: u16 = 0x2000;
pub const TRACE: u16 = 0x8000;

/// Identity for one instance. The bus composition applies the board's
/// TAS write-back policy when it receives an RMW write.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub master: u8,
    pub clock: ClockDef,
}

/// Board-filtered IPL level and combined external reset/halt request.
/// A level of one on reset means asserted.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Inputs {
    pub ipl: Received,
    pub reset: AsyncIn,
}

pod_struct!(Inputs { 1 => ipl: Received, 2 => reset: AsyncIn });

/// A prefilled instruction boundary, with AU pointing two words ahead.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Registers {
    pub d: [u32; 8],
    pub a: [u32; 7],
    pub usp: u32,
    pub ssp: u32,
    pub sr: u16,
    pub au: u32,
    pub ird: u16,
    pub irc: u16,
}

impl Registers {
    #[must_use]
    pub fn sample(&self, pc: Option<u32>) -> top_bus::observe::RegisterSample {
        let mut address = [0; 8];
        address[..7].copy_from_slice(&self.a);
        address[7] = if self.sr & 0x2000 != 0 {
            self.ssp
        } else {
            self.usp
        };
        top_bus::observe::RegisterSample::M68k {
            data: self.d,
            address,
            pc,
            sr: self.sr,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Position {
    Boundary = 0,
    Pre = 1,
    Start = 2,
    InCycle = 3,
    Finish = 4,
}
pod_enum!(Position: u8 { Boundary = 0, Pre = 1, Start = 2, InCycle = 3, Finish = 4 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum RunState {
    Running = 0,
    Stopped = 1,
    Halted = 2,
    InReset = 3,
}
pod_enum!(RunState: u8 { Running = 0, Stopped = 1, Halted = 2, InReset = 3 });

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum Store {
    None,
    Operand,
    OperandHigh,
    OperandLow,
    TargetHigh,
    TargetLow,
    MovepByte,
    MovemWord,
    MovemLow,
    SspLow,
    MovemHigh,
}

impl Store {
    pub(crate) const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Store::None),
            1 => Some(Store::Operand),
            2 => Some(Store::OperandHigh),
            3 => Some(Store::OperandLow),
            4 => Some(Store::TargetHigh),
            5 => Some(Store::TargetLow),
            6 => Some(Store::MovepByte),
            7 => Some(Store::MovemWord),
            8 => Some(Store::MovemLow),
            10 => Some(Store::SspLow),
            11 => Some(Store::MovemHigh),
            _ => None,
        }
    }

    pub(crate) const fn raw(self) -> u8 {
        match self {
            Store::None => 0,
            Store::Operand => 1,
            Store::OperandHigh => 2,
            Store::OperandLow => 3,
            Store::TargetHigh => 4,
            Store::TargetLow => 5,
            Store::MovepByte => 6,
            Store::MovemWord => 7,
            Store::MovemLow => 8,
            Store::SspLow => 10,
            Store::MovemHigh => 11,
        }
    }

    pub(crate) const fn completes_movem_register(self) -> bool {
        match self {
            Store::MovemWord | Store::MovemLow => true,
            Store::None
            | Store::Operand
            | Store::OperandHigh
            | Store::OperandLow
            | Store::TargetHigh
            | Store::TargetLow
            | Store::MovepByte
            | Store::SspLow
            | Store::MovemHigh => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Writeback {
    pub reg: u8,
    pub value: u32,
}
pod_struct!(Writeback { 1 => reg: u8 => 0..16, 2 => value: u32 });

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Completed {
    pub end: u64,
    pub effect: u64,
    pub data: u32,
    pub status: CycleStatus,
}
pod_struct!(Completed { 1 => end: u64, 2 => effect: u64, 3 => data: u32, 4 => status: CycleStatus });

/// All mutable state required to resume at a bus or sample stop point.
#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)]
pub struct Scalars {
    pub(crate) d: [u32; 8],
    pub(crate) a: [u32; 8],
    pub(crate) inactive_sp: u32,
    pub(crate) sr: u16,
    pub(crate) au: u32,
    pub(crate) irc: u16,
    pub(crate) ir: u16,
    pub(crate) ird: u16,
    pub(crate) now: u64,
    pub(crate) entry: u16,
    pub(crate) seg: u8,
    pub(crate) upc: u16,
    pub(crate) pos: Position,
    pub(crate) cond: u8,
    pub(crate) seq: u32,
    pub(crate) run_state: RunState,
    pub(crate) group0: bool,
    pub(crate) exception: bool,
    pub(crate) trace: bool,
    pub(crate) pending: u8,
    pub(crate) inl: u8,
    pub(crate) accepted: u64,
    pub(crate) acknowledged: u64,
    pub(crate) mask_raised: u64,
    pub(crate) pre: Sampled<Received>,
    pub(crate) inside: Sampled<Received>,
    pub(crate) sample_edge_known: bool,
    pub(crate) grant_at: u64,
    pub(crate) finish_at: Option<u64>,
    pub(crate) completed: Option<Completed>,
    pub(crate) announced: bool,
    pub(crate) reset_pulse: bool,
    pub(crate) reset_seen: u64,
    pub(crate) retiring: bool,
    pub(crate) stop_pending: bool,
    pub(crate) polled_ipl: Received,
    pub(crate) instr_pc: u32,
    pub(crate) addr: u32,
    pub(crate) out: u32,
    pub(crate) data: u32,
    pub(crate) ea: u32,
    pub(crate) operand: u32,
    pub(crate) temp: u32,
    pub(crate) target: u32,
    pub(crate) count: u8,
    pub(crate) mask: u16,
    pub(crate) store: u8,
    pub(crate) commit_reg: Option<Writeback>,
    pub(crate) commit_flags: Option<u16>,
    pub(crate) result_reg: Option<Writeback>,
    pub(crate) result_flags: Option<u16>,
    pub(crate) vector: u8,
    pub(crate) frame_pc: u32,
    pub(crate) frame_sr: u16,
    pub(crate) fault_addr: u32,
    pub(crate) fault_ir: u16,
    pub(crate) fault_ssw: u16,
    pub(crate) accesses: u8,
}

pod_struct!(Scalars {
    1 => d: [u32; 8], 2 => a: [u32; 8], 3 => inactive_sp: u32,
    4 => sr: u16, 5 => au: u32, 6 => irc: u16, 7 => ir: u16, 8 => ird: u16,
    9 => now: u64, 11 => entry: u16; index(ENTRIES),
    12 => seg: u8 => 0..3, 13 => upc: u16; index(MICRO_OPS),
    14 => pos: Position, 15 => cond: u8, 16 => seq: u32,
    17 => run_state: RunState, 18 => group0: bool, 19 => exception: bool, 20 => trace: bool,
    21 => pending: u8 => 0..8, 22 => inl: u8 => 0..8, 23 => accepted: u64,
    24 => acknowledged: u64, 25 => mask_raised: u64, 26 => pre: Sampled<Received>,
    27 => inside: Sampled<Received>, 28 => sample_edge_known: bool, 29 => finish_at: Option<u64>,
    30 => completed: Option<Completed>, 31 => announced: bool, 32 => reset_pulse: bool,
    33 => reset_seen: u64, 34 => retiring: bool, 35 => instr_pc: u32,
    36 => addr: u32, 37 => out: u32, 38 => data: u32, 39 => ea: u32, 40 => operand: u32,
    41 => temp: u32, 42 => target: u32, 43 => count: u8 => 0..77, 44 => mask: u16,
    45 => store: u8 => 0..(Store::MovemHigh.raw() + 1), 46 => commit_reg: Option<Writeback>, 47 => commit_flags: Option<u16>,
    48 => result_reg: Option<Writeback>, 49 => result_flags: Option<u16>, 50 => vector: u8,
    51 => frame_pc: u32, 52 => frame_sr: u16, 53 => fault_addr: u32, 54 => fault_ir: u16,
    55 => fault_ssw: u16, 56 => stop_pending: bool, 57 => polled_ipl: Received, 58 => grant_at: u64,
    59 => accesses: u8,
});

pub(crate) const INACTIVE_COND: u8 = Cond::Next.raw();

impl Scalars {
    /// Key and timing accepted by the current post-start bus continuation.
    #[must_use]
    pub const fn active_grant(&self) -> Option<(u32, u64, Option<u64>)> {
        if matches!(self.pos, Position::InCycle | Position::Finish) {
            Some((self.seq, self.grant_at, self.finish_at))
        } else {
            None
        }
    }

    pub(crate) fn has_selected_form(&self) -> bool {
        self.pos != Position::Boundary
    }

    pub(crate) fn clear_inactive_form(&mut self) {
        self.restore_file_indices(0, 0);
        self.seg = 0;
        self.cond = INACTIVE_COND;
    }

    pub(crate) fn new(regs: Registers, now: u64) -> Self {
        let sr = regs.sr & SR_MASK;
        let (sp, inactive_sp) = if sr & SUPERVISOR != 0 {
            (regs.ssp, regs.usp)
        } else {
            (regs.usp, regs.ssp)
        };
        let [a0, a1, a2, a3, a4, a5, a6] = regs.a;
        Self {
            d: regs.d,
            a: [a0, a1, a2, a3, a4, a5, a6, sp],
            inactive_sp,
            sr,
            au: regs.au,
            irc: regs.irc,
            ir: regs.ird,
            ird: regs.ird,
            now,
            entry: 0,
            seg: 0,
            upc: 0,
            pos: Position::Boundary,
            cond: Cond::Next.raw(),
            seq: 0,
            run_state: RunState::Running,
            group0: false,
            exception: false,
            trace: false,
            pending: 0,
            inl: 0,
            accepted: 0,
            acknowledged: 0,
            mask_raised: 0,
            pre: Sampled::default(),
            inside: Sampled::default(),
            sample_edge_known: false,
            grant_at: 0,
            finish_at: None,
            completed: None,
            announced: false,
            reset_pulse: false,
            reset_seen: 0,
            retiring: false,
            stop_pending: false,
            polled_ipl: Received::default(),
            instr_pc: regs.au.wrapping_sub(4),
            addr: 0,
            out: 0,
            data: 0,
            ea: 0,
            operand: 0,
            temp: 0,
            target: 0,
            count: 0,
            mask: 0,
            store: Store::None.raw(),
            commit_reg: None,
            commit_flags: None,
            result_reg: None,
            result_flags: None,
            vector: 0,
            frame_pc: 0,
            frame_sr: 0,
            fault_addr: 0,
            fault_ir: 0,
            fault_ssw: 0,
            accesses: 0,
        }
    }

    pub(crate) fn set_sr(&mut self, sr: u16) {
        if (self.sr ^ sr) & SUPERVISOR != 0 {
            core::mem::swap(&mut self.a[7], &mut self.inactive_sp);
        }
        if self.sr & 0x700 != 0x700 && sr & 0x700 == 0x700 {
            self.mask_raised = self.now;
        }
        self.sr = sr & SR_MASK;
    }

    pub(crate) fn reg(&self, reg: u8) -> u32 {
        if reg & 8 == 0 {
            self.d[usize::from(reg & 7)]
        } else {
            self.a[usize::from(reg & 7)]
        }
    }

    pub(crate) fn write_reg(&mut self, reg: u8, value: u32) {
        if reg & 8 == 0 {
            self.d[usize::from(reg & 7)] = value;
        } else {
            self.a[usize::from(reg & 7)] = value;
        }
    }
}
