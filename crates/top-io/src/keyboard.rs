// SPDX-License-Identifier: MPL-2.0
//! Mega Drive keyboards — Saturn keyboard through a passive adapter, homebrew PS/2, Mega Anser Ten Key Pad.
//!
//! # Used in
//!
//! Mega Drive / Genesis controller ports; scan-code tables for host input live in `top-host-api`'s keyboard module.
//!
//! # Overview
//!
//! The Saturn-adapter protocol is a TH/TR/TL nibble handshake; homebrew PS/2 and Ten Key Pad attachments are
//! distinct wirings on the same pins.
//!
//! # Register / port map
//!
//!
//!```text
//! Nibble | D3–D0
//! 1 | `3`, Saturn peripheral class
//! 2 | `4`, four payload bytes
//! 3 | Right, Left, Down, Up
//! 4 | Start, A, C, B
//! 5 | R, X, Y, Z
//! 6 | L, keyboard type bits 2–0 (zeros in the documented sample)
//! 7 | 0, Caps Lock, Num Lock, Scroll Lock (LED on = 1)
//! 8 | Make, 1, 1, Break
//! 9 | Key code bits 7–4
//! 10 | Key code bits 3–0
//! 11 | `0`
//! 12 | `1`
//!```
//!
//! # Behaviour and quirks
//!
//! 1. **Saturn keyboard through a passive adapter.**
//!
//! Wire the equivalent Saturn signals to the MD port. Start and end use the same three-wire handshake. Idle and first selected identification nibble are both `1`. After selecting, take 12 nibbles by toggling TR first low, then high, and waiting for TL on each. Finish with `$60`. \[1\] tables 3.13, 3.20 and 3.38 (`official`); \[2\] verifies the MD-side polling format (`single-source` for the adapter).
//!
//!
//!```text
//! Nibble | D3–D0
//! 1 | `3`, Saturn peripheral class
//! 2 | `4`, four payload bytes
//! 3 | Right, Left, Down, Up
//! 4 | Start, A, C, B
//! 5 | R, X, Y, Z
//! 6 | L, keyboard type bits 2–0 (zeros in the documented sample)
//! 7 | 0, Caps Lock, Num Lock, Scroll Lock (LED on = 1)
//! 8 | Make, 1, 1, Break
//! 9 | Key code bits 7–4
//! 10 | Key code bits 3–0
//! 11 | `0`
//! 12 | `1`
//!```
//!
//! Make and Break report a key-down and key-up event, respectively. With both clear the key byte is invalid. The compatibility buttons are active low and follow current held keys. Sega maps Right/Left/Down/Up to the matching cursor keys, Start to Esc, and A/C/B/R/X/Y/Z/L to Z/C/X/Q/A/S/D/E respectively. Use one key event per completed packet. Physical retention on partial reads, queue depth/repeat rules, lock reset and acknowledgment latency are [U-0172]. `BlastEm` queues make/break events, advances a nibble on each TR toggle while selected and drops the head event at TH-high termination once the code has been read. It leaves compatibility and LED fields constant. \[1\] table 3.13 and accompanying key table (`official`), \[2\] and \[9\] 217–238, 1354–1371, 1649–1718 (`single-source` for the model and extension nibbles).
//!
//!
//! 2. **Other keyboard connections.**
//!
//! - **`TeraDrive`.** Sega's branded PC keyboard belongs on the PC-side keyboard interface. The documented `TeraDrive` PC↔MD bridge provides separate 68000 bus access and control registers. No bridge register or controller-wire protocol for that branded keyboard was identified. Keep this as a machine-specific PC peripheral in a `TeraDrive` implementation. \[3\] (`official` for the peripheral offering), \[4\] and \[5\] (`single-source` for bridge/architecture); [U-0172] tracks other alleged Sega-branded MD keyboards without a protocol.
//! - **Homebrew PS/2.** SMDT documents passive adapters connecting keyboard CLK/DATA to MD D0/D1 or D2/D3. These are open-collector parallel I/O signals used bit by bit, with PS/2 framing, and are independent of TxData/RxData. A PS/2 receiver samples device-to-host data on clock falling edges. Idle releases both lines. An ordinary device frame is start 0, eight LSB-first bits, odd parity and stop 1, with a keyboard-generated 10–16.7 kHz clock. Implement this as a distinct attachment identified by its wiring. The same software also accepts the Saturn adapter above. \[6\] Devices and Pin configuration, \[7\] (`single-source` for wiring and framing references). Exact homebrew adapter variants and command/response testing are [U-0172].
//! - **Direct PS/2 host input.** Use US scan set 2 for device-to-host make and break traffic. Ordinary releases prefix the make byte with F0, extended releases use E0 F0, and Print Screen and Pause have dedicated sequences. Follow the key-position table for those sequences. [Set 2 key table](https://www.sra.uni-hannover.de/Lehre/WS21/L_BST/doc/ps2keyboardset2.html) (single-source). Host commands and other scan sets are outside the current adapter model.
//! - **Mega Anser Ten Key Pad.** This Sega MD-port keypad uses TH low and reads ten byte pairs, low nibble with TR high and high nibble with TR low. End with TH/TR high. The documented sample uses three NOPs between request and read (12 CPU clocks, 252 MD ticks), with no TL polling. Its byte/bit map, numbering the first byte 1, is 1:\[7 Delete, 6 Cancel\], 3:\[7 Previous, 5 Kanji conversion\], 4:\[7 Execute, 6 Kana/Kanji, 4 Disconnect\], 5:\[7–0 digits 7–0\], 6:\[7 #, 1 digit 9, 0 digit 8\], 7:\[3 Next, 0 *\], 8:\[2 Up, 1 Right\], 10:\[7 Down, 0 Left\]. Keys are active high and unlisted bits zero. Two Japanese command labels are unverified. \[8\] (`single-source`).
//! - **XBAND** is a separate keyboard protocol. `BlastEm` has an implementation with command/direction changes and buffered scan codes, and the header probe does not uniquely identify it. Keep XBAND as a note for future characterization. \[9\] 1372–1432, 1719–1784, \[10\] (`single-source`).
//!
//!
//! # Known unknowns
//!
//! - [U-0172] — keyboard TL latency, partial-packet/queue/repeat semantics, layout/type variants, and the identity and pin protocol of any distinct Sega-branded MD-port keyboard.
//!
//! # References
//!
//! 1. Sega, [SMPC User's Manual ST-169-R1-072694](https://antime.kapsi.fi/sega/files/ST-169-R1-072694.pdf), chapter 3, especially pp. 78–79, 83–84, 89–100. Direct SH-2 mode observes peripheral wire levels.
//!
//! 2. Plutiedev [Sega multitap](https://plutiedev.com/sega-multitap), [EA multitap](https://plutiedev.com/ea-multitap), [peripheral ID](https://plutiedev.com/peripheral-id), [Saturn keyboard](https://plutiedev.com/saturn-keyboard) and [hardware issues](https://plutiedev.com/hardware-issues).
//!
//! 3. Sega [TeraDrive flyer](https://segaretro.org/images/3/35/Teradrive_MD_JP_Flyer.pdf), Mask of Destiny [TeraDrive Hardware Info](https://plutiedev.com/mirror/teradrive-hardware-info), [MAME TeraDrive driver board notes](https://github.com/mamedev/mame/blob/master/src/mame/pc/teradrive.cpp).
//!
//! 4. Sega [TeraDrive flyer](https://segaretro.org/images/3/35/Teradrive_MD_JP_Flyer.pdf), Mask of Destiny [TeraDrive Hardware Info](https://plutiedev.com/mirror/teradrive-hardware-info), [MAME TeraDrive driver board notes](https://github.com/mamedev/mame/blob/master/src/mame/pc/teradrive.cpp).
//!
//! 5. Sega [TeraDrive flyer](https://segaretro.org/images/3/35/Teradrive_MD_JP_Flyer.pdf), Mask of Destiny [TeraDrive Hardware Info](https://plutiedev.com/mirror/teradrive-hardware-info), [MAME TeraDrive driver board notes](https://github.com/mamedev/mame/blob/master/src/mame/pc/teradrive.cpp).
//!
//! 6. [IBM PS/2 Model 25 Technical Reference](https://bitsavers.org/pdf/ibm/pc/ps2/PS2_Model_25_Technical_Reference_Jun87.pdf), Keyboard/Auxiliary Device Interface, plus the [Chapweske timing note](https://www-ug.eecg.toronto.edu/msl/nios_devices/datasheets/PS2%20Protocol.htm).
//!
//! 7. [IBM PS/2 Model 25 Technical Reference](https://bitsavers.org/pdf/ibm/pc/ps2/PS2_Model_25_Technical_Reference_Jun87.pdf), Keyboard/Auxiliary Device Interface, plus the [Chapweske timing note](https://www-ug.eecg.toronto.edu/msl/nios_devices/datasheets/PS2%20Protocol.htm).
//!
//! 8. [Plutiedev Ten Key Pad](https://plutiedev.com/ten-key-pad).
//!
//! 9. `blastem@1935a96634f89ff43ee43bcdbeb1d7257c70afdb:io.c`.
//!
//! 10. Plutiedev [Sega multitap](https://plutiedev.com/sega-multitap), [EA multitap](https://plutiedev.com/ea-multitap), [peripheral ID](https://plutiedev.com/peripheral-id), [Saturn keyboard](https://plutiedev.com/saturn-keyboard) and [hardware issues](https://plutiedev.com/hardware-issues).
//!
//! 11. Sega [Master System Service Manual](https://www.smspower.org/Development/SegaMasterSystemServiceManual), Control Pad section and PAL VA1 schematic, and [XBAND/Mega Net 2 keyboard investigation](https://gendev.spritesmind.net/forum/viewtopic.php?t=2556).
//!
//! [U-0172]: archived source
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
