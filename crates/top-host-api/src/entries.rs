// SPDX-License-Identifier: MPL-2.0
//! The active-entry list of a session and the one function that reads it for a
//! claim (ADR-0042 §2.4).
//!
//! [`entry_list`] builds the rows from the session's option schema and its
//! [`IntegrityReport`]. The class of a row is that of the value in use:
//!
//! | class in the schema | at its default | away from it |
//! |---|---|---|
//! | content, configuration, final presentation | the same | the same |
//! | machine-altering | configuration | machine-altering |
//! | informed presentation | final presentation | informed presentation |
//! | none | configuration | machine-altering |
//!
//! - The machine-altering row is ADR-0005 §8.2: at its default a workaround is
//!   part of what the build is.
//! - An informed option at its default leaves the native picture and sound, so
//!   it neither binds a replay nor refuses a claim.
//! - An option without a class is a defect of its schema, and counts as one
//!   that alters the machine.
//!
//! A report has rows and classes that no option explains: a value the session
//! adds, a workaround without an option, a class raised by a cheat or a
//! debugger write. They become rows too, so the list never admits what the
//! report refuses.

use alloc::{format, string::String, vec::Vec};

use crate::{
    EnhancementClass, IntegrityReport, OptionDef,
    wire::{Entry, EntryKind, entry_order},
};

/// Claims that require a clean integrity epoch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IntegrityClaim {
    Hardcore,
    Ranked,
    Verify,
}

/// The first class in `entries` that `claim` does not admit (ADR-0005 §10.3),
/// or `None` when it admits the list.
///
/// `Hardcore` and `Ranked` refuse machine-altering and informed entries.
/// `Verify` needs a standard list, which has no machine-altering entry. The
/// caller checks what a list cannot say: that the movie has no taint record
/// and that it ran under the `exact` profile.
#[must_use]
pub fn refused_class(claim: IntegrityClaim, entries: &[Entry]) -> Option<EnhancementClass> {
    let refused: &[EnhancementClass] = match claim {
        IntegrityClaim::Hardcore | IntegrityClaim::Ranked => &[
            EnhancementClass::MachineAltering,
            EnhancementClass::InformedPresentation,
        ],
        IntegrityClaim::Verify => &[EnhancementClass::MachineAltering],
    };
    refused
        .iter()
        .copied()
        .find(|&class| entries.iter().any(|entry| entry.class == class))
}

/// Whether a replay must run with this entry as the movie has it (ADR-0042
/// §2.4, "What binds").
///
/// The classes that change the guest bind. A content patch does not: it says
/// where a medium came from, and the digest of that medium binds.
#[must_use]
pub fn entry_binds(entry: &Entry) -> bool {
    entry.kind != EntryKind::ContentPatch
        && matches!(
            entry.class,
            EnhancementClass::Content
                | EnhancementClass::Configuration
                | EnhancementClass::MachineAltering
        )
}

/// The active-entry list of a session, sorted as
/// [`encode_entries`](crate::wire::encode_entries) writes it.
///
/// `schema` is the session's whole option schema. An option that `report`
/// leaves out is listed at its default. An option that `schema` leaves out is
/// listed as configuration away from its default, since neither is known. It
/// does not fail closed as an option without a class does: reports still carry
/// facts of the machine in `options` (fingerprints, revisions, seeds), and
/// those would refuse every claim (ADR-0042 §2.4, amendment).
#[must_use]
pub fn entry_list(schema: &[OptionDef], report: &IntegrityReport) -> Vec<Entry> {
    entry_list_with(schema, report, Vec::new())
}

/// [`entry_list`] with the rows that are not options: cheats, patches, packs
/// and alternative firmware.
#[must_use]
pub fn entry_list_with(
    schema: &[OptionDef],
    report: &IntegrityReport,
    mut entries: Vec<Entry>,
) -> Vec<Entry> {
    entries.extend(report.options.iter().map(|(key, value)| {
        let def = schema.iter().find(|def| def.key == *key);
        let default = def.is_some_and(|def| def.default == *value);
        let class = def.map_or(EnhancementClass::Configuration, |def| {
            value_class(def.enhancement, default)
        });
        row(key, class, value, default)
    }));
    for def in schema {
        if !report.options.iter().any(|(key, _)| *key == def.key) {
            let class = value_class(def.enhancement, true);
            entries.push(row(&def.key, class, &def.default, true));
        }
    }
    // Without an option the user cannot move a workaround off its default. A
    // session that runs one it does not consider its own default also reports
    // the machine-altering class, which the next loop lists.
    for hack in &report.hacks {
        if !entries.iter().any(|entry| entry.id == *hack) {
            entries.push(row(hack, EnhancementClass::Configuration, "on", true));
        }
    }
    for &class in &report.enhancements {
        if !entries.iter().any(|entry| entry.class == class) {
            entries.push(row(unlisted(class), class, "on", false));
        }
    }
    entries.sort_by(entry_order);
    entries
}

/// The class of an option's value, from the class its schema gives the option.
const fn value_class(class: Option<EnhancementClass>, default: bool) -> EnhancementClass {
    match (class, default) {
        (Some(EnhancementClass::MachineAltering) | None, true) => EnhancementClass::Configuration,
        (Some(EnhancementClass::InformedPresentation), true) => EnhancementClass::FinalPresentation,
        (Some(class), _) => class,
        (None, false) => EnhancementClass::MachineAltering,
    }
}

/// The id of a class that the report raises and no row explains.
const fn unlisted(class: EnhancementClass) -> &'static str {
    match class {
        EnhancementClass::Content => "unlisted:content",
        EnhancementClass::Configuration => "unlisted:configuration",
        EnhancementClass::MachineAltering => "unlisted:machine-altering",
        EnhancementClass::FinalPresentation => "unlisted:final-presentation",
        EnhancementClass::InformedPresentation => "unlisted:informed-presentation",
    }
}

/// The row of the cheat at place `index` of the enabled set, from its text.
#[must_use]
pub fn cheat_entry(index: usize, value: String) -> Entry {
    Entry {
        id: format!("cheat:{index}"),
        kind: EntryKind::Cheat,
        class: EnhancementClass::MachineAltering,
        value,
        default: false,
        digests: Vec::new(),
    }
}

/// The row of a step from one image to a patched one. It does not bind: see
/// [`entry_binds`].
///
/// `index` is its place among the content patches of the seat. `digests` are
/// the SHA-256 of the image beneath, of each patch in the order it applies
/// (the `pack-digest-v1` of an overlay pack), and of the result. The caller
/// gives an overlay pack its `value`, the pack's id and version.
#[must_use]
pub fn patch_entry(index: usize, digests: Vec<[u8; 32]>) -> Entry {
    Entry {
        id: format!("patch:{index}"),
        kind: EntryKind::ContentPatch,
        class: EnhancementClass::Content,
        value: String::new(),
        default: false,
        digests,
    }
}

fn row(id: &str, class: EnhancementClass, value: &str, default: bool) -> Entry {
    Entry {
        id: String::from(id),
        // A hack's option key is its registry key.
        kind: if id.starts_with("HACK-") {
            EntryKind::Hack
        } else {
            EntryKind::Option
        },
        class,
        value: String::from(value),
        default,
        digests: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use EnhancementClass as C;
    use IntegrityClaim::{Hardcore, Ranked, Verify};

    fn def(key: &str, enhancement: Option<EnhancementClass>) -> OptionDef {
        OptionDef {
            key: key.into(),
            label: key.into(),
            description: key.into(),
            category: None,
            values: Vec::new(),
            default: "off".into(),
            takes_effect_on_load: true,
            enhancement,
        }
    }

    fn report(options: &[(&str, &str)]) -> IntegrityReport {
        IntegrityReport {
            options: options
                .iter()
                .map(|&(key, value)| (key.into(), value.into()))
                .collect(),
            ..IntegrityReport::default()
        }
    }

    #[test]
    fn the_class_of_a_row_follows_its_value() {
        for (schema, at_default, away) in [
            (Some(C::Content), C::Content, C::Content),
            (Some(C::Configuration), C::Configuration, C::Configuration),
            (
                Some(C::MachineAltering),
                C::Configuration,
                C::MachineAltering,
            ),
            (
                Some(C::FinalPresentation),
                C::FinalPresentation,
                C::FinalPresentation,
            ),
            (
                Some(C::InformedPresentation),
                C::FinalPresentation,
                C::InformedPresentation,
            ),
            (None, C::Configuration, C::MachineAltering),
        ] {
            let schema = [def("key", schema)];
            for (value, class) in [("off", at_default), ("on", away)] {
                let entries = entry_list(&schema, &report(&[("key", value)]));
                assert_eq!(entries, [row("key", class, value, value == "off")]);
            }
            // An option the report leaves out is at its default.
            assert_eq!(
                entry_list(&schema, &report(&[])),
                [row("key", at_default, "off", true)]
            );
        }
    }

    #[test]
    fn the_list_is_sorted_and_keeps_what_the_schema_does_not_know() {
        let schema = [
            def("video", Some(C::FinalPresentation)),
            def("HACK-0002", Some(C::MachineAltering)),
            def("HACK-0001", Some(C::MachineAltering)),
            def("port", Some(C::Configuration)),
        ];
        let mut report = report(&[("extra", "7"), ("HACK-0002", "on"), ("port", "off")]);
        report.hacks = vec!["HACK-0002".into(), "HACK-0009".into()];
        report.enhancements = vec![C::MachineAltering, C::InformedPresentation];
        let entries = entry_list(&schema, &report);
        assert_eq!(
            entries,
            [
                row("extra", C::Configuration, "7", false),
                row("port", C::Configuration, "off", true),
                row("HACK-0001", C::Configuration, "off", true),
                row("HACK-0009", C::Configuration, "on", true),
                row("HACK-0002", C::MachineAltering, "on", false),
                row("video", C::FinalPresentation, "off", true),
                row(
                    "unlisted:informed-presentation",
                    C::InformedPresentation,
                    "on",
                    false
                ),
            ]
        );
        assert_eq!(entries[2].kind, EntryKind::Hack);
        assert_eq!(entries[0].kind, EntryKind::Option);
    }

    #[test]
    fn a_cheat_has_its_row_and_explains_the_class_of_the_report() {
        let mut report = report(&[("key", "off")]);
        report.enhancements = vec![C::MachineAltering];
        let cheats = vec![
            cheat_entry(1, "ram:000011:06".into()),
            cheat_entry(0, "ram:000010:05".into()),
        ];
        let entries = entry_list_with(&[def("key", None)], &report, cheats);
        let ids: Vec<&str> = entries.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(ids, ["key", "cheat:0", "cheat:1"]);
        assert_eq!(refused_class(Hardcore, &entries), Some(C::MachineAltering));
        assert_eq!(refused_class(Verify, &entries), Some(C::MachineAltering));
    }

    #[test]
    fn a_patched_medium_keeps_the_list_clean() {
        let patch = patch_entry(0, vec![[1; 32], [2; 32], [3; 32]]);
        let entries = entry_list_with(&[], &report(&[]), vec![patch]);
        assert_eq!(entries[0].id, "patch:0");
        assert!(!entry_binds(&entries[0]));
        assert!(entry_binds(&row("key", C::Content, "on", false)));
        for claim in [Hardcore, Ranked, Verify] {
            assert_eq!(refused_class(claim, &entries), None);
        }
    }

    #[test]
    fn claims_admit_what_the_integrity_table_admits() {
        for (class, hardcore, verify) in [
            (C::Content, true, true),
            (C::Configuration, true, true),
            (C::MachineAltering, false, false),
            (C::FinalPresentation, true, true),
            (C::InformedPresentation, false, true),
        ] {
            // A class the report raises on its own reaches the claim.
            let entries = entry_list(
                &[],
                &IntegrityReport {
                    enhancements: vec![class],
                    ..IntegrityReport::default()
                },
            );
            for (claim, admitted) in [(Hardcore, hardcore), (Ranked, hardcore), (Verify, verify)] {
                assert_eq!(
                    refused_class(claim, &entries),
                    (!admitted).then_some(class),
                    "{claim:?}"
                );
            }
        }
        for claim in [Hardcore, Ranked, Verify] {
            assert_eq!(refused_class(claim, &[]), None);
        }
    }
}
