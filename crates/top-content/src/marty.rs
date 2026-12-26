// SPDX-License-Identifier: MPL-2.0
//! FM Towns media and title keys (ADR-0055, ADR-0066 §2.4 and §2.13).
//!
//! 1. The Towns loader checks for `IPL4` at byte 0 or 3 of the first sector.
//!    For CD this is LBA 0, for floppy cylinder 0, side 0, sector 1.
//!    `single-source (TOWNSROM)` \[1]. This identifies the format. A Towns
//!    program may require hardware that the Marty lacks.
//! 2. A disc contributes its canonical fingerprint and lead-out in frames.
//!    The first member must identify unambiguously. Later members may be
//!    data or audio without boot code, but never a competing system.
//! 3. Floppy images go through the shared reader. An explicitly attached
//!    data floppy needs no boot code and never changes the disc title key.
//!
//! # References
//!
//! 1. Free FM Towns Project, `ref: TOWNSROM@7c0aa28be7a75d632564dc356cc5672cc16e7f20`,
//!    `FMT_SYS/src/sys.asm:317-330,487-509,674-695`.

use std::{fmt::Write as _, path::PathBuf};

use crate::{
    ContentId, DiscError, DiscFamily, DiscIdentification, ErrorKind, Family, ImportOptions,
    MediumId, MediumScheme, Profile, StreamOptions, floppy::Floppy, identify_disc, stream_disc,
};

pub(crate) fn boot_sector(data: &[u8]) -> bool {
    data.starts_with(b"IPL4") || data.get(3..7) == Some(b"IPL4")
}

/// Evidence for listing a floppy alone. Never infer the system from a dump's
/// length, the container's name, or a marker elsewhere in the image.
#[must_use]
pub fn boot_floppy(floppy: &Floppy) -> bool {
    floppy.image.first_sector().is_some_and(boot_sector)
}

/// Whether the member at this zero-based position fits an automatic disc set.
#[must_use]
pub fn accepts_disc(index: usize, identification: DiscIdentification) -> bool {
    match identification {
        DiscIdentification::Identified(DiscFamily::Marty) => true,
        DiscIdentification::Unidentified | DiscIdentification::AudioOnly => index != 0,
        _ => false,
    }
}

/// A title's own media in playlist order, before attaching a data floppy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Title(ContentId);

impl Title {
    fn new(media: Vec<MediumId>) -> Self {
        let system = Family::Marty.system();
        let profile = Profile::from_key(system.info().key).expect("registered Marty profile");
        Self(ContentId { profile, media })
    }

    /// Identify an ordered disc set. No file name enters its identity.
    ///
    /// # Errors
    /// Refuses a read failure, missing or conflicting evidence, duplicate
    /// images or a set outside the shared playlist limit.
    pub fn discs(
        paths: &[PathBuf],
        options: &ImportOptions<'_>,
        streaming: &StreamOptions,
    ) -> Result<Self, DiscError> {
        if !(1..=99).contains(&paths.len()) {
            return Err(DiscError::new(
                ErrorKind::BoundExceeded,
                "Expected 1–99 discs",
            ));
        }
        let mut media: Vec<MediumId> = Vec::with_capacity(paths.len());
        for (index, path) in paths.iter().enumerate() {
            let disc = stream_disc(path, options, streaming)?;
            if !accepts_disc(index, identify_disc(Some(&disc))?.identification)
                || media.iter().any(|d| d.digest == disc.fingerprint())
            {
                return Err(DiscError::new(
                    ErrorKind::IdentityMismatch,
                    format!("Invalid Marty disc set member {}", index + 1),
                ));
            }
            media.push(MediumId {
                role: "disc".into(),
                scheme: MediumScheme::Fingerprint,
                digest: disc.fingerprint(),
                size: u64::from(disc.toc().lead_out()),
            });
        }
        Ok(Self::new(media))
    }

    /// A floppy title is identified by the first disk of its container.
    #[must_use]
    pub fn floppy(first: &Floppy) -> Option<Self> {
        boot_floppy(first).then(|| Self::new(vec![first.medium.clone()]))
    }

    /// The settings key. A single medium keeps its own digest.
    #[must_use]
    pub fn key(&self) -> String {
        if let [medium] = self.0.media.as_slice() {
            let mut key = format!("marty-{}-", medium.role);
            for byte in medium.digest {
                write!(key, "{byte:02x}").expect("writing to a string");
            }
            key
        } else {
            self.0.set_key(Family::Marty.key())
        }
    }

    /// All discs and the disk currently in the single floppy drive. A disk
    /// supplied with a floppy title replaces the one it started with.
    #[must_use]
    pub fn content(&self, floppy: Option<&Floppy>) -> ContentId {
        let mut content = self.0.clone();
        if let Some(floppy) = floppy {
            content.media.retain(|medium| medium.role == "disc");
            content.media.push(floppy.medium.clone());
        }
        content
    }
}

/// Inspect a loose floppy through the shared image reader. Bound the work
/// of a library scan even when a hard disk image is named `.img`.
///
/// # Errors
/// Reports an unreadable file.
pub fn floppy_title(path: &std::path::Path) -> std::io::Result<Option<Title>> {
    use std::io::Read as _;

    const LIMIT: u64 = 16 * 1024 * 1024;
    let file = std::fs::File::open(path)?;
    if file.metadata()?.len() > LIMIT {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Ok(None);
    }
    let expected = crate::floppy::has_floppy_extension(path);
    Ok(crate::floppy::read_floppies(&bytes, expected)
        .ok()
        .and_then(|disks| disks.first().and_then(Title::floppy)))
}
