// SPDX-License-Identifier: MPL-2.0
//! Host-side firmware preflight (ADR-0091). Resolve whole board revisions
//! against measured files or packages before opening saves. Family adapters
//! retain paths, assemble the selected roles and own machine identities.
//! No names from a directory or archive take part in file selection.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, io,
    path::{Path, PathBuf},
};

use sha1::{Digest, Sha1};

use super::identity::Identity;
use crate::neogeo::qualify::hex_lower;

#[cfg(test)]
mod tests;

/// Stable family keys, already normalised by the family adapter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Target {
    pub machine: &'static str,
    pub model: &'static str,
    pub region: &'static str,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Class {
    Stock,
    OpenReplacement,
    /// Family-defined opt-in class, e.g. a prototype or third-party BIOS.
    ExplicitOnly(&'static str),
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

impl fmt::Display for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let package = match self.kind {
            Kind::File => "",
            Kind::Package => "package of ",
        };
        let (bytes, sha1) = (self.bytes, hex_lower(&self.sha1));
        write!(f, "{package}{bytes} bytes, SHA-1 {sha1}")
    }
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

    /// The measurement of an image that [`super::images::visit`] identified.
    #[must_use]
    pub const fn identified(identity: &Identity) -> Self {
        Self(Image {
            kind: Kind::File,
            bytes: identity.size,
            sha1: identity.sha1,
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
        if bytes == 0 {
            return Err(PackageError::Empty);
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

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Role {
    pub key: &'static str,
    /// An internal program has a processor key and needs no bus mapping.
    pub processor: Option<&'static str>,
    pub requirement: Requirement,
    /// Interchangeable images for this role in preference order.
    pub accepted: Vec<Image>,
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

pub(super) fn digest_bytes(hex: &str) -> [u8; 20] {
    std::array::from_fn(|i| {
        u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("a hexadecimal digest")
    })
}

impl Role {
    pub(super) fn required(slot: super::Slot, digest: &str) -> Self {
        Self {
            key: slot.key(),
            processor: None,
            requirement: Requirement::Required,
            accepted: vec![Image {
                kind: Kind::File,
                bytes: slot.size(),
                sha1: digest_bytes(digest),
            }],
        }
    }
}

impl Set {
    pub(super) fn stock(target: Target, revision: &'static str, roles: Vec<Role>) -> Self {
        Self {
            target,
            revision,
            class: Class::Stock,
            roles,
            without_firmware_plan: None,
        }
    }
}

/// Discovered duplicates are immaterial. An assignment is a single explicit
/// user choice for a role and cannot be filled from the discovery pool.
#[derive(Clone, Debug, Default)]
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
            .flat_map(|role| role.accepted.iter().copied())
            .filter(|image| image.kind == Kind::File)
            .collect();
        let sizes: BTreeSet<_> = accepted.iter().map(|image| image.bytes).collect();
        let mut paths = BTreeMap::new();
        super::images::visit(
            folder,
            |len| sizes.contains(&len),
            |file| {
                let measured = Measured::identified(&file.identity);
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

    fn select(&self, role: &Role) -> Option<Image> {
        match self.assigned.get(role.key) {
            Some(image) => role.accepted.contains(image).then_some(*image),
            None => role
                .accepted
                .iter()
                .copied()
                .find(|image| self.found.contains(image)),
        }
    }
}

/// Read the file or ZIP member that [`Inventory::scan`] found for `expected`
/// and measure it again, since it can change after the scan (ADR-0091 §2).
///
/// # Errors
/// Reports a missing or unreadable image, and `InvalidData` when the content
/// is no longer `expected`. No message has the path.
pub fn read_verified(path: &Path, expected: Image) -> io::Result<Vec<u8>> {
    let changed = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("A firmware file changed while it was read. Expected {expected}."),
        )
    };
    let file = super::images::open(path)?;
    if file.size() != expected.bytes {
        return Err(changed());
    }
    let bytes = super::images::read_exact(file, expected.bytes)?;
    if Measured::file(&bytes).image() != expected {
        return Err(changed());
    }
    Ok(bytes)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Matched<'a> {
    pub role: &'a Role,
    pub image: Image,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Resolved<'a> {
    pub set: &'a Set,
    /// Present roles in the board's declared order. Empty only with proof.
    pub present: Vec<Matched<'a>>,
}

/// Path-free facts for a single frontend diagnostic.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Diagnostic {
    pub target: Target,
    pub requested: Choice,
    /// Candidate being diagnosed, or the request itself if unsupported.
    pub choice: Choice,
    pub cause: Cause,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Cause {
    Unsupported,
    InvalidSet,
    UnknownRole(&'static str),
    Mismatch {
        role: &'static str,
        expected: Vec<Image>,
        found: Image,
    },
    Missing {
        role: &'static str,
        expected: Vec<Image>,
    },
    Conflict {
        role: &'static str,
        other: Choice,
    },
}

impl Diagnostic {
    /// The key of the part at fault, or of the machine when the cause is not
    /// one part.
    #[must_use]
    pub const fn key(&self) -> &'static str {
        match self.cause {
            Cause::UnknownRole(role)
            | Cause::Mismatch { role, .. }
            | Cause::Missing { role, .. }
            | Cause::Conflict { role, .. } => role,
            Cause::Unsupported | Cause::InvalidSet => self.target.machine,
        }
    }
}

impl fmt::Display for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Automatic => f.write_str("automatic revision"),
            Self::Exact { class, revision } => {
                write!(f, "revision {revision} (")?;
                match class {
                    Class::Stock => f.write_str("stock)"),
                    Class::OpenReplacement => f.write_str("open replacement)"),
                    Class::ExplicitOnly(key) => write!(f, "{key})"),
                }
            }
        }
    }
}

/// The technical detail of a failure, with the stable keys of the catalogue.
/// The words for a player belong to the frontend.
impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Target {
            machine,
            model,
            region,
        } = self.target;
        write!(
            f,
            "{machine} {model} ({region}) firmware, {}: ",
            self.choice
        )?;
        let expected = |images: &[Image]| {
            let images: Vec<_> = images.iter().map(Image::to_string).collect();
            images.join(" or ")
        };
        match &self.cause {
            Cause::Unsupported => f.write_str("unsupported selection"),
            Cause::InvalidSet => f.write_str("invalid catalogue entry"),
            Cause::UnknownRole(role) => write!(f, "unknown role {role}"),
            Cause::Mismatch {
                role,
                expected: images,
                found,
            } => write!(
                f,
                "wrong image for {role}: expected {}; found {found}",
                expected(images)
            ),
            Cause::Missing {
                role,
                expected: images,
            } => write!(f, "missing {role}: expected {}", expected(images)),
            Cause::Conflict { role, other } => {
                write!(f, "missing {role}, which is present only for {other}")
            }
        }
    }
}

impl std::error::Error for Diagnostic {}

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
            && !matches!(self.class, Class::ExplicitOnly(key) if key.trim().is_empty())
            && !self.revision.trim().is_empty()
            && !self.roles.is_empty()
            && self.roles.iter().all(|role| {
                !role.key.trim().is_empty()
                    && !role.accepted.is_empty()
                    && role.accepted.iter().all(|image| image.bytes != 0)
                    && keys.insert(role.key)
                    && role.processor.is_none_or(|key| !key.trim().is_empty())
            })
    }

    fn role(&self, key: &str) -> Option<&Role> {
        self.roles.iter().find(|role| role.key == key)
    }

    fn check_assignments(&self, inventory: &Inventory) -> Result<(), Cause> {
        // Check the board's roles first, in board order. An unknown key
        // sorting before a recognised role must not obscure a bad file.
        for role in &self.roles {
            if let Some(&found) = inventory.assigned.get(role.key)
                && !role.accepted.contains(&found)
            {
                return Err(Cause::Mismatch {
                    role: role.key,
                    expected: role.accepted.clone(),
                    found,
                });
            }
        }
        if let Some(&key) = inventory
            .assigned
            .keys()
            .find(|key| self.role(key).is_none())
        {
            return Err(Cause::UnknownRole(key));
        }
        Ok(())
    }
}

/// Look across the whole target for evidence, including revisions that
/// cannot be selected. A partial set consistent with one board is not split.
fn missing(set: &Set, rows: &[&Set], inventory: &Inventory) -> Option<Cause> {
    let required = || {
        set.roles
            .iter()
            .filter(|r| r.requirement == Requirement::Required)
    };
    let first = required().find(|role| inventory.select(role).is_none())?;
    let missing = Cause::Missing {
        role: first.key,
        expected: first.accepted.clone(),
    };
    let provider = |role: &Role| {
        rows.iter().find(|row| {
            row.role(role.key)
                .and_then(|r| inventory.select(r))
                .is_some()
        })
    };
    let Some(other) = provider(first) else {
        return Some(missing);
    };
    if !required().any(|r| inventory.select(r).is_some())
        || required().any(|r| provider(r).is_none())
        || rows.iter().any(|row| {
            required().all(|role| {
                row.role(role.key)
                    .is_some_and(|candidate| match inventory.select(role) {
                        Some(image) => candidate.accepted.contains(&image),
                        None => inventory.select(candidate).is_some(),
                    })
            })
        })
    {
        return Some(missing);
    }
    Some(Cause::Conflict {
        role: first.key,
        other: other.choice(),
    })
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
    let error = |candidate, cause| {
        Box::new(Diagnostic {
            target,
            requested: choice,
            choice: candidate,
            cause,
        })
    };
    let rows: Vec<_> = catalogue
        .iter()
        .filter(|row| row.target == target)
        .collect();
    let mut revisions = BTreeSet::new();
    for row in &rows {
        if !row.valid() || !revisions.insert((row.class, row.revision)) {
            return Err(error(row.choice(), Cause::InvalidSet));
        }
    }

    let mut fallback = None;
    let mut failure = None;
    for &set in rows.iter().filter(|row| match choice {
        Choice::Automatic => row.class == Class::Stock,
        Choice::Exact { .. } => row.choice() == choice,
    }) {
        let cause = if let Err(cause) = set.check_assignments(inventory) {
            cause
        } else if let Some(cause) = missing(set, &rows, inventory) {
            cause
        } else {
            let present = set
                .roles
                .iter()
                .filter_map(|role| inventory.select(role).map(|image| Matched { role, image }))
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
                expected: role.accepted.clone(),
            }
        };
        // A row accepting every assignment is more informative than a
        // different revision that rejected a perfectly valid user choice.
        let known = inventory
            .assigned
            .keys()
            .filter(|key| set.role(key).is_some())
            .count();
        let matched = set
            .roles
            .iter()
            .filter(|r| inventory.select(r).is_some())
            .count();
        let priority = match cause {
            Cause::Conflict { .. } => (3, matched),
            Cause::Missing { .. } => (2, matched),
            Cause::Mismatch { .. } => (1, known),
            _ => (0, known),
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
