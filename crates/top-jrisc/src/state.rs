// SPDX-License-Identifier: MPL-2.0
use top_state::Pod;

use crate::{Kind, Request, Width};

pub(crate) const ADDRESS: u32 = 0x00ff_ffff;
pub(crate) const GO: u32 = 1;
pub(crate) const STEP: u32 = 8;
pub(crate) const IMASK: u32 = 8;
pub(crate) const REGPAGE: u32 = 1 << 14;
pub(crate) const DMAEN: u32 = 1 << 15;
pub(crate) const NO_REG: u8 = 64;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Variant {
    #[default]
    Gpu = 0,
    Dsp = 1,
}

impl Variant {
    #[must_use]
    pub const fn sram_base(self) -> u32 {
        match self {
            Self::Gpu => 0xf0_3000,
            Self::Dsp => 0xf1_b000,
        }
    }

    #[must_use]
    pub const fn sram_size(self) -> u32 {
        match self {
            Self::Gpu => 4096,
            Self::Dsp => 8192,
        }
    }

    #[must_use]
    pub const fn control_base(self) -> u32 {
        match self {
            Self::Gpu => 0xf0_2100,
            Self::Dsp => 0xf1_a100,
        }
    }

    pub(crate) const fn irq_mask(self) -> u8 {
        match self {
            Self::Gpu => 0x1f,
            Self::Dsp => 0x3f,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub(crate) struct ResultLatch {
    #[id(1)]
    pub pc: u32,
    #[id(2)]
    pub ready: u64,
    #[id(3)]
    pub register: u8,
    #[id(4)]
    pub value: u32,
    #[id(5)]
    pub flag_mask: u8,
    #[id(6)]
    pub flags: u8,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub(crate) struct Memory {
    #[id(1)]
    pub pc: u32,
    #[id(2)]
    pub ready: u64,
    #[id(3)]
    pub address: u32,
    #[id(4)]
    pub width: Width,
    #[id(5)]
    pub kind: Kind,
    #[id(6)]
    pub register: u8,
    #[id(7)]
    pub data: u64,
    #[id(8)]
    pub late_read: bool,
    #[id(9)]
    pub slot: bool,
    #[id(10)]
    pub irq_stack: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub(crate) struct Gateway {
    #[id(1)]
    pub request: Request,
    /// None denotes an instruction fetch.
    #[id(2)]
    pub operand: Option<Memory>,
    #[id(3)]
    pub discard: bool,
    #[id(4)]
    pub response: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub(crate) enum DivideMode {
    Integer = 0,
    Fixed = 1,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub(crate) struct Divide {
    #[id(1)]
    pub result: ResultLatch,
    #[id(2)]
    pub divisor: i64,
    #[id(3)]
    pub work: i64,
    #[id(4)]
    pub shift: u32,
    #[id(5)]
    pub left: u8,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub(crate) struct Matrix {
    #[id(1)]
    pub result: ResultLatch,
    #[id(2)]
    pub coefficients: [i16; 15],
    #[id(3)]
    pub count: u8,
    #[id(4)]
    pub index: u8,
    #[id(5)]
    pub stride: u32,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub(crate) struct Immediate {
    #[id(1)]
    pub result: ResultLatch,
    #[id(2)]
    pub opcode: u16,
    #[id(3)]
    pub bank: u8,
    #[id(4)]
    pub low: Option<u16>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub(crate) struct Redirect {
    #[id(1)]
    pub target: u32,
    #[id(2)]
    pub refill: u8,
}

/// Full canonical continuation, including SRAM, prefetched instructions,
/// pending transfers and physical writeback destinations.
///
/// Encode with `top_state::Pod`. The board must save its matching bus
/// records alongside this state. Inspect or change architectural registers
/// through the accessors on the core.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct State {
    #[id(1)]
    pub(crate) variant: Variant,
    #[id(2)]
    pub(crate) now: u64,
    #[id(3)]
    pub(crate) regs: [[u32; 32]; 2],
    #[id(4)]
    pub(crate) sram: [u32; 2048],
    #[id(5)]
    pub(crate) pc: u32,
    #[id(6)]
    pub(crate) flags: u32,
    #[id(7)]
    pub(crate) ctrl: u32,
    #[id(8)]
    pub(crate) irq: u8,
    #[id(9)]
    pub(crate) mtxc: u32,
    #[id(10)]
    pub(crate) mtxa: u32,
    #[id(11)]
    pub(crate) endian: u32,
    #[id(12)]
    pub(crate) hidata: u32,
    #[id(13)]
    pub(crate) modulo: u32,
    #[id(14)]
    pub(crate) divctrl: DivideMode,
    #[id(15)]
    pub(crate) remain: u32,
    #[id(16)]
    pub(crate) acc: i64,
    #[id(17)]
    pub(crate) mac_chain: bool,
    #[id(18)]
    pub(crate) io_read: u16,
    #[id(19)]
    pub(crate) io_write: u16,
    #[id(20)]
    pub(crate) cpu_irq: bool,
    #[id(21)]
    pub(crate) step_go: bool,
    #[id(22)]
    pub(crate) old_bank: Option<u8>,
    #[id(23)]
    pub(crate) words: [u16; 4],
    #[id(24)]
    pub(crate) words_ready: u8,
    #[id(25)]
    pub(crate) refill: u8,
    #[id(26)]
    pub(crate) redirect: Option<Redirect>,
    #[id(27)]
    pub(crate) immediate: Option<Immediate>,
    #[id(28)]
    pub(crate) results: [Option<ResultLatch>; 8],
    #[id(29)]
    pub(crate) divider: Option<Divide>,
    #[id(30)]
    pub(crate) matrix: Option<Matrix>,
    #[id(31)]
    pub(crate) local: Option<Memory>,
    #[id(32)]
    pub(crate) external: [Option<Memory>; 2],
    #[id(33)]
    pub(crate) gateway: Option<Gateway>,
    #[id(34)]
    pub(crate) seq: u32,
}

impl State {
    /// Validate a decoded continuation before installing it alongside the
    /// board's associated request records.
    ///
    /// # Errors
    /// Rejects out-of-range continuation fields.
    pub fn validate(&self) -> Result<(), top_state::StateError> {
        let valid_result = |r: ResultLatch| {
            r.register <= NO_REG && r.flag_mask <= 7 && r.flags & !r.flag_mask == 0
        };
        let valid_memory = |m: Memory| {
            m.address <= ADDRESS
                && m.register <= NO_REG
                && m.kind != Kind::Fetch
                && (!m.late_read || (m.kind == Kind::Write && m.register < NO_REG))
                && (!m.irq_stack || m.kind == Kind::Write)
        };
        let valid = self.pc <= ADDRESS
            && self.pc & 1 == 0
            && self.words_ready <= 4
            && self.refill <= 3
            && self.old_bank.is_none_or(|bank| bank < 2)
            && self.irq & !self.variant.irq_mask() == 0
            && self.mtxc <= 31
            && self.mtxa & !0x0ffc == 0
            && self.results.iter().flatten().copied().all(valid_result)
            && self.divider.is_none_or(|d| {
                valid_result(d.result)
                    && d.left <= 32
                    && (0..=i64::from(u32::MAX)).contains(&d.divisor)
                    && (-(1_i64 << 32)..(1_i64 << 32)).contains(&d.work)
            })
            && self.matrix.is_none_or(|m| {
                valid_result(m.result) && m.count <= 15 && m.index <= m.count && m.stride <= 60
            })
            && self
                .immediate
                .is_none_or(|i| valid_result(i.result) && i.bank < 2)
            && self.local.is_none_or(valid_memory)
            && self.external.iter().flatten().copied().all(valid_memory)
            && self.gateway.is_none_or(|g| {
                g.request.master == self.variant
                    && g.request.address <= ADDRESS
                    && g.operand
                        .map_or(g.request.kind == Kind::Fetch, valid_memory)
            });
        if valid {
            Ok(())
        } else {
            Err(top_state::StateError::InvalidScalar)
        }
    }
}
