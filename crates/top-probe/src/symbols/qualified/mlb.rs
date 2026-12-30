// SPDX-License-Identifier: MPL-2.0
//! Bind Mesen label rows to one checked window and write them back.
//! See [`crate::mlb`] for the text format.

use super::{Import, LabelKind, MAX_ALIASES, MAX_ROWS, QualifiedSymbols};
use crate::{
    mlb::{self, MlbLabel},
    symbols::SourceLines,
};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    vec::Vec,
};
use top_host_api::evidence::{LocationScope, QualifiedLocation};

/// What the label index cannot hold: extents, comments and unnamed rows.
#[derive(Clone, Debug)]
pub(super) struct Note {
    at: QualifiedLocation,
    /// Bytes covered after the first one.
    extra: u64,
    name: Option<String>,
    comment: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MlbImport {
    pub loaded: usize,
    /// Valid rows of another memory type or without an address in the window.
    pub skipped: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MlbExport {
    pub text: String,
    pub rows: usize,
    /// Labels whose name or address the format cannot hold.
    pub omitted: usize,
}

fn locate(scope: LocationScope, bus: bool, offset: u32) -> Option<QualifiedLocation> {
    let offset = u64::from(offset);
    if bus {
        return scope.at(offset);
    }
    let unit = u64::from(scope.unit().get());
    let delta = offset.checked_sub(scope.physical_start())?;
    if delta % unit != 0 {
        return None;
    }
    scope.at(scope.logical().start.checked_add(delta / unit)?)
}

fn project(space: &str, at: QualifiedLocation, extra: u64) -> Option<(u32, u32)> {
    let (first, extra) = if mlb::is_bus(space) {
        (at.logical(), extra / u64::from(at.scope().unit().get()))
    } else {
        (at.physical_offset(), extra)
    };
    let last = first.checked_add(extra)?;
    Some((u32::try_from(first).ok()?, u32::try_from(last).ok()?))
}

impl QualifiedSymbols {
    /// Replace the user bindings of one window with the rows of a Mesen label
    /// file. `space` is the memory type that the window's store has in the
    /// file. A type ending in `Memory` counts the CPU's logical addresses,
    /// any other counts physical bytes of the store.
    ///
    /// # Errors
    /// Malformed or oversized input, or no row for this window. All previous
    /// bindings stay intact.
    pub fn load_mlb(
        &mut self,
        scope: LocationScope,
        space: &str,
        origin: &str,
        text: &str,
    ) -> Result<MlbImport, String> {
        let prior = self.admit(scope, origin, text.len())?;
        let space = mlb::space_name(space).ok_or("invalid MLB memory type")?;
        let bus = mlb::is_bus(space);
        let unit = u64::from(scope.unit().get());
        let rows = mlb::parse(text).map_err(|error| format!("{origin}:{error}"))?;
        let mut skipped = 0;
        let mut notes = Vec::new();
        let mut aliases = BTreeMap::new();
        for row in rows {
            let at = (row.space == space)
                .then(|| locate(scope, bus, row.first))
                .flatten();
            let Some(at) = at else {
                skipped += 1;
                continue;
            };
            let count = aliases.entry(at).or_insert(0_usize);
            *count += 1;
            if *count > MAX_ALIASES || prior + notes.len() >= MAX_ROWS {
                return Err(format!("{origin}: too many aliases or symbols"));
            }
            let extra = u64::from(row.last - row.first);
            notes.push(Note {
                at,
                extra: if bus { extra * unit } else { extra },
                name: row.name,
                comment: row.comment,
            });
        }
        if notes.is_empty() {
            return Err(format!(
                "{origin}: no {space} symbols in this mapping ({skipped} rows skipped)"
            ));
        }
        let loaded = notes.len();
        self.remove_user_labels(&BTreeSet::from([scope]));
        for note in &notes {
            if let Some(name) = &note.name {
                self.insert(note.at, LabelKind::ScopedUser, name, origin);
            }
        }
        self.imports.insert(
            scope,
            Import {
                rows: loaded,
                bytes: text.len(),
                lines: SourceLines::linear(),
                notes,
                sizes: BTreeMap::new(),
            },
        );
        Ok(MlbImport { loaded, skipped })
    }

    /// Rows of this window whose range, comment or missing name only a label
    /// file can hold.
    #[must_use]
    pub fn mlb_only_rows(&self, scope: LocationScope) -> usize {
        self.imports.get(&scope).map_or(0, |import| {
            import
                .notes
                .iter()
                .filter(|note| note.extra != 0 || note.name.is_none() || note.comment.is_some())
                .count()
        })
    }

    /// Write the user bindings of one window as a canonical Mesen label file,
    /// whatever format they came from. Extents and comments survive from a
    /// label file import. Flat, documented and generated names stay out.
    ///
    /// # Errors
    /// An invalid memory type.
    pub fn export_mlb(&self, scope: LocationScope, space: &str) -> Result<MlbExport, String> {
        let space = mlb::space_name(space).ok_or("invalid MLB memory type")?;
        let mut rows = BTreeSet::new();
        let mut noted = BTreeSet::new();
        let mut omitted = 0;
        let mut add = |at, extra, name: Option<&str>, comment: Option<&String>| {
            let range = project(space, at, extra);
            if let Some((first, last)) = range
                && name.is_none_or(mlb::valid_name)
            {
                rows.insert(MlbLabel {
                    space: space.into(),
                    first,
                    last,
                    name: name.map(String::from),
                    comment: comment.cloned(),
                });
            } else {
                omitted += 1;
            }
        };
        for note in self.imports.get(&scope).into_iter().flat_map(|i| &i.notes) {
            add(
                note.at,
                note.extra,
                note.name.as_deref(),
                note.comment.as_ref(),
            );
            if let Some(name) = note.name.as_deref() {
                noted.insert((note.at, name));
            }
        }
        let window = scope.logical();
        if let (Some(first), Some(last)) = (scope.at(window.start), scope.at(window.end - 1)) {
            for (&at, labels) in self.labels.range(first..=last) {
                for label in labels {
                    if label.kind == LabelKind::ScopedUser && !noted.contains(&(at, &*label.name)) {
                        add(at, 0, Some(&label.name), None);
                    }
                }
            }
        }
        Ok(MlbExport {
            text: mlb::write(&rows)?,
            rows: rows.len(),
            omitted,
        })
    }
}
