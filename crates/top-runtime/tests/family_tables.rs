// SPDX-License-Identifier: MPL-2.0
//! What each family saves, names and detects, pinned (ADR-0064, step 1).
//!
//! `tests/families/<family>.txt` holds one fact per line. The files together
//! must equal what the code says, so a new family adds one file and edits
//! none, and a line that changes is a change to something a player has saved.
//! `tests/families-order.txt` holds the order of the older rows; a new row may
//! stand anywhere between them. The desktop's own tables are pinned the same
//! way in `apps/top-app`.
//!
//! Lines that a test computes:
//!
//! ```text
//! family <key> "<label>" frame-cut=<n>
//! picker <key> "<label>"
//! firmware <key> <bytes>
//! layout <table> <table of one game> ports=<n>
//! default <table> <row> <the binding as saved>
//! profile <key> "<name>" <action>:<name>:<USB usage> ...
//! ```
//!
//! Lines that a test runs:
//!
//! ```text
//! mark <name> <file bytes> <offset>:<hex> ...
//! detect <file> <choice> <database> | <mark> ... | <result>
//! ```
//!
//! A mark is a file of zeros with bytes put in it. `<choice>` is `auto` or the
//! family the player chose, `<database>` is `-` or the family a hash list
//! names. The result is a family, how it was found, and `conflict` when some
//! evidence disagrees; or `refused` and the reason.
//!
//! The marks in `shared.txt` belong to no family, and most files use them.
//! They stay as they are. A new family adds its own mark and tries the older
//! marks against its own file names; the older names are not tried again.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

use top_content::{DeclaredSystem, Family, FamilyChoice, identify_family};
use top_runtime::{
    config::{Config, ConfigFile},
    content::{CARTRIDGE_SYSTEMS, family_choice},
    firmware::Slot,
    input::{Layout, Profile, RowOverride},
};

fn tests(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(path)
}

/// Every kind of line, and those that `families-order.txt` has.
const KINDS: &[&str] = &[
    "family", "picker", "firmware", "layout", "default", "profile", "mark", "detect",
];
const ORDERED: &[&str] = &["picker", "firmware", "profile"];

/// The kind of a snapshot line, which must be one that a test reads.
fn kind_of<'a>(line: &'a str, kinds: &[&str]) -> &'a str {
    let kind = line.split(' ').next().unwrap();
    assert!(kinds.contains(&kind), "no test reads this line: {line}");
    kind
}

/// Every line of the snapshots of this kind.
fn recorded(kind: &str) -> Vec<String> {
    let mut lines = Vec::new();
    for entry in fs::read_dir(tests("families")).unwrap() {
        let text = fs::read_to_string(entry.unwrap().path()).unwrap();
        lines.extend(
            text.lines()
                .filter(|line| kind_of(line, KINDS) == kind)
                .map(str::to_owned),
        );
    }
    lines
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

fn family(key: &str) -> Family {
    Family::from_key(key).unwrap_or_else(|| panic!("no family has the key {key}"))
}

#[test]
fn family_names_are_the_recorded_ones() {
    compare(
        "family",
        Family::ALL.iter().map(|family| {
            format!(
                "family {} \"{}\" frame-cut={}",
                family.key(),
                // Movie manifests store the label as the family's identity.
                family.label(),
                family.frame_cut()
            )
        }),
    );
}

#[test]
fn the_picker_offers_the_recorded_rows() {
    let rows = CARTRIDGE_SYSTEMS.iter();
    compare(
        "picker",
        rows.map(|(key, label)| format!("picker {key} \"{label}\"")),
    );
    let keys: Vec<_> = CARTRIDGE_SYSTEMS.iter().map(|(key, _)| *key).collect();
    in_order("picker", &keys);
}

/// A saved choice reads back as the family it names, unless no player can make
/// it for a file.
#[test]
fn a_choice_reads_back_as_its_family() {
    for &family in Family::ALL {
        let expected = if family.single_file() && family != Family::S32x {
            FamilyChoice::Explicit(family)
        } else {
            FamilyChoice::Auto
        };
        assert_eq!(family_choice(Some(family.key())), expected, "{family:?}");
    }
}

#[test]
fn firmware_slots_are_the_recorded_ones() {
    let slots: Vec<Slot> = Slot::ALL.to_vec();
    compare(
        "firmware",
        slots
            .iter()
            .map(|slot| format!("firmware {} {}", slot.key(), slot.size())),
    );
    let keys: Vec<_> = slots.iter().map(|slot| slot.key()).collect();
    in_order("firmware", &keys);
}

#[test]
fn device_profiles_are_the_recorded_ones() {
    let profiles: Vec<Profile> = Profile::ALL.to_vec();
    let actual = profiles.iter().map(|profile| {
        let mut line = format!("profile {} \"{}\"", profile.key(), profile.name());
        for (action, name, usage) in profile.actions() {
            let usage = usage.map_or_else(|| "-".into(), |usage| usage.to_string());
            write!(line, " {action}:{}:{usage}", name.replace(' ', "_")).unwrap();
        }
        assert_eq!(
            profile.option_key(1, 7),
            format!("input.{}.1.7", profile.key())
        );
        line
    });
    compare("profile", actual);
    let keys: Vec<_> = profiles.iter().map(|profile| profile.key()).collect();
    in_order("profile", &keys);
}

fn saved(directory: &Path, edit: impl FnOnce(&mut Config)) -> (PathBuf, toml::Table) {
    let path = directory.join("config.toml");
    let _ = fs::remove_file(&path);
    let mut file = ConfigFile::open(path.clone()).unwrap();
    edit(&mut file.settings);
    file.save().unwrap();
    let table = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    (path, table)
}

/// Unbind the last row for every game, and bind another key to it in one.
fn edit_rows(settings: &mut Config, layout: Layout) {
    let row = settings.bindings_mut(layout).unwrap().pop().unwrap();
    settings.game_bindings_mut(layout).unwrap().insert(
        "demo".into(),
        vec![RowOverride {
            port: row.port,
            button: row.button,
            controls: vec![top_runtime::input::Control::Key(0x2c)],
            extra: toml::Table::new(),
        }],
    );
}

#[test]
fn binding_tables_and_defaults_are_the_recorded_ones() {
    let directory = tempfile::tempdir().unwrap();
    let (_, plain) = saved(directory.path(), |_| {});
    let (mut layouts, mut defaults) = (Vec::new(), Vec::new());
    for layout in Layout::ALL.iter().copied() {
        let (_, edited) = saved(directory.path(), |settings| edit_rows(settings, layout));
        // The table of one game is there without rows when nothing is changed.
        let changed: Vec<_> = edited
            .iter()
            .filter(|(key, value)| plain.get(*key) != Some(value))
            .map(|(key, _)| key.as_str())
            .collect();
        let (game, global): (Vec<_>, Vec<_>) = changed
            .iter()
            .copied()
            .partition(|key: &&str| key.starts_with("game_"));
        let ([game], [global]) = (game.as_slice(), global.as_slice()) else {
            panic!("{layout:?} saves {changed:?}");
        };
        layouts.push(format!("layout {global} {game} ports={}", layout.ports()));
        for (row, binding) in layout.defaults().iter().enumerate() {
            let binding = serde_json::to_string(binding).unwrap();
            defaults.push(format!("default {global} {row:02} {binding}"));
        }
        assert_eq!(Config::default().bindings(layout), layout.defaults());
    }
    compare("layout", layouts);
    compare("default", defaults);
}

/// One changed row in every table, for all games and for one, comes back as
/// written; and an edit elsewhere leaves the rows alone, byte for byte.
#[test]
fn a_file_with_a_row_in_every_binding_table_is_kept() {
    let directory = tempfile::tempdir().unwrap();
    let (path, _) = saved(directory.path(), |settings| {
        for layout in Layout::ALL.iter().copied() {
            edit_rows(settings, layout);
        }
    });
    let before = fs::read_to_string(&path).unwrap();
    let mut file = ConfigFile::open(path.clone()).unwrap();
    assert!(file.warnings().is_empty());
    let mut expected = Config::default();
    for layout in Layout::ALL.iter().copied() {
        edit_rows(&mut expected, layout);
        assert_eq!(file.settings.bindings(layout), expected.bindings(layout));
        assert_eq!(
            file.settings.game_bindings(layout),
            expected.game_bindings(layout)
        );
    }
    file.settings.add_content_path("games".into());
    file.save().unwrap();
    assert_ne!(fs::read_to_string(&path).unwrap(), before);
    file.settings.remove_content_path(Path::new("games"));
    file.save().unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
}

#[test]
fn declared_layout_has_no_binding_table() {
    assert!(!Layout::ALL.contains(&Layout::Declared));
    assert_eq!(Layout::Declared.ports(), 0);
    assert!(Layout::Declared.defaults().is_empty());

    let mut settings = Config::default();
    assert!(settings.bindings(Layout::Declared).is_empty());
    assert!(settings.bindings_mut(Layout::Declared).is_none());
    assert!(settings.game_bindings(Layout::Declared).is_empty());
    assert!(settings.game_bindings_mut(Layout::Declared).is_none());
}

/// The name and the bytes of a `mark` line.
fn mark(line: &str) -> Option<(String, Vec<u8>)> {
    let mut fields = line.split(' ').skip(1);
    let name = fields.next()?.to_owned();
    let mut bytes = vec![0; fields.next()?.parse().ok()?];
    for field in fields {
        let (offset, hex) = field.split_once(':')?;
        let offset: usize = offset.parse().ok()?;
        for (index, pair) in hex.as_bytes().chunks(2).enumerate() {
            let pair = std::str::from_utf8(pair).ok()?;
            *bytes.get_mut(offset + index)? = u8::from_str_radix(pair, 16).ok()?;
        }
    }
    Some((name, bytes))
}

fn detect(file: &str, choice: &str, database: &str, bytes: &[u8]) -> String {
    let database = (database != "-").then(|| DeclaredSystem::Supported(family(database)));
    let choice = if choice == "auto" {
        FamilyChoice::Auto
    } else {
        FamilyChoice::Explicit(family(choice))
    };
    let head = &bytes[..bytes.len().min(top_content::HEAD)];
    match identify_family(Some(Path::new(file)), head, bytes.len() as u64, database)
        .and_then(|candidates| candidates.resolve(choice))
    {
        Ok(found) => format!(
            "{} {:?}{}",
            found.family.key(),
            found.provenance,
            if found.conflicting_hints {
                " conflict"
            } else {
                ""
            }
        ),
        Err(error) => format!("refused {error:?}"),
    }
}

#[test]
fn every_recorded_file_is_detected_as_before() {
    let mut marks = BTreeMap::new();
    for line in recorded("mark") {
        let (name, bytes) = mark(&line).unwrap_or_else(|| panic!("cannot read: {line}"));
        assert!(marks.insert(name, bytes).is_none(), "used twice: {line}");
    }
    for family in Family::ALL.iter().copied() {
        // Its titles are in the build (ADR-0066 §3.1): no file is ever one.
        if family == Family::Odyssey {
            continue;
        }
        let path = tests("families").join(format!("{}.txt", family.key()));
        let text = fs::read_to_string(&path).unwrap_or_default();
        assert!(
            text.lines().any(|line| line.starts_with("detect ")),
            "{} has no detect line",
            path.display()
        );
    }
    let lines = recorded("detect");
    let try_lines = &|lines: &[String]| {
        let mut report = String::new();
        let mut cases = 0;
        for line in lines {
            let parts: Vec<_> = line.splitn(3, " | ").collect();
            let &[file, names, expected] = parts.as_slice() else {
                panic!("cannot read: {line}");
            };
            let fields: Vec<_> = file.split(' ').collect();
            let &[_, name, choice, database] = fields.as_slice() else {
                panic!("cannot read: {line}");
            };
            for mark in names.split(' ') {
                let bytes = marks
                    .get(mark)
                    .unwrap_or_else(|| panic!("no mark line for {mark}: {line}"));
                let actual = detect(name, choice, database, bytes);
                cases += 1;
                if actual != expected {
                    writeln!(report, "{file} | {mark} | {actual}").unwrap();
                }
            }
        }
        (report, cases)
    };
    // Thousands of files, each read in full by an unoptimized build.
    let (report, cases) = std::thread::scope(|scope| {
        let parts: Vec<_> = lines
            .chunks(lines.len().div_ceil(4).max(1))
            .map(|lines| scope.spawn(move || try_lines(lines)))
            .collect();
        parts
            .into_iter()
            .map(|part| part.join().unwrap())
            .fold((String::new(), 0), |(report, cases), part| {
                (report + &part.0, cases + part.1)
            })
    });
    assert!(report.is_empty(), "these files are now:\n{report}");
    assert!(cases > 1000, "only {cases} files were tried");
}
