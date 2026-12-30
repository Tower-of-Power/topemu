// SPDX-License-Identifier: MPL-2.0
//! Opt-in symbol index over event-time mappings (ADR-0086). The legacy
//! importer knows the decoder, but only its caller can supply the instance.

use super::{Cpu, SourceLines, Symbols, gnu};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    sync::Arc,
    vec::Vec,
};
use top_host_api::evidence::{LocationScope, QualifiedLocation};

mod mlb;
mod program;
mod sh_elf;
pub use mlb::{MlbExport, MlbImport};
pub(super) use program::{MAX_ENTRIES, Row, address};
pub use program::{ProgramFormat, ProgramImport};
pub use sh_elf::ElfImport;

/// Display order at one address. Ties preserve insertion order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum LabelKind {
    ScopedUser,
    FlatUser,
    Documented,
    Generated,
}

/// What supports a name. Independent of its display order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Provenance {
    Observed,
    Inferred,
    User,
    Unknown,
}

impl From<LabelKind> for Provenance {
    fn from(kind: LabelKind) -> Self {
        match kind {
            LabelKind::ScopedUser | LabelKind::FlatUser => Self::User,
            LabelKind::Documented => Self::Unknown,
            LabelKind::Generated => Self::Inferred,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QualifiedLabel {
    pub name: Arc<str>,
    pub origin: Arc<str>,
    pub kind: LabelKind,
    pub provenance: Provenance,
}

/// Separate from flat imports so a legacy lookup never chooses a bank.
#[derive(Clone, Debug, Default)]
pub struct QualifiedSymbols {
    labels: BTreeMap<QualifiedLocation, Vec<QualifiedLabel>>,
    names: BTreeMap<Arc<str>, BTreeSet<QualifiedLocation>>,
    imports: BTreeMap<LocationScope, Import>,
}

impl QualifiedSymbols {
    /// Keep aliases and their provenance. Repeating a binding is idempotent.
    pub fn insert(&mut self, at: QualifiedLocation, kind: LabelKind, name: &str, origin: &str) {
        self.bind(
            at,
            QualifiedLabel {
                name: name.into(),
                origin: origin.into(),
                kind,
                provenance: kind.into(),
            },
        );
    }

    fn bind(&mut self, at: QualifiedLocation, label: QualifiedLabel) {
        let labels = self.labels.entry(at).or_default();
        if !labels.contains(&label) {
            self.names.entry(label.name.clone()).or_default().insert(at);
            let index = labels.partition_point(|prior| prior.kind <= label.kind);
            labels.insert(index, label);
        }
    }

    /// Project only the selected CPU's in-window flat imports. Visit each
    /// address's display name before its other aliases (entries sort by name).
    pub fn bind_flat(&mut self, scope: LocationScope, symbols: &Symbols, cpu: Cpu) {
        for primary in [true, false] {
            for entry in symbols.entries(cpu) {
                let Some(at) = scope.at(u64::from(entry.address)) else {
                    continue;
                };
                let Some(display) = symbols.labels.get(&(cpu, entry.address)) else {
                    continue;
                };
                if (display == entry.name) == primary {
                    self.insert(at, LabelKind::FlatUser, entry.name, entry.origin);
                }
            }
        }
    }

    /// Primary imported labels for projection into physical listings.
    pub fn display_labels(&self) -> impl Iterator<Item = (QualifiedLocation, &QualifiedLabel)> {
        self.labels.iter().filter_map(|(&at, labels)| {
            let label = labels.first()?;
            (label.kind == LabelKind::ScopedUser).then_some((at, label))
        })
    }

    /// All exact bindings in display order.
    #[must_use]
    pub fn aliases(&self, at: QualifiedLocation) -> &[QualifiedLabel] {
        self.labels.get(&at).map_or(&[], Vec::as_slice)
    }

    /// Closest preceding or exact label and distance in logical address units.
    /// Both range endpoints carry the same mapping and generation.
    #[must_use]
    pub fn resolve(&self, at: QualifiedLocation) -> Option<(&QualifiedLabel, u64)> {
        let scope = at.scope();
        let first = scope.at(scope.logical().start)?;
        let (base, labels) = self.labels.range(first..=at).next_back()?;
        Some((labels.first()?, at.logical() - base.logical()))
    }

    /// Resolve a unique full location. Equal numeric PCs in different scopes
    /// are ambiguous, even if the spelling and the image bytes are identical.
    #[must_use]
    pub fn lookup(&self, name: &str, scope: Option<LocationScope>) -> Option<QualifiedLocation> {
        let mut matches = self.targets(name, scope);
        let at = matches.next()?;
        matches.next().is_none().then_some(at)
    }

    pub(crate) fn targets(
        &self,
        name: &str,
        scope: Option<LocationScope>,
    ) -> impl Iterator<Item = QualifiedLocation> + '_ {
        self.names
            .get(name)
            .into_iter()
            .flatten()
            .copied()
            .filter(move |at| scope.is_none_or(|selected| at.scope() == selected))
    }

    /// Windows with session-local imports. Callers must still prove the
    /// mapping before projecting any of their labels onto a CPU address.
    pub fn loaded_scopes(&self) -> impl Iterator<Item = LocationScope> + '_ {
        self.imports.keys().copied()
    }

    /// Exact nm source coordinates in this window. A symbol says nothing
    /// about the instructions between its start and the next symbol.
    #[must_use]
    pub fn source_lines(&self, scope: LocationScope) -> Option<&SourceLines> {
        self.imports.get(&scope).map(|import| &import.lines)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SymbolFormat {
    Map,
    NeoMap {
        store: crate::neogeo::SymbolStore,
        bank: Option<u64>,
    },
    Nm,
    Ld,
}

/// Shared by every import format, across all windows of one table.
pub(super) const MAX_BYTES: usize = 4 * 1024 * 1024;
pub(super) const MAX_ROWS: usize = 65_536;
pub(super) const MAX_ALIASES: usize = 256;
pub(super) const MAX_NAME: usize = 1024;

/// A validated row, not yet visible to lookups.
pub(super) struct Pending<'a> {
    pub at: QualifiedLocation,
    pub name: &'a str,
    pub origin: &'a str,
    pub provenance: Provenance,
}

#[derive(Clone, Debug)]
struct Import {
    rows: usize,
    bytes: usize,
    lines: SourceLines,
    notes: Vec<mlb::Note>,
    /// Byte sizes from an ELF, by logical address and name.
    sizes: BTreeMap<u64, Vec<(String, u32)>>,
}

fn map_row(
    line: &str,
    scope: LocationScope,
    format: SymbolFormat,
) -> Result<Option<gnu::Row<'_>>, &'static str> {
    let mut fields = line
        .split('#')
        .next()
        .unwrap_or("")
        .split_ascii_whitespace();
    let Some(value) = fields.next() else {
        return Ok(None);
    };
    let address = match format {
        SymbolFormat::NeoMap { store, bank } if value.contains(':') => store
            .address(scope, bank, value)
            .ok_or("invalid or unmapped Neo Geo symbol address")?,
        _ => gnu::hex(value)?,
    };
    let name = fields.next().ok_or("missing label")?;
    if fields.next().is_some() {
        return Err("unexpected text after label");
    }
    Ok(Some(gnu::Row {
        address,
        name,
        source: None,
    }))
}

impl QualifiedSymbols {
    /// Replace scoped user bindings and source rows for one window only.
    /// The caller supplies the CPU through the checked mapping. No paths
    /// in the input are opened. Returns the number of accepted symbol rows.
    ///
    /// # Errors
    /// Malformed, empty, oversized or out-of-window input leaves every
    /// previous binding and source row intact.
    pub fn load(
        &mut self,
        scope: LocationScope,
        format: SymbolFormat,
        origin: &str,
        text: &str,
    ) -> Result<usize, String> {
        let count = self.admit(scope, origin, text.len())?;
        let mut linker = gnu::LinkMap::default();
        let mut lines = SourceLines::linear();
        let mut pending = Vec::new();
        let mut aliases = BTreeMap::new();
        for (index, raw) in text.lines().enumerate() {
            let error = |message: &str| format!("{origin}:{}: {message}", index + 1);
            if raw.chars().any(|c| c.is_control() && c != '\t') {
                return Err(error("invalid control character"));
            }
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            let Some(row) = (match format {
                SymbolFormat::Map | SymbolFormat::NeoMap { .. } => map_row(line, scope, format),
                SymbolFormat::Nm => gnu::nm(line).map(Some),
                SymbolFormat::Ld => linker.parse(line, &scope.logical()),
            })
            .map_err(error)?
            else {
                continue;
            };
            let at = scope
                .at(row.address)
                .ok_or_else(|| error("address outside mapping"))?;
            if !valid_name(row.name) {
                return Err(error("invalid label"));
            }
            let n = aliases.entry(at).or_insert(0);
            *n += 1;
            if *n > MAX_ALIASES || count + pending.len() >= MAX_ROWS {
                return Err(error("too many aliases or symbols"));
            }
            if let Some((path, number)) = row.source {
                let pc = u32::try_from(row.address)
                    .ok()
                    .filter(|pc| *pc < u32::MAX)
                    .ok_or_else(|| error("source address out of range"))?;
                lines
                    .add_listing_row(path, number, pc, 1)
                    .map_err(|why| error(&why))?;
            }
            pending.push(Pending {
                at,
                name: row.name,
                origin,
                provenance: Provenance::User,
            });
        }
        if pending.is_empty() {
            return Err(format!("{origin}: no symbols"));
        }
        self.replace(scope, &pending, text.len(), lines)
    }

    /// Rows and bytes charged to every window except this one.
    pub(super) fn retained_elsewhere(&self, scope: LocationScope) -> (usize, usize) {
        self.retained_outside(&BTreeSet::from([scope]))
    }

    /// Rows and bytes charged to every window that is not about to be replaced.
    fn retained_outside(&self, replaced: &BTreeSet<LocationScope>) -> (usize, usize) {
        self.imports
            .iter()
            .filter(|(key, _)| !replaced.contains(*key))
            .fold((0, 0), |(rows, bytes), (_, prior)| {
                (rows + prior.rows, bytes + prior.bytes)
            })
    }

    /// Commit validated rows. The only fallible step precedes every change.
    pub(super) fn replace(
        &mut self,
        scope: LocationScope,
        pending: &[Pending<'_>],
        bytes: usize,
        lines: SourceLines,
    ) -> Result<usize, String> {
        // Normalize unsorted rows, including duplicate breakpoint starts.
        let mut sorted = SourceLines::linear();
        sorted.append(lines)?;
        let rows = pending.len();
        self.remove_user_labels(&BTreeSet::from([scope]));
        self.install(
            scope,
            pending,
            Import {
                rows,
                bytes,
                lines: sorted,
                notes: Vec::new(),
                sizes: BTreeMap::new(),
            },
        );
        Ok(rows)
    }

    /// Show validated rows in a window whose user labels are already gone.
    fn install(&mut self, scope: LocationScope, pending: &[Pending<'_>], import: Import) {
        for row in pending {
            self.bind(
                row.at,
                QualifiedLabel {
                    name: row.name.into(),
                    origin: row.origin.into(),
                    kind: LabelKind::ScopedUser,
                    provenance: row.provenance,
                },
            );
        }
        self.imports.insert(scope, import);
    }

    /// Check the origin and the byte budget shared by all windows. Returns the
    /// rows that the other windows already hold.
    fn admit(&self, scope: LocationScope, origin: &str, len: usize) -> Result<usize, String> {
        if !valid_origin(origin) {
            return Err("invalid symbol origin".into());
        }
        let (count, bytes) = self.retained_elsewhere(scope);
        if bytes.saturating_add(len) > MAX_BYTES {
            return Err("symbol input exceeds 4 MiB".into());
        }
        Ok(count)
    }

    /// This window's imported labels by address, then in display order.
    pub(super) fn imported(
        &self,
        scope: LocationScope,
    ) -> impl Iterator<Item = (QualifiedLocation, &QualifiedLabel)> {
        let window = scope.logical();
        scope
            .at(window.start)
            .zip(scope.at(window.end - 1))
            .into_iter()
            .flat_map(move |(first, last)| self.labels.range(first..=last))
            .flat_map(|(at, labels)| labels.iter().map(move |label| (*at, label)))
            .filter(|(_, label)| label.kind == LabelKind::ScopedUser)
    }

    fn remove_user_labels(&mut self, replaced: &BTreeSet<LocationScope>) {
        self.labels.retain(|at, labels| {
            if replaced.contains(&at.scope()) {
                labels.retain(|label| label.kind != LabelKind::ScopedUser);
            }
            !labels.is_empty()
        });
        self.names.retain(|name, targets| {
            targets.retain(|at| {
                !replaced.contains(&at.scope())
                    || self
                        .labels
                        .get(at)
                        .is_some_and(|labels| labels.iter().any(|label| label.name == *name))
            });
            !targets.is_empty()
        });
    }
}

pub(super) fn valid_origin(origin: &str) -> bool {
    !origin.is_empty() && origin.len() <= 256 && !origin.chars().any(char::is_control)
}

pub(super) fn valid_name(name: &str) -> bool {
    name.len() <= MAX_NAME
        && name.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '_' | '.' | '$'))
        && name != "."
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'$'))
}
