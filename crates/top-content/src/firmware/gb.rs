// SPDX-License-Identifier: MPL-2.0
//! Game Boy / Game Boy Color boot ROM firmware roles and digest inventory
//! (ADR-0025 §§1, 6.1; `firmware/gb-boot/README.md`).
//!
//! All eight hardware roles are identified strictly by exact stored length and
//! SHA-1 digest, independent of filename. No boot ROM bytes live in this crate.
//! Monochrome roles (`gb-dmg0`, `gb-dmg`, `gb-mgb`, `gb-sgb`, `gb-sgb2`) use
//! 256-byte images. Colour roles (`gb-cgb0`, `gb-cgb`, `gb-agb`) use the
//! conventional 2,304-byte dump format containing the unused 256-byte hole at
//! `$0100–$01FF`; packed 2,048-byte images are rejected rather than hashed as
//! conventional images. Never substitute one role's image for another.

use super::{open_image, read_image};
use sha1::{Digest, Sha1};
use std::path::Path;

/// Stored length of each monochrome Game Boy boot ROM (`$0000–$00FF`).
pub const MONO_BIOS_LEN: usize = 256;
/// Stored length of each colour Game Boy boot ROM (`$0000–$00FF`, unused
/// `$0100–$01FF` hole, `$0200–$08FF`).
pub const COLOR_BIOS_LEN: usize = 2304;

/// The eight Game Boy family boot-ROM firmware roles frozen by ADR-0025 §1.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Role {
    /// Early DMG (`DMG-CPU 0`).
    Dmg0,
    /// Mainline DMG (`DMG-CPU A/B/C`).
    Dmg,
    /// Game Boy Pocket (`CPU MGB`).
    Mgb,
    /// Super Game Boy (`SGB`).
    Sgb,
    /// Super Game Boy 2 (`SGB2`).
    Sgb2,
    /// Early Game Boy Color (`CPU CGB 0`).
    Cgb0,
    /// Mainline Game Boy Color (`CPU CGB A–E`).
    Cgb,
    /// Game Boy Advance running in GB compatibility mode (`AGB`).
    Agb,
}

impl Role {
    pub const ALL: [Self; 8] = [
        Self::Dmg0,
        Self::Dmg,
        Self::Mgb,
        Self::Sgb,
        Self::Sgb2,
        Self::Cgb0,
        Self::Cgb,
        Self::Agb,
    ];

    /// Stable role identifier from ADR-0025 §1 and `firmware/gb-boot/README.md`.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Dmg0 => "gb-dmg0",
            Self::Dmg => "gb-dmg",
            Self::Mgb => "gb-mgb",
            Self::Sgb => "gb-sgb",
            Self::Sgb2 => "gb-sgb2",
            Self::Cgb0 => "gb-cgb0",
            Self::Cgb => "gb-cgb",
            Self::Agb => "gb-agb",
        }
    }

    /// Parse a stable role identifier.
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|role| role.id() == id)
    }

    /// Whether this role uses the split 2,304-byte colour boot ROM layout.
    #[must_use]
    pub const fn is_color(self) -> bool {
        matches!(self, Self::Cgb0 | Self::Cgb | Self::Agb)
    }

    /// Exact stored byte length required for this role.
    #[must_use]
    pub const fn expected_len(self) -> usize {
        if self.is_color() {
            COLOR_BIOS_LEN
        } else {
            MONO_BIOS_LEN
        }
    }
}

/// Firmware provenance class kept distinct in identity and claim gating
/// (ADR-0025 §§5, 6.1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Class {
    /// User-supplied unmodified official image.
    Official,
    /// Project-authored reproducible RGBDS open boot ROM (`firmware/gb-boot`).
    Open,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Entry {
    pub role: Role,
    pub class: Class,
    pub len: usize,
    pub sha1: &'static str,
}

/// Official boot ROM SHA-1 catalogue (`firmware/gb-boot/README.md`).
/// Open boot ROM hashes are appended separately when `#793` and `#804` land.
pub const CATALOG: [Entry; 8] = [
    Entry {
        role: Role::Dmg0,
        class: Class::Official,
        len: MONO_BIOS_LEN,
        sha1: "8bd501e31921e9601788316dbd3ce9833a97bcbc",
    },
    Entry {
        role: Role::Dmg,
        class: Class::Official,
        len: MONO_BIOS_LEN,
        sha1: "4ed31ec6b0b175bb109c0eb5fd3d193da823339f",
    },
    Entry {
        role: Role::Mgb,
        class: Class::Official,
        len: MONO_BIOS_LEN,
        sha1: "4e68f9da03c310e84c523654b9026e51f26ce7f0",
    },
    Entry {
        role: Role::Sgb,
        class: Class::Official,
        len: MONO_BIOS_LEN,
        sha1: "aa2f50a77dfb4823da96ba99309085a3c6278515",
    },
    Entry {
        role: Role::Sgb2,
        class: Class::Official,
        len: MONO_BIOS_LEN,
        sha1: "93407ea10d2f30ab96a314d8eca44fe160aea734",
    },
    Entry {
        role: Role::Cgb0,
        class: Class::Official,
        len: COLOR_BIOS_LEN,
        sha1: "df5a0d2d49de38fbd31cc2aab8e62c8550e655c0",
    },
    Entry {
        role: Role::Cgb,
        class: Class::Official,
        len: COLOR_BIOS_LEN,
        sha1: "1293d68bf9643bc4f36954c1e80e38f39864528d",
    },
    Entry {
        role: Role::Agb,
        class: Class::Official,
        len: COLOR_BIOS_LEN,
        sha1: "fa5287e24b0fa533b3b5ef2b28a81245346c1a0f",
    },
];

#[derive(Debug, Eq, PartialEq)]
pub enum Cause {
    Missing,
    WrongLength { expected: usize, found: usize },
    Unknown(String),
    WrongRole(Entry),
}

#[derive(Debug, Eq, PartialEq)]
pub struct Diagnostic {
    pub role: Role,
    pub cause: Cause,
}

impl Diagnostic {
    /// Expected official SHA-1 digests for `self.role`.
    #[must_use]
    pub fn expected(&self) -> Vec<&'static str> {
        CATALOG
            .iter()
            .filter(|entry| entry.role == self.role)
            .map(|entry| entry.sha1)
            .collect()
    }
}

fn identify_bytes(bytes: &[u8]) -> Result<Entry, Cause> {
    if bytes.len() != MONO_BIOS_LEN && bytes.len() != COLOR_BIOS_LEN {
        return Err(Cause::WrongLength {
            expected: MONO_BIOS_LEN,
            found: bytes.len(),
        });
    }
    let digest = format!("{:x}", Sha1::digest(bytes));
    CATALOG
        .into_iter()
        .find(|entry| entry.len == bytes.len() && entry.sha1 == digest)
        .ok_or(Cause::Unknown(digest))
}

/// Validate a supplied boot ROM payload for `role` strictly by length and
/// SHA-1 digest. Never substitutes another role or trusts a filename.
///
/// # Errors
/// Reports missing media, wrong byte length (including packed 2,048-byte
/// colour dumps), unknown digest, or a verified image belonging to another role.
pub fn resolve(role: Role, bytes: Option<&[u8]>) -> Result<Entry, Diagnostic> {
    let Some(bytes) = bytes else {
        return Err(Diagnostic {
            role,
            cause: Cause::Missing,
        });
    };
    let expected = role.expected_len();
    if bytes.len() != expected {
        return Err(Diagnostic {
            role,
            cause: Cause::WrongLength {
                expected,
                found: bytes.len(),
            },
        });
    }
    match identify_bytes(bytes) {
        Ok(entry) if entry.role == role => Ok(entry),
        Ok(entry) => Err(Diagnostic {
            role,
            cause: Cause::WrongRole(entry),
        }),
        Err(cause) => Err(Diagnostic { role, cause }),
    }
}

/// Inspect a candidate file on disk without reading past `COLOR_BIOS_LEN`.
///
/// # Errors
/// Reports filesystem failures. Wrong-size or unrecognized files return `Ok(None)`.
pub fn inspect(path: &Path) -> std::io::Result<Option<Entry>> {
    let file = open_image(path)?;
    let len = file.metadata()?.len();
    if len != MONO_BIOS_LEN as u64 && len != COLOR_BIOS_LEN as u64 {
        return Ok(None);
    }
    let bytes = read_image(file, len)?;
    Ok(identify_bytes(&bytes).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn catalog_covers_all_eight_roles_with_unique_official_sha1s() {
        assert_eq!(Role::ALL.len(), 8);
        assert_eq!(CATALOG.len(), 8);
        let mut seen_roles = HashSet::new();
        let mut seen_hashes = HashSet::new();
        for (role, entry) in Role::ALL.into_iter().zip(CATALOG) {
            assert_eq!(entry.role, role);
            assert_eq!(entry.class, Class::Official);
            assert_eq!(entry.len, role.expected_len());
            assert_eq!(entry.sha1.len(), 40);
            assert!(
                entry
                    .sha1
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            );
            assert_eq!(Role::parse(role.id()), Some(role));
            assert!(seen_roles.insert(role));
            assert!(seen_hashes.insert(entry.sha1));
        }
        assert_eq!(Role::parse("gb-unknown"), None);
    }

    #[test]
    fn resolve_enforces_exact_length_and_digest_never_packed_or_placeholder() {
        let missing = resolve(Role::Dmg, None).unwrap_err();
        assert_eq!(missing.cause, Cause::Missing);
        assert_eq!(missing.expected(), [CATALOG[1].sha1]);

        // Packed 2,048-byte colour image must be rejected, never accepted as 2,304 B.
        assert_eq!(
            resolve(Role::Cgb, Some(&[0u8; 2048])).unwrap_err().cause,
            Cause::WrongLength {
                expected: COLOR_BIOS_LEN,
                found: 2048,
            }
        );

        // Wrong-size monochrome image rejected.
        assert_eq!(
            resolve(Role::Dmg, Some(&[0u8; COLOR_BIOS_LEN]))
                .unwrap_err()
                .cause,
            Cause::WrongLength {
                expected: MONO_BIOS_LEN,
                found: COLOR_BIOS_LEN,
            }
        );

        // Right length, unrecognized bytes rejected with observed SHA-1.
        assert!(matches!(
            resolve(Role::Dmg0, Some(&[0u8; MONO_BIOS_LEN]))
                .unwrap_err()
                .cause,
            Cause::Unknown(ref sha1) if sha1.len() == 40
        ));
        assert!(matches!(
            resolve(Role::Agb, Some(&[0u8; COLOR_BIOS_LEN]))
                .unwrap_err()
                .cause,
            Cause::Unknown(ref sha1) if sha1.len() == 40
        ));
    }
}
