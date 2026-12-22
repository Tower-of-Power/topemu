// SPDX-License-Identifier: MPL-2.0
//! A PC Engine CD machine resolved before it starts: the console, the drive
//! unit, the boot card and the disc.

use std::{num::NonZeroU64, sync::Arc};

use top_core::{
    CdMedia,
    pce::{
        PceAccessories, PceError, PceProfile,
        cd::{CdBoard, CdBoot},
    },
};
use top_session::PceSession;

use crate::PceLiveOptions;

/// The parts of one PC Engine CD start. The backup RAM is not part of it: the
/// session's save store supplies it from the host's file.
#[derive(Clone)]
pub struct PreparedPceCd {
    profile: PceProfile,
    board: CdBoard,
    firmware: Arc<[u8]>,
    disc: CdMedia,
    live: PceLiveOptions,
}

impl PreparedPceCd {
    /// `firmware` is the boot image of `board`, headerless and in CPU order.
    #[must_use]
    pub fn new(
        profile: PceProfile,
        board: CdBoard,
        firmware: Vec<u8>,
        disc: CdMedia,
        live: PceLiveOptions,
    ) -> Self {
        Self {
            profile,
            board,
            firmware: firmware.into(),
            disc,
            live,
        }
    }

    #[must_use]
    pub const fn profile(&self) -> PceProfile {
        self.profile
    }

    #[must_use]
    pub const fn board(&self) -> CdBoard {
        self.board
    }

    #[must_use]
    pub const fn disc(&self) -> &CdMedia {
        &self.disc
    }

    #[must_use]
    pub fn firmware(&self) -> &[u8] {
        &self.firmware
    }

    /// Build the machine with the disc in the tray.
    ///
    /// # Errors
    /// Refuses parts that cannot be put together or a disc the drive cannot
    /// read.
    pub fn boot_with_accessories(
        &self,
        accessories: PceAccessories,
        instance: NonZeroU64,
    ) -> Result<PceSession, PceError> {
        let mut session = PceSession::boot_cd(
            self.profile,
            CdBoot {
                board: self.board,
                firmware: &self.firmware,
                discs: Box::new([self.disc.clone()]),
                bram: None,
            },
            accessories,
            instance,
        )?;
        session.set_viewport(self.live.viewport);
        session.set_run_ahead(self.live.run_ahead);
        session.set_lcd(self.live.lcd);
        let _ = session.set_pad_switches(self.live.switches);
        Ok(session)
    }
}
