// SPDX-License-Identifier: MPL-2.0
//! `Stateful` implementation for [`NesMachine`] and private deterministic Core1
//! snapshot fixture (`Core1Snapshot`) for split/restore tests.
//!
//! Public File codecs, `schema.lock`, and `standalone_ids.rs` rows belong to `#678`.

use alloc::{boxed::Box, vec::Vec};
use core::fmt;
use top_6502::{Cpu, Rp2a03, Rp2a07, Snapshot as CpuSnapshot};
use top_apu::{ApuState, ExpansionAudioRouting, NesMixerRevision, Resampler};
use top_state::{Get, MemBlock, Pod, Put, StateError, Stateful, Xxh64};
use top_time::{DomainId, NesTimebase, Time};

use super::{
    apu_stub,
    dma::DmaState,
    joy::JoyPortsState,
    machine::{NesBoardScalars, NesMachine},
    ppu_regs::PpuRegState,
    profile::{NesConfig, NesConsoleProfile},
};

const CORE1_MAGIC: [u8; 4] = *b"NC1S";
const CORE1_VERSION: u16 = 3;

/// Complete scalar snapshot of a Core1 [`NesMachine`].
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct NesScalars {
    #[id(1)]
    pub cpu: CpuSnapshot,
    #[id(2)]
    pub ppu: PpuRegState,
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
}

impl NesMachine {
    #[must_use]
    pub(crate) fn scalars(&self) -> NesScalars {
        NesScalars {
            cpu: self.cpu.snapshot(),
            ppu: self.ppu.state,
            apu: self.apu.snapshot(),
            joy: self.joy,
            board: self.board,
            dma: self.dma.state,
            mixer: self.mixer,
            expansion_sample: self.audio.held_sample(),
        }
    }
}

impl Stateful for NesMachine {
    type Scalars = NesScalars;
    type Config = NesConfig;
    const CHUNK: [u8; 4] = *b"NESB";
    const VERSION: u16 = 3;

    fn config(&self) -> &NesConfig {
        &self.config
    }

    fn save_scalars(&self, out: &mut NesScalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, src: &NesScalars) {
        self.cpu
            .restore(&src.cpu)
            .expect("validated Ricoh CPU snapshot");
        self.ppu.state = src.ppu;
        self.apu
            .restore(&src.apu)
            .expect("validated NES APU snapshot");
        self.mixer = src.mixer;
        self.audio.set_sample(src.expansion_sample);
        self.joy = src.joy;
        self.board = src.board;
        self.dma.state = src.dma;
    }

    fn validate(s: &NesScalars, config: &NesConfig) -> Result<(), StateError> {
        if config.profile.is_pal_cpu() {
            Cpu::<Rp2a07>::validate(&s.cpu, &())?;
        } else {
            Cpu::<Rp2a03>::validate(&s.cpu, &())?;
        }
        s.ppu.validate(config.profile.timing())?;
        s.apu.validate(apu_stub::revision(config.profile))?;
        s.mixer.validate(config.profile.timing())?;
        s.joy.validate()?;
        s.dma.validate()?;
        Ok(())
    }

    fn validate_cut(s: &NesScalars, config: &NesConfig, cut: Time) -> Result<(), StateError> {
        Self::validate(s, config)?;
        let tb = NesTimebase::new(config.profile.timing());
        if !tb.is_live(cut) || s.mixer.at() != cut.edge {
            return Err(StateError::InvalidScalar);
        }
        s.board.validate(cut.edge)?;
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        // Strictly ascending `(path, key)` order:
        // ([0,0,0,0], 1) < ([2,0,0,0], 1..=3) < ([3,0,0,0], 1..=2).
        f(&self.wram);
        f(&self.ppu.ciram);
        f(&self.ppu.oam);
        f(&self.ppu.palette);
        if let Some(cart) = self.cart.nrom() {
            if let Some(prg_ram) = cart.prg_ram_block() {
                f(prg_ram);
            }
            if let Some(chr_ram) = cart.chr_ram_block() {
                f(chr_ram);
            }
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.wram);
        f(&mut self.ppu.ciram);
        f(&mut self.ppu.oam);
        f(&mut self.ppu.palette);
        if let Some(cart) = self.cart.nrom_mut() {
            if let Some(prg_ram) = cart.prg_ram_block_mut() {
                f(prg_ram);
            }
            if let Some(chr_ram) = cart.chr_ram_block_mut() {
                f(chr_ram);
            }
        }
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
    /// This NROM-only fixture panics on test stand-ins.
    #[must_use]
    pub(crate) fn capture(machine: &NesMachine, cut: Time) -> Self {
        let cart = machine.cart.nrom().expect("Core1 NROM snapshot");
        Self {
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
        }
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
        self.scalars.put(&mut out);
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
        let magic: [u8; 4] = reader.get().map_err(|_| Core1SnapshotError::Truncated)?;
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
        let [profile_tag] = reader.get().map_err(|_| Core1SnapshotError::Truncated)?;
        let profile =
            NesConsoleProfile::from_u8(profile_tag).ok_or(Core1SnapshotError::InvalidEnvelope)?;
        let [routing_tag] = reader.get().map_err(|_| Core1SnapshotError::Truncated)?;
        let expansion_routing = ExpansionAudioRouting::from_u8(routing_tag)
            .ok_or(Core1SnapshotError::InvalidEnvelope)?;
        let [mixer_rev_tag] = reader.get().map_err(|_| Core1SnapshotError::Truncated)?;
        let mixer_revision =
            NesMixerRevision::from_u8(mixer_rev_tag).ok_or(Core1SnapshotError::InvalidEnvelope)?;
        let [domain_tag] = reader.get().map_err(|_| Core1SnapshotError::Truncated)?;
        if domain_tag != DomainId::Nes as u8 {
            return Err(Core1SnapshotError::InvalidState(StateError::InvalidScalar));
        }
        let mut edge = 0u64;
        edge.get(&mut reader)
            .map_err(|_| Core1SnapshotError::Truncated)?;
        let cut = Time::nes(edge);
        let payload_sha256: [u8; 32] = reader.get().map_err(|_| Core1SnapshotError::Truncated)?;

        let mut scalars = seed_scalars(profile);
        scalars
            .get(&mut reader)
            .map_err(Core1SnapshotError::InvalidState)?;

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
        NesMachine::validate_cut(&self.scalars, &machine.config, self.cut)
            .map_err(Core1SnapshotError::InvalidState)?;

        machine.load_scalars(&self.scalars);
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
    let cpu = super::machine::RicohCpu::cold(profile).snapshot();
    NesScalars {
        cpu,
        ppu: PpuRegState::cold(),
        apu: ApuState::cold(apu_stub::revision(profile)),
        joy: JoyPortsState::cold(),
        board: NesBoardScalars::cold(config),
        dma: DmaState::cold(),
        mixer: Resampler::cold(),
        expansion_sample: 0,
    }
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
