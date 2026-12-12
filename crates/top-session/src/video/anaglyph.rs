// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use top_core::sms::ShutterEye;

use super::{PIXEL_BYTES, RasterOrder, Surface};

/// An eye four fields back can still be paired with the current picture.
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
struct Layout {
    width: usize,
    order: RasterOrder,
    crop: (usize, usize, usize, usize),
}

/// Raw eye pictures on the current presentation timeline.
#[derive(Default)]
pub(crate) struct EyeHistory {
    layout: Option<Layout>,
    left: EyePicture,
    right: EyePicture,
}

impl EyeHistory {
    pub(crate) fn clear(&mut self) {
        self.left.index = None;
        self.right.index = None;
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
        if !self.remember(surface, index, eye) {
            return;
        }

        for ((target, left), right) in surface.pixels[..self.left.pixels.len()]
            .chunks_exact_mut(PIXEL_BYTES)
            .zip(self.left.pixels.chunks_exact(PIXEL_BYTES))
            .zip(self.right.pixels.chunks_exact(PIXEL_BYTES))
        {
            let left = u32::from_le_bytes(swap_on_big_endian(left.try_into().unwrap()));
            let right = u32::from_le_bytes(swap_on_big_endian(right.try_into().unwrap()));
            let (left, right) = if matches!(eye_order, EyeOrder::Swapped) {
                (right, left)
            } else {
                (left, right)
            };
            target.copy_from_slice(&swap_on_big_endian(
                mode.combine(left, right, colour).to_le_bytes(),
            ));
        }
    }

    /// Hold one full-colour eye between its updates. Fall back to the raw
    /// picture when no recent pair exists: ordinary software can also write
    /// the shutter's mirrored WRAM addresses without supplying stereo video.
    pub(crate) fn present_monocular(&mut self, surface: &mut Surface, index: u64, eye: ShutterEye) {
        if self.remember(surface, index, eye) && eye == ShutterEye::Right {
            surface.pixels[..self.left.pixels.len()].copy_from_slice(&self.left.pixels);
        }
    }

    /// Save a raw field and report whether the opposite eye is recent.
    fn remember(&mut self, surface: &Surface, index: u64, eye: ShutterEye) -> bool {
        let layout = Layout {
            width: surface.width,
            order: surface.order,
            crop: surface.bounds(),
        };
        let len = layout.width * layout.order.height() * PIXEL_BYTES;
        if self.layout.as_ref() != Some(&layout) {
            self.clear();
            self.layout = Some(layout);
        }

        let pixels = &surface.pixels[..len];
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
        age <= MAX_EYE_AGE_FIELDS
    }
}
