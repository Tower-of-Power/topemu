// SPDX-License-Identifier: MPL-2.0
//! Alice: a transfer of the processor to Chip RAM or to a custom register.
//!
//! The allocator of [`crate::slot`] says who has a colour clock. This module
//! says in which colour clocks the processor asks for one, and when its
//! transfer ends. It knows nothing of the processor: the machine tells it that
//! a transfer has opened, and it tells the machine that the transfer is over.
//!
//! ```text
//! colour clock   processor clocks   what happens
//! arrival        0 to 3             the rest of the colour clock in which the
//!                                   transfer opened, if it did not open at
//!                                   the start of one
//! first          4                  the address reaches Alice; no request
//! denied         4 each             the request loses to DMA
//! granted        4                  the transfer; the processor has the data
//!                                   at the end
//! ```
//!
//! # Use in a step of the machine
//!
//! A step is one colour clock. The numbers are those of ADR-0057 section 4.
//!
//! ```text
//! item 3   [`ProcessorAccess::asks`] gives `Requests::processor`
//! item 4   when the owner is the processor, the machine reads or writes the
//!          memory or the register. This is the only access of the transfer
//! item 7   the processor runs its four clocks, with the transfer still open.
//!          When one opens in them: [`ProcessorAccess::open`]
//! end      [`ProcessorAccess::ends`]; when true, the machine completes the
//!          waiting transfer of the processor with the data kept from item 4.
//!          What the processor does next begins in the next step
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. A transfer that is never denied takes 8 to 11 processor clocks, and 4
//!    more for each denied colour clock. (Single source \[9]
//!    `custom.cpp:12952-13056`; no measurement: `U-4908`.)
//! 2. A transfer to a custom register takes the same time as one to Chip RAM,
//!    also for those of Lisa and Paula: they are on the same bus, behind Alice.
//!    Their port has 16 bits, so a long word is two transfers there and one in
//!    Chip RAM. (Official \[1] for the bus; single source \[9]
//!    `memory.cpp:2805-2822` for the ports and `newcpu.cpp:8720-8735` for the
//!    transfers.)
//! 3. The memory or the register is accessed once, in the granted colour clock,
//!    at item 4, where the Copper writes its registers. The place inside the
//!    colour clock is a choice: \[9] has the access between the grant and the
//!    end of the colour clock, `custom.cpp:12959-13011`.
//! 4. A transfer that the port or the alignment splits is one transfer for each
//!    part, and each waits for a slot of its own. DMA can come between them.
//!    (Official for the split, MC68020 User's Manual section 5.2.1; single
//!    source \[9] for the slots.)
//! 5. Between the read and the write of an instruction that locks the bus of
//!    the processor (`TAS`, `CAS`, `CAS2`), Alice gives slots to DMA as always.
//!    (Choice, `U-4908`.)
//! 6. Transfers to the ROMs, the interface adapters and Akiko's registers ask
//!    for no slot. (Single source \[9] `newcpu.cpp:8720-8747`, where only
//!    the memory types of Chip RAM and the custom registers wait for one.)
//!
//! How long the Blitter can keep the processor waiting is in quirks 3 and 4 of
//! [`crate::slot`]. Only the colour clocks in which the processor asks count.
//!
//! # Known unknowns
//!
//! - `U-4908`: the length of a transfer on this board.
//!
//! References are numbered in the crate header.

#[cfg(test)]
mod tests;

use top_state::pod_struct;

use crate::slot::Owner;

/// The transfer of the processor that needs a slot. At most one is open.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessorAccess {
    /// A transfer is open.
    pub open: bool,
    /// Steps that begin before the one of the first request, that one
    /// included.
    pub delay: u8,
}

pod_struct!(ProcessorAccess {
    1 => open: bool,
    2 => delay: u8 => 0..3,
});

impl ProcessorAccess {
    /// The state after reset.
    pub const RESET: Self = Self {
        open: false,
        delay: 0,
    };
}

impl Default for ProcessorAccess {
    fn default() -> Self {
        Self::RESET
    }
}

impl ProcessorAccess {
    /// A transfer has opened after `clock` processor clocks of this step, 0 to
    /// 4. The next part of a split transfer opens at 4, when the part before
    /// it ends.
    pub fn open(&mut self, clock: u8) {
        *self = Self {
            open: true,
            // At clock 0 this colour clock is the first one of the table.
            delay: if clock == 0 { 1 } else { 2 },
        };
    }

    /// Begins a step, and says whether the processor asks for its slot. Call it
    /// once per colour clock.
    pub fn asks(&mut self) -> bool {
        self.delay = self.delay.saturating_sub(1);
        self.open && self.delay == 0
    }

    /// Ends a step in which `owner` had the slot, and says whether the transfer
    /// is over.
    pub fn ends(&mut self, owner: Owner) -> bool {
        let over = self.open && owner == Owner::Processor;
        if over {
            self.open = false;
        }
        over
    }
}
