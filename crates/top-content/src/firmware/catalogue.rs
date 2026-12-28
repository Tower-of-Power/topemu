// SPDX-License-Identifier: MPL-2.0
//! Host-side firmware preflight (ADR-0091). Resolve whole board revisions
//! against measured files or packages before opening saves. Family adapters
//! retain paths, assemble the selected roles and own machine identities.
//! No names from a directory or archive take part in file selection.

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Path, PathBuf},
};

use sha1::{Digest, Sha1};

#[cfg(test)]
mod tests;

/// Stable family keys, already normalised by the family adapter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Target {
    pub machine: &'static str,
    pub model: &'static str,
    pub region: &'static str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Class {
    Stock,
    OpenReplacement,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Choice {
    /// Stock revisions in catalogue order.
    #[default]
    Automatic,
    Exact {
        class: Class,
        revision: &'static str,
    },
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Kind {
    File,
    Package,
}

/// Discovery identity, independent of the machine's guest-order digest.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Image {
    pub kind: Kind,
    pub bytes: u64,
    pub sha1: [u8; 20],
}

/// Only measurements can enter the inventory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Measured(Image);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageError {
    Empty,
    EmptyKey,
    DuplicateKey,
    TooLarge,
}

impl Measured {
    /// Measure a loose file or decoded archive member from [`super::images::visit`].
    #[must_use]
    pub fn file(bytes: &[u8]) -> Self {
        Self(Image {
            kind: Kind::File,
            bytes: bytes.len() as u64,
            sha1: Sha1::digest(bytes).into(),
        })
    }

    /// Measure one logical image using the canonical package framing in ADR-0091 §3.
    ///
    /// # Errors
    /// Rejects empty packages, empty or repeated keys and payload length overflow.
    pub fn package<'a>(
        members: impl IntoIterator<Item = (&'a str, &'a [u8])>,
    ) -> Result<Self, PackageError> {
        let mut sorted = BTreeMap::new();
        for (key, payload) in members {
            if key.is_empty() {
                return Err(PackageError::EmptyKey);
            }
            if sorted.insert(key, payload).is_some() {
                return Err(PackageError::DuplicateKey);
            }
        }
        if sorted.is_empty() {
            return Err(PackageError::Empty);
        }

        let mut hash = Sha1::new();
        hash.update(b"top-firmware-package-v1\0");
        let mut bytes = 0_u64;
        for (key, payload) in sorted {
            let len = payload.len() as u64;
            bytes = bytes.checked_add(len).ok_or(PackageError::TooLarge)?;
            hash.update((key.len() as u64).to_le_bytes());
            hash.update(key.as_bytes());
            hash.update(len.to_le_bytes());
            hash.update(payload);
        }
        Ok(Self(Image {
            kind: Kind::Package,
            bytes,
            sha1: hash.finalize().into(),
        }))
    }

    #[must_use]
    pub const fn image(self) -> Image {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Requirement {
    #[default]
    Required,
    Optional,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Role {
    pub key: &'static str,
    /// An internal program has a processor key and needs no bus mapping.
    pub processor: Option<&'static str>,
    pub requirement: Requirement,
    pub image: Image,
}

/// One compatible combination. List alternatives as separate rows.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Set {
    pub target: Target,
    pub revision: &'static str,
    pub class: Class,
    pub roles: Vec<Role>,
    /// Required for an all-optional stock row. Review must establish that
    /// this plan proves a start with no images for this exact target.
    pub without_firmware_plan: Option<&'static str>,
}

/// Discovered duplicates are immaterial. An assignment is a single explicit
/// user choice for a role and cannot be filled from the discovery pool.
#[derive(Debug, Default)]
pub struct Inventory {
    found: BTreeSet<Image>,
    assigned: BTreeMap<&'static str, Image>,
}

impl Inventory {
    /// Add verified loose files and ZIP members. Return the first address of
    /// each in [`super::images::visit`] order so the caller can reopen it.
    /// Recheck the measurement before use. Packages require a family importer.
    ///
    /// # Errors
    /// Reports failure to open the folder. The visitor skips unreadable files.
    pub fn scan(
        &mut self,
        folder: &Path,
        catalogue: &[Set],
    ) -> io::Result<BTreeMap<Image, PathBuf>> {
        let accepted: BTreeSet<_> = catalogue
            .iter()
            .flat_map(|row| &row.roles)
            .map(|role| role.image)
            .filter(|image| image.kind == Kind::File)
            .collect();
        let sizes: BTreeSet<_> = accepted.iter().map(|image| image.bytes).collect();
        let mut paths = BTreeMap::new();
        super::images::visit(
            folder,
            |len| sizes.contains(&len),
            |file| {
                let measured = Measured::file(file.bytes);
                if accepted.contains(&measured.image()) {
                    self.discover(measured);
                    paths
                        .entry(measured.image())
                        .or_insert_with(|| file.path.to_owned());
                }
            },
        )?;
        Ok(paths)
    }

    pub fn discover(&mut self, measured: Measured) {
        self.found.insert(measured.image());
    }

    /// Set or replace a single explicit user choice.
    pub fn assign(&mut self, role: &'static str, measured: Measured) {
        self.assigned.insert(role, measured.image());
    }

    fn contains(&self, role: &Role) -> bool {
        match self.assigned.get(role.key) {
            Some(image) => *image == role.image,
            None => self.found.contains(&role.image),
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct Resolved<'a> {
    pub set: &'a Set,
    /// Present roles in the board's declared order. Empty only with proof.
    pub present: Vec<&'a Role>,
}

/// Path-free facts for a single frontend diagnostic.
#[derive(Debug, Eq, PartialEq)]
pub struct Diagnostic {
    pub target: Target,
    pub choice: Choice,
    pub cause: Cause,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Cause {
    Unsupported,
    InvalidSet,
    UnknownRole(&'static str),
    Mismatch {
        role: &'static str,
        expected: Image,
        found: Image,
    },
    Missing {
        role: &'static str,
        expected: Image,
    },
    Conflict {
        role: &'static str,
        other_revision: &'static str,
    },
}

impl Set {
    fn choice(&self) -> Choice {
        Choice::Exact {
            class: self.class,
            revision: self.revision,
        }
    }

    fn valid(&self) -> bool {
        let mut keys = BTreeSet::new();
        let required = self
            .roles
            .iter()
            .any(|r| r.requirement == Requirement::Required);
        let allowed = match self.without_firmware_plan {
            None => required,
            Some(plan) => !required && self.class == Class::Stock && !plan.trim().is_empty(),
        };
        allowed
            && [self.target.machine, self.target.model, self.target.region]
                .iter()
                .all(|key| !key.trim().is_empty())
            && !self.revision.trim().is_empty()
            && !self.roles.is_empty()
            && self.roles.iter().all(|role| {
                !role.key.trim().is_empty()
                    && role.image.bytes != 0
                    && keys.insert(role.key)
                    && role.processor.is_none_or(|key| !key.trim().is_empty())
            })
    }

    fn check_assignments(&self, inventory: &Inventory) -> Result<(), Cause> {
        for (&key, &found) in &inventory.assigned {
            let Some(role) = self.roles.iter().find(|r| r.key == key) else {
                return Err(Cause::UnknownRole(key));
            };
            if role.image != found {
                return Err(Cause::Mismatch {
                    role: key,
                    expected: role.image,
                    found,
                });
            }
        }
        Ok(())
    }
}

/// A split set has evidence for every required role but only across revisions.
/// An ordinary partial set stays a missing-role error.
fn missing(set: &Set, rows: &[&Set], inventory: &Inventory) -> Option<Cause> {
    let mut absent = set
        .roles
        .iter()
        .filter(|role| role.requirement == Requirement::Required && !inventory.contains(role));
    let first = absent.next()?;
    let missing = Cause::Missing {
        role: first.key,
        expected: first.image,
    };
    let other = |role: &Role| {
        rows.iter().find(|row| {
            row.roles
                .iter()
                .any(|r| r.key == role.key && inventory.contains(r))
        })
    };
    if !set
        .roles
        .iter()
        .any(|r| r.requirement == Requirement::Required && inventory.contains(r))
        || absent.any(|role| other(role).is_none())
    {
        return Some(missing);
    }
    Some(other(first).map_or(missing, |row| Cause::Conflict {
        role: first.key,
        other_revision: row.revision,
    }))
}

/// Resolve one exact target. Neither directory order nor additional copies
/// of a file change the chosen revision or the reported failure.
///
/// # Errors
/// Returns a path-free diagnostic if the selection is unsupported, the
/// catalogue is invalid, or the inventory cannot satisfy a complete row.
pub fn resolve<'a>(
    catalogue: &'a [Set],
    target: Target,
    choice: Choice,
    inventory: &Inventory,
) -> Result<Resolved<'a>, Box<Diagnostic>> {
    let error = |choice, cause| {
        Box::new(Diagnostic {
            target,
            choice,
            cause,
        })
    };
    let rows: Vec<_> = catalogue
        .iter()
        .filter(|row| row.target == target)
        .filter(|row| match choice {
            Choice::Automatic => row.class == Class::Stock,
            Choice::Exact { .. } => row.choice() == choice,
        })
        .collect();
    let mut revisions = BTreeSet::new();
    for row in &rows {
        if !row.valid() || !revisions.insert(row.revision) {
            return Err(error(row.choice(), Cause::InvalidSet));
        }
    }

    let mut fallback = None;
    let mut failure = None;
    for &set in &rows {
        let cause = if let Err(cause) = set.check_assignments(inventory) {
            cause
        } else if let Some(cause) = missing(set, &rows, inventory) {
            cause
        } else {
            let present = set
                .roles
                .iter()
                .filter(|r| inventory.contains(r))
                .collect::<Vec<_>>();
            if !present.is_empty() {
                return Ok(Resolved { set, present });
            }
            if choice == Choice::Automatic {
                fallback.get_or_insert(Resolved { set, present });
                continue;
            }
            let role = &set.roles[0];
            Cause::Missing {
                role: role.key,
                expected: role.image,
            }
        };
        // A row accepting every assignment is more informative than a
        // different revision that rejected a perfectly valid user choice.
        let priority = match cause {
            Cause::Conflict { .. } => 3,
            Cause::Missing { .. } => 2,
            Cause::Mismatch { .. } => 1,
            _ => 0,
        };
        if failure.as_ref().is_none_or(|(best, _)| priority > *best) {
            failure = Some((priority, error(set.choice(), cause)));
        }
    }
    fallback.ok_or_else(|| {
        failure.map_or_else(
            || error(choice, Cause::Unsupported),
            |(_, diagnostic)| diagnostic,
        )
    })
}
