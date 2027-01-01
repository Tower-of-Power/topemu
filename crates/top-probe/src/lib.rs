// SPDX-License-Identifier: MPL-2.0
//! Shipping debugger observer and rule subscriptions.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;
pub mod a2600;
pub mod a5200;
pub mod a8;
pub use a2600::a7800;
pub mod access;
pub mod analyze;
pub mod expression;
pub mod flow;
pub use expression::nes::{NesExpression, NesExpressionContext};
pub mod gb;
pub mod gb_export;
pub mod gb_symbols;
pub mod huc6280;
pub mod layout;
pub mod listing;
pub mod lspc;
pub mod lynx_export;
pub mod m65sc02;
pub mod md;
pub mod mlb;
pub mod mos6502;
pub mod neogeo;
pub mod neogeo_driver;
pub mod ngp;
pub mod pce;
pub mod rules;
pub mod sega2asm;
pub mod snes;
pub mod snes_symbols;
pub mod stack;
pub mod symbols;
pub mod t11;
pub mod tdo;
pub mod tdo_portfolio;
pub mod tdo_symbols;
pub mod trace;
pub mod v810;
pub mod vasm;
pub mod writes;
pub mod ym2610;

use alloc::vec::Vec;
use top_core::{Apply, Event, Flow, Inspect, MasterSlot, Observer, ProbeEvent, Rewind, RuleMatch};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MdDebugReason {
    Breakpoint,
    Write { lanes: u8 },
    ConditionalPc(Option<expression::Diagnostic<expression::Unavailable>>),
    Event(&'static str),
    KDebugHalt,
    Access { lanes: u8 },
    InstructionStep,
}

/// The plain MD instruction rules. Session-assigned IDs identify each rule.
/// A step stays armed across intervening stops and horizons until the session
/// clears it after receiving its completion.
#[derive(Default)]
pub struct Mux {
    breakpoints: [Vec<(u64, u32)>; 2],
    step: Option<(u64, MasterSlot)>,
    stack: stack::StackMark,
}

impl Mux {
    /// Arm the step of an observer that keeps its own rule table, so that
    /// step over and step out read the same stack journal as the MD observer.
    /// Follow with [`Mux::set_goal`] for anything beyond one instruction.
    pub fn arm_step(&mut self, rule_id: u64, master: MasterSlot) {
        self.stack.goal = stack::Goal::Instruction;
        self.step = Some((rule_id, master));
    }

    /// Drop the armed step and its goal.
    pub fn disarm_step(&mut self) {
        self.stack.goal = stack::Goal::Instruction;
        self.step = None;
    }

    /// Whether an instruction ending at `at` completes the armed goal.
    #[must_use]
    pub fn step_complete(&self, master: MasterSlot, at: u64) -> bool {
        self.complete(master, at)
    }
}

/// Configure the shipping MD observer and invalidate history for replaced rules.
pub trait MdRules {
    /// Installs or replaces a breakpoint on the 68000 or Z80.
    /// Returns false for a master outside this composition's CPU rules.
    fn break_on_pc(&mut self, rule_id: u64, master: MasterSlot, pc: u32) -> bool;

    /// Installs a group of PC breakpoints with one rule ID.
    fn break_on_pcs(&mut self, rule_id: u64, master: MasterSlot, pcs: &[u32]) -> bool;

    /// Arms a step on an MD CPU, replacing any previous step.
    /// Returns false for a master outside this composition's CPU rules.
    fn step_instruction(&mut self, rule_id: u64, master: MasterSlot) -> bool;

    /// Remove every subscription and pending match for this ID.
    fn clear_rule(&mut self, rule_id: u64);
}

impl MdRules for Inspect<Mux> {
    fn break_on_pc(&mut self, rule_id: u64, master: MasterSlot, pc: u32) -> bool {
        if !matches!(master, MasterSlot::M68000 | MasterSlot::Z80) {
            return false;
        }
        self.clear_rule(rule_id);
        let rules = &mut self.obs.breakpoints[master as usize];
        let index = rules.partition_point(|&(_, address)| address <= pc);
        rules.insert(index, (rule_id, pc));
        true
    }

    fn break_on_pcs(&mut self, rule_id: u64, master: MasterSlot, pcs: &[u32]) -> bool {
        if !matches!(master, MasterSlot::M68000 | MasterSlot::Z80) {
            return false;
        }
        self.clear_rule(rule_id);
        let rules = &mut self.obs.breakpoints[master as usize];
        rules.extend(pcs.iter().map(|&pc| (rule_id, pc)));
        rules.sort_by_key(|&(_, pc)| pc);
        true
    }

    fn step_instruction(&mut self, rule_id: u64, master: MasterSlot) -> bool {
        if !matches!(master, MasterSlot::M68000 | MasterSlot::Z80) {
            return false;
        }
        if let Some((previous, _)) = self.obs.step {
            self.clear_rule(previous);
        }
        self.clear_rule(rule_id);
        self.obs.stack.goal = stack::Goal::Instruction;
        self.obs.step = Some((rule_id, master));
        true
    }

    fn clear_rule(&mut self, rule_id: u64) {
        for rules in &mut self.obs.breakpoints {
            rules.retain(|rule| rule.0 != rule_id);
        }
        if self.obs.step.is_some_and(|rule| rule.0 == rule_id) {
            self.obs.step = None;
        }
        self.invalidate_rule(rule_id);
    }
}

impl Observer for Mux {
    type Reason = Vec<RuleMatch<MdDebugReason>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;
    const STACK_BOUNDARIES: bool = true;
    fn md_stack(&mut self, master: u8, event: top_core::observe::StackBoundary, bank: u16) {
        self.observe_stack(master, event, bank);
    }
    const BUS_PROBES: u8 = top_core::bus_probes::NONE;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        let matches: Vec<_> = match *event {
            ProbeEvent::Insn { master, pc, .. } => {
                let Some(rules) = self.breakpoints.get(usize::from(master)) else {
                    return Flow::Continue;
                };
                // Symbols and host rules name MD bus addresses. A 68000
                // program can have a sign-extended PC; Z80 PCs fit unchanged.
                let pc = pc & 0x00ff_ffff;
                // Keep the common miss outside the armed range independent of its size.
                if rules.first().is_none_or(|&(_, first)| pc < first) {
                    return Flow::Continue;
                }
                let index = rules.partition_point(|&(_, address)| address < pc);
                let mut matching = rules[index..]
                    .iter()
                    .take_while(|&&(_, address)| address == pc);
                let Some(&(rule_id, _)) = matching.next() else {
                    return Flow::Continue;
                };
                let mut matches = alloc::vec![RuleMatch {
                    rule_id,
                    reason: MdDebugReason::Breakpoint,
                }];
                matches.extend(matching.map(|&(rule_id, _)| RuleMatch {
                    rule_id,
                    reason: MdDebugReason::Breakpoint,
                }));
                matches
            }
            ProbeEvent::InsnEnd { master, at } | ProbeEvent::HandlerEntry { master, at, .. } => {
                self.step
                    .filter(|&(_, slot)| slot as u8 == master && self.complete(slot, at))
                    .map(|(rule_id, _)| {
                        alloc::vec![RuleMatch {
                            rule_id,
                            reason: MdDebugReason::InstructionStep
                        }]
                    })
                    .unwrap_or_default()
            }
            _ => return Flow::Continue,
        };
        if matches.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(matches)
        }
    }
}

impl Rewind for Mux {
    type Mark = stack::StackMark;
    fn mark(&mut self) -> Self::Mark {
        self.stack.clone()
    }
    fn rewind(&mut self, mark: &Self::Mark) {
        self.stack.clone_from(mark);
    }
}

/// Z80 watch addresses are the 16-bit bus address for memory and the
/// decoded low byte for port instructions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Z80Access {
    pub port: bool,
    pub address: u16,
    pub bus_address: u16,
    pub kind: top_core::CycleKind,
    pub value: Option<u8>,
}

impl Z80Access {
    #[must_use]
    pub fn from_event(event: ProbeEvent) -> Option<Self> {
        use top_core::CycleKind::{Fetch, IoRead, IoWrite, Read, Write};
        let (addr, kind, value) = match event {
            ProbeEvent::Before { addr, kind, .. } => (addr, kind, None),
            ProbeEvent::After {
                addr, kind, data, ..
            } => (addr, kind, Some(data.to_le_bytes()[0])),
            _ => return None,
        };
        let port = matches!(kind, IoRead | IoWrite);
        if !matches!(kind, Fetch | Read | Write | IoRead | IoWrite) {
            return None;
        }
        let [lo, hi, ..] = addr.to_le_bytes();
        Some(Self {
            port,
            address: u16::from_le_bytes([lo, if port { 0 } else { hi }]),
            bus_address: u16::from_le_bytes([lo, hi]),
            kind,
            value,
        })
    }
}

#[cfg(test)]
mod z80_access_tests {
    use super::*;
    use top_core::CycleKind;

    #[test]
    fn port_watch_matches_the_low_byte_but_fetch_uses_full_address() {
        let io = Z80Access::from_event(ProbeEvent::After {
            master: 0,
            addr: 0x7abf,
            kind: CycleKind::IoRead,
            data: 0x134,
            size: top_bus::Size::Byte,
            pc: None,
            at: 1,
        })
        .unwrap();
        assert_eq!(
            (io.port, io.address, io.bus_address, io.value),
            (true, 0xbf, 0x7abf, Some(0x34))
        );
        let fetch = Z80Access::from_event(ProbeEvent::Before {
            master: 0,
            addr: 0x7abf,
            kind: CycleKind::Fetch,
            at: 1,
        })
        .unwrap();
        assert_eq!(
            (fetch.port, fetch.address, fetch.kind, fetch.value),
            (false, 0x7abf, CycleKind::Fetch, None)
        );
    }
}
