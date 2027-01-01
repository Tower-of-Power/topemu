// SPDX-License-Identifier: MPL-2.0
//! SCI clock selection, pin ownership and independent shift registers.

use crate::Variant;

const FULL: u8 = 0x80;
const ERROR: u8 = 0x40;
const EMPTY: u8 = 0x20;
const RX_IRQ: u8 = 0x10;
const RX: u8 = 8;
const TX_IRQ: u8 = 4;
const TX: u8 = 2;
const WAKE: u8 = 1;
const CLOCK_SELECT: u8 = 0x0c;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Serial {
    pub(crate) mode: u8,
    status: u8,
    seen: u8,
    pub(crate) transmit: u8,
    receive: u8,
    clock_in: bool,
    phase: u8,
    tx: Transmitter,
    rx: Receiver,
}

top_state::pod_struct!(Serial {
    1 => mode: u8,
    2 => status: u8,
    3 => seen: u8,
    4 => transmit: u8,
    5 => receive: u8,
    6 => clock_in: bool,
    7 => phase: u8,
    8 => tx: Transmitter,
    9 => rx: Receiver,
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Transmitter {
    shift: u16,
    remaining: u8,
    mark: bool,
    line: bool,
}

top_state::pod_struct!(Transmitter {
    1 => shift: u16,
    2 => remaining: u8,
    3 => mark: bool,
    4 => line: bool,
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Receiver {
    // At 8 samples per bit, sample 4 is start and sample 76 is stop.
    sample: u8,
    position: u8,
    shift: u8,
    marks: u8,
    previous: bool,
    edge_age: u8,
}

top_state::pod_struct!(Receiver {
    1 => sample: u8,
    2 => position: u8,
    3 => shift: u8,
    4 => marks: u8,
    5 => previous: bool,
    6 => edge_age: u8,
});

impl Receiver {
    fn new() -> Self {
        Self {
            sample: 0,
            position: 0,
            shift: 0,
            marks: 0,
            previous: true,
            edge_age: 0,
        }
    }

    /// The biphase line changes at every boundary. A second edge halfway
    /// through a cell encodes one. A full cell without it starts a space.
    fn biphase(&mut self, line: bool) -> Option<bool> {
        self.edge_age = self.edge_age.saturating_add(1);
        if line == self.previous {
            return None;
        }
        self.previous = line;
        let age = self.edge_age;
        self.edge_age = 0;
        if age >= 6 {
            self.sample = 0;
            Some(false)
        } else {
            self.sample ^= 1;
            (self.sample == 0).then_some(true)
        }
    }

    fn nrz(&mut self, line: bool) -> Option<bool> {
        if self.sample == 0 {
            if !line {
                self.sample = 1;
            }
            return None;
        }
        let sample = self.sample;
        self.sample += 1;
        if sample % 8 != 4 {
            return None;
        }
        if sample == 4 && line || sample == 76 {
            self.sample = 0;
        }
        Some(line)
    }
}

impl Serial {
    pub(crate) fn valid(&self, part: Variant) -> bool {
        let mask = if part == Variant::Mc6801U4 { 0x8f } else { 15 };
        self.mode & !mask == 0
            && self.seen & !(self.status & 0xe0) == 0
            && self.phase < 8
            && self.tx.remaining <= 9
            && self.tx.shift >> self.tx.remaining == 0
            && self.rx.sample <= 76
            && self.rx.position <= 9
    }

    pub fn reset() -> Self {
        Self {
            mode: 0,
            status: EMPTY,
            seen: 0,
            transmit: 0,
            receive: 0,
            clock_in: false,
            phase: 0,
            tx: Transmitter {
                shift: 0,
                remaining: 0,
                mark: true,
                line: true,
            },
            rx: Receiver::new(),
        }
    }

    pub fn irq(&self) -> bool {
        self.status & (TX_IRQ | EMPTY) == TX_IRQ | EMPTY
            || self.status & RX_IRQ != 0 && self.status & (FULL | ERROR) != 0
    }

    pub fn read(&mut self, address: u16) -> u8 {
        match address {
            0x11 => {
                self.seen = self.status & 0xe0;
                self.status
            }
            0x12 => {
                self.status &= !(self.seen & (FULL | ERROR));
                self.seen &= EMPTY;
                self.receive
            }
            _ => 0xff,
        }
    }

    pub fn write(&mut self, part: Variant, address: u16, data: u8) {
        match address {
            0x10 => {
                self.mode = data & if part == Variant::Mc6801U4 { 0x8f } else { 15 };
                self.phase = 0;
            }
            0x11 => {
                if data & TX != 0 && self.status & TX == 0 {
                    self.tx.shift = 0x1ff;
                    self.tx.remaining = 9;
                    self.tx.line = true;
                    self.tx.mark = true;
                }
                if data & RX == 0 {
                    self.rx = Receiver::new();
                }
                self.status = (self.status & 0xe0) | (data & 0x1f);
                if (part == Variant::Hd6801V0P && data & RX == 0)
                    || (part != Variant::Hd6801V0P && self.rx.marks >= 88)
                {
                    self.status &= !WAKE;
                }
            }
            0x13 => {
                self.transmit = data;
                self.status &= !(self.seen & EMPTY);
                self.seen &= !EMPTY;
            }
            _ => {}
        }
    }

    pub fn direction(&self, mut ddr: u8) -> u8 {
        if self.mode & 8 != 0 {
            ddr = (ddr & !4) | (!self.mode & 4);
        }
        if self.status & TX != 0 {
            ddr |= 0x10;
        }
        if self.status & RX != 0 {
            ddr &= !8;
        }
        ddr
    }

    pub fn outputs(&self, mut port: u8) -> u8 {
        if self.mode & CLOCK_SELECT == 8 {
            port = (port & !4) | (self.phase & 4);
        }
        if self.status & TX != 0 {
            port = (port & !0x10) | (u8::from(self.tx.line) << 4);
        }
        port
    }

    fn divider(&self) -> u16 {
        let row = if self.mode & 0x80 == 0 {
            [16, 128, 1024, 4096]
        } else {
            [64, 256, 512, 2048]
        };
        row[usize::from(self.mode & 3)]
    }

    fn send_bit(&mut self, biphase: bool) {
        if self.tx.remaining == 0 && self.status & EMPTY == 0 {
            self.tx.shift = (u16::from(self.transmit) << 1) | 0x200;
            self.tx.remaining = 10;
            self.status |= EMPTY;
            self.seen &= !EMPTY;
        }
        self.tx.mark = self.tx.remaining == 0 || self.tx.shift & 1 != 0;
        self.tx.line = if biphase { !self.tx.line } else { self.tx.mark };
        self.tx.shift >>= 1;
        self.tx.remaining = self.tx.remaining.saturating_sub(1);
    }

    fn accept(&mut self, part: Variant, stop: bool) {
        if self.status & (WAKE | ERROR) != 0 {
            return;
        }
        if self.status & FULL != 0 {
            self.status |= ERROR;
        } else if stop {
            self.receive = self.rx.shift;
            self.status |= FULL;
        } else {
            if part != Variant::Hd6801V0P {
                self.receive = self.rx.shift;
            }
            self.status |= ERROR;
        }
    }

    fn sample(&mut self, part: Variant, line: bool, biphase: bool) {
        let bit = if biphase {
            self.rx.biphase(line)
        } else {
            self.rx.nrz(line)
        };
        if !biphase || bit.is_some() {
            let mark = if biphase { bit == Some(true) } else { line };
            self.rx.marks = if mark {
                self.rx.marks.saturating_add(if biphase { 8 } else { 1 })
            } else {
                0
            };
            let idle = if part == Variant::Hd6801V0P { 80 } else { 88 };
            if self.rx.marks >= idle {
                self.status &= !WAKE;
            }
        }
        let Some(mark) = bit else { return };
        match self.rx.position {
            0 if !mark => self.rx.position = 1,
            0 => {}
            9 => {
                self.accept(part, mark);
                self.rx.position = 0;
            }
            _ => {
                self.rx.shift = (self.rx.shift >> 1) | (u8::from(mark) << 7);
                self.rx.position += 1;
            }
        }
    }

    fn tick(&mut self, part: Variant, pins: u8) {
        let biphase = self.mode & CLOCK_SELECT == 0;
        if self.status & RX != 0 {
            self.sample(part, pins & 8 != 0, biphase);
        }
        if self.status & TX != 0 {
            if self.phase == 0 {
                self.send_bit(biphase);
            } else if self.phase == 4 && biphase && self.tx.mark {
                self.tx.line = !self.tx.line;
            }
        }
    }

    /// P22 can present a complete pulse between two falling E edges.
    pub fn external(&mut self, part: Variant, pins: u8) {
        let clock = pins & 4 != 0;
        if self.mode & CLOCK_SELECT == CLOCK_SELECT && clock && !self.clock_in {
            self.phase = (self.phase + 1) & 7;
            self.tick(part, pins);
        }
        self.clock_in = clock;
    }

    pub fn internal(&mut self, part: Variant, pins: u8, count: u16) {
        let clock = self.mode & CLOCK_SELECT;
        if clock == CLOCK_SELECT || (clock == 0 && part == Variant::Hd6801V0P) {
            return;
        }
        let spacing = self.divider() / 8;
        if count % spacing == 0 {
            self.phase = (count / spacing).to_le_bytes()[0] & 7;
            self.tick(part, pins);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{EMPTY, ERROR, FULL, RX, RX_IRQ, Serial, TX, WAKE};
    use crate::Variant::{Hd6801V0P, Mc6801U4};

    fn send_external(s: &mut Serial, byte: u8, stop: bool) {
        let frame = (u16::from(stop) << 9) | (u16::from(byte) << 1);
        for bit in 0..10 {
            let input = if frame & (1 << bit) != 0 { 8 } else { 0 };
            for _ in 0..8 {
                s.external(Hd6801V0P, input);
                s.external(Hd6801V0P, input | 4);
            }
        }
    }

    #[test]
    fn internal_dividers_and_clock_output_are_selected_independently_of_tx() {
        for (rate, expected) in [
            (0, 16),
            (1, 128),
            (2, 1024),
            (3, 4096),
            (0x80, 64),
            (0x81, 256),
            (0x82, 512),
            (0x83, 2048),
        ] {
            let mut s = Serial::reset();
            s.write(Mc6801U4, 0x10, 8 | rate);
            assert_eq!(s.divider(), expected);
            s.internal(Mc6801U4, 0, expected / 2);
            assert_eq!(s.outputs(0), 4);
            s.internal(Mc6801U4, 0, expected);
            assert_eq!(s.outputs(0), 0);
            s.write(Hd6801V0P, 0x10, 8 | rate);
            assert_eq!(s.divider(), [16, 128, 1024, 4096][usize::from(rate & 3)]);
        }
    }

    #[test]
    fn transmit_requires_a_status_read_and_sends_a_preamble_then_lsb_first() {
        let mut s = Serial::reset();
        s.write(Mc6801U4, 0x10, 4);
        s.write(Mc6801U4, 0x11, TX);
        s.write(Mc6801U4, 0x13, 0xff);
        assert_eq!(s.read(0x11), EMPTY | TX);
        s.write(Mc6801U4, 0x13, 0x85);
        assert_eq!(s.read(0x11), TX);
        for bit in 1..=19 {
            s.internal(Mc6801U4, 0, bit * 16);
            assert_eq!(
                s.outputs(0) & 16 != 0,
                bit <= 9 || matches!(bit, 11 | 13 | 18 | 19)
            );
            assert_eq!(s.read(0x11) & EMPTY != 0, bit >= 10);
        }
    }

    #[test]
    fn receive_overrun_preserves_the_unread_byte_and_errors_require_ack() {
        let mut s = Serial::reset();
        s.write(Hd6801V0P, 0x10, 12);
        s.write(Hd6801V0P, 0x11, RX | RX_IRQ);
        send_external(&mut s, 0xa5, true);
        assert!(s.irq());
        assert_eq!(s.read(0x12), 0xa5);
        assert!(s.irq());
        send_external(&mut s, 0x5a, true);
        assert_eq!(s.read(0x11) & (FULL | ERROR), FULL | ERROR);
        assert_eq!(s.read(0x12), 0xa5);
        assert!(!s.irq());
        send_external(&mut s, 0x44, false);
        assert_eq!(s.read(0x11) & (FULL | ERROR), ERROR);
        s.read(0x12);
        assert!(!s.irq());
    }

    #[test]
    fn wakeup_uses_the_part_specific_idle_length() {
        for (part, idle) in [(Mc6801U4, 88), (Hd6801V0P, 80)] {
            let mut s = Serial::reset();
            s.write(part, 0x10, 4);
            s.write(part, 0x11, RX);
            s.write(part, 0x11, RX | WAKE);
            for count in 1..idle * 2 {
                s.internal(part, 8, count);
            }
            assert_ne!(s.read(0x11) & WAKE, 0);
            s.internal(part, 8, idle * 2);
            assert_eq!(s.read(0x11) & WAKE, 0);
        }
    }

    // Software cancellation of WU is single-source (MAME), spec note 7.
    #[test]
    fn software_can_cancel_wake_and_hitachi_receiver_disable_also_clears_it() {
        for part in [Mc6801U4, Hd6801V0P] {
            let mut s = Serial::reset();
            s.write(part, 0x11, RX);
            s.write(part, 0x11, RX | WAKE);
            assert_ne!(s.read(0x11) & WAKE, 0);
            s.write(part, 0x11, RX | RX_IRQ);
            assert_eq!(s.read(0x11), EMPTY | RX | RX_IRQ);
            s.write(part, 0x11, RX | WAKE);
            s.write(part, 0x11, WAKE);
            assert_eq!(s.read(0x11) & WAKE != 0, part == Mc6801U4);
        }
    }

    #[test]
    fn u4_biphase_loopback_decodes_start_data_and_stop() {
        for byte in [0, 0x55, 0x96, 0xff] {
            let mut s = Serial::reset();
            s.write(Mc6801U4, 0x11, RX | TX);
            s.read(0x11);
            s.write(Mc6801U4, 0x13, byte);
            for count in 1..=21 * 16 {
                let input = s.outputs(0) >> 1;
                s.internal(Mc6801U4, input, count);
            }
            assert_eq!(s.read(0x11) & (FULL | ERROR), FULL);
            assert_eq!(s.read(0x12), byte);
        }
    }

    #[test]
    fn u4_biphase_toggles_mid_mark_but_not_mid_space() {
        let mut s = Serial::reset();
        s.write(Mc6801U4, 0x11, TX);
        s.read(0x11);
        s.write(Mc6801U4, 0x13, 0);
        s.internal(Mc6801U4, 0, 16);
        let start = s.outputs(0);
        s.internal(Mc6801U4, 0, 24);
        assert_ne!(s.outputs(0), start);
        for bit in 2..=10 {
            s.internal(Mc6801U4, 0, bit * 16);
        }
        let space = s.outputs(0);
        s.internal(Mc6801U4, 0, 168);
        assert_eq!(s.outputs(0), space);
    }
}
