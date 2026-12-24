// SPDX-License-Identifier: MPL-2.0
//! Word-level port interface to a 93LCx6 serial EEPROM (crate header \[15],
//! `single-source (WSdev)`). The same interface serves the internal EEPROM
//! (ports `0xBA-0xBE`) and the cartridge EEPROM of the Bandai 2001 (ports
//! `0xC4-0xC8`).
//!
//! The chip side is simplified here: an operation completes at once on the
//! byte array the caller passes. At integration this sequencer drives the
//! pin-level `top_cart::microwire` model instead, which adds the busy time
//! (U-4375).

use top_state::Pod;

use crate::model::Model;

/// EEPROM part. All are used in 16-bit word organisation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum Part {
    /// 1 kbit: internal on ASWAN, and on cartridges.
    #[default]
    C46 = 0,
    /// 2 kbit: not on any production board.
    C56 = 1,
    /// 4 kbit: not on any production board.
    C66 = 2,
    /// 8 kbit: on cartridges.
    C76 = 3,
    /// 16 kbit: internal on the colour chips, and on cartridges.
    C86 = 4,
}

impl Part {
    /// 16-bit words in the part.
    #[must_use]
    pub const fn words(self) -> u16 {
        match self {
            Self::C46 => 64,
            Self::C56 => 128,
            Self::C66 => 256,
            Self::C76 => 512,
            Self::C86 => 1024,
        }
    }

    /// Bytes in the part.
    #[must_use]
    pub const fn bytes(self) -> u32 {
        self.words() as u32 * 2
    }

    /// Address bits in the command word: 6, 8 or 10. The start bit sits two
    /// bits above them, after the 2-bit opcode.
    #[must_use]
    pub const fn address_bits(self) -> u8 {
        match self {
            Self::C46 => 6,
            Self::C56 | Self::C66 => 8,
            Self::C76 | Self::C86 => 10,
        }
    }
}

/// A decoded command word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Read(u16),
    Write(u16),
    Erase(u16),
    WriteDisable,
    WriteAll,
    EraseAll,
    WriteEnable,
}

/// Decodes the 16-bit command word: a start bit, a 2-bit opcode (01 write,
/// 10 read, 11 erase) and the address; opcode 00 selects by the two top
/// address bits (00 write disable, 01 write all, 10 erase all, 11 write
/// enable). The page's text swaps the descriptions of write all and erase
/// all; its table is followed.
///
/// Returns `None` when the start bit is not where the part expects it: what
/// the chip then sees is not documented.
#[must_use]
pub const fn decode(part: Part, word: u16) -> Option<Command> {
    let bits = part.address_bits();
    if (word >> (bits + 2)) != 1 {
        return None;
    }
    let field = word & ((1 << bits) - 1);
    let address = field & (part.words() - 1);
    Some(match (word >> bits) & 3 {
        1 => Command::Write(address),
        2 => Command::Read(address),
        3 => Command::Erase(address),
        _ => match field >> (bits - 2) {
            0 => Command::WriteDisable,
            1 => Command::WriteAll,
            2 => Command::EraseAll,
            _ => Command::WriteEnable,
        },
    })
}

/// The operation a control write starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    /// Bit 4: send the command, then read 16 data bits.
    Read,
    /// Bit 5: send the command and 16 data bits.
    Write,
    /// Bit 6: send the command only (erase, write enable and disable, erase
    /// all).
    Short,
}

/// Result of decoding a control write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlWrite {
    /// No bit of 7..4 set.
    Idle,
    /// Internal interface only, bit 7 alone: set the write protection.
    Protect,
    Start(Operation),
    /// More than one of bits 7..4, or the abort bit of the cartridge
    /// interface: nothing is sent.
    Invalid,
}

/// Decodes a write to the control port. `internal` selects the meaning of
/// bit 7: protect (internal) or abort (cartridge).
#[must_use]
pub const fn control_write(value: u8, internal: bool) -> ControlWrite {
    match value & 0xF0 {
        0x00 => ControlWrite::Idle,
        0x10 => ControlWrite::Start(Operation::Read),
        0x20 => ControlWrite::Start(Operation::Write),
        0x40 => ControlWrite::Start(Operation::Short),
        0x80 if internal => ControlWrite::Protect,
        _ => ControlWrite::Invalid,
    }
}

/// First word the internal write protection covers (byte `0x60`).
pub const PROTECTED_FROM_WORD: u16 = 0x30;

const FLAG_DONE: u8 = 0x01;
const FLAG_READY: u8 = 0x02;
const FLAG_WRITE_ENABLED: u8 = 0x40;
const FLAG_PROTECT: u8 = 0x80;

/// Port-side state of one EEPROM interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Port {
    /// Data port as read: changes only when a read completes.
    #[id(1)]
    read_data: u16,
    /// Data port as written: taken when a write starts.
    #[id(2)]
    write_data: u16,
    /// Command port.
    #[id(3)]
    command: u16,
    /// Bit 0 done, bit 1 ready, bit 6 chip write enable, bit 7 protect.
    #[id(4)]
    flags: u8,
}

impl Default for Port {
    fn default() -> Self {
        Self::new()
    }
}

impl Port {
    /// Power-on state: idle, done bit set, write protection off, and the chip
    /// not enabled for writes. `single-source (Mesen2)` (U-4375).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            read_data: 0,
            write_data: 0,
            command: 0,
            flags: FLAG_READY | FLAG_DONE,
        }
    }

    /// The state the boot ROM leaves the internal part in: enabled for
    /// writes, `single-source (Mesen2)` (U-4375), and with the owner's data
    /// protected if the cartridge does not ask otherwise.
    #[must_use]
    pub const fn after_boot(protect: bool) -> Self {
        let mut port = Self::new();
        port.flags |= FLAG_WRITE_ENABLED;
        if protect {
            port.flags |= FLAG_PROTECT;
        }
        port
    }

    /// Read of the data port.
    #[must_use]
    pub const fn read_data(&self) -> u16 {
        self.read_data
    }

    /// Write of the data port.
    pub fn write_data(&mut self, value: u16) {
        self.write_data = value;
    }

    /// Read of the command port.
    #[must_use]
    pub const fn command(&self) -> u16 {
        self.command
    }

    /// Write of the command port.
    pub fn write_command(&mut self, value: u16) {
        self.command = value;
    }

    /// Read of the status port: bit 0 done, bit 1 ready, and on the internal
    /// interface bit 7 the write protection.
    #[must_use]
    pub const fn status(&self, internal: bool) -> u8 {
        let mask = if internal {
            FLAG_DONE | FLAG_READY | FLAG_PROTECT
        } else {
            FLAG_DONE | FLAG_READY
        };
        self.flags & mask
    }

    /// The internal write protection is on. It cannot be turned off.
    #[must_use]
    pub const fn protected(&self) -> bool {
        self.flags & FLAG_PROTECT != 0
    }

    /// Whether the interface can be in this state.
    #[must_use]
    pub const fn valid(&self) -> bool {
        self.flags & !(FLAG_DONE | FLAG_READY | FLAG_WRITE_ENABLED | FLAG_PROTECT) == 0
    }

    /// Write of the control port. `memory` is the EEPROM content, two bytes
    /// per word, low byte first (`inferred`: the page says word `n` is bytes
    /// `2n` and `2n + 1` without naming the order).
    ///
    /// The control bit decides how many bits move and the command word
    /// decides the effect. A command that does not fit the control bit (for
    /// example a write command started with the read bit) is not documented
    /// and does nothing here.
    pub fn write_control(&mut self, value: u8, internal: bool, part: Part, memory: &mut [u8]) {
        match control_write(value, internal) {
            ControlWrite::Idle | ControlWrite::Invalid => {}
            ControlWrite::Protect => self.flags |= FLAG_PROTECT,
            ControlWrite::Start(operation) => {
                // The done bit reports a finished read. On the 2001 a
                // starting read does not clear it; with an operation that
                // completes at once the two interfaces read the same.
                if !matches!(operation, Operation::Read) {
                    self.flags &= !FLAG_DONE;
                }
                self.run(operation, internal, part, memory);
            }
        }
    }

    fn run(&mut self, operation: Operation, internal: bool, part: Part, memory: &mut [u8]) {
        let Some(command) = decode(part, self.command) else {
            return;
        };
        match (operation, command) {
            (Operation::Read, Command::Read(address)) => {
                self.read_data = load(memory, address);
                self.flags |= FLAG_DONE;
            }
            (Operation::Write, Command::Write(address)) => {
                self.store(internal, memory, address, self.write_data);
            }
            (Operation::Write, Command::WriteAll) => {
                for address in 0..part.words() {
                    self.store(internal, memory, address, self.write_data);
                }
            }
            (Operation::Short, Command::Erase(address)) => {
                self.store(internal, memory, address, 0xFFFF);
            }
            (Operation::Short, Command::EraseAll) => {
                for address in 0..part.words() {
                    self.store(internal, memory, address, 0xFFFF);
                }
            }
            (Operation::Short, Command::WriteEnable) => self.flags |= FLAG_WRITE_ENABLED,
            (Operation::Short, Command::WriteDisable) => self.flags &= !FLAG_WRITE_ENABLED,
            _ => {}
        }
    }

    fn store(self, internal: bool, memory: &mut [u8], address: u16, value: u16) {
        if self.flags & FLAG_WRITE_ENABLED == 0 {
            return;
        }
        if internal && self.protected() && address >= PROTECTED_FROM_WORD {
            return;
        }
        let at = usize::from(address) * 2;
        if let Some(slot) = memory.get_mut(at..at + 2) {
            slot.copy_from_slice(&value.to_le_bytes());
        }
    }
}

fn load(memory: &[u8], address: u16) -> u16 {
    let at = usize::from(address) * 2;
    memory
        .get(at..at + 2)
        .map_or(0xFFFF, |bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
}

/// Byte offsets of the console data in the internal EEPROM \[15]. The page
/// does not say which fields exist in the 128-byte part of ASWAN beyond the
/// first `0x80` bytes.
pub mod owner {
    /// Program data, writable even when protected: bytes `0x00-0x5F`.
    pub const PROGRAM_DATA: usize = 0x00;
    /// Owner name, 16 characters in the console's own character set.
    pub const NAME: usize = 0x60;
    /// Birth year, two BCD bytes, high first.
    pub const BIRTH_YEAR: usize = 0x70;
    /// Birth month, BCD.
    pub const BIRTH_MONTH: usize = 0x72;
    /// Birth day, BCD.
    pub const BIRTH_DAY: usize = 0x73;
    /// 0 unset, 1 male, 2 female.
    pub const SEX: usize = 0x74;
    /// 0 unset, 1 A, 2 B, 3 O, 4 AB.
    pub const BLOOD_TYPE: usize = 0x75;
    /// Footer bytes 6, 7 and 8 of the last cartridge started.
    pub const LAST_CARTRIDGE: usize = 0x76;
    /// Count of cartridge changes.
    pub const CARTRIDGE_CHANGES: usize = 0x7C;
    /// Count of name changes.
    pub const NAME_CHANGES: usize = 0x7D;
    /// Count of starts, 16 bits.
    pub const STARTS: usize = 0x7E;
    /// Colour consoles: footer bytes 6 to 8, kept when byte 7 is not zero.
    pub const LAST_COLOUR_CARTRIDGE: usize = 0x80;
    /// Colour consoles: bit 7 custom splash on, bit 6 high contrast, bits
    /// 1..0 volume.
    pub const SETTINGS: usize = 0x83;
    /// Colour consoles: colour index of the name on the splash.
    pub const NAME_COLOUR: usize = 0x84;
    /// Colour consoles: custom splash data, if present.
    pub const SPLASH: usize = 0x85;
}

/// Fills the content of an internal EEPROM nobody has set up yet: zeros, a
/// name, and on the colour chips the loudest volume. Every unit leaves the
/// factory with its own content; this one is the reference emulator's,
/// `single-source (Mesen2)`: `ref: Mesen2@b9fa69dd:Core/WS/WsEeprom.cpp:95-125`.
///
/// # Panics
///
/// `memory` is shorter than the part of the model.
pub fn default_owner(model: Model, memory: &mut [u8]) {
    let name: &[u8] = match model {
        Model::Aswan => b"WONDERSWAN",
        Model::Sphinx => b"WONDERSWANCOLOR",
        Model::Sphinx2 => b"SWANCRYSTAL",
    };
    memory.fill(0);
    for (slot, letter) in memory[owner::NAME..].iter_mut().zip(name) {
        // The letters of the console's character set start at 11.
        *slot = letter - b'A' + 11;
    }
    if model.is_colour() {
        memory[owner::SETTINGS] = 0x03;
    }
}
