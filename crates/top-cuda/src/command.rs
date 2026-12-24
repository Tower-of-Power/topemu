// SPDX-License-Identifier: MPL-2.0
//! Commands of the host.

use crate::packet::{
    DESKTOP_BUS, PSEUDO, SOURCE_I2C, SOURCE_MEMORY, SOURCE_NONE, SOURCE_PARAMETERS,
};
use crate::{Board, Cuda, Reply};

const WARM_START: u8 = 0x00;
const POLL: u8 = 0x01;
const READ_MEMORY: u8 = 0x02;
pub(crate) const GET_TIME: u8 = 0x03;
const READ_PARAMETERS: u8 = 0x07;
const WRITE_MEMORY: u8 = 0x08;
const SET_TIME: u8 = 0x09;
const POWER_OFF: u8 = 0x0A;
const SET_POWER_UP_TIME: u8 = 0x0B;
const WRITE_PARAMETERS: u8 = 0x0C;
const MONOSTABLE_RESET: u8 = 0x0D;
const RESTART: u8 = 0x11;
const FILE_SERVER: u8 = 0x13;
const SET_POLL_PERIOD: u8 = 0x14;
const GET_POLL_PERIOD: u8 = 0x16;
const SET_DEVICE_MAP: u8 = 0x19;
const GET_DEVICE_MAP: u8 = 0x1A;
const ONE_SECOND_MODE: u8 = 0x1B;
const POWER_MESSAGES: u8 = 0x21;
const I2C: u8 = 0x22;
const WAKE_UP: u8 = 0x23;
const WATCHDOG: u8 = 0x24;
const I2C_REGISTER: u8 = 0x25;
const OUTPUT_LINE: u8 = 0x26;

const ERROR_TYPE: u8 = 1;
const ERROR_COMMAND: u8 = 2;
const ERROR_SIZE: u8 = 3;
const ERROR_PARAMETER: u8 = 4;
const ERROR_I2C: u8 = 5;

impl Cuda {
    /// Runs the received command and prepares the reply. Returns the time it
    /// takes, or nothing when there is no reply.
    pub(crate) fn execute(&mut self, board: &mut impl Board) -> Option<u32> {
        let length = usize::from(self.command_length);
        // Parameters the host left out count as zero.
        self.command[length..].fill(0);
        let command = self.command[1];
        let mut clocks = 0;
        self.reply = if length < 2 {
            self.error(ERROR_SIZE)
        } else {
            match self.command[0] {
                DESKTOP_BUS => {
                    let answer = board.desktop_bus(command, &self.command[2..length]);
                    clocks = answer.clocks;
                    Self::desktop_bus_reply(command, &answer, false)
                }
                PSEUDO => match command {
                    POWER_OFF => {
                        self.power = 1;
                        return None;
                    }
                    RESTART => {
                        self.power = 2;
                        return None;
                    }
                    _ => self.pseudo(command, length, board),
                },
                _ => self.error(ERROR_TYPE),
            }
        };
        Some(clocks)
    }

    pub(crate) const fn stop_polling(&mut self) {
        self.polling.enabled = false;
        self.set_one_second_mode(0);
    }

    const fn set_one_second_mode(&mut self, mode: u8) {
        self.seconds.mode = mode;
        self.seconds.due = false;
        self.seconds.whole = true;
    }

    fn pseudo(&mut self, command: u8, length: usize, board: &mut impl Board) -> Reply {
        let mut reply = Reply::new(&[PSEUDO, 0, command]);
        let first = self.command[2];
        let word = u16::from_be_bytes([first, self.command[3]]);
        let long = u32::from_be_bytes([first, self.command[3], self.command[4], self.command[5]]);
        match command {
            WARM_START => self.stop_polling(),
            POLL => self.polling.enabled = first != 0,
            READ_MEMORY => return reply.endless(SOURCE_MEMORY, word),
            GET_TIME => reply.append(&self.seconds.now.to_be_bytes()),
            READ_PARAMETERS | WRITE_PARAMETERS if word > 0xFF => {
                return self.error(ERROR_PARAMETER);
            }
            READ_PARAMETERS => return reply.endless(SOURCE_PARAMETERS, word),
            WRITE_PARAMETERS => {
                for index in 4..length {
                    let address = usize::from(word) + index - 4;
                    self.parameters[address & 0xFF] = self.command[index];
                }
            }
            WRITE_MEMORY => {
                for index in 4..length {
                    let address = usize::from(word) + index - 4;
                    if (0x100..0x200).contains(&address) {
                        self.parameters[address & 0xFF] = self.command[index];
                    }
                }
            }
            SET_TIME => {
                self.seconds.now = long;
                self.seconds.writes = self.seconds.writes.wrapping_add(1);
            }
            SET_POWER_UP_TIME => self.seconds.alarm = long,
            FILE_SERVER => self.file_server = first != 0,
            SET_POLL_PERIOD => self.polling.period = first,
            GET_POLL_PERIOD => reply.append(&[self.polling.period]),
            SET_DEVICE_MAP => self.polling.map = word,
            GET_DEVICE_MAP => reply.append(&self.polling.map.to_be_bytes()),
            ONE_SECOND_MODE => self.set_one_second_mode(first),
            I2C => return self.i2c(reply, first, 3..length, board),
            I2C_REGISTER => {
                // Device, register, device again with the direction.
                let again = self.command[4];
                if first >> 1 != again >> 1 {
                    return self.error(ERROR_I2C);
                }
                if !(board.i2c_start(first & 0xFE) && board.i2c_write(self.command[3])) {
                    board.i2c_stop();
                    return self.error(ERROR_I2C);
                }
                if again & 1 == 1 {
                    return self.i2c(reply, again, 5..5, board);
                }
                return self.i2c_bytes(reply, SOURCE_NONE, 5..length, board);
            }
            MONOSTABLE_RESET | POWER_MESSAGES | WAKE_UP | WATCHDOG | OUTPUT_LINE => {}
            _ => return self.error(ERROR_COMMAND),
        }
        reply
    }

    fn i2c(
        &self,
        reply: Reply,
        address: u8,
        bytes: core::ops::Range<usize>,
        board: &mut impl Board,
    ) -> Reply {
        if !board.i2c_start(address) {
            board.i2c_stop();
            return self.error(ERROR_I2C);
        }
        if address & 1 == 1 {
            return self.i2c_bytes(reply, SOURCE_I2C, 0..0, board);
        }
        self.i2c_bytes(reply, SOURCE_NONE, bytes, board)
    }

    fn i2c_bytes(
        &self,
        reply: Reply,
        source: u8,
        bytes: core::ops::Range<usize>,
        board: &mut impl Board,
    ) -> Reply {
        let sent = self
            .command
            .get(bytes)
            .is_none_or(|bytes| bytes.iter().all(|&byte| board.i2c_write(byte)));
        if source == SOURCE_NONE {
            board.i2c_stop();
        }
        if sent {
            reply.endless(source, 0)
        } else {
            self.error(ERROR_I2C)
        }
    }
}
