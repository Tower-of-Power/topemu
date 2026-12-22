// SPDX-License-Identifier: MPL-2.0
//! Colour output selected once per command, before walking its slots.

use super::super::{
    registers::{ADDDSEL, B_CMD, DSTENZ, DSTWRZ, GOURD, GOURZ, PATDSEL, SRCENZ, SRCSHADE, ZMODE},
    schedule::Operation,
};

pub(in crate::blitter) const GENERAL: u8 = 0;
pub(in crate::blitter) const PATTERN: u8 = 1;
pub(in crate::blitter) const SOURCE: u8 = 2;
pub(in crate::blitter) const GOURAUD: u8 = 3;

pub(super) enum Ink {
    General,
    Pattern,
    Source,
    Gouraud,
}

impl Ink {
    pub(super) fn for_command(op: &Operation) -> Self {
        let cmd = op.regs.0[B_CMD];
        if cmd & ADDDSEL != 0 {
            if cmd & GOURD != 0 && cmd & (SRCENZ | DSTENZ | DSTWRZ | ZMODE | GOURZ) == 0 {
                Self::Gouraud
            } else {
                Self::General
            }
        } else if cmd & PATDSEL != 0 {
            Self::Pattern
        } else if cmd & ((15 << 21) | SRCSHADE) == 12 << 21 {
            // The common texture walkers are source copies with the normal
            // generator increments. Keep their source alignment and scale.
            Self::Source
        } else {
            Self::General
        }
    }
}
