// SPDX-License-Identifier: MPL-2.0
//! SNES machine identity and continuation validation (ADR-0028 §8).

use alloc::boxed::Box;
use core::num::NonZeroU64;
use sha2::{Digest, Sha256};
use top_state::{
    Form, MachineIdentity, MemBlock, MemClass, MemId, Scratch, StateError, Stateful, Synced,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, Medium, PowerOn,
        Schema, Visitor,
    },
};
use top_time::{DomainId, Time};
use top_w65c816::{Cpu, Registers};

use super::{
    Board, BootMode, IplError, IplIdentity, IplRequest, Machine, Scalars, Snes,
    apu::Apu,
    audio::AudioClock,
    board::PowerOnPolicy,
    cart::{Cartridge, GsuRevision, Mapper},
    dma::Phase,
    ipl,
};
use crate::System;

const EPOCH: u32 = 2;
const CONTRACT: [u8; 3] = [1, 1, 2]; // Tie policy, raster timing, board phases.
pub(super) const WRAM_LEN: usize = 0x2_0000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BootError {
    CartridgeExtent,
    Ipl(IplError),
    State(StateError),
}

/// Immutable SNES row and attached chip identity used to validate continuations.
pub struct SnesStateConfig {
    board: Board,
    gsu: Option<GsuRevision>,
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = SnesStateConfig;
    const CHUNK: [u8; 4] = *b"SNES";
    const VERSION: u16 = 2;

    fn config(&self) -> &SnesStateConfig {
        &self.state_config
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.canonical_scalars();
    }

    fn load_scalars(&mut self, src: &Scalars) {
        self.state = *src;
        self.apu.smp.load_state(src.smp);
        self.apu.dsp = src.dsp;
    }

    fn validate(s: &Scalars, config: &SnesStateConfig) -> Result<(), StateError> {
        let board = &config.board;
        let gsu_valid = match (&s.gsu, config.gsu) {
            (Some(gsu), Some(revision)) => gsu.valid_for(revision.fast_multiplier()),
            (None, None) => true,
            _ => false,
        };
        if !gsu_valid
            || s.wram_addr >= 0x2_0000
            || s.refresh_remaining >= 40
            || s.line_start > s.master
            || !s.raster.valid(*board)
            || !s.ppu.valid()
            || !s.io.valid(s.master)
            || !s.apu_phase.valid(s.smp, s.dsp, s.apu)
            || !s.math.valid()
            || !s.dma.valid(s.master)
            || !s.witness.valid(s.master)
            || s.reset
                .is_some_and(|at| at < s.master || !board.clocks().is_live(Time::snes_master(at)))
            || s.cycle
                .is_some_and(|cycle| !cycle.valid() || s.dma.phase != Phase::Idle)
            || !s.cpu.valid_continuation(s.cycle.map(|cycle| cycle.pins))
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &Scalars, config: &SnesStateConfig, cut: Time) -> Result<(), StateError> {
        Self::validate(s, config)?;
        let board = &config.board;
        if !AudioClock::new(*board).valid(s.mixer, cut)
            || board.clocks().frontiers(cut) != Some((s.master, s.apu))
            || s.master.saturating_sub(1).saturating_sub(s.line_start) != u64::from(s.raster.h)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.wram);
        if !self.cart.sram.is_empty() {
            f(&self.cart.sram);
        }
        f(self.apu.smp.storage());
        f(self.ppu_ram.vram_block());
        f(self.ppu_ram.cgram_block());
        f(self.ppu_ram.oam_block());
        if let Some(gsu) = &self.cart.gsu {
            f(&gsu.cache);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.wram);
        if !self.cart.sram.is_empty() {
            f(&mut self.cart.sram);
        }
        f(self.apu.smp.storage_mut());
        f(self.ppu_ram.vram_block_mut());
        f(self.ppu_ram.cgram_block_mut());
        f(self.ppu_ram.oam_block_mut());
        if let Some(gsu) = &mut self.cart.gsu {
            f(&mut gsu.cache);
        }
    }
}

const BOARD_FILE: Schema<Scalars> = Schema {
    tag: Machine::CHUNK,
    version: Machine::VERSION,
    previous: None,
};

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut Scalars, v: &mut V) -> Result<(), Error> {
        v.instance([0; 4], &BOARD_FILE, s)
    }
}

impl System<Snes> {
    /// Boot a named board with a normalized cartridge and zero-filled SRAM.
    ///
    /// # Errors
    /// Rejects invalid cartridge extents or state layout.
    pub fn snes_boot(
        board: Board,
        mapper: Mapper,
        rom: Box<[u8]>,
        sram_len: usize,
        power: PowerOnPolicy,
        instance: NonZeroU64,
    ) -> Result<Self, BootError> {
        Self::snes_boot_with_ipl(
            board,
            mapper,
            rom,
            sram_len,
            power,
            instance,
            IplRequest::OpenIpl,
            BootMode::Play,
        )
    }

    /// Resolve the selected IPL and boot eligibility before constructing a board.
    ///
    /// # Errors
    /// Refuses missing or invalid stock firmware, an ineligible open IPL,
    /// invalid cartridge extents or state layout.
    #[allow(clippy::too_many_arguments)]
    pub fn snes_boot_with_ipl(
        board: Board,
        mapper: Mapper,
        rom: Box<[u8]>,
        sram_len: usize,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let (ipl, image) = ipl::resolve(request, mode).map_err(BootError::Ipl)?;
        if !mapper.accepts(rom.len(), sram_len) {
            return Err(BootError::CartridgeExtent);
        }
        let media_digest = Sha256::digest(&rom).into();
        let cart = Cartridge::new(mapper, rom, sram_len);
        let mut wram = MemBlock::new(
            MemId {
                path: [0; 4],
                key: 1,
            },
            MemClass::Volatile,
            WRAM_LEN,
        );
        let mut state = Scalars {
            gsu: cart.gsu.as_ref().map(|_| super::GsuScalars::default()),
            ..Scalars::default()
        };
        let power = match power {
            PowerOnPolicy::Zeroed => PowerOn {
                seed: 0,
                profile: file::FillProfile::Zeros,
            },
            PowerOnPolicy::Seeded(seed) => {
                seed_power(seed, &mut wram, &mut state);
                PowerOn {
                    seed,
                    profile: file::FillProfile::Seeded,
                }
            }
        };
        let ppu_ram = top_sppu::PpuRam::new(
            MemId {
                path: [0; 4],
                key: 4,
            },
            MemId {
                path: [0; 4],
                key: 5,
            },
            MemId {
                path: [0; 4],
                key: 6,
            },
        );
        let machine = Machine {
            board,
            state_config: SnesStateConfig {
                board,
                gsu: cart.gsu.as_ref().map(|chip| chip.revision),
            },
            apu: Apu::new(image),
            ipl,
            state,
            wram,
            ppu_ram,
            cart,
            media_digest,
            power,
        };
        let digest = machine.fingerprint();
        let mut synced = Synced::new(
            machine,
            instance,
            &MachineIdentity {
                fingerprint: digest,
                behaviour_epoch: EPOCH,
                tables: u64::from_le_bytes([CONTRACT[0], CONTRACT[1], CONTRACT[2], 0, 0, 0, 0, 0]),
                continuations: &[file::layout::<Cpu>()],
                host_event_capacity: 1,
            },
        )
        .map_err(BootError::State)?;
        synced.set_cut(Time::snes_master(0));
        Ok(Self::new(synced))
    }

    #[must_use]
    pub const fn snes_ipl_identity(&self) -> IplIdentity {
        self.machine.sys.ipl
    }

    #[must_use]
    pub const fn snes_board(&self) -> Board {
        self.machine.sys.board
    }

    #[must_use]
    pub const fn snes_mapper(&self) -> Mapper {
        self.machine.sys.cart.mapper
    }

    #[must_use]
    pub const fn snes_media_digest(&self) -> [u8; 32] {
        self.machine.sys.media_digest
    }

    #[must_use]
    pub fn snes_rom_len(&self) -> usize {
        self.machine.sys.cart.rom.len()
    }

    #[must_use]
    pub fn snes_sram(&self) -> &[u8] {
        self.machine.sys.cart.sram.bytes()
    }

    #[must_use]
    pub const fn snes_power_on(&self) -> PowerOn {
        self.machine.sys.power
    }

    #[must_use]
    pub const fn snes_audio_index(&self) -> u64 {
        self.machine.sys.state.mixer.index()
    }

    /// Seed durable battery SRAM before the first guest edge at cold power-on.
    ///
    /// # Errors
    /// Refuses a non-power-on cut or a mismatched byte length.
    pub fn snes_import_initial_sram(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        let m = &mut self.machine.sys;
        if m.state.master != 0 || m.state.apu != 0 || bytes.len() != m.cart.sram.len() {
            return Err(StateError::InvalidScalar);
        }
        if !bytes.is_empty() && !m.cart.sram.write(0, bytes) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    #[must_use]
    pub const fn snes_state_identity(&self) -> ([u8; 16], u32, u64) {
        (
            self.machine.configuration_fingerprint(),
            self.machine.behaviour_epoch(),
            self.machine.schema_digest(),
        )
    }

    #[must_use]
    pub const fn snes_positional_len(&self) -> usize {
        top_state::size_bound(&self.machine)
    }

    /// # Errors
    /// Refuses a short output or provisional state.
    pub fn save_snes_positional(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// # Errors
    /// Refuses an incompatible or invalid continuation.
    pub fn load_snes_positional(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::decode_checked(
            &mut self.machine,
            Form::Positional,
            input,
            scratch,
            Machine::validate_cut,
        )?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// # Errors
    /// Refuses a short output, provisional state or schema mismatch.
    pub fn save_snes_file(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, Error> {
        let config = FileConfig::new(&self.machine.sys);
        config.with_identity(|identity| file::encode(&self.machine, identity, out, scratch))
    }

    /// Save a portable File image with opaque session chunks (`META`/`THMB`).
    ///
    /// # Errors
    /// Refuses a short output, provisional state, invalid chunk keys or schema mismatch.
    pub fn save_snes_file_with_session(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
        session: &[file::SessionChunk<'_>],
    ) -> Result<usize, Error> {
        let config = FileConfig::new(&self.machine.sys);
        config.with_identity(|identity| {
            file::encode_with_session(&self.machine, identity, out, scratch, session)
        })
    }

    /// # Errors
    /// Refuses an incompatible or invalid image before modifying machine state.
    pub fn load_snes_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, Error> {
        let config = FileConfig::new(&self.machine.sys);
        let report = config.with_identity(|identity| {
            file::decode(
                &mut self.machine,
                identity,
                input,
                scratch,
                directory,
                file::MediaPolicy::Require,
            )
        })?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(report)
    }

    /// # Errors
    /// Refuses invalid state or a schema mismatch.
    pub fn snes_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), Error> {
        let config = FileConfig::new(&self.machine.sys);
        config.with_identity(|identity| file::buffer_requirements(&self.machine, identity, scratch))
    }

    /// Queue a warm reset at a master edge. There is one pending reset slot.
    #[must_use]
    pub fn snes_reset_at(&mut self, at: Time) -> bool {
        let m = &mut self.machine.sys;
        if at.domain != DomainId::SnesMaster
            || !m.board.clocks().is_live(at)
            || at.edge < m.state.master
            || m.state.reset.is_some()
        {
            return false;
        }
        m.state.reset = Some(at.edge);
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        true
    }
}

fn seed_power(seed: u64, wram: &mut MemBlock, state: &mut Scalars) {
    let mut next = seed;
    let mut word = || {
        next = next.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mixed = (next ^ (next >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (mixed ^ (mixed >> 31)).to_le_bytes()
    };
    for offset in (0..WRAM_LEN).step_by(8) {
        let written = wram.write(offset, &word());
        debug_assert!(written);
    }
    let [al, ah, x, y, sl, p, ..] = word();
    state.cpu = Cpu::power_on(Registers {
        a: u16::from_le_bytes([al, ah]),
        x: x.into(),
        y: y.into(),
        s: 0x0100 | u16::from(sl),
        p: (p & 0xc3) | 0x34,
        e: true,
        pc: 0,
        k: 0,
        dbr: 0,
        d: 0,
    });
    let [al, am, ah, ql, qh, pl, ph, _] = word();
    state.wram_addr = u32::from_le_bytes([al, am, ah & 1, 0]);
    state.math.quotient = u16::from_le_bytes([ql, qh]);
    state.math.product = u16::from_le_bytes([pl, ph]);
    let [a, b, c, d, e, f, g, h] = word();
    state.io.joy = [[a, b], [c, d], [e, f], [g, h]].map(u16::from_le_bytes);
}

impl Machine {
    pub(super) fn canonical_scalars(&self) -> Scalars {
        Scalars {
            smp: self.apu.smp.state(),
            dsp: self.apu.dsp,
            ..self.state
        }
    }

    fn wiring(&self) -> [u8; 2] {
        [self.board as u8, self.cart.mapper.identity()]
    }

    fn fingerprint(&self) -> [u8; 16] {
        let (kind, ipl_hash) = self.ipl.wire();
        let digest = Sha256::new()
            .chain_update(b"TopEmu SNES board")
            .chain_update(CONTRACT)
            .chain_update(self.wiring())
            .chain_update(
                u64::try_from(self.cart.sram.len())
                    .unwrap_or_default()
                    .to_le_bytes(),
            )
            .chain_update(self.power.seed.to_le_bytes())
            .chain_update([self.power.profile as u8])
            .chain_update(self.media_digest)
            .chain_update([kind])
            .chain_update(ipl_hash)
            .finalize();
        let mut identity = [0; 16];
        identity.copy_from_slice(&digest[..16]);
        identity
    }
}

struct FileConfig {
    wiring: [u8; 2],
    power: PowerOn,
    media: [Medium; 2],
    ipl_kind: [u8; 1],
}

impl FileConfig {
    fn new(machine: &Machine) -> Self {
        let (kind, hash) = machine.ipl.wire();
        Self {
            wiring: machine.wiring(),
            power: machine.power,
            ipl_kind: [kind],
            media: [
                Medium {
                    hash: machine.media_digest,
                    len: u64::try_from(machine.cart.rom.len()).unwrap_or_default(),
                },
                Medium { hash, len: 64 },
            ],
        }
    }

    fn with_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 1,
            release: EPOCH,
            power: self.power,
            fields: &[
                IdentityField {
                    name: "SNES timing contract",
                    bytes: &CONTRACT,
                },
                IdentityField {
                    name: "SNES board and mapper",
                    bytes: &self.wiring,
                },
                IdentityField {
                    name: "SNES IPL kind",
                    bytes: &self.ipl_kind,
                },
            ],
            manifest: &self.media,
        })
    }
}
