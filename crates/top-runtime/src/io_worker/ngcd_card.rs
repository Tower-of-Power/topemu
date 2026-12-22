// SPDX-License-Identifier: MPL-2.0
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
};

use top_core::ngcd::{CARD_LEN, Profile};

use super::atomic_replace;

fn card_path(save_dir: &Path, profile: Profile) -> PathBuf {
    save_dir.join(top_session::ngcd_card_filename(profile))
}

/// Returns `true` when the shared Neo Geo CD memory card for `profile` is
/// absent or contains 8 KiB of zeroes. Reads the card file directly without
/// creating lock or generation sidecar files.
///
/// # Errors
/// Returns `InvalidData` if the card file exists with a length other than
/// 8 KiB, or any host I/O error other than `NotFound`.
pub fn ngcd_card_is_blank(save_dir: &Path, profile: Profile) -> io::Result<bool> {
    let path = card_path(save_dir, profile);
    match super::read_optional(&path)? {
        None => Ok(true),
        Some(bytes) if bytes.len() != CARD_LEN => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "Neo Geo CD memory card must be {CARD_LEN} bytes, got {}",
                bytes.len()
            ),
        )),
        Some(bytes) => Ok(top_core::ngcd::is_blank_card(&bytes)),
    }
}

/// Atomically persist a prepared Neo Geo CD memory-card image only while the
/// shared card for `profile` is still absent or all-zero.
///
/// # Errors
/// Returns `AlreadyExists` if the card is no longer blank, `InvalidData` if
/// the existing card has an unexpected size, or any lock or filesystem error.
pub fn save_prepared_ngcd_card_if_blank(
    save_dir: &Path,
    profile: Profile,
    image: &[u8; CARD_LEN],
) -> io::Result<PathBuf> {
    if !ngcd_card_is_blank(save_dir, profile)? {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Neo Geo CD memory card is not blank",
        ));
    }
    let path = card_path(save_dir, profile);
    let (mut card, _) = ProfileCard::open(&path)?;
    card.replace_if_blank(&path, image)?;
    Ok(path)
}

/// The lock file stays at a stable inode across both atomic replacements.
pub(super) struct ProfileCard {
    lock: File,
    generation_path: PathBuf,
    expected: u64,
    pcfx: Option<top_core::pcfx::PcfxSaveStore>,
    length: usize,
}

impl ProfileCard {
    pub(super) fn open(path: &Path) -> io::Result<(Self, Option<Vec<u8>>)> {
        Self::open_sized(path, CARD_LEN, |len| {
            format!("Neo Geo CD memory card must be {CARD_LEN} bytes, got {len}")
        })
    }

    pub(super) fn open_sized(
        path: &Path,
        expected_len: usize,
        length_error: impl FnOnce(u64) -> String,
    ) -> io::Result<(Self, Option<Vec<u8>>)> {
        Self::open_store(path, None, expected_len, length_error)
    }

    pub(super) fn open_pcfx(
        path: &Path,
        store: top_core::pcfx::PcfxSaveStore,
    ) -> io::Result<(Self, Option<Vec<u8>>)> {
        Self::open_store(path, Some(store), store.capacity(), |found| {
            Self::pcfx_length_error(store, found)
        })
    }

    fn open_store(
        path: &Path,
        pcfx: Option<top_core::pcfx::PcfxSaveStore>,
        expected_len: usize,
        length_error: impl FnOnce(u64) -> String,
    ) -> io::Result<(Self, Option<Vec<u8>>)> {
        let extension = if pcfx.is_some() { "bkp" } else { "srm" };
        let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        fs::create_dir_all(parent)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension(format!("{extension}.lock")))?;
        let generation_path = path.with_extension(format!("{extension}.generation"));
        lock_exclusive(&lock)?;
        let expected = read_generation(&generation_path)?;
        let initial = Self::read_image(path, expected_len, length_error)?;
        unlock(&lock)?;
        Ok((
            Self {
                lock,
                generation_path,
                expected,
                pcfx,
                length: expected_len,
            },
            initial,
        ))
    }

    fn read_image(
        path: &Path,
        len: usize,
        length_error: impl FnOnce(u64) -> String,
    ) -> io::Result<Option<Vec<u8>>> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let mut bytes = Vec::with_capacity(len);
        (&file).take(len as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() != len {
            let observed = bytes.len() as u64;
            let size = file
                .metadata()
                .map_or(observed, |meta| meta.len().max(observed));
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                length_error(size),
            ));
        }
        Ok(Some(bytes))
    }

    fn read_shared_image(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        Self::read_image(path, self.length, |found| {
            format!("Shared save must be {} bytes, got {found}", self.length)
        })
    }

    fn pcfx_length_error(store: top_core::pcfx::PcfxSaveStore, found: u64) -> String {
        format!(
            "{} must be {} bytes, got {found}",
            store.name(),
            store.capacity()
        )
    }

    pub(super) fn replace(
        &mut self,
        path: &Path,
        image: &[u8],
        replace: impl FnOnce(&Path, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        lock_exclusive(&self.lock)?;
        let result = self.replace_locked(path, image, replace);
        let unlock = unlock(&self.lock);
        result.and(unlock)
    }

    pub(super) fn replace_if_blank(
        &mut self,
        path: &Path,
        image: &[u8; CARD_LEN],
    ) -> io::Result<()> {
        lock_exclusive(&self.lock)?;
        let result = self.replace_if_blank_locked(path, image);
        let unlock = unlock(&self.lock);
        result.and(unlock)
    }

    fn replace_if_blank_locked(&mut self, path: &Path, image: &[u8; CARD_LEN]) -> io::Result<()> {
        if let Some(bytes) = super::read_optional(path)? {
            if bytes.len() != CARD_LEN {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "Neo Geo CD memory card must be {CARD_LEN} bytes, got {}",
                        bytes.len()
                    ),
                ));
            }
            if !top_core::ngcd::is_blank_card(&bytes) {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "Neo Geo CD memory card is not blank",
                ));
            }
        }
        self.replace_locked(path, image, atomic_replace)
    }

    fn replace_locked(
        &mut self,
        path: &Path,
        image: &[u8],
        replace: impl FnOnce(&Path, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        if read_generation(&self.generation_path)? != self.expected {
            let primary = if self.pcfx.is_none() {
                self.read_shared_image(path)?
            } else {
                None
            };
            return Err(io::Error::other(CardConflict {
                pcfx: self.pcfx,
                primary,
            }));
        }
        if let Some(store) = self.pcfx {
            if image.len() != store.capacity() {
                return Err(io::Error::from(io::ErrorKind::InvalidInput));
            }
            Self::read_image(path, store.capacity(), |found| {
                Self::pcfx_length_error(store, found)
            })?;
        } else {
            if image.len() != self.length {
                return Err(io::Error::from(io::ErrorKind::InvalidInput));
            }
            self.read_shared_image(path)?;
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
        replace(path, image)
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
pub(crate) struct CardConflict {
    pcfx: Option<top_core::pcfx::PcfxSaveStore>,
    primary: Option<Vec<u8>>,
}

impl CardConflict {
    pub(crate) fn primary(&self) -> Option<&[u8]> {
        self.primary.as_deref()
    }
}

impl std::fmt::Display for CardConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(store) = self.pcfx {
            write!(
                f,
                "another session advanced the shared PC-FX {} backup",
                store.name()
            )
        } else {
            f.write_str("another session advanced the shared memory card")
        }
    }
}

impl std::error::Error for CardConflict {}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::ngcd::{Board, Region};

    const CDZ_JP: Profile = Profile {
        board: Board::Cdz,
        region: Region::Japan,
    };

    #[test]
    fn ngcd_card_is_blank_reports_absent_zero_nonzero_and_invalid_lengths() {
        let dir = tempfile::tempdir().unwrap();
        let path = card_path(dir.path(), CDZ_JP);

        assert!(ngcd_card_is_blank(dir.path(), CDZ_JP).unwrap());
        assert!(!path.with_extension("srm.lock").exists());
        assert!(!path.with_extension("srm.generation").exists());

        fs::write(&path, [0u8; CARD_LEN]).unwrap();
        assert!(ngcd_card_is_blank(dir.path(), CDZ_JP).unwrap());

        let mut non_blank = [0u8; CARD_LEN];
        non_blank[2] = 0x02;
        fs::write(&path, non_blank).unwrap();
        assert!(!ngcd_card_is_blank(dir.path(), CDZ_JP).unwrap());

        fs::write(&path, [0u8; 4]).unwrap();
        assert_eq!(
            ngcd_card_is_blank(dir.path(), CDZ_JP).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn save_prepared_ngcd_card_writes_atomically_and_refuses_non_blank_card() {
        let dir = tempfile::tempdir().unwrap();
        let path = card_path(dir.path(), CDZ_JP);
        let generation_path = path.with_extension("srm.generation");

        let mut prepared = [0u8; CARD_LEN];
        prepared[2] = 0x02;
        let saved = save_prepared_ngcd_card_if_blank(dir.path(), CDZ_JP, &prepared).unwrap();
        assert_eq!(saved, path);
        assert_eq!(fs::read(&path).unwrap(), prepared);
        assert_eq!(read_generation(&generation_path).unwrap(), 1);
        assert!(!ngcd_card_is_blank(dir.path(), CDZ_JP).unwrap());

        let mut other = [0u8; CARD_LEN];
        other[2] = 0x06;
        let error = save_prepared_ngcd_card_if_blank(dir.path(), CDZ_JP, &other).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&path).unwrap(), prepared);
        assert_eq!(read_generation(&generation_path).unwrap(), 1);

        // Replacing an explicit all-zero card succeeds and advances generation.
        fs::write(&path, [0u8; CARD_LEN]).unwrap();
        let saved = save_prepared_ngcd_card_if_blank(dir.path(), CDZ_JP, &other).unwrap();
        assert_eq!(saved, path);
        assert_eq!(fs::read(&path).unwrap(), other);
        assert_eq!(read_generation(&generation_path).unwrap(), 2);
    }
}
