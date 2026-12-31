// SPDX-License-Identifier: MPL-2.0
//! `Stateful` implementation for [`NesMachine`] and private deterministic Core1
//! snapshot fixture (`Core1Snapshot`) for split/restore tests.
//!
//! Portable and positional images use the NESB family (ADR-0029 §7).
//! Family BASIC adds an optional NESK chunk and working tape memory.
//! Datach adds NDAT for the reader, leaving NESC unchanged on every board.
//! J.Y. Company ASIC boards add NJYC, leaving NESC unchanged on every board.
//! Family Noraebang (mapper 515) adds NOPL for its YM2413 clone, leaving NESC unchanged.
//! 3D-BLOCK (mapper 355) adds NPIC for its microcontroller, leaving NESC unchanged.

use alloc::{boxed::Box, vec::Vec};
use core::fmt;
use sha2::{Digest, Sha256};
use top_6502::{Cpu, Rp2a03, Rp2a07, Snapshot as CpuSnapshot};
use top_apu::{ApuState, ExpansionAudioRouting, NesMixerRevision, Resampler};
use top_io::nes::{
    FamilyTrainerState, FourScoreState, Hori4PlayersState, MicInputMode, MultitapMode,
    NesExpansionDevice, NesPortDevice, PowerPadState, SnesMouseState, VausState,
    ZAPPER_APERTURE_HEIGHT, ZapperState, ZapperTrigger,
};
use top_nes::{
    family_basic::{self, FamilyBasicState, NesTapeImage},
    joy::JoyPortsState,
    three_d_block::{NPIC_CHUNK, NPIC_VERSION, ThreeDBlockState},
    vrc7_audio::{NVRC_CHUNK, NVRC_VERSION, Vrc7AudioState},
    ym2413_audio::{NOPL_CHUNK, NOPL_VERSION, Ym2413AudioState},
};
use top_state::{
    Form, Get, MemBlock, Pod, Put, Scratch, StateError, Stateful, Xxh64,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy,
        PowerOn, Schema, Visitor,
    },
};
use top_time::{DomainId, NesTimebase, Time};

use crate::System;

use super::{
    CassetteKey, DatachState, FamilyBasicKey, FdsBoard, FdsDiskEvent, JyCompanyState, NESC_CHUNK,
    NESC_VERSION, Nes, NesBoard, NesBoardTrait, NesCartState, RicohCpu, apu_stub,
    dma::DmaState,
    ext::{NesExt, NesStateExt},
    machine::{NesBoardScalars, NesMachine, NesPowerOnError},
    owner,
    ppu_regs::PpuRegState,
    profile::{NesConfig, NesConsoleProfile, PowerOnRamPattern},
    shutter::Shutter,
    sunsoft5b::Sunsoft5bAudio,
};

const DATACH_PATH: [u8; 4] = [8, 0, 0, 0];
const DATACH_CHUNK: [u8; 4] = *b"NDAT";
const DATACH_VERSION: u16 = 1;

const JY_PATH: [u8; 4] = [9, 0, 0, 0];
const JY_CHUNK: [u8; 4] = *b"NJYC";
const JY_VERSION: u16 = 1;

const YM2413_PATH: [u8; 4] = [10, 0, 0, 0];

const PIC_PATH: [u8; 4] = [11, 0, 0, 0];

const CORE1_MAGIC: [u8; 4] = *b"NC1S";
const CORE1_VERSION: u16 = 6;

/// Complete scalar snapshot of a Core1 [`NesMachine`].
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct NesScalars {
    #[id(1)]
    pub cpu: CpuSnapshot,
    #[id(2)]
    pub ppu: top_ppu::PpuState,
    #[id(3)]
    pub apu: ApuState,
    #[id(4)]
    pub joy: JoyPortsState,
    #[id(5)]
    pub board: NesBoardScalars,
    #[id(6)]
    pub dma: DmaState,
    #[id(7)]
    pub mixer: Resampler,
    #[id(8)]
    pub expansion_sample: i16,
    #[id(9)]
    pub cart: top_cart::nes::NesCartState,
    #[id(10)]
    shutter: Shutter,
}

#[cfg(test)]
impl NesScalars {
    /// Positional start of the cart within the core scalar bundle.
    pub(super) const CART_OFFSET: usize =
        Self::WIRE_LEN - Shutter::WIRE_LEN - NesCartState::WIRE_LEN;
}

impl NesMachine {
    #[must_use]
    pub(crate) fn scalars(&self) -> NesScalars {
        let mut cart = self.cart.save_state();
        if let Some(sunsoft5b) = self.audio.save_sunsoft5b() {
            cart.sunsoft5b = sunsoft5b;
        }
        NesScalars {
            cpu: self.cpu.snapshot(),
            ppu: self.ppu.state,
            apu: self.apu.snapshot(),
            joy: self.joy,
            board: self.board,
            dma: self.dma.state,
            mixer: self.mixer,
            expansion_sample: self.expansion_sample(),
            cart,
            shutter: self.shutter,
        }
    }
}

impl Stateful for NesMachine {
    type Scalars = NesSnapshotScalars;
    type Config = NesConfig;
    const CHUNK: [u8; 4] = *b"NESB";
    const VERSION: u16 = 7;

    fn config(&self) -> &NesConfig {
        &self.config
    }

    fn save_scalars(&self, out: &mut NesSnapshotScalars) {
        *out = self.continuation();
    }

    fn load_scalars(&mut self, src: &NesSnapshotScalars) {
        self.load_core_scalars(&src.bus.core);
        self.host = src.bus.host;
        if let (Some(vrc7), Some(state)) = (&mut self.vrc7_audio, &src.bus.vrc7_audio) {
            vrc7.load_state(state);
            self.audio.set_sample(vrc7.held_sample());
        }
        if let Some(device) = &mut self.family_basic {
            device.state = src.family_basic;
        }
        if let (NesBoard::Tier2(board), Some(state)) = (&mut self.cart, src.datach) {
            board.restore_datach(state);
        }
        if let (NesBoard::Tier2(board), Some(state)) = (&mut self.cart, src.jy) {
            board.restore_jy(state);
        }
        if let (Some(ym2413), Some(state)) = (&mut self.ym2413_audio, &src.ym2413_audio) {
            ym2413.load_state(state);
            self.audio.set_sample(ym2413.held_sample());
        }
        if let (Some(unit), Some(state)) = (&mut self.three_d_block, &src.three_d_block) {
            unit.load_state(state);
        }
    }

    fn validate(s: &NesSnapshotScalars, config: &NesConfig) -> Result<(), StateError> {
        Self::validate_core(&s.bus.core, config)?;
        s.bus.host.validate(*config)?;
        if let Some(vrc7) = &s.bus.vrc7_audio {
            if s.bus.core.cart.kind != 10
                || vrc7.sound_disable != s.bus.core.cart.vrc7.sound_disable
                || s.bus.core.expansion_sample != vrc7.held_stem
            {
                return Err(StateError::InvalidScalar);
            }
            vrc7.validate_shape(config.profile.timing())?;
        }
        let expect_ym2413 = s.bus.core.cart.kind == 12 && s.bus.core.cart.tier2.mapper() == 515;
        if s.ym2413_audio.is_some() != expect_ym2413 {
            return Err(StateError::InvalidScalar);
        }
        if let Some(ym2413) = &s.ym2413_audio {
            if s.bus.core.expansion_sample != ym2413.held_stem {
                return Err(StateError::InvalidScalar);
            }
            ym2413.validate_shape(config.profile.timing())?;
        }
        s.validate_devices(*config, s.bus.core.mixer.at())
    }

    fn validate_cut(
        s: &NesSnapshotScalars,
        config: &NesConfig,
        cut: Time,
    ) -> Result<(), StateError> {
        s.bus.host.validate(*config)?;
        if s.bus.host.next_edge() < cut.edge {
            return Err(StateError::InvalidScalar);
        }
        Self::validate_core_cut(&s.bus.core, config, cut)?;
        if let Some(vrc7) = &s.bus.vrc7_audio {
            if s.bus.core.cart.kind != 10
                || vrc7.sound_disable != s.bus.core.cart.vrc7.sound_disable
                || s.bus.core.expansion_sample != vrc7.held_stem
            {
                return Err(StateError::InvalidScalar);
            }
            vrc7.validate_at_cut(config.profile.timing(), cut.edge)?;
        }
        let expect_ym2413 = s.bus.core.cart.kind == 12 && s.bus.core.cart.tier2.mapper() == 515;
        if s.ym2413_audio.is_some() != expect_ym2413 {
            return Err(StateError::InvalidScalar);
        }
        if let Some(ym2413) = &s.ym2413_audio {
            if s.bus.core.expansion_sample != ym2413.held_stem {
                return Err(StateError::InvalidScalar);
            }
            ym2413.validate_at_cut(config.profile.timing(), cut.edge)?;
        }
        s.validate_devices(*config, cut.edge)?;
        validate_receipt(&s.bus.core, *config, cut.edge)
    }

    fn describe_instances<W: Put>(w: &mut W) {
        w.put(&[0; 4]);
        w.put(&Self::CHUNK);
        Self::VERSION.put(w);
        NesBusContinuation::describe(w);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        Self::describe_instances(w);
        if self.config.family_basic {
            w.put(&family_basic::PATH);
            w.put(&family_basic::CHUNK);
            family_basic::VERSION.put(w);
            FamilyBasicState::describe(w);
        }
        if self.cart.datach_state().is_some() {
            w.put(&DATACH_PATH);
            w.put(&DATACH_CHUNK);
            DATACH_VERSION.put(w);
            DatachState::describe(w);
        }
        if self.cart.jy_state().is_some() {
            w.put(&JY_PATH);
            w.put(&JY_CHUNK);
            JY_VERSION.put(w);
            JyCompanyState::describe(w);
        }
        if self.ym2413_audio.is_some() {
            w.put(&YM2413_PATH);
            w.put(&NOPL_CHUNK);
            NOPL_VERSION.put(w);
            Ym2413AudioState::describe(w);
        }
        if self.three_d_block.is_some() {
            w.put(&PIC_PATH);
            w.put(&NPIC_CHUNK);
            NPIC_VERSION.put(w);
            ThreeDBlockState::describe(w);
        }
    }

    fn positional_scalar_len(&self) -> usize {
        NesBusContinuation::WIRE_LEN
            + if self.config.family_basic {
                FamilyBasicState::WIRE_LEN
            } else {
                0
            }
            + if self.cart.datach_state().is_some() {
                DatachState::WIRE_LEN
            } else {
                0
            }
            + if self.cart.jy_state().is_some() {
                JyCompanyState::WIRE_LEN
            } else {
                0
            }
            + if self.ym2413_audio.is_some() {
                Ym2413AudioState::WIRE_LEN
            } else {
                0
            }
            + if self.three_d_block.is_some() {
                ThreeDBlockState::WIRE_LEN
            } else {
                0
            }
    }

    fn put_positional<W: Put>(&self, scalars: &NesSnapshotScalars, w: &mut W) {
        scalars.bus.put(w);
        if self.config.family_basic {
            scalars.family_basic.put(w);
        }
        if let Some(state) = &scalars.datach {
            state.put(w);
        }
        if let Some(state) = &scalars.jy {
            state.put(w);
        }
        if let Some(state) = &scalars.ym2413_audio {
            state.put(w);
        }
        if let Some(state) = &scalars.three_d_block {
            state.put(w);
        }
    }

    fn scalar_instances<F: FnMut([u8; 4], top_state::ChunkId, u64)>(
        scalars: &NesSnapshotScalars,
        mut f: F,
    ) {
        f(
            [0; 4],
            Self::CHUNK,
            top_state::scalar_hash([0; 4], Self::CHUNK, &scalars.bus),
        );
        if scalars.family_basic.fitted() {
            f(
                family_basic::PATH,
                family_basic::CHUNK,
                top_state::scalar_hash(
                    family_basic::PATH,
                    family_basic::CHUNK,
                    &scalars.family_basic,
                ),
            );
        }
        if let Some(state) = &scalars.datach {
            f(
                DATACH_PATH,
                DATACH_CHUNK,
                top_state::scalar_hash(DATACH_PATH, DATACH_CHUNK, state),
            );
        }
        if let Some(state) = &scalars.jy {
            f(
                JY_PATH,
                JY_CHUNK,
                top_state::scalar_hash(JY_PATH, JY_CHUNK, state),
            );
        }
        if let Some(state) = &scalars.ym2413_audio {
            f(
                YM2413_PATH,
                NOPL_CHUNK,
                top_state::scalar_hash(YM2413_PATH, NOPL_CHUNK, state),
            );
        }
        if let Some(state) = &scalars.three_d_block {
            f(
                PIC_PATH,
                NPIC_CHUNK,
                top_state::scalar_hash(PIC_PATH, NPIC_CHUNK, state),
            );
        }
    }

    fn get_positional<R: Get>(
        &self,
        scalars: &mut NesSnapshotScalars,
        r: &mut R,
    ) -> Result<(), StateError> {
        scalars.bus.get(r)?;
        scalars.family_basic = FamilyBasicState::ABSENT;
        if self.config.family_basic {
            scalars.family_basic.get(r)?;
        }
        scalars.datach = self.cart.datach_state();
        if let Some(state) = &mut scalars.datach {
            state.get(r)?;
        }
        scalars.jy = self.cart.jy_state();
        if let Some(state) = &mut scalars.jy {
            state.get(r)?;
        }
        scalars.ym2413_audio = self.ym2413_audio.as_ref().map(|_| Ym2413AudioState::cold());
        if let Some(state) = &mut scalars.ym2413_audio {
            state.get(r)?;
        }
        scalars.three_d_block = self
            .three_d_block
            .as_ref()
            .map(|_| ThreeDBlockState::cold());
        if let Some(state) = &mut scalars.three_d_block {
            state.get(r)?;
        }
        self.validate_mounted(scalars)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        // Strictly ascending `(path, key)` order:
        // ([0,0,0,0], 1) < ([2,0,0,0], 1..=3) < ([3,0,0,0], 1..=4)
        // < ([7,0,0,0], 1). FDS disk and MMC5 ExRAM occupy cartridge
        // path slots on their respective boards.
        f(&self.wram);
        f(&self.ppu.ciram);
        f(&self.ppu.oam);
        f(&self.ppu.palette);
        if let Some(prg_ram) = self.cart.prg_ram_block() {
            f(prg_ram);
        }
        if let Some(chr_ram) = self.cart.chr_ram_block() {
            f(chr_ram);
        }
        if let Some(extra_prg_ram) = self.cart.extra_prg_ram_block() {
            f(extra_prg_ram);
        }
        if let Some(board) = self.cart.fds() {
            f(board.disk_block());
        }
        if let Some(exram) = self.cart.exram_block() {
            f(exram);
        }
        if let Some(device) = &self.family_basic {
            f(&device.tape);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.wram);
        f(&mut self.ppu.ciram);
        f(&mut self.ppu.oam);
        f(&mut self.ppu.palette);
        if let Some(prg_ram) = self.cart.prg_ram_block_mut() {
            f(prg_ram);
        }
        if let Some(chr_ram) = self.cart.chr_ram_block_mut() {
            f(chr_ram);
        }
        if let Some(extra_prg_ram) = self.cart.extra_prg_ram_block_mut() {
            f(extra_prg_ram);
        }
        if let Some(board) = self.cart.fds_mut() {
            f(board.disk_block_mut());
        }
        if let Some(exram) = self.cart.exram_block_mut() {
            f(exram);
        }
        if let Some(device) = &mut self.family_basic {
            f(&mut device.tape);
        }
    }
}

impl NesMachine {
    fn validate_mounted(&self, scalars: &NesSnapshotScalars) -> Result<(), StateError> {
        if scalars.bus.vrc7_audio.is_some() != self.vrc7_audio.is_some() {
            return Err(StateError::InvalidScalar);
        }
        self.validate_cart_and_audio(&scalars.bus.core)?;
        if let NesBoard::Tier2(board) = &self.cart
            && !board.valid_datach_pins(&scalars.bus.core.cart.tier2, scalars.datach.as_ref())
        {
            return Err(StateError::InvalidScalar);
        }
        if scalars.jy.is_some() != self.cart.jy_state().is_some() {
            return Err(StateError::InvalidScalar);
        }
        if scalars.ym2413_audio.is_some() != self.ym2413_audio.is_some()
            || scalars.three_d_block.is_some() != self.three_d_block.is_some()
        {
            return Err(StateError::InvalidScalar);
        }
        if scalars.bus.host.events.iter().any(|event| {
            event
                .event(self.config.profile)
                .is_some_and(|event| !event.supported_by(self.cart.fds()))
        }) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn load_core_scalars(&mut self, src: &NesScalars) {
        self.cpu
            .restore(&src.cpu)
            .expect("validated Ricoh CPU snapshot");
        self.ppu.state = src.ppu;
        if let Some(extra) = &mut self.extra_sprites {
            extra.clear();
        }
        self.apu
            .restore(&src.apu)
            .expect("validated NES APU snapshot");
        self.mixer = src.mixer;
        self.joy = src.joy;
        self.shutter = src.shutter;
        self.board = src.board;
        self.dma.state = src.dma;
        self.cart
            .load_state(&src.cart)
            .expect("validated NES cartridge state");
        self.audio.restore(
            self.cart.audio_sample().unwrap_or(src.expansion_sample),
            &src.cart.sunsoft5b,
        );
    }

    fn validate_cart_and_audio(&self, core: &NesScalars) -> Result<(), StateError> {
        self.cart.validate_state(&core.cart)?;
        self.cart
            .validate_expansion_sample(core.expansion_sample, &core.cart)?;
        self.audio
            .validate_sunsoft5b(&core.cart.sunsoft5b, core.expansion_sample)
    }

    fn validate_core(s: &NesScalars, config: &NesConfig) -> Result<(), StateError> {
        if config.profile.is_pal_cpu() {
            Cpu::<Rp2a07>::validate(&s.cpu, &())?;
        } else {
            Cpu::<Rp2a03>::validate(&s.cpu, &())?;
        }
        s.ppu.validate(config.profile.timing())?;
        s.apu.validate(apu_stub::revision(config.profile))?;
        s.mixer.validate(config.profile.timing())?;
        s.joy.validate(config.profile)?;
        if !s.shutter.write_seen && s.shutter.picture_eye.is_some() {
            return Err(StateError::InvalidScalar);
        }
        s.dma.validate()?;
        if (s.joy.oe_hold_mask & !s.dma.oe_active) != 0 {
            return Err(StateError::InvalidScalar);
        }
        s.cart.validate_structural()?;
        if s.cart.kind == 4 {
            Sunsoft5bAudio::validate_state(&s.cart.sunsoft5b)?;
        }
        Ok(())
    }

    fn validate_core_cut(s: &NesScalars, config: &NesConfig, cut: Time) -> Result<(), StateError> {
        Self::validate_core(s, config)?;
        let tb = NesTimebase::new(config.profile.timing());
        if !tb.is_live(cut) || s.mixer.at() != cut.edge {
            return Err(StateError::InvalidScalar);
        }
        s.joy.validate_cut(config.profile, cut.edge)?;
        s.board.validate(cut.edge)?;
        Ok(())
    }
}

/// Errors produced by the private Core1 snapshot fixture codec.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Core1SnapshotError {
    /// Snapshot magic or version does not match the Core1 fixture.
    InvalidEnvelope,
    /// Snapshot payload ended unexpectedly or had trailing garbage.
    Truncated,
    /// Trailing XXH64 checksum did not match payload bytes.
    ChecksumMismatch,
    /// Console profile, media SHA-256, or RAM geometry does not match the live machine.
    IdentityMismatch,
    /// Underlying scalar or cut validation failed.
    InvalidState(StateError),
}

impl fmt::Display for Core1SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::InvalidEnvelope => f.write_str("invalid Core1 NES snapshot envelope"),
            Self::Truncated => f.write_str("truncated Core1 NES snapshot"),
            Self::ChecksumMismatch => f.write_str("Core1 NES snapshot checksum mismatch"),
            Self::IdentityMismatch => f.write_str("Core1 NES snapshot identity mismatch"),
            Self::InvalidState(err) => write!(f, "invalid Core1 NES snapshot state: {err:?}"),
        }
    }
}

impl core::error::Error for Core1SnapshotError {}

impl From<StateError> for Core1SnapshotError {
    fn from(error: StateError) -> Self {
        Self::InvalidState(error)
    }
}

/// Private deterministic Core1 snapshot fixture for split/restore tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Core1Snapshot {
    pub profile: NesConsoleProfile,
    pub expansion_routing: ExpansionAudioRouting,
    pub mixer_revision: NesMixerRevision,
    pub cut: Time,
    pub payload_sha256: [u8; 32],
    pub scalars: NesScalars,
    pub wram: Box<[u8]>,
    pub ciram: Box<[u8]>,
    pub oam: Box<[u8]>,
    pub palette: Box<[u8]>,
    pub prg_ram: Box<[u8]>,
    pub chr_ram: Box<[u8]>,
}

struct VecPut(Vec<u8>);

impl Put for VecPut {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

impl Core1Snapshot {
    /// Capture the full deterministic Core1 machine state at `cut`.
    ///
    /// # Errors
    /// Refuses boards outside the Core1 fixture format.
    pub(crate) fn capture(machine: &NesMachine, cut: Time) -> Result<Self, Core1SnapshotError> {
        if machine.config.family_basic {
            return Err(Core1SnapshotError::IdentityMismatch);
        }
        let cart = machine
            .cart
            .nrom()
            .ok_or(Core1SnapshotError::IdentityMismatch)?;
        Ok(Self {
            profile: machine.config.profile,
            expansion_routing: machine.config.expansion_routing,
            mixer_revision: machine.config.mixer_revision,
            cut,
            payload_sha256: cart.payload_sha256(),
            scalars: machine.scalars(),
            wram: Box::<[u8]>::from(machine.wram.bytes()),
            ciram: Box::<[u8]>::from(machine.ppu.ciram.bytes()),
            oam: Box::<[u8]>::from(machine.ppu.oam.bytes()),
            palette: Box::<[u8]>::from(machine.ppu.palette.bytes()),
            prg_ram: cart
                .prg_ram_block()
                .map_or_else(|| Box::<[u8]>::from(&[][..]), |b| Box::from(b.bytes())),
            chr_ram: cart
                .chr_ram_block()
                .map_or_else(|| Box::<[u8]>::from(&[][..]), |b| Box::from(b.bytes())),
        })
    }

    /// Encode this snapshot deterministically into bytes with a trailing XXH64 checksum.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = VecPut(Vec::new());
        out.put(&CORE1_MAGIC);
        CORE1_VERSION.put(&mut out);
        (self.profile as u8).put(&mut out);
        self.expansion_routing.wire_id().put(&mut out);
        self.mixer_revision.wire_id().put(&mut out);
        (self.cut.domain as u8).put(&mut out);
        self.cut.edge.put(&mut out);
        out.put(&self.payload_sha256);
        self.scalars.cpu.put(&mut out);
        self.scalars.ppu.put(&mut out);
        self.scalars.apu.put(&mut out);
        self.scalars.joy.put(&mut out);
        self.scalars.board.put(&mut out);
        self.scalars.dma.put(&mut out);
        self.scalars.mixer.put(&mut out);
        self.scalars.expansion_sample.put(&mut out);
        self.scalars.shutter.put(&mut out);
        put_block(&self.wram, &mut out);
        put_block(&self.ciram, &mut out);
        put_block(&self.oam, &mut out);
        put_block(&self.palette, &mut out);
        put_block(&self.prg_ram, &mut out);
        put_block(&self.chr_ram, &mut out);
        let checksum = xxh64_slice(&out.0);
        checksum.put(&mut out);
        out.0
    }

    /// Decode and verify a Core1 fixture byte stream.
    ///
    /// # Errors
    /// Rejects malformed envelopes, truncated data, bad checksums, or foreign domains.
    pub fn decode(bytes: &[u8]) -> Result<Self, Core1SnapshotError> {
        if bytes.len() < 8 {
            return Err(Core1SnapshotError::Truncated);
        }
        let (body, tail) = bytes.split_at(bytes.len() - 8);
        let expected_crc =
            u64::from_be_bytes(tail.try_into().map_err(|_| Core1SnapshotError::Truncated)?);
        if xxh64_slice(body) != expected_crc {
            return Err(Core1SnapshotError::ChecksumMismatch);
        }

        let mut reader = body;
        let mut magic = [0u8; 4];
        magic
            .get(&mut reader)
            .map_err(|_| Core1SnapshotError::Truncated)?;
        if magic != CORE1_MAGIC {
            return Err(Core1SnapshotError::InvalidEnvelope);
        }
        let mut version = 0u16;
        version
            .get(&mut reader)
            .map_err(|_| Core1SnapshotError::Truncated)?;
        if version != CORE1_VERSION {
            return Err(Core1SnapshotError::InvalidEnvelope);
        }
        let mut profile_tag = 0u8;
        profile_tag
            .get(&mut reader)
            .map_err(|_| Core1SnapshotError::Truncated)?;
        let profile =
            NesConsoleProfile::from_u8(profile_tag).ok_or(Core1SnapshotError::InvalidEnvelope)?;
        let mut routing_tag = 0u8;
        routing_tag
            .get(&mut reader)
            .map_err(|_| Core1SnapshotError::Truncated)?;
        let expansion_routing = ExpansionAudioRouting::from_u8(routing_tag)
            .ok_or(Core1SnapshotError::InvalidEnvelope)?;
        let mut mixer_rev_tag = 0u8;
        mixer_rev_tag
            .get(&mut reader)
            .map_err(|_| Core1SnapshotError::Truncated)?;
        let mixer_revision =
            NesMixerRevision::from_u8(mixer_rev_tag).ok_or(Core1SnapshotError::InvalidEnvelope)?;
        let mut domain_tag = 0u8;
        domain_tag
            .get(&mut reader)
            .map_err(|_| Core1SnapshotError::Truncated)?;
        if domain_tag != DomainId::Nes as u8 {
            return Err(Core1SnapshotError::InvalidState(StateError::InvalidScalar));
        }
        let mut edge = 0u64;
        edge.get(&mut reader)
            .map_err(|_| Core1SnapshotError::Truncated)?;
        let cut = Time::nes(edge);
        let mut payload_sha256 = [0u8; 32];
        payload_sha256
            .get(&mut reader)
            .map_err(|_| Core1SnapshotError::Truncated)?;

        let mut scalars = seed_scalars(profile);
        read_core1_scalars(&mut scalars, &mut reader).map_err(Core1SnapshotError::InvalidState)?;

        let wram = get_block(&mut reader)?;
        let ciram = get_block(&mut reader)?;
        let oam = get_block(&mut reader)?;
        let palette = get_block(&mut reader)?;
        let prg_ram = get_block(&mut reader)?;
        let chr_ram = get_block(&mut reader)?;
        if !reader.is_empty() {
            return Err(Core1SnapshotError::Truncated);
        }

        Ok(Self {
            profile,
            expansion_routing,
            mixer_revision,
            cut,
            payload_sha256,
            scalars,
            wram,
            ciram,
            oam,
            palette,
            prg_ram,
            chr_ram,
        })
    }

    /// Deterministic 64-bit digest over the canonical encoded Core1 snapshot.
    #[must_use]
    pub fn digest(&self) -> u64 {
        xxh64_slice(&self.encode())
    }

    /// Validate and atomically restore this snapshot into `machine`.
    ///
    /// # Errors
    /// Rejects incompatible identity, RAM sizes, or invalid cut/scalars without
    /// modifying `machine`.
    pub(crate) fn restore_into(&self, machine: &mut NesMachine) -> Result<(), Core1SnapshotError> {
        let cart = machine
            .cart
            .nrom()
            .ok_or(Core1SnapshotError::IdentityMismatch)?;
        if self.profile != machine.config.profile
            || machine.config.family_basic
            || self.expansion_routing != machine.config.expansion_routing
            || self.mixer_revision != machine.config.mixer_revision
            || self.payload_sha256 != cart.payload_sha256()
            || self.wram.len() != machine.wram.len()
            || self.ciram.len() != machine.ppu.ciram.len()
            || self.oam.len() != machine.ppu.oam.len()
            || self.palette.len() != machine.ppu.palette.len()
            || self.prg_ram.len() != cart.prg_ram_len()
            || self.chr_ram.len() != cart.chr_ram_block().map_or(0, MemBlock::len)
        {
            return Err(Core1SnapshotError::IdentityMismatch);
        }
        NesMachine::validate_core_cut(&self.scalars, &machine.config, self.cut)
            .and_then(|()| machine.cart.validate_state(&self.scalars.cart))
            .map_err(Core1SnapshotError::InvalidState)?;

        machine.load_core_scalars(&self.scalars);
        machine.host = HostInputs::cold();
        let ok_wram = machine.wram.write(0, &self.wram);
        let ok_ciram = machine.ppu.ciram.write(0, &self.ciram);
        let ok_oam = machine.ppu.oam.write(0, &self.oam);
        let ok_pal = machine.ppu.palette.write(0, &self.palette);
        debug_assert!(ok_wram && ok_ciram && ok_oam && ok_pal);
        let cart = machine
            .cart
            .nrom_mut()
            .expect("validated Core1 NROM snapshot");
        if let Some(prg_ram) = cart.prg_ram_block_mut() {
            let ok = prg_ram.write(0, &self.prg_ram);
            debug_assert!(ok);
        }
        if let Some(chr_ram) = cart.chr_ram_block_mut() {
            let ok = chr_ram.write(0, &self.chr_ram);
            debug_assert!(ok);
        }
        Ok(())
    }
}

fn seed_scalars(profile: NesConsoleProfile) -> NesScalars {
    let config = NesConfig::new(profile);
    let cpu = RicohCpu::cold(profile).snapshot();
    NesScalars {
        cpu,
        ppu: PpuRegState::cold(),
        apu: ApuState::cold(apu_stub::revision(profile)),
        joy: JoyPortsState::cold(),
        board: NesBoardScalars::cold(config),
        dma: DmaState::cold(),
        mixer: Resampler::cold(),
        expansion_sample: 0,
        cart: NesCartState::cold_nrom(),
        shutter: Shutter::cold(),
    }
}

fn read_core1_scalars<R: Get>(s: &mut NesScalars, r: &mut R) -> Result<(), StateError> {
    s.cpu.get(r)?;
    s.ppu.get(r)?;
    s.apu.get(r)?;
    s.joy.get(r)?;
    s.board.get(r)?;
    s.dma.get(r)?;
    s.mixer.get(r)?;
    s.expansion_sample.get(r)?;
    s.shutter.get(r)
}

fn put_block(bytes: &[u8], out: &mut VecPut) {
    let len = u32::try_from(bytes.len()).expect("Core1 RAM block fits in u32");
    len.put(out);
    out.put(bytes);
}

fn get_block(reader: &mut &[u8]) -> Result<Box<[u8]>, Core1SnapshotError> {
    let mut len_u32 = 0u32;
    len_u32
        .get(reader)
        .map_err(|_| Core1SnapshotError::Truncated)?;
    let len = usize::try_from(len_u32).map_err(|_| Core1SnapshotError::Truncated)?;
    let (head, tail) = reader
        .split_at_checked(len)
        .ok_or(Core1SnapshotError::Truncated)?;
    *reader = tail;
    Ok(Box::<[u8]>::from(head))
}

fn xxh64_slice(bytes: &[u8]) -> u64 {
    let mut hasher = Xxh64::new(0);
    hasher.put(bytes);
    hasher.finish()
}

pub(super) const HOST_EVENT_CAPACITY: u16 = 32;
const HOST_QUEUE_LEN: usize = HOST_EVENT_CAPACITY as usize;

/// Timestamped input supported by the stock console ports and peripherals.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesHostEvent {
    /// Complete NES button mask, in serial order.
    Pad { port: u8, buttons: u8 },
    /// RF Famicom controller 2 microphone push-to-talk (pulsed `frame % 3 == 0`).
    Microphone(bool),
    /// RF Famicom controller 2 microphone direct recorded/timestamped threshold level.
    MicrophoneLevel(bool),
    /// Console reset button.
    Reset,
    /// Connect or disconnect a standard pad on an exposed port.
    Attach { port: u8, connected: bool },
    /// Eject, insert or select a side of the mounted FDS image.
    Disk(FdsDiskEvent),
    /// Connect or disconnect the configured Family BASIC DA-15 device.
    FamilyBasicAttach(bool),
    /// Change one physical key. Contact IDs are `FamilyBasicKey` discriminants.
    FamilyBasicKey { contact: u8, pressed: bool },
    /// Operate the recorder's motor and transport.
    FamilyBasicTape(CassetteKey),
    /// Attach or detach a device on NES jack 1 (`port == 0`) or jack 2 (`port == 1`).
    AttachPort { port: u8, device: NesPortDevice },
    /// Attach or detach a peripheral on the Famicom DA-15 expansion port.
    AttachExpansion(NesExpansionDevice),
    /// Timestamped Zapper aim and trigger state on buffer `port`
    /// (`0` = `$4016` J1, `1` = `$4017` J2 or Famicom DA-15).
    Zapper {
        port: u8,
        x: u8,
        y: u8,
        offscreen: bool,
        trigger: ZapperTrigger,
    },
    /// Four Score adapter pad button mask for socket `0..4` (sockets 1..=4).
    FourScorePad { socket: u8, buttons: u8 },
    /// Four Score operating mode (`4P`/`2P`) and common A/B turbo switches.
    FourScoreConfig {
        mode: MultitapMode,
        turbo_a: bool,
        turbo_b: bool,
    },
    /// Hori 4 Players Adapter pad button mask for socket `0..4` (sockets 1..=4).
    HoriPad { socket: u8, buttons: u8 },
    /// Hori 4 Players Adapter operating mode (`4P`/`2P`).
    HoriMode(MultitapMode),
    /// Arkanoid Vaus calibrated position (`$54..=$F4` clamped) and parallel fire button
    /// (`port == 0` = J1, `port == 1` = J2 or Famicom DA-15).
    Vaus { port: u8, position: u8, fire: bool },
    /// NES Power Pad 12-contact bitmask (`0..=0x0FFF`) on jack `port` (`0` = J1, `1` = J2).
    PowerPad { port: u8, contacts: u16 },
    /// Famicom Family Trainer 12-contact bitmask (`0..=0x0FFF`) on DA-15.
    FamilyTrainer { contacts: u16 },
    /// Passive SNES Mouse relative integer displacement (`+dx` right, `+dy` down) and
    /// button levels (bit 0 = left, bit 1 = right) on slot `port` (`0` = J1, `1` = J2, `2` = DA-15).
    Mouse {
        port: u8,
        dx: i8,
        dy: i8,
        buttons: u8,
    },
}

impl NesHostEvent {
    fn supported_expansion(self, profile: NesConsoleProfile, family_basic: bool) -> bool {
        match self {
            Self::FamilyBasicAttach(_) | Self::FamilyBasicKey { .. } | Self::FamilyBasicTape(_) => {
                family_basic
            }
            Self::AttachExpansion(device) => {
                !family_basic || device == NesExpansionDevice::Unplugged
            }
            Self::HoriPad { .. }
            | Self::HoriMode(_)
            | Self::FamilyTrainer { .. }
            | Self::Mouse { port: 2, .. } => !family_basic,
            Self::Vaus { port: 1, .. } | Self::Zapper { port: 1, .. }
                if profile.has_famicom_expansion() =>
            {
                !family_basic
            }
            _ => true,
        }
    }

    pub(super) fn supported_by(self, fds: Option<&FdsBoard>) -> bool {
        if let Self::Disk(event) = self {
            let Some(board) = fds else {
                return false;
            };
            match event {
                FdsDiskEvent::Eject | FdsDiskEvent::InsertSelected => true,
                FdsDiskEvent::Select(side) | FdsDiskEvent::Insert(side) => {
                    u32::from(side) < board.disk_status().0
                }
            }
        } else {
            true
        }
    }
}

/// Host input admission failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesHostEventError {
    Past,
    Full,
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct QueuedEvent {
    #[id(1)]
    edge: u64,
    #[id(2)]
    tag: u8,
    #[id(3)]
    port: u8,
    #[id(4)]
    value: u8,
    #[id(5)]
    arg1: u8,
    #[id(6)]
    arg2: u8,
}

impl QueuedEvent {
    const EMPTY: Self = Self {
        edge: 0,
        tag: 0,
        port: 0,
        value: 0,
        arg1: 0,
        arg2: 0,
    };

    fn new(edge: u64, event: NesHostEvent) -> Self {
        let (tag, port, value, arg1, arg2) = match event {
            NesHostEvent::Pad { port, buttons } => (1, port, buttons, 0, 0),
            NesHostEvent::Microphone(active) => (2, 0, u8::from(active), 0, 0),
            NesHostEvent::Reset => (3, 0, 0, 0, 0),
            NesHostEvent::Attach { port, connected } => (4, port, u8::from(connected), 0, 0),
            NesHostEvent::Disk(event) => match event {
                FdsDiskEvent::Eject => (5, 0, 0, 0, 0),
                FdsDiskEvent::InsertSelected => (5, 0, 1, 0, 0),
                FdsDiskEvent::Insert(side) => (5, side, 2, 0, 0),
                FdsDiskEvent::Select(side) => (5, side, 3, 0, 0),
            },
            NesHostEvent::AttachPort { port, device } => (6, port, device as u8, 0, 0),
            NesHostEvent::AttachExpansion(device) => (7, 0, device as u8, 0, 0),
            NesHostEvent::FamilyBasicAttach(connected) => (9, 0, u8::from(connected), 0, 0),
            NesHostEvent::FamilyBasicKey { contact, pressed } => {
                (10, contact, u8::from(pressed), 0, 0)
            }
            NesHostEvent::FamilyBasicTape(key) => (11, 0, key as u8, 0, 0),
            NesHostEvent::Zapper {
                port,
                x,
                y,
                offscreen,
                trigger,
            } => {
                let (x, y) = if offscreen { (0, 0) } else { (x, y) };
                (8, port, (u8::from(offscreen) << 2) | (trigger as u8), x, y)
            }
            NesHostEvent::FourScorePad { socket, buttons } => (12, socket, buttons, 0, 0),
            NesHostEvent::FourScoreConfig {
                mode,
                turbo_a,
                turbo_b,
            } => (13, 0, mode as u8, u8::from(turbo_a), u8::from(turbo_b)),
            NesHostEvent::HoriPad { socket, buttons } => (14, socket, buttons, 0, 0),
            NesHostEvent::HoriMode(mode) => (15, 0, mode as u8, 0, 0),
            NesHostEvent::Vaus {
                port,
                position,
                fire,
            } => (16, port, position, u8::from(fire), 0),
            NesHostEvent::PowerPad { port, contacts } => {
                let [lo, hi] = contacts.to_le_bytes();
                (17, port, lo, hi, 0)
            }
            NesHostEvent::FamilyTrainer { contacts } => {
                let [lo, hi] = contacts.to_le_bytes();
                (18, 0, lo, hi, 0)
            }
            NesHostEvent::MicrophoneLevel(active) => (19, 0, u8::from(active), 0, 0),
            NesHostEvent::Mouse {
                port,
                dx,
                dy,
                buttons,
            } => {
                let [dx_byte] = dx.to_le_bytes();
                let [delta_y_byte] = dy.to_le_bytes();
                (20, port, buttons, dx_byte, delta_y_byte)
            }
        };
        Self {
            edge,
            tag,
            port,
            value,
            arg1,
            arg2,
        }
    }

    fn event(self, profile: NesConsoleProfile) -> Option<NesHostEvent> {
        match (self.tag, self.port, self.value, self.arg1, self.arg2) {
            (1, port @ 0..=1, buttons, 0, 0) => Some(NesHostEvent::Pad { port, buttons }),
            (2, 0, value @ 0..=1, 0, 0) if profile.has_pad2_mic() => {
                Some(NesHostEvent::Microphone(value != 0))
            }
            (3, 0, 0, 0, 0) => Some(NesHostEvent::Reset),
            (4, port @ 0..=1, value @ 0..=1, 0, 0) if profile != NesConsoleProfile::FamicomRf => {
                Some(NesHostEvent::Attach {
                    port,
                    connected: value != 0,
                })
            }
            (5, 0, 0, 0, 0) => Some(NesHostEvent::Disk(FdsDiskEvent::Eject)),
            (5, 0, 1, 0, 0) => Some(NesHostEvent::Disk(FdsDiskEvent::InsertSelected)),
            (5, side, 2, 0, 0) => Some(NesHostEvent::Disk(FdsDiskEvent::Insert(side))),
            (5, side, 3, 0, 0) => Some(NesHostEvent::Disk(FdsDiskEvent::Select(side))),
            (6, port @ 0..=1, raw, 0, 0) => {
                let device = NesPortDevice::from_u8(raw)?;
                if profile == NesConsoleProfile::FamicomRf
                    || !JoyPortsState::port_device_supported(profile, usize::from(port), device)
                {
                    return None;
                }
                Some(NesHostEvent::AttachPort { port, device })
            }
            (7, 0, raw, 0, 0) => {
                let device = NesExpansionDevice::from_u8(raw)?;
                if !matches!(
                    profile,
                    NesConsoleProfile::FamicomRf | NesConsoleProfile::AvFamicom
                ) {
                    return None;
                }
                Some(NesHostEvent::AttachExpansion(device))
            }
            (8, port @ 0..=1, flags, x, y) if (flags & !0x07) == 0 => {
                if !JoyPortsState::zapper_port_supported(profile, usize::from(port)) {
                    return None;
                }
                let offscreen = (flags & 0x04) != 0;
                let trigger = ZapperTrigger::from_u8(flags & 0x03)?;
                if !offscreen && u16::from(y) >= ZAPPER_APERTURE_HEIGHT {
                    return None;
                }
                if offscreen && (x != 0 || y != 0) {
                    return None;
                }
                Some(NesHostEvent::Zapper {
                    port,
                    x,
                    y,
                    offscreen,
                    trigger,
                })
            }
            (9, 0, value @ 0..=1, 0, 0) => Some(NesHostEvent::FamilyBasicAttach(value != 0)),
            (10, contact, value @ 0..=1, 0, 0) if contact < FamilyBasicKey::COUNT => {
                Some(NesHostEvent::FamilyBasicKey {
                    contact,
                    pressed: value != 0,
                })
            }
            (11, 0, value, 0, 0) => {
                CassetteKey::from_wire(value).map(NesHostEvent::FamilyBasicTape)
            }
            _ => self.peripheral_event(profile),
        }
    }

    fn peripheral_event(self, profile: NesConsoleProfile) -> Option<NesHostEvent> {
        match (self.tag, self.port, self.value, self.arg1, self.arg2) {
            (12, socket @ 0..=3, buttons, 0, 0)
                if JoyPortsState::port_device_supported(profile, 0, NesPortDevice::FourScore) =>
            {
                Some(NesHostEvent::FourScorePad { socket, buttons })
            }
            (13, 0, raw_mode, turbo_a @ 0..=1, turbo_b @ 0..=1)
                if JoyPortsState::port_device_supported(profile, 0, NesPortDevice::FourScore) =>
            {
                let mode = MultitapMode::from_u8(raw_mode)?;
                Some(NesHostEvent::FourScoreConfig {
                    mode,
                    turbo_a: turbo_a != 0,
                    turbo_b: turbo_b != 0,
                })
            }
            (14, socket @ 0..=3, buttons, 0, 0) if profile.has_famicom_expansion() => {
                Some(NesHostEvent::HoriPad { socket, buttons })
            }
            (15, 0, raw_mode, 0, 0) if profile.has_famicom_expansion() => {
                MultitapMode::from_u8(raw_mode).map(NesHostEvent::HoriMode)
            }
            (16, port, position, fire @ 0..=1, 0)
                if JoyPortsState::vaus_port_supported(profile, usize::from(port)) =>
            {
                Some(NesHostEvent::Vaus {
                    port,
                    position,
                    fire: fire != 0,
                })
            }
            (17, port @ 0..=1, lo, hi, 0)
                if (hi & !0x0f) == 0
                    && JoyPortsState::port_device_supported(
                        profile,
                        usize::from(port),
                        NesPortDevice::PowerPadSideB,
                    ) =>
            {
                Some(NesHostEvent::PowerPad {
                    port,
                    contacts: u16::from_le_bytes([lo, hi]),
                })
            }
            (18, 0, lo, hi, 0) if (hi & !0x0f) == 0 && profile.has_famicom_expansion() => {
                Some(NesHostEvent::FamilyTrainer {
                    contacts: u16::from_le_bytes([lo, hi]),
                })
            }
            (19, 0, value @ 0..=1, 0, 0) if profile.has_pad2_mic() => {
                Some(NesHostEvent::MicrophoneLevel(value != 0))
            }
            (20, port, buttons, dx_byte, delta_y_byte)
                if (buttons & !0x03) == 0
                    && JoyPortsState::mouse_port_supported(profile, usize::from(port)) =>
            {
                Some(NesHostEvent::Mouse {
                    port,
                    dx: i8::from_le_bytes([dx_byte]),
                    dy: i8::from_le_bytes([delta_y_byte]),
                    buttons,
                })
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(super) struct HostInputs {
    #[id(1)]
    events: [QueuedEvent; HOST_QUEUE_LEN],
    #[id(2)]
    len: u8,
}

impl HostInputs {
    pub(super) const fn cold() -> Self {
        Self {
            events: [QueuedEvent::EMPTY; HOST_QUEUE_LEN],
            len: 0,
        }
    }

    pub(super) fn room(&self) -> usize {
        HOST_QUEUE_LEN - usize::from(self.len)
    }

    /// Admit a timestamped event; non-cut attach queueing is caller-gated (`NesSession` enforces `next_topology_cut`).
    pub(super) fn admit(
        &mut self,
        at: Time,
        cut: Time,
        event: NesHostEvent,
        config: NesConfig,
    ) -> Result<(), NesHostEventError> {
        let profile = config.profile;
        let event = QueuedEvent::new(at.edge, event);
        if !profile.timebase().is_live(at)
            || !event
                .event(profile)
                .is_some_and(|event| event.supported_expansion(profile, config.family_basic))
        {
            return Err(NesHostEventError::Unsupported);
        }
        if at.edge < cut.edge {
            return Err(NesHostEventError::Past);
        }
        let len = usize::from(self.len);
        if len == HOST_QUEUE_LEN {
            return Err(NesHostEventError::Full);
        }
        let index = self.events[..len].partition_point(|other| other.edge <= at.edge);
        self.events.copy_within(index..len, index + 1);
        self.events[index] = event;
        self.len += 1;
        Ok(())
    }

    pub(super) const fn next_edge(&self) -> u64 {
        if self.len == 0 {
            u64::MAX
        } else {
            self.events[0].edge
        }
    }

    pub(super) fn pop(&mut self, edge: u64, profile: NesConsoleProfile) -> Option<NesHostEvent> {
        if self.len == 0 || self.next_edge() != edge {
            return None;
        }
        let event = self.events[0].event(profile);
        self.len -= 1;
        let len = usize::from(self.len);
        self.events.copy_within(1..=len, 0);
        self.events[len] = QueuedEvent::EMPTY;
        event
    }

    pub(super) fn effective_fds_status(
        &self,
        edge: u64,
        profile: NesConsoleProfile,
        (count, mut side, mut inserted): (u32, u8, bool),
    ) -> (u32, u8, bool) {
        let len = usize::from(self.len);
        for queued in &self.events[..len] {
            if queued.edge > edge {
                break;
            }
            if queued.edge != edge {
                continue;
            }
            if let Some(NesHostEvent::Disk(event)) = queued.event(profile) {
                match event {
                    FdsDiskEvent::Eject => inserted = false,
                    FdsDiskEvent::InsertSelected => inserted = true,
                    FdsDiskEvent::Insert(next) if u32::from(next) < count => {
                        side = next;
                        inserted = true;
                    }
                    FdsDiskEvent::Select(next) if u32::from(next) < count => {
                        side = next;
                    }
                    FdsDiskEvent::Insert(_) | FdsDiskEvent::Select(_) => {}
                }
            }
        }
        (count, side, inserted)
    }

    /// The devices of the jacks and of the expansion port once every waiting
    /// change is made.
    pub(super) fn effective_devices(
        &self,
        profile: NesConsoleProfile,
        joy: &JoyPortsState,
    ) -> ([NesPortDevice; 2], NesExpansionDevice) {
        let mut jacks = joy.port_devices;
        let mut expansion = joy.expansion_device;
        for queued in &self.events[..usize::from(self.len)] {
            let (port, device) = match queued.event(profile) {
                Some(NesHostEvent::Attach { port, connected }) => {
                    let device = if connected {
                        NesPortDevice::StandardPad
                    } else {
                        NesPortDevice::Unplugged
                    };
                    (port, device)
                }
                Some(NesHostEvent::AttachPort { port, device }) => (port, device),
                Some(NesHostEvent::AttachExpansion(device)) => {
                    expansion = device;
                    continue;
                }
                _ => continue,
            };
            jacks = JoyPortsState::jacks_after(jacks, usize::from(port), device);
        }
        (jacks, expansion)
    }

    fn validate(&self, config: NesConfig) -> Result<(), StateError> {
        let profile = config.profile;
        let (pending, unused) = self
            .events
            .split_at_checked(usize::from(self.len))
            .ok_or(StateError::InvalidScalar)?;
        let timebase = profile.timebase();
        if pending.iter().any(|e| {
            !timebase.is_live(Time::nes(e.edge))
                || !e
                    .event(profile)
                    .is_some_and(|event| event.supported_expansion(profile, config.family_basic))
        }) || pending.windows(2).any(|w| w[0].edge > w[1].edge)
            || unused.iter().any(|e| *e != QueuedEvent::EMPTY)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Stock NES scalar layout, including optional VRC7 audio.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct NesBusContinuation {
    #[id(1)]
    core: NesScalars,
    #[id(2)]
    host: HostInputs,
    #[id(3)]
    vrc7_audio: Option<Vrc7AudioState>,
}

pub use NesBusContinuation as NesContinuation;

/// Canonical continuation for Slot, Positional and File state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct NesSnapshotScalars {
    #[id(1)]
    bus: NesBusContinuation,
    #[id(2)]
    family_basic: FamilyBasicState,
    #[id(3)]
    datach: Option<DatachState>,
    #[id(4)]
    jy: Option<JyCompanyState>,
    #[id(5)]
    ym2413_audio: Option<Ym2413AudioState>,
    #[id(6)]
    three_d_block: Option<ThreeDBlockState>,
}

impl NesSnapshotScalars {
    fn validate_devices(&self, config: NesConfig, edge: u64) -> Result<(), StateError> {
        if !self.bus.core.cart.tier2.valid_datach(self.datach.as_ref())
            || !self.bus.core.cart.tier2.valid_jy(self.jy.as_ref())
        {
            return Err(StateError::InvalidScalar);
        }
        let cart = &self.bus.core.cart;
        if self.three_d_block.is_some() != (cart.kind == 12 && cart.tier2.mapper() == 355) {
            return Err(StateError::InvalidScalar);
        }
        if let Some(state) = &self.three_d_block {
            state.validate()?;
        }
        if config.family_basic
            && self.bus.core.joy.expansion_device != NesExpansionDevice::Unplugged
        {
            return Err(StateError::InvalidScalar);
        }
        self.family_basic
            .validate(config.family_basic, config.profile.timebase(), edge)
    }
}

impl NesMachine {
    pub(super) fn continuation(&self) -> NesSnapshotScalars {
        NesSnapshotScalars {
            bus: NesBusContinuation {
                core: self.scalars(),
                host: self.host,
                vrc7_audio: self
                    .vrc7_audio
                    .as_ref()
                    .map(super::vrc7_audio::Vrc7Audio::save_state),
            },
            datach: self.cart.datach_state(),
            jy: self.cart.jy_state(),
            ym2413_audio: self
                .ym2413_audio
                .as_ref()
                .map(super::ym2413_audio::Ym2413Audio::save_state),
            three_d_block: self.three_d_block.as_ref().map(|unit| unit.save_state()),
            family_basic: self
                .family_basic
                .as_ref()
                .map_or(FamilyBasicState::ABSENT, |device| device.state),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Pod)]
#[repr(u8)]
enum NesPortDeviceV6 {
    Unplugged = 0,
    StandardPad = 1,
    Zapper = 2,
}

impl NesPortDeviceV6 {
    const fn into_v7(self) -> NesPortDevice {
        match self {
            Self::Unplugged => NesPortDevice::Unplugged,
            Self::StandardPad => NesPortDevice::StandardPad,
            Self::Zapper => NesPortDevice::Zapper,
        }
    }

    #[cfg(test)]
    const fn from_v7(device: NesPortDevice) -> Option<Self> {
        match device {
            NesPortDevice::Unplugged => Some(Self::Unplugged),
            NesPortDevice::StandardPad => Some(Self::StandardPad),
            NesPortDevice::Zapper => Some(Self::Zapper),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Pod)]
#[repr(u8)]
enum NesExpansionDeviceV6 {
    Unplugged = 0,
    Zapper = 1,
}

impl NesExpansionDeviceV6 {
    const fn into_v7(self) -> NesExpansionDevice {
        match self {
            Self::Unplugged => NesExpansionDevice::Unplugged,
            Self::Zapper => NesExpansionDevice::Zapper,
        }
    }

    #[cfg(test)]
    const fn from_v7(device: NesExpansionDevice) -> Option<Self> {
        match device {
            NesExpansionDevice::Unplugged => Some(Self::Unplugged),
            NesExpansionDevice::Zapper => Some(Self::Zapper),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Pod)]
struct JoyPortsStateV6 {
    #[id(1)]
    pad_live: [u8; 2],
    #[id(2)]
    mic_live: bool,
    #[id(3)]
    out_pending: u8,
    #[id(4)]
    out_latched: u8,
    #[id(5)]
    shift: [u8; 2],
    #[id(6)]
    shifts_done: [u8; 2],
    #[id(7)]
    port_devices: [NesPortDeviceV6; 2],
    #[id(8)]
    expansion_device: NesExpansionDeviceV6,
    #[id(9)]
    zappers: [ZapperState; 2],
    #[id(10)]
    oe_hold_mask: u8,
    #[id(11)]
    oe_hold_driven: [u8; 2],
}

impl JoyPortsStateV6 {
    const fn cold() -> Self {
        Self {
            pad_live: [0; 2],
            mic_live: false,
            out_pending: 0,
            out_latched: 0,
            shift: [0; 2],
            shifts_done: [0; 2],
            port_devices: [NesPortDeviceV6::StandardPad, NesPortDeviceV6::StandardPad],
            expansion_device: NesExpansionDeviceV6::Unplugged,
            zappers: [ZapperState::cold(); 2],
            oe_hold_mask: 0,
            oe_hold_driven: [0; 2],
        }
    }

    const fn into_v7(self) -> JoyPortsState {
        JoyPortsState {
            pad_live: self.pad_live,
            out_pending: self.out_pending,
            out_latched: self.out_latched,
            shift: self.shift,
            shifts_done: self.shifts_done,
            port_devices: [
                self.port_devices[0].into_v7(),
                self.port_devices[1].into_v7(),
            ],
            expansion_device: self.expansion_device.into_v7(),
            zappers: self.zappers,
            oe_hold_mask: self.oe_hold_mask,
            oe_hold_driven: self.oe_hold_driven,
            four_score: FourScoreState::cold(),
            hori: Hori4PlayersState::cold(),
            vaus: [VausState::cold(); 2],
            power_pads: [PowerPadState::cold(); 2],
            trainer: FamilyTrainerState::cold(),
            mice: [SnesMouseState::cold(); 3],
            mic_mode: if self.mic_live {
                MicInputMode::DirectHigh
            } else {
                MicInputMode::Silent
            },
        }
    }

    #[cfg(test)]
    fn from_v7(joy: &JoyPortsState) -> Option<Self> {
        Some(Self {
            pad_live: joy.pad_live,
            mic_live: joy.mic_mode != MicInputMode::Silent,
            out_pending: joy.out_pending,
            out_latched: joy.out_latched,
            shift: joy.shift,
            shifts_done: joy.shifts_done,
            port_devices: [
                NesPortDeviceV6::from_v7(joy.port_devices[0])?,
                NesPortDeviceV6::from_v7(joy.port_devices[1])?,
            ],
            expansion_device: NesExpansionDeviceV6::from_v7(joy.expansion_device)?,
            zappers: joy.zappers,
            oe_hold_mask: joy.oe_hold_mask,
            oe_hold_driven: joy.oe_hold_driven,
        })
    }
}

#[derive(Clone, Copy, Pod)]
struct NesBoardFileV5 {
    #[id(1)]
    clock: NesBoardScalars,
    #[id(2)]
    joy: JoyPortsStateV6,
    #[id(3)]
    dma: DmaState,
    #[id(4)]
    host: HostInputs,
    #[id(5)]
    expansion_sample: i16,
}

#[derive(Clone, Copy, Pod)]
struct NesBoardFileV6 {
    #[id(1)]
    clock: NesBoardScalars,
    #[id(2)]
    joy: JoyPortsStateV6,
    #[id(3)]
    dma: DmaState,
    #[id(4)]
    host: HostInputs,
    #[id(5)]
    expansion_sample: i16,
    #[id(6)]
    shutter: Shutter,
}

#[derive(Clone, Copy, Pod)]
struct NesBoardFile {
    #[id(1)]
    clock: NesBoardScalars,
    #[id(2)]
    joy: JoyPortsState,
    #[id(3)]
    dma: DmaState,
    #[id(4)]
    host: HostInputs,
    #[id(5)]
    expansion_sample: i16,
    #[id(6)]
    shutter: Shutter,
}

#[cfg(test)]
impl NesMachine {
    /// Encode this machine's board state as a historical `NESB` v5 File payload for migration tests.
    pub(super) fn encode_nesb_v5_payload(&self) -> Vec<u8> {
        let board = NesBoardFileV5 {
            clock: self.board,
            joy: JoyPortsStateV6::from_v7(&self.joy).expect("v5-compatible joy state"),
            dma: self.dma.state,
            host: self.host,
            expansion_sample: self.expansion_sample(),
        };
        let mut out = VecPut(Vec::with_capacity(NesBoardFileV5::FILE_LEN));
        board.put_file(&mut out);
        out.0
    }

    /// Encode this machine's board state as a historical `NESB` v6 File payload for migration tests.
    pub(super) fn encode_nesb_v6_payload(&self) -> Vec<u8> {
        let board = NesBoardFileV6 {
            clock: self.board,
            joy: JoyPortsStateV6::from_v7(&self.joy).expect("v6-compatible joy state"),
            dma: self.dma.state,
            host: self.host,
            expansion_sample: self.expansion_sample(),
            shutter: self.shutter,
        };
        let mut out = VecPut(Vec::with_capacity(NesBoardFileV6::FILE_LEN));
        board.put_file(&mut out);
        out.0
    }
}

fn migrate_nesb_v5_to_v6(
    prior: file::Prior<'_>,
    current: &mut NesBoardFileV6,
) -> Result<(), Error> {
    let mut old = NesBoardFileV5 {
        clock: current.clock,
        joy: current.joy,
        dma: current.dma,
        host: current.host,
        expansion_sample: current.expansion_sample,
    };
    prior.decode(
        &Schema {
            tag: *b"NESB",
            version: PRIOR_NESB_VERSION_V5,
            previous: None,
        },
        &mut old,
    )?;
    *current = NesBoardFileV6 {
        clock: old.clock,
        joy: old.joy,
        dma: old.dma,
        host: old.host,
        expansion_sample: old.expansion_sample,
        shutter: Shutter::cold(),
    };
    Ok(())
}

fn migrate_nesb_v6_to_v7(prior: file::Prior<'_>, current: &mut NesBoardFile) -> Result<(), Error> {
    let mut old = NesBoardFileV6 {
        clock: current.clock,
        joy: JoyPortsStateV6::cold(),
        dma: current.dma,
        host: current.host,
        expansion_sample: current.expansion_sample,
        shutter: current.shutter,
    };
    prior.decode(
        &Schema {
            tag: *b"NESB",
            version: PRIOR_NESB_VERSION_V6,
            previous: Some(migrate_nesb_v5_to_v6),
        },
        &mut old,
    )?;
    *current = NesBoardFile {
        clock: old.clock,
        joy: old.joy.into_v7(),
        dma: old.dma,
        host: old.host,
        expansion_sample: old.expansion_sample,
        shutter: old.shutter,
    };
    Ok(())
}

impl FileMachine for NesMachine {
    fn visit<V: Visitor>(s: &mut NesSnapshotScalars, v: &mut V) -> Result<(), Error> {
        let mut board = NesBoardFile {
            clock: s.bus.core.board,
            joy: s.bus.core.joy,
            dma: s.bus.core.dma,
            host: s.bus.host,
            expansion_sample: s.bus.core.expansion_sample,
            shutter: s.bus.core.shutter,
        };
        v.instance(
            [0; 4],
            &Schema {
                tag: Self::CHUNK,
                version: Self::VERSION,
                previous: Some(migrate_nesb_v6_to_v7),
            },
            &mut board,
        )?;
        visit(
            v,
            [1, 0, 0, 0],
            Cpu::<Rp2a03>::CHUNK,
            Cpu::<Rp2a03>::VERSION,
            &mut s.bus.core.cpu,
        )?;
        visit(v, [2, 0, 0, 0], *b"NESP", 1, &mut s.bus.core.ppu)?;
        visit(
            v,
            [3, 0, 0, 0],
            NESC_CHUNK,
            NESC_VERSION,
            &mut s.bus.core.cart,
        )?;
        visit(v, [4, 0, 0, 0], *b"NESA", 1, &mut s.bus.core.apu)?;
        visit(v, [5, 0, 0, 0], *b"NESM", 1, &mut s.bus.core.mixer)?;
        if let Some(vrc7) = &mut s.bus.vrc7_audio {
            visit(v, [6, 0, 0, 0], NVRC_CHUNK, NVRC_VERSION, vrc7)?;
        }
        s.bus.core.board = board.clock;
        s.bus.core.joy = board.joy;
        s.bus.core.dma = board.dma;
        s.bus.host = board.host;
        s.bus.core.expansion_sample = board.expansion_sample;
        s.bus.core.shutter = board.shutter;
        Ok(())
    }

    fn visit_configured<V: Visitor>(
        &self,
        s: &mut NesSnapshotScalars,
        v: &mut V,
    ) -> Result<(), Error> {
        if s.bus.vrc7_audio.is_some() != self.vrc7_audio.is_some() {
            return Err(Error::Scalar(StateError::InvalidScalar));
        }
        Self::visit(s, v)?;
        if self.config.family_basic {
            visit(
                v,
                family_basic::PATH,
                family_basic::CHUNK,
                family_basic::VERSION,
                &mut s.family_basic,
            )?;
        }
        if s.datach.is_some() != self.cart.datach_state().is_some() {
            return Err(Error::Scalar(StateError::InvalidScalar));
        }
        if let Some(state) = &mut s.datach {
            visit(v, DATACH_PATH, DATACH_CHUNK, DATACH_VERSION, state)?;
        }
        if s.jy.is_some() != self.cart.jy_state().is_some() {
            return Err(Error::Scalar(StateError::InvalidScalar));
        }
        if let Some(state) = &mut s.jy {
            visit(v, JY_PATH, JY_CHUNK, JY_VERSION, state)?;
        }
        if s.ym2413_audio.is_some() != self.ym2413_audio.is_some() {
            return Err(Error::Scalar(StateError::InvalidScalar));
        }
        if let Some(state) = &mut s.ym2413_audio {
            visit(v, YM2413_PATH, NOPL_CHUNK, NOPL_VERSION, state)?;
        }
        if s.three_d_block.is_some() != self.three_d_block.is_some() {
            return Err(Error::Scalar(StateError::InvalidScalar));
        }
        if let Some(state) = &mut s.three_d_block {
            visit(v, PIC_PATH, NPIC_CHUNK, NPIC_VERSION, state)?;
        }
        self.validate_mounted(s)?;
        Ok(())
    }

    fn prior_file_fingerprint(&self, epoch: u32) -> Option<[u8; 16]> {
        let version = match epoch {
            PRIOR_FILE_EPOCH_V5 => PRIOR_NESB_VERSION_V5,
            PRIOR_FILE_EPOCH_V6 => PRIOR_NESB_VERSION_V6,
            PRIOR_FILE_EPOCH_BOARDS => NesMachine::VERSION,
            _ => return None,
        };
        let identity = self.boot_identity.as_ref()?;
        Some(identity.fingerprint_for(identity.config_identity, epoch, version))
    }
}

fn visit<T: Pod, V: Visitor>(
    v: &mut V,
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

/// Resolved host inputs to cartridge boot. The cartridge contains the final
/// patched image and the digest chain is in application order.
#[derive(Clone, Copy)]
pub struct NesBootMedia<'a> {
    pub patch_digests: &'a [[u8; 32]],
    /// Initial raw battery RAM, if supplied by the host. When both chips
    /// are present the cartridge bytes precede the internal chip bytes.
    pub battery_ram: Option<&'a [u8]>,
    /// Optional base image for the configured Family BASIC recorder.
    pub tape: Option<&'a NesTapeImage>,
}

pub(super) const BEHAVIOUR_EPOCH: u32 = 20;
const PRIOR_FILE_EPOCH_V5: u32 = 17;
const PRIOR_NESB_VERSION_V5: u16 = 5;
const PRIOR_FILE_EPOCH_V6: u32 = 18;
const PRIOR_NESB_VERSION_V6: u16 = 6;
/// Before the corrections to mappers 45, 112 and 215. The layout is the current one.
const PRIOR_FILE_EPOCH_BOARDS: u32 = 19;
const POLICY: &[u8] = b"NES/RP2A03-RP2A07/tie-v1/frame-cut-1/expmix-1/pcm48000";

#[derive(Clone)]
pub(super) struct BootIdentity {
    config_identity: [u8; 15],
    geometry: [u8; 20],
    board: Box<[u8]>,
    power: PowerOn,
    media_hash: [u8; 32],
    media_len: u64,
    patches: Box<[[u8; 32]]>,
    durable: [u8; 32],
    family_basic: Option<[u8; 32]>,
}

struct BootCart<'a> {
    board: Box<[u8]>,
    geometry: [usize; 4],
    mirroring: u8,
    battery: bool,
    payload: [u8; 32],
    media_len: u64,
    durable: &'a [u8],
    internal_durable: &'a [u8],
}

impl BootIdentity {
    pub(super) fn new(
        config: NesConfig,
        cart: &NesBoard,
        patch_digests: &[[u8; 32]],
        tape: Option<&NesTapeImage>,
    ) -> Result<Self, NesPowerOnError> {
        let prg_battery = cart.battery();
        let internal_durable = cart.internal_battery_ram().unwrap_or(&[]);
        let battery = prg_battery || !internal_durable.is_empty();
        let geometry = [
            cart.prg_len(),
            cart.chr_len(),
            cart.prg_ram_len(),
            cart.chr_ram_len(),
        ];
        let media_len = cart
            .fds()
            .map_or_else(|| (geometry[0] + geometry[1]) as u64, FdsBoard::image_len);
        Self::from_geometry(
            config,
            BootCart {
                board: cart.board_identity_bytes(),
                geometry,
                mirroring: cart.cold_mirroring() as u8,
                battery,
                payload: cart.payload_sha256(),
                media_len,
                durable: cart
                    .prg_ram_block()
                    .filter(|_| prg_battery)
                    .map_or(&[][..], MemBlock::bytes),
                internal_durable,
            },
            patch_digests,
            tape,
        )
    }

    #[cfg(test)]
    pub(super) fn new_nrom(
        config: NesConfig,
        cart: &super::NromCart,
    ) -> Result<Self, NesPowerOnError> {
        let battery = cart.battery();
        let chr_ram = cart.chr_ram_block().map_or(0, MemBlock::len);
        Self::from_geometry(
            config,
            BootCart {
                board: Box::from(NesBoard::nrom_identity_bytes()),
                geometry: [cart.prg_len(), 8192 - chr_ram, cart.prg_ram_len(), chr_ram],
                mirroring: cart.mirroring() as u8,
                battery,
                payload: cart.payload_sha256(),
                media_len: (cart.prg_len() + 8192 - chr_ram) as u64,
                durable: cart
                    .prg_ram_block()
                    .filter(|_| battery)
                    .map_or(&[][..], MemBlock::bytes),
                internal_durable: &[],
            },
            &[],
            None,
        )
    }

    fn from_geometry(
        config: NesConfig,
        cart: BootCart<'_>,
        patch_digests: &[[u8; 32]],
        tape: Option<&NesTapeImage>,
    ) -> Result<Self, NesPowerOnError> {
        let [prg, chr, prg_ram, chr_ram] = cart.geometry.map(u32::try_from);
        let size_error = |_| NesPowerOnError::State(StateError::Layout);
        let prg = prg.map_err(size_error)?;
        let chr = chr.map_err(size_error)?;
        let prg_ram = prg_ram.map_err(size_error)?;
        let chr_ram = chr_ram.map_err(size_error)?;
        let mut geometry = [0; 20];
        geometry[..4].copy_from_slice(&[
            config.profile.timing() as u8,
            apu_stub::revision(config.profile) as u8,
            cart.mirroring,
            u8::from(cart.battery),
        ]);
        geometry[4..8].copy_from_slice(&prg.to_be_bytes());
        geometry[8..12].copy_from_slice(&chr.to_be_bytes());
        geometry[12..16].copy_from_slice(&prg_ram.to_be_bytes());
        geometry[16..20].copy_from_slice(&chr_ram.to_be_bytes());
        let power = match config.ram_pattern {
            PowerOnRamPattern::AllZero => PowerOn {
                seed: 0,
                profile: file::FillProfile::Zeros,
            },
            PowerOnRamPattern::AllFf => PowerOn {
                seed: 0,
                profile: file::FillProfile::Ones,
            },
            PowerOnRamPattern::Alternating4Bytes => PowerOn {
                seed: 0,
                profile: file::FillProfile::Seeded,
            },
            PowerOnRamPattern::DeterministicPattern(seed) => PowerOn {
                seed,
                profile: file::FillProfile::Seeded,
            },
        };
        Ok(Self {
            config_identity: config.identity_bytes(),
            geometry,
            board: cart.board,
            power,
            media_hash: cart.payload,
            media_len: cart.media_len,
            patches: Box::from(patch_digests),
            family_basic: config.family_basic.then(|| {
                let mut digest = Sha256::new().chain_update(b"Family BASIC/NESK-1");
                if let Some(tape) = tape {
                    let (rate, samples, bytes) = tape.packed();
                    digest.update(rate.wire().to_be_bytes());
                    digest.update(samples.to_be_bytes());
                    digest.update(bytes);
                }
                digest.finalize().into()
            }),

            durable: Sha256::new()
                .chain_update(cart.durable)
                .chain_update(cart.internal_durable)
                .finalize()
                .into(),
        })
    }

    pub(super) fn fingerprint(&self) -> [u8; 16] {
        self.fingerprint_with_config(self.config_identity)
    }

    pub(super) fn fingerprint_with_config(&self, config_identity: [u8; 15]) -> [u8; 16] {
        self.fingerprint_for(config_identity, BEHAVIOUR_EPOCH, NesMachine::VERSION)
    }

    fn fingerprint_for(&self, config_identity: [u8; 15], epoch: u32, version: u16) -> [u8; 16] {
        let mut digest = Sha256::new()
            .chain_update(POLICY)
            .chain_update(&self.board)
            .chain_update(epoch.to_be_bytes())
            .chain_update(version.to_be_bytes())
            .chain_update(config_identity)
            .chain_update(self.geometry)
            .chain_update(self.media_hash)
            .chain_update(self.durable)
            .chain_update(self.patches.as_flattened());
        if let Some(family_basic) = self.family_basic {
            digest.update(family_basic);
        }
        let digest = digest.finalize();
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&digest[..16]);
        fingerprint
    }

    fn with_file<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        let fields = [
            IdentityField {
                name: "composition and audio model",
                bytes: POLICY,
            },
            IdentityField {
                name: "cartridge board and default wiring",
                bytes: &self.board,
            },
            IdentityField {
                name: "console and mixer configuration",
                bytes: &self.config_identity,
            },
            IdentityField {
                name: "silicon, timing and memory geometry",
                bytes: &self.geometry,
            },
            IdentityField {
                name: "ordered patch digests",
                bytes: self.patches.as_flattened(),
            },
            IdentityField {
                name: "initial battery RAM digest",
                bytes: &self.durable,
            },
            IdentityField {
                name: "Family BASIC wiring and initial tape",
                bytes: self
                    .family_basic
                    .as_ref()
                    .map_or(&[][..], |digest| &digest[..]),
            },
        ];
        let count = fields.len() - usize::from(self.family_basic.is_none());
        f(&Identity {
            major: 1,
            release: BEHAVIOUR_EPOCH,
            power: self.power,
            fields: &fields[..count],
            manifest: &[file::Medium {
                hash: self.media_hash,
                len: self.media_len,
            }],
        })
    }
}

/// Reusable File staging and directory for an NES console.
pub struct NesFileTools {
    scratch: Scratch<NesMachine>,
    directory: Directory,
    pub bound: usize,
}

impl NesFileTools {
    #[must_use]
    pub const fn size_bound(&self) -> usize {
        self.bound
    }
}

impl Nes {
    /// Peer compatibility tuple (boot fingerprint, behaviour epoch, Positional
    /// schema), for callers in a const context.
    #[must_use]
    pub const fn state_identity(system: &System<Self>) -> ([u8; 16], u32, u64) {
        let state = system.state();
        (
            state.identity_fingerprint(),
            state.behaviour_epoch(),
            state.schema_digest(),
        )
    }

    /// Length of a Positional snapshot, for callers in a const context.
    #[must_use]
    pub const fn positional_len(system: &System<Self>) -> usize {
        top_state::fixed_size_bound(system.state())
    }
}

impl NesStateExt for System<Nes> {
    fn nes_capture_core1_snapshot(&self) -> Result<Core1Snapshot, Core1SnapshotError> {
        self.state()
            .canonical()
            .map_err(Core1SnapshotError::InvalidState)?;
        Core1Snapshot::capture(self.machine(), self.cut())
    }

    fn nes_restore_core1_snapshot(
        &mut self,
        snapshot: &Core1Snapshot,
    ) -> Result<(), Core1SnapshotError> {
        self.access(&owner::KEY).replace_state(|machine| {
            snapshot.restore_into(&mut machine.sys)?;
            machine.set_cut(snapshot.cut);
            Ok(())
        })
    }

    fn nes_identity_fingerprint(&self) -> [u8; 16] {
        self.state().identity_fingerprint()
    }

    fn nes_state_identity(&self) -> ([u8; 16], u32, u64) {
        Nes::state_identity(self)
    }

    fn nes_initial_battery_ram(&self) -> Option<&[u8]> {
        self.machine().initial_battery_ram.as_deref()
    }

    fn nes_patch_digests(&self) -> &[[u8; 32]] {
        let identity = self.machine().boot_identity.as_ref();
        identity.map_or(&[], |identity| &identity.patches)
    }

    fn nes_seed(&self) -> u64 {
        let bytes = self.nes_config().ram_pattern.identity_bytes();
        let [_, b0, b1, b2, b3, b4, b5, b6, b7] = bytes;
        u64::from_le_bytes([b0, b1, b2, b3, b4, b5, b6, b7])
    }

    fn nes_file_tools(&self) -> Result<NesFileTools, Error> {
        let mut scratch = self.state_scratch();
        let identity = self
            .machine()
            .boot_identity
            .as_ref()
            .ok_or(Error::Identity("NES cartridge"))?;
        let (bound, chunks) =
            identity.with_file(|id| file::buffer_requirements(self.state(), id, &mut scratch))?;
        Ok(NesFileTools {
            scratch,
            directory: Directory::try_new(chunks)?,
            bound,
        })
    }

    fn nes_save_file(&self, out: &mut [u8], tools: &mut NesFileTools) -> Result<usize, Error> {
        let identity = self
            .machine()
            .boot_identity
            .as_ref()
            .ok_or(Error::Identity("NES cartridge"))?;
        identity.with_file(|id| file::encode(self.state(), id, out, &mut tools.scratch))
    }

    fn nes_load_file(
        &mut self,
        bytes: &[u8],
        tools: &mut NesFileTools,
    ) -> Result<LoadReport, Error> {
        if !matches!(
            file::image_epoch(bytes)?,
            PRIOR_FILE_EPOCH_V5 | PRIOR_FILE_EPOCH_V6 | PRIOR_FILE_EPOCH_BOARDS | BEHAVIOUR_EPOCH
        ) {
            return Err(Error::Identity("NES behaviour epoch"));
        }
        let identity = self
            .machine()
            .boot_identity
            .clone()
            .ok_or(Error::Identity("NES cartridge"))?;
        self.access(&owner::KEY).replace_state(|machine| {
            identity.with_file(|id| {
                file::decode(
                    machine,
                    id,
                    bytes,
                    &mut tools.scratch,
                    &mut tools.directory,
                    MediaPolicy::Require,
                )
            })
        })
    }

    fn nes_positional_len(&self) -> usize {
        Nes::positional_len(self)
    }

    fn nes_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NesMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(self.state(), Form::Positional, out, scratch)
    }

    fn nes_decode(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<NesMachine>,
    ) -> Result<(), StateError> {
        if bytes.len() != self.nes_positional_len() {
            return Err(StateError::Layout);
        }
        self.access(&owner::KEY).replace_state(|machine| {
            top_state::decode_checked(
                machine,
                Form::Positional,
                bytes,
                scratch,
                NesMachine::validate_cut,
            )
        })
    }
}

fn validate_receipt(s: &NesScalars, config: NesConfig, edge: u64) -> Result<(), StateError> {
    let board = s.board;
    let tb = config.profile.timebase();
    if board.next_cpu_cycle_at - edge >= tb.cpu_ticks()
        || board.next_ppu_dot_at - edge >= tb.ppu_dot_ticks()
    {
        return Err(StateError::InvalidScalar);
    }
    let mut cpu = RicohCpu::cold(config.profile);
    cpu.restore(&s.cpu)?;
    let end = board.next_cpu_cycle_at;
    let start = end.saturating_sub(tb.cpu_ticks());
    let effect = start.saturating_add(tb.cpu_ticks() - 1);
    let sample = start.saturating_add(tb.phi2_edge());
    let flags_match = |cycle: bool| {
        board.sample_taken() == (cycle && sample < edge)
            && board.effect_taken() == (cycle && effect < edge)
    };
    if let Some((request, grant, timing)) = cpu.in_flight() {
        if board.held_cycle()
            || grant != start
            || grant >= edge
            || timing != top_6502::Timing::timed(effect, sample, end)
            || !flags_match(true)
            || cpu
                .sample(request.id, sample, top_6502::Lines::default())
                .is_ok()
                == board.sample_taken()
            || cpu.effect(request.id, effect, |_| 0).is_ok() == board.effect_taken()
        {
            return Err(StateError::InvalidScalar);
        }
    } else if !flags_match(board.held_cycle())
        || (board.held_cycle()
            && (start >= edge
                || cpu
                    .proposal()
                    .is_none_or(|p| p.direction != top_6502::Direction::Read)))
    {
        return Err(StateError::InvalidScalar);
    }
    Ok(())
}
