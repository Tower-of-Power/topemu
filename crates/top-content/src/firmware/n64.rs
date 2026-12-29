// SPDX-License-Identifier: MPL-2.0
//! Nintendo 64 firmware identities (ADR-0059 §6): the boot ROM in the PIF
//! chip, one for each television standard. A slot takes only the image it
//! names.
//!
//! The digests are `reference`: two catalogues agree and nobody has read a
//! chip here (`docs/research/n64/hardware.md` §2.14). Files of 2,048 bytes
//! also go around. They hold the 64 bytes of RAM behind the ROM too and have
//! other digests, so no slot takes them.

use top_core::n64::Standard;

use super::catalogue::{Role, Set, Target};
use super::{Known, Slot};

/// Bytes of the ROM.
pub const BOOT_ROM_LEN: u64 = 1984;

/// The slots, each with the SHA-1 of its image.
pub const IMAGES: [(Slot, &str); 3] = [
    (Slot::N64PifNtsc, "b7a0070cbe4b9bcaa08ec0b76b8c4955b2ae535a"),
    (Slot::N64PifPal, "15c23c3b671a8828302603f30c81d464b24a7fb1"),
    (Slot::N64PifMpal, "a749c815e858a2487f4105022d23e7001ee6f0ec"),
];

/// The slot of the boot ROM of a console.
#[must_use]
pub const fn slot(standard: Standard) -> Slot {
    match standard {
        Standard::Ntsc => Slot::N64PifNtsc,
        Standard::Pal => Slot::N64PifPal,
        Standard::Mpal => Slot::N64PifMpal,
    }
}

/// The SHA-1 of the image a slot takes. `None` for the slot of another
/// system.
#[must_use]
pub fn sha1(of: Slot) -> Option<&'static str> {
    IMAGES
        .into_iter()
        .find_map(|(slot, sha1)| (slot == of).then_some(sha1))
}

pub(super) fn identify(size: u64, sha1: &str) -> Option<Known> {
    let (slot, sha1) = IMAGES.into_iter().find(|(_, image)| *image == sha1)?;
    (slot.size() == size).then_some(Known {
        slot,
        sha1,
        revision: "Stock",
        cd: None,
    })
}

/// The PIF boot configuration always requires its regional chip.
///
/// # Panics
/// If the built-in identity table omits a regional PIF image.
#[must_use]
pub fn set(standard: Standard) -> Set {
    let region = match standard {
        Standard::Ntsc => "ntsc",
        Standard::Pal => "pal",
        Standard::Mpal => "mpal",
    };
    let target = Target {
        machine: "n64",
        model: "console",
        region,
    };
    let slot = slot(standard);
    Set::stock(
        target,
        "stock",
        vec![Role::required(slot, sha1(slot).expect("PIF ROM"))],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firmware::Dump;

    #[test]
    fn each_slot_takes_its_own_image_only() {
        for standard in [Standard::Ntsc, Standard::Pal, Standard::Mpal] {
            let slot = slot(standard);
            let sha1 = sha1(slot).unwrap();
            assert_eq!(identify(slot.size(), sha1).unwrap().slot, slot);
            assert!(identify(2048, sha1).is_none());
            let unknown = Dump::identify("rom.bin".into(), &[0; 1984], &[]);
            assert!(unknown.validate_slot(slot).is_err());
        }
        assert_eq!(sha1(Slot::Tmss), None);
    }
}
