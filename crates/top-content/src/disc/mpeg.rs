// SPDX-License-Identifier: MPL-2.0
//! Strict elementary Layer III framing, before the tolerant backend probe.
//! Format references and supported metadata are recorded in `crates/top-content/src/disc/mod.rs`.
//! No audio is decoded here; the bounded scan prevents resync/EOF recovery from
//! silently accepting a shortened stream. All reads use the original FILE handle.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use super::error::{DiscError, ErrorKind};

pub(crate) struct Structure {
    pub samples: u64,
    pub start: u64,
    pub end: u64,
    pub trim: Option<(u32, u32)>,
}

pub(crate) fn inspect(
    file: &mut File,
    path: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<Structure, DiscError> {
    let end = audio_end(file, path)?;
    file.seek(SeekFrom::Start(0))
        .map_err(|e| error(path, ErrorKind::Io, &e.to_string()))?;
    let mut pos = 0;
    let mut count = 0u64;
    let mut samples = 0u64;
    let mut layout = None;
    let mut start = None;
    let mut trim = None;
    let mut declared_frames = None;
    while pos < end {
        if count.is_multiple_of(64) && cancelled() {
            return Err(error(
                path,
                ErrorKind::Cancelled,
                "import cancelled during MPEG validation",
            ));
        }
        if end - pos < 4 {
            return Err(error(
                path,
                ErrorKind::DecodeTruncated,
                "partial MPEG header before EOF or ID3v1 footer",
            ));
        }
        let mut head = [0; 4];
        read(file, path, &mut head)?;
        if &head[..3] == b"ID3" && count == 0 {
            pos = skip_id3(file, path, head, pos, end)?;
            continue;
        }
        let frame = header(path, head)?;
        start.get_or_insert(pos);
        if layout.is_some_and(|previous| previous != (frame.rate, frame.channels)) {
            return Err(error(
                path,
                ErrorKind::DecodeCorrupt,
                "MPEG sample rate or channels changed",
            ));
        }
        layout = Some((frame.rate, frame.channels));
        let next = frame_end(path, pos, frame.bytes, end)?;
        let mut buf = [0; 2048];
        buf[..4].copy_from_slice(&head);
        read(file, path, &mut buf[4..frame.bytes])?;
        let tag_at = 4 + frame.side;
        let bytes = &buf[..frame.bytes];
        // Match the pinned backend: exclude the optional CRC from the zero check.
        let side_start = if head[1] & 1 == 0 { 6 } else { 4 };
        if maybe_tag(bytes, side_start, tag_at, *b"Xing", 8)
            || maybe_tag(bytes, side_start, tag_at, *b"Info", 8)
        {
            if count != 0 {
                return Err(error(
                    path,
                    ErrorKind::InvalidTrim,
                    "mid-stream Xing/Info tag",
                ));
            }
            let (declared, tagged_trim) = xing(path, &buf[..frame.bytes], tag_at)?;
            declared_frames = declared;
            trim = tagged_trim;
        } else {
            // VBRI is deliberately unsupported until its counts are qualified.
            if maybe_tag(bytes, side_start, 36, *b"VBRI", 26) {
                return Err(error(
                    path,
                    ErrorKind::UnsupportedFormat,
                    "VBRI tag is unqualified",
                ));
            }
            samples = samples
                .checked_add(frame.samples)
                .ok_or_else(|| error(path, ErrorKind::ArithmeticOverflow, "MPEG sample count"))?;
        }
        count += 1;
        pos = next;
    }
    let frame_samples = layout.map_or(0, |(rate, _)| if rate >= 32_000 { 1152 } else { 576 });
    if count < 2 || samples == 0 {
        return Err(error(
            path,
            ErrorKind::DecodeCorrupt,
            "MP3 requires consecutive audio frames",
        ));
    }
    if declared_frames.is_some_and(|n| u64::from(n) * frame_samples != samples) {
        return Err(error(
            path,
            ErrorKind::DecodeTruncated,
            "Xing/Info frame count disagrees with MPEG frames",
        ));
    }
    file.seek(SeekFrom::Start(0))
        .map_err(|e| error(path, ErrorKind::Io, &e.to_string()))?;
    Ok(Structure {
        samples,
        trim,
        start: start.unwrap_or(0),
        end,
    })
}

fn maybe_tag(bytes: &[u8], side_start: usize, at: usize, tag: [u8; 4], min_len: usize) -> bool {
    bytes.len() >= at + min_len
        && bytes[at..at + 4] == tag
        && bytes[side_start..at].iter().all(|&byte| byte == 0)
}

fn frame_end(path: &Path, pos: u64, bytes: usize, end: u64) -> Result<u64, DiscError> {
    let next = pos
        .checked_add(
            u64::try_from(bytes)
                .map_err(|_| error(path, ErrorKind::ArithmeticOverflow, "MPEG frame size"))?,
        )
        .ok_or_else(|| error(path, ErrorKind::ArithmeticOverflow, "MPEG offset"))?;
    if next > end {
        return Err(error(
            path,
            ErrorKind::DecodeTruncated,
            "partial MPEG frame at EOF",
        ));
    }
    Ok(next)
}

fn audio_end(file: &mut File, path: &Path) -> Result<u64, DiscError> {
    let mut end = file
        .metadata()
        .map_err(|e| error(path, ErrorKind::Io, &e.to_string()))?
        .len();
    // ID3v1 footer is the only supported trailing tag in v1.
    if end >= 128 {
        file.seek(SeekFrom::Start(end - 128))
            .map_err(|e| error(path, ErrorKind::Io, &e.to_string()))?;
        let mut tag = [0; 3];
        read(file, path, &mut tag)?;
        if &tag == b"TAG" {
            end -= 128;
        }
    }
    Ok(end)
}

fn skip_id3(
    file: &mut File,
    path: &Path,
    head: [u8; 4],
    pos: u64,
    end: u64,
) -> Result<u64, DiscError> {
    let mut rest = [0; 6];
    read(file, path, &mut rest)?;
    if !(2..=4).contains(&head[3]) || rest[2..].iter().any(|b| b & 0x80 != 0) {
        return Err(error(
            path,
            ErrorKind::DecodeCorrupt,
            "invalid ID3v2 header",
        ));
    }
    let size = rest[2..].iter().fold(0u64, |n, b| (n << 7) | u64::from(*b));
    let footer = if head[3] == 4 && rest[1] & 0x10 != 0 {
        10
    } else {
        0
    };
    let next = pos
        .checked_add(10 + size + footer)
        .ok_or_else(|| error(path, ErrorKind::ArithmeticOverflow, "ID3v2 size"))?;
    if next > end {
        return Err(error(
            path,
            ErrorKind::DecodeTruncated,
            "ID3v2 extends past EOF",
        ));
    }
    file.seek(SeekFrom::Start(next))
        .map_err(|e| error(path, ErrorKind::Io, &e.to_string()))?;
    Ok(next)
}

struct Header {
    rate: u32,
    channels: u8,
    bytes: usize,
    samples: u64,
    side: usize,
}

fn header(path: &Path, h: [u8; 4]) -> Result<Header, DiscError> {
    let version = (h[1] >> 3) & 3;
    let layer = (h[1] >> 1) & 3;
    if h[0] != 0xff || h[1] & 0xe0 != 0xe0 || version == 1 || layer == 0 || h[2] & 0x0c == 0x0c {
        return Err(error(
            path,
            ErrorKind::DecodeCorrupt,
            "invalid MPEG frame header",
        ));
    }
    if layer != 1 {
        return Err(error(
            path,
            ErrorKind::UnsupportedFormat,
            "MPEG layer I/II is unsupported",
        ));
    }
    let bitrate_index = usize::from(h[2] >> 4);
    if bitrate_index == 0 {
        return Err(error(
            path,
            ErrorKind::UnsupportedFormat,
            "free-format MP3 is unsupported",
        ));
    }
    let bitrates = if version == 3 {
        [
            0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0,
        ]
    } else {
        [
            0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0,
        ]
    };
    let bitrate = bitrates[bitrate_index];
    if bitrate == 0 {
        return Err(error(
            path,
            ErrorKind::DecodeCorrupt,
            "invalid MPEG bitrate",
        ));
    }
    let divisor = match version {
        3 => 1,
        2 => 2,
        _ => 4,
    };
    let rate = [44_100, 48_000, 32_000][usize::from((h[2] >> 2) & 3)] / divisor;
    let samples = if version == 3 { 1152 } else { 576 };
    let bytes =
        (if version == 3 { 144_000 } else { 72_000 }) * bitrate / rate + u32::from((h[2] >> 1) & 1);
    let channels = if h[3] >> 6 == 3 { 1 } else { 2 };
    let side: u8 = match (version == 3, channels) {
        (true, 1) => 17,
        (true, _) => 32,
        (false, 1) => 9,
        (false, _) => 17,
    };
    // The pinned backend locates Xing immediately after header + side-info.
    if bytes < 4 + u32::from(side) {
        return Err(error(
            path,
            ErrorKind::DecodeCorrupt,
            "MPEG frame too short",
        ));
    }
    Ok(Header {
        rate,
        channels,
        bytes: usize::try_from(bytes)
            .map_err(|_| error(path, ErrorKind::ArithmeticOverflow, "MPEG length"))?,
        samples,
        side: usize::from(side),
    })
}

type XingFields = (Option<u32>, Option<(u32, u32)>);

fn xing(path: &Path, frame: &[u8], at: usize) -> Result<XingFields, DiscError> {
    let mut offset = at + 8;
    let flags = word(path, frame, at + 4)?;
    if flags & !15 != 0 {
        return Err(error(path, ErrorKind::InvalidTrim, "unknown Xing flags"));
    }
    let frames = if flags & 1 != 0 {
        let n = word(path, frame, offset)?;
        offset += 4;
        Some(n)
    } else {
        None
    };
    for (flag, size) in [(2, 4), (4, 100), (8, 4)] {
        if flags & flag != 0 {
            offset += size;
        }
    }
    if offset > frame.len() {
        return Err(error(path, ErrorKind::InvalidTrim, "truncated Xing fields"));
    }
    let extension = &frame[offset..];
    let trim = if extension.starts_with(b"LAME")
        || extension.starts_with(b"Lavf")
        || extension.starts_with(b"Lavc")
    {
        if extension.len() < 24 || frames.is_none() {
            return Err(error(
                path,
                ErrorKind::InvalidTrim,
                "incomplete LAME trim declaration",
            ));
        }
        let bits = u32::from_be_bytes([0, extension[21], extension[22], extension[23]]);
        Some((bits >> 12, bits & 4095))
    } else {
        None
    };
    Ok((frames, trim))
}

fn word(path: &Path, bytes: &[u8], at: usize) -> Result<u32, DiscError> {
    let raw = bytes
        .get(at..at + 4)
        .ok_or_else(|| error(path, ErrorKind::InvalidTrim, "truncated Xing tag"))?;
    Ok(u32::from_be_bytes(raw.try_into().map_err(|_| {
        error(path, ErrorKind::InvalidTrim, "Xing field")
    })?))
}

fn read(file: &mut File, path: &Path, bytes: &mut [u8]) -> Result<(), DiscError> {
    file.read_exact(bytes).map_err(|e| {
        error(
            path,
            if e.kind() == std::io::ErrorKind::UnexpectedEof {
                ErrorKind::DecodeTruncated
            } else {
                ErrorKind::Io
            },
            &e.to_string(),
        )
    })
}

fn error(path: &Path, kind: ErrorKind, detail: &str) -> DiscError {
    DiscError::new(kind, format!("{}: {detail}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(bytes: &[u8]) -> Result<Structure, DiscError> {
        use std::io::Write;
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(bytes).unwrap();
        inspect(&mut file, Path::new("synthetic.mp3"), &|| false)
    }

    #[test]
    fn tag_bytes_in_audio_are_not_metadata() {
        for crc in [false, true] {
            for tag in [b"Xing", b"Info", b"VBRI"] {
                for tagged_frame in [0, 1] {
                    let mut bytes = vec![0; 417 * 2];
                    for frame in bytes.as_chunks_mut::<417>().0 {
                        frame[..4].copy_from_slice(&[0xff, if crc { 0xfa } else { 0xfb }, 0x90, 0]);
                    }
                    let start = tagged_frame * 417;
                    bytes[start + if crc { 6 } else { 4 }] = 1;
                    bytes[start + 36..start + 40].copy_from_slice(tag);
                    assert_eq!(scan(&bytes).unwrap().samples, 2304);
                }
            }
        }
    }

    #[test]
    fn zero_side_info_still_identifies_tags_with_or_without_crc() {
        for crc in [false, true] {
            for tag in [b"Xing", b"Info", b"VBRI"] {
                let mut bytes = vec![0; 417 * 2];
                for frame in bytes.as_chunks_mut::<417>().0 {
                    frame[..4].copy_from_slice(&[0xff, if crc { 0xfa } else { 0xfb }, 0x90, 0]);
                    if crc {
                        frame[4..6].copy_from_slice(&[0x12, 0x34]);
                    }
                }
                bytes[36..40].copy_from_slice(tag);
                if tag == b"VBRI" {
                    assert_eq!(
                        scan(&bytes).err().unwrap().kind(),
                        ErrorKind::UnsupportedFormat
                    );
                } else {
                    assert_eq!(scan(&bytes).unwrap().samples, 1152);
                }
            }
        }
    }

    #[test]
    fn partial_header_before_id3v1_is_truncated() {
        for tail in 1..4 {
            let mut bytes = vec![0; 417 * 2 + tail + 128];
            for start in [0, 417] {
                bytes[start..start + 4].copy_from_slice(&[0xff, 0xfb, 0x90, 0]);
            }
            bytes[417 * 2 + tail..417 * 2 + tail + 3].copy_from_slice(b"TAG");
            assert_eq!(
                scan(&bytes).err().unwrap().kind(),
                ErrorKind::DecodeTruncated
            );
        }
    }

    #[test]
    fn reserved_layer_is_corrupt() {
        assert_eq!(
            header(Path::new("reserved"), [0xff, 0xf9, 0x90, 0])
                .err()
                .unwrap()
                .kind(),
            ErrorKind::DecodeCorrupt
        );
    }

    #[test]
    fn low_bitrate_mpeg2_frames_need_not_fit_a_metadata_tag() {
        // MPEG-2 Layer III, 8 kbps, 24 kHz, stereo: 24 encoded bytes.
        let parsed = header(Path::new("low-rate"), [0xff, 0xf3, 0x14, 0]).unwrap();
        assert_eq!(parsed.bytes, 24);
        assert_eq!(parsed.rate, 24_000);
        assert_eq!(parsed.samples, 576);
    }
}
