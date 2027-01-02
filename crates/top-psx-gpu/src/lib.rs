// SPDX-License-Identifier: MPL-2.0
//! Sony PlayStation graphics chip (CXD8514Q and CXD8561 family).
//!
//! # Used in
//!
//! - GPU-0 (160 pins, dual-port VRAM) on PU-7 and early PU-8 boards.
//! - GPU-2 (208 pins, DRAM) from late PU-8 through PSone. Both expose
//!   1 MiB on retail boards. The arcade prototype is outside this model \[7].
//! - GPU-2 with 2 MiB on PlayStation-based arcade boards, such as the Sony
//!   ZN-1 of the COH-1002C set (note 29, \[9]).
//!
//! # Overview
//!
//! The chip draws polygons, lines and rectangles into 1 or 2 MiB of its own
//! video memory and sends a window of it to the television. The CPU sees
//! two 32-bit ports. Port 0 takes drawing commands through a queue of 16
//! words and returns data; port 1 takes display commands at once and
//! returns the status \[1].
//!
//! This crate holds the command intake, the environment and display
//! registers, the status word, the fill, the three copies and the
//! rasteriser. A drawing command comes out of [`Gpu::step`] as a
//! [`Packet`]. [`Gpu::primitive`] turns it into vertices and pixel rules,
//! and [`Gpu::draw`] draws those into video memory. [`Gpu::advance`] runs
//! both ends of this interface on the system clock. Video memory belongs
//! to the owner and is passed in.
//!
//! Evidence labels: `doc (psx-spx)` is the community hardware
//! specification \[1]. Everything below carries that label unless a line
//! says `open`, `choice` or `single-source (Mednafen)`, which is the
//! reference emulator \[2].
//!
//! # Register / port map
//!
//! | Address | Write | Read |
//! |---|---|---|
//! | `0x1f80_1810` | drawing command or parameter | copy data, or the latched register |
//! | `0x1f80_1814` | display command | status |
//!
//! Port 0 commands, by the top three bits of the first word:
//!
//! | Bits | Command | Words after the first |
//! |---|---|---|
//! | 0 | by bits 31..24: `01` flush the texture cache, `02` fill, `1f` interrupt request; the others do nothing | fill 2, others 0 |
//! | 1 | polygon: bit 28 shaded, 27 four vertices, 26 textured, 25 blended, 24 raw texture | per vertex one, plus one if textured, plus one colour after the first vertex if shaded |
//! | 2 | line: bit 28 shaded, 27 polyline, 25 blended | 2, or 3 shaded; a polyline goes on until its end word |
//! | 3 | rectangle: bits 28..27 size (free, 1, 8, 16), 26 textured, 25 blended, 24 raw texture | 1, plus one if textured, plus one if the size is free |
//! | 4 | copy inside video memory | 3 |
//! | 5 | copy from the CPU | 2, then the data |
//! | 6 | copy to the CPU | 2, then the data is read |
//! | 7 | by bits 31..24: `e1`..`e6` environment | 0 |
//!
//! Environment commands:
//!
//! | Command | Bits |
//! |---|---|
//! | `e1` draw mode | 3..0 texture page x / 64, 4 page y / 256, 6..5 blend mode, 8..7 texture depth, 9 dither, 10 draw to the displayed area; later chip: 11 page y / 512, 12 and 13 rectangle flips |
//! | `e2` texture window | 4..0 and 9..5 mask x and y, 14..10 and 19..15 offset x and y, in 8 texels |
//! | `e3`, `e4` drawing area, first and last corner | 9..0 x, 18..10 y (19..10 on the later chip) |
//! | `e5` drawing offset | 10..0 x, 21..11 y, both signed |
//! | `e6` mask bit | 0 set it on every pixel written, 1 keep pixels that have it |
//!
//! Port 1 commands, by bits 29..24 (bits 31..30 are ignored):
//!
//! | Command | Effect |
//! |---|---|
//! | `00` | reset: `01` to `08` and the environment to their reset values |
//! | `01` | empty the command queue |
//! | `02` | clear the interrupt request |
//! | `03` | bit 0: display off |
//! | `04` | bits 1..0: DMA request selection |
//! | `05` | display start: 9..0 x, 18..10 y (19..10 with 2 MiB, note 29) |
//! | `06` | horizontal range: 11..0 first, 23..12 last, in video clocks |
//! | `07` | vertical range: 9..0 first, 19..10 last, in lines |
//! | `08` | display mode, see [`Gpu::read_status`] |
//! | `09` | later chip, bit 0: enable the second video memory chip select |
//! | `10`..`1f` | latch an environment register for port 0 reads |
//!
//! Status:
//!
//! | Bits | Meaning |
//! |---|---|
//! | 10..0 | draw mode bits 10..0 |
//! | 12..11 | mask settings |
//! | 13 | interlace field on GPU-2: 1 for the long (263/313-line) frame, 0 for the short (262/312-line) frame, switching on the last scanline before scanline 0 and held while interlace is off (reset to 1 by `GP1(00h)`); always 0 on GPU-0 |
//! | 14 | display mode bit 7 (later chip) |
//! | 15 | draw mode bit 11 (later chip) |
//! | 16 | display mode bit 6: 368 dots |
//! | 22..17 | display mode bits 5..0 |
//! | 23 | display off |
//! | 24 | interrupt request |
//! | 25 | DMA request: 0, queue not full, bit 28 or bit 27, by selection |
//! | 26 | ready for a command word |
//! | 27 | copy data waits to be read |
//! | 28 | ready for a DMA block |
//! | 30..29 | DMA request selection |
//! | 31 | LSB of the VRAM row being displayed: `Y & 1` outside the display range, `(Y + row) & 1` in 240-line mode, `(Y + short_frame) & 1` in 480i |
//!
//! # Behaviour and quirks
//!
//! 1. **Queue bypass.** The commands that do nothing (`00`, `04`..`1e`,
//!    `e0`, `e7`..`ef`) and `e3`..`e5` take no place in the queue. They act
//!    when written, before older commands that still wait. `03` takes a
//!    place on the later chip.
//! 2. **Queue full.** A full queue refuses a word. The early chip loses
//!    such writes \[1]. The board decides when to retry on the later chip.
//! 3. **Polyline end.** A word that matches `0x5000_5000` under the mask
//!    `0xf000_f000` ends the list. It is tested on the first word of each
//!    vertex, from the third vertex on (`choice`: \[1] says at least two
//!    vertices must be sent).
//! 4. **Texture page of polygons.** The second texture word of a textured
//!    polygon replaces draw mode bits 8..0, and bit 11 on the later chip.
//! 5. **Fill.** Position and width go in steps of 16 pixels: x keeps bits
//!    9..4 and the width is rounded up after the cut to 10 bits. A width or
//!    height of zero fills nothing. The colour loses the lower three bits
//!    of each part, the mask bit is written as zero and the mask settings
//!    are ignored. On GPU-0 only, if the original x ends in hexadecimal F,
//!    odd columns land normally and even columns land 16 pixels to the
//!    right. This reproduces the two published 32 by 4 fills \[7]. Applying
//!    the same displacement at other widths and across the right edge is
//!    inferred (U-4527).
//! 6. **Copies.** Positions are cut to the memory, 1024 x 512 on a console.
//!    Size zero means its whole width or height. The mask settings act on both kinds of write. A copy from the
//!    CPU with an odd pixel count ends in a half word that is ignored; one
//!    to the CPU ends in a half word that reads zero (`choice`).
//! 7. **Wrap.** Fill and copies wrap at the right and lower edge without a
//!    carry between x and y.
//! 8. **Copy order.** A copy inside video memory runs from left to right
//!    and from top to bottom, one pixel at a time, which decides the result
//!    when the areas overlap (`choice`, U-4523).
//! 9. **Ready bits.** Bit 28 is cleared while a command runs, and from the
//!    first word of a polygon or line until its last. Bit 26 is cleared
//!    while a command waits for parameters or data and while one runs. That
//!    both are clear during a copy to the CPU is a `choice` (U-4521).
//! 10. **Register read.** Index 2 to 5 latches `e2` to `e5`, without the
//!     command byte. The later chip gives its version, 2, for index 7 and
//!     zero for index 8. The early chip leaves the latch alone for index 7,
//!     even if it already holds a nonzero value. Other unimplemented indices
//!     also keep the old value. GPU-0 uses three index bits, GPU-2 four \[7].
//! 11. A display reset does not change the 2 MiB setting.
//!
//! ## Drawing
//!
//! 12. **Size limit.** Vertex positions are signed 11-bit numbers plus the
//!     drawing offset. A triangle or line with two corners 1024 or more
//!     columns apart, or 512 or more lines apart, is not drawn. Each
//!     triangle of a quad is tested by itself.
//! 13. **Quads** are two triangles: corners 1, 2, 3, then 2, 3, 4.
//! 14. **Rectangles.** The position with the offset added is cut to signed
//!     11 bits. Sizes are 1, 8, 16, or up to 1023 x 511. Texture
//!     coordinates step by one per pixel and wrap at 256. The flip bits make
//!     them step backwards; u then starts with its lowest bit set
//!     (`single-source (Mednafen)`). An odd first u without a flip may
//!     behave differently on the chip (U-4525).
//! 15. **Triangle coverage.** A triangle covers the lines from its top
//!     corner up to but not including its bottom corner. On each line it
//!     covers the columns x with `left <= x < right`, where both edges are
//!     exact, so shared edges are drawn once. The exactness is
//!     `single-source (Mednafen)`: its fixed-point walk gives the same
//!     columns for every size the chip draws. The line, and the first column
//!     of a span, wrap as signed 11-bit numbers; the rest of the span
//!     follows from the first column.
//! 16. **Interpolation** (`single-source (Mednafen)`). Colour and texture
//!     coordinates have 12 fraction bits. The change per column and per line
//!     is the slope of the plane through the three corners, cut towards
//!     zero. The value starts at the leftmost corner with one half added.
//!     When corners share the leftmost column, the second is taken before
//!     the first, and the third before the second, but the first before the
//!     third. Only the eight integer bits count, so values wrap. A triangle
//!     without area draws nothing.
//! 17. **Lines** include both ends; two equal ends give one dot. The walk
//!     (`single-source (Mednafen)`) goes from the left end to the right end,
//!     or in command order if both are in one column, in as many steps as
//!     the longer side has. Positions are rounded to the nearest pixel. A
//!     tie goes to the left in x, and in the direction of the walk in y.
//!     Colours have 12 fraction bits, start with one half added, and their
//!     step is cut towards zero.
//! 18. **Texture.** Coordinates pass the texture window, then address the
//!     page. Four- and eight-bit texels are an index into the palette. The
//!     value zero is not drawn at all. Reads wrap at the edges of video
//!     memory. GPU-0 takes nine palette row bits. GPU-2 takes ten and
//!     normally wraps at 512. With GP1(09).0 set, page bit 11 selects an
//!     unwired bank on retail boards and the texture disappears \[7].
//!     Treating a high palette row the same way and charging no reads for
//!     absent textures are choices (U-4528). See note 28 for the cache.
//! 19. **Modulation.** The later chip computes `colour * texel / 16`, the
//!     early one `(colour / 8) * texel / 2`, both on an 8-bit scale, with
//!     colour `0x80` as one. GPU-0 drops the three low colour bits after
//!     interpolation and before multiplication. Dither still applies \[7].
//!     The texel keeps its bit 15.
//! 20. **Semi-transparency** works on 5-bit parts: `B/2 + F/2`, `B + F`,
//!     `B - F` or `B + F/4`, limited to 0..31. The first is half of the sum
//!     and the last drops the remainder of the quarter
//!     (`single-source (Mednafen)`). A textured pixel mixes only if bit 15
//!     of its texel is set. Both revisions use these rules after modulation
//!     and dithering. No separate GPU-0 blend equation is documented \[7].
//! 21. **Dither.** An offset by line and column modulo 4 is added to the
//!     8-bit parts, which are limited to 0..255 and cut to five bits. It
//!     applies to shaded or modulated polygons and to all lines, never to
//!     rectangles. A pixel without a texture is written with bit 15 clear
//!     before the mask setting acts.
//! 22. **Draw to display.** In interlaced 480-line mode, unless draw mode
//!     bit 10 is set, drawing and fills skip rows whose Y parity equals
//!     status bit 31 at the moment they are drawn (`doc (psx-spx)` \[8]).
//!     Because bit 31 holds `Y & 1` throughout vertical blanking regardless
//!     of `Y2`, draws between VBlank and `Y1` skip the same parity in both
//!     fields (even rows with even `Y`, odd rows with odd `Y`). During
//!     active display, bit 31 matches the displayed row parity (`(Y + 0) & 1`
//!     on the long frame, `(Y + 1) & 1` on the short frame). A copy still
//!     moves every pixel.
//! 23. **Shown lines.** Rows are counted from the end of the vertical blank
//!     and added to the start line, modulo the lines of the memory. With 480 lines and interlace
//!     on, a field shows every second line, and the field bit selects which
//!     (`single-source (Mednafen)` \[3]).
//! 24. **Shown dots.** The range divided by the dot length, rounded to a
//!     multiple of four (`doc (psx-spx)`).
//! 25. **Colours.** A 15-bit part is shifted up by three and its low bits
//!     are zero (`single-source (Mednafen)`, U-4526). A 24-bit dot is three
//!     bytes, red first, and a line of memory wraps after 2,048. The lowest
//!     bit of the start column is ignored (`single-source (Mednafen)`).
//!
//! ## Drawing time
//!
//! 26. **Command duration.** The unit below is half a system clock
//!     (`single-source (Mednafen)` \[4]–\[6], D6, U-4521). Each command
//!     through the queue costs two units. Neither a continuation vertex
//!     nor a data word is a new command. Add the following costs.
//!
//!     | Operation | Setup | Work |
//!     |---|---|---|
//!     | Triangle | 82, or 46 for the second half of a quad. Add 180 for texture, 288 for shading or 450 for both, per triangle | One per covered pixel, two if shaded or textured. A flat untextured span that blends or checks mask adds one per pair, rounding up. A row walked towards the clip area costs two. |
//!     | Line | 16 per segment | Two per step on the longer axis, before clipping |
//!     | Rectangle | 16 | One per covered pixel plus one per aligned pair touched if blending or testing mask |
//!     | Fill | 46 | Nine per row plus one per eight pixels of the rounded width |
//!     | Video memory copy | 0 | Two per pixel |
//!
//!     Charge the actual raster spans, before transparency and mask rejection.
//!     Size rejection still costs setup. A packet acts on video memory at
//!     issue. Both triangles of a quad issue together (`choice`). Half clocks
//!     carry into queued work. Idle clocks give no credit against a future
//!     command (`choice`, unlike the bounded credit of \[4]).
//! 27. **Waiting.** Follow the ready-bit rules of \[1] over the reference's
//!     FIFO thresholds \[4]. A busy chip keeps bits 26 and 28 low and thus
//!     withdraws the mode 2 request. Mode 1 still reports space. Commands
//!     queued behind a draw wait, including interrupt requests. GP1 reset
//!     and queue clear cancel outstanding time \[4].
//! 28. **Texture reads.** 256 direct-mapped entries of four video words.
//!     In each indexed mode four entries span a cache row, in direct mode
//!     eight (\[1], "GPU Texture Caching", including 8-bit where \[6] uses
//!     eight). A miss costs four units. A change of palette address or
//!     indexed depth fetches 16 or 256 colours at one unit each. GP0(01)
//!     flushes both caches. A page change, switch between four-bit and
//!     wider texels, or copy flushes only texture lines. Drawing and fills
//!     leave cached data intact (`single-source (Mednafen)` \[6], U-4524).
//!
//! ## Size of the video memory
//!
//! 29. **Lines.** `ROWS`, a parameter of [`Gpu`], [`VideoMemory`], [`State`]
//!     and [`Transfer`], is 512 for the 1 MiB of a console ([`HEIGHT`]) and
//!     1024 for the 2 MiB of an arcade board ([`TALL_HEIGHT`]). It is part of
//!     the layout of the saved state, so a state of one size does not load
//!     in the other. What follows it: the edge at which rows wrap, positions
//!     and heights of fills and copies, and the display start, which then
//!     has ten bits for the line (\[9], `single-source`; \[1] leaves the last
//!     one open). The drawing area has ten bits for the line on GPU-2 in any
//!     case. What does not: the size limits of notes 12 and 14 stay at 511
//!     lines, since they are widths inside the chip, and texture pages and
//!     palettes reach the lower half only with GP1(09).0 set, as in note 18
//!     (`choice`, U-6008).
//!
//! # Known unknowns
//!
//! - U-4520: line length.
//! - U-4521: drawing time and the exact moment the ready bits change.
//! - U-4522: differences between the two generations.
//! - U-4523: pixel order of a copy inside video memory.
//! - U-4524: contents of the texture cache after video memory changed.
//! - U-4525: textured rectangles with an odd first u.
//! - U-4526: how a 15-bit colour reaches the 24-bit output.
//! - U-4527: GPU-0 fill displacement at other widths and the right edge.
//! - U-4528: GPU-2 palette and cache behaviour with the second bank selected.
//! - U-6008: what GP1(09).0 gates with 2 MiB, and the size limits there.
//!
//! # References
//!
//! 1. psx-spx, "Graphics Processing Unit (GPU)",
//!    <https://psx-spx.consoledev.net/graphicsprocessingunitgpu/>.
//!    Community hardware specification. Confidence: high for registers and
//!    command formats, medium for the ready bits.
//! 2. Mednafen `psx`, software renderer:
//!    `ref: beetle-psx-libretro@afb665d0b73fe47baac70106baf85802ac0f57a2:mednafen/psx/`
//!    `gpu_polygon.c`, `gpu_line.c`, `gpu_sprite.c`, `gpu_common.h` and
//!    `gpu_uv_phase.h`. Read for behaviour. Confidence: medium, one source.
//! 3. The same, `gpu.c:2251-2284,2539-2660` and `gpu_update.h:300-420`.
//! 4. Same revision, `gpu.c:466-484,1510-1524,1782-1849,2225-2232,2455-2470`,
//!    `gpu_update.h:33-51`, `gpu_common.h:915-922` and `gpu_raster.h:841-974`.
//! 5. Same revision, `gpu_polygon.c:1208-1226,1578-1655,1921-1931`,
//!    `gpu_line.c:144-151,253-265`, `gpu_sprite.c:272-289,601-627` and
//!    `gpu_raster.h:412-440,475-499`. Setup figures are estimates.
//! 6. Same revision, `gpu_common.h:506-529,603-639` and
//!    `gpu_raster.h:162-183,222-265,497,576,630`. Confidence: medium.
//! 7. psx-spx, [GPU Versions](https://psx-spx.consoledev.net/graphicsprocessingunitgpu/#gpu-versions),
//!    including the shaded texture and fill examples. Also "Clut Attribute",
//!    GP0(E1h), GP1(09h), GP1(10h) and "Semi-transparency" in \[1].
//!    High confidence for register widths and the illustrated fills, medium
//!    for modulation and retail chip selection.
//! 8. psx-spx, hardware-measured GPU pages (`dev/ps1/gpu/`):
//!    <https://psx-spx.consoledev.net/dev/ps1/gpu/misc/> ("Draw to display
//!    enable"), <https://psx-spx.consoledev.net/dev/ps1/gpu/status-register/>
//!    ("Bits 13 and 31 in 480-line interlaced mode", "Switching interlace on
//!    and off"), and <https://psx-spx.consoledev.net/dev/ps1/gpu/versions/>.
//!    Measured on v0 (`SCPH-1000`, `SCPH-3000`, `DTL-H2700`) and v2
//!    (`SCPH-1001`, `SCPH-5501`, `SCPH-7001`, `SCPH-9002`) consoles.
//!    Confidence: high.
//! 9. MAME, `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/`
//!    `devices/video/psx.cpp` and `psx.h`, and `mame/sony/zn.cpp` for the
//!    memory of each board. Read for behaviour. Confidence: medium, one
//!    source.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "register fields are explicit fixed-width bit patterns"
)]
#![allow(clippy::doc_markdown, reason = "product and signal names in prose")]

mod cache;
mod display;
mod framing;
mod gpu;
mod pixel;
mod raster;
mod setup;
mod vram;

pub use framing::Framing;
pub use gpu::{Display, Environment, Generation, Gpu, Packet, State, Step};
pub use setup::{Blend, Depth, Paint, Primitive, Shape, Texture, Vertex};
pub use vram::{HEIGHT, PIXELS, TALL_HEIGHT, Transfer, VideoMemory, WIDTH, colour15};

/// Bus address of port 0.
pub const PORT0_ADDRESS: u32 = 0x1f80_1810;
/// Bus address of port 1.
pub const PORT1_ADDRESS: u32 = 0x1f80_1814;
/// Words the command queue holds.
pub const QUEUE_WORDS: usize = 16;
/// Words of the longest drawing command: a shaded, textured polygon with
/// four vertices.
pub const PACKET_WORDS: usize = 12;
