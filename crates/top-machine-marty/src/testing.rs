// SPDX-License-Identifier: MPL-2.0
//! A console with firmware made of zeros and a program of a test, and a taker
//! that writes everything down.

use alloc::{vec, vec::Vec};

use top_marty::firmware::Part;
use top_marty::map::Location;
use top_marty::memory::{Battery, Memory, Roms, Windows};
use top_marty::pad::{Buttons, Unit};
use top_marty::rtc::Start;
use top_marty::system::blank_serial_rom;
use top_marty::video::crtc::Raster;
use top_marty::video::output::Colour;
use top_state::file::{FillProfile, PowerOn};
use top_time::civil::CivilTime;

use crate::board::{Launch, Sink};

/// Memories that start at zero.
pub const ZEROS: PowerOn = PowerOn {
    seed: 0,
    profile: FillProfile::Zeros,
};

/// Segment of the program, in the window at the end of the first megabyte.
pub const SEGMENT: u16 = 0xf800;
/// Place of that segment in the system ROM.
const PLACE: usize = 0x3_8000;

/// Code for real mode.
#[derive(Default)]
pub struct Code(pub Vec<u8>);

impl Code {
    pub fn bytes(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.extend_from_slice(bytes);
        self
    }

    /// MOV DX, port; MOV AL, value; OUT DX, AL
    pub fn out(&mut self, port: u16, value: u8) -> &mut Self {
        let [low, high] = port.to_le_bytes();
        self.bytes(&[0xba, low, high, 0xb0, value, 0xee])
    }

    /// MOV DX, port; IN AL, DX
    pub fn input(&mut self, port: u16) -> &mut Self {
        let [low, high] = port.to_le_bytes();
        self.bytes(&[0xba, low, high, 0xec])
    }

    /// MOV WORD [address], value
    pub fn store(&mut self, address: u16, value: u16) -> &mut Self {
        let ([a0, a1], [v0, v1]) = (address.to_le_bytes(), value.to_le_bytes());
        self.bytes(&[0xc7, 0x06, a0, a1, v0, v1])
    }

    /// INC WORD [address]
    pub fn increment(&mut self, address: u16) -> &mut Self {
        let [low, high] = address.to_le_bytes();
        self.bytes(&[0xff, 0x06, low, high])
    }

    /// Set the vector of an interrupt to an offset in the segment.
    pub fn vector(&mut self, vector: u8, offset: u16) -> &mut Self {
        let entry = 4 * u16::from(vector);
        self.store(entry, offset).store(entry + 2, SEGMENT)
    }

    /// CLI; XOR AX, AX; MOV SS, AX; MOV SP, 7000h; MOV DS, AX
    pub fn start(&mut self) -> &mut Self {
        self.bytes(&[0xfa, 0x31, 0xc0, 0x8e, 0xd0, 0xbc, 0x00, 0x70, 0x8e, 0xd8])
    }

    /// Set both interrupt controllers up, with vectors from 40h and 48h on and
    /// the lines open whose bits are zero in the masks.
    pub fn controllers(&mut self, masks: [u8; 2]) -> &mut Self {
        for (port, vector, cascade, mask) in
            [(0x00, 0x40, 0x80, masks[0]), (0x10, 0x48, 0x07, masks[1])]
        {
            self.out(port, 0x11);
            for value in [vector, cascade, 0x01, mask] {
                self.out(port + 2, value);
            }
        }
        self
    }

    /// MOV CX, count; L: OUT 6Ch, AL; LOOP L. Takes at least as many
    /// microseconds.
    pub fn pause(&mut self, count: u8) -> &mut Self {
        self.bytes(&[0xb9, count, 0x00, 0xe6, 0x6c, 0xe2, 0xfc])
    }

    /// Write a register of the display controller.
    pub fn crtc(&mut self, register: u8, value: u16) -> &mut Self {
        let [low, high] = value.to_le_bytes();
        self.out(0x0440, register)
            .out(0x0442, low)
            .out(0x0443, high)
    }

    /// STI; then HLT for ever, with the interrupts between.
    pub fn wait_for_ever(&mut self) -> &mut Self {
        self.bytes(&[0xfb, 0xf4, 0xeb, 0xfd])
    }
}

/// A console that starts pieces of code at offset 0 of [`SEGMENT`]; each piece
/// has its offset.
pub fn launch(pieces: &[(usize, &Code)]) -> Launch {
    launch_model(crate::Model::Console, pieces)
}

pub fn launch_model(model: crate::Model, pieces: &[(usize, &Code)]) -> Launch {
    let mut system = vec![0; Part::System.size()];
    // JMP F800:0000
    system[0x3_fff0..0x3_fff5].copy_from_slice(&[0xea, 0, 0, 0x00, 0xf8]);
    for (offset, Code(code)) in pieces {
        system[PLACE + offset..][..code.len()].copy_from_slice(code);
    }
    let empty = vec![0; Part::Os.size()];
    let roms = Roms::for_model(model, |part| match part {
        Part::System => Some(&system[..]),
        part => Some(&empty[..part.size()]),
    });
    Launch {
        ram: crate::RamSize::default(),
        roms: roms.unwrap_or_else(|part| panic!("{part:?}")),
        serial_rom: blank_serial_rom(),
        battery: Battery::default(),
        clock: Start::Date(CivilTime::Y2000),
        floppy: None,
        units: [Unit::Console(Buttons::NONE), Unit::Empty],
        power: ZEROS,
        enhancements: crate::Enhancements::STOCK,
    }
}

/// The registers of a picture in a 15 kHz mode: two layers of 256 by 200 pixels
/// of 16 colours, in lines of 1820 clocks. The last one starts it.
pub const PICTURE: [(u8, u16); 20] = [
    (0x00, 134),
    (0x04, 1819),
    (0x05, 6),
    (0x08, 524),
    (0x09, 300),
    (0x0a, 556),
    (0x0b, 300),
    (0x0c, 556),
    (0x0d, 60),
    (0x0e, 460),
    (0x0f, 60),
    (0x10, 460),
    (0x12, 300),
    (0x14, 0x20),
    (0x16, 300),
    (0x18, 0x20),
    (0x1b, 0),
    (0x1d, 0),
    (0x1e, 0),
    (0x1c, 0x8030),
];
/// The ports that turn both layers on, layer 0 in front, with the palette of
/// layer 1 at the palette ports.
pub const LAYERS: [(u16, u8); 5] = [
    (0x0448, 0),
    (0x044a, 0x15),
    (0x0448, 1),
    (0x044a, 0x20),
    (0xfda0, 0x0f),
];

/// Main memory needs no windows.
struct Closed;

impl Windows for Closed {
    fn read(&mut self, _: Location, _: bool) -> u16 {
        panic!("not main memory")
    }

    fn write(&mut self, _: Location, _: u16, _: bool) {
        panic!("not main memory")
    }
}

/// A word of main memory.
pub fn peek(memory: &Memory, address: u32) -> u16 {
    memory.read(address, true, &mut Closed)
}

/// Everything that a run gave.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Log {
    /// Fields that ended before the strip, its line, its first clock, colours.
    pub strips: Vec<(usize, u32, u32, Vec<Colour>)>,
    pub fields: Vec<u64>,
    pub pairs: Vec<(u64, [i16; 2])>,
}

impl Sink for Log {
    fn strip(&mut self, raster: Raster, clock: u32, colours: &[Colour]) {
        let field = self.fields.len();
        // Line 3 is the first that starts in a field, see `PICTURE`.
        let number = u32::from(raster.line) + 3;
        self.strips.push((field, number, clock, colours.to_vec()));
    }

    fn field(&mut self, time: u64) {
        self.fields.push(time);
    }

    fn sound(&mut self, time: u64, pair: [i16; 2]) {
        self.pairs.push((time, pair));
    }
}
