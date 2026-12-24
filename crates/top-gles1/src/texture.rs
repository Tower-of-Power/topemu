// SPDX-License-Identifier: MPL-2.0
//! Texture objects: names, images, parameters and completeness (§3.6, §3.7.1 to §3.7.11).
//!
//! The binding of each unit is in the context; the objects are here, decoded for drawing. Their
//! images are in the memory of the driver ([`crate::heap`]) in the format they were given in.
//!
//! Images taken from the framebuffer are in [`copy`]. Not here: mipmap generation, which this
//! console does not have (crate header, rule 5).

pub mod copy;

use alloc::collections::btree_map::Entry as Place;
use alloc::vec;
use alloc::vec::Vec;

use top_state::StateError;

use crate::atitc;
use crate::consts::{TEXTURE0, data_type, error, format, palette, tex_param, tex_param_name};
use crate::heap::{Full, Heap, Kind, Record, Table};
use crate::limits::MAX_TEXTURE_SIZE;
use crate::names::{self, Entry, Names};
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
    /// How a texel is stored: a value of [`data_type`], [`COPIED_LUMINANCE`] or, for blocks, 0.
    kind: u32,
    /// Where the image is in the memory of the driver.
    slot: usize,
}

/// The [`Image::kind`] of a luminance copied from the framebuffer: one byte with the 5 bits of
/// red.
const COPIED_LUMINANCE: u32 = 1;

/// A rectangle that lies within an image.
struct Part {
    left: usize,
    bottom: usize,
    width: usize,
    height: usize,
}

/// An image and the bytes to store it as. Its slot is not known yet.
struct Level {
    image: Image,
    bytes: Vec<u8>,
}

/// The base format of a stored image and the layout of its texels, `None` for blocks. Fails for
/// formats that no command leaves behind.
fn stored(internal: u32, kind: u32) -> Option<(u32, Option<Layout>)> {
    if let Some(format) = atitc::Format::from_enumerant(internal) {
        return (kind == 0).then_some((block_base(format), None));
    }
    let base = match palette_entry(internal) {
        Some((_, base, entry)) if entry == kind => base,
        Some(_) => return None,
        None => internal,
    };
    let layout = if (base, kind) == (format::LUMINANCE, COPIED_LUMINANCE) {
        Layout {
            bytes: 1,
            bits: [5, 5, 5, 8],
        }
    } else {
        layout(base, kind).ok()?
    };
    Some((base, Some(layout)))
}

impl Image {
    fn record(&self, name: u32, level: u16, len: usize) -> Record {
        let edge = |size: usize| u32::try_from(size).unwrap_or(u32::MAX);
        Record {
            kind: Kind::Image,
            level,
            name,
            at: 0,
            len: edge(len),
            info: [
                self.internal_format,
                self.kind,
                edge(self.width),
                edge(self.height),
                0,
                0,
                0,
                0,
            ],
        }
    }

    /// Texels as the bytes they are stored as.
    fn encode(&self, texels: &[Texel]) -> Vec<u8> {
        let Some((_, Some(layout))) = stored(self.internal_format, self.kind) else {
            return Vec::new();
        };
        let pixel = |texel| pack(self.base, self.kind, texel);
        let pixels = texels.iter().map(|texel| pixel(*texel));
        pixels
            .flat_map(|pixel| pixel.into_iter().take(layout.bytes))
            .collect()
    }

    /// The image that a record describes, without its texels.
    fn load(slot: usize, record: &Record) -> Option<Self> {
        let [internal_format, kind, width, height, ..] = record.info;
        let (base, layout) = stored(internal_format, kind)?;
        let [Ok(columns), Ok(rows)] = [width, height].map(i32::try_from) else {
            return None;
        };
        let (width, height) = dimensions(record.level.into(), columns, rows).ok()?;
        if width == 0 || height == 0 {
            return None;
        }
        let len = match layout {
            Some(layout) => width * height * layout.bytes,
            None => atitc::Format::from_enumerant(internal_format)?.image_bytes(width, height)?,
        };
        let image = Self {
            width,
            height,
            internal_format,
            base,
            bits: layout.map_or(OCTETS, |layout| layout.bits),
            texels: Vec::new(),
            kind,
            slot,
        };
        let same = image.record(record.name, record.level, len);
        (same == Record { at: 0, ..*record }).then_some(image)
    }

    /// Decode the texels from the bytes they are stored as. All bytes mean something.
    fn decode(&mut self, data: &[u8]) {
        let texels = if let Some(format) = atitc::Format::from_enumerant(self.internal_format) {
            decode_blocks(format, data, self.width, self.height)
        } else {
            let layout = stored(self.internal_format, self.kind).and_then(|(_, layout)| layout);
            layout.map(|layout| {
                let texel = |pixel: &[u8]| match self.kind {
                    COPIED_LUMINANCE => unpack(self.base, self.kind, &[pixel[0] & 0x1F]),
                    _ => unpack(self.base, self.kind, pixel),
                };
                data.chunks(layout.bytes).map(texel).collect()
            })
        };
        // There is no other length: the record was checked.
        self.texels = texels.unwrap_or_default();
    }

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
    fn replace(&mut self, heap: &mut Heap, part: &Part, texels: &[Texel], bits: [u8; 4]) {
        for (row, texels) in texels.chunks(part.width.max(1)).enumerate() {
            let start = (part.bottom + row) * self.width + part.left;
            for (slot, texel) in self.texels[start..].iter_mut().zip(texels) {
                *slot = core::array::from_fn(|i| resize(texel[i], bits[i], self.bits[i]));
            }
            let row = self.encode(&self.texels[start..start + texels.len()]);
            // All texels have the same number of bytes.
            heap.store(self.slot, start * (row.len() / texels.len()), &row);
        }
    }
}

/// The object called `name` as the memory of the driver has it.
fn texture_record(name: u32, params: &TextureParams) -> Record {
    Record {
        kind: Kind::Texture,
        name,
        info: params_info(params),
        ..Record::default()
    }
}

fn params_info(params: &TextureParams) -> [u32; 8] {
    let [left, bottom, width, height] = params.crop.map(|n| u32::from_le_bytes(n.to_le_bytes()));
    [
        params.min_filter,
        params.mag_filter,
        params.wrap_s,
        params.wrap_t,
        left,
        bottom,
        width,
        height,
    ]
}

/// The parameters of a record, if they are ones that `glTexParameter` stores.
fn load_params(info: [u32; 8]) -> Option<TextureParams> {
    let [min_filter, mag_filter, wrap_s, wrap_t, crop @ ..] = info;
    let good = [
        (tex_param_name::MIN_FILTER, min_filter),
        (tex_param_name::MAG_FILTER, mag_filter),
        (tex_param_name::WRAP_S, wrap_s),
        (tex_param_name::WRAP_T, wrap_t),
    ]
    .iter()
    .all(|&(name, value)| takes(name, value) == Some(true));
    good.then(|| TextureParams {
        min_filter,
        mag_filter,
        wrap_s,
        wrap_t,
        crop: crop.map(|n| i32::from_le_bytes(n.to_le_bytes())),
        ..TextureParams::initial()
    })
}

/// Whether a parameter takes a value, or `None` when there is no such parameter.
fn takes(name: u32, value: u32) -> Option<bool> {
    let filter = matches!(value, tex_param::NEAREST | tex_param::LINEAR);
    let mipmaps = tex_param::NEAREST_MIPMAP_NEAREST..=tex_param::LINEAR_MIPMAP_LINEAR;
    match name {
        tex_param_name::MIN_FILTER => Some(filter || mipmaps.contains(&value)),
        tex_param_name::MAG_FILTER => Some(filter),
        tex_param_name::WRAP_S | tex_param_name::WRAP_T => Some(matches!(
            value,
            tex_param::REPEAT | tex_param::CLAMP_TO_EDGE
        )),
        _ => None,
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

/// The bytes of a texel, the first ones of four: the inverse of [`unpack`].
fn pack(format: u32, kind: u32, texel: Texel) -> [u8; 4] {
    let [red, green, blue, alpha] = texel;
    let [r, g, b, a] = texel.map(u16::from);
    let word = |word: u16| {
        let [low, high] = word.to_le_bytes();
        [low, high, 0, 0]
    };
    match (kind, format) {
        (data_type::UNSIGNED_SHORT_5_6_5, _) => word((r << 11) + (g << 5) + b),
        (data_type::UNSIGNED_SHORT_4_4_4_4, _) => word((r << 12) + (g << 8) + (b << 4) + a),
        (data_type::UNSIGNED_SHORT_5_5_5_1, _) => word((r << 11) + (g << 6) + (b << 1) + a),
        (_, format::ALPHA) => [alpha, 0, 0, 0],
        (_, format::LUMINANCE_ALPHA) => [red, alpha, 0, 0],
        // Of one byte or of three, a pixel ends before the rest.
        _ => [red, green, blue, alpha],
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
) -> Result<Vec<Option<Level>>, u32> {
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
        levels.push(Some(Level::new(Image {
            width,
            height,
            internal_format: image.format,
            base,
            bits,
            texels: (0..count).map(|i| entries[usize::from(index(i))]).collect(),
            kind,
            slot: 0,
        })));
    }
    if rest.is_empty() {
        Ok(levels)
    } else {
        Err(error::INVALID_VALUE)
    }
}

impl Level {
    /// An image that is stored texel by texel.
    fn new(image: Image) -> Self {
        let bytes = image.encode(&image.texels);
        Self { image, bytes }
    }
}

const fn block_base(format: atitc::Format) -> u32 {
    match format {
        atitc::Format::Rgb => format::RGB,
        _ => format::RGBA,
    }
}

/// The texels of an image in the vendor's block format, if `data` is as long as it has to be.
fn decode_blocks(
    format: atitc::Format,
    data: &[u8],
    width: usize,
    height: usize,
) -> Option<Vec<Texel>> {
    if format.image_bytes(width, height) != Some(data.len()) {
        return None;
    }
    let mut texels = vec![[0; 4]; width * height];
    let across = width.div_ceil(4);
    for (n, block) in data.chunks(format.block_bytes()).enumerate() {
        let decoded = atitc::decode_block(format, block)?;
        let (left, bottom) = (n % across * 4, n / across * 4);
        for (i, texel) in decoded.into_iter().enumerate() {
            // Blocks of a small level reach beyond it.
            let (x, y) = (left + i % 4, bottom + i / 4);
            if x < width && y < height {
                texels[y * width + x] = texel;
            }
        }
    }
    Some(texels)
}

/// One level in the vendor's block format.
fn blocks(image: &Compressed, format: atitc::Format) -> Result<Option<Level>, u32> {
    let level = level_index(image.level)?;
    let (width, height) = dimensions(level, image.width, image.height)?;
    let texels = decode_blocks(format, image.data, width, height).ok_or(error::INVALID_VALUE)?;
    if width == 0 || height == 0 {
        return Ok(None);
    }
    let decoded = Image {
        width,
        height,
        internal_format: image.format,
        base: block_base(format),
        bits: OCTETS,
        texels,
        kind: 0,
        slot: 0,
    };
    Ok(Some(Level {
        image: decoded,
        bytes: image.data.to_vec(),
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
}

/// All texture objects of a context.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Textures {
    /// The object called zero, which is always there.
    default: Texture,
    default_slot: usize,
    names: Names<Texture>,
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
    /// The object called zero alone, in a memory that has room for its record.
    pub(crate) fn new(heap: &mut Heap) -> Self {
        let default = Texture::new();
        let slot = heap.insert(texture_record(0, &default.params));
        Self {
            default,
            // Without objects there is a free slot.
            default_slot: slot.unwrap_or(0),
            names: Names::new(),
        }
    }

    /// The objects that a table describes, without the texels of their images.
    pub(crate) fn load(table: Table) -> Result<Self, StateError> {
        const WRONG: StateError = StateError::InvalidScalar;
        let mut names: Names<Texture> = Names::new();
        for (slot, record) in table.records() {
            let object = match record.kind {
                Kind::TextureName if record.name != 0 => None,
                Kind::Texture => Some(Texture {
                    params: load_params(record.info).ok_or(WRONG)?,
                    ..Texture::new()
                }),
                Kind::TextureName => return Err(WRONG),
                _ => continue,
            };
            let same = match &object {
                Some(texture) => texture_record(record.name, &texture.params),
                None => name_record(record.name),
            };
            let entry = Entry { slot, object };
            if record != same || names.insert(record.name, entry).is_some() {
                return Err(WRONG);
            }
        }
        for (slot, record) in table.records() {
            if record.kind != Kind::Image {
                continue;
            }
            let texture = names
                .get_mut(&record.name)
                .and_then(|entry| entry.object.as_mut());
            let level = texture
                .and_then(|texture| texture.levels.get_mut(usize::from(record.level)))
                .ok_or(WRONG)?;
            let image = Image::load(slot, &record).ok_or(WRONG)?;
            if level.replace(image).is_some() {
                return Err(WRONG);
            }
        }
        // The object called zero is always there.
        let default = names.remove(&0).ok_or(WRONG)?;
        Ok(Self {
            default: default.object.ok_or(WRONG)?,
            default_slot: default.slot,
            names,
        })
    }

    /// Decode the texels of every image.
    pub(crate) fn decode(&mut self, heap: &Heap) {
        let named = self.names.values_mut();
        let named = named.filter_map(|entry| entry.object.as_mut());
        for texture in named.chain([&mut self.default]) {
            for image in texture.levels.iter_mut().flatten() {
                let record = heap.record(image.slot);
                image.decode(heap.data(&record));
            }
        }
    }

    /// The object called `name`; zero is the default one.
    #[must_use]
    pub fn get(&self, name: u32) -> Option<&Texture> {
        if name == 0 {
            Some(&self.default)
        } else {
            self.names.get(&name)?.object.as_ref()
        }
    }

    /// `glIsTexture`.
    #[must_use]
    pub fn is_texture(&self, name: u32) -> bool {
        name != 0 && self.get(name).is_some()
    }

    /// The object bound to the active unit, with its name and slot.
    fn bound(&mut self, context: &Context) -> (u32, usize, &mut Texture) {
        let name = context.units[active_unit(context)].binding;
        // Every bound name has an object, because deleting it breaks the binding.
        if let Some(Entry {
            slot,
            object: Some(texture),
        }) = self.names.get_mut(&name)
        {
            return (name, *slot, texture);
        }
        (0, self.default_slot, &mut self.default)
    }
}

fn name_record(name: u32) -> Record {
    Record {
        kind: Kind::TextureName,
        name,
        ..Record::default()
    }
}

/// The commands that change textures ([`crate::objects::Objects::edit_textures`]).
pub struct Commands<'a> {
    pub(crate) heap: &'a mut Heap,
    pub(crate) textures: &'a mut Textures,
}

impl Commands<'_> {
    /// `glGenTextures`.
    pub fn generate(&mut self, context: &mut Context, names: &mut [u32]) {
        let known = &mut self.textures.names;
        if names::generate(self.heap, known, Kind::TextureName, names) == Err(Full) {
            context.record_error(error::OUT_OF_MEMORY);
        }
    }

    /// `glDeleteTextures`. Unknown names and zero are ignored, and units bound to a deleted
    /// object go back to zero.
    pub fn delete(&mut self, context: &mut Context, names: &[u32]) {
        for name in names {
            let Some(entry) = self.textures.names.remove(name) else {
                continue;
            };
            let levels = entry.object.into_iter().flat_map(|texture| texture.levels);
            for image in levels.flatten() {
                self.heap.free(image.slot);
            }
            self.heap.free(entry.slot);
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
        if name != 0 && self.create(name) == Err(Full) {
            return context.record_error(error::OUT_OF_MEMORY);
        }
        context.units[active_unit(context)].binding = name;
    }

    /// Make sure that `name` has an object.
    fn create(&mut self, name: u32) -> Result<(), Full> {
        let entry = match self.textures.names.entry(name) {
            Place::Occupied(place) => place.into_mut(),
            Place::Vacant(place) => place.insert(Entry {
                slot: self.heap.insert(name_record(name))?,
                object: None,
            }),
        };
        if entry.object.is_none() {
            let texture = Texture::new();
            let record = texture_record(name, &texture.params);
            self.heap.edit(entry.slot, |held| *held = record);
            entry.object = Some(texture);
        }
        Ok(())
    }

    /// Put `levels` into the bound object, from level `first` on, when there is room for all of
    /// them (crate header, rule 23).
    fn store(
        &mut self,
        context: &Context,
        first: usize,
        levels: Vec<Option<Level>>,
    ) -> Result<(), u32> {
        let (name, _, texture) = self.textures.bound(context);
        let places = texture
            .levels
            .get_mut(first..first + levels.len())
            .ok_or(error::INVALID_VALUE)?;
        let old: Vec<usize> = places.iter().flatten().map(|image| image.slot).collect();
        let records: Vec<Record> = (0..)
            .zip(&levels)
            .filter_map(|(n, level)| {
                let Level { image, bytes } = level.as_ref()?;
                let number = u16::try_from(first + n).unwrap_or(u16::MAX);
                Some(image.record(name, number, bytes.len()))
            })
            .collect();
        let mut slots = self
            .heap
            .replace(&old, &records)
            .map_err(|Full| error::OUT_OF_MEMORY)?
            .into_iter();
        for (place, level) in places.iter_mut().zip(levels) {
            *place = None;
            let Some(Level { mut image, bytes }) = level else {
                continue;
            };
            // There is one for each image.
            image.slot = slots.next().ok_or(error::OUT_OF_MEMORY)?;
            self.heap.store(image.slot, 0, &bytes);
            *place = Some(image);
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
        let image = (width > 0 && height > 0).then(|| {
            Level::new(Image {
                width,
                height,
                internal_format,
                base: internal_format,
                bits,
                texels: context.unpack_rows(pixels, bytes, width, height),
                kind: pixels.kind,
                slot: 0,
            })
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
        let (_, _, texture) = self.textures.bound(context);
        let image = texture.levels[level]
            .as_mut()
            .ok_or(error::INVALID_OPERATION)?;
        // A compressed image has a format of its own, so it never matches.
        if image.internal_format != pixels.format {
            return Err(error::INVALID_OPERATION);
        }
        let part = image.part(offset, [pixels.width, pixels.height])?;
        let texels = context.unpack_rows(pixels, bytes, part.width, part.height);
        image.replace(self.heap, &part, &texels, bits);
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
        let (_, _, texture) = self.textures.bound(context);
        let old = texture.levels[level]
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
            // It is as long as the one it replaces.
            self.heap.store(old.slot, 0, &new.bytes);
            old.texels = new.image.texels;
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
        check_target(target)?;
        let (_, slot, texture) = self.textures.bound(context);
        let params = &mut texture.params;
        if name == tex_param_name::CROP_RECT_OES {
            params.crop = values.integers().ok_or(error::INVALID_ENUM)?;
        } else {
            let value = values.enumerant().ok_or(error::INVALID_ENUM)?;
            if takes(name, value) != Some(true) {
                return Err(error::INVALID_ENUM);
            }
            *match name {
                tex_param_name::MIN_FILTER => &mut params.min_filter,
                tex_param_name::MAG_FILTER => &mut params.mag_filter,
                tex_param_name::WRAP_S => &mut params.wrap_s,
                _ => &mut params.wrap_t,
            } = value;
        }
        let info = params_info(params);
        self.heap.edit(slot, |record| record.info = info);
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
