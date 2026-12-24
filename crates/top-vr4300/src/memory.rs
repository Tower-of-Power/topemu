// SPDX-License-Identifier: MPL-2.0
//! Load and store addressing (`official` \[1] pp. 61 to 67 and the
//! pages of ch. 16, whose big-endian tables give the merges).
//!
//! The effective address is the base register plus the sign-extended 16-bit
//! offset, computed in 64 bits. The aligned forms raise an address error
//! when the address is not a multiple of their size. The left and right
//! forms never raise it: they merge part of the aligned word or doubleword
//! that contains the address with the register or with memory.
//!
//! The processor in this machine is big-endian, so byte 0 of a word is its
//! most significant byte. The merges below are written for that order only.
//!
//! `LWR` sign-extends the merged word even when it loads fewer than four
//! bytes (`official` \[1], page `LWR`, 64-bit mode). The manual says the upper
//! half is not affected in 32-bit mode; whether kernel mode with 32-bit
//! addressing differs is U-5106.

use crate::{Exception, Op, Registers, rs, signed_immediate};

/// The effective address of a load or store.
#[must_use]
pub fn effective_address(registers: &Registers, word: u32) -> u64 {
    registers
        .get(rs(word))
        .wrapping_add(signed_immediate(word) as u64)
}

/// Size in bytes of an aligned load or store, or `None` for any other
/// operation (the left and right forms included).
#[must_use]
pub const fn size(op: Op) -> Option<u64> {
    Some(match op {
        Op::Lb | Op::Lbu | Op::Sb => 1,
        Op::Lh | Op::Lhu | Op::Sh => 2,
        Op::Lw | Op::Lwu | Op::Sw | Op::Ll | Op::Sc | Op::Lwc1 | Op::Swc1 => 4,
        Op::Ld | Op::Sd | Op::Lld | Op::Scd | Op::Ldc1 | Op::Sdc1 => 8,
        _ => return None,
    })
}

/// Whether the operation writes memory.
#[must_use]
pub const fn is_store(op: Op) -> bool {
    matches!(
        op,
        Op::Sb
            | Op::Sh
            | Op::Sw
            | Op::Sd
            | Op::Sc
            | Op::Scd
            | Op::Swc1
            | Op::Sdc1
            | Op::Swl
            | Op::Swr
            | Op::Sdl
            | Op::Sdr
    )
}

/// Checks the alignment of an aligned load or store.
///
/// # Errors
///
/// `AddressLoad` or `AddressStore` when the address is not a multiple of
/// the size of the operation.
pub fn check_alignment(op: Op, address: u64) -> Result<(), Exception> {
    let Some(bytes) = size(op) else {
        return Ok(());
    };
    if address & (bytes - 1) == 0 {
        Ok(())
    } else if is_store(op) {
        Err(Exception::AddressStore)
    } else {
        Err(Exception::AddressLoad)
    }
}

/// Extends the value read by an aligned integer load to 64 bits. `raw`
/// holds the bytes read in its low bits.
#[must_use]
pub const fn extend(op: Op, raw: u64) -> u64 {
    match op {
        Op::Lb => raw as u8 as i8 as u64,
        Op::Lbu => raw & 0xff,
        Op::Lh => raw as u16 as i16 as u64,
        Op::Lhu => raw & 0xffff,
        Op::Lw | Op::Ll => raw as u32 as i32 as u64,
        Op::Lwu => raw & 0xffff_ffff,
        _ => raw,
    }
}

/// `LWL`: the bytes from the address to the end of its word go to the upper
/// part of the register. `memory` is the aligned word that contains the
/// address. Returns the new 64-bit register value.
#[must_use]
pub const fn load_word_left(address: u64, register: u64, memory: u32) -> u64 {
    let shift = 8 * (address as u32 & 3);
    let kept = register as u32 & ((1u32 << shift) - 1);
    (kept | (memory << shift)) as i32 as u64
}

/// `LWR`: the bytes from the start of the word to the address go to the
/// lower part of the register.
#[must_use]
pub const fn load_word_right(address: u64, register: u64, memory: u32) -> u64 {
    let shift = 8 * (3 - (address as u32 & 3));
    let kept = register as u32 & !(u32::MAX >> shift);
    (kept | (memory >> shift)) as i32 as u64
}

/// `LDL`: as `LWL` on the aligned doubleword.
#[must_use]
pub const fn load_double_left(address: u64, register: u64, memory: u64) -> u64 {
    let shift = 8 * (address as u32 & 7);
    let kept = register & ((1u64 << shift) - 1);
    kept | (memory << shift)
}

/// `LDR`: as `LWR` on the aligned doubleword.
#[must_use]
pub const fn load_double_right(address: u64, register: u64, memory: u64) -> u64 {
    let shift = 8 * (7 - (address as u32 & 7));
    let kept = register & !(u64::MAX >> shift);
    kept | (memory >> shift)
}

/// `SWL`: the upper bytes of the register go to the bytes from the address
/// to the end of its word. Returns the new aligned word.
#[must_use]
pub const fn store_word_left(address: u64, register: u64, memory: u32) -> u32 {
    let shift = 8 * (address as u32 & 3);
    let kept = memory & !(u32::MAX >> shift);
    kept | (register as u32 >> shift)
}

/// `SWR`: the lower bytes of the register go to the bytes from the start of
/// the word to the address.
#[must_use]
pub const fn store_word_right(address: u64, register: u64, memory: u32) -> u32 {
    let shift = 8 * (3 - (address as u32 & 3));
    let kept = memory & ((1u32 << shift) - 1);
    kept | ((register as u32) << shift)
}

/// `SDL`: as `SWL` on the aligned doubleword.
#[must_use]
pub const fn store_double_left(address: u64, register: u64, memory: u64) -> u64 {
    let shift = 8 * (address as u32 & 7);
    let kept = memory & !(u64::MAX >> shift);
    kept | (register >> shift)
}

/// `SDR`: as `SWR` on the aligned doubleword.
#[must_use]
pub const fn store_double_right(address: u64, register: u64, memory: u64) -> u64 {
    let shift = 8 * (7 - (address as u32 & 7));
    let kept = memory & ((1u64 << shift) - 1);
    kept | (register << shift)
}
