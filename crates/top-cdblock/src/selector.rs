// SPDX-License-Identifier: MPL-2.0
//! Selector reset and the ESEL deadline (crate header, quirks 5, 14 and 15).

use crate::{CdBlock, DISCONNECTED, Filter, PARTITIONS, hirq};

const BUFFER: u8 = 1 << 2;
const OUTPUTS: u8 = 1 << 3;
const CONDITIONS: u8 = 1 << 4;
const INPUTS: u8 = 1 << 5;
const PASS: u8 = 1 << 6;
const FAIL: u8 = 1 << 7;

/// State between the standard answer and the selector completion interrupt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Reset {
    groups: u8,
    pub(super) remaining: u32,
}

top_state::pod_struct!(Reset {
    1 => groups: u8,
    2 => remaining: u32,
});

impl Reset {
    pub(super) const IDLE: Self = Self {
        groups: 0,
        remaining: 0,
    };

    const fn new(groups: u8) -> Self {
        let remaining = if groups == 0 {
            150
        } else if groups & (BUFFER | OUTPUTS | INPUTS | FAIL) != 0 {
            400
        } else {
            300
        };
        Self { groups, remaining }
    }

    pub(super) fn valid(self) -> bool {
        self == Self::IDLE || (1..=Self::new(self.groups).remaining).contains(&self.remaining)
    }
}

impl CdBlock {
    pub(super) fn set_sector_lengths(&mut self, words: [u16; 4]) {
        let codes = [words[0].to_be_bytes()[1], words[1].to_be_bytes()[0]];
        let mut lengths = self.state.sector_lengths;
        for (length, code) in lengths.iter_mut().zip(codes) {
            match code {
                0..=3 => *length = code,
                0xFF => (),
                _ => {
                    self.reject();
                    return;
                }
            }
        }
        self.state.sector_lengths = lengths;
        self.answer_status();
        self.raise(hirq::ESEL);
    }

    pub(super) fn reset_selector(&mut self, words: [u16; 4]) {
        let groups = words[0].to_be_bytes()[1];
        if groups == 0 {
            let partition = words[2].to_be_bytes()[0];
            if usize::from(partition) >= PARTITIONS {
                self.reject();
                return;
            }
            self.release_blocks(Some(partition));
        }
        self.answer_status();
        self.state.selector_reset = Reset::new(groups);
    }

    fn release_blocks(&mut self, partition: Option<u8>) {
        for (owner, fad) in self
            .state
            .block_partition
            .iter_mut()
            .zip(&mut self.state.block_fad)
        {
            if partition.is_none_or(|number| number == *owner) {
                *owner = DISCONNECTED;
                *fad = 0;
            }
        }
    }

    pub(super) fn advance_selector_reset(&mut self, step: u32) {
        self.state.selector_reset.remaining -= step;
        if self.state.selector_reset.remaining != 0 {
            return;
        }
        let groups = self.state.selector_reset.groups;
        self.state.selector_reset = Reset::IDLE;
        if groups & BUFFER != 0 {
            self.release_blocks(None);
        }
        if groups & INPUTS != 0 {
            self.state.device_connection = DISCONNECTED;
        }
        for (number, filter) in (0..).zip(&mut self.state.filters) {
            if groups & CONDITIONS != 0 {
                *filter = Filter {
                    true_connection: filter.true_connection,
                    false_connection: filter.false_connection,
                    ..Filter::reset(number)
                };
            }
            if groups & PASS != 0 {
                filter.true_connection = number;
            }
            if groups & (INPUTS | FAIL) != 0 {
                filter.false_connection = DISCONNECTED;
            }
        }
        self.raise(hirq::ESEL);
    }
}
