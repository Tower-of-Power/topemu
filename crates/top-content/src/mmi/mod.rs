// SPDX-License-Identifier: MPL-2.0
//! Host-side Mega LD MMI admission. See media-mmi.md and ADR-0017.

mod analog;
mod archive;
mod directory;
mod manifest;
mod qoi2;
mod vbi;
mod video;

use std::fmt;
use std::io;
use std::path::Path;

use sha2::{Digest, Sha256};
use top_core::{CdMedia, FrameSource};

use crate::disc::{DiscError, EmbeddedCue, FileRange, LEAD_OUT_LIMIT, SECTOR_BYTES};

use self::archive::Archive;

pub use analog::AnalogSource;
pub use top_core::{PictureVbi, VbiEntry, VbiField, VbiTable};
pub use video::{RgbPicture, VideoSource};

const PAIRS_PER_ABA: u64 = 588;

/// The failure categories in media-mmi.md §5.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ErrorKind {
    ArchiveMember,
    ManifestSide,
    UnsupportedStream,
    VideoIndex,
    PictureData,
    AudioExtent,
    DigitalLayout,
    IdentityMismatch,
}

/// Archive diagnostics that callers may present separately from malformed ZIP data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ArchiveFailure {
    InvalidMember,
    UnsupportedCompression,
    Encryption,
    ChecksumMismatch,
}

/// An admission or rebind failure with its side, stream or member context.
#[derive(Debug)]
pub struct MmiError {
    kind: ErrorKind,
    detail: String,
    disc: Option<DiscError>,
    archive: Option<ArchiveFailure>,
}

impl MmiError {
    fn new(kind: ErrorKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
            disc: None,
            archive: (kind == ErrorKind::ArchiveMember).then_some(ArchiveFailure::InvalidMember),
        }
    }

    fn archive(kind: ArchiveFailure, detail: impl Into<String>) -> Self {
        let mut error = Self::new(ErrorKind::ArchiveMember, detail);
        error.archive = Some(kind);
        error
    }

    fn digital(error: DiscError) -> Self {
        Self {
            kind: ErrorKind::DigitalLayout,
            detail: error.to_string(),
            disc: Some(error),
            archive: None,
        }
    }

    fn context(mut self, context: impl fmt::Display) -> Self {
        self.detail = format!("{context}: {}", self.detail);
        self
    }

    #[must_use]
    pub const fn kind(&self) -> ErrorKind {
        self.kind
    }

    #[must_use]
    pub const fn archive_failure(&self) -> Option<ArchiveFailure> {
        self.archive
    }

    /// The original CUE or disc-admission diagnostic, when present.
    #[must_use]
    pub const fn disc_error(&self) -> Option<&DiscError> {
        self.disc.as_ref()
    }
}

impl fmt::Display for MmiError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{:?}: {}", self.kind, self.detail)
    }
}

impl std::error::Error for MmiError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.disc.as_ref().map(|error| error as _)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscFormat {
    Cav,
    Clv,
}

/// QON pictures are stored in lead-in, active, then lead-out order.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VideoRegions {
    pub lead_in: u32,
    pub active: u32,
    pub lead_out: u32,
}

impl VideoRegions {
    #[must_use]
    pub fn total(self) -> Option<u32> {
        self.lead_in
            .checked_add(self.active)?
            .checked_add(self.lead_out)
    }
}

/// Provenance of one referenced ZIP member, over its complete uncompressed bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberIdentity {
    pub name: String,
    pub len: u64,
    pub sha256: [u8; 32],
}

/// A verified, bounded uncompressed member. The archive or private staging
/// descriptor stays pinned for as long as a consumer holds a handle.
#[derive(Clone, Debug)]
pub struct MemberSource {
    name: String,
    hash: [u8; 32],
    data: FileRange,
}

impl MemberSource {
    #[must_use]
    pub fn identity(&self) -> MemberIdentity {
        MemberIdentity {
            name: self.name.clone(),
            len: self.len(),
            sha256: self.hash,
        }
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub const fn len(&self) -> u64 {
        self.data.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Read exactly `bytes.len()` bytes at a member-relative offset.
    ///
    /// # Errors
    /// Returns an error for an out-of-member request or failed host I/O.
    pub fn read_exact_at(&self, offset: u64, bytes: &mut [u8]) -> io::Result<()> {
        self.data.read_exact_at(offset, bytes)
    }

    fn bounded_bytes(&self, limit: u64, kind: ErrorKind) -> Result<Vec<u8>, MmiError> {
        let len = usize::try_from(self.len())
            .ok()
            .filter(|_| self.len() <= limit)
            .ok_or_else(|| {
                MmiError::new(
                    kind,
                    format!(
                        "{}: length {} exceeds {limit} bytes",
                        self.name(),
                        self.len()
                    ),
                )
            })?;
        let mut bytes = vec![0; len];
        self.read_exact_at(0, &mut bytes).map_err(|error| {
            MmiError::new(ErrorKind::ArchiveMember, error.to_string()).context(self.name())
        })?;
        Ok(bytes)
    }
}

/// An admitted side and the media sources identified by its canonical digest.
pub struct SideManifest {
    pub name: String,
    pub sequence_no: u32,
    pub volume_no: u32,
    pub side_no: u32,
    pub format: DiscFormat,
    pub digital: CdMedia,
    pub digital_members: Vec<MemberIdentity>,
    pub analog: AnalogSource,
    pub video: VideoSource,
    pub vbi_table: VbiTable,
    vbi_indexing_time: std::time::Duration,
    identity: [u8; 32],
}

impl SideManifest {
    #[must_use]
    pub const fn identity(&self) -> [u8; 32] {
        self.identity
    }

    #[must_use]
    pub const fn vbi_table_hash(&self) -> [u8; 32] {
        self.vbi_table.digest()
    }

    /// Host time for payload validation, VBI extraction and table hashing.
    #[must_use]
    pub const fn vbi_indexing_time(&self) -> std::time::Duration {
        self.vbi_indexing_time
    }

    /// Compare a saved side identity with the admitted media.
    ///
    /// # Errors
    /// Returns [`ErrorKind::IdentityMismatch`] if the digest differs.
    pub fn verify_identity(&self, expected: [u8; 32]) -> Result<(), MmiError> {
        verify_identity(expected, self.identity)
            .map_err(|error| error.context(format!("side {:?}", self.name)))
    }
}

impl From<&SideManifest> for top_core::LdSide {
    fn from(side: &SideManifest) -> Self {
        let regions = side.video.regions();
        Self {
            sequence: side.sequence_no,
            side: side.side_no,
            format: match side.format {
                DiscFormat::Cav => top_core::LdFormat::Cav,
                DiscFormat::Clv => top_core::LdFormat::Clv,
            },
            regions: top_core::LdRegions {
                lead_in: regions.lead_in,
                active: regions.active,
                lead_out: regions.lead_out,
            },
            digital: std::sync::Arc::new(side.digital.clone()),
            analog: std::sync::Arc::new(side.analog.clone()),
            vbi: side.vbi_table.clone(),
            video_identity: side.video.source().identity().sha256,
            identity: side.identity,
        }
    }
}

/// Decode a zero-based QON picture in the admitted side's presentation order.
/// The result includes the uncropped rows of both fields. The caller can hold
/// the side as a shared immutable binding for a decode worker.
///
/// # Errors
/// Returns a typed error for an out-of-range picture, failed member read or
/// malformed payload.
pub fn decode(side: &SideManifest, picture_index: u32) -> Result<RgbPicture, MmiError> {
    side.video
        .decode_picture(picture_index)
        .map_err(|error| error.context(format!("side {:?}", side.name)))
}

/// Admitted sides sorted by increasing sequence number.
pub struct MmiSet {
    pub name: String,
    pub catalog_id: Option<String>,
    pub region_code: Option<String>,
    pub manifest: MemberIdentity,
    sides: Vec<SideManifest>,
    identity: [u8; 32],
}

impl MmiSet {
    /// Open an MMI using a caller-supplied, disk-backed staging directory.
    /// A memory-backed filesystem such as tmpfs charges deflated media to RAM.
    /// Staging files live only while their descriptors are needed. The archive
    /// is verified at open and must remain unchanged during use.
    ///
    /// # Errors
    /// Returns a typed error for invalid media or failed host I/O.
    pub fn open(path: &Path, staging_dir: &Path) -> Result<Self, MmiError> {
        open(path, staging_dir).map_err(|error| error.context(path.display()))
    }

    #[must_use]
    pub fn sides(&self) -> &[SideManifest] {
        &self.sides
    }

    /// Transfer the admitted sides in sequence order for use as disc entries.
    #[must_use]
    pub fn into_sides(self) -> Vec<SideManifest> {
        self.sides
    }

    /// Use the first side only when the caller supplied no selection.
    ///
    /// # Errors
    /// Returns [`ErrorKind::ManifestSide`] when a requested name is absent.
    pub fn side(&self, name: Option<&str>) -> Result<&SideManifest, MmiError> {
        let side = match name {
            Some(name) => self.sides.iter().find(|side| side.name == name),
            None => self.sides.first(),
        };
        side.ok_or_else(|| {
            MmiError::new(
                ErrorKind::ManifestSide,
                format!("no MMI side matching {name:?}"),
            )
        })
    }

    #[must_use]
    pub const fn identity(&self) -> [u8; 32] {
        self.identity
    }

    /// Compare a saved ordered-set identity with the admitted media.
    ///
    /// # Errors
    /// Returns [`ErrorKind::IdentityMismatch`] if the digest differs.
    pub fn verify_identity(&self, expected: [u8; 32]) -> Result<(), MmiError> {
        verify_identity(expected, self.identity)
    }
}

/// Descriptive metadata for the library. Media validation happens on launch.
pub struct MediaInfo {
    pub name: String,
    pub catalog_id: Option<String>,
    pub region_code: Option<String>,
    pub manifest_sha256: [u8; 32],
}

impl MediaInfo {
    /// Read the bounded MediaInfo.json without reading or staging side payloads.
    ///
    /// # Errors
    /// Reports an invalid archive directory or Mega LD manifest.
    pub fn probe(path: &Path) -> Result<Self, MmiError> {
        let archive = Archive::open(path)?;
        let (manifest, identity) = read_manifest(&archive)?;
        archive.check_unchanged()?;
        Ok(Self {
            name: manifest.name,
            catalog_id: manifest.catalog_id,
            region_code: manifest.region_code,
            manifest_sha256: identity.sha256,
        })
    }
}

fn read_manifest(archive: &Archive) -> Result<(manifest::Manifest, MemberIdentity), MmiError> {
    let (bytes, info) = archive.metadata("MediaInfo.json")?;
    let manifest = manifest::parse(&bytes).map_err(|error| error.context(&info.name))?;
    Ok((manifest, info))
}

fn open(path: &Path, staging_dir: &Path) -> Result<MmiSet, MmiError> {
    let mut archive = Archive::open(path)?;
    let (manifest, info) = read_manifest(&archive)?;
    let mut sides = Vec::with_capacity(manifest.sides.len());
    for side in manifest.sides {
        let context = format!("side {:?}", side.name);
        sides.push(
            admit_side(&mut archive, staging_dir, side).map_err(|error| error.context(context))?,
        );
    }
    archive.check_unchanged()?;
    let mut hash = Identity::new(b"mld-set-v1");
    hash.field(&(sides.len() as u64).to_le_bytes());
    for side in &sides {
        hash.field(&side.identity);
    }
    Ok(MmiSet {
        name: manifest.name,
        catalog_id: manifest.catalog_id,
        region_code: manifest.region_code,
        manifest: info,
        sides,
        identity: hash.finish(),
    })
}

fn admit_side(
    archive: &mut Archive,
    staging_dir: &Path,
    side: manifest::Medium,
) -> Result<SideManifest, MmiError> {
    let entry = archive.entry(&side.video)?.ok_or_else(|| {
        MmiError::new(
            ErrorKind::ArchiveMember,
            format!("RawVideo: missing ZIP member {:?}", side.video),
        )
    })?;
    if !entry.stored() {
        return Err(MmiError::new(
            ErrorKind::UnsupportedStream,
            format!("RawVideo {:?} must be stored", side.video),
        ));
    }
    let audio_len = archive
        .entry(&side.audio)?
        .ok_or_else(|| {
            MmiError::new(
                ErrorKind::ArchiveMember,
                format!("RawAudio: missing ZIP member {:?}", side.audio),
            )
        })?
        .len;
    // The u32 picture count keeps both the pair count and the byte limit within u64.
    let skip_pairs = u64::from(side.regions.lead_in) * 44_100 * 1001 / 30_000;
    let max_audio_bytes = 4 * (skip_pairs + u64::from(LEAD_OUT_LIMIT) * PAIRS_PER_ABA);
    if audio_len > max_audio_bytes {
        return Err(MmiError::new(
            ErrorKind::AudioExtent,
            format!(
                "RawAudio {:?}: declared length {audio_len} exceeds {max_audio_bytes} bytes",
                side.audio
            ),
        ));
    }
    let video = video::admit(
        archive.verify(&side.video, staging_dir)?,
        side.regions,
        side.video_channels,
    )
    .map_err(|error| error.context("RawVideo"))?;
    let vbi_start = std::time::Instant::now();
    let vbi_table = vbi::index(&video, side.format).map_err(|error| error.context("RawVideo"))?;
    let vbi_indexing_time = vbi_start.elapsed();
    let (digital, digital_members) =
        admit_digital(archive, staging_dir, &side.cue).map_err(|error| error.context("Redbook"))?;
    let analog = analog::admit(
        archive
            .verify(&side.audio, staging_dir)
            .map_err(|error| error.context("RawAudio"))?,
        skip_pairs,
        digital.lead_out(),
    )
    .map_err(|error| error.context("RawAudio"))?;
    let mut side = SideManifest {
        name: side.name,
        sequence_no: side.sequence_no,
        volume_no: side.volume_no,
        side_no: side.side_no,
        format: side.format,
        digital,
        digital_members,
        analog,
        video,
        vbi_table,
        vbi_indexing_time,
        identity: [0; 32],
    };
    side.identity = side_digest(&side);
    Ok(side)
}

fn admit_digital(
    archive: &mut Archive,
    staging_dir: &Path,
    name: &str,
) -> Result<(CdMedia, Vec<MemberIdentity>), MmiError> {
    let entry = archive.entry(name)?.ok_or_else(|| {
        MmiError::new(
            ErrorKind::ArchiveMember,
            format!("missing CUE member {name:?}"),
        )
    })?;
    if entry.len > EmbeddedCue::MAX_BYTES {
        return Err(MmiError::digital(DiscError::new(
            crate::disc::ErrorKind::BoundExceeded,
            format!(
                "{name}: CUE length {} exceeds {} bytes",
                entry.len,
                EmbeddedCue::MAX_BYTES
            ),
        )));
    }
    let cue_source = archive.verify(name, staging_dir)?;
    let path = Path::new(cue_source.name());
    let cue = EmbeddedCue::parse(
        path,
        &cue_source.bounded_bytes(EmbeddedCue::MAX_BYTES, ErrorKind::DigitalLayout)?,
    )
    .map_err(MmiError::digital)?;
    let names = binary_member_names(archive, &cue, cue_source.name())?;
    let mut sources = vec![cue_source.identity()];
    let mut members = Vec::with_capacity(names.len());
    for name in names {
        let source = archive
            .verify(&name, staging_dir)
            .map_err(|error| error.context(format!("CUE {}", cue_source.name())))?;
        sources.push(source.identity());
        members.push((source.name, source.data));
    }
    let sbi = path.with_extension("sbi");
    if archive.entry(&sbi.to_string_lossy())?.is_some() {
        return Err(MmiError::digital(DiscError::new(
            crate::disc::ErrorKind::UnsupportedFormat,
            format!("{}: unsupported SBI overlay", sbi.display()),
        )));
    }
    let sub = path.with_extension("sub");
    let sub = sub.to_string_lossy();
    let overlay = if let Some(entry) = archive.entry(&sub)? {
        if !entry.len.is_multiple_of(96) || entry.len > EmbeddedCue::MAX_SUBCODE_BYTES {
            return Err(MmiError::digital(DiscError::new(
                crate::disc::ErrorKind::UnsupportedLayout,
                format!("{sub}: invalid .sub overlay length {}", entry.len),
            )));
        }
        let source = archive.verify(&sub, staging_dir)?;
        sources.push(source.identity());
        Some(source.data)
    } else {
        None
    };
    let digital = cue.mount(members, overlay).map_err(MmiError::digital)?;
    Ok((digital, sources))
}

/// Check the total declared extent before hashing or staging any BINARY member.
fn binary_member_names(
    archive: &Archive,
    cue: &EmbeddedCue,
    cue_name: &str,
) -> Result<Vec<String>, MmiError> {
    let parent = cue_name.rsplit_once('/').map(|(parent, _)| parent);
    let mut total = 0u64;
    let mut names = Vec::new();
    for relative in cue.members() {
        let relative = relative.map_err(MmiError::digital)?;
        let name = match parent {
            Some(parent) => format!("{parent}/{relative}"),
            None => relative,
        };
        let len = archive
            .entry(&name)?
            .ok_or_else(|| {
                MmiError::new(
                    ErrorKind::ArchiveMember,
                    format!("CUE {cue_name}: missing ZIP member {name:?}"),
                )
            })?
            .len;
        total = total.saturating_add(len);
        if total > EmbeddedCue::MAX_MEMBER_BYTES {
            return Err(MmiError::digital(DiscError::new(
                crate::disc::ErrorKind::BoundExceeded,
                format!(
                    "CUE {cue_name}: total BINARY length {total} exceeds {} bytes at {name:?}",
                    EmbeddedCue::MAX_MEMBER_BYTES
                ),
            )));
        }
        names.push(name);
    }
    Ok(names)
}

fn side_digest(side: &SideManifest) -> [u8; 32] {
    let mut hash = Identity::new(b"mld-side-v2");
    hash.field(&side.sequence_no.to_le_bytes());
    hash.field(&side.volume_no.to_le_bytes());
    hash.field(&side.side_no.to_le_bytes());
    hash.field(b"LD");
    hash.field(match side.format {
        DiscFormat::Cav => b"CAV",
        DiscFormat::Clv => b"CLV",
    });
    for count in [
        side.video.regions.lead_in,
        side.video.regions.active,
        side.video.regions.lead_out,
    ] {
        hash.field(&count.to_le_bytes());
    }
    // Digital stream length is canonical, independent of CUE and BIN packaging.
    hash.field(&(u64::from(side.digital.lead_out()) * SECTOR_BYTES).to_le_bytes());
    hash.field(&side.digital.identity());
    hash.field(&side.digital.media_digest());
    hash.field(&side.analog.source().len().to_le_bytes());
    hash.field(&side.analog.source().hash);
    hash.field(&side.analog.identity());
    hash.field(&side.analog.media_digest());
    hash.field(&side.video.source.len().to_le_bytes());
    hash.field(&side.video.source.hash);
    hash.field(&side.vbi_table_hash());
    hash.finish()
}

struct Identity(Sha256);

impl Identity {
    fn new(domain: &[u8]) -> Self {
        let mut identity = Self(Sha256::new());
        identity.field(domain);
        identity
    }

    fn field(&mut self, data: &[u8]) {
        self.0.update((data.len() as u64).to_le_bytes());
        self.0.update(data);
    }

    fn finish(self) -> [u8; 32] {
        self.0.finalize().into()
    }
}

fn verify_identity(expected: [u8; 32], actual: [u8; 32]) -> Result<(), MmiError> {
    if expected == actual {
        Ok(())
    } else {
        Err(MmiError::new(
            ErrorKind::IdentityMismatch,
            format!("expected digest {expected:02x?}, got {actual:02x?}"),
        ))
    }
}

#[cfg(test)]
mod tests;
