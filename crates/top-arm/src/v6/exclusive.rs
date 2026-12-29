// SPDX-License-Identifier: MPL-2.0
//! Local monitor for the single processor and flat address space of ADR-0072 §6.
//!
//! 1. `LDREX Rt, [Rn]` reserves one aligned word. `STREX Rd, Rt, [Rn]` consumes
//!    that reservation, returning zero after a write and one without a write.
//!    A failed condition leaves the monitor alone. Neither operation uses the SWP bus lock.
//! 2. The address and size belong to the reservation, not the contents of memory.
//!    On this model, reset, exception entry and a store touching the word clear it
//!    (U-5405). The machine can also clear it on a context switch or external write.
//! 3. Exclusive words always require alignment, independent of U. A misaligned one takes the
//!    data abort before it reaches the bus, whatever the monitor holds, and never becomes
//!    four byte accesses. An unsupported operand is undefined and is looked at first.
//! 4. An aborted `LDREX` arms nothing and loads nothing. An aborted `STREX` leaves its
//!    status register alone. The exception entry clears the monitor (point 2).
//!
//! References (official for the ISA, no silicon measurements)
//! - ARM DDI 0100I, A2 (synchronization primitives), A4 (`LDREX`, `STREX`).
//! - ARM DDI 0406C, A3.4 (local monitors), A8 (`CLREX`, from `ARMv6K`).
//! - `docs/research/zeebo/README.md:209-211` (instruction levels, U-5401).

use super::{Exclusive, decode::valid_word_exclusive};
use crate::{ArmCore, Bus, CostClass, Kind, Level, Size, V6};

impl ArmCore<V6> {
    /// Discard the local reservation, for example when the machine switches contexts.
    pub fn clear_exclusive(&mut self) {
        self.clear_monitor();
    }
}

impl<L: Level> ArmCore<L> {
    pub(super) fn exclusive<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let rn = ((op >> 16) & 15) as usize;
        let rd = ((op >> 12) & 15) as usize;
        let rt = (op & 15) as usize;
        let address = self.state.r[rn];
        // The table checked bits 27:20 and 7:4. Check the remaining fixed fields.
        let load = op & (1 << 20) != 0;
        if op & 0xF00 != 0xF00 || (load && rt != 15) || !valid_word_exclusive(op) {
            self.undefined(bus);
            return;
        }
        if address & 3 != 0 {
            self.record_cost(if load {
                CostClass::Load
            } else {
                CostClass::Store
            });
            self.advance(bus, if load { Kind::S } else { Kind::N });
            self.refuse_data(address, !load);
            return;
        }
        let word = Exclusive {
            address,
            size: Size::Word as u8,
        };
        if load {
            self.record_cost(CostClass::Load);
            self.advance(bus, Kind::S);
            let value = self.read_word_data(bus, Kind::N, address);
            if self.data_aborted() {
                return;
            }
            self.state.r[rd] = value;
            if let Some(v6) = L::v6_mut(&mut self.extra) {
                v6.monitor = Some(word);
            }
        } else {
            self.record_cost(CostClass::Store);
            self.advance(bus, Kind::N);
            let held = L::v6_mut(&mut self.extra).and_then(|v| v.monitor.take());
            if held == Some(word) {
                self.write_word_data(bus, Kind::N, address, self.state.r[rt]);
                if self.data_aborted() {
                    return;
                }
            }
            self.state.r[rd] = u32::from(held != Some(word));
        }
    }
}
