// SPDX-License-Identifier: MPL-2.0
//! MC68EC020 instruction fetch, from the cache or the external bus.
//!
//! 1. Only the instruction stream participates, including extension
//!    words. Even an operand read with a program function code bypasses
//!    the cache. Data writes leave cached instructions stale. A taken
//!    branch or SR load refills the pipe from the new stream. (Official
//!    \[1] §4.1, pp. 4-1–4-2.)
//! 2. A7..2 select one of 64 long words. A hit requires a valid tag
//!    matching A31..8 and FC2, including the eight address bits absent
//!    from the EC part's pins. A1 selects the requested half. A miss
//!    reads both halves from the aligned address, even for a request
//!    starting in the low word. (Official \[1] fig. 4-1, pp. 4-1–4-2,
//!    §8.1.1, pp. 8-1–8-2.)
//! 3. CACR.E enables lookup and fill. With CACR.F set, hits still
//!    serve but misses cannot replace entries. Disabling preserves
//!    entries. CACR.C and CACR.CE clear valid bits independently of
//!    enable and freeze, with CAAR bits 7..2 selecting the CE entry.
//!    Reset clears validity, E and F. (Official \[1] §§4.2–4.3.2,
//!    pp. 4-3–4-4, figs. 4-2–4-3.)
//!
//! # Known limits
//!
//! The external CDIS debug input is assumed inactive. Hits add no
//! bus delay (§8.1.1). Instruction overlap is provisional (U-4908).
//!
//! # References
//!
//! - \[1] Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*,
//!   M68020UM/AD Rev. 2.

use super::{BusUnit, Cpu, PLACE_DISPATCH, Sequencer, dispatch};
use crate::bus::{FC_SUPERVISOR_PROGRAM, FC_USER_PROGRAM, Transfer};
use crate::pending::{EXCEPTION_IDLE, RESET_IDLE};
use crate::state::{CACR_E, CACR_F};

impl Cpu {
    /// True when a prefetch made progress or opened a transfer.
    pub(super) fn try_prefetch(&mut self) -> bool {
        if self.registers.stopped
            || self.pending.reset_step != RESET_IDLE
            || self.pending.exception_step != EXCEPTION_IDLE
            || self.bus.rmw_lock
            || self.bus.transfer.is_some()
            || !self.bus.pipe.has_room()
        {
            return false;
        }
        let address = self.bus.pipe.next_address;
        if self.bus.pipe.holding_word(address).is_some() {
            self.take_holding_words();
            return true;
        }

        let aligned = address & !3;
        let hit = if self.registers.cacr & CACR_E != 0 {
            self.cache.lookup(aligned, self.registers.supervisor())
        } else {
            None
        };
        if let Some(data) = hit {
            self.supply_prefetch(aligned, data);
        } else {
            self.bus.open(BusUnit::prefetch_request(
                aligned,
                BusUnit::program_space(&self.registers),
            ));
        }
        true
    }

    /// Only the last grant completes a line. Recover its logical address
    /// from the saved transfer, including when the last byte was at $FFFFFFFF.
    pub(super) fn finish_prefetch(&mut self, transfer: Transfer) {
        let address = transfer.address.wrapping_sub(u32::from(transfer.size)) & !3;
        if self.registers.cacr & (CACR_E | CACR_F) == CACR_E
            && transfer.size == 4
            && matches!(
                transfer.function_code,
                FC_USER_PROGRAM | FC_SUPERVISOR_PROGRAM
            )
        {
            let supervisor = transfer.function_code == FC_SUPERVISOR_PROGRAM;
            self.cache.fill(address, supervisor, transfer.data);
        }
        self.supply_prefetch(address, transfer.data);
    }

    fn supply_prefetch(&mut self, address: u32, data: u32) {
        self.bus.pipe.holding = data;
        self.bus.pipe.holding_address = address;
        self.bus.pipe.holding_valid = true;
        self.take_holding_words();
    }

    fn take_holding_words(&mut self) {
        while self.bus.pipe.has_room() {
            let address = self.bus.pipe.next_address;
            let Some(word) = self.bus.pipe.holding_word(address) else {
                break;
            };
            self.bus.pipe.push(word, address);
            self.bus.pipe.next_address = address.wrapping_add(2);
        }
        // The second handler fetch checks pending trace and interrupts
        // even when both prefetches hit and no external grant is needed.
        if self.sequencer.place == PLACE_DISPATCH
            && self.sequencer.mode_field == dispatch::EXCEPTION_PREFETCH
            && !self.bus.pipe.has_room()
        {
            self.sequencer = Sequencer::idle();
            self.boundary();
        }
    }
}
