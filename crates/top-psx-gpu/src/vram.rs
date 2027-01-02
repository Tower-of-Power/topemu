// SPDX-License-Identifier: MPL-2.0
//! Video memory, the fill and the copies (crate header, notes 5 to 8).

use crate::Generation;
use top_state::{MemBlock, MemClass, MemId, pod_struct};

/// Pixels of one line of video memory.
pub const WIDTH: usize = 1024;
/// Lines of the 1 MiB video memory of every console.
pub const HEIGHT: usize = 512;
/// Lines of the 2 MiB video memory of some arcade boards (note 29).
pub const TALL_HEIGHT: usize = 1024;
/// Pixels of the video memory of a console, 16 bits each.
pub const PIXELS: usize = WIDTH * HEIGHT;

/// Video memory of `ROWS` lines in raster order. The machine owns it. The
/// halfwords are stored low byte first, as the processor's bus orders them.
pub struct VideoMemory<const ROWS: usize = HEIGHT>(MemBlock);

impl VideoMemory {
    /// The memory of a console, all zeros. `id` names it in the saved state.
    #[must_use]
    pub fn new(id: MemId) -> Self {
        Self::zeros(id)
    }
}

impl VideoMemory<TALL_HEIGHT> {
    /// The memory of a board with 2 MiB, all zeros.
    #[must_use]
    pub fn tall(id: MemId) -> Self {
        Self::zeros(id)
    }
}

impl<const ROWS: usize> VideoMemory<ROWS> {
    fn zeros(id: MemId) -> Self {
        Self(MemBlock::new(id, MemClass::Volatile, WIDTH * ROWS * 2))
    }

    /// The pixel at an index in raster order.
    ///
    /// # Panics
    /// Panics if `at` is past the end.
    #[must_use]
    pub fn get(&self, at: usize) -> u16 {
        let bytes = self.0.bytes();
        u16::from_le_bytes([bytes[at * 2], bytes[at * 2 + 1]])
    }

    /// Replaces it.
    ///
    /// # Panics
    /// Panics if `at` is past the end.
    pub fn set(&mut self, at: usize, value: u16) {
        assert!(self.0.write(at * 2, &value.to_le_bytes()));
    }

    /// `count` pixels from `at` on, which lie in one line.
    pub(crate) fn part(&self, at: usize, count: usize) -> impl Iterator<Item = u16> + '_ {
        let pairs = self.0.bytes()[at * 2..][..count * 2].chunks_exact(2);
        pairs.map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
    }

    /// Hands the bytes of the same pixels to `op`. All of them count as
    /// written.
    pub(crate) fn edit(&mut self, at: usize, count: usize, op: impl FnOnce(&mut [u8])) {
        assert!(self.0.update(at * 2, count * 2, op));
    }

    /// All of them in order.
    pub fn iter(&self) -> impl Iterator<Item = u16> + '_ {
        let pairs = self.0.bytes().chunks_exact(2);
        pairs.map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
    }

    /// The memory as the state codec sees it.
    #[must_use]
    pub const fn block(&self) -> &MemBlock {
        &self.0
    }

    pub const fn block_mut(&mut self) -> &mut MemBlock {
        &mut self.0
    }
}

/// Bit 15 of a pixel.
pub(crate) const MASK: u16 = 0x8000;

/// The index of a pixel, wrapped at both edges (note 7).
pub(crate) const fn index<const ROWS: usize>(x: u32, y: u32) -> usize {
    ((y as usize % ROWS) * WIDTH) + x as usize % WIDTH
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
pub(crate) fn write<const ROWS: usize>(
    memory: &mut VideoMemory<ROWS>,
    at: usize,
    value: u16,
    rule: MaskRule,
) {
    if rule.check && memory.get(at) & MASK != 0 {
        return;
    }
    memory.set(at, if rule.set { value | MASK } else { value });
}

/// Fills an area (note 5) and returns the half clocks it took (note 26).
pub(crate) fn fill<const ROWS: usize>(
    memory: &mut VideoMemory<ROWS>,
    colour: u32,
    corner: u32,
    size: u32,
    skip: Option<u32>,
    generation: Generation,
) -> u32 {
    let value = colour15(colour);
    let left = corner & 0x3f0;
    let even_offset = if generation == Generation::Early && corner & 0xf == 0xf {
        16
    } else {
        0
    };
    let top = corner >> 16 & (ROWS as u32 - 1);
    let width = ((size & 0x3ff) + 0xf) & !0xf;
    let height = size >> 16 & (ROWS as u32 - 1);
    let mut work = 46;
    for y in top..top + height {
        if skip == Some(y & 1) {
            continue;
        }
        work += 9 + width / 8;
        if even_offset == 0 {
            let before_edge = width.min(WIDTH as u32 - left);
            for (from, count) in [(left, before_edge), (0, width - before_edge)] {
                memory.edit(index::<ROWS>(from, y), count as usize, |line| {
                    for pixel in line.chunks_exact_mut(2) {
                        pixel.copy_from_slice(&value.to_le_bytes());
                    }
                });
            }
        } else {
            for x in (left..left + width).step_by(2) {
                memory.set(index::<ROWS>(x + even_offset, y), value);
                memory.set(index::<ROWS>(x + 1, y), value);
            }
        }
    }
    work
}

/// Copies an area inside video memory (notes 6 to 8). The arguments are
/// the three parameter words.
pub(crate) fn copy<const ROWS: usize>(
    memory: &mut VideoMemory<ROWS>,
    from: u32,
    to: u32,
    size: u32,
    rule: MaskRule,
) -> u32 {
    let mut source = Transfer::<ROWS>::new(from, size);
    let mut target = Transfer::<ROWS>::new(to, size);
    while let (Some(read), Some(at)) = (source.advance(), target.advance()) {
        let value = memory.get(read);
        write(memory, at, value, rule);
    }
    2 * u32::from(source.width) * u32::from(source.height)
}

/// An area being copied in a memory of `ROWS` lines, with the position of the
/// next pixel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Transfer<const ROWS: usize = HEIGHT> {
    x: u16,
    y: u16,
    width: u16,
    height: u16,
    column: u16,
    row: u16,
}

pod_struct!([const ROWS: usize] Transfer<ROWS> {
    1 => x: u16 => 0 .. 1024, 2 => y: u16 => 0 .. (ROWS as u16),
    3 => width: u16 => 0 .. 1025, 4 => height: u16 => 0 .. (ROWS as u16 + 1),
    5 => column: u16 => 0 .. 1024, 6 => row: u16 => 0 .. (ROWS as u16 + 1),
});

impl<const ROWS: usize> Transfer<ROWS> {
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
        let rows = ROWS as u32 - 1;
        Self {
            x: (corner & 0x3ff) as u16,
            y: (corner >> 16 & rows) as u16,
            width: ((size.wrapping_sub(1) & 0x3ff) + 1) as u16,
            height: (((size >> 16).wrapping_sub(1) & rows) + 1) as u16,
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
        let at = index::<ROWS>(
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
    pub(crate) fn store(&mut self, memory: &mut VideoMemory<ROWS>, word: u32, rule: MaskRule) {
        for value in [word as u16, (word >> 16) as u16] {
            if let Some(at) = self.advance() {
                write(memory, at, value, rule);
            }
        }
    }

    /// Reads the two pixels of one data word, the lower half first.
    pub(crate) fn load(&mut self, memory: &VideoMemory<ROWS>) -> u32 {
        let [low, high] = [(); 2].map(|()| self.advance().map_or(0, |at| memory.get(at)));
        u32::from(low) | (u32::from(high) << 16)
    }
}
