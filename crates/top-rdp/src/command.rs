// SPDX-License-Identifier: MPL-2.0
//! Command opcodes, lengths and field layouts (`doc-verified` \[2]).

/// Command opcode, bits 61..56 of the first word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Opcode {
    /// No operation. Every opcode without a name of its own is one (quirk 5).
    NoOp = 0x00,
    /// Triangles. Bit 0 adds depth, bit 1 texture, bit 2 shade coefficients.
    Triangle = 0x08,
    TriangleZ = 0x09,
    TriangleTexture = 0x0a,
    TriangleTextureZ = 0x0b,
    TriangleShade = 0x0c,
    TriangleShadeZ = 0x0d,
    TriangleShadeTexture = 0x0e,
    TriangleShadeTextureZ = 0x0f,
    TextureRectangle = 0x24,
    TextureRectangleFlip = 0x25,
    SyncLoad = 0x26,
    SyncPipe = 0x27,
    SyncTile = 0x28,
    SyncFull = 0x29,
    SetKeyGb = 0x2a,
    SetKeyR = 0x2b,
    SetConvert = 0x2c,
    SetScissor = 0x2d,
    SetPrimDepth = 0x2e,
    SetOtherModes = 0x2f,
    LoadTlut = 0x30,
    SetTileSize = 0x32,
    LoadBlock = 0x33,
    LoadTile = 0x34,
    SetTile = 0x35,
    FillRectangle = 0x36,
    SetFillColor = 0x37,
    SetFogColor = 0x38,
    SetBlendColor = 0x39,
    SetPrimColor = 0x3a,
    SetEnvColor = 0x3b,
    SetCombine = 0x3c,
    SetTextureImage = 0x3d,
    SetMaskImage = 0x3e,
    SetColorImage = 0x3f,
}

impl Opcode {
    /// Decodes bits 61..56 of the first command word.
    #[must_use]
    pub const fn decode(word: u64) -> Self {
        match (word >> 56) & 0x3f {
            0x08 => Self::Triangle,
            0x09 => Self::TriangleZ,
            0x0a => Self::TriangleTexture,
            0x0b => Self::TriangleTextureZ,
            0x0c => Self::TriangleShade,
            0x0d => Self::TriangleShadeZ,
            0x0e => Self::TriangleShadeTexture,
            0x0f => Self::TriangleShadeTextureZ,
            0x24 => Self::TextureRectangle,
            0x25 => Self::TextureRectangleFlip,
            0x26 => Self::SyncLoad,
            0x27 => Self::SyncPipe,
            0x28 => Self::SyncTile,
            0x29 => Self::SyncFull,
            0x2a => Self::SetKeyGb,
            0x2b => Self::SetKeyR,
            0x2c => Self::SetConvert,
            0x2d => Self::SetScissor,
            0x2e => Self::SetPrimDepth,
            0x2f => Self::SetOtherModes,
            0x30 => Self::LoadTlut,
            0x32 => Self::SetTileSize,
            0x33 => Self::LoadBlock,
            0x34 => Self::LoadTile,
            0x35 => Self::SetTile,
            0x36 => Self::FillRectangle,
            0x37 => Self::SetFillColor,
            0x38 => Self::SetFogColor,
            0x39 => Self::SetBlendColor,
            0x3a => Self::SetPrimColor,
            0x3b => Self::SetEnvColor,
            0x3c => Self::SetCombine,
            0x3d => Self::SetTextureImage,
            0x3e => Self::SetMaskImage,
            0x3f => Self::SetColorImage,
            _ => Self::NoOp,
        }
    }

    /// Whether the command is one of the eight triangles.
    #[must_use]
    pub const fn is_triangle(self) -> bool {
        (self as u8) & 0xf8 == 0x08
    }

    /// Length of the command in 64-bit words (quirk 1).
    #[must_use]
    pub const fn words(self) -> usize {
        if self.is_triangle() {
            let code = self as u8;
            let shade = if code & 4 != 0 { 8 } else { 0 };
            let texture = if code & 2 != 0 { 8 } else { 0 };
            let depth = if code & 1 != 0 { 2 } else { 0 };
            return 4 + shade + texture + depth;
        }
        match self {
            Self::TextureRectangle | Self::TextureRectangleFlip => 2,
            _ => 1,
        }
    }
}

impl Opcode {
    /// Clocks the pipeline is held by a command that does nothing else:
    /// fixed waits, whatever the pipeline is doing (`doc-verified` \[2]).
    /// `None` for the commands that do work and for `SyncFull`, which waits
    /// until all work is done and raises the interrupt.
    #[must_use]
    pub const fn stall_clocks(self) -> Option<u32> {
        match self {
            Self::NoOp => Some(1),
            Self::SyncLoad => Some(25),
            Self::SyncTile => Some(33),
            Self::SyncPipe => Some(50),
            _ => None,
        }
    }
}

/// Longest command, in words: a triangle with shade, texture and depth.
pub const MAX_WORDS: usize = 22;

/// Pipeline selected by bits 53..52 of the mode word (quirk 3).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum CycleType {
    #[default]
    OneCycle = 0,
    TwoCycle = 1,
    Copy = 2,
    Fill = 3,
}

impl CycleType {
    /// The cycle type of a mode word.
    #[must_use]
    pub const fn of(other_modes: u64) -> Self {
        match (other_modes >> 52) & 3 {
            0 => Self::OneCycle,
            1 => Self::TwoCycle,
            2 => Self::Copy,
            _ => Self::Fill,
        }
    }
}

/// Bit fields of the mode word (`SetOtherModes`).
pub mod other_modes {
    /// Pixels of one primitive reach memory before the next ones are read.
    pub const ATOMIC_PRIMITIVE: u64 = 1 << 55;
    pub const CYCLE_TYPE_SHIFT: u32 = 52;
    pub const PERSPECTIVE: u64 = 1 << 51;
    pub const DETAIL_TEXTURE: u64 = 1 << 50;
    pub const SHARPEN_TEXTURE: u64 = 1 << 49;
    pub const TEXTURE_LOD: u64 = 1 << 48;
    pub const TLUT_ENABLE: u64 = 1 << 47;
    /// Palette entries are intensity-alpha instead of RGBA.
    pub const TLUT_TYPE: u64 = 1 << 46;
    /// Four-texel sampling instead of point sampling.
    pub const SAMPLE_TYPE: u64 = 1 << 45;
    pub const MID_TEXEL: u64 = 1 << 44;
    pub const BI_LERP_0: u64 = 1 << 43;
    pub const BI_LERP_1: u64 = 1 << 42;
    pub const CONVERT_ONE: u64 = 1 << 41;
    pub const KEY_ENABLE: u64 = 1 << 40;
    pub const RGB_DITHER_SHIFT: u32 = 38;
    pub const ALPHA_DITHER_SHIFT: u32 = 36;
    /// Blender selectors, two bits each, first and second cycle: the
    /// multiplicand colours and factors of the two terms.
    pub const BLEND_M1A_0_SHIFT: u32 = 30;
    pub const BLEND_M1A_1_SHIFT: u32 = 28;
    pub const BLEND_M1B_0_SHIFT: u32 = 26;
    pub const BLEND_M1B_1_SHIFT: u32 = 24;
    pub const BLEND_M2A_0_SHIFT: u32 = 22;
    pub const BLEND_M2A_1_SHIFT: u32 = 20;
    pub const BLEND_M2B_0_SHIFT: u32 = 18;
    pub const BLEND_M2B_1_SHIFT: u32 = 16;
    pub const FORCE_BLEND: u64 = 1 << 14;
    pub const ALPHA_COVERAGE_SELECT: u64 = 1 << 13;
    pub const COVERAGE_TIMES_ALPHA: u64 = 1 << 12;
    pub const Z_MODE_SHIFT: u32 = 10;
    pub const COVERAGE_DEST_SHIFT: u32 = 8;
    pub const COLOR_ON_COVERAGE: u64 = 1 << 7;
    pub const IMAGE_READ: u64 = 1 << 6;
    pub const Z_UPDATE: u64 = 1 << 5;
    pub const Z_COMPARE: u64 = 1 << 4;
    pub const ANTIALIAS: u64 = 1 << 3;
    /// Depth comes from the primitive depth register, not the pixel.
    pub const Z_SOURCE: u64 = 1 << 2;
    pub const DITHER_ALPHA: u64 = 1 << 1;
    pub const ALPHA_COMPARE: u64 = 1 << 0;
}

/// Selector fields of the combiner word (`SetCombine`): `(shift, bits)`.
/// The combiner computes `(A - B) * C + D` for colour and for alpha, in each
/// of two cycles. The one-cycle pipeline uses the second-cycle selectors.
pub mod combine {
    pub const COLOR_A_0: (u32, u32) = (52, 4);
    pub const COLOR_C_0: (u32, u32) = (47, 5);
    pub const ALPHA_A_0: (u32, u32) = (44, 3);
    pub const ALPHA_C_0: (u32, u32) = (41, 3);
    pub const COLOR_A_1: (u32, u32) = (37, 4);
    pub const COLOR_C_1: (u32, u32) = (32, 5);
    pub const COLOR_B_0: (u32, u32) = (28, 4);
    pub const COLOR_B_1: (u32, u32) = (24, 4);
    pub const ALPHA_A_1: (u32, u32) = (21, 3);
    pub const ALPHA_C_1: (u32, u32) = (18, 3);
    pub const COLOR_D_0: (u32, u32) = (15, 3);
    pub const ALPHA_B_0: (u32, u32) = (12, 3);
    pub const ALPHA_D_0: (u32, u32) = (9, 3);
    pub const COLOR_D_1: (u32, u32) = (6, 3);
    pub const ALPHA_B_1: (u32, u32) = (3, 3);
    pub const ALPHA_D_1: (u32, u32) = (0, 3);

    /// Extracts one selector from the combiner word.
    #[must_use]
    pub const fn field(word: u64, selector: (u32, u32)) -> u32 {
        ((word >> selector.0) & ((1 << selector.1) - 1)) as u32
    }
}

/// Bits `high..=low` of a command word.
#[must_use]
pub(crate) const fn bits(word: u64, high: u32, low: u32) -> u32 {
    ((word >> low) & ((1 << (high - low + 1)) - 1)) as u32
}

/// A screen rectangle in unsigned 10.2 fixed point (quirk 2). `xh`, `yh` is
/// the upper-left corner and `xl`, `yl` the lower-right one.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rectangle {
    pub xl: u16,
    pub yl: u16,
    pub xh: u16,
    pub yh: u16,
}

/// Fields of `FillRectangle` and of the first word of the texture
/// rectangles.
#[must_use]
pub const fn rectangle(word: u64) -> Rectangle {
    Rectangle {
        xl: bits(word, 55, 44) as u16,
        yl: bits(word, 43, 32) as u16,
        xh: bits(word, 23, 12) as u16,
        yh: bits(word, 11, 0) as u16,
    }
}

/// Fields of `SetScissor`: the corners are stored the other way round, with
/// the upper-left corner in the high half.
#[must_use]
pub const fn scissor(word: u64) -> Rectangle {
    Rectangle {
        xh: bits(word, 55, 44) as u16,
        yh: bits(word, 43, 32) as u16,
        xl: bits(word, 23, 12) as u16,
        yl: bits(word, 11, 0) as u16,
    }
}

/// `SetScissor` bit 25: skip one field of an interlaced frame.
pub const SCISSOR_FIELD: u64 = 1 << 25;
/// `SetScissor` bit 24: with bit 25, keep odd lines instead of even ones.
pub const SCISSOR_ODD: u64 = 1 << 24;

/// Tile index (bits 26..24) of the tile, load and texture-rectangle commands.
#[must_use]
pub const fn tile_index(word: u64) -> usize {
    bits(word, 26, 24) as usize
}

/// Second word of a texture rectangle: start coordinates (signed 10.5) and
/// steps per pixel (signed 5.10).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TextureStep {
    pub s: i16,
    pub t: i16,
    pub dsdx: i16,
    pub dtdy: i16,
}

/// Fields of the second word of a texture rectangle.
#[must_use]
pub const fn texture_step(word: u64) -> TextureStep {
    TextureStep {
        s: bits(word, 63, 48) as i16,
        t: bits(word, 47, 32) as i16,
        dsdx: bits(word, 31, 16) as i16,
        dtdy: bits(word, 15, 0) as i16,
    }
}

/// Fields of `SetColorImage` and `SetTextureImage`. `SetMaskImage` uses the
/// address only.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Image {
    /// Pixel format: 0 RGBA, 1 YUV, 2 colour-indexed, 3 intensity-alpha,
    /// 4 intensity.
    pub format: u8,
    /// Pixel size: 0 for 4 bits, 1 for 8, 2 for 16, 3 for 32.
    pub size: u8,
    /// Width in pixels (the field holds width minus one).
    pub width: u16,
    /// Address in main memory, 24 bits.
    pub address: u32,
}

/// Fields of an image command.
#[must_use]
pub const fn image(word: u64) -> Image {
    Image {
        format: bits(word, 55, 53) as u8,
        size: bits(word, 52, 51) as u8,
        width: bits(word, 41, 32) as u16 + 1,
        address: bits(word, 23, 0),
    }
}

/// Fields of the first triangle word. Heights are signed 11.2 (quirk 2).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TriangleHeader {
    /// The major edge is on the left.
    pub left_major: bool,
    /// Number of mip levels minus one.
    pub level: u8,
    pub tile: u8,
    pub yl: i16,
    pub ym: i16,
    pub yh: i16,
}

/// Sign-extends the low `width` bits of `value`.
const fn sign_extend(value: u32, width: u32) -> i32 {
    ((value << (32 - width)) as i32) >> (32 - width)
}

/// Fields of the first word of a triangle.
#[must_use]
pub const fn triangle_header(word: u64) -> TriangleHeader {
    TriangleHeader {
        left_major: bits(word, 55, 55) != 0,
        level: bits(word, 53, 51) as u8,
        tile: bits(word, 50, 48) as u8,
        yl: sign_extend(bits(word, 45, 32), 14) as i16,
        ym: sign_extend(bits(word, 29, 16), 14) as i16,
        yh: sign_extend(bits(word, 13, 0), 14) as i16,
    }
}

/// One edge of a triangle: position (signed 11.16, 28 bits stored) and
/// slope (signed 13.16, 30 bits stored). Words 1, 2 and 3 of a triangle hold
/// the low, high (major) and middle edges in that order, position in the
/// upper half and slope in the lower half. The low edge starts at `ym`, the
/// other two at `yh` rounded down to a whole line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Edge {
    pub x: i32,
    pub dxdy: i32,
}

impl Default for Edge {
    fn default() -> Self {
        Self::blank()
    }
}

impl Edge {
    /// The value before anything has happened.
    pub(crate) const fn blank() -> Self {
        Self { x: 0, dxdy: 0 }
    }
}

/// Fields of an edge word.
#[must_use]
pub const fn edge(word: u64) -> Edge {
    Edge {
        x: sign_extend((word >> 32) as u32, 28),
        dxdy: sign_extend(word as u32, 30),
    }
}

/// Four interpolated attributes, each with 16 more fraction bits in the
/// lower half than the pixel stages use: the value where the major edge
/// meets the first line, and the change per pixel (`dx`), per line along
/// the major edge (`de`) and per line (`dy`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Coefficients {
    pub start: [i32; 4],
    pub dx: [i32; 4],
    pub de: [i32; 4],
    pub dy: [i32; 4],
}

/// Joins a word of four upper halves with a word of four lower halves.
fn join(upper: u64, lower: u64) -> [i32; 4] {
    core::array::from_fn(|lane| {
        let shift = 48 - 16 * lane as u32;
        u32::from((upper >> shift) as u16) << 16 | u32::from((lower >> shift) as u16)
    })
    .map(|value: u32| value as i32)
}

/// The eight texture words of a triangle: S, T and W, signed 10.21. The
/// fourth attribute is not used.
#[must_use]
pub fn texture_coefficients(words: &[u64; 8]) -> Coefficients {
    Coefficients {
        start: join(words[0], words[2]),
        dx: join(words[1], words[3]),
        de: join(words[4], words[6]),
        dy: join(words[5], words[7]),
    }
}

/// The eight shade words of a triangle: red, green, blue and alpha, signed
/// 15.16. The integer part of a start value has 9 bits.
#[must_use]
pub fn shade_coefficients(words: &[u64; 8]) -> Coefficients {
    let mut out = texture_coefficients(words);
    out.start = out.start.map(|value| sign_extend(value as u32, 25));
    out
}

/// The two depth words of a triangle, signed 15.16.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DepthCoefficients {
    pub start: i32,
    pub dx: i32,
    pub de: i32,
    pub dy: i32,
}

/// Fields of the two depth words.
#[must_use]
pub const fn depth_coefficients(words: &[u64; 2]) -> DepthCoefficients {
    DepthCoefficients {
        start: (words[0] >> 32) as i32,
        dx: words[0] as i32,
        de: (words[1] >> 32) as i32,
        dy: words[1] as i32,
    }
}

/// Fields of `LoadBlock`. The corner is in whole texels, unlike the other
/// tile commands.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BlockLoad {
    pub s: u16,
    pub t: u16,
    pub last_s: u16,
    /// Lines per 64-bit word, unsigned 1.11.
    pub dxt: u16,
}

/// Fields of `LoadBlock`; the tile number is [`tile_index`].
#[must_use]
pub const fn block_load(word: u64) -> BlockLoad {
    BlockLoad {
        s: bits(word, 55, 44) as u16,
        t: bits(word, 43, 32) as u16,
        last_s: bits(word, 23, 12) as u16,
        dxt: bits(word, 11, 0) as u16,
    }
}

/// Chroma key of one colour channel.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Key {
    /// Half width of the window, unsigned 4.8.
    pub width: u16,
    pub center: u8,
    pub scale: u8,
}

/// Fields of `SetKeyGb`: the green and the blue channel.
#[must_use]
pub const fn key_gb(word: u64) -> [Key; 2] {
    [
        Key {
            width: bits(word, 55, 44) as u16,
            center: bits(word, 31, 24) as u8,
            scale: bits(word, 23, 16) as u8,
        },
        Key {
            width: bits(word, 43, 32) as u16,
            center: bits(word, 15, 8) as u8,
            scale: bits(word, 7, 0) as u8,
        },
    ]
}

/// Fields of `SetKeyR`.
#[must_use]
pub const fn key_r(word: u64) -> Key {
    Key {
        width: bits(word, 27, 16) as u16,
        center: bits(word, 15, 8) as u8,
        scale: bits(word, 7, 0) as u8,
    }
}

/// Fields of `SetConvert`: the constants K0 to K5, nine raw bits each. The
/// stage that uses a constant decides how its sign is read.
#[must_use]
pub const fn convert(word: u64) -> [u16; 6] {
    [
        bits(word, 53, 45) as u16,
        bits(word, 44, 36) as u16,
        bits(word, 35, 27) as u16,
        bits(word, 26, 18) as u16,
        bits(word, 17, 9) as u16,
        bits(word, 8, 0) as u16,
    ]
}

/// Fields of `SetPrimDepth`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PrimitiveDepth {
    /// Integer part of the depth; the fraction is zero.
    pub z: u16,
    pub dz: u16,
}

/// Fields of `SetPrimDepth`.
#[must_use]
pub const fn primitive_depth(word: u64) -> PrimitiveDepth {
    PrimitiveDepth {
        z: bits(word, 31, 16) as u16,
        dz: bits(word, 15, 0) as u16,
    }
}

/// Fields of `SetPrimColor`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PrimitiveColor {
    /// Lower bound of the level-of-detail value.
    pub min_level: u8,
    /// Combiner input; the level-of-detail stage does not use it.
    pub lod_fraction: u8,
    /// Red, green, blue, alpha.
    pub color: [u8; 4],
}

/// Fields of `SetPrimColor`.
#[must_use]
pub const fn primitive_color(word: u64) -> PrimitiveColor {
    PrimitiveColor {
        min_level: bits(word, 47, 40) as u8,
        lod_fraction: bits(word, 39, 32) as u8,
        color: (word as u32).to_be_bytes(),
    }
}
