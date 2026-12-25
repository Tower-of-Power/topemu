// SPDX-License-Identifier: MPL-2.0
//! The command list walk, the clipping and coordinate commands and the
//! normal sprite.
//!
//! Page numbers are the printed ones of the VDP1 User's Manual, reference 1
//! of the crate header.
//!
//! ## Rules
//!
//! 1. **Start.** A list starts at VRAM address 0, when 1 is written to PTM or
//!    at each frame change while PTM is 2 (p. 45). CEF then becomes 0 and its
//!    old value goes to BEF (pp. 52, 53).
//! 2. **Walk.** Tables are 20h bytes, so the low two bits of COPR, LOPR and
//!    CMDLINK are 0 (pp. 54, 78). An END table sets CEF and stops the list. A
//!    frame change copies the current table address to LOPR (p. 54).
//! 3. **Clipping.** The system clipping rectangle starts at (0, 0) and
//!    includes its lower right corner; it applies to every part. X
//!    coordinates have 10 bits and Y coordinates 9 (pp. 110 to 114, 151). The
//!    local coordinate offset is added to vertices and not to the clipping
//!    coordinates (p. 117). The user clipping rectangle includes its edge
//!    lines in inside mode, and the outside mode leaves them out: reading of
//!    \[3] and \[4], U-4813.
//! 4. **Pixels.** Modes 0 and 2 to 4 join the pattern value to the colour
//!    bank, mode 1 looks it up at CMDCOLR * 8, and mode 5 holds the colour
//!    itself. An 8-bit frame buffer takes the low byte (pp. 90 to 92). The
//!    lookup table lies at a multiple of 32 bytes and an RGB pattern at a
//!    multiple of 16. Modes 6 and 7 read the first word of VRAM for every
//!    pixel. Reading of \[3].
//! 5. **Transparency.** Pattern value 0 is not drawn unless SPD is set
//!    (p. 88). The end code (`Fh`, `FFh` or `7FFFh`) is not drawn, and the
//!    second one ends that row, unless ECD is set (p. 86). In RGB mode every
//!    value below 4000h is transparent and every one from 4000h to 7FFFh is an
//!    end code. Reading of \[3]; \[4] takes all below 8000h as transparent and
//!    7FFFh alone as the end code.
//! 6. **Mesh.** Only pixels with an even sum of coordinates are drawn (p. 85).
//! 7. **Colour calculation** (pp. 93 to 96) works on the channels of 16-bit
//!    pixels: halves and means are rounded down, and shadow and half
//!    transparency leave out a frame buffer pixel with a clear top bit. A
//!    Gouraud value of 10h changes nothing and the sum stays in 0 to 1Fh. An
//!    8-bit frame buffer ignores the calculation, and with MON it is off.
//!    Code 5 writes 0. Reading of \[3].
//! 8. **Double interlace.** With DIE only the lines of the parity DIL are
//!    drawn, at half their Y coordinate (p. 43).
//! 9. **Line.** A line takes one pixel per step on its longer axis. A tie on
//!    the other axis waits for the next step, but a single line that goes left
//!    or up on its longer axis steps at once. Reading of \[3], as are the
//!    rules below.
//! 10. **Filled shape.** The edges AD and BC are walked in as many steps as
//!     the longest of the four distances, and each step draws a line from AD
//!     to BC. At a diagonal step such a line draws one more pixel: the new
//!     column on the old line when it goes right and down or left and up,
//!     else the old column on the new line. Every sprite is such a shape.
//! 11. **Scaled sprite.** With a zoom point the size is a distance, so the
//!     sprite covers one pixel more than the size. A centre zoom
//!     point takes the smaller half to the left and up.
//! 12. **Texture and shading** are spread evenly over the pixels of the
//!     line; an enlarged pattern gives its end values to the first and the last
//!     pixel. Shading with more values than pixels takes the middle of each
//!     group of values. A shrunk line reads all the columns that it passes, and their
//!     end codes count. High-speed
//!     shrink reads every second column, of the parity EOS, and ignores the
//!     end codes. \[1] p. 81 ignores them also for a line that is not shrunk.
//! 13. **Pre-clipping.** A line with both ends beyond the same side of the
//!     area is not drawn; if it is the last one of its shape, or a line part,
//!     its first point is still drawn. A horizontal line that starts outside
//!     is drawn from its other end, with its pattern and its end codes.
//! 14. **Leaving the area.** A line that has been inside of the system
//!     clipping area, or of the user area in inside mode, stops at the first
//!     pixel outside. Coordinates wrap at 11 bits, distances and the step
//!     errors at 13.
//!
//! ## This model's choices
//!
//! - A call inside a subroutine keeps the first return address, and a return
//!   without a call goes to the following table: reading of \[3], U-4814.
//! - The colour of a line or polygon is always drawn. \[1] p. 88 asks for SPD
//!   to be set with them and does not say what happens without it (U-4810).
//!
//! ## Not modelled yet
//!
//! The drawing time (U-4812). The registers EOS, DIE and DIL act at once, where
//! \[1] p. 35 has them wait for the change of the buffers.

use crate::canvas::Canvas;
use crate::pattern::{Pattern, read_word};
use crate::shape::{self, Cover, Paint, Vertex, signed13};
use crate::{COMMAND_BYTES, Command, Jump, Kind, Vdp1, Vdp1State, edsr, fbcr, pmod};

/// What one step of the list did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    /// No list is being processed.
    Idle,
    /// An END table was read: raise the sprite draw end interrupt.
    Ended,
    /// A table was skipped by its jump mode.
    Skipped,
    /// A table was carried out.
    Done(Kind),
    /// A table with an undefined command stopped the list. No interrupt.
    Stopped,
}

/// The mask of a table address.
const TABLE_MASK: u32 = 0x7_FFE0;

impl Vdp1 {
    /// Exchange the frame buffers. While PTM is 2 this also starts the list.
    pub(crate) fn change_frame(&mut self) {
        let s = &mut self.state;
        s.draw_buffer ^= 1;
        s.lopr = s.copr;
        s.erase_shape = s.tvmr;
        s.erase_data = s.ewdr;
        s.erase_from = s.ewlr;
        s.erase_to = s.ewrr;
        if s.ptmr == 2 {
            self.start_list();
        } else {
            shift_end_flags(s);
            s.drawing = false;
        }
    }

    /// Start processing the list from VRAM address 0.
    pub fn start_list(&mut self) {
        let s = &mut self.state;
        shift_end_flags(s);
        s.drawing = true;
        s.next_command = 0;
        s.in_call = false;
    }

    /// Process one command table.
    pub fn step_list(&mut self) -> Step {
        if !self.state.drawing {
            return Step::Idle;
        }
        let address = self.state.next_command & TABLE_MASK;
        let command = self.command(address);
        let s = &mut self.state;
        // A table address divided by 8 fits 16 bits.
        s.copr = u16::try_from(address >> 3).unwrap_or(0);
        if command.end() {
            s.drawing = false;
            s.edsr |= edsr::CEF;
            return Step::Ended;
        }
        let following = (address + 0x20) & TABLE_MASK;
        let link = command.link_address() & TABLE_MASK;
        s.next_command = match command.jump() {
            Jump::Assign => link,
            Jump::Call => {
                if !s.in_call {
                    s.in_call = true;
                    s.return_command = following;
                }
                link
            }
            Jump::Return if s.in_call => {
                s.in_call = false;
                s.return_command
            }
            Jump::Next | Jump::Return => following,
        };
        if command.skip() {
            return Step::Skipped;
        }
        let kind = command.kind();
        let [xa, ya, _, _, xc, yc, _, _] = command.vertices;
        match kind {
            Kind::SystemClipping => s.system_clip = [xc & 0x3FF, yc & 0x1FF],
            Kind::UserClipping => {
                s.user_clip = [xa & 0x3FF, ya & 0x1FF, xc & 0x3FF, yc & 0x1FF];
            }
            // Eleven bits, signed.
            Kind::LocalCoordinates => s.local = [xa, ya].map(|value| value << 5 >> 5),
            Kind::Undefined(_) => {
                s.drawing = false;
                return Step::Stopped;
            }
            _ => self.part(&command, kind),
        }
        Step::Done(kind)
    }

    /// Draw a part.
    fn part(&mut self, command: &Command, kind: Kind) {
        let state = &self.state;
        let [xa, ya, xb, yb, xc, yc, xd, yd] = command.vertices.map(coordinate);
        let corners = match kind {
            Kind::NormalSprite => {
                let (width, height) = command.character_size();
                // A pattern without a size still draws one pixel.
                let last = |size: u32| i32::try_from(size.max(1) - 1).unwrap_or_default();
                rectangle([xa, ya, xa + last(width), ya + last(height)])
            }
            Kind::ScaledSprite => rectangle(scaled_corners(command)),
            _ => [[xa, ya], [xb, yb], [xc, yc], [xd, yd]],
        };
        let shades = command.gouraud_address();
        let vertex = |at: u32, [x, y]: [i32; 2]| Vertex {
            x: x + i32::from(state.local[0]),
            y: y + i32::from(state.local[1]),
            shade: read_word(self.vram.bytes(), shades + 2 * at) & 0x7FFF,
        };
        let [a, b, c, d] = corners;
        let corners = [vertex(0, a), vertex(1, b), vertex(2, c), vertex(3, d)];
        let buffer = if state.draw_buffer & 1 == 0 {
            &mut self.frame_buffer_0
        } else {
            &mut self.frame_buffer_1
        };
        let mut canvas = Canvas::new(state, command, buffer);
        let pre_clipping = command.pmod & pmod::PRE_CLIP_OFF == 0;
        let [a, b, c, d] = corners;
        let lines: &[[Vertex; 2]] = match kind {
            Kind::Line => &[[a, b]],
            Kind::Polyline => &[[a, b], [b, c], [c, d], [d, a]],
            Kind::Polygon => {
                shape::fill(&mut canvas, corners, command.colr, None, pre_clipping);
                return;
            }
            _ => {
                let pattern = Pattern::new(self.vram.bytes(), command);
                let cover = Cover {
                    pattern: &pattern,
                    flip: command.flip(),
                    shrink: (command.pmod & pmod::HSS != 0)
                        .then_some(i32::from(state.fbcr & fbcr::EOS != 0)),
                };
                shape::fill(&mut canvas, corners, 0, Some(&cover), pre_clipping);
                return;
            }
        };
        for ends in lines {
            shape::line(
                &mut canvas,
                *ends,
                Paint::Colour(command.colr),
                pre_clipping,
                None,
            );
        }
    }
}

/// A vertex coordinate: 13 bits, signed.
fn coordinate(word: i16) -> i32 {
    signed13(i32::from(word))
}

/// The corners A, B, C and D of a rectangle given as left, top, right, bottom.
const fn rectangle([left, top, right, bottom]: [i32; 4]) -> [[i32; 2]; 4] {
    [[left, top], [right, top], [right, bottom], [left, bottom]]
}

/// The rectangle of a scaled sprite as left, top, right, bottom (rule 11).
fn scaled_corners(command: &Command) -> [i32; 4] {
    let [xa, ya, xb, yb, xc, yc, _, _] = command.vertices.map(coordinate);
    let span = |zoom: u16, at: i32, size: i32, opposite: i32| match zoom & 3 {
        0 => (at, opposite),
        1 => (at, at + size),
        2 => (at - (size >> 1), at + ((size + 1) >> 1)),
        _ => (at - size, at),
    };
    let zoom = command.zoom_point();
    let (left, right) = span(zoom, xa, xb, xc);
    let (top, bottom) = span(zoom >> 2, ya, yb, yc);
    [left, top, right, bottom]
}

/// CEF goes to BEF and becomes 0 (rule 1).
fn shift_end_flags(state: &mut Vdp1State) {
    state.edsr = if state.edsr & edsr::CEF == 0 {
        0
    } else {
        edsr::BEF
    };
}

const _: () = assert!(COMMAND_BYTES == 0x20);
