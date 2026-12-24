// SPDX-License-Identifier: MPL-2.0
//! Lines, and shapes filled with lines between two edges. The rules are in
//! `draw.rs`, rules 9 to 14.

use crate::canvas::Canvas;
use crate::pattern::{Pattern, Texel};

/// Coordinates and distances have 13 bits, signed.
pub const fn signed13(value: i32) -> i32 {
    value << 19 >> 19
}

/// Pixel positions have 11 bits.
const PLACE_MASK: i32 = 0x7FF;

#[derive(Clone, Copy, Default)]
pub struct Vertex {
    pub x: i32,
    pub y: i32,
    /// Gouraud value.
    pub shade: u16,
}

/// Spreads `minor` steps evenly over `major` ones.
struct Slope {
    error: i32,
    minor: i32,
    major: i32,
    limit: i32,
}

impl Slope {
    /// With `early` a tie steps, without it a tie waits for the next step.
    fn new(major: i32, minor: i32, early: bool) -> Self {
        Self {
            error: signed13(-major - 1),
            minor,
            major,
            limit: -i32::from(early),
        }
    }

    fn step(&mut self) -> bool {
        self.error = signed13(self.error + 2 * self.minor);
        let step = self.error >= self.limit;
        if step {
            self.error = signed13(self.error - 2 * self.major);
        }
        step
    }
}

/// A value that goes from one end to the other in a number of pixels.
#[derive(Clone, Copy, Default)]
struct Ramp {
    value: i32,
    step: i32,
    error: i32,
    per_pixel: i32,
    per_step: i32,
}

impl Ramp {
    fn new(pixels: i32, from: i32, to: i32) -> Self {
        let distance = (to - from).abs();
        let falls = i32::from(to < from);
        let (error, per_pixel, per_step) = if pixels <= distance {
            (
                distance + 1 - 2 * pixels - falls,
                2 * (distance + 1),
                2 * pixels,
            )
        } else {
            (falls - pixels, 2 * distance, 2 * (pixels - 1))
        };
        Self {
            value: from,
            step: if to < from { -1 } else { 1 },
            error,
            per_pixel,
            per_step,
        }
    }

    /// Take one step that is due before the current pixel.
    fn advance(&mut self) -> bool {
        let due = self.error >= 0;
        if due {
            self.value += self.step;
            self.error -= self.per_step;
        }
        due
    }

    fn next_pixel(&mut self) {
        self.error += self.per_pixel;
    }
}

/// Three ramps, one per channel of a Gouraud value.
#[derive(Clone, Copy, Default)]
struct Shade([Ramp; 3]);

impl Shade {
    fn new(pixels: i32, from: u16, to: u16) -> Self {
        let channel = |value: u16, at: usize| i32::from(value >> (5 * at) & 0x1F);
        Self(core::array::from_fn(|at| {
            Ramp::new(pixels, channel(from, at), channel(to, at))
        }))
    }

    /// The value at the current pixel.
    fn value(&mut self) -> u16 {
        self.0.iter_mut().rev().fold(0, |value, ramp| {
            while ramp.advance() {}
            // A channel stays between its ends, which have five bits.
            value << 5 | u16::try_from(ramp.value).unwrap_or_default()
        })
    }

    fn next_pixel(&mut self) {
        for ramp in &mut self.0 {
            ramp.next_pixel();
        }
    }
}

/// One of the two edges of a shape, walked in the steps of the longer one.
struct Edge {
    at: Vertex,
    along: Slope,
    across: [Slope; 2],
    step: [i32; 2],
    shade: Shade,
}

impl Edge {
    fn new(from: Vertex, to: Vertex, steps: i32) -> Self {
        let dx = signed13(to.x - from.x);
        let dy = signed13(to.y - from.y);
        let length = dx.abs().max(dy.abs());
        let main = if dy.abs() > dx.abs() { dy } else { dx };
        let mut shade = Shade::new(length + 1, from.shade, to.shade);
        Self {
            at: Vertex {
                shade: shade.value(),
                ..from
            },
            along: Slope::new(steps, length, main < 0),
            across: [
                Slope::new(length, dx.abs(), dy < 0),
                Slope::new(length, dy.abs(), dx < 0),
            ],
            step: [dx, dy].map(|distance| if distance < 0 { -1 } else { 1 }),
            shade,
        }
    }

    fn advance(&mut self) {
        if !self.along.step() {
            return;
        }
        if self.across[0].step() {
            self.at.x += self.step[0];
        }
        if self.across[1].step() {
            self.at.y += self.step[1];
        }
        self.shade.next_pixel();
        self.at.shade = self.shade.value();
    }
}

/// What a line is drawn with.
#[derive(Clone, Copy)]
pub enum Paint<'a> {
    Colour(u16),
    /// A row of a pattern, from one column to another.
    Row {
        pattern: &'a Pattern<'a>,
        row: u32,
        from: i32,
        to: i32,
        /// High-speed shrink, and the column parity it reads.
        shrink: Option<i32>,
    },
}

/// The columns of a pattern row along a line.
struct Columns<'a> {
    pattern: &'a Pattern<'a>,
    row: u32,
    ramp: Ramp,
    /// High-speed shrink reads every second column, of this parity.
    parity: Option<i32>,
    end_codes_left: u32,
    texel: Texel,
}

impl<'a> Columns<'a> {
    fn new(paint: Paint<'a>, pixels: i32) -> Option<Self> {
        let Paint::Row {
            pattern,
            row,
            from,
            to,
            shrink,
        } = paint
        else {
            return None;
        };
        let parity = shrink.filter(|_| pixels <= (to - from).abs());
        let ramp = if parity.is_some() {
            Ramp::new(pixels, from >> 1, to >> 1)
        } else {
            Ramp::new(pixels, from, to)
        };
        let mut columns = Self {
            pattern,
            row,
            ramp,
            parity,
            end_codes_left: if parity.is_some() { u32::MAX } else { 2 },
            texel: Texel::End,
        };
        columns.read();
        Some(columns)
    }

    fn read(&mut self) {
        let value = self.ramp.value;
        let column = self.parity.map_or(value, |parity| value * 2 + parity);
        self.texel = self.pattern.texel(column.unsigned_abs(), self.row);
        if matches!(self.texel, Texel::End) {
            self.end_codes_left -= 1;
        }
    }

    /// Read the columns up to the current pixel. False after the second end
    /// code.
    fn next(&mut self) -> bool {
        while self.ramp.advance() {
            self.read();
            if self.end_codes_left == 0 {
                return false;
            }
        }
        self.ramp.next_pixel();
        true
    }

    /// The current colour, which a transparent pixel does not have.
    fn colour(&self) -> Option<u16> {
        match self.texel {
            Texel::Pixel(colour) => colour,
            Texel::End => None,
        }
    }
}

/// The pixels of a line behind the clipping rules.
struct Pen<'c, 'b> {
    canvas: &'c mut Canvas<'b>,
    entered: bool,
}

impl Pen<'_, '_> {
    /// Returns `false` when the line has left the area it was in.
    fn touch(&mut self, at: [i32; 2], colour: Option<u16>, shade: u16) -> bool {
        let [x, y] = at.map(|value| value & PLACE_MASK);
        let place = self.canvas.place(x, y);
        if place.in_area {
            self.entered = true;
        } else if self.entered {
            return false;
        }
        if let Some(colour) = colour.filter(|_| place.visible) {
            self.canvas.plot(x, y, colour, shade);
        }
        true
    }
}

/// Draw one line. `fill` is for the lines of a shape: they get an extra pixel
/// at each diagonal step.
fn draw(canvas: &mut Canvas, [from, to]: [Vertex; 2], paint: Paint, fill: bool) {
    let dx = signed13(to.x - from.x);
    let dy = signed13(to.y - from.y);
    let steep = dy.abs() > dx.abs();
    let (main, side) = if steep { (dy, dx) } else { (dx, dy) };
    let length = main.abs();
    let sign = |distance: i32| if distance < 0 { -1 } else { 1 };
    let steps = if steep {
        [[0, sign(dy)], [sign(dx), 0]]
    } else {
        [[sign(dx), 0], [0, sign(dy)]]
    };
    let mut slope = Slope::new(length, side.abs(), main < 0 && !fill);
    slope.error = signed13(slope.error - 2 * slope.minor);
    // The extra pixel takes the new column and the old line when the line goes
    // right and down or left and up, else the old column and the new line.
    let same_way = sign(dx) == sign(dy);
    let mut columns = Columns::new(paint, length + 1);
    let mut shade = canvas
        .shaded()
        .then(|| Shade::new(length + 1, from.shade, to.shade));
    let mut pen = Pen {
        canvas,
        entered: false,
    };
    let end = [to.x & PLACE_MASK, to.y & PLACE_MASK];
    let mut at = [from.x - steps[0][0], from.y - steps[0][1]];
    for _ in 0..=length {
        let colour = match (&mut columns, paint) {
            (Some(columns), _) => {
                if !columns.next() {
                    return;
                }
                columns.colour()
            }
            (None, Paint::Colour(colour)) => Some(colour),
            (None, Paint::Row { .. }) => None,
        };
        let shade_value = shade.as_mut().map_or(0, Shade::value);
        let before = at;
        at = [at[0] + steps[0][0], at[1] + steps[0][1]];
        if slope.step() {
            let after = [at[0] + steps[1][0], at[1] + steps[1][1]];
            let extra = if same_way {
                [after[0], before[1]]
            } else {
                [before[0], after[1]]
            };
            if fill && !pen.touch(extra, colour, shade_value) {
                return;
            }
            at = after;
        }
        if !pen.touch(at, colour, shade_value) || at.map(|value| value & PLACE_MASK) == end {
            return;
        }
        if let Some(shade) = &mut shade {
            shade.next_pixel();
        }
    }
}

/// Pre-clipping: whether the line lies on one side of the drawing area, and
/// whether it is drawn from its other end.
fn pre_clip(canvas: &Canvas, [from, to]: [Vertex; 2]) -> (bool, bool) {
    // The area has ten-bit corners.
    let [left, top, right, bottom] = canvas.area();
    let outside = |from: i32, to: i32, low: i32, high: i32| {
        let below = signed13(from - low) < 0 && signed13(to - low) < 0;
        let above = signed13(high - from) < 0 && signed13(high - to) < 0;
        below || above
    };
    let clipped = outside(from.x, to.x, left, right) || outside(from.y, to.y, top, bottom);
    let flat = signed13(from.y - to.y) == 0;
    let start = signed13(from.x);
    (clipped, flat && !(left..=right).contains(&start))
}

/// Draw a line after pre-clipping. A line outside of the drawing area becomes
/// a point. `filled` is for the lines of a shape and tells the last one.
pub fn line(
    canvas: &mut Canvas,
    mut ends: [Vertex; 2],
    mut paint: Paint,
    pre_clipping: bool,
    filled: Option<bool>,
) {
    let (clipped, reversed) = if pre_clipping {
        pre_clip(canvas, ends)
    } else {
        (false, false)
    };
    if clipped {
        // In a shape only the last line is still drawn.
        if filled == Some(false) {
            return;
        }
        ends[1] = ends[0];
    } else if reversed {
        ends.reverse();
        if let Paint::Row { from, to, .. } = &mut paint {
            core::mem::swap(from, to);
        }
    }
    draw(canvas, ends, paint, filled.is_some());
}

/// The pattern of a shape.
pub struct Cover<'a> {
    pub pattern: &'a Pattern<'a>,
    pub flip: (bool, bool),
    pub shrink: Option<i32>,
}

/// Fill the shape A, B, C, D with lines from the edge AD to the edge BC.
pub fn fill(
    canvas: &mut Canvas,
    [a, b, c, d]: [Vertex; 4],
    colour: u16,
    cover: Option<&Cover>,
    pre_clipping: bool,
) {
    let reach = |from: Vertex, to: Vertex| {
        let dx = signed13(to.x - from.x).abs();
        dx.max(signed13(to.y - from.y).abs())
    };
    let steps = reach(a, d).max(reach(b, c)) & 0xFFF;
    let mut edges = [Edge::new(a, d, steps), Edge::new(b, c, steps)];
    let ends = |size: u32, flip: bool| {
        // A pattern is at most 504 by 255 pixels.
        let last = i32::try_from(size.saturating_sub(1)).unwrap_or_default();
        if flip { (last, 0) } else { (0, last) }
    };
    let mut rows = cover.map_or_else(Ramp::default, |cover| {
        let (from, to) = ends(cover.pattern.height, cover.flip.1);
        Ramp::new(steps + 1, from, to)
    });
    for step in 0..=steps {
        let paint = cover.map_or(Paint::Colour(colour), |cover| {
            while rows.advance() {}
            rows.next_pixel();
            let (from, to) = ends(cover.pattern.width, cover.flip.0);
            Paint::Row {
                pattern: cover.pattern,
                row: rows.value.unsigned_abs(),
                from,
                to,
                shrink: cover.shrink,
            }
        });
        let ends = [edges[0].at, edges[1].at];
        line(canvas, ends, paint, pre_clipping, Some(step == steps));
        for edge in &mut edges {
            edge.advance();
        }
    }
}
