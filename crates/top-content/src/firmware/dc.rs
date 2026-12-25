// SPDX-License-Identifier: MPL-2.0
//! Sega Dreamcast firmware identities (ADR-0060). All sales regions share the
//! same 2 MiB boot ROM image; the console's region is stored in the flash ROM.
//! The slot takes only images whose SHA-1 appears in `top_core::dc::firmware`.

use top_core::dc::firmware::{BOOT_ROMS, identify as identify_boot};

use super::{Known, Slot};

/// Bytes of every Dreamcast boot ROM image (2 MiB).
pub const LEN: u64 = 0x20_0000;

/// Accepted SHA-1 digests for [`Slot::DcBoot`], preferred revision first.
#[must_use]
pub fn digests() -> Vec<&'static str> {
    BOOT_ROMS.iter().map(|image| image.sha1).collect()
}

pub(super) fn identify(size: u64, sha1: &str) -> Option<Known> {
    if size != LEN {
        return None;
    }
    let image = identify_boot(sha1)?;
    Some(Known {
        slot: Slot::DcBoot,
        sha1: image.sha1,
        revision: image.revision,
        cd: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firmware::Dump;

    #[test]
    fn known_boot_rom_identifies_and_unknown_is_refused() {
        assert_eq!(Slot::DcBoot.size(), LEN);
        for sha1 in digests() {
            let known = identify(LEN, sha1).unwrap();
            assert_eq!(known.slot, Slot::DcBoot);
            assert!(identify(LEN + 1, sha1).is_none());
        }
        let unknown = Dump::identify("dc_boot.bin".into(), &vec![0; LEN as usize], &[]);
        assert!(unknown.validate_slot(Slot::DcBoot).is_err());
    }
}
