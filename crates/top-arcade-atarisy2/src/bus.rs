// SPDX-License-Identifier: MPL-2.0
//! The T-11 side: address decoder, ROM windows, interrupt latches, ADC and
//! the two latches between the processors (lib.rs, main map).

use alloc::boxed::Box;

use top_slapstic::Slapstic;
use top_state::{MemBlock, Pod};

use crate::{
    Config, HEIGHT, Inputs, LINE, LINES, T11_CLOCK, sound::Sound, state::ram, video::Video,
};

/// Interrupt latches, by request line of the T-11.
pub(crate) const COMMAND_READ: u8 = 1;
pub(crate) const RESPONSE_WRITTEN: u8 = 2;
const SCANLINE: u8 = 4;
const VBLANK: u8 = 8;

/// 10 MHz divided by 4,096 and by 256: 9.54 Hz.
pub(crate) const WATCHDOG: u64 = 1_048_576 * T11_CLOCK;
/// Eight bits of eight clocks at 625 kHz.
pub(crate) const CONVERSION: u64 = 64 * 8064;

const SELF_TEST: u16 = 0x8000;
const LOW: u16 = 0x00ff;

/// The registers on the T-11 bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Main {
    /// The public cut: every event before this tick has happened.
    #[id(1)]
    pub(crate) tick: u64,
    /// Start of the next instruction.
    #[id(2)]
    pub(crate) at: u64,
    /// When the watchdog resets the board.
    #[id(3)]
    pub(crate) watchdog: u64,
    /// End of the last conversion that was started, and its result.
    #[id(4)]
    pub(crate) converted_at: u64,
    #[id(5)]
    converting: u8,
    #[id(6)]
    converted: u8,
    #[id(7)]
    pub(crate) banks: [u8; 2],
    #[id(8)]
    pub(crate) enables: u8,
    #[id(9)]
    pub(crate) requests: u8,
    #[id(10)]
    pub(crate) command: u8,
    #[id(11)]
    pub(crate) command_pending: bool,
    #[id(12)]
    pub(crate) response: u8,
    #[id(13)]
    pub(crate) response_pending: bool,
}

impl Main {
    pub(crate) const fn new() -> Self {
        Self {
            tick: 0,
            at: 0,
            watchdog: WATCHDOG,
            converted_at: 0,
            converting: 0,
            converted: 0,
            banks: [0; 2],
            enables: 0,
            requests: 0,
            command: 0,
            command_pending: false,
            response: 0,
            response_pending: false,
        }
    }

    /// Clocks the enable bit of a source into its latch.
    pub(crate) fn latch(&mut self, source: u8) {
        self.requests = self.requests & !source | self.enables & source;
    }

    /// The result that the converter holds.
    const fn conversion(&self, at: u64) -> u8 {
        if self.converted_at <= at {
            self.converting
        } else {
            self.converted
        }
    }

    fn end_conversion(&mut self, at: u64) {
        self.converted = self.conversion(at);
    }
}

pub(crate) struct Rom {
    pub program: Box<[u16]>,
    pub banked: Box<[u16]>,
    pub sound: Box<[u8]>,
}

/// Everything except the T-11.
pub(crate) struct Hardware {
    pub config: Config,
    pub rom: Rom,
    pub main: Main,
    pub inputs: Inputs,
    pub work: MemBlock,
    pub slapstic: Slapstic,
    pub video: Video,
    pub sound: Sound,
}

/// The bank a write selects. Two bits arrive inverted and the order of the
/// address lines is changed.
pub(crate) fn bank(data: u16) -> u8 {
    let lines = data >> 10;
    (lines & 0x30 | (!lines & 3) << 2 | lines >> 2 & 3).to_le_bytes()[0]
}

pub(crate) fn merge(old: u16, data: u16, lanes: u16) -> u16 {
    old & !lanes | data & lanes
}

pub(crate) fn word(bytes: &[u8], index: usize) -> u16 {
    u16::from_le_bytes([bytes[index * 2], bytes[index * 2 + 1]])
}

/// Writes one or both bytes of the word at an even offset.
pub(crate) fn store(block: &mut MemBlock, at: usize, data: u16, lanes: u16) {
    let [low, high] = data.to_le_bytes();
    assert!(match lanes {
        LOW => block.set(at, low),
        0xff00 => block.set(at + 1, high),
        _ => block.write(at, &[low, high]),
    });
}

pub(crate) const fn line_at(tick: u64) -> u16 {
    let [low, high, ..] = (tick / LINE % LINES).to_le_bytes();
    u16::from_le_bytes([low, high])
}

impl Hardware {
    pub(crate) fn work_ram() -> MemBlock {
        ram(1, 1, 0x1000)
    }

    /// The beam enters a line.
    pub(crate) fn begin_line(&mut self, line: u16) {
        self.video.begin_line(line);
        if line % 64 == 0 {
            self.main.latch(SCANLINE);
        }
        if usize::from(line) == HEIGHT {
            self.main.latch(VBLANK);
        }
    }

    fn register(&self, address: u16) -> u16 {
        match address & 0x0c00 {
            0 => word(self.video.palette.bytes(), usize::from(address >> 1 & 0xff)),
            0x0400 if address & 0x0380 == 0 => {
                0xff00 | u16::from(self.main.conversion(self.main.at))
            }
            0x0800 => {
                self.inputs.switches & !0x30
                    | u16::from(self.main.response_pending) << 4
                    | u16::from(self.main.command_pending) << 5
            }
            0x0c00 => 0xff00 | u16::from(self.main.response),
            _ => 0xffff,
        }
    }

    /// What the read of a register changes.
    fn register_was_read(&mut self, address: u16) {
        match address & 0x0c00 {
            0x0400 if address & 0x0380 == 0 => self.main.end_conversion(self.main.at),
            0x0c00 => {
                self.main.requests &= !RESPONSE_WRITTEN;
                self.main.response_pending = false;
            }
            _ => {}
        }
    }

    fn set_register(&mut self, address: u16, data: u16, lanes: u16) {
        let at = self.main.at;
        let low = lanes & LOW != 0;
        match address & 0x0c00 {
            0 => self.video.set_color(line_at(at), address, data, lanes),
            0x0400 => self.set_control(address, data, lanes),
            0x0800 if low => self.main.watchdog = at + WATCHDOG,
            _ => {}
        }
    }

    fn set_control(&mut self, address: u16, data: u16, lanes: u16) {
        let at = self.main.at;
        let low = lanes & LOW != 0;
        let byte = data.to_le_bytes()[0];
        match address >> 7 & 7 {
            0 => self.main.banks[usize::from(address >> 1 & 1)] = bank(data),
            1 if low => {
                self.main.end_conversion(at);
                let channel = usize::from(address >> 1 & 7);
                let inputs = &self.inputs.analog;
                self.main.converting = inputs.as_slice().get(channel).copied().unwrap_or(0xff);
                self.main.converted_at = at + CONVERSION;
            }
            3 if low => match address >> 5 & 3 {
                0 => self.main.requests &= !COMMAND_READ,
                1 => self.reset_sound(at, byte & 1 != 0),
                2 => self.main.requests &= !SCANLINE,
                _ => self.main.requests &= !VBLANK,
            },
            4 if low => self.main.enables = byte & 0x0f,
            5 if low => {
                self.main.command = byte;
                self.main.command_pending = true;
            }
            6 => self.video.set_x_scroll(line_at(at), data, lanes),
            7 => self.video.set_y_scroll(line_at(at), data, lanes),
            _ => {}
        }
    }

    /// The word that answers at an even address. It changes nothing.
    #[inline]
    pub(crate) fn look(&self, address: u16) -> u16 {
        let offset = usize::from(address & 0x1fff);
        match address >> 12 {
            0 => word(self.work.bytes(), offset / 2),
            1 => self.register(address),
            2 | 3 => match self.slapstic.bank() {
                0 if offset < 0x1800 => word(self.video.characters.bytes(), offset / 2),
                0 => word(self.video.objects.bytes(), (offset - 0x1800) / 2),
                1 => 0xffff,
                half => word(
                    self.video.playfield.bytes(),
                    (usize::from(half & 1) << 12) | (offset / 2),
                ),
            },
            window @ 4..=7 => {
                let bank = self.main.banks[usize::from(window >> 1 & 1)];
                self.rom.banked[(usize::from(bank) << 12) | (offset / 2)]
            }
            _ => self.rom.program[usize::from(address & 0x7fff) / 2],
        }
    }

    /// The selftest switch also reaches the sound side.
    pub(crate) const fn self_test(&self) -> bool {
        self.inputs.switches & SELF_TEST == 0
    }
}

impl top_t11::Bus for Hardware {
    #[inline]
    fn read(&mut self, address: u16) -> u16 {
        let data = self.look(address);
        if address >> 12 == 1 {
            self.register_was_read(address);
        }
        self.slapstic.access(address >> 1, address & 0x8000 != 0);
        data
    }

    fn write(&mut self, address: u16, data: u16, lanes: u16) {
        let offset = usize::from(address & 0x1fff);
        match address >> 12 {
            0 => store(&mut self.work, offset, data, lanes),
            1 => self.set_register(address, data, lanes),
            2 | 3 => {
                let line = line_at(self.main.at);
                match self.slapstic.bank() {
                    0 if offset < 0x1800 => self.video.set_character(line, offset, data, lanes),
                    0 => self.video.set_object(line, offset - 0x1800, data, lanes),
                    1 => {}
                    half => self.video.set_playfield(
                        line,
                        usize::from(half & 1) << 13 | offset,
                        data,
                        lanes,
                    ),
                }
            }
            _ => {}
        }
        self.slapstic.access(address >> 1, address & 0x8000 != 0);
    }
}
