// SPDX-License-Identifier: MPL-2.0
//! The single-board continuation. The cabinet, DIP pins, assembled socket
//! hashes and fitted chip versions are immutable. Both sprite histories
//! and the partially scanned frame are memory, as is the durable EEPROM.
//! The beam and sound clocks continue across the reset switch.

use crate::{
    Board, CPU, Cabinet, Hardware, RegionError, Regions,
    audio::{self, Sound},
    bus,
    clock::{Clock, Lag},
    io::{Io, Pins},
    video::{Control, Video},
};
use core::num::NonZeroU32;
use top_eeprom_93c46::{Eeprom93c46, Organization, State as Serial, Timing};
use top_opn2::{Config as FmConfig, Opn2, Opn2State};
use top_state::file::{self, Schema, Visitor};
use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Stateful};
use top_time::{DomainId, Time};
use top_v60::V60;
use top_z80::{Silicon, Z80, Z80Config, Z80State};

const SOUND: Z80Config = Z80Config {
    master: 1,
    domain: DomainId::Arcade,
    period: NonZeroU32::MIN,
    silicon: Silicon::Nmos,
    private_ram_halt: false,
};

pub(super) fn ram(unit: u8, key: u8, size: usize) -> MemBlock {
    MemBlock::new(
        MemId {
            path: [unit, 0, 0, 0],
            key,
        },
        MemClass::Volatile,
        size,
    )
}

#[derive(Clone, Copy, Eq, PartialEq, Pod)]
pub struct Config {
    #[id(1)]
    cabinet: u8,
    #[id(2)]
    pub(super) dips: u8,
    #[id(3)]
    hashes: [u64; 4],
    #[id(4)]
    versions: [u16; 4],
    #[id(5)]
    fm: [u8; 3],
    #[id(6)]
    timing: [u64; 4],
}

#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    config: Config,
    #[id(2)]
    clock: Clock,
    #[id(3)]
    irq: [u8; 12],
    #[id(4)]
    video: Control,
    #[id(5)]
    io: Pins,
    #[id(6)]
    audio: audio::Registers,
    #[id(7)]
    main: top_v60::State,
    #[id(8)]
    z80: Z80State,
    #[id(9)]
    fm: [Opn2State; 2],
    #[id(10)]
    serial: Serial,
}

/// Board-owned AS32 fields. File images give the fitted chips their own
/// schemas. In particular, a Z80 instruction must use a stable form address.
#[derive(Clone, Copy, Pod)]
pub struct Registers {
    #[id(1)]
    config: Config,
    #[id(2)]
    clock: Clock,
    #[id(3)]
    irq: [u8; 12],
    #[id(4)]
    video: Control,
    #[id(5)]
    io: Pins,
    #[id(6)]
    audio: audio::Registers,
}

fn chip<S: Stateful<Scalars: top_state::Pod>>(
    path: [u8; 4],
    state: &mut S::Scalars,
    visitor: &mut impl Visitor,
) -> Result<(), file::Error> {
    visitor.instance(
        path,
        &Schema {
            tag: S::CHUNK,
            version: S::VERSION,
            previous: None,
        },
        state,
    )
}

impl Scalars {
    fn registers(&self) -> Registers {
        Registers {
            config: self.config,
            clock: self.clock,
            irq: self.irq,
            video: self.video,
            io: self.io,
            audio: self.audio,
        }
    }

    /// Visit the board and each chip in path order (System 32 plan §2).
    ///
    /// # Errors
    /// Propagates incompatible layouts and continuation addresses.
    pub fn visit_file(&mut self, visitor: &mut impl Visitor) -> Result<(), file::Error> {
        let mut regs = self.registers();
        visitor.instance(
            [1, 0, 0, 0],
            &Schema {
                tag: Board::CHUNK,
                version: Board::VERSION,
                previous: None,
            },
            &mut regs,
        )?;
        self.config = regs.config;
        self.clock = regs.clock;
        self.irq = regs.irq;
        self.video = regs.video;
        self.io = regs.io;
        self.audio = regs.audio;
        chip::<Eeprom93c46>([3, 0, 0, 0], &mut self.serial, visitor)?;
        chip::<V60>([5, 0, 0, 0], &mut self.main, visitor)?;
        self.z80.visit_file([6, 0, 0, 0], visitor)?;
        chip::<Opn2>([7, 0, 0, 0], &mut self.fm[0], visitor)?;
        chip::<Opn2>([7, 0, 1, 0], &mut self.fm[1], visitor)
    }

    pub fn hashes(&self, mut visit: impl FnMut([u8; 4], [u8; 4], u64)) {
        macro_rules! hash {
            ($unit:literal, $instance:literal, $chip:ty, $value:expr) => {{
                let path = [$unit, 0, $instance, 0];
                let tag = <$chip>::CHUNK;
                visit(path, tag, top_state::scalar_hash(path, tag, $value));
            }};
        }
        hash!(1, 0, Board, &self.registers());
        hash!(3, 0, Eeprom93c46, &self.serial);
        hash!(5, 0, V60, &self.main);
        hash!(6, 0, Z80, &self.z80);
        hash!(7, 0, Opn2, &self.fm[0]);
        hash!(7, 1, Opn2, &self.fm[1]);
    }

    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.clock.tick
    }

    fn validate_sound(&self) -> Result<(), StateError> {
        let tick = self.tick();
        if !self.audio.valid(tick, self.io.released()) || !bus::valid(&self.audio.bus, tick / 4) {
            return Err(StateError::InvalidScalar);
        }
        let slots = tick / 24 - self.audio.reset_at / 24;
        for chip in &self.fm {
            Opn2::validate(chip, &FmConfig::YM3438)?;
            if chip.remainder != 0 || u64::from(chip.slot) != slots % 24 {
                return Err(StateError::InvalidScalar);
            }
        }
        Z80::validate(&self.z80, &SOUND)?;
        let edge = tick / 4;
        let pin = self.audio.reset;
        // A newly asserted pin can arrive while a granted cycle or
        // internal operation has already scheduled a future sample.
        let check = |decided| Z80::validate_transaction(&self.z80, &self.audio.bus, decided);
        let now = match check(pin.edge_id) {
            Err(_) if edge <= pin.since + u64::from(u8::MAX) => check(pin.edge_id - 1)?,
            result => result?,
        };
        if now < edge || now > edge + u64::from(u8::MAX) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

impl Board {
    /// Build an unprotected single-screen board. DIP bits use pin levels.
    /// Supply the four EEPROM operation durations in crystal ticks.
    ///
    /// # Errors
    /// Returns the first incorrectly sized assembled region.
    pub fn new(
        cabinet: Cabinet,
        rom: Regions,
        dips: u8,
        timing: Timing,
    ) -> Result<Self, RegionError> {
        let fm = FmConfig::YM3438;
        let config = Config {
            cabinet: cabinet as u8,
            dips: dips & 15,
            hashes: rom.hashes()?,
            versions: [
                V60::VERSION,
                Z80::VERSION,
                Opn2::VERSION,
                Eeprom93c46::VERSION,
            ],
            timing: [
                timing.write,
                timing.erase,
                timing.write_all,
                timing.erase_all,
            ],
            fm: [
                fm.variant as u8,
                fm.csm_trigger as u8,
                u8::from(fm.all_status_ports),
            ],
        };
        Ok(Self {
            main: V60::new(CPU),
            z80: Z80::power_on(SOUND, 0),
            hw: Hardware {
                config,
                cabinet,
                rom,
                clock: Clock::POWER,
                irq: [0xff; 12],
                work: ram(1, 1, 65536),
                shared: ram(1, 2, 8192),
                io: Io::new(timing),
                video: Video::new(),
                sound: Sound::new(),
                lag: Lag::default(),
                waits: false,
            },
        })
    }

    /// Keep the clock grid, RAM, meter counts, inputs and cabinet settings.
    /// Reset fan-out is provisional under U-5720.
    pub fn reset(&mut self) {
        let tick = self.tick();
        self.main.reset();
        self.z80 = Z80::power_on(SOUND, tick / 4);
        self.hw.clock.reset_timers();
        self.hw.irq = [0xff; 12];
        self.hw.io.reset(tick);
        self.hw.video.reset();
        self.hw.sound.reset(tick);
    }

    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let mut serial = Serial::reset(Organization::X16);
        self.hw.io.memory.save_scalars(&mut serial);
        let mut z80 = *self.z80.state();
        self.z80.save_scalars(&mut z80);
        Scalars {
            config: self.hw.config,
            clock: self.hw.clock,
            irq: self.hw.irq,
            video: self.hw.video.control,
            io: self.hw.io.pins,
            serial,
            audio: self.hw.sound.regs,
            main: self.main.snapshot(),
            z80,
            fm: self.hw.sound.fm.each_ref().map(|chip| *chip.state()),
        }
    }
}

impl Stateful for Board {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"AS32";
    const VERSION: u16 = 1;

    fn config(&self) -> &Config {
        &self.hw.config
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, src: &Scalars) {
        self.hw.clock = src.clock;
        self.hw.irq = src.irq;
        self.hw.video.control = src.video;
        self.hw.video.seek(src.clock.beam());
        self.hw.io.pins = src.io;
        self.hw.io.memory.load_scalars(&src.serial);
        self.hw.sound.regs = src.audio;
        self.main.load_scalars(&src.main);
        self.z80.load_scalars(&src.z80);
        for (chip, state) in self.hw.sound.fm.iter_mut().zip(&src.fm) {
            chip.load_scalars(state);
        }
        self.hw.catch_up();
    }

    fn validate(src: &Scalars, cfg: &Config) -> Result<(), StateError> {
        if src.config != *cfg {
            return Err(StateError::Identity);
        }
        if !src.clock.valid() {
            return Err(StateError::InvalidScalar);
        }
        Eeprom93c46::validate(&src.serial, &Organization::X16)?;
        V60::validate(&src.main, &CPU)?;
        src.validate_sound()
    }

    fn validate_cut(src: &Scalars, cfg: &Config, cut: Time) -> Result<(), StateError> {
        if cut != Time::arcade(src.tick()) {
            return Err(StateError::InvalidScalar);
        }
        Self::validate(src, cfg)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut visit: F) {
        let hw = &self.hw;
        visit(&hw.work);
        visit(&hw.shared);
        visit(&hw.video.ram);
        visit(&hw.video.list);
        visit(&hw.video.palette);
        for buffer in &hw.video.buffers {
            visit(buffer);
        }
        visit(&hw.video.frame);
        hw.io.memory.blocks(&mut visit);
        visit(&hw.sound.wave);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut visit: F) {
        let hw = &mut self.hw;
        visit(&mut hw.work);
        visit(&mut hw.shared);
        visit(&mut hw.video.ram);
        visit(&mut hw.video.list);
        visit(&mut hw.video.palette);
        for buffer in &mut hw.video.buffers {
            visit(buffer);
        }
        visit(&mut hw.video.frame);
        hw.io.memory.blocks_mut(&mut visit);
        visit(&mut hw.sound.wave);
    }
}
