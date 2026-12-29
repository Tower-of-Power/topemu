// SPDX-License-Identifier: MPL-2.0
//! Serializable `T340` savestate layout for [`crate::Tms34010`].

use crate::cache::CacheState;
use crate::regs::{HSTCTLH_HLT, INT_MASK, IoReg, ST_MASK, ST_PB, ST_RESET, b_reg};
use top_state::{pod_enum, pod_struct};

/// Maximum number of suspended `ST.PB` graphics continuations serialized in
/// a `T340` v1 savestate. At runtime [`crate::Tms34010`] stores suspended
/// continuations in a dynamically grown `Vec` so nested interrupts never drop
/// entries.
pub const GFX_STACK_MAX: usize = 256;

/// Static hardware strap configuration of a TMS34010 instance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    /// If `true`, reset holds the CPU halted (`HSTCTLH.HLT = 1`) until a host
    /// clears `HLT`. Arcade cabinets (Midway Y/T/Wolf Unit) strap this `false`
    /// so the GSP boots directly from ROM.
    pub halt_on_reset: bool,
}

impl Config {
    /// Standalone boot configuration used on Midway arcade boards.
    pub const STANDALONE: Self = Self {
        halt_on_reset: false,
    };

    /// Host-controlled boot configuration (halted on reset until host clears `HLT`).
    pub const HOST_HALTED: Self = Self {
        halt_on_reset: true,
    };
}

pod_struct!(Config {
    1 => halt_on_reset: bool,
});

/// Programmer-visible register snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Registers {
    pub a: [u32; 15],
    pub b: [u32; 15],
    pub sp: u32,
    pub pc: u32,
    pub st: u32,
}

impl Registers {
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            a: [0; 15],
            b: [0; 15],
            sp: 0,
            pc: 0,
            st: ST_RESET,
        }
    }
}

pod_struct!(Registers {
    1 => a: [u32; 15],
    2 => b: [u32; 15],
    3 => sp: u32,
    4 => pc: u32,
    5 => st: u32,
});

/// Active interruptible graphics operation kind saved across `ST.PB` yields
/// and interrupts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum GfxOpKind {
    None = 0,
    FillL = 1,
    FillXy = 2,
    PixBltLL = 3,
    PixBltLXy = 4,
    PixBltXyL = 5,
    PixBltXyXy = 6,
    PixBltBL = 7,
    PixBltBXy = 8,
    Line0 = 9,
    Line1 = 10,
}

pod_enum!(GfxOpKind: u8 {
    None = 0,
    FillL = 1,
    FillXy = 2,
    PixBltLL = 3,
    PixBltLXy = 4,
    PixBltXyL = 5,
    PixBltXyXy = 6,
    PixBltBL = 7,
    PixBltBXy = 8,
    Line0 = 9,
    Line1 = 10,
});

/// Resumable continuation state for interruptible `PIXBLT` / `FILL` / `LINE`
/// operations (`ST.PB = 1`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GfxContinuation {
    pub kind: GfxOpKind,
    pub cur_x: u16,
    pub cur_y: u16,
    pub width: u16,
    pub height: u16,
    pub src_origin: u32,
    pub dst_origin: u32,
    /// Word-aligned bit address of the graphics instruction being executed.
    pub insn_pc: u32,
    /// Primary 16-bit opcode word of the graphics instruction.
    pub opcode: u16,
    /// `true` while executing continuously between pixel slices (no refetch);
    /// cleared to `false` when pushed across an interrupt so `RETI` re-fetches.
    pub in_flight: bool,
}

impl GfxContinuation {
    pub const IDLE: Self = Self {
        kind: GfxOpKind::None,
        cur_x: 0,
        cur_y: 0,
        width: 0,
        height: 0,
        src_origin: 0,
        dst_origin: 0,
        insn_pc: 0,
        opcode: 0,
        in_flight: false,
    };

    #[must_use]
    pub fn valid(&self) -> bool {
        if self.kind == GfxOpKind::None {
            *self == Self::IDLE
        } else if (self.insn_pc & 0xF) != 0 {
            false
        } else if matches!(self.kind, GfxOpKind::Line0 | GfxOpKind::Line1) {
            self.cur_x == 0
                && self.cur_y == 0
                && self.width == 0
                && self.height == 0
                && self.src_origin == 0
                && self.dst_origin == 0
        } else {
            self.width > 0 && self.height > 0 && self.cur_x < self.width && self.cur_y < self.height
        }
    }
}

pod_struct!(GfxContinuation {
    1 => kind: GfxOpKind,
    2 => cur_x: u16,
    3 => cur_y: u16,
    4 => width: u16,
    5 => height: u16,
    6 => src_origin: u32,
    7 => dst_origin: u32,
    8 => insn_pc: u32,
    9 => opcode: u16,
    10 => in_flight: bool,
});

/// Compact runtime scalar state owned by [`crate::Tms34010`] (the nested
/// graphics continuation stack is stored in a dynamic `Vec` on the CPU).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "models independent hardware pin and latch lines"
)]
pub(crate) struct CoreState {
    pub config: Config,
    pub regs: Registers,
    pub io: [u16; 32],
    pub cache: CacheState,
    pub int1_line: bool,
    pub int2_line: bool,
    pub halted: bool,
    pub nmi_pending: bool,
    pub reset_pending: bool,
    pub refresh_accum: u16,
    pub cycles: u64,
    pub gfx: GfxContinuation,
}

impl CoreState {
    #[must_use]
    pub(crate) const fn reset(config: Config) -> Self {
        let mut io = [0u16; 32];
        if config.halt_on_reset {
            io[IoReg::Hstctlh.index()] = HSTCTLH_HLT;
        }
        Self {
            config,
            regs: Registers::reset(),
            io,
            cache: CacheState::reset(),
            int1_line: false,
            int2_line: false,
            halted: config.halt_on_reset,
            nmi_pending: false,
            reset_pending: true,
            refresh_accum: 0,
            cycles: 0,
            gfx: GfxContinuation::IDLE,
        }
    }
}

/// Complete serialized scalar state of chunk `T340` v1.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "models independent hardware pin and latch lines"
)]
pub struct State {
    pub config: Config,
    pub regs: Registers,
    pub io: [u16; 32],
    pub cache: CacheState,
    pub int1_line: bool,
    pub int2_line: bool,
    pub halted: bool,
    pub nmi_pending: bool,
    pub reset_pending: bool,
    pub refresh_accum: u16,
    pub cycles: u64,
    pub gfx: GfxContinuation,
    /// Suspended outer graphics continuations pushed when an interrupt preempts
    /// an active `ST.PB = 1` graphics instruction, allowing ISRs to run their
    /// own `FILL`/`PIXBLT`/`LINE` without clobbering the interrupted op.
    pub gfx_stack: [GfxContinuation; GFX_STACK_MAX],
    /// Number of valid entries in `gfx_stack` (`0..=GFX_STACK_MAX`).
    pub gfx_stack_len: u16,
}

pod_struct!(State {
    1 => config: Config,
    2 => regs: Registers,
    3 => io: [u16; 32],
    4 => cache: CacheState,
    5 => int1_line: bool,
    6 => int2_line: bool,
    7 => halted: bool,
    8 => nmi_pending: bool,
    9 => reset_pending: bool,
    10 => refresh_accum: u16,
    11 => cycles: u64,
    12 => gfx: GfxContinuation,
    13 => gfx_stack: [GfxContinuation; 256],
    14 => gfx_stack_len: u16 => 0..257,
});

impl State {
    /// Construct a cold-reset state for `config`.
    #[must_use]
    pub const fn reset(config: Config) -> Self {
        let mut io = [0u16; 32];
        if config.halt_on_reset {
            io[IoReg::Hstctlh.index()] = HSTCTLH_HLT;
        }
        Self {
            config,
            regs: Registers::reset(),
            io,
            cache: CacheState::reset(),
            int1_line: false,
            int2_line: false,
            halted: config.halt_on_reset,
            nmi_pending: false,
            reset_pending: true,
            refresh_accum: 0,
            cycles: 0,
            gfx: GfxContinuation::IDLE,
            gfx_stack: [GfxContinuation::IDLE; GFX_STACK_MAX],
            gfx_stack_len: 0,
        }
    }

    /// Structural validation invoked prior to savestate restore.
    #[must_use]
    pub fn valid(&self) -> bool {
        if (self.regs.pc & 0xF) != 0 {
            return false;
        }
        if (self.regs.st & !ST_MASK) != 0 {
            return false;
        }
        // Reserved I/O register slots 23..=26 must be zero.
        for idx in 23..=26 {
            if self.io[idx] != 0 {
                return false;
            }
        }
        if !self.cache.valid() {
            return false;
        }
        if !self.gfx.valid() {
            return false;
        }
        if self.gfx.kind != GfxOpKind::None && (self.regs.st & ST_PB) == 0 {
            return false;
        }
        if matches!(self.gfx.kind, GfxOpKind::Line0 | GfxOpKind::Line1)
            && (self.regs.b[b_reg::COUNT] as u16) == 0
        {
            return false;
        }
        let stack_len = usize::from(self.gfx_stack_len);
        if stack_len > GFX_STACK_MAX {
            return false;
        }
        for i in 0..GFX_STACK_MAX {
            if i < stack_len {
                let entry = &self.gfx_stack[i];
                if entry.kind == GfxOpKind::None || entry.in_flight || !entry.valid() {
                    return false;
                }
            } else if self.gfx_stack[i] != GfxContinuation::IDLE {
                return false;
            }
        }
        if (self.io[IoReg::Hstadrl.index()] & 0xF) != 0 {
            return false;
        }
        if (self.io[IoReg::Intenb.index()] & !INT_MASK) != 0 {
            return false;
        }
        true
    }
}
