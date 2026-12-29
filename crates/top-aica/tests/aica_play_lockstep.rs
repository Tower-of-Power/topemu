// SPDX-License-Identifier: MPL-2.0
//! Exact-vs-Play lockstep acceptance suite for Dreamcast `AICA-18`
//! (`top_aica::AicaArmPlayEngine` + `AicaArmBlockExecutor` + `top_block::LockstepHarness`).
//!
//! Because `top-aica` is a `chip` crate (`tools/arch_lint.py` forbids
//! chip-to-chip edges to `top-arm`), this suite pairs the real `top_aica::Chip`
//! and 2 MiB sound RAM with a complete, cycle-accurate ARM7DI (`ARMv3`,
//! little-endian, 37-register banked file + 3-stage pipeline) reference model
//! implementing `AicaArmHost`. A companion suite in
//! `crates/top-dc/tests/aica_play_lockstep.rs` additionally locks against the
//! production `top_arm::armv3::Arm60` core and checks raw `Arm60State` parity.

use std::convert::Infallible;
use std::num::NonZeroU64;

use top_aica::arm_play::{
    AicaArmDecodedOp, AicaArmHost, AicaArmOpClass, AicaArmPlayEngine, AicaArmStepResult,
    AicaPlayConfig, booth_multiply_cycles, decode_arm7di_op, eval_arm_condition,
    exact_instruction_cycles, pack_arm_mode,
};
use top_aica::common::{ARM_ENABLE, ARM_LEVEL, ARM_PENDING, ARM_RESET, MASTER};
use top_aica::{
    ARM_REGISTER_BASE, ArmTarget, Chip, Effect, Interrupt, SOUND_RAM_LEN, Side, WaveRamGeometry,
};
use top_block::{
    ArchStateSnapshot, BlockBudget, BlockExit, BusEvent, BusEventKind, DivergenceKind,
    EvictionPolicy, ExceptionEvent, FallbackReason, LockstepError, LockstepHarness, LockstepStep,
    LockstepSubject, StepTrace,
};
use top_time::{DcTimebase, Time};

const CYCLE_TICKS: u64 = DcTimebase::AUDIO_CLOCK;

const FLAG_N: u32 = 1 << 31;
const FLAG_Z: u32 = 1 << 30;
const FLAG_C: u32 = 1 << 29;
const FLAG_V: u32 = 1 << 28;
const FLAGS_MASK: u32 = FLAG_N | FLAG_Z | FLAG_C | FLAG_V;
const BIT_I: u32 = 1 << 7;
const BIT_F: u32 = 1 << 6;
const PSR_MASK: u32 = 0xF000_00DF;

const MODE_USR32: u32 = 0x10;
const MODE_FIQ32: u32 = 0x11;
const MODE_IRQ32: u32 = 0x12;
const MODE_SVC32: u32 = 0x13;
const MODE_ABT32: u32 = 0x17;
const MODE_UND32: u32 = 0x1B;

/// ARM7DI instruction encoding helpers.
const fn b_off(pc: u32, target: u32, link: bool) -> u32 {
    let delta = target.wrapping_sub(pc.wrapping_add(8));
    let imm24 = (delta >> 2) & 0x00FF_FFFF;
    0xEA00_0000 | (if link { 1 << 24 } else { 0 }) | imm24
}

const fn b_cond(cond: u32, pc: u32, target: u32) -> u32 {
    let delta = target.wrapping_sub(pc.wrapping_add(8));
    let imm24 = (delta >> 2) & 0x00FF_FFFF;
    (cond << 28) | 0x0A00_0000 | imm24
}

const fn mode_bank_slot(mode: u32) -> usize {
    match mode & 0x1F {
        MODE_USR32 => 0,
        MODE_FIQ32 => 1,
        MODE_IRQ32 => 2,
        MODE_ABT32 => 4,
        MODE_UND32 => 5,
        _ => 3, // MODE_SVC32 and fallback
    }
}

const fn mode_spsr_slot(mode: u32) -> Option<usize> {
    match mode & 0x1F {
        MODE_FIQ32 => Some(0),
        MODE_SVC32 => Some(1),
        MODE_ABT32 => Some(2),
        MODE_IRQ32 => Some(3),
        MODE_UND32 => Some(4),
        _ => None,
    }
}

#[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]
fn shift_imm(shift_type: u32, value: u32, amount: u32, carry_in: bool) -> (u32, bool) {
    match shift_type & 3 {
        0 => {
            if amount == 0 {
                (value, carry_in)
            } else {
                (value << amount, ((value >> (32 - amount)) & 1) != 0)
            }
        }
        1 => {
            if amount == 0 {
                (0, (value >> 31) != 0)
            } else {
                (value >> amount, ((value >> (amount - 1)) & 1) != 0)
            }
        }
        2 => {
            if amount == 0 {
                let sign = (value >> 31) != 0;
                (if sign { u32::MAX } else { 0 }, sign)
            } else {
                (
                    (value as i32 >> amount) as u32,
                    ((value >> (amount - 1)) & 1) != 0,
                )
            }
        }
        _ => {
            if amount == 0 {
                ((u32::from(carry_in) << 31) | (value >> 1), (value & 1) != 0)
            } else {
                let r = value.rotate_right(amount);
                (r, (r >> 31) != 0)
            }
        }
    }
}

#[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]
fn shift_reg(shift_type: u32, value: u32, amount: u32, carry_in: bool) -> (u32, bool) {
    let amount = amount & 0xFF;
    if amount == 0 {
        return (value, carry_in);
    }
    match shift_type & 3 {
        0 => match amount.cmp(&32) {
            core::cmp::Ordering::Less => (value << amount, ((value >> (32 - amount)) & 1) != 0),
            core::cmp::Ordering::Equal => (0, (value & 1) != 0),
            core::cmp::Ordering::Greater => (0, false),
        },
        1 => match amount.cmp(&32) {
            core::cmp::Ordering::Less => (value >> amount, ((value >> (amount - 1)) & 1) != 0),
            core::cmp::Ordering::Equal => (0, (value >> 31) != 0),
            core::cmp::Ordering::Greater => (0, false),
        },
        2 => {
            if amount < 32 {
                (
                    (value as i32 >> amount) as u32,
                    ((value >> (amount - 1)) & 1) != 0,
                )
            } else {
                let sign = (value >> 31) != 0;
                (if sign { u32::MAX } else { 0 }, sign)
            }
        }
        _ => {
            let rot = amount & 31;
            if rot == 0 {
                (value, (value >> 31) != 0)
            } else {
                let r = value.rotate_right(rot);
                (r, (r >> 31) != 0)
            }
        }
    }
}

#[allow(clippy::cast_possible_truncation)]
fn add_with_carry(lhs: u32, rhs: u32, carry_in: bool) -> (u32, bool, bool) {
    let sum = u64::from(lhs) + u64::from(rhs) + u64::from(carry_in);
    let res = sum as u32;
    let carry = (sum >> 32) != 0;
    let overflow = ((!(lhs ^ rhs)) & (lhs ^ res) & FLAG_N) != 0;
    (res, carry, overflow)
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum PlayMutant {
    #[default]
    None,
    CorruptAluResult,
    OffByOneCycle,
    SkipArmWriteInvalidation,
    SkipHostWriteInvalidation,
    DropMmioEvent,
    IgnoreForcedFallback,
    MissExceptionEvent,
}

/// Complete ARM7DI (`ARMv3`, little-endian) + real `top_aica::Chip` + 2 MiB sound RAM model.
#[derive(Clone, Debug)]
struct AicaArmSystem {
    r: [u32; 16],
    cpsr: u32,
    spsr: [u32; 5],
    bank: [[u32; 2]; 6],
    fiq_hi: [u32; 5],
    pipe: [u32; 2],
    at_boundary: bool,
    chip: Chip,
    ram: Vec<u8>,
    geometry: WaveRamGeometry,
    irq_line: bool,
    cycles: u64,
    time: Time,
    bus_log: Vec<BusEvent>,
    exc_log: Vec<ExceptionEvent>,
    mutant: PlayMutant,
}

impl AicaArmSystem {
    fn new(program: &[(u32, &[u32])]) -> Self {
        let mut sys = Self {
            r: [0; 16],
            cpsr: MODE_SVC32 | BIT_I | BIT_F,
            spsr: [0; 5],
            bank: [[0; 2]; 6],
            fiq_hi: [0; 5],
            pipe: [0; 2],
            at_boundary: false,
            chip: Chip::RESET,
            ram: vec![0; SOUND_RAM_LEN as usize],
            geometry: WaveRamGeometry::DREAMCAST,
            irq_line: false,
            cycles: 0,
            time: Time::dc(0),
            bus_log: Vec::new(),
            exc_log: Vec::new(),
            mutant: PlayMutant::None,
        };
        for &(addr, words) in program {
            for (i, &w) in words.iter().enumerate() {
                let off = u32::try_from(i).expect("program length fits u32") * 4;
                sys.write_ram_word_raw(addr + off, w);
            }
        }
        sys
    }

    fn write_ram_word_raw(&mut self, addr: u32, value: u32) {
        let base = self.geometry.wrap(addr & !3) as usize;
        self.ram[base..base + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn read_ram_word_raw(&self, addr: u32) -> u32 {
        let base = self.geometry.wrap(addr & !3) as usize;
        u32::from_le_bytes(self.ram[base..base + 4].try_into().expect("4 bytes"))
    }

    fn hold_reset(&mut self) {
        self.r = [0; 16];
        self.cpsr = MODE_SVC32 | BIT_I | BIT_F;
        self.spsr = [0; 5];
        self.bank = [[0; 2]; 6];
        self.fiq_hi = [0; 5];
        self.pipe = [0; 2];
        self.at_boundary = false;
    }

    fn reg_in(&self, mode: u32, idx: usize) -> u32 {
        let cur_slot = mode_bank_slot(self.cpsr);
        let slot = mode_bank_slot(mode);
        match idx {
            8..=12 if (cur_slot == 1) != (slot == 1) => self.fiq_hi[idx - 8],
            13..=14 if slot != cur_slot => self.bank[slot][idx - 13],
            _ => self.r[idx],
        }
    }

    fn set_cpsr(&mut self, value: u32) {
        let old_slot = mode_bank_slot(self.cpsr);
        let new_mode = match value & 0x1F {
            MODE_USR32 | MODE_FIQ32 | MODE_IRQ32 | MODE_SVC32 | MODE_ABT32 | MODE_UND32 => {
                value & 0x1F
            }
            _ => self.cpsr & 0x1F,
        };
        let new_slot = mode_bank_slot(new_mode);
        if old_slot != new_slot {
            self.bank[old_slot] = [self.r[13], self.r[14]];
            [self.r[13], self.r[14]] = self.bank[new_slot];
            if (old_slot == 1) != (new_slot == 1) {
                self.r[8..13].swap_with_slice(&mut self.fiq_hi);
            }
        }
        self.cpsr = (value & (PSR_MASK & !0x1F)) | new_mode;
    }

    fn bus_fetch_word(&mut self, addr: u32) -> u32 {
        self.chip.read_arm_word(addr & !3, self.geometry, &self.ram)
    }

    fn refill_from(&mut self, target: u32) {
        let t = target & !3;
        self.pipe[0] = self.bus_fetch_word(t);
        self.pipe[1] = self.bus_fetch_word(t.wrapping_add(4));
        self.r[15] = t.wrapping_add(8);
        self.at_boundary = true;
    }

    fn enter_exception(&mut self, vector: u32, new_mode: u32, mask_fiq: bool, lr: u32) {
        let old_cpsr = self.cpsr;
        self.set_cpsr((old_cpsr & !0x1F) | new_mode | BIT_I | if mask_fiq { BIT_F } else { 0 });
        if let Some(slot) = mode_spsr_slot(new_mode) {
            self.spsr[slot] = old_cpsr;
        }
        self.r[14] = lr;
        self.refill_from(vector);
    }

    fn snapshot(&self) -> ArchStateSnapshot {
        const REG_NAMES: [&str; 16] = [
            "R0", "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10", "R11", "R12", "R13",
            "R14", "R15",
        ];
        const BANKS: [(u32, &str, &str); 6] = [
            (MODE_USR32, "R13_usr", "R14_usr"),
            (MODE_FIQ32, "R13_fiq", "R14_fiq"),
            (MODE_IRQ32, "R13_irq", "R14_irq"),
            (MODE_SVC32, "R13_svc", "R14_svc"),
            (MODE_ABT32, "R13_abt", "R14_abt"),
            (MODE_UND32, "R13_und", "R14_und"),
        ];
        const FIQ_HI: [&str; 5] = ["R8_fiq", "R9_fiq", "R10_fiq", "R11_fiq", "R12_fiq"];

        let pc = if self.chip.common.arm_reset {
            0
        } else if self.at_boundary {
            self.r[15].wrapping_sub(8)
        } else {
            0
        };
        let mode = pack_arm_mode(
            self.cpsr,
            self.chip.common.arm_reset,
            self.at_boundary,
            self.chip.common.memory_readable(Side::Arm),
            self.chip.common.memory_writable(Side::Arm),
        );
        let mut snap = ArchStateSnapshot::new(u64::from(pc), self.cycles, self.time)
            .with_mode(mode)
            .with_asid(0)
            .with_flags(u64::from(self.cpsr >> 28))
            .with_reg("CPSR", u64::from(self.cpsr))
            .with_reg("SPSR_fiq", u64::from(self.spsr[0]))
            .with_reg("SPSR_svc", u64::from(self.spsr[1]))
            .with_reg("SPSR_abt", u64::from(self.spsr[2]))
            .with_reg("SPSR_irq", u64::from(self.spsr[3]))
            .with_reg("SPSR_und", u64::from(self.spsr[4]));

        for (i, name) in REG_NAMES.into_iter().enumerate() {
            snap = snap.with_reg(name, u64::from(self.r[i]));
        }
        for (m, r13, r14) in BANKS {
            snap = snap
                .with_reg(r13, u64::from(self.reg_in(m, 13)))
                .with_reg(r14, u64::from(self.reg_in(m, 14)));
        }
        for (i, name) in FIQ_HI.into_iter().enumerate() {
            snap = snap.with_reg(name, u64::from(self.reg_in(MODE_FIQ32, 8 + i)));
        }
        snap
    }

    fn advance_time(&mut self, cycles: u64) {
        self.cycles += cycles;
        self.time = Time::dc(self.time.edge + cycles * CYCLE_TICKS);
    }

    fn next_exact_cost(&self) -> Option<u64> {
        if self.chip.common.arm_reset {
            return None;
        }
        if !self.at_boundary {
            let w0 = if self.chip.common.memory_readable(Side::Arm) {
                self.read_ram_word_raw(0)
            } else {
                0
            };
            let d = decode_arm7di_op(0, 0, w0);
            let rs_val = if d.rs == 15 {
                12
            } else {
                self.r[usize::from(d.rs)]
            };
            return Some(2 + exact_instruction_cycles(&d, self.cpsr, rs_val));
        }
        if (self.chip.common.arm_interrupt() && (self.cpsr & BIT_F) == 0)
            || (self.irq_line && (self.cpsr & BIT_I) == 0)
        {
            return Some(3);
        }
        let pc = self.r[15].wrapping_sub(8);
        let d = decode_arm7di_op(pc, pc, self.pipe[0]);
        let rs_val = if d.rs == 15 {
            pc.wrapping_add(12)
        } else {
            self.r[usize::from(d.rs)]
        };
        Some(exact_instruction_cycles(&d, self.cpsr, rs_val))
    }

    #[allow(clippy::too_many_lines)]
    fn step_one(&mut self, override_op: Option<u32>) -> AicaArmStepResult {
        if self.chip.common.arm_reset {
            return AicaArmStepResult::default();
        }
        let mut extra_refill_cycles = 0_u64;
        if !self.at_boundary {
            self.refill_from(0);
            extra_refill_cycles = 2;
        }

        let pc = self.r[15].wrapping_sub(8);

        // Interrupt priority: FIQ > IRQ.
        if self.chip.common.arm_interrupt() && (self.cpsr & BIT_F) == 0 {
            if self.mutant != PlayMutant::MissExceptionEvent {
                self.exc_log.push(ExceptionEvent {
                    cycle: self.cycles,
                    vector: 0x1C,
                    fault_address: Some(u64::from(pc)),
                });
            }
            self.enter_exception(0x1C, MODE_FIQ32, true, pc.wrapping_add(4));
            let cycles = extra_refill_cycles + 3;
            self.advance_time(cycles);
            return AicaArmStepResult {
                cycles,
                retired: false,
                exception_vector: Some(0x1C),
                nonsequential_pc: true,
                ..AicaArmStepResult::default()
            };
        }
        if self.irq_line && (self.cpsr & BIT_I) == 0 {
            if self.mutant != PlayMutant::MissExceptionEvent {
                self.exc_log.push(ExceptionEvent {
                    cycle: self.cycles,
                    vector: 0x18,
                    fault_address: Some(u64::from(pc)),
                });
            }
            self.enter_exception(0x18, MODE_IRQ32, false, pc.wrapping_add(4));
            let cycles = extra_refill_cycles + 3;
            self.advance_time(cycles);
            return AicaArmStepResult {
                cycles,
                retired: false,
                exception_vector: Some(0x18),
                nonsequential_pc: true,
                ..AicaArmStepResult::default()
            };
        }

        let word = override_op.unwrap_or(self.pipe[0]);
        // Advance 3-stage pipeline: fetch R15 (`pc + 8`).
        let fetched = self.bus_fetch_word(self.r[15]);
        self.pipe = [self.pipe[1], fetched];
        self.r[15] = self.r[15].wrapping_add(4);

        let d = decode_arm7di_op(pc, self.geometry.wrap(pc), word);
        if !eval_arm_condition(d.cond, self.cpsr) {
            let cycles = extra_refill_cycles + 1;
            self.advance_time(cycles);
            return AicaArmStepResult {
                cycles,
                retired: true,
                ..AicaArmStepResult::default()
            };
        }

        let mut res = AicaArmStepResult {
            retired: true,
            ..AicaArmStepResult::default()
        };

        let insn_cycles: u64 = match d.class {
            AicaArmOpClass::DpImm | AicaArmOpClass::DpReg => {
                let carry_in = (self.cpsr & FLAG_C) != 0;
                let v_in = (self.cpsr & FLAG_V) != 0;
                let reg_shift = d.class == AicaArmOpClass::DpReg && (word & 0x10) != 0;
                let pc_off = if reg_shift { 12 } else { 8 };
                let left = if d.rn == 15 {
                    pc.wrapping_add(pc_off)
                } else {
                    self.r[usize::from(d.rn)]
                };
                let (right, sc) = if d.class == AicaArmOpClass::DpImm {
                    let v = (word & 0xFF).rotate_right(((word >> 8) & 0xF) * 2);
                    let sc = if (word & 0xF00) == 0 {
                        carry_in
                    } else {
                        (v >> 31) != 0
                    };
                    (v, sc)
                } else {
                    let rm_v = if d.rm == 15 {
                        pc.wrapping_add(pc_off)
                    } else {
                        self.r[usize::from(d.rm)]
                    };
                    let st = (word >> 5) & 3;
                    if reg_shift {
                        shift_reg(st, rm_v, self.r[usize::from(d.rs)] & 0xFF, carry_in)
                    } else {
                        shift_imm(st, rm_v, (word >> 7) & 31, carry_in)
                    }
                };
                let opc = (word >> 21) & 0xF;
                let (mut val, cout, ovf) = match opc {
                    0 | 8 => (left & right, sc, v_in),
                    1 | 9 => (left ^ right, sc, v_in),
                    2 | 10 => add_with_carry(left, !right, true),
                    3 => add_with_carry(right, !left, true),
                    4 | 11 => add_with_carry(left, right, false),
                    5 => add_with_carry(left, right, carry_in),
                    6 => add_with_carry(left, !right, carry_in),
                    7 => add_with_carry(right, !left, carry_in),
                    12 => (left | right, sc, v_in),
                    13 => (right, sc, v_in),
                    14 => (left & !right, sc, v_in),
                    _ => (!right, sc, v_in),
                };
                if self.mutant == PlayMutant::CorruptAluResult && opc == 4 {
                    val = val.wrapping_add(1);
                }
                let set = (word & (1 << 20)) != 0;
                let is_test = (8..=11).contains(&opc);
                if set && d.rd != 15 {
                    self.cpsr = (self.cpsr & !FLAGS_MASK)
                        | (val & FLAG_N)
                        | (u32::from(val == 0) * FLAG_Z)
                        | (u32::from(cout) * FLAG_C)
                        | (u32::from(ovf) * FLAG_V);
                }
                let mut cyc = 1 + u64::from(reg_shift);
                if !is_test {
                    if d.rd == 15 {
                        if set {
                            if let Some(slot) = mode_spsr_slot(self.cpsr) {
                                let saved = self.spsr[slot];
                                self.set_cpsr(saved);
                            }
                        }
                        self.refill_from(val);
                        res.nonsequential_pc = true;
                        cyc += 2;
                    } else {
                        self.r[usize::from(d.rd)] = val;
                    }
                }
                cyc
            }
            AicaArmOpClass::Mrs => {
                let spsr = (word & (1 << 22)) != 0;
                let v = if spsr {
                    mode_spsr_slot(self.cpsr).map_or(self.cpsr, |s| self.spsr[s])
                } else {
                    self.cpsr
                };
                self.r[usize::from(d.rd)] = v;
                1
            }
            AicaArmOpClass::MsrReg | AicaArmOpClass::MsrImm => {
                let val = if d.class == AicaArmOpClass::MsrImm {
                    (word & 0xFF).rotate_right(((word >> 8) & 0xF) * 2)
                } else {
                    self.r[usize::from(d.rm)]
                };
                let mut mask = if (word & (1 << 19)) != 0 {
                    FLAGS_MASK
                } else {
                    0
                };
                if (word & (1 << 16)) != 0 && (self.cpsr & 0x1F) != MODE_USR32 {
                    mask |= PSR_MASK & !FLAGS_MASK;
                }
                if (word & (1 << 22)) != 0 {
                    if let Some(slot) = mode_spsr_slot(self.cpsr) {
                        self.spsr[slot] = (self.spsr[slot] & !mask) | (val & mask);
                    }
                } else {
                    self.set_cpsr((self.cpsr & !mask) | (val & mask));
                }
                1
            }
            AicaArmOpClass::Mul => {
                let rs_v = self.r[usize::from(d.rs)];
                let prod = self.r[usize::from(d.rm)].wrapping_mul(rs_v);
                let out = if (word & (1 << 21)) != 0 {
                    prod.wrapping_add(self.r[((word >> 12) & 0xF) as usize])
                } else {
                    prod
                };
                self.r[usize::from(d.rd)] = out;
                if (word & (1 << 20)) != 0 {
                    self.cpsr = (self.cpsr & !(FLAG_N | FLAG_Z))
                        | (out & FLAG_N)
                        | (u32::from(out == 0) * FLAG_Z);
                }
                1 + u64::from(booth_multiply_cycles(rs_v))
            }
            AicaArmOpClass::Single => {
                let base = if d.rn == 15 {
                    pc.wrapping_add(8)
                } else {
                    self.r[usize::from(d.rn)]
                };
                let offset = if (word & (1 << 25)) != 0 {
                    shift_imm(
                        (word >> 5) & 3,
                        self.r[usize::from(d.rm)],
                        (word >> 7) & 31,
                        (self.cpsr & FLAG_C) != 0,
                    )
                    .0
                } else {
                    word & 0xFFF
                };
                let updated = if (word & (1 << 23)) != 0 {
                    base.wrapping_add(offset)
                } else {
                    base.wrapping_sub(offset)
                };
                let pre = (word & (1 << 24)) != 0;
                let wb = !pre || (word & (1 << 21)) != 0;
                let addr = if pre { updated } else { base };

                if d.is_store {
                    let val = if d.rd == 15 {
                        pc.wrapping_add(12)
                    } else {
                        self.r[usize::from(d.rd)]
                    };
                    if wb && d.rn != 15 {
                        self.r[usize::from(d.rn)] = updated;
                    }
                    self.do_arm_write(addr, d.is_byte, val, &mut res);
                    2
                } else {
                    let loaded = self.do_arm_read(addr, d.is_byte, &mut res);
                    if wb && d.rn != 15 && d.rn != d.rd {
                        self.r[usize::from(d.rn)] = updated;
                    }
                    if d.rd == 15 {
                        self.refill_from(loaded);
                        res.nonsequential_pc = true;
                        5
                    } else {
                        self.r[usize::from(d.rd)] = loaded;
                        3
                    }
                }
            }
            AicaArmOpClass::Block => {
                let list = (word & 0xFFFF) as u16;
                let count = if list == 0 { 1 } else { list.count_ones() };
                let span = if list == 0 { 64 } else { 4 * count };
                let up = (word & (1 << 23)) != 0;
                let pre = (word & (1 << 24)) != 0;
                let wb = (word & (1 << 21)) != 0;
                let base = self.r[usize::from(d.rn)];
                let (first, updated) = if up {
                    (base, base.wrapping_add(span))
                } else {
                    let low = base.wrapping_sub(span);
                    (low, low)
                };
                let mut addr = first.wrapping_add(4 * u32::from(pre == up));
                let mut rem = if list == 0 { 1 << 15 } else { list };
                let mut first_beat = true;
                let mut loaded_pc = None;
                while rem != 0 {
                    let reg = rem.trailing_zeros() as usize;
                    rem &= rem - 1;
                    if d.is_store {
                        let v = if reg == 15 {
                            pc.wrapping_add(12)
                        } else if reg == usize::from(d.rn) && wb && !first_beat {
                            updated
                        } else {
                            self.r[reg]
                        };
                        self.do_arm_write(addr, false, v, &mut res);
                    } else {
                        let v = self.do_arm_read(addr, false, &mut res);
                        if reg == 15 {
                            loaded_pc = Some(v);
                        } else {
                            self.r[reg] = v;
                        }
                    }
                    if first_beat && wb && d.rn != 15 {
                        self.r[usize::from(d.rn)] = updated;
                    }
                    first_beat = false;
                    addr = addr.wrapping_add(4);
                }
                if let Some(target) = loaded_pc {
                    if (word & (1 << 22)) != 0 {
                        if let Some(slot) = mode_spsr_slot(self.cpsr) {
                            let saved = self.spsr[slot];
                            self.set_cpsr(saved);
                        }
                    }
                    self.refill_from(target);
                    res.nonsequential_pc = true;
                    u64::from(count) + 4
                } else if d.is_store {
                    u64::from(count) + 1
                } else {
                    u64::from(count) + 2
                }
            }
            AicaArmOpClass::Branch => {
                if d.is_link_branch {
                    self.r[14] = pc.wrapping_add(4);
                }
                self.refill_from(d.branch_target);
                res.nonsequential_pc = true;
                if self.mutant == PlayMutant::OffByOneCycle {
                    2
                } else {
                    3
                }
            }
            AicaArmOpClass::Swi => {
                if self.mutant != PlayMutant::MissExceptionEvent {
                    self.exc_log.push(ExceptionEvent {
                        cycle: self.cycles,
                        vector: 0x08,
                        fault_address: Some(u64::from(pc)),
                    });
                }
                self.enter_exception(0x08, MODE_SVC32, false, pc.wrapping_add(4));
                res.exception_vector = Some(0x08);
                res.nonsequential_pc = true;
                3
            }
            AicaArmOpClass::Swp => {
                let addr = self.r[usize::from(d.rn)];
                let old = self.do_arm_read(addr, d.is_byte, &mut res);
                self.do_arm_write(addr, d.is_byte, self.r[usize::from(d.rm)], &mut res);
                self.r[usize::from(d.rd)] = old;
                4
            }
            AicaArmOpClass::Coprocessor | AicaArmOpClass::Undefined => {
                if self.mutant != PlayMutant::MissExceptionEvent {
                    self.exc_log.push(ExceptionEvent {
                        cycle: self.cycles,
                        vector: 0x04,
                        fault_address: Some(u64::from(pc)),
                    });
                }
                self.enter_exception(0x04, MODE_UND32, false, pc.wrapping_add(4));
                res.exception_vector = Some(0x04);
                res.nonsequential_pc = true;
                4
            }
        };

        res.cycles = extra_refill_cycles + insn_cycles;
        self.advance_time(res.cycles);
        res
    }

    fn do_arm_read(&mut self, addr: u32, is_byte: bool, res: &mut AicaArmStepResult) -> u32 {
        match ArmTarget::of_with(addr, self.geometry) {
            ArmTarget::Memory(_) => {
                if is_byte {
                    u32::from(self.chip.read_arm_byte(addr, self.geometry, &self.ram))
                } else {
                    self.chip
                        .read_arm_word(addr, self.geometry, &self.ram)
                        .rotate_right(8 * (addr & 3))
                }
            }
            ArmTarget::Register(_) => {
                let val = if is_byte {
                    u32::from(self.chip.read_arm_byte(addr, self.geometry, &self.ram))
                } else {
                    self.chip
                        .read_arm_word(addr, self.geometry, &self.ram)
                        .rotate_right(8 * (addr & 3))
                };
                res.mmio_address.get_or_insert(addr);
                if self.mutant != PlayMutant::DropMmioEvent {
                    self.bus_log.push(BusEvent {
                        cycle: self.cycles,
                        kind: BusEventKind::DeviceIo,
                        address: u64::from(addr),
                        width: if is_byte { 1 } else { 4 },
                        value: u64::from(val),
                    });
                }
                val
            }
            ArmTarget::Open => 0,
        }
    }

    fn do_arm_write(&mut self, addr: u32, is_byte: bool, val: u32, res: &mut AicaArmStepResult) {
        let width_u8 = if is_byte { 1_u8 } else { 4_u8 };
        match ArmTarget::of_with(addr, self.geometry) {
            ArmTarget::Memory(phys) => {
                if self.chip.common.memory_writable(Side::Arm) {
                    let aligned = if is_byte { phys } else { phys & !3 };
                    if is_byte {
                        let _ = self.chip.write_arm_bus_byte(
                            addr,
                            val.to_le_bytes()[0],
                            self.geometry,
                            &mut self.ram[..],
                        );
                    } else {
                        let _ = self.chip.write_arm_bus_word(
                            addr,
                            val,
                            self.geometry,
                            &mut self.ram[..],
                        );
                    }
                    if self.mutant != PlayMutant::SkipArmWriteInvalidation {
                        res.arm_ram_write = Some(match res.arm_ram_write {
                            None => (aligned, u32::from(width_u8)),
                            Some((lo, len)) => {
                                let new_lo = lo.min(aligned);
                                let new_hi = (lo + len).max(aligned + u32::from(width_u8));
                                (new_lo, new_hi - new_lo)
                            }
                        });
                    }
                    self.bus_log.push(BusEvent {
                        cycle: self.cycles,
                        kind: BusEventKind::Write,
                        address: u64::from(aligned),
                        width: width_u8,
                        value: if is_byte {
                            u64::from(val & 0xFF)
                        } else {
                            u64::from(val)
                        },
                    });
                }
            }
            ArmTarget::Register(_) => {
                res.mmio_address.get_or_insert(addr);
                if self.mutant != PlayMutant::DropMmioEvent {
                    self.bus_log.push(BusEvent {
                        cycle: self.cycles,
                        kind: BusEventKind::DeviceIo,
                        address: u64::from(addr),
                        width: width_u8,
                        value: if is_byte {
                            u64::from(val & 0xFF)
                        } else {
                            u64::from(val)
                        },
                    });
                }
                let effect = if is_byte {
                    self.chip.write_arm_bus_byte(
                        addr,
                        val.to_le_bytes()[0],
                        self.geometry,
                        &mut self.ram[..],
                    )
                } else {
                    self.chip
                        .write_arm_bus_word(addr, val, self.geometry, &mut self.ram[..])
                };
                if effect == Effect::StartDma {
                    let req = self.chip.common.dma_request();
                    self.chip.run_dma(self.geometry, &mut self.ram[..]);
                    if req.to_memory && req.length > 0 {
                        res.dma_ram_write = Some((req.memory_address, req.length));
                    }
                }
            }
            ArmTarget::Open => {}
        }
    }
}

impl AicaArmHost for AicaArmSystem {
    fn pc(&self) -> Option<u32> {
        if self.chip.common.arm_reset {
            None
        } else if self.at_boundary {
            Some(self.r[15].wrapping_sub(8))
        } else {
            Some(0)
        }
    }

    fn cpsr(&self) -> u32 {
        self.cpsr
    }

    fn reg(&self, index: usize) -> u32 {
        self.r.get(index).copied().unwrap_or(0)
    }

    fn pipe(&self) -> [u32; 2] {
        self.pipe
    }

    fn at_instruction_boundary(&self) -> bool {
        self.at_boundary
    }

    fn arm_reset(&self) -> bool {
        self.chip.common.arm_reset
    }

    fn irq_line(&self) -> bool {
        self.irq_line
    }

    fn fiq_line(&self) -> bool {
        self.chip.common.arm_interrupt()
    }

    fn memory_readable(&self) -> bool {
        self.chip.common.memory_readable(Side::Arm)
    }

    fn memory_writable(&self) -> bool {
        self.chip.common.memory_writable(Side::Arm)
    }

    fn geometry(&self) -> WaveRamGeometry {
        self.geometry
    }

    fn peek_sound_ram_word(&self, phys_offset: u32) -> u32 {
        self.read_ram_word_raw(phys_offset)
    }

    fn peek_sound_ram_byte(&self, phys_offset: u32) -> u8 {
        self.ram[self.geometry.wrap(phys_offset) as usize]
    }

    fn step_decoded_instruction(&mut self, op: &AicaArmDecodedOp) -> AicaArmStepResult {
        // Execute the cached pre-decoded opcode word so a missed invalidation
        // mutant genuinely runs stale code and triggers lockstep divergence.
        self.step_one(Some(op.word))
    }

    fn step_exact_instruction(&mut self) -> AicaArmStepResult {
        self.step_one(None)
    }

    fn advance_idle(
        &mut self,
        cycles: u64,
        _transfers: u32,
        _last_insn_pc: u32,
        _last_op: u32,
        _target_pc: u32,
    ) {
        self.advance_time(cycles);
    }
}

#[derive(Clone, Copy, Debug)]
enum AicaInput {
    /// Host SH-4 writes an AICA register (`offset`, `value`).
    HostWriteReg { offset: u32, value: u16 },
    /// Host SH-4 / G2 DMA writes a 32-bit word into sound RAM.
    HostDmaWriteWord { addr: u32, value: u32 },
    /// Set external IRQ line (in addition to AICA FIQ).
    SetIrq(bool),
    /// Trigger an AICA output sample tick (advances timers / raises Sample IRQ).
    ClockSample,
    /// Simulate savestate load / rewind restore (clears Play caches only).
    SimulateStateRestore,
}

fn apply_common_input(sys: &mut AicaArmSystem, input: AicaInput) -> (Option<(u32, u32)>, bool) {
    match input {
        AicaInput::HostWriteReg { offset, value } => {
            let effect = sys
                .chip
                .write_with(Side::Main, offset, value, sys.geometry, &sys.ram);
            let mut dma_write = None;
            let mut reset_changed = false;
            match effect {
                Effect::StartDma => {
                    let req = sys.chip.common.dma_request();
                    sys.chip.run_dma(sys.geometry, &mut sys.ram[..]);
                    if req.to_memory && req.length > 0 {
                        dma_write = Some((req.memory_address, req.length));
                    }
                }
                Effect::HoldArm => {
                    sys.hold_reset();
                    reset_changed = true;
                }
                Effect::ReleaseArm => {
                    reset_changed = true;
                }
                Effect::None => {}
            }
            (dma_write, reset_changed)
        }
        AicaInput::HostDmaWriteWord { addr, value } => {
            sys.chip
                .write_memory_u32(Side::Main, addr, value, sys.geometry, &mut sys.ram[..]);
            let phys = sys.geometry.wrap(addr & !3);
            sys.bus_log.push(BusEvent {
                cycle: sys.cycles,
                kind: BusEventKind::DmaWrite,
                address: u64::from(phys),
                width: 4,
                value: u64::from(value),
            });
            (Some((phys, 4)), false)
        }
        AicaInput::SetIrq(high) => {
            sys.irq_line = high;
            (None, false)
        }
        AicaInput::ClockSample => {
            let _ = sys.chip.sample_with([0, 0], sys.geometry, &mut sys.ram[..]);
            (None, false)
        }
        AicaInput::SimulateStateRestore => (None, false),
    }
}

struct ExactAicaSubject {
    sys: AicaArmSystem,
}

impl LockstepSubject for ExactAicaSubject {
    type Input = AicaInput;
    type Error = Infallible;

    fn apply_input(&mut self, input: Self::Input) {
        let _ = apply_common_input(&mut self.sys, input);
    }

    fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error> {
        let mut remaining = budget.max_cycles;
        if budget.max_instructions > 0 {
            while remaining > 0 {
                let Some(next_cost) = self.sys.next_exact_cost() else {
                    break;
                };
                if next_cost > remaining {
                    break;
                }
                let step = self.sys.step_one(None);
                if step.cycles == 0 {
                    break;
                }
                remaining = remaining.saturating_sub(step.cycles);
            }
        }
        Ok(StepTrace {
            snapshot: self.sys.snapshot(),
            bus_events: core::mem::take(&mut self.sys.bus_log),
            exceptions: core::mem::take(&mut self.sys.exc_log),
            fell_back_to_exact: false,
            fallback_reason: None,
            fallback_reasons: Vec::new(),
            idle_cycles_skipped: 0,
        })
    }

    fn snapshot(&self) -> ArchStateSnapshot {
        self.sys.snapshot()
    }
}

struct PlayAicaSubject {
    sys: AicaArmSystem,
    engine: AicaArmPlayEngine,
    device_sync_addresses: Vec<u64>,
    observed_fallbacks: Vec<FallbackReason>,
}

impl PlayAicaSubject {
    fn new(sys: AicaArmSystem, config: AicaPlayConfig) -> Self {
        Self {
            sys,
            engine: AicaArmPlayEngine::new(config),
            device_sync_addresses: Vec::new(),
            observed_fallbacks: Vec::new(),
        }
    }
}

impl LockstepSubject for PlayAicaSubject {
    type Input = AicaInput;
    type Error = Infallible;

    fn apply_input(&mut self, input: Self::Input) {
        if matches!(input, AicaInput::SimulateStateRestore) {
            self.engine.on_state_restore();
            return;
        }
        let (dma_write, reset_changed) = apply_common_input(&mut self.sys, input);
        if let Some((addr, len)) = dma_write {
            if self.sys.mutant != PlayMutant::SkipHostWriteInvalidation {
                let _ = self.engine.notify_host_ram_write(addr, len);
            }
        }
        if reset_changed {
            let _ = self
                .engine
                .notify_arm_reset_change(self.sys.chip.common.arm_reset);
        }
    }

    fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error> {
        let mut remaining = budget.max_cycles;
        let mut trace = StepTrace::from_snapshot(self.sys.snapshot());

        if budget.max_instructions > 0 {
            while remaining > 0 {
                let step_budget = BlockBudget::new(
                    self.sys.time,
                    budget.cycle_ticks,
                    remaining,
                    budget.max_instructions,
                )
                .with_idle_collapse(budget.allow_idle_collapse);

                let scheduled = self
                    .engine
                    .step(&mut self.sys, step_budget)
                    .expect("AicaArmPlayEngine obeys BlockDriver contract");

                if let Some(reason) = scheduled.fallback_reason {
                    trace.record_fallback(reason);
                    self.observed_fallbacks.push(reason);
                    // One-shot consumption for ForcedByTest.
                    if self.engine.forced_fallback() == Some(reason) {
                        self.engine.set_forced_fallback(None);
                    }
                }
                match scheduled.outcome.exit {
                    BlockExit::IdleWait { cycles_skipped } => {
                        trace.idle_cycles_skipped += cycles_skipped;
                    }
                    BlockExit::DeviceSync { address } => {
                        self.device_sync_addresses.push(address);
                    }
                    _ => {}
                }
                if scheduled.outcome.cycles_consumed == 0
                    && scheduled.outcome.instructions_retired == 0
                {
                    break;
                }
                remaining = remaining.saturating_sub(scheduled.outcome.cycles_consumed);
            }
        }

        trace.snapshot = self.sys.snapshot();
        trace.bus_events = core::mem::take(&mut self.sys.bus_log);
        trace.exceptions = core::mem::take(&mut self.sys.exc_log);
        Ok(trace)
    }

    fn snapshot(&self) -> ArchStateSnapshot {
        self.sys.snapshot()
    }

    fn set_forced_fallback(&mut self, reason: Option<FallbackReason>) {
        if self.sys.mutant == PlayMutant::IgnoreForcedFallback {
            self.engine.set_forced_fallback(None);
        } else {
            self.engine.set_forced_fallback(reason);
        }
    }
}

fn make_harness(
    program: &[(u32, &[u32])],
    config: AicaPlayConfig,
    mutant: PlayMutant,
) -> LockstepHarness<ExactAicaSubject, PlayAicaSubject> {
    let exact = ExactAicaSubject {
        sys: AicaArmSystem::new(program),
    };
    let mut play_sys = AicaArmSystem::new(program);
    play_sys.mutant = mutant;
    let play = PlayAicaSubject::new(play_sys, config);
    LockstepHarness::new(exact, play, NonZeroU64::new(CYCLE_TICKS).expect("non-zero"))
}

/// Multi-block program exercising loops, B/BL, conditional execution, MUL,
/// LDR/STR, LDM/STM, SWI, FIQ, and IRQ with banked registers.
fn build_rich_program() -> Vec<(u32, Vec<u32>)> {
    let vectors = vec![
        b_off(0x00, 0x040, false), // 0x00: Reset -> 0x40
        0xEAFF_FFFE,               // 0x04: Undef
        b_off(0x08, 0x100, false), // 0x08: SWI -> 0x100
        0xEAFF_FFFE,               // 0x0C: Prefetch abort
        0xEAFF_FFFE,               // 0x10: Data abort
        0xEAFF_FFFE,               // 0x14: Reserved
        b_off(0x18, 0x140, false), // 0x18: IRQ -> 0x140
        b_off(0x1C, 0x180, false), // 0x1C: FIQ -> 0x180
    ];

    // Main program at 0x040:
    let main_prog = vec![
        0xE10F_0000, // 0x40: MRS r0, CPSR
        0xE3C0_00C0, // 0x44: BIC r0, r0, #0xC0 (enable IRQ + FIQ)
        0xE129_F000, // 0x48: MSR CPSR_c, r0
        0xE3A0_D902, // 0x4C: MOV sp, #0x8000 (stack in wave RAM)
        0xE3A0_0006, // 0x50: MOV r0, #6 (loop counter)
        0xE3A0_1000, // 0x54: MOV r1, #0 (accumulator)
        0xE3A0_2003, // 0x58: MOV r2, #3
        0xE3A0_4A04, // 0x5C: MOV r4, #0x4000 (data buffer)
        // Loop at 0x60:
        0xE003_0290,              // 0x60: MUL r3, r0, r2
        0xE310_0001,              // 0x64: TST r0, #1
        0x1281_1005,              // 0x68: ADDNE r1, r1, #5
        0x0281_1002,              // 0x6C: ADDEQ r1, r1, #2
        0xE081_1003,              // 0x70: ADD r1, r1, r3
        0xE584_1000,              // 0x74: STR r1, [r4]
        0xE594_5000,              // 0x78: LDR r5, [r4]
        b_off(0x7C, 0x0C0, true), // 0x7C: BL subroutine (0xC0)
        0xE250_0001,              // 0x80: SUBS r0, r0, #1
        b_cond(1, 0x84, 0x60),    // 0x84: BNE 0x60
        0xEF00_0042,              // 0x88: SWI #0x42
        0xEAFF_FFFE,              // 0x8C: B . (idle wait!)
    ];

    // Subroutine at 0x0C0 (uses STMDB / LDMIA stack push/pop):
    let sub = vec![
        0xE92D_4006, // 0xC0: STMDB sp!, {r1, r2, lr}
        0xE285_5001, // 0xC4: ADD r5, r5, #1
        0xE8BD_8006, // 0xC8: LDMIA sp!, {r1, r2, pc}
    ];

    // SWI handler at 0x100:
    let swi = vec![
        0xE286_6011, // 0x100: ADD r6, r6, #0x11
        0xE1B0_F00E, // 0x104: MOVS pc, lr
    ];

    // IRQ handler at 0x140:
    let irq = vec![
        0xE287_7001, // 0x140: ADD r7, r7, #1
        0xE25E_F004, // 0x144: SUBS pc, lr, #4
    ];

    // FIQ handler at 0x180 (uses banked r8..r12 and acknowledges AICA MMIO!):
    let fiq = vec![
        0xE288_8001, // 0x180: ADD r8_fiq, r8_fiq, #1
        0xE3A0_9A05, // 0x184: MOV r9_fiq, #0x5000
        0xE589_8000, // 0x188: STR r8_fiq, [r9_fiq]
        0xE3A0_A880, // 0x18C: MOV r10_fiq, #0x800000
        0xE28A_BB0A, // 0x190: ADD r11_fiq, r10_fiq, #0x2800
        0xE3E0_C000, // 0x194: MVN r12_fiq, #0
        0xE58B_C0A4, // 0x198: STR r12_fiq, [r11_fiq, #0xA4] (ARM_RESET_PENDING)
        0xE3A0_C001, // 0x19C: MOV r12_fiq, #1
        0xE58B_C504, // 0x1A0: STR r12_fiq, [r11_fiq, #0x504] (ARM_CLEAR)
        0xE25E_F004, // 0x1A4: SUBS pc, lr, #4
    ];

    vec![
        (0x000, vectors),
        (0x040, main_prog),
        (0x0C0, sub),
        (0x100, swi),
        (0x140, irq),
        (0x180, fiq),
    ]
}

#[test]
fn lockstep_multi_block_loops_branches_conditionals_mem_and_exceptions() {
    let owned = build_rich_program();
    let slices: Vec<(u32, &[u32])> = owned.iter().map(|(a, v)| (*a, v.as_slice())).collect();
    let mut harness = make_harness(&slices, AicaPlayConfig::dreamcast(), PlayMutant::None);

    let script = [
        // Release ARM from reset, enable Sample + Software FIQ.
        LockstepStep::new(12, 8).with_input(AicaInput::HostWriteReg {
            offset: ARM_ENABLE,
            value: Interrupt::Software.mask() | Interrupt::Sample.mask(),
        }),
        LockstepStep::new(12, 8).with_input(AicaInput::HostWriteReg {
            offset: ARM_LEVEL,
            value: 0xFF,
        }),
        LockstepStep::new(64, 16).with_input(AicaInput::HostWriteReg {
            offset: ARM_RESET,
            value: 0,
        }),
        // Run loop + BL + conditionals + MUL + LDM/STM.
        LockstepStep::new(120, 16),
        // Inject level-sensitive IRQ pulse for one handler invocation, then clear IRQ.
        LockstepStep::new(10, 16).with_input(AicaInput::SetIrq(true)),
        LockstepStep::new(80, 16).with_input(AicaInput::SetIrq(false)),
        // Finish loop + SWI + enter `B .` idle loop.
        LockstepStep::new(200, 32),
        // Trigger AICA Sample FIQ while sitting in `B .` idle loop!
        LockstepStep::new(120, 32).with_input(AicaInput::ClockSample),
        // Trigger Software FIQ and return to idle.
        LockstepStep::new(120, 32).with_input(AicaInput::HostWriteReg {
            offset: ARM_PENDING,
            value: Interrupt::Software.mask(),
        }),
    ];

    let summary = harness
        .run_script(&script)
        .expect("Exact and Play must match bit-for-bit across loops, BL, SWI, IRQ, and FIQ");

    assert!(summary.total_exceptions >= 4, "SWI + IRQ + 2x FIQ taken");
    assert!(summary.idle_cycles_skipped > 0, "B . idle loop collapsed");
    assert!(harness.play().engine.stats().blocks_executed > 0);
    assert!(harness.play().engine.cache_stats().hits > 0);
    assert_eq!(harness.exact().sys.r[6], 0x11, "SWI handler ran");
    assert_eq!(harness.exact().sys.r[7], 1, "IRQ handler ran");
    assert_eq!(
        harness.exact().sys.read_ram_word_raw(0x5000),
        2,
        "FIQ ran twice"
    );
    assert!(
        !harness.play().device_sync_addresses.is_empty(),
        "FIQ MMIO ack emitted DeviceSync"
    );
    harness
        .play()
        .engine
        .cache()
        .verify_internal_consistency()
        .expect("cache metadata consistent");
}

#[test]
fn lockstep_idle_loop_mailbox_poll_interrupted_by_fiq_and_host_write() {
    let mailbox_addr: u32 = 0x3000;
    let vectors = vec![
        b_off(0x00, 0x040, false),
        0xEAFF_FFFE,
        0xEAFF_FFFE,
        0xEAFF_FFFE,
        0xEAFF_FFFE,
        0xEAFF_FFFE,
        0xEAFF_FFFE,
        b_off(0x1C, 0x080, false), // FIQ -> 0x80
    ];
    let main_prog = vec![
        0xE10F_0000, // 0x40: MRS r0, CPSR
        0xE3C0_0040, // 0x44: BIC r0, r0, #0x40 (unmask FIQ)
        0xE129_F000, // 0x48: MSR CPSR_c, r0
        0xE3A0_0A03, // 0x4C: MOV r0, #0x3000 (mailbox address in wave RAM)
        0xE3A0_10FF, // 0x50: MOV r1, #0xFF (non-zero so iter 0 updates r1)
        // Mailbox poll loop at 0x54 (LDR 3 + CMP 1 + BEQ 3 = 7 cycles/iter):
        0xE590_1000,           // 0x54: LDR r1, [r0]
        0xE351_0000,           // 0x58: CMP r1, #0
        b_cond(0, 0x5C, 0x54), // 0x5C: BEQ 0x54
        // Woken by host write!
        0xE281_2010, // 0x60: ADD r2, r1, #0x10
        0xE580_2004, // 0x64: STR r2, [r0, #4]
        0xEAFF_FFFE, // 0x68: B .
    ];
    let fiq = vec![
        0xE288_8001, // 0x80: ADD r8_fiq, r8_fiq, #1
        0xE3A0_A880, // 0x84: MOV r10_fiq, #0x800000
        0xE28A_BB0A, // 0x88: ADD r11_fiq, r10_fiq, #0x2800
        0xE3E0_C000, // 0x8C: MVN r12_fiq, #0
        0xE58B_C0A4, // 0x90: STR r12_fiq, [r11_fiq, #0xA4]
        0xE3A0_C001, // 0x94: MOV r12_fiq, #1
        0xE58B_C504, // 0x98: STR r12_fiq, [r11_fiq, #0x504]
        0xE25E_F004, // 0x9C: SUBS pc, lr, #4
    ];

    let mut harness = make_harness(
        &[(0x00, &vectors), (0x40, &main_prog), (0x80, &fiq)],
        AicaPlayConfig::dreamcast(),
        PlayMutant::None,
    );

    let script = [
        LockstepStep::new(10, 8).with_input(AicaInput::HostWriteReg {
            offset: ARM_ENABLE,
            value: Interrupt::Software.mask(),
        }),
        LockstepStep::new(10, 8).with_input(AicaInput::HostWriteReg {
            offset: ARM_LEVEL,
            value: 0xFF,
        }),
        // Release ARM and prime iteration 0 + collapse many 7-cycle mailbox polls!
        LockstepStep::new(250, 30).with_input(AicaInput::HostWriteReg {
            offset: ARM_RESET,
            value: 0,
        }),
        // Odd cycle horizon (not a multiple of 7!) to prove exact loop phase preservation.
        LockstepStep::new(97, 25),
        // Interrupt mailbox poll with AICA FIQ; returns to poll and resumes collapsing.
        LockstepStep::new(180, 30).with_input(AicaInput::HostWriteReg {
            offset: ARM_PENDING,
            value: Interrupt::Software.mask(),
        }),
        // Host SH-4 writes non-zero wake command to mailbox -> ARM exits poll immediately!
        LockstepStep::new(80, 30).with_input(AicaInput::HostDmaWriteWord {
            addr: mailbox_addr,
            value: 0x0000_0025,
        }),
    ];

    let summary = harness
        .run_script(&script)
        .expect("mailbox poll idle collapse must match Exact bit-for-bit");

    assert!(
        summary.idle_cycles_skipped >= 140,
        "expected substantial idle collapse, got {}",
        summary.idle_cycles_skipped
    );
    assert_eq!(
        harness.exact().sys.read_ram_word_raw(mailbox_addr + 4),
        0x35
    );
    assert_eq!(harness.exact().sys.reg_in(MODE_FIQ32, 8), 1);
}

#[test]
fn lockstep_mmio_poll_is_never_collapsed_and_mmio_fetch_never_cached() {
    // Poll an AICA MMIO register (`0x0080_28A0` ARM_PENDING) — must NEVER be
    // collapsed as a pure idle loop, and must emit DeviceSync!
    let prog = vec![
        0xE3A0_0880, // 0x00: MOV r0, #0x800000
        0xE280_0B0A, // 0x04: ADD r0, r0, #0x2800
        // MMIO poll at 0x08:
        0xE590_10A0,           // 0x08: LDR r1, [r0, #0xA0] (ARM_PENDING)
        0xE351_0000,           // 0x0C: CMP r1, #0
        b_cond(0, 0x10, 0x08), // 0x10: BEQ 0x08
        // After wake, write MASTER volume then jump to MMIO space (0x0080_0000)!
        0xE3A0_200F, // 0x14: MOV r2, #15
        0xE580_2000, // 0x18: STR r2, [r0] (MASTER = 15)
        0xE3A0_F880, // 0x1C: MOV pc, #0x800000 (MMIO fetch!)
    ];
    let mut harness = make_harness(
        &[(0x00, &prog)],
        AicaPlayConfig::dreamcast(),
        PlayMutant::None,
    );

    let script = [
        LockstepStep::new(60, 16).with_input(AicaInput::HostWriteReg {
            offset: ARM_RESET,
            value: 0,
        }),
        LockstepStep::new(60, 16).with_input(AicaInput::HostWriteReg {
            offset: ARM_PENDING,
            value: Interrupt::Software.mask(),
        }),
        // Execute a couple instructions out of MMIO space (reads 0 -> AND r0,r0,r0).
        LockstepStep::new(12, 8),
    ];

    let summary = harness
        .run_script(&script)
        .expect("MMIO poll and MMIO fetch fallback must match Exact");

    assert_eq!(
        summary.idle_cycles_skipped, 0,
        "MMIO poll must never be collapsed"
    );
    assert!(
        harness
            .play()
            .observed_fallbacks
            .contains(&FallbackReason::UnmappedOrMmioFetch),
        "fetching from 0x0080_0000 must trigger UnmappedOrMmioFetch fallback"
    );
    assert!(
        harness
            .play()
            .device_sync_addresses
            .contains(&(u64::from(ARM_REGISTER_BASE) + u64::from(MASTER))),
        "MASTER MMIO write must emit DeviceSync"
    );
    assert_eq!(harness.exact().sys.chip.common.master, 15);
    // Verify no cached block ever lives at >= ARM_REGISTER_BASE.
    for key_pc in [ARM_REGISTER_BASE, ARM_REGISTER_BASE + 4] {
        let k = top_block::BlockKey::physical(
            u64::from(key_pc),
            pack_arm_mode(MODE_SVC32 | BIT_I | BIT_F, false, true, true, true),
            harness.play().engine.tracker().global_epoch().get(),
        );
        assert!(harness.play().engine.cache().peek(&k).is_none());
    }
}

#[test]
fn lockstep_self_modifying_code_host_dma_invalidation_and_arm_reset() {
    // Page 0 (0x0000): calls patchable routine on Page 1 (0x1000), then ARM
    // overwrites 0x1000 via STR, calls it again; then writes into its OWN
    // active page (Page 0, 0x0060) triggering FallbackReason::SelfModifyingCode;
    // then loops waiting for host DMA to overwrite Page 2 (0x2000)!
    let page0 = vec![
        b_off(0x00, 0x1000, true), // 0x00: BL 0x1000 (populates Page 1 in cache: r2 += 1)
        0xE3A0_3A01,               // 0x04: MOV r3, #0x1000
        0xE59F_4030,               // 0x08: LDR r4, [pc, #0x30] -> loads new opcode from 0x40
        0xE583_4000,               // 0x0C: STR r4, [r3] (ARM patches Page 1!)
        b_off(0x10, 0x1000, true), // 0x10: BL 0x1000 (must execute patched r2 += 7!)
        // Self-modify own active page (Page 0, address 0x60):
        0xE3A0_5060,                // 0x14: MOV r5, #0x60
        0xE585_4000,                // 0x18: STR r4, [r5] (active block's Page 0 -> SMC fallback!)
        b_off(0x1C, 0x2000, true),  // 0x1C: BL 0x2000 (populates Page 2: r2 += 2)
        b_off(0x20, 0x0024, false), // 0x20: B 0x24
        0xE1A0_0000,                // 0x24: NOP (pause point before host DMA patches Page 2)
        0xE1A0_0000,                // 0x28: NOP
        0xE1A0_0000,                // 0x2C: NOP
        b_off(0x30, 0x2000, true),  // 0x30: BL 0x2000 (after host DMA patches Page 2: r2 += 9!)
        0xEAFF_FFFE,                // 0x34: B .
        0xE1A0_0000,                // 0x38: padding
        0xE1A0_0000,                // 0x3C: padding
        0xE282_2007,                // 0x40: literal data = `ADD r2, r2, #7`
    ];
    let page1 = vec![
        0xE282_2001, // 0x1000: ADD r2, r2, #1 (will be patched to ADD r2, r2, #7)
        0xE1A0_F00E, // 0x1004: MOV pc, lr
    ];
    let page2 = vec![
        0xE282_2002, // 0x2000: ADD r2, r2, #2 (will be host-DMA-patched to ADD r2, r2, #9)
        0xE1A0_F00E, // 0x2004: MOV pc, lr
    ];

    let mut harness = make_harness(
        &[(0x0000, &page0), (0x1000, &page1), (0x2000, &page2)],
        AicaPlayConfig::dreamcast().with_page_shift(12),
        PlayMutant::None,
    );

    let script = [
        // Run through Page 1 first call, ARM patch of Page 1, second call,
        // active-page SMC store on Page 0, and first call to Page 2.
        LockstepStep::new(40, 16).with_input(AicaInput::HostWriteReg {
            offset: ARM_RESET,
            value: 0,
        }),
        // Host SH-4 DMA overwrites Page 2 (`0x2000`) with `ADD r2, r2, #9`!
        LockstepStep::new(40, 16).with_input(AicaInput::HostDmaWriteWord {
            addr: 0x2000,
            value: 0xE282_2009,
        }),
        // Assert ARM_RESET (flushes cache!), then release ARM_RESET and re-run!
        LockstepStep::new(10, 8).with_input(AicaInput::HostWriteReg {
            offset: ARM_RESET,
            value: 1,
        }),
        LockstepStep::new(40, 16).with_input(AicaInput::HostWriteReg {
            offset: ARM_RESET,
            value: 0,
        }),
    ];

    let _summary = harness
        .run_script(&script)
        .expect("SMC, host DMA invalidation, and ARM_RESET must match Exact");

    assert!(
        harness
            .play()
            .observed_fallbacks
            .contains(&FallbackReason::SelfModifyingCode),
        "writing active code page must trigger pre-side-effect SelfModifyingCode fallback"
    );
    assert!(harness.play().engine.stats().arm_write_invalidations >= 2);
    assert!(harness.play().engine.stats().host_write_invalidations >= 1);
    assert!(harness.play().engine.stats().reset_flushes >= 2);
}

#[test]
fn lockstep_cache_policies_disabled_state_restore_and_forced_fallback() {
    let owned = build_rich_program();
    let slices: Vec<(u32, &[u32])> = owned.iter().map(|(a, v)| (*a, v.as_slice())).collect();

    let configs = [
        (
            "LRU tiny",
            AicaPlayConfig::dreamcast()
                .with_cache_capacity(2)
                .with_eviction_policy(EvictionPolicy::Lru),
        ),
        (
            "FIFO tiny",
            AicaPlayConfig::dreamcast()
                .with_cache_capacity(2)
                .with_eviction_policy(EvictionPolicy::Fifo),
        ),
        (
            "0-capacity",
            AicaPlayConfig::dreamcast().with_cache_capacity(0),
        ),
        ("disabled", AicaPlayConfig::disabled()),
    ];

    let script = [
        LockstepStep::new(12, 8).with_input(AicaInput::HostWriteReg {
            offset: ARM_ENABLE,
            value: Interrupt::Software.mask(),
        }),
        LockstepStep::new(12, 8).with_input(AicaInput::HostWriteReg {
            offset: ARM_LEVEL,
            value: 0xFF,
        }),
        LockstepStep::new(50, 16).with_input(AicaInput::HostWriteReg {
            offset: ARM_RESET,
            value: 0,
        }),
        // Deterministically force Exact fallback via ForcedByTest!
        LockstepStep::new(40, 16).with_forced_fallback(FallbackReason::ForcedByTest),
        // Simulate savestate load / rewind restore (clears transient Play caches).
        LockstepStep::new(80, 16).with_input(AicaInput::SimulateStateRestore),
        // Continue running through SWI, idle loop, and forced fallback during idle!
        LockstepStep::new(160, 32),
        LockstepStep::new(30, 16).with_forced_fallback(FallbackReason::ForcedByTest),
        LockstepStep::new(80, 32).with_input(AicaInput::HostWriteReg {
            offset: ARM_PENDING,
            value: Interrupt::Software.mask(),
        }),
    ];

    for (label, config) in configs {
        let mut harness = make_harness(&slices, config, PlayMutant::None);
        let summary = harness
            .run_script(&script)
            .unwrap_or_else(|e| panic!("policy '{label}' diverged: {e:?}"));
        assert!(
            summary.play_fallbacks >= 2,
            "{label}: forced fallbacks taken"
        );
        assert!(
            harness.play().engine.stats().state_restore_flushes >= 1,
            "{label}: on_state_restore flushed"
        );
        if !config.enabled {
            assert_eq!(harness.play().engine.cached_block_count(), 0);
            assert_eq!(summary.idle_cycles_skipped, 0);
        }
        harness
            .play()
            .engine
            .cache()
            .verify_internal_consistency()
            .expect("cache consistency");
    }
}

#[allow(clippy::too_many_lines)]
#[test]
fn mutant_divergence_pinpoints_register_cycle_invalidation_mmio_exception_and_fallback_bugs() {
    // 1. Register corruption mutant (ADD adds +1).
    {
        let owned = build_rich_program();
        let slices: Vec<(u32, &[u32])> = owned.iter().map(|(a, v)| (*a, v.as_slice())).collect();
        let mut harness = make_harness(
            &slices,
            AicaPlayConfig::dreamcast(),
            PlayMutant::CorruptAluResult,
        );
        let script = [
            LockstepStep::new(80, 16).with_input(AicaInput::HostWriteReg {
                offset: ARM_RESET,
                value: 0,
            }),
        ];
        let err = harness.run_script(&script).unwrap_err();
        assert!(
            matches!(
                err,
                LockstepError::Divergence(ref r)
                    if matches!(r.kind, DivergenceKind::RegisterMismatch(_))
            ),
            "expected RegisterMismatch, got {err:?}"
        );
    }

    // 2. Off-by-one cycle mutant on branch.
    {
        let prog = [0xE281_1001, b_off(0x04, 0x00, false)];
        let mut harness = make_harness(
            &[(0x00, &prog)],
            AicaPlayConfig::dreamcast().with_idle_collapse(false),
            PlayMutant::OffByOneCycle,
        );
        let script = [
            LockstepStep::new(20, 8).with_input(AicaInput::HostWriteReg {
                offset: ARM_RESET,
                value: 0,
            }),
        ];
        let err = harness.run_script(&script).unwrap_err();
        assert!(
            matches!(
                err,
                LockstepError::Divergence(ref r)
                    if matches!(r.kind, DivergenceKind::CycleMismatch { .. })
            ),
            "expected CycleMismatch, got {err:?}"
        );
    }

    // 3. Missed ARM self-modifying write invalidation mutant!
    {
        let page0 = [
            b_off(0x00, 0x1000, true), // call Page 1 (caches `ADD r2, r2, #1`)
            0xE3A0_3A01,               // MOV r3, #0x1000
            0xE59F_400C,               // LDR r4, [pc, #0xC] -> 0x1C (`ADD r2, r2, #7`)
            0xE583_4000,               // STR r4, [r3] (overwrites Page 1!)
            b_off(0x10, 0x1000, true), // call Page 1 again -> stale cache executes +1 instead of +7!
            0xEAFF_FFFE,               // B .
            0xE1A0_0000,
            0xE282_2007, // 0x1C: `ADD r2, r2, #7`
        ];
        let page1 = [0xE282_2001, 0xE1A0_F00E];
        let mut harness = make_harness(
            &[(0x0000, &page0), (0x1000, &page1)],
            AicaPlayConfig::dreamcast(),
            PlayMutant::SkipArmWriteInvalidation,
        );
        let script = [
            LockstepStep::new(40, 16).with_input(AicaInput::HostWriteReg {
                offset: ARM_RESET,
                value: 0,
            }),
        ];
        let err = harness.run_script(&script).unwrap_err();
        assert!(
            matches!(
                err,
                LockstepError::Divergence(ref r)
                    if matches!(r.kind, DivergenceKind::RegisterMismatch(d) if d.field == "R2")
            ),
            "expected RegisterMismatch(R2) on missed ARM SMC invalidation, got {err:?}"
        );
    }

    // 4. Missed host SH-4 DMA write invalidation mutant!
    {
        let page0 = [
            b_off(0x00, 0x2000, true), // call Page 2 (caches `ADD r2, r2, #2`)
            0xE1A0_0000,               // NOP
            0xE1A0_0000,               // NOP
            b_off(0x0C, 0x2000, true), // call Page 2 after host DMA overwrites it!
            0xEAFF_FFFE,
        ];
        let page2 = [0xE282_2002, 0xE1A0_F00E];
        let mut harness = make_harness(
            &[(0x0000, &page0), (0x2000, &page2)],
            AicaPlayConfig::dreamcast(),
            PlayMutant::SkipHostWriteInvalidation,
        );
        let script = [
            LockstepStep::new(10, 8).with_input(AicaInput::HostWriteReg {
                offset: ARM_RESET,
                value: 0,
            }),
            LockstepStep::new(30, 8).with_input(AicaInput::HostDmaWriteWord {
                addr: 0x2000,
                value: 0xE282_2009,
            }),
        ];
        let err = harness.run_script(&script).unwrap_err();
        assert!(
            matches!(
                err,
                LockstepError::Divergence(ref r)
                    if matches!(r.kind, DivergenceKind::RegisterMismatch(d) if d.field == "R2")
            ),
            "expected RegisterMismatch(R2) on missed host DMA invalidation, got {err:?}"
        );
    }

    // 5. Dropped MMIO bus event mutant.
    {
        let prog = [
            0xE3A0_0880,
            0xE280_0B0A,
            0xE3A0_100F,
            0xE580_1000,
            0xEAFF_FFFE,
        ];
        let mut harness = make_harness(
            &[(0x00, &prog)],
            AicaPlayConfig::dreamcast(),
            PlayMutant::DropMmioEvent,
        );
        let script = [
            LockstepStep::new(20, 8).with_input(AicaInput::HostWriteReg {
                offset: ARM_RESET,
                value: 0,
            }),
        ];
        let err = harness.run_script(&script).unwrap_err();
        assert!(
            matches!(
                err,
                LockstepError::Divergence(ref r)
                    if matches!(r.kind, DivergenceKind::BusEventCountMismatch { .. })
            ),
            "expected BusEventCountMismatch, got {err:?}"
        );
    }

    // 6. Ignored ForcedByTest fallback mutant.
    {
        let prog = [0xE281_1001, 0xE281_1001, 0xEAFF_FFFE];
        let mut harness = make_harness(
            &[(0x00, &prog)],
            AicaPlayConfig::dreamcast(),
            PlayMutant::IgnoreForcedFallback,
        );
        let script = [
            LockstepStep::new(8, 8).with_input(AicaInput::HostWriteReg {
                offset: ARM_RESET,
                value: 0,
            }),
            LockstepStep::new(10, 8).with_forced_fallback(FallbackReason::ForcedByTest),
        ];
        let err = harness.run_script(&script).unwrap_err();
        assert!(
            matches!(
                err,
                LockstepError::Divergence(ref r)
                    if r.kind == DivergenceKind::ForcedFallbackNotTaken {
                        requested: FallbackReason::ForcedByTest
                    }
            ),
            "expected ForcedFallbackNotTaken, got {err:?}"
        );
    }

    // 7. Missed exception event mutant.
    {
        let prog = [0xEF00_0001, 0xEAFF_FFFE, 0xE1B0_F00E];
        let mut harness = make_harness(
            &[(0x00, &prog)],
            AicaPlayConfig::dreamcast(),
            PlayMutant::MissExceptionEvent,
        );
        let script = [
            LockstepStep::new(12, 8).with_input(AicaInput::HostWriteReg {
                offset: ARM_RESET,
                value: 0,
            }),
        ];
        let err = harness.run_script(&script).unwrap_err();
        assert!(
            matches!(
                err,
                LockstepError::Divergence(ref r)
                    if matches!(r.kind, DivergenceKind::ExceptionCountMismatch { .. })
            ),
            "expected ExceptionCountMismatch, got {err:?}"
        );
    }
}

#[test]
fn lockstep_cross_page_spanning_block_and_mirror_alias_surgical_invalidation() {
    // 4 KiB pages (page_shift = 12):
    // - Spanning block starts at 0x0FF8 (Page 0) and continues into 0x1000..0x1004 (Page 1).
    // - Untouched block lives on Page 2 (0x2000).
    // - Writing to Dreamcast mirror alias 0x0020_1000 wraps to physical 0x0000_1000 (Page 1)
    //   and must surgically evict ONLY the spanning block, leaving Page 2 cached!
    let boot = [
        b_off(0x00, 0x0FF8, true), // call spanning block (Page 0 + Page 1)
        b_off(0x04, 0x2000, true), // call Page 2 block
        0xE1A0_0000,               // NOP (pause for host mirror write to 0x0020_1000)
        b_off(0x0C, 0x0FF8, true), // call spanning block again (must see patched opcode on Page 1!)
        b_off(0x10, 0x2000, true), // call Page 2 block again (must be a cache HIT!)
        0xEAFF_FFFE,
    ];
    let spanning = [
        0xE281_1001, // 0x0FF8 (Page 0): ADD r1, r1, #1
        0xE281_1002, // 0x0FFC (Page 0): ADD r1, r1, #2
        0xE281_1003, // 0x1000 (Page 1): ADD r1, r1, #3 -> patched via mirror 0x0020_1000 to +10!
        0xE1A0_F00E, // 0x1004 (Page 1): MOV pc, lr
    ];
    let page2 = [
        0xE282_2005, // 0x2000 (Page 2): ADD r2, r2, #5
        0xE1A0_F00E, // 0x2004 (Page 2): MOV pc, lr
    ];

    let mut harness = make_harness(
        &[(0x0000, &boot), (0x0FF8, &spanning), (0x2000, &page2)],
        AicaPlayConfig::dreamcast().with_page_shift(12),
        PlayMutant::None,
    );

    harness
        .run_script(&[
            LockstepStep::new(22, 16).with_input(AicaInput::HostWriteReg {
                offset: ARM_RESET,
                value: 0,
            }),
        ])
        .expect("initial execution populates spanning block and Page 2");

    let cached_before = harness.play().engine.cached_block_count();
    assert!(cached_before >= 2, "spanning + Page 2 blocks cached");

    // Host writes via Dreamcast 2 MiB mirror alias `0x0020_1000` -> wraps to physical `0x1000` (Page 1)!
    harness
        .step(
            LockstepStep::new(30, 16).with_input(AicaInput::HostDmaWriteWord {
                addr: 0x0020_1000,
                value: 0xE281_100A, // ADD r1, r1, #10
            }),
        )
        .expect("mirror-alias write surgically invalidated spanning block and matched Exact");

    assert_eq!(harness.exact().sys.r[1], (1 + 2 + 3) + (1 + 2 + 10));
    assert_eq!(harness.exact().sys.r[2], 10);
    assert!(
        harness.play().engine.cache_stats().hits >= 1,
        "Page 2 block remained cached across Page 1 surgical invalidation"
    );
    harness
        .play()
        .engine
        .cache()
        .verify_internal_consistency()
        .expect("cache metadata consistent");
}
