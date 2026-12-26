// SPDX-License-Identifier: MPL-2.0
//! What a movie's manifest asks of a Mega Drive session (ADR-0042 §2.4).
//! Everything here reads the machine and changes nothing.
use alloc::vec::Vec;
use sha2::{Digest as _, Sha256};
use top_core::{
    Board, Md, MdMedium, MdMediumRole,
    cartridge::{Mapper, Save, sms},
};

use crate::NativeSession;

/// A medium or a firmware image, as the machine loaded it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MediumIdentity {
    /// Of a cartridge, the digest of the normalized image.
    pub sha256: [u8; 32],
    pub bytes: u64,
}

impl MediumIdentity {
    /// `None` for an image that is not there.
    pub(crate) fn of(image: &[u8]) -> Option<Self> {
        (!image.is_empty()).then(|| Self {
            sha256: Sha256::digest(image).into(),
            bytes: image.len() as u64,
        })
    }
}

/// The firmware a session was built with.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MdFirmwareIdentity {
    pub tmss: Option<MediumIdentity>,
    /// The internal ROM of the SVP.
    pub svp: Option<MediumIdentity>,
}

/// Mega Drive composition described by a movie manifest.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MdComposition {
    /// One native Mega Drive cartridge in the console slot.
    Cartridge,
    /// Power Base Converter holding an SMS cartridge or Sega Card.
    Pbc(sms::Board),
}

impl NativeSession<Md> {
    /// The digest of the machine's state schema.
    #[must_use]
    pub const fn schema_digest(&self) -> u64 {
        self.system.state().schema_digest()
    }

    /// The straps and board policies the machine was built with.
    #[must_use]
    pub fn board_straps(&self) -> Board {
        self.system.md_board()
    }

    /// Known for a machine that [`crate::MdSettings`] built from one cartridge.
    #[must_use]
    pub fn firmware(&self) -> MdFirmwareIdentity {
        self.staging.firmware
    }

    /// Mounted media and firmware images in stable order: console-slot
    /// cartridge, fitted pass-through cartridge, Power Base Converter card,
    /// TMSS boot ROM, SVP internal ROM.
    ///
    /// Unlike [`Self::sole_cartridge`], this covers XBAND, lock-on and the
    /// Power Base Converter as well as single cartridges.
    #[must_use]
    pub fn mounted_media(&self) -> Vec<MdMedium> {
        self.system.mounted_media()
    }

    /// SMS cartridge board mounted in the Power Base Converter, if active.
    #[must_use]
    pub const fn pbc_board(&self) -> Option<sms::Board> {
        self.system.pbc_board()
    }

    /// Composition and mounted media in [`Self::mounted_media`] order, if this
    /// session can record a movie that cold-boot replay can rebuild.
    ///
    /// Returns `None` for:
    /// - missing TMSS firmware when the board boots TMSS;
    /// - SVP cartridges without internal ROM or cartridge-boot workaround;
    /// - network cartridges (`MegaNet`), flash cartridges (`EverDrive`, `MegaSD`),
    ///   `MegaSD` / MD+ tracks, and flash saves;
    /// - compositions not yet wired for cold-boot replay (XBAND, lock-on).
    #[must_use]
    pub fn movie_media(&self) -> Option<(MdComposition, Vec<MdMedium>)> {
        let media = self.mounted_media();
        if let Some(pbc_board) = self.system.pbc_board() {
            return (!media.is_empty()).then_some((MdComposition::Pbc(pbc_board), media));
        }
        if self.system.md_board().boot_tmss
            && !media.iter().any(|medium| medium.role == MdMediumRole::Tmss)
        {
            return None;
        }
        let board = self.system.cartridge_board().ok()?;
        let supported = match board.mapper {
            Mapper::Svp => {
                media.iter().any(|medium| medium.role == MdMediumRole::Svp)
                    || self.using_svp_cartridge_boot()
            }
            Mapper::Xband
            | Mapper::LockOnUnit { .. }
            | Mapper::MegaNet
            | Mapper::EverDriveX
            | Mapper::EverDriveV2
            | Mapper::EverDrivePro
            | Mapper::EverDriveCdRam128
            | Mapper::EverDriveCdRam256
            | Mapper::MegaSdSsf2
            | Mapper::MegaSdWritable => false,
            _ => true,
        };
        if !supported || board.megasd.is_some() || matches!(board.save, Save::Flash(_)) {
            return None;
        }
        Some((MdComposition::Cartridge, media))
    }

    /// The cartridge, if [`Self::firmware`] names everything else the machine
    /// was built from and [`Self::persisted_save`] is everything it keeps.
    /// `None` for:
    ///
    /// - the converter, a modem or a lock-on unit, which hold another medium;
    /// - a machine that a caller built with firmware of its own;
    /// - an MD+ pack, whose tracks are media too;
    /// - a flash save, which lies over the image, and a flash cartridge, which
    ///   keeps more than its save;
    /// - a network cartridge, whose received bytes are in no log.
    #[must_use]
    pub fn sole_cartridge(&self) -> Option<MediumIdentity> {
        let firmware = self.firmware();
        if self.is_pbc() || (self.system.md_board().boot_tmss && firmware.tmss.is_none()) {
            return None;
        }
        let board = self.system.cartridge_board().ok()?;
        let alone = match board.mapper {
            // The coprocessor runs its firmware unless the workaround starts
            // it from the cartridge.
            Mapper::Svp => firmware.svp.is_some() || self.using_svp_cartridge_boot(),
            Mapper::Xband
            | Mapper::LockOnUnit { .. }
            | Mapper::MegaNet
            | Mapper::EverDriveX
            | Mapper::EverDriveV2
            | Mapper::EverDrivePro
            | Mapper::EverDriveCdRam128
            | Mapper::EverDriveCdRam256
            | Mapper::MegaSdSsf2
            | Mapper::MegaSdWritable => false,
            _ => true,
        };
        if !alone || board.megasd.is_some() || matches!(board.save, Save::Flash(_)) {
            return None;
        }
        Some(MediumIdentity {
            sha256: self.system.content_hash(),
            bytes: self.system.debug_cart_rom()?.len() as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    use alloc::{boxed::Box, vec};
    use core::num::NonZeroU64;
    use top_core::{
        MdMediumRole, MdOptions, PbcHost, PbcMedia, System,
        cartridge::{Format, Image, LockOnMedia, sms},
    };

    use super::*;
    use crate::MdSettings;

    fn medium(role: MdMediumRole, bytes: &[u8]) -> MdMedium {
        MdMedium {
            role,
            sha256: Sha256::digest(bytes).into(),
            len: bytes.len() as u64,
        }
    }

    #[test]
    fn session_exposes_mounted_media_while_sole_cartridge_stays_narrow() {
        let settings = MdSettings::new(Board::EARLY_NTSC, MdOptions::default());
        let mut rom = vec![0; 0x800];
        rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        rom[0x1f0..0x1f3].copy_from_slice(b"JUE");
        let single = settings
            .load(&rom, Format::Raw, Box::new([]), &[], NonZeroU64::MIN)
            .unwrap();
        assert_eq!(
            single.mounted_media(),
            vec![medium(MdMediumRole::Cartridge, &rom)]
        );
        assert!(single.sole_cartridge().is_some());

        let base = vec![0x71; 0x20_0000];
        let top = vec![0x72; 0x400];
        let unit =
            LockOnMedia::new(Image::from_raw(base.clone().into_boxed_slice()), None).unwrap();
        let lock_on_sys = System::load_lock_on(
            Board::EARLY_NTSC,
            unit,
            Some(Image::from_raw(top.clone().into_boxed_slice())),
            Box::new([]),
            MdOptions::default(),
            NonZeroU64::MIN,
        )
        .unwrap();
        let lock_on = NativeSession::configured(lock_on_sys, settings.clone());
        assert_eq!(
            lock_on.mounted_media(),
            vec![
                medium(MdMediumRole::Cartridge, &base),
                medium(MdMediumRole::FittedCartridge, &top),
            ]
        );
        assert_eq!(lock_on.sole_cartridge(), None);

        let sms_rom = vec![0x76; 0x400];
        let sms_pcb = sms::Board::sega(sms::SegaWiring::Pages3, Some(sms::SramSize::KiB8));
        let sms_cartridge = settings
            .load_pbc(
                PbcHost::Md1,
                false,
                PbcMedia::cartridge(sms_rom.clone().into_boxed_slice(), sms_pcb),
                NonZeroU64::MIN,
            )
            .unwrap();
        assert_eq!(
            sms_cartridge.mounted_media(),
            vec![medium(MdMediumRole::Cartridge, &sms_rom)]
        );
        assert_eq!(sms_cartridge.sole_cartridge(), None);

        let sega_card = settings
            .load_pbc(
                PbcHost::Md1,
                false,
                PbcMedia::card(sms_rom.clone().into_boxed_slice()),
                NonZeroU64::MIN,
            )
            .unwrap();
        assert_eq!(
            sega_card.mounted_media(),
            vec![medium(MdMediumRole::Card, &sms_rom)]
        );
        assert_eq!(sega_card.sole_cartridge(), None);
    }
}
