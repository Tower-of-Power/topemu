// SPDX-License-Identifier: MPL-2.0

use super::{
    ImageOp, PixelEngine, READ_Z, TARGET, TEXTURE_BANK, TextureMemory, Work, display_address,
    memory_word,
};

#[derive(Clone, Copy)]
struct Rect {
    left: u16,
    top: u16,
    right: u16,
    bottom: u16,
}

impl Rect {
    fn from_words([left, top, right, bottom]: [u16; 4]) -> Option<Self> {
        let rect = Self {
            left: left & 0x01ff,
            top: top & 0x00ff,
            right: right & 0x01ff,
            bottom: bottom & 0x00ff,
        };
        (rect.left <= rect.right && rect.top <= rect.bottom).then_some(rect)
    }

    fn len(self) -> usize {
        usize::from(self.right - self.left + 1) * usize::from(self.bottom - self.top + 1)
    }

    fn pixels(self) -> impl Iterator<Item = (u16, u16)> {
        (self.top..=self.bottom).flat_map(move |y| (self.left..=self.right).map(move |x| (x, y)))
    }
}

impl PixelEngine {
    /// Handles the unframed payload of an image command. Read operations
    /// return one word through readback, independently of the write mask.
    /// An incomplete or inconsistent payload leaves the engine untouched.
    pub fn image(
        &mut self,
        op: ImageOp,
        words: &[u16],
        texture: &mut TextureMemory,
        readback: &mut u16,
    ) -> Work {
        match (op, words) {
            (ImageOp::Read | ImageOp::ReadTexture, &[x, y]) => {
                let x = x & 0x01ff;
                let y = y & 0x00ff;
                *readback = if op == ImageOp::ReadTexture {
                    texture.read(self.image_texel(x, y))
                } else {
                    display_address(x, y).map_or(0, |at| {
                        let memory = if self.state.regs[TARGET] & READ_Z != 0 {
                            &self.z
                        } else {
                            self.back()
                        };
                        memory_word(memory, at)
                    })
                };
                Work { cycles: 4 }
            }
            (ImageOp::Fill, &[l, t, r, b, color, depth]) => {
                let Some(rect) = Rect::from_words([l, t, r, b]) else {
                    return Work::default();
                };
                for (x, y) in rect.pixels() {
                    if let Some(at) = display_address(x, y) {
                        self.write_planes(at, color, Some(depth));
                    }
                }
                image_cost(rect)
            }
            (ImageOp::Put, &[depth, l, t, r, b, ref pixels @ ..]) => {
                self.put(ImageOp::Put, [l, t, r, b], pixels, depth, texture)
            }
            (ImageOp::PutTexture | ImageOp::PutWithDepth, &[l, t, r, b, ref pixels @ ..]) => {
                self.put(op, [l, t, r, b], pixels, 0, texture)
            }
            _ => Work::default(),
        }
    }

    fn image_texel(&self, x: u16, y: u16) -> u32 {
        (u32::from(self.state.regs[TEXTURE_BANK]) << 16) | (u32::from(y) << 8) | u32::from(x & 0xff)
    }

    fn put(
        &mut self,
        op: ImageOp,
        rect: [u16; 4],
        pixels: &[u16],
        depth: u16,
        texture: &mut TextureMemory,
    ) -> Work {
        let Some(rect) = Rect::from_words(rect) else {
            return Work::default();
        };
        let stride = if op == ImageOp::PutWithDepth { 2 } else { 1 };
        if pixels.len() != rect.len() * stride {
            return Work::default();
        }
        for ((x, y), values) in rect.pixels().zip(pixels.chunks_exact(stride)) {
            if op == ImageOp::PutTexture {
                texture.write(self.image_texel(x, y), self.display_to_texture(values[0]));
            } else if let Some(at) = display_address(x, y) {
                let z = values.get(1).copied().unwrap_or(depth);
                self.write_planes(at, values[0], Some(z));
            }
        }
        image_cost(rect)
    }
}

fn image_cost(rect: Rect) -> Work {
    Work {
        cycles: u32::try_from(rect.len()).unwrap_or_default() * 4,
    }
}
