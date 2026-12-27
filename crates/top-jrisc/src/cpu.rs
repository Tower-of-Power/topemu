// SPDX-License-Identifier: MPL-2.0
use crate::alu::{self, ZN};
use crate::decode::{A, ALT_A, B, Decoded, MATRIX, Op, R14, R15, decode, signed};
use crate::state::{
    ADDRESS, Divide, DivideMode, GO, IMASK, Immediate, Matrix, Memory, NO_REG, REGPAGE, Redirect,
    ResultLatch, STEP,
};
use crate::{Bus, Kind, State, Variant, Width};

mod memory;
mod play;
mod ports;

pub use play::{PlayAccess, PlayCache, PlayMemory, PlayReply, PlayStep, PlayStop};

/// Opcode issue. For MOVEI this record is emitted when its final literal
/// arrives, with both literal words and the original opcode address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Issue {
    pub pc: u32,
    pub word: u16,
    pub literals: Option<[u16; 2]>,
    pub bank: u8,
    pub next_pc: u32,
}

/// Deferred architectural register/flag writeback.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Commit {
    pub pc: u32,
    pub register: Option<(u8, u8, u32)>,
    pub flags: u32,
}

/// A serviced transfer. Local transfers have no external sequence token.
/// External strobes and grant-time effects are observable on the board bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Transfer {
    pub seq: Option<u32>,
    pub kind: Kind,
    pub width: Width,
    pub address: u32,
    pub data: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Tick {
    pub now: u64,
    pub issue: Option<Issue>,
    pub commit: Option<Commit>,
    pub transfer: Option<Transfer>,
    pub interrupt: Option<u8>,
}

/// Extra observations for an attached debugger. Pipeline state remains in
/// the ordinary continuations.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DebugTick {
    pub start: Option<(u32, u16)>,
    pub immediate_retirement: bool,
    pub branch_with_slot: bool,
    pub operand: Option<(u32, u32, Kind, Width)>,
    pub transfer_pc: Option<u32>,
    pub handler: Option<u32>,
    pub matrix_read: Option<(u32, u32, u32)>,
    pub faults: DebugFaults,
    faults_enabled: bool,
}

/// A control-flow or prefetch restriction observed at instruction issue.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugFlowFault {
    ExternalBranch,
    SlotBranch,
    SlotMove,
    StepMovei,
}

/// Facts sampled at the actual issue or late operand read edge.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DebugFaults {
    pub flow: Option<DebugFlowFault>,
    pub load_overwrite: bool,
    pub indexed_store: Option<(u32, u32)>,
}

pub struct Cpu {
    st: State,
    irq_cleared: u8,
    results_end: u8,
}

impl Cpu {
    const fn compute_results_end(results: &[Option<ResultLatch>; 8]) -> u8 {
        let mut end = 8_usize;
        while end > 0 && results[end - 1].is_none() {
            end -= 1;
        }
        end.to_le_bytes()[0]
    }
    #[must_use]
    pub const fn new(variant: Variant) -> Self {
        Self {
            st: State {
                variant,
                now: 0,
                regs: [[0; 32]; 2],
                sram: [0; 2048],
                pc: variant.sram_base(),
                flags: 0,
                ctrl: if matches!(variant, Variant::Gpu) {
                    1 << 11
                } else {
                    0
                },
                irq: 0,
                mtxa: 0,
                mtxc: 0,
                endian: if matches!(variant, Variant::Gpu) {
                    7
                } else {
                    5
                },
                hidata: 0,
                modulo: u32::MAX,
                divctrl: DivideMode::Integer,
                remain: 0,
                acc: 0,
                mac_chain: false,
                io_read: 0,
                io_write: 0,
                cpu_irq: false,
                step_go: false,
                old_bank: None,
                words: [0; 4],
                words_ready: 0,
                refill: 0,
                redirect: None,
                immediate: None,
                results: [None; 8],
                divider: None,
                matrix: None,
                local: None,
                external: [None; 2],
                gateway: None,
                seq: 0,
            },
            irq_cleared: 0,
            results_end: 0,
        }
    }

    /// Restore a continuation captured at a tick boundary. Restore the
    /// board's corresponding arbiter state before ticking.
    ///
    /// # Errors
    /// Rejects invalid register, SRAM, queue and arithmetic continuation fields.
    pub fn from_state(st: &State) -> Result<Self, top_state::StateError> {
        st.validate()?;
        Ok(Self {
            st: *st,
            irq_cleared: 0,
            results_end: Self::compute_results_end(&st.results),
        })
    }

    #[must_use]
    pub const fn state(&self) -> &State {
        &self.st
    }

    #[must_use]
    pub const fn variant(&self) -> Variant {
        self.st.variant
    }

    #[must_use]
    pub const fn now(&self) -> u64 {
        self.st.now
    }

    /// Byte address of the next word to consume.
    #[must_use]
    pub const fn pc(&self) -> u32 {
        self.st.pc
    }

    #[must_use]
    pub const fn flags(&self) -> u32 {
        self.st.flags
    }

    #[must_use]
    pub const fn accumulator(&self) -> i64 {
        self.st.acc
    }

    #[must_use]
    pub const fn remainder(&self) -> u32 {
        self.st.remain
    }

    #[must_use]
    pub const fn running(&self) -> bool {
        self.st.ctrl & GO != 0 && (self.st.ctrl & STEP == 0 || self.st.step_go)
    }

    fn clock_idle(&self) -> bool {
        !self.running()
            && self.results_end == 0
            && self.st.local.is_none()
            && self.st.external[0].is_none()
            && self.st.external[1].is_none()
            && self.st.gateway.is_none()
            && self.st.divider.is_none()
            && self.st.matrix.is_none()
            && self.st.immediate.is_none()
    }

    /// True if the board can advance the clock without losing a pipeline
    /// event or an undelivered CPUINT. External events must bound the span.
    #[must_use]
    pub fn can_skip_idle_clocks(&self) -> bool {
        !self.st.cpu_irq && self.clock_idle()
    }

    /// Advance stopped clocks in bulk after checking
    /// [`Self::can_skip_idle_clocks`] and ruling out external effects.
    ///
    /// # Panics
    /// In debug builds, panics if the core is busy or its clock overflows.
    pub fn advance_idle_clocks(&mut self, clocks: u64) {
        debug_assert!(self.can_skip_idle_clocks());
        self.st.now += clocks;
    }

    #[must_use]
    pub const fn active_bank(&self) -> u8 {
        if let Some(bank) = self.st.old_bank {
            bank
        } else {
            self.selected_bank()
        }
    }

    #[must_use]
    pub const fn registers(&self, bank: u8) -> &[u32; 32] {
        &self.st.regs[(bank & 1) as usize]
    }

    /// Debugger register edit at a tick boundary. Pending producers still
    /// write their previously latched destinations.
    pub fn set_register(&mut self, bank: u8, index: u8, value: u32) {
        self.st.regs[usize::from(bank & 1)][usize::from(index & 31)] = value;
    }

    /// Latch an asserted IRQ input. IRQ lines are edge/occurrence events
    /// supplied by the board, which owns its peripheral-level policy.
    pub fn assert_irq(&mut self, source: u8) {
        if source < 6
            && (self.variant() == Variant::Dsp || (self.running() && self.st.ctrl & STEP == 0))
        {
            self.st.irq |= (1 << source) & self.variant().irq_mask();
        }
    }

    /// Consume the CPUINT command for routing through Tom or Jerry.
    pub fn take_cpu_irq(&mut self) -> bool {
        core::mem::take(&mut self.st.cpu_irq)
    }

    /// Consume the FLAGS W1C strobes observed since the last board settle.
    /// A scheduler that stages IRQ inputs until after the effects phase
    /// uses these bits to give a tied clear precedence.
    pub fn take_irq_clears(&mut self) -> u8 {
        core::mem::take(&mut self.irq_cleared)
    }

    const fn selected_bank(&self) -> u8 {
        (self.st.flags & (REGPAGE | IMASK) == REGPAGE) as u8
    }

    fn register(&self, physical: u8) -> u32 {
        self.st.regs[usize::from(physical >> 5)][usize::from(physical & 31)]
    }

    fn schedule(&mut self, result: ResultLatch) {
        let end = usize::from(self.results_end);
        if let Some(slot) = self.st.results[..end]
            .iter_mut()
            .find(|slot| slot.is_none())
        {
            *slot = Some(result);
        } else if end < self.st.results.len() {
            self.st.results[end] = Some(result);
            self.results_end += 1;
        } else {
            unreachable!("at most one new issue per tick and five deferred producers");
        }
    }

    fn flush_fetch(&mut self, pc: u32) {
        self.st.pc = pc & ADDRESS & !1;
        self.st.words = [0; 4];
        self.st.words_ready = 0;
        if let Some(gateway) = &mut self.st.gateway {
            gateway.discard |= gateway.operand.is_none();
        }
    }

    fn pop_word(&mut self) -> Option<u16> {
        if self.st.words_ready == 0 {
            return None;
        }
        let word = self.st.words[0];
        self.st.words[0] = self.st.words[1];
        self.st.words[1] = self.st.words[2];
        self.st.words[2] = self.st.words[3];
        self.st.words[3] = 0;
        self.st.words_ready -= 1;
        self.st.pc = self.st.pc.wrapping_add(2) & ADDRESS;
        Some(word)
    }

    fn ready_result(&self) -> Option<usize> {
        let now = self.now();
        self.st.results[..usize::from(self.results_end)]
            .iter()
            .position(|slot| slot.is_some_and(|r| r.ready <= now))
    }

    fn commit(&mut self, slot: usize) -> Option<Commit> {
        let result = self.st.results[slot].take()?;
        let register = (result.register != NO_REG).then(|| {
            let bank = result.register >> 5;
            let index = result.register & 31;
            self.set_register(bank, index, result.value);
            (bank, index, result.value)
        });
        self.st.flags = (self.st.flags & !u32::from(result.flag_mask)) | u32::from(result.flags);
        let end = usize::from(self.results_end);
        if slot < end {
            self.st.results[slot..end].rotate_left(1);
            while self.results_end > 0
                && self.st.results[usize::from(self.results_end - 1)].is_none()
            {
                self.results_end -= 1;
            }
        }
        debug_assert_eq!(
            self.results_end,
            Self::compute_results_end(&self.st.results)
        );
        Some(Commit {
            pc: result.pc,
            register,
            flags: self.flags(),
        })
    }

    fn register_bit(reg: u8) -> u64 {
        if reg == NO_REG { 0 } else { 1 << reg }
    }

    fn pending_registers(&self) -> u64 {
        let load = |memory: &Memory| {
            if memory.kind == Kind::Read {
                Self::register_bit(memory.register)
            } else {
                0
            }
        };
        let mut pending = 0;
        for latch in self.st.results[..usize::from(self.results_end)]
            .iter()
            .flatten()
        {
            pending |= Self::register_bit(latch.register);
        }
        if let Some(d) = &self.st.divider {
            pending |= Self::register_bit(d.result.register);
        }
        if let Some(m) = &self.st.matrix {
            pending |= Self::register_bit(m.result.register);
        }
        if let Some(m) = &self.st.local {
            pending |= load(m);
        }
        if let Some(m) = &self.st.external[0] {
            pending |= load(m);
        }
        if let Some(m) = &self.st.external[1] {
            pending |= load(m);
        }
        if let Some(m) = self.st.gateway.as_ref().and_then(|g| g.operand.as_ref()) {
            pending |= load(m);
        }
        pending
    }

    fn can_issue(&self, inst: Decoded, bank: u8, retiring_reg: u8) -> bool {
        let bank = bank << 5;
        let reads = inst.form.reads;
        let mut ports = 0_u64;
        if reads & A != 0 {
            ports |= 1_u64 << (bank | inst.a);
        }
        if reads & B != 0 {
            ports |= 1_u64 << (bank | inst.b);
        }
        if reads & R14 != 0 {
            ports |= 1_u64 << (bank + 14);
        }
        if reads & R15 != 0 {
            ports |= 1_u64 << (bank + 15);
        }
        if reads & ALT_A != 0 {
            ports |= 1_u64 << ((bank ^ 32) | inst.a);
        }
        let mut dependencies = ports;
        if reads & MATRIX != 0 {
            for offset in 0..((self.st.mtxc & 15).to_le_bytes()[0]).div_ceil(2) {
                dependencies |= 1_u64 << (32 | (inst.a.wrapping_add(offset) & 31));
            }
        }
        if dependencies != 0 && dependencies & self.pending_registers() != 0 {
            return false;
        }
        if inst.form.reads_flags {
            let flags = match inst.op {
                Op::Addc | Op::Subc => 2,
                Op::Jump | Op::Jr => {
                    let z = u8::from(inst.b & 3 != 0);
                    let other = if inst.b & 16 == 0 { 2 } else { 4 };
                    z | if inst.b & 0x0c == 0 { 0 } else { other }
                }
                _ => 0,
            };
            if self.st.results[..usize::from(self.results_end)]
                .iter()
                .flatten()
                .any(|r| r.flag_mask & flags != 0)
            {
                return false;
            }
        }
        if retiring_reg != NO_REG && ports.count_ones() > 1 && ports & (1_u64 << retiring_reg) == 0
        {
            return false;
        }
        inst.op != Op::Div || self.st.divider.is_none()
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "REMAIN exposes the raw partial remainder truncated to 32 bits"
    )]
    fn advance_divider(&mut self) {
        let Some(mut div) = self.st.divider else {
            return;
        };
        Self::divide_bits(&mut div, 2);
        if self.now() < div.result.ready {
            self.st.divider = Some(div);
        } else {
            self.st.remain = div.work as u32;
            div.result.value = div.shift;
            self.st.divider = None;
            self.schedule(div.result);
        }
    }

    fn divide_bits(div: &mut Divide, count: u8) {
        for _ in 0..count {
            if div.left == 0 {
                break;
            }
            let adjustment = if div.work < 0 {
                div.divisor
            } else {
                -div.divisor
            };
            let next = (div.work << 1) + i64::from(div.shift >> 31) + adjustment;
            div.work = (next << 31) >> 31;
            div.shift = (div.shift << 1) | u32::from(div.work >= 0);
            div.left -= 1;
        }
    }

    fn new_divide(&self, result: ResultLatch, s: u32, d: u32) -> Divide {
        let fixed = self.st.divctrl == DivideMode::Fixed;
        Divide {
            result,
            divisor: i64::from(s),
            work: if fixed { i64::from(d >> 16) } else { 0 },
            shift: if fixed { d << 16 } else { d },
            left: 32,
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "coefficient registers pack signed 16-bit lanes"
    )]
    fn start_matrix(&mut self, inst: Decoded, result: ResultLatch) {
        let count = (self.st.mtxc & 15) as u8;
        let mut matrix = Matrix {
            result: ResultLatch {
                ready: self.now() + 2,
                flag_mask: ZN,
                ..result
            },
            coefficients: [0; 15],
            count,
            index: 0,
            stride: if self.st.mtxc & 16 == 0 {
                4
            } else {
                u32::from(count) * 4
            },
        };
        for j in 0..count {
            let index = (inst.a + j / 2) & 31;
            let packed = self.register(32 | index);
            matrix.coefficients[usize::from(j)] = (packed >> (16 * (j & 1))) as i16;
        }
        self.st.matrix = Some(matrix);
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "multiplying signed low halfwords accumulates a wrapped word"
    )]
    fn advance_matrix<const DEBUG: bool>(&mut self, debug: Option<&mut DebugTick>) {
        let Some(mut matrix) = self.st.matrix else {
            return;
        };
        if self.now() < matrix.result.ready {
            return;
        }
        if matrix.index == matrix.count {
            matrix.result.flags = alu::zn(matrix.result.value);
            self.st.matrix = None;
            self.schedule(matrix.result);
        } else {
            let address = self.variant().sram_base() + self.st.mtxa;
            let row = self.read_local(address).unwrap_or(0);
            if DEBUG && let Some(debug) = debug {
                debug.matrix_read = Some((matrix.result.pc, address, row));
            }
            let product =
                i32::from(row as i16) * i32::from(matrix.coefficients[usize::from(matrix.index)]);
            matrix.result.value = matrix.result.value.wrapping_add(product as u32);
            matrix.index += 1;
            matrix.result.ready = self.now() + 2;
            self.st.mtxa = (self.st.mtxa + matrix.stride) & 0x0ffc;
            self.st.matrix = Some(matrix);
        }
    }

    fn finish_issue(
        &mut self,
        pc: u32,
        word: u16,
        bank: u8,
        literals: Option<[u16; 2]>,
        slot: Option<Redirect>,
        tick: &mut Tick,
    ) {
        if let Some(redirect) = slot {
            self.flush_fetch(redirect.target);
            self.st.refill = redirect.refill;
        }
        if self.st.ctrl & STEP != 0 && self.st.redirect.is_none() {
            self.st.step_go = false;
        }
        tick.issue = Some(Issue {
            pc,
            word,
            literals,
            bank,
            next_pc: self.pc(),
        });
    }

    fn continue_immediate(&mut self, tick: &mut Tick) {
        let (Some(mut imm), Some(word)) = (self.st.immediate, self.pop_word()) else {
            return;
        };
        if let Some(low) = imm.low {
            imm.result.ready = self.now();
            imm.result.value = u32::from(low) | (u32::from(word) << 16);
            self.schedule(imm.result);
            self.st.immediate = None;
            let slot = self.st.redirect.take();
            self.finish_issue(
                imm.result.pc,
                imm.opcode,
                imm.bank,
                Some([low, word]),
                slot,
                tick,
            );
        } else {
            imm.low = Some(word);
            self.st.immediate = Some(imm);
        }
    }

    fn issue<const DEBUG: bool>(
        &mut self,
        inst: Decoded,
        bank: u8,
        word: u16,
        tick: &mut Tick,
        debug: Option<&mut DebugTick>,
    ) {
        let pc = self.pc();
        let s = self.register(
            (if inst.op == Op::Movefa {
                bank ^ 1
            } else {
                bank
            }) << 5
                | inst.a,
        );
        let d = self.register(bank << 5 | inst.b);
        let mut result = ResultLatch {
            pc,
            ready: self.now() + u64::from(inst.form.cycle.saturating_sub(1)),
            register: bank << 5 | inst.b,
            value: 0,
            flag_mask: 0,
            flags: 0,
        };
        let operand = if inst.form.cycle == 0 {
            self.memory_for(inst, s, d, result, self.st.redirect.is_some())
        } else {
            None
        };
        let memory = operand.map(|(memory, _)| memory);
        if memory.is_some_and(|access| !self.can_enqueue(access)) {
            return;
        }
        if DEBUG && let Some(debug) = debug {
            if debug.faults_enabled {
                debug.faults = self.issue_faults(inst, result);
            }
            debug.start = Some((pc, word));
            debug.operand = operand.map(|(m, logical)| (logical, m.address, m.kind, m.width));
            debug.immediate_retirement = matches!(
                inst.op,
                Op::Jump | Op::Jr | Op::Nop | Op::Reserved | Op::Imacn
            );
            debug.branch_with_slot =
                self.st.redirect.is_none() && matches!(inst.op, Op::Jump | Op::Jr);
        }
        self.pop_word();
        self.st.old_bank = None;
        self.st.mac_chain = inst.op == Op::Imultn || (inst.op == Op::Imacn && self.st.mac_chain);
        if inst.op == Op::Movei {
            self.st.immediate = Some(Immediate {
                result,
                opcode: word,
                bank,
                low: None,
            });
            return;
        }
        let slot = self.st.redirect.take();
        if let Some(value) = alu::execute(inst, s, d, self.st.flags, self.st.modulo, self.st.acc) {
            if inst.op == Op::Imultn {
                self.st.acc = i64::from(alu::product(s, d));
            }
            if !value.write {
                result.register = NO_REG;
            }
            self.schedule(ResultLatch {
                value: value.value,
                flag_mask: value.mask,
                flags: value.flags,
                ..result
            });
        } else if let Some(memory) = memory {
            self.enqueue(memory);
        } else {
            self.execute_control(inst, result, s, d, slot.is_some());
        }
        self.finish_issue(pc, word, bank, None, slot, tick);
    }

    fn issue_faults(&self, inst: Decoded, result: ResultLatch) -> DebugFaults {
        let local = self.own_sram(result.pc);
        let slot = self.st.redirect.is_some();
        // Notes 7 and 10. Only a taken outer redirect creates the hazardous
        // slot. Restrict the external-load overwrite to the documented
        // adjacent pair and the same physical destination.
        let flow = match inst.op {
            Op::Jump | Op::Jr if slot => Some(DebugFlowFault::SlotBranch),
            Op::Jump | Op::Jr if !local && alu::condition(inst.b, self.flags()) => {
                Some(DebugFlowFault::ExternalBranch)
            }
            Op::Movei | Op::Movepc if slot => Some(DebugFlowFault::SlotMove),
            Op::Movei if !local && self.st.ctrl & STEP != 0 => Some(DebugFlowFault::StepMovei),
            _ => None,
        };
        DebugFaults {
            flow,
            load_overwrite: local
                && matches!(
                    inst.op,
                    Op::Resmac
                        | Op::Move
                        | Op::Moveq
                        | Op::Movefa
                        | Op::Movei
                        | Op::Movepc
                        | Op::Mtoi
                        | Op::Normi
                )
                && !(matches!(inst.op, Op::Move | Op::Mtoi | Op::Normi) && inst.a == inst.b)
                && self.external_load_pending(result.register, Some(result.pc)),
            indexed_store: None,
        }
    }

    fn external_load_pending(&self, register: u8, adjacent_to: Option<u32>) -> bool {
        self.st
            .external
            .iter()
            .flatten()
            .copied()
            .chain(self.st.gateway.and_then(|gateway| gateway.operand))
            .any(|memory| {
                memory.kind == Kind::Read
                    && memory.register == register
                    && adjacent_to.is_none_or(|pc| memory.pc.wrapping_add(2) & ADDRESS == pc)
            })
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "RESMAC selects only the low 32 accumulator bits"
    )]
    fn execute_control(
        &mut self,
        inst: Decoded,
        mut result: ResultLatch,
        s: u32,
        d: u32,
        in_slot: bool,
    ) {
        match inst.op {
            Op::Move | Op::Movefa | Op::Moveta | Op::Moveq | Op::Movepc | Op::Resmac => {
                result.value = match inst.op {
                    Op::Moveq => u32::from(inst.a),
                    Op::Movepc => result.pc,
                    Op::Resmac => self.st.acc as u32,
                    _ => s,
                };
                if inst.op == Op::Moveta {
                    result.register ^= 32;
                }
                self.schedule(result);
            }
            Op::Imacn => {
                let shift = if self.variant() == Variant::Dsp {
                    24
                } else {
                    32
                };
                self.st.acc = ((self.st.acc + i64::from(alu::product(s, d))) << shift) >> shift;
            }
            Op::Div => self.st.divider = Some(self.new_divide(result, s, d)),
            Op::Jump | Op::Jr if !in_slot && alu::condition(inst.b, self.flags()) => {
                let relative = inst.op == Op::Jr;
                let target = if relative {
                    self.pc().wrapping_add_signed(2 * signed(inst.a))
                } else {
                    s
                };
                self.st.redirect = Some(Redirect {
                    target,
                    refill: 2 + u8::from(relative),
                });
            }
            Op::Mmult => self.start_matrix(inst, result),
            _ => {}
        }
    }

    fn interrupt_source(&self) -> Option<u8> {
        let enables = (((self.st.flags >> 4) & 31) as u8) | (((self.st.flags >> 11) & 32) as u8);
        let eligible = self.st.irq & enables;
        (eligible != 0
            && self.st.flags & IMASK == 0
            && !self.st.mac_chain
            && self.st.redirect.is_none()
            && self.st.old_bank.is_none()
            && self.st.ctrl & STEP == 0)
            .then(|| 7 - (eligible.leading_zeros() & 7) as u8)
    }

    fn try_irq(&mut self, tick: &mut Tick) -> bool {
        let Some(source) = self.interrupt_source() else {
            return false;
        };
        let sp = self.register(31).wrapping_sub(4);
        let memory = self.normalize(
            Memory {
                pc: self.pc(),
                ready: self.now() + 4,
                address: sp,
                width: Width::Long,
                kind: Kind::Write,
                register: NO_REG,
                data: u64::from(self.pc().wrapping_sub(2)),
                late_read: false,
                slot: false,
                irq_stack: true,
            },
            false,
        );
        if !self.can_enqueue(memory) || self.pending_registers() & (3 << 30) != 0 {
            return true;
        }
        let vector = self.variant().sram_base() + u32::from(source) * 16;
        self.st.flags |= IMASK;
        self.set_register(0, 31, sp);
        self.set_register(0, 30, vector);
        self.enqueue(memory);
        self.flush_fetch(vector);
        tick.interrupt = Some(source);
        true
    }

    /// Instruction owning the current external operand, if it is guest code.
    #[must_use]
    pub fn debug_bus_pc(&self, sequence: u32) -> Option<u32> {
        self.st
            .gateway
            .filter(|g| g.request.seq == sequence)
            .and_then(|g| g.operand)
            .filter(|m| !m.irq_stack)
            .map(|m| m.pc)
    }

    /// True while the interrupt continuation still owns its stack transfer.
    #[must_use]
    pub fn debug_irq_pending(&self) -> bool {
        self.irq_stack_pending()
    }

    /// The word as seen by instruction fetch in this core's current END mode.
    #[must_use]
    pub fn debug_fetch_address(&self, pc: u32) -> u32 {
        if self.st.endian & 4 == 0 { pc ^ 2 } else { pc }
    }

    /// Buffered instruction-stream word for this address, in fetch order.
    #[must_use]
    pub fn debug_prefetch_word(&self, pc: u32) -> Option<u16> {
        let offset = pc.wrapping_sub(self.pc()) & ADDRESS;
        if offset & 1 == 0 && offset / 2 < u32::from(self.st.words_ready) {
            self.st.words.get((offset / 2) as usize).copied()
        } else {
            None
        }
    }

    /// The current DIVCTRL mode, separate from the REMAIN readback.
    #[must_use]
    pub fn debug_divide_fixed(&self) -> bool {
        self.st.divctrl == DivideMode::Fixed
    }

    /// The remaining divider iterations while the divider owns a result.
    #[must_use]
    pub fn debug_divide_remaining(&self) -> Option<u8> {
        self.st.divider.map(|divide| divide.left)
    }

    /// Pending physical register destinations, one bit per register in each bank.
    #[must_use]
    pub fn debug_scoreboard(&self) -> [u32; 2] {
        let [lo0, lo1, lo2, lo3, hi0, hi1, hi2, hi3] = self.pending_registers().to_le_bytes();
        [
            u32::from_le_bytes([lo0, lo1, lo2, lo3]),
            u32::from_le_bytes([hi0, hi1, hi2, hi3]),
        ]
    }

    /// Advance exactly one system clock. `host_local_busy` reserves this
    /// core's local port on behalf of a host access already applied by the
    /// board. The bus can acknowledge one external transaction per call.
    pub fn tick(&mut self, bus: &mut impl Bus, host_local_busy: bool) -> Tick {
        self.tick_inner::<false, false>(bus, host_local_busy, None)
    }

    /// Advance with instruction start and retirement observations.
    pub fn tick_debug(&mut self, bus: &mut impl Bus, host_local_busy: bool) -> (Tick, DebugTick) {
        self.tick_debug_faults(bus, host_local_busy, false)
    }

    /// Advance with optional guest-fault observations at the relevant edges.
    pub fn tick_debug_faults(
        &mut self,
        bus: &mut impl Bus,
        host_local_busy: bool,
        faults_enabled: bool,
    ) -> (Tick, DebugTick) {
        let mut debug = DebugTick {
            faults_enabled,
            ..DebugTick::default()
        };
        let tick = self.tick_inner::<true, false>(bus, host_local_busy, Some(&mut debug));
        (tick, debug)
    }

    /// Drain issued Exact work before switching to instruction retirement.
    /// A literal or delay slot already owed by an instruction can still issue.
    pub fn drain_play(&mut self, bus: &mut impl Bus, host_local_busy: bool) -> Tick {
        if self.st.ctrl & STEP != 0 {
            self.tick(bus, host_local_busy)
        } else {
            self.tick_inner::<false, true>(bus, host_local_busy, None)
        }
    }

    fn owes_instruction_word(&self) -> bool {
        self.st.redirect.is_some() || self.st.immediate.is_some()
    }

    fn tick_inner<const DEBUG: bool, const DRAIN: bool>(
        &mut self,
        bus: &mut impl Bus,
        host_local_busy: bool,
        mut debug: Option<&mut DebugTick>,
    ) -> Tick {
        let mut tick = Tick {
            now: self.now(),
            issue: None,
            commit: None,
            transfer: None,
            interrupt: None,
        };
        // Fetch and issue require GO (or an armed single step). A stopped
        // core can still retire outstanding work, so check the queues too.
        if !DEBUG && self.clock_idle() {
            self.st.now += 1;
            return tick;
        }
        self.advance_divider();
        let local_busy = self.advance_memory::<DEBUG, DRAIN>(
            bus,
            host_local_busy,
            &mut tick,
            if DEBUG { debug.as_deref_mut() } else { None },
        );
        let matrix_busy = self.st.matrix.is_some();
        if matrix_busy && !local_busy {
            self.advance_matrix::<DEBUG>(if DEBUG { debug.as_deref_mut() } else { None });
        }
        let retiring = self.ready_result();
        let mut retiring_reg = NO_REG;
        if let Some(slot) = retiring {
            retiring_reg = self.st.results[slot].map_or(NO_REG, |r| r.register);
            tick.commit = self.commit(slot);
        }
        let late_operand = self.read_indexed_store(if DEBUG { debug.as_deref_mut() } else { None });
        let irq_stack = self.irq_stack_pending();
        let flags_store_pending = self.st.local.as_ref().is_some_and(|memory| {
            memory.kind == Kind::Write && memory.address & !3 == self.variant().control_base()
        });
        if self.running() && !matrix_busy && !irq_stack && !flags_store_pending {
            if self.st.refill != 0 {
                self.st.refill -= 1;
            } else if self.st.immediate.is_some() {
                self.continue_immediate(&mut tick);
                if tick.commit.is_none() {
                    tick.commit = self.ready_result().and_then(|slot| self.commit(slot));
                }
            } else if (!DRAIN || self.st.redirect.is_some())
                && (DRAIN || self.st.irq == 0 || !self.try_irq(&mut tick))
                && self.st.words_ready > 0
                && !late_operand
                && (retiring.is_none() || self.ready_result().is_none())
            {
                // Retirement has removed the producer the scoreboard used to
                // exclude. Its destination still occupies the write port.
                let bank = self.active_bank();
                let word = self.st.words[0];
                let inst = decode(self.variant(), word);
                if self.can_issue(inst, bank, retiring_reg) {
                    self.issue::<DEBUG>(
                        inst,
                        bank,
                        word,
                        &mut tick,
                        if DEBUG { debug } else { None },
                    );
                }
            }
        }
        debug_assert_eq!(
            irq_stack || tick.interrupt.is_some(),
            self.irq_stack_pending()
        );
        if (!DRAIN || self.owes_instruction_word())
            && !local_busy
            && !matrix_busy
            && !irq_stack
            && tick.interrupt.is_none()
            && tick.transfer.is_none()
        {
            self.fetch_local(&mut tick);
        }
        self.st.now += 1;
        tick
    }
}

#[cfg(test)]
mod fault_tests {
    use super::*;

    fn issue_faults(cpu: &Cpu, opcode: u16, a: u16, b: u16, pc: u32) -> DebugFaults {
        let inst = decode(cpu.variant(), opcode << 10 | a << 5 | b);
        cpu.issue_faults(
            inst,
            ResultLatch {
                pc,
                register: inst.b,
                ..ResultLatch::default()
            },
        )
    }

    #[test]
    fn external_branch_requires_taken_redirect() {
        let cpu = Cpu::new(Variant::Gpu);
        assert_eq!(
            issue_faults(&cpu, 52, 0, 0, 0x4000).flow,
            Some(DebugFlowFault::ExternalBranch)
        );
        assert_ne!(
            issue_faults(&cpu, 52, 0, 3, 0x4000).flow,
            Some(DebugFlowFault::ExternalBranch)
        );
        assert_ne!(
            issue_faults(&cpu, 52, 0, 0, cpu.pc()).flow,
            Some(DebugFlowFault::ExternalBranch)
        );
    }

    #[test]
    fn branch_and_immediate_in_taken_slot() {
        let mut cpu = Cpu::new(Variant::Gpu);
        let pc = cpu.pc();
        assert_ne!(
            issue_faults(&cpu, 52, 0, 0, pc).flow,
            Some(DebugFlowFault::SlotBranch)
        );
        assert_ne!(
            issue_faults(&cpu, 38, 0, 0, pc).flow,
            Some(DebugFlowFault::SlotMove)
        );
        cpu.st.redirect = Some(Redirect::default());
        assert_eq!(
            issue_faults(&cpu, 52, 0, 0, pc).flow,
            Some(DebugFlowFault::SlotBranch)
        );
        assert_eq!(
            issue_faults(&cpu, 38, 0, 0, pc).flow,
            Some(DebugFlowFault::SlotMove)
        );
        assert_eq!(
            issue_faults(&cpu, 51, 0, 0, pc).flow,
            Some(DebugFlowFault::SlotMove)
        );
        assert_ne!(
            issue_faults(&cpu, 57, 0, 0, pc).flow,
            Some(DebugFlowFault::SlotMove)
        );
    }

    #[test]
    fn external_movei_requires_single_step() {
        let mut cpu = Cpu::new(Variant::Dsp);
        assert_ne!(
            issue_faults(&cpu, 38, 0, 0, 0x4000).flow,
            Some(DebugFlowFault::StepMovei)
        );
        cpu.st.ctrl |= STEP;
        assert_eq!(
            issue_faults(&cpu, 38, 0, 0, 0x4000).flow,
            Some(DebugFlowFault::StepMovei)
        );
        assert_ne!(
            issue_faults(&cpu, 38, 0, 0, cpu.pc()).flow,
            Some(DebugFlowFault::StepMovei)
        );
    }

    #[test]
    fn load_overwrite_requires_pending_load_and_no_self_read() {
        let mut cpu = Cpu::new(Variant::Gpu);
        let pc = cpu.pc();
        cpu.st.external[0] = Some(Memory {
            pc,
            kind: Kind::Read,
            register: 3,
            ..Memory::default()
        });
        assert!(issue_faults(&cpu, 34, 0, 3, pc + 2).load_overwrite);
        assert!(!issue_faults(&cpu, 34, 0, 3, pc + 4).load_overwrite);
        assert!(!issue_faults(&cpu, 34, 3, 3, pc + 2).load_overwrite);
    }

    #[test]
    fn indexed_store_reports_only_an_unfinished_producer_at_the_data_read() {
        let mut cpu = Cpu::new(Variant::Dsp);
        let pc = cpu.pc();
        let store = Some(Memory {
            pc,
            address: pc,
            register: 3,
            late_read: true,
            kind: Kind::Write,
            ..Memory::default()
        });
        let mut debug = DebugTick {
            faults_enabled: true,
            ..DebugTick::default()
        };
        cpu.st.local = store;
        assert!(cpu.read_indexed_store(Some(&mut debug)));
        assert_eq!(debug.faults.indexed_store, None);

        cpu.st.local = store;
        cpu.st.external[0] = Some(Memory {
            kind: Kind::Read,
            register: 3,
            ..Memory::default()
        });
        assert!(cpu.read_indexed_store(Some(&mut debug)));
        assert_eq!(debug.faults.indexed_store, Some((pc, pc)));
    }
}
