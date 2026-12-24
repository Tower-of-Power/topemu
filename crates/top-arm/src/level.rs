// SPDX-License-Identifier: MPL-2.0
//! Architecture levels of the core (ADR-0072 §2).
//!
//! A level is a type parameter of [`ArmCore`](crate::ArmCore). Every difference between two
//! levels is a constant of the type, so the compiler removes it and an `ARMv4T` user pays
//! nothing for a later level. A level type exists only for a processor that a machine composes.

use core::fmt::Debug;

/// Steps of the ARM architecture, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Arch {
    V4T,
    V5T,
    V5TE,
    V5TEJ,
    V6,
    V6K,
}

pub(crate) mod sealed {
    use crate::arm::Class;

    /// What a level keeps to itself. It also stops other crates from adding a level.
    pub trait Decode {
        /// The class of an ARM opcode, by bits 27:20 and 7:4.
        const CLASSES: &'static [Class; 4096];
    }
}

/// One processor of the list in ADR-0072 §2.1.
pub trait Level: sealed::Decode + Copy + Eq + Debug + 'static {
    const ARCH: Arch;
    /// Whether the core asks the bus for coprocessor instructions. If not, they are undefined.
    const COPROCESSORS: bool;
}

/// `ARMv4T` without a coprocessor: the ARM7TDMI and ARM7TDMI-S.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct V4T;

impl sealed::Decode for V4T {
    const CLASSES: &'static [crate::arm::Class; 4096] = &crate::arm::TABLE;
}

impl Level for V4T {
    const ARCH: Arch = Arch::V4T;
    const COPROCESSORS: bool = false;
}

/// `ARMv4T` with a coprocessor port. Only the tests of the port use it.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WithCoprocessor;

#[cfg(test)]
impl sealed::Decode for WithCoprocessor {
    const CLASSES: &'static [crate::arm::Class; 4096] = &crate::arm::COPROCESSOR_TABLE;
}

#[cfg(test)]
impl Level for WithCoprocessor {
    const ARCH: Arch = Arch::V4T;
    const COPROCESSORS: bool = true;
}
