// SPDX-License-Identifier: MPL-2.0
//! Identity of a member while it is being read.
//!
//! The stamp is length, device, inode and the hash of the bytes consumed.
//! Modification time is not part of the comparison: a timestamp-only change
//! with the same bytes still publishes.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use sha2::{Digest, Sha256};

use super::error::{DiscError, ErrorKind};

/// Bytes and identity compared before a disc is published.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct SourceStamp {
    pub len: u64,
    pub dev: u64,
    pub ino: u64,
    pub hash: [u8; 32],
}

/// True when both passes saw the same file and the same bytes.
#[must_use]
pub(crate) fn same_source(left: &SourceStamp, right: &SourceStamp) -> bool {
    left.len == right.len
        && left.dev == right.dev
        && left.ino == right.ino
        && left.hash == right.hash
}

/// Unix identity is device and inode. Other targets compare the canonical path.
#[must_use]
pub(crate) fn same_member(left: (u64, u64, &Path), right: (u64, u64, &Path)) -> bool {
    #[cfg(unix)]
    {
        let _ = (left.2, right.2);
        left.0 == right.0 && left.1 == right.1
    }
    #[cfg(not(unix))]
    {
        let _ = (left.0, left.1, right.0, right.1);
        left.2 == right.2
    }
}

/// Device and inode from an open descriptor. Both are zero off Unix.
#[must_use]
pub(crate) fn device_inode(meta: &std::fs::Metadata) -> (u64, u64) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        (0, 0)
    }
}

/// Sequential reader over an already-open file. Every accepted byte is hashed.
pub(crate) struct HashingFile<'a, R = File> {
    file: &'a mut R,
    path: &'a Path,
    hasher: Sha256,
    read: u64,
    len: u64,
    probe: &'a [u8],
}

impl<'a, R: Read + Seek> HashingFile<'a, R> {
    /// Seek to the start of `file` and hash from there.
    ///
    /// `probe` is the prefix observed on this same descriptor. A mismatch is
    /// [`ErrorKind::SourceChanged`].
    pub(crate) fn start(
        file: &'a mut R,
        path: &'a Path,
        len: u64,
        probe: &'a [u8],
    ) -> Result<Self, DiscError> {
        file.seek(SeekFrom::Start(0))
            .map_err(|error| io_error(path, "seek member", &error))?;
        Ok(Self {
            file,
            path,
            hasher: Sha256::new(),
            read: 0,
            len,
            probe,
        })
    }

    #[must_use]
    pub(crate) fn consumed(&self) -> u64 {
        self.read
    }

    pub(crate) fn remaining(&self) -> u64 {
        self.len - self.read
    }

    pub(crate) fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), DiscError> {
        let need = u64::try_from(buf.len()).map_err(|_| overflow("member read"))?;
        let next = self
            .read
            .checked_add(need)
            .ok_or_else(|| overflow("member read"))?;
        if next > self.len {
            return Err(changed(self.path, "read past the declared length"));
        }
        match self.file.read_exact(buf) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
                return Err(changed(self.path, "member shrank during import"));
            }
            Err(error) => return Err(io_error(self.path, "read member", &error)),
        }
        if let Ok(start) = usize::try_from(self.read)
            && start < self.probe.len()
        {
            let compared = (self.probe.len() - start).min(buf.len());
            if buf[..compared] != self.probe[start..start + compared] {
                return Err(changed(self.path, "member prefix changed during import"));
            }
        }
        self.hasher.update(buf);
        self.read = next;
        Ok(())
    }

    pub(crate) fn skip(&mut self, mut count: u64) -> Result<(), DiscError> {
        let mut buf = [0u8; 8192];
        let cap = u64::try_from(buf.len()).map_err(|_| overflow("member skip"))?;
        while count > 0 {
            let step = usize::try_from(count.min(cap)).map_err(|_| overflow("member skip"))?;
            self.read_exact(&mut buf[..step])?;
            count -= u64::try_from(step).map_err(|_| overflow("member skip"))?;
        }
        Ok(())
    }

    /// Hash any unread tail and require the descriptor to be at EOF.
    pub(crate) fn finish(&mut self) -> Result<[u8; 32], DiscError> {
        if self.read < self.len {
            let rest = self.len - self.read;
            self.skip(rest)?;
        }
        self.expect_eof()?;
        Ok(self.hasher.clone().finalize().into())
    }

    /// Hash `len` bytes from offset 0 again, on this same descriptor.
    pub(crate) fn replay(&mut self) -> Result<[u8; 32], DiscError> {
        self.file
            .seek(SeekFrom::Start(0))
            .map_err(|error| io_error(self.path, "seek member", &error))?;
        let mut hasher = Sha256::new();
        let mut left = self.len;
        let mut buf = [0u8; 8192];
        let cap = u64::try_from(buf.len()).map_err(|_| overflow("member replay"))?;
        while left > 0 {
            let step = usize::try_from(left.min(cap)).map_err(|_| overflow("member replay"))?;
            match self.file.read_exact(&mut buf[..step]) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
                    return Err(changed(self.path, "member shrank during import"));
                }
                Err(error) => return Err(io_error(self.path, "read member", &error)),
            }
            hasher.update(&buf[..step]);
            left -= u64::try_from(step).map_err(|_| overflow("member replay"))?;
        }
        self.expect_eof()?;
        Ok(hasher.finalize().into())
    }

    fn expect_eof(&mut self) -> Result<(), DiscError> {
        let mut extra = [0u8; 1];
        match self.file.read(&mut extra) {
            Ok(0) => Ok(()),
            Ok(_) => Err(changed(self.path, "member grew during import")),
            Err(error) => Err(io_error(self.path, "read member", &error)),
        }
    }
}

impl<R: Read + Seek> Read for HashingFile<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = buf
            .len()
            .min(usize::try_from(self.len - self.read).unwrap_or(usize::MAX));
        self.read_exact(&mut buf[..count])
            .map_err(io::Error::other)?;
        Ok(count)
    }
}

fn overflow(stage: &str) -> DiscError {
    DiscError::new(
        ErrorKind::ArithmeticOverflow,
        format!("overflow during {stage}"),
    )
}

fn changed(path: &Path, detail: &str) -> DiscError {
    DiscError::new(
        ErrorKind::SourceChanged,
        format!("{}: {detail}", path.display()),
    )
}

fn io_error(path: &Path, operation: &str, error: &io::Error) -> DiscError {
    DiscError::new(
        ErrorKind::Io,
        format!("{}: {operation}: {error}", path.display()),
    )
}

#[cfg(test)]
mod tests {
    use super::{SourceStamp, same_source};

    fn stamp(len: u64, dev: u64, ino: u64, byte: u8) -> SourceStamp {
        SourceStamp {
            len,
            dev,
            ino,
            hash: [byte; 32],
        }
    }

    #[test]
    fn same_bytes_match_without_mtime() {
        assert!(same_source(&stamp(4, 1, 2, 9), &stamp(4, 1, 2, 9)));
    }

    #[test]
    fn one_bit_length_or_identity_differs() {
        let base = stamp(4, 1, 2, 9);
        assert!(!same_source(&base, &stamp(5, 1, 2, 9)));
        assert!(!same_source(&base, &stamp(4, 8, 2, 9)));
        assert!(!same_source(&base, &stamp(4, 1, 3, 9)));
        assert!(!same_source(&base, &stamp(4, 1, 2, 8)));
    }
}
