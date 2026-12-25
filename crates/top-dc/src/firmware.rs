// SPDX-License-Identifier: MPL-2.0
//! # Boot ROM revisions
//!
//! ## Overview
//!
//! A console needs its 2 MiB boot ROM, which the user supplies. [`identify`]
//! names the revision of a file from its SHA-1. The flash ROM has no list: it
//! holds the settings and the serial number of one console, so no two are the
//! same, and [`crate::flash_image`] makes one.
//!
//! ## Behaviour and quirks
//!
//! 1. A revision is in the list when an image of it was read. The image of
//!    revision 1.01d has `Ver.1.01d` in the text at offset `7B0`, with a
//!    copyright of 1998 and 1999. (measured on the file)
//! 2. All regions use the same image. The region is in the flash ROM. (crate
//!    quirk 5)
//!
//! ## Known unknowns
//!
//! U-5281: the images of the other revisions.

/// A known revision of the boot ROM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BootRom {
    /// The revision as the image names itself.
    pub revision: &'static str,
    /// SHA-1 of the 2 MiB image, in lower-case hexadecimal.
    pub sha1: &'static str,
}

/// The revisions that a console starts with.
pub const BOOT_ROMS: [BootRom; 1] = [BootRom {
    revision: "1.01d",
    sha1: "8951d1bb219ab2ff8583033d2119c899cc81f18c",
}];

/// The revision with this SHA-1, in hexadecimal of either case.
#[must_use]
pub fn identify(sha1: &str) -> Option<&'static BootRom> {
    BOOT_ROMS
        .iter()
        .find(|image| image.sha1.eq_ignore_ascii_case(sha1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_digest_names_its_revision() {
        for image in &BOOT_ROMS {
            assert_eq!(image.sha1.len(), 40);
            assert_eq!(identify(image.sha1), Some(image));
            assert_eq!(identify("0000000000000000000000000000000000000000"), None);
        }
        let found = identify("8951D1BB219AB2FF8583033D2119C899CC81F18C");
        assert_eq!(found.map(|image| image.revision), Some("1.01d"));
    }
}
