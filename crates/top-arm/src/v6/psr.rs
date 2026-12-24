// SPDX-License-Identifier: MPL-2.0
//! Status-register fields added after `ARMv4T` (manual part A, chapter A2).
//!
//! | Bits  | Name | Since     | Meaning                                              |
//! |-------|------|-----------|------------------------------------------------------|
//! | 27    | Q    | `ARMv5TE` | sticky saturation flag                               |
//! | 24    | J    | `ARMv5TEJ`| Jazelle state (never entered by this machine)        |
//! | 19:16 | GE   | `ARMv6`   | greater-or-equal flags of the parallel instructions  |
//! | 9     | E    | `ARMv6`   | data endianness (set by `SETEND`)                    |
//! | 8     | A    | `ARMv6`   | imprecise abort mask                                 |
//!
//! `top-arm` keeps the whole CPSR in one `u32`, so these are masks over that word.

/// Sticky saturation flag.
pub const Q: u32 = 1 << 27;
/// Jazelle state bit.
pub const J: u32 = 1 << 24;
/// Position of GE\[0\].
pub const GE_SHIFT: u32 = 16;
/// The four GE flags.
pub const GE_MASK: u32 = 0xF << GE_SHIFT;
/// Data endianness.
pub const E: u32 = 1 << 9;
/// Imprecise abort mask.
pub const A: u32 = 1 << 8;

/// Bits of the CPSR an unprivileged `MSR` may write on `ARMv6`: the condition flags, Q, GE
/// and E. Everything else needs a privileged mode.
pub const USER_WRITE_MASK: u32 = 0xF800_0000 | GE_MASK | E;

/// Bits of the CPSR a privileged `MSR` may write on `ARMv6`: those above, A, I, F and the
/// mode. T and J change only with a branch.
pub const PRIVILEGED_WRITE_MASK: u32 = USER_WRITE_MASK | 0x1DF;

/// Bits of an SPSR that `MSR` may write on `ARMv6`: those above, T and J.
pub const SAVED_WRITE_MASK: u32 = PRIVILEGED_WRITE_MASK | J | (1 << 5);

/// The GE field of a status word, in bits 3:0.
#[must_use]
pub const fn ge(cpsr: u32) -> u8 {
    ((cpsr & GE_MASK) >> GE_SHIFT) as u8
}

/// A status word with its GE field replaced by the low four bits of `ge`.
#[must_use]
pub const fn with_ge(cpsr: u32, ge: u8) -> u32 {
    (cpsr & !GE_MASK) | (((ge & 0xF) as u32) << GE_SHIFT)
}
