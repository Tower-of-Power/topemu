// SPDX-License-Identifier: MPL-2.0
//! Runs pseudo-random programs in lockstep with instruction traces of the
//! reference emulator.
//!
//! `tools/mcs48_oracle.py` makes the traces and describes the file format
//! and which instructions they leave out. They are not committed, so the
//! test is ignored by default and takes their directory from
//! `MCS48_ORACLE`.

use std::{collections::BTreeSet, env, fs, path::Path};

use top_mcs48::{
    Bus, ExpanderOp, Fetch, Inputs, Mcs48, Model, Phase, Port, ProgramSource, Step, TABLE,
};

const ROM: usize = 0x400;
const IMAGES: usize = ROM + 0x800;
const RECORD: usize = 74;
const RAM: usize = 10;

/// The console of the traces: nothing answers except the two program
/// images.
struct Board<'a>(&'a [u8]);

impl Bus for Board<'_> {
    fn inputs(&mut self) -> Inputs {
        Inputs::default()
    }

    fn program(&mut self, address: u16, _: Fetch, _: ProgramSource) -> u8 {
        let address = usize::from(address);
        // The cartridge board ignores A10.
        self.0[if address >= 0xc00 {
            address - 0x400
        } else {
            address
        }]
    }

    fn read_external(&mut self, _: u8) -> u8 {
        0xff
    }

    fn write_external(&mut self, _: u8, _: u8) {}

    fn read_bus(&mut self) -> u8 {
        0xff
    }

    fn write_bus(&mut self, _: u8, _: u8) {}

    fn read_port(&mut self, _: Port) -> u8 {
        0xff
    }

    fn write_port(&mut self, _: Port, _: u8, _: u8) {}

    fn expander(&mut self, _: ExpanderOp, _: u8, _: u8) -> u8 {
        0x0f
    }
}

/// Our state in the layout of a trace record.
fn record(cpu: &Mcs48, cycles: u32) -> Vec<u8> {
    let state = cpu.registers();
    let mut record = state.pc.to_le_bytes().to_vec();
    record.extend([state.a, state.stack_pointer(), state.p1, state.p2]);
    record.extend(cycles.to_le_bytes());
    record.extend(&state.ram[..RECORD - RAM]);
    record
}

fn compare(path: &Path, seen: &mut BTreeSet<u8>) -> Result<(), String> {
    let case = fs::read(path).expect("readable trace");
    let name = path.file_stem().unwrap().to_string_lossy();
    let mut board = Board(&case[..IMAGES]);
    let mut cpu = Mcs48::new(Model::I8048);
    let mut cycles = 0;
    let mut last = 0;
    for (index, expected) in case[IMAGES..].chunks_exact(RECORD).enumerate() {
        let ours = record(&cpu, cycles);
        if ours != expected {
            return Err(format!(
                "{name}: instruction {index}, after {last:#04x} ({}):\n  ours      {ours:02x?}\n  reference {expected:02x?}",
                TABLE[usize::from(last)].mnemonic.name(),
            ));
        }
        loop {
            cycles += 1;
            if let Step::Completed { opcode, .. } = cpu.cycle(&mut board) {
                last = opcode;
                break;
            }
        }
        assert_eq!(cpu.registers().phase, Phase::Fetch);
        seen.insert(last);
    }
    Ok(())
}

#[test]
#[ignore = "needs traces from tools/mcs48_oracle.py in MCS48_ORACLE"]
fn programs_match_the_reference() {
    let directory = env::var_os("MCS48_ORACLE").expect("MCS48_ORACLE names a directory");
    let mut paths: Vec<_> = fs::read_dir(directory)
        .expect("readable directory")
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "bin"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no traces");
    let mut seen = BTreeSet::new();
    let faults: Vec<_> = paths
        .iter()
        .filter_map(|path| compare(path, &mut seen).err())
        .collect();
    println!("{} opcodes executed", seen.len());
    assert!(
        faults.is_empty(),
        "{} of {} traces differ:\n{}",
        faults.len(),
        paths.len(),
        faults.join("\n"),
    );
}
