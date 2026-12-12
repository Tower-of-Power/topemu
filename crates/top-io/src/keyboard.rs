// SPDX-License-Identifier: MPL-2.0
use top_state::pod_struct;

use crate::{NEVER, deadline, nibble::Pins};

#[derive(Clone, Copy)]
struct Key {
    code: u8,
    down: bool,
}

pod_struct!(Key { 1 => code: u8, 2 => down: bool });

#[derive(Clone, Copy)]
struct Queue {
    items: [Key; 16],
    len: u8,
}

pod_struct!(Queue { 1 => items: [Key; 16], 2 => len: u8 => 0..17 });

impl Queue {
    const EMPTY: Key = Key {
        code: 0,
        down: false,
    };

    const fn power() -> Self {
        Self {
            items: [Self::EMPTY; 16],
            len: 0,
        }
    }

    fn push(&mut self, key: Key) -> bool {
        let Some(slot) = self.items.get_mut(usize::from(self.len)) else {
            return false;
        };
        *slot = key;
        self.len += 1;
        true
    }

    fn peek(self) -> Option<Key> {
        (self.len != 0).then_some(self.items[0])
    }

    fn pop(&mut self) {
        if self.len != 0 {
            self.items.copy_within(1.., 0);
            self.items[15] = Self::EMPTY;
            self.len -= 1;
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SaturnKeyboard {
    queue: Queue,
    held: u16,
    pub(crate) leds: u8,
    packet: Option<u16>,
}

pod_struct!(SaturnKeyboard {
    1 => queue: Queue, 2 => held: u16, 3 => leds: u8, 4 => packet: Option<u16>,
});

impl SaturnKeyboard {
    pub(crate) const fn power() -> Self {
        Self {
            queue: Queue::power(),
            held: 0,
            leds: 0,
            packet: None,
        }
    }

    pub(crate) fn key(&mut self, code: u8, down: bool) -> bool {
        // Wire order, least-significant bit first from nibble 3 through 6.
        const CODES: [u8; 13] = [
            0x89, 0x8a, 0x86, 0x8d, 0x22, 0x21, 0x1a, 0x76, 0x23, 0x1b, 0x1c, 0x15, 0x24,
        ];
        if let Some(idx) = CODES.iter().position(|&key| key == code) {
            let mask = 1 << idx;
            self.held = if down {
                self.held | mask
            } else {
                self.held & !mask
            };
        }
        // U-0172 interim: lock LEDs toggle on a new make, not typematic repeats.
        let lock = match code {
            0x58 => 4,
            0x77 => 2,
            0x7e => 1,
            _ => 0,
        };
        // Compatibility occupies bits 0..12. The three unused saved held
        // bits retain lock-key levels without changing the MDIO File schema.
        let lock_held = u16::from(lock) << 13;
        if down {
            if self.held & lock_held == 0 {
                self.leds ^= lock;
            }
            self.held |= lock_held;
        } else {
            self.held &= !lock_held;
        }
        self.queue.push(Key { code, down })
    }

    pub(crate) fn reset_locks(&mut self) {
        self.leds = 0;
        self.held &= 0x1fff;
    }

    pub(crate) fn capacity(&self) -> usize {
        16 - usize::from(self.queue.len)
    }

    pub(crate) fn select(&mut self) {
        self.packet = self
            .queue
            .peek()
            .map(|key| u16::from_le_bytes([key.code, if key.down { 14 } else { 7 }]));
    }

    /// U-0172 interim (the `BlastEm` lead): the head event is consumed at
    /// termination once both key-code nibbles (9 and 10) were acknowledged.
    pub(crate) fn finish(&mut self, phase: u8) {
        if phase >= 10 && self.packet.is_some() {
            self.queue.pop();
        }
        self.packet = None;
    }

    pub(crate) fn nibble(self, phase: u8) -> u8 {
        let [low, high] = (!self.held).to_le_bytes();
        let [code, status] = self.packet.unwrap_or(0x0600).to_le_bytes();
        match phase {
            0 | 12 => 1,
            1 => 3,
            2 => 4,
            3 => low & 15,
            4 => low >> 4,
            5 => high & 15,
            6 => (high & 0x10) >> 1,
            7 => self.leds & 7,
            8 => status,
            9 => code >> 4,
            10 => code & 15,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Ps2Keyboard {
    queue: Queue,
    byte: u8,
    bit: u8,
    clock_high: bool,
    between_frames: bool,
    pub(crate) next: u64,
}

pod_struct!(Ps2Keyboard {
    1 => queue: Queue, 2 => byte: u8, 3 => bit: u8 => 0..12,
    4 => clock_high: bool, 5 => between_frames: bool, 6 => next: u64,
});

impl Ps2Keyboard {
    pub(crate) fn capacity(&self) -> usize {
        16 - usize::from(self.queue.len)
    }
    pub(crate) const fn power() -> Self {
        Self {
            queue: Queue::power(),
            byte: 0,
            bit: 11,
            clock_high: true,
            between_frames: false,
            next: NEVER,
        }
    }

    /// Bytes are wire scan codes. Callers supply prefixes for extended keys.
    pub(crate) fn byte(&mut self, code: u8, at: u64, half: u32) -> bool {
        if !self.queue.push(Key { code, down: true }) {
            return false;
        }
        if self.bit == 11 {
            self.begin(at, half);
        }
        true
    }

    fn begin(&mut self, at: u64, half: u32) {
        if let Some(key) = self.queue.peek() {
            self.byte = key.code;
            self.between_frames = false;
            self.bit = 0;
            self.next = deadline(at, half);
        }
    }

    pub(crate) fn tick(&mut self, at: u64, half: u32, inhibited: bool) {
        if self.next != at {
            return;
        }
        if inhibited && self.clock_high {
            self.next = NEVER;
            return;
        }
        self.clock_high = !self.clock_high;
        self.next = deadline(at, half);
        if self.clock_high {
            self.bit = self.bit.saturating_add(1).min(11);
            if self.bit == 11 {
                self.queue.pop();
                self.next = NEVER;
                // Leave an idle half clock before the next frame's start.
                if self.queue.len != 0 {
                    self.between_frames = true;
                    self.next = deadline(at, half);
                }
            }
        } else if self.between_frames {
            self.clock_high = true;
            self.begin(at, half);
        }
    }

    pub(crate) fn resume(&mut self, at: u64, half: u32) {
        if (self.bit != 11 || self.between_frames) && self.next == NEVER {
            self.next = deadline(at, half);
        }
    }

    pub(crate) fn pins(self, shift: u8) -> Pins {
        let data = match self.bit {
            0 => false,
            1..=8 => self.byte & (1 << (self.bit - 1)) != 0,
            9 => self.byte.count_ones() % 2 == 0,
            _ => true,
        };
        // Open collector: drive only lows.
        let mask = (u8::from(!self.clock_high) | u8::from(!data) << 1) << shift;
        Pins::new(mask, 0)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;
    use top_state::{Pod, Put};

    #[test]
    fn full_fifo_keeps_compatibility_keys_current_through_forty_taps() {
        let mut keyboard = SaturnKeyboard::power();
        let codes = [
            0x89, 0x8a, 0x86, 0x8d, 0x22, 0x21, 0x1a, 0x76, 0x23, 0x1b, 0x1c, 0x15, 0x24,
        ];
        for i in 0..40 {
            let bit = i % codes.len();
            let accepted = keyboard.key(codes[bit], true);
            assert_eq!(accepted, i < 8);
            assert_eq!(keyboard.held, 1 << bit);
            let _ = keyboard.key(codes[bit], false);
            assert_eq!(keyboard.held, 0);
            assert_eq!(
                (3..=6)
                    .map(|phase| keyboard.nibble(phase))
                    .collect::<Vec<_>>(),
                [15, 15, 15, 8]
            );
        }
        assert_eq!(keyboard.capacity(), 0);
    }

    #[test]
    fn lock_make_state_is_saved_and_power_reset_clears_it_u0172_interim() {
        #[derive(Default)]
        struct Bytes(Vec<u8>);
        impl Put for Bytes {
            fn put(&mut self, data: &[u8]) {
                self.0.extend_from_slice(data);
            }
        }
        let mut keyboard = SaturnKeyboard::power();
        for code in [0x58, 0x77, 0x7e] {
            assert!(keyboard.key(code, true));
        }
        assert_eq!(keyboard.leds, 7);
        assert!(keyboard.key(0x58, true)); // a repeated make is not a new press
        assert_eq!(keyboard.leds, 7);
        let mut bytes = Bytes::default();
        keyboard.put(&mut bytes);
        let mut restored = SaturnKeyboard::power();
        restored.get(&mut bytes.0.as_slice()).unwrap();
        assert_eq!(restored.leds, 7);
        assert!(restored.key(0x58, true));
        assert_eq!(restored.leds, 7);
        assert!(restored.key(0x58, false));
        assert!(restored.key(0x58, true));
        assert_eq!(restored.leds, 3);
        keyboard.reset_locks();
        assert_eq!(keyboard.leds, 0);
        assert!(keyboard.key(0x58, true));
        assert_eq!(keyboard.leds, 4);
    }
}
