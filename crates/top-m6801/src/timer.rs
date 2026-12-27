// SPDX-License-Identifier: MPL-2.0
//! Use the expanded U4 status layout internally. On V0P only the
//! primary channel is clocked and only the compact view is decoded.

use crate::Variant;

const OVERFLOW: u8 = 4;
const COMPARE: u8 = 8;
const CAPTURE: u8 = 0x40;
const PRIMARY: u8 = CAPTURE | COMPARE | OVERFLOW;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Timer {
    pub count: u16,
    low: u8,
    compare: [u16; 3],
    pub(crate) capture: [u16; 2],
    captured_low: Option<[u8; 2]>,
    control: u8,
    enable: u8,
    status: u8,
    seen: u8,
    inhibit: u8,
    levels: u8,
    previous: Option<u8>,
    pending: u8,
}

top_state::pod_struct!(Timer {
    1 => count: u16,
    2 => low: u8,
    3 => compare: [u16; 3],
    4 => capture: [u16; 2],
    5 => captured_low: Option<[u8; 2]>,
    6 => control: u8,
    7 => enable: u8,
    8 => status: u8,
    9 => seen: u8,
    10 => inhibit: u8,
    11 => levels: u8,
    12 => previous: Option<u8>,
    13 => pending: u8,
});

impl Timer {
    pub(crate) fn valid(&self, part: Variant) -> bool {
        let expanded = part == Variant::Mc6801U4;
        let inputs = if expanded { 3 } else { 1 };
        let outputs = if expanded { 7 } else { 1 };
        let flags = if expanded { 0xfc } else { PRIMARY };
        (self.status | self.enable) & !flags == 0
            && self.seen & !self.status == 0
            && (self.inhibit | self.levels) & !outputs == 0
            && (self.pending | self.previous.unwrap_or(0)) & !inputs == 0
            && self
                .captured_low
                .is_none_or(|[channel, _]| channel <= u8::from(expanded))
            && (expanded
                || (self.control & !9 == 0x20
                    && self.compare[1..] == [0xffff; 2]
                    && self.capture[1] == 0))
    }

    pub fn reset() -> Self {
        Self {
            count: 0,
            low: 0,
            compare: [0xffff; 3],
            capture: [0; 2],
            captured_low: None,
            control: 0x20,
            enable: 0,
            status: 0,
            seen: 0,
            inhibit: 0,
            levels: 0,
            previous: None,
            pending: 0,
        }
    }

    pub fn irq(&self) -> Option<u16> {
        let active = self.enable & self.status;
        if active & 0xc0 != 0 {
            Some(0xfff6)
        } else if active & 0x38 != 0 {
            Some(0xfff4)
        } else if active & OVERFLOW != 0 {
            Some(0xfff2)
        } else {
            None
        }
    }

    fn raise(&mut self, flags: u8) {
        self.status |= flags;
        // A fresh event since the status read still needs service.
        self.seen &= !flags;
    }

    fn clear(&mut self, flags: u8) {
        self.status &= !(flags & self.seen);
        self.seen &= !flags;
    }

    pub fn compare_low(&mut self, part: Variant) {
        let channels = if part == Variant::Mc6801U4 { 3 } else { 1 };
        for channel in 0..channels {
            let bit = 1 << channel;
            if self.inhibit & bit == 0 && self.compare[channel] == self.count {
                self.raise(COMPARE << channel);
                self.levels = (self.levels & !bit) | (self.control & bit);
            }
        }
        self.inhibit = 0;
    }

    /// Drive the timer-selected data lanes. DDR still gates their drivers.
    pub fn outputs(&self, port1: u8, port2: u8) -> (u8, u8) {
        let selected = self.control >> 5;
        let mask = selected & 6;
        let first = (port1 & !mask) | (self.levels & mask);
        let second = if selected & 1 == 0 {
            port2
        } else {
            (port2 & !2) | ((self.levels & 1) << 1)
        };
        (first, second)
    }

    pub fn falling_edge(&mut self, part: Variant, pins: u8) {
        self.count = self.count.wrapping_add(1);
        if self.count == 0xffff {
            self.raise(OVERFLOW);
        }
        for channel in 0..2 {
            if self.pending & (1 << channel) != 0 {
                self.capture[channel] = self.count;
                self.raise(CAPTURE << channel);
            }
        }
        let changed = self.previous.unwrap_or(pins) ^ pins;
        let selected = !(pins ^ (self.control >> 3));
        self.pending = changed & selected & if part == Variant::Mc6801U4 { 3 } else { 1 };
        self.previous = Some(pins);
    }

    /// Only the second bus cycle of a word read gets the frozen low byte.
    pub fn begin_transfer(&mut self, address: u16, read: bool) {
        if !read || !matches!(address, 0x0e | 0x1f) {
            self.captured_low = None;
        }
    }

    fn primary(&self) -> u8 {
        ((self.status & CAPTURE) << 1)
            | ((self.status & 0x0c) << 3)
            | ((self.enable & CAPTURE) >> 2)
            | (self.enable & 0x0c)
            | ((self.control & 8) >> 2)
            | (self.control & 1)
    }

    fn compare_index(address: u16) -> usize {
        match address {
            0x0b | 0x0c => 0,
            0x1a | 0x1b => 1,
            _ => 2,
        }
    }

    pub fn read(&mut self, address: u16) -> u8 {
        match address {
            8 => {
                self.seen |= self.status & PRIMARY;
                self.primary()
            }
            9 | 0x15 => {
                if address == 9 {
                    self.clear(OVERFLOW);
                }
                let [high, low] = self.count.to_be_bytes();
                self.low = low;
                high
            }
            0x0a | 0x16 => self.low,
            0x0b | 0x0c | 0x1a..=0x1d => {
                let index = Self::compare_index(address);
                let low = matches!(address, 0x0c | 0x1b | 0x1d);
                self.compare[index].to_be_bytes()[usize::from(low)]
            }
            0x0d | 0x1e => {
                let index = u8::from(address == 0x1e);
                self.clear(CAPTURE << index);
                let [high, low] = self.capture[usize::from(index)].to_be_bytes();
                self.captured_low = Some([index, low]);
                high
            }
            0x0e | 0x1f => {
                let index = u8::from(address == 0x1f);
                self.captured_low
                    .take()
                    .filter(|&[channel, _]| channel == index)
                    .map_or_else(
                        || self.capture[usize::from(index)].to_le_bytes()[0],
                        |[_, low]| low,
                    )
            }
            0x17 => self.control,
            0x18 => self.enable | 3,
            0x19 => {
                self.seen = self.status;
                self.status | 3
            }
            _ => 0xff,
        }
    }

    pub fn write(&mut self, part: Variant, address: u16, data: u8) {
        match address {
            8 => {
                self.control = (self.control & !9) | ((data & 2) << 2) | (data & 1);
                self.enable = (self.enable & !PRIMARY) | ((data & 0x10) << 2) | (data & 0x0c);
            }
            9 if part == Variant::Hd6801V0P => self.count = 0xfff8,
            0x0b | 0x0c | 0x1a..=0x1d => {
                let index = Self::compare_index(address);
                self.clear(COMPARE << index);
                let [high, low] = self.compare[index].to_be_bytes();
                self.compare[index] = if matches!(address, 0x0b | 0x1a | 0x1c) {
                    self.inhibit |= 1 << index;
                    u16::from_be_bytes([data, low])
                } else {
                    u16::from_be_bytes([high, data])
                };
            }
            0x17 => self.control = data,
            0x18 => self.enable = data & !3,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Timer;
    use crate::Variant::{Hd6801V0P, Mc6801U4};

    #[test]
    fn status_views_share_enables_but_only_acknowledge_visible_events() {
        let mut t = Timer::reset();
        t.write(Mc6801U4, 0x18, 0xb0);
        t.write(Mc6801U4, 8, 0xff);
        assert_eq!(t.read(0x17), 0x29);
        assert_eq!(t.read(0x18), 0xff);
        assert_eq!(t.read(8), 0x1f);
        t.write(Mc6801U4, 0x17, 0x20);
        t.count = 0xffff;
        t.compare_low(Mc6801U4);
        assert_eq!(t.read(8), 0x5c);
        t.write(Mc6801U4, 0x0c, 1);
        t.write(Mc6801U4, 0x1b, 1);
        assert_eq!(t.read(0x19), 0x33);
        t.write(Mc6801U4, 0x1b, 2);
        t.write(Mc6801U4, 0x1c, 0);
        assert_eq!(t.read(0x19), 3);
    }

    #[test]
    fn high_write_inhibits_one_channel_for_one_cycle_and_matches_latch_levels() {
        let mut t = Timer::reset();
        t.write(Mc6801U4, 0x17, 0xe7);
        t.write(Mc6801U4, 0x1a, 0xff);
        t.count = 0xffff;
        t.compare_low(Mc6801U4);
        assert_eq!(t.read(0x19), 0x2b);
        assert_eq!(t.outputs(0, 0), (4, 2));
        t.compare_low(Mc6801U4);
        assert_eq!(t.outputs(0, 0), (6, 2));
        t.write(Mc6801U4, 0x17, 0xe0);
        assert_eq!(t.outputs(0, 0), (6, 2));
        t.compare_low(Mc6801U4);
        assert_eq!(t.outputs(0xff, 0xff), (0xf9, 0xfd));
        t.write(Mc6801U4, 0x17, 0);
        assert_eq!(t.outputs(0xff, 0xff), (0xff, 0xff));
    }

    #[test]
    fn counter_pair_is_coherent_and_alternate_high_never_clears_overflow() {
        let mut t = Timer::reset();
        t.count = 0xfffe;
        assert_eq!(t.read(8), 0);
        t.falling_edge(Mc6801U4, 3);
        assert_eq!(t.read(9), 0xff);
        assert_eq!(t.read(8), 0x20);
        assert_eq!(t.read(0x15), 0xff);
        t.falling_edge(Mc6801U4, 3);
        assert_eq!(t.read(0x16), 0xff);
        assert_eq!(t.read(0x19), 7);
        assert_eq!(t.read(9), 0);
        assert_eq!(t.read(8), 0);
    }

    #[test]
    fn capture_precedes_compare_then_overflow_and_a_new_event_survives_ack() {
        let mut t = Timer::reset();
        t.write(Hd6801V0P, 8, 0x1e);
        t.count = 0xfffc;
        for pins in [0, 1, 1] {
            t.falling_edge(Hd6801V0P, pins);
        }
        t.compare_low(Hd6801V0P);
        assert_eq!(t.read(8), 0xfe);
        assert_eq!(t.irq(), Some(0xfff6));
        for pins in [0, 1, 1] {
            t.falling_edge(Hd6801V0P, pins);
        }
        assert_eq!(t.read(13), 0);
        assert_eq!(t.read(14), 2);
        assert_eq!(t.irq(), Some(0xfff6));
        t.read(8);
        t.read(13);
        assert_eq!(t.irq(), Some(0xfff4));
        t.read(11);
        assert_eq!(t.irq(), Some(0xfff4));
        t.write(Hd6801V0P, 12, 0);
        assert_eq!(t.irq(), Some(0xfff2));
        t.read(9);
        assert_eq!(t.irq(), None);
    }
}
