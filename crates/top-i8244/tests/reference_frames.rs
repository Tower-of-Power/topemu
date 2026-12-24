// SPDX-License-Identifier: MPL-2.0
//! Compares whole pictures, the collision register and the overlap status
//! bit with captures of the reference emulator.
//!
//! `tools/odyssey2_oracle.py` makes the captures and describes the file
//! format. They hold pseudo-random register values and character data of our
//! own, but they are not committed, so the test is ignored by default and
//! takes their directory from `ODYSSEY2_ORACLE`.

use std::{env, fs, path::Path};

use top_i8244::{CHARACTER_ROM_LEN, CharacterRom, I8244, LAST_PICTURE_LINE, Model};

const REGISTERS: usize = 256;
const CONTROL: usize = REGISTERS;
const STATUS: usize = CONTROL + 1;
const COLLISION: usize = STATUS + 1;
const ROM: usize = COLLISION + 1;
const SIZE: usize = ROM + CHARACTER_ROM_LEN;
const PICTURE: usize = SIZE + 4;
const FIRMWARE_LEN: usize = 0x400;
const OVERLAP: u8 = 0x80;

/// Runs from inside one vertical blank to the start of the next and returns
/// the picture between them, `width` half dots per line.
fn frame(chip: &mut I8244, width: usize) -> Vec<u8> {
    let mut picture = vec![0xff; width * (usize::from(LAST_PICTURE_LINE) + 1)];
    let mut blank = true;
    loop {
        let colour = chip.half_clock();
        let at = usize::from(chip.registers().half_dot);
        if let Some(colour) = colour.filter(|_| at < width) {
            picture[usize::from(chip.registers().line) * width + at] = colour;
        }
        let started = !blank && chip.signals().vblank;
        blank = chip.signals().vblank;
        if started {
            return picture;
        }
    }
}

fn compare(path: &Path) -> Result<(), String> {
    let case = fs::read(path).expect("readable capture");
    let name = path.file_stem().unwrap().to_string_lossy();
    let model = if name.starts_with("videopac") {
        Model::I8245
    } else {
        Model::I8244
    };
    let width = usize::from(u16::from_le_bytes([case[SIZE], case[SIZE + 1]]));
    let mut rom = CharacterRom([0; CHARACTER_ROM_LEN]);
    rom.0.copy_from_slice(&case[ROM..SIZE]);
    let mut chip = I8244::new(model, rom);
    for address in 0..=0xff_u8 {
        chip.write(address, case[usize::from(address)]);
    }
    chip.write(0xa0, case[CONTROL]);
    frame(&mut chip, width);
    frame(&mut chip, width);
    chip.read(0xa1);
    chip.read(0xa2);
    let ours = frame(&mut chip, width);
    let overlap = chip.read(0xa1) & OVERLAP;
    let collision = chip.read(0xa2);
    // The firmware follows the picture.
    let reference = &case[PICTURE..case.len() - FIRMWARE_LEN];
    if ours.len() != reference.len() {
        return Err(format!("{name}: {} half dots", ours.len()));
    }
    let mut faults = Vec::new();
    if let Some(at) = ours.iter().zip(reference).position(|(a, b)| a != b) {
        let different = ours.iter().zip(reference).filter(|(a, b)| a != b).count();
        faults.push(format!(
            "{different} half dots, first at line {} half dot {}: {}, reference {}",
            at / width,
            at % width,
            ours[at],
            reference[at],
        ));
    }
    if collision != case[COLLISION] {
        faults.push(format!(
            "collision {collision:#04x}, reference {:#04x}",
            case[COLLISION]
        ));
    }
    if overlap != case[STATUS] & OVERLAP {
        faults.push(format!("overlap {overlap:#04x}"));
    }
    if faults.is_empty() {
        Ok(())
    } else {
        Err(format!("{name}: {}", faults.join("; ")))
    }
}

#[test]
#[ignore = "needs captures from tools/odyssey2_oracle.py in ODYSSEY2_ORACLE"]
fn pictures_and_collisions_match_the_reference() {
    let directory = env::var_os("ODYSSEY2_ORACLE").expect("ODYSSEY2_ORACLE names a directory");
    let mut paths: Vec<_> = fs::read_dir(directory)
        .expect("readable directory")
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "bin"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no captures");
    let faults: Vec<_> = paths
        .iter()
        .filter_map(|path| compare(path).err())
        .collect();
    assert!(
        faults.is_empty(),
        "{} of {} captures differ:\n{}",
        faults.len(),
        paths.len(),
        faults.join("\n"),
    );
}
