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
//!    coordinates (p. 117).
//! 4. **Pixels.** Modes 0 and 2 to 4 join the pattern value to the colour
//!    bank, mode 1 looks it up at CMDCOLR * 8, and mode 5 holds the colour
//!    itself. An 8-bit frame buffer takes the low byte (pp. 90 to 92).
//! 5. **Transparency.** Pattern value 0 is not drawn unless SPD is set
//!    (p. 88). The end code (`Fh`, `FFh` or `7FFFh`) is not drawn, and the
//!    second one in a row ends that row, unless ECD is set (p. 86).
//! 6. **Mesh.** Only pixels with an even sum of coordinates are drawn (p. 85).
//!
//! ## This model's choices
//!
//! - The user clipping rectangle includes its edge lines in inside mode and
//!   the outside mode leaves them out (U-4813).
//! - A call inside a subroutine keeps the first return address, and a return
//!   without a call goes to the following table (U-4814).
//!
//! ## Not modelled yet
//!
//! Colour calculation other than replace (plan ticket V1-09), double
//! interlace drawing, the other parts, and the drawing time (U-4812).

use top_state::MemBlock;

use crate::{
    COMMAND_BYTES, ColourMode, Command, FRAME_BUFFER_BYTES, FrameShape, Jump, Kind, VRAM_BYTES,
    Vdp1, Vdp1State, edsr, pmod,
};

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
    /// A table draws a part this model does not draw yet.
    NotDrawn(Kind),
}

/// The mask of a table address.
const TABLE_MASK: u32 = 0x7_FFE0;

impl Vdp1 {
    /// Exchange the frame buffers. While PTM is 2 this also starts the list.
    pub fn change_frame(&mut self) {
        let s = &mut self.state;
        s.draw_buffer ^= 1;
        s.change_pending = false;
        s.lopr = s.copr;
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
            Kind::LocalCoordinates => s.local = [xa, ya],
            Kind::NormalSprite => self.normal_sprite(&command),
            _ => return Step::NotDrawn(kind),
        }
        Step::Done(kind)
    }

    fn normal_sprite(&mut self, command: &Command) {
        let Some(pattern) = Pattern::new(command) else {
            return;
        };
        let state = &self.state;
        let left = i32::from(command.vertices[0]) + i32::from(state.local[0]);
        let top = i32::from(command.vertices[1]) + i32::from(state.local[1]);
        let buffer = if state.draw_buffer & 1 == 0 {
            &mut self.frame_buffer_0
        } else {
            &mut self.frame_buffer_1
        };
        let mut canvas = Canvas::new(state, command.pmod, buffer);
        let vram = self.vram.bytes();
        let (flip_x, flip_y) = command.flip();
        for (y, row) in (top..).zip(0..pattern.height) {
            if !canvas.row_visible(y) {
                continue;
            }
            let row = if flip_y {
                pattern.height - 1 - row
            } else {
                row
            };
            let mut end_codes = 0;
            for (x, column) in (left..).zip(0..pattern.width) {
                let column = if flip_x {
                    pattern.width - 1 - column
                } else {
                    column
                };
                match pattern.texel(vram, column, row) {
                    Texel::Colour(colour) => canvas.plot(x, y, colour),
                    Texel::Transparent => {}
                    Texel::End => {
                        end_codes += 1;
                        if end_codes == 2 {
                            break;
                        }
                    }
                }
            }
        }
    }
}

/// CEF goes to BEF and becomes 0 (rule 1).
fn shift_end_flags(state: &mut Vdp1State) {
    state.edsr = if state.edsr & edsr::CEF == 0 {
        0
    } else {
        edsr::BEF
    };
}

/// One pattern pixel after transparency and end code tests.
enum Texel {
    Colour(u16),
    Transparent,
    End,
}

/// A character pattern and how to read it.
struct Pattern {
    mode: ColourMode,
    address: u32,
    colour: u16,
    width: u32,
    height: u32,
    /// Pattern value 0 is not drawn.
    transparent: bool,
    /// The end code is active.
    end_codes: bool,
}

impl Pattern {
    /// `None` for a colour mode the manual does not define.
    fn new(command: &Command) -> Option<Self> {
        let mode = command.colour_mode();
        if matches!(mode, ColourMode::Undefined(_)) {
            return None;
        }
        let (width, height) = command.character_size();
        Some(Self {
            mode,
            address: command.character_address(),
            colour: command.colr,
            width,
            height,
            transparent: command.pmod & pmod::TRANSPARENT_OFF == 0,
            end_codes: command.pmod & pmod::END_CODE_OFF == 0,
        })
    }

    fn texel(&self, vram: &[u8], column: u32, row: u32) -> Texel {
        let index = row * self.width + column;
        let nibble = || {
            let byte = read_byte(vram, self.address + index / 2);
            u16::from(if index & 1 == 0 {
                byte >> 4
            } else {
                byte & 0xF
            })
        };
        let byte = || u16::from(read_byte(vram, self.address + index));
        let bank = |value: u16, mask: u16| self.colour & !mask | value & mask;
        let (raw, end) = match self.mode {
            ColourMode::Bank16 | ColourMode::Lookup16 => (nibble(), 0xF),
            ColourMode::Rgb => (read_word(vram, self.address + index * 2), 0x7FFF),
            _ => (byte(), 0xFF),
        };
        if self.end_codes && raw == end {
            return Texel::End;
        }
        if self.transparent && raw == 0 {
            return Texel::Transparent;
        }
        Texel::Colour(match self.mode {
            ColourMode::Bank16 => bank(raw, 0xF),
            ColourMode::Lookup16 => {
                read_word(vram, u32::from(self.colour) * 8 + u32::from(raw) * 2)
            }
            ColourMode::Bank64 => bank(raw, 0x3F),
            ColourMode::Bank128 => bank(raw, 0x7F),
            ColourMode::Bank256 => bank(raw, 0xFF),
            ColourMode::Rgb | ColourMode::Undefined(_) => raw,
        })
    }
}

fn read_byte(vram: &[u8], address: u32) -> u8 {
    vram[address as usize & (VRAM_BYTES - 1)]
}

fn read_word(vram: &[u8], address: u32) -> u16 {
    u16::from_be_bytes([read_byte(vram, address), read_byte(vram, address + 1)])
}

/// The draw buffer behind the clipping, mesh and MSB rules.
struct Canvas<'a> {
    buffer: &'a mut MemBlock,
    /// Bytes per line.
    pitch: u32,
    height: u32,
    pixel_bytes: u32,
    /// System clipping, lower right corner.
    system: [i32; 2],
    /// User clipping rectangle and whether to draw outside of it.
    user: Option<([i32; 4], bool)>,
    mesh: bool,
    msb_only: bool,
}

impl<'a> Canvas<'a> {
    fn new(state: &Vdp1State, mode: u16, buffer: &'a mut MemBlock) -> Self {
        let (width, height, pixel_bytes) = FrameShape::from_tvmr(state.tvmr).geometry();
        Self {
            buffer,
            pitch: width * pixel_bytes,
            height,
            pixel_bytes,
            system: state.system_clip.map(i32::from),
            user: (mode & pmod::CLIP != 0).then(|| {
                (
                    state.user_clip.map(i32::from),
                    mode & pmod::CLIP_OUTSIDE != 0,
                )
            }),
            mesh: mode & pmod::MESH != 0,
            msb_only: mode & pmod::MSB_ON != 0,
        }
    }

    /// Some pixel of line `y` may be drawn.
    fn row_visible(&self, y: i32) -> bool {
        (0..=self.system[1]).contains(&y)
    }

    fn visible(&self, x: i32, y: i32) -> bool {
        let in_user = self
            .user
            .is_none_or(|([left, top, right, bottom], outside)| {
                let inside = (left..=right).contains(&x) && (top..=bottom).contains(&y);
                inside != outside
            });
        in_user
            && (0..=self.system[0]).contains(&x)
            && self.row_visible(y)
            && !(self.mesh && (x ^ y) & 1 != 0)
    }

    fn plot(&mut self, x: i32, y: i32, colour: u16) {
        if !self.visible(x, y) {
            return;
        }
        // Visible coordinates are not negative.
        let (x, y) = (x.unsigned_abs(), y.unsigned_abs() % self.height);
        let offset = y * self.pitch + (x * self.pixel_bytes) % self.pitch;
        let at = offset as usize & (FRAME_BUFFER_BYTES - 1);
        let [high, low] = colour.to_be_bytes();
        let stored = if self.msb_only {
            // The top bit of the 16-bit word that holds the pixel.
            let at = at & !1;
            let byte = self.buffer.bytes()[at] | 0x80;
            self.buffer.write(at, &[byte])
        } else if self.pixel_bytes == 1 {
            self.buffer.write(at, &[low])
        } else {
            self.buffer.write(at, &[high, low])
        };
        debug_assert!(stored, "the offset is masked into the buffer");
    }
}

const _: () = assert!(COMMAND_BYTES == 0x20);
