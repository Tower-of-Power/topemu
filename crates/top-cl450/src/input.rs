// SPDX-License-Identifier: MPL-2.0
//! Coded input port. See crate note 4.

use top_mpeg1::Video;

/// Bytes of the chip's DRAM reserved for coded data \[2] claim 11.
pub const CODED_CAPACITY: usize = 47_104;
const _: () = assert!(CODED_CAPACITY <= top_mpeg1::CODED_BYTES);

const WORDS: usize = 16;

/// CPU and DMA writes feed the same FIFO. The byte order is fixed for
/// this transfer. The bridge supplies the two bytes in unswapped order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodedInput {
    fifo: [[u8; 2]; WORDS],
    head: usize,
    used: usize,
    swap: bool,
}

impl CodedInput {
    /// Start an empty FIFO with the programmed `CMEM_control` byte order.
    #[must_use]
    pub const fn new(control: u16) -> Self {
        Self {
            fifo: [[0; 2]; WORDS],
            head: 0,
            used: 0,
            swap: control & 0x20 != 0,
        }
    }

    /// Available FIFO words, independent of space in DRAM.
    #[must_use]
    pub const fn space(&self) -> usize {
        WORDS - self.used
    }

    /// Request level given the DMA enable signal from `CMEM_dmactrl`.
    #[must_use]
    pub const fn dma_request(&self, enabled: bool) -> bool {
        enabled && self.space() != 0
    }

    /// Write one word. A full FIFO accepts neither byte.
    #[must_use]
    pub fn push(&mut self, mut word: [u8; 2]) -> bool {
        if self.space() == 0 {
            return false;
        }
        if self.swap {
            word.reverse();
        }
        self.fifo[(self.head + self.used) % WORDS] = word;
        self.used += 1;
        true
    }

    /// Transfer one word at a guest transfer event. Returns false if the
    /// FIFO is empty or the coded buffer lacks room for the entire word.
    /// Decoding has its own schedule and never runs as a side effect here.
    #[must_use]
    pub fn transfer(&mut self, video: &mut Video) -> bool {
        if self.used == 0 || video.buffered() > CODED_CAPACITY - 2 {
            return false;
        }
        let count = video.push(&self.fifo[self.head]);
        debug_assert_eq!(count, 2);
        self.fifo[self.head] = [0; 2];
        self.head = (self.head + 1) % WORDS;
        self.used -= 1;
        true
    }
}
