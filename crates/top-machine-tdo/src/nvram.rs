// SPDX-License-Identifier: MPL-2.0
//! 32 KiB of profile-scoped NVRAM (PBUS spec §§6, 9; ADR-0026 D6).
//!
//! The board owns the stamped working copy. A session owns the confirmed
//! images independently of the timeline, and supplies the selected image on
//! each cold boot. The initial image is an empty big-endian `LinkedMem` volume.
//! The durable writer and timeline detachment protocol are tracked in #783.

use alloc::boxed::Box;
use core::num::NonZeroU64;

use top_state::{MemBlock, PAGE};

use super::{
    NVRAM_LEN, Tdo, TdoBootError, TdoConfig, TdoExt, TdoFirmware, TdoProfile, bus::NVRAM_ID,
    machine::KEY,
};
use top_core::System;

// TdoProfile skips discriminant 6, leaving slot 6 unused.
const PROFILE_COUNT: usize = TdoProfile::SanyoTryJapan as usize + 1;

/// Disposition of a frame's NVRAM effects at the session boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TdoFrameDisposition {
    /// This frame belongs to the confirmed session timeline.
    Confirmed,
    /// This frame belongs to a private timeline.
    Speculative,
}

/// Confirmed 3DO NVRAM images owned by a session, indexed by console profile.
#[derive(Default)]
pub struct TdoNvramProfiles {
    images: [Option<Box<[u8]>>; PROFILE_COUNT],
}

impl TdoNvramProfiles {
    /// Confirmed logical NVRAM bytes for `profile`, if an image exists.
    #[must_use]
    pub fn image(&self, profile: TdoProfile) -> Option<&[u8]> {
        self.images[profile as usize].as_deref()
    }

    /// Imports an existing 32 KiB logical SRAM image for a profile.
    /// Returns false for a wrong-sized image.
    #[must_use]
    pub fn import(&mut self, profile: TdoProfile, image: &[u8]) -> bool {
        if image.len() != NVRAM_LEN {
            return false;
        }
        let stored = &mut self.images[profile as usize];
        if let Some(stored) = stored {
            stored.copy_from_slice(image);
        } else {
            *stored = Some(Box::from(image));
        }
        true
    }

    /// Promotes the machine's working copy at a confirmed frame boundary.
    /// Returns whether the confirmed image changed. The session supplies the
    /// disposition and must restore its confirmed state after private runs.
    pub fn finish_frame(&mut self, system: &System<Tdo>, disposition: TdoFrameDisposition) -> bool {
        let profile = system.tdo_config().profile;
        let working = system.tdo_nvram();
        disposition == TdoFrameDisposition::Confirmed
            && self.image(profile) != Some(working)
            && self.import(profile, working)
    }

    /// Cold boots the selected profile from the session's confirmed image.
    /// Use a fresh instance ID on each power cycle.
    ///
    /// # Errors
    /// Returns a boot error if the state container rejects the layout.
    ///
    /// # Panics
    /// Panics if the board's physical NVRAM size differs from the profile image size.
    pub fn power_on(
        &self,
        config: TdoConfig,
        firmware: TdoFirmware,
        instance: NonZeroU64,
    ) -> Result<System<Tdo>, TdoBootError> {
        let mut system = System::<Tdo>::tdo_power_on(config, firmware, instance)?;
        if let Some(image) = self.image(config.profile) {
            let mut access = system.access(&KEY);
            for (page, bytes) in image.chunks(PAGE).enumerate() {
                access
                    .patch_page(NVRAM_ID, page, bytes)
                    .expect("the image has the board's NVRAM size");
            }
        }
        Ok(system)
    }
}

pub(super) fn format_empty(block: &mut MemBlock) {
    // All unlisted label fields, unused avatars and the free payload are zero.
    const ANCHOR: u32 = 0x84;
    const FREE: u32 = 0x98;
    const HEADER: u32 = 20;
    let mut prefix = [0; 0xAC];
    prefix[..7].copy_from_slice(b"\x01ZZZZZ\x02");
    prefix[0x28..0x2D].copy_from_slice(b"nvram");
    for (offset, word) in [
        (0x48, u32::MAX),
        (0x4C, 1),
        (0x50, 0x8000),
        (0x54, u32::MAX - 1),
        (0x5C, 1),
        (0x64, ANCHOR),
        (0x84, 0x855A_02B6),
        (0x88, FREE),
        (0x8C, FREE),
        (0x90, HEADER),
        (0x94, HEADER),
        (0x98, 0x7AA5_65BD),
        (0x9C, ANCHOR),
        (0xA0, ANCHOR),
        (0xA4, 0x8000 - FREE),
        (0xA8, HEADER),
    ] {
        prefix[offset..offset + 4].copy_from_slice(&word.to_be_bytes());
    }
    assert!(block.write(0, &prefix));
}
