// SPDX-License-Identifier: MPL-2.0
//! QON1 indexed video container writer per `crates/top-content/src/mmi/mod.rs` notes 5-8.
//!
//! Layout (all multibyte integers unsigned little-endian):
//! - `0..4`: ASCII `qon1`
//! - `4..8`: `width: u32`
//! - `8..12`: `height: u32`
//! - `12`: `channels: u8` (`3` or `4`)
//! - `13`: `colorspace: u8` (`0` = sRGB, `1` = linear)
//! - `14..16`: `flags: u16` (bit 0 = interframe, bit 1 = loop)
//! - `16..20`: `picture_count: u32` (`N > 0`)
//! - `20..24`: `duration_us: u32`
//! - `24..24 + 8*N`: index entries (`u64`: low 48 bits offset relative to
//!   `24 + 8*N`, high 16 bits picture flags)
//! - `24 + 8*N..`: length-prefixed QOI2 picture payloads (`u32` byte length
//!   followed by QOI2 payload bytes)

use std::io::{self, Write};

use crate::qoi2;

/// Standard QON1 magic bytes.
pub const QON_MAGIC: [u8; 4] = *b"qon1";

/// Fixed QON header byte length.
pub const QON_HEADER_LEN: u64 = 24;

/// Default NTSC picture duration in microseconds (`round(1001 / 30000 * 1e6)`).
pub const DEFAULT_NTSC_DURATION_US: u32 = 33_367;

/// QON picture flag marking interframe dependency (must be rejected by reader).
pub const QON_PIC_FLAG_INTERFRAME: u16 = 0x8000;

/// QON header metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QonHeader {
    /// Picture width in pixels.
    pub width: u32,
    /// Picture height in pixels.
    pub height: u32,
    /// Channel count (`3` = RGB, `4` = RGBA).
    pub channels: u8,
    /// Colour space (`0` = sRGB, `1` = linear).
    pub colorspace: u8,
    /// Header flags (bit 0 = interframe, bit 1 = loop).
    pub flags: u16,
    /// Total picture count `N`.
    pub picture_count: u32,
    /// Duration metadata in microseconds.
    pub duration_us: u32,
}

/// Optional deliberate corruption applied when serializing a QON stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QonMutation {
    /// Emit a valid QON1 stream.
    #[default]
    None,
    /// Replace `qon1` magic with `qon0`.
    BadMagic,
    /// Set bit 0 (interframe) in the QON file header flags.
    HeaderInterframeFlag,
    /// Set picture flag `0x8000` (interframe) on the specified picture index.
    PictureInterframeFlag(usize),
    /// Truncate the stream inside the `8 * N` index table.
    TruncateIndex,
    /// Set picture 0's index offset past the end of the QON member.
    OutOfBoundsOffset,
    /// Make picture 1 overlap picture 0's record bytes.
    OverlappingRecords,
    /// Truncate the QOI2 payload of the specified picture.
    TruncatePicture(usize),
    /// Replace the specified picture with a QOI2 run that overshoots the raster.
    RunPastEndPicture(usize),
    /// Append trailing bytes after a complete QOI2 picture raster.
    TrailingPayloadPicture(usize),
}

/// Writes a QON1 container from pre-encoded QOI2 picture payloads directly to `w`.
///
/// # Errors
///
/// Returns any underlying I/O error or an error if an offset exceeds 48 bits or
/// a picture payload exceeds `u32::MAX` bytes.
#[allow(clippy::missing_panics_doc)]
pub fn write_qon<W: Write + ?Sized>(
    w: &mut W,
    header: QonHeader,
    payloads: &[Vec<u8>],
    mutation: QonMutation,
) -> io::Result<()> {
    let magic = if mutation == QonMutation::BadMagic {
        *b"qon0"
    } else {
        QON_MAGIC
    };
    let flags = if mutation == QonMutation::HeaderInterframeFlag {
        header.flags | 0x0001
    } else {
        header.flags
    };

    // Build possibly-mutated payload slice views.
    let mut mutated_buf: Option<(usize, Vec<u8>)> = None;
    match mutation {
        QonMutation::TruncatePicture(idx) if idx < payloads.len() => {
            mutated_buf = Some((idx, qoi2::mutate_truncate(&payloads[idx])));
        }
        QonMutation::RunPastEndPicture(idx) if idx < payloads.len() => {
            mutated_buf = Some((idx, qoi2::mutate_run_past_end(header.width, header.height)));
        }
        QonMutation::TrailingPayloadPicture(idx) if idx < payloads.len() => {
            mutated_buf = Some((idx, qoi2::mutate_trailing_payload(&payloads[idx])));
        }
        _ => {}
    }

    let payload_for = |i: usize| -> &[u8] {
        if let Some((midx, ref buf)) = mutated_buf
            && midx == i
        {
            return buf.as_slice();
        }
        payloads[i].as_slice()
    };

    // Compute index entries.
    let mut index_entries: Vec<u64> = Vec::with_capacity(payloads.len());
    let mut rel_offset: u64 = 0;
    for i in 0..payloads.len() {
        if rel_offset > 0x0000_FFFF_FFFF_FFFF {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "QON picture offset exceeds 48 bits",
            ));
        }
        let pic_flags: u16 = match mutation {
            QonMutation::PictureInterframeFlag(target) if target == i => QON_PIC_FLAG_INTERFRAME,
            _ => 0,
        };
        let entry = (rel_offset & 0x0000_FFFF_FFFF_FFFF) | (u64::from(pic_flags) << 48);
        index_entries.push(entry);

        let len = payload_for(i).len() as u64;
        if len > u64::from(u32::MAX) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "QOI2 picture payload exceeds u32::MAX",
            ));
        }
        rel_offset = rel_offset
            .checked_add(4 + len)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "QON size overflow"))?;
    }

    let total_records_bytes = rel_offset;
    if mutation == QonMutation::OutOfBoundsOffset
        && let Some(first) = index_entries.first_mut()
    {
        let bad_off = (total_records_bytes + 4096) & 0x0000_FFFF_FFFF_FFFF;
        *first = bad_off;
    }
    if mutation == QonMutation::OverlappingRecords && index_entries.len() >= 2 {
        // Point picture 1 into the middle of picture 0's record.
        index_entries[1] = 2;
    }

    // Write 24-byte header.
    w.write_all(&magic)?;
    w.write_all(&header.width.to_le_bytes())?;
    w.write_all(&header.height.to_le_bytes())?;
    w.write_all(&[header.channels, header.colorspace])?;
    w.write_all(&flags.to_le_bytes())?;
    w.write_all(&header.picture_count.to_le_bytes())?;
    w.write_all(&header.duration_us.to_le_bytes())?;

    // Write index table (possibly truncated).
    let mut index_bytes = Vec::with_capacity(index_entries.len() * 8);
    for entry in &index_entries {
        index_bytes.extend_from_slice(&entry.to_le_bytes());
    }
    if mutation == QonMutation::TruncateIndex {
        let cut = (index_bytes.len() / 2)
            .max(1)
            .min(index_bytes.len().saturating_sub(1));
        w.write_all(&index_bytes[..cut])?;
        return Ok(());
    }
    w.write_all(&index_bytes)?;

    // Write length-prefixed QOI2 picture records.
    for i in 0..payloads.len() {
        let data = payload_for(i);
        let len = u32::try_from(data.len()).expect("checked <= u32::MAX");
        w.write_all(&len.to_le_bytes())?;
        w.write_all(data)?;
    }

    Ok(())
}
