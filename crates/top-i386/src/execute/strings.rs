// SPDX-License-Identifier: MPL-2.0
//! String instructions with their repeat prefixes, `IN` and `OUT`.

use super::{Checked, Execution, Exit};
use crate::bus::Bus;

impl<B: Bus> Execution<'_, '_, B> {
    #[allow(clippy::unused_self)]
    pub(super) fn strings(&mut self) -> Checked<()> {
        Err(Exit::Missing)
    }
}
