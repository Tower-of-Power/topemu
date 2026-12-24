// SPDX-License-Identifier: MPL-2.0
//! Compares the assembled console with captures of the reference emulator:
//! random board accesses in lockstep, and whole pictures drawn by a program.
//!
//! `tools/odyssey2_board_oracle.py` and `tools/odyssey2_oracle.py` make the
//! captures and describe the file formats. They hold programs and data of
//! our own, but they are not committed, so the tests are ignored by default
//! and take their directories from `ODYSSEY2_BOARD_ORACLE` and
//! `ODYSSEY2_ORACLE`.

use std::{collections::BTreeSet, env, fs, path::Path, path::PathBuf};

use top_machine_odyssey2::{
    Board, CHARACTER_ROM_LEN, Cartridge, CharacterRom, Firmware, Key, LAST_PICTURE_LINE, Machine,
    Model, Sink,
};
use top_mcs48::{Mcs48, Phase};

const FIRMWARE: usize = 0x400;

/// Receiver of a picture, `width` half dots per line.
struct Picture {
    width: usize,
    dots: Vec<u8>,
    fields: u32,
}

impl Picture {
    fn new(width: usize) -> Self {
        Self {
            width,
            dots: vec![0xff; width * (usize::from(LAST_PICTURE_LINE) + 1)],
            fields: 0,
        }
    }
}

impl Sink for Picture {
    fn half_dot(&mut self, _: u64, line: u16, half_dot: u16, colour: Option<u8>) {
        let at = usize::from(half_dot);
        if let Some(colour) = colour.filter(|_| at < self.width) {
            self.dots[usize::from(line) * self.width + at] = colour;
        }
    }

    fn field(&mut self, _: u64) {
        self.fields += 1;
    }
}

fn captures(variable: &str) -> Vec<PathBuf> {
    let directory = env::var_os(variable).unwrap_or_else(|| panic!("{variable} names a directory"));
    let mut paths: Vec<_> = fs::read_dir(directory)
        .expect("readable directory")
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "bin"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no captures");
    paths
}

fn name(path: &Path) -> String {
    path.file_stem().unwrap().to_string_lossy().into_owned()
}

fn model(console: &str) -> Model {
    match console {
        "odyssey2" => Model::Odyssey2,
        "videopac" => Model::VideopacG7000,
        "videopacf" => Model::PhilipsC52,
        other => panic!("unknown console {other}"),
    }
}

fn firmware(bytes: &[u8]) -> Box<Firmware> {
    Box::new(bytes.try_into().expect("1 KiB of firmware"))
}

fn report(faults: &[String], captures: usize) {
    assert!(
        faults.is_empty(),
        "{} of {captures} captures differ:\n{}",
        faults.len(),
        faults.join("\n"),
    );
}

const KEY_ROWS: usize = 6;
const PROGRAMS: usize = 12;
const RECORD: usize = 74;
const RECORD_RAM: usize = 10;

/// Our state in the layout of a trace record.
fn record(cpu: &Mcs48, cycles: u64) -> Vec<u8> {
    let state = cpu.registers();
    let mut record = state.pc.to_le_bytes().to_vec();
    record.extend([state.a, state.stack_pointer(), state.p1, state.p2]);
    record.extend(u32::try_from(cycles).unwrap().to_le_bytes());
    record.extend(&state.ram[..RECORD - RECORD_RAM]);
    record
}

fn board(slot: &str, len: usize) -> Board {
    match slot {
        "o2_rom" => Board::Standard,
        "o2_ktaa" if len % 0xc00 == 0 => Board::DecodesA10,
        "o2_ktaa" => Board::DecodesA10Padded,
        "o2_rally" => Board::Latched,
        "o2_4in1" => Board::DataReadable,
        other => panic!("unknown board {other}"),
    }
}

fn replay(path: &Path) -> Result<(), String> {
    let case = fs::read(path).expect("readable capture");
    let name = name(path);
    let mut parts = name.split('-');
    let model = model(parts.next().unwrap());
    let len = u32::from_le_bytes(case[8..PROGRAMS].try_into().unwrap());
    let len = usize::try_from(len).unwrap();
    let cartridge = PROGRAMS + FIRMWARE;
    let trace = cartridge + len;
    let board = board(parts.next().unwrap(), len);
    if case.len() <= trace || (case.len() - trace) % RECORD != 0 {
        return Err(format!("{name}: the trace is cut"));
    }
    let mut machine = Machine::new(
        model,
        firmware(&case[PROGRAMS..cartridge]),
        CharacterRom([0; CHARACTER_ROM_LEN]),
        Some(Cartridge::new(board, case[cartridge..trace].to_vec()).expect("a length it takes")),
    );
    for key in Key::ALL {
        let row = case[..KEY_ROWS][usize::from(key.row())];
        machine.set_key(key, row & (1 << key.column()) != 0);
    }
    machine.set_joystick(0, case[KEY_ROWS]);
    machine.set_joystick(1, case[KEY_ROWS + 1]);
    let mut quiet = Picture::new(0);
    let mut cycles = 0;
    let mut previous = 0;
    for (index, expected) in case[trace..].chunks_exact(RECORD).enumerate() {
        let ours = record(machine.cpu(), cycles);
        if ours != expected {
            return Err(format!(
                "{name}: instruction {index}, after the one at {previous:#05x}:\n  ours      {ours:02x?}\n  reference {expected:02x?}",
            ));
        }
        previous = machine.cpu().registers().pc;
        loop {
            cycles += 1;
            machine.run_until(machine.now() + 1, &mut quiet);
            if machine.cpu().registers().phase == Phase::Fetch {
                break;
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "needs captures from tools/odyssey2_board_oracle.py in ODYSSEY2_BOARD_ORACLE"]
fn board_accesses_match_the_reference() {
    let paths = captures("ODYSSEY2_BOARD_ORACLE");
    let kinds: BTreeSet<_> = paths
        .iter()
        .map(|path| name(path).rsplit_once('-').unwrap().0.to_owned())
        .collect();
    println!("{} captures, {} kinds of board", paths.len(), kinds.len());
    let faults: Vec<_> = paths.iter().filter_map(|path| replay(path).err()).collect();
    report(&faults, paths.len());
}

const STATUS: usize = 257;
const COLLISION: usize = STATUS + 1;
const ROM: usize = COLLISION + 1;
const SIZE: usize = ROM + CHARACTER_ROM_LEN;
const PICTURE: usize = SIZE + 4;
/// Where the program of these captures leaves its results.
const RESULTS: u8 = 0x20;
const OVERLAP: u8 = 0x80;

fn draw(path: &Path) -> Result<(), String> {
    let case = fs::read(path).expect("readable capture");
    let name = name(path);
    let width = usize::from(u16::from_le_bytes([case[SIZE], case[SIZE + 1]]));
    let mut rom = CharacterRom([0; CHARACTER_ROM_LEN]);
    rom.0.copy_from_slice(&case[ROM..SIZE]);
    let mut picture = Picture::new(width);
    let program = PICTURE + picture.dots.len();
    let height = u16::from_le_bytes([case[SIZE + 2], case[SIZE + 3]]);
    if height != LAST_PICTURE_LINE + 1 || case.len() != program + FIRMWARE {
        return Err(format!(
            "{name}: not a picture of {height} lines and its firmware"
        ));
    }
    let mut machine = Machine::new(
        model(name.split('-').next().unwrap()),
        firmware(&case[program..]),
        rom,
        None,
    );
    // The program waits for three frames, and then the picture stands.
    let mut until = None;
    while until.is_none_or(|fields| picture.fields < fields) {
        machine.run_until(machine.now() + 1, &mut picture);
        if until.is_none() && machine.ram(RESULTS + 2) == Some(1) {
            until = Some(picture.fields + 1);
        }
        if picture.fields > 20 {
            return Err(format!("{name}: the program did not finish"));
        }
    }
    let mut faults = Vec::new();
    let reference = &case[PICTURE..program];
    let differ = |(ours, theirs): (&u8, &u8)| ours != theirs;
    let different = picture
        .dots
        .iter()
        .zip(reference)
        .filter(|&(a, b)| differ((a, b)));
    let different = different.count();
    if let Some(at) = picture.dots.iter().zip(reference).position(differ) {
        faults.push(format!(
            "{different} half dots, first at line {} half dot {}",
            at / width,
            at % width,
        ));
    }
    let overlap = machine.ram(RESULTS).unwrap() & OVERLAP;
    if overlap != case[STATUS] & OVERLAP {
        faults.push(format!("overlap {overlap:#04x}"));
    }
    let collision = machine.ram(RESULTS + 1).unwrap();
    if collision != case[COLLISION] {
        faults.push(format!(
            "collision {collision:#04x}, reference {:#04x}",
            case[COLLISION]
        ));
    }
    if faults.is_empty() {
        Ok(())
    } else {
        Err(format!("{name}: {}", faults.join("; ")))
    }
}

#[test]
#[ignore = "needs captures from tools/odyssey2_oracle.py in ODYSSEY2_ORACLE"]
fn pictures_drawn_by_a_program_match_the_reference() {
    let paths = captures("ODYSSEY2_ORACLE");
    let faults: Vec<_> = paths.iter().filter_map(|path| draw(path).err()).collect();
    report(&faults, paths.len());
}
