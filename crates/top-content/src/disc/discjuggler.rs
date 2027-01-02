// SPDX-License-Identifier: MPL-2.0
//! `DiscJuggler` CDI host import for Dreamcast MIL-CD.
//!
//! The file starts with the stored track sectors in order. A session and
//! track directory follows, with two little-endian 32-bit footer words.
//! The first word identifies version 2.0 (`0x80000004`), 3.0
//! (`0x80000005`) or 3.5 (`0x80000006`). The second gives the directory's
//! absolute offset for 2.0 and 3.0, or its distance from EOF for 3.5. \[1]
//!
//! 1. In this directory dialect, session and per-session track counts are
//!    read as little-endian 16-bit integers. Empty sessions have no track
//!    records. The session trailer is 12 bytes in 2.0 and 13 thereafter. \[1]
//! 2. Each track record has an optional eight-byte prefix extension and two
//!    ten-byte markers. The embedded name is length-prefixed. The fields
//!    after the name include a 19-byte reserved area, a four-byte extension
//!    tag, and eight extra bytes when that tag is `0x80000000`. The fixed
//!    89-byte suffix has 32-bit fields for pregap length at byte 2,
//!    program length at 6, mode at 16, track start at 32, total stored
//!    frames at 36 and width code at 56. In 3.0 and 3.5 the suffix is
//!    followed by five reserved bytes and a four-byte sentinel. The
//!    sentinel `0xffffffff` introduces a further 78 bytes. \[1]
//! 3. The track start is already a frame address. INDEX 01 is the recorded
//!    start plus the stored pregap. File offsets advance by the total
//!    stored frames times that track's sector width, independent of gaps
//!    between sessions. \[2]
//! 4. Width codes 0, 1, 2 and 4 identify 2,048, 2,336, 2,352 and 2,448
//!    bytes. A 2,336-byte Mode 2 sector omits the first 16 bytes of the
//!    raw sector. The 2,448-byte width carries 96 packed P–W symbols after
//!    the complete main channel. \[1]\[3]
//!
//! Confidence is single-source for the legacy directory extensions
//! (`CDIRip` as preserved in Flycast) and corroborated for raw sector and
//! subcode sizes by libMirage and the `DiscJuggler` manual. Synthetic tests
//! exercise the three footer versions without redistributing disc data.
//!
//! ## References
//!
//! 1. [Flycast/CDIRip directory reader](https://github.com/flyinghead/flycast/blob/b515623c6a88a10b76417891119cbe5c02faee23/core/deps/chdpsr/cdipsr.cpp#L37-L157)
//!    and [version words](https://github.com/flyinghead/flycast/blob/b515623c6a88a10b76417891119cbe5c02faee23/core/deps/chdpsr/cdipsr.h#L37-L39).
//! 2. [Flycast CDI timeline and file offsets](https://github.com/flyinghead/flycast/blob/b515623c6a88a10b76417891119cbe5c02faee23/core/imgread/cdi.cpp#L101-L149).
//! 3. [libMirage CDI image reader](https://github.com/cdemu/cdemu/blob/3b3bb8ca01f48233cc04902a0fafe60308f3961e/libmirage/images/image-cdi/parser.c)
//!    and [DiscJuggler Help, Advanced settings](https://support.discmakers.com/hc/en-us/article_attachments/202884237/DJManual.pdf#page=83).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use top_core::{CdRawStatus, CdSession, Frame, FrameSource, MediaFault, SectorKind};
use top_disc::subchannel::Sidecar;

use super::coding::{self, TimelineHasher};
use super::embedded::FileRange;
use super::import::{
    CANCEL_STRIDE, ImportOptions, ResidentDisc, ensure_running, identity_step, io_at,
    manifest_without_members,
};
use super::model::{BuiltDisc, BuiltTrack, FileRecord, IndexPoint};
use super::source::{HashingFile, device_inode};
use super::{DiscError, ErrorKind, LEAD_OUT_LIMIT, family, sidecar};

const MAX_DIRECTORY: u64 = 1024 * 1024;
const TRACK_MARKER: [u8; 10] = [0, 0, 1, 0, 0, 0, 255, 255, 255, 255];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Version {
    V2,
    V3,
    V35,
}

impl Version {
    const fn label(self) -> &'static str {
        match self {
            Self::V2 => "DiscJuggler 2.0",
            Self::V3 => "DiscJuggler 3.0",
            Self::V35 => "DiscJuggler 3.5",
        }
    }
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(count)?;
        self.0 = tail;
        Some(head)
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
}

struct Image {
    version: Version,
    built: BuiltDisc,
    widths: Vec<usize>,
    offsets: Vec<u64>,
}

struct Record {
    start: u32,
    pregap: u32,
    program: u32,
    total: u32,
    mode: u32,
    width: usize,
}

fn record(bytes: &mut Bytes<'_>, version: Version) -> Option<Record> {
    if bytes.u32()? != 0 {
        bytes.take(8)?;
    }
    if bytes.take(10)? != TRACK_MARKER || bytes.take(10)? != TRACK_MARKER {
        return None;
    }
    bytes.take(4)?;
    let name = usize::from(bytes.take(1)?[0]);
    bytes.take(name + 19)?;
    if bytes.u32()? == 0x8000_0000 {
        bytes.take(8)?;
    }
    let fields = bytes.take(89)?;
    let read = |offset| Bytes(fields.get(offset..)?).u32();
    let (pregap, program, mode) = (read(2)?, read(6)?, read(16)?);
    let (start, total) = (read(32)?, read(36)?);
    let width = match (mode, read(56)?) {
        (1, 0) => 2048,
        (2, 1) => 2336,
        (0..=2, 2) => 2352,
        (0..=2, 4) => 2448,
        _ => return None,
    };
    if version != Version::V2 {
        bytes.take(5)?;
        if bytes.u32()? == u32::MAX {
            bytes.take(78)?;
        }
    }
    if program == 0 || total < pregap.checked_add(program)? {
        return None;
    }
    Some(Record {
        start,
        pregap,
        program,
        total,
        mode,
        width,
    })
}

fn directory(bytes: &[u8], version: Version, data_end: u64) -> Option<Image> {
    let mut bytes = Bytes(bytes);
    let sessions = bytes.u16()?;
    if !(1..=99).contains(&sessions) {
        return None;
    }
    let mut built = BuiltDisc::default();
    let mut offsets = Vec::new();
    let mut widths = Vec::new();
    let mut offset = 0u64;
    for _ in 0..sessions {
        let count = usize::from(bytes.u16()?);
        if built.tracks.len() + count > 99 {
            return None;
        }
        let first = built.tracks.len();
        for _ in 0..count {
            let row = record(&mut bytes, version)?;
            let number = u8::try_from(built.tracks.len() + 1).ok()?;
            let end = row.start.checked_add(row.total)?;
            if end >= LEAD_OUT_LIMIT {
                return None;
            }
            offsets.push(offset);
            widths.push(row.width);
            offset += u64::from(row.total) * row.width as u64;
            if offset > data_end {
                return None;
            }
            built.lead_out = end;
            built.tracks.push(track_plan(number, &row));
        }
        bytes.take(if version == Version::V2 { 12 } else { 13 })?;
        if count != 0 {
            let start = &built.tracks[first];
            built.sessions.push(CdSession {
                first_track: start.number,
                last_track: u8::try_from(built.tracks.len()).ok()?,
                start: start.start,
                lead_out: built.lead_out,
            });
        }
    }
    (!built.tracks.is_empty()).then_some(Image {
        version,
        built,
        widths,
        offsets,
    })
}

fn track_plan(number: u8, row: &Record) -> BuiltTrack {
    let index_one = row.start + row.pregap;
    let mut indices = Vec::new();
    if row.pregap != 0 {
        indices.push(IndexPoint {
            number: 0,
            absolute: row.start,
        });
    }
    indices.push(IndexPoint {
        number: 1,
        absolute: index_one,
    });
    BuiltTrack {
        number,
        control: if row.mode == 0 { 0 } else { 4 },
        data: row.mode != 0,
        mode2: row.mode == 2,
        start: row.start,
        index_one,
        indices,
        pregap: 0,
        declared_pregap: None,
        virtual_status: CdRawStatus::Synthesized,
        stored_gap: row.pregap,
        program: row.program,
        postgap: row.total - row.pregap - row.program,
        file_index: usize::from(number) - 1,
        stored_frame: 0,
    }
}

fn read_directory(file: &mut File, path: &Path, len: u64) -> Result<Image, DiscError> {
    let footer_at = len.checked_sub(8).ok_or_else(|| invalid(path))?;
    file.seek(SeekFrom::Start(footer_at))
        .map_err(|error| io_at(path, &error))?;
    let mut footer = [0; 8];
    file.read_exact(&mut footer)
        .map_err(|error| io_at(path, &error))?;
    let mut footer = Bytes(&footer);
    let version = match footer.u32() {
        Some(0x8000_0004) => Version::V2,
        Some(0x8000_0005) => Version::V3,
        Some(0x8000_0006) => Version::V35,
        _ => return Err(invalid(path)),
    };
    let offset = u64::from(footer.u32().ok_or_else(|| invalid(path))?);
    let start = if version == Version::V35 {
        len.checked_sub(offset).ok_or_else(|| invalid(path))?
    } else {
        offset
    };
    let size = footer_at
        .checked_sub(start)
        .filter(|&size| start != 0 && (1..=MAX_DIRECTORY).contains(&size))
        .ok_or_else(|| invalid(path))?;
    file.seek(SeekFrom::Start(start))
        .map_err(|error| io_at(path, &error))?;
    let mut bytes = vec![0; usize::try_from(size).map_err(|_| invalid(path))?];
    file.read_exact(&mut bytes)
        .map_err(|error| io_at(path, &error))?;
    directory(&bytes, version, start).ok_or_else(|| invalid(path))
}

fn invalid(path: &Path) -> DiscError {
    DiscError::new(
        ErrorKind::UnsupportedFormat,
        format!(
            "{}: invalid or unsupported DiscJuggler directory",
            path.display()
        ),
    )
}

struct Source {
    path: String,
    image: Image,
    data: FileRange,
    sidecar: Option<Arc<Sidecar>>,
    identity: [u8; 32],
    digest: [u8; 32],
}

impl FrameSource for Source {
    fn identity(&self) -> [u8; 32] {
        self.identity
    }

    fn media_digest(&self) -> [u8; 32] {
        self.digest
    }

    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        let Some(track) = self.image.built.track_at(frame) else {
            *out = Frame::default();
            return Ok(());
        };
        let fault = |reason: String| MediaFault {
            frame,
            container: "DiscJuggler".into(),
            path: self.path.clone(),
            code: 0,
            reason,
        };
        let width = self.image.widths[track.file_index];
        let offset =
            self.image.offsets[track.file_index] + u64::from(frame - track.start) * width as u64;
        let mut bytes = [0; 2448];
        let bytes = &mut bytes[..width];
        *out = super::read_time::timed(|| {
            self.data
                .read_exact_at(offset, bytes)
                .map_err(|error| fault(error.to_string()))?;
            normalize(
                &self.image.built,
                track,
                frame,
                bytes,
                self.sidecar.as_deref(),
            )
            .map_err(|error| fault(error.to_string()))
        })?;
        Ok(())
    }
}

fn normalize(
    built: &BuiltDisc,
    track: &BuiltTrack,
    frame: u32,
    bytes: &[u8],
    sidecar: Option<&Sidecar>,
) -> Result<Frame, DiscError> {
    let mut raw = [0; 2352];
    match bytes.len() {
        2048 => raw = coding::cook_mode1(bytes, frame)?,
        2336 => {
            raw[..12].copy_from_slice(&top_disc::mode2::SYNC);
            raw[12..15].copy_from_slice(&top_disc::gdrom_msf(frame));
            raw[15] = top_disc::mode2::MODE;
            raw[16..].copy_from_slice(bytes);
        }
        _ => raw.copy_from_slice(&bytes[..2352]),
    }
    let mut subcode = if bytes.len() == 2448 {
        let mut packed = [0; 96];
        packed.copy_from_slice(&bytes[2352..]);
        packed
    } else {
        coding::subcode(&built.tracks, frame)?
    };
    if let Some(sidecar) = sidecar {
        sidecar.apply(frame, &mut subcode);
    }
    Ok(Frame {
        raw,
        subcode,
        kind: if track.data {
            SectorKind::Mode1
        } else {
            SectorKind::Audio
        },
    })
}

pub(super) fn open(
    path: &Path,
    options: &ImportOptions<'_>,
    preload: Option<&crate::GamePreload>,
) -> Result<ResidentDisc, DiscError> {
    let mut file = File::open(path).map_err(|error| io_at(path, &error))?;
    let before = file.metadata().map_err(|error| io_at(path, &error))?;
    let len = before.len();
    let image = read_directory(&mut file, path, len)?;
    let toc = image.built.toc(|track| {
        let raw = image.widths[track.file_index] >= 2352;
        (raw, if raw { track.program } else { 0 })
    })?;
    let sidecar = sidecar::load(path, None, &image.built)?;
    let mut hashes = TimelineHasher::new(&image.built, &toc)?;
    let mut file = super::preload::ImageReader::new(file, len, preload, options)?;
    let step = identity_step(toc.lead_out());
    let mut reader = HashingFile::start(&mut file, path, len, &[])?;
    let mut bytes = [0; 2448];
    for frame in 0..toc.lead_out() {
        if frame % CANCEL_STRIDE == 0 {
            ensure_running(options)?;
            options.report(frame, toc.lead_out());
        }
        let sector = if let Some(track) = image.built.track_at(frame) {
            let bytes = &mut bytes[..image.widths[track.file_index]];
            reader.read_exact(bytes)?;
            normalize(&image.built, track, frame, bytes, sidecar.as_deref())?
        } else {
            Frame::default()
        };
        hashes.push(&sector);
    }
    let source_hash = reader.finish()?;
    options.report(toc.lead_out(), toc.lead_out());
    drop(step);
    ensure_running(options)?;
    let after = std::fs::metadata(path).map_err(|error| io_at(path, &error))?;
    if len != after.len()
        || device_inode(&before) != device_inode(&after)
        || before.modified().ok() != after.modified().ok()
    {
        return Err(DiscError::new(
            ErrorKind::SourceChanged,
            format!(
                "{}: DiscJuggler image changed during admission",
                path.display()
            ),
        ));
    }
    let mut manifest = manifest_without_members(&image.built, &toc);
    manifest.provenance.decoder = "DiscJuggler";
    manifest.provenance.decoder_features = "";
    manifest.provenance.decoder_options = image.version.label();
    manifest.provenance.math = "lossless CD sector normalization";
    manifest.provenance.subcode_policy =
        "stored packed P-W when present, synthesized position P/Q otherwise";
    manifest.provenance.source_status = "Streaming DiscJuggler track ranges";
    manifest.provenance.files.push(FileRecord {
        cue_path: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        declared: "CDI".into(),
        probed: image.version.label().into(),
        sha256: source_hash,
        frames: image.built.tracks.iter().map(BuiltTrack::sectors).sum(),
        sample_pairs: 0,
        channels: 0,
        rate: 0,
        audio: None,
    });
    manifest.sidecar.clone_from(&sidecar);
    let (identity, digest) = hashes.finish();
    let identity = sidecar::fingerprint(identity, sidecar.as_deref());
    let source = Source {
        path: path.display().to_string(),
        image,
        data: FileRange::from_image(file, len),
        sidecar,
        identity,
        digest,
    };
    let toc = toc
        .with_frame_source(Arc::new(source))
        .ok_or_else(|| invalid(path))?;
    Ok(ResidentDisc::from_parts(toc, identity, manifest))
}

pub(super) fn probe(
    path: &Path,
    options: &ImportOptions<'_>,
    preload: Option<&crate::GamePreload>,
) -> Result<super::DiscFileProbe, DiscError> {
    let disc = open(path, options, preload)?;
    Ok(super::DiscFileProbe {
        evidence: family::identify_disc(Some(&disc))?,
        members: Vec::new(),
        fingerprint: Some(disc.fingerprint()),
        disc: Some(disc),
    })
}
