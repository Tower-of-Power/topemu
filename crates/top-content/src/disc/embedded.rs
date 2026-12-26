// SPDX-License-Identifier: MPL-2.0
//! The streaming BINARY importer for a CUE and its container-owned extents.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use top_core::CdMedia;

use super::coding::TimelineHasher;
use super::cue::{self, CueSheet, FileKind};
use super::import::{PROBE, admit_streaming_cue, binary_layout};
use super::stream::{DataTrackHashes, Member, Storage, StreamSource, cue_evidence_digest};
use super::timeline::{self, PlannedFile};
use super::{DiscError, ErrorKind};

/// A bounded view of a pinned descriptor. Seek and read share one lock across
/// views so file positions never leak between concurrent consumers.
#[derive(Clone, Debug)]
pub(crate) struct FileRange {
    backing: Backing,
    start: u64,
    len: u64,
}

#[derive(Clone, Debug)]
enum Backing {
    File(Arc<Mutex<File>>),
    Ram(Arc<super::preload::RamBytes>),
}

impl FileRange {
    pub(crate) fn new(file: Arc<Mutex<File>>, start: u64, len: u64) -> Self {
        Self {
            backing: Backing::File(file),
            start,
            len,
        }
    }

    pub(super) fn from_image(image: super::preload::ImageReader, len: u64) -> Self {
        match image {
            super::preload::ImageReader::File(file) => {
                Self::new(Arc::new(Mutex::new(file)), 0, len)
            }
            super::preload::ImageReader::Ram(cursor) => Self::memory(cursor.into_inner().0),
        }
    }

    pub(crate) fn memory(bytes: Arc<super::preload::RamBytes>) -> Self {
        Self {
            len: bytes.data.len() as u64,
            start: 0,
            backing: Backing::Ram(bytes),
        }
    }

    pub(crate) fn preload(self, game: Option<&crate::GamePreload>) -> Self {
        let copy = game.and_then(|game| game.load(self.len, self.reader(0)));
        copy.map_or(self, Self::memory)
    }

    pub(crate) const fn len(&self) -> u64 {
        self.len
    }

    pub(crate) fn read_exact_at(&self, offset: u64, bytes: &mut [u8]) -> io::Result<()> {
        if offset > self.len || bytes.len() as u64 > self.len - offset {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        }
        let position = self
            .start
            .checked_add(offset)
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        let file = match &self.backing {
            Backing::Ram(data) => {
                let start = usize::try_from(position).map_err(|_| io::ErrorKind::InvalidInput)?;
                bytes.copy_from_slice(&data.data[start..start + bytes.len()]);
                return Ok(());
            }
            Backing::File(file) => file,
        };
        let mut file = file
            .lock()
            .map_err(|_| io::Error::other("file lock poisoned"))?;
        file.seek(SeekFrom::Start(position))?;
        file.read_exact(bytes)
    }

    pub(crate) fn reader(&self, offset: u64) -> impl Read + '_ {
        // A separate cursor lets buffered readers index independent regions of
        // the same member without taking ownership of the file position.
        RangeReader {
            range: self,
            offset,
        }
    }
}

struct RangeReader<'a> {
    range: &'a FileRange,
    offset: u64,
}

impl Read for RangeReader<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let count = bytes.len().min(
            usize::try_from(self.range.len().saturating_sub(self.offset)).unwrap_or(usize::MAX),
        );
        if count == 0 {
            return Ok(0);
        }
        self.range.read_exact_at(self.offset, &mut bytes[..count])?;
        self.offset += count as u64;
        Ok(count)
    }
}

pub(crate) struct EmbeddedCue {
    path: PathBuf,
    sheet: CueSheet,
}

impl EmbeddedCue {
    pub(crate) const MAX_BYTES: u64 = cue::MAX_TEXT;
    // Even the largest sector width must fit inside the maximum timeline.
    pub(crate) const MAX_MEMBER_BYTES: u64 = (timeline::LEAD_OUT_LIMIT as u64 - 150 - 1) * 2352;
    pub(crate) const MAX_SUBCODE_BYTES: u64 = (timeline::LEAD_OUT_LIMIT as u64 - 150 - 1) * 96;

    pub(crate) fn parse(path: &Path, bytes: &[u8]) -> Result<Self, DiscError> {
        let text = cue::decode_text(path, bytes)?;
        let sheet = cue::parse_sheet(path, &text)?;
        if sheet.sessions.is_some() {
            return Err(DiscError::new(
                ErrorKind::UnsupportedLayout,
                "embedded CUE requires a single session",
            ));
        }
        admit_streaming_cue(&sheet)?;
        Ok(Self {
            path: path.to_owned(),
            sheet,
        })
    }

    /// Relative dependency names in CUE order. Reuse Tower's lexical path rules
    /// without ever resolving a host filesystem sibling.
    pub(crate) fn members(&self) -> impl Iterator<Item = Result<String, DiscError>> + '_ {
        self.sheet.files.iter().map(|file| {
            if file.kind != FileKind::Binary {
                return Err(DiscError::new(
                    ErrorKind::UnsupportedFormat,
                    format!(
                        "{}:{}: embedded FILE {} must be BINARY",
                        self.path.display(),
                        file.line,
                        file.path
                    ),
                ));
            }
            cue::lexical(&self.path, &file.path).map(|parts| parts.join("/"))
        })
    }

    pub(crate) fn mount(
        self,
        members: Vec<(String, FileRange)>,
        overlay: Option<FileRange>,
    ) -> Result<CdMedia, DiscError> {
        let mut seen = BTreeSet::new();
        let mut planned = Vec::new();
        let mut ranges = Vec::new();
        let mut widths = Vec::new();
        for (file, (name, data)) in self.sheet.files.into_iter().zip(members) {
            if !seen.insert(name.clone()) {
                return Err(DiscError::new(
                    ErrorKind::UnsupportedLayout,
                    format!(
                        "{}:{}: FILE {} reopens member {name}",
                        self.path.display(),
                        file.line,
                        file.path
                    ),
                ));
            }
            let path = PathBuf::from(name);
            let width =
                timeline::check_widths(&self.path, file.line, &file.path, file.kind, &file.tracks)?;
            let mut probe = [0; PROBE];
            let count = usize::try_from(data.len().min(PROBE as u64)).map_err(|error| {
                DiscError::new(ErrorKind::ArithmeticOverflow, error.to_string())
            })?;
            data.read_exact_at(0, &mut probe[..count])
                .map_err(|error| {
                    DiscError::new(ErrorKind::Io, format!("{}: {error}", path.display()))
                })?;
            let (frames, _) =
                binary_layout(&self.path, &path, &file, data.len(), width, &probe[..count])?;
            planned.push(PlannedFile {
                token: file.path,
                line: file.line,
                frames,
                tracks: file.tracks,
            });
            ranges.push(Member::Range {
                path,
                data,
                width,
                container: "MMI",
            });
            widths.push(width);
        }
        let built = timeline::assemble(&self.path, &planned, None)?;
        if let Some(overlay) = &overlay {
            let max = u64::from(built.lead_out - 150) * 96;
            if !overlay.len().is_multiple_of(96) || overlay.len() > max {
                return Err(DiscError::new(
                    ErrorKind::UnsupportedLayout,
                    format!(
                        "{}: .sub overlay must contain whole 96-byte records up to {max} bytes, got {}",
                        self.path.display(),
                        overlay.len()
                    ),
                ));
            }
        }
        let toc = built.toc(|track| match &ranges[track.file_index] {
            Member::Range { data, width, .. } => track.binary_raw(data.len(), *width),
            _ => (false, 0),
        })?;
        let mut hashes = TimelineHasher::new(&built, &toc)?;
        let evidence = cue_evidence_digest(&built, &widths);
        // The CUE evidence view describes synthesized subcode. An MMI .sub
        // overlay has its own identity in the canonical digital frame digest.
        let expose_evidence = overlay.is_none();
        let storage = Storage::new(built, ranges).with_subcode(overlay);
        let mut reader = storage.reader();
        for absolute in 0..toc.lead_out() {
            let frame = reader.frame(absolute).map_err(|fault| {
                DiscError::new(
                    ErrorKind::Io,
                    format!("{} frame {}: {}", fault.path, fault.frame, fault.reason),
                )
            })?;
            hashes.push(&frame);
        }
        let (identity, digest) = hashes.finish();
        let source = StreamSource::new(
            storage,
            identity,
            digest,
            evidence,
            DataTrackHashes::default(),
            false,
        );
        let source = Arc::new(source);
        let toc = toc.with_frame_source(source.clone()).ok_or_else(|| {
            DiscError::new(
                ErrorKind::InvalidTimeline,
                "invalid embedded frame source identity",
            )
        })?;
        Ok(if expose_evidence {
            toc.with_evidence(source)
        } else {
            toc
        })
    }
}
