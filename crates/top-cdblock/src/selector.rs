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

    pub(super) fn release_blocks(&mut self, partition: Option<u8>) {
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

impl CdBlock {
    pub(super) fn configure_filter(&mut self, cmd: crate::Command, words: [u16; 4]) {
        let [number, high] = words[2].to_be_bytes();
        let Some(filter) = self.state.filters.get_mut(usize::from(number)) else {
            return self.reject();
        };
        let low = words[0].to_be_bytes()[1];
        if cmd == crate::Command::SetFilterRange {
            filter.fad_start = u32::from(low) << 16 | u32::from(words[1]);
            filter.fad_range = u32::from(high) << 16 | u32::from(words[3]);
        } else if low & 0x80 != 0 {
            *filter = Filter {
                true_connection: filter.true_connection,
                false_connection: filter.false_connection,
                ..Filter::reset(number)
            };
        } else {
            filter.mode = low;
        }
        self.answer_status();
        self.state.drive.schedule(hirq::ESEL, 96);
    }
}

impl Filter {
    fn accepts(&self, fad: u32, raw: &[u8; crate::SECTOR_BYTES]) -> bool {
        if self.mode & 0x40 != 0 && (fad < self.fad_start || fad - self.fad_start >= self.fad_range)
        {
            return false;
        }
        let [file, channel, submode, coding] = if raw[15] == 2 {
            top_disc::mode2::subheaders(raw)[0].to_bytes()
        } else {
            [0; 4]
        };
        let matches = (self.mode & 1 == 0 || self.file == file)
            && (self.mode & 2 == 0 || self.channel == channel)
            && (self.mode & 4 == 0 || self.submode_value == submode & self.submode_mask)
            && (self.mode & 8 == 0 || self.coding_value == coding & self.coding_mask);
        matches != (self.mode & 0x10 != 0 && self.mode & 15 != 0)
    }
}

impl crate::CdBlockState {
    pub(super) fn route_sector(&mut self, raw: &[u8; crate::SECTOR_BYTES]) {
        let mut input = self.device_connection;
        for _ in 0..crate::FILTERS {
            let Some(filter) = self.filters.get(usize::from(input)) else {
                return;
            };
            if !filter.accepts(self.fad, raw) {
                input = filter.false_connection;
                continue;
            }
            if filter.true_connection == DISCONNECTED {
                return;
            }
            // Stable compaction keeps new arrivals behind older sectors
            // even after arbitrary deletions in other partitions.
            let mut next = 0;
            for i in 0..crate::BLOCKS {
                if self.block_partition[i] != DISCONNECTED {
                    self.block_partition.swap(next, i);
                    self.block_fad.swap(next, i);
                    next += 1;
                }
            }
            self.block_partition[next] = filter.true_connection;
            self.block_fad[next] = self.fad;
            if self.free_blocks() == 0 {
                self.hirq |= hirq::BFUL;
            }
            return;
        }
    }
}
