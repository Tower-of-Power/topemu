// SPDX-License-Identifier: MPL-2.0
//! Stack instructions.

use super::{Checked, Execution, Exit};
use crate::bus::Bus;

impl<B: Bus> Execution<'_, '_, B> {
    pub(super) fn stack(&mut self) -> Checked<()> {
        Err(Exit::Missing)
    }
}
