// SPDX-License-Identifier: MPL-2.0
//! A quiet run: consecutive instructions that nothing outside the CPU can see.
//!
//! The turn loop charges, samples and offers at every issue. Inside a run
//! none of that can have an effect, so [`Sh7604::quiet_run`] only executes,
//! and [`Sh7604::settle_run`] pays for all the issues at once.
//!
//! The bound is exact and is known before the run starts. It is the lowest of
//! the peer offer, the turn's cut and the last interrupt sample before the
//! next device event ([`super::PlayPort::quiet_until`]). The caller starts no
//! run while an on-chip interrupt or DMA is enabled, or while a sampled level
//! could still be accepted.
//!
//! Only register forms, multiplies, system register moves, branches and loads
//! that hit the cache run here. `LDC Rm,SR` does not: it can unmask the sampled
//! level. Any other instruction leaves the run after its issue, before it changes
//! anything, and the turn loop continues it from that phase.
use super::{FetchLine, Phase, PlayState, TICK};
use crate::cache;
use crate::decode::{Instruction, class, classes, decode};
use crate::isa::{Action, IsaHypotheses, Load};
use crate::master::{Scalars, Sh7604};

/// Out of line, so the forms that dominate a run do not pay for its registers.
#[inline(never)]
fn internal_form(s: &mut Scalars, op: Instruction, isa: IsaHypotheses) {
    let action = s
        .regs
        .execute_decoded(op, s.word, s.slot.take(), 0, s.values, isa);
    debug_assert!(
        matches!(
            action,
            Action::Retire {
                slot_target: None,
                ..
            }
        ),
        "an internal form retires at once"
    );
}

impl Sh7604 {
    /// Issue up to `limit` instructions. Returns how many were issued and the
    /// phase to continue in: `Issue` when the last one also retired.
    #[inline(never)]
    pub(super) fn quiet_run(&mut self, line: &mut FetchLine, limit: u8) -> (u8, Phase) {
        let s = &mut self.s;
        let bytes = self.data.bytes();
        let mut hint = *line;
        let mut issued = 0;
        let mut retired = 0;
        // The retirement count right after the last system register move.
        let mut deferred = 0;
        let phase = loop {
            if issued == limit {
                break Phase::Issue;
            }
            issued += 1;
            let pc = s.regs.pc;
            let index = if let Some(index) = hint.get(pc) {
                index
            } else if pc >> 29 == 0
                && let Some(way) = s.cache.play_hit(pc)
            {
                hint = FetchLine {
                    base: pc & !15,
                    index: cache::index(way, pc & !15),
                };
                cache::index(way, pc)
            } else {
                break Phase::Fetch;
            };
            let word = u16::from_be_bytes([bytes[index & 4095], bytes[(index + 1) & 4095]]);
            s.word = word;
            s.operand = 0;
            let op = decode(word);
            let kind = classes(op);
            if kind & class::REGISTER != 0 {
                s.regs.apply_register_form(op, word);
                s.regs.pc = s.slot.take().unwrap_or(pc.wrapping_add(2));
            } else if kind & class::BRANCH != 0 && s.slot.is_none() {
                (s.regs.pc, s.slot, _) = s.regs.branch_flow(op, word, false);
            } else if kind & class::LOAD != 0
                && let Some(load) = Load::decode(op)
            {
                let base = s.slot.map_or(pc.wrapping_add(4), |v| v.wrapping_add(2));
                let operand = load.address(&s.regs, word, base);
                let addr = operand.address;
                // A miss changes nothing here: the turn loop repeats the load.
                if addr >> 29 != 0 {
                    break Phase::Execute;
                }
                let Some(way) = s.cache.play_hit(addr) else {
                    break Phase::Execute;
                };
                hint.cached_access(addr);
                load.postincrement(&mut s.regs, word, addr);
                let value = cache::get(&self.data, cache::index(way, addr), operand.size);
                load.writeback(&mut s.regs, word, value);
                s.regs.pc = s.slot.take().unwrap_or(pc.wrapping_add(2));
            } else if kind & class::INTERNAL != 0 {
                internal_form(s, op, self.config.isa);
                if kind & class::SYSTEM_TRANSFER != 0 {
                    deferred = retired + 1;
                }
            } else {
                break Phase::Execute;
            }
            retired += 1;
        };
        if retired != 0 {
            // No level can be accepted inside the run, so only the last
            // instruction's deferral is ever read.
            s.irq_defer = deferred == retired;
            self.retired = self.retired.wrapping_add(retired);
        }
        *line = hint;
        (issued, phase)
    }

    /// Pay for `issued` one-clock issues, none of which reaches the offer.
    pub(super) fn settle_run(&mut self, p: &mut PlayState, issued: u8) {
        debug_assert!(issued < p.peer, "a run ends before the offer");
        self.s.now += u64::from(issued) * TICK;
        self.s.peripherals.play_issues(issued);
        p.peer -= issued;
        let md = p.md.max(1);
        p.md = if md > issued {
            md - issued
        } else {
            50 - (issued - md)
        };
    }
}
