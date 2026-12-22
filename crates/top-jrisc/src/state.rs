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
// Keep the full standalone chip image and the board's scalar-only
// continuation in sync, with the original field IDs in both descriptions.
macro_rules! risc_state {
    ($($hi:literal => $head:ident: $head_ty:ty;)* @sram
     $($id:literal => $name:ident: $ty:ty;)*) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
        pub struct State {
            $(#[id($hi)] pub(crate) $head: $head_ty,)*
            #[id(4)]
            pub(crate) sram: [u32; 2048],
            $(#[id($id)] pub(crate) $name: $ty,)*
        }

        /// Chip continuation used with independently stamped local SRAM.
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
        pub struct Continuation {
            $(#[id($hi)] $head: $head_ty,)*
            $(#[id($id)] $name: $ty,)*
        }

        impl State {
            #[must_use]
            pub const fn continuation(&self) -> Continuation {
                Continuation { $($head: self.$head,)* $($name: self.$name,)* }
            }

            #[must_use]
            pub const fn with_sram(c: Continuation, sram: [u32; 2048]) -> Self {
                Self { $($head: c.$head,)* sram, $($name: c.$name,)* }
            }

            pub(crate) fn restore_continuation(&mut self, c: Continuation) {
                $(self.$head = c.$head;)*
                $(self.$name = c.$name;)*
            }
        }
    };
}

risc_state! {
    1 => variant: Variant;
    2 => now: u64;
    3 => regs: [[u32; 32]; 2];
    @sram
    5 => pc: u32;
    6 => flags: u32;
    7 => ctrl: u32;
    8 => irq: u8;
    9 => mtxc: u32;
    10 => mtxa: u32;
    11 => endian: u32;
    12 => hidata: u32;
    13 => modulo: u32;
    14 => divctrl: DivideMode;
    15 => remain: u32;
    16 => acc: i64;
    17 => mac_chain: bool;
    18 => io_read: u16;
    19 => io_write: u16;
    20 => cpu_irq: bool;
    21 => step_go: bool;
    22 => old_bank: Option<u8>;
    23 => words: [u16; 4];
    24 => words_ready: u8;
    25 => refill: u8;
    26 => redirect: Option<Redirect>;
    27 => immediate: Option<Immediate>;
    28 => results: [Option<ResultLatch>; 8];
    29 => divider: Option<Divide>;
    30 => matrix: Option<Matrix>;
    31 => local: Option<Memory>;
    32 => external: [Option<Memory>; 2];
    33 => gateway: Option<Gateway>;
    34 => seq: u32;
}

impl Continuation {
    #[must_use]
    pub const fn variant(&self) -> Variant {
        self.variant
    }
    #[must_use]
    pub const fn now(&self) -> u64 {
        self.now
    }

    /// The external request for which the chip still needs a result.
    #[must_use]
    pub fn pending(&self) -> Option<Request> {
        self.gateway
            .filter(|gateway| gateway.response.is_none())
            .map(|g| g.request)
    }

    /// # Errors
    /// Rejects inconsistent RISC scalar state before local RAM is installed.
    pub fn validate(&self) -> Result<(), top_state::StateError> {
        State::with_sram(*self, [0; 2048]).validate()
    }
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
