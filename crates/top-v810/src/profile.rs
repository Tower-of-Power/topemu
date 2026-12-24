// SPDX-License-Identifier: MPL-2.0
//! Processor variants, chosen when the core is built (spec, "Profiles").

use crate::decode::{FLOAT, NVC_FLOAT, NVC_PRIMARY, Op, PRIMARY, Selector};

mod sealed {
    use super::{Op, Selector};

    /// Opcode maps. The two profiles agree on the length of every instruction.
    pub trait Sealed: Copy + core::fmt::Debug + Default + Eq {
        const PRIMARY: &'static [Selector; 64];
        const FLOAT: &'static [Op; 64];
    }
}
use sealed::Sealed;

/// A V810 variant. It is a type, so the opcode map and every difference below
/// are constants of the compiled core. It is not part of a [`crate::Snapshot`]:
/// the machine that owns the core is.
pub trait Profile: Sealed {
    /// System register 6, the processor identification.
    const PIR: u32;
    /// System register 30, a constant without a known meaning.
    const SR30: u32;
    /// Whether CLI, SEI, XB, XH, REV and MPYHW exist.
    const NINTENDO: bool;
}

/// `µPD70732`, as in the NEC PC-FX.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PcFx;

/// NVC, the custom variant of the Nintendo Virtual Boy.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Nvc;

impl Sealed for PcFx {
    const PRIMARY: &'static [Selector; 64] = &PRIMARY;
    const FLOAT: &'static [Op; 64] = &FLOAT;
}

impl Profile for PcFx {
    const PIR: u32 = 0x8100;
    const SR30: u32 = 6;
    const NINTENDO: bool = false;
}

impl Sealed for Nvc {
    const PRIMARY: &'static [Selector; 64] = &NVC_PRIMARY;
    const FLOAT: &'static [Op; 64] = &NVC_FLOAT;
}

impl Profile for Nvc {
    const PIR: u32 = 0x5346;
    const SR30: u32 = 4;
    const NINTENDO: bool = true;
}
