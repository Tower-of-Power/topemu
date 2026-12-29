// SPDX-License-Identifier: MPL-2.0
//! MS01. All numbers are little endian. A u32 counts the following bytes:
//! magic, u8 opcode, u64 generation, sequence and starting edge, then body.
//! The reply echoes the header and adds u8 status before its body. Strings
//! have a u8 byte length. Rasters are tight native little-endian XRGB8888.

use std::{io::Read, num::NonZeroU64};

use top_host_api::{AvInfo, CoreInfo, Ratio};

use crate::{Cassette, Fault, Launch, TapeAction};

pub const HEADER: usize = 4 + 1 + 3 * 8;
pub const OPEN: u8 = 1;
pub const FIELD: u8 = 2;
pub const HARD: u8 = 3;
pub const SAVE: u8 = 4;
pub const LOAD: u8 = 5;
pub const REGISTER: u8 = 6;
pub const RAM: u8 = 7;
pub const TAPE: u8 = 8;

pub const MAX_STATE: usize = 32 * 1024 * 1024;
const MAX_AUDIO: usize = 8192;
const MAX_PIXELS: u32 = 4_194_304;
const MAX_BLOCKS: u32 = 64;
// Completed edge, stamp, grid, native pixels, block count and speaker blocks.
pub const MAX_FIELD: usize =
    8 + 24 + 20 + MAX_PIXELS as usize * 4 + 4 + MAX_BLOCKS as usize * 28 + MAX_AUDIO * 8;
const SECOND: u64 = 1_000_000_000_000_000_000;
const RATE: u32 = 48_000;

/// Clockwise quarter-turn rotation applied to raw `XRGB8888` rasters.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Rotation {
    #[default]
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

impl Rotation {
    #[must_use]
    pub const fn degrees(self) -> u16 {
        match self {
            Self::Deg0 => 0,
            Self::Deg90 => 90,
            Self::Deg180 => 180,
            Self::Deg270 => 270,
        }
    }

    #[must_use]
    pub const fn swaps_axes(self) -> bool {
        matches!(self, Self::Deg90 | Self::Deg270)
    }
}

/// Screen orientation reported by MAME (`screen:orientation()`).
///
/// The transform rotates clockwise by `rotation`, then mirrors horizontally if
/// `flip_x` and vertically if `flip_y`, matching MAME's dihedral screen flags.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Orientation {
    pub rotation: Rotation,
    pub flip_x: bool,
    pub flip_y: bool,
}

impl Orientation {
    #[must_use]
    pub const fn swaps_axes(self) -> bool {
        self.rotation.swaps_axes()
    }

    #[must_use]
    pub const fn is_identity(self) -> bool {
        matches!(self.rotation, Rotation::Deg0) && !self.flip_x && !self.flip_y
    }

    fn decode(byte: u8) -> Result<Self, Fault> {
        if byte & !0x0f != 0 {
            return Err(Fault::Protocol);
        }
        let rotation = match byte & 0x03 {
            0 => Rotation::Deg0,
            1 => Rotation::Deg90,
            2 => Rotation::Deg180,
            _ => Rotation::Deg270,
        };
        Ok(Self {
            rotation,
            flip_x: byte & 0x04 != 0,
            flip_y: byte & 0x08 != 0,
        })
    }
}

/// Frame orientation transform requested for a MAME session.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FrameTransform {
    /// Keep the driver's raw raster without rotation or mirroring.
    #[default]
    Raw,
    /// Apply the screen's declared MAME orientation (`screen:orientation()`).
    Upright,
    /// Apply an explicit clockwise rotation in 90-degree increments.
    Rotate(Rotation),
}

impl FrameTransform {
    #[must_use]
    pub const fn resolve(self, screen: Orientation) -> Orientation {
        match self {
            Self::Raw => Orientation {
                rotation: Rotation::Deg0,
                flip_x: false,
                flip_y: false,
            },
            Self::Upright => screen,
            Self::Rotate(rotation) => Orientation {
                rotation,
                flip_x: false,
                flip_y: false,
            },
        }
    }
}

/// Rotate and/or flip a tightly packed `XRGB8888` raster according to
/// `orientation`. Identity transforms return the input buffer without copying.
///
/// # Errors
/// Returns [`Fault::Protocol`] if `pixels.len()` does not match
/// `width * height * 4`.
pub fn transform_xrgb8888(
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    orientation: Orientation,
) -> Result<Vec<u8>, Fault> {
    let w = width as usize;
    let h = height as usize;
    let expected = w
        .checked_mul(h)
        .and_then(|n| n.checked_mul(4))
        .ok_or(Fault::Protocol)?;
    if pixels.len() != expected {
        return Err(Fault::Protocol);
    }
    if orientation.is_identity() {
        return Ok(pixels);
    }
    let (dst_w, dst_h) = if orientation.swaps_axes() {
        (h, w)
    } else {
        (w, h)
    };
    let mut out = vec![0u8; expected];
    for sy in 0..h {
        let src_row = sy * w;
        for sx in 0..w {
            let (mut dx, mut dy) = match orientation.rotation {
                Rotation::Deg0 => (sx, sy),
                Rotation::Deg90 => (h - 1 - sy, sx),
                Rotation::Deg180 => (w - 1 - sx, h - 1 - sy),
                Rotation::Deg270 => (sy, w - 1 - sx),
            };
            if orientation.flip_x {
                dx = dst_w - 1 - dx;
            }
            if orientation.flip_y {
                dy = dst_h - 1 - dy;
            }
            let src_i = (src_row + sx) * 4;
            let dst_i = (dy * dst_w + dx) * 4;
            out[dst_i..dst_i + 4].copy_from_slice(&pixels[src_i..src_i + 4]);
        }
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct GuestTime {
    pub seconds: u64,
    pub attoseconds: u64,
}

impl GuestTime {
    pub(crate) fn ticks(self) -> u128 {
        u128::from(self.seconds) * u128::from(SECOND) + u128::from(self.attoseconds)
    }
}

/// A running primary-screen boundary, including the initial preroll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    /// Raw screen counter. It can stall, jump or restart across mode changes.
    pub frame: u64,
    pub time: GuestTime,
}

#[derive(Debug)]
pub struct SpeakerBlock {
    pub at: GuestTime,
    /// Source index since opening, restored along with the machine.
    pub first: u64,
    pub samples: Vec<[f32; 2]>,
}

pub struct Reader<'a>(pub &'a [u8]);

impl Reader<'_> {
    pub fn take<const N: usize>(&mut self) -> Result<[u8; N], Fault> {
        let mut bytes = [0; N];
        self.0.read_exact(&mut bytes).map_err(|_| Fault::Protocol)?;
        Ok(bytes)
    }

    fn long(&mut self) -> Result<u32, Fault> {
        Ok(u32::from_le_bytes(self.take()?))
    }

    pub fn number(&mut self) -> Result<u64, Fault> {
        Ok(u64::from_le_bytes(self.take()?))
    }

    fn name(&mut self) -> Result<String, Fault> {
        let [len] = self.take()?;
        let (s, rest) = self.0.split_at_checked(len.into()).ok_or(Fault::Protocol)?;
        self.0 = rest;
        let s = std::str::from_utf8(s).map_err(|_| Fault::Protocol)?;
        if s.is_empty() || s.chars().any(char::is_control) {
            return Err(Fault::Protocol);
        }
        Ok(s.into())
    }

    fn time(&mut self) -> Result<GuestTime, Fault> {
        let time = GuestTime {
            seconds: self.number()?,
            attoseconds: self.number()?,
        };
        if time.attoseconds >= SECOND {
            return Err(Fault::Protocol);
        }
        Ok(time)
    }

    pub fn stamp(&mut self) -> Result<Stamp, Fault> {
        Ok(Stamp {
            frame: self.number()?,
            time: self.time()?,
        })
    }

    pub fn finish(self) -> Result<(), Fault> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(Fault::Protocol)
        }
    }

    pub fn grid(&mut self) -> Result<Grid, Fault> {
        let grid = Grid {
            period: self.number()?,
            width: self.long()?,
            height: self.long()?,
        };
        if !(1..SECOND).contains(&grid.period)
            || !(1..=4096).contains(&grid.width)
            || !(1..=4096).contains(&grid.height)
            || grid.width * grid.height > MAX_PIXELS
            || self.long()? != RATE
        {
            return Err(Fault::Protocol);
        }
        Ok(grid)
    }

    fn orientation(&mut self) -> Result<Orientation, Fault> {
        let [byte] = self.take()?;
        Orientation::decode(byte)
    }
}

pub fn cassette(
    bytes: &[u8],
    action: TapeAction,
    requested: Option<&str>,
) -> Result<Cassette, Fault> {
    let mut reader = Reader(bytes);
    let [status] = reader.take()?;
    let tag = reader.name()?;
    let position = f64::from_le_bytes(reader.take()?);
    let length = f64::from_le_bytes(reader.take()?);
    let [playing, stopped, motor] = reader.take()?;
    reader.finish()?;
    if status != 0
        || requested.is_some_and(|name| name != tag)
        || !position.is_finite()
        || !length.is_finite()
        || length < 0.0
        || playing > 1
        || stopped > 1
        || motor > 1
        || (playing == 1 && stopped == 1)
        || (action == TapeAction::Play && playing != 1)
        || (matches!(action, TapeAction::Stop | TapeAction::Rewind) && stopped != 1)
        || (action == TapeAction::Rewind && position != 0.0)
    {
        return Err(Fault::Protocol);
    }
    Ok(Cassette {
        tag,
        position,
        length,
        playing: playing == 1,
        stopped: stopped == 1,
        motor_state: motor == 1,
    })
}

pub fn put_name(body: &mut Vec<u8>, value: &str) -> Result<(), Fault> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(Fault::Configuration);
    }
    body.push(u8::try_from(value.len()).map_err(|_| Fault::Configuration)?);
    body.extend(value.as_bytes());
    Ok(())
}

pub fn configuration(launch: &Launch) -> Result<(Vec<u8>, [u16; 2]), Fault> {
    if launch.system.is_empty()
        || launch.system.len() > usize::from(u8::MAX)
        || !launch
            .system
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        || launch.timeout.is_zero()
        || launch.bindings.len() > 32
    {
        return Err(Fault::Configuration);
    }
    crate::process::validate_media(&launch.media)?;
    crate::process::validate_slots(&launch.slots, &launch.media)?;
    let mut body = Vec::new();
    for speaker in &launch.speakers {
        if !speaker.tag.starts_with(':') {
            return Err(Fault::Configuration);
        }
        put_name(&mut body, &speaker.tag)?;
        body.push(speaker.channel);
    }
    let mut masks = [0; 2];
    body.push(u8::try_from(launch.bindings.len()).map_err(|_| Fault::Configuration)?);
    for (i, binding) in launch.bindings.iter().enumerate() {
        let mask = masks
            .get_mut(usize::from(binding.port))
            .ok_or(Fault::Configuration)?;
        if binding.button >= 16
            || !binding.tag.starts_with(':')
            || *mask & (1 << binding.button) != 0
            || !binding.mask.is_power_of_two()
            || launch.bindings[..i]
                .iter()
                .any(|b| b.tag == binding.tag && b.mask == binding.mask)
        {
            return Err(Fault::Configuration);
        }
        *mask |= 1 << binding.button;
        body.extend([binding.port, binding.button]);
        put_name(&mut body, &binding.tag)?;
        body.extend(binding.mask.to_le_bytes());
        put_name(&mut body, &binding.token)?;
    }
    Ok((body, masks))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Grid {
    pub(crate) period: u64,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

fn ratio(numerator: u64, denominator: u64) -> Ratio {
    let (mut a, mut b) = (numerator, denominator);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    Ratio {
        numerator: numerator / a,
        denominator: NonZeroU64::new(denominator / a).unwrap_or(NonZeroU64::MIN),
    }
}

impl Grid {
    pub fn av_for(self, orientation: Orientation) -> AvInfo {
        let (width, height) = if orientation.swaps_axes() {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        };
        AvInfo {
            width,
            height,
            max_width: width,
            max_height: height,
            aspect: ratio(width.into(), height.into()),
            fps: ratio(SECOND, self.period),
            sample_rate: ratio(RATE.into(), 1),
        }
    }

    pub fn pixel_bytes(self) -> usize {
        (self.width * self.height * 4) as usize
    }
}

pub struct Hello {
    pub info: CoreInfo,
    pub screen: String,
    pub origin: Stamp,
    pub grid: Grid,
    pub orientation: Orientation,
}

pub fn hello(bytes: &[u8], system: &str) -> Result<Hello, Fault> {
    let mut reader = Reader(bytes);
    let name = reader.name()?;
    let version = reader.name()?;
    let build_id = reader.name()?;
    if name != "mame" || version != "0.289" || reader.name()? != system {
        return Err(Fault::Configuration);
    }
    let screen = reader.name()?;
    let origin = reader.stamp()?;
    let grid = reader.grid()?;
    let orientation = reader.orientation()?;
    reader.finish()?;
    Ok(Hello {
        info: CoreInfo {
            name,
            version,
            build_id,
            systems: vec![system.into()],
            content_types: Vec::new(),
        },
        screen,
        origin,
        grid,
        orientation,
    })
}

#[derive(Clone, Copy)]
pub struct Position {
    pub edge: u64,
    pub stamp: Stamp,
    pub next_sample: u64,
}

impl Position {
    pub fn initial(stamp: Stamp) -> Self {
        Self {
            edge: 0,
            stamp,
            next_sample: 0,
        }
    }

    pub fn encode(self, dest: &mut Vec<u8>) {
        for v in [
            self.edge,
            self.stamp.frame,
            self.stamp.time.seconds,
            self.stamp.time.attoseconds,
            self.next_sample,
        ] {
            dest.extend(v.to_le_bytes());
        }
    }

    pub fn decode(reader: &mut Reader<'_>) -> Result<Self, Fault> {
        Ok(Self {
            edge: reader.number()?,
            stamp: reader.stamp()?,
            next_sample: reader.number()?,
        })
    }
}

pub struct Field {
    pub end: Position,
    pub grid: Grid,
    pub pixels: Vec<u8>,
    pub blocks: Vec<SpeakerBlock>,
}

pub fn field(bytes: &[u8], hello: &Hello, start: Position) -> Result<Field, Fault> {
    let mut reader = Reader(bytes);
    let edge = reader.number()?;
    let stamp = reader.stamp()?;
    let grid = reader.grid()?;
    // A CRTC rewrite can move the next boundary even if the final mode
    // looks unchanged. Check the plugin's credit and actual guest interval.
    // The cumulative speaker check below remains anchored at preroll.
    if start.edge.checked_add(1) != Some(edge) || stamp.time <= start.stamp.time {
        return Err(Fault::BadCut);
    }
    let (pixels, rest) = reader
        .0
        .split_at_checked(grid.pixel_bytes())
        .ok_or(Fault::Protocol)?;
    reader.0 = rest;
    let mut next = start.next_sample;
    let mut blocks = Vec::new();
    let mut previous = start.stamp.time;
    let mut remaining = MAX_AUDIO;
    let count = reader.long()?;
    if count > MAX_BLOCKS {
        return Err(Fault::Protocol);
    }
    for _ in 0..count {
        let at = reader.time()?;
        let first = reader.number()?;
        let n = reader.long()?;
        if at < previous || at > stamp.time || first != next || n == 0 {
            return Err(Fault::Protocol);
        }
        previous = at;
        remaining = remaining.checked_sub(n as usize).ok_or(Fault::Protocol)?;
        next = next.checked_add(n.into()).ok_or(Fault::Protocol)?;
        let mut samples = Vec::with_capacity(n as usize);
        for _ in 0..n {
            let pair = [
                f32::from_le_bytes(reader.take()?),
                f32::from_le_bytes(reader.take()?),
            ];
            if !pair.into_iter().all(f32::is_finite) {
                return Err(Fault::Protocol);
            }
            samples.push(pair);
        }
        blocks.push(SpeakerBlock { at, first, samples });
    }
    reader.finish()?;
    // Allow a hook straddling either endpoint. Never accept a silent loss
    // of the tap, or an indefinitely growing sample lead.
    let elapsed = stamp
        .time
        .ticks()
        .checked_sub(hello.origin.time.ticks())
        .ok_or(Fault::BadCut)?;
    let expected = elapsed.checked_mul(RATE.into()).ok_or(Fault::BadCut)? / u128::from(SECOND);
    if expected.abs_diff(next.into()) > 2 * 960 {
        return Err(Fault::BadCut);
    }
    Ok(Field {
        end: Position {
            edge,
            stamp,
            next_sample: next,
        },
        grid,
        pixels: pixels.to_vec(),
        blocks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_non_integer_field_rate_and_raw_aspect() {
        let grid = Grid {
            period: 16_896_000_000_000_000,
            width: 320,
            height: 224,
        };
        let av = grid.av_for(Orientation::default());
        assert_eq!((av.fps.numerator, av.fps.denominator.get()), (15625, 264));
        assert_eq!((av.aspect.numerator, av.aspect.denominator.get()), (10, 7));
    }

    #[test]
    fn svg_and_upright_rotated_geometry_preserve_dimensions_and_aspect() {
        let svg = Grid {
            period: SECOND / 60,
            width: 500,
            height: 1080,
        };
        assert_eq!(svg.pixel_bytes(), 500 * 1080 * 4);
        let svg_av = svg.av_for(Orientation::default());
        assert_eq!((svg_av.width, svg_av.height), (500, 1080));
        assert_eq!(
            (svg_av.aspect.numerator, svg_av.aspect.denominator.get()),
            (25, 54)
        );

        let frogger = Grid {
            period: 16_500_000_000_000_000,
            width: 768,
            height: 224,
        };
        let upright = frogger.av_for(Orientation {
            rotation: Rotation::Deg90,
            flip_x: false,
            flip_y: false,
        });
        assert_eq!((upright.width, upright.height), (224, 768));
        assert_eq!(
            (upright.aspect.numerator, upright.aspect.denominator.get()),
            (7, 24)
        );
    }

    #[test]
    fn xrgb8888_rotation_and_flips_match_mame_orientation() {
        // 3x2 image with distinct pixels:
        // [A, B, C]
        // [D, E, F]
        let px = |id: u8| [id, id + 10, id + 20, 0];
        let src: Vec<u8> = [1, 2, 3, 4, 5, 6].into_iter().flat_map(px).collect();

        let identity = transform_xrgb8888(src.clone(), 3, 2, Orientation::default()).unwrap();
        assert_eq!(identity, src);

        // 90 deg CW (2x3):
        // [D, A]
        // [E, B]
        // [F, C]
        let clockwise = transform_xrgb8888(
            src.clone(),
            3,
            2,
            Orientation {
                rotation: Rotation::Deg90,
                flip_x: false,
                flip_y: false,
            },
        )
        .unwrap();
        assert_eq!(
            clockwise,
            [4, 1, 5, 2, 6, 3]
                .into_iter()
                .flat_map(px)
                .collect::<Vec<_>>()
        );

        // 180 deg (3x2):
        // [F, E, D]
        // [C, B, A]
        let flipped = transform_xrgb8888(
            src.clone(),
            3,
            2,
            Orientation {
                rotation: Rotation::Deg180,
                flip_x: false,
                flip_y: false,
            },
        )
        .unwrap();
        assert_eq!(
            flipped,
            [6, 5, 4, 3, 2, 1]
                .into_iter()
                .flat_map(px)
                .collect::<Vec<_>>()
        );

        // 270 deg CW (2x3):
        // [C, F]
        // [B, E]
        // [A, D]
        let counter = transform_xrgb8888(
            src.clone(),
            3,
            2,
            Orientation {
                rotation: Rotation::Deg270,
                flip_x: false,
                flip_y: false,
            },
        )
        .unwrap();
        assert_eq!(
            counter,
            [3, 6, 2, 5, 1, 4]
                .into_iter()
                .flat_map(px)
                .collect::<Vec<_>>()
        );

        // 90 deg CW + flip_x = transpose (2x3):
        // [A, D]
        // [B, E]
        // [C, F]
        let transposed = transform_xrgb8888(
            src.clone(),
            3,
            2,
            Orientation {
                rotation: Rotation::Deg90,
                flip_x: true,
                flip_y: false,
            },
        )
        .unwrap();
        assert_eq!(
            transposed,
            [1, 4, 2, 5, 3, 6]
                .into_iter()
                .flat_map(px)
                .collect::<Vec<_>>()
        );

        // 90 CW followed by 270 CW returns to the original 3x2 raster.
        let round_trip = transform_xrgb8888(
            clockwise,
            2,
            3,
            Orientation {
                rotation: Rotation::Deg270,
                flip_x: false,
                flip_y: false,
            },
        )
        .unwrap();
        assert_eq!(round_trip, src);

        // Mismatched buffer length fails cleanly.
        assert_eq!(
            transform_xrgb8888(vec![0; 4], 3, 2, Orientation::default()),
            Err(Fault::Protocol)
        );
        assert_eq!(Orientation::decode(0x10), Err(Fault::Protocol));
    }

    #[test]
    fn size_and_clock_validation_precede_raster_allocation() {
        for (period, width, height, rate) in [
            (0, 320_u32, 224_u32, RATE),
            (SECOND, 320, 224, RATE),
            (SECOND / 50, u32::MAX, u32::MAX, RATE),
            (SECOND / 50, 0, 224, RATE),
            (SECOND / 50, 320, 224, 44100),
        ] {
            let mut data = period.to_le_bytes().to_vec();
            for number in [width, height, rate] {
                data.extend(number.to_le_bytes());
            }
            assert!(matches!(Reader(&data).grid(), Err(Fault::Protocol)));
        }
    }

    #[test]
    fn reject_empty_overlong_or_non_printable_identifiers() {
        for bad in ["", "a\0b", "two words", &"x".repeat(256)] {
            assert_eq!(put_name(&mut Vec::new(), bad), Err(Fault::Configuration));
        }
    }
}
