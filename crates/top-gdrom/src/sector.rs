// SPDX-License-Identifier: MPL-2.0
//! Which bytes of a 2,352-byte sector a read packet returns.
//!
//! Byte 1 of the read packets holds the parts wanted (bits 7..4: header,
//! subheader, data, other) and the sector type expected (bits 3..1).
//! Official \[2] §8.2 of the crate header, `CD_READ`.
//!
//! | Type | Accepts | Data part |
//! |---|---|---|
//! | 0 | any, but Mode 2 only on an XA disc | by the sector |
//! | 1 | audio | 2,352 bytes, whatever the parts say |
//! | 2 | Mode 1 | 2,048 |
//! | 3 | Mode 2, either form | subheader and the rest, 2,336 |
//! | 4 | Mode 2 form 1 | 2,048 |
//! | 5 | Mode 2 form 2 | 2,324 |
//! | 6 | Mode 2, refused on an XA disc | 2,336 |
//!
//! The "other" part returns the whole sector. The parts must be next to
//! each other on the disc, so a header with data needs the subheader too in
//! a sector that has one.
//!
//! For type 3 the document says that dummy bytes follow the data, "28" for
//! form 1 and 4 for form 2. The sector is 2,336 bytes long, which needs 280
//! for form 1: 28 is read here as a misprint. The bytes returned in that
//! place are the ones on the disc (choice, U-5265).

use core::ops::Range;

use top_disc::{Frame, SectorKind};

use crate::sense::Sense;

/// Length of a sector.
pub const SECTOR_LEN: usize = 2352;

const HEADER: u8 = 8;
const SUBHEADER: u8 = 4;
const DATA: u8 = 2;
const OTHER: u8 = 1;

/// Offset of the mode byte in the header and of the submode in the
/// subheader, and the submode bit of form 2.
const MODE: usize = 15;
const SUBMODE: usize = 18;
const SUBMODE_FORM2: u8 = 0x20;

/// The part of `frame` that a read packet with this byte 1 returns. `xa`
/// says that the disc is a CD-ROM XA.
///
/// # Errors
/// The sense of a type that does not match, or of parts that cannot be
/// combined.
pub fn select(frame: &Frame, byte1: u8, xa: bool) -> Result<Range<usize>, Sense> {
    let expected = byte1 >> 1 & 7;
    let parts = byte1 >> 4;
    if expected == 7 {
        return Err(Sense::INVALID_FIELD);
    }
    if frame.kind == SectorKind::Audio {
        return match expected {
            0 | 1 => Ok(0..SECTOR_LEN),
            _ => Err(Sense::WRONG_MODE),
        };
    }
    let form2 = frame.raw[SUBMODE] & SUBMODE_FORM2 != 0;
    // The length of the data part, from its first byte.
    let (first, data) = match (frame.raw[MODE], expected) {
        (1, 0 | 2) => (16, 2048),
        (2, 3) => (16, 2336),
        (2, 6) if !xa => (16, 2336),
        (2, 0 | 4) if xa && !form2 => (24, 2048),
        (2, 0 | 5) if xa && form2 => (24, 2324),
        _ => return Err(Sense::WRONG_MODE),
    };
    if parts & OTHER != 0 {
        return Ok(0..SECTOR_LEN);
    }
    let (header, data_wanted) = (parts & HEADER != 0, parts & DATA != 0);
    let sub_wanted = frame.raw[MODE] == 2 && parts & SUBHEADER != 0;
    if header && data_wanted && first == 24 && !sub_wanted {
        return Err(Sense::INVALID_FIELD);
    }
    let start = if header {
        12
    } else if sub_wanted {
        16
    } else {
        first
    };
    let end = if data_wanted {
        first + data
    } else if sub_wanted {
        24
    } else if header {
        16
    } else {
        return Err(Sense::INVALID_FIELD);
    };
    Ok(start..end)
}
