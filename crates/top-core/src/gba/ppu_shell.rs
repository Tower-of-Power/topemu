// SPDX-License-Identifier: MPL-2.0
//! Counter-only video attachment for the initial board cut.

use top_agb_ppu::ports::{
    AgbPixelSink, Mmio, MmioReply, PortGrant, PortOp, PpuSignals, VideoBeat, VideoSpace,
};
use top_bus::Size;
use top_state::{MemBlock, Pod};
use top_time::gba::MasterCycle;

use super::board::{mask, ram, ram_access};

const LINE: u64 = 1232;
const HBLANK: u64 = 1007;

#[derive(Clone, Copy, Pod)]
pub(super) struct Raster {
    #[id(1)]
    line: u8,
    #[id(2)]
    next_line: u64,
    #[id(3)]
    compare: Option<u64>,
    #[id(4)]
    irq: u16,
    #[id(5)]
    irq_at: Option<u64>,
    #[id(6)]
    regs: [u16; 43],
}

pub(super) struct PpuShell {
    pub(super) raster: Raster,
    pub(super) palette: MemBlock,
    pub(super) vram: MemBlock,
    pub(super) oam: MemBlock,
}

impl PpuShell {
    pub(super) fn new() -> Self {
        Self {
            raster: Raster::cold(0),
            palette: ram(3, 1024),
            vram: ram(4, 96 * 1024),
            oam: ram(5, 1024),
        }
    }

    pub(super) fn next_deadline(&self) -> Option<MasterCycle> {
        let r = &self.raster;
        let hblank = (r.regs[2] & 2 == 0).then(|| r.next_line.saturating_sub(LINE - HBLANK));
        r.compare
            .into_iter()
            .chain(r.irq_at)
            .chain(hblank)
            .chain(core::iter::once(r.next_line))
            .min()
            .map(MasterCycle)
    }

    pub(super) fn next_field_edge(&self) -> MasterCycle {
        let r = &self.raster;
        let lines = (159 + 228 - u64::from(r.line)) % 228;
        MasterCycle(r.next_line + lines * LINE)
    }

    pub(super) fn advance_edge(
        &mut self,
        MasterCycle(at): MasterCycle,
        _: &mut impl AgbPixelSink,
    ) -> PpuSignals {
        let r = &mut self.raster;
        let mut signal = PpuSignals::default();
        if r.irq_at == Some(at) {
            signal.irq_bits = r.irq;
            r.irq_at = None;
            r.irq = 0;
        }
        if r.next_line == at {
            r.line = (r.line + 1) % 228;
            r.regs[2] &= !2;
            if r.line == 160 {
                r.regs[2] |= 1;
                signal.vblank = true;
                if r.regs[2] & 8 != 0 {
                    r.post_irq(at, 1);
                }
            } else if r.line == 227 {
                r.regs[2] &= !1;
            }
            r.compare = Some(at + 1);
            r.next_line += LINE;
        }
        if r.compare == Some(at) {
            r.compare = None;
            r.compare(at);
        }
        if r.regs[2] & 2 == 0 && at == r.next_line.saturating_sub(LINE - HBLANK) {
            r.regs[2] |= 2;
            signal.hblank = r.line < 160;
            if r.regs[2] & 16 != 0 {
                r.post_irq(at, 2);
            }
        }
        signal
    }

    pub(super) const fn try_port(&self, _: MasterCycle, _: VideoBeat) -> PortGrant {
        PortGrant::Ready
    }

    pub(super) const fn begin_read(&self) -> u8 {
        (self.raster.regs[0] & 7) as u8
    }

    pub(super) const fn try_read_port(&self, at: MasterCycle, beat: VideoBeat, _: u8) -> PortGrant {
        self.try_port(at, beat)
    }

    pub(super) fn finish_read(&self, _: MasterCycle, beat: VideoBeat, mode: u8) -> u32 {
        Self::port(beat, mode).map_or(0, |(space, address, _)| {
            super::board::read_bytes(self.memory(space).bytes(), address, beat.size)
        })
    }

    pub(super) fn peek_port(&self, beat: VideoBeat) -> u32 {
        self.finish_read(MasterCycle(0), beat, self.begin_read())
    }

    pub(super) fn apply_port(&mut self, _: MasterCycle, beat: VideoBeat, op: PortOp) -> u32 {
        let PortOp::Write(mut value) = op else {
            return self.peek_port(beat);
        };
        let Some((space, mut address, byte_write)) = Self::port(beat, self.begin_read()) else {
            return 0;
        };
        let mut size = beat.size;
        if size == Size::Byte {
            if !byte_write {
                return 0;
            }
            address &= !1;
            size = Size::Word;
            value = (value & 0xff) * 0x101;
        }
        let block = match space {
            VideoSpace::Palette => &mut self.palette,
            VideoSpace::Vram => &mut self.vram,
            VideoSpace::Oam => &mut self.oam,
        };
        ram_access(block, address, size, Some(value))
    }

    fn memory(&self, space: VideoSpace) -> &MemBlock {
        match space {
            VideoSpace::Palette => &self.palette,
            VideoSpace::Vram => &self.vram,
            VideoSpace::Oam => &self.oam,
        }
    }

    fn port(beat: VideoBeat, mode: u8) -> Option<(VideoSpace, usize, bool)> {
        let address = beat.addr as usize;
        let (index, byte_write) = match beat.space {
            VideoSpace::Palette => (address & 0x3ff, true),
            VideoSpace::Oam => (address & 0x3ff, false),
            VideoSpace::Vram => {
                let mut index = address & 0x1ffff;
                if index >= 0x18000 {
                    if (3..=5).contains(&mode) && index < 0x1c000 {
                        return None;
                    }
                    index -= 0x8000;
                }
                (index, index < if mode < 3 { 0x10000 } else { 0x14000 })
            }
        };
        Some((beat.space, index, byte_write))
    }

    pub(super) fn peek_mmio(&self, offset: u16, size: Size) -> MmioReply {
        let mut reply = MmioReply::default();
        for lane in 0..size as u16 {
            let at = offset + lane;
            let index = usize::from(at / 2);
            let reg = match at & !1 {
                6 => u16::from(self.raster.line),
                0..=0xe | 0x48 | 0x4a | 0x50 | 0x52 => self.raster.regs[index],
                _ => continue,
            };
            reply.decoded_lanes |= 1 << lane;
            reply.value |= u32::from(reg.to_le_bytes()[usize::from(at & 1)]) << (8 * lane);
        }
        reply
    }

    pub(super) fn mmio(&mut self, MasterCycle(at): MasterCycle, op: Mmio) -> MmioReply {
        let Mmio::Write {
            offset,
            size,
            value,
        } = op
        else {
            if let Mmio::Read { offset, size } = op {
                return self.peek_mmio(offset, size);
            }
            return MmioReply::default();
        };
        for lane in 0..size as u16 {
            let address = offset + lane;
            let index = usize::from(address / 2);
            let write_mask = match address & !1 {
                0 | 0xc | 0xe | 0x20..=0x26 | 0x30..=0x36 | 0x40..=0x46 | 0x4c => 0xffff,
                2 => 1,
                4 => 0xff38,
                8 | 0xa => 0xdfff,
                0x10..=0x1e => 0x01ff,
                0x28 | 0x2c | 0x38 | 0x3c => 0xffff,
                0x2a | 0x2e | 0x3a | 0x3e => 0x0fff,
                0x48 | 0x4a => 0x3f3f,
                0x50 => 0x3fff,
                0x52 => 0x1f1f,
                0x54 => 0x001f,
                _ => continue,
            };
            let shift = 8 * (address & 1);
            let lanes = (0xff << shift) & write_mask;
            let bits = (((value >> (8 * lane)) & mask(Size::Byte)) as u16) << shift;
            self.raster.regs[index] = (self.raster.regs[index] & !lanes) | (bits & lanes);
        }
        if offset <= 5 && offset + size as u16 > 5 {
            self.raster.compare(at);
        }
        MmioReply::default()
    }
}

impl Raster {
    pub(super) fn cold(at: u64) -> Self {
        let mut regs = [0; 43];
        regs[2] = 3;
        for offset in [0x20, 0x26, 0x30, 0x36] {
            regs[offset / 2] = 0x0100;
        }
        Self {
            line: 225,
            next_line: at + 226,
            compare: None,
            irq: 0,
            irq_at: None,
            regs,
        }
    }

    fn compare(&mut self, at: u64) {
        let status = self.regs[2];
        let matched = status >> 8 == u16::from(self.line);
        self.regs[2] = (status & !4) | (u16::from(matched) << 2);
        if matched && status & 0x24 == 0x20 {
            self.post_irq(at, 4);
        }
    }

    fn post_irq(&mut self, at: u64, bits: u16) {
        self.irq |= bits;
        self.irq_at = Some(at + 1);
    }

    pub(super) fn valid(&self, next: u64) -> bool {
        self.line < 228
            && (next..=next + LINE).contains(&self.next_line)
            && self.compare.is_none_or(|at| at == next)
            && self.irq_at.is_none_or(|at| at == next)
            && self.irq <= 7
            && (self.irq == 0) == self.irq_at.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::{MasterCycle, Mmio, PortOp, PpuShell, Size, VideoBeat, VideoSpace};

    #[test]
    fn held_read_keeps_its_original_vram_mapping() {
        let mut ppu = PpuShell::new();
        let beat = VideoBeat {
            addr: 0x0601_8000,
            space: VideoSpace::Vram,
            lanes: 15,
            size: Size::Long,
        };
        ppu.apply_port(MasterCycle(0), beat, PortOp::Write(0x89ab_cdef));
        let mapping = ppu.begin_read();
        ppu.mmio(
            MasterCycle(1),
            Mmio::Write {
                offset: 0,
                size: Size::Word,
                value: 3,
            },
        );

        // The tile-mode mirror resolves at issue. A live mode-3 read
        // instead addresses the bitmap-mode hole and returns zero.
        assert_eq!(ppu.finish_read(MasterCycle(2), beat, mapping), 0x89ab_cdef);
        assert_eq!(ppu.peek_port(beat), 0);
    }
}
