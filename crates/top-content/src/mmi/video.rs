// SPDX-License-Identifier: MPL-2.0
//! QON admission and indexed picture access per crates/top-content/src/mmi/mod.rs notes 5-8.

use std::io::{BufReader, Read};
use std::ops::Range;

use super::{ErrorKind, MemberSource, MmiError, VideoRegions, qoi2};

const HEADER: u64 = 24;
const OFFSET_MASK: u64 = (1 << 48) - 1;
// Retain one record per picture in presentation order. The same allocation
// serves the overlap check before publication.
const INDEX_METADATA_LIMIT: u64 = 32 * 1024 * 1024;

/// The uncropped, row-major RGB24 raster of one QON picture.
#[derive(Debug, Eq, PartialEq)]
pub struct RgbPicture {
    pub width: u32,
    pub height: u32,
    pub pixels: Box<[u8]>,
}

/// A stored QON member and its admitted index in presentation order.
#[derive(Debug)]
pub struct VideoSource {
    pub(super) source: MemberSource,
    pub(super) regions: VideoRegions,
    width: u32,
    height: u32,
    channels: u8,
    duration_us: u32,
    records: Box<[Record]>,
}

#[derive(Debug)]
struct Record {
    payload_start: u64,
    len: u32,
    picture: u32,
}

impl VideoSource {
    #[must_use]
    pub const fn source(&self) -> &MemberSource {
        &self.source
    }

    #[must_use]
    pub const fn regions(&self) -> VideoRegions {
        self.regions
    }

    #[must_use]
    pub const fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    #[must_use]
    pub const fn channels(&self) -> u8 {
        self.channels
    }

    #[must_use]
    pub const fn duration_us(&self) -> u32 {
        self.duration_us
    }

    #[must_use]
    pub fn picture_count(&self) -> usize {
        self.records.len()
    }

    pub(super) fn decode_picture(&self, picture: u32) -> Result<RgbPicture, MmiError> {
        self.record(picture as usize)?;
        let mut pixels = vec![0; self.raster_len() * 3];
        let mut payload = Vec::new();
        self.decode_ranges(picture as usize, &mut payload, |range, colour| {
            for pixel in pixels[range.start * 3..range.end * 3]
                .as_chunks_mut::<3>()
                .0
            {
                *pixel = colour;
            }
        })?;
        Ok(RgbPicture {
            width: self.width,
            height: self.height,
            pixels: pixels.into_boxed_slice(),
        })
    }

    pub(super) fn decode_ranges(
        &self,
        picture: usize,
        payload: &mut Vec<u8>,
        emit: impl FnMut(Range<usize>, [u8; 3]),
    ) -> Result<(), MmiError> {
        let record = self.record(picture)?;
        let picture_error = |detail: String, offset: u64| {
            MmiError::new(
                ErrorKind::PictureData,
                format!("QON picture {picture}, member byte {offset}: {detail}"),
            )
            .context(self.source.name())
        };
        let pixels = self.raster_len();
        // Every opcode emits pixels and the widest literal takes five bytes.
        // No valid payload can exceed this bound, even with arbitrary RGBA.
        let len = record.len as usize;
        if len > pixels * 5 {
            return Err(picture_error(
                format!(
                    "payload length {len} exceeds {} bytes for {pixels} pixels",
                    pixels * 5
                ),
                record.payload_start,
            ));
        }
        payload.resize(len, 0);
        self.source
            .read_exact_at(record.payload_start, payload)
            .map_err(|error| picture_error(error.to_string(), record.payload_start))?;
        qoi2::decode(payload, pixels, emit).map_err(|error| {
            picture_error(
                error.detail.to_owned(),
                record.payload_start + error.offset as u64,
            )
        })
    }

    fn record(&self, picture: usize) -> Result<&Record, MmiError> {
        self.records.get(picture).ok_or_else(|| {
            MmiError::new(
                ErrorKind::VideoIndex,
                format!("QON picture {picture} is outside 0..{}", self.records.len()),
            )
            .context(self.source.name())
        })
    }

    fn raster_len(&self) -> usize {
        // Dimensions are private and admitted within 910 by 525.
        (self.width * self.height) as usize
    }
}

pub(super) fn admit(
    source: MemberSource,
    regions: VideoRegions,
    declared_channels: Option<u32>,
) -> Result<VideoSource, MmiError> {
    let bad_index =
        |detail: String| MmiError::new(ErrorKind::VideoIndex, detail).context(source.name());
    let unsupported =
        |detail: &str| MmiError::new(ErrorKind::UnsupportedStream, detail).context(source.name());
    let mut magic = [0; 4];
    let mut index = BufReader::with_capacity(64 * 1024, source.data.reader(0));
    let mut read = |bytes: &mut [u8]| {
        index
            .read_exact(bytes)
            .map_err(|error| bad_index(format!("QON header: {error}")))
    };
    read(&mut magic)?;
    if &magic != b"qon1" {
        return Err(bad_index(format!(
            "QON magic: expected qon1, got {magic:02x?}"
        )));
    }
    let (mut width, mut height, mut coding, mut count, mut duration) =
        ([0; 4], [0; 4], [0; 4], [0; 4], [0; 4]);
    for field in [
        &mut width,
        &mut height,
        &mut coding,
        &mut count,
        &mut duration,
    ] {
        read(field)?;
    }
    let [channels, colorspace, flags_lo, flags_hi] = coding;
    let (width, height) = (u32::from_le_bytes(width), u32::from_le_bytes(height));
    let flags = u16::from_le_bytes([flags_lo, flags_hi]);
    let count = u32::from_le_bytes(count);
    if !(1..=910).contains(&width) || !(1..=525).contains(&height) {
        return Err(bad_index(format!(
            "QON dimensions: expected 1..=910 by 1..=525, got {width} by {height}"
        )));
    }
    if !matches!(channels, 3 | 4)
        || declared_channels.is_some_and(|declared| declared != u32::from(channels))
    {
        return Err(unsupported(&format!(
            "QON channels: expected {}, got {channels}",
            declared_channels.map_or_else(|| "3 or 4".into(), |value| value.to_string())
        )));
    }
    if flags & 1 != 0 {
        return Err(unsupported("QON file uses interframe dependency"));
    }
    if flags & !2 != 0 || colorspace > 1 {
        return Err(bad_index(format!(
            "invalid QON flags {flags:#06x} or color space {colorspace}"
        )));
    }
    if regions.total() != Some(count) {
        return Err(bad_index(format!(
            "QON picture count {count} disagrees with region counts {regions:?}"
        )));
    }
    let base = u64::from(count)
        .checked_mul(8)
        .and_then(|size| HEADER.checked_add(size))
        .ok_or_else(|| bad_index(format!("QON index size overflows for {count} pictures")))?;
    if base > source.len() {
        return Err(bad_index(format!(
            "QON index requires {base} bytes, member length is {}",
            source.len()
        )));
    }
    let records = validate_index(&source, &mut index, count, base)?;
    drop(index);
    Ok(VideoSource {
        source,
        regions,
        width,
        height,
        channels,
        duration_us: u32::from_le_bytes(duration),
        records,
    })
}

fn validate_index(
    source: &MemberSource,
    mut index: impl Read,
    count: u32,
    base: u64,
) -> Result<Box<[Record]>, MmiError> {
    let bad_index =
        |detail: String| MmiError::new(ErrorKind::VideoIndex, detail).context(source.name());
    let interval_size = size_of::<Record>() as u64;
    if u64::from(count) * interval_size > INDEX_METADATA_LIMIT {
        return Err(bad_index(format!(
            "QON index exceeds {INDEX_METADATA_LIMIT} bytes for {count} pictures"
        )));
    }
    let mut records = Vec::new();
    records
        .try_reserve_exact(usize::try_from(count).map_err(|error| bad_index(error.to_string()))?)
        .map_err(|error| bad_index(format!("allocate QON index: {error}")))?;
    for picture in 0..count {
        let mut bytes = [0; 8];
        index
            .read_exact(&mut bytes)
            .map_err(|error| bad_index(format!("QON picture {picture} index: {error}")))?;
        let word = u64::from_le_bytes(bytes);
        let flags = word >> 48;
        if flags & 0x8000 != 0 {
            return Err(MmiError::new(
                ErrorKind::UnsupportedStream,
                format!("QON picture {picture} uses interframe dependency"),
            )
            .context(source.name()));
        }
        if flags != 0 {
            return Err(bad_index(format!(
                "QON picture {picture}: invalid flags {flags:#06x}"
            )));
        }
        let start = base
            .checked_add(word & OFFSET_MASK)
            .ok_or_else(|| bad_index(format!("QON picture {picture} offset overflows")))?;
        let mut length = [0; 4];
        source.read_exact_at(start, &mut length).map_err(|error| {
            bad_index(format!(
                "QON picture {picture} length at byte {start} in a {}-byte member: {error}",
                source.len()
            ))
        })?;
        let len = u32::from_le_bytes(length);
        let payload_start = start.checked_add(4).ok_or_else(|| {
            bad_index(format!(
                "QON picture {picture} length offset overflows at byte {start}"
            ))
        })?;
        let end = payload_start.checked_add(u64::from(len)).ok_or_else(|| {
            bad_index(format!(
                "QON picture {picture} length overflows at byte {start}"
            ))
        })?;
        if end > source.len() {
            return Err(bad_index(format!(
                "QON picture {picture} at byte {start} ends at {end}, beyond {}",
                source.len()
            )));
        }
        records.push(Record {
            payload_start,
            len,
            picture,
        });
    }
    records.sort_unstable_by_key(|record| record.payload_start);
    for (first, next) in records.iter().zip(records.iter().skip(1)) {
        if first.payload_start + u64::from(first.len) > next.payload_start - 4 {
            return Err(bad_index(format!(
                "QON records at bytes {} and {} overlap",
                first.payload_start - 4,
                next.payload_start - 4
            )));
        }
    }
    records.sort_unstable_by_key(|record| record.picture);
    Ok(records.into_boxed_slice())
}
