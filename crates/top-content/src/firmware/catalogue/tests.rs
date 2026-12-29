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
        accepted: vec![Measured::file(text.as_bytes()).image()],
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
    assert_eq!(rows[0].roles[0].accepted[0], image);
    let found = inventory(&["abc"]);
    let selected = resolve(&rows, TARGET, Choice::Automatic, &found).unwrap();
    assert_eq!(
        selected.present,
        [Matched {
            role: &rows[0].roles[0],
            image
        }]
    );
    rows[0].roles[0].accepted[0].bytes += 1;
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
                expected: rows[0].roles[1].accepted.clone(),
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
        assert_eq!(
            selected
                .present
                .iter()
                .map(|m| m.role.key)
                .collect::<Vec<_>>(),
            ["left", "right"]
        );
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
                other: rows[1].choice(),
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
    rows[0].roles.push(internal.clone());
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
    assert_eq!(selected.present.last().map(|m| m.role), Some(&internal));
    let wrong = Measured::file(b"chop");
    found.assign("program", wrong);
    assert_eq!(
        resolve(&rows, TARGET, rows[0].choice(), &found)
            .unwrap_err()
            .cause,
        Cause::Mismatch {
            role: "program",
            expected: internal.accepted,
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
    found.assign("left", Measured::file(b"bl"));
    found.assign("absent", Measured::file(b"xx"));
    assert_eq!(
        resolve(&rows, TARGET, rows[0].choice(), &found)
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
    role.accepted = vec![measured.image()];
    let rows = [stock("os", vec![role])];
    let mut found = inventory(&["bc", "d", "bcd"]);
    assert!(resolve(&rows, TARGET, Choice::Automatic, &found).is_err());
    found.discover(measured);
    assert!(resolve(&rows, TARGET, Choice::Automatic, &found).is_ok());
}

#[test]
fn empty_or_ambiguous_packages_are_rejected() {
    assert_eq!(Measured::package([]), Err(PackageError::Empty));
    assert_eq!(
        Measured::package([("key", "".as_bytes())]),
        Err(PackageError::Empty)
    );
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
    assert_eq!(paths[&rows[0].roles[0].accepted[0]], folder.join("one"));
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

#[test]
fn pinned_and_automatic_conflicts_can_name_an_ineligible_class() {
    let mut rows = pair();
    let found = inventory(&["bl", "ar"]);
    for class in [
        Class::Stock,
        Class::OpenReplacement,
        Class::ExplicitOnly("beta"),
    ] {
        rows[1].class = class;
        for choice in [Choice::Automatic, rows[0].choice(), rows[1].choice()] {
            let error = resolve(&rows, TARGET, choice, &found).unwrap_err();
            assert_eq!(error.requested, choice);
            let pinned_a = choice == rows[1].choice();
            assert_eq!(
                error.cause,
                Cause::Conflict {
                    role: if pinned_a { "left" } else { "right" },
                    other: if pinned_a {
                        rows[0].choice()
                    } else {
                        rows[1].choice()
                    },
                }
            );
        }
    }
}

#[test]
fn shared_parts_do_not_turn_a_missing_companion_into_a_conflict() {
    let shared = required("common", "same");
    let rows = [
        stock("b", vec![shared.clone(), required("main", "b1")]),
        stock(
            "a",
            vec![shared, required("main", "a1"), required("extra", "a2")],
        ),
    ];
    let found = inventory(&["same", "a1"]);
    let error = resolve(&rows, TARGET, Choice::Automatic, &found).unwrap_err();
    assert_eq!(error.choice, rows[1].choice());
    assert!(matches!(error.cause, Cause::Missing { role: "extra", .. }));
    let pinned = resolve(&rows, TARGET, rows[0].choice(), &found).unwrap_err();
    assert!(matches!(pinned.cause, Cause::Missing { role: "main", .. }));
}

#[test]
fn mismatch_precedes_unknown_key_regardless_of_spelling() {
    for key in ["boot", "z-boot"] {
        let rows = [
            stock("one", vec![required(key, "a")]),
            stock("two", vec![required(key, "b"), required("extra", "c")]),
        ];
        let mut found = Inventory::default();
        found.assign(key, Measured::file(b"wrong"));
        found.assign("extra", Measured::file(b"c"));
        let error = resolve(&rows, TARGET, Choice::Automatic, &found).unwrap_err();
        assert_eq!(error.choice, rows[1].choice());
        for unknown in ["a-unknown", "zz-unknown"] {
            found.assign(unknown, Measured::file(b"other"));
            let error = resolve(&rows, TARGET, rows[0].choice(), &found).unwrap_err();
            assert!(matches!(error.cause, Cause::Mismatch { role, .. } if role == key));
        }
    }
}

#[test]
fn explicit_only_class_is_neither_automatic_nor_an_open_replacement() {
    let mut rows = pair();
    rows[0].class = Class::ExplicitOnly("prototype");
    rows[0].revision = rows[1].revision;
    let found = inventory(&["bl", "br"]);
    assert!(resolve(&rows, TARGET, Choice::Automatic, &found).is_err());
    let open = Choice::Exact {
        class: Class::OpenReplacement,
        revision: "a",
    };
    assert_eq!(
        resolve(&rows, TARGET, open, &found).unwrap_err().cause,
        Cause::Unsupported
    );
    assert_eq!(
        resolve(&rows, TARGET, rows[0].choice(), &found)
            .unwrap()
            .set,
        &rows[0]
    );
    rows[0].roles[0].accepted.clear();
    assert_eq!(
        resolve(&rows, TARGET, Choice::Automatic, &found)
            .unwrap_err()
            .cause,
        Cause::InvalidSet
    );
}

#[test]
fn independent_optional_revisions_and_required_aliases_preserve_the_board_pin() {
    let mut boot = required("boot", "normal");
    let alternate = Measured::file(b"swapped");
    boot.accepted.push(alternate.image());
    let mut optional = required("chip", "v2");
    optional.requirement = Requirement::Optional;
    let older = Measured::file(b"v1");
    optional.accepted.push(older.image());
    let rows = [stock("one", vec![boot, optional])];
    let choice = rows[0].choice();
    let mut found = inventory(&["v1", "swapped"]);
    let selected = resolve(&rows, TARGET, choice, &found).unwrap();
    assert_eq!(selected.present[0].image, alternate.image());
    assert_eq!(selected.present[1].image, older.image());
    found.discover(Measured::file(b"normal"));
    found.discover(Measured::file(b"v2"));
    let preferred = resolve(&rows, TARGET, choice, &found).unwrap();
    assert_eq!(preferred.present[0].image, rows[0].roles[0].accepted[0]);
    assert_eq!(preferred.present[1].image, rows[0].roles[1].accepted[0]);
    found.assign("chip", older);
    assert_eq!(
        resolve(&rows, TARGET, choice, &found).unwrap().present[1].image,
        older.image()
    );
}

#[test]
fn a_reopened_image_is_measured_again_without_naming_its_path() {
    use std::{fs, io::Write as _};
    use zip::{ZipWriter, write::SimpleFileOptions};

    let archive = |path: &Path, bytes: &[u8]| {
        let mut zip = ZipWriter::new(fs::File::create(path).unwrap());
        zip.start_file("sub/part.bin", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(bytes).unwrap();
        zip.finish().unwrap();
    };
    let dir = tempfile::tempdir().unwrap();
    let loose = dir.path().join("secret-loose.bin");
    let set = dir.path().join("secret-set.zip");
    fs::write(&loose, b"left").unwrap();
    archive(&set, b"right");
    let rows = [stock(
        "one",
        vec![required("l", "left"), required("r", "right")],
    )];
    let paths = Inventory::default().scan(dir.path(), &rows).unwrap();
    let [left, right] = [b"left".as_slice(), b"right"].map(|b| Measured::file(b).image());
    assert_eq!(paths[&right], set.join("sub/part.bin"));
    assert_eq!(read_verified(&paths[&left], left).unwrap(), b"left");
    assert_eq!(read_verified(&paths[&right], right).unwrap(), b"right");

    // The same length first, then another one.
    for bytes in [&b"LEFT!"[1..], b"longer than before"] {
        fs::write(&loose, bytes).unwrap();
        archive(&set, bytes);
        for image in [left, right] {
            let error = read_verified(&paths[&image], image).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            let text = error.to_string();
            assert!(text.contains(&hex_lower(&image.sha1)), "{text}");
            assert!(!text.contains("secret"), "{text}");
        }
    }
    fs::remove_file(&loose).unwrap();
    let error = read_verified(&paths[&left], left).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn every_diagnostic_states_its_board_candidate_role_and_images() {
    let rows = pair();
    let image = Measured::file(b"abc").image();
    let sha1 = "a9993e364706816aba3e25717850c26c9cd0d89d";
    let text = |choice, cause| {
        Diagnostic {
            target: TARGET,
            requested: Choice::Automatic,
            choice,
            cause,
        }
        .to_string()
    };
    let board = "example board-1 (east) firmware, ";
    let expected = vec![image, image];
    let missing = Cause::Missing {
        role: "left",
        expected: expected.clone(),
    };
    assert_eq!(
        text(rows[0].choice(), missing),
        format!(
            "{board}revision b (stock): missing left: \
             expected 3 bytes, SHA-1 {sha1} or 3 bytes, SHA-1 {sha1}"
        )
    );
    let found = Image {
        kind: Kind::Package,
        ..image
    };
    let mismatch = Cause::Mismatch {
        role: "left",
        expected: vec![image],
        found,
    };
    let open = Choice::Exact {
        class: Class::OpenReplacement,
        revision: "b",
    };
    assert_eq!(
        text(open, mismatch),
        format!(
            "{board}revision b (open replacement): wrong image for left: \
             expected 3 bytes, SHA-1 {sha1}; found package of 3 bytes, SHA-1 {sha1}"
        )
    );
    let conflict = Cause::Conflict {
        role: "right",
        other: rows[1].choice(),
    };
    assert_eq!(
        text(rows[0].choice(), conflict),
        format!(
            "{board}revision b (stock): missing right, \
             which is present only for revision a (stock)"
        )
    );
    let prototype = Choice::Exact {
        class: Class::ExplicitOnly("prototype"),
        revision: "p",
    };
    assert_eq!(
        text(prototype, Cause::UnknownRole("top")),
        format!("{board}revision p (prototype): unknown role top")
    );
    assert_eq!(
        text(Choice::Automatic, Cause::Unsupported),
        format!("{board}automatic revision: unsupported selection")
    );
    assert_eq!(
        text(rows[0].choice(), Cause::InvalidSet),
        format!("{board}revision b (stock): invalid catalogue entry")
    );
}

#[test]
fn a_diagnostic_is_keyed_by_the_part_or_by_the_machine() {
    let role = "left";
    let image = Measured::file(b"abc").image();
    for (cause, key) in [
        (Cause::UnknownRole(role), role),
        (
            Cause::Mismatch {
                role,
                expected: vec![image],
                found: image,
            },
            role,
        ),
        (
            Cause::Missing {
                role,
                expected: vec![image],
            },
            role,
        ),
        (
            Cause::Conflict {
                role,
                other: Choice::Automatic,
            },
            role,
        ),
        (Cause::Unsupported, "example"),
        (Cause::InvalidSet, "example"),
    ] {
        let diagnostic = Diagnostic {
            target: TARGET,
            requested: Choice::Automatic,
            choice: Choice::Automatic,
            cause,
        };
        assert_eq!(diagnostic.key(), key);
    }
}

// Synthetic inventories stand in for measured files. Compare the selected
// identities with the pre-catalogue board and settings tables.
fn known(slot: crate::firmware::Slot, sha1: &str) -> Measured {
    Measured(Image {
        kind: Kind::File,
        bytes: slot.size(),
        sha1: digest_bytes(sha1),
    })
}

#[test]
fn channel_f_keeps_chip_order_and_model_preference() {
    use crate::firmware::channelf::{SLOTS, accepted, sets};
    use top_core::channelf::{Firmware, Model};

    for model in [
        Model::FirstNtsc,
        Model::FirstPal,
        Model::SecondNtsc,
        Model::SecondPal,
    ] {
        let rows = sets(model);
        let [first, second] = SLOTS;
        let common = known(second, accepted(model, second).next().unwrap().sha1);
        let mut files = Inventory::default();
        files.discover(common);
        assert_eq!(rows.len(), accepted(model, first).count());
        for chip in accepted(model, first) {
            let one = known(first, chip.sha1);
            files.discover(one);
            files.assign(first.key(), one);
            let pair = resolve(&rows, rows[0].target, Choice::Automatic, &files).unwrap();
            assert_eq!(pair.set.revision, chip.name);
            assert_eq!(pair.present[0].image, one.image());
            assert_eq!(pair.present[1].image, common.image());
        }
        files.assigned.clear();
        let preferred = resolve(&rows, rows[0].target, Choice::Automatic, &files).unwrap();
        assert_eq!(preferred.set.revision, Firmware::preferred(model).name);
    }
}

#[test]
fn playstation_keeps_each_settings_rank_and_console_profile() {
    use crate::firmware::psx::{digests, profile, sets, slot};
    use top_core::psx::ConsoleRegion::{Asia, Europe, Japan, NorthAmerica};

    assert_eq!(sets(Asia), sets(NorthAmerica));
    for region in [Japan, NorthAmerica, Europe] {
        let rows = sets(region);
        let slot = slot(region);
        let mut files = Inventory::default();
        assert!(resolve(&rows, rows[0].target, Choice::Automatic, &files).is_err());
        let order = digests(slot);
        assert_eq!(rows.len(), order.len());
        for digest in order.into_iter().rev() {
            files.discover(known(slot, digest));
            let bios = resolve(&rows, rows[0].target, Choice::Automatic, &files).unwrap();
            let found = hex_lower(&bios.present[0].image.sha1);
            assert_eq!(found, digest);
            assert_eq!(profile(&found).unwrap().region, region);
            assert_eq!(
                bios.set.revision,
                crate::firmware::psx::identify(slot.size(), digest)
                    .unwrap()
                    .revision
            );
        }
    }
}

#[test]
fn odyssey_keeps_board_order_and_rejects_either_half_of_the_voice() {
    use crate::firmware::odyssey2::{VOICE_SLOTS, set, sha1, slots};
    use top_core::odyssey2::{ConsoleModel, Model};

    for model in [
        Model::Odyssey2,
        Model::VideopacG7000,
        Model::PhilipsC52,
        Model::OdysseyBrazil,
    ] {
        let base = set(model, false);
        let fitted = set(model, true);
        let rows = [base, fitted];
        assert_ne!(rows[0].target, rows[1].target);
        for omitted in VOICE_SLOTS {
            let mut files = Inventory::default();
            let parts: Vec<_> = slots(ConsoleModel::Base(model), true).collect();
            for &slot in &parts {
                if slot != omitted {
                    files.discover(known(slot, sha1(slot).unwrap()));
                }
            }
            let plain = resolve(&rows, rows[0].target, Choice::Automatic, &files).unwrap();
            assert_eq!(plain.present.len(), 2);
            assert_eq!(plain.present[0].role.processor, Some("8048"));
            let missing = resolve(&rows, rows[1].target, Choice::Automatic, &files).unwrap_err();
            assert_eq!(missing.key(), omitted.key());
            files.discover(known(omitted, sha1(omitted).unwrap()));
            let full = resolve(&rows, rows[1].target, Choice::Automatic, &files).unwrap();
            assert_eq!(full.present.len(), parts.len());
            for (part, slot) in full.present.iter().zip(&parts) {
                assert_eq!(part.role.key, slot.key());
                assert_eq!(part.image, known(*slot, sha1(*slot).unwrap()).image());
            }
        }
    }
}

#[test]
fn n64_pif_keeps_regional_identity_and_has_no_empty_set() {
    use crate::firmware::n64::{IMAGES, set, sha1, slot};
    use top_core::n64::Standard;

    for standard in [Standard::Ntsc, Standard::Pal, Standard::Mpal] {
        let rows = [set(standard)];
        let slot = slot(standard);
        let mut files = Inventory::default();
        assert!(rows[0].without_firmware_plan.is_none());
        assert!(resolve(&rows, rows[0].target, Choice::Automatic, &files).is_err());
        for (other, digest) in IMAGES {
            files.discover(known(other, digest));
        }
        let rom = resolve(&rows, rows[0].target, Choice::Automatic, &files).unwrap();
        assert_eq!(rom.present[0].role.key, slot.key());
        assert_eq!(
            rom.present[0].image,
            known(slot, sha1(slot).unwrap()).image()
        );
    }
}
