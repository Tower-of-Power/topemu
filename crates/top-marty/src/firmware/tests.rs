// SPDX-License-Identifier: MPL-2.0
//! Tests of the firmware with synthetic parts and a manifest made for them.

use alloc::{string::ToString, vec};

use super::*;

/// Bytes of a synthetic part. No two parts, and no two halves of a word, are
/// the same.
fn synthetic(part: Part) -> Vec<u8> {
    let bytes = (0..part.size()).map(|at| (at ^ at >> 8) as u8 ^ (part as u8) << 4);
    bytes.collect()
}

fn leaked(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

/// Where the note puts each part in the two mask ROMs.
const PLACES: [&[(usize, Part)]; 2] = [
    &[
        (0, Part::Os),
        (0x08_0000, Part::Extension0),
        (0x10_0000, Part::Extension1),
        (0x18_0000, Part::Extension2),
    ],
    &[
        (0, Part::Extension3),
        (0x08_0000, Part::Font20),
        (0x10_0000, Part::Dictionary),
        (0x18_0000, Part::Font),
        (0x1c_0000, Part::System),
    ],
];

/// A mask ROM with synthetic parts.
fn mask_rom(rom: usize) -> Vec<u8> {
    let mut file = vec![0; MASK_ROM_SIZE];
    for &(at, part) in PLACES[rom] {
        file[at..at + part.size()].copy_from_slice(&synthetic(part));
    }
    file
}

/// The mask ROMs with other digests of the whole file.
fn mask_roms_with(digests: [&'static str; 2]) -> &'static [MaskRom] {
    let roms = [0, 1].map(|rom| MaskRom {
        sha1: ["", digests[rom]],
        ..MASK_ROMS[rom]
    });
    Box::leak(Box::new(roms))
}

/// A manifest that knows the synthetic parts, but no digest of the 20-dot font,
/// like the real one.
fn manifest() -> Manifest {
    let mut sha1s = Part::ALL.map(|part| Some(leaked(sha1(&synthetic(part)))));
    sha1s[Part::Font20 as usize] = None;
    Manifest {
        model: Model::Console,
        sha1: sha1s,
        mask_roms: mask_roms_with([0, 1].map(|rom| leaked(sha1(&mask_rom(rom))))),
    }
}

fn read(manifest: &Manifest, files: &[Vec<u8>]) -> Firmware {
    manifest.read(files.iter().map(Vec::as_slice))
}

fn split_files() -> Vec<Vec<u8>> {
    let parts = Part::ALL.into_iter().filter(|&part| part != Part::Font20);
    parts.map(synthetic).collect()
}

// Car part assignments are single-source (MAME, quirk 98). Substitute a
// second synthetic dump for exactly the roles that differ in the catalogue.
#[test]
fn car_parts_are_separate_and_populate_their_own_windows() {
    use crate::memory::Memory;
    use top_state::file::PowerOn;

    assert_eq!(Model::Car.manifest(), &CAR);
    assert_eq!(Model::Console.manifest(), &CONSOLE);
    assert!(Model::Car.manifest().mask_roms.is_empty());
    let home = manifest();
    let mut car = Manifest {
        sha1: home.sha1,
        ..CAR
    };
    let mut files = split_files();
    for (part, bytes) in Part::ALL
        .into_iter()
        .filter(|p| *p != Part::Font20)
        .zip(&mut files)
    {
        let index = part as usize;
        if CAR.sha1[index] != CONSOLE.sha1[index] {
            bytes[0] ^= 0x80;
            car.sha1[index] = Some(leaked(sha1(bytes)));
        }
    }
    let unique = [
        Part::System,
        Part::Extension0,
        Part::Extension1,
        Part::Extension2,
        Part::Extension3,
    ];
    for foreign in [read(&home, &files), read(&car, &split_files())] {
        assert_eq!(foreign.missing().collect::<Vec<_>>(), unique);
        assert_eq!(foreign.roms().err(), Some(Part::System));
        assert_eq!(foreign.part(Part::SerialId), None);
        assert_eq!(foreign.unknown().len(), 6);
    }
    assert_eq!(read(&car, &[mask_rom(0)]).unknown(), [Unknown::File(0)]);
    let set = read(&car, &files);
    assert!(set.unknown().is_empty());
    assert_eq!(set.serial_rom().as_slice(), files.pop().unwrap());
    let no_serial = read(&car, &files);
    assert_eq!(no_serial.serial_rom(), blank_serial_rom());
    assert!(no_serial.roms().is_ok());
    let memory = Memory::new(set.roms().unwrap(), PowerOn::default());
    assert_eq!(memory.roms().model(), Model::Car);
    let peek = |address| memory.peek_byte(address, |_| panic!("unexpected device"));
    for (base, part) in [
        (0xfc_0000, Part::System),
        (0x60_0000, Part::Os),
        (0x68_0000, Part::Extension0),
        (0x70_0000, Part::Extension1),
        (0x78_0000, Part::Extension2),
        (0x80_0000, Part::Extension3),
    ] {
        let image = set.part(part).unwrap();
        assert_eq!(peek(base), image[0]);
        assert_eq!(peek(base + part.size() as u32 - 1), image[part.size() - 1]);
    }
    assert_eq!(peek(0x0f_fff0), peek(0xff_fff0));
    assert_eq!(peek(0x88_0000), 0xff);
}

#[test]
fn both_packagings_give_the_same_parts() {
    let manifest = manifest();
    let split = read(&manifest, &split_files());
    let mut files = vec![mask_rom(0), mask_rom(1)];
    files.push(synthetic(Part::SerialId));
    let packed = read(&manifest, &files);
    for part in Part::ALL {
        assert_eq!(packed.part(part), Some(&*synthetic(part)), "{part:?}");
        if part == Part::Font20 {
            assert_eq!(split.part(part), None);
        } else {
            assert_eq!(split.part(part), packed.part(part), "{part:?}");
        }
    }
    for firmware in [split, packed] {
        assert_eq!(firmware.missing().count(), 0);
        assert!(firmware.unknown().is_empty());
        assert!(firmware.roms().is_ok());
    }
}

#[test]
fn files_come_in_any_order_and_byte_order() {
    let manifest = manifest();
    let mut files = split_files();
    let expected = read(&manifest, &files);
    files.reverse();
    let files: Vec<_> = files.iter().map(|file| swapped(file).into_vec()).collect();
    assert_eq!(read(&manifest, &files), expected);
    assert_eq!(*swapped(&[1, 2, 3, 4, 5]), [2, 1, 4, 3, 5]);
    let packed = [mask_rom(0), mask_rom(1)];
    let other: Vec<_> = packed.iter().map(|file| swapped(file).into_vec()).collect();
    assert_eq!(read(&manifest, &other), read(&manifest, &packed));
}

#[test]
fn a_missing_part_is_refused_by_its_role() {
    let manifest = manifest();
    let mut files = split_files();
    files.retain(|file| *file != synthetic(Part::Font) && *file != synthetic(Part::Extension2));
    let firmware = read(&manifest, &files);
    let missing: Vec<_> = firmware.missing().collect();
    assert_eq!(missing, [Part::Font, Part::Extension2]);
    assert_eq!(firmware.roms().err(), Some(Part::Font));
    // One mask ROM without the other.
    let firmware = read(&manifest, &[mask_rom(0)]);
    let missing: Vec<_> = firmware.missing().collect();
    let other = [Part::System, Part::Font, Part::Dictionary, Part::Extension3];
    assert_eq!(missing, other);
}

#[test]
fn an_optional_part_may_be_absent() {
    let mut files = split_files();
    files.retain(|file| file.len() != Part::SerialId.size());
    let firmware = read(&manifest(), &files);
    assert_eq!(firmware.part(Part::SerialId), None);
    assert_eq!(firmware.missing().count(), 0);
    assert!(firmware.roms().is_ok());
}

#[test]
fn a_changed_part_in_a_mask_rom_is_named() {
    let manifest = manifest();
    let mut file = mask_rom(1);
    // The first byte of the dictionary.
    file[0x10_0000] ^= 1;
    let firmware = read(&manifest, &[vec![0; 3], file]);
    // The 20-dot font has no digest, and the file is no longer the listed one.
    let part = Part::Font20;
    let font = Unknown::Part { file: 1, part };
    assert_eq!(firmware.part(part), None);
    let part = Part::Dictionary;
    let unknown = [Unknown::File(0), font, Unknown::Part { file: 1, part }];
    assert_eq!(firmware.unknown(), unknown);
    assert_eq!(firmware.part(part), None);
    assert!(firmware.part(Part::System).is_some());
    assert!(firmware.missing().any(|missing| missing == part));
}

#[test]
fn a_mask_rom_with_no_known_part() {
    let file = vec![0x55; MASK_ROM_SIZE];
    // Nothing tells what it is.
    let firmware = read(&manifest(), core::slice::from_ref(&file));
    assert_eq!(firmware.unknown(), [Unknown::File(0)]);
    // Its own digest does, but the parts do not count.
    let whole = leaked(sha1(&file));
    let manifest = Manifest {
        mask_roms: mask_roms_with([whole, ""]),
        ..manifest()
    };
    let firmware = read(&manifest, &[file]);
    let parts = MASK_ROMS[0].parts.iter();
    let unknown: Vec<_> = parts.map(|&part| Unknown::Part { file: 0, part }).collect();
    assert_eq!(firmware.unknown(), unknown);
    assert_eq!(firmware.missing().count(), 8);
}

#[test]
fn a_known_size_is_not_enough() {
    for part in Part::ALL {
        let firmware = read(&manifest(), &[vec![0x55; part.size()]]);
        assert_eq!(firmware.unknown(), [Unknown::File(0)]);
        assert_eq!(firmware.part(part), None);
    }
}

#[test]
fn the_first_copy_of_a_part_stays() {
    let mut firmware = read(&manifest(), &[]);
    firmware.add(Part::Os, Box::from([1]));
    firmware.add(Part::Os, Box::from([2]));
    assert_eq!(firmware.part(Part::Os), Some(&[1][..]));
}

#[test]
fn a_corrupt_font_does_not_block_a_good_one() {
    let manifest = manifest();
    let mut bad = mask_rom(1);
    bad[0x08_0000] ^= 1;
    let part = Part::Font20;
    let orders = [[bad.clone(), mask_rom(1)], [mask_rom(1), bad]];
    for (file, files) in orders.iter().enumerate() {
        let firmware = read(&manifest, files);
        assert_eq!(firmware.part(part), Some(&*synthetic(part)));
        assert_eq!(firmware.unknown(), [Unknown::Part { file, part }]);
    }
}

#[test]
fn parts_fill_the_mask_roms_once() {
    let mut seen = [0; PARTS];
    for rom in MASK_ROMS {
        let size: usize = rom.parts.iter().map(|part| part.size()).sum();
        assert_eq!(size, MASK_ROM_SIZE);
        for part in rom.parts {
            seen[*part as usize] += 1;
        }
    }
    // The serial identification is a chip of its own.
    assert_eq!(seen, [1, 1, 1, 1, 1, 1, 1, 1, 1, 0]);
}

#[test]
fn the_manifests_are_complete() {
    assert_eq!(sha1(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    for (at, part) in Part::ALL.into_iter().enumerate() {
        assert_eq!(part as usize, at);
    }
    let mut all: Vec<_> = MASK_ROMS.iter().flat_map(|rom| rom.sha1).collect();
    for manifest in [CONSOLE, CAR] {
        for part in Part::ALL {
            let known = manifest.sha1[part as usize];
            assert_eq!(known.is_some(), part != Part::Font20);
            all.extend(known);
        }
    }
    for digest in &all {
        assert_eq!(digest.len(), 40, "{digest}");
        assert!(
            digest
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
    }
    // Four mask ROM digests, nine parts, and six more of the Car Marty.
    let mut names: Vec<_> = all.iter().map(ToString::to_string).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 4 + 9 + 6);
}
