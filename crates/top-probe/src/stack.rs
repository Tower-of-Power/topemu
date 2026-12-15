// SPDX-License-Identifier: MPL-2.0
//! Reversible MD instruction observations. Step predicates read the CPU's
//! boundary sample, never the lossy history shown in the debugger.

use alloc::collections::VecDeque;
use top_core::{
    MasterSlot,
    observe::{StackBoundary, StackFlow, StackLevel},
};

const HISTORY: usize = 64;

#[derive(Clone, Copy, Debug, Default)]
pub enum Goal {
    #[default]
    Instruction,
    Over,
    ReturnTo {
        pc: u32,
        level: StackLevel,
        bank: u16,
    },
    Out(StackLevel),
}

impl Goal {
    // At a call's commit the CPU knows both the actual pushed PC and the
    // stack it came from. This also covers attaching halfway through a push.
    fn observe(&mut self, boundary: StackBoundary, bank: u16) {
        if matches!(self, Self::Over)
            && let StackFlow::Call { return_pc, caller }
            | StackFlow::Exception {
                vector: 32..=47,
                return_pc,
                caller,
            } = boundary.flow
        {
            *self = Self::ReturnTo {
                pc: return_pc,
                level: caller,
                bank,
            };
        }
    }

    fn complete(self, master: MasterSlot, boundary: StackBoundary, bank: u16) -> bool {
        match self {
            Self::Instruction | Self::Over => true,
            Self::ReturnTo {
                pc,
                level,
                bank: expected,
            } => {
                boundary.pc == pc
                    && boundary.level == level
                    && (master != MasterSlot::Z80 || bank == expected)
            }
            Self::Out(level) => {
                let StackFlow::Return { popped } = boundary.flow else {
                    return false;
                };
                // Modular distance also handles SP wrapping through zero.
                let distance = popped.sp.wrapping_sub(level.sp);
                let above = if master == MasterSlot::Z80 {
                    (1..0x8000).contains(&(distance & 0xffff))
                } else {
                    (1..0x8000_0000).contains(&distance)
                };
                level.supervisor == popped.supervisor && above
            }
        }
    }
}

#[derive(Clone, Default)]
pub struct StackJournal {
    level: Option<StackLevel>,
    pub events: VecDeque<(StackBoundary, u16)>,
    pub approximate_since: Option<u64>,
}

impl StackJournal {
    fn record(&mut self, boundary: StackBoundary, bank: u16) {
        let previous = self.level.replace(boundary.level);
        if boundary.flow == StackFlow::Ordinary {
            if previous.is_some_and(|level| level != boundary.level) {
                self.approximate_since.get_or_insert(boundary.at);
            }
            return;
        }
        if self.events.len() == HISTORY {
            self.events.pop_front();
        }
        self.events.push_back((boundary, bank));
    }
}

/// A mark restores the active command and both CPUs' independent journals
/// after speculative discovery and the disposable check at equality.
#[derive(Clone, Default)]
pub struct StackMark {
    pub(super) goal: Goal,
    latest: [Option<(StackBoundary, u16)>; 2],
    cpus: [StackJournal; 2],
}

impl super::Mux {
    pub fn set_goal(&mut self, master: MasterSlot, mut goal: Goal, cut: u64) {
        // A commit can announce retirement beyond the current cut. The
        // core re-matches that receipt without publishing its sample twice.
        if let Some((boundary, bank)) = self.stack.latest[master as usize]
            && boundary.at > cut
        {
            goal.observe(boundary, bank);
        }
        self.stack.goal = goal;
    }

    pub fn reset_stack(&mut self, levels: [Option<StackLevel>; 2]) {
        self.stack = StackMark::default();
        for (cpu, level) in self.stack.cpus.iter_mut().zip(levels) {
            cpu.level = level;
        }
    }

    #[must_use]
    pub fn stack(&self, master: MasterSlot) -> &StackJournal {
        &self.stack.cpus[master as usize]
    }

    pub(super) fn observe_stack(&mut self, master: u8, boundary: StackBoundary, bank: u16) {
        if self.step.is_some_and(|(_, slot)| slot as u8 == master) {
            self.stack.goal.observe(boundary, bank);
        }
        self.stack.latest[usize::from(master)] = Some((boundary, bank));
        self.stack.cpus[usize::from(master)].record(boundary, bank);
    }

    pub(super) fn complete(&self, master: MasterSlot, at: u64) -> bool {
        match self.stack.latest[master as usize] {
            Some((b, bank)) if b.at == at => self.stack.goal.complete(master, b, bank),
            _ => matches!(self.stack.goal, Goal::Instruction | Goal::Over),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mux;
    use top_core::Rewind;

    #[test]
    fn history_eviction_and_speculative_replay_leave_the_step_intact() {
        let cpu = MasterSlot::Z80;
        let mut mux = Mux {
            step: Some((1, cpu)),
            ..Mux::default()
        };
        mux.set_goal(cpu, Goal::Over, 0);
        let caller = StackLevel {
            sp: 0,
            supervisor: false,
        };
        let call = StackBoundary {
            at: 1,
            pc: 0x10,
            level: StackLevel {
                sp: 0xfffe,
                ..caller
            },
            flow: StackFlow::Call {
                return_pc: 8,
                caller,
            },
            interrupt_frame: None,
        };
        mux.observe_stack(cpu as u8, call, 3);
        let mark = mux.mark();
        for at in 2..=100 {
            mux.observe_stack(cpu as u8, StackBoundary { at, ..call }, 3);
        }
        let history = &mux.stack(cpu).events;
        assert_eq!(history.len(), HISTORY);
        assert!(history[0].0.at > 1);
        assert!(!mux.complete(cpu, 100));
        let ret = StackBoundary {
            at: 101,
            pc: 8,
            level: caller,
            flow: StackFlow::Return { popped: caller },
            interrupt_frame: None,
        };
        mux.observe_stack(cpu as u8, ret, 3);
        assert!(mux.complete(cpu, ret.at));
        mux.rewind(&mark);
        assert_eq!(mux.stack(cpu).events, [(call, 3)]);
        assert!(!mux.complete(cpu, call.at));
        mux.observe_stack(cpu as u8, ret, 3);
        assert!(mux.complete(cpu, ret.at));
        assert!(Goal::Out(call.level).complete(cpu, ret, 3));
    }
}
