// SPDX-License-Identifier: MPL-2.0
//! Keyboard controller \[1, section 10] (quirks 85 and 86): the data port
//! `0600h`, the status and command port `0602h`, the interrupt port `0604h`,
//! and the serial line of the keyboard.
//!
//! The keyboard is a separate part that a player can plug in or out at any
//! time ([`KeyboardPort::plug`]). It queues its bytes and sends one when the
//! controller's buffer is empty. Without a keyboard no byte arrives.
//!
//! The owner calls [`KeyboardPort::advance`] before each access and save, and
//! at [`KeyboardPort::next_event`], then copies [`KeyboardPort::interrupt`] to
//! interrupt line 1.

use top_state::{Pod, StateError};

use crate::clock::GRID_HZ;

const DATA: u16 = 0x0600;
const STATUS: u16 = 0x0602;
const INTERRUPT: u16 = 0x0604;

/// Bit 0 of the status: a byte waits in the buffer.
const FULL: u8 = 0x01;
/// Bit 0 of the interrupt port: cause when read, enable when written.
const CAUSE: u8 = 0x01;

/// Time of a byte on the line: a start bit, eight data bits, even parity and a
/// stop bit at 9600 bit/s.
const BYTE: u64 = GRID_HZ * 11 / 9_600;

/// Reset of the controller and the keyboard, on the command port.
const RESET_ALL: u8 = 0xa0;
/// Reset of the keyboard, on both ports.
const RESET: u8 = 0xa1;
/// The same on the data port only.
const RESET_DATA: u8 = 0xa2;

/// Bytes that the keyboard sends after a reset.
const ANSWER: [u8; 4] = [0xb0, 0x7f, 0xe8, 0x25];

/// Bytes that the keyboard can queue (U-4756).
const QUEUE: usize = 32;

/// A keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Keyboard {
    #[id(1)]
    queue: [u8; QUEUE],
    /// Place of the oldest byte in the queue.
    #[id(2)]
    first: u8,
    #[id(3)]
    count: u8,
    /// Last byte written to the command port.
    #[id(4)]
    last_command: u8,
}

impl Keyboard {
    /// Just plugged in, or after a reset of the board.
    pub const POWER_ON: Self = Self {
        queue: [0; QUEUE],
        first: 0,
        count: 0,
        last_command: 0,
    };

    /// A byte from the command port.
    fn command(&mut self, value: u8) {
        match value {
            RESET_ALL => self.answer(&ANSWER),
            RESET if self.last_command == RESET_ALL => self.answer(&ANSWER),
            RESET => self.answer(&ANSWER[..2]),
            _ => {}
        }
        self.last_command = value;
    }

    /// Queue the answer to a reset in place of what was there.
    fn answer(&mut self, bytes: &[u8]) {
        self.count = 0;
        self.push(bytes);
    }

    /// Queue all these bytes, or none when they do not fit.
    fn push(&mut self, bytes: &[u8]) {
        if usize::from(self.count) + bytes.len() > QUEUE {
            return;
        }
        for &byte in bytes {
            let place = usize::from(self.first) + usize::from(self.count);
            self.queue[place % QUEUE] = byte;
            self.count += 1;
        }
    }

    /// Take the oldest byte.
    fn pop(&mut self) -> Option<u8> {
        self.count = self.count.checked_sub(1)?;
        let place = usize::from(self.first) % QUEUE;
        self.first = ((place + 1) % QUEUE) as u8;
        Some(self.queue[place])
    }

    /// Check a loaded copy.
    ///
    /// # Errors
    /// When the queue is longer than it can be or starts outside its memory.
    pub fn validate(&self) -> Result<(), StateError> {
        if usize::from(self.first) < QUEUE && usize::from(self.count) <= QUEUE {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

/// Registers of the controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Registers {
    /// The byte in the buffer.
    #[id(1)]
    data: u8,
    /// The buffer has a byte that the processor did not read.
    #[id(2)]
    full: bool,
    /// Port `0604h` bit 0.
    #[id(3)]
    enabled: bool,
    /// When the byte on the line has arrived.
    #[id(4)]
    arrival: Option<u64>,
}

impl Registers {
    /// At power-on and after a reset of the board.
    pub const POWER_ON: Self = Self {
        data: 0,
        full: false,
        enabled: false,
        arrival: None,
    };
}

/// The controller and the keyboard behind it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyboardPort {
    registers: Registers,
    keyboard: Option<Keyboard>,
}

impl KeyboardPort {
    /// At power-on, without a keyboard.
    pub const POWER_ON: Self = Self {
        registers: Registers::POWER_ON,
        keyboard: None,
    };

    /// A reset of the board. A processor reset does not come here.
    pub fn reset(&mut self) {
        self.registers = Registers::POWER_ON;
        if let Some(keyboard) = &mut self.keyboard {
            *keyboard = Keyboard::POWER_ON;
        }
    }

    /// Plug a keyboard in, or take it out with None. A byte on the line is
    /// lost. A byte in the buffer stays.
    pub fn plug(&mut self, keyboard: Option<Keyboard>, now: u64) {
        self.advance(now);
        self.registers.arrival = None;
        self.keyboard = keyboard;
        self.send(now);
    }

    /// Bring the line up to this time.
    pub fn advance(&mut self, now: u64) {
        if self.registers.arrival.is_none_or(|arrival| arrival > now) {
            return;
        }
        self.registers.arrival = None;
        if let Some(byte) = self.keyboard.as_mut().and_then(Keyboard::pop) {
            self.registers.data = byte;
            self.registers.full = true;
        }
    }

    /// When the state changes next without an access.
    #[must_use]
    pub const fn next_event(&self) -> Option<u64> {
        self.registers.arrival
    }

    /// Request on interrupt line 1.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.registers.full && self.registers.enabled
    }

    /// Read a port at this time. Reading the data empties the buffer.
    pub fn read(&mut self, port: u16, now: u64) -> u8 {
        self.advance(now);
        let value = self.peek(port);
        if port == DATA {
            self.registers.full = false;
            self.send(now);
        }
        value
    }

    /// The same without the effect.
    #[must_use]
    pub const fn peek(&self, port: u16) -> u8 {
        match port {
            DATA if self.registers.full => self.registers.data,
            STATUS if self.registers.full => FULL,
            INTERRUPT if self.registers.full => CAUSE,
            DATA | STATUS | INTERRUPT => 0,
            _ => 0xff,
        }
    }

    /// Write a port at this time.
    pub fn write(&mut self, port: u16, value: u8, now: u64) {
        self.advance(now);
        match (port, value) {
            (INTERRUPT, _) => self.registers.enabled = value & CAUSE != 0,
            (STATUS, _) => {
                if matches!(value, RESET_ALL | RESET) {
                    self.registers = Registers::POWER_ON;
                }
                if let Some(keyboard) = &mut self.keyboard {
                    keyboard.command(value);
                }
            }
            (DATA, RESET | RESET_DATA) => {
                self.registers = Registers {
                    enabled: self.registers.enabled,
                    ..Registers::POWER_ON
                };
                if let Some(keyboard) = &mut self.keyboard {
                    keyboard.answer(&ANSWER);
                }
            }
            _ => {}
        }
        self.send(now);
    }

    /// Put the next byte on the line when the line and the buffer are free.
    fn send(&mut self, now: u64) {
        if self.registers.arrival.is_none() && self.can_send() {
            self.registers.arrival = Some(now + BYTE);
        }
    }

    /// The keyboard has a byte and the buffer is empty.
    fn can_send(&self) -> bool {
        !self.registers.full && self.keyboard.is_some_and(|keyboard| keyboard.count != 0)
    }

    /// Registers and keyboard, for the machine state.
    #[must_use]
    pub const fn state(&self) -> (&Registers, Option<&Keyboard>) {
        (&self.registers, self.keyboard.as_ref())
    }

    /// Take a loaded state at this time.
    ///
    /// # Errors
    /// When the state cannot be. The port does not change then.
    pub fn restore(
        &mut self,
        registers: &Registers,
        keyboard: Option<&Keyboard>,
        now: u64,
    ) -> Result<(), StateError> {
        if let Some(keyboard) = keyboard {
            keyboard.validate()?;
        }
        let loaded = Self {
            registers: *registers,
            keyboard: keyboard.copied(),
        };
        let on_time = registers
            .arrival
            .is_none_or(|arrival| arrival > now && arrival - now <= BYTE);
        if !on_time || registers.arrival.is_some() != loaded.can_send() {
            return Err(StateError::InvalidScalar);
        }
        *self = loaded;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
