// SPDX-License-Identifier: MPL-2.0
//! Bind a linked SH-2 ELF to every window that shows its storage, all of them
//! or none.

use super::{
    Import, MAX_ALIASES, MAX_BYTES, MAX_ROWS, Pending, Provenance, QualifiedSymbols, valid_origin,
};
use crate::symbols::{
    SourceLines,
    sh2::{Entry, Sh2Elf, Sh2Window},
    source::{self, Budget, EmptyRow},
};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec::Vec,
};
use top_host_api::evidence::{LocationScope, QualifiedLocation};

/// Source rows in all windows of one table. A row can appear at its cached and
/// its cache-through address.
const MAX_SOURCE_ROWS: usize = 2 * source::MAX_ROWS;

/// What an ELF import bound.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ElfImport {
    /// Symbols bound in at least one window.
    pub loaded: usize,
    /// Symbols without storage in any window, or with an unusable name.
    pub skipped: usize,
    /// Windows whose imported labels and source rows were replaced.
    pub windows: usize,
    /// Source rows over all of those windows.
    pub source_rows: usize,
}

/// One validated window, not yet visible to lookups.
struct Ready<'a> {
    scope: LocationScope,
    pending: Vec<Pending<'a>>,
    sizes: BTreeMap<u64, Vec<(String, u32)>>,
    lines: SourceLines,
    bytes: usize,
}

impl<'a> Ready<'a> {
    fn new(
        scope: LocationScope,
        sources: &[Sh2Window],
        origin: &'a str,
        elf: &'a Sh2Elf,
        empty: &[EmptyRow],
        left: &mut Budget,
    ) -> Result<Self, String> {
        let before = left.bytes;
        let mut rows: Vec<(QualifiedLocation, &'a Entry)> = Vec::new();
        let mut lines = SourceLines::linear();
        for overlap in sources.iter().filter_map(|source| source.overlap()) {
            for entry in elf.entries_in(&overlap.linked) {
                let logical = overlap.target + (entry.address - overlap.linked.start);
                rows.extend(scope.at(u64::from(logical)).map(|at| (at, entry)));
            }
            elf.source()
                .copy_window(overlap.linked, overlap.target, empty, &mut lines, left)?;
        }
        // Two linked windows can meet in one target. The display order counts
        // there, not the address each name was linked at.
        rows.sort_unstable_by(|(a, left), (b, right)| {
            let order = |entry: &'a Entry| (entry.rank, entry.name.as_str(), entry.address);
            a.cmp(b).then_with(|| order(left).cmp(&order(right)))
        });
        let mut unique = BTreeSet::new();
        rows.retain(|(at, entry)| unique.insert((*at, entry.name.as_str())));
        let mut pending = Vec::new();
        let mut sizes: BTreeMap<u64, Vec<(String, u32)>> = BTreeMap::new();
        let mut aliases = BTreeMap::new();
        for (at, entry) in rows {
            let count = aliases.entry(at).or_insert(0_usize);
            *count += 1;
            if *count > MAX_ALIASES {
                return Err("too many aliases".into());
            }
            left.bytes = left
                .bytes
                .checked_sub(entry.name.len())
                .ok_or("symbol text exceeds 4 MiB")?;
            if let Some(size) = entry.size {
                sizes
                    .entry(at.logical())
                    .or_default()
                    .push((entry.name.clone(), size));
            }
            pending.push(Pending {
                at,
                name: &entry.name,
                origin,
                provenance: Provenance::User,
            });
        }
        let mut sorted = SourceLines::linear();
        sorted.append(lines)?;
        Ok(Self {
            scope,
            pending,
            sizes,
            lines: sorted,
            bytes: before - left.bytes,
        })
    }
}

impl QualifiedSymbols {
    /// Replace the user bindings and source rows of every target window that
    /// the file names or describes. Take `windows` from [`Sh2Elf::windows`].
    ///
    /// # Errors
    /// An invalid origin, a size limit, or a file without anything in these
    /// windows. Every previous binding stays intact.
    pub fn load_elf(
        &mut self,
        windows: &[Sh2Window],
        origin: &str,
        elf: &Sh2Elf,
    ) -> Result<ElfImport, String> {
        if !valid_origin(origin) {
            return Err("invalid symbol origin".into());
        }
        let mut targets: BTreeMap<LocationScope, Vec<Sh2Window>> = BTreeMap::new();
        let mut landed = BTreeSet::new();
        for &window in windows {
            targets.entry(window.target).or_default().push(window);
            if let Some(overlap) = window.overlap() {
                landed.extend(elf.entries_in(&overlap.linked));
            }
        }
        let mut left = Budget {
            rows: MAX_SOURCE_ROWS,
            bytes: MAX_BYTES,
        };
        let empty = elf.source().empty_rows();
        let mut ready = Vec::new();
        for (scope, sources) in targets {
            let window = Ready::new(scope, &sources, origin, elf, &empty, &mut left)?;
            if !window.pending.is_empty() || window.lines.has_data() {
                ready.push(window);
            }
        }
        if ready.is_empty() {
            return Err("nothing in this ELF lies in storage this CPU can see now".into());
        }
        let replaced: BTreeSet<_> = ready.iter().map(|window| window.scope).collect();
        let (rows, bytes) = self.retained_outside(&replaced);
        if rows + ready.iter().map(|w| w.pending.len()).sum::<usize>() > MAX_ROWS {
            return Err("too many symbols".into());
        }
        if bytes > left.bytes {
            return Err("symbol text exceeds 4 MiB".into());
        }
        let others = self
            .imports
            .iter()
            .filter(|(scope, _)| !replaced.contains(*scope));
        if others
            .map(|(_, prior)| prior.lines.row_count())
            .sum::<usize>()
            > left.rows
        {
            return Err("too many source rows".into());
        }
        let result = ElfImport {
            loaded: landed.len(),
            skipped: elf.skipped() + elf.symbols().count() - landed.len(),
            windows: ready.len(),
            source_rows: MAX_SOURCE_ROWS - left.rows,
        };
        self.remove_user_labels(&replaced);
        for window in ready {
            self.install(
                window.scope,
                &window.pending,
                Import {
                    rows: window.pending.len(),
                    bytes: window.bytes,
                    lines: window.lines,
                    notes: Vec::new(),
                    sizes: window.sizes,
                },
            );
        }
        Ok(result)
    }

    /// The byte size an ELF import gave this name, if it gave one.
    #[must_use]
    pub fn size(&self, at: QualifiedLocation, name: &str) -> Option<u32> {
        self.imports
            .get(&at.scope())?
            .sizes
            .get(&at.logical())?
            .iter()
            .find_map(|(label, size)| (label == name).then_some(*size))
    }
}
