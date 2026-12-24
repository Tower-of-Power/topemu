// SPDX-License-Identifier: MPL-2.0
//! Moves, arithmetic and logic.

use super::{Checked, Execution, Exit};
use crate::bus::Bus;

impl<B: Bus> Execution<'_, '_, B> {
    pub(super) fn data(&mut self) -> Checked<()> {
        Err(Exit::Missing)
    }
}
