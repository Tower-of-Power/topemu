// SPDX-License-Identifier: MPL-2.0
//! Host admission of GDI lists. The GDI grammar, FAD conversion, density
//! boundary and synthesized sectors are specified in `top-disc/src/gdi.rs`.
//! Track members use the same path rules as CUE. Their program sectors
//! stream from the opened files after the canonical identity pass.

use std::fs::{File, Metadata};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use top_core::{CdToc, Frame, FrameSource, MediaFault, SectorKind};
use top_disc::{GdiTrack, ImportError, gdi_layout, gdi_sector, parse_gdi};

use super::coding::TimelineHasher;
use super::cue;
use super::error::{DiscError, ErrorKind};
use super::import::{
    CANCEL_STRIDE, ImportOptions, ResidentDisc, ensure_running, identity_step, io_at,
    manifest_without_members,
};
use super::model::{BuiltDisc, BuiltTrack, FileRecord, IndexPoint};
use super::preload::ImageReader;
use super::sidecar;
use super::source::{HashingFile, device_inode};

pub(super) const GDROM_SCHEMA: &str = "disc-canon-gdrom-v1";

struct Member {
    path: PathBuf,
    file: Mutex<ImageReader>,
    metadata: Metadata,
    offset: u64,
    width: usize,
    frames: u32,
}

impl Member {
    fn open(
        list: &Path,
        track: &GdiTrack,
        options: &ImportOptions<'_>,
        preload: Option<&crate::GamePreload>,
    ) -> Result<Self, DiscError> {
        ensure_running(options)?;
        let path = cue::resolve_member(list, &track.name)?;
        let file = File::open(&path).map_err(|error| io_at(&path, &error))?;
        let metadata = file.metadata().map_err(|error| io_at(&path, &error))?;
        let offset = track.offset as u64;
        let width = u64::from(track.sector_size);
        let frames = metadata
            .len()
            .checked_sub(offset)
            .filter(|&bytes| bytes != 0 && bytes % width == 0)
            .and_then(|bytes| u32::try_from(bytes / width).ok())
            .ok_or_else(|| {
                DiscError::new(
                    ErrorKind::InvalidTimeline,
                    format!("{}: invalid GDI track length or offset", path.display()),
                )
            })?;
        Ok(Self {
            path,
            file: Mutex::new(ImageReader::new(file, metadata.len(), preload, options)?),
            metadata,
            offset,
            width: track.sector_size as usize,
            frames,
        })
    }

    fn confirm(&self, list: &Path, token: &str) -> Result<(), DiscError> {
        let resolved = cue::resolve_member(list, token)?;
        let after = std::fs::metadata(&resolved).map_err(|error| io_at(&resolved, &error))?;
        if resolved != self.path
            || device_inode(&after) != device_inode(&self.metadata)
            || after.len() != self.metadata.len()
            || after.modified().ok() != self.metadata.modified().ok()
        {
            return Err(source_changed(&self.path));
        }
        Ok(())
    }
}

struct Source {
    toc: CdToc,
    members: Vec<Member>,
    sidecar: Option<Arc<top_disc::subchannel::Sidecar>>,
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
        let read = || {
            let (number, _) = self
                .toc
                .layout()
                .and_then(|layout| layout.track_at(frame))
                .ok_or_else(|| fault(Path::new(""), frame, "frame outside GDI tracks"))?;
            let index = usize::from(number) - 1;
            let track = self.toc.tracks()[index];
            let member = &self.members[index];
            let mut raw = [0; 2352];
            let payload = if frame < track.index_one {
                None
            } else {
                let mut file = member
                    .file
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let offset =
                    member.offset + u64::from(frame - track.index_one) * member.width as u64;
                let bytes = &mut raw[..member.width];
                file.seek(SeekFrom::Start(offset))
                    .and_then(|_| file.read_exact(bytes))
                    .map_err(|error| fault(&member.path, frame, error))?;
                Some(&*bytes)
            };
            normalize(track, number, frame, payload, self.sidecar.as_deref())
                .map_err(|error| fault(&member.path, frame, format_args!("{error:?}")))
        };
        *out = super::read_time::timed(read)?;
        Ok(())
    }
}

fn fault(path: &Path, frame: u32, error: impl std::fmt::Display) -> MediaFault {
    MediaFault {
        frame,
        container: "GDI".into(),
        path: path.display().to_string(),
        code: 0,
        reason: error.to_string(),
    }
}

fn normalize(
    track: top_disc::CdTrack,
    number: u8,
    frame: u32,
    payload: Option<&[u8]>,
    sidecar: Option<&top_disc::subchannel::Sidecar>,
) -> Result<Frame, ImportError> {
    let mut sector = gdi_sector(track, number, frame, payload)?;
    if let Some(sidecar) = sidecar {
        sidecar.apply(frame, &mut sector.subcode);
    }
    Ok(Frame {
        raw: sector.raw,
        subcode: sector.subcode,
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
) -> Result<(ResidentDisc, Vec<PathBuf>), DiscError> {
    let bytes = cue::read_bounded(path)?;
    let rows = parse_gdi(&bytes).map_err(|error| invalid(path, error))?;
    let mut members = rows
        .iter()
        .map(|row| Member::open(path, row, options, preload))
        .collect::<Result<Vec<_>, _>>()?;
    let lengths: Vec<_> = members.iter().map(|member| member.frames).collect();
    let toc = gdi_layout(&rows, &lengths).map_err(|error| invalid(path, error))?;
    let built = gdrom_built_disc(&toc);
    let sidecar = sidecar::load(path, None, &built)?;
    let step = identity_step(toc.lead_out());
    let mut hashes = TimelineHasher::new(&built, &toc)?;
    let mut files = Vec::new();
    for (index, ((track, row), member)) in
        built.tracks.iter().zip(&rows).zip(&mut members).enumerate()
    {
        ensure_running(options)?;
        let file = member
            .file
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut reader = HashingFile::start(file, &member.path, member.metadata.len(), &[])?;
        reader.skip(member.offset)?;
        let mut raw = [0; 2352];
        let raw = &mut raw[..member.width];
        let end = track.index_one + track.program;
        for frame in track.start..end {
            if frame % CANCEL_STRIDE == 0 {
                ensure_running(options)?;
                options.report(frame, toc.lead_out());
            }
            let payload = if frame < track.index_one {
                None
            } else {
                reader.read_exact(raw)?;
                Some(&*raw)
            };
            let normalized = normalize(
                toc.tracks()[index],
                track.number,
                frame,
                payload,
                sidecar.as_deref(),
            )
            .map_err(|error| invalid(&member.path, error))?;
            hashes.push(&normalized);
        }
        files.push(FileRecord {
            cue_path: row.name.clone(),
            declared: "GDI".into(),
            probed: format!("{} bytes per sector", member.width),
            sha256: reader.finish()?,
            frames: member.frames,
            sample_pairs: 0,
            channels: 0,
            rate: 0,
            audio: None,
        });
    }
    options.report(toc.lead_out(), toc.lead_out());
    drop(step);
    ensure_running(options)?;
    if bytes != cue::read_bounded(path)? {
        return Err(source_changed(path));
    }
    for (row, member) in rows.iter().zip(&members) {
        member.confirm(path, &row.name)?;
    }
    let mut manifest = manifest_without_members(&built, &toc);
    manifest.provenance.schema = GDROM_SCHEMA;
    manifest.provenance.decoder = "top-disc GDI";
    manifest.provenance.decoder_features = "";
    manifest.provenance.decoder_options = "";
    manifest.provenance.math = "GD-ROM Mode 1 sector and position-Q synthesis";
    manifest.provenance.source_status = "Streaming GDI track files";
    manifest.provenance.files = files;
    manifest.sidecar.clone_from(&sidecar);
    let (identity, digest) = hashes.finish();
    let identity = sidecar::fingerprint(identity, sidecar.as_deref());
    let paths = members.iter().map(|member| member.path.clone()).collect();
    let source = Source {
        toc: toc.clone(),
        members,
        sidecar,
        identity,
        digest,
    };
    let toc = toc
        .with_frame_source(Arc::new(source))
        .ok_or_else(|| invalid(path, ImportError::Layout))?;
    Ok((ResidentDisc::from_parts(toc, identity, manifest), paths))
}

pub(super) fn gdrom_built_disc(toc: &CdToc) -> BuiltDisc {
    let layout = toc.layout().expect("GD-ROM geometry admits a layout");
    let tracks = layout
        .tracks()
        .iter()
        .zip(toc.tracks())
        .zip(1..)
        .map(|((extent, track), number)| BuiltTrack {
            number,
            control: if track.data { 4 } else { 0 },
            data: track.data,
            mode2: false,
            start: extent.start,
            index_one: extent.index_one,
            indices: extent
                .indices
                .iter()
                .map(|index| IndexPoint {
                    number: index.number,
                    absolute: index.absolute,
                })
                .collect(),
            pregap: extent.index_one - extent.start,
            declared_pregap: None,
            virtual_status: extent.virtual_pregap,
            stored_gap: 0,
            program: extent.program_end - extent.index_one,
            postgap: 0,
            file_index: usize::from(number) - 1,
            stored_frame: 0,
        })
        .collect();
    BuiltDisc {
        tracks,
        lead_out: toc.lead_out(),
        sessions: layout.sessions().to_vec(),
        density: layout.density().cloned(),
        ..BuiltDisc::default()
    }
}

fn invalid(path: &Path, error: ImportError) -> DiscError {
    let kind = if error == ImportError::Format {
        ErrorKind::UnsupportedFormat
    } else {
        ErrorKind::InvalidTimeline
    };
    DiscError::new(kind, format!("{}: GDI {error:?}", path.display()))
}

fn source_changed(path: &Path) -> DiscError {
    DiscError::new(
        ErrorKind::SourceChanged,
        format!("{}: GDI input changed during admission", path.display()),
    )
}
