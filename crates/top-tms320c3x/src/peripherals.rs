// SPDX-License-Identifier: MPL-2.0
//! C32 peripheral bus, SPRU031F chapter 12. Count and address changes
//! occur at access boundaries, including a separate DMA write launch.
use crate::bus::{Access, Pins, Request, Strobe};
use crate::regs::MASK;
use top_state::Pod;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Dma {
    #[id(1)]
    pub control: u32,
    #[id(2)]
    pub source: u32,
    #[id(3)]
    pub destination: u32,
    #[id(4)]
    pub count: u32,
    #[id(5)]
    pub buffered: Option<u32>,
    #[id(6)]
    pub active: bool,
    #[id(7)]
    synced: bool,
    // The bus latches the request at launch. Preserve its address here
    // if a register write separates the visible value from that request.
    #[id(8)]
    replaced_address: Option<u32>,
}

impl Dma {
    const RESET: Self = Self {
        control: 0,
        source: 0,
        destination: 0,
        count: 0,
        buffered: None,
        active: false,
        synced: false,
        replaced_address: None,
    };
    fn running(self) -> bool {
        match self.control & 3 {
            3 => self.buffered.is_some() || self.count != 0 || self.control & 0x400 == 0,
            2 => self.buffered.is_some(),
            _ => false,
        }
    }
    fn status(self) -> u32 {
        if self.active || self.running() {
            12
        } else if self.buffered.is_some() {
            4
        } else {
            0
        }
    }
    pub(crate) fn request(self) -> Option<Request> {
        if !self.active
            && (!self.running()
                || (!self.synced
                    && self.control & (256 << u32::from(self.buffered.is_some())) != 0))
        {
            return None;
        }
        Some(match self.buffered {
            None => Request::read(
                self.replaced_address.unwrap_or(self.source),
                Access::Integer,
            ),
            Some(data) => Request::store(
                self.replaced_address.unwrap_or(self.destination),
                Access::Integer,
                data,
            ),
        })
    }
    fn reload(&mut self, destination: bool, value: u32) {
        let address = if destination {
            &mut self.destination
        } else {
            &mut self.source
        };
        if self.active && destination == self.buffered.is_some() {
            self.replaced_address.get_or_insert(*address);
        }
        *address = value & MASK;
    }
    pub(crate) fn begin(&mut self) {
        if !self.active {
            if self.buffered.is_some() {
                self.count = self.count.wrapping_sub(1) & MASK;
            }
            self.synced = false;
            self.active = true;
        }
    }
    pub(crate) fn complete(&mut self, data: u32) -> bool {
        self.active = false;
        // A reload supersedes the step even when it wrote the same value.
        let reloaded = self.replaced_address.take().is_some();
        let step = |address: u32, mode: u32| match mode & 3 {
            1 => address.wrapping_add(1) & MASK,
            2 => address.wrapping_sub(1) & MASK,
            _ => address,
        };
        if self.buffered.take().is_some() {
            if !reloaded {
                self.destination = step(self.destination, self.control >> 6);
            }
            self.count == 0 && self.control & 0x800 != 0
        } else {
            if !reloaded {
                self.source = step(self.source, self.control >> 4);
            }
            if self.control & 3 != 0 {
                self.buffered = Some(data);
            }
            false
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Timer {
    #[id(1)]
    control: u32,
    #[id(2)]
    counter: u32,
    #[id(3)]
    period: u32,
    #[id(4)]
    half: bool,
    #[id(5)]
    last: bool,
}

impl Timer {
    const RESET: Self = Self {
        control: 0,
        counter: 0,
        period: 0,
        half: false,
        last: false,
    };
    fn clock(&mut self, input: bool, mask: u32) -> bool {
        let old = self.control & 0x800 != 0;
        let rising = input && !self.last;
        self.last = input;
        if self.control & 128 == 0 {
            return false;
        }
        let tick = if self.control & 512 != 0 {
            self.half = !self.half;
            !self.half
        } else {
            rising
        };
        let toggle = self.control & 256 != 0;
        let mut high = toggle && old;
        if tick && self.control & 64 != 0 {
            self.counter = 0;
            self.control &= !64;
        }
        if self.period == 0 && self.counter == 0 {
            high = !toggle || !old;
        } else if tick {
            self.counter = self.counter.wrapping_add(1) & mask;
            if self.counter == self.period {
                self.counter = 0;
                high = !high;
            }
        }
        self.control = (self.control & !0x800) | (u32::from(high) << 11);
        high && !old
    }
    fn tclk(&mut self, pin: bool) -> bool {
        let input = if self.control & 3 == 2 {
            self.control & 4 != 0
        } else {
            pin
        };
        self.control = (self.control & !8) | (u32::from(input) << 3);
        self.clock(input ^ (self.control & 0x401 == 0x401), u32::MAX)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Serial {
    #[id(1)]
    global: u32,
    #[id(2)]
    pins: [u32; 2],
    #[id(3)]
    clocks: [Timer; 2],
    #[id(4)]
    tx: u32,
    #[id(5)]
    rx: u32,
    #[id(6)]
    shift: [u32; 2],
    #[id(7)]
    remaining: [u8; 2],
    #[id(8)]
    output: bool,
    #[id(9)]
    ready_delay: [u8; 2],
}

impl Serial {
    const RESET: Self = Self {
        global: 2,
        pins: [0; 2],
        clocks: [Timer::RESET; 2],
        tx: 0,
        rx: 0,
        shift: [0; 2],
        remaining: [0; 2],
        output: false,
        ready_delay: [0; 2],
    };
    fn clock(&mut self, pins: Pins) -> u32 {
        let mut events = 0;
        for i in 0..2 {
            if self.ready_delay[i] != 0 {
                self.ready_delay[i] -= 1;
                if self.ready_delay[i] == 0 {
                    self.global |= 2 >> i;
                    if self.global & (1 << (23 + 2 * i)) != 0 {
                        events |= 16 << i;
                    }
                }
            }
            let external = if i == 0 { pins.tx_clock } else { pins.rx_clock };
            let timer = self.clocks[i].clock(external, 0xffff);
            if timer && self.global & (1 << (22 + 2 * i)) != 0 {
                events |= 16 << i;
            }
            let edge = if self.global & (1 << (6 + i)) != 0 {
                timer
            } else {
                external
            };
            if !edge || self.global & (1 << (26 + i)) == 0 {
                continue;
            }
            if self.remaining[i] == 0 {
                let frame = (pins.frame >> i) & 1 != 0;
                let internal_tx = i == 0 && self.global & 4 != 0;
                if !internal_tx && frame == (self.global & (1 << (16 + i)) != 0) {
                    continue;
                }
                if i == 0 {
                    if self.global & 2 != 0 {
                        continue;
                    }
                    self.shift[0] = self.tx;
                    self.global |= 8;
                    self.ready_delay[0] = 3;
                } else {
                    self.shift[1] = 0;
                }
                self.remaining[i] = 8 * (1 + ((self.global >> (18 + 2 * i)) & 3) as u8);
            }
            self.remaining[i] -= 1;
            if i == 0 {
                self.output =
                    (self.shift[0] >> self.remaining[0] & 1 != 0) ^ (self.global & (1 << 14) != 0);
                if self.remaining[0] == 0 {
                    self.global &= !8;
                }
            } else {
                self.shift[1] =
                    (self.shift[1] << 1) | u32::from(pins.rx_data ^ (self.global & (1 << 15) != 0));
                if self.remaining[1] == 0 {
                    if self.global & 1 == 0 {
                        self.rx = self.shift[1];
                        self.ready_delay[1] = 3;
                    } else {
                        self.global |= 16;
                    }
                }
            }
        }
        events
    }
    fn write(&mut self, reg: usize, value: u32) {
        match reg {
            0 => {
                self.global = (value & 0x0fff_ffe4) | (self.global & 0x001b);
                if self.global & (1 << 26) == 0 {
                    self.remaining[0] = 0;
                    self.ready_delay[0] = 0;
                    self.global = (self.global | 2) & !8;
                }
                if self.global & (1 << 27) == 0 {
                    self.remaining[1] = 0;
                    self.ready_delay[1] = 0;
                    self.global &= !0x0011;
                }
            }
            2 | 3 => self.pins[reg - 2] = value,
            4..=6 => {
                for (i, timer) in self.clocks.iter_mut().enumerate() {
                    match reg {
                        4 => {
                            timer.control =
                                (timer.control & 0x800) | (((value >> (6 * i)) & 15) << 6);
                        }
                        5 => timer.counter = (value >> (16 * i)) & 0xffff,
                        _ => timer.period = (value >> (16 * i)) & 0xffff,
                    }
                }
            }
            8 => {
                self.tx = value;
                self.global &= !2;
            }
            _ => {}
        }
    }
    fn read(&self, reg: usize) -> u32 {
        let [a, b] = self.clocks;
        match reg {
            0 => self.global,
            2 | 3 => self.pins[reg - 2],
            4 => (a.control >> 6) | b.control,
            5 => a.counter | (b.counter << 16),
            6 => a.period | (b.period << 16),
            8 => self.tx,
            12 => self.rx,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Peripherals {
    #[id(1)]
    pub dma: [Dma; 2],
    #[id(2)]
    timers: [Timer; 2],
    #[id(3)]
    serial: Serial,
    #[id(4)]
    pub strobes: [u32; 3],
    #[id(5)]
    pub next_dma: u8,
    #[id(6)]
    pub alternate: bool,
}

impl Peripherals {
    pub(crate) fn reset(prgw: bool) -> Self {
        let control = if prgw { 0x0007_10f8 } else { 0x000f_10f8 };
        Self {
            dma: [Dma::RESET; 2],
            timers: [Timer::RESET; 2],
            serial: Serial::RESET,
            strobes: [0xf8, control, control],
            next_dma: 0,
            alternate: false,
        }
    }
    pub(crate) fn valid(&self) -> bool {
        self.next_dma < 2
            && self.serial.remaining.iter().all(|&n| n <= 32)
            && self.dma.iter().all(|d| {
                (d.source | d.destination | d.count) <= MASK
                    && d.replaced_address
                        .is_none_or(|address| d.active && address <= MASK)
            })
    }
    pub(crate) fn tx(&self) -> bool {
        self.serial.output
    }
    pub(crate) fn clock(&mut self, pins: Pins) -> u32 {
        let mut events = self.serial.clock(pins);
        for (i, timer) in self.timers.iter_mut().enumerate() {
            if timer.tclk(pins.tclk & (1 << i) != 0) {
                events |= 256 << i;
            }
        }
        events
    }
    pub(crate) fn sync(&mut self, events: u32, ie: u32) {
        let enabled = ie >> 16;
        let channel0 = enabled & 0x31f | (enabled & 0x400) << 1;
        let channel1 =
            (enabled >> 12) | (enabled & 0x20) | ((enabled & 0xc0) << 2) | ((enabled & 0x800) >> 1);
        for (dma, mask) in self.dma.iter_mut().zip([channel0, channel1]) {
            if dma.running() && mask & events != 0 {
                dma.synced = true;
            }
        }
    }
    pub(crate) fn strobe(&self, address: u32) -> u32 {
        self.strobes[Strobe::at(address).index()]
    }
    pub(crate) fn read(&self, offset: usize) -> u32 {
        let unit = offset >> 4;
        let reg = offset & 15;
        match unit {
            0 | 1 => {
                let d = self.dma[unit];
                match reg {
                    0 => d.control | d.status(),
                    4 => d.source,
                    6 => d.destination,
                    8 => d.count,
                    _ => 0,
                }
            }
            2 | 3 => {
                let t = self.timers[unit - 2];
                match reg {
                    0 => t.control,
                    4 => t.counter,
                    8 => t.period,
                    _ => 0,
                }
            }
            4 => self.serial.read(reg),
            6 if matches!(reg, 0 | 4 | 8) => self.strobes[reg / 4],
            _ => 0,
        }
    }
    pub(crate) fn access(&mut self, request: Request) -> u32 {
        let offset = (request.address & 0x7fff) as usize;
        let Some(value) = request.write else {
            if offset == 0x40 {
                let value = self.serial.global;
                self.serial.global &= !16;
                return value;
            }
            if offset == 0x4c {
                self.serial.global &= !1;
            }
            return self.read(offset);
        };
        let unit = offset >> 4;
        let reg = offset & 15;
        match unit {
            0 | 1 => {
                let d = &mut self.dma[unit];
                match reg {
                    0 => {
                        d.control = value & 0x7ff3;
                        if value.trailing_zeros() >= 2 && !d.active {
                            d.buffered = None;
                            d.synced = false;
                        }
                    }
                    4 => d.reload(false, value),
                    6 => d.reload(true, value),
                    8 => d.count = value & MASK,
                    _ => {}
                }
            }
            2 | 3 => {
                let t = &mut self.timers[unit - 2];
                match reg {
                    0 => t.control = (t.control & 0x808) | (value & 0x7c7),
                    4 => t.counter = value,
                    8 => t.period = value,
                    _ => {}
                }
            }
            4 => self.serial.write(reg, value),
            6 if matches!(reg, 0 | 4 | 8) => self.strobes[reg / 4] = value,
            _ => {}
        }
        0
    }
}
