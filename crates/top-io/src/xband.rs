// SPDX-License-Identifier: MPL-2.0
//! Port-2 keyboard from docs/specs/md/xband-keyboard.md.
use top_state::{pod_enum, pod_struct};

use crate::{NEVER, TH, TL, TR, deadline, nibble::Pins};

// The protocol describes a few microseconds of settling. Use approximately
// 2 µs in MD reference ticks (three per master clock) pending measurements of production units (U-0594).
pub(crate) const ACK_TICKS: u32 = 324;
pub(crate) const KEY_SLOTS: usize = 16;
const DATA: u8 = 0x0f;
const HOST_DRIVES_DATA: u8 = 0x10;
const COUNT_SLOT: u8 = 3;
const FIRST_BYTE_SLOT: u8 = 4;
const FIRST_BODY_SLOT: u8 = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Mode {
    Idle = 0,
    Read = 1,
    Write = 2,
}

pod_enum!(Mode: u8 { Idle = 0, Read = 1, Write = 2 });

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct XbandKeyboard {
    keys: [[u8; 8]; KEY_SLOTS],
    queued: u8,
    mode: Mode,
    slot: u8,
    tl: bool,
    data: u8,
    request: u8,
    next: u64,
    count: u8,
    staged_keys: u8,
    high: u8,
    led_argument: bool,
    caps_led: bool,
}

pod_struct!(XbandKeyboard {
    1 => keys: [[u8; 8]; KEY_SLOTS], 2 => queued: u8 => 0..17, 3 => mode: Mode,
    4 => slot: u8 => 0..34, 5 => tl: bool, 6 => data: u8 => 0..16, 7 => request: u8 => 0..32,
    8 => next: u64, 10 => count: u8 => 0..16,
    11 => staged_keys: u8 => 0..17, 12 => high: u8 => 0..16, 13 => led_argument: bool,
    14 => caps_led: bool,
});

impl XbandKeyboard {
    pub(crate) const fn power() -> Self {
        Self {
            keys: [[0; 8]; KEY_SLOTS],
            queued: 0,
            mode: Mode::Idle,
            slot: 0,
            tl: true,
            data: 0xc,
            request: 0,
            next: NEVER,
            count: 0,
            staged_keys: 0,
            high: 0,
            led_argument: false,
            caps_led: false,
        }
    }

    pub(crate) const fn next(&self) -> u64 {
        self.next
    }

    pub(crate) const fn capacity(&self) -> usize {
        KEY_SLOTS - self.queued as usize
    }

    pub(crate) fn key(&mut self, scan: [u8; 8]) -> bool {
        if scan[0] == 0 || !valid_scan(scan) {
            return false;
        }
        let Some(slot) = self.keys.get_mut(usize::from(self.queued)) else {
            return false;
        };
        *slot = scan;
        self.queued += 1;
        true
    }

    pub(crate) fn drive(&mut self, old: u8, new: u8, console: Pins, at: u64) {
        if new & TH != 0 {
            if self.mode != Mode::Idle {
                let transferring =
                    self.slot >= FIRST_BYTE_SLOT || self.slot == COUNT_SLOT && self.next != NEVER;
                if self.mode == Mode::Read && transferring {
                    self.consume_staged();
                }
                *self = Self {
                    keys: self.keys,
                    queued: self.queued,
                    led_argument: self.led_argument,
                    caps_led: self.caps_led,
                    ..Self::power()
                };
            }
            return;
        }
        let tr = new & TR != 0;
        if old & TH != 0 && tr {
            self.mode = Mode::Read;
            self.data = 3;
            return;
        }
        if self.mode == Mode::Idle || (old ^ new) & TR == 0 {
            return;
        }
        if tr == self.tl {
            self.next = NEVER;
            self.request = 0;
            return;
        }
        if self.slot < COUNT_SLOT + self.count * 2 {
            self.request = console.high & DATA;
            if console.mask & DATA == DATA {
                self.request |= HOST_DRIVES_DATA;
            }
            self.next = deadline(at, ACK_TICKS);
        }
    }

    pub(crate) fn tick(&mut self, at: u64) {
        if self.next != at {
            return;
        }
        self.next = NEVER;
        self.slot += 1;
        self.tl = !self.tl;
        let request = core::mem::take(&mut self.request);
        let nibble = request & DATA;
        self.data = match self.slot {
            1 => 6,
            2 => {
                if request == HOST_DRIVES_DATA {
                    self.mode = Mode::Write;
                }
                9
            }
            COUNT_SLOT if self.mode == Mode::Write => {
                self.count = nibble;
                0
            }
            COUNT_SLOT => {
                self.stage_read();
                self.count
            }
            _ if self.mode == Mode::Write => {
                if self.tl {
                    self.high = nibble;
                } else if self.slot > FIRST_BODY_SLOT {
                    self.command(self.high << 4 | nibble);
                }
                0
            }
            _ => {
                let byte = self.read_byte();
                if self.slot == COUNT_SLOT + self.count * 2 {
                    self.consume_staged();
                }
                if self.tl { byte >> 4 } else { byte & DATA }
            }
        };
    }

    pub(crate) fn pins(&self, console: Pins) -> Pins {
        let takes_bus = self.mode == Mode::Read && self.slot == 1 && console.mask & DATA == DATA;
        let mask = if self.mode == Mode::Write || takes_bus {
            TL
        } else {
            TL | DATA
        };
        Pins::new(mask, if self.tl { TL } else { 0 } | self.data)
    }

    fn stage_read(&mut self) {
        let mut bytes = 0;
        for scan in &self.keys[..usize::from(self.queued)] {
            let len = scan_len(scan);
            if bytes + len > 14 {
                break;
            }
            self.staged_keys += 1;
            bytes += len;
        }
        if bytes != 0 {
            self.count = 1 + u8::try_from(bytes).expect("XBAND packet fits in a nibble");
        }
    }

    fn read_byte(&self) -> u8 {
        if self.slot < FIRST_BODY_SLOT {
            return 0; // Type 00 carries scan codes.
        }
        let offset = usize::from((self.slot - FIRST_BODY_SLOT) / 2);
        self.keys[..usize::from(self.staged_keys)]
            .iter()
            .flat_map(|scan| &scan[..scan_len(scan)])
            .copied()
            .nth(offset)
            .unwrap_or_default()
    }

    fn consume_staged(&mut self) {
        let old_len = usize::from(self.queued);
        self.keys
            .copy_within(usize::from(self.staged_keys)..old_len, 0);
        self.queued -= self.staged_keys;
        self.keys[usize::from(self.queued)..old_len].fill([0; 8]);
        self.staged_keys = 0;
    }

    fn command(&mut self, byte: u8) {
        if self.led_argument {
            self.caps_led = byte & 4 != 0;
            self.led_argument = false;
        } else if byte == 0xed {
            self.led_argument = true;
        }
        // FF is consumed without a reset action or an AT response.
    }

    pub(crate) const fn caps_led(&self) -> bool {
        self.caps_led
    }

    pub(crate) fn valid(&self) -> bool {
        let used = usize::from(self.queued);
        let end = COUNT_SLOT + self.count * 2;
        self.staged_keys <= self.queued
            && self.keys[..used]
                .iter()
                .all(|scan| scan[0] != 0 && valid_scan(*scan))
            && self.keys[used..].iter().all(|&scan| scan == [0; 8])
            && if self.mode == Mode::Idle {
                *self
                    == Self {
                        keys: self.keys,
                        queued: self.queued,
                        led_argument: self.led_argument,
                        caps_led: self.caps_led,
                        ..Self::power()
                    }
            } else {
                self.slot <= end
                    && self.tl == (self.slot & 1 == 0)
                    && (self.slot >= COUNT_SLOT || self.count == 0)
                    && match self.mode {
                        Mode::Write => self.slot >= 2 && self.staged_keys == 0,
                        Mode::Read if (COUNT_SLOT..end).contains(&self.slot) => {
                            let bytes: usize = self.keys[..usize::from(self.staged_keys)]
                                .iter()
                                .map(|scan| scan_len(scan))
                                .sum();
                            bytes != 0 && usize::from(self.count) == 1 + bytes
                        }
                        // The last nibble consumes the staged keys, but leaves count latched.
                        _ => self.staged_keys == 0 && self.count != 1,
                    }
            }
    }
}

fn scan_len(scan: &[u8]) -> usize {
    scan.iter()
        .position(|&byte| byte == 0)
        .unwrap_or(scan.len())
}

pub(crate) fn valid_scan(scan: [u8; 8]) -> bool {
    scan[scan_len(&scan)..].iter().all(|&byte| byte == 0)
}

#[cfg(test)]
#[test]
fn read_state_requires_staged_keys_to_match_the_active_packet() {
    let mut keyboard = XbandKeyboard::power();
    assert!(keyboard.key([0xf0, 0x1c, 0, 0, 0, 0, 0, 0]));
    keyboard.mode = Mode::Read;
    assert!(keyboard.valid());
    keyboard.staged_keys = 1;
    assert!(!keyboard.valid());
    keyboard.staged_keys = 0;
    keyboard.slot = COUNT_SLOT;
    keyboard.tl = false;
    keyboard.stage_read();
    assert!(keyboard.valid());
    keyboard.count += 1;
    assert!(!keyboard.valid());
    keyboard.count -= 1;
    keyboard.slot = COUNT_SLOT + keyboard.count * 2;
    assert!(!keyboard.valid());
    keyboard.consume_staged();
    assert!(keyboard.valid());
}
