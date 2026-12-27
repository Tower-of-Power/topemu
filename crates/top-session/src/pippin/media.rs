// SPDX-License-Identifier: MPL-2.0
//! The session and event APIs operate the same physical tray.
//! The index immediately past the last disc means an empty tray.

use top_core::pippin::{LidAction, PippinExt};
use top_host_api::{ControlError, EventError, MediaControl};

use super::PippinSession;

impl PippinSession {
    fn apply(&mut self, action: LidAction) -> Result<(), EventError> {
        if self.image_count() == 0 {
            return Err(EventError::Unsupported);
        }
        self.system
            .pippin_move_tray(action)
            .map_err(|_| EventError::Refused)?
            .map_err(|_| EventError::Refused)?;
        // Ending a read can change the MESH interrupt at the current cut.
        self.system
            .pippin_finish_trace(Some(&mut self.debugger.history));
        Ok(())
    }

    pub(super) fn move_tray(&mut self, open: bool) -> Result<(), EventError> {
        self.apply(if open {
            LidAction::Open
        } else {
            LidAction::Close
        })
    }

    pub(super) fn change_disc(&mut self, index: u32) -> Result<(), EventError> {
        let count = self.image_count();
        if count == 0 || index > count {
            return Err(EventError::Unsupported);
        }
        if index == self.image_index() {
            return Ok(());
        }
        self.apply(if index == count {
            LidAction::Remove
        } else {
            LidAction::Insert(u8::try_from(index).map_err(|_| EventError::Unsupported)?)
        })
    }
}

fn control_error(error: EventError) -> ControlError {
    match error {
        EventError::Unsupported => ControlError::Unsupported,
        EventError::Past => ControlError::Invalid,
        EventError::Refused | EventError::Full => ControlError::Refused,
    }
}

impl MediaControl for PippinSession {
    fn ejected(&self) -> bool {
        self.system.pippin_tray().is_open()
    }

    fn image_count(&self) -> u32 {
        let discs = self.system.machine().board().disc().discs();
        u32::try_from(discs.discs().len()).unwrap_or_default()
    }

    fn image_index(&self) -> u32 {
        self.system
            .pippin_tray()
            .disc()
            .map_or_else(|| self.image_count(), u32::from)
    }

    fn set_ejected(&mut self, open: bool) -> Result<(), ControlError> {
        self.move_tray(open).map_err(control_error)
    }

    fn set_image_index(&mut self, index: u32) -> Result<(), ControlError> {
        if index > self.image_count() {
            return Err(ControlError::Invalid);
        }
        self.change_disc(index).map_err(control_error)
    }
}
