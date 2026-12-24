// SPDX-License-Identifier: MPL-2.0
//! Multiply, divide, decimal and ASCII adjust.

use super::{Checked, Execution, Exit};
use crate::bus::Bus;

impl<B: Bus> Execution<'_, '_, B> {
    #[allow(clippy::unused_self)]
    pub(super) fn multiply(&mut self) -> Checked<()> {
        Err(Exit::Missing)
    }
}
