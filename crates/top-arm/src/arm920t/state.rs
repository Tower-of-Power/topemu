// SPDX-License-Identifier: MPL-2.0
//! Standalone `A920` v1 (ADR-0072 §§3, 5 and 8). The machine owns CP15.
//! A trap exit needs no extra state because the instruction is still prefetched.

use top_state::{MemBlock, StateError, Stateful};

use crate::{Arm920T, ArmCore, Mode, State};

impl ArmCore<Arm920T> {
    /// Capture the registers, banks and pipeline at an instruction boundary.
    #[must_use]
    pub const fn snapshot(&self) -> State {
        self.state
    }

    /// Restore the CPU without issuing bus cycles.
    ///
    /// # Errors
    /// An invalid mode or mismatched bank leaves the core unchanged.
    pub fn restore_state(&mut self, saved: &State) -> Result<(), StateError> {
        Self::validate(saved, self.config())?;
        self.load_scalars(saved);
        Ok(())
    }
}

impl Stateful for ArmCore<Arm920T> {
    type Scalars = State;
    type Config = ();

    const CHUNK: [u8; 4] = *b"A920";
    const VERSION: u16 = 1;

    fn config(&self) -> &() {
        &()
    }

    fn save_scalars(&self, out: &mut State) {
        *out = self.snapshot();
    }

    fn load_scalars(&mut self, src: &State) {
        self.state = *src;
    }

    fn validate(saved: &State, (): &Self::Config) -> Result<(), StateError> {
        if Mode::from_bits(saved.cpsr).map(Mode::slot) != Some(usize::from(saved.slot)) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}
