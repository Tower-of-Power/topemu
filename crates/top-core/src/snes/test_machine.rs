// SPDX-License-Identifier: MPL-2.0
//! Direct machine access for the tests of this family.

use super::{KEY, Machine, Snes};
use crate::System;

/// Drive or inspect the machine between runs without a debug epoch.
pub trait WithMachine {
    fn with_machine<T>(&mut self, op: impl FnOnce(&mut Machine) -> T) -> T;
}

impl WithMachine for System<Snes> {
    fn with_machine<T>(&mut self, op: impl FnOnce(&mut Machine) -> T) -> T {
        self.access(&KEY).drive(op)
    }
}
