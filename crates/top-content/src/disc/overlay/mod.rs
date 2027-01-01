// SPDX-License-Identifier: MPL-2.0
//! Disc overlays — whole sectors laid over a disc, and the identity of the
//! result.
//!
//! # Used in
//!
//! Host-side disc loading in `top-content`. This is not hardware behaviour:
//! the format is this project's own, specified by ADR-0043. No pack or patch
//! loader of another program was consulted.
//!
//! # Overview
//!
//! [`overlay_disc`] takes an imported disc and an ordered chain of packs of
//! the forms `sectors` and `files`, and returns an ordinary imported disc.
//! Each link wraps the disc beneath it in a frame source that swaps the 2,352
//! main-channel bytes of the sectors it replaces. The drive, the core and the
//! savestate code see no difference between the result and an image of the
//! same disc.
//! `place.rs` compiles the `files` form to such a layer.
//!
//! # Behaviour and quirks
//!
//! 1. **`lba`** (§4.5, frozen). One number for the whole disc: the absolute
//!    frame minus 150, so 0 is the first sector of the program area.
//! 2. **`mode`** (§4.1, frozen). `raw` sectors are used as given. `mode1`
//!    sectors get the sync, header, EDC and ECC of their position from the
//!    routine that imports cooked images.
//! 3. **Order** (§4.2, frozen). A link sits on the result of the links before
//!    it, so the later one wins. The `[[game]]` of a `sectors` pack names the
//!    disc directly beneath it, that of a `files` pack the base of the chain.
//!    Two tables of one pack may not replace the same sector or file.
//! 4. **What stays** (§4.1). Tracks, indices, CONTROL flags, lead-out, sector
//!    kinds and subcode are those of the base. A sector at or past the
//!    lead-out or between two sessions is refused, and so is `mode1` on an
//!    audio or a Mode 2 sector.
//! 5. **Identity** (§4.2). `disc-canon-v1` and the media digest over the whole
//!    result, for every link. `CdMedia::with_frame_source` trusts the hashes
//!    its provider publishes, so the layer publishes those of the result.
//!    `disc-canon-v2` is used where the base has it (several sessions).
//! 6. **Cache**. The hashes go to the importer's identity cache under the base
//!    fingerprint, the base's evidence digest, the ordered `pack-digest-v1`
//!    values and the version of the placement rule. The evidence digest is
//!    there because a cooked and a raw image of one disc share a fingerprint
//!    and not their sector evidence, which the entry also holds.
//! 7. **Sector evidence**. A `raw` sector counts as supplied raw and a `mode1`
//!    sector as reconstructed from cooked bytes, whatever the base had.
//! 8. **Memory**. Replaced sectors are held in memory, at most
//!    [`RESIDENT_CAP`] for one chain. A zip member can only be read from its
//!    start, so it could not serve a drive that seeks, and a copy cannot
//!    change under a running game. A `files` pack that does not fit goes to
//!    the optional game preload budget as packed user bytes, then to an
//!    unnamed temporary file in the cache folder of [`StreamOptions`] if
//!    streaming is needed. Without either destination it is refused.
//! 9. **Refusal** (§4.6). Any fault refuses the whole chain. The disc handed
//!    in is consumed, so a caller cannot start the base game by mistake.
//! 10. **Placement** `iso-place-v1` (§4.3, frozen). A file stays at its block
//!     if it needs no more blocks than before, else moves to the lowest run
//!     of free blocks. An unused block is free only if its user bytes are
//!     zero. The old extent of a moved file stays as it was.
//! 11. **Marked sectors**. A `files` pack rewrites a sector only if it is
//!     clean Mode 1: sync, address, EDC and ECC (U-3802). The free blocks a
//!     file moves to are not checked, as §4.3 examines only their user bytes.
//!
//! # Known unknowns
//!
//! - U-3802 — whether software can tell a regenerated Mode 1 sector from the
//!   mastered one. A `mode1` sector always gets correct codes: the codes of
//!   the sector it replaces are not examined, nor copied. An author who needs
//!   a wrong code supplies the sector as `raw`. The `files` form refuses to
//!   replace a sector whose codes are wrong.
//!
//! # References
//!
//! 1. ADR-0043, "Graphics packs, content overlays and FMV replacement", §4.1,
//!    §4.2, §4.3, §4.5, §4.6, §6.2 and §7.2.
//! 2. Canonical fingerprint: `crates/top-content/src/disc/model.rs`.
//! 3. Frame source contract: `crates/top-disc/src/media.rs`.
//! 4. ECMA-119, "Volume and file structure of CD-ROM for information
//!    interchange": the reader in `crates/top-disc/src/iso9660.rs`.

mod error;
mod place;
#[cfg(test)]
mod tests;

use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, BufWriter, Read, Write},
    sync::{Arc, Mutex},
};

use sha2::{Digest, Sha256};
use top_core::{
    CdToc, EvidenceHasher, Frame, FrameSource, MainChannelEvidence, MediaFault, SectorEvidence,
    SectorEvidenceSource, SectorKind,
};

pub use error::{OverlayError, OverlayProblem};
pub use place::{FilesReport, PlacedFile, Placement};

use place::Volume;

use super::{
    DiscError, DiscManifest, ErrorKind, FileRange, ImportOptions, RESIDENT_CAP, ResidentDisc,
    SESSION_SCHEMA, StreamOptions,
    coding::{self, PAYLOAD, SECTOR, TimelineHasher},
    family,
    import::{
        Anomalies, CANCEL_STRIDE, CachedIdentity, ensure_running, identity_step,
        read_identity_cache, write_identity_cache,
    },
    model::{BuiltDisc, BuiltTrack},
    stream::{DataTrackHasher, DataTrackHashes},
};
use crate::pack::{
    self, Body, FileReplacement, GameIdentity, Overlay, Pack, PackDigest, PackError, SectorMode,
    SectorRange,
};

/// Absolute frame of sector 0 of the program area.
const PROGRAM: u32 = 150;
/// The version of `iso-place-v1`, in the cache key of every form.
const PLACEMENT_RULE: u32 = 1;

enum Replaced {
    /// All 2,352 bytes.
    Held {
        raw: Box<[u8; SECTOR]>,
        main: MainChannelEvidence,
    },
    /// The 2,048 user bytes at this offset of the layer's spool.
    Spooled(u64),
}

/// Replaced sectors by absolute frame.
#[derive(Default)]
struct Layer {
    sectors: BTreeMap<u32, Replaced>,
    spool: Option<FileRange>,
}

impl Layer {
    /// Put the replacement of a frame, if there is one, in `raw`.
    fn read(&self, frame: u32, raw: &mut [u8; SECTOR]) -> io::Result<()> {
        match self.sectors.get(&frame) {
            None => {}
            Some(Replaced::Held { raw: held, .. }) => *raw = **held,
            Some(Replaced::Spooled(offset)) => {
                let spool = self.spool.as_ref().ok_or(io::ErrorKind::NotFound)?;
                let mut user = [0; PAYLOAD];
                spool.read_exact_at(*offset, &mut user)?;
                *raw = coding::cook_mode1(&user, frame).map_err(io::Error::other)?;
            }
        }
        Ok(())
    }
}

enum Spool {
    File(BufWriter<File>),
    Ram(super::preload::RamBytes),
}

/// Builds a layer of Mode 1 sectors from their user bytes.
struct LayerWriter {
    layer: Layer,
    /// Where the bytes go if they are too many to hold.
    spool: Option<Spool>,
    spooled: u64,
}

impl LayerWriter {
    fn push(&mut self, frame: u32, user: &[u8; PAYLOAD]) -> io::Result<()> {
        let sector = if let Some(spool) = &mut self.spool {
            match spool {
                Spool::File(file) => file.write_all(user).map_err(|error| spool_error(&error))?,
                Spool::Ram(ram) => {
                    let offset = usize::try_from(self.spooled).map_err(io::Error::other)?;
                    ram.data
                        .get_mut(offset..)
                        .ok_or(io::ErrorKind::WriteZero)?
                        .write_all(user)?;
                }
            }
            let offset = self.spooled;
            self.spooled += PAYLOAD as u64;
            Replaced::Spooled(offset)
        } else {
            mode1(user, frame)?
        };
        self.layer.sectors.insert(frame, sector);
        Ok(())
    }

    fn finish(mut self) -> io::Result<Layer> {
        self.layer.spool = match self.spool {
            None => None,
            Some(Spool::Ram(ram)) => Some(FileRange::memory(Arc::new(ram))),
            Some(Spool::File(spool)) => {
                let file = spool
                    .into_inner()
                    .map_err(|error| spool_error(error.error()))?;
                Some(FileRange::new(Arc::new(Mutex::new(file)), 0, self.spooled))
            }
        };
        Ok(self.layer)
    }
}

#[derive(Clone, Copy, Default)]
struct Identity {
    fingerprint: [u8; 32],
    digest: [u8; 32],
    evidence_digest: [u8; 32],
    data_track: DataTrackHashes,
}

/// A sector layer and the disc beneath it.
struct LayeredDisc {
    /// Read with `read_normalized`: the stored kind of a CHD pregap may differ
    /// from its track, which `CdMedia`'s own `FrameSource` refuses.
    beneath: CdToc,
    layer: Layer,
    /// Of the result, never of the disc beneath.
    identity: Identity,
}

impl FrameSource for LayeredDisc {
    fn identity(&self) -> [u8; 32] {
        self.identity.fingerprint
    }

    fn media_digest(&self) -> [u8; 32] {
        self.identity.digest
    }

    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        // A replaced sector keeps the kind and the subcode of the base.
        self.beneath.read_normalized(frame, out)?;
        self.layer
            .read(frame, &mut out.raw)
            .map_err(|error| fault(frame, error.to_string()))
    }
}

impl SectorEvidenceSource for LayeredDisc {
    fn evidence_digest(&self) -> [u8; 32] {
        self.identity.evidence_digest
    }

    fn data_track_user_sha256(&self) -> Option<[u8; 32]> {
        self.identity.data_track.user_sha256
    }

    fn data_track_raw_sha1(&self) -> Option<[u8; 20]> {
        self.identity.data_track.raw_sha1
    }

    fn sector_evidence(&self, frame: u32) -> Result<SectorEvidence, MediaFault> {
        let base = self
            .beneath
            .evidence()
            .ok_or_else(|| fault(frame, "the disc beneath has no sector evidence".into()))?;
        let mut evidence = base.sector_evidence(frame)?;
        match self.layer.sectors.get(&frame) {
            None => {}
            Some(Replaced::Held { main, .. }) => evidence.main = *main,
            Some(Replaced::Spooled(_)) => {
                evidence.main = MainChannelEvidence::ReconstructedCooked;
            }
        }
        Ok(evidence)
    }
}

fn fault(frame: u32, reason: String) -> MediaFault {
    MediaFault {
        frame,
        container: "overlay".into(),
        path: String::new(),
        code: 1,
        reason,
    }
}

/// Lay an ordered chain of disc overlays over a disc. The work runs on a
/// worker thread, with the progress and cancellation of `options`: one pass
/// over the disc for each link whose result `streaming`'s cache does not hold.
/// Without packs the disc comes back untouched.
///
/// # Errors
/// The first overlay that is refused, and why. No disc is returned with it.
pub fn overlay_disc(
    disc: ResidentDisc,
    packs: &mut [Pack],
    options: &ImportOptions<'_>,
    streaming: &StreamOptions,
) -> Result<ResidentDisc, OverlayError> {
    lay(disc, packs, options, streaming, false).map(|(disc, _)| disc)
}

/// [`overlay_disc`], and what compiling each pack of the form `files` did, in
/// chain order. Counting the free blocks reads every block no file covers.
///
/// # Errors
/// Those of [`overlay_disc`].
pub fn overlay_disc_with_report(
    disc: ResidentDisc,
    packs: &mut [Pack],
    options: &ImportOptions<'_>,
    streaming: &StreamOptions,
) -> Result<(ResidentDisc, Vec<FilesReport>), OverlayError> {
    lay(disc, packs, options, streaming, true)
}

fn lay(
    disc: ResidentDisc,
    packs: &mut [Pack],
    options: &ImportOptions<'_>,
    streaming: &StreamOptions,
    report: bool,
) -> Result<(ResidentDisc, Vec<FilesReport>), OverlayError> {
    let Some(first) = packs.first().map(|pack| pack.manifest().name.clone()) else {
        return Ok((disc, Vec::new()));
    };
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let mut chain = Chain::new(&disc, options, streaming);
                chain.reports = report.then(Vec::new);
                let disc = packs
                    .iter_mut()
                    .try_fold(disc, |disc, pack| chain.link(disc, pack))?;
                Ok::<_, OverlayError>((disc, chain.reports.unwrap_or_default()))
            })
            .join()
            .unwrap_or_else(|_| {
                Err(OverlayError {
                    pack: first,
                    line: None,
                    problem: DiscError::new(ErrorKind::Io, "disc overlay worker failed").into(),
                })
            })
    })
}

struct Chain<'a> {
    base: [u8; 32],
    base_evidence: Option<[u8; 32]>,
    digests: Vec<PackDigest>,
    /// Bytes of replaced sectors that still fit.
    room: u64,
    /// One for each `files` pack so far, if the caller wants them.
    reports: Option<Vec<FilesReport>>,
    options: &'a ImportOptions<'a>,
    streaming: &'a StreamOptions,
}

/// A problem and the manifest line it comes from.
type Fault = (Option<u32>, OverlayProblem);

/// A fault of no line in particular.
fn whole(problem: impl Into<OverlayProblem>) -> Fault {
    (None, problem.into())
}

impl From<PackError> for OverlayProblem {
    fn from(error: PackError) -> Self {
        Self::Pack(Box::new(error))
    }
}

impl From<DiscError> for OverlayProblem {
    fn from(error: DiscError) -> Self {
        Self::Disc(error)
    }
}

impl<'a> Chain<'a> {
    fn new(
        base: &ResidentDisc,
        options: &'a ImportOptions<'a>,
        streaming: &'a StreamOptions,
    ) -> Self {
        Self {
            base: base.fingerprint(),
            base_evidence: base.ngcd_evidence_digest(),
            digests: Vec::new(),
            room: RESIDENT_CAP,
            reports: None,
            options,
            streaming,
        }
    }

    fn link(&mut self, disc: ResidentDisc, pack: &mut Pack) -> Result<ResidentDisc, OverlayError> {
        self.apply(disc, pack)
            .map_err(|(line, problem)| OverlayError {
                pack: pack.manifest().name.clone(),
                line,
                problem,
            })
    }

    fn apply(&mut self, disc: ResidentDisc, pack: &mut Pack) -> Result<ResidentDisc, Fault> {
        let (changes, expected) = disc_form(pack, self.base, disc.fingerprint())?;
        let built = timeline(disc.manifest());
        let digest = pack.digest().map_err(whole)?;
        let layer = match changes {
            Changes::Sectors(ranges) => self.load(pack, &ranges, &built, disc.toc())?,
            Changes::Files(files) => self.compile(pack, &files, &built, disc.toc())?,
        };
        if pack.digest().map_err(whole)? != digest {
            return Err((None, OverlayProblem::Changed));
        }
        self.digests.push(digest);

        let (toc, mut manifest) = disc.into_parts();
        let mut layered = LayeredDisc {
            beneath: toc.clone(),
            layer,
            identity: Identity::default(),
        };
        layered.identity = self.identity(&layered, &built).map_err(whole)?;
        let found = layered.identity.fingerprint;
        if let Some(expected) = expected.filter(|expected| *expected != found) {
            return Err((None, OverlayProblem::Result { found, expected }));
        }

        let evidence = toc.evidence().is_some();
        let layered = Arc::new(layered);
        let mut toc = toc
            .with_fingerprint(found)
            .with_frame_source(layered.clone())
            .ok_or_else(|| {
                let error = DiscError::new(ErrorKind::InvalidTimeline, "invalid overlay source");
                whole(error)
            })?;
        if evidence {
            toc = toc.with_evidence(layered);
        }
        // The result is no longer the pressing the base was matched with.
        manifest.jaguar_cd_sha1 = None;
        Ok(ResidentDisc::from_parts(toc, found, manifest))
    }

    /// Check every sector against the disc beneath and frame it.
    fn load(
        &mut self,
        pack: &mut Pack,
        ranges: &[SectorRange],
        built: &BuiltDisc,
        beneath: &CdToc,
    ) -> Result<Layer, Fault> {
        let mut layer = BTreeMap::new();
        for range in ranges {
            let fault = |problem: OverlayProblem| (Some(range.line), problem);
            ensure_running(self.options).map_err(whole)?;
            let length = pack
                .read_with(&range.file, |_, length| Ok(length))
                .map_err(|error| fault(error.into()))?;
            let frames = extent(range, length, built).map_err(fault)?;
            let bytes = u64::from(frames.end - frames.start) * SECTOR as u64;
            self.room = self.room.checked_sub(bytes).ok_or_else(|| {
                fault(OverlayProblem::TooLarge {
                    limit: RESIDENT_CAP,
                })
            })?;
            for frame in frames.clone() {
                let sector = frame - PROGRAM;
                if layer.contains_key(&frame) {
                    return Err(fault(OverlayProblem::Overlap { sector }));
                }
                if built.track_at(frame).is_none() {
                    return Err(fault(OverlayProblem::BetweenSessions { sector }));
                }
                if range.mode == SectorMode::Mode1 {
                    accepts_mode1(beneath, frame).map_err(fault)?;
                }
            }
            pack.read_with(&range.file, |reader, _| {
                for frame in frames {
                    layer.insert(frame, framed(reader, range.mode, frame)?);
                }
                at_end(reader)
            })
            .map_err(|error| fault(error.into()))?;
        }
        Ok(Layer {
            sectors: layer,
            spool: None,
        })
    }

    /// Place every file and frame the blocks they and the changed directory
    /// records take.
    fn compile(
        &mut self,
        pack: &mut Pack,
        files: &[FileReplacement],
        built: &BuiltDisc,
        beneath: &CdToc,
    ) -> Result<Layer, Fault> {
        let mut lengths = Vec::with_capacity(files.len());
        for file in files {
            let length = pack.read_with(&file.with, |_, length| Ok(length));
            lengths.push(length.map_err(whole)?);
        }
        let volume = Volume::new(beneath, built, self.options).map_err(whole)?;
        let plan = place::plan(&volume, files, &lengths, self.reports.is_some())?;

        let blocks: u64 = plan.files.iter().map(|file| u64::from(file.blocks)).sum();
        let mut writer = self
            .writer(blocks + plan.directories.len() as u64)
            .map_err(whole)?;
        for (file, placed) in files.iter().zip(&plan.files) {
            ensure_running(self.options).map_err(whole)?;
            pack.read_with(&file.with, |reader, _| {
                let mut left = placed.length as usize;
                let start = volume.first + placed.start;
                for frame in start..start + placed.blocks {
                    let mut user = [0; PAYLOAD];
                    let filled = left.min(PAYLOAD);
                    reader.read_exact(&mut user[..filled])?;
                    left -= filled;
                    writer.push(frame, &user)?;
                }
                at_end(reader)
            })
            .map_err(whole)?;
        }
        for (block, user) in &plan.directories {
            writer
                .push(volume.first + block, user)
                .map_err(|error| whole(io_error(&error)))?;
        }
        if let (Some(reports), Some(free_blocks)) = (&mut self.reports, plan.free_blocks) {
            reports.push(FilesReport {
                pack: pack.manifest().name.clone(),
                files: plan.reported,
                free_blocks,
            });
        }
        writer.finish().map_err(|error| whole(io_error(&error)))
    }

    /// For a layer of this many sectors, in memory while the chain has room.
    fn writer(&mut self, sectors: u64) -> Result<LayerWriter, OverlayProblem> {
        let spool = if let Some(room) = self.room.checked_sub(sectors * SECTOR as u64) {
            self.room = room;
            None
        } else if let Some(ram) = self
            .streaming
            .preload
            .as_ref()
            .and_then(|game| game.reserve(sectors * PAYLOAD as u64))
        {
            Some(Spool::Ram(ram))
        } else {
            let folder = self.streaming.cache_dir.as_ref();
            let folder =
                folder
                    .filter(|folder| folder.is_absolute())
                    .ok_or(OverlayProblem::TooLarge {
                        limit: RESIDENT_CAP,
                    })?;
            let file = std::fs::create_dir_all(folder)
                .and_then(|()| tempfile::tempfile_in(folder))
                .map_err(|error| io_error(&spool_error(&error)))?;
            Some(Spool::File(BufWriter::new(file)))
        };
        Ok(LayerWriter {
            layer: Layer::default(),
            spool,
            spooled: 0,
        })
    }

    fn cache_key(&self) -> [u8; 32] {
        let mut key = Sha256::new();
        key.update(b"TOP-OVERLAY-IDENTITY-v1\0");
        key.update(self.base);
        key.update([u8::from(self.base_evidence.is_some())]);
        key.update(self.base_evidence.unwrap_or_default());
        key.update((self.digests.len() as u64).to_le_bytes());
        for digest in &self.digests {
            key.update(digest.0);
        }
        key.update(PLACEMENT_RULE.to_le_bytes());
        key.finalize().into()
    }

    fn identity(&self, disc: &LayeredDisc, built: &BuiltDisc) -> Result<Identity, DiscError> {
        let key = self.cache_key();
        if let Some(cached) = read_identity_cache(self.streaming, &key, 0) {
            return Ok(Identity {
                fingerprint: cached.fingerprint,
                digest: cached.digest,
                evidence_digest: cached.evidence_digest,
                data_track: cached.data_track,
            });
        }
        let identity = hash(disc, built, self.options)?;
        write_identity_cache(
            self.streaming,
            &key,
            &CachedIdentity {
                fingerprint: identity.fingerprint,
                digest: identity.digest,
                evidence_digest: identity.evidence_digest,
                data_track: identity.data_track,
                hashes: Vec::new(),
                anomalies: Anomalies::default(),
            },
        );
        Ok(identity)
    }
}

/// What a pack that fits the disc changes.
enum Changes {
    Sectors(Vec<SectorRange>),
    Files(Vec<FileReplacement>),
}

/// The changes and the expected result of a pack. `beneath` is the disc
/// directly under it and `base` the first of the chain.
fn disc_form(
    pack: &Pack,
    base: [u8; 32],
    beneath: [u8; 32],
) -> Result<(Changes, Option<[u8; 32]>), Fault> {
    let manifest = pack.manifest();
    let (changes, result, disc) = match &manifest.body {
        Body::Overlay(Overlay::Sectors { ranges, result }) => {
            (Changes::Sectors(ranges.clone()), *result, beneath)
        }
        // A file is found by its path, whatever an earlier link changed.
        Body::Overlay(Overlay::Files {
            volume: pack::Volume::Iso9660,
            files,
            result,
        }) => (Changes::Files(files.clone()), *result, base),
        Body::Overlay(Overlay::Bytes { .. } | Overlay::Patch { .. }) => {
            return Err((None, OverlayProblem::RomOverlay));
        }
        Body::Graphics(_) => return Err((None, OverlayProblem::NotAnOverlay)),
    };
    let listed: Vec<_> = manifest
        .games
        .iter()
        .filter_map(|game| match game.identity {
            GameIdentity::Disc(disc) => Some(disc),
            GameIdentity::RomSha1(_) => None,
        })
        .collect();
    if !listed.contains(&disc) {
        return Err((
            None,
            OverlayProblem::OtherDisc {
                found: disc,
                listed,
            },
        ));
    }
    Ok((changes, result))
}

/// The absolute frames a file of `length` bytes replaces.
fn extent(
    range: &SectorRange,
    length: u64,
    built: &BuiltDisc,
) -> Result<std::ops::Range<u32>, OverlayProblem> {
    let path = || range.file.path.clone();
    let size = match range.mode {
        SectorMode::Mode1 => PAYLOAD,
        SectorMode::Raw => SECTOR,
    } as u64;
    if length == 0 {
        return Err(OverlayProblem::EmptyFile { path: path() });
    }
    if !length.is_multiple_of(size) {
        return Err(OverlayProblem::PartialSector {
            path: path(),
            length,
            size,
        });
    }
    let end = built.lead_out - PROGRAM;
    let after = u64::from(range.lba) + length / size;
    match u32::try_from(after) {
        Ok(after) if after <= end => Ok(range.lba + PROGRAM..after + PROGRAM),
        _ => Err(OverlayProblem::PastEnd {
            sector: u64::from(range.lba.max(end)),
            end,
        }),
    }
}

/// Whether a Mode 1 sector may take the place of the one beneath.
fn accepts_mode1(beneath: &CdToc, frame: u32) -> Result<(), OverlayProblem> {
    let mut base = Frame::default();
    beneath
        .read_normalized(frame, &mut base)
        .map_err(|error| family::read_error(&error))?;
    let sector = frame - PROGRAM;
    if base.kind == SectorKind::Audio {
        return Err(OverlayProblem::AudioSector { sector });
    }
    if base.raw[..12] == coding::SYNC && base.raw[15] == 2 {
        return Err(OverlayProblem::Mode2Sector { sector });
    }
    Ok(())
}

fn framed(reader: &mut dyn Read, mode: SectorMode, frame: u32) -> io::Result<Replaced> {
    Ok(match mode {
        SectorMode::Mode1 => {
            let mut user = [0; PAYLOAD];
            reader.read_exact(&mut user)?;
            mode1(&user, frame)?
        }
        SectorMode::Raw => {
            let mut raw = Box::new([0; SECTOR]);
            reader.read_exact(raw.as_mut_slice())?;
            Replaced::Held {
                raw,
                main: MainChannelEvidence::SuppliedRaw,
            }
        }
    })
}

fn mode1(user: &[u8; PAYLOAD], frame: u32) -> io::Result<Replaced> {
    Ok(Replaced::Held {
        raw: Box::new(coding::cook_mode1(user, frame).map_err(io::Error::other)?),
        main: MainChannelEvidence::ReconstructedCooked,
    })
}

/// A file must not have grown since its length was read.
fn at_end(reader: &mut dyn Read) -> io::Result<()> {
    if reader.read(&mut [0])? != 0 {
        return Err(io::Error::other("it is longer than it was"));
    }
    Ok(())
}

/// Inside a pack's read this is reported beside the name of the pack's file,
/// so it says which side failed.
fn spool_error(error: &io::Error) -> io::Error {
    let reason = format!("no copy could be kept in the cache folder: {error}");
    io::Error::new(error.kind(), reason)
}

fn io_error(error: &io::Error) -> DiscError {
    DiscError::new(ErrorKind::Io, error.to_string())
}

/// The timeline a manifest describes, as the fingerprint reads it.
fn timeline(manifest: &DiscManifest) -> BuiltDisc {
    let tracks = manifest.tracks.iter().map(|track| BuiltTrack {
        number: track.number,
        control: track.control,
        data: track.data,
        // Only synthesis and checking read the mode; the fingerprint does not.
        mode2: false,
        start: track.start,
        index_one: track.index_one,
        indices: track.indices.clone(),
        pregap: track.pregap,
        declared_pregap: None,
        virtual_status: top_core::CdRawStatus::Synthesized,
        stored_gap: track.stored_gap,
        program: track.program,
        postgap: track.postgap,
        file_index: 0,
        stored_frame: 0,
    });
    // Sessions select the canonical schema, so only that schema sets them.
    let sessions = if manifest.provenance.schema == SESSION_SCHEMA {
        manifest.layout.sessions().to_vec()
    } else {
        Vec::new()
    };
    BuiltDisc {
        tracks: tracks.collect(),
        lead_out: manifest.lead_out,
        sessions,
        ..BuiltDisc::default()
    }
}

/// One pass over the result: the hashes an importer computes for an image.
fn hash(
    disc: &LayeredDisc,
    built: &BuiltDisc,
    options: &ImportOptions<'_>,
) -> Result<Identity, DiscError> {
    let _step = identity_step(built.lead_out);
    let mut timeline = TimelineHasher::new(built, &disc.beneath)?;
    let mut evidence = disc
        .beneath
        .evidence()
        .map(|_| EvidenceHasher::new(built.lead_out));
    let mut data_track = built
        .tracks
        .first()
        .filter(|track| track.data && evidence.is_some())
        .map(|track| {
            let program = track.index_one..track.index_one + track.program;
            (program, DataTrackHasher::new())
        });
    let mut frame = Frame::default();
    for absolute in 0..built.lead_out {
        if absolute % CANCEL_STRIDE == 0 {
            ensure_running(options)?;
            options.report(absolute, built.lead_out);
        }
        disc.read(absolute, &mut frame)
            .map_err(|error| family::read_error(&error))?;
        timeline.push(&frame);
        let Some(evidence) = &mut evidence else {
            continue;
        };
        let sector = disc
            .sector_evidence(absolute)
            .map_err(|error| family::read_error(&error))?;
        evidence.push(sector);
        if let Some((program, hasher)) = &mut data_track
            && program.contains(&absolute)
        {
            hasher.push(&frame.raw, sector.main);
        }
    }
    options.report(built.lead_out, built.lead_out);
    let (fingerprint, digest) = timeline.finish();
    Ok(Identity {
        fingerprint,
        digest,
        evidence_digest: evidence.map(EvidenceHasher::finish).unwrap_or_default(),
        data_track: data_track
            .map(|(_, hasher)| hasher.finish())
            .unwrap_or_default(),
    })
}
