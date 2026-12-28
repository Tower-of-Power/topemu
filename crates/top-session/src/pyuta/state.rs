// SPDX-License-Identifier: MPL-2.0
//! The session adds no persisted fields to a standalone machine file.
//! Only rewind keeps the last presented picture beside a cut.

use alloc::{sync::Arc, vec, vec::Vec};

use top_core::pyuta::{FIELD_TICKS, Machine, PyutaExt};
use top_host_api::{FieldInfo, StateContext, StateError};
use top_state::file::{self, Directory, FileMachine};

use super::PyutaSession;
use crate::{
    HostedRewindPicture, RewindCapture, RewindResult,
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

impl PyutaSession {
    /// Encode the machine at its current exclusive cut.
    ///
    /// # Errors
    /// Rejects unsupported contexts or a provisional machine.
    pub fn save_bytes(&self, context: StateContext) -> Result<Vec<u8>, StateError> {
        check(context)?;
        let mut scratch = self.system.state_scratch();
        let (bound, _) = self
            .system
            .pyuta_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut bytes = vec![0; bound];
        let len = self
            .system
            .pyuta_save_file(&mut bytes, &mut scratch)
            .map_err(file_error)?;
        bytes.truncate(len);
        Ok(bytes)
    }

    /// Restore the same launch, dropping history only after a successful load.
    ///
    /// # Errors
    /// Rejects unsupported contexts, foreign media and damaged files.
    pub fn load_bytes(&mut self, context: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        check(context)?;
        let epoch = file::image_epoch(bytes).map_err(file_error)?;
        let machine = self.system.machine();
        if epoch != self.system.behaviour_epoch()
            && (context != StateContext::File || machine.prior_file_fingerprint(epoch).is_none())
        {
            return Err(StateError::Incompatible);
        }
        let mut scratch = self.system.state_scratch();
        let (_, count) = self
            .system
            .pyuta_file_requirements(&mut scratch)
            .map_err(file_error)?;
        let mut directory = Directory::try_new(count).map_err(file_error)?;
        self.system
            .pyuta_load_file(bytes, &mut scratch, &mut directory)
            .map_err(file_error)?;
        if let Some(history) = &mut self.history {
            history.forget();
        }
        self.after_restore();
        Ok(())
    }

    /// # Errors
    /// Refuses a provisional or incompatible machine.
    pub fn state_hash(&mut self) -> Result<u64, StateError> {
        let (mut scratch, mut cache) = self.system.hash_tools();
        self.system
            .state_hash(&mut scratch, &mut cache)
            .map_err(positional_error)
    }

    pub fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        if fields == 0 || bytes < top_state::size_bound(self.system.state()) + 256 {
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

    /// # Errors
    /// Refuses an invalid checkpoint.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        let cut = self.cut();
        if cut.edge % FIELD_TICKS != 0 || self.history.as_ref().is_none_or(|h| h.ends_at(cut)) {
            return Ok(None);
        }
        let picture = self.retained_picture().and_then(|frame| {
            let info = *frame.field?;
            let pixels = Arc::new(HostedRewindPicture::copy_of(&frame));
            Some(Arc::new(StoredPicture::new(pixels, info)))
        });
        let Some(history) = &mut self.history else {
            return Ok(None);
        };
        history.capture(&mut self.system, picture)
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.history
            .as_mut()
            .is_some_and(|history| history.accept(result))
    }

    /// # Errors
    /// Refuses a cut outside the history without changing the session.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        let history = self.history.as_mut().ok_or(StateError::Unsupported)?;
        let stored = history.rewind(&mut self.system, fields)?;
        self.after_restore();
        self.restored = stored.and_then(|picture| Some((picture.pixels().ok()?, picture.about)));
        Ok(())
    }
}
