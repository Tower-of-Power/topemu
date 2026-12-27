// SPDX-License-Identifier: MPL-2.0
//! ADB keyboard, ANSI layout with indicators. The host gives the levels of
//! the contacts by seven-bit ADB code. The keyboard buffers changes while
//! the host is busy with other devices.
//!
//! # Register map
//!
//! - 0 (Talk) carries the oldest two changes, first in the high byte.
//!   Bit 7 means release. With one change the second byte is FF. Power
//!   occupies a report by itself, 7F 7F down and FF FF up (consensus [1,2]).
//! - 2 (Talk) gives active-low contacts in bits 14..6, in order Delete,
//!   Caps Lock, Power, Control, Shift, Option, Command, Clear and Scroll
//!   Lock. Bits 2..0 are the active-low Scroll, Caps and Num indicators.
//!   Only these three bits take a Listen (single-source [2] for the
//!   contacts, [1,2] for the indicators). Unused bits read high (choice).
//! - 3 starts at address 2, handler 2 (ANSI extended keyboard [1,2]).
//!   Handler 3 selects the extended protocol [1,2]. The shared link
//!   handles service requests and relocation. Register 1 has no reply.
//!
//! # Behaviour and quirks
//!
//! 1. No repeat. On a simultaneous change, releases precede presses and
//!    modifiers precede other keys in each group (ADR-0067 §2 N5). Allow
//!    one change per contact in a single sample even from all keys up.
//!    A sample that will not fit leaves both the contacts and queue alone.
//! 2. A collision consumes nothing. Flush discards queued changes. Reset
//!    also extinguishes the indicators and reports held contacts afresh.
//!    The input is the contact level, including Caps Lock. Power is a key
//!    here, independent of any power-switch wiring.
//! 3. This part has one contact code per modifier, including in handler 3.
//!    The Command key is the activator for addressing (choice).
//!
//! # Known unknowns
//!
//! U-5067 covers buffering, reset, activator, alternate handlers and the
//! physical switches. The queue capacity and reset policy are choices.
//!
//! # References
//!
//! - [1] Linux v6.12, `drivers/macintosh/adbhid.c:71-207,277-291,645-667,958-977`
//!   (host interpretation and commands).
//! - [2] TMK ADB converter `99c12879c2fc87777d1eef8a525f147bb6415754`,
//!   `tmk_core/protocol/adb.h:51-60,82-91`, `tmk_core/protocol/adb.c:509-549`,
//!   `converter/adb_usb/matrix.c:121-138,158-170,250-251` (protocol notes
//!   and independent hardware driver).

use top_state::Pod;

use crate::{ADDRESS_KEYBOARD, Data, Device, Link};

const HANDLER: u8 = 2;
const EXTENDED: u8 = 3;
const POWER: u8 = 0x7F;
const COMMAND: u8 = 0x37;
const CONTACTS: [u8; 9] = [0x6B, 0x47, COMMAND, 0x3A, 0x38, 0x36, POWER, 0x39, 0x33];

/// Two words of contacts, bit `code % 64` in word `code / 64`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Keyboard {
    #[id(1)]
    link: Link,
    #[id(2)]
    held: [u64; 2],
    #[id(3)]
    queue: [u8; 128],
    #[id(4)]
    #[range(0..129)]
    len: u8,
    #[id(5)]
    #[range(0..8)]
    lights: u8,
}

impl Default for Keyboard {
    fn default() -> Self {
        Self::new(0)
    }
}

fn pressed(keys: [u64; 2], code: u8) -> bool {
    keys[usize::from(code >> 6)] & (1 << (code & 63)) != 0
}

impl Keyboard {
    /// A keyboard with no keys held. Give each device its own seed.
    #[must_use]
    pub const fn new(seed: u16) -> Self {
        Self {
            link: Link::new(ADDRESS_KEYBOARD, HANDLER, seed),
            held: [0; 2],
            queue: [0; 128],
            len: 0,
            lights: 0,
        }
    }

    /// The contacts, including changes still waiting for a poll.
    #[must_use]
    pub const fn held(&self) -> [u64; 2] {
        self.held
    }

    /// Changes from the given sample, in the order of quirk 1. Returns
    /// `false` if there is no room for the whole change.
    #[must_use]
    pub fn set_keys(&mut self, down: [u64; 2]) -> bool {
        let changes = (self.held[0] ^ down[0]).count_ones() + (self.held[1] ^ down[1]).count_ones();
        if u32::from(self.len) + changes > 128 {
            return false;
        }
        for release in [true, false] {
            for code in (0x36..=0x3A).chain(0..0x36).chain(0x3B..=POWER) {
                if pressed(self.held, code) == release && pressed(down, code) != release {
                    self.queue[usize::from(self.len)] = code | (u8::from(release) << 7);
                    self.len += 1;
                }
            }
        }
        self.held = down;
        true
    }

    /// A queue can be replayed backwards from the current contacts.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let mut keys = self.held;
        let (queued, unused) = self.queue.split_at(usize::from(self.len));
        for &event in queued.iter().rev() {
            let code = event & 0x7F;
            if pressed(keys, code) != (event < 0x80) {
                return false;
            }
            keys[usize::from(code >> 6)] ^= 1 << (code & 63);
        }
        unused.iter().all(|&b| b == 0)
            && self.link.default == [ADDRESS_KEYBOARD, HANDLER]
            && self.knows_handler(self.link.handler)
            && self.link.random != 0
    }

    fn count(&self) -> u8 {
        if self.len >= 2 && self.queue.iter().take(2).all(|b| b & 0x7F != POWER) {
            2
        } else {
            self.len.min(1)
        }
    }

    fn status(&self) -> u16 {
        let mut active = u16::from(self.lights);
        for (index, code) in CONTACTS.into_iter().enumerate() {
            if pressed(self.held, code) {
                active |= 1 << (index + 6);
            }
        }
        !active
    }
}

impl Device for Keyboard {
    fn link(&self) -> &Link {
        &self.link
    }

    fn link_mut(&mut self) -> &mut Link {
        &mut self.link
    }

    fn reset(&mut self) {
        self.flush();
        self.lights = 0;
        let held = core::mem::take(&mut self.held);
        let accepted = self.set_keys(held);
        debug_assert!(accepted);
    }

    fn flush(&mut self) {
        self.queue.fill(0);
        self.len = 0;
    }

    fn talk(&self, register: u8) -> Option<Data> {
        match register {
            0 if self.len != 0 => {
                let first = self.queue[0];
                let second = if first & 0x7F == POWER {
                    first
                } else if self.count() == 2 {
                    self.queue[1]
                } else {
                    0xFF
                };
                Some(Data::word(u16::from_be_bytes([first, second])))
            }
            2 => Some(Data::word(self.status())),
            _ => None,
        }
    }

    fn sent(&mut self, register: u8) {
        if register == 0 {
            let count = self.count();
            self.queue
                .copy_within(usize::from(count)..usize::from(self.len), 0);
            self.len -= count;
            self.queue[usize::from(self.len)..].fill(0);
        }
    }

    fn listen(&mut self, register: u8, data: &Data) {
        if register == 2 {
            self.lights = !data.as_slice()[1] & 7;
        }
    }

    fn wants_service(&self) -> bool {
        self.len != 0
    }

    fn knows_handler(&self, handler: u8) -> bool {
        matches!(handler, HANDLER | EXTENDED)
    }

    fn activator_pressed(&self) -> bool {
        pressed(self.held, COMMAND)
    }
}
