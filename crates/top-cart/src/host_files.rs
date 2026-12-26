// SPDX-License-Identifier: MPL-2.0
//! Deterministic, bounded in-core virtual file store for development cartridges
//! (Skunkboard and GameDrive, #2713).
//!
//! No host filesystem I/O occurs inside this module: initial files are preloaded
//! at construction in sorted order, mutations live inside a page-stamped
//! [`MemBlock`], and callers export a sorted snapshot for confirmed host sync.
//!
//! ## Page-0 layout (`0..4096`)
//!
//! ```text
//! $0000..$09FF   32 directory entries of 80 bytes each:
//!                  +0..64   normalized UTF-8 relative path, zero-padded
//!                  +64      path length (0 = unused, 1..=64 = active)
//!                  +65..68  reserved (0)
//!                  +68..72  arena byte offset (u32 BE)
//!                  +72..76  file length (u32 BE)
//!                  +76..80  reserved arena capacity (u32 BE)
//! $0A00..$0FFF   1,536 bytes of board-private scratch (e.g. Skunkboard typed
//!                input queue or GameDrive staging buffers)
//! $1000..$80FFF  512 KiB flat file data arena
//! ```

use alloc::{
    boxed::Box,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt;
use top_state::{MemBlock, MemClass, MemId, Pod};

/// Maximum number of files held simultaneously in the virtual store.
pub const MAX_FILES: usize = 32;
/// Maximum byte length of a normalized relative path.
pub const MAX_NAME_LEN: usize = 64;
/// Reserved header page before the flat file data arena.
pub const HEADER_LEN: usize = 4096;
/// Maximum combined file payload bytes stored in the arena.
pub const DATA_LEN: usize = 512 * 1024;
/// Total `MemBlock` size (header page + data arena).
pub const BLOCK_LEN: usize = HEADER_LEN + DATA_LEN;
/// Maximum bytes in a Skunkboard typed-input line (excluding trailing NUL).
pub const MAX_LINE_LEN: usize = 255;
/// Maximum number of queued Skunkboard typed-input lines.
pub const MAX_INPUT_LINES: usize = 4;

const ENTRY_LEN: usize = 80;
const MAX_FILES_U8: u8 = 32;
const _: () = assert!(MAX_FILES == 32 && MAX_FILES_U8 == 32);
/// Start of board-private scratch inside page 0 (`1,536` bytes available).
const AUX_OFFSET: usize = MAX_FILES * ENTRY_LEN;
const AUX_LEN: usize = HEADER_LEN - AUX_OFFSET;

/// Validation errors when constructing a preload image or queueing input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostFileError {
    NotAttached,
    InvalidPath,
    DuplicatePath,
    TooManyFiles,
    StoreFull,
    InvalidInputLine,
    TooManyInputLines,
}

impl fmt::Display for HostFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            Self::NotAttached => "virtual host file store is not attached",
            Self::InvalidPath => "invalid virtual host file path",
            Self::DuplicatePath => "duplicate virtual host file path",
            Self::TooManyFiles => "too many virtual host files",
            Self::StoreFull => "virtual host file store capacity exceeded",
            Self::InvalidInputLine => "invalid Skunkboard input line",
            Self::TooManyInputLines => "too many Skunkboard input lines",
        };
        f.write_str(msg)
    }
}

impl core::error::Error for HostFileError {}

/// Strict path jail for a relative file path inside the virtual store.
///
/// Rejects empty paths, paths over [`MAX_NAME_LEN`], non-UTF-8 bytes, NUL and
/// ASCII control characters, drive/colon prefixes (`:`), leading or trailing
/// slashes, empty segments (`//`), `.` and `..`. Normalizes `\` to `/`.
#[must_use]
pub fn normalize_file_path(raw: &[u8]) -> Option<String> {
    if raw.is_empty() || raw.len() > MAX_NAME_LEN {
        return None;
    }
    if raw.iter().any(|&b| b < 0x20 || b == 0x7f || b == b':') {
        return None;
    }
    let text = core::str::from_utf8(raw).ok()?;
    let normalized = text.replace('\\', "/");
    if normalized.starts_with('/') || normalized.ends_with('/') {
        return None;
    }
    for segment in normalized.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return None;
        }
    }
    if normalized.len() > MAX_NAME_LEN {
        return None;
    }
    Some(normalized)
}

/// Strict path jail for a directory query: `""` denotes the root directory;
/// any non-empty path must pass [`normalize_file_path`].
#[must_use]
pub fn normalize_dir_path(raw: &[u8]) -> Option<String> {
    if raw.is_empty() {
        return Some(String::new());
    }
    normalize_file_path(raw)
}

/// Directories are implicit. A file cannot also contain another file.
fn is_parent(parent: &str, path: &str) -> bool {
    path.strip_prefix(parent)
        .is_some_and(|tail| tail.starts_with('/'))
}

/// Validate a Skunkboard typed-input line (no NUL or line breaks, bounded by
/// [`MAX_LINE_LEN`]).
#[must_use]
pub fn normalize_input_line(raw: &[u8]) -> Option<Vec<u8>> {
    if raw.len() > MAX_LINE_LEN || raw.iter().any(|&b| b == 0 || b == b'\r' || b == b'\n') {
        return None;
    }
    Some(raw.to_vec())
}

/// Validated, deterministically sorted initial file set for a development
/// cartridge's virtual host store.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostFileImage {
    files: Box<[(String, Box<[u8]>)]>,
}

impl HostFileImage {
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Validate, bound-check, and sort `entries` lexicographically by
    /// normalized path so the store layout is independent of host filesystem
    /// order.
    ///
    /// # Errors
    /// Rejects invalid or duplicate paths, or sets exceeding [`MAX_FILES`] or
    /// [`DATA_LEN`].
    pub fn from_entries<S: AsRef<str>, B: AsRef<[u8]>>(
        entries: &[(S, B)],
    ) -> Result<Self, HostFileError> {
        if entries.len() > MAX_FILES {
            return Err(HostFileError::TooManyFiles);
        }
        let mut sorted = Vec::with_capacity(entries.len());
        let mut total = 0usize;
        for (name, data) in entries {
            let path =
                normalize_file_path(name.as_ref().as_bytes()).ok_or(HostFileError::InvalidPath)?;
            let bytes = data.as_ref();
            total = total
                .checked_add(bytes.len())
                .filter(|&sum| sum <= DATA_LEN)
                .ok_or(HostFileError::StoreFull)?;
            sorted.push((path, bytes.to_vec().into_boxed_slice()));
        }
        sorted.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
        for (index, (path, _)) in sorted.iter().enumerate() {
            if index > 0 && sorted[index - 1].0 == *path {
                return Err(HostFileError::DuplicatePath);
            }
            if sorted[..index]
                .iter()
                .any(|(name, _)| is_parent(name, path))
            {
                return Err(HostFileError::InvalidPath);
            }
        }
        Ok(Self {
            files: sorted.into_boxed_slice(),
        })
    }

    #[must_use]
    pub fn entries(&self) -> &[(String, Box<[u8]>)] {
        &self.files
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

/// Small `Pod` scalar state of [`HostFiles`], embedded inside the cartridge's
/// saved state struct.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct HostFilesState {
    #[id(1)]
    pub attached: bool,
    /// Advances on every guest file mutation.
    #[id(2)]
    pub generation: u64,
    /// Number of populated directory entries (`0..=MAX_FILES`).
    #[id(3)]
    pub file_count: u8,
    /// High-water byte mark inside the data arena (`0..=DATA_LEN`).
    #[id(4)]
    pub used_bytes: u32,
}

impl HostFilesState {
    pub const DETACHED: Self = Self {
        attached: false,
        generation: 0,
        file_count: 0,
        used_bytes: 0,
    };

    #[must_use]
    pub const fn valid(&self) -> bool {
        if !self.attached {
            return self.generation == 0 && self.file_count == 0 && self.used_bytes == 0;
        }
        self.file_count <= MAX_FILES_U8 && (self.used_bytes as usize) <= DATA_LEN
    }
}

/// Decoded directory entry from page 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub name: String,
    pub offset: u32,
    pub len: u32,
    pub cap: u32,
}

/// Live deterministic virtual file store backed by a single [`MemBlock`].
pub struct HostFiles {
    pub memory: MemBlock,
}

impl HostFiles {
    /// Allocate and populate a store from `initial`.
    ///
    /// # Panics
    /// Never panics on a validated [`HostFileImage`]; internal assertions
    /// enforce that file count and byte lengths fit within [`MAX_FILES`] and
    /// [`DATA_LEN`].
    #[must_use]
    pub fn new(id: MemId, initial: &HostFileImage) -> (Self, HostFilesState) {
        let mut store = Self {
            memory: MemBlock::new(id, MemClass::Volatile, BLOCK_LEN),
        };
        let mut state = HostFilesState {
            attached: true,
            generation: 0,
            file_count: 0,
            used_bytes: 0,
        };
        for (slot, (name, bytes)) in initial.entries().iter().enumerate() {
            let offset = state.used_bytes;
            let len = u32::try_from(bytes.len()).expect("validated against DATA_LEN");
            let data_start = HEADER_LEN + offset as usize;
            let wrote_data = store.memory.write(data_start, bytes);
            debug_assert!(wrote_data);
            store.write_entry(
                u8::try_from(slot).expect("validated against MAX_FILES"),
                name,
                offset,
                len,
                len,
            );
            state.file_count += 1;
            state.used_bytes += len;
        }
        (store, state)
    }

    fn write_entry(&mut self, slot: u8, name: &str, offset: u32, len: u32, cap: u32) {
        let mut raw = [0u8; ENTRY_LEN];
        let name_bytes = name.as_bytes();
        let name_len = name_bytes.len().min(MAX_NAME_LEN);
        raw[..name_len].copy_from_slice(&name_bytes[..name_len]);
        raw[64] = u8::try_from(name_len).unwrap_or(0);
        raw[68..72].copy_from_slice(&offset.to_be_bytes());
        raw[72..76].copy_from_slice(&len.to_be_bytes());
        raw[76..80].copy_from_slice(&cap.to_be_bytes());
        let base = usize::from(slot) * ENTRY_LEN;
        let written = self.memory.write(base, &raw);
        debug_assert!(written);
    }

    pub(crate) fn entry(&self, slot: u8) -> Option<Entry> {
        let index = usize::from(slot);
        if index >= MAX_FILES {
            return None;
        }
        let base = index * ENTRY_LEN;
        let raw = self.memory.bytes().get(base..base + ENTRY_LEN)?;
        let name_len = usize::from(raw[64]);
        if name_len == 0 || name_len > MAX_NAME_LEN {
            return None;
        }
        let name = core::str::from_utf8(&raw[..name_len]).ok()?.to_string();
        let offset = u32::from_be_bytes([raw[68], raw[69], raw[70], raw[71]]);
        let len = u32::from_be_bytes([raw[72], raw[73], raw[74], raw[75]]);
        let cap = u32::from_be_bytes([raw[76], raw[77], raw[78], raw[79]]);
        let end = offset.checked_add(cap)?;
        if len > cap || (end as usize) > DATA_LEN {
            return None;
        }
        Some(Entry {
            name,
            offset,
            len,
            cap,
        })
    }

    pub(crate) fn find(&self, state: &HostFilesState, path: &str) -> Option<u8> {
        (0..state.file_count).find(|&slot| self.entry(slot).is_some_and(|e| e.name == path))
    }

    /// Create a brand-new empty file; returns `None` if it already exists or
    /// the table is full.
    pub(crate) fn create_new(&mut self, state: &mut HostFilesState, path: &str) -> Option<u8> {
        if usize::from(state.file_count) >= MAX_FILES {
            return None;
        }
        for slot in 0..state.file_count {
            let name = self.entry(slot)?.name;
            if name == path || is_parent(&name, path) || is_parent(path, &name) {
                return None;
            }
        }
        let slot = state.file_count;
        self.write_entry(slot, path, state.used_bytes, 0, 0);
        state.file_count += 1;
        state.generation = state.generation.wrapping_add(1);
        Some(slot)
    }

    /// Create a file or truncate an existing file to length 0.
    pub(crate) fn create_or_truncate(
        &mut self,
        state: &mut HostFilesState,
        path: &str,
    ) -> Option<u8> {
        if let Some(slot) = self.find(state, path) {
            let entry = self.entry(slot)?;
            if entry.offset + entry.cap == state.used_bytes {
                state.used_bytes = entry.offset;
            }
            self.write_entry(slot, &entry.name, state.used_bytes, 0, 0);
            state.generation = state.generation.wrapping_add(1);
            return Some(slot);
        }
        self.create_new(state, path)
    }

    /// Read up to `out.len()` bytes starting at `pos`. Returns the number of
    /// bytes read.
    pub(crate) fn read_at(&self, slot: u8, pos: u32, out: &mut [u8]) -> usize {
        let Some(entry) = self.entry(slot) else {
            return 0;
        };
        if pos >= entry.len {
            return 0;
        }
        let avail = (entry.len - pos) as usize;
        let count = avail.min(out.len());
        let start = HEADER_LEN + entry.offset as usize + pos as usize;
        let Some(src) = self.memory.bytes().get(start..start + count) else {
            return 0;
        };
        out[..count].copy_from_slice(src);
        count
    }

    pub(crate) fn read_byte(&self, slot: u8, pos: u32) -> Option<u8> {
        let mut buf = [0u8; 1];
        (self.read_at(slot, pos, &mut buf) == 1).then_some(buf[0])
    }

    /// Move the growing file to the end. Count its new size only once, even
    /// when there is no space for a second copy in the arena. Stage all reads
    /// before moving any bytes, so a failed allocation leaves the card intact.
    fn move_to_end(&mut self, count: u8, slot: u8, growing: &Entry, need: u32) -> Option<u32> {
        let mut entries = Vec::new();
        let mut total = need as usize;
        for other in (0..count).filter(|&other| other != slot) {
            let entry = self.entry(other)?;
            total += entry.len as usize;
            if total > DATA_LEN {
                return None;
            }
            let start = HEADER_LEN + entry.offset as usize;
            let data = self.memory.bytes()[start..start + entry.len as usize].to_vec();
            entries.push((other, entry, data));
        }
        let start = HEADER_LEN + growing.offset as usize;
        let prefix = self.memory.bytes()[start..start + growing.len as usize].to_vec();
        let mut offset = 0;
        for (other, entry, data) in entries {
            let written = self.memory.write(HEADER_LEN + offset as usize, &data);
            debug_assert!(written);
            self.write_entry(other, &entry.name, offset, entry.len, entry.len);
            offset += entry.len;
        }
        let written = self.memory.write(HEADER_LEN + offset as usize, &prefix);
        debug_assert!(written);
        Some(offset)
    }

    /// Write `data` at `pos` inside `slot`, extending or relocating the file
    /// if needed. Returns `false` (leaving the store unchanged) if capacity
    /// would exceed [`DATA_LEN`].
    pub(crate) fn write_at(
        &mut self,
        state: &mut HostFilesState,
        slot: u8,
        pos: u32,
        data: &[u8],
    ) -> bool {
        let Some(entry) = self.entry(slot) else {
            return false;
        };
        let Ok(write_len) = u32::try_from(data.len()) else {
            return false;
        };
        let Some(end_pos) = pos.checked_add(write_len) else {
            return false;
        };
        let new_len = entry.len.max(end_pos);
        if (new_len as usize) > DATA_LEN {
            return false;
        }
        let mut offset = entry.offset;
        if new_len > entry.cap {
            // GameDrive streams one byte per port access. Once a file is at
            // the tail, extending it in place costs no more copies.
            if entry.offset + entry.cap != state.used_bytes
                || offset as usize + new_len as usize > DATA_LEN
            {
                let Some(tail) = self.move_to_end(state.file_count, slot, &entry, new_len) else {
                    return false;
                };
                offset = tail;
            }
            state.used_bytes = offset + new_len;
        }
        let start = HEADER_LEN + offset as usize;
        if pos > entry.len {
            let filled =
                self.memory
                    .fill(start + entry.len as usize, (pos - entry.len) as usize, 0);
            debug_assert!(filled);
        }
        let written = self.memory.write(start + pos as usize, data);
        debug_assert!(written);
        if new_len != entry.len {
            self.write_entry(slot, &entry.name, offset, new_len, new_len.max(entry.cap));
        }
        state.generation = state.generation.wrapping_add(1);
        true
    }

    /// Deterministic sorted snapshot of all files currently in the store.
    #[must_use]
    pub fn export_files(&self, state: &HostFilesState) -> Vec<(String, Vec<u8>)> {
        let mut out = Vec::with_capacity(usize::from(state.file_count));
        for slot in 0..state.file_count {
            if let Some(entry) = self.entry(slot)
                && let Some(path) = normalize_file_path(entry.name.as_bytes())
                && let Some(start) = HEADER_LEN.checked_add(entry.offset as usize)
                && let Some(end) = start.checked_add(entry.len as usize)
                && let Some(bytes) = self.memory.bytes().get(start..end)
            {
                out.push((path, bytes.to_vec()));
            }
        }
        out.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
        out
    }

    /// Deterministically sorted directory listing for `dir` (`""` for root, or
    /// a normalized relative directory path). Returns `(entry_name, size)` for
    /// immediate children (files directly in `dir`).
    #[must_use]
    pub(crate) fn list_dir(&self, state: &HostFilesState, dir: &str) -> Vec<(String, u32)> {
        let mut out = Vec::new();
        for slot in 0..state.file_count {
            let Some(entry) = self.entry(slot) else {
                continue;
            };
            let child = if dir.is_empty() {
                (!entry.name.contains('/')).then_some(entry.name.as_str())
            } else {
                entry
                    .name
                    .strip_prefix(dir)
                    .and_then(|rest| rest.strip_prefix('/'))
                    .filter(|rest| !rest.contains('/'))
            };
            if let Some(name) = child {
                out.push((name.to_string(), entry.len));
            }
        }
        out.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
        out
    }

    pub(crate) fn aux_bytes(&self, offset: usize, len: usize) -> Option<&[u8]> {
        let end = offset.checked_add(len)?;
        if end > AUX_LEN {
            return None;
        }
        self.memory
            .bytes()
            .get(AUX_OFFSET + offset..AUX_OFFSET + end)
    }

    pub(crate) fn write_aux(&mut self, offset: usize, data: &[u8]) -> bool {
        let Some(end) = offset.checked_add(data.len()) else {
            return false;
        };
        if end > AUX_LEN {
            return false;
        }
        self.memory.write(AUX_OFFSET + offset, data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn test_id() -> MemId {
        MemId {
            path: [6, 1, 0, 0],
            key: 18,
        }
    }

    #[test]
    fn path_jail_rejects_traversal_absolute_drive_and_control_bytes() {
        for bad in [
            b"".as_slice(),
            b"/",
            b"\\",
            b"/etc/passwd",
            b"\\windows\\win.ini",
            b"foo/",
            b"foo//bar",
            b".",
            b"..",
            b"a/../b",
            b"../secret",
            b"a/./b",
            b"C:file.bin",
            b"C:/file.bin",
            b"bad\0name",
            b"bad\nname",
            b"bad\x01name",
            b"bad\x7fname",
            &[b'a'; MAX_NAME_LEN + 1],
        ] {
            assert_eq!(
                normalize_file_path(bad),
                None,
                "expected rejection for {bad:?}"
            );
        }
        assert_eq!(
            normalize_file_path(b"save.bin").as_deref(),
            Some("save.bin")
        );
        assert_eq!(
            normalize_file_path(b"sub\\data.bin").as_deref(),
            Some("sub/data.bin")
        );
        assert_eq!(normalize_dir_path(b"").as_deref(), Some(""));
        assert_eq!(normalize_dir_path(b".."), None);
    }

    #[test]
    fn preload_sorts_deterministically_and_enforces_bounds() {
        let a = HostFileImage::from_entries(&[("z.txt", b"last".as_slice()), ("a.txt", b"first")])
            .unwrap();
        let b = HostFileImage::from_entries(&[("a.txt", b"first".as_slice()), ("z.txt", b"last")])
            .unwrap();
        assert_eq!(a, b);
        assert_eq!(a.entries()[0].0, "a.txt");
        assert_eq!(a.entries()[1].0, "z.txt");

        assert_eq!(
            HostFileImage::from_entries(&[("a.txt", b"1".as_slice()), ("a.txt", b"2")]),
            Err(HostFileError::DuplicatePath)
        );
        assert_eq!(
            HostFileImage::from_entries(&[("../escape", b"1".as_slice())]),
            Err(HostFileError::InvalidPath)
        );
        let too_big = vec![0u8; DATA_LEN + 1];
        assert_eq!(
            HostFileImage::from_entries(&[("big.bin", too_big.as_slice())]),
            Err(HostFileError::StoreFull)
        );
    }

    #[test]
    fn gamedrive_relocating_a_non_tail_file_preserves_both_patterns() {
        let initial =
            HostFileImage::from_entries(&[("a", b"0123456789"), ("b", b"abcdefghij")]).unwrap();
        let (mut store, mut state) = HostFiles::new(test_id(), &initial);
        assert!(store.write_at(&mut state, 0, 10, b"XYZ"));
        assert_eq!(
            store.export_files(&state),
            vec![
                ("a".into(), b"0123456789XYZ".to_vec()),
                ("b".into(), b"abcdefghij".to_vec())
            ]
        );
    }

    #[test]
    fn skunkboard_regrowth_after_truncation_cannot_alias_a_relocated_file() {
        let initial = HostFileImage::from_entries(&[
            ("a", b"old head".as_slice()),
            ("b", b"middle"),
            ("c", b"tail"),
        ])
        .unwrap();
        let (mut store, mut state) = HostFiles::new(test_id(), &initial);
        assert_eq!(store.create_or_truncate(&mut state, "a"), Some(0));
        assert!(store.write_at(&mut state, 2, 4, b"!"));
        assert!(store.write_at(&mut state, 1, 6, b"?"));
        assert!(store.write_at(&mut state, 0, 2, b"new"));
        assert_eq!(
            store.export_files(&state),
            vec![
                ("a".into(), b"\0\0new".to_vec()),
                ("b".into(), b"middle?".to_vec()),
                ("c".into(), b"tail!".to_vec())
            ]
        );
    }

    #[test]
    fn gamedrive_rejects_file_directory_collisions_at_launch_and_on_create() {
        assert_eq!(
            HostFileImage::from_entries(&[("a", b"x"), ("a-1", b"y"), ("a/b", b"z")]),
            Err(HostFileError::InvalidPath),
        );
        let initial = HostFileImage::from_entries(&[("a/b", b"x"), ("c", b"y")]).unwrap();
        let (mut store, mut state) = HostFiles::new(test_id(), &initial);
        let before = state;
        assert_eq!(store.create_new(&mut state, "a"), None);
        assert_eq!(store.create_or_truncate(&mut state, "c/d"), None);
        assert_eq!(state, before);
        assert_eq!(store.create_new(&mut state, "a/bb"), Some(2));
    }

    #[test]
    fn skunkboard_growth_reclaims_truncated_space_and_refuses_overflow_atomically() {
        let initial =
            HostFileImage::from_entries(&[("a", vec![1; DATA_LEN - 3]), ("b", vec![2; 3])])
                .unwrap();
        let (mut store, mut state) = HostFiles::new(test_id(), &initial);
        let before = store.memory.bytes().to_vec();
        let old = state;
        assert!(!store.write_at(&mut state, 0, old.used_bytes - 3, b"z"));
        assert_eq!(store.memory.bytes(), before);
        assert_eq!(state, old);
        store.create_or_truncate(&mut state, "b").unwrap();
        assert!(store.write_at(&mut state, 0, old.used_bytes - 3, b"xyz"));
        assert_eq!(store.read_byte(0, old.used_bytes - 1), Some(b'z'));
        assert_eq!(store.read_byte(1, 0), None);
    }

    #[test]
    fn write_grow_compact_and_list_dir_work_deterministically() {
        let initial = HostFileImage::from_entries(&[
            ("b.bin", b"hello".as_slice()),
            ("dir/c.bin", b"child"),
            ("a.bin", b"top"),
        ])
        .unwrap();
        let (mut store, mut state) = HostFiles::new(test_id(), &initial);
        assert!(state.valid());

        let slot = store.find(&state, "b.bin").unwrap();
        assert!(store.write_at(&mut state, slot, 5, b" world"));
        let mut out = [0u8; 16];
        let n = store.read_at(slot, 0, &mut out);
        assert_eq!(&out[..n], b"hello world");

        // Repeatedly grow/truncate to verify compaction reclaims dead arena space.
        let chunk = vec![0x5a; 200 * 1024];
        let big = store.create_or_truncate(&mut state, "big.bin").unwrap();
        for _ in 0..4 {
            let slot = store.create_or_truncate(&mut state, "big.bin").unwrap();
            assert_eq!(slot, big);
            assert!(store.write_at(&mut state, big, 0, &chunk));
        }

        assert_eq!(
            store.list_dir(&state, ""),
            vec![
                ("a.bin".to_string(), 3),
                ("b.bin".to_string(), 11),
                ("big.bin".to_string(), 200 * 1024),
            ]
        );
        assert_eq!(
            store.list_dir(&state, "dir"),
            vec![("c.bin".to_string(), 5)]
        );
    }
}
