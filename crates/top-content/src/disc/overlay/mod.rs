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
//! the form `sectors`, and returns an ordinary imported disc. Each link wraps
//! the disc beneath it in a frame source that swaps the 2,352 main-channel
//! bytes of the sectors it replaces. The drive, the core and the savestate
//! code see no difference between the result and an image of the same disc.
//!
//! # Behaviour and quirks
//!
//! 1. **`lba`** (§4.5, frozen). One number for the whole disc: the absolute
//!    frame minus 150, so 0 is the first sector of the program area.
//! 2. **`mode`** (§4.1, frozen). `raw` sectors are used as given. `mode1`
//!    sectors get the sync, header, EDC and ECC of their position from the
//!    routine that imports cooked images.
//! 3. **Order** (§4.2, frozen). A link sits on the result of the links before
//!    it, so the later one wins, and its `[[game]]` names the disc directly
//!    beneath it. Two tables of one pack may not replace the same sector.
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
//!    start, so it could not serve a drive that seeks, and a copy in memory
//!    cannot change under a running game. Nothing is unpacked to disk.
//! 9. **Refusal** (§4.6). Any fault refuses the whole chain. The disc handed
//!    in is consumed, so a caller cannot start the base game by mistake.
//!
//! # Known unknowns
//!
//! - U-3802 — whether software can tell a regenerated Mode 1 sector from the
//!   mastered one. A `mode1` sector always gets correct codes: the codes of
//!   the sector it replaces are not examined, nor copied. An author who needs
//!   a wrong code supplies the sector as `raw`.
//!
//! # References
//!
//! 1. ADR-0043, "Graphics packs, content overlays and FMV replacement", §4.1,
//!    §4.2, §4.5, §4.6, §6.2 and §7.2.
//! 2. Canonical fingerprint: `crates/top-content/src/disc/model.rs`.
//! 3. Frame source contract: `crates/top-disc/src/media.rs`.

mod error;
#[cfg(test)]
mod tests;

use std::{
    collections::BTreeMap,
    io::{self, Read},
    sync::Arc,
};

use sha2::{Digest, Sha256};
use top_core::{
    CdToc, EvidenceHasher, Frame, FrameSource, MainChannelEvidence, MediaFault, SectorEvidence,
    SectorEvidenceSource, SectorKind,
};

pub use error::{OverlayError, OverlayProblem};

use super::{
    DiscError, DiscManifest, ErrorKind, ImportOptions, RESIDENT_CAP, ResidentDisc, SESSION_SCHEMA,
    StreamOptions,
    coding::{self, PAYLOAD, SECTOR, TimelineHasher},
    family,
    import::{
        Anomalies, CANCEL_STRIDE, CachedIdentity, ensure_running, read_identity_cache,
        write_identity_cache,
    },
    model::{BuiltDisc, BuiltTrack},
    stream::{DataTrackHasher, DataTrackHashes},
};
use crate::pack::{
    Body, GameIdentity, Overlay, Pack, PackDigest, PackError, SectorMode, SectorRange,
};

/// Absolute frame of sector 0 of the program area.
const PROGRAM: u32 = 150;
/// The version of `iso-place-v1`. The `sectors` form places nothing; the
/// field keeps the cache key's shape for the `files` form.
const PLACEMENT_RULE: u32 = 1;

struct Replaced {
    raw: Box<[u8; SECTOR]>,
    main: MainChannelEvidence,
}

/// Replaced sectors by absolute frame.
type Layer = BTreeMap<u32, Replaced>;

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
        if let Some(sector) = self.layer.get(&frame) {
            out.raw = *sector.raw;
        }
        Ok(())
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
        let base = self.beneath.evidence().ok_or_else(|| MediaFault {
            frame,
            container: "overlay".into(),
            path: String::new(),
            code: 1,
            reason: "the disc beneath has no sector evidence".into(),
        })?;
        let mut evidence = base.sector_evidence(frame)?;
        if let Some(sector) = self.layer.get(&frame) {
            evidence.main = sector.main;
        }
        Ok(evidence)
    }
}

/// Lay an ordered chain of `sectors` overlays over a disc. The work runs on a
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
    let Some(first) = packs.first().map(|pack| pack.manifest().name.clone()) else {
        return Ok(disc);
    };
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let mut chain = Chain::new(&disc, options, streaming);
                packs
                    .iter_mut()
                    .try_fold(disc, |disc, pack| chain.link(disc, pack))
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
        let (ranges, expected) = sectors_form(pack, disc.fingerprint())?;
        let built = timeline(disc.manifest());
        let digest = pack.digest().map_err(whole)?;
        let layer = self.load(pack, &ranges, &built, disc.toc())?;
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
        let mut layer = Layer::new();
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
                if reader.read(&mut [0])? != 0 {
                    return Err(io::Error::other("it is longer than it was"));
                }
                Ok(())
            })
            .map_err(|error| fault(error.into()))?;
        }
        Ok(layer)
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

/// The ranges and the expected result of a pack that fits `disc`.
fn sectors_form(
    pack: &Pack,
    disc: [u8; 32],
) -> Result<(Vec<SectorRange>, Option<[u8; 32]>), Fault> {
    let manifest = pack.manifest();
    let (ranges, result) = match &manifest.body {
        Body::Overlay(Overlay::Sectors { ranges, result }) => (ranges, *result),
        Body::Overlay(Overlay::Files { .. }) => return Err((None, OverlayProblem::FilesForm)),
        Body::Overlay(Overlay::Bytes { .. } | Overlay::Patch { .. }) => {
            return Err((None, OverlayProblem::RomOverlay));
        }
        Body::Graphics(_) => return Err((None, OverlayProblem::NotAnOverlay)),
    };
    if ranges.is_empty() {
        return Err((None, OverlayProblem::NoSectors));
    }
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
    Ok((ranges.clone(), result))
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
            Replaced {
                raw: Box::new(coding::cook_mode1(&user, frame).map_err(io::Error::other)?),
                main: MainChannelEvidence::ReconstructedCooked,
            }
        }
        SectorMode::Raw => {
            let mut raw = Box::new([0; SECTOR]);
            reader.read_exact(raw.as_mut_slice())?;
            Replaced {
                raw,
                main: MainChannelEvidence::SuppliedRaw,
            }
        }
    })
}

/// The timeline a manifest describes, as the fingerprint reads it.
fn timeline(manifest: &DiscManifest) -> BuiltDisc {
    let tracks = manifest.tracks.iter().map(|track| BuiltTrack {
        number: track.number,
        control: track.control,
        data: track.data,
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
