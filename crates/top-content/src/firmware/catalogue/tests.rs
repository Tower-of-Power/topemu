// SPDX-License-Identifier: MPL-2.0
use super::*;

const TARGET: Target = Target {
    machine: "example",
    model: "board-1",
    region: "east",
};

fn required(key: &'static str, text: &str) -> Role {
    Role {
        key,
        processor: None,
        requirement: Requirement::Required,
        image: Measured::file(text.as_bytes()).image(),
    }
}

fn stock(revision: &'static str, roles: Vec<Role>) -> Set {
    Set {
        target: TARGET,
        revision,
        class: Class::Stock,
        roles,
        without_firmware_plan: None,
    }
}

fn inventory(files: &[&str]) -> Inventory {
    let mut inventory = Inventory::default();
    for file in files {
        inventory.discover(Measured::file(file.as_bytes()));
    }
    inventory
}

fn pair() -> [Set; 2] {
    [
        stock("b", vec![required("left", "bl"), required("right", "br")]),
        stock("a", vec![required("left", "al"), required("right", "ar")]),
    ]
}

#[test]
fn single_file_checks_known_sha1_and_exact_size() {
    let image = Image {
        kind: Kind::File,
        bytes: 3,
        sha1: [
            0xa9, 0x99, 0x3e, 0x36, 0x47, 0x06, 0x81, 0x6a, 0xba, 0x3e, 0x25, 0x71, 0x78, 0x50,
            0xc2, 0x6c, 0x9c, 0xd0, 0xd8, 0x9d,
        ],
    };
    let mut rows = [stock("one", vec![required("boot", "abc")])];
    assert_eq!(rows[0].roles[0].image, image);
    let found = inventory(&["abc"]);
    let selected = resolve(&rows, TARGET, Choice::Automatic, &found).unwrap();
    assert_eq!(selected.present, [&rows[0].roles[0]]);
    rows[0].roles[0].image.bytes += 1;
    assert!(resolve(&rows, TARGET, Choice::Automatic, &found).is_err());
}

#[test]
fn missing_required_role_names_the_board_and_expected_image() {
    let rows = pair();
    for files in [&["bl"][..], &["bl", "bl", "xx"], &["xx", "bl"]] {
        let error = resolve(&rows, TARGET, Choice::Automatic, &inventory(files)).unwrap_err();
        assert_eq!(error.target, TARGET);
        assert_eq!(error.choice, rows[0].choice());
        assert_eq!(
            error.cause,
            Cause::Missing {
                role: "right",
                expected: rows[0].roles[1].image,
            }
        );
    }
    assert!(resolve(&rows, TARGET, Choice::Automatic, &Inventory::default()).is_err());
}

#[test]
fn complete_revisions_follow_catalogue_order_and_exact_pins() {
    let rows = pair();
    for files in [["ar", "al", "br", "bl"], ["bl", "br", "al", "ar"]] {
        let found = inventory(&files);
        let selected = resolve(&rows, TARGET, Choice::Automatic, &found).unwrap();
        assert_eq!(selected.set, &rows[0]);
        assert_eq!(selected.present, [&rows[0].roles[0], &rows[0].roles[1]]);
        let pinned = resolve(&rows, TARGET, rows[1].choice(), &found).unwrap();
        assert_eq!(pinned.set, &rows[1]);
    }
    let partial = inventory(&["bl", "al", "ar"]);
    assert_eq!(
        resolve(&rows, TARGET, Choice::Automatic, &partial)
            .unwrap()
            .set,
        &rows[1]
    );
    assert!(resolve(&rows, TARGET, rows[0].choice(), &partial).is_err());
}

#[test]
fn split_revisions_report_conflict_instead_of_splicing() {
    let rows = pair();
    for files in [["bl", "ar"], ["ar", "bl"]] {
        let error = resolve(&rows, TARGET, Choice::Automatic, &inventory(&files)).unwrap_err();
        assert_eq!(error.choice, rows[0].choice());
        assert_eq!(
            error.cause,
            Cause::Conflict {
                role: "right",
                other_revision: "a",
            }
        );
    }
}

#[test]
fn region_model_and_machine_are_exact_even_for_identical_files() {
    let rows = pair();
    let found = inventory(&["bl", "br"]);
    for target in [
        Target {
            region: "west",
            ..TARGET
        },
        Target {
            model: "board-2",
            ..TARGET
        },
        Target {
            machine: "another",
            ..TARGET
        },
    ] {
        let error = resolve(&rows, target, Choice::Automatic, &found).unwrap_err();
        assert_eq!(error.target, target);
        assert_eq!(error.cause, Cause::Unsupported);
    }
    let west = Target {
        region: "west",
        ..TARGET
    };
    let mut regional = rows;
    regional[0].target = west;
    assert!(resolve(&regional, TARGET, Choice::Automatic, &found).is_err());
    assert_eq!(
        resolve(&regional, west, Choice::Automatic, &found)
            .unwrap()
            .set
            .target,
        west
    );
}

#[test]
fn optional_processor_image_is_independent_of_required_parts() {
    let mut rows = pair();
    let mut internal = required("program", "chip");
    internal.processor = Some("controller");
    internal.requirement = Requirement::Optional;
    rows[0].roles.push(internal);
    let mut found = inventory(&["br", "bl"]);
    assert_eq!(
        resolve(&rows, TARGET, Choice::Automatic, &found)
            .unwrap()
            .present
            .len(),
        2
    );
    found.discover(Measured::file(b"chip"));
    let selected = resolve(&rows, TARGET, Choice::Automatic, &found).unwrap();
    assert_eq!(selected.present.last().copied(), Some(&internal));
    let wrong = Measured::file(b"chop");
    found.assign("program", wrong);
    assert_eq!(
        resolve(&rows, TARGET, rows[0].choice(), &found)
            .unwrap_err()
            .cause,
        Cause::Mismatch {
            role: "program",
            expected: internal.image,
            found: wrong.image(),
        }
    );
}

#[test]
fn explicit_assignments_override_discovery_and_bind_the_revision() {
    let rows = pair();
    let mut found = inventory(&["br", "bl", "ar"]);
    found.assign("left", Measured::file(b"al"));
    assert_eq!(
        resolve(&rows, TARGET, Choice::Automatic, &found)
            .unwrap()
            .set,
        &rows[1]
    );
    found.assign("left", Measured::file(b"xx"));
    assert!(matches!(
        resolve(&rows, TARGET, Choice::Automatic, &found)
            .unwrap_err()
            .cause,
        Cause::Mismatch { role: "left", .. }
    ));
    found.assign("absent", Measured::file(b"xx"));
    assert_eq!(
        resolve(&rows, TARGET, Choice::Automatic, &found)
            .unwrap_err()
            .cause,
        Cause::UnknownRole("absent")
    );
}

#[test]
fn open_replacement_requires_explicit_choice_and_verified_bytes() {
    let mut rows = pair();
    rows[0].class = Class::OpenReplacement;
    let found = inventory(&["bl", "br"]);
    assert!(resolve(&rows, TARGET, Choice::Automatic, &found).is_err());
    assert!(resolve(&rows, TARGET, rows[0].choice(), &found).is_ok());
    let stock_only = inventory(&["al", "ar"]);
    assert!(resolve(&rows, TARGET, rows[0].choice(), &stock_only).is_err());
    let both = inventory(&["bl", "br", "al", "ar"]);
    assert_eq!(
        resolve(&rows, TARGET, Choice::Automatic, &both)
            .unwrap()
            .set,
        &rows[1]
    );
}

#[test]
fn no_images_requires_an_applicable_plan_and_never_beats_firmware() {
    let mut rows = pair();
    for role in &mut rows[0].roles {
        role.requirement = Requirement::Optional;
    }
    let empty = Inventory::default();
    for proof in [None, Some("  ")] {
        rows[0].without_firmware_plan = proof;
        assert_eq!(
            resolve(&rows, TARGET, Choice::Automatic, &empty)
                .unwrap_err()
                .cause,
            Cause::InvalidSet
        );
    }
    rows[0].without_firmware_plan = Some("synthetic plan D1");
    assert!(
        resolve(&rows, TARGET, Choice::Automatic, &empty)
            .unwrap()
            .present
            .is_empty()
    );
    assert!(resolve(&rows, TARGET, rows[0].choice(), &empty).is_err());
    let found = inventory(&["al", "ar"]);
    assert_eq!(
        resolve(&rows, TARGET, Choice::Automatic, &found)
            .unwrap()
            .set,
        &rows[1]
    );
    rows[0].class = Class::OpenReplacement;
    assert_eq!(
        resolve(&rows, TARGET, rows[0].choice(), &empty)
            .unwrap_err()
            .cause,
        Cause::InvalidSet
    );
}

#[test]
fn invalid_rows_fail_before_any_success() {
    let [first, second] = pair();
    let found = inventory(&["bl", "br"]);
    let mut duplicate_role = second.clone();
    duplicate_role.roles[1].key = "left";
    let mut bypass = second;
    bypass.without_firmware_plan = Some("synthetic plan D1");
    for invalid in [
        first.clone(),
        duplicate_role,
        stock("empty", vec![]),
        bypass,
    ] {
        let rows = [first.clone(), invalid];
        assert_eq!(
            resolve(&rows, TARGET, Choice::Automatic, &found)
                .unwrap_err()
                .cause,
            Cause::InvalidSet
        );
    }
}

#[test]
fn package_is_one_role_with_canonical_keys_and_framed_lengths() {
    let a = ("a", "bc".as_bytes());
    let b = ("b", "d".as_bytes());
    let measured = Measured::package([a, b]).unwrap();
    assert_eq!(measured, Measured::package([b, a]).unwrap());
    assert_eq!(measured.image().bytes, 3);
    assert_ne!(
        measured,
        Measured::package([("ab", "c".as_bytes()), b]).unwrap()
    );
    assert_ne!(measured, Measured::package([a]).unwrap());
    assert_ne!(
        measured,
        Measured::package([a, ("b", "e".as_bytes())]).unwrap()
    );
    let mut role = required("system", "bcd");
    role.image = measured.image();
    let rows = [stock("os", vec![role])];
    let mut found = inventory(&["bc", "d", "bcd"]);
    assert!(resolve(&rows, TARGET, Choice::Automatic, &found).is_err());
    found.discover(measured);
    assert!(resolve(&rows, TARGET, Choice::Automatic, &found).is_ok());
}

#[test]
fn empty_or_ambiguous_packages_are_rejected() {
    assert_eq!(Measured::package([]), Err(PackageError::Empty));
    let part = ("key", "text".as_bytes());
    assert_eq!(
        Measured::package([part, part]),
        Err(PackageError::DuplicateKey)
    );
    assert_eq!(
        Measured::package([("", part.1)]),
        Err(PackageError::EmptyKey)
    );
}

#[test]
fn discovery_ignores_names_unknown_hashes_and_duplicate_copies() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    for (name, text) in [
        ("left", "xx"),
        ("one", "bl"),
        ("two", "bl"),
        ("three", "br"),
    ] {
        std::fs::write(folder.join(name), text).unwrap();
    }
    let rows = pair();
    let mut found = Inventory::default();
    let paths = found.scan(folder, &rows).unwrap();
    assert_eq!(paths.len(), 2);
    assert_eq!(paths[&rows[0].roles[0].image], folder.join("one"));
    let selected = resolve(&rows, TARGET, Choice::Automatic, &found).unwrap();
    assert_eq!(selected.set, &rows[0]);
}

#[test]
fn assignment_for_a_later_revision_reports_its_missing_companion() {
    let rows = pair();
    let mut found = Inventory::default();
    found.assign("left", Measured::file(b"al"));
    let error = resolve(&rows, TARGET, Choice::Automatic, &found).unwrap_err();
    assert_eq!(error.choice, rows[1].choice());
    assert!(matches!(error.cause, Cause::Missing { role: "right", .. }));
}
