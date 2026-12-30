// SPDX-License-Identifier: MPL-2.0
use crate::RESET_VECTOR;
use top_state::Pod;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Registers {
    #[id(1)]
    gpr: [u64; 32],
    #[id(2)]
    pub hi: u64,
    #[id(3)]
    pub lo: u64,
    #[id(4)]
    pub pc: u64,
    #[id(5)]
    pub delay_slot: bool,
    #[id(6)]
    pub branch_target: u64,
    #[id(7)]
    pub nullify_next: bool,
    #[id(8)]
    pub reservation: Option<u64>,
}

impl Registers {
    pub(crate) const RESET: Self = Self {
        gpr: [0; 32],
        hi: 0,
        lo: 0,
        pc: RESET_VECTOR,
        delay_slot: false,
        branch_target: 0,
        nullify_next: false,
        reservation: None,
    };
    #[must_use]
    pub fn get(&self, reg: u32) -> u64 {
        self.gpr[(reg & 31) as usize]
    }
    pub fn set(&mut self, reg: u32, value: u64) {
        let n = (reg & 31) as usize;
        if n != 0 {
            self.gpr[n] = value;
        }
    }
    pub(crate) fn word(&mut self, reg: u32, value: u32) {
        self.set(reg, sign(value));
    }
}
pub(crate) fn sign(value: u32) -> u64 {
    i64::from(value as i32) as u64
}
