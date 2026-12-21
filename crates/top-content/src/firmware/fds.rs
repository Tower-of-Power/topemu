// SPDX-License-Identifier: MPL-2.0
//! Famicom Disk System (`HVC-023` / `RP2C33`) BIOS ROM identity and typed
//! firmware preflight (`ADR-0029` §1.4, `S-NES-FDS` §5).
//!
//! Only digest and length metadata live here; never commit firmware bytes.
//! Every FDS session requires a verified 8,192-byte BIOS ROM in `Slot::FdsBios`
//! (key `"fds-bios"`). High-level BIOS emulation is prohibited.

use std::{
    fmt::{self, Write},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

use super::{Folder, Known, Slot};

pub use top_cart::nes::fds::{FDS_BIOS_LEN, FDS_BIOS_SHA256, FdsLoadError};

/// Firmware slot key for the Famicom Disk System BIOS (`ADR-0029` §1.4).
pub const FDS_BIOS_ID: &str = "fds-bios";
/// Exact stored byte length of the FDS BIOS ROM (`8,192` bytes).
pub const FDS_BIOS_SIZE: u64 = 0x2000;
/// Verified SHA-1 digest of the retail `RP2C33A-01A` (`HVC-023`) BIOS ROM.
pub const FDS_BIOS_SHA1: &str = "57fe1bdee955bb48d357e463ccbf129496930b62";

const _: () = assert!(FDS_BIOS_LEN == 0x2000);

const FDS_BIOS: Known = Known {
    slot: Slot::FdsBios,
    sha1: FDS_BIOS_SHA1,
    revision: "RP2C33A-01A",
    cd: None,
};

pub(super) fn identify(size: u64, sha256: [u8; 32]) -> Option<Known> {
    (size == FDS_BIOS_SIZE && sha256 == FDS_BIOS_SHA256).then_some(FDS_BIOS)
}

/// Verified 8,192-byte Famicom Disk System BIOS loaded from `Slot::FdsBios`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedFdsBios {
    pub path: PathBuf,
    pub bytes: [u8; FDS_BIOS_LEN],
    pub sha256: [u8; 32],
    pub sha256_hex: String,
}

/// Typed Famicom Disk System BIOS preflight diagnostics pointing to
/// Settings → BIOS, carrying `#855`'s exact [`FdsLoadError`] classification
/// alongside file context.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FdsFirmwareError {
    Missing {
        cause: FdsLoadError,
    },
    WrongSize {
        path: PathBuf,
        found: u64,
        cause: FdsLoadError,
    },
    UnverifiedHash {
        path: PathBuf,
        sha256: String,
        cause: FdsLoadError,
    },
    Unreadable {
        path: PathBuf,
        message: String,
    },
}

impl FdsFirmwareError {
    /// Underlying core [`FdsLoadError`] when preflight failed on absence,
    /// wrong length, or unverified SHA-256 digest.
    #[must_use]
    pub const fn load_error(&self) -> Option<FdsLoadError> {
        match self {
            Self::Missing { cause }
            | Self::WrongSize { cause, .. }
            | Self::UnverifiedHash { cause, .. } => Some(*cause),
            Self::Unreadable { .. } => None,
        }
    }
}

impl fmt::Display for FdsFirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing { cause } => write!(
                f,
                "{cause}. Choose the verified 8,192-byte image in Settings → BIOS."
            ),
            Self::WrongSize { path, found, cause } => write!(
                f,
                "{} is {found} bytes ({cause}). Choose the matching 8,192-byte image in Settings → BIOS.",
                path.display()
            ),
            Self::UnverifiedHash {
                path,
                sha256,
                cause,
            } => write!(
                f,
                "{} (SHA-256 {sha256}): {cause}. Choose a verified image in Settings → BIOS.",
                path.display()
            ),
            Self::Unreadable { path, message } => write!(
                f,
                "Could not read Famicom Disk System BIOS {}: {message}. Check the file in Settings → BIOS.",
                path.display()
            ),
        }
    }
}

impl std::error::Error for FdsFirmwareError {}

/// Resolve and verify the 8,192-byte retail FDS BIOS ROM from an explicit
/// override path or the BIOS folder (`Slot::FdsBios`), verifying against
/// [`FDS_BIOS_SHA256`].
///
/// # Errors
/// Returns [`FdsFirmwareError`] if the image is absent, unreadable, wrong
/// length, or does not match [`FDS_BIOS_SHA256`].
pub fn resolve_fds_bios(
    explicit: Option<&Path>,
    bios_dir: &Path,
) -> Result<ResolvedFdsBios, FdsFirmwareError> {
    resolve_fds_bios_with_expected(explicit, bios_dir, FDS_BIOS_SHA256)
}

/// Resolve and verify an 8,192-byte FDS BIOS ROM against an explicit expected
/// SHA-256 digest. Production launches use [`resolve_fds_bios`].
///
/// # Errors
/// Returns [`FdsFirmwareError`] if the image is absent, unreadable, wrong
/// length, or does not match `expected_sha256`.
pub fn resolve_fds_bios_with_expected(
    explicit: Option<&Path>,
    bios_dir: &Path,
    expected_sha256: [u8; 32],
) -> Result<ResolvedFdsBios, FdsFirmwareError> {
    if let Some(path) = explicit {
        return load_verified_bios_file(path, expected_sha256);
    }
    let detected = if expected_sha256 == FDS_BIOS_SHA256 {
        Folder::scan(bios_dir)
            .ok()
            .and_then(|folder| folder.detected(Slot::FdsBios).map(|dump| dump.path.clone()))
    } else {
        scan_folder_for_sha256(bios_dir, expected_sha256)
    };
    match detected {
        Some(path) => load_verified_bios_file(&path, expected_sha256),
        None => Err(FdsFirmwareError::Missing {
            cause: FdsLoadError::MissingBios,
        }),
    }
}

fn scan_folder_for_sha256(bios_dir: &Path, expected_sha256: [u8; 32]) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = fs::read_dir(bios_dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    candidates.sort_unstable();
    candidates
        .into_iter()
        .find(|path| load_verified_bios_file(path, expected_sha256).is_ok())
}

fn load_verified_bios_file(
    path: &Path,
    expected_sha256: [u8; 32],
) -> Result<ResolvedFdsBios, FdsFirmwareError> {
    let (bytes, file_len) =
        read_bios_bytes(path).map_err(|error| FdsFirmwareError::Unreadable {
            path: path.to_path_buf(),
            message: error.to_string(),
        })?;
    if file_len != FDS_BIOS_SIZE || bytes.len() != FDS_BIOS_LEN {
        return Err(FdsFirmwareError::WrongSize {
            path: path.to_path_buf(),
            found: file_len,
            cause: FdsLoadError::BiosSize,
        });
    }
    let mut fixed = [0u8; FDS_BIOS_LEN];
    fixed.copy_from_slice(&bytes);
    let digest = Sha256::digest(fixed);
    let sha256: [u8; 32] = digest.into();
    let sha256_hex = sha256.iter().fold(String::with_capacity(64), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    });
    if sha256 != expected_sha256 {
        return Err(FdsFirmwareError::UnverifiedHash {
            path: path.to_path_buf(),
            sha256: sha256_hex,
            cause: FdsLoadError::UnverifiedBios,
        });
    }
    Ok(ResolvedFdsBios {
        path: path.to_path_buf(),
        bytes: fixed,
        sha256,
        sha256_hex,
    })
}

fn read_bios_bytes(path: &Path) -> io::Result<(Vec<u8>, u64)> {
    let file = fs::File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::other("Choose a regular file."));
    }
    let file_len = meta.len();
    let cap = FDS_BIOS_SIZE.saturating_add(1);
    let mut bytes = Vec::with_capacity(FDS_BIOS_LEN);
    file.take(cap).read_to_end(&mut bytes)?;
    Ok((bytes, file_len))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firmware::{Dump, Folder};

    #[test]
    fn fds_bios_slot_checks_exact_length_and_sha256() {
        assert_eq!(Slot::FdsBios.key(), FDS_BIOS_ID);
        assert_eq!(Slot::FdsBios.size(), FDS_BIOS_SIZE);
        assert_eq!(
            identify(FDS_BIOS_SIZE, FDS_BIOS_SHA256)
                .expect("verified RP2C33A-01A BIOS")
                .slot,
            Slot::FdsBios
        );
        assert!(identify(FDS_BIOS_SIZE - 1, FDS_BIOS_SHA256).is_none());
        assert!(identify(FDS_BIOS_SIZE + 1, FDS_BIOS_SHA256).is_none());
        assert!(identify(FDS_BIOS_SIZE, [0u8; 32]).is_none());

        let empty = Folder::default();
        assert!(empty.resolve(Slot::FdsBios, None, None).is_none());

        let unverified = Dump::identify("disksys.rom".into(), &[0; FDS_BIOS_LEN], &[]);
        assert!(unverified.validate_slot(Slot::FdsBios).is_err());
        let folder = Folder {
            dumps: vec![unverified],
        };
        assert!(folder.detected(Slot::FdsBios).is_none());
        assert_eq!(folder.candidates(Slot::FdsBios).count(), 0);
    }

    #[test]
    fn resolve_fds_bios_reports_typed_missing_wrong_size_and_unverified_errors() {
        let dir = tempfile::tempdir().unwrap();

        // Missing BIOS when folder is empty.
        let missing = resolve_fds_bios(None, dir.path()).unwrap_err();
        assert_eq!(missing.load_error(), Some(FdsLoadError::MissingBios));
        assert!(matches!(missing, FdsFirmwareError::Missing { .. }));

        // Wrong-size explicit BIOS reports BiosSize with actual byte count.
        let short_path = dir.path().join("short.rom");
        fs::write(&short_path, [0x55u8; 4096]).unwrap();
        let wrong_size = resolve_fds_bios(Some(&short_path), dir.path()).unwrap_err();
        assert_eq!(wrong_size.load_error(), Some(FdsLoadError::BiosSize));
        assert!(matches!(
            wrong_size,
            FdsFirmwareError::WrongSize { found: 4096, .. }
        ));

        // 8,192-byte unverified BIOS reports UnverifiedBios.
        let bad_path = dir.path().join("unverified.rom");
        let synthetic = [0x42u8; FDS_BIOS_LEN];
        fs::write(&bad_path, synthetic).unwrap();
        let unverified = resolve_fds_bios(Some(&bad_path), dir.path()).unwrap_err();
        assert_eq!(unverified.load_error(), Some(FdsLoadError::UnverifiedBios));
        assert!(matches!(
            unverified,
            FdsFirmwareError::UnverifiedHash { .. }
        ));

        // Folder scan ignores unverified 8,192-byte files (e.g. SMS BIOS) and stays Missing.
        let ignored = resolve_fds_bios(None, dir.path()).unwrap_err();
        assert_eq!(ignored.load_error(), Some(FdsLoadError::MissingBios));

        // Matching expected SHA-256 resolves cleanly both explicitly and via folder scan.
        let synthetic_sha256: [u8; 32] = Sha256::digest(synthetic).into();
        let ok_explicit =
            resolve_fds_bios_with_expected(Some(&bad_path), dir.path(), synthetic_sha256).unwrap();
        assert_eq!(ok_explicit.sha256, synthetic_sha256);
        assert_eq!(ok_explicit.bytes.len(), FDS_BIOS_LEN);
        let ok_folder = resolve_fds_bios_with_expected(None, dir.path(), synthetic_sha256).unwrap();
        assert_eq!(ok_folder.path, bad_path);
    }
}
