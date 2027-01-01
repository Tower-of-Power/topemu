// SPDX-License-Identifier: MPL-2.0
//! Optional host storage for one game's mounted media. The 2 GiB ceiling
//! covers the extra file bytes held across the whole set, including overlay
//! spools and uncompressed MMI members. Existing decoded audio, metadata and
//! decoder cache limits are independent. If a member will not fit or cannot
//! be copied, it and subsequent members stream normally. No partial copy is
//! published. A discarded probe returns its allocation to the same budget.

use std::{
    fs::File,
    io::{self, Cursor, Read, Seek, SeekFrom},
    sync::{Arc, Mutex},
};

use top_activity::small_step;

use super::error::DiscError;
use super::import::{ImportOptions, ensure_running};

const COPY_CHUNK: usize = 64 * 1024;
const LIMIT: u64 = 2 * 1024 * 1024 * 1024;

/// Why part of a game still needs streaming.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PreloadFallback {
    /// The sum of the mounted sources would exceed 2 GiB.
    Limit,
    /// Reserving memory or reading the complete source failed.
    Unavailable,
}

#[derive(Debug, Default)]
struct Budget {
    used: u64,
    fallback: Option<PreloadFallback>,
}

/// Share one of these across all disc imports for a single launch.
#[derive(Clone, Debug, Default)]
pub struct GamePreload(Arc<Mutex<Budget>>);

impl GamePreload {
    fn budget(&self) -> std::sync::MutexGuard<'_, Budget> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The first reason the game could not be fully preloaded, if any.
    #[must_use]
    pub fn fallback(&self) -> Option<PreloadFallback> {
        self.budget().fallback
    }

    pub(super) fn file(
        preload: Option<&Self>,
        file: &mut File,
        len: u64,
        options: &ImportOptions<'_>,
    ) -> Result<Option<Arc<RamBytes>>, DiscError> {
        let Some(game) = preload else {
            return Ok(None);
        };
        ensure_running(options)?;
        if file.rewind().is_err() {
            game.budget()
                .fallback
                .get_or_insert(PreloadFallback::Unavailable);
            return Ok(None);
        }
        game.copy(len, file, options)
    }

    pub(crate) fn reserve(&self, len: u64) -> Option<RamBytes> {
        let (mut bytes, size) = self.allocate(len)?;
        bytes.data.resize(size, 0);
        Some(bytes)
    }

    fn allocate(&self, len: u64) -> Option<(RamBytes, usize)> {
        {
            let mut budget = self.budget();
            if budget.fallback.is_some() {
                return None;
            }
            if len > LIMIT - budget.used {
                budget.fallback = Some(PreloadFallback::Limit);
                return None;
            }
            budget.used += len;
        }
        let mut bytes = RamBytes {
            data: Vec::new(),
            budget: self.clone(),
            len,
        };
        let size = usize::try_from(len).ok()?; // LIMIT fits even on 32-bit hosts.
        if bytes.data.try_reserve_exact(size).is_ok() {
            return Some((bytes, size));
        }
        self.budget()
            .fallback
            .get_or_insert(PreloadFallback::Unavailable);
        None
    }

    pub(crate) fn load(&self, len: u64, input: impl Read) -> Option<Arc<RamBytes>> {
        // Embedded MMI members have no cancellation callback.
        self.copy(len, input, &ImportOptions::new()).ok().flatten()
    }

    fn copy(
        &self,
        len: u64,
        mut input: impl Read,
        options: &ImportOptions<'_>,
    ) -> Result<Option<Arc<RamBytes>>, DiscError> {
        let Some((mut bytes, size)) = self.allocate(len) else {
            return Ok(None);
        };
        let _step = small_step!(Files, "Load {len} bytes of the game into memory");
        // Touch only the next chunk so cancelling also stops zero filling.
        while bytes.data.len() < size {
            ensure_running(options)?;
            let start = bytes.data.len();
            top_activity::progress(start as u64, len);
            bytes.data.resize(size.min(start + COPY_CHUNK), 0);
            if input.read_exact(&mut bytes.data[start..]).is_err() {
                ensure_running(options)?;
                self.budget()
                    .fallback
                    .get_or_insert(PreloadFallback::Unavailable);
                return Ok(None);
            }
        }
        ensure_running(options)?;
        Ok(Some(Arc::new(bytes)))
    }
}

#[derive(Debug)]
pub(crate) struct RamBytes {
    pub(crate) data: Vec<u8>,
    budget: GamePreload,
    len: u64,
}

impl Drop for RamBytes {
    fn drop(&mut self) {
        self.budget.budget().used -= self.len;
    }
}

/// A fresh cursor for each decoder, including retries after a corrupt hunk.
pub(super) enum ImageReader {
    File(File),
    Ram(Cursor<SharedBytes>),
}

pub(super) struct SharedBytes(pub Arc<RamBytes>);

impl AsRef<[u8]> for SharedBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0.data
    }
}

impl ImageReader {
    pub fn new(
        mut file: File,
        len: u64,
        preload: Option<&GamePreload>,
        options: &ImportOptions<'_>,
    ) -> Result<Self, DiscError> {
        Ok(match GamePreload::file(preload, &mut file, len, options)? {
            Some(data) => Self::memory(data),
            None => Self::File(file),
        })
    }

    pub fn memory(data: Arc<RamBytes>) -> Self {
        Self::Ram(Cursor::new(SharedBytes(data)))
    }
}

impl Read for ImageReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::File(file) => file.read(buf),
            Self::Ram(cursor) => cursor.read(buf),
        }
    }
}

impl Seek for ImageReader {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        match self {
            Self::File(file) => file.seek(from),
            Self::Ram(cursor) => cursor.seek(from),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preload_cap_rejects_oversized_and_combined_sources_before_reading() {
        let game = GamePreload::default();
        assert!(game.load(LIMIT + 1, std::io::empty()).is_none());
        assert_eq!(game.fallback(), Some(PreloadFallback::Limit));
        let game = GamePreload::default();
        let first = game.load(1, &[1][..]).unwrap();
        assert!(game.load(LIMIT, std::io::empty()).is_none());
        assert_eq!(game.fallback(), Some(PreloadFallback::Limit));
        assert_eq!(game.budget().used, 1);
        drop(first);
        assert_eq!(game.budget().used, 0);
    }

    #[test]
    fn preload_cancellation_stops_between_chunks_and_releases_budget() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let game = GamePreload::default();
        let checked = AtomicBool::new(false);
        let cancel = || checked.swap(true, Ordering::Relaxed);
        let mut input = Cursor::new(vec![1; 3 * COPY_CHUNK]);
        let result = game.copy(
            3 * COPY_CHUNK as u64,
            &mut input,
            &ImportOptions::cancelling(&cancel),
        );
        assert_eq!(
            result.unwrap_err().kind(),
            crate::disc::ErrorKind::Cancelled
        );
        assert_eq!(input.position(), COPY_CHUNK as u64);
        assert_eq!(game.budget().used, 0);
        assert_eq!(game.fallback(), None);
    }

    #[test]
    fn preload_short_read_discards_the_incomplete_buffer() {
        let game = GamePreload::default();
        assert!(game.load(8, &[1, 2][..]).is_none());
        assert_eq!(game.fallback(), Some(PreloadFallback::Unavailable));
        assert_eq!(game.budget().used, 0);
    }
}
