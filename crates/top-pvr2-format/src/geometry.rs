// SPDX-License-Identifier: MPL-2.0
//! # CLX2 texture memory (VRAM) geometry
//!
//! ## Overview
//!
//! Each `PowerVR2` / CLX2 graphics core accesses its local SDRAM through two
//! views in physical address space:
//!
//! - **64-bit wide view** (`0400_0000`): consecutive 32-bit words interleave
//!   between the two 32-bit SDRAM banks, presenting textures contiguously.
//! - **32-bit narrow view** (`0500_0000`): the two 4 MiB banks appear back to
//!   back within each 8 MiB page, used for frame buffers, region arrays,
//!   object lists, and ISP/TSP parameters.
//!
//! Sega Dreamcast and Sammy Atomiswave populate **8 MiB** (`0080_0000` bytes:
//! one 8 MiB page of two 4 MiB banks). Sega NAOMI and each CLX2 on NAOMI 2
//! populate **16 MiB** (`0100_0000` bytes: two 8 MiB pages, each with two
//! 4 MiB banks). (Dreamcast 8 MiB: official \[1] §2.4, confidence high; NAOMI
//! 16 MiB population and page/bank layout: single-source \[2]\[3], tracked in
//! U-5841)
//!
//! [`VramGeometry`] carries this physical capacity cleanly through format
//! helpers, Holly (`top-holly`), and the renderer (`top-pvr2`) without
//! altering Dreamcast's default 8 MiB behaviour or saved-state layouts.
//!
//! ## Physical populations
//!
//! | Constant | Size | Pages | Bank size | Wrap mask | Systems |
//! |---|---|---|---|---|---|
//! | [`VramGeometry::DREAMCAST`] | 8 MiB (`0080_0000`) | 1 | 4 MiB | `007F_FFFF` | Dreamcast, Atomiswave |
//! | [`VramGeometry::NAOMI`] | 16 MiB (`0100_0000`) | 2 | 4 MiB | `00FF_FFFF` | NAOMI, NAOMI 2 (per CLX2) |
//!
//! ## Behaviour and quirks
//!
//! 1. **Page and bank bits in the 16 MiB narrow view (U-5841).** Bit 23
//!    selects the 8 MiB page (`0000_0000` vs `0080_0000`) and bit 22 selects
//!    the 4 MiB bank inside that page (`0000_0000` vs `0040_0000` in page 0;
//!    `0080_0000` vs `00C0_0000` in page 1). Thus narrow offsets `0040_0000`,
//!    `0080_0000`, and `00C0_0000` map to wide offsets `0000_0004`,
//!    `0080_0000`, and `0080_0004` respectively. On 8 MiB
//!    ([`VramGeometry::DREAMCAST`]) bit 23 is masked away so every offset
//!    wraps modulo 8 MiB identically to the console model. (single-source \[3],
//!    working hypothesis per U-5841)
//! 2. **Byte lanes.** Bytes and halfwords retain their offset (`offset & 3`)
//!    inside their 32-bit word on both views. (follows from bank layout,
//!    confidence high)
//! 3. **Encoded register widths.** `TextureControl::address` (21 bits × 8 B),
//!    `ListPointer`, `ObjectEntry::Link`, `REGION_BASE`, `TA_OL_BASE`,
//!    `TA_ISP_BASE`, `TA_YUV_TEX_BASE`, `FB_R_SOF1/2`, and `FB_W_SOF1/2`
//!    bits 23:2 already span 16 MiB natively. `FB_W_SOF1/2` bit 24 remains
//!    free above bit 23 to select render-to-texture (64-bit wide path) versus
//!    display frame buffer (32-bit narrow path); [`VramGeometry::place_fb_write`]
//!    takes that path flag explicitly so a write wrapping past 16 MiB cannot
//!    flip bit 24. (official \[1] §3.4.10, §8.4.2; NAOMI 16 MiB single-source
//!    \[2]\[3])
//!
//! ## Known unknowns
//!
//! - U-5841: hardware verification of bit 22 vs bit 23 bank/page selection in
//!   the 16 MiB NAOMI narrow VRAM view.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    2 September 1999: §2.4 "Texture memory", §3.4.10, §8.4.2.
//! 2. MAME at `163c0f30944484b8689670514e2d4e06ffbf1f40`,
//!    `src/mame/sega/naomi.cpp:1313–1320,1532–1537` (NAOMI and NAOMI 2 16 MiB
//!    CLX2 VRAM map), audited in `docs/research/naomi/README.md` §§1, 3 and
//!    `docs/research/naomi/plan.md` §2.2.
//! 3. Flycast at `fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc`,
//!    `core/hw/pvr/pvr_mem.h:21–34` (coherent page/bank translation keeping
//!    bit 22 as bank selector inside each 8 MiB page), audited in
//!    `docs/research/naomi/README.md` §3 and
//!    `docs/unknowns/U-5841-naomi-vram-banks.md`.

use top_state::Pod;

use crate::texture::{BANK_SIZE, SIZE};

/// Size in bytes of one 8 MiB VRAM page (two interleaved 4 MiB SDRAM banks).
pub const PAGE_SIZE: u32 = SIZE;
/// Size in bytes of a 16 MiB NAOMI / NAOMI 2 CLX2 texture memory store.
pub const NAOMI_SIZE: u32 = 2 * PAGE_SIZE;

const PAGE_MASK: u32 = PAGE_SIZE - 1;

/// Physical texture memory (VRAM) population fitted to a CLX2 graphics core.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum VramGeometry {
    /// 8 MiB (`0x0080_0000` bytes: one 8 MiB page of two 4 MiB banks),
    /// as fitted on Sega Dreamcast and Sammy Atomiswave.
    #[default]
    Mib8 = 0,
    /// 16 MiB (`0x0100_0000` bytes: two 8 MiB pages, each with two 4 MiB
    /// banks), as fitted on each CLX2 of Sega NAOMI and NAOMI 2.
    Mib16 = 1,
}

impl VramGeometry {
    /// Sega Dreamcast (and Atomiswave) physical VRAM population (8 MiB).
    pub const DREAMCAST: Self = Self::Mib8;
    /// Sega NAOMI and NAOMI 2 per-CLX2 physical VRAM population (16 MiB).
    pub const NAOMI: Self = Self::Mib16;

    /// Populated VRAM capacity in bytes (`0x0080_0000` or `0x0100_0000`).
    #[must_use]
    pub const fn bytes(self) -> u32 {
        match self {
            Self::Mib8 => PAGE_SIZE,
            Self::Mib16 => NAOMI_SIZE,
        }
    }

    /// Populated VRAM capacity in bytes as `usize`.
    #[must_use]
    pub const fn bytes_usize(self) -> usize {
        self.bytes() as usize
    }

    /// Number of 32-bit words in VRAM (`0x0020_0000` or `0x0040_0000`).
    #[must_use]
    pub const fn words(self) -> u32 {
        self.bytes() / 4
    }

    /// Byte-address wrap mask (`0x007F_FFFF` for 8 MiB, `0x00FF_FFFF` for
    /// 16 MiB).
    #[must_use]
    pub const fn mask(self) -> u32 {
        self.bytes() - 1
    }

    /// 32-bit word-aligned address wrap mask (`0x007F_FFFC` for 8 MiB,
    /// `0x00FF_FFFC` for 16 MiB).
    #[must_use]
    pub const fn word_mask(self) -> u32 {
        self.mask() & !3
    }

    /// 32-byte block-aligned address wrap mask (`0x007F_FFE0` for 8 MiB,
    /// `0x00FF_FFE0` for 16 MiB).
    #[must_use]
    pub const fn block_mask(self) -> u32 {
        self.mask() & !0x1F
    }

    /// Size in bytes of one 32-bit SDRAM bank within an 8 MiB page (4 MiB,
    /// quirk 1, U-5841).
    #[must_use]
    pub const fn bank_size(self) -> u32 {
        BANK_SIZE
    }

    /// Size in bytes of one 8 MiB page (two interleaved 4 MiB banks, quirk 1,
    /// U-5841).
    #[must_use]
    pub const fn page_size(self) -> u32 {
        PAGE_SIZE
    }

    /// Number of 8 MiB pages populated (`1` for Dreamcast, `2` for NAOMI).
    #[must_use]
    pub const fn pages(self) -> u32 {
        match self {
            Self::Mib8 => 1,
            Self::Mib16 => 2,
        }
    }

    /// Resolves an exact byte capacity to a supported VRAM geometry.
    #[must_use]
    pub const fn from_bytes(bytes: u32) -> Option<Self> {
        match bytes {
            PAGE_SIZE => Some(Self::Mib8),
            NAOMI_SIZE => Some(Self::Mib16),
            _ => None,
        }
    }

    /// Infers the VRAM geometry from a backing slice length:
    /// [`Self::NAOMI`] when `len >= 16 MiB`, otherwise [`Self::DREAMCAST`].
    #[must_use]
    pub const fn from_memory_len(len: usize) -> Self {
        if len >= NAOMI_SIZE as usize {
            Self::Mib16
        } else {
            Self::Mib8
        }
    }

    /// Wraps a byte offset into the populated physical VRAM range.
    #[must_use]
    pub const fn wrap(self, offset: u32) -> u32 {
        offset & self.mask()
    }

    /// Wraps and word-aligns a byte offset into the populated physical VRAM
    /// range.
    #[must_use]
    pub const fn wrap_word(self, offset: u32) -> u32 {
        offset & self.word_mask()
    }

    /// Whether `offset` lies inside the unmirrored physical VRAM range.
    #[must_use]
    pub const fn contains(self, offset: u32) -> bool {
        offset < self.bytes()
    }

    /// 8 MiB page index (`0` or `1`) of `offset` on either view (quirk 1,
    /// U-5841). Always `0` on [`Self::DREAMCAST`].
    #[must_use]
    pub const fn page(self, offset: u32) -> u32 {
        (self.wrap(offset) >> 23) & 1
    }

    /// 4 MiB bank index (`0` or `1`) of `offset` inside its 8 MiB page on the
    /// 32-bit narrow view (bit 22, quirk 1, U-5841).
    #[must_use]
    pub const fn narrow_bank(self, offset: u32) -> u32 {
        (self.wrap(offset) >> 22) & 1
    }

    /// 4 MiB bank index (`0` or `1`) of `offset` inside its 8 MiB page on the
    /// 64-bit wide view (bit 2, quirk 1).
    #[must_use]
    pub const fn wide_bank(self, offset: u32) -> u32 {
        (self.wrap(offset) >> 2) & 1
    }

    /// Converts a byte offset in the 64-bit wide view to the byte offset of
    /// the same cell in the 32-bit narrow view (quirk 1, U-5841).
    #[must_use]
    pub const fn view64_to_view32(self, offset: u32) -> u32 {
        let offset = self.wrap(offset);
        let page = offset & !PAGE_MASK;
        let in_page = offset & PAGE_MASK;
        let bank = (in_page >> 2) & 1;
        page | (bank * BANK_SIZE + ((in_page >> 3) << 2) + (in_page & 3))
    }

    /// Converts a byte offset in the 32-bit narrow view to the byte offset of
    /// the same cell in the 64-bit wide view; the exact inverse of
    /// [`Self::view64_to_view32`] modulo [`Self::bytes`] (quirk 1, U-5841).
    #[must_use]
    pub const fn view32_to_view64(self, offset: u32) -> u32 {
        let offset = self.wrap(offset);
        let page = offset & !PAGE_MASK;
        let in_page = offset & PAGE_MASK;
        let bank = in_page / BANK_SIZE;
        let in_bank = in_page & (BANK_SIZE - 1);
        page | (((in_bank >> 2) << 3) + bank * 4 + (in_bank & 3))
    }

    /// Backing-store index (in 64-bit wide order) of a byte at `offset` on
    /// the 64-bit wide path.
    #[must_use]
    pub const fn place_wide(self, offset: u32) -> usize {
        self.wrap(offset) as usize
    }

    /// Backing-store index (in 64-bit wide order) of a byte at `offset` on
    /// the 32-bit narrow path.
    #[must_use]
    pub const fn place_narrow(self, offset: u32) -> usize {
        self.view32_to_view64(offset) as usize
    }

    /// Backing-store index of a frame-buffer or render-to-texture write at
    /// `offset`, using `wide` (`FB_W_SOF` bit 24) to choose the 64-bit
    /// texture path versus the 32-bit display path (quirk 3).
    #[must_use]
    pub const fn place_fb_write(self, offset: u32, wide: bool) -> usize {
        if wide {
            self.place_wide(offset)
        } else {
            self.place_narrow(offset)
        }
    }
}
