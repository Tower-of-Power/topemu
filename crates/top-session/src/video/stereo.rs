// SPDX-License-Identifier: MPL-2.0
//! Composition of two eyes into one picture (ADR-0063 §2.4). [`EyeHistory`]
//! pairs the alternate fields of shutter glasses. [`light`] takes both eyes
//! of a machine that shows them in one frame.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the Virtual Boy session is the first user")
)]
pub(crate) mod light;

use alloc::vec::Vec;
use top_core::sms::ShutterEye;

use super::{PIXEL_BYTES, RasterOrder, Surface};

/// An eye four fields back can still be paired with the current picture. A
/// picture of that age can also stand for the fields that a one-eye view
/// leaves out.
const MAX_EYE_AGE_FIELDS: u64 = 4;

#[derive(Clone, Copy)]
pub(crate) enum Anaglyph {
    RedBlue,
    RedCyan,
    GreenMagenta,
}

#[derive(Clone, Copy)]
pub(crate) enum EyeOrder {
    Normal,
    Swapped,
}

#[derive(Clone, Copy)]
pub(crate) enum Colour {
    Original,
    Half,
}

impl Anaglyph {
    /// Half-colour uses integer-rounded luma from [ITU-R BT.601-7 §2.5.1].
    ///
    /// [ITU-R BT.601-7 §2.5.1]: https://www.itu.int/rec/R-REC-BT.601-7-201103-I/en
    fn combine(self, left: u32, right: u32, colour: Colour) -> u32 {
        let (shift, right_mask) = match self {
            Self::RedBlue => (16, 0x0000_00ff),
            Self::RedCyan => (16, 0x0000_ffff),
            Self::GreenMagenta => (8, 0x00ff_00ff),
        };
        let left_channel = match colour {
            Colour::Original => (left >> shift) & 0xff,
            Colour::Half => {
                let red = (left >> 16) & 0xff;
                let green = (left >> 8) & 0xff;
                let blue = left & 0xff;
                (299 * red + 587 * green + 114 * blue + 500) / 1000
            }
        };
        (left_channel << shift) | (right & right_mask)
    }
}

// Surface exposes native-endian XRGB8888. Normalize to B, G, R, X
// for composition and reverse the conversion when writing back.
fn swap_on_big_endian(mut bytes: [u8; PIXEL_BYTES]) -> [u8; PIXEL_BYTES] {
    if cfg!(target_endian = "big") {
        bytes.reverse();
    }
    bytes
}

#[derive(Default)]
struct EyePicture {
    index: Option<u64>,
    pixels: Vec<u8>,
}

#[derive(Eq, PartialEq)]
enum Layout {
    Raster {
        width: usize,
        order: RasterOrder,
        crop: (usize, usize, usize, usize),
    },
    Packed(usize),
}

#[derive(Clone, Copy)]
pub(crate) enum Stereo {
    Anaglyph(Anaglyph),
    SideBySide,
}

/// Raw eye pictures on the current presentation timeline.
#[derive(Default)]
pub(crate) struct EyeHistory {
    layout: Option<Layout>,
    left: EyePicture,
    right: EyePicture,
    /// The last field handed to the host that the chosen eye sees.
    shown: Option<u64>,
}

impl EyeHistory {
    /// Start a new timeline: no pair, and no picture that the host can repeat.
    pub(crate) fn clear(&mut self) {
        self.forget_pair();
        self.forget_shown();
    }

    pub(crate) fn forget_pair(&mut self) {
        self.left.index = None;
        self.right.index = None;
    }

    pub(crate) fn forget_shown(&mut self) {
        self.shown = None;
    }

    /// Note that the host gets the picture of field `index`.
    pub(crate) fn note_shown(&mut self, index: u64) {
        self.shown = Some(index);
    }

    pub(crate) const fn has_shown(&self) -> bool {
        self.shown.is_some()
    }

    /// Whether the picture that the host holds is recent enough to stand for
    /// field `index`. A program can stay on one eye, or write the shutter's
    /// mirrored WRAM addresses for another reason; the picture must not freeze.
    pub(crate) fn can_repeat(&self, index: u64) -> bool {
        self.shown
            .and_then(|shown| index.checked_sub(shown))
            .is_some_and(|age| age <= MAX_EYE_AGE_FIELDS)
    }

    pub(crate) fn present(
        &mut self,
        surface: &mut Surface,
        index: u64,
        eye: ShutterEye,
        mode: Anaglyph,
        colour: Colour,
        eye_order: EyeOrder,
    ) {
        if self.remember_surface(surface, index, eye) {
            self.combine_anaglyph(&mut surface.pixels, mode, colour, eye_order);
        }
    }

    /// Compose an already cropped, tightly packed picture. Return whether a
    /// recent pair was available.
    pub(crate) fn present_packed(
        &mut self,
        pixels: &mut Vec<[u8; PIXEL_BYTES]>,
        width: usize,
        index: u64,
        eye: ShutterEye,
        mode: Stereo,
        order: EyeOrder,
    ) -> bool {
        if !self.remember(pixels.as_flattened(), Layout::Packed(width), index, eye) {
            return false;
        }
        match mode {
            Stereo::Anaglyph(mode) => {
                self.combine_anaglyph(pixels.as_flattened_mut(), mode, Colour::Original, order);
            }
            Stereo::SideBySide => {
                let (left, right) = self.ordered_eyes(order);
                pixels.resize(pixels.len() * 2, [0; PIXEL_BYTES]);
                let row_bytes = width * PIXEL_BYTES;
                for ((target, left), right) in pixels
                    .as_flattened_mut()
                    .chunks_exact_mut(2 * row_bytes)
                    .zip(left.chunks_exact(row_bytes))
                    .zip(right.chunks_exact(row_bytes))
                {
                    let (target_left, target_right) = target.split_at_mut(row_bytes);
                    target_left.copy_from_slice(left);
                    target_right.copy_from_slice(right);
                }
            }
        }
        true
    }

    fn ordered_eyes(&self, order: EyeOrder) -> (&[u8], &[u8]) {
        match order {
            EyeOrder::Normal => (&self.left.pixels, &self.right.pixels),
            EyeOrder::Swapped => (&self.right.pixels, &self.left.pixels),
        }
    }

    fn combine_anaglyph(&self, pixels: &mut [u8], mode: Anaglyph, colour: Colour, order: EyeOrder) {
        let (left, right) = self.ordered_eyes(order);
        for ((target, left), right) in pixels
            .chunks_exact_mut(PIXEL_BYTES)
            .zip(left.chunks_exact(PIXEL_BYTES))
            .zip(right.chunks_exact(PIXEL_BYTES))
        {
            let left = u32::from_le_bytes(swap_on_big_endian(left.try_into().unwrap()));
            let right = u32::from_le_bytes(swap_on_big_endian(right.try_into().unwrap()));
            target.copy_from_slice(&swap_on_big_endian(
                mode.combine(left, right, colour).to_le_bytes(),
            ));
        }
    }

    /// Hold one full-colour eye between its updates. Fall back to the raw
    /// picture when no recent pair exists: ordinary software can also write
    /// the shutter's mirrored WRAM addresses without supplying stereo video.
    pub(crate) fn present_monocular(&mut self, surface: &mut Surface, index: u64, eye: ShutterEye) {
        if self.remember_surface(surface, index, eye) && eye == ShutterEye::Right {
            surface.pixels[..self.left.pixels.len()].copy_from_slice(&self.left.pixels);
        }
    }

    fn remember_surface(&mut self, surface: &Surface, index: u64, eye: ShutterEye) -> bool {
        let layout = Layout::Raster {
            width: surface.width,
            order: surface.order,
            crop: surface.bounds(),
        };
        let len = surface.width * surface.order.height() * PIXEL_BYTES;
        self.remember(&surface.pixels[..len], layout, index, eye)
    }

    /// Save a raw field and report whether the opposite eye is recent.
    fn remember(&mut self, pixels: &[u8], layout: Layout, index: u64, eye: ShutterEye) -> bool {
        if self.layout.as_ref() != Some(&layout) {
            self.forget_pair();
            self.layout = Some(layout);
        }

        let (current, other) = match eye {
            ShutterEye::Left => (&mut self.left, &self.right),
            ShutterEye::Right => (&mut self.right, &self.left),
        };
        current.index = Some(index);
        current.pixels.clear();
        current.pixels.extend_from_slice(pixels);

        let Some(age) = other.index.and_then(|previous| index.checked_sub(previous)) else {
            return false;
        };
        age <= MAX_EYE_AGE_FIELDS && other.pixels.len() == pixels.len()
    }
}

#[cfg(test)]
mod tests {
    use super::{EyeHistory, EyeOrder, ShutterEye, Stereo};
    use alloc::vec;

    #[test]
    fn packed_stereo_swaps_eyes_and_expires_stale_pictures() {
        let mut history = EyeHistory::default();
        let left = [1, 2, 3, 0];
        let right = [4, 5, 6, 0];
        let mode = Stereo::SideBySide;
        let order = EyeOrder::Swapped;

        let mut pixels = vec![left; 2];
        assert!(!history.present_packed(&mut pixels, 1, 0, ShutterEye::Left, mode, order));
        let mut pixels = vec![right; 2];
        assert!(history.present_packed(&mut pixels, 1, 4, ShutterEye::Right, mode, order));
        assert_eq!(pixels, [right, left, right, left]);
        let mut pixels = vec![right; 2];
        assert!(!history.present_packed(&mut pixels, 1, 5, ShutterEye::Right, mode, order));
        assert_eq!(pixels, [right, right]);
    }
}
