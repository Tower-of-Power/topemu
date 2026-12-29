// SPDX-License-Identifier: MPL-2.0
//! Standalone `ARV6` v2 at an instruction boundary (ADR-0072 §8, ADR-0062 §4).
//! The prefetched words and inactive banks are part of `State`. The mutable U
//! setting and the local monitor must also survive a cut between LDREX and STREX.
//! So must the mark of a prefetched word that the bus refused (v2, ADR-0072 step 9).
//! A step has delivered its cost by this point. The machine owns the cost table.

use top_state::{MemBlock, Pod, StateError, Stateful};

use crate::{ArmCore, Mode, Size, State, V6};

/// One armed reservation. This level has only word exclusives.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod)]
pub struct Exclusive {
    #[id(1)]
    pub address: u32,
    /// Width in bytes.
    #[id(2)]
    pub size: u8,
}

/// Complete scalar image of an `ARMv6` core.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct V6State {
    #[id(1)]
    pub regs: State,
    #[id(2)]
    pub unaligned: bool,
    #[id(3)]
    pub monitor: Option<Exclusive>,
    /// Refused fetches, beside `regs.pipe`.
    #[id(4)]
    pub fetch_aborts: [bool; 2],
}

impl ArmCore<V6> {
    /// Capture the core without refetching either instruction.
    #[must_use]
    pub const fn snapshot(&self) -> V6State {
        V6State {
            regs: self.state,
            unaligned: self.extra.unaligned,
            monitor: self.extra.monitor,
            fetch_aborts: self.extra.faults.fetch,
        }
    }

    /// # Errors
    /// An invalid mode, bank or reservation leaves the entire core unchanged.
    pub fn restore_state(&mut self, saved: &V6State) -> Result<(), StateError> {
        Self::validate(saved, self.config())?;
        self.load_scalars(saved);
        Ok(())
    }
}

impl Stateful for ArmCore<V6> {
    type Scalars = V6State;
    type Config = ();

    const CHUNK: [u8; 4] = *b"ARV6";
    const VERSION: u16 = 2;

    fn config(&self) -> &() {
        &()
    }

    fn save_scalars(&self, out: &mut V6State) {
        *out = self.snapshot();
    }

    fn load_scalars(&mut self, src: &V6State) {
        self.state = src.regs;
        self.extra.unaligned = src.unaligned;
        self.extra.monitor = src.monitor;
        self.extra.faults.fetch = src.fetch_aborts;
    }

    fn validate(saved: &V6State, (): &Self::Config) -> Result<(), StateError> {
        if Mode::from_bits(saved.regs.cpsr).map(Mode::slot) != Some(usize::from(saved.regs.slot))
            || saved
                .monitor
                .is_some_and(|m| m.size != Size::Word as u8 || m.address & 3 != 0)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}
