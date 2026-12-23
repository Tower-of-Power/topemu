// SPDX-License-Identifier: MPL-2.0
//! Most-significant-bit-first reader over one coded unit \[1] §2.2.

/// Reads past the end return zeros, and [`Bits::overrun`] reports them.
pub(crate) struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    pub(crate) const fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    /// The next `count` bits (1 to 32), right-aligned, without consuming them.
    pub(crate) fn peek(&self, count: u32) -> u32 {
        let byte = self.at / 8;
        let window = if let Some(chunk) = self.data[byte.min(self.data.len())..].first_chunk() {
            u64::from_be_bytes(*chunk)
        } else {
            (byte..byte + 8).fold(0, |window, i| {
                (window << 8) | u64::from(self.data.get(i).copied().unwrap_or(0))
            })
        };
        let top = (window << (self.at % 8)) >> 32;
        u32::try_from(top).unwrap_or(u32::MAX) >> (32 - count)
    }

    pub(crate) fn index(&self, count: u32) -> usize {
        usize::try_from(self.peek(count)).unwrap_or(0)
    }

    pub(crate) const fn skip(&mut self, count: usize) {
        self.at += count;
    }

    /// Consumes and returns `count` bits (1 to 32).
    pub(crate) fn take(&mut self, count: u8) -> u32 {
        let value = self.peek(u32::from(count));
        self.skip(usize::from(count));
        value
    }

    pub(crate) fn flag(&mut self) -> bool {
        self.take(1) != 0
    }

    pub(crate) const fn overrun(&self) -> bool {
        self.at > self.data.len() * 8
    }

    /// Bytes touched so far, a partly consumed byte included.
    pub(crate) const fn bytes_read(&self) -> usize {
        self.at.div_ceil(8)
    }
}
