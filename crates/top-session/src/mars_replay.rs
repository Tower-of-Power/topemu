// SPDX-License-Identifier: MPL-2.0
//! What a movie's manifest asks of a 32X cartridge session (ADR-0042 §2.4).
//! Everything here reads the machine and changes nothing.
use alloc::vec::Vec;
use top_core::{Board, MdMedium, MdMediumRole, S32xProfile, cartridge::Mapper};

use crate::{NativeSession, md_replay::keeps_outside_state};

/// What a 32X cartridge session was started from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct S32xMedia {
    /// The cartridge, then the TMSS boot ROM when the console runs one.
    pub console: Vec<MdMedium>,
    /// SHA-256 of the adapter ROMs, in the order of
    /// [`S32xFirmware`](top_core::S32xFirmware).
    pub adapter: [[u8; 32]; 3],
}

impl<const PEER: bool> NativeSession<S32xProfile<false, true, PEER>> {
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

    /// The media of a session that a cold start can build again. `None` for a
    /// Mega `EverDrive` PRO and for a cartridge that a plain Mega Drive could
    /// not record either, or that the adapter does not carry (XBAND, lock-on,
    /// SVP).
    #[must_use]
    pub fn movie_media(&self) -> Option<S32xMedia> {
        let board = self.system.cartridge_board().ok()?;
        if self.system.has_pro()
            || keeps_outside_state(&board)
            || matches!(
                board.mapper,
                Mapper::Xband | Mapper::LockOnUnit { .. } | Mapper::Svp
            )
        {
            return None;
        }
        let console = self.system.mounted_media();
        let has = |role| console.iter().any(|medium| medium.role == role);
        if self.system.md_board().boot_tmss && !has(MdMediumRole::Tmss) {
            return None;
        }
        let adapter = self.system.adapter_firmware()?;
        Some(S32xMedia { console, adapter })
    }
}
