// SPDX-License-Identifier: MPL-2.0
//! I²C interface of the SCC68070.
//!
//! # Register map
//!
//! | Address | Register | Bits |
//! |---|---|---|
//! | `2001` | data `IDR` | shift register, most significant bit first |
//! | `2003` | address `IAR` | 7–1 own slave address, 0 always selected |
//! | `2005` | status `ISR` | 7 master, 6 transmitter, 5 bus busy, 4 pending interrupt (active low), 3 arbitration lost, 2 addressed as slave, 1 general call, 0 last received bit (0 = acknowledged) |
//! | `2007` | control `ICR` | 6 selected, 3 enable, 2 acknowledge received bytes |
//! | `2009` | clock control `ICCR` | 7–5 read 1, 4–0 divisor code, 0 illegal |
//!
//! Official \[1] §10.2.
//!
//! # Behaviour and quirks
//!
//! 1. **Data access.** Any access to the data register sets the pending bit
//!    (releasing the interrupt) and clears arbitration lost and addressed as
//!    slave. Official \[1] Table 51.
//! 2. **Clock.** The bit clock is the oscillator divided by 2 and by the
//!    divisor of `ICCR`; the two frequency columns of \[1] Table 54 (19.6608
//!    and 30 MHz) agree with that and with no other base.
//! 3. **Conditions on the bus.** The specification describes the status bits
//!    and not how software makes a start or a stop. The rules here come from
//!    \[2] (medium confidence, [U-4612]). Writing master, transmitter and busy
//!    all 1 to an idle interface sends a start and the byte in the data
//!    register. Writing master and transmitter with busy 0 sends a stop.
//!    Writing master alone and then all three sends a repeated start.
//! 4. **Bytes sent.** Writing the data register while master, transmitter and
//!    busy are set sends it. After the ninth clock the last-bit flag holds
//!    the acknowledge and the pending bit goes low.
//! 5. **Turning to receive.** When the first byte after a start has its read
//!    bit set, the transmitter bit is cleared. If the slave acknowledged,
//!    writing a status with the pending bit set starts the first received
//!    byte \[2].
//! 6. **Bytes received.** The pending bit goes low after eight clocks, before
//!    the acknowledge. Reading the data register sends the acknowledge chosen
//!    in the control register; if that is positive the next byte follows
//!    \[2]. A stop requested before the acknowledge sends the acknowledge
//!    first \[2].
//! 7. **Arbitration.** Asking for master while another master holds the bus
//!    sets arbitration lost (official \[1] Table 51) and requests the
//!    interrupt \[2].
//! 8. **Not modelled.** Slave mode, general call, the free data format and
//!    clock stretching. They need another master, or a slow slave, on the
//!    bus, and no player is known to have one.
//! 9. **Disable.** Clearing the enable bit releases both lines and forgets
//!    the transfer \[2].
//!
//! # Known unknowns
//!
//! - [U-4612]: how start, stop and receive are requested; what a start and a
//!   stop cost (one bit time each here, inferred).
//!
//! # References
//!
//! - \[1] Philips Semiconductors, *SCC68070 Product specification*, April
//!   1993, §10 (pages 60–66).
//! - \[2] MAME at commit `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`,
//!   `src/devices/machine/scc68070.cpp:842-1297`.
//!
//! [U-4612]: ../../../docs/unknowns/U-4612-cdi-scc68070-i2c-conditions.md

use top_state::pod_struct;

use crate::map::I2cRegister;

/// Status bits.
pub const ISR_MASTER: u8 = 0x80;
pub const ISR_TRANSMITTER: u8 = 0x40;
pub const ISR_BUS_BUSY: u8 = 0x20;
pub const ISR_PENDING_N: u8 = 0x10;
pub const ISR_ARBITRATION_LOST: u8 = 0x08;
pub const ISR_ADDRESSED: u8 = 0x04;
pub const ISR_GENERAL_CALL: u8 = 0x02;
pub const ISR_LAST_BIT: u8 = 0x01;
/// Control bits.
pub const ICR_SELECT: u8 = 0x40;
pub const ICR_ENABLE: u8 = 0x08;
pub const ICR_ACKNOWLEDGE: u8 = 0x04;
/// Bits of the clock control register that read 1.
pub const ICCR_ONES: u8 = 0xe0;

/// The three bits that request bus conditions (quirk 3).
const REQUEST: u8 = ISR_MASTER | ISR_TRANSMITTER | ISR_BUS_BUSY;
const REQUEST_STOP: u8 = ISR_MASTER | ISR_TRANSMITTER;

/// Processor clocks per bit for divisor codes 0–31; code 0 is illegal.
/// Official \[1] Table 54.
pub const I2C_DIVISORS: [u16; 32] = [
    0, 78, 90, 102, 126, 150, 174, 198, 246, 294, 342, 390, 486, 582, 678, 774, 996, 1158, 1350,
    1542, 1926, 2310, 2694, 3078, 3846, 4614, 5382, 6150, 7686, 9222, 10_758, 12_294,
];

/// The slaves on the bus.
pub trait I2cBus {
    /// A start or a repeated start.
    fn start(&mut self);
    /// The master sent a byte; true when a slave acknowledges it.
    fn write(&mut self, value: u8) -> bool;
    /// The addressed slave sends a byte; `ff` when none drives the line.
    fn read(&mut self) -> u8;
    /// The master's answer to the byte read last.
    fn acknowledge(&mut self, positive: bool);
    fn stop(&mut self);
}

/// A bus with nothing on it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct EmptyBus;

impl I2cBus for EmptyBus {
    fn start(&mut self) {}
    fn write(&mut self, _value: u8) -> bool {
        false
    }
    fn read(&mut self) -> u8 {
        0xff
    }
    fn acknowledge(&mut self, _positive: bool) {}
    fn stop(&mut self) {}
}

/// What the interface is doing. Stored as its number.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    Idle,
    /// Start and the first byte.
    Address,
    Send,
    /// First byte acknowledged with its read bit set.
    ReadyToReceive,
    Receive,
    /// A byte waits for the processor and for its acknowledge.
    Received,
    AcknowledgeAndReceive,
    Acknowledge,
    AcknowledgeAndStop,
    Stop,
}

impl Phase {
    const fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Address,
            2 => Self::Send,
            3 => Self::ReadyToReceive,
            4 => Self::Receive,
            5 => Self::Received,
            6 => Self::AcknowledgeAndReceive,
            7 => Self::Acknowledge,
            8 => Self::AcknowledgeAndStop,
            9 => Self::Stop,
            _ => Self::Idle,
        }
    }

    /// Bit times until the phase ends, 0 when it waits for the processor.
    const fn bits(self) -> u32 {
        match self {
            Self::Idle | Self::ReadyToReceive | Self::Received => 0,
            Self::Address => 10,
            Self::Send | Self::AcknowledgeAndReceive => 9,
            Self::Receive => 8,
            Self::Acknowledge | Self::Stop => 1,
            Self::AcknowledgeAndStop => 2,
        }
    }
}

/// The interface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct I2c {
    data: u8,
    address: u8,
    status: u8,
    control: u8,
    clock: u8,
    phase: u8,
    /// Processor clocks until the phase ends.
    remaining: u32,
}

pod_struct!(I2c {
    1 => data: u8,
    2 => address: u8,
    3 => status: u8,
    4 => control: u8,
    5 => clock: u8,
    6 => phase: u8,
    7 => remaining: u32,
});

impl I2c {
    /// Registers after reset: disabled, nothing pending. The cleared clock
    /// register is official \[1] Table 53; the rest follows \[2].
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            data: 0,
            address: 0,
            status: ISR_PENDING_N,
            control: 0,
            clock: 0,
            phase: Phase::Idle as u8,
            remaining: 0,
        }
    }

    /// Reads a register without side effects.
    #[must_use]
    pub const fn peek(&self, register: I2cRegister) -> u8 {
        match register {
            I2cRegister::Data => self.data,
            I2cRegister::Address => self.address,
            I2cRegister::Status => self.status,
            I2cRegister::Control => self.control,
            I2cRegister::ClockControl => self.clock | ICCR_ONES,
        }
    }

    /// Bus read, with the side effects of quirks 1 and 6.
    pub const fn read(&mut self, register: I2cRegister) -> u8 {
        let value = self.peek(register);
        if matches!(register, I2cRegister::Data) {
            self.touch_data();
            if matches!(self.phase(), Phase::Received) {
                self.enter(if self.acknowledges() {
                    Phase::AcknowledgeAndReceive
                } else {
                    Phase::Acknowledge
                });
            }
        }
        value
    }

    /// Bus write.
    pub const fn write(&mut self, register: I2cRegister, value: u8) {
        match register {
            I2cRegister::Data => {
                self.data = value;
                self.touch_data();
                if self.enabled() && self.status & REQUEST == REQUEST {
                    self.enter(Phase::Send);
                }
            }
            I2cRegister::Address => self.address = value,
            I2cRegister::Status => self.write_status(value),
            I2cRegister::Control => {
                self.control = value;
                if !self.enabled() {
                    self.enter(Phase::Idle);
                }
            }
            I2cRegister::ClockControl => self.clock = value & !ICCR_ONES,
        }
    }

    /// Quirks 3, 5, 6 and 7.
    const fn write_status(&mut self, value: u8) {
        if !self.enabled() {
            self.status = value;
            return;
        }
        let held = self.status & REQUEST;
        let released = value & ISR_PENDING_N != 0 && self.status & ISR_PENDING_N == 0;
        match value & REQUEST {
            _ if value & ISR_MASTER != 0 && held & (ISR_MASTER | ISR_BUS_BUSY) == ISR_BUS_BUSY => {
                self.status = (self.status | ISR_ARBITRATION_LOST) & !ISR_PENDING_N;
            }
            REQUEST if held == REQUEST => {
                // Already sending: only the pending bit is taken.
                self.status |= value & ISR_PENDING_N;
            }
            REQUEST => {
                self.status = value;
                self.enter(Phase::Address);
            }
            REQUEST_STOP if held & ISR_BUS_BUSY != 0 => {
                self.status = value | ISR_BUS_BUSY;
                self.enter(if matches!(self.phase(), Phase::Received) {
                    Phase::AcknowledgeAndStop
                } else {
                    Phase::Stop
                });
            }
            _ => {
                self.status = value;
                if released && value & ISR_TRANSMITTER == 0 {
                    match self.phase() {
                        Phase::ReadyToReceive => self.enter(Phase::Receive),
                        Phase::Received => self.enter(Phase::Acknowledge),
                        _ => {}
                    }
                }
            }
        }
    }

    const fn touch_data(&mut self) {
        self.status |= ISR_PENDING_N;
        self.status &= !(ISR_ARBITRATION_LOST | ISR_ADDRESSED);
    }

    const fn enabled(&self) -> bool {
        self.control & ICR_ENABLE != 0
    }

    const fn acknowledges(&self) -> bool {
        self.control & ICR_ACKNOWLEDGE != 0
    }

    const fn phase(&self) -> Phase {
        Phase::from_code(self.phase)
    }

    const fn enter(&mut self, phase: Phase) {
        self.phase = phase as u8;
        self.remaining = phase.bits() * self.bit_clocks();
    }

    /// Processor clocks per bit, 0 for the illegal divisor code.
    #[must_use]
    pub const fn bit_clocks(&self) -> u32 {
        I2C_DIVISORS[(self.clock & 0x1f) as usize] as u32
    }

    /// Lets processor clocks pass. A phase takes effect when its last bit
    /// ends. With the illegal divisor code nothing moves.
    pub fn advance(&mut self, mut clocks: u32, bus: &mut impl I2cBus) {
        while self.phase().bits() != 0 && self.bit_clocks() != 0 {
            if clocks < self.remaining {
                self.remaining -= clocks;
                return;
            }
            clocks -= self.remaining;
            self.finish(bus);
        }
    }

    /// Processor clocks until the current phase ends, `None` while none
    /// runs.
    #[must_use]
    pub const fn clocks_to_event(&self) -> Option<u32> {
        if self.phase().bits() != 0 && self.bit_clocks() != 0 {
            Some(self.remaining)
        } else {
            None
        }
    }

    fn finish(&mut self, bus: &mut impl I2cBus) {
        let mut next = Phase::Idle;
        match self.phase() {
            Phase::Idle | Phase::ReadyToReceive | Phase::Received => return,
            Phase::Address => {
                bus.start();
                let acknowledged = self.send(bus);
                if self.data & 1 != 0 {
                    self.status &= !ISR_TRANSMITTER;
                    if acknowledged {
                        next = Phase::ReadyToReceive;
                    }
                }
            }
            Phase::Send => {
                self.send(bus);
            }
            Phase::Receive => {
                self.data = bus.read();
                next = Phase::Received;
            }
            Phase::AcknowledgeAndReceive => {
                bus.acknowledge(true);
                self.data = bus.read();
                next = Phase::Received;
            }
            Phase::Acknowledge => bus.acknowledge(self.acknowledges()),
            Phase::AcknowledgeAndStop => {
                bus.acknowledge(self.acknowledges());
                self.stop(bus);
            }
            Phase::Stop => self.stop(bus),
        }
        self.status &= !ISR_PENDING_N;
        self.enter(next);
    }

    fn send(&mut self, bus: &mut impl I2cBus) -> bool {
        let acknowledged = bus.write(self.data);
        self.status = (self.status & !ISR_LAST_BIT) | u8::from(!acknowledged);
        acknowledged
    }

    fn stop(&mut self, bus: &mut impl I2cBus) {
        bus.stop();
        self.status &= !ISR_BUS_BUSY;
    }

    /// True while the interface asks for its interrupt: pending is active
    /// low.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.enabled() && self.status & ISR_PENDING_N == 0
    }
}
