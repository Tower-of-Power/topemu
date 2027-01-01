// SPDX-License-Identifier: MPL-2.0
//! Canonical board cut. The configuration holds hashes of the sockets, not
//! their contents.

use crate::{
    Board, HEIGHT, Hardware, RegionError, Regions, WIDTH, bus, m52, sound,
    sound::{Layout, MAX_COUNT, SoundBoard},
    sound_cycles,
};
use core::num::NonZeroU32;
use top_bus::Transaction;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Stateful, xxh64};
use top_time::{DomainId, Time};
use top_z80::{Silicon, Z80, Z80Config, Z80State};

const CPU: Z80Config = Z80Config {
    master: 0,
    domain: DomainId::Arcade,
    period: NonZeroU32::MIN,
    silicon: Silicon::Nmos,
    private_ram_halt: false,
};

/// Instance path of the Z80 in a file.
const CPU_PATH: [u8; 4] = [2, 0, 0, 0];

fn memory(key: u8, len: usize) -> MemBlock {
    MemBlock::new(
        MemId {
            path: [1, 0, 0, 0],
            key,
        },
        MemClass::Volatile,
        len,
    )
}

#[derive(Clone, Copy, Eq, PartialEq, Pod)]
pub struct Config {
    #[id(1)]
    hashes: [u64; 6],
    #[id(2)]
    dips: [u8; 2],
    #[id(3)]
    cpu_version: u16,
    /// Video board fitted. 0 is the M52.
    #[id(4)]
    video: u8,
}

#[derive(Clone, Copy, Pod)]
pub(crate) struct Registers {
    #[id(1)]
    pub tick: u64,
    #[id(2)]
    pub bus: Transaction,
    #[id(3)]
    pub contacts: [u8; 3],
    /// INT of the Z80, from vertical blanking to the acknowledge cycle.
    #[id(4)]
    pub irq: bool,
    /// See the indices in [`m52`].
    #[id(5)]
    pub video: [u8; m52::REGISTERS],
}

impl Registers {
    fn cold() -> Self {
        Self {
            tick: 0,
            bus: Transaction::default(),
            contacts: [0; 3],
            irq: false,
            video: [0; m52::REGISTERS],
        }
    }
}

#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    config: Config,
    #[id(2)]
    pub(crate) regs: Registers,
    #[id(3)]
    cpu: Z80State,
    #[id(4)]
    sound: sound::Snapshot,
}

/// Board-local File payload. The Z80 uses its stable continuation addresses
/// in a separate shared chunk.
#[derive(Clone, Copy, Pod)]
pub struct Latches {
    #[id(1)]
    config: Config,
    #[id(2)]
    regs: Registers,
    #[id(3)]
    sound: sound::Snapshot,
}

impl Scalars {
    #[must_use]
    pub fn holds(&self, inputs: crate::Inputs) -> bool {
        self.regs.contacts == inputs.ports
    }

    #[must_use]
    pub const fn latches(&self) -> Latches {
        Latches {
            config: self.config,
            regs: self.regs,
            sound: self.sound,
        }
    }

    pub fn set_latches(&mut self, value: Latches) {
        self.config = value.config;
        self.regs = value.regs;
        self.sound = value.sound;
    }

    /// Hash the Z80 on the instance path used by the file codec.
    pub fn cpu_hashes(&self, mut visit: impl FnMut([u8; 4], [u8; 4], u64)) {
        let hash = top_state::scalar_hash(CPU_PATH, Z80::CHUNK, &self.cpu);
        visit(CPU_PATH, Z80::CHUNK, hash);
    }

    /// # Errors
    /// Propagates incompatible Z80 state or continuation addresses.
    pub fn visit_cpus<V: top_state::file::Visitor>(
        &mut self,
        v: &mut V,
    ) -> Result<(), top_state::file::Error> {
        self.cpu.visit_file(CPU_PATH, v)
    }

    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.regs.tick
    }
}

impl Board {
    /// Build a Moon Patrol board from its sockets and the levels of the two
    /// DIP switches.
    ///
    /// # Errors
    /// Names the first region without the length given in [`Regions`].
    pub fn new(regions: Regions, dips: [u8; 2]) -> Result<Self, RegionError> {
        if regions.main.len() != 0x4000 {
            return Err(RegionError::Main);
        }
        if regions.sound.len() != sound::ROM_SIZE {
            return Err(RegionError::Sound);
        }
        let art = m52::Art::new(&regions)?;
        let config = Config {
            hashes: [
                &regions.main,
                &regions.sound,
                &regions.text,
                &regions.sprites,
                &regions.backgrounds,
                &regions.proms,
            ]
            .map(|socket| xxh64(0, socket)),
            dips,
            cpu_version: Z80::VERSION,
            video: 0,
        };
        Ok(Self {
            config,
            hw: Hardware {
                main: regions.main,
                dips,
                regs: Registers::cold(),
                work: memory(1, m52::WORK_RAM),
                text: memory(2, m52::TEXT_RAM),
                sprites: memory(3, m52::SPRITE_RAM),
            },
            cpu: Z80::power_on(CPU, 0),
            sound: SoundBoard::new(Layout::Small),
            sound_rom: regions.sound,
            art,
            frame: memory(4, WIDTH * HEIGHT * 3),
        })
    }

    /// Reset line. Oscillator phases, contacts, RAM and the text scroll
    /// remain.
    pub fn reset(&mut self) {
        let old = self.hw.regs;
        let mut regs = Registers {
            tick: old.tick,
            contacts: old.contacts,
            ..Registers::cold()
        };
        regs.video[m52::SCROLL] = old.video[m52::SCROLL];
        self.hw.regs = regs;
        self.cpu = Z80::power_on(CPU, old.tick.div_ceil(2));
        self.sound.reset();
    }

    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let mut cpu = *self.cpu.state();
        self.cpu.save_scalars(&mut cpu);
        Scalars {
            config: self.config,
            regs: self.hw.regs,
            cpu,
            sound: self.sound.snapshot(),
        }
    }
}

impl Stateful for Board {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"AIRM";
    const VERSION: u16 = 1;

    fn config(&self) -> &Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, src: &Scalars) {
        self.hw.regs = src.regs;
        self.cpu.load_scalars(&src.cpu);
        self.sound = SoundBoard::from_snapshot(Layout::Small, &src.sound)
            .expect("validated sound board state");
    }

    fn validate(src: &Scalars, cfg: &Config) -> Result<(), StateError> {
        if src.config != *cfg {
            return Err(StateError::Identity);
        }
        let regs = &src.regs;
        let clock = regs.tick.div_ceil(2);
        let sound = SoundBoard::from_snapshot(Layout::Small, &src.sound)?;
        if regs.tick >= MAX_COUNT
            || sound.cycles() != sound_cycles(regs.tick)
            || regs.video[m52::FLIP] > 1
            || !bus::valid(&regs.bus, clock)
        {
            return Err(StateError::InvalidScalar);
        }
        Z80::validate(&src.cpu, &CPU)?;
        let next = Z80::validate_transaction(&src.cpu, &regs.bus, 0)?;
        // A local phase of the Z80 skips ahead by at most one micro-op, whose
        // length is a byte. Never accept a stalled CPU.
        if !(clock..=clock.saturating_add(u8::MAX.into())).contains(&next) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(src: &Scalars, cfg: &Config, cut: Time) -> Result<(), StateError> {
        if cut != Time::arcade(src.tick()) {
            return Err(StateError::InvalidScalar);
        }
        Self::validate(src, cfg)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut visit: F) {
        for block in [&self.hw.work, &self.hw.text, &self.hw.sprites, &self.frame] {
            visit(block);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut visit: F) {
        for block in [
            &mut self.hw.work,
            &mut self.hw.text,
            &mut self.hw.sprites,
            &mut self.frame,
        ] {
            visit(block);
        }
    }
}
