// SPDX-License-Identifier: MPL-2.0
//! Pocket firmware inventory. SYS §11 lists the raw payloads and aliases.
//! ADR-0019 fixes model selection and the explicit-only diagnostic revision.
use super::images;
use sha1::{Digest, Sha1};
use std::path::{Path, PathBuf};
pub use top_core::ngp::{BIOS_LEN, Model as Role};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Revision {
    MonoWorld,
    MonoEnglish,
    MonoBeta,
    ColorWorld,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Entry {
    pub role: Role,
    pub revision: Revision,
    pub sha1: &'static str,
}

/// In preference order. World En/Ja and Japan/Europe En/Ja are one image.
pub const CATALOG: [Entry; 4] = [
    Entry {
        role: Role::Ngp,
        revision: Revision::MonoWorld,
        sha1: "470781ddb614d4eca11e5a3d8a97be0e04314af6",
    },
    Entry {
        role: Role::Ngp,
        revision: Revision::MonoEnglish,
        sha1: "2f6429b68446536d8b03f35d02f1e98beb6460a0",
    },
    Entry {
        role: Role::Ngp,
        revision: Revision::MonoBeta,
        sha1: "50db9b1c267baf88a0d969dea4f72d92e46cdfaf",
    },
    Entry {
        role: Role::Ngpc,
        revision: Revision::ColorWorld,
        sha1: "edc13192054a59be49c6d55f83b70e2510968e86",
    },
];

#[derive(Debug, Eq, PartialEq)]
pub enum Cause {
    Missing,
    WrongLength(usize),
    Unknown(String),
    WrongRole(Entry),
    WrongRevision(Entry),
    DiagnosticOnly,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Diagnostic {
    pub role: Role,
    pub requested: Option<Revision>,
    pub cause: Cause,
}

impl Diagnostic {
    #[must_use]
    pub fn expected(&self) -> Vec<&'static str> {
        CATALOG
            .iter()
            .filter(|e| accepts(e, self.role, self.requested))
            .map(|e| e.sha1)
            .collect()
    }
}

fn accepts(entry: &Entry, role: Role, requested: Option<Revision>) -> bool {
    entry.role == role
        && requested.map_or(entry.revision != Revision::MonoBeta, |r| {
            r == entry.revision
        })
}

/// Select from a scanned inventory independently of path and traversal order.
/// # Errors
/// A named revision never silently falls back.
pub fn select(
    role: Role,
    requested: Option<Revision>,
    inventory: &[Entry],
) -> Result<Entry, Diagnostic> {
    CATALOG
        .into_iter()
        .find(|e| accepts(e, role, requested) && inventory.contains(e))
        .ok_or(Diagnostic {
            role,
            requested,
            cause: Cause::Missing,
        })
}

fn identify(size: usize, sha1: &str) -> Result<Entry, Cause> {
    if size != BIOS_LEN {
        return Err(Cause::WrongLength(size));
    }
    CATALOG
        .into_iter()
        .find(|e| e.sha1 == sha1)
        .ok_or_else(|| Cause::Unknown(sha1.into()))
}

fn check(entry: Entry, role: Role, requested: Option<Revision>) -> Result<Entry, Cause> {
    if entry.role != role {
        return Err(Cause::WrongRole(entry));
    }
    if requested.is_some_and(|r| r != entry.revision) {
        return Err(Cause::WrongRevision(entry));
    }
    if requested.is_none() && entry.revision == Revision::MonoBeta {
        return Err(Cause::DiagnosticOnly);
    }
    Ok(entry)
}

/// Revalidate the actual selected payload at launch, including explicit images.
/// # Errors
/// Reports the required role and the observed identity or length.
pub fn resolve(
    role: Role,
    requested: Option<Revision>,
    bytes: Option<&[u8]>,
) -> Result<Entry, Diagnostic> {
    let result = bytes
        .ok_or(Cause::Missing)
        .and_then(|b| {
            if b.len() != BIOS_LEN {
                return Err(Cause::WrongLength(b.len()));
            }
            identify(b.len(), &format!("{:x}", Sha1::digest(b)))
        })
        .and_then(|entry| check(entry, role, requested));
    result.map_err(|cause| Diagnostic {
        role,
        requested,
        cause,
    })
}

/// # Errors
/// Reports filesystem failures. Unrecognized or wrong-size images are skipped.
pub fn inspect(path: &Path) -> std::io::Result<Option<Entry>> {
    let file = images::open(path)?;
    if file.size() != BIOS_LEN as u64 {
        return Ok(None);
    }
    let bytes = images::read_exact(file, BIOS_LEN as u64)?;
    Ok(identify(bytes.len(), &format!("{:x}", Sha1::digest(&bytes))).ok())
}

/// The catalogued images of the BIOS folder and its ZIP archives, loose files
/// first ([`images::visit`]).
#[must_use]
pub fn scan(folder: &Path) -> Vec<(Entry, PathBuf)> {
    images::scan(
        folder,
        |len| len == BIOS_LEN as u64,
        |bytes| identify(bytes.len(), &format!("{:x}", Sha1::digest(bytes))).ok(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_roles_and_explicit_beta() {
        let [world, en, beta, color] = CATALOG;
        for row in CATALOG {
            assert_eq!(identify(BIOS_LEN, row.sha1), Ok(row));
            assert_eq!(check(row, row.role, Some(row.revision)), Ok(row));
        }
        assert_eq!(
            select(Role::Ngp, None, &[en, beta, world, world]),
            Ok(world)
        );
        assert_eq!(select(Role::Ngp, None, &[color, en]), Ok(en));
        assert!(select(Role::Ngp, None, &[beta, color]).is_err());
        assert_eq!(
            select(Role::Ngp, Some(beta.revision), &[world, beta]),
            Ok(beta)
        );
        assert_eq!(check(beta, Role::Ngp, None), Err(Cause::DiagnosticOnly));
        assert_eq!(check(color, Role::Ngp, None), Err(Cause::WrongRole(color)));
        assert_eq!(
            check(en, Role::Ngp, Some(world.revision)),
            Err(Cause::WrongRevision(en))
        );
        assert_eq!(select(Role::default(), None, &CATALOG), Ok(color));
    }
    #[test]
    fn no_filename_size_or_testboot_fallback() {
        let err = resolve(Role::Ngpc, None, None).unwrap_err();
        assert_eq!(err.expected(), [CATALOG[3].sha1]);
        assert_eq!(err.cause, Cause::Missing);
        assert_eq!(
            resolve(Role::Ngp, None, Some(&[1])).unwrap_err().cause,
            Cause::WrongLength(1)
        );
        assert!(matches!(
            resolve(Role::Ngp, None, Some(&vec![0; BIOS_LEN]))
                .unwrap_err()
                .cause,
            Cause::Unknown(_)
        ));
    }
}
