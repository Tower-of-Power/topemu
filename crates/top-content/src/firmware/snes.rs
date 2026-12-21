// SPDX-License-Identifier: MPL-2.0
//! SNES / Super Famicom stock S-SMP IPL boot ROM and Super Game Boy SNES
//! program BIOS identities (`corpus/firmware/snes-inventory.toml`, ADR-0028 §7).
//!
//! Only digest and length metadata live here; never commit firmware bytes.
//! Ordinary Play uses the built-in open IPL by default. Supplying the verified
//! 64-byte Sony S-SMP IPL dump enables Stock IPL (required for Hardcore,
//! Ranked, and Verify claims). Super Game Boy (SGB1) and Super Game Boy 2
//! (SGB2) SNES program BIOS images are strictly hash-verified with no HLE
//! fallback.

use std::{
    fmt,
    io::{self, Read},
    path::{Path, PathBuf},
};

use sha1::{Digest, Sha1};
use sha2::Sha256;
use top_cart::snes::{
    SGB1_BIOS_BYTES, SGB1_BIOS_V10, SGB1_BIOS_V11, SGB1_BIOS_V12, SGB2_BIOS_BYTES, SGB2_BIOS_V10,
    STOCK_SGB_BIOSES, SgbBiosSpec, SgbModel,
};

use super::{Folder, Known, Slot};

/// Inventory role ID from `corpus/firmware/snes-inventory.toml`.
pub const STOCK_IPL_ID: &str = "snes-smp-ipl";
/// Exact stored byte length of the stock Sony S-SMP IPL ROM.
pub const STOCK_IPL_LEN: u64 = 64;
/// Verified SHA-1 digest of the canonical 64-byte S-SMP IPL ROM.
pub const STOCK_IPL_SHA1: &str = "97e352553e94242ae823547cd853eecda55c20f0";
/// Verified SHA-256 digest of the canonical 64-byte S-SMP IPL ROM.
pub const STOCK_IPL_SHA256: &str =
    "c95f88b299030d5afa55b1031e2b5ef2dff650c4b4e6bb6f8b1359436521278f";

/// Settings → BIOS slot key for the Super Game Boy (SGB1) SNES program BIOS.
pub const SGB1_BIOS_ID: &str = "snes-sgb-bios";
/// Settings → BIOS slot key for the Super Game Boy 2 (SGB2) SNES program BIOS.
pub const SGB2_BIOS_ID: &str = "snes-sgb2-bios";
/// Exact stored byte length of each stock Super Game Boy (SGB1) SNES program BIOS.
pub const SGB1_BIOS_LEN: u64 = SGB1_BIOS_BYTES as u64;
/// Exact stored byte length of the stock Super Game Boy 2 (SGB2) SNES program BIOS.
pub const SGB2_BIOS_LEN: u64 = SGB2_BIOS_BYTES as u64;

const STOCK_IPL: Known = Known {
    slot: Slot::SnesIpl,
    sha1: STOCK_IPL_SHA1,
    revision: "Sony S-SMP IPL boot ROM",
    cd: None,
};

fn hex_eq(hex: &str, bytes: &[u8]) -> bool {
    let raw = hex.as_bytes();
    if raw.len() != bytes.len() * 2 {
        return false;
    }
    let nibble = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    };
    bytes.iter().enumerate().all(|(idx, &byte)| {
        matches!(
            (nibble(raw[idx * 2]), nibble(raw[idx * 2 + 1])),
            (Some(hi), Some(lo)) if (hi << 4) | lo == byte
        )
    })
}

const SGB_CATALOG: [(&SgbBiosSpec, Known, u8); 4] = [
    (
        &SGB1_BIOS_V10,
        Known {
            slot: Slot::SgbBios,
            sha1: "6ed55c4368333b57f6a2f8bbd70ccd87ed48058e",
            revision: "Super Game Boy (Japan) (v1.0)",
            cd: None,
        },
        2,
    ),
    (
        &SGB1_BIOS_V11,
        Known {
            slot: Slot::SgbBios,
            sha1: "6380a5913ace3041a305fbaf822b5a8847fea7ed",
            revision: "Super Game Boy (Japan, USA) (v1.1)",
            cd: None,
        },
        1,
    ),
    (
        &SGB1_BIOS_V12,
        Known {
            slot: Slot::SgbBios,
            sha1: "973e10840db683cf3faf61bd443090786b3a9f04",
            revision: "Super Game Boy (World) (v1.2)",
            cd: None,
        },
        0,
    ),
    (
        &SGB2_BIOS_V10,
        Known {
            slot: Slot::Sgb2Bios,
            sha1: "e5b2922ca137051059e4269b236d07a22c07bc84",
            revision: "Super Game Boy 2 (Japan) (v1.0)",
            cd: None,
        },
        0,
    ),
];

const fn sha1_matches_hex(bytes: &[u8; 20], hex: &str) -> bool {
    let raw = hex.as_bytes();
    if raw.len() != 40 {
        return false;
    }
    let mut idx = 0;
    while idx < 20 {
        let hi = match raw[idx * 2] {
            b'0'..=b'9' => raw[idx * 2] - b'0',
            b'a'..=b'f' => raw[idx * 2] - b'a' + 10,
            _ => return false,
        };
        let lo = match raw[idx * 2 + 1] {
            b'0'..=b'9' => raw[idx * 2 + 1] - b'0',
            b'a'..=b'f' => raw[idx * 2 + 1] - b'a' + 10,
            _ => return false,
        };
        if (hi << 4) | lo != bytes[idx] {
            return false;
        }
        idx += 1;
    }
    true
}

const _: () = {
    assert!(STOCK_SGB_BIOSES.len() == SGB_CATALOG.len());
    let mut idx = 0;
    while idx < SGB_CATALOG.len() {
        let (spec, known, _) = SGB_CATALOG[idx];
        assert!(sha1_matches_hex(&spec.sha1, known.sha1));
        idx += 1;
    }
};

const fn sgb_spec_slot(model: SgbModel) -> Slot {
    match model {
        SgbModel::Sgb1 => Slot::SgbBios,
        SgbModel::Sgb2 => Slot::Sgb2Bios,
    }
}

fn find_sgb_entry(
    size: u64,
    sha1: &str,
    sha256: &str,
) -> Option<&'static (&'static SgbBiosSpec, Known, u8)> {
    SGB_CATALOG.iter().find(|(spec, _, _)| {
        spec.bytes as u64 == size && hex_eq(sha1, &spec.sha1) && hex_eq(sha256, &spec.sha256)
    })
}

/// Deterministic preference order for verified SGB1 SNES program BIOS revisions:
/// `v1.2` (`0`) > `v1.1` (`1`) > `v1.0` (`2`), and `v1.0` (`0`) for SGB2.
#[must_use]
pub fn sgb_program_rank(sha1: &str) -> u8 {
    SGB_CATALOG
        .iter()
        .find(|(spec, _, _)| hex_eq(sha1, &spec.sha1))
        .map_or(u8::MAX, |(_, _, rank)| *rank)
}

/// Look up the `snes-inventory.toml` role ID matching a verified SGB BIOS SHA-1.
#[must_use]
pub fn sgb_role_id_for_sha1(sha1: &str) -> Option<&'static str> {
    SGB_CATALOG
        .iter()
        .find(|(spec, _, _)| hex_eq(sha1, &spec.sha1))
        .map(|(spec, _, _)| spec.role_id)
}

pub(super) fn identify(size: u64, sha1: &str, sha256: &str) -> Option<Known> {
    if size == STOCK_IPL_LEN && sha1 == STOCK_IPL_SHA1 && sha256 == STOCK_IPL_SHA256 {
        return Some(STOCK_IPL);
    }
    find_sgb_entry(size, sha1, sha256).map(|(_, known, _)| *known)
}

/// Verified Super Game Boy or Super Game Boy 2 SNES program BIOS loaded from disk.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SgbProgramBios {
    pub role_id: &'static str,
    pub revision: &'static str,
    pub path: PathBuf,
    pub bytes: Vec<u8>,
}

/// Typed failure when resolving a strictly hash-verified SNES SGB program BIOS.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SgbProgramBiosError {
    Missing {
        model: SgbModel,
    },
    WrongSize {
        model: SgbModel,
        expected: u64,
        found: u64,
    },
    WrongModel {
        expected: SgbModel,
        found: SgbModel,
    },
    UnverifiedDigest {
        model: SgbModel,
        sha1: String,
    },
    Unreadable {
        path: PathBuf,
        message: String,
    },
}

impl fmt::Display for SgbProgramBiosError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let model_label = |model: SgbModel| match model {
            SgbModel::Sgb1 => "Super Game Boy (SGB) SNES program BIOS (snes-sgb-bios)",
            SgbModel::Sgb2 => "Super Game Boy 2 (SGB2) SNES program BIOS (snes-sgb2-bios)",
        };
        match self {
            Self::Missing { model } => {
                write!(
                    f,
                    "Missing {} ({} bytes required).",
                    model_label(*model),
                    model.expected_bios_bytes()
                )
            }
            Self::WrongSize {
                model,
                expected,
                found,
            } => write!(
                f,
                "Wrong size for {}: expected {expected} bytes, found {found} bytes.",
                model_label(*model)
            ),
            Self::WrongModel { expected, found } => write!(
                f,
                "Wrong model for {}: file is a {}.",
                model_label(*expected),
                model_label(*found)
            ),
            Self::UnverifiedDigest { model, sha1 } => write!(
                f,
                "Unverified {} (SHA-1 {sha1}). Choose a verified stock dump in Settings → BIOS.",
                model_label(*model)
            ),
            Self::Unreadable { path, message } => {
                write!(f, "Could not read {}: {message}", path.display())
            }
        }
    }
}

impl std::error::Error for SgbProgramBiosError {}

/// Resolve and verify the SNES-side SGB1 or SGB2 program BIOS image from an
/// explicit override path or the configured BIOS folder.
///
/// When `override_path` is `None` and multiple SGB1 revisions exist in `folder`,
/// `v1.2` is preferred over `v1.1` over `v1.0`. No unverified or HLE fallback exists.
///
/// # Errors
/// Returns a typed [`SgbProgramBiosError`] describing the exact failure.
pub fn resolve_sgb_program_bios(
    model: SgbModel,
    folder: &Folder,
    override_path: Option<&Path>,
) -> Result<SgbProgramBios, SgbProgramBiosError> {
    let slot = sgb_spec_slot(model);
    let other_model = match model {
        SgbModel::Sgb1 => SgbModel::Sgb2,
        SgbModel::Sgb2 => SgbModel::Sgb1,
    };
    let path = override_path
        .map(Path::to_owned)
        .or_else(|| folder.detected(slot).map(|dump| dump.path.clone()))
        .ok_or(SgbProgramBiosError::Missing { model })?;
    let file = super::open_image(&path).map_err(|error| SgbProgramBiosError::Unreadable {
        path: path.clone(),
        message: error.to_string(),
    })?;
    let meta = file
        .metadata()
        .map_err(|error| SgbProgramBiosError::Unreadable {
            path: path.clone(),
            message: error.to_string(),
        })?;
    if !meta.is_file() {
        return Err(SgbProgramBiosError::Unreadable {
            path,
            message: "Choose a regular file.".into(),
        });
    }
    let found = meta.len();
    let expected = slot.size();
    let other_expected = other_model.expected_bios_bytes() as u64;
    if found != expected && found != other_expected {
        return Err(SgbProgramBiosError::WrongSize {
            model,
            expected,
            found,
        });
    }
    let mut bytes = Vec::with_capacity(usize::try_from(found).unwrap_or(0));
    file.take(found + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| SgbProgramBiosError::Unreadable {
            path: path.clone(),
            message: error.to_string(),
        })?;
    let actual_len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if actual_len != found {
        return Err(SgbProgramBiosError::WrongSize {
            model,
            expected,
            found: actual_len,
        });
    }
    let sha1 = format!("{:x}", Sha1::digest(&bytes));
    let sha256 = format!("{:x}", Sha256::digest(&bytes));
    match find_sgb_entry(actual_len, &sha1, &sha256) {
        Some((spec, known, _)) if spec.model == model => Ok(SgbProgramBios {
            role_id: spec.role_id,
            revision: known.revision,
            path,
            bytes,
        }),
        Some((spec, _, _)) => Err(SgbProgramBiosError::WrongModel {
            expected: model,
            found: spec.model,
        }),
        None if actual_len != expected => Err(SgbProgramBiosError::WrongSize {
            model,
            expected,
            found: actual_len,
        }),
        None => Err(SgbProgramBiosError::UnverifiedDigest { model, sha1 }),
    }
}

/// Resolve and read the verified 64-byte SNES stock S-SMP IPL dump through the
/// firmware folder or an explicit file path.
///
/// # Errors
/// Reports missing, unreadable, wrong-sized, or unverified firmware.
pub fn stock_ipl(folder: &Folder, override_path: Option<&Path>) -> io::Result<[u8; 64]> {
    let path = folder
        .resolve(Slot::SnesIpl, override_path, None)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "SNES stock S-SMP IPL ROM (snes-smp-ipl) is not installed.",
            )
        })?;
    let bytes = Slot::SnesIpl.read(&path)?;
    <[u8; 64]>::try_from(bytes).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "SNES stock S-SMP IPL ROM must be exactly 64 bytes.",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firmware::Dump;

    fn hex(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len() * 2);
        for &byte in bytes {
            use std::fmt::Write as _;
            let _ = write!(out, "{byte:02x}");
        }
        out
    }

    #[test]
    fn snes_ipl_slot_checks_exact_length_and_both_digests() {
        assert_eq!(Slot::SnesIpl.key(), STOCK_IPL_ID);
        assert_eq!(Slot::SnesIpl.size(), STOCK_IPL_LEN);
        assert_eq!(
            identify(STOCK_IPL_LEN, STOCK_IPL_SHA1, STOCK_IPL_SHA256)
                .expect("verified stock IPL")
                .slot,
            Slot::SnesIpl
        );
        assert!(identify(63, STOCK_IPL_SHA1, STOCK_IPL_SHA256).is_none());
        assert!(identify(65, STOCK_IPL_SHA1, STOCK_IPL_SHA256).is_none());
        assert!(identify(64, STOCK_IPL_SHA1, "0".repeat(64).as_str()).is_none());
        assert!(identify(64, "0".repeat(40).as_str(), STOCK_IPL_SHA256).is_none());

        let empty = Folder::default();
        assert!(empty.resolve(Slot::SnesIpl, None, None).is_none());
        assert!(stock_ipl(&empty, None).is_err());

        let unverified = Dump::identify("spc700.rom".into(), &[0; 64], &[]);
        assert!(unverified.validate_slot(Slot::SnesIpl).is_err());
        let folder = Folder {
            dumps: vec![unverified],
        };
        assert!(folder.detected(Slot::SnesIpl).is_none());
        assert_eq!(folder.candidates(Slot::SnesIpl).count(), 0);
    }

    #[test]
    fn sgb_program_slots_identify_all_four_stock_hashes_and_rank_revisions() {
        assert_eq!(Slot::SgbBios.key(), SGB1_BIOS_ID);
        assert_eq!(Slot::SgbBios.size(), SGB1_BIOS_LEN);
        assert_eq!(Slot::Sgb2Bios.key(), SGB2_BIOS_ID);
        assert_eq!(Slot::Sgb2Bios.size(), SGB2_BIOS_LEN);

        for spec in &STOCK_SGB_BIOSES {
            let sha1 = hex(&spec.sha1);
            let sha256 = hex(&spec.sha256);
            let known = identify(spec.bytes as u64, &sha1, &sha256).expect("verified SGB BIOS");
            assert_eq!(known.slot, sgb_spec_slot(spec.model));
            assert_eq!(sgb_role_id_for_sha1(&sha1), Some(spec.role_id));
            assert!(identify(spec.bytes as u64 - 1, &sha1, &sha256).is_none());
            assert!(identify(spec.bytes as u64, &sha1, &"0".repeat(64)).is_none());
            assert!(identify(spec.bytes as u64, &"0".repeat(40), &sha256).is_none());
        }

        let v10_sha1 = hex(&SGB1_BIOS_V10.sha1);
        let v11_sha1 = hex(&SGB1_BIOS_V11.sha1);
        let v12_sha1 = hex(&SGB1_BIOS_V12.sha1);
        let sgb2_sha1 = hex(&SGB2_BIOS_V10.sha1);
        assert!(sgb_program_rank(&v12_sha1) < sgb_program_rank(&v11_sha1));
        assert!(sgb_program_rank(&v11_sha1) < sgb_program_rank(&v10_sha1));
        assert_eq!(sgb_program_rank(&sgb2_sha1), 0);

        // Verify Folder::detected picks v1.2 over v1.1 and v1.0 using forged metadata.
        let v10_dump = Dump {
            path: "a-v10.sfc".into(),
            size: SGB1_BIOS_LEN,
            sha1: v10_sha1.clone(),
            known: identify(SGB1_BIOS_LEN, &v10_sha1, &hex(&SGB1_BIOS_V10.sha256)),
            pac: None,
        };
        let v11_dump = Dump {
            path: "b-v11.sfc".into(),
            size: SGB1_BIOS_LEN,
            sha1: v11_sha1.clone(),
            known: identify(SGB1_BIOS_LEN, &v11_sha1, &hex(&SGB1_BIOS_V11.sha256)),
            pac: None,
        };
        let v12_dump = Dump {
            path: "c-v12.sfc".into(),
            size: SGB1_BIOS_LEN,
            sha1: v12_sha1.clone(),
            known: identify(SGB1_BIOS_LEN, &v12_sha1, &hex(&SGB1_BIOS_V12.sha256)),
            pac: None,
        };
        let sgb2_dump = Dump {
            path: "d-sgb2.sfc".into(),
            size: SGB2_BIOS_LEN,
            sha1: sgb2_sha1.clone(),
            known: identify(SGB2_BIOS_LEN, &sgb2_sha1, &hex(&SGB2_BIOS_V10.sha256)),
            pac: None,
        };
        assert!(sgb2_dump.validate_slot(Slot::SgbBios).is_err());
        assert!(v12_dump.validate_slot(Slot::Sgb2Bios).is_err());

        let folder = Folder {
            dumps: vec![v10_dump, v11_dump, v12_dump, sgb2_dump],
        };
        assert_eq!(
            folder.detected(Slot::SgbBios).map(|d| d.path.as_path()),
            Some(Path::new("c-v12.sfc"))
        );
        assert_eq!(
            folder.detected(Slot::Sgb2Bios).map(|d| d.path.as_path()),
            Some(Path::new("d-sgb2.sfc"))
        );

        let dir = tempfile::tempdir().unwrap();
        let bad_size = dir.path().join("short.sfc");
        std::fs::write(&bad_size, [0u8; 1024]).unwrap();
        assert_eq!(
            resolve_sgb_program_bios(SgbModel::Sgb1, &Folder::default(), Some(&bad_size)),
            Err(SgbProgramBiosError::WrongSize {
                model: SgbModel::Sgb1,
                expected: SGB1_BIOS_LEN,
                found: 1024,
            })
        );
        let unverified = dir.path().join("fake-sgb1.sfc");
        std::fs::write(&unverified, vec![0u8; SGB1_BIOS_BYTES]).unwrap();
        assert!(matches!(
            resolve_sgb_program_bios(SgbModel::Sgb1, &Folder::default(), Some(&unverified)),
            Err(SgbProgramBiosError::UnverifiedDigest {
                model: SgbModel::Sgb1,
                ..
            })
        ));
        assert_eq!(
            resolve_sgb_program_bios(SgbModel::Sgb1, &Folder::default(), None),
            Err(SgbProgramBiosError::Missing {
                model: SgbModel::Sgb1,
            })
        );
    }
}
