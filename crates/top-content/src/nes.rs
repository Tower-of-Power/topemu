// SPDX-License-Identifier: MPL-2.0
//! Shared NES byte resolver, header-aware catalogue patching, and confirmed
//! battery-save transport for host callers (ADR-0029 §§1.1, 6.2, 9).

use std::{
    fmt,
    fs::File,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use sha1::Sha1;
use sha2::{Digest, Sha256};
pub use top_cart::nes::{container, fds, loader, save};
use top_core::nes::NesConsoleProfile;

use crate::{
    FamilyProvenance,
    patch::{self, PatchError, PatchFormat},
};
use container::{Console, Container, HardwareFields, Header, NesContainer, Timing};
use loader::{Load, LoadError, ResolvedCartridge};
use save::{BatteryRam, ConfirmedSave, SaveError};

/// The selected media route with the common host identification diagnostics.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Resolution<'a> {
    pub media: Load<'a>,
    pub provenance: FamilyProvenance,
    pub conflicting_hints: bool,
}

/// Resolve bytes for scanning, direct launch, or a retry with a per-game choice.
/// The caller supplies the extracted member bytes for archived content.
///
/// # Errors
/// Returns the loader's typed refusal or malformed image diagnostic.
pub fn resolve<'a>(
    bytes: &'a [u8],
    explicit: &HardwareFields,
) -> Result<Resolution<'a>, LoadError> {
    let media = loader::load(bytes, explicit)?;
    let (provenance, conflicting_hints) = match &media {
        Load::Cartridge(cart) => (
            if cart.container == NesContainer::Headerless {
                FamilyProvenance::Catalogue
            } else {
                FamilyProvenance::Header
            },
            cart.conflicting_hints(),
        ),
        Load::Other(_) => (FamilyProvenance::Header, false),
    };
    Ok(Resolution {
        media,
        provenance,
        conflicting_hints,
    })
}

/// Project the independent timing and console selections to a stock Core1 profile.
/// Returns `None` when Core1 has no profile for the selected pair.
#[must_use]
pub const fn core_profile(cart: &ResolvedCartridge<'_>) -> Option<NesConsoleProfile> {
    match (cart.effective_timing.value, cart.console.value) {
        (Timing::Ntsc, Console::Nes) => Some(NesConsoleProfile::Nes001),
        (Timing::Ntsc, Console::Nes101) => Some(NesConsoleProfile::Nes101),
        (Timing::Ntsc, Console::Famicom) => Some(NesConsoleProfile::FamicomRf),
        (Timing::Ntsc, Console::AvFamicom) => Some(NesConsoleProfile::AvFamicom),
        (Timing::Pal, Console::Nes) => Some(NesConsoleProfile::PalNes),
        (Timing::Dendy, Console::Famicom) => Some(NesConsoleProfile::Dendy),
        _ => None,
    }
}

/// Host transport or save validation error.
#[derive(Debug)]
pub enum BatteryError {
    Io(io::Error),
    Invalid(SaveError),
}

impl fmt::Display for BatteryError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => fmt::Display::fmt(error, out),
            Self::Invalid(error) => fmt::Display::fmt(error, out),
        }
    }
}

impl std::error::Error for BatteryError {}

impl From<io::Error> for BatteryError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Path keyed by NES family, full payload, resolved mapper aperture, and size.
#[must_use]
pub fn battery_path(directory: &Path, region: BatteryRam) -> PathBuf {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let key = region.key();
    let mut digest = String::with_capacity(64);
    for byte in key.payload_sha256 {
        digest.push(char::from(HEX[usize::from(byte >> 4)]));
        digest.push(char::from(HEX[usize::from(byte & 15)]));
    }
    let (mapper, submapper, start, aperture, bytes) = (
        key.mapper,
        key.submapper,
        key.aperture_start,
        key.aperture_bytes,
        key.bytes,
    );
    directory.join(format!(
        "nes-{digest}-{mapper}.{submapper}-{start:04x}-{aperture:04x}-{bytes}.sav"
    ))
}

/// Load the exact-length battery image, or zero-fill a virgin region.
///
/// # Errors
/// Returns a read error or a size/checksum mismatch for an existing file.
pub fn read_battery(
    directory: &Path,
    region: BatteryRam,
    checksum: Option<[u8; 32]>,
) -> Result<Box<[u8]>, BatteryError> {
    let file = match File::open(battery_path(directory, region)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound && checksum.is_none() => {
            return Ok(region.fresh());
        }
        Err(error) => return Err(error.into()),
    };
    let expected = region.key().bytes;
    let read_limit = u64::try_from(expected)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut bytes = Vec::with_capacity(expected);
    file.take(read_limit).read_to_end(&mut bytes)?;
    region
        .validate(&bytes, checksum)
        .map_err(BatteryError::Invalid)?;
    Ok(bytes.into_boxed_slice())
}

/// Publish a confirmed snapshot using a unique temporary file in the save directory.
/// Concurrent writes leave the last successfully renamed snapshot intact.
///
/// # Errors
/// Propagates temporary file creation, write, sync, or atomic replacement failures.
pub fn write_battery(directory: &Path, save: ConfirmedSave<'_>) -> io::Result<()> {
    write_save(
        &battery_path(directory, save.region()),
        directory,
        save.bytes(),
    )
}

/// Atomically publish a confirmed FDS delta. The caller supplies the path for
/// the immutable base image's digest and the bytes offered by the session.
///
/// # Errors
/// Propagates temporary file creation, write, sync, or atomic replacement failures.
pub fn write_fds_delta(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::other("Missing save directory"))?;
    write_save(path, directory, bytes)
}

fn write_save(path: &Path, directory: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(directory)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

/// Explicit base image form targeted by a NES catalogue patch.
///
/// A headered patch must never be applied to a headerless image and a
/// headerless patch must never be applied to a headered image (ADR-0029
/// §§1.1, 9). Trainer bytes, when present, remain part of the base byte stream
/// and its SHA-256 digest.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesBaseForm {
    /// Complete iNES 1.0 or NES 2.0 image (16-byte header + optional 512-byte
    /// trainer + PRG + CHR).
    Headered,
    /// Headerless raw image (optional 512-byte trainer + PRG + CHR, with no
    /// 16-byte iNES/NES 2.0 header).
    Headerless,
}

/// One header-aware NES catalogue patch step naming its explicit base form and
/// base SHA-256 digest (trainer bytes included).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NesCataloguePatch {
    /// Declared patch format (`Ips`, `Bps`, or `Ups`).
    pub format: PatchFormat,
    /// Raw IPS, BPS, or UPS patch bytes.
    pub bytes: Vec<u8>,
    /// Explicit base form (`Headered` or `Headerless`) that the input image
    /// must match before patching.
    pub base_form: NesBaseForm,
    /// Required SHA-256 of the exact base bytes (including header and/or
    /// 512-byte trainer when present).
    pub base_sha256: [u8; 32],
    /// Optional SHA-256 verifying the patch file bytes before application.
    pub patch_sha256: Option<[u8; 32]>,
    /// Optional SHA-256 verifying the patched output bytes before reparsing.
    pub result_sha256: Option<[u8; 32]>,
}

/// Typed diagnostics produced by header-aware NES catalogue patching.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NesPatchError {
    /// The patch's declared base form does not match the supplied image.
    BaseFormMismatch {
        step: usize,
        expected: NesBaseForm,
        actual: NesBaseForm,
    },
    /// The supplied image uses a container (such as UNIF) that is neither an
    /// iNES/NES 2.0 headered image nor a raw headerless image.
    UnsupportedContainer {
        step: usize,
        container: NesContainer,
    },
    /// A declared SHA-256 digest is the all-zero placeholder value.
    PlaceholderHash { step: usize },
    /// Patch decoding, embedded CRC, or SHA-256 verification failed.
    Patch { step: usize, error: PatchError },
    /// Stage-1 container validation or D6 re-resolution failed.
    Load(LoadError),
}

impl fmt::Display for NesPatchError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BaseFormMismatch {
                step,
                expected,
                actual,
            } => write!(
                out,
                "NES patch step {step} expects a {expected:?} base image, but the supplied image is {actual:?}."
            ),
            Self::UnsupportedContainer { step, container } => write!(
                out,
                "NES patch step {step} cannot target a {container:?} container."
            ),
            Self::PlaceholderHash { step } => {
                write!(
                    out,
                    "NES patch step {step} carries a placeholder SHA-256 hash."
                )
            }
            Self::Patch { step, error } => write!(out, "NES patch step {step} failed: {error}"),
            Self::Load(error) => fmt::Display::fmt(error, out),
        }
    }
}

impl std::error::Error for NesPatchError {}

impl From<LoadError> for NesPatchError {
    fn from(error: LoadError) -> Self {
        Self::Load(error)
    }
}

/// Patched NES image verified through D6 Stage-1 reparsing and re-resolution.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PatchedNes {
    /// Final patched image bytes ready to mount or re-resolve via [`Self::resolve`].
    pub bytes: Vec<u8>,
    /// Base form verified on the original input image.
    pub base_form: NesBaseForm,
    /// SHA-256 of the raw base image (including header and trainer if present).
    pub base_sha256: [u8; 32],
    /// SHA-256 of each applied patch file in chain order.
    pub patch_digests: Vec<[u8; 32]>,
    /// SHA-256 of `bytes` after the final patch step.
    pub result_sha256: [u8; 32],
    /// Canonical PRG+CHR payload SHA-256 of the reparsed, re-resolved cartridge.
    pub payload_sha256: [u8; 32],
    /// Canonical PRG+CHR payload SHA-1 of the reparsed, re-resolved cartridge
    /// (games-index cheat key).
    pub payload_sha1: [u8; 20],
    /// Container classification of the reparsed image.
    pub result_container: NesContainer,
    /// Resolved mapper number after reparsing.
    pub mapper: u16,
    /// Resolved submapper number after reparsing.
    pub submapper: u8,
    /// Stock Core1 console profile projection after reparsing.
    pub core_profile: Option<NesConsoleProfile>,
    /// Whether the reparsed image carries a 512-byte trainer.
    pub has_trainer: bool,
    /// Identification provenance of the reparsed image.
    pub provenance: FamilyProvenance,
    /// Whether reparsing reported conflicting hardware hints.
    pub conflicting_hints: bool,
}

impl PatchedNes {
    /// Borrow a full [`Resolution`] over the owned patched bytes.
    ///
    /// # Errors
    /// Propagates any loader refusal under `explicit`.
    pub fn resolve(&self, explicit: &HardwareFields) -> Result<Resolution<'_>, LoadError> {
        resolve(&self.bytes, explicit)
    }
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn payload_sha1(cart: &ResolvedCartridge<'_>) -> [u8; 20] {
    let mut hasher = Sha1::new();
    for chip in cart.chips.prg.iter().chain(&cart.chips.chr) {
        hasher.update(chip);
    }
    hasher.finalize().into()
}

/// Classify whether `bytes` is a headered (iNES 1.0 / NES 2.0) or headerless
/// NES cartridge base image.
///
/// # Errors
/// Rejects invalid envelopes, non-cartridge media (FDS/NSF), and UNIF
/// containers.
pub fn classify_base_form(bytes: &[u8]) -> Result<NesBaseForm, NesPatchError> {
    classify_base_form_step(bytes, 0)
}

fn classify_base_form_step(bytes: &[u8], step: usize) -> Result<NesBaseForm, NesPatchError> {
    match container::parse(bytes)
        .map_err(|error| NesPatchError::Load(LoadError::InvalidImage(error)))?
    {
        Container::Cartridge(image) => match image.header {
            Header::Ines1 { .. } | Header::Nes2 { .. } => Ok(NesBaseForm::Headered),
            Header::Unif(_) => Err(NesPatchError::UnsupportedContainer {
                step,
                container: NesContainer::Unif,
            }),
        },
        Container::Headerless(_) => Ok(NesBaseForm::Headerless),
        Container::Other(media) => Err(NesPatchError::Load(LoadError::OtherMedia(media))),
    }
}

/// Apply one header-aware catalogue patch and reparse + re-resolve the patched
/// image through the NES D6 loader.
///
/// # Errors
/// Rejects base-form mismatches, SHA-256 mismatches, malformed patches, and
/// patched images that fail D6 Stage-1 reparsing or resolution.
pub fn apply_catalogue_patch(
    bytes: &[u8],
    patch_step: &NesCataloguePatch,
    explicit: &HardwareFields,
) -> Result<PatchedNes, NesPatchError> {
    apply_catalogue_patch_chain(bytes, std::slice::from_ref(patch_step), explicit)
}

/// Apply an ordered chain of header-aware catalogue patches, checking each
/// step's explicit base form and SHA-256 hash (trainer bytes included), then
/// reparse and re-resolve the final image through the NES D6 loader.
///
/// # Errors
/// Rejects base-form mismatches, placeholder or mismatched SHA-256 digests,
/// malformed patches, and final images that fail D6 Stage-1 reparsing or
/// cartridge resolution.
pub fn apply_catalogue_patch_chain(
    bytes: &[u8],
    patches: &[NesCataloguePatch],
    explicit: &HardwareFields,
) -> Result<PatchedNes, NesPatchError> {
    let initial_form = classify_base_form_step(bytes, 0)?;
    let base_sha256 = sha256(bytes);
    let mut current = bytes.to_vec();
    let mut patch_digests = Vec::with_capacity(patches.len());

    for (step, entry) in patches.iter().enumerate() {
        let actual_form = if step == 0 {
            initial_form
        } else {
            classify_base_form_step(&current, step)?
        };
        if entry.base_form != actual_form {
            return Err(NesPatchError::BaseFormMismatch {
                step,
                expected: entry.base_form,
                actual: actual_form,
            });
        }
        if entry.base_sha256 == [0; 32]
            || entry.patch_sha256 == Some([0; 32])
            || entry.result_sha256 == Some([0; 32])
        {
            return Err(NesPatchError::PlaceholderHash { step });
        }
        if patch::detect(&entry.bytes) != Some(entry.format) {
            return Err(NesPatchError::Patch {
                step,
                error: PatchError::WrongMagic,
            });
        }
        let next = patch::apply_verified_sha256(
            &current,
            &entry.bytes,
            entry.patch_sha256,
            entry.base_sha256,
            entry.result_sha256,
        )
        .map_err(|error| NesPatchError::Patch { step, error })?;
        patch_digests.push(sha256(&entry.bytes));
        current = next;
    }

    let result_sha256 = sha256(&current);
    let (
        payload_sha256,
        payload_sha1_digest,
        result_container,
        mapper,
        submapper,
        profile,
        has_trainer,
        provenance,
        conflicting_hints,
    ) = {
        let resolution = resolve(&current, explicit)?;
        let cart = match resolution.media {
            Load::Cartridge(cart) => cart,
            Load::Other(media) => return Err(NesPatchError::Load(LoadError::OtherMedia(media))),
        };
        (
            cart.payload_sha256,
            payload_sha1(&cart),
            cart.container,
            cart.board.mapper.value,
            cart.board.submapper.value,
            core_profile(&cart),
            !cart.trainer.is_empty(),
            resolution.provenance,
            resolution.conflicting_hints,
        )
    };
    Ok(PatchedNes {
        bytes: current,
        base_form: initial_form,
        base_sha256,
        patch_digests,
        result_sha256,
        payload_sha256,
        payload_sha1: payload_sha1_digest,
        result_container,
        mapper,
        submapper,
        core_profile: profile,
        has_trainer,
        provenance,
        conflicting_hints,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn battery_fixture() -> Vec<u8> {
        let mut bytes = vec![0; 16 + 16 * 1024];
        bytes[..4].copy_from_slice(b"NES\x1a");
        bytes[4] = 1;
        bytes[6] = 2;
        bytes[7] = 8;
        bytes[10] = 0x50;
        bytes[11] = 7;
        bytes
    }

    #[test]
    fn renamed_files_and_pathless_retry_share_byte_resolution_and_save_key() {
        let directory = tempfile::tempdir().unwrap();
        let europe = directory.path().join("Game (E).nes");
        let japan = directory.path().join("Game (J) (Vs).bin");
        let bytes = battery_fixture();
        std::fs::write(&europe, &bytes).unwrap();
        std::fs::rename(&europe, &japan).unwrap();
        let opened = std::fs::read(&japan).unwrap();
        let scan = resolve(&bytes, &HardwareFields::default()).unwrap();
        assert_eq!(scan, resolve(&opened, &HardwareFields::default()).unwrap());
        assert_eq!(scan.provenance, FamilyProvenance::Header);
        let choice = HardwareFields {
            timing: Some(Timing::Pal),
            ..HardwareFields::default()
        };
        let retry = resolve(&opened, &choice).unwrap();
        assert!(retry.conflicting_hints);
        let (Load::Cartridge(scan), Load::Cartridge(retry)) = (scan.media, retry.media) else {
            panic!("expected a cartridge on both paths");
        };
        assert_eq!(core_profile(&scan), Some(NesConsoleProfile::Nes001));
        assert_eq!(core_profile(&retry), Some(NesConsoleProfile::PalNes));
        assert_eq!(scan.battery_ram(), retry.battery_ram());
    }

    #[test]
    fn confirmed_raw_battery_round_trip_and_atomic_replacement() {
        let directory = tempfile::tempdir().unwrap();
        let bytes = battery_fixture();
        let Load::Cartridge(cart) = resolve(&bytes, &HardwareFields::default()).unwrap().media
        else {
            panic!("expected a cartridge");
        };
        let region = cart.battery_ram().unwrap();
        assert_eq!(
            read_battery(directory.path(), region, None).unwrap(),
            region.fresh()
        );
        let expected = vec![0x51; region.key().bytes];
        write_battery(directory.path(), region.confirmed(&expected).unwrap()).unwrap();
        let replacement = vec![0x82; region.key().bytes];
        write_battery(directory.path(), region.confirmed(&replacement).unwrap()).unwrap();
        let checksum = save::save_checksum(&replacement);
        assert_eq!(
            &*read_battery(directory.path(), region, Some(checksum)).unwrap(),
            replacement.as_slice()
        );
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
        std::fs::write(battery_path(directory.path(), region), [1]).unwrap();
        assert!(matches!(
            read_battery(directory.path(), region, None),
            Err(BatteryError::Invalid(SaveError::Length { .. }))
        ));
    }

    fn ips_patch(offset: usize, data: &[u8]) -> Vec<u8> {
        let mut out = b"PATCH".to_vec();
        let off = u32::try_from(offset).unwrap().to_be_bytes();
        out.extend_from_slice(&off[1..4]);
        out.extend_from_slice(&u16::try_from(data.len()).unwrap().to_be_bytes());
        out.extend_from_slice(data);
        out.extend_from_slice(b"EOF");
        out
    }

    fn bps_varint(mut value: u64, out: &mut Vec<u8>) {
        loop {
            let low = u8::try_from(value & 0x7f).unwrap();
            value >>= 7;
            if value == 0 {
                out.push(0x80 | low);
                return;
            }
            out.push(low);
            value -= 1;
        }
    }

    fn bps_patch(source: &[u8], target: &[u8]) -> Vec<u8> {
        let mut out = b"BPS1".to_vec();
        bps_varint(u64::try_from(source.len()).unwrap(), &mut out);
        bps_varint(u64::try_from(target.len()).unwrap(), &mut out);
        bps_varint(0, &mut out);
        let action = (u64::try_from(target.len() - 1).unwrap() << 2) | 1;
        bps_varint(action, &mut out);
        out.extend_from_slice(target);
        out.extend_from_slice(&crc32fast::hash(source).to_le_bytes());
        out.extend_from_slice(&crc32fast::hash(target).to_le_bytes());
        let patch_crc = crc32fast::hash(&out);
        out.extend_from_slice(&patch_crc.to_le_bytes());
        out
    }

    fn headered_trainer_fixture() -> Vec<u8> {
        // Mapper 2 (UxROM) NES 2.0 with 32 KiB PRG, 8 KiB CHR-RAM, 8 KiB PRG-RAM, and 512-byte trainer.
        let mut bytes = vec![0; 16 + 512 + 32 * 1024];
        bytes[..4].copy_from_slice(b"NES\x1a");
        bytes[4] = 2; // 32 KiB PRG
        bytes[6] = (2 << 4) | 0x04; // Mapper 2 + trainer flag
        bytes[7] = 0x08; // NES 2.0
        bytes[10] = 0x07; // 8 KiB volatile PRG-RAM (required for trainer)
        bytes[11] = 0x07; // 8 KiB CHR-RAM
        bytes[16..16 + 512].fill(0x5a);
        bytes[16 + 512..].fill(0xea);
        bytes
    }

    #[test]
    fn header_aware_patch_rejects_mismatched_base_form_in_both_directions() {
        let headered = battery_fixture();
        let headerless = headered[16..].to_vec();

        // Headerless patch offered against a headered image must fail with BaseFormMismatch.
        let headerless_patch = NesCataloguePatch {
            format: PatchFormat::Ips,
            bytes: ips_patch(0, &[0x42]),
            base_form: NesBaseForm::Headerless,
            base_sha256: sha256(&headerless),
            patch_sha256: None,
            result_sha256: None,
        };
        assert_eq!(
            apply_catalogue_patch(&headered, &headerless_patch, &HardwareFields::default()),
            Err(NesPatchError::BaseFormMismatch {
                step: 0,
                expected: NesBaseForm::Headerless,
                actual: NesBaseForm::Headered,
            })
        );

        // Headered patch offered against a headerless image must fail with BaseFormMismatch.
        let headered_patch = NesCataloguePatch {
            format: PatchFormat::Ips,
            bytes: ips_patch(16, &[0x42]),
            base_form: NesBaseForm::Headered,
            base_sha256: sha256(&headered),
            patch_sha256: None,
            result_sha256: None,
        };
        assert_eq!(
            apply_catalogue_patch(&headerless, &headered_patch, &HardwareFields::default()),
            Err(NesPatchError::BaseFormMismatch {
                step: 0,
                expected: NesBaseForm::Headered,
                actual: NesBaseForm::Headerless,
            })
        );
    }

    #[test]
    fn headered_patch_applies_reparses_and_re_resolves_header_and_rom_changes() {
        let base = battery_fixture();
        // Patch both header byte 12 (NTSC -> PAL timing) and PRG offset 0 (file offset 16).
        let mut patch_bytes = b"PATCH".to_vec();
        patch_bytes.extend_from_slice(&[0x00, 0x00, 0x0c, 0x00, 0x01, 0x01]);
        patch_bytes.extend_from_slice(&[0x00, 0x00, 0x10, 0x00, 0x02, 0xca, 0xfe]);
        patch_bytes.extend_from_slice(b"EOF");

        let entry = NesCataloguePatch {
            format: PatchFormat::Ips,
            bytes: patch_bytes.clone(),
            base_form: NesBaseForm::Headered,
            base_sha256: sha256(&base),
            patch_sha256: Some(sha256(&patch_bytes)),
            result_sha256: None,
        };
        let patched = apply_catalogue_patch(&base, &entry, &HardwareFields::default()).unwrap();
        assert_eq!(patched.base_form, NesBaseForm::Headered);
        assert_eq!(patched.base_sha256, sha256(&base));
        assert_eq!(patched.patch_digests, vec![sha256(&patch_bytes)]);
        assert_eq!(patched.result_container, NesContainer::Nes2);
        assert_eq!(patched.core_profile, Some(NesConsoleProfile::PalNes));
        assert!(!patched.has_trainer);
        assert_ne!(patched.payload_sha256, sha256(&base[16..]));

        let Load::Cartridge(cart) = patched.resolve(&HardwareFields::default()).unwrap().media
        else {
            panic!("expected resolved patched cartridge");
        };
        assert_eq!(&cart.chips.prg[0][..2], &[0xca, 0xfe]);
        assert_eq!(cart.effective_timing.value, Timing::Pal);
    }

    #[test]
    fn trainer_bytes_are_included_in_base_hash_patched_and_reparsed() {
        let base = headered_trainer_fixture();
        // Patch byte 0 of the 512-byte trainer (offset 16) and byte 0 of PRG (offset 528).
        let mut patch_bytes = b"PATCH".to_vec();
        patch_bytes.extend_from_slice(&[0x00, 0x00, 0x10, 0x00, 0x01, 0x99]);
        patch_bytes.extend_from_slice(&[0x00, 0x02, 0x10, 0x00, 0x01, 0x77]);
        patch_bytes.extend_from_slice(b"EOF");

        let entry = NesCataloguePatch {
            format: PatchFormat::Ips,
            bytes: patch_bytes,
            base_form: NesBaseForm::Headered,
            base_sha256: sha256(&base),
            patch_sha256: None,
            result_sha256: None,
        };
        // A 1-byte change in the trainer must fail base SHA-256 verification.
        let mut altered_trainer = base.clone();
        altered_trainer[20] ^= 0x01;
        assert_eq!(
            apply_catalogue_patch(&altered_trainer, &entry, &HardwareFields::default()),
            Err(NesPatchError::Patch {
                step: 0,
                error: PatchError::Sha256Mismatch(patch::HashSubject::Base),
            })
        );
        // Headerless patch on trainer-bearing headered image is refused.
        let wrong_form = NesCataloguePatch {
            base_form: NesBaseForm::Headerless,
            ..entry.clone()
        };
        assert_eq!(
            apply_catalogue_patch(&base, &wrong_form, &HardwareFields::default()),
            Err(NesPatchError::BaseFormMismatch {
                step: 0,
                expected: NesBaseForm::Headerless,
                actual: NesBaseForm::Headered,
            })
        );

        let patched = apply_catalogue_patch(&base, &entry, &HardwareFields::default()).unwrap();
        assert!(patched.has_trainer);
        assert_eq!(patched.mapper, 2);
        let Load::Cartridge(cart) = patched.resolve(&HardwareFields::default()).unwrap().media
        else {
            panic!("expected resolved trainer cartridge");
        };
        assert_eq!(cart.trainer.len(), 512);
        assert_eq!(cart.trainer[0], 0x99);
        assert_eq!(cart.trainer[1], 0x5a);
        assert_eq!(cart.chips.prg[0][0], 0x77);
    }

    #[test]
    fn headerless_base_bps_patch_applies_and_re_enters_d6_stage_one() {
        let mut target = battery_fixture();
        target[16] = 0xde;
        target[17] = 0xad;
        let headerless_base = battery_fixture()[16..].to_vec();

        // Valid BPS patch taking the exact headerless base into a headered NES 2.0 image.
        let bps_bytes = bps_patch(&headerless_base, &target);
        let entry = NesCataloguePatch {
            format: PatchFormat::Bps,
            bytes: bps_bytes,
            base_form: NesBaseForm::Headerless,
            base_sha256: sha256(&headerless_base),
            patch_sha256: None,
            result_sha256: Some(sha256(&target)),
        };
        let patched =
            apply_catalogue_patch(&headerless_base, &entry, &HardwareFields::default()).unwrap();
        assert_eq!(patched.base_form, NesBaseForm::Headerless);
        assert_eq!(patched.result_container, NesContainer::Nes2);
        assert_eq!(patched.result_sha256, sha256(&target));
        let Load::Cartridge(cart) = patched.resolve(&HardwareFields::default()).unwrap().media
        else {
            panic!("expected resolved cartridge from headerless base patch");
        };
        assert_eq!(&cart.chips.prg[0][..2], &[0xde, 0xad]);

        // A headerless-to-headerless patch whose output has no verified headerless
        // catalogue row must fail cleanly at D6 Stage 1 (no heuristic guessing).
        let still_headerless = NesCataloguePatch {
            format: PatchFormat::Ips,
            bytes: ips_patch(0, &[0x55]),
            base_form: NesBaseForm::Headerless,
            base_sha256: sha256(&headerless_base),
            patch_sha256: None,
            result_sha256: None,
        };
        assert_eq!(
            apply_catalogue_patch(
                &headerless_base,
                &still_headerless,
                &HardwareFields::default()
            ),
            Err(NesPatchError::Load(LoadError::ForeignUnidentified))
        );
    }
}
