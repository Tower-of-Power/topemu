// SPDX-License-Identifier: MPL-2.0
//! Mode 1 framing, data sector checks, position subcode and the canonical fingerprint.
//!
//! EDC and the two Reed–Solomon parity words follow ECMA-130: the EDC is the
//! reflected CRC over sync through user data, and each P/Q word uses the
//! GF(2^8) polynomial 0x11d. Q-channel CRC is ECMA-130 CRC-16 polynomial
//! 0x1021, initial zero, MSB first, then complemented.

use sha2::{Digest, Sha256};
use top_core::{CdSector, CdToc};
use top_disc::mode2::{self, EdcCheck, Form, SectorFormat};

use super::error::{DiscError, ErrorKind};
use super::model::{BuiltDisc, BuiltTrack};

pub(crate) const SECTOR: usize = 2352;
pub(crate) const PAYLOAD: usize = 2048;
pub(super) const SYNC: [u8; 12] = [
    0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00,
];

fn twice(x: u8) -> u8 {
    let shifted = u16::from(x) << 1;
    let mixed = if x & 0x80 == 0 {
        shifted
    } else {
        shifted ^ 0x11d
    };
    // The polynomial's high bit cancels the overflow out of a byte.
    u8::try_from(mixed).unwrap_or_default()
}

fn div_three(key: u8) -> u8 {
    use std::sync::OnceLock;
    static TABLE: OnceLock<[u8; 256]> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut out = [0u8; 256];
        for byte in 0..=255u8 {
            let index = usize::from(byte ^ twice(byte));
            out[index] = byte;
        }
        out
    });
    table[usize::from(key)]
}

fn parity(bytes: impl IntoIterator<Item = u8>) -> (u8, u8) {
    let (mut sum, mut weighted) = (0u8, 0u8);
    for byte in bytes {
        sum ^= byte;
        weighted = twice(weighted) ^ byte;
    }
    let a = div_three(sum ^ twice(twice(weighted)));
    (a, sum ^ a)
}

/// EDC over `data`, little-endian on the wire.
pub(crate) fn edc(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            if crc & 1 == 0 {
                crc >>= 1;
            } else {
                crc = (crc >> 1) ^ 0xd801_8001;
            }
        }
    }
    crc
}

fn ecc(sector: &mut [u8; SECTOR]) {
    for lane in 0..2 {
        for col in 0..43 {
            let start = 12 + lane + 2 * col;
            let (a, b) = parity(
                (0..)
                    .map(|i| start + i * 86)
                    .take_while(|offset| *offset < 2076)
                    .map(|offset| sector[offset]),
            );
            sector[2076 + 2 * col + lane] = a;
            sector[2162 + 2 * col + lane] = b;
        }
        for row in 0..26 {
            let (a, b) = parity((0..43).map(|i| {
                let word = (44 * i + 43 * row) % 1118;
                sector[12 + lane + 2 * word]
            }));
            sector[2248 + 2 * row + lane] = a;
            sector[2300 + 2 * row + lane] = b;
        }
    }
}

pub(crate) fn bcd(n: u32) -> Result<u8, DiscError> {
    if n > 99 {
        return Err(DiscError::new(
            ErrorKind::ArithmeticOverflow,
            format!("BCD field {n} does not fit in two digits"),
        ));
    }
    let value = (n / 10) * 16 + (n % 10);
    u8::try_from(value).map_err(|_| {
        DiscError::new(
            ErrorKind::ArithmeticOverflow,
            format!("BCD field {n} exceeded one byte"),
        )
    })
}

fn put_msf(out: &mut [u8], frames: u32) -> Result<(), DiscError> {
    out[0] = bcd(frames / 4500)?;
    out[1] = bcd((frames / 75) % 60)?;
    out[2] = bcd(frames % 75)?;
    Ok(())
}

/// CRC-16, polynomial 0x1021, initial zero, MSB first, then complemented.
pub(crate) fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            if crc & 0x8000 == 0 {
                crc <<= 1;
            } else {
                crc = (crc << 1) ^ 0x1021;
            }
        }
    }
    !crc
}

pub(crate) fn cook_mode1(payload: &[u8], absolute: u32) -> Result<[u8; SECTOR], DiscError> {
    if payload.len() != PAYLOAD {
        return Err(DiscError::new(
            ErrorKind::InvalidTimeline,
            format!(
                "cooked sector at absolute {absolute} had {} payload bytes",
                payload.len()
            ),
        ));
    }
    let mut sector = [0u8; SECTOR];
    sector[..12].copy_from_slice(&SYNC);
    put_msf(&mut sector[12..15], absolute)?;
    sector[15] = 1;
    sector[16..16 + PAYLOAD].copy_from_slice(payload);
    seal_mode1(&mut sector);
    Ok(sector)
}

/// An empty sector of a data track's virtual gap.
pub(crate) fn virtual_data(absolute: u32, mode2: bool) -> Result<[u8; SECTOR], DiscError> {
    if !mode2 {
        return cook_mode1(&[0u8; PAYLOAD], absolute);
    }
    let mut msf = [0; 3];
    put_msf(&mut msf, absolute)?;
    Ok(virtual_mode2(msf))
}

pub(super) fn virtual_mode2(msf: [u8; 3]) -> [u8; SECTOR] {
    let mut sector = [0u8; SECTOR];
    sector[..12].copy_from_slice(&SYNC);
    sector[12..15].copy_from_slice(&msf);
    sector[15] = mode2::MODE;
    sector[18] = mode2::SUBMODE_FORM2;
    sector[22] = mode2::SUBMODE_FORM2;
    mode2::seal_form2(&mut sector);
    sector
}

pub(crate) fn virtual_audio() -> [u8; SECTOR] {
    [0u8; SECTOR]
}

fn seal_mode1(sector: &mut [u8; SECTOR]) {
    let crc = edc(&sector[..2064]);
    sector[2064..2068].copy_from_slice(&crc.to_le_bytes());
    ecc(sector);
}

/// What is wrong with a stored data sector of a track of this mode.
pub(crate) fn header_anomaly(
    raw: &[u8; SECTOR],
    absolute: u32,
    mode2: bool,
) -> Result<Option<String>, DiscError> {
    let mut msf = [0; 3];
    put_msf(&mut msf, absolute)?;
    Ok(check_header(raw, absolute, mode2, msf))
}

pub(super) fn check_header(
    raw: &[u8; SECTOR],
    absolute: u32,
    mode2: bool,
    msf: [u8; 3],
) -> Option<String> {
    let mut reasons = Vec::new();
    if raw[..12] != SYNC {
        reasons.push("sync");
    }
    if raw[12..15] != msf {
        reasons.push("address");
    }
    if raw[15] != if mode2 { mode2::MODE } else { 1 } {
        reasons.push("mode");
    }
    if mode2 {
        mode2_codes(raw, &mut reasons);
    } else {
        let stored_edc = u32::from_le_bytes([raw[2064], raw[2065], raw[2066], raw[2067]]);
        if stored_edc != edc(&raw[..2064]) {
            reasons.push("edc");
        }
        let mut rebuilt = *raw;
        ecc(&mut rebuilt);
        if rebuilt[2076..] != raw[2076..] {
            reasons.push("ecc");
        }
    }
    if reasons.is_empty() {
        None
    } else {
        Some(format!(
            "MODE{}/2352 absolute {absolute} kept anomalous {}",
            if mode2 { 2 } else { 1 },
            reasons.join("+")
        ))
    }
}

/// Checks the codes of a Mode 2 sector. Only its two forms have any; a
/// damaged sync, mode or subheader leaves the form unknown.
fn mode2_codes(raw: &[u8; SECTOR], reasons: &mut Vec<&'static str>) {
    let form = match mode2::format(raw) {
        SectorFormat::Mode2Form1 => Form::One,
        SectorFormat::Mode2Form2 => Form::Two,
        _ => return,
    };
    if mode2::check_edc(raw, form) == EdcCheck::Mismatch {
        reasons.push("edc");
    }
    if form == Form::One {
        // The correction code counts the header as zero.
        let mut rebuilt = *raw;
        rebuilt[mode2::HEADER_OFFSET..mode2::SUBHEADER_OFFSET].fill(0);
        ecc(&mut rebuilt);
        if rebuilt[mode2::FORM1_ECC_OFFSET..] != raw[mode2::FORM1_ECC_OFFSET..] {
            reasons.push("ecc");
        }
    }
}

struct Position {
    pause: bool,
    index: u8,
    relative: u32,
}

fn position(track: &BuiltTrack, absolute: u32) -> Result<Position, DiscError> {
    if absolute < track.index_one {
        return Ok(Position {
            pause: true,
            index: 0,
            relative: track.index_one - absolute,
        });
    }
    let post = track.index_one.checked_add(track.program).ok_or_else(|| {
        DiscError::new(
            ErrorKind::ArithmeticOverflow,
            format!("track {} program end overflowed", track.number),
        )
    })?;
    if absolute < post {
        return Ok(Position {
            pause: false,
            index: program_index(track, absolute),
            relative: absolute - track.index_one,
        });
    }
    Ok(Position {
        pause: true,
        index: last_index(track),
        relative: absolute - track.index_one,
    })
}

fn program_index(track: &BuiltTrack, absolute: u32) -> u8 {
    let mut index = 1u8;
    for point in &track.indices {
        if point.number >= 1 && point.absolute <= absolute {
            index = point.number;
        }
    }
    index
}

fn last_index(track: &BuiltTrack) -> u8 {
    track
        .indices
        .iter()
        .map(|point| point.number)
        .filter(|number| *number >= 1)
        .max()
        .unwrap_or(1)
}

pub(crate) fn write_subcode(sectors: &mut [CdSector], built: &BuiltDisc) -> Result<(), DiscError> {
    for (offset, sector) in sectors.iter_mut().enumerate() {
        let absolute = u32::try_from(offset).map_err(|_| {
            DiscError::new(ErrorKind::ArithmeticOverflow, "sector index exceeded u32")
        })?;
        if !built.gap_at(absolute) {
            sector.subcode = subcode(&built.tracks, absolute)?;
        }
    }
    Ok(())
}

pub(crate) fn subcode(tracks: &[BuiltTrack], absolute: u32) -> Result<[u8; 96], DiscError> {
    position_subcode(tracks, absolute, false)
}

pub(super) fn gdrom_subcode(tracks: &[BuiltTrack], absolute: u32) -> Result<[u8; 96], DiscError> {
    position_subcode(tracks, absolute, true)
}

fn position_subcode(
    tracks: &[BuiltTrack],
    absolute: u32,
    gdrom: bool,
) -> Result<[u8; 96], DiscError> {
    let track = track_at(tracks, absolute)?;
    let pos = position(track, absolute)?;
    let q = q_bytes(
        track.control,
        track.number,
        pos.index,
        pos.relative,
        absolute,
        gdrom,
    )?;
    Ok(pack_subcode(pos.pause, &q))
}

fn track_at(tracks: &[BuiltTrack], absolute: u32) -> Result<&BuiltTrack, DiscError> {
    let index = tracks.partition_point(|track| track.start <= absolute);
    tracks.get(index.wrapping_sub(1)).ok_or_else(|| {
        DiscError::new(
            ErrorKind::InvalidTimeline,
            format!("absolute {absolute} is outside every track"),
        )
    })
}

fn q_bytes(
    control: u8,
    track: u8,
    index: u8,
    relative: u32,
    absolute: u32,
    gdrom: bool,
) -> Result<[u8; 12], DiscError> {
    let mut q = [0u8; 12];
    q[0] = (control << 4) | 1;
    q[1] = bcd(u32::from(track))?;
    q[2] = bcd(u32::from(index))?;
    if gdrom {
        q[3..6].copy_from_slice(&top_disc::gdrom_msf(relative));
        q[7..10].copy_from_slice(&top_disc::gdrom_msf(absolute));
    } else {
        put_msf(&mut q[3..6], relative)?;
        put_msf(&mut q[7..10], absolute)?;
    }
    let crc = crc16(&q[..10]);
    q[10] = high_byte(crc);
    q[11] = low_byte(crc);
    Ok(q)
}

fn high_byte(value: u16) -> u8 {
    u8::try_from(value >> 8).unwrap_or_default()
}

fn low_byte(value: u16) -> u8 {
    u8::try_from(value & 0xff).unwrap_or_default()
}

fn pack_subcode(pause: bool, q: &[u8; 12]) -> [u8; 96] {
    let mut out = [0u8; 96];
    let p = u8::from(pause) << 7;
    for i in 0..96 {
        let qbit = (q[i / 8] >> (7 - (i % 8))) & 1;
        out[i] = p | (qbit << 6);
    }
    out
}

pub(crate) fn fingerprint(
    built: &BuiltDisc,
    toc: &CdToc,
    sectors: &[CdSector],
) -> Result<[u8; 32], DiscError> {
    if u32_len(sectors.len())? != built.lead_out {
        return Err(DiscError::new(
            ErrorKind::InvalidTimeline,
            "fingerprint sector count disagrees with lead-out",
        ));
    }
    let mut hash = fingerprint_prefix(built, toc)?;
    for (absolute, sector) in (0..built.lead_out).zip(sectors) {
        hash.update([u8::from(
            built.track_at(absolute).is_some_and(|track| track.data),
        )]);
        hash.update(sector.raw);
        hash.update(sector.subcode);
    }
    Ok(hash.finalize().into())
}

pub(super) struct TimelineHasher {
    canonical: Sha256,
    media: Sha256,
}

impl TimelineHasher {
    pub fn new(built: &BuiltDisc, toc: &CdToc) -> Result<Self, DiscError> {
        Ok(Self {
            canonical: fingerprint_prefix(built, toc)?,
            media: Sha256::new(),
        })
    }

    pub fn push(&mut self, frame: &top_core::Frame) {
        self.canonical
            .update([u8::from(frame.kind == top_core::SectorKind::Mode1)]);
        self.canonical.update(frame.raw);
        self.canonical.update(frame.subcode);
        self.media.update(frame.raw);
        self.media.update(frame.subcode);
    }

    pub fn finish(self) -> ([u8; 32], [u8; 32]) {
        (
            self.canonical.finalize().into(),
            self.media.finalize().into(),
        )
    }
}

pub(crate) fn fingerprint_prefix(built: &BuiltDisc, toc: &CdToc) -> Result<Sha256, DiscError> {
    let mut hash = Sha256::new();
    hash.update(b"TOP-CD-CANON\0");
    let density_layout = toc.layout().filter(|layout| layout.density().is_some());
    let version = if density_layout.is_some() {
        3u32
    } else if built.sessions.is_empty() {
        1u32
    } else {
        2u32
    };
    hash.update(version.to_le_bytes());
    let tracks = &built.tracks;
    let lead_out = built.lead_out;
    hash.update(0u32.to_le_bytes());
    hash.update(lead_out.to_le_bytes());
    hash.update(u32_len(tracks.len())?.to_le_bytes());
    for track in tracks {
        hash.update([track.number]);
        hash.update([track.control]);
        hash.update(track.start.to_le_bytes());
        hash.update(track.index_one.to_le_bytes());
        hash.update(u32_len(track.indices.len())?.to_le_bytes());
        for point in &track.indices {
            hash.update([point.number]);
            hash.update(point.absolute.to_le_bytes());
        }
    }
    if let Some(layout) = density_layout {
        hash.update(layout.identity_bytes());
    } else if version == 2 {
        let layout = toc.layout().ok_or_else(|| {
            DiscError::new(
                ErrorKind::InvalidTimeline,
                "session identity requires a CD layout",
            )
        })?;
        hash.update(u32_len(layout.sessions().len())?.to_le_bytes());
        for session in layout.sessions() {
            hash.update([session.first_track, session.last_track]);
            hash.update(session.start.to_le_bytes());
            hash.update(session.lead_out.to_le_bytes());
        }
        for track in layout.tracks() {
            hash.update(track.stored_start.to_le_bytes());
            hash.update(track.program_end.to_le_bytes());
            hash.update(track.raw_program_end.to_le_bytes());
            hash.update(track.end.to_le_bytes());
            for status in [track.virtual_pregap, track.stored_pregap] {
                hash.update([match status {
                    top_core::CdRawStatus::Stored => 1,
                    top_core::CdRawStatus::Synthesized => 2,
                    top_core::CdRawStatus::Unavailable => 3,
                }]);
            }
        }
    }
    hash.update(lead_out.to_le_bytes());
    Ok(hash)
}

fn u32_len(len: usize) -> Result<u32, DiscError> {
    u32::try_from(len).map_err(|_| {
        DiscError::new(
            ErrorKind::ArithmeticOverflow,
            "a counted length did not fit in u32",
        )
    })
}

pub(crate) fn toc_from(
    toc: CdToc,
    sectors: Vec<CdSector>,
    fingerprint: [u8; 32],
) -> Result<CdToc, DiscError> {
    Ok(toc
        .with_sectors(sectors.into_boxed_slice())
        .ok_or_else(|| {
            DiscError::new(
                ErrorKind::InvalidTimeline,
                "sector count did not match the lead-out",
            )
        })?
        .with_fingerprint(fingerprint))
}
