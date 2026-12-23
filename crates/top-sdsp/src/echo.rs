// SPDX-License-Identifier: MPL-2.0

use core::ops::Range;

use super::{Aram, ECHO_WRITE_DISABLE, Transfer, TransferKind, clip16, scale, wrap16};
use top_state::pod_struct;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Echo {
    page: u8,
    offset: u16,
    length: u16,
    pointer: u16,
    history: [[i16; 2]; 8],
    position: u8,
    fir_sum: [i32; 2],
    pub(super) filtered: [i16; 2],
    send: [i16; 2],
    write_enabled: bool,
}

pod_struct!(Echo {
    1 => page: u8, 2 => offset: u16, 3 => length: u16, 4 => pointer: u16,
    5 => history: [[i16; 2]; 8], 6 => position: u8, 7 => fir_sum: [i32; 2],
    8 => filtered: [i16; 2], 9 => send: [i16; 2], 10 => write_enabled: bool,
});

impl Echo {
    /// Echo unit at power-on and after a reset.
    pub(super) const COLD: Self = Self {
        // Reset clears the buffer offset and the history position (see
        // "Power-on and reset state" in the crate header).
        offset: 0,
        position: 0,
        // The references state no contents for the other latches, so they
        // start at zero like the register file (U-1556).
        page: 0,
        length: 0,
        pointer: 0,
        history: [[0; 2]; 8],
        fir_sum: [0; 2],
        filtered: [0; 2],
        send: [0; 2],
        // FLG starts at $E0, which disables echo writes.
        write_enabled: false,
    };

    pub(super) fn valid(&self) -> bool {
        self.position < 8
            && self.offset <= 30_720
            && self.length <= 30_720
            && self.fir_sum.iter().all(|sum| sum.unsigned_abs() <= 262_144)
    }

    pub(super) fn begin_sample(&mut self) {
        self.pointer = (u16::from(self.page) << 8).wrapping_add(self.offset);
        self.position = (self.position + 1) & 7;
        self.fir_sum = [0; 2];
    }

    pub(super) fn begin_read(&self, channel: usize, aram: &(impl Aram + ?Sized)) -> Transfer {
        let address = self.channel_address(channel);
        Transfer {
            kind: TransferKind::EchoRead,
            address: address.wrapping_add(1),
            data: [aram.read_byte(address), 0],
            index: u8::try_from(channel).unwrap_or_default(),
            ..Transfer::default()
        }
    }

    pub(super) fn finish_read(&mut self, channel: usize, word: [u8; 2]) {
        self.history[usize::from(self.position)][channel] = i16::from_le_bytes(word) >> 1;
    }

    pub(super) fn accumulate_taps(&mut self, registers: &[u8; 128], taps: Range<usize>) {
        for tap in taps {
            let products = self.tap(tap, registers);
            for (sum, product) in self.fir_sum.iter_mut().zip(products) {
                *sum += product;
            }
        }
    }

    pub(super) fn finish_filter(&mut self, registers: &[u8; 128]) {
        self.accumulate_taps(registers, 6..7);
        let last = self.tap(7, registers);
        for ((filtered, sum), last) in self.filtered.iter_mut().zip(self.fir_sum).zip(last) {
            *filtered = clip16(i32::from(wrap16(sum)) + i32::from(wrap16(last))) & !1;
        }
    }

    fn tap(&self, tap: usize, registers: &[u8; 128]) -> [i32; 2] {
        let gain = i32::from(i8::from_ne_bytes([registers[tap * 16 + 15]]));
        self.history[(usize::from(self.position) + tap + 1) & 7]
            .map(|sample| (i32::from(sample) * gain) >> 6)
    }

    pub(super) fn add_send(&mut self, channel: usize, amp: i32) {
        self.send[channel] = clip16(i32::from(self.send[channel]) + amp);
    }

    pub(super) fn add_feedback(&mut self, gain: u8) {
        for (send, input) in self.send.iter_mut().zip(self.filtered) {
            let feedback = wrap16(scale(input, gain));
            *send = clip16(i32::from(*send) + i32::from(feedback)) & !1;
        }
    }

    pub(super) fn latch_write_enable(&mut self, flags: u8) {
        self.write_enabled = flags & ECHO_WRITE_DISABLE == 0;
    }

    pub(super) fn advance(&mut self, delay: u8, page: u8) {
        self.page = page;
        if self.offset == 0 {
            self.length = u16::from(delay & 15) << 11;
        }
        self.offset += 4;
        if self.offset >= self.length {
            self.offset = 0;
        }
    }

    pub(super) fn begin_write(&self, channel: usize, aram: &mut (impl Aram + ?Sized)) -> Transfer {
        let address = self.channel_address(channel);
        let word = self.send[channel].to_le_bytes();
        if self.write_enabled {
            aram.write_byte(address, word[0]);
        }
        Transfer {
            kind: TransferKind::EchoWrite,
            address,
            data: word,
            enabled: self.write_enabled,
            index: u8::try_from(channel).unwrap_or_default(),
        }
    }

    pub(super) fn clear_send(&mut self, channel: usize) {
        self.send[channel] = 0;
    }

    fn channel_address(&self, channel: usize) -> u16 {
        self.pointer.wrapping_add(if channel == 0 { 0 } else { 2 })
    }
}

#[cfg(test)]
mod tests {
    use super::Echo;

    #[test]
    fn delay_changes_only_at_wrap_and_address_wraps_at_64_kib() {
        let mut echo = Echo::COLD;
        for _ in 0..512 {
            let delay = if echo.offset == 0 { 1 } else { 2 };
            echo.advance(delay, 0xff);
            assert_eq!(echo.length, 2048);
        }
        assert_eq!(echo.offset, 0);
        echo.advance(2, 0xff);
        assert_eq!(echo.length, 4096);
        echo.offset = 0x104;
        echo.begin_sample();
        assert_eq!(echo.pointer, 4);
    }

    #[test]
    fn fir_wraps_before_the_last_tap_and_clamps_after_it() {
        let mut echo = Echo {
            history: [[16_383, -16_384]; 8],
            ..Echo::COLD
        };
        let mut registers = [0; 128];
        for tap in 0..7 {
            registers[tap * 16 + 15] = 64;
        }
        registers[0x7f] = 127;
        echo.accumulate_taps(&registers, 0..1);
        echo.accumulate_taps(&registers, 1..3);
        echo.accumulate_taps(&registers, 3..6);
        echo.finish_filter(&registers);
        assert_eq!(echo.filtered, [16_118, -16_128]);

        echo.history = [[0; 2]; 8];
        echo.history[0] = [16_000, -16_000];
        echo.history[1] = [16_000, -16_000];
        echo.fir_sum = [0; 2];
        echo.accumulate_taps(&registers, 0..6);
        echo.finish_filter(&registers);
        assert_eq!(echo.filtered, [32_766, i16::MIN]);

        echo.filtered = [i16::MIN, i16::MAX];
        echo.add_feedback(0x80);
        assert_eq!(echo.send, [i16::MIN, i16::MIN]);
    }
}
