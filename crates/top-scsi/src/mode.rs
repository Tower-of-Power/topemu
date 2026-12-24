// SPDX-License-Identifier: MPL-2.0
//! Mode parameter lists of the six-byte commands.

use alloc::vec::Vec;

/// A block descriptor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Descriptor {
    pub density: u8,
    /// Number of blocks, 24 bits.
    pub blocks: u32,
    /// Block length, 24 bits.
    pub length: u32,
}

impl Descriptor {
    /// Reads the eight bytes of a descriptor.
    #[must_use]
    pub const fn from_bytes(bytes: &[u8; 8]) -> Self {
        Self {
            density: bytes[0],
            blocks: u32::from_be_bytes([0, bytes[1], bytes[2], bytes[3]]),
            length: u32::from_be_bytes([0, bytes[5], bytes[6], bytes[7]]),
        }
    }

    /// The eight bytes of the descriptor.
    #[must_use]
    pub const fn to_bytes(self) -> [u8; 8] {
        let [_, b0, b1, b2] = self.blocks.to_be_bytes();
        let [_, l0, l1, l2] = self.length.to_be_bytes();
        [self.density, b0, b1, b2, 0, l0, l1, l2]
    }
}

/// Splits a MODE SELECT list into its first block descriptor and its pages.
/// `None` when the descriptor length does not fit.
#[must_use]
pub fn split(list: &[u8]) -> Option<(Option<Descriptor>, &[u8])> {
    let length = usize::from(*list.get(3)?);
    if length % 8 != 0 {
        return None;
    }
    let descriptors = list.get(4..4 + length)?;
    let first = descriptors.first_chunk().map(Descriptor::from_bytes);
    Some((first, &list[4 + length..]))
}

/// Splits the first page off `pages`: its code byte, its parameters and the
/// remaining pages. `None` when the page is cut short.
#[must_use]
pub fn page(pages: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&[code, length], rest) = pages.split_first_chunk()?;
    let length = usize::from(length);
    Some((code, rest.get(..length)?, &rest[length..]))
}

/// The start of a MODE SENSE reply; [`push_page`] and [`finish`] complete it.
#[must_use]
pub fn reply(descriptor: Option<Descriptor>) -> Vec<u8> {
    let mut bytes = Vec::from([0, 0, 0, 0]);
    if let Some(descriptor) = descriptor {
        bytes[3] = 8;
        bytes.extend_from_slice(&descriptor.to_bytes());
    }
    bytes
}

/// Appends a page of at most 255 parameter bytes.
pub fn push_page(reply: &mut Vec<u8>, code: u8, parameters: &[u8]) {
    reply.extend_from_slice(&[code, u8::try_from(parameters.len()).unwrap_or_default()]);
    reply.extend_from_slice(parameters);
}

/// Cuts the reply to the allocation length and sets its length byte, which
/// counts the bytes that are sent after it.
pub fn finish(reply: &mut Vec<u8>, allocation: usize) {
    reply.truncate(allocation);
    let length = u8::try_from(reply.len().saturating_sub(1)).unwrap_or_default();
    if let Some(first) = reply.first_mut() {
        *first = length;
    }
}
