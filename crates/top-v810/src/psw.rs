// SPDX-License-Identifier: MPL-2.0
//! Program status word bits.

pub const Z: u32 = 1;
pub const S: u32 = 2;
pub const OV: u32 = 4;
pub const CY: u32 = 8;
pub const FPR: u32 = 0x10;
pub const FUD: u32 = 0x20;
pub const FOV: u32 = 0x40;
pub const FZD: u32 = 0x80;
pub const FIV: u32 = 0x100;
pub const FRO: u32 = 0x200;
pub const ID: u32 = 0x1000;
pub const AE: u32 = 0x2000;
pub const EP: u32 = 0x4000;
pub const NP: u32 = 0x8000;
pub const I: u32 = 0x000f_0000;
pub const MASK: u32 = 0x000f_f3ff;
pub(crate) const ARITH: u32 = Z | S | OV | CY;

pub(crate) const fn sign_zero(value: u32) -> u32 {
    if value == 0 { Z } else { (value >> 30) & S }
}
