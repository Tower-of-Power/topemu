// SPDX-License-Identifier: MPL-2.0
//! System control coprocessor (CP0): registers, write masks, the timer and
//! exception entry (`official` \[1] ch. 5 and 6, read for this module).
//!
//! The masks were also checked against the register tests of the hardware
//! suite \[3]. The two disagree on one point: the manual ends the page frame
//! number of `EntryLo0` and `EntryLo1` at bit 25, and the hardware keeps bits
//! 29..0. The hardware value is used.

use crate::{Exception, Vector};
use top_state::pod_struct;

/// `Status` register bits.
pub mod status {
    /// Global interrupt enable.
    pub const IE: u32 = 1 << 0;
    /// Exception level.
    pub const EXL: u32 = 1 << 1;
    /// Error level (set by reset and non-maskable interrupt).
    pub const ERL: u32 = 1 << 2;
    /// Operating mode: 0 kernel, 1 supervisor, 2 user.
    pub const KSU: u32 = 0b11 << 3;
    pub const KSU_SHIFT: u32 = 3;
    /// 64-bit addressing and operations in user mode.
    pub const UX: u32 = 1 << 5;
    /// 64-bit addressing and operations in supervisor mode.
    pub const SX: u32 = 1 << 6;
    /// 64-bit addressing in kernel mode.
    pub const KX: u32 = 1 << 7;
    /// Interrupt mask, one bit per `Cause.IP` bit.
    pub const IM: u32 = 0xff << 8;
    pub const IM_SHIFT: u32 = 8;
    /// Diagnostic field: cache parity exception disable.
    pub const DE: u32 = 1 << 16;
    /// Diagnostic field: check-bit source for cache operations.
    pub const CE: u32 = 1 << 17;
    /// Diagnostic field: condition bit of cache operations.
    pub const CH: u32 = 1 << 18;
    /// A soft reset or non-maskable interrupt occurred.
    pub const SR: u32 = 1 << 20;
    /// Translation-buffer shutdown.
    pub const TS: u32 = 1 << 21;
    /// Bootstrap exception vectors.
    pub const BEV: u32 = 1 << 22;
    /// Instruction trace support.
    pub const ITS: u32 = 1 << 24;
    /// Reverse endianness in user mode.
    pub const RE: u32 = 1 << 25;
    /// Thirty-two floating-point registers of 64 bits when set.
    pub const FR: u32 = 1 << 26;
    /// Reduced power (the pipeline clock drops to a quarter).
    pub const RP: u32 = 1 << 27;
    /// Coprocessor 0 usable outside kernel mode.
    pub const CU0: u32 = 1 << 28;
    /// Floating-point unit usable.
    pub const CU1: u32 = 1 << 29;
    pub const CU2: u32 = 1 << 30;
    pub const CU3: u32 = 1 << 31;
    /// Bits software can write: everything except `TS`, which is read-only,
    /// and the reserved bits 19 and 23.
    pub const WRITE_MASK: u32 = 0xff57_ffff;
}

/// `Cause` register bits.
pub mod cause {
    /// Exception code field.
    pub const EXC_CODE: u32 = 0x1f << 2;
    pub const EXC_CODE_SHIFT: u32 = 2;
    /// Pending interrupts. Bits 8 and 9 are the two software interrupts.
    pub const IP: u32 = 0xff << 8;
    pub const IP_SHIFT: u32 = 8;
    /// The two software interrupt bits, the only bits software can write.
    pub const SOFTWARE: u32 = 0b11 << 8;
    /// Timer interrupt (`Count` equalled `Compare`).
    pub const IP7: u32 = 1 << 15;
    /// Coprocessor number of a coprocessor-unusable exception.
    pub const CE: u32 = 0b11 << 28;
    pub const CE_SHIFT: u32 = 28;
    /// The exception was taken in a branch delay slot.
    pub const BD: u32 = 1 << 31;
}

/// Software-writable bits of `Index`: the probe-failure bit and the index.
pub const INDEX_MASK: u32 = 0x8000_003f;
/// Software-writable bits of `EntryLo0` and `EntryLo1`.
pub const ENTRY_LO_MASK: u64 = 0x3fff_ffff;
/// Software-writable bits of `Context` (the page-table base).
pub const CONTEXT_MASK: u64 = 0xffff_ffff_ff80_0000;
/// Software-writable bits of `PageMask`.
pub const PAGE_MASK_MASK: u32 = 0x01ff_e000;
/// Software-writable bits of `Wired`.
pub const WIRED_MASK: u32 = 0x3f;
/// Software-writable bits of `EntryHi`: region, virtual page pair, address
/// space identifier.
pub const ENTRY_HI_MASK: u64 = 0xc000_00ff_ffff_e0ff;
/// Software-writable bits of `Config`: `EP`, `BE`, `CU`, `K0`.
pub const CONFIG_MASK: u32 = 0x0f00_800f;
/// Software-writable bits of `WatchLo`.
pub const WATCH_LO_MASK: u32 = 0xffff_fffb;
/// Software-writable bits of `WatchHi`.
pub const WATCH_HI_MASK: u32 = 0xf;
/// Software-writable bits of `XContext` (the page-table base).
pub const X_CONTEXT_MASK: u64 = 0xffff_fffe_0000_0000;
/// Software-writable bits of the parity error register.
pub const PARITY_ERROR_MASK: u32 = 0xff;
/// Software-writable bits of `TagLo`.
pub const TAG_LO_MASK: u32 = 0x0fff_ffc0;
/// Bits of `Config` that never change: the constant fields and, on this
/// board, the clock ratio 1:1.5 in bits 30..28.
pub const CONFIG_FIXED: u32 = 0x7006_6460;
/// `Config.BE`: big-endian, set by a cold reset.
pub const CONFIG_BIG_ENDIAN: u32 = 1 << 15;
/// The two `PRId` values seen on consoles (`hardware-verified` \[3], test
/// `ProcessorRevisionID (masking)`).
pub const PRID_VALUES: [u32; 2] = [0x0b22, 0x0b10];
/// `Random` after reset and after a write to `Wired`.
pub const RANDOM_TOP: u32 = 31;
/// Implementation number in `PRId` bits 15..8.
pub const PRID_IMPLEMENTATION: u32 = 0x0b;

/// CP0 register selected by the 5-bit register field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Register {
    Index = 0,
    Random = 1,
    EntryLo0 = 2,
    EntryLo1 = 3,
    Context = 4,
    PageMask = 5,
    Wired = 6,
    BadVAddr = 8,
    Count = 9,
    EntryHi = 10,
    Compare = 11,
    Status = 12,
    Cause = 13,
    Epc = 14,
    PrId = 15,
    Config = 16,
    LlAddr = 17,
    WatchLo = 18,
    WatchHi = 19,
    XContext = 20,
    ParityError = 26,
    CacheError = 27,
    TagLo = 28,
    TagHi = 29,
    ErrorEpc = 30,
    /// Registers 7, 21 to 25 and 31. They hold nothing of their own: a read
    /// returns the last value written to any CP0 register.
    Reserved = 32,
}

const REGISTERS: [Register; 32] = [
    Register::Index,
    Register::Random,
    Register::EntryLo0,
    Register::EntryLo1,
    Register::Context,
    Register::PageMask,
    Register::Wired,
    Register::Reserved,
    Register::BadVAddr,
    Register::Count,
    Register::EntryHi,
    Register::Compare,
    Register::Status,
    Register::Cause,
    Register::Epc,
    Register::PrId,
    Register::Config,
    Register::LlAddr,
    Register::WatchLo,
    Register::WatchHi,
    Register::XContext,
    Register::Reserved,
    Register::Reserved,
    Register::Reserved,
    Register::Reserved,
    Register::Reserved,
    Register::ParityError,
    Register::CacheError,
    Register::TagLo,
    Register::TagHi,
    Register::ErrorEpc,
    Register::Reserved,
];

impl Register {
    /// The register named by the low five bits of `index`.
    #[must_use]
    pub const fn from_index(index: u32) -> Self {
        REGISTERS[(index & 31) as usize]
    }
}

/// CP0 register file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cp0 {
    pub index: u32,
    pub random: u32,
    pub entry_lo0: u64,
    pub entry_lo1: u64,
    pub context: u64,
    pub page_mask: u32,
    pub wired: u32,
    pub bad_vaddr: u64,
    pub count: u32,
    /// Set when one pipeline clock has passed since `Count` last advanced.
    pub count_phase: bool,
    pub entry_hi: u64,
    pub compare: u32,
    pub status: u32,
    pub cause: u32,
    pub epc: u64,
    pub prid: u32,
    pub config: u32,
    pub ll_addr: u32,
    pub watch_lo: u32,
    pub watch_hi: u32,
    pub x_context: u64,
    pub parity_error: u32,
    pub tag_lo: u32,
    pub error_epc: u64,
    /// The last value written to any register, read back through the
    /// reserved ones.
    pub latch: u64,
    /// Instructions until a write to `Wired` sets `Random` to 31, the write
    /// included.
    pub random_reset: u8,
}

impl Default for Cp0 {
    fn default() -> Self {
        Self::blank()
    }
}

impl Cp0 {
    /// The value before anything has happened.
    pub(crate) const fn blank() -> Self {
        Self {
            index: 0,
            random: 0,
            entry_lo0: 0,
            entry_lo1: 0,
            context: 0,
            page_mask: 0,
            wired: 0,
            bad_vaddr: 0,
            count: 0,
            count_phase: false,
            entry_hi: 0,
            compare: 0,
            status: 0,
            cause: 0,
            epc: 0,
            prid: 0,
            config: 0,
            ll_addr: 0,
            watch_lo: 0,
            watch_hi: 0,
            x_context: 0,
            parity_error: 0,
            tag_lo: 0,
            error_epc: 0,
            latch: 0,
            random_reset: 0,
        }
    }
}

/// Sign-extends a 32-bit register value, as a 64-bit move from CP0 sees it.
fn extend(value: u32) -> u64 {
    i64::from(value as i32) as u64
}

impl Cp0 {
    /// State the manual defines after a cold reset. Registers it leaves
    /// undefined keep their previous value; the caller starts from
    /// `Cp0::default()` for a power-on and sets `prid` to the value of its
    /// board ([`PRID_VALUES`]).
    pub fn cold_reset(&mut self) {
        self.status =
            (self.status & !(status::TS | status::SR | status::RP)) | status::ERL | status::BEV;
        self.config = CONFIG_FIXED | CONFIG_BIG_ENDIAN | (self.config & 0b1111);
        self.random = RANDOM_TOP;
        self.wired = 0;
        self.random_reset = 0;
    }

    /// A soft reset taken at `pc`. Returns the address execution continues
    /// at. `ErrorEPC` is kept when the processor was already at error level.
    pub fn soft_reset(&mut self, pc: u64) -> u64 {
        if self.status & status::ERL == 0 {
            self.error_epc = pc;
        }
        self.status &= !status::RP;
        self.enter_error_level()
    }

    /// A non-maskable interrupt taken at `pc`. Returns the address execution
    /// continues at.
    pub fn non_maskable_interrupt(&mut self, pc: u64) -> u64 {
        self.error_epc = pc;
        self.enter_error_level()
    }

    fn enter_error_level(&mut self) -> u64 {
        self.status = (self.status & !status::TS) | status::ERL | status::BEV | status::SR;
        crate::RESET_VECTOR
    }

    /// Steps `Random` for one executed instruction: it counts down and
    /// returns to 31 after the value of `Wired`. With `Wired` above 31 it
    /// passes through all 64 values (`hardware-verified` \[3], test
    /// `Random (decrement)`).
    ///
    /// A write to `Wired` sets `Random` to 31 one instruction late: the
    /// instruction after the write still reads the old sequence, the next one
    /// reads 31 (`hardware-verified` \[3], test `Random (read early)`).
    pub fn step_random(&mut self) {
        match self.random_reset {
            0 => self.count_random(),
            1 => self.random = RANDOM_TOP,
            // The write itself has counted already.
            _ => {}
        }
        self.random_reset = self.random_reset.saturating_sub(1);
    }

    fn count_random(&mut self) {
        self.random = if self.random == self.wired {
            RANDOM_TOP
        } else {
            self.random.wrapping_sub(1) & WIRED_MASK
        };
    }

    /// [`Cp0::step_random`] for many instructions.
    pub(crate) fn skip_random(&mut self, mut instructions: u32) {
        // Outside the plain cycle from 31 down to `Wired` it goes step by
        // step. It comes there in at most 64, or `Wired` is above 31.
        while instructions != 0
            && (self.random_reset != 0 || !(self.wired..=RANDOM_TOP).contains(&self.random))
        {
            self.step_random();
            instructions -= 1;
        }
        if instructions != 0 {
            let length = RANDOM_TOP + 1 - self.wired;
            let place = RANDOM_TOP - self.random + instructions % length;
            self.random = RANDOM_TOP - place % length;
        }
    }

    /// Clocks that can surely pass before the timer interrupt, at most 2^30.
    pub(crate) fn quiet_clocks(&self) -> u32 {
        // The timer has just fired when the two are equal.
        let steps = self.compare.wrapping_sub(self.count).wrapping_sub(1);
        steps.saturating_sub(1).min(1 << 29) * 2
    }

    /// Base address of the exception vectors (quirk 8).
    #[must_use]
    pub const fn vector_base(&self) -> u64 {
        if self.status & status::BEV != 0 {
            0xffff_ffff_bfc0_0200
        } else {
            0xffff_ffff_8000_0000
        }
    }

    /// Takes an exception (quirk 3) and returns the address of its handler.
    ///
    /// `pc` is the address of the instruction that faulted. `in_delay_slot`
    /// says that instruction is the delay slot of a branch. `coprocessor` is
    /// the unit number of a coprocessor-unusable exception and 0 otherwise.
    /// The caller sets `BadVAddr`, `Context`, `XContext` and `EntryHi` for
    /// address and translation exceptions before calling.
    pub fn enter(
        &mut self,
        exception: Exception,
        vector: Vector,
        pc: u64,
        in_delay_slot: bool,
        coprocessor: u32,
    ) -> u64 {
        let nested = self.status & status::EXL != 0;
        if !nested {
            if in_delay_slot {
                self.epc = pc.wrapping_sub(4);
                self.cause |= cause::BD;
            } else {
                self.epc = pc;
                self.cause &= !cause::BD;
            }
        }
        self.cause = (self.cause & !(cause::EXC_CODE | cause::CE))
            | (exception.code() << cause::EXC_CODE_SHIFT)
            | ((coprocessor & 3) << cause::CE_SHIFT);
        self.status |= status::EXL;
        let offset = if nested {
            Vector::General.offset()
        } else {
            vector.offset()
        };
        self.vector_base().wrapping_add(offset)
    }

    /// Returns from an exception: the address execution continues at.
    /// The caller also clears the link bit of the linked-load pair.
    pub fn eret(&mut self) -> u64 {
        if self.status & status::ERL != 0 {
            self.status &= !status::ERL;
            self.error_epc
        } else {
            self.status &= !status::EXL;
            self.epc
        }
    }

    /// Advances the timer by `clocks` pipeline clocks (quirk 4). Returns
    /// `true` when `Count` equalled `Compare` during the advance; the timer
    /// interrupt bit is then set in `Cause`.
    pub fn advance(&mut self, clocks: u32) -> bool {
        let total = u64::from(self.count_phase) + u64::from(clocks);
        let steps = (total >> 1) as u32;
        self.count_phase = total & 1 != 0;
        let distance = self.compare.wrapping_sub(self.count);
        self.count = self.count.wrapping_add(steps);
        let hit = distance != 0 && distance <= steps;
        if hit {
            self.cause |= cause::IP7;
        }
        hit
    }

    /// Whether an interrupt is taken now: enabled, not at exception or error
    /// level, and a pending line is unmasked.
    #[must_use]
    pub const fn interrupt_pending(&self) -> bool {
        self.status & (status::IE | status::EXL | status::ERL) == status::IE
            && (self.cause & self.status & cause::IP) != 0
    }

    /// Sets or clears one external interrupt line. `line` 0 to 4 are the
    /// five pins, `Cause.IP2` to `Cause.IP6`.
    pub fn set_line(&mut self, line: u32, asserted: bool) {
        let bit = 1 << (cause::IP_SHIFT + 2 + (line % 5));
        if asserted {
            self.cause |= bit;
        } else {
            self.cause &= !bit;
        }
    }

    /// Reads a register as a 64-bit move sees it. 32-bit registers are
    /// sign-extended. A reserved register returns the last value written to
    /// any register (`hardware-verified` \[3], tests `Unused COP0 Registers`).
    #[must_use]
    pub fn read(&self, register: Register) -> u64 {
        match register {
            Register::Index => extend(self.index),
            Register::Random => extend(self.random),
            Register::EntryLo0 => self.entry_lo0,
            Register::EntryLo1 => self.entry_lo1,
            Register::Context => self.context,
            Register::PageMask => extend(self.page_mask),
            Register::Wired => extend(self.wired),
            Register::BadVAddr => self.bad_vaddr,
            Register::Count => extend(self.count),
            Register::EntryHi => self.entry_hi,
            Register::Compare => extend(self.compare),
            Register::Status => extend(self.status),
            Register::Cause => extend(self.cause),
            Register::Epc => self.epc,
            Register::PrId => extend(self.prid),
            Register::Config => extend(self.config),
            Register::LlAddr => extend(self.ll_addr),
            Register::WatchLo => extend(self.watch_lo),
            Register::WatchHi => extend(self.watch_hi),
            Register::XContext => self.x_context,
            Register::ParityError => extend(self.parity_error),
            Register::TagLo => extend(self.tag_lo),
            Register::ErrorEpc => self.error_epc,
            Register::Reserved => self.latch,
            Register::CacheError | Register::TagHi => 0,
        }
    }

    /// Writes a register through its mask. A 32-bit move passes the
    /// sign-extended value; 32-bit registers keep the low half.
    pub fn write(&mut self, register: Register, value: u64) {
        let low = value as u32;
        self.latch = value;
        match register {
            Register::Index => self.index = low & INDEX_MASK,
            Register::EntryLo0 => self.entry_lo0 = value & ENTRY_LO_MASK,
            Register::EntryLo1 => self.entry_lo1 = value & ENTRY_LO_MASK,
            Register::Context => {
                self.context = (self.context & !CONTEXT_MASK) | (value & CONTEXT_MASK);
            }
            Register::PageMask => self.page_mask = low & PAGE_MASK_MASK,
            Register::Wired => {
                // The write still counts as an ordinary instruction for
                // `Random`, against the old bound.
                self.count_random();
                self.wired = low & WIRED_MASK;
                self.random_reset = 2;
            }
            Register::Count => self.count = low,
            Register::EntryHi => self.entry_hi = value & ENTRY_HI_MASK,
            Register::Compare => {
                self.compare = low;
                self.cause &= !cause::IP7;
            }
            Register::Status => {
                self.status = (self.status & status::TS) | (low & status::WRITE_MASK);
            }
            Register::Cause => {
                self.cause = (self.cause & !cause::SOFTWARE) | (low & cause::SOFTWARE);
            }
            Register::Epc => self.epc = value,
            Register::Config => {
                self.config = (self.config & !CONFIG_MASK) | (low & CONFIG_MASK);
            }
            Register::LlAddr => self.ll_addr = low,
            Register::WatchLo => self.watch_lo = low & WATCH_LO_MASK,
            Register::WatchHi => self.watch_hi = low & WATCH_HI_MASK,
            Register::XContext => {
                self.x_context = (self.x_context & !X_CONTEXT_MASK) | (value & X_CONTEXT_MASK);
            }
            Register::ParityError => self.parity_error = low & PARITY_ERROR_MASK,
            Register::TagLo => self.tag_lo = low & TAG_LO_MASK,
            Register::ErrorEpc => self.error_epc = value,
            Register::Random
            | Register::BadVAddr
            | Register::PrId
            | Register::CacheError
            | Register::TagHi
            | Register::Reserved => {}
        }
    }
}

pod_struct!(Cp0 {
    1 => index: u32, 2 => random: u32, 3 => entry_lo0: u64, 4 => entry_lo1: u64,
    5 => context: u64, 6 => page_mask: u32, 7 => wired: u32, 8 => bad_vaddr: u64,
    9 => count: u32, 10 => count_phase: bool, 11 => entry_hi: u64, 12 => compare: u32,
    13 => status: u32, 14 => cause: u32, 15 => epc: u64, 16 => prid: u32, 17 => config: u32,
    18 => ll_addr: u32, 19 => watch_lo: u32, 20 => watch_hi: u32, 21 => x_context: u64,
    22 => parity_error: u32, 23 => tag_lo: u32, 24 => error_epc: u64, 25 => latch: u64,
    26 => random_reset: u8,
});
