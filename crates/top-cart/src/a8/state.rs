// SPDX-License-Identifier: MPL-2.0
//! Tier 2 cartridge state. The mounted scheme, payload hash, and physical
//! options are supplied by launch identity. The v1 header frames a
//! scheme-selected body; the body includes writable pages and flash state.
//! R-Time 8 uses its own fixed layout and leaves its child to a separate path.

//! ## Cartridge record, version 1
//!
//! `A8C2` and the big-endian u16 version precede the File-encoded header.
//! Its digest identifies the original payload, and its body hash covers
//! all following bytes. Scalar values use the big-endian Pod encoding.
//!
//! | Scheme | Body before optional flash continuation |
//! |---|---|
//! | `MaxFlash`, SIC! | Optional u8 bank or u8 latch, respectively. |
//! | `MegaMax`, Ultracart, Turbosoft | u8 latch, u8 counter or optional u8 bank, respectively. |
//! | AST | H enable bool, page u8. |
//! | Corina | u8 latch, SRAM pages, EEPROM pages. |
//! | RAM-Cart | u8 control, u8 module, battery RAM pages. |
//! | The!Cart | A0–A8 bytes, lock bool, SIC! latch u8, OSS page u8, SRAM pages, Microwire continuation and 128 EEPROM bytes. |
//!
//! Each page set is a u32 count followed by ascending (u32 page index,
//! 256 raw bytes) entries. Flash continuation follows the body for flash
//! boards. Each die stores phase u8, ID and toggle bools, optional u64
//! deadline, then u32 count and ascending u32 pending sector offsets.
//! The record ends with the independent A8FD working-delta encoding.
//!
//! ## Flash delta, version 1
//!
//! A8FD uses little-endian integers. After the magic and u16 version are
//! the SHA-256 digest (32 bytes), scheme u32, revision u64 and sector count
//! u32. Each entry is offset u32, size u32, XXH64 u64 and the sector bytes.
//! Entries follow physical offsets in ascending order.

use alloc::vec::Vec;

use top_state::{Get, Pod, Put, StateError};

#[derive(Clone, Copy, Debug, Default, Pod)]
pub(super) struct CartStateHeader {
    #[id(1)]
    pub(super) scheme: u8,
    #[id(2)]
    pub(super) digest: [u8; 32],
    #[id(3)]
    pub(super) body_hash: u64,
}

#[derive(Default)]
pub(super) struct StateBytes(pub(super) Vec<u8>);

impl Put for StateBytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

pub(super) fn get<T: Pod + Default>(input: &mut &[u8]) -> Result<T, StateError> {
    let mut value = T::default();
    value.get(input)?;
    Ok(value)
}

pub(super) fn take<'a>(input: &mut &'a [u8], len: usize) -> Result<&'a [u8], StateError> {
    let (bytes, rest) = input.split_at_checked(len).ok_or(StateError::Truncated)?;
    *input = rest;
    Ok(bytes)
}

pub(super) fn put_len(value: usize, out: &mut StateBytes) {
    u32::try_from(value).unwrap_or(u32::MAX).put(out);
}

pub(super) fn get_len(input: &mut &[u8]) -> Result<usize, StateError> {
    usize::try_from(get::<u32>(input)?).map_err(|_| StateError::InvalidScalar)
}

pub(super) fn envelope(input: &mut &[u8], tag: [u8; 4], version: u16) -> Result<(), StateError> {
    if input.get()? == tag && get::<u16>(input)? == version {
        Ok(())
    } else {
        Err(StateError::Layout)
    }
}
