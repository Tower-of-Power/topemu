// SPDX-License-Identifier: MPL-2.0
//! An in-memory store directory with scripted failures, for tests of the
//! protocol and for hosts without a filesystem.
use super::store::{FileError, Files};
use alloc::{collections::BTreeMap, string::String, vec::Vec};

/// Counts mutating calls (`replace`, `remove`). `fail_at` makes the call with
/// that number fail; with `lose_ack` the change is applied first and the call
/// still reports an error, like a crash between the rename and the answer.
#[derive(Clone, Debug, Default)]
pub struct MemFiles {
    pub files: BTreeMap<String, Vec<u8>>,
    pub ops: u32,
    pub fail_at: Option<u32>,
    pub lose_ack: bool,
    pub locked: bool,
}

impl Files for MemFiles {
    fn lock(&mut self) -> Result<(), FileError> {
        if self.locked {
            return Err(FileError::new("the store lock is held"));
        }
        self.locked = true;
        Ok(())
    }

    fn unlock(&mut self) {
        self.locked = false;
    }

    fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>, FileError> {
        Ok(self.files.get(name).cloned())
    }

    fn replace(&mut self, name: &str, bytes: &[u8]) -> Result<(), FileError> {
        self.ops += 1;
        let hit = self.fail_at == Some(self.ops);
        if hit && !self.lose_ack {
            return Err(FileError::new("injected failure"));
        }
        self.files.insert(name.into(), bytes.to_vec());
        if hit {
            return Err(FileError::new("injected failure after the rename"));
        }
        Ok(())
    }

    fn remove(&mut self, name: &str) -> Result<(), FileError> {
        self.ops += 1;
        if self.fail_at == Some(self.ops) {
            return Err(FileError::new("injected failure"));
        }
        self.files.remove(name);
        Ok(())
    }

    fn list(&mut self) -> Result<Vec<String>, FileError> {
        Ok(self.files.keys().cloned().collect())
    }
}
