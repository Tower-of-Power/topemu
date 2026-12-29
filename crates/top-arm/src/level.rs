// SPDX-License-Identifier: MPL-2.0
//! Architecture levels of the core (ADR-0072 §2).
//!
//! A level is a type parameter of [`ArmCore`](crate::ArmCore). Every difference between two
//! levels is a constant of the type, so the compiler removes it and an `ARMv4T` user pays
//! nothing for a later level. A level type exists only for a processor that a machine composes.

use core::fmt::Debug;

use crate::CostClass;
use crate::abort::{AbortModel, Faults};
use crate::v6::Exclusive;
use crate::v6::decode::{Added, NOTHING, V6_TABLE};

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
    use core::fmt::Debug;

    use crate::v6::decode::Added;

    /// What a level keeps to itself. It also stops other crates from adding a level.
    pub trait Sealed {
        /// What the level adds, by bits 27:20 and 7:4 of an ARM opcode.
        const ADDED: &'static [Added; 4096];
        /// Extra state kept beside [`State`](crate::State). `()` for `ARMv4T`.
        type Extra: Copy + Eq + Debug;
        /// Initial value of [`Self::Extra`] for `const` constructors.
        const EMPTY_EXTRA: Self::Extra;
        /// Whether `ARMv6` unaligned word and halfword accesses (`CP15 c1` bit `U`) are enabled.
        fn unaligned(_extra: &Self::Extra) -> bool {
            false
        }
        /// The abort latch, for a level that takes aborts.
        fn faults(_extra: &Self::Extra) -> Option<&super::Faults> {
            None
        }
        fn faults_mut(_extra: &mut Self::Extra) -> Option<&mut super::Faults> {
            None
        }
        /// A level without the monitor and instruction costs compiles out both.
        fn v6_mut(_extra: &mut Self::Extra) -> Option<&mut super::V6Extra> {
            None
        }
    }
}

/// Level-specific settings kept beside [`State`](crate::State) for `ARMv6`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct V6Extra {
    /// Whether `CP15 c1` bit `U` is set (unaligned halfword and word accesses).
    pub(crate) unaligned: bool,
    pub(crate) monitor: Option<Exclusive>,
    pub(crate) faults: Faults,
    /// Only live inside `step`. The instruction handlers override the default ALU cost.
    pub(crate) cost: Option<(CostClass, u32)>,
}

/// One processor of the list in ADR-0072 §2.1.
pub trait Level: sealed::Sealed + Copy + Eq + Debug + 'static {
    const ARCH: Arch;
    /// Whether the core asks the bus for coprocessor instructions. If not, they are undefined.
    const COPROCESSORS: bool;
    /// Ask the machine before taking a synchronous exception (ADR-0072 §5).
    const TRAPS: bool = false;
    /// Whether transfers report a fault to the core, and what a data abort leaves in the base
    /// register (ADR-0072 §6). A level with [`AbortModel::None`] never asks the bus.
    const ABORTS: AbortModel = AbortModel::None;
}

/// `ARMv4T` without a coprocessor: the ARM7TDMI and ARM7TDMI-S.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct V4T;

impl sealed::Sealed for V4T {
    const ADDED: &'static [Added; 4096] = &NOTHING;
    type Extra = ();
    const EMPTY_EXTRA: () = ();
}

impl Level for V4T {
    const ARCH: Arch = Arch::V4T;
    const COPROCESSORS: bool = false;
}

/// `ARMv6` with a coprocessor port: the ARM1136 of the Zeebo (first revision, U-5401).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct V6;

impl sealed::Sealed for V6 {
    const ADDED: &'static [Added; 4096] = &V6_TABLE;
    type Extra = V6Extra;
    const EMPTY_EXTRA: V6Extra = V6Extra {
        unaligned: false,
        monitor: None,
        faults: Faults::NONE,
        cost: None,
    };

    fn unaligned(extra: &V6Extra) -> bool {
        extra.unaligned
    }

    fn faults(extra: &V6Extra) -> Option<&Faults> {
        Some(&extra.faults)
    }

    fn faults_mut(extra: &mut V6Extra) -> Option<&mut Faults> {
        Some(&mut extra.faults)
    }

    fn v6_mut(extra: &mut V6Extra) -> Option<&mut V6Extra> {
        Some(extra)
    }
}

impl Level for V6 {
    const ARCH: Arch = Arch::V6;
    const COPROCESSORS: bool = true;
    const ABORTS: AbortModel = AbortModel::BaseRestored;
}

/// ARM920T of the N-Gage. Same instruction set as [`V4T`], with both machine ports
/// and aborts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Arm920T;

impl sealed::Sealed for Arm920T {
    const ADDED: &'static [Added; 4096] = &NOTHING;
    type Extra = Faults;
    const EMPTY_EXTRA: Faults = Faults::NONE;

    fn faults(extra: &Faults) -> Option<&Faults> {
        Some(extra)
    }

    fn faults_mut(extra: &mut Faults) -> Option<&mut Faults> {
        Some(extra)
    }
}

impl Level for Arm920T {
    const ARCH: Arch = Arch::V4T;
    const COPROCESSORS: bool = true;
    const TRAPS: bool = true;
    const ABORTS: AbortModel = AbortModel::BaseRestored;
}

// Run the original port tests on the production ARMv4T level with a coprocessor.
#[cfg(test)]
pub(crate) type WithCoprocessor = Arm920T;
