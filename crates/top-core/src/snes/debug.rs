// SPDX-License-Identifier: MPL-2.0
//! Side-effect-free S-CPU and board views.

use super::{DmaChannel, Snes, machine::BusBeat, witness::RasterWrite};
use crate::System;
use top_sppu::{BgLayerView, EvaluatedSpritesView, SpriteEntryView, TilemapEntry};
use top_w65c816::{CycleKind, Registers, disassemble};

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

    #[must_use]
    pub const fn snes_registers(&self) -> Registers {
        self.machine.sys.state.cpu.registers()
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
        if bytes.is_empty() || address > 0xff_ffff {
            return None;
        }
        let [lo, hi, bank, _] = address.to_le_bytes();
        let registers = Registers {
            k: bank,
            ..self.snes_registers()
        };
        let mut op = [0; 4];
        for (target, byte) in op.iter_mut().zip(bytes) {
            *target = *byte;
        }
        let instruction = disassemble::decode(op, u16::from_le_bytes([lo, hi]), registers);
        (bytes.len() >= usize::from(instruction.byte_len())).then_some(instruction)
    }

    /// Peek the S-CPU's logical address space, including side-effect-free MMIO.
    #[must_use]
    pub fn snes_peek(&self, address: u32) -> Option<u8> {
        (address <= 0xff_ffff).then(|| self.machine.sys.peek(address))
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
    pub const fn snes_spc_registers(&self) -> top_spc700::Registers {
        self.machine.sys.apu.smp.cpu().registers()
    }

    #[must_use]
    pub const fn snes_spc_pc(&self) -> u16 {
        self.machine.sys.apu.smp.cpu().instruction_address()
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
        if address > 0xff_ffff {
            return None;
        }
        let [lo, hi, bank, _] = address.to_le_bytes();
        let pc = u16::from_le_bytes([lo, hi]);
        let registers = Registers {
            k: bank,
            ..self.snes_registers()
        };
        let bytes = [0, 1, 2, 3].map(|i| {
            self.machine
                .sys
                .peek(program_address(bank, pc.wrapping_add(i)))
        });
        Some((disassemble::decode(bytes, pc, registers), bytes))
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

const fn program_address(bank: u8, offset: u16) -> u32 {
    let [lo, hi] = offset.to_le_bytes();
    u32::from_le_bytes([lo, hi, bank, 0])
}
