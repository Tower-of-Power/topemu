// SPDX-License-Identifier: MPL-2.0
//! Cuts of the sound section. Both clocks and the interrupt follow from the
//! tick. The owner checks that the tick agrees with the rest of the machine.

use super::{INT_TICKS, Profile, RegionError, Regions, Sound, Z80_TICKS, bus};
use core::num::NonZeroU32;
use top_bus::{RecordPhase, Transaction};
use top_dsp16::Dsp16;
use top_qsound::QSound;
use top_state::{MemBlock, MemClass, MemId, Pod, Put, StateError, Stateful};
use top_time::DomainId;
use top_z80::{Silicon, Z80, Z80Config};

const CPU: Z80Config = Z80Config {
    master: 0,
    domain: DomainId::Arcade,
    period: NonZeroU32::MIN,
    silicon: Silicon::Nmos,
    private_ram_halt: false,
};

const VERSIONS: [u16; 3] = [Z80::VERSION, Dsp16::VERSION, QSound::VERSION];

const fn id(root: u8, key: u8) -> MemId {
    MemId {
        path: [root, 0, 0, 0],
        key,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    root: u8,
    profile: Profile,
    hashes: [u64; 3],
}

impl Config {
    pub(super) fn empty(&self) -> bool {
        self.profile == Profile::Empty
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Registers {
    #[id(1)]
    pub(super) tick: u64,
    #[id(2)]
    pub(super) cycle: Transaction,
    #[id(3)]
    pub(super) interrupt: bool,
    #[id(4)]
    pub(super) bank: u8,
    #[id(5)]
    pub(super) latch: u8,
    /// The command waits, and NMI is high.
    #[id(6)]
    pub(super) pending: bool,
    #[id(7)]
    pub(super) nmi_edges: u64,
    #[id(8)]
    pub(super) dsp_stopped: bool,
    #[id(9)]
    profile: u8,
    #[id(10)]
    hashes: [u64; 3],
    #[id(11)]
    versions: [u16; 3],
}

impl Registers {
    fn reset(config: &Config, tick: u64) -> Self {
        Self {
            tick,
            cycle: Transaction::default(),
            interrupt: false,
            bank: 0,
            latch: 0,
            pending: false,
            nmi_edges: 0,
            dsp_stopped: false,
            profile: config.profile as u8,
            hashes: config.hashes,
            versions: VERSIONS,
        }
    }

    fn valid_cycle(&self, clock: u64) -> bool {
        let record = &self.cycle;
        if !record.is_valid() {
            return false;
        }
        if record.phase() == RecordPhase::Idle {
            return true;
        }
        let req = record.req();
        let (timing, clocks) = bus::schedule(req);
        record.phase() == RecordPhase::Granted
            && !record.is_abandoned()
            && req.master == CPU.master
            && req.request.domain == DomainId::Arcade
            && req.request.edge < clock
            && record.target() == 0
            && timing == record.timing()
            && clocks == record.charged()
            && record.pending_effect().is_some_and(|edge| edge >= clock)
    }
}

#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    pub board: Registers,
    #[id(2)]
    pub z80: top_z80::Z80State,
    #[id(3)]
    pub dsp: top_dsp16::State,
    #[id(4)]
    pub qsound: QSound,
}

impl Scalars {
    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.board.tick
    }

    /// Visit the section below `root`, the path that [`Sound::new`] got.
    ///
    /// # Errors
    /// Propagates rejected layouts and invalid continuation addresses.
    pub fn visit_file<V: top_state::file::Visitor>(
        &mut self,
        root: u8,
        v: &mut V,
    ) -> Result<(), top_state::file::Error> {
        use top_state::file::Schema;
        macro_rules! instance {
            ($index:literal, $chip:ty, $field:ident) => {
                v.instance(
                    [root, $index, 0, 0],
                    &Schema {
                        tag: <$chip>::CHUNK,
                        version: <$chip>::VERSION,
                        previous: None,
                    },
                    &mut self.$field,
                )
            };
        }
        instance!(1, Sound, board)?;
        self.z80.visit_file([root, 2, 0, 0], v)?;
        instance!(3, Dsp16, dsp)?;
        instance!(4, QSound, qsound)
    }

    /// The layouts below `root`, in the order of the fields.
    pub fn describe_instances<W: Put>(root: u8, w: &mut W) {
        w.put(&[root, 1, 0, 0]);
        w.put(&Sound::CHUNK);
        Sound::VERSION.put(w);
        Registers::describe(w);
        top_state::describe_instance::<Z80, _>([root, 2, 0, 0], w);
        top_state::describe_instance::<Dsp16, _>([root, 3, 0, 0], w);
        top_state::describe_instance::<QSound, _>([root, 4, 0, 0], w);
    }

    pub fn hashes(&self, root: u8, mut f: impl FnMut([u8; 4], [u8; 4], u64)) {
        macro_rules! hash {
            ($index:literal, $chip:ty, $field:ident) => {{
                let path = [root, $index, 0, 0];
                let tag = <$chip>::CHUNK;
                f(path, tag, top_state::scalar_hash(path, tag, &self.$field));
            }};
        }
        hash!(1, Sound, board);
        hash!(2, Z80, z80);
        hash!(3, Dsp16, dsp);
        hash!(4, QSound, qsound);
    }
}

#[test]
fn zn_sound_layout_is_locked() {
    use top_state::file::{assert_locked_layout, layout};
    assert_locked_layout(Sound::CHUNK, Sound::VERSION, layout::<Registers>());
}

impl Sound {
    /// Power on a fitted section. `root` is the first part of the path of
    /// its memories and chunks in the machine.
    ///
    /// # Errors
    /// Rejects a memory of the wrong length and, for [`Profile::Original`],
    /// a device dump with another hash.
    pub fn new(root: u8, profile: Profile, regions: Regions) -> Result<Self, RegionError> {
        let (media, hashes) = regions.prepare(profile)?;
        let config = Config {
            root,
            profile,
            hashes,
        };
        Ok(Self {
            config,
            media,
            regs: Registers::reset(&config, 0),
            z80: Z80::power_on(CPU, 0),
            dsp: Dsp16::new(id(root, 2)),
            qsound: QSound::new(),
            ram: MemBlock::new(id(root, 1), MemClass::Volatile, 0x1000),
        })
    }

    /// The reset line of the motherboard. Memory and the clocks carry on.
    pub fn reset(&mut self) {
        let tick = self.regs.tick;
        self.regs = Registers::reset(&self.config, tick);
        let clock = if self.config.empty() {
            0
        } else {
            tick.div_ceil(Z80_TICKS)
        };
        self.z80 = Z80::power_on(CPU, clock);
        self.dsp.reset();
        self.qsound.reset();
    }

    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let mut state = Scalars {
            board: self.regs,
            z80: *self.z80.state(),
            dsp: top_dsp16::State::power_on(),
            qsound: self.qsound,
        };
        self.save_scalars(&mut state);
        state
    }
}

impl Stateful for Sound {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"APZS";
    const VERSION: u16 = 1;

    fn config(&self) -> &Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Scalars) {
        out.board = self.regs;
        self.z80.save_scalars(&mut out.z80);
        self.dsp.save_scalars(&mut out.dsp);
        self.qsound.save_scalars(&mut out.qsound);
    }

    fn load_scalars(&mut self, src: &Scalars) {
        self.regs = src.board;
        self.z80.load_scalars(&src.z80);
        self.dsp.load_scalars(&src.dsp);
        self.qsound.load_scalars(&src.qsound);
    }

    fn validate(src: &Scalars, cfg: &Config) -> Result<(), StateError> {
        let s = &src.board;
        if s.hashes != cfg.hashes || s.profile != cfg.profile as u8 || s.versions != VERSIONS {
            return Err(StateError::Identity);
        }
        let clock = s.tick.div_ceil(Z80_TICKS);
        if s.bank > 15
            || (s.pending && s.nmi_edges == 0)
            || (s.interrupt && s.tick <= INT_TICKS)
            || (s.dsp_stopped && s.tick == 0)
            || !s.valid_cycle(clock)
        {
            return Err(StateError::InvalidScalar);
        }
        Z80::validate(&src.z80, &CPU)?;
        Dsp16::validate(&src.dsp, &())?;
        QSound::validate(&src.qsound, &())?;
        if cfg.empty() {
            // Nothing but the time moves, so the next check would fail.
            return if *s == Registers::reset(cfg, s.tick) && src.qsound == QSound::new() {
                Ok(())
            } else {
                Err(StateError::InvalidScalar)
            };
        }
        // The processor leads the board by one step at most, whose length
        // is a byte. Never accept one that waits far in the future.
        let next = Z80::validate_transaction(&src.z80, &s.cycle, 0)?;
        if next < clock || next - clock > u64::from(u8::MAX) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut visit: F) {
        visit(&self.ram);
        self.dsp.blocks(visit);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut visit: F) {
        visit(&mut self.ram);
        self.dsp.blocks_mut(visit);
    }
}
