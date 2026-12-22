// SPDX-License-Identifier: MPL-2.0
//! KING R50–R5E KRAM transport to `SoundBox` (KING note 6 and `SoundBox` note 3).
//! The decoder requests a word at nibble zero and owns subsequent nibble
//! consumption. KING owns the word cursor and inclusive end/half logic.

use top_state::pod_struct;

use crate::{King, KramAddress, KramClient, KramOperation};

/// The two `SoundBox` word requesters, in nibble-tick service order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SoundChannel {
    Zero,
    One,
}

#[derive(Clone, Copy)]
pub(crate) struct Sound {
    cursors: [u32; 2],
    request: u8,
}

impl Sound {
    pub(crate) const IDLE: Self = Self {
        cursors: [0; 2],
        request: 0,
    };

    pub(crate) const fn requested(self) -> bool {
        self.request != 0
    }

    pub(crate) fn start_enabled(&mut self, regs: &[u32], old: u32) {
        for index in 0..2 {
            if regs[0x50] & !old & (1 << index) != 0 {
                self.cursors[index] = regs[0x58 + index * 4] << 8;
            }
        }
    }

    pub(crate) const fn valid(self) -> bool {
        self.cursors[0] <= 0x3_ffff && self.cursors[1] <= 0x3_ffff
    }
}

pod_struct!(Sound {
    1 => cursors: [u32; 2],
    2 => request: u8 => 0..3,
});

impl King {
    /// Requests a word at nibble zero. Service channel zero first on a shared
    /// tick. A false result means disabled or the `SoundBox` KRAM slot is busy.
    #[must_use]
    pub fn request_sound_word(&mut self, channel: SoundChannel) -> bool {
        let index = channel as usize;
        if self.state.regs[0x50] & (1 << index) == 0 || self.state.sound.request != 0 {
            return false;
        }
        let address = KramAddress::from_pointer(
            self.kram_page(KramClient::SoundBox),
            self.state.sound.cursors[index],
        );
        if !self.request_kram(KramClient::SoundBox, address, KramOperation::Read) {
            return false;
        }
        self.state.sound.request = 1 << index;
        true
    }

    /// Fetches a console nibble-tick word before any timed SCSI or CPU writes.
    pub fn board_sound_word(&mut self, channel: SoundChannel) -> Option<(u16, u8)> {
        if self.request_sound_word(channel) {
            self.grant_line_reader(KramClient::SoundBox);
        }
        self.retire_sound_word(channel)
    }

    /// Takes the granted word and retires its cursor and flags. Pass the word
    /// to the decoder even if this fetch clears its channel enable.
    pub fn take_sound_word(&mut self, channel: SoundChannel) -> Option<u16> {
        self.retire_sound_word(channel).map(|(word, _)| word)
    }

    fn retire_sound_word(&mut self, channel: SoundChannel) -> Option<(u16, u8)> {
        let index = channel as usize;
        let enable = 1 << index;
        if self.state.sound.request != enable {
            return None;
        }
        let word = self.take_kram_result(KramClient::SoundBox)?;
        self.state.sound.request = 0;
        let start = 0x58 + index * 4;
        let cursor = self.state.sound.cursors[index];
        let next = (cursor & 0x2_0000) | ((cursor + 1) & 0x1_ffff);
        self.state.sound.cursors[index] = next;
        let flags = if cursor == self.state.regs[start + 1] {
            if self.state.regs[0x51 + index] & 1 != 0 {
                self.state.sound.cursors[index] = self.state.regs[start] << 8;
            } else {
                self.state.regs[0x50] &= !u32::from(enable);
            }
            1 << (index * 2)
        } else if next == self.state.regs[start + 2] << 6 {
            2 << (index * 2)
        } else {
            0
        };
        self.signal_sound(flags);
        Some((word, flags >> (index * 2)))
    }

    pub(crate) fn sound_control_written(&mut self, old: u32) {
        let new = self.state.regs[0x50];
        if u32::from(self.state.sound.request) & new == 0 && self.state.sound.request != 0 {
            self.cancel_kram(KramClient::SoundBox);
            self.state.sound.request = 0;
        }
        self.state.sound.start_enabled(&self.state.regs, old);
    }
}
