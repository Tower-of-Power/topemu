// SPDX-License-Identifier: MPL-2.0
//! Video memory, the fill and the copies (crate header, notes 5 to 8).

use top_state::pod_struct;

/// Pixels of one line of video memory.
pub const WIDTH: usize = 1024;
/// Lines of video memory.
pub const HEIGHT: usize = 512;
/// Pixels of the whole video memory, 16 bits each.
pub const PIXELS: usize = WIDTH * HEIGHT;

/// Video memory in raster order. The machine owns it.
pub type VideoMemory = [u16; PIXELS];

/// Bit 15 of a pixel.
pub(crate) const MASK: u16 = 0x8000;

/// The index of a pixel, wrapped at both edges (note 7).
pub(crate) const fn index(x: u32, y: u32) -> usize {
    ((y as usize % HEIGHT) * WIDTH) + x as usize % WIDTH
}

/// Cuts a 24-bit command colour to a 15-bit pixel.
#[must_use]
pub const fn colour15(colour: u32) -> u16 {
    ((colour >> 3 & 0x1f) | (colour >> 6 & 0x3e0) | (colour >> 9 & 0x7c00)) as u16
}

/// The two mask settings of command `e6`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct MaskRule {
    pub(crate) set: bool,
    pub(crate) check: bool,
}

/// Writes one pixel under the mask settings.
pub(crate) const fn write(memory: &mut VideoMemory, at: usize, value: u16, rule: MaskRule) {
    if rule.check && memory[at] & MASK != 0 {
        return;
    }
    memory[at] = if rule.set { value | MASK } else { value };
}

/// Fills an area (note 5). The arguments are the three command words.
pub(crate) fn fill(memory: &mut VideoMemory, colour: u32, corner: u32, size: u32) {
    let value = colour15(colour);
    let left = corner & 0x3f0;
    let top = corner >> 16 & 0x1ff;
    let width = ((size & 0x3ff) + 0xf) & !0xf;
    let height = size >> 16 & 0x1ff;
    for y in top..top + height {
        for x in left..left + width {
            memory[index(x, y)] = value;
        }
    }
}

/// Copies an area inside video memory (notes 6 to 8). The arguments are
/// the three parameter words.
pub(crate) fn copy(memory: &mut VideoMemory, from: u32, to: u32, size: u32, rule: MaskRule) {
    let mut source = Transfer::new(from, size);
    let mut target = Transfer::new(to, size);
    while let (Some(read), Some(at)) = (source.advance(), target.advance()) {
        let value = memory[read];
        write(memory, at, value, rule);
    }
}

/// An area being copied, with the position of the next pixel.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Transfer {
    x: u16,
    y: u16,
    width: u16,
    height: u16,
    column: u16,
    row: u16,
}

pod_struct!(Transfer {
    1 => x: u16 => 0 .. 1024, 2 => y: u16 => 0 .. 512,
    3 => width: u16 => 0 .. 1025, 4 => height: u16 => 0 .. 513,
    5 => column: u16 => 0 .. 1024, 6 => row: u16 => 0 .. 513,
});

impl Transfer {
    /// No area.
    pub(crate) const NONE: Self = Self {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        column: 0,
        row: 0,
    };

    /// The area of a position word and a size word (note 6).
    #[must_use]
    pub const fn new(corner: u32, size: u32) -> Self {
        Self {
            x: (corner & 0x3ff) as u16,
            y: (corner >> 16 & 0x1ff) as u16,
            width: ((size.wrapping_sub(1) & 0x3ff) + 1) as u16,
            height: (((size >> 16).wrapping_sub(1) & 0x1ff) + 1) as u16,
            column: 0,
            row: 0,
        }
    }

    /// Words the whole area takes on the bus.
    #[must_use]
    pub const fn words(&self) -> u32 {
        (self.width as u32 * self.height as u32).div_ceil(2)
    }

    /// Whether pixels are left.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.row < self.height
    }

    /// The index of the next pixel, and steps past it.
    pub(crate) const fn advance(&mut self) -> Option<usize> {
        if !self.is_active() {
            return None;
        }
        let at = index(
            self.x as u32 + self.column as u32,
            self.y as u32 + self.row as u32,
        );
        self.column += 1;
        if self.column >= self.width {
            self.column = 0;
            self.row += 1;
        }
        Some(at)
    }

    /// Stores the two pixels of one data word, the lower half first.
    pub(crate) fn store(&mut self, memory: &mut VideoMemory, word: u32, rule: MaskRule) {
        for value in [word as u16, (word >> 16) as u16] {
            if let Some(at) = self.advance() {
                write(memory, at, value, rule);
            }
        }
    }

    /// Reads the two pixels of one data word, the lower half first.
    pub(crate) fn load(&mut self, memory: &VideoMemory) -> u32 {
        let [low, high] = [(); 2].map(|()| self.advance().map_or(0, |at| memory[at]));
        u32::from(low) | (u32::from(high) << 16)
    }
}
