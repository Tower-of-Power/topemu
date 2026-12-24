// SPDX-License-Identifier: MPL-2.0
//! Keyboard controller \[1, section 10] (quirks 85 to 87): the data port
//! `0600h`, the status and command port `0602h`, the interrupt port `0604h`,
//! the serial line of the keyboard, and its keys.
//!
//! The keyboard is a separate part that a player can plug in or out at any
//! time ([`KeyboardPort::plug`]). It queues its bytes and sends one when the
//! controller's buffer is empty. Without a keyboard no byte arrives.
//!
//! The owner calls [`KeyboardPort::advance`] before each access and save, and
//! at [`KeyboardPort::next_event`], then copies [`KeyboardPort::interrupt`] to
//! interrupt line 1.

use top_state::{Pod, StateError};

use crate::clock::{GRID_HZ, MICROSECOND};

use keys::Held;

pub mod keys;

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

/// Commands that choose the delay before the first repeat, from this one on.
const DELAY: u8 = 0xa9;
/// The delays in milliseconds.
const DELAYS: [u16; 3] = [400, 500, 300];
/// Commands that choose the time between two repeats, from this one on.
const INTERVAL: u8 = 0xac;
/// The times in milliseconds.
const INTERVALS: [u16; 3] = [50, 30, 20];

/// First byte of a key message: press, release or repeat, with the two bits
/// below while Control or Shift is held.
const PRESS: u8 = 0xa0;
const RELEASE: u8 = 0xb0;
const REPEAT: u8 = 0xf0;
const WITH_CTRL: u8 = 0x08;
const WITH_SHIFT: u8 = 0x04;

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
    #[id(5)]
    held: Held,
    /// The key that repeats and when it does next.
    #[id(6)]
    repeat_key: u8,
    #[id(7)]
    repeat_at: Option<u64>,
    /// Milliseconds before the first repeat.
    #[id(8)]
    delay: u16,
    /// Milliseconds between two repeats.
    #[id(9)]
    interval: u16,
}

/// What a state file has where there is no keyboard.
impl Default for Keyboard {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl Keyboard {
    /// Just plugged in, or after a reset of the board.
    pub const POWER_ON: Self = Self {
        queue: [0; QUEUE],
        first: 0,
        count: 0,
        last_command: 0,
        held: Held::NONE,
        repeat_key: 0,
        repeat_at: None,
        delay: DELAYS[0],
        interval: INTERVALS[1],
    };

    /// The player holds the key with this code.
    #[must_use]
    pub fn is_held(&self, code: u8) -> bool {
        self.held.contains(code)
    }

    /// See [`KeyboardPort::press`].
    fn press(&mut self, code: u8, now: u64) -> bool {
        if self.held.contains(code) {
            return true;
        }
        // The press, and later the release.
        if !keys::is_key(code) || !self.has_room(2) {
            return false;
        }
        self.held.set(code, true);
        self.message(PRESS, code);
        if repeats(code) {
            self.repeat_key = code;
            self.repeat_at = Some(now + milliseconds(self.delay));
        }
        true
    }

    /// See [`KeyboardPort::release`].
    fn release(&mut self, code: u8) {
        if !self.held.contains(code) {
            return;
        }
        self.held.set(code, false);
        self.message(RELEASE, code);
        if self.repeat_key == code {
            self.repeat_at = None;
        }
    }

    /// The repeat that was due at this time.
    fn repeat(&mut self, due: u64) {
        if self.has_room(1) {
            self.message(REPEAT, self.repeat_key);
        }
        self.repeat_at = Some(due + milliseconds(self.interval));
    }

    /// These messages fit in the queue, and after them a release of each key
    /// held. The answer to a reset can take the place of a shorter queue.
    fn has_room(&self, messages: usize) -> bool {
        let count = usize::from(self.count).max(ANSWER.len());
        count + 2 * (messages + self.held.count()) <= QUEUE
    }

    /// Queue a key message.
    fn message(&mut self, kind: u8, code: u8) {
        let with = |key, bit| if self.held.contains(key) { bit } else { 0 };
        let flags = with(keys::CTRL, WITH_CTRL) | with(keys::SHIFT, WITH_SHIFT);
        self.push(&[kind | flags, code]);
    }

    /// A byte from the command port.
    fn command(&mut self, value: u8) {
        if matches!(value, RESET_ALL | RESET) {
            self.repeat_at = None;
            self.delay = Self::POWER_ON.delay;
            self.interval = Self::POWER_ON.interval;
        }
        match value {
            DELAY..INTERVAL => self.delay = DELAYS[usize::from(value - DELAY)],
            INTERVAL..=0xae => self.interval = INTERVALS[usize::from(value - INTERVAL)],
            RESET_ALL => self.answer(&ANSWER),
            RESET if self.last_command == RESET_ALL => self.answer(&ANSWER),
            RESET => self.answer(&ANSWER[..2]),
            _ => {}
        }
        self.last_command = value;
    }

    /// Queue the answer to a reset in place of what was there, then the keys
    /// that are held while there is room for their releases too.
    fn answer(&mut self, bytes: &[u8]) {
        self.count = 0;
        self.push(bytes);
        for code in self.held.codes() {
            if self.has_room(1) {
                self.push(&[PRESS, code]);
            }
        }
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
    /// When the queue starts outside its memory or has no room for the releases
    /// of the keys held, or when a key, a repeat or its times cannot be.
    pub fn validate(&self, now: u64) -> Result<(), StateError> {
        let queue = usize::from(self.first) < QUEUE && self.has_room(0);
        let times = DELAYS.contains(&self.delay) && INTERVALS.contains(&self.interval);
        let repeat = self.repeat_at.is_none_or(|at| {
            repeats(self.repeat_key)
                && self.held.contains(self.repeat_key)
                && at > now
                && at - now <= milliseconds(DELAYS[1])
        });
        if queue && times && repeat && self.held.is_valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

/// A held key with this code repeats.
const fn repeats(code: u8) -> bool {
    !matches!(code, keys::CTRL | keys::SHIFT | keys::ALT)
}

const fn milliseconds(count: u16) -> u64 {
    count as u64 * 1_000 * MICROSECOND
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

    /// A reset of the board. The player goes on holding the keys. A processor
    /// reset does not come here.
    pub fn reset(&mut self) {
        self.registers = Registers::POWER_ON;
        if let Some(keyboard) = &mut self.keyboard {
            *keyboard = Keyboard {
                held: keyboard.held,
                ..Keyboard::POWER_ON
            };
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

    /// The player presses the key with this code. False when the queue is full
    /// or there is no such key or no keyboard: the key is not held then.
    pub fn press(&mut self, code: u8, now: u64) -> bool {
        self.advance(now);
        let Some(keyboard) = &mut self.keyboard else {
            return false;
        };
        let held = keyboard.press(code, now);
        self.send(now);
        held
    }

    /// The player releases the key with this code.
    pub fn release(&mut self, code: u8, now: u64) {
        self.advance(now);
        if let Some(keyboard) = &mut self.keyboard {
            keyboard.release(code);
        }
        self.send(now);
    }

    /// Bring the line and the repeats up to this time.
    pub fn advance(&mut self, now: u64) {
        while let Some(next) = self.next_event().filter(|&next| next <= now) {
            if self.registers.arrival == Some(next) {
                self.arrive();
            } else if let Some(keyboard) = &mut self.keyboard {
                keyboard.repeat(next);
                self.send(next);
            }
        }
    }

    /// The byte on the line is in the buffer.
    fn arrive(&mut self) {
        self.registers.arrival = None;
        if let Some(byte) = self.keyboard.as_mut().and_then(Keyboard::pop) {
            self.registers.data = byte;
            self.registers.full = true;
        }
    }

    /// When the state changes next without an access.
    #[must_use]
    pub fn next_event(&self) -> Option<u64> {
        let repeat = self.keyboard.and_then(|keyboard| keyboard.repeat_at);
        self.registers.arrival.into_iter().chain(repeat).min()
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

    /// A loaded state at this time.
    ///
    /// # Errors
    /// When the state cannot be.
    pub fn from_state(
        registers: &Registers,
        keyboard: Option<&Keyboard>,
        now: u64,
    ) -> Result<Self, StateError> {
        if let Some(keyboard) = keyboard {
            keyboard.validate(now)?;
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
        Ok(loaded)
    }

    /// Take a loaded state at this time.
    ///
    /// # Errors
    /// Those of [`Self::from_state`]. The port does not change then.
    pub fn restore(
        &mut self,
        registers: &Registers,
        keyboard: Option<&Keyboard>,
        now: u64,
    ) -> Result<(), StateError> {
        *self = Self::from_state(registers, keyboard, now)?;
        Ok(())
    }
}

#[cfg(test)]
mod key_tests;
#[cfg(test)]
mod tests;
