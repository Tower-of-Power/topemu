// SPDX-License-Identifier: MPL-2.0
//! # `PowerVR2` CORE register block
//!
//! ## Overview
//!
//! The CORE block starts at physical address `005F8000`. Every register is 32
//! bits wide and is addressed on a 4-byte grid. Offsets in this module are
//! relative to [`BASE`]. (official \[1] §8.4.2, confidence high)
//!
//! ## Register map
//!
//! [`REGISTERS`] is the complete table: offset, name, access and the reset
//! value where reference 1 gives one. Three ranges are arrays.
//!
//! | Offset | Entries | Content |
//! |---|---|---|
//! | `200–3FC` | 128 | `FOG_TABLE`, 16 valid bits per entry |
//! | `600–F5C` | 600 | `TA_OL_POINTERS`, read only |
//! | `1000–1FFC` | 1024 | `PALETTE_RAM` |
//!
//! ## Behaviour and quirks
//!
//! 1. `ID` reads `17FD11DB` and `REVISION` reads `0011` on the consumer
//!    console revision this crate models. (official \[1], confidence high;
//!    other silicon revisions: U-5220)
//! 2. `SOFTRESET` resets to `7`: the TA, the CORE pipeline and the SDRAM
//!    interface are all held in reset until the boot ROM clears the bits.
//!    (official \[1], confidence high)
//! 3. `STARTRENDER`, `TA_LIST_INIT` and `TA_LIST_CONT` are triggers: the write
//!    starts the action and the register holds no state the program can read
//!    back. (official \[1], confidence medium)
//! 4. `SPG_TRIGGER_POS`, `SPG_STATUS`, `FB_C_SOF`, `TA_NEXT_OPB`,
//!    `TA_ITP_CURRENT`, `TA_YUV_TEX_CNT` and `TA_OL_POINTERS` are read only.
//!    (official \[1] §8.4.2, §8.4.3, confidence high; that a write is ignored
//!    is assumed) The register map of \[1] §3.3 lists `SPG_TRIGGER_POS` as
//!    writable; its description, followed here, does not.
//! 5. `TA_LIST_INIT` bit 31 copies `TA_ISP_BASE` into `TA_ITP_CURRENT` and
//!    `TA_NEXT_OPB_INIT` into `TA_NEXT_OPB`, and closes any open list.
//!    (official \[1] §3.4.2, confidence high) `TA_NEXT_OPB` counts 32-bit
//!    words and starts one block lower with downward growth (`ta_bin.rs`,
//!    quirk 10).
//! 6. `FB_W_SOF1` and `FB_W_SOF2` bit 24 selects rendering into texture
//!    memory (64-bit path) instead of the frame buffer (32-bit path).
//!    (official \[1], confidence medium)
//! 7. `FB_R_SIZE` holds the width in 32-bit words minus one and the height in
//!    lines minus one; the modulus is the number of 32-bit words to skip at
//!    the end of each line plus one. (official \[1], confidence high)
//! 8. The reserved bits of every register, and what they return on a read,
//!    are not asserted by this skeleton (U-5220). [`CoreRegs`] stores the
//!    written word unchanged.
//!
//! ## Known unknowns
//!
//! U-5220 covers the reset values marked `None` in [`REGISTERS`], the read-back
//! of reserved bits and of the triggers, and other silicon revisions.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    developer documentation, 2 September 1999: §8.4.2 and §8.4.3 (register
//!    descriptions), §3 (drawing functions). The table and the field layouts
//!    of this module were compared with it.
//! 2. Marcus Comstedt, *Dreamcast Programming*, "`PowerVR` registers".
//!    <https://mc.pp.se/dc/pvr.html>
//! 3. `KallistiOS`, the homebrew system library, register declarations
//!    (`dc/pvr/pvr_regs.h`). <https://github.com/KallistiOS/KallistiOS>
//!
//! Every scalar offset was checked against \[3] with no difference, except
//! `SPG_WIDTH` and `TA_OL_POINTERS`, which \[3] does not declare.

use top_pvr2_format::{bit, bits};
use top_state::Pod;

/// Physical address of the first CORE register.
pub const BASE: u32 = 0x005F_8000;
/// Size of the CORE register window in bytes.
pub const SIZE: u32 = 0x2000;

/// Value of the `ID` register.
pub const ID_VALUE: u32 = 0x17FD_11DB;
/// Value of the `REVISION` register.
pub const REVISION_VALUE: u32 = 0x0011;

pub const ID: u32 = 0x000;
pub const REVISION: u32 = 0x004;
pub const SOFTRESET: u32 = 0x008;
pub const STARTRENDER: u32 = 0x014;
pub const TEST_SELECT: u32 = 0x018;
pub const PARAM_BASE: u32 = 0x020;
pub const REGION_BASE: u32 = 0x02C;
pub const SPAN_SORT_CFG: u32 = 0x030;
pub const VO_BORDER_COL: u32 = 0x040;
pub const FB_R_CTRL: u32 = 0x044;
pub const FB_W_CTRL: u32 = 0x048;
pub const FB_W_LINESTRIDE: u32 = 0x04C;
pub const FB_R_SOF1: u32 = 0x050;
pub const FB_R_SOF2: u32 = 0x054;
pub const FB_R_SIZE: u32 = 0x05C;
pub const FB_W_SOF1: u32 = 0x060;
pub const FB_W_SOF2: u32 = 0x064;
pub const FB_X_CLIP: u32 = 0x068;
pub const FB_Y_CLIP: u32 = 0x06C;
pub const FPU_SHAD_SCALE: u32 = 0x074;
pub const FPU_CULL_VAL: u32 = 0x078;
pub const FPU_PARAM_CFG: u32 = 0x07C;
pub const HALF_OFFSET: u32 = 0x080;
pub const FPU_PERP_VAL: u32 = 0x084;
pub const ISP_BACKGND_D: u32 = 0x088;
pub const ISP_BACKGND_T: u32 = 0x08C;
pub const ISP_FEED_CFG: u32 = 0x098;
pub const SDRAM_REFRESH: u32 = 0x0A0;
pub const SDRAM_ARB_CFG: u32 = 0x0A4;
pub const SDRAM_CFG: u32 = 0x0A8;
pub const FOG_COL_RAM: u32 = 0x0B0;
pub const FOG_COL_VERT: u32 = 0x0B4;
pub const FOG_DENSITY: u32 = 0x0B8;
pub const FOG_CLAMP_MAX: u32 = 0x0BC;
pub const FOG_CLAMP_MIN: u32 = 0x0C0;
pub const SPG_TRIGGER_POS: u32 = 0x0C4;
pub const SPG_HBLANK_INT: u32 = 0x0C8;
pub const SPG_VBLANK_INT: u32 = 0x0CC;
pub const SPG_CONTROL: u32 = 0x0D0;
pub const SPG_HBLANK: u32 = 0x0D4;
pub const SPG_LOAD: u32 = 0x0D8;
pub const SPG_VBLANK: u32 = 0x0DC;
pub const SPG_WIDTH: u32 = 0x0E0;
pub const TEXT_CONTROL: u32 = 0x0E4;
pub const VO_CONTROL: u32 = 0x0E8;
pub const VO_STARTX: u32 = 0x0EC;
pub const VO_STARTY: u32 = 0x0F0;
pub const SCALER_CTL: u32 = 0x0F4;
pub const PAL_RAM_CTRL: u32 = 0x108;
pub const SPG_STATUS: u32 = 0x10C;
pub const FB_BURSTCTRL: u32 = 0x110;
pub const FB_C_SOF: u32 = 0x114;
pub const Y_COEFF: u32 = 0x118;
pub const PT_ALPHA_REF: u32 = 0x11C;
pub const TA_OL_BASE: u32 = 0x124;
pub const TA_ISP_BASE: u32 = 0x128;
pub const TA_OL_LIMIT: u32 = 0x12C;
pub const TA_ISP_LIMIT: u32 = 0x130;
pub const TA_NEXT_OPB: u32 = 0x134;
pub const TA_ITP_CURRENT: u32 = 0x138;
pub const TA_GLOB_TILE_CLIP: u32 = 0x13C;
pub const TA_ALLOC_CTRL: u32 = 0x140;
pub const TA_LIST_INIT: u32 = 0x144;
pub const TA_YUV_TEX_BASE: u32 = 0x148;
pub const TA_YUV_TEX_CTRL: u32 = 0x14C;
pub const TA_YUV_TEX_CNT: u32 = 0x150;
pub const TA_LIST_CONT: u32 = 0x160;
pub const TA_NEXT_OPB_INIT: u32 = 0x164;

/// First offset of the fog table.
pub const FOG_TABLE: u32 = 0x200;
/// Number of fog table entries.
pub const FOG_TABLE_LEN: usize = 128;
/// First offset of the read-only object-list pointer array.
pub const TA_OL_POINTERS: u32 = 0x600;
/// Number of object-list pointer entries.
pub const TA_OL_POINTERS_LEN: usize = 600;
/// First offset of the palette RAM.
pub const PALETTE_RAM: u32 = 0x1000;
/// Number of palette RAM entries.
pub const PALETTE_RAM_LEN: usize = 1024;

/// Number of 32-bit slots that hold the scalar registers (`000` to `17C`).
pub const SCALAR_WORDS: usize = 0x60;

/// How the program can reach a register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Status output; a write is ignored.
    ReadOnly,
    /// Holds the written value.
    ReadWrite,
    /// A write starts an action; the read-back value is not documented.
    Trigger,
}

/// One row of the scalar register table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Register {
    /// Offset from [`BASE`].
    pub offset: u32,
    /// Name in the developer documentation.
    pub name: &'static str,
    pub access: Access,
    /// Value after power-on reset; `None` where this skeleton does not assert
    /// one (U-5220).
    pub reset: Option<u32>,
}

const fn row(offset: u32, name: &'static str, access: Access, reset: Option<u32>) -> Register {
    Register {
        offset,
        name,
        access,
        reset,
    }
}

const RO: Access = Access::ReadOnly;
const RW: Access = Access::ReadWrite;
const TR: Access = Access::Trigger;

/// The scalar CORE registers in address order.
///
/// The reset values are those reference 1 prints for the second chip version.
/// They decode to a raster of 858 clocks and 263 lines. (official \[1]
/// §8.4.2, §8.4.3, confidence high) `None` stands for a register without a
/// printed value (U-5220).
pub const REGISTERS: [Register; 68] = [
    row(ID, "ID", RO, Some(ID_VALUE)),
    row(REVISION, "REVISION", RO, Some(REVISION_VALUE)),
    row(SOFTRESET, "SOFTRESET", RW, Some(0x0000_0007)),
    row(STARTRENDER, "STARTRENDER", TR, None),
    row(TEST_SELECT, "TEST_SELECT", RW, None),
    row(PARAM_BASE, "PARAM_BASE", RW, Some(0)),
    row(REGION_BASE, "REGION_BASE", RW, Some(0)),
    row(SPAN_SORT_CFG, "SPAN_SORT_CFG", RW, Some(0)),
    row(VO_BORDER_COL, "VO_BORDER_COL", RW, Some(0)),
    row(FB_R_CTRL, "FB_R_CTRL", RW, Some(0)),
    row(FB_W_CTRL, "FB_W_CTRL", RW, Some(0)),
    row(FB_W_LINESTRIDE, "FB_W_LINESTRIDE", RW, Some(0)),
    row(FB_R_SOF1, "FB_R_SOF1", RW, Some(0)),
    row(FB_R_SOF2, "FB_R_SOF2", RW, Some(0)),
    row(FB_R_SIZE, "FB_R_SIZE", RW, Some(0)),
    row(FB_W_SOF1, "FB_W_SOF1", RW, Some(0)),
    row(FB_W_SOF2, "FB_W_SOF2", RW, Some(0)),
    row(FB_X_CLIP, "FB_X_CLIP", RW, Some(0)),
    row(FB_Y_CLIP, "FB_Y_CLIP", RW, Some(0)),
    row(FPU_SHAD_SCALE, "FPU_SHAD_SCALE", RW, Some(0)),
    row(FPU_CULL_VAL, "FPU_CULL_VAL", RW, Some(0)),
    row(FPU_PARAM_CFG, "FPU_PARAM_CFG", RW, Some(0x0007_DF77)),
    row(HALF_OFFSET, "HALF_OFFSET", RW, Some(0x0000_0007)),
    row(FPU_PERP_VAL, "FPU_PERP_VAL", RW, Some(0)),
    row(ISP_BACKGND_D, "ISP_BACKGND_D", RW, Some(0)),
    row(ISP_BACKGND_T, "ISP_BACKGND_T", RW, Some(0)),
    row(ISP_FEED_CFG, "ISP_FEED_CFG", RW, Some(0x0040_2000)),
    row(SDRAM_REFRESH, "SDRAM_REFRESH", RW, Some(0x0000_0020)),
    row(SDRAM_ARB_CFG, "SDRAM_ARB_CFG", RW, Some(0x0000_001F)),
    row(SDRAM_CFG, "SDRAM_CFG", RW, Some(0x15F2_8997)),
    row(FOG_COL_RAM, "FOG_COL_RAM", RW, Some(0)),
    row(FOG_COL_VERT, "FOG_COL_VERT", RW, Some(0)),
    row(FOG_DENSITY, "FOG_DENSITY", RW, Some(0)),
    row(FOG_CLAMP_MAX, "FOG_CLAMP_MAX", RW, Some(0)),
    row(FOG_CLAMP_MIN, "FOG_CLAMP_MIN", RW, Some(0)),
    row(SPG_TRIGGER_POS, "SPG_TRIGGER_POS", RO, None),
    row(SPG_HBLANK_INT, "SPG_HBLANK_INT", RW, Some(0x031D_0000)),
    row(SPG_VBLANK_INT, "SPG_VBLANK_INT", RW, Some(0x0150_0104)),
    row(SPG_CONTROL, "SPG_CONTROL", RW, Some(0x0000_0040)),
    row(SPG_HBLANK, "SPG_HBLANK", RW, Some(0x007E_0345)),
    row(SPG_LOAD, "SPG_LOAD", RW, Some(0x0106_0359)),
    row(SPG_VBLANK, "SPG_VBLANK", RW, Some(0x0150_0104)),
    row(SPG_WIDTH, "SPG_WIDTH", RW, Some(0x07F1_933F)),
    row(TEXT_CONTROL, "TEXT_CONTROL", RW, Some(0)),
    row(VO_CONTROL, "VO_CONTROL", RW, Some(0x0000_0108)),
    row(VO_STARTX, "VO_STARTX", RW, Some(0x0000_009D)),
    row(VO_STARTY, "VO_STARTY", RW, Some(0x0015_0015)),
    row(SCALER_CTL, "SCALER_CTL", RW, Some(0x0000_0400)),
    row(PAL_RAM_CTRL, "PAL_RAM_CTRL", RW, Some(0)),
    row(SPG_STATUS, "SPG_STATUS", RO, Some(0)),
    row(FB_BURSTCTRL, "FB_BURSTCTRL", RW, Some(0x0009_0639)),
    row(FB_C_SOF, "FB_C_SOF", RO, Some(0)),
    row(Y_COEFF, "Y_COEFF", RW, Some(0)),
    row(PT_ALPHA_REF, "PT_ALPHA_REF", RW, Some(0x0000_00FF)),
    row(TA_OL_BASE, "TA_OL_BASE", RW, Some(0)),
    row(TA_ISP_BASE, "TA_ISP_BASE", RW, Some(0)),
    row(TA_OL_LIMIT, "TA_OL_LIMIT", RW, Some(0)),
    row(TA_ISP_LIMIT, "TA_ISP_LIMIT", RW, Some(0)),
    row(TA_NEXT_OPB, "TA_NEXT_OPB", RO, None),
    row(TA_ITP_CURRENT, "TA_ITP_CURRENT", RO, Some(0)),
    row(TA_GLOB_TILE_CLIP, "TA_GLOB_TILE_CLIP", RW, Some(0)),
    row(TA_ALLOC_CTRL, "TA_ALLOC_CTRL", RW, Some(0)),
    row(TA_LIST_INIT, "TA_LIST_INIT", TR, None),
    row(TA_YUV_TEX_BASE, "TA_YUV_TEX_BASE", RW, Some(0)),
    row(TA_YUV_TEX_CTRL, "TA_YUV_TEX_CTRL", RW, Some(0)),
    row(TA_YUV_TEX_CNT, "TA_YUV_TEX_CNT", RO, Some(0)),
    row(TA_LIST_CONT, "TA_LIST_CONT", TR, None),
    row(TA_NEXT_OPB_INIT, "TA_NEXT_OPB_INIT", RW, Some(0)),
];

/// Offset of the last scalar register.
pub const LAST_SCALAR: u32 = TA_NEXT_OPB_INIT;

/// Finds the table row of a scalar register.
#[must_use]
pub fn register(offset: u32) -> Option<&'static Register> {
    REGISTERS.iter().find(|r| r.offset == offset)
}

/// `SOFTRESET`: three independent reset lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SoftReset(pub u32);

impl SoftReset {
    /// Bit 0: the tile accelerator is held in reset.
    #[must_use]
    pub const fn ta(self) -> bool {
        bit(self.0, 0)
    }

    /// Bit 1: the rendering pipeline is held in reset.
    #[must_use]
    pub const fn pipeline(self) -> bool {
        bit(self.0, 1)
    }

    /// Bit 2: the texture memory interface is held in reset.
    #[must_use]
    pub const fn sdram_interface(self) -> bool {
        bit(self.0, 2)
    }
}

/// Pixel layout of the frame buffer that the video output reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FbReadDepth {
    /// 16 bits, 5-5-5.
    Rgb0555,
    /// 16 bits, 5-6-5.
    Rgb565,
    /// 24 bits, packed.
    Rgb888,
    /// 32 bits, top byte unused.
    Rgb0888,
}

/// `FB_R_CTRL`: frame-buffer read (display) control. (official \[1],
/// confidence high)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FbRCtrl(pub u32);

impl FbRCtrl {
    /// Bit 0: frame-buffer read enable.
    #[must_use]
    pub const fn enable(self) -> bool {
        bit(self.0, 0)
    }

    /// Bit 1: each line is output twice.
    #[must_use]
    pub const fn line_double(self) -> bool {
        bit(self.0, 1)
    }

    /// Bits 3:2: pixel layout.
    #[must_use]
    pub const fn depth(self) -> FbReadDepth {
        match bits(self.0, 2, 2) {
            0 => FbReadDepth::Rgb0555,
            1 => FbReadDepth::Rgb565,
            2 => FbReadDepth::Rgb888,
            _ => FbReadDepth::Rgb0888,
        }
    }

    /// Bits 6:4: value appended below the low bits when a 5 or 6 bit
    /// component is widened to 8 bits.
    #[must_use]
    pub const fn concat(self) -> u32 {
        bits(self.0, 4, 3)
    }

    /// Bits 15:8: chroma-key threshold for the 32-bit layout.
    #[must_use]
    pub const fn chroma_threshold(self) -> u32 {
        bits(self.0, 8, 8)
    }

    /// Bits 21:16: strip buffer size, in units of 16 lines. Bit 16 must be 0,
    /// so the size is a multiple of 32 lines.
    #[must_use]
    pub const fn strip_size(self) -> u32 {
        bits(self.0, 16, 6)
    }

    /// Bit 22: strip buffer enable.
    #[must_use]
    pub const fn strip_buffer(self) -> bool {
        bit(self.0, 22)
    }

    /// Bit 23: pixel clock select. Clear: the 27 MHz video clock divided by
    /// two (13.5 MHz, the 15 kHz modes). Set: undivided (the VGA mode).
    #[must_use]
    pub const fn vclk_undivided(self) -> bool {
        bit(self.0, 23)
    }
}

/// Pixel layout that the renderer writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FbPackMode {
    /// 16 bits, 5-5-5, top bit from the K value.
    Krgb0555,
    /// 16 bits, 5-6-5.
    Rgb565,
    /// 16 bits, 4-4-4-4.
    Argb4444,
    /// 16 bits, 1-5-5-5, alpha from the threshold compare.
    Argb1555,
    /// 24 bits, packed.
    Rgb888,
    /// 32 bits, top byte from the K value.
    Krgb0888,
    /// 32 bits, 8-8-8-8.
    Argb8888,
    /// Value 7, documented as reserved.
    Reserved,
}

/// `FB_W_CTRL`: frame-buffer write control. (official \[1], confidence high)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FbWCtrl(pub u32);

impl FbWCtrl {
    /// Bits 2:0: pixel layout.
    #[must_use]
    pub const fn pack_mode(self) -> FbPackMode {
        match bits(self.0, 0, 3) {
            0 => FbPackMode::Krgb0555,
            1 => FbPackMode::Rgb565,
            2 => FbPackMode::Argb4444,
            3 => FbPackMode::Argb1555,
            4 => FbPackMode::Rgb888,
            5 => FbPackMode::Krgb0888,
            6 => FbPackMode::Argb8888,
            _ => FbPackMode::Reserved,
        }
    }

    /// Bit 3: ordered dither when packing to 16 bits.
    #[must_use]
    pub const fn dither(self) -> bool {
        bit(self.0, 3)
    }

    /// Bits 15:8: the K value.
    #[must_use]
    pub const fn k_value(self) -> u32 {
        bits(self.0, 8, 8)
    }

    /// Bits 23:16: alpha threshold for the 1-5-5-5 layout.
    #[must_use]
    pub const fn alpha_threshold(self) -> u32 {
        bits(self.0, 16, 8)
    }
}

/// `FB_R_SIZE`: displayed frame-buffer size (quirk 7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FbRSize(pub u32);

impl FbRSize {
    /// Bits 9:0: line width in 32-bit words, minus one.
    #[must_use]
    pub const fn x_size(self) -> u32 {
        bits(self.0, 0, 10)
    }

    /// Bits 19:10: number of lines, minus one.
    #[must_use]
    pub const fn y_size(self) -> u32 {
        bits(self.0, 10, 10)
    }

    /// Bits 29:20: words skipped after each line, plus one.
    #[must_use]
    pub const fn modulus(self) -> u32 {
        bits(self.0, 20, 10)
    }
}

/// `FB_X_CLIP` or `FB_Y_CLIP`: inclusive pixel clip range of the renderer.
/// The X fields are 11 bits wide and the Y fields 10 bits wide.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FbClip(pub u32);

impl FbClip {
    /// Bits 10:0: first pixel inside the range.
    #[must_use]
    pub const fn min(self) -> u32 {
        bits(self.0, 0, 11)
    }

    /// Bits 26:16: last pixel inside the range.
    #[must_use]
    pub const fn max(self) -> u32 {
        bits(self.0, 16, 11)
    }
}

/// `FPU_PARAM_CFG`. Only the region header type changes what software sees;
/// the burst fields tune the internal parameter fetch. (official \[1],
/// confidence high)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FpuParamCfg(pub u32);

impl FpuParamCfg {
    /// Bits 3:0: pointer first burst size.
    #[must_use]
    pub const fn pointer_first_burst(self) -> u32 {
        bits(self.0, 0, 4)
    }

    /// Bits 7:4: pointer burst size.
    #[must_use]
    pub const fn pointer_burst(self) -> u32 {
        bits(self.0, 4, 4)
    }

    /// Bits 13:8: ISP parameter burst threshold.
    #[must_use]
    pub const fn isp_burst_threshold(self) -> u32 {
        bits(self.0, 8, 6)
    }

    /// Bits 19:14: TSP parameter burst threshold.
    #[must_use]
    pub const fn tsp_burst_threshold(self) -> u32 {
        bits(self.0, 14, 6)
    }

    /// Bit 21: region array entries have six words (type 2) instead of five
    /// (type 1). See `region.rs` of `top-pvr2-format`.
    #[must_use]
    pub const fn region_header_type2(self) -> bool {
        bit(self.0, 21)
    }
}

/// `ISP_FEED_CFG`. (official \[1], confidence high)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IspFeedCfg(pub u32);

impl IspFeedCfg {
    /// Bit 0: translucent polygons are taken in list order instead of being
    /// sorted per pixel. Applies to type 1 region headers; a type 2 header
    /// carries its own bit.
    #[must_use]
    pub const fn pre_sort(self) -> bool {
        bit(self.0, 0)
    }

    /// Bit 3: discard mode.
    #[must_use]
    pub const fn discard(self) -> bool {
        bit(self.0, 3)
    }

    /// Bits 13:4: punch-through chunk size.
    #[must_use]
    pub const fn punch_through_chunk(self) -> u32 {
        bits(self.0, 4, 10)
    }

    /// Bits 23:14: cache size for translucency.
    #[must_use]
    pub const fn translucency_cache(self) -> u32 {
        bits(self.0, 14, 10)
    }
}

/// `ISP_BACKGND_T`: where the background plane's parameters are. (official
/// \[1], confidence high)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IspBackgndT(pub u32);

impl IspBackgndT {
    /// Bits 2:0: index of the first vertex inside the parameter block.
    #[must_use]
    pub const fn tag_offset(self) -> u32 {
        bits(self.0, 0, 3)
    }

    /// Bits 23:3: parameter address in 32-bit words from `PARAM_BASE`.
    #[must_use]
    pub const fn tag_address(self) -> u32 {
        bits(self.0, 3, 21)
    }

    /// Bits 26:24: the skip value, as in an object-list entry.
    #[must_use]
    pub const fn skip(self) -> u32 {
        bits(self.0, 24, 3)
    }

    /// Bit 27: the block has two-volume (shadow) data.
    #[must_use]
    pub const fn shadow(self) -> bool {
        bit(self.0, 27)
    }

    /// Bit 28: cache bypass.
    #[must_use]
    pub const fn cache_bypass(self) -> bool {
        bit(self.0, 28)
    }
}

/// A pair of 10-bit positions: low field in bits 9:0, high field in bits
/// 25:16. Shared by `SPG_TRIGGER_POS`, `SPG_VBLANK_INT`, `SPG_HBLANK`,
/// `SPG_LOAD`, `SPG_VBLANK` and `VO_STARTY`.
///
/// | Register | Low field | High field |
/// |---|---|---|
/// | `SPG_TRIGGER_POS` | horizontal latch position | vertical latch position |
/// | `SPG_VBLANK_INT` | line of the `VBlank`-in interrupt | line of the `VBlank`-out interrupt |
/// | `SPG_HBLANK` | start of horizontal blanking | end of horizontal blanking |
/// | `SPG_LOAD` | video clocks per line, minus one | lines per field or frame, minus one |
/// | `SPG_VBLANK` | start of vertical blanking | end of vertical blanking |
/// | `VO_STARTY` | first displayed line, field 1 | first displayed line, field 2 |
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpgPair(pub u32);

impl SpgPair {
    /// Bits 9:0.
    #[must_use]
    pub const fn low(self) -> u32 {
        bits(self.0, 0, 10)
    }

    /// Bits 25:16.
    #[must_use]
    pub const fn high(self) -> u32 {
        bits(self.0, 16, 10)
    }
}

/// When the `HBlank` interrupt fires.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HblankIntMode {
    /// Once per field, on the line that equals the compare value.
    AtLine,
    /// On every line whose number is a multiple of the compare value.
    EveryNthLine,
    /// On every line.
    EveryLine,
    /// Value 3, documented as reserved.
    Reserved,
}

/// `SPG_HBLANK_INT`. (official \[1], confidence high)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpgHblankInt(pub u32);

impl SpgHblankInt {
    /// Bits 9:0: line compare value.
    #[must_use]
    pub const fn line_compare(self) -> u32 {
        bits(self.0, 0, 10)
    }

    /// Bits 13:12: interrupt mode.
    #[must_use]
    pub const fn mode(self) -> HblankIntMode {
        match bits(self.0, 12, 2) {
            0 => HblankIntMode::AtLine,
            1 => HblankIntMode::EveryNthLine,
            2 => HblankIntMode::EveryLine,
            _ => HblankIntMode::Reserved,
        }
    }

    /// Bits 25:16: horizontal position, in video clocks, where the interrupt
    /// is raised.
    #[must_use]
    pub const fn position(self) -> u32 {
        bits(self.0, 16, 10)
    }
}

/// `SPG_CONTROL`. (official \[1], confidence high)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpgControl(pub u32);

impl SpgControl {
    /// Bit 0: horizontal sync is active high.
    #[must_use]
    pub const fn hsync_active_high(self) -> bool {
        bit(self.0, 0)
    }

    /// Bit 1: vertical sync is active high.
    #[must_use]
    pub const fn vsync_active_high(self) -> bool {
        bit(self.0, 1)
    }

    /// Bit 2: composite sync is active high.
    #[must_use]
    pub const fn csync_active_high(self) -> bool {
        bit(self.0, 2)
    }

    /// Bit 3: the generator locks to an external sync input.
    #[must_use]
    pub const fn external_lock(self) -> bool {
        bit(self.0, 3)
    }

    /// Bit 4: interlaced scan.
    #[must_use]
    pub const fn interlace(self) -> bool {
        bit(self.0, 4)
    }

    /// Bit 5: every field is output as field 2.
    #[must_use]
    pub const fn force_field2(self) -> bool {
        bit(self.0, 5)
    }

    /// Bit 6: NTSC broadcast timing.
    #[must_use]
    pub const fn ntsc(self) -> bool {
        bit(self.0, 6)
    }

    /// Bit 7: PAL broadcast timing.
    #[must_use]
    pub const fn pal(self) -> bool {
        bit(self.0, 7)
    }

    /// Bit 8: the sync pins are outputs.
    #[must_use]
    pub const fn sync_output(self) -> bool {
        bit(self.0, 8)
    }

    /// Bit 9: composite sync is driven on the horizontal sync pin.
    #[must_use]
    pub const fn csync_on_hsync(self) -> bool {
        bit(self.0, 9)
    }
}

/// `SPG_WIDTH`: sync pulse widths. (official \[1], confidence high)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpgWidth(pub u32);

impl SpgWidth {
    /// Bits 6:0: horizontal sync width in video clocks, minus one.
    #[must_use]
    pub const fn hsync(self) -> u32 {
        bits(self.0, 0, 7)
    }

    /// Bits 11:8: vertical sync width in lines.
    #[must_use]
    pub const fn vsync(self) -> u32 {
        bits(self.0, 8, 4)
    }

    /// Bits 21:12: broad pulse width in video clocks, minus one.
    #[must_use]
    pub const fn broad_pulse(self) -> u32 {
        bits(self.0, 12, 10)
    }

    /// Bits 31:22: equalising pulse width in video clocks, minus one.
    #[must_use]
    pub const fn equalising_pulse(self) -> u32 {
        bits(self.0, 22, 10)
    }
}

/// `SPG_STATUS`, read only. (official \[1], confidence high)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpgStatus(pub u32);

impl SpgStatus {
    /// Bits 9:0: current line.
    #[must_use]
    pub const fn scanline(self) -> u32 {
        bits(self.0, 0, 10)
    }

    /// Bit 10: field 2 is being output.
    #[must_use]
    pub const fn field2(self) -> bool {
        bit(self.0, 10)
    }

    /// Bit 11: display blanking is active.
    #[must_use]
    pub const fn blank(self) -> bool {
        bit(self.0, 11)
    }

    /// Bit 12: horizontal sync state.
    #[must_use]
    pub const fn hsync(self) -> bool {
        bit(self.0, 12)
    }

    /// Bit 13: vertical sync state.
    #[must_use]
    pub const fn vsync(self) -> bool {
        bit(self.0, 13)
    }
}

/// `TEXT_CONTROL`. (official \[1], confidence high)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextControl(pub u32);

impl TextControl {
    /// Bits 4:0: width of a stride texture in units of 32 texels.
    #[must_use]
    pub const fn stride(self) -> u32 {
        bits(self.0, 0, 5)
    }

    /// Bits 12:8: position of the bank bit in a texture address, normally 0.
    #[must_use]
    pub const fn bank_bit(self) -> u32 {
        bits(self.0, 8, 5)
    }

    /// Bit 16: byte order of VQ index data.
    #[must_use]
    pub const fn index_endian(self) -> bool {
        bit(self.0, 16)
    }

    /// Bit 17: byte order of VQ code-book data.
    #[must_use]
    pub const fn codebook_endian(self) -> bool {
        bit(self.0, 17)
    }
}

/// `VO_CONTROL`: video output. (official \[1], confidence high)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VoControl(pub u32);

impl VoControl {
    /// Bit 0: horizontal sync output is active high.
    #[must_use]
    pub const fn hsync_active_high(self) -> bool {
        bit(self.0, 0)
    }

    /// Bit 1: vertical sync output is active high.
    #[must_use]
    pub const fn vsync_active_high(self) -> bool {
        bit(self.0, 1)
    }

    /// Bit 2: blank output is active high.
    #[must_use]
    pub const fn blank_active_high(self) -> bool {
        bit(self.0, 2)
    }

    /// Bit 3: the picture is blanked and the border colour is shown.
    #[must_use]
    pub const fn blank_video(self) -> bool {
        bit(self.0, 3)
    }

    /// Bits 7:4: which sync signal drives the field output. Value 0 uses the
    /// sync generator's own field.
    #[must_use]
    pub const fn field_mode(self) -> u32 {
        bits(self.0, 4, 4)
    }

    /// Bit 8: each pixel is output twice (the 320-pixel modes).
    #[must_use]
    pub const fn pixel_double(self) -> bool {
        bit(self.0, 8)
    }

    /// Bits 21:16: pixel clock output delay.
    #[must_use]
    pub const fn pclk_delay(self) -> u32 {
        bits(self.0, 16, 6)
    }
}

/// `SCALER_CTL`. (official \[1], confidence high)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScalerCtl(pub u32);

impl ScalerCtl {
    /// Bits 15:0: vertical scale factor, unsigned 6.10 fixed point. `0400` is
    /// 1.0; `0800` halves the picture height (the flicker-free interlace
    /// filter).
    #[must_use]
    pub const fn vertical_factor(self) -> u32 {
        bits(self.0, 0, 16)
    }

    /// Bit 16: the renderer output is halved horizontally.
    #[must_use]
    pub const fn horizontal_half(self) -> bool {
        bit(self.0, 16)
    }

    /// Bit 17: the vertical scaler writes one field per render.
    #[must_use]
    pub const fn interlace(self) -> bool {
        bit(self.0, 17)
    }

    /// Bit 18: which field the interlaced scaler writes.
    #[must_use]
    pub const fn field_select(self) -> bool {
        bit(self.0, 18)
    }
}

/// Layout of the 1024 palette RAM entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteFormat {
    Argb1555,
    Rgb565,
    Argb4444,
    Argb8888,
}

/// `PAL_RAM_CTRL`. (official \[1], confidence high)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PalRamCtrl(pub u32);

impl PalRamCtrl {
    /// Bits 1:0: palette entry layout.
    #[must_use]
    pub const fn format(self) -> PaletteFormat {
        match bits(self.0, 0, 2) {
            0 => PaletteFormat::Argb1555,
            1 => PaletteFormat::Rgb565,
            2 => PaletteFormat::Argb4444,
            _ => PaletteFormat::Argb8888,
        }
    }
}

/// `TA_GLOB_TILE_CLIP`: the tile grid the TA bins into. (official \[1],
/// confidence high)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TaGlobTileClip(pub u32);

impl TaGlobTileClip {
    /// Bits 5:0: number of tile columns, minus one.
    #[must_use]
    pub const fn tile_x_num(self) -> u32 {
        bits(self.0, 0, 6)
    }

    /// Bits 19:16: number of tile rows, minus one.
    #[must_use]
    pub const fn tile_y_num(self) -> u32 {
        bits(self.0, 16, 4)
    }
}

/// `TA_ALLOC_CTRL`: object pointer block size per list type. (official \[1],
/// confidence high)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TaAllocCtrl(pub u32);

impl TaAllocCtrl {
    /// Bit position of the two-bit size field of a list type, indexed by the
    /// list type number of `top_pvr2_format::param::ListType`.
    pub const FIELD_SHIFT: [u32; 5] = [0, 4, 8, 12, 16];

    /// Size in 32-bit words of one object pointer block of list type `list`
    /// (0 to 4): 0 means the list is not used, otherwise 8, 16 or 32.
    #[must_use]
    pub const fn block_words(self, list: usize) -> u32 {
        match bits(self.0, Self::FIELD_SHIFT[list % 5], 2) {
            0 => 0,
            1 => 8,
            2 => 16,
            _ => 32,
        }
    }

    /// Bit 20: new blocks are allocated toward lower addresses.
    #[must_use]
    pub const fn grow_downward(self) -> bool {
        bit(self.0, 20)
    }
}

/// `TA_YUV_TEX_CTRL`: the YUV converter. (official \[1], confidence high)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TaYuvTexCtrl(pub u32);

impl TaYuvTexCtrl {
    /// Bits 5:0: output width in 16-pixel macroblocks, minus one.
    #[must_use]
    pub const fn u_size(self) -> u32 {
        bits(self.0, 0, 6)
    }

    /// Bits 13:8: output height in 16-pixel macroblocks, minus one.
    #[must_use]
    pub const fn v_size(self) -> u32 {
        bits(self.0, 8, 6)
    }

    /// Bit 16: each macroblock becomes its own 16 by 16 texture instead of
    /// one large texture.
    #[must_use]
    pub const fn per_macroblock_texture(self) -> bool {
        bit(self.0, 16)
    }

    /// Bit 24: the input is YUV 4:2:2 instead of YUV 4:2:0.
    #[must_use]
    pub const fn input_yuv422(self) -> bool {
        bit(self.0, 24)
    }
}

/// The CORE register file.
///
/// Scalar registers live in `scalars`, indexed by offset divided by four.
/// The struct stores what was written (quirk 8); status registers are filled
/// in by the blocks that own them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct CoreRegs {
    #[id(1)]
    scalars: [u32; SCALAR_WORDS],
    #[id(2)]
    fog_table: [u32; FOG_TABLE_LEN],
    #[id(3)]
    ol_pointers: [u32; TA_OL_POINTERS_LEN],
    #[id(4)]
    palette: [u32; PALETTE_RAM_LEN],
}

impl CoreRegs {
    /// Register file after power-on reset: the documented reset values, zero
    /// elsewhere (provisional for the rows without one, U-5220).
    #[must_use]
    pub fn power_on() -> Self {
        let mut regs = Self {
            scalars: [0; SCALAR_WORDS],
            fog_table: [0; FOG_TABLE_LEN],
            ol_pointers: [0; TA_OL_POINTERS_LEN],
            palette: [0; PALETTE_RAM_LEN],
        };
        for register in &REGISTERS {
            if let Some(value) = register.reset {
                regs.scalars[slot(register.offset)] = value;
            }
        }
        regs
    }

    /// Reads the 32-bit register at `offset` from [`BASE`]. An offset that
    /// decodes to nothing reads zero (provisional, U-5220).
    #[must_use]
    pub fn read(&self, offset: u32) -> u32 {
        match decode(offset) {
            Decoded::Scalar(index) => self.scalars[index],
            Decoded::Fog(index) => self.fog_table[index],
            Decoded::OlPointer(index) => self.ol_pointers[index],
            Decoded::Palette(index) => self.palette[index],
            Decoded::Unmapped => 0,
        }
    }

    /// Stores a program write. Read-only registers and the gaps between
    /// registers ignore it (quirk 4).
    /// Returns the register's table row when the write hit a trigger, so the
    /// owner can start the action.
    pub fn write(&mut self, offset: u32, value: u32) -> Option<&'static Register> {
        match decode(offset) {
            Decoded::Scalar(index) => {
                let row = register(offset & (SIZE - 1) & !3)?;
                match row.access {
                    Access::ReadOnly => None,
                    Access::Trigger => Some(row),
                    Access::ReadWrite => {
                        self.scalars[index] = value;
                        None
                    }
                }
            }
            Decoded::Fog(index) => {
                self.fog_table[index] = value & 0xFFFF;
                None
            }
            Decoded::Palette(index) => {
                self.palette[index] = value;
                None
            }
            Decoded::OlPointer(_) | Decoded::Unmapped => None,
        }
    }

    /// Sets a status register from inside the chip.
    pub fn set_status(&mut self, offset: u32, value: u32) {
        if let Decoded::Scalar(index) = decode(offset) {
            self.scalars[index] = value;
        }
    }

    /// Sets one entry of the read-only object-list pointer array.
    pub fn set_ol_pointer(&mut self, index: usize, value: u32) {
        if let Some(entry) = self.ol_pointers.get_mut(index) {
            *entry = value;
        }
    }

    /// The palette RAM, as written.
    #[must_use]
    pub const fn palette(&self) -> &[u32; PALETTE_RAM_LEN] {
        &self.palette
    }

    /// The fog table, with entries as in [`Self::fog_entry`].
    #[must_use]
    pub const fn fog_table(&self) -> &[u32; FOG_TABLE_LEN] {
        &self.fog_table
    }

    /// One palette RAM entry, as written.
    #[must_use]
    pub fn palette_entry(&self, index: usize) -> u32 {
        self.palette[index % PALETTE_RAM_LEN]
    }

    /// One fog table entry: bits 15:8 the fog value at the table point, bits
    /// 7:0 the value at the next point (the two ends of the interpolation).
    #[must_use]
    pub fn fog_entry(&self, index: usize) -> u32 {
        self.fog_table[index % FOG_TABLE_LEN]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Decoded {
    Scalar(usize),
    Fog(usize),
    OlPointer(usize),
    Palette(usize),
    Unmapped,
}

const fn slot(offset: u32) -> usize {
    (offset / 4) as usize
}

const fn decode(offset: u32) -> Decoded {
    let offset = offset & (SIZE - 1) & !3;
    if offset <= LAST_SCALAR {
        Decoded::Scalar(slot(offset))
    } else if offset >= PALETTE_RAM {
        Decoded::Palette(slot(offset - PALETTE_RAM))
    } else if offset >= TA_OL_POINTERS && slot(offset - TA_OL_POINTERS) < TA_OL_POINTERS_LEN {
        Decoded::OlPointer(slot(offset - TA_OL_POINTERS))
    } else if offset >= FOG_TABLE && slot(offset - FOG_TABLE) < FOG_TABLE_LEN {
        Decoded::Fog(slot(offset - FOG_TABLE))
    } else {
        Decoded::Unmapped
    }
}
