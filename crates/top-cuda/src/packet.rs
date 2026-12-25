// SPDX-License-Identifier: MPL-2.0
//! Packets to the host.

use crate::command::GET_TIME;
use crate::{
    Answer, Board, Cuda, Reply, STATUS_NO_ANSWER, STATUS_POLLED, STATUS_RESPONSE, STATUS_SERVICE,
    VERSION,
};

pub(crate) const DESKTOP_BUS: u8 = 0;
pub(crate) const PSEUDO: u8 = 1;
const ERROR: u8 = 2;
const TICK: u8 = 3;

/// The answer ends with its bytes.
pub(crate) const SOURCE_NONE: u8 = 0;
/// The answer continues with the parameter memory, which wraps.
pub(crate) const SOURCE_PARAMETERS: u8 = 1;
/// The answer continues with the memory of the controller.
pub(crate) const SOURCE_MEMORY: u8 = 2;
/// The answer continues with bytes from the I²C wires.
pub(crate) const SOURCE_I2C: u8 = 3;
/// Number of sources.
pub(crate) const SOURCES: u8 = 4;

const TALK_REGISTER_0: u8 = 0x0C;

impl Reply {
    pub(crate) const EMPTY: Self = Self {
        bytes: [0; 16],
        length: 0,
        sent: 0,
        source: SOURCE_NONE,
        address: 0,
    };

    pub(crate) fn new(bytes: &[u8]) -> Self {
        let mut reply = Self::EMPTY;
        reply.append(bytes);
        reply
    }

    pub(crate) fn append(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if let Some(place) = self.bytes.get_mut(usize::from(self.length)) {
                *place = byte;
                self.length += 1;
            }
        }
    }

    pub(crate) const fn endless(mut self, source: u8, address: u16) -> Self {
        self.source = source;
        self.address = address;
        self
    }
}

impl Cuda {
    pub(crate) const fn reply_is_complete(&self) -> bool {
        self.reply.source == SOURCE_NONE && self.reply.sent >= self.reply.length
    }

    pub(crate) fn next_byte(&mut self, board: &mut impl Board) -> u8 {
        let sent = self.reply.sent;
        if sent < self.reply.length {
            self.reply.sent += 1;
            return self.reply.bytes[usize::from(sent)];
        }
        self.reply.sent = self.reply.length + 1;
        let address = self.reply.address;
        self.reply.address = address.wrapping_add(1);
        match self.reply.source {
            SOURCE_PARAMETERS => self.parameters[usize::from(address & 0xFF)],
            SOURCE_MEMORY => self.memory(address),
            SOURCE_I2C => board.i2c_read(),
            _ => 0,
        }
    }

    /// The address space of the controller, quirk 3.
    fn memory(&self, address: u16) -> u8 {
        match address {
            0x00AB..=0x00AE => self.seconds.now.to_be_bytes()[usize::from(address - 0x00AB)],
            0x0100..=0x01FF => self.parameters[usize::from(address & 0xFF)],
            0x0F02 => 0x19,
            0x0F03..=0x0F06 => {
                let index = usize::from(address - 0x0F03);
                VERSION[index / 2].to_be_bytes()[index & 1]
            }
            _ => 0,
        }
    }

    pub(crate) fn error(&self, code: u8) -> Reply {
        Reply::new(&[ERROR, code, self.command[0], self.command[1]])
    }

    pub(crate) fn desktop_bus_reply(command: u8, answer: &Answer, polled: bool) -> Reply {
        let mut status = STATUS_RESPONSE;
        if answer.service {
            status |= STATUS_SERVICE;
        }
        if polled {
            status |= STATUS_POLLED;
        }
        // Only a Talk expects an answer.
        if answer.length == 0 && command & TALK_REGISTER_0 == TALK_REGISTER_0 {
            status |= STATUS_NO_ANSWER;
        }
        let mut reply = Reply::new(&[DESKTOP_BUS, status, command]);
        reply.append(&answer.data[..usize::from(answer.length.min(8))]);
        reply
    }

    /// The packet of a second, quirk 6.
    pub(crate) fn tick_packet(&mut self) {
        let seconds = &mut self.seconds;
        let whole = seconds.whole || seconds.now % 4 == 0;
        seconds.due = false;
        seconds.whole = false;
        self.reply = match seconds.mode {
            3 if !whole => Reply::new(&[TICK]),
            2 if !whole => Reply::new(&[PSEUDO, 0, GET_TIME]),
            _ => {
                let mut reply = Reply::new(&[PSEUDO, 0, GET_TIME]);
                reply.append(&seconds.now.to_be_bytes());
                reply
            }
        };
    }

    /// One poll of the desktop bus, quirk 5: its duration and whether there
    /// is a packet.
    pub(crate) fn poll(&mut self, board: &mut impl Board) -> (u32, bool) {
        let command = self.polling.address << 4 | TALK_REGISTER_0;
        let answer = board.desktop_bus(command, &[]);
        if answer.length > 0 {
            self.reply = Self::desktop_bus_reply(command, &answer, true);
        } else if answer.service {
            let map = match self.polling.map {
                0 => 0xFFFE,
                map => map,
            };
            for _ in 0..16 {
                self.polling.address = (self.polling.address + 1) & 15;
                if map >> self.polling.address & 1 == 1 {
                    break;
                }
            }
        }
        (answer.clocks, answer.length > 0)
    }
}
