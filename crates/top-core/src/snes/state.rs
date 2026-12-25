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
use top_time::{DomainId, Time, civil::ClockAct};
use top_w65c816::{Cpu, Registers};

use super::{
    Board, BootMode, IplError, IplIdentity, IplRequest, KEY, Machine, Scalars, Snes,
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
        sgb::{
            SgbBootError, SgbCartridge, SgbComposition, admit_bios as admit_sgb_bios,
            admit_stock_bios as admit_sgb_stock_bios,
        },
        st018::{St018, St018FirmwareError, St018Scalars},
        sufami_turbo::{
            SufamiBootError, SufamiBootIdentity, SufamiComposition, SufamiTurboCartridge,
            admit_bios, admit_stock_bios,
        },
    },
    debug::edit,
    dma::Phase,
    ipl,
    xband::{
        XbandCartridge, XbandScalars, admit_firmware as admit_xband_firmware,
        admit_stock_firmware as admit_xband_stock_firmware,
    },
};
use crate::{
    SubmitError, System,
    gb::{BootSource, sgb::SgbConfig},
};
use top_cart::snes::{
    BSX_FLASH_BYTES, BSX_TOWN_SRAM_BYTES, BsxBaseRomSpec, CANONICAL_CX4_DATA,
    CANONICAL_ST018_FIRMWARE, Cx4BoardSpec, Cx4FirmwareError, Cx4FirmwareInput, Cx4FirmwareSpec,
    Msu1ManifestError, Msu1Source, NecBoardSpec, NecFirmwareError, NecFirmwareInput,
    NecFirmwarePair, ST018_SRAM_BYTES, SgbBiosSpec, St018FirmwareInput, St018FirmwareRole,
    St018FirmwareSpec, SufamiBiosSpec, SufamiSlotId, VerifiedBsxBaseRom, VerifiedCx4Firmware,
    VerifiedNecFirmware, VerifiedSgbBios, VerifiedSt018Firmware, VerifiedSufamiBios,
    VerifiedXbandFirmware, XBAND_SRAM_BYTES, XbandFirmwareError, XbandFirmwareInput,
    XbandFirmwareSpec, msu1_compatible_mapper, msu1_compatible_nec, verify_st018_firmware,
    xband_compatible_game_mapper, xband_compatible_nec,
};

const EPOCH: u32 = 3; // 3: the post-DMA interrupt lock ends in `WAI`.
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
    St018Firmware(St018FirmwareError),
    Bsx(BsxBootError),
    SufamiTurbo(SufamiBootError),
    Msu1(Msu1ManifestError),
    Xband(XbandFirmwareError),
    Sgb(SgbBootError),
    State(StateError),
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = (Board, Mapper, Option<SgbConfig>);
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
        if let (Some(sgb), Some(sgb_scalars)) = (&mut self.sgb, &src.sgb) {
            sgb.device.load_scalars(&sgb_scalars.device);
        }
    }

    fn validate(s: &Scalars, config: &Self::Config) -> Result<(), StateError> {
        let (board, mapper, sgb_config) = *config;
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
            || s.st018.is_some() != matches!(mapper, Mapper::St018)
            || s.st018.as_ref().is_some_and(|st018| !st018.valid(s.master))
            || s.bsx.is_some() != matches!(mapper, Mapper::Bsx { .. })
            || s.bsx.as_ref().is_some_and(|bsx| !bsx.valid(mapper))
            || s.sufami_turbo.is_some() != matches!(mapper, Mapper::SufamiTurbo { .. })
            || s.sufami_turbo.as_ref().is_some_and(|st| !st.valid(mapper))
            || s.sgb.is_some() != matches!(mapper, Mapper::Sgb { .. })
            || sgb_config.is_some() != matches!(mapper, Mapper::Sgb { .. })
            || !s.cpu.valid_continuation(s.cycle.map(|cycle| cycle.pins))
            || s.nec_dsp
                .is_some_and(|nec| !nec.valid(board, s.master, None))
            || s.msu1.is_some_and(|msu1| !msu1.valid(s.master))
            || s.xband.as_ref().is_some_and(|xband| !xband.valid())
        {
            return Err(StateError::InvalidScalar);
        }
        if let (Some(sgb), Some(sgb_cfg)) = (&s.sgb, &sgb_config) {
            sgb.validate(board, sgb_cfg)?;
        }
        Ok(())
    }

    fn validate_cut(s: &Scalars, config: &Self::Config, cut: Time) -> Result<(), StateError> {
        Self::validate(s, config)?;
        let (board, _, sgb_config) = *config;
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
        if let (Some(sgb), Some(sgb_cfg)) = (&s.sgb, &sgb_config) {
            sgb.validate_cut(board, sgb_cfg, s.mixer, s.dsp.muted(), cut)?;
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
        if let Some(st018) = &self.st018 {
            f(&st018.ram);
        }
        if let Some(bsx) = &self.bsx {
            f(&bsx.psram);
            if let Some(flash) = &bsx.flash {
                f(flash);
            }
            if let Some(clock) = &bsx.clock {
                f(clock);
            }
        }
        if let Some(st) = &self.sufami_turbo {
            if let Some(sram) = st.slot_a.as_ref().and_then(|slot| slot.sram.as_ref()) {
                f(sram);
            }
            if let Some(sram) = st.slot_b.as_ref().and_then(|slot| slot.sram.as_ref()) {
                f(sram);
            }
        }
        if let Some(xband) = &self.xband {
            f(xband.sram.block());
        }
        if let Some(sgb) = &self.sgb {
            sgb.blocks(&mut f);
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
        if let Some(st018) = &mut self.st018 {
            f(&mut st018.ram);
        }
        if let Some(bsx) = &mut self.bsx {
            f(&mut bsx.psram);
            if let Some(flash) = &mut bsx.flash {
                f(flash);
            }
            if let Some(clock) = &mut bsx.clock {
                f(clock);
            }
        }
        if let Some(st) = &mut self.sufami_turbo {
            if let Some(sram) = st.slot_a.as_mut().and_then(|slot| slot.sram.as_mut()) {
                f(sram);
            }
            if let Some(sram) = st.slot_b.as_mut().and_then(|slot| slot.sram.as_mut()) {
                f(sram);
            }
        }
        if let Some(xband) = &mut self.xband {
            f(xband.sram.block_mut());
        }
        if let Some(sgb) = &mut self.sgb {
            sgb.blocks_mut(&mut f);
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
/// Power-on, fitted media, battery contents and reset of a SNES console.
pub trait SnesExt: Sized {
    /// Boot a named board with a normalized cartridge.
    ///
    /// # Errors
    /// Rejects invalid cartridge extents or state layout.
    #[allow(clippy::result_large_err)]
    fn snes_boot(
        board: Board,
        mapper: Mapper,
        rom: Box<[u8]>,
        sram_len: usize,
        power: PowerOnPolicy,
        instance: NonZeroU64,
    ) -> Result<Self, BootError>;

    /// Resolve the selected IPL and boot eligibility before constructing a board.
    ///
    /// # Errors
    /// Refuses missing or invalid stock firmware, an ineligible open IPL,
    /// invalid cartridge extents or state layout.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_ipl(
        board: Board,
        mapper: Mapper,
        rom: Box<[u8]>,
        sram_len: usize,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError>;

    /// Boot with an explicit cartridge RTC policy. The resolved calendar and
    /// any deferred offline tick are initialized once, during construction.
    ///
    /// # Errors
    /// Rejects invalid cartridge extents, IPL, RTC seed or state layout.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_rtc(
        board: Board,
        mapper: Mapper,
        rom: Box<[u8]>,
        sram_len: usize,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
        rtc: RtcBootPolicy,
    ) -> Result<Self, BootError>;

    /// Boot a SNES board with an FXPAK revision 2 MSU-1 cartridge device attached
    /// alongside any compatible mapper (`LoROM`, `HiROM`, `ExHiROM`, SA-1, or Super FX).
    ///
    /// # Errors
    /// Refuses incompatible board combinations, invalid MSU-1 manifests,
    /// missing/invalid IPL, invalid cartridge extents, or state layout errors.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_msu1(
        board: Board,
        mapper: Mapper,
        rom: Box<[u8]>,
        sram_len: usize,
        msu1: Arc<dyn Msu1Source>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError>;

    /// The exact clock policy to reuse for deterministic replay, including any
    /// one-shot offline delta. Absent on boards without a clock.
    #[must_use]
    fn snes_rtc_boot_policy(&self) -> Option<RtcBootPolicy>;

    /// Snapshot the separate RTC battery payload and its flush generation.
    #[must_use]
    fn snes_rtc_persistence(&self) -> Option<(RtcPersistRecord, RtcDirtyState)>;

    /// Change each clock of the cartridge and of a Satellaview at the present
    /// cut (ADR-0069 A5). A Game Boy cartridge in a Super Game Boy is one.
    ///
    /// # Errors
    /// Refuses a machine inside an unfinished run, one without a clock, and a
    /// date for a clock that has none.
    fn snes_change_clock(&mut self, act: ClockAct) -> Result<(), SubmitError>;

    /// Confirm only the generation captured by a completed durable write.
    fn snes_confirm_rtc_flushed(&mut self, generation: u64);

    /// Boot a SNES board with an LLE-verified NEC DSP (`DSP-1/1A/1B/2/3/4` or
    /// `ST010/ST011`) using the canonical firmware inventory pair for `spec.chip`.
    ///
    /// # Errors
    /// Refuses missing, mismatched, or invalid NEC firmware, incompatible board
    /// geometry, invalid IPL, or state layout errors before constructing the machine.
    #[allow(clippy::too_many_arguments)] // Mirrors `snes_boot_with_ipl` plus NEC board and firmware inputs.
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_nec(
        board: Board,
        spec: NecBoardSpec,
        rom: Box<[u8]>,
        firmware: NecFirmwareInput<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError>;

    /// Boot a SNES board with a verified NEC DSP (`DSP-1/1A/1B/2/3/4`) and an
    /// attached FXPAK MSU-1 device (`cart.rs` §7, U-1584).
    ///
    /// # Errors
    /// Refuses unverified combinations (such as `ST010`/`ST011` + MSU-1),
    /// invalid NEC firmware, invalid MSU-1 manifests, or invalid IPL/extents.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_nec_and_msu1(
        board: Board,
        spec: NecBoardSpec,
        rom: Box<[u8]>,
        firmware: NecFirmwareInput<'_>,
        msu1: Arc<dyn Msu1Source>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError>;

    /// Boot a SNES board with a NEC DSP verified against an explicit firmware pair
    /// specification (used for synthetic test role digests without retail firmware).
    ///
    /// # Errors
    /// Refuses missing, mismatched, or invalid NEC firmware, incompatible board
    /// geometry, invalid IPL, or state layout errors before constructing the machine.
    #[allow(clippy::too_many_arguments)] // Mirrors `snes_boot_with_nec` with explicit expected pair.
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_nec_pair(
        board: Board,
        spec: NecBoardSpec,
        rom: Box<[u8]>,
        expected: &NecFirmwarePair,
        firmware: NecFirmwareInput<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError>;

    /// Boot a SNES board with an explicit NEC DSP firmware pair and an attached
    /// FXPAK MSU-1 device (for synthetic test fixtures without retail firmware).
    ///
    /// # Errors
    /// Refuses unverified NEC+MSU-1 combinations, invalid NEC firmware, invalid
    /// MSU-1 manifests, or invalid IPL/extents.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_nec_pair_and_msu1(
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
    ) -> Result<Self, BootError>;

    /// Boot a SNES board with an LLE-verified Capcom Cx4 (`HG51B169`) using the
    /// canonical `snes-cx4-data` firmware specification (D6).
    ///
    /// # Errors
    /// Refuses missing, ambiguous, wrong-sized, or digest-mismatched data ROMs,
    /// invalid cartridge extents, invalid IPL, or state layout errors.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_cx4(
        board: Board,
        spec: Cx4BoardSpec,
        rom: Box<[u8]>,
        firmware: Cx4FirmwareInput<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError>;

    /// Boot a SNES board with a Cx4 verified against an explicit data ROM
    /// specification (used for synthetic unit/integration fixtures without
    /// retail firmware).
    ///
    /// # Errors
    /// Refuses missing, ambiguous, wrong-sized, or digest-mismatched data ROMs,
    /// invalid cartridge extents, invalid IPL, or state layout errors.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_cx4_spec(
        board: Board,
        spec: Cx4BoardSpec,
        rom: Box<[u8]>,
        expected: &Cx4FirmwareSpec,
        firmware: Cx4FirmwareInput<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError>;

    /// Boot an ST018 cartridge using the two canonical firmware roles.
    ///
    /// # Errors
    /// Returns firmware, cartridge extent, IPL or state layout diagnostics.
    #[must_use = "boot returns the constructed system"]
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_st018(
        board: Board,
        rom: Box<[u8]>,
        firmware: St018FirmwareInput<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError>;

    /// Boot an ST018 with a declared firmware identity, including synthetic images.
    ///
    /// # Errors
    /// Returns firmware, cartridge extent, IPL or state layout diagnostics.
    #[allow(clippy::too_many_arguments)] // The firmware spec accompanies the normal board boot inputs.
    #[must_use = "boot returns the constructed system"]
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_st018_spec(
        board: Board,
        rom: Box<[u8]>,
        expected: &St018FirmwareSpec,
        firmware: St018FirmwareInput<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError>;

    /// Boot a Satellaview (BS-X) offline composition using the canonical verified
    /// stock Japan Rev 1 base cartridge ROM (`snes-bsx-jp-rev1`).
    ///
    /// # Errors
    /// Refuses missing, wrong-role, or mismatched BS-X base ROMs, boards without
    /// the 28-pin expansion port when the receiver is enabled, invalid pack or
    /// direct-boot declarations, invalid clock seeds, IPL errors, or state errors.
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_bsx(
        board: Board,
        composition: BsxComposition<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError>;

    /// Boot a Satellaview (BS-X) offline composition verified against an explicit
    /// base ROM specification (for synthetic fixtures or explicit non-stock images).
    ///
    /// # Errors
    /// See [`Self::snes_boot_with_bsx`].
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_bsx_spec(
        board: Board,
        expected_base: &BsxBaseRomSpec,
        stock_base: bool,
        composition: BsxComposition<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError>;

    /// Boot a Bandai Sufami Turbo (`PT-923`) composition using the canonical verified
    /// stock Japanese adapter BIOS (`snes-sufami-turbo-jp`).
    ///
    /// # Errors
    /// Refuses missing, wrong-role, or digest-mismatched BIOS images, invalid Slot A/B
    /// ROM or SRAM extents, duplicate durable save keys, IPL errors, or state errors.
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_sufami_turbo(
        board: Board,
        composition: SufamiComposition<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError>;

    /// Boot a Bandai Sufami Turbo (`PT-923`) composition verified against an explicit
    /// BIOS specification (for synthetic fixtures or explicit non-stock images).
    ///
    /// # Errors
    /// See [`Self::snes_boot_with_sufami_turbo`].
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_sufami_turbo_spec(
        board: Board,
        expected_bios: &SufamiBiosSpec,
        stock_bios: bool,
        composition: SufamiComposition<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError>;

    /// Boot a stock SNES XBAND cartridge (USA v1.0.1 or Japan) composed over a
    /// compatible plain pass-through game (`LoROM`, `HiROM`, or `ExHiROM`).
    ///
    /// # Errors
    /// Refuses missing/unrecognized XBAND firmware, incompatible game boards or
    /// extents, invalid IPL, or state layout errors.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_xband(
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
    ) -> Result<Self, BootError>;

    /// Boot an SNES XBAND cartridge verified against an explicit firmware
    /// specification (for synthetic fixtures or custom builds) over a plain
    /// pass-through game (`LoROM`, `HiROM`, or `ExHiROM`).
    ///
    /// # Errors
    /// See [`Self::snes_boot_with_xband`].
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_xband_spec(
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
    ) -> Result<Self, BootError>;

    /// Boot a stock SNES XBAND cartridge over a verified LLE NEC DSP game
    /// (for example Super Mario Kart on `HiROM` + DSP-1/DSP-1B; `xband.rs` note 4).
    ///
    /// # Errors
    /// Refuses missing/invalid XBAND or NEC DSP firmware, unsupported board
    /// combinations, invalid extents, or IPL/state errors.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_xband_and_nec(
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
    ) -> Result<Self, BootError>;

    /// Boot an SNES XBAND cartridge verified against explicit XBAND and NEC DSP
    /// firmware specifications (used by synthetic coprocessor pass-through
    /// fixtures without retail ROM or firmware bytes).
    ///
    /// # Errors
    /// See [`Self::snes_boot_with_xband_and_nec`].
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_xband_spec_and_nec_pair(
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
    ) -> Result<Self, BootError>;

    /// Boot a stock Super Game Boy (v1.0/v1.1/v1.2) or Super Game Boy 2 (v1.0)
    /// composition using verified inventory SNES BIOS and official GB boot ROM
    /// (`gb-sgb` or `gb-sgb2`; `sgb.rs` note 8).
    ///
    /// # Errors
    /// Refuses missing, unknown-role, wrong-length, or digest-mismatched SNES BIOS,
    /// fixture-only GB test stubs, wrong-role GB boot ROMs, invalid GB cartridges,
    /// IPL errors, or state layout errors before either side powers on.
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_sgb(
        board: Board,
        composition: SgbComposition<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError>;

    /// Boot a Super Game Boy / Super Game Boy 2 composition verified against an
    /// explicit SNES BIOS manifest specification (for synthetic fixtures using
    /// project-authored test BIOSes and `BootSource::TestStub`).
    ///
    /// # Errors
    /// See [`Self::snes_boot_with_sgb`].
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::result_large_err)]
    fn snes_boot_with_sgb_spec(
        board: Board,
        expected_bios: &SgbBiosSpec,
        stock_bios: bool,
        composition: SgbComposition<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError>;

    /// Replace the host MSU-1 media source with another provider bound to the
    /// exact same immutable manifest (for example swapping a warm resident
    /// buffer and a cold cached provider at an identical cut; `cart.rs` §8).
    ///
    /// No guest state, cursor, or audio phase changes on rebind.
    ///
    /// # Errors
    /// Returns [`Msu1ManifestError::ManifestMismatch`] if MSU-1 is not attached
    /// or `source.manifest()` does not match the machine's bound manifest.
    fn snes_rebind_msu1(&mut self, source: Arc<dyn Msu1Source>) -> Result<(), Msu1ManifestError>;

    #[must_use]
    fn snes_ipl_identity(&self) -> IplIdentity;

    #[must_use]
    fn snes_board(&self) -> Board;

    #[must_use]
    fn snes_mapper(&self) -> Mapper;

    #[must_use]
    fn snes_media_digest(&self) -> [u8; 32];

    #[must_use]
    fn snes_rom_len(&self) -> usize;

    #[must_use]
    fn snes_sram(&self) -> &[u8];

    #[must_use]
    fn snes_power_on(&self) -> PowerOn;

    #[must_use]
    fn snes_audio_index(&self) -> u64;

    /// Seed durable battery SRAM before the first guest edge at cold power-on.
    ///
    /// # Errors
    /// Refuses a non-power-on cut or a mismatched byte length.
    fn snes_import_initial_sram(&mut self, bytes: &[u8]) -> Result<(), StateError>;

    /// Seed durable writable BS-X Type 1 flash bytes at cold power-on without
    /// modifying the immutable imported pack source image (`bsx_st.rs` note 6).
    ///
    /// # Errors
    /// Refuses a non-power-on cut, a machine without a Type 1 flash pack, or a
    /// byte length other than 1 MiB.
    fn snes_bsx_import_flash(&mut self, bytes: &[u8]) -> Result<(), StateError>;

    /// Seed durable SRAM for Sufami Turbo Slot A or Slot B at cold power-on
    /// (`bsx_st.rs` note 11).
    ///
    /// # Errors
    /// Refuses a non-power-on cut, a machine without Sufami Turbo, an empty or
    /// battery-less target slot, or a mismatched byte length.
    fn snes_sufami_import_sram(
        &mut self,
        slot: SufamiSlotId,
        bytes: &[u8],
    ) -> Result<(), StateError>;

    /// Seed durable 64 KiB XBAND SRAM at cold power-on without affecting the
    /// fitted pass-through game's separate battery SRAM (`xband.rs` note 10).
    ///
    /// # Errors
    /// Refuses a non-power-on cut, a machine without XBAND attached, or a byte
    /// length other than 64 KiB.
    fn snes_xband_import_sram(&mut self, bytes: &[u8]) -> Result<(), StateError>;

    /// Queue a warm reset at a master edge. There is one pending reset slot.
    #[must_use]
    fn snes_reset_at(&mut self, at: Time) -> bool;
}

/// State identity, positional images and portable state files.
pub trait SnesStateExt: Sized {
    #[must_use]
    fn snes_state_identity(&self) -> ([u8; 16], u32, u64);

    #[must_use]
    fn snes_positional_len(&self) -> usize;

    /// # Errors
    /// Refuses a short output or provisional state.
    fn save_snes_positional(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError>;

    /// # Errors
    /// Refuses an incompatible or invalid continuation.
    fn load_snes_positional(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError>;

    /// # Errors
    /// Refuses a short output, provisional state or schema mismatch.
    fn save_snes_file(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, Error>;

    /// Save a portable File image with opaque session chunks (`META`/`THMB`).
    ///
    /// # Errors
    /// Refuses a short output, provisional state, invalid chunk keys or schema mismatch.
    fn save_snes_file_with_session(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
        session: &[file::SessionChunk<'_>],
    ) -> Result<usize, Error>;

    /// # Errors
    /// Refuses an incompatible or invalid image before modifying machine state.
    fn load_snes_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, Error>;

    /// # Errors
    /// Refuses invalid state or a schema mismatch.
    fn snes_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), Error>;
}

/// Constructor for new code. [`SnesExt::snes_boot_with_ipl`] forwards here.
impl Snes {
    /// Power on a console with a normalized cartridge and factory-cold clocks.
    ///
    /// # Errors
    /// Refuses missing or invalid stock firmware, an ineligible open IPL,
    /// invalid cartridge extents or state layout.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::result_large_err)]
    pub fn power_on(
        board: Board,
        mapper: Mapper,
        rom: Box<[u8]>,
        sram_len: usize,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<System<Self>, BootError> {
        boot_inner(
            board,
            mapper,
            rom,
            sram_len,
            power,
            instance,
            request,
            mode,
            RtcBootPolicy::FactoryCold,
            None,
            None,
        )
    }
}

impl SnesExt for System<Snes> {
    fn snes_boot(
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

    fn snes_boot_with_ipl(
        board: Board,
        mapper: Mapper,
        rom: Box<[u8]>,
        sram_len: usize,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        Snes::power_on(board, mapper, rom, sram_len, power, instance, request, mode)
    }

    fn snes_boot_with_rtc(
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
        boot_inner(
            board, mapper, rom, sram_len, power, instance, request, mode, rtc, None, None,
        )
    }

    fn snes_boot_with_msu1(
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
        boot_inner(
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
            None,
        )
    }

    fn snes_rtc_boot_policy(&self) -> Option<RtcBootPolicy> {
        self.machine().rtc_boot
    }

    fn snes_rtc_persistence(&self) -> Option<(RtcPersistRecord, RtcDirtyState)> {
        self.machine().state.misc.as_ref()?.persistence()
    }

    fn snes_change_clock(&mut self, act: ClockAct) -> Result<(), SubmitError> {
        self.access(&KEY).admit_with(
            |_| SubmitError::Invalid,
            |m| {
                let chip = m.state.misc.as_mut();
                let mut changed = chip.is_some_and(|chip| chip.change_clock(act));
                if let Some(sgb) = &mut m.sgb
                    && sgb.device.change_clock(act)
                {
                    changed = true;
                    if let Some(scalars) = &mut m.state.sgb {
                        scalars.device = sgb.device.scalars();
                    }
                }
                if let Some(bsx) = &mut m.bsx {
                    changed |= bsx.change_clock(act, m.state.master, m.board.pal());
                }
                changed.then_some(()).ok_or(SubmitError::Invalid)
            },
        )
    }

    fn snes_confirm_rtc_flushed(&mut self, generation: u64) {
        // Not an input level: the host confirms a save. `drive` keeps the debugger history.
        self.access(&KEY).drive(|m| {
            if let Some(chip) = &mut m.state.misc {
                chip.confirm(generation);
            }
        });
    }

    fn snes_boot_with_nec(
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
        boot_with_verified_nec(
            board, spec, rom, verified, None, power, instance, request, mode,
        )
    }

    fn snes_boot_with_nec_and_msu1(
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
        boot_with_verified_nec(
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

    fn snes_boot_with_nec_pair(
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
        boot_with_verified_nec(
            board, spec, rom, verified, None, power, instance, request, mode,
        )
    }

    fn snes_boot_with_nec_pair_and_msu1(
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
        boot_with_verified_nec(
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

    fn snes_boot_with_cx4(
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
        boot_with_verified_cx4(board, spec, rom, verified, power, instance, request, mode)
    }

    fn snes_boot_with_cx4_spec(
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
        boot_with_verified_cx4(board, spec, rom, verified, power, instance, request, mode)
    }

    fn snes_boot_with_st018(
        board: Board,
        rom: Box<[u8]>,
        firmware: St018FirmwareInput<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        Self::snes_boot_with_st018_spec(
            board,
            rom,
            &CANONICAL_ST018_FIRMWARE,
            firmware,
            power,
            instance,
            request,
            mode,
        )
    }

    fn snes_boot_with_st018_spec(
        board: Board,
        rom: Box<[u8]>,
        expected: &St018FirmwareSpec,
        firmware: St018FirmwareInput<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let verified =
            verify_st018_firmware(expected, firmware).map_err(BootError::St018Firmware)?;
        boot_inner(
            board,
            Mapper::St018,
            rom,
            ST018_SRAM_BYTES,
            power,
            instance,
            request,
            mode,
            RtcBootPolicy::FactoryCold,
            None,
            Some(verified),
        )
    }

    fn snes_boot_with_bsx(
        board: Board,
        composition: BsxComposition<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let verified = admit_stock_base_rom(composition.base_rom)
            .map_err(|err| BootError::Bsx(BsxBootError::BaseRom(err)))?;
        boot_with_verified_bsx(board, verified, composition, power, instance, request, mode)
    }

    fn snes_boot_with_bsx_spec(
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
        boot_with_verified_bsx(board, verified, composition, power, instance, request, mode)
    }

    fn snes_boot_with_sufami_turbo(
        board: Board,
        composition: SufamiComposition<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let verified = admit_stock_bios(composition.bios)
            .map_err(|err| BootError::SufamiTurbo(SufamiBootError::Bios(err)))?;
        boot_with_verified_sufami_turbo(
            board,
            verified,
            composition,
            power,
            instance,
            request,
            mode,
        )
    }

    fn snes_boot_with_sufami_turbo_spec(
        board: Board,
        expected_bios: &SufamiBiosSpec,
        stock_bios: bool,
        composition: SufamiComposition<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let verified = admit_bios(expected_bios, stock_bios, composition.bios)
            .map_err(|err| BootError::SufamiTurbo(SufamiBootError::Bios(err)))?;
        boot_with_verified_sufami_turbo(
            board,
            verified,
            composition,
            power,
            instance,
            request,
            mode,
        )
    }

    fn snes_boot_with_xband(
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
        boot_with_verified_xband(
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

    fn snes_boot_with_xband_spec(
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
        boot_with_verified_xband(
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

    fn snes_boot_with_xband_and_nec(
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
        boot_with_verified_xband(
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

    fn snes_boot_with_xband_spec_and_nec_pair(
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
        boot_with_verified_xband(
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

    fn snes_boot_with_sgb(
        board: Board,
        composition: SgbComposition<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let verified = admit_sgb_stock_bios(composition.bios)
            .map_err(|err| BootError::Sgb(SgbBootError::Bios(err)))?;
        if matches!(composition.gb_boot, BootSource::TestStub(_)) {
            return Err(BootError::Sgb(SgbBootError::TestStubDisallowed));
        }
        boot_with_verified_sgb(board, verified, composition, power, instance, request, mode)
    }

    fn snes_boot_with_sgb_spec(
        board: Board,
        expected_bios: &SgbBiosSpec,
        stock_bios: bool,
        composition: SgbComposition<'_>,
        power: PowerOnPolicy,
        instance: NonZeroU64,
        request: IplRequest<'_>,
        mode: BootMode,
    ) -> Result<Self, BootError> {
        let verified = admit_sgb_bios(expected_bios, stock_bios, composition.bios)
            .map_err(|err| BootError::Sgb(SgbBootError::Bios(err)))?;
        boot_with_verified_sgb(board, verified, composition, power, instance, request, mode)
    }

    fn snes_rebind_msu1(&mut self, source: Arc<dyn Msu1Source>) -> Result<(), Msu1ManifestError> {
        self.access(&KEY).with_auxiliary(|m| {
            let Some(dev) = &mut m.msu1 else {
                return Err(Msu1ManifestError::ManifestMismatch);
            };
            dev.rebind(source)
        })
    }

    fn snes_ipl_identity(&self) -> IplIdentity {
        self.machine().ipl
    }

    fn snes_board(&self) -> Board {
        self.machine().board
    }

    fn snes_mapper(&self) -> Mapper {
        self.machine().cart.mapper
    }

    fn snes_media_digest(&self) -> [u8; 32] {
        self.machine().media_digest
    }

    fn snes_rom_len(&self) -> usize {
        self.machine().cart.rom.len()
    }

    fn snes_sram(&self) -> &[u8] {
        let m = &self.machine();
        if m.cart.iram_is_battery() {
            m.sa1_iram.as_ref().map_or(&[], MemBlock::bytes)
        } else {
            m.cart.sram.bytes()
        }
    }

    fn snes_power_on(&self) -> PowerOn {
        self.machine().power
    }

    fn snes_audio_index(&self) -> u64 {
        self.machine().state.mixer.index()
    }

    fn snes_import_initial_sram(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        // Not an input level: a battery import at power-on. `drive` keeps the debugger
        // history; `patch_page` would also advance the snapshot counter for each page.
        self.access(&KEY).drive(|m| {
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
        })
    }

    fn snes_bsx_import_flash(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        // Not an input level: a battery import at power-on. `drive` keeps the debugger
        // history; `patch_page` would also advance the snapshot counter for each page.
        self.access(&KEY).drive(|m| {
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
        })
    }

    fn snes_sufami_import_sram(
        &mut self,
        slot: SufamiSlotId,
        bytes: &[u8],
    ) -> Result<(), StateError> {
        // Not an input level: a battery import at power-on. `drive` keeps the debugger
        // history; `patch_page` would also advance the snapshot counter for each page.
        self.access(&KEY).drive(|m| {
            if m.state.master != 0 || m.state.apu != 0 {
                return Err(StateError::InvalidScalar);
            }
            let sram = m
                .sufami_turbo
                .as_mut()
                .and_then(|st| st.slot_sram_block_mut(slot))
                .ok_or(StateError::InvalidScalar)?;
            if bytes.len() != sram.len() || !sram.write(0, bytes) {
                return Err(StateError::InvalidScalar);
            }
            Ok(())
        })
    }

    fn snes_xband_import_sram(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        // Not an input level: a battery import at power-on. `drive` keeps the debugger
        // history; `patch_page` would also advance the snapshot counter for each page.
        self.access(&KEY).drive(|m| {
            if m.state.master != 0 || m.state.apu != 0 || bytes.len() != XBAND_SRAM_BYTES {
                return Err(StateError::InvalidScalar);
            }
            let xband = m.xband.as_mut().ok_or(StateError::InvalidScalar)?;
            xband
                .sram
                .import(bytes)
                .map_err(|_| StateError::InvalidScalar)
        })
    }

    fn snes_reset_at(&mut self, at: Time) -> bool {
        edit(self, |m| {
            if at.domain != DomainId::SnesMaster
                || !m.board.clocks().is_live(at)
                || at.edge < m.state.master
                || m.state.reset.is_some()
            {
                return false;
            }
            m.state.reset = Some(at.edge);
            true
        })
    }
}

impl SnesStateExt for System<Snes> {
    fn snes_state_identity(&self) -> ([u8; 16], u32, u64) {
        (
            self.state().configuration_fingerprint(),
            self.state().behaviour_epoch(),
            self.state().schema_digest(),
        )
    }

    fn snes_positional_len(&self) -> usize {
        top_state::size_bound(self.state())
    }

    fn save_snes_positional(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::encode(self.state(), Form::Positional, out, scratch)
    }

    fn load_snes_positional(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        self.access(&KEY).replace_state(|synced| {
            top_state::decode_checked(
                synced,
                Form::Positional,
                input,
                scratch,
                Machine::validate_cut,
            )
        })
    }

    fn save_snes_file(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, Error> {
        let config = FileConfig::new(self.machine());
        config.with_identity(|identity| file::encode(self.state(), identity, out, scratch))
    }

    fn save_snes_file_with_session(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
        session: &[file::SessionChunk<'_>],
    ) -> Result<usize, Error> {
        let config = FileConfig::new(self.machine());
        config.with_identity(|identity| {
            file::encode_with_session(self.state(), identity, out, scratch, session)
        })
    }

    fn load_snes_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, Error> {
        let config = FileConfig::new(self.machine());
        self.access(&KEY).replace_state(|synced| {
            config.with_identity(|identity| {
                file::decode(
                    synced,
                    identity,
                    input,
                    scratch,
                    directory,
                    file::MediaPolicy::Require,
                )
            })
        })
    }

    fn snes_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), Error> {
        let config = FileConfig::new(self.machine());
        config.with_identity(|identity| file::buffer_requirements(self.state(), identity, scratch))
    }
}

// Power-on fills, cartridge extents, optional RTC/MSU-1 device and identity are assembled together.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
#[allow(clippy::result_large_err)]
fn boot_inner(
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
    st018: Option<VerifiedSt018Firmware>,
) -> Result<System<Snes>, BootError> {
    let (ipl, image) = ipl::resolve(request, mode).map_err(BootError::Ipl)?;
    if matches!(mapper, Mapper::Cx4 { .. }) {
        return Err(BootError::Cx4Firmware(Cx4FirmwareError::MissingRole {
            role_id: CANONICAL_CX4_DATA.role_id,
            expected_bytes: CANONICAL_CX4_DATA.bytes,
        }));
    }
    if matches!(mapper, Mapper::St018) && st018.is_none() {
        return Err(BootError::St018Firmware(St018FirmwareError::MissingRole(
            St018FirmwareRole::Program,
        )));
    }
    if matches!(mapper, Mapper::Bsx { .. }) {
        return Err(BootError::Bsx(BsxBootError::CompositionRequired));
    }
    if matches!(mapper, Mapper::SufamiTurbo { .. }) {
        return Err(BootError::SufamiTurbo(SufamiBootError::CompositionRequired));
    }
    if matches!(mapper, Mapper::Sgb { .. }) {
        return Err(BootError::Sgb(SgbBootError::CompositionRequired));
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
    let mut st018 = st018.map(St018::new);
    let mut state = Scalars {
        st018: st018.as_ref().map(|_| St018Scalars::cold(0)),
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
            if let Some(st018) = &mut st018 {
                fill_seeded(&mut st018.ram, &mut (seed ^ 0x5354_3031_3800_0000));
            }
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
        state_config: (board, mapper, None),
        apu: Apu::new(image),
        ipl,
        state,
        wram,
        ppu_ram,
        cart,
        sa1_iram,
        nec_dsp: None,
        cx4: None,
        st018,
        bsx: None,
        sufami_turbo: None,
        msu1: msu1_dev,
        xband: None,
        sgb: None,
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
    Ok(System::from_synced(synced))
}

// Power-on fills, verified NEC firmware, optional MSU-1 device and identity are assembled together.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
#[allow(clippy::result_large_err)]
fn boot_with_verified_nec(
    board: Board,
    spec: NecBoardSpec,
    rom: Box<[u8]>,
    verified: top_cart::snes::VerifiedNecFirmware,
    msu1: Option<Arc<dyn Msu1Source>>,
    power: PowerOnPolicy,
    instance: NonZeroU64,
    request: IplRequest<'_>,
    mode: BootMode,
) -> Result<System<Snes>, BootError> {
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
    let cart = Cartridge::new_with_nec(spec.mapper, main_rom, spec.sram_bytes, Some(spec.bus_map));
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
        state_config: (board, spec.mapper, None),
        apu: Apu::new(image),
        ipl,
        state,
        wram,
        ppu_ram,
        cart,
        sa1_iram: None,
        nec_dsp: Some(nec_dsp),
        cx4: None,
        st018: None,
        bsx: None,
        sufami_turbo: None,
        msu1: msu1_dev,
        xband: None,
        sgb: None,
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
    Ok(System::from_synced(synced))
}

#[allow(clippy::too_many_arguments)]
#[allow(clippy::result_large_err)]
fn boot_with_verified_cx4(
    board: Board,
    spec: Cx4BoardSpec,
    rom: Box<[u8]>,
    verified: VerifiedCx4Firmware,
    power: PowerOnPolicy,
    instance: NonZeroU64,
    request: IplRequest<'_>,
    mode: BootMode,
) -> Result<System<Snes>, BootError> {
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
        state_config: (board, mapper, None),
        apu: Apu::new(image),
        ipl,
        state,
        wram,
        ppu_ram,
        cart,
        sa1_iram: None,
        nec_dsp: None,
        cx4: Some(cx4),
        st018: None,
        bsx: None,
        sufami_turbo: None,
        msu1: None,
        xband: None,
        sgb: None,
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
    Ok(System::from_synced(synced))
}

// Power-on fills, BS-X composition media, and resulting identity are assembled together.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
#[allow(clippy::result_large_err)]
fn boot_with_verified_bsx(
    board: Board,
    base_rom: VerifiedBsxBaseRom,
    composition: BsxComposition<'_>,
    power: PowerOnPolicy,
    instance: NonZeroU64,
    request: IplRequest<'_>,
    mode: BootMode,
) -> Result<System<Snes>, BootError> {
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
        state_config: (board, mapper, None),
        apu: Apu::new(image),
        ipl,
        state,
        wram,
        ppu_ram,
        cart,
        sa1_iram: None,
        nec_dsp: None,
        cx4: None,
        st018: None,
        bsx: Some(bsx),
        sufami_turbo: None,
        msu1: None,
        xband: None,
        sgb: None,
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
    Ok(System::from_synced(synced))
}

#[allow(clippy::too_many_arguments)]
#[allow(clippy::result_large_err)]
fn boot_with_verified_sufami_turbo(
    board: Board,
    bios: VerifiedSufamiBios,
    composition: SufamiComposition<'_>,
    power: PowerOnPolicy,
    instance: NonZeroU64,
    request: IplRequest<'_>,
    mode: BootMode,
) -> Result<System<Snes>, BootError> {
    let (ipl, image) = ipl::resolve(request, mode).map_err(BootError::Ipl)?;
    let (st, st_scalars, mapper) =
        SufamiTurboCartridge::build(&bios, composition).map_err(BootError::SufamiTurbo)?;
    if !mapper.accepts(bios.bytes.len(), 0) {
        return Err(BootError::CartridgeExtent);
    }
    let media_digest = bios.sha256;
    let cart = Cartridge::new(mapper, bios.bytes, 0);
    let mut wram = MemBlock::new(
        MemId {
            path: [0; 4],
            key: 1,
        },
        MemClass::Volatile,
        WRAM_LEN,
    );
    let mut state = Scalars {
        sufami_turbo: Some(st_scalars),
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
        state_config: (board, mapper, None),
        apu: Apu::new(image),
        ipl,
        state,
        wram,
        ppu_ram,
        cart,
        sa1_iram: None,
        nec_dsp: None,
        cx4: None,
        st018: None,
        bsx: None,
        sufami_turbo: Some(st),
        msu1: None,
        xband: None,
        sgb: None,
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
    Ok(System::from_synced(synced))
}

// Power-on fills, dual-cart XBAND + game/NEC assembly, and identity are built together.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
#[allow(clippy::result_large_err)]
fn boot_with_verified_xband(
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
) -> Result<System<Snes>, BootError> {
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
        state_config: (board, game_mapper, None),
        apu: Apu::new(image),
        ipl,
        state,
        wram,
        ppu_ram,
        cart,
        sa1_iram: None,
        nec_dsp,
        cx4: None,
        st018: None,
        bsx: None,
        sufami_turbo: None,
        msu1: None,
        xband: Some(xband),
        sgb: None,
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
    Ok(System::from_synced(synced))
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
#[allow(clippy::result_large_err)]
fn boot_with_verified_sgb(
    board: Board,
    bios: VerifiedSgbBios,
    composition: SgbComposition<'_>,
    power: PowerOnPolicy,
    instance: NonZeroU64,
    request: IplRequest<'_>,
    mode: BootMode,
) -> Result<System<Snes>, BootError> {
    let (ipl, image) = ipl::resolve(request, mode).map_err(BootError::Ipl)?;
    let gb_seed = match power {
        PowerOnPolicy::Zeroed => 0,
        PowerOnPolicy::Seeded(seed) => seed,
    };
    let (sgb, sgb_scalars, mapper, sgb_config) =
        SgbCartridge::build(board, &bios, gb_seed, composition).map_err(BootError::Sgb)?;
    if !mapper.accepts(bios.bytes.len(), 0) {
        return Err(BootError::CartridgeExtent);
    }
    let media_digest = bios.sha256;
    let cart = Cartridge::new(mapper, bios.bytes, 0);
    let mut wram = MemBlock::new(
        MemId {
            path: [0; 4],
            key: 1,
        },
        MemClass::Volatile,
        WRAM_LEN,
    );
    let mut state = Scalars {
        sgb: Some(sgb_scalars),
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
        state_config: (board, mapper, Some(sgb_config)),
        apu: Apu::new(image),
        ipl,
        state,
        wram,
        ppu_ram,
        cart,
        sa1_iram: None,
        nec_dsp: None,
        cx4: None,
        st018: None,
        bsx: None,
        sufami_turbo: None,
        msu1: None,
        xband: None,
        sgb: Some(sgb),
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
    Ok(System::from_synced(synced))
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

#[allow(clippy::many_single_char_names)]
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
        let mut state = self.state;
        if let (Some(sgb), Some(sgb_scalars)) = (&self.sgb, &mut state.sgb) {
            sgb_scalars.device = sgb.device.scalars();
        }
        Scalars {
            smp: self.apu.smp.state(),
            dsp: self.apu.dsp,
            ..state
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
        if let Some(st018) = &self.st018 {
            hasher = hasher
                .chain_update(b"ST018")
                .chain_update(ST018_WIRING)
                .chain_update(st018.identity.program.sha256)
                .chain_update(st018.identity.data.sha256);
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
                .chain_update(BSX_CLOCK_IDENTITY);
        }
        if let Some(st) = &self.sufami_turbo {
            hasher = hash_sufami_turbo(hasher, st);
        }
        if self.rtc_boot.is_some() {
            // The byte used to say how the clock was started, which is not
            // identity (ADR-0069 S6). 0 was a clock as shipped. Drop it with the
            // next behaviour epoch, and `BSX_CLOCK_IDENTITY` too.
            hasher.update(b"RTC\0");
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
        if let Some(sgb) = &self.sgb {
            let id = sgb.identity;
            hasher = hasher
                .chain_update(b"SGB")
                .chain_update(id.bios_role_id.as_bytes())
                .chain_update([id.model.identity(), u8::from(id.bios_stock), id.clock_tag()])
                .chain_update(id.bios_sha256)
                .chain_update(u64::try_from(id.bios_len).unwrap_or_default().to_le_bytes())
                .chain_update(id.gb_identity);
        }
        let digest = hasher.finalize();
        let mut identity = [0; 16];
        identity.copy_from_slice(&digest[..16]);
        identity
    }
}

/// Where the start date of the BS-X receiver used to stand in the identities.
/// Its default was zero. The state holds the date (ADR-0069 S6).
const BSX_CLOCK_IDENTITY: [u8; 8] = [0; 8];

// ARMv3 bridge revision, console-master clock profile.
const ST018_WIRING: [u8; 2] = [1, 0];

struct FileConfig {
    wiring: [u8; 2],
    power: PowerOn,
    media: [Medium; 8],
    media_len: usize,
    ipl_kind: [u8; 1],
    nec_wire: Option<[u8; 2]>,
    cx4_wire: Option<[u8; 1]>,
    st018_wire: Option<[u8; 2]>,
    bsx_wire: Option<[u8; 20]>,
    st_wire: Option<[u8; 19]>,
    sgb_wire: Option<[u8; 23]>,
    msu1_wire: Option<[u8; 1]>,
    xband_wire: Option<[u8; 7]>,
}

impl FileConfig {
    // Assembles media manifest entries and per-chip wire headers across all SNES cartridge families.
    #[allow(clippy::too_many_lines)]
    fn new(machine: &Machine) -> Self {
        const EMPTY: Medium = Medium {
            hash: [0; 32],
            len: 0,
        };
        let (kind, hash) = machine.ipl.wire();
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
            EMPTY,
        ];
        let mut media_len = 2;
        let mut nec_wire = None;
        let mut cx4_wire = None;
        let mut st018_wire = None;
        let mut bsx_wire = None;
        let mut st_wire = None;
        let mut sgb_wire = None;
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
        } else if let Some(st018) = &machine.st018 {
            st018_wire = Some(ST018_WIRING);
            media[media_len] = Medium {
                hash: st018.identity.program.sha256,
                len: u64::try_from(st018.program.len()).unwrap_or_default(),
            };
            media[media_len + 1] = Medium {
                hash: st018.identity.data.sha256,
                len: u64::try_from(st018.data.len()).unwrap_or_default(),
            };
            media_len += 2;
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
            bsx_wire = Some([
                u8::from(id.base_stock),
                id.pack_kind.identity(),
                u8::from(id.receiver),
                direct_present,
                direct_map,
                direct_target,
                direct_vec[0],
                direct_vec[1],
                // BSX_CLOCK_IDENTITY
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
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
        } else if let Some(st) = &machine.sufami_turbo {
            let id = st.identity;
            st_wire = Some(sufami_turbo_file_wire(id));
            media[media_len] = Medium {
                hash: id.slot_a.rom_sha256,
                len: u64::try_from(id.slot_a.rom_len).unwrap_or_default(),
            };
            media[media_len + 1] = Medium {
                hash: id.slot_b.rom_sha256,
                len: u64::try_from(id.slot_b.rom_len).unwrap_or_default(),
            };
            media_len += 2;
        } else if let Some(sgb) = &machine.sgb {
            let id = sgb.identity;
            let role_digest: [u8; 32] = Sha256::digest(id.bios_role_id.as_bytes()).into();
            let mut wire = [0u8; 23];
            wire[0] = id.model.identity();
            wire[1] = u8::from(id.bios_stock);
            wire[2] = id.clock_tag();
            wire[3..19].copy_from_slice(&id.gb_identity);
            wire[19..23].copy_from_slice(&role_digest[..4]);
            sgb_wire = Some(wire);
            media[media_len] = Medium {
                hash: id.gb_boot_sha256,
                len: u64::try_from(id.gb_boot_len).unwrap_or_default(),
            };
            media[media_len + 1] = Medium {
                hash: id.gb_rom_sha256,
                len: id.gb_rom_len,
            };
            media_len += 2;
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
            st018_wire,
            bsx_wire,
            st_wire,
            sgb_wire,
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
        let mut fields = core::array::from_fn::<_, 11, _>(|_| IdentityField {
            name: "",
            bytes: &[],
        });
        fields[0] = timing;
        fields[1] = wiring;
        fields[2] = ipl;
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
        if let Some(st018_bytes) = self.st018_wire.as_ref() {
            fields[len] = IdentityField {
                name: "SNES ST018 wiring",
                bytes: st018_bytes,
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
        if let Some(st_bytes) = self.st_wire.as_ref() {
            fields[len] = IdentityField {
                name: "SNES Sufami Turbo composition",
                bytes: st_bytes,
            };
            len += 1;
        }
        if let Some(sgb_bytes) = self.sgb_wire.as_ref() {
            fields[len] = IdentityField {
                name: "SNES SGB composition",
                bytes: sgb_bytes,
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

fn hash_sufami_turbo(hasher: Sha256, st: &SufamiTurboCartridge) -> Sha256 {
    let id = st.identity;
    hasher
        .chain_update(b"SUFAMI-TURBO")
        .chain_update(id.bios_role_id.as_bytes())
        .chain_update([
            u8::from(id.bios_stock),
            u8::from(id.slot_a.present),
            u8::from(id.slot_b.present),
        ])
        .chain_update(id.bios_sha256)
        .chain_update(id.slot_a.rom_sha256)
        .chain_update(
            u64::try_from(id.slot_a.rom_len)
                .unwrap_or_default()
                .to_le_bytes(),
        )
        .chain_update(
            u64::try_from(id.slot_a.sram_len)
                .unwrap_or_default()
                .to_le_bytes(),
        )
        .chain_update(id.slot_b.rom_sha256)
        .chain_update(
            u64::try_from(id.slot_b.rom_len)
                .unwrap_or_default()
                .to_le_bytes(),
        )
        .chain_update(
            u64::try_from(id.slot_b.sram_len)
                .unwrap_or_default()
                .to_le_bytes(),
        )
}

fn sufami_turbo_file_wire(id: SufamiBootIdentity) -> [u8; 19] {
    let role_digest: [u8; 32] = Sha256::digest(id.bios_role_id.as_bytes()).into();
    let a_sram = u32::try_from(id.slot_a.sram_len)
        .unwrap_or_default()
        .to_le_bytes();
    let b_sram = u32::try_from(id.slot_b.sram_len)
        .unwrap_or_default()
        .to_le_bytes();
    [
        u8::from(id.bios_stock),
        u8::from(id.slot_a.present),
        u8::from(id.slot_b.present),
        a_sram[0],
        a_sram[1],
        a_sram[2],
        a_sram[3],
        b_sram[0],
        b_sram[1],
        b_sram[2],
        b_sram[3],
        role_digest[0],
        role_digest[1],
        role_digest[2],
        role_digest[3],
        role_digest[4],
        role_digest[5],
        role_digest[6],
        role_digest[7],
    ]
}
