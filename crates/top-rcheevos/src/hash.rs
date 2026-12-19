// SPDX-License-Identifier: MPL-2.0
//! Content hashing helpers wrapping `vendor/rcheevos/include/rc_hash.h`.

use core::fmt;
use std::ffi::CString;

use crate::ffi;

/// Special CD track selectors from `rc_hash.h`.
pub mod cd_track {
    pub const FIRST_DATA: u32 = u32::MAX;
    pub const LAST: u32 = u32::MAX - 1;
    pub const LARGEST: u32 = u32::MAX - 2;
    pub const FIRST_OF_SECOND_SESSION: u32 = u32::MAX - 3;
}

/// Errors produced by content hashing calls.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HashError {
    /// Input path contained an interior NUL byte.
    InvalidPath,
    /// `rcheevos` could not generate a hash for the given console and input.
    GenerationFailed,
}

impl fmt::Display for HashError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPath => f.write_str("path contains an interior NUL byte"),
            Self::GenerationFailed => f.write_str("rcheevos failed to generate content hash"),
        }
    }
}

impl std::error::Error for HashError {}

/// Opaque handle identifying a file opened by a [`FileReader`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct FileHandle(pub usize);

/// Opaque handle identifying a disc track opened by a [`CdReader`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct TrackHandle(pub usize);

/// Custom file-reader interface bridged to `rc_hash_filereader_t`.
///
/// All callbacks are invoked inside `catch_unwind` at the FFI boundary so a
/// Rust panic cannot unwind across C frames.
pub trait FileReader {
    /// Opens `path_utf8`, returning `None` if the file cannot be opened.
    fn open(&mut self, path_utf8: &str) -> Option<FileHandle>;
    /// Repositions the read cursor using standard `fseek` `origin` values
    /// (`0 = SEEK_SET`, `1 = SEEK_CUR`, `2 = SEEK_END`).
    fn seek(&mut self, handle: FileHandle, offset: i64, origin: i32);
    /// Returns the current read offset within `handle`.
    fn tell(&mut self, handle: FileHandle) -> i64;
    /// Reads up to `buf.len()` bytes into `buf`, returning bytes actually read.
    fn read(&mut self, handle: FileHandle, buf: &mut [u8]) -> usize;
    /// Closes `handle`.
    fn close(&mut self, handle: FileHandle);
}

/// Custom CD/disc-reader interface bridged to `rc_hash_cdreader_t`.
///
/// All callbacks are invoked inside `catch_unwind` at the FFI boundary so a
/// Rust panic cannot unwind across C frames.
pub trait CdReader {
    /// Opens `track` (1-based index or [`cd_track`] sentinel) from `path_utf8`.
    fn open_track(&mut self, path_utf8: &str, track: u32) -> Option<TrackHandle>;
    /// Reads up to `buf.len()` bytes starting at absolute `sector`.
    fn read_sector(&mut self, handle: TrackHandle, sector: u32, buf: &mut [u8]) -> usize;
    /// Closes `handle`.
    fn close_track(&mut self, handle: TrackHandle);
    /// Returns the absolute sector index of the first sector in `handle`.
    fn first_track_sector(&mut self, handle: TrackHandle) -> u32;
}

/// Computes the `RetroAchievements` MD5 hash of an in-memory ROM buffer.
///
/// # Errors
///
/// Returns [`HashError::GenerationFailed`] if `rcheevos` rejects the buffer or
/// console ID.
pub fn hash_from_buffer(console_id: u32, data: &[u8]) -> Result<String, HashError> {
    ffi::hash_from_buffer(console_id, data)
}

/// Computes the `RetroAchievements` MD5 hash of a file on disk using the default
/// stdio file reader (and default CD reader for disc consoles).
///
/// # Errors
///
/// Returns [`HashError::InvalidPath`] if `path` contains an interior NUL byte,
/// or [`HashError::GenerationFailed`] if hashing fails.
pub fn hash_from_file(console_id: u32, path: &str) -> Result<String, HashError> {
    let c_path = CString::new(path).map_err(|_| HashError::InvalidPath)?;
    ffi::hash_from_file(console_id, &c_path)
}

/// Computes the `RetroAchievements` MD5 hash using custom panic-safe
/// [`FileReader`] and optional [`CdReader`] callbacks.
///
/// `rcheevos`'s `rc_hash_filereader_open_file_handler` carries no userdata
/// pointer, so readers are installed in a scoped thread-local slot for the
/// duration of the synchronous call and restored even on panic or error.
///
/// # Errors
///
/// Returns [`HashError::InvalidPath`] if `path` contains an interior NUL byte,
/// or [`HashError::GenerationFailed`] if hashing fails.
pub fn hash_from_file_with_readers(
    console_id: u32,
    path: &str,
    file_reader: Option<&mut dyn FileReader>,
    cd_reader: Option<&mut dyn CdReader>,
) -> Result<String, HashError> {
    let c_path = CString::new(path).map_err(|_| HashError::InvalidPath)?;
    ffi::hash_with_readers(console_id, &c_path, None, file_reader, cd_reader)
}

/// Computes the `RetroAchievements` MD5 hash of a buffer associated with a
/// virtual filename (e.g., an archive member), optionally using custom readers.
///
/// # Errors
///
/// Returns [`HashError::InvalidPath`] if `path` contains an interior NUL byte,
/// or [`HashError::GenerationFailed`] if hashing fails.
pub fn hash_from_buffer_with_path(
    console_id: u32,
    path: &str,
    data: &[u8],
    file_reader: Option<&mut dyn FileReader>,
    cd_reader: Option<&mut dyn CdReader>,
) -> Result<String, HashError> {
    let c_path = CString::new(path).map_err(|_| HashError::InvalidPath)?;
    ffi::hash_with_readers(console_id, &c_path, Some(data), file_reader, cd_reader)
}
