// SPDX-License-Identifier: MPL-2.0
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
};

use top_core::ngcd::CARD_LEN;

use super::atomic_replace;

/// The lock file stays at a stable inode across both atomic replacements.
pub(super) struct ProfileCard {
    lock: File,
    generation_path: PathBuf,
    expected: u64,
}

impl ProfileCard {
    pub(super) fn open(path: &Path) -> io::Result<(Self, Option<Vec<u8>>)> {
        let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        fs::create_dir_all(parent)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("srm.lock"))?;
        let generation_path = path.with_extension("srm.generation");
        lock_exclusive(&lock)?;
        let expected = read_generation(&generation_path)?;
        let initial = super::read_optional(path)?;
        if let Some(bytes) = &initial
            && bytes.len() != CARD_LEN
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Neo Geo CD memory card must be {CARD_LEN} bytes, got {}",
                    bytes.len()
                ),
            ));
        }
        unlock(&lock)?;
        Ok((
            Self {
                lock,
                generation_path,
                expected,
            },
            initial,
        ))
    }

    pub(super) fn replace(&mut self, path: &Path, image: &[u8]) -> io::Result<()> {
        lock_exclusive(&self.lock)?;
        let result = self.replace_locked(path, image);
        let unlock = unlock(&self.lock);
        result.and(unlock)
    }

    fn replace_locked(&mut self, path: &Path, image: &[u8]) -> io::Result<()> {
        if read_generation(&self.generation_path)? != self.expected {
            return Err(io::Error::other(CardConflict));
        }
        // Reserve the generation before replacing the card. If the second
        // rename fails, this writer can retry and older writers still detach.
        let next = self
            .expected
            .checked_add(1)
            .ok_or_else(|| io::Error::other("memory-card generation exhausted"))?;
        let reserved = atomic_replace(&self.generation_path, &next.to_le_bytes());
        // A directory sync can fail after the rename has already succeeded.
        if reserved.is_ok()
            || read_generation(&self.generation_path).is_ok_and(|generation| generation == next)
        {
            self.expected = next;
        }
        reserved?;
        atomic_replace(path, image)
    }
}

#[cfg(any(unix, windows))]
fn lock_exclusive(file: &File) -> io::Result<()> {
    fs2::FileExt::lock_exclusive(file)
}

#[cfg(any(unix, windows))]
fn unlock(file: &File) -> io::Result<()> {
    fs2::FileExt::unlock(file)
}

#[cfg(not(any(unix, windows)))]
fn lock_exclusive(_: &File) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(not(any(unix, windows)))]
fn unlock(_: &File) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

fn read_generation(path: &Path) -> io::Result<u64> {
    match super::read_optional(path)? {
        None => Ok(0),
        Some(bytes) => {
            let bytes = bytes.try_into().map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidData, "invalid memory-card generation")
            })?;
            Ok(u64::from_le_bytes(bytes))
        }
    }
}

#[derive(Debug)]
pub(super) struct CardConflict;

impl std::fmt::Display for CardConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("another session advanced the shared memory card")
    }
}

impl std::error::Error for CardConflict {}
