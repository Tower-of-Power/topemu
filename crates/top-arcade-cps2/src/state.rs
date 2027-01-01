// SPDX-License-Identifier: MPL-2.0
//! Canonical cuts. Device phases derive from the exclusive board tick,
//! including the frame position and output sampler. Keep the display copy
//! and partial picture, but rebuild the decoded OBJ row after restore.

use crate::{
    Board, DOT_TICKS, EepromTiming, Inputs, MAIN_TICKS, Outputs, Panel, Profile, RegionError,
    Regions, bus, dot_at,
    video::{Control, Video},
};
use core::num::{NonZeroU32, NonZeroU64};
use top_bus::{AsyncIn, RecordPhase, Transaction};
use top_dsp16::Dsp16;
use top_eeprom_93c46::{Eeprom93c46, Organization};
use top_m68000::{M68000, Registers as CpuRegisters};
use top_qsound::QSound;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Stateful};
use top_time::{ClockDef, DomainId, Ratio, Time};
use top_z80::{Silicon, Z80, Z80Config};

fn id(key: u8) -> MemId {
    MemId {
        path: [1, 0, 0, 0],
        key,
    }
}

pub(super) fn ram(key: u8, len: usize) -> MemBlock {
    MemBlock::new(id(key), MemClass::Volatile, len)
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

const VERSIONS: [u16; 5] = [
    M68000::VERSION,
    Z80::VERSION,
    Dsp16::VERSION,
    QSound::VERSION,
    Eeprom93c46::VERSION,
];

#[derive(Clone, Copy)]
pub struct Config {
    pub(super) panel: Panel,
    pub(super) profile: Profile,
    timing: [u64; 4],
    hashes: [u64; 5],
}

impl Config {
    /// Stable execution profile and physical harness in launch identity.
    #[must_use]
    pub const fn wiring(self) -> [u8; 2] {
        [self.profile as u8, self.panel as u8]
    }
}

#[derive(Clone, Copy, Pod)]
pub struct Registers {
    #[id(1)]
    pub(super) tick: u64,
    #[id(2)]
    pub(super) cycles: [Transaction; 2],
    #[id(3)]
    pub(super) reset: AsyncIn,
    #[id(4)]
    pub(super) decided: u64,
    #[id(5)]
    pub(super) sound_irq: bool,
    #[id(6)]
    pub(super) bank: u8,
    #[id(7)]
    pub(super) dsp_stopped: bool,
    #[id(8)]
    pub(super) inputs: Inputs,
    #[id(9)]
    pub(super) outputs: Outputs,
    #[id(10)]
    profile: u8,
    #[id(11)]
    panel: u8,
    #[id(12)]
    timing: [u64; 4],
    #[id(13)]
    hashes: [u64; 5],
    #[id(14)]
    versions: [u16; 5],
}

#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    pub board: Registers,
    #[id(2)]
    video: Control,
    #[id(3)]
    pub main: top_m68000::Scalars,
    #[id(4)]
    pub z80: top_z80::Z80State,
    #[id(5)]
    pub dsp: top_dsp16::State,
    #[id(6)]
    pub qsound: QSound,
    #[id(7)]
    pub eeprom: top_eeprom_93c46::State,
}

impl Scalars {
    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.board.tick
    }

    /// Visit the board and its devices in cabinet path order. Both CPUs
    /// translate their continuations to stable addresses for files.
    ///
    /// # Errors
    /// Propagates rejected layouts and invalid continuation addresses.
    pub fn visit_file<V: top_state::file::Visitor>(
        &mut self,
        v: &mut V,
    ) -> Result<(), top_state::file::Error> {
        use top_state::file::Schema;
        macro_rules! instance {
            ($index:literal, $tag:expr, $version:expr, $field:ident) => {
                v.instance(
                    [$index, 0, 0, 0],
                    &Schema {
                        tag: $tag,
                        version: $version,
                        previous: None,
                    },
                    &mut self.$field,
                )
            };
        }
        instance!(1, Board::CHUNK, Board::VERSION, board)?;
        instance!(2, *b"AC2V", 1, video)?;
        self.main.visit_file([3, 0, 0, 0], v)?;
        self.z80.visit_file([4, 0, 0, 0], v)?;
        instance!(5, Dsp16::CHUNK, Dsp16::VERSION, dsp)?;
        instance!(6, QSound::CHUNK, QSound::VERSION, qsound)?;
        instance!(7, Eeprom93c46::CHUNK, Eeprom93c46::VERSION, eeprom)
    }

    pub fn hashes(&self, mut f: impl FnMut([u8; 4], [u8; 4], u64)) {
        macro_rules! hash {
            ($index:literal, $tag:expr, $field:ident) => {{
                let path = [$index, 0, 0, 0];
                f(path, $tag, top_state::scalar_hash(path, $tag, &self.$field));
            }};
        }
        hash!(1, Board::CHUNK, board);
        hash!(2, *b"AC2V", video);
        hash!(3, M68000::CHUNK, main);
        hash!(4, Z80::CHUNK, z80);
        hash!(5, Dsp16::CHUNK, dsp);
        hash!(6, QSound::CHUNK, qsound);
        hash!(7, Eeprom93c46::CHUNK, eeprom);
    }
}

#[test]
fn cps2_arcade_layouts_are_locked() {
    use top_state::file::{assert_locked_layout, layout};
    assert_locked_layout(Board::CHUNK, Board::VERSION, layout::<Registers>());
    assert_locked_layout(*b"AC2V", 1, layout::<Control>());
}

impl Board {
    /// Connect assembled media, a digital harness and one ×16 device.
    /// Programming delays are in board ticks (U-5642).
    ///
    /// # Errors
    /// Rejects malformed regions, a missing, short or erased configuration
    /// of a protected board and a missing or unverified production sound
    /// device before starting a CPU.
    pub fn new(
        profile: Profile,
        panel: Panel,
        regions: Regions,
        timing: EepromTiming,
        retained: &[u8; 128],
    ) -> Result<Self, RegionError> {
        Ok(Self::power_on(
            profile,
            panel,
            regions.prepare(profile)?,
            timing,
            retained,
        ))
    }

    pub(super) fn power_on(
        profile: Profile,
        panel: Panel,
        (media, hashes): (crate::media::Media, [u64; 5]),
        timing: EepromTiming,
        retained: &[u8; 128],
    ) -> Self {
        let config = Config {
            panel,
            profile,
            timing: [
                timing.write,
                timing.erase,
                timing.write_all,
                timing.erase_all,
            ],
            hashes,
        };
        Self {
            config,
            media,
            regs: Registers {
                tick: 0,
                cycles: [Transaction::default(); 2],
                reset: AsyncIn::default(),
                decided: 0,
                sound_irq: false,
                bank: 0,
                dsp_stopped: false,
                inputs: Inputs::IDLE,
                outputs: Outputs::POWER,
                profile: profile as u8,
                panel: panel as u8,
                timing: config.timing,
                hashes,
                versions: VERSIONS,
            },
            main: M68000::power_on(MAIN, POWER, 0),
            z80: Z80::power_on(SOUND, 0),
            dsp: Dsp16::new(id(10)),
            qsound: QSound::new(),
            eeprom: Eeprom93c46::new(id(11), Organization::X16, timing, retained),
            work: ram(1, 0x1_0000),
            shared: ram(2, 0x1000),
            private: ram(3, 0x1000),
            video: Video::new(),
        }
    }

    /// Cabinet reset retains memory, held switches, volume and meter totals.
    /// Drop CS without interrupting an EEPROM programming cycle.
    pub fn reset(&mut self) {
        let tick = self.tick();
        self.main = M68000::power_on(MAIN, POWER, tick.div_ceil(MAIN_TICKS));
        self.z80 = Z80::power_on(SOUND, tick.div_ceil(DOT_TICKS));
        self.regs.cycles = [Transaction::default(); 2];
        self.regs.reset = AsyncIn::default();
        self.regs.decided = 0;
        self.regs.bank = 0;
        self.regs.sound_irq = false;
        self.regs.dsp_stopped = false;
        self.regs.outputs.reset_latch();
        self.video.control = Control::RESET;
        self.video.invalidate();
        self.dsp.reset();
        self.qsound.reset();
        self.eeprom.drive(tick, false, false, false);
    }

    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let mut state = Scalars {
            board: self.regs,
            video: self.video.control,
            main: M68000::scalar_seed(POWER, 0),
            z80: *self.z80.state(),
            dsp: top_dsp16::State::power_on(),
            qsound: self.qsound,
            eeprom: top_eeprom_93c46::State::reset(Organization::X16),
        };
        self.save_scalars(&mut state);
        state
    }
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
        && (!record.is_abandoned() || master == 1)
        && usize::from(req.master) == master
        && req.request.domain == DomainId::Arcade
        && req.request.edge < clock
        && record.target() == 0
        && timing == record.timing()
        && cost == record.charged()
        && record.pending_effect().is_some_and(|edge| edge >= clock)
}

impl Registers {
    fn valid_reset(&self, edge: u64) -> bool {
        let reset = self.reset;
        reset.level == u8::from(self.outputs.sound_reset())
            && reset.since <= edge
            && self.decided <= reset.edge_id
            && reset.edge_id - self.decided <= 1
            && if reset.edge_id == 0 {
                reset == AsyncIn::default()
            } else if let Some(at) = reset.released {
                reset.level == 0 && (reset.since..=edge).contains(&at)
            } else {
                reset.level == 1
            }
    }
}

impl Stateful for Board {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"AC2B";
    const VERSION: u16 = 1;

    fn config(&self) -> &Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Scalars) {
        out.board = self.regs;
        out.video = self.video.control;
        self.main.save_scalars(&mut out.main);
        self.z80.save_scalars(&mut out.z80);
        self.dsp.save_scalars(&mut out.dsp);
        self.qsound.save_scalars(&mut out.qsound);
        self.eeprom.save_scalars(&mut out.eeprom);
    }

    fn load_scalars(&mut self, src: &Scalars) {
        self.regs = src.board;
        self.video.control = src.video;
        self.video.invalidate();
        self.main.load_scalars(&src.main);
        self.z80.load_scalars(&src.z80);
        self.dsp.load_scalars(&src.dsp);
        self.qsound.load_scalars(&src.qsound);
        self.eeprom.load_scalars(&src.eeprom);
    }

    fn validate(src: &Scalars, cfg: &Config) -> Result<(), StateError> {
        let s = &src.board;
        if s.hashes != cfg.hashes
            || s.profile != cfg.profile as u8
            || s.panel != cfg.panel as u8
            || s.timing != cfg.timing
            || s.versions != VERSIONS
        {
            return Err(StateError::Identity);
        }
        let main = s.tick.div_ceil(MAIN_TICKS);
        let sound = s.tick.div_ceil(DOT_TICKS);
        if s.bank > 15
            || s.inputs != s.inputs.connected(cfg.panel)
            || s.outputs.volume > 39
            || !s.valid_reset(sound)
            || !src.video.valid(dot_at(s.tick.saturating_sub(1)))
            || !valid_cycle(&s.cycles[0], 0, main)
            || !valid_cycle(&s.cycles[1], 1, sound)
        {
            return Err(StateError::InvalidScalar);
        }
        M68000::validate(&src.main, &MAIN)?;
        Z80::validate(&src.z80, &SOUND)?;
        Dsp16::validate(&src.dsp, &())?;
        QSound::validate(&src.qsound, &())?;
        Eeprom93c46::validate(&src.eeprom, &Organization::X16)?;
        if M68000::validate_transaction(&src.main, MAIN, &s.cycles[0], 0)? < main
            || Z80::validate_transaction(&src.z80, &s.cycles[1], s.decided)? < sound
        {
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
        visit(&self.shared);
        visit(&self.private);
        visit(&self.video.gfx);
        visit(&self.video.palette);
        for bank in &self.video.banks {
            visit(bank);
        }
        visit(&self.video.display);
        visit(&self.video.frame);
        self.dsp.blocks(&mut visit);
        self.eeprom.blocks(visit);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut visit: F) {
        visit(&mut self.work);
        visit(&mut self.shared);
        visit(&mut self.private);
        visit(&mut self.video.gfx);
        visit(&mut self.video.palette);
        for bank in &mut self.video.banks {
            visit(bank);
        }
        visit(&mut self.video.display);
        visit(&mut self.video.frame);
        self.dsp.blocks_mut(&mut visit);
        self.eeprom.blocks_mut(visit);
    }
}
