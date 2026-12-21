// SPDX-License-Identifier: MPL-2.0
//! Side-effect-free S-CPU, SPC700 and board views plus admitted mutation primitives.

use alloc::{string::String, vec::Vec};

use super::{
    DmaChannel, Snes, SnesGunInput, SnesMouseInput, SnesPeripheral,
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
    BgLayerView, EvaluatedSpritesView, LayerMask, Mode7View, PpuStateView, SNES_PRESENT_WIDTH,
    SpriteEntryView, TilemapEntry, TilemapGeometry, WindowView,
};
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

impl System<Snes> {
    /// Inspect a channel at the current cut without touching either bus.
    #[must_use]
    pub fn snes_dma_channel(&self, channel: usize) -> Option<DmaChannel> {
        self.machine.sys.state.dma.channel_view(channel)
    }

    /// The last applied byte strobe at a PPU write port, if any.
    #[must_use]
    pub fn snes_last_ppu_write(&self, register: u16) -> Option<RasterWrite> {
        self.machine.sys.state.witness.last(register)
    }

    /// Whether a Rev 1 collision has latched a CPU halt.
    #[must_use]
    pub fn snes_dma_halted(&self) -> bool {
        self.machine.sys.state.dma.phase == super::dma::Phase::Halt
    }

    /// Monotonic debug epoch bumped on admitted mutations and state replacements.
    #[must_use]
    pub const fn snes_debug_epoch(&self) -> u64 {
        self.debug_epoch
    }

    #[must_use]
    pub const fn snes_registers(&self) -> Registers {
        self.machine.sys.state.cpu.registers()
    }

    #[must_use]
    pub const fn snes_dormant(&self) -> Dormant {
        self.machine.sys.state.cpu.dormant()
    }

    /// Whether the S-CPU stands at an instruction boundary or pre-strobe opcode fetch.
    #[must_use]
    pub fn snes_at_instruction_start(&self) -> bool {
        let state = &self.machine.sys.state;
        if state.cpu.at_instruction_boundary() {
            return true;
        }
        state.cycle.is_some_and(|cycle| {
            cycle.pins.kind == CycleKind::ValidProgramFetch && cycle.clocks_to_strobe() > 0
        })
    }

    #[must_use]
    pub const fn snes_pc(&self) -> u32 {
        let state = &self.machine.sys.state;
        if state.instruction_active {
            state.cpu.instruction_address()
        } else {
            let regs = state.cpu.registers();
            program_address(regs.k, regs.pc)
        }
    }

    /// Disassemble bytes from a captured row with the current register widths.
    #[must_use]
    pub fn snes_disassemble_bytes(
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

    /// Disassemble bytes at a 24-bit address using explicit [`disassemble::WidthFlags`].
    #[must_use]
    pub fn snes_disassemble_bytes_with_flags(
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

    /// Peek the S-CPU's logical address space, including side-effect-free MMIO.
    #[must_use]
    pub fn snes_peek(&self, address: u32) -> Option<u8> {
        (address <= 0xff_ffff).then(|| self.machine.sys.peek(address))
    }

    /// Snapshot the current cartridge/board address map for lock-free backing resolution.
    #[must_use]
    pub fn snes_address_map(&self) -> SnesAddressMap {
        let cart = &self.machine.sys.cart;
        SnesAddressMap {
            mapper: cart.mapper,
            nec_bus: cart.nec_bus,
            rom_len: cart.rom.len(),
            sram_len: cart.sram.len(),
            misc: self
                .machine
                .sys
                .state
                .misc
                .as_ref()
                .map(MiscScalars::mapping),
            sa1: self
                .machine
                .sys
                .state
                .sa1
                .as_ref()
                .map(Sa1Scalars::host_map),
            bsx: self
                .machine
                .sys
                .bsx
                .as_ref()
                .zip(self.machine.sys.state.bsx.as_ref())
                .map(|(bsx, scalars)| bsx.address_map(scalars, cart.rom.len())),
            sufami_turbo: self
                .machine
                .sys
                .sufami_turbo
                .as_ref()
                .map(|st| st.address_map(cart.rom.len())),
            xband: self
                .machine
                .sys
                .xband
                .as_ref()
                .zip(self.machine.sys.state.xband.as_ref())
                .map(|(xband, scalars)| xband.address_map(scalars)),
        }
    }

    /// Architectural registers for the installed SA-1.
    #[must_use]
    pub fn snes_sa1_registers(&self) -> Option<Registers> {
        self.machine
            .sys
            .state
            .sa1
            .as_ref()
            .map(Sa1Scalars::registers)
    }

    /// Side-effect-free read of the SA-1 CPU's address bus.
    #[must_use]
    pub fn snes_sa1_peek(&self, address: u32) -> Option<u8> {
        let m = &self.machine.sys;
        let sa1 = m.state.sa1.as_ref()?;
        let iram = m.sa1_iram.as_ref()?;
        (address <= 0xff_ffff).then(|| sa1.peek(&m.cart, iram, address))
    }

    /// Installed internal RAM of the SA-1 cartridge.
    #[must_use]
    pub fn snes_sa1_iram(&self) -> Option<&[u8]> {
        self.machine
            .sys
            .sa1_iram
            .as_ref()
            .map(top_state::MemBlock::bytes)
    }

    /// Decode from the SA-1 bus at the live E/M/X widths.
    #[must_use]
    pub fn snes_sa1_disassemble(
        &self,
        address: u32,
    ) -> Option<(disassemble::Instruction, [u8; 4])> {
        if address > 0xff_ffff {
            return None;
        }
        let m = &self.machine.sys;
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

    /// Classify a 24-bit S-CPU logical address without side effects.
    #[must_use]
    pub fn snes_logical_target(&self, address: u32) -> Option<SnesLogicalTarget> {
        self.snes_address_map().logical_target(address)
    }

    /// Resolve a 24-bit S-CPU logical address to its physical backing region and offset.
    #[must_use]
    pub fn snes_backing(&self, address: u32) -> Option<(Memory, usize)> {
        self.snes_address_map().backing(address)
    }

    #[must_use]
    pub fn snes_memory(&self, region: Memory) -> &[u8] {
        let m = &self.machine.sys;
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

    /// Snapshot the attached Super FX execution state, if present.
    #[must_use]
    pub const fn snes_gsu(&self) -> Option<&super::GsuScalars> {
        self.machine.sys.state.gsu.as_ref()
    }

    /// Physical Super FX instruction cache.
    #[must_use]
    pub fn snes_gsu_cache(&self) -> Option<&[u8]> {
        Some(self.machine.sys.cart.gsu.as_ref()?.cache.bytes())
    }

    /// Peek the GSU's logical address space without acquiring the Game Pak bus.
    #[must_use]
    pub fn snes_gsu_peek(&self, address: u32) -> Option<u8> {
        if address > 0x7f_ffff {
            return None;
        }
        Some(
            self.snes_gsu()?
                .logical_byte(&self.machine.sys.cart.gsu_bus()?, address),
        )
    }

    /// Disassemble bytes using live prefixes at the executing PC.
    #[must_use]
    pub fn snes_gsu_disassemble_bytes(&self, pc: u32, bytes: &[u8]) -> Option<(u8, String)> {
        let gsu = self.snes_gsu()?;
        let mut text = String::new();
        let status = if pc == gsu.pc() { gsu.status() } else { 0 };
        let len = top_gsu::disassemble(&mut text, bytes, status).ok()??;
        Some((len, text))
    }

    /// Disassemble a GSU address with the cache and prefetched instruction visible.
    #[must_use]
    pub fn snes_gsu_disassemble(&self, pc: u32) -> Option<(u8, [u8; 3], String)> {
        if pc > 0x7f_ffff {
            return None;
        }
        let gsu = self.snes_gsu()?;
        let bus = self.machine.sys.cart.gsu_bus()?;
        let bytes = [0, 1, 2].map(|index| gsu.instruction_byte(&bus, pc, index));
        let (len, text) = self.snes_gsu_disassemble_bytes(pc, &bytes)?;
        Some((len, bytes, text))
    }

    /// Side-effect-free snapshot of all 256 CGRAM entries as 15-bit BGR555 words.
    #[must_use]
    pub fn snes_palette_bgr555(&self) -> [u16; 256] {
        top_sppu::palette_bgr555(self.machine.sys.ppu_ram.cgram())
    }

    /// Side-effect-free host RGB8 palette using the versioned integer LUT at `brightness`.
    #[must_use]
    pub fn snes_palette_rgb8(&self, brightness: u8) -> [[u8; 3]; 256] {
        top_sppu::palette_rgb8(self.machine.sys.ppu_ram.cgram(), brightness)
    }

    /// Side-effect-free 8×8 2bpp tile decode from VRAM.
    #[must_use]
    pub fn snes_tile_2bpp(&self, word_base: u16, tile: u16) -> [[u8; 8]; 8] {
        top_sppu::decode_tile_2bpp(self.machine.sys.ppu_ram.vram(), word_base, tile)
    }

    /// Side-effect-free 8×8 4bpp tile decode from VRAM.
    #[must_use]
    pub fn snes_tile_4bpp(&self, word_base: u16, tile: u16) -> [[u8; 8]; 8] {
        top_sppu::decode_tile_4bpp(self.machine.sys.ppu_ram.vram(), word_base, tile)
    }

    /// Side-effect-free 8×8 8bpp tile decode from VRAM.
    #[must_use]
    pub fn snes_tile_8bpp(&self, word_base: u16, tile: u16) -> [[u8; 8]; 8] {
        top_sppu::decode_tile_8bpp(self.machine.sys.ppu_ram.vram(), word_base, tile)
    }

    /// Side-effect-free 8×8 Mode 7 tile decode from VRAM.
    #[must_use]
    pub fn snes_mode7_tile(&self, tile: u8) -> [[u8; 8]; 8] {
        top_sppu::decode_mode7_tile(self.machine.sys.ppu_ram.vram(), tile)
    }

    /// Side-effect-free BG layer configuration view (`bg` in `0..4`).
    #[must_use]
    pub fn snes_bg_layer(&self, bg: usize) -> Option<BgLayerView> {
        self.machine.sys.state.ppu.bg_layer(bg)
    }

    /// Side-effect-free BG tilemap entry view at `(tile_x, tile_y)`.
    #[must_use]
    pub fn snes_tilemap_entry(&self, bg: usize, tile_x: u8, tile_y: u8) -> Option<TilemapEntry> {
        self.machine
            .sys
            .state
            .ppu
            .tilemap_entry(&self.machine.sys.ppu_ram, bg, tile_x, tile_y)
    }

    /// Side-effect-free OAM sprite entry view (`index` in `0..128`).
    #[must_use]
    pub fn snes_sprite_entry(&self, index: u8) -> Option<SpriteEntryView> {
        self.machine
            .sys
            .state
            .ppu
            .sprite_entry(&self.machine.sys.ppu_ram, index)
    }

    /// Side-effect-free snapshot of evaluated OBJ indices and overflow flags.
    #[must_use]
    pub const fn snes_evaluated_sprites(&self) -> EvaluatedSpritesView {
        self.machine.sys.state.ppu.evaluated_sprites()
    }

    /// Side-effect-free summary of core S-PPU registers and raster beam counters.
    #[must_use]
    pub const fn snes_ppu_state(&self) -> PpuStateView {
        self.machine
            .sys
            .state
            .ppu
            .state_view(self.machine.sys.state.raster.inner())
    }

    /// Side-effect-free tilemap geometry for BG `bg` (`0..4`) in the active `BGMODE`.
    #[must_use]
    pub fn snes_tilemap_geometry(&self, bg: usize) -> Option<TilemapGeometry> {
        self.machine
            .sys
            .state
            .ppu
            .tilemap_geometry(self.machine.sys.state.raster.inner(), bg)
    }

    /// Side-effect-free Mode 7 128×128 tilemap entry `(tile_x, tile_y)`.
    #[must_use]
    pub fn snes_mode7_tilemap_entry(&self, tile_x: u8, tile_y: u8) -> Option<u8> {
        self.machine
            .sys
            .state
            .ppu
            .mode7_tilemap_entry(&self.machine.sys.ppu_ram, tile_x, tile_y)
    }

    /// Side-effect-free Mode 7 affine matrix, center, scroll, and `M7SEL` snapshot.
    #[must_use]
    pub fn snes_mode7_view(&self) -> Mode7View {
        self.machine
            .sys
            .state
            .ppu
            .mode7_view(self.machine.sys.state.raster.inner())
    }

    /// Side-effect-free Window 1/2 bounds, mask logic, and color-math snapshot.
    #[must_use]
    pub fn snes_window_view(&self) -> WindowView {
        self.machine.sys.state.ppu.window_view()
    }

    /// Side-effect-free evaluation of window target `target` (`0..6`) at column `x`.
    #[must_use]
    pub fn snes_window_active(&self, target: usize, x: u8) -> bool {
        self.machine.sys.state.ppu.window_eval(target, x)
    }

    /// Presentation-only scanline render applying `mask` to main/sub layer visibility
    /// without altering emulation state, savestates, or canonical `VID2` output.
    pub fn snes_render_masked_line(
        &self,
        line_y: u16,
        mask: LayerMask,
        out_row: &mut [[u8; 3]; SNES_PRESENT_WIDTH],
    ) {
        top_sppu::render_presentation_line_rgb8(
            &self.machine.sys.state.ppu,
            self.machine.sys.state.raster.inner(),
            &self.machine.sys.ppu_ram,
            line_y,
            mask,
            out_row,
        );
    }

    /// Schedule an autonomous external beam latch at scanline `v`, master clock `h_clock`.
    #[must_use]
    pub fn snes_schedule_external_latch(&mut self, v: u16, h_clock: u16) -> bool {
        let ok = self
            .machine
            .sys
            .state
            .ppu
            .schedule_external_latch(v, h_clock);
        if ok {
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        ok
    }

    #[must_use]
    pub const fn snes_spc_registers(&self) -> SpcRegisters {
        self.machine.sys.apu.smp.cpu().registers()
    }

    #[must_use]
    pub const fn snes_spc_pc(&self) -> u16 {
        self.machine.sys.apu.smp.cpu().instruction_address()
    }

    #[must_use]
    pub const fn snes_spc_halted(&self) -> Option<SpcHalt> {
        self.machine.sys.apu.smp.cpu().halted()
    }

    #[must_use]
    pub const fn snes_spc_at_instruction_start(&self) -> bool {
        self.machine.sys.apu.smp.cpu().instruction_boundary()
    }

    #[must_use]
    pub const fn snes_spc_ipl_enabled(&self) -> bool {
        self.machine.sys.apu.smp.ipl_enabled()
    }

    /// Peek the SPC700 logical bus, including the active IPL overlay.
    #[must_use]
    pub fn snes_spc_peek(&self, address: u16) -> u8 {
        self.machine.sys.apu.peek(address)
    }

    /// Side-effect-free register view. The hardware mirrors the low 128 bytes.
    #[must_use]
    pub fn snes_dsp_peek(&self, address: u8) -> u8 {
        self.machine.sys.apu.dsp.peek_register(address)
    }

    /// Latest native voice, echo and stereo taps captured together at T27.
    #[must_use]
    pub const fn snes_apu_stems(&self) -> top_sdsp::SampleStems {
        self.machine.sys.state.apu_phase.stems()
    }

    #[must_use]
    pub fn snes_spc_disassemble_bytes(
        &self,
        address: u16,
        bytes: &[u8],
    ) -> Option<(u8, alloc::string::String)> {
        top_spc700::disassemble::decode(address, bytes)
    }

    #[must_use]
    pub fn snes_beam(&self) -> Beam {
        let raster = self.machine.sys.state.raster;
        Beam {
            frame: raster.frame,
            v: raster.v,
            h: raster.dot(),
            master_clock: raster.h,
            field: raster.field,
        }
    }

    /// Decode from this cut using the live E/M/X widths. Instruction bytes
    /// wrap within the program bank, even for an off-PC listing.
    #[must_use]
    pub fn snes_disassemble(&self, address: u32) -> Option<(disassemble::Instruction, [u8; 4])> {
        self.snes_disassemble_with_flags(
            address,
            disassemble::WidthFlags::from_registers(self.snes_registers()),
        )
    }

    /// Decode at a 24-bit address using explicit [`disassemble::WidthFlags`].
    /// Instruction bytes wrap within the program bank without side effects.
    #[must_use]
    pub fn snes_disassemble_with_flags(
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
            self.machine
                .sys
                .peek(program_address(bank, pc.wrapping_add(i)))
        });
        Some((
            disassemble::decode_with_flags(bytes, pc, bank, flags),
            bytes,
        ))
    }

    /// Atomically apply validated physical memory writes through the `MemBlock`
    /// write barrier, bumping `debug_epoch` once when at least one byte changes.
    ///
    /// # Errors
    /// Refuses provisional cuts, ROM writes, absent SRAM, or out-of-range offsets
    /// before modifying any storage.
    pub fn snes_debug_write_memory(
        &mut self,
        writes: &[SnesMemoryWrite],
    ) -> Result<Vec<SnesMemoryChange>, SnesMutationError> {
        self.machine
            .canonical()
            .map_err(|_| SnesMutationError::Provisional)?;
        for write in writes {
            let len = match write.region {
                Memory::Rom => return Err(SnesMutationError::Refused),
                Memory::Wram => self.machine.sys.wram.len(),
                Memory::Sram => {
                    let len = self.machine.sys.cart.sram.len();
                    if len == 0 {
                        return Err(SnesMutationError::Unavailable);
                    }
                    len
                }
                Memory::Aram => self.machine.sys.apu.smp.storage().len(),
                Memory::Vram => self.machine.sys.ppu_ram.vram_block().len(),
                Memory::Cgram => self.machine.sys.ppu_ram.cgram_block().len(),
                Memory::Oam => self.machine.sys.ppu_ram.oam_block().len(),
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
                Memory::Wram => &mut self.machine.sys.wram,
                Memory::Sram => &mut self.machine.sys.cart.sram,
                Memory::Aram => self.machine.sys.apu.smp.storage_mut(),
                Memory::Vram => self.machine.sys.ppu_ram.vram_block_mut(),
                Memory::Cgram => self.machine.sys.ppu_ram.cgram_block_mut(),
                Memory::Oam => self.machine.sys.ppu_ram.oam_block_mut(),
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
        if !changes.is_empty() {
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        Ok(changes)
    }

    /// Atomically replace S-CPU architectural registers at an instruction start.
    /// Returns `Ok(true)` when state changed (bumping `debug_epoch` once) or
    /// `Ok(false)` for a post-normalization no-op.
    ///
    /// # Errors
    /// Refuses provisional cuts, mid-instruction positions, reset-pending cuts,
    /// or `PC` changes while `STP`-dormant.
    pub fn snes_debug_set_cpu_registers(
        &mut self,
        regs: Registers,
    ) -> Result<bool, SnesMutationError> {
        self.machine
            .canonical()
            .map_err(|_| SnesMutationError::Provisional)?;
        let state = &self.machine.sys.state;
        if state.cpu.reset_pending()
            || state.master < state.startup
            || !self.snes_at_instruction_start()
        {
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
        let state = &mut self.machine.sys.state;
        let has_pending_fetch = state.cycle.is_some();
        if let Some(proposal) = state.cpu.debug_set_registers(next, has_pending_fetch)
            && let Some(cycle) = &mut state.cycle
        {
            cycle.retarget(proposal, state.fastrom);
        }
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(true)
    }

    /// Atomically replace SPC700 architectural registers at an instruction boundary.
    /// Returns `Ok(true)` when state changed (bumping `debug_epoch` once) or
    /// `Ok(false)` for a no-op.
    ///
    /// # Errors
    /// Refuses provisional cuts, mid-instruction positions, `PC` changes while
    /// halted (`SLEEP`/`STOP`), or cuts whose wait-state phase would become invalid.
    pub fn snes_debug_set_spc_registers(
        &mut self,
        regs: SpcRegisters,
    ) -> Result<bool, SnesMutationError> {
        self.machine
            .canonical()
            .map_err(|_| SnesMutationError::Provisional)?;
        if !self.snes_spc_at_instruction_start() {
            return Err(SnesMutationError::Unavailable);
        }
        let cur = self.snes_spc_registers();
        if self.snes_spc_halted().is_some() && regs.pc != cur.pc {
            return Err(SnesMutationError::Unavailable);
        }
        if regs == cur {
            return Ok(false);
        }
        let prev_smp = self.machine.sys.apu.smp.state();
        if !self.machine.sys.apu.smp.cpu_mut().debug_set_registers(regs) {
            return Err(SnesMutationError::Unavailable);
        }
        let candidate = self.machine.sys.apu.smp.state();
        if !self.machine.sys.state.apu_phase.valid(
            candidate,
            self.machine.sys.apu.dsp,
            self.machine.sys.state.apu,
        ) {
            self.machine.sys.apu.smp.load_state(prev_smp);
            return Err(SnesMutationError::Unavailable);
        }
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(true)
    }

    /// Apply one debugger register transaction spanning either or both CPUs.
    ///
    /// # Errors
    /// Refuses the transaction if either register replacement cannot be applied
    /// at this cut. Successful changes share a single debug epoch.
    pub fn snes_debug_set_registers(
        &mut self,
        cpu: Option<Registers>,
        spc: Option<SpcRegisters>,
    ) -> Result<bool, SnesMutationError> {
        let epoch = self.debug_epoch;
        let old_smp = spc.map(|_| self.machine.sys.apu.smp.state());
        let spc_changed = match spc {
            Some(regs) => self.snes_debug_set_spc_registers(regs)?,
            None => false,
        };
        let cpu_changed = match cpu
            .map(|regs| self.snes_debug_set_cpu_registers(regs))
            .transpose()
        {
            Ok(changed) => changed.unwrap_or(false),
            Err(error) => {
                if spc_changed && let Some(old_smp) = old_smp {
                    self.machine.sys.apu.smp.load_state(old_smp);
                }
                self.debug_epoch = epoch;
                return Err(error);
            }
        };
        let changed = cpu_changed || spc_changed;
        self.debug_epoch = epoch.wrapping_add(u64::from(changed));
        Ok(changed)
    }

    /// Physical WRAM byte selected by the $2180 data port at this cut.
    #[must_use]
    pub const fn snes_wram_port_offset(&self) -> u32 {
        self.machine.sys.state.wram_addr
    }

    /// Set the live data on either standard controller port. Bits 15 to 0
    /// are in serial order. `None` disconnects the port.
    #[must_use]
    pub fn snes_pad(&mut self, port: usize, buttons: Option<u16>) -> bool {
        let Some(pad) = self.machine.sys.state.io.pad.get_mut(port) else {
            return false;
        };
        *pad = buttons;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        true
    }

    /// Inspect the live standard controller state on port `0` or `1`.
    #[must_use]
    pub fn snes_pad_state(&self, port: usize) -> Option<Option<u16>> {
        self.machine.sys.state.io.pad.get(port).copied()
    }

    /// Select a controller attachment on port 0 or 1.
    #[must_use]
    pub fn snes_set_peripheral(&mut self, port: usize, kind: SnesPeripheral) -> bool {
        let io = &mut self.machine.sys.state.io;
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
            && let Some(xband) = &mut self.machine.sys.state.xband
        {
            xband.keyboard.attached = false;
        }
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        true
    }

    /// The current physical controller attachment.
    #[must_use]
    pub fn snes_peripheral(&self, port: usize) -> Option<SnesPeripheral> {
        let io = &self.machine.sys.state.io;
        if port == 1 && io.multitap {
            Some(SnesPeripheral::Multitap)
        } else {
            io.peripherals.get(port).map(|p| p.kind)
        }
    }

    /// Add raw motion and set button levels for the selected Mouse.
    #[must_use]
    pub fn snes_mouse(&mut self, port: usize, input: SnesMouseInput) -> bool {
        let Some(peripheral) = self.machine.sys.state.io.peripherals.get_mut(port) else {
            return false;
        };
        if peripheral.kind != SnesPeripheral::Mouse {
            return false;
        }
        peripheral.mouse_input(input);
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        true
    }

    /// Update the Scope or Blue/Pink Justifier attached to Port 2.
    #[must_use]
    pub fn snes_gun(&mut self, secondary: bool, input: SnesGunInput) -> bool {
        let [_, port] = &mut self.machine.sys.state.io.peripherals;
        match (port.kind, secondary) {
            (SnesPeripheral::SuperScope | SnesPeripheral::Justifier, false)
            | (SnesPeripheral::DualJustifier, _) => {
                let [blue, pink] = &mut port.guns;
                *if secondary { pink } else { blue } = input;
                self.debug_epoch = self.debug_epoch.wrapping_add(1);
                true
            }
            _ => false,
        }
    }

    /// Attach or detach the Port-2 Super Multitap (4 sub-ports, Players 2–5).
    pub fn snes_set_multitap(&mut self, enabled: bool) {
        let kind = if enabled {
            SnesPeripheral::Multitap
        } else {
            SnesPeripheral::Pad
        };
        let _ = self.snes_set_peripheral(1, kind);
    }

    /// Whether the Port-2 Super Multitap is currently attached.
    #[must_use]
    pub const fn snes_multitap_enabled(&self) -> bool {
        self.machine.sys.state.io.multitap
    }

    /// Set the live data on one of the four Port-2 Super Multitap sub-ports
    /// (`0..4` for Players 2–5). `None` disconnects that sub-port.
    #[must_use]
    pub fn snes_multitap_pad(&mut self, subport: usize, buttons: Option<u16>) -> bool {
        let Some(pad) = self.machine.sys.state.io.tap_pad.get_mut(subport) else {
            return false;
        };
        *pad = buttons;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        true
    }

    /// Inspect the live state of one Port-2 Super Multitap sub-port (`0..4`).
    #[must_use]
    pub fn snes_multitap_pad_state(&self, subport: usize) -> Option<Option<u16>> {
        self.machine.sys.state.io.tap_pad.get(subport).copied()
    }

    /// Install session-side ROM cheat patches (Game Genie) on the cartridge
    /// read path. Never serialized into savestates.
    pub fn snes_set_cheats(&mut self, patches: top_cheats::Patches) {
        self.machine.sys.cart.cheats = patches;
    }

    /// Currently installed session-side cartridge ROM cheat patches.
    #[must_use]
    pub fn snes_cheats(&self) -> &top_cheats::Patches {
        &self.machine.sys.cart.cheats
    }

    /// Whether an LLE NEC DSP (`uPD7725` / `uPD96050`) is attached to the cartridge.
    #[must_use]
    pub const fn snes_has_nec_dsp(&self) -> bool {
        self.machine.sys.nec_dsp.is_some()
    }

    /// Resolved boot identity of the attached NEC DSP, if present.
    #[must_use]
    pub fn snes_nec_boot_identity(&self) -> Option<NecBootIdentity> {
        self.machine.sys.nec_dsp.as_ref().map(NecDsp::identity)
    }

    /// Attached NEC DSP silicon revision, if present.
    #[must_use]
    pub fn snes_nec_chip(&self) -> Option<NecChip> {
        self.snes_nec_boot_identity().map(|id| id.chip)
    }

    /// Attached NEC DSP core geometry (`Upd7725` or `Upd96050`), if present.
    #[must_use]
    pub fn snes_nec_variant(&self) -> Option<NecVariant> {
        self.machine.sys.nec_dsp.as_ref().map(NecDsp::variant)
    }

    /// Architectural register snapshot of the attached NEC DSP, if present.
    #[must_use]
    pub fn snes_nec_registers(&self) -> Option<NecRegisters> {
        self.machine
            .sys
            .state
            .nec_dsp
            .map(|nec| nec.core.registers())
    }

    /// Current word PC of the attached NEC DSP, if present.
    #[must_use]
    pub fn snes_nec_pc(&self) -> Option<u16> {
        self.machine.sys.state.nec_dsp.map(|nec| nec.core.pc)
    }

    /// Retired instruction count in the current timing epoch for the attached NEC DSP.
    #[must_use]
    pub fn snes_nec_retired(&self) -> Option<u64> {
        self.machine.sys.state.nec_dsp.map(|nec| nec.retired)
    }

    /// Canonical packed little-endian program ROM bytes (`3` bytes/word) of the NEC DSP.
    #[must_use]
    pub fn snes_nec_prog_rom(&self) -> Option<&[u8]> {
        self.machine.sys.nec_dsp.as_ref().map(NecDsp::prog_bytes)
    }

    /// Canonical packed little-endian data ROM bytes (`2` bytes/word) of the NEC DSP.
    #[must_use]
    pub fn snes_nec_data_rom(&self) -> Option<&[u8]> {
        self.machine.sys.nec_dsp.as_ref().map(NecDsp::data_bytes)
    }

    /// Data RAM bytes (`2` bytes/word LE) of the NEC DSP (volatile DRAM for DSP-n,
    /// shared battery RAM for SETA ST010/ST011).
    #[must_use]
    pub fn snes_nec_dram(&self) -> Option<&[u8]> {
        let m = &self.machine.sys;
        m.nec_dsp.as_ref().map(|nec| nec.dram_bytes(&m.cart.sram))
    }

    /// Disassemble the 24-bit instruction word at `pc` in the attached NEC DSP program ROM.
    #[must_use]
    pub fn snes_nec_disassemble(&self, pc: u16) -> Option<(u32, String)> {
        let nec = self.machine.sys.nec_dsp.as_ref()?;
        let variant = nec.variant();
        let masked_pc = pc & variant.prog_mask();
        let word = nec.prog_word(masked_pc);
        Some((word, top_upd77c25::disassemble(variant, masked_pc, word)))
    }

    /// Disassemble 3 canonical little-endian instruction bytes for the attached NEC DSP.
    #[must_use]
    pub fn snes_nec_disassemble_bytes(&self, pc: u16, bytes: &[u8]) -> Option<String> {
        let variant = self.snes_nec_variant()?;
        top_upd77c25::disassemble_bytes(variant, pc, bytes)
    }

    /// Whether the cartridge has an ST018 coprocessor.
    #[must_use]
    pub const fn snes_has_st018(&self) -> bool {
        self.machine.sys.st018.is_some()
    }

    /// `ARMv3` register and processor status snapshot.
    #[must_use]
    pub fn snes_st018_registers(&self) -> Option<super::St018Registers> {
        self.machine.sys.state.st018.as_ref().map(|s| s.arm)
    }

    /// Current logical ARM instruction address.
    #[must_use]
    pub fn snes_st018_pc(&self) -> Option<u32> {
        self.machine.sys.state.st018.as_ref()?.pc()
    }

    /// Physical ST018 program ROM.
    #[must_use]
    pub fn snes_st018_program_rom(&self) -> Option<&[u8]> {
        Some(&self.machine.sys.st018.as_ref()?.program)
    }

    /// Physical ST018 data ROM.
    #[must_use]
    pub fn snes_st018_data_rom(&self) -> Option<&[u8]> {
        Some(&self.machine.sys.st018.as_ref()?.data)
    }

    /// Physical ST018 volatile work RAM.
    #[must_use]
    pub fn snes_st018_ram(&self) -> Option<&[u8]> {
        Some(self.machine.sys.st018.as_ref()?.ram.bytes())
    }

    /// Read one ST018 logical byte without affecting the mailbox or clock.
    #[must_use]
    pub fn snes_st018_peek(&self, address: u32) -> Option<u8> {
        let m = &self.machine.sys;
        let value = m
            .st018
            .as_ref()?
            .peek(m.state.st018.as_ref()?, address, top_arm::Size::Byte);
        u8::try_from(value).ok()
    }

    /// Decode one aligned ST018 `ARMv3` instruction.
    #[must_use]
    pub fn snes_st018_disassemble(&self, address: u32) -> Option<super::St018Instruction> {
        if address & 3 != 0 {
            return None;
        }
        let m = &self.machine.sys;
        let s = m.state.st018.as_ref()?;
        let chip = m.st018.as_ref()?;
        let opcode = s
            .prefetched_opcode(address)
            .unwrap_or_else(|| chip.peek(s, address, top_arm::Size::Word));
        Some(super::St018Instruction { opcode, address })
    }

    /// Decode four little-endian bytes as an ST018 `ARMv3` instruction.
    #[must_use]
    pub fn snes_st018_disassemble_bytes(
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

    /// Whether an LLE Capcom Cx4 (`HG51B169`) is attached to the cartridge.
    #[must_use]
    pub const fn snes_has_cx4(&self) -> bool {
        self.machine.sys.cx4.is_some()
    }

    /// Resolved boot identity of the attached Cx4, if present.
    #[must_use]
    pub fn snes_cx4_boot_identity(&self) -> Option<Cx4BootIdentity> {
        self.machine.sys.cx4.as_ref().map(Cx4::identity)
    }

    /// Architectural register snapshot of the attached Cx4, if present.
    #[must_use]
    pub fn snes_cx4_registers(&self) -> Option<Cx4Registers> {
        self.machine.sys.state.cx4.map(|cx4| cx4.core.registers())
    }

    /// Current 23-bit logical word PC `((pb & 0x7FFF) << 8) | pc` of the attached Cx4.
    #[must_use]
    pub fn snes_cx4_pc(&self) -> Option<u32> {
        self.machine.sys.state.cx4.map(|cx4| cx4.core.logical_pc())
    }

    /// Oscillator cycles elapsed in the current timing epoch for the attached Cx4.
    #[must_use]
    pub fn snes_cx4_cycles(&self) -> Option<u64> {
        self.machine.sys.state.cx4.map(|cx4| cx4.cycles)
    }

    /// 3 KiB shared volatile data RAM bytes of the attached Cx4.
    #[must_use]
    pub fn snes_cx4_ram(&self) -> Option<&[u8]> {
        self.machine.sys.cx4.as_ref().map(Cx4::ram_bytes)
    }

    /// 1 KiB (`2 × 256` little-endian words) program cache RAM bytes of the attached Cx4.
    #[must_use]
    pub fn snes_cx4_pram(&self) -> Option<&[u8]> {
        self.machine.sys.cx4.as_ref().map(Cx4::pram_bytes)
    }

    /// 3 KiB canonical little-endian internal data ROM bytes of the attached Cx4.
    #[must_use]
    pub fn snes_cx4_data_rom(&self) -> Option<&[u8]> {
        self.machine.sys.cx4.as_ref().map(Cx4::data_bytes)
    }

    /// Disassemble one 16-bit instruction word at 23-bit logical PC `pc` for the attached Cx4.
    #[must_use]
    pub fn snes_cx4_disassemble(&self, pc: u32) -> Option<(u16, String)> {
        if pc > top_hg51b::MAX_LOGICAL_PC {
            return None;
        }
        let m = &self.machine.sys;
        let cx4 = m.cx4.as_ref()?;
        let scalars = m.state.cx4.as_ref()?;
        let word = cx4.peek_instruction(&scalars.core, &m.cart.rom, pc);
        Some((word, top_hg51b::disassemble(word)))
    }

    /// Disassemble 2 little-endian instruction bytes for the attached Cx4.
    #[must_use]
    pub fn snes_cx4_disassemble_bytes(&self, bytes: &[u8]) -> Option<String> {
        self.snes_has_cx4()
            .then(|| top_hg51b::disassemble_bytes(bytes))
            .flatten()
    }

    /// Whether an FXPAK revision 2 MSU-1 cartridge device is attached.
    #[must_use]
    pub const fn snes_has_msu1(&self) -> bool {
        self.machine.sys.msu1.is_some()
    }

    /// Immutable manifest of the attached MSU-1 pack, if present.
    #[must_use]
    pub fn snes_msu1_manifest(&self) -> Option<&Msu1Manifest> {
        self.machine.sys.msu1.as_ref().map(Msu1Device::manifest)
    }

    /// Side-effect-free snapshot of the attached MSU-1 scalar state, if present.
    #[must_use]
    pub const fn snes_msu1_state(&self) -> Option<Msu1Scalars> {
        self.machine.sys.state.msu1
    }

    /// Whether a Satellaview (BS-X) offline composition is mounted.
    #[must_use]
    pub const fn snes_has_bsx(&self) -> bool {
        self.machine.sys.bsx.is_some()
    }

    /// Resolved boot identity of the attached BS-X composition, if present.
    #[must_use]
    pub fn snes_bsx_boot_identity(&self) -> Option<BsxBootIdentity> {
        self.machine.sys.bsx.as_ref().map(|bsx| bsx.identity)
    }

    /// Broadcast-dependence classification of the mounted BS-X Memory Pack.
    #[must_use]
    pub fn snes_bsx_broadcast_status(&self) -> Option<BsxBroadcastStatus> {
        self.machine
            .sys
            .bsx
            .as_ref()
            .map(|bsx| bsx.broadcast_status)
    }

    /// Live BS-X MCC, flash command, and receiver scalar state, if present.
    #[must_use]
    pub const fn snes_bsx_scalars(&self) -> Option<&BsxScalars> {
        self.machine.sys.state.bsx.as_ref()
    }

    /// Physical 512 KiB BS-X PSRAM bytes, if present.
    #[must_use]
    pub fn snes_bsx_psram(&self) -> Option<&[u8]> {
        self.machine.sys.bsx.as_ref().map(|bsx| bsx.psram.bytes())
    }

    /// Physical BS-X Memory Pack bytes (Type 1 flash or mask ROM; `None` if empty).
    #[must_use]
    pub fn snes_bsx_flash(&self) -> Option<&[u8]> {
        self.machine
            .sys
            .bsx
            .as_ref()
            .and_then(BsxCartridge::pack_bytes)
    }

    /// Writable 1 MiB Type 1 flash bytes for durable pack save export (`None` for empty or mask ROM).
    #[must_use]
    pub fn snes_bsx_flash_writable(&self) -> Option<&[u8]> {
        self.machine
            .sys
            .bsx
            .as_ref()
            .and_then(BsxCartridge::writable_flash_bytes)
    }

    /// Battery-backed 32 KiB BS-X town SRAM bytes, if present.
    #[must_use]
    pub fn snes_bsx_town_sram(&self) -> Option<&[u8]> {
        self.machine
            .sys
            .bsx
            .as_ref()
            .map(|_| self.machine.sys.cart.sram.bytes())
    }

    /// Whether a Bandai Sufami Turbo (`PT-923`) composition is mounted.
    #[must_use]
    pub const fn snes_has_sufami_turbo(&self) -> bool {
        self.machine.sys.sufami_turbo.is_some()
    }

    /// Resolved boot identity of the attached Sufami Turbo composition, if present.
    #[must_use]
    pub fn snes_sufami_boot_identity(&self) -> Option<SufamiBootIdentity> {
        self.machine.sys.sufami_turbo.as_ref().map(|st| st.identity)
    }

    /// Live Sufami Turbo scalar state, if present.
    #[must_use]
    pub const fn snes_sufami_scalars(&self) -> Option<&SufamiTurboScalars> {
        self.machine.sys.state.sufami_turbo.as_ref()
    }

    /// Populated mini-cartridge ROM bytes for Sufami Turbo `slot` (`None` if empty).
    #[must_use]
    pub fn snes_sufami_slot_rom(&self, slot: SufamiSlotId) -> Option<&[u8]> {
        self.machine
            .sys
            .sufami_turbo
            .as_ref()
            .and_then(|st| st.slot_rom(slot))
    }

    /// Durable mini-cartridge SRAM bytes for Sufami Turbo `slot` (`None` if empty or battery-less).
    #[must_use]
    pub fn snes_sufami_slot_sram(&self, slot: SufamiSlotId) -> Option<&[u8]> {
        self.machine
            .sys
            .sufami_turbo
            .as_ref()
            .and_then(|st| st.slot_sram(slot))
    }

    /// Whether a Catapult SNES XBAND pass-through cartridge is mounted.
    #[must_use]
    pub const fn snes_has_xband(&self) -> bool {
        self.machine.sys.xband.is_some()
    }

    /// Resolved boot identity of the attached SNES XBAND cartridge, if present.
    #[must_use]
    pub fn snes_xband_boot_identity(&self) -> Option<XbandBootIdentity> {
        self.machine.sys.xband.as_ref().map(|xband| xband.identity)
    }

    /// Side-effect-free snapshot of the attached SNES XBAND scalar state.
    #[must_use]
    pub const fn snes_xband_scalars(&self) -> Option<&XbandScalars> {
        self.machine.sys.state.xband.as_ref()
    }

    /// Immutable program ROM bytes of the attached SNES XBAND cartridge.
    #[must_use]
    pub fn snes_xband_rom(&self) -> Option<&[u8]> {
        self.machine.sys.xband.as_ref().map(|xband| &*xband.rom)
    }

    /// Battery-backed 64 KiB SRAM bytes owned by the SNES XBAND cartridge
    /// (separate from [`Self::snes_sram`], which holds the fitted game's SRAM).
    #[must_use]
    pub fn snes_xband_sram(&self) -> Option<&[u8]> {
        self.machine
            .sys
            .xband
            .as_ref()
            .map(|xband| xband.sram.export())
    }

    /// Whether HACK-0022 drove an offline Rockwell modem status read.
    #[must_use]
    pub fn snes_xband_offline_modem_fired(&self) -> bool {
        self.machine
            .sys
            .state
            .xband
            .as_ref()
            .is_some_and(|xband| xband.offline_modem_fired)
    }

    /// Attach or detach the Controller Port 2 XBAND serial keyboard.
    ///
    /// Returns `false` if no XBAND cartridge is mounted. Attaching the keyboard
    /// detaches any Port-2 Super Multitap, resets Port-2 peripheral kind to
    /// [`SnesPeripheral::Pad`], and disconnects the Port-2 pad per `xband.rs` note 6.
    #[must_use]
    pub fn snes_set_xband_keyboard(&mut self, attached: bool) -> bool {
        let Some(xband) = &mut self.machine.sys.state.xband else {
            return false;
        };
        xband.keyboard.attached = attached;
        if attached {
            let io = &mut self.machine.sys.state.io;
            io.multitap = false;
            io.peripherals[1].set_kind(SnesPeripheral::Pad);
            io.pad[1] = None;
        }
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        true
    }

    /// Whether the Controller Port 2 XBAND serial keyboard is attached.
    #[must_use]
    pub fn snes_xband_keyboard_attached(&self) -> bool {
        self.machine
            .sys
            .state
            .xband
            .as_ref()
            .is_some_and(|xband| xband.keyboard.attached)
    }

    /// Queue one raw scancode byte onto the Port 2 XBAND keyboard FIFO.
    #[must_use]
    pub fn snes_xband_keyboard_push_scancode(&mut self, byte: u8) -> bool {
        let Some(xband) = &mut self.machine.sys.state.xband else {
            return false;
        };
        xband.keyboard.push_scancode(byte)
    }

    /// Queue a make transition (`[code]` or `[0xE0, code]`) on the Port 2 XBAND keyboard.
    #[must_use]
    pub fn snes_xband_keyboard_push_make(&mut self, code: u8, extended: bool) -> bool {
        let Some(xband) = &mut self.machine.sys.state.xband else {
            return false;
        };
        xband.keyboard.push_make(code, extended)
    }

    /// Queue a break transition (`[0xF0, code]` or `[0xE0, 0xF0, code]`) on the Port 2 XBAND keyboard.
    #[must_use]
    pub fn snes_xband_keyboard_push_break(&mut self, code: u8, extended: bool) -> bool {
        let Some(xband) = &mut self.machine.sys.state.xband else {
            return false;
        };
        xband.keyboard.push_break(code, extended)
    }

    /// Number of scancode bytes currently queued in the Port 2 XBAND keyboard FIFO.
    #[must_use]
    pub fn snes_xband_keyboard_queued(&self) -> usize {
        self.machine
            .sys
            .state
            .xband
            .as_ref()
            .map_or(0, |xband| xband.keyboard.queued())
    }

    /// Whether a Super Game Boy / Super Game Boy 2 composition is mounted.
    #[must_use]
    pub const fn snes_has_sgb(&self) -> bool {
        self.machine.sys.sgb.is_some()
    }

    /// Resolved boot identity of the attached Super Game Boy composition, if present.
    #[must_use]
    pub fn snes_sgb_boot_identity(&self) -> Option<SgbBootIdentity> {
        self.machine.sys.sgb.as_ref().map(|sgb| sgb.identity)
    }

    /// Side-effect-free snapshot of live SNES SGB scalars (including embedded GB scalars).
    #[must_use]
    pub fn snes_sgb_scalars(&self) -> Option<SgbScalars> {
        let sgb = self.machine.sys.sgb.as_ref()?;
        let mut scalars = self.machine.sys.state.sgb?;
        scalars.device = sgb.device.scalars();
        Some(scalars)
    }

    /// Active oscillator mapping for the mounted Super Game Boy, if present.
    #[must_use]
    pub fn snes_sgb_clock(&self) -> Option<SgbClock> {
        self.machine
            .sys
            .sgb
            .as_ref()
            .map(super::chips::sgb::SgbCartridge::clock)
    }

    /// Exclusive cut of the embedded Game Boy in the GB reference domain (`2^24 Hz`).
    #[must_use]
    pub fn snes_sgb_gb_cut(&self) -> Option<Time> {
        self.machine.sys.sgb.as_ref().map(|sgb| sgb.device.gb_cut())
    }

    /// Exact timestamp of the next pending GB reference edge from the current cut.
    #[must_use]
    pub fn snes_sgb_next_edge(&self) -> Option<SgbStamp> {
        let sgb = self.machine.sys.sgb.as_ref()?;
        let scalars = self.machine.sys.state.sgb.as_ref()?;
        let ratio_r = self.machine.sys.board.clocks().ratio().0;
        sgb.device
            .next_edge_fractional(scalars.cut_rem, scalars.phase_rem, ratio_r)
    }

    /// Volatile ICD2 4×320-byte active character-row buffer, if present.
    #[must_use]
    pub fn snes_sgb_row_buffer(&self) -> Option<&[u8]> {
        self.machine
            .sys
            .sgb
            .as_ref()
            .map(|sgb| sgb.row_buffer.bytes())
    }

    /// Architectural SM83 registers of the embedded Game Boy CPU, if present.
    #[must_use]
    pub fn snes_sgb_sm83_registers(&self) -> Option<Sm83Registers> {
        self.machine
            .sys
            .sgb
            .as_ref()
            .map(|sgb| sgb.device.sm83_registers())
    }

    /// Interrupt master enable flag of the embedded Game Boy CPU, if present.
    #[must_use]
    pub fn snes_sgb_sm83_ime(&self) -> Option<bool> {
        self.machine
            .sys
            .sgb
            .as_ref()
            .map(|sgb| sgb.device.sm83_ime())
    }

    /// Current 16-bit PC of the embedded Game Boy CPU, if present.
    #[must_use]
    pub fn snes_sgb_sm83_pc(&self) -> Option<u16> {
        self.machine
            .sys
            .sgb
            .as_ref()
            .map(|sgb| sgb.device.sm83_pc())
    }

    /// Side-effect-free peek of the embedded Game Boy 16-bit logical bus.
    #[must_use]
    pub fn snes_sgb_peek_bus(&self, addr: u16) -> Option<u8> {
        self.machine
            .sys
            .sgb
            .as_ref()
            .map(|sgb| sgb.device.peek_bus(addr))
    }

    /// Child Game Boy cartridge ROM bytes, if present.
    #[must_use]
    pub fn snes_sgb_rom(&self) -> Option<&[u8]> {
        self.machine.sys.sgb.as_ref().map(|sgb| sgb.device.rom())
    }

    /// Child Game Boy WRAM bytes (8 KiB), if present.
    #[must_use]
    pub fn snes_sgb_wram(&self) -> Option<&[u8]> {
        self.machine.sys.sgb.as_ref().map(|sgb| sgb.device.wram())
    }

    /// Child Game Boy HRAM bytes (127 bytes), if present.
    #[must_use]
    pub fn snes_sgb_hram(&self) -> Option<&[u8]> {
        self.machine.sys.sgb.as_ref().map(|sgb| sgb.device.hram())
    }

    /// Child Game Boy VRAM bytes (8 KiB), if present.
    #[must_use]
    pub fn snes_sgb_vram(&self) -> Option<&[u8]> {
        self.machine.sys.sgb.as_ref().map(|sgb| sgb.device.vram())
    }

    /// Child Game Boy OAM bytes (160 bytes), if present.
    #[must_use]
    pub fn snes_sgb_oam(&self) -> Option<&[u8]> {
        self.machine.sys.sgb.as_ref().map(|sgb| sgb.device.oam())
    }

    /// Embedded Game Boy cartridge interface for durable save codecs, if present.
    #[must_use]
    pub fn snes_sgb_cart(&self) -> Option<&crate::gb::GbCart> {
        self.machine.sys.sgb.as_ref().map(|sgb| sgb.device.cart())
    }

    /// Seed mapper-specific durable Game Boy cartridge storage at the initial cold cut.
    ///
    /// # Errors
    /// Rejects missing SGB hardware, non-initial or provisional cuts, or invalid durable data.
    pub fn snes_sgb_import_durable(
        &mut self,
        data: &[u8],
        host_epoch: Option<u64>,
    ) -> Result<crate::gb::DurableImport, crate::gb::CartError> {
        if self.cut() != Time::snes_master(0) || self.machine.canonical().is_err() {
            return Err(crate::gb::CartError::InvalidImportCut);
        }
        let sgb = self
            .machine
            .sys
            .sgb
            .as_mut()
            .ok_or(crate::gb::CartError::InvalidImportCut)?;
        let report = sgb.device.import_durable(data, host_epoch)?;
        if let Some(scalars) = &mut self.machine.sys.state.sgb {
            scalars.device = sgb.device.scalars();
        }
        Ok(report)
    }

    /// Advance the embedded Game Boy cartridge RTC by a normalized offline delta at the initial cut.
    ///
    /// # Errors
    /// Rejects missing SGB hardware, non-initial or provisional cuts, or cartridges without an RTC.
    pub fn snes_sgb_advance_rtc_offline(
        &mut self,
        elapsed_seconds: u64,
    ) -> Result<(), crate::gb::CartError> {
        if self.cut() != Time::snes_master(0) || self.machine.canonical().is_err() {
            return Err(crate::gb::CartError::InvalidRtcCut);
        }
        let sgb = self
            .machine
            .sys
            .sgb
            .as_mut()
            .ok_or(crate::gb::CartError::InvalidRtcCut)?;
        sgb.device.advance_rtc_offline(elapsed_seconds)?;
        if let Some(scalars) = &mut self.machine.sys.state.sgb {
            scalars.device = sgb.device.scalars();
        }
        Ok(())
    }

    /// Forward confirmation from the durable save writer for the embedded GB cartridge.
    pub fn snes_sgb_confirm_saved(&mut self, generation: u64) -> bool {
        let Some(sgb) = self.machine.sys.sgb.as_mut() else {
            return false;
        };
        let confirmed = sgb.device.confirm_saved(generation);
        if confirmed && let Some(scalars) = &mut self.machine.sys.state.sgb {
            scalars.device = sgb.device.scalars();
        }
        confirmed
    }

    /// Optional child Game Boy cartridge RAM bytes (durable or volatile), if present.
    #[must_use]
    pub fn snes_sgb_cart_ram(&self) -> Option<&[u8]> {
        self.machine
            .sys
            .sgb
            .as_ref()
            .and_then(|sgb| sgb.device.cart_ram())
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
