// SPDX-License-Identifier: MPL-2.0
//! SNES / Super Famicom D8 content resolution, copier-header and interleave
//! normalization, explicit-representation patching (IPS/BPS/UPS with zero
//! automatic ±512 adjustment), and shared desktop/headless loader entry points.
//!
//! # Overview
//!
//! Every frontend (desktop library/launch and headless CLI/harness) resolves
//! SNES cartridges through this single pipeline:
//!
//! 1. Hash the raw import bytes (`source_sha256`, `source_len`) and check for
//!    slot media (`.bs` / `.st`) before any normalization.
//! 2. Verify copier headers (FFE/SWC, FIG, Game Doctor SF 3, Super UFO, or
//!    all-zero 512-byte prefix with valid board) and interleave declarations
//!    BEFORE canonicalizing. Unrecognized 512-byte size residue is refused
//!    with `AmbiguousLayout`.
//! 3. Apply any ordered IPS/BPS/UPS patch chain against each step's explicitly
//!    declared input representation (`Canonical`, `CopierPrefixed`, or
//!    `Interleaved`), with zero automatic ±512 offset shifts and zero fallback
//!    retries. UPS verifies the explicitly declared direction (`Forward` or
//!    `Reverse`) in addition to endpoint and patch CRCs.
//! 4. Record all four SHA-256 digests (source import, normalized unpatched
//!    base, versioned patch chain, and normalized final PRG) and resolve board
//!    wiring in four-tier precedence (explicit -> verified manifest ->
//!    verified canonical hash catalogue -> internal header fallback).
//! 5. Derive the battery-save key (`SnesSaveKey`) in a separate namespace
//!    qualified by normalized PRG and durable SRAM geometry, independent of
//!    console board row, clock profile, or IPL firmware identity.

use std::{
    collections::{HashMap, HashSet},
    fmt, fs, io,
    path::Path,
};

use sha2::{Digest, Sha256};
pub use top_cart::snes::{
    BANK_64K, BLOCK_32K, BoardProfile, BoardTier, COPIER_HEADER_LEN, CopierHeaderKind,
    ExplicitLayout, GsuRevision, HashBoardEntry, HeaderLocation, Interleave, InternalHeader,
    LayoutCandidateDiagnostic, MAX_EXHIROM, MAX_PLAIN_ROM, ManifestBoard, Mapper, NecBusMap,
    NecChip, NormalizedLayout, SlotMediaRole, SnesResolveError, SramKind, XBAND_JP, XBAND_JP_BYTES,
    XBAND_JP_ROLE_ID, XBAND_SRAM_BYTES, XBAND_US_V101, XBAND_US_V101_BYTES, XBAND_US_V101_ROLE_ID,
    XbandFirmwareProfile, XbandFirmwareSpec, deinterleave, identify_snes_xband_sha256,
    inspect_copier_prefix, normalize_layout, resolve_board, resolve_header_fallback, score_headers,
    slot_media_role, snes_xband_header_fingerprint, xband_compatible_game_mapper,
    xband_compatible_nec,
};

use crate::patch::{self, PatchError, PatchFormat};
pub use crate::snes_msu1::{
    CachedMsu1Source, MSU1_BYTES_PER_FRAME, MSU1_EMPTY_SHA256, MSU1_MAX_DATA_LEN,
    MSU1_PCM_HEADER_LEN, MSU1_PCM_MAGIC, MSU1_REVISION, MSU1_SAMPLE_RATE, MSU1_SIGNATURE,
    Msu1ContentError, Msu1DataDescriptor, Msu1LoadedPack, Msu1Manifest, Msu1ManifestError,
    Msu1PackSelection, Msu1PcmError, Msu1PcmHeader, Msu1ReadError, Msu1Source, Msu1TrackDescriptor,
    Msu1TrackDiagnostic, ResidentMsu1Source, discover_msu1_companion, load_msu1_companion_pack,
    load_msu1_explicit_pack, parse_msu1_pcm_header, parse_msu1_track_filename,
};

/// Explicit byte representation expected or produced by a patch step (D8 §6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PatchRepresentation {
    /// Headerless, linear canonical PRG bytes.
    Canonical,
    /// Linear ROM with its original 512-byte copier prefix retained.
    CopierPrefixed,
    /// Interleaved payload with or without a 512-byte copier prefix.
    Interleaved(ExplicitLayout),
}

impl PatchRepresentation {
    fn encode_tag(self, out: &mut Vec<u8>) {
        match self {
            Self::Canonical => out.push(0),
            Self::CopierPrefixed => out.push(1),
            Self::Interleaved(layout) => {
                out.push(2);
                out.push(u8::from(layout.copier_512));
                out.push(interleave_tag(layout.interleave));
            }
        }
    }
}

const fn interleave_tag(interleave: Interleave) -> u8 {
    match interleave {
        Interleave::Linear => 0,
        Interleave::SplitHalves => 1,
        Interleave::GameDoctor24Mbit => 2,
        Interleave::GameDoctorExtended => 3,
        Interleave::SuperFxType2 => 4,
    }
}

/// Explicitly declared direction for a bidirectional UPS patch (D8 §6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpsDirection {
    Forward,
    Reverse,
}

/// One ordered patch step with explicit input and output representations.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnesPatchStep {
    pub format: PatchFormat,
    pub bytes: Vec<u8>,
    pub input_repr: PatchRepresentation,
    pub output_repr: PatchRepresentation,
    /// Required for `PatchFormat::Ups`; ignored for IPS/BPS.
    pub ups_direction: Option<UpsDirection>,
    /// Optional SHA-256 binding the authorized input bytes before applying
    /// (recommended for IPS, which carries no embedded source hash).
    pub expected_input_sha256: Option<[u8; 32]>,
    /// Optional SHA-256 verifying the exact output bytes after applying.
    pub expected_output_sha256: Option<[u8; 32]>,
    /// When `true` and `output_repr` is non-canonical, normalize to `Canonical`
    /// at this explicit boundary before the next step (or final output).
    pub normalize_after: bool,
}

/// Source-hash-bound layout declaration admitting nonstandard lengths,
/// headerless interleave, or Super FX type 2 permutation (§1, §3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceHashLayout {
    pub source_sha256: [u8; 32],
    pub source_len: usize,
    pub layout: ExplicitLayout,
}

/// Four-digest media identity retained by D8 resolution (§6, ADR-0028 §8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesDigests {
    /// SHA-256 of the raw imported file bytes (including any copier header).
    pub source_sha256: [u8; 32],
    pub source_len: u64,
    /// SHA-256 of the normalized, unpatched canonical PRG.
    pub base_canonical_sha256: [u8; 32],
    pub base_canonical_len: u64,
    /// SHA-256 over the versioned encoding of the ordered patch chain.
    pub patch_chain_sha256: [u8; 32],
    /// SHA-256 of the final normalized canonical PRG mounted on the console.
    pub final_canonical_sha256: [u8; 32],
    pub final_canonical_len: u64,
}

/// Durable-storage-qualified save key, separate from machine identity (§6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesSaveKey {
    pub normalized_prg_sha256: [u8; 32],
    pub sram_bytes: usize,
    pub mapper_family: u8,
}

impl SnesSaveKey {
    /// Stable battery-save filename derived from normalized PRG and SRAM geometry.
    #[must_use]
    pub fn filename(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::from("snes-");
        for byte in self.normalized_prg_sha256 {
            let _ = write!(out, "{byte:02x}");
        }
        let _ = write!(out, "-m{}-{}b.srm", self.mapper_family, self.sram_bytes);
        out
    }
}

/// Caller context tag used only to verify desktop/headless loader parity.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SnesLoaderKind {
    #[default]
    Desktop,
    Headless,
}

/// Inputs to the shared SNES D8 content resolver.
#[derive(Clone, Debug, Default)]
pub struct SnesLoadOptions {
    /// Optional filename (used only for `.bs`/`.st` slot detection and `.fig`
    /// length diagnostic context; never overrides verified content).
    pub file_name: Option<String>,
    /// Explicit layout choice overriding automatic copier/interleave detection.
    pub explicit_layout: Option<ExplicitLayout>,
    /// Verified source-hash-bound layout declarations.
    pub source_hash_layouts: Vec<SourceHashLayout>,
    /// Tier-1 explicit board override.
    pub explicit_board: Option<BoardProfile>,
    /// Tier-2 verified manifest board binding.
    pub manifest: Option<ManifestBoard>,
    /// Tier-3 verified canonical hash catalogue rows.
    pub hash_catalogue: Vec<HashBoardEntry>,
    /// Ordered patch chain applied with explicit representations.
    pub patches: Vec<SnesPatchStep>,
    /// When `true`, reject a `Canonical` patch applied directly to a raw
    /// copier-prefixed or interleaved source instead of inserting an explicit
    /// canonicalization boundary before step 0.
    pub require_exact_source_repr_for_first_patch: bool,
}

/// Immutable resolved SNES cartridge ready for `System<Snes>` / `SnesSession`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnesResolvedContent {
    pub rom: Box<[u8]>,
    pub board: BoardProfile,
    pub copier_header: CopierHeaderKind,
    pub interleave: Interleave,
    pub digests: SnesDigests,
    pub save_key: Option<SnesSaveKey>,
}

/// Typed diagnostics produced by SNES D8 content resolution and patching.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SnesContentError {
    Io(String),
    Resolve(SnesResolveError),
    PatchRepresentationMismatch {
        step: usize,
        expected: PatchRepresentation,
        actual: PatchRepresentation,
    },
    PatchDirectionRequired {
        step: usize,
    },
    PatchDirectionMismatch {
        step: usize,
        declared: UpsDirection,
    },
    PatchDigestMismatch {
        step: usize,
        stage: &'static str,
    },
    PatchFailed {
        step: usize,
        error: PatchError,
    },
}

impl fmt::Display for SnesContentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "Could not read SNES media: {msg}"),
            Self::Resolve(err) => err.fmt(f),
            Self::PatchRepresentationMismatch {
                step,
                expected,
                actual,
            } => write!(
                f,
                "Patch step {step} expects representation {expected:?}, but current media is {actual:?} (automatic ±512 adjustment is forbidden)."
            ),
            Self::PatchDirectionRequired { step } => {
                write!(f, "UPS patch step {step} requires an explicit direction.")
            }
            Self::PatchDirectionMismatch { step, declared } => {
                write!(
                    f,
                    "UPS patch step {step} did not match declared direction {declared:?}."
                )
            }
            Self::PatchDigestMismatch { step, stage } => {
                write!(f, "Patch step {step} failed {stage} SHA-256 verification.")
            }
            Self::PatchFailed { step, error } => {
                write!(f, "Patch step {step} failed: {error}")
            }
        }
    }
}

impl std::error::Error for SnesContentError {}

impl From<SnesResolveError> for SnesContentError {
    fn from(value: SnesResolveError) -> Self {
        Self::Resolve(value)
    }
}

/// Desktop frontend entry point for D8 SNES resolution from raw bytes.
///
/// # Errors
/// Returns typed D8 layout, patch, or board diagnostics without side effects.
pub fn resolve_snes_desktop(
    bytes: &[u8],
    options: &SnesLoadOptions,
) -> Result<SnesResolvedContent, SnesContentError> {
    resolve_snes_inner(bytes, options, SnesLoaderKind::Desktop)
}

/// Headless frontend entry point for D8 SNES resolution from raw bytes.
/// Reaches the exact same result as [`resolve_snes_desktop`].
///
/// # Errors
/// Returns typed D8 layout, patch, or board diagnostics without side effects.
pub fn resolve_snes_headless(
    bytes: &[u8],
    options: &SnesLoadOptions,
) -> Result<SnesResolvedContent, SnesContentError> {
    resolve_snes_inner(bytes, options, SnesLoaderKind::Headless)
}

/// Resolve SNES cartridge bytes through the shared D8 pipeline.
///
/// # Errors
/// Returns typed D8 layout, patch, or board diagnostics.
pub fn resolve_snes_bytes(
    bytes: &[u8],
    options: &SnesLoadOptions,
) -> Result<SnesResolvedContent, SnesContentError> {
    resolve_snes_inner(bytes, options, SnesLoaderKind::Desktop)
}

/// Read a file from disk and resolve it through the shared D8 SNES pipeline.
///
/// # Errors
/// Reports I/O failures or D8 layout, patch, and board diagnostics.
pub fn resolve_snes_file(
    path: &Path,
    options: &SnesLoadOptions,
    loader: SnesLoaderKind,
) -> Result<SnesResolvedContent, SnesContentError> {
    let bytes = fs::read(path).map_err(|err| SnesContentError::Io(err.to_string()))?;
    let mut effective = options.clone();
    if effective.file_name.is_none() {
        effective.file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .map(ToOwned::to_owned);
    }
    resolve_snes_inner(&bytes, &effective, loader)
}

fn extension_of(file_name: Option<&str>) -> Option<&str> {
    Path::new(file_name?)
        .extension()
        .and_then(|ext| ext.to_str())
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn patch_chain_digest(patches: &[SnesPatchStep]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"TopEmu SNES patch chain v1");
    let count = u32::try_from(patches.len()).unwrap_or(u32::MAX);
    hasher.update(count.to_be_bytes());
    let mut repr_buf = Vec::with_capacity(8);
    for step in patches {
        let format_tag: u8 = match step.format {
            PatchFormat::Ips => 0,
            PatchFormat::Bps => 1,
            PatchFormat::Ups => 2,
            PatchFormat::Vcdiff => 3,
        };
        let dir_tag: u8 = match step.ups_direction {
            None => 0,
            Some(UpsDirection::Forward) => 1,
            Some(UpsDirection::Reverse) => 2,
        };
        hasher.update([format_tag, dir_tag, u8::from(step.normalize_after)]);
        repr_buf.clear();
        step.input_repr.encode_tag(&mut repr_buf);
        hasher.update(&repr_buf);
        repr_buf.clear();
        step.output_repr.encode_tag(&mut repr_buf);
        hasher.update(&repr_buf);
        hasher.update(sha256(&step.bytes));
    }
    hasher.finalize().into()
}

fn source_representation(copier: CopierHeaderKind, interleave: Interleave) -> PatchRepresentation {
    if interleave != Interleave::Linear {
        PatchRepresentation::Interleaved(ExplicitLayout {
            copier_512: copier.has_prefix(),
            interleave,
        })
    } else if copier.has_prefix() {
        PatchRepresentation::CopierPrefixed
    } else {
        PatchRepresentation::Canonical
    }
}

fn normalize_repr(bytes: &[u8], repr: PatchRepresentation) -> Result<Vec<u8>, SnesResolveError> {
    match repr {
        PatchRepresentation::Canonical => Ok(bytes.to_vec()),
        PatchRepresentation::CopierPrefixed => {
            let payload = bytes
                .get(COPIER_HEADER_LEN..)
                .filter(|p| !p.is_empty())
                .ok_or(SnesResolveError::InvalidCopierHeader(
                    "Patched copier-prefixed image is shorter than 512 bytes",
                ))?;
            Ok(payload.to_vec())
        }
        PatchRepresentation::Interleaved(layout) => {
            let payload = if layout.copier_512 {
                bytes
                    .get(COPIER_HEADER_LEN..)
                    .filter(|p| !p.is_empty())
                    .ok_or(SnesResolveError::InvalidCopierHeader(
                        "Patched interleaved image is shorter than 512 bytes",
                    ))?
            } else {
                bytes
            };
            deinterleave(payload, layout.interleave)
        }
    }
}

fn check_ups_direction(
    step: usize,
    base: &[u8],
    patch_bytes: &[u8],
    direction: UpsDirection,
) -> Result<(), SnesContentError> {
    if !patch_bytes.starts_with(b"UPS1") {
        return Err(SnesContentError::PatchFailed {
            step,
            error: PatchError::WrongMagic,
        });
    }
    let end = patch_bytes
        .len()
        .checked_sub(12)
        .filter(|&n| n >= 4)
        .ok_or(SnesContentError::PatchFailed {
            step,
            error: PatchError::Truncated,
        })?;
    let mut pos = 4usize;
    let source_size = read_varint(&patch_bytes[..end], &mut pos)
        .map_err(|error| SnesContentError::PatchFailed { step, error })?;
    let target_size = read_varint(&patch_bytes[..end], &mut pos)
        .map_err(|error| SnesContentError::PatchFailed { step, error })?;
    let source_crc = u32::from_le_bytes([
        patch_bytes[end],
        patch_bytes[end + 1],
        patch_bytes[end + 2],
        patch_bytes[end + 3],
    ]);
    let target_crc = u32::from_le_bytes([
        patch_bytes[end + 4],
        patch_bytes[end + 5],
        patch_bytes[end + 6],
        patch_bytes[end + 7],
    ]);
    let base_len = u64::try_from(base.len()).map_err(|_| SnesContentError::PatchFailed {
        step,
        error: PatchError::OutputTooLarge,
    })?;
    let base_crc = crc32fast::hash(base);
    let matches = match direction {
        UpsDirection::Forward => base_len == source_size && base_crc == source_crc,
        UpsDirection::Reverse => base_len == target_size && base_crc == target_crc,
    };
    if !matches {
        return Err(SnesContentError::PatchDirectionMismatch {
            step,
            declared: direction,
        });
    }
    Ok(())
}

fn read_varint(bytes: &[u8], pos: &mut usize) -> Result<u64, PatchError> {
    let mut value = 0u64;
    let mut place = 1u64;
    loop {
        let byte = *bytes.get(*pos).ok_or(PatchError::Truncated)?;
        *pos += 1;
        value = value
            .checked_add(
                u64::from(byte & 0x7f)
                    .checked_mul(place)
                    .ok_or(PatchError::OffsetOverflow)?,
            )
            .ok_or(PatchError::OffsetOverflow)?;
        if byte & 0x80 != 0 {
            return Ok(value);
        }
        place = place.checked_mul(128).ok_or(PatchError::OffsetOverflow)?;
        value = value.checked_add(place).ok_or(PatchError::OffsetOverflow)?;
    }
}

fn resolve_snes_inner(
    bytes: &[u8],
    options: &SnesLoadOptions,
    _loader: SnesLoaderKind,
) -> Result<SnesResolvedContent, SnesContentError> {
    // 1. Raw source digest before any normalization.
    let source_sha256 = sha256(bytes);
    let source_len = u64::try_from(bytes.len()).map_err(|_| SnesResolveError::InvalidExtent)?;
    let ext = extension_of(options.file_name.as_deref());

    // 2. Determine explicit or source-hash-bound layout before canonicalizing.
    let declared_layout = options.explicit_layout.or_else(|| {
        options
            .source_hash_layouts
            .iter()
            .find(|entry| entry.source_sha256 == source_sha256 && entry.source_len == bytes.len())
            .map(|entry| entry.layout)
    });

    // Helper letting layout inference consult verified manifest/catalogue rows.
    let known_board = |candidate: &[u8]| -> Option<Mapper> {
        let digest = sha256(candidate);
        if let Some(manifest) = &options.manifest
            && manifest.expected_sha256 == digest
            && manifest.expected_len == candidate.len()
        {
            return Some(manifest.profile.mapper);
        }
        options
            .hash_catalogue
            .iter()
            .find(|row| row.canonical_sha256 == digest && row.canonical_len == candidate.len())
            .map(|row| row.profile.mapper)
    };

    // 3. Verify and normalize base image (copier header & interleave).
    let base_layout = normalize_layout(bytes, ext, declared_layout, known_board)?;
    let base_prg_len = base_layout.prg.len();
    let base_canonical_sha256 = sha256(&base_layout.prg);
    let base_canonical_len =
        u64::try_from(base_prg_len).map_err(|_| SnesResolveError::InvalidExtent)?;
    let patch_chain_sha256 = patch_chain_digest(&options.patches);

    // 4. Apply explicit-representation patch chain (NO automatic ±512 shifts!).
    let final_prg = if options.patches.is_empty() {
        base_layout.prg
    } else {
        apply_patch_chain(
            bytes,
            &base_layout,
            &options.patches,
            options.require_exact_source_repr_for_first_patch,
        )?
    };

    let final_canonical_sha256 = sha256(&final_prg);
    let final_canonical_len =
        u64::try_from(final_prg.len()).map_err(|_| SnesResolveError::InvalidExtent)?;

    // 5. Resolve board wiring (4-tier precedence).
    let board = resolve_board(
        &final_prg,
        final_canonical_sha256,
        Some((base_canonical_sha256, base_prg_len)),
        options.explicit_board,
        options.manifest.as_ref(),
        &options.hash_catalogue,
    )?;

    // 6. Derive durable-storage-qualified save key (separate from machine identity).
    let save_key = (board.battery_bytes() != 0).then_some(SnesSaveKey {
        normalized_prg_sha256: final_canonical_sha256,
        sram_bytes: board.battery_bytes(),
        mapper_family: board.mapper.identity(),
    });

    Ok(SnesResolvedContent {
        rom: final_prg.into_boxed_slice(),
        board,
        copier_header: base_layout.copier,
        interleave: base_layout.interleave,
        digests: SnesDigests {
            source_sha256,
            source_len,
            base_canonical_sha256,
            base_canonical_len,
            patch_chain_sha256,
            final_canonical_sha256,
            final_canonical_len,
        },
        save_key,
    })
}

fn apply_patch_chain(
    raw_source: &[u8],
    base_layout: &NormalizedLayout,
    patches: &[SnesPatchStep],
    require_exact_source_repr: bool,
) -> Result<Vec<u8>, SnesContentError> {
    let source_repr = source_representation(base_layout.copier, base_layout.interleave);
    let first_input = patches[0].input_repr;
    let (mut current_bytes, mut current_repr) = if first_input == source_repr {
        (raw_source.to_vec(), source_repr)
    } else if first_input == PatchRepresentation::Canonical && !require_exact_source_repr {
        // Explicit canonicalization boundary before a canonical-input patch.
        (base_layout.prg.clone(), PatchRepresentation::Canonical)
    } else {
        return Err(SnesContentError::PatchRepresentationMismatch {
            step: 0,
            expected: first_input,
            actual: source_repr,
        });
    };

    for (step_idx, step) in patches.iter().enumerate() {
        if step.input_repr != current_repr {
            return Err(SnesContentError::PatchRepresentationMismatch {
                step: step_idx,
                expected: step.input_repr,
                actual: current_repr,
            });
        }
        if let Some(expected_in) = step.expected_input_sha256
            && sha256(&current_bytes) != expected_in
        {
            return Err(SnesContentError::PatchDigestMismatch {
                step: step_idx,
                stage: "input",
            });
        }
        if step.format == PatchFormat::Ups {
            let direction = step
                .ups_direction
                .ok_or(SnesContentError::PatchDirectionRequired { step: step_idx })?;
            check_ups_direction(step_idx, &current_bytes, &step.bytes, direction)?;
        }
        let next_bytes =
            patch::apply(step.format, &current_bytes, &step.bytes).map_err(|error| {
                SnesContentError::PatchFailed {
                    step: step_idx,
                    error,
                }
            })?;
        if let Some(expected_out) = step.expected_output_sha256
            && sha256(&next_bytes) != expected_out
        {
            return Err(SnesContentError::PatchDigestMismatch {
                step: step_idx,
                stage: "output",
            });
        }
        if step.normalize_after && step.output_repr != PatchRepresentation::Canonical {
            current_bytes = normalize_repr(&next_bytes, step.output_repr)?;
            current_repr = PatchRepresentation::Canonical;
        } else {
            current_bytes = next_bytes;
            current_repr = step.output_repr;
        }
    }

    if current_repr == PatchRepresentation::Canonical {
        Ok(current_bytes)
    } else {
        Ok(normalize_repr(&current_bytes, current_repr)?)
    }
}

/// Pass-through board compatibility of an SNES cartridge beneath XBAND.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesXbandBoardStatus {
    /// Supported plain `LoROM` / `HiROM` / `ExHiROM` board (`xband_compatible_game_mapper`).
    Supported,
    /// Supported NEC `uPD7725` DSP-1/2/3/4 pass-through board (`xband_compatible_nec`).
    SupportedNecDsp,
    /// Unsupported coprocessor or slot board with its short display label.
    IncompatibleBoard(&'static str),
}

/// Classification of an SNES cartridge as an XBAND pass-through candidate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesXbandGameInfo {
    pub board: SnesXbandBoardStatus,
    pub fingerprint: Option<(u16, u16)>,
}

/// Identify a stock SNES XBAND modem image (USA v1.0.1 1 MiB or Japan 2 MiB,
/// raw or with a verified copier prefix) through D8 layout normalization and
/// [`identify_snes_xband_sha256`].
#[must_use]
pub fn identify_snes_xband(
    bytes: &[u8],
    extension: Option<&str>,
) -> Option<(NormalizedLayout, &'static XbandFirmwareSpec)> {
    let len = bytes.len();
    let plausible_size = matches!(len, XBAND_US_V101_BYTES | XBAND_JP_BYTES)
        || matches!(
            len.checked_sub(COPIER_HEADER_LEN),
            Some(XBAND_US_V101_BYTES | XBAND_JP_BYTES)
        );
    if !plausible_size {
        return None;
    }
    let normalized = normalize_layout(bytes, extension, None, |candidate| {
        identify_snes_xband_sha256(candidate.len(), sha256(candidate)).map(|_| Mapper::HiRom)
    })
    .ok()?;
    let spec = identify_snes_xband_sha256(normalized.prg.len(), sha256(&normalized.prg))?;
    Some((normalized, spec))
}

/// Compute the SNES XBAND two-field header fingerprint `(stored_checksum, crc16_ccitt)`
/// for a normalized SNES ROM with the given resolved `mapper` (`xband.rs` note 8).
#[must_use]
pub fn snes_xband_fingerprint_for_mapper(rom: &[u8], mapper: Mapper) -> Option<(u16, u16)> {
    match mapper {
        Mapper::LoRom { .. } => snes_xband_header_fingerprint(rom, false),
        Mapper::HiRom => snes_xband_header_fingerprint(rom, true),
        Mapper::ExHiRom => rom
            .get(0x40_0000..)
            .and_then(|upper| snes_xband_header_fingerprint(upper, true))
            .or_else(|| snes_xband_header_fingerprint(rom, true)),
        _ => None,
    }
}

/// Classify a resolved SNES [`Mapper`] for XBAND pass-through compatibility
/// using [`xband_compatible_game_mapper`].
#[must_use]
pub const fn snes_xband_mapper_board_status(mapper: Mapper) -> SnesXbandBoardStatus {
    if xband_compatible_game_mapper(mapper) {
        return SnesXbandBoardStatus::Supported;
    }
    match mapper {
        Mapper::LoRom { .. } | Mapper::HiRom | Mapper::ExHiRom => SnesXbandBoardStatus::Supported,
        Mapper::Sa1 { .. } => SnesXbandBoardStatus::IncompatibleBoard("SA-1"),
        Mapper::SuperFx { .. } => SnesXbandBoardStatus::IncompatibleBoard("Super FX"),
        Mapper::Cx4 { .. } => SnesXbandBoardStatus::IncompatibleBoard("Cx4"),
        Mapper::St018 => SnesXbandBoardStatus::IncompatibleBoard("ST018"),
        Mapper::Sdd1 => SnesXbandBoardStatus::IncompatibleBoard("S-DD1"),
        Mapper::Spc7110 { .. } => SnesXbandBoardStatus::IncompatibleBoard("SPC7110"),
        Mapper::Obc1 { .. } => SnesXbandBoardStatus::IncompatibleBoard("OBC1"),
        Mapper::SharpRtc => SnesXbandBoardStatus::IncompatibleBoard("S-RTC"),
        Mapper::Bsx { .. } => SnesXbandBoardStatus::IncompatibleBoard("BS-X Satellaview"),
        Mapper::SufamiTurbo { .. } => SnesXbandBoardStatus::IncompatibleBoard("Sufami Turbo"),
        Mapper::Sgb { .. } => SnesXbandBoardStatus::IncompatibleBoard("Super Game Boy"),
    }
}

fn classify_unsupported_header(canonical: &[u8]) -> Option<SnesXbandGameInfo> {
    let candidates = score_headers(canonical);
    let best_score = candidates.iter().map(|header| header.score).max()?;
    if best_score <= 0 {
        return None;
    }
    let winners: Vec<InternalHeader> = candidates
        .into_iter()
        .filter(|header| header.score == best_score)
        .collect();
    if winners.len() != 1 {
        return None;
    }
    let winner = winners[0];
    let subtype = winner
        .location
        .title_offset()
        .checked_sub(1)
        .and_then(|idx| canonical.get(idx).copied());
    let mode = winner.mode_base();
    if let Some(mapper) = unsupported_header_mapper(winner, mode, subtype) {
        return Some(SnesXbandGameInfo {
            board: snes_xband_mapper_board_status(mapper),
            fingerprint: None,
        });
    }
    if winner.location == HeaderLocation::LoRom && winner.cart_type == 0xf6 && subtype == Some(0x01)
    {
        let board = if xband_compatible_nec(
            NecChip::St010,
            NecBusMap::Seta,
            Mapper::LoRom {
                lower_rom: false,
                full_sram: false,
            },
        ) {
            SnesXbandBoardStatus::SupportedNecDsp
        } else {
            SnesXbandBoardStatus::IncompatibleBoard("ST010 / ST011")
        };
        return Some(SnesXbandGameInfo {
            board,
            fingerprint: None,
        });
    }
    if matches!(winner.cart_type, 0x03..=0x05) {
        let nec_board = match (winner.location, mode) {
            (HeaderLocation::LoRom, 0x20) => Some((
                Mapper::LoRom {
                    lower_rom: false,
                    full_sram: false,
                },
                NecBusMap::LoRomUpper,
                false,
            )),
            (HeaderLocation::HiRom, 0x21) => Some((Mapper::HiRom, NecBusMap::HiRom, true)),
            _ => None,
        };
        if let Some((mapper, bus_map, hirom)) = nec_board
            && xband_compatible_nec(NecChip::Dsp1, bus_map, mapper)
        {
            return Some(SnesXbandGameInfo {
                board: SnesXbandBoardStatus::SupportedNecDsp,
                fingerprint: snes_xband_header_fingerprint(canonical, hirom),
            });
        }
    }
    let label = if winner.location == HeaderLocation::ExLoRom || mode == 0x22 {
        "ExLoROM"
    } else {
        "Unsupported coprocessor"
    };
    Some(SnesXbandGameInfo {
        board: SnesXbandBoardStatus::IncompatibleBoard(label),
        fingerprint: None,
    })
}

const fn unsupported_header_mapper(
    winner: InternalHeader,
    mode: u8,
    subtype: Option<u8>,
) -> Option<Mapper> {
    match (winner.location, mode, winner.cart_type, subtype) {
        (HeaderLocation::LoRom, _, 0xf5, Some(0x02)) if winner.map_mode == 0x30 => {
            Some(Mapper::St018)
        }
        (HeaderLocation::LoRom, _, 0x13..=0x15 | 0x1a, _) => Some(Mapper::SuperFx {
            revision: GsuRevision::Gsu1,
            battery: false,
        }),
        (HeaderLocation::LoRom, _, 0xf3, Some(0x10)) => Some(Mapper::Cx4 { two_rom: false }),
        (HeaderLocation::LoRom, 0x23, 0x32..=0x35, _) => Some(Mapper::Sa1 { battery: false }),
        (HeaderLocation::LoRom, 0x22, 0x43 | 0x45, _) => Some(Mapper::Sdd1),
        (HeaderLocation::HiRom, 0x2a, 0xf5 | 0xf9, _) => Some(Mapper::Spc7110 { rtc: false }),
        (HeaderLocation::LoRom, 0x20, 0x25, _) => Some(Mapper::Obc1 { mirrors: true }),
        (HeaderLocation::ExHiRom, 0x25, 0x55, _) => Some(Mapper::SharpRtc),
        _ => None,
    }
}

/// Inspect an SNES cartridge image for XBAND pass-through compatibility and its
/// two-field OS header fingerprint. Returns `None` for SNES XBAND modem images
/// or unrecognizable non-SNES bytes.
#[must_use]
pub fn inspect_snes_xband_game(bytes: &[u8], file_name: Option<&str>) -> Option<SnesXbandGameInfo> {
    let ext = extension_of(file_name);
    if identify_snes_xband(bytes, ext).is_some() {
        return None;
    }
    let opts = SnesLoadOptions {
        file_name: file_name.map(ToOwned::to_owned),
        ..SnesLoadOptions::default()
    };
    match resolve_snes_bytes(bytes, &opts) {
        Ok(resolved) => {
            let board = snes_xband_mapper_board_status(resolved.board.mapper);
            let fingerprint = (board == SnesXbandBoardStatus::Supported)
                .then(|| snes_xband_fingerprint_for_mapper(&resolved.rom, resolved.board.mapper))
                .flatten();
            Some(SnesXbandGameInfo { board, fingerprint })
        }
        Err(SnesContentError::Resolve(SnesResolveError::CompositionRequired(role))) => {
            let board = match role {
                SlotMediaRole::BsxMemoryPack => {
                    SnesXbandBoardStatus::IncompatibleBoard("BS-X Satellaview")
                }
                SlotMediaRole::SufamiTurboSlot => {
                    SnesXbandBoardStatus::IncompatibleBoard("Sufami Turbo")
                }
            };
            Some(SnesXbandGameInfo {
                board,
                fingerprint: None,
            })
        }
        Err(SnesContentError::Resolve(SnesResolveError::UnsupportedMapper(_))) => {
            let normalized = normalize_layout(bytes, ext, None, |_| None).ok()?;
            classify_unsupported_header(&normalized.prg)
        }
        Err(_) => None,
    }
}

const fn is_non_trivial_fingerprint((checksum, crc): (u16, u16)) -> bool {
    !matches!(checksum, 0x0000 | 0xFFFF) && !matches!(crc, 0x0000 | 0xFFFF)
}

/// Matcher for SNES XBAND OS header fingerprints `(stored_checksum, crc16_ccitt)`
/// backed by the user's loaded XBAND firmware ROM and optional persisted 64 KiB
/// XBAND SRAM (`xband.rs` note 8). Used only to list OS-recognized games first
/// in the desktop picker; never acts as a host allowlist (`xband.rs` note 9).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SnesXbandFingerprints {
    entries: Vec<(u16, u16)>,
    images: Vec<Vec<u8>>,
}

impl SnesXbandFingerprints {
    /// Build a fingerprint matcher from a normalized SNES XBAND firmware ROM
    /// and an optional persisted 64 KiB XBAND SRAM image.
    #[must_use]
    pub fn from_modem(modem_rom: &[u8], modem_sram: Option<&[u8]>) -> Self {
        let mut images = vec![modem_rom.to_vec()];
        if let Some(sram) = modem_sram
            && !sram.is_empty()
        {
            images.push(sram.to_vec());
        }
        Self {
            entries: Vec::new(),
            images,
        }
    }

    /// Build a fingerprint matcher from explicit `(stored_checksum, crc16_ccitt)` pairs.
    #[must_use]
    pub fn from_entries(entries: impl IntoIterator<Item = (u16, u16)>) -> Self {
        Self {
            entries: entries
                .into_iter()
                .filter(|&fp| is_non_trivial_fingerprint(fp))
                .collect(),
            images: Vec::new(),
        }
    }

    /// Whether `fingerprint` appears in the OS fingerprint table or loaded modem images.
    #[must_use]
    pub fn contains(&self, fingerprint: (u16, u16)) -> bool {
        if !is_non_trivial_fingerprint(fingerprint) {
            return false;
        }
        if self.entries.contains(&fingerprint) {
            return true;
        }
        let [s0, s1] = fingerprint.0.to_le_bytes();
        let [c0, c1] = fingerprint.1.to_le_bytes();
        let sum_first = [s0, s1, c0, c1];
        let crc_first = [c0, c1, s0, s1];
        self.images.iter().any(|buf| {
            buf.windows(4)
                .any(|window| window == sum_first || window == crc_first)
        })
    }

    /// Match a batch of library candidate fingerprints in a single linear pass
    /// over the loaded XBAND modem ROM and SRAM.
    ///
    /// # Panics
    /// Never panics: every window has length 4 and `first_byte` covers all 256 `u8` values.
    #[must_use]
    pub fn match_candidates(
        &self,
        candidates: impl IntoIterator<Item = (u16, u16)>,
    ) -> HashSet<(u16, u16)> {
        let mut matched = HashSet::new();
        let mut wanted: HashMap<[u8; 4], (u16, u16)> = HashMap::new();
        let mut first_byte = [false; 256];
        for fp in candidates {
            if !is_non_trivial_fingerprint(fp) {
                continue;
            }
            if self.entries.contains(&fp) {
                matched.insert(fp);
                continue;
            }
            let [s0, s1] = fp.0.to_le_bytes();
            let [c0, c1] = fp.1.to_le_bytes();
            for pattern in [[s0, s1, c0, c1], [c0, c1, s0, s1]] {
                first_byte[usize::from(pattern[0])] = true;
                wanted.insert(pattern, fp);
            }
        }
        if wanted.is_empty() {
            return matched;
        }
        for buf in &self.images {
            for window in buf.windows(4) {
                if first_byte[usize::from(window[0])]
                    && let Ok(key) = <[u8; 4]>::try_from(window)
                    && let Some(&fp) = wanted.get(&key)
                {
                    matched.insert(fp);
                }
            }
        }
        matched
    }
}

/// Read an SNES game for the XBAND pass-through slot and verify board
/// compatibility using [`xband_compatible_game_mapper`] / [`xband_compatible_nec`].
///
/// # Errors
/// Returns a user-facing reason if the file is unreadable, not an SNES cartridge,
/// is an XBAND modem image itself, or uses an unsupported coprocessor board.
pub fn read_snes_xband_game(
    source: &crate::Source,
) -> io::Result<(Vec<u8>, crate::Source, SnesResolvedContent)> {
    let (bytes, source) = source
        .read_library_payload_bounded()
        .map_err(|error| io::Error::other(format!("Could not open the selected game. {error}")))?;
    let len = u64::try_from(bytes.len()).map_err(io::Error::other)?;
    let invalid = || io::Error::other("Choose a Super Nintendo cartridge image for XBAND.");
    let family = crate::identify_family(Some(source.game_path()), &bytes, len, None)
        .and_then(|candidate| candidate.resolve(crate::FamilyChoice::Auto))
        .map_err(|_| invalid())?
        .family;
    if family != crate::Family::Snes {
        return Err(invalid());
    }
    let file_name = source
        .game_path()
        .file_name()
        .and_then(|name| name.to_str());
    let ext = extension_of(file_name);
    if identify_snes_xband(&bytes, ext).is_some() {
        return Err(io::Error::other("Choose a game to insert into XBAND."));
    }
    if let Some(info) = inspect_snes_xband_game(&bytes, file_name) {
        match info.board {
            SnesXbandBoardStatus::IncompatibleBoard(board) => {
                return Err(io::Error::other(format!(
                    "{board} cartridge boards cannot be used with XBAND."
                )));
            }
            SnesXbandBoardStatus::SupportedNecDsp => {
                return Err(io::Error::other(
                    "NEC DSP pass-through games require verified NEC DSP firmware, which is not yet configurable in desktop XBAND launches.",
                ));
            }
            SnesXbandBoardStatus::Supported => {}
        }
    }
    let opts = SnesLoadOptions {
        file_name: file_name.map(ToOwned::to_owned),
        ..SnesLoadOptions::default()
    };
    let resolved =
        resolve_snes_desktop(&bytes, &opts).map_err(|error| io::Error::other(error.to_string()))?;
    if let SnesXbandBoardStatus::IncompatibleBoard(board) =
        snes_xband_mapper_board_status(resolved.board.mapper)
    {
        return Err(io::Error::other(format!(
            "{board} cartridge boards cannot be used with XBAND."
        )));
    }
    Ok((bytes, source, resolved))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn compute_checksum(rom: &mut [u8], header_base: usize) {
        rom[header_base + 0x1C..header_base + 0x20].copy_from_slice(&[0xFF, 0xFF, 0x00, 0x00]);
        let mut sum: u16 = 0;
        for &byte in &*rom {
            sum = sum.wrapping_add(u16::from(byte));
        }
        let complement = sum ^ 0xFFFF;
        rom[header_base + 0x1C..header_base + 0x1E].copy_from_slice(&complement.to_le_bytes());
        rom[header_base + 0x1E..header_base + 0x20].copy_from_slice(&sum.to_le_bytes());
    }

    fn synth_lorom(blocks_32k: usize, sram_exp: u8, cart_type: u8) -> Vec<u8> {
        let mut rom = vec![0u8; blocks_32k * BLOCK_32K];
        for b in 0..blocks_32k {
            rom[b * BLOCK_32K] = u8::try_from((b + 1) & 0xFF).unwrap();
            rom[b * BLOCK_32K + 0x100] = u8::try_from((b * 7 + 3) & 0xFF).unwrap();
        }
        // Reset code at $00:8000 (file offset 0): SEI; CLC; STP
        rom[0] = 0x78;
        rom[1] = 0x18;
        rom[2] = 0xDB;
        let base = 0x00_7FC0;
        rom[base..base + 21].copy_from_slice(b"TOPEMU SYNTH LOROM   ");
        rom[base + 0x15] = 0x20;
        rom[base + 0x16] = cart_type;
        rom[base + 0x17] = 0x05;
        rom[base + 0x18] = sram_exp;
        rom[base + 0x3C..base + 0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
        compute_checksum(&mut rom, base);
        rom
    }

    fn synth_hirom(banks_64k: usize, sram_exp: u8, cart_type: u8) -> Vec<u8> {
        let mut rom = vec![0u8; banks_64k * BANK_64K];
        for bank in 0..banks_64k {
            let off = bank * BANK_64K;
            rom[off + 0x10] = u8::try_from((bank * 2 + 1) & 0xFF).unwrap();
            rom[off + BLOCK_32K + 0x10] = u8::try_from((bank * 2 + 2) & 0xFF).unwrap();
        }
        // Reset target $8000 -> file offset $008000: SEI; STP
        rom[0x8000] = 0x78;
        rom[0x8001] = 0xDB;
        let base = 0x00_FFC0;
        rom[base..base + 21].copy_from_slice(b"TOPEMU SYNTH HIROM   ");
        rom[base + 0x15] = 0x21;
        rom[base + 0x16] = cart_type;
        rom[base + 0x17] = 0x08;
        rom[base + 0x18] = sram_exp;
        rom[base + 0x3C..base + 0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
        compute_checksum(&mut rom, base);
        rom
    }

    fn synth_exhirom_6m() -> Vec<u8> {
        let banks = 96usize; // 6 MiB = 96 * 64 KiB
        let mut rom = vec![0u8; banks * BANK_64K];
        for bank in 0..banks {
            let off = bank * BANK_64K;
            rom[off + 0x20] = u8::try_from((bank + 1) & 0xFF).unwrap();
            rom[off + BLOCK_32K + 0x20] = u8::try_from((bank + 0x81) & 0xFF).unwrap();
        }
        // ExHiROM reset vector at $40FFC0, bank $00 reset target $8000 -> file offset $408000.
        rom[0x40_8000] = 0x78;
        rom[0x40_8001] = 0xDB;
        let base = 0x40_FFC0;
        rom[base..base + 21].copy_from_slice(b"TOPEMU SYNTH EXHIROM ");
        rom[base + 0x15] = 0x35; // ExHiROM + FastROM
        rom[base + 0x16] = 0x02;
        rom[base + 0x17] = 0x0D;
        rom[base + 0x18] = 0x03;
        rom[base + 0x3C..base + 0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
        compute_checksum(&mut rom, base);
        rom
    }

    fn interleave_split_halves(canonical: &[u8]) -> Vec<u8> {
        let banks = canonical.len() / BANK_64K;
        let mut out = vec![0u8; canonical.len()];
        for bank in 0..banks {
            let src = bank * BANK_64K;
            // File stores N upper blocks first, then N lower blocks.
            let upper_dst = bank * BLOCK_32K;
            let lower_dst = (banks + bank) * BLOCK_32K;
            out[upper_dst..upper_dst + BLOCK_32K]
                .copy_from_slice(&canonical[src + BLOCK_32K..src + BANK_64K]);
            out[lower_dst..lower_dst + BLOCK_32K].copy_from_slice(&canonical[src..src + BLOCK_32K]);
        }
        out
    }

    fn ffe_prefix(payload_len: usize, hirom: bool, multipart: bool) -> Vec<u8> {
        let mut hdr = vec![0u8; COPIER_HEADER_LEN];
        let blocks = u16::try_from(payload_len / 8192).unwrap();
        hdr[0..2].copy_from_slice(&blocks.to_le_bytes());
        hdr[2] = (if hirom { 0x10 } else { 0x00 }) | (if multipart { 0x40 } else { 0x00 });
        hdr[8] = 0xAA;
        hdr[9] = 0xBB;
        hdr[10] = 0x04;
        hdr
    }

    fn fig_prefix(payload_len: usize, hirom: bool, multipart: bool) -> Vec<u8> {
        let mut hdr = vec![0u8; COPIER_HEADER_LEN];
        let blocks = u16::try_from(payload_len / 8192).unwrap();
        hdr[0..2].copy_from_slice(&blocks.to_le_bytes());
        hdr[2] = u8::from(multipart);
        if hirom {
            hdr[3] = 0x80;
            hdr[4] = 0x77;
            hdr[5] = 0x83;
        } else {
            hdr[3] = 0x00;
            hdr[4] = 0x77;
            hdr[5] = 0x83;
        }
        hdr
    }

    fn encode_varint(mut n: u64, out: &mut Vec<u8>) {
        loop {
            let x = u8::try_from(n & 0x7F).unwrap();
            n >>= 7;
            if n == 0 {
                out.push(x | 0x80);
                break;
            }
            out.push(x);
            n -= 1;
        }
    }

    fn make_ips_single_byte(offset: u32, value: u8) -> Vec<u8> {
        let [_, b2, b1, b0] = offset.to_be_bytes();
        let mut patch = Vec::new();
        patch.extend_from_slice(b"PATCH");
        patch.extend_from_slice(&[b2, b1, b0, 0x00, 0x01, value]);
        patch.extend_from_slice(b"EOF");
        patch
    }

    fn make_bps_single_byte(source: &[u8], offset: usize, value: u8) -> Vec<u8> {
        let mut target = source.to_vec();
        target[offset] = value;
        let mut patch = Vec::new();
        patch.extend_from_slice(b"BPS1");
        encode_varint(u64::try_from(source.len()).unwrap(), &mut patch);
        encode_varint(u64::try_from(target.len()).unwrap(), &mut patch);
        encode_varint(0, &mut patch);
        if offset > 0 {
            encode_varint(u64::try_from(offset - 1).unwrap() << 2, &mut patch);
        }
        encode_varint(1, &mut patch); // TargetRead len=1
        patch.push(value);
        let tail = source.len() - offset - 1;
        if tail > 0 {
            encode_varint(u64::try_from(tail - 1).unwrap() << 2, &mut patch);
        }
        patch.extend_from_slice(&crc32fast::hash(source).to_le_bytes());
        patch.extend_from_slice(&crc32fast::hash(&target).to_le_bytes());
        let patch_crc = crc32fast::hash(&patch);
        patch.extend_from_slice(&patch_crc.to_le_bytes());
        patch
    }

    fn make_ups_single_byte(source: &[u8], offset: usize, value: u8) -> Vec<u8> {
        let mut target = source.to_vec();
        target[offset] = value;
        let mut patch = Vec::new();
        patch.extend_from_slice(b"UPS1");
        encode_varint(u64::try_from(source.len()).unwrap(), &mut patch);
        encode_varint(u64::try_from(target.len()).unwrap(), &mut patch);
        encode_varint(u64::try_from(offset).unwrap(), &mut patch);
        patch.push(source[offset] ^ value);
        patch.push(0x00);
        patch.extend_from_slice(&crc32fast::hash(source).to_le_bytes());
        patch.extend_from_slice(&crc32fast::hash(&target).to_le_bytes());
        let patch_crc = crc32fast::hash(&patch);
        patch.extend_from_slice(&patch_crc.to_le_bytes());
        patch
    }

    #[test]
    fn recognized_copier_headers_normalize_to_identical_prg_with_distinct_source_digests() {
        let raw = synth_lorom(2, 0x03, 0x02);
        let base_opts = SnesLoadOptions::default();
        let canonical = resolve_snes_bytes(&raw, &base_opts).unwrap();
        assert_eq!(canonical.copier_header, CopierHeaderKind::None);
        assert_eq!(canonical.interleave, Interleave::Linear);
        assert_eq!(canonical.rom.as_ref(), raw.as_slice());
        assert_eq!(
            canonical.digests.source_sha256,
            canonical.digests.final_canonical_sha256
        );

        // Zero-filled 512-byte SMC prefix.
        let mut zero_smc = vec![0u8; COPIER_HEADER_LEN];
        zero_smc.extend_from_slice(&raw);
        let r_zero = resolve_snes_bytes(&zero_smc, &base_opts).unwrap();
        assert_eq!(r_zero.copier_header, CopierHeaderKind::Zero512);
        assert_eq!(r_zero.rom, canonical.rom);
        assert_eq!(
            r_zero.digests.final_canonical_sha256,
            canonical.digests.final_canonical_sha256
        );
        assert_ne!(
            r_zero.digests.source_sha256,
            canonical.digests.source_sha256
        );

        // Signed FFE/SWC LoROM prefix.
        let mut ffe = ffe_prefix(raw.len(), false, false);
        ffe.extend_from_slice(&raw);
        let r_ffe = resolve_snes_bytes(&ffe, &base_opts).unwrap();
        assert_eq!(
            r_ffe.copier_header,
            CopierHeaderKind::FfeSwc { hirom_hint: false }
        );
        assert_eq!(r_ffe.rom, canonical.rom);
        assert_ne!(r_ffe.digests.source_sha256, r_zero.digests.source_sha256);

        // FIG LoROM prefix.
        let mut fig = fig_prefix(raw.len(), false, false);
        fig.extend_from_slice(&raw);
        let r_fig = resolve_snes_bytes(&fig, &base_opts).unwrap();
        assert_eq!(
            r_fig.copier_header,
            CopierHeaderKind::Fig { hirom_hint: false }
        );
        assert_eq!(r_fig.rom, canonical.rom);
        assert_eq!(r_fig.save_key, canonical.save_key);

        // Unrecognized 512-byte size residue is NEVER silently stripped.
        let mut bad_residue = vec![0x55u8; COPIER_HEADER_LEN];
        bad_residue.extend_from_slice(&raw);
        assert!(matches!(
            resolve_snes_bytes(&bad_residue, &base_opts),
            Err(SnesContentError::Resolve(
                SnesResolveError::AmbiguousLayout(_)
            ))
        ));

        // Multipart FFE and FIG prefixes return InvalidCopierHeader.
        let mut mp_ffe = ffe_prefix(raw.len(), false, true);
        mp_ffe.extend_from_slice(&raw);
        assert!(matches!(
            resolve_snes_bytes(&mp_ffe, &base_opts),
            Err(SnesContentError::Resolve(
                SnesResolveError::InvalidCopierHeader(_)
            ))
        ));
        let mut mp_fig = fig_prefix(raw.len(), false, true);
        mp_fig.extend_from_slice(&raw);
        assert!(matches!(
            resolve_snes_bytes(&mp_fig, &base_opts),
            Err(SnesContentError::Resolve(
                SnesResolveError::InvalidCopierHeader(_)
            ))
        ));
    }

    #[test]
    fn interleave_layouts_recover_exact_banks_and_require_declaration_when_headerless() {
        // 1. HiROM split-halves under Game Doctor SF 3 and Super UFO envelopes.
        let hirom = synth_hirom(4, 0x03, 0x02);
        let split_payload = interleave_split_halves(&hirom);

        let mut gd_hdr = vec![0u8; COPIER_HEADER_LEN];
        gd_hdr[..16].copy_from_slice(b"GAME DOCTOR SF 3");
        gd_hdr.extend_from_slice(&split_payload);
        let r_gd = resolve_snes_bytes(&gd_hdr, &SnesLoadOptions::default()).unwrap();
        assert_eq!(r_gd.copier_header, CopierHeaderKind::GameDoctorSf3);
        assert_eq!(r_gd.interleave, Interleave::SplitHalves);
        assert_eq!(r_gd.rom.as_ref(), hirom.as_slice());

        let mut ufo_hdr = vec![0u8; COPIER_HEADER_LEN];
        ufo_hdr[8..16].copy_from_slice(b"SUPERUFO");
        ufo_hdr.extend_from_slice(&split_payload);
        let r_ufo = resolve_snes_bytes(&ufo_hdr, &SnesLoadOptions::default()).unwrap();
        assert_eq!(r_ufo.copier_header, CopierHeaderKind::SuperUfo);
        assert_eq!(r_ufo.interleave, Interleave::SplitHalves);
        assert_eq!(r_ufo.rom.as_ref(), hirom.as_slice());

        // Headerless split-halves without declaration fails board scoring,
        // and succeeds with explicit or source-hash declaration.
        assert!(resolve_snes_bytes(&split_payload, &SnesLoadOptions::default()).is_err());
        let declared = SnesLoadOptions {
            source_hash_layouts: vec![SourceHashLayout {
                source_sha256: sha256(&split_payload),
                source_len: split_payload.len(),
                layout: ExplicitLayout {
                    copier_512: false,
                    interleave: Interleave::SplitHalves,
                },
            }],
            ..SnesLoadOptions::default()
        };
        let r_decl = resolve_snes_bytes(&split_payload, &declared).unwrap();
        assert_eq!(r_decl.rom.as_ref(), hirom.as_slice());

        // 2. Game Doctor 24 Mbit (3 MiB).
        let hirom_3m = synth_hirom(48, 0, 0x00);
        let mut gd24 = vec![0u8; COPIER_HEADER_LEN];
        gd24[..16].copy_from_slice(b"GAME DOCTOR SF 3");
        gd24.extend_from_slice(&interleave_split_halves(&hirom_3m[..0x20_0000]));
        gd24.extend_from_slice(&interleave_split_halves(&hirom_3m[0x20_0000..]));
        let r_24 = resolve_snes_bytes(&gd24, &SnesLoadOptions::default()).unwrap();
        assert_eq!(r_24.interleave, Interleave::GameDoctor24Mbit);
        assert_eq!(r_24.rom.as_ref(), hirom_3m.as_slice());

        // 3. Game Doctor extended (6 MiB ExHiROM).
        let exhirom = synth_exhirom_6m();
        let mut gd_ext = vec![0u8; COPIER_HEADER_LEN];
        gd_ext[..16].copy_from_slice(b"GAME DOCTOR SF 3");
        // Extended order: interleaved upper 2 MiB first, interleaved first 4 MiB last.
        gd_ext.extend_from_slice(&interleave_split_halves(&exhirom[0x40_0000..]));
        gd_ext.extend_from_slice(&interleave_split_halves(&exhirom[..0x40_0000]));
        let r_ext = resolve_snes_bytes(&gd_ext, &SnesLoadOptions::default()).unwrap();
        assert_eq!(r_ext.interleave, Interleave::GameDoctorExtended);
        assert_eq!(r_ext.board.mapper, Mapper::ExHiRom);
        assert_eq!(r_ext.rom.as_ref(), exhirom.as_slice());

        // 4. Super FX type 2 (32 blocks = 1 MiB) admitted only by explicit declaration.
        let lorom_1m = synth_lorom(32, 0, 0x00);
        let sfx2_encoded = deinterleave(&lorom_1m, Interleave::SuperFxType2).unwrap();
        assert_ne!(sfx2_encoded, lorom_1m);
        let r_sfx2 = resolve_snes_bytes(
            &sfx2_encoded,
            &SnesLoadOptions {
                explicit_layout: Some(ExplicitLayout {
                    copier_512: false,
                    interleave: Interleave::SuperFxType2,
                }),
                ..SnesLoadOptions::default()
            },
        )
        .unwrap();
        assert_eq!(r_sfx2.rom.as_ref(), lorom_1m.as_slice());
    }

    #[test]
    fn patches_enforce_explicit_representation_with_no_auto_512_adjustment() {
        let raw = synth_lorom(2, 0x03, 0x02);
        let mut smc = vec![0u8; COPIER_HEADER_LEN];
        smc.extend_from_slice(&raw);

        // IPS record at offset 0x0200 fits BOTH raw and smc, yet crossed
        // representation declarations MUST be rejected before any write!
        let ips_for_raw = make_ips_single_byte(0x0200, 0x99);
        let crossed_raw_as_prefixed = SnesLoadOptions {
            patches: vec![SnesPatchStep {
                format: PatchFormat::Ips,
                bytes: ips_for_raw.clone(),
                input_repr: PatchRepresentation::CopierPrefixed,
                output_repr: PatchRepresentation::CopierPrefixed,
                ups_direction: None,
                expected_input_sha256: None,
                expected_output_sha256: None,
                normalize_after: true,
            }],
            ..SnesLoadOptions::default()
        };
        assert!(matches!(
            resolve_snes_bytes(&raw, &crossed_raw_as_prefixed),
            Err(SnesContentError::PatchRepresentationMismatch {
                step: 0,
                expected: PatchRepresentation::CopierPrefixed,
                actual: PatchRepresentation::Canonical,
            })
        ));

        // Crossed: copier-prefixed source with require_exact_source_repr and Canonical patch.
        let crossed_smc_as_raw = SnesLoadOptions {
            require_exact_source_repr_for_first_patch: true,
            patches: vec![SnesPatchStep {
                format: PatchFormat::Ips,
                bytes: ips_for_raw,
                input_repr: PatchRepresentation::Canonical,
                output_repr: PatchRepresentation::Canonical,
                ups_direction: None,
                expected_input_sha256: None,
                expected_output_sha256: None,
                normalize_after: false,
            }],
            ..SnesLoadOptions::default()
        };
        assert!(matches!(
            resolve_snes_bytes(&smc, &crossed_smc_as_raw),
            Err(SnesContentError::PatchRepresentationMismatch {
                step: 0,
                expected: PatchRepresentation::Canonical,
                actual: PatchRepresentation::CopierPrefixed,
            })
        ));

        // Matching CopierPrefixed IPS applies at exact offset 0x0400 (= PRG 0x0200),
        // with NO ±512 shift; matching Canonical IPS applies at exact PRG 0x0200.
        let ips_for_smc = make_ips_single_byte(0x0400, 0x99);
        let ok_smc = resolve_snes_bytes(
            &smc,
            &SnesLoadOptions {
                patches: vec![SnesPatchStep {
                    format: PatchFormat::Ips,
                    bytes: ips_for_smc,
                    input_repr: PatchRepresentation::CopierPrefixed,
                    output_repr: PatchRepresentation::CopierPrefixed,
                    ups_direction: None,
                    expected_input_sha256: Some(sha256(&smc)),
                    expected_output_sha256: None,
                    normalize_after: true,
                }],
                ..SnesLoadOptions::default()
            },
        )
        .unwrap();
        assert_eq!(ok_smc.rom[0x0200], 0x99);
        assert_eq!(ok_smc.digests.base_canonical_sha256, sha256(&raw));
        assert_ne!(
            ok_smc.digests.final_canonical_sha256,
            ok_smc.digests.base_canonical_sha256
        );
    }

    #[test]
    fn bps_and_ups_verify_crc_and_explicit_direction() {
        let raw = synth_lorom(2, 0x03, 0x02);
        // BPS and UPS with explicit direction + corrupted CRC rejection.
        let mut expected_patched = raw.clone();
        expected_patched[0x0300] = 0x77;
        let bps = make_bps_single_byte(&raw, 0x0300, 0x77);
        let ok_bps = resolve_snes_bytes(
            &raw,
            &SnesLoadOptions {
                patches: vec![SnesPatchStep {
                    format: PatchFormat::Bps,
                    bytes: bps.clone(),
                    input_repr: PatchRepresentation::Canonical,
                    output_repr: PatchRepresentation::Canonical,
                    ups_direction: None,
                    expected_input_sha256: None,
                    expected_output_sha256: Some(sha256(&expected_patched)),
                    normalize_after: false,
                }],
                ..SnesLoadOptions::default()
            },
        )
        .unwrap();
        assert_eq!(ok_bps.rom[0x0300], 0x77);

        let mut bad_bps = bps;
        let last = bad_bps.len() - 1;
        bad_bps[last] ^= 0xFF;
        assert!(matches!(
            resolve_snes_bytes(
                &raw,
                &SnesLoadOptions {
                    patches: vec![SnesPatchStep {
                        format: PatchFormat::Bps,
                        bytes: bad_bps,
                        input_repr: PatchRepresentation::Canonical,
                        output_repr: PatchRepresentation::Canonical,
                        ups_direction: None,
                        expected_input_sha256: None,
                        expected_output_sha256: None,
                        normalize_after: false,
                    }],
                    ..SnesLoadOptions::default()
                },
            ),
            Err(SnesContentError::PatchFailed { step: 0, .. })
        ));

        let ups = make_ups_single_byte(&raw, 0x0300, 0x77);
        // Wrong declared UPS direction fails cleanly.
        assert!(matches!(
            resolve_snes_bytes(
                &raw,
                &SnesLoadOptions {
                    patches: vec![SnesPatchStep {
                        format: PatchFormat::Ups,
                        bytes: ups.clone(),
                        input_repr: PatchRepresentation::Canonical,
                        output_repr: PatchRepresentation::Canonical,
                        ups_direction: Some(UpsDirection::Reverse),
                        expected_input_sha256: None,
                        expected_output_sha256: None,
                        normalize_after: false,
                    }],
                    ..SnesLoadOptions::default()
                },
            ),
            Err(SnesContentError::PatchDirectionMismatch {
                step: 0,
                declared: UpsDirection::Reverse,
            })
        ));
        // Forward UPS produces exact patched PRG.
        let forward_result = resolve_snes_bytes(
            &raw,
            &SnesLoadOptions {
                patches: vec![SnesPatchStep {
                    format: PatchFormat::Ups,
                    bytes: ups,
                    input_repr: PatchRepresentation::Canonical,
                    output_repr: PatchRepresentation::Canonical,
                    ups_direction: Some(UpsDirection::Forward),
                    expected_input_sha256: None,
                    expected_output_sha256: None,
                    normalize_after: false,
                }],
                ..SnesLoadOptions::default()
            },
        )
        .unwrap();
        assert_eq!(forward_result.rom.as_ref(), expected_patched.as_slice());
    }

    #[test]
    fn slot_media_extensions_require_host_composition() {
        let raw = synth_lorom(2, 0x03, 0x02);
        // Bare .bs and .st return CompositionRequired.
        assert_eq!(
            resolve_snes_bytes(
                &raw,
                &SnesLoadOptions {
                    file_name: Some("pack.bs".into()),
                    ..SnesLoadOptions::default()
                }
            ),
            Err(SnesContentError::Resolve(
                SnesResolveError::CompositionRequired(SlotMediaRole::BsxMemoryPack)
            ))
        );
        assert_eq!(
            resolve_snes_bytes(
                &raw,
                &SnesLoadOptions {
                    file_name: Some("cart.st".into()),
                    ..SnesLoadOptions::default()
                }
            ),
            Err(SnesContentError::Resolve(
                SnesResolveError::CompositionRequired(SlotMediaRole::SufamiTurboSlot)
            ))
        );
    }

    #[test]
    fn four_tier_board_precedence() {
        let raw = synth_lorom(2, 0x03, 0x02);
        let digest = sha256(&raw);

        let explicit_profile = BoardProfile {
            mapper: Mapper::LoRom {
                lower_rom: true,
                full_sram: false,
            },
            sram: SramKind::Battery(0x8000),
            fast_rom: true,
            pcb: Some("SHVC-1A3M"),
            provenance: BoardTier::Explicit,
        };
        let manifest_profile = BoardProfile {
            mapper: Mapper::LoRom {
                lower_rom: false,
                full_sram: false,
            },
            sram: SramKind::Battery(0x4000),
            fast_rom: false,
            pcb: Some("SHVC-1A1M"),
            provenance: BoardTier::Manifest,
        };
        let cat_profile = BoardProfile {
            mapper: Mapper::LoRom {
                lower_rom: false,
                full_sram: true,
            },
            sram: SramKind::Battery(0x2000),
            fast_rom: false,
            pcb: Some("SHVC-1A1B"),
            provenance: BoardTier::HashCatalogue,
        };

        // Tier 1 beats Tiers 2–4.
        let t1 = resolve_snes_bytes(
            &raw,
            &SnesLoadOptions {
                explicit_board: Some(explicit_profile),
                manifest: Some(ManifestBoard {
                    expected_sha256: digest,
                    expected_len: raw.len(),
                    profile: manifest_profile,
                    retain_for_patch: false,
                }),
                hash_catalogue: vec![HashBoardEntry {
                    canonical_sha256: digest,
                    canonical_len: raw.len(),
                    profile: cat_profile,
                }],
                ..SnesLoadOptions::default()
            },
        )
        .unwrap();
        assert_eq!(t1.board.provenance, BoardTier::Explicit);
        assert_eq!(t1.board.sram, SramKind::Battery(0x8000));

        // Tier 2 beats Tiers 3–4.
        let t2 = resolve_snes_bytes(
            &raw,
            &SnesLoadOptions {
                manifest: Some(ManifestBoard {
                    expected_sha256: digest,
                    expected_len: raw.len(),
                    profile: manifest_profile,
                    retain_for_patch: false,
                }),
                hash_catalogue: vec![HashBoardEntry {
                    canonical_sha256: digest,
                    canonical_len: raw.len(),
                    profile: cat_profile,
                }],
                ..SnesLoadOptions::default()
            },
        )
        .unwrap();
        assert_eq!(t2.board.provenance, BoardTier::Manifest);
        assert_eq!(t2.board.sram, SramKind::Battery(0x4000));

        // Tier 3 beats Tier 4.
        let t3 = resolve_snes_bytes(
            &raw,
            &SnesLoadOptions {
                hash_catalogue: vec![HashBoardEntry {
                    canonical_sha256: digest,
                    canonical_len: raw.len(),
                    profile: cat_profile,
                }],
                ..SnesLoadOptions::default()
            },
        )
        .unwrap();
        assert_eq!(t3.board.provenance, BoardTier::HashCatalogue);

        // Tier 4 fallback.
        let t4 = resolve_snes_bytes(&raw, &SnesLoadOptions::default()).unwrap();
        assert_eq!(t4.board.provenance, BoardTier::HeaderFallback);
    }

    #[test]
    fn exlorom_diagnostic_and_desktop_headless_loader_parity() {
        let raw = synth_lorom(2, 0x03, 0x02);
        // ExLoROM diagnostic header ($22) returns UnsupportedMapper.
        let mut exlorom = vec![0u8; 0x41_0000];
        exlorom[0x40_0000] = 0x78;
        let base = 0x40_7FC0;
        exlorom[base..base + 21].copy_from_slice(b"TOPEMU EXLOROM TEST  ");
        exlorom[base + 0x15] = 0x22;
        exlorom[base + 0x3C..base + 0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
        compute_checksum(&mut exlorom, base);
        assert!(matches!(
            resolve_snes_bytes(&exlorom, &SnesLoadOptions::default()),
            Err(SnesContentError::Resolve(
                SnesResolveError::UnsupportedMapper(_)
            ))
        ));

        // Desktop and headless loaders reach identical results (both bytes and file).
        let mut ffe = ffe_prefix(raw.len(), false, false);
        ffe.extend_from_slice(&raw);
        let opts = SnesLoadOptions::default();
        assert_eq!(
            resolve_snes_desktop(&ffe, &opts),
            resolve_snes_headless(&ffe, &opts)
        );
        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        tmp.write_all(&ffe).unwrap();
        assert_eq!(
            resolve_snes_file(tmp.path(), &opts, SnesLoaderKind::Desktop),
            resolve_snes_file(tmp.path(), &opts, SnesLoaderKind::Headless)
        );
    }

    #[test]
    fn snes_xband_fingerprints_and_coprocessor_board_classification() {
        let lorom = synth_lorom(2, 0x03, 0x02);
        let hirom = synth_hirom(2, 0x03, 0x02);
        let exhirom = synth_exhirom_6m();

        let lo_info = inspect_snes_xband_game(&lorom, Some("lorom.sfc")).unwrap();
        assert_eq!(lo_info.board, SnesXbandBoardStatus::Supported);
        let lo_fp = lo_info.fingerprint.expect("LoROM fingerprint");
        assert_eq!(Some(lo_fp), snes_xband_header_fingerprint(&lorom, false));

        let hi_info = inspect_snes_xband_game(&hirom, Some("hirom.sfc")).unwrap();
        assert_eq!(hi_info.board, SnesXbandBoardStatus::Supported);
        let hi_fp = hi_info.fingerprint.expect("HiROM fingerprint");
        assert_eq!(Some(hi_fp), snes_xband_header_fingerprint(&hirom, true));

        let ex_info = inspect_snes_xband_game(&exhirom, Some("exhirom.sfc")).unwrap();
        assert_eq!(ex_info.board, SnesXbandBoardStatus::Supported);
        assert!(ex_info.fingerprint.is_some());

        // Embed LoROM fingerprint in a synthetic modem ROM and HiROM fingerprint in modem SRAM.
        let mut modem_rom = vec![0u8; 0x1000];
        modem_rom[0x100..0x102].copy_from_slice(&lo_fp.0.to_le_bytes());
        modem_rom[0x102..0x104].copy_from_slice(&lo_fp.1.to_le_bytes());
        let mut modem_sram = vec![0u8; 0x400];
        modem_sram[0x200..0x202].copy_from_slice(&hi_fp.1.to_le_bytes());
        modem_sram[0x202..0x204].copy_from_slice(&hi_fp.0.to_le_bytes());

        let matcher = SnesXbandFingerprints::from_modem(&modem_rom, Some(&modem_sram));
        assert!(matcher.contains(lo_fp));
        assert!(matcher.contains(hi_fp));
        assert!(!matcher.contains((0x0000, 0x0000)));
        assert!(!matcher.contains((0xFFFF, 0xFFFF)));
        let batch = matcher.match_candidates([lo_fp, hi_fp, (0x1234, 0x5678)]);
        assert!(batch.contains(&lo_fp));
        assert!(batch.contains(&hi_fp));
        assert!(!batch.contains(&(0x1234, 0x5678)));

        // Coprocessor boards are flagged cleanly via xband_compatible_game_mapper / nec.
        let mut sa1 = synth_lorom(2, 0x03, 0x35);
        sa1[0x7FD5] = 0x23;
        compute_checksum(&mut sa1, 0x7FC0);
        assert_eq!(
            inspect_snes_xband_game(&sa1, Some("sa1.sfc"))
                .unwrap()
                .board,
            SnesXbandBoardStatus::IncompatibleBoard("SA-1")
        );

        let mut sfx = synth_lorom(2, 0x00, 0x15);
        compute_checksum(&mut sfx, 0x7FC0);
        assert_eq!(
            inspect_snes_xband_game(&sfx, Some("sfx.sfc"))
                .unwrap()
                .board,
            SnesXbandBoardStatus::IncompatibleBoard("Super FX")
        );

        let mut cx4 = synth_lorom(2, 0x00, 0xf3);
        cx4[0x7FBF] = 0x10;
        compute_checksum(&mut cx4, 0x7FC0);
        assert_eq!(
            inspect_snes_xband_game(&cx4, Some("cx4.sfc"))
                .unwrap()
                .board,
            SnesXbandBoardStatus::IncompatibleBoard("Cx4")
        );

        let mut dsp1 = synth_hirom(2, 0x01, 0x05);
        compute_checksum(&mut dsp1, 0xFFC0);
        assert_eq!(
            inspect_snes_xband_game(&dsp1, Some("dsp1.sfc"))
                .unwrap()
                .board,
            SnesXbandBoardStatus::SupportedNecDsp
        );

        // read_snes_xband_game accepts plain LoROM and refuses SA-1 with its board name.
        let dir = tempfile::tempdir().unwrap();
        let ok_path = dir.path().join("plain.sfc");
        let sa1_path = dir.path().join("sa1.sfc");
        fs::write(&ok_path, &lorom).unwrap();
        fs::write(&sa1_path, &sa1).unwrap();
        assert!(read_snes_xband_game(&crate::Source::file(ok_path)).is_ok());
        let err = read_snes_xband_game(&crate::Source::file(sa1_path)).unwrap_err();
        assert!(
            err.to_string().contains("SA-1"),
            "unexpected SA-1 refusal: {err}"
        );
    }
}
