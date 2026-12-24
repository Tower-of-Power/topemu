// SPDX-License-Identifier: MPL-2.0
//! Pixels of a layer in video memory \[1, sections 7.1 and 7.2] (quirks 31 and 33).
//!
//! Video memory has two pages. In a two-layer mode each layer reads its own
//! page. In a one-layer mode the layer reads both, four bytes from each in
//! turn. Memory is kept as the two-layer view shows it: page 0, then page 1.

/// Bytes in video memory.
pub const VRAM_SIZE: usize = 0x8_0000;
/// Bytes in a page.
const PAGE_SIZE: u32 = 0x4_0000;

/// What a pixel is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Index of a palette of 16.
    Four,
    /// Index of the palette of 256. One-layer modes only.
    Eight,
    /// Colour: green in bits 14-10, red in 9-5, blue in 4-0. Bit 15 makes the
    /// pixel transparent.
    Sixteen,
}

impl Format {
    /// Whether the layer behind shows through a pixel.
    #[must_use]
    pub const fn is_transparent(self, pixel: u16) -> bool {
        match self {
            Self::Four => pixel == 0,
            Self::Eight => false,
            Self::Sixteen => pixel & 0x8000 != 0,
        }
    }

    /// Whole bytes in a number of pixels.
    pub(crate) const fn bytes(self, pixels: u32) -> u32 {
        match self {
            Self::Four => pixels / 2,
            Self::Eight => pixels,
            Self::Sixteen => pixels * 2,
        }
    }

    /// Pixels in a number of bytes.
    const fn pixels(self, bytes: u32) -> u32 {
        match self {
            Self::Four => bytes * 2,
            Self::Eight => bytes,
            Self::Sixteen => bytes / 2,
        }
    }
}

/// The part of video memory that a layer reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// Both pages, in a one-layer mode.
    Whole,
    /// The same with the two halves of page 0 exchanged; page 1 keeps its
    /// place.
    WholeSwapped,
    /// Page 0 or 1, in a two-layer mode.
    Page(u8),
}

impl View {
    /// Bytes in a unit of the address registers.
    #[must_use]
    pub const fn unit(self) -> u32 {
        match self {
            Self::Whole | Self::WholeSwapped => 8,
            Self::Page(_) => 4,
        }
    }

    /// Place in video memory of a byte of the view. Addresses wrap at its end.
    #[must_use]
    pub const fn locate(self, address: u32) -> usize {
        let place = match self {
            Self::Whole | Self::WholeSwapped => {
                let page = address >> 2 & 1;
                let place = page * PAGE_SIZE + (address >> 1 & (PAGE_SIZE - 4)) + (address & 3);
                if page == 0 && matches!(self, Self::WholeSwapped) {
                    place ^ (PAGE_SIZE / 2)
                } else {
                    place
                }
            }
            Self::Page(page) => (page as u32 & 1) * PAGE_SIZE + (address & (PAGE_SIZE - 1)),
        };
        place as usize
    }
}

/// Read consecutive pixels from `first`, counted from the byte address
/// `start` of the view. `start` is even.
pub fn fetch(
    vram: &[u8; VRAM_SIZE],
    view: View,
    format: Format,
    start: u32,
    first: u32,
    pixels: &mut [u16],
) {
    let byte = |offset: u32| vram[view.locate(start.wrapping_add(offset))];
    for (offset, out) in (0..).zip(pixels) {
        let pixel = first.wrapping_add(offset);
        *out = match format {
            // The first pixel is in the low half of the byte.
            Format::Four => u16::from(byte(pixel / 2) >> (pixel % 2 * 4) & 0x0f),
            Format::Eight => u16::from(byte(pixel)),
            Format::Sixteen => {
                let low = pixel.wrapping_mul(2);
                u16::from_le_bytes([byte(low), byte(low | 1)])
            }
        };
    }
}

/// One line of a layer: which pixels it shows and on which clocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub view: View,
    pub format: Format,
    /// First and last clock that show the layer, the last one exclusive.
    pub left: u32,
    pub right: u32,
    /// Clocks for each pixel, 1 to 16.
    pub zoom: u32,
    /// Clocks of the first pixel that passed before `left`.
    pub phase: u32,
    /// Pixel at `left`, counted from `start`.
    first: u32,
    /// Byte address in the view.
    start: u32,
    /// Pixel numbers wrap in this mask.
    wrap: u32,
    /// Bits of a pixel of 16 colours that show.
    planes: u8,
}

impl Row {
    /// A row that starts at unit `address` and fetches its first pixel at clock
    /// `origin`. Nothing shows before that clock. Without `carry`, addresses
    /// wrap in blocks of 256 units. None if no clock shows the layer.
    pub(super) fn new(
        (view, format): (View, Format),
        (left, right): (u32, u32),
        origin: u32,
        zoom: u32,
        address: u32,
        carry: bool,
    ) -> Option<Self> {
        let left = left.max(origin);
        if left >= right {
            return None;
        }
        let elapsed = left - origin;
        let mut row = Self {
            view,
            format,
            left,
            right,
            zoom,
            phase: elapsed % zoom,
            first: elapsed / zoom,
            start: address.wrapping_mul(view.unit()),
            wrap: u32::MAX,
            planes: 0x0f,
        };
        if !carry {
            let block = 256 * view.unit();
            row.wrap = format.pixels(block) - 1;
            row.first += format.pixels(row.start % block);
            row.start -= row.start % block;
        }
        Some(row)
    }

    /// The part of the row from clock `from` to clock `to`, the last one
    /// exclusive. None if it is empty.
    #[must_use]
    pub fn cut(&self, from: u32, to: u32) -> Option<Self> {
        let left = self.left.max(from);
        let right = self.right.min(to);
        if left >= right {
            return None;
        }
        let elapsed = left - self.left + self.phase;
        Some(Self {
            left,
            right,
            phase: elapsed % self.zoom,
            first: self.first.wrapping_add(elapsed / self.zoom),
            ..*self
        })
    }

    /// The same row in the first or the second half of the page, 128 KiB on: a
    /// choice of the sprite engine in layer 1 and of the FM-R display register in
    /// layer 0. In a one-layer mode only the bytes of page 0 move, `consensus`
    /// \[3]\[4]. What a row shows past the end of the page is U-4744.
    #[must_use]
    pub const fn in_half(mut self, second: bool) -> Self {
        if second {
            match self.view {
                View::Whole => self.view = View::WholeSwapped,
                View::WholeSwapped => self.view = View::Whole,
                View::Page(_) => self.start = self.start.wrapping_add(PAGE_SIZE / 2),
            }
        }
        self
    }

    /// The same row with only some bits of a pixel of 16 colours. The others
    /// read as zero, so in the layer in front a pixel without a bit that shows
    /// is transparent, `consensus` \[3]\[4]. Other formats keep all bits.
    #[must_use]
    pub const fn with_planes(mut self, planes: u8) -> Self {
        self.planes = planes;
        self
    }

    /// Clocks of a pixel that passed before `clock`.
    #[must_use]
    pub const fn phase_at(&self, clock: u32) -> u32 {
        (clock - self.left + self.phase) % self.zoom
    }

    /// Number of pixels in the row. The first and the last may be cut.
    #[must_use]
    pub const fn count(&self) -> usize {
        (self.right - self.left + self.phase).div_ceil(self.zoom) as usize
    }

    /// Read the pixels of the row, from the left, as far as `pixels` goes.
    pub fn read(&self, vram: &[u8; VRAM_SIZE], pixels: &mut [u16]) {
        let count = self.count().min(pixels.len());
        let mut rest = &mut pixels[..count];
        let mut first = self.first & self.wrap;
        while !rest.is_empty() {
            let run = (self.wrap - first).saturating_add(1) as usize;
            let (part, after) = rest.split_at_mut(run.min(rest.len()));
            fetch(vram, self.view, self.format, self.start, first, part);
            rest = after;
            first = 0;
        }
        if self.format == Format::Four {
            for pixel in &mut pixels[..count] {
                *pixel &= u16::from(self.planes);
            }
        }
    }
}

#[cfg(test)]
mod tests;
