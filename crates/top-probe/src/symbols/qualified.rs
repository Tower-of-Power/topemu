// SPDX-License-Identifier: MPL-2.0
//! Opt-in symbol index over event-time mappings (ADR-0086). The legacy
//! importer knows the decoder, but only its caller can supply the instance.

use super::{Cpu, Symbols};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    vec::Vec,
};
use top_host_api::evidence::{LocationScope, QualifiedLocation};

/// Display order at one address. Ties preserve insertion order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum LabelKind {
    ScopedUser,
    FlatUser,
    Documented,
    Generated,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QualifiedLabel {
    pub name: Arc<str>,
    pub origin: Arc<str>,
    pub kind: LabelKind,
}

/// Separate from flat imports so a legacy lookup never chooses a bank.
#[derive(Clone, Debug, Default)]
pub struct QualifiedSymbols {
    labels: BTreeMap<QualifiedLocation, Vec<QualifiedLabel>>,
    names: BTreeMap<Arc<str>, BTreeSet<QualifiedLocation>>,
}

impl QualifiedSymbols {
    /// Keep aliases and their provenance. Repeating a binding is idempotent.
    pub fn insert(&mut self, at: QualifiedLocation, kind: LabelKind, name: &str, origin: &str) {
        let labels = self.labels.entry(at).or_default();
        let label = QualifiedLabel {
            name: name.into(),
            origin: origin.into(),
            kind,
        };
        if !labels.contains(&label) {
            self.names.entry(label.name.clone()).or_default().insert(at);
            let index = labels.partition_point(|prior| prior.kind <= kind);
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
        let mut matches = self
            .names
            .get(name)?
            .iter()
            .filter(|at| scope.is_none_or(|selected| at.scope() == selected));
        let at = *matches.next()?;
        matches.next().is_none().then_some(at)
    }
}
