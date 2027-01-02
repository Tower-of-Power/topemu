// SPDX-License-Identifier: MPL-2.0
//! Ports run even during fetch, cache setup and interrupt entry.
//!
//! # Countdown to the next event
//!
//! [`Ports::clock`] is the model. In most cycles it only moves the clock
//! divider and the strobe counters. [`Ports::quiet`] tells how many of the
//! coming clocks do no more than that, and [`Ports::pass`] applies them
//! together. Both give the same result while
//!
//! 1. no external serial clock rises, and
//! 2. the program does not access a port register (24 to 30). A write can
//!    move the next event, and a strobe starts a new one.
//!
//! The `Ports` of a running chip can be that many clocks behind. A status
//! flag changes only in the model, in a register access or in a passive
//! transfer, so the processor can sample the flags meanwhile. The caller
//! holds the countdown. It is not state: without one the next clock is the
//! model.

use super::{Bus, Fault};
use top_state::pod_struct;

const EMPTY: u16 = 8;
const FULL: u16 = 0x8010;
const ACTIVE_IN: u16 = 1 << 11;
const ACTIVE_OUT: u16 = 1 << 12;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Ports {
    control: u16,
    data: [u16; 2],
    psel: bool,
    remaining: [u8; 2],
    shadow: Option<u16>,
    serial: Serial,
}

pod_struct!(Ports {
    1 => control: u16,
    2 => data: [u16; 2],
    3 => psel: bool,
    4 => remaining: [u8; 2],
    5 => shadow: Option<u16>,
    6 => serial: Serial,
});

impl Default for Ports {
    fn default() -> Self {
        Self {
            control: EMPTY,
            data: [0; 2],
            psel: false,
            remaining: [0; 2],
            shadow: None,
            serial: Serial::idle(),
        }
    }
}

impl Ports {
    pub fn reset(self) -> Self {
        let mut next = Self::default();
        next.serial.address = self.serial.address;
        next
    }

    pub fn valid(&self, servicing: bool) -> bool {
        matches!(self.control & FULL, 0 | FULL)
            && (self.shadow.is_none() || (servicing && self.control & ACTIVE_IN != 0))
            && (servicing || self.control & 1 == 0)
            && self
                .remaining
                .iter()
                .enumerate()
                .all(|(i, &left)| left == 0 || (left <= 4 && self.control & (ACTIVE_IN << i) != 0))
            && self.serial.valid()
    }

    pub fn enables(&self) -> u16 {
        (self.control >> 5) & 31
    }

    pub fn requests(&self, external: bool) -> u16 {
        (self.control & 0x001e) | u16::from(external)
    }

    pub fn enter(&mut self, external: bool) {
        self.control |= u16::from(external);
        if self.control & ACTIVE_IN != 0 {
            self.shadow = Some(self.data[0]);
        }
    }

    pub fn leave(&mut self) {
        self.control &= !1;
        if let Some(word) = self.shadow.take() {
            self.data[0] = word;
        }
    }

    fn drive_mask(&self) -> u16 {
        if self.control & 0x400 == 0 {
            0xffff
        } else {
            0xff
        }
    }

    pub fn input(&mut self, word: u16) {
        if self.control & ACTIVE_IN == 0 {
            self.data[0] = word;
            self.control |= 4;
        }
    }

    pub fn output(&mut self) -> Option<(u16, u16)> {
        if self.control & ACTIVE_OUT != 0 {
            return None;
        }
        self.control |= 2;
        Some((self.data[1], self.drive_mask()))
    }

    fn strobe(&mut self, reg: u16, direction: usize) {
        self.psel = reg == 30;
        self.control &= !(4 >> direction);
        if self.control & (ACTIVE_IN << direction) != 0 {
            // The issue cycle precedes the first full strobe interval.
            self.remaining[direction] = 2 + ((self.control >> 13) & 3).to_le_bytes()[0];
        }
    }

    pub fn read(&mut self, reg: u16) -> u16 {
        match reg {
            26 => {
                self.control &= !FULL;
                self.serial.receive
            }
            28 => self.control,
            _ => {
                self.strobe(reg, 0);
                self.data[0]
            }
        }
    }

    pub fn write(&mut self, reg: u16, value: u16) -> Result<(), Fault> {
        match reg {
            24 => self.serial.mode = value & 1023,
            25 => self.serial.address = value,
            26 => {
                self.serial.transmit = value;
                self.control &= !EMPTY;
            }
            27 if value & 0x100 != 0 => return Err(Fault::Multiprocessor),
            27 => self.serial.slots = value & 1023,
            28 => {
                self.control = (self.control & 0x801f) | (value & 0x7fe0);
                if value & ACTIVE_IN == 0 {
                    self.remaining[0] = 0;
                    self.shadow = None;
                }
                if value & ACTIVE_OUT == 0 {
                    self.remaining[1] = 0;
                }
            }
            _ => {
                self.data[1] = value;
                self.strobe(reg, 1);
            }
        }
        Ok(())
    }

    /// How many of the coming clocks only count. The one after them can
    /// have an effect.
    pub fn quiet(&self) -> u8 {
        self.remaining
            .iter()
            .filter(|&&left| left != 0)
            .fold(self.serial.quiet(), |quiet, &left| quiet.min(left - 1))
    }

    /// Apply `clocks` at once, no more than [`Self::quiet`] of them.
    pub fn pass(&mut self, clocks: u8) {
        for left in &mut self.remaining {
            *left = left.saturating_sub(clocks);
        }
        self.serial.pass(clocks);
    }

    pub fn clock(&mut self, bus: &mut impl Bus) {
        self.serial.clock(bus, self.psel, &mut self.control);
        if release(&mut self.remaining[0]) {
            self.data[0] = bus.parallel_read(self.psel);
        }
        if release(&mut self.remaining[1]) {
            bus.parallel_write(self.psel, self.data[1], self.drive_mask());
        }
    }
}

fn release(left: &mut u8) -> bool {
    if *left == 0 {
        return false;
    }
    *left -= 1;
    *left == 0
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Serial {
    mode: u16,
    address: u16,
    slots: u16,
    divider: u8,
    clock_low: bool,
    frame: u8,
    loaded: [bool; 2],
    receive: u16,
    transmit: u16,
    input: u16,
    output: u16,
    rx_left: u8,
    tx_left: u8,
    pin: Option<bool>,
}

pod_struct!(Serial {
    1 => mode: u16 => 0..1024,
    2 => address: u16,
    3 => slots: u16 => 0..1024,
    4 => divider: u8 => 0..5,
    5 => clock_low: bool,
    6 => frame: u8 => 0..16,
    7 => loaded: [bool; 2],
    8 => receive: u16,
    9 => transmit: u16,
    10 => input: u16,
    11 => output: u16,
    12 => rx_left: u8 => 0..17,
    13 => tx_left: u8 => 0..16,
    14 => pin: Option<bool>,
});

impl Serial {
    fn idle() -> Self {
        Self {
            mode: 0,
            address: 0,
            slots: 0,
            divider: 0,
            clock_low: false,
            frame: 0,
            loaded: [false; 2],
            receive: 0,
            transmit: 0,
            input: 0,
            output: 0,
            rx_left: 0,
            tx_left: 0,
            pin: None,
        }
    }

    fn valid(&self) -> bool {
        self.mode < 1024
            && self.slots < 1024
            && self.slots & 256 == 0
            && self.divider < 5
            && self.frame < 16
            && self.rx_left <= 16
            && self.tx_left < 16
            && (self.tx_left == 0 || self.pin.is_some())
    }

    /// Value of the divider after a change of the internal clock.
    fn reload(&self) -> u8 {
        [0, 2, 3, 4][usize::from((self.mode >> 7) & 3)]
    }

    /// Clocks before the next rising edge of the internal clock.
    fn quiet(&self) -> u8 {
        if self.clock_low {
            self.divider
        } else {
            self.divider + 1 + self.reload()
        }
    }

    fn pass(&mut self, clocks: u8) {
        if clocks <= self.divider {
            self.divider -= clocks;
        } else {
            // The falling edge is inside. It has no other effect.
            self.clock_low = true;
            self.divider = self.reload() - (clocks - self.divider - 1);
        }
    }

    fn clock(&mut self, bus: &mut impl Bus, psel: bool, status: &mut u16) {
        let pins = bus.serial_input();
        let mut rising = pins.rising;
        let mut load = pins.load;
        let active = self.divider == 0 && self.clock_low;
        if self.divider == 0 {
            self.clock_low = !self.clock_low;
            self.divider = self.reload();
        } else {
            self.divider -= 1;
        }
        for i in 0..2 {
            if self.mode & (4 << i) != 0 {
                rising[i] = active;
            }
            if self.mode & (16 << i) != 0 {
                load[i] = self.frame >= 8;
            }
        }

        if rising[0] {
            self.sample(pins.data, status);
            if load[0] && !self.loaded[0] && self.rx_left == 0 {
                self.input = 0;
                self.rx_left = if self.mode & 1 == 0 { 16 } else { 8 };
            }
            self.loaded[0] = load[0];
        }
        if rising[1] {
            bus.serial_rising(!load[1], self.pin, psel);
            if load[1] && !self.loaded[1] && self.tx_left == 0 && *status & EMPTY == 0 {
                self.output = if self.mode & 64 == 0 {
                    self.transmit
                } else {
                    self.transmit.reverse_bits()
                };
                self.tx_left = if self.mode & 2 == 0 { 16 } else { 8 };
                *status |= EMPTY;
            }
            self.loaded[1] = load[1];
            self.pin = (self.tx_left != 0).then_some(self.output & 1 != 0);
            self.output >>= 1;
            self.tx_left = self.tx_left.saturating_sub(1);
        }
        if rising[usize::from(self.mode & 512 != 0)] {
            self.frame = (self.frame + 1) & 15;
        }
    }

    fn sample(&mut self, data: bool, status: &mut u16) {
        if self.rx_left == 0 {
            return;
        }
        self.input = (self.input >> 1) | (u16::from(data) << 15);
        self.rx_left -= 1;
        if self.rx_left == 0 {
            self.receive = if self.mode & 64 == 0 {
                self.input
            } else {
                self.input.reverse_bits()
            };
            *status |= FULL;
        }
    }
}
