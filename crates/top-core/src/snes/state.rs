// SPDX-License-Identifier: MPL-2.0
//! SNES machine identity and continuation validation (ADR-0028 §8).

use alloc::{boxed::Box, sync::Arc};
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
    cart::{Cartridge, Mapper},
    chips::{
        bsx_st::{
            BsxBootError, BsxCartridge, BsxComposition, admit_base_rom, admit_stock_base_rom,
        },
        cx4::{
            Cx4, Cx4Scalars, admit_canonical as admit_cx4_canonical,
            admit_firmware as admit_cx4_firmware,
        },
        misc::{MiscScalars, RtcBootPolicy, RtcDirtyState, RtcPersistRecord, rtc_kind},
        msu1::{Msu1Device, Msu1Scalars},
        nec_dsp::{NecDsp, NecDspScalars, admit_canonical, admit_firmware},
        sa1::{IRAM_LEN, Sa1Scalars},
    },
    dma::Phase,
    ipl,
    xband::{
        XbandCartridge, XbandScalars, admit_firmware as admit_xband_firmware,
        admit_stock_firmware as admit_xband_stock_firmware,
    },
};
use crate::System;
use top_cart::snes::{
    BSX_FLASH_BYTES, BSX_TOWN_SRAM_BYTES, BsxBaseRomSpec, CANONICAL_CX4_DATA, Cx4BoardSpec,
    Cx4FirmwareError, Cx4FirmwareInput, Cx4FirmwareSpec, Msu1ManifestError, Msu1Source,
    NecBoardSpec, NecFirmwareError, NecFirmwareInput, NecFirmwarePair, VerifiedBsxBaseRom,
    VerifiedCx4Firmware, VerifiedNecFirmware, VerifiedXbandFirmware, XBAND_SRAM_BYTES,
    XbandFirmwareError, XbandFirmwareInput, XbandFirmwareSpec, msu1_compatible_mapper,
    msu1_compatible_nec, xband_compatible_game_mapper, xband_compatible_nec,
};

const EPOCH: u32 = 2;
const CONTRACT: [u8; 3] = [1, 1, 2]; // Tie policy, raster timing, board phases.
pub(super) const WRAM_LEN: usize = 0x2_0000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BootError {
    CartridgeExtent,
    /// RTC seed does not match the installed clock or canonical record format.
    RtcSeed,
    Ipl(IplError),
    NecFirmware(NecFirmwareError),
    Cx4Firmware(Cx4FirmwareError),
    Bsx(BsxBootError),
    Msu1(Msu1ManifestError),
    Xband(XbandFirmwareError),
    State(StateError),
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = (Board, Mapper);
    const CHUNK: [u8; 4] = *b"SNES";
    const VERSION: u16 = 2;

    fn config(&self) -> &Self::Config {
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

    fn validate(s: &Scalars, config: &Self::Config) -> Result<(), StateError> {
        let (board, mapper) = *config;
        let gsu_revision = match mapper {
            Mapper::SuperFx { revision, .. } => Some(revision),
            _ => None,
        };
        let gsu_valid = match (&s.gsu, gsu_revision) {
            (Some(gsu), Some(revision)) => gsu.valid_for(revision.fast_multiplier()),
            (None, None) => true,
            _ => false,
        };
        if !gsu_valid
            || !MiscScalars::valid(s.misc.as_ref(), mapper, board)
            || s.wram_addr >= 0x2_0000
            || s.refresh_remaining >= 40
            || s.line_start > s.master
            || !s.raster.valid(board)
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
            || s.sa1.is_some() != matches!(mapper, Mapper::Sa1 { .. })
            || s.sa1.as_ref().is_some_and(|sa1| !sa1.valid())
            || s.cx4.is_some() != matches!(mapper, Mapper::Cx4 { .. })
            || s.cx4.is_some_and(|cx4| !cx4.valid(board, s.master, None))
            || s.bsx.is_some() != matches!(mapper, Mapper::Bsx { .. })
            || s.bsx.as_ref().is_some_and(|bsx| !bsx.valid(mapper))
            || !s.cpu.valid_continuation(s.cycle.map(|cycle| cycle.pins))
            || s.nec_dsp
                .is_some_and(|nec| !nec.valid(board, s.master, None))
            || s.msu1.is_some_and(|msu1| !msu1.valid(s.master))
            || s.xband.as_ref().is_some_and(|xband| !xband.valid())
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &Scalars, config: &Self::Config, cut: Time) -> Result<(), StateError> {
        Self::validate(s, config)?;
        let board = config.0;
        if !AudioClock::new(board).valid(s.mixer, cut)
            || board.clocks().frontiers(cut) != Some((s.master, s.apu))
            || s.master.saturating_sub(1).saturating_sub(s.line_start) != u64::from(s.raster.h)
            || s.nec_dsp
                .is_some_and(|nec| !nec.valid(board, s.master, Some(cut)))
            || s.cx4
                .is_some_and(|cx4| !cx4.valid(board, s.master, Some(cut)))
            || s.msu1
                .is_some_and(|msu1| !msu1.valid_cut(board, s.mixer, cut))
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
        if let Some(iram) = &self.sa1_iram {
            f(iram);
        }
        if let Some(gsu) = &self.cart.gsu {
            f(&gsu.cache);
        }
        if let Some(nec) = self.nec_dsp.as_ref().filter(|nec| !nec.dram.is_empty()) {
            f(&nec.dram);
        }
        if let Some(cx4) = &self.cx4 {
            f(&cx4.ram);
            f(&cx4.pram);
        }
        if let Some(bsx) = &self.bsx {
            f(&bsx.psram);
            if let Some(flash) = &bsx.flash {
                f(flash);
            }
        }
        if let Some(xband) = &self.xband {
            f(xband.sram.block());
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
        if let Some(iram) = &mut self.sa1_iram {
            f(iram);
        }
        if let Some(gsu) = &mut self.cart.gsu {
            f(&mut gsu.cache);
        }
        if let Some(nec) = self.nec_dsp.as_mut().filter(|nec| !nec.dram.is_empty()) {
            f(&mut nec.dram);
        }
        if let Some(cx4) = &mut self.cx4 {
            f(&mut cx4.ram);
            f(&mut cx4.pram);
        }
        if let Some(bsx) = &mut self.bsx {
            f(&mut bsx.psram);
            if let Some(flash) = &mut bsx.flash {
                f(flash);
            }
        }
        if let Some(xband) = &mut self.xband {
            f(xband.sram.block_mut());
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
    /// Boot a named board with a normalized cartridge.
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
        Self::snes_boot_with_rtc(
            board,
            mapper,
            rom,
            sram_len,
            power,
            instance,
            request,
            mode,
            RtcBootPolicy::FactoryCold,
        )
    }

    /// Boot with an explicit cartridge RTC policy. The resolved calendar and
    /// any deferred offline tick are initialized once, during construction.
    ///
    /// # Errors
    /// Rejects invalid cartridge extents, IPL, RTC seed or state layout.
    #[allow(clippy::too_many_arguments)]
    pub fn snes_boot_with_rtc(
        board: Board,
        mapper: Mapper,
        rom: Box<[u8]>,
        sram_len: usize,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
        rtc: RtcBootPolicy,
    ) -> Result<Self, BootError> {
        Self::snes_boot_inner(
            board, mapper, rom, sram_len, power, instance, request, mode, rtc, None,
        )
    }

    /// Boot a SNES board with an FXPAK revision 2 MSU-1 cartridge device attached
    /// alongside any compatible mapper (`LoROM`, `HiROM`, `ExHiROM`, SA-1, or Super FX).
    ///
    /// # Errors
    /// Refuses incompatible board combinations, invalid MSU-1 manifests,
    /// missing/invalid IPL, invalid cartridge extents, or state layout errors.
    #[allow(clippy::too_many_arguments)]
    pub fn snes_boot_with_msu1(
        board: Board,
        mapper: Mapper,
        rom: Box<[u8]>,
        sram_len: usize,
        msu1: Arc<dyn Msu1Source>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        Self::snes_boot_inner(
            board,
            mapper,
            rom,
            sram_len,
            power,
            instance,
            request,
            mode,
            RtcBootPolicy::FactoryCold,
            Some(msu1),
        )
    }

    // Power-on fills, cartridge extents, optional RTC/MSU-1 device and identity are assembled together.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn snes_boot_inner(
        board: Board,
        mapper: Mapper,
        rom: Box<[u8]>,
        sram_len: usize,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
        rtc: RtcBootPolicy,
        msu1: Option<Arc<dyn Msu1Source>>,
    ) -> Result<Self, BootError> {
        let (ipl, image) = ipl::resolve(request, mode).map_err(BootError::Ipl)?;
        if matches!(mapper, Mapper::Cx4 { .. }) {
            return Err(BootError::Cx4Firmware(Cx4FirmwareError::MissingRole {
                role_id: CANONICAL_CX4_DATA.role_id,
                expected_bytes: CANONICAL_CX4_DATA.bytes,
            }));
        }
        if matches!(mapper, Mapper::Bsx { .. }) {
            return Err(BootError::Bsx(BsxBootError::CompositionRequired));
        }
        if !rtc.valid_for(rtc_kind(mapper)) {
            return Err(BootError::RtcSeed);
        }
        if !mapper.accepts(rom.len(), sram_len) {
            return Err(BootError::CartridgeExtent);
        }
        let msu1_dev = match msu1 {
            Some(source) => {
                if !msu1_compatible_mapper(mapper) {
                    return Err(BootError::Msu1(
                        Msu1ManifestError::UnsupportedBoardCombination,
                    ));
                }
                Some(Msu1Device::new(source).map_err(BootError::Msu1)?)
            }
            None => None,
        };
        let media_digest = Sha256::digest(&rom).into();
        let mut cart = Cartridge::new(mapper, rom, sram_len);
        let mut wram = MemBlock::new(
            MemId {
                path: [0; 4],
                key: 1,
            },
            MemClass::Volatile,
            WRAM_LEN,
        );
        let mut state = Scalars {
            sa1: matches!(mapper, Mapper::Sa1 { .. }).then(Sa1Scalars::default),
            gsu: cart.gsu.as_ref().map(|_| super::GsuScalars::default()),
            misc: MiscScalars::new(mapper, rtc),
            msu1: msu1_dev
                .as_ref()
                .map(|dev| Msu1Scalars::power_on(dev.manifest())),
            ..Scalars::default()
        };
        let mut sa1_iram = state.sa1.is_some().then(|| {
            MemBlock::new(
                MemId {
                    path: [0; 4],
                    key: 10,
                },
                MemClass::Volatile,
                IRAM_LEN,
            )
        });
        let power = match power {
            PowerOnPolicy::Zeroed => PowerOn {
                seed: 0,
                profile: file::FillProfile::Zeros,
            },
            PowerOnPolicy::Seeded(seed) => {
                seed_power(seed, &mut wram, &mut state);
                if let Some(iram) = &mut sa1_iram {
                    if !cart.iram_is_battery() {
                        fill_seeded(iram, &mut (seed ^ 0x4952_414d));
                    }
                    if matches!(mapper, Mapper::Sa1 { battery: false }) {
                        fill_seeded(&mut cart.sram, &mut (seed ^ 0x4257_524d));
                    }
                }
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
            state_config: (board, mapper),
            apu: Apu::new(image),
            ipl,
            state,
            wram,
            ppu_ram,
            cart,
            sa1_iram,
            nec_dsp: None,
            cx4: None,
            bsx: None,
            msu1: msu1_dev,
            xband: None,
            media_digest,
            power,
            rtc_boot: rtc_kind(mapper).map(|_| rtc),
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

    /// The exact clock policy to reuse for deterministic replay, including any
    /// one-shot offline delta. Absent on boards without a clock.
    #[must_use]
    pub const fn snes_rtc_boot_policy(&self) -> Option<RtcBootPolicy> {
        self.machine.sys.rtc_boot
    }

    /// Snapshot the separate RTC battery payload and its flush generation.
    #[must_use]
    pub fn snes_rtc_persistence(&self) -> Option<(RtcPersistRecord, RtcDirtyState)> {
        self.machine.sys.state.misc.as_ref()?.persistence()
    }

    /// Confirm only the generation captured by a completed durable write.
    pub fn snes_confirm_rtc_flushed(&mut self, generation: u64) {
        if let Some(chip) = &mut self.machine.sys.state.misc {
            chip.confirm(generation);
        }
    }

    /// Boot a SNES board with an LLE-verified NEC DSP (`DSP-1/1A/1B/2/3/4` or
    /// `ST010/ST011`) using the canonical firmware inventory pair for `spec.chip`.
    ///
    /// # Errors
    /// Refuses missing, mismatched, or invalid NEC firmware, incompatible board
    /// geometry, invalid IPL, or state layout errors before constructing the machine.
    #[allow(clippy::too_many_arguments)] // Mirrors `snes_boot_with_ipl` plus NEC board and firmware inputs.
    pub fn snes_boot_with_nec(
        board: Board,
        spec: NecBoardSpec,
        rom: Box<[u8]>,
        firmware: NecFirmwareInput<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let verified = admit_canonical(spec.chip, firmware).map_err(BootError::NecFirmware)?;
        Self::snes_boot_with_verified_nec(
            board, spec, rom, verified, None, power, instance, request, mode,
        )
    }

    /// Boot a SNES board with a verified NEC DSP (`DSP-1/1A/1B/2/3/4`) and an
    /// attached FXPAK MSU-1 device (`cart.rs` §7, U-1584).
    ///
    /// # Errors
    /// Refuses unverified combinations (such as `ST010`/`ST011` + MSU-1),
    /// invalid NEC firmware, invalid MSU-1 manifests, or invalid IPL/extents.
    #[allow(clippy::too_many_arguments)]
    pub fn snes_boot_with_nec_and_msu1(
        board: Board,
        spec: NecBoardSpec,
        rom: Box<[u8]>,
        firmware: NecFirmwareInput<'_>,
        msu1: Arc<dyn Msu1Source>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let verified = admit_canonical(spec.chip, firmware).map_err(BootError::NecFirmware)?;
        Self::snes_boot_with_verified_nec(
            board,
            spec,
            rom,
            verified,
            Some(msu1),
            power,
            instance,
            request,
            mode,
        )
    }

    /// Boot a SNES board with a NEC DSP verified against an explicit firmware pair
    /// specification (used for synthetic test role digests without retail firmware).
    ///
    /// # Errors
    /// Refuses missing, mismatched, or invalid NEC firmware, incompatible board
    /// geometry, invalid IPL, or state layout errors before constructing the machine.
    #[allow(clippy::too_many_arguments)] // Mirrors `snes_boot_with_nec` with explicit expected pair.
    pub fn snes_boot_with_nec_pair(
        board: Board,
        spec: NecBoardSpec,
        rom: Box<[u8]>,
        expected: &NecFirmwarePair,
        firmware: NecFirmwareInput<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let verified = admit_firmware(expected, firmware).map_err(BootError::NecFirmware)?;
        Self::snes_boot_with_verified_nec(
            board, spec, rom, verified, None, power, instance, request, mode,
        )
    }

    /// Boot a SNES board with an explicit NEC DSP firmware pair and an attached
    /// FXPAK MSU-1 device (for synthetic test fixtures without retail firmware).
    ///
    /// # Errors
    /// Refuses unverified NEC+MSU-1 combinations, invalid NEC firmware, invalid
    /// MSU-1 manifests, or invalid IPL/extents.
    #[allow(clippy::too_many_arguments)]
    pub fn snes_boot_with_nec_pair_and_msu1(
        board: Board,
        spec: NecBoardSpec,
        rom: Box<[u8]>,
        expected: &NecFirmwarePair,
        firmware: NecFirmwareInput<'_>,
        msu1: Arc<dyn Msu1Source>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let verified = admit_firmware(expected, firmware).map_err(BootError::NecFirmware)?;
        Self::snes_boot_with_verified_nec(
            board,
            spec,
            rom,
            verified,
            Some(msu1),
            power,
            instance,
            request,
            mode,
        )
    }

    // Power-on fills, verified NEC firmware, optional MSU-1 device and identity are assembled together.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn snes_boot_with_verified_nec(
        board: Board,
        spec: NecBoardSpec,
        rom: Box<[u8]>,
        verified: top_cart::snes::VerifiedNecFirmware,
        msu1: Option<Arc<dyn Msu1Source>>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let (ipl, image) = ipl::resolve(request, mode).map_err(BootError::Ipl)?;
        if !spec.bus_map.compatible_with(spec.chip, spec.mapper) {
            return Err(BootError::NecFirmware(NecFirmwareError::GeometryMismatch {
                chip: spec.chip,
                bus_map: spec.bus_map,
            }));
        }
        let msu1_dev = match msu1 {
            Some(source) => {
                if !msu1_compatible_nec(spec.chip, spec.bus_map, spec.mapper) {
                    return Err(BootError::Msu1(
                        Msu1ManifestError::UnsupportedBoardCombination,
                    ));
                }
                Some(Msu1Device::new(source).map_err(BootError::Msu1)?)
            }
            None => None,
        };
        let main_rom: Box<[u8]> = if let Some(main_len) = verified.stripped_main_rom_len {
            let Some(stripped) = rom.get(..main_len) else {
                return Err(BootError::CartridgeExtent);
            };
            stripped.to_vec().into_boxed_slice()
        } else {
            rom
        };
        if !spec.valid_geometry(main_rom.len()) {
            return Err(BootError::CartridgeExtent);
        }
        let media_digest = Sha256::digest(&main_rom).into();
        let cart =
            Cartridge::new_with_nec(spec.mapper, main_rom, spec.sram_bytes, Some(spec.bus_map));
        let nec_dsp = NecDsp::from_verified(spec, verified);
        let mut wram = MemBlock::new(
            MemId {
                path: [0; 4],
                key: 1,
            },
            MemClass::Volatile,
            WRAM_LEN,
        );
        let mut state = Scalars {
            nec_dsp: Some(NecDspScalars::cold(spec.chip, spec.bus_map)),
            msu1: msu1_dev
                .as_ref()
                .map(|dev| Msu1Scalars::power_on(dev.manifest())),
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
            state_config: (board, spec.mapper),
            apu: Apu::new(image),
            ipl,
            state,
            wram,
            ppu_ram,
            cart,
            sa1_iram: None,
            nec_dsp: Some(nec_dsp),
            cx4: None,
            bsx: None,
            msu1: msu1_dev,
            xband: None,
            media_digest,
            power,
            rtc_boot: None,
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

    /// Boot a SNES board with an LLE-verified Capcom Cx4 (`HG51B169`) using the
    /// canonical `snes-cx4-data` firmware specification (D6).
    ///
    /// # Errors
    /// Refuses missing, ambiguous, wrong-sized, or digest-mismatched data ROMs,
    /// invalid cartridge extents, invalid IPL, or state layout errors.
    #[allow(clippy::too_many_arguments)]
    pub fn snes_boot_with_cx4(
        board: Board,
        spec: Cx4BoardSpec,
        rom: Box<[u8]>,
        firmware: Cx4FirmwareInput<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let verified = admit_cx4_canonical(firmware).map_err(BootError::Cx4Firmware)?;
        Self::snes_boot_with_verified_cx4(
            board, spec, rom, verified, power, instance, request, mode,
        )
    }

    /// Boot a SNES board with a Cx4 verified against an explicit data ROM
    /// specification (used for synthetic unit/integration fixtures without
    /// retail firmware).
    ///
    /// # Errors
    /// Refuses missing, ambiguous, wrong-sized, or digest-mismatched data ROMs,
    /// invalid cartridge extents, invalid IPL, or state layout errors.
    #[allow(clippy::too_many_arguments)]
    pub fn snes_boot_with_cx4_spec(
        board: Board,
        spec: Cx4BoardSpec,
        rom: Box<[u8]>,
        expected: &Cx4FirmwareSpec,
        firmware: Cx4FirmwareInput<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let verified = admit_cx4_firmware(expected, firmware).map_err(BootError::Cx4Firmware)?;
        Self::snes_boot_with_verified_cx4(
            board, spec, rom, verified, power, instance, request, mode,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn snes_boot_with_verified_cx4(
        board: Board,
        spec: Cx4BoardSpec,
        rom: Box<[u8]>,
        verified: VerifiedCx4Firmware,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let (ipl, image) = ipl::resolve(request, mode).map_err(BootError::Ipl)?;
        if !spec.valid_geometry(rom.len()) {
            return Err(BootError::CartridgeExtent);
        }
        let mapper = spec.mapper();
        let media_digest = Sha256::digest(&rom).into();
        let cart = Cartridge::new(mapper, rom, 0);
        let cx4 = Cx4::from_verified(spec, verified);
        let mut wram = MemBlock::new(
            MemId {
                path: [0; 4],
                key: 1,
            },
            MemClass::Volatile,
            WRAM_LEN,
        );
        let mut state = Scalars {
            cx4: Some(Cx4Scalars::cold()),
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
            state_config: (board, mapper),
            apu: Apu::new(image),
            ipl,
            state,
            wram,
            ppu_ram,
            cart,
            sa1_iram: None,
            nec_dsp: None,
            cx4: Some(cx4),
            bsx: None,
            msu1: None,
            xband: None,
            media_digest,
            power,
            rtc_boot: None,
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

    /// Boot a Satellaview (BS-X) offline composition using the canonical verified
    /// stock Japan Rev 1 base cartridge ROM (`snes-bsx-jp-rev1`).
    ///
    /// # Errors
    /// Refuses missing, wrong-role, or mismatched BS-X base ROMs, boards without
    /// the 28-pin expansion port when the receiver is enabled, invalid pack or
    /// direct-boot declarations, invalid clock seeds, IPL errors, or state errors.
    pub fn snes_boot_with_bsx(
        board: Board,
        composition: BsxComposition<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let verified = admit_stock_base_rom(composition.base_rom)
            .map_err(|err| BootError::Bsx(BsxBootError::BaseRom(err)))?;
        Self::snes_boot_with_verified_bsx(
            board,
            verified,
            composition,
            power,
            instance,
            request,
            mode,
        )
    }

    /// Boot a Satellaview (BS-X) offline composition verified against an explicit
    /// base ROM specification (for synthetic fixtures or explicit non-stock images).
    ///
    /// # Errors
    /// See [`Self::snes_boot_with_bsx`].
    #[allow(clippy::too_many_arguments)]
    pub fn snes_boot_with_bsx_spec(
        board: Board,
        expected_base: &BsxBaseRomSpec,
        stock_base: bool,
        composition: BsxComposition<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let verified = admit_base_rom(expected_base, stock_base, composition.base_rom)
            .map_err(|err| BootError::Bsx(BsxBootError::BaseRom(err)))?;
        Self::snes_boot_with_verified_bsx(
            board,
            verified,
            composition,
            power,
            instance,
            request,
            mode,
        )
    }

    // Power-on fills, BS-X composition media, and resulting identity are assembled together.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn snes_boot_with_verified_bsx(
        board: Board,
        base_rom: VerifiedBsxBaseRom,
        composition: BsxComposition<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let (ipl, image) = ipl::resolve(request, mode).map_err(BootError::Ipl)?;
        let (mut bsx, bsx_scalars, mapper) =
            BsxCartridge::build(board, &base_rom, composition).map_err(BootError::Bsx)?;
        if !mapper.accepts(base_rom.bytes.len(), BSX_TOWN_SRAM_BYTES) {
            return Err(BootError::CartridgeExtent);
        }
        let media_digest = base_rom.sha256;
        let cart = Cartridge::new(mapper, base_rom.bytes, BSX_TOWN_SRAM_BYTES);
        let mut wram = MemBlock::new(
            MemId {
                path: [0; 4],
                key: 1,
            },
            MemClass::Volatile,
            WRAM_LEN,
        );
        let mut state = Scalars {
            bsx: Some(bsx_scalars),
            ..Scalars::default()
        };
        let power = match power {
            PowerOnPolicy::Zeroed => PowerOn {
                seed: 0,
                profile: file::FillProfile::Zeros,
            },
            PowerOnPolicy::Seeded(seed) => {
                seed_power(seed, &mut wram, &mut state);
                fill_seeded(&mut bsx.psram, &mut (seed ^ 0x5053_524d));
                PowerOn {
                    seed,
                    profile: file::FillProfile::Seeded,
                }
            }
        };
        bsx.init_direct_psram();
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
            state_config: (board, mapper),
            apu: Apu::new(image),
            ipl,
            state,
            wram,
            ppu_ram,
            cart,
            sa1_iram: None,
            nec_dsp: None,
            cx4: None,
            bsx: Some(bsx),
            msu1: None,
            xband: None,
            media_digest,
            power,
            rtc_boot: None,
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

    /// Boot a stock SNES XBAND cartridge (USA v1.0.1 or Japan) composed over a
    /// compatible plain pass-through game (`LoROM`, `HiROM`, or `ExHiROM`).
    ///
    /// # Errors
    /// Refuses missing/unrecognized XBAND firmware, incompatible game boards or
    /// extents, invalid IPL, or state layout errors.
    #[allow(clippy::too_many_arguments)]
    pub fn snes_boot_with_xband(
        board: Board,
        xband_firmware: XbandFirmwareInput<'_>,
        offline_modem: bool,
        game_mapper: Mapper,
        game_rom: Box<[u8]>,
        game_sram_len: usize,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let verified = admit_xband_stock_firmware(xband_firmware).map_err(BootError::Xband)?;
        Self::snes_boot_with_verified_xband(
            board,
            verified,
            offline_modem,
            game_mapper,
            game_rom,
            game_sram_len,
            None,
            power,
            instance,
            request,
            mode,
        )
    }

    /// Boot an SNES XBAND cartridge verified against an explicit firmware
    /// specification (for synthetic fixtures or custom builds) over a plain
    /// pass-through game (`LoROM`, `HiROM`, or `ExHiROM`).
    ///
    /// # Errors
    /// See [`Self::snes_boot_with_xband`].
    #[allow(clippy::too_many_arguments)]
    pub fn snes_boot_with_xband_spec(
        board: Board,
        expected_xband: &XbandFirmwareSpec,
        stock_xband: bool,
        xband_firmware: XbandFirmwareInput<'_>,
        offline_modem: bool,
        game_mapper: Mapper,
        game_rom: Box<[u8]>,
        game_sram_len: usize,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let verified = admit_xband_firmware(expected_xband, stock_xband, xband_firmware)
            .map_err(BootError::Xband)?;
        Self::snes_boot_with_verified_xband(
            board,
            verified,
            offline_modem,
            game_mapper,
            game_rom,
            game_sram_len,
            None,
            power,
            instance,
            request,
            mode,
        )
    }

    /// Boot a stock SNES XBAND cartridge over a verified LLE NEC DSP game
    /// (for example Super Mario Kart on HiROM + DSP-1/DSP-1B; `xband.rs` note 4).
    ///
    /// # Errors
    /// Refuses missing/invalid XBAND or NEC DSP firmware, unsupported board
    /// combinations, invalid extents, or IPL/state errors.
    #[allow(clippy::too_many_arguments)]
    pub fn snes_boot_with_xband_and_nec(
        board: Board,
        xband_firmware: XbandFirmwareInput<'_>,
        offline_modem: bool,
        game_spec: NecBoardSpec,
        game_rom: Box<[u8]>,
        nec_firmware: NecFirmwareInput<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let verified_xband =
            admit_xband_stock_firmware(xband_firmware).map_err(BootError::Xband)?;
        let verified_nec =
            admit_canonical(game_spec.chip, nec_firmware).map_err(BootError::NecFirmware)?;
        Self::snes_boot_with_verified_xband(
            board,
            verified_xband,
            offline_modem,
            game_spec.mapper,
            game_rom,
            game_spec.sram_bytes,
            Some((game_spec, verified_nec)),
            power,
            instance,
            request,
            mode,
        )
    }

    /// Boot an SNES XBAND cartridge verified against explicit XBAND and NEC DSP
    /// firmware specifications (used by synthetic coprocessor pass-through
    /// fixtures without retail ROM or firmware bytes).
    ///
    /// # Errors
    /// See [`Self::snes_boot_with_xband_and_nec`].
    #[allow(clippy::too_many_arguments)]
    pub fn snes_boot_with_xband_spec_and_nec_pair(
        board: Board,
        expected_xband: &XbandFirmwareSpec,
        stock_xband: bool,
        xband_firmware: XbandFirmwareInput<'_>,
        offline_modem: bool,
        game_spec: NecBoardSpec,
        game_rom: Box<[u8]>,
        expected_nec: &NecFirmwarePair,
        nec_firmware: NecFirmwareInput<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let verified_xband = admit_xband_firmware(expected_xband, stock_xband, xband_firmware)
            .map_err(BootError::Xband)?;
        let verified_nec =
            admit_firmware(expected_nec, nec_firmware).map_err(BootError::NecFirmware)?;
        Self::snes_boot_with_verified_xband(
            board,
            verified_xband,
            offline_modem,
            game_spec.mapper,
            game_rom,
            game_spec.sram_bytes,
            Some((game_spec, verified_nec)),
            power,
            instance,
            request,
            mode,
        )
    }

    // Power-on fills, dual-cart XBAND + game/NEC assembly, and identity are built together.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn snes_boot_with_verified_xband(
        board: Board,
        verified_xband: VerifiedXbandFirmware,
        offline_modem: bool,
        game_mapper: Mapper,
        game_rom: Box<[u8]>,
        game_sram_len: usize,
        nec: Option<(NecBoardSpec, VerifiedNecFirmware)>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let (ipl, image) = ipl::resolve(request, mode).map_err(BootError::Ipl)?;
        let (main_rom, nec_dsp, nec_scalars, nec_bus) = if let Some((spec, verified_nec)) = nec {
            if !xband_compatible_nec(spec.chip, spec.bus_map, spec.mapper) {
                return Err(BootError::Xband(XbandFirmwareError::UnsupportedGameBoard));
            }
            let stripped: Box<[u8]> = if let Some(main_len) = verified_nec.stripped_main_rom_len {
                let Some(head) = game_rom.get(..main_len) else {
                    return Err(BootError::Xband(XbandFirmwareError::GameExtent));
                };
                head.to_vec().into_boxed_slice()
            } else {
                game_rom
            };
            if !spec.valid_geometry(stripped.len()) {
                return Err(BootError::Xband(XbandFirmwareError::GameExtent));
            }
            (
                stripped,
                Some(NecDsp::from_verified(spec, verified_nec)),
                Some(NecDspScalars::cold(spec.chip, spec.bus_map)),
                Some(spec.bus_map),
            )
        } else {
            if !xband_compatible_game_mapper(game_mapper) {
                return Err(BootError::Xband(XbandFirmwareError::UnsupportedGameBoard));
            }
            if !game_mapper.accepts(game_rom.len(), game_sram_len) {
                return Err(BootError::Xband(XbandFirmwareError::GameExtent));
            }
            (game_rom, None, None, None)
        };
        let media_digest = Sha256::digest(&main_rom).into();
        let cart = Cartridge::new_with_nec(game_mapper, main_rom, game_sram_len, nec_bus);
        let xband = XbandCartridge::from_verified(verified_xband, offline_modem);
        let mut wram = MemBlock::new(
            MemId {
                path: [0; 4],
                key: 1,
            },
            MemClass::Volatile,
            WRAM_LEN,
        );
        let mut state = Scalars {
            nec_dsp: nec_scalars,
            xband: Some(XbandScalars::cold()),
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
            state_config: (board, game_mapper),
            apu: Apu::new(image),
            ipl,
            state,
            wram,
            ppu_ram,
            cart,
            sa1_iram: None,
            nec_dsp,
            cx4: None,
            bsx: None,
            msu1: None,
            xband: Some(xband),
            media_digest,
            power,
            rtc_boot: None,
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

    /// Replace the host MSU-1 media source with another provider bound to the
    /// exact same immutable manifest (for example swapping a warm resident
    /// buffer and a cold cached provider at an identical cut; `cart.rs` §8).
    ///
    /// No guest state, cursor, or audio phase changes on rebind.
    ///
    /// # Errors
    /// Returns [`Msu1ManifestError::ManifestMismatch`] if MSU-1 is not attached
    /// or `source.manifest()` does not match the machine's bound manifest.
    pub fn snes_rebind_msu1(
        &mut self,
        source: Arc<dyn Msu1Source>,
    ) -> Result<(), Msu1ManifestError> {
        let Some(dev) = &mut self.machine.sys.msu1 else {
            return Err(Msu1ManifestError::ManifestMismatch);
        };
        dev.rebind(source)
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
        let m = &self.machine.sys;
        if m.cart.iram_is_battery() {
            m.sa1_iram.as_ref().map_or(&[], MemBlock::bytes)
        } else {
            m.cart.sram.bytes()
        }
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
        let ram = if m.cart.iram_is_battery() {
            m.sa1_iram.as_mut().ok_or(StateError::InvalidScalar)?
        } else {
            &mut m.cart.sram
        };
        if m.state.master != 0 || m.state.apu != 0 || bytes.len() != ram.len() {
            return Err(StateError::InvalidScalar);
        }
        if !bytes.is_empty() && !ram.write(0, bytes) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Seed durable writable BS-X Type 1 flash bytes at cold power-on without
    /// modifying the immutable imported pack source image (`bsx_st.rs` note 6).
    ///
    /// # Errors
    /// Refuses a non-power-on cut, a machine without a Type 1 flash pack, or a
    /// byte length other than 1 MiB.
    pub fn snes_bsx_import_flash(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        let m = &mut self.machine.sys;
        if m.state.master != 0 || m.state.apu != 0 || bytes.len() != BSX_FLASH_BYTES {
            return Err(StateError::InvalidScalar);
        }
        let flash = m
            .bsx
            .as_mut()
            .and_then(|bsx| bsx.flash.as_mut())
            .ok_or(StateError::InvalidScalar)?;
        if !flash.write(0, bytes) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Seed durable 64 KiB XBAND SRAM at cold power-on without affecting the
    /// fitted pass-through game's separate battery SRAM (`xband.rs` note 10).
    ///
    /// # Errors
    /// Refuses a non-power-on cut, a machine without XBAND attached, or a byte
    /// length other than 64 KiB.
    pub fn snes_xband_import_sram(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        let m = &mut self.machine.sys;
        if m.state.master != 0 || m.state.apu != 0 || bytes.len() != XBAND_SRAM_BYTES {
            return Err(StateError::InvalidScalar);
        }
        let xband = m.xband.as_mut().ok_or(StateError::InvalidScalar)?;
        xband
            .sram
            .import(bytes)
            .map_err(|_| StateError::InvalidScalar)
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

fn seed_word(next: &mut u64) -> [u8; 8] {
    *next = next.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mixed = (*next ^ (*next >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (mixed ^ (mixed >> 31)).to_le_bytes()
}

fn fill_seeded(ram: &mut MemBlock, seed: &mut u64) {
    for offset in (0..ram.len()).step_by(8) {
        let bytes = seed_word(seed);
        let written = ram.write(offset, &bytes[..(ram.len() - offset).min(bytes.len())]);
        debug_assert!(written);
    }
}

fn seed_power(mut seed: u64, wram: &mut MemBlock, state: &mut Scalars) {
    fill_seeded(wram, &mut seed);
    let mut word = || seed_word(&mut seed);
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

    #[allow(clippy::too_many_lines)] // Hashes every SNES board, coprocessor, and composition identity field.
    fn fingerprint(&self) -> [u8; 16] {
        let (kind, ipl_hash) = self.ipl.wire();
        let mut hasher = Sha256::new()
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
            .chain_update(ipl_hash);
        if let Some(nec) = &self.nec_dsp {
            let id = nec.identity();
            hasher = hasher
                .chain_update(b"NEC-DSP")
                .chain_update([id.chip.identity(), id.bus_map.identity()])
                .chain_update(id.pcb.unwrap_or("").as_bytes())
                .chain_update(id.program_sha256)
                .chain_update(id.data_sha256);
        }
        if let Some(cx4) = &self.cx4 {
            let id = cx4.identity();
            hasher = hasher
                .chain_update(b"CX4")
                .chain_update([u8::from(id.two_rom)])
                .chain_update(id.pcb.unwrap_or("").as_bytes())
                .chain_update(id.data_sha256);
        }
        if let Some(bsx) = &self.bsx {
            let id = bsx.identity;
            let (direct_present, direct_map, direct_target, direct_vec) =
                id.direct_entry.map_or((0, 0, 0, [0, 0]), |entry| {
                    (
                        1,
                        entry.map_mode.identity(),
                        entry.execution_target.identity(),
                        entry.reset_vector.to_le_bytes(),
                    )
                });
            hasher = hasher
                .chain_update(b"BS-X")
                .chain_update(id.base_role_id.as_bytes())
                .chain_update([
                    u8::from(id.base_stock),
                    id.pack_kind.identity(),
                    u8::from(id.receiver),
                    direct_present,
                    direct_map,
                    direct_target,
                    direct_vec[0],
                    direct_vec[1],
                ])
                .chain_update(id.base_sha256)
                .chain_update(id.pack_source_sha256)
                .chain_update(
                    u64::try_from(id.pack_source_len)
                        .unwrap_or_default()
                        .to_le_bytes(),
                )
                .chain_update(id.clock_seed.utc_seconds.to_le_bytes());
        }
        if let Some(policy) = self.rtc_boot {
            hasher.update(b"RTC");
            match policy {
                RtcBootPolicy::FactoryCold => hasher.update([0]),
                RtcBootPolicy::FixedEpoch => hasher.update([1]),
                RtcBootPolicy::ExplicitSeed {
                    record,
                    offline_elapsed_secs,
                } => {
                    hasher.update([2, record.version, record.chip as u8]);
                    hasher.update(record.nibbles);
                    hasher.update(record.subsecond_ticks.to_le_bytes());
                    hasher.update(offline_elapsed_secs.to_le_bytes());
                }
            }
        }
        if let Some(msu1) = &self.msu1 {
            let manifest = msu1.manifest();
            hasher = hasher
                .chain_update(b"MSU-1")
                .chain_update([top_cart::snes::MSU1_REVISION])
                .chain_update(manifest.digest())
                .chain_update(manifest.data().len.to_le_bytes());
        }
        if let Some(xband) = &self.xband {
            let id = xband.identity;
            hasher = hasher
                .chain_update(b"XBAND")
                .chain_update(id.role_id.as_bytes())
                .chain_update([
                    id.profile.identity(),
                    u8::from(id.stock),
                    u8::from(id.offline_modem),
                ])
                .chain_update(id.rom_sha256)
                .chain_update(u64::try_from(id.rom_len).unwrap_or_default().to_le_bytes());
        }
        let digest = hasher.finalize();
        let mut identity = [0; 16];
        identity.copy_from_slice(&digest[..16]);
        identity
    }
}

struct FileConfig {
    wiring: [u8; 2],
    power: PowerOn,
    media: [Medium; 7],
    media_len: usize,
    ipl_kind: [u8; 1],
    nec_wire: Option<[u8; 2]>,
    cx4_wire: Option<[u8; 1]>,
    bsx_wire: Option<[u8; 20]>,
    msu1_wire: Option<[u8; 1]>,
    xband_wire: Option<[u8; 7]>,
}

impl FileConfig {
    #[allow(clippy::too_many_lines)] // Builds the full File identity manifest across all optional SNES devices.
    fn new(machine: &Machine) -> Self {
        let (kind, hash) = machine.ipl.wire();
        const EMPTY: Medium = Medium {
            hash: [0; 32],
            len: 0,
        };
        let mut media = [
            Medium {
                hash: machine.media_digest,
                len: u64::try_from(machine.cart.rom.len()).unwrap_or_default(),
            },
            Medium { hash, len: 64 },
            EMPTY,
            EMPTY,
            EMPTY,
            EMPTY,
            EMPTY,
        ];
        let mut media_len = 2;
        let mut nec_wire = None;
        let mut cx4_wire = None;
        let mut bsx_wire = None;
        if let Some(nec) = &machine.nec_dsp {
            let id = nec.identity();
            nec_wire = Some([id.chip.identity(), id.bus_map.identity()]);
            media[media_len] = Medium {
                hash: id.program_sha256,
                len: u64::try_from(nec.prog_bytes().len()).unwrap_or_default(),
            };
            media[media_len + 1] = Medium {
                hash: id.data_sha256,
                len: u64::try_from(nec.data_bytes().len()).unwrap_or_default(),
            };
            media_len += 2;
        } else if let Some(cx4) = &machine.cx4 {
            let id = cx4.identity();
            cx4_wire = Some([u8::from(id.two_rom)]);
            media[media_len] = Medium {
                hash: id.data_sha256,
                len: u64::try_from(cx4.data_bytes().len()).unwrap_or_default(),
            };
            media_len += 1;
        } else if let Some(bsx) = &machine.bsx {
            let id = bsx.identity;
            let role_digest: [u8; 32] = Sha256::digest(id.base_role_id.as_bytes()).into();
            let (direct_present, direct_map, direct_target, direct_vec) =
                id.direct_entry.map_or((0, 0, 0, [0, 0]), |entry| {
                    (
                        1,
                        entry.map_mode.identity(),
                        entry.execution_target.identity(),
                        entry.reset_vector.to_le_bytes(),
                    )
                });
            let seed = id.clock_seed.utc_seconds.to_le_bytes();
            bsx_wire = Some([
                u8::from(id.base_stock),
                id.pack_kind.identity(),
                u8::from(id.receiver),
                direct_present,
                direct_map,
                direct_target,
                direct_vec[0],
                direct_vec[1],
                seed[0],
                seed[1],
                seed[2],
                seed[3],
                seed[4],
                seed[5],
                seed[6],
                seed[7],
                role_digest[0],
                role_digest[1],
                role_digest[2],
                role_digest[3],
            ]);
            media[media_len] = Medium {
                hash: id.pack_source_sha256,
                len: u64::try_from(id.pack_source_len).unwrap_or_default(),
            };
            media_len += 1;
        }
        let mut msu1_wire = None;
        if let Some(msu1) = &machine.msu1 {
            let manifest = msu1.manifest();
            msu1_wire = Some([top_cart::snes::MSU1_REVISION]);
            media[media_len] = Medium {
                hash: manifest.digest(),
                len: manifest.data().len,
            };
            media_len += 1;
        }
        let mut xband_wire = None;
        if let Some(xband) = &machine.xband {
            let id = xband.identity;
            let role_digest: [u8; 32] = Sha256::digest(id.role_id.as_bytes()).into();
            xband_wire = Some([
                id.profile.identity(),
                u8::from(id.stock),
                u8::from(id.offline_modem),
                role_digest[0],
                role_digest[1],
                role_digest[2],
                role_digest[3],
            ]);
            media[media_len] = Medium {
                hash: id.rom_sha256,
                len: u64::try_from(id.rom_len).unwrap_or_default(),
            };
            media_len += 1;
        }
        Self {
            wiring: machine.wiring(),
            power: machine.power,
            ipl_kind: [kind],
            media,
            media_len,
            nec_wire,
            cx4_wire,
            bsx_wire,
            msu1_wire,
            xband_wire,
        }
    }

    fn identity<'a>(&'a self, fields: &'a [IdentityField<'a>]) -> Identity<'a> {
        Identity {
            major: 1,
            release: EPOCH,
            power: self.power,
            fields,
            manifest: &self.media[..self.media_len],
        }
    }

    fn with_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        let timing = IdentityField {
            name: "SNES timing contract",
            bytes: &CONTRACT,
        };
        let wiring = IdentityField {
            name: "SNES board and mapper",
            bytes: &self.wiring,
        };
        let ipl = IdentityField {
            name: "SNES IPL kind",
            bytes: &self.ipl_kind,
        };
        let mut fields = [timing, wiring, ipl, timing, timing, timing, timing, timing];
        let mut len = 3;
        if let Some(nec_bytes) = self.nec_wire.as_ref() {
            fields[len] = IdentityField {
                name: "SNES NEC DSP wiring",
                bytes: nec_bytes,
            };
            len += 1;
        }
        if let Some(cx4_bytes) = self.cx4_wire.as_ref() {
            fields[len] = IdentityField {
                name: "SNES Cx4 wiring",
                bytes: cx4_bytes,
            };
            len += 1;
        }
        if let Some(bsx_bytes) = self.bsx_wire.as_ref() {
            fields[len] = IdentityField {
                name: "SNES BS-X composition",
                bytes: bsx_bytes,
            };
            len += 1;
        }
        if let Some(msu1_bytes) = self.msu1_wire.as_ref() {
            fields[len] = IdentityField {
                name: "SNES MSU-1 profile",
                bytes: msu1_bytes,
            };
            len += 1;
        }
        if let Some(xband_bytes) = self.xband_wire.as_ref() {
            fields[len] = IdentityField {
                name: "SNES XBAND composition",
                bytes: xband_bytes,
            };
            len += 1;
        }
        f(&self.identity(&fields[..len]))
    }
}
