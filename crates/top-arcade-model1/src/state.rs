// SPDX-License-Identifier: MPL-2.0
//! Board snapshot and power-on wiring. Canonical blocks follow the group
//! order in docs/research/model1/plan.md:162-194. Absolute time determines
//! every oscillator phase. Each chip retains its own execution continuation.

use crate::{
    Board, EepromTiming, RegionError, Regions,
    audio::{Mixer, PCM_HZ, Sound},
    io::{Io, Pins},
    local,
    main_bus::{Fabric, System},
    ram,
    regions::Identity,
    tgp::Ports,
    video::Video,
};
use core::num::{NonZeroU32, NonZeroU64};
use top_bus::Transaction;
use top_eeprom_93c46::{Eeprom93c46, Organization};
use top_i8251::I8251;
use top_m68000::{M68000, Registers};
use top_mb86233::Mb86233;
use top_multipcm::MultiPcm;
use top_opn2::Opn2;
use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, pod_struct};
use top_time::{ClockDef, DomainId, Ratio, Time};
use top_v60::{V60, Variant};
use top_z80::{Silicon, Z80, Z80Config};

const POWER: Registers = Registers {
    d: [0; 8],
    a: [0; 7],
    usp: 0,
    ssp: 0,
    sr: 0x2700,
    au: 0,
    ird: 0,
    irc: 0,
};

const AUDIO: top_m68000::Config = top_m68000::Config {
    master: 0,
    clock: ClockDef {
        domain: DomainId::Arcade,
        period: NonZeroU64::MIN,
        phase: 0,
        cost: Ratio::IDENTITY,
    },
};

const IO: Z80Config = Z80Config {
    master: 1,
    domain: DomainId::Arcade,
    period: NonZeroU32::MIN,
    silicon: Silicon::Nmos,
    private_ram_halt: false,
};

pub(crate) const VERSIONS: [u16; 8] = [
    Board::VERSION,
    V60::VERSION,
    Mb86233::VERSION,
    M68000::VERSION,
    MultiPcm::VERSION,
    Opn2::VERSION,
    Z80::VERSION,
    Eeprom93c46::VERSION,
];

#[derive(Clone, Copy)]
pub struct Config {
    pub(crate) identity: Identity,
}

#[derive(Clone, Copy)]
pub struct Scalars {
    identity: Identity,
    tick: u64,
    cycles: [Transaction; 2],
    system: System,
    pub main: top_v60::State,
    pub dsp: [top_mb86233::State; 5],
    pub ports: Ports,
    video: [u16; 2],
    pub sound_cpu: top_m68000::Scalars,
    pub pcm: [top_multipcm::State; 2],
    pub fm: top_opn2::Opn2State,
    pub uart: [I8251; 2],
    mixer: Mixer,
    pub io_cpu: top_z80::Z80State,
    pins: Pins,
    pub eeprom: top_eeprom_93c46::State,
}

pod_struct!(Scalars {
    1 => identity: Identity,
    2 => tick: u64,
    3 => cycles: [Transaction; 2],
    4 => system: System,
    5 => main: top_v60::State,
    6 => dsp: [top_mb86233::State; 5],
    7 => ports: Ports,
    8 => video: [u16; 2],
    9 => sound_cpu: top_m68000::Scalars,
    10 => pcm: [top_multipcm::State; 2],
    11 => fm: top_opn2::Opn2State,
    12 => uart: [I8251; 2],
    13 => mixer: Mixer,
    14 => io_cpu: top_z80::Z80State,
    15 => pins: Pins,
    16 => eeprom: top_eeprom_93c46::State,
});

impl Scalars {
    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.tick
    }
}

impl Board {
    /// Assemble the first-generation cabinet. Seed fresh durable storage
    /// before the machine applies any user's persisted blocks.
    ///
    /// # Errors
    /// Returns the first socket with an incorrect assembled length.
    pub fn new(rom: Regions, dips: [u8; 3], timing: EepromTiming) -> Result<Self, RegionError> {
        let identity = rom.identity(dips, timing)?;
        let mut battery = MemBlock::new(
            MemId {
                path: [1, 0, 0, 0],
                key: 1,
            },
            MemClass::Durable,
            0x1_0000,
        );
        let erased = battery.fill(0, battery.len(), 0xff);
        debug_assert!(erased);
        Ok(Self {
            config: Config { identity },
            tick: 0,
            cycles: [Transaction::default(); 2],
            main: V60::new(Variant::Upd70615),
            dsp: core::array::from_fn(|_| Mb86233::new()),
            sound_cpu: M68000::power_on(AUDIO, POWER, 0),
            io_cpu: Z80::power_on(IO, 0),
            bus: Fabric {
                system: System::reset(),
                battery,
                work: ram(0, 2, 0x4_0000),
                shared: ram(1, 1, 0x8000),
                ports: Ports::RESET,
                io: Io::new(&rom, timing),
                sound: Sound::new(),
                video: Video::new(),
                rom,
            },
        })
    }

    /// Restart at this phase of the board grid. Preserve RAM, EEPROM,
    /// already held inputs and the raster position (U-5761).
    pub fn reset(&mut self) {
        self.main.reset();
        for chip in &mut self.dsp {
            chip.reset();
        }
        self.cycles = [Transaction::default(); 2];
        self.sound_cpu = M68000::power_on(AUDIO, POWER, self.tick / 8);
        self.io_cpu = Z80::power_on(IO, self.tick / 20);
        self.bus.system = System::reset();
        self.bus.ports = Ports::RESET;
        self.bus.video.control = [0; 2];
        self.bus.video.raster.clear();
        self.bus.io.reset(self.tick);
        self.bus.sound.reset();
    }

    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let b = &self.bus;
        let mut s = Scalars {
            identity: self.config.identity,
            tick: self.tick,
            cycles: self.cycles,
            system: b.system,
            main: self.main.snapshot(),
            dsp: [top_mb86233::State::power_on(); 5],
            ports: b.ports,
            video: b.video.control,
            sound_cpu: M68000::scalar_seed(POWER, 0),
            pcm: [top_multipcm::State::reset(PCM_HZ); 2],
            fm: *b.sound.fm.state(),
            uart: b.sound.uart,
            mixer: b.sound.mixer,
            io_cpu: *self.io_cpu.state(),
            pins: b.io.pins,
            eeprom: top_eeprom_93c46::State::reset(Organization::X16),
        };
        for (chip, state) in self.dsp.iter().zip(&mut s.dsp) {
            chip.save_scalars(state);
        }
        self.io_cpu.save_scalars(&mut s.io_cpu);
        self.sound_cpu.save_scalars(&mut s.sound_cpu);
        for (chip, state) in b.sound.pcm.iter().zip(&mut s.pcm) {
            chip.save_scalars(state);
        }
        b.io.eeprom.save_scalars(&mut s.eeprom);
        s
    }
}

impl Stateful for Board {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"AM1B";
    const VERSION: u16 = 1;

    fn config(&self) -> &Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &Scalars) {
        let b = &mut self.bus;
        self.tick = s.tick;
        self.cycles = s.cycles;
        b.system = s.system;
        self.main.load_scalars(&s.main);
        for (chip, state) in self.dsp.iter_mut().zip(&s.dsp) {
            chip.load_scalars(state);
        }
        b.ports = s.ports;
        b.video.control = s.video;
        self.sound_cpu.load_scalars(&s.sound_cpu);
        for (chip, state) in b.sound.pcm.iter_mut().zip(&s.pcm) {
            chip.load_scalars(state);
        }
        b.sound.fm.load_scalars(&s.fm);
        b.sound.uart = s.uart;
        b.sound.mixer = s.mixer;
        self.io_cpu.load_scalars(&s.io_cpu);
        b.io.pins = s.pins;
        b.io.eeprom.load_scalars(&s.eeprom);
    }

    fn validate(s: &Scalars, cfg: &Config) -> Result<(), StateError> {
        if s.identity != cfg.identity {
            return Err(StateError::Identity);
        }
        if !s.system.valid()
            || !s.ports.valid()
            || !s.mixer.valid(s.tick)
            || !s.uart.iter().all(I8251::valid)
            || !s.pins.comm.iter().all(|&b| b <= 1)
            || !local::valid(&s.cycles[0], 0, s.tick / 8)
            || !local::valid(&s.cycles[1], 1, s.tick / 20)
        {
            return Err(StateError::InvalidScalar);
        }
        V60::validate(&s.main, &Variant::Upd70615)?;
        if s.system.mailbox_wait {
            let mut cpu = V60::new(Variant::Upd70615);
            cpu.load_scalars(&s.main);
            if !cpu.pending().is_some_and(|c| {
                matches!(c.kind, top_v60::Kind::Read | top_v60::Kind::Fetch)
                    && (0xc0_0000..=0xc0_0fff).contains(&c.address)
                    && c.enables & 1 != 0
            }) {
                return Err(StateError::InvalidScalar);
            }
        }
        for state in &s.dsp {
            Mb86233::validate(state, &())?;
        }
        for state in &s.pcm {
            MultiPcm::validate(state, &PCM_HZ)?;
        }
        Opn2::validate(&s.fm, &top_opn2::Config::YM3438)?;
        Eeprom93c46::validate(&s.eeprom, &Organization::X16)?;
        M68000::validate(&s.sound_cpu, &AUDIO)?;
        Z80::validate(&s.io_cpu, &IO)?;
        let sound = M68000::validate_transaction(&s.sound_cpu, AUDIO, &s.cycles[0], 0)?;
        let io = Z80::validate_transaction(&s.io_cpu, &s.cycles[1], 0)?;
        if sound < s.tick / 8 || io < s.tick / 20 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &Scalars, cfg: &Config, cut: Time) -> Result<(), StateError> {
        if cut != Time::arcade(s.tick) {
            return Err(StateError::InvalidScalar);
        }
        Self::validate(s, cfg)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut visit: F) {
        let b = &self.bus;
        let v = &b.video;
        visit(&b.battery);
        visit(&b.work);
        visit(&b.shared);
        visit(&v.lists);
        visit(&v.maps);
        visit(&v.chars);
        visit(&v.palette);
        visit(&v.transfer);
        visit(&v.frame);
        for plane in &v.raster.planes {
            visit(plane);
        }
        visit(&b.sound.ram);
        visit(&b.io.ram);
        visit(&b.io.mailbox);
        b.io.eeprom.blocks(&mut visit);
        if let Some(link) = &b.io.link {
            visit(link);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut visit: F) {
        let b = &mut self.bus;
        let v = &mut b.video;
        visit(&mut b.battery);
        visit(&mut b.work);
        visit(&mut b.shared);
        visit(&mut v.lists);
        visit(&mut v.maps);
        visit(&mut v.chars);
        visit(&mut v.palette);
        visit(&mut v.transfer);
        visit(&mut v.frame);
        for plane in &mut v.raster.planes {
            visit(plane);
        }
        visit(&mut b.sound.ram);
        visit(&mut b.io.ram);
        visit(&mut b.io.mailbox);
        b.io.eeprom.blocks_mut(&mut visit);
        if let Some(link) = &mut b.io.link {
            visit(link);
        }
    }
}
