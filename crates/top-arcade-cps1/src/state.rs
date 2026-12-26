// SPDX-License-Identifier: MPL-2.0
//! Canonical board cut. Immutable region identities and wiring are checked
//! before loading. The row cache is reconstructed from buffered OBJ RAM.

use crate::{
    AUDIO_HZ, Board, Cps1Variant, Inputs, MASTER_HZ, Outputs, Profile, SOUND_HZ,
    audio::{Latches, Sound},
    bus,
    video::{Control, Video},
};
use core::num::{NonZeroU32, NonZeroU64};
use top_bus::{RecordPhase, Transaction};
use top_m68000::{M68000, Registers as CpuRegisters};
use top_msm6295::Msm6295;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Stateful};
use top_time::{ClockDef, DomainId, Ratio, Time};
use top_ym2151::Ym2151;
use top_z80::{Silicon, Z80, Z80Config};

pub(crate) fn ram(key: u8, len: usize) -> MemBlock {
    MemBlock::new(
        MemId {
            path: [1, 0, 0, 0],
            key,
        },
        MemClass::Volatile,
        len,
    )
}

const POWER: CpuRegisters = CpuRegisters {
    d: [0; 8],
    a: [0; 7],
    usp: 0,
    ssp: 0,
    sr: 0x2700,
    au: 0,
    ird: 0,
    irc: 0,
};

const MAIN: top_m68000::Config = top_m68000::Config {
    master: 0,
    clock: ClockDef {
        domain: DomainId::Arcade,
        period: NonZeroU64::MIN,
        phase: 0,
        cost: Ratio::IDENTITY,
    },
};

const SOUND: Z80Config = Z80Config {
    master: 1,
    domain: DomainId::Arcade,
    period: NonZeroU32::MIN,
    silicon: Silicon::Nmos,
    private_ram_halt: false,
};

#[derive(Clone, Copy)]
pub struct Config {
    pub(crate) profile: Profile,
    pub(crate) dips: [u8; 3],
    pub(crate) hashes: [u64; 4],
}

#[derive(Clone, Copy, Pod)]
pub struct Registers {
    #[id(1)]
    pub(super) tick: u64,
    #[id(2)]
    pub(super) phases: [u32; 3],
    #[id(3)]
    pub(super) clocks: [u64; 2],
    #[id(4)]
    pub(super) cycles: [Transaction; 2],
    #[id(5)]
    pub(super) irq: bool,
    #[id(6)]
    pub(super) inputs: Inputs,
    #[id(7)]
    pub(super) outputs: Outputs,
    #[id(8)]
    video: Control,
    #[id(9)]
    audio: Latches,
    #[id(10)]
    profile: u8,
    #[id(11)]
    dips: [u8; 3],
    #[id(12)]
    hashes: [u64; 4],
    #[id(13)]
    versions: [u16; 3],
}

const VERSIONS: [u16; 3] = [M68000::VERSION, Z80::VERSION, Msm6295::VERSION];

#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    pub board: Registers,
    #[id(2)]
    pub main: top_m68000::Scalars,
    #[id(3)]
    pub z80: top_z80::Z80State,
    #[id(4)]
    pub fm: Ym2151,
    #[id(5)]
    pub oki: top_msm6295::State,
}

impl Scalars {
    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.board.tick
    }
}

impl Board {
    /// Construct a standard-sound board. Home DIP pins always read high.
    ///
    /// # Errors
    /// Reports the first region with a size inconsistent with the profile.
    pub fn new(
        profile: Profile,
        regions: crate::Regions,
        dips: [u8; 3],
    ) -> Result<Self, crate::RegionError> {
        let hashes = regions.identity(profile)?;
        let dips = if profile.variant() == Cps1Variant::Changer {
            [0xff; 3]
        } else {
            dips
        };
        let sound = Sound::new();
        Ok(Self {
            config: Config {
                profile,
                dips,
                hashes,
            },
            regions,
            regs: Registers {
                tick: 0,
                phases: [0; 3],
                clocks: [0; 2],
                cycles: [Transaction::default(); 2],
                irq: false,
                inputs: Inputs::IDLE,
                outputs: Outputs::IDLE,
                video: Control::RESET,
                audio: sound.levels,
                profile: profile as u8,
                dips,
                hashes,
                versions: VERSIONS,
            },
            main: M68000::power_on(MAIN, POWER, 0),
            z80: Z80::power_on(SOUND, 0),
            work: ram(1, 0x1_0000),
            video: Video::new(profile),
            sound,
        })
    }

    /// Restart the processors and sound devices on the current clock grid.
    /// This models a reset switch, preserving RAM, held inputs and meters.
    /// Exact reset fan-out and register levels are unresolved (U-5600).
    pub fn reset(&mut self) {
        self.main = M68000::power_on(MAIN, POWER, self.regs.clocks[0]);
        self.z80 = Z80::power_on(SOUND, self.regs.clocks[1]);
        self.regs.cycles = [Transaction::default(); 2];
        self.regs.irq = false;
        self.video.control = Control::RESET;
        self.video.invalidate();
        self.sound.reset();
    }

    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let mut state = Scalars {
            board: self.regs,
            main: M68000::scalar_seed(POWER, 0),
            z80: *self.z80.state(),
            fm: self.sound.fm,
            oki: top_msm6295::State::reset(true),
        };
        self.save_scalars(&mut state);
        state
    }
}

fn valid_clock(s: &Registers, profile: Profile) -> bool {
    [profile.main_hz(), SOUND_HZ, AUDIO_HZ]
        .into_iter()
        .enumerate()
        .all(|(i, hz)| {
            let total = u128::from(s.tick) * u128::from(hz);
            let divisor = u128::from(MASTER_HZ);
            total % divisor == u128::from(s.phases[i])
                && (i == 2 || total / divisor == u128::from(s.clocks[i]))
        })
}

fn valid_cycle(record: &Transaction, master: usize, clock: u64) -> bool {
    if !record.is_valid() {
        return false;
    }
    if record.phase() == RecordPhase::Idle {
        return true;
    }
    let req = record.req();
    let (timing, cost) = bus::schedule(req);
    record.phase() == RecordPhase::Granted
        && !record.is_abandoned()
        && usize::from(req.master) == master
        && req.request.domain == DomainId::Arcade
        && req.request.edge < clock
        && record.target() == 0
        && timing == record.timing()
        && cost == record.charged()
        && record.pending_effect().is_some_and(|edge| edge >= clock)
}

impl Stateful for Board {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"AC1B";
    const VERSION: u16 = 1;

    fn config(&self) -> &Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Scalars) {
        out.board = self.regs;
        out.board.video = self.video.control;
        out.board.audio = self.sound.levels;
        self.main.save_scalars(&mut out.main);
        self.z80.save_scalars(&mut out.z80);
        out.fm = self.sound.fm;
        self.sound.oki.save_scalars(&mut out.oki);
    }

    fn load_scalars(&mut self, src: &Scalars) {
        self.regs = src.board;
        self.video.control = src.board.video;
        self.video.invalidate();
        self.sound.levels = src.board.audio;
        self.main.load_scalars(&src.main);
        self.z80.load_scalars(&src.z80);
        self.sound.fm = src.fm;
        self.sound.oki.load_scalars(&src.oki);
    }

    fn validate(src: &Scalars, cfg: &Config) -> Result<(), StateError> {
        let s = &src.board;
        if s.hashes != cfg.hashes
            || s.profile != cfg.profile as u8
            || s.dips != cfg.dips
            || s.versions != VERSIONS
        {
            return Err(StateError::Identity);
        }
        if !src.fm.valid()
            || !valid_clock(s, cfg.profile)
            || !s.inputs.valid(cfg.profile.variant())
            || !s.outputs.valid(cfg.profile.variant())
            || !(-2048..=2047).contains(&s.audio.adpcm)
            || !s
                .cycles
                .iter()
                .enumerate()
                .all(|(i, record)| valid_cycle(record, i, s.clocks[i]))
        {
            return Err(StateError::InvalidScalar);
        }
        M68000::validate(&src.main, &MAIN)?;
        Z80::validate(&src.z80, &SOUND)?;
        Msm6295::validate(&src.oki, &())?;
        let main = M68000::validate_transaction(&src.main, MAIN, &s.cycles[0], 0)?;
        let sound = Z80::validate_transaction(&src.z80, &s.cycles[1], 0)?;
        if main < s.clocks[0] || sound < s.clocks[1] {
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
        visit(&self.work);
        visit(&self.sound.ram);
        visit(&self.video.gfx);
        visit(&self.video.palette);
        visit(&self.video.objects);
        visit(&self.video.frame);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut visit: F) {
        visit(&mut self.work);
        visit(&mut self.sound.ram);
        visit(&mut self.video.gfx);
        visit(&mut self.video.palette);
        visit(&mut self.video.objects);
        visit(&mut self.video.frame);
    }
}

impl Scalars {
    /// CPUs use stable form addresses in files. The board chunk has a
    /// separate name for each product, the chip schemas are shared.
    ///
    /// # Errors
    /// Propagates incompatible layouts and continuation addresses.
    pub fn visit_file<V: top_state::file::Visitor>(
        &mut self,
        tag: [u8; 4],
        v: &mut V,
    ) -> Result<(), top_state::file::Error> {
        use top_state::file::Schema;
        v.instance(
            [1, 0, 0, 0],
            &Schema {
                tag,
                version: Board::VERSION,
                previous: None,
            },
            &mut self.board,
        )?;
        self.main.visit_file([2, 0, 0, 0], v)?;
        self.z80.visit_file([3, 0, 0, 0], v)?;
        v.instance(
            [4, 0, 0, 0],
            &Schema {
                tag: *b"YM21",
                version: 1,
                previous: None,
            },
            &mut self.fm,
        )?;
        v.instance(
            [5, 0, 0, 0],
            &Schema {
                tag: Msm6295::CHUNK,
                version: Msm6295::VERSION,
                previous: None,
            },
            &mut self.oki,
        )
    }

    pub fn hashes(&self, tag: [u8; 4], mut f: impl FnMut([u8; 4], [u8; 4], u64)) {
        macro_rules! hash {
            ($index:literal,$tag:expr,$field:ident) => {{
                let path = [$index, 0, 0, 0];
                f(path, $tag, top_state::scalar_hash(path, $tag, &self.$field));
            }};
        }
        hash!(1, tag, board);
        hash!(2, M68000::CHUNK, main);
        hash!(3, Z80::CHUNK, z80);
        hash!(4, *b"YM21", fm);
        hash!(5, Msm6295::CHUNK, oki);
    }
}

#[test]
fn ym2151_layout_is_locked() {
    top_state::file::assert_locked_layout(*b"YM21", 1, top_state::file::layout::<Ym2151>());
}
