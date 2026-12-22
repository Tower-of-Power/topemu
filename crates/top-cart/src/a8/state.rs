// SPDX-License-Identifier: MPL-2.0
//! Tier 2 cartridge state. The mounted scheme, payload hash, and physical
//! options are supplied by launch identity. The v1 header frames a
//! scheme-selected body; the body includes writable pages and flash state.
//! R-Time 8 uses its own fixed layout and leaves its child to a separate path.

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
