// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 firmware inventory: the Supercharger BIOS (cartridge
//! specification note 12 and ADR-0020, "Resolution and firmware").
//!
//! The BIOS is 2,048 bytes and is identified by SHA-1 alone. Size, file name
//! and archive name never identify it. The role is region matched: an NTSC
//! console takes the NTSC image. No PAL digest is verified yet (U-1446), so a
//! PAL or SECAM console reports the firmware as unqualified rather than
//! accepting an image it cannot check.
use super::images;
use sha1::{Digest, Sha1};
use std::path::{Path, PathBuf};
use top_core::a2600::VideoStandard;

pub const BIOS_LEN: usize = 2048;

/// The region a console's BIOS is matched to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Region {
    Ntsc,
    Pal,
}

impl Region {
    /// PAL and SECAM consoles share the PAL BIOS. The core refuses PAL-M.
    #[must_use]
    pub const fn of(standard: VideoStandard) -> Self {
        match standard {
            VideoStandard::Ntsc | VideoStandard::PalM => Self::Ntsc,
            VideoStandard::Pal | VideoStandard::Secam => Self::Pal,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Entry {
    pub region: Region,
    pub sha1: &'static str,
}

/// Verified images. The NTSC digest is the one the MAME software lists.
pub const CATALOG: [Entry; 1] = [Entry {
    region: Region::Ntsc,
    sha1: "cd9d030a59f5bdcc88f1f80a6cc9fc2cd932f7db",
}];

#[derive(Debug, Eq, PartialEq)]
pub enum Cause {
    Missing,
    WrongLength(usize),
    Unknown(String),
    /// A catalogued image for the other region.
    WrongRegion(Entry),
    /// The console's region has no verified digest (U-1446).
    Unqualified,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Diagnostic {
    pub region: Region,
    pub cause: Cause,
}

impl Diagnostic {
    /// The digests that would have been accepted.
    #[must_use]
    pub fn expected(&self) -> Vec<&'static str> {
        CATALOG
            .iter()
            .filter(|entry| entry.region == self.region)
            .map(|entry| entry.sha1)
            .collect()
    }
}

fn identify(bytes: &[u8]) -> Result<Entry, Cause> {
    if bytes.len() != BIOS_LEN {
        return Err(Cause::WrongLength(bytes.len()));
    }
    identify_digest(format!("{:x}", Sha1::digest(bytes)))
}

/// Identify an image of [`BIOS_LEN`] bytes.
fn identify_digest(digest: String) -> Result<Entry, Cause> {
    CATALOG
        .into_iter()
        .find(|entry| entry.sha1 == digest)
        .ok_or(Cause::Unknown(digest))
}

/// Check the actual bytes chosen for `region` before a session is installed.
///
/// # Errors
/// Reports the region's expected digest and what was observed: a missing
/// image, a wrong length, an unknown digest, an image of the other region, or
/// a region with no verified digest.
pub fn resolve(region: Region, bytes: Option<&[u8]>) -> Result<Entry, Diagnostic> {
    let cause = match bytes.map(identify) {
        None => Cause::Missing,
        Some(Err(cause)) => cause,
        Some(Ok(entry)) if entry.region != region => Cause::WrongRegion(entry),
        Some(Ok(entry)) => return Ok(entry),
    };
    // A region with no catalogued digest cannot accept anything.
    let cause = match cause {
        Cause::Unknown(_) | Cause::Missing if !CATALOG.iter().any(|e| e.region == region) => {
            Cause::Unqualified
        }
        other => other,
    };
    Err(Diagnostic { region, cause })
}

/// Identify a file without reading more than the BIOS length.
///
/// # Errors
/// Reports filesystem failures. A wrong-size or unrecognized file is `None`.
pub fn inspect(path: &Path) -> std::io::Result<Option<Entry>> {
    if images::size(path)? != BIOS_LEN as u64 {
        return Ok(None);
    }
    Ok(identify_digest(images::identify(path)?.sha1_hex()).ok())
}

/// The catalogued images of the BIOS folder and its ZIP archives, loose files
/// first ([`images::visit`]).
#[must_use]
pub fn scan(folder: &Path) -> Vec<(Entry, PathBuf)> {
    images::scan(
        folder,
        |len| len == BIOS_LEN as u64,
        |image| identify_digest(image.identity.sha1_hex()).ok(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ntsc_digest_is_the_only_verified_row() {
        assert_eq!(CATALOG.len(), 1);
        assert_eq!(CATALOG[0].sha1.len(), 40);
        assert_eq!(CATALOG[0].region, Region::Ntsc);
        assert_eq!(Region::of(VideoStandard::Ntsc), Region::Ntsc);
        assert_eq!(Region::of(VideoStandard::Pal), Region::Pal);
        assert_eq!(Region::of(VideoStandard::Secam), Region::Pal);
    }

    #[test]
    fn size_and_digest_decide_never_a_name() {
        let error = resolve(Region::Ntsc, None).unwrap_err();
        assert_eq!(error.cause, Cause::Missing);
        assert_eq!(error.expected(), [CATALOG[0].sha1]);
        assert_eq!(
            resolve(Region::Ntsc, Some(&[0; 100])).unwrap_err().cause,
            Cause::WrongLength(100)
        );
        // Right size, wrong bytes: a placeholder is not a BIOS.
        assert!(matches!(
            resolve(Region::Ntsc, Some(&[0; BIOS_LEN])).unwrap_err().cause,
            Cause::Unknown(digest) if digest.len() == 40
        ));
    }

    #[test]
    fn pal_has_no_verified_digest_yet() {
        let error = resolve(Region::Pal, None).unwrap_err();
        assert_eq!(error.cause, Cause::Unqualified);
        assert!(error.expected().is_empty());
        assert_eq!(
            resolve(Region::Pal, Some(&[0; BIOS_LEN]))
                .unwrap_err()
                .cause,
            Cause::Unqualified
        );
        assert_eq!(
            resolve(Region::Pal, Some(&[0; 3])).unwrap_err().cause,
            Cause::WrongLength(3)
        );
    }
}
