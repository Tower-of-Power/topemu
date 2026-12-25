// SPDX-License-Identifier: MPL-2.0
//! Processor variants, chosen when the core is built (spec, "Profiles").

use top_state::pod_struct;

use crate::decode::{FLOAT, NVC_FLOAT, NVC_PRIMARY, Op, PRIMARY, Selector};

mod sealed {
    use super::{Op, Selector};

    /// Opcode maps. The two profiles agree on the length of every instruction.
    pub trait Sealed: Copy + core::fmt::Debug + Default + Eq {
        const PRIMARY: &'static [Selector; 64];
        const FLOAT: &'static [Op; 64];
        /// Registers that only this profile has.
        type Own: Own;
    }

    /// System registers beyond the shared ones.
    pub trait Own: Copy + core::fmt::Debug + Eq {
        const RESET: Self;
        /// Whether the profile has this register and it can be written.
        fn has(id: u8) -> bool;
        fn read(&self, id: u8) -> u32;
        fn load(&mut self, id: u8, value: u32);
    }
}
pub(crate) use sealed::{Own, Sealed};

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

/// The PC-FX has none.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NoRegisters;

impl Own for NoRegisters {
    const RESET: Self = Self;

    fn has(_: u8) -> bool {
        false
    }

    fn read(&self, _: u8) -> u32 {
        0
    }

    fn load(&mut self, _: u8, _: u32) {}
}

/// System registers 29 and 31 of [`Nvc`] (spec "Profiles", note 6). They are
/// not in the shared [`crate::Snapshot`]: the machine has to save them beside
/// it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NvcRegisters {
    /// The word last written to register 29.
    pub sr29: u32,
    /// The word last written to register 31, before the absolute value.
    pub sr31: u32,
}

pod_struct!(NvcRegisters {
    1 => sr29: u32,
    2 => sr31: u32,
});

impl Own for NvcRegisters {
    const RESET: Self = Self { sr29: 0, sr31: 0 };

    fn has(id: u8) -> bool {
        matches!(id, 29 | 31)
    }

    fn read(&self, id: u8) -> u32 {
        match id {
            29 => self.sr29,
            31 => (self.sr31 as i32).unsigned_abs(),
            _ => 0,
        }
    }

    fn load(&mut self, id: u8, value: u32) {
        match id {
            29 => self.sr29 = value,
            31 => self.sr31 = value,
            _ => {}
        }
    }
}

impl Sealed for PcFx {
    const PRIMARY: &'static [Selector; 64] = &PRIMARY;
    const FLOAT: &'static [Op; 64] = &FLOAT;
    type Own = NoRegisters;
}

impl Profile for PcFx {
    const PIR: u32 = 0x8100;
    const SR30: u32 = 6;
    const NINTENDO: bool = false;
}

impl Sealed for Nvc {
    const PRIMARY: &'static [Selector; 64] = &NVC_PRIMARY;
    const FLOAT: &'static [Op; 64] = &NVC_FLOAT;
    type Own = NvcRegisters;
}

impl Profile for Nvc {
    const PIR: u32 = 0x5346;
    const SR30: u32 = 4;
    const NINTENDO: bool = true;
}
