// SPDX-License-Identifier: MPL-2.0
//! # YUV converter of the tile accelerator
//!
//! ## Overview
//!
//! Decoded video arrives as macroblocks of 16 by 16 pixels with separate
//! planes for U, V and Y. The converter turns them into the YUV 4:2:2 texture
//! format and stores them in texture memory, not twiddled. The input is YUV
//! 4:2:0 or YUV 4:2:2. (official \[1] §3.8.1, confidence high)
//!
//! [`YuvConverter::feed`] takes the units of 32 bytes that a program sends to
//! the converter's part of the TA FIFO.
//!
//! ## Register map
//!
//! `TA_YUV_TEX_BASE`, `TA_YUV_TEX_CTRL` and `TA_YUV_TEX_CNT` of
//! `core_regs.rs`. The owner calls [`YuvConverter::start`] when a program
//! writes the first one.
//!
//! ## Behaviour and quirks
//!
//! 1. A macroblock of 4:2:0 input is 384 bytes: 64 of U, 64 of V, 256 of Y. A
//!    macroblock of 4:2:2 input is two halves of 256 bytes, each with 64 of U,
//!    64 of V and 128 of Y for 8 lines. The Y data is a sequence of blocks of
//!    8 by 8 pixels: left, right, then the lower pair. (official \[1] §3.8.1,
//!    confidence high)
//! 2. The upper 8 lines go to texture memory as soon as their Y data is
//!    complete, the lower 8 lines at the end of the macroblock. (official \[1]
//!    §3.8.1, confidence high)
//! 3. Two pixels become two halfwords: Y of the left pixel in bits 15:8 with
//!    U in bits 7:0, then Y of the right pixel with V. (official \[1] §3.6.1.2,
//!    confidence high)
//! 4. In 4:2:0 input a line of U and V serves two lines of pixels. Both lines
//!    get the same values here; whether the chip filters is U-5236.
//! 5. The macroblocks fill the texture from left to right and from top to
//!    bottom. With `YUV_Tex` = 0 they form one texture of `U size` + 1 by
//!    `V size` + 1 macroblocks; with 1 each is a texture of its own, one after
//!    the other. (official \[1] §3.8.1, confidence high)
//! 6. After the last macroblock the end of transfer interrupt comes, and the
//!    next one goes to the start address again. (official \[1] §3.8.1,
//!    confidence high) `TA_YUV_TEX_CNT` keeps the full count until then, which
//!    is provisional (U-5236).
//! 7. A write to `TA_YUV_TEX_BASE` clears the count and drops an incomplete
//!    macroblock. (official \[1] §3.8.1, confidence high)
//!
//! ## Known unknowns
//!
//! U-5236 and U-5841 (16 MiB NAOMI VRAM addressing).
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    developer documentation, 2 September 1999: §3.8.1 "YUV-data converter",
//!    §3.6.1.2 "YUV textures", and the register list of §8.4.
//! 2. `docs/research/naomi/README.md` §§1, 3, `docs/research/naomi/plan.md`
//!    §2.2, and `docs/unknowns/U-5841-naomi-vram-banks.md` (16 MiB CLX2 VRAM
//!    geometry, citing MAME `src/mame/sega/naomi.cpp:1313–1320,1532–1537` and
//!    Flycast `core/hw/pvr/pvr_mem.h:21–34`).

use top_state::Pod;

use crate::core_regs::{CoreRegs, TA_YUV_TEX_BASE, TA_YUV_TEX_CNT, TA_YUV_TEX_CTRL, TaYuvTexCtrl};
use crate::sb::{Interrupts, normal};
use crate::vram::{self, Path, TextureMemory, VramGeometry};

/// Bytes of one input unit.
pub const UNIT_BYTES: usize = 32;
/// Bytes of a U or V block of 8 by 8 values.
const CHROMA: usize = 64;
/// Bytes of the Y data of 8 lines.
const HALF_LUMA: usize = 128;
/// Bytes of a 4:2:0 macroblock.
const MACROBLOCK_420: usize = 2 * CHROMA + 2 * HALF_LUMA;
/// Bytes of half a 4:2:2 macroblock.
const HALF_422: usize = 2 * CHROMA + HALF_LUMA;
/// Bytes of a stored line of 16 texels.
const LINE: usize = 32;
/// Bytes of a stored macroblock.
const STORED: u32 = 512;
/// Bits of `TA_YUV_TEX_BASE`.
const BASE_MASK: u32 = 0x00FF_FFF8;

/// The converter's input buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct YuvConverter {
    #[id(1)]
    buffer: [u8; MACROBLOCK_420],
    /// Bytes in the buffer.
    #[id(2)]
    fill: u32,
    /// The upper half of the current macroblock is stored.
    #[id(3)]
    lower: bool,
}

impl Default for YuvConverter {
    fn default() -> Self {
        Self {
            buffer: [0; MACROBLOCK_420],
            fill: 0,
            lower: false,
        }
    }
}

impl YuvConverter {
    /// A write to `TA_YUV_TEX_BASE` (quirk 7).
    pub fn start(&mut self, regs: &mut CoreRegs) {
        *self = Self::default();
        regs.set_status(TA_YUV_TEX_CNT, 0);
    }

    /// Takes one unit and stores what it completes in `memory`, using
    /// Dreamcast 8 MiB VRAM geometry.
    ///
    /// # Panics
    ///
    /// When `memory` is shorter than [`vram::SIZE`].
    pub fn feed<M: TextureMemory + ?Sized>(
        &mut self,
        unit: &[u8; UNIT_BYTES],
        regs: &mut CoreRegs,
        memory: &mut M,
        irq: &mut Interrupts,
    ) {
        self.feed_with(unit, regs, memory, irq, VramGeometry::DREAMCAST);
    }

    /// Takes one unit and stores what it completes in `memory`, using
    /// `geometry` (`8 MiB` Dreamcast or `16 MiB` NAOMI).
    ///
    /// # Panics
    ///
    /// When `memory` is shorter than `geometry.bytes()`.
    pub fn feed_with<M: TextureMemory + ?Sized>(
        &mut self,
        unit: &[u8; UNIT_BYTES],
        regs: &mut CoreRegs,
        memory: &mut M,
        irq: &mut Interrupts,
        geometry: VramGeometry,
    ) {
        let ctrl = TaYuvTexCtrl(regs.read(TA_YUV_TEX_CTRL));
        let at = self.fill as usize;
        // A change of the format inside a macroblock can leave too much.
        let Some(room) = self.buffer.get_mut(at..at + UNIT_BYTES) else {
            self.fill = 0;
            self.lower = false;
            return;
        };
        room.copy_from_slice(unit);
        let filled = at + UNIT_BYTES;
        self.fill += 32;

        let (luma, chroma_line) = if ctrl.input_yuv422() {
            if filled < HALF_422 {
                return;
            }
            self.fill = 0;
            (2 * CHROMA, None)
        } else if self.lower {
            if filled < MACROBLOCK_420 {
                return;
            }
            self.fill = 0;
            (2 * CHROMA + HALF_LUMA, Some(4))
        } else {
            if filled < 2 * CHROMA + HALF_LUMA {
                return;
            }
            (2 * CHROMA, Some(0))
        };
        self.store_half(ctrl, luma, chroma_line, regs, memory, geometry);
        if self.lower {
            count(ctrl, regs, irq);
        }
        self.lower = !self.lower;
    }

    /// Stores 8 lines. `luma` is where their Y data starts in the buffer.
    /// `chroma_line` is the first U and V line when each serves two lines.
    fn store_half<M: TextureMemory + ?Sized>(
        &self,
        ctrl: TaYuvTexCtrl,
        luma: usize,
        chroma_line: Option<usize>,
        regs: &CoreRegs,
        memory: &mut M,
        geometry: VramGeometry,
    ) {
        let base = regs.read(TA_YUV_TEX_BASE) & BASE_MASK;
        let number = position(ctrl, regs.read(TA_YUV_TEX_CNT));
        let across = ctrl.u_size() + 1;
        let (origin, stride) = if ctrl.per_macroblock_texture() {
            (number * STORED, 32)
        } else {
            let row = number / across;
            (row * across * STORED + number % across * 32, across * 32)
        };
        let half = if self.lower { 8 } else { 0 };
        for line in 0..8_u32 {
            let to = base
                .wrapping_add(origin)
                .wrapping_add((half + line).wrapping_mul(stride));
            let line = line as usize;
            let chroma = chroma_line.map_or(line, |first| first + line / 2) * 8;
            let mut out = [0_u8; LINE];
            for (pair, texels) in out.chunks_exact_mut(4).enumerate() {
                // Pairs 0 to 3 lie in the left Y block, 4 to 7 in the right.
                let y = luma + pair / 4 * 64 + line * 8 + pair % 4 * 2;
                texels[0] = self.buffer[chroma + pair];
                texels[1] = self.buffer[y];
                texels[2] = self.buffer[CHROMA + chroma + pair];
                texels[3] = self.buffer[y + 1];
            }
            vram::write_with(memory, Path::Wide, to, &out, geometry);
        }
    }
}

/// Macroblocks of the whole transfer.
const fn total(ctrl: TaYuvTexCtrl) -> u32 {
    (ctrl.u_size() + 1) * (ctrl.v_size() + 1)
}

/// Number of the macroblock that comes after `stored` ones (quirk 6).
const fn position(ctrl: TaYuvTexCtrl, stored: u32) -> u32 {
    if stored >= total(ctrl) { 0 } else { stored }
}

/// Counts a stored macroblock (quirk 6).
fn count(ctrl: TaYuvTexCtrl, regs: &mut CoreRegs, irq: &mut Interrupts) {
    let stored = position(ctrl, regs.read(TA_YUV_TEX_CNT)) + 1;
    regs.set_status(TA_YUV_TEX_CNT, stored);
    if stored == total(ctrl) {
        irq.raise_normal(normal::YUV_DONE);
    }
}
