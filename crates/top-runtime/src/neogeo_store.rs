// SPDX-License-Identifier: MPL-2.0
//! The host files of the Neo Geo save store (ADR-0021 "Durable storage"; the
//! protocol itself is `top_session::neogeo_persist`).
//!
//! The folder is handled as the one of the Neo Geo Pocket: every file is
//! replaced atomically, and a lock file serializes the processes that share the
//! folder. No wall clock is read here.

use crate::{ngp_store::FsFiles, store_worker::StoreWorker};
use std::{io, path::PathBuf};
use top_core::ngp::persist::Files as _;
use top_session::neogeo_persist::{
    CabinetId, CardId, FileError, Files, Job, LoadError, Loaded, Outcome, Store,
};

const LOCK_NAME: &str = "neogeo-saves.lock";

/// The folder behind the store protocol.
struct NeoGeoFiles(FsFiles);

impl Files for NeoGeoFiles {
    fn lock(&mut self) -> Result<(), FileError> {
        self.0.lock().map_err(|e| FileError::new(e.detail))
    }

    fn unlock(&mut self) {
        self.0.unlock();
    }

    fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>, FileError> {
        self.0.read(name).map_err(|e| FileError::new(e.detail))
    }

    fn replace(&mut self, name: &str, bytes: &[u8]) -> Result<(), FileError> {
        self.0
            .replace(name, bytes)
            .map_err(|e| FileError::new(e.detail))
    }

    fn remove(&mut self, name: &str) -> Result<(), FileError> {
        self.0.remove(name).map_err(|e| FileError::new(e.detail))
    }

    fn list(&mut self) -> Result<Vec<String>, FileError> {
        self.0.list().map_err(|e| FileError::new(e.detail))
    }
}

/// The store of one folder of saves.
pub struct NeoGeoStore {
    store: Store<NeoGeoFiles>,
}

impl NeoGeoStore {
    /// # Errors
    /// The folder or its lock file could not be made.
    pub fn open(dir: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            store: Store::new(NeoGeoFiles(FsFiles::open_locked_by(dir, LOCK_NAME)?)),
        })
    }

    /// The cabinet and the card of a start, still sealed.
    ///
    /// # Errors
    /// A corrupt store, which is left untouched, or a failed read.
    pub fn load(
        &mut self,
        cabinet: Option<CabinetId>,
        card: Option<CardId>,
    ) -> Result<Loaded, LoadError> {
        self.store.load(cabinet, card, &[])
    }

    /// Run one writer job through the store.
    pub fn publish(&mut self, job: &Job) -> Outcome {
        Outcome::of(&self.store.commit(&job.commit()))
    }
}

/// The store behind a thread.
pub(crate) type NeoGeoWorker = StoreWorker<Job, Outcome>;

impl NeoGeoWorker {
    pub(crate) fn start(mut store: NeoGeoStore) -> io::Result<Self> {
        Self::spawn("top-neogeo-save-io", move |job: &Job| {
            (job.id, store.publish(job))
        })
    }
}
