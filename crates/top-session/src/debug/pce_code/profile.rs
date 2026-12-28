// SPDX-License-Identifier: MPL-2.0
//! Bounded `HuC6280` instruction and call-stack costs, from fetch to retirement.
//!
//! The CPU header describes `JSR/BSR`, `RTS`, `RTI`, `BRK` and external interrupt
//! entry in §§4–5 and 8. The first opcode strobe in a frame establishes
//! its entry bank, including when an interrupt lands between a call and
//! the callee's first fetch.

use alloc::{vec, vec::Vec};

use top_host_api::{MAX_PROFILE_STACK_DEPTH, PCE_CPU_SOURCE, ProfileAddress, ProfilerView, Time};
use top_time::PceTimebase as Grid;

use super::super::cpu_profile::CpuProfile;

#[derive(Clone, Copy, Eq, PartialEq)]
enum FrameKind {
    Call,
    Interrupt,
}

struct Frame {
    kind: FrameKind,
    resume: u16,
    entry: Option<ProfileAddress>,
}

#[derive(Default)]
pub(super) struct Profile {
    stack: Vec<Frame>,
    displaced: Option<u16>,
    costs: CpuProfile,
    gaps: u64,
    pub(super) through: Option<Time>,
    pub(super) epoch: u64,
}

impl Profile {
    pub(super) fn new(epoch: u64) -> Self {
        Self {
            epoch,
            ..Self::default()
        }
    }

    pub(super) fn discontinuity(&mut self, abandoned: bool, reset: bool) {
        self.stack.clear();
        self.displaced = None;
        if abandoned {
            self.costs.abandon_instruction();
        }
        if reset {
            self.costs.reset();
        } else {
            self.costs.discontinuity();
            self.gaps = self.gaps.saturating_add(1);
            self.through = None;
        }
    }

    pub(super) fn unpaired(&mut self, next_pc: u16) {
        self.displaced = Some(next_pc);
        self.costs.retire_at(None, []);
    }

    pub(super) fn interrupt(&mut self) {
        if let Some(resume) = self.displaced {
            self.push(FrameKind::Interrupt, resume);
        } else {
            self.stack_gap();
        }
    }

    pub(super) fn retire(
        &mut self,
        address: ProfileAddress,
        opcode: u8,
        next_pc: u16,
        start: Time,
        end: Time,
    ) {
        self.displaced = Some(next_pc);
        let ticks = end.edge.saturating_sub(start.edge) / Grid::MASTER;
        self.record(address, ticks);
        let logical = u16::try_from(address.pc).unwrap_or_default();
        match opcode {
            0x20 => self.push(FrameKind::Call, logical.wrapping_add(3)), // JSR
            0x44 => self.push(FrameKind::Call, logical.wrapping_add(2)), // BSR
            0x00 => self.push(FrameKind::Interrupt, logical.wrapping_add(2)), // BRK
            0x60 => self.pop(FrameKind::Call, next_pc),                  // RTS
            0x40 => self.pop(FrameKind::Interrupt, next_pc),             // RTI
            _ => {}
        }
    }

    fn record(&mut self, address: ProfileAddress, ticks: u64) {
        if let Some(frame) = self.stack.last_mut()
            && frame.entry.is_none()
        {
            frame.entry = Some(address);
            self.costs.entered_at(address);
        }
        let frames = self.stack.iter().filter_map(|frame| frame.entry);
        self.costs.retire_at(Some((address, ticks)), frames);
    }

    fn push(&mut self, kind: FrameKind, resume: u16) {
        if self.stack.len() == MAX_PROFILE_STACK_DEPTH {
            self.stack.clear();
            self.costs.stack_overflow();
        }
        self.stack.push(Frame {
            kind,
            resume,
            entry: None,
        });
    }

    fn pop(&mut self, kind: FrameKind, resumed_pc: u16) {
        if !self
            .stack
            .pop()
            .is_some_and(|frame| frame.resume == resumed_pc && frame.kind == kind)
        {
            self.stack_gap();
        }
    }

    fn stack_gap(&mut self) {
        self.stack.clear();
        self.costs.discontinuity();
    }

    pub(super) fn view(&self) -> ProfilerView {
        ProfilerView {
            epoch: self.epoch,
            through: self.through,
            gaps: self.gaps,
            tick_label: "master clocks",
            cpus: vec![(PCE_CPU_SOURCE, self.costs.view())],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handler_before_the_callee_does_not_claim_its_entry() {
        let mut profile = Profile::default();
        let addr = |pc, bank| ProfileAddress {
            context: None,
            pc,
            bank: Some(bank),
        };
        profile.retire(
            addr(0xe000, 0),
            0x20,
            0x8000,
            Time::pce(0),
            Time::pce(12 * Grid::MASTER),
        );
        profile.interrupt();
        for (address, opcode, next_pc) in [
            (addr(0xc000, 0x20), 0x40, 0x8000),
            (addr(0x8000, 0x40), 0x60, 0xe003),
            (addr(0xe003, 0), 0x20, 0x8000),
            (addr(0x8000, 0x140), 0x60, 0xe006),
        ] {
            profile.retire(
                address,
                opcode,
                next_pc,
                Time::pce(0),
                Time::pce(12 * Grid::MASTER),
            );
        }
        let view = profile.view();
        let cpu = view.cpu(PCE_CPU_SOURCE).unwrap();
        assert_eq!(cpu.loss.stack_discontinuities, 0);
        assert_eq!(cpu.total.executions, 5);
        for address in [addr(0xc000, 0x20), addr(0x8000, 0x40), addr(0x8000, 0x140)] {
            let frame = cpu
                .functions
                .iter()
                .find(|row| row.entry == address)
                .unwrap();
            assert_eq!(frame.entries, 1);
            assert_eq!(frame.self_cost.executions, 1);
            assert_eq!(frame.inclusive_cost.executions, 1);
        }
    }
}
