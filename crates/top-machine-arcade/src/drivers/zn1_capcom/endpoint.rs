// SPDX-License-Identifier: MPL-2.0
//! Everything of the Capcom ZN-1 cabinet that is not in the common `PlayStation`
//! board: the rest of the motherboard, the game board, the EEPROM and the
//! sound section. See the notes of the [driver](super).

use alloc::{boxed::Box, vec::Vec};
use top_arcade_psx::{
    capcom::{GameBoard, Kicks, Sockets},
    motherboard::{Cabinet, Fittings, Motherboard},
    sound::Sound,
};
use top_eeprom_at28c16::Eeprom;
use top_psx::{
    ByteShift, ClockEdge, Device, Endpoint, MemoryProfile, SerialPort,
    endpoint::{Lines, Place, Window, bytes, lane},
};
use top_state::Pod;

/// Ticks of the board in one tick of the sound section: 529.2 GHz and
/// 120 MHz.
pub(super) const SOUND_STEP: u64 = super::GRID_HZ / top_arcade_psx::sound::SOUND_HZ as u64;
const _: () = assert!(SOUND_STEP * top_arcade_psx::sound::SOUND_HZ as u64 == super::GRID_HZ);

/// Ticks of the sound section in one frame of the host.
const FRAME_STEP: u64 = top_arcade_psx::sound::SOUND_HZ as u64 / super::HOST_HZ;
const _: () = assert!(FRAME_STEP * super::HOST_HZ == top_arcade_psx::sound::SOUND_HZ as u64);

const EXPANSION_1: u32 = 0x1f00_0000;
const EXPANSION_3: u32 = 0x1fa0_0000;
const EEPROM: u32 = 0x1faf_0000;
const EEPROM_END: u32 = EEPROM + top_eeprom_at28c16::SIZE as u32 - 1;

/// The tick of the sound section at tick `edge` of the board. Everything
/// before `edge` has happened in the section, and nothing after it.
pub(super) const fn sound_tick(edge: u64) -> u64 {
    edge.div_ceil(SOUND_STEP)
}

/// The byte between the serial interface and the devices on it, or the last
/// one when none is on its way.
#[derive(Clone, Copy, Pod)]
pub(super) struct Exchange {
    #[id(1)]
    moving: bool,
    #[id(2)]
    bits: ByteShift,
    /// Level of the data output of the processor.
    #[id(3)]
    data: bool,
}

impl Exchange {
    pub(super) const IDLE: Self = Self {
        moving: false,
        bits: ByteShift::new(0xff, 0),
        data: true,
    };

    pub(super) fn wait(&self) -> Option<u32> {
        self.bits.wait().filter(|_| self.moving)
    }
}

/// The motherboard and the game board around the common part.
pub struct Boards {
    pub(super) fittings: Fittings,
    pub(super) country: Box<[u8]>,
    pub(super) data: Box<[u8]>,
    pub(super) motherboard: Motherboard,
    pub(super) game: GameBoard,
    pub(super) exchange: Exchange,
    /// Level of the acknowledge line that the serial interface knows. A write
    /// to the routing register can change the line between two steps.
    pub(super) acknowledged: bool,
    pub(super) contacts: Cabinet,
    pub(super) kicks: Kicks,
    pub(super) eeprom: Eeprom,
    pub(super) sound: Sound,
    /// What the converter of the sound section held at each frame of the
    /// host, until the run hands it out.
    pub(super) held: Vec<[i16; 2]>,
    /// Serial interface 1 with nothing at its pins.
    pub(super) serial: SerialPort,
    /// Present tick of the board.
    pub(super) now: u64,
}

impl Boards {
    fn sockets(&self) -> Sockets<'_> {
        Sockets::new(&self.country, &self.data).expect("the driver checked the lengths")
    }

    /// Brings the sound section to tick `now` of the board.
    pub(super) fn settle_sound(&mut self, now: u64) {
        let target = sound_tick(now);
        let mut frame = self.sound.tick().div_ceil(FRAME_STEP) * FRAME_STEP;
        while frame < target {
            self.advance_sound(frame);
            self.held.push(self.sound.samples());
            frame += FRAME_STEP;
        }
        self.advance_sound(target);
    }

    fn advance_sound(&mut self, target: u64) {
        let ticks = target.saturating_sub(self.sound.tick());
        self.sound.advance(ticks, |_, _| {});
    }

    /// Brings every device that waits for an access to tick `now`, so that
    /// nothing depends on the time of the last access (note 7).
    pub(super) fn settle(&mut self, now: u64) {
        self.now = now;
        self.eeprom.advance(now);
        self.settle_sound(now);
    }

    fn read_byte(&mut self, physical: u32) -> u8 {
        self.motherboard
            .read(&self.fittings, &self.contacts, physical)
            .or_else(|| self.game.read(&self.sockets(), self.kicks, physical))
            .unwrap_or_else(|| match physical {
                EEPROM..=EEPROM_END => self.eeprom.read(self.now, (physical - EEPROM) as u16),
                _ => 0xff,
            })
    }

    fn write_byte(&mut self, physical: u32, value: u8, now: u64) {
        self.motherboard.write(&self.fittings, physical, value);
        if let Some(command) = self.game.write(physical, value) {
            self.settle_sound(now);
            self.sound.command(command);
        }
        if let EEPROM..=EEPROM_END = physical {
            self.eeprom.write(now, (physical - EEPROM) as u16, value);
        }
    }
}

/// Physical address of an offset in a window of the game board.
const fn physical(window: Window, offset: u32) -> Option<u32> {
    match window {
        Window::Expansion1 => Some(EXPANSION_1 + offset),
        Window::Expansion3 => Some(EXPANSION_3 + offset),
        _ => None,
    }
}

impl Endpoint for Boards {
    const MEMORIES: MemoryProfile = super::MEMORIES;

    fn wait(&self) -> Option<u32> {
        let clock = self.exchange.wait();
        match (clock, self.motherboard.wait()) {
            (Some(clock), Some(controller)) => Some(clock.min(controller)),
            (clock, controller) => clock.or(controller),
        }
    }

    fn step(&mut self, clocks: u32, now: u64) -> Option<bool> {
        self.now = now;
        self.motherboard
            .step(clocks, &self.fittings, &self.contacts);
        let exchange = &mut self.exchange;
        if exchange.moving {
            exchange.bits.step(clocks);
            while let Some(edge) = exchange.bits.edge() {
                match edge {
                    ClockEdge::Fall { data } => {
                        exchange.data = data;
                        self.motherboard.fall(&self.fittings);
                    }
                    ClockEdge::Rise => {
                        exchange.bits.sample(self.motherboard.data());
                        self.motherboard.rise(&self.fittings, exchange.data);
                    }
                }
            }
        }
        let level = self.motherboard.acknowledge();
        (core::mem::replace(&mut self.acknowledged, level) != level).then_some(level)
    }

    fn reset(&mut self, now: u64) {
        self.settle(now);
        self.motherboard = Motherboard::new();
        self.game = GameBoard::new();
        self.exchange = Exchange::IDLE;
        self.acknowledged = false;
        self.sound.reset();
        self.serial = SerialPort::new();
    }

    fn lines(&self) -> Lines {
        Lines {
            serial: self.serial.interrupt(),
            ..Lines::default()
        }
    }

    fn dma_request(&self, _: Device) -> bool {
        false
    }

    fn dma_take(&mut self, _: Device) -> u32 {
        u32::MAX
    }

    fn read(&mut self, at: Place) -> u32 {
        if at.window == Window::Serial1 {
            return self.serial.read_at(at.offset);
        }
        let Some(physical) = physical(at.window, at.offset) else {
            return u32::MAX;
        };
        if let Some(word) = self.game.read_word(&self.sockets(), self.kicks, physical) {
            return lane(word, physical);
        }
        (0..bytes(at.width)).fold(u32::MAX, |value, index| {
            let shift = index * 8;
            value & !(0xff << shift) | u32::from(self.read_byte(physical + index)) << shift
        })
    }

    fn write(&mut self, at: Place, value: u32, now: u64) {
        self.now = now;
        if at.window == Window::Serial1 {
            self.serial.write_at(at.offset, at.width, value);
        }
        let Some(physical) = physical(at.window, at.offset) else {
            return;
        };
        for index in 0..bytes(at.width) {
            self.write_byte(physical + index, (value >> (index * 8)) as u8, now);
        }
    }

    fn peek(&self, window: Window, offset: u32) -> Option<u8> {
        let physical = physical(window, offset)?;
        self.motherboard
            .read(&self.fittings, &self.contacts, physical)
            .or_else(|| self.game.read(&self.sockets(), self.kicks, physical))
            .or_else(|| match physical {
                EEPROM..=EEPROM_END => Some(self.eeprom.peek((physical - EEPROM) as u16)),
                _ => None,
            })
    }

    fn select(&mut self, _: Option<u8>) -> Option<bool> {
        None
    }

    fn byte_begins(&mut self, sent: u8, bit_clocks: u32) {
        self.exchange = Exchange {
            moving: true,
            bits: ByteShift::new(sent, bit_clocks),
            data: true,
        };
    }

    fn byte_ends(&mut self, _: u8) -> u8 {
        self.exchange.moving = false;
        self.exchange.bits.received()
    }
}
