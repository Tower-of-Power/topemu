// SPDX-License-Identifier: MPL-2.0
//! Save slots of a bench: one file per slot, named after the bench.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::io_worker::atomic_replace;

/// The slots of every bench with one identity, so the same machines with the
/// same games in the same places find their saves again.
#[derive(Clone, Debug)]
pub struct BenchSlots {
    dir: PathBuf,
    identity: u64,
}

impl BenchSlots {
    /// `identity` is [`BenchState::identity`](super::BenchState).
    #[must_use]
    pub fn new(dir: &Path, identity: u64) -> Self {
        Self {
            dir: dir.to_owned(),
            identity,
        }
    }

    #[must_use]
    pub fn path(&self, slot: u8) -> PathBuf {
        let name = format!("{:016x}.slot{slot}.topbench", self.identity);
        self.dir.join(name)
    }

    /// What the slot holds, for [`BenchCommand::Load`](super::BenchCommand).
    /// `None` for an empty slot.
    ///
    /// # Errors
    /// Reports a file that cannot be read.
    pub fn read(&self, slot: u8) -> io::Result<Option<Vec<u8>>> {
        match fs::read(self.path(slot)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Replace the slot by what [`BenchCommand::Save`](super::BenchCommand)
    /// returned. The old file stays until the new one is complete.
    ///
    /// # Errors
    /// Reports a file that cannot be written.
    pub fn write(&self, slot: u8, bytes: &[u8]) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        atomic_replace(&self.path(slot), bytes)
    }
}
