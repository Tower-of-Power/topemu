// SPDX-License-Identifier: MPL-2.0
//! Host-side SNES MSU-1 pack discovery (MD+ companion rule), manifest decoding,
//! `MSU1` PCM header/loop validation, and deterministic cached/resident media
//! providers (`crates/top-core/src/snes/cart.rs` §§4–8, issue #932).
//!
//! # Discovery Policy
//!
//! Automatic companion discovery follows the MD+ rule:
//!
//! 1. Given a ROM at `<dir>/<stem>.<ext>`, check ONLY `<dir>/<stem>.msu` (and
//!    its uppercase sibling `<dir>/<stem>.MSU` to detect conflicting case
//!    aliases on case-sensitive filesystems). Never list the directory when no
//!    matching `.msu` marker exists, never search subdirectories, never match
//!    generic `msu1.rom` / `track-<n>.pcm`, and never activate MSU-1 from a
//!    bare `.pcm` file alone.
//! 2. Once `<stem>.msu` is confirmed present (including a zero-byte audio-only
//!    marker), inspect `<dir>` once for `<stem>-<n>.pcm` where `<n>` is an
//!    unsigned 16-bit unpadded decimal track number (`0`..=`65535`).
//! 3. Conflicting case aliases (`<stem>.msu` + `<stem>.MSU`, or
//!    `<stem>-1.pcm` + `<stem>-1.PCM` as distinct files) fail with
//!    [`Msu1ContentError::ConflictingCandidates`] and require an explicit
//!    [`Msu1PackSelection`].
//! 4. An explicit pack selection ("Choose pack…") also admits audio-only packs
//!    with no `.msu` file (`data_path: None`) and explicitly bound track files.

use std::{
    collections::BTreeMap,
    fmt,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use sha2::{Digest, Sha256};
pub use top_cart::snes::{
    MSU1_BYTES_PER_FRAME, MSU1_EMPTY_SHA256, MSU1_MAX_DATA_LEN, MSU1_PCM_HEADER_LEN,
    MSU1_PCM_MAGIC, MSU1_REVISION, MSU1_SAMPLE_RATE, MSU1_SIGNATURE, Msu1DataDescriptor,
    Msu1Manifest, Msu1ManifestError, Msu1PcmError, Msu1PcmHeader, Msu1ReadError, Msu1Source,
    Msu1TrackDescriptor, ResidentMsu1Source, parse_msu1_pcm_header,
};

const HASH_CHUNK_BYTES: usize = 64 * 1024;
const DATA_PAGE_BYTES: u64 = 4096;
const AUDIO_PAGE_FRAMES: u64 = 1024;

/// Typed host-side diagnostic returned by MSU-1 pack discovery, decoding, or loading.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Msu1ContentError {
    /// Filesystem I/O failure reading or inspecting a pack file.
    Io { path: PathBuf, detail: String },
    /// Conflicting case/alias candidates require an explicit pack selection.
    ConflictingCandidates {
        role: &'static str,
        first: PathBuf,
        second: PathBuf,
    },
    /// An explicitly bound `.pcm` track failed header, extent, or loop validation.
    InvalidPcmTrack {
        track: u16,
        path: PathBuf,
        error: Msu1PcmError,
    },
    /// Immutable manifest validation failed (e.g., data > 4 GiB or duplicate track).
    Manifest(Msu1ManifestError),
    /// Backing file changed on disk after manifest construction.
    ContentChanged { path: PathBuf },
}

impl fmt::Display for Msu1ContentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, detail } => {
                write!(f, "Could not read MSU-1 asset {}: {detail}", path.display())
            }
            Self::ConflictingCandidates {
                role,
                first,
                second,
            } => write!(
                f,
                "Conflicting MSU-1 {role} candidates {} and {}; choose an explicit pack manifest",
                first.display(),
                second.display()
            ),
            Self::InvalidPcmTrack { track, path, error } => write!(
                f,
                "MSU-1 track {track} ({}) is invalid: {error}",
                path.display()
            ),
            Self::Manifest(err) => err.fmt(f),
            Self::ContentChanged { path } => write!(
                f,
                "MSU-1 asset {} changed on disk after manifest verification",
                path.display()
            ),
        }
    }
}

impl std::error::Error for Msu1ContentError {}

impl From<Msu1ManifestError> for Msu1ContentError {
    fn from(value: Msu1ManifestError) -> Self {
        Self::Manifest(value)
    }
}

/// Non-fatal diagnostic for an invalid `<stem>-<n>.pcm` discovered alongside
/// `<stem>.msu`. The invalid track is excluded from the valid manifest so the
/// guest observes status bit 3 (track error) when selecting it (`cart.rs` §4).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Msu1TrackDiagnostic {
    pub track: u16,
    pub path: PathBuf,
    pub error: Msu1PcmError,
}

/// Explicit host pack selection ("Choose pack…"), supporting both data+audio
/// packs and explicit audio-only packs without a `.msu` file (`cart.rs` §4).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Msu1PackSelection {
    /// Optional `.msu` data file (`None` binds an empty 0-byte data object).
    pub data_path: Option<PathBuf>,
    /// Explicitly bound `(track_number, pcm_path)` pairs.
    pub tracks: Vec<(u16, PathBuf)>,
}

/// Validated, immutable MSU-1 pack ready to build a resident or cached [`Msu1Source`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Msu1LoadedPack {
    manifest: Msu1Manifest,
    data_path: Option<PathBuf>,
    track_paths: BTreeMap<u16, PathBuf>,
    diagnostics: Vec<Msu1TrackDiagnostic>,
}

impl Msu1LoadedPack {
    /// Immutable manifest bound to SNES machine and savestate identity.
    #[must_use]
    pub const fn manifest(&self) -> &Msu1Manifest {
        &self.manifest
    }

    /// Resolved `.msu` data file path, if any.
    #[must_use]
    pub fn data_path(&self) -> Option<&Path> {
        self.data_path.as_deref()
    }

    /// Resolved valid `.pcm` track file paths keyed by 16-bit track number.
    #[must_use]
    pub const fn track_paths(&self) -> &BTreeMap<u16, PathBuf> {
        &self.track_paths
    }

    /// Diagnostics for any invalid `.pcm` files ignored during companion discovery.
    #[must_use]
    pub fn diagnostics(&self) -> &[Msu1TrackDiagnostic] {
        &self.diagnostics
    }

    /// Load the entire verified pack into a resident in-memory [`ResidentMsu1Source`],
    /// checking that no file changed on disk since manifest construction.
    ///
    /// # Errors
    /// Reports I/O failures or [`Msu1ContentError::ContentChanged`] if bytes
    /// on disk no longer match the verified manifest digest.
    pub fn load_resident(&self) -> Result<Arc<ResidentMsu1Source>, Msu1ContentError> {
        let data: Box<[u8]> = if let Some(path) = &self.data_path {
            let bytes = fs::read(path).map_err(|err| io_err(path, &err))?;
            if u64::try_from(bytes.len()).unwrap_or(u64::MAX) != self.manifest.data().len {
                return Err(Msu1ContentError::ContentChanged { path: path.clone() });
            }
            if !bytes.is_empty() && sha256_slice(&bytes) != self.manifest.data().sha256 {
                return Err(Msu1ContentError::ContentChanged { path: path.clone() });
            }
            bytes.into_boxed_slice()
        } else {
            Box::new([])
        };

        let mut pcm_tracks = Vec::with_capacity(self.track_paths.len());
        for (&track_num, path) in &self.track_paths {
            let Some(expected) = self.manifest.track(track_num) else {
                continue;
            };
            let bytes = fs::read(path).map_err(|err| io_err(path, &err))?;
            if u64::try_from(bytes.len()).unwrap_or(u64::MAX) != expected.file_bytes()
                || sha256_slice(&bytes) != expected.sha256
            {
                return Err(Msu1ContentError::ContentChanged { path: path.clone() });
            }
            pcm_tracks.push((track_num, bytes.into_boxed_slice()));
        }

        let source = ResidentMsu1Source::from_raw(data, pcm_tracks)?;
        if source.manifest() != &self.manifest {
            let path = self
                .data_path
                .clone()
                .unwrap_or_else(|| PathBuf::from("<msu1-manifest>"));
            return Err(Msu1ContentError::ContentChanged { path });
        }
        Ok(Arc::new(source))
    }

    /// Open a page-cached host-backed [`CachedMsu1Source`] bound to this immutable
    /// manifest. When `non_blocking` is `true`, cache misses return
    /// [`Msu1ReadError::DataCacheMiss`] / [`Msu1ReadError::AudioCacheMiss`] so
    /// the host can prefetch without ever affecting guest timing.
    #[must_use]
    pub fn open_cached(&self, non_blocking: bool) -> Arc<CachedMsu1Source> {
        Arc::new(CachedMsu1Source {
            manifest: self.manifest.clone(),
            data_path: self.data_path.clone(),
            track_paths: self.track_paths.clone(),
            non_blocking,
            cache: Mutex::new(PageCache::default()),
        })
    }
}

/// Probe for an automatic companion `<stem>.msu` next to `rom_path` following
/// the MD+ companion discovery rule (`cart.rs` §4).
///
/// Never lists the ROM directory when `<stem>.msu` is absent and never matches
/// unrelated `.msu` files, generic `msu1.rom`, or bare `.pcm` files.
///
/// # Errors
/// Returns [`Msu1ContentError::ConflictingCandidates`] if both `<stem>.msu` and
/// `<stem>.MSU` exist as distinct files on a case-sensitive filesystem, or
/// [`Msu1ContentError::Io`] on permission/stat errors other than `NotFound`.
pub fn discover_msu1_companion(rom_path: &Path) -> Result<Option<PathBuf>, Msu1ContentError> {
    let Some(stem) = rom_path.file_stem().and_then(|s| s.to_str()) else {
        return Ok(None);
    };
    if stem.is_empty() {
        return Ok(None);
    }
    let dir = rom_path.parent().unwrap_or_else(|| Path::new(""));
    let lower = dir.join(format!("{stem}.msu"));
    let upper = dir.join(format!("{stem}.MSU"));

    let lower_meta = probe_regular_file(&lower)?;
    let upper_meta = probe_regular_file(&upper)?;

    match (lower_meta, upper_meta) {
        (None, None) => Ok(None),
        (Some(_), None) => Ok(Some(lower)),
        (None, Some(_)) => Ok(Some(upper)),
        (Some(lm), Some(um)) => {
            if same_file(&lower, &lm, &upper, &um) {
                Ok(Some(lower))
            } else {
                Err(Msu1ContentError::ConflictingCandidates {
                    role: "data (.msu)",
                    first: lower,
                    second: upper,
                })
            }
        }
    }
}

/// Parse `<stem>-<n>.pcm` (or `.PCM`) where `<n>` is an unpadded unsigned
/// 16-bit decimal integer (`0`..=`65535`).
///
/// Returns `Some((track_number, is_lowercase_ext))` on match, or `None` for
/// padded numbers (`01`, `00`), out-of-range numbers, or unrelated names.
#[must_use]
pub fn parse_msu1_track_filename(stem: &str, file_name: &str) -> Option<(u16, bool)> {
    let rest = file_name.strip_prefix(stem)?.strip_prefix('-')?;
    let (digits, lowercase) = if let Some(d) = rest.strip_suffix(".pcm") {
        (d, true)
    } else if let Some(d) = rest.strip_suffix(".PCM") {
        (d, false)
    } else {
        return None;
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if digits.len() > 1 && digits.starts_with('0') {
        return None;
    }
    let track = digits.parse::<u16>().ok()?;
    Some((track, lowercase))
}

/// Discover and validate an automatic companion MSU-1 pack next to `rom_path`.
///
/// Returns `Ok(None)` without listing the ROM directory when `<stem>.msu` is
/// absent. Invalid discovered `<stem>-<n>.pcm` files are reported in
/// [`Msu1LoadedPack::diagnostics`] and excluded from the valid track map.
///
/// # Errors
/// Rejects conflicting case aliases, oversized `.msu` files (`> 2^32` bytes),
/// or filesystem I/O failures.
pub fn load_msu1_companion_pack(
    rom_path: &Path,
) -> Result<Option<Msu1LoadedPack>, Msu1ContentError> {
    let Some(msu_path) = discover_msu1_companion(rom_path)? else {
        return Ok(None);
    };
    let Some(stem) = rom_path.file_stem().and_then(|s| s.to_str()) else {
        return Ok(None);
    };
    let dir = rom_path.parent().unwrap_or_else(|| Path::new("."));
    let data_desc = inspect_data_file(&msu_path)?;
    let candidates = scan_companion_tracks(dir, stem)?;

    let mut descriptors = Vec::new();
    let mut track_paths = BTreeMap::new();
    let mut diagnostics = Vec::new();
    for (track_num, path) in candidates {
        match inspect_pcm_file(track_num, &path)? {
            Ok(desc) => {
                descriptors.push(desc);
                track_paths.insert(track_num, path);
            }
            Err(error) => {
                diagnostics.push(Msu1TrackDiagnostic {
                    track: track_num,
                    path,
                    error,
                });
            }
        }
    }

    let manifest = Msu1Manifest::new(data_desc, descriptors)?;
    Ok(Some(Msu1LoadedPack {
        manifest,
        data_path: Some(msu_path),
        track_paths,
        diagnostics,
    }))
}

/// Load and strictly validate an explicit MSU-1 pack selection ("Choose pack…").
///
/// Accepts audio-only packs (`selection.data_path == None`) and rejects any
/// duplicate track number or invalid explicitly bound `.pcm` track at manifest
/// validation (`cart.rs` §4, U-1582).
///
/// # Errors
/// Reports I/O errors, duplicate track bindings, oversized data objects, or
/// invalid `.pcm` headers/loop points.
pub fn load_msu1_explicit_pack(
    selection: &Msu1PackSelection,
) -> Result<Msu1LoadedPack, Msu1ContentError> {
    let data_desc = match &selection.data_path {
        Some(path) => inspect_data_file(path)?,
        None => Msu1DataDescriptor::EMPTY,
    };

    let mut track_paths = BTreeMap::new();
    for (track_num, path) in &selection.tracks {
        if track_paths.insert(*track_num, path.clone()).is_some() {
            return Err(Msu1ContentError::Manifest(
                Msu1ManifestError::DuplicateTrack(*track_num),
            ));
        }
    }

    let mut descriptors = Vec::with_capacity(track_paths.len());
    for (&track_num, path) in &track_paths {
        match inspect_pcm_file(track_num, path)? {
            Ok(desc) => descriptors.push(desc),
            Err(error) => {
                return Err(Msu1ContentError::InvalidPcmTrack {
                    track: track_num,
                    path: path.clone(),
                    error,
                });
            }
        }
    }

    let manifest = Msu1Manifest::new(data_desc, descriptors)?;
    Ok(Msu1LoadedPack {
        manifest,
        data_path: selection.data_path.clone(),
        track_paths,
        diagnostics: Vec::new(),
    })
}

#[derive(Default)]
struct PageCache {
    data_pages: BTreeMap<u64, Box<[u8]>>,
    audio_pages: BTreeMap<(u16, u64), Box<[[i16; 2]]>>,
}

/// Host-side page-cached [`Msu1Source`] backed by verified files on disk.
///
/// Supports both non-blocking pause-on-miss execution (`DataCacheMiss` /
/// `AudioCacheMiss`) and blocking synchronous host prefetch without ever
/// exposing disk latency to guest registers or deadlines.
pub struct CachedMsu1Source {
    manifest: Msu1Manifest,
    data_path: Option<PathBuf>,
    track_paths: BTreeMap<u16, PathBuf>,
    non_blocking: bool,
    cache: Mutex<PageCache>,
}

impl CachedMsu1Source {
    /// Evict all cached pages (resetting the host provider to a cold cache).
    pub fn clear_cache(&self) {
        if let Ok(mut guard) = self.cache.lock() {
            guard.data_pages.clear();
            guard.audio_pages.clear();
        }
    }

    /// Prefetch the data page covering `offset` into the host cache.
    ///
    /// # Errors
    /// Reports host I/O failures or out-of-range offsets.
    pub fn warm_data_at(&self, offset: u64) -> Result<(), Msu1ReadError> {
        let page_idx = offset / DATA_PAGE_BYTES;
        let page = self.load_data_page(page_idx, offset)?;
        let mut guard = self
            .cache
            .lock()
            .map_err(|_| Msu1ReadError::DataIoError { offset })?;
        guard.data_pages.insert(page_idx, page);
        Ok(())
    }

    /// Prefetch the PCM page covering `(track, frame)` into the host cache.
    ///
    /// # Errors
    /// Reports host I/O failures or out-of-range frames.
    pub fn warm_audio_at(&self, track: u16, frame: u64) -> Result<(), Msu1ReadError> {
        let page_idx = frame / AUDIO_PAGE_FRAMES;
        let page = self.load_audio_page(track, page_idx, frame)?;
        let mut guard = self
            .cache
            .lock()
            .map_err(|_| Msu1ReadError::AudioIoError { track, frame })?;
        guard.audio_pages.insert((track, page_idx), page);
        Ok(())
    }

    fn load_data_page(&self, page_idx: u64, offset: u64) -> Result<Box<[u8]>, Msu1ReadError> {
        let total = self.manifest.data().len;
        let start = page_idx.saturating_mul(DATA_PAGE_BYTES);
        if start >= total {
            return Err(Msu1ReadError::DataIoError { offset });
        }
        let len = (total - start).min(DATA_PAGE_BYTES);
        let len_usize = usize::try_from(len).map_err(|_| Msu1ReadError::DataIoError { offset })?;
        let Some(path) = &self.data_path else {
            return Err(Msu1ReadError::DataIoError { offset });
        };
        let mut file = File::open(path).map_err(|_| Msu1ReadError::DataIoError { offset })?;
        file.seek(SeekFrom::Start(start))
            .map_err(|_| Msu1ReadError::DataIoError { offset })?;
        let mut buf = vec![0u8; len_usize];
        file.read_exact(&mut buf)
            .map_err(|_| Msu1ReadError::DataIoError { offset })?;
        Ok(buf.into_boxed_slice())
    }

    fn load_audio_page(
        &self,
        track: u16,
        page_idx: u64,
        frame: u64,
    ) -> Result<Box<[[i16; 2]]>, Msu1ReadError> {
        let Some(desc) = self.manifest.track(track) else {
            return Err(Msu1ReadError::AudioIoError { track, frame });
        };
        let start_frame = page_idx.saturating_mul(AUDIO_PAGE_FRAMES);
        if start_frame >= desc.frame_count {
            return Err(Msu1ReadError::AudioIoError { track, frame });
        }
        let frames = (desc.frame_count - start_frame).min(AUDIO_PAGE_FRAMES);
        let frames_usize =
            usize::try_from(frames).map_err(|_| Msu1ReadError::AudioIoError { track, frame })?;
        let byte_start = MSU1_PCM_HEADER_LEN + start_frame * MSU1_BYTES_PER_FRAME;
        let Some(path) = self.track_paths.get(&track) else {
            return Err(Msu1ReadError::AudioIoError { track, frame });
        };
        let mut file =
            File::open(path).map_err(|_| Msu1ReadError::AudioIoError { track, frame })?;
        file.seek(SeekFrom::Start(byte_start))
            .map_err(|_| Msu1ReadError::AudioIoError { track, frame })?;
        let mut raw = vec![0u8; frames_usize * 4];
        file.read_exact(&mut raw)
            .map_err(|_| Msu1ReadError::AudioIoError { track, frame })?;
        let mut decoded = Vec::with_capacity(frames_usize);
        for chunk in raw.chunks_exact(4) {
            decoded.push([
                i16::from_le_bytes([chunk[0], chunk[1]]),
                i16::from_le_bytes([chunk[2], chunk[3]]),
            ]);
        }
        Ok(decoded.into_boxed_slice())
    }
}

impl Msu1Source for CachedMsu1Source {
    fn manifest(&self) -> &Msu1Manifest {
        &self.manifest
    }

    fn read_data_byte(&self, offset: u64) -> Result<u8, Msu1ReadError> {
        if offset >= self.manifest.data().len {
            return Err(Msu1ReadError::DataIoError { offset });
        }
        let page_idx = offset / DATA_PAGE_BYTES;
        let in_page = usize::try_from(offset % DATA_PAGE_BYTES)
            .map_err(|_| Msu1ReadError::DataIoError { offset })?;
        {
            let guard = self
                .cache
                .lock()
                .map_err(|_| Msu1ReadError::DataIoError { offset })?;
            if let Some(page) = guard.data_pages.get(&page_idx) {
                return page
                    .get(in_page)
                    .copied()
                    .ok_or(Msu1ReadError::DataIoError { offset });
            }
        }
        if self.non_blocking {
            return Err(Msu1ReadError::DataCacheMiss { offset });
        }
        let page = self.load_data_page(page_idx, offset)?;
        let byte = page
            .get(in_page)
            .copied()
            .ok_or(Msu1ReadError::DataIoError { offset })?;
        if let Ok(mut guard) = self.cache.lock() {
            guard.data_pages.insert(page_idx, page);
        }
        Ok(byte)
    }

    fn read_pcm_frame(&self, track: u16, frame: u64) -> Result<[i16; 2], Msu1ReadError> {
        let Some(desc) = self.manifest.track(track) else {
            return Err(Msu1ReadError::AudioIoError { track, frame });
        };
        if frame >= desc.frame_count {
            return Err(Msu1ReadError::AudioIoError { track, frame });
        }
        let page_idx = frame / AUDIO_PAGE_FRAMES;
        let in_page = usize::try_from(frame % AUDIO_PAGE_FRAMES)
            .map_err(|_| Msu1ReadError::AudioIoError { track, frame })?;
        {
            let guard = self
                .cache
                .lock()
                .map_err(|_| Msu1ReadError::AudioIoError { track, frame })?;
            if let Some(page) = guard.audio_pages.get(&(track, page_idx)) {
                return page
                    .get(in_page)
                    .copied()
                    .ok_or(Msu1ReadError::AudioIoError { track, frame });
            }
        }
        if self.non_blocking {
            return Err(Msu1ReadError::AudioCacheMiss { track, frame });
        }
        let page = self.load_audio_page(track, page_idx, frame)?;
        let sample = page
            .get(in_page)
            .copied()
            .ok_or(Msu1ReadError::AudioIoError { track, frame })?;
        if let Ok(mut guard) = self.cache.lock() {
            guard.audio_pages.insert((track, page_idx), page);
        }
        Ok(sample)
    }
}

fn io_err(path: &Path, err: &io::Error) -> Msu1ContentError {
    Msu1ContentError::Io {
        path: path.to_path_buf(),
        detail: err.to_string(),
    }
}

fn probe_regular_file(path: &Path) -> Result<Option<fs::Metadata>, Msu1ContentError> {
    match fs::metadata(path) {
        Ok(meta) => Ok(meta.is_file().then_some(meta)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(io_err(path, &err)),
    }
}

fn same_file(a: &Path, a_meta: &fs::Metadata, b: &Path, b_meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let _ = (a, b);
        a_meta.dev() == b_meta.dev() && a_meta.ino() == b_meta.ino()
    }
    #[cfg(not(unix))]
    {
        let _ = (a_meta, b_meta);
        match (fs::canonicalize(a), fs::canonicalize(b)) {
            (Ok(ca), Ok(cb)) => ca == cb,
            _ => false,
        }
    }
}

fn scan_companion_tracks(
    dir: &Path,
    stem: &str,
) -> Result<BTreeMap<u16, PathBuf>, Msu1ContentError> {
    let entries = fs::read_dir(dir).map_err(|err| io_err(dir, &err))?;
    let mut found: BTreeMap<u16, PathBuf> = BTreeMap::new();
    for entry_res in entries {
        let entry = entry_res.map_err(|err| io_err(dir, &err))?;
        let path = entry.path();
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let Some((track_num, _)) = parse_msu1_track_filename(stem, name) else {
            continue;
        };
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        if let Some(prev) = found.get(&track_num) {
            return Err(Msu1ContentError::ConflictingCandidates {
                role: "audio track (.pcm)",
                first: prev.clone(),
                second: path,
            });
        }
        found.insert(track_num, path);
    }
    Ok(found)
}

fn inspect_data_file(path: &Path) -> Result<Msu1DataDescriptor, Msu1ContentError> {
    let meta = fs::metadata(path).map_err(|err| io_err(path, &err))?;
    if !meta.is_file() {
        return Err(Msu1ContentError::Io {
            path: path.to_path_buf(),
            detail: "expected a regular file".into(),
        });
    }
    let len = meta.len();
    if len > MSU1_MAX_DATA_LEN {
        return Err(Msu1ContentError::Manifest(
            Msu1ManifestError::DataTooLarge { len },
        ));
    }
    if len == 0 {
        return Ok(Msu1DataDescriptor::EMPTY);
    }
    let (sha256, read_len) = hash_file_streaming(path)?;
    if read_len != len {
        return Err(Msu1ContentError::ContentChanged {
            path: path.to_path_buf(),
        });
    }
    Ok(Msu1DataDescriptor { sha256, len })
}

fn inspect_pcm_file(
    track: u16,
    path: &Path,
) -> Result<Result<Msu1TrackDescriptor, Msu1PcmError>, Msu1ContentError> {
    let meta = fs::metadata(path).map_err(|err| io_err(path, &err))?;
    if !meta.is_file() {
        return Err(Msu1ContentError::Io {
            path: path.to_path_buf(),
            detail: "expected a regular file".into(),
        });
    }
    let total_len = meta.len();
    let mut file = File::open(path).map_err(|err| io_err(path, &err))?;
    let mut header_buf = [0u8; 8];
    let mut header_read = 0usize;
    while header_read < header_buf.len() {
        let n = file
            .read(&mut header_buf[header_read..])
            .map_err(|err| io_err(path, &err))?;
        if n == 0 {
            break;
        }
        header_read += n;
    }
    let parsed = match parse_msu1_pcm_header(&header_buf[..header_read], total_len) {
        Ok(header) => header,
        Err(err) => return Ok(Err(err)),
    };
    let mut hasher = Sha256::new();
    hasher.update(&header_buf[..header_read]);
    let mut total_read = u64::try_from(header_read).unwrap_or(0);
    let mut chunk = [0u8; HASH_CHUNK_BYTES];
    loop {
        let n = file.read(&mut chunk).map_err(|err| io_err(path, &err))?;
        if n == 0 {
            break;
        }
        hasher.update(&chunk[..n]);
        total_read = total_read.saturating_add(u64::try_from(n).unwrap_or(0));
    }
    if total_read != total_len {
        return Err(Msu1ContentError::ContentChanged {
            path: path.to_path_buf(),
        });
    }
    Ok(Ok(Msu1TrackDescriptor {
        track,
        sha256: hasher.finalize().into(),
        frame_count: parsed.frame_count,
        loop_frame: parsed.loop_frame,
    }))
}

fn hash_file_streaming(path: &Path) -> Result<([u8; 32], u64), Msu1ContentError> {
    let mut file = File::open(path).map_err(|err| io_err(path, &err))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; HASH_CHUNK_BYTES];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf).map_err(|err| io_err(path, &err))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total = total.saturating_add(u64::try_from(n).unwrap_or(0));
    }
    Ok((hasher.finalize().into(), total))
}

fn sha256_slice(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_pcm(loop_frame: u32, frames: &[[i16; 2]]) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + frames.len() * 4);
        out.extend_from_slice(b"MSU1");
        out.extend_from_slice(&loop_frame.to_le_bytes());
        for &[l, r] in frames {
            out.extend_from_slice(&l.to_le_bytes());
            out.extend_from_slice(&r.to_le_bytes());
        }
        out
    }

    #[test]
    fn track_filename_parser_requires_exact_stem_and_unpadded_u16() {
        assert_eq!(
            parse_msu1_track_filename("game", "game-0.pcm"),
            Some((0, true))
        );
        assert_eq!(
            parse_msu1_track_filename("game", "game-65535.pcm"),
            Some((65535, true))
        );
        assert_eq!(
            parse_msu1_track_filename("game", "game-7.PCM"),
            Some((7, false))
        );
        assert_eq!(parse_msu1_track_filename("game", "game-00.pcm"), None);
        assert_eq!(parse_msu1_track_filename("game", "game-01.pcm"), None);
        assert_eq!(parse_msu1_track_filename("game", "game-65536.pcm"), None);
        assert_eq!(parse_msu1_track_filename("game", "track-0.pcm"), None);
        assert_eq!(parse_msu1_track_filename("game", "game-1.wav"), None);
    }

    #[test]
    fn companion_discovery_follows_mdplus_rule_and_ignores_bare_pcm_or_generic_names() {
        let dir = tempfile::tempdir().unwrap();
        let rom = dir.path().join("mygame.sfc");
        fs::write(&rom, [0u8; 16]).unwrap();
        // Generic Mesen2 names and bare .pcm files MUST NOT activate MSU-1.
        fs::write(dir.path().join("msu1.rom"), [1u8; 8]).unwrap();
        fs::write(dir.path().join("other.msu"), [2u8; 8]).unwrap();
        fs::write(
            dir.path().join("mygame-0.pcm"),
            make_pcm(0, &[[100, -100], [200, -200]]),
        )
        .unwrap();
        assert_eq!(discover_msu1_companion(&rom).unwrap(), None);
        assert_eq!(load_msu1_companion_pack(&rom).unwrap(), None);

        // Zero-byte <stem>.msu marker activates audio-only companion pack.
        fs::write(dir.path().join("mygame.msu"), []).unwrap();
        fs::write(
            dir.path().join("mygame-01.pcm"),
            make_pcm(0, &[[999, 999]]), // padded: ignored!
        )
        .unwrap();
        fs::write(
            dir.path().join("mygame-2.pcm"),
            make_pcm(1, &[[10, 20], [30, 40], [50, 60]]),
        )
        .unwrap();
        fs::write(
            dir.path().join("mygame-3.pcm"),
            b"NOPE\x00\x00\x00\x00\x01\x02\x03\x04",
        )
        .unwrap();

        let pack = load_msu1_companion_pack(&rom).unwrap().unwrap();
        assert_eq!(pack.manifest().data(), Msu1DataDescriptor::EMPTY);
        assert_eq!(pack.manifest().tracks().len(), 2);
        assert!(pack.manifest().has_track(0));
        assert!(!pack.manifest().has_track(1));
        assert!(pack.manifest().has_track(2));
        assert!(!pack.manifest().has_track(3));
        assert_eq!(pack.diagnostics().len(), 1);
        assert_eq!(pack.diagnostics()[0].track, 3);
        assert_eq!(
            pack.diagnostics()[0].error,
            Msu1PcmError::BadMagic(*b"NOPE")
        );

        let resident = pack.load_resident().unwrap();
        assert_eq!(resident.read_pcm_frame(2, 1).unwrap(), [30, 40]);

        // Non-blocking cached provider pauses on cold cache and returns exact frames once warmed.
        let cached = pack.open_cached(true);
        assert_eq!(
            cached.read_pcm_frame(2, 1),
            Err(Msu1ReadError::AudioCacheMiss { track: 2, frame: 1 })
        );
        cached.warm_audio_at(2, 1).unwrap();
        assert_eq!(cached.read_pcm_frame(2, 1).unwrap(), [30, 40]);
    }

    #[test]
    fn explicit_pack_validates_headers_loop_points_and_path_independent_identity() {
        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();

        let pcm_ok = make_pcm(1, &[[1, -1], [2, -2], [3, -3]]);
        let p_a = dir_a.path().join("alpha.pcm");
        let p_b = dir_b.path().join("beta_renamed.pcm");
        fs::write(&p_a, &pcm_ok).unwrap();
        fs::write(&p_b, &pcm_ok).unwrap();

        // Explicit audio-only pack without any .msu file.
        let pack_a = load_msu1_explicit_pack(&Msu1PackSelection {
            data_path: None,
            tracks: vec![(5, p_a)],
        })
        .unwrap();
        let pack_b = load_msu1_explicit_pack(&Msu1PackSelection {
            data_path: None,
            tracks: vec![(5, p_b)],
        })
        .unwrap();
        assert_eq!(pack_a.manifest().digest(), pack_b.manifest().digest());

        // Loop point at or beyond frame_count is rejected at manifest validation (U-1582).
        let bad_loop = dir_a.path().join("bad_loop.pcm");
        fs::write(&bad_loop, make_pcm(3, &[[1, 1], [2, 2], [3, 3]])).unwrap();
        let err = load_msu1_explicit_pack(&Msu1PackSelection {
            data_path: None,
            tracks: vec![(0, bad_loop)],
        })
        .unwrap_err();
        assert!(matches!(
            err,
            Msu1ContentError::InvalidPcmTrack {
                track: 0,
                error: Msu1PcmError::LoopOutOfRange {
                    loop_frame: 3,
                    frame_count: 3
                },
                ..
            }
        ));

        // Unaligned payload and empty audio rejected.
        let unaligned = dir_a.path().join("unaligned.pcm");
        fs::write(&unaligned, b"MSU1\x00\x00\x00\x00\x01\x02").unwrap();
        assert!(matches!(
            load_msu1_explicit_pack(&Msu1PackSelection {
                data_path: None,
                tracks: vec![(1, unaligned)],
            }),
            Err(Msu1ContentError::InvalidPcmTrack {
                track: 1,
                error: Msu1PcmError::UnalignedPayload { payload_bytes: 2 },
                ..
            })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn conflicting_case_candidates_require_explicit_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let rom = dir.path().join("conflict.sfc");
        fs::write(&rom, [0u8; 8]).unwrap();
        let lower = dir.path().join("conflict.msu");
        let upper = dir.path().join("conflict.MSU");
        fs::write(&lower, b"a").unwrap();
        fs::write(&upper, b"b").unwrap();
        // On case-sensitive filesystems both files are distinct and must fail closed.
        let lm = fs::metadata(&lower).unwrap();
        let um = fs::metadata(&upper).unwrap();
        if !same_file(&lower, &lm, &upper, &um) {
            assert!(matches!(
                discover_msu1_companion(&rom),
                Err(Msu1ContentError::ConflictingCandidates { .. })
            ));
        }
    }
}
