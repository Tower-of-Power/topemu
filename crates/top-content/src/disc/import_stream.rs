// SPDX-License-Identifier: MPL-2.0
//! Streaming admission reuses the resident parser, decoder and timeline rules.
use std::io::{Seek, SeekFrom};

use super::{
    ANOMALY_CAP, Anomalies, BuiltTrack, CANCEL_STRIDE, CANON_SCHEMA, CdToc, CueSheet, DECODER,
    DecodedSectors, DiscError, ErrorKind, File, FileKind, ImportOptions, PCM_POLICY, Path, PathBuf,
    Prepared, Read, ResidentDisc, SECTOR, TRIM_POLICY, admit_streaming_cue, allocate, assemble,
    budget, changed, check_budget, checked, coding, cue, cue_raw, cue_ready_prefix, decode,
    ensure_running, fill_one, identity_step, io_at, lone_binary_member, manifest, normalize,
    plan_member, prepare, store_decoded, timeline,
};

use top_activity::activity;

use crate::disc::stream::{DataTrackHasher, DataTrackHashes};

#[path = "chd.rs"]
mod chd;
pub(crate) use chd::GdSectors;

/// Host streaming policy. Neither read-ahead nor cache location enters identity.
#[derive(Clone)]
pub struct StreamOptions {
    /// Enable one 64-frame BIN/ISO block of speculative read-ahead (at most
    /// 127 ahead). CHD currently uses synchronous hunk reads with its own LRU.
    pub read_ahead: bool,
    /// Identity cache supplied by the app's data folder. `None`, empty and
    /// relative paths disable it; this library never reads environment paths.
    pub cache_dir: Option<PathBuf>,
    /// Recompute identity without reading the cache (for a future Verify disc).
    /// A successful full pass still refreshes the cache.
    pub bypass_cache: bool,
    /// Shared by all the media of a game. Absent for normal streaming.
    pub preload: Option<crate::GamePreload>,
}
impl Default for StreamOptions {
    fn default() -> Self {
        Self {
            read_ahead: true,
            cache_dir: None,
            bypass_cache: false,
            preload: None,
        }
    }
}

/// Open CUE/BIN/audio, cooked ISO, GDI, CDI or standalone CHD v5, streaming raw members.
/// The identity pass runs on a worker; progress and cancellation callbacks run
/// there too. Joining blocks the host, never advances emulated time.
///
/// # Errors
/// Returns contextual import, source-change, cancellation or worker errors.
pub fn stream_disc(
    path: &Path,
    options: &ImportOptions<'_>,
    streaming: &StreamOptions,
) -> Result<ResidentDisc, DiscError> {
    std::thread::scope(|scope| {
        scope
            .spawn(|| stream_import(path, options, streaming))
            .join()
            .map_err(|_| DiscError::new(ErrorKind::Io, "disc identity worker failed"))?
    })
}

/// Family evidence and track members used to invalidate a library cache.
pub struct DiscFileProbe {
    pub evidence: super::super::DiscEvidence,
    pub members: Vec<PathBuf>,
    /// Canonical identity for an admitted session-aware timeline.
    pub fingerprint: Option<[u8; 32]>,
    /// The opened disc, when the evidence needed full admission.
    pub disc: Option<ResidentDisc>,
}

/// Inspect family evidence. Legacy media uses bounded reads of the probe
/// sectors. Session-aware inputs use full admission to prove track identity
/// and compute the same canonical fingerprint as open.
///
/// # Errors
/// Returns a layout, container, cancellation or probe-sector read failure.
pub fn probe_disc_file(
    path: &Path,
    options: &ImportOptions<'_>,
) -> Result<DiscFileProbe, DiscError> {
    probe_disc(
        path,
        options,
        &StreamOptions {
            read_ahead: false,
            ..StreamOptions::default()
        },
    )
}

/// [`probe_disc_file`] for a caller that opens the disc next. `streaming`
/// applies when the evidence needs full admission, and that disc is returned.
///
/// # Errors
/// Returns a layout, container, cancellation or probe-sector read failure.
pub fn probe_disc(
    path: &Path,
    options: &ImportOptions<'_>,
    streaming: &StreamOptions,
) -> Result<DiscFileProbe, DiscError> {
    use super::super::family;

    ensure_running(options)?;
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cdi"))
    {
        return super::super::discjuggler::probe(path, options, streaming.preload.as_ref());
    }
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gdi"))
    {
        let (disc, members) = super::super::gdi::open(path, options, streaming.preload.as_ref())?;
        return Ok(DiscFileProbe {
            evidence: family::identify_disc(Some(&disc))?,
            members,
            fingerprint: Some(disc.fingerprint()),
            disc: Some(disc),
        });
    }
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("chd"))
    {
        let (evidence, fingerprint, disc) = chd::probe(path, options, streaming)?;
        return Ok(DiscFileProbe {
            evidence,
            fingerprint,
            disc,
            members: Vec::new(),
        });
    }

    let (sheet, _) = stream_sheet(path)?;
    if sheet.sessions.is_some() {
        let disc = stream_disc(path, options, streaming)?;
        let members = sheet
            .files
            .iter()
            .map(|file| cue::resolve_member(path, &file.path))
            .collect::<Result<_, _>>()?;
        return Ok(DiscFileProbe {
            evidence: family::identify_disc(Some(&disc))?,
            members,
            fingerprint: Some(disc.fingerprint()),
            disc: Some(disc),
        });
    }
    probe_cue_members(path, options, &sheet)
}

fn probe_cue_members(
    path: &Path,
    options: &ImportOptions<'_>,
    sheet: &CueSheet,
) -> Result<DiscFileProbe, DiscError> {
    use super::super::family;

    let mut prepared = prepare(path, sheet, options)?;
    let members = prepared.iter().map(|file| file.resolved.clone()).collect();
    // Pending compressed members are audio-only. Their lengths are unnecessary
    // for a file-relative data read, and full admission validates their decode
    // and absolute geometry. Keep track numbers from the original CUE.
    let mut known = prepared
        .iter_mut()
        .filter(|file| file.pending.is_none())
        .collect::<Vec<_>>();
    if known.is_empty() {
        return Ok(DiscFileProbe {
            evidence: family::no_data(super::super::DiscIdentification::AudioOnly),
            members,
            fingerprint: None,
            disc: None,
        });
    }
    let plans = known
        .iter()
        .map(|file| plan_member(file))
        .collect::<Vec<_>>();
    let ready_prefix = cue_ready_prefix(known[0])?;
    let built = timeline::assemble_with_ready(path, &plans, None, ready_prefix)?;
    let data = built
        .tracks
        .iter()
        .filter(|track| track.data)
        .map(|track| family::ProbeTrack {
            number: track.number,
            blocks: track.program,
        });
    let mut evidence = family::identify_tracks(data, |number, lba| {
        ensure_running(options)?;
        let track = built
            .tracks
            .iter()
            .find(|track| track.number == number)
            .ok_or_else(|| {
                DiscError::new(
                    ErrorKind::InvalidTimeline,
                    "resolver requested an unknown data track",
                )
            })?;
        let file = &mut *known[track.file_index];
        let frame = track.stored_frame + track.stored_gap + lba;
        let byte = u64::from(frame) * u64::from(file.width);
        let mut raw = [0; 2352];
        let bytes = &mut raw[..file.width as usize];
        file.file
            .seek(SeekFrom::Start(byte))
            .and_then(|_| file.file.read_exact(bytes))
            .map_err(|error| io_at(&file.resolved, &error))?;
        if file.width == 2048 {
            Ok(raw[..2048].try_into().unwrap())
        } else {
            Ok(family::user_bytes(&raw))
        }
    })?;
    if ready_prefix.is_some() {
        evidence.note_cdi_ready();
    }
    Ok(DiscFileProbe {
        evidence,
        members,
        fingerprint: None,
        disc: None,
    })
}

fn stream_import(
    path: &Path,
    options: &ImportOptions<'_>,
    streaming: &StreamOptions,
) -> Result<ResidentDisc, DiscError> {
    ensure_running(options)?;
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cdi"))
    {
        return super::super::discjuggler::open(path, options, streaming.preload.as_ref());
    }
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gdi"))
    {
        return super::super::gdi::open(path, options, streaming.preload.as_ref())
            .map(|(disc, _)| disc);
    }
    maintain_identity_cache(streaming);
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("chd"))
    {
        return chd::import(path, options, streaming);
    }
    stream_cue(path, options, streaming)
}

fn stream_cue(
    path: &Path,
    options: &ImportOptions<'_>,
    streaming: &StreamOptions,
) -> Result<ResidentDisc, DiscError> {
    use crate::disc::stream::{Storage, StreamSource};
    use std::sync::Arc;
    let (sheet, cue_bytes) = stream_sheet(path)?;
    let mut prepared = prepare(path, &sheet, options)?;
    let key = stream_key(&cue_bytes, &prepared)?;
    // Raw BINARY extents do not enter the decoded PCM admission term.
    let bounds = admit_streaming_cue(&sheet)?;
    let mut anomalies = Anomalies::default();
    let members = stream_members(
        path,
        options,
        streaming,
        &mut prepared,
        &bounds,
        &mut anomalies,
    )?;
    let built = assemble(path, &mut prepared, sheet.sessions, options)?;
    let toc = built.toc(|track| cue_raw(track, &prepared[track.file_index]))?;
    let sidecar = crate::disc::sidecar::load(path, lone_binary_member(&prepared), &built)?;
    let storage = Storage::new(built.clone(), members).with_sidecar(sidecar.clone());
    let cache_key = (built.sessions.is_empty() && sidecar.is_none())
        .then(|| key.for_cache())
        .flatten();
    let cached = cache_key.and_then(|key| read_identity_cache(streaming, key, prepared.len()));
    let (fingerprint, digest, evidence_digest, data_track) = if let Some(cached) = cached {
        activity!(Debug, Files, "The identity of this disc is in the cache");
        for (file, hash) in prepared.iter_mut().zip(cached.hashes) {
            file.hash = hash;
        }
        anomalies = cached.anomalies;
        (
            cached.fingerprint,
            cached.digest,
            cached.evidence_digest,
            cached.data_track,
        )
    } else {
        hash_stream(&storage, &toc, options, &mut prepared, &mut anomalies)?
    };
    ensure_running(options)?;
    let after_cue = stream_sheet(path)?.1;
    let after_key = stream_key(&after_cue, &prepared)?;
    if cue_bytes != after_cue || key != after_key {
        return Err(changed(
            path,
            "CUE or member metadata changed during admission",
        ));
    }
    if let Some(key) = cache_key {
        let hashes = prepared
            .iter()
            .map(|member| member.hash)
            .collect::<Vec<_>>();
        write_identity_cache(
            streaming,
            key,
            &CachedIdentity {
                fingerprint,
                digest,
                evidence_digest,
                data_track,
                hashes,
                anomalies: anomalies.clone(),
            },
        );
    }
    let fingerprint = crate::disc::sidecar::fingerprint(fingerprint, sidecar.as_deref());
    let source = Arc::new(StreamSource::new(
        storage,
        fingerprint,
        digest,
        evidence_digest,
        data_track,
        streaming.read_ahead,
    ));
    let toc = toc
        .with_frame_source(source.clone())
        .ok_or_else(|| DiscError::new(ErrorKind::InvalidTimeline, "invalid frame source identity"))?
        .with_evidence(source);
    let mut manifest = manifest(&built, &toc, &prepared, sheet.texts, &anomalies);
    manifest.sidecar = sidecar;
    manifest.provenance.source_status = "Streaming BIN/ISO: host metadata checked at open; changes in place during play are not checked per sector.";
    Ok(ResidentDisc {
        toc,
        fingerprint,
        manifest,
    })
}

fn binary_member(
    file: &mut Prepared,
    preload: Option<&crate::GamePreload>,
    options: &ImportOptions<'_>,
) -> Result<crate::disc::stream::Member, DiscError> {
    use crate::disc::stream::Member;

    // Use the descriptor already validated by prepare. A failed
    // copy leaves the ordinary path-based reader untouched.
    let path = file.resolved.clone();
    let width = file.width;
    Ok(
        match crate::GamePreload::file(preload, &mut file.file, file.len, options)? {
            Some(bytes) => Member::Range {
                path,
                data: crate::disc::FileRange::memory(bytes),
                width,
                container: "CUE/BIN/ISO",
            },
            None => Member::Binary {
                path,
                len: file.len,
                width,
            },
        },
    )
}

fn stream_members(
    path: &Path,
    options: &ImportOptions<'_>,
    streaming: &StreamOptions,
    prepared: &mut [Prepared],
    bounds: &super::CueBounds,
    anomalies: &mut Anomalies,
) -> Result<Vec<crate::disc::stream::Member>, DiscError> {
    use crate::disc::stream::Member;
    use std::sync::Arc;
    let mut members = Vec::new();
    for index in 0..prepared.len() {
        let known = prepared
            .iter()
            .enumerate()
            .filter(|(i, file)| *i != index && file.declared != FileKind::Binary)
            .try_fold(0u32, |sum, (_, file)| checked(sum, file.frames))?;
        let file = &mut prepared[index];
        if file.declared == FileKind::Binary {
            members.push(binary_member(file, streaming.preload.as_ref(), options)?);
        } else if let Some(expect) = file.pending {
            let mut frames = Vec::new();
            let mut sink = DecodedSectors {
                sectors: &mut frames,
                raw: [0; SECTOR],
                filled: 0,
            };
            let admit = |pairs: u64| {
                check_budget(
                    checked(known, normalize::file_frames(pairs)?)?,
                    bounds.tracks,
                    bounds.indices,
                    bounds.files,
                    bounds.text_bytes,
                    budget::RESIDENT_CAP,
                )
            };
            let decoded = decode::decode_member(
                decode::DecodeRequest {
                    file: &mut file.file,
                    path: &file.resolved,
                    len: file.len,
                    expect,
                    cancelled: options.cancelled,
                    admit: &admit,
                },
                &mut sink,
            )?;
            sink.finish()?;
            store_decoded(file, decoded, 0)?;
            members.push(Member::Pcm(Arc::new(frames)));
        } else {
            check_budget(
                checked(known, file.frames)?,
                bounds.tracks,
                bounds.indices,
                bounds.files,
                bounds.text_bytes,
                budget::RESIDENT_CAP,
            )?;
            let mut frames = Vec::new();
            allocate(&mut frames, file.frames)?;
            // The decoder uses member-local positions; disc gaps remain virtual.
            let local = BuiltTrack {
                number: 1,
                control: 0,
                data: false,
                mode2: false,
                start: 0,
                index_one: 0,
                indices: Vec::new(),
                pregap: 0,
                declared_pregap: None,
                virtual_status: top_core::CdRawStatus::Synthesized,
                stored_gap: 0,
                program: file.frames,
                postgap: 0,
                file_index: index,
                stored_frame: 0,
            };
            fill_one(options, path, file, &[local], index, &mut frames, anomalies)?;
            members.push(Member::Pcm(Arc::new(frames)));
        }
    }
    Ok(members)
}

type IdentityHashes = ([u8; 32], [u8; 32], [u8; 32], DataTrackHashes);
fn hash_stream(
    storage: &crate::disc::stream::Storage,
    toc: &CdToc,
    options: &ImportOptions<'_>,
    prepared: &mut [Prepared],
    anomalies: &mut Anomalies,
) -> Result<IdentityHashes, DiscError> {
    use sha2::{Digest, Sha256};
    let built = &storage.built;
    let _step = identity_step(built.lead_out);
    let widths: Vec<u32> = prepared
        .iter()
        .map(|file| {
            if file.declared == FileKind::Binary {
                file.width
            } else {
                2352
            }
        })
        .collect();
    let mut hashes = coding::TimelineHasher::new(built, toc)?;
    let mut files = vec![Sha256::new(); prepared.len()];
    let mut evidence = top_core::EvidenceHasher::new(built.lead_out);
    let data_track = built
        .tracks
        .first()
        .filter(|t| t.data)
        .map(|t| (t.index_one, t.index_one + t.program));
    let mut data_hashes = data_track.map(|_| DataTrackHasher::new());
    let mut reader = storage.reader();
    for absolute in 0..built.lead_out {
        if absolute % CANCEL_STRIDE == 0 {
            ensure_running(options)?;
            options.report(absolute, built.lead_out);
        }
        let frame = reader.frame(absolute).map_err(|error| {
            DiscError::new(
                ErrorKind::Io,
                format!("{} frame {}: {}", error.path, error.frame, error.reason),
            )
        })?;
        hashes.push(&frame);
        let Some(track) = built.track_at(absolute) else {
            evidence.push(crate::disc::stream::session_gap_evidence());
            continue;
        };
        let sector_evidence = crate::disc::stream::cue_track_evidence(track, &widths, absolute);
        evidence.push(sector_evidence);
        if let (Some((start, end)), Some(hasher)) = (data_track, data_hashes.as_mut())
            && absolute >= start
            && absolute < end
        {
            hasher.push(&frame.raw, sector_evidence.main);
        }
        let file = &prepared[track.file_index];
        if file.declared == FileKind::Binary
            && absolute >= track.start + track.pregap
            && absolute < track.index_one + track.program
        {
            let offset = track.stored_frame + absolute - track.start - track.pregap;
            let count = usize::try_from(
                file.len
                    .saturating_sub(u64::from(offset) * u64::from(file.width))
                    .min(u64::from(file.width)),
            )
            .map_err(|_| super::overflow("source frame width"))?;
            let bytes = if file.width == 2048 {
                &frame.raw[16..16 + count]
            } else {
                &frame.raw[..count]
            };
            files[track.file_index].update(bytes);
            if track.data
                && file.width == 2352
                && let Some(note) = coding::header_anomaly(&frame.raw, absolute, track.mode2)?
            {
                anomalies.push(note);
            }
        }
    }
    options.report(built.lead_out, built.lead_out);
    for (file, hash) in prepared.iter_mut().zip(files) {
        if file.declared == FileKind::Binary {
            file.hash = hash.finalize().into();
        }
    }
    let (fingerprint, digest) = hashes.finish();
    Ok((
        fingerprint,
        digest,
        evidence.finish(),
        data_hashes.map_or_else(DataTrackHashes::default, DataTrackHasher::finish),
    ))
}

fn stream_sheet(path: &Path) -> Result<(CueSheet, Vec<u8>), DiscError> {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("iso"))
    {
        let mut file = File::open(path).map_err(|e| io_at(path, &e))?;
        let mut sync = Vec::new();
        file.by_ref()
            .take(12)
            .read_to_end(&mut sync)
            .map_err(|e| io_at(path, &e))?;
        if sync.len() == 12 && sync[0] == 0 && sync[1..11] == [0xff; 10] && sync[11] == 0 {
            return Err(DiscError::new(
                ErrorKind::UnsupportedFormat,
                "raw 2352-byte image named .iso; use a CUE with MODE1/2352 instead of cooked ISO",
            ));
        }
        // Construct the exact equivalent CUE in memory. Resolve the real ISO
        // path as a member; no scratch CUE or image copy is created.
        let name = path.file_name().and_then(|s| s.to_str()).ok_or_else(|| {
            DiscError::new(ErrorKind::InvalidTimeline, "ISO filename is not UTF-8")
        })?;
        if name.contains(['"', '\n', '\r']) {
            return Err(DiscError::new(
                ErrorKind::InvalidTimeline,
                "invalid ISO filename",
            ));
        }
        let cue = format!("FILE \"{name}\" BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\n");
        Ok((cue::parse_sheet(path, &cue)?, cue.into_bytes()))
    } else {
        let bytes = cue::read_bounded(path)?;
        // Use the bounded reader and parser rather than accepting an unbounded
        // or differently interpreted CUE on the streaming path.
        Ok((
            cue::parse_sheet(path, &cue::decode_text(path, &bytes)?)?,
            bytes,
        ))
    }
}

// Even an uncacheable timestamp participates in the admission change check.
// A pre-epoch/unsupported mtime disables cache reuse, not source validation.
#[derive(PartialEq, Eq)]
struct StreamKey {
    stamp: [u8; 32],
    cacheable: bool,
}
impl StreamKey {
    fn for_cache(&self) -> Option<&[u8; 32]> {
        self.cacheable.then_some(&self.stamp)
    }
}

fn stream_key(cue: &[u8], prepared: &[Prepared]) -> Result<StreamKey, DiscError> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"TOP-STREAM-IDENTITY-v3\0");
    hash.update(CANON_SCHEMA);
    hash.update(PCM_POLICY);
    hash.update(DECODER);
    hash.update(TRIM_POLICY);
    hash.update(super::SUBCODE_POLICY);
    hash.update(super::NORMALIZER_MATH);
    hash.update(super::DECODER_FEATURES);
    hash.update(super::DECODER_OPTIONS);
    hash.update((cue.len() as u64).to_le_bytes());
    hash.update(cue);
    let mut cacheable = true;
    for file in prepared {
        // Preload reads the pinned descriptor. Never cache those bytes under
        // the stamp of a replacement at the same path.
        let meta = file
            .file
            .metadata()
            .map_err(|e| io_at(&file.resolved, &e))?;
        let named = std::fs::metadata(&file.resolved).map_err(|e| io_at(&file.resolved, &e))?;
        if meta.len() != file.len
            || named.len() != file.len
            || crate::disc::source::device_inode(&named) != (file.dev, file.ino)
            || named.modified().ok() != meta.modified().ok()
        {
            return Err(changed(&file.resolved, "disc member changed after opening"));
        }
        let resolved = file.resolved.as_os_str().as_encoded_bytes();
        hash.update((resolved.len() as u64).to_le_bytes());
        hash.update(resolved);
        hash.update(meta.len().to_le_bytes());
        if let Ok(time) = meta.modified() {
            let (tag, elapsed) = match time.duration_since(std::time::UNIX_EPOCH) {
                Ok(elapsed) => (1, elapsed),
                Err(before) => {
                    cacheable = false;
                    (2, before.duration())
                }
            };
            hash.update([tag]);
            hash.update(elapsed.as_secs().to_le_bytes());
            hash.update(elapsed.subsec_nanos().to_le_bytes());
        } else {
            cacheable = false;
            hash.update([0]);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            hash.update(meta.ctime().to_le_bytes());
            hash.update(meta.ctime_nsec().to_le_bytes());
            hash.update(meta.dev().to_le_bytes());
            hash.update(meta.ino().to_le_bytes());
        }
        // Windows volume/file-index binding is not implemented here. Other
        // hosts bind path, length and mtime; bypass_cache forces a full rehash.
    }
    Ok(StreamKey {
        stamp: hash.finalize().into(),
        cacheable,
    })
}

pub(in crate::disc) struct CachedIdentity {
    pub fingerprint: [u8; 32],
    pub digest: [u8; 32],
    pub evidence_digest: [u8; 32],
    pub data_track: DataTrackHashes,
    pub hashes: Vec<[u8; 32]>,
    pub anomalies: Anomalies,
}
fn cache_path(options: &StreamOptions, key: &[u8; 32]) -> Option<PathBuf> {
    use std::fmt::Write;
    let mut name = String::new();
    for byte in key {
        let _ = write!(name, "{byte:02x}");
    }
    let directory = options.cache_dir.as_ref().filter(|dir| dir.is_absolute())?;
    Some(directory.join(name))
}
fn array<const N: usize>(input: &mut &[u8]) -> Option<[u8; N]> {
    let (head, tail) = input.split_at_checked(N)?;
    *input = tail;
    head.try_into().ok()
}

fn read_optional_hash<const N: usize>(input: &mut &[u8]) -> Result<Option<[u8; N]>, ()> {
    match array::<1>(input).ok_or(())?[0] {
        0 => Ok(None),
        1 => array(input).map(Some).ok_or(()),
        _ => Err(()),
    }
}

fn write_optional_hash<const N: usize>(
    file: &mut impl std::io::Write,
    hash: Option<[u8; N]>,
) -> std::io::Result<()> {
    file.write_all(&[u8::from(hash.is_some())])?;
    if let Some(hash) = hash {
        file.write_all(&hash)?;
    }
    Ok(())
}

pub(in crate::disc) fn read_identity_cache(
    options: &StreamOptions,
    key: &[u8; 32],
    files: usize,
) -> Option<CachedIdentity> {
    use sha2::{Digest, Sha256};
    if options.bypass_cache {
        return None;
    }
    let path = cache_path(options, key)?;
    let mut file = File::open(path).ok()?;
    if file.metadata().ok()?.len() > 128 * 1024 {
        return None;
    }
    let mut bytes = Vec::new();
    file.by_ref()
        .take(128 * 1024)
        .read_to_end(&mut bytes)
        .ok()?;
    let payload_len = bytes.len().checked_sub(32)?;
    let (payload, checksum) = bytes.split_at(payload_len);
    let mut hash = Sha256::new();
    hash.update(key);
    hash.update(payload);
    if hash.finalize().as_slice() != checksum {
        return None;
    }
    let mut input = payload;
    if &array::<8>(&mut input)? != b"TOP-ID04" {
        return None;
    }
    let fingerprint = array(&mut input)?;
    let digest = array(&mut input)?;
    let evidence_digest = array(&mut input)?;
    let data_track = DataTrackHashes {
        user_sha256: read_optional_hash(&mut input).ok()?,
        raw_sha1: read_optional_hash(&mut input).ok()?,
    };
    let hashes = (0..files)
        .map(|_| array(&mut input))
        .collect::<Option<Vec<_>>>()?;
    let count = u32::from_le_bytes(array(&mut input)?);
    let kept = usize::from(u16::from_le_bytes(array(&mut input)?));
    if kept > ANOMALY_CAP {
        return None;
    }
    let mut anomalies = Anomalies {
        count,
        kept: Vec::new(),
    };
    for _ in 0..kept {
        let len = usize::from(u16::from_le_bytes(array(&mut input)?));
        let (text, rest) = input.split_at_checked(len)?;
        anomalies
            .kept
            .push(std::str::from_utf8(text).ok()?.to_string());
        input = rest;
    }
    if !input.is_empty() {
        return None;
    }
    Some(CachedIdentity {
        fingerprint,
        digest,
        evidence_digest,
        data_track,
        hashes,
        anomalies,
    })
}
pub(in crate::disc) fn write_identity_cache(
    options: &StreamOptions,
    key: &[u8; 32],
    entry: &CachedIdentity,
) {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let Some(path) = cache_path(options, key) else {
        return;
    };
    let Some(parent) = path.parent() else {
        return;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return;
    }
    let temporary = parent.join(format!(
        ".{}-{}.tmp",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| -> std::io::Result<()> {
        let mut file = Vec::new();
        file.write_all(b"TOP-ID04")?;
        file.write_all(&entry.fingerprint)?;
        file.write_all(&entry.digest)?;
        file.write_all(&entry.evidence_digest)?;
        write_optional_hash(&mut file, entry.data_track.user_sha256)?;
        write_optional_hash(&mut file, entry.data_track.raw_sha1)?;
        for hash in &entry.hashes {
            file.write_all(hash)?;
        }
        file.write_all(&entry.anomalies.count.to_le_bytes())?;
        file.write_all(
            &u16::try_from(entry.anomalies.kept.len())
                .unwrap_or_default()
                .to_le_bytes(),
        )?;
        for note in &entry.anomalies.kept {
            file.write_all(&u16::try_from(note.len()).unwrap_or_default().to_le_bytes())?;
            file.write_all(note.as_bytes())?;
        }
        let mut hash = Sha256::new();
        hash.update(key);
        hash.update(&file);
        file.write_all(&hash.finalize())?;
        let mut output = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        output.write_all(&file)?;
        drop(output);
        std::fs::rename(&temporary, &path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    maintain_identity_cache(options);
}

// Host cache housekeeping is best effort. Only our hex entries and temporary
// names are touched. Fresh temporaries may belong to another active importer.
const IDENTITY_CACHE_BYTES: u64 = 16 * 1024 * 1024;
const STALE_TEMP_AGE: std::time::Duration = std::time::Duration::from_hours(24);
fn maintain_identity_cache(options: &StreamOptions) {
    let Some(directory) = options.cache_dir.as_ref().filter(|dir| dir.is_absolute()) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    let mut identities = Vec::new();
    let mut total = 0u64;
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        let temporary = name
            .strip_prefix('.')
            .and_then(|s| s.strip_suffix(".tmp"))
            .and_then(|s| s.split_once('-'))
            .is_some_and(|(pid, serial)| {
                !pid.is_empty()
                    && !serial.is_empty()
                    && pid.bytes().all(|b| b.is_ascii_digit())
                    && serial.bytes().all(|b| b.is_ascii_digit())
            });
        if temporary && modified.elapsed().is_ok_and(|age| age >= STALE_TEMP_AGE) {
            let _ = std::fs::remove_file(entry.path());
        } else if name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit()) {
            total = total.saturating_add(meta.len());
            identities.push((modified, entry.path(), meta.len()));
        }
    }
    // Oldest written entries go first; successful hits refresh their entry.
    identities.sort_unstable();
    for (_, path, len) in identities {
        if total <= IDENTITY_CACHE_BYTES {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn preload_cache_key_rejects_replacement_after_prepare() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("disc.iso");
        std::fs::write(&path, [1; 2048]).unwrap();
        let (sheet, cue) = stream_sheet(&path).unwrap();
        let prepared = prepare(&path, &sheet, &ImportOptions::new()).unwrap();
        std::fs::rename(&path, dir.path().join("original.iso")).unwrap();
        std::fs::write(&path, [2; 2048]).unwrap();
        // Exercise device/inode binding even when length and mtime match.
        #[cfg(unix)]
        let modified = prepared[0].file.metadata().unwrap().modified().unwrap();
        #[cfg(not(unix))]
        let modified = std::time::UNIX_EPOCH;
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        let Err(error) = stream_key(&cue, &prepared) else {
            panic!("accepted a replacement disc member");
        };
        assert_eq!(error.kind(), ErrorKind::SourceChanged);
    }

    #[test]
    fn disk_cache_is_bounded_and_only_stale_owned_temporaries_are_cleaned() {
        let dir = tempfile::tempdir().unwrap();
        let options = StreamOptions {
            cache_dir: Some(dir.path().to_owned()),
            ..StreamOptions::default()
        };
        for (i, time) in [1, 2, 3].into_iter().enumerate() {
            let file = File::create(dir.path().join(format!("{i:064x}"))).unwrap();
            // Sparse files: test byte accounting without allocating 24 MiB.
            file.set_len(IDENTITY_CACHE_BYTES / 2).unwrap();
            file.set_times(
                std::fs::FileTimes::new()
                    .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(time)),
            )
            .unwrap();
        }
        let stale = dir.path().join(".123-0.tmp");
        File::create(&stale)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(std::time::UNIX_EPOCH))
            .unwrap();
        let fresh = dir.path().join(".123-1.tmp");
        std::fs::write(&fresh, []).unwrap();
        let unrelated = dir.path().join("notes.tmp");
        std::fs::write(&unrelated, []).unwrap();
        maintain_identity_cache(&options);
        assert!(!dir.path().join(format!("{:064x}", 0)).exists());
        assert!(dir.path().join(format!("{:064x}", 1)).exists());
        assert!(dir.path().join(format!("{:064x}", 2)).exists());
        assert!(!stale.exists());
        assert!(fresh.exists() && unrelated.exists());
    }

    #[test]
    fn default_empty_and_relative_cache_locations_cannot_write() {
        assert!(StreamOptions::default().cache_dir.is_none());
        for directory in [None, Some(PathBuf::new()), Some(PathBuf::from("relative"))] {
            let options = StreamOptions {
                cache_dir: directory,
                ..StreamOptions::default()
            };
            assert!(cache_path(&options, &[0; 32]).is_none());
        }
    }
}
