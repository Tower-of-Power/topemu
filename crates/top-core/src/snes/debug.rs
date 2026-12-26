// SPDX-License-Identifier: MPL-2.0
//! Side-effect-free S-CPU, SPC700 and board views plus admitted mutation primitives.

use alloc::{string::String, vec::Vec};

use super::{
    DmaChannel, KEY, Machine, Snes, SnesGunInput, SnesMouseInput, SnesPeripheral,
    cart::{self, Mapper, NecBusMap, NecBusTarget, Select, mirror},
    chips::{
        bsx_st::{
            BsxAddressMap, BsxBootIdentity, BsxCartTarget, BsxCartridge, BsxScalars,
            decode_cart_target, decode_town_sram_offset,
        },
        cx4::{Cx4, Cx4BootIdentity, is_host_window as cx4_host_window},
        misc::{MiscMap, MiscScalars},
        msu1::{Msu1Device, Msu1Scalars},
        nec_dsp::{NecBootIdentity, NecDsp},
        sa1::{HostMap, Sa1Scalars, Target},
        sgb::{SgbBootIdentity, SgbScalars, is_icd2_window},
        sufami_turbo::{
            SufamiAddressMap, SufamiBootIdentity, SufamiTarget, SufamiTurboScalars,
            decode_target as decode_sufami_target,
        },
    },
    hw_debug::{ApuPorts, CpuIoView, SpcCaptureError, SpcSnapshot},
    machine::BusBeat,
    witness::RasterWrite,
    xband::{XbandAddressMap, XbandBootIdentity, XbandScalars},
};
use crate::{
    System,
    gb::sgb::{SgbClock, SgbStamp},
};
use top_cart::snes::{BsxBroadcastStatus, Msu1Manifest, NecChip, SufamiSlotId};
use top_hg51b::Registers as Cx4Registers;
use top_sm83::Registers as Sm83Registers;
use top_spc700::{Halt as SpcHalt, Registers as SpcRegisters};
use top_sppu::{
    BgLayerView, EvaluatedSpritesView, LayerMask, Mode7View, PpuPortLatches, PpuStateView,
    SNES_PRESENT_WIDTH, SpriteEntryView, TilemapEntry, TilemapGeometry, WindowView,
};
use top_state::StateError;
use top_time::Time;
use top_upd77c25::{Registers as NecRegisters, Variant as NecVariant};
use top_w65c816::{CycleKind, Dormant, Registers, disassemble};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Memory {
    Wram,
    Sram,
    Rom,
    Aram,
    Vram,
    Cgram,
    Oam,
}

/// Side-effect-free classification of a 24-bit S-CPU logical address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesLogicalTarget {
    Wram(usize),
    Sram(usize),
    Rom(usize),
    DevicePort,
    Unmapped,
}

/// Copyable address-map snapshot for side-effect-free logical-to-physical
/// resolution during an observed run without borrowing [`System`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesAddressMap {
    mapper: Mapper,
    nec_bus: Option<NecBusMap>,
    rom_len: usize,
    sram_len: usize,
    sa1: Option<HostMap>,
    bsx: Option<BsxAddressMap>,
    sufami_turbo: Option<SufamiAddressMap>,
    misc: Option<MiscMap>,
    xband: Option<XbandAddressMap>,
}

impl SnesAddressMap {
    /// Classify a 24-bit S-CPU logical address without side effects.
    #[must_use]
    pub fn logical_target(self, address: u32) -> Option<SnesLogicalTarget> {
        if address > 0xff_ffff {
            return None;
        }
        if let Some(offset) = wram_offset(address) {
            return Some(SnesLogicalTarget::Wram(offset));
        }
        if system_bank(address) && (0x2000..=0x5fff).contains(&offset16(address)) {
            if self.bsx.is_some()
                && let Some(offset) = decode_town_sram_offset(address)
                && offset < self.sram_len
            {
                return Some(SnesLogicalTarget::Sram(offset));
            }
            return Some(SnesLogicalTarget::DevicePort);
        }
        if self.xband.is_some_and(|xband| xband.claims(address)) {
            return Some(SnesLogicalTarget::DevicePort);
        }
        if let Some(map) = self.sa1 {
            return Some(match map.target(address) {
                Target::Rom(_) if map.vector_register(address).is_some() => {
                    SnesLogicalTarget::DevicePort
                }
                Target::Rom(raw) => SnesLogicalTarget::Rom(mirror(raw, self.rom_len)),
                Target::Bwram(_) if map.cc1 && self.sram_len != 0 => SnesLogicalTarget::DevicePort,
                Target::Bwram(raw) if self.sram_len != 0 => {
                    SnesLogicalTarget::Sram(raw & (self.sram_len - 1))
                }
                Target::Register(_) | Target::Iram(_) => SnesLogicalTarget::DevicePort,
                Target::Bwram(_) | Target::Bitmap(_) | Target::Zero | Target::Open => {
                    SnesLogicalTarget::Unmapped
                }
            });
        }
        if let Some(target) = self.nec_bus.and_then(|bus| bus.decode(address)) {
            return Some(match target {
                NecBusTarget::Dr | NecBusTarget::Sr => SnesLogicalTarget::DevicePort,
                NecBusTarget::SetaRam(offset) => {
                    if offset < self.sram_len {
                        SnesLogicalTarget::Sram(offset)
                    } else {
                        SnesLogicalTarget::Unmapped
                    }
                }
            });
        }
        if matches!(self.mapper, Mapper::Cx4 { .. }) && cx4_host_window(address) {
            return Some(SnesLogicalTarget::DevicePort);
        }
        if matches!(self.mapper, Mapper::Sgb { .. }) && is_icd2_window(address) {
            return Some(SnesLogicalTarget::DevicePort);
        }
        if let Some(bsx) = self.bsx {
            return Some(
                match decode_cart_target(
                    bsx.mcc,
                    address,
                    bsx.base_rom_len,
                    bsx.pack_kind,
                    bsx.pack_len,
                ) {
                    Some(BsxCartTarget::BaseRom(offset)) => SnesLogicalTarget::Rom(offset),
                    Some(
                        BsxCartTarget::Psram(_)
                        | BsxCartTarget::Flash(_)
                        | BsxCartTarget::MaskRom(_),
                    ) => SnesLogicalTarget::DevicePort,
                    Some(BsxCartTarget::Hole) | None => SnesLogicalTarget::Unmapped,
                },
            );
        }
        if let Some(st) = self.sufami_turbo {
            return Some(sufami_logical_target(st, address));
        }
        if let Some(map) = self.misc {
            if map.device_port(self.mapper, address) {
                return Some(SnesLogicalTarget::DevicePort);
            }
            if let Some(Select::Rom(offset)) = map.select(self.mapper, self.rom_len, address) {
                return Some(SnesLogicalTarget::Rom(offset));
            }
        }
        if super::chips::misc::static_sram(self.mapper, address).is_some_and(|offset| {
            matches!(self.mapper, Mapper::Obc1 { .. }) && (0x1ff0..=0x1ff4).contains(&offset)
        }) {
            return Some(SnesLogicalTarget::DevicePort);
        }
        let ram_len = if matches!(self.nec_bus, Some(NecBusMap::Seta)) {
            0
        } else {
            self.sram_len
        };
        Some(
            match cart::select(self.mapper, self.rom_len, ram_len, address) {
                Some(Select::Rom(offset)) => SnesLogicalTarget::Rom(offset),
                Some(Select::Sram(offset)) => SnesLogicalTarget::Sram(offset),
                None => SnesLogicalTarget::Unmapped,
            },
        )
    }

    /// Resolve a 24-bit S-CPU logical address to its physical backing region and offset.
    #[must_use]
    pub fn backing(self, address: u32) -> Option<(Memory, usize)> {
        match self.logical_target(address)? {
            SnesLogicalTarget::Wram(offset) => Some((Memory::Wram, offset)),
            SnesLogicalTarget::Sram(offset) => Some((Memory::Sram, offset)),
            SnesLogicalTarget::Rom(offset) => Some((Memory::Rom, offset)),
            SnesLogicalTarget::DevicePort | SnesLogicalTarget::Unmapped => None,
        }
    }
}
fn sufami_logical_target(st: SufamiAddressMap, address: u32) -> SnesLogicalTarget {
    match decode_sufami_target(
        address,
        st.bios_rom_len,
        st.slot_a_rom_len,
        st.slot_a_sram_len,
        st.slot_b_rom_len,
        st.slot_b_sram_len,
    ) {
        Some(SufamiTarget::BiosRom(offset)) => SnesLogicalTarget::Rom(offset),
        Some(
            SufamiTarget::SlotARom(_)
            | SufamiTarget::SlotBRom(_)
            | SufamiTarget::SlotASram(_)
            | SufamiTarget::SlotBSram(_),
        ) => SnesLogicalTarget::DevicePort,
        None => SnesLogicalTarget::Unmapped,
    }
}

/// One validated physical write submitted to [`System::snes_debug_write_memory`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnesMemoryWrite {
    pub region: Memory,
    pub offset: usize,
    pub bytes: Vec<u8>,
}

/// One actually-changed physical byte range applied by [`System::snes_debug_write_memory`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnesMemoryChange {
    pub region: Memory,
    pub offset: usize,
    pub before: Vec<u8>,
    pub after: Vec<u8>,
}

/// Error returned by SNES debug mutation primitives.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesMutationError {
    Provisional,
    Unavailable,
    Refused,
    InvalidTarget,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Beam {
    pub frame: u64,
    pub v: u16,
    pub h: u16,
    pub master_clock: u16,
    pub field: bool,
}
/// Debugger views of the processors, buses, picture, sound and cartridge
/// hardware, and the edits a debugger makes at a published cut.
pub trait SnesDebugExt: Sized {
    /// Inspect a channel at the current cut without touching either bus.
    #[must_use]
    fn snes_dma_channel(&self, channel: usize) -> Option<DmaChannel>;

    /// The last applied byte strobe at a PPU write port, if any.
    #[must_use]
    fn snes_last_ppu_write(&self, register: u16) -> Option<RasterWrite>;

    /// Whether a Rev 1 collision has latched a CPU halt.
    #[must_use]
    fn snes_dma_halted(&self) -> bool;

    /// Monotonic debug epoch bumped on admitted mutations and state replacements.
    #[must_use]
    fn snes_debug_epoch(&self) -> u64;

    #[must_use]
    fn snes_registers(&self) -> Registers;

    #[must_use]
    fn snes_dormant(&self) -> Dormant;

    /// Whether the S-CPU stands at an instruction boundary or pre-strobe opcode fetch.
    #[must_use]
    fn snes_at_instruction_start(&self) -> bool;

    #[must_use]
    fn snes_pc(&self) -> u32;

    /// Disassemble bytes from a captured row with the current register widths.
    #[must_use]
    fn snes_disassemble_bytes(
        &self,
        address: u32,
        bytes: &[u8],
    ) -> Option<disassemble::Instruction>;

    /// Disassemble bytes at a 24-bit address using explicit [`disassemble::WidthFlags`].
    #[must_use]
    fn snes_disassemble_bytes_with_flags(
        &self,
        address: u32,
        bytes: &[u8],
        flags: disassemble::WidthFlags,
    ) -> Option<disassemble::Instruction>;

    /// Peek the S-CPU's logical address space, including side-effect-free MMIO.
    #[must_use]
    fn snes_peek(&self, address: u32) -> Option<u8>;

    /// Snapshot the current cartridge/board address map for lock-free backing resolution.
    #[must_use]
    fn snes_address_map(&self) -> SnesAddressMap;

    /// Architectural registers for the installed SA-1.
    #[must_use]
    fn snes_sa1_registers(&self) -> Option<Registers>;

    /// Side-effect-free read of the SA-1 CPU's address bus.
    #[must_use]
    fn snes_sa1_peek(&self, address: u32) -> Option<u8>;

    /// Installed internal RAM of the SA-1 cartridge.
    #[must_use]
    fn snes_sa1_iram(&self) -> Option<&[u8]>;

    /// Decode from the SA-1 bus at the live E/M/X widths.
    #[must_use]
    fn snes_sa1_disassemble(&self, address: u32) -> Option<(disassemble::Instruction, [u8; 4])>;

    /// Classify a 24-bit S-CPU logical address without side effects.
    #[must_use]
    fn snes_logical_target(&self, address: u32) -> Option<SnesLogicalTarget>;

    /// Resolve a 24-bit S-CPU logical address to its physical backing region and offset.
    #[must_use]
    fn snes_backing(&self, address: u32) -> Option<(Memory, usize)>;

    #[must_use]
    fn snes_memory(&self, region: Memory) -> &[u8];

    /// Snapshot the attached Super FX execution state, if present.
    #[must_use]
    fn snes_gsu(&self) -> Option<&super::GsuScalars>;

    /// Physical Super FX instruction cache.
    #[must_use]
    fn snes_gsu_cache(&self) -> Option<&[u8]>;

    /// Peek the GSU's logical address space without acquiring the Game Pak bus.
    #[must_use]
    fn snes_gsu_peek(&self, address: u32) -> Option<u8>;

    /// Disassemble bytes using live prefixes at the executing PC.
    #[must_use]
    fn snes_gsu_disassemble_bytes(&self, pc: u32, bytes: &[u8]) -> Option<(u8, String)>;

    /// Disassemble a GSU address with the cache and prefetched instruction visible.
    #[must_use]
    fn snes_gsu_disassemble(&self, pc: u32) -> Option<(u8, [u8; 3], String)>;

    /// Side-effect-free snapshot of all 256 CGRAM entries as 15-bit BGR555 words.
    #[must_use]
    fn snes_palette_bgr555(&self) -> [u16; 256];

    /// Side-effect-free host RGB8 palette using the versioned integer LUT at `brightness`.
    #[must_use]
    fn snes_palette_rgb8(&self, brightness: u8) -> [[u8; 3]; 256];

    /// Side-effect-free 8×8 2bpp tile decode from VRAM.
    #[must_use]
    fn snes_tile_2bpp(&self, word_base: u16, tile: u16) -> [[u8; 8]; 8];

    /// Side-effect-free 8×8 4bpp tile decode from VRAM.
    #[must_use]
    fn snes_tile_4bpp(&self, word_base: u16, tile: u16) -> [[u8; 8]; 8];

    /// Side-effect-free 8×8 8bpp tile decode from VRAM.
    #[must_use]
    fn snes_tile_8bpp(&self, word_base: u16, tile: u16) -> [[u8; 8]; 8];

    /// Side-effect-free 8×8 Mode 7 tile decode from VRAM.
    #[must_use]
    fn snes_mode7_tile(&self, tile: u8) -> [[u8; 8]; 8];

    /// Side-effect-free BG layer configuration view (`bg` in `0..4`).
    #[must_use]
    fn snes_bg_layer(&self, bg: usize) -> Option<BgLayerView>;

    /// Side-effect-free BG tilemap entry view at `(tile_x, tile_y)`.
    #[must_use]
    fn snes_tilemap_entry(&self, bg: usize, tile_x: u8, tile_y: u8) -> Option<TilemapEntry>;

    /// Side-effect-free OAM sprite entry view (`index` in `0..128`).
    #[must_use]
    fn snes_sprite_entry(&self, index: u8) -> Option<SpriteEntryView>;

    /// Side-effect-free snapshot of evaluated OBJ indices and overflow flags.
    #[must_use]
    fn snes_evaluated_sprites(&self) -> EvaluatedSpritesView;

    /// Side-effect-free summary of core S-PPU registers and raster beam counters.
    #[must_use]
    fn snes_ppu_state(&self) -> PpuStateView;

    /// Side-effect-free tilemap geometry for BG `bg` (`0..4`) in the active `BGMODE`.
    #[must_use]
    fn snes_tilemap_geometry(&self, bg: usize) -> Option<TilemapGeometry>;

    /// Side-effect-free Mode 7 128×128 tilemap entry `(tile_x, tile_y)`.
    #[must_use]
    fn snes_mode7_tilemap_entry(&self, tile_x: u8, tile_y: u8) -> Option<u8>;

    /// Side-effect-free Mode 7 affine matrix, center, scroll, and `M7SEL` snapshot.
    #[must_use]
    fn snes_mode7_view(&self) -> Mode7View;

    /// Side-effect-free Window 1/2 bounds, mask logic, and color-math snapshot.
    #[must_use]
    fn snes_window_view(&self) -> WindowView;

    /// Side-effect-free evaluation of window target `target` (`0..6`) at column `x`.
    #[must_use]
    fn snes_window_active(&self, target: usize, x: u8) -> bool;

    /// Presentation-only scanline render applying `mask` to main/sub layer visibility
    /// without altering emulation state, savestates, or canonical `VID2` output.
    fn snes_render_masked_line(
        &self,
        line_y: u16,
        mask: LayerMask,
        out_row: &mut [[u8; 3]; SNES_PRESENT_WIDTH],
    );

    /// Schedule an autonomous external beam latch at scanline `v`, master clock `h_clock`.
    #[must_use]
    fn snes_schedule_external_latch(&mut self, v: u16, h_clock: u16) -> bool;

    #[must_use]
    fn snes_spc_registers(&self) -> SpcRegisters;

    #[must_use]
    fn snes_spc_pc(&self) -> u16;

    #[must_use]
    fn snes_spc_halted(&self) -> Option<SpcHalt>;

    #[must_use]
    fn snes_spc_at_instruction_start(&self) -> bool;

    #[must_use]
    fn snes_spc_ipl_enabled(&self) -> bool;

    /// Peek the SPC700 logical bus, including the active IPL overlay.
    #[must_use]
    fn snes_spc_peek(&self, address: u16) -> u8;

    /// Side-effect-free register view. The hardware mirrors the low 128 bytes.
    #[must_use]
    fn snes_dsp_peek(&self, address: u8) -> u8;

    /// Latest native voice, echo and stereo taps captured together at T27.
    #[must_use]
    fn snes_apu_stems(&self) -> top_sdsp::SampleStems;

    #[must_use]
    fn snes_spc_disassemble_bytes(
        &self,
        address: u16,
        bytes: &[u8],
    ) -> Option<(u8, alloc::string::String)>;

    #[must_use]
    fn snes_beam(&self) -> Beam;

    /// Decode from this cut using the live E/M/X widths. Instruction bytes
    /// wrap within the program bank, even for an off-PC listing.
    #[must_use]
    fn snes_disassemble(&self, address: u32) -> Option<(disassemble::Instruction, [u8; 4])>;

    /// Decode at a 24-bit address using explicit [`disassemble::WidthFlags`].
    /// Instruction bytes wrap within the program bank without side effects.
    #[must_use]
    fn snes_disassemble_with_flags(
        &self,
        address: u32,
        flags: disassemble::WidthFlags,
    ) -> Option<(disassemble::Instruction, [u8; 4])>;

    /// Atomically apply validated physical memory writes through the `MemBlock`
    /// write barrier, bumping `debug_epoch` once when at least one byte changes.
    ///
    /// # Errors
    /// Refuses provisional cuts, ROM writes, absent SRAM, or out-of-range offsets
    /// before modifying any storage.
    fn snes_debug_write_memory(
        &mut self,
        writes: &[SnesMemoryWrite],
    ) -> Result<Vec<SnesMemoryChange>, SnesMutationError>;

    /// Atomically replace S-CPU architectural registers at an instruction start.
    /// Returns `Ok(true)` when state changed (bumping `debug_epoch` once) or
    /// `Ok(false)` for a post-normalization no-op.
    ///
    /// # Errors
    /// Refuses provisional cuts, mid-instruction positions, reset-pending cuts,
    /// or `PC` changes while `STP`-dormant.
    fn snes_debug_set_cpu_registers(&mut self, regs: Registers) -> Result<bool, SnesMutationError>;

    /// Atomically replace SPC700 architectural registers at an instruction boundary.
    /// Returns `Ok(true)` when state changed (bumping `debug_epoch` once) or
    /// `Ok(false)` for a no-op.
    ///
    /// # Errors
    /// Refuses provisional cuts, mid-instruction positions, `PC` changes while
    /// halted (`SLEEP`/`STOP`), or cuts whose wait-state phase would become invalid.
    fn snes_debug_set_spc_registers(
        &mut self,
        regs: SpcRegisters,
    ) -> Result<bool, SnesMutationError>;

    /// Apply one debugger register transaction spanning either or both CPUs.
    ///
    /// # Errors
    /// Refuses the transaction if either register replacement cannot be applied
    /// at this cut. Successful changes share a single debug epoch.
    fn snes_debug_set_registers(
        &mut self,
        cpu: Option<Registers>,
        spc: Option<SpcRegisters>,
    ) -> Result<bool, SnesMutationError>;

    /// Physical WRAM byte selected by the $2180 data port at this cut.
    #[must_use]
    fn snes_wram_port_offset(&self) -> u32;

    /// Whether an LLE NEC DSP (`uPD7725` / `uPD96050`) is attached to the cartridge.
    #[must_use]
    fn snes_has_nec_dsp(&self) -> bool;

    /// Resolved boot identity of the attached NEC DSP, if present.
    #[must_use]
    fn snes_nec_boot_identity(&self) -> Option<NecBootIdentity>;

    /// Attached NEC DSP silicon revision, if present.
    #[must_use]
    fn snes_nec_chip(&self) -> Option<NecChip>;

    /// Attached NEC DSP core geometry (`Upd7725` or `Upd96050`), if present.
    #[must_use]
    fn snes_nec_variant(&self) -> Option<NecVariant>;

    /// Architectural register snapshot of the attached NEC DSP, if present.
    #[must_use]
    fn snes_nec_registers(&self) -> Option<NecRegisters>;

    /// Current word PC of the attached NEC DSP, if present.
    #[must_use]
    fn snes_nec_pc(&self) -> Option<u16>;

    /// Retired instruction count in the current timing epoch for the attached NEC DSP.
    #[must_use]
    fn snes_nec_retired(&self) -> Option<u64>;

    /// Canonical packed little-endian program ROM bytes (`3` bytes/word) of the NEC DSP.
    #[must_use]
    fn snes_nec_prog_rom(&self) -> Option<&[u8]>;

    /// Canonical packed little-endian data ROM bytes (`2` bytes/word) of the NEC DSP.
    #[must_use]
    fn snes_nec_data_rom(&self) -> Option<&[u8]>;

    /// Data RAM bytes (`2` bytes/word LE) of the NEC DSP (volatile DRAM for DSP-n,
    /// shared battery RAM for SETA ST010/ST011).
    #[must_use]
    fn snes_nec_dram(&self) -> Option<&[u8]>;

    /// Disassemble the 24-bit instruction word at `pc` in the attached NEC DSP program ROM.
    #[must_use]
    fn snes_nec_disassemble(&self, pc: u16) -> Option<(u32, String)>;

    /// Disassemble 3 canonical little-endian instruction bytes for the attached NEC DSP.
    #[must_use]
    fn snes_nec_disassemble_bytes(&self, pc: u16, bytes: &[u8]) -> Option<String>;

    /// Whether the cartridge has an ST018 coprocessor.
    #[must_use]
    fn snes_has_st018(&self) -> bool;

    /// `ARMv3` register and processor status snapshot.
    #[must_use]
    fn snes_st018_registers(&self) -> Option<super::St018Registers>;

    /// Current logical ARM instruction address.
    #[must_use]
    fn snes_st018_pc(&self) -> Option<u32>;

    /// Physical ST018 program ROM.
    #[must_use]
    fn snes_st018_program_rom(&self) -> Option<&[u8]>;

    /// Physical ST018 data ROM.
    #[must_use]
    fn snes_st018_data_rom(&self) -> Option<&[u8]>;

    /// Physical ST018 volatile work RAM.
    #[must_use]
    fn snes_st018_ram(&self) -> Option<&[u8]>;

    /// Read one ST018 logical byte without affecting the mailbox or clock.
    #[must_use]
    fn snes_st018_peek(&self, address: u32) -> Option<u8>;

    /// Decode one aligned ST018 `ARMv3` instruction.
    #[must_use]
    fn snes_st018_disassemble(&self, address: u32) -> Option<super::St018Instruction>;

    /// Decode four little-endian bytes as an ST018 `ARMv3` instruction.
    #[must_use]
    fn snes_st018_disassemble_bytes(
        &self,
        address: u32,
        bytes: &[u8],
    ) -> Option<super::St018Instruction>;

    /// Whether an LLE Capcom Cx4 (`HG51B169`) is attached to the cartridge.
    #[must_use]
    fn snes_has_cx4(&self) -> bool;

    /// Resolved boot identity of the attached Cx4, if present.
    #[must_use]
    fn snes_cx4_boot_identity(&self) -> Option<Cx4BootIdentity>;

    /// Architectural register snapshot of the attached Cx4, if present.
    #[must_use]
    fn snes_cx4_registers(&self) -> Option<Cx4Registers>;

    /// Current 23-bit logical word PC `((pb & 0x7FFF) << 8) | pc` of the attached Cx4.
    #[must_use]
    fn snes_cx4_pc(&self) -> Option<u32>;

    /// Oscillator cycles elapsed in the current timing epoch for the attached Cx4.
    #[must_use]
    fn snes_cx4_cycles(&self) -> Option<u64>;

    /// 3 KiB shared volatile data RAM bytes of the attached Cx4.
    #[must_use]
    fn snes_cx4_ram(&self) -> Option<&[u8]>;

    /// 1 KiB (`2 × 256` little-endian words) program cache RAM bytes of the attached Cx4.
    #[must_use]
    fn snes_cx4_pram(&self) -> Option<&[u8]>;

    /// 3 KiB canonical little-endian internal data ROM bytes of the attached Cx4.
    #[must_use]
    fn snes_cx4_data_rom(&self) -> Option<&[u8]>;

    /// Disassemble one 16-bit instruction word at 23-bit logical PC `pc` for the attached Cx4.
    #[must_use]
    fn snes_cx4_disassemble(&self, pc: u32) -> Option<(u16, String)>;

    /// Disassemble 2 little-endian instruction bytes for the attached Cx4.
    #[must_use]
    fn snes_cx4_disassemble_bytes(&self, bytes: &[u8]) -> Option<String>;

    /// Whether an FXPAK revision 2 MSU-1 cartridge device is attached.
    #[must_use]
    fn snes_has_msu1(&self) -> bool;

    /// Immutable manifest of the attached MSU-1 pack, if present.
    #[must_use]
    fn snes_msu1_manifest(&self) -> Option<&Msu1Manifest>;

    /// Side-effect-free snapshot of the attached MSU-1 scalar state, if present.
    #[must_use]
    fn snes_msu1_state(&self) -> Option<Msu1Scalars>;

    /// Whether a Satellaview (BS-X) offline composition is mounted.
    #[must_use]
    fn snes_has_bsx(&self) -> bool;

    /// Resolved boot identity of the attached BS-X composition, if present.
    #[must_use]
    fn snes_bsx_boot_identity(&self) -> Option<BsxBootIdentity>;

    /// Broadcast-dependence classification of the mounted BS-X Memory Pack.
    #[must_use]
    fn snes_bsx_broadcast_status(&self) -> Option<BsxBroadcastStatus>;

    /// Live BS-X MCC, flash command, and receiver scalar state, if present.
    #[must_use]
    fn snes_bsx_scalars(&self) -> Option<&BsxScalars>;

    /// Physical 512 KiB BS-X PSRAM bytes, if present.
    #[must_use]
    fn snes_bsx_psram(&self) -> Option<&[u8]>;

    /// Physical BS-X Memory Pack bytes (Type 1 flash or mask ROM; `None` if empty).
    #[must_use]
    fn snes_bsx_flash(&self) -> Option<&[u8]>;

    /// Writable 1 MiB Type 1 flash bytes for durable pack save export (`None` for empty or mask ROM).
    #[must_use]
    fn snes_bsx_flash_writable(&self) -> Option<&[u8]>;

    /// Battery-backed 32 KiB BS-X town SRAM bytes, if present.
    #[must_use]
    fn snes_bsx_town_sram(&self) -> Option<&[u8]>;

    /// Whether a Bandai Sufami Turbo (`PT-923`) composition is mounted.
    #[must_use]
    fn snes_has_sufami_turbo(&self) -> bool;

    /// Resolved boot identity of the attached Sufami Turbo composition, if present.
    #[must_use]
    fn snes_sufami_boot_identity(&self) -> Option<SufamiBootIdentity>;

    /// Live Sufami Turbo scalar state, if present.
    #[must_use]
    fn snes_sufami_scalars(&self) -> Option<&SufamiTurboScalars>;

    /// Populated mini-cartridge ROM bytes for Sufami Turbo `slot` (`None` if empty).
    #[must_use]
    fn snes_sufami_slot_rom(&self, slot: SufamiSlotId) -> Option<&[u8]>;

    /// Durable mini-cartridge SRAM bytes for Sufami Turbo `slot` (`None` if empty or battery-less).
    #[must_use]
    fn snes_sufami_slot_sram(&self, slot: SufamiSlotId) -> Option<&[u8]>;

    /// Whether a Catapult SNES XBAND pass-through cartridge is mounted.
    #[must_use]
    fn snes_has_xband(&self) -> bool;

    /// Resolved boot identity of the attached SNES XBAND cartridge, if present.
    #[must_use]
    fn snes_xband_boot_identity(&self) -> Option<XbandBootIdentity>;

    /// Side-effect-free snapshot of the attached SNES XBAND scalar state.
    #[must_use]
    fn snes_xband_scalars(&self) -> Option<&XbandScalars>;

    /// Immutable program ROM bytes of the attached SNES XBAND cartridge.
    #[must_use]
    fn snes_xband_rom(&self) -> Option<&[u8]>;

    /// Battery-backed 64 KiB SRAM bytes owned by the SNES XBAND cartridge
    /// (separate from [`Self::snes_sram`], which holds the fitted game's SRAM).
    #[must_use]
    fn snes_xband_sram(&self) -> Option<&[u8]>;

    /// Whether HACK-0022 drove an offline Rockwell modem status read.
    #[must_use]
    fn snes_xband_offline_modem_fired(&self) -> bool;

    /// Whether a Super Game Boy / Super Game Boy 2 composition is mounted.
    #[must_use]
    fn snes_has_sgb(&self) -> bool;

    /// Resolved boot identity of the attached Super Game Boy composition, if present.
    #[must_use]
    fn snes_sgb_boot_identity(&self) -> Option<SgbBootIdentity>;

    /// Side-effect-free snapshot of live SNES SGB scalars (including embedded GB scalars).
    #[must_use]
    fn snes_sgb_scalars(&self) -> Option<SgbScalars>;

    /// Active oscillator mapping for the mounted Super Game Boy, if present.
    #[must_use]
    fn snes_sgb_clock(&self) -> Option<SgbClock>;

    /// Exclusive cut of the embedded Game Boy in the GB reference domain (`2^24 Hz`).
    #[must_use]
    fn snes_sgb_gb_cut(&self) -> Option<Time>;

    /// Exact timestamp of the next pending GB reference edge from the current cut.
    #[must_use]
    fn snes_sgb_next_edge(&self) -> Option<SgbStamp>;

    /// Volatile ICD2 4×320-byte active character-row buffer, if present.
    #[must_use]
    fn snes_sgb_row_buffer(&self) -> Option<&[u8]>;

    /// Architectural SM83 registers of the embedded Game Boy CPU, if present.
    #[must_use]
    fn snes_sgb_sm83_registers(&self) -> Option<Sm83Registers>;

    /// Interrupt master enable flag of the embedded Game Boy CPU, if present.
    #[must_use]
    fn snes_sgb_sm83_ime(&self) -> Option<bool>;

    /// Current 16-bit PC of the embedded Game Boy CPU, if present.
    #[must_use]
    fn snes_sgb_sm83_pc(&self) -> Option<u16>;

    /// Side-effect-free peek of the embedded Game Boy 16-bit logical bus.
    #[must_use]
    fn snes_sgb_peek_bus(&self, addr: u16) -> Option<u8>;

    /// Child Game Boy cartridge ROM bytes, if present.
    #[must_use]
    fn snes_sgb_rom(&self) -> Option<&[u8]>;

    /// Child Game Boy WRAM bytes (8 KiB), if present.
    #[must_use]
    fn snes_sgb_wram(&self) -> Option<&[u8]>;

    /// Child Game Boy HRAM bytes (127 bytes), if present.
    #[must_use]
    fn snes_sgb_hram(&self) -> Option<&[u8]>;

    /// Child Game Boy VRAM bytes (8 KiB), if present.
    #[must_use]
    fn snes_sgb_vram(&self) -> Option<&[u8]>;

    /// Child Game Boy OAM bytes (160 bytes), if present.
    #[must_use]
    fn snes_sgb_oam(&self) -> Option<&[u8]>;

    /// Embedded Game Boy cartridge interface for durable save codecs, if present.
    #[must_use]
    fn snes_sgb_cart(&self) -> Option<&crate::gb::GbCart>;

    /// Seed mapper-specific durable Game Boy cartridge storage at the initial cold cut.
    ///
    /// # Errors
    /// Rejects missing SGB hardware, non-initial or provisional cuts, or invalid durable data.
    fn snes_sgb_import_durable(
        &mut self,
        data: &[u8],
    ) -> Result<crate::gb::DurableImport, crate::gb::CartError>;

    /// Set the clock of the embedded Game Boy cartridge to a date at the initial cut, if it has dates.
    ///
    /// # Errors
    /// Rejects missing SGB hardware and non-initial or provisional cuts.
    fn snes_sgb_set_rtc_date(
        &mut self,
        date: top_time::civil::CivilTime,
    ) -> Result<(), crate::gb::CartError>;

    /// Advance the embedded Game Boy cartridge RTC by a normalized offline delta at the initial cut.
    ///
    /// # Errors
    /// Rejects missing SGB hardware, non-initial or provisional cuts, or cartridges without an RTC.
    fn snes_sgb_advance_rtc_offline(
        &mut self,
        elapsed_seconds: u64,
    ) -> Result<(), crate::gb::CartError>;

    /// Forward confirmation from the durable save writer for the embedded GB cartridge.
    fn snes_sgb_confirm_saved(&mut self, generation: u64) -> bool;

    /// Optional child Game Boy cartridge RAM bytes (durable or volatile), if present.
    #[must_use]
    fn snes_sgb_cart_ram(&self) -> Option<&[u8]>;

    /// Peek all DMA and HDMA channels without a transfer or bus read.
    #[must_use]
    fn snes_dma_channels(&self) -> [DmaChannel; 8];

    /// Peek the 5A22 arithmetic and timer state without acknowledging interrupts.
    #[must_use]
    fn snes_cpu_io_view(&self) -> CpuIoView;

    /// Inspect the video port state without accessing the PPU bus.
    #[must_use]
    fn snes_ppu_latches(&self) -> PpuPortLatches;

    /// Inspect the live directional port latches and any queued late writes.
    #[must_use]
    fn snes_apu_ports(&self) -> ApuPorts;

    /// Inspect the DSP envelope and decode state for all eight voices.
    #[must_use]
    fn snes_voice_views(&self) -> [super::VoiceView; 8];

    /// Borrow the data required by an SPC v0.30 exporter.
    ///
    /// # Errors
    /// Refuses cuts outside the quiet window described in this module.
    fn snes_spc_snapshot(&self) -> Result<SpcSnapshot<'_>, SpcCaptureError>;
}

/// Controllers, light guns, the XBAND keyboard and cartridge cheat patches.
pub trait SnesInputExt: Sized {
    /// Set the live data on either standard controller port. Bits 15 to 0
    /// are in serial order. `None` disconnects the port.
    #[must_use]
    fn snes_pad(&mut self, port: usize, buttons: Option<u16>) -> bool;

    /// Inspect the live standard controller state on port `0` or `1`.
    #[must_use]
    fn snes_pad_state(&self, port: usize) -> Option<Option<u16>>;

    /// Select a controller attachment on port 0 or 1.
    #[must_use]
    fn snes_set_peripheral(&mut self, port: usize, kind: SnesPeripheral) -> bool;

    /// The current physical controller attachment.
    #[must_use]
    fn snes_peripheral(&self, port: usize) -> Option<SnesPeripheral>;

    /// Add raw motion and set button levels for the selected Mouse.
    #[must_use]
    fn snes_mouse(&mut self, port: usize, input: SnesMouseInput) -> bool;

    /// Update the Scope or Blue/Pink Justifier attached to Port 2.
    #[must_use]
    fn snes_gun(&mut self, secondary: bool, input: SnesGunInput) -> bool;

    /// Attach or detach the Port-2 Super Multitap (4 sub-ports, Players 2–5).
    fn snes_set_multitap(&mut self, enabled: bool);

    /// Whether the Port-2 Super Multitap is currently attached.
    #[must_use]
    fn snes_multitap_enabled(&self) -> bool;

    /// Set the live data on one of the four Port-2 Super Multitap sub-ports
    /// (`0..4` for Players 2–5). `None` disconnects that sub-port.
    #[must_use]
    fn snes_multitap_pad(&mut self, subport: usize, buttons: Option<u16>) -> bool;

    /// Inspect the live state of one Port-2 Super Multitap sub-port (`0..4`).
    #[must_use]
    fn snes_multitap_pad_state(&self, subport: usize) -> Option<Option<u16>>;

    /// Install session-side ROM cheat patches (Game Genie) on the cartridge
    /// read path. Never serialized into savestates.
    fn snes_set_cheats(&mut self, patches: top_cheats::Patches);

    /// Currently installed session-side cartridge ROM cheat patches.
    #[must_use]
    fn snes_cheats(&self) -> &top_cheats::Patches;

    /// Attach or detach the Controller Port 2 XBAND serial keyboard.
    ///
    /// Returns `false` if no XBAND cartridge is mounted. Attaching the keyboard
    /// detaches any Port-2 Super Multitap, resets Port-2 peripheral kind to
    /// [`SnesPeripheral::Pad`], and disconnects the Port-2 pad per `xband.rs` note 6.
    #[must_use]
    fn snes_set_xband_keyboard(&mut self, attached: bool) -> bool;

    /// Whether the Controller Port 2 XBAND serial keyboard is attached.
    #[must_use]
    fn snes_xband_keyboard_attached(&self) -> bool;

    /// Queue one raw scancode byte onto the Port 2 XBAND keyboard FIFO.
    #[must_use]
    fn snes_xband_keyboard_push_scancode(&mut self, byte: u8) -> bool;

    /// Queue a make transition (`[code]` or `[0xE0, code]`) on the Port 2 XBAND keyboard.
    #[must_use]
    fn snes_xband_keyboard_push_make(&mut self, code: u8, extended: bool) -> bool;

    /// Queue a break transition (`[0xF0, code]` or `[0xE0, 0xF0, code]`) on the Port 2 XBAND keyboard.
    #[must_use]
    fn snes_xband_keyboard_push_break(&mut self, code: u8, extended: bool) -> bool;

    /// Number of scancode bytes currently queued in the Port 2 XBAND keyboard FIFO.
    #[must_use]
    fn snes_xband_keyboard_queued(&self) -> usize;
}

/// Error for an edit offered while the machine is provisional.
fn refuse(_: StateError) -> SnesMutationError {
    SnesMutationError::Provisional
}

/// Apply an edit that reports whether it took effect, as one debug epoch.
/// A provisional machine refuses it.
pub(super) fn edit(system: &mut System<Snes>, op: impl FnOnce(&mut Machine) -> bool) -> bool {
    system
        .access(&KEY)
        .edit_with(
            |_| (),
            |m| {
                let changed = op(m);
                Ok((changed, changed))
            },
        )
        .unwrap_or(false)
}

fn at_instruction_start(m: &Machine) -> bool {
    let state = &m.state;
    if state.cpu.at_instruction_boundary() {
        return true;
    }
    state.cycle.is_some_and(|cycle| {
        cycle.pins.kind == CycleKind::ValidProgramFetch && cycle.clocks_to_strobe() > 0
    })
}

fn set_cpu_registers(m: &mut Machine, regs: Registers) -> Result<bool, SnesMutationError> {
    let state = &m.state;
    if state.cpu.reset_pending() || state.master < state.startup || !at_instruction_start(m) {
        return Err(SnesMutationError::Unavailable);
    }
    let cur = state.cpu.registers();
    let next = regs.normalized();
    if state.cpu.dormant() == Dormant::Stopped && (next.k != cur.k || next.pc != cur.pc) {
        return Err(SnesMutationError::Unavailable);
    }
    if next == cur {
        return Ok(false);
    }
    let state = &mut m.state;
    let has_pending_fetch = state.cycle.is_some();
    if let Some(proposal) = state.cpu.debug_set_registers(next, has_pending_fetch)
        && let Some(cycle) = &mut state.cycle
    {
        cycle.retarget(proposal, state.fastrom);
    }
    Ok(true)
}

fn set_spc_registers(m: &mut Machine, regs: SpcRegisters) -> Result<bool, SnesMutationError> {
    if !m.apu.smp.cpu().instruction_boundary() {
        return Err(SnesMutationError::Unavailable);
    }
    let cur = m.apu.smp.cpu().registers();
    if m.apu.smp.cpu().halted().is_some() && regs.pc != cur.pc {
        return Err(SnesMutationError::Unavailable);
    }
    if regs == cur {
        return Ok(false);
    }
    let prev_smp = m.apu.smp.state();
    if !m.apu.smp.cpu_mut().debug_set_registers(regs) {
        return Err(SnesMutationError::Unavailable);
    }
    let candidate = m.apu.smp.state();
    if !m.state.apu_phase.valid(candidate, m.apu.dsp, m.state.apu) {
        m.apu.smp.load_state(prev_smp);
        return Err(SnesMutationError::Unavailable);
    }
    Ok(true)
}

impl SnesDebugExt for System<Snes> {
    fn snes_dma_channel(&self, channel: usize) -> Option<DmaChannel> {
        self.machine().state.dma.channel_view(channel)
    }

    fn snes_last_ppu_write(&self, register: u16) -> Option<RasterWrite> {
        self.machine().state.witness.last(register)
    }

    fn snes_dma_halted(&self) -> bool {
        self.machine().state.dma.phase == super::dma::Phase::Halt
    }

    fn snes_debug_epoch(&self) -> u64 {
        self.debug_epoch()
    }

    fn snes_registers(&self) -> Registers {
        self.machine().state.cpu.registers()
    }

    fn snes_dormant(&self) -> Dormant {
        self.machine().state.cpu.dormant()
    }

    fn snes_at_instruction_start(&self) -> bool {
        at_instruction_start(self.machine())
    }

    fn snes_pc(&self) -> u32 {
        let state = &self.machine().state;
        if state.instruction_active {
            state.cpu.instruction_address()
        } else {
            let regs = state.cpu.registers();
            program_address(regs.k, regs.pc)
        }
    }

    fn snes_disassemble_bytes(
        &self,
        address: u32,
        bytes: &[u8],
    ) -> Option<disassemble::Instruction> {
        self.snes_disassemble_bytes_with_flags(
            address,
            bytes,
            disassemble::WidthFlags::from_registers(self.snes_registers()),
        )
    }

    fn snes_disassemble_bytes_with_flags(
        &self,
        address: u32,
        bytes: &[u8],
        flags: disassemble::WidthFlags,
    ) -> Option<disassemble::Instruction> {
        if bytes.is_empty() || address > 0xff_ffff {
            return None;
        }
        let [lo, hi, bank, _] = address.to_le_bytes();
        let mut op = [0; 4];
        for (target, byte) in op.iter_mut().zip(bytes) {
            *target = *byte;
        }
        let instruction =
            disassemble::decode_with_flags(op, u16::from_le_bytes([lo, hi]), bank, flags);
        (bytes.len() >= usize::from(instruction.byte_len())).then_some(instruction)
    }

    fn snes_peek(&self, address: u32) -> Option<u8> {
        (address <= 0xff_ffff).then(|| self.machine().peek(address))
    }

    fn snes_address_map(&self) -> SnesAddressMap {
        let cart = &self.machine().cart;
        SnesAddressMap {
            mapper: cart.mapper,
            nec_bus: cart.nec_bus,
            rom_len: cart.rom.len(),
            sram_len: cart.sram.len(),
            misc: self.machine().state.misc.as_ref().map(MiscScalars::mapping),
            sa1: self.machine().state.sa1.as_ref().map(Sa1Scalars::host_map),
            bsx: self
                .machine()
                .bsx
                .as_ref()
                .zip(self.machine().state.bsx.as_ref())
                .map(|(bsx, scalars)| bsx.address_map(scalars, cart.rom.len())),
            sufami_turbo: self
                .machine()
                .sufami_turbo
                .as_ref()
                .map(|st| st.address_map(cart.rom.len())),
            xband: self
                .machine()
                .xband
                .as_ref()
                .zip(self.machine().state.xband.as_ref())
                .map(|(xband, scalars)| xband.address_map(scalars)),
        }
    }

    fn snes_sa1_registers(&self) -> Option<Registers> {
        self.machine().state.sa1.as_ref().map(Sa1Scalars::registers)
    }

    fn snes_sa1_peek(&self, address: u32) -> Option<u8> {
        let m = &self.machine();
        let sa1 = m.state.sa1.as_ref()?;
        let iram = m.sa1_iram.as_ref()?;
        (address <= 0xff_ffff).then(|| sa1.peek(&m.cart, iram, address))
    }

    fn snes_sa1_iram(&self) -> Option<&[u8]> {
        self.machine()
            .sa1_iram
            .as_ref()
            .map(top_state::MemBlock::bytes)
    }

    fn snes_sa1_disassemble(&self, address: u32) -> Option<(disassemble::Instruction, [u8; 4])> {
        if address > 0xff_ffff {
            return None;
        }
        let m = &self.machine();
        let sa1 = m.state.sa1.as_ref()?;
        let iram = m.sa1_iram.as_ref()?;
        let [lo, hi, bank, _] = address.to_le_bytes();
        let pc = u16::from_le_bytes([lo, hi]);
        let bytes = [0, 1, 2, 3]
            .map(|i| sa1.peek(&m.cart, iram, program_address(bank, pc.wrapping_add(i))));
        let flags = disassemble::WidthFlags::from_registers(sa1.registers());
        Some((
            disassemble::decode_with_flags(bytes, pc, bank, flags),
            bytes,
        ))
    }

    fn snes_logical_target(&self, address: u32) -> Option<SnesLogicalTarget> {
        self.snes_address_map().logical_target(address)
    }

    fn snes_backing(&self, address: u32) -> Option<(Memory, usize)> {
        self.snes_address_map().backing(address)
    }

    fn snes_memory(&self, region: Memory) -> &[u8] {
        let m = &self.machine();
        match region {
            Memory::Wram => m.wram.bytes(),
            Memory::Sram => m.cart.sram.bytes(),
            Memory::Rom => &m.cart.rom,
            Memory::Aram => m.apu.smp.aram(),
            Memory::Vram => m.ppu_ram.vram(),
            Memory::Cgram => m.ppu_ram.cgram(),
            Memory::Oam => m.ppu_ram.oam(),
        }
    }

    fn snes_gsu(&self) -> Option<&super::GsuScalars> {
        self.machine().state.gsu.as_ref()
    }

    fn snes_gsu_cache(&self) -> Option<&[u8]> {
        Some(self.machine().cart.gsu.as_ref()?.cache.bytes())
    }

    fn snes_gsu_peek(&self, address: u32) -> Option<u8> {
        if address > 0x7f_ffff {
            return None;
        }
        Some(
            self.snes_gsu()?
                .logical_byte(&self.machine().cart.gsu_bus()?, address),
        )
    }

    fn snes_gsu_disassemble_bytes(&self, pc: u32, bytes: &[u8]) -> Option<(u8, String)> {
        let gsu = self.snes_gsu()?;
        let mut text = String::new();
        let status = if pc == gsu.pc() { gsu.status() } else { 0 };
        let len = top_gsu::disassemble(&mut text, bytes, status).ok()??;
        Some((len, text))
    }

    fn snes_gsu_disassemble(&self, pc: u32) -> Option<(u8, [u8; 3], String)> {
        if pc > 0x7f_ffff {
            return None;
        }
        let gsu = self.snes_gsu()?;
        let bus = self.machine().cart.gsu_bus()?;
        let bytes = [0, 1, 2].map(|index| gsu.instruction_byte(&bus, pc, index));
        let (len, text) = self.snes_gsu_disassemble_bytes(pc, &bytes)?;
        Some((len, bytes, text))
    }

    fn snes_palette_bgr555(&self) -> [u16; 256] {
        top_sppu::palette_bgr555(self.machine().ppu_ram.cgram())
    }

    fn snes_palette_rgb8(&self, brightness: u8) -> [[u8; 3]; 256] {
        top_sppu::palette_rgb8(self.machine().ppu_ram.cgram(), brightness)
    }

    fn snes_tile_2bpp(&self, word_base: u16, tile: u16) -> [[u8; 8]; 8] {
        top_sppu::decode_tile_2bpp(self.machine().ppu_ram.vram(), word_base, tile)
    }

    fn snes_tile_4bpp(&self, word_base: u16, tile: u16) -> [[u8; 8]; 8] {
        top_sppu::decode_tile_4bpp(self.machine().ppu_ram.vram(), word_base, tile)
    }

    fn snes_tile_8bpp(&self, word_base: u16, tile: u16) -> [[u8; 8]; 8] {
        top_sppu::decode_tile_8bpp(self.machine().ppu_ram.vram(), word_base, tile)
    }

    fn snes_mode7_tile(&self, tile: u8) -> [[u8; 8]; 8] {
        top_sppu::decode_mode7_tile(self.machine().ppu_ram.vram(), tile)
    }

    fn snes_bg_layer(&self, bg: usize) -> Option<BgLayerView> {
        self.machine().state.ppu.bg_layer(bg)
    }

    fn snes_tilemap_entry(&self, bg: usize, tile_x: u8, tile_y: u8) -> Option<TilemapEntry> {
        self.machine()
            .state
            .ppu
            .tilemap_entry(&self.machine().ppu_ram, bg, tile_x, tile_y)
    }

    fn snes_sprite_entry(&self, index: u8) -> Option<SpriteEntryView> {
        self.machine()
            .state
            .ppu
            .sprite_entry(&self.machine().ppu_ram, index)
    }

    fn snes_evaluated_sprites(&self) -> EvaluatedSpritesView {
        self.machine().state.ppu.evaluated_sprites()
    }

    fn snes_ppu_state(&self) -> PpuStateView {
        self.machine()
            .state
            .ppu
            .state_view(self.machine().state.raster.inner())
    }

    fn snes_tilemap_geometry(&self, bg: usize) -> Option<TilemapGeometry> {
        self.machine()
            .state
            .ppu
            .tilemap_geometry(self.machine().state.raster.inner(), bg)
    }

    fn snes_mode7_tilemap_entry(&self, tile_x: u8, tile_y: u8) -> Option<u8> {
        self.machine()
            .state
            .ppu
            .mode7_tilemap_entry(&self.machine().ppu_ram, tile_x, tile_y)
    }

    fn snes_mode7_view(&self) -> Mode7View {
        self.machine()
            .state
            .ppu
            .mode7_view(self.machine().state.raster.inner())
    }

    fn snes_window_view(&self) -> WindowView {
        self.machine().state.ppu.window_view()
    }

    fn snes_window_active(&self, target: usize, x: u8) -> bool {
        self.machine().state.ppu.window_eval(target, x)
    }

    fn snes_render_masked_line(
        &self,
        line_y: u16,
        mask: LayerMask,
        out_row: &mut [[u8; 3]; SNES_PRESENT_WIDTH],
    ) {
        top_sppu::render_presentation_line_rgb8(
            &self.machine().state.ppu,
            self.machine().state.raster.inner(),
            &self.machine().ppu_ram,
            line_y,
            mask,
            out_row,
        );
    }

    fn snes_schedule_external_latch(&mut self, v: u16, h_clock: u16) -> bool {
        edit(self, |m| m.state.ppu.schedule_external_latch(v, h_clock))
    }

    fn snes_spc_registers(&self) -> SpcRegisters {
        self.machine().apu.smp.cpu().registers()
    }

    fn snes_spc_pc(&self) -> u16 {
        self.machine().apu.smp.cpu().instruction_address()
    }

    fn snes_spc_halted(&self) -> Option<SpcHalt> {
        self.machine().apu.smp.cpu().halted()
    }

    fn snes_spc_at_instruction_start(&self) -> bool {
        self.machine().apu.smp.cpu().instruction_boundary()
    }

    fn snes_spc_ipl_enabled(&self) -> bool {
        self.machine().apu.smp.ipl_enabled()
    }

    fn snes_spc_peek(&self, address: u16) -> u8 {
        self.machine().apu.peek(address)
    }

    fn snes_dsp_peek(&self, address: u8) -> u8 {
        self.machine().apu.dsp.peek_register(address)
    }

    fn snes_apu_stems(&self) -> top_sdsp::SampleStems {
        self.machine().state.apu_phase.stems()
    }

    fn snes_spc_disassemble_bytes(
        &self,
        address: u16,
        bytes: &[u8],
    ) -> Option<(u8, alloc::string::String)> {
        top_spc700::disassemble::decode(address, bytes)
    }

    fn snes_beam(&self) -> Beam {
        let raster = self.machine().state.raster;
        Beam {
            frame: raster.frame,
            v: raster.v,
            h: raster.dot(),
            master_clock: raster.h,
            field: raster.field,
        }
    }

    fn snes_disassemble(&self, address: u32) -> Option<(disassemble::Instruction, [u8; 4])> {
        self.snes_disassemble_with_flags(
            address,
            disassemble::WidthFlags::from_registers(self.snes_registers()),
        )
    }

    fn snes_disassemble_with_flags(
        &self,
        address: u32,
        flags: disassemble::WidthFlags,
    ) -> Option<(disassemble::Instruction, [u8; 4])> {
        if address > 0xff_ffff {
            return None;
        }
        let [lo, hi, bank, _] = address.to_le_bytes();
        let pc = u16::from_le_bytes([lo, hi]);
        let bytes = [0, 1, 2, 3].map(|i| {
            self.machine()
                .peek(program_address(bank, pc.wrapping_add(i)))
        });
        Some((
            disassemble::decode_with_flags(bytes, pc, bank, flags),
            bytes,
        ))
    }

    fn snes_debug_write_memory(
        &mut self,
        writes: &[SnesMemoryWrite],
    ) -> Result<Vec<SnesMemoryChange>, SnesMutationError> {
        self.access(&KEY).edit_with(refuse, |m| {
            for write in writes {
                let len = match write.region {
                    Memory::Rom => return Err(SnesMutationError::Refused),
                    Memory::Wram => m.wram.len(),
                    Memory::Sram => {
                        let len = m.cart.sram.len();
                        if len == 0 {
                            return Err(SnesMutationError::Unavailable);
                        }
                        len
                    }
                    Memory::Aram => m.apu.smp.storage().len(),
                    Memory::Vram => m.ppu_ram.vram_block().len(),
                    Memory::Cgram => m.ppu_ram.cgram_block().len(),
                    Memory::Oam => m.ppu_ram.oam_block().len(),
                };
                let end = write
                    .offset
                    .checked_add(write.bytes.len())
                    .ok_or(SnesMutationError::InvalidTarget)?;
                if end > len {
                    return Err(SnesMutationError::InvalidTarget);
                }
            }
            let mut changes = Vec::new();
            for write in writes {
                if write.bytes.is_empty() {
                    continue;
                }
                let end = write.offset + write.bytes.len();
                let block = match write.region {
                    Memory::Wram => &mut m.wram,
                    Memory::Sram => &mut m.cart.sram,
                    Memory::Aram => m.apu.smp.storage_mut(),
                    Memory::Vram => m.ppu_ram.vram_block_mut(),
                    Memory::Cgram => m.ppu_ram.cgram_block_mut(),
                    Memory::Oam => m.ppu_ram.oam_block_mut(),
                    Memory::Rom => unreachable!("ROM writes refused in validation"),
                };
                let Some(current) = block.bytes().get(write.offset..end) else {
                    return Err(SnesMutationError::InvalidTarget);
                };
                if current == write.bytes.as_slice() {
                    continue;
                }
                let before = current.to_vec();
                let wrote = block.write(write.offset, &write.bytes);
                debug_assert!(wrote);
                changes.push(SnesMemoryChange {
                    region: write.region,
                    offset: write.offset,
                    before,
                    after: write.bytes.clone(),
                });
            }
            let wrote_any = !changes.is_empty();
            Ok((changes, wrote_any))
        })
    }

    fn snes_debug_set_cpu_registers(&mut self, regs: Registers) -> Result<bool, SnesMutationError> {
        self.access(&KEY)
            .edit_with(refuse, |m| set_cpu_registers(m, regs).map(|set| (set, set)))
    }

    fn snes_debug_set_spc_registers(
        &mut self,
        regs: SpcRegisters,
    ) -> Result<bool, SnesMutationError> {
        self.access(&KEY)
            .edit_with(refuse, |m| set_spc_registers(m, regs).map(|set| (set, set)))
    }

    fn snes_debug_set_registers(
        &mut self,
        cpu: Option<Registers>,
        spc: Option<SpcRegisters>,
    ) -> Result<bool, SnesMutationError> {
        self.access(&KEY).edit_with(refuse, |m| {
            let old_smp = m.apu.smp.state();
            let spc_changed = match spc {
                Some(regs) => set_spc_registers(m, regs)?,
                None => false,
            };
            let cpu_changed = match cpu.map(|regs| set_cpu_registers(m, regs)).transpose() {
                Ok(changed) => changed.unwrap_or(false),
                Err(error) => {
                    if spc_changed {
                        m.apu.smp.load_state(old_smp);
                    }
                    return Err(error);
                }
            };
            let changed = cpu_changed || spc_changed;
            Ok((changed, changed))
        })
    }

    fn snes_wram_port_offset(&self) -> u32 {
        self.machine().state.wram_addr
    }

    fn snes_has_nec_dsp(&self) -> bool {
        self.machine().nec_dsp.is_some()
    }

    fn snes_nec_boot_identity(&self) -> Option<NecBootIdentity> {
        self.machine().nec_dsp.as_ref().map(NecDsp::identity)
    }

    fn snes_nec_chip(&self) -> Option<NecChip> {
        self.snes_nec_boot_identity().map(|id| id.chip)
    }

    fn snes_nec_variant(&self) -> Option<NecVariant> {
        self.machine().nec_dsp.as_ref().map(NecDsp::variant)
    }

    fn snes_nec_registers(&self) -> Option<NecRegisters> {
        self.machine().state.nec_dsp.map(|nec| nec.core.registers())
    }

    fn snes_nec_pc(&self) -> Option<u16> {
        self.machine().state.nec_dsp.map(|nec| nec.core.pc)
    }

    fn snes_nec_retired(&self) -> Option<u64> {
        self.machine().state.nec_dsp.map(|nec| nec.retired)
    }

    fn snes_nec_prog_rom(&self) -> Option<&[u8]> {
        self.machine().nec_dsp.as_ref().map(NecDsp::prog_bytes)
    }

    fn snes_nec_data_rom(&self) -> Option<&[u8]> {
        self.machine().nec_dsp.as_ref().map(NecDsp::data_bytes)
    }

    fn snes_nec_dram(&self) -> Option<&[u8]> {
        let m = &self.machine();
        m.nec_dsp.as_ref().map(|nec| nec.dram_bytes(&m.cart.sram))
    }

    fn snes_nec_disassemble(&self, pc: u16) -> Option<(u32, String)> {
        let nec = self.machine().nec_dsp.as_ref()?;
        let variant = nec.variant();
        let masked_pc = pc & variant.prog_mask();
        let word = nec.prog_word(masked_pc);
        Some((word, top_upd77c25::disassemble(variant, masked_pc, word)))
    }

    fn snes_nec_disassemble_bytes(&self, pc: u16, bytes: &[u8]) -> Option<String> {
        let variant = self.snes_nec_variant()?;
        top_upd77c25::disassemble_bytes(variant, pc, bytes)
    }

    fn snes_has_st018(&self) -> bool {
        self.machine().st018.is_some()
    }

    fn snes_st018_registers(&self) -> Option<super::St018Registers> {
        self.machine().state.st018.as_ref().map(|s| s.arm)
    }

    fn snes_st018_pc(&self) -> Option<u32> {
        self.machine().state.st018.as_ref()?.pc()
    }

    fn snes_st018_program_rom(&self) -> Option<&[u8]> {
        Some(&self.machine().st018.as_ref()?.program)
    }

    fn snes_st018_data_rom(&self) -> Option<&[u8]> {
        Some(&self.machine().st018.as_ref()?.data)
    }

    fn snes_st018_ram(&self) -> Option<&[u8]> {
        Some(self.machine().st018.as_ref()?.ram.bytes())
    }

    fn snes_st018_peek(&self, address: u32) -> Option<u8> {
        let m = &self.machine();
        let value = m
            .st018
            .as_ref()?
            .peek(m.state.st018.as_ref()?, address, top_arm::Size::Byte);
        u8::try_from(value).ok()
    }

    fn snes_st018_disassemble(&self, address: u32) -> Option<super::St018Instruction> {
        if address & 3 != 0 {
            return None;
        }
        let m = &self.machine();
        let s = m.state.st018.as_ref()?;
        let chip = m.st018.as_ref()?;
        let opcode = s
            .prefetched_opcode(address)
            .unwrap_or_else(|| chip.peek(s, address, top_arm::Size::Word));
        Some(super::St018Instruction { opcode, address })
    }

    fn snes_st018_disassemble_bytes(
        &self,
        address: u32,
        bytes: &[u8],
    ) -> Option<super::St018Instruction> {
        if !self.snes_has_st018() || address & 3 != 0 {
            return None;
        }
        let opcode = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?);
        Some(super::St018Instruction { opcode, address })
    }

    fn snes_has_cx4(&self) -> bool {
        self.machine().cx4.is_some()
    }

    fn snes_cx4_boot_identity(&self) -> Option<Cx4BootIdentity> {
        self.machine().cx4.as_ref().map(Cx4::identity)
    }

    fn snes_cx4_registers(&self) -> Option<Cx4Registers> {
        self.machine().state.cx4.map(|cx4| cx4.core.registers())
    }

    fn snes_cx4_pc(&self) -> Option<u32> {
        self.machine().state.cx4.map(|cx4| cx4.core.logical_pc())
    }

    fn snes_cx4_cycles(&self) -> Option<u64> {
        self.machine().state.cx4.map(|cx4| cx4.cycles)
    }

    fn snes_cx4_ram(&self) -> Option<&[u8]> {
        self.machine().cx4.as_ref().map(Cx4::ram_bytes)
    }

    fn snes_cx4_pram(&self) -> Option<&[u8]> {
        self.machine().cx4.as_ref().map(Cx4::pram_bytes)
    }

    fn snes_cx4_data_rom(&self) -> Option<&[u8]> {
        self.machine().cx4.as_ref().map(Cx4::data_bytes)
    }

    fn snes_cx4_disassemble(&self, pc: u32) -> Option<(u16, String)> {
        if pc > top_hg51b::MAX_LOGICAL_PC {
            return None;
        }
        let m = &self.machine();
        let cx4 = m.cx4.as_ref()?;
        let scalars = m.state.cx4.as_ref()?;
        let word = cx4.peek_instruction(&scalars.core, &m.cart.rom, pc);
        Some((word, top_hg51b::disassemble(word)))
    }

    fn snes_cx4_disassemble_bytes(&self, bytes: &[u8]) -> Option<String> {
        self.snes_has_cx4()
            .then(|| top_hg51b::disassemble_bytes(bytes))
            .flatten()
    }

    fn snes_has_msu1(&self) -> bool {
        self.machine().msu1.is_some()
    }

    fn snes_msu1_manifest(&self) -> Option<&Msu1Manifest> {
        self.machine().msu1.as_ref().map(Msu1Device::manifest)
    }

    fn snes_msu1_state(&self) -> Option<Msu1Scalars> {
        self.machine().state.msu1
    }

    fn snes_has_bsx(&self) -> bool {
        self.machine().bsx.is_some()
    }

    fn snes_bsx_boot_identity(&self) -> Option<BsxBootIdentity> {
        self.machine().bsx.as_ref().map(|bsx| bsx.identity)
    }

    fn snes_bsx_broadcast_status(&self) -> Option<BsxBroadcastStatus> {
        self.machine().bsx.as_ref().map(|bsx| bsx.broadcast_status)
    }

    fn snes_bsx_scalars(&self) -> Option<&BsxScalars> {
        self.machine().state.bsx.as_ref()
    }

    fn snes_bsx_psram(&self) -> Option<&[u8]> {
        self.machine().bsx.as_ref().map(|bsx| bsx.psram.bytes())
    }

    fn snes_bsx_flash(&self) -> Option<&[u8]> {
        self.machine()
            .bsx
            .as_ref()
            .and_then(BsxCartridge::pack_bytes)
    }

    fn snes_bsx_flash_writable(&self) -> Option<&[u8]> {
        self.machine()
            .bsx
            .as_ref()
            .and_then(BsxCartridge::writable_flash_bytes)
    }

    fn snes_bsx_town_sram(&self) -> Option<&[u8]> {
        self.machine()
            .bsx
            .as_ref()
            .map(|_| self.machine().cart.sram.bytes())
    }

    fn snes_has_sufami_turbo(&self) -> bool {
        self.machine().sufami_turbo.is_some()
    }

    fn snes_sufami_boot_identity(&self) -> Option<SufamiBootIdentity> {
        self.machine().sufami_turbo.as_ref().map(|st| st.identity)
    }

    fn snes_sufami_scalars(&self) -> Option<&SufamiTurboScalars> {
        self.machine().state.sufami_turbo.as_ref()
    }

    fn snes_sufami_slot_rom(&self, slot: SufamiSlotId) -> Option<&[u8]> {
        self.machine()
            .sufami_turbo
            .as_ref()
            .and_then(|st| st.slot_rom(slot))
    }

    fn snes_sufami_slot_sram(&self, slot: SufamiSlotId) -> Option<&[u8]> {
        self.machine()
            .sufami_turbo
            .as_ref()
            .and_then(|st| st.slot_sram(slot))
    }

    fn snes_has_xband(&self) -> bool {
        self.machine().xband.is_some()
    }

    fn snes_xband_boot_identity(&self) -> Option<XbandBootIdentity> {
        self.machine().xband.as_ref().map(|xband| xband.identity)
    }

    fn snes_xband_scalars(&self) -> Option<&XbandScalars> {
        self.machine().state.xband.as_ref()
    }

    fn snes_xband_rom(&self) -> Option<&[u8]> {
        self.machine().xband.as_ref().map(|xband| &*xband.rom)
    }

    fn snes_xband_sram(&self) -> Option<&[u8]> {
        self.machine()
            .xband
            .as_ref()
            .map(|xband| xband.sram.export())
    }

    fn snes_xband_offline_modem_fired(&self) -> bool {
        self.machine()
            .state
            .xband
            .as_ref()
            .is_some_and(|xband| xband.offline_modem_fired)
    }

    fn snes_has_sgb(&self) -> bool {
        self.machine().sgb.is_some()
    }

    fn snes_sgb_boot_identity(&self) -> Option<SgbBootIdentity> {
        self.machine().sgb.as_ref().map(|sgb| sgb.identity)
    }

    fn snes_sgb_scalars(&self) -> Option<SgbScalars> {
        let sgb = self.machine().sgb.as_ref()?;
        let mut scalars = self.machine().state.sgb?;
        scalars.device = sgb.device.scalars();
        Some(scalars)
    }

    fn snes_sgb_clock(&self) -> Option<SgbClock> {
        self.machine()
            .sgb
            .as_ref()
            .map(super::chips::sgb::SgbCartridge::clock)
    }

    fn snes_sgb_gb_cut(&self) -> Option<Time> {
        self.machine().sgb.as_ref().map(|sgb| sgb.device.gb_cut())
    }

    fn snes_sgb_next_edge(&self) -> Option<SgbStamp> {
        let sgb = self.machine().sgb.as_ref()?;
        let scalars = self.machine().state.sgb.as_ref()?;
        let ratio_r = self.machine().board.clocks().ratio().0;
        sgb.device
            .next_edge_fractional(scalars.cut_rem, scalars.phase_rem, ratio_r)
    }

    fn snes_sgb_row_buffer(&self) -> Option<&[u8]> {
        self.machine()
            .sgb
            .as_ref()
            .map(|sgb| sgb.row_buffer.bytes())
    }

    fn snes_sgb_sm83_registers(&self) -> Option<Sm83Registers> {
        self.machine()
            .sgb
            .as_ref()
            .map(|sgb| sgb.device.sm83_registers())
    }

    fn snes_sgb_sm83_ime(&self) -> Option<bool> {
        self.machine().sgb.as_ref().map(|sgb| sgb.device.sm83_ime())
    }

    fn snes_sgb_sm83_pc(&self) -> Option<u16> {
        self.machine().sgb.as_ref().map(|sgb| sgb.device.sm83_pc())
    }

    fn snes_sgb_peek_bus(&self, addr: u16) -> Option<u8> {
        self.machine()
            .sgb
            .as_ref()
            .map(|sgb| sgb.device.peek_bus(addr))
    }

    fn snes_sgb_rom(&self) -> Option<&[u8]> {
        self.machine().sgb.as_ref().map(|sgb| sgb.device.rom())
    }

    fn snes_sgb_wram(&self) -> Option<&[u8]> {
        self.machine().sgb.as_ref().map(|sgb| sgb.device.wram())
    }

    fn snes_sgb_hram(&self) -> Option<&[u8]> {
        self.machine().sgb.as_ref().map(|sgb| sgb.device.hram())
    }

    fn snes_sgb_vram(&self) -> Option<&[u8]> {
        self.machine().sgb.as_ref().map(|sgb| sgb.device.vram())
    }

    fn snes_sgb_oam(&self) -> Option<&[u8]> {
        self.machine().sgb.as_ref().map(|sgb| sgb.device.oam())
    }

    fn snes_sgb_cart(&self) -> Option<&crate::gb::GbCart> {
        self.machine().sgb.as_ref().map(|sgb| sgb.device.cart())
    }

    fn snes_sgb_import_durable(
        &mut self,
        data: &[u8],
    ) -> Result<crate::gb::DurableImport, crate::gb::CartError> {
        if self.cut() != Time::snes_master(0) || self.state().canonical().is_err() {
            return Err(crate::gb::CartError::InvalidImportCut);
        }
        // Not an input level: a battery import at power-on that also refreshes the
        // device scalars. `drive` keeps the debugger history.
        self.access(&KEY).drive(|m| {
            let sgb = m
                .sgb
                .as_mut()
                .ok_or(crate::gb::CartError::InvalidImportCut)?;
            let report = sgb.device.import_durable(data)?;
            if let Some(scalars) = &mut m.state.sgb {
                scalars.device = sgb.device.scalars();
            }
            Ok(report)
        })
    }

    fn snes_sgb_set_rtc_date(
        &mut self,
        date: top_time::civil::CivilTime,
    ) -> Result<(), crate::gb::CartError> {
        if self.cut() != Time::snes_master(0) || self.state().canonical().is_err() {
            return Err(crate::gb::CartError::InvalidRtcCut);
        }
        // Not an input level: the date of the start. `drive` keeps the debugger history.
        self.access(&KEY).drive(|m| {
            let sgb = m.sgb.as_mut().ok_or(crate::gb::CartError::InvalidRtcCut)?;
            sgb.device.set_rtc_date(date)?;
            if let Some(scalars) = &mut m.state.sgb {
                scalars.device = sgb.device.scalars();
            }
            Ok(())
        })
    }

    fn snes_sgb_advance_rtc_offline(
        &mut self,
        elapsed_seconds: u64,
    ) -> Result<(), crate::gb::CartError> {
        if self.cut() != Time::snes_master(0) || self.state().canonical().is_err() {
            return Err(crate::gb::CartError::InvalidRtcCut);
        }
        // Not an input level: the clock catches up at power-on. `drive` keeps the
        // debugger history.
        self.access(&KEY).drive(|m| {
            let sgb = m.sgb.as_mut().ok_or(crate::gb::CartError::InvalidRtcCut)?;
            sgb.device.advance_rtc_offline(elapsed_seconds)?;
            if let Some(scalars) = &mut m.state.sgb {
                scalars.device = sgb.device.scalars();
            }
            Ok(())
        })
    }

    fn snes_sgb_confirm_saved(&mut self, generation: u64) -> bool {
        // Not an input level: the host confirms a save. `drive` keeps the debugger history.
        self.access(&KEY).drive(|m| {
            let Some(sgb) = m.sgb.as_mut() else {
                return false;
            };
            let confirmed = sgb.device.confirm_saved(generation);
            if confirmed && let Some(scalars) = &mut m.state.sgb {
                scalars.device = sgb.device.scalars();
            }
            confirmed
        })
    }

    fn snes_sgb_cart_ram(&self) -> Option<&[u8]> {
        self.machine()
            .sgb
            .as_ref()
            .and_then(|sgb| sgb.device.cart_ram())
    }

    fn snes_dma_channels(&self) -> [DmaChannel; 8] {
        self.machine().state.dma.channels_view()
    }

    fn snes_cpu_io_view(&self) -> CpuIoView {
        let state = &self.machine().state;
        let math = state.math;
        let (dividing, busy_cycles) = math.busy_state();
        CpuIoView {
            factor: math.factor,
            dividend: math.dividend,
            quotient: math.quotient,
            product_or_remainder: math.product,
            dividing,
            busy_cycles,
            nmitimen: state.io.enable,
            htime: state.io.h_target,
            vtime: state.io.v_target,
            irq_pending: state.io.irq,
        }
    }

    fn snes_ppu_latches(&self) -> PpuPortLatches {
        self.machine().state.ppu.port_latches()
    }

    fn snes_apu_ports(&self) -> ApuPorts {
        let (cpu_to_smp, smp_to_cpu, pending_cpu_to_smp) = self.machine().apu.smp.port_latches();
        ApuPorts {
            cpu_to_smp,
            smp_to_cpu,
            pending_cpu_to_smp,
        }
    }

    fn snes_voice_views(&self) -> [super::VoiceView; 8] {
        self.machine().apu.dsp.voice_views()
    }

    fn snes_spc_snapshot(&self) -> Result<SpcSnapshot<'_>, SpcCaptureError> {
        self.machine().spc_snapshot()
    }
}

impl SnesInputExt for System<Snes> {
    fn snes_pad(&mut self, port: usize, buttons: Option<u16>) -> bool {
        edit(self, |m| {
            let Some(pad) = m.state.io.pad.get_mut(port) else {
                return false;
            };
            *pad = buttons;
            true
        })
    }

    fn snes_pad_state(&self, port: usize) -> Option<Option<u16>> {
        self.machine().state.io.pad.get(port).copied()
    }

    fn snes_set_peripheral(&mut self, port: usize, kind: SnesPeripheral) -> bool {
        edit(self, |m| {
            let io = &mut m.state.io;
            let [first, second] = &mut io.peripherals;
            match (port, kind) {
                (0, SnesPeripheral::Pad | SnesPeripheral::Mouse) => first.set_kind(kind),
                (1, SnesPeripheral::Multitap) => {
                    io.multitap = true;
                    second.set_kind(SnesPeripheral::Pad);
                }
                (1, _) => {
                    io.multitap = false;
                    second.set_kind(kind);
                }
                _ => return false,
            }
            if port == 1
                && let Some(xband) = &mut m.state.xband
            {
                xband.keyboard.attached = false;
            }
            true
        })
    }

    fn snes_peripheral(&self, port: usize) -> Option<SnesPeripheral> {
        let io = &self.machine().state.io;
        if port == 1 && io.multitap {
            Some(SnesPeripheral::Multitap)
        } else {
            io.peripherals.get(port).map(|p| p.kind)
        }
    }

    fn snes_mouse(&mut self, port: usize, input: SnesMouseInput) -> bool {
        edit(self, |m| {
            let Some(peripheral) = m.state.io.peripherals.get_mut(port) else {
                return false;
            };
            if peripheral.kind != SnesPeripheral::Mouse {
                return false;
            }
            peripheral.mouse_input(input);
            true
        })
    }

    fn snes_gun(&mut self, secondary: bool, input: SnesGunInput) -> bool {
        edit(self, |m| {
            let [_, port] = &mut m.state.io.peripherals;
            match (port.kind, secondary) {
                (SnesPeripheral::SuperScope | SnesPeripheral::Justifier, false)
                | (SnesPeripheral::DualJustifier, _) => {
                    let [blue, pink] = &mut port.guns;
                    *if secondary { pink } else { blue } = input;
                    true
                }
                _ => false,
            }
        })
    }

    fn snes_set_multitap(&mut self, enabled: bool) {
        let kind = if enabled {
            SnesPeripheral::Multitap
        } else {
            SnesPeripheral::Pad
        };
        let _ = self.snes_set_peripheral(1, kind);
    }

    fn snes_multitap_enabled(&self) -> bool {
        self.machine().state.io.multitap
    }

    fn snes_multitap_pad(&mut self, subport: usize, buttons: Option<u16>) -> bool {
        edit(self, |m| {
            let Some(pad) = m.state.io.tap_pad.get_mut(subport) else {
                return false;
            };
            *pad = buttons;
            true
        })
    }

    fn snes_multitap_pad_state(&self, subport: usize) -> Option<Option<u16>> {
        self.machine().state.io.tap_pad.get(subport).copied()
    }

    fn snes_set_cheats(&mut self, patches: top_cheats::Patches) {
        self.access(&KEY)
            .with_auxiliary(|m| m.cart.cheats = patches);
    }

    fn snes_cheats(&self) -> &top_cheats::Patches {
        &self.machine().cart.cheats
    }

    fn snes_set_xband_keyboard(&mut self, attached: bool) -> bool {
        edit(self, |m| {
            let Some(xband) = &mut m.state.xband else {
                return false;
            };
            xband.keyboard.attached = attached;
            if attached {
                let io = &mut m.state.io;
                io.multitap = false;
                io.peripherals[1].set_kind(SnesPeripheral::Pad);
                io.pad[1] = None;
            }
            true
        })
    }

    fn snes_xband_keyboard_attached(&self) -> bool {
        self.machine()
            .state
            .xband
            .as_ref()
            .is_some_and(|xband| xband.keyboard.attached)
    }

    fn snes_xband_keyboard_push_scancode(&mut self, byte: u8) -> bool {
        // Not an input level: a keyboard byte joins a queue. `drive` keeps the debugger
        // history.
        self.access(&KEY).drive(|m| {
            let Some(xband) = &mut m.state.xband else {
                return false;
            };
            xband.keyboard.push_scancode(byte)
        })
    }

    fn snes_xband_keyboard_push_make(&mut self, code: u8, extended: bool) -> bool {
        // Not an input level: a keyboard byte joins a queue. `drive` keeps the debugger
        // history.
        self.access(&KEY).drive(|m| {
            let Some(xband) = &mut m.state.xband else {
                return false;
            };
            xband.keyboard.push_make(code, extended)
        })
    }

    fn snes_xband_keyboard_push_break(&mut self, code: u8, extended: bool) -> bool {
        // Not an input level: a keyboard byte joins a queue. `drive` keeps the debugger
        // history.
        self.access(&KEY).drive(|m| {
            let Some(xband) = &mut m.state.xband else {
                return false;
            };
            xband.keyboard.push_break(code, extended)
        })
    }

    fn snes_xband_keyboard_queued(&self) -> usize {
        self.machine()
            .state
            .xband
            .as_ref()
            .map_or(0, |xband| xband.keyboard.queued())
    }
}

/// Convert a physical S-CPU beat to the host's logical access event. A DMA
/// beat and a discarded CPU dummy cycle do not produce logical watches.
#[must_use]
pub fn logical_access(beat: BusBeat) -> Option<top_bus::ProbeEvent> {
    use top_bus::{CycleKind as Kind, ProbeEvent, Size};
    if beat.dma {
        return None;
    }
    let kind = match beat.kind? {
        CycleKind::ValidDataRead => Kind::Read,
        CycleKind::ValidDataWrite => Kind::Write,
        CycleKind::ValidProgramFetch => Kind::Fetch,
        _ => return None,
    };
    Some(ProbeEvent::After {
        master: 0,
        addr: beat.address,
        size: Size::Byte,
        pc: None,
        data: u32::from(beat.data),
        kind,
        at: beat.at.edge,
    })
}

pub(super) const fn program_address(bank: u8, offset: u16) -> u32 {
    let [lo, hi] = offset.to_le_bytes();
    u32::from_le_bytes([lo, hi, bank, 0])
}

const fn system_bank(address: u32) -> bool {
    address & 0x40_0000 == 0
}

const fn offset16(address: u32) -> u16 {
    let [lo, hi, ..] = address.to_le_bytes();
    u16::from_le_bytes([lo, hi])
}

fn wram_index(address: u32) -> usize {
    let [lo, hi, top, _] = address.to_le_bytes();
    (usize::from(top & 1) << 16) | usize::from(u16::from_le_bytes([lo, hi]))
}

fn wram_offset(address: u32) -> Option<usize> {
    (matches!(address >> 16, 0x7e | 0x7f) || system_bank(address) && offset16(address) < 0x2000)
        .then(|| {
            wram_index(
                address
                    & if system_bank(address) {
                        0xffff
                    } else {
                        0x1ffff
                    },
            )
        })
}
