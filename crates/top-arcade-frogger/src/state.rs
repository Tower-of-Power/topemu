// SPDX-License-Identifier: MPL-2.0
//! Canonical board cut. Immutable identities describe the unmodified sockets.

use crate::{
    Board, HEIGHT, RegionError, Regions, SOUND_DEN, SOUND_NUM, WIDTH, audio::Filter, bus, io::Ppi,
    video,
};
use core::num::NonZeroU32;
use top_ay::{AyChip, AySnapshot, AyVariant};
use top_bus::Transaction;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Stateful, xxh64};
use top_time::{DomainId, Time};
use top_z80::{Silicon, Z80, Z80Config, Z80State};

const fn cpu(master: u8) -> Z80Config {
    Z80Config {
        master,
        domain: DomainId::Arcade,
        period: NonZeroU32::MIN,
        silicon: Silicon::Nmos,
        private_ram_halt: false,
    }
}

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
    hashes: [u64; 4],
    #[id(2)]
    pub(super) dip: u8,
    #[id(3)]
    cpu_version: u16,
}

#[derive(Clone, Copy, Pod)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent interrupt and video latches"
)]
pub(super) struct Registers {
    #[id(1)]
    pub tick: u64,
    #[id(2)]
    pub phase: u32,
    #[id(3)]
    pub clocks: [u64; 2],
    #[id(4)]
    pub bus: [Transaction; 2],
    #[id(5)]
    pub input: Ppi,
    #[id(6)]
    pub sound: Ppi,
    #[id(7)]
    pub contacts: [u8; 3],
    #[id(8)]
    pub enabled: bool,
    #[id(9)]
    pub nmi: bool,
    #[id(10)]
    pub edges: u64,
    #[id(11)]
    pub irq: bool,
    #[id(12)]
    pub watchdog: u8,
    #[id(13)]
    pub flip_x: bool,
    #[id(14)]
    pub flip_y: bool,
    #[id(15)]
    pub line: [u8; WIDTH],
    #[id(16)]
    pub meter_lines: [bool; 2],
    #[id(17)]
    pub meters: [u64; 2],
    #[id(18)]
    pub filter: Filter,
}

impl Registers {
    fn cold() -> Self {
        Self {
            tick: 0,
            phase: 0,
            clocks: [0; 2],
            bus: [Transaction::default(); 2],
            input: Ppi::RESET,
            sound: Ppi::RESET,
            contacts: [0; 3],
            enabled: false,
            nmi: false,
            edges: 0,
            irq: false,
            watchdog: 0,
            flip_x: false,
            flip_y: false,
            line: [0; WIDTH],
            meter_lines: [false; 2],
            meters: [0; 2],
            filter: Filter::RESET,
        }
    }
}

#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    config: Config,
    #[id(2)]
    pub(super) regs: Registers,
    #[id(3)]
    cpus: [Z80State; 2],
    #[id(4)]
    pub(super) ay: AySnapshot,
}

/// Board-local File payload. The two CPUs use their stable continuation
/// addresses in separate shared chunks.
#[derive(Clone, Copy, Pod)]
pub struct Latches {
    #[id(1)]
    config: Config,
    #[id(2)]
    regs: Registers,
    #[id(3)]
    ay: AySnapshot,
}

impl Scalars {
    #[must_use]
    pub fn holds(&self, inputs: crate::Inputs) -> bool {
        self.regs.contacts == inputs.contacts()
    }

    #[must_use]
    pub const fn latches(&self) -> Latches {
        Latches {
            config: self.config,
            regs: self.regs,
            ay: self.ay,
        }
    }

    pub fn set_latches(&mut self, value: Latches) {
        self.config = value.config;
        self.regs = value.regs;
        self.ay = value.ay;
    }

    /// Hash both CPUs on the same instance paths used by the file codec.
    pub fn cpu_hashes(&self, mut visit: impl FnMut([u8; 4], [u8; 4], u64)) {
        for (index, cpu) in [2, 3].into_iter().zip(&self.cpus) {
            let path = [index, 0, 0, 0];
            visit(
                path,
                Z80::CHUNK,
                top_state::scalar_hash(path, Z80::CHUNK, cpu),
            );
        }
    }

    /// # Errors
    /// Propagates incompatible Z80 state or continuation addresses.
    pub fn visit_cpus<V: top_state::file::Visitor>(
        &mut self,
        v: &mut V,
    ) -> Result<(), top_state::file::Error> {
        self.cpus[0].visit_file([2, 0, 0, 0], v)?;
        self.cpus[1].visit_file([3, 0, 0, 0], v)
    }

    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.regs.tick
    }
}

impl Board {
    /// Build from physical socket data, before data-line crossings.
    ///
    /// # Errors
    /// The main, sound, graphics and PROM spans must be 16 KiB, 8 KiB,
    /// 4 KiB and 32 bytes respectively.
    pub fn new(mut regions: Regions, dip: u8) -> Result<Self, RegionError> {
        let sockets = [
            &regions.main,
            &regions.sound,
            &regions.graphics,
            &regions.prom,
        ];
        let sizes = [
            (16384, RegionError::Main),
            (8192, RegionError::Sound),
            (4096, RegionError::Graphics),
            (32, RegionError::Prom),
        ];
        for (socket, (size, error)) in sockets.into_iter().zip(sizes) {
            if socket.len() != size {
                return Err(error);
            }
        }
        let config = Config {
            hashes: sockets.map(|s| xxh64(0, s)),
            dip,
            cpu_version: Z80::VERSION,
        };
        for byte in regions.sound[..2048]
            .iter_mut()
            .chain(&mut regions.graphics[2048..])
        {
            *byte = (*byte & !3) | ((*byte & 1) << 1) | ((*byte & 2) >> 1);
        }
        Ok(Self {
            config,
            palette: core::array::from_fn(|i| video::rgb(regions.prom[i])),
            regions,
            regs: Registers::cold(),
            cpus: [0, 1].map(|id| Z80::power_on(cpu(id), 0)),
            ay: AyChip::cold(AyVariant::Ay38910),
            work: memory(1, 2048),
            sound_ram: memory(2, 1024),
            tiles: memory(3, 1024),
            objects: memory(4, 256),
            frame: memory(5, WIDTH * HEIGHT * 3),
        })
    }

    /// Keep the oscillator phases, contacts, meters and volatile memory.
    pub fn reset(&mut self) {
        self.regs = Registers {
            tick: self.regs.tick,
            phase: self.regs.phase,
            clocks: self.regs.clocks,
            contacts: self.regs.contacts,
            meters: self.regs.meters,
            ..Registers::cold()
        };
        self.cpus = [0, 1].map(|id| Z80::power_on(cpu(id), self.regs.clocks[usize::from(id)]));
        self.ay = AyChip::cold(AyVariant::Ay38910);
    }

    #[must_use]
    pub fn scalars(&self) -> Scalars {
        Scalars {
            config: self.config,
            regs: self.regs,
            cpus: self.cpus.each_ref().map(|cpu| {
                let mut state = *cpu.state();
                cpu.save_scalars(&mut state);
                state
            }),
            ay: self.ay.snapshot(),
        }
    }
}

impl Stateful for Board {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"AFRG";
    const VERSION: u16 = 1;

    fn config(&self) -> &Config {
        &self.config
    }
    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }
    fn load_scalars(&mut self, src: &Scalars) {
        self.regs = src.regs;
        for (cpu, s) in self.cpus.iter_mut().zip(&src.cpus) {
            cpu.load_scalars(s);
        }
        self.ay.restore(&src.ay).expect("validated AY state");
    }

    fn validate(src: &Scalars, cfg: &Config) -> Result<(), StateError> {
        if src.config != *cfg {
            return Err(StateError::Identity);
        }
        let r = &src.regs;
        let sound = u128::from(r.tick) * u128::from(SOUND_NUM);
        let [pa, pb, pc] = r.contacts;
        let blanks = r.tick / crate::FRAME_TICKS
            + u64::from(r.tick % crate::FRAME_TICKS >= 240 * crate::LINE_TICKS);
        if r.clocks[0] != r.tick / 2
            || sound / u128::from(SOUND_DEN) != u128::from(r.clocks[1])
            || sound % u128::from(SOUND_DEN) != u128::from(r.phase)
            || r.watchdog >= 8
            || (r.nmi && (!r.enabled || r.edges == 0))
            || r.edges > blanks
            || u64::from(r.watchdog) > blanks
            || pa & !0xf5 != 0
            || pb & !0xf0 != 0
            || pc & !0x51 != 0
            || !r.input.valid()
            || !r.sound.valid()
            || !r.filter.valid()
            || r.line
                .iter()
                .any(|&v| v >= 32 || (v != 0 && v.trailing_zeros() >= 2))
        {
            return Err(StateError::InvalidScalar);
        }
        src.ay.validate_for(AyVariant::Ay38910)?;
        for id in [0, 1] {
            let i = usize::from(id);
            Z80::validate(&src.cpus[i], &cpu(id))?;
            let next = Z80::validate_transaction(&src.cpus[i], &r.bus[i], 0)?;
            // A local Z80 phase can skip ahead by at most one micro-op
            // (its T-state length is a byte). Never accept a stalled CPU.
            if !bus::valid(&r.bus[i], id, r.clocks[i])
                || next < r.clocks[i]
                || next > r.clocks[i] + u64::from(u8::MAX)
            {
                return Err(StateError::InvalidScalar);
            }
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
        for block in [
            &self.work,
            &self.sound_ram,
            &self.tiles,
            &self.objects,
            &self.frame,
        ] {
            visit(block);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut visit: F) {
        for block in [
            &mut self.work,
            &mut self.sound_ram,
            &mut self.tiles,
            &mut self.objects,
            &mut self.frame,
        ] {
            visit(block);
        }
    }
}
