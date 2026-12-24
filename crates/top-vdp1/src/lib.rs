// SPDX-License-Identifier: MPL-2.0
//! # Sega Saturn VDP1 (Sega 315-5883, Hitachi HD64440)
//!
//! ## Used in
//!
//! Sega Saturn, all console models.
//!
//! ## Overview
//!
//! VDP1 draws sprites, polygons and lines into a frame buffer by walking a
//! list of command tables in its VRAM. It owns 512 KiB of VRAM (command
//! tables, character patterns, colour lookup tables, Gouraud tables) and two
//! 256 KiB frame buffers: one is drawn into while the other is read by VDP2
//! as its sprite layer, and they are exchanged at a frame change. It runs on
//! the system clock. Official \[1].
//!
//! ## Register / port map
//!
//! Offsets from the VDP1 register base (CPU address `05D0_0000h`); 16-bit
//! registers. Official \[1].
//!
//! ```text
//! 00 TVMR  W  bit 3 VBE (erase in V-blank), bits 2..0 TVM (frame buffer shape)
//! 02 FBCR  W  bit 4 EOS, bit 3 DIE, bit 2 DIL, bit 1 FCM, bit 0 FCT
//! 04 PTMR  W  bits 1..0 PTM: 0 idle, 1 start now, 2 start at each frame change
//! 06 EWDR  W  erase / write data (one 16-bit pixel or two 8-bit pixels)
//! 08 EWLR  W  erase upper left: bits 14..9 X1, bits 8..0 Y1
//! 0A EWRR  W  erase lower right: bits 15..9 X3, bits 8..0 Y3
//!             X counts 8 pixels, or 16 with 8-bit pixels; the right edge is
//!             X3 times the unit, minus 1 (pp. 47, 137)
//! 0C ENDR  W  any write ends drawing
//! 10 EDSR  R  bit 1 CEF (the list ended in this frame), bit 0 BEF (in the
//!             frame before)
//! 12 LOPR  R  address / 8 of the last command processed
//! 14 COPR  R  address / 8 of the command being processed
//! 16 MODR  R  bits 15..12 version, bit 8 PTM bit 1, bit 7 EOS, bit 6 DIE,
//!             bit 5 DIL, bit 4 FCM, bit 3 VBE, bits 2..0 TVM
//!
//! TVM  0  512 x 256, 16 bits      1  1024 x 256, 8 bits (high resolution)
//!      2  512 x 256, 16 bits, rotation   3  512 x 512, 8 bits, rotation
//!      4  512 x 256, 16 bits, HDTV
//!
//! Command table, 32 bytes, big-endian words:
//! 00 CMDCTRL  bit 15 END, bits 14..12 JP, bits 11..8 ZP, bits 5..4 Dir,
//!             bits 3..0 Comm
//! 02 CMDLINK  address / 8 of the linked table
//! 04 CMDPMOD  bit 15 MON, bit 12 HSS, bit 11 Pclp, bit 10 Clip, bit 9 Cmod,
//!             bit 8 Mesh, bit 7 ECD, bit 6 SPD, bits 5..3 colour mode,
//!             bits 2..0 colour calculation
//! 06 CMDCOLR  colour bank, lookup table address / 8, or RGB colour
//! 08 CMDSRCA  character address / 8
//! 0A CMDSIZE  bits 13..8 width / 8, bits 7..0 height
//! 0C..1A      XA YA XB YB XC YC XD YD, signed
//! 1C CMDGRDA  Gouraud table address / 8
//! 1E          not used
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **List walk.** Processing starts at VRAM address 0. `JP` selects the
//!    next table: the following one, the linked one, a call to the linked one
//!    (one return address is kept) or a return; the same four with bit 14
//!    set skip the drawing of this table. `END` stops the list. Official
//!    \[1]. A list that never ends runs until the frame change: quirk 5.
//! 2. **Forward mapping.** Scaled and distorted sprites and polygons are
//!    drawn by stepping along two opposite edges and plotting a texture line
//!    between each pair of edge points, with an extra pixel where the line
//!    steps diagonally so that no hole appears. Pixels can therefore be
//!    plotted more than once, which shows with half transparency and mesh.
//!    Official \[1] for the principle. `draw.rs`, rules 9 to 14, has the
//!    stepping rule that decides which pixels are plotted and how often
//!    (U-4810).
//! 3. **End codes and transparency.** In the palette modes the pattern value
//!    of all ones is an end code that stops the texture line when it has
//!    appeared twice, unless `ECD` is set, and value 0 is transparent unless
//!    `SPD` is set. In RGB mode the end code is `7FFFh`. Official \[1].
//! 4. **Colour calculation** uses the pixel already in the frame buffer for
//!    shadow and half transparency, so the result depends on drawing order
//!    and on double plotting. Gouraud adds a per-corner signed offset to each
//!    5-bit channel. These modes are defined only for RGB frame buffer
//!    pixels. Official \[1].
//! 5. **Frame change and erase.** With `VBE`, `FCM` and `FCT` all 0 the
//!    buffers change every field and the new displayed buffer is erased line
//!    by line after VDP2 has read it. `FCM` alone erases in the next field,
//!    `FCM` with `FCT` changes in the next field, and all three erase in
//!    V-blank and then change; the other combinations are prohibited.
//!    Official \[1] pp. 38 to 41. The rules of the change and of the erase
//!    unit are in `frame.rs`.
//! 6. **Drawing takes time.** The draw-end signal goes to the SCU when the
//!    list ends. The time per command and per pixel is not documented:
//!    U-4812. Until it is settled a board supplies a cost table.
//! 7. **Coordinates** have 13 bits, signed, to which the local coordinate
//!    offset of 11 bits is added. \[1] gives 11 bits; programs leave the upper
//!    ones in a wrong state. Reading of \[3] and \[4].
//!
//! ## Known unknowns
//!
//! - U-4810: edge stepping and plotting rule for forward-mapped shapes.
//! - U-4811: clocks of the erase, and the exact dot of the change.
//! - U-4812: drawing time per command and per pixel.
//! - U-4813: whether the user clipping rectangle includes its edges.
//! - U-4814: nested calls and returns without a call.
//!
//! ## References
//!
//! 1. Sega, *VDP1 User's Manual*, document ST-013-R3-061694: registers,
//!    command tables, drawing and frame buffer chapters. Page numbers are the
//!    printed ones.
//! 2. Tower of Power, `docs/research/saturn/README.md` §4.2.
//! 3. Mednafen, Sega Saturn module (`mednafen/ss/vdp1.c` in the libretro
//!    fork), read for behaviour.
//! 4. Ymir, `docs/dev-notes/` and the software renderer, read for behaviour.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod canvas;
pub mod draw;
mod frame;
mod pattern;
mod shape;

use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, ordered_blocks, pod_struct};

/// VRAM size in bytes.
pub const VRAM_BYTES: usize = 0x8_0000;
/// Size of one frame buffer in bytes.
pub const FRAME_BUFFER_BYTES: usize = 0x4_0000;
/// Size of a command table in bytes.
pub const COMMAND_BYTES: usize = 32;
/// Value of the version field of MODR. Reading of \[1].
pub const CHIP_VERSION: u16 = 1;

/// Register offsets from the VDP1 register base.
pub mod reg {
    pub const TVMR: u32 = 0x00;
    pub const FBCR: u32 = 0x02;
    pub const PTMR: u32 = 0x04;
    pub const EWDR: u32 = 0x06;
    pub const EWLR: u32 = 0x08;
    pub const EWRR: u32 = 0x0A;
    pub const ENDR: u32 = 0x0C;
    pub const EDSR: u32 = 0x10;
    pub const LOPR: u32 = 0x12;
    pub const COPR: u32 = 0x14;
    pub const MODR: u32 = 0x16;
}

/// TVMR bits.
pub mod tvmr {
    /// VDP2 reads the frame buffer through rotation.
    pub const ROTATION: u16 = 1 << 1;
    /// Erase in V-blank.
    pub const VBE: u16 = 1 << 3;
}

/// FBCR bits.
pub mod fbcr {
    /// Double interlace: draw the odd lines.
    pub const DIL: u16 = 1 << 2;
    /// Double interlace drawing.
    pub const DIE: u16 = 1 << 3;
    /// High-speed shrink reads the odd columns.
    pub const EOS: u16 = 1 << 4;
}

/// EDSR bits.
pub mod edsr {
    /// The list ended in the frame before.
    pub const BEF: u16 = 1 << 0;
    /// The list ended in this frame.
    pub const CEF: u16 = 1 << 1;
}

/// Frame buffer shape, TVMR bits 2..0. Official \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrameShape {
    /// 512 x 256, 16-bit pixels.
    Normal,
    /// 1024 x 256, 8-bit pixels.
    HighResolution,
    /// 512 x 256, 16-bit pixels, read by VDP2 through rotation.
    Rotation16,
    /// 512 x 512, 8-bit pixels, read by VDP2 through rotation.
    Rotation8,
    /// 512 x 256, 16-bit pixels, HDTV scan.
    Hdtv,
    /// A code \[1] does not define.
    Undefined(u8),
}

impl FrameShape {
    #[must_use]
    pub const fn from_tvmr(tvmr: u16) -> Self {
        match tvmr & 7 {
            0 => Self::Normal,
            1 => Self::HighResolution,
            2 => Self::Rotation16,
            3 => Self::Rotation8,
            4 => Self::Hdtv,
            5 => Self::Undefined(5),
            6 => Self::Undefined(6),
            _ => Self::Undefined(7),
        }
    }

    /// Width in pixels, height in lines and bytes per pixel. An undefined
    /// code is treated as the normal shape here; what the chip does is not
    /// documented.
    #[must_use]
    pub const fn geometry(self) -> (u32, u32, u32) {
        match self {
            Self::HighResolution => (1024, 256, 1),
            Self::Rotation8 => (512, 512, 1),
            Self::Normal | Self::Rotation16 | Self::Hdtv | Self::Undefined(_) => (512, 256, 2),
        }
    }
}

/// What a command table draws or sets, CMDCTRL bits 3..0. Official \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    NormalSprite,
    ScaledSprite,
    DistortedSprite,
    Polygon,
    Polyline,
    Line,
    UserClipping,
    SystemClipping,
    LocalCoordinates,
    /// Codes C to F, which stop the list. Reading of \[3].
    Undefined(u8),
}

/// How the list continues, CMDCTRL bits 13..12. Official \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Jump {
    /// The table that follows this one.
    Next,
    /// The table at CMDLINK.
    Assign,
    /// The table at CMDLINK, remembering the following one.
    Call,
    /// The table remembered by the last call.
    Return,
}

/// Pattern format, CMDPMOD bits 5..3. Official \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColourMode {
    /// 4 bits per pixel, CMDCOLR is the colour bank.
    Bank16,
    /// 4 bits per pixel through a 16-word lookup table at CMDCOLR * 8.
    Lookup16,
    /// 8 bits per pixel, 6 used.
    Bank64,
    /// 8 bits per pixel, 7 used.
    Bank128,
    /// 8 bits per pixel.
    Bank256,
    /// 16 bits per pixel, RGB.
    Rgb,
    /// Codes 6 and 7.
    Undefined(u8),
}

/// Colour calculation, CMDPMOD bits 2..0. Official \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColourCalculation {
    Replace,
    Shadow,
    HalfLuminance,
    HalfTransparency,
    Gouraud,
    GouraudHalfLuminance,
    GouraudHalfTransparency,
    /// Code 5.
    Undefined,
}

/// CMDPMOD bits.
pub mod pmod {
    /// Write only the top bit of the frame buffer pixel.
    pub const MSB_ON: u16 = 1 << 15;
    /// High-speed shrink.
    pub const HSS: u16 = 1 << 12;
    /// Pre-clipping disabled.
    pub const PRE_CLIP_OFF: u16 = 1 << 11;
    /// User clipping enabled.
    pub const CLIP: u16 = 1 << 10;
    /// With `CLIP`: draw outside the user clipping rectangle.
    pub const CLIP_OUTSIDE: u16 = 1 << 9;
    pub const MESH: u16 = 1 << 8;
    /// End codes disabled.
    pub const END_CODE_OFF: u16 = 1 << 7;
    /// Transparent pixels drawn.
    pub const TRANSPARENT_OFF: u16 = 1 << 6;
}

/// One command table as stored in VRAM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Command {
    pub ctrl: u16,
    pub link: u16,
    pub pmod: u16,
    pub colr: u16,
    pub srca: u16,
    pub size: u16,
    /// XA, YA, XB, YB, XC, YC, XD, YD.
    pub vertices: [i16; 8],
    pub grda: u16,
}

impl Command {
    /// Read a table from its 32 bytes.
    #[must_use]
    pub fn parse(bytes: &[u8; COMMAND_BYTES]) -> Self {
        let word = |index: usize| u16::from_be_bytes([bytes[index * 2], bytes[index * 2 + 1]]);
        let signed = |index: usize| i16::from_be_bytes([bytes[index * 2], bytes[index * 2 + 1]]);
        Self {
            ctrl: word(0),
            link: word(1),
            pmod: word(2),
            colr: word(3),
            srca: word(4),
            size: word(5),
            vertices: [
                signed(6),
                signed(7),
                signed(8),
                signed(9),
                signed(10),
                signed(11),
                signed(12),
                signed(13),
            ],
            grda: word(14),
        }
    }

    /// The list ends at this table.
    #[must_use]
    pub const fn end(&self) -> bool {
        self.ctrl & 0x8000 != 0
    }

    /// This table is not drawn; only its jump is followed.
    #[must_use]
    pub const fn skip(&self) -> bool {
        self.ctrl & 0x4000 != 0
    }

    #[must_use]
    pub const fn jump(&self) -> Jump {
        match (self.ctrl >> 12) & 3 {
            0 => Jump::Next,
            1 => Jump::Assign,
            2 => Jump::Call,
            _ => Jump::Return,
        }
    }

    #[must_use]
    pub const fn kind(&self) -> Kind {
        match self.ctrl & 0xF {
            0 => Kind::NormalSprite,
            1 => Kind::ScaledSprite,
            // Codes 3, 7 and B act as their neighbours. Reading of \[3].
            2 | 3 => Kind::DistortedSprite,
            4 => Kind::Polygon,
            5 | 7 => Kind::Polyline,
            6 => Kind::Line,
            8 | 11 => Kind::UserClipping,
            9 => Kind::SystemClipping,
            10 => Kind::LocalCoordinates,
            code => Kind::Undefined(code.to_be_bytes()[1]),
        }
    }

    /// Zoom point of a scaled sprite, CMDCTRL bits 11..8: 0 uses two
    /// corners; otherwise bits 1..0 select left, centre or right and bits
    /// 3..2 top, middle or bottom.
    #[must_use]
    pub const fn zoom_point(&self) -> u16 {
        (self.ctrl >> 8) & 0xF
    }

    /// Horizontal and vertical flip of the character.
    #[must_use]
    pub const fn flip(&self) -> (bool, bool) {
        (self.ctrl & 0x10 != 0, self.ctrl & 0x20 != 0)
    }

    #[must_use]
    pub const fn colour_mode(&self) -> ColourMode {
        match (self.pmod >> 3) & 7 {
            0 => ColourMode::Bank16,
            1 => ColourMode::Lookup16,
            2 => ColourMode::Bank64,
            3 => ColourMode::Bank128,
            4 => ColourMode::Bank256,
            5 => ColourMode::Rgb,
            6 => ColourMode::Undefined(6),
            _ => ColourMode::Undefined(7),
        }
    }

    #[must_use]
    pub const fn colour_calculation(&self) -> ColourCalculation {
        match self.pmod & 7 {
            0 => ColourCalculation::Replace,
            1 => ColourCalculation::Shadow,
            2 => ColourCalculation::HalfLuminance,
            3 => ColourCalculation::HalfTransparency,
            4 => ColourCalculation::Gouraud,
            6 => ColourCalculation::GouraudHalfLuminance,
            7 => ColourCalculation::GouraudHalfTransparency,
            _ => ColourCalculation::Undefined,
        }
    }

    /// Character width in pixels (a multiple of 8, at most 504) and height
    /// in lines (at most 255).
    #[must_use]
    pub fn character_size(&self) -> (u32, u32) {
        (
            u32::from((self.size >> 8) & 0x3F) * 8,
            u32::from(self.size & 0xFF),
        )
    }

    /// VRAM byte address of the linked table.
    #[must_use]
    pub fn link_address(&self) -> u32 {
        u32::from(self.link) << 3
    }

    /// VRAM byte address of the character pattern.
    #[must_use]
    pub fn character_address(&self) -> u32 {
        u32::from(self.srca) << 3
    }

    /// VRAM byte address of the Gouraud table (four RGB words).
    #[must_use]
    pub fn gouraud_address(&self) -> u32 {
        u32::from(self.grda) << 3
    }
}

/// Registers, latches and the list walk position.
#[allow(clippy::struct_excessive_bools, reason = "independent chip latches")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Vdp1State {
    /// TVMR, bits 3..0.
    pub tvmr: u16,
    /// FBCR, bits 4..0.
    pub fbcr: u16,
    /// PTMR, bits 1..0.
    pub ptmr: u16,
    pub ewdr: u16,
    pub ewlr: u16,
    pub ewrr: u16,
    /// EDSR, bits 1..0.
    pub edsr: u16,
    pub lopr: u16,
    pub copr: u16,
    /// Which frame buffer is drawn into (0 or 1); the other is displayed.
    pub draw_buffer: u8,
    /// The list is being processed.
    pub drawing: bool,
    /// VRAM byte address of the next table to process.
    pub next_command: u32,
    /// Return address kept by a call; valid when `in_call`.
    pub return_command: u32,
    pub in_call: bool,
    /// Local coordinate offset.
    pub local: [i16; 2],
    /// System clipping lower right corner.
    pub system_clip: [i16; 2],
    /// User clipping rectangle: left, top, right, bottom.
    pub user_clip: [i16; 4],
    /// FBCR was written with FCM 1 since the last field.
    pub manual_pending: bool,
    /// TVMR, EWDR, EWLR and EWRR as the erase unit took them at the last
    /// change of the buffers.
    pub erase_shape: u16,
    pub erase_data: u16,
    pub erase_from: u16,
    pub erase_to: u16,
    /// The displayed buffer is erased in this field, and the next line to do.
    pub field_erase: bool,
    pub erase_line: u16,
    /// The erase of a rotated buffer waits for the V-blank.
    pub blank_erase_pending: bool,
    /// The erase in V-blank runs.
    pub blank_erase: bool,
}

pod_struct!(Vdp1State {
    1 => tvmr: u16,
    2 => fbcr: u16,
    3 => ptmr: u16,
    4 => ewdr: u16,
    5 => ewlr: u16,
    6 => ewrr: u16,
    7 => edsr: u16,
    8 => lopr: u16,
    9 => copr: u16,
    10 => draw_buffer: u8,
    11 => drawing: bool,
    12 => next_command: u32,
    13 => return_command: u32,
    14 => in_call: bool,
    15 => local: [i16; 2],
    16 => system_clip: [i16; 2],
    17 => user_clip: [i16; 4],
    18 => manual_pending: bool,
    19 => erase_shape: u16,
    20 => erase_data: u16,
    21 => erase_from: u16,
    22 => erase_to: u16,
    23 => field_erase: bool,
    24 => erase_line: u16,
    25 => blank_erase_pending: bool,
    26 => blank_erase: bool,
});

impl Vdp1State {
    /// Registers after reset. \[1] gives most write-only registers no reset
    /// value; zero is this model's choice and software sets them at start.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            tvmr: 0,
            fbcr: 0,
            ptmr: 0,
            ewdr: 0,
            ewlr: 0,
            ewrr: 0,
            edsr: 0,
            lopr: 0,
            copr: 0,
            draw_buffer: 0,
            drawing: false,
            next_command: 0,
            return_command: 0,
            in_call: false,
            local: [0; 2],
            system_clip: [0; 2],
            user_clip: [0; 4],
            manual_pending: false,
            erase_shape: 0,
            erase_data: 0,
            erase_from: 0,
            erase_to: 0,
            field_erase: false,
            erase_line: 0,
            blank_erase_pending: false,
            blank_erase: false,
        }
    }

    /// MODR as the bus reads it.
    #[must_use]
    pub const fn modr(&self) -> u16 {
        (CHIP_VERSION << 12)
            | ((self.ptmr & 2) << 7)
            | ((self.fbcr & 0x1E) << 3)
            | (self.tvmr & 0xF)
    }
}

/// What a register write asks for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effect {
    None,
    /// PTMR was written with 1: the list started, call [`Vdp1::step_list`].
    StartDrawing,
    /// ENDR was written: the list stopped.
    EndDrawing,
}

/// Board identity of the fitted VDP1. Nothing varies between consoles that
/// this model knows of; the type exists for the state contract.
#[derive(Clone, Copy, Debug)]
pub struct Config;

/// The instance path in the machine (ADR-0056 §3).
pub const PATH: [u8; 4] = [4, 0, 0, 0];
const VRAM_ID: MemId = MemId {
    path: PATH,
    key: 1,
};
const FB0_ID: MemId = MemId {
    path: PATH,
    key: 2,
};
const FB1_ID: MemId = MemId {
    path: PATH,
    key: 3,
};

/// The VDP1.
pub struct Vdp1 {
    config: Config,
    state: Vdp1State,
    vram: MemBlock,
    frame_buffer_0: MemBlock,
    frame_buffer_1: MemBlock,
}

impl Vdp1 {
    /// A chip with cleared memories. The power-on contents of VRAM and of
    /// the frame buffers are undefined on hardware; integration replaces
    /// the zero fill with the project's seeded fill.
    #[must_use]
    pub fn new(config: Config) -> Self {
        Self {
            config,
            state: Vdp1State::power_on(),
            vram: MemBlock::new(VRAM_ID, MemClass::Volatile, VRAM_BYTES),
            frame_buffer_0: MemBlock::new(FB0_ID, MemClass::Volatile, FRAME_BUFFER_BYTES),
            frame_buffer_1: MemBlock::new(FB1_ID, MemClass::Volatile, FRAME_BUFFER_BYTES),
        }
    }

    #[must_use]
    pub const fn state(&self) -> &Vdp1State {
        &self.state
    }

    #[must_use]
    pub fn vram(&self) -> &[u8] {
        self.vram.bytes()
    }

    /// Store `bytes` at byte address `address`, wrapped into VRAM. The bus
    /// writes one, two or four bytes at an aligned address, which never cross
    /// the end; a longer range that would is refused and returns `false`.
    #[must_use = "a refused write is a core bug"]
    pub fn write_vram(&mut self, address: u32, bytes: &[u8]) -> bool {
        self.vram
            .write((address as usize) & (VRAM_BYTES - 1), bytes)
    }

    /// The buffer the list is drawn into; the CPU's frame buffer window
    /// reaches this one.
    #[must_use]
    pub fn draw_buffer(&self) -> &[u8] {
        self.frame_buffer(self.state.draw_buffer)
    }

    /// Store `bytes` at byte address `address` of the draw buffer, wrapped
    /// into it. Refused, returning `false`, when the range crosses its end.
    #[must_use = "a refused write is a core bug"]
    pub fn write_draw_buffer(&mut self, address: u32, bytes: &[u8]) -> bool {
        let buffer = if self.state.draw_buffer & 1 == 0 {
            &mut self.frame_buffer_0
        } else {
            &mut self.frame_buffer_1
        };
        buffer.write((address as usize) & (FRAME_BUFFER_BYTES - 1), bytes)
    }

    /// The buffer VDP2 reads as the sprite layer.
    #[must_use]
    pub fn display_buffer(&self) -> &[u8] {
        self.frame_buffer(!self.state.draw_buffer)
    }

    fn frame_buffer(&self, number: u8) -> &[u8] {
        if number & 1 == 0 {
            self.frame_buffer_0.bytes()
        } else {
            self.frame_buffer_1.bytes()
        }
    }

    /// The command table at VRAM byte address `address` (wrapped into VRAM
    /// and aligned down to 8 bytes; a table that would cross the end of
    /// VRAM wraps to its start, which is this model's reading).
    #[must_use]
    pub fn command(&self, address: u32) -> Command {
        let mut bytes = [0; COMMAND_BYTES];
        let base = (address as usize) & (VRAM_BYTES - 1) & !7;
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = self.vram.bytes()[(base + index) & (VRAM_BYTES - 1)];
        }
        Command::parse(&bytes)
    }

    /// Word read of the register at `offset`. Write-only registers and
    /// offsets with no register return `None`; the board decides the bus
    /// value (U-4801).
    #[must_use]
    pub const fn read(&self, offset: u32) -> Option<u16> {
        match offset {
            reg::EDSR => Some(self.state.edsr),
            reg::LOPR => Some(self.state.lopr),
            reg::COPR => Some(self.state.copr),
            reg::MODR => Some(self.state.modr()),
            _ => None,
        }
    }

    /// Word write of the register at `offset`.
    pub fn write(&mut self, offset: u32, value: u16) -> Effect {
        let s = &mut self.state;
        match offset {
            reg::TVMR => s.tvmr = value & 0xF,
            reg::FBCR => {
                s.fbcr = value & 0x1F;
                s.manual_pending |= value & 2 != 0;
            }
            reg::PTMR => {
                s.ptmr = value & 3;
                if s.ptmr == 1 {
                    self.start_list();
                    return Effect::StartDrawing;
                }
            }
            reg::EWDR => s.ewdr = value,
            reg::EWLR => s.ewlr = value & 0x7FFF,
            reg::EWRR => s.ewrr = value,
            reg::ENDR => {
                s.drawing = false;
                return Effect::EndDrawing;
            }
            _ => {}
        }
        Effect::None
    }
}

impl Stateful for Vdp1 {
    type Scalars = Vdp1State;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"SAV1";
    const VERSION: u16 = 2;

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.state;
    }

    fn load_scalars(&mut self, source: &Self::Scalars) {
        self.state = *source;
    }

    fn validate(st: &Self::Scalars, _: &Self::Config) -> Result<(), StateError> {
        let registers_fit = st.tvmr <= 0xF
            && st.fbcr <= 0x1F
            && st.ptmr <= 3
            && st.edsr <= 3
            && st.ewlr <= 0x7FFF
            && st.erase_shape <= 0xF
            && st.erase_from <= 0x7FFF
            && st.erase_line <= 0x1FF
            && st.draw_buffer <= 1;
        let walk_fits = (st.next_command as usize) < VRAM_BYTES
            && (st.return_command as usize) < VRAM_BYTES
            && st.next_command % 8 == 0
            && st.return_command % 8 == 0;
        if registers_fit && walk_fits {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    ordered_blocks!(
        vram => VRAM_ID,
        frame_buffer_0 => FB0_ID,
        frame_buffer_1 => FB1_ID,
    );
}

#[cfg(test)]
mod draw_tests;
#[cfg(test)]
mod frame_tests;
#[cfg(test)]
mod shape_tests;
#[cfg(test)]
mod tests;
