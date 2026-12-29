// SPDX-License-Identifier: MPL-2.0
//! Motorola MC6809 / MC6809E CPU execution engine, interrupt model, and `M689` savestate.

use crate::alu::{
    CC_E, CC_F, CC_I, CC_Z, adc8, add8, add16, asl8, asr8, branch_cond, clr8, com8, daa, dec8,
    inc8, lsr8, mul, neg8, rol8, ror8, sbc8, set_nz8, set_nzv0_8, set_nzv0_16, sign_extend_8, sub8,
    sub16, tst8,
};
use top_state::{ChunkId, MemBlock, StateError, Stateful, pod_enum, pod_struct};

/// Hardware vector addresses (big-endian 16-bit pointers in external memory) \[1]\[2].
pub const VEC_SWI3: u16 = 0xFFF2;
pub const VEC_SWI2: u16 = 0xFFF4;
pub const VEC_FIRQ: u16 = 0xFFF6;
pub const VEC_IRQ: u16 = 0xFFF8;
pub const VEC_SWI: u16 = 0xFFFA;
pub const VEC_NMI: u16 = 0xFFFC;
pub const VEC_RESET: u16 = 0xFFFE;

/// Maximum consecutive `0x10`/`0x11` prefix bytes consumed in a single `step`.
const MAX_PREFIX_CHAIN: u8 = 32;

/// External 16-bit address / 8-bit data bus connected to the MC6809.
pub trait M6809Bus {
    /// Read one byte from `addr` (consumes 1 E-clock bus cycle).
    fn read(&mut self, addr: u16) -> u8;

    /// Write `val` to `addr` (consumes 1 E-clock bus cycle).
    fn write(&mut self, addr: u16, val: u8);

    /// Internal/non-VMA E-clock cycle where the CPU does not perform a data
    /// transfer (MC6809 drives `$FFFF` on the address bus with `AVMA = 0`).
    fn internal_cycle(&mut self) {}
}

/// Silicon package variant selected by the host board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Variant {
    /// Motorola MC6809 (internal oscillator / `E` and `Q` outputs).
    Mc6809 = 0,
    /// Motorola MC6809E (external quadrature `E` and `Q` clock inputs).
    Mc6809E = 1,
}

pod_enum!(Variant: u8 { Mc6809 = 0, Mc6809E = 1 });

/// Static configuration supplied by the enclosing board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct M6809Config {
    pub variant: Variant,
}

impl M6809Config {
    /// Standard MC6809E configuration (used by Williams/Midway arcade sound boards).
    pub const MC6809E: Self = Self {
        variant: Variant::Mc6809E,
    };

    /// Standard MC6809 configuration.
    pub const MC6809: Self = Self {
        variant: Variant::Mc6809,
    };
}

/// CPU wait/execution state (`SYNC` / `CWAI`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum WaitState {
    /// Normal instruction execution.
    Running = 0,
    /// Halted by `SYNC`, waiting for any interrupt input (masked or unmasked).
    Sync = 1,
    /// Halted by `CWAI` with full state already stacked (`E = 1`), waiting for an unmasked interrupt.
    Cwai = 2,
}

pod_enum!(WaitState: u8 { Running = 0, Sync = 1, Cwai = 2 });

/// Encoded `BA`/`BS` bus status output pins \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BusStatus {
    /// `BA = 0, BS = 0`: normal execution.
    Normal,
    /// `BA = 0, BS = 1`: interrupt or reset vector acknowledge.
    InterruptAck,
    /// `BA = 1, BS = 0`: `SYNC` acknowledge.
    SyncAck,
    /// `BA = 1, BS = 1`: `HALT` / bus grant.
    HaltAck,
}

impl BusStatus {
    /// Returns `(ba, bs)` pin levels.
    #[must_use]
    pub const fn pins(self) -> (bool, bool) {
        match self {
            Self::Normal => (false, false),
            Self::InterruptAck => (false, true),
            Self::SyncAck => (true, false),
            Self::HaltAck => (true, true),
        }
    }
}

/// Programmer-visible MC6809 register snapshot for inspection and tests.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Registers {
    pub a: u8,
    pub b: u8,
    pub dp: u8,
    pub cc: u8,
    pub x: u16,
    pub y: u16,
    pub u: u16,
    pub s: u16,
    pub pc: u16,
}

impl Registers {
    /// Returns the 16-bit concatenated accumulator `D = (A << 8) | B`.
    #[must_use]
    pub const fn d(self) -> u16 {
        u16::from_be_bytes([self.a, self.b])
    }
}

/// Serializable scalar state of the MC6809 (`M689` v1, registered in `schemas/shared.lock`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "distinct physical MC6809 control and interrupt pin latches"
)]
pub struct M6809State {
    pub a: u8,
    pub b: u8,
    pub dp: u8,
    pub cc: u8,
    pub x: u16,
    pub y: u16,
    pub u: u16,
    pub s: u16,
    pub pc: u16,
    pub wait_state: WaitState,
    pub nmi_armed: bool,
    pub nmi_line: bool,
    pub nmi_pending: bool,
    pub irq_line: bool,
    pub firq_line: bool,
    pub halt_line: bool,
    pub reset_line: bool,
    pub reset_pending: bool,
    pub cycles: u64,
}

pod_struct!(M6809State {
    1 => a: u8,
    2 => b: u8,
    3 => dp: u8,
    4 => cc: u8,
    5 => x: u16,
    6 => y: u16,
    7 => u: u16,
    8 => s: u16,
    9 => pc: u16,
    10 => wait_state: WaitState,
    11 => nmi_armed: bool,
    12 => nmi_line: bool,
    13 => nmi_pending: bool,
    14 => irq_line: bool,
    15 => firq_line: bool,
    16 => halt_line: bool,
    17 => reset_line: bool,
    18 => reset_pending: bool,
    19 => cycles: u64,
});

impl M6809State {
    /// Deterministic power-on state (pending reset vector fetch, `DP = 0`, `F = I = 1`).
    pub const POWER_ON: Self = Self {
        a: 0,
        b: 0,
        dp: 0,
        cc: CC_F | CC_I,
        x: 0,
        y: 0,
        u: 0,
        s: 0,
        pc: 0,
        wait_state: WaitState::Running,
        nmi_armed: false,
        nmi_line: false,
        nmi_pending: false,
        irq_line: false,
        firq_line: false,
        halt_line: false,
        reset_line: false,
        reset_pending: true,
        cycles: 0,
    };

    #[inline]
    pub(crate) const fn d(&self) -> u16 {
        u16::from_be_bytes([self.a, self.b])
    }

    #[inline]
    pub(crate) fn set_d(&mut self, val: u16) {
        let [hi, lo] = val.to_be_bytes();
        self.a = hi;
        self.b = lo;
    }
}

/// Motorola MC6809 / MC6809E CPU instance.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct M6809 {
    pub(crate) st: M6809State,
    cfg: M6809Config,
}

impl M6809 {
    /// Creates a powered-on MC6809 / MC6809E ready to fetch its reset vector.
    #[must_use]
    pub const fn power_on(cfg: M6809Config) -> Self {
        Self {
            st: M6809State::POWER_ON,
            cfg,
        }
    }

    /// Immediately resets internal control latches and loads `PC` from `$FFFE:$FFFF`.
    /// Returns the number of E-clock cycles consumed by the reset vector sequence (4 cycles).
    pub fn reset(&mut self, bus: &mut impl M6809Bus) -> u32 {
        self.apply_reset_latches();
        self.st.reset_line = false;
        self.st.reset_pending = false;
        let before = self.st.cycles;
        self.internal(bus, 2);
        self.st.pc = self.read16(bus, VEC_RESET);
        self.elapsed_since(before)
    }

    /// Asserts or releases the active-low `/RESET` input (`asserted = true` holds CPU in reset).
    pub fn set_reset(&mut self, asserted: bool) {
        self.st.reset_line = asserted;
        if asserted {
            self.apply_reset_latches();
            self.st.reset_pending = true;
        }
    }

    /// Asserts or releases the active-low `/HALT` input.
    pub fn set_halt(&mut self, asserted: bool) {
        self.st.halt_line = asserted;
    }

    /// Sets the level-triggered `/IRQ` input (`asserted = true` means pin low / active).
    pub fn set_irq(&mut self, asserted: bool) {
        self.st.irq_line = asserted;
    }

    /// Sets the level-triggered `/FIRQ` input (`asserted = true` means pin low / active).
    pub fn set_firq(&mut self, asserted: bool) {
        self.st.firq_line = asserted;
    }

    /// Sets the negative-edge-triggered `/NMI` input (`asserted = true` means pin low).
    ///
    /// A `false -> true` transition latches a pending NMI only when `S` has
    /// been loaded at least once since reset (`nmi_armed == true`) \[1]\[2].
    pub fn set_nmi(&mut self, asserted: bool) {
        if asserted && !self.st.nmi_line && self.st.nmi_armed {
            self.st.nmi_pending = true;
        }
        self.st.nmi_line = asserted;
    }

    /// Returns current programmer-visible register values.
    #[must_use]
    pub const fn registers(&self) -> Registers {
        Registers {
            a: self.st.a,
            b: self.st.b,
            dp: self.st.dp,
            cc: self.st.cc,
            x: self.st.x,
            y: self.st.y,
            u: self.st.u,
            s: self.st.s,
            pc: self.st.pc,
        }
    }

    /// Returns a reference to the full scalar state.
    #[must_use]
    pub const fn state(&self) -> &M6809State {
        &self.st
    }

    /// Returns a mutable reference to registers for test setup / debugger edits.
    pub fn set_registers(&mut self, regs: Registers) {
        self.st.a = regs.a;
        self.st.b = regs.b;
        self.st.dp = regs.dp;
        self.st.cc = regs.cc;
        self.st.x = regs.x;
        self.st.y = regs.y;
        self.st.u = regs.u;
        self.st.s = regs.s;
        self.st.pc = regs.pc;
    }

    /// Returns whether NMI is armed (i.e. `S` has been loaded since reset).
    #[must_use]
    pub const fn nmi_armed(&self) -> bool {
        self.st.nmi_armed
    }

    /// Returns the current wait state (`Running`, `Sync`, or `Cwai`).
    #[must_use]
    pub const fn wait_state(&self) -> WaitState {
        self.st.wait_state
    }

    /// Returns the current `BA`/`BS` bus status encoding.
    #[must_use]
    pub const fn bus_status(&self) -> BusStatus {
        if self.st.halt_line && !self.st.reset_line {
            BusStatus::HaltAck
        } else if matches!(self.st.wait_state, WaitState::Sync) {
            BusStatus::SyncAck
        } else if self.st.reset_pending && !self.st.reset_line {
            BusStatus::InterruptAck
        } else {
            BusStatus::Normal
        }
    }

    /// Total E-clock cycles executed since power-on.
    #[must_use]
    pub const fn cycles(&self) -> u64 {
        self.st.cycles
    }

    /// Executes one instruction, interrupt entry, reset release, or single-cycle
    /// wait/halt tick. Returns the exact number of E-clock cycles consumed.
    pub fn step(&mut self, bus: &mut impl M6809Bus) -> u32 {
        let before = self.st.cycles;

        // 1. Hardware RESET pin held asserted: consume 1 idle cycle.
        if self.st.reset_line {
            self.internal(bus, 1);
            return self.elapsed_since(before);
        }

        // 2. Pending RESET release vector fetch ($FFFE:$FFFF).
        if self.st.reset_pending {
            self.st.reset_pending = false;
            self.internal(bus, 2);
            self.st.pc = self.read16(bus, VEC_RESET);
            return self.elapsed_since(before);
        }

        // 3. Hardware HALT pin asserted: bus granted, no execution or IRQ ack.
        if self.st.halt_line {
            self.internal(bus, 1);
            return self.elapsed_since(before);
        }

        // 4. CWAI wait state: wakes only on an unmasked interrupt (state already stacked).
        if self.st.wait_state == WaitState::Cwai {
            if self.st.nmi_pending {
                self.st.nmi_pending = false;
                self.st.wait_state = WaitState::Running;
                self.st.cc |= CC_F | CC_I;
                self.internal(bus, 1);
                self.st.pc = self.read16(bus, VEC_NMI);
                return self.elapsed_since(before);
            }
            if self.st.firq_line && (self.st.cc & CC_F) == 0 {
                self.st.wait_state = WaitState::Running;
                self.st.cc |= CC_F | CC_I;
                self.internal(bus, 1);
                self.st.pc = self.read16(bus, VEC_FIRQ);
                return self.elapsed_since(before);
            }
            if self.st.irq_line && (self.st.cc & CC_I) == 0 {
                self.st.wait_state = WaitState::Running;
                self.st.cc |= CC_I;
                self.internal(bus, 1);
                self.st.pc = self.read16(bus, VEC_IRQ);
                return self.elapsed_since(before);
            }
            self.internal(bus, 1);
            return self.elapsed_since(before);
        }

        // 5. SYNC wait state: wakes on ANY interrupt input (even if masked).
        if self.st.wait_state == WaitState::Sync {
            let any_irq = self.st.nmi_pending || self.st.firq_line || self.st.irq_line;
            if !any_irq {
                self.internal(bus, 1);
                return self.elapsed_since(before);
            }
            self.st.wait_state = WaitState::Running;
            // If an unmasked interrupt is active, take it immediately; otherwise resume inline.
            if self.service_pending_interrupt(bus) {
                return self.elapsed_since(before);
            }
            self.internal(bus, 2);
            return self.elapsed_since(before);
        }

        // 6. Normal boundary interrupt check: NMI > FIRQ > IRQ.
        if self.service_pending_interrupt(bus) {
            return self.elapsed_since(before);
        }

        // 7. Fetch and execute one instruction (Page 0, Page 2 0x10, or Page 3 0x11).
        let op = self.fetch8(bus);
        match op {
            0x10 | 0x11 => self.exec_prefixed(bus, op),
            _ => self.exec_page0(bus, op),
        }

        self.elapsed_since(before)
    }

    #[inline]
    fn elapsed_since(&self, before: u64) -> u32 {
        let diff = self.st.cycles.wrapping_sub(before);
        let [b0, b1, b2, b3, ..] = diff.to_le_bytes();
        u32::from_le_bytes([b0, b1, b2, b3])
    }

    fn apply_reset_latches(&mut self) {
        self.st.dp = 0;
        self.st.cc |= CC_F | CC_I;
        self.st.wait_state = WaitState::Running;
        self.st.nmi_armed = false;
        self.st.nmi_pending = false;
    }

    /// Checks and services the highest-priority unmasked hardware interrupt.
    /// Returns `true` if an interrupt was taken.
    fn service_pending_interrupt(&mut self, bus: &mut impl M6809Bus) -> bool {
        if self.st.nmi_pending {
            self.st.nmi_pending = false;
            self.enter_full_interrupt(bus, VEC_NMI, CC_F | CC_I);
            return true;
        }
        if self.st.firq_line && (self.st.cc & CC_F) == 0 {
            self.enter_fast_interrupt(bus, VEC_FIRQ);
            return true;
        }
        if self.st.irq_line && (self.st.cc & CC_I) == 0 {
            self.enter_full_interrupt(bus, VEC_IRQ, CC_I);
            return true;
        }
        false
    }

    /// Full hardware interrupt entry (`NMI`, `IRQ`): 19 cycles total.
    fn enter_full_interrupt(&mut self, bus: &mut impl M6809Bus, vector: u16, mask_bits: u8) {
        self.internal(bus, 2);
        self.st.cc |= CC_E;
        self.push_full_state(bus);
        self.st.cc |= mask_bits;
        self.internal(bus, 2);
        self.st.pc = self.read16(bus, vector);
        self.internal(bus, 1);
    }

    /// Fast hardware interrupt entry (`FIRQ`): 10 cycles total.
    fn enter_fast_interrupt(&mut self, bus: &mut impl M6809Bus, vector: u16) {
        self.internal(bus, 2);
        self.st.cc &= !CC_E;
        self.push_s16(bus, self.st.pc);
        self.push_s8(bus, self.st.cc);
        self.st.cc |= CC_F | CC_I;
        self.internal(bus, 2);
        self.st.pc = self.read16(bus, vector);
        self.internal(bus, 1);
    }

    /// Software interrupt entry (`SWI`, `SWI2`, `SWI3`): 18 cycles after opcode fetch(es)
    /// (19 total for `SWI`, 20 total for `SWI2`/`SWI3`).
    fn enter_swi(&mut self, bus: &mut impl M6809Bus, vector: u16, mask_bits: u8) {
        self.internal(bus, 3);
        self.st.cc |= CC_E;
        self.push_full_state(bus);
        self.st.cc |= mask_bits;
        self.st.pc = self.read16(bus, vector);
        self.internal(bus, 1);
    }

    /// Pushes all 12 bytes of CPU state onto `S`: `PC, U, Y, X, DP, B, A, CC`.
    fn push_full_state(&mut self, bus: &mut impl M6809Bus) {
        self.push_s16(bus, self.st.pc);
        self.push_s16(bus, self.st.u);
        self.push_s16(bus, self.st.y);
        self.push_s16(bus, self.st.x);
        self.push_s8(bus, self.st.dp);
        self.push_s8(bus, self.st.b);
        self.push_s8(bus, self.st.a);
        self.push_s8(bus, self.st.cc);
    }

    // --- Bus & cycle accounting helpers ---

    #[inline]
    pub(crate) fn internal(&mut self, bus: &mut impl M6809Bus, count: u32) {
        for _ in 0..count {
            bus.internal_cycle();
        }
        self.st.cycles = self.st.cycles.wrapping_add(u64::from(count));
    }

    #[inline]
    pub(crate) fn read8(&mut self, bus: &mut impl M6809Bus, addr: u16) -> u8 {
        let v = bus.read(addr);
        self.st.cycles = self.st.cycles.wrapping_add(1);
        v
    }

    #[inline]
    pub(crate) fn write8(&mut self, bus: &mut impl M6809Bus, addr: u16, val: u8) {
        bus.write(addr, val);
        self.st.cycles = self.st.cycles.wrapping_add(1);
    }

    #[inline]
    pub(crate) fn read16(&mut self, bus: &mut impl M6809Bus, addr: u16) -> u16 {
        let hi = self.read8(bus, addr);
        let lo = self.read8(bus, addr.wrapping_add(1));
        u16::from_be_bytes([hi, lo])
    }

    #[inline]
    pub(crate) fn write16(&mut self, bus: &mut impl M6809Bus, addr: u16, val: u16) {
        let [hi, lo] = val.to_be_bytes();
        self.write8(bus, addr, hi);
        self.write8(bus, addr.wrapping_add(1), lo);
    }

    #[inline]
    pub(crate) fn fetch8(&mut self, bus: &mut impl M6809Bus) -> u8 {
        let pc = self.st.pc;
        self.st.pc = pc.wrapping_add(1);
        self.read8(bus, pc)
    }

    #[inline]
    pub(crate) fn fetch16(&mut self, bus: &mut impl M6809Bus) -> u16 {
        let hi = self.fetch8(bus);
        let lo = self.fetch8(bus);
        u16::from_be_bytes([hi, lo])
    }

    #[inline]
    fn ea_direct(&mut self, bus: &mut impl M6809Bus) -> u16 {
        let lo = self.fetch8(bus);
        self.internal(bus, 1);
        u16::from_be_bytes([self.st.dp, lo])
    }

    #[inline]
    fn ea_extended(&mut self, bus: &mut impl M6809Bus) -> u16 {
        let addr = self.fetch16(bus);
        self.internal(bus, 1);
        addr
    }

    #[inline]
    fn ea_indexed(&mut self, bus: &mut impl M6809Bus) -> u16 {
        let addr = self.resolve_indexed(bus);
        self.internal(bus, 1);
        addr
    }

    // --- Stack helpers (big-endian, pre-decrement push, post-increment pull) ---

    #[inline]
    fn push_s8(&mut self, bus: &mut impl M6809Bus, val: u8) {
        self.st.s = self.st.s.wrapping_sub(1);
        self.write8(bus, self.st.s, val);
    }

    #[inline]
    fn push_s16(&mut self, bus: &mut impl M6809Bus, val: u16) {
        let [hi, lo] = val.to_be_bytes();
        self.push_s8(bus, lo);
        self.push_s8(bus, hi);
    }

    #[inline]
    fn pull_s8(&mut self, bus: &mut impl M6809Bus) -> u8 {
        let v = self.read8(bus, self.st.s);
        self.st.s = self.st.s.wrapping_add(1);
        v
    }

    #[inline]
    fn pull_s16(&mut self, bus: &mut impl M6809Bus) -> u16 {
        let hi = self.pull_s8(bus);
        let lo = self.pull_s8(bus);
        u16::from_be_bytes([hi, lo])
    }

    #[inline]
    fn push_u8(&mut self, bus: &mut impl M6809Bus, val: u8) {
        self.st.u = self.st.u.wrapping_sub(1);
        self.write8(bus, self.st.u, val);
    }

    #[inline]
    fn push_u16(&mut self, bus: &mut impl M6809Bus, val: u16) {
        let [hi, lo] = val.to_be_bytes();
        self.push_u8(bus, lo);
        self.push_u8(bus, hi);
    }

    #[inline]
    fn pull_u8(&mut self, bus: &mut impl M6809Bus) -> u8 {
        let v = self.read8(bus, self.st.u);
        self.st.u = self.st.u.wrapping_add(1);
        v
    }

    #[inline]
    fn pull_u16(&mut self, bus: &mut impl M6809Bus) -> u16 {
        let hi = self.pull_u8(bus);
        let lo = self.pull_u8(bus);
        u16::from_be_bytes([hi, lo])
    }

    // --- TFR / EXG register bus model (MC6809 silicon 0xFF high-byte pull-up) ---

    fn read_tfr_reg(&self, code: u8) -> u16 {
        match code & 0x0F {
            0x0 => self.st.d(),
            0x1 => self.st.x,
            0x2 => self.st.y,
            0x3 => self.st.u,
            0x4 => self.st.s,
            0x5 => self.st.pc,
            0x8 => 0xFF00 | u16::from(self.st.a),
            0x9 => 0xFF00 | u16::from(self.st.b),
            0xA => 0xFF00 | u16::from(self.st.cc),
            0xB => 0xFF00 | u16::from(self.st.dp),
            _ => 0xFFFF,
        }
    }

    fn write_tfr_reg(&mut self, code: u8, val: u16) {
        match code & 0x0F {
            0x0 => self.st.set_d(val),
            0x1 => self.st.x = val,
            0x2 => self.st.y = val,
            0x3 => self.st.u = val,
            0x4 => {
                self.st.s = val;
                self.st.nmi_armed = true;
            }
            0x5 => self.st.pc = val,
            0x8 => self.st.a = val.to_be_bytes()[1],
            0x9 => self.st.b = val.to_be_bytes()[1],
            0xA => self.st.cc = val.to_be_bytes()[1],
            0xB => self.st.dp = val.to_be_bytes()[1],
            _ => {}
        }
    }

    // --- Unary memory / accumulator helper ---

    fn exec_unary_mem(&mut self, bus: &mut impl M6809Bus, subop: u8, addr: u16) {
        match subop {
            0x0 => {
                let v = self.read8(bus, addr);
                let r = neg8(&mut self.st.cc, v);
                self.internal(bus, 1);
                self.write8(bus, addr, r);
            }
            0x3 => {
                let v = self.read8(bus, addr);
                let r = com8(&mut self.st.cc, v);
                self.internal(bus, 1);
                self.write8(bus, addr, r);
            }
            0x4 => {
                let v = self.read8(bus, addr);
                let r = lsr8(&mut self.st.cc, v);
                self.internal(bus, 1);
                self.write8(bus, addr, r);
            }
            0x6 => {
                let v = self.read8(bus, addr);
                let r = ror8(&mut self.st.cc, v);
                self.internal(bus, 1);
                self.write8(bus, addr, r);
            }
            0x7 => {
                let v = self.read8(bus, addr);
                let r = asr8(&mut self.st.cc, v);
                self.internal(bus, 1);
                self.write8(bus, addr, r);
            }
            0x8 => {
                let v = self.read8(bus, addr);
                let r = asl8(&mut self.st.cc, v);
                self.internal(bus, 1);
                self.write8(bus, addr, r);
            }
            0x9 => {
                let v = self.read8(bus, addr);
                let r = rol8(&mut self.st.cc, v);
                self.internal(bus, 1);
                self.write8(bus, addr, r);
            }
            0xA => {
                let v = self.read8(bus, addr);
                let r = dec8(&mut self.st.cc, v);
                self.internal(bus, 1);
                self.write8(bus, addr, r);
            }
            0xC => {
                let v = self.read8(bus, addr);
                let r = inc8(&mut self.st.cc, v);
                self.internal(bus, 1);
                self.write8(bus, addr, r);
            }
            0xD => {
                let v = self.read8(bus, addr);
                tst8(&mut self.st.cc, v);
                self.internal(bus, 2);
            }
            0xE => {
                // JMP: EA already computed (including 1 internal cycle); no memory read.
                self.st.pc = addr;
            }
            0xF => {
                // Hardware CLR performs a read of the target address before writing 0 [2].
                let _ = self.read8(bus, addr);
                let r = clr8(&mut self.st.cc);
                self.internal(bus, 1);
                self.write8(bus, addr, r);
            }
            _ => {}
        }
    }

    fn exec_unary_reg(&mut self, subop: u8, is_b: bool) {
        let val = if is_b { self.st.b } else { self.st.a };
        let res = match subop {
            0x0 => Some(neg8(&mut self.st.cc, val)),
            0x3 => Some(com8(&mut self.st.cc, val)),
            0x4 => Some(lsr8(&mut self.st.cc, val)),
            0x6 => Some(ror8(&mut self.st.cc, val)),
            0x7 => Some(asr8(&mut self.st.cc, val)),
            0x8 => Some(asl8(&mut self.st.cc, val)),
            0x9 => Some(rol8(&mut self.st.cc, val)),
            0xA => Some(dec8(&mut self.st.cc, val)),
            0xC => Some(inc8(&mut self.st.cc, val)),
            0xD => {
                tst8(&mut self.st.cc, val);
                None
            }
            0xF => Some(clr8(&mut self.st.cc)),
            _ => None,
        };
        if let Some(r) = res {
            if is_b {
                self.st.b = r;
            } else {
                self.st.a = r;
            }
        }
    }

    // --- Page 0 execution ---

    #[allow(
        clippy::too_many_lines,
        reason = "complete 256-entry MC6809 page-0 opcode dispatch"
    )]
    fn exec_page0(&mut self, bus: &mut impl M6809Bus, op: u8) {
        match op {
            // Direct-page unary ops and JMP direct
            0x00 | 0x03 | 0x04 | 0x06..=0x0A | 0x0C..=0x0F => {
                let addr = self.ea_direct(bus);
                self.exec_unary_mem(bus, op & 0x0F, addr);
            }

            // SYNC
            0x13 => {
                self.internal(bus, 1);
                self.st.wait_state = WaitState::Sync;
            }
            // LBRA rel16 (5 cycles)
            0x16 => {
                let off = self.fetch16(bus);
                self.internal(bus, 2);
                self.st.pc = self.st.pc.wrapping_add(off);
            }
            // LBSR rel16 (9 cycles)
            0x17 => {
                let off = self.fetch16(bus);
                self.internal(bus, 4);
                self.push_s16(bus, self.st.pc);
                self.st.pc = self.st.pc.wrapping_add(off);
            }
            // DAA (2 cycles)
            0x19 => {
                self.internal(bus, 1);
                self.st.a = daa(&mut self.st.cc, self.st.a);
            }
            // ORCC #imm8 (3 cycles)
            0x1A => {
                let imm = self.fetch8(bus);
                self.internal(bus, 1);
                self.st.cc |= imm;
            }
            // ANDCC #imm8 (3 cycles)
            0x1C => {
                let imm = self.fetch8(bus);
                self.internal(bus, 1);
                self.st.cc &= imm;
            }
            // SEX (2 cycles)
            0x1D => {
                self.internal(bus, 1);
                self.st.a = if self.st.b & 0x80 != 0 { 0xFF } else { 0x00 };
                set_nz8(&mut self.st.cc, self.st.b);
            }
            // EXG r1, r2 (8 cycles)
            0x1E => {
                let pb = self.fetch8(bus);
                self.internal(bus, 6);
                let r1 = pb >> 4;
                let r2 = pb & 0x0F;
                let v1 = self.read_tfr_reg(r1);
                let v2 = self.read_tfr_reg(r2);
                self.write_tfr_reg(r1, v2);
                self.write_tfr_reg(r2, v1);
            }
            // TFR r1, r2 (6 cycles)
            0x1F => {
                let pb = self.fetch8(bus);
                self.internal(bus, 4);
                let v = self.read_tfr_reg(pb >> 4);
                self.write_tfr_reg(pb & 0x0F, v);
            }

            // Short conditional branches (all 3 cycles taken or not taken)
            0x20..=0x2F => {
                let off = sign_extend_8(self.fetch8(bus));
                self.internal(bus, 1);
                if branch_cond(self.st.cc, op) {
                    self.st.pc = self.st.pc.wrapping_add(off);
                }
            }

            // LEAX, LEAY, LEAS, LEAU (4 + extra cycles)
            0x30 => {
                let ea = self.resolve_indexed(bus);
                self.internal(bus, 2);
                self.st.x = ea;
                if ea == 0 {
                    self.st.cc |= CC_Z;
                } else {
                    self.st.cc &= !CC_Z;
                }
            }
            0x31 => {
                let ea = self.resolve_indexed(bus);
                self.internal(bus, 2);
                self.st.y = ea;
                if ea == 0 {
                    self.st.cc |= CC_Z;
                } else {
                    self.st.cc &= !CC_Z;
                }
            }
            0x32 => {
                let ea = self.resolve_indexed(bus);
                self.internal(bus, 2);
                self.st.s = ea;
                self.st.nmi_armed = true;
            }
            0x33 => {
                let ea = self.resolve_indexed(bus);
                self.internal(bus, 2);
                self.st.u = ea;
            }

            // PSHS, PULS, PSHU, PULU (5 + N cycles)
            0x34 => self.exec_pshs(bus),
            0x35 => self.exec_puls(bus),
            0x36 => self.exec_pshu(bus),
            0x37 => self.exec_pulu(bus),

            // RTS (5 cycles)
            0x39 => {
                self.internal(bus, 1);
                self.st.pc = self.pull_s16(bus);
                self.internal(bus, 1);
            }
            // ABX (3 cycles, unsigned B, no flags affected)
            0x3A => {
                self.internal(bus, 2);
                self.st.x = self.st.x.wrapping_add(u16::from(self.st.b));
            }
            // RTI (6 cycles if E=0, 15 cycles if E=1)
            0x3B => {
                self.internal(bus, 1);
                self.st.cc = self.pull_s8(bus);
                if self.st.cc & CC_E != 0 {
                    self.st.a = self.pull_s8(bus);
                    self.st.b = self.pull_s8(bus);
                    self.st.dp = self.pull_s8(bus);
                    self.st.x = self.pull_s16(bus);
                    self.st.y = self.pull_s16(bus);
                    self.st.u = self.pull_s16(bus);
                }
                self.st.pc = self.pull_s16(bus);
                self.internal(bus, 1);
            }
            // CWAI #imm8 (17 cycles to stack & wait + 3 cycles on wakeup = 20 cycles total)
            0x3C => {
                let imm = self.fetch8(bus);
                self.st.cc &= imm;
                self.st.cc |= CC_E;
                self.internal(bus, 3);
                self.push_full_state(bus);
                self.st.wait_state = WaitState::Cwai;
            }
            // MUL (11 cycles)
            0x3D => {
                self.internal(bus, 10);
                let prod = mul(&mut self.st.cc, self.st.a, self.st.b);
                self.st.set_d(prod);
            }
            // SWI (19 cycles)
            0x3F => self.enter_swi(bus, VEC_SWI, CC_F | CC_I),

            // Inherent A accumulator unary ops (2 cycles)
            0x40 | 0x43 | 0x44 | 0x46..=0x4A | 0x4C | 0x4D | 0x4F => {
                self.internal(bus, 1);
                self.exec_unary_reg(op & 0x0F, false);
            }
            // Inherent B accumulator unary ops (2 cycles)
            0x50 | 0x53 | 0x54 | 0x56..=0x5A | 0x5C | 0x5D | 0x5F => {
                self.internal(bus, 1);
                self.exec_unary_reg(op & 0x0F, true);
            }

            // Indexed unary ops and JMP indexed
            0x60 | 0x63 | 0x64 | 0x66..=0x6A | 0x6C..=0x6F => {
                let addr = self.ea_indexed(bus);
                self.exec_unary_mem(bus, op & 0x0F, addr);
            }
            // Extended unary ops and JMP extended
            0x70 | 0x73 | 0x74 | 0x76..=0x7A | 0x7C..=0x7F => {
                let addr = self.ea_extended(bus);
                self.exec_unary_mem(bus, op & 0x0F, addr);
            }

            // BSR rel8 (7 cycles)
            0x8D => {
                let off = sign_extend_8(self.fetch8(bus));
                self.internal(bus, 3);
                self.push_s16(bus, self.st.pc);
                self.st.pc = self.st.pc.wrapping_add(off);
            }
            // JSR direct (7 cycles), indexed (7+e cycles), extended (8 cycles)
            0x9D => {
                let addr = self.ea_direct(bus);
                self.internal(bus, 2);
                self.push_s16(bus, self.st.pc);
                self.st.pc = addr;
            }
            0xAD => {
                let addr = self.ea_indexed(bus);
                self.internal(bus, 2);
                self.push_s16(bus, self.st.pc);
                self.st.pc = addr;
            }
            0xBD => {
                let addr = self.ea_extended(bus);
                self.internal(bus, 2);
                self.push_s16(bus, self.st.pc);
                self.st.pc = addr;
            }

            // Group 1 (0x80..=0xBF): A-accumulator, SUBD, CMPX, LDX, STX
            0x80..=0xBF => self.exec_group1(bus, op),

            // Group 2 (0xC0..=0xFF): B-accumulator, ADDD, LDD, STD, LDU, STU
            0xC0..=0xFF => self.exec_group2(bus, op),

            // NOP (0x12) and unassigned base-page opcodes: deterministic 2-cycle NOP.
            _ => self.internal(bus, 1),
        }
    }

    fn exec_group1(&mut self, bus: &mut impl M6809Bus, op: u8) {
        let mode = (op >> 4) & 0x03; // 0=imm, 1=dir, 2=idx, 3=ext
        let col = op & 0x0F;

        // Invalid immediate stores (0x87, 0x8F)
        if mode == 0 && (col == 0x7 || col == 0xF) {
            self.internal(bus, 1);
            return;
        }

        match col {
            // 8-bit ALU/Load on A
            0x0 | 0x1 | 0x2 | 0x4 | 0x5 | 0x6 | 0x8 | 0x9 | 0xA | 0xB => {
                let v = self.read_op8(bus, mode);
                match col {
                    0x0 => self.st.a = sub8(&mut self.st.cc, self.st.a, v),
                    0x1 => {
                        let _ = sub8(&mut self.st.cc, self.st.a, v);
                    }
                    0x2 => self.st.a = sbc8(&mut self.st.cc, self.st.a, v),
                    0x4 => {
                        self.st.a &= v;
                        set_nzv0_8(&mut self.st.cc, self.st.a);
                    }
                    0x5 => set_nzv0_8(&mut self.st.cc, self.st.a & v),
                    0x6 => {
                        self.st.a = v;
                        set_nzv0_8(&mut self.st.cc, v);
                    }
                    0x8 => {
                        self.st.a ^= v;
                        set_nzv0_8(&mut self.st.cc, self.st.a);
                    }
                    0x9 => self.st.a = adc8(&mut self.st.cc, self.st.a, v),
                    0xA => {
                        self.st.a |= v;
                        set_nzv0_8(&mut self.st.cc, self.st.a);
                    }
                    0xB => self.st.a = add8(&mut self.st.cc, self.st.a, v),
                    _ => unreachable!(),
                }
            }
            // STA
            0x7 => {
                let addr = self.ea_mode(bus, mode);
                let v = self.st.a;
                set_nzv0_8(&mut self.st.cc, v);
                self.write8(bus, addr, v);
            }
            // SUBD (16-bit ALU: +1 internal cycle)
            0x3 => {
                let v = self.read_op16(bus, mode);
                self.internal(bus, 1);
                let d = self.st.d();
                let r = sub16(&mut self.st.cc, d, v);
                self.st.set_d(r);
            }
            // CMPX (16-bit ALU: +1 internal cycle)
            0xC => {
                let v = self.read_op16(bus, mode);
                self.internal(bus, 1);
                let _ = sub16(&mut self.st.cc, self.st.x, v);
            }
            // LDX
            0xE => {
                let v = self.read_op16(bus, mode);
                self.st.x = v;
                set_nzv0_16(&mut self.st.cc, v);
            }
            // STX
            0xF => {
                let addr = self.ea_mode(bus, mode);
                let v = self.st.x;
                set_nzv0_16(&mut self.st.cc, v);
                self.write16(bus, addr, v);
            }
            _ => unreachable!(),
        }
    }

    fn exec_group2(&mut self, bus: &mut impl M6809Bus, op: u8) {
        let mode = (op >> 4) & 0x03; // 0=imm, 1=dir, 2=idx, 3=ext
        let col = op & 0x0F;

        // Invalid immediate stores (0xC7, 0xCD, 0xCF)
        if mode == 0 && (col == 0x7 || col == 0xD || col == 0xF) {
            self.internal(bus, 1);
            return;
        }

        match col {
            // 8-bit ALU/Load on B
            0x0 | 0x1 | 0x2 | 0x4 | 0x5 | 0x6 | 0x8 | 0x9 | 0xA | 0xB => {
                let v = self.read_op8(bus, mode);
                match col {
                    0x0 => self.st.b = sub8(&mut self.st.cc, self.st.b, v),
                    0x1 => {
                        let _ = sub8(&mut self.st.cc, self.st.b, v);
                    }
                    0x2 => self.st.b = sbc8(&mut self.st.cc, self.st.b, v),
                    0x4 => {
                        self.st.b &= v;
                        set_nzv0_8(&mut self.st.cc, self.st.b);
                    }
                    0x5 => set_nzv0_8(&mut self.st.cc, self.st.b & v),
                    0x6 => {
                        self.st.b = v;
                        set_nzv0_8(&mut self.st.cc, v);
                    }
                    0x8 => {
                        self.st.b ^= v;
                        set_nzv0_8(&mut self.st.cc, self.st.b);
                    }
                    0x9 => self.st.b = adc8(&mut self.st.cc, self.st.b, v),
                    0xA => {
                        self.st.b |= v;
                        set_nzv0_8(&mut self.st.cc, self.st.b);
                    }
                    0xB => self.st.b = add8(&mut self.st.cc, self.st.b, v),
                    _ => unreachable!(),
                }
            }
            // STB
            0x7 => {
                let addr = self.ea_mode(bus, mode);
                let v = self.st.b;
                set_nzv0_8(&mut self.st.cc, v);
                self.write8(bus, addr, v);
            }
            // ADDD (16-bit ALU: +1 internal cycle)
            0x3 => {
                let v = self.read_op16(bus, mode);
                self.internal(bus, 1);
                let d = self.st.d();
                let r = add16(&mut self.st.cc, d, v);
                self.st.set_d(r);
            }
            // LDD
            0xC => {
                let v = self.read_op16(bus, mode);
                self.st.set_d(v);
                set_nzv0_16(&mut self.st.cc, v);
            }
            // STD
            0xD => {
                let addr = self.ea_mode(bus, mode);
                let v = self.st.d();
                set_nzv0_16(&mut self.st.cc, v);
                self.write16(bus, addr, v);
            }
            // LDU
            0xE => {
                let v = self.read_op16(bus, mode);
                self.st.u = v;
                set_nzv0_16(&mut self.st.cc, v);
            }
            // STU
            0xF => {
                let addr = self.ea_mode(bus, mode);
                let v = self.st.u;
                set_nzv0_16(&mut self.st.cc, v);
                self.write16(bus, addr, v);
            }
            _ => unreachable!(),
        }
    }

    // --- Page 2 (0x10) and Page 3 (0x11) execution ---

    fn exec_prefixed(&mut self, bus: &mut impl M6809Bus, first_prefix: u8) {
        let mut op = self.fetch8(bus);
        let mut chain = 1u8;
        while (op == 0x10 || op == 0x11) && chain < MAX_PREFIX_CHAIN {
            op = self.fetch8(bus);
            chain += 1;
        }
        if op == 0x10 || op == 0x11 {
            return;
        }

        if first_prefix == 0x10 {
            self.exec_page2(bus, op);
        } else {
            self.exec_page3(bus, op);
        }
    }

    fn exec_page2(&mut self, bus: &mut impl M6809Bus, op: u8) {
        match op {
            // Long conditional branches: 5 cycles not taken, 6 cycles taken.
            // (0x10 0x20 is undocumented LBRA, always taken -> 6 cycles.)
            0x20..=0x2F => {
                let off = self.fetch16(bus);
                self.internal(bus, 1);
                if branch_cond(self.st.cc, op) {
                    self.internal(bus, 1);
                    self.st.pc = self.st.pc.wrapping_add(off);
                }
            }
            // SWI2 (20 cycles; does not alter F or I)
            0x3F => self.enter_swi(bus, VEC_SWI2, 0),
            // CMPD (imm/dir/idx/ext: 5 / 7 / 7+e / 8 cycles)
            0x83 | 0x93 | 0xA3 | 0xB3 => {
                let mode = (op >> 4) & 0x03;
                let v = self.read_op16(bus, mode);
                self.internal(bus, 1);
                let d = self.st.d();
                let _ = sub16(&mut self.st.cc, d, v);
            }
            // CMPY (imm/dir/idx/ext: 5 / 7 / 7+e / 8 cycles)
            0x8C | 0x9C | 0xAC | 0xBC => {
                let mode = (op >> 4) & 0x03;
                let v = self.read_op16(bus, mode);
                self.internal(bus, 1);
                let _ = sub16(&mut self.st.cc, self.st.y, v);
            }
            // LDY (imm/dir/idx/ext: 4 / 6 / 6+e / 7 cycles)
            0x8E | 0x9E | 0xAE | 0xBE => {
                let mode = (op >> 4) & 0x03;
                let v = self.read_op16(bus, mode);
                self.st.y = v;
                set_nzv0_16(&mut self.st.cc, v);
            }
            // STY (dir/idx/ext: 6 / 6+e / 7 cycles)
            0x9F | 0xAF | 0xBF => {
                let mode = (op >> 4) & 0x03;
                let addr = self.ea_mode(bus, mode);
                let v = self.st.y;
                set_nzv0_16(&mut self.st.cc, v);
                self.write16(bus, addr, v);
            }
            // LDS (imm/dir/idx/ext: 4 / 6 / 6+e / 7 cycles; arms NMI!)
            0xCE | 0xDE | 0xEE | 0xFE => {
                let mode = (op >> 4) & 0x03;
                let v = self.read_op16(bus, mode);
                self.st.s = v;
                self.st.nmi_armed = true;
                set_nzv0_16(&mut self.st.cc, v);
            }
            // STS (dir/idx/ext: 6 / 6+e / 7 cycles)
            0xDF | 0xEF | 0xFF => {
                let mode = (op >> 4) & 0x03;
                let addr = self.ea_mode(bus, mode);
                let v = self.st.s;
                set_nzv0_16(&mut self.st.cc, v);
                self.write16(bus, addr, v);
            }
            // Unassigned page-2 opcodes fall through to page-0 (+1 prefix cycle already paid).
            _ => self.exec_page0(bus, op),
        }
    }

    fn exec_page3(&mut self, bus: &mut impl M6809Bus, op: u8) {
        match op {
            // SWI3 (20 cycles; does not alter F or I)
            0x3F => self.enter_swi(bus, VEC_SWI3, 0),
            // CMPU (imm/dir/idx/ext: 5 / 7 / 7+e / 8 cycles)
            0x83 | 0x93 | 0xA3 | 0xB3 => {
                let mode = (op >> 4) & 0x03;
                let v = self.read_op16(bus, mode);
                self.internal(bus, 1);
                let _ = sub16(&mut self.st.cc, self.st.u, v);
            }
            // CMPS (imm/dir/idx/ext: 5 / 7 / 7+e / 8 cycles)
            0x8C | 0x9C | 0xAC | 0xBC => {
                let mode = (op >> 4) & 0x03;
                let v = self.read_op16(bus, mode);
                self.internal(bus, 1);
                let _ = sub16(&mut self.st.cc, self.st.s, v);
            }
            // Unassigned page-3 opcodes fall through to page-0 (+1 prefix cycle already paid).
            _ => self.exec_page0(bus, op),
        }
    }

    // --- PSHS / PULS / PSHU / PULU (exact order & 5 + N cycle count) ---

    fn exec_pshs(&mut self, bus: &mut impl M6809Bus) {
        let mask = self.fetch8(bus);
        self.internal(bus, 3);
        if mask & 0x80 != 0 {
            self.push_s16(bus, self.st.pc);
        }
        if mask & 0x40 != 0 {
            self.push_s16(bus, self.st.u);
        }
        if mask & 0x20 != 0 {
            self.push_s16(bus, self.st.y);
        }
        if mask & 0x10 != 0 {
            self.push_s16(bus, self.st.x);
        }
        if mask & 0x08 != 0 {
            self.push_s8(bus, self.st.dp);
        }
        if mask & 0x04 != 0 {
            self.push_s8(bus, self.st.b);
        }
        if mask & 0x02 != 0 {
            self.push_s8(bus, self.st.a);
        }
        if mask & 0x01 != 0 {
            self.push_s8(bus, self.st.cc);
        }
    }

    fn exec_puls(&mut self, bus: &mut impl M6809Bus) {
        let mask = self.fetch8(bus);
        self.internal(bus, 3);
        if mask & 0x01 != 0 {
            self.st.cc = self.pull_s8(bus);
        }
        if mask & 0x02 != 0 {
            self.st.a = self.pull_s8(bus);
        }
        if mask & 0x04 != 0 {
            self.st.b = self.pull_s8(bus);
        }
        if mask & 0x08 != 0 {
            self.st.dp = self.pull_s8(bus);
        }
        if mask & 0x10 != 0 {
            self.st.x = self.pull_s16(bus);
        }
        if mask & 0x20 != 0 {
            self.st.y = self.pull_s16(bus);
        }
        if mask & 0x40 != 0 {
            self.st.u = self.pull_s16(bus);
        }
        if mask & 0x80 != 0 {
            self.st.pc = self.pull_s16(bus);
        }
    }

    fn exec_pshu(&mut self, bus: &mut impl M6809Bus) {
        let mask = self.fetch8(bus);
        self.internal(bus, 3);
        if mask & 0x80 != 0 {
            self.push_u16(bus, self.st.pc);
        }
        if mask & 0x40 != 0 {
            self.push_u16(bus, self.st.s);
        }
        if mask & 0x20 != 0 {
            self.push_u16(bus, self.st.y);
        }
        if mask & 0x10 != 0 {
            self.push_u16(bus, self.st.x);
        }
        if mask & 0x08 != 0 {
            self.push_u8(bus, self.st.dp);
        }
        if mask & 0x04 != 0 {
            self.push_u8(bus, self.st.b);
        }
        if mask & 0x02 != 0 {
            self.push_u8(bus, self.st.a);
        }
        if mask & 0x01 != 0 {
            self.push_u8(bus, self.st.cc);
        }
    }

    fn exec_pulu(&mut self, bus: &mut impl M6809Bus) {
        let mask = self.fetch8(bus);
        self.internal(bus, 3);
        if mask & 0x01 != 0 {
            self.st.cc = self.pull_u8(bus);
        }
        if mask & 0x02 != 0 {
            self.st.a = self.pull_u8(bus);
        }
        if mask & 0x04 != 0 {
            self.st.b = self.pull_u8(bus);
        }
        if mask & 0x08 != 0 {
            self.st.dp = self.pull_u8(bus);
        }
        if mask & 0x10 != 0 {
            self.st.x = self.pull_u16(bus);
        }
        if mask & 0x20 != 0 {
            self.st.y = self.pull_u16(bus);
        }
        if mask & 0x40 != 0 {
            self.st.s = self.pull_u16(bus);
            self.st.nmi_armed = true;
        }
        if mask & 0x80 != 0 {
            self.st.pc = self.pull_u16(bus);
        }
    }

    // --- Addressing-mode operand fetchers ---

    #[inline]
    fn ea_mode(&mut self, bus: &mut impl M6809Bus, mode: u8) -> u16 {
        match mode {
            1 => self.ea_direct(bus),
            2 => self.ea_indexed(bus),
            _ => self.ea_extended(bus),
        }
    }

    #[inline]
    fn read_op8(&mut self, bus: &mut impl M6809Bus, mode: u8) -> u8 {
        if mode == 0 {
            self.fetch8(bus)
        } else {
            let addr = self.ea_mode(bus, mode);
            self.read8(bus, addr)
        }
    }

    #[inline]
    fn read_op16(&mut self, bus: &mut impl M6809Bus, mode: u8) -> u16 {
        if mode == 0 {
            self.fetch16(bus)
        } else {
            let addr = self.ea_mode(bus, mode);
            self.read16(bus, addr)
        }
    }
}

impl Stateful for M6809 {
    type Scalars = M6809State;
    type Config = M6809Config;

    const CHUNK: ChunkId = *b"M689";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &self.cfg
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.st;
    }

    fn load_scalars(&mut self, src: &Self::Scalars) {
        self.st = *src;
    }

    fn validate(scalars: &Self::Scalars, _config: &Self::Config) -> Result<(), StateError> {
        if scalars.nmi_pending && !scalars.nmi_armed {
            return Err(StateError::InvalidScalar);
        }
        if scalars.reset_line
            && (scalars.wait_state != WaitState::Running
                || scalars.nmi_armed
                || scalars.nmi_pending
                || !scalars.reset_pending)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}
}
