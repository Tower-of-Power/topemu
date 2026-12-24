// SPDX-License-Identifier: MPL-2.0
//! Jumps, calls and returns.

use super::{Checked, Execution, Exit};
use crate::bus::Bus;

impl<B: Bus> Execution<'_, '_, B> {
    pub(super) fn flow(&mut self) -> Checked<()> {
        Err(Exit::Missing)
    }
}
