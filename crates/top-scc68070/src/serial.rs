// SPDX-License-Identifier: MPL-2.0
//! UART and I²C interface of the SCC68070.
//!
//! # Register map
//!
//! | Address | Register | Bits |
//! |---|---|---|
//! | `2001` | I²C data `IDR` | shift register |
//! | `2003` | I²C address `IAR` | own slave address |
//! | `2005` | I²C status `ISR` | 7 master, 6 transmitter, 5 bus busy, 4 pending (active low), 3 arbitration lost, 2 addressed as slave, 1 general call, 0 last received bit |
//! | `2007` | I²C control `ICR` | 6 select, 3 enable, 2 acknowledge |
//! | `2009` | I²C clock control `ICCR` | bits 7–5 read 1 |
//! | `2011` | UART mode `UMR` | bit 5 reads 1 |
//! | `2013` | UART status `USR` | 7 break, 6 framing error, 5 parity error, 4 overrun, 3 transmitter empty, 2 transmitter ready, 0 receiver ready; bit 1 reads 1 |
//! | `2015` | UART clock select `UCSR` | bit 3 reads 1; bit 7 = 1 takes the external clock pin |
//! | `2017` | UART command `UCR` | bit 7 reads 1 |
//! | `2019` | transmit holding `UTHR` | |
//! | `201B` | receive holding `URHR` | |
//!
//! Official \[1] §14.
//!
//! # Behaviour and quirks
//!
//! 1. **I²C data access.** Any access to the data register sets the pending
//!    bit (releasing the interrupt) and clears arbitration lost and
//!    addressed as slave.
//! 2. **UART divisors.** Clock-select codes 0–7 divide by 65536, 32768,
//!    16384, 4096, 2048, 1024, 512 and 256. The standard rates (75 to 19200
//!    baud) assume a 4.9152 MHz source, so on a board with a video crystal
//!    they need the external clock pin. What feeds that pin on a CD-i board
//!    is [U-4606].
//! 3. **I²C clock base.** The 1993 specification states the oscillator
//!    divided by 4; a published register list states the oscillator divided
//!    by 2 over a programmed divisor. Not resolved ([U-4607]).
//! 4. **Not modelled yet.** Shift timing, framing and the I²C state machine
//!    are later tickets. This module stores the registers with their fixed
//!    bits. The reset values (an idle interface, an empty transmitter) and
//!    the effect of holding-register accesses on the ready flags follow the
//!    flag names; they are inferred and are replaced by the datasheet's
//!    reset table with the device tickets.
//!
//! # Known unknowns
//!
//! - [U-4606]: UART external clock source on CD-i boards.
//! - [U-4607]: I²C clock base.
//!
//! # References
//!
//! - \[1] Philips Semiconductors, *SCC68070 Product specification*, April
//!   1993, §5.13, §14.
//!
//! [U-4606]: ../../../docs/unknowns/U-4606-cdi-scc68070-uart-external-clock.md
//! [U-4607]: ../../../docs/unknowns/U-4607-cdi-scc68070-i2c-clock-base.md

use top_state::pod_struct;

use crate::map::{I2cRegister, UartRegister};

/// I²C status bits.
pub const ISR_MASTER: u8 = 0x80;
pub const ISR_TRANSMITTER: u8 = 0x40;
pub const ISR_BUS_BUSY: u8 = 0x20;
pub const ISR_PENDING_N: u8 = 0x10;
pub const ISR_ARBITRATION_LOST: u8 = 0x08;
pub const ISR_ADDRESSED: u8 = 0x04;
pub const ISR_GENERAL_CALL: u8 = 0x02;
pub const ISR_LAST_BIT: u8 = 0x01;
/// I²C control bits.
pub const ICR_SELECT: u8 = 0x40;
pub const ICR_ENABLE: u8 = 0x08;
pub const ICR_ACKNOWLEDGE: u8 = 0x04;
/// Bits of the I²C clock control register that read 1.
pub const ICCR_ONES: u8 = 0xe0;

/// UART status bits.
pub const USR_BREAK: u8 = 0x80;
pub const USR_FRAMING: u8 = 0x40;
pub const USR_PARITY: u8 = 0x20;
pub const USR_OVERRUN: u8 = 0x10;
pub const USR_TX_EMPTY: u8 = 0x08;
pub const USR_TX_READY: u8 = 0x04;
pub const USR_RX_READY: u8 = 0x01;
/// Bits that read 1.
pub const UMR_ONES: u8 = 0x20;
pub const USR_ONES: u8 = 0x02;
pub const UCSR_ONES: u8 = 0x08;
pub const UCR_ONES: u8 = 0x80;
/// `UCSR` bit 7: external clock.
pub const UCSR_EXTERNAL: u8 = 0x80;

/// Divisors of the UART clock for select codes 0–7 (quirk 2).
pub const UART_DIVISORS: [u32; 8] = [65_536, 32_768, 16_384, 4096, 2048, 1024, 512, 256];

/// I²C registers as stored.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct I2c {
    data: u8,
    address: u8,
    status: u8,
    control: u8,
    clock: u8,
}

pod_struct!(I2c {
    1 => data: u8,
    2 => address: u8,
    3 => status: u8,
    4 => control: u8,
    5 => clock: u8,
});

impl I2c {
    /// Registers after reset: nothing pending.
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            data: 0,
            address: 0,
            status: ISR_PENDING_N,
            control: 0,
            clock: 0,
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

    /// Bus read, with the side effect of quirk 1.
    pub const fn read(&mut self, register: I2cRegister) -> u8 {
        let value = self.peek(register);
        if matches!(register, I2cRegister::Data) {
            self.touch_data();
        }
        value
    }

    /// Bus write. Status is written by the state machine, which is not
    /// modelled yet (quirk 4): a write to it is stored as given.
    pub const fn write(&mut self, register: I2cRegister, value: u8) {
        match register {
            I2cRegister::Data => {
                self.data = value;
                self.touch_data();
            }
            I2cRegister::Address => self.address = value,
            I2cRegister::Status => self.status = value,
            I2cRegister::Control => self.control = value,
            I2cRegister::ClockControl => self.clock = value & !ICCR_ONES,
        }
    }

    const fn touch_data(&mut self) {
        self.status |= ISR_PENDING_N;
        self.status &= !(ISR_ARBITRATION_LOST | ISR_ADDRESSED);
    }

    /// True while the interface asks for its interrupt: pending is active
    /// low.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.control & ICR_ENABLE != 0 && self.status & ISR_PENDING_N == 0
    }
}

/// UART registers as stored.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Uart {
    mode: u8,
    status: u8,
    clock_select: u8,
    command: u8,
    transmit: u8,
    receive: u8,
}

pod_struct!(Uart {
    1 => mode: u8,
    2 => status: u8,
    3 => clock_select: u8,
    4 => command: u8,
    5 => transmit: u8,
    6 => receive: u8,
});

impl Uart {
    /// Registers after reset: transmitter idle and empty.
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            mode: 0,
            status: USR_TX_EMPTY | USR_TX_READY,
            clock_select: 0,
            command: 0,
            transmit: 0,
            receive: 0,
        }
    }

    /// Reads a register without side effects.
    #[must_use]
    pub const fn peek(&self, register: UartRegister) -> u8 {
        match register {
            UartRegister::Mode => self.mode | UMR_ONES,
            UartRegister::Status => self.status | USR_ONES,
            UartRegister::ClockSelect => self.clock_select | UCSR_ONES,
            UartRegister::Command => self.command | UCR_ONES,
            UartRegister::TransmitHolding => self.transmit,
            UartRegister::ReceiveHolding => self.receive,
        }
    }

    /// Bus read: taking the received byte clears receiver ready.
    pub const fn read(&mut self, register: UartRegister) -> u8 {
        let value = self.peek(register);
        if matches!(register, UartRegister::ReceiveHolding) {
            self.status &= !USR_RX_READY;
        }
        value
    }

    /// Bus write. The status register is read-only.
    pub const fn write(&mut self, register: UartRegister, value: u8) {
        match register {
            UartRegister::Mode => self.mode = value,
            UartRegister::Status | UartRegister::ReceiveHolding => {}
            UartRegister::ClockSelect => self.clock_select = value,
            UartRegister::Command => self.command = value,
            UartRegister::TransmitHolding => {
                self.transmit = value;
                self.status &= !(USR_TX_EMPTY | USR_TX_READY);
            }
        }
    }

    /// A byte arrives from the line.
    pub const fn receive(&mut self, value: u8) {
        if self.status & USR_RX_READY != 0 {
            self.status |= USR_OVERRUN;
        }
        self.receive = value;
        self.status |= USR_RX_READY;
    }

    /// The transmitter has sent the held byte; returns it.
    pub const fn transmitted(&mut self) -> u8 {
        self.status |= USR_TX_EMPTY | USR_TX_READY;
        self.transmit
    }

    /// True when the clock comes from the external pin.
    #[must_use]
    pub const fn external_clock(&self) -> bool {
        self.clock_select & UCSR_EXTERNAL != 0
    }

    #[must_use]
    pub const fn receiver_ready(&self) -> bool {
        self.status & USR_RX_READY != 0
    }

    #[must_use]
    pub const fn transmitter_ready(&self) -> bool {
        self.status & USR_TX_READY != 0
    }
}
