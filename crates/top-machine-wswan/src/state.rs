// SPDX-License-Identifier: MPL-2.0
//! Saved state: launch identity, one scalar instance per unit on the paths
//! of ADR-0051 §3, and their validation.

use sha2::{Digest, Sha256};
use top_state::{
    MachineIdentity, MemBlock, Pod, Put, StateError, Stateful,
    file::{
        self, FileMachine, FillProfile, Identity, IdentityField, Medium, PowerOn, Schema, Visitor,
    },
};
use top_time::Time;
use top_v30mz::Cpu;
use top_wswan::{
    MACHINE_TAG,
    cart::Mapper,
    dma,
    flash::Flash,
    irq::Controller,
    karnak::Karnak,
    keys::Held,
    model::Model,
    rtc::Interface,
    serial, sound,
    system::{SystemControl, SystemControl2},
    timer::{Control, Timer},
    timing,
    video::beam,
};

use crate::{
    BEHAVIOUR_EPOCH, Cartridge,
    board::{BOARD_PATH, Board, CodeWindow, EEPROM_PATH, SOC_PORTS, VIDEO_PATH},
    cartridge::{FLASH_PATH, Latches, MapperState, SAVE_PATH},
    machine::{Machine, TICKS_PER_CLOCK, chip},
    run::valid_cut,
};

const CPU_PATH: [u8; 4] = [1, 0, 0, 0];
const SOUND_PATH: [u8; 4] = [3, 0, 0, 0];
const INTERRUPT_PATH: [u8; 4] = [4, 0, 0, 0];
const KEY_PATH: [u8; 4] = [5, 0, 0, 0];
const SERIAL_PATH: [u8; 4] = [6, 0, 0, 0];
const MAPPER_PATH: [u8; 4] = [8, 0, 0, 0];
const CLOCK_PATH: [u8; 4] = [8, 2, 0, 0];

const BOARD_CHUNK: [u8; 4] = *b"WSBD";
const BOARD_VERSION: u16 = 2;
const MAPPER_VERSION: u16 = 2;
const CLOCK_VERSION: u16 = 2;
const POSITIONAL_REVISION: u16 = 1;
const WIRING: &[u8] = b"WonderSwan system chip with V30MZ; cartridge and boot ROM on the bus";

/// Every memory starts at zero, whatever the host's fill choice.
const POWER: PowerOn = PowerOn {
    seed: 0,
    profile: FillProfile::Zeros,
};

/// More clocks than any step takes. The longest one is a segment full of
/// prefixes, 65,536 bytes from a slow 8-bit ROM.
const LONGEST_STEP: u32 = 0x8_0000;

/// Launch inputs a state must agree with.
#[derive(Clone)]
pub struct Parameters {
    model: Model,
    /// The boot ROM, or no bytes, and the cartridge ROM.
    media: [([u8; 32], u64); 2],
    /// What is on the cartridge board ([`board_bytes`]).
    cartridge: [u8; 9],
    tables: u64,
    fingerprint: [u8; 16],
}

/// Mapper; bytes of save RAM; EEPROM part plus one, or zero; clock chip;
/// flash and its protected sectors.
fn board_bytes(cartridge: &Cartridge) -> [u8; 9] {
    let ram = (cartridge.save.len() as u32).to_be_bytes();
    let part = cartridge
        .eeprom
        .as_ref()
        .map_or(0, |(part, _)| *part as u8 + 1);
    let flash = cartridge.flash.as_ref();
    let sectors = flash
        .map_or(0xFFFF, |(flash, _)| flash.protected)
        .to_be_bytes();
    [
        cartridge.mapper as u8,
        ram[0],
        ram[1],
        ram[2],
        ram[3],
        part,
        u8::from(cartridge.rtc.clock.is_some()) | u8::from(flash.is_some()) << 1,
        sectors[0],
        sectors[1],
    ]
}

impl Parameters {
    pub(crate) fn new(model: Model, cartridge: &Cartridge, boot_rom: Option<&[u8]>) -> Self {
        let media = [boot_rom, Some(cartridge.image())].map(|image| {
            image.map_or(([0; 32], 0), |bytes| {
                (Sha256::digest(bytes).into(), bytes.len() as u64)
            })
        });
        let cartridge = board_bytes(cartridge);
        let tables = Machine::resource_table().fingerprint();
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update([model as u8]);
        hash.update(cartridge);
        hash.update(tables.to_be_bytes());
        hash.update(timing::MASTER_HZ.to_be_bytes());
        hash.update(BEHAVIOUR_EPOCH.to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        for (digest, len) in &media {
            hash.update(digest);
            hash.update(len.to_be_bytes());
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Self {
            model,
            media,
            cartridge,
            tables,
            fingerprint,
        }
    }

    /// Passes the launch identity to the state file codec.
    pub(crate) fn with_file_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: u32::from(BEHAVIOUR_EPOCH),
            power: POWER,
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: WIRING,
                },
                IdentityField {
                    name: "model",
                    bytes: &[self.model as u8],
                },
                IdentityField {
                    name: "cartridge board",
                    bytes: &self.cartridge,
                },
                IdentityField {
                    name: "Exact table",
                    bytes: &self.tables.to_be_bytes(),
                },
            ],
            manifest: &self.media.map(|(hash, len)| Medium { hash, len }),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct BoardScalars {
    #[id(1)]
    model: Model,
    /// Processor clocks from power-on to the step boundary the machine is at,
    /// at or after the cut.
    #[id(2)]
    clock: u64,
    #[id(3)]
    line: u8,
    /// Clock of the line.
    #[id(4)]
    line_clock: u32,
    /// Clock at which the field before the current one ended.
    #[id(5)]
    field_start: u64,
    /// Ports `0xA0` and `0x60`.
    #[id(6)]
    system: [u8; 2],
    #[id(7)]
    ports: [u8; SOC_PORTS],
    /// The general DMA is behind its set-up time.
    #[id(8)]
    moving: bool,
    #[id(9)]
    volume_icons: u8,
    #[id(10)]
    sound_behind: u32,
    #[id(11)]
    sound_ahead: u32,
    /// Wait states owed to the next step.
    #[id(12)]
    wait: u32,
    /// Clock at which the field before that one ended.
    #[id(13)]
    field_before: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct SoundScalars {
    #[id(1)]
    unit: sound::unit::State,
    #[id(2)]
    dma: dma::Sound,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct InterruptScalars {
    #[id(1)]
    controller: Controller,
    #[id(2)]
    horizontal: Timer,
    #[id(3)]
    vertical: Timer,
    /// Port `0xA2`.
    #[id(4)]
    control: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct KeyScalars {
    #[id(1)]
    held: Held,
    /// Port `0xB5` as written, and as read at the last key check.
    #[id(2)]
    select: u8,
    #[id(3)]
    read: u8,
}

/// Every scalar of the machine, one instance per unit. A part the cartridge
/// does not have is in its state at power-on.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Scalars {
    #[id(1)]
    board: BoardScalars,
    #[id(2)]
    cpu: Cpu,
    #[id(3)]
    video: beam::State,
    #[id(4)]
    sound: SoundScalars,
    #[id(5)]
    interrupts: InterruptScalars,
    #[id(6)]
    keys: KeyScalars,
    #[id(7)]
    serial: serial::Port,
    #[id(8)]
    eeprom: Latches,
    #[id(9)]
    mapper: MapperState,
    #[id(10)]
    save: Latches,
    #[id(11)]
    clock: Interface,
    #[id(12)]
    flash: Flash,
}

macro_rules! instances {
    ($visit:ident) => {
        $visit!(board, BoardScalars, BOARD_PATH, BOARD_CHUNK, BOARD_VERSION);
        $visit!(cpu, Cpu, CPU_PATH, Cpu::CHUNK, Cpu::VERSION);
        $visit!(video, beam::State, VIDEO_PATH, *b"WSVI", 1_u16);
        $visit!(sound, SoundScalars, SOUND_PATH, *b"WSSU", 1_u16);
        $visit!(
            interrupts,
            InterruptScalars,
            INTERRUPT_PATH,
            *b"WSIC",
            1_u16
        );
        $visit!(keys, KeyScalars, KEY_PATH, *b"WSKY", 1_u16);
        $visit!(serial, serial::Port, SERIAL_PATH, *b"WSSR", 1_u16);
        $visit!(eeprom, Latches, EEPROM_PATH, *b"WSEE", 1_u16);
        $visit!(mapper, MapperState, MAPPER_PATH, *b"WSMP", MAPPER_VERSION);
        $visit!(save, Latches, SAVE_PATH, *b"WSEE", 1_u16);
        $visit!(clock, Interface, CLOCK_PATH, *b"WSRT", CLOCK_VERSION);
        $visit!(flash, Flash, FLASH_PATH, *b"WSFL", 1_u16);
    };
}

impl Scalars {
    pub(crate) fn of(cpu: &Cpu, board: &Board) -> Self {
        let cartridge = &board.cartridge;
        Self {
            board: BoardScalars {
                model: board.model,
                clock: board.clock(),
                line: board.line,
                line_clock: board.line_clock,
                field_start: board.field_start,
                system: [board.system.0, board.system2.0],
                ports: board.ports,
                moving: board.moving,
                volume_icons: board.volume_icons,
                sound_behind: board.sound_behind,
                sound_ahead: board.sound_ahead,
                wait: board.wait,
                field_before: board.field_before,
            },
            cpu: *cpu,
            video: board.beam.state(),
            sound: SoundScalars {
                unit: board.sound.state(),
                dma: board.sound_dma,
            },
            interrupts: InterruptScalars {
                controller: board.irq,
                horizontal: board.hblank_timer,
                vertical: board.vblank_timer,
                control: board.timer_control.0,
            },
            keys: KeyScalars {
                held: board.held,
                select: board.key_select,
                read: board.key_read,
            },
            serial: board.serial,
            eeprom: board.eeprom.latches,
            mapper: cartridge.registers,
            save: cartridge
                .eeprom
                .as_ref()
                .map_or_else(Latches::default, |(_, eeprom)| eeprom.latches),
            clock: cartridge.rtc,
            flash: cartridge
                .flash
                .as_ref()
                .map_or_else(Flash::default, |(flash, _)| *flash),
        }
    }

    /// Puts every scalar back. The memories are the caller's.
    pub(crate) fn restore(&self, cpu: &mut Cpu, board: &mut Board) {
        *cpu = self.cpu;
        let s = &self.board;
        board.line = s.line;
        board.line_clock = s.line_clock;
        board.field_start = s.field_start;
        board.field_before = s.field_before;
        board.system = SystemControl(s.system[0]);
        board.system2 = SystemControl2(s.system[1]);
        board.ports = s.ports;
        board.moving = s.moving;
        board.volume_icons = s.volume_icons;
        board.sound_behind = s.sound_behind;
        board.sound_ahead = s.sound_ahead;
        board.wait = s.wait;
        board.beam.restore(&self.video);
        board.sound.restore(&self.sound.unit);
        board.sound_dma = self.sound.dma;
        board.irq = self.interrupts.controller;
        board.hblank_timer = self.interrupts.horizontal;
        board.vblank_timer = self.interrupts.vertical;
        board.timer_control = Control(self.interrupts.control);
        board.held = self.keys.held;
        board.key_select = self.keys.select;
        board.key_read = self.keys.read;
        board.serial = self.serial;
        board.eeprom.latches = self.eeprom;
        // It follows from the registers.
        board.code = CodeWindow::NONE;
        let cartridge = &mut board.cartridge;
        cartridge.now = s.clock;
        cartridge.karnak_ahead = 0;
        cartridge.registers = self.mapper;
        if let Some((_, eeprom)) = &mut cartridge.eeprom {
            eeprom.latches = self.save;
        }
        cartridge.rtc = self.clock;
        if let Some((flash, _)) = &mut cartridge.flash {
            *flash = self.flash;
        }
    }
}

impl BoardScalars {
    fn valid(&self, params: &Parameters) -> bool {
        let control = SystemControl2(self.system[1]);
        let colour = params.model.is_colour() && control.colour();
        // What the unit keeps of its registers, and never a start without a
        // word to move.
        let transfer = (0x40u8..=0x48).all(|index| {
            let value = self.ports[usize::from(index)];
            dma::written(index, value) == value
        });
        let running = self.ports[0x48] & 0x80 != 0;
        let bytes = self.ports[0x46] | self.ports[0x47];
        self.model == params.model
            && self.line_clock < timing::CLOCKS_PER_LINE
            && self.field_start <= self.clock
            && self.field_before <= self.field_start
            && transfer
            && (!running || colour && bytes != 0)
            && (!self.moving || running)
            && [self.sound_behind, self.sound_ahead, self.wait]
                .iter()
                .all(|&clocks| clocks < LONGEST_STEP)
    }
}

impl Machine {
    /// Boot ROM and cartridge digests in file order. An absent boot ROM
    /// contributes a zero digest.
    #[must_use]
    pub fn media_digests(&self) -> [[u8; 32]; 2] {
        self.params.media.map(|(digest, _)| digest)
    }

    /// Identity of this launch for the kernel's state envelope.
    #[must_use]
    pub const fn identity(&self) -> MachineIdentity<'static> {
        MachineIdentity {
            fingerprint: self.params.fingerprint,
            behaviour_epoch: BEHAVIOUR_EPOCH as u32,
            tables: self.params.tables,
            continuations: &[],
            host_event_capacity: 0,
        }
    }

    /// Captures every scalar of the machine.
    #[must_use]
    pub fn scalars(&self) -> Scalars {
        Scalars::of(&self.cpu, &self.board)
    }
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Parameters;

    const CHUNK: [u8; 4] = BOARD_CHUNK;
    const VERSION: u16 = BOARD_VERSION;

    fn config(&self) -> &Parameters {
        &self.params
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &Scalars) {
        s.restore(&mut self.cpu, &mut self.board);
        // They belong to the time that is left.
        self.board.sound.clear_samples();
    }

    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        let [mapper, .., flags, high, low] = params.cartridge;
        let clock = s.board.clock;
        let has_part = params.cartridge[5] != 0;
        let flash = if flags & 2 != 0 {
            s.flash.protected == u16::from_be_bytes([high, low]) && s.flash.valid(clock)
        } else {
            s.flash == Flash::default()
        };
        let port = if mapper == Mapper::Bandai2003 as u8 {
            s.clock.valid(clock) && s.clock.clock.is_some() == (flags & 1 != 0)
        } else {
            s.clock == Interface::default()
        };
        let karnak = mapper == Mapper::Karnak as u8 || s.mapper.karnak == Karnak::POWER_ON;
        if s.board.valid(params)
            && s.cpu.valid(chip(params.model))
            && s.video.valid()
            && s.sound.unit.valid()
            && s.sound.dma.valid()
            && s.keys.held.valid()
            && s.keys.select & !0x70 == 0
            && s.eeprom.port.valid()
            && s.mapper.valid()
            && karnak
            && s.save.port.valid()
            && (has_part || s.save == Latches::default())
            && port
            && flash
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        let now = s.board.clock.checked_mul(TICKS_PER_CLOCK);
        let ahead = now.and_then(|now| now.checked_sub(cut.edge));
        let longest = u64::from(LONGEST_STEP) * TICKS_PER_CLOCK;
        if valid_cut(cut) && ahead.is_some_and(|ticks| ticks < longest) {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        let board = &self.board;
        f(&board.ram);
        f(&board.picture);
        f(&board.eeprom.memory);
        let cartridge = &board.cartridge;
        if !cartridge.save.is_empty() {
            f(&cartridge.save);
        }
        if let Some((_, eeprom)) = &cartridge.eeprom {
            f(&eeprom.memory);
        }
        if let Some((_, content)) = &cartridge.flash {
            f(content);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        let board = &mut self.board;
        f(&mut board.ram);
        f(&mut board.picture);
        f(&mut board.eeprom.memory);
        let cartridge = &mut board.cartridge;
        if !cartridge.save.is_empty() {
            f(&mut cartridge.save);
        }
        if let Some((_, eeprom)) = &mut cartridge.eeprom {
            f(&mut eeprom.memory);
        }
        if let Some((_, content)) = &mut cartridge.flash {
            f(content);
        }
    }

    fn describe_instances<W: Put>(w: &mut W) {
        macro_rules! describe {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                w.put(&$path);
                w.put(&$tag);
                $version.put(w);
                <$ty>::describe(w);
            };
        }
        instances!(describe);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        w.put(&MACHINE_TAG);
        POSITIONAL_REVISION.put(w);
        Self::describe_instances(w);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Scalars, mut f: F) {
        macro_rules! hash {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                f($path, $tag, top_state::scalar_hash($path, $tag, &s.$field));
            };
        }
        instances!(hash);
    }
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut Scalars, visitor: &mut V) -> Result<(), file::Error> {
        macro_rules! visit {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                visitor.instance(
                    $path,
                    &Schema::<$ty> {
                        tag: $tag,
                        version: $version,
                        previous: None,
                    },
                    &mut s.$field,
                )?;
            };
        }
        instances!(visit);
        Ok(())
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
