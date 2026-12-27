// SPDX-License-Identifier: MPL-2.0
//! Files use the standalone TVBY identity. The bounded rewind history
//! keeps a shared copy of the displayed picture beside the machine cut.
//! Neither the picture nor the host's cartridge evidence enters a file.

use alloc::{sync::Arc, vec, vec::Vec};

use top_core::tvboy::{FIELD_TICKS, Machine, TvBoyExt};
use top_host_api::{FieldInfo, StateContext, StateError};
use top_state::file::{self, Directory};

use super::TvBoySession;
use crate::{
    RewindCapture, RewindResult,
    history::History,
    hosted_rewind::StoredPicture,
    state::{file_error, positional_error},
};

pub(super) type Timeline = History<Machine, StoredPicture<FieldInfo>>;

fn check(context: StateContext) -> Result<(), StateError> {
    match context {
        StateContext::File | StateContext::SameBinary | StateContext::SameInstance => Ok(()),
        StateContext::SameInstanceManaged | StateContext::Netplay => Err(StateError::Unsupported),
    }
}

impl TvBoySession {
    /// Save a portable machine at its published cut.
    ///
    /// # Errors
    /// Refuses unsupported contexts and provisional state.
    pub fn save_bytes(&self, context: StateContext) -> Result<Vec<u8>, StateError> {
        check(context)?;
        let mut scratch = self.system.state_scratch();
        let (size, _) = self
            .system
            .tvboy_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut bytes = vec![0; size];
        let used = self
            .system
            .tvboy_save_file(&mut bytes, &mut scratch)
            .map_err(file_error)?;
        bytes.truncate(used);
        Ok(bytes)
    }

    /// Restore a file from the same fitted MCU, program and VDG mask.
    ///
    /// # Errors
    /// A rejected context or file leaves the timeline and output intact.
    pub fn load_bytes(&mut self, context: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        check(context)?;
        if file::image_epoch(bytes).map_err(file_error)? != self.system.behaviour_epoch() {
            return Err(StateError::Incompatible);
        }
        let mut scratch = self.system.state_scratch();
        let (_, count) = self
            .system
            .tvboy_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut directory = Directory::try_new(count).map_err(file_error)?;
        self.system
            .tvboy_load_file(bytes, &mut scratch, &mut directory)
            .map_err(file_error)?;
        if let Some(history) = &mut self.history {
            history.forget();
        }
        self.clear_output();
        Ok(())
    }

    /// # Errors
    /// Rejects a provisional cut.
    pub fn state_hash(&mut self) -> Result<u64, StateError> {
        let (mut scratch, mut cache) = self.system.hash_tools();
        self.system
            .state_hash(&mut scratch, &mut cache)
            .map_err(positional_error)
    }

    pub fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        const CUT_OVERHEAD: usize = 256;
        if fields == 0 || bytes < top_state::size_bound(self.system.state()) + CUT_OVERHEAD {
            return false;
        }
        if let Some(history) = &mut self.history {
            history.set_limits(bytes, fields);
        } else {
            self.history = Some(History::new(&self.system, bytes, fields));
        }
        true
    }

    pub fn disable_rewind(&mut self) {
        self.history = None;
    }

    #[must_use]
    pub fn rewind_available(&self) -> usize {
        self.history
            .as_ref()
            .map_or(0, |history| history.available(self.cut()))
    }

    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.history.as_ref().map_or((0, 0, false), History::usage)
    }

    /// Keep a field boundary at most once.
    ///
    /// # Errors
    /// Refuses a provisional or incompatible checkpoint.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        let cut = self.cut();
        let Some(history) = &mut self.history else {
            return Ok(None);
        };
        if cut.edge % FIELD_TICKS != 0 || history.ends_at(cut) {
            return Ok(None);
        }
        let picture = self
            .shown
            .map(|info| Arc::new(StoredPicture::new(Arc::clone(&self.picture), info)));
        history.capture(&mut self.system, picture)
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.history
            .as_mut()
            .is_some_and(|history| history.accept(result))
    }

    /// Restore an earlier checkpoint and its optional picture.
    ///
    /// # Errors
    /// Refuses an unavailable cut without abandoning the present one.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        let history = self.history.as_mut().ok_or(StateError::Unsupported)?;
        let stored = history.rewind(&mut self.system, fields)?;
        self.clear_output();
        if let Some(picture) = stored
            && let Ok(pixels) = picture.pixels()
        {
            self.picture = pixels;
            self.shown = Some(picture.about);
        }
        Ok(())
    }
}
