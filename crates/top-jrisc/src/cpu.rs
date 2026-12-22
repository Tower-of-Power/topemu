// SPDX-License-Identifier: MPL-2.0
use crate::alu::{self, ZN};
use crate::decode::{A, ALT_A, B, Decoded, MATRIX, Op, R14, R15, decode, signed};
use crate::state::{
    ADDRESS, Divide, DivideMode, GO, IMASK, Immediate, Matrix, Memory, NO_REG, REGPAGE, Redirect,
    ResultLatch, STEP,
};
use crate::{Bus, Kind, State, Variant, Width};

mod batch;
mod memory;
mod pipeline;
mod ports;

pub use batch::{DirtySram, LocalRun, LocalStop, LocalUndo};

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
    decoded: batch::DecodeCache,
    pipeline: pipeline::Pipeline,
    #[cfg(feature = "jag-play-stats")]
    local_instructions: u64,
}

impl Cpu {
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
            decoded: batch::DecodeCache::new(),
            pipeline: pipeline::Pipeline::new(),
            #[cfg(feature = "jag-play-stats")]
            local_instructions: 0,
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
            decoded: batch::DecodeCache::new(),
            pipeline: pipeline::Pipeline::new(),
            #[cfg(feature = "jag-play-stats")]
            local_instructions: 0,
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

    /// The external instruction reservation exposed to the board arbiter.
    #[must_use]
    pub fn holds_external_fetch(&self) -> bool {
        self.running() && self.st.ctrl & (1 << 11) != 0 && !self.own_sram(self.pc())
    }

    fn clock_idle(&self) -> bool {
        !self.running()
            && self.st.local.is_none()
            && self.st.external.iter().all(Option::is_none)
            && self.st.gateway.is_none()
            && self.st.divider.is_none()
            && self.st.matrix.is_none()
            && self.st.immediate.is_none()
            && self.st.results.iter().all(Option::is_none)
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

    /// Whether a CPUINT command still needs board delivery.
    #[must_use]
    pub const fn cpu_irq_pending(&self) -> bool {
        self.st.cpu_irq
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
        if self.pipeline.valid {
            self.st.results[self.pipeline.count] = Some(result);
            self.pipeline.add_result(result);
        } else if let Some(slot) = self.st.results.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(result);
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
        self.st.words.rotate_left(1);
        self.st.words[3] = 0;
        self.st.words_ready -= 1;
        self.st.pc = self.st.pc.wrapping_add(2) & ADDRESS;
        Some(word)
    }

    fn ready_result<const PACKED: bool>(&self) -> Option<usize> {
        let results = if PACKED {
            if self.pipeline.count == 0 || self.pipeline.earliest > self.now() {
                return None;
            }
            &self.st.results[..self.pipeline.count]
        } else {
            &self.st.results[..]
        };
        results
            .iter()
            .position(|slot| slot.is_some_and(|r| r.ready <= self.now()))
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
        if self.pipeline.valid {
            self.st.results[slot..self.pipeline.count].rotate_left(1);
            self.pipeline.rebuild_results(&self.st.results);
        } else {
            self.st.results[slot..].rotate_left(1);
        }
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
        self.st
            .results
            .iter()
            .flatten()
            .fold(self.pending_unit_registers(), |mask, latch| {
                mask | Self::register_bit(latch.register)
            })
    }

    fn pending_unit_registers(&self) -> u64 {
        let result = |latch: ResultLatch| Self::register_bit(latch.register);
        let load = |memory: Memory| {
            if memory.kind == Kind::Read {
                Self::register_bit(memory.register)
            } else {
                0
            }
        };
        let mut pending = self.st.divider.map_or(0, |d| result(d.result));
        pending |= self.st.local.map_or(0, load);
        pending |= self.st.external[0].map_or(0, load);
        pending |= self.st.external[1].map_or(0, load);
        pending |= self.st.matrix.map_or(0, |m| result(m.result));
        pending |= self.st.gateway.and_then(|g| g.operand).map_or(0, load);
        pending
    }

    fn can_issue<const PACKED: bool>(&self, inst: Decoded, bank: u8, retiring_reg: u8) -> bool {
        let bank = bank << 5;
        let reads = inst.form.reads;
        let operands = [
            (A, bank | inst.a),
            (B, bank | inst.b),
            (R14, bank + 14),
            (R15, bank + 15),
            (ALT_A, (bank ^ 32) | inst.a),
        ];
        let ports = operands
            .into_iter()
            .filter(|(bit, _)| reads & bit != 0)
            .fold(0, |mask, (_, reg)| mask | Self::register_bit(reg));
        let mut dependencies = ports;
        if reads & MATRIX != 0 {
            for offset in 0..((self.st.mtxc & 15) as u8).div_ceil(2) {
                dependencies |= Self::register_bit(32 | (inst.a.wrapping_add(offset) & 31));
            }
        }
        let flags = match inst.op {
            Op::Addc | Op::Subc => 2,
            Op::Jump | Op::Jr => {
                let z = u8::from(inst.b & 3 != 0);
                let other = if inst.b & 16 == 0 { 2 } else { 4 };
                z | if inst.b & 0x0c == 0 { 0 } else { other }
            }
            _ => 0,
        };
        let flags = if inst.form.reads_flags { flags } else { 0 };
        let blocked = if PACKED {
            dependencies & (self.pipeline.registers | self.pipeline.unit_registers) != 0
                || flags & self.pipeline.flags != 0
        } else {
            ((dependencies != 0 || flags != 0)
                && self.st.results.iter().flatten().any(|r| {
                    r.flag_mask & flags != 0 || Self::register_bit(r.register) & dependencies != 0
                }))
                || (dependencies != 0 && dependencies & self.pending_unit_registers() != 0)
        };
        if blocked {
            return false;
        }
        if retiring_reg != NO_REG
            && ports.count_ones() > 1
            && ports & Self::register_bit(retiring_reg) == 0
        {
            return false;
        }
        inst.op != Op::Div
            || if PACKED {
                self.pipeline.units & pipeline::DIVIDER == 0
            } else {
                self.st.divider.is_none()
            }
    }

    fn advance_divider(&mut self) {
        self.advance_divider_by(1);
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "REMAIN exposes the raw partial remainder truncated to 32 bits"
    )]
    fn advance_divider_by(&mut self, ticks: u64) {
        let Some(mut div) = self.st.divider else {
            return;
        };
        let iterations = u64::from(div.left).min(ticks.saturating_mul(2));
        for _ in 0..iterations {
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
        if self.now() < div.result.ready {
            self.st.divider = Some(div);
        } else {
            self.st.remain = div.work as u32;
            div.result.value = div.shift;
            self.st.divider = None;
            self.pipeline.update_units(&self.st);
            self.schedule(div.result);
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
        tick: Option<&mut Tick>,
    ) {
        if let Some(redirect) = slot {
            self.flush_fetch(redirect.target);
            self.st.refill = redirect.refill;
        }
        if self.st.ctrl & STEP != 0 && self.st.redirect.is_none() {
            self.st.step_go = false;
        }
        if let Some(tick) = tick {
            tick.issue = Some(Issue {
                pc,
                word,
                literals,
                bank,
                next_pc: self.pc(),
            });
        }
    }

    fn continue_immediate(&mut self, tick: Option<&mut Tick>) {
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
        tick: Option<&mut Tick>,
        debug: Option<&mut DebugTick>,
    ) -> bool {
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
        let operand = self.memory_for(inst, s, d, result, self.st.redirect.is_some());
        let memory = operand.map(|(memory, _)| memory);
        if memory.is_some_and(|access| !self.can_enqueue(access)) {
            return false;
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
            return true;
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
        true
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
            Op::Div => {
                self.st.divider = Some(Divide {
                    result,
                    divisor: i64::from(s),
                    work: if self.st.divctrl == DivideMode::Fixed {
                        i64::from(d >> 16)
                    } else {
                        0
                    },
                    shift: if self.st.divctrl == DivideMode::Fixed {
                        d << 16
                    } else {
                        d
                    },
                    left: 32,
                });
                self.pipeline.update_units(&self.st);
            }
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

    fn enabled_irqs(&self) -> u8 {
        let enables = (((self.st.flags >> 4) & 31) as u8) | (((self.st.flags >> 11) & 32) as u8);
        self.st.irq & enables
    }

    fn try_irq(&mut self, tick: &mut Tick) -> bool {
        let eligible = self.enabled_irqs();
        if eligible == 0
            || self.st.flags & IMASK != 0
            || self.st.mac_chain
            || self.st.redirect.is_some()
            || self.st.old_bank.is_some()
            || self.st.ctrl & STEP != 0
        {
            return false;
        }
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
        let source = 7 - (eligible.leading_zeros() & 7) as u8;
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
        self.tick_inner::<false>(bus, host_local_busy, None)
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
        let tick = self.tick_inner::<true>(bus, host_local_busy, Some(&mut debug));
        (tick, debug)
    }

    fn tick_inner<const DEBUG: bool>(
        &mut self,
        bus: &mut impl Bus,
        host_local_busy: bool,
        mut debug: Option<&mut DebugTick>,
    ) -> Tick {
        self.pipeline.valid = false;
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
        let local_busy = self.advance_memory::<DEBUG>(
            bus,
            host_local_busy,
            &mut tick,
            if DEBUG { debug.as_deref_mut() } else { None },
        );
        let matrix_busy = self.st.matrix.is_some();
        if matrix_busy && !local_busy {
            self.advance_matrix::<DEBUG>(if DEBUG { debug.as_deref_mut() } else { None });
        }
        let retiring = self.ready_result::<false>();
        let mut retiring_reg = NO_REG;
        if let Some(slot) = retiring {
            retiring_reg = self.st.results[slot].map_or(NO_REG, |r| r.register);
            tick.commit = self.commit(slot);
        }
        let late_operand = self.read_indexed_store(if DEBUG { debug.as_deref_mut() } else { None });
        if self.running()
            && !matrix_busy
            && !self.irq_stack_pending()
            && !self.flags_store_pending()
        {
            if self.st.refill != 0 {
                self.st.refill -= 1;
            } else if self.st.immediate.is_some() {
                self.continue_immediate(Some(&mut tick));
                if tick.commit.is_none() {
                    tick.commit = self
                        .ready_result::<false>()
                        .and_then(|slot| self.commit(slot));
                }
            } else if !self.try_irq(&mut tick)
                && self.st.words_ready > 0
                && !late_operand
                && (retiring.is_none() || self.ready_result::<false>().is_none())
            {
                // Retirement has removed the producer the scoreboard used to
                // exclude. Its destination still occupies the write port.
                let bank = self.active_bank();
                let word = self.st.words[0];
                let inst = decode(self.variant(), word);
                if self.can_issue::<false>(inst, bank, retiring_reg) {
                    self.issue::<DEBUG>(
                        inst,
                        bank,
                        word,
                        Some(&mut tick),
                        if DEBUG { debug } else { None },
                    );
                }
            }
        }
        if !local_busy && !matrix_busy && !self.irq_stack_pending() && tick.transfer.is_none() {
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
