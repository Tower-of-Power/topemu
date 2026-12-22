// SPDX-License-Identifier: MPL-2.0
//! Source rows of one Atari 2600 program: which file and line produced the bytes
//! at a place. A row is keyed by its image offset when the importer knows one and
//! by its 13-bit bus address otherwise.

use super::{MAX_FILES, MAX_ROWS, Place};
use alloc::{
    collections::BTreeMap,
    string::{String, ToString},
    vec::Vec,
};

/// A row as an importer found it.
pub(super) struct RawRow {
    pub file: String,
    pub line: u32,
    pub place: Place,
    /// Bytes the row covers. At least one.
    pub len: u32,
}

#[derive(Clone, Debug)]
struct Row {
    address: u16,
    len: u32,
    file: usize,
    line: u32,
}

/// Source coordinates and breakpoint places for one program.
#[derive(Clone, Debug, Default)]
pub struct SourceMap {
    pub(super) full_bus: bool,
    files: Vec<String>,
    paths: BTreeMap<String, usize>,
    rows: Vec<Row>,
    /// Row index by image offset of its first byte.
    image: BTreeMap<u32, usize>,
    /// Row index by bus address of its first byte, for rows with no image offset.
    bus: BTreeMap<u16, usize>,
    /// Places of every row of a file line, in import order.
    lines: BTreeMap<(usize, u32), Vec<Place>>,
    /// What a host read of the source files, by recorded path: the text, or
    /// why there is none.
    texts: BTreeMap<String, Result<String, String>>,
}

impl SourceMap {
    /// The row that covers the byte a program counter points at. `image` is the
    /// image offset of that byte when the caller knows it, which separates the
    /// banks that share one bus address.
    #[must_use]
    pub fn line_for(&self, address: u32, image: Option<u32>) -> Option<(&str, u32)> {
        let row = &self.rows[self.row_for(address, image)?];
        Some((&self.files[row.file], row.line))
    }

    /// A key for the line [`Self::line_for`] names: equal keys are the same file
    /// and line, and it is meaningful only for this map.
    #[must_use]
    pub fn line_key(&self, address: u32, image: Option<u32>) -> Option<(usize, u32)> {
        let row = &self.rows[self.row_for(address, image)?];
        Some((row.file, row.line))
    }

    fn row_for(&self, address: u32, image: Option<u32>) -> Option<usize> {
        if let Some(offset) = image {
            let (&start, &row) = self.image.range(..=offset).next_back()?;
            let distance = offset - start;
            let info = &self.rows[row];
            (distance < info.len
                && (!self.full_bus
                    || u32::from(info.address).checked_add(distance) == Some(address)))
            .then_some(row)
        } else {
            let address = if self.full_bus {
                u16::try_from(address).ok()?
            } else {
                Place::new(address, None).address
            };
            let (&start, &row) = self.bus.range(..=address).next_back()?;
            (u32::from(address - start) < self.rows[row].len).then_some(row)
        }
    }

    /// The places of every row of this exact file and line.
    #[must_use]
    pub fn places_for(&self, file: &str, line: u32) -> Vec<Place> {
        self.code_at_or_after(file, line)
            .filter(|(actual, _)| *actual == line)
            .map_or_else(Vec::new, |(_, places)| places.to_vec())
    }

    /// The first line at or after `line` that has code, and the places of its rows.
    #[must_use]
    pub fn code_at_or_after(&self, file: &str, line: u32) -> Option<(u32, &[Place])> {
        let file = *self.paths.get(file)?;
        let (&(owner, actual), places) = self.lines.range((file, line)..).next()?;
        (owner == file).then_some((actual, places.as_slice()))
    }

    /// The recorded path, or the one file whose path ends with `file` after a
    /// separator, such as a base name.
    #[must_use]
    pub fn resolve_file(&self, file: &str) -> Option<&str> {
        if let Some((path, _)) = self.paths.get_key_value(file) {
            return Some(path);
        }
        let mut matches = self.paths.keys().filter(|path| {
            path.strip_suffix(file)
                .is_some_and(|prefix| prefix.ends_with(['/', '\\']))
        });
        let path = matches.next()?;
        matches.next().is_none().then_some(path.as_str())
    }

    /// Every file that has at least one row.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.paths.keys().map(String::as_str)
    }

    #[must_use]
    pub fn has_data(&self) -> bool {
        !self.rows.is_empty()
    }

    /// Record the text of a source file, or why a host could not read it. The
    /// importers never read source text: the host does, from the recorded paths
    /// in [`Self::files`].
    pub fn set_text(&mut self, file: &str, text: Result<String, String>) {
        self.texts.insert(file.to_string(), text);
    }

    /// The text of a recorded source file, or the reason a host gave for having none.
    /// `None` when the host recorded nothing for it.
    #[must_use]
    pub fn text(&self, file: &str) -> Option<Result<&str, &str>> {
        self.texts
            .get(file)
            .map(|text| text.as_ref().map(String::as_str).map_err(String::as_str))
    }

    pub(super) fn append(&mut self, rows: Vec<RawRow>) -> Result<(), String> {
        if self.rows.len() + rows.len() > MAX_ROWS {
            return Err("too many source rows".to_string());
        }
        let new_files = rows
            .iter()
            .map(|row| row.file.as_str())
            .filter(|file| !self.paths.contains_key(*file))
            .collect::<alloc::collections::BTreeSet<_>>();
        if self.files.len() + new_files.len() > MAX_FILES {
            return Err("too many source files".to_string());
        }
        for row in rows {
            // The first row at a byte wins, so a macro expansion cannot hide
            // the line that defined the code.
            let taken = match row.place.image {
                Some(offset) => self.image.contains_key(&offset),
                None => self.bus.contains_key(&row.place.address),
            };
            if taken {
                continue;
            }
            let file = self.file_id(row.file);
            let index = self.rows.len();
            match row.place.image {
                Some(offset) => self.image.insert(offset, index),
                None => self.bus.insert(row.place.address, index),
            };
            self.lines
                .entry((file, row.line))
                .or_default()
                .push(row.place);
            self.rows.push(Row {
                address: row.place.address,
                len: row.len.max(1),
                file,
                line: row.line,
            });
        }
        Ok(())
    }

    fn file_id(&mut self, path: String) -> usize {
        if let Some(&id) = self.paths.get(&path) {
            return id;
        }
        let id = self.files.len();
        self.paths.insert(path.clone(), id);
        self.files.push(path);
        id
    }
}
