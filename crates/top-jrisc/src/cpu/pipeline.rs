// SPDX-License-Identifier: MPL-2.0
//! Derived local scoreboard. The saved latches remain the source of truth
//! for ordering, including writes to the same physical register.

use super::Cpu;
use crate::state::{Memory, ResultLatch};
use crate::{Kind, State};

pub(super) const LOCAL: u8 = 1;
pub(super) const EXTERNAL: u8 = 2;
pub(super) const LATE: u8 = 4;
pub(super) const DIVIDER: u8 = 8;

pub(super) struct Pipeline {
    pub valid: bool,
    pub count: usize,
    pub earliest: u64,
    pub registers: u64,
    pub flags: u8,
    pub units: u8,
    pub unit_registers: u64,
}

impl Pipeline {
    pub const fn new() -> Self {
        Self {
            valid: false,
            count: 0,
            earliest: u64::MAX,
            registers: 0,
            flags: 0,
            units: 0,
            unit_registers: 0,
        }
    }

    pub fn prepare(&mut self, state: &State) -> bool {
        if !self.valid {
            self.rebuild_results(&state.results);
            self.valid = state.results[self.count..].iter().all(Option::is_none);
            if self.valid {
                self.update_units(state);
            }
        }
        self.valid
    }

    pub fn add_result(&mut self, result: ResultLatch) {
        self.count += 1;
        self.earliest = self.earliest.min(result.ready);
        self.registers |= Cpu::register_bit(result.register);
        self.flags |= result.flag_mask;
    }

    pub fn rebuild_results(&mut self, results: &[Option<ResultLatch>]) {
        self.count = 0;
        self.earliest = u64::MAX;
        self.registers = 0;
        self.flags = 0;
        for &result in results.iter().take_while(|slot| slot.is_some()).flatten() {
            self.add_result(result);
        }
    }

    pub fn update_units(&mut self, state: &State) {
        if !self.valid {
            return;
        }
        self.units = 0;
        self.unit_registers = 0;
        if let Some(divider) = state.divider {
            self.units |= DIVIDER;
            self.unit_registers |= Cpu::register_bit(divider.result.register);
        }
        if let Some(memory) = state.local {
            self.add_memory(memory, LOCAL);
        }
        if let Some(memory) = state.gateway.and_then(|gateway| gateway.operand)
            && memory.kind == Kind::Read
        {
            self.unit_registers |= Cpu::register_bit(memory.register);
        }
        for &memory in state.external.iter().flatten() {
            self.add_memory(memory, EXTERNAL);
        }
    }

    fn add_memory(&mut self, memory: Memory, unit: u8) {
        self.units |= unit;
        if memory.late_read {
            self.units |= LATE;
        }
        if memory.kind == Kind::Read {
            self.unit_registers |= Cpu::register_bit(memory.register);
        }
    }
}
