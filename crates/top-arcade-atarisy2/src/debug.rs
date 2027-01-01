// SPDX-License-Identifier: MPL-2.0
//! Access for a debugger: reports of a running board, and reads and edits of
//! a stopped one. Reads here have no effect on the board.

use alloc::vec::Vec;

use top_6502::{AccessKind, DebugRegister, Direction};
use top_state::MemBlock;

use crate::{
    Board, LINE, SOUND_CYCLE,
    bus::{Hardware, line_at},
};

/// The two processors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Processor {
    /// The T-11.
    Main = 0,
    /// The 6502.
    Sound = 1,
}

/// What a debugger can address. The first space is the durable memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Space {
    Eeprom = 0,
    /// The bus of the T-11, low bytes at even addresses.
    MainBus,
    /// The bus of the 6502.
    SoundBus,
    Work,
    Palette,
    Characters,
    Objects,
    Playfield,
    SoundWork,
    /// The 64 banks that the windows at 4000 and 6000 show.
    BankedRom,
}

impl Space {
    pub const ALL: [Self; 10] = [
        Self::Eeprom,
        Self::MainBus,
        Self::SoundBus,
        Self::Work,
        Self::Palette,
        Self::Characters,
        Self::Objects,
        Self::Playfield,
        Self::SoundWork,
        Self::BankedRom,
    ];

    /// Number of bytes.
    #[must_use]
    pub const fn size(self) -> u32 {
        match self {
            Self::Eeprom | Self::Palette => 0x200,
            Self::MainBus | Self::SoundBus => 0x1_0000,
            Self::Work | Self::SoundWork => 0x1000,
            Self::Characters => 0x1800,
            Self::Objects => 0x800,
            Self::Playfield => 0x4000,
            Self::BankedRom => 0x8_0000,
        }
    }

    /// Whether [`Board::poke`] accepts the whole space.
    #[must_use]
    pub const fn is_memory(self) -> bool {
        !matches!(self, Self::MainBus | Self::SoundBus | Self::BankedRom)
    }
}

/// One data access on a bus. Instruction fetches, and the cycles whose data
/// the processor does not use, are not reported.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Access {
    pub processor: Processor,
    /// Address on the bus of the processor. Even for a word.
    pub address: u16,
    /// Where the address leads, when that is a memory with its own space.
    pub place: Option<(Space, u32)>,
    pub data: u16,
    pub word: bool,
    pub write: bool,
    /// The instruction that makes the access. `None` for an interrupt entry
    /// and for the rest of an instruction that was in progress at the start
    /// of the run.
    pub pc: Option<u16>,
    pub at: u64,
}

/// An instruction that is about to start.
#[derive(Clone, Copy, Debug)]
pub struct Instruction {
    pub processor: Processor,
    pub pc: u16,
    pub stack: u16,
    /// The word at `pc`, or the byte there for the 6502.
    pub opcode: u16,
    pub at: u64,
}

/// What [`Board::run_watched`] tells about the run.
pub trait Watch {
    /// Whether the board reports anything.
    const ACTIVE: bool;
    /// Where the run ends, exclusive. A report can lower it.
    fn end(&self) -> u64;
    /// An instruction is about to start.
    fn instruction(&mut self, instruction: &Instruction);
    /// An access happened.
    fn access(&mut self, access: &Access);
}

/// A run to a fixed end that reports nothing.
pub(crate) struct Unwatched(pub u64);

impl Watch for Unwatched {
    const ACTIVE: bool = false;
    #[inline]
    fn end(&self) -> u64 {
        self.0
    }
    fn instruction(&mut self, _: &Instruction) {}
    fn access(&mut self, _: &Access) {}
}

/// Why an edit was refused. Nothing changed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditError {
    /// No such register, or a value that does not fit.
    Invalid,
    /// The 6502 is in the middle of an instruction or held in reset.
    Busy,
}

/// The T-11 bus with a report of each data access.
struct Watched<'a, W> {
    hw: &'a mut Hardware,
    watch: &'a mut W,
    pc: Option<u16>,
    /// The next word of the instruction. A read there is an operand.
    stream: u16,
}

impl<W: Watch> Watched<'_, W> {
    fn report(
        &mut self,
        address: u16,
        place: Option<(Space, u32)>,
        data: u16,
        word: bool,
        write: bool,
    ) {
        self.watch.access(&Access {
            processor: Processor::Main,
            address,
            place,
            data,
            word,
            write,
            pc: self.pc,
            at: self.hw.main.at,
        });
    }
}

impl<W: Watch> top_t11::Bus for Watched<'_, W> {
    fn read(&mut self, address: u16) -> u16 {
        // The access can move the window that it reads.
        let place = self.hw.place(address);
        let data = self.hw.read(address);
        if self.pc.is_some() && address == self.stream {
            self.stream = address.wrapping_add(2);
        } else {
            self.report(address, place, data, true, false);
        }
        data
    }

    fn fetch(&mut self, address: u16) -> u16 {
        self.stream = address.wrapping_add(2);
        self.hw.fetch(address)
    }

    fn read_ahead(&mut self, address: u16) {
        self.hw.read_ahead(address);
    }

    fn write(&mut self, address: u16, data: u16, lanes: u16) {
        let place = self.hw.place(address);
        let place = place.filter(|(space, _)| space.is_memory());
        self.hw.write(address, data, lanes);
        let [low, high] = data.to_le_bytes();
        let up = |(space, at): (Space, u32)| (space, at + 1);
        match lanes {
            0x00ff => self.report(address, place, low.into(), false, true),
            0xff00 => self.report(address + 1, place.map(up), high.into(), false, true),
            _ => self.report(address, place, data, true, true),
        }
    }

    fn bus_clear(&mut self) {
        self.hw.bus_clear();
    }
}

impl Hardware {
    /// The memory behind an even address of the T-11.
    fn place(&self, address: u16) -> Option<(Space, u32)> {
        let offset = u32::from(address & 0x1fff);
        match address >> 12 {
            0 => Some((Space::Work, offset)),
            1 if address & 0x0c00 == 0 => Some((Space::Palette, offset & 0x1ff)),
            2 | 3 => match self.slapstic.bank() {
                0 if offset < 0x1800 => Some((Space::Characters, offset)),
                0 => Some((Space::Objects, offset - 0x1800)),
                1 => None,
                half => Some((Space::Playfield, u32::from(half & 1) << 13 | offset)),
            },
            window @ 4..=7 => {
                let bank = self.main.banks[usize::from(window >> 1 & 1)];
                Some((Space::BankedRom, u32::from(bank) << 13 | offset))
            }
            _ => None,
        }
    }

    /// The memory behind an address of the 6502.
    fn sound_place(address: u16) -> Option<(Space, u32)> {
        if address >= 0x4000 {
            return None;
        }
        match address & 0x1fff {
            offset @ 0..0x1000 => Some((Space::SoundWork, offset.into())),
            offset @ 0x1000..0x1800 => Some((Space::Eeprom, (offset & 0x1ff).into())),
            _ => None,
        }
    }

    fn memory(&self, space: Space) -> Option<&MemBlock> {
        Some(match space {
            Space::Eeprom => &self.sound.eeprom,
            Space::Work => &self.work,
            Space::Palette => &self.video.palette,
            Space::Characters => &self.video.characters,
            Space::Objects => &self.video.objects,
            Space::Playfield => &self.video.playfield,
            Space::SoundWork => &self.sound.work,
            Space::MainBus | Space::SoundBus | Space::BankedRom => return None,
        })
    }
}

impl Board {
    /// Runs the next T-11 step and returns its clocks. `None` when the watch
    /// stops the run before it.
    pub(crate) fn watch_step<W: Watch>(&mut self, watch: &mut W) -> Option<u32> {
        let at = self.hw.main.at;
        let pc = self.cpu.starts_instruction().then(|| self.cpu.pc());
        if let Some(pc) = pc {
            watch.instruction(&Instruction {
                processor: Processor::Main,
                pc,
                stack: self.cpu.registers()[6],
                opcode: self.hw.look(pc & !1),
                at,
            });
            if watch.end() <= at {
                return None;
            }
        }
        let mut bus = Watched {
            hw: &mut self.hw,
            watch,
            pc,
            stream: self.cpu.pc(),
        };
        Some(self.cpu.step(&mut bus))
    }

    /// Runs one 6502 cycle. Returns `false` when the watch stops the run
    /// before it.
    pub(crate) fn watch_sound_cycle<W: Watch>(
        &mut self,
        at: u64,
        watch: &mut W,
        origin: &mut Option<u16>,
    ) -> bool {
        let cpu = &self.hw.sound.cpu;
        let Some(cycle) = cpu.proposal() else {
            *origin = None;
            return true;
        };
        let (pc, stack) = (cpu.registers().pc, cpu.registers().s);
        match cycle.kind {
            AccessKind::Opcode => {
                *origin = Some(pc);
                watch.instruction(&Instruction {
                    processor: Processor::Sound,
                    pc,
                    stack: stack.into(),
                    opcode: self.hw.look_sound(pc).into(),
                    at,
                });
                if watch.end() <= at {
                    return false;
                }
            }
            AccessKind::DiscardedOpcode => *origin = None,
            _ => {}
        }
        let address = cycle.pin_address;
        let reported = matches!(
            cycle.kind,
            AccessKind::DataRead
                | AccessKind::DataWrite
                | AccessKind::StackPull
                | AccessKind::StackPush
                | AccessKind::Vector
        );
        // A status register answers with the chips at this tick.
        if reported && cycle.direction == Direction::Read {
            self.hw.sound.settle(at, self.hw.config.speech);
        }
        let (data, write) = match cycle.direction {
            Direction::Read => (self.hw.look_sound(address), false),
            Direction::Write(data) => (data, true),
        };
        self.hw.sound_cycle(at);
        if reported {
            watch.access(&Access {
                processor: Processor::Sound,
                address,
                place: Hardware::sound_place(address),
                data: data.into(),
                word: false,
                write,
                pc: *origin,
                at,
            });
        }
        true
    }

    /// Whether the processor is between two instructions. The T-11 always is.
    #[must_use]
    pub fn between_instructions(&self, processor: Processor) -> bool {
        processor == Processor::Main || self.hw.sound.cpu.debug_between_instructions()
    }

    /// When the processor does something next, from the cut on.
    #[must_use]
    pub const fn next_at(&self, processor: Processor) -> u64 {
        match processor {
            Processor::Main => self.hw.main.at,
            Processor::Sound => self.tick().next_multiple_of(SOUND_CYCLE),
        }
    }

    /// The line that the beam is on, and how far it is, in dots of 640.
    #[must_use]
    pub const fn beam(&self) -> (u16, u16) {
        let [low, high, ..] = (self.tick() % LINE * 640 / LINE).to_le_bytes();
        (line_at(self.tick()), u16::from_le_bytes([low, high]))
    }

    /// When the next line starts.
    #[must_use]
    pub const fn next_line(&self) -> u64 {
        (self.tick() / LINE + 1) * LINE
    }

    /// Reads a byte. `None` past the end of the space. A write-only register
    /// reads as its bus does.
    #[must_use]
    pub fn peek(&self, space: Space, address: u32) -> Option<u8> {
        if address >= space.size() {
            return None;
        }
        let at = address as usize;
        let half = |word: u16| word.to_le_bytes()[at & 1];
        let [low, high, ..] = address.to_le_bytes();
        let bus = u16::from_le_bytes([low, high]);
        match space {
            Space::MainBus => Some(half(self.hw.look(bus & !1))),
            Space::SoundBus => Some(self.hw.look_sound(bus)),
            Space::BankedRom => Some(half(self.hw.rom.banked[at / 2])),
            _ => self.hw.memory(space)?.bytes().get(at).copied(),
        }
    }

    /// Writes a byte of a memory. An address on a bus must lead to one.
    /// Returns whether it did. The picture changes from the next line, as
    /// after a write of the T-11.
    pub fn poke(&mut self, space: Space, address: u32, data: u8) -> bool {
        if address >= space.size() {
            return false;
        }
        let [low, high, ..] = address.to_le_bytes();
        let bus = u16::from_le_bytes([low, high]);
        let (space, address) = match space {
            Space::MainBus => match self.hw.place(bus & !1) {
                Some((space, at)) => (space, at | address & 1),
                None => return false,
            },
            Space::SoundBus => match Hardware::sound_place(bus) {
                Some(place) => place,
                None => return false,
            },
            _ => (space, address),
        };
        let line = line_at(self.tick());
        let at = address as usize;
        let (even, lanes) = (at & !1, 0xff << (8 * (address & 1)));
        let both = u16::from_le_bytes([data; 2]);
        let hw = &mut self.hw;
        match space {
            Space::MainBus | Space::SoundBus | Space::BankedRom => return false,
            Space::Eeprom => return hw.sound.eeprom.set(at, data),
            Space::Work => return hw.work.set(at, data),
            Space::SoundWork => return hw.sound.work.set(at, data),
            Space::Palette => {
                let [low, high, ..] = even.to_le_bytes();
                let address = u16::from_le_bytes([low, high]);
                hw.video.set_color(line, address, both, lanes);
            }
            Space::Characters => hw.video.set_character(line, even, both, lanes),
            Space::Objects => hw.video.set_object(line, even, both, lanes),
            Space::Playfield => hw.video.set_playfield(line, even, both, lanes),
        }
        true
    }

    /// Names and values of the registers. `PC` is the next instruction of
    /// the T-11, which never stops inside one.
    #[must_use]
    pub fn registers(&self, processor: Processor) -> Vec<(&'static str, u16)> {
        match processor {
            Processor::Main => {
                let values = self.cpu.registers().iter().copied();
                MAIN.into_iter()
                    .zip(values.chain([self.cpu.status().into()]))
                    .collect()
            }
            Processor::Sound => SOUND
                .into_iter()
                .map(|(name, id)| (name, self.hw.sound.cpu.debug_register(id)))
                .collect(),
        }
    }

    /// Changes a register by the name that [`Self::registers`] gives.
    ///
    /// # Errors
    /// Refuses an unknown name, a value that does not fit, an odd `SP` or
    /// `PC` of the T-11, and the 6502 between the cycles of an instruction.
    pub fn set_register(
        &mut self,
        processor: Processor,
        name: &str,
        value: u32,
    ) -> Result<(), EditError> {
        if processor == Processor::Sound {
            let (_, id) = SOUND
                .into_iter()
                .find(|(known, _)| *known == name)
                .ok_or(EditError::Invalid)?;
            return self
                .hw
                .sound
                .cpu
                .debug_poke(id, value)
                .map_err(|error| match error {
                    top_6502::DebugPokeError::Unavailable => EditError::Busy,
                    top_6502::DebugPokeError::InvalidTarget => EditError::Invalid,
                });
        }
        let index = MAIN
            .iter()
            .position(|known| *known == name)
            .ok_or(EditError::Invalid)?;
        if index == 8 {
            let status = u8::try_from(value).map_err(|_| EditError::Invalid)?;
            self.cpu.set_status(status);
            return Ok(());
        }
        let value = u16::try_from(value).map_err(|_| EditError::Invalid)?;
        if index >= 6 && value & 1 != 0 {
            return Err(EditError::Invalid);
        }
        self.cpu.set_register(index, value);
        Ok(())
    }
}

const MAIN: [&str; 9] = ["R0", "R1", "R2", "R3", "R4", "R5", "SP", "PC", "PS"];
const SOUND: [(&str, DebugRegister); 6] = [
    ("PC", DebugRegister::Pc),
    ("A", DebugRegister::A),
    ("X", DebugRegister::X),
    ("Y", DebugRegister::Y),
    ("S", DebugRegister::S),
    ("P", DebugRegister::P),
];
