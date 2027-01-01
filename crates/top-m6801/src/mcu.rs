// SPDX-License-Identifier: MPL-2.0
//! Parallel I/O and on-chip address decoding of each fitted part.

use crate::cpu::{Continuation, Core};
use crate::serial::Serial;
use crate::timer::Timer;
use crate::{Execution, Registers};
use top_state::{Get, Pod, Put, StateError};

/// The immutable mask is supplied separately and never cloned into CPU state.
pub type Rom = [u8; 4096];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Variant {
    Mc6801U4 = 0,
    Hd6801V0P = 1,
    /// No mask ROM, P3 and P4 always the bus (mode 2).
    Mc6803 = 2,
}

// The descriptor keeps the two parts of the first layout, so TV Boy files keep
// their identity. Every composition rejects a part it does not fit.
#[derive(Clone, Copy)]
#[repr(u8)]
enum FirstParts {
    Mc6801U4 = 0,
    Hd6801V0P = 1,
}
top_state::pod_enum!(FirstParts: u8 { Mc6801U4 = 0, Hd6801V0P = 1 });

impl Pod for Variant {
    const WIRE: u8 = FirstParts::WIRE;
    const WIRE_LEN: usize = FirstParts::WIRE_LEN;

    fn put<W: Put>(&self, w: &mut W) {
        (*self as u8).put(w);
    }

    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        let mut tag = 0_u8;
        tag.get(r)?;
        *self = match tag {
            0 => Self::Mc6801U4,
            1 => Self::Hd6801V0P,
            2 => Self::Mc6803,
            _ => return Err(StateError::InvalidScalar),
        };
        Ok(())
    }

    fn describe<W: Put>(w: &mut W) {
        FirstParts::describe(w);
    }
}

impl Variant {
    #[must_use]
    pub const fn ram_start(self) -> u16 {
        match self {
            Self::Mc6801U4 => 0x40,
            Self::Hd6801V0P | Self::Mc6803 => 0x80,
        }
    }

    /// Levels of P22..20 at reset release, read back in P2 bits 7..5.
    const fn mode(self) -> u8 {
        match self {
            Self::Mc6801U4 | Self::Hd6801V0P => 6,
            Self::Mc6803 => 2,
        }
    }
}

/// One oscillator period. AS falls at the end of Address, E rises after
/// Turnaround and falls at the end of Sample.
#[derive(Clone, Copy, Debug, Eq, PartialEq, top_state::Pod)]
#[repr(u8)]
pub enum Phase {
    Address = 0,
    Turnaround = 1,
    Data = 2,
    Sample = 3,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    Registers,
    Ram,
    Rom,
    External,
}

/// Driven bits take their value from the MCU, other pins from the board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Drive {
    pub mask: u8,
    pub value: u8,
}

impl Drive {
    #[must_use]
    pub fn resolve(self, input: u8) -> u8 {
        (self.mask & self.value) | (!self.mask & input)
    }
}

/// Pin levels at the end of one phase. Interrupts are active low.
/// Default inputs are high, including the P4 pull-ups.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Inputs {
    pub p1: u8,
    pub p2: u8,
    pub p3: u8,
    pub p4: u8,
    pub irq1_low: bool,
    pub nmi_low: bool,
}

impl Default for Inputs {
    fn default() -> Self {
        Self {
            p1: 0xff,
            p2: 0x1f,
            p3: 0xff,
            p4: 0xff,
            irq1_low: false,
            nmi_low: false,
        }
    }
}

/// Current transfer intent and pins. The address and write byte are
/// internal bus values, valid for tracing even on internal cycles.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Signals {
    pub phase: Phase,
    pub address: u16,
    /// None denotes a read.
    pub write: Option<u8>,
    pub target: Target,
    pub p1: Drive,
    pub p2: Drive,
    /// Low address or driven external data, None for high impedance.
    pub p3: Option<u8>,
    pub p4: Drive,
}

impl Signals {
    /// Physical address after resolving the upper address pins.
    #[must_use]
    pub fn external_address(self, p4: u8) -> u16 {
        u16::from_be_bytes([self.p4.resolve(p4), self.address.to_le_bytes()[0]])
    }
}

/// Complete live state including the pending transfer and flag handshakes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct M6801 {
    part: Variant,
    cpu: Core,
    phase: Phase,
    ram: [u8; 192],
    ram_control: u8,
    direction: [u8; 3],
    latch: [u8; 2],
    timer: Timer,
    serial: Serial,
    nmi_low: bool,
}

/// Portable oscillator cut, including internal RAM and pending flag reads.
/// The cartridge supplies the immutable program separately.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Snapshot {
    #[id(1)]
    part: Variant,
    #[id(2)]
    cpu: Continuation,
    #[id(3)]
    phase: Phase,
    #[id(4)]
    ram: [u8; 192],
    #[id(5)]
    ram_control: u8,
    #[id(6)]
    direction: [u8; 3],
    #[id(7)]
    latch: [u8; 2],
    #[id(8)]
    timer: Timer,
    #[id(9)]
    serial: Serial,
    #[id(10)]
    nmi_low: bool,
}

impl M6801 {
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            part: self.part,
            cpu: self.cpu.snapshot(),
            phase: self.phase,
            ram: self.ram,
            ram_control: self.ram_control,
            direction: self.direction,
            latch: self.latch,
            timer: self.timer,
            serial: self.serial,
            nmi_low: self.nmi_low,
        }
    }

    /// Reconstruct the chip without a bus access.
    ///
    /// # Errors
    /// Rejects a different fitted part, invalid continuation or peripheral state.
    pub fn from_snapshot(part: Variant, s: &Snapshot) -> Result<Self, StateError> {
        if s.part != part
            || s.ram_control & 0x3f != 0
            || (s.direction[1] | s.latch[1]) & !31 != 0
            || (part != Variant::Mc6801U4 && s.ram[..64] != [0; 64])
            || (part == Variant::Mc6803 && s.direction[2] != 0)
            || !s.timer.valid(part)
            || !s.serial.valid(part)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(Self {
            part,
            cpu: Core::from_snapshot(part, &s.cpu)?,
            phase: s.phase,
            ram: s.ram,
            ram_control: s.ram_control,
            direction: s.direction,
            latch: s.latch,
            timer: s.timer,
            serial: s.serial,
            nmi_low: s.nmi_low,
        })
    }

    /// Power up with the mode of the part strapped, standby supply present and reset qualified.
    #[must_use]
    pub fn new(part: Variant) -> Self {
        Self {
            part,
            cpu: Core::reset(part),
            phase: Phase::Address,
            ram: [0; 192],
            ram_control: 0x40,
            direction: [0; 3],
            latch: [0; 2],
            timer: Timer::reset(),
            serial: Serial::reset(),
            nmi_low: false,
        }
    }

    /// Sample P22..20 at reset release. Unsupported straps leave the chip
    /// unchanged and return false. Standby power remains present.
    #[must_use]
    pub fn reset(&mut self, p2: u8) -> bool {
        if p2 & 7 != self.part.mode() {
            return false;
        }
        let ram = self.ram;
        let standby = self.ram_control & 0x80;
        let nmi_low = self.nmi_low;
        *self = Self::new(self.part);
        self.ram = ram;
        self.ram_control |= standby;
        // Reset clears a pending request, but cannot create a new pin edge.
        self.nmi_low = nmi_low;
        true
    }

    #[must_use]
    pub fn variant(&self) -> Variant {
        self.part
    }

    #[must_use]
    pub fn registers(&self) -> Registers {
        self.cpu.regs
    }

    #[must_use]
    pub fn execution(&self) -> Execution {
        self.cpu.execution()
    }

    #[must_use]
    pub fn counter(&self) -> u16 {
        self.timer.count
    }

    /// Physical RAM in address order, including when RAM decode is disabled.
    #[must_use]
    pub fn ram(&self) -> &[u8] {
        &self.ram[usize::from(self.part.ram_start() - 0x40)..]
    }

    /// P1, P2 and P4 direction registers before any live SCI override.
    #[must_use]
    pub const fn directions(&self) -> [u8; 3] {
        self.direction
    }

    /// P1 and P2 output latches before timer and serial pin selection.
    #[must_use]
    pub const fn port_latches(&self) -> [u8; 2] {
        self.latch
    }

    /// Live captures, independent of the frozen low byte of a guest word read.
    #[must_use]
    pub fn captures(&self) -> (u16, Option<u16>) {
        let [first, second] = self.timer.capture;
        (first, (self.part == Variant::Mc6801U4).then_some(second))
    }

    /// Write-only rate/mode and transmit data registers.
    #[must_use]
    pub const fn serial_latches(&self) -> (u8, u8) {
        (self.serial.mode, self.serial.transmit)
    }

    #[must_use]
    pub fn target(&self, address: u16) -> Target {
        match address {
            5 | 7 | 0xf000..=0xffff if self.part == Variant::Mc6803 => Target::External,
            0..=3 | 5 | 7..=14 | 0x10..=0x1f => Target::Registers,
            0x40..=0xff if address >= self.part.ram_start() && self.ram_control & 0x40 != 0 => {
                Target::Ram
            }
            0xf000..=0xffff => Target::Rom,
            _ => Target::External,
        }
    }

    #[must_use]
    pub fn signals(&self) -> Signals {
        let (address, write) = self.cpu.bus();
        let target = self.target(address);
        let [upper, lower] = address.to_be_bytes();
        let (first, second) = self.timer.outputs(self.latch[0], self.latch[1]);
        let p3 = match self.phase {
            Phase::Address => Some(lower),
            Phase::Data | Phase::Sample if target == Target::External => write,
            _ => None,
        };
        Signals {
            phase: self.phase,
            address,
            write,
            target,
            p1: Drive {
                mask: self.direction[0],
                value: first,
            },
            p2: Drive {
                mask: self.serial.direction(self.direction[1]),
                value: self.serial.outputs(second),
            },
            p3,
            p4: Drive {
                mask: if self.part == Variant::Mc6803 {
                    0xff
                } else {
                    self.direction[2]
                },
                value: upper,
            },
        }
    }

    /// Inspect a logical address without acknowledging any event. For
    /// external addresses the caller supplies the observed byte on P3.
    #[must_use]
    pub fn peek(&self, address: u16, rom: &Rom, input: Inputs) -> u8 {
        self.clone().read(address, rom, input)
    }

    fn read(&mut self, address: u16, rom: &[u8], input: Inputs) -> u8 {
        match self.target(address) {
            Target::External => input.p3,
            Target::Rom => rom
                .get(usize::from(address & 0xfff))
                .copied()
                .unwrap_or(0xff),
            Target::Ram => self.ram[usize::from(address - 0x40)],
            Target::Registers => match address {
                2 => self.signals().p1.resolve(input.p1),
                3 => (self.part.mode() << 5) | (self.signals().p2.resolve(input.p2) & 31),
                7 => input.p4 & !self.direction[2],
                8..=14 => self.timer.read(address),
                0x10..=0x13 => self.serial.read(address),
                0x14 => self.ram_control | 0x3f,
                0x15..=0x1f if self.part == Variant::Mc6801U4 => self.timer.read(address),
                _ => 0xff,
            },
        }
    }

    fn write(&mut self, address: u16, data: u8) {
        match self.target(address) {
            Target::External | Target::Rom => {}
            Target::Ram => self.ram[usize::from(address - 0x40)] = data,
            Target::Registers => match address {
                0 => self.direction[0] = data,
                1 => {
                    self.direction[1] = if self.part == Variant::Mc6801U4 {
                        self.serial.direction(data & 31)
                    } else {
                        data & 31
                    };
                }
                2 => self.latch[0] = data,
                3 => self.latch[1] = data & 31,
                5 => self.direction[2] = data,
                8..=14 => self.timer.write(self.part, address, data),
                0x10..=0x13 => {
                    self.serial.write(self.part, address, data);
                    if self.part == Variant::Mc6801U4 {
                        self.direction[1] = self.serial.direction(self.direction[1]);
                    }
                }
                0x14 => self.ram_control = data & 0xc0,
                0x15..=0x1f if self.part == Variant::Mc6801U4 => {
                    self.timer.write(self.part, address, data);
                }
                _ => {}
            },
        }
    }

    fn sample(&mut self, input: Inputs, rom: &[u8], signals: Signals) {
        self.timer
            .begin_transfer(signals.address, signals.write.is_none());
        let p1 = signals.p1.resolve(input.p1);
        let p2 = signals.p2.resolve(input.p2);
        let capture = match self.part {
            // Hitachi p. 877: even a high output passes external transitions
            // to the edge detector. This does not change port data readback.
            Variant::Hd6801V0P => p2 & input.p2 & 1,
            Variant::Mc6801U4 => (p2 & 1) | ((p1 & 1) << 1),
            Variant::Mc6803 => p2 & 1,
        };
        let data = signals
            .write
            .unwrap_or_else(|| self.read(signals.address, rom, input));
        self.timer.falling_edge(self.part, capture);
        self.serial.internal(self.part, p2, self.timer.count);
        if signals.write.is_some() {
            self.write(signals.address, data);
        }
        let irq = if input.irq1_low {
            Some(0xfff8)
        } else {
            self.timer
                .irq()
                .or_else(|| self.serial.irq().then_some(0xfff0))
        };
        self.cpu.complete(data, irq);
    }

    /// Address, write byte and target of the coming E cycle, without pins.
    #[must_use]
    pub fn bus(&self) -> (u16, Option<u8>, Target) {
        let (address, write) = self.cpu.bus();
        (address, write, self.target(address))
    }

    fn sample_nmi(&mut self, low: bool) {
        if low && !self.nmi_low {
            self.cpu.nmi_edge();
        }
        self.nmi_low = low;
    }

    /// Complete one whole E cycle. It equals four [`Self::clock`] calls with
    /// the same inputs, for a board that does not look at the bus phases.
    /// `rom` is the mask ROM, empty for a part without one.
    ///
    /// # Panics
    /// The previous cycle must be complete.
    pub fn cycle(&mut self, rom: &[u8], input: Inputs) {
        assert_eq!(self.phase, Phase::Address, "unfinished E cycle");
        self.sample_nmi(input.nmi_low);
        self.serial
            .external(self.part, self.signals().p2.resolve(input.p2));
        self.timer.compare_low(self.part);
        self.sample(input, rom, self.signals());
    }

    /// Complete one oscillator period. External writes are the board's
    /// responsibility. Reset during any period abandons the pending transfer.
    pub fn clock(&mut self, rom: &Rom, input: Inputs) {
        self.sample_nmi(input.nmi_low);
        let signals = self.signals();
        self.serial
            .external(self.part, signals.p2.resolve(input.p2));
        self.phase = match self.phase {
            Phase::Address => {
                self.timer.compare_low(self.part);
                Phase::Turnaround
            }
            Phase::Turnaround => Phase::Data,
            Phase::Data => Phase::Sample,
            Phase::Sample => {
                self.sample(input, rom, signals);
                Phase::Address
            }
        };
    }
}
