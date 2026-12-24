// SPDX-License-Identifier: MPL-2.0
//! Shifts, rotates, double shifts, bit tests and bit scans.

use super::{Checked, Execution, Exit};
use crate::bus::Bus;

impl<B: Bus> Execution<'_, '_, B> {
    #[allow(clippy::unused_self)]
    pub(super) fn bits(&mut self) -> Checked<()> {
        Err(Exit::Missing)
    }
}
