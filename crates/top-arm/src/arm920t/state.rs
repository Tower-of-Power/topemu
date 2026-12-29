// SPDX-License-Identifier: MPL-2.0
//! Standalone `A920` v2 (ADR-0072 §§3, 5, 6 and 8). The machine owns CP15.
//! A trap exit needs no extra state because the instruction is still prefetched.
//! v2 adds the mark of a prefetched word that the bus refused.

use top_state::{MemBlock, Pod, StateError, Stateful};

use crate::{Arm920T, ArmCore, Mode, State};

/// Complete scalar image of an ARM920T core.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Arm920State {
    #[id(1)]
    pub regs: State,
    /// Refused fetches, beside `regs.pipe`.
    #[id(2)]
    pub fetch_aborts: [bool; 2],
}

impl ArmCore<Arm920T> {
    /// Capture the registers, banks and pipeline at an instruction boundary.
    #[must_use]
    pub const fn snapshot(&self) -> Arm920State {
        Arm920State {
            regs: self.state,
            fetch_aborts: self.extra.fetch,
        }
    }

    /// Restore the CPU without issuing bus cycles.
    ///
    /// # Errors
    /// An invalid mode or mismatched bank leaves the core unchanged.
    pub fn restore_state(&mut self, saved: &Arm920State) -> Result<(), StateError> {
        Self::validate(saved, self.config())?;
        self.load_scalars(saved);
        Ok(())
    }
}

impl Stateful for ArmCore<Arm920T> {
    type Scalars = Arm920State;
    type Config = ();

    const CHUNK: [u8; 4] = *b"A920";
    const VERSION: u16 = 2;

    fn config(&self) -> &() {
        &()
    }

    fn save_scalars(&self, out: &mut Arm920State) {
        *out = self.snapshot();
    }

    fn load_scalars(&mut self, src: &Arm920State) {
        self.state = src.regs;
        self.extra.fetch = src.fetch_aborts;
    }

    fn validate(saved: &Arm920State, (): &Self::Config) -> Result<(), StateError> {
        if Mode::from_bits(saved.regs.cpsr).map(Mode::slot) != Some(usize::from(saved.regs.slot)) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}
