// SPDX-License-Identifier: MPL-2.0
//! The V810 reader against ELF files written by hand, laid out as the
//! `testroms/pcfx` mailbox fixture is linked: `.text` at `0xFFF0_0000`, the
//! reset trampoline at `0xFFFF_FFF0` and DWARF 2 line sequences for both.
extern crate alloc;

use top_probe::symbols::v810::{V810Symbols, canonical};

mod v810_elf;
use v810_elf::{Fixture, RESET, TEXT};

fn loaded(fixture: &Fixture) -> V810Symbols {
    let mut symbols = V810Symbols::default();
    let warnings = symbols.add_elf("mailbox.elf", &fixture.build()).unwrap();
    assert_eq!(warnings, Vec::<String>::new());
    symbols
}

#[test]
fn names_and_lines_at_full_addresses_in_both_directions() {
    let symbols = loaded(&Fixture::default());
    assert_eq!(symbols.lookup("_start"), Some(TEXT));
    assert_eq!(symbols.lookup("fixture_done"), Some(TEXT + 8));
    assert_eq!(symbols.lookup("dwarf_only"), Some(TEXT + 8));
    assert_eq!(symbols.lookup("_reset"), Some(RESET));
    assert_eq!(symbols.lookup(".Ldone"), None);
    assert_eq!(symbols.lookup("mailbox"), None);
    assert_eq!(symbols.resolve(TEXT + 10), Some(("fixture_done", 2)));
    assert_eq!(symbols.resolve(0x1000), None);

    let path = "testroms/pcfx/mailbox.s";
    assert_eq!(symbols.line_for(TEXT), Some((path, 10)));
    assert_eq!(symbols.line_for(TEXT + 6), Some((path, 11)));
    assert_eq!(symbols.line_for(RESET + 8), Some((path, 31)));
    assert_eq!(symbols.line_for(TEXT + 12), None);
    assert_eq!(
        symbols.line_addresses("mailbox.s", 11),
        Some((11, vec![TEXT + 4]))
    );
    assert_eq!(symbols.line_addresses(path, 12), Some((14, vec![TEXT + 8])));
    assert_eq!(
        symbols.line_addresses("mailbox.s", 30),
        Some((30, vec![RESET]))
    );
    assert_eq!(symbols.line_addresses("mailbox.s", 32), None);
    assert_eq!(symbols.line_addresses("other.s", 10), None);
}

#[test]
fn boot_rom_mirrors_fold_onto_the_linked_region() {
    assert_eq!(canonical(0xf000_0004), TEXT + 4);
    assert_eq!(canonical(0x001f_fffe), 0x001f_fffe);
    let symbols = loaded(&Fixture {
        text: 0xf000_0000,
        ..Fixture::default()
    });
    assert_eq!(symbols.lookup("_start"), Some(TEXT));
    assert_eq!(symbols.resolve(0xf020_0002), Some(("_start", 2)));
    assert_eq!(
        symbols.line_for(0xf010_0004).map(|(_, line)| line),
        Some(11)
    );
}

#[test]
fn code_linked_at_zero_keeps_its_lines() {
    let symbols = loaded(&Fixture {
        text: 0,
        ..Fixture::default()
    });
    assert_eq!(symbols.lookup("_start"), Some(0));
    assert_eq!(symbols.line_addresses("mailbox.s", 10), Some((10, vec![0])));
}

#[test]
fn registry_machine_is_accepted_and_others_are_refused() {
    let v800 = Fixture {
        machine: 36,
        ..Fixture::default()
    };
    assert_eq!(loaded(&v800).lookup("_start"), Some(TEXT));
    for (bad, expected) in [
        (
            Fixture {
                machine: 87,
                ..Fixture::default()
            },
            "mailbox.elf: unsupported ELF machine 87",
        ),
        (
            Fixture {
                kind: 1,
                ..Fixture::default()
            },
            "mailbox.elf: expected a linked little-endian ELF32 executable",
        ),
    ] {
        let mut symbols = V810Symbols::default();
        assert_eq!(
            symbols.add_elf("mailbox.elf", &bad.build()),
            Err(expected.into())
        );
        assert_eq!(symbols.entries().count(), 0);
    }
    for bad in [
        Fixture {
            data: 2,
            ..Fixture::default()
        },
        Fixture {
            class: 2,
            ..Fixture::default()
        },
    ] {
        assert!(
            V810Symbols::default()
                .add_elf("mailbox.elf", &bad.build())
                .is_err()
        );
    }
    let image = Fixture::default().build();
    for end in 0..image.len() {
        assert!(
            V810Symbols::default()
                .add_elf("mailbox.elf", &image[..end])
                .is_err()
        );
    }
}

#[test]
fn an_unreadable_line_table_keeps_the_names() {
    let mut symbols = V810Symbols::default();
    let warnings = symbols
        .add_elf(
            "mailbox.elf",
            &Fixture {
                line_version: 9,
                ..Fixture::default()
            }
            .build(),
        )
        .unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(symbols.lookup("_start"), Some(TEXT));
    assert_eq!(symbols.line_for(TEXT), None);
}

#[test]
fn text_maps_are_read_first_and_win() {
    let elf = Fixture::default().build();
    let map: &[u8] = b"# author\nv810 FFF00002 _start\nv810 00001000 mailbox\n";
    let mut symbols = V810Symbols::default();
    let messages = symbols.import([("mailbox.elf", &elf[..]), ("mailbox.map", map)]);
    assert_eq!(
        messages,
        ["mailbox.elf: v810:_start at $FFF00000 conflicts with mailbox.map:2 at $FFF00002"]
    );
    assert_eq!(symbols.lookup("_start"), Some(TEXT + 2));
    assert_eq!(symbols.lookup("mailbox"), Some(0x1000));
    assert_eq!(symbols.lookup("fixture_done"), Some(TEXT + 8));
    assert!(
        symbols
            .add_map("late.sym", "v810 0 boot")
            .unwrap_err()
            .starts_with("late.sym:1:")
    );
}

#[test]
fn bad_maps_are_atomic_and_foreign_files_are_reported() {
    let mut symbols = V810Symbols::default();
    for bad in [
        "m68k 0 x",
        "v810 100000000 x",
        "v810 +2 x",
        "v810 0",
        "v810 0 a b",
        "v810 4 temp",
    ] {
        let error = symbols
            .add_map("game.sym", &format!("v810 4 temp\n{bad}"))
            .unwrap_err();
        assert!(error.starts_with("game.sym:2:"), "{error}");
        assert_eq!(symbols.lookup("temp"), None);
    }
    assert_eq!(
        symbols.import([("game.map", &b"Memory Configuration\n"[..])]),
        ["symbols not loaded: game.map: not a TopEmu text map"]
    );
}

/// `TOP_V810_ELF` names the `mailbox.elf` that `testroms/pcfx/build.sh` makes
/// with the pinned GNU tools (docs/tools/V810-GCC.md).
#[test]
#[ignore = "needs the GNU V810 build of testroms/pcfx"]
fn reads_the_gnu_build_of_the_mailbox_fixture() {
    let path = std::env::var_os("TOP_V810_ELF").expect("TOP_V810_ELF");
    let mut symbols = V810Symbols::default();
    let warnings = symbols
        .add_elf("mailbox.elf", &std::fs::read(path).unwrap())
        .unwrap();
    assert_eq!(warnings, Vec::<String>::new());
    assert_eq!(symbols.lookup("_start"), Some(TEXT));
    assert_eq!(symbols.lookup("fixture_done"), Some(TEXT + 0x30));
    let line = |address| symbols.line_for(address);
    let first = line(TEXT).expect("a line for the first instruction");
    assert!(first.0.ends_with("mailbox.s"), "{first:?}");
    assert_eq!(line(TEXT + 0x30), Some((first.0, 28)));
    assert_eq!(line(RESET), Some((first.0, 36)));
}
