// SPDX-License-Identifier: MPL-2.0
//! The draw buffer behind the clipping, mesh, MSB and colour calculation
//! rules. The rules are in `draw.rs`, rules 3 and 6 to 8.

use top_state::MemBlock;

use crate::{ColourCalculation, Command, FrameShape, Vdp1State, fbcr, pmod};

/// The bits of an RGB pixel that stay inside their channel after a shift to
/// the right by one.
const HALF: u16 = 0x7BDE;
/// The lowest bit of each channel, and the top bit.
const LOW_BITS: u16 = 0x8421;

pub struct Canvas<'a> {
    buffer: &'a mut MemBlock,
    shape: FrameShape,
    /// A pixel is one byte and not two.
    bytes: bool,
    /// Double interlace: the parity of the lines to draw.
    field: Option<u32>,
    /// System clipping, lower right corner.
    system: [i32; 2],
    /// User clipping: left, top, right, bottom.
    user: [i32; 4],
    clip: Clip,
    mesh: bool,
    msb_only: bool,
    calculation: ColourCalculation,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Clip {
    System,
    Inside,
    Outside,
}

/// Where a pixel lies.
#[derive(Clone, Copy)]
pub struct Place {
    /// The pixel is in the area in which a line may start and stop.
    pub in_area: bool,
    /// The pixel may be drawn.
    pub visible: bool,
}

impl<'a> Canvas<'a> {
    pub fn new(state: &Vdp1State, command: &Command, buffer: &'a mut MemBlock) -> Self {
        let shape = FrameShape::from_tvmr(state.tvmr);
        let mode = command.pmod;
        Self {
            buffer,
            shape,
            bytes: shape.pixel_bytes() == 1,
            field: (state.fbcr & fbcr::DIE != 0).then_some(u32::from(state.fbcr & fbcr::DIL != 0)),
            system: state.system_clip.map(i32::from),
            user: state.user_clip.map(i32::from),
            clip: match (mode & pmod::CLIP != 0, mode & pmod::CLIP_OUTSIDE != 0) {
                (false, _) => Clip::System,
                (true, false) => Clip::Inside,
                (true, true) => Clip::Outside,
            },
            mesh: mode & pmod::MESH != 0,
            msb_only: mode & pmod::MSB_ON != 0,
            calculation: command.colour_calculation(),
        }
    }

    /// The area that starts and stops a line: left, top, right, bottom.
    pub fn area(&self) -> [i32; 4] {
        if self.clip == Clip::Inside {
            self.user
        } else {
            [0, 0, self.system[0], self.system[1]]
        }
    }

    pub fn place(&self, x: i32, y: i32) -> Place {
        let inside = |[left, top, right, bottom]: [i32; 4]| {
            (left..=right).contains(&x) && (top..=bottom).contains(&y)
        };
        let in_system = inside([0, 0, self.system[0], self.system[1]]);
        let (in_area, visible) = match self.clip {
            Clip::System => (in_system, in_system),
            Clip::Inside => {
                let in_user = inside(self.user);
                (in_user, in_user && in_system)
            }
            Clip::Outside => (in_system, in_system && !inside(self.user)),
        };
        Place { in_area, visible }
    }

    /// Draw a visible pixel. `shade` is the Gouraud value.
    pub fn plot(&mut self, x: i32, y: i32, colour: u16, shade: u16) {
        // A visible pixel has no negative coordinate.
        let (x, y) = (x.unsigned_abs(), y.unsigned_abs());
        if self.mesh && (x ^ y) & 1 != 0 {
            return;
        }
        let line = match self.field {
            Some(parity) if y & 1 != parity => return,
            Some(_) => y / 2,
            None => y,
        };
        let at = self.shape.offset(x, line);
        let stored = if self.msb_only {
            // An 8-bit pixel at an odd place is the low byte of its word and
            // does not change.
            let top = if self.bytes && x & 1 != 0 { 0 } else { 0x80 };
            let byte = self.buffer.bytes()[at] | top;
            self.buffer.write(at, &[byte])
        } else if self.bytes {
            let [_, low] = colour.to_be_bytes();
            self.buffer.write(at, &[low])
        } else {
            let bytes = self.buffer.bytes();
            let below = u16::from_be_bytes([bytes[at], bytes[at + 1]]);
            let colour = calculate(self.calculation, colour, below, shade);
            self.buffer.write(at, &colour.to_be_bytes())
        };
        debug_assert!(stored, "the offset is inside the buffer");
    }

    /// Whether the pixels need a Gouraud value.
    pub fn shaded(&self) -> bool {
        !self.msb_only
            && matches!(
                self.calculation,
                ColourCalculation::Gouraud
                    | ColourCalculation::GouraudHalfLuminance
                    | ColourCalculation::GouraudHalfTransparency
            )
    }
}

fn calculate(mode: ColourCalculation, colour: u16, below: u16, shade: u16) -> u16 {
    let filled = below & 0x8000 != 0;
    let half = |pixel: u16| (pixel & HALF) >> 1 | pixel & 0x8000;
    // The mean of each channel, rounded down.
    let mean = |front: u16| (front & below) + ((front ^ below) & !LOW_BITS) / 2;
    match mode {
        ColourCalculation::Shadow if filled => half(below),
        ColourCalculation::Shadow => below,
        ColourCalculation::HalfLuminance => half(colour),
        ColourCalculation::HalfTransparency if filled => mean(colour),
        ColourCalculation::Replace | ColourCalculation::HalfTransparency => colour,
        ColourCalculation::GouraudHalfLuminance => half(apply_shade(colour, shade)),
        ColourCalculation::GouraudHalfTransparency if filled => mean(apply_shade(colour, shade)),
        ColourCalculation::Gouraud | ColourCalculation::GouraudHalfTransparency => {
            apply_shade(colour, shade)
        }
        ColourCalculation::Undefined => 0,
    }
}

/// Add a Gouraud value, 10h being no change, to each channel.
fn apply_shade(colour: u16, shade: u16) -> u16 {
    [0, 5, 10].iter().fold(colour & 0x8000, |sum, shift| {
        let channel = (colour >> shift & 0x1F) + (shade >> shift & 0x1F);
        sum | channel.saturating_sub(0x10).min(0x1F) << shift
    })
}
