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
use crate::cache::{self, RAM_LEN, RAM_MASK};
use crate::decode::{decode, range};
use crate::isa::Load;
use crate::master::Sh7604;
use top_bus::measure;

pub(super) fn registers(r: &crate::isa::Registers) -> measure::Regs {
    let mut out = [0; measure::REGS];
    out[..16].copy_from_slice(&r.r);
    out[16..22].copy_from_slice(&[r.sr, r.pr, r.gbr, r.vbr, r.mach, r.macl]);
    out
}

/// A literal of the program is not an input of its loop.
pub(super) fn literal(word: u16) -> bool {
    matches!(word >> 12, 9 | 13)
}

pub(super) fn region(address: u32) -> u32 {
    match address & 0x1fff_ffff {
        0x4020..=0x402f => address & 0xffff_fff0,
        0x4000..=0x43ff => address & 0xffff_fffe,
        _ if address >> 29 == 7 => address,
        _ => address & 0xfffc_0000,
    }
}

impl Sh7604 {
    /// Issue up to `limit` instructions. Returns how many were issued and the
    /// phase to continue in: `Issue` when the last one also retired.
    #[inline(never)]
    pub(super) fn quiet_run(&mut self, line: &mut FetchLine, limit: u8) -> (u8, Phase) {
        let s = &mut self.s;
        // Establish cache::ram's size once for the contiguous word fetch.
        let bytes: &[u8; RAM_LEN] = self.data.bytes().try_into().expect("SH-2 cache size");
        let mut hint = *line;
        let mut pc = s.regs.pc;
        let mut slot = s.slot;
        let mut retired = 0;
        // Keep the last retired word in a register; only the exit latches
        // need the word or its deferral class.
        let mut last_word = 0;
        let unit = self.config.master;
        let now = s.now;
        let (phase, fetched) = loop {
            let from = pc;
            if retired == limit {
                break (Phase::Issue, last_word);
            }
            let index = if let Some(index) = hint.get(pc) {
                index
            } else if pc >> 29 == 0
                && let Some(way) = s.cache.play_hit(pc)
            {
                hint = FetchLine {
                    base: pc & !15,
                    index: cache::index(way, pc & !15),
                };
                // Use the same line offset as a hint hit, so the common
                // fetch needs only the low four PC bits on either path.
                hint.index_at(pc)
            } else {
                break (Phase::Fetch, last_word);
            };
            // Only a word starting at the last byte wraps across the array.
            let word = if index < RAM_MASK {
                u16::from_be_bytes([bytes[index], bytes[index + 1]])
            } else {
                u16::from_be_bytes([bytes[RAM_MASK], bytes[0]])
            };
            let op = decode(word);
            let code = op as u8;
            if code <= range::LAST_REGISTER {
                last_word = word;
                s.regs.apply_register_form(op, word);
                pc = slot.take().unwrap_or(pc.wrapping_add(2));
            } else if code > range::LAST_QUIET {
                // Stores, SLEEP, LDC Rm,SR and other unheld forms leave at once.
                break (Phase::Execute, word);
            } else if code <= range::LAST_BRANCH {
                if slot.is_some() {
                    break (Phase::Execute, word);
                }
                last_word = word;
                s.regs.pc = pc;
                (pc, slot, _) = s.regs.branch_flow(op, word, false);
            } else if code >= range::FIRST_INTERNAL {
                last_word = word;
                s.regs.apply_internal_form(op, word);
                pc = slot.take().unwrap_or(pc.wrapping_add(2));
            } else {
                let Some(load) = Load::decode(op) else {
                    unreachable!("load range");
                };
                let base = slot.map_or(pc.wrapping_add(4), |v| v.wrapping_add(2));
                let operand = load.address(&s.regs, word, base);
                let addr = operand.address;
                // A miss changes nothing here: the turn loop repeats the load.
                if addr >> 29 != 0 {
                    break (Phase::Execute, word);
                }
                let Some(way) = s.cache.play_hit(addr) else {
                    break (Phase::Execute, word);
                };
                last_word = word;
                if !literal(word) {
                    measure::load(unit, addr, region(addr));
                }
                hint.cached_access(addr);
                load.postincrement(&mut s.regs, word, addr);
                let value = cache::get(&self.data, cache::index(way, addr), operand.size);
                load.writeback(&mut s.regs, word, value);
                pc = slot.take().unwrap_or(pc.wrapping_add(2));
            }
            retired += 1;
            measure::step(unit, from, pc, now + u64::from(retired) * TICK, || {
                registers(&s.regs)
            });
        };
        // Only a fetched word resets the operand latch. An immediate fetch
        // miss must preserve the incoming latches, including IRQ deferral.
        if retired != 0 || phase == Phase::Execute {
            s.word = fetched;
            s.operand = 0;
        }
        if retired != 0 {
            s.regs.pc = pc;
            s.slot = slot;
            s.irq_defer = (decode(last_word) as u8) >= range::FIRST_QUIET_DEFER;
            self.retired = self.retired.wrapping_add(u64::from(retired));
        }
        *line = hint;
        // Only the last issue can be waiting for its fetch or execution.
        let issued = retired + u8::from(phase != Phase::Issue);
        measure::count("quiet.runs", 1);
        measure::count("quiet.retired", u64::from(retired));
        measure::span("quiet.limit", u64::from(limit));
        measure::span("quiet.issued", u64::from(issued));
        measure::count(
            match phase {
                Phase::Issue => "quiet.end.limit",
                Phase::Fetch => "quiet.end.fetch-miss",
                _ => "quiet.end.leave",
            },
            1,
        );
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
