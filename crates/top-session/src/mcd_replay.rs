// SPDX-License-Identifier: MPL-2.0
//! What a movie's manifest asks of a session with a Mega CD: Mega CD, 32X CD
//! and Mega LD (ADR-0042 §2.4). Everything here reads the machine and changes
//! nothing.
use alloc::vec::Vec;
use top_core::{
    Board, CdBiosIdentity, CdMounts, LdSide, MdCd, MdMedium, MdMediumRole, PcbConfig, S32xCd,
    cartridge::{self, CdBackupSize, Mapper},
};

use crate::{MdSettings, MldSession, NativeSession, md_replay::keeps_outside_state};

/// What is in the cartridge slot. Only a program boots before the disc.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CdMovieSlot {
    Empty,
    /// The cartridge, then the TMSS boot ROM and the internal ROM of the SVP
    /// when the console runs one.
    Program(Vec<MdMedium>),
    /// The backup RAM cartridge of a Mega CD.
    Backup(CdBackupSize),
    /// The paged RAM cartridge of a 32X CD.
    Pcb(PcbConfig),
}

/// What a session with a Mega CD was started from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CdMovieMedia {
    pub slot: CdMovieSlot,
    pub bios: CdBiosIdentity,
    /// SHA-256 and length of the boot ROMs of the 32X, in the order of
    /// [`S32xFirmware`](top_core::S32xFirmware).
    pub adapter: Option<[([u8; 32], u64); 3]>,
    /// The fingerprint and the last sector of each disc, in tray order. Of a
    /// Mega LD, those of the digital streams.
    pub discs: Vec<([u8; 32], u32)>,
    /// The disc in the tray at power-on, not the one there now.
    pub first: Option<u32>,
}

impl CdMovieMedia {
    /// `None` for a disc without a fingerprint, which no file can be checked
    /// against.
    fn new(slot: CdMovieSlot, mounts: &CdMounts<'_>, first: Option<u32>) -> Option<Self> {
        let discs = mounts
            .discs
            .iter()
            .map(|disc| Some((disc.fingerprint()?, disc.lead_out())))
            .collect::<Option<_>>()?;
        Some(Self {
            slot,
            bios: mounts.bios,
            adapter: None,
            discs,
            first,
        })
    }
}

/// A program cartridge that a cold start can build again. `None` for one that
/// a plain Mega Drive cannot record either, or that has no place next to a CD
/// unit, and for a console that misses a boot ROM.
fn program(
    board: &cartridge::Board,
    console: Board,
    media: Vec<MdMedium>,
    svp_boots: bool,
) -> Option<CdMovieSlot> {
    let has = |role| media.iter().any(|medium| medium.role == role);
    let refused = keeps_outside_state(board)
        || matches!(board.mapper, Mapper::Xband | Mapper::LockOnUnit { .. })
        || (board.mapper == Mapper::Svp && !svp_boots && !has(MdMediumRole::Svp))
        || (console.boot_tmss && !has(MdMediumRole::Tmss))
        || !has(MdMediumRole::Cartridge);
    (!refused).then_some(CdMovieSlot::Program(media))
}

impl NativeSession<MdCd> {
    /// The digest of the machine's state schema.
    #[must_use]
    pub const fn schema_digest(&self) -> u64 {
        self.system.state().schema_digest()
    }

    /// The straps and board policies the console was built with.
    #[must_use]
    pub fn board_straps(&self) -> Board {
        self.system.md_board()
    }

    /// The media of a session that a cold start can build again.
    #[must_use]
    pub fn movie_media(&self) -> Option<CdMovieMedia> {
        let board = self.system.cartridge_board();
        let slot = if !self.is_cd_boot() {
            program(
                &board,
                self.system.md_board(),
                self.system.mounted_media(),
                self.using_svp_cartridge_boot(),
            )?
        } else if let Mapper::CdBackup(size) = board.mapper {
            CdMovieSlot::Backup(size)
        } else {
            CdMovieSlot::Empty
        };
        CdMovieMedia::new(slot, &self.system.cd_mounts(), self.staging.boot_disc)
    }
}

impl NativeSession<S32xCd> {
    #[must_use]
    pub const fn settings(&self) -> &MdSettings {
        &self.settings
    }

    /// The digest of the machine's state schema.
    #[must_use]
    pub const fn schema_digest(&self) -> u64 {
        self.system.state().schema_digest()
    }

    /// The straps and board policies the console was built with.
    #[must_use]
    pub fn board_straps(&self) -> Board {
        self.system.x32cd_board()
    }

    /// The media of a session that a cold start can build again. `None` also
    /// for a Mega `EverDrive` PRO.
    #[must_use]
    pub fn movie_media(&self) -> Option<CdMovieMedia> {
        if self.system.has_pro() {
            return None;
        }
        let mounts = self.system.cd_mounts();
        let slot = if let Some(pcb) = self.system.pcb_config() {
            CdMovieSlot::Pcb(pcb)
        } else if mounts.cartridge.is_none() {
            CdMovieSlot::Empty
        } else {
            let board = self.system.cartridge_board().ok()?;
            let console = self.system.x32cd_board();
            program(&board, console, self.system.mounted_media(), false)?
        };
        let media = CdMovieMedia::new(slot, &mounts, self.staging.boot_disc)?;
        Some(CdMovieMedia {
            adapter: Some(self.system.adapter_firmware()),
            ..media
        })
    }

    /// The battery of the paged RAM cartridge at power-on.
    #[must_use]
    pub fn initial_pcb_battery(&self) -> Option<&[u8]> {
        let pcb = self.staging.pcb.as_ref()?;
        (!pcb.initial.is_empty()).then_some(&pcb.initial)
    }
}

impl MldSession {
    /// The digest of the machine's state schema.
    #[must_use]
    pub const fn schema_digest(&self) -> u64 {
        self.console().schema_digest()
    }

    #[must_use]
    pub const fn behaviour_epoch(&self) -> u32 {
        self.console().behaviour_epoch()
    }

    /// The straps and board policies the console was built with.
    #[must_use]
    pub fn board_straps(&self) -> Board {
        self.console().board_straps()
    }

    /// The media of a session that a cold start can build again. The sides are
    /// those of [`Self::sides`].
    #[must_use]
    pub fn movie_media(&self) -> Option<CdMovieMedia> {
        self.console().movie_media()
    }

    /// The ordered sides of the disc set.
    #[must_use]
    pub fn sides(&self) -> &[LdSide] {
        self.console().system.cd_mounts().sides
    }
}
