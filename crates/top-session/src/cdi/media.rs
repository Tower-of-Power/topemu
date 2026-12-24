// SPDX-License-Identifier: MPL-2.0
//! The tray and the discs of the set (`top-machine-cdi`, note 18).

use top_core::cdi::{CdiExt, Tray};
use top_host_api::{ControlError, EventError, MediaControl};

use super::CdiSession;

const fn control_error(error: EventError) -> ControlError {
    match error {
        EventError::Refused | EventError::Full => ControlError::Refused,
        EventError::Past => ControlError::Invalid,
        EventError::Unsupported => ControlError::Unsupported,
    }
}

impl CdiSession {
    fn tray(&self) -> Tray {
        self.system.machine().board().tray()
    }

    fn set_tray(&mut self, tray: Tray) -> Result<(), EventError> {
        self.system
            .cdi_set_tray(tray)
            .map_err(|_| EventError::Refused)
    }

    /// `Unsupported` for a player that was switched on without a disc.
    pub(super) fn move_tray(&mut self, open: bool) -> Result<(), EventError> {
        if self.image_count() == 0 {
            return Err(EventError::Unsupported);
        }
        self.set_tray(Tray {
            open,
            ..self.tray()
        })
    }

    /// `Unsupported` for an index past the empty tray, and `Refused` for
    /// another disc while the tray is closed.
    pub(super) fn change_disc(&mut self, index: u32) -> Result<(), EventError> {
        let count = self.image_count();
        if count == 0 || index > count {
            return Err(EventError::Unsupported);
        }
        if index == self.image_index() {
            return Ok(());
        }
        let tray = self.tray();
        if !tray.open {
            return Err(EventError::Refused);
        }
        let disc = u8::try_from(index).ok().filter(|_| index < count);
        self.set_tray(Tray { disc, ..tray })
    }
}

impl MediaControl for CdiSession {
    fn ejected(&self) -> bool {
        self.tray().open
    }

    fn image_count(&self) -> u32 {
        u32::try_from(self.system.machine().board().disc_count()).unwrap_or(u32::MAX)
    }

    /// The number of discs for an empty tray.
    fn image_index(&self) -> u32 {
        self.tray()
            .disc
            .map_or_else(|| self.image_count(), u32::from)
    }

    fn set_ejected(&mut self, ejected: bool) -> Result<(), ControlError> {
        self.move_tray(ejected).map_err(control_error)
    }

    fn set_image_index(&mut self, index: u32) -> Result<(), ControlError> {
        if index > self.image_count() {
            return Err(ControlError::Invalid);
        }
        self.change_disc(index).map_err(control_error)
    }
}
