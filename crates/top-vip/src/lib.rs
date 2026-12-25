// SPDX-License-Identifier: MPL-2.0
//! Nintendo VIP (Virtual Image Processor, marked `VUE-VIP`), the Virtual
//! Boy video chip, with the memory it owns.
//!
//! The crate is the chip alone. It holds the memory map, the registers, the
//! frame sequence and the column scan-out in this file, and the drawing pass
//! in `draw`. Joining the two eyes into a picture, and the red of the
//! display, belong to the machine and the presentation.
//!
//! # Used in
//!
//! - Nintendo Virtual Boy (VUE-001), all units.
//!
//! # Overview
//!
//! The chip serves two displays, one per eye, of 384 columns by 224 rows
//! at 2 bits per pixel. Each eye has two frame buffers. While one pair is
//! shown the chip draws the next picture into the other pair from 32
//! worlds (background layers or object groups), then the pairs swap. The
//! display is a column of 224 LEDs seen through a vibrating mirror: a
//! frame buffer is shown column by column, and the time each LED is lit
//! sets its brightness. The chip is clocked by the processor's 20 MHz and
//! every time in this file is in those clocks \[1].
//!
//! Everything below is from \[1] unless it names \[2] or says otherwise.
//!
//! # Register / port map
//!
//! Offsets are relative to `0x0000_0000`; the map repeats every `0x8_0000`.
//!
//! | Offset | Content |
//! |---|---|
//! | `0x0_0000–0x0_5FFF` | left frame buffer 0 |
//! | `0x0_6000–0x0_7FFF` | character table 0 |
//! | `0x0_8000–0x0_DFFF` | left frame buffer 1 |
//! | `0x0_E000–0x0_FFFF` | character table 1 |
//! | `0x1_0000–0x1_5FFF` | right frame buffer 0 |
//! | `0x1_6000–0x1_7FFF` | character table 2 |
//! | `0x1_8000–0x1_DFFF` | right frame buffer 1 |
//! | `0x1_E000–0x1_FFFF` | character table 3 |
//! | `0x2_0000–0x3_D7FF` | background maps and world parameters |
//! | `0x3_D800–0x3_DBFF` | world attributes, 32 × 16 halfwords |
//! | `0x3_DC00–0x3_DDFF` | left column table, 256 halfwords |
//! | `0x3_DE00–0x3_DFFF` | right column table, 256 halfwords |
//! | `0x3_E000–0x3_FFFF` | object attributes, 1,024 × 4 halfwords |
//! | `0x4_0000–0x5_DFFF` | unmapped |
//! | `0x5_E000–0x5_FFFF` | registers, below |
//! | `0x6_0000–0x7_7FFF` | unmapped |
//! | `0x7_8000–0x7_FFFF` | character tables 0 to 3 again, contiguous |
//!
//! Registers are 16 bits:
//!
//! | Offset | Name | Access | Bits |
//! |---|---|---|---|
//! | `0x5_F800` | `INTPND` | R | 15 TIMEERR, 14 XPEND, 13 SBHIT, 4 FRAMESTART, 3 GAMESTART, 2 RFBEND, 1 LFBEND, 0 SCANERR |
//! | `0x5_F802` | `INTENB` | R/W | same bits |
//! | `0x5_F804` | `INTCLR` | W | write 1 to clear the same bit of `INTPND` |
//! | `0x5_F820` | `DPSTTS` | R | 10 LOCK, 9 SYNCE, 8 RE, 7 FCLK, 6 SCANRDY, 5 R1BSY, 4 L1BSY, 3 R0BSY, 2 L0BSY, 1 DISP |
//! | `0x5_F822` | `DPCTRL` | W | 10 LOCK, 9 SYNCE, 8 RE, 1 DISP, 0 DPRST |
//! | `0x5_F824` | `BRTA` | R/W | 7..0 |
//! | `0x5_F826` | `BRTB` | R/W | 7..0 |
//! | `0x5_F828` | `BRTC` | R/W | 7..0 |
//! | `0x5_F82A` | `REST` | R/W | 7..0 |
//! | `0x5_F82E` | `FRMCYC` | R/W | 3..0 |
//! | `0x5_F830` | `CTA` | R | 15..8 right position, 7..0 left position |
//! | `0x5_F840` | `XPSTTS` | R | 15 SBOUT, 12..8 SBCOUNT, 4 OVERTIME, 3 F1BSY, 2 F0BSY, 1 XPEN |
//! | `0x5_F842` | `XPCTRL` | W | 12..8 SBCMP, 1 XPEN, 0 XPRST |
//! | `0x5_F844` | `VER` | R | reads 2 |
//! | `0x5_F848–84E` | `SPT0`–`SPT3` | R/W | 9..0 |
//! | `0x5_F860–866` | `GPLT0`–`GPLT3` | R/W | 7..2 |
//! | `0x5_F868–86E` | `JPLT0`–`JPLT3` | R/W | 7..2 |
//! | `0x5_F870` | `BKCOL` | R/W | 1..0 |
//!
//! # Behaviour and quirks
//!
//! 1. **Display frame.** A frame lasts 20 ms, 400,000 clocks (U-4120).
//!    FCLK rises at 0 ms and falls at 10 ms. The left eye is shown from
//!    3 ms to 8 ms and the right eye from 13 ms to 18 ms, if DISP and SYNCE
//!    are both set. They are looked at when the frame starts, and DPRST
//!    switches the display off at once \[2]. A shown frame raises FRAMESTART
//!    at 0 ms, and LFBEND and RFBEND at the end of each eye.
//! 2. **Game frame.** `FRMCYC` is loaded into a counter that goes down each
//!    display frame; a game frame starts when it has run out, `FRMCYC + 1`
//!    display frames later. GAMESTART is raised and, if drawing is enabled,
//!    the drawing pass starts into the pair that is not shown. If the
//!    previous pass is still running, OVERTIME is set and TIMEERR raised
//!    instead. The pairs swap at that instant here; \[1] calls the instant
//!    and the first pair after reset open (U-4129).
//! 3. **Drawing pass.** 28 blocks of 8 rows, from the top. When a block
//!    starts, SBCOUNT takes its number, SBOUT is set for a while (U-4128)
//!    and SBHIT is raised if the number is SBCMP. XPEND is raised at the end.
//!    An empty picture takes about 2.8 ms and more content takes longer; how
//!    much is not documented. Every block takes 4,480 clocks here, 6.3 ms for
//!    the picture, as in \[2] (U-4127). Its pixels are drawn when it starts.
//! 4. **Light.** All LEDs of a column share one pulse train: `BRTA` units
//!    of 5 ns, then `BRTB`, then `BRTC`, then `REST` units of darkness. A
//!    pixel of level 1 is lit in the first part, level 2 in the second and
//!    level 3 in all three \[2]. The train repeats as often as the column
//!    table says. When the column time runs out the column ends, whatever is
//!    left \[1].
//! 5. **Column table.** One entry serves four columns. The high byte is the
//!    number of repeats minus one, the low byte the column time minus one in
//!    units of 200 ns. The index starts at `CTA` for each eye and goes down
//!    after each group, unless LOCK is set. The mirror servo moves `CTA`
//!    around the middle 96 entries; here it stays at 175, the first of them
//!    (U-4133).
//! 6. **Resets.** `DPRST` clears the display interrupts in `INTPND` and
//!    `INTENB`. `XPRST` clears the drawing interrupts and XPEN and stops the
//!    pass.
//! 7. **Register access width.** A byte write to an even register address
//!    writes the low 16 bits of the source register; a byte write to an odd
//!    address writes its low byte shifted left by 8. Other widths are plain.
//! 8. **Write-only registers** and unmapped offsets are undefined when read;
//!    zero is the project choice.
//! 9. **Frame buffers** are column-major: 64 bytes per column, 256 rows of
//!    2 bits, row 0 in the low bits of the first byte. Rows 224 to 255 are
//!    never drawn nor shown.
//! 10. **Backdrop.** A pixel no character covers has the level of `BKCOL`.
//!     A new value is applied after the first block of the next pass.
//!
//! The columns of one eye are spread evenly over its 5 ms. The table gives
//! each column its own time on hardware; only the light uses it here.
//!
//! # Known unknowns
//!
//! - U-4120: exact frame period.
//! - U-4126: the response of the LED and the eye to the lit time.
//! - U-4127: how the drawing pass depends on its content.
//! - U-4128: SBOUT pulse length.
//! - U-4129: frame buffer shown first after reset and the swap instant.
//! - U-4130: world attribute edge cases.
//! - U-4133: how the servo moves `CTA`.
//!
//! # References
//!
//! 1. Guy Perfect, *Virtual Boy Sacred Tech Scroll*, section "VIP",
//!    <https://www.virtual-boy.com/documents/virtual-boy-sacred-tech-scroll/>.
//!    The whole section was read on 2026-12-24.
//! 2. Mednafen 1.32.1 (the release pinned in `docs/process/CLEAN-ROOM.md`),
//!    read for behaviour: `src/vb/vip.cpp:170-222` (light),
//!    `src/vb/vip.cpp:1315-1470` (frame sequence and drawing time).

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

use top_state::{MemBlock, MemClass, MemId, pod_struct};

use origin::{Trace, Traced, Tracer, Untraced};

mod draw;
pub mod origin;
#[cfg(test)]
mod tests;

/// Picture width of one eye, in columns.
pub const WIDTH: u16 = 384;
/// Picture height of one eye, in rows.
pub const HEIGHT: u16 = 224;
/// Bytes of one frame-buffer column: 256 rows of 2 bits.
pub const COLUMN_BYTES: u32 = 64;
/// The bytes of a column that the display shows.
pub const COLUMN_PIXEL_BYTES: usize = HEIGHT as usize / 4;
/// Bytes of one frame buffer.
pub const FRAME_BUFFER_BYTES: u32 = 0x6000;
/// Bytes of the memory the chip owns, offsets `0x0_0000..0x4_0000`.
pub const MEMORY_BYTES: u32 = 0x4_0000;
/// The map repeats with this period.
pub const WINDOW: u32 = 0x8_0000;

/// Offset of frame buffer `pair` (0 or 1) of the left eye.
pub const LEFT_FRAME_BUFFER: [u32; 2] = [0x0_0000, 0x0_8000];
/// Offset of frame buffer `pair` (0 or 1) of the right eye.
pub const RIGHT_FRAME_BUFFER: [u32; 2] = [0x1_0000, 0x1_8000];
/// Offsets of the four character tables, 512 characters each.
pub const CHARACTER_TABLE: [u32; 4] = [0x0_6000, 0x0_E000, 0x1_6000, 0x1_E000];
/// Bytes of one character table.
pub const CHARACTER_TABLE_BYTES: u32 = 0x2000;
/// Offset of the contiguous second view of the four character tables.
pub const CHARACTER_MIRROR: u32 = 0x7_8000;
/// Offset of the background maps and world parameters.
pub const BACKGROUND: u32 = 0x2_0000;
/// Bytes of one background map: 64 × 64 cells of one halfword.
pub const BACKGROUND_MAP_BYTES: u32 = 0x2000;
/// Offset of the world attributes.
pub const WORLD_ATTRIBUTES: u32 = 0x3_D800;
/// Worlds.
pub const WORLDS: usize = 32;
/// Halfwords of one world attribute.
pub const WORLD_HALFWORDS: usize = 16;
/// Offset of the left column table; the right one follows it.
pub const COLUMN_TABLE: u32 = 0x3_DC00;
/// Halfwords of one column table.
pub const COLUMN_TABLE_ENTRIES: u32 = 256;
/// Offset of the object attributes.
pub const OBJECT_ATTRIBUTES: u32 = 0x3_E000;
/// Objects.
pub const OBJECTS: usize = 1024;
/// Offset of the first register.
pub const REGISTERS: u32 = 0x5_F800;

/// Clocks of one display frame (behaviour 1, U-4120).
pub const FRAME_CLOCKS: u32 = 400_000;
/// Clock at which the left eye's window opens.
pub const LEFT_START: u32 = 60_000;
/// Clock at which the left eye's window closes.
pub const LEFT_END: u32 = 160_000;
/// Clock at which FCLK falls.
pub const FCLK_FALL: u32 = 200_000;
/// Clock at which the right eye's window opens.
pub const RIGHT_START: u32 = 260_000;
/// Clock at which the right eye's window closes.
pub const RIGHT_END: u32 = 360_000;
/// Clocks of one column-length unit, 200 ns.
pub const COLUMN_UNIT_CLOCKS: u32 = 4;
/// Nanoseconds of one unit of `BRTA`, `BRTB`, `BRTC` and `REST`.
pub const BRIGHTNESS_UNIT_NS: u32 = 5;
/// Brightness units in one column-length unit.
pub const BRIGHTNESS_UNITS_PER_COLUMN_UNIT: u32 = 40;
/// Columns one column table entry serves.
pub const COLUMNS_PER_ENTRY: u16 = 4;
/// `CTA` of both eyes with a mirror that never moves (behaviour 5).
pub const CTA_STEADY: u16 = 0xafaf;
/// Blocks of 8 rows in a drawing pass.
pub const DRAW_BLOCKS: u8 = 28;
/// Rows of a block.
pub const BLOCK_ROWS: usize = 8;
/// Clocks of one block of the drawing pass (behaviour 3, U-4127).
pub const BLOCK_CLOCKS: u32 = 4_480;
/// Clocks SBOUT stays set, 56 µs (U-4128).
pub const SBOUT_CLOCKS: u32 = 1_120;
/// The value `VER` returns.
pub const VERSION: u16 = 2;

/// Interrupt bits of `INTPND`, `INTENB` and `INTCLR`.
pub mod interrupt {
    pub const SCANERR: u16 = 1 << 0;
    pub const LFBEND: u16 = 1 << 1;
    pub const RFBEND: u16 = 1 << 2;
    pub const GAMESTART: u16 = 1 << 3;
    pub const FRAMESTART: u16 = 1 << 4;
    pub const SBHIT: u16 = 1 << 13;
    pub const XPEND: u16 = 1 << 14;
    pub const TIMEERR: u16 = 1 << 15;
    /// Every implemented bit.
    pub const ALL: u16 = 0xe01f;
    /// The bits `DPRST` clears (behaviour 6).
    pub const DISPLAY: u16 = SCANERR | LFBEND | RFBEND | GAMESTART | FRAMESTART | TIMEERR;
    /// The bits `XPRST` clears (behaviour 6).
    pub const DRAWING: u16 = SBHIT | XPEND | TIMEERR;
}

/// Bits of `DPSTTS` and `DPCTRL`.
pub mod display {
    pub const DPRST: u16 = 1 << 0;
    pub const DISP: u16 = 1 << 1;
    pub const L0BSY: u16 = 1 << 2;
    pub const R0BSY: u16 = 1 << 3;
    pub const L1BSY: u16 = 1 << 4;
    pub const R1BSY: u16 = 1 << 5;
    pub const SCANRDY: u16 = 1 << 6;
    pub const FCLK: u16 = 1 << 7;
    pub const RE: u16 = 1 << 8;
    pub const SYNCE: u16 = 1 << 9;
    pub const LOCK: u16 = 1 << 10;
    /// The bits a `DPCTRL` write stores.
    pub const STORED: u16 = DISP | RE | SYNCE | LOCK;
}

/// Bits of `XPSTTS` and `XPCTRL`.
pub mod drawing {
    pub const XPRST: u16 = 1 << 0;
    pub const XPEN: u16 = 1 << 1;
    pub const F0BSY: u16 = 1 << 2;
    pub const F1BSY: u16 = 1 << 3;
    pub const OVERTIME: u16 = 1 << 4;
    /// Shift of SBCOUNT and SBCMP.
    pub const SB_SHIFT: u32 = 8;
    /// SBCOUNT and SBCMP, in place.
    pub const SB_MASK: u16 = 0x1f00;
    pub const SBOUT: u16 = 1 << 15;
    /// The bits an `XPCTRL` write stores.
    pub const STORED: u16 = XPEN | SB_MASK;
}

/// A register, by name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Register {
    Intpnd,
    Intenb,
    Intclr,
    Dpstts,
    Dpctrl,
    /// `BRTA`, `BRTB`, `BRTC` as 0, 1, 2.
    Brightness(u8),
    Rest,
    Frmcyc,
    Cta,
    Xpstts,
    Xpctrl,
    Ver,
    /// `SPT0`..`SPT3`.
    Spt(u8),
    /// `GPLT0`..`GPLT3`.
    Gplt(u8),
    /// `JPLT0`..`JPLT3`.
    Jplt(u8),
    Bkcol,
}

/// What an offset inside the video region selects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    /// A byte offset into the chip's memory, below [`MEMORY_BYTES`].
    Memory(u32),
    Register(Register),
    Unmapped,
}

const fn low_byte(value: u32) -> u8 {
    value.to_le_bytes()[0]
}

/// Decode the register at an even offset from [`REGISTERS`]. The register
/// block does not repeat; every other offset is unused.
#[must_use]
pub const fn decode_register(index: u32) -> Option<Register> {
    let pair = low_byte((index >> 1) & 3);
    Some(match index {
        0x00 => Register::Intpnd,
        0x02 => Register::Intenb,
        0x04 => Register::Intclr,
        0x20 => Register::Dpstts,
        0x22 => Register::Dpctrl,
        0x24 => Register::Brightness(0),
        0x26 => Register::Brightness(1),
        0x28 => Register::Brightness(2),
        0x2a => Register::Rest,
        0x2e => Register::Frmcyc,
        0x30 => Register::Cta,
        0x40 => Register::Xpstts,
        0x42 => Register::Xpctrl,
        0x44 => Register::Ver,
        0x48 | 0x4a | 0x4c | 0x4e => Register::Spt(pair),
        0x60 | 0x62 | 0x64 | 0x66 => Register::Gplt(pair),
        0x68 | 0x6a | 0x6c | 0x6e => Register::Jplt(pair),
        0x70 => Register::Bkcol,
        _ => return None,
    })
}

/// Decode an offset from the start of the video region. Bit 0 is ignored
/// for registers.
#[must_use]
pub const fn decode(offset: u32) -> Target {
    let offset = offset % WINDOW;
    if offset < MEMORY_BYTES {
        Target::Memory(offset)
    } else if offset >= CHARACTER_MIRROR {
        let within = offset - CHARACTER_MIRROR;
        let table = within / CHARACTER_TABLE_BYTES;
        // Table n of the mirror is the table at 0x6000 + 0x8000·n.
        Target::Memory(0x6000 + table * 0x8000 + within % CHARACTER_TABLE_BYTES)
    } else if offset >= REGISTERS && offset < 0x6_0000 {
        match decode_register((offset - REGISTERS) & !1) {
            Some(register) => Target::Register(register),
            None => Target::Unmapped,
        }
    } else {
        Target::Unmapped
    }
}

/// The low `bits` of a halfword as a two's complement number.
fn signed(value: u16, bits: u32) -> i32 {
    let unused = 16 - bits;
    i32::from(i16::from_le_bytes((value << unused).to_le_bytes()) >> unused)
}

/// A position moved by a parallax: left for the left eye, right for the
/// right eye.
const fn shifted(position: i32, parallax: i32, right: bool) -> i32 {
    if right {
        position + parallax
    } else {
        position - parallax
    }
}

/// The drawing mode of a world (`BGM`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum WorldMode {
    /// A background shown as stored.
    Normal = 0,
    /// A background with a horizontal offset per row and eye.
    HBias = 1,
    /// A background sampled through per-row affine parameters.
    Affine = 2,
    /// One of the four object groups.
    Object = 3,
}

/// One world attribute: 16 halfwords as stored. Halfwords 11 to 15 are work
/// memory of the chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct World(pub [u16; WORLD_HALFWORDS]);

impl World {
    /// Halfword index of the horizontal position on the display.
    pub const GX: usize = 1;
    /// Halfword index of the display parallax.
    pub const GP: usize = 2;
    /// Halfword index of the vertical position on the display.
    pub const GY: usize = 3;
    /// Halfword index of the horizontal position in the background.
    pub const MX: usize = 4;
    /// Halfword index of the background parallax.
    pub const MP: usize = 5;
    /// Halfword index of the vertical position in the background.
    pub const MY: usize = 6;
    /// Halfword index of the width minus one.
    pub const W: usize = 7;
    /// Halfword index of the height minus one.
    pub const H: usize = 8;
    /// Halfword index of the parameter table base.
    pub const PARAM_BASE: usize = 9;
    /// Halfword index of the overplane character.
    pub const OVERPLANE: usize = 10;

    /// `LON`: drawn to the left eye.
    #[must_use]
    pub const fn left(&self) -> bool {
        self.0[0] & 0x8000 != 0
    }

    /// `RON`: drawn to the right eye.
    #[must_use]
    pub const fn right(&self) -> bool {
        self.0[0] & 0x4000 != 0
    }

    /// `BGM`.
    #[must_use]
    pub const fn mode(&self) -> WorldMode {
        match (self.0[0] >> 12) & 3 {
            0 => WorldMode::Normal,
            1 => WorldMode::HBias,
            2 => WorldMode::Affine,
            _ => WorldMode::Object,
        }
    }

    /// `SCX` and `SCY`: the background is `2^n` maps wide and tall.
    #[must_use]
    pub const fn map_scale(&self) -> [u8; 2] {
        let [_, high] = self.0[0].to_le_bytes();
        [(high >> 2) & 3, high & 3]
    }

    /// `OVER`: outside the background, draw the overplane character.
    #[must_use]
    pub const fn overplane(&self) -> bool {
        self.0[0] & 0x80 != 0
    }

    /// `END`: this world and every lower one are not drawn.
    #[must_use]
    pub const fn end(&self) -> bool {
        self.0[0] & 0x40 != 0
    }

    /// The first background map of this world, 0..15.
    #[must_use]
    pub const fn map_base(&self) -> u8 {
        self.0[0].to_le_bytes()[0] & 15
    }

    /// The left edge on the display of one eye: `GX` minus or plus `GP`.
    #[must_use]
    pub fn display_x(&self, right: bool) -> i32 {
        shifted(
            signed(self.0[Self::GX], 10),
            signed(self.0[Self::GP], 10),
            right,
        )
    }

    /// The top edge on the display, `GY`.
    #[must_use]
    pub fn display_y(&self) -> i32 {
        signed(self.0[Self::GY], 16)
    }

    /// The left edge in the background of one eye: `MX` minus or plus `MP`.
    #[must_use]
    pub fn source_x(&self, right: bool) -> i32 {
        shifted(
            signed(self.0[Self::MX], 13),
            signed(self.0[Self::MP], 15),
            right,
        )
    }

    /// The top edge in the background, `MY`.
    #[must_use]
    pub fn source_y(&self) -> i32 {
        signed(self.0[Self::MY], 13)
    }

    /// Width in pixels. `W` is unsigned with 10 bits in an affine world and
    /// signed with 13 in the others.
    #[must_use]
    pub fn width(&self) -> i32 {
        let raw = self.0[Self::W];
        1 + if self.mode() == WorldMode::Affine {
            i32::from(raw & 0x3ff)
        } else {
            signed(raw, 13)
        }
    }

    /// Height in pixels. Normal and H-bias worlds are at least 8 high for
    /// `H` from 0 to 6.
    #[must_use]
    pub fn height(&self) -> i32 {
        let height = 1 + signed(self.0[Self::H], 16);
        if self.mode() != WorldMode::Affine && (1..8).contains(&height) {
            8
        } else {
            height
        }
    }
}

/// One background cell.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cell(pub u16);

impl Cell {
    /// Index of the `GPLT` register, 0..3.
    #[must_use]
    pub const fn palette(self) -> u8 {
        self.0.to_le_bytes()[1] >> 6
    }

    #[must_use]
    pub const fn flip_horizontal(self) -> bool {
        self.0 & 0x2000 != 0
    }

    #[must_use]
    pub const fn flip_vertical(self) -> bool {
        self.0 & 0x1000 != 0
    }

    /// Character number, 0..2047.
    #[must_use]
    pub const fn character(self) -> u16 {
        self.0 & 0x7ff
    }
}

/// One object attribute: four halfwords as stored.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Object(pub [u16; 4]);

impl Object {
    /// The left edge on the display of one eye: `JX` minus or plus `JP`.
    #[must_use]
    pub fn display_x(self, right: bool) -> i32 {
        shifted(signed(self.0[0], 10), signed(self.0[1], 10), right)
    }

    /// `JLON`: drawn to the left eye.
    #[must_use]
    pub const fn left(self) -> bool {
        self.0[1] & 0x8000 != 0
    }

    /// `JRON`: drawn to the right eye.
    #[must_use]
    pub const fn right(self) -> bool {
        self.0[1] & 0x4000 != 0
    }

    /// The top edge on the display. `JY` has 8 bits; values past the
    /// picture are positions above it.
    #[must_use]
    pub fn display_y(self) -> i32 {
        let y = i32::from(self.0[2] & 0xff);
        if y > i32::from(HEIGHT) { y - 256 } else { y }
    }

    /// The cell-format fourth halfword: palette (of `JPLT`), flips and
    /// character.
    #[must_use]
    pub const fn cell(self) -> Cell {
        Cell(self.0[3])
    }
}

/// One column table entry (behaviour 5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ColumnEntry(pub u16);

impl ColumnEntry {
    /// Times the brightness pulses repeat, minus one.
    #[must_use]
    pub const fn repeat(self) -> u8 {
        self.0.to_le_bytes()[1]
    }

    /// Time of the column in brightness units of 5 ns, up to 10,240.
    #[must_use]
    pub fn units(self) -> u16 {
        (u16::from(self.0.to_le_bytes()[0]) + 1) * 40
    }

    /// Clocks the column lasts.
    #[must_use]
    pub const fn clocks(self) -> u32 {
        (self.0.to_le_bytes()[0] as u32 + 1) * COLUMN_UNIT_CLOCKS
    }
}

/// The level, 0..3, a palette register gives to a character pixel, or
/// `None` for the transparent value 0.
#[must_use]
pub const fn palette_level(palette: u8, pixel: u8) -> Option<u8> {
    match pixel & 3 {
        0 => None,
        value => Some((palette >> (value * 2)) & 3),
    }
}

/// Time the LED is lit for one pixel in one frame, in units of 5 ns
/// (behaviour 4).
#[must_use]
pub fn light(level: u8, brightness: [u8; 3], rest: u8, entry: ColumnEntry) -> u16 {
    let [a, b, c] = brightness.map(u16::from);
    // Where the pixel's part of the train starts, and how long it is.
    let (start, length) = match level & 3 {
        0 => return 0,
        1 => (0, a),
        2 => (a, b),
        _ => (0, a + b + c),
    };
    if length == 0 {
        return 0;
    }
    let train = a + b + c + u16::from(rest);
    let repeats = u16::from(entry.repeat()) + 1;
    let whole = repeats.min(entry.units() / train);
    let lit = whole * length;
    if whole < repeats {
        let left = entry.units() - whole * train;
        lit + left.saturating_sub(start).min(length)
    } else {
        lit
    }
}

/// One column of one eye at the time it is shown.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Column {
    /// The right eye, or the left one.
    pub right: bool,
    /// Column of the picture, 0..384.
    pub x: u16,
    /// The pixels as the chip read them: four rows a byte, the top row in the
    /// low bits.
    pub pixels: [u8; COLUMN_PIXEL_BYTES],
    /// `BRTA`, `BRTB`, `BRTC` when the column was lit.
    pub brightness: [u8; 3],
    pub rest: u8,
    pub entry: ColumnEntry,
}

impl Column {
    /// Lit time of the four pixel values, in units of 5 ns.
    #[must_use]
    pub fn levels(&self) -> [u16; 4] {
        [0, 1, 2, 3].map(|level| light(level, self.brightness, self.rest, self.entry))
    }

    /// Lit time of each row, top first, in units of 5 ns.
    #[must_use]
    pub fn light(&self) -> [u16; HEIGHT as usize] {
        let levels = self.levels();
        let mut light = [0; HEIGHT as usize];
        for (rows, byte) in light.chunks_exact_mut(4).zip(self.pixels) {
            for (row, shift) in rows.iter_mut().zip([0, 2, 4, 6]) {
                *row = levels[usize::from((byte >> shift) & 3)];
            }
        }
        light
    }
}

/// Clock inside the eye's window at which column `x` is shown.
#[must_use]
pub fn column_clock(x: u16) -> u32 {
    u32::from(x) * (LEFT_END - LEFT_START) / u32::from(WIDTH)
}

/// An edge of the display frame sequence (behaviour 1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Edge {
    FrameStart = 0,
    LeftStart = 1,
    LeftEnd = 2,
    FclkFall = 3,
    RightStart = 4,
    RightEnd = 5,
}

/// The first edge strictly after `phase` and the clock it falls on;
/// [`FRAME_CLOCKS`] stands for the start of the next frame.
#[must_use]
pub const fn next_edge(phase: u32) -> (u32, Edge) {
    if phase < LEFT_START {
        (LEFT_START, Edge::LeftStart)
    } else if phase < LEFT_END {
        (LEFT_END, Edge::LeftEnd)
    } else if phase < FCLK_FALL {
        (FCLK_FALL, Edge::FclkFall)
    } else if phase < RIGHT_START {
        (RIGHT_START, Edge::RightStart)
    } else if phase < RIGHT_END {
        (RIGHT_END, Edge::RightEnd)
    } else {
        (FRAME_CLOCKS, Edge::FrameStart)
    }
}

/// Scalar state: registers and the frame sequence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VipState {
    pub intpnd: u16,
    pub intenb: u16,
    /// The stored bits of `DPCTRL`.
    pub dpctrl: u16,
    /// The stored bits of `XPCTRL`.
    pub xpctrl: u16,
    /// `BRTA`, `BRTB`, `BRTC`.
    pub brightness: [u8; 3],
    pub rest: u8,
    pub frmcyc: u8,
    pub cta: u16,
    pub spt: [u16; 4],
    pub gplt: [u8; 4],
    pub jplt: [u8; 4],
    pub bkcol: u8,
    /// Clocks into the display frame.
    pub phase: u32,
    /// Display frames left before the next game frame.
    pub frame: u8,
    /// The frame-buffer pair being shown, 0 or 1.
    pub shown: u8,
    /// A drawing pass is running.
    pub drawing_busy: bool,
    /// SBCOUNT.
    pub block: u8,
    /// Clocks into the block.
    pub block_clocks: u32,
    /// OVERTIME.
    pub overtime: bool,
    /// The backdrop level in use, 0..3 (behaviour 10).
    pub backdrop: u8,
    /// The next column to show, or 384 when the eye is done.
    pub column: u16,
    /// Index of the column table entry in use.
    pub entry: u8,
    /// This frame is shown.
    pub displaying: bool,
}

pod_struct!(VipState {
    1 => intpnd: u16,
    2 => intenb: u16,
    3 => dpctrl: u16,
    4 => xpctrl: u16,
    5 => brightness: [u8; 3],
    6 => rest: u8,
    7 => frmcyc: u8 => 0..16,
    8 => cta: u16,
    9 => spt: [u16; 4],
    10 => gplt: [u8; 4],
    11 => jplt: [u8; 4],
    12 => bkcol: u8 => 0..4,
    13 => phase: u32 => 0..FRAME_CLOCKS,
    14 => frame: u8 => 0..16,
    15 => shown: u8 => 0..2,
    16 => drawing_busy: bool,
    17 => block: u8 => 0..DRAW_BLOCKS,
    18 => block_clocks: u32 => 0..BLOCK_CLOCKS,
    19 => overtime: bool,
    20 => backdrop: u8 => 0..4,
    21 => column: u16 => 0..385,
    22 => entry: u8,
    23 => displaying: bool,
});

impl VipState {
    /// Cold power with every register clear, a steady mirror and pair 0
    /// shown (U-4123, U-4129, U-4133).
    pub const COLD: Self = Self {
        intpnd: 0,
        intenb: 0,
        dpctrl: 0,
        xpctrl: 0,
        brightness: [0; 3],
        rest: 0,
        frmcyc: 0,
        cta: CTA_STEADY,
        spt: [0; 4],
        gplt: [0; 4],
        jplt: [0; 4],
        bkcol: 0,
        phase: 0,
        frame: 0,
        shown: 0,
        drawing_busy: false,
        block: 0,
        block_clocks: 0,
        overtime: false,
        backdrop: 0,
        column: WIDTH,
        entry: 0,
        displaying: false,
    };
}

impl VipState {
    /// Whether the chip can be in this state. The ranges of the fields are
    /// checked when they are decoded; this checks that the next column to
    /// show is the one that belongs to the time.
    #[must_use]
    pub fn valid(&self) -> bool {
        if self.column >= WIDTH {
            return true;
        }
        let start = if self.phase < FCLK_FALL {
            LEFT_START
        } else {
            RIGHT_START
        };
        // The first column is shown on the edge that opens the window.
        self.column.checked_sub(1).is_some_and(|last| {
            (start + column_clock(last)..start + column_clock(self.column)).contains(&self.phase)
        })
    }
}

/// One VIP with its memory.
pub struct Vip {
    state: VipState,
    memory: MemBlock,
}

impl Vip {
    /// Cold power with zero-filled memory (U-4123), saved under `memory`.
    #[must_use]
    pub fn new(memory: MemId) -> Self {
        Self {
            state: VipState::COLD,
            memory: MemBlock::new(memory, MemClass::Volatile, MEMORY_BYTES as usize),
        }
    }

    /// The scalar state, for snapshots and the debugger.
    #[must_use]
    pub const fn state(&self) -> &VipState {
        &self.state
    }

    /// Replace the scalar state with a decoded one.
    pub fn restore(&mut self, state: VipState) {
        self.state = state;
    }

    /// The memory the chip owns, [`MEMORY_BYTES`] long.
    #[must_use]
    pub const fn memory(&self) -> &MemBlock {
        &self.memory
    }

    /// The same, writable, for snapshots and the debugger.
    #[must_use]
    pub const fn memory_mut(&mut self) -> &mut MemBlock {
        &mut self.memory
    }

    /// Write bytes that the decode has placed inside the memory.
    fn store_memory(&mut self, at: usize, bytes: &[u8]) {
        let stored = self.memory.write(at, bytes);
        debug_assert!(stored);
    }

    /// The level of the interrupt request line.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.state.intpnd & self.state.intenb != 0
    }

    /// The little-endian halfword at an even memory offset.
    #[must_use]
    pub fn memory_halfword(&self, offset: u32) -> u16 {
        let at = (offset % MEMORY_BYTES) as usize & !1;
        let bytes = self.memory.bytes();
        u16::from_le_bytes([bytes[at], bytes[at + 1]])
    }

    /// World attribute `index` (0..31).
    #[must_use]
    pub fn world(&self, index: u8) -> World {
        let base = WORLD_ATTRIBUTES + u32::from(index & 31) * 32;
        let mut words = [0; WORLD_HALFWORDS];
        let mut offset = base;
        for word in &mut words {
            *word = self.memory_halfword(offset);
            offset += 2;
        }
        World(words)
    }

    /// Object attribute `index` (0..1023).
    #[must_use]
    pub fn object(&self, index: u16) -> Object {
        let base = OBJECT_ATTRIBUTES + u32::from(index & 0x3ff) * 8;
        Object([
            self.memory_halfword(base),
            self.memory_halfword(base + 2),
            self.memory_halfword(base + 4),
            self.memory_halfword(base + 6),
        ])
    }

    /// Entry `index` of the column table of one eye.
    #[must_use]
    pub fn column_entry(&self, right: bool, index: u8) -> ColumnEntry {
        let table = COLUMN_TABLE + u32::from(right) * COLUMN_TABLE_ENTRIES * 2;
        ColumnEntry(self.memory_halfword(table + u32::from(index) * 2))
    }

    /// The 2-bit value of pixel (`x`, `y`) of a frame buffer starting at
    /// `buffer` (behaviour 9).
    #[must_use]
    pub fn frame_buffer_pixel(&self, buffer: u32, x: u16, y: u8) -> u8 {
        let at = buffer + u32::from(x % WIDTH) * COLUMN_BYTES + u32::from(y >> 2);
        (self.memory.bytes()[(at % MEMORY_BYTES) as usize] >> ((y & 3) * 2)) & 3
    }

    /// A bus read of one halfword, without side effects on this chip.
    #[must_use]
    pub fn read(&self, offset: u32) -> u16 {
        match decode(offset) {
            Target::Memory(at) => self.memory_halfword(at),
            Target::Register(register) => self.read_register(register),
            Target::Unmapped => 0,
        }
    }

    fn read_register(&self, register: Register) -> u16 {
        let st = &self.state;
        match register {
            Register::Intpnd => st.intpnd,
            Register::Intenb => st.intenb,
            // Behaviour 8.
            Register::Intclr | Register::Dpctrl | Register::Xpctrl => 0,
            Register::Dpstts => self.display_status(),
            Register::Brightness(n) => u16::from(st.brightness[usize::from(n)]),
            Register::Rest => u16::from(st.rest),
            Register::Frmcyc => u16::from(st.frmcyc),
            Register::Cta => st.cta,
            Register::Xpstts => self.drawing_status(),
            Register::Ver => VERSION,
            Register::Spt(n) => st.spt[usize::from(n)],
            Register::Gplt(n) => u16::from(st.gplt[usize::from(n)]),
            Register::Jplt(n) => u16::from(st.jplt[usize::from(n)]),
            Register::Bkcol => u16::from(st.bkcol),
        }
    }

    /// `DPSTTS`. SCANRDY reads set: the mirror warm-up is not modelled.
    #[must_use]
    pub fn display_status(&self) -> u16 {
        let st = &self.state;
        let mut value = st.dpctrl | display::SCANRDY;
        if st.phase < FCLK_FALL {
            value |= display::FCLK;
        }
        if st.displaying {
            let pair = st.shown != 0;
            if (LEFT_START..LEFT_END).contains(&st.phase) {
                value |= if pair { display::L1BSY } else { display::L0BSY };
            }
            if (RIGHT_START..RIGHT_END).contains(&st.phase) {
                value |= if pair { display::R1BSY } else { display::R0BSY };
            }
        }
        value
    }

    /// `XPSTTS`.
    #[must_use]
    pub fn drawing_status(&self) -> u16 {
        let st = &self.state;
        let mut value = (st.xpctrl & drawing::XPEN) | (u16::from(st.block) << drawing::SB_SHIFT);
        if st.drawing_busy {
            // The pass draws into the pair that is not shown.
            value |= if st.shown == 0 {
                drawing::F1BSY
            } else {
                drawing::F0BSY
            };
        }
        if st.overtime {
            value |= drawing::OVERTIME;
        }
        if st.drawing_busy && st.block_clocks < SBOUT_CLOCKS {
            value |= drawing::SBOUT;
        }
        value
    }

    /// A bus write of one halfword.
    pub fn write(&mut self, offset: u32, value: u16) {
        match decode(offset) {
            Target::Memory(at) => {
                let at = at as usize & !1;
                self.store_memory(at, &value.to_le_bytes());
            }
            Target::Register(register) => self.write_register(register, value),
            Target::Unmapped => {}
        }
    }

    /// A bus write of one byte. `source` is the low half of the processor
    /// register the byte comes from (behaviour 7).
    pub fn write_byte(&mut self, offset: u32, source: u16) {
        let [low, _] = source.to_le_bytes();
        match decode(offset) {
            Target::Memory(at) => self.store_memory(at as usize, &[low]),
            Target::Register(register) if offset & 1 == 0 => {
                self.write_register(register, source);
            }
            Target::Register(register) => {
                self.write_register(register, u16::from(low) << 8);
            }
            Target::Unmapped => {}
        }
    }

    fn write_register(&mut self, register: Register, value: u16) {
        let st = &mut self.state;
        let [low, _] = value.to_le_bytes();
        match register {
            // Read-only.
            Register::Intpnd
            | Register::Dpstts
            | Register::Cta
            | Register::Xpstts
            | Register::Ver => {}
            Register::Intenb => st.intenb = value & interrupt::ALL,
            Register::Intclr => st.intpnd &= !value,
            Register::Dpctrl => {
                st.dpctrl = value & display::STORED;
                if value & display::DPRST != 0 {
                    st.intpnd &= !interrupt::DISPLAY;
                    st.intenb &= !interrupt::DISPLAY;
                    st.displaying = false;
                    st.column = WIDTH;
                }
            }
            Register::Brightness(n) => st.brightness[usize::from(n)] = low,
            Register::Rest => st.rest = low,
            Register::Frmcyc => st.frmcyc = low & 15,
            Register::Xpctrl => {
                st.xpctrl = value & drawing::STORED;
                if value & drawing::XPRST != 0 {
                    st.xpctrl &= !drawing::XPEN;
                    st.intpnd &= !interrupt::DRAWING;
                    st.intenb &= !interrupt::DRAWING;
                    st.drawing_busy = false;
                    st.overtime = false;
                    st.block = 0;
                    st.block_clocks = 0;
                }
            }
            Register::Spt(n) => st.spt[usize::from(n)] = value & 0x3ff,
            Register::Gplt(n) => st.gplt[usize::from(n)] = low & 0xfc,
            Register::Jplt(n) => st.jplt[usize::from(n)] = low & 0xfc,
            Register::Bkcol => st.bkcol = low & 3,
        }
    }

    /// Clocks until something happens that a register shows or a column is
    /// due; at least 1.
    #[must_use]
    pub fn clocks_to_event(&self) -> u32 {
        let st = &self.state;
        let mut clocks = next_edge(st.phase).0 - st.phase;
        if st.drawing_busy {
            clocks = clocks.min(BLOCK_CLOCKS - st.block_clocks);
        }
        if st.column < WIDTH {
            clocks = clocks.min(self.column_due() - st.phase);
        }
        clocks
    }

    /// The phase at which the next column is shown.
    fn column_due(&self) -> u32 {
        let start = if self.state.phase < FCLK_FALL {
            LEFT_START
        } else {
            RIGHT_START
        };
        start + column_clock(self.state.column)
    }

    /// Run the chip for `clocks` clocks: the frame sequence, the drawing
    /// pass and the scan-out, which hands each column shown to `emit`. The
    /// result does not depend on how a run is split.
    pub fn run(&mut self, clocks: u32, emit: impl FnMut(&Column)) {
        self.run_with(clocks, &mut Untraced(emit));
    }

    /// As [`Self::run`], and tells `tracer` what drew each dot ([`origin`]).
    /// The chip ends in the same state.
    pub fn run_traced(&mut self, clocks: u32, tracer: &mut (impl Tracer + ?Sized)) {
        self.run_with(clocks, &mut Traced(tracer));
    }

    fn run_with(&mut self, mut clocks: u32, trace: &mut impl Trace) {
        while clocks != 0 {
            let (at, edge) = next_edge(self.state.phase);
            let slice = clocks.min(self.clocks_to_event());
            clocks -= slice;
            self.state.phase += slice;
            if self.state.drawing_busy {
                self.state.block_clocks += slice;
                if self.state.block_clocks == BLOCK_CLOCKS {
                    self.end_block(trace);
                }
            }
            if self.state.phase == at {
                self.state.phase = at % FRAME_CLOCKS;
                self.edge(edge, trace);
            }
            if self.state.column < WIDTH && self.state.phase == self.column_due() {
                trace.column(&self.scan_column());
            }
        }
    }

    /// Apply an edge of the frame sequence (behaviours 1 and 2).
    fn edge(&mut self, edge: Edge, trace: &mut impl Trace) {
        let st = &mut self.state;
        let [left, right] = st.cta.to_le_bytes();
        match edge {
            Edge::FrameStart => {
                const ON: u16 = display::DISP | display::SYNCE;
                st.displaying = st.dpctrl & ON == ON;
                if st.displaying {
                    st.intpnd |= interrupt::FRAMESTART;
                }
                if st.frame == 0 {
                    st.frame = st.frmcyc;
                    self.start_game_frame(trace);
                } else {
                    st.frame -= 1;
                }
            }
            Edge::LeftStart if st.displaying => {
                st.column = 0;
                st.entry = left;
            }
            Edge::RightStart if st.displaying => {
                st.column = 0;
                st.entry = right;
            }
            Edge::LeftEnd if st.displaying => st.intpnd |= interrupt::LFBEND,
            Edge::RightEnd if st.displaying => st.intpnd |= interrupt::RFBEND,
            Edge::LeftStart
            | Edge::LeftEnd
            | Edge::FclkFall
            | Edge::RightStart
            | Edge::RightEnd => {}
        }
    }

    fn start_game_frame(&mut self, trace: &mut impl Trace) {
        let st = &mut self.state;
        st.intpnd |= interrupt::GAMESTART;
        if st.xpctrl & drawing::XPEN == 0 {
            return;
        }
        if st.drawing_busy {
            st.overtime = true;
            st.intpnd |= interrupt::TIMEERR;
        } else {
            // U-4129: the swap is placed at GAMESTART.
            st.shown ^= 1;
            st.drawing_busy = true;
            st.overtime = false;
            st.block = 0;
            self.start_block(trace);
        }
    }

    /// A block of the drawing pass starts (behaviour 3).
    fn start_block(&mut self, trace: &mut impl Trace) {
        let st = &mut self.state;
        st.block_clocks = 0;
        let compare = (st.xpctrl & drawing::SB_MASK) >> drawing::SB_SHIFT;
        if compare == u16::from(st.block) {
            st.intpnd |= interrupt::SBHIT;
        }
        let block = st.block;
        self.draw_block(block, trace);
        if block == 0 {
            // Behaviour 10.
            self.state.backdrop = self.state.bkcol;
        }
    }

    fn end_block(&mut self, trace: &mut impl Trace) {
        let st = &mut self.state;
        if st.block + 1 < DRAW_BLOCKS {
            st.block += 1;
            self.start_block(trace);
        } else {
            st.drawing_busy = false;
            st.block = 0;
            st.block_clocks = 0;
            st.intpnd |= interrupt::XPEND;
        }
    }

    /// Show the next column (behaviours 4 and 5).
    fn scan_column(&mut self) -> Column {
        let st = &self.state;
        let right = st.phase >= FCLK_FALL;
        let x = st.column;
        let entry = self.column_entry(right, st.entry);
        let buffers = if right {
            RIGHT_FRAME_BUFFER
        } else {
            LEFT_FRAME_BUFFER
        };
        let start = (buffers[usize::from(st.shown)] + u32::from(x) * COLUMN_BYTES) as usize;
        let mut pixels = [0; COLUMN_PIXEL_BYTES];
        pixels.copy_from_slice(&self.memory.bytes()[start..start + COLUMN_PIXEL_BYTES]);
        let column = Column {
            right,
            x,
            pixels,
            brightness: st.brightness,
            rest: st.rest,
            entry,
        };
        let st = &mut self.state;
        st.column += 1;
        if st.column % COLUMNS_PER_ENTRY == 0 && st.dpctrl & display::LOCK == 0 {
            st.entry = st.entry.wrapping_sub(1);
        }
        column
    }
}
