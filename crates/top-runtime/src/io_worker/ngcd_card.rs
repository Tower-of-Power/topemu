// SPDX-License-Identifier: MPL-2.0
use std::{
    fs::{self, File, OpenOptions},
    io,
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
        length_error: impl FnOnce(usize) -> String,
    ) -> io::Result<(Self, Option<Vec<u8>>)> {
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
            && bytes.len() != expected_len
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                length_error(bytes.len()),
            ));
        }
        unlock(&lock)?;
        Ok((
            Self {
                lock,
                generation_path,
                expected,
                length: expected_len,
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
        self.replace_locked(path, image)
    }

    fn replace_locked(&mut self, path: &Path, image: &[u8]) -> io::Result<()> {
        let primary = read_image(path, self.length)?;
        if read_generation(&self.generation_path)? != self.expected {
            return Err(io::Error::other(CardConflict(primary)));
        }
        if image.len() != self.length {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "wrong shared save size",
            ));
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

fn read_image(path: &Path, length: usize) -> io::Result<Option<Vec<u8>>> {
    let image = super::read_optional(path)?;
    if let Some(bytes) = &image
        && bytes.len() != length
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Shared save must be {length} bytes, got {}", bytes.len()),
        ));
    }
    Ok(image)
}

#[derive(Debug)]
pub(crate) struct CardConflict(Option<Vec<u8>>);

impl CardConflict {
    pub(crate) fn primary(&self) -> Option<&[u8]> {
        self.0.as_deref()
    }
}

impl std::fmt::Display for CardConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("another session advanced the shared save")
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
