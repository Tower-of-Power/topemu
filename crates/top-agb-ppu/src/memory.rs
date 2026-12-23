// SPDX-License-Identifier: MPL-2.0
//! Video address decode, memory sampling and the native-width MMIO seam.

use top_bus::Size;
use top_state::{MemBlock, pod_struct};
use top_time::gba::MasterCycle;

use crate::{
    AgbPpu,
    ports::{Mmio, MmioReply, PortGrant, PortOp, VideoBeat, VideoSpace},
};

pub(super) const PALETTE_LEN: usize = 0x400;
pub(super) const VRAM_LEN: usize = 0x18000;
pub(super) const OAM_LEN: usize = 0x400;
pub(super) const BG_BUSY: u8 = 1;
pub(super) const OBJ_BUSY: u8 = 2;
pub(super) const OAM_BUSY: u8 = 4;
pub(super) const PALETTE_BUSY: u8 = 8;

/// VRAM mapping sampled at the beginning of a logical video read.
/// Keep it with a held CPU or DMA read until its final data sample.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VideoReadMapping {
    mode: u8,
}

pod_struct!(VideoReadMapping {
    1 => mode: u8 => 0..8,
});

impl VideoReadMapping {
    /// Saved bits of the original mode, for an enclosing bus continuation.
    #[must_use]
    pub const fn mode(self) -> u8 {
        self.mode
    }

    /// Restore the original mode captured by `AgbPpu::begin_read`.
    #[must_use]
    pub const fn from_mode(mode: u8) -> Self {
        Self { mode: mode & 7 }
    }
}

impl AgbPpu {
    pub(super) const fn video_mode(&self) -> u8 {
        self.state.base.regs[0].to_le_bytes()[0] & 7
    }

    /// Check a beat against the slots already settled at `at` (note 2).
    /// Uses the live bank mapping for a write or an immediate read.
    #[must_use]
    pub fn try_port(&self, at: MasterCycle, beat: VideoBeat) -> PortGrant {
        self.try_mapped_port(at, beat, self.video_mode())
    }

    /// Latch the mapping when the board starts a logical video read.
    #[must_use]
    pub const fn begin_read(&self) -> VideoReadMapping {
        VideoReadMapping {
            mode: self.video_mode(),
        }
    }

    /// Check one physical beat using the logical read's original mapping.
    #[must_use]
    pub fn try_read_port(
        &self,
        at: MasterCycle,
        beat: VideoBeat,
        mapping: VideoReadMapping,
    ) -> PortGrant {
        self.try_mapped_port(at, beat, mapping.mode)
    }

    fn try_mapped_port(&self, at: MasterCycle, beat: VideoBeat, mode: u8) -> PortGrant {
        debug_assert_eq!(at.0, self.state.base.at);
        let busy = location(beat, mode).map_or(0, |(_, bank)| bank);
        if self.state.base.busy & busy == 0 {
            PortGrant::Ready
        } else {
            PortGrant::Retry
        }
    }

    /// Whether a byte write drives both lanes in the current mapping.
    /// None means the VRAM address is unmapped.
    #[must_use]
    pub fn byte_write_duplicates(&self, beat: VideoBeat) -> Option<bool> {
        location(beat, self.video_mode()).map(|(_, bank)| matches!(bank, BG_BUSY | PALETTE_BUSY))
    }

    /// Apply a granted write or immediate read after the same-edge samples.
    /// This is the live-mapping counterpart to `try_port`.
    pub fn apply_port(&mut self, at: MasterCycle, beat: VideoBeat, op: PortOp) -> u32 {
        debug_assert_eq!(at.0, self.state.base.at);
        let mode = self.video_mode();
        match op {
            PortOp::Read => self.read_port(beat, mode),
            PortOp::Write(value) => {
                self.write_port(beat, mode, value);
                0
            }
        }
    }

    /// Sample a logical read at its last grant using the same mapping
    /// passed to `try_read_port`. For a split read, pass the whole word.
    #[must_use]
    pub fn finish_read(&self, at: MasterCycle, beat: VideoBeat, mapping: VideoReadMapping) -> u32 {
        debug_assert_eq!(at.0, self.state.base.at);
        self.read_port(beat, mapping.mode)
    }

    /// Raw physical contents of one video memory, without port effects.
    #[must_use]
    pub fn video_memory(&self, space: VideoSpace) -> &[u8] {
        match space {
            VideoSpace::Palette => self.palette.bytes(),
            VideoSpace::Vram => self.vram.bytes(),
            VideoSpace::Oam => self.oam.bytes(),
        }
    }

    /// Side-effect-free video bus peek through the live bank mapping.
    #[must_use]
    pub fn peek_port(&self, beat: VideoBeat) -> u32 {
        self.read_port(beat, self.video_mode())
    }

    fn read_port(&self, beat: VideoBeat, mode: u8) -> u32 {
        let Some((addr, _)) = location(beat, mode) else {
            return 0;
        };
        let mem = self.video_memory(beat.space);
        let mut bytes = [0; 4];
        for (i, byte) in bytes.iter_mut().take(beat.size as usize).enumerate() {
            if beat.lanes & (1 << i) != 0 {
                *byte = mem[addr + i];
            }
        }
        u32::from_le_bytes(bytes)
    }

    fn write_port(&mut self, beat: VideoBeat, mode: u8, value: u32) {
        let Some((addr, bank)) = location(beat, mode) else {
            return;
        };
        let mem = match beat.space {
            VideoSpace::Palette => &mut self.palette,
            VideoSpace::Vram => &mut self.vram,
            VideoSpace::Oam => &mut self.oam,
        };
        let data = value.to_le_bytes();
        if beat.size == Size::Byte {
            if beat.lanes & 1 != 0 && matches!(bank, BG_BUSY | PALETTE_BUSY) {
                let written = mem.write(addr & !1, &[data[0]; 2]);
                debug_assert!(written);
            }
            return;
        }
        for (i, byte) in data.into_iter().take(beat.size as usize).enumerate() {
            if beat.lanes & (1 << i) != 0 {
                let written = mem.set(addr + i, byte);
                debug_assert!(written);
            }
        }
    }

    /// Apply a register transaction after settling `at`. Undecoded read
    /// lanes are left for the board's open bus value.
    pub fn mmio(&mut self, at: MasterCycle, op: Mmio) -> MmioReply {
        debug_assert_eq!(at.0, self.state.base.at);
        match op {
            Mmio::Read { offset, size } => self.peek_mmio(offset, size),
            Mmio::Write {
                offset,
                size,
                value,
            } => {
                self.write_mmio(offset, size, value);
                MmioReply::default()
            }
        }
    }

    /// Read MMIO through the same decode without advancing the device.
    #[must_use]
    pub fn peek_mmio(&self, offset: u16, size: Size) -> MmioReply {
        let base = offset & !(size as u16 - 1);
        let mut reply = MmioReply::default();
        for lane in 0..size as u16 {
            let addr = base + lane;
            let reg = addr & !1;
            let value = match reg {
                6 => u16::from(self.state.base.line),
                0..=0xE | 0x48 | 0x4A | 0x50 | 0x52 => self.state.base.regs[usize::from(reg / 2)],
                _ => continue,
            };
            let byte = value.to_le_bytes()[usize::from(addr & 1)];
            reply.value |= u32::from(byte) << (lane * 8);
            reply.decoded_lanes |= 1 << lane;
        }
        reply
    }

    /// What [`Self::mmio`] reads on every later cycle before
    /// [`Self::next_strobe`], without settling the device.
    ///
    /// The line and the blanking flags only change at strobes. The line match
    /// flag changes on the cycle after a line begins, which is a strobe only
    /// if its interrupt is enabled.
    #[must_use]
    pub fn peek_unsettled(&self, offset: u16, size: Size) -> MmioReply {
        let mut reply = self.peek_mmio(offset, size);
        let base = &self.state.base;
        if base.cycle == 0 && offset & !(size as u16 - 1) == 4 {
            let matched = base.regs[2] >> 8 == u16::from(base.line);
            reply.value = reply.value & !4 | u32::from(matched) << 2;
        }
        reply
    }

    fn write_mmio(&mut self, offset: u16, size: Size, value: u32) {
        let base = offset & !(size as u16 - 1);
        let mut compare = false;
        for (lane, byte) in (0..size as u16).zip(value.to_le_bytes()) {
            let addr = base + lane;
            let reg = addr & !1;
            let mask = match reg {
                0 | 0xC..=0xE | 0x20..=0x2A | 0x2C | 0x30..=0x3A | 0x3C | 0x40..=0x46 | 0x4C => {
                    0xffff
                }
                2 => 1,
                4 => 0xff38,
                8..=0xA => 0xdfff,
                0x10..=0x1E => 0x01ff,
                0x2E | 0x3E => 0x0fff,
                0x48 | 0x4A => 0x3f3f,
                0x50 => 0x3fff,
                0x52 => 0x1f1f,
                0x54 => 0x001f,
                _ => continue,
            };
            // Upper halves of BG2X/BG3X have the same mask as BG2Y/BG3Y.
            let mask = if matches!(reg, 0x2A | 0x3A) {
                0x0fff
            } else {
                mask
            };
            let shift = (addr & 1) * 8;
            let write_mask = mask & (0xff << shift);
            let reg_value = &mut self.state.base.regs[usize::from(reg / 2)];
            *reg_value = (*reg_value & !write_mask) | ((u16::from(byte) << shift) & write_mask);
            compare |= reg == 4;
            self.mark_reference_write(reg);
        }
        if compare {
            self.compare_line();
        }
    }

    pub(super) fn sample_bg_halfword(&mut self, addr: u32) -> u16 {
        let addr = addr & !1;
        if addr < obj_boundary(self.video_mode()) {
            self.state.base.busy |= BG_BUSY;
            self.state.base.bg_data = halfword(&self.vram, addr);
        }
        self.state.base.bg_data
    }

    pub(super) fn sample_bg_byte(&mut self, addr: u32) -> u8 {
        self.sample_bg_halfword(addr).to_le_bytes()[(addr & 1) as usize]
    }

    pub(super) fn sample_obj_pattern(&mut self, addr: u32, pair8: bool) -> u16 {
        if addr < obj_boundary(self.video_mode()) {
            return 0;
        }
        self.state.base.busy |= OBJ_BUSY;
        if pair8 {
            halfword(&self.vram, addr)
        } else {
            u16::from(self.vram.get(addr as usize).unwrap_or(0))
        }
    }

    pub(super) fn sample_palette(&mut self, index: u16) -> u16 {
        self.state.base.busy |= PALETTE_BUSY;
        halfword(&self.palette, 2 * u32::from(index))
    }

    /// Physical palette color. Index 0 is returned as stored for either bank.
    #[must_use]
    pub fn palette_color(&self, obj: bool, index: u8) -> u16 {
        halfword(&self.palette, 2 * (256 * u32::from(obj) + u32::from(index)))
    }
}

pub(super) fn halfword(mem: &MemBlock, addr: u32) -> u16 {
    u16::from_le_bytes(halfword_bytes(mem, addr))
}

pub(super) fn halfword_bytes(mem: &MemBlock, addr: u32) -> [u8; 2] {
    let addr = addr as usize;
    [mem.bytes()[addr], mem.bytes()[addr + 1]]
}

fn location(beat: VideoBeat, mode: u8) -> Option<(usize, u8)> {
    let addr = beat.addr & !(beat.size as u32 - 1);
    let (offset, bank) = match beat.space {
        VideoSpace::Palette => (addr & 0x3ff, PALETTE_BUSY),
        VideoSpace::Oam => (addr & 0x3ff, OAM_BUSY),
        VideoSpace::Vram => {
            let boundary = obj_boundary(mode);
            let addr = addr & 0x1ffff;
            if addr >= 0x18000 {
                let alias = addr - 0x8000;
                if alias < boundary {
                    return None;
                }
                (alias, OBJ_BUSY)
            } else {
                (addr, if addr < boundary { BG_BUSY } else { OBJ_BUSY })
            }
        }
    };
    Some((offset as usize, bank))
}

pub(super) const fn obj_boundary(mode: u8) -> u32 {
    if mode < 3 { 0x10000 } else { 0x14000 }
}
