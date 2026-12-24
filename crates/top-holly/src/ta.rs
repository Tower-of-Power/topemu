// SPDX-License-Identifier: MPL-2.0
//! # Tile accelerator input parameters
//!
//! ## Overview
//!
//! The program feeds the tile accelerator through the TA FIFO at physical
//! address `10000000`, by store-queue bursts or by channel 2 DMA, in units of
//! 32 bytes. Every unit starts with a parameter control word (PCW). A
//! parameter is one unit (8 words) or two (16 words). (official \[1] §3.4,
//! confidence high)
//!
//! There are two families.
//!
//! - **Control and global parameters** open or close a list and set the
//!   state for the vertices that follow: end of list, user tile clip, object
//!   list set, polygon or modifier volume, sprite.
//! - **Vertex parameters** carry one strip vertex, or one whole quad for a
//!   sprite, or one whole triangle for a modifier volume.
//!
//! The layout of a global parameter and of the vertices after it follows from
//! the object control bits of the *global* parameter's PCW; the same bits in
//! a vertex parameter's PCW are ignored. [`PolygonKind::select`] and
//! [`VertexKind::select`] encode the selection tables. (official \[1] §3.4.3,
//! confidence high)
//!
//! ## Parameter layouts
//!
//! Word 0 is always the PCW. Floats are IEEE 754 single precision; this
//! module keeps them as raw bit patterns so that parsing is exact and the
//! types stay `Eq`.
//!
//! | Polygon kind | Words | Content after the PCW |
//! |---|---|---|
//! | 0 | 8 | ISP/TSP, TSP, texture control, 2 ignored, sort-DMA size, sort-DMA next |
//! | 1 | 8 | ISP/TSP, TSP, texture control, face colour A, R, G, B |
//! | 2 | 16 | as kind 0, then face colour ARGB, face offset colour ARGB |
//! | 3 | 8 | ISP/TSP, TSP 0, texture 0, TSP 1, texture 1, sort-DMA size, next |
//! | 4 | 16 | as kind 3, then face colour 0 ARGB, face colour 1 ARGB |
//! | Sprite | 8 | ISP/TSP, TSP, texture control, base colour, offset colour, sort-DMA size, next |
//! | Modifier volume | 8 | ISP/TSP (volume instruction), 6 ignored |
//!
//! | Vertex kind | Words | Content after the PCW |
//! |---|---|---|
//! | 0 | 8 | X, Y, Z, 2 ignored, base colour, ignored |
//! | 1 | 8 | X, Y, Z, base A, R, G, B |
//! | 2 | 8 | X, Y, Z, 2 ignored, base intensity, ignored |
//! | 3 | 8 | X, Y, Z, U, V, base colour, offset colour |
//! | 4 | 8 | X, Y, Z, U/V 16-bit, ignored, base colour, offset colour |
//! | 5 | 16 | X, Y, Z, U, V, 2 ignored, base ARGB, offset ARGB |
//! | 6 | 16 | X, Y, Z, U/V 16-bit, 3 ignored, base ARGB, offset ARGB |
//! | 7 | 8 | X, Y, Z, U, V, base intensity, offset intensity |
//! | 8 | 8 | X, Y, Z, U/V 16-bit, ignored, base intensity, offset intensity |
//! | 9 | 8 | X, Y, Z, base colour 0, base colour 1, 2 ignored |
//! | 10 | 8 | X, Y, Z, base intensity 0, base intensity 1, 2 ignored |
//! | 11 | 16 | X, Y, Z, U0, V0, base 0, offset 0, U1, V1, base 1, offset 1, 4 ignored |
//! | 12 | 16 | X, Y, Z, U/V 0, ignored, base 0, offset 0, U/V 1, ignored, base 1, offset 1, 4 ignored |
//! | 13 | 16 | as kind 11 with intensities |
//! | 14 | 16 | as kind 12 with intensities |
//! | Sprite 0 | 16 | A x y z, B x y z, C x y z, D x y, 4 ignored |
//! | Sprite 1 | 16 | A x y z, B x y z, C x y z, D x y, ignored, A U/V, B U/V, C U/V |
//! | Modifier volume | 16 | A x y z, B x y z, C x y z, 6 ignored |
//!
//! ## Behaviour and quirks
//!
//! 1. A 16-bit U/V word holds U in bits 31:16 and V in bits 15:0. Each is the
//!    upper half of a single-precision float whose lower 16 bits are zero.
//!    (official \[1] §3.4.4, confidence high)
//! 2. A sprite's fourth corner has no Z and no U/V: the chip derives them
//!    from the plane through A, B and C. (official \[1] §3.4.4, confidence
//!    high)
//! 3. Intensity mode 2 reuses the face colour of the previous intensity
//!    mode 1 global parameter, so its global parameter has the kind 0 or
//!    kind 3 layout. (official \[1] §3.4.3, confidence high)
//! 4. The offset bit only has an effect on a textured polygon. (official
//!    \[1], confidence medium)
//! 5. The list type field of the PCW is only read from the first global
//!    parameter after the previous end of list; it is ignored while a list
//!    is open. (official \[1] §3.4.2, confidence medium)
//! 6. A PCW with a reserved parameter type raises the illegal parameter
//!    error interrupt (`sb.rs`). What the TA does with the following units is
//!    not documented (U-5224).
//! 7. The strip length field (1, 2, 4 or 6 triangles) only limits how the TA
//!    cuts a long strip into object-list entries when the group enable bit
//!    is set. (official \[1], confidence medium) Reference 2 reports that
//!    the user clip field behaves differently from the documentation: the
//!    chip takes it from every global parameter, whatever the group enable
//!    bit says. (homebrew \[2], confidence medium)
//! 8. The floating colour layout combined with two volumes has no vertex
//!    kind in reference 1 (U-5221): the selection functions return `None`.
//!
//! ## Known unknowns
//!
//! U-5221 (floating colour with two volumes), U-5224 (TA behaviour after an
//! illegal parameter and on overflow of the object-list or parameter area).
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    developer documentation, §3.4 "Tile accelerator" with its subsections
//!    on the parameter control word, the global parameters and the vertex
//!    parameters. Quoted from memory in this pass; re-read every table
//!    against the document before the first build.
//! 2. `KallistiOS`, the homebrew system library, header and vertex layout
//!    declarations (`dc/pvr/pvr_header.h`, `dc/pvr.h`).
//!    <https://github.com/KallistiOS/KallistiOS>
//!
//! Checked against \[2] after this module was written, with no difference:
//! the bit positions of the PCW, of the TSP word, of bits 31:25 of the
//! ISP/TSP word and of bits 31:25 of the texture control word, the codes of
//! every enumeration above, the global parameter kinds 0, 1 and 3, the
//! sprite parameter, the user tile clip parameter and the vertex kinds 3, 9,
//! 11, sprite 0, sprite 1 and modifier volume.

use top_state::Pod;

use crate::texture::PixelFormat;
use crate::{bit, bits};

/// Physical address of the TA FIFO polygon path.
pub const FIFO_POLYGON: u32 = 0x1000_0000;
/// Physical address of the TA FIFO YUV converter path.
pub const FIFO_YUV: u32 = 0x1080_0000;
/// Physical address of the TA FIFO direct texture path.
pub const FIFO_TEXTURE: u32 = 0x1100_0000;
/// Number of 32-bit words in one TA input unit.
pub const UNIT_WORDS: usize = 8;

/// The five display lists, in the order of their PCW encoding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum ListType {
    #[default]
    Opaque = 0,
    OpaqueModifierVolume = 1,
    Translucent = 2,
    TranslucentModifierVolume = 3,
    PunchThrough = 4,
}

impl ListType {
    /// Decodes the three-bit list type field; values 5 to 7 are reserved.
    #[must_use]
    pub const fn from_bits(value: u32) -> Option<Self> {
        match value {
            0 => Some(Self::Opaque),
            1 => Some(Self::OpaqueModifierVolume),
            2 => Some(Self::Translucent),
            3 => Some(Self::TranslucentModifierVolume),
            4 => Some(Self::PunchThrough),
            _ => None,
        }
    }

    /// True for the two modifier volume lists.
    #[must_use]
    pub const fn is_modifier_volume(self) -> bool {
        matches!(
            self,
            Self::OpaqueModifierVolume | Self::TranslucentModifierVolume
        )
    }
}

/// Parameter type, PCW bits 31:29.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParaType {
    EndOfList,
    UserTileClip,
    ObjectListSet,
    /// Polygon, or modifier volume when the open list is a volume list.
    PolygonOrModifierVolume,
    Sprite,
    Vertex,
    /// Values 3 and 6 (quirk 6).
    Reserved,
}

/// User tile clip use, PCW bits 17:16.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserClip {
    Disabled,
    /// Value 1, documented as reserved.
    Reserved,
    /// Only tiles inside the user clip rectangle receive the primitive.
    Inside,
    /// Only tiles outside the user clip rectangle receive the primitive.
    Outside,
}

/// Colour layout, PCW bits 5:4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColType {
    /// 32-bit ARGB, 8 bits per component.
    Packed,
    /// Four floats: A, R, G, B.
    Floating,
    /// Face colour in the global parameter, intensity per vertex.
    Intensity1,
    /// As [`ColType::Intensity1`], with the previous face colour (quirk 3).
    Intensity2,
}

/// The parameter control word.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pcw(pub u32);

impl Pcw {
    /// Bits 31:29.
    #[must_use]
    pub const fn para_type(self) -> ParaType {
        match bits(self.0, 29, 3) {
            0 => ParaType::EndOfList,
            1 => ParaType::UserTileClip,
            2 => ParaType::ObjectListSet,
            4 => ParaType::PolygonOrModifierVolume,
            5 => ParaType::Sprite,
            7 => ParaType::Vertex,
            _ => ParaType::Reserved,
        }
    }

    /// Bit 28: this vertex is the last of its strip.
    #[must_use]
    pub const fn end_of_strip(self) -> bool {
        bit(self.0, 28)
    }

    /// Bits 26:24 (quirk 5).
    #[must_use]
    pub const fn list_type(self) -> Option<ListType> {
        ListType::from_bits(bits(self.0, 24, 3))
    }

    /// Bit 23: the strip length and user clip fields of this word replace
    /// the current group settings. The user clip field may apply without this
    /// bit (quirk 7).
    #[must_use]
    pub const fn group_enable(self) -> bool {
        bit(self.0, 23)
    }

    /// Bits 19:18 decoded to the maximum triangles per object-list entry.
    #[must_use]
    pub const fn strip_len(self) -> u32 {
        match bits(self.0, 18, 2) {
            0 => 1,
            1 => 2,
            2 => 4,
            _ => 6,
        }
    }

    /// Bits 17:16.
    #[must_use]
    pub const fn user_clip(self) -> UserClip {
        match bits(self.0, 16, 2) {
            0 => UserClip::Disabled,
            1 => UserClip::Reserved,
            2 => UserClip::Inside,
            _ => UserClip::Outside,
        }
    }

    /// Bit 7: the polygon is affected by modifier volumes.
    #[must_use]
    pub const fn shadow(self) -> bool {
        bit(self.0, 7)
    }

    /// Bit 6: two-volume layout (a second set of TSP data per polygon). In a
    /// modifier volume list this bit has the documented meaning "last
    /// triangle of the volume" (confidence medium).
    #[must_use]
    pub const fn volume(self) -> bool {
        bit(self.0, 6)
    }

    /// Bits 5:4.
    #[must_use]
    pub const fn col_type(self) -> ColType {
        match bits(self.0, 4, 2) {
            0 => ColType::Packed,
            1 => ColType::Floating,
            2 => ColType::Intensity1,
            _ => ColType::Intensity2,
        }
    }

    /// Bit 3.
    #[must_use]
    pub const fn texture(self) -> bool {
        bit(self.0, 3)
    }

    /// Bit 2 (quirk 4).
    #[must_use]
    pub const fn offset(self) -> bool {
        bit(self.0, 2)
    }

    /// Bit 1: colours are interpolated across the triangle.
    #[must_use]
    pub const fn gouraud(self) -> bool {
        bit(self.0, 1)
    }

    /// Bit 0: U and V are 16-bit halves of one word (quirk 1).
    #[must_use]
    pub const fn uv16(self) -> bool {
        bit(self.0, 0)
    }
}

/// Depth compare mode, ISP/TSP instruction bits 31:29. The compared value is
/// `1/w`, so "greater" means nearer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepthCompare {
    Never,
    Less,
    Equal,
    LessOrEqual,
    Greater,
    NotEqual,
    GreaterOrEqual,
    Always,
}

/// Culling mode, ISP/TSP instruction bits 28:27.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CullMode {
    None,
    /// Culled when the absolute determinant is below `FPU_CULL_VAL`.
    Small,
    /// Culled when small or the determinant is negative.
    Negative,
    /// Culled when small or the determinant is positive.
    Positive,
}

/// How a modifier volume triangle takes part, ISP/TSP instruction bits 31:29
/// in a volume list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VolumeInstruction {
    /// Not the last triangle of its volume.
    Normal,
    /// Last triangle of an inclusion volume.
    InsideLast,
    /// Last triangle of an exclusion volume.
    OutsideLast,
    /// Values 3 to 7, not documented.
    Reserved,
}

/// The ISP/TSP instruction word. The TA copies bits 25:22 from the PCW's
/// texture, offset, gouraud and 16-bit U/V bits when it stores the
/// parameter. (official \[1] §3.4.3, confidence high)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IspTspWord(pub u32);

impl IspTspWord {
    /// Bits 31:29.
    #[must_use]
    pub const fn depth_compare(self) -> DepthCompare {
        match bits(self.0, 29, 3) {
            0 => DepthCompare::Never,
            1 => DepthCompare::Less,
            2 => DepthCompare::Equal,
            3 => DepthCompare::LessOrEqual,
            4 => DepthCompare::Greater,
            5 => DepthCompare::NotEqual,
            6 => DepthCompare::GreaterOrEqual,
            _ => DepthCompare::Always,
        }
    }

    /// Bits 31:29 read as a modifier volume instruction.
    #[must_use]
    pub const fn volume_instruction(self) -> VolumeInstruction {
        match bits(self.0, 29, 3) {
            0 => VolumeInstruction::Normal,
            1 => VolumeInstruction::InsideLast,
            2 => VolumeInstruction::OutsideLast,
            _ => VolumeInstruction::Reserved,
        }
    }

    /// Bits 28:27.
    #[must_use]
    pub const fn cull_mode(self) -> CullMode {
        match bits(self.0, 27, 2) {
            0 => CullMode::None,
            1 => CullMode::Small,
            2 => CullMode::Negative,
            _ => CullMode::Positive,
        }
    }

    /// Bit 26: the polygon does not update the depth.
    #[must_use]
    pub const fn z_write_disable(self) -> bool {
        bit(self.0, 26)
    }

    /// Bit 25.
    #[must_use]
    pub const fn texture(self) -> bool {
        bit(self.0, 25)
    }

    /// Bit 24.
    #[must_use]
    pub const fn offset(self) -> bool {
        bit(self.0, 24)
    }

    /// Bit 23.
    #[must_use]
    pub const fn gouraud(self) -> bool {
        bit(self.0, 23)
    }

    /// Bit 22.
    #[must_use]
    pub const fn uv16(self) -> bool {
        bit(self.0, 22)
    }

    /// Bit 21: cache bypass.
    #[must_use]
    pub const fn cache_bypass(self) -> bool {
        bit(self.0, 21)
    }

    /// Bit 20: the mip-map level calculation is forced per pixel.
    #[must_use]
    pub const fn dcalc_ctrl(self) -> bool {
        bit(self.0, 20)
    }
}

/// Blend factor of the source or the destination, TSP instruction bits 31:29
/// and 28:26. "Other" is the destination colour for the source factor and
/// the source colour for the destination factor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlendFactor {
    Zero,
    One,
    OtherColour,
    InverseOtherColour,
    SrcAlpha,
    InverseSrcAlpha,
    DstAlpha,
    InverseDstAlpha,
}

impl BlendFactor {
    const fn from_bits(value: u32) -> Self {
        match value {
            0 => Self::Zero,
            1 => Self::One,
            2 => Self::OtherColour,
            3 => Self::InverseOtherColour,
            4 => Self::SrcAlpha,
            5 => Self::InverseSrcAlpha,
            6 => Self::DstAlpha,
            _ => Self::InverseDstAlpha,
        }
    }
}

/// Fog source, TSP instruction bits 23:22.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FogMode {
    /// Fog table indexed by depth, colour `FOG_COL_RAM`.
    LookUpTable,
    /// Alpha of the offset colour, colour `FOG_COL_VERT`.
    PerVertex,
    NoFog,
    /// The table value replaces the polygon colour and alpha.
    LookUpTable2,
}

/// Texture filter, TSP instruction bits 14:13.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterMode {
    Point,
    Bilinear,
    /// First pass of the two-pass trilinear filter.
    TrilinearA,
    /// Second pass of the two-pass trilinear filter.
    TrilinearB,
}

/// Texture and shading combine, TSP instruction bits 7:6.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadeMode {
    /// Texture colour plus offset colour; texture alpha.
    Decal,
    /// Texture colour times base colour plus offset; texture alpha.
    Modulate,
    /// Texture blended over the base colour by texture alpha; base alpha.
    DecalAlpha,
    /// As [`ShadeMode::Modulate`] with alpha also multiplied.
    ModulateAlpha,
}

/// The TSP instruction word. (official \[1] §3.4.3, confidence high)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TspWord(pub u32);

impl TspWord {
    /// Bits 31:29.
    #[must_use]
    pub const fn src_factor(self) -> BlendFactor {
        BlendFactor::from_bits(bits(self.0, 29, 3))
    }

    /// Bits 28:26.
    #[must_use]
    pub const fn dst_factor(self) -> BlendFactor {
        BlendFactor::from_bits(bits(self.0, 26, 3))
    }

    /// Bit 25: the source is the secondary accumulation buffer.
    #[must_use]
    pub const fn src_select(self) -> bool {
        bit(self.0, 25)
    }

    /// Bit 24: the destination is the secondary accumulation buffer.
    #[must_use]
    pub const fn dst_select(self) -> bool {
        bit(self.0, 24)
    }

    /// Bits 23:22.
    #[must_use]
    pub const fn fog(self) -> FogMode {
        match bits(self.0, 22, 2) {
            0 => FogMode::LookUpTable,
            1 => FogMode::PerVertex,
            2 => FogMode::NoFog,
            _ => FogMode::LookUpTable2,
        }
    }

    /// Bit 21: the colour is clamped to `FOG_CLAMP_MIN`..`FOG_CLAMP_MAX`.
    #[must_use]
    pub const fn colour_clamp(self) -> bool {
        bit(self.0, 21)
    }

    /// Bit 20: the vertex alpha is used; clear means alpha is 1.0.
    #[must_use]
    pub const fn use_alpha(self) -> bool {
        bit(self.0, 20)
    }

    /// Bit 19: the texture alpha is read as 1.0.
    #[must_use]
    pub const fn ignore_texture_alpha(self) -> bool {
        bit(self.0, 19)
    }

    /// Bit 18: the texture is mirrored on every second repeat along U.
    #[must_use]
    pub const fn flip_u(self) -> bool {
        bit(self.0, 18)
    }

    /// Bit 17: as [`TspWord::flip_u`], along V.
    #[must_use]
    pub const fn flip_v(self) -> bool {
        bit(self.0, 17)
    }

    /// Bit 16: U is clamped to 0..1 instead of repeating.
    #[must_use]
    pub const fn clamp_u(self) -> bool {
        bit(self.0, 16)
    }

    /// Bit 15: as [`TspWord::clamp_u`], along V.
    #[must_use]
    pub const fn clamp_v(self) -> bool {
        bit(self.0, 15)
    }

    /// Bits 14:13.
    #[must_use]
    pub const fn filter(self) -> FilterMode {
        match bits(self.0, 13, 2) {
            0 => FilterMode::Point,
            1 => FilterMode::Bilinear,
            2 => FilterMode::TrilinearA,
            _ => FilterMode::TrilinearB,
        }
    }

    /// Bit 12: super-sampled (anisotropic) texture lookup.
    #[must_use]
    pub const fn super_sample(self) -> bool {
        bit(self.0, 12)
    }

    /// Bits 11:8: mip-map level adjust, unsigned 2.2 fixed point; `4` is 1.0.
    #[must_use]
    pub const fn mipmap_d_adjust(self) -> u32 {
        bits(self.0, 8, 4)
    }

    /// Bits 7:6.
    #[must_use]
    pub const fn shade(self) -> ShadeMode {
        match bits(self.0, 6, 2) {
            0 => ShadeMode::Decal,
            1 => ShadeMode::Modulate,
            2 => ShadeMode::DecalAlpha,
            _ => ShadeMode::ModulateAlpha,
        }
    }

    /// Bits 5:3 decoded: texture width in texels, 8 to 1024.
    #[must_use]
    pub const fn u_size(self) -> u32 {
        8 << bits(self.0, 3, 3)
    }

    /// Bits 2:0 decoded: texture height in texels, 8 to 1024.
    #[must_use]
    pub const fn v_size(self) -> u32 {
        8 << bits(self.0, 0, 3)
    }
}

/// The texture control word. (official \[1] §3.4.3, confidence high)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextureControl(pub u32);

impl TextureControl {
    /// Bit 31: the texture has mip-map levels.
    #[must_use]
    pub const fn mipmapped(self) -> bool {
        bit(self.0, 31)
    }

    /// Bit 30: the texture is VQ compressed.
    #[must_use]
    pub const fn vq(self) -> bool {
        bit(self.0, 30)
    }

    /// Bits 29:27.
    #[must_use]
    pub const fn pixel_format(self) -> PixelFormat {
        PixelFormat::from_bits(bits(self.0, 27, 3))
    }

    /// Bit 26, for the non-palette formats: the texels are in raster order
    /// instead of twiddled order.
    #[must_use]
    pub const fn non_twiddled(self) -> bool {
        bit(self.0, 26)
    }

    /// Bit 25, for the non-palette formats: the width comes from
    /// `TEXT_CONTROL` (stride texture). Only valid with raster order.
    #[must_use]
    pub const fn stride_select(self) -> bool {
        bit(self.0, 25)
    }

    /// Palette bank of a 4-bit palette texture, bits 26:21 (64 banks of 16
    /// entries).
    #[must_use]
    pub const fn palette_selector4(self) -> u32 {
        bits(self.0, 21, 6)
    }

    /// Palette bank of an 8-bit palette texture, bits 26:25 (4 banks of 256
    /// entries).
    #[must_use]
    pub const fn palette_selector8(self) -> u32 {
        bits(self.0, 25, 2)
    }

    /// Bits 20:0: texture address in units of 8 bytes, in the 64-bit view of
    /// texture memory.
    #[must_use]
    pub const fn address(self) -> u32 {
        bits(self.0, 0, 21)
    }
}

/// Layout of a polygon global parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolygonKind {
    Type0,
    Type1,
    Type2,
    Type3,
    Type4,
}

impl PolygonKind {
    /// Selects the layout from a polygon global parameter's PCW. `None`:
    /// floating colour with two volumes (quirk 8).
    #[must_use]
    pub const fn select(pcw: Pcw) -> Option<Self> {
        match (pcw.col_type(), pcw.volume()) {
            (ColType::Packed | ColType::Floating | ColType::Intensity2, false) => Some(Self::Type0),
            (ColType::Intensity1, false) => {
                if pcw.texture() && pcw.offset() {
                    Some(Self::Type2)
                } else {
                    Some(Self::Type1)
                }
            }
            (ColType::Packed | ColType::Intensity2, true) => Some(Self::Type3),
            (ColType::Intensity1, true) => Some(Self::Type4),
            (ColType::Floating, true) => None,
        }
    }

    /// Size of the parameter in 32-bit words.
    #[must_use]
    pub const fn words(self) -> usize {
        match self {
            Self::Type0 | Self::Type1 | Self::Type3 => 8,
            Self::Type2 | Self::Type4 => 16,
        }
    }
}

/// Layout of a vertex parameter. `P0` to `P14` are the polygon vertex types
/// 0 to 14 of reference 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VertexKind {
    P0,
    P1,
    P2,
    P3,
    P4,
    P5,
    P6,
    P7,
    P8,
    P9,
    P10,
    P11,
    P12,
    P13,
    P14,
    /// Sprite without texture.
    Sprite0,
    /// Sprite with texture.
    Sprite1,
    ModifierVolume,
}

impl VertexKind {
    /// Selects the polygon vertex layout from the PCW of the *global*
    /// parameter that precedes the vertices. `None`: floating colour with
    /// two volumes (quirk 8).
    #[must_use]
    pub const fn select(pcw: Pcw) -> Option<Self> {
        let uv16 = pcw.uv16();
        match (pcw.texture(), pcw.volume(), pcw.col_type()) {
            (false, false, ColType::Packed) => Some(Self::P0),
            (false, false, ColType::Floating) => Some(Self::P1),
            (false, false, ColType::Intensity1 | ColType::Intensity2) => Some(Self::P2),
            (true, false, ColType::Packed) => Some(if uv16 { Self::P4 } else { Self::P3 }),
            (true, false, ColType::Floating) => Some(if uv16 { Self::P6 } else { Self::P5 }),
            (true, false, ColType::Intensity1 | ColType::Intensity2) => {
                Some(if uv16 { Self::P8 } else { Self::P7 })
            }
            (false, true, ColType::Packed) => Some(Self::P9),
            (false, true, ColType::Intensity1 | ColType::Intensity2) => Some(Self::P10),
            (true, true, ColType::Packed) => Some(if uv16 { Self::P12 } else { Self::P11 }),
            (true, true, ColType::Intensity1 | ColType::Intensity2) => {
                Some(if uv16 { Self::P14 } else { Self::P13 })
            }
            (_, true, ColType::Floating) => None,
        }
    }

    /// Selects the sprite vertex layout from the sprite global parameter's
    /// PCW.
    #[must_use]
    pub const fn select_sprite(pcw: Pcw) -> Self {
        if pcw.texture() {
            Self::Sprite1
        } else {
            Self::Sprite0
        }
    }

    /// Size of the parameter in 32-bit words.
    #[must_use]
    pub const fn words(self) -> usize {
        match self {
            Self::P0
            | Self::P1
            | Self::P2
            | Self::P3
            | Self::P4
            | Self::P7
            | Self::P8
            | Self::P9
            | Self::P10 => 8,
            Self::P5
            | Self::P6
            | Self::P11
            | Self::P12
            | Self::P13
            | Self::P14
            | Self::Sprite0
            | Self::Sprite1
            | Self::ModifierVolume => 16,
        }
    }
}

/// One colour as it arrives in a vertex parameter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Colour {
    /// The layout has no such colour.
    #[default]
    Absent,
    /// 32-bit ARGB.
    Packed(u32),
    /// A, R, G, B as float bit patterns.
    Floating([u32; 4]),
    /// One float bit pattern that scales the face colour.
    Intensity(u32),
}

/// A decoded polygon vertex (kinds `P0` to `P14`). Index 0 of each pair is
/// volume 0; index 1 is only filled by the two-volume kinds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vertex {
    pub end_of_strip: bool,
    /// X, Y and Z (`1/w`) as float bit patterns. X and Y are screen pixels.
    pub xyz: [u32; 3],
    /// U and V as float bit patterns (quirk 1 already applied).
    pub uv: [[u32; 2]; 2],
    pub base: [Colour; 2],
    pub offset: [Colour; 2],
}

const fn split_uv16(word: u32) -> [u32; 2] {
    [word & 0xFFFF_0000, (word & 0xFFFF) << 16]
}

const fn argb(words: &[u32; 16], first: usize) -> Colour {
    Colour::Floating(four(words, first))
}

impl Vertex {
    /// Decodes a polygon vertex parameter. Only the first eight words are
    /// read for an 8-word kind. `None` for the sprite and modifier volume
    /// kinds, which have their own types.
    #[must_use]
    pub const fn parse(kind: VertexKind, w: &[u32; 16]) -> Option<Self> {
        let mut v = Self {
            end_of_strip: Pcw(w[0]).end_of_strip(),
            xyz: [w[1], w[2], w[3]],
            uv: [[0; 2]; 2],
            base: [Colour::Absent; 2],
            offset: [Colour::Absent; 2],
        };
        match kind {
            VertexKind::P0 => v.base[0] = Colour::Packed(w[6]),
            VertexKind::P1 => v.base[0] = argb(w, 4),
            VertexKind::P2 => v.base[0] = Colour::Intensity(w[6]),
            VertexKind::P3 | VertexKind::P4 => {
                v.base[0] = Colour::Packed(w[6]);
                v.offset[0] = Colour::Packed(w[7]);
            }
            VertexKind::P5 | VertexKind::P6 => {
                v.base[0] = argb(w, 8);
                v.offset[0] = argb(w, 12);
            }
            VertexKind::P7 | VertexKind::P8 => {
                v.base[0] = Colour::Intensity(w[6]);
                v.offset[0] = Colour::Intensity(w[7]);
            }
            VertexKind::P9 => v.base = [Colour::Packed(w[4]), Colour::Packed(w[5])],
            VertexKind::P10 => v.base = [Colour::Intensity(w[4]), Colour::Intensity(w[5])],
            VertexKind::P11 | VertexKind::P12 => {
                v.base = [Colour::Packed(w[6]), Colour::Packed(w[10])];
                v.offset = [Colour::Packed(w[7]), Colour::Packed(w[11])];
            }
            VertexKind::P13 | VertexKind::P14 => {
                v.base = [Colour::Intensity(w[6]), Colour::Intensity(w[10])];
                v.offset = [Colour::Intensity(w[7]), Colour::Intensity(w[11])];
            }
            VertexKind::Sprite0 | VertexKind::Sprite1 | VertexKind::ModifierVolume => return None,
        }
        match kind {
            VertexKind::P3 | VertexKind::P5 | VertexKind::P7 => v.uv[0] = [w[4], w[5]],
            VertexKind::P4 | VertexKind::P6 | VertexKind::P8 => v.uv[0] = split_uv16(w[4]),
            VertexKind::P11 | VertexKind::P13 => v.uv = [[w[4], w[5]], [w[8], w[9]]],
            VertexKind::P12 | VertexKind::P14 => v.uv = [split_uv16(w[4]), split_uv16(w[8])],
            _ => {}
        }
        Some(v)
    }
}

/// A decoded sprite vertex parameter: one whole quad.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpriteVertex {
    /// Corners A, B and C: X, Y, Z as float bit patterns.
    pub abc: [[u32; 3]; 3],
    /// Corner D: X and Y only (quirk 2).
    pub d: [u32; 2],
    /// 16-bit U/V words of corners A, B and C; zero for `Sprite0`.
    pub uv: [u32; 3],
}

impl SpriteVertex {
    /// Decodes a sprite vertex parameter of kind `Sprite0` or `Sprite1`.
    #[must_use]
    pub const fn parse(kind: VertexKind, w: &[u32; 16]) -> Self {
        let uv = if matches!(kind, VertexKind::Sprite1) {
            [w[13], w[14], w[15]]
        } else {
            [0; 3]
        };
        Self {
            abc: [[w[1], w[2], w[3]], [w[4], w[5], w[6]], [w[7], w[8], w[9]]],
            d: [w[10], w[11]],
            uv,
        }
    }
}

/// A decoded modifier volume vertex parameter: one whole triangle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModifierTriangle {
    /// Corners A, B and C: X, Y, Z as float bit patterns.
    pub abc: [[u32; 3]; 3],
}

impl ModifierTriangle {
    /// Decodes a modifier volume vertex parameter.
    #[must_use]
    pub const fn parse(w: &[u32; 16]) -> Self {
        Self {
            abc: [[w[1], w[2], w[3]], [w[4], w[5], w[6]], [w[7], w[8], w[9]]],
        }
    }
}

/// A decoded polygon global parameter. Index 1 of each pair is only filled
/// by the two-volume kinds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PolygonGlobal {
    pub pcw: Pcw,
    pub isp_tsp: IspTspWord,
    pub tsp: [TspWord; 2],
    pub texture: [TextureControl; 2],
    /// Face colours A, R, G, B as float bit patterns, per volume; `None`
    /// when the layout has none.
    pub face_base: [Option<[u32; 4]>; 2],
    /// Face offset colour (kind 2 only).
    pub face_offset: Option<[u32; 4]>,
    /// Data size for sort DMA; zero for kind 1, which has no such word.
    pub sort_dma_size: u32,
    /// Next address for sort DMA; zero for kind 1.
    pub sort_dma_next: u32,
}

const fn four(words: &[u32; 16], first: usize) -> [u32; 4] {
    [
        words[first],
        words[first + 1],
        words[first + 2],
        words[first + 3],
    ]
}

impl PolygonGlobal {
    /// Decodes a polygon global parameter. Only the first eight words are
    /// read for an 8-word kind.
    #[must_use]
    pub const fn parse(kind: PolygonKind, w: &[u32; 16]) -> Self {
        let mut g = Self {
            pcw: Pcw(w[0]),
            isp_tsp: IspTspWord(w[1]),
            tsp: [TspWord(w[2]), TspWord(0)],
            texture: [TextureControl(w[3]), TextureControl(0)],
            face_base: [None; 2],
            face_offset: None,
            sort_dma_size: w[6],
            sort_dma_next: w[7],
        };
        match kind {
            PolygonKind::Type0 => {}
            PolygonKind::Type1 => {
                g.face_base[0] = Some(four(w, 4));
                g.sort_dma_size = 0;
                g.sort_dma_next = 0;
            }
            PolygonKind::Type2 => {
                g.face_base[0] = Some(four(w, 8));
                g.face_offset = Some(four(w, 12));
            }
            PolygonKind::Type3 | PolygonKind::Type4 => {
                g.tsp[1] = TspWord(w[4]);
                g.texture[1] = TextureControl(w[5]);
                if matches!(kind, PolygonKind::Type4) {
                    g.face_base = [Some(four(w, 8)), Some(four(w, 12))];
                }
            }
        }
        g
    }
}

/// A decoded sprite global parameter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpriteGlobal {
    pub pcw: Pcw,
    pub isp_tsp: IspTspWord,
    pub tsp: TspWord,
    pub texture: TextureControl,
    /// Packed ARGB base colour of the whole quad.
    pub base: u32,
    /// Packed ARGB offset colour of the whole quad.
    pub offset: u32,
    pub sort_dma_size: u32,
    pub sort_dma_next: u32,
}

impl SpriteGlobal {
    /// Decodes a sprite global parameter.
    #[must_use]
    pub const fn parse(w: &[u32; 8]) -> Self {
        Self {
            pcw: Pcw(w[0]),
            isp_tsp: IspTspWord(w[1]),
            tsp: TspWord(w[2]),
            texture: TextureControl(w[3]),
            base: w[4],
            offset: w[5],
            sort_dma_size: w[6],
            sort_dma_next: w[7],
        }
    }
}

/// A user tile clip parameter, or the rectangle of an object list set
/// parameter: an inclusive rectangle in tile units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct TileRect {
    #[id(1)]
    pub x_min: u32,
    #[id(2)]
    pub y_min: u32,
    #[id(3)]
    pub x_max: u32,
    #[id(4)]
    pub y_max: u32,
}

impl TileRect {
    /// Decodes words 4 to 7 of the parameter. X uses 6 bits, Y uses 4 bits.
    #[must_use]
    pub const fn parse(w: &[u32; 8]) -> Self {
        Self {
            x_min: w[4] & 0x3F,
            y_min: w[5] & 0x0F,
            x_max: w[6] & 0x3F,
            y_max: w[7] & 0x0F,
        }
    }
}

/// Word 1 of an object list set parameter: bits 23:2 point at an object
/// list the program built itself. (official \[1] §3.4.3, confidence medium)
#[must_use]
pub const fn object_list_set_pointer(w: &[u32; 8]) -> u32 {
    w[1] & 0x00FF_FFFC
}

/// What the TA input stage remembers between units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct InputState {
    /// The list that is open.
    #[id(1)]
    pub list: Option<ListType>,
    /// Bit `n` set: list type `n` was completed in this frame.
    #[id(2)]
    pub lists_done: u8,
    /// PCW of the last polygon or sprite global parameter.
    #[id(3)]
    pub global_pcw: u32,
    /// Current user tile clip.
    #[id(4)]
    pub user_clip: TileRect,
    /// True while the second unit of a 16-word parameter is expected.
    #[id(5)]
    pub second_half: bool,
    /// First unit of a 16-word parameter, kept until the second arrives.
    #[id(6)]
    pub held: [u32; UNIT_WORDS],
}
