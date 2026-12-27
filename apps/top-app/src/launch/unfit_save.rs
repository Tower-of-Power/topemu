// SPDX-License-Identifier: MPL-2.0
//! A save file that does not fit the game or its console (ADR-0070 B4).
//!
//! The start is refused and names the file. The player can then start without
//! it: the save begins as new, and the file stays as it is.

use std::{
    io,
    path::{Path, PathBuf},
};

use top_runtime::save_media::SaveFolder;

use super::{Launch, Staged};
use crate::load_error::{self, Problem};

#[derive(Clone)]
pub(super) struct UnfitSave {
    path: PathBuf,
    found: usize,
    expected: usize,
    /// The player has chosen to start without the file.
    left_out: bool,
}

impl UnfitSave {
    /// Looks at the save file that a start is going to use.
    pub(super) fn find(path: &Path, expected: usize) -> io::Result<Option<Self>> {
        let found = super::read_save(path)?.map_or(expected, |bytes| bytes.len());
        Ok((found != expected).then(|| Self {
            path: path.to_owned(),
            found,
            expected,
            left_out: false,
        }))
    }
}

/// The folder of save files for a start, without a file that the player leaves
/// out.
pub(super) fn folder(path: PathBuf, unfit: Option<&UnfitSave>) -> SaveFolder {
    SaveFolder {
        path,
        leave_unfit: unfit.is_some_and(|unfit| unfit.left_out),
    }
}

impl Staged {
    fn unfit(&mut self) -> Option<&mut UnfitSave> {
        match &mut self.launch {
            Launch::Family(launch) => launch.unfit.as_mut(),
            Launch::Coleco(start) => start.unfit.as_mut(),
            Launch::Intv(start) => start.unfit.as_mut(),
            Launch::Vb(start) => start.unfit.as_mut(),
            _ => None,
        }
    }

    /// Why the start is refused, until the player leaves the file out.
    pub(crate) fn unfit_save(&mut self) -> Option<Problem> {
        let unfit = self.unfit().filter(|unfit| !unfit.left_out)?;
        Some(load_error::unfit_save(
            &unfit.path,
            unfit.found,
            unfit.expected,
        ))
    }

    /// Starts without a save file that does not fit.
    pub(crate) fn leave_unfit_save(&mut self) {
        if let Some(unfit) = self.unfit() {
            unfit.left_out = true;
        }
    }
}
