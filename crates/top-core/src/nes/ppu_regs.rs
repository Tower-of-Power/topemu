// SPDX-License-Identifier: MPL-2.0
//! Board-side adapter binding `top-ppu` (`RP2C02G` / `RP2C07` / `UA6538`) onto
//! `top-core::nes`'s `MemBlock` arenas (CIRAM, primary OAM, palette RAM) and
//! closed [`NesBoard`] pin contract (`ADR-0029` §§4, 5.1, 6.1).

use top_bus::av::{FrameSink, PixelCode};
use top_ppu::{ExtraSprites, Ppu, PpuBus, PpuRevision};
use top_state::{MemBlock, MemClass, MemId};
use top_time::NesTimingProfile;

pub use top_ppu::{
    DotEvent, NesVideoMetadata, PpuState as PpuRegState, current_dot_position,
    dots_until_next_frame_cut, palette_index,
};

#[cfg(test)]
use super::NromCart;
use super::{Mirroring, NesBoard, NesBoardTrait};

pub(crate) const PPU_MEM_PATH: [u8; 4] = [2, 0, 0, 0];
pub(crate) const PPU_CIRAM_KEY: u8 = 1;
pub(crate) const PPU_OAM_KEY: u8 = 2;
pub(crate) const PPU_PALETTE_KEY: u8 = 3;

const CIRAM_2K: usize = 2 * 1024;
const CIRAM_4K: usize = 4 * 1024;
const OAM_LEN: usize = 256;
const PALETTE_LEN: usize = 32;

/// NES PPU unit owning `top_ppu::PpuState` and the console's CIRAM, primary OAM,
/// and internal palette RAM `MemBlock`s.
pub struct PpuRegs {
    pub state: PpuRegState,
    pub ciram: MemBlock,
    pub oam: MemBlock,
    pub palette: MemBlock,
}

impl PpuRegs {
    /// Construct a cold-powered PPU with deterministic RAM blocks.
    #[must_use]
    pub fn cold(mirroring: Mirroring) -> Self {
        let ciram_len = if mirroring == Mirroring::FourScreen {
            CIRAM_4K
        } else {
            CIRAM_2K
        };
        let ciram = MemBlock::new(
            MemId {
                path: PPU_MEM_PATH,
                key: PPU_CIRAM_KEY,
            },
            MemClass::Volatile,
            ciram_len,
        );
        let oam = MemBlock::new(
            MemId {
                path: PPU_MEM_PATH,
                key: PPU_OAM_KEY,
            },
            MemClass::Volatile,
            OAM_LEN,
        );
        let palette = MemBlock::new(
            MemId {
                path: PPU_MEM_PATH,
                key: PPU_PALETTE_KEY,
            },
            MemClass::Volatile,
            PALETTE_LEN,
        );
        Self {
            state: PpuRegState::cold(),
            ciram,
            oam,
            palette,
        }
    }

    /// Reset PPU state while preserving `v` and palette RAM (`S-NES-PPU` §3).
    pub fn reset(&mut self) {
        self.state.reset_ppu();
    }

    /// Execute one standalone PPU dot without an external cartridge board
    /// (for direct register/timing tests).
    #[cfg(test)]
    pub fn tick_dot(&mut self, timing: NesTimingProfile) -> DotEvent {
        let rev = PpuRevision::from_timing(timing);
        let mut bus = LocalRamPpuBus {
            ciram: &mut self.ciram,
            oam: &mut self.oam,
            palette: &mut self.palette,
        };
        Ppu::tick_dot(&mut self.state, rev, 0, &mut bus, &mut ())
    }

    /// Advance the PPU by one dot on the live board without capturing video output.
    #[cfg(test)]
    pub(crate) fn tick_dot_on_bus(
        &mut self,
        timing: NesTimingProfile,
        board: &mut impl NesBoardTrait,
        m2_cycle: u64,
    ) -> DotEvent {
        self.tick_dot_with_sink(timing, 0, board, m2_cycle, &mut ())
    }

    /// Advance the PPU by one dot at absolute NES tick `at_tick`, driving the
    /// board's PPU pins and emitting canonical `SourceId::NesPpu` dots to `sink`.
    pub(crate) fn tick_dot_with_sink(
        &mut self,
        timing: NesTimingProfile,
        at_tick: u64,
        board: &mut impl NesBoardTrait,
        m2_cycle: u64,
        sink: &mut impl FrameSink,
    ) -> DotEvent {
        let rev = PpuRevision::from_timing(timing);
        let (state, mut bus) = self.dot_bus(board, m2_cycle);
        Ppu::tick_dot(state, rev, at_tick, &mut bus, sink)
    }

    pub(super) fn tick_dot_into(
        &mut self,
        revision: PpuRevision,
        board: &mut impl NesBoardTrait,
        m2_cycle: u64,
        pixel: &mut PixelCode,
    ) -> DotEvent {
        let (state, mut bus) = self.dot_bus(board, m2_cycle);
        Ppu::tick_dot_with(state, revision, &mut bus, |code| *pixel = code)
    }

    fn dot_bus<'a, B: NesBoardTrait>(
        &'a mut self,
        board: &'a mut B,
        m2_cycle: u64,
    ) -> (&'a mut PpuRegState, BoardPpuBus<'a, B>) {
        let bus = BoardPpuBus {
            ciram: &mut self.ciram,
            oam: &mut self.oam,
            palette: &mut self.palette,
            board,
            m2_cycle,
        };
        (&mut self.state, bus)
    }

    /// Pixel of a sprite beyond the hardware limit at the dot about to run.
    pub(crate) fn extra_sprite_pixel(
        &self,
        extra: &mut ExtraSprites,
        timing: NesTimingProfile,
    ) -> Option<PixelCode> {
        extra.before_dot(&self.state, PpuRevision::from_timing(timing), |index| {
            self.palette.get(index).unwrap_or(0)
        })
    }

    /// Let `extra` follow the dot that just ran, reading OAM and the board
    /// without side effects.
    pub(crate) fn follow_extra_sprites(
        &self,
        extra: &mut ExtraSprites,
        board: &impl NesBoardTrait,
    ) {
        extra.after_dot(
            &self.state,
            |index| self.oam.get(usize::from(index)).unwrap_or(0),
            |addr| board.peek_sprite_pattern(addr, ciram_window(&self.ciram, addr)),
        );
    }

    /// CPU read of a PPU register `$2000–$3FFF` (mirrored every 8 bytes).
    pub(crate) fn read_reg_on_bus(
        &mut self,
        addr: u16,
        timing: NesTimingProfile,
        board: &mut impl NesBoardTrait,
        m2_cycle: u64,
    ) -> u8 {
        let rev = PpuRevision::from_timing(timing);
        let mut bus = BoardPpuBus {
            ciram: &mut self.ciram,
            oam: &mut self.oam,
            palette: &mut self.palette,
            board,
            m2_cycle,
        };
        Ppu::read_reg(&mut self.state, addr, rev, &mut bus)
    }

    #[cfg(test)]
    pub(crate) fn read_reg(&mut self, addr: u16, timing: NesTimingProfile, cart: &NromCart) -> u8 {
        let rev = PpuRevision::from_timing(timing);
        let mut bus = PeekCartPpuBus {
            ciram: &self.ciram,
            oam: &self.oam,
            palette: &self.palette,
            cart,
        };
        Ppu::read_reg(&mut self.state, addr, rev, &mut bus)
    }

    /// CPU write to a PPU register `$2000–$3FFF` (mirrored every 8 bytes).
    pub(crate) fn write_reg_on_bus(
        &mut self,
        addr: u16,
        value: u8,
        timing: NesTimingProfile,
        board: &mut impl NesBoardTrait,
        m2_cycle: u64,
    ) {
        let rev = PpuRevision::from_timing(timing);
        let mut bus = BoardPpuBus {
            ciram: &mut self.ciram,
            oam: &mut self.oam,
            palette: &mut self.palette,
            board,
            m2_cycle,
        };
        Ppu::write_reg(&mut self.state, addr, value, rev, &mut bus);
    }

    #[cfg(test)]
    pub(crate) fn write_reg(
        &mut self,
        addr: u16,
        value: u8,
        timing: NesTimingProfile,
        board: &mut impl NesBoardTrait,
    ) {
        self.write_reg_on_bus(addr, value, timing, board, 0);
    }

    /// Side-effect-free peek of a PPU CPU-facing register (`$2000–$3FFF`).
    #[must_use]
    pub fn peek_reg(&self, addr: u16) -> u8 {
        let bus = PeekOnlyPpuBus {
            oam: &self.oam,
            palette: &self.palette,
        };
        Ppu::peek_reg(&self.state, addr, &bus)
    }

    /// Side-effect-free peek of 14-bit PPU address space (`$0000–$3FFF`).
    #[must_use]
    pub fn peek_ppu(&self, addr14: u16, board: &NesBoard) -> u8 {
        let addr = addr14 & 0x3fff;
        if addr < 0x3f00 {
            board.peek_ppu(addr, ciram_window(&self.ciram, addr))
        } else {
            let pal_idx = palette_index(addr);
            self.palette.get(pal_idx).unwrap_or(0) & 0x3f
        }
    }

    /// Side-effect-free peek of primary OAM byte `index` (attribute bits 4:2 masked).
    #[must_use]
    pub fn peek_oam(&self, index: u8) -> u8 {
        let idx = usize::from(index);
        let value = self.oam.get(idx).unwrap_or(0);
        if (idx & 3) == 2 { value & 0xe3 } else { value }
    }

    /// Side-effect-free peek of palette RAM entry `0..=31` (aliases resolved).
    #[must_use]
    pub fn peek_palette(&self, index: u8) -> u8 {
        let pal_idx = palette_index(0x3f00 | u16::from(index));
        self.palette.get(pal_idx).unwrap_or(0) & 0x3f
    }

    /// The `(line, dot)` of the most recently executed PPU dot (or `(0, 0)` at power-on).
    #[must_use]
    pub const fn current_dot_position(&self, timing: NesTimingProfile) -> (u16, u16) {
        current_dot_position(&self.state, timing)
    }

    /// Dots remaining from the current next-to-run `(line, dot)` until the next
    /// exclusive `VBlank` frame cut `(vblank_line, 1)` (at least 1 dot).
    #[must_use]
    pub const fn dots_until_next_frame_cut(&self, timing: NesTimingProfile) -> u64 {
        dots_until_next_frame_cut(&self.state, timing)
    }

    /// Canonical `NESV` v1 video metadata for the active/just-completed field.
    #[must_use]
    pub const fn video_metadata(&self, timing: NesTimingProfile) -> NesVideoMetadata {
        self.state.video_metadata(timing)
    }
}

fn ciram_window_start(ciram: &MemBlock, addr14: u16) -> usize {
    // Preserve the single 4 KiB Core1 block for legacy four-screen images.
    if ciram.len() == CIRAM_4K {
        usize::from(addr14 & 0x0800)
    } else {
        0
    }
}

fn ciram_window(ciram: &MemBlock, addr14: u16) -> &[u8; CIRAM_2K] {
    let start = ciram_window_start(ciram, addr14);
    ciram.bytes()[start..start + CIRAM_2K]
        .try_into()
        .expect("fixed Core1 nametable RAM window")
}

struct BoardPpuBus<'a, B: NesBoardTrait> {
    ciram: &'a mut MemBlock,
    oam: &'a mut MemBlock,
    palette: &'a mut MemBlock,
    board: &'a mut B,
    m2_cycle: u64,
}

impl<B: NesBoardTrait> PpuBus for BoardPpuBus<'_, B> {
    fn observe_addr(&mut self, addr14: u16) {
        self.board.observe_ppu_addr(addr14 & 0x3fff, self.m2_cycle);
    }

    fn read_vram(&mut self, addr14: u16) -> u8 {
        let addr = addr14 & 0x3fff;
        let window = ciram_window(self.ciram, addr);
        self.board.read_ppu(addr, window, self.m2_cycle)
    }

    fn read_background(&mut self, addr14: u16) -> u8 {
        let addr = addr14 & 0x3fff;
        self.board
            .read_background(addr, ciram_window(self.ciram, addr), self.m2_cycle)
    }

    fn write_vram(&mut self, addr14: u16, value: u8) {
        let addr = addr14 & 0x3fff;
        let start = ciram_window_start(self.ciram, addr);
        let original = ciram_window(self.ciram, addr);
        let mut scratch = *original;
        self.board
            .write_ppu(addr, value, &mut scratch, self.m2_cycle);
        if &scratch != original {
            let written = self.ciram.write(start, &scratch);
            debug_assert!(written);
        }
    }

    fn read_oam(&self, index: u8) -> u8 {
        self.oam.get(usize::from(index)).unwrap_or(0)
    }

    fn write_oam(&mut self, index: u8, value: u8) {
        let written = self.oam.set(usize::from(index), value);
        debug_assert!(written);
    }

    fn read_palette(&self, index: usize) -> u8 {
        self.palette.get(index & 0x1f).unwrap_or(0) & 0x3f
    }

    fn write_palette(&mut self, index: usize, value: u8) {
        let written = self.palette.set(index & 0x1f, value & 0x3f);
        debug_assert!(written);
    }
}

#[cfg(test)]
struct LocalRamPpuBus<'a> {
    ciram: &'a mut MemBlock,
    oam: &'a mut MemBlock,
    palette: &'a mut MemBlock,
}

#[cfg(test)]
impl PpuBus for LocalRamPpuBus<'_> {
    fn observe_addr(&mut self, _addr14: u16) {}

    fn read_vram(&mut self, addr14: u16) -> u8 {
        let addr = addr14 & 0x3fff;
        if addr < 0x2000 {
            0
        } else {
            self.ciram
                .get(usize::from(addr & 0x07ff) % self.ciram.len())
                .unwrap_or(0)
        }
    }

    fn write_vram(&mut self, addr14: u16, value: u8) {
        let addr = addr14 & 0x3fff;
        if addr >= 0x2000 {
            let idx = usize::from(addr & 0x07ff) % self.ciram.len();
            let written = self.ciram.set(idx, value);
            debug_assert!(written);
        }
    }

    fn read_oam(&self, index: u8) -> u8 {
        self.oam.get(usize::from(index)).unwrap_or(0)
    }

    fn write_oam(&mut self, index: u8, value: u8) {
        let written = self.oam.set(usize::from(index), value);
        debug_assert!(written);
    }

    fn read_palette(&self, index: usize) -> u8 {
        self.palette.get(index & 0x1f).unwrap_or(0) & 0x3f
    }

    fn write_palette(&mut self, index: usize, value: u8) {
        let written = self.palette.set(index & 0x1f, value & 0x3f);
        debug_assert!(written);
    }
}

#[cfg(test)]
struct PeekCartPpuBus<'a> {
    ciram: &'a MemBlock,
    oam: &'a MemBlock,
    palette: &'a MemBlock,
    cart: &'a NromCart,
}

#[cfg(test)]
impl PpuBus for PeekCartPpuBus<'_> {
    fn observe_addr(&mut self, _addr14: u16) {}

    fn read_vram(&mut self, addr14: u16) -> u8 {
        let addr = addr14 & 0x3fff;
        self.cart.peek_ppu(addr, ciram_window(self.ciram, addr))
    }

    fn write_vram(&mut self, _addr14: u16, _value: u8) {}

    fn read_oam(&self, index: u8) -> u8 {
        self.oam.get(usize::from(index)).unwrap_or(0)
    }

    fn write_oam(&mut self, _index: u8, _value: u8) {}

    fn read_palette(&self, index: usize) -> u8 {
        self.palette.get(index & 0x1f).unwrap_or(0) & 0x3f
    }

    fn write_palette(&mut self, _index: usize, _value: u8) {}
}

struct PeekOnlyPpuBus<'a> {
    oam: &'a MemBlock,
    palette: &'a MemBlock,
}

impl PpuBus for PeekOnlyPpuBus<'_> {
    fn observe_addr(&mut self, _addr14: u16) {}

    fn read_vram(&mut self, _addr14: u16) -> u8 {
        0
    }

    fn write_vram(&mut self, _addr14: u16, _value: u8) {}

    fn read_oam(&self, index: u8) -> u8 {
        self.oam.get(usize::from(index)).unwrap_or(0)
    }

    fn write_oam(&mut self, _index: u8, _value: u8) {}

    fn read_palette(&self, index: usize) -> u8 {
        self.palette.get(index & 0x1f).unwrap_or(0) & 0x3f
    }

    fn write_palette(&mut self, _index: usize, _value: u8) {}
}
