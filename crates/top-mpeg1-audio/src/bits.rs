// SPDX-License-Identifier: MPL-2.0
//! Most-significant-bit-first reader over the body of one frame, with the
//! check code of the bits read so far.

/// Reads past the end return zeros, and [`Bits::overrun`] reports them.
pub(crate) struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    pub(crate) const fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    /// Consumes `count` bits, at most 25.
    pub(crate) fn take(&mut self, count: u32) -> u32 {
        let bits = self.peek(count);
        self.at += count as usize;
        bits
    }

    /// The next `count` bits, at most 25, which stay unread.
    pub(crate) fn peek(&self, count: u32) -> u32 {
        let byte = |i: usize| u64::from(self.data.get(self.at / 8 + i).copied().unwrap_or(0));
        let window = (byte(0) << 24) | (byte(1) << 16) | (byte(2) << 8) | byte(3);
        let used = u32::from(self.at.to_le_bytes()[0] % 8);
        let bits = (window >> (32 - used - count)) & ((1 << count) - 1);
        u32::try_from(bits).unwrap_or(0)
    }

    /// Bits consumed so far.
    pub(crate) const fn position(&self) -> usize {
        self.at
    }

    /// Goes on reading at another position.
    pub(crate) const fn seek(&mut self, position: usize) {
        self.at = position;
    }

    pub(crate) const fn overrun(&self) -> bool {
        self.at > self.data.len() * 8
    }

    /// CRC-16 over `first` and then over all bits consumed so far.
    pub(crate) fn check_code(&self, first: [u8; 2]) -> u16 {
        let whole = self.at / 8;
        let bytes = first.iter().chain(self.data.iter().take(whole));
        let mut code = bytes.fold(0xffff, |code, &byte| shift(code, byte, 8));
        if let Some(&last) = self.data.get(whole) {
            code = shift(code, last, self.at % 8);
        }
        code
    }
}

/// Shifts the first `count` bits of `byte` into the code.
fn shift(code: u16, byte: u8, count: usize) -> u16 {
    (0..count).fold(code, |code, i| {
        let feedback = (code >> 15 != 0) != ((byte >> (7 - i)) & 1 != 0);
        (code << 1) ^ if feedback { 0x8005 } else { 0 }
    })
}
