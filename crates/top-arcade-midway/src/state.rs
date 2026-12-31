// SPDX-License-Identifier: MPL-2.0
//! Board scalar paths follow docs/research/midway-mk/plan.md §4.
//! The CPU owns the only variable section, its graphics continuation stack.
//! Media fingerprints cover the complete supplied regions including U64's
//! trailer. Mutable battery contents have a separate durable memory block.

use crate::{
    AUDIO_PERIOD, Board, Clock, GspConfig, IoReg, WOLF, Y,
    bus::Pins,
    dma::Dma,
    sound::{Glue, Sound},
};
use top_adsp21xx::{Adsp21xx, Model};
use top_dcs::{DcsBoard, Variant};
use top_m6809::{M6809, M6809Config, M6809State};
use top_msm6295::Msm6295;
use top_pic16c5x::{Pic16c5x, Variant::Pic16c57};
use top_state::{
    Get, MemBlock, Pod, Put, ScalarState, StateError, Stateful,
    file::{self, FileMachine, Schema, Visitor},
};
use top_time::Time;
use top_tms34010::{INT_X1, Tms34010};
use top_ym2151::Ym2151;

#[derive(Clone, Copy, Pod, Eq, PartialEq)]
pub struct Config {
    #[id(1)]
    pub(super) model: u8,
    #[id(2)]
    pub(super) adpcm: bool,
    #[id(3)]
    pub(super) hashes: [u64; 5],
    #[id(4)]
    pub(super) watchdog: Option<u64>,
}

#[derive(Clone, Copy, Pod)]
struct Main {
    #[id(1)]
    config: Config,
    #[id(2)]
    clock: Clock,
    #[id(3)]
    pins: Pins,
    #[id(4)]
    dac: i16,
}
#[derive(Clone, Copy, Pod)]
struct Adpcm {
    #[id(1)]
    glue: Glue,
    #[id(2)]
    cpu: M6809State,
    #[id(3)]
    fm: Ym2151,
    #[id(4)]
    oki: top_msm6295::State,
}
impl Default for Adpcm {
    fn default() -> Self {
        Self {
            glue: Glue::default(),
            cpu: M6809State::POWER_ON,
            fm: Ym2151::default(),
            oki: top_msm6295::State::reset(true),
        }
    }
}
#[derive(Clone, Copy, Pod)]
struct Digital {
    #[id(1)]
    dcs: top_dcs::State,
    #[id(2)]
    dsp: top_adsp21xx::State,
}
impl Default for Digital {
    fn default() -> Self {
        Self {
            dcs: top_dcs::State::power_on(),
            dsp: top_adsp21xx::State::power_on(),
        }
    }
}
#[derive(Clone, Copy, Pod)]
struct Security {
    #[id(1)]
    state: top_pic16c5x::State,
}
impl Default for Security {
    fn default() -> Self {
        Self {
            state: top_pic16c5x::State::power_on(Pic16c57),
        }
    }
}
#[derive(Clone, Copy, Pod)]
struct Fixed {
    #[id(1)]
    board: Main,
    #[id(2)]
    dma: Dma,
    #[id(3)]
    adpcm: Option<Adpcm>,
    #[id(4)]
    digital: Option<Digital>,
    #[id(5)]
    pic: Option<Security>,
}

#[derive(Clone)]
pub struct Scalars {
    fixed: Fixed,
    cpu: top_tms34010::State,
}

impl ScalarState for Scalars {
    const FIXED_LEN: Option<usize> = None;
    fn write_scalars<B: Put>(&self, out: &mut B) {
        self.fixed.put(out);
        self.cpu.write_scalars(out);
    }
    fn read_scalars<B: Get>(&mut self, input: &mut B) -> Result<(), StateError> {
        let mut fixed = self.fixed;
        fixed.get(input)?;
        self.cpu.read_scalars(input)?;
        self.fixed = fixed;
        Ok(())
    }
    fn describe_scalars<B: Put>(out: &mut B) {
        Fixed::describe(out);
        top_tms34010::State::describe_scalars(out);
    }
    fn describe_file_scalars<B: Put>(out: &mut B) {
        Fixed::describe_file(out);
        top_tms34010::State::describe_file_scalars(out);
    }
    fn file_len(&self) -> usize {
        Fixed::FILE_LEN.saturating_add(self.cpu.file_len())
    }
    fn write_file_scalars<B: Put>(&self, out: &mut B) {
        self.fixed.put_file(out);
        self.cpu.write_file_scalars(out);
    }
    fn read_file_scalars<B: Get>(&mut self, input: &mut B) -> Result<(), StateError> {
        let mut fixed = self.fixed;
        fixed.get_file(input)?;
        self.cpu.read_file_scalars(input)?;
        self.fixed = fixed;
        Ok(())
    }
    fn heap_bytes(&self) -> usize {
        self.cpu.heap_bytes()
    }
}

impl<const M: u8> Board<M> {
    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let h = &self.hw;
        let mut fixed = Fixed {
            board: Main {
                config: h.config,
                clock: h.clock,
                pins: h.pins,
                dac: 0,
            },
            dma: h.video.dma,
            adpcm: None,
            digital: None,
            pic: h.pic.as_ref().map(|p| Security { state: *p.state() }),
        };
        match &h.sound {
            Sound::Williams(w) => {
                let mut a = Adpcm {
                    glue: w.bus.regs,
                    cpu: *w.cpu.state(),
                    fm: w.bus.fm,
                    ..Adpcm::default()
                };
                w.bus.oki.save_scalars(&mut a.oki);
                fixed.adpcm = Some(a);
            }
            Sound::Dcs(d) => {
                fixed.board.dac = d.sample;
                let mut digital = Digital::default();
                d.bus.0.save_scalars(&mut digital.dcs);
                d.cpu.save_scalars(&mut digital.dsp);
                fixed.digital = Some(digital);
            }
        }
        Scalars {
            fixed,
            cpu: self.cpu.snapshot(),
        }
    }
}

// Keep the file directory and per-instance determinism hashes in step.
macro_rules! chips {
    ($visit:ident, $fixed:ident, $cpu:expr $(, $mutable:ident)?) => {
        $visit!(
            2,
            if $fixed.board.config.model == Y {
                *b"AMYV"
            } else {
                *b"AMTV"
            },
            $fixed.dma
        );
        $visit!(3, Tms34010::CHUNK, $cpu);
        if let Some(a) = & $($mutable)? $fixed.adpcm {
            $visit!(4, *b"AMSA", a.glue);
            $visit!(5, M6809::CHUNK, a.cpu);
            $visit!(6, *b"YM21", a.fm);
            $visit!(7, Msm6295::CHUNK, a.oki);
        }
        if let Some(d) = & $($mutable)? $fixed.digital {
            $visit!(4, DcsBoard::CHUNK, d.dcs);
            $visit!(5, Adsp21xx::CHUNK, d.dsp);
        }
        if let Some(p) = & $($mutable)? $fixed.pic {
            $visit!(6, Pic16c5x::CHUNK, p.state);
        }
    };
}

impl Scalars {
    #[must_use]
    pub const fn inputs(&self) -> crate::Inputs {
        self.fixed.board.pins.inputs
    }

    pub fn hashes(&self, mut emit: impl FnMut([u8; 4], [u8; 4], u64)) {
        macro_rules! hash {
            ($unit:literal,$tag:expr,$body:expr) => {{
                let path = [$unit, 0, 0, 0];
                let chunk = $tag;
                emit(path, chunk, top_state::scalar_hash(path, chunk, &$body));
            }};
        }
        let f = &self.fixed;
        hash!(1, tag(f.board.config.model), f.board);
        chips!(hash, f, self.cpu);
    }

    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.fixed.board.clock.tick
    }

    /// Visit the active board and fitted chips in path order.
    /// # Errors
    /// Rejects missing chunks and incompatible schemas.
    pub fn visit_file(&mut self, v: &mut impl Visitor) -> Result<(), file::Error> {
        let f = &mut self.fixed;
        let config = f.board.config;
        macro_rules! visit {
            ($unit:literal,$tag:expr,$body:expr) => {
                v.section(
                    [$unit, 0, 0, 0],
                    &Schema {
                        tag: $tag,
                        version: if $tag == Adsp21xx::CHUNK {
                            Adsp21xx::VERSION
                        } else {
                            1
                        },
                        previous: None,
                    },
                    &mut $body,
                )?
            };
        }
        visit!(1, tag(config.model), f.board);
        if f.board.config != config {
            return Err(file::Error::Scalar(StateError::Identity));
        }
        chips!(visit, f, self.cpu, mut);
        Ok(())
    }
}
const fn tag(model: u8) -> [u8; 4] {
    match model {
        Y => *b"AMYB",
        WOLF => *b"AMWB",
        _ => *b"AMTB",
    }
}
impl<const M: u8> FileMachine for Board<M> {
    fn visit<V: Visitor>(s: &mut Scalars, v: &mut V) -> Result<(), file::Error> {
        s.visit_file(v)
    }
}

impl<const M: u8> Stateful for Board<M> {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = tag(M);
    const VERSION: u16 = 1;
    fn config(&self) -> &Config {
        &self.hw.config
    }
    fn positional_scalar_len(&self) -> usize {
        Fixed::WIRE_LEN + self.cpu.positional_scalar_len()
    }
    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }
    fn load_scalars(&mut self, s: &Scalars) {
        let h = &mut self.hw;
        let f = &s.fixed;
        self.cpu.load_scalars(&s.cpu);
        h.clock = f.board.clock;
        h.pins = f.board.pins;
        h.video.dma = f.dma;
        if let (Some(pic), Some(p)) = (&mut h.pic, &f.pic) {
            pic.load_scalars(&p.state);
        }
        match &mut h.sound {
            Sound::Williams(w) => {
                if let Some(a) = &f.adpcm {
                    w.bus.regs = a.glue;
                    w.bus.fm = a.fm;
                    w.bus.oki.load_scalars(&a.oki);
                    w.cpu.load_scalars(&a.cpu);
                }
            }
            Sound::Dcs(d) => {
                if let Some(digital) = &f.digital {
                    d.sample = f.board.dac;
                    d.bus.0.load_scalars(&digital.dcs);
                    d.cpu.load_scalars(&digital.dsp);
                }
            }
        }
    }
    fn validate(s: &Scalars, c: &Config) -> Result<(), StateError> {
        let f = &s.fixed;
        if f.board.config != *c
            || M != c.model
            || c.adpcm != f.adpcm.is_some()
            || c.adpcm == f.digital.is_some()
            || (M == WOLF) != f.pic.is_some()
        {
            return Err(StateError::Identity);
        }
        let k = f.board.clock;
        if k.gsp < k.tick
            || k.sound < k.tick
            || k.video < k.tick
            || k.video - k.tick > Self::VCLK
            || (M == WOLF && (k.pic < k.tick || k.pic - k.tick > 2400))
            || k.sound - k.tick > if c.adpcm { 336 } else { 120 }
            || s.cpu.int1_line != f.dma.irq
            || k.watchdog.is_some() != c.watchdog.is_some()
            || k.watchdog.is_some_and(|t| t < k.tick)
            || !k.mix.valid_at(k.tick, AUDIO_PERIOD)
            || !f.board.pins.valid()
            || !f.dma.valid(M == Y, k.tick)
            || (s.cpu.io[IoReg::Intpend.index()] & INT_X1 != 0) != f.dma.irq
        {
            return Err(StateError::InvalidScalar);
        }
        Tms34010::validate(&s.cpu, &GspConfig::STANDALONE)?;
        if let Some(a) = &f.adpcm {
            if !a.fm.valid() || !a.glue.valid(k.tick, k.sound) {
                return Err(StateError::InvalidScalar);
            }
            M6809::validate(&a.cpu, &M6809Config::MC6809E)?;
            Msm6295::validate(&a.oki, &())?;
        }
        if let Some(d) = &f.digital {
            let variant = if M == WOLF {
                Variant::Dcs8K
            } else {
                Variant::Dcs2K
            };
            DcsBoard::validate(&d.dcs, &variant)?;
            Adsp21xx::validate(&d.dsp, &Model::Adsp2105)?;
        }
        if let Some(p) = &f.pic {
            Pic16c5x::validate(&p.state, &top_pic16c5x::Config::new(Pic16c57))?;
        }
        Ok(())
    }
    fn validate_cut(s: &Scalars, c: &Config, cut: Time) -> Result<(), StateError> {
        if cut != Time::arcade(s.tick()) {
            return Err(StateError::InvalidScalar);
        }
        Self::validate(s, c)
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, mut visit: F) {
        let h = &self.hw;
        for b in [
            &h.work,
            &h.cmos,
            &h.video.vram,
            &h.video.palette,
            &h.video.frame,
            &h.video.shift,
        ] {
            visit(b);
        }
        match &h.sound {
            Sound::Williams(w) => {
                visit(&w.bus.ram);
                visit(&w.bus.hidden);
            }
            Sound::Dcs(d) => {
                d.bus.0.blocks(&mut visit);
                d.cpu.blocks(visit);
            }
        }
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut visit: F) {
        let h = &mut self.hw;
        for b in [
            &mut h.work,
            &mut h.cmos,
            &mut h.video.vram,
            &mut h.video.palette,
            &mut h.video.frame,
            &mut h.video.shift,
        ] {
            visit(b);
        }
        match &mut h.sound {
            Sound::Williams(w) => {
                visit(&mut w.bus.ram);
                visit(&mut w.bus.hidden);
            }
            Sound::Dcs(d) => {
                d.bus.0.blocks_mut(&mut visit);
                d.cpu.blocks_mut(visit);
            }
        }
    }
}
