// SPDX-License-Identifier: MPL-2.0
//! Bank-qualified C source locations and host-resolved source text.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec::Vec,
};

use core::ops::RangeInclusive;

use super::{GbSymbolAddress, ImportError};

pub(super) const MAX_PATH: usize = 4096;
pub(super) const MAX_ROWS: usize = 262_144;
const MAX_FILES: usize = 4096;
const MAX_SOURCE_BYTES: usize = 8 * 1024 * 1024;
const MAX_LINE_BYTES: u16 = 32;

pub(super) type RawRows<'a> = BTreeMap<GbSymbolAddress, (&'a str, u32)>;

/// Host source lookup. Implementations should resolve paths beside the
/// cartridge or sidecar and reject symlinks that escape that directory.
pub trait SourceResolver {
    fn read_source(&mut self, relative_path: &str) -> Option<String>;
}

impl<F: FnMut(&str) -> Option<String>> SourceResolver for F {
    fn read_source(&mut self, relative_path: &str) -> Option<String> {
        self(relative_path)
    }
}

/// A one-based line of C source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceLocation<'a> {
    pub file: &'a str,
    pub line: u32,
}

struct Row {
    file: usize,
    line: u32,
    len: u16,
}

/// Source line table and optional source text for one cartridge.
#[derive(Default)]
pub struct GbSourceMap {
    rows: BTreeMap<GbSymbolAddress, Row>,
    paths: BTreeMap<String, usize>,
    files: Vec<(String, Option<String>)>,
}

impl GbSourceMap {
    pub(super) fn add(&mut self, rows: RawRows<'_>) -> Result<usize, ImportError> {
        let files = rows
            .values()
            .map(|&(file, _)| file)
            .filter(|file| !self.paths.contains_key(*file))
            .collect::<BTreeSet<_>>();
        let count = rows.len();
        if self.rows.len() + count > MAX_ROWS || self.files.len() + files.len() > MAX_FILES {
            return Err(ImportError::SizeLimit);
        }
        for file in files {
            self.paths.insert(String::from(file), self.files.len());
            self.files.push((String::from(file), None));
        }
        let mut rows = rows.into_iter().peekable();
        while let Some((address, (file, line))) = rows.next() {
            let len = rows.peek().map_or(1, |(next, _)| {
                if address.same_window(*next) {
                    (next.addr - address.addr).min(MAX_LINE_BYTES)
                } else {
                    1
                }
            });
            self.rows.insert(
                address,
                Row {
                    file: self.paths[file],
                    line,
                    len,
                },
            );
        }
        Ok(count)
    }

    #[must_use]
    pub fn has_data(&self) -> bool {
        !self.rows.is_empty()
    }

    /// Find a source line at the specified bank and address.
    #[must_use]
    pub fn line_for(&self, address: GbSymbolAddress) -> Option<SourceLocation<'_>> {
        let (&start, row) = self.rows.range(..=address).next_back()?;
        if !start.same_window(address) || address.addr - start.addr >= row.len {
            return None;
        }
        Some(SourceLocation {
            file: &self.files.get(row.file)?.0,
            line: row.line,
        })
    }

    /// Mapped ranges for one file and a window of source lines.
    pub fn ranges<'a>(
        &'a self,
        file: &str,
        lines: RangeInclusive<u32>,
    ) -> impl Iterator<Item = (GbSymbolAddress, u16, u32)> + 'a {
        let file = self.paths.get(file).copied();
        self.rows.iter().filter_map(move |(&address, row)| {
            (file == Some(row.file) && lines.contains(&row.line))
                .then_some((address, row.len, row.line))
        })
    }

    /// Cached text for the exact path reported by a source mapping.
    #[must_use]
    pub fn text(&self, file: &str) -> Option<&str> {
        self.files.get(*self.paths.get(file)?)?.1.as_deref()
    }

    pub(super) fn load(&mut self, resolver: &mut dyn SourceResolver) -> Vec<String> {
        let mut missing = Vec::new();
        let mut available = MAX_SOURCE_BYTES;
        for (path, text) in &mut self.files {
            *text = if safe_source_path(path) {
                resolver
                    .read_source(path)
                    .filter(|text| text.len() <= available)
            } else {
                None
            };
            if let Some(text) = text {
                available -= text.len();
            } else {
                missing.push(path.clone());
            }
        }
        missing
    }
}

fn safe_source_path(path: &str) -> bool {
    !path.starts_with(['/', '\\'])
        && !path.contains([':', '\0'])
        && !path.split(['/', '\\']).any(|part| part == "..")
        && path.rsplit_once('.').is_some_and(|(_, extension)| {
            extension.eq_ignore_ascii_case("c") || extension.eq_ignore_ascii_case("h")
        })
}
