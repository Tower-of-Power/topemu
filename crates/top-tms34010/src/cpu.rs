// SPDX-License-Identifier: MPL-2.0
//! TMS34010 CPU core, instruction decoder/executor, bit-field memory unit,
//! on-chip I/O registers, CRT scanline timing, host interface, and `Stateful`.

use crate::alu::{
    add_with_carry, add_xy_raw, eval_cond, field_signed, field_width, flags_nz, flags_nz_clear_v,
    flags_xy, flags_z, op_abs, op_cpw, op_lmo, op_rl, op_sext, op_sla, op_sll, op_sra, op_srl,
    op_zext, sub_with_borrow, sub_xy_raw,
};
use crate::bus::{AccessKind, Tms34010Bus};
use crate::gfx::xy_to_linear;
use crate::regs::{
    CONTROL_CD, CONTROL_RM_MASK, CONTROL_RR, DPYCTL_DUDATE_MASK, DPYCTL_ORG, DPYCTL_SRE,
    HSTCTLH_CF, HSTCTLH_HLT, HSTCTLH_INCR, HSTCTLH_INCW, HSTCTLH_MASK, HSTCTLH_NMI, HSTCTLH_NMIM,
    HSTCTLL_CPU_MASK, HSTCTLL_HOST_MASK, HSTCTLL_INTIN, HSTCTLL_INTOUT, HostReg, INT_DI, INT_HI,
    INT_MASK, INT_WV, INT_X1, INT_X2, INTPEND_SW_CLEARABLE, IO_BASE, IO_MASK, Interrupt, IoReg,
    ST_C, ST_IE, ST_MASK, ST_N, ST_PB, ST_V, ST_Z, b_reg, vector,
};
use crate::state::{
    Config, CoreState, GFX_STACK_MAX, GfxContinuation, GfxOpKind, Registers, State,
};
use alloc::vec::Vec;
use top_state::{MemBlock, StateError, Stateful};

/// Result of executing one [`Tms34010::step`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StepOutcome {
    /// Retired one instruction (or made progress on an interruptible graphics op).
    Instruction {
        opcode: u16,
        cycles: u32,
        cache_hit: bool,
    },
    /// Entered a hardware interrupt, reset, NMI, or illegal-opcode vector.
    Interrupt { kind: Interrupt, cycles: u32 },
    /// CPU is halted (`HSTCTLH.HLT = 1`).
    Halted { cycles: u32 },
}

/// Clean-room Texas Instruments TMS34010 Graphics System Processor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Tms34010 {
    pub(crate) state: CoreState,
    pub(crate) gfx_stack: Vec<GfxContinuation>,
}

impl Tms34010 {
    /// Create a newly reset TMS34010 with the supplied hardware strap `config`.
    #[must_use]
    pub const fn power_on(config: Config) -> Self {
        Self {
            state: CoreState::reset(config),
            gfx_stack: Vec::new(),
        }
    }

    /// Assert hardware reset, preserving static [`Config`].
    pub fn reset(&mut self) {
        self.state = CoreState::reset(self.state.config);
        self.gfx_stack.clear();
    }

    /// Read-only view of programmer-visible registers.
    #[must_use]
    pub const fn registers(&self) -> Registers {
        self.state.regs
    }

    /// Mutable reference to File A (`A0..A14`) for setup and synthetic tests.
    pub fn set_a(&mut self, index: usize, value: u32) {
        if index < 15 {
            self.state.regs.a[index] = value;
        } else if index == 15 {
            self.state.regs.sp = value;
        }
    }

    /// Mutable setter for File B (`B0..B14`) or `SP` (`15`).
    pub fn set_b(&mut self, index: usize, value: u32) {
        if index < 15 {
            self.state.regs.b[index] = value;
        } else if index == 15 {
            self.state.regs.sp = value;
        }
    }

    /// Set `PC` (aligned to a 16-bit word boundary).
    pub fn set_pc(&mut self, pc: u32) {
        self.state.regs.pc = pc & !0xF;
        self.state.reset_pending = false;
    }

    /// Set `ST` (masked to implemented bits).
    pub fn set_st(&mut self, st: u32) {
        self.state.regs.st = st & ST_MASK;
    }

    /// Cumulative `LOCALCLK` machine states executed since reset.
    #[must_use]
    pub const fn cycles(&self) -> u64 {
        self.state.cycles
    }

    /// Current value of an on-chip I/O register.
    #[must_use]
    pub const fn io_reg(&self, reg: IoReg) -> u16 {
        self.state.io[reg.index()]
    }

    /// Whether the CPU is currently halted (`HSTCTLH.HLT`).
    #[must_use]
    pub const fn is_halted(&self) -> bool {
        self.state.halted
    }

    /// State of the outgoing host interrupt signal (`HSTCTLL.INTOUT`, bit 7).
    #[must_use]
    pub const fn host_int_out(&self) -> bool {
        (self.state.io[IoReg::Hstctll.index()] & HSTCTLL_INTOUT) != 0
    }

    /// Number of suspended outer `ST.PB` graphics continuations currently on
    /// the nested interrupt stack.
    #[must_use]
    pub fn gfx_stack_len(&self) -> usize {
        self.gfx_stack.len()
    }

    /// Current DRAM refresh sub-period accumulator (in `LOCALCLK` states).
    #[must_use]
    pub const fn refresh_accum(&self) -> u16 {
        self.state.refresh_accum
    }

    /// Build a complete serializable [`State`] snapshot of the CPU.
    #[must_use]
    pub fn snapshot(&self) -> State {
        let mut out = State::reset(self.state.config);
        self.save_scalars(&mut out);
        out
    }

    /// Drive external level-sensitive `INT1` pin (wired to Midway DMA IRQ).
    pub fn set_int1(&mut self, asserted: bool) {
        self.state.int1_line = asserted;
        if asserted {
            self.state.io[IoReg::Intpend.index()] |= INT_X1;
        } else {
            self.state.io[IoReg::Intpend.index()] &= !INT_X1;
        }
    }

    /// Drive external level-sensitive `INT2` pin.
    pub fn set_int2(&mut self, asserted: bool) {
        self.state.int2_line = asserted;
        if asserted {
            self.state.io[IoReg::Intpend.index()] |= INT_X2;
        } else {
            self.state.io[IoReg::Intpend.index()] &= !INT_X2;
        }
    }

    /// Advance the CRT scanline counter (`VCOUNT`) by one scanline.
    ///
    /// Wraps from `VTOTAL` to `0`, reloads `DPYADR` from `DPYSTRT` on wrap,
    /// steps `DPYADR` by `DUDATE` (signed according to `DPYCTL.ORG`) during
    /// active lines when `DPYCTL.SRE` is set, and latches `INTPEND.DIP` when
    /// `VCOUNT == DPYINT`.
    pub fn advance_scanline(&mut self) {
        let vtotal = self.state.io[IoReg::Vtotal.index()];
        let vcount = self.state.io[IoReg::Vcount.index()];
        let next_v = if vcount >= vtotal { 0 } else { vcount + 1 };
        self.state.io[IoReg::Vcount.index()] = next_v;
        self.state.io[IoReg::Hcount.index()] = 0;

        let dpyctl = self.state.io[IoReg::Dpyctl.index()];
        if next_v == 0 {
            self.state.io[IoReg::Dpyadr.index()] = self.state.io[IoReg::Dpystrt.index()];
        } else if (dpyctl & DPYCTL_SRE) != 0 {
            let v_end_blank = self.state.io[IoReg::Veblnk.index()];
            let v_start_blank = self.state.io[IoReg::Vsblnk.index()];
            if next_v > v_end_blank && next_v <= v_start_blank {
                let dudate = dpyctl & DPYCTL_DUDATE_MASK;
                let adr = self.state.io[IoReg::Dpyadr.index()];
                // DPYCTL.ORG = 0: upper-left origin (increment); 1: lower-left (decrement).
                self.state.io[IoReg::Dpyadr.index()] = if (dpyctl & DPYCTL_ORG) != 0 {
                    adr.wrapping_sub(dudate)
                } else {
                    adr.wrapping_add(dudate)
                };
            }
        }

        if next_v == self.state.io[IoReg::Dpyint.index()] {
            self.state.io[IoReg::Intpend.index()] |= INT_DI;
        }
    }

    /// Advance the CRT horizontal video clock counter (`HCOUNT`) by `vclks`,
    /// calling [`Self::advance_scanline`] on each `HTOTAL + 1` rollover.
    pub fn advance_hcount(&mut self, vclks: u16) {
        let htotal = u32::from(self.state.io[IoReg::Htotal.index()]);
        let period = htotal + 1;
        let mut h = u32::from(self.state.io[IoReg::Hcount.index()]) + u32::from(vclks);
        while h >= period {
            h -= period;
            self.advance_scanline();
        }
        self.state.io[IoReg::Hcount.index()] = h as u16;
    }

    /// Host-side read of one of the TMS34010 host interface registers.
    pub fn host_read_reg(&mut self, bus: &mut impl Tms34010Bus, reg: HostReg) -> u16 {
        match reg {
            HostReg::Hstadrl => self.state.io[IoReg::Hstadrl.index()],
            HostReg::Hstadrh => self.state.io[IoReg::Hstadrh.index()],
            HostReg::Hstctl => {
                (self.state.io[IoReg::Hstctlh.index()] & 0xFF00)
                    | (self.state.io[IoReg::Hstctll.index()] & 0x00FF)
            }
            HostReg::Hstdata => {
                let addr = self.host_address();
                let data = self.read_word_internal(bus, addr, AccessKind::Data);
                self.state.io[IoReg::Hstdata.index()] = data;
                if (self.state.io[IoReg::Hstctlh.index()] & HSTCTLH_INCR) != 0 {
                    self.increment_host_address();
                }
                data
            }
        }
    }

    /// Host-side write of one of the TMS34010 host interface registers.
    pub fn host_write_reg(&mut self, bus: &mut impl Tms34010Bus, reg: HostReg, value: u16) {
        match reg {
            HostReg::Hstadrl => {
                self.state.io[IoReg::Hstadrl.index()] = value & 0xFFF0;
            }
            HostReg::Hstadrh => {
                self.state.io[IoReg::Hstadrh.index()] = value;
            }
            HostReg::Hstdata => {
                self.state.io[IoReg::Hstdata.index()] = value;
                let addr = self.host_address();
                self.write_word_internal(bus, addr, value, AccessKind::Data);
                if (self.state.io[IoReg::Hstctlh.index()] & HSTCTLH_INCW) != 0 {
                    self.increment_host_address();
                }
            }
            HostReg::Hstctl => {
                // Low byte: host updates INTIN (bit 3) and MSGIN (bits 2:0).
                let old_l = self.state.io[IoReg::Hstctll.index()];
                let new_l = (old_l & !HSTCTLL_HOST_MASK) | (value & HSTCTLL_HOST_MASK);
                self.state.io[IoReg::Hstctll.index()] = new_l;
                if (new_l & HSTCTLL_INTIN) != 0 {
                    self.state.io[IoReg::Intpend.index()] |= INT_HI;
                } else {
                    self.state.io[IoReg::Intpend.index()] &= !INT_HI;
                }

                // High byte: HLT, CF, LBL, INCR, INCW, NMIM, NMI.
                let new_h = value & HSTCTLH_MASK;
                if (new_h & HSTCTLH_CF) != 0 {
                    self.state.cache.flush();
                }
                self.state.halted = (new_h & HSTCTLH_HLT) != 0;
                if (new_h & HSTCTLH_NMI) != 0 {
                    self.state.nmi_pending = true;
                }
                // CF is a write-only flush strobe; store remaining control bits.
                self.state.io[IoReg::Hstctlh.index()] = new_h & !HSTCTLH_CF;
            }
        }
    }

    fn host_address(&self) -> u32 {
        (u32::from(self.state.io[IoReg::Hstadrh.index()]) << 16)
            | u32::from(self.state.io[IoReg::Hstadrl.index()] & 0xFFF0)
    }

    fn increment_host_address(&mut self) {
        let next = self.host_address().wrapping_add(0x10);
        self.state.io[IoReg::Hstadrl.index()] = (next as u16) & 0xFFF0;
        self.state.io[IoReg::Hstadrh.index()] = (next >> 16) as u16;
    }

    /// Execute one TMS34010 instruction, reset vector entry, or pending interrupt.
    pub fn step(&mut self, bus: &mut impl Tms34010Bus) -> StepOutcome {
        let start_cycles = self.state.cycles;

        if self.state.halted {
            self.advance_cycles(1);
            return StepOutcome::Halted { cycles: 1 };
        }

        // Handle pending reset vector fetch on first step after power_on/reset.
        if self.state.reset_pending {
            self.state.reset_pending = false;
            let vec_pc = self.read_u32_aligned(bus, vector::RESET, AccessKind::Data) & !0xF;
            self.state.regs.pc = vec_pc;
            self.state.regs.st = crate::regs::ST_RESET;
            self.advance_cycles(8);
            let cycles = (self.state.cycles - start_cycles) as u32;
            return StepOutcome::Interrupt {
                kind: Interrupt::Reset,
                cycles,
            };
        }

        // Check pending interrupts (NMI first, then prioritized maskable IRQs).
        if let Some(irq) = self.next_pending_interrupt() {
            self.enter_interrupt(bus, irq);
            let cycles = (self.state.cycles - start_cycles) as u32;
            return StepOutcome::Interrupt { kind: irq, cycles };
        }

        // Continue an un-preempted multi-pixel FILL/PIXBLT/LINE slice without
        // charging a redundant opcode fetch.
        if self.state.gfx.in_flight
            && (self.state.regs.st & ST_PB) != 0
            && self.state.gfx.kind != GfxOpKind::None
            && self.state.regs.pc == self.state.gfx.insn_pc
        {
            let opcode = self.continue_in_flight_gfx(bus);
            let cycles = (self.state.cycles - start_cycles) as u32;
            return StepOutcome::Instruction {
                opcode,
                cycles: cycles.max(1),
                cache_hit: true,
            };
        }

        // Fetch primary 16-bit opcode word via the 256-byte I-cache.
        let insn_pc = self.state.regs.pc;
        let (opcode, cache_hit) = self.fetch_word(bus);
        if let Some(irq) = self.execute_opcode(bus, opcode, insn_pc) {
            let cycles = (self.state.cycles - start_cycles) as u32;
            return StepOutcome::Interrupt { kind: irq, cycles };
        }

        let cycles = (self.state.cycles - start_cycles) as u32;
        StepOutcome::Instruction {
            opcode,
            cycles: cycles.max(1),
            cache_hit,
        }
    }

    /// Execute at least `budget` local machine states, returning total states consumed.
    pub fn run_cycles(&mut self, bus: &mut impl Tms34010Bus, budget: u32) -> u32 {
        let mut ran = 0u32;
        while ran < budget {
            let step_cycles = match self.step(bus) {
                StepOutcome::Instruction { cycles, .. }
                | StepOutcome::Interrupt { cycles, .. }
                | StepOutcome::Halted { cycles } => cycles,
            };
            ran = ran.saturating_add(step_cycles.max(1));
        }
        ran
    }

    // ------------------------------------------------------------------
    // Register file helpers
    // ------------------------------------------------------------------

    #[inline]
    pub(crate) fn read_reg(&self, file: u8, idx: usize) -> u32 {
        if idx == 15 {
            self.state.regs.sp
        } else if file == 0 {
            self.state.regs.a[idx]
        } else {
            self.state.regs.b[idx]
        }
    }

    #[inline]
    pub(crate) fn write_reg(&mut self, file: u8, idx: usize, value: u32) {
        if idx == 15 {
            self.state.regs.sp = value;
        } else if file == 0 {
            self.state.regs.a[idx] = value;
        } else {
            self.state.regs.b[idx] = value;
        }
    }

    // ------------------------------------------------------------------
    // Cycle accounting & DRAM refresh counter (`REFCNT`)
    // ------------------------------------------------------------------

    pub(crate) fn advance_cycles(&mut self, states: u32) {
        self.state.cycles = self.state.cycles.saturating_add(u64::from(states));
        // Advance REFCNT (bits 15:2) when DRAM refresh mode (CONTROL.RM) != 0,
        // accumulating in full u64 precision so large state deltas never truncate.
        let ctrl = self.state.io[IoReg::Control.index()];
        if (ctrl & CONTROL_RM_MASK) != 0 {
            let period: u64 = if (ctrl & CONTROL_RR) != 0 { 64 } else { 32 };
            let total = u64::from(self.state.refresh_accum) + u64::from(states);
            let ticks = total / period;
            let rem = (total % period) as u16;
            if ticks > 0 {
                let cur = self.state.io[IoReg::Refcnt.index()];
                let delta = ((ticks as u32).wrapping_mul(4)) as u16;
                self.state.io[IoReg::Refcnt.index()] = cur.wrapping_add(delta);
            }
            self.state.refresh_accum = rem;
        }
    }

    // ------------------------------------------------------------------
    // Instruction fetch (256-byte 4-segment LRU cache)
    // ------------------------------------------------------------------

    fn fetch_word(&mut self, bus: &mut impl Tms34010Bus) -> (u16, bool) {
        let pc = self.state.regs.pc & !0xF;
        self.state.regs.pc = pc.wrapping_add(0x10);
        // On-chip I/O register space (0xC000_0000..=0xC000_01FF) is intercepted
        // internally and never reaches the external bus or instruction cache.
        if (pc & IO_MASK) == IO_BASE {
            self.advance_cycles(1);
            let index = ((pc >> 4) & 0x1F) as usize;
            return (self.read_io_word(index), false);
        }
        let disabled = (self.state.io[IoReg::Control.index()] & CONTROL_CD) != 0;
        let (word, cycles, hit) = self.state.cache.fetch_word(bus, pc, disabled);
        self.advance_cycles(cycles);
        (word, hit)
    }

    fn fetch_u32(&mut self, bus: &mut impl Tms34010Bus) -> u32 {
        let (lo, _) = self.fetch_word(bus);
        let (hi, _) = self.fetch_word(bus);
        (u32::from(hi) << 16) | u32::from(lo)
    }

    // ------------------------------------------------------------------
    // Internal bus, I/O register space, and bit-field memory accesses
    // ------------------------------------------------------------------

    fn read_io_word(&self, index: usize) -> u16 {
        if (23..=26).contains(&index) {
            0
        } else {
            self.state.io[index]
        }
    }

    fn write_io_word(&mut self, index: usize, value: u16) {
        let Some(reg) = IoReg::from_index(index) else {
            return;
        };
        match reg {
            IoReg::Control => {
                // Writing CONTROL.CD = 1 disables and flushes the I-cache.
                if (value & CONTROL_CD) != 0 {
                    self.state.cache.flush();
                }
                self.state.io[index] = value;
            }
            IoReg::Hstadrl => {
                self.state.io[index] = value & 0xFFF0;
            }
            IoReg::Hstctll => {
                // CPU may only modify INTOUT (bit 7) and MSGOUT (bits 6:4).
                let old = self.state.io[index];
                self.state.io[index] = (old & !HSTCTLL_CPU_MASK) | (value & HSTCTLL_CPU_MASK);
            }
            IoReg::Hstctlh => {
                // CPU writing CF (bit 14) flushes the I-cache; host-owned bits
                // (HLT/NMI/etc.) are also updated if written via memory map.
                let masked = value & HSTCTLH_MASK;
                if (masked & HSTCTLH_CF) != 0 {
                    self.state.cache.flush();
                }
                self.state.halted = (masked & HSTCTLH_HLT) != 0;
                if (masked & HSTCTLH_NMI) != 0 {
                    self.state.nmi_pending = true;
                }
                self.state.io[index] = masked & !HSTCTLH_CF;
            }
            IoReg::Intenb => {
                self.state.io[index] = value & INT_MASK;
            }
            IoReg::Intpend => {
                // X1P, X2P, HIP are level-driven (read-only); DIP and WVP are
                // cleared by writing 0 and left unchanged by writing 1.
                let keep_mask = !INTPEND_SW_CLEARABLE | (value & INTPEND_SW_CLEARABLE);
                self.state.io[index] &= keep_mask;
            }
            _ => {
                self.state.io[index] = value;
            }
        }
    }

    pub(crate) fn read_word_internal(
        &mut self,
        bus: &mut impl Tms34010Bus,
        bit_addr: u32,
        kind: AccessKind,
    ) -> u16 {
        let aligned = bit_addr & !0xF;
        if (aligned & IO_MASK) == IO_BASE {
            self.advance_cycles(1);
            let index = ((aligned >> 4) & 0x1F) as usize;
            return self.read_io_word(index);
        }
        let val = if kind == AccessKind::Pixel && self.srt_enabled() {
            bus.to_shiftreg(aligned)
        } else {
            bus.read_word(aligned, kind)
        };
        let waits = bus.wait_states(aligned, kind);
        self.advance_cycles(2u32.saturating_add(waits));
        val
    }

    pub(crate) fn write_word_internal(
        &mut self,
        bus: &mut impl Tms34010Bus,
        bit_addr: u32,
        data: u16,
        kind: AccessKind,
    ) {
        let aligned = bit_addr & !0xF;
        if (aligned & IO_MASK) == IO_BASE {
            self.advance_cycles(1);
            let index = ((aligned >> 4) & 0x1F) as usize;
            self.write_io_word(index, data);
            return;
        }
        if kind == AccessKind::Pixel && self.srt_enabled() {
            bus.from_shiftreg(aligned, data);
        } else {
            bus.write_word(aligned, data, kind);
        }
        let waits = bus.wait_states(aligned, kind);
        self.advance_cycles(2u32.saturating_add(waits));
    }

    /// Read an aligned 32-bit little-endian word pair (stack/vectors).
    fn read_u32_aligned(
        &mut self,
        bus: &mut impl Tms34010Bus,
        bit_addr: u32,
        kind: AccessKind,
    ) -> u32 {
        let base = bit_addr & !0xF;
        let lo = self.read_word_internal(bus, base, kind);
        let hi = self.read_word_internal(bus, base.wrapping_add(0x10), kind);
        (u32::from(hi) << 16) | u32::from(lo)
    }

    /// Read a bit field (`1..=32` bits) at any bit address `0..=0xFFFF_FFFF`.
    pub(crate) fn read_field(
        &mut self,
        bus: &mut impl Tms34010Bus,
        bit_addr: u32,
        width: u32,
        sign_extend: bool,
        kind: AccessKind,
    ) -> u32 {
        let w = width.clamp(1, 32);
        let word0_addr = bit_addr & !0xF;
        let bit_off = bit_addr & 0xF;

        let w0 = self.read_word_internal(bus, word0_addr, kind);
        let mut raw = u64::from(w0 >> bit_off);
        let mut bits_read = 16 - bit_off;

        if bits_read < w {
            let w1 = self.read_word_internal(bus, word0_addr.wrapping_add(0x10), kind);
            raw |= u64::from(w1) << bits_read;
            bits_read += 16;
        }
        if bits_read < w {
            let w2 = self.read_word_internal(bus, word0_addr.wrapping_add(0x20), kind);
            raw |= u64::from(w2) << bits_read;
        }

        let mask = if w == 32 { u32::MAX } else { (1u32 << w) - 1 };
        let mut val = (raw as u32) & mask;
        if sign_extend && w < 32 {
            let shift = 32 - w;
            val = (((val << shift) as i32) >> shift) as u32;
        }
        val
    }

    /// Write a bit field (`1..=32` bits) at any bit address `0..=0xFFFF_FFFF`.
    ///
    /// Full 16-bit aligned words are written directly without a preceding read
    /// so write-only memory-mapped I/O ports never see spurious reads.
    pub(crate) fn write_field(
        &mut self,
        bus: &mut impl Tms34010Bus,
        bit_addr: u32,
        width: u32,
        value: u32,
        kind: AccessKind,
    ) {
        let mut remaining = width.clamp(1, 32);
        let mut cur_word_addr = bit_addr & !0xF;
        let mut bit_off = bit_addr & 0xF;
        let mut shifted_val = value;

        while remaining > 0 {
            let avail = 16 - bit_off;
            let count = remaining.min(avail);
            let chunk_mask = if count == 16 {
                0xFFFFu16
            } else {
                ((1u32 << count) - 1) as u16
            };
            let chunk = (shifted_val as u16) & chunk_mask;

            if bit_off == 0 && count == 16 {
                self.write_word_internal(bus, cur_word_addr, chunk, kind);
            } else {
                let old = self.read_word_internal(bus, cur_word_addr, kind);
                let positioned_mask = chunk_mask << bit_off;
                let merged = (old & !positioned_mask) | (chunk << bit_off);
                self.write_word_internal(bus, cur_word_addr, merged, kind);
            }

            shifted_val = if count >= 32 { 0 } else { shifted_val >> count };
            remaining -= count;
            bit_off = 0;
            cur_word_addr = cur_word_addr.wrapping_add(0x10);
        }
    }

    pub(crate) fn read_pixel_field(
        &mut self,
        bus: &mut impl Tms34010Bus,
        bit_addr: u32,
        width: u32,
    ) -> u32 {
        self.read_field(bus, bit_addr, width, false, AccessKind::Pixel)
    }

    pub(crate) fn write_pixel_field(
        &mut self,
        bus: &mut impl Tms34010Bus,
        bit_addr: u32,
        width: u32,
        value: u32,
    ) {
        self.write_field(bus, bit_addr, width, value, AccessKind::Pixel);
    }

    /// Direct shift-register-to-memory pixel write without issuing a spurious
    /// read (`to_shiftreg`) before `from_shiftreg`.
    ///
    /// On TMS34010 silicon (TI SPVU001A §8.5), VRAM shift-register-to-memory
    /// cycles transfer the entire shift register into the addressed VRAM row
    /// using a single write strobe; the pixel payload is masked to `width` bits
    /// and shifted to its word bit offset (tracked in `U-6451`).
    pub(crate) fn write_pixel_field_srt(
        &mut self,
        bus: &mut impl Tms34010Bus,
        bit_addr: u32,
        width: u32,
        value: u32,
    ) {
        let bit_off = bit_addr & 0xF;
        let mask = if width >= 16 {
            0xFFFFu16
        } else {
            ((1u32 << width) - 1) as u16
        };
        let shifted = ((value as u16) & mask).wrapping_shl(bit_off);
        self.write_word_internal(bus, bit_addr & !0xF, shifted, AccessKind::Pixel);
    }

    // ------------------------------------------------------------------
    // Stack & Interrupt handling
    // ------------------------------------------------------------------

    fn push_u32(&mut self, bus: &mut impl Tms34010Bus, value: u32) {
        let sp = self.state.regs.sp.wrapping_sub(0x20);
        self.state.regs.sp = sp;
        self.write_field(bus, sp, 32, value, AccessKind::Data);
    }

    fn pop_u32(&mut self, bus: &mut impl Tms34010Bus) -> u32 {
        let sp = self.state.regs.sp;
        let val = self.read_field(bus, sp, 32, false, AccessKind::Data);
        self.state.regs.sp = sp.wrapping_add(0x20);
        val
    }

    /// Hardware interrupt priority order per TI TMS34010 User's Guide Table 8-1:
    /// `NMI > HI > DI > WV > INT1 > INT2` (internal interrupts outrank external).
    #[must_use]
    fn next_pending_interrupt(&self) -> Option<Interrupt> {
        if self.state.nmi_pending {
            return Some(Interrupt::Nmi);
        }
        if (self.state.regs.st & ST_IE) == 0 {
            return None;
        }
        let active = self.state.io[IoReg::Intpend.index()] & self.state.io[IoReg::Intenb.index()];
        if (active & INT_HI) != 0 {
            Some(Interrupt::Host)
        } else if (active & INT_DI) != 0 {
            Some(Interrupt::Display)
        } else if (active & INT_WV) != 0 {
            Some(Interrupt::WindowViolation)
        } else if (active & INT_X1) != 0 {
            Some(Interrupt::Int1)
        } else if (active & INT_X2) != 0 {
            Some(Interrupt::Int2)
        } else {
            None
        }
    }

    fn enter_interrupt(&mut self, bus: &mut impl Tms34010Bus, irq: Interrupt) {
        let push_frame = match irq {
            Interrupt::Nmi => {
                self.state.nmi_pending = false;
                self.state.io[IoReg::Hstctlh.index()] &= !HSTCTLH_NMI;
                (self.state.io[IoReg::Hstctlh.index()] & HSTCTLH_NMIM) == 0
            }
            // Per TI TMS34010 User's Guide ("Software Interrupts"), TRAP 0
            // vectors to the reset vector without pushing PC/ST onto SP.
            Interrupt::Trap(0) => false,
            _ => true,
        };

        let old_st = self.state.regs.st;
        if push_frame {
            let old_pc = self.state.regs.pc;
            self.push_u32(bus, old_pc);
            self.push_u32(bus, old_st);

            // Preserve any active ST.PB graphics continuation on the nested
            // continuation stack so an ISR can execute its own FILL/PIXBLT/LINE
            // without overwriting the interrupted outer operation.
            if (old_st & ST_PB) != 0 && self.state.gfx.kind != GfxOpKind::None {
                let mut suspended = self.state.gfx;
                suspended.in_flight = false;
                self.gfx_stack.push(suspended);
                self.state.gfx = GfxContinuation::IDLE;
            }
        } else {
            self.state.gfx = GfxContinuation::IDLE;
            if matches!(irq, Interrupt::Trap(0)) {
                self.gfx_stack.clear();
            }
        }

        // Clear IE and PB upon entering the ISR.
        self.state.regs.st &= !(ST_IE | ST_PB);
        let vec_addr = irq.vector_address();
        let target = self.read_u32_aligned(bus, vec_addr, AccessKind::Data) & !0xF;
        self.state.regs.pc = target;
        self.advance_cycles(4);
    }

    // ------------------------------------------------------------------
    // Full TMS34010 Instruction Decoder & Executor
    // ------------------------------------------------------------------

    #[allow(clippy::too_many_lines)]
    fn execute_opcode(
        &mut self,
        bus: &mut impl Tms34010Bus,
        op: u16,
        insn_pc: u32,
    ) -> Option<Interrupt> {
        let top4 = op >> 12;
        match top4 {
            0x0 => self.exec_group0(bus, op, insn_pc),
            0x1 => {
                self.exec_group1(op);
                None
            }
            0x2 => {
                self.exec_group2(op);
                None
            }
            0x3 => self.exec_group3(bus, op),
            0x4 => {
                self.exec_group4(op);
                None
            }
            0x5 => {
                self.exec_group5(op);
                None
            }
            0x6 => {
                self.exec_group6(op);
                None
            }
            0x8..=0xB => self.exec_move_mem(bus, op),
            0xC => {
                self.exec_jump_cond(bus, op);
                None
            }
            0xD => self.exec_group_d(bus, op, insn_pc),
            0xE => self.exec_group_e(bus, op),
            0xF => {
                if ((op >> 9) & 7) == 7 {
                    self.enter_interrupt(bus, Interrupt::IllegalOpcode);
                    Some(Interrupt::IllegalOpcode)
                } else {
                    let _ = self.exec_pixt_or_drav(bus, op);
                    None
                }
            }
            _ => {
                self.enter_interrupt(bus, Interrupt::IllegalOpcode);
                Some(Interrupt::IllegalOpcode)
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    fn exec_group0(
        &mut self,
        bus: &mut impl Tms34010Bus,
        op: u16,
        insn_pc: u32,
    ) -> Option<Interrupt> {
        let file = ((op >> 4) & 1) as u8;
        let rd = (op & 0x0F) as usize;
        let upper = op & 0xFFE0;

        // Check SETF (bits 15:6 = 0000 01F1 01, i.e., 0x0540..=0x057F and 0x0740..=0x077F).
        if (op & 0xFDC0) == 0x0540 {
            let field = ((op >> 9) & 1) as u8;
            let fe_fs = u32::from(op & 0x003F);
            if field == 0 {
                self.state.regs.st = (self.state.regs.st & !0x003F) | fe_fs;
            } else {
                self.state.regs.st = (self.state.regs.st & !(0x003F << 6)) | (fe_fs << 6);
            }
            return None;
        }

        // Check TRAP N (`0000 1001 000N NNNN`: 0x0900..=0x091F)
        if (op & 0xFFE0) == 0x0900 {
            let n = (op & 0x1F) as u8;
            self.enter_interrupt(bus, Interrupt::Trap(n));
            return None;
        }

        // Check RETS N (`0000 1001 011N NNNN`: 0x0960..=0x097F)
        if (op & 0xFFE0) == 0x0960 {
            let n = u32::from(op & 0x1F);
            let ret_pc = self.pop_u32(bus) & !0xF;
            self.state.regs.sp = self.state.regs.sp.wrapping_add(n << 4);
            self.state.regs.pc = ret_pc;
            self.advance_cycles(2);
            return None;
        }

        match upper {
            // REV Rd
            0x0020 => {
                self.write_reg(file, rd, 0);
            }
            // EMU
            0x0100 if op == 0x0100 => {}
            // EXGPC Rd
            0x0120 => {
                let next_pc = self.state.regs.pc;
                let target = self.read_reg(file, rd) & !0xF;
                self.write_reg(file, rd, next_pc);
                self.state.regs.pc = target;
                self.advance_cycles(1);
            }
            // GETPC Rd
            0x0140 => {
                let next_pc = self.state.regs.pc;
                self.write_reg(file, rd, next_pc);
            }
            // JUMP Rs
            0x0160 => {
                let target = self.read_reg(file, rd) & !0xF;
                self.state.regs.pc = target;
                self.advance_cycles(1);
            }
            // GETST Rd
            0x0180 => {
                self.write_reg(file, rd, self.state.regs.st);
            }
            // PUTST Rs
            0x01A0 => {
                let val = self.read_reg(file, rd) & ST_MASK;
                self.state.regs.st = val;
            }
            // POPST
            0x01C0 if op == 0x01C0 => {
                let val = self.pop_u32(bus) & ST_MASK;
                self.state.regs.st = val;
            }
            // PUSHST
            0x01E0 if op == 0x01E0 => {
                let st = self.state.regs.st;
                self.push_u32(bus, st);
            }
            // NOP
            0x0300 if op == 0x0300 => {}
            // CLRC
            0x0320 if op == 0x0320 => {
                self.state.regs.st &= !ST_C;
            }
            // MOVB @SAddr, @DAddr
            0x0340 if op == 0x0340 => {
                let saddr = self.fetch_u32(bus);
                let daddr = self.fetch_u32(bus);
                let val = self.read_field(bus, saddr, 8, false, AccessKind::Data);
                self.write_field(bus, daddr, 8, val, AccessKind::Data);
            }
            // DINT
            0x0360 if op == 0x0360 => {
                self.state.regs.st &= !ST_IE;
            }
            // ABS Rd
            0x0380 => {
                let v = self.read_reg(file, rd);
                let (res, st) = op_abs(v, self.state.regs.st);
                self.write_reg(file, rd, res);
                self.state.regs.st = st;
            }
            // NEG Rd
            0x03A0 => {
                let v = self.read_reg(file, rd);
                let (res, st) = sub_with_borrow(0, v, false, self.state.regs.st);
                self.write_reg(file, rd, res);
                self.state.regs.st = st;
            }
            // NEGB Rd
            0x03C0 => {
                let v = self.read_reg(file, rd);
                let borrow_in = (self.state.regs.st & ST_C) != 0;
                let (res, st) = sub_with_borrow(0, v, borrow_in, self.state.regs.st);
                self.write_reg(file, rd, res);
                self.state.regs.st = st;
            }
            // NOT Rd
            0x03E0 => {
                let res = !self.read_reg(file, rd);
                self.write_reg(file, rd, res);
                self.state.regs.st = flags_z(self.state.regs.st, res == 0);
            }
            // SEXT Rd, 0 / 1
            0x0500 | 0x0700 => {
                let f = ((op >> 9) & 1) as u8;
                let w = field_width(self.state.regs.st, f);
                let v = self.read_reg(file, rd);
                let (res, st) = op_sext(v, w, self.state.regs.st);
                self.write_reg(file, rd, res);
                self.state.regs.st = st;
            }
            // ZEXT Rd, 0 / 1
            0x0520 | 0x0720 => {
                let f = ((op >> 9) & 1) as u8;
                let w = field_width(self.state.regs.st, f);
                let v = self.read_reg(file, rd);
                let (res, st) = op_zext(v, w, self.state.regs.st);
                self.write_reg(file, rd, res);
                self.state.regs.st = st;
            }
            // MOVE Rs, @DAddr, F
            0x0580 | 0x0780 => {
                let f = ((op >> 9) & 1) as u8;
                let w = field_width(self.state.regs.st, f);
                let daddr = self.fetch_u32(bus);
                let val = self.read_reg(file, rd);
                self.write_field(bus, daddr, w, val, AccessKind::Data);
            }
            // MOVE @SAddr, Rd, F
            0x05A0 | 0x07A0 => {
                let f = ((op >> 9) & 1) as u8;
                let w = field_width(self.state.regs.st, f);
                let signed = field_signed(self.state.regs.st, f);
                let saddr = self.fetch_u32(bus);
                let val = self.read_field(bus, saddr, w, signed, AccessKind::Data);
                self.write_reg(file, rd, val);
                self.state.regs.st = flags_nz_clear_v(self.state.regs.st, val);
            }
            // MOVE @SAddr, @DAddr, F
            0x05C0 | 0x07C0 if op.trailing_zeros() >= 5 => {
                let f = ((op >> 9) & 1) as u8;
                let w = field_width(self.state.regs.st, f);
                let saddr = self.fetch_u32(bus);
                let daddr = self.fetch_u32(bus);
                let val = self.read_field(bus, saddr, w, false, AccessKind::Data);
                self.write_field(bus, daddr, w, val, AccessKind::Data);
            }
            // MOVB Rs, @DAddr
            0x05E0 => {
                let daddr = self.fetch_u32(bus);
                let val = self.read_reg(file, rd);
                self.write_field(bus, daddr, 8, val, AccessKind::Data);
            }
            // MOVB @SAddr, Rd
            0x07E0 => {
                let saddr = self.fetch_u32(bus);
                let val = self.read_field(bus, saddr, 8, true, AccessKind::Data);
                self.write_reg(file, rd, val);
                self.state.regs.st = flags_nz_clear_v(self.state.regs.st, val);
            }
            // CALL Rs
            0x0920 => {
                let target = self.read_reg(file, rd) & !0xF;
                let ret_pc = self.state.regs.pc;
                self.push_u32(bus, ret_pc);
                self.state.regs.pc = target;
                self.advance_cycles(1);
            }
            // RETI
            0x0940 if op == 0x0940 => {
                let new_st = self.pop_u32(bus) & ST_MASK;
                let new_pc = self.pop_u32(bus) & !0xF;
                self.state.regs.st = new_st;
                self.state.regs.pc = new_pc;
                if (new_st & ST_PB) != 0 {
                    if let Some(suspended) = self.gfx_stack.pop() {
                        self.state.gfx = suspended;
                    }
                } else {
                    self.state.gfx = GfxContinuation::IDLE;
                }
                self.advance_cycles(2);
            }
            // MMTM Rd, RegList (bit 15 = R0 .. bit 0 = R15/SP, scanned R0 -> R15)
            0x0980 => {
                let (mask, _) = self.fetch_word(bus);
                let mut ptr = self.read_reg(file, rd);
                for r in 0..16usize {
                    if (mask & (0x8000u16 >> r)) != 0 {
                        ptr = ptr.wrapping_sub(0x20);
                        // If pointer register is in the list, store its updated value.
                        let val = if r == rd { ptr } else { self.read_reg(file, r) };
                        self.write_field(bus, ptr, 32, val, AccessKind::Data);
                    }
                }
                self.write_reg(file, rd, ptr);
            }
            // MMFM Rs, RegList (bit 0 = R0 .. bit 15 = R15/SP, scanned R15 -> R0)
            0x09A0 => {
                let (mask, _) = self.fetch_word(bus);
                let mut ptr = self.read_reg(file, rd);
                let mut ptr_overwritten = false;
                let mut r = 16usize;
                while r > 0 {
                    r -= 1;
                    if (mask & (1u16 << r)) != 0 {
                        let val = self.read_field(bus, ptr, 32, false, AccessKind::Data);
                        ptr = ptr.wrapping_add(0x20);
                        self.write_reg(file, r, val);
                        if r == rd {
                            ptr_overwritten = true;
                        }
                    }
                }
                if !ptr_overwritten {
                    self.write_reg(file, rd, ptr);
                }
            }
            // MOVI IW, Rd (16-bit signed immediate)
            0x09C0 => {
                let (iw, _) = self.fetch_word(bus);
                let val = i32::from(iw as i16) as u32;
                self.write_reg(file, rd, val);
                self.state.regs.st = flags_nz_clear_v(self.state.regs.st, val);
            }
            // MOVI IL, Rd (32-bit immediate)
            0x09E0 => {
                let val = self.fetch_u32(bus);
                self.write_reg(file, rd, val);
                self.state.regs.st = flags_nz_clear_v(self.state.regs.st, val);
            }
            // ADDI IW, Rd (16-bit signed immediate)
            0x0B00 => {
                let (iw, _) = self.fetch_word(bus);
                let imm = i32::from(iw as i16) as u32;
                let dst = self.read_reg(file, rd);
                let (res, st) = add_with_carry(dst, imm, false, self.state.regs.st);
                self.write_reg(file, rd, res);
                self.state.regs.st = st;
            }
            // ADDI IL, Rd (32-bit immediate)
            0x0B20 => {
                let imm = self.fetch_u32(bus);
                let dst = self.read_reg(file, rd);
                let (res, st) = add_with_carry(dst, imm, false, self.state.regs.st);
                self.write_reg(file, rd, res);
                self.state.regs.st = st;
            }
            // CMPI IW, Rd (16-bit immediate stored in 1's complement!)
            0x0B40 => {
                let (iw, _) = self.fetch_word(bus);
                let imm = i32::from((!iw) as i16) as u32;
                let dst = self.read_reg(file, rd);
                let (_, st) = sub_with_borrow(dst, imm, false, self.state.regs.st);
                self.state.regs.st = st;
            }
            // CMPI IL, Rd (32-bit immediate stored in 1's complement!)
            0x0B60 => {
                let il = self.fetch_u32(bus);
                let imm = !il;
                let dst = self.read_reg(file, rd);
                let (_, st) = sub_with_borrow(dst, imm, false, self.state.regs.st);
                self.state.regs.st = st;
            }
            // ANDI / ANDNI IL, Rd (Rd &= !IL)
            0x0B80 => {
                let il = self.fetch_u32(bus);
                let res = self.read_reg(file, rd) & !il;
                self.write_reg(file, rd, res);
                self.state.regs.st = flags_z(self.state.regs.st, res == 0);
            }
            // ORI IL, Rd
            0x0BA0 => {
                let il = self.fetch_u32(bus);
                let res = self.read_reg(file, rd) | il;
                self.write_reg(file, rd, res);
                self.state.regs.st = flags_z(self.state.regs.st, res == 0);
            }
            // XORI IL, Rd
            0x0BC0 => {
                let il = self.fetch_u32(bus);
                let res = self.read_reg(file, rd) ^ il;
                self.write_reg(file, rd, res);
                self.state.regs.st = flags_z(self.state.regs.st, res == 0);
            }
            // SUBI IW, Rd (16-bit immediate stored in 1's complement!)
            0x0BE0 => {
                let (iw, _) = self.fetch_word(bus);
                let imm = i32::from((!iw) as i16) as u32;
                let dst = self.read_reg(file, rd);
                let (res, st) = sub_with_borrow(dst, imm, false, self.state.regs.st);
                self.write_reg(file, rd, res);
                self.state.regs.st = st;
            }
            // SUBI IL, Rd (32-bit immediate stored in 1's complement!)
            0x0D00 => {
                let il = self.fetch_u32(bus);
                let imm = !il;
                let dst = self.read_reg(file, rd);
                let (res, st) = sub_with_borrow(dst, imm, false, self.state.regs.st);
                self.write_reg(file, rd, res);
                self.state.regs.st = st;
            }
            // CALLR disp16
            0x0D20 if op == 0x0D3F => {
                let (disp, _) = self.fetch_word(bus);
                let ret_pc = self.state.regs.pc;
                self.push_u32(bus, ret_pc);
                let delta = (i32::from(disp as i16) as u32) << 4;
                self.state.regs.pc = ret_pc.wrapping_add(delta);
                self.advance_cycles(1);
            }
            // CALLA addr32
            0x0D40 if op == 0x0D5F => {
                let target = self.fetch_u32(bus) & !0xF;
                let ret_pc = self.state.regs.pc;
                self.push_u32(bus, ret_pc);
                self.state.regs.pc = target;
                self.advance_cycles(1);
            }
            // EINT
            0x0D60 if op == 0x0D60 => {
                self.state.regs.st |= ST_IE;
            }
            // DSJ Rd, disp16
            0x0D80 => {
                let (disp, _) = self.fetch_word(bus);
                let next_val = self.read_reg(file, rd).wrapping_sub(1);
                self.write_reg(file, rd, next_val);
                if next_val != 0 {
                    let delta = (i32::from(disp as i16) as u32) << 4;
                    self.state.regs.pc = self.state.regs.pc.wrapping_add(delta);
                    self.advance_cycles(1);
                }
            }
            // DSJEQ Rd, disp16 (only decrements and jumps if ST.Z == 1)
            0x0DA0 => {
                let (disp, _) = self.fetch_word(bus);
                if (self.state.regs.st & ST_Z) != 0 {
                    let next_val = self.read_reg(file, rd).wrapping_sub(1);
                    self.write_reg(file, rd, next_val);
                    if next_val != 0 {
                        let delta = (i32::from(disp as i16) as u32) << 4;
                        self.state.regs.pc = self.state.regs.pc.wrapping_add(delta);
                        self.advance_cycles(1);
                    }
                }
            }
            // DSJNE Rd, disp16 (only decrements and jumps if ST.Z == 0)
            0x0DC0 => {
                let (disp, _) = self.fetch_word(bus);
                if (self.state.regs.st & ST_Z) == 0 {
                    let next_val = self.read_reg(file, rd).wrapping_sub(1);
                    self.write_reg(file, rd, next_val);
                    if next_val != 0 {
                        let delta = (i32::from(disp as i16) as u32) << 4;
                        self.state.regs.pc = self.state.regs.pc.wrapping_add(delta);
                        self.advance_cycles(1);
                    }
                }
            }
            // SETC
            0x0DE0 if op == 0x0DE0 => {
                self.state.regs.st |= ST_C;
            }
            // PIXBLT & FILL family (`0x0F00..=0x0FE0`)
            0x0F00 if op == 0x0F00 => {
                self.exec_pixblt_or_fill(bus, GfxOpKind::PixBltLL, insn_pc, op);
            }
            0x0F20 if op == 0x0F20 => {
                self.exec_pixblt_or_fill(bus, GfxOpKind::PixBltLXy, insn_pc, op);
            }
            0x0F40 if op == 0x0F40 => {
                self.exec_pixblt_or_fill(bus, GfxOpKind::PixBltXyL, insn_pc, op);
            }
            0x0F60 if op == 0x0F60 => {
                self.exec_pixblt_or_fill(bus, GfxOpKind::PixBltXyXy, insn_pc, op);
            }
            0x0F80 if op == 0x0F80 => {
                self.exec_pixblt_or_fill(bus, GfxOpKind::PixBltBL, insn_pc, op);
            }
            0x0FA0 if op == 0x0FA0 => {
                self.exec_pixblt_or_fill(bus, GfxOpKind::PixBltBXy, insn_pc, op);
            }
            0x0FC0 if op == 0x0FC0 => {
                self.exec_pixblt_or_fill(bus, GfxOpKind::FillL, insn_pc, op);
            }
            0x0FE0 if op == 0x0FE0 => {
                self.exec_pixblt_or_fill(bus, GfxOpKind::FillXy, insn_pc, op);
            }
            _ => {
                self.enter_interrupt(bus, Interrupt::IllegalOpcode);
                return Some(Interrupt::IllegalOpcode);
            }
        }
        None
    }

    /// `0x1xxx`: `ADDK`, `SUBK`, `MOVK`, `BTST K`.
    fn exec_group1(&mut self, op: u16) {
        let sub = (op >> 10) & 3;
        let k_raw = u32::from((op >> 5) & 0x1F);
        let k32 = if k_raw == 0 { 32 } else { k_raw };
        let file = ((op >> 4) & 1) as u8;
        let rd = (op & 0x0F) as usize;

        match sub {
            0 => {
                // ADDK K, Rd
                let dst = self.read_reg(file, rd);
                let (res, st) = add_with_carry(dst, k32, false, self.state.regs.st);
                self.write_reg(file, rd, res);
                self.state.regs.st = st;
            }
            1 => {
                // SUBK K, Rd
                let dst = self.read_reg(file, rd);
                let (res, st) = sub_with_borrow(dst, k32, false, self.state.regs.st);
                self.write_reg(file, rd, res);
                self.state.regs.st = st;
            }
            2 => {
                // MOVK K, Rd (status flags NOT affected!)
                self.write_reg(file, rd, k32);
            }
            _ => {
                // BTST K, Rd (K is 1's complemented in opcode: bit = !K & 31)
                let bit = (!k_raw) & 31;
                let dst = self.read_reg(file, rd);
                self.state.regs.st = flags_z(self.state.regs.st, (dst & (1u32 << bit)) == 0);
            }
        }
    }

    /// `0x2xxx`: constant shifts `SLA K`, `SLL K`, `SRA K`, `SRL K`.
    fn exec_group2(&mut self, op: u16) {
        let sub = (op >> 10) & 3;
        let k = u32::from((op >> 5) & 0x1F);
        let file = ((op >> 4) & 1) as u8;
        let rd = (op & 0x0F) as usize;
        let dst = self.read_reg(file, rd);

        let (res, st) = match sub {
            0 => op_sla(dst, k, self.state.regs.st),
            1 => op_sll(dst, k, self.state.regs.st),
            // SRA K / SRL K store K in 2's complement: count = (32 - K) & 31.
            2 => op_sra(dst, (32 - k) & 31, self.state.regs.st),
            _ => op_srl(dst, (32 - k) & 31, self.state.regs.st),
        };
        self.write_reg(file, rd, res);
        self.state.regs.st = st;
        if k != 0 {
            self.advance_cycles(1);
        }
    }

    /// `0x3xxx`: `RL K` (`0x3000..=0x33FF`) and `DSJS` (`0x3800..=0x3FFF`).
    fn exec_group3(&mut self, bus: &mut impl Tms34010Bus, op: u16) -> Option<Interrupt> {
        let file = ((op >> 4) & 1) as u8;
        let rd = (op & 0x0F) as usize;
        if (op & 0xFC00) == 0x3000 {
            let k = u32::from((op >> 5) & 0x1F);
            let dst = self.read_reg(file, rd);
            let (res, st) = op_rl(dst, k, self.state.regs.st);
            self.write_reg(file, rd, res);
            self.state.regs.st = st;
            None
        } else if (op & 0xF800) == 0x3800 {
            // DSJS Rd, disp5 (`0011 1 D KKKKK R DDDD`)
            let backward = (op & 0x0400) != 0;
            let k = u32::from((op >> 5) & 0x1F);
            let next_val = self.read_reg(file, rd).wrapping_sub(1);
            self.write_reg(file, rd, next_val);
            if next_val != 0 {
                let delta = k << 4;
                if backward {
                    self.state.regs.pc = self.state.regs.pc.wrapping_sub(delta);
                } else {
                    self.state.regs.pc = self.state.regs.pc.wrapping_add(delta);
                }
                self.advance_cycles(1);
            }
            None
        } else {
            self.enter_interrupt(bus, Interrupt::IllegalOpcode);
            Some(Interrupt::IllegalOpcode)
        }
    }

    /// `0x4xxx`: `ADD`, `ADDC`, `SUB`, `SUBB`, `CMP`, `BTST Rs`, `MOVE Rs, Rd`.
    fn exec_group4(&mut self, op: u16) {
        let sub = (op >> 9) & 7;
        let src_reg = ((op >> 5) & 0x0F) as usize;
        let file = ((op >> 4) & 1) as u8;
        let dst_reg = (op & 0x0F) as usize;

        match sub {
            0 => {
                // ADD Rs, Rd
                let s = self.read_reg(file, src_reg);
                let d = self.read_reg(file, dst_reg);
                let (res, st) = add_with_carry(d, s, false, self.state.regs.st);
                self.write_reg(file, dst_reg, res);
                self.state.regs.st = st;
            }
            1 => {
                // ADDC Rs, Rd
                let s = self.read_reg(file, src_reg);
                let d = self.read_reg(file, dst_reg);
                let cin = (self.state.regs.st & ST_C) != 0;
                let (res, st) = add_with_carry(d, s, cin, self.state.regs.st);
                self.write_reg(file, dst_reg, res);
                self.state.regs.st = st;
            }
            2 => {
                // SUB Rs, Rd
                let s = self.read_reg(file, src_reg);
                let d = self.read_reg(file, dst_reg);
                let (res, st) = sub_with_borrow(d, s, false, self.state.regs.st);
                self.write_reg(file, dst_reg, res);
                self.state.regs.st = st;
            }
            3 => {
                // SUBB Rs, Rd
                let s = self.read_reg(file, src_reg);
                let d = self.read_reg(file, dst_reg);
                let bin = (self.state.regs.st & ST_C) != 0;
                let (res, st) = sub_with_borrow(d, s, bin, self.state.regs.st);
                self.write_reg(file, dst_reg, res);
                self.state.regs.st = st;
            }
            4 => {
                // CMP Rs, Rd
                let s = self.read_reg(file, src_reg);
                let d = self.read_reg(file, dst_reg);
                let (_, st) = sub_with_borrow(d, s, false, self.state.regs.st);
                self.state.regs.st = st;
            }
            5 => {
                // BTST Rs, Rd (low 5 bits of Rs directly select bit 0..31)
                let bit = self.read_reg(file, src_reg) & 31;
                let d = self.read_reg(file, dst_reg);
                self.state.regs.st = flags_z(self.state.regs.st, (d & (1u32 << bit)) == 0);
            }
            6 => {
                // MOVE Rs, Rd (same file: R = 0 -> A->A, R = 1 -> B->B)
                let s = self.read_reg(file, src_reg);
                self.write_reg(file, dst_reg, s);
                self.state.regs.st = flags_nz_clear_v(self.state.regs.st, s);
            }
            _ => {
                // MOVE Rs, Rd (cross file: R = 0 -> A->B, R = 1 -> B->A)
                let s = self.read_reg(file, src_reg);
                self.write_reg(file ^ 1, dst_reg, s);
                self.state.regs.st = flags_nz_clear_v(self.state.regs.st, s);
            }
        }
    }

    /// `0x5xxx`: `AND`, `ANDN`, `OR`, `XOR`, `DIVS`, `DIVU`, `MPYS`, `MPYU`.
    fn exec_group5(&mut self, op: u16) {
        let sub = (op >> 9) & 7;
        let src_reg = ((op >> 5) & 0x0F) as usize;
        let file = ((op >> 4) & 1) as u8;
        let dst_reg = (op & 0x0F) as usize;

        let s = self.read_reg(file, src_reg);
        let d = self.read_reg(file, dst_reg);

        match sub {
            0 => {
                let res = d & s;
                self.write_reg(file, dst_reg, res);
                self.state.regs.st = flags_z(self.state.regs.st, res == 0);
            }
            1 => {
                let res = d & !s;
                self.write_reg(file, dst_reg, res);
                self.state.regs.st = flags_z(self.state.regs.st, res == 0);
            }
            2 => {
                let res = d | s;
                self.write_reg(file, dst_reg, res);
                self.state.regs.st = flags_z(self.state.regs.st, res == 0);
            }
            3 => {
                let res = d ^ s;
                self.write_reg(file, dst_reg, res);
                self.state.regs.st = flags_z(self.state.regs.st, res == 0);
            }
            4 => self.exec_divs(file, dst_reg, s),
            5 => self.exec_divu(file, dst_reg, s),
            6 => self.exec_mpys(file, dst_reg, s),
            _ => self.exec_mpyu(file, dst_reg, s),
        }
    }

    fn exec_divs(&mut self, file: u8, rd_idx: usize, divisor_raw: u32) {
        self.advance_cycles(39);
        let divisor = i64::from(divisor_raw as i32);
        if divisor == 0 {
            self.state.regs.st |= ST_V;
            return;
        }
        if (rd_idx & 1) == 0 {
            // Even Rd (0, 2, ..., 14; R14 pairs with R15/SP):
            // 64-bit signed dividend (Rd:Rd+1) / Rs -> Rd = quot, Rd+1 = rem.
            let hi = self.read_reg(file, rd_idx);
            let lo = self.read_reg(file, rd_idx + 1);
            let dividend = ((u64::from(hi) << 32) | u64::from(lo)) as i64;
            if dividend == i64::MIN && divisor == -1 {
                self.state.regs.st |= ST_V;
                return;
            }
            let quot = dividend / divisor;
            if quot < i64::from(i32::MIN) || quot > i64::from(i32::MAX) {
                self.state.regs.st |= ST_V;
                return;
            }
            let rem = dividend % divisor;
            let q32 = quot as i32 as u32;
            self.write_reg(file, rd_idx, q32);
            self.write_reg(file, rd_idx + 1, rem as i32 as u32);
            let mut st = self.state.regs.st & !(ST_N | ST_Z | ST_V);
            if (q32 & 0x8000_0000) != 0 {
                st |= ST_N;
            }
            if q32 == 0 {
                st |= ST_Z;
            }
            self.state.regs.st = st;
        } else {
            // Odd Rd: 32-bit signed dividend Rd / Rs -> Rd = quot.
            let dividend = i64::from(self.read_reg(file, rd_idx) as i32);
            let quot = dividend / divisor;
            if quot < i64::from(i32::MIN) || quot > i64::from(i32::MAX) {
                self.state.regs.st |= ST_V;
                return;
            }
            let q32 = quot as i32 as u32;
            self.write_reg(file, rd_idx, q32);
            let mut st = self.state.regs.st & !(ST_N | ST_Z | ST_V);
            if (q32 & 0x8000_0000) != 0 {
                st |= ST_N;
            }
            if q32 == 0 {
                st |= ST_Z;
            }
            self.state.regs.st = st;
        }
    }

    fn exec_divu(&mut self, file: u8, rd_idx: usize, divisor_raw: u32) {
        self.advance_cycles(39);
        let divisor = u64::from(divisor_raw);
        if divisor == 0 {
            self.state.regs.st |= ST_V;
            return;
        }
        if (rd_idx & 1) == 0 {
            // Even Rd (0, 2, ..., 14; R14 pairs with R15/SP):
            // 64-bit unsigned dividend (Rd:Rd+1) / Rs -> Rd = quot, Rd+1 = rem.
            let hi = self.read_reg(file, rd_idx);
            let lo = self.read_reg(file, rd_idx + 1);
            let dividend = (u64::from(hi) << 32) | u64::from(lo);
            let quot = dividend / divisor;
            if quot > u64::from(u32::MAX) {
                self.state.regs.st |= ST_V;
                return;
            }
            let rem = dividend % divisor;
            let q32 = quot as u32;
            self.write_reg(file, rd_idx, q32);
            self.write_reg(file, rd_idx + 1, rem as u32);
            let mut st = self.state.regs.st & !(ST_Z | ST_V);
            if q32 == 0 {
                st |= ST_Z;
            }
            self.state.regs.st = st;
        } else {
            // Odd Rd: 32-bit unsigned dividend Rd / Rs -> Rd = quot.
            let dividend = u64::from(self.read_reg(file, rd_idx));
            let q32 = (dividend / divisor) as u32;
            self.write_reg(file, rd_idx, q32);
            let mut st = self.state.regs.st & !(ST_Z | ST_V);
            if q32 == 0 {
                st |= ST_Z;
            }
            self.state.regs.st = st;
        }
    }

    fn exec_mpys(&mut self, file: u8, rd_idx: usize, rs_raw: u32) {
        self.advance_cycles(20);
        // Multiplier width of Rs is controlled by FS1 (sign-extended).
        let fs1 = field_width(self.state.regs.st, 1);
        let rs_ext = if fs1 >= 32 {
            rs_raw as i32
        } else {
            let shift = 32 - fs1;
            ((rs_raw << shift) as i32) >> shift
        };
        let rd_val = self.read_reg(file, rd_idx) as i32;
        let prod = i64::from(rs_ext) * i64::from(rd_val);

        if (rd_idx & 1) == 0 {
            self.write_reg(file, rd_idx, (prod >> 32) as u32);
            self.write_reg(file, rd_idx + 1, prod as u32);
            self.state.regs.st = flags_nz(self.state.regs.st, prod < 0, prod == 0);
        } else {
            let lo = prod as u32;
            self.write_reg(file, rd_idx, lo);
            self.state.regs.st = flags_nz(self.state.regs.st, (lo & 0x8000_0000) != 0, lo == 0);
        }
    }

    fn exec_mpyu(&mut self, file: u8, rd_idx: usize, rs_raw: u32) {
        self.advance_cycles(20);
        // Multiplier width of Rs is controlled by FS1 (zero-extended).
        let fs1 = field_width(self.state.regs.st, 1);
        let rs_ext = if fs1 >= 32 {
            rs_raw
        } else {
            rs_raw & ((1u32 << fs1) - 1)
        };
        let rd_val = self.read_reg(file, rd_idx);
        let prod = u64::from(rs_ext) * u64::from(rd_val);

        if (rd_idx & 1) == 0 {
            self.write_reg(file, rd_idx, (prod >> 32) as u32);
            self.write_reg(file, rd_idx + 1, prod as u32);
            self.state.regs.st = flags_z(self.state.regs.st, prod == 0);
        } else {
            let lo = prod as u32;
            self.write_reg(file, rd_idx, lo);
            self.state.regs.st = flags_z(self.state.regs.st, lo == 0);
        }
    }

    /// `0x6xxx`: register shifts (`SLA`, `SLL`, `SRA`, `SRL`, `RL`), `LMO`, `MODS`, `MODU`.
    fn exec_group6(&mut self, op: u16) {
        let sub = (op >> 9) & 7;
        let src_reg = ((op >> 5) & 0x0F) as usize;
        let file = ((op >> 4) & 1) as u8;
        let dst_reg = (op & 0x0F) as usize;

        let s = self.read_reg(file, src_reg);
        let d = self.read_reg(file, dst_reg);

        match sub {
            0 => {
                let (res, st) = op_sla(d, s & 31, self.state.regs.st);
                self.write_reg(file, dst_reg, res);
                self.state.regs.st = st;
            }
            1 => {
                let (res, st) = op_sll(d, s & 31, self.state.regs.st);
                self.write_reg(file, dst_reg, res);
                self.state.regs.st = st;
            }
            2 => {
                // SRA Rs, Rd: shift count is 2's complement of 5 LSBs of Rs.
                let cnt = (32 - (s & 31)) & 31;
                let (res, st) = op_sra(d, cnt, self.state.regs.st);
                self.write_reg(file, dst_reg, res);
                self.state.regs.st = st;
            }
            3 => {
                // SRL Rs, Rd: shift count is 2's complement of 5 LSBs of Rs.
                let cnt = (32 - (s & 31)) & 31;
                let (res, st) = op_srl(d, cnt, self.state.regs.st);
                self.write_reg(file, dst_reg, res);
                self.state.regs.st = st;
            }
            4 => {
                let (res, st) = op_rl(d, s & 31, self.state.regs.st);
                self.write_reg(file, dst_reg, res);
                self.state.regs.st = st;
            }
            5 => {
                let (res, st) = op_lmo(s, self.state.regs.st);
                self.write_reg(file, dst_reg, res);
                self.state.regs.st = st;
            }
            6 => {
                // MODS Rs, Rd
                self.advance_cycles(39);
                let divisor = s as i32;
                if divisor == 0 {
                    self.state.regs.st |= ST_V;
                } else {
                    let dividend = d as i32;
                    let rem = if dividend == i32::MIN && divisor == -1 {
                        0i32
                    } else {
                        dividend % divisor
                    };
                    let r32 = rem as u32;
                    self.write_reg(file, dst_reg, r32);
                    let mut st = self.state.regs.st & !(ST_N | ST_Z | ST_V);
                    if rem < 0 {
                        st |= ST_N;
                    }
                    if rem == 0 {
                        st |= ST_Z;
                    }
                    self.state.regs.st = st;
                }
            }
            _ => {
                // MODU Rs, Rd
                self.advance_cycles(39);
                if s == 0 {
                    self.state.regs.st |= ST_V;
                } else {
                    let rem = d % s;
                    self.write_reg(file, dst_reg, rem);
                    let mut st = self.state.regs.st & !(ST_Z | ST_V);
                    if rem == 0 {
                        st |= ST_Z;
                    }
                    self.state.regs.st = st;
                }
            }
        }
    }

    /// `0x8xxx..=0xBxxx`: `MOVE` and `MOVB` indirect / post-inc / pre-dec / offset modes.
    #[expect(
        clippy::too_many_lines,
        reason = "flat dispatch table over all 18 MOVE/MOVB indirect addressing modes"
    )]
    fn exec_move_mem(&mut self, bus: &mut impl Tms34010Bus, op: u16) -> Option<Interrupt> {
        let mode = (op >> 12) & 3; // 0 = *R, 1 = *R+, 2 = *-R, 3 = *R(Disp)
        let dir = (op >> 10) & 3; // 0 = Rs->mem, 1 = mem->Rd, 2 = mem->mem, 3 = MOVB
        let f_or_sub = ((op >> 9) & 1) as u8;
        let src_reg = ((op >> 5) & 0x0F) as usize;
        let file = ((op >> 4) & 1) as u8;
        let dst_reg = (op & 0x0F) as usize;

        if dir == 3 {
            // MOVB variants:
            match (mode, f_or_sub) {
                (0, 0) => {
                    // 0x8C00: MOVB Rs, *Rd
                    let val = self.read_reg(file, src_reg);
                    let daddr = self.read_reg(file, dst_reg);
                    self.write_field(bus, daddr, 8, val, AccessKind::Data);
                }
                (0, 1) => {
                    // 0x8E00: MOVB *Rs, Rd
                    let saddr = self.read_reg(file, src_reg);
                    let val = self.read_field(bus, saddr, 8, true, AccessKind::Data);
                    self.write_reg(file, dst_reg, val);
                    self.state.regs.st = flags_nz_clear_v(self.state.regs.st, val);
                }
                (1, 0) => {
                    // 0x9C00: MOVB *Rs, *Rd
                    let saddr = self.read_reg(file, src_reg);
                    let daddr = self.read_reg(file, dst_reg);
                    let val = self.read_field(bus, saddr, 8, false, AccessKind::Data);
                    self.write_field(bus, daddr, 8, val, AccessKind::Data);
                }
                (2, 0) => {
                    // 0xAC00: MOVB Rs, *Rd(Disp)
                    let (disp, _) = self.fetch_word(bus);
                    let val = self.read_reg(file, src_reg);
                    let daddr = self
                        .read_reg(file, dst_reg)
                        .wrapping_add(i32::from(disp as i16) as u32);
                    self.write_field(bus, daddr, 8, val, AccessKind::Data);
                }
                (2, 1) => {
                    // 0xAE00: MOVB *Rs(Disp), Rd
                    let (disp, _) = self.fetch_word(bus);
                    let saddr = self
                        .read_reg(file, src_reg)
                        .wrapping_add(i32::from(disp as i16) as u32);
                    let val = self.read_field(bus, saddr, 8, true, AccessKind::Data);
                    self.write_reg(file, dst_reg, val);
                    self.state.regs.st = flags_nz_clear_v(self.state.regs.st, val);
                }
                (3, 0) => {
                    // 0xBC00: MOVB *Rs(Disp), *Rd(Disp)
                    let (sdisp, _) = self.fetch_word(bus);
                    let (ddisp, _) = self.fetch_word(bus);
                    let saddr = self
                        .read_reg(file, src_reg)
                        .wrapping_add(i32::from(sdisp as i16) as u32);
                    let daddr = self
                        .read_reg(file, dst_reg)
                        .wrapping_add(i32::from(ddisp as i16) as u32);
                    let val = self.read_field(bus, saddr, 8, false, AccessKind::Data);
                    self.write_field(bus, daddr, 8, val, AccessKind::Data);
                }
                _ => {
                    self.enter_interrupt(bus, Interrupt::IllegalOpcode);
                    return Some(Interrupt::IllegalOpcode);
                }
            }
            return None;
        }

        let w = field_width(self.state.regs.st, f_or_sub);
        let signed = field_signed(self.state.regs.st, f_or_sub);

        match (mode, dir) {
            // Indirect (*R)
            (0, 0) => {
                let val = self.read_reg(file, src_reg);
                let daddr = self.read_reg(file, dst_reg);
                self.write_field(bus, daddr, w, val, AccessKind::Data);
            }
            (0, 1) => {
                let saddr = self.read_reg(file, src_reg);
                let val = self.read_field(bus, saddr, w, signed, AccessKind::Data);
                self.write_reg(file, dst_reg, val);
                self.state.regs.st = flags_nz_clear_v(self.state.regs.st, val);
            }
            (0, 2) => {
                let saddr = self.read_reg(file, src_reg);
                let daddr = self.read_reg(file, dst_reg);
                let val = self.read_field(bus, saddr, w, false, AccessKind::Data);
                self.write_field(bus, daddr, w, val, AccessKind::Data);
            }
            // Post-increment (*R+)
            (1, 0) => {
                let val = self.read_reg(file, src_reg);
                let daddr = self.read_reg(file, dst_reg);
                self.write_reg(file, dst_reg, daddr.wrapping_add(w));
                self.write_field(bus, daddr, w, val, AccessKind::Data);
            }
            (1, 1) => {
                let saddr = self.read_reg(file, src_reg);
                self.write_reg(file, src_reg, saddr.wrapping_add(w));
                let val = self.read_field(bus, saddr, w, signed, AccessKind::Data);
                self.write_reg(file, dst_reg, val);
                self.state.regs.st = flags_nz_clear_v(self.state.regs.st, val);
            }
            (1, 2) => {
                let saddr = self.read_reg(file, src_reg);
                self.write_reg(file, src_reg, saddr.wrapping_add(w));
                let daddr = self.read_reg(file, dst_reg);
                self.write_reg(file, dst_reg, daddr.wrapping_add(w));
                let val = self.read_field(bus, saddr, w, false, AccessKind::Data);
                self.write_field(bus, daddr, w, val, AccessKind::Data);
            }
            // Pre-decrement (*-R)
            (2, 0) => {
                let val = self.read_reg(file, src_reg);
                let daddr = self.read_reg(file, dst_reg).wrapping_sub(w);
                self.write_reg(file, dst_reg, daddr);
                self.write_field(bus, daddr, w, val, AccessKind::Data);
            }
            (2, 1) => {
                let saddr = self.read_reg(file, src_reg).wrapping_sub(w);
                self.write_reg(file, src_reg, saddr);
                let val = self.read_field(bus, saddr, w, signed, AccessKind::Data);
                self.write_reg(file, dst_reg, val);
                self.state.regs.st = flags_nz_clear_v(self.state.regs.st, val);
            }
            (2, 2) => {
                let saddr = self.read_reg(file, src_reg).wrapping_sub(w);
                self.write_reg(file, src_reg, saddr);
                let daddr = self.read_reg(file, dst_reg).wrapping_sub(w);
                self.write_reg(file, dst_reg, daddr);
                let val = self.read_field(bus, saddr, w, false, AccessKind::Data);
                self.write_field(bus, daddr, w, val, AccessKind::Data);
            }
            // Indirect with 16-bit signed displacement (*R(Disp))
            (3, 0) => {
                let (disp, _) = self.fetch_word(bus);
                let val = self.read_reg(file, src_reg);
                let daddr = self
                    .read_reg(file, dst_reg)
                    .wrapping_add(i32::from(disp as i16) as u32);
                self.write_field(bus, daddr, w, val, AccessKind::Data);
            }
            (3, 1) => {
                let (disp, _) = self.fetch_word(bus);
                let saddr = self
                    .read_reg(file, src_reg)
                    .wrapping_add(i32::from(disp as i16) as u32);
                let val = self.read_field(bus, saddr, w, signed, AccessKind::Data);
                self.write_reg(file, dst_reg, val);
                self.state.regs.st = flags_nz_clear_v(self.state.regs.st, val);
            }
            (3, 2) => {
                let (sdisp, _) = self.fetch_word(bus);
                let (ddisp, _) = self.fetch_word(bus);
                let saddr = self
                    .read_reg(file, src_reg)
                    .wrapping_add(i32::from(sdisp as i16) as u32);
                let daddr = self
                    .read_reg(file, dst_reg)
                    .wrapping_add(i32::from(ddisp as i16) as u32);
                let val = self.read_field(bus, saddr, w, false, AccessKind::Data);
                self.write_field(bus, daddr, w, val, AccessKind::Data);
            }
            _ => unreachable!(),
        }
        None
    }

    /// `0xCxxx`: `JRcc` (short 8-bit, long 16-bit when low byte == `0x00`) and
    /// `JAcc` (absolute 32-bit when low byte == `0x80`).
    fn exec_jump_cond(&mut self, bus: &mut impl Tms34010Bus, op: u16) {
        let cc = ((op >> 8) & 0x0F) as u8;
        let disp8 = (op & 0xFF) as u8;
        let taken = eval_cond(cc, self.state.regs.st);

        match disp8 {
            0x00 => {
                let (disp16, _) = self.fetch_word(bus);
                if taken {
                    let delta = (i32::from(disp16 as i16) as u32) << 4;
                    self.state.regs.pc = self.state.regs.pc.wrapping_add(delta);
                    self.advance_cycles(1);
                }
            }
            0x80 => {
                let addr = self.fetch_u32(bus) & !0xF;
                if taken {
                    self.state.regs.pc = addr;
                    self.advance_cycles(1);
                }
            }
            _ => {
                if taken {
                    let delta = (i32::from(disp8 as i8) as u32) << 4;
                    self.state.regs.pc = self.state.regs.pc.wrapping_add(delta);
                    self.advance_cycles(1);
                }
            }
        }
    }

    /// `0xDxxx`: `MOVE *Rs(Disp), *Rd+, F`, `MOVE @SAddr, *Rd+, F`, and `LINE Z`.
    fn exec_group_d(
        &mut self,
        bus: &mut impl Tms34010Bus,
        op: u16,
        insn_pc: u32,
    ) -> Option<Interrupt> {
        if op == 0xDF1A {
            self.exec_line(bus, false, insn_pc, op);
            return None;
        }
        if op == 0xDF9A {
            self.exec_line(bus, true, insn_pc, op);
            return None;
        }
        let file = ((op >> 4) & 1) as u8;
        let dst_reg = (op & 0x0F) as usize;
        if (op & 0xFC00) == 0xD000 {
            // MOVE *Rs(Disp), *Rd+, F
            let f = ((op >> 9) & 1) as u8;
            let src_reg = ((op >> 5) & 0x0F) as usize;
            let w = field_width(self.state.regs.st, f);
            let (sdisp, _) = self.fetch_word(bus);
            let saddr = self
                .read_reg(file, src_reg)
                .wrapping_add(i32::from(sdisp as i16) as u32);
            let daddr = self.read_reg(file, dst_reg);
            self.write_reg(file, dst_reg, daddr.wrapping_add(w));
            let val = self.read_field(bus, saddr, w, false, AccessKind::Data);
            self.write_field(bus, daddr, w, val, AccessKind::Data);
            None
        } else if (op & 0xFDE0) == 0xD400 {
            // MOVE @SAddr, *Rd+, F (`1101 01F0 000R DDDD`)
            let f = ((op >> 9) & 1) as u8;
            let w = field_width(self.state.regs.st, f);
            let saddr = self.fetch_u32(bus);
            let daddr = self.read_reg(file, dst_reg);
            self.write_reg(file, dst_reg, daddr.wrapping_add(w));
            let val = self.read_field(bus, saddr, w, false, AccessKind::Data);
            self.write_field(bus, daddr, w, val, AccessKind::Data);
            None
        } else {
            self.enter_interrupt(bus, Interrupt::IllegalOpcode);
            Some(Interrupt::IllegalOpcode)
        }
    }

    /// `0xExxx`: `ADDXY`, `SUBXY`, `CMPXY`, `CPW`, `CVXYL`, `MOVX`, `MOVY`.
    fn exec_group_e(&mut self, bus: &mut impl Tms34010Bus, op: u16) -> Option<Interrupt> {
        let sub = (op >> 9) & 7;
        let src_reg = ((op >> 5) & 0x0F) as usize;
        let file = ((op >> 4) & 1) as u8;
        let dst_reg = (op & 0x0F) as usize;

        let s = self.read_reg(file, src_reg);
        let d = self.read_reg(file, dst_reg);

        match sub {
            0 => {
                // ADDXY Rs, Rd
                let res = add_xy_raw(d, s);
                self.write_reg(file, dst_reg, res);
                self.state.regs.st = flags_xy(self.state.regs.st, res);
            }
            1 => {
                // SUBXY Rs, Rd
                let res = sub_xy_raw(d, s);
                self.write_reg(file, dst_reg, res);
                self.state.regs.st = flags_xy(self.state.regs.st, res);
            }
            2 => {
                // CMPXY Rs, Rd
                let res = sub_xy_raw(d, s);
                self.state.regs.st = flags_xy(self.state.regs.st, res);
            }
            3 => {
                // CPW Rs, Rd
                let wstart = self.state.regs.b[b_reg::WSTART];
                let wend = self.state.regs.b[b_reg::WEND];
                let (code, st) = op_cpw(s, wstart, wend, self.state.regs.st);
                self.write_reg(file, dst_reg, code);
                self.state.regs.st = st;
            }
            4 => {
                // CVXYL Rs, Rd
                let linear = xy_to_linear(
                    s,
                    self.state.regs.b[b_reg::OFFSET],
                    self.state.io[IoReg::Convdp.index()],
                    self.state.io[IoReg::Psize.index()],
                );
                self.write_reg(file, dst_reg, linear);
            }
            6 => {
                // MOVX Rs, Rd (low 16 bits, flags unaffected)
                let res = (d & 0xFFFF_0000) | (s & 0x0000_FFFF);
                self.write_reg(file, dst_reg, res);
            }
            7 => {
                // MOVY Rs, Rd (high 16 bits, flags unaffected)
                let res = (s & 0xFFFF_0000) | (d & 0x0000_FFFF);
                self.write_reg(file, dst_reg, res);
            }
            _ => {
                // Reserved subcode 5 (`0xEA00..=0xEBFF`) vectors to ILLOP.
                self.enter_interrupt(bus, Interrupt::IllegalOpcode);
                return Some(Interrupt::IllegalOpcode);
            }
        }
        None
    }
}

impl Stateful for Tms34010 {
    type Scalars = State;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"T340";
    const VERSION: u16 = 1;

    fn config(&self) -> &Config {
        &self.state.config
    }

    fn save_scalars(&self, out: &mut State) {
        out.config = self.state.config;
        out.regs = self.state.regs;
        out.io = self.state.io;
        out.cache = self.state.cache;
        out.int1_line = self.state.int1_line;
        out.int2_line = self.state.int2_line;
        out.halted = self.state.halted;
        out.nmi_pending = self.state.nmi_pending;
        out.reset_pending = self.state.reset_pending;
        out.refresh_accum = self.state.refresh_accum;
        out.cycles = self.state.cycles;
        out.gfx = self.state.gfx;
        out.gfx_stack = [GfxContinuation::IDLE; GFX_STACK_MAX];
        let total = self.gfx_stack.len();
        let saved = total.min(GFX_STACK_MAX);
        let start = total - saved;
        out.gfx_stack[..saved].copy_from_slice(&self.gfx_stack[start..]);
        out.gfx_stack_len = saved as u16;
    }

    fn load_scalars(&mut self, src: &State) {
        self.state = CoreState {
            config: src.config,
            regs: src.regs,
            io: src.io,
            cache: src.cache,
            int1_line: src.int1_line,
            int2_line: src.int2_line,
            halted: src.halted,
            nmi_pending: src.nmi_pending,
            reset_pending: src.reset_pending,
            refresh_accum: src.refresh_accum,
            cycles: src.cycles,
            gfx: src.gfx,
        };
        let len = usize::from(src.gfx_stack_len).min(GFX_STACK_MAX);
        self.gfx_stack.clear();
        self.gfx_stack.extend_from_slice(&src.gfx_stack[..len]);
    }

    fn validate(scalars: &State, config: &Config) -> Result<(), StateError> {
        if scalars.config != *config {
            return Err(StateError::Identity);
        }
        if !scalars.valid() {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}
