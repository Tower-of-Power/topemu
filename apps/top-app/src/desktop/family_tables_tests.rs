// SPDX-License-Identifier: MPL-2.0
//! The desktop's own names for each family and system, pinned (ADR-0064,
//! step 1): library rows, shader keys, option rows, BIOS rows, file names and
//! the identity in a performance recording.
//!
//! `tests/families/<family>.txt` holds one fact per line. The files together
//! must equal what the code says, so a new family adds one file and edits
//! none. `tests/families-order.txt` holds the order of the older rows; a new
//! row may stand anywhere between them. Names, firmware slots, bindings and
//! detection are pinned in `top-runtime`, in `tests/family_tables.rs`.
//!
//! ```text
//! system <key> "<label>" "<short>" <mark or -> <color> <catalog or hidden>
//! page <system key> <shader key> layout=<binding table's owner> <notes>
//! options <system key> <option key>=<default> ...
//! options <system key> as=sega.md +<option> ... -<option> ...
//! bios <system key> <row key> ...
//! bios-row <row key> "<label>"
//! family <key> <system key> layout=<..> recording=<..> disc=<..>
//! files <key> <save file> <first state slot>
//! files-pbc <key> <the same through a Power Base Converter>
//! play <key> cheats=<system key or -> advance=<field or debugger>
//! ```
//!
//! One kind is not compared but used. `settings_ui_tests` opens the settings of
//! a cartridge made from it, unless it builds the family's cartridge itself:
//!
//! ```text
//! sample <key> <file name> <bytes> <hex byte that fills it> [<hex of its first bytes>]
//! ```
use std::{collections::BTreeSet, fmt::Write as _, fs, path::Path, path::PathBuf};

use top_content::Family;
use top_runtime::config::Config;
use top_ui::game_list::{System, system_color};

use super::{cheats, controls, game_runtime, library_details, performance};
use crate::{folders::Folders, shading};

fn tests(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(path)
}

/// Every kind of line, and those that `families-order.txt` has.
const KINDS: &[&str] = &[
    "system",
    "page",
    "options",
    "bios",
    "bios-row",
    "family",
    "files",
    "files-pbc",
    "play",
    "sample",
];
const ORDERED: &[&str] = &["system", "bios-row"];

/// The kind of a snapshot line, which must be one that a test reads.
fn kind_of<'a>(line: &'a str, kinds: &[&str]) -> &'a str {
    let kind = line.split(' ').next().unwrap();
    assert!(kinds.contains(&kind), "no test reads this line: {line}");
    kind
}

/// The recorded lines of one kind.
pub(super) fn recorded(kind: &str) -> Vec<String> {
    let mut recorded = Vec::new();
    for entry in fs::read_dir(tests("families")).unwrap() {
        let text = fs::read_to_string(entry.unwrap().path()).unwrap();
        recorded.extend(
            text.lines()
                .filter(|line| kind_of(line, KINDS) == kind)
                .map(str::to_owned),
        );
    }
    recorded
}

fn compare(kind: &str, actual: impl IntoIterator<Item = String>) {
    let recorded = recorded(kind);
    let known: BTreeSet<_> = recorded.iter().cloned().collect();
    assert_eq!(known.len(), recorded.len(), "a {kind} line stands twice");
    let found: BTreeSet<_> = actual.into_iter().collect();
    let mut report = String::new();
    for line in known.difference(&found) {
        writeln!(report, "- {line}").unwrap();
    }
    for line in found.difference(&known) {
        writeln!(report, "+ {line}").unwrap();
    }
    assert!(
        report.is_empty(),
        "tests/families does not hold what the code says:\n{report}"
    );
}

/// The older rows stand in the recorded order, whatever stands between them.
fn in_order(kind: &str, actual: &[&str]) {
    let text = fs::read_to_string(tests("families-order.txt")).unwrap();
    let recorded: Vec<_> = text
        .lines()
        .filter(|line| kind_of(line, ORDERED) == kind)
        .map(|line| &line[kind.len() + 1..])
        .collect();
    let known: BTreeSet<_> = recorded.iter().copied().collect();
    let found: Vec<_> = actual
        .iter()
        .copied()
        .filter(|row| known.contains(row))
        .collect();
    assert_eq!(found, recorded, "{kind}");
}

fn systems() -> impl Iterator<Item = System> {
    System::ROWS.iter().copied()
}

fn families() -> impl Iterator<Item = Family> {
    Family::ALL.iter().copied()
}

#[test]
fn library_systems_are_the_recorded_ones() {
    let catalog: Vec<System> = System::CATALOG.to_vec();
    compare(
        "system",
        systems().map(|system| {
            let info = system.info();
            let [r, g, b, _] = system_color(system).to_array();
            format!(
                "system {} \"{}\" \"{}\" {} {r:02x}{g:02x}{b:02x} {}",
                info.key,
                info.label,
                info.short,
                if info.mark.is_empty() { "-" } else { info.mark },
                if catalog.contains(&system) {
                    "catalog"
                } else {
                    "hidden"
                }
            )
        }),
    );
    let rows: Vec<_> = systems().map(|system| system.info().key).collect();
    in_order("system", &rows);
    let offered: Vec<_> = rows
        .iter()
        .copied()
        .filter(|key| catalog.iter().any(|system| system.info().key == *key))
        .collect();
    let catalog: Vec<_> = catalog.iter().map(|system| system.info().key).collect();
    assert_eq!(catalog, offered, "the catalog keeps the order of the rows");
}

/// Their options are the Mega Drive's with a few changes, so that a new option
/// of the Mega Drive is one line and not six.
const ON_MEGA_DRIVE: [System; 5] = [
    System::All,
    System::MegaCd,
    System::S32x,
    System::X32Cd,
    System::MegaLd,
];

#[test]
fn settings_pages_are_the_recorded_ones() {
    let desktop = shading::DesktopOptions::default();
    compare(
        "page",
        systems().map(|system| {
            let (_, page) = desktop.resolve(system);
            assert_eq!(page.id, system);
            format!(
                "page {} {} layout={:?} console={} controls={} enhanced-psg={}",
                system.info().key,
                page.shader_key,
                page.layout,
                page.shared_console.unwrap_or("-").replace(' ', "_"),
                page.shared_controls.unwrap_or("-").replace(' ', "_"),
                page.supports_enhanced_psg
            )
        }),
    );
    let rows = |system| -> Vec<String> {
        let options = desktop.for_system(system);
        let rows = options.schema().iter();
        rows.map(|row| format!("{}={}", row.key, row.default.replace(' ', "_")))
            .collect()
    };
    compare(
        "options",
        systems().map(|system| {
            let key = system.info().key;
            let own = rows(system);
            if ON_MEGA_DRIVE.contains(&system) {
                let base = rows(System::MegaDrive);
                let more = own.iter().filter(|row| !base.contains(row));
                let less = base.iter().filter(|row| !own.contains(row));
                let changes = more
                    .map(|row| format!(" +{row}"))
                    .chain(less.map(|row| format!(" -{row}")));
                format!("options {key} as=sega.md{}", changes.collect::<String>())
            } else {
                own.iter().fold(format!("options {key}"), |line, row| {
                    line + " " + row.as_str()
                })
            }
        }),
    );
}

#[test]
fn bios_rows_are_the_recorded_ones() {
    let empty = tempfile::tempdir().unwrap();
    let page = crate::bios::page(&Config::default(), empty.path());
    compare(
        "bios-row",
        page.rows
            .iter()
            .map(|row| format!("bios-row {} \"{}\"", row.key, row.label)),
    );
    compare(
        "bios",
        systems().map(|system| {
            let mut line = format!("bios {}", system.info().key);
            for row in crate::bios::scoped_page(&page, system).rows {
                write!(line, " {}", row.key).unwrap();
            }
            line
        }),
    );
    let keys: Vec<_> = page.rows.iter().map(|row| row.key).collect();
    in_order("bios-row", &keys);
}

#[test]
fn file_names_and_recording_names_are_the_recorded_ones() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders::load(root.path().join("data"), root.path().join("old")).unwrap();
    let config = Config::default();
    let key = "ab".repeat(32);
    let name = |path: &Path| {
        path.strip_prefix(root.path())
            .unwrap()
            .components()
            .map(|part| part.as_os_str().to_str().unwrap().replace(&key, "<key>"))
            .collect::<Vec<_>>()
            .join("/")
    };
    let files = |family, pbc| {
        let files =
            library_details::save_files(&folders, &config, &key, Some(family), pbc).unwrap();
        let key = family.key();
        format!("{key} {} {}", name(&files.save), name(&files.slots[0]))
    };
    let plain = families().map(|family| files(family, false));
    compare("files", plain.map(|line| format!("files {line}")));
    // Through a Power Base Converter, for the families that name it.
    let pbc = families()
        .filter(|&family| files(family, true) != files(family, false))
        .map(|family| files(family, true));
    compare("files-pbc", pbc.map(|line| format!("files-pbc {line}")));
    compare(
        "family",
        families().map(|family| {
            format!(
                "family {} {} layout={:?} recording={} disc={}",
                family.key(),
                family.system().info().key,
                controls::input_layout_or_default(Some(family)),
                performance::recording_id(family, false),
                performance::recording_id(family, true)
            )
        }),
    );
}

#[test]
fn cheats_and_field_advance_are_the_recorded_ones() {
    compare(
        "play",
        families().map(|family| {
            format!(
                "play {} cheats={} advance={}",
                family.key(),
                cheats::cheat_system(family).map_or("-", |system| system.info().key),
                if game_runtime::advances_by_field(family) {
                    "field"
                } else {
                    "debugger"
                }
            )
        }),
    );
}
