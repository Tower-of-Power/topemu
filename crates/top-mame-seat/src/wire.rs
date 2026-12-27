// SPDX-License-Identifier: MPL-2.0
//! MS01. All numbers are little endian. A u32 counts the following bytes:
//! magic, u8 opcode, u64 generation, sequence and starting edge, then body.
//! The reply echoes the header and adds u8 status before its body. Strings
//! have a u8 byte length. Rasters are tight native little-endian XRGB8888.

use std::{io::Read, num::NonZeroU64};

use top_host_api::{AvInfo, CoreInfo, Ratio};

use crate::{Fault, Launch};

pub const HEADER: usize = 4 + 1 + 3 * 8;
pub const OPEN: u8 = 1;
pub const FIELD: u8 = 2;
pub const HARD: u8 = 3;
pub const SAVE: u8 = 4;
pub const LOAD: u8 = 5;
pub const REGISTER: u8 = 6;
pub const RAM: u8 = 7;

pub const MAX_STATE: usize = 32 * 1024 * 1024;
pub const MAX_AUDIO: usize = 8192;
const SECOND: u64 = 1_000_000_000_000_000_000;
const RATE: u32 = 48_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct GuestTime {
    pub seconds: u64,
    pub attoseconds: u64,
}

impl GuestTime {
    fn ticks(self) -> u128 {
        u128::from(self.seconds) * u128::from(SECOND) + u128::from(self.attoseconds)
    }
}

/// A running primary-screen boundary, including the initial preroll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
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

    fn grid(&mut self) -> Result<Grid, Fault> {
        let grid = Grid {
            period: self.number()?,
            width: self.long()?,
            height: self.long()?,
        };
        if !(1..SECOND).contains(&grid.period)
            || !(1..=4096).contains(&grid.width)
            || !(1..=4096).contains(&grid.height)
            || grid.width * grid.height > 4_194_304
            || self.long()? != RATE
        {
            return Err(Fault::Protocol);
        }
        Ok(grid)
    }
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
    period: u64,
    width: u32,
    height: u32,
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
    pub fn av(self) -> AvInfo {
        AvInfo {
            width: self.width,
            height: self.height,
            max_width: self.width,
            max_height: self.height,
            aspect: ratio(self.width.into(), self.height.into()),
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
    pub pixels: Vec<u8>,
    pub blocks: Vec<SpeakerBlock>,
}

pub fn field(bytes: &[u8], hello: &Hello, start: Position) -> Result<Field, Fault> {
    let mut reader = Reader(bytes);
    let stamp = reader.stamp()?;
    let grid = reader.grid()?;
    if grid != hello.grid
        || stamp.frame.checked_sub(start.stamp.frame) != Some(1)
        || stamp.time.ticks().checked_sub(start.stamp.time.ticks()) != Some(grid.period.into())
    {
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
    if count > 64 {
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
            edge: start.edge.checked_add(1).ok_or(Fault::BadCut)?,
            stamp,
            next_sample: next,
        },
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
        let av = grid.av();
        assert_eq!((av.fps.numerator, av.fps.denominator.get()), (15625, 264));
        assert_eq!((av.aspect.numerator, av.aspect.denominator.get()), (10, 7));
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
