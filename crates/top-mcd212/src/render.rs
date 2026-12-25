// SPDX-License-Identifier: MPL-2.0
//! Line renderer: from coded bytes in DRAM to one line of output colours.
//!
//! # Overview
//!
//! Each active line is decoded per plane, held (mosaic), tested for
//! transparency, weighted, mixed, and covered by the cursor. Everything is
//! computed on the double-resolution grid, 768 positions for 384 normal
//! pixels: a normal pixel covers two positions. Official \[1] §5.5, §6–8.
//!
//! | `CF` | `ST` | Positions coded | Positions shown | Masked on each side |
//! |---|---|---|---|---|
//! | 0 | 0 | 720 | 720 | 0 |
//! | 0 | 1 | 768 | 720 | 0 |
//! | 1 | 0 | 768 | 768 | 0 |
//! | 1 | 1 | 720 | 720 | 24 |
//!
//! Which 720 of the 768 positions the second row shows is [U-4673]; this crate
//! shows the first ones.
//!
//! # Behaviour and quirks
//!
//! 1. **Address counter.** Each channel has a display address counter. It is
//!    loaded from the video start register at the first active line and by
//!    the reload instructions, and it runs on from the last byte of a line to
//!    the first byte of the next, for every file type. Official \[1] §5.5.
//! 2. **Run past the end.** A run longer than the line is cut at its end.
//!    A run length of 1 is forbidden; it is decoded as one pixel, as \[3]
//!    does ([U-4624]).
//! 3. **Pixel repeat.** The mosaic file type repeats coded bytes, so a pair
//!    of 4-bit pixels repeats as a pair. It is defined for CLUT and RGB555
//!    only, \[2] V.5.11.1.2; DYUV ignores it here ([U-4624]).
//! 4. **RGB555.** Both channels supply one byte per pixel, and both address
//!    counters run. Plane A, which must be off, is treated as off.
//! 5. **Pixel hold.** The factor counts pixels of the plane's own
//!    resolution: 4-bit pixels are held for `N` positions, others for `2 * N`.
//!    Official \[1] §8.2. The factor 0 is reserved and holds nothing here
//!    ([U-4624]).
//! 6. **Hold and transparency.** The hold acts on colours. The colour key and
//!    the transparency bit are those of the pixel before the hold, as in
//!    \[3]; not documented ([U-4625]).
//! 7. **Mattes.** The lowest register not yet used waits for its position;
//!    a position already passed never matches, and the registers after it
//!    wait with it. With `NR` = 1, registers 0–3 and 4–7 are two such
//!    sequences at once. Official \[1] §8.3, \[2] V.5.10.1.
//! 8. **State of a line.** The matte flags start false. The plane weights
//!    start from the weight registers, so a change by a matte ends with the
//!    line. The second half is inferred from \[2] V.5.9, which gives
//!    persistence to the register loads only.
//! 9. **Mixing off.** The front plane, where it is not transparent, hides
//!    the back plane; its weight still applies. Official \[1] §8.5.
//! 10. **Backdrop.** It shows where both planes are transparent, and no
//!     weight applies to it. With `EV` = 1 the chip also signals those
//!     positions to an external switch; [`EXTERNAL_VIDEO`] marks them.
//! 11. **Blanking.** Masked positions have the blanking level: 16 at 50 Hz
//!     and 0 at 60 Hz. Official \[1] §8.5.
//! 12. **Cursor.** 16 x 16, one colour, in front of everything. `CUW` = 0
//!     shows normal pixels, 1 double-resolution pixels. The origin is the top
//!     left corner of the shown area, also with `ST` = 1. Official \[2]
//!     V.5.12 with V.4.8; \[3] does the same.
//! 13. **Blink.** The cursor is on for `12 * CON` fields and off for
//!     `12 * COF`; `COF` = 0 keeps it on. With `BLKC` = 1 the off period shows
//!     the complementary colour, which inverts red, green and blue and keeps
//!     the intensity. Official \[1] tables 5-28 and 7-5. The phase is kept
//!     when the register is written ([U-4625]).
//!
//! # Known unknowns
//!
//! - [U-4624]: forbidden and reserved inputs.
//! - [U-4625]: hold against colour key, blink phase.
//! - [U-4673]: shown part of a 384-pixel line at 28 MHz.
//!
//! # References
//!
//! - \[1] Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D
//!   rev 0, 1995, §5.4.4, §5.5 (table 5-37), §6, §7, §8.
//! - \[2] *CD-i Full Functional Specification* (Green Book), V.4.8, V.5.7–V.5.13.
//! - \[3] MAME at commit `6d6de13e5f38`, `src/mame/philips/mcd212.cpp:51`
//!   (mattes), `:513` (planes), `:690` (mixing), `:785` (cursor).
//!
//! [U-4624]: ../../../docs/unknowns/U-4624-cdi-mcd212-undefined-inputs.md
//! [U-4625]: ../../../docs/unknowns/U-4625-cdi-mcd212-hold-key-and-blink.md
//! [U-4673]: ../../../docs/unknowns/U-4673-cdi-field-rate-compatibility.md

use crate::beam::Line;
use crate::coding::{self, BLACK_LEVEL, Coding, RunLength, Transparency};
use crate::program::{CursorControl, Matte, MatteOp, POINTER_MASK, Plane};
use crate::regs::{self, Channel, ChannelRegisters, FileType};
use crate::{Mcd212, Mcd212State};
use top_state::pod_struct;

/// Positions of the longest line.
pub const LINE_PIXELS: usize = 768;
/// Set in an output pixel that the external video replaces (quirk 10). The
/// colour is in bits 23–0: red, green, blue.
pub const EXTERNAL_VIDEO: u32 = 0x8000_0000;

/// Bits of the image coding and transparency registers used here.
const CODING_CS: u32 = 0x40_0000;
const CODING_NR: u32 = 0x08_0000;
const CODING_EV: u32 = 0x04_0000;
const TRANSPARENCY_MX: u32 = 0x80_0000;
/// First colour table entry of banks 2 and 3.
const UPPER_BANKS: u8 = 0x80;
const CURSOR_SIZE: u32 = 16;
/// Bits of a 4-bit colour that the complementary colour inverts (quirk 13).
const COMPLEMENT: u8 = 0b0111;

const fn pack([r, g, b]: [u8; 3]) -> u32 {
    u32::from_be_bytes([0, r, g, b])
}

/// Black as the planes and the mixer know it.
const BLACK: u32 = pack([BLACK_LEVEL; 3]);

/// Phase of the cursor blink (quirk 13).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Blink {
    /// Fields since the last change.
    fields: u8,
    /// The cursor is in its off period.
    off: bool,
}

pod_struct!(Blink {
    1 => fields: u8,
    2 => off: bool,
});

impl Blink {
    pub(crate) const START: Self = Self {
        fields: 0,
        off: false,
    };

    /// Counts one field against the periods of `control`.
    pub(crate) fn step(&mut self, control: CursorControl) {
        if control.off_period == 0 {
            *self = Self::START;
            return;
        }
        let period = if self.off {
            control.off_period
        } else {
            control.on_period
        };
        self.fields += 1;
        if self.fields >= period * CursorControl::BLINK_UNIT_FIELDS {
            self.fields = 0;
            self.off = !self.off;
        }
    }

    /// The longest period is seven units.
    pub(crate) const fn is_valid(self) -> bool {
        self.fields < 7 * CursorControl::BLINK_UNIT_FIELDS
    }
}

/// What a plane offers to the transparency tests.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Mark {
    None,
    ColorKey,
    TransparencyBit,
}

/// One decoded line of one plane.
struct PlaneLine {
    color: [u32; LINE_PIXELS],
    /// Value of the test named by `kind`, per position.
    mark: [bool; LINE_PIXELS],
    kind: Mark,
}

impl PlaneLine {
    const OFF: Self = Self {
        color: [BLACK; LINE_PIXELS],
        mark: [false; LINE_PIXELS],
        kind: Mark::None,
    };

    /// Quirk 5. Works upwards in place: the source of a position is the
    /// first of its group, which keeps its own colour.
    fn hold(&mut self, positions: usize) {
        for x in 0..LINE_PIXELS {
            self.color[x] = self.color[x - x % positions];
        }
    }
}

/// A stretch of the line with constant matte flags and weights.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Region {
    pub end: usize,
    pub flags: [bool; 2],
    pub weights: [u8; 2],
}

/// One sequence of matte registers (quirk 7).
struct MatteSequence<'a> {
    registers: &'a [u32],
    /// First position that can still match.
    from: usize,
}

impl MatteSequence<'_> {
    /// The register that waits, if it can still match inside the line.
    fn waiting(&self, width: usize) -> Option<(usize, Matte)> {
        let matte = Matte::from_parameter(*self.registers.first()?);
        let x = usize::from(matte.x);
        let live = matte.operation() != Some(MatteOp::End) && (self.from..width).contains(&x);
        live.then_some((x, matte))
    }
}

/// Calls `emit` for each region of a line, from left to right.
pub(crate) fn regions(state: &Mcd212State, width: usize, mut emit: impl FnMut(Region)) {
    let split = state.image_coding & CODING_NR != 0;
    let (first, second) = state.mattes.split_at(if split { 4 } else { 8 });
    let mut sequences = [first, second].map(|registers| MatteSequence { registers, from: 0 });
    let mut region = Region {
        end: 0,
        flags: [false; 2],
        weights: state.weight,
    };
    loop {
        let waiting = [sequences[0].waiting(width), sequences[1].waiting(width)];
        let Some(x) = waiting.iter().flatten().map(|&(x, _)| x).min() else {
            break;
        };
        if x > region.end {
            region.end = x;
            emit(region);
        }
        for (index, matte) in waiting.into_iter().enumerate() {
            let Some((_, matte)) = matte.filter(|&(at, _)| at == x) else {
                continue;
            };
            let flag = if split {
                index
            } else {
                usize::from(matte.flag)
            };
            match matte.operation() {
                Some(MatteOp::Weight(plane)) => region.weights[plane.index()] = matte.weight,
                Some(MatteOp::Flag { set }) => region.flags[flag] = set,
                Some(MatteOp::FlagAndWeight { set, plane }) => {
                    region.flags[flag] = set;
                    region.weights[plane.index()] = matte.weight;
                }
                // An unused code takes its turn without effect (U-4624).
                Some(MatteOp::End) | None => {}
            }
            let sequence = &mut sequences[index];
            sequence.registers = &sequence.registers[1..];
            sequence.from = x + 1;
        }
    }
    region.end = width;
    emit(region);
}

/// Reads the coded bytes of one channel through its address counter.
struct Reader<'a, F> {
    channel: Channel,
    address: u32,
    fetch: &'a mut F,
}

impl<F: FnMut(Channel, u32) -> u8> Reader<'_, F> {
    fn byte(&mut self) -> u8 {
        let byte = (self.fetch)(self.channel, self.address);
        self.address = (self.address + 1) & POINTER_MASK;
        byte
    }
}

/// Times a coded byte is shown by the mosaic file type.
fn repeat(registers: &ChannelRegisters) -> usize {
    match FileType::from_code(registers.file_type()) {
        FileType::Mosaic => usize::from(regs::mosaic_factor(registers.mosaic_code())),
        FileType::Bitmap | FileType::RunLength => 1,
    }
}

/// Paints one coded byte, two positions per repetition, and returns the
/// position after it.
fn paint(line: &mut PlaneLine, x: usize, count: usize, color: [u32; 2], mark: [bool; 2]) -> usize {
    let end = (x + 2 * count).min(LINE_PIXELS);
    for pair in line.color[x..end].chunks_exact_mut(2) {
        pair.copy_from_slice(&color);
    }
    for pair in line.mark[x..end].chunks_exact_mut(2) {
        pair.copy_from_slice(&mark);
    }
    end
}

impl Mcd212State {
    /// The colour table methods, for every file type.
    fn decode_clut<F: FnMut(Channel, u32) -> u8>(
        &self,
        plane: Plane,
        coding: Coding,
        width: usize,
        reader: &mut Reader<'_, F>,
    ) -> PlaneLine {
        let mut line = PlaneLine {
            kind: Mark::ColorKey,
            ..PlaneLine::OFF
        };
        let registers = self.channel(plane.channel());
        let runs = FileType::from_code(registers.file_type()) == FileType::RunLength;
        let repeat = repeat(registers);
        let base = match (plane, coding) {
            (Plane::B, _) => UPPER_BANKS,
            (Plane::A, Coding::Clut77) if self.image_coding & CODING_CS != 0 => UPPER_BANKS,
            (Plane::A, _) => 0,
        };
        let (key, dont_care) = self.color_key(plane);
        let mut x = 0;
        while x < width {
            let byte = reader.byte();
            let count = if runs && byte & 0x80 != 0 {
                match RunLength::from_byte(reader.byte()) {
                    RunLength::ToEndOfLine => width,
                    RunLength::Forbidden => 1,
                    RunLength::Count(count) => usize::from(count),
                }
            } else {
                repeat
            };
            let entries = match coding {
                Coding::Clut4 if runs => [(byte >> 4) & 7, byte & 7],
                Coding::Clut4 => [byte >> 4, byte & 0xf],
                Coding::Clut8 if !runs => [byte; 2],
                _ => [byte & 0x7f; 2],
            };
            let color = entries.map(|entry| self.clut(base | entry));
            let mark = color.map(|color| coding::color_key(color, key, dont_care));
            x = paint(&mut line, x, count, color, mark);
        }
        line
    }

    fn decode_dyuv<F: FnMut(Channel, u32) -> u8>(
        &self,
        plane: Plane,
        width: usize,
        reader: &mut Reader<'_, F>,
    ) -> PlaneLine {
        let mut line = PlaneLine::OFF;
        let [_, mut y, mut u, mut v] = self.dyuv_start(plane).to_be_bytes();
        let pairs = width / 4;
        let mut unit = [reader.byte(), reader.byte()];
        u = coding::dyuv_step(u, unit[0] >> 4);
        v = coding::dyuv_step(v, unit[1] >> 4);
        for pair in 0..pairs {
            let first = coding::dyuv_step(y, unit[0]);
            y = coding::dyuv_step(first, unit[1]);
            let (mut next_u, mut next_v) = (u, v);
            if pair + 1 < pairs {
                unit = [reader.byte(), reader.byte()];
                next_u = coding::dyuv_step(u, unit[0] >> 4);
                next_v = coding::dyuv_step(v, unit[1] >> 4);
            }
            let colors = [
                coding::dyuv_to_rgb(first, u, v),
                coding::dyuv_to_rgb(y, u.midpoint(next_u), v.midpoint(next_v)),
            ];
            for (offset, color) in colors.into_iter().enumerate() {
                let x = pair * 4 + offset * 2;
                paint(&mut line, x, 1, [pack(color); 2], [false; 2]);
            }
            (u, v) = (next_u, next_v);
        }
        line
    }

    /// Quirk 4: a byte of each channel makes one pixel of plane B.
    fn decode_rgb555<F: FnMut(Channel, u32) -> u8>(
        &self,
        width: usize,
        addresses: &mut [u32; 2],
        fetch: &mut F,
    ) -> PlaneLine {
        let mut line = PlaneLine {
            kind: Mark::TransparencyBit,
            ..PlaneLine::OFF
        };
        let repeat = repeat(self.channel(Channel::Two));
        let mut x = 0;
        while x < width {
            let bytes = [Channel::One, Channel::Two].map(|channel| {
                let address = &mut addresses[channel.index()];
                let mut reader = Reader {
                    channel,
                    address: *address,
                    fetch: &mut *fetch,
                };
                let byte = reader.byte();
                *address = reader.address;
                byte
            });
            let (bit, color) = coding::rgb555(u16::from_be_bytes(bytes));
            x = paint(&mut line, x, repeat, [pack(color); 2], [bit; 2]);
        }
        line
    }

    /// Applies the hold register of `plane` to its decoded line.
    fn apply_hold(&self, plane: Plane, coding: Coding, line: &mut PlaneLine) {
        let hold = self.hold(plane);
        let factor = (hold & 0xff) as usize;
        if hold & 0x80_0000 == 0 || factor < 2 {
            return;
        }
        let positions = if coding == Coding::Clut4 { 1 } else { 2 };
        line.hold(factor * positions);
    }

    /// Whether a pixel of `plane` is transparent under `flags`, for the two
    /// values of the plane's own mark.
    fn transparency_of(&self, plane: Plane, kind: Mark, flags: [bool; 2]) -> [bool; 2] {
        let code = match plane {
            Plane::A => (self.transparency & 0xf) as u8,
            Plane::B => ((self.transparency >> 8) & 0xf) as u8,
        };
        // The unused codes hide nothing (U-4624).
        let test = Transparency::from_code(code);
        [false, true].map(|mark| {
            let key = (kind == Mark::ColorKey).then_some(mark);
            let bit = (kind == Mark::TransparencyBit).then_some(mark);
            test.is_some_and(|test| test.is_transparent(key, bit, flags))
        })
    }

    /// Mixes the planes over the backdrop into `out`.
    fn mix_planes(&self, a: &PlaneLine, b: &PlaneLine, out: &mut [u32]) {
        let mixing = self.transparency & TRANSPARENCY_MX == 0;
        let external = if self.image_coding & CODING_EV != 0 {
            EXTERNAL_VIDEO
        } else {
            0
        };
        let backdrop = pack(coding::yrgb(self.backdrop)) | external;
        let mut start = 0;
        regions(self, out.len(), |region| {
            let clear_a = self.transparency_of(Plane::A, a.kind, region.flags);
            let clear_b = self.transparency_of(Plane::B, b.kind, region.flags);
            for (x, pixel) in out[start..region.end].iter_mut().enumerate() {
                let x = start + x;
                let clear_a = clear_a[usize::from(a.mark[x])];
                let clear_b = clear_b[usize::from(b.mark[x])];
                if clear_a && clear_b {
                    *pixel = backdrop;
                    continue;
                }
                // Quirk 9.
                let hidden_a = !mixing && self.b_in_front() && !clear_b;
                let hidden_b = !mixing && !self.b_in_front() && !clear_a;
                let a = if clear_a || hidden_a {
                    BLACK
                } else {
                    a.color[x]
                };
                let b = if clear_b || hidden_b {
                    BLACK
                } else {
                    b.color[x]
                };
                *pixel = blend(a, b, region.weights);
            }
            start = region.end;
        });
    }

    /// The colour of the cursor now, or `None` while it does not show.
    fn cursor_color(&self) -> Option<u8> {
        let control = CursorControl::from_parameter(self.cursor_control);
        match (control.enable, self.blink.off, control.blink_type) {
            (false, ..) | (true, true, false) => None,
            (true, false, _) => Some(control.color),
            (true, true, true) => Some(control.color ^ COMPLEMENT),
        }
    }

    fn draw_cursor(&self, row: u32, out: &mut [u32]) {
        let top = (self.cursor_position >> 12) & 0x3ff;
        let left = (self.cursor_position & 0x3ff) as usize;
        let Some(line) = row.checked_sub(top).filter(|&line| line < CURSOR_SIZE) else {
            return;
        };
        let Some(color) = self.cursor_color() else {
            return;
        };
        let pattern = self.cursor_pattern[line as usize];
        let double = CursorControl::from_parameter(self.cursor_control).cuw;
        let positions = if double { 1 } else { 2 };
        for column in (0..16).filter(|column| pattern & (0x8000 >> column) != 0) {
            for x in (0..positions).map(|part| left + column * positions + part) {
                if let Some(pixel) = out.get_mut(x) {
                    *pixel = pack(coding::yrgb(color));
                }
            }
        }
    }
}

/// Weights and adds one pixel of each plane.
fn blend(a: u32, b: u32, weights: [u8; 2]) -> u32 {
    let ([_, ar, ag, ab], [_, br, bg, bb]) = (a.to_be_bytes(), b.to_be_bytes());
    let component = |a, b| coding::mix(coding::weigh(a, weights[0]), coding::weigh(b, weights[1]));
    pack([component(ar, br), component(ag, bg), component(ab, bb)])
}

impl Mcd212 {
    /// Draws the active line that is being scanned and moves the display
    /// address counters past it. Call it once after [`Self::advance`]
    /// returned the line. Coded bytes are read with `fetch(channel, address)`.
    ///
    /// Returns the number of positions written, from the left edge of the
    /// picture, or `None` outside the active lines. Colours have the levels
    /// the chip outputs: black is 16.
    pub fn draw_line<F: FnMut(Channel, u32) -> u8>(
        &mut self,
        mut fetch: F,
        out: &mut [u32; LINE_PIXELS],
    ) -> Option<usize> {
        let Line::Active(row) = self.line() else {
            return None;
        };
        let raster = self.raster();
        let window = raster.window();
        let out = &mut out[..window.shown + 2 * window.masked];
        out.fill(pack([raster.blank_level(); 3]));
        if !self.display_enabled() {
            return Some(out.len());
        }
        let [a, b] = self.decode_planes(window.coded, &mut fetch);
        let shown = &mut out[window.masked..window.masked + window.shown];
        self.state.mix_planes(&a, &b, shown);
        self.state.draw_cursor(row, shown);
        Some(out.len())
    }

    fn decode_planes<F: FnMut(Channel, u32) -> u8>(
        &mut self,
        width: usize,
        fetch: &mut F,
    ) -> [PlaneLine; 2] {
        let state = &self.state;
        let mut addresses = state.beam.video_address();
        let [coding_a, coding_b] = state.codings();
        let lines = if coding_b == Coding::Rgb555 {
            let mut line = state.decode_rgb555(width, &mut addresses, fetch);
            state.apply_hold(Plane::B, coding_b, &mut line);
            [PlaneLine::OFF, line]
        } else {
            [(Plane::A, coding_a), (Plane::B, coding_b)].map(|(plane, coding)| {
                let channel = plane.channel();
                let mut reader = Reader {
                    channel,
                    address: addresses[channel.index()],
                    fetch: &mut *fetch,
                };
                let mut line = match coding {
                    Coding::Off | Coding::Rgb555 => return PlaneLine::OFF,
                    Coding::Dyuv => state.decode_dyuv(plane, width, &mut reader),
                    Coding::Clut8 | Coding::Clut7 | Coding::Clut77 | Coding::Clut4 => {
                        state.decode_clut(plane, coding, width, &mut reader)
                    }
                };
                addresses[channel.index()] = reader.address;
                state.apply_hold(plane, coding, &mut line);
                line
            })
        };
        self.state.beam.set_video_address(addresses);
        lines
    }
}
