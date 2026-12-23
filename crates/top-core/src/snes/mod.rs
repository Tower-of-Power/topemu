// SPDX-License-Identifier: MPL-2.0
//! Super Nintendo Entertainment System / Super Famicom (`snes`) — board composition.
//!
//! Native family root for M-SNES (epic #651, binding decision D2). Stage 1
//! hardware specifications live in module headers rather than standalone
//! Markdown files:
//!
//! - [`sys`] — board rows, regions, CIC profile, controller ports, peripherals,
//!   expansion port, and reset versus power-cycle semantics (#865).
//! - Sibling Stage 1 specifications in this epic cover S-CPU/5A22 (`#778`),
//!   S-PPU1/S-PPU2 (`#808`), S-SMP/S-DSP (`#852`), and cartridges/MSU-1
//!   (`#859`), followed by the family ADR (`#869`).
//!
//! # Unit inventory
//!
//! "Kernel" says whether the module uses `System`, `Execution`,
//! `Composition` or `crate::profile`. Units without it are in `top-snes`.
//! This directory uses only the public kernel API: the family's `System`
//! methods are the extension traits [`SnesExt`], [`SnesStateExt`],
//! [`SnesRunExt`], [`SnesInputExt`] and [`SnesDebugExt`], and changes to the
//! machine go through its owner key.
//!
//! ```text
//! Physical unit                          | Module                                  | Kernel
//! Console: board rows, clocks, steppings | top_snes::{sys, board}                  | no
//! S-CPU address decode, WRAM mirrors     | top_snes::decode                        | no
//! S-CPU I/O, joypad ports, H/V timers    | top_snes::io                            | no
//! S-CPU multiplier and divider           | top_snes::math                          | no
//! S-CPU DMA and HDMA                     | dma                                     | no; part of `Machine`
//! S-PPU beam and board profile           | top_snes::ppu (core: top-sppu)          | no
//! S-SMP and S-DSP                        | apu (cores: top-spc700, top-sdsp)       | profile hooks
//! APU boot ROM admission                 | top_snes::ipl                           | no
//! Audio output clock                     | top_snes::audio                         | no
//! Pad, multitap, mouse, light guns       | top_snes::{io, peripheral}              | no
//! Cartridge slot, ROM/SRAM boards        | top_snes::cart                          | no
//! SA-1                                   | top_snes::chips::sa1                    | no
//! Super FX                               | top_snes::chips::superfx                | no
//! NEC DSP-1/2/3/4, ST010, ST011          | top_snes::chips::nec_dsp                | no
//! ST018                                  | top_snes::chips::st018                  | no
//! Cx4                                    | top_snes::chips::cx4                    | no
//! S-DD1, SPC7110, OBC1, both RTCs        | top_snes::chips::misc                   | no
//! MSU-1                                  | top_snes::chips::msu1                   | no
//! Satellaview: BS-X cartridge, receiver  | top_snes::chips::bsx_st                 | no
//! Sufami Turbo: base and two slots       | top_snes::chips::sufami_turbo           | no
//! Super Game Boy (contains a Game Boy)   | chips::sgb                              | through `crate::gb`
//! XBAND modem, pass-through slot         | xband                                   | no; moves later
//! Bus arbitration, wiring, Play path     | machine, play_fast                      | profile hooks
//! Run loop and `Composition`             | scheduler                               | yes
//! Savestates, boot, resets               | state                                   | yes
//! Field and audio presentation           | video                                   | yes
//! Debugger                               | debug, hw_debug                         | yes
//! Bus events, fault probe                | events, fault_probe                     | no; read `Machine`
//! Raster write witness                   | top_snes::witness                       | no
//! ```
//!
//! The expansion port carries no device module: the Satellaview receiver is
//! modelled with its cartridge. Media identification is in `top_cart::snes`.

mod apu;
mod chips;
mod debug;
mod dma;
mod events;
mod fault_probe;
mod hw_debug;
mod machine;
mod play_fast;
mod scheduler;
mod state;
mod video;
mod xband;

use top_snes::{audio, io, ipl, ppu};
pub use top_snes::{board, cart, sys, witness};

pub use chips::misc::{
    MiscChipKind, Obc1, Rtc4513, RtcBootPolicy, RtcChipKind, RtcDirtyState, RtcPersistRecord, Sdd1,
    SharpRtc, Spc7110,
};
pub use chips::sa1::Sa1Cycle;
pub use dma::DmaChannel;
pub use events::{EventAccess, EventBeam, EventOrigin, LatchSource, RasterEvent, RasterEventKind};
pub use fault_probe::{FaultCell, FaultEvent, FaultProbe};
pub use hw_debug::{ApuPorts, CpuIoView, SpcCaptureError, SpcSnapshot};
pub use top_sdsp::{EnvelopeMode, VoiceView, decode_brr_block};
pub use top_sppu::PpuPortLatches;

#[cfg(test)]
mod apu_tests;
#[cfg(test)]
mod test_machine;
#[cfg(test)]
use test_machine::{WithMachine, assert_play_matches_reference};
#[cfg(test)]
mod bsx_tests;
#[cfg(test)]
mod cx4_tests;
#[cfg(test)]
mod msu1_tests;
#[cfg(test)]
mod nec_dsp_tests;
#[cfg(test)]
mod ppu_tests;
#[cfg(test)]
mod sgb_tests;
#[cfg(test)]
mod st018_tests;
#[cfg(test)]
mod st_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod xband_tests;

pub use chips::bsx_st::{
    BSX_FLASH_MEM_ID, BSX_PSRAM_MEM_ID, BsxBootError, BsxBootIdentity, BsxComposition,
    BsxFlashScalars, BsxMccScalars, BsxReceiverScalars, BsxScalars, BsxStreamScalars,
    admit_base_rom as snes_bsx_admit_base_rom,
    admit_stock_base_rom as snes_bsx_admit_stock_base_rom,
    digest_base_rom as snes_bsx_digest_base_rom,
    format_clock_packet as snes_bsx_format_clock_packet,
    receiver_tick_cycles as snes_bsx_receiver_tick_cycles,
    synthetic_base_rom as snes_bsx_synthetic_base_rom,
};
pub use chips::cx4::{
    CX4_PRAM_MEM_ID, CX4_RAM_MEM_ID, Cx4BootIdentity, Cx4Scalars,
    admit_canonical as snes_cx4_admit_canonical, admit_firmware as snes_cx4_admit_firmware,
    clock_ratio as snes_cx4_clock_ratio, cycle_budget as snes_cx4_cycle_budget,
    digest_data_rom as snes_cx4_digest_data_rom, synthetic_data_rom as snes_cx4_synthetic_data_rom,
};
pub use chips::msu1::{Msu1Resume, Msu1Scalars};
pub use chips::nec_dsp::{
    NEC_DRAM_MEM_ID, NecBootIdentity, NecDspScalars, admit_canonical as snes_nec_admit_canonical,
    admit_firmware as snes_nec_admit_firmware, chip_variant as snes_nec_chip_variant,
    clock_ratio as snes_nec_clock_ratio, digest_firmware_pair as snes_nec_digest_firmware_pair,
    instruction_budget as snes_nec_instruction_budget,
};
pub use chips::sgb::{
    ICD2_REVISION, SGB_AUDIO_NOMINAL_SCALE, SGB_GB_CART_RAM_MEM_ID, SGB_GB_HRAM_MEM_ID,
    SGB_GB_OAM_MEM_ID, SGB_GB_VRAM_MEM_ID, SGB_GB_WRAM_MEM_ID, SGB_ROW_BANK_ACTIVE_BYTES,
    SGB_ROW_BANK_STRIDE, SGB_ROW_BANKS, SGB_ROW_BUFFER_BYTES, SGB_ROW_BUFFER_MEM_ID, SgbAudioMixer,
    SgbBootError, SgbBootIdentity, SgbComposition, SgbScalars, admit_bios as snes_sgb_admit_bios,
    admit_stock_bios as snes_sgb_admit_stock_bios, digest_bios as snes_sgb_digest_bios,
    gb_audio_level as snes_sgb_audio_level, sgb_clock_for as snes_sgb_clock_for,
    synthetic_bios as snes_sgb_synthetic_bios,
};
pub use chips::sufami_turbo::{
    SUFAMI_SLOT_A_SRAM_MEM_ID, SUFAMI_SLOT_B_SRAM_MEM_ID, SufamiBootError, SufamiBootIdentity,
    SufamiComposition, SufamiSlotIdentity, SufamiTurboScalars, admit_bios as snes_st_admit_bios,
    admit_stock_bios as snes_st_admit_stock_bios, digest_bios as snes_st_digest_bios,
    save_key as snes_st_save_key, synthetic_bios as snes_st_synthetic_bios,
    synthetic_mini_cart as snes_st_synthetic_mini_cart,
};
pub use debug::{
    Beam, Memory, SnesAddressMap, SnesDebugExt, SnesInputExt, SnesLogicalTarget, SnesMemoryChange,
    SnesMemoryWrite, SnesMutationError, logical_access,
};
pub use ipl::{BootMode, IplError, IplIdentity, IplRequest, OPEN_IPL};
pub use machine::{BusBeat, Machine, Scalars};
pub use scheduler::{
    DebugObserver, DebugRequest, DebugStop, Resume, SNES_VIDEO_SOURCE, SnesRunExt, StopOutcome,
    StopReasons,
};
pub use state::{BootError, SnesExt, SnesStateExt};
pub use sys::Board;
pub use top_arm::armv3::{Arm60State as St018Registers, ArmInstruction as St018Instruction};
pub use top_audio::{SnesMixer, SnesSample};
pub use top_bus::av::{PixelCode, Span};
pub use top_cart::snes::{
    BSX_BASE_JP_REV1, BSX_BASE_JP_REV1_ROLE_ID, BSX_BASE_ROM_BYTES, BSX_FLASH_BLOCK_BYTES,
    BSX_FLASH_BYTES, BSX_PSRAM_BYTES, BSX_REQ_DRAGON_QUEST, BSX_REQ_EXCITEBIKE,
    BSX_REQ_FIRE_EMBLEM, BSX_REQ_FZERO_GP, BSX_REQ_FZERO_GP2, BSX_REQ_MARIO_COLLECTION,
    BSX_REQ_MARIO_USA, BSX_REQ_MARVELOUS, BSX_REQ_WAIWAI_DE_Q, BSX_REQ_ZELDA_AST,
    BSX_REQ_ZELDA_MAPS, BSX_TOWN_SRAM_BYTES, BsxBaseRomError, BsxBaseRomInput, BsxBaseRomSpec,
    BsxBootProfile, BsxBroadcastRequirement, BsxBroadcastStatus, BsxCatalogEntry, BsxClockSeed,
    BsxDirectEntry, BsxDurableFlash, BsxExecutionTarget, BsxPackHeader, BsxPackInput, BsxPackKind,
    BsxPackMapMode, BsxUtcDateTime, CANONICAL_CX4_DATA, CANONICAL_NEC_PAIRS, CX4_DATA_ROM_BYTES,
    CX4_DATA_ROM_WORDS, CX4_DUAL_ROM_BYTES, CX4_PRAM_BYTES, CX4_RAM_BYTES,
    CX4_SINGLE_ROM_MAX_BYTES, Cx4BoardSpec, Cx4FirmwareError, Cx4FirmwareInput, Cx4FirmwareSpec,
    MSU1_BYTES_PER_FRAME, MSU1_EMPTY_SHA256, MSU1_MAX_DATA_LEN, MSU1_PCM_HEADER_LEN,
    MSU1_PCM_MAGIC, MSU1_REVISION, MSU1_SAMPLE_RATE, MSU1_SIGNATURE, Msu1DataDescriptor,
    Msu1Manifest, Msu1ManifestError, Msu1PcmError, Msu1PcmHeader, Msu1ReadError, Msu1Source,
    Msu1TrackDescriptor, NecBoardSpec, NecBusMap, NecBusTarget, NecChip, NecContainerEncoding,
    NecDataEncoding, NecFirmwareError, NecFirmwareInput, NecFirmwarePair, NecProgramEncoding,
    NecRoleExpectation, NecRoleKind, PAIR_DSP1, PAIR_DSP1B, PAIR_DSP2, PAIR_DSP3, PAIR_DSP4,
    PAIR_ST010, PAIR_ST011, ResidentMsu1Source, STOCK_BROADCAST_TITLES, SUFAMI_BIOS_BYTES,
    SUFAMI_BIOS_JP, SUFAMI_BIOS_JP_ROLE_ID, SUFAMI_HEADER_SRAM_UNITS_OFFSET,
    SUFAMI_MINI_HEADER_LEN, SUFAMI_ROM_PAGE_BYTES, SUFAMI_SLOT_MAX_ROM_BYTES,
    SUFAMI_SLOT_MAX_SRAM_BYTES, SUFAMI_SLOT_SRAM_UNIT_BYTES, SufamiBiosError, SufamiBiosInput,
    SufamiBiosSpec, SufamiSlotError, SufamiSlotHeader, SufamiSlotId, SufamiSlotInput,
    SufamiSlotSave, SufamiSramPolicy, ValidatedSufamiSlot, VerifiedBsxBaseRom, VerifiedCx4Firmware,
    VerifiedNecFirmware, VerifiedSufamiBios, classify_bsx_broadcast, is_valid_sufami_rom_len,
    is_valid_sufami_sram_len, msu1_compatible_mapper, msu1_compatible_nec,
    pack_data_rom_word as cx4_pack_data_rom_word, parse_bsx_pack_header, parse_msu1_pcm_header,
    parse_sufami_slot_header, resolve_nec_revision,
    unpack_data_rom_word as cx4_unpack_data_rom_word, validate_sufami_slot,
};
pub use top_cart::snes::{
    CANONICAL_ST018_FIRMWARE, ST018_CART_ROM_BYTES, ST018_COMBINED_ROM_BYTES, ST018_DATA_ROM_BYTES,
    ST018_PROGRAM_ROM_BYTES, ST018_SRAM_BYTES, St018BoardSpec, St018FirmwareError,
    St018FirmwareInput, St018FirmwareRole, St018FirmwareSpec, St018RomDigests,
};
pub use top_cart::snes::{
    SGB1_BIOS_BYTES, SGB1_BIOS_V10, SGB1_BIOS_V11, SGB1_BIOS_V12, SGB1_V10_ROLE_ID,
    SGB1_V11_ROLE_ID, SGB1_V12_ROLE_ID, SGB2_BIOS_BYTES, SGB2_BIOS_V10, SGB2_V10_ROLE_ID,
    STOCK_SGB_BIOSES, SgbBiosError, SgbBiosInput, SgbBiosSpec, SgbModel, VerifiedSgbBios,
    stock_sgb_bios_spec,
};
pub use top_cart::snes::{
    VerifiedXbandFirmware, XBAND_JP, XBAND_JP_BYTES, XBAND_JP_ROLE_ID, XBAND_SRAM_BYTES,
    XBAND_US_V101, XBAND_US_V101_BYTES, XBAND_US_V101_ROLE_ID, XbandFirmwareError,
    XbandFirmwareInput, XbandFirmwareProfile, XbandFirmwareSpec, identify_snes_xband_sha256,
    snes_xband_header_fingerprint, xband_compatible_game_mapper, xband_compatible_nec,
};
pub use top_gsu::GsuScalars;
pub use top_hg51b::{
    Core as Cx4Core, MAX_LOGICAL_PC as CX4_MAX_LOGICAL_PC, Registers as Cx4Registers,
    disassemble as cx4_disassemble, disassemble_bytes as cx4_disassemble_bytes,
};
pub use top_sdsp::{Dsp as SpcDsp, SampleStems};
pub use top_snes::{SnesGunInput, SnesMouseInput, SnesPeripheral};
pub use top_spc700::{
    Cycle as SpcCycle, CycleRole as SpcCycleRole, DspPort as SpcDspPort, Halt as SpcHalt,
    RamDisable as SpcRamDisable, Registers as SpcRegisters, Smp as SpcSmp,
    disassemble as spc_disassemble,
};
pub use top_sppu::{
    BgLayerView, BgTileFormat, EvaluatedSpritesView, LayerMask, Mode7View,
    PRESENTATION_RGB8_LUT_V1, PixelAspectRatio, PpuStateView, SNES_HIRES_PIXEL_ASPECT_RATIO,
    SNES_MAX_INTERLACED_HEIGHT, SNES_MAX_PROGRESSIVE_HEIGHT, SNES_PIXEL_ASPECT_RATIO,
    SNES_PRESENT_WIDTH, SpriteEntryView, TileBpp, TilemapEntry, TilemapGeometry, WindowLogic,
    WindowTargetView, WindowView, bg_pixel_bgr555, bg_tile_format, decode_mode7_tile,
    decode_tile_2bpp, decode_tile_4bpp, decode_tile_8bpp, decode_tile_entry_pixel,
    decode_tile_pixel, palette_bgr555, palette_rgb8,
};
pub use top_upd77c25::{
    Core as NecCore, Flags as NecFlags, Registers as NecRegisters, Variant as NecVariant,
    disassemble as nec_disassemble, pack_program_word as nec_pack_program_word,
    unpack_program_word as nec_unpack_program_word,
};
pub use top_w65c816::{
    CycleKind as CpuCycleKind, CycleProposal as CpuCycleProposal, Dormant as CpuDormant,
    Registers as CpuRegisters,
    disassemble::{Instruction as CpuInstruction, WidthFlags as CpuWidthFlags},
};
pub use video::{
    SNES_VIDEO_CODES_CAP, SNES_VIDEO_LINES_CAP, SNES_VIDEO_SPANS_CAP, SnesAvPrefix, SnesAvStage,
    SnesField, SnesPresentBuffer, SnesPresentationInfo, SnesPublishedField,
};
pub use xband::{
    KEYBOARD_ID as XBAND_KEYBOARD_ID, KEYBOARD_MAX_PACKET as XBAND_KEYBOARD_MAX_PACKET,
    KEYBOARD_QUEUE_CAP as XBAND_KEYBOARD_QUEUE_CAP, MAP_BOUNDED_ROM as XBAND_MAP_BOUNDED_ROM,
    MAP_DUAL_RAM as XBAND_MAP_DUAL_RAM, MAP_FIXED_INTERNAL as XBAND_MAP_FIXED_INTERNAL,
    MAP_INTERNAL_REGS as XBAND_MAP_INTERNAL_REGS, MAP_MD_EXCEPTIONS as XBAND_MAP_MD_EXCEPTIONS,
    MAP_SNES_EXCEPTIONS as XBAND_MAP_SNES_EXCEPTIONS,
    PATCH_ENABLE_TRANSITION as XBAND_PATCH_ENABLE_TRANSITION,
    PATCH_ENABLE_ZERO_PAGE as XBAND_PATCH_ENABLE_ZERO_PAGE,
    PATCH_SLOT_COUNT as XBAND_PATCH_SLOT_COUNT,
    TRANSITION_EXCEPTION_DECODE as XBAND_TRANSITION_EXCEPTION_DECODE,
    TRANSITION_FORCE as XBAND_TRANSITION_FORCE, TRANSITION_HIDE_GAME as XBAND_TRANSITION_HIDE_GAME,
    XBAND_SRAM_MEM_ID, XbandBootIdentity, XbandKeyboard, XbandScalars,
    admit_firmware as snes_xband_admit_firmware,
    admit_stock_firmware as snes_xband_admit_stock_firmware,
    digest_firmware as snes_xband_digest_firmware, synthetic_xband_rom as snes_xband_synthetic_rom,
};

/// Native SNES family marker for [`crate::System`].
pub struct Snes;

mod owner {
    /// Capability for changing an SNES machine outside its scheduler.
    pub struct Key(());
    pub(super) const KEY: Key = Key(());
}
use owner::KEY;

impl crate::MachineOwner for Snes {
    type Key = owner::Key;
}
