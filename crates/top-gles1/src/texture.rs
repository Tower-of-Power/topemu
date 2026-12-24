// SPDX-License-Identifier: MPL-2.0
//! Texture objects: names, images, parameters and completeness (§3.6, §3.7.1 to §3.7.11).
//!
//! The binding of each unit is in the context; the objects are here. Saving them is part of the
//! machine's savestate, which does not exist yet.
//!
//! Images taken from the framebuffer are in [`copy`]. Not here: mipmap generation, which this
//! console does not have (crate header, rule 5).

pub mod copy;

use alloc::vec;
use alloc::vec::Vec;

use crate::atitc;
use crate::consts::{TEXTURE0, data_type, error, format, palette, tex_param, tex_param_name};
use crate::limits::{BUFFER_BYTES, MAX_TEXTURE_SIZE};
use crate::names::{self, Names};
use crate::parameter::Values;
use crate::state::{Context, TextureParams};

/// The only texture target.
pub const TEXTURE_2D: u32 = 0x0DE1;
/// Levels of a full chain from [`MAX_TEXTURE_SIZE`] down to one texel.
pub const LEVELS: usize = MAX_TEXTURE_SIZE.ilog2() as usize + 1;

/// Red, green, blue and alpha, each at the resolution of its image.
pub type Texel = [u8; 4];

/// One level of a texture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    /// The internal format as the program named it; a compressed one included.
    pub internal_format: u32,
    /// The base internal format, one of [`crate::consts::format`]. Luminance is held in red,
    /// green and blue alike. A component the format does not have is 0, or full for alpha.
    pub base: u32,
    /// Bits of each component: `value` stands for `value / (2^bits - 1)`.
    pub bits: [u8; 4],
    /// Rows from `t` = 0 upwards.
    pub texels: Vec<Texel>,
    /// Bytes of the image as it was given, for the memory limit.
    bytes: usize,
}

/// A rectangle that lies within an image.
struct Part {
    left: usize,
    bottom: usize,
    width: usize,
    height: usize,
}

impl Image {
    fn part(&self, offset: [i32; 2], size: [i32; 2]) -> Result<Part, u32> {
        let span = |axis: usize, limit: usize| {
            let [start, size] = [offset[axis], size[axis]].map(usize::try_from);
            match (start, size) {
                (Ok(start), Ok(size)) if start + size <= limit => Ok((start, size)),
                _ => Err(error::INVALID_VALUE),
            }
        };
        let (left, width) = span(0, self.width)?;
        let (bottom, height) = span(1, self.height)?;
        Ok(Part {
            left,
            bottom,
            width,
            height,
        })
    }

    /// Put texels of these bits into a part, at the resolution of the image.
    fn replace(&mut self, part: &Part, texels: &[Texel], bits: [u8; 4]) {
        for (row, texels) in texels.chunks(part.width.max(1)).enumerate() {
            let start = (part.bottom + row) * self.width + part.left;
            for (slot, texel) in self.texels[start..].iter_mut().zip(texels) {
                *slot = core::array::from_fn(|i| resize(texel[i], bits[i], self.bits[i]));
            }
        }
    }
}

/// One texture object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Texture {
    pub params: TextureParams,
    /// [`LEVELS`] entries. `None` is the null image.
    pub levels: Vec<Option<Image>>,
}

/// The pixels of `glTexImage2D` and `glTexSubImage2D`.
#[derive(Clone, Copy, Debug)]
pub struct Pixels<'a> {
    pub level: i32,
    pub width: i32,
    pub height: i32,
    pub format: u32,
    /// The `type` argument.
    pub kind: u32,
    /// [`Context::unpacked_length`] bytes, or `None` for a null pointer. Missing bytes read
    /// as zero.
    pub data: Option<&'a [u8]>,
}

/// The arguments of `glCompressedTexImage2D` and `glCompressedTexSubImage2D`.
#[derive(Clone, Copy, Debug)]
pub struct Compressed<'a> {
    pub level: i32,
    pub width: i32,
    pub height: i32,
    pub format: u32,
    /// The whole image; its length is `imageSize`.
    pub data: &'a [u8],
}

/// How one pixel is stored.
#[derive(Clone, Copy)]
pub(crate) struct Layout {
    /// Bytes of a pixel.
    bytes: usize,
    bits: [u8; 4],
}

/// Bits when every component has an octet.
const OCTETS: [u8; 4] = [8; 4];

/// The layout of a valid pair of format and type (table 3.4).
pub(crate) fn layout(format: u32, kind: u32) -> Result<Layout, u32> {
    let octets = match format {
        format::ALPHA | format::LUMINANCE => 1,
        format::LUMINANCE_ALPHA => 2,
        format::RGB => 3,
        format::RGBA => 4,
        _ => return Err(error::INVALID_ENUM),
    };
    // A packed type goes with one format only (table 3.5).
    let (partner, bits) = match kind {
        data_type::UNSIGNED_BYTE => {
            return Ok(Layout {
                bytes: octets,
                bits: OCTETS,
            });
        }
        data_type::UNSIGNED_SHORT_5_6_5 => (format::RGB, [5, 6, 5, 8]),
        data_type::UNSIGNED_SHORT_4_4_4_4 => (format::RGBA, [4; 4]),
        data_type::UNSIGNED_SHORT_5_5_5_1 => (format::RGBA, [5, 5, 5, 1]),
        _ => return Err(error::INVALID_ENUM),
    };
    if format == partner {
        Ok(Layout { bytes: 2, bits })
    } else {
        Err(error::INVALID_OPERATION)
    }
}

/// One pixel of a valid pair of format and type.
fn unpack(format: u32, kind: u32, pixel: &[u8]) -> Texel {
    let at = |i: usize| pixel.get(i).copied().unwrap_or(0);
    let word = u16::from_le_bytes([at(0), at(1)]);
    // `width` bits of the word from `shift` up. They fit an octet.
    let field = |shift: u32, width: u32| ((word >> shift) & ((1 << width) - 1)).to_le_bytes()[0];
    match (kind, format) {
        (data_type::UNSIGNED_SHORT_5_6_5, _) => [field(11, 5), field(5, 6), field(0, 5), 0xFF],
        (data_type::UNSIGNED_SHORT_4_4_4_4, _) => {
            [field(12, 4), field(8, 4), field(4, 4), field(0, 4)]
        }
        (data_type::UNSIGNED_SHORT_5_5_5_1, _) => {
            [field(11, 5), field(6, 5), field(1, 5), field(0, 1)]
        }
        (_, format::ALPHA) => [0, 0, 0, at(0)],
        (_, format::LUMINANCE) => [at(0), at(0), at(0), 0xFF],
        (_, format::LUMINANCE_ALPHA) => [at(0), at(0), at(0), at(1)],
        (_, format::RGB) => [at(0), at(1), at(2), 0xFF],
        _ => [at(0), at(1), at(2), at(3)],
    }
}

/// `value` of `from` bits at a resolution of `to` bits, rounded to nearest (§3.7.1).
pub(crate) fn resize(value: u8, from: u8, to: u8) -> u8 {
    if from == to {
        return value;
    }
    let [from, to] = [from, to].map(|bits| (1_u32 << bits) - 1);
    let value = (2 * u32::from(value) * to + from) / (2 * from);
    u8::try_from(value).unwrap_or(u8::MAX)
}

/// Bytes from one row to the next (equation 3.11): the row's own, filled up to the alignment.
pub(crate) fn row_stride(row: usize, alignment: u8) -> usize {
    row.next_multiple_of(usize::from(alignment.max(1)))
}

/// Width and height as sizes. They are zero or powers of two, and the level has room for them.
fn dimensions(level: usize, width: i32, height: i32) -> Result<(usize, usize), u32> {
    let limit = MAX_TEXTURE_SIZE as usize >> level;
    let check = |size: i32| match usize::try_from(size) {
        Ok(size) if size <= limit && (size == 0 || size.is_power_of_two()) => Ok(size),
        _ => Err(error::INVALID_VALUE),
    };
    Ok((check(width)?, check(height)?))
}

fn level_index(level: i32) -> Result<usize, u32> {
    match usize::try_from(level) {
        Ok(level) if level < LEVELS => Ok(level),
        _ => Err(error::INVALID_VALUE),
    }
}

/// The size of level `level` of a chain (§3.7.7).
fn reduced(size: usize, level: usize) -> usize {
    (size >> level).max(1)
}

/// A paletted format (table 3.11): bits of an index, then format and type of the entries.
fn palette_entry(internal: u32) -> Option<(usize, u32, u32)> {
    let (index_bits, entry) = match internal {
        palette::PALETTE4_RGB8..=palette::PALETTE4_RGB5_A1 => (4, internal),
        palette::PALETTE8_RGB8..=palette::PALETTE8_RGB5_A1 => (
            8,
            internal - palette::PALETTE8_RGB8 + palette::PALETTE4_RGB8,
        ),
        _ => return None,
    };
    let (format, kind) = match entry {
        palette::PALETTE4_RGB8 => (format::RGB, data_type::UNSIGNED_BYTE),
        palette::PALETTE4_RGBA8 => (format::RGBA, data_type::UNSIGNED_BYTE),
        palette::PALETTE4_R5_G6_B5 => (format::RGB, data_type::UNSIGNED_SHORT_5_6_5),
        palette::PALETTE4_RGBA4 => (format::RGBA, data_type::UNSIGNED_SHORT_4_4_4_4),
        _ => (format::RGBA, data_type::UNSIGNED_SHORT_5_5_5_1),
    };
    Some((index_bits, format, kind))
}

/// All levels of a paletted texture (§3.7.4). `level` is zero or the negated number of
/// reduced levels.
fn paletted(
    image: &Compressed,
    (index_bits, base, kind): (usize, u32, u32),
) -> Result<Vec<Option<Image>>, u32> {
    let last = level_index(image.level.checked_neg().ok_or(error::INVALID_VALUE)?)?;
    let (width, height) = dimensions(0, image.width, image.height)?;
    // There is nothing below one texel. The null texture has no levels at all.
    if last > width.max(height).max(1).ilog2() as usize {
        return Err(error::INVALID_VALUE);
    }
    let Layout { bytes, bits } = layout(base, kind)?;
    let (entries, mut rest) = image
        .data
        .split_at_checked(bytes << index_bits)
        .ok_or(error::INVALID_VALUE)?;
    let entries: Vec<Texel> = entries
        .chunks(bytes)
        .map(|entry| unpack(base, kind, entry))
        .collect();
    let mut levels = Vec::with_capacity(last + 1);
    for level in 0..=last {
        if width == 0 || height == 0 {
            levels.push(None);
            continue;
        }
        let (width, height) = (reduced(width, level), reduced(height, level));
        let count = width * height;
        let (indices, after) = rest
            .split_at_checked((count * index_bits).div_ceil(8))
            .ok_or(error::INVALID_VALUE)?;
        rest = after;
        let index = |i: usize| match index_bits {
            // The first texel is in the upper half.
            4 if i % 2 == 0 => indices[i / 2] >> 4,
            4 => indices[i / 2] & 0xF,
            _ => indices[i],
        };
        levels.push(Some(Image {
            width,
            height,
            internal_format: image.format,
            base,
            bits,
            texels: (0..count).map(|i| entries[usize::from(index(i))]).collect(),
            bytes: indices.len(),
        }));
    }
    if rest.is_empty() {
        Ok(levels)
    } else {
        Err(error::INVALID_VALUE)
    }
}

/// One level in the vendor's block format.
fn blocks(image: &Compressed, format: atitc::Format) -> Result<Option<Image>, u32> {
    let level = level_index(image.level)?;
    let (width, height) = dimensions(level, image.width, image.height)?;
    if format.image_bytes(width, height) != Some(image.data.len()) {
        return Err(error::INVALID_VALUE);
    }
    if width == 0 || height == 0 {
        return Ok(None);
    }
    let mut texels = vec![[0; 4]; width * height];
    let across = width.div_ceil(4);
    for (n, block) in image.data.chunks(format.block_bytes()).enumerate() {
        let decoded = atitc::decode_block(format, block).ok_or(error::INVALID_VALUE)?;
        let (left, bottom) = (n % across * 4, n / across * 4);
        for (i, texel) in decoded.into_iter().enumerate() {
            // Blocks of a small level reach beyond it.
            let (x, y) = (left + i % 4, bottom + i / 4);
            if x < width && y < height {
                texels[y * width + x] = texel;
            }
        }
    }
    Ok(Some(Image {
        width,
        height,
        internal_format: image.format,
        base: match format {
            atitc::Format::Rgb => format::RGB,
            _ => format::RGBA,
        },
        bits: OCTETS,
        texels,
        bytes: image.data.len(),
    }))
}

fn is_compressed(internal: u32) -> bool {
    atitc::Format::from_enumerant(internal).is_some() || palette_entry(internal).is_some()
}

impl Texture {
    fn new() -> Self {
        Self {
            params: TextureParams::initial(),
            levels: vec![None; LEVELS],
        }
    }

    /// The image of level 0, which a texture needs to have any effect.
    #[must_use]
    pub fn base(&self) -> Option<&Image> {
        self.levels.first()?.as_ref()
    }

    /// The last level of the full chain, `q` in §3.7.7.
    #[must_use]
    pub fn last_level(&self) -> usize {
        self.base()
            .map_or(0, |base| base.width.max(base.height).ilog2() as usize)
    }

    /// Whether the minification filter reads mipmaps.
    #[must_use]
    pub const fn uses_mipmaps(&self) -> bool {
        !matches!(
            self.params.min_filter,
            tex_param::NEAREST | tex_param::LINEAR
        )
    }

    /// Every level of the chain is there, with its size and one internal format (§3.7.9).
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.base().is_some_and(|base| {
            (0..=self.last_level()).all(|level| {
                self.levels[level].as_ref().is_some_and(|image| {
                    image.internal_format == base.internal_format
                        && image.width == reduced(base.width, level)
                        && image.height == reduced(base.height, level)
                })
            })
        })
    }

    /// Whether texturing with this object does anything (§3.7.1, §3.7.9).
    #[must_use]
    pub fn is_usable(&self) -> bool {
        if self.uses_mipmaps() {
            self.is_complete()
        } else {
            self.base().is_some()
        }
    }

    fn bytes(&self) -> usize {
        self.levels.iter().flatten().map(|image| image.bytes).sum()
    }
}

/// All texture objects of a context.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Textures {
    /// The object called zero, which is always there.
    default: Texture,
    names: Names<Texture>,
}

impl Default for Textures {
    fn default() -> Self {
        Self {
            default: Texture::new(),
            names: Names::new(),
        }
    }
}

/// The unit that `glActiveTexture` chose.
fn active_unit(context: &Context) -> usize {
    // The setter admits only existing units.
    (context.misc.active_texture - TEXTURE0) as usize
}

fn check_target(target: u32) -> Result<(), u32> {
    if target == TEXTURE_2D {
        Ok(())
    } else {
        Err(error::INVALID_ENUM)
    }
}

fn record(context: &mut Context, outcome: Result<(), u32>) {
    if let Err(code) = outcome {
        context.record_error(code);
    }
}

impl Textures {
    /// The object called `name`; zero is the default one.
    #[must_use]
    pub fn get(&self, name: u32) -> Option<&Texture> {
        if name == 0 {
            Some(&self.default)
        } else {
            self.names.get(&name)?.as_ref()
        }
    }

    /// `glGenTextures`.
    pub fn generate(&mut self, names: &mut [u32]) {
        names::generate(&mut self.names, names);
    }

    /// `glIsTexture`.
    #[must_use]
    pub fn is_texture(&self, name: u32) -> bool {
        name != 0 && self.get(name).is_some()
    }

    /// `glDeleteTextures`. Unknown names and zero are ignored, and units bound to a deleted
    /// object go back to zero.
    pub fn delete(&mut self, context: &mut Context, names: &[u32]) {
        for name in names {
            if self.names.remove(name).is_none() {
                continue;
            }
            for unit in &mut context.units {
                if unit.binding == *name {
                    unit.binding = 0;
                }
            }
        }
    }

    /// `glBindTexture`, for the active unit. Binding an unused name creates its object.
    pub fn bind(&mut self, context: &mut Context, target: u32, name: u32) {
        if let Err(code) = check_target(target) {
            return context.record_error(code);
        }
        context.units[active_unit(context)].binding = name;
        if name != 0 {
            let slot = self.names.entry(name).or_default();
            slot.get_or_insert_with(Texture::new);
        }
    }

    /// The object bound to the active unit.
    fn bound(&mut self, context: &Context) -> &mut Texture {
        let name = context.units[active_unit(context)].binding;
        // Every bound name has an object, because deleting it breaks the binding.
        self.names
            .get_mut(&name)
            .and_then(Option::as_mut)
            .unwrap_or(&mut self.default)
    }

    /// Put `levels` into the bound object, from level `first` on, when the memory limit allows
    /// it (crate header, rule 23).
    fn store(
        &mut self,
        context: &Context,
        first: usize,
        levels: Vec<Option<Image>>,
    ) -> Result<(), u32> {
        let named = self.names.values().flatten().map(Texture::bytes);
        let held = self.default.bytes() + named.sum::<usize>();
        let bytes = |images: &[Option<Image>]| -> usize {
            images.iter().flatten().map(|image| image.bytes).sum()
        };
        let slots = self
            .bound(context)
            .levels
            .get_mut(first..first + levels.len())
            .ok_or(error::INVALID_VALUE)?;
        if held - bytes(slots) + bytes(&levels) > BUFFER_BYTES {
            return Err(error::OUT_OF_MEMORY);
        }
        for (slot, level) in slots.iter_mut().zip(levels) {
            *slot = level;
        }
        Ok(())
    }

    /// `glTexImage2D`.
    pub fn image(
        &mut self,
        context: &mut Context,
        target: u32,
        internal_format: u32,
        border: i32,
        pixels: &Pixels,
    ) {
        let outcome = self.set_image(context, target, internal_format, border, pixels);
        record(context, outcome);
    }

    fn set_image(
        &mut self,
        context: &Context,
        target: u32,
        internal_format: u32,
        border: i32,
        pixels: &Pixels,
    ) -> Result<(), u32> {
        check_target(target)?;
        if !(format::ALPHA..=format::LUMINANCE_ALPHA).contains(&internal_format) || border != 0 {
            return Err(error::INVALID_VALUE);
        }
        let Layout { bytes, bits } = layout(pixels.format, pixels.kind)?;
        if internal_format != pixels.format {
            return Err(error::INVALID_OPERATION);
        }
        let level = level_index(pixels.level)?;
        let (width, height) = dimensions(level, pixels.width, pixels.height)?;
        let image = (width > 0 && height > 0).then(|| Image {
            width,
            height,
            internal_format,
            base: internal_format,
            bits,
            texels: context.unpack_rows(pixels, bytes, width, height),
            bytes: width * height * bytes,
        });
        self.store(context, level, vec![image])
    }

    /// `glTexSubImage2D`: replace the pixels from `offset` on.
    pub fn sub_image(
        &mut self,
        context: &mut Context,
        target: u32,
        offset: [i32; 2],
        pixels: &Pixels,
    ) {
        let outcome = self.set_sub_image(context, target, offset, pixels);
        record(context, outcome);
    }

    fn set_sub_image(
        &mut self,
        context: &Context,
        target: u32,
        offset: [i32; 2],
        pixels: &Pixels,
    ) -> Result<(), u32> {
        check_target(target)?;
        let Layout { bytes, bits } = layout(pixels.format, pixels.kind)?;
        let level = level_index(pixels.level)?;
        let image = self.bound(context).levels[level]
            .as_mut()
            .ok_or(error::INVALID_OPERATION)?;
        // A compressed image has a format of its own, so it never matches.
        if image.internal_format != pixels.format {
            return Err(error::INVALID_OPERATION);
        }
        let part = image.part(offset, [pixels.width, pixels.height])?;
        let texels = context.unpack_rows(pixels, bytes, part.width, part.height);
        image.replace(&part, &texels, bits);
        Ok(())
    }

    /// `glCompressedTexImage2D`.
    pub fn compressed_image(
        &mut self,
        context: &mut Context,
        target: u32,
        border: i32,
        image: &Compressed,
    ) {
        let outcome = self.set_compressed_image(context, target, border, image);
        record(context, outcome);
    }

    fn set_compressed_image(
        &mut self,
        context: &Context,
        target: u32,
        border: i32,
        image: &Compressed,
    ) -> Result<(), u32> {
        check_target(target)?;
        let (first, levels) = if let Some(entry) = palette_entry(image.format) {
            (0, paletted(image, entry)?)
        } else if let Some(format) = atitc::Format::from_enumerant(image.format) {
            let level = blocks(image, format)?;
            (level_index(image.level)?, vec![level])
        } else {
            return Err(error::INVALID_ENUM);
        };
        if border != 0 {
            return Err(error::INVALID_VALUE);
        }
        self.store(context, first, levels)
    }

    /// `glCompressedTexSubImage2D`. Only a whole image of the vendor's formats can be replaced
    /// (§3.7.3, §3.7.4).
    pub fn compressed_sub_image(
        &mut self,
        context: &mut Context,
        target: u32,
        offset: [i32; 2],
        image: &Compressed,
    ) {
        let outcome = self.set_compressed_sub_image(context, target, offset, image);
        record(context, outcome);
    }

    fn set_compressed_sub_image(
        &mut self,
        context: &Context,
        target: u32,
        offset: [i32; 2],
        image: &Compressed,
    ) -> Result<(), u32> {
        check_target(target)?;
        if !is_compressed(image.format) {
            return Err(error::INVALID_ENUM);
        }
        let format = atitc::Format::from_enumerant(image.format).ok_or(error::INVALID_OPERATION)?;
        let level = level_index(image.level)?;
        let old = self.bound(context).levels[level]
            .as_mut()
            .ok_or(error::INVALID_OPERATION)?;
        let size = [image.width, image.height].map(usize::try_from);
        if old.internal_format != image.format
            || offset != [0, 0]
            || size != [Ok(old.width), Ok(old.height)]
        {
            return Err(error::INVALID_OPERATION);
        }
        if let Some(new) = blocks(image, format)? {
            *old = new;
        }
        Ok(())
    }

    /// `glTexParameter` in all its forms. Mipmap generation is not a parameter of this console
    /// (crate header, rule 5).
    pub fn parameter(&mut self, context: &mut Context, target: u32, name: u32, values: Values) {
        let outcome = self.set_parameter(context, target, name, values);
        record(context, outcome);
    }

    fn set_parameter(
        &mut self,
        context: &Context,
        target: u32,
        name: u32,
        values: Values,
    ) -> Result<(), u32> {
        const MIPMAPS: core::ops::RangeInclusive<u32> =
            tex_param::NEAREST_MIPMAP_NEAREST..=tex_param::LINEAR_MIPMAP_LINEAR;
        check_target(target)?;
        if name == tex_param_name::CROP_RECT_OES {
            let crop = values.integers().ok_or(error::INVALID_ENUM)?;
            self.bound(context).params.crop = crop;
            return Ok(());
        }
        let value = values.enumerant().ok_or(error::INVALID_ENUM)?;
        let is_filter = matches!(value, tex_param::NEAREST | tex_param::LINEAR);
        let is_wrap = matches!(value, tex_param::REPEAT | tex_param::CLAMP_TO_EDGE);
        let params = &mut self.bound(context).params;
        let (slot, valid) = match name {
            tex_param_name::MIN_FILTER => (
                &mut params.min_filter,
                is_filter || MIPMAPS.contains(&value),
            ),
            tex_param_name::MAG_FILTER => (&mut params.mag_filter, is_filter),
            tex_param_name::WRAP_S => (&mut params.wrap_s, is_wrap),
            tex_param_name::WRAP_T => (&mut params.wrap_t, is_wrap),
            _ => return Err(error::INVALID_ENUM),
        };
        if !valid {
            return Err(error::INVALID_ENUM);
        }
        *slot = value;
        Ok(())
    }
}

impl Context {
    /// How many bytes `glTexImage2D` and `glTexSubImage2D` read for an image, under the current
    /// unpack alignment. `None` when the arguments are not valid; the command then reads
    /// nothing.
    #[must_use]
    pub fn unpacked_length(
        &self,
        format: u32,
        kind: u32,
        width: i32,
        height: i32,
    ) -> Option<usize> {
        let layout = layout(format, kind).ok()?;
        let [width, height] = [width, height].map(|size| usize::try_from(size).ok());
        let (width, height) = (width?, height?);
        if width == 0 || height == 0 {
            return Some(0);
        }
        // The last row is not filled up.
        let row = width.checked_mul(layout.bytes)?;
        let stride = row_stride(row, self.misc.unpack_alignment);
        stride.checked_mul(height - 1)?.checked_add(row)
    }

    /// The texels of an image whose arguments have been checked.
    fn unpack_rows(
        &self,
        pixels: &Pixels,
        bytes: usize,
        width: usize,
        height: usize,
    ) -> Vec<Texel> {
        let stride = row_stride(width * bytes, self.misc.unpack_alignment);
        let data = pixels.data.unwrap_or(&[]);
        (0..width * height)
            .map(|n| {
                let start = n / width * stride + n % width * bytes;
                let pixel = data.get(start..).unwrap_or(&[]);
                let pixel = &pixel[..pixel.len().min(bytes)];
                unpack(pixels.format, pixels.kind, pixel)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
