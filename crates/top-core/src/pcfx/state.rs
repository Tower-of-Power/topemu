// SPDX-License-Identifier: MPL-2.0
//! PC-FX Slot, Positional and File state (ADR-0037 §8).
//!
//! ROM is immutable configuration. The CPU snapshot and the board grant have
//! independent encodings and must agree before any staged state can commit.

use alloc::vec::Vec;

use sha2::{Digest, Sha256};
use top_huc6270::{Vdc, VramGeometry};
use top_huc6271::{Rainbow, RainbowState};
use top_huc6272::KingState;
use top_huc6273::AuroraState;
use top_hucpsg::{Psg, PsgScalars};
use top_state::{
    Form, Get, MemBlock, MemId, Pod, Put, Scratch, StateError, Stateful,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy,
        Medium, PowerOn, Schema, Visitor,
    },
};
use top_time::{PcfxTimebase, Time};
use top_v810::{Cpu, Halt, Snapshot};

use super::{
    HuExeProgram, Pcfx, PcfxBoard, PcfxMachine, PcfxProfile, Q, RUN_HORIZON,
    backup::{CARD_PATH, INTERNAL_PATH},
    board::{
        PCFX_FXBMP_SIZE, PCFX_IRQ_HUC6273, PCFX_IRQ_KING, PCFX_IRQ_KPORT, PCFX_IRQ_TIMER,
        PCFX_IRQ_VDC_A, PCFX_IRQ_VDC_B, PCFX_RAM_SIZE,
    },
    bus::{BoardBus, Gates, Receipt},
    cd::{self, DriveState},
    fxga::{BOARD_PATH as FXGA_PATH, STRAPS},
    huc6261::{HUC6261_PATH, Huc6261, Huc6261State},
    input::KPort,
    machine::{ClockState, POLICY},
    soundbox::{self, SoundBox, mixer::Mixer},
    vdc::PATHS as VDC_PATHS,
    video::{CLOCK_CHUNK, CLOCK_PATH, VideoClock, vdc_clock},
};
use crate::{CdMedia, FrameSource, System};

pub(super) const RAM_PATH: [u8; 4] = *b"PCF0";
const CPU_PATH: [u8; 4] = *b"CPU0";
const INPUT_PATH: [u8; 4] = *b"INPT";
const MIXER_PATH: [u8; 4] = *b"MIX0";
type VdcScalars = [u8; Vdc::SCALAR_BYTES];
const BOARD: [u8; 4] = *b"PCFB";

const CD_PATH: [u8; 4] = *b"CD00";
const KING_PATH: [u8; 4] = *b"KING";
const RAINBOW_PATH: [u8; 4] = *b"RBOW";
const BOARD_VERSION: u16 = 2;
const AURORA_PATH: [u8; 4] = *b"AURA";
const FXGA_SCHEMA: Schema<u64> = Schema {
    tag: FXGA_PATH,
    version: 1,
    previous: None,
};
const FXGA_POLICY: &[u8] = b"pcfxga/aurora/epoch-2/tie-1/video-2/parallel-1";
const MIXER_VERSION: u16 = soundbox::mixer::VERSION;

pub struct Parameters {
    pub(super) profile: PcfxProfile,
    bios: [u8; 20],
    medium: Vec<Medium>,
    pub(super) program: Option<HuExeProgram>,
}

impl Clone for Parameters {
    fn clone(&self) -> Self {
        Self {
            profile: self.profile,
            bios: self.bios,
            program: self.program.clone(),
            medium: self
                .medium
                .iter()
                .map(|m| Medium {
                    hash: m.hash,
                    len: m.len,
                })
                .collect(),
        }
    }
}

impl Parameters {
    pub(super) fn new(
        profile: PcfxProfile,
        bios: [u8; 20],
        image: &[u8],
        discs: &[CdMedia],
        program: Option<&HuExeProgram>,
    ) -> Self {
        let mut medium = Vec::with_capacity(discs.len() + 1);
        medium.push(Medium {
            hash: Sha256::digest(image).into(),
            len: image.len() as u64,
        });
        medium.extend(discs.iter().map(|disc| {
            let mut hash = Sha256::new();
            hash.update(disc.identity());
            hash.update(disc.media_digest());
            hash.update(disc.lead_out().to_le_bytes());
            for track in disc.tracks() {
                hash.update(track.start.to_le_bytes());
                hash.update(track.index_one.to_le_bytes());
                hash.update([u8::from(track.data)]);
            }
            Medium {
                hash: hash.finalize().into(),
                len: u64::from(disc.lead_out()) * 2448,
            }
        }));
        Self {
            profile,
            bios,
            medium,
            program: program.cloned(),
        }
    }

    fn fxga(&self) -> bool {
        self.profile.board() == PcfxBoard::Fxga
    }

    fn policy(&self) -> &'static [u8] {
        if self.fxga() { FXGA_POLICY } else { POLICY }
    }

    fn disc_count(&self) -> usize {
        self.medium.len() - 1
    }

    fn geometry(&self) -> [u8; 15] {
        let mut bytes = [0; 15];
        bytes[0] = self.profile.board() as u8;
        bytes[1] = self.profile.bios() as u8;
        bytes[2] = 2;
        bytes[3..7].copy_from_slice(
            &u32::try_from(PCFX_RAM_SIZE)
                .expect("stock DRAM size")
                .to_le_bytes(),
        );
        if self.profile.fxbmp() {
            bytes[7..11].copy_from_slice(
                &u32::try_from(PCFX_FXBMP_SIZE)
                    .expect("stock backup card size")
                    .to_le_bytes(),
            );
            bytes[11..15].copy_from_slice(&0xe800_0000u32.to_le_bytes());
        }
        bytes
    }

    pub(super) fn fingerprint(&self) -> [u8; 16] {
        let mut hash = Sha256::new();
        hash.update(self.policy());
        if self.fxga() {
            hash.update(STRAPS.bits().to_le_bytes());
            if let Some(program) = &self.program {
                hash.update(program.identity);
            }
        }
        hash.update(self.bios);
        hash.update(self.geometry());
        hash.update(top_v810::BEHAVIOUR_REV.to_le_bytes());
        for medium in &self.medium[1..] {
            hash.update(medium.hash);
            hash.update(medium.len.to_le_bytes());
        }
        let mut result = [0; 16];
        result.copy_from_slice(&hash.finalize()[..16]);
        result
    }

    fn identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        let geometry = self.geometry();
        let cpu = file::layout::<Snapshot>().to_le_bytes();
        let straps = STRAPS.bits().to_le_bytes();
        let program = self
            .program
            .as_ref()
            .map_or(&[][..], |program| program.identity.as_slice());
        let fields = [
            IdentityField {
                name: "composition",
                bytes: self.policy(),
            },
            IdentityField {
                name: "BIOS SHA-1",
                bytes: &self.bios,
            },
            IdentityField {
                name: "board geometry",
                bytes: &geometry,
            },
            IdentityField {
                name: "V810 continuation",
                bytes: &cpu,
            },
            IdentityField {
                name: "Aurora straps",
                bytes: &straps,
            },
            IdentityField {
                name: "HuEXE launch",
                bytes: program,
            },
        ];
        f(&Identity {
            major: 0,
            release: 1,
            power: PowerOn::default(),
            fields: &fields[..if self.fxga() { 6 } else { 4 }],
            manifest: &self.medium,
        })
    }
}

#[derive(Clone, Copy, Pod)]
struct Board {
    #[id(1)]
    clock: ClockState,
    #[id(2)]
    gates: Gates,
    #[id(3)]
    mounted: Option<u8>,
}

#[derive(Clone, Copy, Pod)]
pub struct PcfxScalars {
    #[id(1)]
    card: Option<u64>,
    #[id(2)]
    internal: u64,
    #[id(3)]
    cpu: Snapshot,
    #[id(4)]
    input: KPort,
    #[id(5)]
    mixer: Mixer,
    #[id(6)]
    board: Board,
    #[id(7)]
    encoder: Huc6261State,
    #[id(8)]
    king: KingState,
    #[id(9)]
    cd: DriveState,
    #[id(10)]
    rainbow: RainbowState,
    #[id(11)]
    sound: SoundBox,
    #[id(12)]
    vdc: [VdcScalars; 2],
    #[id(13)]
    video: VideoClock,
    #[id(14)]
    psg: PsgScalars,
    #[id(15)]
    aurora: Option<AuroraState>,
    #[id(16)]
    parallel: Option<u64>,
}

impl PcfxMachine {
    pub(super) fn scalars(&self) -> PcfxScalars {
        let mut encoder = Huc6261State::RESET;
        self.bus.encoder.save_scalars(&mut encoder);
        let vdc = self.bus.vdc.each_ref().map(|chip| {
            let mut scalar = [0; Vdc::SCALAR_BYTES];
            chip.encode_scalar(&mut scalar)
                .expect("fixed VDC scalar length");
            scalar
        });
        PcfxScalars {
            card: self.bus.card.as_ref().map(|card| card.generation),
            internal: self.bus.internal.generation,
            cpu: self.cpu.snapshot(),
            input: self.bus.kport,
            mixer: self.mixer,
            board: Board {
                clock: self.clock,
                gates: self.bus.gates,
                mounted: self.bus.drive.mounted,
            },
            encoder,
            video: self.bus.video,
            vdc,
            king: *self.bus.king.state(),
            cd: self.bus.drive.state(),
            rainbow: self.bus.rainbow.0.state(),
            sound: self.bus.sound,
            psg: self.bus.psg.scalars(),
            aurora: self.bus.fxga.as_ref().map(|fxga| fxga.aurora.state()),
            parallel: self.bus.fxga.as_ref().map(|fxga| fxga.parallel),
        }
    }
}

fn cpu(s: &PcfxScalars) -> Result<Cpu, StateError> {
    let mut cpu = Cpu::new();
    cpu.restore(s.cpu, s.board.clock.receipt.map(Receipt::state))?;
    Ok(cpu)
}

impl Stateful for PcfxMachine {
    type Scalars = PcfxScalars;
    type Config = Parameters;
    const CHUNK: [u8; 4] = BOARD;
    const VERSION: u16 = BOARD_VERSION;

    fn config(&self) -> &Parameters {
        &self.params
    }

    fn save_scalars(&self, out: &mut PcfxScalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &PcfxScalars) {
        self.cpu = cpu(s).expect("validated V810 snapshot and receipt");
        self.clock = s.board.clock;
        self.settle_until = self.clock.king_at + super::Q;
        self.bus.gates = s.board.gates;
        self.bus.kport = s.input;
        self.bus.encoder.load_scalars(&s.encoder);
        self.bus.video = s.video;
        for (chip, scalar) in self.bus.vdc.iter_mut().zip(&s.vdc) {
            chip.restore_scalar(scalar)
                .expect("validated VDC continuation");
        }
        self.mixer = s.mixer;
        self.bus
            .king
            .load_state(s.king)
            .expect("validated KING continuation");
        self.bus
            .drive
            .load_state(&s.cd)
            .expect("validated CD continuation");
        self.bus.drive.mounted = s.board.mounted;
        self.bus.rainbow.0.load_scalars(&s.rainbow);
        self.bus.sound = s.sound;
        self.bus.psg.load_scalars(&s.psg);
        if let Some(fxga) = &mut self.bus.fxga {
            fxga.aurora
                .load_state(&s.aurora.expect("validated FXGA profile"))
                .expect("validated Aurora continuation");
            fxga.parallel = s.parallel.expect("validated FXGA profile");
        }
        // The presentation integrator restarts from the loaded history.
        if let Some((_, monitor)) = &mut self.monitor {
            *monitor = s.mixer;
        }
        self.bus.internal.generation = s.internal;
        if let Some(card) = &mut self.bus.card {
            card.generation = s.card.unwrap_or_default();
        }
    }

    fn validate(s: &PcfxScalars, config: &Parameters) -> Result<(), StateError> {
        cpu(s)?;
        if config.fxga() != s.aurora.is_some() || config.fxga() != s.parallel.is_some() {
            return Err(StateError::InvalidScalar);
        }
        if let Some(aurora) = &s.aurora {
            aurora.validate()?;
        }
        s.king.validate()?;
        s.cd.validate()?;
        Rainbow::validate(&s.rainbow, &())?;
        Huc6261::validate(&s.encoder, &())?;
        s.sound.validate()?;
        // The held level also depends on wave RAM, so only its bounds are
        // checkable here.
        s.mixer.validate()?;
        Psg::validate(&s.psg, &soundbox::PSG_CONFIG)?;
        if (config.profile.fxbmp() != s.card.is_some())
            || s.board.clock.reset != s.cpu.reset_pending()
            || s.board.clock.locked != s.cpu.caxi_bus_locked()
            || s.board
                .mounted
                .is_some_and(|index| usize::from(index) >= config.disc_count() || s.cd.tray_open())
            || s.board.clock.handler.is_some_and(|pc| pc & 1 != 0)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &PcfxScalars, config: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, config)?;
        let c = s.board.clock;
        let edge = cut.edge;
        if !PcfxTimebase.is_live(cut)
            || edge > RUN_HORIZON
            || c.ordinal > edge
            || !s.board.gates.valid(edge)
            || !s.input.valid(edge)
            || !s.video.valid(edge, &s.encoder)
            || !super::valid_clock_deadline(c.king_at, edge, Q - 1)
            || s.mixer.index() != edge.div_ceil(PcfxTimebase::SAMPLE).saturating_sub(1)
            || s.mixer.at() > edge.saturating_sub(1)
            || s.sound.next_due_half() < edge.div_ceil(Q / 2)
            || s.sound.next_due_half() - edge.div_ceil(Q / 2) > soundbox::BASE_PERIOD_HALF
            || [s.card.unwrap_or_default(), s.internal]
                .iter()
                .any(|&generation| {
                    generation
                        > edge / Q + c.host_ordinal.saturating_mul(2).min(RUN_HORIZON / Q) + 1
                })
        {
            return Err(StateError::InvalidScalar);
        }
        let mut prior = None;
        let mut empty = false;
        for (index, event) in c.host.iter().enumerate() {
            if let Some(event) = event {
                let key = (event.at, event.ordinal);
                if empty
                    || event.at < edge
                    || event.ordinal >= c.host_ordinal
                    || c.host[..index]
                        .iter()
                        .flatten()
                        .any(|prior| prior.ordinal == event.ordinal)
                    || !event.valid(config.disc_count())
                    || prior.is_some_and(|p| p >= key)
                {
                    return Err(StateError::InvalidScalar);
                }
                prior = Some(key);
            } else {
                empty = true;
            }
        }
        let current_cpu = cpu(s)?;
        let mut vdc_lines = 0;
        for (scalar, irq) in s.vdc.iter().zip([PCFX_IRQ_VDC_A, PCFX_IRQ_VDC_B]) {
            let (last, level) = Vdc::scalar_status(scalar, VramGeometry::PcFx)
                .map_err(|_| StateError::InvalidScalar)?;
            let previous = c.king_at.saturating_sub(Q);
            let expected = (c.king_at != 0 && (s.video.reset == 0 || s.video.reset < previous))
                .then(|| vdc_clock(previous));
            if last != expected {
                return Err(StateError::InvalidScalar);
            }
            vdc_lines |= u8::from(level) << irq;
        }
        let lines = vdc_lines
            | (u8::from(s.aurora.as_ref().is_some_and(AuroraState::irq_line)) << PCFX_IRQ_HUC6273)
            | (u8::from(s.king.irq_level()) << PCFX_IRQ_KING)
            | (u8::from(s.input.irq) << PCFX_IRQ_KPORT)
            | (u8::from(s.board.gates.timer.irq()) << PCFX_IRQ_TIMER);
        if current_cpu.interrupts() != s.board.gates.irq.pins(lines) {
            return Err(StateError::InvalidScalar);
        }
        if let Some(receipt) = c.receipt {
            let beat = receipt.grant().beat;
            if !BoardBus::validate_receipt(receipt, s.board.gates, edge, c.ordinal, config.fxga())
                || (receipt.result.is_none() && c.cpu_at != receipt.effect)
                || (beat.write.is_some() && receipt.result.is_some_and(|data| data != 0))
            {
                return Err(StateError::InvalidScalar);
            }
        }
        if c.cpu_at == u64::MAX {
            if current_cpu.halt() == Halt::Running || c.receipt.is_some() || c.reset {
                return Err(StateError::InvalidScalar);
            }
        } else {
            let distance = c
                .receipt
                .filter(|r| r.result.is_none())
                .map_or(Q, |r| u64::from(r.wait) * Q);
            if !super::valid_clock_deadline(c.cpu_at, edge, distance) {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        if let Some(fxga) = &self.bus.fxga {
            fxga.aurora.memory().into_iter().for_each(&mut f);
        }
        f(&self.bus.internal.cells);
        if let Some(card) = &self.bus.card {
            f(&card.cells);
        }
        f(self.bus.drive.buffer_block());
        f(self.bus.king.kram());
        f(&self.bus.dram);
        self.bus.psg.blocks(&mut f);
        self.bus.rainbow.0.blocks(&mut f);
        self.bus.encoder.blocks(&mut f);
        for chip in &self.bus.vdc {
            chip.stamped_blocks(&mut f);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        if let Some(fxga) = &mut self.bus.fxga {
            fxga.aurora.memory_mut().into_iter().for_each(&mut f);
        }
        f(&mut self.bus.internal.cells);
        if let Some(card) = &mut self.bus.card {
            f(&mut card.cells);
        }
        f(self.bus.drive.buffer_block_mut());
        f(self.bus.king.kram_mut());
        f(&mut self.bus.dram);
        self.bus.psg.blocks_mut(&mut f);
        self.bus.rainbow.0.blocks_mut(&mut f);
        self.bus.encoder.blocks_mut(&mut f);
        for chip in &mut self.bus.vdc {
            chip.stamped_blocks_mut(&mut f);
        }
    }

    fn validate_block_wire(
        &self,
        id: MemId,
        wire: &[u8],
        s: &PcfxScalars,
        cut: Time,
    ) -> Result<(), StateError> {
        // Every other block is free-form; the PSG checks its own wave RAM.
        self.bus.psg.validate_block_wire(id, wire, &s.psg, cut)
    }

    fn describe_instances<W: Put>(w: &mut W) {
        describe(w, true, false);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        describe(w, self.params.profile.fxbmp(), self.params.fxga());
    }

    fn positional_scalar_len(&self) -> usize {
        PcfxScalars::WIRE_LEN - 2 * <Option<u64>>::WIRE_LEN - <Option<AuroraState>>::WIRE_LEN
            + if self.params.fxga() {
                u64::WIRE_LEN + AuroraState::WIRE_LEN
            } else {
                0
            }
            + if self.params.profile.fxbmp() {
                u64::WIRE_LEN
            } else {
                0
            }
    }

    fn put_positional<W: Put>(&self, s: &PcfxScalars, w: &mut W) {
        if let Some(aurora) = &s.aurora {
            aurora.put(w);
        }
        s.internal.put(w);
        if let Some(card) = s.card {
            card.put(w);
        }
        s.cd.put(w);
        s.cpu.put(w);
        if let Some(parallel) = s.parallel {
            parallel.put(w);
        }
        s.input.put(w);
        s.king.put(w);
        s.mixer.put(w);
        s.board.put(w);
        s.psg.put(w);
        s.rainbow.put(w);
        s.sound.put(w);
        s.encoder.put(w);
        s.vdc.put(w);
        s.video.put(w);
    }

    fn get_positional<R: Get>(&self, s: &mut PcfxScalars, r: &mut R) -> Result<(), StateError> {
        s.aurora = self.bus.fxga.as_ref().map(|fxga| fxga.aurora.state());
        if let Some(aurora) = &mut s.aurora {
            aurora.get(r)?;
        }
        s.internal.get(r)?;
        s.card = None;
        if self.params.profile.fxbmp() {
            let mut generation = 0u64;
            generation.get(r)?;
            s.card = Some(generation);
        }
        s.cd.get(r)?;
        s.cpu.get(r)?;
        s.parallel = None;
        if self.params.fxga() {
            let mut parallel = 0u64;
            parallel.get(r)?;
            s.parallel = Some(parallel);
        }
        s.input.get(r)?;
        s.king.get(r)?;
        s.mixer.get(r)?;
        s.board.get(r)?;
        s.psg.get(r)?;
        s.rainbow.get(r)?;
        s.sound.get(r)?;
        s.encoder.get(r)?;
        s.vdc.get(r)?;
        s.video.get(r)
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &PcfxScalars, f: F) {
        hash(s, f);
    }
}

fn hash(s: &PcfxScalars, mut f: impl FnMut([u8; 4], [u8; 4], u64)) {
    fn one(
        f: &mut impl FnMut([u8; 4], [u8; 4], u64),
        path: [u8; 4],
        tag: [u8; 4],
        value: &impl Pod,
    ) {
        f(path, tag, top_state::scalar_hash(path, tag, value));
    }
    if let Some(aurora) = &s.aurora {
        one(&mut f, AURORA_PATH, top_huc6273::CHUNK, aurora);
    }
    one(&mut f, INTERNAL_PATH, *b"FXBI", &s.internal);
    if let Some(card) = s.card {
        one(&mut f, CARD_PATH, *b"FXBM", &card);
    }
    one(&mut f, CD_PATH, cd::SCHEMA.tag, &s.cd);
    one(&mut f, CPU_PATH, *b"V810", &s.cpu);
    if let Some(parallel) = s.parallel {
        one(&mut f, FXGA_PATH, FXGA_SCHEMA.tag, &parallel);
    }
    one(&mut f, INPUT_PATH, *b"FXIN", &s.input);
    one(&mut f, KING_PATH, top_huc6272::CHUNK, &s.king);
    one(&mut f, MIXER_PATH, *b"FXMX", &s.mixer);
    one(&mut f, RAM_PATH, BOARD, &s.board);
    one(&mut f, Psg::PATH, Psg::CHUNK, &s.psg);
    one(&mut f, RAINBOW_PATH, Rainbow::CHUNK, &s.rainbow);
    one(&mut f, soundbox::PATH, soundbox::CHUNK, &s.sound);
    one(&mut f, HUC6261_PATH, Huc6261::CHUNK, &s.encoder);
    for (path, scalar) in VDC_PATHS.into_iter().zip(&s.vdc) {
        one(&mut f, path, Vdc::CHUNK_ID, scalar);
    }
    one(&mut f, CLOCK_PATH, CLOCK_CHUNK, &s.video);
}

fn describe(w: &mut impl Put, card: bool, fxga: bool) {
    fn one<T: Pod>(w: &mut impl Put, path: [u8; 4], tag: [u8; 4], version: u16) {
        w.put(&path);
        w.put(&tag);
        version.put(w);
        T::describe(w);
    }
    w.put(b"PCFP");
    if fxga {
        one::<AuroraState>(w, AURORA_PATH, top_huc6273::CHUNK, top_huc6273::VERSION);
    }
    one::<u64>(w, INTERNAL_PATH, *b"FXBI", 1);
    if card {
        one::<u64>(w, CARD_PATH, *b"FXBM", 1);
    }
    one::<DriveState>(w, CD_PATH, cd::SCHEMA.tag, cd::SCHEMA.version);
    one::<Snapshot>(w, CPU_PATH, *b"V810", 1);
    if fxga {
        one::<u64>(w, FXGA_PATH, FXGA_SCHEMA.tag, FXGA_SCHEMA.version);
    }
    one::<KPort>(w, INPUT_PATH, *b"FXIN", 1);
    one::<KingState>(w, KING_PATH, top_huc6272::CHUNK, top_huc6272::VERSION);
    one::<Mixer>(w, MIXER_PATH, *b"FXMX", MIXER_VERSION);
    one::<Board>(w, RAM_PATH, BOARD, BOARD_VERSION);
    one::<PsgScalars>(w, Psg::PATH, Psg::CHUNK, Psg::VERSION);
    one::<RainbowState>(w, RAINBOW_PATH, Rainbow::CHUNK, Rainbow::VERSION);
    one::<SoundBox>(w, soundbox::PATH, soundbox::CHUNK, soundbox::VERSION);
    one::<Huc6261State>(w, HUC6261_PATH, Huc6261::CHUNK, Huc6261::VERSION);
    for path in VDC_PATHS {
        one::<VdcScalars>(w, path, Vdc::CHUNK_ID, Vdc::CHUNK_VERSION);
    }
    one::<VideoClock>(w, CLOCK_PATH, CLOCK_CHUNK, 1);
}

impl FileMachine for PcfxMachine {
    fn visit<V: Visitor>(s: &mut PcfxScalars, v: &mut V) -> Result<(), Error> {
        visit(s, v)
    }

    fn visit_configured<V: Visitor>(&self, s: &mut PcfxScalars, v: &mut V) -> Result<(), Error> {
        if self.params.profile.fxbmp() {
            s.card = Some(s.card.unwrap_or_default());
        } else {
            s.card = None;
        }
        if let Some(fxga) = &self.bus.fxga {
            s.aurora.get_or_insert_with(|| fxga.aurora.state());
            s.parallel.get_or_insert(0);
        } else {
            s.aurora = None;
            s.parallel = None;
        }
        visit(s, v)
    }
}

fn visit(s: &mut PcfxScalars, v: &mut impl Visitor) -> Result<(), Error> {
    fn one<T: Pod>(
        v: &mut impl Visitor,
        path: [u8; 4],
        tag: [u8; 4],
        version: u16,
        value: &mut T,
    ) -> Result<(), Error> {
        v.instance(
            path,
            &Schema {
                tag,
                version,
                previous: None,
            },
            value,
        )
    }
    if let Some(aurora) = &mut s.aurora {
        v.instance(AURORA_PATH, &top_huc6273::SCHEMA, aurora)?;
    }
    one(v, INTERNAL_PATH, *b"FXBI", 1, &mut s.internal)?;
    if let Some(card) = &mut s.card {
        one(v, CARD_PATH, *b"FXBM", 1, card)?;
    }
    v.instance(CD_PATH, &cd::SCHEMA, &mut s.cd)?;
    one(v, CPU_PATH, *b"V810", 1, &mut s.cpu)?;
    if let Some(parallel) = &mut s.parallel {
        v.instance(FXGA_PATH, &FXGA_SCHEMA, parallel)?;
    }
    one(v, INPUT_PATH, *b"FXIN", 1, &mut s.input)?;
    v.instance(KING_PATH, &top_huc6272::SCHEMA, &mut s.king)?;
    one(v, MIXER_PATH, *b"FXMX", MIXER_VERSION, &mut s.mixer)?;
    one(v, RAM_PATH, BOARD, BOARD_VERSION, &mut s.board)?;
    one(v, Psg::PATH, Psg::CHUNK, Psg::VERSION, &mut s.psg)?;
    v.instance(RAINBOW_PATH, &top_huc6271::SCHEMA, &mut s.rainbow)?;
    one(
        v,
        soundbox::PATH,
        soundbox::CHUNK,
        soundbox::VERSION,
        &mut s.sound,
    )?;
    one(
        v,
        HUC6261_PATH,
        Huc6261::CHUNK,
        Huc6261::VERSION,
        &mut s.encoder,
    )?;
    for (path, scalar) in VDC_PATHS.into_iter().zip(&mut s.vdc) {
        one(v, path, Vdc::CHUNK_ID, Vdc::CHUNK_VERSION, scalar)?;
    }
    one(v, CLOCK_PATH, CLOCK_CHUNK, 1, &mut s.video)
}

pub struct PcfxFileTools {
    scratch: Scratch<PcfxMachine>,
    directory: Directory,
    pub bound: usize,
}

impl System<Pcfx> {
    #[must_use]
    pub const fn pcfx_positional_len(&self) -> usize {
        top_state::fixed_size_bound(&self.machine)
    }

    #[must_use]
    pub fn pcfx_replay_fingerprint(&self) -> [u8; 16] {
        self.machine.sys.params.fingerprint()
    }

    /// SHA-256 and length of the BIOS image in the machine.
    #[must_use]
    pub fn pcfx_bios_identity(&self) -> ([u8; 32], u64) {
        let bios = &self.machine.sys.params.medium[0];
        (bios.hash, bios.len)
    }

    /// # Errors
    /// Refuses a provisional cut or short output buffer.
    pub fn pcfx_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<PcfxMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// # Errors
    /// Refuses invalid identity, layout or continuations before applying them.
    pub fn pcfx_decode(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<PcfxMachine>,
    ) -> Result<(), StateError> {
        top_state::decode(&mut self.machine, Form::Positional, bytes, scratch)?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// # Errors
    /// Refuses unrepresentable state buffer sizes.
    pub fn pcfx_file_tools(&self) -> Result<PcfxFileTools, Error> {
        let mut scratch = self.state_scratch();
        let (bound, chunks) = self
            .machine
            .sys
            .params
            .identity(|id| file::buffer_requirements(&self.machine, id, &mut scratch))?;
        Ok(PcfxFileTools {
            scratch,
            directory: Directory::try_new(chunks)?,
            bound,
        })
    }

    /// # Errors
    /// Refuses an unregistered schema, provisional cut or short output buffer.
    pub fn pcfx_save_file(
        &self,
        out: &mut [u8],
        tools: &mut PcfxFileTools,
    ) -> Result<usize, Error> {
        self.machine
            .sys
            .params
            .identity(|id| file::encode(&self.machine, id, out, &mut tools.scratch))
    }

    /// # Errors
    /// Refuses mismatched identity or invalid scalars without touching live state.
    pub fn pcfx_load_file(
        &mut self,
        bytes: &[u8],
        tools: &mut PcfxFileTools,
    ) -> Result<LoadReport, Error> {
        let params = self.machine.sys.params.clone();
        let report = params.identity(|id| {
            file::decode(
                &mut self.machine,
                id,
                bytes,
                &mut tools.scratch,
                &mut tools.directory,
                MediaPolicy::Require,
            )
        })?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(report)
    }
}
